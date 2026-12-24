use super::super::Frame;
use super::Cx;
#[cfg(not(target_os = "macos"))]
use crate::css::properties::Prop;
use crate::css::properties::Style;
#[cfg(not(target_os = "macos"))]
use crate::render::effects;
use crate::style::ComputedStyles;
use std::rc::Rc;

/// The web view of a frame below the page.
#[cfg(target_os = "macos")]
pub(crate) struct Native {
  pub(crate) place: crate::webview::Place,
  // The browser of a `<webview>`.
  guest: Option<u64>,
  shows: Option<crate::webview::Shows>,
  hole: Option<renderer::Hole>,
}

#[cfg(target_os = "macos")]
impl crate::render::ViewState {
  /// Moves the web views to the holes of the last paint.
  pub(crate) fn place_frames(&self, window: &renderer::Window) {
    use crate::webview::Shows;
    let mut frames = self.frames.borrow_mut();
    let paint = window.paints();
    if self.placed.replace(paint) == paint || frames.is_empty() {
      return;
    }
    let mut holes = self.holes.borrow_mut();
    if holes.0 != paint {
      *holes = (paint, Vec::new());
    }
    for (id, frame) in frames.iter_mut() {
      let (native, shown) = (&mut frame.native, frame.shown);
      let hole = (holes.1.iter()).find_map(|(node, hole)| (node == id).then_some(*hole));
      if let Some(hole) = hole.filter(|_| hole != native.hole) {
        native
          .place
          .set(hole.bounds, hole.clip.unwrap_or((hole.bounds, 0.)));
        native.hole = Some(hole);
      }
      // As in Chrome, a page that nothing shows goes on while its frame has a box.
      let shows = match hole.and_then(|hole| hole.clip) {
        Some(_) => Shows::View,
        None if shown => Shows::Clear,
        None => Shows::Nothing,
      };
      if native.shows != Some(shows) {
        native.place.show(shows);
        native.shows = Some(shows);
      }
    }
    let order = (holes.1.iter()).filter(|(_, hole)| hole.clip.is_some());
    if !order.clone().map(|(id, _)| id).eq(&*self.stacked.borrow()) {
      for frame in order.clone().filter_map(|(id, _)| frames.get(id)) {
        frame.native.place.raise();
      }
      *self.stacked.borrow_mut() = order.map(|(id, _)| *id).collect();
    }
  }
}

// Each `<iframe>` has a system web view, which loads its source. The frame of a `<webview>` shows a view of main.
pub(super) fn sync(
  cx: &Cx,
  tree: &crate::dom::Tree,
  iframes: &[usize],
  #[cfg_attr(target_os = "macos", allow(unused))] styles: &ComputedStyles,
  #[cfg_attr(target_os = "macos", allow(unused))] paint: &[(usize, Rc<Style>)],
  guests: &rustc_hash::FxHashMap<usize, u64>,
  window: &mut renderer::Window,
) {
  let frame_nodes = || iframes.iter().copied().filter(|&id| cx.visible[id]);
  let mut frames = cx.view.frames.borrow_mut();
  // As in Chrome, a hidden iframe, like one under `display: none`, keeps its document while it is in the document.
  frames.retain(|&id, frame| {
    #[cfg(target_os = "macos")]
    if frame.native.guest != guests.get(&id).copied() {
      return false;
    }
    if frame_nodes().any(|node| node == id) {
      return true;
    }
    let kept = (cx.doc.nodes.get(id)).is_some_and(|node| node.tag == "iframe")
      && tree.reaches(cx.doc, id, 0);
    if kept && frame.shown {
      frame.shown = false;
      #[cfg(not(target_os = "macos"))]
      if let Some(browser) = &frame.browser {
        let _ = browser.command("visible", &serde_json::json!(false));
      }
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
        if let Some(&guest) = guests.get(&node) {
          #[cfg(target_os = "macos")]
          if let Some(place) = crate::native::browser::place(guest)
            && place.attach(window).is_ok()
          {
            entry.insert(Frame {
              browser: None,
              loaded: String::new(),
              revision: 0,
              shown: true,
              native: Native {
                place,
                guest: Some(guest),
                shows: None,
                hole: None,
              },
            });
          }
          let _ = guest;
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
              #[cfg(target_os = "macos")]
              native: Native {
                place: browser.place(),
                guest: None,
                shows: None,
                hole: None,
              },
              browser: Some(browser),
              loaded: String::new(),
              #[cfg(not(target_os = "macos"))]
              bounds: [f64::NAN; 4],
              #[cfg(not(target_os = "macos"))]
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
    let Some(browser) = &frame.browser else {
      frame.shown = true;
      continue;
    };
    // The hole of the frame shows and hides the view on macOS.
    #[cfg(target_os = "macos")]
    {
      frame.shown = true;
    }
    #[cfg(not(target_os = "macos"))]
    {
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
        let _ = browser.command("visible", &serde_json::json!(shown));
      }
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
        Some(html) => browser.load_html(html, "about:blank"),
        None => browser.load_url(url),
      };
      if let Err(error) = result {
        eprintln!("omapp: iframe: {error}");
      }
      frame.loaded = source.to_owned();
    }
  }
}
