//! The Rust main of an omapp app.
//!
//! [`run`] starts the app and calls your setup function on the main thread. In it, register `invoke()` handlers,
//! set the application menu and open windows. Pages and preload scripts come from the bundle that `omapp dev`, `omapp run` or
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
  path::PathBuf,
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

type Callback<E> = Rc<dyn Fn(&E)>;
type Listener = Callback<WindowEvent>;
type Click = Rc<dyn Fn()>;
type Clicks = HashMap<u64, Click>;
type MessageListener = Rc<dyn Fn(u64, Vec<Value>)>;

// The Rust callbacks that main calls.
#[derive(Default)]
pub(crate) struct Hooks {
  menu: Option<Value>,
  ready: bool,
  // Native calls that wait for the native app on macOS.
  waiting: Vec<(&'static str, Value)>,
  // The menu clicks of each owner: 0 for the application menu, else a tray ID.
  clicks: HashMap<u64, Clicks>,
  listeners: HashMap<u64, Listener>,
  // The last frame and focus of each window.
  seen: HashMap<u64, ([f32; 4], bool)>,
  messages: HashMap<String, MessageListener>,
  // The parent of each child window.
  parents: HashMap<u64, u64>,
  trays: HashMap<u64, Callback<TrayEvent>>,
  shortcuts: HashMap<String, (u64, Click)>,
  notifications: HashMap<String, Callback<NotificationEvent>>,
}

impl Hooks {
  pub(crate) fn message_listener(&self, channel: &str) -> Option<MessageListener> {
    self.messages.get(channel).cloned()
  }

  fn idle(&self) -> bool {
    self.clicks.values().all(HashMap::is_empty)
      && self.trays.is_empty()
      && self.shortcuts.is_empty()
      && self.notifications.is_empty()
  }
}

impl App {
  /// Answers `ipcRenderer.invoke(channel, ...args)` of preload scripts. The handler gets the window ID and the
  /// arguments, and its value or error settles the promise of the page. It also answers
  /// `ipcRenderer.sendSync(channel, ...args)`, which waits for the value or throws the error.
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

  /// Listens to `ipcRenderer.send(channel, ...args)` of preload scripts. The listener runs on the main thread and
  /// gets the window ID and the arguments. It replaces the listener of an earlier call.
  pub fn on(&self, channel: &str, listener: impl Fn(u64, Vec<Value>) + 'static) -> Result<()> {
    let main = self.main()?;
    let mut hooks = main.rust.borrow_mut();
    hooks.messages.insert(channel.to_owned(), Rc::new(listener));
    Ok(())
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
    hooks.clicks.insert(0, menu.clicks.into_iter().collect());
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

  // A native call on macOS waits for the native app, and then gives no value.
  fn native(&self, operation: &'static str, arguments: Value) -> Result<Value> {
    let main = self.main()?;
    let mut hooks = main.rust.borrow_mut();
    if cfg!(target_os = "macos") && !hooks.ready {
      hooks.waiting.push((operation, arguments));
      return Ok(Value::Null);
    }
    drop(hooks);
    native(operation, arguments)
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
  /// The [`BrowserWindow::id`] of the parent window. A child window stays above its parent and closes with it.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub parent: Option<u64>,
  /// With a `parent`, the window is a sheet of the parent on macOS. Windows and Linux show it as a child window.
  /// Default: `false`.
  pub modal: bool,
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
      parent: None,
      modal: false,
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
    if let Some(parent) = options.parent {
      ensure!(parent < id, "Unknown parent window {parent}");
      app.main()?.rust.borrow_mut().parents.insert(id, parent);
    }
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
      json!({"op":"window","args":["loadFile", self.id, format!("app:///{path}")]}),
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

// The IDs of menu items, trays, shortcuts and notifications.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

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
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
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

// The answers that the devtools `dialog` tool queued, and the dialogs that showed since its last call.
type Stub = (std::collections::VecDeque<Value>, Vec<Value>);
static STUB: std::sync::Mutex<Option<Stub>> = std::sync::Mutex::new(None);

// Native calls run on the main thread, and wait for it on other threads.
fn native(operation: &str, arguments: Value) -> Result<Value> {
  if operation.starts_with("dialog.") {
    let mut stub = STUB
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((answers, shown)) = stub.as_mut() {
      let answer = answers.pop_front().unwrap_or(json!({"canceled": true}));
      let canceled = answer["canceled"] == true;
      shown.push(json!({"dialog": operation, "title": arguments["title"], "message": arguments["message"], "answer": answer}));
      let buttons = arguments["buttons"].as_array().into_iter().flatten();
      let cancel = (arguments["cancelId"].as_u64())
        .or_else(|| {
          (buttons.clone())
            .position(|label| {
              matches!(
                label.as_str().map(str::to_lowercase).as_deref(),
                Some("cancel" | "no")
              )
            })
            .map(|at| at as u64)
        })
        .unwrap_or(0);
      return Ok(match operation {
        "dialog.open" => {
          json!({"filePaths": if canceled { Value::Null } else { answer["paths"].clone() }})
        }
        "dialog.save" => {
          json!({"filePath": if canceled { Value::Null } else { answer["path"].clone() }})
        }
        _ => {
          json!({"response": if canceled { cancel } else { answer["response"].as_u64().unwrap_or(0) }})
        }
      });
    }
  }
  renderer::sync_main(|| crate::native::native_call(operation, &arguments))
}

// The devtools `dialog` tool for a Rust main: queues `answers`, or with `off` shows real dialogs again.
pub(crate) fn stub_dialogs(arguments: &Value) -> Value {
  let mut stub = STUB
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  if arguments["off"] == true {
    let shown = stub.take().map(|(_, shown)| shown).unwrap_or_default();
    return json!({"queued": 0, "shown": shown});
  }
  let (answers, shown) = stub.get_or_insert_default();
  answers.extend(
    arguments["answers"]
      .as_array()
      .into_iter()
      .flatten()
      .cloned(),
  );
  json!({"queued": answers.len(), "shown": std::mem::take(shown)})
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

/// The text of the system clipboard.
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

/// An icon in the menu bar of macOS, the notification area of Windows or the tray host of a Linux desktop.
/// The icon stays when this value drops: call [`Tray::destroy`] to remove it.
#[derive(Clone)]
pub struct Tray {
  app: App,
  id: u64,
}

impl Tray {
  /// Adds an icon from the bytes of an image file, like `include_bytes!("icon.png")`. The icon gets the height of
  /// the menu bar. A `template` image has black and clear pixels, and macOS colors it for the light or dark menu
  /// bar.
  pub fn new(app: &App, image: &[u8], template: bool) -> Result<Self> {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    app.native(
      "tray.create",
      json!({"id": id, "image": data_url(image, template)}),
    )?;
    Ok(Self {
      app: app.clone(),
      id,
    })
  }

  fn call(&self, operation: &'static str, mut arguments: Value) -> Result<Value> {
    arguments["id"] = self.id.into();
    self.app.native(operation, arguments)
  }

  /// Sets the image of the icon, as [`Tray::new`] takes it.
  pub fn set_image(&self, image: &[u8], template: bool) -> Result<()> {
    self.call("tray.image", json!({"image": data_url(image, template)}))?;
    Ok(())
  }

  /// Sets the text that shows when the pointer stays on the icon.
  pub fn set_tool_tip(&self, text: &str) -> Result<()> {
    self.call("tray.toolTip", json!({ "text": text }))?;
    Ok(())
  }

  /// Sets the text next to the icon.
  pub fn set_title(&self, title: &str) -> Result<()> {
    self.call("tray.title", json!({ "text": title }))?;
    Ok(())
  }

  /// Sets the menu that opens when the user clicks the icon, or removes it with `None`.
  pub fn set_context_menu(&self, menu: Option<Menu>) -> Result<()> {
    let (mut template, clicks) = match menu {
      Some(menu) => (Value::Array(menu.items), menu.clicks.into_iter().collect()),
      None => (Value::Null, HashMap::new()),
    };
    label_roles(&mut template, &self.app.0.name);
    self.call("tray.menu", json!({ "template": template }))?;
    self
      .app
      .main()?
      .rust
      .borrow_mut()
      .clicks
      .insert(self.id, clicks);
    Ok(())
  }

  /// The position and size of the icon on the screen, to show a window next to it.
  pub fn bounds(&self) -> Result<Rectangle> {
    let bounds = self.call("tray.bounds", json!({}))?;
    let number = |name: &str| bounds[name].as_f64().context("The tray is not ready");
    Ok(Rectangle {
      x: number("x")?.round() as i32,
      y: number("y")?.round() as i32,
      width: number("width")?.round() as u32,
      height: number("height")?.round() as u32,
    })
  }

  /// Calls `listener` with the events of the icon. It replaces the listener of an earlier call.
  pub fn on_event(&self, listener: impl Fn(&TrayEvent) + 'static) -> Result<()> {
    let main = self.app.main()?;
    main
      .rust
      .borrow_mut()
      .trays
      .insert(self.id, Rc::new(listener));
    Ok(())
  }

  /// Removes the icon.
  pub fn destroy(&self) -> Result<()> {
    self.call("tray.destroy", json!({}))?;
    let main = self.app.main()?;
    let mut hooks = main.rust.borrow_mut();
    hooks.trays.remove(&self.id);
    hooks.clicks.remove(&self.id);
    Ok(())
  }
}

fn data_url(image: &[u8], template: bool) -> String {
  use base64::Engine;
  let kind = if template { "template;" } else { "" };
  let data = base64::engine::general_purpose::STANDARD.encode(image);
  format!("data:image/png;{kind}base64,{data}")
}

/// A rectangle on the screen, in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rectangle {
  /// The left edge.
  pub x: i32,
  /// The top edge.
  pub y: i32,
  /// The width.
  pub width: u32,
  /// The height.
  pub height: u32,
}

/// An event of a [`Tray`].
#[derive(Debug)]
#[non_exhaustive]
pub enum TrayEvent {
  /// The user clicked the icon. A click that opens the context menu also comes here.
  Click,
  /// The user clicked the icon two times.
  DoubleClick,
  /// The user clicked the icon with the right button.
  RightClick,
  /// The pointer went onto the icon.
  MouseEnter,
  /// The pointer left the icon.
  MouseLeave,
  /// The user dropped files on the icon.
  DropFiles(Vec<PathBuf>),
  /// The user dropped text on the icon.
  DropText(String),
}

/// The options of [`Notification::show`].
#[derive(Clone, Debug, Default, Serialize)]
pub struct NotificationOptions {
  /// The title.
  pub title: String,
  /// A line below the title. macOS only.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub subtitle: Option<String>,
  /// The text.
  pub body: String,
  /// Show the notification with no sound.
  pub silent: bool,
  /// The name of a system sound, like `"Glass"`. Default: the sound of the system.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub sound: Option<String>,
}

/// A system notification. macOS shows notifications only for an app that has a bundle ID, so `omapp run` gets
/// [`NotificationEvent::Failed`]; a built app has one. Windows and Linux have no support yet, and
/// [`Notification::show`] returns an error there.
pub struct Notification {
  app: App,
  /// The ID of the notification.
  pub id: String,
}

impl Notification {
  /// Shows a notification. The first time, macOS asks the user to allow notifications of the app.
  pub fn show(app: &App, options: &NotificationOptions) -> Result<Self> {
    let id = format!(
      "omapp-{}-{}",
      std::process::id(),
      NEXT_ID.fetch_add(1, Ordering::Relaxed)
    );
    let mut arguments = serde_json::to_value(options)?;
    arguments["id"] = id.as_str().into();
    app.native("notification.show", arguments)?;
    Ok(Self {
      app: app.clone(),
      id,
    })
  }

  /// Calls `listener` with the events of the notification. It replaces the listener of an earlier call.
  pub fn on_event(&self, listener: impl Fn(&NotificationEvent) + 'static) -> Result<()> {
    let main = self.app.main()?;
    let mut hooks = main.rust.borrow_mut();
    hooks
      .notifications
      .insert(self.id.clone(), Rc::new(listener));
    Ok(())
  }

  /// Removes the notification from the screen and the notification center.
  pub fn close(&self) -> Result<()> {
    self
      .app
      .native("notification.close", self.id.as_str().into())?;
    let main = self.app.main()?;
    main.rust.borrow_mut().notifications.remove(&self.id);
    Ok(())
  }
}

/// An event of a [`Notification`].
#[derive(Debug)]
#[non_exhaustive]
pub enum NotificationEvent {
  /// The system showed the notification.
  Show,
  /// The user clicked the notification.
  Click,
  /// The system did not show the notification, with the reason.
  Failed(String),
}

/// Keyboard shortcuts that work when the app does not have the focus. Linux has no support yet, and
/// [`register`](global_shortcut::register) returns an error there.
pub mod global_shortcut {
  use super::*;

  /// Calls `callback` on the main thread when the user presses `accelerator`, like `"CmdOrCtrl+Shift+K"`.
  ///
  /// Returns an error when the app or another app already uses the shortcut.
  pub fn register(app: &App, accelerator: &str, callback: impl Fn() + 'static) -> Result<()> {
    let main = app.main()?;
    ensure!(
      !main.rust.borrow().shortcuts.contains_key(accelerator),
      "The shortcut {accelerator} is already registered"
    );
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let arguments = json!({"id": id, "accelerator": accelerator});
    if app.native("shortcut.register", arguments)? == false {
      bail!("Cannot register the shortcut {accelerator}");
    }
    let mut hooks = main.rust.borrow_mut();
    hooks
      .shortcuts
      .insert(accelerator.into(), (id, Rc::new(callback)));
    Ok(())
  }

  /// Whether the app registered `accelerator`.
  pub fn is_registered(app: &App, accelerator: &str) -> bool {
    app
      .main()
      .is_ok_and(|main| main.rust.borrow().shortcuts.contains_key(accelerator))
  }

  /// Removes a shortcut.
  pub fn unregister(app: &App, accelerator: &str) -> Result<()> {
    let removed = app.main()?.rust.borrow_mut().shortcuts.remove(accelerator);
    if let Some((id, _)) = removed {
      app.native("shortcut.unregister", id.into())?;
    }
    Ok(())
  }

  /// Removes all shortcuts of the app.
  pub fn unregister_all(app: &App) -> Result<()> {
    let removed = std::mem::take(&mut app.main()?.rust.borrow_mut().shortcuts);
    for (id, _) in removed.into_values() {
      app.native("shortcut.unregister", id.into())?;
    }
    Ok(())
  }
}

// Sets the stored menu and runs the waiting native calls when the native app is ready.
pub(crate) fn init_menu(main: &Main) {
  let (menu, waiting) = {
    let mut hooks = main.rust.borrow_mut();
    hooks.ready = true;
    (hooks.menu.clone(), std::mem::take(&mut hooks.waiting))
  };
  let calls = menu
    .map(|menu| ("menu.set", menu))
    .into_iter()
    .chain(waiting);
  for (operation, arguments) in calls {
    if let Err(error) = native(operation, arguments) {
      eprintln!("omapp: {error:#}");
    }
  }
}

// Runs the menu clicks, shortcuts, and tray and notification events of the native app.
pub(crate) fn poll(main: &Main) {
  if main.rust.borrow().idle() {
    return;
  }
  match crate::native::native_call("poll", &Value::Null) {
    Ok(events) => dispatch(main, &events),
    Err(error) => eprintln!("omapp: {error:#}"),
  }
}

fn dispatch(main: &Main, events: &Value) {
  for event in events.as_array().into_iter().flatten() {
    let id = event["id"].as_u64();
    let hooks = main.rust.borrow();
    match event["type"].as_str() {
      Some("menu") => {
        let click = (hooks.clicks.values()).find_map(|clicks| clicks.get(&id?).cloned());
        drop(hooks);
        if let Some(click) = click {
          click();
        }
      }
      Some("shortcut") => {
        let callback = (hooks.shortcuts.values())
          .find(|(shortcut, _)| Some(*shortcut) == id)
          .map(|(_, callback)| callback.clone());
        drop(hooks);
        if let Some(callback) = callback {
          callback();
        }
      }
      Some("tray") if event["request"].is_null() => {
        let listener = id.and_then(|id| hooks.trays.get(&id).cloned());
        drop(hooks);
        let data = &event["data"];
        let event = match event["event"].as_str() {
          Some("click") => TrayEvent::Click,
          Some("double-click") => TrayEvent::DoubleClick,
          Some("right-click") => TrayEvent::RightClick,
          Some("mouse-enter") => TrayEvent::MouseEnter,
          Some("mouse-leave") => TrayEvent::MouseLeave,
          Some("drop-files") => {
            TrayEvent::DropFiles(serde_json::from_value(data.clone()).unwrap_or_default())
          }
          Some("drop-text") => TrayEvent::DropText(data.as_str().unwrap_or_default().into()),
          _ => continue,
        };
        if let Some(listener) = listener {
          listener(&event);
        }
      }
      Some("notification") => {
        drop(hooks);
        let key = event["id"].as_str().unwrap_or_default();
        let event = match event["event"].as_str() {
          Some("show") => NotificationEvent::Show,
          Some("click") => NotificationEvent::Click,
          Some("failed") => NotificationEvent::Failed(event["error"].as_str().unwrap_or("").into()),
          _ => continue,
        };
        let mut hooks = main.rust.borrow_mut();
        // A notification gives no events after a click or a failure.
        let listener = match event {
          NotificationEvent::Show => hooks.notifications.get(key).cloned(),
          _ => hooks.notifications.remove(key),
        };
        drop(hooks);
        if let Some(listener) = listener {
          listener(&event);
        }
      }
      _ => {}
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

// As in Electron, the children of a window close with it.
pub(crate) fn closed(main: &Main, id: u64) {
  let (listener, children) = {
    let mut hooks = main.rust.borrow_mut();
    hooks.seen.remove(&id);
    hooks.parents.remove(&id);
    let children: Vec<_> = (hooks.parents.iter())
      .filter(|&(_, &parent)| parent == id)
      .map(|(&child, _)| child)
      .collect();
    (hooks.listeners.remove(&id), children)
  };
  for child in children {
    main.native(json!({"op":"window","args":["close", child]}));
  }
  if let Some(listener) = listener {
    listener(&WindowEvent::Closed);
  }
}

/// Starts the app, calls `setup` on the main thread, and runs until the app quits.
///
/// Start the app with `omapp run`, `omapp dev` or `omapp build`, which bundle its pages.
pub fn run(setup: impl FnOnce(&App) -> Result<()>) -> Result<()> {
  let exe = std::env::current_exe()?.canonicalize()?;
  let dir = exe.parent().context("Missing executable directory")?;
  let resources = if dir.ends_with("Contents/MacOS") {
    dir.join("../Resources")
  } else {
    dir.to_owned()
  };
  let descriptor = std::env::var("OMAPP_RUST_BUNDLE_FD")
    .ok()
    .filter(|_| !resources.join("app.bundle").is_file());
  let (bundle, input) = if let Some(fd) = &descriptor {
    if let Some(path) = std::env::var_os("OMAPP_RUST_LIBRARIES") {
      crate::native::library::set_dev_path(path.into());
    }
    crate::bundle::from_descriptor(fd.parse()?)
      .context("Cannot read renderer bundle from the CLI")?
  } else {
    let bundle = crate::bundle::read(&resources)
      .context("Start this app with omapp run, omapp dev or omapp build")?;
    (bundle, None)
  };
  let dev = input.is_some();
  if descriptor.is_some() && std::env::var_os("OMAPP_RUST_HEADLESS").is_some() {
    super::set_headless();
  }
  let desktop = Desktop::rust(bundle, setup)?;
  if let Some(input) = input {
    desktop.reload_from(input);
  }
  let mcp = if dev {
    std::env::var("OMAPP_RUST_MCP_PORT")
      .ok()
      .map(|port| port.parse())
      .transpose()?
  } else {
    None
  };
  let perf_hub = dev && std::env::var_os("OMAPP_RUST_PERF_HUB").is_some();
  let code = desktop.run(perf_hub, mcp)?;
  if code != 0 {
    super::exit(code)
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
    let desktop = Self::prepare(bundle, true, false)?;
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
      parent: Some(1),
      modal: true,
      ..Default::default()
    };
    let options = serde_json::to_value(options).unwrap();
    assert_eq!(
      options,
      json!({"title":"omapp","width":800,"height":600,"x":10,"minWidth":300,"resizable":true,"frame":true,
        "titleBarStyle":"hiddenInset","transparent":false,"alwaysOnTop":false,"show":true,"parent":1,"modal":true})
    );
    crate::host::window::route(&json!(["create", 2, options])).unwrap();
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
      let parent = seen.clone();
      opened.on_event(move |event| {
        if let WindowEvent::CloseRequested(request) = event {
          request.prevent();
        }
        parent.borrow_mut().push(format!("{event:?}"));
      })?;
      opened.load_file("index.html")?;
      let options = WindowOptions {
        parent: Some(opened.id),
        modal: true,
        ..Default::default()
      };
      let child = BrowserWindow::new(app, options)?;
      let seen = seen.clone();
      child.on_event(move |event| seen.borrow_mut().push(format!("child {event:?}")))?;
      assert!(
        BrowserWindow::new(
          app,
          WindowOptions {
            parent: Some(5),
            ..Default::default()
          }
        )
        .is_err()
      );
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
        json!(["parent", 2, 1, true, true]),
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
    assert!(close_requested(&main, 3));
    window.close();
    desktop.pump(None, None)?;
    assert_eq!(
      events.borrow().join(", "),
      "Focus, Resize { width: 900, height: 600 }, Blur, Move { x: 30, y: 20 }, \
       CloseRequested(CloseRequest(Cell { value: true })), child Closed, Closed"
    );
    assert!(main.rust.borrow().listeners.is_empty() && main.rust.borrow().parents.is_empty());
    assert!(desktop.link.quitting());
    Ok(())
  }

  #[test]
  fn the_devtools_dialog_tool_answers_rust_dialogs() -> Result<()> {
    assert_eq!(
      stub_dialogs(
        &json!({"answers": [{"paths": ["/tmp/a.txt"]}, {"path": "/tmp/b.txt"}, {"canceled": true}]})
      ),
      json!({"queued": 3, "shown": []})
    );
    assert_eq!(
      dialog::open(&dialog::FileOptions::default())?,
      [PathBuf::from("/tmp/a.txt")]
    );
    let options = dialog::FileOptions {
      title: Some("Save".into()),
      ..Default::default()
    };
    assert_eq!(dialog::save(&options)?, Some(PathBuf::from("/tmp/b.txt")));
    let message = dialog::MessageOptions {
      message: "Sure?".into(),
      buttons: vec!["OK".into(), "Cancel".into()],
      ..Default::default()
    };
    assert_eq!(dialog::message(&message)?, 1);
    assert_eq!(dialog::message(&message)?, 1);
    let shown = stub_dialogs(&json!({"off": true}));
    assert_eq!(shown["queued"], 0);
    let names: Vec<_> = (shown["shown"].as_array().unwrap().iter())
      .map(|dialog| format!("{} {}", dialog["dialog"], dialog["title"]))
      .collect();
    assert_eq!(
      names,
      [
        r#""dialog.open" null"#,
        r#""dialog.save" "Save""#,
        r#""dialog.message" null"#,
        r#""dialog.message" null"#
      ]
    );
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
      hooks.clicks[&0][&id]();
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
  fn trays_shortcuts_and_notifications_wait_for_the_native_app_and_get_their_events() -> Result<()>
  {
    let events = Rc::new(RefCell::new(Vec::new()));
    let mut ids = (0, 0, String::new());
    let desktop = Desktop::rust(Bundle::default(), |app| {
      let tray = Tray::new(app, b"png", true);
      if cfg!(not(target_os = "macos")) {
        // A Windows tray needs the host window of a running app. A Linux tray lives on its own thread.
        assert_eq!(tray.is_err(), cfg!(windows));
        return Ok(());
      }
      let tray = tray?;
      let seen = events.clone();
      let menu = Menu::new()
        .item("Show", "", move || seen.borrow_mut().push("show".into()))
        .role("quit");
      tray.set_context_menu(Some(menu))?;
      let seen = events.clone();
      tray.on_event(move |event| seen.borrow_mut().push(format!("{event:?}")))?;
      assert!(tray.bounds().is_err());
      let seen = events.clone();
      global_shortcut::register(app, "CmdOrCtrl+K", move || {
        seen.borrow_mut().push("key".into())
      })?;
      assert!(global_shortcut::register(app, "CmdOrCtrl+K", || {}).is_err());
      assert!(global_shortcut::is_registered(app, "CmdOrCtrl+K"));
      let options = NotificationOptions {
        title: "Done".into(),
        ..Default::default()
      };
      let notification = Notification::show(app, &options)?;
      let seen = events.clone();
      notification.on_event(move |event| seen.borrow_mut().push(format!("{event:?}")))?;
      let main = app.main()?;
      let hooks = main.rust.borrow();
      ids = (
        tray.id,
        hooks.shortcuts["CmdOrCtrl+K"].0,
        notification.id.clone(),
      );
      let calls: Vec<_> = hooks
        .waiting
        .iter()
        .map(|(operation, _)| *operation)
        .collect();
      assert_eq!(
        calls,
        [
          "tray.create",
          "tray.menu",
          "tray.bounds",
          "shortcut.register",
          "notification.show"
        ]
      );
      assert_eq!(
        hooks.waiting[0].1["image"],
        "data:image/png;template;base64,cG5n"
      );
      assert_eq!(
        hooks.waiting[1].1["template"][1]["label"],
        format!("Quit {}", app.0.name)
      );
      Ok(())
    })?;
    if cfg!(not(target_os = "macos")) {
      return Ok(());
    }
    let main = desktop.main.as_ref().unwrap();
    let (tray, shortcut, notification) = ids;
    let click = main.rust.borrow().clicks[&tray].keys().copied().next();
    dispatch(
      main,
      &json!([
        {"type": "menu", "id": click},
        {"type": "tray", "id": tray, "event": "drop-files", "data": ["/a.txt"]},
        {"type": "tray", "id": tray, "event": "mouse-move"},
        {"type": "tray", "id": tray, "request": 4},
        {"type": "shortcut", "id": shortcut},
        {"type": "notification", "id": notification, "event": "show"},
        {"type": "notification", "id": notification, "event": "click"},
        {"type": "notification", "id": notification, "event": "click"},
      ]),
    );
    assert_eq!(
      events.borrow().join(", "),
      "show, DropFiles([\"/a.txt\"]), key, Show, Click"
    );
    assert!(main.rust.borrow().notifications.is_empty());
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
            ipcRenderer.send('log', 'one', { n: 2 });
            globalThis.sync = ipcRenderer.sendSync('double', 4);
            try { ipcRenderer.sendSync('fails'); } catch (error) { globalThis.syncError = error.message; }
        </script><script type="module">
            double(21).then(n => document.querySelector('h1').textContent = String(n));
        </script>"#;
    let mut bundle = Bundle::default();
    bundle.files.insert("index.html".into(), page.into());
    let thread = std::thread::current().id();
    let mut handle = None;
    let logs = Rc::new(RefCell::new(Vec::new()));
    let log = logs.clone();
    let mut desktop = Desktop::rust(bundle, |app| {
      app.on("log", move |window, args| {
        log.borrow_mut().push((window, args))
      })?;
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
    assert_eq!(preload.eval("sync", "test")?, "8");
    assert!(preload.eval("syncError", "test")?.contains("It failed"));
    assert_eq!(*logs.borrow(), [(1, vec![json!("one"), json!({"n": 2})])]);
    Ok(())
  }

  #[test]
  fn rust_windows_get_the_page_title_and_the_devtools_navigate_tool_loads_pages() -> Result<()> {
    let mut bundle = Bundle::default();
    bundle
      .files
      .insert("index.html".into(), "<title>One</title>".into());
    bundle
      .files
      .insert("two.html".into(), "<title>Two</title>".into());
    let mut desktop = Desktop::rust(bundle, |app| {
      BrowserWindow::new(app, WindowOptions::default())?.load_file("index.html")
    })?;
    desktop.pump(None, None)?;
    assert_eq!(desktop.views[&1].title.as_deref(), Some("One"));
    let loads = desktop.navigate(&json!({"window": 1, "url": "app:///two.html"}))?["loads"].clone();
    let state = |desktop: &mut Desktop| {
      desktop.pump(None, None)?;
      desktop.navigate(&json!({"window": 1, "since": loads}))
    };
    let state = state(&mut desktop)?;
    assert_eq!(state["loads"], loads.as_u64().unwrap() + 1);
    assert_eq!(state["url"], "app:///two.html");
    assert!(state["error"].is_null());
    // A frame can draw the page before the title is read.
    desktop.views.get_mut(&1).unwrap().title = None;
    desktop.views.get_mut(&1).unwrap().titled = 0;
    (desktop
      .host
      .borrow()
      .store
      .borrow_mut()
      .pages
      .get_mut(&1)
      .unwrap())
    .dirty = false;
    desktop.pump(None, None)?;
    assert_eq!(desktop.views[&1].title.as_deref(), Some("Two"));
    desktop.navigate(&json!({"window": 1, "url": "app:///gone.html"}))?;
    desktop.pump(None, None)?;
    let state = desktop.navigate(&json!({"window": 1, "since": 0}))?;
    assert!(
      state["error"]
        .as_str()
        .unwrap()
        .contains("ERR_FILE_NOT_FOUND")
    );
    assert_eq!(desktop.views[&1].title.as_deref(), Some("Two"));
    assert!(desktop.navigate(&json!({"window": 5})).is_err());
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
