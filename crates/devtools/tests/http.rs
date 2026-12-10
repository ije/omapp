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
  fn omapp_devtools_mcp_logs(logs: *const u8, len: usize);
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
    _ => b"No window server",
  };
  done(
    reply,
    answer.starts_with(b"{"),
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

fn tool(name: &str, body: &str) -> (u16, String) {
  raw(&format!(
    "POST /{TOKEN}/{name} HTTP/1.1\r\nHost: local\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
    body.len()
  ))
}

#[test]
fn only_local_clients_with_the_token_and_no_origin_reach_the_tools() {
  let get = |path: &str, headers: &str| {
    raw(&format!(
      "GET {path} HTTP/1.1\r\nHost: local\r\n{headers}Connection: close\r\n\r\n"
    ))
    .0
  };
  assert_eq!(get(&format!("/{TOKEN}/"), ""), 200);
  assert_eq!(get(&format!("/{TOKEN}"), ""), 200);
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
    "POST /{TOKEN}/console HTTP/1.1\r\nHost: local\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n{{}}\r\nffffffffffffffff\r\n"
  ));
  assert_eq!((status, body.as_str()), (400, "Request is too large"));
}

#[test]
fn big_answers_are_cut_with_a_note() {
  port();
  let line = "x".repeat(200);
  let logs = format!(
    "[{}]",
    vec![format!(r#"{{"method":"Runtime.consoleAPICalled","params":{{"type":"log","text":"{line}","context":"main"}}}}"#); 1000].join(",")
  );
  unsafe { omapp_devtools_mcp_logs(logs.as_ptr(), logs.len()) };
  let (status, text) = tool("console", r#"{"since":0}"#);
  assert_eq!(status, 200);
  assert!(text.len() < 100_200, "{}", text.len());
  assert!(
    text.ends_with("more bytes. Ask for less, for example with a selector or a slice."),
    "{}",
    &text[text.len() - 200..]
  );
}
