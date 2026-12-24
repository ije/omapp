// AppKit screen coordinates grow upward from the bottom left of the primary display. The window code flips
// them to the top-left origin of the core.

mod controls;
mod events;
mod glass;
mod metal;
mod nswindow;
mod screen;
mod threads;
mod vsync;
mod window;

use crate::platform::lock;
use crate::{Rect, WindowOptions, platform::Callbacks};
use anyhow::{Context, Result};
use objc2::{
  DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
  rc::{Retained, autoreleasepool},
  runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_app_kit::{
  NSApp, NSApplicationActivationPolicy, NSApplicationDelegate, NSApplicationTerminateReply,
  NSPasteboard, NSScreen,
};
use objc2_foundation::{NSArray, NSData, NSString, NSURL, NSUserDefaults};
use std::cell::{Cell, RefCell};

use super::{native_sync, park_render};
pub use controls::control_size;
pub(crate) use glass::available as supports_glass;
pub(crate) use metal::{Atlas, Present, prewarm};
pub(crate) use nswindow::cursor_image_set;
pub(crate) use threads::{native_after, native_post};

pub(crate) use window::Window;
pub use window::WindowControl;

/// Windows that no screen shows get display ticks too, for automation.
pub static PACE_HIDDEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(super) fn on_main() -> bool {
  MainThreadMarker::new().is_some()
}

// The main script can set the policy before NSApp exists. After launch, AppKit owns it.
thread_local! {
  static LAUNCH_POLICY: Cell<Option<NSApplicationActivationPolicy>> =
    const { Cell::new(Some(NSApplicationActivationPolicy::Regular)) };
}

pub fn activation_policy(policy: Option<&str>) -> Result<&'static str> {
  const POLICIES: [&str; 3] = ["regular", "accessory", "prohibited"];
  let mtm = MainThreadMarker::new().context("Native desktop APIs require the main thread")?;
  if let Some(name) = policy {
    let index = POLICIES
      .iter()
      .position(|&p| p == name)
      .context("Invalid activation policy")?;
    let policy = NSApplicationActivationPolicy(index as isize);
    if LAUNCH_POLICY.get().is_some() {
      LAUNCH_POLICY.set(Some(policy));
    } else {
      NSApp(mtm).setActivationPolicy(policy);
    }
  }
  let current = LAUNCH_POLICY
    .get()
    .unwrap_or_else(|| NSApp(mtm).activationPolicy());
  Ok(POLICIES[current.0 as usize])
}

/// Moves a value to another thread whole, or carries it to the one thread that may use it.
pub(crate) struct Sendable<T>(T);

// SAFETY: see the type's doc: every use hands the value over or runs it where it belongs.
unsafe impl<T> Send for Sendable<T> {}

impl<T> Sendable<T> {
  pub fn new(value: T) -> Self {
    Self(value)
  }
  pub fn take(self) -> T {
    self.0
  }
}

define_class!(
    // SAFETY: NSObject has no subclassing rules, and the class has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OmappApplicationDelegate"]
    #[ivars = RefCell<Option<Box<dyn FnOnce()>>>]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationWillFinishLaunching:))]
        fn will_launch(&self, _: &AnyObject) {
            crate::trace("will launch");
            let defaults = NSUserDefaults::standardUserDefaults();
            let key = NSString::from_str("NSAutoFillHeuristicControllerEnabled");
            if defaults.objectForKey(&key).is_none() {
                defaults.setBool_forKey(false, &key);
            }
        }

        #[unsafe(method(applicationDidFinishLaunching:))]
        fn launched(&self, _: &AnyObject) {
            // Only after the run loop started: an unbundled app set up earlier can get a menu bar that takes no clicks.
            crate::trace("launched");
            if let Some(policy) = LAUNCH_POLICY.take() {
                NSApp(self.mtm()).setActivationPolicy(policy);
            }
            screen::measure_screens();
            let launch = self.ivars().take();
            if let Some(launch) = launch {
                launch();
            }
            crate::trace("launch closure");
        }

        #[unsafe(method(applicationDidChangeScreenParameters:))]
        fn screens_changed(&self, _: &AnyObject) {
            screen::measure_screens();
            vsync::screens_changed();
        }

        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopen(&self, _: &AnyObject, visible: bool) -> bool {
            crate::native::reopen(visible);
            true
        }

        #[unsafe(method(applicationDockMenu:))]
        fn dock_menu(&self, _: &AnyObject) -> *mut AnyObject {
            crate::native::dock_menu().cast()
        }

        #[unsafe(method(applicationShouldTerminate:))]
        fn may_quit(&self, _: &AnyObject) -> NSApplicationTerminateReply {
            match crate::native::should_quit() {
                true => NSApplicationTerminateReply::TerminateNow,
                false => NSApplicationTerminateReply::TerminateCancel,
            }
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn quitting(&self, _: &AnyObject) {
            park_render();
            crate::native::quit_handler();
        }

        #[unsafe(method(application:openURLs:))]
        fn open(&self, _: &AnyObject, urls: &NSArray<NSURL>) {
            let urls = urls.iter().filter_map(|url| Some(url.absoluteString()?.to_string()));
            crate::native::open_urls(urls.collect());
        }
    }
);

// The page types and their pasteboard types. Custom page types keep their MIME name, which no UTI has.
pub(crate) const PAGE_TYPES: [(&str, &str); 4] = [
  ("text/plain", "public.utf8-plain-text"),
  ("text/html", "public.html"),
  ("text/uri-list", "public.url"),
  ("image/png", "public.png"),
];

/// The page types of a pasteboard and their data, for a paste or a drop. A drag reads only the types.
pub(crate) fn read_pasteboard(board: &NSPasteboard, data: bool) -> Vec<(String, Vec<u8>)> {
  let Some(types) = board.types() else {
    return Vec::new();
  };
  let mut items: Vec<(String, Vec<u8>)> = Vec::new();
  for kind in types.iter() {
    let name = kind.to_string();
    let mime = match PAGE_TYPES.iter().find(|(_, uti)| *uti == name) {
      Some((mime, _)) => mime.to_string(),
      None if name.contains('/') => name,
      None => continue,
    };
    if !items.iter().any(|(seen, _)| *seen == mime) {
      match data {
        true => items.extend(board.dataForType(&kind).map(|data| (mime, data.to_vec()))),
        false => items.push((mime, Vec::new())),
      }
    }
  }
  items
}

pub(crate) struct Platform;

impl Platform {
  pub fn new() -> Self {
    Self
  }

  pub fn run(&self, on_launch: Box<dyn FnOnce()>) {
    crate::trace("appkit");
    threads::main_source();
    let mtm = MainThreadMarker::new().expect("the app must start on the main thread");
    let delegate = Delegate::alloc(mtm).set_ivars(RefCell::new(Some(on_launch)));
    // SAFETY: a plain NSObject init.
    let delegate: Retained<Delegate> = unsafe { msg_send![super(delegate), init] };
    // AppKit keeps only a weak reference, and `delegate` lives until the loop ends.
    NSApp(mtm).setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    // An empty menu skips the default menu of `finishLaunching`. The menu of the app comes after the first frame.
    // SAFETY: `new` returns a retained menu, and the app keeps its own reference.
    unsafe {
      let menu: Retained<NSObject> = msg_send![objc2::class!(NSMenu), new];
      let () = msg_send![&*NSApp(mtm), setMainMenu: &*menu];
    }
    autoreleasepool(|_| NSApp(mtm).run());
  }

  pub fn quit() {
    // After the current event: terminating closes windows, and their callbacks need the app.
    native_post(Box::new(|| {
      threads::post_local(|| NSApp(MainThreadMarker::new().unwrap()).terminate(None))
    }));
  }

  pub fn activate(ignoring_other_apps: bool) {
    native_post(Box::new(move || {
      let app = NSApp(MainThreadMarker::new().unwrap());
      if app.activationPolicy() != NSApplicationActivationPolicy::Prohibited {
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(ignoring_other_apps);
      }
    }));
  }

  pub fn read_clipboard(&self) -> Vec<(String, Vec<u8>)> {
    native_sync(|| read_pasteboard(&NSPasteboard::generalPasteboard(), true))
  }

  pub fn write_clipboard(&self, items: Vec<(String, Vec<u8>)>) {
    native_sync(move || {
      let board = NSPasteboard::generalPasteboard();
      board.clearContents();
      for (kind, data) in items {
        let kind = PAGE_TYPES
          .iter()
          .find(|(mime, _)| *mime == kind)
          .map_or(kind.as_str(), |(_, uti)| uti);
        board.setData_forType(Some(&NSData::with_bytes(&data)), &NSString::from_str(kind));
      }
    });
  }

  // The cached screen saves a wait for main, which is busy while the app launches.
  pub fn primary_display_bounds(&self) -> Option<Rect> {
    screen::work_area().or_else(|| {
      native_sync(|| {
        let primary = NSScreen::screens(MainThreadMarker::new().unwrap()).firstObject()?;
        Some(screen::flip(
          primary.visibleFrame(),
          primary.frame().size.height,
        ))
      })
    })
  }

  pub fn open_window(&self, options: &WindowOptions, callbacks: Callbacks) -> Result<Window> {
    Window::open(options, callbacks)
  }
}
