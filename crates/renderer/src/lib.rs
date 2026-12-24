mod app;
mod color;
mod control;
mod geometry;
mod gpu;
mod input;
pub mod perf;
mod platform;
mod style;
mod text;

pub use app::window::node::{
  BlockMargins, Child, Hooks, Node, NodeCx, NodeKey, Recolor, Retext, StandIn, TableRun, canvas,
  canvas_painting, canvas_watching, canvas_within, layers, node, shared, text,
};
pub use app::window::scroll::ScrollEvent;
pub use app::window::scroll::{ScrollRef, WHEEL_END, scroll_moves};
pub use app::window::snap::{ScrollSnaps, Snap, SnapAlign, SnapArea};
pub use app::window::tree::{Slots, Tree};
pub use app::window::*;
pub use app::{App, THREAD_PER_APP, run, spawn};
pub use color::*;
pub use control::*;
pub use geometry::*;
pub use gpu::Snapshot;
pub(crate) use gpu::scene::Scene;
pub use gpu::scene::{Backdrop, BlendMode, ColorMatrix, Glass, PaintEffect, Space};
pub use gpu::scene::{Planes, RenderImage, Stream, Surface};
pub use input::*;
#[cfg(target_os = "macos")]
pub use platform::PACE_HIDDEN;
pub use platform::{
  CARET_BLINK, Timer, WindowChange, WindowControl, WindowId, WindowOptions, WindowState, activate,
  before_exit, caret_blink, control_size, native, post_main, post_main_after, prewarm, quit,
  run_main_task, sync_main, work_waiting,
};
#[cfg(target_os = "linux")]
pub use platform::{PREFER_X11, Screen, clipboard, screen, shortcut, window_icon, window_theme};
#[cfg(windows)]
pub use platform::{accent_color, clipboard, system_theme, theme_source};
pub use style::*;
pub use taffy::CollapsibleMarginSet;
pub use text::{
  AdjustMetric, Caps, Decoration, DecorationStyle, Embedding, Emphasis, FaceRules, FloatBands,
  Font, FontId, FontPalette, FontStyle, FontWeight, Glyph, GlyphId, Hyphen, Hyphenation, Indent,
  InlineEdges, Join, Line, LineBreak, Paragraph, Part, SOFT_HYPHEN, SUBPIXEL_STEPS, SharedString,
  SizeAdjust, TextAlign, TextLine, TextOverrides, TextRun, TextStyle, TextSystem, TextWrap,
  WhiteSpace, WordBreak, Wrapping, reorders, right_to_left, warm, widest_piece,
};
#[cfg(target_os = "macos")]
pub use text::{fallback_file, font_files};

/// Sorts like `sort_by_key`: stable, but it reads each key once, and all callers share one sort.
pub fn sort_by_key<T>(items: &mut [T], key: impl Fn(&T) -> i64) {
  if items.is_sorted_by_key(&key) {
    return;
  }
  if items.len() <= 16 {
    for moving in 1..items.len() {
      let (want, mut at) = (key(&items[moving]), moving);
      while at > 0 && key(&items[at - 1]) > want {
        items.swap(at - 1, at);
        at -= 1;
      }
    }
    return;
  }
  let mut order: Vec<(i64, u32)> = items
    .iter()
    .zip(0..)
    .map(|(item, at)| (key(item), at))
    .collect();
  sort_keys(&mut order);
  for start in 0..order.len() {
    let mut at = start;
    while order[at].1 != u32::MAX {
      let from = std::mem::replace(&mut order[at].1, u32::MAX) as usize;
      if from == start {
        break;
      }
      items.swap(at, from);
      at = from;
    }
  }
}

/// A key that orders numbers as `f64::total_cmp`.
pub fn total_key(value: f64) -> i64 {
  let bits = value.to_bits() as i64;
  bits ^ (((bits >> 63) as u64) >> 1) as i64
}

#[inline(never)]
fn sort_keys(keys: &mut [(i64, u32)]) {
  keys.sort_unstable();
}

/// Counts work for the devtools profile, and for `OMAPP_TRACE_LAYOUT` in debug builds.
#[macro_export]
macro_rules! count {
  ($count:ident) => {
    $crate::count!($count, 1)
  };
  ($count:ident, $value:expr) => {
    if $crate::perf::counting() {
      $crate::perf::add($crate::perf::Count::$count, $value as u64);
    }
  };
}

/// Runs a debug check without counting its layout work.
#[macro_export]
macro_rules! muted {
  ($run:expr) => {{
    #[cfg(debug_assertions)]
    let value = $crate::perf::muted(|| $run);
    #[cfg(not(debug_assertions))]
    let value = $run;
    value
  }};
}

/// True when images can be surfaces.
pub extern "C" fn supports_surfaces() -> bool {
  #[cfg(target_os = "linux")]
  {
    platform::SURFACES.load(std::sync::atomic::Ordering::Relaxed)
  }
  #[cfg(not(target_os = "linux"))]
  {
    false
  }
}

pub fn supports_glass() -> bool {
  #[cfg(target_os = "macos")]
  {
    platform::supports_glass()
  }
  #[cfg(not(target_os = "macos"))]
  {
    false
  }
}

#[cfg(feature = "test-frames")]
pub mod test_frames {
  use std::cell::OnceCell;
  thread_local! { static PRESENT: OnceCell<Box<dyn Fn()>> = const { OnceCell::new() }; }

  pub fn on_present(callback: impl Fn() + 'static) {
    PRESENT.with(|slot| assert!(slot.set(Box::new(callback)).is_ok()));
  }

  pub(crate) fn submitted() {
    PRESENT.with(|slot| {
      if let Some(callback) = slot.get() {
        callback();
      }
    });
  }
}

#[cfg(test)]
mod tests {
  #[test]
  fn sort_by_key_is_stable_and_orders_floats_as_total_cmp() {
    // Short lists take the insertion sort, long ones the shared sort.
    for len in [8, 40] {
      let mut items: Vec<(i32, usize)> = (0..len).map(|at| ((at * 7 % 5) as i32 - 2, at)).collect();
      let mut expected = items.clone();
      expected.sort_by_key(|item| item.0);
      super::sort_by_key(&mut items, |item| item.0.into());
      assert_eq!(items, expected);
    }
    let mut floats = [
      2.5,
      -0.,
      f64::NAN,
      0.,
      -1.,
      f64::INFINITY,
      -f64::NAN,
      1e-300,
    ];
    let mut expected = floats;
    expected.sort_by(f64::total_cmp);
    super::sort_by_key(&mut floats, |value| super::total_key(*value));
    assert_eq!(floats.map(f64::to_bits), expected.map(f64::to_bits));
  }
}
