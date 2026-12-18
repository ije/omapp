use super::super::Frame;
use super::Cx;
use crate::css::properties::{Prop, Style};
use crate::render::effects;
use crate::style::ComputedStyles;
use std::rc::Rc;

// Each shown `<iframe>` has a system web view, which loads its source and hides with its opacity.
pub(super) fn sync(
  cx: &Cx,
  tree: &crate::dom::Tree,
  iframes: &[usize],
  styles: &ComputedStyles,
  paint: &[(usize, Rc<Style>)],
  window: &mut renderer::Window,
) {
  let frame_nodes = || iframes.iter().copied().filter(|&id| cx.visible[id]);
  let mut frames = cx.view.frames.borrow_mut();
  // As in Chrome, a hidden iframe, like one under `display: none`, keeps its document while it is in the document.
  frames.retain(|&id, frame| {
    if frame_nodes().any(|node| node == id) {
      return true;
    }
    let kept = (cx.doc.nodes.get(id)).is_some_and(|node| node.tag == "iframe")
      && tree.reaches(cx.doc, id, 0);
    if kept && frame.shown {
      frame.shown = false;
      let _ = frame.browser.command("visible", &serde_json::json!(false));
    }
    kept
  });
  for node in frame_nodes() {
    let (attrs, revision) = (&cx.doc.nodes[node].attrs, cx.doc.nodes.revision(node));
    let frame = match frames.entry(node) {
      std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
      std::collections::hash_map::Entry::Vacant(entry) => {
        if cx.view.failed_frames.borrow().get(&node) == Some(&revision) {
          continue;
        }
        let scripts = attrs
          .get("sandbox")
          .is_none_or(|s| s.split_whitespace().any(|s| s == "allow-scripts"));
        #[allow(unused_mut)]
        let mut options = serde_json::json!({"javascript": scripts});
        // Without a name each iframe gets its own temporary store and network process there. One name gives the
        // iframes of the app one temporary store, so frames of one origin share their cookies.
        #[cfg(not(target_os = "macos"))]
        {
          options["partition"] = "iframes".into();
        }
        match crate::webview::Browser::new(window, window.scale_factor() as f64, &options) {
          Ok(browser) => {
            let mut framed = crate::desktop::FRAMED
              .lock()
              .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !framed.contains(&cx.view.id) {
              framed.push(cx.view.id);
            }
            entry.insert(Frame {
              browser,
              loaded: String::new(),
              bounds: [f64::NAN; 4],
              scale: 0.,
              revision: 0,
              shown: true,
            })
          }
          Err(error) => {
            // The same error for each iframe of a page is noise.
            if cx.view.failed_frames.borrow().is_empty() {
              eprintln!("omapp: iframe: {error}");
            }
            cx.view.failed_frames.borrow_mut().insert(node, revision);
            continue;
          }
        }
      }
    };
    let mut shown = styles.values[node]
      .get(Prop::VISIBILITY)
      .is_none_or(|value| value == "visible");
    let mut current = Some(node);
    while let Some(id) = current
      && shown
    {
      let style = paint
        .binary_search_by_key(&id, |(id, _)| *id)
        .ok()
        .map_or(&styles.values[id], |at| &paint[at].1);
      shown = effects::opacity(style) > 0.;
      current = cx.doc.nodes[id].parent;
    }
    if frame.shown != shown {
      frame.shown = shown;
      let _ = frame.browser.command("visible", &serde_json::json!(shown));
    }
    if frame.revision == revision {
      continue;
    }
    frame.revision = revision;
    let html = attrs.get("srcdoc");
    let url = attrs.get("src").map_or("about:blank", String::as_str);
    let source = html.map_or(url, String::as_str);
    if source != frame.loaded {
      let result = match html {
        Some(html) => frame.browser.load_html(html, "about:blank"),
        None => frame.browser.load_url(url),
      };
      if let Err(error) = result {
        eprintln!("omapp: iframe: {error}");
      }
      frame.loaded = source.to_owned();
    }
  }
}
