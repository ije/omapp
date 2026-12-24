use super::{
  Callback, JavaScriptCore, PAGE_TICK, Ptr, Source, in_place, runtime_bytecode, well_formed,
};
use anyhow::{Result, ensure};
use std::{ptr, rc::Rc};

// A JavaScript context of an engine: its global object, and an optional scope object that is `this` of the
// scripts that the app runs in it. Dropping it releases the context.
pub(crate) struct Context {
  api: Rc<JavaScriptCore>,
  ctx: Ptr,
  scope: Ptr,
  internal: Ptr,
  window_names: Ptr,
}

impl Context {
  pub(crate) fn new(api: Rc<JavaScriptCore>, name: &str, inspectable: bool) -> Result<Self> {
    let ctx = unsafe { (api.create)(api.group, ptr::null_mut()) };
    ensure!(!ctx.is_null(), "Cannot create a JavaScriptCore context");
    unsafe {
      (api.inspectable)(ctx, inspectable);
      let name = api.string(name);
      (api.set_name)(ctx, name);
      (api.string_release)(name);
    }
    Ok(Self {
      api,
      ctx,
      scope: ptr::null_mut(),
      internal: ptr::null_mut(),
      window_names: ptr::null_mut(),
    })
  }

  // Gives the global object an empty prototype, above a proxy for the named properties of the window. The internal
  // object gets the handler of the proxy as `windowNames`, and dom/window.js adds its traps.
  // WARNING: the proxy must be in the chain before the prototype is set. A proxy that a prototype gets later makes
  // JavaScriptCore "have a bad time", and all arrays of the realm become slow.
  pub(crate) fn add_window_names(&mut self) {
    let api = &self.api;
    unsafe {
      let source = api.string("(handler => [Object.create(new Proxy({}, handler)), handler])({})");
      let pair = (api.evaluate)(
        self.ctx,
        source,
        ptr::null_mut(),
        ptr::null_mut(),
        1,
        ptr::null_mut(),
      );
      (api.string_release)(source);
      self.window_names = (api.get_index)(self.ctx, pair, 1, ptr::null_mut());
      (api.global_prototype)(
        self.ctx,
        (api.get_index)(self.ctx, pair, 0, ptr::null_mut()),
      );
    }
  }

  pub(crate) fn api(&self) -> &Rc<JavaScriptCore> {
    &self.api
  }

  pub(crate) fn ptr(&self) -> Ptr {
    self.ctx
  }

  // Makes the scope object, with a `__omappDevtools` flag and the internal object.
  pub(crate) fn add_scope(&mut self, devtools: bool) {
    let api = &self.api;
    unsafe {
      self.scope = api.bare_object(self.ctx);
      (api.protect)(self.ctx, self.scope);
      for (name, value) in [
        ("__omappDevtools", (api.boolean)(self.ctx, devtools)),
        ("__omappInternal", self.internal),
      ] {
        let name = api.string(name);
        (api.set)(self.ctx, self.scope, name, value, 0, ptr::null_mut());
        (api.string_release)(name);
      }
    }
  }

  pub(crate) fn has_scope(&self) -> bool {
    !self.scope.is_null()
  }

  // Makes the object that holds the functions that Rust calls by name and the values that runtime scripts share.
  // The scripts find it as `__omappInternal` of the global object, and module code as `this.__omappInternal`. A
  // hidden object is not the global object, so page code can't see or replace these functions. Call it before
  // `add_scope`.
  pub(crate) fn add_internal(&mut self, hidden: bool) {
    let api = &self.api;
    unsafe {
      let global = (api.global)(self.ctx);
      self.internal = if hidden {
        api.bare_object(self.ctx)
      } else {
        global
      };
      (api.protect)(self.ctx, self.internal);
      let name = api.string("__omappInternal");
      (api.set)(self.ctx, global, name, self.internal, 0, ptr::null_mut());
      (api.string_release)(name);
      if !self.window_names.is_null() {
        let name = api.string("windowNames");
        (api.set)(
          self.ctx,
          self.internal,
          name,
          self.window_names,
          0,
          ptr::null_mut(),
        );
        (api.string_release)(name);
      }
    }
  }

  pub(crate) fn internal(&self) -> Ptr {
    self.internal
  }

  // Puts native functions on the scope object, or on the global object without a scope or with `global`. With
  // `internal`, also on the internal object, for runtime scripts.
  pub(crate) fn install(&self, global: bool, internal: bool, functions: &[(&str, Callback)]) {
    let api = &self.api;
    unsafe {
      let target = if global || self.scope.is_null() {
        (api.global)(self.ctx)
      } else {
        self.scope
      };
      for &(name, callback) in functions {
        let name = api.string(name);
        let function = (api.function)(self.ctx, name, callback);
        (api.set)(self.ctx, target, name, function, 0, ptr::null_mut());
        if internal && !self.internal.is_null() && self.internal != target {
          (api.set)(self.ctx, self.internal, name, function, 0, ptr::null_mut());
        }
        (api.string_release)(name);
      }
    }
  }

  // The bootstrap scripts leave `__omappRejection` and `__omappModuleLoader` on the global object for this.
  pub(crate) fn take_hooks(&self) {
    let api = &self.api;
    unsafe {
      let global = (api.global)(self.ctx);
      let name = api.string("__omappRejection");
      let callback = (api.get)(self.ctx, global, name, ptr::null_mut());
      (api.rejection_callback)(self.ctx, callback, ptr::null_mut());
      (api.string_release)(name);
      let name = api.string("__omappModuleLoader");
      (api.module_loader)(self.ctx, (api.get)(self.ctx, global, name, ptr::null_mut()));
      (api.string_release)(name);
    }
  }

  pub(crate) fn disable_eval(&self, message: &str) {
    let message = self.api.string(message);
    unsafe {
      (self.api.eval_enabled)(self.ctx, false, message);
      (self.api.string_release)(message);
    }
  }

  pub(crate) fn run(&self, script: Source, exception: &mut Ptr) -> Ptr {
    self.api.run_script(self.ctx, script, exception)
  }

  // Runs a script of the app, with the scope as `this` if `scoped`.
  pub(crate) fn evaluate(
    &self,
    source: &str,
    url: &str,
    scoped: bool,
    exception: &mut Ptr,
  ) -> Result<Ptr> {
    let api = &self.api;
    let this = if scoped { self.scope } else { ptr::null_mut() };
    let compiled = api.compiled_module(source.as_bytes())?;
    let source_url = api.string(url);
    let result = api.timed(|| match compiled {
      Some(module) => api.run_aot(self.ctx, module, this, exception),
      None if in_place(source.as_bytes()) => api.bundled_script(
        self.ctx,
        url,
        source.as_bytes(),
        (this, source_url),
        None,
        exception,
      ),
      _ => {
        let script = api.string(source);
        let result = unsafe { (api.evaluate)(self.ctx, script, this, source_url, 1, exception) };
        unsafe { (api.string_release)(script) };
        result
      }
    });
    unsafe { (api.string_release)(source_url) };
    Ok(result)
  }

  pub(crate) fn heap(&self) -> Result<serde_json::Value> {
    let api = &self.api;
    unsafe {
      let json = (api.json_string)(self.ctx, (api.memory)(self.ctx), 0, ptr::null_mut());
      ensure!(!json.is_null(), "Cannot read heap statistics");
      let text = api.text(self.ctx, (api.make_string)(self.ctx, json));
      (api.string_release)(json);
      Ok(serde_json::from_str(&text)?)
    }
  }

  pub(crate) fn collect_garbage(&self) {
    unsafe { (self.api.garbage_collect)(self.ctx) };
  }
}

impl Drop for Context {
  fn drop(&mut self) {
    unsafe {
      for value in [self.scope, self.internal] {
        if !value.is_null() {
          (self.api.unprotect)(self.ctx, value);
        }
      }
      (self.api.release)(self.ctx);
    }
  }
}

// The engine operations for callbacks and contexts that are known only by their pointer.
impl JavaScriptCore {
  // An object without a prototype, so a getter that page code puts on `Object.prototype` never sees it.
  pub(crate) fn bare_object(&self, ctx: Ptr) -> Ptr {
    unsafe {
      let object = (self.object_make)(ctx, ptr::null_mut(), ptr::null_mut());
      (self.set_prototype)(ctx, object, (self.null)(ctx));
      object
    }
  }

  // Stops the scripts of all contexts of the group when `callback` returns true, or after `seconds` asks it
  // again.
  pub(crate) fn limit(
    &self,
    seconds: f64,
    callback: unsafe extern "C" fn(Ptr, Ptr) -> bool,
    data: Ptr,
  ) {
    unsafe { (self.execution_limit)(self.group, seconds, Some(callback), data) };
  }

  // The limit of page scripts, checked each watchdog tick.
  pub(crate) fn limit_pages(&self, callback: unsafe extern "C" fn(Ptr, Ptr) -> bool) {
    self.limit(PAGE_TICK, callback, ptr::null_mut());
  }

  // Runs a runtime script, compiled ahead of time or from cached bytecode.
  pub(crate) fn run_script(&self, ctx: Ptr, (url, source): Source, exception: &mut Ptr) -> Ptr {
    if let Some(module) = self.runtime_module(url) {
      return self.timed(|| self.run_aot(ctx, module, ptr::null_mut(), exception));
    }
    let source_text = source();
    let source_url = self.string(url);
    let result = self.timed(|| {
      if let Some(cache) = self.bundle_cache() {
        cache.evaluate(
          self,
          ctx,
          url,
          source_text.as_bytes(),
          (ptr::null_mut(), source_url),
          exception,
        )
      } else {
        let bytecode = runtime_bytecode((url, source));
        unsafe {
          self.evaluate_latin1(
            ctx,
            source_text.as_bytes(),
            ptr::null_mut(),
            source_url,
            bytecode,
            exception,
          )
        }
      }
    });
    unsafe { (self.string_release)(source_url) };
    result
  }

  // Compiles and runs the source and URL in `args`, like `eval` of the context.
  pub(crate) fn compile(&self, ctx: Ptr, args: &[Ptr], exception: *mut Ptr) -> Ptr {
    let [source, url] = args else {
      return unsafe { (self.undefined)(ctx) };
    };
    unsafe {
      let source = (self.to_string)(ctx, *source, exception);
      if source.is_null() {
        return ptr::null_mut();
      }
      let url = (self.to_string)(ctx, *url, exception);
      if url.is_null() {
        (self.string_release)(source);
        return ptr::null_mut();
      }
      let result = (self.evaluate)(ctx, source, ptr::null_mut(), url, 1, exception);
      (self.string_release)(source);
      (self.string_release)(url);
      result
    }
  }

  fn bundled_script(
    &self,
    ctx: Ptr,
    origin: &str,
    source: &[u8],
    (this, url): (Ptr, Ptr),
    cache: Option<&super::cache::CompileCache>,
    exception: *mut Ptr,
  ) -> Ptr {
    match cache.or_else(|| self.bundle_cache()) {
      Some(cache) => cache.evaluate(self, ctx, origin, source, (this, url), exception),
      None => unsafe { self.evaluate_latin1(ctx, source, this, url, &[], exception) },
    }
  }

  // Runs a script chunk of the bundle. The VM keeps the bytes of an ASCII chunk, because JSC reads them in place.
  pub(crate) fn run_chunk(
    &self,
    ctx: Ptr,
    name: &str,
    source: bytes::Bytes,
    cache: Option<&super::cache::CompileCache>,
    exception: *mut Ptr,
  ) -> Ptr {
    match self.compiled_module(&source) {
      Ok(Some(module)) => return self.run_aot(ctx, module, ptr::null_mut(), exception),
      Ok(None) => {}
      Err(error) => {
        self.throw(ctx, exception, &format!("Error: {error:#}"));
        return ptr::null_mut();
      }
    }
    let origin = format!("app:///{name}");
    let url = self.string(&origin);
    // JSEvaluateScript copies source and uses UTF-16 for NUL or non-ASCII input.
    let result = if source.is_ascii() {
      let result = self.bundled_script(
        ctx,
        &origin,
        &source,
        (ptr::null_mut(), url),
        cache,
        exception,
      );
      let mut chunks = self.chunks.borrow_mut();
      if !chunks
        .iter()
        .any(|chunk| chunk.as_ptr() == source.as_ptr() && chunk.len() == source.len())
      {
        chunks.push(source);
      }
      result
    } else {
      let script = self.string(&String::from_utf8_lossy(&source));
      let result = unsafe { (self.evaluate)(ctx, script, ptr::null_mut(), url, 1, exception) };
      unsafe { (self.string_release)(script) };
      result
    };
    unsafe { (self.string_release)(url) };
    result
  }

  // A `ShadowRealm`: a new global of this VM, with the module loader of its creator. Returns its `eval`, which
  // keeps it alive.
  pub(crate) fn realm(&self, loader: Ptr) -> Ptr {
    let name = self.string("eval");
    unsafe {
      let realm = (self.create)(self.group, ptr::null_mut());
      (self.module_loader)(realm, loader);
      let eval = (self.get)(realm, (self.global)(realm), name, ptr::null_mut());
      (self.string_release)(name);
      (self.release)(realm);
      eval
    }
  }

  // Sets an `Error` with `message`, and `code` if there is one, as the exception of a call.
  pub(crate) fn throw_error(
    &self,
    ctx: Ptr,
    exception: *mut Ptr,
    message: &str,
    code: Option<&str>,
  ) {
    unsafe {
      let message = self
        .utf8(ctx, message.as_bytes())
        .unwrap_or_else(|_| (self.undefined)(ctx));
      let error = (self.make_error)(ctx, 1, &message, ptr::null_mut());
      if let Some(code) = code {
        let key = self.string("code");
        let text = self.string(code);
        (self.set)(
          ctx,
          error,
          key,
          (self.make_string)(ctx, text),
          0,
          ptr::null_mut(),
        );
        (self.string_release)(key);
        (self.string_release)(text);
      }
      if !exception.is_null() {
        *exception = error;
      }
    }
  }

  // The text of a JSON string from a script, without lone surrogates.
  pub(crate) fn json(&self, ctx: Ptr, value: Ptr) -> String {
    let mut json = self.text(ctx, value);
    well_formed(&mut json);
    json
  }

  pub(crate) fn array(&self, ctx: Ptr, items: &[Ptr]) -> Ptr {
    unsafe { (self.make_array)(ctx, items.len(), items.as_ptr(), ptr::null_mut()) }
  }

  // The JSC type of a value: 2 boolean, 3 number, 4 string, 5 object, 7 BigInt.
  pub(crate) fn kind(&self, ctx: Ptr, value: Ptr) -> u32 {
    unsafe { (self.value_type)(ctx, value) }
  }

  pub(crate) fn to_f64(&self, ctx: Ptr, value: Ptr) -> f64 {
    unsafe { (self.to_number)(ctx, value, ptr::null_mut()) }
  }

  pub(crate) fn to_bool(&self, ctx: Ptr, value: Ptr) -> bool {
    unsafe { (self.to_boolean)(ctx, value) }
  }

  pub(crate) fn is_callable(&self, ctx: Ptr, value: Ptr) -> bool {
    unsafe { (self.is_function)(ctx, value) }
  }

  pub(crate) fn make_number(&self, ctx: Ptr, value: f64) -> Ptr {
    unsafe { (self.number)(ctx, value) }
  }

  pub(crate) fn make_undefined(&self, ctx: Ptr) -> Ptr {
    unsafe { (self.undefined)(ctx) }
  }

  pub(crate) fn make_null(&self, ctx: Ptr) -> Ptr {
    unsafe { (self.null)(ctx) }
  }

  pub(crate) fn make_text(&self, ctx: Ptr, text: &str) -> Ptr {
    self
      .utf8(ctx, text.as_bytes())
      .unwrap_or_else(|_| self.make_null(ctx))
  }

  // An `ArrayBuffer` over memory that `release` frees with `owner`.
  pub(crate) fn external_buffer(
    &self,
    ctx: Ptr,
    bytes: Ptr,
    size: usize,
    release: unsafe extern "C" fn(Ptr, Ptr),
    owner: Ptr,
  ) -> Ptr {
    unsafe { (self.make_buffer)(ctx, bytes, size, Some(release), owner, ptr::null_mut()) }
  }

  // Native memory that wrappers of the context hold, so GC starts sooner.
  pub(crate) fn add_memory(&self, ctx: Ptr, bytes: usize) {
    unsafe { (self.extra_memory)(ctx, bytes) };
    // Warning: JSC collects on helper threads, so a script that makes native memory fast can outrun the GC that the
    // report starts, more so on a busy machine. Like browsers do for large native memory, wait for a full GC then.
    let reported = self.reported.get() + bytes;
    let full = reported >= 512 << 20;
    self.reported.set(if full { 0 } else { reported });
    if full {
      unsafe { (self.garbage_collect)(ctx) };
    }
  }

  #[cfg(test)]
  pub(crate) fn global_value(&self, ctx: Ptr, name: &str) -> Ptr {
    let name = self.string(name);
    unsafe {
      let value = (self.get)(ctx, (self.global)(ctx), name, ptr::null_mut());
      (self.string_release)(name);
      value
    }
  }

  pub(crate) fn is_proxy(&self, ctx: Ptr, value: Ptr) -> bool {
    unsafe { (self.value_type)(ctx, value) == 5 && !(self.proxy_target)(value).is_null() }
  }
}

// The engine's own globals. With an argument, the time is in steps of 5 microseconds, as pages have it.
pub(crate) unsafe extern "C" fn now(
  ctx: Ptr,
  _function: Ptr,
  _this: Ptr,
  count: usize,
  _args: *const Ptr,
  _exception: *mut Ptr,
) -> Ptr {
  static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
  let Some(api) = super::engine(ctx) else {
    return ptr::null_mut();
  };
  let elapsed = START
    .get_or_init(std::time::Instant::now)
    .elapsed()
    .as_secs_f64()
    * 1000.;
  let time = if count > 0 {
    (elapsed * 200.).floor() / 200.
  } else {
    elapsed
  };
  unsafe { (api.number)(ctx, time) }
}

pub(crate) unsafe extern "C" fn is_proxy(
  ctx: Ptr,
  _function: Ptr,
  _this: Ptr,
  count: usize,
  args: *const Ptr,
  _exception: *mut Ptr,
) -> Ptr {
  let Some(api) = super::engine(ctx) else {
    return ptr::null_mut();
  };
  let proxy = count > 0 && api.is_proxy(ctx, unsafe { *args });
  unsafe { (api.boolean)(ctx, proxy) }
}
