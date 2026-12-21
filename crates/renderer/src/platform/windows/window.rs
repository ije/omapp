use super::super::native_sync;
use super::d3d::{Atlas, Renderer};
use super::{MAIN, keys, monitor_info, monitor_scale, native_post, on_main, points};
use super::{cloaked, current_cursor, extent, setting, want_frames};
use crate::app::window::DragShape;
use crate::platform::{Callbacks, Quiet, events};
use crate::platform::{lock, post};
use crate::{Button, Cursor, Event, Pixels, Point, Rect, Scene, Size, WheelPhase};
use crate::{WindowChange, WindowOptions, WindowState, point, px};
use anyhow::{Context as _, Result};
use raw_window_handle as rwh;
use std::cell::{Cell, RefCell};
use std::num::NonZeroIsize;
use std::ops::Deref;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{
  Arc, Mutex,
  atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicU32, AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemServices::*;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::Ime::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, w};

static CLASS: AtomicU16 = AtomicU16::new(0);

struct Shared {
  hwnd: HWND,
  accessibility: Option<RefCell<crate::native::SubclassingAdapter>>,
  callbacks: Callbacks,
  chromeless: bool,
  scale: Cell<f32>,
  frames: Arc<Frames>,
  movable: Cell<bool>,
  closable: Cell<bool>,
  maximizable: Cell<bool>,
  fullscreenable: Cell<bool>,
  // The owner is disabled while this window shows.
  modal: Cell<bool>,
  skip_taskbar: Cell<bool>,
  opacity: Cell<u8>,
  aspect: Cell<Option<(f32, Size<Pixels>)>>,
  // Below 0 is no progress, above 1 is a progress of unknown length.
  progress: Cell<f32>,
  icons: Cell<[HICON; 2]>,
  limits: Cell<(Size<Pixels>, Size<Pixels>)>,
  // The style, the frame and the maximized state before fullscreen.
  windowed: Cell<Option<(isize, RECT, bool)>>,
  sizing_loop: Cell<bool>,
  resizing: Cell<bool>,
  // The leave tracking that the system has for the window: client, non-client, or none.
  tracking: Cell<TRACKMOUSEEVENT_FLAGS>,
  pointer: Cell<Point<Pixels>>,
  button_down: Cell<Option<u32>>,
  // The buttons that the page got a press of and no release, by `Button` bit.
  held: Cell<u8>,
  ime: Cell<bool>,
  press: Cell<(Button, Instant, POINT, usize)>,
  surrogate: Cell<Option<u16>>,
  seen: keys::Seen,
}

/// Acts on the main thread, at once when called there.
#[derive(Clone)]
pub struct WindowControl {
  hwnd: isize,
  id: crate::WindowId,
  frames: Arc<Frames>,
}

pub(super) struct Frames {
  pub(super) hwnd: isize,
  calls: Callbacks,
  wanted: AtomicBool,
  queued: AtomicBool,
  forced: AtomicBool,
  active: AtomicBool,
  // Copies of the state that only main can read, so other threads read the window state without main.
  scale: AtomicU32,
  fullscreen: AtomicBool,
  resizing: AtomicBool,
  // Changes that other threads posted to main and main did not make yet.
  pending: AtomicUsize,
  pixels: Mutex<[u32; 2]>,
  background: Mutex<Option<crate::Color>>,
  // The zoom of the page, and its drag areas with the regions above them, top last.
  drag: Mutex<(f32, Vec<DragShape>)>,
}

impl Frames {
  pub(super) fn wants(&self) -> bool {
    self.wanted.load(Ordering::Acquire)
  }

  fn state(&self) -> WindowState {
    state_of(
      HWND(self.hwnd as _),
      f32::from_bits(self.scale.load(Ordering::Acquire)),
      self.fullscreen.load(Ordering::Acquire),
      self.resizing.load(Ordering::Acquire),
    )
  }

  pub(super) fn tick(self: &Arc<Self>, force: bool) {
    if force {
      self.forced.store(true, Ordering::Release);
    } else if !self.wanted.load(Ordering::Acquire) {
      return;
    }
    if self.queued.swap(true, Ordering::AcqRel) {
      return;
    }
    let frames = self.clone();
    post(
      self.calls.thread,
      Box::new(move || {
        frames.queued.store(false, Ordering::Release);
        if (frames.forced.swap(false, Ordering::AcqRel) || frames.wanted.load(Ordering::Acquire))
          && events().frame(frames.calls) == Some(false)
        {
          frames.wanted.store(false, Ordering::Release);
          want_frames(&frames, false);
        }
      }),
    );
  }
}

pub(crate) struct Window {
  control: WindowControl,
  drawing: RefCell<Option<Renderer>>,
  atlas: Rc<Atlas>,
  quiet: Quiet,
  initial: (Size<Pixels>, f32),
}

impl Deref for Window {
  type Target = WindowControl;
  fn deref(&self) -> &WindowControl {
    &self.control
  }
}

fn shared_of(hwnd: isize) -> Option<Rc<Shared>> {
  let hwnd = HWND(hwnd as _);
  // SAFETY: only windows of our class on the main thread hold a `Shared` in their user data, which lives
  // until `WM_NCDESTROY` clears it.
  unsafe {
    if GetWindowThreadProcessId(hwnd, None) != MAIN.load(Ordering::Acquire)
      || GetClassLongPtrW(hwnd, GCW_ATOM) as u16 != CLASS.load(Ordering::Relaxed)
    {
      return None;
    }
    let raw = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Shared;
    if raw.is_null() {
      return None;
    }
    Rc::increment_strong_count(raw);
    Some(Rc::from_raw(raw))
  }
}

fn register_class() -> Result<HINSTANCE> {
  // SAFETY: registers the window class once, on the main thread.
  unsafe {
    let instance: HINSTANCE = GetModuleHandleW(None)?.into();
    if CLASS.load(Ordering::Relaxed) == 0 {
      // The app icon is resource 1 of the executable.
      let icon = LoadIconW(Some(instance), PCWSTR(1 as _)).unwrap_or_default();
      let atom = RegisterClassW(&WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: instance,
        hIcon: icon,
        lpszClassName: w!("OmappWindow"),
        ..Default::default()
      });
      CLASS.store(atom, Ordering::Relaxed);
    }
    Ok(instance)
  }
}

impl Window {
  pub fn open(options: &WindowOptions, callbacks: Callbacks) -> Result<Self> {
    let (control, frames, initial) = native_sync(|| Self::open_native(options, callbacks))?;
    let pixels = *lock(&frames.pixels);
    let renderer = match Renderer::new(HWND(control.hwnd as _), pixels, options.transparent) {
      Ok(renderer) => renderer,
      Err(error) => {
        control.act(|shared| unsafe {
          let _ = DestroyWindow(shared.hwnd);
        });
        return Err(error);
      }
    };
    Ok(Self {
      control,
      atlas: renderer.atlas().clone(),
      drawing: RefCell::new(Some(renderer)),
      quiet: Quiet::default(),
      initial,
    })
  }

  #[allow(clippy::type_complexity)]
  fn open_native(
    options: &WindowOptions,
    callbacks: Callbacks,
  ) -> Result<(WindowControl, Arc<Frames>, (Size<Pixels>, f32))> {
    crate::trace("window open");
    let instance = register_class()?;
    let mut style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
    if options.resizable {
      style |= WS_THICKFRAME | WS_MAXIMIZEBOX;
    }
    if options.minimizable {
      style |= WS_MINIMIZEBOX;
    }
    // SAFETY: window setup on the main thread. The window holds a strong count of its state until
    // `WM_NCDESTROY`.
    unsafe {
      let hwnd = CreateWindowExW(
        WS_EX_APPWINDOW | WS_EX_NOREDIRECTIONBITMAP,
        w!("OmappWindow"),
        &HSTRING::from(options.title.as_str()),
        style,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        None,
        None,
        Some(instance),
        None,
      )?;
      let mut client = RECT::default();
      let _ = GetClientRect(hwnd, &mut client);
      let scale = GetDpiForWindow(hwnd) as f32 / USER_DEFAULT_SCREEN_DPI as f32;
      let frames = Arc::new(Frames {
        hwnd: hwnd.0 as isize,
        calls: callbacks,
        wanted: AtomicBool::new(false),
        queued: AtomicBool::new(false),
        forced: AtomicBool::new(false),
        active: AtomicBool::new(false),
        scale: AtomicU32::new(scale.to_bits()),
        fullscreen: AtomicBool::new(false),
        resizing: AtomicBool::new(false),
        pending: AtomicUsize::new(0),
        pixels: Mutex::new([client.right as u32, client.bottom as u32]),
        background: Mutex::default(),
        drag: Mutex::new((1., Vec::new())),
      });
      let shared = Rc::new(Shared {
        hwnd,
        // The UI Automation provider must be installed before the first ShowWindow.
        accessibility: options
          .accessibility
          .as_ref()
          .map(|handler| RefCell::new(handler.install(accesskit_windows::HWND(hwnd.0)))),
        callbacks,
        chromeless: options.titlebar_hidden || options.frameless,
        scale: Cell::new(scale),
        frames: frames.clone(),
        movable: Cell::new(options.movable),
        closable: Cell::new(true),
        maximizable: Cell::new(true),
        fullscreenable: Cell::new(true),
        modal: Cell::new(false),
        skip_taskbar: Cell::new(false),
        opacity: Cell::new(255),
        aspect: Cell::new(None),
        progress: Cell::new(-1.),
        icons: Cell::default(),
        limits: Cell::default(),
        windowed: Cell::new(None),
        sizing_loop: Cell::new(false),
        resizing: Cell::new(false),
        tracking: Cell::default(),
        pointer: Cell::default(),
        button_down: Cell::new(None),
        held: Cell::new(0),
        ime: Cell::new(true),
        press: Cell::new((Button::Left, Instant::now(), POINT::default(), 0)),
        surrogate: Cell::new(None),
        seen: Cell::new(None),
      });
      SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::into_raw(shared.clone()) as isize);
      if shared.chromeless {
        frame_changed(hwnd);
      }
      polite(hwnd, true);
      DragAcceptFiles(hwnd, true);
      follow_theme(hwnd, system_theme());
      // The place is in points of the primary monitor. The window goes there first, so it takes the scale of
      // the monitor at that place before its size and its frame are read.
      let primary = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
      let [x, y, ..] = options
        .bounds
        .scale(monitor_scale(primary))
        .to_array()
        .map(|value| value.round() as i32);
      reposition(hwnd, [x, y, 0, 0], SWP_NOSIZE);
      let scale = GetDpiForWindow(hwnd) as f32 / USER_DEFAULT_SCREEN_DPI as f32;
      shared.set_scale(scale);
      let [left, top, right, bottom] = match options.outer_size {
        true => [0; 4],
        false => insets(hwnd),
      };
      let [.., width, height] = options
        .bounds
        .scale(scale)
        .to_array()
        .map(|value| value.round() as i32);
      let outer = [x, y, width + left + right, height + top + bottom];
      reposition(hwnd, outer, SET_WINDOW_POS_FLAGS::default());
      if options.show {
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
      }
      Ok((
        WindowControl {
          hwnd: hwnd.0 as isize,
          id: callbacks.id,
          frames: frames.clone(),
        },
        frames,
        (shared.client().size, shared.scale.get()),
      ))
    }
  }

  pub(crate) fn control(&self) -> &WindowControl {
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

  pub fn request_frame(&self) {
    if !self.frames.wanted.swap(true, Ordering::AcqRel) {
      want_frames(&self.frames, true);
    }
  }

  pub fn force_frame(&self) {
    self.frames.tick(true);
  }

  // Draws `scene`, and returns the capture and the snapshot layers that it read. The window keeps its own size.
  #[allow(clippy::type_complexity)]
  pub fn draw(
    &self,
    scene: &Scene,
    _: Option<(Size<Pixels>, f32)>,
    capture: bool,
  ) -> (Option<Result<([u32; 2], Vec<u8>)>>, Vec<crate::Snapshot>) {
    self.quiet.frame(self.frames.calls);
    match self.drawing.try_borrow_mut() {
      Ok(mut drawing) => {
        let renderer = drawing.as_mut().expect("the window owns its renderer");
        if let Err(error) = renderer.resize(*lock(&self.frames.pixels)) {
          return (capture.then_some(Err(error)), Vec::new());
        }
        if let Some(color) = lock(&self.frames.background).take() {
          renderer.set_background(color);
        }
        let frame = renderer.draw(scene, capture);
        (frame, std::mem::take(&mut renderer.snapshots))
      }
      Err(_) => (
        capture.then(|| Err(anyhow::anyhow!("The window is busy"))),
        Vec::new(),
      ),
    }
  }

  pub fn release(&self, scene: &Scene) {
    if !self.quiet.release(self.frames.calls) {
      return;
    }
    if let Ok(mut drawing) = self.drawing.try_borrow_mut()
      && let Some(renderer) = drawing.as_mut()
    {
      renderer.release(scene);
    }
  }

  pub fn is_active(&self) -> bool {
    self.frames.active.load(Ordering::Acquire)
  }

  pub(crate) fn set_drag_areas(&self, zoom: f32, shapes: Vec<DragShape>) {
    *lock(&self.frames.drag) = (zoom, shapes);
  }

  pub fn state(&self) -> WindowState {
    self.control.state().unwrap_or_default()
  }

  pub fn change(&self, change: WindowChange) {
    self.control.change(change);
  }
}

impl Drop for Window {
  fn drop(&mut self) {
    self.drawing.take();
    // SAFETY: the window procedure drops the window's count of the state at `WM_NCDESTROY`.
    self.control.act(|shared| unsafe {
      let _ = DestroyWindow(shared.hwnd);
    });
  }
}

// Carries a change to the main thread. Its only handle is a window handle number.
struct Handed(WindowChange);
// SAFETY: as above, and a handle number means the same window on any thread.
unsafe impl Send for Handed {}

impl WindowControl {
  pub fn update_accessibility(&self, update: accesskit::TreeUpdate) {
    self.act(move |shared| {
      if let Some(adapter) = &shared.accessibility {
        let events = adapter.borrow_mut().update_if_active(|| update);
        if let Some(events) = events {
          events.raise();
        }
      }
    });
  }

  fn act(&self, f: impl FnOnce(&Shared) + Send + 'static) {
    let (hwnd, id) = (self.hwnd, self.id);
    let run = move || {
      if let Some(shared) = shared_of(hwnd).filter(|shared| shared.callbacks.id == id) {
        f(&shared);
      }
    };
    if on_main() {
      return run();
    }
    let frames = self.frames.clone();
    frames.pending.fetch_add(1, Ordering::AcqRel);
    native_post(Box::new(move || {
      run();
      frames.pending.fetch_sub(1, Ordering::AcqRel);
    }));
  }

  fn query<R: Send>(&self, f: impl FnOnce(&Shared) -> R + Send) -> Option<R> {
    let (hwnd, id) = (self.hwnd, self.id);
    native_sync(move || {
      shared_of(hwnd)
        .filter(|shared| shared.callbacks.id == id)
        .map(|shared| f(&shared))
    })
  }

  pub fn change(&self, change: WindowChange) {
    let handed = Handed(change);
    self.act(move |shared| {
      let handed = handed;
      shared.apply(handed.0)
    });
  }

  pub fn set_title(&self, title: &str) {
    let title = HSTRING::from(title);
    // SAFETY: a plain window call.
    self.act(move |shared| unsafe {
      let _ = SetWindowTextW(shared.hwnd, &title);
    });
  }

  /// Sets the icon of the title bar and the taskbar from a PNG or ICO file. Empty bytes bring back the app icon.
  pub fn set_icon(&self, image: Vec<u8>) {
    self.act(move |shared| {
      // SAFETY: plain icon calls on bytes that live for the call. Each icon is freed once replaced.
      unsafe {
        let made = [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)].map(|(kind, metric)| {
          let side = GetSystemMetricsForDpi(metric, GetDpiForWindow(shared.hwnd));
          let field = |at: usize, len: usize| {
            (image.get(at..at + len)?.iter().rev())
              .try_fold(0usize, |sum, byte| Some(sum << 8 | *byte as usize))
          };
          // An ICO file holds images of several sizes: the smallest one that is big enough, else the biggest.
          let bits = match image.starts_with(&[0, 0, 1, 0]) {
            false => Some(&image[..]),
            true => (0..field(4, 2).unwrap_or(0))
              .filter_map(|index| {
                let entry = 6 + index * 16;
                let width = match field(entry, 1)? {
                  0 => 256,
                  width => width as i32,
                };
                let (len, at) = (field(entry + 8, 4)?, field(entry + 12, 4)?);
                Some((width, image.get(at..at + len)?))
              })
              .min_by_key(|(width, _)| (*width < side, (width - side).abs()))
              .map(|(_, bits)| bits),
          };
          let icon = bits
            .filter(|bits| !bits.is_empty())
            .and_then(|bits| {
              CreateIconFromResourceEx(bits, true, 0x30000, side, side, LR_DEFAULTCOLOR).ok()
            })
            .unwrap_or_default();
          SendMessageW(
            shared.hwnd,
            WM_SETICON,
            Some(WPARAM(kind as usize)),
            Some(LPARAM(icon.0 as isize)),
          );
          icon
        });
        for old in shared.icons.replace(made) {
          if !old.is_invalid() {
            let _ = DestroyIcon(old);
          }
        }
      }
    });
  }

  pub fn set_button_visibility(&self, _: bool) {}

  pub fn set_button_position(&self, _: Option<Point<Pixels>>) {}

  pub fn minimize(&self) {
    // SAFETY: a plain window call, which runs after the current message.
    self.act(|shared| unsafe {
      let _ = ShowWindowAsync(shared.hwnd, SW_MINIMIZE);
    });
  }

  pub fn zoom(&self) {
    self.act(|shared| shared.zoom());
  }

  pub fn titlebar_double_click(&self) {
    self.zoom();
  }

  pub fn toggle_fullscreen(&self) {
    self.act(|shared| shared.switch_fullscreen());
  }

  pub fn activate(&self) {
    self.act(|shared| shared.activate());
  }

  pub fn resize(&self, content: Size<Pixels>) {
    self.act(move |shared| {
      let size = content.scale(shared.scale.get());
      let [left, top, right, bottom] = insets(shared.hwnd);
      let [width, height] = [size.width, size.height].map(|value| value.round() as i32);
      let outer = [0, 0, width + left + right, height + top + bottom];
      reposition(shared.hwnd, outer, SWP_NOMOVE);
    });
  }

  pub fn start_window_move(&self) {
    // SAFETY: the posted command moves the window with the pressed button.
    self.act(|shared| unsafe {
      let _ = ReleaseCapture();
      let _ = PostMessageW(
        Some(shared.hwnd),
        WM_SYSCOMMAND,
        WPARAM((SC_MOVE | HTCAPTION) as usize),
        LPARAM(0),
      );
    });
  }

  pub fn is_active(&self) -> bool {
    self.query(|shared| shared.focused()).unwrap_or(false)
  }

  // Off main, the state comes without a wait for main, which can wait for this thread. After a change that main did
  // not make yet, main gives the state, so it shows the change.
  pub fn state(&self) -> Option<WindowState> {
    if !on_main() && self.frames.pending.load(Ordering::Acquire) == 0 {
      return Some(self.frames.state());
    }
    self.query(|shared| shared.state())
  }

  pub fn raw_window_handle(&self) -> Result<rwh::RawWindowHandle> {
    let hwnd = NonZeroIsize::new(self.hwnd).context("the window is closed")?;
    Ok(rwh::RawWindowHandle::Win32(rwh::Win32WindowHandle::new(
      hwnd,
    )))
  }
}

pub(super) fn cursor(cursor: Cursor) -> Option<HCURSOR> {
  // Image cursors show their keyword here.
  let name = match cursor.keyword() {
    Cursor::None => return None,
    Cursor::Text | Cursor::VerticalText => IDC_IBEAM,
    Cursor::Pointer | Cursor::Grab | Cursor::Grabbing | Cursor::Alias => IDC_HAND,
    Cursor::Crosshair | Cursor::Cell => IDC_CROSS,
    Cursor::Help => IDC_HELP,
    Cursor::Wait => IDC_WAIT,
    Cursor::Progress => IDC_APPSTARTING,
    Cursor::Move | Cursor::AllScroll => IDC_SIZEALL,
    Cursor::NotAllowed => IDC_NO,
    Cursor::ColResize | Cursor::EwResize | Cursor::EResize | Cursor::WResize => IDC_SIZEWE,
    Cursor::RowResize | Cursor::NsResize | Cursor::NResize | Cursor::SResize => IDC_SIZENS,
    Cursor::NwseResize => IDC_SIZENWSE,
    Cursor::NeswResize => IDC_SIZENESW,
    Cursor::Default
    | Cursor::Copy
    | Cursor::ContextMenu
    | Cursor::ZoomIn
    | Cursor::ZoomOut
    | Cursor::Image(_) => IDC_ARROW,
  };
  // SAFETY: system cursors are shared and never freed.
  unsafe { LoadCursorW(None, name) }.ok()
}

pub(super) fn key_down(message: &MSG) -> bool {
  let Some(shared) = shared_of(message.hwnd.0 as isize) else {
    return false;
  };
  let Some(event) = keys::key(&shared.seen, message.wParam, message.lParam, true) else {
    return false;
  };
  let callbacks = shared.callbacks;
  let taken = crate::native::key(callbacks.id, &event, &|| {
    events().composition(callbacks).is_some()
  }) || events().input(callbacks, event);
  // The input method takes its keys in TranslateMessage, so those always go on.
  taken && message.wParam.0 as u16 != VK_PROCESSKEY.0
}

// The content in screen points. Win32 answers these queries on any thread.
fn content_of(hwnd: HWND, scale: f32) -> Rect {
  let (mut client, mut origin) = (RECT::default(), POINT::default());
  // SAFETY: plain window queries into locals.
  unsafe {
    let _ = GetClientRect(hwnd, &mut client);
    let _ = ClientToScreen(hwnd, &mut origin);
  }
  let rect = RECT {
    left: origin.x,
    top: origin.y,
    right: origin.x + client.right,
    bottom: origin.y + client.bottom,
  };
  points(rect, scale)
}

fn state_of(hwnd: HWND, scale: f32, fullscreen: bool, resizing: bool) -> WindowState {
  let mut frame = RECT::default();
  // SAFETY: plain window and monitor queries into locals, which work on any thread.
  unsafe {
    let _ = GetWindowRect(hwnd, &mut frame);
    let monitor =
      monitor_info(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)).unwrap_or_default();
    WindowState {
      frame: points(frame, scale),
      content: content_of(hwnd, scale),
      minimized: IsIconic(hwnd).as_bool(),
      maximized: IsZoomed(hwnd).as_bool() && !fullscreen,
      fullscreen,
      visible: IsWindowVisible(hwnd).as_bool(),
      occluded: cloaked(hwnd),
      resizing,
      display: points(monitor.rcMonitor, scale),
      work_area: points(monitor.rcWork, scale),
    }
  }
}

// The width of the frame edges on each side: left, top, right, bottom.
fn insets(hwnd: HWND) -> [i32; 4] {
  let (mut frame, mut client, mut origin) = (RECT::default(), RECT::default(), POINT::default());
  // SAFETY: plain window queries into locals.
  unsafe {
    let _ = GetWindowRect(hwnd, &mut frame);
    let _ = GetClientRect(hwnd, &mut client);
    let _ = ClientToScreen(hwnd, &mut origin);
  }
  [
    origin.x - frame.left,
    origin.y - frame.top,
    frame.right - origin.x - client.right,
    frame.bottom - origin.y - client.bottom,
  ]
}

fn border(hwnd: HWND) -> (i32, i32) {
  // SAFETY: plain metric queries.
  unsafe {
    let dpi = GetDpiForWindow(hwnd);
    let padding = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
    (
      GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + padding,
      GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + padding,
    )
  }
}

fn frame_changed(hwnd: HWND) {
  reposition(hwnd, [0; 4], SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE);
}

fn reposition(hwnd: HWND, [x, y, width, height]: [i32; 4], also: SET_WINDOW_POS_FLAGS) {
  let flags = also | SWP_NOZORDER | SWP_NOACTIVATE;
  // SAFETY: a plain window call.
  let _ = unsafe { SetWindowPos(hwnd, None, x, y, width, height, flags) };
}

// Without this mark, a window without a title bar can keep the taskbar above it. Fullscreen windows go
// without it, so the taskbar goes below them.
fn polite(hwnd: HWND, on: bool) {
  let name = w!("NonRudeHWND");
  // SAFETY: a plain window property, which holds a number rather than a handle.
  unsafe {
    let _ = match on {
      true => SetPropW(hwnd, name, Some(HANDLE(1 as _))),
      false => RemovePropW(hwnd, name).map(drop),
    };
  }
}

thread_local! {
  static TASKBAR: std::cell::OnceCell<Option<ITaskbarList3>> = const { std::cell::OnceCell::new() };
}

// The shell's list of taskbar buttons, made once on main.
fn taskbar_list() -> Option<ITaskbarList3> {
  TASKBAR.with(|list| {
    list
      .get_or_init(|| {
        // SAFETY: main has initialized COM, and the list lives as long as the thread.
        unsafe {
          let list: ITaskbarList3 =
            CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER).ok()?;
          list.HrInit().ok().map(|()| list)
        }
      })
      .clone()
  })
}

// The shell sends this message when it adds the taskbar button of a window.
fn button_created() -> u32 {
  static MESSAGE: AtomicU32 = AtomicU32::new(0);
  match MESSAGE.load(Ordering::Relaxed) {
    0 => {
      // SAFETY: registers a message name.
      let message = unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) };
      MESSAGE.store(message, Ordering::Relaxed);
      message
    }
    message => message,
  }
}

// The system theme, as `theme_state` of the runtime: 1 is dark, 2 high contrast, 8 reduced transparency, 32
// reduced motion. `u32::MAX` until it is read.
static THEME: AtomicU32 = AtomicU32::new(u32::MAX);

pub fn system_theme() -> u32 {
  match THEME.load(Ordering::Relaxed) {
    u32::MAX => read_theme(),
    theme => theme,
  }
}

fn read_theme() -> u32 {
  let personal = |name: PCWSTR| {
    let (mut value, mut size) = (0u32, 4u32);
    // SAFETY: the value is a DWORD read into a local.
    let read = unsafe {
      RegGetValueW(
        HKEY_CURRENT_USER,
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
        name,
        RRF_RT_REG_DWORD,
        None,
        Some((&raw mut value).cast()),
        Some(&mut size),
      )
    };
    (read == ERROR_SUCCESS).then_some(value)
  };
  let mut contrast = HIGHCONTRASTW {
    cbSize: size_of::<HIGHCONTRASTW>() as u32,
    ..Default::default()
  };
  let high =
    setting(SPI_GETHIGHCONTRAST, &mut contrast) && contrast.dwFlags.contains(HCF_HIGHCONTRASTON);
  let mut animation = BOOL(1);
  setting(SPI_GETCLIENTAREAANIMATION, &mut animation);
  let theme = u32::from(personal(w!("AppsUseLightTheme")) == Some(0))
    | u32::from(high) << 1
    | u32::from(personal(w!("EnableTransparency")) == Some(0)) << 3
    | u32::from(!animation.as_bool()) << 5;
  THEME.store(theme, Ordering::Relaxed);
  theme
}

/// The accent color of the system as 0xAARRGGBB, as Electron reads it.
pub fn accent_color() -> Option<u32> {
  let (mut color, mut opaque) = (0u32, BOOL(0));
  // SAFETY: plain DWM query into locals.
  unsafe { DwmGetColorizationColor(&mut color, &mut opaque) }
    .ok()
    .map(|()| color)
}

/// The time between caret blinks, `None` when the user turned blinking off.
pub fn caret_blink() -> Option<Duration> {
  // SAFETY: a plain system query.
  match unsafe { GetCaretBlinkTime() } {
    u32::MAX => None,
    0 => Some(crate::CARET_BLINK),
    time => Some(Duration::from_millis(u64::from(time))),
  }
}

// The host window gets setting changes also when no window is open. Each window follows the new theme.
pub(super) fn settings_changed(action: u32, area: PCWSTR) {
  // SAFETY: the area is a string that the sender keeps for the message.
  let colors = !area.is_null() && unsafe { area.as_wide() == w!("ImmersiveColorSet").as_wide() };
  if !colors && action != SPI_SETHIGHCONTRAST.0 && action != SPI_SETCLIENTAREAANIMATION.0 {
    return;
  }
  read_theme();
  unsafe extern "system" fn each(hwnd: HWND, _: LPARAM) -> BOOL {
    if let Some(shared) = shared_of(hwnd.0 as isize) {
      follow_theme(hwnd, system_theme());
      events().appearance_changed(shared.callbacks);
      // Wakes main, which sends the new theme to pages and to `nativeTheme`.
      crate::platform::native::window_event(
        shared.callbacks.id,
        crate::platform::native::WindowEvent::Changed,
      );
    }
    BOOL(1)
  }
  // SAFETY: walks the windows of this thread, which is main.
  let _ = unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(each), LPARAM(0)) };
}

// The `nativeTheme.themeSource` of the app: 0 system, 1 light, 2 dark.
static THEME_SOURCE: AtomicU8 = AtomicU8::new(0);

/// Sets the theme of the title bars: 0 follows the system, 1 is light and 2 dark. Call it on main.
pub fn theme_source(source: u8) {
  THEME_SOURCE.store(source, Ordering::Relaxed);
  unsafe extern "system" fn each(hwnd: HWND, _: LPARAM) -> BOOL {
    if shared_of(hwnd.0 as isize).is_some() {
      follow_theme(hwnd, system_theme());
    }
    BOOL(1)
  }
  // SAFETY: walks the windows of this thread, which is main.
  let _ = unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(each), LPARAM(0)) };
}

fn follow_theme(hwnd: HWND, theme: u32) {
  let dark = BOOL::from(match THEME_SOURCE.load(Ordering::Relaxed) {
    1 => false,
    2 => true,
    _ => theme & 1 != 0,
  });
  // SAFETY: the attribute is a BOOL.
  let _ = unsafe {
    DwmSetWindowAttribute(
      hwnd,
      DWMWA_USE_IMMERSIVE_DARK_MODE,
      (&raw const dark).cast(),
      size_of::<BOOL>() as u32,
    )
  };
}

fn word(value: isize) -> POINT {
  POINT {
    x: value as i16 as i32,
    y: (value >> 16) as i16 as i32,
  }
}

impl Shared {
  fn points(&self, at: POINT) -> Point<Pixels> {
    let scale = self.scale.get();
    point(px(at.x as f32 / scale), px(at.y as f32 / scale))
  }

  // A point of the message in screen pixels, from the top left of the content.
  fn screen_point(&self, lparam: LPARAM) -> POINT {
    let mut at = word(lparam.0);
    // SAFETY: a plain window query into a local.
    let _ = unsafe { ScreenToClient(self.hwnd, &mut at) };
    at
  }

  fn client(&self) -> Rect {
    content_of(self.hwnd, self.scale.get())
  }

  fn set_scale(&self, scale: f32) {
    self.scale.set(scale);
    self.frames.scale.store(scale.to_bits(), Ordering::Release);
  }

  fn style(&self) -> isize {
    // SAFETY: a plain window query.
    unsafe { GetWindowLongPtrW(self.hwnd, GWL_STYLE) }
  }

  fn has(&self, flag: WINDOW_STYLE) -> bool {
    self.style() & flag.0 as isize != 0
  }

  fn set_style(&self, flag: WINDOW_STYLE, on: bool) {
    let style = match on {
      true => self.style() | flag.0 as isize,
      false => self.style() & !(flag.0 as isize),
    };
    // SAFETY: a plain window call. The frame change applies the style.
    unsafe { SetWindowLongPtrW(self.hwnd, GWL_STYLE, style) };
    frame_changed(self.hwnd);
  }

  fn ex_style(&self) -> WINDOW_EX_STYLE {
    // SAFETY: a plain window query.
    WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) } as u32)
  }

  fn set_ex_style(&self, flag: WINDOW_EX_STYLE, on: bool) {
    let style = match on {
      true => self.ex_style() | flag,
      false => self.ex_style() & !flag,
    };
    // SAFETY: a plain window call.
    unsafe { SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, style.0 as isize) };
  }

  fn owner(&self) -> HWND {
    // SAFETY: a plain window query.
    HWND(unsafe { GetWindowLongPtrW(self.hwnd, GWLP_HWNDPARENT) } as _)
  }

  // Owned, unfocusable and skipped windows have no taskbar button, as in Electron.
  fn taskbar(&self, add: bool) {
    let shown = !self.skip_taskbar.get()
      && !self.ex_style().contains(WS_EX_NOACTIVATE)
      && self.owner().is_invalid();
    self.set_ex_style(WS_EX_APPWINDOW, shown);
    // SAFETY: plain shell calls. A hidden window gets its button when it shows.
    unsafe {
      if let Some(list) = taskbar_list()
        && IsWindowVisible(self.hwnd).as_bool()
      {
        let _ = match shown {
          true if add => list.AddTab(self.hwnd),
          true => Ok(()),
          false => list.DeleteTab(self.hwnd),
        };
      }
    }
  }

  fn show_progress(&self) {
    let Some(list) = taskbar_list() else {
      return;
    };
    let progress = self.progress.get();
    // SAFETY: plain shell calls.
    unsafe {
      let _ = if progress < 0. {
        list.SetProgressState(self.hwnd, TBPF_NOPROGRESS)
      } else if progress > 1. {
        list.SetProgressState(self.hwnd, TBPF_INDETERMINATE)
      } else {
        list.SetProgressValue(self.hwnd, (progress * 10000.) as u64, 10000)
      };
    }
  }

  // The owner of a modal window takes no input while the window shows.
  fn block_owner(&self, on: bool) {
    let owner = self.owner();
    if self.modal.get() && !owner.is_invalid() {
      // SAFETY: a plain window call.
      let _ = unsafe { EnableWindow(owner, !on) };
    }
  }

  // Keeps the content size inside the limits, as the system does only for a drag.
  fn fit_limits(&self) {
    let (min, max) = self.limits.get();
    let (mut frame, mut client) = (RECT::default(), RECT::default());
    // SAFETY: plain window queries into locals.
    unsafe {
      if IsIconic(self.hwnd).as_bool()
        || self.zoomed()
        || self.windowed.get().is_some()
        || GetWindowRect(self.hwnd, &mut frame).is_err()
        || GetClientRect(self.hwnd, &mut client).is_err()
      {
        return;
      }
    }
    let scale = self.scale.get();
    let fit = |length: i32, min: Pixels, max: Pixels| {
      let mut length = length;
      if max.0 > 0. {
        length = length.min((max.0 * scale).round() as i32);
      }
      length.max((min.0 * scale).round() as i32)
    };
    let width = fit(client.right, min.width, max.width);
    let height = fit(client.bottom, min.height, max.height);
    if [width, height] != [client.right, client.bottom] {
      let outer = [
        0,
        0,
        frame.right - frame.left + width - client.right,
        frame.bottom - frame.top + height - client.bottom,
      ];
      reposition(self.hwnd, outer, SWP_NOMOVE);
    }
  }

  // Keeps the content, less the extra size, at the aspect ratio while the user drags `edge`.
  fn keep_aspect(&self, edge: u32, rect: &mut RECT) {
    let Some((ratio, extra)) = self.aspect.get().filter(|(ratio, _)| *ratio > 0.) else {
      return;
    };
    let scale = self.scale.get();
    let [left, top, right, bottom] = insets(self.hwnd);
    let extra = [
      extra.width.0 * scale + (left + right) as f32,
      extra.height.0 * scale + (top + bottom) as f32,
    ];
    let width = (rect.right - rect.left) as f32 - extra[0];
    let height = (rect.bottom - rect.top) as f32 - extra[1];
    let by_width = match edge {
      WMSZ_LEFT | WMSZ_RIGHT => true,
      WMSZ_TOP | WMSZ_BOTTOM => false,
      _ => width / ratio >= height,
    };
    let (width, height) = match by_width {
      true => (width, width / ratio),
      false => (height * ratio, height),
    };
    let [width, height] = [width + extra[0], height + extra[1]].map(|value| value.round() as i32);
    match edge {
      WMSZ_TOP | WMSZ_TOPLEFT | WMSZ_TOPRIGHT => rect.top = rect.bottom - height,
      _ => rect.bottom = rect.top + height,
    }
    match edge {
      WMSZ_LEFT | WMSZ_TOPLEFT | WMSZ_BOTTOMLEFT => rect.left = rect.right - width,
      _ => rect.right = rect.left + width,
    }
  }

  fn zoomed(&self) -> bool {
    // SAFETY: a plain window query.
    unsafe { IsZoomed(self.hwnd) }.as_bool()
  }

  fn focused(&self) -> bool {
    // SAFETY: a plain query of this thread's active window.
    unsafe { GetActiveWindow() == self.hwnd }
  }

  fn state(&self) -> WindowState {
    state_of(
      self.hwnd,
      self.scale.get(),
      self.windowed.get().is_some(),
      self.resizing.get(),
    )
  }

  fn apply(&self, change: WindowChange) {
    let hwnd = self.hwnd;
    // SAFETY: plain window calls.
    let place = |after: HWND| unsafe {
      let _ = SetWindowPos(
        hwnd,
        Some(after),
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
      );
    };
    // SAFETY: plain window calls with the documented arguments.
    unsafe {
      match change {
        WindowChange::Frame(bounds) => {
          let pixels = bounds.scale(self.scale.get()).to_array();
          reposition(
            hwnd,
            pixels.map(|value| value.round() as i32),
            SET_WINDOW_POS_FLAGS::default(),
          );
        }
        WindowChange::Center => {
          let mut frame = RECT::default();
          if let Some(info) = monitor_info(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST))
            && GetWindowRect(hwnd, &mut frame).is_ok()
          {
            let work = info.rcWork;
            let x = (work.left + work.right - (frame.right - frame.left)) / 2;
            let y = (work.top + work.bottom - (frame.bottom - frame.top)) / 2;
            reposition(hwnd, [x, y, 0, 0], SWP_NOSIZE);
          }
        }
        WindowChange::Show(true) => self.activate(),
        // As on macOS, an inactive show also brings the window to the top.
        WindowChange::Show(false) => {
          let _ = ShowWindow(hwnd, SW_SHOWNA);
          place(HWND_TOP);
        }
        WindowChange::Hide => {
          let _ = ShowWindow(hwnd, SW_HIDE);
        }
        // As in Electron, the next visible window below takes the focus.
        WindowChange::Blur if IsWindowVisible(hwnd).as_bool() => {
          let mut next = GetWindow(hwnd, GW_HWNDNEXT);
          while let Ok(window) = next {
            if IsWindowVisible(window).as_bool() {
              let _ = SetForegroundWindow(window);
              break;
            }
            next = GetWindow(window, GW_HWNDNEXT);
          }
        }
        WindowChange::Blur => {}
        WindowChange::Restore => {
          let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        WindowChange::SizeLimits(min, max) => {
          self.limits.set((min, max));
          self.fit_limits();
        }
        WindowChange::AlwaysOnTop(level) => place(if level != 0 {
          HWND_TOPMOST
        } else {
          HWND_NOTOPMOST
        }),
        // As in Chromium, only a resizable window has the maximize box.
        WindowChange::Resizable(on) => {
          self.set_style(WS_THICKFRAME, on);
          self.set_style(WS_MAXIMIZEBOX, on && self.maximizable.get());
        }
        WindowChange::Minimizable(on) => self.set_style(WS_MINIMIZEBOX, on),
        WindowChange::Maximizable(on) => {
          self.maximizable.set(on);
          self.set_style(WS_MAXIMIZEBOX, on && self.has(WS_THICKFRAME));
        }
        WindowChange::Closable(on) => {
          self.closable.set(on);
          let state = if on { MF_ENABLED } else { MF_GRAYED };
          let _ = EnableMenuItem(GetSystemMenu(hwnd, false), SC_CLOSE, MF_BYCOMMAND | state);
        }
        WindowChange::Movable(on) => self.movable.set(on),
        WindowChange::Background(color) => {
          *lock(&self.frames.background) = Some(color);
        }
        WindowChange::ContentProtection(true) => {
          let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        }
        WindowChange::ContentProtection(false) => {
          let _ = SetWindowDisplayAffinity(hwnd, WDA_NONE);
        }
        WindowChange::Parent(parent, modal) => {
          let owner = match parent {
            Some(rwh::RawWindowHandle::Win32(handle)) => handle.hwnd.get(),
            _ => 0,
          };
          let shown = IsWindowVisible(hwnd).as_bool();
          if shown {
            self.block_owner(false);
          }
          SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, owner);
          self.modal.set(modal);
          if shown {
            self.block_owner(true);
          }
          self.taskbar(true);
        }
        WindowChange::Opacity(_) | WindowChange::IgnoreMouse(..) => {
          match change {
            WindowChange::Opacity(value) => {
              self.opacity.set((value.clamp(0., 1.) * 255.).round() as u8);
            }
            WindowChange::IgnoreMouse(ignore, _) => self.set_ex_style(WS_EX_TRANSPARENT, ignore),
            _ => {}
          }
          // A click goes through only a layered window. A layered window shows only after its alpha is set.
          let layered = self.opacity.get() < 255 || self.ex_style().contains(WS_EX_TRANSPARENT);
          self.set_ex_style(WS_EX_LAYERED, layered);
          if layered {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), self.opacity.get(), LWA_ALPHA);
          }
        }
        // Without the system frame there is no shadow. Framed windows keep it, so their title bar stays.
        WindowChange::Shadow(on) if self.chromeless => {
          let policy = if on {
            DWMNCRP_ENABLED
          } else {
            DWMNCRP_DISABLED
          };
          let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            (&raw const policy).cast(),
            size_of_val(&policy) as u32,
          );
        }
        WindowChange::Shadow(_) => {}
        WindowChange::Focusable(on) => {
          self.set_ex_style(WS_EX_NOACTIVATE, !on);
          self.taskbar(true);
        }
        WindowChange::AspectRatio(ratio, extra) => self.aspect.set(Some((ratio, extra))),
        WindowChange::Enabled(on) => {
          let _ = EnableWindow(hwnd, on);
        }
        WindowChange::FullScreenable(on) => self.fullscreenable.set(on),
        WindowChange::SkipTaskbar(on) => {
          self.skip_taskbar.set(on);
          self.taskbar(true);
        }
        WindowChange::Flash(on) => {
          let flags = if on {
            FLASHW_ALL | FLASHW_TIMERNOFG
          } else {
            FLASHW_STOP
          };
          let _ = FlashWindowEx(&FLASHWINFO {
            cbSize: size_of::<FLASHWINFO>() as u32,
            hwnd,
            dwFlags: flags,
            ..Default::default()
          });
          return;
        }
        WindowChange::Progress(progress) => {
          self.progress.set(progress);
          self.show_progress();
          return;
        }
        WindowChange::CancelComposition => {
          let context = ImmGetContext(hwnd);
          if !context.is_invalid() {
            let _ = ImmNotifyIME(context, NI_COMPOSITIONSTR, CPS_CANCEL, 0);
          }
          let _ = ImmReleaseContext(hwnd, context);
          return;
        }
        // As in Chrome, a password field takes no input method.
        WindowChange::TextInput(kind) => {
          self.sync_ime(kind == 1);
          return;
        }
        // macOS only.
        WindowChange::AllWorkspaces(..)
        | WindowChange::Vibrancy(..)
        | WindowChange::Edited(_)
        | WindowChange::HiddenInMissionControl(_)
        | WindowChange::ExcludedFromWindowsMenu(_) => return,
      }
    }
    events().changed(self.callbacks);
  }

  fn zoom(&self) {
    let show = if self.zoomed() {
      SW_RESTORE
    } else {
      SW_MAXIMIZE
    };
    // SAFETY: a plain window call, which runs after the current message.
    let _ = unsafe { ShowWindowAsync(self.hwnd, show) };
  }

  // As in Chromium, a maximized window is restored first and maximized again after, so the system never
  // fits a fullscreen window to the work area.
  fn switch_fullscreen(&self) {
    let hwnd = self.hwnd;
    // `windowed` changes before the frame does, since WM_NCCALCSIZE reads it.
    let (style, rect, maximize) = match self.windowed.take() {
      Some((style, rect, maximized)) => (style, rect, maximized),
      None if !self.fullscreenable.get() => return,
      None => {
        let maximized = self.zoomed();
        let mut frame = RECT::default();
        // SAFETY: plain window and monitor calls.
        let monitor = unsafe {
          if maximized {
            let _ = ShowWindow(hwnd, SW_RESTORE);
          }
          let _ = GetWindowRect(hwnd, &mut frame);
          MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)
        };
        let Some(info) = monitor_info(monitor) else {
          return;
        };
        let kept = self.style();
        self.windowed.set(Some((kept, frame, maximized)));
        let chrome = WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MAXIMIZEBOX | WS_MINIMIZEBOX;
        (kept & !(chrome.0 as isize), info.rcMonitor, false)
      }
    };
    let fullscreen = self.windowed.get().is_some();
    self.frames.fullscreen.store(fullscreen, Ordering::Release);
    // A fullscreen window is rude, so the taskbar goes behind it.
    polite(hwnd, !fullscreen);
    // SAFETY: plain window calls. The frame change below applies the style.
    unsafe {
      SetWindowLongPtrW(hwnd, GWL_STYLE, style);
      reposition(hwnd, extent(rect), SWP_FRAMECHANGED);
      if maximize {
        let _ = ShowWindow(hwnd, SW_MAXIMIZE);
      }
    }
    events().changed(self.callbacks);
  }

  fn activate(&self) {
    let hwnd = self.hwnd;
    // SAFETY: plain window and input calls.
    unsafe {
      if self.ex_style().contains(WS_EX_NOACTIVATE) {
        let _ = ShowWindow(hwnd, SW_SHOWNA);
        return;
      }
      let show = match (IsIconic(hwnd).as_bool(), IsWindowVisible(hwnd).as_bool()) {
        (true, _) => Some(SW_RESTORE),
        (false, false) => Some(SW_SHOW),
        (false, true) => None,
      };
      if let Some(show) = show {
        let _ = ShowWindow(hwnd, show);
      }
      if GetForegroundWindow() == hwnd {
        return;
      }
      // Windows lets a process take the foreground only after input, so an Alt press comes first.
      let alt = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
          ki: KEYBDINPUT {
            wVk: VK_MENU,
            dwFlags: flags,
            ..Default::default()
          },
        },
      };
      SendInput(
        &[alt(KEYBD_EVENT_FLAGS(0)), alt(KEYEVENTF_KEYUP)],
        size_of::<INPUT>() as i32,
      );
      let _ = SetForegroundWindow(hwnd);
    }
  }

  fn press(&self, button: Button, at: POINT) -> usize {
    let (last, when, place, count) = self.press.get();
    // SAFETY: plain system queries.
    let again = unsafe {
      last == button
        && when.elapsed() <= Duration::from_millis(u64::from(GetDoubleClickTime()))
        && (at.x - place.x).abs() <= GetSystemMetrics(SM_CXDOUBLECLK)
        && (at.y - place.y).abs() <= GetSystemMetrics(SM_CYDOUBLECLK)
    };
    let count = if again { count + 1 } else { 1 };
    self.press.set((button, Instant::now(), at, count));
    count
  }

  // A window has one leave tracking, so a move between the client and the frame swaps it, as in Chromium.
  fn track(&self, flags: TRACKMOUSEEVENT_FLAGS) {
    let active = self.tracking.replace(flags);
    if active == flags {
      return;
    }
    for flags in [active | TME_CANCEL, flags] {
      if flags == TME_CANCEL {
        continue;
      }
      let mut request = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: flags,
        hwndTrack: self.hwnd,
        dwHoverTime: 0,
      };
      // SAFETY: a sized request for this window.
      let _ = unsafe { TrackMouseEvent(&mut request) };
    }
  }

  // The caret, or the character at `offset` from the composition start, in client pixels.
  fn text_rect(&self, offset: Option<usize>) -> Option<RECT> {
    let callbacks = self.callbacks;
    let range = match offset {
      None => events().selection(callbacks)?.range,
      Some(offset) => {
        let start = match events().composition(callbacks) {
          Some(composition) => composition.start,
          None => events().selection(callbacks)?.range.start,
        } + offset;
        start..start + 1
      }
    };
    let rect = events().rect_of(callbacks, range)?.scale(self.scale.get());
    let [left, top, width, height] = rect.to_array().map(|value| value.round() as i32);
    Some(RECT {
      left,
      top,
      right: left + width,
      bottom: top + height,
    })
  }

  // As in Chromium: the composition at the caret, and the candidates beside the caret line, not over it.
  fn place_ime(&self) {
    let Some(caret) = self.text_rect(None) else {
      return;
    };
    let at = POINT {
      x: caret.left,
      y: caret.top,
    };
    // SAFETY: the context is released after use, and the forms are locals.
    unsafe {
      let context = ImmGetContext(self.hwnd);
      if context.is_invalid() {
        return;
      }
      let _ = ImmSetCompositionWindow(
        context,
        &COMPOSITIONFORM {
          dwStyle: CFS_POINT,
          ptCurrentPos: at,
          ..Default::default()
        },
      );
      let language = GetKeyboardLayout(0).0 as u32 & 0x3FF;
      // Chinese IMEs take only a candidate position, and can hang with an excluded rect.
      let candidate = match language {
        LANG_CHINESE => CANDIDATEFORM {
          dwStyle: CFS_CANDIDATEPOS,
          ptCurrentPos: at,
          ..Default::default()
        },
        // Korean IMEs place the candidates below the point they get.
        _ => CANDIDATEFORM {
          dwStyle: CFS_EXCLUDE,
          ptCurrentPos: POINT {
            x: at.x,
            y: at.y + i32::from(language == LANG_KOREAN),
          },
          rcArea: caret,
          ..Default::default()
        },
      };
      let _ = ImmSetCandidateWindow(context, &candidate);
      let _ = ImmReleaseContext(self.hwnd, context);
    }
  }

  // The input method works only while the page has an editable focus.
  fn sync_ime(&self, enabled: bool) {
    if enabled == self.ime.replace(enabled) {
      return;
    }
    let hwnd = self.hwnd;
    // SAFETY: plain input method calls, and the context is released after use.
    unsafe {
      if enabled {
        let _ = ImmAssociateContextEx(hwnd, HIMC::default(), IACE_DEFAULT);
        return;
      }
      // The context belongs to the thread, so only a composition in this window ends.
      let context = ImmGetContext(hwnd);
      if GetFocus() == hwnd && !context.is_invalid() {
        let _ = ImmNotifyIME(context, NI_COMPOSITIONSTR, CPS_COMPLETE, 0);
      }
      let _ = ImmReleaseContext(hwnd, context);
      let _ = ImmAssociateContextEx(hwnd, HIMC::default(), 0);
    }
  }

  fn composition(&self, flags: u32) -> Option<isize> {
    let hwnd = self.hwnd;
    // SAFETY: the context is released after use.
    let context = unsafe { ImmGetContext(hwnd) };
    if context.is_invalid() {
      return None;
    }
    let callbacks = self.callbacks;
    if flags & GCS_RESULTSTR.0 != 0
      && let Some(text) = keys::composition_text(context, GCS_RESULTSTR)
    {
      events().insert(callbacks, None, &String::from_utf16_lossy(&text));
    }
    // A message without flags cancels the composition.
    let composing = match flags {
      0 => Some(Vec::new()),
      _ if flags & GCS_COMPSTR.0 != 0 => keys::composition_text(context, GCS_COMPSTR),
      _ => None,
    };
    match composing {
      Some(text) if !text.is_empty() => {
        let selected = (flags & GCS_CURSORPOS.0 != 0).then(|| {
          let at = keys::caret(context, text.len());
          at..at
        });
        events().compose(callbacks, None, &String::from_utf16_lossy(&text), selected);
      }
      Some(_) => events().clear_composition(callbacks),
      None => {}
    }
    // SAFETY: releases the context taken above.
    let _ = unsafe { ImmReleaseContext(hwnd, context) };
    self.place_ime();
    (flags == 0 || flags & (GCS_RESULTSTR.0 | GCS_COMPSTR.0) != 0).then_some(0)
  }

  // Characters come as UTF-16 units, so a surrogate pair waits for its second half.
  fn typed(&self, unit: u16) {
    let units = match self.surrogate.take() {
      Some(high) if (0xDC00..=0xDFFF).contains(&unit) => vec![high, unit],
      _ if (0xD800..=0xDBFF).contains(&unit) => {
        self.surrogate.set(Some(unit));
        return;
      }
      _ => vec![unit],
    };
    let Ok(text) = String::from_utf16(&units) else {
      return;
    };
    if text.chars().any(char::is_control) {
      return;
    }
    events().insert(self.callbacks, None, &text);
  }

  fn wheel(&self, msg: u32, wparam: WPARAM, lparam: LPARAM) {
    let modifiers = keys::held();
    let sideways = msg == WM_MOUSEHWHEEL || modifiers.shift();
    let mut per_notch = 3u32;
    let action = if sideways {
      SPI_GETWHEELSCROLLCHARS
    } else {
      SPI_GETWHEELSCROLLLINES
    };
    setting(action, &mut per_notch);
    let delta = (wparam.0 >> 16) as i16;
    let notches = f32::from(delta) / WHEEL_DELTA as f32;
    // "One screen at a time" is WHEEL_PAGESCROLL: a notch moves most of the content size, in pixels, as in Chrome.
    let page = per_notch == u32::MAX;
    // Precision touchpads send parts of a notch. Those scroll in pixels, 100/3 for a line as in Chrome.
    let precise = !page && delta % WHEEL_DELTA as i16 != 0;
    let size = self.client().size;
    let step = match (page, sideways) {
      (false, _) if precise => per_notch as f32 * 100. / 3.,
      (false, _) => per_notch as f32,
      (true, true) => f32::from(size.width) * 0.875,
      (true, false) => f32::from(size.height) * 0.875,
    };
    // A tilt to the right scrolls right, which is the opposite sign of a wheel turn.
    let lines = notches * step * if msg == WM_MOUSEHWHEEL { -1. } else { 1. };
    events().input(
      self.callbacks,
      Event::Wheel {
        at: self.points(self.screen_point(lparam)),
        delta: if sideways {
          point(lines, 0.)
        } else {
          point(0., lines)
        },
        lines: !page && !precise,
        phase: WheelPhase::None,
        modifiers,
      },
    );
  }

  fn files(&self, drop: HDROP) {
    // SAFETY: the drop handle is valid until DragFinish, and each name fills a buffer of its length.
    let (paths, mut at) = unsafe {
      let count = DragQueryFileW(drop, u32::MAX, None);
      let paths = (0..count)
        .filter_map(|index| {
          let mut name = vec![0u16; DragQueryFileW(drop, index, None) as usize + 1];
          let len = DragQueryFileW(drop, index, Some(&mut name)) as usize;
          (len > 0).then(|| PathBuf::from(String::from_utf16_lossy(&name[..len])))
        })
        .collect();
      (paths, POINT::default())
    };
    // SAFETY: as above, and the handle is freed last.
    unsafe {
      let _ = DragQueryPoint(drop, &mut at);
      DragFinish(drop);
    }
    let at = self.points(at);
    let types = Vec::new();
    events().input(self.callbacks, Event::FileEnter { at, paths, types });
    let items = Vec::new();
    events().input(self.callbacks, Event::FileDrop { at, items });
  }

  // `None` leaves the message to the default handling.
  fn message(&self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<isize> {
    let hwnd = self.hwnd;
    let callbacks = self.callbacks;
    let scale = self.scale.get();
    let button = || match msg {
      WM_LBUTTONDOWN | WM_LBUTTONUP | WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK | WM_NCLBUTTONUP => {
        Some(Button::Left)
      }
      WM_RBUTTONDOWN | WM_RBUTTONUP | WM_NCRBUTTONDOWN | WM_NCRBUTTONUP => Some(Button::Right),
      WM_MBUTTONDOWN | WM_MBUTTONUP | WM_NCMBUTTONDOWN | WM_NCMBUTTONUP => Some(Button::Middle),
      _ => match (wparam.0 >> 16) as u16 {
        XBUTTON1 => Some(Button::Back),
        XBUTTON2 => Some(Button::Forward),
        _ => None,
      },
    };
    // SAFETY: each message carries the documented parameters, and no borrow of the state lasts across a
    // window call.
    unsafe {
      match msg {
        WM_MOUSEACTIVATE => Some(match self.ex_style().contains(WS_EX_NOACTIVATE) {
          true => MA_NOACTIVATE,
          false => MA_ACTIVATE,
        } as isize),
        WM_ACTIVATE => {
          self
            .frames
            .active
            .store(u32::from(wparam.0 as u16) != WA_INACTIVE, Ordering::Release);
          if u32::from(wparam.0 as u16) != WA_INACTIVE {
            // Alt-tab can leave Alt held for us, since its release went to another window.
            let now = (keys::held(), keys::caps_lock());
            self.seen.set(Some(now));
            // Not `input`: it waits for the page thread, which can wait for main while it opens this window.
            events().input_later(callbacks, Event::ModifiersChanged { modifiers: now.0 });
          }
          events().focus_changed(callbacks);
          None
        }
        WM_MOVE => {
          if !self.sizing_loop.get() {
            events().changed(callbacks);
          }
          Some(0)
        }
        WM_ENTERSIZEMOVE => {
          self.sizing_loop.set(true);
          None
        }
        WM_EXITSIZEMOVE => {
          self.sizing_loop.set(false);
          self.resizing.set(false);
          self.frames.resizing.store(false, Ordering::Release);
          events().changed(callbacks);
          None
        }
        WM_SIZING => {
          self.resizing.set(true);
          self.frames.resizing.store(true, Ordering::Release);
          self.keep_aspect(wparam.0 as u32, &mut *(lparam.0 as *mut RECT));
          Some(1)
        }
        WM_SIZE if wparam.0 == SIZE_MINIMIZED as usize => {
          events().changed(callbacks);
          Some(0)
        }
        WM_SIZE => {
          let pixels = [lparam.0 as u32 & 0xFFFF, (lparam.0 as u32 >> 16) & 0xFFFF];
          *lock(&self.frames.pixels) = pixels;
          events().resized(
            callbacks,
            crate::size(px(pixels[0] as f32), px(pixels[1] as f32)) / scale,
            scale,
          );
          want_frames(&self.frames, true);
          // Live resizing draws at once, so the content keeps up with the frame.
          self.frames.tick(true);
          Some(0)
        }
        // The owner takes input again before the hide, so the system activates it.
        WM_WINDOWPOSCHANGING => {
          if (*(lparam.0 as *const WINDOWPOS))
            .flags
            .contains(SWP_HIDEWINDOW)
          {
            self.block_owner(false);
          }
          None
        }
        WM_WINDOWPOSCHANGED => {
          let flags = (*(lparam.0 as *const WINDOWPOS)).flags;
          let shown = flags.contains(SWP_SHOWWINDOW);
          if shown {
            self.block_owner(true);
          }
          if shown {
            want_frames(&self.frames, true);
          }
          if shown || flags.contains(SWP_HIDEWINDOW) {
            events().changed(callbacks);
          }
          None
        }
        WM_GETMINMAXINFO => {
          let (min, max) = self.limits.get();
          let [left, top, right, bottom] = insets(hwnd);
          let info = &mut *(lparam.0 as *mut MINMAXINFO);
          let side = |length: Pixels, inset: i32| (length.0 * scale).round() as i32 + inset;
          if min.width.0 > 0. || min.height.0 > 0. {
            let track = &mut info.ptMinTrackSize;
            track.x = track.x.max(side(min.width, left + right));
            track.y = track.y.max(side(min.height, top + bottom));
          }
          if max.width.0 > 0. {
            info.ptMaxTrackSize.x = side(max.width, left + right);
          }
          if max.height.0 > 0. {
            info.ptMaxTrackSize.y = side(max.height, top + bottom);
          }
          Some(0)
        }
        // Without a title bar the client area starts at the top edge. A maximized window hangs its
        // border off the display, so its content moves down by that much.
        WM_NCCALCSIZE if self.chromeless && self.windowed.get().is_none() && wparam.0 != 0 => {
          let params = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
          let top = params.rgrc[0].top;
          let result = DefWindowProcW(hwnd, msg, wparam, lparam);
          params.rgrc[0].top = top + if self.zoomed() { border(hwnd).1 } else { 0 };
          Some(result.0)
        }
        WM_DPICHANGED => {
          let scale = f32::from(wparam.0 as u16) / USER_DEFAULT_SCREEN_DPI as f32;
          self.set_scale(scale);
          let mut rect = *(lparam.0 as *const RECT);
          if self.zoomed()
            && let Some(info) = monitor_info(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST))
          {
            rect = info.rcWork;
          }
          let pixels = *lock(&self.frames.pixels);
          reposition(hwnd, extent(rect), SET_WINDOW_POS_FLAGS::default());
          // A new pixel size came with `WM_SIZE`, which sent the scale already.
          if *lock(&self.frames.pixels) == pixels {
            events().resized(callbacks, self.client().size, scale);
          }
          Some(0)
        }
        WM_NCHITTEST => {
          if self.windowed.get().is_some() {
            return None;
          }
          let at = self.screen_point(lparam);
          let in_drag = || {
            let (zoom, shapes) = &*lock(&self.frames.drag);
            let at = self.points(at) / *zoom;
            (shapes.iter().rev())
              .find(|shape| shape.contains(at))
              .is_some_and(|top| top.drag)
          };
          let drag = (self.movable.get() && in_drag()).then_some(HTCAPTION as isize);
          if !self.chromeless {
            return drag;
          }
          // The default hit test has no top resize edge once the title bar is gone.
          let (side, top) = border(hwnd);
          if !self.has(WS_THICKFRAME) || self.zoomed() || !(0..=top).contains(&at.y) {
            return drag;
          }
          // The corners are as wide as the side border.
          let mut client = RECT::default();
          let _ = GetClientRect(hwnd, &mut client);
          let edge = if at.x < side {
            HTTOPLEFT
          } else if at.x >= client.right - side {
            HTTOPRIGHT
          } else {
            HTTOP
          };
          Some(edge as isize)
        }
        WM_PAINT => {
          self.frames.tick(true);
          let _ = ValidateRect(Some(hwnd), None);
          Some(0)
        }
        WM_ERASEBKGND => Some(1),
        // Main decides about closing and closes the window itself.
        WM_CLOSE => {
          if self.closable.get() {
            crate::native::window_event(callbacks.id, crate::native::WindowEvent::CloseRequested);
          }
          Some(0)
        }
        WM_DESTROY => {
          want_frames(&self.frames, false);
          for icon in self.icons.take() {
            if !icon.is_invalid() {
              let _ = DestroyIcon(icon);
            }
          }
          Some(0)
        }
        WM_SYSCOMMAND => {
          let command = wparam.0 as u32 & 0xFFF0;
          let blocked = command == SC_MOVE && !self.movable.get()
            || command == SC_CLOSE && !self.closable.get();
          blocked.then_some(0)
        }
        WM_MOUSEMOVE => {
          self.track(TME_LEAVE);
          let flags = MODIFIERKEYS_FLAGS(wparam.0 as u32);
          let held = [
            (MK_LBUTTON, Button::Left),
            (MK_RBUTTON, Button::Right),
            (MK_MBUTTON, Button::Middle),
            (MK_XBUTTON1, Button::Back),
            (MK_XBUTTON2, Button::Forward),
          ]
          .into_iter()
          .find_map(|(flag, button)| flags.contains(flag).then_some(button));
          let at = self.points(word(lparam.0));
          self.pointer.set(at);
          events().input(
            callbacks,
            Event::PointerMove {
              at,
              held,
              modifiers: keys::held(),
              pen: None,
            },
          );
          Some(0)
        }
        WM_NCMOUSEMOVE => {
          self.track(TME_LEAVE | TME_NONCLIENT);
          let at = self.points(self.screen_point(lparam));
          self.pointer.set(at);
          let taken = events().input(
            callbacks,
            Event::PointerMove {
              at,
              held: None,
              modifiers: keys::held(),
              pen: None,
            },
          );
          taken.then_some(0)
        }
        WM_MOUSELEAVE | WM_NCMOUSELEAVE => {
          self.tracking.set(TRACKMOUSEEVENT_FLAGS::default());
          // A move between the page and its drag areas is no leave: the next move tracks again.
          let (mut cursor, mut client) = (POINT::default(), RECT::default());
          if GetCursorPos(&mut cursor).is_ok()
            && WindowFromPoint(cursor) == hwnd
            && ScreenToClient(hwnd, &mut cursor).as_bool()
            && GetClientRect(hwnd, &mut client).is_ok()
            && PtInRect(&client, cursor).as_bool()
          {
            return Some(0);
          }
          events().input(
            callbacks,
            Event::PointerLeave {
              at: self.pointer.get(),
            },
          );
          Some(0)
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN => {
          let button = button()?;
          SetCapture(hwnd);
          self.held.set(self.held.get() | 1 << button as u8);
          let at = word(lparam.0);
          events().input(
            callbacks,
            Event::PointerDown {
              at: self.points(at),
              button,
              modifiers: keys::held(),
              clicks: self.press(button, at),
              pen: None,
            },
          );
          // X buttons report that they were handled.
          Some(isize::from(msg == WM_XBUTTONDOWN))
        }
        WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP | WM_XBUTTONUP => {
          let button = button()?;
          self.held.set(self.held.get() & !(1 << button as u8));
          if self.held.get() == 0 {
            let _ = ReleaseCapture();
          }
          events().input(
            callbacks,
            Event::PointerUp {
              at: self.points(word(lparam.0)),
              button,
              modifiers: keys::held(),
              clicks: self.press.get().3,
              pen: None,
            },
          );
          Some(isize::from(msg == WM_XBUTTONUP))
        }
        // Another window or the system took the mouse. Like Chrome, the page gets no release for it.
        WM_CAPTURECHANGED if lparam.0 != hwnd.0 as isize => {
          self.held.set(0);
          Some(0)
        }
        // The caption moves the window, as the drag areas of the page ask.
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK | WM_NCRBUTTONDOWN | WM_NCMBUTTONDOWN
        | WM_NCLBUTTONUP | WM_NCRBUTTONUP | WM_NCMBUTTONUP
          if wparam.0 as u32 == HTCAPTION =>
        {
          None
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK | WM_NCRBUTTONDOWN | WM_NCMBUTTONDOWN => {
          let button = button()?;
          let at = self.screen_point(lparam);
          let taken = events().input(
            callbacks,
            Event::PointerDown {
              at: self.points(at),
              button,
              modifiers: keys::held(),
              clicks: self.press(button, at),
              pen: None,
            },
          );
          let hit = wparam.0 as u32;
          if taken {
            return Some(0);
          }
          // The buttons act on release, like the default ones.
          let title_button = matches!(hit, HTMINBUTTON | HTMAXBUTTON | HTCLOSE);
          (button == Button::Left && title_button).then(|| {
            self.button_down.set(Some(hit));
            0
          })
        }
        WM_NCLBUTTONUP | WM_NCRBUTTONUP | WM_NCMBUTTONUP => {
          let button = button()?;
          let taken = events().input(
            callbacks,
            Event::PointerUp {
              at: self.points(self.screen_point(lparam)),
              button,
              modifiers: keys::held(),
              clicks: 1,
              pen: None,
            },
          );
          if taken {
            return Some(0);
          }
          let hit = wparam.0 as u32;
          if button != Button::Left || self.button_down.take() != Some(hit) {
            return None;
          }
          match hit {
            HTMINBUTTON if self.has(WS_MINIMIZEBOX) => {
              let _ = ShowWindowAsync(hwnd, SW_MINIMIZE);
            }
            HTMAXBUTTON if self.has(WS_MAXIMIZEBOX) => self.zoom(),
            HTCLOSE => {
              let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            _ => {}
          }
          Some(0)
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
          self.wheel(msg, wparam, lparam);
          Some(0)
        }
        WM_KEYUP | WM_SYSKEYUP => {
          if let Some(event) = keys::key(&self.seen, wparam, lparam, false)
            && !crate::native::key(callbacks.id, &event, &|| {
              events().composition(callbacks).is_some()
            })
          {
            events().input(callbacks, event);
          }
          // Taking the release also keeps Alt from opening the window menu.
          Some(0)
        }
        WM_CHAR => {
          self.typed(wparam.0 as u16);
          Some(0)
        }
        // The page had Alt and the key already. The default handling beeps, as the window has no menu.
        // Alt+Space still opens the window menu.
        WM_SYSCHAR if wparam.0 != usize::from(b' ') => Some(0),
        WM_IME_STARTCOMPOSITION => {
          self.place_ime();
          Some(0)
        }
        // The page draws the composition, so the input method shows no window of its own for it.
        WM_IME_SETCONTEXT => {
          let flags = LPARAM(lparam.0 & !(ISC_SHOWUICOMPOSITIONWINDOW as isize));
          Some(DefWindowProcW(hwnd, msg, wparam, flags).0)
        }
        // Input methods built on TSF place their candidates by this answer.
        WM_IME_REQUEST if wparam.0 as u32 == IMR_QUERYCHARPOSITION => {
          let position = &mut *(lparam.0 as *mut IMECHARPOSITION);
          let Some(rect) = self.text_rect(Some(position.dwCharPos as usize)) else {
            return Some(0);
          };
          let (mut origin, mut client) = (POINT::default(), RECT::default());
          let _ = ClientToScreen(hwnd, &mut origin);
          let _ = GetClientRect(hwnd, &mut client);
          position.pt = POINT {
            x: origin.x + rect.left,
            y: origin.y + rect.top,
          };
          position.cLineHeight = (rect.bottom - rect.top) as u32;
          position.rcDocument = RECT {
            left: origin.x,
            top: origin.y,
            right: origin.x + client.right,
            bottom: origin.y + client.bottom,
          };
          Some(1)
        }
        WM_IME_COMPOSITION => self.composition(lparam.0 as u32),
        WM_IME_ENDCOMPOSITION => {
          events().clear_composition(callbacks);
          None
        }
        WM_SETCURSOR if lparam.0 as u32 & 0xFFFF == HTCLIENT => {
          SetCursor(current_cursor());
          Some(1)
        }
        WM_DROPFILES => {
          self.files(HDROP(wparam.0 as _));
          Some(0)
        }
        // The shell adds the button of each shown window again, so the button state follows.
        _ if msg == button_created() => {
          self.taskbar(false);
          self.show_progress();
          Some(0)
        }
        _ => None,
      }
    }
  }
}

unsafe extern "system" fn window_proc(
  hwnd: HWND,
  msg: u32,
  wparam: WPARAM,
  lparam: LPARAM,
) -> LRESULT {
  // SAFETY: the user data is the state that `Window::open` set, until `WM_NCDESTROY` takes it back.
  unsafe {
    let raw = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Shared;
    if raw.is_null() {
      return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    // The window can close while a message runs, so each message holds a count of the state.
    Rc::increment_strong_count(raw);
    let shared = Rc::from_raw(raw);
    let result = match shared.message(msg, wparam, lparam) {
      Some(result) => LRESULT(result),
      None => DefWindowProcW(hwnd, msg, wparam, lparam),
    };
    // After this message the window is gone, and so is its count of the state.
    if let WM_NCDESTROY = msg {
      SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
      drop(Rc::from_raw(raw));
    }
    result
  }
}
