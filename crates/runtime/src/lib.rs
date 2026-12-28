pub const VERSION: &str = env!("CARGO_PKG_VERSION");

// Text that build.rs deflated, inflated once.
macro_rules! packed {
    ($($path:literal),+) => { packed!(inflate, $($path),+) };
    ($inflate:ident, $($path:literal),+) => {{
        static SOURCE: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
        *SOURCE.get_or_init(|| {
            crate::$inflate(include_bytes!(concat!(env!("OUT_DIR"), "/", $($path),+)))
        })
    }};
}

macro_rules! js {
  ($path:literal) => {
    packed!(inflate_script, "js/", $path)
  };
}

// Adds the length, capacity and shallow bytes of each collection to a JSON map, for the devtools.
macro_rules! sizes {
  ($out:expr, $($name:literal: $value:expr),* $(,)?) => {
    $(
      let value = &$value;
      let (len, capacity) = (value.len(), value.capacity());
      $out.insert($name.into(), serde_json::json!([len, capacity, capacity * crate::item_size(value)]));
    )*
  };
}

trait Items {
  type Item;
}
impl<T> Items for Vec<T> {
  type Item = T;
}
impl<T> Items for std::collections::VecDeque<T> {
  type Item = T;
}
impl<T> Items for std::collections::BinaryHeap<T> {
  type Item = T;
}
impl<K, V, S> Items for std::collections::HashMap<K, V, S> {
  type Item = (K, V);
}
impl<T, S> Items for std::collections::HashSet<T, S> {
  type Item = T;
}

fn item_size<T: Items>(_: &T) -> usize {
  size_of::<T::Item>()
}

// The text is leaked on purpose, because each thread reads the runtime scripts.
#[inline(never)]
fn inflate(bytes: &[u8]) -> &'static str {
  let mut text = String::with_capacity(bytes.len() * 4);
  std::io::Read::read_to_string(&mut flate2::read::DeflateDecoder::new(bytes), &mut text).unwrap();
  Box::leak(text.into_boxed_str())
}

// A script, one to four NUL bytes and its skeleton at a multiple of four.
#[inline(never)]
fn inflate_script(bytes: &[u8]) -> &'static str {
  let mut data = Vec::with_capacity(bytes.len() * 4);
  std::io::Read::read_to_end(&mut flate2::read::DeflateDecoder::new(bytes), &mut data).unwrap();
  let data: &[u8] = Box::leak(data.into_boxed_slice());
  let end = data.iter().position(|&byte| byte == 0).unwrap();
  let text = std::str::from_utf8(&data[..end]).unwrap();
  engine::skeleton::register(&data[..=end], &data[(end + 1).next_multiple_of(4)..]);
  text
}

#[cfg(target_os = "macos")]
#[global_allocator]
static ALLOCATOR: native::malloc::Allocator = native::malloc::Allocator;
// glibc malloc took a third of the CPU of a large first frame.
#[cfg(target_os = "linux")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

pub mod bundle;
pub mod desktop;
pub mod dom;
pub mod engine;
pub mod host;
pub mod native;
pub mod node;
pub mod render;
pub mod style;
mod web;
#[cfg(not(target_os = "linux"))]
pub(crate) use OmaWebview as webview;
#[cfg(target_os = "linux")]
pub(crate) use native::webview;
pub use node::script;
pub use render::media::{gpu, player, terminal};
pub use style::css;
pub use web::download;
// The DOM operations of page scripts, which tests drive directly.
pub use web::dom::call as dom_call;

pub use anyhow::Result;
pub use desktop::app::{
  self, App, AppHandle, BrowserWindow, CloseRequest, Menu, Notification, NotificationEvent,
  NotificationOptions, Rectangle, TitleBarStyle, Tray, TrayEvent, WindowEvent, WindowOptions,
};
pub use serde_json::Value;

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
  fn GetStdHandle(id: u32) -> isize;
  fn AttachConsole(process: u32) -> i32;
  fn GetConsoleMode(handle: isize, mode: *mut u32) -> i32;
  fn SetConsoleMode(handle: isize, mode: u32) -> i32;
}

/// A GUI program gets no console. Without redirected output, this takes the console of the terminal that started
/// it, which also sets the three standard handles. A console then reads the escape codes of colors.
#[cfg(windows)]
pub fn attach_console() {
  // SAFETY: plain console calls. STD_OUTPUT_HANDLE and ATTACH_PARENT_PROCESS.
  unsafe {
    if matches!(GetStdHandle(-11i32 as u32), 0 | -1) {
      AttachConsole(u32::MAX);
    }
    // STD_OUTPUT_HANDLE, STD_ERROR_HANDLE and ENABLE_VIRTUAL_TERMINAL_PROCESSING.
    for id in [-11i32, -12] {
      let (handle, mut mode) = (GetStdHandle(id as u32), 0);
      if GetConsoleMode(handle, &mut mode) != 0 {
        SetConsoleMode(handle, mode | 4);
      }
    }
  }
}

/// Shows an error of an app that has no standard error, like one that Explorer started.
#[cfg(windows)]
pub fn error_box(text: &str) {
  use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
  // SAFETY: plain calls with local strings. STD_ERROR_HANDLE.
  unsafe {
    if matches!(GetStdHandle(-12i32 as u32), 0 | -1) {
      let name = std::env::current_exe().ok();
      let name = name.as_deref().and_then(std::path::Path::file_stem);
      let name = name.map_or("omapp".into(), |name| name.to_string_lossy());
      let (text, name) = (
        windows::core::HSTRING::from(text),
        windows::core::HSTRING::from(&*name),
      );
      MessageBoxW(None, &text, &name, MB_OK | MB_ICONERROR);
    }
  }
}
