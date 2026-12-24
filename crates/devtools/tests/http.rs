// The tools over HTTP, with a host that has no window and no JavaScript context.
use OmaDevtools as _;
use std::{
  ffi::{c_char, c_void},
  io::{Read, Write},
  net::TcpStream,
  sync::OnceLock,
  time::Duration,
};

type Done = extern "C" fn(*mut c_void, bool, *const u8, usize, *const u8, usize);

#[repr(C)]
struct Host {
  connect: extern "C" fn(usize) -> i32,
  inspect: extern "C" fn(usize, *const u8, usize) -> bool,
  messages: extern "C" fn(*mut c_void, extern "C" fn(*mut c_void, usize, *const u8, usize)),
  contexts: extern "C" fn(*mut c_void, extern "C" fn(*mut c_void, usize, u32, u64)),
  wake: extern "C" fn(u64),
  call: extern "C" fn(*mut c_void, *const u8, usize, *const u8, usize, *mut c_void, Done),
}

unsafe extern "C" {
  fn omapp_devtools_mcp_start(port: u16, host: &'static Host) -> *mut c_char;
  fn omapp_devtools_mcp_poll(app: *mut c_void) -> bool;
  fn omapp_devtools_mcp_log(line: *const u8, len: usize);
}

extern "C" fn connect(_: usize) -> i32 {
  -1
}
extern "C" fn inspect(_: usize, _: *const u8, _: usize) -> bool {
  false
}
extern "C" fn messages(_: *mut c_void, _: extern "C" fn(*mut c_void, usize, *const u8, usize)) {}
extern "C" fn contexts(_: *mut c_void, _: extern "C" fn(*mut c_void, usize, u32, u64)) {}
extern "C" fn wake(_: u64) {}
extern "C" fn call(
  _: *mut c_void,
  op: *const u8,
  len: usize,
  _: *const u8,
  _: usize,
  reply: *mut c_void,
  done: Done,
) {
  let answer: &[u8] = match unsafe { std::slice::from_raw_parts(op, len) } {
    b"cpu" => br#"{"user":0,"system":0}"#,
    b"emulate" | b"perf" => b"null",
    b"network" => br#"[{"id":1,"url":"https://example.com/"}]"#,
    b"ipc" => br#"[{"id":2,"channel":"save"}]"#,
    b"dialog" => br#"{"queued":0,"shown":[]}"#,
    b"clipboard" => br#""copied""#,
    _ => b"No window server",
  };
  done(
    reply,
    answer != b"No window server",
    answer.as_ptr(),
    answer.len(),
    std::ptr::null(),
    0,
  );
}
static HOST: Host = Host {
  connect,
  inspect,
  messages,
  contexts,
  wake,
  call,
};

const TOKEN: &str = "0123456789abcdef0123456789abcdef";

// Starts the server once, on a thread that serves the calls for the main process.
fn port() -> u16 {
  static PORT: OnceLock<u16> = OnceLock::new();
  *PORT.get_or_init(|| {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
      .unwrap()
      .local_addr()
      .unwrap()
      .port();
    let file = std::env::temp_dir().join(format!("omapp-devtools-http-{}", std::process::id()));
    std::fs::write(&file, format!("{port} {TOKEN} 0")).unwrap();
    unsafe { std::env::set_var("OMAPP_DEVTOOLS_MCP_FILE", &file) };
    let (started, ready) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
      started
        .send(unsafe { omapp_devtools_mcp_start(port, &HOST) }.is_null())
        .unwrap();
      loop {
        unsafe { omapp_devtools_mcp_poll(std::ptr::null_mut()) };
        std::thread::sleep(Duration::from_millis(5));
      }
    });
    assert!(ready.recv().unwrap());
    let _ = std::fs::remove_file(file);
    port
  })
}

// Sends a raw request and gives the status and the body of the answer.
fn raw(request: &str) -> (u16, String) {
  let port = port();
  let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
  stream
    .set_read_timeout(Some(Duration::from_secs(30)))
    .unwrap();
  let request = request.replace("Host: local", &format!("Host: 127.0.0.1:{port}"));
  stream.write_all(request.as_bytes()).unwrap();
  let mut answer = Vec::new();
  let _ = stream.read_to_end(&mut answer);
  let answer = String::from_utf8_lossy(&answer);
  let (head, body) = answer.split_once("\r\n\r\n").unwrap_or((&answer, ""));
  let status = head
    .split(' ')
    .nth(1)
    .and_then(|s| s.parse().ok())
    .unwrap_or(0);
  (status, body.to_owned())
}

fn post(body: &str) -> (u16, String) {
  raw(&format!(
    "POST /{TOKEN}/mcp HTTP/1.1\r\nHost: local\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
    body.len()
  ))
}

fn rpc(body: &str) -> serde_json::Value {
  let (status, text) = post(body);
  assert_eq!(status, 200, "{text}");
  serde_json::from_str(&text).unwrap()
}

fn tool(name: &str, body: &str) -> (bool, String) {
  let args: serde_json::Value =
    serde_json::from_str(if body.is_empty() { "{}" } else { body }).unwrap();
  let call = serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}});
  let result = rpc(&call.to_string());
  assert!(result["error"].is_null(), "{result}");
  let result = &result["result"];
  (
    result["isError"] != true,
    result["content"][0]["text"].as_str().unwrap().to_owned(),
  )
}

#[test]
fn only_local_clients_with_the_token_and_no_origin_reach_the_tools() {
  let get = |path: &str, headers: &str| {
    raw(&format!(
      "GET {path} HTTP/1.1\r\nHost: local\r\n{headers}Connection: close\r\n\r\n"
    ))
    .0
  };
  assert_eq!(get(&format!("/{TOKEN}/"), ""), 404);
  assert_eq!(get(&format!("/{TOKEN}"), ""), 404);
  assert_eq!(get(&format!("/{TOKEN}/mcp"), ""), 405);
  assert_eq!(raw(&format!("POST /{TOKEN}/windows HTTP/1.1\r\nHost: local\r\nConnection: close\r\nContent-Length: 2\r\n\r\n{{}}")).0, 404);
  assert_eq!(post("{").0, 400);
  let wrong = format!("/{}0/", &TOKEN[..TOKEN.len() - 1]);
  assert_eq!(get(&wrong, ""), 403);
  assert_eq!(get(&format!("/{}/", &TOKEN[..8]), ""), 403);
  assert_eq!(get(&format!("/{TOKEN}x/"), ""), 403);
  assert_eq!(get("/", ""), 403);
  assert_eq!(get(&format!("/{TOKEN}/"), "Origin: null\r\n"), 403);
  assert_eq!(
    get(&format!("/{TOKEN}/"), "Origin: http://localhost:3000\r\n"),
    403
  );
  let other = raw(&format!(
    "GET /{TOKEN}/ HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\r\n"
  ));
  assert_eq!(other.0, 403);
}

#[test]
fn a_huge_chunk_size_is_refused() {
  let (status, body) = raw(&format!(
    "POST /{TOKEN}/mcp HTTP/1.1\r\nHost: local\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n{{}}\r\nffffffffffffffff\r\n"
  ));
  assert_eq!((status, body.as_str()), (400, "Request is too large"));
}

#[test]
fn big_answers_are_cut_with_a_note() {
  port();
  let line = "x".repeat(200);
  for _ in 0..1000 {
    unsafe { omapp_devtools_mcp_log(line.as_ptr(), line.len()) };
  }
  let (ok, text) = tool("console", r#"{"since":0}"#);
  assert!(ok);
  assert!(text.len() < 100_200, "{}", text.len());
  assert!(
    text.ends_with("more bytes. Ask for less, for example with a selector or a slice."),
    "{}",
    &text[text.len() - 200..]
  );
}

#[test]
fn each_tool_answers_over_http_without_windows() {
  for (name, body, ok, start) in [
    ("windows", "", true, "[]"),
    (
      "console",
      r#"{"since":9999999999999999999}"#,
      true,
      "No console messages.",
    ),
    ("paint", "", false, "The app has no windows"),
    (
      "emulate",
      r#"{"color_scheme":"dark"}"#,
      true,
      "Media features set for all windows.",
    ),
    (
      "emulate",
      "{}",
      false,
      "Pass width, height, color_scheme, reduced_motion or overlay",
    ),
    (
      "evaluate",
      r#"{"expression":"1"}"#,
      false,
      "No JavaScript context for Main",
    ),
    ("execute", "", false, "Expected JavaScript code"),
    (
      "execute",
      r#"{"code":42}"#,
      false,
      "Expected JavaScript code",
    ),
    (
      "execute",
      r#"{"code":"return 1","preload":true}"#,
      false,
      "Pass a window for preload",
    ),
    (
      "execute",
      r#"{"code":"return 1"}"#,
      false,
      "No JavaScript context for Main",
    ),
    (
      "wait",
      r#"{"expression":"true"}"#,
      false,
      "No JavaScript context for Main",
    ),
    (
      "wait",
      r#"{"until":"never"}"#,
      false,
      "Pass until frame or idle",
    ),
    ("navigate", r#"{"window":1}"#, false, "No window 1"),
    (
      "debugger",
      r#"{"action":"state"}"#,
      true,
      "Running. Breakpoints: none",
    ),
    (
      "debugger",
      r#"{"action":"break","url":"a.js","line":1}"#,
      false,
      "No JavaScript context for Main",
    ),
    ("dom", "", false, "The app has no windows"),
    ("screenshot", "", false, "The app has no windows"),
    (
      "input",
      r#"{"action":"click","x":1,"y":1}"#,
      false,
      "The app has no windows",
    ),
    ("memory", "", false, "The app has no windows"),
    ("compare", "", false, "The app has no windows"),
    (
      "sample",
      r#"{"thread":"no-such-thread","duration":1000}"#,
      false,
      if cfg!(windows) {
        "The sample tool works on"
      } else {
        "No thread has no-such-thread in its name"
      },
    ),
    (
      "network",
      r#"{"body":64}"#,
      true,
      r#"[{"id":1,"url":"https://example.com/"}]"#,
    ),
    (
      "ipc",
      r#"{"window":1}"#,
      true,
      r#"[{"id":2,"channel":"save"}]"#,
    ),
    ("storage", "", false, "The app has no windows"),
    ("text", "", false, "The app has no windows"),
    // Without a main script, as in a Rust app, the native side answers them and `navigate`.
    ("dialog", "", true, r#"{"queued":0"#),
    ("clipboard", "", true, "copied"),
  ] {
    let answer = tool(name, body);
    assert!(
      answer.0 == ok && answer.1.starts_with(start),
      "{name} {body}: {answer:?}"
    );
  }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[inline(never)]
fn busy_probe(stop: &std::sync::atomic::AtomicBool) {
  while !stop.load(std::sync::atomic::Ordering::Relaxed) {
    std::hint::black_box(0);
  }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn sample_gives_demangled_rust_names() {
  let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
  let flag = stop.clone();
  let thread = std::thread::Builder::new()
    .name("demangle-probe".into())
    .spawn(move || busy_probe(&flag))
    .unwrap();
  let (status, report) = tool("sample", r#"{"thread":"demangle-probe","duration":1000}"#);
  stop.store(true, std::sync::atomic::Ordering::Relaxed);
  thread.join().unwrap();
  assert!(status, "{report}");
  assert!(report.contains("http::busy_probe  (in "), "{report}");
  assert!(
    !report.contains("_ZN") && !report.contains("_R"),
    "{report}"
  );
}

#[test]
fn mcp_clients_list_and_call_the_tools() {
  let init = rpc(
    r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
  );
  assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
  let list = rpc(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
  let names: Vec<_> = list["result"]["tools"]
    .as_array()
    .unwrap()
    .iter()
    .map(|tool| tool["name"].as_str().unwrap().to_owned())
    .collect();
  assert_eq!(names.len(), 22, "{names:?}");
  for params in [
    r#"{"name":"missing"}"#,
    r#"{"name":"windows","arguments":[]}"#,
  ] {
    let call = rpc(&format!(
      r#"{{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{params}}}"#
    ));
    assert_eq!(call["error"]["code"], -32602);
  }
  let call = rpc(
    r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"evaluate","arguments":{"expression":"1"}}}"#,
  );
  assert_eq!(call["result"]["isError"], true);
  let call = rpc(
    r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"windows","arguments":{}}}"#,
  );
  assert_eq!(call["result"]["content"][0]["text"], "[]");
  assert_eq!(
    post(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).0,
    202
  );
}

#[test]
fn profiles_are_exclusive_and_timed_profiles_save_records() {
  let status = || {
    let (ok, text) = tool("profile", r#"{"action":"status"}"#);
    assert!(ok, "{text}");
    serde_json::from_str::<serde_json::Value>(&text).unwrap()
  };
  for args in [
    r#"{"action":"stop"}"#,
    r#"{"duration":0}"#,
    r#"{"action":"start","duration":20}"#,
    r#"{"duration":60001}"#,
  ] {
    assert!(!tool("profile", args).0);
  }
  assert!(tool("profile", r#"{"action":"start"}"#).0);
  assert_eq!(status()["timed"], false);
  assert!(!tool("profile", r#"{"duration":10}"#).0);
  assert!(tool("profile", r#"{"action":"stop"}"#).0);

  let path = std::env::temp_dir().join(format!("omapp-records-{}.json", std::process::id()));
  let args = serde_json::json!({"duration":500, "records":path}).to_string();
  let timed = std::thread::spawn(move || tool("profile", &args));
  while status()["timed"] != true {
    assert!(!timed.is_finished());
    std::thread::sleep(Duration::from_millis(5));
  }
  assert!(!tool("profile", r#"{"action":"stop"}"#).0);
  let (ok, report) = timed.join().unwrap();
  assert!(
    ok && report.starts_with("Profiled ") && report.contains("Wrote 0 records"),
    "{report}"
  );
  assert_eq!(status()["running"], false);
  let data: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
  std::fs::remove_file(path).unwrap();
  assert_eq!(data["records"], serde_json::json!([]));
}
