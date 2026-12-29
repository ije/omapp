mod d3d;
mod keys;
mod window;

use super::threads::{self, Task};
use crate::text::windows::{extent, setting};
use crate::{Cursor, Rect, WindowOptions, platform::Callbacks, platform::lock, point, px, size};
use anyhow::Result;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering::*};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::{cell::RefCell, ffi::c_void, thread, time::Duration, time::Instant};
pub(super) use threads::run_after;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::{Dwm::*, Gdi::*};
use windows::Win32::System::{DataExchange::*, Memory::*, Ole::*, Threading::*};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::UI::{HiDpi::*, WindowsAndMessaging::*};
use windows::{Win32::System::LibraryLoader::GetModuleHandleW, core::PCWSTR, core::w};

pub(crate) use d3d::Atlas;
pub(crate) use d3d::prewarm;
pub(crate) use window::Window;
pub use window::{WindowControl, accent_color, caret_blink, system_theme, theme_source};

const WM_WAKE: u32 = WM_APP + 1;

static HOST: AtomicIsize = AtomicIsize::new(0);
static MAIN: AtomicU32 = AtomicU32::new(0);
static ALARM: OnceLock<PTP_TIMER> = OnceLock::new();
static POINTER_SHAPE: AtomicIsize = AtomicIsize::new(0);

#[derive(Default)]
struct Timers {
  count: u64,
  due: BTreeMap<(Instant, u64), Box<dyn FnOnce()>>,
}

thread_local! {
    static TIMERS: RefCell<Timers> = RefCell::default();
}

fn host() -> HWND {
  HWND(HOST.load(Acquire) as _)
}

pub(crate) fn on_main() -> bool {
  // Before an app runs there is no main thread to wait for, so each thread does its own work.
  let main = MAIN.load(Acquire);
  // SAFETY: a plain thread query.
  main == 0 || unsafe { GetCurrentThreadId() } == main
}

// Another program can hold the clipboard for a short time. Try again like Chrome: 5 times, 5 ms apart.
fn open_clipboard() -> bool {
  (0..5).any(|attempt| {
    if attempt > 0 {
      thread::sleep(Duration::from_millis(5));
    }
    // SAFETY: the caller closes the clipboard.
    unsafe { OpenClipboard(Some(host())).is_ok() }
  })
}

fn current_cursor() -> Option<HCURSOR> {
  let handle = POINTER_SHAPE.load(Relaxed);
  (handle != 0).then_some(HCURSOR(handle as _))
}

pub(crate) fn native_post(task: Task) {
  threads::enqueue_main(task);
  wake();
}

// Posts one wake for any number of tasks. A failed post leaves the flag clear for the next try.
fn wake() {
  if !threads::signal_main() {
    return;
  }
  // SAFETY: posting to a window of this process.
  if unsafe { PostMessageW(Some(host()), WM_WAKE, WPARAM(0), LPARAM(0)) }.is_err() {
    threads::clear_wake();
  }
}

// Runs the work that is due now. Work that it adds waits for the next wake, so input and frames get a turn.
fn drain() {
  threads::clear_wake();
  let count = threads::main_count();
  for _ in 0..count {
    let Some(task) = threads::take_main() else {
      break;
    };
    let more = threads::main_count() != 0;
    // A task can run a message loop of its own, which takes the rest.
    if more {
      wake();
    }
    task();
  }
  let (now, end) = (Instant::now(), TIMERS.with_borrow(|timers| timers.count));
  while let Some(f) = TIMERS.with_borrow_mut(|timers| {
    let timer = timers.due.first_entry()?;
    let (at, number) = *timer.key();
    (at <= now && number < end).then(|| timer.remove())
  }) {
    set_alarm();
    f();
  }
  set_alarm();
}

// `WM_TIMER` comes only when no other message waits, not even a paint, so busy windows would hold it back.
fn set_alarm() {
  let next = TIMERS.with_borrow(|timers| timers.due.first_key_value().map(|(key, _)| key.0));
  let Some(next) = next else {
    return;
  };
  let wait = next.saturating_duration_since(Instant::now());
  if wait.is_zero() {
    return wake();
  }
  // SAFETY: the timer is never closed, and its callback only posts a message.
  let alarm = ALARM.get_or_init(|| unsafe {
    CreateThreadpoolTimer(Some(alarm), None, None).expect("the timer must open")
  });
  // A negative time counts from now, in units of 100 ns.
  let time = -i64::try_from(wait.as_nanos().div_ceil(100)).unwrap_or(i64::MAX);
  let time = FILETIME {
    dwLowDateTime: time as u32,
    dwHighDateTime: (time >> 32) as u32,
  };
  // SAFETY: the timer is live, and the time is a local.
  unsafe { SetThreadpoolTimer(*alarm, Some(&time), 0, None) };
}

unsafe extern "system" fn alarm(_: PTP_CALLBACK_INSTANCE, _: *mut c_void, _: PTP_TIMER) {
  wake();
}

// Timers run on the thread that set them, which is the main thread.
pub(crate) fn native_after(delay: Duration, f: impl FnOnce() + 'static) {
  let first = TIMERS.with_borrow_mut(|timers| {
    timers.count += 1;
    let key = (Instant::now() + delay, timers.count - 1);
    timers.due.insert(key, Box::new(f));
    timers
      .due
      .first_key_value()
      .is_some_and(|(first, _)| *first == key)
  });
  if first {
    set_alarm();
  }
}

pub(crate) struct Platform;

// Warning: the cursor is one for the process, so only the active window sets it. A window that becomes active again
// keeps the cursor of the last window until the pointer moves to another cursor.
impl Window {
  pub fn set_cursor(&self, cursor: Cursor) -> bool {
    if !self.is_active() {
      return false;
    }
    let apply = move || {
      let handle = self::set_cursor(cursor);
      // SAFETY: the window thread owns the cursor for its input queue.
      unsafe { SetCursor(handle) };
    };
    if on_main() {
      apply();
    } else {
      native_post(Box::new(apply));
    }
    true
  }
}

impl Platform {
  pub fn new() -> Self {
    if HOST.load(Acquire) != 0 {
      return Self;
    }
    // SAFETY: process setup and a hidden window on this thread, which becomes the main thread.
    unsafe {
      let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
      let _ = OleInitialize(None);
      let instance = GetModuleHandleW(None).unwrap_or_default();
      let class = WNDCLASSW {
        lpfnWndProc: Some(host_proc),
        hInstance: instance.into(),
        lpszClassName: w!("OmappHost"),
        ..Default::default()
      };
      RegisterClassW(&class);
      // A top-level window, unlike a message-only one, also gets the session end and setting changes.
      let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW,
        class.lpszClassName,
        None,
        WINDOW_STYLE::default(),
        0,
        0,
        0,
        0,
        None,
        None,
        Some(class.hInstance),
        None,
      )
      .expect("the host window must open");
      MAIN.store(GetCurrentThreadId(), Release);
      HOST.store(hwnd.0 as isize, Release);
    }
    self::set_cursor(Cursor::Default);
    // Tasks posted before the host existed wait for this wake.
    threads::clear_wake();
    if threads::main_count() != 0 {
      wake();
    }
    Self
  }

  pub fn run(&self, on_launch: Box<dyn FnOnce()>) {
    on_launch();
    let mut next = MSG::default();
    // SAFETY: the message loop of this thread.
    unsafe {
      // A negative result is an error, which also ends the loop.
      'run: while GetMessageW(&mut next, None, 0, 0).0 > 0 {
        let woken = next.message == WM_WAKE;
        dispatch(&next);
        // Posted messages come before input and paints, so each wake lets one of both through.
        for kind in [PM_QS_INPUT, PM_QS_PAINT] {
          if woken && PeekMessageW(&mut next, None, 0, 0, PM_REMOVE | kind).as_bool() {
            if next.message == WM_QUIT {
              break 'run;
            }
            dispatch(&next);
          }
        }
      }
    }
    crate::native::quit_handler();
  }

  pub fn quit() {
    // The quit handlers need the app, which is in use while this runs.
    native_post(Box::new(|| {
      if crate::native::should_quit() {
        // SAFETY: ends the message loop of this thread.
        unsafe {
          PostQuitMessage(0);
        }
      }
    }));
  }

  pub fn activate(_: bool) {}

  pub fn read_clipboard(&self) -> Vec<(String, Vec<u8>)> {
    read_clipboard(None, true)
  }

  pub fn write_clipboard(&self, items: Vec<(String, Vec<u8>)>) {
    clipboard::write(items);
  }

  pub fn primary_display_bounds(&self) -> Option<Rect> {
    // SAFETY: a plain monitor query.
    let primary = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
    Some(points(
      monitor_info(primary)?.rcWork,
      monitor_scale(primary),
    ))
  }

  pub fn open_window(&self, options: &WindowOptions, callbacks: Callbacks) -> Result<Window> {
    Window::open(options, callbacks)
  }
}

// Reads the clipboard by page types, only `only` when set, and without the bytes when `data` is false. The text
// formats become UTF-8, `CF_HDROP` the `file:` URLs of `text/uri-list`, and `CF_DIB` or `CF_DIBV5` a BMP file.
fn read_clipboard(only: Option<&str>, data: bool) -> Vec<(String, Vec<u8>)> {
  let mut items: Vec<(String, Vec<u8>)> = Vec::new();
  // SAFETY: each handle stays locked while its bytes are copied, and the copy stays in the allocation.
  unsafe {
    if !open_clipboard() {
      return items;
    }
    let mut format = 0;
    loop {
      format = EnumClipboardFormats(format);
      if format == 0 {
        break;
      }
      let mut name = [0u16; 128];
      let name = match GetClipboardFormatNameW(format, &mut name) {
        0 if format == u32::from(CF_UNICODETEXT.0) => "text/plain".to_owned(),
        0 if format == u32::from(CF_HDROP.0) => "CF_HDROP".to_owned(),
        0 if format == u32::from(CF_DIB.0) || format == u32::from(CF_DIBV5.0) => {
          "CF_DIB".to_owned()
        }
        0 => continue,
        length => String::from_utf16_lossy(&name[..length as usize]),
      };
      let mime = match name.as_str() {
        "HTML Format" => "text/html",
        "PNG" => "image/png",
        "CF_DIB" => "image/bmp",
        "Rich Text Format" => "text/rtf",
        "UniformResourceLocatorW" | "CF_HDROP" => "text/uri-list",
        name if name.contains('/') => name,
        _ => continue,
      }
      .to_owned();
      if only.is_some_and(|only| only != mime) || items.iter().any(|(seen, _)| *seen == mime) {
        continue;
      }
      if !data {
        items.push((mime, Vec::new()));
        continue;
      }
      let Ok(handle) = GetClipboardData(format) else {
        continue;
      };
      if name == "CF_HDROP" {
        let drop = HDROP(handle.0);
        let mut urls = Vec::new();
        for index in 0..DragQueryFileW(drop, u32::MAX, None) {
          let mut path = vec![0; DragQueryFileW(drop, index, None) as usize + 1];
          let length = DragQueryFileW(drop, index, Some(&mut path)) as usize;
          let path = String::from_utf16_lossy(&path[..length]).replace('\\', "/");
          // `C:/a` becomes `file:///C:/a`, and a share `//host/a` becomes `file://host/a`.
          let path = path
            .strip_prefix("//")
            .map_or_else(|| format!("/{path}"), str::to_owned);
          let mut url = String::from("file://");
          for byte in path.bytes() {
            match byte.is_ascii_alphanumeric() || b"/-._~:".contains(&byte) {
              true => url.push(char::from(byte)),
              false => url.push_str(&format!("%{byte:02X}")),
            }
          }
          urls.push(url);
        }
        items.push((mime, urls.join("\r\n").into_bytes()));
        continue;
      }
      let memory = HGLOBAL(handle.0);
      let locked = GlobalLock(memory).cast::<u8>();
      if locked.is_null() {
        continue;
      }
      // A run showed that GlobalSize gives the size that the writer asked for, also in another process.
      let all = std::slice::from_raw_parts(locked, GlobalSize(memory));
      let data = match name.as_str() {
        "text/plain" | "UniformResourceLocatorW" => {
          let wide = std::slice::from_raw_parts(locked.cast::<u16>(), all.len() / 2);
          let wide = wide.split(|&unit| unit == 0).next().unwrap_or(wide);
          String::from_utf16_lossy(wide).into_bytes()
        }
        // CF_HTML: a header with the byte offsets of the fragment in the HTML that follows.
        "HTML Format" => {
          let text = String::from_utf8_lossy(all);
          let offset = |key: &str| {
            let at = text.find(key)? + key.len();
            text[at..].lines().next()?.trim().parse::<usize>().ok()
          };
          match (offset("StartFragment:"), offset("EndFragment:")) {
            (Some(start), Some(end)) if start <= end && end <= all.len() => {
              all[start..end].to_vec()
            }
            _ => Vec::new(),
          }
        }
        // RTF ends at its NUL.
        "Rich Text Format" => all.split(|&byte| byte == 0).next().unwrap_or(all).to_vec(),
        // A BMP file is the bitmap after a header with the offset of its pixels, which follow the color masks of
        // `BI_BITFIELDS` and the palette.
        "CF_DIB" => dib_file(all).unwrap_or_default(),
        _ => all.to_vec(),
      };
      let _ = GlobalUnlock(memory);
      items.push((mime, data));
    }
    let _ = CloseClipboard();
  }
  items
}

// A BMP file is the bitmap after a header with the offset of its pixels, which follow the color masks of
// `BI_BITFIELDS` and the palette. Another program writes the bitmap, so a header that points past it gives `None`.
fn dib_file(all: &[u8]) -> Option<Vec<u8>> {
  let number = |at: usize| Some(u32::from_le_bytes(all.get(at..at + 4)?.try_into().ok()?));
  let (header, bits, compression, used) = (number(0)?, all.get(14..16)?, number(16)?, number(32)?);
  let bits = u16::from_le_bytes([bits[0], bits[1]]);
  let masks = match (header, compression) {
    (40, 3) => 12,
    (40, 6) => 16,
    _ => 0,
  };
  let colors = match used {
    0 if bits <= 8 => 1 << bits,
    used => u64::from(used),
  };
  let pixels = u64::from(header) + masks + colors * 4;
  if all.len() < 40 || pixels > all.len() as u64 {
    return None;
  }
  let mut file = Vec::with_capacity(14 + all.len());
  file.extend_from_slice(b"BM");
  file.extend_from_slice(&u32::try_from(14 + all.len()).ok()?.to_le_bytes());
  file.extend_from_slice(&[0; 4]);
  file.extend_from_slice(&(14 + pixels as u32).to_le_bytes());
  file.extend_from_slice(all);
  Some(file)
}

/// The system clipboard by page types, like `text/plain`. A bitmap of another program reads as an `image/bmp`
/// file, and `image/bmp` writes a bitmap.
pub mod clipboard {
  use super::*;

  pub fn text() -> Option<String> {
    let (_, text) = read_clipboard(Some("text/plain"), true).pop()?;
    String::from_utf8(text).ok()
  }

  pub fn types() -> Vec<String> {
    let types = read_clipboard(None, false).into_iter();
    types.map(|(kind, _)| kind).collect()
  }

  pub fn read(kind: &str) -> Option<Vec<u8>> {
    Some(read_clipboard(Some(kind), true).pop()?.1)
  }

  pub fn write(items: Vec<(String, Vec<u8>)>) {
    // SAFETY: each allocation holds its bytes, and the clipboard owns it once it takes it.
    unsafe {
      if !open_clipboard() {
        return;
      }
      let _ = EmptyClipboard();
      for (mime, data) in items {
        let wide = |data: &[u8]| {
          // A NUL would end the text early, so it becomes a space.
          String::from_utf8_lossy(data)
            .encode_utf16()
            .map(|unit| if unit == 0 { 0x20 } else { unit })
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<u8>>()
        };
        let register = |name: &str| {
          let name = name.encode_utf16().chain([0]).collect::<Vec<u16>>();
          RegisterClipboardFormatW(windows::core::PCWSTR(name.as_ptr()))
        };
        let (format, data) = match mime.as_str() {
          "text/plain" => (u32::from(CF_UNICODETEXT.0), wide(&data)),
          "text/uri-list" => (register("UniformResourceLocatorW"), wide(&data)),
          "text/rtf" => (register("Rich Text Format"), data),
          "image/png" => (register("PNG"), data),
          // The bitmap of a BMP file is after its 14-byte header.
          "image/bmp" if data.len() > 18 => {
            let header = u32::from_le_bytes([data[14], data[15], data[16], data[17]]);
            let format = if header >= 124 { CF_DIBV5 } else { CF_DIB };
            (u32::from(format.0), data[14..].to_vec())
          }
          "text/html" => {
            let head = "Version:0.9\r\nStartHTML:0000000000\r\nEndHTML:0000000000\r\nStartFragment:0000000000\r\nEndFragment:0000000000\r\n";
            let start = head.len() + "<html><body>\r\n<!--StartFragment-->".len();
            let end = start + data.len();
            let total = end + "<!--EndFragment-->\r\n</body></html>".len();
            let mut html = format!(
              "Version:0.9\r\nStartHTML:{:010}\r\nEndHTML:{total:010}\r\nStartFragment:{start:010}\r\nEndFragment:{end:010}\r\n<html><body>\r\n<!--StartFragment-->",
              head.len()
            )
            .into_bytes();
            html.extend_from_slice(&data);
            html.extend_from_slice(b"<!--EndFragment-->\r\n</body></html>\0");
            (register("HTML Format"), html)
          }
          _ => (register(&mime), data),
        };
        if format == 0 {
          continue;
        }
        let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1)) else {
          continue;
        };
        let locked = GlobalLock(memory).cast::<u8>();
        let taken = !locked.is_null() && {
          locked.copy_from_nonoverlapping(data.as_ptr(), data.len());
          let _ = GlobalUnlock(memory);
          SetClipboardData(format, Some(HANDLE(memory.0))).is_ok()
        };
        if !taken {
          let _ = GlobalFree(Some(memory));
        }
      }
      let _ = CloseClipboard();
    }
  }
}

fn dispatch(message: &MSG) {
  // Keys go to the key filter and the page before they turn into characters.
  if matches!(message.message, WM_KEYDOWN | WM_SYSKEYDOWN) && window::key_down(message) {
    return;
  }
  // SAFETY: a message of this thread.
  unsafe {
    let _ = TranslateMessage(message);
    DispatchMessageW(message);
  }
}

fn set_cursor(cursor: Cursor) -> Option<HCURSOR> {
  let handle = window::cursor(cursor);
  let raw = handle.map_or(0, |handle| handle.0 as isize);
  POINTER_SHAPE.store(raw, Relaxed);
  handle
}

unsafe extern "system" fn host_proc(
  hwnd: HWND,
  msg: u32,
  wparam: WPARAM,
  lparam: LPARAM,
) -> LRESULT {
  match msg {
    WM_WAKE => drain(),
    // Agrees to end the session, then quits when it ends.
    WM_QUERYENDSESSION => return LRESULT(1),
    WM_SETTINGCHANGE => window::settings_changed(
      wparam.0 as u32,
      windows::core::PCWSTR(lparam.0 as *const u16),
    ),
    WM_ENDSESSION if wparam.0 != 0 => {
      crate::native::quit_handler();
      std::process::exit(0);
    }
    // SAFETY: the default handling of a message that this window got.
    _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
  }
  LRESULT(0)
}

fn monitor_info(monitor: HMONITOR) -> Option<MONITORINFO> {
  let mut info = MONITORINFO::default();
  info.cbSize = size_of_val(&info) as u32;
  // SAFETY: the struct has its size set.
  let found = unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool();
  found.then_some(info)
}

fn cloaked(hwnd: HWND) -> bool {
  let mut cloak = 0u32;
  // SAFETY: the attribute is a DWORD read into a local. It fails harmlessly for closed windows.
  let read = unsafe {
    DwmGetWindowAttribute(
      hwnd,
      DWMWA_CLOAKED,
      (&raw mut cloak).cast(),
      size_of::<u32>() as u32,
    )
  };
  read.is_ok() && cloak != 0
}

fn monitor_scale(monitor: HMONITOR) -> f32 {
  let mut dpi = [USER_DEFAULT_SCREEN_DPI; 2];
  let [x, y] = &mut dpi;
  // SAFETY: a plain monitor query into locals.
  let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, x, y) };
  dpi[0] as f32 / USER_DEFAULT_SCREEN_DPI as f32
}

fn points(rect: RECT, scale: f32) -> Rect {
  let corner = point(px(rect.left as f32), px(rect.top as f32));
  let extent = size(
    px((rect.right - rect.left) as f32),
    px((rect.bottom - rect.top) as f32),
  );
  Rect::new(corner, extent) / scale
}

// A monitor, and the number of windows on it that its thread saw when it last looked.
type Pacer = (isize, usize);

struct Pacing {
  // The windows that want frames, and the monitors that have a pacing thread.
  state: Mutex<(Vec<Arc<window::Frames>>, Vec<Pacer>)>,
  wanted: Condvar,
}

static PACING: Pacing = Pacing {
  state: Mutex::new((vec![], vec![])),
  wanted: Condvar::new(),
};

fn monitor_of(frames: &window::Frames) -> isize {
  // SAFETY: a plain window query, which gives the nearest monitor also for a closed window.
  unsafe { MonitorFromWindow(HWND(frames.hwnd as _), MONITOR_DEFAULTTONEAREST) }.0 as isize
}

// A window joins only while it wants frames. The page thread clears that before it leaves, under the same lock, so a
// late join from main cannot keep an idle window in the list.
fn want_frames(frames: &Arc<window::Frames>, on: bool) {
  let mut state = lock(&PACING.state);
  let (windows, pacers) = &mut *state;
  if on {
    if !frames.wants() || windows.iter().any(|other| Arc::ptr_eq(other, frames)) {
      return;
    }
    windows.push(frames.clone());
    let monitor = monitor_of(frames);
    if pacers.iter().all(|(other, _)| *other != monitor) {
      pacers.push((monitor, 0));
      drop(thread::spawn(move || pace(monitor)));
    }
    PACING.wanted.notify_all();
  } else {
    windows.retain(|other| !Arc::ptr_eq(other, frames));
  }
}

// For the pacing thread of monitor `me`, with the windows on `monitors`: the windows that it ticks, the monitors
// that need a thread, and whether another thread has other windows than it saw.
fn share(me: isize, monitors: &[isize], pacers: &[Pacer]) -> (Vec<usize>, Vec<isize>, bool) {
  let mine = (0..monitors.len())
    .filter(|&at| monitors[at] == me)
    .collect();
  let mut spawn = Vec::new();
  let mut wake = false;
  for &monitor in monitors.iter().filter(|&&monitor| monitor != me) {
    match pacers.iter().find(|(other, _)| *other == monitor) {
      Some(&(_, seen)) => wake |= monitors.iter().filter(|&&on| on == monitor).count() != seen,
      None if !spawn.contains(&monitor) => spawn.push(monitor),
      None => {}
    }
  }
  (mine, spawn, wake)
}

// Ticks the windows on one monitor at its vertical blanks, so each window follows the rate of its monitor.
fn pace(monitor: isize) {
  use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput};
  let handle = HMONITOR(monitor as _);
  let mut output: Option<(IDXGIFactory1, Option<IDXGIOutput>, Duration)> = None;
  let mut due = Vec::new();
  loop {
    {
      let mut state = lock(&PACING.state);
      loop {
        let (windows, pacers) = &mut *state;
        // Hidden and minimized windows drop out, and ask again once shown.
        let hidden = crate::PACE_HIDDEN.load(Relaxed);
        windows.retain(|frames| {
          let hwnd = HWND(frames.hwnd as _);
          // SAFETY: plain window queries, which fail harmlessly for closed windows.
          let (shown, minimized, open) =
            unsafe { (IsWindowVisible(hwnd), IsIconic(hwnd), IsWindow(Some(hwnd))) };
          shown.as_bool() && !minimized.as_bool() || hidden && open.as_bool()
        });
        // A window that moved to another monitor goes to the thread of that monitor.
        let monitors: Vec<_> = windows.iter().map(|frames| monitor_of(frames)).collect();
        let (mine, spawn, wake) = share(monitor, &monitors, pacers);
        for other in spawn {
          pacers.push((other, 0));
          drop(thread::spawn(move || pace(other)));
        }
        if wake {
          PACING.wanted.notify_all();
        }
        // Cloaked windows (another virtual desktop, a suspended app) keep their place but get no frames, since
        // nothing tells when they uncloak. With only those, the thread checks a few times a second.
        let shown = mine.iter().map(|&at| &windows[at]);
        due.extend(
          shown
            .filter(|frames| !cloaked(HWND(frames.hwnd as _)))
            .cloned(),
        );
        // Only this thread removes its entry.
        let at = (pacers.iter().position(|(other, _)| *other == monitor))
          .expect("a pacing thread keeps its entry");
        pacers[at].1 = mine.len();
        if !due.is_empty() {
          break;
        }
        // The thread of a monitor that went ends with its last window.
        if mine.is_empty() && monitor_info(handle).is_none() {
          pacers.swap_remove(at);
          return;
        }
        state = match mine.is_empty() {
          true => PACING
            .wanted
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner),
          false => {
            let waited = PACING
              .wanted
              .wait_timeout(state, Duration::from_millis(250));
            waited.unwrap_or_else(PoisonError::into_inner).0
          }
        };
      }
    }
    // Outputs change with the displays, and a factory that is not current finds them again.
    // SAFETY: plain DXGI queries into locals.
    if output
      .as_ref()
      .is_none_or(|(factory, ..)| !unsafe { factory.IsCurrent() }.as_bool())
    {
      output = unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }
        .ok()
        .map(|factory| {
          let found = (0..)
            .map_while(|at| unsafe { factory.EnumAdapters1(at) }.ok())
            .flat_map(|adapter| (0..).map_while(move |at| unsafe { adapter.EnumOutputs(at) }.ok()))
            .find_map(|output| {
              let about = unsafe { output.GetDesc() }.ok()?;
              (about.Monitor == handle).then_some((output, about.DeviceName))
            });
          let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
          };
          let hertz = found.as_ref().map_or(0, |(_, name)| {
            // SAFETY: the name ends with a NUL, and the mode has its size set.
            let read = unsafe {
              EnumDisplaySettingsW(PCWSTR(name.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode)
            };
            if read.as_bool() {
              mode.dmDisplayFrequency
            } else {
              0
            }
          });
          // 0 and 1 stand for the default rate of the hardware.
          let refresh = match hertz {
            0 | 1 => crate::platform::DEFAULT_REFRESH,
            hertz => Duration::from_secs_f64(1. / f64::from(hertz)),
          };
          (factory, found.map(|(output, _)| output), refresh)
        });
    }
    let asked = Instant::now();
    // Without a display (asleep, remote) the wait returns at once, so a sleep keeps the rate.
    // SAFETY: waits for the next vertical blank of this monitor.
    let waited = output
      .as_ref()
      .and_then(|(_, output, _)| output.as_ref())
      .is_some_and(|output| unsafe { output.WaitForVBlank() }.is_ok());
    if !waited || asked.elapsed() < Duration::from_millis(1) {
      thread::sleep(
        output
          .as_ref()
          .map_or(crate::platform::DEFAULT_REFRESH, |found| found.2),
      );
    }
    for frames in due.drain(..) {
      frames.tick(false);
    }
  }
}

#[cfg(test)]
mod tests {
  #[test]
  fn a_bitmap_header_that_points_past_its_bytes_reads_as_nothing() {
    let mut dib = vec![0u8; 44];
    dib[..4].copy_from_slice(&40u32.to_le_bytes());
    dib[14] = 32;
    let file = super::dib_file(&dib).expect("a BMP file");
    assert_eq!(&file[..2], b"BM");
    assert_eq!(file[10..14], 54u32.to_le_bytes());
    dib[32..36].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(super::dib_file(&dib).is_none());
  }

  #[test]
  fn each_monitor_thread_ticks_its_windows_and_hands_on_the_others() {
    // Windows on monitors 1, 2, 1 and 3. Monitor 2 has an idle thread, monitor 3 has none.
    let monitors = [1, 2, 1, 3, 3];
    let (mine, spawn, wake) = super::share(1, &monitors, &[(1, 2), (2, 0)]);
    assert_eq!(mine, [0, 2]);
    assert_eq!(spawn, [3]);
    assert!(wake);
    // A thread that saw its windows needs no wake, and a window that moved off this monitor leaves it.
    let (mine, spawn, wake) = super::share(2, &[1, 1], &[(1, 2), (2, 1)]);
    assert!(mine.is_empty() && spawn.is_empty() && !wake);
    // A thread with only a cloaked window, which looks again only after a while, wakes for a window that moves in.
    let (_, _, wake) = super::share(1, &[2, 2], &[(1, 0), (2, 1)]);
    assert!(wake);
  }
}
