use super::{
  BUNDLE, Callback, Helper, LightJs, Module, Ptr, Source,
  value::{self, Data, NULL, UNDEFINED},
  well_formed,
};
use anyhow::{Context as _, Result};
use std::{ffi::CString, rc::Rc};

// A JavaScript context of an engine: its global object, and an optional scope object that is `this` of the
// scripts that the app runs in it. Dropping it releases the context.
pub(crate) struct Context {
  api: Rc<LightJs>,
  ctx: Ptr,
  scope: Ptr,
  internal: Ptr,
  // Calls a direct `eval` with the scope as `this`.
  scoped: Ptr,
}

impl Context {
  // With `main`, the context lives as long as the engine and can use its main realm.
  pub(crate) fn new(api: Rc<LightJs>, main: bool) -> Result<Self> {
    let ctx = api.create_realm(main)?;
    let mut context = Self {
      api,
      ctx,
      scope: std::ptr::null_mut(),
      internal: std::ptr::null_mut(),
      scoped: std::ptr::null_mut(),
    };
    context.scoped = context
      .keep("(function(eval) { return function(source) { return eval(source); }; })(eval)")?;
    Ok(context)
  }

  // A handle of the value of a script.
  fn keep(&self, source: &str) -> Result<Ptr> {
    let value = (self.api.run(self.ctx, source, "omapp:context", true))
      .map_err(|error| anyhow::anyhow!("{}", self.api.text(self.ctx, error)))?;
    self.api.protect(value);
    Ok(value)
  }

  // Gives the global object an empty prototype, above a proxy for the named properties of the window. The internal
  // object gets the handler of the proxy as `windowNames`, and dom/window.js adds its traps.
  pub(crate) fn add_window_names(&self) -> Result<()> {
    let handler = self.keep("(handler => { Object.setPrototypeOf(globalThis, Object.create(new Proxy({}, handler))); return handler; })({})")?;
    self
      .api
      .set(self.ctx, self.internal, "windowNames", handler);
    unsafe { lightjs::ljs_fix_prototype(self.ctx.cast()) };
    self.api.unprotect(handler);
    Ok(())
  }

  pub(crate) fn api(&self) -> &Rc<LightJs> {
    &self.api
  }

  pub(crate) fn ptr(&self) -> Ptr {
    self.ctx
  }

  // Makes the scope object, with a `__omappDevtools` flag and the internal object.
  pub(crate) fn add_scope(&mut self, devtools: bool) {
    let api = &self.api;
    self.scope = api.bare_object(self.ctx);
    api.protect(self.scope);
    api.set(
      self.ctx,
      self.scope,
      "__omappDevtools",
      value::boolean(devtools),
    );
    api.set(self.ctx, self.scope, "__omappInternal", self.internal);
  }

  // Makes the object that holds the functions that Rust calls by name and the values that runtime scripts share.
  // The scripts find it as `__omappInternal` of the global object, and module code as `this.__omappInternal`. A
  // hidden object is not the global object, so page code can't see or replace these functions. Call it before
  // `add_scope`.
  pub(crate) fn add_internal(&mut self, hidden: bool) -> Result<()> {
    self.internal = self.keep(if hidden {
      "globalThis.__omappInternal = Object.create(null)"
    } else {
      "globalThis.__omappInternal = globalThis"
    })?;
    Ok(())
  }

  pub(crate) fn internal(&self) -> Ptr {
    self.internal
  }

  // Puts native functions on the scope object, or on the global object without a scope or with `global`. With
  // `internal`, also on the internal object, for runtime scripts.
  pub(crate) fn install(
    &self,
    global: bool,
    internal: bool,
    functions: &[(&str, Callback)],
  ) -> Result<()> {
    let (api, ctx) = (&self.api, self.ctx);
    let scoped = !global && !self.scope.is_null();
    for &(name, callback) in functions {
      let function = api.function(ctx, name, callback, false);
      if scoped {
        api.set(ctx, self.scope, name, function);
      } else {
        api.set_global(ctx, name, function);
      }
      if internal {
        api.set(ctx, self.internal, name, function);
      }
    }
    Ok(())
  }

  // The bootstrap scripts leave `__omappRejection` and `__omappModuleLoader` on the global object for this.
  pub(crate) fn take_hooks(&self) -> Result<()> {
    let hooks = self.keep(HOOKS)?;
    let api = &self.api;
    let missing = api.function(self.ctx, "", missing_module, false);
    let add = api.function(self.ctx, "", add_module, false);
    let result = api.invoke(self.ctx, hooks, &[missing, add]);
    api.unprotect(hooks);
    result
      .map(drop)
      .map_err(|error| anyhow::anyhow!("{}", api.text(self.ctx, error)))
  }

  // Without the feature, pages have no `eval()` and no `Function()`.
  pub(crate) fn disable_eval(&self, message: &str) -> Result<()> {
    let source = format!(
      "(() => {{
        const refuse = () => {{ throw new EvalError({message:?}); }}, define = Object.defineProperty;
        for (const make of [function() {{}}, async function() {{}}, function*() {{}}, async function*() {{}}]) {{
          const {{ prototype, name, length }} = Object.getPrototypeOf(make).constructor;
          const stub = function() {{ refuse(); }};
          define(stub, 'prototype', {{ value: prototype, writable: false }});
          define(stub, 'name', {{ value: name, configurable: true }});
          define(stub, 'length', {{ value: length, configurable: true }});
          define(prototype, 'constructor', {{ value: stub, writable: name === 'Function', configurable: true }});
          if (name === 'Function') define(globalThis, name, {{ value: stub, writable: true, configurable: true }});
        }}
        define(globalThis, 'eval', {{ value: {{ eval(source) {{ return typeof source === 'string' ? refuse() : source; }} }}.eval, writable: true, configurable: true }});
      }})()"
    );
    let value = self.keep(&source)?;
    self.api.unprotect(value);
    Ok(())
  }

  pub(crate) fn run(&self, (url, source): Source) -> Result<Ptr, Ptr> {
    self
      .api
      .timed(|| self.api.run(self.ctx, source(), url, false))
  }

  // Runs a script of the app. If `scoped`, it gets the scope as `this` and has its own variables.
  pub(crate) fn evaluate(&self, source: &str, url: &str, scoped: bool) -> Result<Ptr, Ptr> {
    let (api, ctx) = (&self.api, self.ctx);
    let this = if scoped && !self.scope.is_null() {
      self.scope
    } else {
      UNDEFINED
    };
    api.timed(|| {
      if source.starts_with(BUNDLE) {
        let function = api.run(ctx, source, url, true)?;
        return api.helper(ctx, Helper::Call, &[function, this]);
      }
      if this != UNDEFINED {
        let source = api.add(ctx, Data::Text(source.into()));
        return api.helper(ctx, Helper::Call, &[self.scoped, this, source]);
      }
      api.run(ctx, source, url, false)
    })
  }

  pub(crate) fn collect_garbage(&self) {
    self.api.collect_garbage();
  }
}

impl Drop for Context {
  fn drop(&mut self) {
    for value in [self.scope, self.internal, self.scoped] {
      self.api.unprotect(value);
    }
    self.api.free_realm(self.ctx);
  }
}

// The engine asks these two functions of the global object. Pages can see them, but not change them. `import()` of a
// module that the loader lacks downloads it, and then the static imports that are still missing.
const HOOKS: &str = "(() => {
  const reject = globalThis.__omappRejection, load = globalThis.__omappModuleLoader, define = Object.defineProperty;
  return (missing, add) => {
    if (reject) define(globalThis, '__ljsUnhandledRejection', { value: (reason, promise) => reject(promise, reason, false) });
    if (!load) return;
    const loading = new Map();
    let added = 0;
    const start = url => {
      if (!loading.has(url)) loading.set(url, new Promise((resolve, reject) => load(url, resolve, reject)).then(source => { add(url, source); added++; }).finally(() => loading.delete(url)));
      return loading.get(url);
    };
    define(globalThis, '__ljsImport', { value: async (specifier, referrer, type) => {
      // The other modules are of imports that run at the same time.
      const others = missing(), main = others.pop() ?? specifier;
      for (const url of others) if (!add(url)) start(url).catch(() => {});
      if (!add(main)) await start(main);
      for (;;) {
        const last = added;
        try { return await (type === undefined ? import(main) : import(main, { with: { type } })); }
        catch (error) {
          await Promise.all(missing().map(url => add(url) || start(url)));
          // Another import can load the modules that this one needs.
          if (added === last && loading.size) await Promise.allSettled(loading.values());
          if (added === last) throw error;
        }
      }
    } });
  };
})()";

// Takes the list of the modules that the loader did not find.
fn missing_module(api: &Rc<LightJs>, ctx: Ptr, _: &[Ptr]) -> Result<Ptr> {
  let missing = api.with_modules(ctx, |modules| modules.missing.take())?;
  let urls: Vec<_> = (missing.into_iter())
    .map(|url| api.add(ctx, Data::Text(url)))
    .collect();
  Ok(api.array(ctx, urls))
}

// Adds the source of a module. Without a source, returns whether the realm has the module.
fn add_module(api: &Rc<LightJs>, ctx: Ptr, args: &[Ptr]) -> Result<Ptr> {
  let url = api.text(ctx, *args.first().context("Expected a URL")?);
  let source = args.get(1).map(|&source| api.text(ctx, source));
  api.with_modules(ctx, |modules| {
    let mut found = modules.found.borrow_mut();
    let Some(source) = source else {
      return value::boolean(found.contains_key(&url));
    };
    let name = CString::new(url.as_str()).unwrap_or_default();
    let source = CString::new(source.replace('\0', "\\0")).unwrap();
    let record = lightjs::ljs_module {
      name: name.as_ptr(),
      source: source.as_ptr(),
      byte_length: source.as_bytes().len(),
    };
    found.entry(url).or_insert_with(|| {
      Box::new(Module {
        _name: name,
        _source: source,
        record,
      })
    });
    UNDEFINED
  })
}

// The engine operations for callbacks and contexts that are known only by their pointer.
impl LightJs {
  // An object without a prototype, so a getter that page code puts on `Object.prototype` never sees it.
  pub(crate) fn bare_object(&self, ctx: Ptr) -> Ptr {
    self.helper(ctx, Helper::Object, &[]).unwrap_or(UNDEFINED)
  }

  // A plain object.
  pub(crate) fn object(&self, ctx: Ptr) -> Ptr {
    self
      .run(ctx, "({})", "omapp:object", true)
      .unwrap_or(UNDEFINED)
  }

  // A function of prelude.js itself.
  pub(crate) fn helper_function(&self, ctx: Ptr, helper: Helper) -> Ptr {
    let realms = self.realms.borrow();
    let Some(realm) = realms.iter().find(|realm| realm.ctx == ctx) else {
      return UNDEFINED;
    };
    self.add(ctx, Data::Helper(realm.helpers[helper as usize]))
  }

  // A handle of a value, also for a buffer that the realm would get anew each time.
  pub(crate) fn hold(&self, ctx: Ptr, value: Ptr) -> Ptr {
    self.helper(ctx, Helper::Box, &[value]).unwrap_or(UNDEFINED)
  }

  // The value behind a handle, if it is an array or a buffer, and `undefined` for others.
  pub(crate) fn plain(&self, ctx: Ptr, value: Ptr) -> Ptr {
    self
      .helper(ctx, Helper::Plain, &[value])
      .unwrap_or(UNDEFINED)
  }

  pub(crate) fn heap(&self) -> serde_json::Value {
    let bytes = self.heap_bytes();
    serde_json::json!({ "heapSize": bytes, "heapCapacity": bytes, "extraMemorySize": self.reported.get() })
  }

  // A function of the realm for a native one. With `boxed`, the arguments are handles of the values and not copies.
  pub(crate) fn function(&self, ctx: Ptr, name: &str, callback: Callback, boxed: bool) -> Ptr {
    let mut callbacks = self.callbacks.borrow_mut();
    let index = (callbacks.iter())
      .position(|&item| std::ptr::fn_addr_eq(item, callback))
      .unwrap_or_else(|| {
        callbacks.push(callback);
        callbacks.len() - 1
      });
    drop(callbacks);
    let name = self.add(ctx, Data::Text(name.into()));
    let helper = if boxed {
      Helper::FunctionBoxed
    } else {
      Helper::Function
    };
    self
      .helper(ctx, helper, &[value::number(index as f64 + 2.), name])
      .unwrap_or(UNDEFINED)
  }

  // Calls a function without `this`. Arrays and buffers of the result are copied.
  pub(crate) fn invoke(&self, ctx: Ptr, function: Ptr, args: &[Ptr]) -> Result<Ptr, Ptr> {
    self.invoke_with(ctx, Helper::Call, function, UNDEFINED, args)
  }

  // Calls a function and gives a handle of the result.
  pub(crate) fn invoke_boxed(
    &self,
    ctx: Ptr,
    function: Ptr,
    this: Ptr,
    args: &[Ptr],
  ) -> Result<Ptr, Ptr> {
    self.invoke_with(ctx, Helper::CallBoxed, function, this, args)
  }

  fn invoke_with(
    &self,
    ctx: Ptr,
    helper: Helper,
    function: Ptr,
    this: Ptr,
    args: &[Ptr],
  ) -> Result<Ptr, Ptr> {
    let mut few = [UNDEFINED; 10];
    let many: Vec<Ptr>;
    let values = if args.len() + 2 <= few.len() {
      few[0] = function;
      few[1] = this;
      few[2..args.len() + 2].copy_from_slice(args);
      &few[..args.len() + 2]
    } else {
      many = [function, this]
        .into_iter()
        .chain(args.iter().copied())
        .collect();
      &many
    };
    self.helper(ctx, helper, values)
  }

  pub(crate) fn get(&self, ctx: Ptr, object: Ptr, key: &str) -> Result<Ptr, Ptr> {
    let key = self.add(ctx, Data::Text(key.into()));
    self.helper(ctx, Helper::Get, &[object, key])
  }

  // Sets a property of an object that no page code can observe, so it can't fail.
  pub(crate) fn set(&self, ctx: Ptr, object: Ptr, key: &str, value: Ptr) {
    let key = self.add(ctx, Data::Text(key.into()));
    let _ = self.helper(ctx, Helper::Set, &[object, key, value]);
  }

  // Gets a property by a key that is any value, or sets it to `value`.
  pub(crate) fn access(
    &self,
    ctx: Ptr,
    object: Ptr,
    key: Ptr,
    value: Option<Ptr>,
  ) -> Result<Ptr, Ptr> {
    match value {
      Some(value) => self.helper(ctx, Helper::Set, &[object, key, value]),
      None => self.helper(ctx, Helper::Get, &[object, key]),
    }
  }

  pub(crate) fn global(&self, ctx: Ptr) -> Ptr {
    self
      .run(ctx, "globalThis", "omapp:global", true)
      .unwrap_or(UNDEFINED)
  }

  pub(crate) fn set_global(&self, ctx: Ptr, name: &str, value: Ptr) {
    self.set(ctx, self.global(ctx), name, value);
  }

  // A function that evaluates scripts in a new realm, for a script of another one. The realms share one heap, so
  // objects can cross.
  pub(crate) fn realm(&self, ctx: Ptr, loader: Ptr) -> Result<Ptr> {
    let realm = Context::new(self.this.upgrade().context("The engine is closed")?, false)?;
    let adopt = |into: Ptr, value: Ptr| {
      let word = match &*value::slot(value)?.data.borrow() {
        Data::Held { word, .. } => *word,
        _ => return None,
      };
      let object = lightjs::ljs_value {
        data: word,
        ..lightjs::ljs_value::new(lightjs::OBJECT)
      };
      Some(self.lift(into.cast(), &object))
    };
    let loader = adopt(realm.ptr(), loader).context("Expected a module loader")?;
    self.set_global(realm.ptr(), "__omappModuleLoader", loader);
    realm.take_hooks()?;
    let evaluate =
      realm.keep("delete globalThis.__omappModuleLoader; (run => source => run(source))(eval)")?;
    let evaluate = adopt(ctx, evaluate).context("Cannot make a realm")?;
    // The realm lives as long as the context that made it.
    self.nested.borrow_mut().push((ctx, realm));
    Ok(evaluate)
  }

  // The items of an array that the engine copied, or of the array behind a handle.
  pub(crate) fn items(&self, ctx: Ptr, array: Ptr) -> Option<Vec<Ptr>> {
    let array = match &*value::slot(array)?.data.borrow() {
      Data::Held { .. } => None,
      _ => Some(array),
    }
    .unwrap_or_else(|| self.plain(ctx, array));
    match &*value::slot(array)?.data.borrow() {
      Data::Array(items) => Some(items.clone()),
      Data::Ready(array, _) => {
        let array = self.lift(ctx.cast(), array);
        self.items(ctx, array)
      }
      _ => None,
    }
  }

  // The shared object of a value that a script passed, or null for other values.
  pub(crate) fn share(&self, value: Ptr) -> *mut lightjs::ljs_shared {
    let Some(slot) = value::slot(value) else {
      return std::ptr::null_mut();
    };
    let value = match &*slot.data.borrow() {
      Data::View(view) => *view,
      Data::Held { word, .. } => lightjs::ljs_value {
        data: *word,
        ..lightjs::ljs_value::new(lightjs::OBJECT)
      },
      _ => return std::ptr::null_mut(),
    };
    unsafe { lightjs::ljs_share(slot.realm, &value) }
  }

  // A handle of a new object of this realm for a shared one.
  pub(crate) fn shared(&self, ctx: Ptr, shared: *mut lightjs::ljs_shared) -> Ptr {
    let shared = self.add(ctx, Data::Shared(shared));
    self
      .helper(ctx, Helper::Box, &[shared])
      .unwrap_or(UNDEFINED)
  }

  // A `Uint8Array` of a whole buffer. Other objects stay.
  pub(crate) fn uint8_array(&self, ctx: Ptr, buffer: Ptr) -> Ptr {
    (self.helper(ctx, Helper::Uint8Array, &[buffer])).unwrap_or(UNDEFINED)
  }

  // An item of an array that the engine copied, or of the array behind a handle.
  pub(crate) fn item(&self, ctx: Ptr, array: Ptr, index: usize) -> Ptr {
    if let Some(slot) = value::slot(array)
      && let Data::Array(items) = &*slot.data.borrow()
    {
      return items.get(index).copied().unwrap_or(UNDEFINED);
    }
    self
      .helper(ctx, Helper::Get, &[array, value::number(index as f64)])
      .unwrap_or(UNDEFINED)
  }

  // Compiles and runs the source and URL in `args`, like `eval` of the context.
  pub(crate) fn compile(&self, ctx: Ptr, args: &[Ptr]) -> Result<Ptr> {
    let [source, url] = *args else {
      return Ok(UNDEFINED);
    };
    let (source, url) = (self.text(ctx, source), self.text(ctx, url));
    self
      .run(ctx, &source, &url, true)
      .map_err(|error| super::Thrown::new(error).into())
  }

  // Runs a script chunk of the bundle.
  pub(crate) fn run_chunk(&self, ctx: Ptr, name: &str, source: &[u8]) -> Result<Ptr> {
    let source = std::str::from_utf8(source).context("The script is no UTF-8")?;
    self
      .timed(|| {
        let result = self.run(ctx, source, &format!("app:///{name}"), true)?;
        if source.starts_with(BUNDLE) {
          return self.invoke_boxed(ctx, result, UNDEFINED, &[]);
        }
        Ok(result)
      })
      .map_err(|error| super::Thrown::new(error).into())
  }

  // An `Error` with `message`, and `code` if there is one.
  pub(crate) fn error(&self, ctx: Ptr, message: &str, code: Option<&str>) -> Ptr {
    let message = self.make_text(ctx, message);
    let code = code.map_or(UNDEFINED, |code| self.make_text(ctx, code));
    (self.helper(ctx, Helper::Error, &[message, code])).unwrap_or(UNDEFINED)
  }

  pub(crate) fn text(&self, ctx: Ptr, value: Ptr) -> String {
    if let Some(text) = self.utf8_text(value) {
      return text.into_owned();
    }
    if let Some(number) = value::as_number(value)
      && number.fract() == 0.
      && number.abs() < 1e15
    {
      return (number as i64).to_string();
    }
    match value {
      UNDEFINED => return "undefined".into(),
      NULL => return "null".into(),
      _ => {}
    }
    if let Some(value) = value::as_boolean(value) {
      return value.to_string();
    }
    match self.helper(ctx, Helper::Text, &[value]) {
      Ok(text) if self.kind(ctx, text) == 4 => self.text(ctx, text),
      _ => "JavaScript exception".into(),
    }
  }

  // The text of a JSON string from a script, without lone surrogates.
  pub(crate) fn json(&self, ctx: Ptr, value: Ptr) -> String {
    let mut json = self.text(ctx, value);
    well_formed(&mut json);
    json
  }

  // The result of `JSON.stringify`, or nothing for `undefined`.
  pub(crate) fn stringify(&self, ctx: Ptr, value: Ptr) -> Option<String> {
    let text = self.helper(ctx, Helper::Json, &[value]).ok()?;
    (self.kind(ctx, text) == 4).then(|| self.json(ctx, text))
  }

  // An array. Items that are handles need the realm to put their values in it.
  pub(crate) fn array(&self, ctx: Ptr, items: impl Into<Vec<Ptr>>) -> Ptr {
    let items = items.into();
    for &item in &items {
      self.protect(item);
    }
    self.add(ctx, Data::Array(items))
  }

  // The type of a value: 0 undefined, 1 null, 2 boolean, 3 number, 4 string, 5 object, 6 symbol, 7 BigInt.
  pub(crate) fn kind(&self, ctx: Ptr, value: Ptr) -> u32 {
    match self.exact_kind(ctx, value) {
      8 => 5,
      kind => kind.into(),
    }
  }

  // Like `kind`, but 8 for functions.
  pub(crate) fn exact_kind(&self, ctx: Ptr, value: Ptr) -> u8 {
    let Some(slot) = value::slot(value) else {
      return match value {
        UNDEFINED => 0,
        _ if value.is_null() => 0,
        NULL => 1,
        _ if value::as_number(value).is_some() => 3,
        _ => 2,
      };
    };
    match &*slot.data.borrow() {
      Data::Borrowed(..) | Data::Wtf(_) | Data::Text(_) => return 4,
      Data::Held { kind, .. } if kind.get() > 0 => return kind.get(),
      Data::Held { .. } => {}
      _ => return 5,
    }
    let found =
      (self.helper(ctx, Helper::Kind, &[value])).map_or(5, |kind| self.to_f64(ctx, kind) as u8);
    if let Data::Held { kind, .. } = &*slot.data.borrow() {
      kind.set(found);
    }
    found
  }

  pub(crate) fn to_f64(&self, ctx: Ptr, value: Ptr) -> f64 {
    if let Some(number) = value::as_number(value) {
      return number;
    }
    match value {
      UNDEFINED => return f64::NAN,
      NULL => return 0.,
      _ => {}
    }
    if let Some(value) = value::as_boolean(value) {
      return f64::from(value);
    }
    (self.helper(ctx, Helper::Number, &[value]))
      .ok()
      .and_then(value::as_number)
      .unwrap_or(f64::NAN)
  }

  pub(crate) fn to_bool(&self, ctx: Ptr, value: Ptr) -> bool {
    if let Some(value) = value::as_boolean(value) {
      return value;
    }
    if let Some(number) = value::as_number(value) {
      return number != 0. && !number.is_nan();
    }
    match self.exact_kind(ctx, value) {
      0 | 1 => false,
      4 => self.wtf_text(value).is_some_and(|text| !text.is_empty()),
      _ => true,
    }
  }

  pub(crate) fn is_callable(&self, ctx: Ptr, value: Ptr) -> bool {
    self.exact_kind(ctx, value) == 8
  }

  pub(crate) fn make_text(&self, ctx: Ptr, text: &str) -> Ptr {
    self.add(ctx, Data::Text(text.into()))
  }

  // An `ArrayBuffer` over memory that `release` frees with `owner`.
  pub(crate) fn external_buffer(
    &self,
    ctx: Ptr,
    bytes: Ptr,
    size: usize,
    release: value::Release,
    owner: Ptr,
  ) -> Ptr {
    self.add(ctx, Data::External(bytes, size, release, owner))
  }

  // Native memory that small wrappers of the realm hold, so its next GC starts sooner. Freed bytes are negative.
  pub(crate) fn charge(&self, ctx: Ptr, bytes: isize) {
    unsafe { lightjs::ljs_charge(ctx.cast(), bytes) };
  }

  // Native memory that a few wrappers of the context hold. Collects as soon as it is a lot.
  pub(crate) fn add_memory(&self, bytes: usize) {
    self.reported.set(self.reported.get() + bytes);
    if self.reported.get() >= 128 << 20 {
      self.collect_garbage();
    }
  }
}

// The engine's own globals. With an argument, the time is in steps of 5 microseconds, as pages have it.
pub(crate) fn now(_: &Rc<LightJs>, _: Ptr, args: &[Ptr]) -> Result<Ptr> {
  static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
  let elapsed = START
    .get_or_init(std::time::Instant::now)
    .elapsed()
    .as_secs_f64()
    * 1000.;
  Ok(value::number(if args.is_empty() {
    elapsed
  } else {
    (elapsed * 200.).floor() / 200.
  }))
}
