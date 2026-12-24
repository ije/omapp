mod debug;
mod profile;
mod source_map;

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use debug::{debugger, location, name, state};
use profile::{profile, profile_thread, sample};
use serde_json::{Value, json};
use source_map::{SourceMap, compact};
use std::{
  cell::{OnceCell, RefCell},
  collections::{BTreeMap, HashMap, VecDeque},
  ffi::{CString, c_char, c_void},
  io::{BufRead, BufReader, IoSlice, Read, Write},
  net::{TcpListener, TcpStream},
  rc::Rc,
  sync::{
    Mutex, MutexGuard, OnceLock, PoisonError,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    mpsc,
  },
  time::{Duration, Instant},
};

// The reply, ok, JSON value or error text, and an optional PNG.
type Done = extern "C" fn(*mut c_void, bool, *const u8, usize, *const u8, usize);

#[repr(C)]
pub struct Host {
  connect: extern "C" fn(usize) -> i32,
  inspect: extern "C" fn(usize, *const u8, usize) -> bool,
  messages: extern "C" fn(*mut c_void, extern "C" fn(*mut c_void, usize, *const u8, usize)),
  contexts: extern "C" fn(*mut c_void, extern "C" fn(*mut c_void, usize, u32, u64)),
  wake: extern "C" fn(u64),
  call: extern "C" fn(*mut c_void, *const u8, usize, *const u8, usize, *mut c_void, Done),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Role {
  Main,
  Preload(u64),
  Renderer(u64),
}

struct Answer {
  value: Value,
  image: Option<Vec<u8>>,
}

impl From<Value> for Answer {
  fn from(value: Value) -> Self {
    Self { value, image: None }
  }
}

type Reply = mpsc::Sender<Result<Answer>>;
type Waiter = Box<dyn FnOnce(Result<Value>)>;

struct Call {
  tool: String,
  args: Value,
  reply: Reply,
}

struct Pause {
  seq: u64,
  thread: Option<u64>,
  role: Role,
  at: String,
}

struct Posted {
  result: mpsc::Receiver<Result<Answer>>,
  thread: Option<u64>,
  seq: u64,
}

struct Script {
  url: String,
  // A source map URL, or for a big inline map only its sources and mappings as JSON. Parsing takes it.
  raw: RefCell<String>,
  map: OnceCell<Option<Rc<SourceMap>>>,
}

#[derive(Default)]
struct Session {
  scripts: HashMap<String, Script>,
  breakpoints: Vec<(String, String)>,
  watches: Vec<String>,
  debugging: bool,
}

struct Profile {
  tracked: Vec<(usize, String)>,
  attached: Vec<usize>,
  // When the samples were last taken from JSC.
  taken: Instant,
  error: Option<String>,
}

#[derive(Default)]
struct State {
  next: u64,
  // Only ids that `request` waits for. Other answers are dropped.
  responses: HashMap<u64, Option<Result<Value, String>>>,
  waiting: HashMap<u64, (Instant, Waiter)>,
  sessions: HashMap<usize, Session>,
  paused: Option<(usize, Value)>,
  stepping: Option<Reply>,
  profile: Option<Profile>,
  samples: Vec<(usize, Value)>,
}

static HOST: OnceLock<&'static Host> = OnceLock::new();
static MAIN: OnceLock<mpsc::Sender<Call>> = OnceLock::new();
static PAGES: Mutex<BTreeMap<u64, mpsc::Sender<Call>>> = Mutex::new(BTreeMap::new());
static PAUSES: Mutex<Vec<Pause>> = Mutex::new(Vec::new());
static PAUSE_SEQ: AtomicU64 = AtomicU64::new(0);
// Main code and all pages share one thread, whose page key is 0.
static ONE_THREAD: AtomicBool = AtomicBool::new(false);
type Record = (u64, bool, Box<[u64]>);
// The last 1000 console messages, the number of the newest one, and the newest one that `console` without
// `since` gave.
static LOGS: Mutex<(VecDeque<String>, u64, u64)> = Mutex::new((VecDeque::new(), 0, 0));

thread_local! {
    static CHANNEL: OnceCell<(mpsc::Receiver<Call>, u64)> = const { OnceCell::new() };
    static MAIN_CHANNEL: OnceCell<mpsc::Receiver<Call>> = const { OnceCell::new() };
    static STATE: RefCell<State> = RefCell::default();
    // The records of the profile on this thread: the window, whether it is a layout outside of a frame, and the
    // values of `renderer::perf::names`, which `NAMES` holds.
    static FRAMES: RefCell<Option<Vec<Record>>> = const { RefCell::new(None) };
    static NAMES: RefCell<String> = const { RefCell::new(String::new()) };
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
  mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

const PAUSED: &str = "The app is paused in the debugger. Resume it with the debugger tool first";

// Pages can redefine globals, so this formatter uses only syntax and builtins it checks itself.
const SHOW: &str = r#"function(){const seen=new WeakSet(),plain=(v,d)=>{if(typeof v==='bigint')return v+'n';if(typeof v==='symbol'||v===undefined)return String(v);if(typeof v==='function')return`[Function ${v.name||'(anonymous)'}]`;if(v===null||typeof v!=='object')return v;if(typeof Node==='function'&&v instanceof Node)return String(v.outerHTML??v.textContent??'').slice(0,4000);if(v instanceof Error)return`${v.name}: ${v.message}`+(v.stack?'\n'+v.stack:'');if(v instanceof Date)return v.toISOString();if(seen.has(v))return'[Circular]';if(d>4)return Array.isArray(v)?`[Array(${v.length})]`:`[${v.constructor?.name??'Object'}]`;seen.add(v);if(v instanceof Map||v instanceof Set||Array.isArray(v)||ArrayBuffer.isView(v))return Array.from(v).slice(0,100).map(e=>plain(e,d+1));const o={};for(const k of Object.keys(v).slice(0,100)){try{o[k]=plain(v[k],d+1)}catch{o[k]='[Thrown]'}}return o},show=v=>{const p=plain(v,0),s=typeof p==='string'?p:JSON.stringify(p)??String(p);return s.length>120&&typeof p==='object'?JSON.stringify(p,null,1):s};return this instanceof Promise?this.then(show,e=>{throw show(e)}):show(this)}"#;

// A client must name this token as the first part of each path. `omapp dev` keeps the port and the token in the
// file of OMAPP_DEVTOOLS_MCP_FILE, so they stay the same when the app starts again.
static TOKEN: OnceLock<String> = OnceLock::new();
static URL: OnceLock<String> = OnceLock::new();
// Connections that showed the token, and the ones that did not yet, by id with the time of their accept. A new
// connection pushes out the old ones without the token, so they cannot take the place of the developer's tools.
static CLIENTS: AtomicUsize = AtomicUsize::new(0);
type Strangers = VecDeque<(u64, TcpStream)>;
static STRANGERS: Mutex<Strangers> = Mutex::new(VecDeque::new());

#[unsafe(no_mangle)]
pub extern "C" fn omapp_devtools_mcp_start(port: u16, host: &'static Host) -> *mut c_char {
  let _ = HOST.set(host);
  let start = || -> Result<()> {
    let file = std::env::var_os("OMAPP_DEVTOOLS_MCP_FILE");
    let saved = file
      .as_ref()
      .and_then(|file| std::fs::read_to_string(file).ok())
      .and_then(|text| {
        let mut parts = text.split_whitespace();
        let (port, token) = (parts.next()?.parse().ok()?, parts.next()?.to_owned());
        Some((port, token, parts.next()?.parse().ok()?))
      });
    let now = || {
      std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as u64)
    };
    let fresh = saved.is_none();
    let (port, token, first) = match saved {
      Some(saved) => saved,
      None => {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes)
          .map_err(|error| anyhow!("Cannot create an MCP token: {error}"))?;
        (port, format!("{:032x}", u128::from_le_bytes(bytes)), now())
      }
    };
    // Console numbers count from 1000 for each millisecond since the first start, so the numbers of a new
    // start come after the old ones and `since` stays right.
    let base = now().saturating_sub(first) * 1000;
    *lock(&LOGS) = (VecDeque::new(), base, base);
    let listener = TcpListener::bind(("127.0.0.1", port))
      .with_context(|| format!("Cannot start the devtools MCP server on port {port}"))?;
    let port = listener.local_addr()?.port();
    if let Some(file) = file.filter(|_| fresh) {
      let mut options = std::fs::OpenOptions::new();
      #[cfg(unix)]
      std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
      let mut saved = options.write(true).create(true).truncate(true).open(file)?;
      saved.write_all(format!("{port} {token} {first}").as_bytes())?;
    }
    let url = format!("http://127.0.0.1:{port}/{token}/mcp");
    let _ = URL.set(url.clone());
    let _ = TOKEN.set(token);
    let (main, calls) = mpsc::channel();
    MAIN_CHANNEL.with(|channel| channel.set(calls)).ok();
    let _ = MAIN.set(main);
    std::thread::Builder::new()
      .name("omapp-mcp".into())
      .spawn(move || {
        for (id, stream) in (0u64..).zip(listener.incoming().flatten()) {
          let Ok(copy) = stream.try_clone() else {
            continue;
          };
          let mut strangers = lock(&STRANGERS);
          if strangers.len() >= 64
            && let Some((_, mut old)) = strangers.pop_front()
          {
            let _ = old.set_write_timeout(Some(Duration::from_millis(100)));
            let text = b"Too many connections";
            let _ = respond(
              &mut old,
              "503 Service Unavailable",
              "text/plain",
              text,
              true,
            );
            let _ = old.shutdown(std::net::Shutdown::Both);
          }
          strangers.push_back((id, copy));
          drop(strangers);
          let spawned = std::thread::Builder::new()
            .name("omapp-mcp-client".into())
            .spawn(move || {
              let mut known = false;
              let _ = serve(stream, id, &mut known);
              if known {
                CLIENTS.fetch_sub(1, Ordering::AcqRel);
              }
              lock(&STRANGERS).retain(|(other, _)| *other != id);
            });
          if spawned.is_err() {
            lock(&STRANGERS).retain(|(other, _)| *other != id);
          }
        }
      })?;
    println!("omapp: devtools MCP server at {url}");
    Ok(())
  };
  match start() {
    Ok(()) => std::ptr::null_mut(),
    Err(error) => CString::new(format!("{error:#}"))
      .unwrap_or_default()
      .into_raw(),
  }
}

#[unsafe(no_mangle)]
pub extern "C" fn omapp_devtools_mcp_install(key: u64) {
  let (sender, calls) = mpsc::channel();
  lock(&PAGES).insert(key, sender);
  CHANNEL.with(|channel| channel.set((calls, key))).ok();
  if MAIN_CHANNEL.with(|channel| channel.get().is_some()) {
    ONE_THREAD.store(true, Ordering::Release);
  }
}

#[unsafe(no_mangle)]
pub extern "C" fn omapp_devtools_mcp_uninstall() {
  if let Some(key) = CHANNEL.with(|channel| channel.get().map(|(_, key)| *key)) {
    lock(&PAGES).remove(&key);
  }
}

fn respond(
  stream: &mut TcpStream,
  status: &str,
  kind: &str,
  body: &[u8],
  close: bool,
) -> Result<()> {
  let head = format!(
    "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n{}{}\r\n",
    body.len(),
    if status.starts_with("405") {
      "Allow: POST\r\n"
    } else {
      ""
    },
    if close { "Connection: close\r\n" } else { "" }
  );
  let mut parts = [IoSlice::new(head.as_bytes()), IoSlice::new(body)];
  let mut parts = &mut parts[..];
  while !parts.is_empty() {
    let written = stream.write_vectored(parts)?;
    ensure!(written > 0, "The client closed the connection");
    IoSlice::advance_slices(&mut parts, written);
  }
  Ok(())
}

// A connection that must end its reads by a deadline and within a count of bytes.
struct Head(TcpStream, Option<(Instant, usize)>);

impl Read for Head {
  fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
    let Some((deadline, bytes)) = &mut self.1 else {
      return self.0.read(buffer);
    };
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
      return Err(std::io::ErrorKind::TimedOut.into());
    }
    if *bytes == 0 {
      return Err(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "Request head is too large",
      ));
    }
    self.0.set_read_timeout(Some(left))?;
    let len = buffer.len().min(*bytes);
    let read = self.0.read(&mut buffer[..len])?;
    *bytes -= read;
    Ok(read)
  }
}

fn serve(mut stream: TcpStream, id: u64, known: &mut bool) -> Result<()> {
  const LIMIT: usize = 64 << 20;
  stream.set_nodelay(true)?;
  stream.set_write_timeout(Some(Duration::from_secs(60)))?;
  let token = TOKEN.get().map_or("", String::as_str);
  // Without the token, the whole request head must come within 3 seconds of the accept, and in 64 KB.
  let mut reader = BufReader::new(Head(
    stream.try_clone()?,
    Some((Instant::now() + Duration::from_secs(3), 64 << 10)),
  ));
  let local = |host: &str| {
    let host = host
      .rsplit_once(':')
      .filter(|(_, port)| port.bytes().all(|byte| byte.is_ascii_digit()));
    matches!(
      host.map_or("", |(host, _)| host),
      "127.0.0.1" | "localhost" | "[::1]"
    )
  };
  loop {
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
      return Ok(());
    }
    if line.trim().is_empty() {
      continue;
    }
    let mut parts = line.split_whitespace();
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let (mut length, mut chunked, mut bad) = (0usize, false, false);
    let (mut allowed, mut close, mut expect) = (true, false, false);
    let mut host = None;
    loop {
      let mut header = String::new();
      if reader.read_line(&mut header)? == 0 {
        return Ok(());
      }
      let header = header.trim_end();
      if header.is_empty() {
        break;
      }
      let Some((name, value)) = header.split_once(':') else {
        continue;
      };
      let value = value.trim();
      match name.trim().to_ascii_lowercase().as_str() {
        "content-length" => match value.parse() {
          Ok(value) => length = value,
          Err(_) => bad = true,
        },
        "transfer-encoding" => match value.eq_ignore_ascii_case("chunked") {
          true => chunked = true,
          false => bad = true,
        },
        // Web pages can reach localhost, so the host must be local. A browser names the page's origin
        // with every POST, and tool clients send none, so a request with an origin is from a page:
        // also a page of another local server, which must not call tools either.
        "host" => allowed &= host.replace(local(value)).is_none(),
        "origin" => allowed = false,
        "connection" => close = value.eq_ignore_ascii_case("close"),
        "expect" => expect = value.eq_ignore_ascii_case("100-continue"),
        _ => {}
      }
    }
    // Compare all bytes of the token, so the time of an answer does not tell how many were right.
    let path = path.split('?').next().unwrap_or("");
    let given = path.as_bytes().get(1..=token.len()).unwrap_or(&[]);
    let same = given.len() == token.len()
      && path.starts_with('/')
      && std::hint::black_box(
        given
          .iter()
          .zip(token.as_bytes())
          .fold(0, |diff, (a, b)| diff | (a ^ b)),
      ) == 0;
    allowed &= host == Some(true);
    let path = match same.then(|| &path[1 + token.len()..]) {
      Some("") if allowed => "/",
      Some(path) if allowed && path.starts_with('/') => path,
      _ => {
        let text = b"Only local clients with the URL that the app printed may connect";
        return respond(&mut stream, "403 Forbidden", "text/plain", text, true);
      }
    };
    if !*known {
      if CLIENTS.fetch_add(1, Ordering::AcqRel) >= 16 {
        CLIENTS.fetch_sub(1, Ordering::AcqRel);
        let text = b"Too many connections";
        return respond(
          &mut stream,
          "503 Service Unavailable",
          "text/plain",
          text,
          true,
        );
      }
      lock(&STRANGERS).retain(|(other, _)| *other != id);
      *known = true;
      reader.get_mut().1 = None;
      stream.set_read_timeout(Some(Duration::from_secs(60)))?;
    }
    if bad || length > LIMIT {
      let (status, text) = match bad {
        true => (
          "400 Bad Request",
          "Invalid Content-Length or Transfer-Encoding",
        ),
        false => ("413 Content Too Large", "Request is too large"),
      };
      return respond(&mut stream, status, "text/plain", text.as_bytes(), true);
    }
    if expect {
      stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
    }
    let mut body = Vec::new();
    let read = if chunked {
      (|| -> Result<()> {
        loop {
          let mut size = String::new();
          ensure!(reader.read_line(&mut size)? > 0, "Unexpected end of body");
          let size = usize::from_str_radix(size.split(';').next().unwrap_or("").trim(), 16)?;
          if size == 0 {
            break;
          }
          ensure!(size <= LIMIT - body.len(), "Request is too large");
          let start = body.len();
          body.resize(start + size, 0);
          reader.read_exact(&mut body[start..])?;
          let mut end = String::new();
          reader.read_line(&mut end)?;
          ensure!(end.trim().is_empty(), "Invalid chunk");
        }
        loop {
          let mut trailer = String::new();
          if reader.read_line(&mut trailer)? == 0 || trailer.trim().is_empty() {
            return Ok(());
          }
        }
      })()
    } else {
      body.resize(length, 0);
      reader.read_exact(&mut body).map_err(Into::into)
    };
    if let Err(error) = read {
      return respond(
        &mut stream,
        "400 Bad Request",
        "text/plain",
        format!("{error:#}").as_bytes(),
        true,
      );
    }
    let (status, kind, response) = match (method, path) {
      ("POST", "/mcp") => match serde_json::from_slice::<Value>(&body) {
        Ok(request) => match rpc(&request) {
          Some(response) => (
            "200 OK",
            "application/json",
            response.to_string().into_bytes(),
          ),
          None => ("202 Accepted", "text/plain", Vec::new()),
        },
        Err(error) => (
          "400 Bad Request",
          "application/json",
          json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":error.to_string()}})
            .to_string()
            .into_bytes(),
        ),
      },
      // No server-sent event stream: MCP clients expect 405 for GET.
      (_, "/mcp") => ("405 Method Not Allowed", "text/plain", Vec::new()),
      _ => ("404 Not Found", "text/plain", b"Not found".to_vec()),
    };
    respond(&mut stream, status, kind, &response, close)?;
    if close {
      return Ok(());
    }
  }
}

const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

fn rpc(request: &Value) -> Option<Value> {
  let id = &request["id"];
  let error = |code: i32, message: &str| {
    Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}}))
  };
  if request["jsonrpc"] != "2.0" || !(id.is_null() || id.is_string() || id.is_number()) {
    return error(-32600, "Invalid request");
  }
  let Some(method) = request["method"].as_str() else {
    if request.get("result").is_some() || request.get("error").is_some() {
      return None;
    }
    return error(-32600, "Expected a method");
  };
  request.get("id")?;
  let params = &request["params"];
  if !params.is_null() && !params.is_object() {
    return error(-32602, "Expected an object for params");
  }
  let result = match method {
    "initialize" => json!({
        "protocolVersion": VERSIONS.iter().find(|version| params["protocolVersion"] == **version).unwrap_or(&VERSIONS[0]),
        "capabilities": {"tools": {}},
        "serverInfo": {"name": "omapp-devtools", "version": env!("CARGO_PKG_VERSION")},
        "instructions": "Debug the running app. Use `windows` to find window ids. Use `evaluate` for expressions and `execute` for JavaScript with await and return. Without `window`, execute targets main. Evaluate and debugger target main or follow a paused page. Profile covers main and all windows. Lines and columns are 1-based and refer to source files.",
    }),
    "ping" => json!({}),
    "tools/list" => json!({"tools": tools()}),
    "tools/call" => {
      let Some(name) = params["name"].as_str() else {
        return error(-32602, "Expected a tool name");
      };
      if !tools()
        .as_array()
        .unwrap()
        .iter()
        .any(|tool| tool["name"] == name)
      {
        return error(-32602, &format!("Unknown tool: {name}"));
      }
      let args = match params.get("arguments") {
        None => json!({}),
        Some(args) if args.is_object() => args.clone(),
        _ => return error(-32602, "Expected an object for tool arguments"),
      };
      match call(name, args) {
        Ok(Answer {
          value,
          image: Some(image),
        }) => json!({"content": [
            {"type": "image", "data": base64::Engine::encode(&base64::engine::general_purpose::STANDARD, image), "mimeType": "image/png"},
            {"type": "text", "text": value},
        ]}),
        Ok(Answer {
          value: Value::String(text),
          ..
        }) => json!({"content": [{"type": "text", "text": text}]}),
        Ok(Answer { value, .. }) => {
          json!({"content": [{"type": "text", "text": value.to_string()}]})
        }
        Err(error) => {
          json!({"content": [{"type": "text", "text": format!("{error:#}")}], "isError": true})
        }
      }
    }
    method => return error(-32601, &format!("Unknown method: {method}")),
  };
  Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

fn call(tool: &str, args: Value) -> Result<Answer> {
  let mut answer = match tool {
    "console" => console(&args).map(Answer::from),
    "sample" => sample(&args).map(|text| Value::from(text).into()),
    "compare" => compare(&args).map(|text| Value::from(text).into()),
    "windows" => windows(&args),
    "execute" => {
      let mut args = args;
      let Value::String(code) = args["code"].take() else {
        bail!("Expected JavaScript code");
      };
      args["expression"] = format!("(async()=>{{\n{code}\n}})()").into();
      route(tool, args)
    }
    "profile" => profile(&args),
    "memory" if args["window"].is_null() && args["snapshot"] != true => memory_all(&args),
    "wait" => {
      let timeout = Duration::from_millis(args["timeout"].as_u64().unwrap_or(5000).min(60_000));
      let started = Instant::now();
      let mut args = args;
      if let Some(until) = args["until"].as_str() {
        let window = match args["window"].as_u64() {
          Some(id) => format!("__omapp.BrowserWindow.fromId({id})"),
          None => "__omapp.BrowserWindow.getAllWindows().sort((a,b)=>a.id-b.id)[0]".into(),
        };
        // A frame that a capture waits for has all changes before it. Idle is a window whose pixels stay the
        // same for 100 ms.
        let check = match until {
          "frame" => "await c.capturePage();return true",
          "idle" => &format!(
            "let last=(await c.capturePage()).toPNG();for(const end=Date.now()+{};Date.now()<end;){{await new Promise(r=>setTimeout(r,100));const shot=(await c.capturePage()).toPNG();if(shot.equals(last))return true;last=shot}}return false",
            timeout.as_millis().min(20_000)
          ),
          _ => bail!("Pass until frame or idle"),
        };
        let expression = format!(
          "(async()=>{{const c=({window})?.webContents;if(!c)throw 'No window';{check}}})()"
        );
        args = json!({"expression": expression});
      }
      while route("wait", args.clone())?.value != "true" {
        ensure!(
          started.elapsed() < timeout,
          "The condition is still false after {} ms",
          timeout.as_millis()
        );
        std::thread::sleep(Duration::from_millis(50));
      }
      Ok(Value::from("Done").into())
    }
    "emulate" => {
      let mut text = String::new();
      if args["color_scheme"].is_string() || args["reduced_motion"].is_string() {
        desktop_now(std::ptr::null_mut(), "emulate", &args)?;
        text += "Media features set for all windows.";
      }
      if args["width"].is_number() || args["height"].is_number() {
        let window = match args["window"].as_u64() {
          Some(id) => format!("__omapp.BrowserWindow.fromId({id})"),
          None => "__omapp.BrowserWindow.getAllWindows().sort((a,b)=>a.id-b.id)[0]".into(),
        };
        let (width, height) = (args["width"].as_f64(), args["height"].as_f64());
        // Answers when the page sees the new size.
        let expression = format!(
          "(async()=>{{const w={window};if(!w)throw 'No window';const [a,b]=w.getContentSize(),c=w.webContents,size=()=>c.executeJavaScript('innerWidth+\"x\"+innerHeight');w.setContentSize(Math.round({}??a),Math.round({}??b));const [x,y]=w.getContentSize();for(let n=0;n<50&&await size()!==x+'x'+y;n++)await new Promise(r=>setTimeout(r,20));return 'Window '+w.id+' viewport: '+await size()}})()",
          json!(width),
          json!(height)
        );
        let answer = dispatch("evaluate", json!({"expression": expression}), None)?;
        text = format!("{} {text}", answer.value.as_str().unwrap_or_default());
      }
      if let Some(on) = args["overlay"].as_bool() {
        route("overlay", json!({"window": args["window"], "on": on}))?;
        text += if on {
          " Debug overlays on."
        } else {
          " Debug overlays off."
        };
      }
      ensure!(
        !text.is_empty(),
        "Pass width, height, color_scheme, reduced_motion or overlay"
      );
      Ok(Value::from(text.trim_end()).into())
    }
    "storage" | "dialog" => match tool {
      "dialog" => {
        let answers = json!(args["answers"].as_array().cloned().unwrap_or_default());
        let expression = format!("({DIALOG})({answers},{})", args["off"] == true);
        dispatch("evaluate", json!({"expression": expression}), None)
          .or_else(|error| rust_main(error, tool, &args))
      }
      _ => route(tool, args),
    }
    .map(|answer| match &answer.value {
      Value::String(text) => serde_json::from_str::<Value>(text).map_or(answer, Answer::from),
      _ => answer,
    }),
    "clipboard" => {
      let expression = match args["text"].as_str() {
        Some(text) => format!("__omapp.clipboard.writeText({}),'Written'", json!(text)),
        None => "__omapp.clipboard.readText()".into(),
      };
      dispatch("evaluate", json!({"expression": expression}), None)
        .or_else(|error| rust_main(error, tool, &args))
    }
    "network" | "ipc" => desktop_now(std::ptr::null_mut(), tool, &args).map(Answer::from),
    "navigate" => {
      let window = args["window"].as_u64().context("Expected a window id")?;
      let load = match args["url"].as_str() {
        Some(url) => format!("c.loadURL({})", json!(url)),
        None => "new Promise((ok,no)=>{const done=()=>{c.off('did-fail-load',fail);ok()},fail=(e,code,text)=>{c.off('did-finish-load',done);no(text)};c.once('did-finish-load',done);c.once('did-fail-load',fail);c.reload()})".into(),
      };
      let expression = format!(
        "(async()=>{{const w=__omapp.BrowserWindow.fromId({window});if(!w)throw 'No window {window}';const c=w.webContents;await {load};return c.getURL()}})()"
      );
      dispatch("evaluate", json!({"expression": expression}), None).or_else(|error| {
        // A Rust main has no JavaScript, so the page thread loads the page and the tool waits for its end.
        if !error.to_string().contains("No JavaScript context for Main") {
          return Err(error);
        }
        let loads = route("navigate", args.clone())?.value["loads"].clone();
        let started = Instant::now();
        loop {
          let state = route("navigate", json!({"window": window, "since": loads}))?.value;
          if state["loads"].as_u64() > loads.as_u64() {
            if let Some(error) = state["error"].as_str() {
              bail!("{error}");
            }
            return Ok(state["url"].clone().into());
          }
          ensure!(
            started.elapsed() < Duration::from_secs(30),
            "The page did not load"
          );
          std::thread::sleep(Duration::from_millis(20));
        }
      })
    }
    _ => route(tool, args),
  }?;
  // Big answers fill the context of an agent.
  const LIMIT: usize = 100_000;
  let text = match &answer.value {
    Value::String(text) if text.len() > LIMIT => text.clone(),
    Value::Array(_) | Value::Object(_) => Some(answer.value.to_string())
      .filter(|text| text.len() > LIMIT)
      .unwrap_or_default(),
    _ => String::new(),
  };
  if !text.is_empty() {
    let cut = text.floor_char_boundary(LIMIT);
    answer.value = format!(
      "{}\n… The answer is cut at {LIMIT} bytes, {} more bytes. Ask for less, for example with a selector or a slice.",
      &text[..cut],
      text.len() - cut
    )
    .into();
  }
  Ok(answer)
}

// Sends a call to the thread of its context.
fn route(tool: &str, mut args: Value) -> Result<Answer> {
  if matches!(tool, "debugger" | "evaluate" | "execute") {
    if let Some(preload) = args.get("preload") {
      ensure!(preload.is_boolean(), "Expected a boolean for preload");
      ensure!(
        preload != true || args["window"].is_u64(),
        "Pass a window for preload"
      );
    }
    if let Some(frame) = args.get("frame") {
      ensure!(
        frame.as_u64().is_some_and(|index| index <= u32::MAX as u64),
        "Expected a non-negative frame index"
      );
    }
    if tool == "execute" && args["window"].is_null() {
      return dispatch(tool, args, None);
    }
  }
  let main_wait = tool == "wait" && args["selector"].is_null();
  if (tool == "evaluate" || tool == "debugger" || main_wait) && args["window"].is_null() {
    // While only pages are paused, evaluate and the stepping actions follow the paused context.
    let follow = tool == "evaluate"
      || matches!(
        args["action"].as_str(),
        Some("state" | "resume" | "step_over" | "step_into" | "step_out")
      );
    let pauses = lock(&PAUSES);
    let page = pauses
      .iter()
      .all(|pause| pause.role != Role::Main)
      .then(|| {
        pauses.iter().find_map(|pause| match pause.role {
          Role::Preload(id) => Some((id, true)),
          Role::Renderer(id) => Some((id, false)),
          Role::Main => None,
        })
      })
      .flatten()
      .filter(|_| follow);
    drop(pauses);
    let Some((window, preload)) = page else {
      return dispatch(tool, args, None);
    };
    args["window"] = window.into();
    args["preload"] = preload.into();
  }
  let pages = lock(&PAGES);
  let key = match args["window"].as_u64() {
    // Key 0 is a page thread that serves every window.
    Some(_) if pages.contains_key(&0) => 0,
    Some(window) if pages.contains_key(&window) => window,
    Some(window) => bail!("No window {window}"),
    None if !args["window"].is_null() => bail!("No window {}", args["window"]),
    None => *pages.keys().next().context("The app has no windows")?,
  };
  drop(pages);
  dispatch(tool, args, Some(key))
}

// The page of a window, or one element of it, against headless Chrome. The code is the one of the Chrome diff
// runner, which runs in node and reads the page of omapp from this server.
fn compare(args: &Value) -> Result<String> {
  let window = match args["window"].as_u64() {
    Some(window) => window,
    None => windows(&Value::Null)?.value[0]["id"]
      .as_u64()
      .context("The app has no windows")?,
  };
  let timeout = args["timeout"]
    .as_u64()
    .unwrap_or(60_000)
    .clamp(1000, 300_000);
  let tolerance = args["tolerance"].as_f64().unwrap_or(1.);
  let mut input = json!({"server": URL.get(), "window": window, "selector": args["selector"], "tolerance": tolerance, "timeout": timeout});
  if let Some(chrome) = args["chrome"].as_str() {
    input["chrome"] = chrome.into();
  }
  let code = format!(
    "{}\ncompare({input}).then(report => process.stdout.write(JSON.stringify(report), () => process.exit(0)), error => process.stderr.write('omapp-compare: ' + error.message, () => process.exit(1)))\n",
    include_str!("../../../scripts/chrome.mjs")
  );
  let mut node = std::process::Command::new("node")
    .args(["--input-type=module", "-"])
    .stdin(std::process::Stdio::piped())
    .stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::piped())
    .spawn()
    .context("The compare tool needs Node.js on the PATH")?;
  node
    .stdin
    .take()
    .context("No stdin")?
    .write_all(code.as_bytes())?;
  // Each step of the script has the timeout, so it ends by itself. This deadline only stops a script that hangs.
  let read = |pipe: Option<Box<dyn Read + Send>>| {
    std::thread::spawn(move || {
      let mut bytes = Vec::new();
      pipe.map(|mut pipe| pipe.read_to_end(&mut bytes));
      bytes
    })
  };
  let stdout = read(node.stdout.take().map(|pipe| Box::new(pipe) as _));
  let stderr = read(node.stderr.take().map(|pipe| Box::new(pipe) as _));
  let limit = Duration::from_millis(timeout * 3 + 10_000);
  let deadline = Instant::now() + limit;
  let status = loop {
    if let Some(status) = node.try_wait()? {
      break status;
    }
    if Instant::now() > deadline {
      let _ = node.kill();
      let _ = node.wait();
      bail!("The compare did not end in {} s", limit.as_secs());
    }
    std::thread::sleep(Duration::from_millis(20));
  };
  let (stdout, stderr) = (
    stdout.join().unwrap_or_default(),
    stderr.join().unwrap_or_default(),
  );
  let stderr = String::from_utf8_lossy(&stderr);
  let error = stderr
    .split_once("omapp-compare: ")
    .map_or(&*stderr, |(_, error)| error);
  ensure!(status.success(), "{}", error.trim());
  let report: Value = serde_json::from_slice(&stdout)?;
  let (diffs, boxes) = (
    report["diffs"].as_array().cloned().unwrap_or_default(),
    &report["boxes"],
  );
  let mut text = format!(
    "{}: {} of {boxes} boxes differ by more than {} px. ",
    report["chrome"].as_str().unwrap_or("Chrome"),
    diffs.len(),
    tolerance
  );
  text += &match report["pixels"].as_f64() {
    Some(pixels) => format!("{pixels}% of the pixels differ by more than 32 in a channel.\n"),
    None => format!(
      "The screenshots have other sizes: omapp {}, Chrome {}.\n",
      report["sizes"][0], report["sizes"][1]
    ),
  };
  for diff in diffs.iter().take(50) {
    text += &format!(
      "{}  Chrome {}  omapp {}\n",
      diff[0].as_str().unwrap_or(""),
      diff[1],
      diff[2]
    );
  }
  if diffs.len() > 50 {
    text += &format!("{} more.\n", diffs.len() - 50);
  }
  if let Some(path) = args["save"].as_str() {
    let png = base64::Engine::decode(
      &base64::engine::general_purpose::STANDARD,
      report["png"].as_str().unwrap_or(""),
    )?;
    std::fs::write(path, png).with_context(|| format!("Cannot write {path}"))?;
    text += &format!("Wrote the Chrome screenshot to {path}\n");
  }
  Ok(text)
}

fn windows(args: &Value) -> Result<Answer> {
  let keys: Vec<u64> = lock(&PAGES).keys().copied().collect();
  let posted: Vec<_> = keys
    .into_iter()
    .map(|key| (key, post("windows", args.clone(), Some(key))))
    .collect();
  let started = Instant::now();
  let (mut list, mut failed) = (Vec::new(), None);
  for (key, posted) in posted {
    let timeout = Duration::from_secs(2).saturating_sub(started.elapsed());
    match posted.and_then(|posted| wait(posted, timeout)) {
      Ok(Answer {
        value: Value::Array(windows),
        ..
      }) => list.extend(windows),
      Ok(_) => {}
      // A busy or paused page still shows up, without its details.
      Err(error) if key != 0 => list.push(json!({"id": key, "error": format!("{error:#}")})),
      Err(error) => failed = Some(error),
    }
  }
  if let Some(error) = failed.filter(|_| list.is_empty()) {
    return Err(error);
  }
  list.sort_by_key(|window| window["id"].as_u64());
  Ok(Value::from(list).into())
}

fn dispatch(tool: &str, args: Value, key: Option<u64>) -> Result<Answer> {
  wait(post(tool, args, key)?, Duration::from_secs(30))
}

fn post(tool: &str, args: Value, key: Option<u64>) -> Result<Posted> {
  let (reply, result) = mpsc::channel();
  let seq = PAUSE_SEQ.load(Ordering::Acquire);
  let sender = match key {
    None => MAIN.get().context("The app has quit")?.clone(),
    Some(key) => lock(&PAGES)
      .get(&key)
      .cloned()
      .context("The window is closed")?,
  };
  sender
    .send(Call {
      tool: tool.into(),
      args,
      reply,
    })
    .map_err(|_| anyhow!("The app has quit"))?;
  (host().wake)(key.unwrap_or(u64::MAX));
  let thread = key.or_else(|| ONE_THREAD.load(Ordering::Acquire).then_some(0));
  Ok(Posted {
    result,
    thread,
    seq,
  })
}

fn wait(posted: Posted, timeout: Duration) -> Result<Answer> {
  let started = Instant::now();
  loop {
    match posted.result.recv_timeout(Duration::from_millis(100)) {
      Ok(value) => return value,
      Err(mpsc::RecvTimeoutError::Disconnected) => bail!("The app has quit"),
      Err(_) if started.elapsed() > timeout => {
        bail!(
          "No answer after {} seconds. The app may be busy, or its window hidden",
          timeout.as_secs_f32().round()
        )
      }
      Err(_) => {
        // This call itself may have hit a breakpoint, and then only the debugger tool can answer.
        let at = lock(&PAUSES)
          .iter()
          .find(|pause| pause.seq > posted.seq && pause.thread == posted.thread)
          .map(|pause| pause.at.clone());
        if let Some(at) = at {
          if let Ok(value) = posted.result.try_recv() {
            return value;
          }
          bail!(
            "The app paused in the debugger at {at}. Use the debugger tool to inspect or resume it"
          );
        }
      }
    }
  }
}

const TOOLS: &str = r#"[
  {"name": "windows", "description": "Lists the open windows with their ids, titles, URLs and bounds.", "inputSchema": {"type": "object", "properties": {}}},
  {"name": "evaluate", "description": "Runs JavaScript in the main process or a page and returns the result. Promises are awaited. While the debugger is paused in that context, it runs in the selected call frame.", "inputSchema": {"type": "object", "properties": {
    "window": {"type": "integer", "description": "Window id from `windows`. Omit for the main process."},
    "preload": {"type": "boolean", "description": "Use the preload context of the window."},
    "expression": {"type": "string"},
    "frame": {"type": "integer", "minimum": 0, "maximum": 4294967295, "description": "Call frame index while paused. Default 0."}
  }, "required": ["expression"]}},
  {"name": "execute", "description": "Runs JavaScript as an async function in the main process, a page or its preload. Use await for asynchronous work and return for the result. Use evaluate while paused.", "inputSchema": {"type": "object", "properties": {
    "window": {"type": "integer", "description": "Window id from `windows`. Omit for the main process."},
    "preload": {"type": "boolean", "description": "Use the preload context of the window."},
    "code": {"type": "string", "description": "JavaScript function body, for example: const title = document.title; return {title}"}
  }, "required": ["code"]}},
  {"name": "screenshot", "description": "Captures a window, or one element of it, as PNG.", "inputSchema": {"type": "object", "properties": {
    "window": {"type": "integer", "description": "Window id from `windows`. Defaults to the first window."},
    "selector": {"type": "string", "description": "CSS selector of the element to crop to."},
    "device_pixels": {"type": "boolean", "description": "Keep device pixels instead of CSS pixels."}
  }}},
  {"name": "dom", "description": "Returns the HTML of the page or of the first element that matches a selector, with its bounding box and computed styles. `shadow` is the HTML of its open shadow root.", "inputSchema": {"type": "object", "properties": {
    "window": {"type": "integer", "description": "Window id from `windows`. Defaults to the first window."},
    "selector": {"type": "string", "description": "CSS selector. `>>>` goes into a shadow root, like `my-app >>> button`."},
    "styles": {"description": "true for all computed styles, or a list of property names.", "anyOf": [{"type": "boolean"}, {"type": "array", "items": {"type": "string"}}]},
    "max_length": {"type": "integer", "description": "Maximum length of the HTML and of the shadow root HTML. Default 20000."},
    "rules": {"type": "boolean", "description": "Also list the CSS rules that match the element, in sheet order, with the at-rules around them, and its style attribute."}
  }}},
  {"name": "wait", "description": "Waits until an element matches a selector in a page, a JavaScript condition is true, or the window drew a frame or is idle. Promises are awaited.", "inputSchema": {"type": "object", "properties": {
    "window": {"type": "integer", "description": "Window id from `windows`. A selector defaults to the first window, an expression to the main process."},
    "preload": {"type": "boolean", "description": "Use the preload context of the window."},
    "selector": {"type": "string"},
    "expression": {"type": "string"},
    "until": {"type": "string", "enum": ["frame", "idle"], "description": "Wait until the window drew a frame with all changes before this call, or until its pixels stay the same for 100 ms."},
    "timeout": {"type": "integer", "description": "Milliseconds, at most 60000. Default 5000."}
  }}},
  {"name": "navigate", "description": "Loads a URL in a window, or reloads its page, and answers the URL when the page has loaded. Uses the main process JavaScript.", "inputSchema": {"type": "object", "properties": {
    "window": {"type": "integer", "description": "Window id from `windows`."},
    "url": {"type": "string", "description": "An app:, file: or data:text/html URL. Omit to reload."}
  }, "required": ["window"]}},
  {"name": "emulate", "description": "Resizes the content of a window, and sets the media features of all windows until the app quits or they are set to `system`.", "inputSchema": {"type": "object", "properties": {
    "window": {"type": "integer", "description": "Window id from `windows`. Defaults to the first window."},
    "width": {"type": "number", "description": "Content width in CSS pixels."},
    "height": {"type": "number", "description": "Content height in CSS pixels."},
    "color_scheme": {"type": "string", "enum": ["light", "dark", "system"], "description": "prefers-color-scheme."},
    "reduced_motion": {"type": "string", "enum": ["reduce", "no-preference", "system"], "description": "prefers-reduced-motion."},
    "overlay": {"type": "boolean", "description": "Debug overlays of the window: each frame shows its damage regions in red and the boxes that it built in blue, and `windows` gives them in `state.overlay` (damage in device pixels, built boxes as [x, y, width, height] in CSS pixels)."}
  }}},
  {"name": "input", "description": "Sends real mouse and keyboard input to a window: click, move, press, pressed_move and release for a paced drag, drag (from x, y to to_x, to_y), drop (paths or data dragged from another app, from x, y to to_x, to_y, canceled with leave), scroll, pinch (a trackpad pinch by scale), key (for example `enter`, `cmd-a`, `shift-tab`) or type (text into the focused element).", "inputSchema": {"type": "object", "properties": {
    "window": {"type": "integer", "description": "Window id from `windows`. Defaults to the first window."},
    "action": {"type": "string", "enum": ["click", "move", "press", "pressed_move", "release", "drag", "drop", "scroll", "pinch", "key", "type"]},
    "selector": {"type": "string", "description": "Element to point at. Its center is used."},
    "x": {"type": "number"},
    "y": {"type": "number"},
    "button": {"type": "string", "enum": ["left", "right", "middle"]},
    "modifiers": {"type": "string", "description": "Keys held during a mouse, scroll or drop action, for example `shift` or `cmd-shift`."},
    "count": {"type": "integer", "description": "Click count. 2 is a double click."},
    "key": {"type": "string"},
    "text": {"type": "string"},
    "to_x": {"type": "number"},
    "to_y": {"type": "number"},
    "paths": {"type": "array", "items": {"type": "string"}, "description": "Files that a drop action carries."},
    "data": {"type": "object", "additionalProperties": {"type": "string"}, "description": "Data that a drop action without files carries, by type like `text/plain` or `text/html`. `image/png` is base64."},
    "leave": {"type": "boolean", "description": "A drop action leaves the window instead of dropping."},
    "hold": {"type": "boolean", "description": "A drop action stays over the window, to look at the page during the drag."},
    "pressure": {"type": "number", "description": "Makes the pointer a pen with this pressure from 0 to 1."},
    "tilt_x": {"type": "number", "description": "The tilt of a pen in degrees."},
    "tilt_y": {"type": "number"},
    "scale": {"type": "number", "description": "The scale of one trackpad pinch step, like 1.1 to zoom in."},
    "delta_x": {"type": "number"},
    "delta_y": {"type": "number"},
    "lines": {"type": "boolean", "description": "Scroll deltas are mouse wheel lines instead of trackpad pixels."},
    "phase": {"type": "string", "enum": ["began", "changed", "ended", "momentum", "momentum_ended"], "description": "Where a trackpad scroll is in its gesture. With it, the scroll reaches its offset over the next frames. Without it, the box bounces back 100 ms after the last scroll."}
  }, "required": ["action"]}},
  {"name": "network", "description": "Lists the last 1000 requests of fetch, XHR, EventSource, WebSocket and remote images and fonts since the server started: method, URL, status, content type, bytes sent and received, start and duration in ms. A request with no duration still runs, or its body was not read.", "inputSchema": {"type": "object", "properties": {
    "window": {"type": "integer", "description": "Only the requests of this window. Main process requests and images and fonts have no window."},
    "since": {"type": "integer", "description": "Only the requests after this id."},
    "body": {"type": "integer", "description": "Add the first bytes of each response body as text, at most 8192."},
    "clear": {"type": "boolean", "description": "Remove the requests after this answer."}
  }}},
  {"name": "ipc", "description": "Lists the last 1000 bridge messages since the server started: IPC between main and preload scripts (`kind` event, invoke, sync, reply, post, port, release), and contextBridge calls between a page and its preload (`kind` call and reply). Each has its time in ms, `from` and `to` (main, preload:<window> or renderer:<window>), `channel` (the IPC channel, or the function id of a call), and `size` in bytes.", "inputSchema": {"type": "object", "properties": {
    "window": {"type": "integer", "description": "Only the messages to or from this window."},
    "since": {"type": "integer", "description": "Only the messages after this id."},
    "clear": {"type": "boolean", "description": "Remove the messages after this answer."}
  }}},
  {"name": "storage", "description": "Reads localStorage, sessionStorage, the cookies of document.cookie, and the IndexedDB databases with the record count of each store, of a page. Can first set, remove or clear keys of one area.", "inputSchema": {"type": "object", "properties": {
    "window": {"type": "integer", "description": "Window id from `windows`. Defaults to the first window."},
    "area": {"type": "string", "enum": ["local", "session", "cookie"], "description": "The area that set, remove and clear change."},
    "set": {"type": "object", "description": "Keys and values to write, like {\"theme\": \"dark\"}."},
    "remove": {"type": "array", "items": {"type": "string"}, "description": "Keys to remove."},
    "clear": {"type": "boolean", "description": "Remove all keys of the area first."}
  }}},
  {"name": "text", "description": "Returns the visible text of a page in layout order: one line of text for each row on the screen, from top to bottom, each with the x and y of its start in CSS pixels.", "inputSchema": {"type": "object", "properties": {
    "window": {"type": "integer", "description": "Window id from `windows`. Defaults to the first window."}
  }}},
  {"name": "dialog", "description": "Stubs the file dialogs and message boxes of `dialog`, page alert, confirm and prompt, and <input type=file>, so that no dialog stops the app. Each dialog takes the next queued answer, or cancels when the queue is empty, and shows nothing. Answers the count of queued answers and the dialogs that showed since the last call.", "inputSchema": {"type": "object", "properties": {
    "answers": {"type": "array", "items": {"type": "object"}, "description": "Answers to queue, like {\"paths\": [\"/tmp/a.txt\"]} for an open dialog, {\"path\": \"/tmp/b.txt\"} for a save dialog, {\"response\": 1, \"checkbox\": true, \"text\": \"input of prompt\"} for a message box, or {\"canceled\": true}."},
    "off": {"type": "boolean", "description": "Remove the stub: dialogs show again."}
  }}},
  {"name": "clipboard", "description": "Reads the text of the system clipboard, or writes `text` to it.", "inputSchema": {"type": "object", "properties": {
    "text": {"type": "string", "description": "Text to write."}
  }}},
  {"name": "console", "description": "Returns console messages and uncaught errors from all contexts. Each message starts with its number. Without `since`, it gives the messages after the last call without `since`.", "inputSchema": {"type": "object", "properties": {
    "since": {"type": "integer", "description": "Give only the messages after this number, and leave the messages of the calls without `since` as they are. Use it when more clients read the console."}
  }}},
  {"name": "memory", "description": "Reports process memory, the JavaScript heaps of the main process and the windows, and for each window its DOM arena slots, its native parts (box tree, text cache, scene, GPU textures) and the sizes of its collections with node keys, as [length, capacity, bytes]. Can collect garbage first or write a heap snapshot.", "inputSchema": {"type": "object", "properties": {
    "window": {"type": "integer", "description": "Window id from `windows`. Omit for all windows and a total."},
    "gc": {"type": "boolean", "description": "Run a full garbage collection first."},
    "snapshot": {"type": "boolean", "description": "Write a Web Inspector heap snapshot file and summarize it by class. The next snapshot replaces the file, and it is removed when the app quits."}
  }}},
  {"name": "paint", "description": "First and largest contentful paint (fcp and lcp) in ms from page load, or null before paint. startup measures ms from app launch by the CLI to the window's first contentful paint. size is the visible area in square CSS pixels of the largest text block or image. type is text or image. LCP is final after input or scrolling.", "inputSchema": {"type": "object", "properties": {
    "window": {"type": "integer", "description": "Window id from `windows`. Defaults to the first window."}
  }}},
  {"name": "profile", "description": "Profiles JavaScript (sampling, all contexts), the frames of each window with the time of each stage and the counts of their work, the layouts that scripts force outside of frames, and process CPU. Pass `duration`, or `action` start and later stop. Use status to check a recording.", "inputSchema": {"type": "object", "properties": {
    "records": {"type": "string", "description": "A file. With stop or duration, write the stage times and counts of each frame and layout there as JSON."},
    "action": {"type": "string", "enum": ["start", "stop", "status"]},
    "duration": {"type": "integer", "minimum": 1, "maximum": 60000, "description": "Milliseconds to profile, at most 60000."},
    "cpuprofile": {"type": "string", "description": "A folder. With stop or duration, write the JavaScript samples of each thread there as a call tree, like main.cpuprofile, which Chrome DevTools and speedscope open."}
  }}},
  {"name": "sample", "description": "Samples the native code of the app (macOS: the `sample` command, Linux: a signal each millisecond) and gives the functions with the most self time in the render threads, or in the threads with `thread` in their name. Names need symbols: a release build shows addresses only, and `cargo build --profile profiling` keeps the names. On Linux the names come from `llvm-addr2line` or `addr2line`.", "inputSchema": {"type": "object", "properties": {
    "duration": {"type": "integer", "description": "Milliseconds, 1000 to 30000. Default 3000."},
    "thread": {"type": "string", "description": "Part of the thread names. Default omapp-render."},
    "top": {"type": "integer", "description": "The number of functions. Default 30."}
  }}},
  {"name": "compare", "description": "Compares a window, or one element of it, with headless Chrome: the page as it shows now, without its scripts and with all its style rules, loads in Chrome at the same viewport. Gives the boxes whose rects differ and the percent of pixels that differ. Needs Node.js and chrome-headless-shell 156 (npx @puppeteer/browsers install chrome-headless-shell@156.0.8078.80 --path ~/.cache/puppeteer).", "inputSchema": {"type": "object", "properties": {
    "window": {"type": "integer", "description": "Window id from `windows`. Defaults to the first window."},
    "selector": {"type": "string", "description": "Compare only this element and the elements in it."},
    "tolerance": {"type": "number", "description": "CSS pixels a rect can be off. Default 1."},
    "chrome": {"type": "string", "description": "The path of chrome-headless-shell. Default: version 156.0.8078.80 in ~/.cache/puppeteer."},
    "save": {"type": "string", "description": "A file to write the Chrome screenshot to, as PNG."},
    "timeout": {"type": "integer", "description": "Milliseconds for each step, like the start of Chrome or one of its answers, 1000 to 300000. Default 60000."}
  }}},
  {"name": "debugger", "description": "JavaScript debugger. Actions: break (set a breakpoint at url and line, or a logpoint with log), clear (remove breakpoint id, or all), watch (add an expression that state shows in the selected frame), unwatch (remove expression, or all), pause, resume, step_over, step_into, step_out, state (call stack and variables when paused), exceptions (pause on `none`, `uncaught` or `all`). Once used, `debugger` statements in that context pause too. Use evaluate to read values in a paused frame.", "inputSchema": {"type": "object", "properties": {
    "window": {"type": "integer", "description": "Window id from `windows`. Omit for the main process."},
    "preload": {"type": "boolean", "description": "Use the preload context of the window."},
    "action": {"type": "string", "enum": ["break", "clear", "watch", "unwatch", "pause", "resume", "step_over", "step_into", "step_out", "state", "exceptions"]},
    "url": {"type": "string", "description": "Source file path or script URL."},
    "line": {"type": "integer", "minimum": 1, "maximum": 2147483647},
    "column": {"type": "integer", "minimum": 1, "maximum": 2147483647},
    "condition": {"type": "string", "description": "JavaScript condition for the breakpoint."},
    "log": {"type": "string", "description": "Makes a logpoint: the arguments of a console.log call, like `'x is', x`, which runs there without a pause."},
    "expression": {"type": "string", "description": "Expression for watch and unwatch."},
    "id": {"type": "string", "description": "Breakpoint id for clear."},
    "frame": {"type": "integer", "minimum": 0, "maximum": 4294967295, "description": "Call frame whose variables `state` lists. Default 0."},
    "state": {"type": "string", "enum": ["none", "uncaught", "all"]}
  }, "required": ["action"]}}
]"#;

fn tools() -> &'static Value {
  static PARSED: OnceLock<Value> = OnceLock::new();
  PARSED.get_or_init(|| serde_json::from_str(TOOLS).unwrap())
}

fn next(wait: bool) -> Option<Call> {
  let take = |calls: &mpsc::Receiver<Call>| {
    if wait {
      calls.recv_timeout(Duration::from_millis(50)).ok()
    } else {
      calls.try_recv().ok()
    }
  };
  CHANNEL
    .with(|channel| channel.get().and_then(|(calls, _)| take(calls)))
    .or_else(|| MAIN_CHANNEL.with(|channel| channel.get().and_then(take)))
}

fn settle_step() {
  if STATE.with_borrow(|state| state.paused.is_none())
    && let Some(reply) = STATE.with_borrow_mut(|state| state.stepping.take())
  {
    let _ = reply.send(Ok(
      Value::from("Resumed. The code finished without pausing again.").into(),
    ));
  }
}

#[unsafe(no_mangle)]
pub extern "C" fn omapp_devtools_mcp_poll(app: *mut c_void) -> bool {
  if app.is_null() && !MAIN_CHANNEL.with(|channel| channel.get().is_some()) {
    return false;
  }
  pump();
  settle_step();
  // Warning: JSC's sampler keeps each sampled function, and all objects that it reaches, alive until it gives its
  // samples. Removed DOM trees then outlived each GC of a long profile.
  let due = STATE.with_borrow_mut(|state| {
    let profile = (state.profile.as_mut())
      .filter(|profile| profile.taken.elapsed() >= Duration::from_secs(1))?;
    profile.taken = Instant::now();
    Some(
      profile
        .tracked
        .iter()
        .map(|(ctx, _)| *ctx)
        .collect::<Vec<_>>(),
    )
  });
  for ctx in due.into_iter().flatten() {
    let refresh = request(ctx, "ScriptProfiler.stopTracking", json!({})).and_then(|_| {
      request(
        ctx,
        "ScriptProfiler.startTracking",
        json!({"includeSamples": true}),
      )
    });
    if let Err(error) = refresh {
      STATE.with_borrow_mut(|state| {
        if let Some(profile) = state.profile.as_mut() {
          profile
            .error
            .get_or_insert_with(|| format!("JavaScript sampling interrupted: {error:#}"));
        }
      });
    }
  }
  let mut ran = false;
  while let Some(call) = if app.is_null() {
    MAIN_CHANNEL.with(|channel| channel.get()?.try_recv().ok())
  } else {
    next(false)
  } {
    ran = true;
    run(call, app);
  }
  ran
}

/// # Safety
/// `line` is a UTF-8 message of `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_devtools_mcp_log(line: *const u8, len: usize) {
  let text = String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(line, len) });
  let mut state = lock(&LOGS);
  if state.0.len() == 1000 {
    state.0.pop_front();
  }
  state.1 += 1;
  let number = state.1;
  state.0.push_back(format!("{number} {text}"));
}

// About 9 minutes at 120 frames per second, for a profile that nobody stops.
const FRAME_LIMIT: usize = 1 << 16;
// About 65 s of busy JavaScript in one thread, at one sample each ms.
const SAMPLE_LIMIT: usize = 1 << 16;

fn add_samples(state: &mut State, ctx: usize, mut samples: Value) {
  let data = match state.samples.iter_mut().find(|(found, _)| *found == ctx) {
    Some((_, data)) => data,
    None => {
      state.samples.push((ctx, json!({"stackTraces": []})));
      &mut state.samples.last_mut().unwrap().1
    }
  };
  if let (Some(all), Value::Array(more)) = (
    data["stackTraces"].as_array_mut(),
    samples["stackTraces"].take(),
  ) {
    all.extend(
      more
        .into_iter()
        .take(SAMPLE_LIMIT.saturating_sub(all.len())),
    );
  }
}

/// # Safety
/// `names` and `values` are valid for their lengths.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_devtools_mcp_frame(
  window: u64,
  reflow: bool,
  names: *const u8,
  names_len: usize,
  values: *const u64,
  len: usize,
) {
  FRAMES.with_borrow_mut(|frames| {
    if let Some(frames) = frames.as_mut().filter(|frames| frames.len() < FRAME_LIMIT) {
      if frames.is_empty() {
        let names = unsafe { std::slice::from_raw_parts(names, names_len) };
        NAMES.set(String::from_utf8_lossy(names).into_owned());
      }
      let values = unsafe { std::slice::from_raw_parts(values, len) };
      frames.push((window, reflow, values.into()));
    }
  });
}

/// # Safety
/// Runs while JSC is paused in `ctx`, and dispatches protocol messages until JSC sets `done`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_devtools_mcp_paused(ctx: usize, done: *mut bool) {
  pump();
  let thread = CHANNEL.with(|channel| channel.get().map(|(_, key)| *key));
  if thread.is_none() && !MAIN_CHANNEL.with(|channel| channel.get().is_some()) {
    let _ = send(ctx, "Debugger.resume", json!({}));
    return;
  }
  if let Some(reply) = STATE.with_borrow_mut(|state| state.stepping.take()) {
    let _ = reply.send(state(&json!({})).map(Answer::from));
  }
  let at = STATE.with_borrow(|state| {
    let (_, paused) = state.paused.as_ref()?;
    let frame = &paused["callFrames"][0];
    Some(format!(
      "{} in {} ({})",
      location(state, &frame["location"]),
      name(frame),
      paused["reason"].as_str().unwrap_or("pause")
    ))
  });
  let role = contexts()
    .into_iter()
    .find_map(|(found, role)| (found == ctx).then_some(role))
    .unwrap_or(Role::Main);
  let seq = PAUSE_SEQ.fetch_add(1, Ordering::AcqRel) + 1;
  lock(&PAUSES).push(Pause {
    seq,
    thread,
    role,
    at: at.unwrap_or_else(|| "a statement".into()),
  });
  // JSC sets `done` while a dispatched message runs, so read it again each time.
  while !unsafe { std::ptr::read_volatile(done) } {
    if let Some(call) = next(true) {
      run(call, std::ptr::null_mut());
    }
    pump();
  }
  lock(&PAUSES).retain(|pause| pause.seq != seq);
  STATE.with_borrow_mut(|state| state.paused = None);
}

fn run(Call { tool, args, reply }: Call, app: *mut c_void) {
  let result = match tool.as_str() {
    "windows" | "screenshot" | "input" | "memory" | "overlay" | "paint" if app.is_null() => {
      Err(anyhow!(PAUSED))
    }
    "navigate" if app.is_null() => Err(anyhow!(PAUSED)),
    "windows" | "overlay" | "navigate" | "paint" => {
      desktop(app, &tool, &args, reply.clone());
      Ok(None)
    }
    "execute" if STATE.with_borrow(|state| state.paused.is_some()) => Err(anyhow!(PAUSED)),
    "evaluate" | "execute" => evaluate(&args, &reply),
    "wait" => (|| {
      let mut args = args.clone();
      let check = match (args["selector"].as_str(), args["expression"].as_str()) {
        (Some(selector), None) => format!("!!({FIND})({})", json!(selector)),
        (None, Some(expression)) => format!("Promise.resolve({expression}\n).then(Boolean)"),
        _ => bail!("Pass a selector or an expression"),
      };
      if args["selector"].is_string() {
        args["window"] = window(&args)?.into();
      }
      args["expression"] = check.into();
      evaluate(&args, &reply)
    })(),
    "storage" | "text" => (|| {
      let mut args = args.clone();
      let script = if tool == "storage" { STORAGE } else { TEXT };
      args["expression"] = format!("({script})({args})").into();
      args["window"] = window(&args)?.into();
      args["preload"] = false.into();
      evaluate(&args, &reply)
    })(),
    "screenshot" => screenshot(&args, app, &reply),
    "dom" => dom(&args).map(Some),
    "input" => input(&args, app, &reply),
    "memory" => memory(&args, app, &reply),
    "profile" => profile_thread(&args, app).map(Some),
    "debugger" => debugger(&args, &reply),
    _ => Err(anyhow!("Unknown tool: {tool}")),
  };
  match result {
    Ok(Some(value)) => drop(reply.send(Ok(value.into()))),
    Ok(None) => {}
    Err(error) => drop(reply.send(Err(error))),
  }
}

fn host() -> &'static Host {
  HOST.get().expect("The devtools MCP server is not started")
}

fn desktop(app: *mut c_void, op: &str, args: &Value, reply: Reply) {
  extern "C" fn done(
    reply: *mut c_void,
    ok: bool,
    data: *const u8,
    len: usize,
    image: *const u8,
    image_len: usize,
  ) {
    let reply = unsafe { Box::from_raw(reply.cast::<Reply>()) };
    let data = unsafe { std::slice::from_raw_parts(data, len) };
    let _ = reply.send(if ok {
      serde_json::from_slice(data)
        .map(|value| Answer {
          value,
          image: (!image.is_null())
            .then(|| unsafe { std::slice::from_raw_parts(image, image_len) }.to_vec()),
        })
        .map_err(Into::into)
    } else {
      Err(anyhow!("{}", String::from_utf8_lossy(data)))
    });
  }
  let args = args.to_string();
  let reply = Box::into_raw(Box::new(reply)).cast();
  (host().call)(
    app,
    op.as_ptr(),
    op.len(),
    args.as_ptr(),
    args.len(),
    reply,
    done,
  );
}

// A Rust main has no JavaScript, so its native dialogs and the system clipboard answer these tools.
fn rust_main(error: anyhow::Error, tool: &str, args: &Value) -> Result<Answer> {
  match error.to_string().contains("No JavaScript context for Main") {
    true => desktop_now(std::ptr::null_mut(), tool, args).map(Answer::from),
    false => Err(error),
  }
}

fn desktop_now(app: *mut c_void, op: &str, args: &Value) -> Result<Value> {
  let (reply, result) = mpsc::channel();
  desktop(app, op, args, reply);
  result
    .try_recv()
    .with_context(|| format!("{op} did not answer"))?
    .map(|answer| answer.value)
}

fn contexts() -> Vec<(usize, Role)> {
  extern "C" fn push(list: *mut c_void, ctx: usize, role: u32, id: u64) {
    let list = unsafe { &mut *list.cast::<Vec<(usize, Role)>>() };
    list.push((
      ctx,
      match role {
        0 => Role::Main,
        1 => Role::Preload(id),
        _ => Role::Renderer(id),
      },
    ));
  }
  let mut list = Vec::new();
  (host().contexts)((&raw mut list).cast(), push);
  list
}

fn context(role: Role) -> Option<usize> {
  contexts()
    .into_iter()
    .find_map(|(ctx, found)| (found == role).then_some(ctx))
}

fn inspector_messages() -> Vec<(usize, Value)> {
  extern "C" fn push(list: *mut c_void, ctx: usize, message: *const u8, len: usize) {
    let list = unsafe { &mut *list.cast::<Vec<(usize, Value)>>() };
    let message = unsafe { std::slice::from_raw_parts(message, len) };
    if let Ok(message) = serde_json::from_slice(message) {
      list.push((ctx, message));
    }
  }
  let mut list = Vec::new();
  (host().messages)((&raw mut list).cast(), push);
  list
}

fn connect_inspector(ctx: usize) -> Result<bool> {
  match (host().connect)(ctx) {
    0 => Ok(false),
    1 => Ok(true),
    _ => {
      bail!("Cannot inspect the JavaScript context. It closed, or JavaScriptCore has no inspector")
    }
  }
}

fn inspect(ctx: usize, message: &str) -> Result<()> {
  ensure!(
    (host().inspect)(ctx, message.as_ptr(), message.len()),
    "The JavaScript context is closed"
  );
  Ok(())
}

fn pump() {
  for (ctx, mut message) in inspector_messages() {
    if let Some(id) = message["id"].as_u64() {
      let result = match message.get("error") {
        Some(error) => Err(
          error["message"]
            .as_str()
            .unwrap_or("Inspector error")
            .to_owned(),
        ),
        None => Ok(message["result"].take()),
      };
      match STATE.with_borrow_mut(|state| state.waiting.remove(&id)) {
        Some((_, done)) => done(result.map_err(anyhow::Error::msg)),
        None => STATE.with_borrow_mut(|state| {
          if let Some(slot) = state.responses.get_mut(&id) {
            *slot = Some(result);
          }
        }),
      }
      continue;
    }
    let method = match message["method"].take() {
      Value::String(method) => method,
      _ => continue,
    };
    let params = &mut message["params"];
    STATE.with_borrow_mut(|state| match method.as_str() {
      "Debugger.scriptParsed" => {
        let raw = params["sourceMapURL"].take();
        if let (Some(session), Some(id)) =
          (state.sessions.get_mut(&ctx), params["scriptId"].as_str())
        {
          let mut raw = match raw {
            Value::String(url) => url,
            _ => String::new(),
          };
          if raw.len() > 64 << 10 {
            raw = compact(&raw).unwrap_or_default();
          }
          session.scripts.insert(
            id.into(),
            Script {
              url: params["url"].as_str().unwrap_or("").into(),
              raw: RefCell::new(raw),
              map: OnceCell::new(),
            },
          );
        }
      }
      "Debugger.paused" => state.paused = Some((ctx, params.take())),
      "Debugger.resumed" => state.paused = None,
      "ScriptProfiler.trackingComplete" => add_samples(state, ctx, params["samples"].take()),
      _ => {}
    });
  }
  // Waiters for promises that never settle would stay forever.
  let expired: Vec<Waiter> = STATE.with_borrow_mut(|state| {
    if state.waiting.is_empty() {
      return Vec::new();
    }
    let old: Vec<u64> = state
      .waiting
      .iter()
      .filter(|(_, (since, _))| since.elapsed() > Duration::from_secs(120))
      .map(|(id, _)| *id)
      .collect();
    old
      .iter()
      .filter_map(|id| state.waiting.remove(id).map(|(_, done)| done))
      .collect()
  });
  for done in expired {
    done(Err(anyhow!("The promise did not settle")));
  }
}

fn send(ctx: usize, method: &str, params: Value) -> Result<u64> {
  if connect_inspector(ctx)? {
    STATE.with_borrow_mut(|state| state.sessions.remove(&ctx));
  }
  let id = STATE.with_borrow_mut(|state| {
    state.next += 1;
    state.next
  });
  inspect(
    ctx,
    &json!({"id": id, "method": method, "params": params}).to_string(),
  )?;
  Ok(id)
}

fn request(ctx: usize, method: &str, params: Value) -> Result<Value> {
  let id = send(ctx, method, params)?;
  STATE.with_borrow_mut(|state| state.responses.insert(id, None));
  pump();
  STATE
    .with_borrow_mut(|state| state.responses.remove(&id).flatten())
    .with_context(|| format!("{method} did not answer"))?
    .map_err(anyhow::Error::msg)
}

fn request_later(ctx: usize, method: &str, params: Value, done: Waiter) -> Result<()> {
  let id = send(ctx, method, params)?;
  STATE.with_borrow_mut(|state| state.waiting.insert(id, (Instant::now(), done)));
  pump();
  Ok(())
}

fn attach(ctx: usize) -> Result<()> {
  if !connect_inspector(ctx)? && STATE.with_borrow(|state| state.sessions.contains_key(&ctx)) {
    return Ok(());
  }
  STATE.with_borrow_mut(|state| state.sessions.insert(ctx, Session::default()));
  if let Err(error) = request(ctx, "Debugger.enable", json!({})).and_then(|_| {
    request(
      ctx,
      "Debugger.setBreakpointsActive",
      json!({"active": true}),
    )
  }) {
    let _ = request(ctx, "Debugger.disable", json!({}));
    STATE.with_borrow_mut(|state| state.sessions.remove(&ctx));
    return Err(error);
  }
  Ok(())
}

fn debug(ctx: usize) -> Result<()> {
  attach(ctx)?;
  request(
    ctx,
    "Debugger.setPauseOnDebuggerStatements",
    json!({"enabled": true}),
  )?;
  STATE.with_borrow_mut(|state| {
    if let Some(session) = state.sessions.get_mut(&ctx) {
      session.debugging = true;
    }
  });
  Ok(())
}

fn target(args: &Value) -> Result<usize> {
  let role = match args["window"].as_u64() {
    None => Role::Main,
    Some(id) if args["preload"] == true => Role::Preload(id),
    Some(id) => Role::Renderer(id),
  };
  context(role).with_context(|| format!("No JavaScript context for {role:?}"))
}

fn window(args: &Value) -> Result<u64> {
  match args["window"].as_u64() {
    Some(id) => Ok(id),
    None => contexts()
      .into_iter()
      .filter_map(|(_, role)| match role {
        Role::Renderer(id) => Some(id),
        _ => None,
      })
      .min()
      .context("The app has no pages"),
  }
}

fn page_value(window: u64, expression: &str) -> Result<Value> {
  let ctx =
    context(Role::Renderer(window)).with_context(|| format!("Window {window} has no page"))?;
  let response = request(
    ctx,
    "Runtime.evaluate",
    json!({"expression": expression, "returnByValue": true}),
  )?;
  let value = response["result"]["value"].clone();
  ensure!(
    response["wasThrown"] != true,
    "{}",
    response["result"]["description"]
      .as_str()
      .unwrap_or("Page script failed")
  );
  Ok(value)
}

fn evaluate(args: &Value, reply: &Reply) -> Result<Option<Value>> {
  let expression = args["expression"]
    .as_str()
    .context("Expected an expression")?;
  let ctx = target(args)?;
  let frame = STATE.with_borrow(|state| -> Result<_> {
    let Some((paused, data)) = &state.paused else {
      ensure!(args.get("frame").is_none(), "The app is not paused");
      return Ok(None);
    };
    ensure!(*paused == ctx, "A different context is paused");
    let index = args["frame"].as_u64().unwrap_or(0) as usize;
    let id = data["callFrames"][index]["callFrameId"]
      .as_str()
      .context("No such call frame")?;
    Ok(Some(id.to_owned()))
  })?;
  let response = match frame {
    Some(frame) => request(
      ctx,
      "Debugger.evaluateOnCallFrame",
      json!({"callFrameId": frame, "expression": expression, "objectGroup": "mcp", "includeCommandLineAPI": true}),
    ),
    None => request(
      ctx,
      "Runtime.evaluate",
      json!({"expression": expression, "objectGroup": "mcp", "includeCommandLineAPI": true}),
    ),
  }?;
  let thrown = response["wasThrown"] == true;
  let object = &response["result"];
  let Some(id) = object["objectId"].as_str() else {
    let _ = request(
      ctx,
      "Runtime.releaseObjectGroup",
      json!({"objectGroup": "mcp"}),
    );
    let text = match object.get("value") {
      Some(Value::String(text)) => text.clone(),
      Some(value) => value.to_string(),
      None => object["description"].as_str().unwrap_or("undefined").into(),
    };
    ensure!(!thrown, "Uncaught {text}");
    return Ok(Some(text.into()));
  };
  let reply = reply.clone();
  request_later(
    ctx,
    "Runtime.callFunctionOn",
    json!({"objectId": id, "functionDeclaration": SHOW, "returnByValue": true, "awaitPromise": true}),
    Box::new(move |result| {
      let _ = request(
        ctx,
        "Runtime.releaseObjectGroup",
        json!({"objectGroup": "mcp"}),
      );
      let _ = reply.send(result.and_then(|response| {
        let text = response["result"]["value"]
          .as_str()
          .unwrap_or("undefined")
          .to_owned();
        ensure!(!thrown && response["wasThrown"] != true, "Uncaught {text}");
        Ok(Value::from(text).into())
      }));
    }),
  )?;
  Ok(None)
}

fn rect(window: u64, selector: &str) -> Result<[f64; 4]> {
  let value = page_value(
    window,
    &format!(
      "(()=>{{const r=({FIND})({})?.getBoundingClientRect();return r&&[r.x,r.y,r.width,r.height]}})()",
      json!(selector)
    ),
  )?;
  serde_json::from_value(value)
    .ok()
    .with_context(|| format!("No element matches {selector}"))
}

fn screenshot(args: &Value, app: *mut c_void, reply: &Reply) -> Result<Option<Value>> {
  let mut args = args.clone();
  if let Some(selector) = args["selector"].as_str() {
    let window = window(&args)?;
    let [x, y, width, height] = rect(window, selector)?;
    args["window"] = window.into();
    args["crop"] = json!({"x": x, "y": y, "width": width, "height": height});
  }
  desktop(app, "screenshot", &args, reply.clone());
  Ok(None)
}

// Finds the element of a selector. `>>>` goes into the shadow root of the element before it.
const FIND: &str =
  "s=>s.split('>>>').reduce((n,p,i)=>(i?n?.shadowRoot:n)?.querySelector(p.trim())??null,document)";

// The main script of `dialog`. While the stub is on, each dialog takes the next answer, or cancels, and shows nothing.
// Page `alert`, `confirm` and `prompt` and `<input type=file>` use these functions too.
const DIALOG: &str = r#"(q,off)=>{const d=__omapp.dialog,k=Symbol.for('omapp.devtools.dialog');let t=d[k];if(off){if(t)Object.assign(d,t.real);delete d[k];return JSON.stringify({queued:0,shown:t?.shown??[]})}if(!t){const real={},shown=[],answers=[],cancel=o=>o.cancelId??Math.max(0,(o.buttons??[]).findIndex(l=>/^(cancel|no)$/i.test(l))),paths=a=>a.canceled?[]:a.paths??[],map={showOpenDialog:a=>Promise.resolve({canceled:!paths(a).length,filePaths:paths(a)}),showOpenDialogSync:a=>paths(a).length?paths(a):undefined,showSaveDialog:a=>Promise.resolve({canceled:!!a.canceled||!a.path,filePath:a.canceled?'':a.path??''}),showSaveDialogSync:a=>a.canceled?undefined:a.path,showMessageBox:(a,o)=>Promise.resolve({response:a.canceled?cancel(o):a.response??0,checkboxChecked:!!a.checkbox}),showMessageBoxSync:(a,o)=>a.canceled?cancel(o):a.response??0};t=d[k]=Object.assign((name,o)=>{const a=answers.shift()??{canceled:true};shown.push({dialog:name,title:o.title,message:o.message,answer:a});return a},{real,shown,answers});for(const[n,f]of Object.entries(map)){real[n]=d[n];d[n]=(...args)=>{const o=(args.length>1?args[1]:args[0])??{};return f(t(n,o),o)}}real.showErrorBox=d.showErrorBox;d.showErrorBox=(title,message)=>{shown.push({dialog:'showErrorBox',title,message})}}t.answers.push(...q);return JSON.stringify({queued:t.answers.length,shown:t.shown.splice(0)})}"#;

// The page script of `text`: the visible text nodes, in lines from top to bottom, each line from left to right.
const TEXT: &str = r#"()=>{const w=document.createTreeWalker(document.body??document.documentElement,NodeFilter.SHOW_TEXT),r=document.createRange(),items=[];for(let n;n=w.nextNode();){const t=n.data.replace(/\s+/g,' ').trim(),p=n.parentElement;if(!t||!p||!p.checkVisibility({visibilityProperty:true,opacityProperty:true}))continue;r.selectNodeContents(n);const b=[...r.getClientRects()].find(b=>b.width&&b.height&&b.bottom>0&&b.right>0&&b.top<innerHeight&&b.left<innerWidth);if(b)items.push([b.top,b.left,b.height,t])}items.sort((a,b)=>a[0]-b[0]||a[1]-b[1]);const lines=[];for(const i of items){const l=lines.at(-1);if(l&&i[0]<l.top+l.height/2)l.parts.push(i);else lines.push({top:i[0],height:i[2],parts:[i]})}return lines.map(l=>{l.parts.sort((a,b)=>a[1]-b[1]);return`[${Math.round(l.parts[0][1])},${Math.round(l.top)}] `+l.parts.map(p=>p[3]).join(' ')}).join('\n')||'No visible text.'}"#;

// The page script of `storage`. It writes, then reads all areas. IndexedDB only through its public API.
const STORAGE: &str = r#"async a=>{const out={},wait=r=>new Promise((ok,no)=>{r.onsuccess=()=>ok(r.result);r.onerror=()=>no(r.error)});for(const[name,s]of[['local',localStorage],['session',sessionStorage]]){if(a.area===name){if(a.clear)s.clear();for(const k of a.remove??[])s.removeItem(k);for(const[k,v]of Object.entries(a.set??{}))s.setItem(k,String(v))}out[name+'Storage']=Object.fromEntries(Array.from({length:s.length},(_,i)=>[s.key(i),s.getItem(s.key(i))]))}if(a.area==='cookie'){const names=a.clear?document.cookie.split(';').map(c=>c.split('=')[0].trim()).filter(Boolean):a.remove??[];for(const k of names)document.cookie=k+'=; max-age=0';for(const[k,v]of Object.entries(a.set??{}))document.cookie=k+'='+v}out.cookies=document.cookie;out.indexedDB=[];for(const{name,version}of await indexedDB.databases()){const db=await wait(indexedDB.open(name)),stores={};for(const store of db.objectStoreNames)stores[store]=await wait(db.transaction(store).objectStore(store).count());db.close();out.indexedDB.push({name,version,stores})}return JSON.stringify(out)}"#;

// The page script of `dom`. Nested rules match with their parent selector in place of `&`. Page JavaScript can't
// test container queries, so their rules have `checked: false`. Rules come from the sheets of the document or of
// the shadow root that holds the element, without `:host` rules of outer roots.
const DOM: &str = r#"(f,s,p,m)=>{const e=s?f(s):document.documentElement;if(!e)return null;const r=e.getBoundingClientRect(),c=getComputedStyle(e),rules=[],walk=(list,at,up,open)=>{for(const x of list){let t=x.selectorText;if(t!==undefined){if(up)t=t.includes('&')?t.replaceAll('&',`:is(${up})`):`:is(${up}) ${t}`;try{if(e.matches(t))rules.push({selector:t,style:x.style.cssText,...at&&{at},...open&&{checked:false}})}catch{}if(x.cssRules.length)walk(x.cssRules,at,t,open);continue}if(!x.cssRules||x.media&&!matchMedia(x.conditionText).matches)continue;const kind=x.constructor.name;if(kind==='CSSSupportsRule'&&!CSS.supports(x.conditionText))continue;walk(x.cssRules,(at?at+' ':'')+x.cssText.split('{')[0].trim(),up,open||kind==='CSSContainerRule')}};if(m){const root=e.getRootNode();for(const sheet of [...root.styleSheets,...root.adoptedStyleSheets])walk(sheet.cssRules,'','',false);if(e.getAttribute('style'))rules.push({selector:'style attribute',style:e.getAttribute('style')})}return{html:e.outerHTML,shadow:e.shadowRoot?.innerHTML,rect:[r.x,r.y,r.width,r.height],style:p===true?Object.fromEntries(Array.from(c,k=>[k,c.getPropertyValue(k)])):Object.fromEntries(p.map(k=>[k,c.getPropertyValue(k)])),rules:m?rules:undefined}}"#;

fn dom(args: &Value) -> Result<Value> {
  let window = window(args)?;
  let styles = match &args["styles"] {
    Value::Bool(true) => json!(true),
    Value::Array(names) => json!(names),
    _ => json!([]),
  };
  let mut value = page_value(
    window,
    &format!(
      "({DOM})({FIND},{},{styles},{})",
      json!(args["selector"].as_str()),
      args["rules"] == true,
    ),
  )?;
  ensure!(
    !value.is_null(),
    "No element matches {}",
    args["selector"].as_str().unwrap_or("the document")
  );
  let limit = args["max_length"].as_u64().unwrap_or(20_000) as usize;
  for key in ["html", "shadow"] {
    if let Some(html) = value[key].as_str()
      && html.len() > limit
    {
      let cut = html.floor_char_boundary(limit);
      value[key] = format!("{}… ({} more bytes)", &html[..cut], html.len() - cut).into();
    }
  }
  if value["style"]
    .as_object()
    .is_some_and(serde_json::Map::is_empty)
  {
    value.as_object_mut().unwrap().remove("style");
  }
  Ok(value)
}

fn input(args: &Value, app: *mut c_void, reply: &Reply) -> Result<Option<Value>> {
  let mut args = args.clone();
  if let Some(selector) = args["selector"].as_str() {
    let window = window(&args)?;
    let [x, y, width, height] = rect(window, selector)?;
    ensure!(width > 0. && height > 0., "{selector} has no size");
    args["window"] = window.into();
    args["x"] = (x + width / 2.).into();
    args["y"] = (y + height / 2.).into();
  } else {
    ensure!(
      args["x"].is_number() && args["y"].is_number()
        || matches!(args["action"].as_str(), Some("key" | "type")),
      "Pass a selector, or x and y"
    );
  }
  desktop(app, "input", &args, reply.clone());
  Ok(None)
}

fn console(args: &Value) -> Result<Value> {
  let mut logs = lock(&LOGS);
  let (list, last, read) = &mut *logs;
  let since = args["since"].as_u64().unwrap_or(*read);
  let start = list
    .len()
    .saturating_sub(last.saturating_sub(since) as usize);
  let text = list.range(start..).cloned().collect::<Vec<_>>().join("\n");
  if args["since"].is_null() {
    *read = *last;
  }
  Ok(if text.is_empty() {
    "No console messages.".into()
  } else {
    text.into()
  })
}

// The memory of the process: the heap of the main process, each window and a total of the native parts.
fn memory_all(args: &Value) -> Result<Answer> {
  let keys: Vec<u64> = lock(&PAGES).keys().copied().collect();
  ensure!(!keys.is_empty(), "The app has no windows");
  let mut report = json!({});
  let (mut windows, mut total) = (serde_json::Map::new(), serde_json::Map::new());
  for key in keys {
    let mut thread = dispatch("memory", args.clone(), Some(key))?.value;
    for (id, mut window) in thread["windows"]
      .as_object_mut()
      .map(std::mem::take)
      .into_iter()
      .flatten()
    {
      for (name, part) in window["native"].as_object().into_iter().flatten() {
        let sum = total.entry(name.clone()).or_insert(json!(0));
        *sum = (sum.as_u64().unwrap_or(0) + part["bytes"].as_u64().unwrap_or(0)).into();
      }
      window["heap"] = thread["heap"].take();
      windows.insert(id, window);
    }
    report["rss"] = thread["rss"].take();
    let cache = report["allocatorCache"].as_u64().unwrap_or(0);
    report["allocatorCache"] = (cache + thread["allocatorCache"].as_u64().unwrap_or(0)).into();
  }
  let usage = dispatch(
    "evaluate",
    json!({"expression": "JSON.stringify(process.memoryUsage())"}),
    None,
  );
  report["main"] = usage
    .ok()
    .and_then(|usage| serde_json::from_str(usage.value.as_str()?).ok())
    .unwrap_or_default();
  report["windows"] = windows.into();
  report["nativeTotal"] = total.into();
  Ok(report.into())
}

fn memory(args: &Value, app: *mut c_void, reply: &Reply) -> Result<Option<Value>> {
  let mut report = desktop_now(app, "memory", args)?;
  if let Some(types) = report["heap"]
    .as_object_mut()
    .and_then(|heap| heap.remove("objectTypeCounts"))
    && let Some(types) = types.as_object()
  {
    let mut types: Vec<_> = types
      .iter()
      .map(|(name, count)| (count.as_u64().unwrap_or(0), name))
      .collect();
    types.sort_unstable_by(|a, b| b.cmp(a));
    report["heap"]["topObjectTypes"] = types
      .into_iter()
      .take(20)
      .map(|(count, name)| json!([name, count]))
      .collect();
  }
  if args["snapshot"] != true {
    return Ok(Some(report));
  }
  let ctx = context(Role::Renderer(window(args)?)).context("No JavaScript context")?;
  let mut snapshot = request(ctx, "Heap.snapshot", json!({}))?;
  let Value::String(data) = snapshot["snapshotData"].take() else {
    bail!("Empty heap snapshot");
  };
  // One file for each process, which the next snapshot replaces. The files of processes that ended go too.
  let folder = std::env::temp_dir();
  let path = folder.join(format!("omapp-heap-{}.json", std::process::id()));
  static CLEAN: std::sync::Once = std::sync::Once::new();
  CLEAN.call_once(|| {
    unsafe extern "C" {
      fn atexit(callback: extern "C" fn()) -> i32;
    }
    extern "C" fn remove() {
      let name = format!("omapp-heap-{}.json", std::process::id());
      let _ = std::fs::remove_file(std::env::temp_dir().join(name));
    }
    unsafe { atexit(remove) };
    #[cfg(unix)]
    for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
      let name = entry.file_name();
      let pid = name.to_str().and_then(|name| {
        name
          .strip_prefix("omapp-heap-")?
          .strip_suffix(".json")?
          .parse::<i32>()
          .ok()
      });
      if pid.is_some_and(|pid| {
        (unsafe { libc::kill(pid, 0) }) != 0
          && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
      }) {
        let _ = std::fs::remove_file(entry.path());
      }
    }
  });
  // Writing and reading a big snapshot would stop the page, so another thread does it.
  let reply = reply.clone();
  std::thread::Builder::new()
        .name("omapp-mcp-heap".into())
        .spawn(move || {
            let summary = (|| -> Result<Value> {
                // The temp folder can be shared, so the file is new and private: a link in its place stops the write.
                let _ = std::fs::remove_file(&path);
                let mut file = std::fs::OpenOptions::new();
                file.write(true).create_new(true);
                #[cfg(unix)]
                std::os::unix::fs::OpenOptionsExt::mode(&mut file, 0o600);
                std::io::Write::write_all(&mut file.open(&path)?, data.as_bytes())?;
                let invalid = || anyhow!("Invalid heap snapshot");
                let at = data.find("\"nodes\":").ok_or_else(invalid)? + 8;
                let stride = if data[..at].contains("\"GCDebugging\"") {
                    7
                } else {
                    4
                };
                let mut nodes =
                    serde_json::Deserializer::from_str(&data[at..]).into_iter::<Vec<u64>>();
                let list = nodes.next().ok_or_else(invalid)??;
                let rest = &data[at + nodes.byte_offset()..];
                let at = rest.find("\"nodeClassNames\":").ok_or_else(invalid)? + 17;
                let names = serde_json::Deserializer::from_str(&rest[at..])
                    .into_iter::<Vec<String>>()
                    .next()
                    .ok_or_else(invalid)??;
                let mut classes: HashMap<usize, (u64, u64)> = HashMap::new();
                for node in list.chunks_exact(stride) {
                    let entry = classes.entry(node[2] as usize).or_default();
                    entry.0 += 1;
                    entry.1 += node[1];
                }
                let mut classes: Vec<_> = classes.into_iter().collect();
                classes.sort_unstable_by_key(|(_, (_, size))| std::cmp::Reverse(*size));
                Ok(json!({
                    "path": path,
                    "largestClasses": classes.into_iter().take(25).map(|(name, (count, size))| json!({"class": names.get(name), "count": count, "bytes": size})).collect::<Vec<_>>(),
                }))
            })();
            let _ = reply.send(summary.map(|summary| {
                report["snapshot"] = summary;
                report.into()
            }));
        })?;
  Ok(None)
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::net::Shutdown;

  // A fake inspector of one main context, 1. It answers each request with the next result queued for its
  // method, or `{}`.
  thread_local! {
    pub(super) static SENT: RefCell<Vec<Value>> = const { RefCell::new(Vec::new()) };
    pub(super) static RESULTS: RefCell<HashMap<String, VecDeque<Value>>> = RefCell::default();
    static OUTBOX: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
  }

  pub(super) fn fake() {
    let _ = HOST.set(&FAKE);
  }

  pub(super) fn event(method: &str, params: Value) {
    OUTBOX.with_borrow_mut(|outbox| {
      outbox.push(json!({"method": method, "params": params}).to_string())
    });
  }

  pub(super) fn result(method: &str, result: Value) {
    RESULTS.with_borrow_mut(|results| results.entry(method.into()).or_default().push_back(result));
  }

  extern "C" fn connect(_: usize) -> i32 {
    0
  }
  extern "C" fn inspect(_: usize, message: *const u8, len: usize) -> bool {
    let message: Value =
      serde_json::from_slice(unsafe { std::slice::from_raw_parts(message, len) }).unwrap();
    let method = message["method"].as_str().unwrap();
    let result =
      RESULTS.with_borrow_mut(|results| results.get_mut(method).and_then(VecDeque::pop_front));
    let answer = json!({"id": message["id"], "result": result.unwrap_or(json!({}))});
    OUTBOX.with_borrow_mut(|outbox| outbox.push(answer.to_string()));
    SENT.with_borrow_mut(|sent| sent.push(message));
    true
  }
  extern "C" fn messages(
    list: *mut c_void,
    push: extern "C" fn(*mut c_void, usize, *const u8, usize),
  ) {
    for message in OUTBOX.take() {
      push(list, 1, message.as_ptr(), message.len());
    }
  }
  extern "C" fn contexts(list: *mut c_void, push: extern "C" fn(*mut c_void, usize, u32, u64)) {
    push(list, 1, 0, 0);
  }
  extern "C" fn wake(_: u64) {}
  extern "C" fn call(
    _: *mut c_void,
    _: *const u8,
    _: usize,
    _: *const u8,
    _: usize,
    _: *mut c_void,
    _: Done,
  ) {
  }
  static FAKE: Host = Host {
    connect,
    inspect,
    messages,
    contexts,
    wake,
    call,
  };

  fn ask(port: u16, request: &str) -> (TcpStream, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
      .set_read_timeout(Some(Duration::from_secs(10)))
      .unwrap();
    let request = request.replace("Host: 127.0.0.1", &format!("Host: 127.0.0.1:{port}"));
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = vec![0; 1 << 16];
    let read = stream.read(&mut answer).unwrap();
    (
      stream,
      String::from_utf8_lossy(&answer[..read]).into_owned(),
    )
  }

  #[test]
  fn clients_without_the_token_cannot_take_the_place_of_the_tools_and_numbers_go_on() {
    let file = std::env::temp_dir().join(format!("omapp-devtools-test-{}", std::process::id()));
    let port = TcpListener::bind("127.0.0.1:0")
      .unwrap()
      .local_addr()
      .unwrap()
      .port();
    let first = std::time::SystemTime::now()
      .duration_since(std::time::UNIX_EPOCH)
      .unwrap()
      .as_millis()
      - 1000;
    let saved = format!("{port} secret {first}");
    std::fs::write(&file, &saved).unwrap();
    unsafe { std::env::set_var("OMAPP_DEVTOOLS_MCP_FILE", &file) };
    assert!(omapp_devtools_mcp_start(0, &FAKE).is_null());

    // The numbers of a later start come after the ones of the first start, and nothing writes the file again.
    let logs = b"[log] main: after";
    unsafe { omapp_devtools_mcp_log(logs.as_ptr(), logs.len()) };
    assert_eq!(std::fs::read_to_string(&file).unwrap(), saved);
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"console","arguments":{"since":1000000}}}"#;
    let (_, answer) = ask(
      port,
      &format!(
        "POST /secret/mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
      ),
    );
    let response: Value = serde_json::from_str(answer.lines().last().unwrap()).unwrap();
    let line = response["result"]["content"][0]["text"].as_str().unwrap();
    let number: u64 = line.split(' ').next().unwrap().parse().unwrap();
    assert!(
      (1_000_001..2_000_000).contains(&number) && line.ends_with("[log] main: after"),
      "{answer}"
    );
    // A head over 64 KB ends the connection before its deadline.
    // macOS refuses socket options after the peer closed the connection, so set them before the writes.
    let mut big = TcpStream::connect(("127.0.0.1", port)).unwrap();
    big.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let started = Instant::now();
    let _ = big.write_all(&[b'a'; 128 << 10]);
    assert!(!matches!(big.read(&mut [0; 16]), Ok(read) if read > 0));
    assert!(started.elapsed() < Duration::from_secs(2));

    // A request without the token gets 403 and the connection closes, even with keep-alive.
    for _ in 0..20 {
      let (mut stream, answer) = ask(port, "GET /wrong/ HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
      assert!(answer.starts_with("HTTP/1.1 403"), "{answer}");
      assert_eq!(stream.read(&mut [0; 16]).unwrap(), 0);
    }
    // 64 silent connections can't keep the tools out: the oldest one gets 503 and closes.
    let mut strangers: Vec<_> = (0..64)
      .map(|_| TcpStream::connect(("127.0.0.1", port)).unwrap())
      .collect();
    std::thread::sleep(Duration::from_millis(200));
    let mut tools = Vec::new();
    for _ in 0..16 {
      let (stream, answer) = ask(port, "GET /secret/mcp HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
      assert!(answer.starts_with("HTTP/1.1 405"), "{answer}");
      tools.push(stream);
    }
    let mut pushed = String::new();
    strangers[0].read_to_string(&mut pushed).unwrap();
    assert!(pushed.starts_with("HTTP/1.1 503"), "{pushed}");
    let (_, answer) = ask(port, "GET /secret/mcp HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
    assert!(answer.starts_with("HTTP/1.1 503"), "{answer}");
    // A head that comes one byte at a time must still end 3 seconds after the accept.
    let mut slow = TcpStream::connect(("127.0.0.1", port)).unwrap();
    slow
      .set_read_timeout(Some(Duration::from_millis(1)))
      .unwrap();
    let started = Instant::now();
    while slow.write_all(b"G").is_ok() && started.elapsed() < Duration::from_secs(8) {
      std::thread::sleep(Duration::from_millis(500));
      if matches!(slow.read(&mut [0; 16]), Ok(0)) {
        break;
      }
    }
    assert!(
      started.elapsed() < Duration::from_secs(5),
      "{:?}",
      started.elapsed()
    );
    for stream in tools {
      stream.shutdown(Shutdown::Both).unwrap();
    }
    let _ = std::fs::remove_file(file);
  }
}
