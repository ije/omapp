use super::{Desktop, RELOADED, View, scripted, view::PageView};
use crate::host::link::{ToMain, ToPage};
use crate::{dom::Document, engine::Role, host::context::JsContext};
use anyhow::{Context as _, Result, bail, ensure};
use renderer::{App, Rect, WindowChange, WindowOptions, point, px, size};
use std::{
  borrow::Cow,
  cell::RefCell,
  rc::{Rc, Weak},
};

impl Desktop {
  // Opens the window of a new BrowserWindow.
  pub(super) fn open(
    &mut self,
    id: u64,
    args: &serde_json::Value,
    cx: Option<&mut App>,
    runtime: Option<&Rc<RefCell<Self>>>,
  ) -> Result<()> {
    ensure!(!self.views.contains_key(&id), "Window already exists");
    let options = &args[2];
    let number = |key: &str, default: f64| options[key].as_f64().unwrap_or(default) as f32;
    let min = [number("minWidth", 0.), number("minHeight", 0.)];
    let max = [number("maxWidth", 0.), number("maxHeight", 0.)];
    let limit = |value: f32, index: usize| {
      let value = value.max(min[index]);
      if max[index] > 0. {
        value.min(max[index])
      } else {
        value
      }
    };
    let width = limit(number("width", 800.), 0);
    let height = limit(number("height", 600.), 1);
    (self.host.borrow().store.borrow_mut())
      .viewports
      .insert(id, [width, height]);
    let transparent = options["transparent"] == true;
    let vibrancy = options["vibrancy"]
      .as_i64()
      .filter(|_| cfg!(target_os = "macos"));
    let background = options["backgroundColor"]
      .as_str()
      .and_then(crate::css::value::color::color)
      .unwrap_or(if transparent || vibrancy.is_some() {
        (0, 0)
      } else {
        (0xffffff, 255)
      });
    self.host.borrow_mut().set_background(id, background);
    let (mut data, mut input) = (Weak::new(), Weak::new());
    let handle = if let Some(cx) = cx {
      let runtime = runtime.unwrap().clone();
      let host = self.host.clone();
      let frame = options["frame"] != false;
      let style = options["titleBarStyle"].as_str().unwrap_or("default");
      let hidden = !frame || style != "default";
      let lights = &options["trafficLightPosition"];
      let traffic_light_position = match (lights["x"].as_f64(), lights["y"].as_f64()) {
        (Some(x), Some(y)) => Some(point(px(x as f32), px(y as f32))),
        _ => (style == "hiddenInset").then(|| point(px(20.), px(18.))),
      }
      .filter(|_| frame && hidden);
      let outer = size(px(width), px(height));
      let origin = match (options["x"].as_f64(), options["y"].as_f64()) {
        (Some(x), Some(y)) => point(px(x as f32), px(y as f32)),
        _ => cx.centered(outer).origin,
      };
      let child = options["parent"].is_u64();
      let later = child || options["focusable"] == false;
      let headless = super::headless();
      let show = options["show"] != false && !headless;
      let window_options = WindowOptions {
        #[cfg(windows)]
        accessibility: Some(std::sync::Arc::new(super::accessibility::kit::Handler {
          window: id,
          link: self.link.clone(),
        })),
        bounds: Rect::new(origin, outer),
        outer_size: options["useContentSize"] != true,
        title: options["title"].as_str().unwrap_or("omapp").to_owned(),
        titlebar_hidden: hidden,
        buttons_at: traffic_light_position,
        frameless: !frame,
        transparent,
        show: show && !later,
        resizable: options["resizable"] != false,
        minimizable: options["minimizable"] != false,
        movable: options["movable"] != false,
      };
      let handle = cx.open_window(window_options, |window, _| {
        let view = PageView::new(runtime, host, id, window.id());
        {
          let mut tree = view.input.accessibility.borrow_mut();
          tree.enabled = self.template.app.rust_main;
          #[cfg(target_os = "macos")]
          {
            tree.enabled &=
              super::accessibility::VOICE_OVER.load(std::sync::atomic::Ordering::Relaxed);
          }
          #[cfg(not(target_os = "macos"))]
          {
            tree.kit.title = options["title"].as_str().unwrap_or("omapp").into();
          }
        }
        crate::render::Hud::install(&view.page, window);
        (data, input) = (Rc::downgrade(&view.page), Rc::downgrade(&view.input));
        Box::new(view)
      })?;
      cx.update_window(handle, |window, _| {
        self
          .link
          .main(ToMain::Window(id, window.id(), window.control().clone()));
        for (apply, change) in [
          (
            min != [0.; 2] || max != [0.; 2],
            WindowChange::SizeLimits(size(px(min[0]), px(min[1])), size(px(max[0]), px(max[1]))),
          ),
          (options["alwaysOnTop"] == true, WindowChange::AlwaysOnTop(3)),
          (
            options["maximizable"] == false,
            WindowChange::Maximizable(false),
          ),
          (options["closable"] == false, WindowChange::Closable(false)),
          (
            true,
            WindowChange::Background(renderer::Color::hex(
              (background.0 << 8) | background.1 as u32,
            )),
          ),
          (
            options["opacity"].is_number(),
            WindowChange::Opacity(number("opacity", 1.)),
          ),
          (options["hasShadow"] == false, WindowChange::Shadow(false)),
          (
            options["skipTaskbar"] == true,
            WindowChange::SkipTaskbar(true),
          ),
          (
            options["focusable"] == false,
            WindowChange::Focusable(false),
          ),
          (
            vibrancy.is_some() || options["visualEffectState"].as_i64().unwrap_or(0) != 0,
            WindowChange::Vibrancy(
              vibrancy.map(|material| material as isize),
              options["visualEffectState"].as_i64().unwrap_or(0) as isize,
            ),
          ),
          (later && show && !child, WindowChange::Show(true)),
        ] {
          if apply {
            window.change_window(change);
          }
        }
        if options["fullscreen"] == true && !headless {
          window.control().toggle_fullscreen();
        }
        let size = window.viewport_size();
        (self.host.borrow().store.borrow_mut())
          .viewports
          .insert(id, [f32::from(size.width), f32::from(size.height)]);
      });
      Some(handle)
    } else {
      None
    };
    self.views.insert(
      id,
      View {
        handle,
        data,
        input,
        title: None,
        titled: 0,
        title_node: None,
        titles: Vec::new(),
        preload: None,
        script: options["preload"].as_str().map(str::to_owned),
        arguments: options.get("arguments").cloned(),
        webviews: cfg!(target_os = "macos") && options["webviewTag"] == true,
        renderer: None,
        fullscreen: super::HtmlFullscreen::Off,
        focused: true,
        hidden: false,
        dropped: false,
        loads: (0, None),
        executing: Vec::new(),
      },
    );
    Ok(())
  }

  // Loads a page into window `id`: HTML text for `load`, a bundled page or a file for `loadFile`.
  pub(super) fn load(
    &mut self,
    id: u64,
    action: &str,
    args: &serde_json::Value,
    mut cx: Option<&mut App>,
  ) -> Result<()> {
    let start = std::time::Instant::now();
    renderer::trace("page load");
    crate::css::sheet::parser::PAGE.set(id);
    if let Some((files, scripts)) = RELOADED
      .lock()
      .unwrap_or_else(|error| error.into_inner())
      .clone()
    {
      self.files = files;
      self
        .host
        .borrow_mut()
        .update_app(|app| app.scripts = scripts);
    }
    let value = args[2].as_str().context("Expected HTML text or path")?;
    let page = args[3] == "page";
    let request = args[3].as_u64();
    let root = self.host.borrow().app.path.clone();
    let mut file = None;
    let location = if action == "load" {
      Ok("app://app/".to_owned())
    } else if value.starts_with("app:///") {
      Ok(value.to_owned())
    } else if value.starts_with("app:") {
      Err((-300, "ERR_INVALID_URL"))
    } else if value.starts_with("file:") {
      url::Url::parse(value)
        .ok()
        .filter(|url| url.host_str().is_none_or(str::is_empty))
        .and_then(|url| url.to_file_path().ok())
        .map(|path| {
          file = Some(path);
          value.to_owned()
        })
        .ok_or((-300, "ERR_INVALID_URL"))
    } else {
      let path = root.join(value);
      let url = url::Url::from_file_path(&path)
        .map(String::from)
        .map_err(|_| (-300, "ERR_INVALID_URL"));
      file = Some(path);
      url
    };
    let mut read = || {
      let missing = (-6, "ERR_FILE_NOT_FOUND");
      if action == "load" {
        return Ok(Document::parse(value));
      }
      if let Some(name) = value.strip_prefix("app:///") {
        let name = name.split(['?', '#']).next().unwrap();
        if let Some(bytes) = self.template.packed.get(name) {
          return crate::bundle::unpack_page(bytes).map_err(|_| (-2, "ERR_FAILED"));
        }
        return match self.files.get(name) {
          Some(source) => Ok(crate::bundle::page(source)),
          None => Err(missing),
        };
      }
      // The page is read from the path with its links resolved, and that path is the one checked for preloads.
      let path = std::fs::canonicalize(file.as_deref().unwrap()).map_err(|_| missing)?;
      let source = crate::bundle::read_file(&path, 64 << 20).ok_or((-2, "ERR_FAILED"))?;
      file = Some(path);
      String::from_utf8(source)
        .map(|source| Document::parse(&source))
        .map_err(|_| (-2, "ERR_FAILED"))
    };
    let loaded = location
      .clone()
      .and_then(|location| read().map(|doc| (location, doc)));
    let (location, doc) = match loaded {
      Ok(loaded) => loaded,
      Err((code, description)) => {
        let url = location.unwrap_or_else(|_| value.to_owned());
        if self.host.borrow().app.rust_main && !page {
          bail!("Cannot load {value}: {description}");
        }
        if page {
          eprintln!("omapp: navigation: {description} ({code}) loading '{url}'");
        }
        if let Some(view) = self.views.get_mut(&id) {
          if args[4].is_string()
            && let Some(renderer) = &view.renderer
          {
            renderer.call("__omappNavigationFailed", &[&args[4].to_string()])?;
          }
          view.loads.1 = Some(format!("{description} loading {url}"));
        }
        let event =
          serde_json::json!({"request":request,"url":url,"code":code,"description":description});
        self.link.event("failed", id, Some(event), "omapp:failed");
        return Ok(());
      }
    };
    let url = serde_json::json!(location).to_string();
    let snapshot = if let Some(renderer) = &self.views[&id].renderer {
      let reload = page || args[5] == true;
      let snapshot = renderer.call(
        "__omappNavigationSnapshot",
        &[
          &url,
          &args[4].to_string(),
          if reload { "true" } else { "false" },
        ],
      )?;
      // A newer navigation may have canceled this one while main handled will-navigate.
      if snapshot == "false" {
        return Ok(());
      }
      snapshot
    } else {
      "null".into()
    };
    renderer::warm(crate::style::font_lists(&doc));
    // Only bundled pages can run Node preloads. Never enable them for user files or HTML
    // strings.
    let trusted = location.starts_with("app:///")
      || !page
        && file
          .as_ref()
          .is_some_and(|path| crate::bundle::inside(path, &root).as_ref() == Some(path));
    let bundled = self.host.borrow().app.scripts.clone();
    let mut scripts = doc
      .nodes
      .iter()
      .enumerate()
      .filter(|(_, n)| n.tag == "script")
      .filter_map(|(id, n)| {
        let kind = match n
          .attrs
          .get("type")
          .map(|kind| kind.trim().to_ascii_lowercase())
          .as_deref()
        {
          None | Some("" | "module" | "text/javascript" | "application/javascript") => "module",
          Some("preload") => "preload",
          _ => return None,
        };
        let src = n.attrs.get("src");
        let Some(name) = src.and_then(|src| src.strip_prefix("app:///")) else {
          if let Some(src) = src {
            // The build bundles the scripts of `app:` pages, and remote pages need no warning.
            if location.starts_with("file:") {
              eprintln!(
                "omapp: warning: the script {src} of {location} is not in the bundle, so it does not run. Load the page with a path that the build can read."
              );
            }
            return None;
          }
          let text = doc.text(id);
          return (!text.is_empty()).then_some((kind, Cow::Owned(text), "omapp:page"));
        };
        // Stacks name the bundled file, so a build's source map of that name applies.
        let source = bundled.get_key_value(name).and_then(|(name, source)| {
          Some((
            kind,
            Cow::Borrowed(std::str::from_utf8(source).ok()?),
            name.as_str(),
          ))
        });
        if source.is_none() {
          eprintln!("omapp: missing bundled script {name}");
        }
        source
      })
      .collect::<Vec<_>>();
    // The window preload runs after the preload scripts of the page, as Electron runs it after the session preloads.
    let window_script = self
      .views
      .get(&id)
      .and_then(|view| view.script.clone())
      .filter(|_| trusted);
    if let Some(name) = &window_script {
      match bundled
        .get(name)
        .and_then(|source| std::str::from_utf8(source).ok())
      {
        Some(source) => scripts.push(("preload", Cow::Borrowed(source), name)),
        None => eprintln!("omapp: missing bundled script {name}"),
      }
    }
    {
      let mut host = self.host.borrow_mut();
      host.load_page(id, doc);
      // Preload scripts see the page URL, like page scripts.
      host.store.borrow_mut().state(id).base = url::Url::parse(&location).ok();
    }
    let view = self.views.get_mut(&id).context("Window is closed")?;
    view.focused = true;
    if let (Some(handle), Some(cx)) = (view.handle, cx.as_deref_mut()) {
      cx.update_window(handle, |window, _| {
        let host = self.host.borrow();
        host.store.borrow_mut().state(id).attach_window(window);
        window.watch_paints(start, crate::native::devtools::enabled());
        let emulate = crate::native::devtools::emulate_focus();
        view.focused = window.is_active() || emulate;
        let state = window.window_state();
        view.hidden = (state.minimized || !state.visible || state.occluded) && !emulate;
      });
    }
    if let Some(preload) = view.preload.take() {
      let _ = preload.call_logged("__omappBridgeEnd", &[], "omapp:bridge");
    }
    view.renderer = None;
    // The answers of scripts that ended are in the queue already, so they come before these errors.
    for request in &view.executing {
      let data = r#"{"error":"The page navigated before the script ended"}"#;
      self.link.page(ToPage::Window(
        id,
        serde_json::json!({"op":"window","args":["executed", id, request, data]}),
      ));
    }
    let preload = (trusted && scripts.iter().any(|(kind, ..)| *kind == "preload"))
      .then(|| JsContext::new(self.api.clone(), self.host.clone(), Role::Preload(id)))
      .transpose()?
      .map(Rc::new);
    if let (Some(preload), Some(arguments)) = (&preload, &view.arguments) {
      preload.eval(
        &format!("process.argv.push(...{arguments})"),
        "omapp:arguments",
      )?;
    }
    let renderer = Rc::new(JsContext::new(
      self.api.clone(),
      self.host.clone(),
      Role::Renderer(id),
    )?);
    let navigation = renderer.call_value("__omappSetLocation", &[&url, &snapshot])?;
    let href = navigation["url"].as_str().unwrap_or(&location);
    let event = serde_json::json!({"request":request,"url":href,"navigation":navigation});
    self
      .link
      .event("committed", id, Some(event.clone()), "omapp:committed");
    if view.webviews && trusted {
      renderer.call("__omappWebviews", &[])?;
    }
    if cx.is_none() {
      renderer.eval_scoped(
                    "(s=>addEventListener('error', event => queueMicrotask(() => { if (!event.defaultPrevented) s.__omappTrackModule(Promise.reject(event.error)); })))(this.__omappInternal)",
                    "omapp:check",
                )?;
    }
    for (kind, script, name) in &scripts {
      if *kind == "preload"
        && let Some(preload) = &preload
        && let Err(error) = preload.eval(script, name)
      {
        if cx.is_none() {
          return Err(error);
        }
        eprintln!("omapp: preload script: {error:#}");
      }
    }
    if view.hidden {
      renderer.call_logged(
        "__omappDispatch",
        &[
          "\"window:visibility\"",
          "[]",
          "{\"hidden\":true,\"quiet\":true}",
        ],
        "omapp:visibility",
      )?;
    }
    if !view.focused {
      renderer.call_logged(
        "__omappDispatch",
        &["\"window:blur\"", "[]", "{\"quiet\":true}"],
        "omapp:blur",
      )?;
    }
    renderer.call_logged("__omappSyncBridge", &[], "omapp:bridge")?;
    if let Err(error) = renderer.call_logged("__omappImages", &[], "omapp:images") {
      eprintln!("omapp: {error}");
    }
    // Run one page script per __omappNext call so the engine drains microtasks between scripts.
    use crate::host::context::NEXT;
    for (mut source, url) in scripts
      .iter()
      .filter(|(kind, ..)| *kind == "module")
      .map(|(_, script, name)| (&**script, *name))
    {
      loop {
        let more = match scripted(cx.as_deref_mut(), || {
          if source == NEXT {
            renderer.eval_scoped(source, url)
          } else {
            renderer.eval_page(source, url)
          }
        }) {
          Ok(more) => more == "true",
          Err(error) => {
            if cx.is_none() {
              return Err(error);
            }
            eprintln!("omapp: page script: {error:#}");
            true
          }
        };
        if source == NEXT && !more {
          break;
        }
        source = NEXT;
      }
    }
    if let Err(error) = scripted(cx.as_deref_mut(), || {
      renderer.call_logged("__omappLoaded", &[], "omapp:loaded")
    }) {
      if cx.is_none() {
        return Err(error);
      }
      eprintln!("omapp: page script: {error:#}");
    }
    view.preload = preload;
    view.loads.1 = None;
    view.renderer = Some(renderer);
    view.title = None;
    (view.titled, view.title_node) = (0, None);
    view.titles.clear();
    if let (Some(handle), Some(cx)) = (view.handle, cx) {
      cx.refresh_window(handle);
    }
    // As in Electron, the title of the new page comes before dom-ready.
    if !self.host.borrow().app.rust_main {
      self.titles(None)?;
    }
    self.link.event("loaded", id, Some(event), "omapp:loaded");
    Ok(())
  }
}
