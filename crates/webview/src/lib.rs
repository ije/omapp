// The crate has the name of its file, libOmaWebview.
#![allow(non_snake_case)]

#[cfg(target_os = "linux")]
pub mod abi;
#[cfg(any(target_os = "windows", target_os = "linux"))]
mod wry;

use anyhow::{Context, Result, bail, ensure};
use raw_window_handle::HasWindowHandle;
use serde_json::Value;
#[cfg(target_os = "macos")]
use std::{
  collections::VecDeque,
  ffi::{CStr, CString, c_char, c_void},
  ptr::NonNull,
  sync::{Mutex, PoisonError},
};

#[cfg(target_os = "macos")]
unsafe extern "C" {
  fn omapp_browser_create(
    parent: *mut c_void,
    options: *const c_char,
    script: *const c_char,
    callback: unsafe extern "C" fn(*mut c_void, *const c_char),
    context: *mut c_void,
  ) -> *mut c_void;
  fn omapp_browser_destroy(handle: *mut c_void);
  fn omapp_browser_state(handle: *mut c_void, key: *const c_char) -> bool;
  fn omapp_browser_attach(handle: *mut c_void, parent: *mut c_void);
  fn omapp_browser_attach_below(handle: *mut c_void, parent: *mut c_void);
  fn omapp_browser_place(handle: *mut c_void, bounds: *const f64, clip: *const f64);
  fn omapp_browser_show(handle: *mut c_void, state: std::ffi::c_int);
  fn omapp_browser_raise(handle: *mut c_void);
  fn omapp_browser_layout(
    handle: *mut c_void,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    edges: *const f64,
    edge_count: usize,
  );
  fn omapp_browser_read_bounds(handle: *mut c_void, bounds: *mut f64);
  fn omapp_browser_command(
    handle: *mut c_void,
    operation: *const c_char,
    arguments: *const c_char,
  ) -> *mut c_char;
  fn omapp_browser_free(text: *mut c_char);
  fn omapp_browser_flush();
  fn omapp_browser_snapshot(
    handle: *mut c_void,
    done: unsafe extern "C" fn(*mut c_void, *const u8, usize, usize),
    context: *mut c_void,
  );
  fn pthread_main_np() -> std::ffi::c_int;
}

type MainSync = fn(&mut (dyn FnMut() + Send));
type MainPost = fn(Box<dyn FnOnce() + Send>);

#[cfg(not(target_os = "linux"))]
static MAIN_THREAD: std::sync::OnceLock<(MainSync, MainPost)> = std::sync::OnceLock::new();
// WebView2 calls its handlers through the messages of the thread that made the view, and only main has a loop.
#[cfg(target_os = "windows")]
static MAIN_ID: std::sync::OnceLock<std::thread::ThreadId> = std::sync::OnceLock::new();

/// Call it on the main thread.
pub fn on_main_thread(sync: MainSync, post: MainPost) {
  #[cfg(not(target_os = "linux"))]
  let _ = MAIN_THREAD.set((sync, post));
  #[cfg(target_os = "windows")]
  let _ = MAIN_ID.set(std::thread::current().id());
  #[cfg(target_os = "linux")]
  let _ = (sync, post);
}

#[cfg(not(target_os = "linux"))]
fn sync_main<R: Send>(f: impl FnOnce() -> R + Send) -> R {
  let Some((sync, _)) = MAIN_THREAD.get() else {
    return f();
  };
  let (mut f, mut result) = (Some(f), None);
  sync(&mut || result = f.take().map(|f| f()));
  result.expect("The main thread dropped a browser call")
}

#[cfg(target_os = "macos")]
fn off_main() -> Option<MainPost> {
  MAIN_THREAD
    .get()
    .filter(|_| unsafe { pthread_main_np() } == 0)
    .map(|&(_, post)| post)
}

#[cfg(target_os = "windows")]
fn off_main() -> Option<MainPost> {
  MAIN_THREAD
    .get()
    .filter(|_| MAIN_ID.get() != Some(&std::thread::current().id()))
    .map(|&(_, post)| post)
}

// A value that only the main thread reads or drops.
#[cfg(target_os = "windows")]
struct Main<T>(T);
// SAFETY: see above.
#[cfg(target_os = "windows")]
unsafe impl<T> Send for Main<T> {}
#[cfg(target_os = "windows")]
unsafe impl<T> Sync for Main<T> {}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy)]
struct Native(*mut c_void);
// SAFETY: only the main thread reads through it.
#[cfg(target_os = "macos")]
unsafe impl Send for Native {}
#[cfg(target_os = "macos")]
impl Native {
  fn get(self) -> *mut c_void {
    self.0
  }
}

static WAKE: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();

/// Writes the cookies of the sessions to disk. Call it on the main thread before the app ends.
pub fn flush() {
  #[cfg(target_os = "macos")]
  unsafe {
    omapp_browser_flush()
  }
}

pub fn on_event(wake: impl Fn() + Send + Sync + 'static) {
  let _ = WAKE.set(Box::new(wake));
}

pub(crate) fn wake() {
  if let Some(wake) = WAKE.get() {
    wake();
  }
}

#[cfg(target_os = "macos")]
unsafe extern "C" fn receive(context: *mut c_void, message: *const c_char) {
  if context.is_null() || message.is_null() {
    return;
  }
  let events = unsafe { &*context.cast::<Mutex<VecDeque<Value>>>() };
  let bytes = unsafe { CStr::from_ptr(message) }.to_bytes();
  if let Ok(value) = serde_json::from_slice::<Value>(bytes) {
    let mut events = events.lock().unwrap_or_else(PoisonError::into_inner);
    // Never drop results or navigation events: callers wait for them.
    if events.len() >= 4096 && matches!(value["type"].as_str(), Some("message" | "window-open")) {
      return;
    }
    events.push_back(value);
    drop(events);
    wake();
  }
}

/// The size and the premultiplied RGBA pixels of a view.
pub type Snapshot = ([u32; 2], Vec<u8>);

/// Places a view of any owner below the page that shows it. The calls run on the main thread, later when they come
/// from another one, and do nothing once the view is destroyed.
#[cfg(target_os = "macos")]
#[derive(Clone)]
pub struct Place(std::sync::Arc<std::sync::atomic::AtomicPtr<c_void>>);

#[cfg(target_os = "macos")]
impl Place {
  fn run(&self, f: impl FnOnce(*mut c_void) + Send + 'static) {
    let place = self.0.clone();
    let run = move || {
      let handle = place.load(std::sync::atomic::Ordering::Acquire);
      if !handle.is_null() {
        f(handle);
      }
    };
    match off_main() {
      Some(post) => post(Box::new(run)),
      None => run(),
    }
  }

  /// The view must not outlive the window: its owner destroys it, or attaches it elsewhere.
  pub fn attach(&self, window: &impl HasWindowHandle) -> Result<()> {
    let raw_window_handle::RawWindowHandle::AppKit(parent) = window.window_handle()?.as_raw()
    else {
      bail!("Expected an AppKit window");
    };
    let parent = Native(parent.ns_view.as_ptr());
    self.run(move |handle| unsafe { omapp_browser_attach_below(handle, parent.get()) });
    Ok(())
  }

  /// `clip` is the part of the window that shows the view, and the radius of its corners.
  pub fn set(&self, bounds: [f64; 4], ([x, y, width, height], radius): ([f64; 4], f64)) {
    let clip = [x, y, width, height, radius];
    self.run(move |handle| unsafe {
      omapp_browser_place(handle, bounds.as_ptr(), clip.as_ptr());
    });
  }

  pub fn show(&self, shows: Shows) {
    self.run(move |handle| unsafe { omapp_browser_show(handle, shows as _) });
  }

  /// Puts the view above the other views of the page.
  pub fn raise(&self) {
    self.run(|handle| unsafe { omapp_browser_raise(handle) });
  }

  /// Gives `done` the pixels of the shown view as premultiplied RGBA in device pixels, or `None`. It runs on the
  /// main thread, later.
  pub fn snapshot(&self, done: impl FnOnce(Option<Snapshot>) + Send + 'static) {
    let place = self.0.clone();
    let take = move || match NonNull::new(place.load(std::sync::atomic::Ordering::Acquire)) {
      Some(handle) => snapshot(handle, done),
      None => done(None),
    };
    match off_main() {
      Some(post) => post(Box::new(take)),
      None => take(),
    }
  }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Shows {
  Nothing,
  View,
  // The page doesn't show the view, but it goes on painting.
  Clear,
}

// Main thread.
#[cfg(target_os = "macos")]
fn snapshot(handle: NonNull<c_void>, done: impl FnOnce(Option<Snapshot>) + Send + 'static) {
  type Done = Box<dyn FnOnce(Option<Snapshot>) + Send>;
  unsafe extern "C" fn finish(context: *mut c_void, rgba: *const u8, width: usize, height: usize) {
    let done = unsafe { Box::from_raw(context.cast::<Done>()) };
    let pixels =
      (!rgba.is_null()).then(|| unsafe { std::slice::from_raw_parts(rgba, width * height * 4) });
    done(pixels.map(|pixels| ([width as u32, height as u32], pixels.to_vec())));
  }
  let done: Done = Box::new(done);
  unsafe {
    omapp_browser_snapshot(
      handle.as_ptr(),
      finish,
      Box::into_raw(Box::new(done)).cast(),
    )
  };
}

pub struct Browser {
  #[cfg(target_os = "linux")]
  backend: wry::Browser,
  // None only while it drops.
  #[cfg(target_os = "windows")]
  backend: Option<std::sync::Arc<Main<wry::Browser>>>,
  #[cfg(target_os = "windows")]
  events: std::sync::Arc<wry::Events>,
  #[cfg(target_os = "macos")]
  handle: NonNull<c_void>,
  #[cfg(target_os = "macos")]
  place: Place,
  #[cfg(target_os = "macos")]
  events: Box<Mutex<VecDeque<Value>>>,
}

impl Browser {
  /// `scale` is device pixels per CSS pixel of the window. Only Linux uses it: the other platforms get it
  /// from the window.
  pub fn new(window: &impl HasWindowHandle, scale: f64, options: &Value) -> Result<Self> {
    #[cfg(target_os = "macos")]
    {
      use raw_window_handle::RawWindowHandle;
      let _ = scale;
      let RawWindowHandle::AppKit(handle) = window.window_handle()?.as_raw() else {
        bail!("Expected an AppKit window");
      };
      Self::create(handle.ns_view.as_ptr(), options)
    }
    #[cfg(target_os = "linux")]
    {
      Ok(Self {
        backend: wry::Browser::new(Some(window.window_handle()?.as_raw()), scale, options)?,
      })
    }
    #[cfg(target_os = "windows")]
    {
      Self::create(Some(window.window_handle()?.as_raw()), scale, options)
    }
  }

  #[cfg(target_os = "windows")]
  fn create(
    parent: Option<raw_window_handle::RawWindowHandle>,
    scale: f64,
    options: &Value,
  ) -> Result<Self> {
    let parent = Main(parent);
    let (backend, events) = sync_main(move || {
      let parent = parent;
      wry::Browser::new(parent.0, scale, options).map(|backend| {
        let events = backend.events.clone();
        (std::sync::Arc::new(Main(backend)), events)
      })
    })?;
    Ok(Self {
      backend: Some(backend),
      events,
    })
  }

  // Runs `f` with the view on the main thread: now on main, else later.
  #[cfg(target_os = "windows")]
  fn later(&self, f: impl FnOnce(&wry::Browser) -> Result<()> + Send + 'static) -> Result<()> {
    let backend = self.backend.clone().expect("a live browser");
    match off_main() {
      Some(post) => post(Box::new(move || {
        if let Err(error) = f(&backend.0) {
          eprintln!("omapp: iframe: {error}");
        }
      })),
      None => f(&backend.0)?,
    }
    Ok(())
  }

  pub fn detached(options: &Value) -> Result<Self> {
    #[cfg(target_os = "macos")]
    {
      Self::create(std::ptr::null_mut(), options)
    }
    #[cfg(target_os = "linux")]
    {
      Ok(Self {
        backend: wry::Browser::new(None, 1., options)?,
      })
    }
    #[cfg(target_os = "windows")]
    {
      Self::create(None, 1., options)
    }
  }

  #[cfg(target_os = "macos")]
  fn create(parent: *mut c_void, options: &Value) -> Result<Self> {
    let mut events = Box::new(Mutex::new(VecDeque::new()));
    let options = CString::new(options.to_string())?;
    let (parent, context) = (
      Native(parent),
      Native((&mut *events as *mut Mutex<VecDeque<Value>>).cast()),
    );
    let script = concat!(
      "(",
      include_str!("../js/bridge.js"),
      ")(data=>window.webkit.messageHandlers.omapp.postMessage(data))\0"
    );
    let handle = sync_main(move || {
      Native(unsafe {
        omapp_browser_create(
          parent.get(),
          options.as_ptr(),
          script.as_ptr().cast(),
          receive,
          context.get(),
        )
      })
    })
    .get();
    Ok(Self {
      handle: NonNull::new(handle)
        .context("WebKit requires a running native app on the main thread")?,
      place: Place(std::sync::Arc::new(handle.into())),
      events,
    })
  }

  /// `scale` is as in `new()`.
  pub fn attach(&self, window: &impl HasWindowHandle, scale: f64) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
      use raw_window_handle::RawWindowHandle;
      let _ = scale;
      let RawWindowHandle::AppKit(handle) = window.window_handle()?.as_raw() else {
        bail!("Expected an AppKit window");
      };
      let (browser, parent) = (
        Native(self.handle.as_ptr()),
        Native(handle.ns_view.as_ptr()),
      );
      sync_main(move || unsafe { omapp_browser_attach(browser.get(), parent.get()) });
      Ok(())
    }
    #[cfg(target_os = "linux")]
    {
      self
        .backend
        .window
        .attach(window.window_handle()?.as_raw(), scale)
    }
    #[cfg(target_os = "windows")]
    {
      let (backend, parent) = (
        self.backend.as_ref().expect("a live browser"),
        Main(window.window_handle()?.as_raw()),
      );
      sync_main(move || {
        let parent = parent;
        backend.0.window.attach(parent.0, scale)
      })
    }
  }

  #[cfg(target_os = "macos")]
  pub fn place(&self) -> Place {
    self.place.clone()
  }

  #[cfg(target_os = "macos")]
  pub fn bounds(&self) -> [f64; 4] {
    let browser = Native(self.handle.as_ptr());
    sync_main(move || {
      let mut bounds = [0.; 4];
      unsafe { omapp_browser_read_bounds(browser.get(), bounds.as_mut_ptr()) };
      bounds
    })
  }

  pub fn set_bounds(&self, bounds: [f64; 4]) -> Result<()> {
    self.set_layout(bounds, None)
  }

  pub fn set_layout(&self, bounds: [f64; 4], anchors: Option<Vec<Option<f64>>>) -> Result<()> {
    ensure!(
      bounds.iter().all(|v| v.is_finite()) && bounds[2] >= 0. && bounds[3] >= 0.,
      "Invalid browser bounds"
    );
    #[cfg(target_os = "macos")]
    {
      let edges = anchors.map(|edges| {
        edges
          .into_iter()
          .map(|n| n.unwrap_or(f64::NAN))
          .collect::<Vec<_>>()
      });
      if let Some(edges) = &edges {
        ensure!(
          edges.len() >= 6 && (edges.len() - 6).is_multiple_of(5),
          "Invalid view anchors"
        );
      }
      let browser = Native(self.handle.as_ptr());
      let set = move || unsafe {
        omapp_browser_layout(
          browser.get(),
          bounds[0],
          bounds[1],
          bounds[2],
          bounds[3],
          edges.as_ref().map_or(std::ptr::null(), |a| a.as_ptr()),
          edges.as_ref().map_or(0, Vec::len),
        );
      };
      match off_main() {
        Some(post) => post(Box::new(set)),
        None => set(),
      }
    }
    #[cfg(not(target_os = "macos"))]
    ensure!(anchors.is_none(), "Web view anchors require macOS");
    #[cfg(target_os = "linux")]
    self.backend.window.set_bounds(bounds)?;
    #[cfg(target_os = "windows")]
    self.later(move |backend| backend.window.set_bounds(bounds))?;
    Ok(())
  }

  /// Gives `done` the pixels of the shown view as premultiplied RGBA in device pixels, or `None`. It runs on the
  /// main thread, later.
  #[cfg(not(target_os = "macos"))]
  pub fn snapshot(&self, done: impl FnOnce(Option<Snapshot>) + Send + 'static) {
    done(None);
  }

  pub fn detach(&self) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
      let browser = Native(self.handle.as_ptr());
      sync_main(move || unsafe { omapp_browser_attach(browser.get(), std::ptr::null_mut()) });
    }
    #[cfg(target_os = "linux")]
    self.backend.window.detach()?;
    #[cfg(target_os = "windows")]
    {
      let backend = self.backend.as_ref().expect("a live browser");
      sync_main(move || backend.0.window.detach())?;
    }
    Ok(())
  }

  #[cfg(target_os = "macos")]
  pub fn state(&self, key: &str) -> Result<bool> {
    let key = CString::new(key)?;
    let browser = Native(self.handle.as_ptr());
    Ok(sync_main(move || unsafe {
      omapp_browser_state(browser.get(), key.as_ptr())
    }))
  }

  pub fn command(&self, operation: &str, arguments: &Value) -> Result<()> {
    match operation {
      "loadURL" => {
        ensure!(arguments.is_string(), "Expected browser URL");
      }
      "loadHTML" => {
        ensure!(
          arguments["html"].is_string() && arguments.get("baseURL").is_none_or(Value::is_string),
          "Expected HTML and optional base URL"
        );
      }
      #[cfg(target_os = "macos")]
      "send" => ensure!(
        arguments["channel"].is_string() && arguments["args"].is_array(),
        "Expected a channel and arguments"
      ),
      "evaluate" => {
        ensure!(
          arguments["id"].is_u64() && arguments["script"].is_string(),
          "Expected evaluation id and script"
        );
      }
      "cookies.get" | "cookies.remove" => {
        ensure!(arguments["id"].is_u64(), "Expected cookie request id");
        let filter = arguments["filter"]
          .as_object()
          .context("Expected cookie filter")?;
        for name in ["name", "url", "domain", "path"] {
          ensure!(
            filter.get(name).is_none_or(Value::is_string),
            "Expected cookie filter text: {name}"
          );
        }
      }
      "cookies.set" => {
        ensure!(arguments["id"].is_u64(), "Expected cookie request id");
        let details = &arguments["details"];
        for name in ["name", "value", "url"] {
          ensure!(
            details[name].is_string(),
            "Expected cookie property: {name}"
          );
        }
        let url = url::Url::parse(details["url"].as_str().unwrap())?;
        ensure!(
          matches!(url.scheme(), "http" | "https") && url.host_str().is_some(),
          "Cookies require an HTTP URL"
        );
        for name in ["domain", "path"] {
          ensure!(
            details.get(name).is_none_or(Value::is_string),
            "Expected cookie text: {name}"
          );
        }
        for name in ["secure", "httpOnly"] {
          ensure!(
            details.get(name).is_none_or(Value::is_boolean),
            "Expected cookie boolean: {name}"
          );
        }
        ensure!(
          details
            .get("expirationDate")
            .is_none_or(|v| v.as_f64().is_some_and(f64::is_finite)),
          "Invalid cookie expiration"
        );
      }
      "clearStorage" | "cookies.flush" => {
        ensure!(arguments["id"].is_u64(), "Expected storage request id");
        ensure!(
          arguments.get("cache").is_none_or(Value::is_boolean)
            && arguments.get("storages").is_none_or(|types| {
              types
                .as_array()
                .is_some_and(|list| list.iter().all(Value::is_string))
            }),
          "Invalid storage types"
        );
      }
      "capture" => {
        ensure!(arguments["id"].is_u64(), "Expected capture id");
        if let Some(rect) = arguments.get("rect") {
          for name in ["x", "y", "width", "height"] {
            ensure!(
              rect[name]
                .as_f64()
                .is_some_and(|v| v.is_finite() && (!matches!(name, "width" | "height") || v > 0.)),
              "Invalid capture bounds"
            );
          }
        }
      }
      "zoom" => {
        ensure!(
          arguments.as_f64().is_some_and(|v| (0.25..=5.).contains(&v)),
          "Zoom must be between 0.25 and 5"
        );
      }
      "visible" => ensure!(arguments.is_boolean(), "Expected visibility boolean"),
      "appearance" => ensure!(arguments.is_string(), "Expected appearance string"),
      "edit" => ensure!(
        matches!(
          arguments.as_str(),
          Some("copy:" | "cut:" | "paste:" | "pasteAsPlainText:")
        ),
        "Unknown edit command"
      ),
      "decide" => ensure!(
        arguments["id"].is_u64()
          && (arguments["allow"].is_boolean() || arguments["allow"].is_null()),
        "Expected navigation decision"
      ),
      #[cfg(target_os = "macos")]
      "record" => ensure!(
        arguments["id"].is_u64()
          && arguments["path"]
            .as_str()
            .is_some_and(|s| s.starts_with('/') && !s.contains('\0'))
          && arguments["frameRate"]
            .as_u64()
            .is_some_and(|n| (1..=60).contains(&n)),
        "Expected an absolute output path and frame rate from 1 to 60"
      ),
      #[cfg(target_os = "macos")]
      "recordingOverlay" => ensure!(
        arguments.is_null() || arguments.is_string(),
        "Expected a PNG or null"
      ),
      #[cfg(target_os = "macos")]
      "finishRecording" => ensure!(arguments["id"].is_u64(), "Expected recording request id"),
      #[cfg(target_os = "macos")]
      "mute" | "inspector" => ensure!(arguments.is_boolean(), "Expected boolean"),
      #[cfg(target_os = "macos")]
      "viewport" => ensure!(
        arguments.is_null()
          || ["width", "height"].iter().all(|&key| arguments[key]
            .as_u64()
            .is_some_and(|n| n > 0 && n <= i32::MAX as u64)),
        "Expected a positive integer viewport size or null"
      ),
      #[cfg(target_os = "macos")]
      "exclude" => ensure!(
        arguments
          .as_array()
          .is_some_and(|rects| rects.iter().all(|rect| {
            rect["x"].is_number()
              && rect["y"].is_number()
              && rect
                .get("radius")
                .is_none_or(|r| r.as_f64().is_some_and(|n| n >= 0.))
              && rect["width"].as_f64().is_some_and(|n| n >= 0.)
              && rect["height"].as_f64().is_some_and(|n| n >= 0.)
          })),
        "Expected view rectangles"
      ),
      #[cfg(target_os = "macos")]
      "run" | "userAgent" => ensure!(arguments.is_string(), "Expected text"),
      #[cfg(target_os = "macos")]
      "reloadOrigin" | "blur" => {}
      "back" | "forward" | "reload" | "stop" | "focus" => {}
      _ => bail!("Unknown browser command: {operation}"),
    }
    #[cfg(target_os = "macos")]
    {
      let operation = CString::new(operation)?;
      let arguments = CString::new(arguments.to_string())?;
      let browser = Native(self.handle.as_ptr());
      let run = move || {
        let pointer =
          unsafe { omapp_browser_command(browser.get(), operation.as_ptr(), arguments.as_ptr()) };
        if pointer.is_null() {
          return None;
        }
        let error = unsafe { CStr::from_ptr(pointer) }
          .to_string_lossy()
          .into_owned();
        unsafe { omapp_browser_free(pointer) };
        Some(error)
      };
      match off_main() {
        Some(post) => post(Box::new(move || {
          if let Some(error) = run() {
            eprintln!("omapp: iframe: {error}");
          }
        })),
        None => {
          if let Some(error) = run() {
            bail!("{error}");
          }
        }
      }
    }
    #[cfg(target_os = "linux")]
    self.backend.command(operation, arguments)?;
    #[cfg(target_os = "windows")]
    {
      let (operation, arguments) = (operation.to_owned(), arguments.clone());
      self.later(move |backend| backend.command(&operation, &arguments))?;
    }
    Ok(())
  }

  pub fn load_url(&self, url: &str) -> Result<()> {
    self.command("loadURL", &Value::String(url.into()))
  }
  pub fn load_html(&self, html: &str, base_url: &str) -> Result<()> {
    self.command(
      "loadHTML",
      &serde_json::json!({"html":html,"baseURL":base_url}),
    )
  }
  pub fn evaluate(&self, id: u64, script: &str) -> Result<()> {
    self.command("evaluate", &serde_json::json!({"id":id,"script":script}))
  }
  pub fn poll(&self) -> Vec<Value> {
    #[cfg(target_os = "macos")]
    {
      self
        .events
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .drain(..)
        .collect()
    }
    #[cfg(target_os = "linux")]
    {
      self.backend.poll()
    }
    #[cfg(target_os = "windows")]
    {
      self.events.take()
    }
  }
}

impl Drop for Browser {
  fn drop(&mut self) {
    #[cfg(target_os = "macos")]
    {
      let (browser, place) = (Native(self.handle.as_ptr()), self.place.clone());
      let events = std::mem::take(&mut self.events);
      let destroy = move || {
        place
          .0
          .store(std::ptr::null_mut(), std::sync::atomic::Ordering::Release);
        unsafe { omapp_browser_destroy(browser.get()) };
        drop(events);
      };
      match off_main() {
        Some(post) => post(Box::new(destroy)),
        None => destroy(),
      }
    }
    // The posted calls before this one hold the view too, and main drops them first.
    #[cfg(target_os = "windows")]
    if let (Some(backend), Some(post)) = (self.backend.take(), off_main()) {
      post(Box::new(move || drop(backend)));
    }
  }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
  use super::*;

  #[test]
  fn invalid_bounds_fail_before_native_dispatch() {
    let browser = std::mem::ManuallyDrop::new(Browser {
      handle: NonNull::dangling(),
      place: Place(Default::default()),
      events: Box::default(),
    });
    assert!(browser.set_bounds([0., 0., -1., 10.]).is_err());
    assert!(browser.set_bounds([f64::NAN, 0., 1., 1.]).is_err());
  }

  type Task = Box<dyn FnOnce() + Send>;

  #[test]
  fn commands_off_main_do_not_wait_for_main() {
    static POSTED: Mutex<Option<Vec<Task>>> = Mutex::new(None);
    on_main_thread(
      |task| task(),
      |task| match &mut *POSTED.lock().unwrap() {
        Some(posted) => posted.push(task),
        None => task(),
      },
    );
    *POSTED.lock().unwrap() = Some(Vec::new());
    let browser = std::mem::ManuallyDrop::new(Browser {
      handle: NonNull::dangling(),
      place: Place(Default::default()),
      events: Box::default(),
    });
    browser.command("visible", &Value::Bool(false)).unwrap();
    browser.load_url("https://example.test/").unwrap();
    let posted = POSTED.lock().unwrap().take().unwrap();
    assert_eq!(posted.len(), 2);
    // The handle is not a view, so the tasks must never run.
    std::mem::forget(posted);
  }

  #[test]
  fn callback_preserves_message_data_and_bounds_queue() {
    let mut queue = Box::new(Mutex::new(VecDeque::<Value>::new()));
    let context = (&mut *queue as *mut Mutex<VecDeque<Value>>).cast();
    let message = CString::new(r#"{"type":"message","data":{"text":"你好"}}"#).unwrap();
    for _ in 0..4100 {
      unsafe { receive(context, message.as_ptr()) };
    }
    assert_eq!(queue.lock().unwrap().len(), 4096);
    assert_eq!(queue.lock().unwrap()[0]["data"]["text"], "你好");
    let result = CString::new(r#"{"type":"evaluation","id":7,"value":1}"#).unwrap();
    unsafe { receive(context, result.as_ptr()) };
    assert_eq!(queue.lock().unwrap().len(), 4097);
    assert_eq!(queue.lock().unwrap()[4096]["id"], 7);
  }
}
