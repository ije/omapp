#[cfg(unix)]
fn build_addon(source: &std::path::Path, library: &std::path::Path) {
  let mut command = std::process::Command::new("cc");
  if cfg!(target_os = "macos") {
    command.args(["-dynamiclib", "-undefined", "dynamic_lookup"]);
  } else {
    command.args(["-shared", "-fPIC"]);
  }
  let output = command
    .args(["-Wall", "-Wextra", "-Werror", "-o"])
    .arg(library)
    .arg(source)
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
}

#[cfg(unix)]
#[test]
fn native_addons_values_callbacks_and_contexts() {
  use omapp_runtime::{engine::LightJs, engine::Role, host::Host, host::context::JsContext};
  use std::{cell::RefCell, rc::Rc};
  let dir = tempfile::tempdir().unwrap();
  let library = dir.path().join("addon.node");
  build_addon(
    std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/node/napi.c")),
    &library,
  );
  let second = dir.path().join("second.node");
  std::fs::copy(&library, &second).unwrap();
  for role in [Role::Main, Role::Preload(1)] {
    let mut host = Host::default();
    host.update_app(|app| {
      app
        .native_modules
        .insert("fixture/addon.node".into(), library.clone());
      app
        .native_modules
        .insert("fixture/second.node".into(), second.clone());
    });
    let engine =
      JsContext::new(LightJs::load().unwrap(), Rc::new(RefCell::new(host)), role).unwrap();
    engine.eval(include_str!("napi.js"), "napi-test").unwrap();
    assert_eq!(engine.eval("napiPromise", "test").unwrap(), "true");
    assert_eq!(
      engine
        .eval(
          "addon.dateStatus({})+':'+addon.dateStatus(new Date())",
          "test"
        )
        .unwrap(),
      "18:0"
    );
    engine
      .eval(
        "globalThis.initialFinalizers=addon.finalizerCount()",
        "test",
      )
      .unwrap();
    // One call can reach the time limit of page scripts on a slow machine.
    for _ in 0..10 {
      engine
        .eval("for(let i=0;i<10000;i++)addon.garbage()", "test")
        .unwrap();
    }
    let collect = |done: &str| {
      for _ in 0..200 {
        engine.tick().unwrap();
        if engine.eval(done, "test").unwrap() == "true" {
          return true;
        }
        engine
          .eval(
            "(()=>{const values=Array.from({length:10000},()=>({}))})()",
            "test",
          )
          .unwrap();
      }
      false
    };
    assert!(
      collect("addon.finalizerCount()-initialFinalizers>=299990"),
      "Finalizers waited for a lazy sweep"
    );
    engine.eval("globalThis.externals=addon.externalCount();globalThis.moved=addon.externalBuffer().buffer.transfer();addon.setLoader(()=>{try{globalThis.loaded=__omappLoadAddon('fixture/second.node').add(1,1)}catch(error){globalThis.loaded=String(error)}});addon.loading();0", "test").unwrap();
    assert!(collect("globalThis.loaded!==undefined"));
    assert_eq!(engine.eval("loaded", "test").unwrap(), "3");
    assert_eq!(
      engine
        .eval(
          "addon.externalCount()-externals+':'+new TextDecoder().decode(moved)",
          "test"
        )
        .unwrap(),
      "0:napi",
      "A transferred external buffer was freed"
    );
    // The GC of LightJS is conservative: a stale word can keep the last decoded buffer until the next decode.
    engine
      .eval(
        "moved=null;new TextDecoder().decode(new Uint8Array(1))",
        "test",
      )
      .unwrap();
    assert!(collect("addon.externalCount()-externals===1"));
    let wait = |done: &str| {
      (0..1000).any(|_| {
        engine.tick().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        engine.eval(done, "test").unwrap() == "true"
      })
    };
    assert!(
      wait("addon.threadsafeCount()-threadsafeStart===2&&addon.workState().completed===8"),
      "Thread-safe functions or async work did not finish"
    );
    assert_eq!(
      engine
        .eval("threadsafeValues.filter(value=>value>=0).join()", "test")
        .unwrap(),
      std::iter::once(0)
        .chain(0..=50)
        .map(|value| value.to_string())
        .collect::<Vec<_>>()
        .join(",")
    );
    assert_eq!(
      engine
        .eval(
          "(({cancelled,most})=>cancelled+':'+(most>=2&&most<=4))(addon.workState())",
          "test"
        )
        .unwrap(),
      "1:true",
      "Async work must run on at most 4 threads"
    );
    engine.eval("globalThis.process?.on('uncaughtException',error=>globalThis.finalizerError=error.message);for(let i=0;i<1000;i++){addon.throwing();addon.garbage()}", "test").unwrap();
    engine.collect_garbage();
    assert_eq!(
      engine.eval("addon.stable()", "test").unwrap(),
      "true",
      "A Node-API call ran finalizers"
    );
    assert!(collect(
      "typeof process==='undefined'||globalThis.finalizerError==='finalizer failed'"
    ));
    assert_eq!(
      engine.eval("addon.add(1,1)", "test").unwrap(),
      "3",
      "A finalizer exception leaked into a later call"
    );
    // At most 1000 thread-safe calls run in one turn of the loop.
    engine
      .eval("globalThis.flooded=0;addon.flood(()=>flooded++)", "test")
      .unwrap();
    let counts: Vec<_> = (0..3)
      .map(|_| {
        engine.tick().unwrap();
        engine.eval("flooded", "test").unwrap()
      })
      .collect();
    assert_eq!(counts, ["1000", "2000", "2500"]);
    if role == Role::Main {
      assert_eq!(
        engine
          .eval(&format!("const loaded={{exports:{{}}}};process.dlopen(loaded,{:?});loaded.exports.add(1,1)+':'+process.versions.modules", second.to_str().unwrap()), "test")
          .unwrap(),
        "3:137"
      );
    }
    assert!(
      engine
        .eval("__omappLoadAddon('missing.node')", "test")
        .unwrap_err()
        .to_string()
        .contains("not in the bundle")
    );
  }
  // An environment that ends must not free addon state under work that still runs on the pool. Work that
  // has not started must never start.
  let load = || {
    let mut host = Host::default();
    host.update_app(|app| {
      app
        .native_modules
        .insert("fixture/addon.node".into(), library.clone())
    });
    JsContext::new(
      LightJs::load().unwrap(),
      Rc::new(RefCell::new(host)),
      Role::Main,
    )
    .unwrap()
  };
  let engine = load();
  engine
    .eval(
      "globalThis.kept=__omappLoadAddon('fixture/addon.node').slow()",
      "test",
    )
    .unwrap();
  std::thread::sleep(std::time::Duration::from_millis(100));
  drop(engine);
  std::thread::sleep(std::time::Duration::from_millis(900));
  assert_eq!(
    load()
      .eval(
        "JSON.stringify(__omappLoadAddon('fixture/addon.node').slowState())",
        "test"
      )
      .unwrap(),
    r#"{"ran":4,"late":0}"#
  );
  let host = Host::default();
  host.store.borrow_mut().pages.insert(
    1,
    omapp_runtime::render::Page {
      doc: omapp_runtime::dom::Document::parse("<body></body>"),
      dirty: false,
      ..Default::default()
    },
  );
  let renderer = JsContext::new(
    LightJs::load().unwrap(),
    Rc::new(RefCell::new(host)),
    Role::Renderer(1),
  )
  .unwrap();
  assert_eq!(
    renderer.eval("typeof __omappLoadAddon", "test").unwrap(),
    "undefined"
  );
}

#[cfg(unix)]
#[test]
fn legacy_and_packed_addons_load_in_each_context() {
  use omapp_runtime::{engine::LightJs, engine::Role, host::Host, host::context::JsContext};
  use std::{cell::RefCell, rc::Rc, sync::Arc};
  let dir = tempfile::tempdir().unwrap();
  let source = dir.path().join("legacy.c");
  let library = dir.path().join("legacy.node");
  std::fs::write(
    &source,
    r#"
extern int napi_create_double(void *, double, void **);
extern int napi_throw_error(void *, const char *, const char *);
extern void napi_module_register(void *);
static void *init(void *env, void *exports) {
  static int count;
  (void)exports;
  if (++count == 1) {
    napi_throw_error(env, 0, "first load");
    return 0;
  }
  void *result;
  return napi_create_double(env, count, &result) ? 0 : result;
}
static struct {
  int version; unsigned flags; const char *file; void *(*init)(void *, void *);
  const char *name; void *data; void *reserved[4];
} module = { 1, 0, "legacy.c", init, "legacy", 0, { 0 } };
__attribute__((constructor)) static void start(void) { napi_module_register(&module); }
"#,
  )
  .unwrap();
  build_addon(&source, &library);
  for packed in [false, true] {
    let load = |role| {
      let mut host = Host::default();
      host.update_app(|app| {
        app
          .native_modules
          .insert("legacy.node".into(), library.clone());
        if packed {
          // An absolute app name keeps the unpacked file in the test directory.
          app.name = Some(dir.path().to_str().unwrap().into());
          let bytes = std::fs::read(&library).unwrap();
          app.scripts = Arc::new([(library.to_str().unwrap().to_owned(), bytes.into())].into());
        }
      });
      let engine =
        JsContext::new(LightJs::load().unwrap(), Rc::new(RefCell::new(host)), role).unwrap();
      engine.eval("String(__omappLoadAddon('legacy.node'))", "test")
    };
    assert!(
      load(Role::Main)
        .unwrap_err()
        .to_string()
        .contains("first load")
    );
    assert_eq!(load(Role::Main).unwrap(), "2");
    assert_eq!(load(Role::Preload(1)).unwrap(), "3");
  }
}
