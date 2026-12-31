mod accessibility;
pub mod app;
pub(crate) mod main;
pub(crate) mod mcp;
mod page;
#[cfg(test)]
mod tests;
mod view;
#[cfg(not(target_os = "macos"))]
pub(crate) use view::open_select;
pub(crate) use view::show_bubble;

use crate::bundle::Feature;
use crate::host::link::{Link, PageQueue, ToMain, ToPage};
use crate::{engine::LightJs, engine::Role, host::Host, host::context::JsContext};
use anyhow::{Context as _, Result, bail, ensure};
use bbtree::unsync::BBTreeMap;
use main::Main;
use renderer::{App, WindowChange, WindowId};
use std::{
  cell::RefCell,
  collections::HashMap,
  rc::{Rc, Weak},
  sync::{
    Arc, PoisonError,
    atomic::{AtomicBool, Ordering},
  },
  time::{Duration, Instant},
};

static HEADLESS: AtomicBool = AtomicBool::new(false);

/// Keeps all windows hidden, as `omapp run --headless` does. Hidden windows still get frames, and pages and main
/// code see them as shown and focused. Call it before the app loads.
pub fn set_headless() {
  HEADLESS.store(true, Ordering::Relaxed);
  renderer::PACE_HIDDEN.store(true, Ordering::Relaxed);
  // No Dock icon, and the app never takes the focus.
  #[cfg(target_os = "macos")]
  let _ = renderer::native::activation_policy(Some("prohibited"));
}

pub(crate) fn headless() -> bool {
  HEADLESS.load(Ordering::Relaxed)
}

pub(crate) struct View {
  handle: Option<WindowId>,
  data: Weak<crate::render::ViewState>,
  input: Weak<view::Input>,
  title: Option<String>,
  // The document revision that `title` was read at, its `<title>` node, and the `<title>` nodes of the page.
  titled: u64,
  title_node: Option<usize>,
  titles: Vec<usize>,
  preload: Option<Rc<JsContext>>,
  // The bundled chunk of `webPreferences.preload`.
  script: Option<String>,
  // `webPreferences.additionalArguments`, which the preload has at the end of `process.argv`.
  arguments: Option<serde_json::Value>,
  // Whether the page has the `<webview>` element.
  webviews: bool,
  renderer: Option<Rc<JsContext>>,
  fullscreen: HtmlFullscreen,
  focused: bool,
  // The page sees the window as hidden: hidden, minimized or covered.
  hidden: bool,
  // A message to the page was dropped and the developer was told.
  dropped: bool,
  // The count of ended loads, and the error of the last one, for the devtools `navigate` tool of a Rust main.
  loads: (u64, Option<String>),
  // The `executeJavaScript()` requests that the page has not answered.
  executing: Vec<serde_json::Value>,
}

// The fullscreen that the page asked for. `restore` leaves the window fullscreen mode on exit, and `seen` is set
// once the window was fullscreen, so a window change without it ends the page fullscreen.
#[derive(PartialEq)]
enum HtmlFullscreen {
  Off,
  On { restore: bool, seen: bool },
}

impl View {
  fn engines(&self) -> impl Iterator<Item = &JsContext> {
    self
      .preload
      .iter()
      .chain(self.renderer.iter())
      .map(Rc::as_ref)
  }
}

type Reloaded = (
  Arc<HashMap<String, String>>,
  Arc<HashMap<String, bytes::Bytes>>,
);

static RELOADED: std::sync::Mutex<Option<Reloaded>> = std::sync::Mutex::new(None);

// The windows whose pages made `<iframe>` web views, which a web view event wakes.
pub(crate) static FRAMED: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());

/// Ends the process after the app ran.
pub fn exit(code: i32) -> ! {
  crate::web::storage::settle();
  // WARNING: on Linux the exit handlers of Mesa close the EGL display while render threads still draw, and
  // they panic. So Linux flushes the C streams and ends without exit handlers.
  #[cfg(target_os = "linux")]
  unsafe {
    libc::fflush(std::ptr::null_mut());
    libc::_exit(code)
  }
  #[cfg(not(target_os = "linux"))]
  std::process::exit(code)
}

pub struct Desktop {
  api: Rc<LightJs>,
  host: Rc<RefCell<Host>>,
  main: Option<Rc<Main>>,
  link: Link,
  queue: Arc<PageQueue>,
  views: HashMap<u64, View>,
  files: Arc<HashMap<String, String>>,
  template: Arc<Template>,
  owner: Option<u64>,
  ended: bool,
  quit: bool,
  wake: Option<(Instant, renderer::Timer)>,
  scheduled: bool,
  // The deadline of the armed shrink timer of the engine.
  shrinking: Rc<std::cell::Cell<Option<Instant>>>,
}

thread_local! {
    // Skip destruction: this needs the context table of the engine, which exits first.
    static PAGE_SIDE: std::mem::ManuallyDrop<RefCell<Option<Rc<RefCell<Desktop>>>>> = const { std::mem::ManuallyDrop::new(RefCell::new(None)) };
}

struct Template {
  app: crate::bundle::AppInfo,
  files: Arc<HashMap<String, String>>,
  packed: Arc<HashMap<String, bytes::Bytes>>,
}

impl Template {
  fn host(&self, link: &Link) -> Host {
    Host {
      link: Some(link.clone()),
      ..Host::new(self.app.clone())
    }
  }
}

impl Desktop {
  pub fn load_bundle(bundle: crate::bundle::Bundle, launch: bool) -> Result<Self> {
    ensure!(
      bundle.main.is_some() || bundle.files.contains_key("app.js"),
      "Start a Rust app with its Cargo executable"
    );
    Self::prepare(bundle, false, launch)
  }

  // Each line from `omapp dev` holds the changed files, as `[kept start, kept end, new middle, old length]` or
  // `null` for a removed file, and what each changed page does: `"reload"`, or a list of sheets to swap.
  pub fn reload_from(&self, mut input: impl std::io::BufRead + Send + 'static) {
    let link = self.link.clone();
    let (mut pages, mut scripts) = (self.files.clone(), self.template.app.scripts.clone());
    let _ = std::thread::Builder::new()
      .name("omapp-reload".into())
      .spawn(move || {
        let mut line = Vec::new();
        while input
          .read_until(b'\n', &mut line)
          .is_ok_and(|read| read > 0)
        {
          let (mut next_pages, mut next_scripts) = ((*pages).clone(), (*scripts).clone());
          let update = serde_json::from_slice::<serde_json::Value>(&line)
            .ok()
            .filter(|update| {
              update["files"]
                .as_object()
                .into_iter()
                .flatten()
                .all(|(name, patch)| {
                  let old = next_pages
                    .get(name)
                    .map(String::as_bytes)
                    .or_else(|| next_scripts.get(name).map(|bytes| &bytes[..]))
                    .unwrap_or_default();
                  let new = match patch.as_array().map(Vec::as_slice) {
                    Some([start, end, middle, length]) => {
                      let [start, end, length] = [start, end, length]
                        .map(|value| value.as_u64().unwrap_or(u64::MAX) as usize);
                      if length != old.len() || start.saturating_add(end) > old.len() {
                        return false;
                      }
                      Some(
                        [
                          &old[..start],
                          middle.as_str().unwrap_or_default().as_bytes(),
                          &old[old.len() - end..],
                        ]
                        .concat(),
                      )
                    }
                    Some(_) => return false,
                    None => None,
                  };
                  if name.ends_with(".html") {
                    match new.map(String::from_utf8) {
                      Some(Ok(new)) => next_pages.insert(name.clone(), new),
                      Some(Err(_)) => return false,
                      None => next_pages.remove(name),
                    };
                  } else if name.starts_with("script-") || name.starts_with("sheet-") {
                    match new {
                      Some(new) => next_scripts.insert(name.clone(), new.into()),
                      None => next_scripts.remove(name),
                    };
                  }
                  true
                })
            });
          match update {
            Some(update) => {
              (pages, scripts) = (Arc::new(next_pages), Arc::new(next_scripts));
              *RELOADED.lock().unwrap_or_else(|error| error.into_inner()) =
                Some((pages.clone(), scripts.clone()));
              link.page(ToPage::All(
                serde_json::json!({"op":"reload","pages":update["pages"]}),
              ));
            }
            // `omapp dev` starts the app again with the whole bundle.
            None => {
              eprintln!("omapp: the bundle update does not fit the app; restarting");
              crate::web::storage::settle();
              std::process::exit(75);
            }
          }
          line.clear();
        }
      });
  }

  pub(crate) fn dispatch(
    runtime: Rc<RefCell<Self>>,
    id: u64,
    name: &str,
    path: &[usize],
    data: serde_json::Value,
    window: Option<&mut renderer::Window>,
    cx: &mut App,
  ) -> bool {
    let renderer = runtime
      .borrow()
      .views
      .get(&id)
      .and_then(|v| v.renderer.clone());
    let Some(renderer) = renderer else {
      return false;
    };
    let result = view::scripted(cx, window, || {
      renderer.call(
        "__omappDispatch",
        &[
          &serde_json::json!(name).to_string(),
          &serde_json::json!(path).to_string(),
          &data.to_string(),
        ],
      )
    });
    let allowed = result.as_ref().is_ok_and(|value| value == "true");
    if let Err(error) = result {
      eprintln!("omapp: {error}");
    }
    let schedule = runtime
      .try_borrow_mut()
      .is_ok_and(|mut app| !std::mem::replace(&mut app.scheduled, true));
    if schedule {
      cx.defer(move |cx| {
        if let Ok(mut app) = runtime.try_borrow_mut() {
          app.scheduled = false;
        }
        Self::drive(runtime, cx)
      });
    }
    allowed
  }

  pub fn new(files: &BBTreeMap<String, String>) -> Result<Self> {
    let files = files.clone();
    Self::prepare(
      crate::bundle::Bundle {
        files,
        ..Default::default()
      },
      false,
      false,
    )
  }

  fn prepare(mut bundle: crate::bundle::Bundle, rust: bool, launch: bool) -> Result<Self> {
    let package =
      crate::bundle::Package::parse(bundle.files.get("package.json").map(String::as_str))?;
    let app = crate::bundle::AppInfo::new(&mut bundle, &package, rust)?;
    let crate::bundle::Bundle {
      files, pages, main, ..
    } = bundle;
    let files = &files;
    let windows = !pages.is_empty() || files.keys().any(|name| name.ends_with(".html"));
    let api = LightJs::load()?;
    renderer::trace("engine loaded");
    // Preload Metal, the window server and CoreText here, while the main script starts, to avoid delays at launch
    // and the first frame.
    #[cfg(target_os = "macos")]
    if windows {
      let _ = std::thread::Builder::new()
        .name("omapp-warm".into())
        .spawn(|| {
          use renderer::{Font, TextRun, TextSystem};
          #[link(name = "CoreGraphics", kind = "framework")]
          unsafe extern "C" {
            fn CGMainDisplayID() -> u32;
          }
          renderer::prewarm();
          unsafe { CGMainDisplayID() };
          let text = TextSystem::new();
          let run = TextRun {
            len: 2,
            font: Font::new(".SystemUIFont"),
            ..Default::default()
          };
          let line = text.shape_line("Ag", renderer::px(13.), &run);
          if let Some(glyph) = line.line.glyphs.first() {
            text.glyph_pixels(
              glyph.font,
              glyph.id,
              glyph.size,
              2.,
              0,
              false,
              0.,
              renderer::Join::TEXT,
            );
          }
          text.face(&Font {
            weight: 600.,
            ..Font::new(".SystemUIFont")
          });
          text.face(&Font::new("Menlo"));
          text.face(&Font::new("Helvetica"));
        });
    }
    // Make the GPU device and pipelines while the main script starts.
    #[cfg(not(target_os = "macos"))]
    if windows {
      let _ = std::thread::Builder::new()
        .name("omapp-warm".into())
        .spawn(renderer::prewarm);
    }
    let link = Link::new();
    // Install the waker before the app runs, because native producers of this thread capture it then.
    crate::engine::Waker::install({
      let link = link.clone();
      move || link.wake_main()
    });
    crate::webview::on_event({
      let link = link.clone();
      move || {
        link.wake_main();
        for &id in FRAMED.lock().unwrap_or_else(PoisonError::into_inner).iter() {
          link.wake_page(id);
        }
      }
    });
    if windows && launch {
      #[cfg(target_os = "macos")]
      renderer::native::prepare_appkit();
    }
    crate::web::LOCAL_NETWORK.store(app.features.has(Feature::LocalNetwork), Ordering::Relaxed);
    let template = Arc::new(Template {
      app,
      files: Arc::new(
        files
          .iter()
          .filter(|(name, _)| name.ends_with(".html"))
          .map(|(name, source)| (name.clone(), source.clone()))
          .collect(),
      ),
      packed: Arc::new(pages),
    });
    let host = template.host(&link);
    let host = Rc::new(RefCell::new(host));
    let main_host = Rc::new(RefCell::new(template.host(&link)));
    let engine = if rust {
      None
    } else {
      let engine = JsContext::new(api.clone(), main_host.clone(), Role::Main)?;
      match &main {
        Some(main) => engine.load_main(
          files,
          std::str::from_utf8(main).context("Invalid app.bundle data")?,
          "app.js",
        )?,
        None => engine.load_bundle(files, "app.js")?,
      }
      renderer::trace("main module");
      Some(engine)
    };
    Ok(Self {
      main: Some(Main::new(engine, main_host, link.clone(), api.clone())),
      api,
      host,
      queue: link.shared_queue(),
      link,
      views: HashMap::new(),
      files: template.files.clone(),
      template,
      owner: None,
      ended: false,
      quit: false,
      wake: None,
      scheduled: false,
      shrinking: Rc::default(),
    })
  }

  fn pump(&mut self, mut cx: Option<&mut App>, runtime: Option<&Rc<RefCell<Self>>>) -> Result<()> {
    for _ in 0..64 {
      if let Some(main) = &self.main {
        main.receive();
      }
      let messages = self.queue.take();
      if messages.is_empty() && self.link.quitting() {
        self.quit = true;
        return Ok(());
      }
      if messages.is_empty() {
        if runtime.is_none() {
          self.titles(cx.as_deref_mut())?;
        }
        if !self.queue.pending() && !(self.main.is_some() && self.link.main_pending()) {
          return Ok(());
        }
        continue;
      }
      for message in messages {
        let (id, command) = match message {
          ToPage::Bridge(id, message) => {
            let Some(view) = self.views.get_mut(&id) else {
              continue;
            };
            match view.preload.clone() {
              Some(preload) => {
                if let Err(error) = scripted(cx.as_deref_mut(), || {
                  preload.deliver("__omappBridgeDeliver", message)
                }) {
                  eprintln!("omapp: {error:#}");
                }
              }
              None
                if !view.dropped
                  && message.value[1] == "event"
                  && !self.host.borrow().app.production =>
              {
                view.dropped = true;
                eprintln!(
                  "omapp: a message from main to window {id} does nothing: its page has no preload script"
                );
              }
              None => {}
            }
            continue;
          }
          ToPage::All(command) => {
            if command["op"] == "theme" {
              self.host.borrow_mut().sync_theme();
            } else if command["op"] == "accessibility" {
              for &id in self.views.keys() {
                self.link.page(ToPage::Window(
                  id,
                  serde_json::json!({"op":"window","args":["accessibility", id, command["on"]]}),
                ));
              }
            } else if command["op"] == "reload" {
              let host = self.host.borrow();
              for &id in self.views.keys() {
                let Some(url) = host.page_url(id) else {
                  continue;
                };
                let name = url.path().trim_start_matches('/');
                let args = match &command["pages"][name] {
                  _ if url.scheme() != "app" => continue,
                  serde_json::Value::Null => continue,
                  serde_json::Value::Array(sheets) => {
                    serde_json::json!(["sheets", id, url.as_str(), sheets])
                  }
                  _ => serde_json::json!(["loadFile", id, url.as_str(), "page"]),
                };
                self.link.page(ToPage::Window(
                  id,
                  serde_json::json!({"op":"window","args":args}),
                ));
              }
            }
            continue;
          }
          ToPage::Window(id, command) => (id, command),
        };
        let args = &command["args"];
        let action = args[0].as_str().context("Missing window action")?;
        if action != "create" && !self.views.contains_key(&id) {
          continue;
        }
        match action {
          "create" => self.open(id, args, cx.as_deref_mut(), runtime)?,
          "accessibility" | "accessibilityClient" | "accessibilityTitle" => {
            let view = &self.views[&id];
            if let (Some(input), Some(handle), Some(cx)) =
              (view.input.upgrade(), view.handle, cx.as_deref_mut())
            {
              let mut tree = input.accessibility.borrow_mut();
              match action {
                #[cfg(not(target_os = "macos"))]
                "accessibilityClient" => tree.kit.client = args[2] == true,
                #[cfg(not(target_os = "macos"))]
                "accessibilityTitle" => {
                  if tree.kit.custom_title && args[3] != true {
                    continue;
                  }
                  tree.kit.custom_title = args[3] == true;
                  tree.kit.title = args[2].as_str().unwrap_or_default().into();
                  if !tree.active() {
                    continue;
                  }
                  tree.last = None;
                }
                _ => tree.enabled = args[2] == true,
              }
              cx.update_window(handle, |window, _| {
                if tree.active() {
                  window.refresh();
                } else {
                  let _ = tree.update(window, id, None);
                }
              });
            }
          }
          "accessibilityAction" => {
            let view = &self.views[&id];
            let node = args[2].as_u64().unwrap_or_default() as usize;
            let current = view.input.upgrade().is_some_and(|input| {
              let tree = input.accessibility.borrow();
              #[cfg(target_os = "macos")]
              let revision = args[3].as_u64();
              #[cfg(not(target_os = "macos"))]
              let revision = tree.kit.revisions.get(&node).copied();
              tree.active()
                && revision.is_some_and(|revision| {
                  self
                    .host
                    .borrow()
                    .store
                    .borrow()
                    .pages
                    .get(&id)
                    .is_some_and(|page| {
                      node < page.doc.nodes.len() && page.doc.nodes.revision(node) == revision
                    })
                })
            });
            if current
              && let Some(renderer) = view.renderer.clone()
              && let Err(error) = scripted(cx.as_deref_mut(), || {
                renderer.call(
                  "__omappAccessibilityAction",
                  &[&args[2].to_string(), &args[4].to_string()],
                )
              })
            {
              eprintln!("omapp: accessibility: {error:#}");
            }
          }
          "load" | "loadFile" => {
            // A close stops the scripts of the page, so its load fails and must not end the app.
            if let Err(error) = self.load(id, action, args, cx.as_deref_mut())
              && !self.link.stopping(id)
            {
              return Err(error);
            }
            if let Some(view) = self.views.get_mut(&id) {
              view.loads.0 += 1;
            }
          }
          "deliver" => {
            let name = match args[2].as_str() {
              Some("filesPicked") => "__omappFilesPicked",
              Some("selectPicked") => "__omappSelectPicked",
              Some("webview") => "__omappWebviewEvent",
              Some("permission") => "__omappPermission",
              _ => continue,
            };
            let mut args = args.clone();
            // The page gets the name, size and an index of each picked file, and reads its bytes when it needs them.
            if name == "__omappFilesPicked"
              && let Some(files) = args[3][1].as_array_mut()
            {
              let mut host = self.host.borrow_mut();
              let paths = host.dropped.entry(id).or_default();
              files.retain_mut(|file| {
                let path = std::path::PathBuf::from(file.as_str().unwrap_or_default());
                let Some(metadata) = std::fs::metadata(&path)
                  .ok()
                  .filter(|metadata| metadata.is_file())
                else {
                  return false;
                };
                let modified = metadata
                  .modified()
                  .ok()
                  .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                  .map_or(0, |time| time.as_millis() as u64);
                *file = serde_json::json!({"name":path.file_name().unwrap_or_default().to_string_lossy(),"file":paths.len(),"size":metadata.len(),"lastModified":modified});
                paths.push(path.to_string_lossy().into_owned());
                true
              });
            }
            if let Some(renderer) = self.views[&id].renderer.clone() {
              let values = args[3]
                .as_array()
                .into_iter()
                .flatten()
                .map(serde_json::Value::to_string)
                .collect::<Vec<_>>();
              let values = values.iter().map(String::as_str).collect::<Vec<_>>();
              if let Err(error) = scripted(cx.as_deref_mut(), || renderer.call(name, &values)) {
                eprintln!("omapp: page script: {error:#}");
              }
            }
          }
          "sheets" => {
            let renderer = self.views[&id].renderer.clone();
            let sheets = args[3].to_string();
            let swapped = renderer.is_some_and(|renderer| {
              scripted(cx.as_deref_mut(), || {
                renderer.call("__omappSheets", &[&sheets])
              })
              .is_ok_and(|swapped| swapped == "true")
            });
            if !swapped {
              self.link.page(ToPage::Window(
                id,
                serde_json::json!({"op":"window","args":["loadFile", id, args[2], "page"]}),
              ));
            }
          }
          #[cfg(not(target_os = "macos"))]
          "menu" => view::open_menu(id, &args[2]),
          "edit" => {
            if let Some(renderer) = self.views[&id].renderer.clone() {
              let command = args[2].as_str().unwrap_or_default();
              let text = args[3].as_str().unwrap_or_default();
              let app = cx.as_deref_mut().map(|cx| (cx, None));
              view::edit(&renderer, app, command, text);
            }
          }
          "insertCSS" | "removeInsertedCSS" => {
            let host = self.host.borrow();
            let mut store = host.store.borrow_mut();
            let Some(page) = store.pages.get_mut(&id) else {
              continue;
            };
            let state = &mut page.state;
            let key = args[2].as_str().unwrap_or_default();
            if action == "insertCSS" {
              crate::css::sheet::parser::PAGE.set(id);
              let css = args[3].as_str().unwrap_or_default();
              let sheet = Rc::new(crate::css::sheet::Stylesheet::parse(css));
              state
                .styles
                .inserted
                .push((key.to_owned(), sheet, args[4] == true));
            } else {
              state.styles.inserted.retain(|(old, ..)| old != key);
            }
            state.styles.invalidate();
            page.dirty = true;
          }
          "close" => {
            if let Some(view) = self.views.remove(&id) {
              FRAMED
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|&other| other != id);
              if let Some(data) = view.data.upgrade() {
                data.frames.borrow_mut().clear();
              }
              if let (Some(handle), Some(cx)) = (view.handle, cx.as_deref_mut()) {
                cx.update_window(handle, |window, _| window.close());
              }
              self.host.borrow_mut().close_page(id);
              crate::web::storage::forget(id);
              self.link.page_stopped(id);
              self.ended = self.owner == Some(id);
              if self.ended {
                crate::native::devtools::uninstall();
              }
            }
          }
          "menuAfterFrame" => {
            let link = self.link.clone();
            let handle = self.views.get(&id).and_then(|view| view.handle);
            let (Some(handle), Some(cx)) = (handle, cx.as_deref_mut()) else {
              link.call("__omappInitMenu", Vec::new(), "omapp:menu");
              continue;
            };
            cx.update_window(handle, |window, _| {
              let state = window.window_state();
              // A hidden or covered window draws no frame.
              if !state.visible || state.minimized || state.occluded {
                return link.call("__omappInitMenu", Vec::new(), "omapp:menu");
              }
              window.next_frame(|window, _| {
                window
                  .next_frame(move |_, _| link.call("__omappInitMenu", Vec::new(), "omapp:menu"))
              })
            });
          }
          "capture" => {
            let request = args[2].as_u64().context("Missing capture request")?;
            let rect = args[3].clone();
            let view = self.views.get(&id).context("Window is closed")?;
            if let (Some(handle), Some(cx), Some(runtime)) =
              (view.handle, cx.as_deref_mut(), runtime)
            {
              let (runtime, link, data) = (runtime.clone(), self.link.clone(), view.data.clone());
              let start = move |cx: &mut App| {
                cx.update_window(handle, |window, _| {
                  let scale = window.scale_factor() / window.zoom();
                  window.capture(move |frame, cx| {
                    let answer = move |frame: Result<Frame>| match frame.and_then(|frame| png(frame, scale, &rect, false)) {
                      Ok(([width, height], bytes)) => serde_json::json!({"id":request,"width":width,"height":height,"png":base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes)}),
                      Err(error) => serde_json::json!({"id":request,"error":error.to_string()}),
                    };
                    let (later, late) = (link.clone(), answer.clone());
                    let views = data.upgrade();
                    let Some(frame) = with_views(views.as_deref(), f64::from(scale), frame, move |frame| {
                      later.event("captured", id, Some(late(frame)), "omapp:capture");
                    }) else {
                      return;
                    };
                    let data = answer(frame);
                    // The window is busy drawing here, so a capture requested by the reply must wait for the next drive.
                    cx.defer(move |cx| {
                      link.event("captured", id, Some(data), "omapp:capture");
                      Desktop::drive(runtime, cx);
                    });
                  });
                });
              };
              // A page task that runs inside an update of the window has it lent out, so the capture starts after it.
              match cx.update_window(handle, |_, _| ()) {
                Some(()) => start(cx),
                None => cx.defer(start),
              }
            }
          }
          "execute" | "executed" => {
            let request = &args[2];
            if let Some(view) = self.views.get_mut(&id) {
              if action == "execute" {
                view.executing.push(request.clone());
              } else if let Some(at) = view.executing.iter().position(|other| other == request) {
                view.executing.swap_remove(at);
              } else {
                continue;
              }
            }
            let result = match (action, self.views[&id].renderer.as_ref()) {
                            ("executed", _) => Some(args[3].clone()),
                            (_, None) => Some(serde_json::json!({"error":"The window has no page"}).to_string().into()),
                            (_, Some(renderer)) => {
                                let source = format!("(s=>{{const done=s.__omappInternal.__omappExecuted;try{{done({request},s.__omappCompile({},'omapp:execute'),false)}}catch(e){{done({request},e,true)}}}})(this)", args[3]);
                                scripted(cx.as_deref_mut(), || {
                                    renderer.eval_scoped(&source, "omapp:execute")
                                })
                                .err()
                            }
                                .map(|error| serde_json::json!({"error":error.to_string()}).to_string().into()),
                        };
            if let Some(data) = result {
              if action == "execute"
                && let Some(view) = self.views.get_mut(&id)
              {
                view.executing.pop();
              }
              self.link.event(
                "executed",
                id,
                Some(serde_json::json!({"request":request,"data":data})),
                "omapp:executed",
              );
            }
          }
          "navigate" => self.link.main(ToMain::Navigate(
            id,
            serde_json::json!({"url":args[2],"allowed":args[3],"token":args[4]}),
          )),
          "cancelNavigation" => {
            if let Some(renderer) = &self.views[&id].renderer {
              renderer.call("__omappNavigationFailed", &[&args[2].to_string()])?;
            }
          }
          "willNavigate" => {
            let mut host = self.host.borrow_mut();
            if args[2] == true {
              host.navigating.insert(id);
            } else {
              host.navigating.remove(&id);
            }
          }
          "htmlFullscreen" => {
            let on = args[2] == true;
            let view = self.views.get_mut(&id).context("Window is closed")?;
            if on == (view.fullscreen != HtmlFullscreen::Off) {
              continue;
            }
            let restore = matches!(
              std::mem::replace(&mut view.fullscreen, HtmlFullscreen::Off),
              HtmlFullscreen::On { restore: true, .. }
            );
            let mut was = false;
            if let (Some(handle), Some(cx)) = (view.handle, cx.as_deref_mut()) {
              cx.update_window(handle, |window, _| {
                was = window.window_state().fullscreen;
                if on && !was || restore && was {
                  window.control().toggle_fullscreen();
                }
              });
            }
            if on {
              view.fullscreen = HtmlFullscreen::On {
                restore: !was,
                seen: was,
              };
            }
            self
              .link
              .event("html-full-screen", id, Some(on.into()), "omapp:fullscreen");
          }
          "background" => {
            let color = args[2]
              .as_str()
              .and_then(crate::css::value::color::color)
              .unwrap_or((0xffffff, 255));
            self.host.borrow_mut().set_background(id, color);
            if let (Some(handle), Some(cx)) = (self.views[&id].handle, cx.as_deref_mut()) {
              cx.update_window(handle, |window, _| {
                window.change_window(WindowChange::Background(renderer::Color::hex(
                  (color.0 << 8) | color.1 as u32,
                )));
                window.refresh();
              });
            }
          }
          // Like the devtools input tool, `sendInputEvent()` sends events to the window, so they take the path of real input.
          "sendInput" => {
            use renderer::{Button, Event, Key, Modifiers, WheelPhase, point, px};
            let (Some(handle), Some(cx)) = (self.views[&id].handle, cx.as_deref_mut()) else {
              continue;
            };
            let input = &args[2];
            let at = point(
              px(input["x"].as_f64().unwrap_or(0.) as f32),
              px(input["y"].as_f64().unwrap_or(0.) as f32),
            );
            let mut modifiers = Modifiers::NONE;
            for name in input["modifiers"].as_array().into_iter().flatten() {
              modifiers = modifiers.plus(match name.as_str().unwrap_or("") {
                "shift" => Modifiers::SHIFT,
                "control" | "ctrl" => Modifiers::CTRL,
                "alt" => Modifiers::ALT,
                "meta" | "cmd" | "command" => Modifiers::COMMAND,
                _ => Modifiers::NONE,
              });
            }
            let button = match input["button"].as_str() {
              Some("right") => Button::Right,
              Some("middle") => Button::Middle,
              _ => Button::Left,
            };
            let clicks = input["clickCount"].as_u64().unwrap_or(1).max(1) as usize;
            let key = input["keyCode"].as_str().unwrap_or("");
            let key = Key::parse(key).map(|(key, held)| (key, modifiers.plus(held)));
            let text = key.as_ref().and_then(|(key, _)| key.text.clone());
            let event = match input["type"].as_str().unwrap_or("") {
              "mouseMove" | "mouseEnter" => Event::PointerMove {
                at,
                held: None,
                modifiers,
                pen: None,
              },
              "mouseDown" => Event::PointerDown {
                at,
                button,
                modifiers,
                clicks,
                pen: None,
              },
              "mouseUp" => Event::PointerUp {
                at,
                button,
                modifiers,
                clicks,
                pen: None,
              },
              "mouseWheel" => Event::Wheel {
                at,
                delta: point(
                  input["deltaX"].as_f64().unwrap_or(0.) as f32,
                  input["deltaY"].as_f64().unwrap_or(0.) as f32,
                ),
                lines: false,
                phase: WheelPhase::None,
                modifiers,
              },
              "keyDown" | "rawKeyDown" => match key {
                Some((key, modifiers)) => Event::KeyDown {
                  key,
                  modifiers,
                  repeat: input["isAutoRepeat"] == true,
                  ime: false,
                },
                None => continue,
              },
              "keyUp" => match key {
                Some((key, modifiers)) => Event::KeyUp {
                  key,
                  modifiers,
                  ime: false,
                },
                None => continue,
              },
              "char" => {
                let text = text.unwrap_or_else(|| input["keyCode"].as_str().unwrap_or("").into());
                cx.defer(move |cx| {
                  cx.update_window(handle, |window, cx| {
                    if !window.key_to_control(Some(&text)) {
                      window.insert_text(&text, cx)
                    }
                  });
                });
                continue;
              }
              _ => continue,
            };
            let key = matches!(event, Event::KeyDown { .. } | Event::KeyUp { .. });
            // Input handlers borrow the desktop, which the caller holds now.
            cx.defer(move |cx| {
              cx.update_window(handle, |window, cx| {
                if !(key && window.key_to_control(None)) {
                  window.dispatch_event(event, cx);
                }
              });
            });
          }
          "zoom" => {
            if let (Some(handle), Some(cx)) = (self.views[&id].handle, cx.as_deref_mut()) {
              cx.update_window(handle, |window, _| {
                window.set_zoom(args[2].as_f64().unwrap_or(1.) as f32)
              });
            }
          }
          "vibrancy" => {
            if let (Some(handle), Some(cx)) = (self.views[&id].handle, cx.as_deref_mut()) {
              cx.update_window(handle, |window, _| {
                window.change_window(WindowChange::Vibrancy(
                  args[2].as_i64().map(|material| material as isize),
                  args[3].as_i64().unwrap_or(0) as isize,
                ));
              });
            }
          }
          _ => bail!("Unsupported window action: {action}"),
        }
      }
    }
    Ok(())
  }

  fn titles(&mut self, mut cx: Option<&mut App>) -> Result<()> {
    for (&id, view) in &mut self.views {
      let title = {
        let host = self.host.borrow();
        let store = host.store.borrow();
        let Some(page) = store.pages.get(&id) else {
          continue;
        };
        let nodes = &page.doc.nodes;
        let since = std::mem::replace(&mut view.titled, nodes.latest());
        if since == view.titled {
          continue;
        }
        // A search walks all nodes, so it runs only when a title, its text or the set of titles changes.
        let title = |id: usize| nodes.get(id).is_some_and(|node| node.tag == "title");
        let mut changed = false;
        for id in nodes.changed_since(since) {
          if title(id) {
            changed = true;
            if !view.titles.contains(&id) {
              view.titles.push(id);
            }
          } else if nodes
            .get(id)
            .and_then(|node| node.parent)
            .is_some_and(title)
          {
            changed = true;
          }
        }
        view.titles.retain(|&id| title(id));
        // The only title stays the page title while it is in the document and out of SVG. Titles that are all
        // out of it, like those of SVG icons, leave the page without a title.
        let kept = |id: usize| {
          let mut node = id;
          while let Some(parent) = nodes[node].parent {
            if nodes[parent].tag == "svg" {
              return false;
            }
            node = parent;
          }
          node == 0
        };
        if !changed
          && (view.titles.is_empty()
            || nodes.tree() <= since
            || view.titles.len() == 1
              && view.title_node == Some(view.titles[0])
              && kept(view.titles[0])
            || view.title_node.is_none() && !view.titles.iter().any(|&id| kept(id)))
        {
          continue;
        }
        view.title_node = page.doc.title_node();
        view.title_node.map(|node| page.doc.title_text(node))
      };
      if view.title == title {
        continue;
      }
      let text = title.as_deref().unwrap_or("");
      view.title = title.clone();
      if !self.host.borrow().app.rust_main {
        self
          .link
          .event("title", id, Some(text.into()), "omapp:title");
      } else if let (Some(handle), Some(cx)) = (view.handle, cx.as_deref_mut()) {
        cx.update_window(handle, |window, _| window.control().set_title(text));
      }
    }
    Ok(())
  }

  pub(crate) fn drive(runtime: Rc<RefCell<Self>>, cx: &mut App) {
    if runtime.try_borrow_mut().is_err() {
      return;
    }
    crate::engine::idle(false);
    let result = (|| -> Result<Option<u64>> {
      let mut app = runtime.borrow_mut();
      app.host.borrow_mut().sync_theme();
      app.pump(Some(cx), Some(&runtime))?;
      if app.quit {
        return Ok(None);
      }
      let store = app.host.borrow().store.clone();
      let resized = std::mem::take(&mut store.borrow_mut().resized);
      for (id, deferred) in resized {
        let Some([width, height]) = store.borrow().viewports.get(&id).copied() else {
          continue;
        };
        let zoom = app
          .views
          .get(&id)
          .and_then(|view| view.handle)
          .and_then(|handle| cx.update_window(handle, |window, _| window.zoom()))
          .unwrap_or(1.);
        let size =
          serde_json::json!({"width": (width * zoom).round(), "height": (height * zoom).round()});
        app.link.event("resize", id, Some(size), "omapp:resize");
        if deferred
          && let Some(renderer) = app.views.get(&id).and_then(|v| v.renderer.as_ref())
          && let Err(error) = view::scripted(cx, None, || {
            renderer.call_logged(
              "__omappDispatch",
              &["\"window:resize\"", "[0]"],
              "omapp:resize",
            )
          })
        {
          eprintln!("omapp: {error}");
        }
      }
      let changed = std::mem::take(&mut app.host.borrow_mut().window_changes);
      for id in changed {
        let Some((focused, state)) =
          app
            .views
            .get(&id)
            .and_then(|view| view.handle)
            .and_then(|handle| {
              cx.update_window(handle, |window, _| {
                (window.is_active(), window.window_state())
              })
            })
        else {
          continue;
        };
        let Some(view) = app.views.get_mut(&id) else {
          continue;
        };
        let fullscreen = state.fullscreen;
        let emulate = crate::native::devtools::emulate_focus();
        let focused = focused || emulate;
        let hidden = (state.minimized || !state.visible || state.occluded) && !emulate;
        if view.hidden != hidden
          && let Some(renderer) = &view.renderer
        {
          view.hidden = hidden;
          if let Err(error) = view::scripted(cx, None, || {
            renderer.call_logged(
              "__omappDispatch",
              &[
                "\"window:visibility\"",
                "[]",
                &format!("{{\"hidden\":{hidden}}}"),
              ],
              "omapp:visibility",
            )
          }) {
            eprintln!("omapp: {error}");
          }
        }
        if view.focused != focused
          && let Some(renderer) = &view.renderer
        {
          view.focused = focused;
          let name = if focused {
            "\"window:focus\""
          } else {
            "\"window:blur\""
          };
          if let Err(error) = view::scripted(cx, None, || {
            renderer.call_logged("__omappDispatch", &[name, "[]"], "omapp:focus")
          }) {
            eprintln!("omapp: {error}");
          }
        }
        match &mut view.fullscreen {
          HtmlFullscreen::On { seen, .. } if fullscreen => *seen = true,
          HtmlFullscreen::On { seen: true, .. } => {
            view.fullscreen = HtmlFullscreen::Off;
            if let Some(renderer) = &view.renderer
              && let Err(error) = view::scripted(cx, None, || {
                renderer.call_logged(
                  "__omappDispatch",
                  &["\"fullscreen:exit\"", "[]"],
                  "omapp:fullscreen",
                )
              })
            {
              eprintln!("omapp: {error}");
            }
            app.link.event(
              "html-full-screen",
              id,
              Some(false.into()),
              "omapp:fullscreen",
            );
          }
          _ => {}
        }
      }
      let mut delay = i64::MAX;
      for engine in app.views.values().flat_map(View::engines) {
        let next = match view::scripted(cx, None, || engine.tick()) {
          Ok(next) => next,
          Err(error) => {
            eprintln!("omapp: page script: {error:#}");
            continue;
          }
        };
        if next >= 0 {
          delay = delay.min(next);
        }
      }
      let start = Instant::now();
      loop {
        app.pump(Some(cx), Some(&runtime))?;
        if app.quit {
          return Ok(None);
        }
        if !app.queue.pending() || start.elapsed() >= Duration::from_millis(4) {
          break;
        }
      }
      if std::mem::take(&mut app.host.borrow_mut().theme_changed) {
        delay = delay.min(0);
        for view in app.views.values() {
          if let Some(renderer) = &view.renderer
            && let Err(error) = view::scripted(cx, None, || {
              renderer.call_logged("__omappMediaChanged", &[], "omapp:theme")
            })
          {
            eprintln!("omapp: page script: {error:#}");
          }
        }
      }
      let mcp = crate::native::devtools::enabled();
      // Page scripts that the tools run can force a layout, like other page tasks.
      let raw: *mut App = cx;
      // SAFETY: a forced layout uses `cx` only inside a script call, while `poll` waits for it.
      if mcp
        && view::scripted(unsafe { &mut *raw }, None, || {
          mcp::poll(&app, unsafe { &mut *raw })
        })
      {
        delay = delay.min(0);
      }
      app.pump(Some(cx), Some(&runtime))?;
      if app.quit {
        return Ok(None);
      }
      for view in app.views.values() {
        if let Some(data) = view.data.upgrade() {
          let frames = data.frames.borrow();
          let events = frames
            .iter()
            .flat_map(|(&node, frame)| {
              frame
                .browser
                .iter()
                .flat_map(crate::webview::Browser::poll)
                .map(move |event| (node, event))
            })
            .collect::<Vec<_>>();
          drop(frames);
          for (node, event) in events {
            if let Some(renderer) = &view.renderer
              && let Err(error) = view::scripted(cx, None, || {
                renderer.call_logged(
                  "__omappFrameEvent",
                  &[&node.to_string(), &event.to_string()],
                  "omapp:iframe",
                )
              })
            {
              eprintln!("omapp: page script: {error:#}");
            }
          }
          // Process native control events before the next frame acknowledges them, or stale page
          // values can undo edits.
          let controls = crate::render::paint::native::events(&data);
          for (node, event) in &controls {
            let value = serde_json::to_string(&event.value).unwrap_or_default();
            if let Some(renderer) = &view.renderer
              && let Err(error) = view::scripted(cx, None, || {
                renderer.call_logged(
                  "__omappNativeControl",
                  &[
                    &node.to_string(),
                    &value,
                    &event.done.to_string(),
                    &event.focus.to_string(),
                  ],
                  "omapp:control",
                )
              })
            {
              eprintln!("omapp: page script: {error:#}");
            }
          }
          if !controls.is_empty()
            && let Some(handle) = view.handle
          {
            cx.refresh_window(handle);
          }
        }
      }
      app.titles(Some(cx))?;
      let host = app.host.borrow();
      if app.queue.pending()
        || !host.store.borrow().resized.is_empty()
        || !host.window_changes.is_empty()
      {
        delay = delay.min(0);
      }
      drop(host);
      // IPC, microtasks and the scripts above can add timers after an engine's tick, so read all delays again.
      for engine in app.views.values().flat_map(View::engines) {
        if let Ok(next) = engine
          .call("__omappDelay", &[])
          .map(|next| next.parse::<f64>().unwrap_or(-1.))
          && next >= 0.
        {
          delay = delay.min(next.ceil() as i64);
        }
      }
      for (&id, view) in &app.views {
        let (dirty, frame) = {
          let mut store = store.borrow_mut();
          if let Some(page) = store.pages.get_mut(&id) {
            page.dirty |= page.state.fonts.downloaded()
              | (page.state.media.redecoded).swap(false, std::sync::atomic::Ordering::Acquire);
          }
          (
            store.pages.get(&id).is_some_and(|p| p.dirty)
              || store.graphics.get(&id).is_some_and(|gpu| gpu.presented()),
            store.page_state(id).is_some_and(|dom| dom.frame_requested),
          )
        };
        if frame
          && let (Some(handle), Some(input)) = (view.handle, view.input.upgrade())
          && cx
            .update_window(handle, |window, _| {
              view::queue_animation_frame(input, window)
            })
            .is_some()
          && let Some(dom) = store.borrow_mut().page_state_mut(id)
        {
          dom.frame_requested = false;
        }
        if dirty && let Some(handle) = view.handle {
          cx.refresh_window(handle);
        }
      }
      Ok(if delay == i64::MAX {
        None
      } else {
        Some(delay.clamp(0, 1 << 31) as u64)
      })
    })();
    if runtime.try_borrow().is_ok_and(|app| app.ended) {
      cx.defer(|cx| {
        PAGE_SIDE.with(|side| side.take());
        cx.end_thread();
      });
    }
    let (api, shrinking) = {
      let app = runtime.borrow();
      (app.api.clone(), app.shrinking.clone())
    };
    if let Some(at) = api.shrink_at()
      && shrinking.get().is_none_or(|armed| at < armed)
    {
      shrink_when_quiet(runtime.clone(), cx, at, None);
    }
    let waits = !matches!(result, Ok(Some(0)) | Err(_));
    match result {
      Ok(Some(delay)) => {
        let wait = Duration::from_millis(delay);
        let at = Instant::now() + wait;
        let mut app = runtime.borrow_mut();
        // A replaced timer stays registered until it fires, so keep the armed one unless the new deadline is earlier.
        if app.wake.as_ref().is_none_or(|(armed, _)| {
          *armed <= Instant::now() || at + Duration::from_micros(500) < *armed
        }) {
          let wake = runtime.clone();
          let task = cx.timer(wait, move |cx| {
            if let Ok(mut app) = wake.try_borrow_mut() {
              app.wake = None;
            }
            Self::drive(wake, cx)
          });
          app.wake = Some((at, task));
        }
      }
      Ok(None) => runtime.borrow_mut().wake = None,
      Err(error) => {
        eprintln!("omapp: {error:#}");
        runtime.borrow_mut().fail();
      }
    }
    // A wait comes now. A collection before it must not delay a frame that is scheduled.
    if waits {
      let handles: Vec<_> = (runtime.borrow().views.values())
        .filter_map(|view| view.handle)
        .collect();
      if (handles.into_iter())
        .all(|handle| cx.update_window(handle, |window, _| window.wants_frame()) == Some(false))
      {
        Self::slack(&runtime);
      }
    }
    crate::engine::idle(true);
  }

  // Lets the engine collect if no frame, input or task waits for this thread.
  pub(crate) fn slack(runtime: &Rc<RefCell<Self>>) {
    if renderer::work_waiting() {
      return;
    }
    let Ok(api) = runtime.try_borrow().map(|app| app.api.clone()) else {
      return;
    };
    api.slack();
  }

  fn fail(&mut self) {
    self.quit = true;
    self.link.fail();
  }

  pub fn check(mut self) -> Result<i32> {
    let main = self.main.clone().context("Missing the main side")?;
    main.ready(|| {})?;
    self.pump(None, None)?;
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
      main.tick()?;
      for engine in self.views.values().flat_map(View::engines) {
        engine.tick_all()?;
      }
      self.pump(None, None)?;
      let mut pending = main.pending()?;
      for engine in self.views.values().flat_map(View::engines) {
        pending |= engine.call_logged("__omappPending", &[], "omapp:startup")? == "true";
      }
      pending |= self.queue.pending() || self.link.main_pending();
      if !pending || self.quit {
        break;
      }
      ensure!(
        std::time::Instant::now() < deadline,
        "Async startup did not finish within 30 seconds"
      );
      std::thread::sleep(Duration::from_millis(1));
    }
    for view in self.views.values() {
      if let Some(engine) = &view.renderer {
        ensure!(
          engine.eval(
            "typeof process + ':' + typeof __omappNative",
            "omapp:isolation"
          )? == "undefined:undefined",
          "Renderer isolation failed"
        );
      }
    }
    println!("omapp: checked {} window(s)", self.views.len());
    Ok(self.link.exit_code())
  }

  pub fn run(self, perf_hub: bool, mcp: Option<u16>) -> Result<i32> {
    ensure!(
      (!perf_hub && mcp.is_none()) || !self.host.borrow().app.production,
      "Developer tools require development mode"
    );
    let Self {
      api,
      host,
      main,
      link,
      template,
      ..
    } = self;
    drop((api, host));
    let main = main.context("Missing the main side")?;
    crate::webview::on_main_thread(|task| renderer::sync_main(task), renderer::post_main);
    if perf_hub {
      crate::render::Hud::enable()?;
    }
    if let Some(port) = mcp {
      mcp::start(port, link.clone())?;
    }
    {
      let (template, link) = (template.clone(), link.clone());
      main.thread_per_window(Box::new(move |id, queue| {
        let (template, link) = (template.clone(), link.clone());
        renderer::spawn(move |cx| Self::start(template, link, queue, Some(id), cx));
      }));
    }
    // WebKitGTK can only embed in X11 windows.
    #[cfg(target_os = "linux")]
    renderer::PREFER_X11.store(template.app.webview, Ordering::Relaxed);
    let exit = link.clone();
    renderer::run(move || {
      let pending = Arc::new(AtomicBool::new(false));
      link.set_wake_main(move || {
        if !pending.swap(true, Ordering::AcqRel) {
          let pending = pending.clone();
          renderer::post_main(Box::new(move || {
            pending.store(false, Ordering::Release);
            main::drive_main();
          }));
        }
      });
      let events = main.clone();
      renderer::native::on_window_event(move |window, event| {
        events.window_event(window, event);
      });
      let frames = main.clone();
      renderer::native::on_will_change(move |window, kind, bounds| {
        frames
          .page(window)
          .is_some_and(|id| frames.will_change(id, kind, bounds))
      });
      let keys = main.clone();
      renderer::native::on_key(move |window, input, composing| {
        keys
          .page(window)
          .is_some_and(|id| keys.before_input(id, input, composing))
      });
      #[cfg(target_os = "macos")]
      renderer::native::on_dock_menu(crate::native::dock_menu);
      let reopen = main.clone();
      renderer::native::on_reopen(move |visible| {
        reopen.event("activate", visible.into(), "omapp:activate");
        reopen.drive();
      });
      let (terminate, stop) = (main.clone(), link.clone());
      renderer::native::on_should_quit(move || {
        let quit = terminate.should_quit();
        if quit {
          stop.stop_pages();
        }
        quit
      });
      let relaunch = main.clone();
      let exit = link.clone();
      renderer::native::on_quit(move || {
        crate::webview::flush();
        crate::web::storage::settle();
        relaunch.relaunch();
        // AppKit exits with 0 after this hook, so a failure code must exit here.
        if exit.exit_code() != 0 {
          self::exit(exit.exit_code());
        }
      });
      crate::host::context::BEFORE_EXIT.set(Some(renderer::before_exit));
      crate::native::observe();
      #[cfg(target_os = "macos")]
      accessibility::observe(&main);
      let opened = main.clone();
      if let Err(error) = main.ready(|| {
        renderer::native::on_open_urls(move |list| {
          for url in list {
            let (name, data) = match url::Url::parse(&url)
              .ok()
              .filter(|url| url.scheme() == "file")
              .and_then(|url| url.to_file_path().ok())
            {
              Some(path) => ("open-file", serde_json::json!(path)),
              None => ("open-url", serde_json::json!(url)),
            };
            opened.event(name, data, "omapp:open");
          }
          opened.drive();
        })
      }) {
        eprintln!("omapp: {error}");
        link.fail();
      }
      renderer::trace("ready");
      main.drive();
      let first = main.first_window();
      // The first main menu costs AppKit 20-30 ms, so the default menu waits for the first frame.
      match first {
        Some(id) => link.page(ToPage::Window(
          id,
          serde_json::json!({"op":"window","args":["menuAfterFrame",id]}),
        )),
        None => link.call("__omappInitMenu", Vec::new(), "omapp:menu"),
      }
      renderer::activate(true);
      std::mem::forget(main);
    });
    Ok(exit.exit_code())
  }

  fn start(
    template: Arc<Template>,
    link: Link,
    queue: Arc<PageQueue>,
    owner: Option<u64>,
    cx: &mut App,
  ) {
    renderer::trace("render thread");
    let api = match LightJs::load() {
      Ok(api) => api,
      Err(error) => {
        eprintln!("omapp: {error:#}");
        link.fail();
        return;
      }
    };
    let waker = cx.waker();
    queue.set_wake(move || waker.wake());
    let page = queue.clone();
    crate::engine::Waker::install(move || page.wake());
    crate::host::context::NATIVE.set(Some(|op, args| {
      renderer::sync_main(|| crate::native::native_call(op, args))
    }));
    crate::host::context::REFLOW.set(Some(view::reflow));
    crate::host::context::CLIPBOARD.set(Some(view::clipboard));
    crate::native::devtools::install(owner.unwrap_or(0));
    let runtime = Rc::new(RefCell::new(Self {
      api,
      host: Rc::new(RefCell::new(template.host(&link))),
      main: None,
      link,
      queue,
      views: HashMap::new(),
      files: template.files.clone(),
      template,
      owner,
      ended: false,
      quit: false,
      wake: None,
      scheduled: false,
      shrinking: Rc::default(),
    }));
    let woken = Rc::downgrade(&runtime);
    cx.on_wake(move |cx| {
      if let Some(runtime) = woken.upgrade() {
        Self::drive(runtime, cx);
      }
    });
    PAGE_SIDE.with(|side| side.replace(Some(runtime.clone())));
    Self::drive(runtime, cx);
  }
}

fn scripted<R>(cx: Option<&mut App>, f: impl FnOnce() -> R) -> R {
  match cx {
    Some(cx) => view::scripted(cx, None, f),
    None => f(),
  }
}

// `before` is the frame count 1 s before the deadline.
fn shrink_when_quiet(
  runtime: Rc<RefCell<Desktop>>,
  cx: &mut App,
  at: Instant,
  before: Option<u64>,
) {
  let (api, shrinking) = {
    let app = runtime.borrow();
    (app.api.clone(), app.shrinking.clone())
  };
  let frames = |runtime: &Rc<RefCell<Desktop>>, cx: &mut App| -> u64 {
    let Ok(app) = runtime.try_borrow() else {
      return 0;
    };
    app
      .views
      .values()
      .filter_map(|view| view.handle)
      .filter_map(|handle| cx.update_window(handle, |window, _| window.frames_drawn()))
      .sum()
  };
  shrinking.set(Some(at));
  let delay = match before {
    Some(_) => Duration::from_secs(1),
    None => (at.checked_sub(Duration::from_secs(1)).unwrap_or(at))
      .saturating_duration_since(Instant::now()),
  };
  cx.timer(delay, move |cx| {
    if shrinking.get() != Some(at) {
      return;
    }
    let Some(before) = before else {
      let before = frames(&runtime, cx);
      return shrink_when_quiet(runtime, cx, at, Some(before));
    };
    shrinking.set(None);
    // Defer GC during animation: it blocks rendering. Allow caret-only frames so focused fields cannot
    // prevent GC.
    if frames(&runtime, cx).saturating_sub(before) > 4 {
      // Measure the burst even when the frame rate prevents a collection.
      api.sample_shrink(Instant::now());
      return shrink_when_quiet(runtime, cx, Instant::now(), None);
    }
    // Keep frequently used input and rendering code linked between interactions.
    if !api.shrink_if_due() {
      if let Some(next) = api.shrink_at() {
        shrink_when_quiet(runtime, cx, next, None);
      }
      return;
    }
    if let Ok(app) = runtime.try_borrow() {
      for view in app.views.values() {
        if let Some(page) = &view.renderer {
          let _ = page.call_logged("__omappDomSweep", &["true"], "omapp:trim");
        }
      }
      let host = app.host.borrow();
      for page in host.store.borrow_mut().pages.values_mut() {
        if page.state.trim(&mut page.doc) {
          page.dirty = true;
        }
      }
      #[cfg(target_os = "macos")]
      crate::native::malloc::flush();
      // mimalloc purges only as it allocates, so an idle app would keep its freed pages.
      #[cfg(target_os = "linux")]
      {
        unsafe extern "C" {
          fn mi_collect(force: bool);
        }
        // SAFETY: it only returns free memory of the allocator.
        unsafe { mi_collect(true) };
      }
    }
    Desktop::drive(runtime, cx);
    cx.timer(Duration::from_secs(1), |_| {
      std::thread::spawn(|| {
        #[cfg(target_os = "macos")]
        {
          unsafe extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
          }
          // SAFETY: a null zone means all zones, and a goal of 0 means as much as possible.
          unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
        }
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        // SAFETY: it only returns free heap memory.
        unsafe {
          libc::malloc_trim(0);
        }
      });
    })
    .detach();
  })
  .detach();
}

pub(super) type Frame = ([u32; 2], Vec<u8>);

// Draws a snapshot of each web view of the page below the captured `frame`, which has holes for them, as the window
// shows them. `scale` is device pixels per point. Without views it gives the frame back; with views, `done` gets it
// later on the main thread. On other systems the snapshots are empty.
pub(super) fn with_views(
  data: Option<&crate::render::ViewState>,
  scale: f64,
  frame: Result<Frame>,
  done: impl FnOnce(Result<Frame>) + Send + 'static,
) -> Option<Result<Frame>> {
  let frames = data.map(|data| data.frames.borrow());
  #[cfg(target_os = "macos")]
  let shown: Vec<_> = data
    .iter()
    .flat_map(|data| data.holes.borrow().1.clone())
    .filter(|(_, hole)| hole.clip.is_some())
    .filter_map(|(id, hole)| {
      let frame = frames.as_ref()?.get(&id)?;
      Some((hole.bounds, frame.native.place.clone()))
    })
    .collect();
  #[cfg(not(target_os = "macos"))]
  let shown: Vec<_> = (frames.iter().flat_map(|frames| frames.values()))
    .filter(|frame| frame.shown && frame.bounds.iter().all(|value| value.is_finite()))
    .filter_map(|frame| Some((frame.bounds, frame.browser.as_ref()?)))
    .collect();
  let frame = match frame {
    Ok(frame) if !shown.is_empty() => frame,
    frame => return Some(frame),
  };
  // The number of missing snapshots, the frame, and the place in the order and the bounds of each snapshot.
  type Pending<D> = (usize, Frame, Vec<(usize, [f64; 4], Frame)>, Option<D>);
  let pending = Arc::new(std::sync::Mutex::new((
    shown.len(),
    frame,
    Vec::new(),
    Some(done),
  )));
  for (at, (bounds, view)) in shown.into_iter().enumerate() {
    let (pending, bounds) = (pending.clone(), bounds.map(|value| value * scale));
    view.snapshot(move |shot| {
      let mut state = pending
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
      let state: &mut Pending<_> = &mut state;
      state.0 -= 1;
      state.2.extend(shot.map(|shot| (at, bounds, shot)));
      if state.0 > 0 {
        return;
      }
      state.2.sort_by_key(|(at, ..)| std::cmp::Reverse(*at));
      let (([width, height], pixels), shots) =
        (std::mem::take(&mut state.1), std::mem::take(&mut state.2));
      let Some(done) = state.3.take() else {
        return;
      };
      use tiny_skia as skia;
      let mut image = skia::IntSize::from_wh(width, height)
        .and_then(|size| skia::Pixmap::from_vec(pixels, size))
        .context("Invalid frame");
      if let Ok(image) = &mut image {
        for (_, [x, y, w, h], ([shot_width, shot_height], pixels)) in shots {
          let Some(shot) = skia::IntSize::from_wh(shot_width, shot_height)
            .and_then(|size| skia::Pixmap::from_vec(pixels, size))
          else {
            continue;
          };
          let place = skia::Transform::from_row(
            (w / f64::from(shot_width)) as f32,
            0.,
            0.,
            (h / f64::from(shot_height)) as f32,
            x as f32,
            y as f32,
          );
          let paint = skia::PixmapPaint {
            quality: skia::FilterQuality::Bilinear,
            blend_mode: skia::BlendMode::DestinationOver,
            ..Default::default()
          };
          image.draw_pixmap(0, 0, shot.as_ref(), &paint, place, None);
        }
      }
      done(image.map(|image| ([width, height], image.take())));
    });
  }
  None
}

fn png(
  ([width, height], pixels): ([u32; 2], Vec<u8>),
  scale: f32,
  rect: &serde_json::Value,
  css: bool,
) -> Result<([u32; 2], Vec<u8>)> {
  use tiny_skia as skia;
  let mut image = skia::IntSize::from_wh(width, height)
    .and_then(|size| skia::Pixmap::from_vec(pixels, size))
    .context("Invalid frame")?;
  if rect.is_object() {
    let value = |key: &str| rect[key].as_f64().unwrap_or(0.) as f32 * scale;
    let edge = |at: f32, size: u32| (at.round().max(0.) as u32).min(size) as i32;
    let (x, y) = (value("x"), value("y"));
    image = skia::IntRect::from_ltrb(
      edge(x, width),
      edge(y, height),
      edge(x + value("width"), width),
      edge(y + value("height"), height),
    )
    .and_then(|rect| image.clone_rect(rect))
    .context("Empty capture area")?;
  }
  if css && scale > 1. {
    let size = |value: u32| ((value as f32 / scale).round() as u32).max(1);
    let mut scaled =
      skia::Pixmap::new(size(image.width()), size(image.height())).context("Invalid frame")?;
    scaled.draw_pixmap(
      0,
      0,
      image.as_ref(),
      &skia::PixmapPaint {
        quality: skia::FilterQuality::Bicubic,
        ..Default::default()
      },
      skia::Transform::from_scale(
        scaled.width() as f32 / image.width() as f32,
        scaled.height() as f32 / image.height() as f32,
      ),
      None,
    );
    image = scaled;
  }
  Ok((
    [image.width(), image.height()],
    crate::render::raster::image::encode(&image, "image/png", 0.)?.0,
  ))
}
