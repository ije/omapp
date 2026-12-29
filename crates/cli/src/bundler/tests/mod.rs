use super::*;
use super::{
  css::{css, urls},
  resolve::PACKAGES,
};

fn linked_css(page: &str) -> String {
  Document::parse(page)
    .nodes
    .iter()
    .find_map(|node| node.attrs.get(omapp_runtime::bundle::LINK_SHEET).cloned())
    .unwrap_or_default()
}

// A build whose app folder is `root`, where Tailwind looks for classes.
fn rooted(root: &Path) -> Rc<Shared> {
  Rc::new(Shared {
    root: root.canonicalize().unwrap(),
    ..Shared::default()
  })
}

mod cache;
mod html_css;
mod modules;
mod resolve;
mod runtime;
mod workers;
