use crate::{
  engine::LightJs,
  host::context::JsContext,
  host::{
    Host,
    link::{Link, PageQueue, ToMain, ToPage},
  },
  native::browser::Parent,
};
use anyhow::{Context, Result};
use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, WindowHandle};
use renderer::{Rect, WindowChange, WindowControl, WindowId, native::WindowEvent, point, px, size};
use serde_json::{Value, json};
use std::{
  cell::{Cell, RefCell},
  collections::{HashMap, VecDeque},
  rc::{Rc, Weak},
  sync::{Arc, Condvar, Mutex, PoisonError},
  time::{Duration, Instant},
};

type Job = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Pool {
  jobs: VecDeque<Job>,
  idle: usize,
  threads: usize,
}
type Spawner = Box<dyn Fn(u64, Arc<PageQueue>)>;
pub(crate) type Handler = Arc<dyn Fn(u64, Vec<Value>) -> Result<Value> + Send + Sync>;

#[derive(Clone, Copy)]
struct NativeHandle(RawWindowHandle);

impl HasWindowHandle for NativeHandle {
  fn window_handle(&self) -> std::result::Result<WindowHandle<'_>, HandleError> {
    // SAFETY: the page side reports a window's close before the view goes away.
    Ok(unsafe { WindowHandle::borrow_raw(self.0) })
  }
}

thread_local! { pub(super) static MAIN: RefCell<Weak<Main>> = RefCell::default(); }

fn receive_main() {
  if let Some(main) = MAIN.with_borrow(Weak::upgrade) {
    main.receive_with(true);
  }
}

pub(crate) fn drive_main() {
  if let Some(main) = MAIN.with_borrow(Weak::upgrade) {
    main.drive();
  }
}

// The native handle as Electron gives it: the `NSView` on macOS, the `HWND` on Windows and the X11 window on Linux.
// A new window opens on its own thread, so main runs the posted work of that open until the window is there.
pub(crate) fn window_handle(id: u64) -> Result<String> {
  let main = MAIN.with_borrow(Weak::upgrade).context("No main context")?;
  let deadline = Instant::now() + Duration::from_secs(5);
  loop {
    let windows = main.windows.borrow();
    if let Some((_, control)) = windows.get(&id).and_then(|window| window.native.as_ref()) {
      let pointer = match control.raw_window_handle()? {
        RawWindowHandle::AppKit(handle) => handle.ns_view.as_ptr() as u64,
        RawWindowHandle::Win32(handle) => handle.hwnd.get() as u64,
        RawWindowHandle::Xcb(handle) => handle.window.get() as u64,
        #[cfg(target_os = "linux")]
        RawWindowHandle::Xlib(handle) => handle.window,
        RawWindowHandle::Wayland(handle) => handle.surface.as_ptr() as u64,
        _ => 0,
      };
      return Ok(pointer.to_string());
    }
    anyhow::ensure!(
      (windows.contains_key(&id) || main.link.spawning(id)) && Instant::now() < deadline,
      "The window has no native handle"
    );
    drop(windows);
    renderer::run_main_task(Duration::from_millis(5));
    main.receive_with(false);
  }
}

pub(crate) fn state_json(state: &renderer::WindowState, focused: bool) -> Value {
  let rect = |bounds: Rect<renderer::Pixels>| {
    [
      bounds.origin.x,
      bounds.origin.y,
      bounds.size.width,
      bounds.size.height,
    ]
    .map(|value| f32::from(value).round())
  };
  json!({"frame":rect(state.frame),"content":rect(state.content),"minimized":state.minimized,"maximized":state.maximized,"fullscreen":state.fullscreen,"visible":state.visible,"focused":focused,"resizing":state.resizing})
}

#[derive(Default)]
struct Window {
  native: Option<(WindowId, WindowControl)>,
  #[cfg(target_os = "linux")]
  accessibility: Option<RefCell<accesskit_unix::Adapter>>,
  input: bool,
  frames: bool,
  // The last `setBounds()` that the native window applied.
  sized: u64,
  // Main code showed the window of a headless app.
  shown: bool,
}

impl Window {
  // The window of a headless app stays hidden. Main code sees it as shown and focused once it showed the window.
  fn seen(&self, state: &mut renderer::WindowState, focused: &mut bool) {
    if super::headless() {
      (state.visible, *focused) = (self.shown, self.shown);
    }
  }
}

#[cfg(target_os = "linux")]
pub(super) fn update_accessibility(id: u64, update: accesskit::TreeUpdate) {
  if let Some(main) = MAIN.with_borrow(Weak::upgrade)
    && let Some(window) = main.windows.borrow().get(&id)
    && let Some(adapter) = &window.accessibility
  {
    adapter.borrow_mut().update_if_active(|| update);
  }
}

pub(crate) struct Main {
  pub(super) engine: Option<JsContext>,
  host: Rc<RefCell<Host>>,
  handlers: RefCell<HashMap<String, Handler>>,
  api: Rc<LightJs>,
  pub(super) link: Link,
  pool: Arc<(Mutex<Pool>, Condvar)>,
  windows: RefCell<HashMap<u64, Window>>,
  spawner: RefCell<Option<Spawner>>,
  waiting: RefCell<Vec<Value>>,
  changed: RefCell<Vec<u64>>,
  wake: Cell<Option<Instant>>,
  driving: Cell<bool>,
  ended: Cell<bool>,
  shrink: Cell<Option<Instant>>,
  pub(crate) rust: RefCell<super::app::Hooks>,
}

impl Main {
  pub(crate) fn new(
    engine: Option<JsContext>,
    host: Rc<RefCell<Host>>,
    link: Link,
    api: Rc<LightJs>,
  ) -> Rc<Self> {
    let main = Rc::new(Self {
      engine,
      host,
      handlers: RefCell::default(),
      api,
      link,
      pool: Arc::default(),
      windows: RefCell::default(),
      spawner: RefCell::default(),
      waiting: RefCell::default(),
      changed: RefCell::default(),
      wake: Cell::new(None),
      driving: Cell::new(false),
      ended: Cell::new(false),
      shrink: Cell::new(None),
      rust: RefCell::default(),
    });
    MAIN.set(Rc::downgrade(&main));
    crate::host::link::set_receive_main(receive_main);
    main
  }

  pub(crate) fn handle(&self, channel: &str, handler: Handler) -> Result<()> {
    let mut handlers = self.handlers.borrow_mut();
    anyhow::ensure!(
      !handlers.contains_key(channel),
      "Duplicate Rust handler {channel:?}"
    );
    handlers.insert(channel.to_owned(), handler);
    Ok(())
  }

  pub(crate) fn state(&self, id: u64) -> Option<(renderer::WindowState, bool)> {
    let windows = self.windows.borrow();
    let window = windows.get(&id)?;
    let (_, control) = window.native.as_ref()?;
    let (mut state, mut focused) = (control.state()?, control.is_active());
    window.seen(&mut state, &mut focused);
    Some((state, focused))
  }

  // Starts each window on a page thread of its own.
  pub(crate) fn thread_per_window(&self, spawner: Spawner) {
    self.link.set_per_window();
    *self.spawner.borrow_mut() = Some(spawner);
  }

  // As in Electron, `will-finish-launching` runs with its microtasks first, then the files and URLs of the launch
  // open, then `ready` comes.
  pub(crate) fn ready(&self, launch: impl FnOnce()) -> Result<()> {
    if self.engine.is_some() {
      self.eval("__omappEvent('will-finish-launching')", "omapp:ready")?;
    }
    launch();
    if self.engine.is_some() {
      self.eval("__omappEvent('ready')", "omapp:ready")?;
    }
    Ok(())
  }

  // Runs the due timers and tasks of the main script, for a check without windows.
  pub(crate) fn tick(&self) -> Result<()> {
    if let Some(engine) = &self.engine {
      engine.tick_all()?;
    }
    Ok(())
  }

  pub(crate) fn pending(&self) -> Result<bool> {
    Ok(match &self.engine {
      Some(engine) => engine.eval("__omappPending()", "omapp:startup")? == "true",
      None => false,
    })
  }

  // An app event, like `activate` or `open-url`.
  pub(crate) fn event(&self, name: &str, data: Value, url: &'static str) {
    self.link.event(name, 0, Some(data), url);
  }

  // Asks the main script with `before-quit`, which can prevent it.
  pub(crate) fn should_quit(self: &Rc<Self>) -> bool {
    if self.engine.is_none() || self.link.quitting() {
      return true;
    }
    match self.eval("__omappEvent('before-quit')", "omapp:quit") {
      Err(error) => {
        eprintln!("omapp: {error}");
        true
      }
      Ok(_) => {
        self.drive();
        self.link.quitting()
      }
    }
  }

  // Starts the command that `app.relaunch()` asked for, after this process ends.
  pub(crate) fn relaunch(&self) {
    if let Ok(host) = self.host.try_borrow()
      && let Some(command) = &host.relaunch
    {
      // Without the setting, this executable starts once more to set it. Only the new process gets it.
      #[cfg(target_os = "macos")]
      let setting = if std::env::current_exe()
        .is_ok_and(|exe| (command.first()).is_some_and(|first| exe.as_os_str() == first.as_str()))
      {
        "MallocSpaceEfficient=1 "
      } else {
        ""
      };
      #[cfg(all(unix, not(target_os = "macos")))]
      let setting = "";
      #[cfg(unix)]
      let _ = std::os::unix::process::CommandExt::process_group(
        std::process::Command::new("/bin/sh")
          .args([
            "-c",
            &format!(r#"while kill -0 "$0" 2>/dev/null; do sleep 0.1; done; {setting}exec "$@""#),
            &std::process::id().to_string(),
          ])
          .args(command),
        0,
      )
      .stdin(std::process::Stdio::null())
      .spawn();
      #[cfg(not(unix))]
      let _ = std::process::Command::new(&command[0])
        .args(&command[1..])
        .spawn();
    }
  }

  #[cfg(test)]
  pub(super) fn engine(&self) -> Option<&JsContext> {
    self.engine.as_ref()
  }

  pub(crate) fn first_window(&self) -> Option<u64> {
    self.windows.borrow().keys().min().copied()
  }

  pub(crate) fn receive(&self) {
    self.receive_with(!self.driving.get());
  }

  // Nested AppKit loops must defer script messages until the outer script returns. Other messages can run.
  pub(crate) fn receive_with(&self, scripts: bool) -> bool {
    let mut messages = self.link.take_main();
    let busy = !messages.is_empty();
    // Spawns go first, so a message before one in the batch can already reach its window.
    messages.retain(|message| {
      let ToMain::Spawn(id) = message else {
        return true;
      };
      self.windows.borrow_mut().entry(*id).or_default();
      if let (Some(spawner), Some(queue)) = (&*self.spawner.borrow(), self.link.queue_of(*id)) {
        spawner(*id, queue);
      }
      false
    });
    let mut later = VecDeque::new();
    for message in messages {
      let sender = match &message {
        ToMain::Bridge(message) | ToMain::Sync(message, _) => {
          match message.value[0].as_str().map(str::parse) {
            Some(Ok(crate::engine::Role::Preload(id))) => Some(id),
            _ => None,
          }
        }
        ToMain::Open(id, ..) => Some(*id),
        _ => None,
      };
      if sender.is_some_and(|id| !self.windows.borrow().contains_key(&id)) {
        continue;
      }
      if !scripts
        && self.engine.is_some()
        && matches!(
          message,
          ToMain::Event(..)
            | ToMain::Bridge(_)
            | ToMain::Sync(..)
            | ToMain::Open(..)
            | ToMain::Navigate(..)
        )
      {
        later.push_back(message);
        continue;
      }
      match (message, &self.engine) {
        (ToMain::Event(function, args, url), Some(engine)) => {
          let args: Vec<&str> = args.iter().map(String::as_str).collect();
          if let Err(error) = engine.call_logged(function, &args, url) {
            eprintln!("omapp: {error}");
          }
        }
        (ToMain::Bridge(message), Some(engine)) => {
          if let Err(error) = engine.deliver("__omappBridgeDeliver", message) {
            eprintln!("omapp: {error:#}");
          }
        }
        (ToMain::Bridge(message), None) => self.invoke(message.value, None),
        (ToMain::Sync(message, answer), None) => self.invoke(message.value, Some(answer)),
        (ToMain::Sync(message, answer), Some(engine)) => {
          let _ = answer.send(engine.receive(message));
        }
        (ToMain::Open(id, args, answer), Some(engine)) => {
          let result = engine
            .call("__omappWindowOpen", &[&id.to_string(), &args.to_string()])
            .and_then(|text| Ok(serde_json::from_str::<Value>(&text)?.into()));
          let _ = answer.send(result);
        }
        (ToMain::Window(id, window, control), _) => {
          // A window that closed on its way here must not stay retained.
          if let Some(entry) = self.windows.borrow_mut().get_mut(&id) {
            #[cfg(target_os = "linux")]
            {
              let x11 = match control.raw_window_handle() {
                Ok(RawWindowHandle::Xcb(handle)) => Some(handle.window.get()),
                _ => None,
              };
              crate::native::linux::parent(id, Some((x11, control.clone())));
              let handler = super::accessibility::kit::Handler {
                window: id,
                link: self.link.clone(),
              };
              entry.accessibility = Some(RefCell::new(accesskit_unix::Adapter::new(
                handler.clone(),
                handler.clone(),
                handler,
              )));
            }
            entry.native = Some((window, control));
            let mut changed = self.changed.borrow_mut();
            if !changed.contains(&id) {
              changed.push(id);
            }
          }
          let waiting = std::mem::take(&mut *self.waiting.borrow_mut());
          for command in waiting {
            self.native(command);
          }
        }
        (ToMain::Native(command), _) => self.native(command),
        (ToMain::Navigate(id, data), Some(engine)) => {
          let args = [&id.to_string(), &data.to_string()];
          if let Err(error) = engine.call_logged(
            "__omappEvent",
            &["\"navigate\"", args[0], args[1]],
            "omapp:navigate",
          ) {
            eprintln!("omapp: {error}");
          }
        }
        (ToMain::Event("__omappInitMenu", ..), None) => super::app::init_menu(self),
        (ToMain::Navigate(..), None) => {}
        (ToMain::Event(..) | ToMain::Open(..), None) | (ToMain::Spawn(_), _) => {}
      }
    }
    if !later.is_empty() {
      self.link.defer_main(later);
    }
    // A nested loop can run this inside a host call of the main script, so attaches wait for that call.
    if let Ok(mut host) = self.host.try_borrow_mut() {
      host.browsers.attach_pending(|parent| {
        let windows = self.windows.borrow();
        match windows
          .get(&parent)
          .and_then(|window| window.native.as_ref())
        {
          Some((_, control)) => match control.raw_window_handle() {
            Ok(window) => {
              #[cfg(target_os = "linux")]
              let scale = control.scale_factor() as f64;
              #[cfg(not(target_os = "linux"))]
              let scale = 1.;
              Parent::Ready(NativeHandle(window), scale)
            }
            Err(_) => Parent::Waiting,
          },
          None if windows.contains_key(&parent) || self.link.spawning(parent) => Parent::Waiting,
          // The parent closed, so the attach would wait forever.
          None => Parent::Gone,
        }
      });
    }
    if !scripts {
      return busy;
    }
    let changed = std::mem::take(&mut *self.changed.borrow_mut());
    for id in changed {
      let state = self.windows.borrow().get(&id).and_then(|window| {
        let (_, control) = window.native.as_ref()?;
        let mut state = control.state();
        let mut focused = control.is_active();
        if let Some(state) = &mut state {
          window.seen(state, &mut focused);
        }
        #[cfg(target_os = "linux")]
        if let (Some(adapter), Some(state)) = (&window.accessibility, state) {
          let mut adapter = adapter.borrow_mut();
          let scale = control.scale_factor();
          let rect = |area: Rect| {
            let [x, y, w, h] = area.scale(scale).to_array().map(f64::from);
            accesskit::Rect::new(x, y, x + w, y + h)
          };
          adapter.set_root_window_bounds(rect(state.frame), rect(state.content));
          adapter.update_window_focus_state(focused);
        }
        Some((state, focused, window.sized))
      });
      match (state, &self.engine) {
        (Some((Some(state), focused, sized)), Some(engine)) => {
          let mut state = state_json(&state, focused);
          state["sized"] = sized.into();
          let (id, state) = (id.to_string(), state.to_string());
          if let Err(error) =
            engine.call_logged("__omappEvent", &["\"state\"", &id, &state], "omapp:state")
          {
            eprintln!("omapp: {error}");
          }
        }
        (Some((Some(state), focused, _)), None) => super::app::changed(self, id, &state, focused),
        (Some((None, ..)), _) => self.changed.borrow_mut().push(id),
        (None, _) => {}
      }
    }
    busy
  }

  pub(crate) fn page(&self, window: WindowId) -> Option<u64> {
    self
      .windows
      .borrow()
      .iter()
      .find_map(|(&id, entry)| (entry.native.as_ref()?.0 == window).then_some(id))
  }

  // Do not reenter a main script from a nested loop or host call. Let the key pass.
  pub(crate) fn before_input(
    &self,
    id: u64,
    input: &renderer::Event,
    composing: &dyn Fn() -> bool,
  ) -> bool {
    let (kind, key, modifiers, held, ime) = match input {
      renderer::Event::KeyDown {
        key,
        modifiers,
        repeat,
        ime,
      } => ("keyDown", key, *modifiers, *repeat, *ime),
      renderer::Event::KeyUp {
        key,
        modifiers,
        ime,
      } => ("keyUp", key, *modifiers, false, *ime),
      _ => return false,
    };
    let Some(engine) = &self.engine else {
      return false;
    };
    if !self
      .windows
      .borrow()
      .get(&id)
      .is_some_and(|window| window.input)
      || self.driving.get()
      || self.host.try_borrow().is_err()
    {
      return false;
    }
    let input = json!({
        "type": kind,
        "key": if ime {
            "Process"
        } else {
            key.text.as_deref().unwrap_or(&key.name)
        },
        "code": key.name,
        "isAutoRepeat": held,
        "isComposing": composing(),
        "shift": modifiers.shift(),
        "control": modifiers.ctrl(),
        "alt": modifiers.alt(),
        "meta": modifiers.command(),
        "location": 0,
        "modifiers": [],
    });
    self.driving.set(true);
    let result = engine.call("__omappBeforeInput", &[&id.to_string(), &input.to_string()]);
    self.driving.set(false);
    // Listeners can add timers and IPC, which only a turn of main runs.
    self.link.wake_main();
    result
      .inspect_err(|error| eprintln!("omapp: {error}"))
      .is_ok_and(|prevented| prevented == "true")
  }

  // Like `before_input`, this never reenters a main script.
  pub(crate) fn will_change(&self, id: u64, kind: &str, bounds: Rect) -> bool {
    let Some(engine) = &self.engine else {
      return false;
    };
    if !self
      .windows
      .borrow()
      .get(&id)
      .is_some_and(|window| window.frames)
      || self.driving.get()
      || self.host.try_borrow().is_err()
    {
      return false;
    }
    let [x, y, width, height] = [
      bounds.origin.x,
      bounds.origin.y,
      bounds.size.width,
      bounds.size.height,
    ]
    .map(|value| f32::from(value).round());
    self.driving.set(true);
    let result = engine.call(
      "__omappWillChange",
      &[
        &id.to_string(),
        &json!([kind, x, y, width, height]).to_string(),
      ],
    );
    self.driving.set(false);
    self.link.wake_main();
    result
      .inspect_err(|error| eprintln!("omapp: {error}"))
      .is_ok_and(|prevented| prevented == "true")
  }

  pub(crate) fn window_event(&self, window: WindowId, event: WindowEvent) {
    let Some(id) = self.page(window) else {
      return;
    };
    match event {
      WindowEvent::Changed => {
        let mut changed = self.changed.borrow_mut();
        if !changed.contains(&id) {
          changed.push(id);
        }
        drop(changed);
        self.link.wake_main();
      }
      WindowEvent::CloseRequested if self.engine.is_some() => {
        self.link.event("close", id, None, "omapp:close")
      }
      WindowEvent::CloseRequested => {
        if super::app::close_requested(self, id) {
          self.native(json!({"op":"window","args":["close",id]}))
        }
      }
    }
  }

  pub(crate) fn native(&self, command: Value) {
    let args = &command["args"];
    if command["op"] == "focus" {
      renderer::activate(args[0] == true);
      return;
    }
    let action = args[0].as_str().unwrap_or_default();
    let Some(id) = args[1].as_u64() else {
      return;
    };
    // A capture that waited here for the window changes before it, also those that wait for the native window.
    if action == "capture" {
      let mut waiting = self.waiting.borrow_mut();
      if waiting.iter().any(|waiting| waiting["args"][1] == id) {
        return waiting.push(command);
      }
      return self.link.page(ToPage::Window(id, command));
    }
    if action == "sized" {
      if let Some(window) = self.windows.borrow_mut().get_mut(&id) {
        window.sized = args[2].as_u64().unwrap_or(0);
        self.changed.borrow_mut().push(id);
      }
      return;
    }
    if action == "input" || action == "willChange" {
      if let Some(window) = self.windows.borrow_mut().get_mut(&id) {
        *match action {
          "input" => &mut window.input,
          _ => &mut window.frames,
        } = args[2] == true;
      }
      return;
    }
    if action == "close" {
      // A nested loop can run this inside a host call of the main script, so it waits for that call.
      if self.host.try_borrow_mut().is_err() {
        return self.link.main(ToMain::Native(command));
      }
      // `close()` and then `destroy()` send two closes.
      if !self.windows.borrow().contains_key(&id) && !self.link.spawning(id) {
        return;
      }
      // On Windows a hide calls `window_event` at once, so the `windows` borrow must end first.
      let removed = self
        .windows
        .borrow_mut()
        .get_mut(&id)
        .and_then(|window| window.native.take());
      if let Some((_, control)) = removed {
        control.change(WindowChange::Hide);
      }
      #[cfg(target_os = "linux")]
      crate::native::linux::parent(id, None);
      self
        .waiting
        .borrow_mut()
        .retain(|waiting| waiting["args"][1].as_u64() != Some(id));
      self.link.stop_page(id);
      if let Ok(mut host) = self.host.try_borrow_mut()
        && let Err(error) = host.browsers.close_window(id)
      {
        eprintln!("omapp: {error:#}");
      }
      self.link.page(ToPage::Window(id, command));
      self.link.forget_window(id);
      self.link.event("closed", id, None, "omapp:closed");
      if self.engine.is_none() {
        super::app::closed(self, id);
      }
      let mut windows = self.windows.borrow_mut();
      windows.remove(&id);
      if self.engine.is_none() && windows.is_empty() {
        self.link.quit(0);
      }
      return;
    }
    // AppKit can run a nested loop in these calls, which runs main tasks, so no borrow lasts across them.
    let (window, parent) = {
      let windows = self.windows.borrow();
      let Some((_, window)) = windows.get(&id).and_then(|window| window.native.as_ref()) else {
        // A window that closed never gets ready.
        if windows.contains_key(&id) || self.link.spawning(id) {
          drop(windows);
          self.waiting.borrow_mut().push(command);
        }
        return;
      };
      let parent = args[2]
        .as_u64()
        .filter(|_| action == "parent")
        .map(|parent| {
          let parent = windows.get(&parent);
          parent.map(|window| window.native.as_ref().map(|(_, control)| control.clone()))
        });
      (window.clone(), parent)
    };
    let headless = super::headless();
    if headless {
      let shown = match action {
        "show" | "focus" | "showInactive" => Some(true),
        "parent" if args[4] == true => Some(true),
        "hide" => Some(false),
        _ => None,
      };
      if let Some(shown) = shown
        && let Some(window) = self.windows.borrow_mut().get_mut(&id)
      {
        window.shown = shown;
        self.changed.borrow_mut().push(id);
      }
      if matches!(
        action,
        "show" | "focus" | "showInactive" | "restore" | "minimize" | "fullscreen"
      ) {
        return;
      }
    }
    // A state event read before the native window applies new bounds must not bring back the old ones. The
    // main queue runs this after the change.
    let sized = || {
      if let ("bounds", Some(sized)) = (action, args[6].as_u64()) {
        let link = self.link.clone();
        renderer::post_main(Box::new(move || {
          link.main(ToMain::Native(
            json!({"op":"window","args":["sized",id,sized]}),
          ))
        }));
      }
    };
    if matches!(
      action,
      "bounds" | "maximize" | "unmaximize" | "fullscreen" | "restore"
    ) {
      crate::render::layout::cull::ask(id);
    }
    let number = |index: usize| px(args[index].as_f64().unwrap_or(0.) as f32);
    let on = args[2] == true;
    let state = || window.state().unwrap_or_default();
    #[cfg(not(target_os = "macos"))]
    if matches!(action, "title" | "accessibleTitle") {
      self.link.page(ToPage::Window(
        id,
        json!({
          "args":["accessibilityTitle", id, args[2], action == "accessibleTitle"]
        }),
      ));
      if action == "accessibleTitle" {
        return;
      }
    }
    let change = match action {
      "title" => return window.set_title(args[2].as_str().unwrap_or("")),
      #[cfg(target_os = "macos")]
      "accessibleTitle" => {
        return super::accessibility::title(&window, args[2].as_str().unwrap_or(""));
      }
      // On Windows a size change keeps the position, which can be newer than the cached one of the script.
      // A Rust app sends null for the part of the bounds that stays.
      "bounds" if cfg!(target_os = "macos") || args[7] == true => WindowChange::Frame(Rect::new(
        match args[2].is_null() {
          true => state().frame.origin,
          false => point(number(2), number(3)),
        },
        match args[4].is_null() {
          true => state().frame.size,
          false => size(number(4), number(5)),
        },
      )),
      "bounds" if args[4].is_null() => return,
      "bounds" => {
        let state = state();
        window.resize(size(
          number(4) - (state.frame.size.width - state.content.size.width),
          number(5) - (state.frame.size.height - state.content.size.height),
        ));
        return sized();
      }
      "buttons" => return window.set_button_visibility(on),
      "buttonPosition" => {
        return window.set_button_position(args[2].as_f64().map(|_| point(number(2), number(3))));
      }
      "minimize" => return window.minimize(),
      "maximize" | "unmaximize" => {
        if state().maximized != (action == "maximize") {
          window.zoom();
        }
        return;
      }
      "fullscreen" => {
        if state().fullscreen != on {
          window.toggle_fullscreen();
        }
        return;
      }
      "restore" if !cfg!(windows) => WindowChange::Restore,
      "show" | "focus" | "restore" => return window.activate(),
      "opacity" => WindowChange::Opacity(number(2).0),
      "shadow" => WindowChange::Shadow(on),
      "ignoreMouse" => WindowChange::IgnoreMouse(on, args[3] == true),
      "workspaces" => WindowChange::AllWorkspaces(on, args[3] == true),
      "contentProtection" => WindowChange::ContentProtection(on),
      "focusable" => WindowChange::Focusable(on),
      "edited" => WindowChange::Edited(on),
      "enabled" => WindowChange::Enabled(on),
      "fullScreenable" => WindowChange::FullScreenable(on),
      "missionControl" => WindowChange::HiddenInMissionControl(on),
      "windowsMenu" => WindowChange::ExcludedFromWindowsMenu(on),
      "aspectRatio" => WindowChange::AspectRatio(number(2).0, size(number(3), number(4))),
      "parent" => {
        // Windows start on their own threads, so the parent can arrive after its child.
        if let Some(Some(None)) = &parent {
          self.waiting.borrow_mut().push(command);
          return;
        }
        window.change(WindowChange::Parent(
          parent
            .flatten()
            .flatten()
            .and_then(|control| control.raw_window_handle().ok()),
          args[3] == true,
        ));
        if args[4] != true || headless {
          return;
        }
        WindowChange::Show(true)
      }
      "center" => WindowChange::Center,
      "blur" => WindowChange::Blur,
      "hide" => WindowChange::Hide,
      "showInactive" => WindowChange::Show(false),
      "limits" => WindowChange::SizeLimits(size(number(2), number(3)), size(number(4), number(5))),
      "resizable" => WindowChange::Resizable(on),
      "minimizable" => WindowChange::Minimizable(on),
      "maximizable" => WindowChange::Maximizable(on),
      "closable" => WindowChange::Closable(on),
      "movable" => WindowChange::Movable(on),
      "alwaysOnTop" => WindowChange::AlwaysOnTop(args[2].as_i64().unwrap_or(0) as isize),
      "composition" => WindowChange::CancelComposition,
      #[cfg(not(target_os = "macos"))]
      "textInput" => WindowChange::TextInput(args[2].as_u64().unwrap_or(1) as u8),
      "skipTaskbar" => WindowChange::SkipTaskbar(on),
      "flash" => WindowChange::Flash(on),
      "progress" => WindowChange::Progress(number(2).0),
      #[cfg(windows)]
      "icon" => {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        let icon = args[2].as_str().unwrap_or_default();
        let image = match icon.split_once(";base64,") {
          Some((kind, data)) if kind.starts_with("data:") => STANDARD.decode(data).ok(),
          _ if icon.is_empty() => Some(Vec::new()),
          _ => std::fs::read(icon).ok(),
        };
        return window.set_icon(image.unwrap_or_default());
      }
      _ => return,
    };
    window.change(change);
    sized();
  }

  // A message from a preload script to Rust: sender, kind, call ID, channel and the JSON of its arguments. An
  // `event` goes to the listener of `App::on` on this thread; `rust` (invoke) and `sync` go to the handler on the pool.
  fn invoke(&self, message: Value, answer: Option<crate::host::link::Answer>) {
    let Ok(crate::engine::Role::Preload(window)) = message[0].as_str().unwrap_or_default().parse()
    else {
      return;
    };
    let channel = message[3].as_str().unwrap_or_default();
    let mut args = message[4].as_str().unwrap_or_default().to_owned();
    crate::engine::well_formed(&mut args);
    let args = serde_json::from_str(&args).map_err(anyhow::Error::from);
    if message[1] == "event" {
      let listener = self.rust.borrow().message_listener(channel);
      match (listener, args) {
        (Some(listener), Ok(args)) => listener(window, args),
        (_, Err(error)) => eprintln!("omapp: {error:#}"),
        (None, _) => {}
      }
      return;
    }
    let id = message[2].clone();
    let handler = self
      .handlers
      .borrow()
      .get(channel)
      .cloned()
      .with_context(|| format!("No Rust handler registered for {channel:?}"));
    let link = self.link.clone();
    self.spawn(Box::new(move || {
      // An app built with unwinding must still answer and keep the pool thread.
      let result = handler.and_then(|handler| {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handler(window, args?)))
          .unwrap_or_else(|_| Err(anyhow::anyhow!("The handler panicked")))
      });
      // The reply holds a clone in the form of `structuredClone`: a plain value, or the graph of an error.
      let (error, text) = match result {
        Ok(value) => (Value::Null, json!({"p": value})),
        Err(error) => (
          json!("error"),
          json!({"value":{"r":0},"nodes":[["error","Error",format!("{error:#}"),null]]}),
        ),
      };
      match answer {
        Some(answer) => {
          let mode = if error.is_null() { "value" } else { "thrown" };
          let _ = answer.send(Ok(json!([mode, text.to_string()]).into()));
        }
        None => {
          let reply = json!(["main", "reply", id, error, text.to_string()]);
          link.page(ToPage::Bridge(window, reply.into()));
        }
      }
    }));
  }

  // A handler can block, so the pool grows to 64 threads, and a thread exits after 10 s without a job.
  fn spawn(&self, job: Job) {
    let (lock, ready) = &*self.pool;
    let mut pool = lock.lock().unwrap_or_else(PoisonError::into_inner);
    pool.jobs.push_back(job);
    if pool.jobs.len() <= pool.idle {
      ready.notify_one();
      return;
    }
    if pool.threads >= 64 {
      return;
    }
    pool.threads += 1;
    drop(pool);
    let shared = self.pool.clone();
    let started = std::thread::Builder::new()
      .name("omapp-handler".into())
      .spawn(move || {
        let (lock, ready) = &*shared;
        let mut pool = lock.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
          if let Some(job) = pool.jobs.pop_front() {
            drop(pool);
            job();
            #[cfg(target_os = "macos")]
            crate::native::malloc::flush();
            pool = lock.lock().unwrap_or_else(PoisonError::into_inner);
            continue;
          }
          pool.idle += 1;
          let (next, wait) = ready
            .wait_timeout(pool, Duration::from_secs(10))
            .unwrap_or_else(PoisonError::into_inner);
          pool = next;
          pool.idle -= 1;
          if wait.timed_out() && pool.jobs.is_empty() {
            pool.threads -= 1;
            return;
          }
        }
      });
    if started.is_err() {
      lock.lock().unwrap_or_else(PoisonError::into_inner).threads -= 1;
    }
  }

  // Mark scripts outside a main turn as a turn to prevent reentry through nested loops.
  pub(crate) fn eval(&self, source: &str, url: &str) -> Result<String> {
    let engine = self.engine.as_ref().context("Missing the main script")?;
    let driving = self.driving.replace(true);
    let result = engine.eval(source, url);
    self.driving.set(driving);
    result
  }

  pub(crate) fn drive(self: &Rc<Self>) {
    if self.driving.replace(true) {
      self.receive_with(false);
      return;
    }
    crate::engine::idle(false);
    let result = self.turn();
    self.driving.set(false);
    let waits = !matches!(result, Ok(Some(0)) | Err(_));
    match result {
      Ok(Some(delay)) => {
        let at = Instant::now() + Duration::from_millis(delay);
        // A timer can't be cancelled, so keep the armed one unless this one is earlier.
        if self
          .wake
          .get()
          .is_none_or(|armed| armed <= Instant::now() || at + Duration::from_micros(500) < armed)
        {
          self.wake.set(Some(at));
          let main = Rc::downgrade(self);
          renderer::post_main_after(Duration::from_millis(delay), move || {
            if let Some(main) = main.upgrade() {
              main.drive();
            }
          });
        }
      }
      Ok(None) => {}
      Err(error) => {
        eprintln!("omapp: {error:#}");
        self.link.fail();
      }
    }
    if self.link.quitting() && !self.ended.replace(true) {
      self.link.stop_pages();
      renderer::quit();
    }
    if let Some(at) = self.api.shrink_at()
      && self.shrink.get().is_none_or(|armed| at < armed)
    {
      self.shrink_when_quiet(at);
    }
    if waits && !renderer::work_waiting() {
      self.api.slack();
    }
    crate::engine::idle(true);
  }

  fn turn(&self) -> Result<Option<u64>> {
    {
      let mut host = self.host.borrow_mut();
      host.sync_theme();
      if std::mem::take(&mut host.theme_changed) {
        self.link.page(ToPage::All(json!({"op":"theme"})));
      }
    }
    let start = Instant::now();
    while self.receive_with(true) && start.elapsed() < Duration::from_millis(4) {}
    let mut delay = i64::MAX;
    if let Some(engine) = &self.engine {
      let next = engine.tick()?;
      if next >= 0 {
        delay = next;
      }
      self.receive_with(true);
    }
    if self.engine.is_none() {
      super::app::poll(self);
    }
    if crate::native::devtools::poll_main() {
      delay = delay.min(0);
    }
    if let Some(engine) = &self.engine {
      // IPC, microtasks and the scripts above can add timers after the tick, so read the delay again.
      if let Ok(next) = engine
        .call("__omappDelay", &[])
        .map(|next| next.parse::<f64>().unwrap_or(-1.))
        && next >= 0.
      {
        delay = delay.min(next.ceil() as i64);
      }
    }
    if self.link.main_pending() {
      delay = delay.min(0);
    }
    Ok((delay != i64::MAX).then(|| delay.clamp(0, 1 << 31) as u64))
  }

  fn shrink_when_quiet(self: &Rc<Self>, at: Instant) {
    let main = Rc::downgrade(self);
    self.shrink.set(Some(at));
    renderer::post_main_after(at.saturating_duration_since(Instant::now()), move || {
      let Some(main) = main.upgrade().filter(|main| main.shrink.get() == Some(at)) else {
        return;
      };
      main.shrink.set(None);
      if main.api.shrink_if_due() {
        #[cfg(target_os = "macos")]
        crate::native::malloc::flush();
      } else if let Some(next) = main.api.shrink_at() {
        main.shrink_when_quiet(next);
      }
    });
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::engine::Role;

  #[test]
  fn events_call_main_with_their_values_and_drain_microtasks_after_each() {
    let api = LightJs::load().unwrap();
    let host = Rc::new(RefCell::new(Host::default()));
    let engine = JsContext::new(api.clone(), host.clone(), Role::Main).unwrap();
    engine
            .eval(
                "globalThis.runs=[];globalThis.__omappEvent=function(name,id,data){if(name==='bad')throw new Error('bad event');runs.push(name+id+data+arguments.length);queueMicrotask(()=>runs.push('micro'))}",
                "test",
            )
            .unwrap();
    let link = Link::new();
    let main = Main::new(Some(engine), host, link.clone(), api);
    link.event(
      "title",
      1,
      Some("it's \"q\" \u{2028} \u{1f600}".into()),
      "test",
    );
    link.event("bad", 2, None, "test");
    link.event("close", 3, None, "test");
    main.receive();
    let runs = main
      .engine
      .as_ref()
      .unwrap()
      .eval("runs.join('|')", "test")
      .unwrap();
    assert_eq!(
      runs,
      "title1it's \"q\" \u{2028} \u{1f600}3|micro|close3undefined2|micro"
    );
  }

  #[test]
  fn nested_loops_defer_main_scripts_and_closed_windows_lose_their_messages() {
    let api = LightJs::load().unwrap();
    let host = Rc::new(RefCell::new(Host::default()));
    let engine = JsContext::new(api.clone(), host.clone(), Role::Main).unwrap();
    engine
            .eval(
                "globalThis.runs=[];globalThis.pushEvent=()=>runs.push('event');globalThis.__omappWindowOpen=id=>{runs.push('open'+id);return 'null'}",
                "test",
            )
            .unwrap();
    let link = Link::new();
    let main = Main::new(Some(engine), host, link.clone(), api);
    link.main(ToMain::Spawn(901));
    link.call("pushEvent", Vec::new(), "test");
    link.main(ToMain::Spawn(902));
    main.driving.set(true);
    main.receive();
    let runs = || {
      main
        .engine
        .as_ref()
        .unwrap()
        .eval("runs.join()", "test")
        .unwrap()
    };
    assert!(main.windows.borrow().contains_key(&902) && link.main_pending());
    assert_eq!(runs(), "");
    main.driving.set(false);
    main.receive();
    assert_eq!(runs(), "event");
    main.native(json!({"op":"window","args":["close",901]}));
    for id in [901, 902] {
      let (answer, reply) = std::sync::mpsc::sync_channel(1);
      link.main(ToMain::Open(id, json!(["open", "", "", "", ""]), answer));
      main.receive();
      assert_eq!(reply.try_recv().is_ok(), id == 902);
    }
    assert_eq!(runs(), "event,open902");
  }

  #[test]
  fn a_second_close_of_a_window_does_nothing() {
    let api = LightJs::load().unwrap();
    let host = Rc::new(RefCell::new(Host::default()));
    let link = Link::new();
    let main = Main::new(None, host, link.clone(), api);
    main.windows.borrow_mut().insert(5, Window::default());
    main.windows.borrow_mut().insert(6, Window::default());
    for _ in 0..2 {
      main.native(json!({"op":"window","args":["close",5]}));
    }
    let closed = link
      .take_main()
      .iter()
      .filter(|message| matches!(message, ToMain::Event("__omappEvent", ..)))
      .count();
    assert_eq!(closed, 1);
    assert!(!link.quitting());
  }

  #[test]
  fn commands_of_a_closed_window_do_not_wait() {
    let api = LightJs::load().unwrap();
    let host = Rc::new(RefCell::new(Host::default()));
    let link = Link::new();
    let main = Main::new(None, host, link.clone(), api);
    main.windows.borrow_mut().insert(5, Window::default());
    link.main(ToMain::Spawn(6));
    for id in [5, 6, 7] {
      main.native(json!({"op":"window","args":["title",id,"a"]}));
    }
    assert_eq!(main.waiting.borrow().len(), 2);
    main.native(json!({"op":"window","args":["close",5]}));
    main.native(json!({"op":"window","args":["title",5,"b"]}));
    assert_eq!(main.waiting.borrow().len(), 1);
  }

  #[test]
  fn a_capture_waits_for_the_changes_before_it() {
    let api = LightJs::load().unwrap();
    let host = Rc::new(RefCell::new(Host::default()));
    let link = Link::new();
    let main = Main::new(None, host, link.clone(), api);
    main.windows.borrow_mut().insert(5, Window::default());
    main.native(json!({"op":"window","args":["capture",5,1]}));
    assert!(link.shared_queue().pending());
    link.shared_queue().take();
    main.native(json!({"op":"window","args":["title",5,"a"]}));
    main.native(json!({"op":"window","args":["capture",5,2]}));
    assert!(!link.shared_queue().pending());
    assert_eq!(main.waiting.borrow().len(), 2);
  }

  #[test]
  fn nested_loops_defer_navigations_until_main_can_ask_its_listener() {
    let api = LightJs::load().unwrap();
    let host = Rc::new(RefCell::new(Host::default()));
    let engine = JsContext::new(api.clone(), host.clone(), Role::Main).unwrap();
    engine
      .eval(
        "globalThis.runs=[];globalThis.__omappEvent=(name,id,data)=>runs.push(name+id+data.url)",
        "test",
      )
      .unwrap();
    let link = Link::new();
    let main = Main::new(Some(engine), host, link.clone(), api);
    let runs = || {
      main
        .engine
        .as_ref()
        .unwrap()
        .eval("runs.join()", "test")
        .unwrap()
    };
    main.driving.set(true);
    link.main(ToMain::Navigate(
      7,
      json!({"url":"app:///a.html","allowed":true}),
    ));
    main.receive();
    assert!(runs().is_empty() && link.main_pending() && !link.shared_queue().pending());
    main.driving.set(false);
    main.receive();
    assert_eq!(runs(), "navigate7app:///a.html");
  }

  #[test]
  fn main_filters_the_keys_and_frames_of_listening_windows_outside_its_scripts() {
    use renderer::{Event, Key, Modifiers};
    let api = LightJs::load().unwrap();
    let host = Rc::new(RefCell::new(Host::default()));
    let engine = JsContext::new(api.clone(), host.clone(), Role::Main).unwrap();
    engine
            .eval(
                "globalThis.keys=[];globalThis.__omappBeforeInput=(id,input)=>{keys.push(id+JSON.stringify(input));return input.code==='p'};globalThis.__omappWillChange=(id,change)=>{keys.push(id+JSON.stringify(change));return change[0]==='right'}",
                "test",
            )
            .unwrap();
    let main = Main::new(Some(engine), host.clone(), Link::new(), api);
    main.windows.borrow_mut().insert(5, Window::default());
    let key = |key: &str, modifiers: Modifiers| {
      let text = (key.len() == 1).then(|| key.to_uppercase());
      (
        Key {
          name: key.into(),
          text,
          ..Default::default()
        },
        modifiers,
      )
    };
    let down = |(key, modifiers): (Key, Modifiers)| Event::KeyDown {
      key,
      modifiers,
      repeat: true,
      ime: false,
    };
    let shift = Modifiers::SHIFT;
    let keys = || {
      main
        .engine
        .as_ref()
        .unwrap()
        .eval("keys.splice(0).join('|')", "test")
        .unwrap()
    };
    let p = down(key("p", shift));
    assert!(!main.before_input(5, &p, &|| true));
    main.native(json!({"op":"window","args":["input",5,true]}));
    assert!(main.before_input(5, &p, &|| true));
    assert!(!main.before_input(
      5,
      &Event::KeyUp {
        key: key("q", Modifiers::NONE).0,
        modifiers: Modifiers::NONE,
        ime: false,
      },
      &|| false
    ));
    assert_eq!(
      keys(),
      r#"5{"type":"keyDown","key":"P","code":"p","isAutoRepeat":true,"isComposing":true,"shift":true,"control":false,"alt":false,"meta":false,"location":0,"modifiers":[]}|5{"type":"keyUp","key":"Q","code":"q","isAutoRepeat":false,"isComposing":false,"shift":false,"control":false,"alt":false,"meta":false,"location":0,"modifiers":[]}"#
    );
    let process = |ime| Event::KeyDown {
      key: key("p", Modifiers::NONE).0,
      modifiers: Modifiers::NONE,
      repeat: false,
      ime,
    };
    assert!(main.before_input(5, &process(true), &|| true));
    assert!(main.before_input(5, &process(false), &|| false));
    assert_eq!(
      keys(),
      r#"5{"type":"keyDown","key":"Process","code":"p","isAutoRepeat":false,"isComposing":true,"shift":false,"control":false,"alt":false,"meta":false,"location":0,"modifiers":[]}|5{"type":"keyDown","key":"P","code":"p","isAutoRepeat":false,"isComposing":false,"shift":false,"control":false,"alt":false,"meta":false,"location":0,"modifiers":[]}"#
    );
    let tools = Modifiers::COMMAND.plus(Modifiers::ALT);
    let primary = match cfg!(target_os = "macos") {
      true => Modifiers::COMMAND,
      false => Modifiers::CTRL,
    };
    for tool in [
      key("f12", Modifiers::NONE),
      key("i", tools),
      key("f", primary.plus(Modifiers::ALT)),
    ] {
      assert!(!main.before_input(5, &down(tool), &|| false));
      assert!(keys().contains("keyDown"));
    }
    main.driving.set(true);
    assert!(!main.before_input(5, &p, &|| false));
    main.driving.set(false);
    let borrowed = host.borrow_mut();
    assert!(!main.before_input(5, &p, &|| false));
    drop(borrowed);
    assert_eq!(keys(), "");
    main.native(json!({"op":"window","args":["input",5,false]}));
    assert!(!main.before_input(5, &p, &|| false));
    assert_eq!(keys(), "");
    let bounds = Rect::new(point(px(1.4), px(2.)), size(px(30.), px(40.)));
    assert!(!main.will_change(5, "right", bounds));
    main.native(json!({"op":"window","args":["willChange",5,true]}));
    assert!(main.will_change(5, "right", bounds) && !main.will_change(5, "move", bounds));
    main.driving.set(true);
    assert!(!main.will_change(5, "right", bounds));
    main.driving.set(false);
    assert_eq!(keys(), r#"5["right",1,2,30,40]|5["move",1,2,30,40]"#);
  }
}
