use super::{Desktop, main::Main};
use crate::bundle::Bundle;
use crate::host::link::{Link, ToPage};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
  cell::Cell,
  collections::BTreeSet,
  rc::{Rc, Weak},
  sync::Arc,
};

#[derive(Clone)]
pub struct App(Rc<State>);

struct State {
  main: Weak<Main>,
  link: Link,
  pages: BTreeSet<String>,
  next_id: Cell<u64>,
}

impl App {
  /// Answers `ipcRenderer.invoke(channel, ...args)` of preload scripts. The handler gets the window ID and the
  /// arguments, and its value or error settles the promise of the page.
  ///
  /// Handlers run on a pool of threads. The pool adds a thread when all threads are busy, up to 64, so a handler
  /// that blocks does not stop the others. A thread that has no job for 10 seconds exits. A handler that never
  /// returns uses one of the 64 threads: start your own thread for it, and send results with [`AppHandle::send`].
  ///
  /// Returns an error when `channel` already has a handler.
  pub fn handle(
    &self,
    channel: &str,
    handler: impl Fn(u64, Vec<Value>) -> Result<Value> + Send + Sync + 'static,
  ) -> Result<()> {
    let main = self.0.main.upgrade().context("App has exited")?;
    main.handle(channel, Arc::new(handler))
  }

  pub fn app_handle(&self) -> AppHandle {
    AppHandle(self.0.link.clone())
  }

  pub fn quit(&self) {
    self.app_handle().quit();
  }
}

#[derive(Clone)]
pub struct AppHandle(Link);

impl AppHandle {
  pub fn send(&self, window: u64, channel: &str, value: Value) {
    let args = json!({"p": [value]}).to_string();
    self.0.page(ToPage::Bridge(
      window,
      json!(["main", "event", 0, channel, args]).into(),
    ));
  }

  pub fn quit(&self) {
    self.0.quit(0);
  }
}

#[derive(serde::Serialize)]
pub struct WindowOptions {
  pub title: String,
  pub width: u32,
  pub height: u32,
}

impl Default for WindowOptions {
  fn default() -> Self {
    Self {
      title: "omapp".into(),
      width: 800,
      height: 600,
    }
  }
}

pub struct BrowserWindow {
  app: App,
  pub id: u64,
}

impl BrowserWindow {
  pub fn new(app: &App, options: WindowOptions) -> Result<Self> {
    let id = app.0.next_id.get();
    app.0.next_id.set(id + 1);
    app
      .0
      .link
      .create_window(id, json!({"op":"window","args":["create",id,options]}));
    Ok(Self {
      app: app.clone(),
      id,
    })
  }

  pub fn load_file(&self, path: &str) -> Result<()> {
    let path = path.strip_prefix("./").unwrap_or(path);
    ensure!(
      self.app.0.pages.contains(path),
      "Page {path:?} is not bundled"
    );
    self.app.0.link.page(ToPage::Window(
      self.id,
      json!({"op":"window","args":["loadFile", self.id, format!("omapp:///{path}")]}),
    ));
    Ok(())
  }
}

pub fn run(setup: impl FnOnce(&App) -> Result<()>) -> Result<()> {
  let exe = std::env::current_exe()?.canonicalize()?;
  let dir = exe.parent().context("Missing executable directory")?;
  let resources = if dir.ends_with("Contents/MacOS") {
    dir.join("../Resources")
  } else {
    dir.to_owned()
  };
  let dev = std::env::var("OMAPP_RUST_DEV")
    .ok()
    .filter(|_| !resources.join("app.bundle").is_file());
  let (bundle, input) = if let Some(fd) = &dev {
    if let Some(path) = std::env::var_os("OMAPP_RUST_LIBRARIES") {
      crate::native::library::set_dev_path(path.into());
    }
    let (bundle, input) = crate::bundle::from_descriptor(fd.parse()?)
      .context("Cannot read renderer bundle from omapp run")?;
    (bundle, Some(input))
  } else {
    let bundle =
      crate::bundle::read(&resources).context("Start this app with omapp run or omapp build")?;
    (bundle, None)
  };
  let desktop = Desktop::rust(bundle, setup)?;
  if let Some(input) = input {
    desktop.reload_from(input);
  }
  let mcp = if dev.is_some() {
    std::env::var("OMAPP_RUST_MCP_PORT")
      .ok()
      .map(|port| port.parse())
      .transpose()?
  } else {
    None
  };
  let code = desktop.run(
    dev.is_some() && std::env::var_os("OMAPP_RUST_DEVTOOLS").is_some(),
    mcp,
  )?;
  if code != 0 {
    std::process::exit(code)
  }
  Ok(())
}

impl Desktop {
  // A desktop with a Rust main, after `setup` ran.
  fn rust(bundle: Bundle, setup: impl FnOnce(&App) -> Result<()>) -> Result<Self> {
    let pages = bundle
      .pages
      .keys()
      .chain(bundle.files.keys().filter(|name| name.ends_with(".html")))
      .cloned()
      .collect();
    let desktop = Self::create(bundle, true)?;
    let main = desktop.main.as_ref().context("Missing the main side")?;
    setup(&App(Rc::new(State {
      main: Rc::downgrade(main),
      link: desktop.link.clone(),
      pages,
      next_id: Cell::new(1),
    })))?;
    Ok(desktop)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn preload_invokes_rust_on_the_pool_and_threads_send_events() -> Result<()> {
    let page = r#"<h1></h1><script type="preload">
            const {ipcRenderer,contextBridge} = __omapp;
            contextBridge.exposeInMainWorld('double', n => ipcRenderer.invoke('double', n));
            ipcRenderer.invoke('missing').catch(e => globalThis.missing = e.message);
            ipcRenderer.invoke('fails').catch(e => globalThis.failed = e.message);
            ipcRenderer.on('progress', (_event, value) => globalThis.progress = value);
            for (const name of ['send', 'sendSync']) try { ipcRenderer[name]('x'); } catch (error) { globalThis[name] = error.message; }
        </script><script type="module">
            double(21).then(n => document.querySelector('h1').textContent = String(n));
        </script>"#;
    let mut bundle = Bundle::default();
    bundle.files.insert("index.html".into(), page.into());
    let thread = std::thread::current().id();
    let mut handle = None;
    let mut desktop = Desktop::rust(bundle, |app| {
      app.handle("double", move |id, args| {
        ensure!(id == 1 && thread != std::thread::current().id());
        Ok((args[0].as_i64().unwrap() * 2).into())
      })?;
      app.handle("fails", |_, _| anyhow::bail!("It failed"))?;
      assert!(app.handle("double", |_, _| Ok(Value::Null)).is_err());
      handle = Some(app.app_handle());
      let window = BrowserWindow::new(app, WindowOptions::default())?;
      assert!(window.load_file("missing.html").is_err());
      window.load_file("index.html")
    })?;
    assert!(desktop.main.as_ref().unwrap().engine().is_none());
    desktop.pump(None, None)?;
    let handle = handle.unwrap();
    std::thread::spawn(move || {
      handle.send(1, "progress", json!({"done":7}));
      handle.send(9, "progress", Value::Null);
    })
    .join()
    .unwrap();
    let view = &desktop.views[&1];
    let page = view.renderer.clone().unwrap();
    let preload = view.preload.clone().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while page.eval("document.querySelector('h1').textContent", "test")? != "42"
      || preload.eval("typeof failed + typeof missing", "test")? != "stringstring"
      || preload.eval("typeof progress", "test")? != "object"
    {
      ensure!(std::time::Instant::now() < deadline, "No reply from Rust");
      std::thread::sleep(std::time::Duration::from_millis(1));
      desktop.pump(None, None)?;
      preload.tick_all()?;
      page.tick_all()?;
    }
    assert_eq!(
      page.eval("typeof process + ':' + typeof __omappNative", "test")?,
      "undefined:undefined"
    );
    assert!(preload.eval("missing", "test")?.contains("No Rust handler"));
    assert!(preload.eval("failed", "test")?.contains("It failed"));
    assert_eq!(preload.eval("progress.done", "test")?, "7");
    assert_eq!(
      preload.eval("send === sendSync && send", "test")?,
      "A Rust main answers only ipcRenderer.invoke()"
    );
    Ok(())
  }

  #[test]
  fn handlers_that_block_do_not_stop_other_handlers() -> Result<()> {
    let page = r#"<script type="preload">
            const {ipcRenderer} = __omapp;
            for (let i = 0; i < 5; i++) ipcRenderer.invoke('block').then(() => globalThis.released = (globalThis.released ?? 0) + 1);
            ipcRenderer.invoke('free').then(value => globalThis.free = value);
        </script>"#;
    let mut bundle = Bundle::default();
    bundle.files.insert("index.html".into(), page.into());
    let gate = Arc::new(std::sync::Barrier::new(6));
    let blocked = gate.clone();
    let mut desktop = Desktop::rust(bundle, |app| {
      app.handle("block", move |_, _| {
        blocked.wait();
        Ok(Value::Null)
      })?;
      app.handle("free", |_, _| Ok("done".into()))?;
      BrowserWindow::new(app, WindowOptions::default())?.load_file("index.html")
    })?;
    desktop.pump(None, None)?;
    let preload = desktop.views[&1].preload.clone().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut waited = false;
    while preload.eval("String(globalThis.released)", "test")? != "5" {
      ensure!(std::time::Instant::now() < deadline, "No reply from Rust");
      if !waited && preload.eval("String(globalThis.free)", "test")? == "done" {
        gate.wait();
        waited = true;
      }
      std::thread::sleep(std::time::Duration::from_millis(1));
      desktop.pump(None, None)?;
      preload.tick_all()?;
    }
    Ok(())
  }
}
