mod gpu;
mod input;
mod video;
mod wayland;
mod x11;

use super::threads::{self, Task};
use super::{Quiet, post};
use crate::{Cursor, Event, Pixels, Point, Rect, Scene, Size, WindowChange, WindowOptions};
use crate::{
  WindowState,
  platform::{Callbacks, events, lock, merge},
};
use anyhow::Result;
pub(crate) use gpu::{Atlas, prewarm};
use gpu::{Capture, Drawn, Renderer};
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use rustc_hash::FxHashMap;
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd, RawFd};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::{cell::Cell, cell::RefCell, collections::BTreeMap, collections::VecDeque};
use std::{rc::Rc, time::Duration, time::Instant};
pub(crate) use video::SURFACES;

type Job = Box<dyn FnOnce()>;
type Motion = Arc<Mutex<Option<(Event, Option<Instant>)>>>;
type Watcher = Box<dyn FnMut() -> bool>;

static INBOX: Mutex<Option<Vec<Task>>> = Mutex::new(Some(vec![]));
static BELL: OnceLock<OwnedFd> = OnceLock::new();
static RUNS: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct Turn {
  main: Cell<bool>,
  done: Cell<bool>,
  soon: RefCell<VecDeque<Job>>,
  due: RefCell<BTreeMap<(Instant, u64), Job>>,
  count: Cell<u64>,
  // The call is `None` while it runs.
  watches: RefCell<Vec<(RawFd, i16, Option<Watcher>)>>,
  windows: RefCell<FxHashMap<u64, Rc<dyn Native>>>,
  // The last pointer move or wheel of each window that its page did not take yet. Later ones merge into it, so a busy
  // page dispatches a burst once, as on macOS. Other input starts a new one, so the page gets input in order.
  motion: RefCell<FxHashMap<u64, Motion>>,
}

thread_local! {
    static ON_DISPLAY: Cell<bool> = const { Cell::new(false) };
    static TURN: Turn = Turn::default();
    static DISPLAY: Cell<Option<Rc<dyn Display>>> = const { Cell::new(None) };
}

pub mod clipboard {
  use super::{display_call, with_display};

  // The display thread only starts a read. The caller waits for the owner of the clipboard.
  pub fn text() -> Option<String> {
    display_call(|| with_display(|display| display.read_clipboard()))?()
  }
  pub fn types() -> Vec<String> {
    display_call(|| with_display(|display| display.clipboard_types()))
      .map_or_else(Vec::new, |read| read())
  }
  pub fn read(kind: &str) -> Option<Vec<u8>> {
    let kind = kind.to_owned();
    display_call(move || with_display(|display| display.read_clipboard_data(&kind)))?()
  }
  pub fn write(items: Vec<(String, Vec<u8>)>) {
    display_call(move || with_display(|display| display.write_clipboard(items)));
  }
  /// The primary selection: the last selected text, which a middle click pastes.
  pub fn primary() -> Option<String> {
    display_call(|| with_display(|display| display.read_primary()))?()
  }
  pub fn write_primary(text: String) {
    display_call(move || with_display(|display| display.write_primary(text)));
  }
}

/// A monitor, in logical pixels.
#[derive(Clone, Copy)]
pub struct Screen {
  /// Stays the same while the monitor is connected.
  pub id: u32,
  pub bounds: Rect,
  pub work_area: Rect,
  pub scale: f32,
  /// In Hz.
  pub refresh: f32,
}

pub mod screen {
  use super::{Screen, display_call, with_display};
  use crate::{Pixels, Point};

  /// The monitors, primary first.
  pub fn all() -> Vec<Screen> {
    display_call(|| with_display(|display| display.screens())).unwrap_or_default()
  }
  static WATCH: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();

  /// `call` runs on the display thread after a monitor came, left or changed. Only the first call is kept.
  pub fn watch(call: impl Fn() + Send + Sync + 'static) {
    let _ = WATCH.set(Box::new(call));
  }
  pub(super) fn changed() {
    if let Some(call) = WATCH.get() {
      call();
    }
  }
  /// The place of the pointer on the screen. Wayland does not tell it.
  pub fn pointer() -> Option<Point<Pixels>> {
    display_call(|| with_display(|display| display.pointer()))?
  }
  /// The milliseconds since the last input of the user. Only X11 tells it.
  pub fn idle() -> Option<u32> {
    display_call(|| with_display(|display| display.idle()))?
  }
}

/// Sets `_NET_WM_ICON` of an X11 window: width, height, then ARGB pixels. No words take the icon away.
pub fn window_icon(window: u32, words: Vec<u32>) {
  display_call(move || with_display(|display| display.set_icon(window, &words)));
}

/// Asks the window manager for a dark or light title bar on an X11 window. `None` follows the desktop.
pub fn window_theme(window: u32, dark: Option<bool>) {
  display_call(move || with_display(|display| display.set_theme(window, dark)));
}

/// Keys that the app gets while another app has the focus. Only X11 has them.
pub mod shortcut {
  use super::{display_call, with_display};

  /// Takes the key named `key`, an XKB key name or one character, with `held` (shift, control, alt, super).
  /// False when the key is unknown or another app has it.
  pub fn register(id: u32, key: String, held: [bool; 4]) -> bool {
    display_call(move || with_display(|display| display.grab_key(id, Some((&key, held)))))
      .unwrap_or(false)
  }

  pub fn unregister(id: u32) {
    display_call(move || with_display(|display| display.grab_key(id, None)));
  }

  /// Whether the display can take keys. Wayland can't: there the portal binds shortcuts.
  pub fn grabs() -> bool {
    display_call(|| with_display(|display| display.grabs_keys())).unwrap_or(false)
  }
  static WATCH: std::sync::OnceLock<Box<dyn Fn(u32) + Send + Sync>> = std::sync::OnceLock::new();

  /// `call` runs on the display thread with the id of a pressed shortcut. Only the first call is kept.
  pub fn watch(call: impl Fn(u32) + Send + Sync + 'static) {
    let _ = WATCH.set(Box::new(call));
  }
  pub(super) fn pressed(id: u32) {
    if let Some(call) = WATCH.get() {
      call(id);
    }
  }
}

fn with_display<R>(read: impl FnOnce(&Rc<dyn Display>) -> R) -> R {
  let display = DISPLAY.take().expect("the display thread has a connection");
  DISPLAY.set(Some(display.clone()));
  read(&display)
}

pub(super) fn on_display() -> bool {
  ON_DISPLAY.with(Cell::get)
}

pub(crate) fn on_main() -> bool {
  // Before an app runs there is no main thread to wait for, so each thread does its own work.
  !RUNS.load(Ordering::Acquire) || TURN.with(|turn| turn.main.get())
}

/// Runs `f` in the next turn of the loop, outside the event being handled.
pub(super) fn soon(f: impl FnOnce() + 'static) {
  TURN.with(|turn| turn.soon.borrow_mut().push_back(Box::new(f)));
}

/// Runs a frame of the window on its thread, also while it is hidden. A hidden window draws no frames of its
/// own, and its page takes a new size in a frame.
pub(super) fn frame(calls: Callbacks) {
  post(
    calls.thread,
    Box::new(move || {
      events().frame(calls);
    }),
  );
}

/// Sends input to the window. Pointer moves and wheel steps merge until its page takes them or other input comes.
pub(super) fn send(calls: Callbacks, event: Event) {
  send_at(calls, event, None)
}

/// `sent` is when the device sent a touchpad scroll, which then moves evenly between its events.
pub(super) fn send_at(calls: Callbacks, event: Event, sent: Option<Instant>) {
  let held = TURN.with(move |turn| {
    let mut slots = turn.motion.borrow_mut();
    if !matches!(event, Event::PointerMove { .. } | Event::Wheel { .. }) {
      slots.remove(&calls.id.0);
      return Some(Err((event, sent)));
    }
    if let Some(slot) = slots.get(&calls.id.0)
      && let Some((last, at)) = lock(slot).as_mut()
      && merge(last, &event)
    {
      *at = sent;
      return None;
    }
    let slot = Arc::new(Mutex::new(Some((event, sent))));
    slots.insert(calls.id.0, slot.clone());
    Some(Ok(slot))
  });
  let Some(held) = held else {
    return;
  };
  to_page(calls, move || {
    let (event, sent) = match held {
      Ok(slot) => match lock(&slot).take() {
        Some(held) => held,
        None => return,
      },
      Err(input) => input,
    };
    match sent {
      Some(sent) => events().input_at(calls, event, sent),
      None => events().input(calls, event),
    };
  });
}

// Input that waits on main to go to a page.
static ON_MAIN: AtomicUsize = AtomicUsize::new(0);

// Input goes straight to the page, so a busy main script doesn't hold it back. While keys wait on main for its
// key filter, other input follows them there, so the page gets all input in order.
pub(super) fn to_page(calls: Callbacks, job: impl FnOnce() + Send + 'static) {
  let send = move || post(calls.thread, Box::new(job));
  match ON_MAIN.load(Ordering::Acquire) {
    0 => send(),
    _ => via_main(send),
  }
}

/// Runs input on main on its way to the page: keys, for the key filter, and the input that comes after them.
pub(super) fn via_main(job: impl FnOnce() + Send + 'static) {
  ON_MAIN.fetch_add(1, Ordering::AcqRel);
  native_post(Box::new(move || {
    job();
    ON_MAIN.fetch_sub(1, Ordering::AcqRel);
  }));
}

/// Ends the merge of pointer moves and wheel steps, before input that goes another way.
pub(super) fn send_motion() {
  TURN.with(|turn| turn.motion.borrow_mut().clear());
}

pub(super) fn watch(fd: RawFd, write: bool, f: impl FnMut() -> bool + 'static) {
  let events = if write { libc::POLLOUT } else { libc::POLLIN };
  TURN.with(|turn| {
    turn
      .watches
      .borrow_mut()
      .push((fd, events, Some(Box::new(f))))
  });
}

fn display_after(delay: Duration, f: impl FnOnce() + 'static) {
  TURN.with(|turn| {
    let number = turn.count.replace(turn.count.get() + 1);
    let at = Instant::now() + delay;
    turn.due.borrow_mut().insert((at, number), Box::new(f));
  });
}

fn display_post(task: Task) {
  let mut inbox = lock(&INBOX);
  let Some(tasks) = inbox.as_mut() else {
    return;
  };
  let wake = tasks.is_empty();
  tasks.push(task);
  drop(inbox);
  if !wake {
    return;
  }
  if let Some(bell) = BELL.get() {
    let one = 1u64;
    // SAFETY: an eventfd takes 8 bytes. A full counter still wakes the loop, so the result doesn't matter.
    unsafe { libc::write(bell.as_raw_fd(), (&raw const one).cast(), 8) };
  }
}

pub(super) use threads::enqueue_main as native_post;
pub(crate) use threads::run_after as native_after;

fn display_call<R: Send + 'static>(job: impl FnOnce() -> R + Send + 'static) -> Option<R> {
  BELL.get()?;
  if ON_DISPLAY.with(Cell::get) {
    return Some(job());
  }
  let (sent, answer) = mpsc::sync_channel(1);
  display_post(Box::new(move || {
    let _ = sent.send(job());
  }));
  answer.recv().ok()
}

trait Display {
  fn fd(&self) -> RawFd;
  /// False when the connection broke.
  fn prepare(&self) -> bool;
  fn finish(&self, readable: bool) -> bool;
  fn read_clipboard(&self) -> Read<Option<String>>;
  /// The MIME types on the clipboard, with all text types as `text/plain`.
  fn clipboard_types(&self) -> Read<Vec<String>>;
  fn read_clipboard_data(&self, kind: &str) -> Read<Option<Vec<u8>>>;
  /// Each item is a MIME type and its data. `text/plain` is also offered under the other text types.
  fn write_clipboard(&self, items: Vec<(String, Vec<u8>)>);
  /// The text of the primary selection: the last selected text, which a middle click pastes.
  fn read_primary(&self) -> Read<Option<String>> {
    Box::new(|| None)
  }
  fn write_primary(&self, _text: String) {}
  /// Gives the clipboard to the clipboard manager, so it lives on after the app.
  fn save_clipboard(&self) {}
  fn screens(&self) -> Vec<Screen>;
  fn pointer(&self) -> Option<Point<Pixels>> {
    None
  }
  /// The milliseconds since the last input of the user, where the display knows it.
  fn idle(&self) -> Option<u32> {
    None
  }
  fn set_icon(&self, _window: u32, _words: &[u32]) {}
  fn set_theme(&self, _window: u32, _dark: Option<bool>) {}
  fn grabs_keys(&self) -> bool {
    false
  }
  /// Takes a global key for `id`, or gives it back with `None`.
  fn grab_key(&self, _id: u32, _key: Option<(&str, [bool; 4])>) -> bool {
    false
  }
  fn open(self: Rc<Self>, options: &WindowOptions, calls: Callbacks) -> Result<Opened>;
}

// Stands in when no display can be reached, so that an app without windows still runs.
struct NoDisplay(String);

impl Display for NoDisplay {
  fn fd(&self) -> RawFd {
    -1
  }
  fn prepare(&self) -> bool {
    true
  }
  fn finish(&self, _: bool) -> bool {
    true
  }
  fn read_clipboard(&self) -> Read<Option<String>> {
    Box::new(|| None)
  }
  fn clipboard_types(&self) -> Read<Vec<String>> {
    Box::new(Vec::new)
  }
  fn read_clipboard_data(&self, _: &str) -> Read<Option<Vec<u8>>> {
    Box::new(|| None)
  }
  fn write_clipboard(&self, _: Vec<(String, Vec<u8>)>) {}
  fn screens(&self) -> Vec<Screen> {
    Vec::new()
  }
  fn open(self: Rc<Self>, _: &WindowOptions, _: Callbacks) -> Result<Opened> {
    eprintln!("omapp: no display: {}", self.0);
    std::process::exit(1);
  }
}

type Opened = (Rc<dyn Native>, Handles);

/// A clipboard read that runs off the display thread, since the owner of the clipboard can take seconds to answer.
type Read<T> = Box<dyn FnOnce() -> T + Send>;

struct Handles(RawDisplayHandle, RawWindowHandle);
// SAFETY: the display thread keeps the connection and window alive until the render thread drops its renderer.
unsafe impl Send for Handles {}

enum Action {
  Title(String),
  Minimize,
  Zoom,
  Fullscreen,
  Raise,
  Resize(Size<Pixels>),
  Move,
  // The X11 window or the `wl_surface` pointer of the parent, and the modal flag.
  Parent(Option<usize>, bool),
  CancelComposition,
  TextInput(u8),
  Show,
  Hide,
  Restore,
  // The smallest and largest content size, where 0 is no limit.
  Limits(Size<Pixels>, Size<Pixels>),
  Resizable(bool),
  Place(Rect),
  Center,
  Above(bool),
  Sticky(bool),
  Opacity(f32),
  IgnoreMouse(bool),
  Focusable(bool),
  Aspect(f32),
  Cursor(Cursor),
}

enum Drawable {
  // The size, and whether the window lost its pixels, so the frame draws whole.
  Ready([u32; 2], bool),
  Waiting,
  // With the size that a capture draws.
  Hidden([u32; 2]),
}

/// `scale` is device pixels per point, `extent` the content in points.
trait Native {
  fn scale(&self) -> f32;
  fn extent(&self) -> Size<Pixels>;
  fn state(&self) -> WindowState;
  fn active(&self) -> bool;
  fn want_frames(&self);
  fn place_ime(&self, _: Rect) {}
  fn limit_size(&self, max: i32);
  fn before_draw(&self) -> Drawable;
  fn after_draw(&self, drawn: Drawn);
  fn frame_done(&self, more: bool);

  fn act(&self, action: Action);
  fn handle(&self) -> RawWindowHandle;
  /// The name of the window for the portal, which puts its dialogs over it.
  fn parent_handle(&self) -> Option<String>;
}

/// Connects to X11 before Wayland, when both are available.
pub static PREFER_X11: AtomicBool = AtomicBool::new(false);

pub(crate) struct Platform;

impl Platform {
  pub fn new() -> Self {
    Self
  }

  pub fn run(&self, on_launch: Box<dyn FnOnce()>) {
    TURN.with(|turn| turn.main.set(true));
    RUNS.store(true, Ordering::Release);
    let (ready, wait) = mpsc::sync_channel(0);
    std::thread::Builder::new()
      .name("omapp-display".into())
      .spawn(move || {
        ON_DISPLAY.set(true);
        // SAFETY: eventfd takes only the counter and flags.
        let bell = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
        assert!(bell >= 0, "cannot create the display eventfd");
        // SAFETY: the descriptor is new and has one owner.
        let _ = BELL.set(unsafe { OwnedFd::from_raw_fd(bell) });
        let named = |name| std::env::var(name).is_ok_and(|value| !value.is_empty());
        let x11 = named("DISPLAY");
        let wayland = named("WAYLAND_DISPLAY") || std::env::var_os("WAYLAND_SOCKET").is_some();
        // Wayland first, unless the app prefers X11. The other one when the first is missing or fails.
        let mut reasons = Vec::new();
        let mut attempt = |wanted: bool, connect: &dyn Fn() -> Result<Rc<dyn Display>>| {
          let connected = wanted.then(connect)?;
          connected
            .inspect_err(|error| reasons.push(format!("{error:#}")))
            .ok()
        };
        let mut connect = |use_x11: bool| {
          if use_x11 {
            attempt(x11, &|| Ok(x11::Client::connect()?))
          } else {
            attempt(wayland, &|| Ok(wayland::Client::connect(x11)?))
          }
        };
        let prefer_x11 = PREFER_X11.load(Ordering::Relaxed);
        let display = connect(prefer_x11).or_else(|| connect(!prefer_x11));
        if let (Some(_), Some(reason)) = (&display, reasons.first()) {
          eprintln!(
            "omapp: {reason}, so the app uses {}",
            if prefer_x11 { "Wayland" } else { "X11" }
          );
        }
        let display = display.unwrap_or_else(|| {
          if reasons.is_empty() {
            reasons.push("no WAYLAND_DISPLAY and no DISPLAY".to_owned());
          }
          Rc::new(NoDisplay(reasons.join("; ")))
        });
        DISPLAY.set(Some(display.clone()));
        let _ = ready.send(());
        let bell = BELL.get().map_or(-1, |bell| bell.as_raw_fd());
        let mut polled: Vec<libc::pollfd> = Vec::new();
        TURN.with(|turn| {
          loop {
            // Bound first: a temporary in a `for` header lives through the loop, and tasks post and queue more.
            let posted = std::mem::take(lock(&INBOX).as_mut().unwrap());
            for task in posted {
              task();
            }
            // Only what was queued before this turn runs, so a call that queues itself can't starve input.
            let queued = turn.soon.borrow().len();
            for _ in 0..queued {
              let Some(task) = turn.soon.borrow_mut().pop_front() else {
                break;
              };
              task();
            }
            let now = Instant::now();
            loop {
              let task = match turn.due.borrow_mut().first_entry() {
                Some(first) if first.key().0 <= now => first.remove(),
                _ => break,
              };
              task();
            }
            if (turn.done.get() && turn.windows.borrow().is_empty()) || !display.prepare() {
              break;
            }
            let busy = !turn.soon.borrow().is_empty()
              || lock(&INBOX).as_ref().is_some_and(|tasks| !tasks.is_empty());
            let next = turn
              .due
              .borrow()
              .first_key_value()
              .map(|(first, _)| first.0);
            let timeout = match next {
              _ if busy => 0,
              Some(when) => {
                let wait = when.saturating_duration_since(Instant::now());
                wait.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32
              }
              None => -1,
            };
            polled.clear();
            let listen = |fd, events| libc::pollfd {
              fd,
              events,
              revents: 0,
            };
            polled.push(listen(display.fd(), libc::POLLIN));
            polled.push(listen(bell, libc::POLLIN));
            polled.extend(
              turn
                .watches
                .borrow()
                .iter()
                .map(|(fd, events, _)| listen(*fd, *events)),
            );
            // SAFETY: the descriptors stay open while their watches exist, and the length is the list's.
            let count =
              unsafe { libc::poll(polled.as_mut_ptr(), polled.len() as libc::nfds_t, timeout) };
            let failure = (count < 0).then(std::io::Error::last_os_error);
            if let Some(failure) =
              failure.filter(|failure| failure.kind() != std::io::ErrorKind::Interrupted)
            {
              eprintln!("omapp: poll: {failure}");
              break;
            }
            let ready = |at: usize| count > 0 && polled[at].revents != 0;
            if ready(1) {
              let mut rung = 0u64;
              // SAFETY: an eventfd gives 8 bytes.
              unsafe { libc::read(bell, (&raw mut rung).cast(), 8) };
            }
            if !display.finish(ready(0)) {
              break;
            }
            // Watches added during these calls have no entry in `polled`, and wait for the next turn.
            for at in (2..polled.len()).filter(|&at| ready(at)) {
              let fd = polled[at].fd;
              let mut watches = turn.watches.borrow_mut();
              let taken = watches
                .iter_mut()
                .find(|watch| watch.0 == fd)
                .and_then(|watch| watch.2.take());
              drop(watches);
              let Some(mut call) = taken else {
                continue;
              };
              let keep = call();
              let mut watches = turn.watches.borrow_mut();
              if let Some(index) = watches
                .iter()
                .position(|watch| watch.0 == fd && watch.2.is_none())
              {
                match keep {
                  true => watches[index].2 = Some(call),
                  false => drop(watches.swap_remove(index)),
                }
              }
            }
          }
        });
        let pending = lock(&INBOX).take();
        drop(pending);
        // GPU surfaces on other threads can still hold handles after a disconnect.
        if TURN.with(|turn| !turn.windows.borrow().is_empty()) {
          TURN.with(|turn| std::mem::forget(turn.windows.take()));
          std::mem::forget(display);
        }
        native_post(Box::new(threads::end_thread));
      })
      .expect("cannot start the display thread");
    wait.recv().expect("the display could not start");
    on_launch();
    threads::run_main_queue();
    crate::native::quit_handler();
  }

  pub fn quit() {
    native_post(Box::new(|| {
      if crate::native::should_quit() {
        // WARNING: the process can end right after this, so the clipboard handover runs first and is waited for.
        display_call(|| {
          with_display(|display| display.save_clipboard());
          TURN.with(|turn| turn.done.set(true));
        });
        threads::end_thread();
      }
    }));
  }

  pub fn activate(_: bool) {}

  pub fn read_clipboard(&self) -> Vec<(String, Vec<u8>)> {
    // Programs offer many converted image and text types, so only these and custom types reach the page.
    let page = |kind: &str| {
      matches!(
        kind,
        "text/plain" | "text/html" | "text/uri-list" | "image/png"
      ) || (kind.contains('/')
        && !kind.starts_with("text/")
        && !kind.starts_with("image/")
        && kind
          .bytes()
          .all(|byte| byte.is_ascii_lowercase() || b"/.+-0123456789".contains(&byte)))
    };
    let mut items: Vec<(String, Vec<u8>)> = Vec::new();
    for kind in clipboard::types() {
      if page(&kind)
        && !items.iter().any(|(seen, _)| *seen == kind)
        && let Some(data) = match kind.as_str() {
          "text/plain" => clipboard::text().map(String::into_bytes),
          kind => clipboard::read(kind),
        }
      {
        items.push((kind, data));
      }
    }
    items
  }
  pub fn write_clipboard(&self, items: Vec<(String, Vec<u8>)>) {
    clipboard::write(items);
  }
  pub fn primary_display_bounds(&self) -> Option<Rect> {
    screen::all().first().map(|screen| screen.bounds)
  }

  pub fn open_window(&self, options: &WindowOptions, calls: Callbacks) -> Result<Window> {
    let options = options.clone();
    let transparent = options.transparent;
    let resizable = options.resizable;
    let control = WindowControl(calls.id.0);
    let (handles, size, scale) = display_call(move || -> Result<_> {
      let (native, handles) = with_display(|display| display.clone().open(&options, calls))?;
      let (size, scale) = (native.extent(), native.scale());
      TURN.with(|turn| turn.windows.borrow_mut().insert(calls.id.0, native));
      Ok((handles, size, scale))
    })
    .ok_or_else(|| anyhow::anyhow!("the display is closed"))??;
    let pixels = size.to_device(scale);
    let renderer = Renderer::new(
      handles.0,
      handles.1,
      [pixels.width as u32, pixels.height as u32],
      transparent,
      matches!(handles.1, RawWindowHandle::Wayland(_)),
    );
    let renderer = match renderer {
      Ok(renderer) => renderer,
      Err(error) => {
        control.close();
        return Err(error);
      }
    };
    if resizable {
      let max = renderer.max_side() as i32;
      control.post(move |native| native.limit_size(max));
    }
    Ok(Window {
      atlas: renderer.atlas().clone(),
      renderer: RefCell::new(Some(renderer)),
      control,
      calls,
      quiet: Quiet::default(),
      initial: (size, scale),
    })
  }
}

pub(crate) struct Window {
  renderer: RefCell<Option<Renderer>>,
  initial: (Size<Pixels>, f32),
  atlas: Rc<Atlas>,
  control: WindowControl,
  calls: Callbacks,
  // `None` without a timer, else whether a frame came since the timer started.
  quiet: Quiet,
}

// The control's calls work on the window too, as on macOS.
impl std::ops::Deref for Window {
  type Target = WindowControl;
  fn deref(&self) -> &WindowControl {
    &self.control
  }
}

impl Window {
  // Each window keeps its own cursor, also while it is not active.
  pub fn set_cursor(&self, cursor: Cursor) -> bool {
    self.act(Action::Cursor(cursor));
    true
  }

  pub fn control(&self) -> &WindowControl {
    &self.control
  }

  pub fn atlas(&self) -> &Rc<Atlas> {
    &self.atlas
  }

  pub fn scale_factor(&self) -> f32 {
    self.initial.1
  }

  pub fn content_size(&self) -> Size<Pixels> {
    self.initial.0
  }

  pub fn state(&self) -> WindowState {
    self.control.state().unwrap_or_default()
  }

  pub fn request_frame(&self) {
    self.control.post(|native| native.want_frames());
  }

  // Draws once even while the window is hidden, like for a capture.
  pub fn force_frame(&self) {
    let calls = self.calls;
    // Through the display thread, so the frame comes after the new size of a resize before it.
    display_post(Box::new(move || soon(move || frame(calls))));
  }

  // Draws `scene`, and returns the capture and the snapshot layers that it read. The window keeps its own size.
  pub fn draw(
    &self,
    scene: &Scene,
    _: Option<(Size<Pixels>, f32)>,
    capture: bool,
  ) -> (Capture, Vec<crate::Snapshot>) {
    self.quiet.frame(self.calls);
    let mut snapshots = Vec::new();
    let drawable = self.control.query(|native| native.before_draw());
    let mut renderer = self.renderer.borrow_mut();
    let renderer = renderer
      .as_mut()
      .expect("the render thread owns the window");
    let (pixels, hidden) = match drawable {
      Some(Drawable::Ready(pixels, fresh)) => {
        if fresh {
          renderer.forget_frame();
        }
        (pixels, false)
      }
      Some(Drawable::Hidden(pixels)) if capture => (pixels, true),
      _ => {
        renderer.flush();
        renderer.forget_frame();
        let closed = capture && drawable.is_none();
        return (
          closed.then(|| Err(anyhow::anyhow!("the window is closed"))),
          snapshots,
        );
      }
    };
    renderer.resize(pixels);
    let (drawn, image) = renderer.draw(scene, capture, hidden, &mut snapshots);
    renderer.flush();
    if hidden {
      renderer.forget_frame();
      return (image, snapshots);
    }
    self.control.post(move |native| native.after_draw(drawn));
    match drawn {
      Drawn::Again => events().appearance_changed(self.calls),
      Drawn::Retry(wait) => {
        let calls = self.calls;
        threads::run_after(wait, move || events().appearance_changed(calls));
      }
      _ => {}
    }
    (image, snapshots)
  }

  pub fn gpu_bytes(&self) -> [u64; 3] {
    let renderer = self.renderer.borrow();
    renderer.as_ref().map_or([0; 3], Renderer::gpu_bytes)
  }

  pub fn release(&self, scene: &Scene) {
    if !self.quiet.release(self.calls) {
      return;
    }
    // wgpu orders the writes to freed tiles after the frames that read them.
    self.atlas.release(scene.texels());
    if let Some(renderer) = self.renderer.borrow_mut().as_mut() {
      renderer.release();
    }
  }
}

impl Drop for Window {
  fn drop(&mut self) {
    self.renderer.take();
    self.control.close();
  }
}

#[derive(Clone)]
pub struct WindowControl(u64);

macro_rules! pass_on {
    ($($name:ident => $action:ident,)*) => {$(
        pub fn $name(&self) {
            self.act(Action::$action);
        }
    )*};
}

impl WindowControl {
  fn close(&self) {
    let id = self.0;
    display_post(Box::new(move || {
      let native = TURN.with(|turn| turn.windows.borrow_mut().remove(&id));
      drop(native);
    }));
  }

  fn native(&self) -> Option<Rc<dyn Native>> {
    TURN.with(|turn| turn.windows.borrow().get(&self.0).cloned())
  }

  fn post(&self, job: impl FnOnce(&dyn Native) + Send + 'static) {
    let control = self.clone();
    display_post(Box::new(move || {
      if let Some(native) = control.native() {
        job(&*native);
      }
    }));
  }

  fn query<R: Send + 'static>(
    &self,
    job: impl FnOnce(&dyn Native) -> R + Send + 'static,
  ) -> Option<R> {
    let control = self.clone();
    display_call(move || control.native().map(|native| job(&*native))).flatten()
  }

  fn act(&self, action: Action) {
    self.post(move |native| native.act(action));
  }

  pub fn change(&self, change: WindowChange) {
    match change {
      WindowChange::Show(true) => self.act(Action::Raise),
      WindowChange::Show(false) => self.act(Action::Show),
      WindowChange::Parent(parent, modal) => {
        let parent = match parent {
          Some(RawWindowHandle::Xcb(handle)) => Some(handle.window.get() as usize),
          Some(RawWindowHandle::Wayland(handle)) => Some(handle.surface.as_ptr() as usize),
          _ => None,
        };
        self.act(Action::Parent(parent, modal));
      }
      WindowChange::CancelComposition => self.act(Action::CancelComposition),
      WindowChange::TextInput(kind) => self.act(Action::TextInput(kind)),
      WindowChange::Hide => self.act(Action::Hide),
      WindowChange::Restore => self.act(Action::Restore),
      WindowChange::SizeLimits(min, max) => self.act(Action::Limits(min, max)),
      WindowChange::Resizable(on) => self.act(Action::Resizable(on)),
      WindowChange::Frame(frame) => self.act(Action::Place(frame)),
      WindowChange::Center => self.act(Action::Center),
      WindowChange::AlwaysOnTop(level) => self.act(Action::Above(level > 0)),
      WindowChange::AllWorkspaces(on, _) => self.act(Action::Sticky(on)),
      WindowChange::Opacity(opacity) => self.act(Action::Opacity(opacity)),
      WindowChange::IgnoreMouse(on, _) => self.act(Action::IgnoreMouse(on)),
      WindowChange::Focusable(on) => self.act(Action::Focusable(on)),
      WindowChange::AspectRatio(ratio, _) => self.act(Action::Aspect(ratio)),
      // The window manager owns these on Linux.
      _ => {}
    }
  }

  pub fn set_title(&self, title: &str) {
    self.act(Action::Title(title.to_owned()));
  }

  pub fn set_button_visibility(&self, _: bool) {}

  pub fn set_button_position(&self, _: Option<Point<Pixels>>) {}

  pass_on! {
      minimize => Minimize,
      zoom => Zoom,
      titlebar_double_click => Zoom,
      toggle_fullscreen => Fullscreen,
      activate => Raise,
      start_window_move => Move,
  }

  pub fn resize(&self, extent: Size<Pixels>) {
    self.act(Action::Resize(extent));
  }

  pub fn is_active(&self) -> bool {
    self.query(|native| native.active()).unwrap_or(false)
  }

  pub fn state(&self) -> Option<WindowState> {
    self.query(|native| native.state())
  }

  pub fn scale_factor(&self) -> f32 {
    self.query(|native| native.scale()).unwrap_or(1.)
  }

  /// The `parent_window` of portal calls: `x11:<id>`, or `wayland:<handle>` when the compositor exports windows.
  pub fn parent_handle(&self) -> Option<String> {
    self.query(|native| native.parent_handle()).flatten()
  }

  pub fn raw_window_handle(&self) -> Result<RawWindowHandle> {
    struct Handle(RawWindowHandle);
    // SAFETY: callers use the handle only for its documented lifetime.
    unsafe impl Send for Handle {}
    self
      .query(|native| Handle(native.handle()))
      .map(|handle| handle.0)
      .ok_or_else(|| anyhow::anyhow!("The window is closed"))
  }
}

// The edge of a window without a frame that `at` is on: -1, 0 or 1 across and down. A corner reaches further
// along its edges.
fn resize_edge(at: Point<Pixels>, extent: Size<Pixels>) -> Option<(i8, i8)> {
  let side = |at: Pixels, end: Pixels, reach: f32| {
    let (at, end) = (f32::from(at), f32::from(end));
    i8::from(at >= end - reach) - i8::from(at < reach)
  };
  let near = (side(at.x, extent.width, 5.), side(at.y, extent.height, 5.));
  (near != (0, 0)).then(|| {
    (
      side(at.x, extent.width, 16.),
      side(at.y, extent.height, 16.),
    )
  })
}

fn edge_cursor(edge: (i8, i8)) -> Cursor {
  match edge {
    (0, _) => Cursor::NsResize,
    (_, 0) => Cursor::EwResize,
    (across, down) if across == down => Cursor::NwseResize,
    _ => Cursor::NeswResize,
  }
}

fn app_name() -> String {
  let executable = std::env::current_exe().ok();
  let stem = executable.and_then(|path| Some(path.file_stem()?.to_string_lossy().into_owned()));
  stem.unwrap_or_else(|| "omapp".to_owned())
}
