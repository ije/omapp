//! The Rust main of an omapp app.
//!
//! [`run`] starts the app and calls your setup function on the main thread. In it, register `invoke()` handlers,
//! set the application menu and open windows. Pages and preload scripts come from the bundle that `omapp run` or
//! `omapp build` makes. See `docs/RUST_APPS.md`.

use super::{Desktop, main::Main};
use crate::bundle::Bundle;
use crate::host::link::{Link, ToMain, ToPage};
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
  cell::Cell,
  collections::{BTreeSet, HashMap},
  rc::{Rc, Weak},
  sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
  },
};

/// The app on the main thread. Clones share the same app.
#[derive(Clone)]
pub struct App(Rc<State>);

struct State {
  main: Weak<Main>,
  link: Link,
  pages: BTreeSet<String>,
  next_id: Cell<u64>,
  name: String,
}

type Listener = Rc<dyn Fn(&WindowEvent)>;

// The Rust callbacks that main calls.
#[derive(Default)]
pub(crate) struct Hooks {
  menu: Option<Value>,
  ready: bool,
  clicks: HashMap<u64, Rc<dyn Fn()>>,
  listeners: HashMap<u64, Listener>,
  // The last frame and focus of each window.
  seen: HashMap<u64, ([f32; 4], bool)>,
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
    self.main()?.handle(channel, Arc::new(handler))
  }

  /// A handle that other threads can use to send events to pages and to quit.
  pub fn app_handle(&self) -> AppHandle {
    AppHandle(self.0.link.clone())
  }

  /// Sets the application menu. A Rust app has a standard menu (app, Edit and Window) until it sets one.
  ///
  /// Returns an error on Windows and Linux, which have no application menu.
  pub fn set_menu(&self, menu: Menu) -> Result<()> {
    ensure!(cfg!(target_os = "macos"), "Application menus need macOS");
    let mut template = Value::Array(menu.items);
    label_roles(&mut template, &self.0.name);
    let main = self.main()?;
    let mut hooks = main.rust.borrow_mut();
    hooks.clicks = menu.clicks.into_iter().collect();
    hooks.menu = Some(template.clone());
    if hooks.ready {
      drop(hooks);
      native("menu.set", template)?;
    }
    Ok(())
  }

  /// Quits the app.
  pub fn quit(&self) {
    self.app_handle().quit();
  }

  fn main(&self) -> Result<Rc<Main>> {
    self.0.main.upgrade().context("App has exited")
  }
}

/// A handle to the app that any thread can use.
#[derive(Clone)]
pub struct AppHandle(Link);

impl AppHandle {
  /// Sends an event to the preload script of `window`, which gets it with `ipcRenderer.on(channel, (event, payload)
  /// => ...)`. The payload goes to the page as JSON.
  pub fn send(&self, window: u64, channel: &str, payload: impl Serialize) -> Result<()> {
    let args = json!({ "p": [serde_json::to_value(payload)?] }).to_string();
    self.0.page(ToPage::Bridge(
      window,
      json!(["main", "event", 0, channel, args]).into(),
    ));
    Ok(())
  }

  /// Quits the app.
  pub fn quit(&self) {
    self.0.quit(0);
  }
}

/// The look of the title bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TitleBarStyle {
  /// The title bar of the system.
  #[default]
  Default,
  /// No title bar. The page fills the window, and macOS shows the window buttons over it.
  Hidden,
  /// Like `Hidden`, with the window buttons further in from the edge. macOS only.
  HiddenInset,
}

/// The options of a new [`BrowserWindow`]. Sizes and positions are in logical pixels, and sizes include the frame.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowOptions {
  /// The window title. Default: `"omapp"`.
  pub title: String,
  /// Default: 800.
  pub width: u32,
  /// Default: 600.
  pub height: u32,
  /// The left edge on the screen. The window is centered when `x` or `y` is `None`.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub x: Option<i32>,
  /// The top edge on the screen.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub y: Option<i32>,
  /// The smallest width that the user can resize to.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub min_width: Option<u32>,
  /// The smallest height that the user can resize to.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub min_height: Option<u32>,
  /// The largest width that the user can resize to.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub max_width: Option<u32>,
  /// The largest height that the user can resize to.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub max_height: Option<u32>,
  /// The user can resize the window. Default: `true`.
  pub resizable: bool,
  /// The window has a frame and a title bar. Default: `true`.
  pub frame: bool,
  /// Default: [`TitleBarStyle::Default`].
  pub title_bar_style: TitleBarStyle,
  /// The window has no background, so transparent parts of the page show what is behind it. Default: `false`.
  pub transparent: bool,
  /// The window stays above other windows. Default: `false`.
  pub always_on_top: bool,
  /// Show the window when it opens. Default: `true`. Call [`BrowserWindow::show`] to show it later.
  pub show: bool,
}

impl Default for WindowOptions {
  fn default() -> Self {
    Self {
      title: "omapp".into(),
      width: 800,
      height: 600,
      x: None,
      y: None,
      min_width: None,
      min_height: None,
      max_width: None,
      max_height: None,
      resizable: true,
      frame: true,
      title_bar_style: TitleBarStyle::Default,
      transparent: false,
      always_on_top: false,
      show: true,
    }
  }
}

/// A window that shows a bundled page. It lives on the main thread. The window stays open when this value drops.
pub struct BrowserWindow {
  app: App,
  /// The window ID, which handlers and [`AppHandle::send`] use.
  pub id: u64,
}

impl BrowserWindow {
  /// Opens a window. The native window appears after `new` returns, and calls before that apply when it is
  /// ready.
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

  /// Loads a bundled page, such as `"index.html"`.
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

  /// Calls `listener` with the events of this window. It replaces the listener of an earlier call.
  pub fn on_event(&self, listener: impl Fn(&WindowEvent) + 'static) -> Result<()> {
    let main = self.app.main()?;
    let mut hooks = main.rust.borrow_mut();
    hooks.listeners.insert(self.id, Rc::new(listener));
    Ok(())
  }

  /// Shows the window and focuses it.
  pub fn show(&self) {
    self.command(json!(["show", self.id]));
  }

  /// Hides the window.
  pub fn hide(&self) {
    self.command(json!(["hide", self.id]));
  }

  /// Closes the window at once, with no [`WindowEvent::CloseRequested`]. The app quits after its last window
  /// closes.
  pub fn close(&self) {
    self.command(json!(["close", self.id]));
  }

  /// Focuses the window.
  pub fn focus(&self) {
    self.command(json!(["focus", self.id]));
  }

  /// Sets the window title.
  pub fn set_title(&self, title: &str) {
    self.command(json!(["title", self.id, title]));
  }

  /// Sets the size of the window with its frame. The top left corner stays.
  pub fn set_size(&self, width: u32, height: u32) {
    self.command(json!([
      "bounds", self.id, null, null, width, height, null, true
    ]));
  }

  /// Moves the top left corner of the window. Linux ignores it.
  pub fn set_position(&self, x: i32, y: i32) {
    self.command(json!(["bounds", self.id, x, y, null, null, null, true]));
  }

  /// Moves the window to the center of its screen.
  pub fn center(&self) {
    self.command(json!(["center", self.id]));
  }

  /// Minimizes the window.
  pub fn minimize(&self) {
    self.command(json!(["minimize", self.id]));
  }

  /// Maximizes the window.
  pub fn maximize(&self) {
    self.command(json!(["maximize", self.id]));
  }

  /// Gives a maximized window its earlier size.
  pub fn unmaximize(&self) {
    self.command(json!(["unmaximize", self.id]));
  }

  /// Shows a minimized window again.
  pub fn restore(&self) {
    self.command(json!(["restore", self.id]));
  }

  /// Enters or leaves full screen.
  pub fn set_fullscreen(&self, on: bool) {
    self.command(json!(["fullscreen", self.id, on]));
  }

  /// Whether the window is on the screen. `false` before the native window is ready.
  pub fn is_visible(&self) -> bool {
    self.state(|state, _| state.visible)
  }

  /// Whether the window has the keyboard focus.
  pub fn is_focused(&self) -> bool {
    self.state(|_, focused| focused)
  }

  /// Whether the window is minimized.
  pub fn is_minimized(&self) -> bool {
    self.state(|state, _| state.minimized)
  }

  /// Whether the window is maximized.
  pub fn is_maximized(&self) -> bool {
    self.state(|state, _| state.maximized)
  }

  /// Whether the window is in full screen.
  pub fn is_fullscreen(&self) -> bool {
    self.state(|state, _| state.fullscreen)
  }

  fn command(&self, args: Value) {
    (self.app.0.link).main(ToMain::Native(json!({"op":"window","args":args})));
  }

  fn state(&self, read: impl Fn(&renderer::WindowState, bool) -> bool) -> bool {
    let state = self.app.main().ok().and_then(|main| main.state(self.id));
    state.is_some_and(|(state, focused)| read(&state, focused))
  }
}

/// An event of a [`BrowserWindow`].
#[derive(Debug)]
#[non_exhaustive]
pub enum WindowEvent {
  /// The user asked to close the window. It closes after the listener returns, unless the listener calls
  /// [`CloseRequest::prevent`].
  CloseRequested(CloseRequest),
  /// The window closed.
  Closed,
  /// The window got the focus.
  Focus,
  /// The window lost the focus.
  Blur,
  /// The size of the window with its frame changed.
  Resize {
    /// The new width.
    width: u32,
    /// The new height.
    height: u32,
  },
  /// The top left corner of the window moved.
  Move {
    /// The new left edge.
    x: i32,
    /// The new top edge.
    y: i32,
  },
}

/// Lets the listener of [`WindowEvent::CloseRequested`] keep the window open.
#[derive(Debug, Default)]
pub struct CloseRequest(Cell<bool>);

impl CloseRequest {
  /// Keeps the window open.
  pub fn prevent(&self) {
    self.0.set(true);
  }
}

static NEXT_CLICK: AtomicU64 = AtomicU64::new(1);

/// An application menu or a submenu, made with calls in a chain.
///
/// ```no_run
/// # use omapp_runtime::app::Menu;
/// let menu = Menu::new()
///   .submenu("App", Menu::new().role("about").separator().role("quit"))
///   .submenu("File", Menu::new().item("Open…", "CmdOrCtrl+O", || println!("open")));
/// ```
#[derive(Default)]
pub struct Menu {
  items: Vec<Value>,
  clicks: Vec<(u64, Rc<dyn Fn()>)>,
}

impl Menu {
  /// An empty menu.
  pub fn new() -> Self {
    Self::default()
  }

  /// Adds an item that calls `click` on the main thread. `accelerator` is a shortcut like `"CmdOrCtrl+O"`, or
  /// `""` for none.
  pub fn item(mut self, label: &str, accelerator: &str, click: impl Fn() + 'static) -> Self {
    let id = NEXT_CLICK.fetch_add(1, Ordering::Relaxed);
    let mut item = json!({"label": label, "type": "normal", "click": id});
    if !accelerator.is_empty() {
      item["accelerator"] = accelerator.into();
    }
    self.items.push(item);
    self.clicks.push((id, Rc::new(click)));
    self
  }

  /// Adds an item that the system runs, with its label and shortcut. Roles: `about`, `hide`, `hideothers`,
  /// `unhide`, `quit`, `undo`, `redo`, `cut`, `copy`, `paste`, `pasteandmatchstyle`, `delete`, `selectall`,
  /// `minimize`, `zoom`, `close`, `front`, `togglefullscreen`.
  pub fn role(mut self, role: &str) -> Self {
    self.items.push(json!({"role": role, "type": "normal"}));
    self
  }

  /// Adds a line between items.
  pub fn separator(mut self) -> Self {
    self.items.push(json!({"type": "separator"}));
    self
  }

  /// Adds a submenu. On macOS, the first submenu of the application menu is the app menu.
  pub fn submenu(mut self, label: &str, menu: Menu) -> Self {
    self
      .items
      .push(json!({"label": label, "type": "submenu", "submenu": menu.items}));
    self.clicks.extend(menu.clicks);
    self
  }
}

// Gives role items their system label and shortcut.
fn label_roles(items: &mut Value, name: &str) {
  for item in items.as_array_mut().into_iter().flatten() {
    if let Some(role) = item["role"].as_str() {
      let (label, accelerator) = match role {
        "about" => (format!("About {name}"), ""),
        "hide" => (format!("Hide {name}"), "Command+H"),
        "hideothers" => ("Hide Others".into(), "Command+Alt+H"),
        "unhide" => ("Show All".into(), ""),
        "quit" => (format!("Quit {name}"), "Command+Q"),
        "undo" => ("Undo".into(), ""),
        "redo" => ("Redo".into(), ""),
        "cut" => ("Cut".into(), ""),
        "copy" => ("Copy".into(), ""),
        "paste" => ("Paste".into(), ""),
        "pasteandmatchstyle" => ("Paste and Match Style".into(), ""),
        "delete" => ("Delete".into(), ""),
        "selectall" => ("Select All".into(), ""),
        "minimize" => ("Minimize".into(), "Command+M"),
        "zoom" => ("Zoom".into(), ""),
        "close" => ("Close Window".into(), "Command+W"),
        "front" => ("Bring All to Front".into(), ""),
        "togglefullscreen" => ("Toggle Full Screen".into(), "Control+Command+F"),
        role => (role.into(), ""),
      };
      item["label"] = label.into();
      if !accelerator.is_empty() {
        item["accelerator"] = accelerator.into();
      }
    }
    if let Some(submenu) = item.get_mut("submenu") {
      label_roles(submenu, name);
    }
  }
}

// Native calls run on the main thread, and wait for it on other threads.
fn native(operation: &str, arguments: Value) -> Result<Value> {
  renderer::sync_main(|| crate::native::native_call(operation, &arguments))
}

/// Native file and message dialogs. They block until the user closes them, and on another thread they wait for
/// the main thread. They return an error where the platform has no such dialog.
pub mod dialog {
  use super::*;
  use std::path::PathBuf;

  /// The options of [`open`] and [`save`].
  #[derive(Clone, Debug, Default, Serialize)]
  #[serde(rename_all = "camelCase")]
  pub struct FileOptions {
    /// The title of the dialog.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The folder or file that the dialog shows first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_path: Option<PathBuf>,
    /// The label of the confirm button.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub button_label: Option<String>,
    /// File types, as a name and extensions without a dot, like `("Images", vec!["png", "jpg"])`.
    #[serde(skip)]
    pub filters: Vec<(String, Vec<String>)>,
    /// [`open`] picks folders, not files.
    #[serde(skip)]
    pub directory: bool,
    /// [`open`] can pick more than one item.
    #[serde(skip)]
    pub multiple: bool,
  }

  fn file_arguments(options: &FileOptions) -> Result<Value> {
    let mut arguments = serde_json::to_value(options)?;
    let filters: Vec<_> = (options.filters.iter())
      .map(|(name, extensions)| json!({"name": name, "extensions": extensions}))
      .collect();
    arguments["filters"] = filters.into();
    let mut properties = vec![if options.directory {
      "openDirectory"
    } else {
      "openFile"
    }];
    if options.multiple {
      properties.push("multiSelections");
    }
    arguments["properties"] = properties.into();
    Ok(arguments)
  }

  /// Asks for files or folders to open. Returns no paths when the user cancels.
  pub fn open(options: &FileOptions) -> Result<Vec<PathBuf>> {
    let result = native("dialog.open", file_arguments(options)?)?;
    Ok(serde_json::from_value(result["filePaths"].clone()).unwrap_or_default())
  }

  /// Asks for a path to save to. Returns `None` when the user cancels.
  pub fn save(options: &FileOptions) -> Result<Option<PathBuf>> {
    let mut arguments = file_arguments(options)?;
    arguments
      .as_object_mut()
      .map(|arguments| arguments.remove("properties"));
    let result = native("dialog.save", arguments)?;
    Ok(result["filePath"].as_str().map(PathBuf::from))
  }

  /// The icon of a message dialog.
  #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
  #[serde(rename_all = "lowercase")]
  pub enum MessageKind {
    /// A message for information.
    #[default]
    Info,
    /// A warning.
    Warning,
    /// An error.
    Error,
  }

  /// The options of [`message`].
  #[derive(Clone, Debug, Default, Serialize)]
  #[serde(rename_all = "camelCase")]
  pub struct MessageOptions {
    /// The icon. Default: [`MessageKind::Info`].
    #[serde(rename = "type")]
    pub kind: MessageKind,
    /// The main text.
    pub message: String,
    /// More text below the message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Button labels. Default: one OK button.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<String>,
    /// The button that Return presses.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_id: Option<usize>,
    /// The button that Escape presses.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cancel_id: Option<usize>,
  }

  /// Shows a message and returns the index of the button that the user pressed.
  pub fn message(options: &MessageOptions) -> Result<usize> {
    let result = native("dialog.message", serde_json::to_value(options)?)?;
    Ok(result["response"].as_u64().unwrap_or(0) as usize)
  }
}

/// The text of the system clipboard. Windows has no support yet.
pub mod clipboard {
  use super::*;
  use base64::Engine;

  /// Reads the text of the clipboard, or an empty string.
  pub fn read_text() -> Result<String> {
    Ok(
      native("clipboard.readText", Value::Null)?
        .as_str()
        .unwrap_or_default()
        .to_owned(),
    )
  }

  /// Replaces the clipboard with `text`.
  pub fn write_text(text: &str) -> Result<()> {
    let data = base64::engine::general_purpose::STANDARD.encode(text);
    native("clipboard.write", json!({ "public.utf8-plain-text": data }))?;
    Ok(())
  }
}

/// Hands URLs to the system.
pub mod shell {
  use super::*;

  /// Opens `url` in the app of the system for its scheme, such as the web browser for `https:`. File and script
  /// URLs are not allowed.
  pub fn open_external(url: &str) -> Result<()> {
    if native("shell.openExternal", url.into())? == false {
      bail!("Could not open {url}");
    }
    Ok(())
  }
}

// Sets the stored menu when the native app is ready.
pub(crate) fn init_menu(main: &Main) {
  let menu = {
    let mut hooks = main.rust.borrow_mut();
    hooks.ready = true;
    hooks.menu.clone()
  };
  if let Some(menu) = menu
    && let Err(error) = native("menu.set", menu)
  {
    eprintln!("omapp: {error:#}");
  }
}

// Runs the menu items that the user chose.
pub(crate) fn poll(main: &Main) {
  if main.rust.borrow().clicks.is_empty() {
    return;
  }
  let events = match crate::native::native_call("poll", &Value::Null) {
    Ok(events) => events,
    Err(error) => return eprintln!("omapp: {error:#}"),
  };
  for event in events.as_array().into_iter().flatten() {
    let click = (event["type"] == "menu")
      .then(|| {
        main
          .rust
          .borrow()
          .clicks
          .get(&event["id"].as_u64()?)
          .cloned()
      })
      .flatten();
    if let Some(click) = click {
      click();
    }
  }
}

fn listener(main: &Main, id: u64) -> Option<Listener> {
  main.rust.borrow().listeners.get(&id).cloned()
}

// Turns a new native state into focus, size and position events.
pub(crate) fn changed(main: &Main, id: u64, state: &renderer::WindowState, focused: bool) {
  let frame = state.frame;
  let rect = [
    frame.origin.x,
    frame.origin.y,
    frame.size.width,
    frame.size.height,
  ]
  .map(|value| f32::from(value).round());
  let seen = main.rust.borrow_mut().seen.insert(id, (rect, focused));
  let Some(listener) = listener(main, id) else {
    return;
  };
  let (old, was) = seen.unwrap_or((rect, false));
  if was != focused {
    listener(&if focused {
      WindowEvent::Focus
    } else {
      WindowEvent::Blur
    });
  }
  if old[2..] != rect[2..] {
    listener(&WindowEvent::Resize {
      width: rect[2] as u32,
      height: rect[3] as u32,
    });
  }
  if old[..2] != rect[..2] {
    listener(&WindowEvent::Move {
      x: rect[0] as i32,
      y: rect[1] as i32,
    });
  }
}

// Whether the window can close.
pub(crate) fn close_requested(main: &Main, id: u64) -> bool {
  let Some(listener) = listener(main, id) else {
    return true;
  };
  let request = CloseRequest::default();
  let event = WindowEvent::CloseRequested(request);
  listener(&event);
  let WindowEvent::CloseRequested(request) = event else {
    unreachable!()
  };
  !request.0.get()
}

pub(crate) fn closed(main: &Main, id: u64) {
  let listener = {
    let mut hooks = main.rust.borrow_mut();
    hooks.seen.remove(&id);
    hooks.listeners.remove(&id)
  };
  if let Some(listener) = listener {
    listener(&WindowEvent::Closed);
  }
}

/// Starts the app, calls `setup` on the main thread, and runs until the app quits.
///
/// Start the app with `omapp run` or `omapp build`, which bundle its pages.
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
    let name = desktop.host.borrow().app.name.clone();
    let app = App(Rc::new(State {
      main: Rc::downgrade(main),
      link: desktop.link.clone(),
      pages,
      next_id: Cell::new(1),
      name: name.unwrap_or_else(|| "omapp".into()),
    }));
    setup(&app)?;
    if cfg!(target_os = "macos") && main.rust.borrow().menu.is_none() {
      app.set_menu(
        Menu::new()
          .submenu(
            &app.0.name,
            (Menu::new().role("about").separator().role("hide"))
              .role("hideothers")
              .role("unhide")
              .separator()
              .role("quit"),
          )
          .submenu(
            "Edit",
            (Menu::new()
              .role("undo")
              .role("redo")
              .separator()
              .role("cut"))
            .role("copy")
            .role("paste")
            .role("selectall"),
          )
          .submenu(
            "Window",
            Menu::new().role("minimize").role("zoom").role("close"),
          ),
      )?;
    }
    Ok(desktop)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use renderer::{Rect, point, px, size};
  use std::cell::RefCell;

  #[test]
  fn window_options_use_the_option_names_of_browser_window() {
    let options = WindowOptions {
      x: Some(10),
      min_width: Some(300),
      title_bar_style: TitleBarStyle::HiddenInset,
      ..Default::default()
    };
    let options = serde_json::to_value(options).unwrap();
    assert_eq!(
      options,
      json!({"title":"omapp","width":800,"height":600,"x":10,"minWidth":300,"resizable":true,"frame":true,
        "titleBarStyle":"hiddenInset","transparent":false,"alwaysOnTop":false,"show":true})
    );
    crate::host::window::route(&json!(["create", 1, options])).unwrap();
    let message = dialog::MessageOptions {
      kind: dialog::MessageKind::Warning,
      message: "Sure?".into(),
      buttons: vec!["Yes".into(), "No".into()],
      cancel_id: Some(1),
      ..Default::default()
    };
    assert_eq!(
      serde_json::to_value(message).unwrap(),
      json!({"type":"warning","message":"Sure?","buttons":["Yes","No"],"cancelId":1})
    );
  }

  #[test]
  fn window_methods_send_native_commands_and_window_events_reach_the_listener() -> Result<()> {
    let mut bundle = Bundle::default();
    bundle.files.insert("index.html".into(), "<p>".into());
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = events.clone();
    let mut window = None;
    let mut desktop = Desktop::rust(bundle, |app| {
      let opened = BrowserWindow::new(app, WindowOptions::default())?;
      opened.on_event(move |event| {
        if let WindowEvent::CloseRequested(request) = event {
          request.prevent();
        }
        seen.borrow_mut().push(format!("{event:?}"));
      })?;
      opened.load_file("index.html")?;
      window = Some(opened);
      Ok(())
    })?;
    let window = window.unwrap();
    window.set_title("Notes");
    window.set_size(640, 480);
    window.set_position(5, 6);
    window.maximize();
    window.set_fullscreen(true);
    window.hide();
    assert_eq!(
      desktop.link.native_commands(),
      [
        json!(["title", 1, "Notes"]),
        json!(["bounds", 1, null, null, 640, 480, null, true]),
        json!(["bounds", 1, 5, 6, null, null, null, true]),
        json!(["maximize", 1]),
        json!(["fullscreen", 1, true]),
        json!(["hide", 1]),
      ]
    );
    assert!(!window.is_visible() && !window.is_focused());
    let main = desktop.main.clone().unwrap();
    let mut state = renderer::WindowState {
      frame: Rect::new(point(px(10.), px(20.)), size(px(800.), px(600.))),
      ..Default::default()
    };
    changed(&main, 1, &state, false);
    changed(&main, 1, &state, true);
    state.frame.size.width = px(900.);
    changed(&main, 1, &state, true);
    state.frame.origin.x = px(30.);
    changed(&main, 1, &state, false);
    assert!(!close_requested(&main, 1));
    assert!(close_requested(&main, 2));
    window.close();
    desktop.pump(None, None)?;
    assert_eq!(
      events.borrow().join(", "),
      "Focus, Resize { width: 900, height: 600 }, Blur, Move { x: 30, y: 20 }, \
       CloseRequested(CloseRequest(Cell { value: true })), Closed"
    );
    assert!(main.rust.borrow().listeners.is_empty() && desktop.link.quitting());
    Ok(())
  }

  #[test]
  fn menus_label_their_roles_and_keep_their_clicks() -> Result<()> {
    let clicked = Rc::new(Cell::new(0));
    let count = clicked.clone();
    let menu = Menu::new()
      .submenu("App", Menu::new().role("about").separator().role("quit"))
      .submenu(
        "File",
        Menu::new().item("Open", "CmdOrCtrl+O", move || count.set(count.get() + 1)),
      );
    let id = menu.clicks[0].0;
    let items = Value::Array(menu.items.clone());
    let mut template = items.clone();
    label_roles(&mut template, "Notes");
    assert_eq!(
      template,
      json!([
        {"label":"App","type":"submenu","submenu":[
          {"role":"about","type":"normal","label":"About Notes"},
          {"type":"separator"},
          {"role":"quit","type":"normal","label":"Quit Notes","accelerator":"Command+Q"},
        ]},
        {"label":"File","type":"submenu","submenu":[
          {"label":"Open","type":"normal","click":id,"accelerator":"CmdOrCtrl+O"},
        ]},
      ])
    );
    let mut name = String::new();
    let desktop = Desktop::rust(Bundle::default(), |app| {
      name.clone_from(&app.0.name);
      assert_eq!(app.set_menu(menu).is_ok(), cfg!(target_os = "macos"));
      Ok(())
    })?;
    let hooks = desktop.main.as_ref().unwrap().rust.borrow();
    if cfg!(target_os = "macos") {
      let mut template = items;
      label_roles(&mut template, &name);
      assert_eq!(hooks.menu.as_ref(), Some(&template));
      hooks.clicks[&id]();
      assert_eq!(clicked.get(), 1);
      // An app without a menu gets the standard one.
      let desktop = Desktop::rust(Bundle::default(), |_| Ok(()))?;
      let hooks = desktop.main.as_ref().unwrap().rust.borrow();
      assert_eq!(
        hooks.menu.as_ref().unwrap()[0]["submenu"][6]["label"],
        format!("Quit {name}").as_str()
      );
    }
    Ok(())
  }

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
      #[derive(Serialize)]
      struct Progress {
        done: u32,
      }
      handle.send(1, "progress", Progress { done: 7 }).unwrap();
      handle.send(9, "progress", Value::Null).unwrap();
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
