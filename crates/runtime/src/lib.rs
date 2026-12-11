pub const VERSION: &str = env!("CARGO_PKG_VERSION");

// Text that build.rs deflated, inflated once.
macro_rules! packed {
    ($($path:literal),+) => {{
        static SOURCE: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
        *SOURCE.get_or_init(|| {
            crate::inflate(include_bytes!(concat!(env!("OUT_DIR"), "/", $($path),+)))
        })
    }};
}

macro_rules! js {
  ($path:literal) => {
    packed!("js/", $path)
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

// The text is leaked on purpose, because JSC reads runtime scripts in place.
#[inline(never)]
fn inflate(bytes: &[u8]) -> &'static str {
  let mut text = String::with_capacity(bytes.len() * 4);
  std::io::Read::read_to_string(&mut flate2::read::DeflateDecoder::new(bytes), &mut text).unwrap();
  Box::leak(text.into_boxed_str())
}

#[cfg(target_os = "macos")]
mod malloc;
#[cfg(target_os = "macos")]
#[global_allocator]
static ALLOCATOR: malloc::Allocator = malloc::Allocator;
// glibc malloc took a third of the CPU of a large first frame.
#[cfg(target_os = "linux")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

pub mod bundle;
pub mod css;
pub mod desktop;
pub mod dom;
pub mod host;
pub mod jsc;
pub mod native;
pub mod node;
pub mod render;
pub mod script;
pub mod style;
mod web;
#[cfg(not(target_os = "linux"))]
pub(crate) use OmaWebview as webview;
#[cfg(target_os = "linux")]
pub(crate) use native::webview;
pub use render::media::{gpu, player, terminal};
pub use web::download;
// The DOM operations of page scripts, which tests drive directly.
pub use web::dom::call as dom_call;

pub use anyhow::Result;
pub use desktop::app::{
  self, App, AppHandle, BrowserWindow, CloseRequest, Menu, Notification, NotificationEvent,
  NotificationOptions, Rectangle, TitleBarStyle, Tray, TrayEvent, WindowEvent, WindowOptions,
};
pub use serde_json::Value;
