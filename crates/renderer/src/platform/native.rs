use crate::{Event, Rect, WindowId};
use std::cell::RefCell;

#[cfg(windows)]
pub use accesskit_windows::{HWND, SubclassingAdapter};

#[cfg(windows)]
pub trait Accessibility: std::fmt::Debug + Send + Sync {
  fn install(&self, hwnd: HWND) -> SubclassingAdapter;
}

#[cfg(target_os = "macos")]
pub use super::macos::activation_policy;

#[cfg(target_os = "macos")]
pub fn prepare_appkit() {
  let mtm = objc2::MainThreadMarker::new().expect("the app must start on the main thread");
  let _ = objc2_app_kit::NSApp(mtm);
  crate::trace("appkit initialized");
}

#[derive(Clone, Copy)]
pub enum WindowEvent {
  Changed,
  CloseRequested,
}

// A handler, missing while it runs.
type Slot<H> = Option<Box<H>>;
type KeyFilter = dyn FnMut(WindowId, &Event, &dyn Fn() -> bool) -> bool;
type FrameFilter = dyn FnMut(WindowId, &str, Rect) -> bool;

#[derive(Default)]
struct Handlers {
  window: Slot<dyn FnMut(WindowId, WindowEvent)>,
  key: Slot<KeyFilter>,
  will_change: Slot<FrameFilter>,
  reopen: Slot<dyn FnMut(bool)>,
  should_quit: Slot<dyn FnMut() -> bool>,
  open_urls: Slot<dyn FnMut(Vec<String>)>,
  #[cfg(target_os = "macos")]
  pending_urls: Vec<String>,
  quit: Slot<dyn FnOnce()>,
  #[cfg(target_os = "macos")]
  dock_menu: Slot<dyn FnMut() -> *mut std::ffi::c_void>,
}

thread_local! { static HANDLERS: RefCell<Handlers> = RefCell::default(); }

// Calls a handler outside the borrow, so it can set handlers. A call from inside the same handler finds
// none.
fn call<H: ?Sized, R>(
  slot: fn(&mut Handlers) -> &mut Slot<H>,
  run: impl FnOnce(&mut H) -> R,
) -> Option<R> {
  let mut handler = HANDLERS.with_borrow_mut(|handlers| slot(handlers).take())?;
  let result = run(&mut handler);
  HANDLERS.with_borrow_mut(|handlers| {
    slot(handlers).get_or_insert(handler);
  });
  Some(result)
}

pub fn on_window_event(f: impl FnMut(WindowId, WindowEvent) + 'static) {
  HANDLERS.with_borrow_mut(|handlers| handlers.window = Some(Box::new(f)));
}

pub(crate) fn window_event(id: WindowId, event: WindowEvent) {
  #[cfg(target_os = "linux")]
  if super::linux::on_display() {
    super::native_post(Box::new(move || window_event(id, event)));
    return;
  }
  call(
    |handlers| &mut handlers.window,
    |handler| handler(id, event),
  );
}

// Return true to keep the key from the page. Call `composing` only when needed: it blocks on the page thread.
pub fn on_key(f: impl FnMut(WindowId, &Event, &dyn Fn() -> bool) -> bool + 'static) {
  HANDLERS.with_borrow_mut(|handlers| handlers.key = Some(Box::new(f)));
}

// Keys from nested loops bypass a filter already in progress.
pub(crate) fn key(id: WindowId, event: &Event, composing: &dyn Fn() -> bool) -> bool {
  call(
    |handlers| &mut handlers.key,
    |filter| filter(id, event, composing),
  )
  .unwrap_or(false)
}

// `kind` is `move`, or the edge of a resize: `right` or `bottom`. Return true to cancel a resize.
pub fn on_will_change(f: impl FnMut(WindowId, &str, Rect) -> bool + 'static) {
  HANDLERS.with_borrow_mut(|handlers| handlers.will_change = Some(Box::new(f)));
}

#[cfg(target_os = "macos")]
pub(crate) fn will_change(id: WindowId, kind: &str, bounds: Rect) -> bool {
  call(
    |handlers| &mut handlers.will_change,
    |filter| filter(id, kind, bounds),
  )
  .unwrap_or(false)
}

pub fn on_reopen(f: impl FnMut(bool) + 'static) {
  HANDLERS.with_borrow_mut(|handlers| handlers.reopen = Some(Box::new(f)));
}

pub fn on_should_quit(f: impl FnMut() -> bool + 'static) {
  HANDLERS.with_borrow_mut(|handlers| handlers.should_quit = Some(Box::new(f)));
}

pub fn on_open_urls(f: impl FnMut(Vec<String>) + 'static) {
  HANDLERS.with_borrow_mut(|handlers| handlers.open_urls = Some(Box::new(f)));
  #[cfg(target_os = "macos")]
  open_urls(Vec::new());
}

pub fn on_quit(f: impl FnOnce() + 'static) {
  HANDLERS.with_borrow_mut(|handlers| handlers.quit = Some(Box::new(f)));
}

/// Gives the `NSMenu` of the Dock icon, or null for none. The menu must live until the next call.
#[cfg(target_os = "macos")]
pub fn on_dock_menu(f: impl FnMut() -> *mut std::ffi::c_void + 'static) {
  HANDLERS.with_borrow_mut(|handlers| handlers.dock_menu = Some(Box::new(f)));
}

#[cfg(target_os = "macos")]
pub(crate) fn dock_menu() -> *mut std::ffi::c_void {
  call(|handlers| &mut handlers.dock_menu, |handler| handler()).unwrap_or(std::ptr::null_mut())
}

#[cfg(target_os = "macos")]
pub(crate) fn reopen(visible: bool) {
  call(|handlers| &mut handlers.reopen, |handler| handler(visible));
}

pub(crate) fn should_quit() -> bool {
  call(|handlers| &mut handlers.should_quit, |handler| handler()).unwrap_or(true)
}

pub(crate) fn quit_handler() {
  if let Some(handler) = HANDLERS.with_borrow_mut(|handlers| handlers.quit.take()) {
    handler();
  }
}

#[cfg(target_os = "macos")]
pub(crate) fn open_urls(urls: Vec<String>) {
  // URLs that come without a handler, or while it runs, wait for it.
  HANDLERS.with_borrow_mut(|handlers| handlers.pending_urls.extend(urls));
  call(
    |handlers| &mut handlers.open_urls,
    |handler| {
      loop {
        let urls = HANDLERS.with_borrow_mut(|handlers| std::mem::take(&mut handlers.pending_urls));
        if urls.is_empty() {
          break;
        }
        handler(urls);
      }
    },
  );
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::{Key, Modifiers};

  #[test]
  fn the_key_filter_blocks_keys_but_not_the_ones_of_a_loop_nested_in_it() {
    let event = Event::KeyUp {
      key: Key::default(),
      modifiers: Modifiers::NONE,
      ime: false,
    };
    assert!(!key(WindowId(1), &event, &|| true));
    on_key(|id, event, composing| {
      assert!(!key(id, event, composing));
      id == WindowId(1) && composing()
    });
    assert!(key(WindowId(1), &event, &|| true));
    assert!(!key(WindowId(1), &event, &|| false));
    assert!(!key(WindowId(2), &event, &|| true));
  }

  #[cfg(target_os = "macos")]
  #[test]
  fn urls_wait_for_their_handler() {
    open_urls(vec!["app://a".into()]);
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = seen.clone();
    on_open_urls(move |urls| log.borrow_mut().extend(urls));
    open_urls(vec!["app://b".into()]);
    assert_eq!(*seen.borrow(), ["app://a", "app://b"]);
  }

  #[cfg(target_os = "macos")]
  #[test]
  fn urls_that_open_in_a_loop_nested_in_their_handler_follow_it() {
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = seen.clone();
    on_open_urls(move |urls| {
      if urls == ["app://a"] {
        open_urls(vec!["app://b".into()]);
      }
      log.borrow_mut().extend(urls);
    });
    open_urls(vec!["app://a".into()]);
    assert_eq!(*seen.borrow(), ["app://a", "app://b"]);
  }
}
