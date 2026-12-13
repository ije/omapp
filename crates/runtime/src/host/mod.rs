pub mod context;
pub(crate) mod link;
mod ops;
pub(crate) mod window;
pub(crate) mod worker;

use crate::dom::Document;
use crate::render::{Page, Store};
use anyhow::{Context, Result};
use link::Target;
use serde_json::{Value, json};
use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc};

pub(crate) const WORKER_PAGE: u64 = 0;

#[derive(Default)]
pub struct Host {
  pub(crate) link: Option<link::Link>,
  pub app: Rc<crate::bundle::AppInfo>,
  pub paths: HashMap<String, PathBuf>,
  pub relaunch: Option<Vec<String>>,
  pub argv: Option<Vec<String>>,
  pub commands: Vec<Value>,
  pub store: Rc<RefCell<Store>>,
  pub bridge: HashMap<u64, HashMap<String, crate::jsc::payload::Payload>>,
  pub dropped: HashMap<u64, Vec<String>>,
  pub browsers: crate::native::browser::State,
  pub logs: std::collections::VecDeque<Value>,
  pub window_changes: Vec<u64>,
  pub theme: u32,
  pub theme_changed: bool,
  // The windows whose `webContents` has a `will-navigate` listener.
  pub navigating: std::collections::HashSet<u64>,
}

impl Host {
  pub fn new(app: crate::bundle::AppInfo) -> Self {
    let host = Self {
      app: Rc::new(app),
      ..Self::default()
    };
    host.store.borrow_mut().app = host.app.clone();
    host
  }

  // The host and its views share one app, so it changes only through here.
  pub fn update_app<R>(&mut self, f: impl FnOnce(&mut crate::bundle::AppInfo) -> R) -> R {
    let mut store = self.store.borrow_mut();
    store.app = Rc::default();
    let result = f(Rc::make_mut(&mut self.app));
    store.app = self.app.clone();
    result
  }

  pub(crate) fn command(&mut self, target: Target, command: Value) {
    use link::{ToMain, ToPage};
    let Some(link) = &self.link else {
      return self.commands.push(command);
    };
    match target {
      Target::Main => link.main(ToMain::Native(command)),
      Target::All => link.page(ToPage::All(command)),
      Target::Window(id) if command["args"][0] == "create" => link.create_window(id, command),
      // A capture draws after the window changes before it. Main sends it on after those that still wait.
      Target::Window(id) if command["args"][0] == "capture" && link.native_pending(id) => {
        link.main(ToMain::Native(command))
      }
      Target::Window(id) => link.page(ToPage::Window(id, command)),
    }
  }

  // The URL of the page in window `id`.
  pub(crate) fn page_url(&self, id: u64) -> Option<url::Url> {
    self.store.borrow().page_state(id)?.base.clone()
  }

  // The nodes of each page: in its tree, arena slots and the free ones among them, with `maps`, the sizes of the
  // collections with node keys.
  pub(crate) fn memory(&self, maps: bool) -> serde_json::Map<String, Value> {
    (self.store.borrow().pages.iter())
      .map(|(id, page)| {
        let (mut attached, mut pending) = (0, vec![0]);
        while let Some(node) = pending.pop() {
          attached += 1;
          pending.extend(&page.doc.nodes[node].children);
          pending.extend(page.state.tree.shadows.get(&node));
        }
        let free = page.state.tree.free_count();
        let mut nodes = json!({"attached": attached, "slots": page.doc.nodes.len(), "free": free});
        if maps {
          nodes["maps"] = page.state.sizes(&page.doc).into();
        }
        (id.to_string(), nodes)
      })
      .collect()
  }

  // Puts a new page in window `id`, without the resources of the old one.
  pub(crate) fn load_page(&mut self, id: u64, doc: Document) {
    self.forget_page(id);
    self.store.borrow_mut().pages.insert(
      id,
      Page {
        doc,
        dirty: true,
        ..Default::default()
      },
    );
  }

  pub(crate) fn close_page(&mut self, id: u64) {
    self.forget_page(id);
    crate::css::sheet::parser::DROPPED
      .with_borrow_mut(|dropped| dropped.retain(|(page, _)| *page != id));
    let mut store = self.store.borrow_mut();
    store.pages.remove(&id);
    store.closed = Default::default();
    store.viewports.remove(&id);
    store.backgrounds.remove(&id);
  }

  fn forget_page(&mut self, id: u64) {
    let mut store = self.store.borrow_mut();
    store.graphics.remove(&id);
    store.players.remove(&id);
    drop(store);
    self.bridge.remove(&id);
    self.dropped.remove(&id);
  }

  pub(crate) fn set_background(&mut self, id: u64, color: (u32, u8)) {
    let mut store = self.store.borrow_mut();
    store.backgrounds.insert(id, color);
    if let Some(page) = store.pages.get_mut(&id) {
      page.dirty = true;
    }
  }

  pub(crate) fn log(&mut self, entry: Value) {
    // At once, so the tools read a log of a script before the reply of the script.
    crate::native::devtools::logs(std::slice::from_ref(&entry));
    if self.logs.len() == 500 {
      self.logs.pop_front();
    }
    self.logs.push_back(entry);
  }

  pub(crate) fn sync_theme(&mut self) {
    let theme = crate::native::theme_state();
    if self.theme == theme {
      return;
    }
    self.theme = theme;
    self.theme_changed = true;
    for page in self.store.borrow_mut().pages.values_mut() {
      page.dirty = true;
      page.state.styles.invalidate();
    }
  }

  // Only dom.batch and dom.html can change page trees: dom/host.js mirrors them for reads.
  pub(crate) fn batch(&mut self, id: u64, codes: &[u8], text: &str) -> Result<Value> {
    let mut store = self.store.try_borrow_mut().context("Host is busy")?;
    let page = store.pages.get_mut(&id).context("Window is closed")?;
    let (changed, errors) = page.state.batch(&mut page.doc, codes, text);
    page.dirty |= changed;
    Ok(if errors.is_empty() {
      Value::Null
    } else {
      json!(errors)
    })
  }
}
