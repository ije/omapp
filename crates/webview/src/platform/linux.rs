use super::*;
use ::wry::{WebViewBuilderExtUnix, WebViewExtUnix};
use gtk::{gdk, gio, glib, prelude::*};
use std::cell::Cell;
use webkit2gtk::{
  LoadEvent, NavigationPolicyDecision, NavigationPolicyDecisionExt, PolicyDecision,
  PolicyDecisionExt, PolicyDecisionType, SnapshotOptions, SnapshotRegion, URIRequestExt,
  UserContentInjectedFrames, UserContentManagerExt, UserScript, UserScriptInjectionTime,
  WebViewExt, WebsiteDataManagerExtManual, WebsiteDataTypes,
};

pub(crate) struct Window {
  window: gtk::Window,
  attached: Cell<bool>,
  // Device pixels per CSS pixel of the parent window.
  scale: Cell<f64>,
  visible: bool,
  shown: Cell<bool>,
  bounds: Cell<Option<[f64; 4]>>,
  closed: Rc<Cell<bool>>,
  // Whether `will-navigate` is sent, and the navigations that wait for their answer.
  navigation: bool,
  decisions: Rc<RefCell<HashMap<u64, PolicyDecision>>>,
  // Set by a load that the app asked for, which sends no `will-navigate`.
  own_load: Rc<Cell<bool>>,
}

impl Window {
  pub fn new(
    parent: Option<RawWindowHandle>,
    scale: f64,
    options: &Value,
    events: Arc<Events>,
  ) -> Result<Self> {
    if let Some(parent) = parent {
      ensure!(
        matches!(parent, RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)),
        "WebKitGTK embedding requires X11 or XWayland; on Wayland, install XWayland or start the app with WAYLAND_DISPLAY unset"
      );
    }
    if !gtk::is_initialized() {
      gdk::set_allowed_backends("x11");
      // WARNING: GTK must not change the locale, other threads format numbers with C code.
      gtk::disable_setlocale();
    }
    gtk::init().context("WebKitGTK requires an X11 display and GTK on the main thread")?;
    ensure!(
      gdk::Display::default().is_some_and(|display| display.is::<gdkx11::X11Display>()),
      "WebKitGTK embedding requires the GDK X11 backend"
    );
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_title(options["title"].as_str().unwrap_or("Browser"));
    window.set_default_size(900, 650);
    window.realize();
    let closed = Rc::new(Cell::new(false));
    let close = closed.clone();
    window.connect_delete_event(move |window, _| {
      close.set(true);
      window.hide();
      events.push(json!({"type":"closed"}));
      glib::Propagation::Stop
    });
    let result = Self {
      window,
      attached: Cell::new(false),
      scale: Cell::new(1.),
      visible: options["show"] != false,
      shown: Cell::new(true),
      bounds: Cell::new(None),
      closed,
      navigation: options["navigation"] == true,
      decisions: Rc::default(),
      own_load: Rc::default(),
    };
    if let Some(parent) = parent {
      result.attach(parent, scale)?;
    } else if options["show"] != false {
      result.window.show();
    }
    Ok(result)
  }

  pub fn build(
    &self,
    builder: WebViewBuilder<'_>,
    events: Arc<Events>,
    on_message: impl Fn(String, &str, Option<bool>) + 'static,
  ) -> Result<WebView> {
    let on_message = Rc::new(on_message);
    let view = builder.build_gtk(&self.window)?;
    let webkit = view.webview();
    // WARNING: not the message handler of wry: it drops the messages of a page whose URL the `http` crate can't
    // read, like a `data:` URL with `<` in it.
    let manager = webkit
      .user_content_manager()
      .context("Browser has no content manager")?;
    let (page, plain) = (webkit.clone(), on_message.clone());
    manager.connect_script_message_received(Some("omapp"), move |_, message| {
      if let Some(body) = message.js_value() {
        let url = page.uri().unwrap_or_default();
        plain(url.into(), &javascriptcore::ValueExt::to_str(&body), None);
      }
    });
    manager.register_script_message_handler("omapp");
    // WARNING: page code must not reach this handler. WebKitGTK messages carry no frame, so a script in a world
    // of its own, which page code can't change, says if the message comes from the main frame. The page gives
    // its messages to that script through an event on the document, which both worlds see.
    let page = webkit.clone();
    manager.connect_script_message_received(Some("omappFrame"), move |_, message| {
      let body = message
        .js_value()
        .map(|body| javascriptcore::ValueExt::to_str(&body));
      let body = body.and_then(|body| serde_json::from_str::<Value>(&body).ok());
      if let Some(body) = body
        && let (Some(text), Some(main)) = (body["body"].as_str(), body["mainFrame"].as_bool())
      {
        on_message(page.uri().unwrap_or_default().into(), text, Some(main));
      }
    });
    manager.register_script_message_handler_in_world("omappFrame", "omapp");
    manager.add_script(&UserScript::for_world(
      "document.addEventListener('omapp-frame',event=>webkit.messageHandlers.omappFrame.postMessage(JSON.stringify({body:String(event.detail),mainFrame:window===window.top})))",
      UserContentInjectedFrames::AllFrames,
      UserScriptInjectionTime::Start,
      "omapp",
      &[],
      &[],
    ));
    if self.navigation {
      let (decisions, own_load, asks) = (
        self.decisions.clone(),
        self.own_load.clone(),
        events.clone(),
      );
      let next = Cell::new(0u64);
      // The page waits for the answer of the app, which comes with the `decide` command.
      webkit.connect_decide_policy(move |_, decision, kind| {
        let action = decision
          .downcast_ref::<NavigationPolicyDecision>()
          .filter(|_| kind == PolicyDecisionType::NavigationAction)
          .and_then(|decision| decision.navigation_action());
        let Some(mut action) = action else {
          return false;
        };
        if own_load.take() || action.is_redirect() {
          return false;
        }
        let url = action.request().and_then(|request| request.uri());
        next.set(next.get() + 1);
        decisions.borrow_mut().insert(next.get(), decision.clone());
        asks.push(
          json!({"type":"will-navigate", "id":next.get(), "url":url.unwrap_or_default().as_str()}),
        );
        true
      });
    }
    let failed = Rc::new(Cell::new(false));
    let failure = failed.clone();
    let failures = events.clone();
    webkit.connect_load_failed(move |_, _, url, error| {
      failure.set(true);
      failures.push(json!({"type":"did-fail-load", "url":url, "error":error.to_string()}));
      true
    });
    let loads = events.clone();
    let count = Rc::new(Cell::new(0u64));
    webkit.connect_load_changed(move |view, event| {
            match event {
                LoadEvent::Started => {
                    failed.set(false);
                    count.set(count.get() + 1);
                    loads.push(json!({"type":"did-start-loading", "url":view.uri().unwrap_or_default().as_str()}));
                }
                LoadEvent::Finished if !failed.get() => {
                    // WebKitGTK 2.52 can send the title after the end of the load.
                    // The answer of a script comes after it.
                    let (loads, count, load) = (loads.clone(), count.clone(), count.get());
                    let page = view.clone();
                    view.run_javascript_in_world("0", "omapp", None::<&gio::Cancellable>, move |_| {
                        if count.get() == load {
                            loads.push(json!({"type":"did-finish-load", "url":page.uri().unwrap_or_default().as_str(), "title":page.title().unwrap_or_default().as_str(), "canGoBack":page.can_go_back(), "canGoForward":page.can_go_forward()}));
                        }
                    });
                }
                _ => {}
            }
        });
    let titles = events.clone();
    webkit.connect_title_notify(move |view| {
      titles.push(
        json!({"type":"page-title-updated", "title":view.title().unwrap_or_default().as_str()}),
      )
    });
    webkit.connect_web_process_terminated(move |_, _| {
      events.push(json!({"type":"render-process-gone"}))
    });
    webkit.show();
    Ok(view)
  }

  pub fn attach(&self, parent: RawWindowHandle, scale: f64) -> Result<()> {
    let xid = match parent {
      RawWindowHandle::Xlib(parent) => parent.window,
      RawWindowHandle::Xcb(parent) => parent.window.get() as _,
      _ => bail!(
        "WebKitGTK embedding requires X11 or XWayland; on Wayland, install XWayland or start the app with WAYLAND_DISPLAY unset"
      ),
    };
    let display = self
      .window
      .display()
      .downcast::<gdkx11::X11Display>()
      .map_err(|_| anyhow::anyhow!("Expected an X11 display"))?;
    let parent = gdkx11::X11Window::foreign_new_for_display(&display, xid);
    let native = self
      .window
      .window()
      .context("Browser window is unavailable")?;
    self.window.hide();
    self.window.set_decorated(false);
    native.set_override_redirect(true);
    native.reparent(parent.upcast_ref(), 0, 0);
    native.raise();
    self.attached.set(true);
    self.scale.set(scale);
    let bounds = self.bounds.take().unwrap_or([0., 0., 800., 600.]);
    self.set_bounds(bounds)
  }

  pub fn own_load(&self) {
    self.own_load.set(true);
  }

  pub fn detach(&self) -> Result<()> {
    self.window.hide();
    let native = self
      .window
      .window()
      .context("Browser window is unavailable")?;
    native.reparent(
      &native
        .screen()
        .root_window()
        .context("Browser root window is unavailable")?,
      0,
      0,
    );
    self.attached.set(false);
    Ok(())
  }

  pub fn set_visible(&self, visible: bool) -> Result<()> {
    self.shown.set(visible);
    let bounds = self.bounds.take().unwrap_or([0., 0., 800., 600.]);
    self.set_bounds(bounds)
  }

  pub fn set_bounds(&self, bounds: [f64; 4]) -> Result<()> {
    if self.bounds.get() == Some(bounds) {
      return Ok(());
    }
    let [x, y, width, height] = bounds;
    self.window.set_visible(
      (self.attached.get() || self.visible)
        && self.shown.get()
        && !self.closed.get()
        && width > 0.
        && height > 0.,
    );
    // Bounds are CSS pixels. GDK places windows in its own units, device pixels over its scale.
    let unit = self.scale.get() / f64::from(self.window.scale_factor().max(1));
    let [x, y] = [x, y].map(|value| (value * unit).round() as i32);
    let [width, height] = [width, height].map(|value| ((value * unit).round() as i32).max(1));
    self.window.resize(width, height);
    if self.attached.get() {
      self
        .window
        .window()
        .context("Browser window is unavailable")?
        .move_resize(x, y, width, height);
    }
    self.bounds.set(Some(bounds));
    Ok(())
  }

  pub fn command(
    &self,
    view: &WebView,
    operation: &str,
    arguments: &Value,
    events: &Arc<Events>,
  ) -> Result<()> {
    let webkit = view.webview();
    // Only a command that starts a navigation sets the flag, or the next navigation of the page would take it.
    if match operation {
      "loadHTML" => true,
      "back" => webkit.can_go_back(),
      "forward" => webkit.can_go_forward(),
      "reload" => webkit.uri().is_some(),
      _ => false,
    } {
      self.own_load.set(true);
    }
    match operation {
      "decide" => {
        let id = arguments["id"]
          .as_u64()
          .context("Expected a navigation id")?;
        if let Some(decision) = self.decisions.borrow_mut().remove(&id) {
          match arguments["allow"] == true {
            true => decision.use_(),
            false => decision.ignore(),
          }
        }
      }
      "loadHTML" => webkit.load_html(
        arguments["html"].as_str().unwrap(),
        arguments["baseURL"].as_str(),
      ),
      "back" => webkit.go_back(),
      "forward" => webkit.go_forward(),
      "reload" => webkit.reload(),
      "stop" => webkit.stop_loading(),
      "clearStorage" => {
        let manager = webkit
          .website_data_manager()
          .context("Browser data store is unavailable")?;
        let events = events.clone();
        let id = arguments["id"].clone();
        manager.clear(
          WebsiteDataTypes::ALL,
          glib::TimeSpan::from_seconds(0),
          None::<&gio::Cancellable>,
          move |result| events.complete(&id, result.map(|_| Value::Null).map_err(Into::into)),
        );
      }
      "capture" => {
        let events = events.clone();
        let arguments = arguments.clone();
        let scale = webkit.scale_factor() as f64;
        webkit.snapshot(
          SnapshotRegion::Visible,
          SnapshotOptions::NONE,
          None::<&gio::Cancellable>,
          move |result| {
            let png = (|| -> Result<Vec<u8>> {
              let surface = gtk::cairo::ImageSurface::try_from(result?)
                .map_err(|_| anyhow::anyhow!("Browser snapshot is not an image"))?;
              let pixels =
                gdk::pixbuf_get_from_surface(&surface, 0, 0, surface.width(), surface.height())
                  .context("Browser snapshot is empty")?;
              Ok(pixels.save_to_bufferv("png", &[])?)
            })();
            events.capture(&arguments, png, scale);
          },
        );
      }
      _ => bail!("Unknown browser operation: {operation}"),
    }
    Ok(())
  }
}

impl Drop for Window {
  fn drop(&mut self) {
    // The X server destroys this window together with a parent that closed first. GTK ends the app on that error.
    let display = (self.window.display())
      .downcast::<gdkx11::X11Display>()
      .ok();
    if let Some(display) = &display {
      display.error_trap_push();
    }
    unsafe {
      self.window.destroy();
    }
    if let Some(display) = &display {
      display.error_trap_pop_ignored();
    }
  }
}

#[cfg(test)]
impl raw_window_handle::HasWindowHandle for Window {
  fn window_handle(
    &self,
  ) -> std::result::Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
    let native = self
      .window
      .window()
      .ok_or(raw_window_handle::HandleError::Unavailable)?
      .downcast::<gdkx11::X11Window>()
      .map_err(|_| raw_window_handle::HandleError::Unavailable)?;
    let handle = raw_window_handle::XlibWindowHandle::new(native.xid());
    Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(RawWindowHandle::Xlib(handle)) })
  }
}
