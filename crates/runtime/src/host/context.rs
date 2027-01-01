use crate::{
  engine::{
    self, Callback, LightJs, Ptr, Role, Thrown, context::Context as Engine, encoding, payload,
    script_source, value,
  },
  host::Host,
};
use anyhow::{Context, Result, bail};
use bbtree::unsync::BBTreeMap;
use std::{cell::RefCell, collections::HashMap, rc::Rc};

pub(super) struct Binding {
  pub(super) api: Rc<LightJs>,
  pub(super) host: Rc<RefCell<Host>>,
  pub(super) role: Role,
  pub(super) sqlite: RefCell<crate::node::sqlite::State>,
  pub(super) web: RefCell<crate::web::State>,
  pub(super) ffi: crate::node::ffi::State,
  pub(super) node: RefCell<crate::node::State>,
  pub(super) inspected: std::cell::Cell<bool>,
  internal: Ptr,
  hooks: RefCell<HashMap<&'static str, Ptr>>,
}

impl Binding {
  // Finds a function of the internal object once, and keeps it protected until the context closes.
  pub(super) fn hook(&self, ctx: Ptr, name: &'static str) -> Result<Ptr> {
    if let Some(&function) = self.hooks.borrow().get(name) {
      return Ok(function);
    }
    let api = &self.api;
    let function = (api.get(ctx, self.internal, name)).unwrap_or(value::UNDEFINED);
    anyhow::ensure!(
      api.is_callable(ctx, function),
      "Missing JavaScript function: {name}"
    );
    api.protect(function);
    self.hooks.borrow_mut().insert(name, function);
    Ok(function)
  }
}

#[cfg(debug_assertions)]
thread_local! {
  static HOOKS_EXPOSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// Debug builds only: page realms that this thread makes after this call keep their hooks on the global object, for
// tests that call them from page code. `OMAPP_EXPOSE_HOOKS=1` does the same for a whole debug runtime.
#[cfg(debug_assertions)]
pub fn expose_hooks() {
  HOOKS_EXPOSED.set(true);
}

// The binding of a context of this thread.
pub(super) fn binding(ctx: Ptr) -> Option<Rc<Binding>> {
  engine::data(ctx)
}

// Lays out a page for a script, with its prepaint if `full`.
type Reflow = fn(u64, bool);

// Lets a page compile code while Rust evaluates one of its scripts, and restores the last value when it drops.
struct Armed(usize);
impl Drop for Armed {
  fn drop(&mut self) {
    ARMED.set(self.0);
  }
}

thread_local! {
    static ARMED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    // The render loop sets this, so engines without windows, like the CLI's, don't link the renderer.
    pub(crate) static REFLOW: std::cell::Cell<Option<Reflow>> = const { std::cell::Cell::new(None) };
    // The pages whose last layout for a script left the prepaint to the frame.
    pub(crate) static UNPAINTED: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
    pub(crate) static CLIPBOARD: std::cell::Cell<Option<Clipboard>> = const { std::cell::Cell::new(None) };
    // The render thread sets this, because only the main thread can make native calls.
    pub(crate) static NATIVE: std::cell::Cell<Option<NativeCall>> = const { std::cell::Cell::new(None) };
    // The render thread must stop before statics go, so the main thread sets this.
    pub(crate) static BEFORE_EXIT: std::cell::Cell<Option<fn()>> = const { std::cell::Cell::new(None) };
}

type Clipboard = fn(Option<serde_json::Value>) -> Option<serde_json::Value>;
type NativeCall = fn(&str, &serde_json::Value) -> Result<serde_json::Value>;

pub(crate) fn contexts() -> Vec<(usize, Role)> {
  engine::contexts::<Binding>()
    .into_iter()
    .map(|(ctx, binding)| (ctx as usize, binding.role))
    .collect()
}

pub(crate) fn connect_inspector(ctx: usize) -> Result<bool> {
  let binding = binding(ctx as Ptr).context("The JavaScript context is closed")?;
  if binding.inspected.replace(true) {
    return Ok(false);
  }
  engine::inspector::connect(ctx)?;
  Ok(true)
}

pub(crate) fn inspect(ctx: usize, message: &str) -> Result<()> {
  connect_inspector(ctx)?;
  engine::inspector::dispatch(ctx, message)
}

fn compile(api: &Rc<LightJs>, ctx: Ptr, args: &[Ptr]) -> Result<Ptr> {
  let binding = binding(ctx).context("The JavaScript context is closed")?;
  // Without jsExecute, pages compile only while Rust evaluates one of their own scripts, never from later strings.
  if matches!(binding.role, Role::Renderer(_))
    && ARMED.get() != ctx as usize
    && !binding
      .host
      .try_borrow()
      .is_ok_and(|host| host.app.features.has(crate::bundle::Feature::JsExecute))
  {
    bail!("EvalError: Code generation is disabled in pages");
  }
  api.compile(ctx, args)
}

// This runs only scripts of the app: a script of the bundle by name, or a file of the app by its `app:` URL for
// `importScripts()`. It never arms code generation. With a second argument, it only tells if the file is there.
fn chunk(api: &Rc<LightJs>, ctx: Ptr, args: &[Ptr]) -> Result<Ptr> {
  let binding = binding(ctx).context("The JavaScript context is closed")?;
  let name = args
    .first()
    .map_or_else(String::new, |&name| api.text(ctx, name));
  // The DOM for a page worker, as a function of its global object.
  if name == "omapp:dom" {
    let mut source = String::from("(function(globalThis){");
    for (_, script) in (engine::PAGE_SCRIPTS.iter()).filter(|script| script.0 != "omapp:gpu") {
      source += script();
    }
    source += "})";
    return (api.run(ctx, &source, &name, true)).map_err(|error| Thrown::new(error).into());
  }
  let host = binding.host.try_borrow().ok();
  let file = || crate::bundle::app_asset(&host.as_ref()?.app.assets, &url::Url::parse(&name).ok()?);
  if args.len() == 2 {
    return Ok(value::boolean(file().is_some()));
  }
  let source = match name.strip_prefix("app:///") {
    Some(_) => file()
      .and_then(|path| crate::bundle::read_file(&path, 256 << 20))
      .map(Into::into),
    None => host
      .as_ref()
      .and_then(|host| host.app.scripts.get(&name).cloned()),
  };
  drop(host);
  let name = name.strip_prefix("app:///").unwrap_or(&name);
  match source.filter(|source| std::str::from_utf8(source).is_ok()) {
    Some(source) => api.run_chunk(ctx, name, &source),
    None => bail!("Error: Missing bundled script: {name}"),
  }
}

fn ffi_call(api: &Rc<LightJs>, ctx: Ptr, args: &[Ptr]) -> Result<Ptr> {
  let binding = binding(ctx).context("The JavaScript context is closed")?;
  let (role, ffi) = (binding.role, &binding.ffi);
  let result = (|| -> Result<crate::node::ffi::Output> {
    let request = *args.first().context("Missing FFI request")?;
    if let Some(id) = value::as_number(request) {
      return ffi
        .invoke(api, ctx, role, id as u64, &args[1..])
        .map(crate::node::ffi::Output::Object);
    }
    let request = serde_json::from_str(&api.text(ctx, request))?;
    ffi.call(api, ctx, role, &request, &args[1..])
  })();
  let value = match result {
    Ok(crate::node::ffi::Output::Object(value)) => return Ok(value),
    Ok(crate::node::ffi::Output::Json(value)) => serde_json::json!({"value":value}),
    Err(error) if error.is::<Thrown>() => return Err(error),
    Err(error) => serde_json::json!({"error":error.to_string()}),
  };
  Ok(api.make_text(ctx, &value.to_string()))
}

// Bundles run one entry script per call of this source, so callers loop until it returns `false`.
pub(crate) const NEXT: &str = "this.__omappNext?.()";

// Fields drop in order, and the engine releases its realm, so it goes last.
pub struct JsContext {
  binding: Rc<Binding>,
  napi: Option<Rc<crate::node::napi::Root>>,
  engine: Engine,
}

impl JsContext {
  pub fn new(api: Rc<LightJs>, host: Rc<RefCell<Host>>, role: Role) -> Result<Self> {
    Self::new_interruptible(api, host, role, None)
  }

  pub fn new_interruptible(
    api: Rc<LightJs>,
    host: Rc<RefCell<Host>>,
    role: Role,
    interrupt: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
  ) -> Result<Self> {
    let devtools = !host.borrow().app.production;
    // Workers take the Node.js globals in `worker::run`, as only the ones of `node:worker_threads` get them.
    let worker = interrupt.is_some();
    let mut engine = Engine::new(api.clone(), worker || role == Role::Main)?;
    let _scope = api.scope();
    #[cfg(debug_assertions)]
    let exposed = HOOKS_EXPOSED.get() || std::env::var_os("OMAPP_EXPOSE_HOOKS").is_some();
    #[cfg(not(debug_assertions))]
    let exposed = false;
    engine.add_internal(matches!(role, Role::Renderer(_)) && !exposed)?;
    if matches!(role, Role::Renderer(_)) && !worker {
      engine.add_window_names()?;
    }
    if worker || matches!(role, Role::Main) {
      api.allow_wait();
    }
    let ctx = engine.ptr();
    let binding = Binding {
      api: api.clone(),
      host: host.clone(),
      role,
      sqlite: RefCell::default(),
      web: RefCell::new(crate::web::State::new(
        role,
        host.borrow().app.assets.clone(),
        super::worker::run,
      )),
      ffi: Default::default(),
      node: RefCell::default(),
      inspected: Default::default(),
      internal: engine.internal(),
      hooks: RefCell::default(),
    };
    let callback_api = api.clone();
    binding
      .sqlite
      .borrow_mut()
      .set_authorizer_callback(Rc::new(move |id, action, args| {
        let name = "__omappSqliteAuthorize";
        let function = self::binding(ctx)
          .context("The JavaScript context is closed")?
          .hook(ctx, name)?;
        callback_api
          .call_json(
            ctx,
            function,
            name,
            &[
              &id.to_string(),
              &action.to_string(),
              &serde_json::to_string(&args)?,
            ],
            |value| callback_api.text(ctx, value),
          )?
          .parse::<i32>()
          .context("Authorizer must return a SQLite authorization code")
      }));
    let callback_api = api.clone();
    binding
      .sqlite
      .borrow_mut()
      .set_function_callback(Rc::new(move |id, args| {
        let name = "__omappSqliteFunction";
        let function = self::binding(ctx)
          .context("The JavaScript context is closed")?
          .hook(ctx, name)?;
        callback_api.call_json(ctx, function, name, &[&id.to_string(), &args], |value| {
          callback_api.text(ctx, value)
        })
      }));
    binding.web.borrow_mut().configure_storage(
      &host.borrow().app,
      match role {
        Role::Renderer(id) | Role::Preload(id) => Some(id),
        Role::Main => None,
      },
    );
    let binding = Rc::new(binding);
    engine::register(ctx, api.clone(), binding.clone());
    let napi = role
      .has_node_apis()
      .then(|| crate::node::napi::Root::new(api.clone(), ctx, &host.borrow().store));
    if let Some(stop) = interrupt {
      api.limit_scripts(std::ptr::null_mut(), move || {
        stop.load(std::sync::atomic::Ordering::Acquire)
      });
    } else if let Role::Renderer(id) | Role::Preload(id) = role {
      // Every engine of this thread shares the limit.
      let link = host.borrow().link.clone();
      api.limit_pages(ctx, link.map(|link| (id, link)));
    }
    encoding::install(
      &api,
      ctx,
      &[
        ("digest", crate::node::system::digest),
        // The global `URL` of main is the one of Node.js, which knows no standard schemes.
        (
          "url",
          if matches!(role, Role::Main) {
            crate::web::url_parser::parts::<false>
          } else {
            crate::web::url_parser::parts::<true>
          },
        ),
      ],
    );
    let natives = [
      ("__omappNative", super::ops::call as Callback),
      ("__omappNow", engine::context::now),
      ("__omappLoadAddon", crate::node::napi::load),
      ("__omappFFINative", ffi_call),
    ];
    let count = if role.has_node_apis() {
      natives.len()
    } else {
      2
    };
    engine.install(true, false, &natives[..count])?;
    if role.has_node_apis() {
      api.set_global(
        ctx,
        "__omappIsProxy",
        api.helper_function(ctx, engine::Helper::IsProxy),
      );
    }
    if devtools || matches!(role, Role::Renderer(_)) {
      // Pages get the compiler only as `this` of their own scripts, see `eval_page`.
      if matches!(role, Role::Renderer(_)) {
        engine.add_scope(devtools);
      }
      engine.install(false, false, &[("__omappCompile", compile)])?;
    }
    engine.install(false, true, &[("__omappChunk", chunk)])?;
    let engine = Self {
      engine,
      binding,
      napi,
    };
    // Bootstrap scripts call into the host, so the host is only borrowed per check.
    let features = host.borrow().app.features;
    let disabled: Vec<_> = crate::bundle::Feature::ALL
      .into_iter()
      .filter(|&feature| !features.has(feature))
      .map(crate::bundle::Feature::name)
      .collect();
    engine.eval(
      &format!(
        "globalThis.__omappRole=[{},{}];globalThis.__omappDisabled={};",
        serde_json::to_string(&role)?,
        role.has_node_apis(),
        serde_json::to_string(&disabled)?
      ),
      "omapp:role",
    )?;
    if role.has_node_apis() {
      for &script in &engine::NODE_SCRIPTS {
        engine.run(script)?;
      }
    }
    for &script in &engine::WEB_SCRIPTS {
      engine.run(script)?;
    }
    engine.engine.take_hooks()?;
    if matches!(role, Role::Renderer(_)) {
      let dev = crate::bundle::DEV.load(std::sync::atomic::Ordering::Relaxed);
      if dev {
        engine.eval("globalThis.__omappInternal.__omappDev=true", "omapp:dev")?;
      }
      for &script in &engine::PAGE_SCRIPTS {
        // A worker loads the DOM later, if it needs it, see `chunk`.
        if match script.0 {
          "omapp:gpu" => features.has(crate::bundle::Feature::WebGpu),
          _ => !worker,
        } {
          engine.run(script)?;
        }
      }
      if !features.has(crate::bundle::Feature::JsExecute) {
        engine
          .engine
          .disable_eval("Code generation is disabled in pages")?;
      }
    }
    engine.eval(
      "delete globalThis.__omappRejection;delete globalThis.__omappModuleLoader;delete globalThis.__omappInternal",
      "omapp:internal",
    )?;
    if role == Role::Main && !worker {
      engine.call("__omappNodeGlobals", &[])?;
    }
    Ok(engine)
  }

  pub fn eval(&self, source: &str, url: &str) -> Result<String> {
    self.evaluate(source, url, false)
  }

  fn run(&self, script: engine::Source) -> Result<()> {
    let _scope = self.engine.api().scope();
    self.checked(script.0, self.engine.run(script)).map(drop)
  }

  fn checked(&self, url: &str, result: Result<Ptr, Ptr>) -> Result<Ptr> {
    result.map_err(|error| {
      let message = self.engine.api().text(self.engine.ptr(), error);
      self.log(url, &message);
      anyhow::anyhow!(message)
    })
  }

  pub fn eval_page(&self, source: &str, url: &str) -> Result<String> {
    let _armed = Armed(ARMED.replace(self.engine.ptr() as usize));
    self.evaluate(source, url, source.starts_with(crate::engine::BUNDLE))
  }

  // Runs a script of the runtime, which finds the internal functions of the page at `this`.
  pub fn eval_scoped(&self, source: &str, url: &str) -> Result<String> {
    let _armed = Armed(ARMED.replace(self.engine.ptr() as usize));
    self.evaluate(source, url, true)
  }

  // Runs the script of a page worker. As in browsers, its exception goes to `reportError()`, and the worker goes on.
  // The promise of a `module` script that imports the worker module goes to `__omappModuleWorker`.
  pub(crate) fn eval_worker(&self, source: &str, url: &str, module: bool) -> Result<()> {
    let (api, ctx) = (self.engine.api(), self.engine.ptr());
    let _armed = Armed(ARMED.replace(ctx as usize));
    let _scope = api.scope();
    let result = (self.engine).evaluate(source, url, source.starts_with(crate::engine::BUNDLE));
    let (hook, value) = match result {
      Ok(result) if module => ("__omappModuleWorker", result),
      Ok(_) => return Ok(()),
      Err(error) => ("__omappReportError", error),
    };
    let hook = self.binding.hook(ctx, hook)?;
    let _ = api.invoke(ctx, hook, &[value]);
    Ok(())
  }

  // The loop of a context without frames: it runs due tasks, then gives `wait` the time to the next timer or shrink,
  // and `handle` what `wait` got, until `handle` returns false. With `ends`, it also returns once no work is left,
  // with the exit code of `__omappFinish` when `finish`, else 0.
  pub(crate) fn run_idle<M>(
    &self,
    ends: bool,
    finish: bool,
    mut wait: impl FnMut(Option<std::time::Duration>) -> M,
    mut handle: impl FnMut(M) -> Result<bool>,
  ) -> Result<i32> {
    let api = self.engine.api();
    loop {
      let mut delay = self.tick()?;
      if ends && delay != 0 && !self.napi.as_ref().is_some_and(|napi| napi.pending()) {
        if !api.run_deferred() && self.call("__omappAlive", &[])? != "true" {
          if !finish {
            return Ok(0);
          }
          let code = self.call("__omappFinish", &[])?;
          if code != "-1" {
            return Ok(code.parse().unwrap_or(0));
          }
          continue;
        }
        // The deferred work above can queue timers.
        delay = self
          .call("__omappDelay", &[])?
          .parse::<f64>()
          .map_or(-1, |next| next.ceil() as i64);
      }
      if delay != 0 {
        api.slack();
      }
      engine::idle(true);
      let got = wait(api.wait(delay));
      if api.shrink_if_due() {
        #[cfg(target_os = "macos")]
        crate::native::malloc::flush();
      }
      engine::idle(false);
      if !handle(got)? {
        return Ok(0);
      }
    }
  }

  // Calls a function of the internal object with JSON arguments. Unlike a script of new text, it compiles nothing.
  pub fn call(&self, name: &'static str, arguments: &[&str]) -> Result<String> {
    self.call_read(name, arguments, |value| {
      self.engine.api().text(self.engine.ptr(), value)
    })
  }

  // Like `call`, but reads the result as JSON. `undefined` reads as `null`.
  pub fn call_value(&self, name: &'static str, arguments: &[&str]) -> Result<serde_json::Value> {
    let (api, ctx) = (self.engine.api(), self.engine.ptr());
    let text = self.call_read(name, arguments, |value| api.stringify(ctx, value))?;
    Ok(match text {
      Some(text) => serde_json::from_str(&text)?,
      None => serde_json::Value::Null,
    })
  }

  fn call_read<T>(
    &self,
    name: &'static str,
    arguments: &[&str],
    read: impl FnOnce(Ptr) -> T,
  ) -> Result<T> {
    let ctx = self.engine.ptr();
    let function = self.binding.hook(ctx, name)?;
    self
      .engine
      .api()
      .call_json(ctx, function, name, arguments, read)
  }

  fn evaluate(&self, source: &str, url: &str, scoped: bool) -> Result<String> {
    let api = self.engine.api();
    let _scope = api.scope();
    let result = self.engine.evaluate(source, url, scoped);
    Ok(api.text(self.engine.ptr(), self.checked(url, result)?))
  }

  // Like `call`, and logs an error to the console of the page.
  pub fn call_logged(&self, name: &'static str, arguments: &[&str], url: &str) -> Result<String> {
    self
      .call(name, arguments)
      .inspect_err(|error| self.log(url, &error.to_string()))
  }

  fn log(&self, url: &str, message: &str) {
    if crate::native::devtools::enabled() {
      crate::native::devtools::log(self.binding.role, "error", &format!("{url}: {message}"));
    }
  }

  pub(crate) fn receive(&self, payload: payload::Payload) -> Result<payload::Payload> {
    let _scope = self.engine.api().scope();
    let ctx = self.engine.ptr();
    let receiver = self.binding.hook(ctx, "__omappBridgeReceive")?;
    payload::receive(self.engine.api(), ctx, receiver, payload)
  }

  // Calls a function of the internal object with the items of a payload as its arguments.
  pub(crate) fn deliver(&self, function: &'static str, payload: payload::Payload) -> Result<()> {
    let _scope = self.engine.api().scope();
    let ctx = self.engine.ptr();
    let receiver = self.binding.hook(ctx, function)?;
    payload::bridge(self.engine.api(), ctx, receiver, payload).map(|_| ())
  }

  pub(crate) fn heap(&self) -> Result<serde_json::Value> {
    Ok(self.engine.api().heap())
  }

  pub fn collect_garbage(&self) {
    self.engine.collect_garbage();
  }

  // Runs due tasks for one slice, or less when a frame or input waits. 0 means that tasks are left.
  pub fn tick(&self) -> Result<i64> {
    Ok(self.slice()?.unwrap_or(0))
  }

  // Runs all due tasks, for loops that wait for no frames.
  pub fn tick_all(&self) -> Result<i64> {
    loop {
      if let Some(delay) = self.slice()? {
        return Ok(delay);
      }
    }
  }

  fn slice(&self) -> Result<Option<i64>> {
    let api = self.engine.api();
    if let Some(napi) = &self.napi {
      api.timed(|| {
        napi.sweep();
        napi.drain();
      });
    }
    api.run_deferred();
    // Storage events and channel messages from other contexts are read only after a wake that brought some.
    let events = self
      .binding
      .web
      .try_borrow()
      .is_ok_and(|web| web.events.swap(false, std::sync::atomic::Ordering::AcqRel));
    let mut arguments: &[&str] = if events { &["true"] } else { &[] };
    // `__omappTick` runs tasks for about 1 ms and returns -2 when tasks are left. Eight of these make the slice.
    for _ in 0..8 {
      let delay = self
        .call_read("__omappTick", std::mem::take(&mut arguments), |value| {
          self.engine.api().to_f64(self.engine.ptr(), value)
        })
        .inspect_err(|error| self.log("omapp:tick", &error.to_string()))?;
      if delay != -2. {
        // Delays can be fractional, so round up or the loop wakes before the timer is due.
        let delay = if delay.is_finite() {
          delay.ceil() as i64
        } else {
          -1
        };
        return Ok(Some(self.engine.api().next_delay(delay)));
      }
      if renderer::work_waiting() {
        break;
      }
    }
    Ok(None)
  }

  pub fn validate_bundle(&self, files: &BBTreeMap<String, String>) -> Result<()> {
    self.install(files)?;
    self.eval_page(&script_source(files, false), "omapp:validate")?;
    Ok(())
  }

  pub fn load_bundle(&self, files: &BBTreeMap<String, String>, entry: &str) -> Result<()> {
    self.load_main(files, &script_source(files, true), entry)
  }

  // `source` is a main script from `script_source`. A built app keeps it in its mapped bundle.
  pub fn load_main(
    &self,
    files: &BBTreeMap<String, String>,
    source: &str,
    entry: &str,
  ) -> Result<()> {
    self.install(files)?;
    self
      .eval_page(source, entry)
      .context("Cannot execute the app bundle")?;
    while self.eval_scoped(NEXT, entry)? == "true" {}
    // The loop starts only after `ready`, so the ticks of the module body run now, as in Node.js.
    self.call("__omappSettle", &[])?;
    Ok(())
  }

  fn install(&self, files: &BBTreeMap<String, String>) -> Result<()> {
    {
      let binding = binding(self.engine.ptr()).context("The JavaScript context is closed")?;
      let mut host = binding.host.borrow_mut();
      host.update_app(|app| app.install(files))?;
      if !host.app.scripts.is_empty() {
        let window = match binding.role {
          Role::Renderer(id) | Role::Preload(id) => Some(id),
          Role::Main => None,
        };
        binding
          .web
          .borrow_mut()
          .configure_storage(&host.app, window);
      }
    }
    Ok(())
  }
}

impl Drop for JsContext {
  fn drop(&mut self) {
    let _scope = self.engine.api().scope();
    if let Some(napi) = &self.napi {
      napi.close();
    }
    let binding =
      engine::forget(self.engine.ptr()).and_then(|data| data.downcast::<Binding>().ok());
    for function in self.binding.hooks.take().into_values() {
      self.engine.api().unprotect(function);
    }
    if let Some(binding) = &binding {
      if let Role::Preload(id) = binding.role
        && let Ok(mut host) = binding.host.try_borrow_mut()
      {
        host.bridge.remove(&id);
      }
      // Bridge code names contexts by their text form, like `preload:1`.
      let role = serde_json::to_string(&binding.role.to_string()).unwrap();
      for (ctx, peer) in engine::contexts::<Binding>() {
        if Rc::ptr_eq(&binding.host, &peer.host) {
          let name = "__omappBridgeClosed";
          if let Ok(function) = peer.hook(ctx, name) {
            let _ = peer.api.call_json(ctx, function, name, &[&role], drop);
          }
        }
      }
    }
    if self.binding.inspected.get() {
      engine::inspector::disconnect(self.engine.ptr() as usize);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::host::ops::{access, dispatch};

  fn page_host(id: u64, html: &str) -> Rc<RefCell<Host>> {
    let host = Rc::new(RefCell::new(Host::default()));
    host.borrow().store.borrow_mut().pages.insert(
      id,
      crate::render::Page {
        doc: crate::dom::Document::parse(html),
        dirty: false,
        ..Default::default()
      },
    );
    host
  }

  #[test]
  fn access_follows_roles_and_prefixes() {
    let (main, preload, page) = (Role::Main, Role::Preload(1), Role::Renderer(1));
    let check = |role, op: &str| access(role, op).map_err(|error| error.to_string());
    for op in ["log", "bridge.dispatch", "web.fetch", "web."] {
      for role in [main, preload, page] {
        assert!(check(role, op).is_ok(), "{op}");
      }
    }
    for (op, roles) in [
      ("node.loop", [true, true, false]),
      ("cwd", [true, true, false]),
      ("window", [true, false, false]),
      ("app.x", [true, false, false]),
      ("native.dialog", [true, false, false]),
      ("native.clipboard.read", [true, true, false]),
      ("native.clipboard.writeBuffer", [true, true, false]),
      ("native.dialog.showMessageBoxSync", [true, false, false]),
      ("native.image", [true, true, false]),
      ("native.imagex", [true, false, false]),
      ("bridge.expose", [false, true, false]),
      ("bridge.exposures", [false, false, true]),
      ("dom.open", [false, true, true]),
      ("dom.openx", [false, false, true]),
      ("terminal.write", [false, true, true]),
      ("web.serve.start", [true, false, false]),
      ("web.serve", [true, true, true]),
      ("web.tcp.connect", [true, true, false]),
    ] {
      for (role, allowed) in [main, preload, page].into_iter().zip(roles) {
        assert_eq!(check(role, op).is_ok(), allowed, "{op} {role:?}");
      }
    }
    for op in ["", ".", "x", "dom", "log.x", "bridge.x", "nodex.loop"] {
      assert_eq!(
        check(main, op),
        Err(format!("Unsupported host operation: {op}"))
      );
    }
    assert_eq!(
      check(page, "node.loop"),
      Err("node.loop is unavailable in page scripts".into())
    );
    assert_eq!(
      check(preload, "window"),
      Err("window is only available in the main context".into())
    );
    assert_eq!(
      check(preload, "dom.x"),
      Err("Unsupported host operation: dom.x".into())
    );
  }

  #[test]
  fn bundled_chunks_keep_nul_bytes_and_non_ascii_text() {
    let host = Rc::new(RefCell::new(Host::default()));
    let scripts = std::sync::Arc::new(std::collections::HashMap::from([
      (
        "script-1.js".to_owned(),
        bytes::Bytes::from_static(
          b"globalThis.a = `x\0y`.length; globalThis.f = function f() { return 1 };",
        ),
      ),
      (
        "script-2.js".to_owned(),
        bytes::Bytes::from("globalThis.b = '\u{4f60}\u{597d}';"),
      ),
    ]));
    host.borrow_mut().update_app(|app| app.scripts = scripts);
    let main = JsContext::new(LightJs::load().unwrap(), host, Role::Main).unwrap();
    let script = "__omappChunk('script-1.js'); __omappChunk('script-2.js'); \
            [a, f.toString(), b.length, b.charCodeAt(0)].join('|')";
    assert_eq!(
      main.eval(script, "test").unwrap(),
      "3|function f() { return 1 }|2|20320"
    );
  }

  #[test]
  fn chunks_run_again_and_the_engine_keeps_no_part_of_them() {
    let chunk = bytes::Bytes::from(b"globalThis.runs = (globalThis.runs ?? 0) + 1".to_vec());
    let host = Rc::new(RefCell::new(Host::default()));
    let scripts = std::collections::HashMap::from([("script-1.js".to_owned(), chunk.clone())]);
    host
      .borrow_mut()
      .update_app(|app| app.scripts = std::sync::Arc::new(scripts));
    let api = LightJs::load().unwrap();
    let main = JsContext::new(api.clone(), host.clone(), Role::Main).unwrap();
    let script = "__omappChunk('script-1.js'); __omappChunk('script-1.js'); runs";
    assert_eq!(main.eval(script, "test").unwrap(), "2");
    drop((main, api, host));
    assert!(chunk.is_unique());
  }

  #[test]
  fn a_bundle_chunk_gives_the_result_of_its_function() {
    let source = "(function omappBundle(){return this === globalThis && (id => id * 2)})";
    let host = Rc::new(RefCell::new(Host::default()));
    let scripts = [("script-1.js".to_owned(), source.into())].into();
    host
      .borrow_mut()
      .update_app(|app| app.scripts = std::sync::Arc::new(scripts));
    let main = JsContext::new(LightJs::load().unwrap(), host, Role::Main).unwrap();
    let result = main.eval("__omappChunk('script-1.js')(4)", "test").unwrap();
    assert_eq!(result, "8");
  }

  #[test]
  fn host_calls_refuse_buffer_lists_with_getters() {
    let main = JsContext::new(LightJs::load().unwrap(), Rc::default(), Role::Main).unwrap();
    main
      .engine
      .install(true, false, &[("testNative", crate::host::ops::call)])
      .unwrap();
    // A getter could detach the data that an earlier argument names, so it must not run.
    let script = "const data = new Uint8Array(8).fill(1), list = [];\
      Object.defineProperty(list, 0, { get() { globalThis.ran = true; data.buffer.transfer(); return new Uint8Array(1); } });\
      testNative('web.crypto.aes', 'ctr', new Uint8Array(16), new Uint8Array(16), data, list, 0, 128, null).length";
    let error = main.eval(script, "test").unwrap_err().to_string();
    assert!(error.contains("Invalid binary arguments"), "{error}");
    assert_eq!(main.eval("typeof ran", "test").unwrap(), "undefined");
  }

  #[test]
  fn native_functions_get_each_argument_and_return_handles_in_arrays() {
    let main = JsContext::new(LightJs::load().unwrap(), Rc::default(), Role::Main).unwrap();
    let handles: Callback = |api, ctx, args| {
      let items: Vec<_> = args.iter().map(|&value| api.hold(ctx, value)).collect();
      Ok(api.array(ctx, items))
    };
    (main.engine)
      .install(true, false, &[("testNative", handles)])
      .unwrap();
    let script = "const object = { x: 1 }; [[], [undefined], [1, undefined], [object, 'é', null], [1, 2, 3, object], \
      [1, 2, 3, 4, object], [1, 2, 3, 4, 5, object], Array(20).fill(object)].map(args => { const result = testNative(...args); \
      return result.length === args.length && result.every((value, index) => value === args[index]); }).join()";
    assert_eq!(main.eval(script, "test").unwrap(), ["true"; 8].join(","));
  }

  #[test]
  fn dispatched_clicks_run_activation_behavior() {
    let api = LightJs::load().unwrap();
    let host = page_host(1, "<body></body>");
    let page = JsContext::new(api, host, Role::Renderer(1)).unwrap();
    let script = "const box = document.createElement('input'); box.type = 'checkbox'; \
            document.body.append(box); const seen = []; box.addEventListener('change', () => seen.push('change')); \
            box.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true })); \
            const plain = document.createElement('input'); plain.type = 'checkbox'; \
            plain.dispatchEvent(new Event('click')); [box.checked, seen[0], plain.checked].join()";
    assert_eq!(page.eval(script, "test").unwrap(), "true,change,false");
  }

  #[test]
  fn storage_listeners_and_channels_make_no_host_calls_in_idle_tasks() {
    let api = LightJs::load().unwrap();
    let calls = |setup: &str| {
      let page = JsContext::new(
        api.clone(),
        page_host(1, "<body></body>"),
        Role::Renderer(1),
      )
      .unwrap();
      page.eval(setup, "setup").unwrap();
      page.tick().unwrap();
      let start = crate::host::ops::HOST_CALLS.with(std::cell::Cell::get);
      page
        .eval(
          "globalThis.n = 0; const next = () => { if (++n < 20) setTimeout(next, 0); }; next(); ''",
          "test",
        )
        .unwrap();
      while page.eval("String(n)", "test").unwrap() != "20" {
        page.tick().unwrap();
      }
      crate::host::ops::HOST_CALLS.with(std::cell::Cell::get) - start
    };
    let base = calls("''");
    assert_eq!(
      calls(
        "addEventListener('storage', () => {}); onstorage = () => {}; new BroadcastChannel('idle'); ''"
      ),
      base
    );
  }

  #[test]
  fn images_ask_for_sizes_once_per_choice() {
    let api = LightJs::load().unwrap();
    let calls = |srcset: &str| {
      let page = JsContext::new(
        api.clone(),
        page_host(1, "<body></body>"),
        Role::Renderer(1),
      )
      .unwrap();
      page.tick().unwrap();
      let start = crate::host::ops::HOST_CALLS.with(std::cell::Cell::get);
      page
        .eval(&format!("const image = document.createElement('img'); image.sizes = 'calc(50vw - 10px)'; image.srcset = '{srcset}'; ''"), "test")
        .unwrap();
      // The image chooses in a microtask, before the eval returns. Its load comes later.
      crate::host::ops::HOST_CALLS.with(std::cell::Cell::get) - start
    };
    // Both choose the same 400w source.
    assert_eq!(
      calls(
        "data:image/png;base64,AA 100w, data:image/png;base64,AB 200w, data:image/png;base64,AC 300w, data:image/png;base64,AD 400w"
      ),
      calls("data:image/png;base64,AD 400w")
    );
  }

  #[test]
  fn channel_messages_are_tasks_and_file_readers_finish() {
    let api = LightJs::load().unwrap();
    let host = page_host(1, "<body></body>");
    let page = JsContext::new(api, host, Role::Renderer(1)).unwrap();
    let script = "globalThis.seen = []; const { port1, port2 } = new MessageChannel(); \
            port1.onmessage = () => seen.push('message'); port2.postMessage(0); \
            Promise.resolve().then(() => seen.push('microtask')); \
            const reader = new FileReader(); reader.onload = () => seen.push(reader.result); \
            reader.readAsDataURL(new Blob(['hi'], { type: 'text/plain' })); ''";
    page.eval(script, "test").unwrap();
    assert_eq!(page.eval("seen.join()", "test").unwrap(), "microtask");
    for _ in 0..200 {
      page.tick().unwrap();
      if page.eval("String(seen.length)", "test").unwrap() == "3" {
        break;
      }
      std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(
      page.eval("seen.join()", "test").unwrap(),
      "microtask,message,data:text/plain;base64,aGk="
    );
  }

  #[test]
  fn contexts_isolate_privileges_and_share_dom_only() {
    let api = LightJs::load().unwrap();
    assert!(
      crate::node::ffi::State::default()
        .call(
          &api,
          std::ptr::null_mut(),
          Role::Renderer(1),
          &serde_json::json!({"op":"info"}),
          &[]
        )
        .is_err()
    );
    let host = page_host(1, "<body><p id='value'>before</p></body>");
    let main = JsContext::new(api.clone(), host.clone(), Role::Main).unwrap();
    let preload = JsContext::new(api.clone(), host.clone(), Role::Preload(1)).unwrap();
    let page = JsContext::new(api, host.clone(), Role::Renderer(1)).unwrap();
    assert_eq!(main.eval("typeof process.cwd", "test").unwrap(), "function");
    assert_eq!(
      preload.eval("process.versions.omapp", "test").unwrap(),
      crate::VERSION
    );
    assert_eq!(
            page.eval(
                "typeof process + ':' + typeof __omapp + ':' + typeof __omappNative + ':' + typeof __omappFFINative + ':' + typeof __omappFFI",
                "test"
            )
            .unwrap(),
            "undefined:undefined:undefined:undefined:undefined"
        );
    page
      .eval(
        "document.querySelector('#value').textContent = 'after'",
        "test",
      )
      .unwrap();
    assert!(host.borrow().store.borrow().pages[&1].dirty);
    assert_eq!(
      page
        .eval("document.querySelector('#value').textContent", "test")
        .unwrap(),
      "after"
    );
    assert!(
      host
        .borrow_mut()
        .call(
          Role::Renderer(1),
          "fs.read",
          serde_json::json!(["Cargo.toml", "utf8"])
        )
        .is_err()
    );
    assert!(
      host
        .borrow_mut()
        .call(Role::Preload(1), "window", serde_json::json!([]))
        .is_err()
    );
  }
  #[test]
  fn pages_cannot_turn_strings_into_code() {
    let host = page_host(1, "<body></body>");
    host
      .borrow_mut()
      .update_app(|app| app.features = crate::bundle::Features::NONE);
    let page = JsContext::new(LightJs::load().unwrap(), host, Role::Renderer(1)).unwrap();
    for code in [
      "eval('1')",
      "globalThis['ev'+'al']('1')",
      "new Function('return 1')",
      "Function('return 1')",
      "(()=>{}).constructor('return 1')",
      "Object.getPrototypeOf(async function(){}).constructor('')",
      "Object.getPrototypeOf(function*(){}).constructor('')",
      "Object.getPrototypeOf(async function*(){}).constructor('')",
      "Reflect.construct(Function, ['return 1'])",
      "__omappCompile('1')",
      "this.__omappCompile('1')",
    ] {
      assert!(page.eval(code, "test").is_err(), "{code}");
    }
    assert_eq!(
            page.eval("(function(){}) instanceof Function && Function.prototype.constructor === Function && typeof Function", "test").unwrap(),
            "function"
        );
    page.eval("globalThis.imported='pending';import('data:text/javascript,globalThis.imported=1').then(()=>imported='ran',()=>imported='blocked');typeof ShadowRealm", "test").map(|kind| assert_eq!(kind, "undefined")).unwrap();
    page.tick().unwrap();
    assert_ne!(page.eval("imported", "test").unwrap(), "ran");
    assert_eq!(
      page
        .eval_scoped(
          "globalThis.later=this.__omappCompile;this.__omappCompile('20+22','page')",
          "page"
        )
        .unwrap(),
      "42"
    );
    assert!(page.eval("later('1','page')", "test").is_err());
    assert_eq!(page.eval_page("later('1','page')", "page").unwrap(), "1");
  }

  #[test]
  fn vm_contexts_need_js_execute() {
    let host = page_host(1, "<body></body>");
    host
      .borrow_mut()
      .update_app(|app| app.features = crate::bundle::Features::NONE);
    let main = JsContext::new(LightJs::load().unwrap(), host, Role::Main).unwrap();
    assert_eq!(
      main
        .eval("let code; try { __omapp.vm.createContext({}); } catch (error) { code = error.code; } [code, typeof ShadowRealm].join()", "test")
        .unwrap(),
      "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM,undefined"
    );
  }

  #[test]
  fn runaway_page_scripts_stop_but_main_keeps_running() {
    let api = LightJs::load().unwrap();
    let host = page_host(900, "<body></body>");
    let link = crate::host::link::Link::new();
    host.borrow_mut().link = Some(link.clone());
    let main = JsContext::new(api.clone(), host.clone(), Role::Main).unwrap();
    let page = JsContext::new(api.clone(), host, Role::Renderer(900)).unwrap();
    link.stop_page(900);
    assert!(page.eval("while(true){}", "test").is_err());
    // Another page of the engine goes on, like the opener of a popup that closed.
    let host = page_host(902, "<body></body>");
    host.borrow_mut().link = Some(link.clone());
    let opener = JsContext::new(api.clone(), host, Role::Renderer(902)).unwrap();
    let busy = "for (const end = Date.now() + 350; Date.now() < end;); 1";
    assert_eq!(opener.eval(busy, "test").unwrap(), "1");
    assert_eq!(main.eval(busy, "test").unwrap(), "1");
    link.page_stopped(900);
    // Each app has its own stop list, so tests that quit their apps stop no other page.
    crate::host::link::Link::new().stop_pages();
    assert!(!link.stopping(900));
    assert_eq!(page.eval("1+1", "test").unwrap(), "2");
    let started = std::time::Instant::now();
    assert_eq!(
      main
        .eval(
          "let n=0;const end=performance.now()+500;while(performance.now()<end)n++;n>0",
          "test"
        )
        .unwrap(),
      "true"
    );
    assert!(started.elapsed() >= std::time::Duration::from_millis(500));
  }

  // The default features have all on, so each context must take the features of the app before it runs code.
  #[test]
  fn a_context_and_its_workers_take_the_features_of_the_app() {
    let api = LightJs::load().unwrap();
    let host = page_host(902, "<body></body>");
    host.borrow_mut().app = Rc::new(crate::bundle::AppInfo {
      features: crate::bundle::Features::NONE,
      ..Default::default()
    });
    let page = JsContext::new(api.clone(), host, Role::Renderer(902)).unwrap();
    let binding = binding(page.engine.ptr()).unwrap();
    let mut start = serde_json::json!(["data:text/javascript,1", false, false, false, null]);
    let error = binding
      .web
      .borrow_mut()
      .call("worker.start", &mut start)
      .unwrap_err();
    assert!(error.to_string().contains("jsExecute"), "{error}");
    assert!(page.eval("new Function('return 1')()", "test").is_err());
  }

  #[test]
  fn a_runaway_preload_script_stops_at_the_page_limit() {
    let api = LightJs::load().unwrap();
    let host = page_host(901, "<body></body>");
    let preload = JsContext::new(api.clone(), host, Role::Preload(901)).unwrap();
    api.set_page_limit(0.2);
    api.limit_pages(std::ptr::null_mut(), None);
    // No time check: the limit counts CPU time, so the wall time grows with the load of the machine.
    assert!(preload.eval("while(true){}", "test").is_err());
    assert_eq!(preload.eval("1+1", "test").unwrap(), "2");
  }

  #[test]
  fn timers_and_node_path() {
    let engine = JsContext::new(
      LightJs::load().unwrap(),
      Rc::new(RefCell::new(Host::default())),
      Role::Main,
    )
    .unwrap();
    assert_eq!(
      engine
        .eval("__omapp.path.posix.normalize('/a//b/../c/')", "test")
        .unwrap(),
      "/a/c/"
    );
    assert_eq!(
      engine
        .eval("__omapp.path.posix.relative('/a/b', '/a/c')", "test")
        .unwrap(),
      "../c"
    );
    assert_eq!(
      engine
        .eval("__omapp.path.win32.join('C:\\\\a','b','..','c')", "test")
        .unwrap(),
      "C:\\a\\c"
    );
    engine
      .eval("globalThis.fired=0;setTimeout(()=>fired++,0)", "test")
      .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(2));
    // After a collection the engine asks for no wake of its own.
    engine.collect_garbage();
    assert_eq!(engine.tick().unwrap(), -1);
    assert_eq!(engine.eval("fired", "test").unwrap(), "1");
    engine
      .eval("Date.now=()=>0;setTimeout(()=>fired++,5.5)", "test")
      .unwrap();
    let delay = engine.tick().unwrap();
    assert!((1..=6).contains(&delay), "{delay}");
    std::thread::sleep(std::time::Duration::from_millis(delay as u64));
    assert_eq!(engine.eval("__omappDelay()", "test").unwrap(), "0");
    assert_eq!(engine.tick().unwrap(), -1);
    assert_eq!(engine.eval("fired", "test").unwrap(), "2");
    assert_eq!(
      engine
        .eval("try{queueMicrotask(1)}catch(e){e.constructor.name}", "test")
        .unwrap(),
      "TypeError"
    );
    engine
      .eval("queueMicrotask(()=>{throw new Error('boom')})", "test")
      .unwrap();
    engine.tick().unwrap();
    engine
            .eval("process.on('uncaughtException',e=>globalThis.caught=e.message);queueMicrotask(()=>{throw new Error('again')})", "test")
            .unwrap();
    engine.tick().unwrap();
    assert_eq!(engine.eval("caught", "test").unwrap(), "again");
  }

  #[test]
  fn page_timers_clamp_deep_nesting() {
    let host = page_host(1, "<body></body>");
    let page = JsContext::new(LightJs::load().unwrap(), host, Role::Renderer(1)).unwrap();
    page.eval(
            "globalThis.runs=0;const loop=()=>{runs++;setTimeout(loop,0)};setTimeout(loop,0);queueMicrotask(()=>{throw new Error('reported')})",
            "test",
        )
        .unwrap();
    for _ in 0..5 {
      assert_eq!(page.tick().unwrap(), 0);
    }
    let started = std::time::Instant::now();
    let delay = page.tick().unwrap();
    assert!(
      delay >= 3 || started.elapsed() >= std::time::Duration::from_millis(3),
      "{delay}"
    );
    assert_eq!(page.eval("runs", "test").unwrap(), "6");
  }

  // Tests that make development pages hold this, because `bundle::DEV` is one flag for the process.
  static DEV: std::sync::Mutex<()> = std::sync::Mutex::new(());

  #[test]
  fn dev_swaps_of_link_sheets_reach_every_link_of_the_url() {
    let _dev = DEV
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
    crate::bundle::DEV.store(true, std::sync::atomic::Ordering::Relaxed);
    let host = Rc::new(RefCell::new(Host::default()));
    host.borrow_mut().app = Rc::new(crate::bundle::AppInfo {
      scripts: std::sync::Arc::new(std::collections::HashMap::from([(
        "sheet-themes/dark.css".into(),
        bytes::Bytes::from_static(b".x { width: 10px }"),
      )])),
      ..Default::default()
    });
    let mut page = crate::render::Page {
      doc: crate::bundle::page(
        "<html><head><link id=theme rel=stylesheet href=themes/light.css omapp-sheet='.x { width: 20px }'></head><body><div id=a class=x></div></body></html>",
      ),
      ..Default::default()
    };
    page.state.base = Some(url::Url::parse("app:///index.html").unwrap());
    host.borrow().store.borrow_mut().pages.insert(1, page);
    let page = JsContext::new(LightJs::load().unwrap(), host, Role::Renderer(1)).unwrap();
    crate::bundle::DEV.store(false, std::sync::atomic::Ordering::Relaxed);
    page
      .call("__omappSetLocation", &["\"app:///index.html\""])
      .unwrap();
    page.call("__omappImages", &[]).unwrap();
    let width = "getComputedStyle(document.getElementById('a')).width";
    page
      .eval("const link = document.createElement('link'); link.rel = 'stylesheet'; link.href = '/themes/dark.css'; document.head.append(link); ''", "test")
      .unwrap();
    assert_eq!(page.eval(width, "test").unwrap(), "10px");
    // A change of a file that a script names reaches the links that show it.
    page
      .call(
        "__omappSheets",
        &[r#"[["sheet-themes/dark.css", ".x { width: 30px }"]]"#],
      )
      .unwrap();
    assert_eq!(page.eval(width, "test").unwrap(), "30px");
    // A change of an HTML link sheet reaches a script link that is set to its URL later.
    let theme = page
      .eval("String(document.getElementById('theme')._id)", "test")
      .unwrap();
    page
      .call(
        "__omappSheets",
        &[&format!(r#"[[{theme}, ".x {{ width: 40px }}"]]"#)],
      )
      .unwrap();
    page
      .eval("link.href = 'themes/light.css'; ''", "test")
      .unwrap();
    assert_eq!(page.eval(width, "test").unwrap(), "40px");
    page
      .eval("link.href = '/themes/dark.css'; ''", "test")
      .unwrap();
    assert_eq!(page.eval(width, "test").unwrap(), "30px");
    // URLs of the app scheme without a path load no sheet.
    for href in ["app:", "app:?a", "app://host"] {
      page
        .eval(&format!("link.href = '{href}'; ''"), "test")
        .unwrap();
      assert_eq!(page.eval(width, "test").unwrap(), "40px", "{href}");
    }
  }

  #[test]
  fn page_code_cannot_fake_native_input() {
    let _dev = DEV
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
    // Development pages of `omapp dev` get more hooks, but no more globals.
    for dev in [false, true] {
      crate::bundle::DEV.store(dev, std::sync::atomic::Ordering::Relaxed);
      let api = LightJs::load().unwrap();
      let page = JsContext::new(api, page_host(1, "<body></body>"), Role::Renderer(1)).unwrap();
      crate::bundle::DEV.store(false, std::sync::atomic::Ordering::Relaxed);
      assert_eq!(page.call("__omappSheets", &["[]"]).is_ok(), dev);
      page.call("__omappLoaded", &[]).unwrap();
      let fake = "globalThis.seen = Object.getOwnPropertyNames(globalThis).filter(name => name.startsWith('__omapp')); document.addEventListener('paste', event => seen.push('paste')); document.addEventListener('DOMContentLoaded', () => seen.push('loaded')); for (const fake of [() => __omappClipboard('paste', 'x'), () => __omappLoaded(), () => __omappDispatch('keydown', [], { key: 'a' })]) try { fake(); } catch {} globalThis.__omappDispatch = () => seen.push('replaced'); for (const name of ['__omappGPUPoll', '__omappStart', '__omappNext']) Object.defineProperty(Object.prototype, name, { configurable: true, get() { if (this !== globalThis) seen.push(name + ' getter'); } }); const probe = name => function probe() { if (probe.caller) seen.push(name + ' caller'); }; requestAnimationFrame(probe('frame')); setTimeout(probe('timer'), 0); document.body.addEventListener('click', probe('listener'));";
      page.eval_page(fake, "page").unwrap();
      page
        .call("__omappDispatch", &["\"window:focus\"", "[]"])
        .unwrap();
      let ids = page
        .eval(
          "JSON.stringify([document.body._id, document.documentElement._id, document._id])",
          "test",
        )
        .unwrap();
      page.call("__omappDispatch", &["\"click\"", &ids]).unwrap();
      page.call("__omappAnimationFrame", &[]).unwrap();
      page.tick().unwrap();
      page.eval_scoped(NEXT, "page").unwrap();
      assert_eq!(page.eval("seen.join()", "test").unwrap(), "");
    }
  }

  #[test]
  fn timer_callbacks_get_the_window_in_pages_and_the_timeout_in_main() {
    let api = LightJs::load().unwrap();
    let page = JsContext::new(
      api.clone(),
      page_host(1, "<body></body>"),
      Role::Renderer(1),
    )
    .unwrap();
    let main = JsContext::new(api, Rc::default(), Role::Main).unwrap();
    for engine in [&page, &main] {
      engine
        .eval_page("setTimeout(function () { globalThis.seen = this === globalThis ? 'window' : this?.constructor?.name; }, 0)", "test")
        .unwrap();
      for _ in 0..20 {
        let delay = engine.tick().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(delay.clamp(0, 5) as u64));
      }
    }
    assert_eq!(page.eval("seen", "test").unwrap(), "window");
    // The variables of a strict script are global, also if it uses `this`.
    page
      .eval_page(
        "'use strict'; var one = this === globalThis; let two = 2; function three() {}",
        "test",
      )
      .unwrap();
    assert_eq!(
      page
        .eval_page(
          "[one, two, typeof three, 'one' in globalThis].join()",
          "test"
        )
        .unwrap(),
      "true,2,function,true"
    );
    assert_eq!(
      main.eval("String(globalThis.seen)", "test").unwrap(),
      "Timeout"
    );
  }

  #[test]
  fn a_closed_preload_tells_its_page_its_name() {
    let api = LightJs::load().unwrap();
    let host = page_host(1, "<body></body>");
    let preload = JsContext::new(api.clone(), host.clone(), Role::Preload(1)).unwrap();
    let page = JsContext::new(api, host, Role::Renderer(1)).unwrap();
    page
      .eval_scoped(
        "const hooks = this.__omappInternal, real = hooks.__omappBridgeClosed; hooks.__omappBridgeClosed = source => { globalThis.gone = typeof source + ' ' + source; return real(source); }",
        "test",
      )
      .unwrap();
    drop(preload);
    assert_eq!(page.eval("gone", "test").unwrap(), "string preload:1");
  }

  #[test]
  fn lone_surrogates_cross_the_bridge() {
    let api = LightJs::load().unwrap();
    let host = page_host(1, "<body></body>");
    let preload = JsContext::new(api.clone(), host.clone(), Role::Preload(1)).unwrap();
    let page = JsContext::new(api.clone(), host, Role::Renderer(1)).unwrap();
    preload
            .eval(
                "__omapp.contextBridge.exposeInMainWorld('api',{text:'a\\ud83d',echo:value=>value+'\\udc00',nested:{list:[1]},bytes:new Uint8Array(1)})",
                "test",
            )
            .unwrap();
    page.call("__omappSyncBridge", &[]).unwrap();
    assert_eq!(
      page
        .eval("JSON.stringify([api.text, api.echo('b')])", "test")
        .unwrap(),
      r#"["a\ud83d","b\udc00"]"#,
      "Lone surrogates cross the bridge"
    );
    assert_eq!(
      page
        .eval("[Object.isFrozen(api), Object.isFrozen(api.echo), Object.isFrozen(api.nested.list), Object.isFrozen(api.bytes), (api.extra = 1, api.extra)].join()", "test")
        .unwrap(),
      "true,true,true,false,",
      "Exposed values are frozen as in Electron"
    );
  }

  #[test]
  fn long_strings_cross_the_bridge() {
    let api = LightJs::load().unwrap();
    let host = page_host(1, "<body></body>");
    let preload = JsContext::new(api.clone(), host.clone(), Role::Preload(1)).unwrap();
    let page = JsContext::new(api.clone(), host, Role::Renderer(1)).unwrap();
    preload
      .eval("__omapp.contextBridge.exposeInMainWorld('api',{text:'\\ufeff\\u00e9\"'.repeat(3000),echo:(...values)=>values.concat({values})})", "test")
      .unwrap();
    page.call("__omappSyncBridge", &[]).unwrap();
    let script = "const long='\\ufeff\\u00e9\"\\0\\u{1f600}'.repeat(3000),lone='\\ud83d'.repeat(5000),bytes=new Uint8Array([1,2]),out=api.echo(long,lone,bytes,long,'short'); \
      [api.text==='\\ufeff\\u00e9\"'.repeat(3000),out[0]===long,out[1]===lone,out[2][1]===2,out[3]===long,out[4],out[5].values[0]===long].join()";
    assert_eq!(
      page.eval(script, "test").unwrap(),
      "true,true,true,true,true,short,true"
    );
  }

  #[test]
  fn preload_scripts_share_window_events_and_dom_interfaces() {
    let api = LightJs::load().unwrap();
    let host = page_host(1, "<div id=box style='overflow-x: scroll'><input></div>");
    let preload = JsContext::new(api.clone(), host.clone(), Role::Preload(1)).unwrap();
    let page = JsContext::new(api, host, Role::Renderer(1)).unwrap();
    let preload_script = "const seen = [], box = document.querySelector('#box'); \
      addEventListener('ping', function(event) { seen.push([this === window, event.target === window, event.detail.n, event instanceof CustomEvent].join()); event.preventDefault(); }); \
      const off = () => seen.push('off'); window.addEventListener('ping', off); window.removeEventListener('ping', off); \
      window.addEventListener('click', event => { const path = event.composedPath(); seen.push([path[0] === box, path.at(-1) === window, path[0] instanceof HTMLElement, path[0] instanceof HTMLInputElement, event instanceof MouseEvent].join()); }, true); \
      let failed = 0; addEventListener('error', () => failed++); dispatchEvent(new Event('error'));";
    preload.eval(preload_script, "test").unwrap();
    page.eval("globalThis.heard = []; addEventListener('error', () => heard.push('error')); addEventListener('pong', event => { heard.push([event instanceof CustomEvent, event.detail.list[1]].join()); event.preventDefault(); }); \
      heard.push(dispatchEvent(new CustomEvent('ping', { cancelable: true, detail: { n: 4 } }))); document.querySelector('#box').click()", "test").unwrap();
    assert_eq!(
      preload
        .eval("seen.push(failed); seen.join('|')", "test")
        .unwrap(),
      "true,true,4,false|true,true,true,false,true|1"
    );
    let sent = "const pong = new CustomEvent('pong', { cancelable: true, detail: { list: [1, 2] } }), pinged = window.dispatchEvent(pong); \
      box.append(document.createElement('p')); box.dispatchEvent(new MouseEvent('click', { bubbles: true })); \
      [pinged, pong.defaultPrevented, getComputedStyle(box).overflowX, box.lastChild.localName, WheelEvent.DOM_DELTA_LINE, {} instanceof Element, seen.length].join()";
    assert_eq!(
      preload.eval(sent, "test").unwrap(),
      "false,true,scroll,p,1,false,4"
    );
    assert_eq!(
      page.eval("heard.join('|')", "test").unwrap(),
      "false|true,2"
    );
  }

  #[test]
  fn downloads_write_no_file_for_a_rust_main() {
    let api = LightJs::load().unwrap();
    let host = page_host(1, "<body></body>");
    let link = crate::host::link::Link::new();
    host.borrow_mut().link = Some(link.clone());
    host.borrow_mut().update_app(|app| app.rust_main = true);
    let page = JsContext::new(api, host, Role::Renderer(1)).unwrap();
    page.eval("const a=document.createElement('a');a.href=URL.createObjectURL(new Blob(['x']));a.download='x.txt';document.body.append(a);a.click()", "test").unwrap();
    for _ in 0..5 {
      page.tick().unwrap();
    }
    let files: Vec<_> = link
      .take_main()
      .into_iter()
      .filter_map(|message| match message {
        crate::host::link::ToMain::Event(_, args, _) if args[0] == "\"download\"" => {
          let data: serde_json::Value = serde_json::from_str(&args[2]).unwrap();
          let file = data["file"].as_str().unwrap().to_owned();
          std::fs::remove_file(&file).unwrap();
          Some(file)
        }
        _ => None,
      })
      .collect();
    assert!(files.is_empty(), "{files:?}");
  }

  #[test]
  fn preload_document_handles_are_released() {
    let api = LightJs::load().unwrap();
    let host = page_host(1, "<body></body>");
    let preload = JsContext::new(api.clone(), host.clone(), Role::Preload(1)).unwrap();
    let page = JsContext::new(api, host, Role::Renderer(1)).unwrap();
    page.eval("globalThis.made=[];const create=document.createElement.bind(document);document.createElement=name=>{const node=create(name);made.push(new WeakRef(node));return node}", "test").unwrap();
    preload
            .eval("(()=>{for(let i=0;i<1000;i++)document.createElement('div').id='x'+i})();document.body===document.body", "test")
            .map(|same| assert_eq!(same, "true"))
            .unwrap();
    let live = || {
      page
        .eval("made.filter(made=>made.deref()).length", "test")
        .unwrap()
        .parse::<usize>()
        .unwrap()
    };
    assert_eq!(live(), 1000);
    for _ in 0..20 {
      preload.collect_garbage();
      preload.tick().unwrap();
      page.collect_garbage();
      page.call("__omappDomSweep", &["true"]).unwrap();
      if live() < 500 {
        break;
      }
    }
    assert!(live() < 500, "{}", live());
    assert_eq!(
      preload.eval("document.body.tagName", "test").unwrap(),
      "BODY"
    );
  }

  #[test]
  fn wheel_listeners_of_dropped_elements_stop_wheel_events() {
    let api = LightJs::load().unwrap();
    let host = page_host(1, "<body></body>");
    let page = JsContext::new(api, host.clone(), Role::Renderer(1)).unwrap();
    let store = host.borrow().store.clone();
    let wheel = || store.borrow().pages[&1].state.wheel;
    page.eval("globalThis.made=[];globalThis.on=()=>{};globalThis.kept=document.createElement('p');kept.addEventListener('wheel',on);(()=>{for(let i=0;i<500;i++){const item=document.createElement('div'),off=()=>{};item.addEventListener('wheel',()=>item.id);item.addEventListener('wheel',off);item.removeEventListener('wheel',off);made.push(new WeakRef(item))}})()", "test").unwrap();
    assert!(wheel());
    let collect = || {
      page.tick().unwrap();
      page.collect_garbage();
      page.call("__omappDomSweep", &["true"]).unwrap();
      page.tick().unwrap();
    };
    for _ in 0..20 {
      collect();
    }
    let live = page
      .eval("made.filter(made=>made.deref()).length", "test")
      .unwrap();
    assert!(live.parse::<usize>().unwrap() < 50, "{live}");
    assert!(wheel(), "One listener is left");
    page
      .eval("made=null;kept.removeEventListener('wheel',on)", "test")
      .unwrap();
    for _ in 0..20 {
      if !wheel() {
        break;
      }
      page
        .eval("Array.from({length:1000},()=>({})).length", "test")
        .unwrap();
      collect();
    }
    assert!(!wheel(), "The page still asks for wheel events");
  }

  #[test]
  fn replaced_text_frees_without_gc() {
    let api = LightJs::load().unwrap();
    let host = page_host(1, "<body><p id=label>a</p></body>");
    let page = JsContext::new(api, host.clone(), Role::Renderer(1)).unwrap();
    assert_eq!(
      page.eval_scoped("const label = document.getElementById('label');for (let i = 0; i < 5000; i++) { label.textContent = 'v' + i; if (i % 100 === 0) this.__omappInternal.__omappDomSweep(); }this.__omappInternal.__omappDomSweep();label.textContent", "test").unwrap(),
      "v4999"
    );
    let host = host.borrow().store.clone();
    let host = host.borrow();
    let used = host.pages[&1].doc.nodes.len() - host.pages[&1].state.tree.free_count();
    assert!(used < 2500, "{used}");
  }

  #[test]
  fn replaced_rows_free_without_gc() {
    let api = LightJs::load().unwrap();
    let host = page_host(1, "<body><div id=list></div></body>");
    let page = JsContext::new(api, host.clone(), Role::Renderer(1)).unwrap();
    assert_eq!(
            page.eval_scoped("customElements.define('x-row', class extends HTMLElement {});const list = document.getElementById('list');for (let i = 0; i < 50; i++) { list.innerHTML = '<div><span>a</span><span>b</span></div>'.repeat(20); list.insertAdjacentHTML('beforeend', '<p><b>c</b></p>'.repeat(20)); this.__omappInternal.__omappDomSweep(); }const kept = list.firstChild, observer = new MutationObserver(() => {});observer.observe(list, { childList: true });list.innerHTML = '<i>x</i>';const records = observer.takeRecords();this.__omappInternal.__omappDomSweep();[kept.textContent, kept.isConnected, records.length, records[0].removedNodes.length, records[0].removedNodes[0] === kept, list.textContent].join()", "test").unwrap(),
            "ab,false,1,40,true,x"
        );
    let host = host.borrow().store.clone();
    let host = host.borrow();
    let used = host.pages[&1].doc.nodes.len() - host.pages[&1].state.tree.free_count();
    assert!(used < 400, "{used}");
  }

  #[test]
  fn replaced_rows_with_wrappers_free_while_the_page_runs() {
    let api = LightJs::load().unwrap();
    let host = page_host(1, "<body><div id=list></div></body>");
    let page = JsContext::new(api, host.clone(), Role::Renderer(1)).unwrap();
    for _ in 0..100 {
      page.eval("document.getElementById('list').innerHTML = '<p><b>a</b></p>'.repeat(200); document.querySelectorAll('p, b').forEach(node => node.firstChild); 1", "test").unwrap();
      page.call("__omappDomSweep", &[]).unwrap();
    }
    let host = host.borrow().store.clone();
    let host = host.borrow();
    let used = host.pages[&1].doc.nodes.len() - host.pages[&1].state.tree.free_count();
    assert!(used < 30_000, "{used}");
  }

  // No sweep is forced, so the nodes go only because the engine reports their dead wrappers.
  #[test]
  fn a_collection_releases_the_nodes_of_dead_wrappers_only() {
    let api = LightJs::load().unwrap();
    let host = page_host(1, "<body><div id=live></div><div id=list></div></body>");
    let page = JsContext::new(api, host.clone(), Role::Renderer(1)).unwrap();
    let used = || {
      let store = host.borrow().store.clone();
      let store = store.borrow();
      store.pages[&1].doc.nodes.len() - store.pages[&1].state.tree.free_count()
    };
    let collect = || {
      for _ in 0..3 {
        page.collect_garbage();
        page.tick().unwrap();
      }
    };
    collect();
    let before = used();
    // Wrap 1000 live nodes and 2000 nodes of a list, then keep one node inside a removed row.
    page.eval("document.getElementById('live').innerHTML = '<p><b>a</b></p>'.repeat(250); document.getElementById('list').innerHTML = '<p><i>b</i></p>'.repeat(1000); globalThis.live = document.querySelectorAll('#live *').length + document.querySelectorAll('#list *').length", "test").unwrap();
    page.eval("(() => { const list = document.getElementById('list'), mark = document.querySelectorAll('#live b')[7]; mark.tag = 'mark'; globalThis.kept = list.childNodes[5].firstChild; for (const row of [...list.childNodes]) row.remove() })()", "test").unwrap();
    collect();
    let held = used();
    assert!(
      (before + 753..before + 753 + 100).contains(&held),
      "{before} {held}"
    );
    assert_eq!(
      page.eval("[live, kept.textContent, kept.parentNode.localName, kept.parentNode.parentNode, document.querySelectorAll('#live b')[7].tag, document.getElementById('live').textContent.length].join()", "test").unwrap(),
      "2500,b,p,,mark,250"
    );
    page.eval("kept = null", "test").unwrap();
    collect();
    assert!(
      (before + 750..before + 750 + 100).contains(&used()),
      "{before} {}",
      used()
    );
    // The IDs come back for new nodes, which stay while their wrappers live.
    page.eval("globalThis.again = Array.from({ length: 3000 }, (_, i) => { const node = document.createElement('u'); node.title = i; return node })", "test").unwrap();
    collect();
    assert_eq!(
      page
        .eval(
          "again.every((node, i) => node.title === '' + i && node.isConnected === false)",
          "test"
        )
        .unwrap(),
      "true"
    );
    assert!(used() >= before + 3750);
  }

  #[test]
  fn resize_observers_see_style_changes_after_the_next_layout() {
    let api = LightJs::load().unwrap();
    let host = page_host(
      1,
      "<body><div id=box style='width:100px;padding:5px'></div></body>",
    );
    let page = JsContext::new(api, host.clone(), Role::Renderer(1)).unwrap();
    let id: usize = page
            .eval("const box = document.getElementById('box');globalThis.seen = [];new ResizeObserver(entries => seen.push(entries[0].contentRect.width)).observe(box);box._id", "test")
            .unwrap()
            .parse()
            .unwrap();
    let layout = || {
      let host = host.borrow().store.clone();
      let mut host = host.borrow_mut();
      let bounds = &mut host.state(1).geometry.mirror;
      bounds.insert(id, [0., 0., 110., 10.]);
      bounds.touch();
    };
    layout();
    page.call("__omappObserve", &["true"]).unwrap();
    page
      .eval(
        "box.style.padding = '10px'; box.style.width = '90px'",
        "test",
      )
      .unwrap();
    page.call("__omappObserve", &["true"]).unwrap();
    page
      .eval("getComputedStyle(box).paddingLeft", "test")
      .unwrap();
    layout();
    assert_eq!(
      page
        .eval_scoped(
          "this.__omappInternal.__omappObserve(true); seen.join()",
          "test"
        )
        .unwrap(),
      "100,90"
    );
  }

  #[test]
  fn contexts_reach_only_their_host_operations() {
    for (role, op, allowed) in [
      (Role::Preload(1), "native.shell.openExternal", true),
      (Role::Preload(1), "browser.create", false),
      (Role::Preload(1), "info", true),
      (Role::Renderer(1), "child.spawn", false),
      (Role::Renderer(1), "pty.spawn", false),
    ] {
      assert_eq!(access(role, op).is_ok(), allowed, "{role:?} {op}");
    }
    let api = LightJs::load().unwrap();
    let host = page_host(1, "<body></body>");
    let preload = JsContext::new(api.clone(), host.clone(), Role::Preload(1)).unwrap();
    assert_eq!(
            preload
                .eval(
                    "['app','BrowserWindow','webContents','session','dialog','Menu','Tray','globalShortcut','nativeTheme','screen','systemPreferences','powerMonitor','powerSaveBlocker','safeStorage','Notification'].filter(name=>__omapp[name]!==undefined).join()",
                    "test"
                )
                .unwrap(),
            ""
        );
    assert_eq!(
            preload
                .eval(
                    "['clipboard','shell','nativeImage','contextBridge','ipcRenderer','webUtils','webFrame'].filter(name=>!__omapp[name]).join()",
                    "test"
                )
                .unwrap(),
            ""
        );
    let page = JsContext::new(api, host, Role::Renderer(1)).unwrap();
    let binding = binding(page.engine.ptr()).unwrap();
    let open = |args| {
      dispatch(&binding, "dom.open", args)
        .unwrap_err()
        .to_string()
    };
    assert_eq!(
      open(serde_json::json!(["closed", "1"])),
      "Invalid window request"
    );
    assert_eq!(
      open(serde_json::json!(["closed", 1])),
      "The main process is unavailable"
    );
    let picker = |picker| dispatch(&binding, "dom.filePicker", serde_json::json!([picker])).is_ok();
    assert!(!picker(
      serde_json::json!({"id":"1);evil(","multiple":false,"directory":false,"accept":""})
    ));
    assert!(picker(
      serde_json::json!({"id":1,"multiple":false,"directory":false,"accept":""})
    ));
    let popup = |items| {
      dispatch(
        &binding,
        "dom.selectPopup",
        serde_json::json!([{"id":1,"x":0,"y":0,"width":9,"selected":-1,"items":items}]),
      )
      .is_ok()
    };
    assert!(!popup(serde_json::json!([["a", "0);evil("]])));
    assert!(popup(serde_json::json!([["a", 1], null])));
    let bubble = |bubble| {
      dispatch(
        &binding,
        "dom.validationBubble",
        serde_json::json!([bubble]),
      )
      .is_ok()
    };
    assert!(!bubble(
      serde_json::json!({"x":0,"y":0,"width":9,"height":9,"message":1,"title":""})
    ));
    assert!(bubble(
      serde_json::json!({"x":0,"y":0,"width":9,"height":9,"message":"m","title":""})
    ));
    assert!(bubble(serde_json::Value::Null));
    for op in ["node.poll", "child.spawn", "pty.spawn"] {
      let error = dispatch(&binding, op, serde_json::json!([])).unwrap_err();
      assert!(
        error.to_string().contains("unavailable in page scripts"),
        "{op}"
      );
    }
  }
}
