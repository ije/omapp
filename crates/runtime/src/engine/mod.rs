pub(crate) mod context;
pub(crate) mod encoding;
pub(crate) mod inspector;
pub(crate) mod payload;
mod single_byte;
pub mod skeleton;
pub(crate) mod value;
pub use inspector::enable_debugger;

use anyhow::{Context as _, Result, bail, ensure};
use bbtree::unsync::BBTreeMap;
use lightjs::{self as ljs, ljs_value};
use std::{
  cell::{Cell, RefCell},
  ffi::{CStr, CString, c_char, c_void},
  rc::{Rc, Weak},
  sync::{
    Arc, Mutex, PoisonError,
    atomic::{
      AtomicBool, AtomicU32, AtomicUsize,
      Ordering::{Relaxed, SeqCst},
    },
  },
  time::{Duration, Instant},
};
use value::Data;

const PAGE_LIMIT: f64 = 10.;
const PAGE_TICK: f64 = 0.1;
const TERMINATED: &str = "Error: JavaScript execution terminated.";

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Role {
  Main,
  Preload(u64),
  Renderer(u64),
}

impl Role {
  pub(crate) fn has_node_apis(self) -> bool {
    !matches!(self, Self::Renderer(_))
  }

  pub(crate) fn trusts_extra_web_roots(self) -> bool {
    self == Self::Main
  }

  pub(crate) fn window(self) -> Option<u64> {
    match self {
      Self::Main => None,
      Self::Preload(id) | Self::Renderer(id) => Some(id),
    }
  }
}

// Bridge messages name a context as `main`, `preload:<window>` or `renderer:<window>`.
impl std::fmt::Display for Role {
  fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
    match self {
      Role::Main => f.write_str("main"),
      Role::Preload(id) => write!(f, "preload:{id}"),
      Role::Renderer(id) => write!(f, "renderer:{id}"),
    }
  }
}

impl std::str::FromStr for Role {
  type Err = ();
  fn from_str(text: &str) -> Result<Self, ()> {
    match text.split_once(':') {
      None if text == "main" => Ok(Role::Main),
      Some(("preload", id)) => id.parse().map(Role::Preload).map_err(drop),
      Some(("renderer", id)) => id.parse().map(Role::Renderer).map_err(drop),
      _ => Err(()),
    }
  }
}

#[derive(Clone, Default)]
pub struct Waker(Option<std::sync::Arc<dyn Fn() + Send + Sync>>);

thread_local! { static WAKER: std::cell::RefCell<Waker> = std::cell::RefCell::default(); }

thread_local! {
    pub(crate) static IDLE: std::cell::Cell<(Option<std::time::Instant>, Option<std::time::Instant>, std::time::Duration)> = std::cell::Cell::default();
}

pub(crate) fn idle(waiting: bool) {
  IDLE.with(|idle| {
    let (start, since, total) = idle.get();
    let now = std::time::Instant::now();
    idle.set(if waiting {
      (start.or(Some(now)), Some(now), total)
    } else {
      (
        start,
        None,
        total + since.map_or_else(Default::default, |since| now - since),
      )
    });
  });
}

impl Waker {
  pub fn install(wake: impl Fn() + Send + Sync + 'static) {
    WAKER.set(Self(Some(std::sync::Arc::new(wake))));
  }

  pub(crate) fn current() -> Self {
    WAKER.with_borrow(Clone::clone)
  }

  pub(crate) fn wake(&self) {
    if let Some(wake) = &self.0 {
      wake();
    }
  }
}

pub(crate) struct WakeOnDrop(pub(crate) Waker);

impl Drop for WakeOnDrop {
  fn drop(&mut self) {
    self.0.wake();
  }
}

pub(crate) type Source = (&'static str, fn() -> &'static str);

pub(crate) const NODE_SCRIPTS: [Source; 17] = [
  ("omapp:ffi", || js!("node/ffi.js")),
  ("omapp:sqlite", || js!("node/sqlite.js")),
  ("omapp:test", || js!("node/test.js")),
  ("omapp:events", || js!("node/events.js")),
  ("omapp:child_process", || js!("node/child_process.js")),
  ("omapp:serve", || js!("web/serve.js")),
  ("omapp:node", || js!("node/index.js")),
  ("omapp:node-streams", || js!("node/stream.js")),
  ("omapp:node-io", || js!("node/io.js")),
  ("omapp:node-http", || js!("node/http.js")),
  ("node:https", || js!("node/https.js")),
  ("omapp:net", || js!("node/net.js")),
  ("omapp:pty", || js!("node/pty.js")),
  ("omapp:node-compat", || js!("node/compat.js")),
  ("omapp:node-loader", || js!("node/loader.js")),
  ("omapp:browser", || js!("electron/browser.js")),
  ("omapp:electron", || js!("electron/index.js")),
];
pub(crate) const WEB_SCRIPTS: [Source; 12] = [
  ("omapp:streams", || js!("web/streams.js")),
  ("omapp:crypto", || js!("web/crypto.js")),
  ("omapp:web", || js!("web/index.js")),
  ("omapp:platform", || js!("web/platform.js")),
  ("omapp:bridge", || js!("electron/bridge.js")),
  ("omapp:worker", || js!("web/worker.js")),
  ("omapp:indexeddb", || js!("web/indexeddb.js")),
  ("omapp:browser-environment", || js!("web/environment.js")),
  ("omapp:inspect", || js!("node/inspect.js")),
  ("omapp:bootstrap", || js!("bootstrap.js")),
  ("omapp:wasm", || js!("web/wasm.js")),
  ("omapp:file-system", || js!("web/file_system.js")),
];
pub(crate) const PAGE_SCRIPTS: [Source; 3] = [
  ("omapp:typed-om", || js!("web/typed_om.js")),
  ("omapp:gpu", || js!("web/gpu.js")),
  ("omapp:dom", || js!("dom.js")),
];

// The helpers of Node-API, which a context runs when it loads its first native addon.
pub(crate) const NAPI_SCRIPT: Source = ("omapp:napi", || js!("node/napi.js"));

pub const RUNTIME_SCRIPTS: &str = env!("OMAPP_RUNTIME_SCRIPTS");

pub fn runtime_scripts() -> impl Iterator<Item = (&'static str, &'static str)> {
  NODE_SCRIPTS
    .into_iter()
    .chain(WEB_SCRIPTS)
    .chain(PAGE_SCRIPTS)
    .chain([NAPI_SCRIPT])
    .map(|(url, source)| (url, source()))
}

pub(crate) type Ptr = *mut c_void;
// A native function: its context and arguments. An error becomes an exception, see `Thrown`.
pub(crate) type Callback = fn(&Rc<LightJs>, Ptr, &[Ptr]) -> Result<Ptr>;

// An exception with a value of the script instead of a message.
#[derive(Debug)]
pub(crate) struct Thrown(usize);

impl Thrown {
  pub(crate) fn new(value: Ptr) -> Self {
    Self(value as usize)
  }
}

impl std::fmt::Display for Thrown {
  fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
    f.write_str("JavaScript exception")
  }
}

impl std::error::Error for Thrown {}

// The functions of prelude.js, in its order.
#[derive(Clone, Copy)]
pub(crate) enum Helper {
  Call,
  CallBoxed,
  Function,
  FunctionBoxed,
  Script,
  ScriptBoxed,
  Box,
  Kind,
  Get,
  Set,
  Text,
  Json,
  Error,
  Rethrow,
  Object,
  Uint8Array,
  Payload,
  AsyncContext,
  IsProxy,
  Plain,
  Number,
  Place,
  Clone,
  Decode,
  Encode,
  WatchRef,
  Open,
}
const HELPERS: usize = Helper::Open as usize + 1;

struct Realm {
  ctx: Ptr,
  helpers: [ljs::ljs_ref; HELPERS],
  modules: Box<Modules>,
}

// The modules that `import()` downloaded for a realm, by URL, and those that the loader did not find.
#[derive(Default)]
struct Modules {
  found: RefCell<rustc_hash::FxHashMap<String, Box<Module>>>,
  missing: RefCell<Vec<String>>,
}

struct Module {
  _name: CString,
  _source: CString,
  record: ljs::ljs_module,
}

// The engine of a thread: a main script of LightJS, whose realms are the contexts.
pub struct LightJs {
  root: *mut ljs::ljs_script,
  root_used: Cell<bool>,
  // The scripts have debug code.
  debug: bool,
  this: Weak<LightJs>,
  pub(crate) arena: value::Arena,
  realms: RefCell<Vec<Rc<Realm>>>,
  callbacks: RefCell<Vec<Callback>>,
  thrown: Cell<Ptr>,
  script: RefCell<Option<Script>>,
  // The owners of the memory that buffers of scripts use, by its address.
  external: RefCell<rustc_hash::FxHashMap<usize, Vec<(value::Release, Ptr)>>>,
  // The realms that a context made.
  nested: RefCell<Vec<(Ptr, context::Context)>>,
  watch: Arc<Watch>,
  depth: Cell<u32>,
  // `ljs_set_wake` holds its address.
  _waker: Box<Waker>,
  // Native bytes that `add_memory` reported since its last GC.
  reported: Cell<usize>,
  live: Cell<usize>,
  busy: Cell<Duration>,
  busy_mark: Cell<(Instant, Duration)>,
  burst: Cell<bool>,
  quiet: Cell<Instant>,
  shrunk: Cell<Instant>,
}

// Keep module code outside the loader scope to hide internals such as `compile`. Expose only `$omappDefine`.
// The script gives a function, and `Context::evaluate` calls it with the scope as `this`.
pub fn script_source(files: &BBTreeMap<String, String>, execute: bool) -> String {
  let app = files.get("app.js").map_or("", String::as_str);
  let modules = js!("modules.js");
  let mut source = String::with_capacity(modules.len() + app.len() + 64);
  source.push_str(BUNDLE);
  source.push_str("return (()=>{");
  source.push_str(modules);
  source.push_str("})()(($omappDefine)=>{\n");
  source.push_str(app);
  source.push_str(if execute {
    "\n},true)})"
  } else {
    "\n},false)})"
  });
  source
}
pub(crate) const BUNDLE: &str = "(function omappBundle(){";

type Check = Box<dyn Fn() -> bool + Send>;

// The script that `Helper::Script` runs next.
enum Script {
  Text(CString),
  // With the name in it.
  Code(ljs::ljs_code, #[allow(dead_code)] CString),
}

// What other threads know about the engine of a thread.
struct Watch {
  // Null once the engine is gone.
  root: Mutex<usize>,
  // A script runs, and not a native function that it called.
  running: AtomicBool,
  stopped: AtomicBool,
  // Ticks of the watchdog in the current outermost call, and how many it can have. 0 is no limit.
  ticks: AtomicU32,
  limit: AtomicU32,
  // The realm of the current entry. Jobs and events enter the root.
  entered: AtomicUsize,
  // The checks of realms, and of the whole engine with realm 0.
  stopping: Mutex<Vec<(usize, Check)>>,
}

impl Watch {
  fn interrupt(&self) {
    let root = self.root.lock().unwrap_or_else(PoisonError::into_inner);
    if *root != 0 {
      unsafe { ljs::ljs_interrupt(*root as *mut ljs::ljs_script) };
    }
  }

  // The pages of an engine stop one by one: the script of a page goes on after it closed its popup.
  // The jobs of the root stop with the last page.
  fn stopping(&self) -> bool {
    let checks = self.stopping.lock().unwrap_or_else(PoisonError::into_inner);
    let entered = self.entered.load(Relaxed);
    let is_root = entered == *self.root.lock().unwrap_or_else(PoisonError::into_inner);
    let mut own = checks
      .iter()
      .filter(|&&(realm, _)| realm == 0 || is_root || realm == entered)
      .peekable();
    own.peek().is_some() && own.all(|(_, stopping)| stopping())
  }

  fn tick(&self) {
    if !self.running.load(Relaxed) {
      return;
    }
    let ticks = self.ticks.fetch_add(1, Relaxed) + 1;
    let limit = self.limit.load(Relaxed);
    if limit > 0 && ticks == limit {
      let seconds = f64::from(limit) * PAGE_TICK;
      eprintln!("omapp: stopped a page script that ran for more than {seconds} seconds");
    }
    if limit > 0 && ticks >= limit || self.stopped.load(Relaxed) || self.stopping() {
      self.interrupt();
    }
  }
}

// The engines whose scripts have a limit. The thread waits while none of them runs.
static WATCHED: Mutex<Vec<std::sync::Weak<Watch>>> = Mutex::new(Vec::new());
static WATCHDOG: std::sync::OnceLock<std::thread::Thread> = std::sync::OnceLock::new();
static ASLEEP: AtomicBool = AtomicBool::new(false);
// Set by the first frame of a page. Until then nothing collects in `slack`, so the launch is not slower.
pub(crate) static SHOWN: AtomicBool = AtomicBool::new(false);

fn watch(watch: &Arc<Watch>) {
  let mut watched = WATCHED.lock().unwrap_or_else(PoisonError::into_inner);
  if watched
    .iter()
    .any(|item| std::ptr::eq(item.as_ptr(), &**watch))
  {
    return;
  }
  watched.push(Arc::downgrade(watch));
  drop(watched);
  WATCHDOG.get_or_init(|| {
    let thread = std::thread::Builder::new()
      .name("omapp-watchdog".into())
      .spawn(|| {
        let mut idle = 0;
        loop {
          std::thread::sleep(Duration::from_secs_f64(PAGE_TICK));
          let mut running = false;
          let watched: Vec<_> = {
            let mut watched = WATCHED.lock().unwrap_or_else(PoisonError::into_inner);
            watched.retain(|item| item.strong_count() > 0);
            watched
              .iter()
              .filter_map(std::sync::Weak::upgrade)
              .collect()
          };
          for watch in &watched {
            running |= watch.running.load(Relaxed);
            watch.tick();
          }
          idle = if running { 0 } else { idle + 1 };
          if idle < 10 {
            continue;
          }
          idle = 0;
          ASLEEP.store(true, SeqCst);
          if !watched.iter().any(|watch| watch.running.load(SeqCst)) {
            drop(watched);
            while ASLEEP.load(SeqCst) {
              std::thread::park();
            }
          }
          ASLEEP.store(false, SeqCst);
        }
      })
      .expect("Cannot start the watchdog");
    thread.thread().clone()
  });
}

unsafe extern "C" fn load_module(
  referrer: *const c_char,
  specifier: *const c_char,
  modules: *mut c_void,
) -> *const ljs::ljs_module {
  let modules = unsafe { &*modules.cast::<Modules>() };
  let text = |text: *const c_char| match text.is_null() {
    true => String::new(),
    false => value::utf8(unsafe { CStr::from_ptr(text) }.to_bytes()).into_owned(),
  };
  let specifier = text(specifier);
  let url = match url::Url::parse(&specifier) {
    Ok(url) => url.into(),
    Err(_) => url::Url::parse(&text(referrer))
      .and_then(|url| url.join(&specifier))
      .map_or(specifier, String::from),
  };
  if let Some(module) = modules.found.borrow().get(&url) {
    return &module.record;
  }
  modules.missing.borrow_mut().push(url);
  std::ptr::null()
}

// Another thread ended an `Atomics.waitAsync()` of the engine.
unsafe extern "C" fn wake(waker: *mut c_void) {
  unsafe { &*waker.cast::<Waker>() }.wake();
}

impl LightJs {
  pub fn load() -> Result<Rc<Self>> {
    let debug = inspector::debugging();
    ljs::load_intl();
    let mut status = 0;
    let engine = Rc::new_cyclic(|this: &Weak<Self>| {
      let main = ljs::ljs_module {
        name: c"omapp:main".as_ptr(),
        source: c"0".as_ptr(),
        byte_length: 0,
      };
      let mut root = std::ptr::null_mut();
      let waker = Box::new(Waker::current());
      unsafe {
        ljs::ljs_set_debug(debug.into());
        status = ljs::ljs_compile_script(
          &mut root,
          &main,
          None,
          std::ptr::null_mut(),
          std::ptr::null_mut(),
        );
        if status == ljs::OK {
          ljs::ljs_set_realm_host(root, c"".as_ptr());
          ljs::ljs_set_host(root, c"__ljsHost".as_ptr());
          status = ljs::ljs_start(root, std::ptr::null_mut());
          ljs::ljs_set_wake(root, Some(wake), (&raw const *waker).cast_mut().cast());
          if debug {
            inspector::set_throws(root);
          }
        }
      }
      let now = Instant::now();
      Self {
        root,
        root_used: Cell::new(false),
        debug,
        this: this.clone(),
        arena: Default::default(),
        realms: Default::default(),
        callbacks: Default::default(),
        thrown: Cell::new(std::ptr::null_mut()),
        script: Default::default(),
        external: Default::default(),
        nested: Default::default(),
        watch: Arc::new(Watch {
          root: Mutex::new(root as usize),
          running: AtomicBool::new(false),
          stopped: AtomicBool::new(false),
          ticks: AtomicU32::new(0),
          limit: AtomicU32::new(0),
          entered: AtomicUsize::new(0),
          stopping: Mutex::default(),
        }),
        depth: Cell::new(0),
        _waker: waker,
        reported: Cell::new(0),
        live: Cell::new(0),
        busy: Default::default(),
        busy_mark: Cell::new((now, Duration::ZERO)),
        burst: Cell::new(false),
        quiet: Cell::new(now),
        shrunk: Cell::new(now),
      }
    });
    ensure!(status == ljs::OK, "Cannot start LightJS: status {status}");
    Ok(engine)
  }

  fn create_realm(&self, main: bool) -> Result<Ptr> {
    let realm = if main && !self.root_used.replace(true) {
      self.root
    } else {
      let realm = unsafe { ljs::ljs_new_realm(self.root, std::ptr::null()) };
      ensure!(!realm.is_null(), "Cannot create a JavaScript context");
      unsafe { ljs::ljs_set_host(realm, c"__ljsHost".as_ptr()) };
      realm
    };
    let source = include_str!("prelude.js");
    let mut out = ljs_value::new(ljs::UNDEFINED);
    let status = unsafe {
      ljs::ljs_eval(
        realm,
        c"omapp:prelude".as_ptr(),
        source.as_ptr().cast(),
        source.len(),
        &mut out,
      )
    };
    let mut helpers = [0; HELPERS];
    if status == ljs::OK && out.kind == ljs::ARRAY && out.length == HELPERS {
      let items = unsafe { std::slice::from_raw_parts(out.data.cast::<ljs_value>(), HELPERS) };
      for (id, item) in helpers.iter_mut().zip(items) {
        *id = unsafe { ljs::ljs_hold(realm, item) };
      }
    }
    if helpers.contains(&0) {
      if realm != self.root {
        unsafe { ljs::ljs_free(realm) };
      }
      bail!("Cannot prepare a JavaScript context: status {status}");
    }
    let modules = Box::<Modules>::default();
    let context = (&raw const *modules).cast_mut().cast();
    unsafe { ljs::ljs_set_loader(realm, Some(load_module), context) };
    let ctx = realm.cast();
    self.realms.borrow_mut().push(Rc::new(Realm {
      ctx,
      helpers,
      modules,
    }));
    Ok(ctx)
  }

  fn free_realm(&self, ctx: Ptr) {
    let nested = std::mem::take(&mut *self.nested.borrow_mut());
    let (closed, nested) = nested.into_iter().partition(|(owner, _)| *owner == ctx);
    self.nested.replace(nested);
    drop::<Vec<_>>(closed);
    self.realms.borrow_mut().retain(|realm| realm.ctx != ctx);
    (self.watch.stopping.lock())
      .unwrap_or_else(PoisonError::into_inner)
      .retain(|&(realm, _)| realm != ctx as usize);
    self.arena.settle();
    // The main realm ends with the engine.
    if ctx != self.root.cast() {
      unsafe { ljs::ljs_free(ctx.cast()) };
    }
    self.release_memory();
  }

  pub(crate) fn live(&self, realm: *mut ljs::ljs_script) -> bool {
    self
      .realms
      .borrow()
      .iter()
      .any(|item| item.ctx == realm.cast())
  }

  // Gives memory back whose buffers are gone.
  fn release_memory(&self) {
    if self.external.borrow().is_empty() {
      return;
    }
    loop {
      let address = unsafe { ljs::ljs_released(self.root) };
      if address.is_null() {
        return;
      }
      let mut external = self.external.borrow_mut();
      let owners = external.get_mut(&(address as usize));
      let owner = owners.and_then(Vec::pop);
      if external.get(&(address as usize)).is_some_and(Vec::is_empty) {
        external.remove(&(address as usize));
      }
      drop(external);
      if let Some((release, owner)) = owner {
        unsafe { release(address, owner) };
      }
    }
  }

  // Runs an entry of the engine and answers the native calls of its scripts until it ends.
  fn enter(&self, ctx: Ptr, entry: impl FnOnce(*mut ljs_value) -> i32) -> Result<Ptr, Ptr> {
    self.arena.settle();
    let watch = &*self.watch;
    let depth = self.depth.get();
    if depth == 0 {
      watch.ticks.store(0, Relaxed);
      if self.debug {
        inspector::begin();
      }
    }
    if watch.stopped.load(Relaxed) {
      return Err(self.add(ctx, Data::Text(TERMINATED.into())));
    }
    self.depth.set(depth + 1);
    let outer = watch.entered.swap(ctx as usize, Relaxed);
    watch.running.store(true, SeqCst);
    if ASLEEP.load(SeqCst)
      && ASLEEP.swap(false, SeqCst)
      && let Some(thread) = WATCHDOG.get()
    {
      thread.unpark();
    }
    let mut out = ljs_value::new(ljs::UNDEFINED);
    let mut status = entry(&mut out);
    let mut uncaught = Vec::new();
    loop {
      status = match status {
        ljs::HOST => {
          watch.running.store(false, Relaxed);
          self.answer(&mut out)
        }
        ljs::PAUSED => {
          watch.running.store(false, Relaxed);
          let step = inspector::paused(self, &mut uncaught);
          watch.running.store(true, Relaxed);
          self.arena.settle();
          unsafe { ljs::ljs_continue(self.root, step, &mut out) }
        }
        _ => break,
      };
    }
    self.depth.set(depth);
    watch.entered.store(outer, Relaxed);
    watch.running.store(false, Relaxed);
    let thrown = self.thrown.replace(std::ptr::null_mut());
    match status {
      _ if !thrown.is_null() => Err(thrown),
      ljs::OK | ljs::PENDING => Ok(self.lift(ctx.cast(), &out)),
      ljs::THROWN => {
        // The engine gives an error of `ljs_eval` as text. Debug code stopped at its value before.
        let error = self.lift(ctx.cast(), &out);
        let text = (!uncaught.is_empty()).then(|| self.text(ctx, error));
        let value = text.and_then(|text| {
          (uncaught.into_iter().rev())
            .filter(|&value| value::slot(value).is_none_or(|slot| slot.realm == ctx.cast()))
            .find(|&value| text.starts_with(&self.text(ctx, value)))
        });
        Err(value.unwrap_or(error))
      }
      ljs::INTERRUPTED => Err(self.add(ctx, Data::Text(TERMINATED.into()))),
      ljs::LIMIT => Err(self.add(
        ctx,
        Data::Text("RangeError: The JavaScript engine is out of memory or stack".into()),
      )),
      _ => Err(self.add(
        ctx,
        Data::Text(format!(
          "Error: The JavaScript engine refused a call: status {status}"
        )),
      )),
    }
  }

  // Runs the native function that a script waits for, and resumes the script with its result.
  fn answer(&self, out: &mut ljs_value) -> i32 {
    let mut args = std::ptr::null();
    let (realm, count) = unsafe {
      (
        ljs::ljs_host_realm(self.root),
        ljs::ljs_host_args(self.root, &mut args),
      )
    };
    let args = unsafe { std::slice::from_raw_parts(args, count) };
    let resume = |value: &ljs_value, out: &mut ljs_value| {
      self.watch.running.store(true, Relaxed);
      unsafe { ljs::ljs_resume(self.root, value, out) }
    };
    let undefined = ljs_value::new(ljs::UNDEFINED);
    let index = match args.first() {
      Some(id) => id.number as usize,
      None => return resume(&undefined, out),
    };
    if index == 0 {
      // The value outlives this call: `enter` gives it to its caller.
      self.thrown.set(self.lift(realm, &args[1]));
      return resume(&undefined, out);
    }
    if index == 1 {
      let script = self.script.take();
      let value = match &script {
        Some(Script::Text(text)) => ljs_value {
          data: text.as_ptr(),
          length: text.as_bytes().len(),
          ..ljs_value::new(ljs::SCRIPT)
        },
        Some(Script::Code(code, _)) => ljs_value {
          data: (&raw const *code).cast(),
          ..ljs_value::new(ljs::CODE)
        },
        None => undefined,
      };
      return resume(&value, out);
    }
    // `enter` copied older text, so the arguments are the only borrowed text.
    debug_assert!(!self.arena.has_borrowed());
    let mark = self.arena.mark();
    let ctx = realm.cast();
    let mut few = [std::ptr::null_mut(); 8];
    let many: Vec<Ptr>;
    let values = if count <= few.len() + 1 {
      for (slot, value) in few.iter_mut().zip(&args[1..]) {
        *slot = self.lift(realm, value);
      }
      &few[..count - 1]
    } else {
      many = args[1..]
        .iter()
        .map(|value| self.lift(realm, value))
        .collect();
      &many
    };
    let callback = self.callbacks.borrow()[index - 2];
    let engine = self.this.upgrade().expect("The engine is running");
    let result = callback(&engine, ctx, values).unwrap_or_else(|error| {
      let value = match error.downcast_ref::<Thrown>() {
        Some(thrown) => thrown.0 as Ptr,
        None => {
          let code = error.downcast_ref::<std::io::Error>();
          self.error(ctx, &error.to_string(), code.map(crate::node::code))
        }
      };
      (self.helper(ctx, Helper::Rethrow, &[value])).unwrap_or(value::UNDEFINED)
    });
    // Only the prelude can open the handles in an array.
    let result = match value::holds_handle(result) {
      true => (self.helper(ctx, Helper::Open, &[result])).unwrap_or(value::UNDEFINED),
      false => result,
    };
    self.arena.settle_protected();
    let mut kept = Vec::new();
    let value = self.lower(ctx, result, &mut kept);
    let status = resume(&value, out);
    drop(kept);
    self.unwind(mark);
    status
  }

  pub(crate) fn helper(&self, ctx: Ptr, helper: Helper, values: &[Ptr]) -> Result<Ptr, Ptr> {
    let realm = {
      let realms = self.realms.borrow();
      realms.iter().find(|realm| realm.ctx == ctx).cloned()
    };
    let Some(realm) = realm else {
      return Err(self.add(
        ctx,
        Data::Text("Error: The JavaScript context is closed".into()),
      ));
    };
    self.arena.settle();
    let mut kept = Vec::new();
    let args: Vec<_> = values
      .iter()
      .map(|&value| self.lower(ctx, value, &mut kept))
      .collect();
    self.enter(ctx, |out| unsafe {
      ljs::ljs_call_ref(
        ctx.cast(),
        realm.helpers[helper as usize],
        args.as_ptr(),
        args.len(),
        out,
      )
    })
  }

  // Runs a classic script. Its exception is a handle of the thrown value.
  pub(crate) fn run(&self, ctx: Ptr, source: &str, url: &str, boxed: bool) -> Result<Ptr, Ptr> {
    if !self.debug {
      return self.script(ctx, source, url, boxed);
    }
    // The debugger and profiles need the name of the script, which only `ljs_eval` takes.
    let name = CString::new(url).unwrap_or_default();
    inspector::loading(self, ctx, &name);
    let text = source.replace('\0', "\\0");
    let result = self.enter(ctx, |out| unsafe {
      ljs::ljs_eval(
        ctx.cast(),
        name.as_ptr(),
        text.as_ptr().cast(),
        text.len(),
        out,
      )
    });
    inspector::loaded(self);
    match result {
      Ok(value) if boxed => self.helper(ctx, Helper::Box, &[value]),
      // The engine gives a syntax error only as text. A function with the same code has the same error as a value.
      Err(error)
        if matches!(value::slot(error), Some(slot) if !matches!(*slot.data.borrow(), Data::Held { .. }))
          && self.text(ctx, error).starts_with("SyntaxError") =>
      {
        let function = format!("(function() {{{source}\n}})");
        self.script(ctx, &function, url, true).and(Err(error))
      }
      result => result,
    }
  }

  // Runs a classic script from inside a script, which gives exceptions as values.
  fn script(&self, ctx: Ptr, source: &str, url: &str, boxed: bool) -> Result<Ptr, Ptr> {
    let script = match (skeleton::find(source), CString::new(url)) {
      (Some(skeleton), Ok(name)) => Script::Code(
        ljs::ljs_code {
          name: name.as_ptr(),
          source: source.as_ptr().cast(),
          length: source.len(),
          skeleton: skeleton.as_ptr().cast(),
          skeleton_length: skeleton.len(),
        },
        name,
      ),
      _ => {
        let text = format!("{source}\n//# sourceURL={url}");
        Script::Text(CString::new(text).unwrap_or_else(|error| {
          // The engine takes NUL as C0 80, but only in values.
          CString::new(String::from_utf8_lossy(&error.into_vec()).replace('\0', "\\0")).unwrap()
        }))
      }
    };
    let before = self.script.replace(Some(script));
    let result = self.helper(
      ctx,
      if boxed {
        Helper::ScriptBoxed
      } else {
        Helper::Script
      },
      &[],
    );
    self.script.replace(before);
    result
  }

  fn pump(&self) {
    // An event can add others, so stop after some and let the loop go on.
    for _ in 0..16 {
      if self.next_event() > 0. {
        return;
      }
      let result = self.enter(self.root.cast(), |_| unsafe {
        ljs::ljs_poll(self.root, std::ptr::null_mut())
      });
      if let Err(error) = result {
        eprintln!("omapp: {}", self.text(self.root.cast(), error));
      }
    }
  }

  // Runs FinalizationRegistry callbacks, async Wasm results and `Atomics.waitAsync()` results that are due.
  // Returns true if more work is due now. As in Node.js, a wait that is not over keeps no script alive.
  pub(crate) fn run_deferred(&self) -> bool {
    let mark = self.arena.mark();
    self.timed(|| self.pump());
    self.unwind(mark);
    self.release_memory();
    self.next_event() == 0.
  }

  pub(crate) fn drain(&self) {
    let _ = self.enter(self.root.cast(), |out| unsafe {
      ljs::ljs_drain(self.root, out)
    });
  }

  // The time in milliseconds until the engine has work of its own.
  fn next_event(&self) -> f64 {
    unsafe { ljs::ljs_next_event(self.root) }
  }

  pub(crate) fn next_delay(&self, delay: i64) -> i64 {
    match (self.next_event(), delay) {
      (f64::INFINITY, _) => delay,
      (due, ..0) => due.ceil() as i64,
      (due, _) => delay.min(due.ceil() as i64),
    }
  }

  // Frees the values that Rust makes or gets until the scope drops, except protected ones.
  pub(crate) fn scope(&self) -> Scope<'_> {
    Scope(self, self.arena.mark())
  }

  // Calls a function with JSON arguments.
  pub(crate) fn call_json<T>(
    &self,
    ctx: Ptr,
    function: Ptr,
    name: &str,
    arguments: &[&str],
    read: impl FnOnce(Ptr) -> T,
  ) -> Result<T> {
    let _scope = self.scope();
    let values: Vec<Ptr> = arguments
      .iter()
      .map(|&argument| self.parsed(ctx, argument))
      .collect::<Option<_>>()
      .with_context(|| format!("Invalid JSON argument for {name}"))?;
    match self.timed(|| self.invoke(ctx, function, &values)) {
      Ok(result) => Ok(read(result)),
      Err(error) => bail!("{}", self.text(ctx, error)),
    }
  }

  // The value of a JSON text.
  fn parsed(&self, ctx: Ptr, text: &str) -> Option<Ptr> {
    Some(match text.as_bytes().first()? {
      b'"' if !text.contains('\\') => {
        self.make_text(ctx, text.strip_prefix('"')?.strip_suffix('"')?)
      }
      b'{' | b'[' | b'"' => self.add(ctx, Data::Json(text.into())),
      _ => match text {
        "true" => value::boolean(true),
        "false" => value::boolean(false),
        "null" => value::NULL,
        _ => value::number(text.trim().parse().ok()?),
      },
    })
  }

  // Stops scripts that run longer than the limit of pages, or those of page `id` when it closes.
  pub(crate) fn limit_pages(&self, ctx: Ptr, link: Option<(u64, crate::host::link::Link)>) {
    if self.watch.limit.load(Relaxed) == 0 {
      self
        .watch
        .limit
        .store((PAGE_LIMIT / PAGE_TICK) as u32, Relaxed);
    }
    match link {
      Some((id, link)) => self.limit_scripts(ctx, move || link.stopping(id)),
      None => watch(&self.watch),
    }
  }

  pub(crate) fn limit_scripts(&self, ctx: Ptr, stopping: impl Fn() -> bool + Send + 'static) {
    (self.watch.stopping.lock())
      .unwrap_or_else(PoisonError::into_inner)
      .push((ctx as usize, Box::new(stopping)));
    watch(&self.watch);
  }

  #[cfg(test)]
  pub(crate) fn set_page_limit(&self, seconds: f64) {
    self
      .watch
      .limit
      .store((seconds / PAGE_TICK).round() as u32, Relaxed);
  }

  // Lets scripts block in `Atomics.wait()`, as in Node.js. Pages can't.
  pub(crate) fn allow_wait(&self) {
    unsafe { ljs::ljs_allow_wait(self.root, 1) };
  }

  pub(crate) fn terminator(&self) -> Terminator {
    Terminator(self.watch.clone())
  }

  // Lets the loader find a module that was downloaded.
  fn with_modules<T>(&self, ctx: Ptr, work: impl FnOnce(&Modules) -> T) -> Result<T> {
    let realms = self.realms.borrow();
    let realm = realms.iter().find(|realm| realm.ctx == ctx);
    Ok(work(
      &realm.context("The JavaScript context is closed")?.modules,
    ))
  }

  pub(crate) fn heap_bytes(&self) -> usize {
    unsafe { ljs::ljs_heap_bytes(self.root) }
  }

  pub(crate) fn collect_garbage(&self) {
    self.arena.settle();
    unsafe { ljs::ljs_gc(self.root) };
    self.live.set(self.heap_bytes());
    self.reported.set(0);
    self.release_memory();
    // The callbacks of a FinalizationRegistry wait for the loop.
    if self.next_event() == 0. {
      Waker::current().wake();
    }
  }

  // Call this where a collection delays nothing: after a frame is shown, and before the loop waits with no frame
  // scheduled. The engine collects there if it has enough garbage, so fewer collections stop a task.
  pub(crate) fn slack(&self) {
    if !SHOWN.load(Relaxed) {
      return;
    }
    self.arena.settle();
    if unsafe { ljs::ljs_slack(self.root) } != 0 {
      self.release_memory();
      if self.next_event() == 0. {
        Waker::current().wake();
      }
    }
  }

  // Collects garbage in a quiet moment after scripts ran.
  pub(crate) fn shrink_if_due(&self) -> bool {
    let now = Instant::now();
    if !self.sample_shrink(now) {
      return false;
    }
    self.busy.set(Duration::ZERO);
    self.busy_mark.set((now, Duration::ZERO));
    self.burst.set(false);
    self.quiet.set(now);
    let (live, bytes) = (self.live.get(), self.heap_bytes());
    if std::env::var_os("OMAPP_TRACE_GC").is_some() {
      eprintln!(
        "omapp: {:?} live={live} bytes={bytes}",
        std::thread::current().name()
      );
    }
    if now.duration_since(self.shrunk.get()).as_secs() < 300
      && live > 0
      && bytes.saturating_sub(live) < (live / 4).clamp(2 << 20, 16 << 20)
    {
      return false;
    }
    self.shrunk.set(now);
    self.collect_garbage();
    true
  }

  // Adds the time of a script run to the busy time.
  pub(crate) fn timed<R>(&self, run: impl FnOnce() -> R) -> R {
    let start = std::time::Instant::now();
    let result = run();
    self.busy.set(self.busy.get() + start.elapsed());
    result
  }

  fn quiet_deadline(&self) -> std::time::Instant {
    // The launch is a burst too.
    let soon = self.burst.get() || self.live.get() == 0;
    self.quiet.get() + std::time::Duration::from_secs(if soon { 5 } else { 30 })
  }

  pub(crate) fn shrink_pending(&self) -> bool {
    self.busy.get() >= std::time::Duration::from_millis(20)
  }

  // The run time since the last sample, per second of the time since it, and at least over 1 s. 20 ms per
  // second is busy, 100 ms per second a burst.
  fn busy_rate(&self, now: std::time::Instant) -> std::time::Duration {
    let (at, before) = self.busy_mark.get();
    let ran = self.busy.get().saturating_sub(before);
    ran.div_f64(now.duration_since(at).as_secs_f64().max(1.))
  }

  // When `shrink_if_due` can be true next, if no script runs before. A busy rate first needs a sample 1 s after the
  // last, and a lower rate can't change what the sample decides.
  pub(crate) fn shrink_at(&self) -> Option<std::time::Instant> {
    self
      .shrink_pending()
      .then(|| self.next_shrink(std::time::Instant::now()))
  }

  fn next_shrink(&self, now: std::time::Instant) -> std::time::Instant {
    use std::time::Duration;
    let next = self.busy_mark.get().0 + Duration::from_secs(1);
    if self.busy_rate(now) >= Duration::from_millis(20) {
      return next;
    }
    let late = self.shrunk.get() + Duration::from_secs(300);
    next.max(late.min(self.quiet_deadline()))
  }

  // How long a loop without frames waits for its next timer, `delay` ms away or -1, and for a shrink sample.
  pub(crate) fn wait(&self, delay: i64) -> Option<std::time::Duration> {
    let shrink = self
      .shrink_at()
      .map(|at| at.saturating_duration_since(std::time::Instant::now()));
    let delay = self.next_delay(delay);
    (delay >= 0)
      .then(|| std::time::Duration::from_millis(delay as u64))
      .into_iter()
      .chain(shrink)
      .min()
  }

  // Ignore idle polls and timers when scheduling collections.
  pub(crate) fn sample_shrink(&self, now: std::time::Instant) -> bool {
    use std::time::Duration;
    if !self.shrink_pending()
      || now.duration_since(self.busy_mark.get().0) < Duration::from_millis(900)
    {
      return false;
    }
    let rate = self.busy_rate(now);
    self.busy_mark.set((now, self.busy.get()));
    self
      .burst
      .set(self.burst.get() || rate >= Duration::from_millis(100));
    let late = now.duration_since(self.shrunk.get()) >= Duration::from_secs(300);
    if rate >= Duration::from_millis(20) {
      self.quiet.set(now);
      return rate < Duration::from_millis(100) && late;
    }
    now >= self.quiet_deadline() || late
  }
}

pub(crate) struct Scope<'a>(&'a LightJs, usize);

impl Drop for Scope<'_> {
  fn drop(&mut self) {
    self.0.unwind(self.1);
  }
}

impl Drop for LightJs {
  fn drop(&mut self) {
    *self
      .watch
      .root
      .lock()
      .unwrap_or_else(PoisonError::into_inner) = 0;
    self.unwind(0);
    self.realms.borrow_mut().clear();
    unsafe { ljs::ljs_free(self.root) };
    for (address, owners) in self.external.borrow_mut().drain() {
      for (release, owner) in owners {
        unsafe { release(address as Ptr, owner) };
      }
    }
  }
}

// Stops the scripts of an engine from another thread, for good.
#[derive(Clone)]
pub(crate) struct Terminator(Arc<Watch>);

impl Terminator {
  pub(crate) fn terminate(&self) {
    self.0.stopped.store(true, SeqCst);
    // A script that starts right now can miss the flag and this call. The watchdog stops it.
    watch(&self.0);
    if let Some(thread) = WATCHDOG.get() {
      ASLEEP.store(false, SeqCst);
      thread.unpark();
    }
    self.0.interrupt();
  }
}

type Registered = (Rc<LightJs>, Rc<dyn std::any::Any>);

thread_local! {
    // The engine of each context of this thread, and the data of the host that made the context, for callbacks
    // that get only the context.
    static CONTEXTS: RefCell<rustc_hash::FxHashMap<usize, Registered>> = RefCell::default();
}

pub(crate) fn register(ctx: Ptr, api: Rc<LightJs>, data: Rc<dyn std::any::Any>) {
  CONTEXTS.with_borrow_mut(|contexts| contexts.insert(ctx as usize, (api, data)));
}

pub(crate) fn forget(ctx: Ptr) -> Option<Rc<dyn std::any::Any>> {
  encoding::forget(ctx);
  CONTEXTS.with_borrow_mut(|contexts| contexts.remove(&(ctx as usize)).map(|(_, data)| data))
}

pub(crate) fn engine(ctx: Ptr) -> Option<Rc<LightJs>> {
  CONTEXTS.with_borrow(|contexts| contexts.get(&(ctx as usize)).map(|(api, _)| api.clone()))
}

pub(crate) fn data<T: 'static>(ctx: Ptr) -> Option<Rc<T>> {
  let data = CONTEXTS.with(|contexts| {
    let contexts = contexts.try_borrow().ok()?;
    Some(contexts.get(&(ctx as usize))?.1.clone())
  })?;
  data.downcast().ok()
}

// The first context of this thread whose data is a `T` that `found` accepts.
pub(crate) fn find<T: 'static>(found: impl Fn(&T) -> bool) -> Option<(Ptr, Rc<T>)> {
  CONTEXTS.with_borrow(|contexts| {
    contexts.iter().find_map(|(&ctx, (_, data))| {
      data.downcast_ref::<T>().filter(|value| found(value))?;
      Some((ctx as Ptr, data.clone().downcast().ok()?))
    })
  })
}

// The contexts of this thread whose data is a `T`.
pub(crate) fn contexts<T: 'static>() -> Vec<(Ptr, Rc<T>)> {
  CONTEXTS.with_borrow(|contexts| {
    contexts
      .iter()
      .filter_map(|(&ctx, (_, data))| Some((ctx as Ptr, data.clone().downcast().ok()?)))
      .collect()
  })
}

// Replace lone-surrogate escapes with \ufffd: serde_json rejects them.
pub(crate) fn well_formed(json: &mut str) {
  let mut from = 0;
  while let Some(at) = json.get(from..).and_then(|rest| rest.find('\\')) {
    let at = from + at;
    // SAFETY: ASCII bytes replace ASCII bytes, so the text stays UTF-8.
    if let Some(escape) = unsafe { json.as_bytes_mut() }.get_mut(at + 1..at + 6)
      && escape[..2] == *b"ud"
      && matches!(escape[2], b'8'..=b'9' | b'a'..=b'f')
    {
      escape[1..].copy_from_slice(b"fffd");
    }
    from = at + 2;
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  // Account for script time without counting time the OS spends running other tests.
  fn run(api: &LightJs, ms: u64) {
    api.busy.set(api.busy.get() + Duration::from_millis(ms));
  }

  // The three functions that each host call of a page goes through take any arguments. LightJS reads `arguments` in place
  // only in a function without parameters that has simple statements and ends without a tail call. Any other form, or a
  // property named `arguments` or `caller` in the same script, costs an array or an object per call and nothing else
  // shows it. So this reads the scripts as the runtime has them, after the build shortened them.
  #[test]
  fn wrappers_of_host_calls_keep_the_form_that_needs_no_arguments_object() {
    for (script, head) in [
      (include_str!("prelude.js"), "native = id => function() {"),
      (js!("bootstrap.js"), "call=function(){"),
      (js!("dom.js"), "call=function(){"),
    ] {
      let (_, rest) = script.split_once(head).expect("A wrapper has parameters");
      let mut depth = 1;
      let end = rest.find(|char| {
        depth += i32::from(char == '{') - i32::from(char == '}');
        depth == 0
      });
      let body = &rest[..end.unwrap()];
      assert!(body.contains("arguments.length") && body.contains("arguments[3]"));
      for other in ["...", "typeof", "switch", "=>", "function", "?", "break"] {
        assert!(!body.contains(other), "{other} in {body}");
      }
      let (_, result) = body.rsplit_once("return ").unwrap();
      let result = result.trim().trim_end_matches(';');
      assert!(
        result.chars().all(char::is_alphanumeric),
        "A tail call in {body}"
      );
      assert_eq!(body.matches("return").count(), 1);
      let script = script.replace("...arguments", "");
      assert!(!script.contains(".arguments") && !script.contains(".caller"));
    }
  }

  #[test]
  fn lone_surrogates_become_replacements() {
    let mut json = r#"["a\ud83d","\\ud83d","\n\udfff","\u001f"]"#.to_owned();
    well_formed(&mut json);
    assert_eq!(json, r#"["a\ufffd","\\ud83d","\n\ufffd","\u001f"]"#);
  }

  #[test]
  fn a_small_periodic_task_after_a_burst_lets_the_engine_shrink() {
    let api = LightJs::load().unwrap();
    let start = api.busy_mark.get().0;
    run(&api, 150);
    let first = api.next_shrink(start);
    assert_eq!(first, start + Duration::from_secs(1));
    run(&api, 15);
    assert!(!api.sample_shrink(first));
    let deadline = first + Duration::from_secs(5);
    for second in 1..=5 {
      let now = first + Duration::from_secs(second);
      run(&api, 15);
      assert_eq!(api.next_shrink(now), deadline);
    }
    assert!(api.sample_shrink(deadline));
  }

  #[test]
  fn small_runs_of_an_idle_loop_do_not_wake_it_each_second() {
    let api = LightJs::load().unwrap();
    api.live.set(1);
    let start = api.busy_mark.get().0;
    run(&api, 30);
    let first = api.next_shrink(start);
    assert_eq!(first, start + Duration::from_secs(1));
    assert!(!api.sample_shrink(first));
    for second in 1..=3 {
      run(&api, 1);
      assert_eq!(
        api.next_shrink(first + Duration::from_secs(second)),
        first + Duration::from_secs(30)
      );
    }
  }

  #[test]
  fn an_idle_engine_sleeps_until_its_shrink_can_be_due() {
    let api = LightJs::load().unwrap();
    let start = api.busy_mark.get().0;
    assert_eq!(api.shrink_at(), None);
    run(&api, 30);
    let first = api.next_shrink(start);
    assert!(!api.sample_shrink(first));
    assert_eq!(api.next_shrink(first), first + Duration::from_secs(5));
    api.live.set(1);
    assert_eq!(api.next_shrink(first), first + Duration::from_secs(30));
    run(&api, 120);
    let second = api.next_shrink(first);
    assert_eq!(second, first + Duration::from_secs(1));
    assert!(!api.sample_shrink(second));
    assert_eq!(api.next_shrink(second), second + Duration::from_secs(5));
  }
}
