// The C ABI of libOmaWebview.so. The Linux runtime loads it on the first system web view, so apps without
// web views never load GTK and WebKitGTK.
use crate::{Browser, wry};
use gtk::glib;
use raw_window_handle::{RawWindowHandle, XlibWindowHandle};
use serde_json::Value;
use std::ffi::{CStr, CString, c_char, c_ulong};

pub const ABI: u32 = 1;

#[unsafe(no_mangle)]
pub extern "C" fn omapp_webview_abi() -> u32 {
  ABI
}

#[unsafe(no_mangle)]
pub extern "C" fn omapp_webview_on_event(wake: extern "C" fn()) {
  crate::on_event(move || wake());
}

// WARNING: GTK may be used from one thread only, and the runtime calls from its main thread and from the render
// thread of each window. So one thread of this library owns GTK: it runs every call and the GLib main loop.
fn gtk() -> &'static glib::MainContext {
  use std::sync::{OnceLock, mpsc};
  static CONTEXT: OnceLock<glib::MainContext> = OnceLock::new();
  CONTEXT.get_or_init(|| {
    let (ready, wait) = mpsc::sync_channel(0);
    let run = move || {
      let context = glib::MainContext::default();
      // The thread must own the context before a call comes, or GLib runs the call on the thread of the caller.
      let _own = context
        .acquire()
        .expect("the GTK thread owns the GLib context");
      let _ = ready.send(context.clone());
      glib::MainLoop::new(Some(&context), false).run();
    };
    let thread = std::thread::Builder::new().name("omapp-gtk".into());
    thread.spawn(run).expect("cannot start the GTK thread");
    wait.recv().expect("the GTK thread started")
  })
}

fn on_gtk<R: Send + 'static>(job: impl FnOnce() -> R + Send + 'static) -> R {
  let (sent, answer) = std::sync::mpsc::sync_channel(1);
  gtk().invoke(move || {
    let _ = sent.send(job());
  });
  answer.recv().expect("the GTK thread runs")
}

// A browser lives on the GTK thread, and its address travels there.
#[derive(Clone, Copy)]
struct At(*const Browser);
// SAFETY: only the GTK thread reads the browser behind the address.
unsafe impl Send for At {}

fn text(text: String) -> *mut c_char {
  CString::new(text.replace('\0', " ")).unwrap().into_raw()
}

fn result(result: anyhow::Result<()>) -> *mut c_char {
  result.map_or_else(
    |error| text(format!("{error:#}")),
    |()| std::ptr::null_mut(),
  )
}

// A window of 0 makes a browser in its own window.
fn parent(window: c_ulong) -> Option<RawWindowHandle> {
  (window != 0).then(|| RawWindowHandle::Xlib(XlibWindowHandle::new(window)))
}

/// # Safety
/// `options` is a JSON C string, and `error` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_webview_new(
  window: c_ulong,
  scale: f64,
  options: *const c_char,
  error: *mut *mut c_char,
) -> *mut Browser {
  let options = serde_json::from_slice::<Value>(unsafe { CStr::from_ptr(options) }.to_bytes());
  let made = options.map_err(Into::into).and_then(|options| {
    on_gtk(move || {
      let backend = wry::Browser::new(parent(window), scale, &options)?;
      anyhow::Ok(At(Box::into_raw(Box::new(Browser { backend }))))
    })
  });
  match made {
    Ok(browser) => browser.0.cast_mut(),
    Err(failure) => {
      unsafe { *error = text(format!("{failure:#}")) };
      std::ptr::null_mut()
    }
  }
}

/// # Safety
/// `browser` comes from `omapp_webview_new` and is not destroyed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_webview_attach(
  browser: *const Browser,
  window: c_ulong,
  scale: f64,
) -> *mut c_char {
  let browser = At(browser);
  result(on_gtk(move || {
    // SAFETY: the caller keeps the browser alive for the call.
    let window_of = &unsafe { &*{ browser }.0 }.backend.window;
    match parent(window) {
      Some(parent) => window_of.attach(parent, scale),
      None => window_of.detach(),
    }
  }))
}

/// # Safety
/// As in `omapp_webview_attach`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_webview_set_bounds(
  browser: *const Browser,
  x: f64,
  y: f64,
  width: f64,
  height: f64,
) -> *mut c_char {
  let bounds = [x, y, width, height];
  if !(bounds.iter().all(|v| v.is_finite()) && width >= 0. && height >= 0.) {
    return text("Invalid browser bounds".into());
  }
  // The render thread calls this when a frame moves, so it does not wait for GTK. `destroy` comes after it in
  // the same queue.
  let browser = At(browser);
  gtk().invoke(move || {
    // SAFETY: the browser lives until `destroy`, which runs after this job.
    let _ = unsafe { &*{ browser }.0 }.set_bounds(bounds);
  });
  std::ptr::null_mut()
}

/// # Safety
/// As in `omapp_webview_attach`, and both texts are C strings, the arguments in JSON.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_webview_command(
  browser: *const Browser,
  operation: *const c_char,
  arguments: *const c_char,
) -> *mut c_char {
  let browser = At(browser);
  result((|| {
    let operation = unsafe { CStr::from_ptr(operation) }.to_str()?.to_owned();
    let arguments: Value = serde_json::from_slice(unsafe { CStr::from_ptr(arguments) }.to_bytes())?;
    // SAFETY: the caller keeps the browser alive for the call.
    on_gtk(move || unsafe { &*{ browser }.0 }.command(&operation, &arguments))
  })())
}

/// Returns the new events as a JSON array, or null when there are none.
///
/// # Safety
/// As in `omapp_webview_attach`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_webview_poll(browser: *const Browser) -> *mut c_char {
  // The event list has a lock, so the caller reads it on its own thread.
  let events = unsafe { &*browser }.poll();
  if events.is_empty() {
    return std::ptr::null_mut();
  }
  text(Value::Array(events).to_string())
}

/// # Safety
/// `text` comes from this library and is freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_webview_free(text: *mut c_char) {
  if !text.is_null() {
    drop(unsafe { CString::from_raw(text) });
  }
}

/// # Safety
/// `browser` comes from `omapp_webview_new` and is destroyed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_webview_destroy(browser: *mut Browser) {
  let browser = At(browser);
  // SAFETY: the caller gives the browser away.
  on_gtk(move || drop(unsafe { Box::from_raw({ browser }.0.cast_mut()) }));
}
