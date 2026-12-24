pub mod aot;
pub(crate) mod cache;
pub(crate) mod context;
pub(crate) mod encoding;
pub(crate) mod payload;
mod single_byte;

use anyhow::{Context, Result, bail, ensure};
use bbtree::unsync::BBTreeMap;
use libloading::Library;
use std::{
  cell::RefCell,
  ffi::{c_char, c_void},
  path::{Path, PathBuf},
  ptr,
  rc::Rc,
};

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
pub(crate) type Callback = unsafe extern "C" fn(Ptr, Ptr, Ptr, usize, *const Ptr, *mut Ptr) -> Ptr;

struct Script {
  url: &'static str,
  source: fn() -> &'static str,
  bytecode: Option<&'static [u8]>,
}
struct Scripts {
  list: Vec<Script>,
  building: bool,
}
static SCRIPTS: std::sync::Mutex<Scripts> = std::sync::Mutex::new(Scripts {
  list: Vec::new(),
  building: false,
});

pub struct JavaScriptCore {
  aot: Option<&'static aot::Image>,
  group: Ptr,
  group_release: unsafe extern "C" fn(Ptr),
  garbage_collect: unsafe extern "C" fn(Ptr),
  shrink: unsafe extern "C" fn(Ptr, bool),
  heap_usage: unsafe extern "C" fn(Ptr, *mut usize) -> u64,
  trimmed_capacity: std::cell::Cell<Option<u64>>,
  bundled: std::cell::OnceCell<Option<cache::CompileCache>>,
  bytecode: RefCell<rustc_hash::FxHashMap<[u8; 32], bytes::Bytes>>,
  drain: unsafe extern "C" fn(Ptr),
  async_context: unsafe extern "C" fn(Ptr) -> Ptr,
  set_async_context: unsafe extern "C" fn(Ptr, Ptr),
  error_stack_prepare: unsafe extern "C" fn(Ptr, Ptr),
  global_prototype: unsafe extern "C" fn(Ptr, Ptr),
  evaluate_latin1:
    unsafe extern "C" fn(Ptr, *const c_char, usize, Ptr, Ptr, *const u8, usize, *mut Ptr) -> Ptr,
  create_bytecode: unsafe extern "C" fn(Ptr, *const c_char, usize, Ptr, *mut usize) -> *mut u8,
  busy: std::cell::Cell<std::time::Duration>,
  busy_mark: std::cell::Cell<(std::time::Instant, std::time::Duration)>,
  burst: std::cell::Cell<bool>,
  quiet: std::cell::Cell<std::time::Instant>,
  shrunk: std::cell::Cell<std::time::Instant>,
  ticks: std::cell::Cell<(std::time::Duration, u32)>,
  page_ticks: std::cell::Cell<u32>,
  inspectable: unsafe extern "C" fn(Ptr, bool),
  pub(crate) extra_memory: unsafe extern "C" fn(Ptr, usize),
  // Native bytes that `add_memory` reported since its last synchronous GC.
  reported: std::cell::Cell<usize>,
  // An older library has no such functions. Buffers are then copied, and shared buffers can't be sent.
  contents: payload::Contents,
  terminate: unsafe extern "C" fn(Ptr),
  set_deferred: unsafe extern "C" fn(Ptr, Option<extern "C" fn(Ptr)>, Ptr),
  run_deferred: unsafe extern "C" fn(Ptr) -> bool,
  wait_delay: unsafe extern "C" fn(Ptr) -> f64,
  deferred_waker: std::cell::OnceCell<Box<Waker>>,
  // Chunks that JSC reads in place. They go with the VM, after `group_release`.
  pub(crate) chunks: RefCell<Vec<bytes::Bytes>>,
  set_name: unsafe extern "C" fn(Ptr, Ptr),
  execution_limit: Limit,
  create: unsafe extern "C" fn(Ptr, Ptr) -> Ptr,
  release: unsafe extern "C" fn(Ptr),
  pub(crate) string_create: unsafe extern "C" fn(*const u16, usize) -> Ptr,
  string_create_utf8: unsafe extern "C" fn(*const c_char) -> Ptr,
  pub(crate) string_release: unsafe extern "C" fn(Ptr),
  pub(crate) evaluate: unsafe extern "C" fn(Ptr, Ptr, Ptr, Ptr, i32, *mut Ptr) -> Ptr,
  pub(crate) to_string: unsafe extern "C" fn(Ptr, Ptr, *mut Ptr) -> Ptr,
  pub(crate) make_string: unsafe extern "C" fn(Ptr, Ptr) -> Ptr,
  json_value: unsafe extern "C" fn(Ptr, Ptr) -> Ptr,
  pub(crate) typed_bytes: unsafe extern "C" fn(Ptr, Ptr, *mut Ptr) -> Ptr,
  pub(crate) typed_length: unsafe extern "C" fn(Ptr, Ptr, *mut Ptr) -> usize,
  pub(crate) typed_offset: unsafe extern "C" fn(Ptr, Ptr, *mut Ptr) -> usize,
  pub(crate) make_buffer: unsafe extern "C" fn(
    Ptr,
    Ptr,
    usize,
    Option<unsafe extern "C" fn(Ptr, Ptr)>,
    Ptr,
    *mut Ptr,
  ) -> Ptr,
  pub(crate) invoke: unsafe extern "C" fn(Ptr, Ptr, Ptr, usize, *const Ptr, *mut Ptr) -> Ptr,
  pub(crate) protect: unsafe extern "C" fn(Ptr, Ptr),
  pub(crate) unprotect: unsafe extern "C" fn(Ptr, Ptr),
  object_make: unsafe extern "C" fn(Ptr, Ptr, Ptr) -> Ptr,
  set_prototype: unsafe extern "C" fn(Ptr, Ptr, Ptr),
  pub(crate) global: unsafe extern "C" fn(Ptr) -> Ptr,
  pub(crate) function: unsafe extern "C" fn(Ptr, Ptr, Callback) -> Ptr,
  pub(crate) get: unsafe extern "C" fn(Ptr, Ptr, Ptr, *mut Ptr) -> Ptr,
  rejection_callback: unsafe extern "C" fn(Ptr, Ptr, *mut Ptr),
  module_loader: unsafe extern "C" fn(Ptr, Ptr),
  pub(crate) set: unsafe extern "C" fn(Ptr, Ptr, Ptr, Ptr, u32, *mut Ptr),
  pub(crate) undefined: unsafe extern "C" fn(Ptr) -> Ptr,
  pub(crate) null: unsafe extern "C" fn(Ptr) -> Ptr,
  pub(crate) boolean: unsafe extern "C" fn(Ptr, bool) -> Ptr,
  pub(crate) number: unsafe extern "C" fn(Ptr, f64) -> Ptr,
  pub(crate) is_function: unsafe extern "C" fn(Ptr, Ptr) -> bool,
  pub(crate) value_type: unsafe extern "C" fn(Ptr, Ptr) -> u32,
  pub(crate) to_number: unsafe extern "C" fn(Ptr, Ptr, *mut Ptr) -> f64,
  pub(crate) to_boolean: unsafe extern "C" fn(Ptr, Ptr) -> bool,
  pub(crate) string_length: unsafe extern "C" fn(Ptr) -> usize,
  pub(crate) string_chars: unsafe extern "C" fn(Ptr) -> *const u16,
  pub(crate) typed_kind: unsafe extern "C" fn(Ptr, Ptr, *mut Ptr) -> u32,
  pub(crate) typed_buffer: unsafe extern "C" fn(Ptr, Ptr, *mut Ptr) -> Ptr,
  pub(crate) buffer_bytes: unsafe extern "C" fn(Ptr, Ptr, *mut Ptr) -> Ptr,
  pub(crate) buffer_length: unsafe extern "C" fn(Ptr, Ptr, *mut Ptr) -> usize,
  pub(crate) get_index: unsafe extern "C" fn(Ptr, Ptr, u32, *mut Ptr) -> Ptr,
  pub(crate) set_index: unsafe extern "C" fn(Ptr, Ptr, u32, Ptr, *mut Ptr),
  make_error: unsafe extern "C" fn(Ptr, usize, *const Ptr, *mut Ptr) -> Ptr,
  make_array: unsafe extern "C" fn(Ptr, usize, *const Ptr, *mut Ptr) -> Ptr,
  typed_from_buffer: unsafe extern "C" fn(Ptr, u32, Ptr, usize, usize, *mut Ptr) -> Ptr,
  memory: unsafe extern "C" fn(Ptr) -> Ptr,
  heap_sizes: unsafe extern "C" fn(Ptr) -> Ptr,
  proxy_target: unsafe extern "C" fn(Ptr) -> Ptr,
  pub(crate) json_string: unsafe extern "C" fn(Ptr, Ptr, u32, *mut Ptr) -> Ptr,
  get_chars: unsafe extern "C" fn(Ptr, Ptr, *mut usize, *mut bool) -> *const c_void,
  get_bytes: unsafe extern "C" fn(Ptr, Ptr, *mut Ptr, *mut usize) -> bool,
  eval_enabled: unsafe extern "C" fn(Ptr, bool, Ptr),
  make_latin1: unsafe extern "C" fn(Ptr, *const u8, usize) -> Ptr,
  make_utf16: unsafe extern "C" fn(Ptr, *const u16, usize) -> Ptr,
  make_utf8: unsafe extern "C" fn(Ptr, *const c_char, usize) -> Ptr,
  make_uint8: unsafe extern "C" fn(Ptr, usize, *mut Ptr, *mut Ptr) -> Ptr,
  to_utf8: unsafe extern "C" fn(*const c_void, usize, bool, *mut c_char) -> usize,
}

type Limit = unsafe extern "C" fn(Ptr, f64, Option<unsafe extern "C" fn(Ptr, Ptr) -> bool>, Ptr);
type InspectorMessage = unsafe extern "C" fn(Ptr, *const c_char, usize);
type InspectorPause = unsafe extern "C" fn(Ptr, *mut bool);

struct Inspector {
  connect: unsafe extern "C" fn(Ptr, InspectorMessage, InspectorPause, Ptr) -> Ptr,
  dispatch: unsafe extern "C" fn(Ptr, *const c_char, usize),
  disconnect: unsafe extern "C" fn(Ptr, Ptr),
}

// Every VM loads the same library, so one table serves all of them.
static INSPECTOR: std::sync::OnceLock<Option<Inspector>> = std::sync::OnceLock::new();

fn inspector() -> Result<&'static Inspector> {
  INSPECTOR
    .get()
    .and_then(Option::as_ref)
    .context("This JavaScriptCore has no inspector. Rebuild it with scripts/build-jsc.sh")
}

// Returns the connection, which `inspector_disconnect` closes.
pub(crate) fn inspector_connect(ctx: usize) -> Result<Ptr> {
  let inspector = inspector()?;
  Ok(unsafe { (inspector.connect)(ctx as Ptr, inspector_message, inspector_pause, ctx as Ptr) })
}

pub(crate) fn inspector_dispatch(ctx: usize, message: &str) -> Result<()> {
  let inspector = inspector()?;
  unsafe { (inspector.dispatch)(ctx as Ptr, message.as_ptr().cast(), message.len()) };
  Ok(())
}

pub(crate) fn inspector_disconnect(ctx: Ptr, connection: Ptr) {
  if let Some(inspector) = INSPECTOR.get().and_then(Option::as_ref) {
    unsafe { (inspector.disconnect)(ctx, connection) };
  }
}

pub fn library_name(platform: &str) -> Result<&'static str> {
  match platform {
    "macos" => Ok("libJavaScriptCore.dylib"),
    "linux" => Ok("libJavaScriptCore.so"),
    "windows" => Ok("JavaScriptCore.dll"),
    _ => bail!("Unsupported JavaScriptCore platform: {platform}"),
  }
}

// Keep module code outside the loader scope to hide internals such as `compile`. Expose only `$omappDefine`.
pub fn script_source(files: &BBTreeMap<String, String>, execute: bool) -> String {
  let app = files.get("app.js").map_or("", String::as_str);
  if execute && app.starts_with(aot::AOT_PREFIX) {
    return app.to_owned();
  }
  let modules = js!("modules.js");
  let mut source = String::with_capacity(modules.len() + app.len() + 64);
  source.push_str("(()=>{");
  source.push_str(modules);
  source.push_str("})()(($omappDefine)=>{\n");
  source.push_str(app);
  source.push_str(if execute { "\n},true);" } else { "\n},false);" });
  source
}

pub fn library_path(executable: &Path, platform: &str) -> Result<PathBuf> {
  let executable = executable.canonicalize()?;
  let directory = executable
    .parent()
    .context("Missing executable directory")?;
  let name = library_name(platform)?;
  // A built app must never load a library named by the environment or the build machine.
  if [
    "app.bundle",
    "app.js",
    "../Resources/app.bundle",
    "../Resources/app.js",
  ]
  .iter()
  .any(|bundle| directory.join(bundle).is_file())
    && executable == std::env::current_exe()?.canonicalize()?
  {
    return ["../Frameworks", "."]
      .iter()
      .map(|folder| directory.join(folder).join(name))
      .find(|path| path.is_file())
      .context("The app's JavaScriptCore library is missing");
  }
  if let Some(path) = std::env::var_os("OMAPP_JSC_LIBRARY") {
    let path = PathBuf::from(path);
    anyhow::ensure!(
      path.is_file(),
      "OMAPP_JSC_LIBRARY needs a standalone library file: {}",
      path.display()
    );
    return Ok(path.canonicalize()?);
  }
  let mut candidates = Vec::with_capacity(3);
  if platform == "macos" {
    candidates.push(directory.join("../Frameworks").join(name));
  }
  candidates.push(directory.join(name));
  candidates.push(Path::new(env!("OMAPP_JSC_BUILD_DIR")).join(name));
  for path in &candidates {
    if path.is_file() {
      return Ok(path.canonicalize()?);
    }
  }
  bail!(
    "Bun JavaScriptCore is unavailable. Run bash scripts/build-jsc.sh, or set OMAPP_JSC_LIBRARY to its shared library. Searched: {}",
    candidates
      .iter()
      .map(|path| path.display().to_string())
      .collect::<Vec<_>>()
      .join(", ")
  )
}

// JSC threads outlive every handle, so the library must never unmap. On Linux the runtime also links
// WebKitGTK, which loads the system JavaScriptCore with the same C++ symbols. Deep binding makes Bun's
// library resolve its own symbols first, not the system copy's.
#[cfg(unix)]
/// # Safety
/// The initializers of the library run.
pub unsafe fn open_library(path: &Path) -> std::result::Result<Library, libloading::Error> {
  use libloading::os::unix::{Library, RTLD_LOCAL, RTLD_NOW};
  #[cfg(all(target_os = "linux", target_env = "gnu"))]
  let flags = RTLD_NOW | RTLD_LOCAL | libc::RTLD_NODELETE | libc::RTLD_DEEPBIND;
  #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
  let flags = RTLD_NOW | RTLD_LOCAL | libc::RTLD_NODELETE;
  unsafe { Library::open(Some(path), flags) }.map(Into::into)
}

#[cfg(not(unix))]
/// # Safety
/// The initializers of the library run.
pub unsafe fn open_library(path: &Path) -> std::result::Result<Library, libloading::Error> {
  unsafe { Library::new(path) }
}

// One library for all engines, never unloaded, so tables of its functions stay valid.
static LIBRARY: std::sync::OnceLock<(Library, PathBuf)> = std::sync::OnceLock::new();

impl JavaScriptCore {
  pub fn load() -> Result<Rc<Self>> {
    // The options are in the environment from the load of the library to its first group. Threads that load
    // at the same time, as tests do, must not read the environment while another one changes it.
    static FIRST: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let first = FIRST
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
    // Set JSC options before the first group and before other threads start. Only then is set_var
    // sound.
    // On Windows JSC has its own C runtime, which copies the environment of the process when the library
    // loads, so the options are set before that.
    // The calls of std take its lock of the environment, so a thread that starts a process waits.
    let set_option = |name: &str, value: &str| unsafe {
      match value {
        "" => std::env::remove_var(name),
        value => std::env::set_var(name, value),
      }
    };
    let options = [
      ("JSC_alwaysUseSharedArrayBuffer", "1"),
      // Limit heap growth to about 2x live size instead of 4x on machines with at least 16 GB.
      ("JSC_heapGrowthMaxIncrease", "1"),
      // Sweep after each collection: JSC's timer never fires on the generic event loop, leaving
      // dead cells resident.
      ("JSC_sweepSynchronously", "1"),
      // Let cold bytecode and idle regular expressions go while active functions stay compiled.
      ("JSC_useUnlinkedCodeBlockJettisoning", "1"),
      ("JSC_releaseIdleRegExpCodeWhenShrinkingFootprint", "1"),
      // In JSC's cell cage every block the heap holds stays resident. AOT images use wide
      // references, which need no cage.
      ("JSC_markedBlockCageSizeInMB", "0"),
      // Start the baseline JIT 4x later, so code that runs only at startup keeps no machine code.
      // This saves about 4 MB.
      ("JSC_thresholdForJITAfterWarmUp", "2000"),
      ("JSC_thresholdForJITSoon", "400"),
      // Start the FTL JIT 10x later, so warm UI code stays in the DFG JIT. FTL compiles of such code
      // took about 2% CPU and 17 MB while a React page scrolled. Hot loops still reach FTL.
      ("JSC_thresholdForFTLOptimizeAfterWarmUp", "1000000"),
    ];
    let (library, path) = match LIBRARY.get() {
      Some(loaded) => loaded,
      None => {
        let path = library_path(&std::env::current_exe()?, std::env::consts::OS)?;
        for (name, value) in options {
          set_option(name, value);
        }
        let library = unsafe { open_library(&path) }
          .with_context(|| format!("Cannot load Bun JavaScriptCore from {}", path.display()))?;
        // The newest function of scripts/jsc-patches.
        ensure!(
          unsafe { library.get::<Ptr>(b"JSContextGroupHeapUsage\0") }.is_ok(),
          "{} is older than this runtime. Run bash scripts/build-jsc.sh",
          path.display()
        );
        let _ = LIBRARY.set((library, path));
        LIBRARY.get().unwrap()
      }
    };
    let image = if cfg!(target_os = "macos") {
      path.with_file_name("../Resources/app.dylib")
    } else {
      path.with_file_name(aot::image_name(std::env::consts::OS))
    };
    // The AOT runtime library is built without the inspector.
    INSPECTOR.get_or_init(|| unsafe {
      Some(Inspector {
        connect: *library.get(b"JSGlobalContextConnectInspector\0").ok()?,
        dispatch: *library
          .get(b"JSGlobalContextDispatchInspectorMessage\0")
          .ok()?,
        disconnect: *library.get(b"JSGlobalContextDisconnectInspector\0").ok()?,
      })
    });
    unsafe {
      let group_create: unsafe extern "C" fn() -> Ptr =
        *library.get(b"JSContextGroupCreateWithAsyncWait\0")?;
      static OPTIONS: std::sync::Once = std::sync::Once::new();
      let mut group = None;
      OPTIONS.call_once(|| {
        let _ = aot::load(library, &image);
        group = Some(group_create());
        for (name, _) in options {
          set_option(name, "");
        }
      });
      drop(first);
      Ok(Rc::new(Self {
        aot: aot::load(library, &image)?,
        group: group.unwrap_or_else(|| group_create()),
        inspectable: *library.get(b"JSGlobalContextSetInspectable\0")?,
        extra_memory: *library.get(b"JSReportExtraMemoryCost\0")?,
        terminate: *library.get(b"JSContextGroupTerminate\0")?,
        set_deferred: *library.get(b"JSContextGroupSetDeferredWorkCallback\0")?,
        run_deferred: *library.get(b"JSContextGroupRunDeferredWork\0")?,
        wait_delay: *library.get(b"JSContextGroupWaitDelay\0")?,
        deferred_waker: Default::default(),
        reported: Default::default(),
        chunks: Default::default(),
        contents: payload::Contents {
          take: *library.get(b"JSObjectTakeContents\0")?,
          bytes: *library.get(b"JSContentsGetBytes\0")?,
          make: *library.get(b"JSObjectMakeWithContents\0")?,
          release: *library.get(b"JSContentsRelease\0")?,
        },
        set_name: *library.get(b"JSGlobalContextSetName\0")?,
        execution_limit: *library.get(b"JSContextGroupSetExecutionTimeLimit\0")?,
        group_release: *library.get(b"JSContextGroupRelease\0")?,
        garbage_collect: *library.get(b"JSSynchronousGarbageCollectForDebugging\0")?,
        shrink: *library.get(b"JSContextGroupTrimIdleHeap\0")?,
        heap_usage: *library.get(b"JSContextGroupHeapUsage\0")?,
        trimmed_capacity: Default::default(),
        bundled: Default::default(),
        bytecode: Default::default(),
        drain: *library.get(b"JSGlobalContextDrainMicrotasks\0")?,
        async_context: *library.get(b"JSGlobalContextGetAsyncContext\0")?,
        set_async_context: *library.get(b"JSGlobalContextSetAsyncContext\0")?,
        error_stack_prepare: *library.get(b"JSGlobalContextSetErrorStackPrepare\0")?,
        global_prototype: *library.get(b"JSGlobalContextSetGlobalPrototype\0")?,
        evaluate_latin1: *library.get(b"JSEvaluateScriptLatin1\0")?,
        create_bytecode: *library.get(b"JSScriptCreateBytecodeLatin1\0")?,
        busy: Default::default(),
        busy_mark: std::cell::Cell::new((std::time::Instant::now(), Default::default())),
        burst: Default::default(),
        quiet: std::cell::Cell::new(std::time::Instant::now()),
        shrunk: std::cell::Cell::new(std::time::Instant::now()),
        ticks: Default::default(),
        page_ticks: std::cell::Cell::new((PAGE_LIMIT / PAGE_TICK) as u32),
        create: *library.get(b"JSGlobalContextCreateInGroup\0")?,
        release: *library.get(b"JSGlobalContextRelease\0")?,
        string_create: *library.get(b"JSStringCreateWithCharacters\0")?,
        string_create_utf8: *library.get(b"JSStringCreateWithUTF8CString\0")?,
        string_release: *library.get(b"JSStringRelease\0")?,
        evaluate: *library.get(b"JSEvaluateScript\0")?,
        to_string: *library.get(b"JSValueToStringCopy\0")?,
        make_string: *library.get(b"JSValueMakeString\0")?,
        json_value: *library.get(b"JSValueMakeFromJSONString\0")?,
        typed_bytes: *library.get(b"JSObjectGetTypedArrayBytesPtr\0")?,
        typed_length: *library.get(b"JSObjectGetTypedArrayByteLength\0")?,
        typed_offset: *library.get(b"JSObjectGetTypedArrayByteOffset\0")?,
        make_buffer: *library.get(b"JSObjectMakeArrayBufferWithBytesNoCopy\0")?,
        invoke: *library.get(b"JSObjectCallAsFunction\0")?,
        protect: *library.get(b"JSValueProtect\0")?,
        unprotect: *library.get(b"JSValueUnprotect\0")?,
        object_make: *library.get(b"JSObjectMake\0")?,
        set_prototype: *library.get(b"JSObjectSetPrototype\0")?,
        global: *library.get(b"JSContextGetGlobalObject\0")?,
        function: *library.get(b"JSObjectMakeFunctionWithCallback\0")?,
        get: *library.get(b"JSObjectGetProperty\0")?,
        rejection_callback: *library.get(b"JSGlobalContextSetUnhandledRejectionCallback\0")?,
        module_loader: *library.get(b"JSGlobalContextSetModuleLoader\0")?,
        set: *library.get(b"JSObjectSetProperty\0")?,
        undefined: *library.get(b"JSValueMakeUndefined\0")?,
        null: *library.get(b"JSValueMakeNull\0")?,
        boolean: *library.get(b"JSValueMakeBoolean\0")?,
        number: *library.get(b"JSValueMakeNumber\0")?,
        is_function: *library.get(b"JSObjectIsFunction\0")?,
        value_type: *library.get(b"JSValueGetType\0")?,
        to_number: *library.get(b"JSValueToNumber\0")?,
        to_boolean: *library.get(b"JSValueToBoolean\0")?,
        string_length: *library.get(b"JSStringGetLength\0")?,
        string_chars: *library.get(b"JSStringGetCharactersPtr\0")?,
        typed_kind: *library.get(b"JSValueGetTypedArrayType\0")?,
        typed_buffer: *library.get(b"JSObjectGetTypedArrayBuffer\0")?,
        buffer_bytes: *library.get(b"JSObjectGetArrayBufferBytesPtr\0")?,
        buffer_length: *library.get(b"JSObjectGetArrayBufferByteLength\0")?,
        get_index: *library.get(b"JSObjectGetPropertyAtIndex\0")?,
        set_index: *library.get(b"JSObjectSetPropertyAtIndex\0")?,
        make_error: *library.get(b"JSObjectMakeError\0")?,
        make_array: *library.get(b"JSObjectMakeArray\0")?,
        typed_from_buffer: *library.get(b"JSObjectMakeTypedArrayWithArrayBufferAndOffset\0")?,
        memory: *library.get(b"JSGetMemoryUsageStatistics\0")?,
        heap_sizes: *library.get(b"JSGetHeapSizeStatistics\0")?,
        proxy_target: *library.get(b"JSObjectGetProxyTarget\0")?,
        json_string: *library.get(b"JSValueCreateJSONString\0")?,
        get_chars: *library.get(b"JSValueGetStringCharacters\0")?,
        get_bytes: *library.get(b"JSValueGetBytes\0")?,
        eval_enabled: *library.get(b"JSGlobalContextSetEvalEnabled\0")?,
        make_latin1: *library.get(b"JSValueMakeStringLatin1\0")?,
        make_utf16: *library.get(b"JSValueMakeStringUTF16\0")?,
        make_utf8: *library.get(b"JSValueMakeStringUTF8\0")?,
        make_uint8: *library.get(b"JSObjectMakeUint8ArrayUninitialized\0")?,
        to_utf8: *library.get(b"JSStringConvertCharactersToUTF8\0")?,
      }))
    }
  }

  pub(crate) fn string(&self, text: &str) -> Ptr {
    let mut buffer = [0u8; 128];
    if text.len() < buffer.len() && !text.as_bytes().contains(&0) {
      buffer[..text.len()].copy_from_slice(text.as_bytes());
      return unsafe { (self.string_create_utf8)(buffer.as_ptr().cast()) };
    }
    // Room for the NUL, so the text is copied once.
    let mut owned = String::with_capacity(text.len() + 1);
    owned.push_str(text);
    self.string_owned(owned)
  }

  pub(crate) fn string_owned(&self, text: String) -> Ptr {
    if text.as_bytes().contains(&0) {
      let utf16: Vec<_> = text.encode_utf16().collect();
      return unsafe { (self.string_create)(utf16.as_ptr(), utf16.len()) };
    }
    let mut bytes = text.into_bytes();
    bytes.push(0);
    unsafe { (self.string_create_utf8)(bytes.as_ptr().cast()) }
  }

  pub(crate) fn text(&self, ctx: Ptr, value: Ptr) -> String {
    if let Some(chars) = self.chars(ctx, value) {
      return self.utf8_string(chars);
    }
    unsafe {
      let string = (self.to_string)(ctx, value, ptr::null_mut());
      if string.is_null() {
        return "JavaScript exception".into();
      }
      let value = (self.make_string)(ctx, string);
      (self.string_release)(string);
      self
        .chars(ctx, value)
        .map_or_else(String::new, |chars| self.utf8_string(chars))
    }
  }

  // JSC keeps pointing at `source` and `bytecode`, so both must outlive the VM.
  unsafe fn evaluate_latin1(
    &self,
    ctx: Ptr,
    source: &[u8],
    this: Ptr,
    url: Ptr,
    bytecode: &[u8],
    exception: *mut Ptr,
  ) -> Ptr {
    let bytecode_ptr = if bytecode.is_empty() {
      ptr::null()
    } else {
      bytecode.as_ptr()
    };
    unsafe {
      (self.evaluate_latin1)(
        ctx,
        source.as_ptr().cast(),
        source.len(),
        this,
        url,
        bytecode_ptr,
        bytecode.len(),
        exception,
      )
    }
  }

  pub(crate) fn runtime_module(&self, url: &str) -> Option<u32> {
    self.aot?.runtime(url)
  }

  // The AOT module of an app script that the build compiled.
  pub(crate) fn compiled_module(&self, source: &[u8]) -> Result<Option<u32>> {
    self.aot.map_or(Ok(None), |aot| aot.find(source))
  }

  // Call once per context, after the host installed its globals and before compiled code runs.
  pub(crate) fn attach_aot(&self, ctx: Ptr) {
    if let Some(aot) = self.aot {
      aot.attach(ctx);
    }
  }

  pub(crate) fn run_aot(&self, ctx: Ptr, module: u32, this: Ptr, exception: *mut Ptr) -> Ptr {
    let Some(aot) = self.aot else {
      return ptr::null_mut();
    };
    let function = aot.function(ctx, module, exception);
    if function.is_null() {
      return ptr::null_mut();
    }
    // entries read `process`, `require` and such from this argument. See the CLI's aot.rs.
    unsafe { (self.invoke)(ctx, function, this, 1, &(self.global)(ctx), exception) }
  }

  // Adds the time of a script run to the busy time.
  pub(crate) fn timed<R>(&self, run: impl FnOnce() -> R) -> R {
    let start = std::time::Instant::now();
    let result = run();
    self.busy.set(self.busy.get() + start.elapsed());
    result
  }

  // Counts watchdog ticks per busy value: JSC resets its budget per run but does not identify each tick's run.
  pub(crate) fn over_limit(&self) -> bool {
    let busy = self.busy.get();
    let ticks = match self.ticks.get() {
      (last, ticks) if last == busy => ticks + 1,
      _ => 1,
    };
    self.ticks.set((busy, ticks));
    let over = ticks >= self.page_ticks.get();
    if over {
      let limit = f64::from(ticks) * PAGE_TICK;
      eprintln!("omapp: stopped a page script that ran for more than {limit} seconds");
    }
    over
  }

  #[cfg(test)]
  pub(crate) fn set_page_limit(&self, seconds: f64) {
    self.page_ticks.set((seconds / PAGE_TICK).round() as u32);
  }

  // Runs FinalizationRegistry callbacks and async Wasm results that are due. JSC wakes the thread when they are.
  // Returns true while work is still to come, like an async Wasm compile, which keeps a script or worker alive.
  pub(crate) fn run_deferred(&self) -> bool {
    self.deferred_waker.get_or_init(|| {
      extern "C" fn wake(waker: Ptr) {
        unsafe { &*waker.cast::<Waker>() }.wake();
      }
      let waker = Box::new(Waker::current());
      unsafe {
        (self.set_deferred)(
          self.group,
          Some(wake),
          ptr::from_ref(&*waker).cast_mut().cast(),
        )
      };
      waker
    });
    self.timed(|| unsafe { (self.run_deferred)(self.group) })
  }

  pub(crate) fn terminator(&self) -> Terminator {
    Terminator(self.group as usize, self.terminate)
  }

  pub(crate) fn next_delay(&self, delay: i64) -> i64 {
    let wait = unsafe { (self.wait_delay)(self.group) };
    if wait < 0. {
      return delay;
    }
    let wait = wait.ceil().min(i32::MAX as f64) as i64;
    if delay < 0 { wait } else { delay.min(wait) }
  }

  fn quiet_deadline(&self) -> std::time::Instant {
    self.quiet.get() + std::time::Duration::from_secs(if self.burst.get() { 5 } else { 30 })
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
    if self.busy_rate(now) >= Duration::from_millis(20)
      || self
        .bundle_cache()
        .is_some_and(|cache| !cache.pending.borrow().is_empty())
    {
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

  // JSC's GC timers never fire here. Ignore idle polls and timers when scheduling costly collections that
  // discard compiled code.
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

  pub(crate) fn shrink_if_due(&self, keep_active_code: bool) -> bool {
    let now = std::time::Instant::now();
    // Publish startup bytecode at the first quiet sample, even if the heap is still warm.
    if let Some(cache) = self.bundle_cache()
      && !cache.pending.borrow().is_empty()
      && now.duration_since(self.busy_mark.get().0) >= std::time::Duration::from_secs(1)
      && self.busy_rate(now) < std::time::Duration::from_millis(20)
    {
      cache.flush(self);
    }
    if !self.sample_shrink(now) {
      return false;
    }
    self.busy.set(Default::default());
    self.busy_mark.set((now, Default::default()));
    self.burst.set(false);
    self.quiet.set(now);
    // Reusing space within the heap does not need another trim.
    let mut live = 0;
    let capacity = unsafe { (self.heap_usage)(self.group, &mut live) };
    let growth = self
      .trimmed_capacity
      .get()
      .map(|before| capacity.saturating_sub(before));
    if std::env::var_os("OMAPP_TRACE_GC").is_some() {
      eprintln!(
        "omapp: {:?} live={live} capacity={capacity} growth={growth:?}",
        std::thread::current().name()
      );
    }
    if now.duration_since(self.shrunk.get()).as_secs() < 300
      && growth.is_some_and(|bytes| bytes < (live as u64 / 4).clamp(2 << 20, 16 << 20))
    {
      return false;
    }
    self.shrunk.set(now);
    unsafe { (self.shrink)(self.group, keep_active_code) };
    self
      .trimmed_capacity
      .set(Some(unsafe { (self.heap_usage)(self.group, &mut live) }));
    true
  }
}

impl Drop for JavaScriptCore {
  fn drop(&mut self) {
    if let Some(cache) = self.bundle_cache() {
      cache.flush(self);
    }
    if self.deferred_waker.get().is_some() {
      unsafe { (self.set_deferred)(self.group, None, ptr::null_mut()) };
    }
    unsafe { (self.group_release)(self.group) };
  }
}

// The bytecode is never freed, because decoded code points into it.
fn create_bytecode(api: &JavaScriptCore, ctx: Ptr, url: &str, source: &str) -> &'static [u8] {
  let name = api.string(url);
  let mut size = 0;
  let data =
    unsafe { (api.create_bytecode)(ctx, source.as_ptr().cast(), source.len(), name, &mut size) };
  unsafe { (api.string_release)(name) };
  if data.is_null() {
    &[]
  } else {
    unsafe { std::slice::from_raw_parts(data, size) }
  }
}

// Stops the scripts of a VM from another thread.
#[derive(Clone, Copy)]
pub(crate) struct Terminator(usize, unsafe extern "C" fn(Ptr));

impl Terminator {
  pub(crate) fn terminate(self) {
    unsafe { (self.1)(self.0 as Ptr) };
  }
}

impl JavaScriptCore {
  pub(crate) fn prebuild(&self, webgpu: bool, node: bool, main_first: bool) {
    if self.aot.is_some() {
      return;
    }
    let mut scripts = SCRIPTS.lock().unwrap();
    let count = scripts.list.len();
    let node = if node { &NODE_SCRIPTS[..] } else { &[] };
    let mut order = [&WEB_SCRIPTS[..], &PAGE_SCRIPTS[..], node];
    if main_first {
      order.rotate_right(1);
    }
    for &(url, source) in order.into_iter().flatten() {
      if (webgpu || url != "omapp:gpu") && !scripts.list.iter().any(|script| script.url == url) {
        scripts.list.push(Script {
          url,
          source,
          bytecode: None,
        });
      }
    }
    if scripts.building || scripts.list.len() == count {
      return;
    }
    scripts.building = true;
    drop(scripts);
    let workers = if main_first { 2 } else { 1 };
    for _ in 0..workers {
      let _ = std::thread::Builder::new()
        .name("omapp-bytecode".into())
        .spawn(build_bytecode);
    }
  }
}

// The bytecode of a runtime script, or nothing yet. The first use builds it on another thread.
fn runtime_bytecode((url, source): Source) -> &'static [u8] {
  let (bytecode, build) = {
    let mut scripts = SCRIPTS.lock().unwrap();
    let found = scripts
      .list
      .iter()
      .find(|script| script.url == url)
      .map(|script| script.bytecode);
    if found.is_none() {
      scripts.list.push(Script {
        url,
        source,
        bytecode: None,
      });
    }
    let build = found == Some(None) && !scripts.building;
    scripts.building |= build;
    (found.flatten().unwrap_or_default(), build)
  };
  if build {
    let _ = std::thread::Builder::new()
      .name("omapp-bytecode".into())
      .spawn(build_bytecode);
  }
  bytecode
}

fn build_bytecode() -> Result<()> {
  let api = JavaScriptCore::load()?;
  let ctx = unsafe { (api.create)(api.group, ptr::null_mut()) };
  loop {
    let (url, source) = {
      let mut scripts = SCRIPTS.lock().unwrap();
      let Some(script) = scripts
        .list
        .iter_mut()
        .find(|script| script.bytecode.is_none())
      else {
        scripts.building = false;
        break;
      };
      // Claim the script. A VM that gets here first can still run it from source.
      script.bytecode = Some(&[]);
      (script.url, script.source)
    };
    let bytecode = create_bytecode(&api, ctx, url, source());
    let mut scripts = SCRIPTS.lock().unwrap();
    if let Some(script) = scripts.list.iter_mut().find(|script| script.url == url) {
      script.bytecode = Some(bytecode);
    }
  }
  unsafe { (api.release)(ctx) };
  Ok(())
}

type Mapped = (std::ops::Range<usize>, std::sync::Weak<memmap2::Mmap>);

static MAPPED: std::sync::Mutex<Vec<Mapped>> = std::sync::Mutex::new(Vec::new());

pub(crate) fn add_mapped(bundle: &std::sync::Arc<memmap2::Mmap>) {
  let range = bundle.as_ptr_range();
  let mut mapped = MAPPED.lock().unwrap();
  mapped.retain(|(_, bundle)| bundle.strong_count() > 0);
  mapped.push((
    range.start as usize..range.end as usize,
    std::sync::Arc::downgrade(bundle),
  ));
}

// JSC reads an ASCII script of a mapped bundle in place, so that mapping stays for the rest of the process.
fn in_place(source: &[u8]) -> bool {
  let range = source.as_ptr_range();
  let range = range.start as usize..range.end as usize;
  // Upgrade only the mapping that holds `source`. An upgrade of another mapping can make this thread drop it
  // last, after its owner dropped it, and Windows refuses to change a file that is still mapped.
  let bundle = MAPPED
    .lock()
    .unwrap()
    .iter()
    .filter(|(bundle, _)| bundle.start <= range.start && range.end <= bundle.end)
    .find_map(|(_, bundle)| bundle.upgrade());
  match bundle {
    Some(bundle) if source.is_ascii() => {
      std::mem::forget(bundle);
      true
    }
    _ => false,
  }
}

type Registered = (Rc<JavaScriptCore>, Rc<dyn std::any::Any>);

thread_local! {
    // The engine of each context of this thread, and the data of the host that made the context, for callbacks
    // that get only the context.
    static CONTEXTS: RefCell<rustc_hash::FxHashMap<usize, Registered>> = RefCell::default();
    static INSPECTOR_MESSAGES: RefCell<Vec<(usize, String)>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn register(ctx: Ptr, api: Rc<JavaScriptCore>, data: Rc<dyn std::any::Any>) {
  CONTEXTS.with_borrow_mut(|contexts| contexts.insert(ctx as usize, (api, data)));
}

pub(crate) fn forget(ctx: Ptr) -> Option<Rc<dyn std::any::Any>> {
  encoding::forget(ctx);
  CONTEXTS.with_borrow_mut(|contexts| contexts.remove(&(ctx as usize)).map(|(_, data)| data))
}

pub(crate) fn engine(ctx: Ptr) -> Option<Rc<JavaScriptCore>> {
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

pub(crate) fn inspector_messages() -> Vec<(usize, String)> {
  INSPECTOR_MESSAGES.take()
}

unsafe extern "C" fn inspector_message(ctx: Ptr, message: *const c_char, length: usize) {
  let message = unsafe { std::slice::from_raw_parts(message.cast::<u8>(), length) };
  let message = String::from_utf8_lossy(message).into_owned();
  INSPECTOR_MESSAGES.with_borrow_mut(|messages| messages.push((ctx as usize, message)));
}

type PauseHandler = unsafe extern "C" fn(usize, *mut bool);

static PAUSE_HANDLER: std::sync::OnceLock<PauseHandler> = std::sync::OnceLock::new();

// The handler runs while JSC is paused in a context. It must dispatch protocol messages until `done` is set.
pub(crate) fn set_pause_handler(handler: PauseHandler) {
  let _ = PAUSE_HANDLER.set(handler);
}

unsafe extern "C" fn inspector_pause(ctx: Ptr, done: *mut bool) {
  match PAUSE_HANDLER.get() {
    Some(handler) => unsafe { handler(ctx as usize, done) },
    None => drop(inspector_dispatch(
      ctx as usize,
      r#"{"id":0,"method":"Debugger.resume"}"#,
    )),
  }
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

const PAGE_LIMIT: f64 = 10.;
const PAGE_TICK: f64 = 0.1;

impl JavaScriptCore {
  pub(crate) fn throw(&self, ctx: Ptr, exception: *mut Ptr, message: &str) {
    if !exception.is_null() {
      let message = self.string(message);
      unsafe {
        *exception = (self.make_string)(ctx, message);
        (self.string_release)(message);
      }
    }
  }

  // Calls `function` with JSON arguments. `name` is for errors.
  pub(crate) fn call_json<T>(
    &self,
    ctx: Ptr,
    function: Ptr,
    name: &str,
    arguments: &[&str],
    read: impl FnOnce(Ptr) -> T,
  ) -> Result<T> {
    let mut exception = ptr::null_mut();
    let values: Vec<Ptr> = arguments
      .iter()
      .map(|argument| {
        let text = self.string(argument);
        let value = unsafe { (self.json_value)(ctx, text) };
        unsafe {
          (self.string_release)(text);
          // Values kept in a heap Vec are invisible to JSC's stack scan.
          (self.protect)(ctx, value);
        }
        value
      })
      .collect();
    let result = if values.iter().any(|value| value.is_null()) {
      Err(anyhow::anyhow!("Invalid JSON argument for {name}"))
    } else {
      let result = self.timed(|| unsafe {
        (self.invoke)(
          ctx,
          function,
          ptr::null_mut(),
          values.len(),
          values.as_ptr(),
          &mut exception,
        )
      });
      if exception.is_null() {
        Ok(read(result))
      } else {
        Err(anyhow::anyhow!("{}", self.text(ctx, exception)))
      }
    };
    for value in values.into_iter().filter(|value| !value.is_null()) {
      unsafe { (self.unprotect)(ctx, value) };
    }
    result
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::time::Duration;

  // Account for script time without counting time the OS spends running other tests.
  fn run(api: &JavaScriptCore, ms: u64) {
    api.busy.set(api.busy.get() + Duration::from_millis(ms));
  }

  #[test]
  fn strings_of_any_length_keep_nul_and_wide_characters() {
    let api = JavaScriptCore::load().unwrap();
    let context = context::Context::new(api.clone(), "test", false).unwrap();
    for text in [
      "short",
      "a\0b",
      &"\u{4f60}x".repeat(100),
      &"y\0".repeat(100),
    ] {
      let string = api.string(text);
      let value = unsafe { (api.make_string)(context.ptr(), string) };
      unsafe { (api.string_release)(string) };
      assert_eq!(api.text(context.ptr(), value), text);
    }
  }

  #[test]
  fn lone_surrogates_become_replacements_and_heap_text_is_not_in_place() {
    let mut json = r#"["a\ud83d","\\ud83d","\n\udfff","\u001f"]"#.to_owned();
    well_formed(&mut json);
    assert_eq!(json, r#"["a\ufffd","\\ud83d","\n\ufffd","\u001f"]"#);
    assert!(!in_place(b"heap"));
  }

  #[test]
  fn a_small_periodic_task_after_a_burst_lets_the_engine_shrink() {
    let api = JavaScriptCore::load().unwrap();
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
    let api = JavaScriptCore::load().unwrap();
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
    let api = JavaScriptCore::load().unwrap();
    let start = api.busy_mark.get().0;
    assert_eq!(api.shrink_at(), None);
    run(&api, 30);
    let first = api.next_shrink(start);
    assert!(!api.sample_shrink(first));
    assert_eq!(api.next_shrink(first), first + Duration::from_secs(30));
    run(&api, 120);
    let second = api.next_shrink(first);
    assert_eq!(second, first + Duration::from_secs(1));
    assert!(!api.sample_shrink(second));
    assert_eq!(api.next_shrink(second), second + Duration::from_secs(5));
  }
}
