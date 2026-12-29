use anyhow::{Result, ensure};
use serde_json::Value;
use std::{
  collections::VecDeque,
  ffi::{CStr, c_char, c_void},
  sync::{Mutex, OnceLock, PoisonError, atomic::AtomicU64},
  time::Instant,
};

const ABI: u32 = 6;

// The reply, ok, JSON value or error text, and an optional PNG.
pub(crate) type Done = extern "C" fn(*mut c_void, bool, *const u8, usize, *const u8, usize);

// The functions that the MCP server of the library calls. Match `mcp::Host` of the library.
#[repr(C)]
pub(crate) struct Host {
  pub(crate) connect: extern "C" fn(usize) -> i32,
  pub(crate) inspect: extern "C" fn(usize, *const u8, usize) -> bool,
  pub(crate) messages:
    extern "C" fn(*mut c_void, extern "C" fn(*mut c_void, usize, *const u8, usize)),
  pub(crate) contexts: extern "C" fn(*mut c_void, extern "C" fn(*mut c_void, usize, u32, u64)),
  pub(crate) wake: extern "C" fn(u64),
  pub(crate) call:
    extern "C" fn(*mut c_void, *const u8, usize, *const u8, usize, *mut c_void, Done),
}

struct Library {
  emulate_focus: bool,
  install: extern "C" fn(u64),
  uninstall: extern "C" fn(),
  poll: extern "C" fn(*mut c_void) -> bool,
  log: unsafe extern "C" fn(*const u8, usize),
  frame: extern "C" fn(u64, bool, *const u8, usize, *const u64, usize),
}

static LIBRARY: OnceLock<Library> = OnceLock::new();
// The bits of `theme_state` that the devtools `emulate` tool sets: which ones in the high half, their values in
// the low half.
pub(crate) static EMULATED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn load() -> Result<&'static libloading::Library> {
  static LOADED: OnceLock<&libloading::Library> = OnceLock::new();
  if let Some(library) = LOADED.get() {
    return Ok(library);
  }
  let name = libloading::library_filename("OmaDevtools");
  let library = crate::native::library::load(
    &name.to_string_lossy(),
    "developer tools",
    b"omapp_devtools_abi\0",
    ABI,
    ". Build the workspace with cargo build --workspace.",
  )?;
  Ok(LOADED.get_or_init(|| library))
}

pub(crate) fn start(port: u16, host: &'static Host) -> Result<()> {
  let library = load()?;
  let (start, paused, functions) = unsafe {
    let start: extern "C" fn(u16, &'static Host) -> *const c_char =
      *library.get(b"omapp_devtools_mcp_start\0")?;
    let paused: unsafe extern "C" fn(usize, *mut bool) =
      *library.get(b"omapp_devtools_mcp_paused\0")?;
    let functions = Library {
      emulate_focus: std::env::var_os("OMAPP_EMULATE_FOCUS").is_some_and(|s| s == "1"),
      install: *library.get(b"omapp_devtools_mcp_install\0")?,
      uninstall: *library.get(b"omapp_devtools_mcp_uninstall\0")?,
      poll: *library.get(b"omapp_devtools_mcp_poll\0")?,
      log: *library.get(b"omapp_devtools_mcp_log\0")?,
      frame: *library.get(b"omapp_devtools_mcp_frame\0")?,
    };
    (start, paused, functions)
  };
  let error = start(port, host);
  ensure!(
    error.is_null(),
    "{}",
    unsafe { CStr::from_ptr(error) }.to_string_lossy()
  );
  crate::engine::inspector::set_pause_handler(paused);
  #[cfg(target_os = "macos")]
  if std::env::var_os("OMAPP_DRAW_HIDDEN").is_some_and(|s| s == "1") {
    renderer::PACE_HIDDEN.store(true, std::sync::atomic::Ordering::Relaxed);
  }
  let _ = LIBRARY.set(functions);
  Ok(())
}

pub(crate) fn emulate_focus() -> bool {
  crate::desktop::headless() || LIBRARY.get().is_some_and(|library| library.emulate_focus)
}

pub(crate) fn enabled() -> bool {
  LIBRARY.get().is_some()
}

pub(crate) fn install(key: u64) {
  if let Some(library) = LIBRARY.get() {
    (library.install)(key);
  }
}

pub(crate) fn uninstall() {
  if let Some(library) = LIBRARY.get() {
    (library.uninstall)();
  }
}

pub(crate) fn poll_main() -> bool {
  poll(std::ptr::null_mut())
}

// `app` is what the library gives back to the host's `call`, or null on the main thread.
pub(crate) fn poll(app: *mut c_void) -> bool {
  LIBRARY.get().is_some_and(|library| (library.poll)(app))
}

pub(crate) fn log(role: crate::engine::Role, level: &str, text: &str) {
  if let Some(library) = LIBRARY.get() {
    let text = &text[..text.floor_char_boundary(16384)];
    let line = format!("[{level}] {role}: {text}");
    unsafe { (library.log)(line.as_ptr(), line.len()) };
  }
}

// Gives the profile the stage times and counts of a drawn frame of `window`, or of a layout outside of a frame.
pub(crate) fn frame(window: u64, reflow: bool) {
  if let Some(library) = LIBRARY.get().filter(|_| renderer::perf::on()) {
    let (names, values) = (renderer::perf::names(), renderer::perf::take());
    (library.frame)(
      window,
      reflow,
      names.as_ptr(),
      names.len(),
      values.as_ptr(),
      values.len(),
    );
  }
}

// A page request for the `network` tool. Times are milliseconds since the first record.
pub(crate) struct Request {
  window: Option<u64>,
  kind: &'static str,
  method: String,
  url: String,
  start: f64,
  pub(crate) status: Option<u16>,
  pub(crate) mime: Option<String>,
  pub(crate) sent: u64,
  size: u64,
  duration: Option<f64>,
  error: Option<String>,
  body: Vec<u8>,
}

impl Request {
  pub(crate) fn received(&mut self, data: &[u8]) {
    self.size += data.len() as u64;
    let room = PEEK.saturating_sub(self.body.len()).min(data.len());
    self.body.extend_from_slice(&data[..room]);
  }

  pub(crate) fn end(&mut self, error: Option<String>) {
    if self.duration.is_none() {
      self.duration = Some(now() - self.start);
      self.error = error;
    }
  }
}

// A bridge message for the `ipc` tool: IPC between main, preload scripts and pages, and contextBridge calls.
struct Message {
  window: Option<u64>,
  time: f64,
  from: String,
  to: String,
  kind: String,
  channel: Option<String>,
  size: usize,
}

// The most recent requests and messages, in order.
#[derive(Default)]
struct Records {
  next: u64,
  requests: VecDeque<(u64, Request)>,
  messages: VecDeque<(u64, Message)>,
}

static RECORDS: Mutex<Option<Records>> = Mutex::new(None);
static FIRST: OnceLock<Instant> = OnceLock::new();
const KEEP: usize = 1000;
const PEEK: usize = 8 << 10;

fn now() -> f64 {
  FIRST.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.
}

fn records() -> std::sync::MutexGuard<'static, Option<Records>> {
  RECORDS.lock().unwrap_or_else(PoisonError::into_inner)
}

// Starts the record of a request while the server runs.
pub(crate) fn request(
  window: Option<u64>,
  kind: &'static str,
  method: &str,
  url: &str,
  sent: u64,
) -> Option<u64> {
  if !enabled() {
    return None;
  }
  Some(record_request(window, kind, method, url, sent))
}

fn record_request(
  window: Option<u64>,
  kind: &'static str,
  method: &str,
  url: &str,
  sent: u64,
) -> u64 {
  let start = now();
  let mut records = records();
  let records = records.get_or_insert_default();
  records.next += 1;
  if records.requests.len() == KEEP {
    records.requests.pop_front();
  }
  let request = Request {
    window,
    kind,
    method: method.into(),
    url: url.into(),
    start,
    status: None,
    mime: None,
    sent,
    size: 0,
    duration: None,
    error: None,
    body: Vec::new(),
  };
  records.requests.push_back((records.next, request));
  records.next
}

pub(crate) fn update(id: Option<u64>, change: impl FnOnce(&mut Request)) {
  let Some(id) = id else {
    return;
  };
  if let Some(requests) = records().as_mut().map(|records| &mut records.requests)
    && let Ok(index) = requests.binary_search_by_key(&id, |(id, _)| *id)
  {
    change(&mut requests[index].1);
  }
}

// Call it only while `enabled()`.
pub(crate) fn message(
  from: crate::engine::Role,
  to: &Value,
  kind: &str,
  channel: &Value,
  size: usize,
) {
  use crate::engine::Role;
  let to = to.as_str().unwrap_or_default();
  let window = from
    .window()
    .or_else(|| to.parse::<Role>().ok().and_then(Role::window));
  let message = Message {
    window,
    time: now(),
    from: from.to_string(),
    to: to.into(),
    kind: kind.into(),
    channel: channel.as_str().map(Into::into),
    size,
  };
  let mut records = records();
  let records = records.get_or_insert_default();
  records.next += 1;
  if records.messages.len() == KEEP {
    records.messages.pop_front();
  }
  records.messages.push_back((records.next, message));
}

// The answer of the `network` or `ipc` tool: the records after `since`, of one window or all.
pub(crate) fn report(tool: &[u8], args: &Value) -> Value {
  use serde_json::json;
  let since = args["since"].as_u64().unwrap_or(0);
  let window = args["window"].as_u64();
  let wanted = |id: u64, of: Option<u64>| id > since && (window.is_none() || of == window);
  let mut records = records();
  let Some(records) = records.as_mut() else {
    return json!([]);
  };
  let peek = args["body"].as_u64().unwrap_or(0) as usize;
  let list: Vec<Value> = if tool == b"ipc" {
    let list = records
      .messages
      .iter()
      .filter(|(id, item)| wanted(*id, item.window));
    list
      .map(|(id, item)| {
        json!({"id": id, "time": item.time.round(), "from": item.from, "to": item.to, "kind": item.kind,
          "channel": item.channel, "size": item.size})
      })
      .collect()
  } else {
    let list = records
      .requests
      .iter()
      .filter(|(id, item)| wanted(*id, item.window));
    list
      .map(|(id, item)| {
        let mut value = json!({"id": id, "window": item.window, "kind": item.kind, "method": item.method,
          "url": item.url, "status": item.status, "type": item.mime, "sent": item.sent, "size": item.size,
          "start": item.start.round(), "duration": item.duration.map(f64::round), "error": item.error});
        if peek > 0 {
          value["body"] = String::from_utf8_lossy(&item.body[..item.body.len().min(peek)]).into();
        }
        value
      })
      .collect()
  };
  if args["clear"] == true {
    match tool {
      b"ipc" => records.messages.clear(),
      _ => records.requests.clear(),
    }
  }
  list.into()
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn mcp_tracks_network_and_ipc_by_window() {
    assert!(!enabled() && request(Some(77), "fetch", "GET", "https://a.test/", 0).is_none());
    let id = record_request(Some(77), "fetch", "POST", "https://a.test/save", 3);
    update(Some(id), |request| {
      request.status = Some(201);
      request.received(b"ok");
      request.end(None);
    });
    message(
      crate::engine::Role::Renderer(77),
      &json!("main"),
      "invoke",
      &json!("save"),
      5,
    );
    let list = report(b"network", &json!({"window": 77}));
    assert_eq!(
      (
        &list[0]["url"],
        &list[0]["status"],
        &list[0]["size"],
        list.as_array().unwrap().len()
      ),
      (&json!("https://a.test/save"), &json!(201), &json!(2), 1)
    );
    let list = report(b"ipc", &json!({"window": 77, "since": id}));
    assert_eq!(
      (&list[0]["channel"], &list[0]["from"]),
      (&json!("save"), &json!("renderer:77"))
    );
  }
}
