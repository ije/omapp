use crate::{bundle::Bundle, host::Host, host::context::JsContext, jsc::JavaScriptCore, jsc::Role};
use anyhow::{Context, Result};
use std::{cell::RefCell, rc::Rc, sync::mpsc};

pub fn run(mut bundle: Bundle, argv: Vec<String>) -> Result<i32> {
  let script = argv
    .get(1)
    .context("Usage: ELECTRON_RUN_AS_NODE=1 <app> <script> [arguments]")?;
  // A fragment names the script in the command line, like `app:///script-1.js#daemon`.
  let name = script
    .strip_prefix("app:///")
    .map_or(script.as_str(), |name| {
      name.split_once('#').map_or(name, |(name, _)| name)
    });
  let package =
    crate::bundle::Package::parse(bundle.files.get("package.json").map(String::as_str))?;
  let source = match bundle.scripts.remove(name) {
    Some(source) => source,
    // `omapp run` gives the main module of the app.
    None if name == "app.js" => crate::jsc::script_source(&bundle.files, true).into(),
    None => match bundle.files.remove(name) {
      Some(source) => source.into(),
      // A script on disk, as the executable of Electron runs it.
      None
        if package.features.has(crate::bundle::Feature::JsExecute)
          && std::path::Path::new(script).is_file() =>
      {
        "globalThis.__omapp.module.runMain()".to_owned().into()
      }
      None => anyhow::bail!("Cannot find the script {script}"),
    },
  };
  drop(bundle.files.remove("app.js"));
  let (wake, wakes) = mpsc::channel();
  crate::jsc::Waker::install(move || {
    let _ = wake.send(());
  });
  let host = Rc::new(RefCell::new(Host {
    argv: Some(argv),
    ..Host::new(crate::bundle::AppInfo::new(&mut bundle, &package, false)?)
  }));
  let engine = JsContext::new(JavaScriptCore::load()?, host, Role::Main)?;
  engine.eval(
    "Object.defineProperty(globalThis, 'require', { value: globalThis.__omapp.module.createRequire(), writable: true, configurable: true });",
    "omapp:node",
  )?;
  engine.eval_page(std::str::from_utf8(&source)?, "omapp:node")?;
  while engine.eval_page(crate::host::context::NEXT, "omapp:node")? == "true" {}
  let code = engine.run_idle(
    true,
    true,
    |wait| {
      match wait {
        Some(wait) => drop(wakes.recv_timeout(wait)),
        None => drop(wakes.recv()),
      }
      while wakes.try_recv().is_ok() {}
    },
    |()| Ok(true),
  )?;
  std::mem::forget(engine);
  Ok(code)
}
