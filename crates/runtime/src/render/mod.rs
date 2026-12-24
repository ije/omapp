pub(crate) mod effects;
pub(crate) mod element;
pub(crate) use element::margin::viewport_overflow;
pub mod fonts;
pub(crate) mod frame;
pub(crate) use frame::anchor::{Anchored, unplaced};
pub(crate) mod hit;
mod hud;
pub(crate) mod inline;
pub mod layout;
pub mod media;
mod page;
pub(crate) mod paint;
pub mod raster;
mod store;
pub(crate) mod transition;

use crate::css::properties::Display;
use crate::style;
pub(crate) use hud::Hud;
pub use page::PageState;
use paint::{background, field, native, terminal, text};
use renderer::{App, Window};
use std::{
  cell::{Cell, RefCell},
  collections::HashMap,
  rc::Rc,
  sync::Arc,
};
pub use store::{Page, Store};

type MaskSources = Vec<(String, background::Source)>;
type Weak<T> = std::sync::Weak<T>;
type SharedMask = (raster::Inputs, [u32; 2]);
type SvgSource = (Weak<renderer::RenderImage>, Option<(Rc<usvg::Tree>, bool)>);

static REVISIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

// A value that takes a new revision at each mutable access, so a reader can skip it while the revision stays. The
// revisions of all values are unique, so a new or swapped value never has the revision of the one it replaced.
pub struct Revised<T> {
  value: T,
  revision: u64,
}

impl<T> Revised<T> {
  pub(crate) fn revision(&self) -> u64 {
    self.revision
  }
}

impl<T: Default> Default for Revised<T> {
  fn default() -> Self {
    Self {
      value: T::default(),
      revision: REVISIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
    }
  }
}

impl<T> std::ops::Deref for Revised<T> {
  type Target = T;
  fn deref(&self) -> &T {
    &self.value
  }
}

impl<T> std::ops::DerefMut for Revised<T> {
  fn deref_mut(&mut self) -> &mut T {
    self.revision = REVISIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    &mut self.value
  }
}

// The window glue of a page view, in the desktop: it runs the page scripts that a frame calls for.
pub(crate) trait Pages {
  fn drive(&self, cx: &mut App);
  // Runs `__omappLayout` at the start of the next frame.
  fn queue_layout(self: Rc<Self>, window: &mut Window);
  fn animation_events(&self, events: Vec<(usize, &'static str, String, f64)>, cx: &mut App);
  fn lint(&self, warnings: Vec<String>);
  // A box that the window draws above the page, like the list of a `<select>`.
  fn popup(self: Rc<Self>) -> Option<renderer::Node>;
}

pub(crate) struct ViewState {
  pub(crate) id: u64,
  pub(crate) runtime: Rc<dyn Pages>,
  pub(crate) store: Rc<RefCell<Store>>,
  images: RefCell<HashMap<usize, Arc<renderer::RenderImage>>>,
  pub(crate) frames: RefCell<HashMap<usize, Frame>>,
  // The iframes that got no web view, with their revision: a retry waits for a change of the node.
  pub(crate) failed_frames: RefCell<HashMap<usize, u64>>,
  // The holes of the frames in paint order, with the number of their paint, and the last paint that placed views.
  #[cfg(target_os = "macos")]
  pub(crate) holes: RefCell<(u32, Vec<(usize, renderer::Hole)>)>,
  #[cfg(target_os = "macos")]
  placed: Cell<u32>,
  // The shown frames from the back to the front.
  #[cfg(target_os = "macos")]
  stacked: RefCell<Vec<usize>>,
  controls: RefCell<native::Controls>,
  ids: RefCell<(u64, Rc<effects::Ids>)>,
  svgs: RefCell<rustc_hash::FxHashMap<usize, element::svg::Svg>>,
  fields: RefCell<rustc_hash::FxHashMap<usize, field::Caret>>,
  decoding: RefCell<HashMap<String, (usize, background::Decoding)>>,
  // The border box place of each element with a `::before` or `::after` box, which `PseudoBox` reads.
  // The second field is the size that prunes the map next.
  pseudo_origins: RefCell<(rustc_hash::FxHashMap<usize, Origin>, usize)>,
  // The animations of image files, which `bitmaps` holds the frames of.
  animations: RefCell<HashMap<String, Rc<raster::image::Animation>>>,
  // The natural sizes of image files that size boxes, like `content: url()`.
  naturals: RefCell<HashMap<String, background::Natural>>,
  // The SVG tree of each undecodable image file, or none for a broken one, while its empty bitmap lives.
  svg_sources: RefCell<HashMap<String, SvgSource>>,
  // The elements that wait for such a file to decode.
  waits: RefCell<Vec<background::Wait>>,
  // The decoded files of each mask, so a new mask size doesn't decode them again.
  mask_sources: RefCell<rustc_hash::FxHashMap<(usize, u8), MaskSources>>,
  // The mask images by their inputs and raster size, which boxes with the same mask share.
  shared_masks: RefCell<rustc_hash::FxHashMap<SharedMask, Weak<renderer::RenderImage>>>,
  moving: Cell<bool>,
  // A script forced this layout.
  reflowing: Cell<bool>,
  // What scripts read of the page after the build of a layout for a script, which a debug build checks.
  #[cfg(debug_assertions)]
  mirrored: RefCell<Option<Vec<String>>>,
  parked: RefCell<Vec<(usize, Clips)>>,
  flat: RefCell<rustc_hash::FxHashSet<usize>>,
  promote: Cell<Option<(std::time::Instant, bool)>>,
  pub(super) composited_transforms: RefCell<rustc_hash::FxHashMap<usize, CompositedTransform>>,
  // The largest scale of each composited transform animation, with the animation state, units and place it is for.
  pub(super) largest_scales: RefCell<rustc_hash::FxHashMap<usize, LargestScale>>,
  reach: RefCell<Vec<[f32; 2]>>,
  reaching: RefCell<Vec<([f32; 2], paint::Reach)>>,
  caret: RefCell<Option<text::Blink>>,
  /// The drawing of each terminal session, kept from frame to frame.
  terminals: RefCell<rustc_hash::FxHashMap<u32, terminal::Drawn>>,
  kept: RefCell<rustc_hash::FxHashMap<usize, element::kept::Kept>>,
  pub(crate) hud: std::cell::OnceCell<Hud>,
  // Text layouts of released hooks that a busy store kept, which the next frame takes out of `text_layouts`.
  unlaid: RefCell<Vec<(usize, layout::TextLayout)>>,
  plans: RefCell<element::plan::Plans>,
  // The cull flags of each style, kept across frames. It holds the styles, so their addresses stay unused.
  flags: RefCell<frame::Flags>,
  repaint: RefCell<rustc_hash::FxHashSet<usize>>,
  // The boxes of `repaint` whose style changed only in `create::recolors`, with their last style.
  recolors: RefCell<rustc_hash::FxHashMap<usize, Rc<crate::css::properties::Style>>>,
  // The new colors of kept boxes, which the window takes after the build.
  recolored: RefCell<Vec<renderer::Recolor>>,
  // The opacity of each box whose layer only fades.
  fades: RefCell<rustc_hash::FxHashMap<usize, Rc<std::cell::Cell<f32>>>>,
  // The composed children lists of the last frame, kept for their memory.
  composed: RefCell<rustc_hash::FxHashMap<usize, Vec<usize>>>,
  built: RefCell<rustc_hash::FxHashSet<usize>>,
  // The boxes that spacers stand for.
  culled: RefCell<rustc_hash::FxHashSet<usize>>,
  // The paths of spacers that the opening size of the window woke, and the frame that woke them. The next frame
  // builds them again, so the boxes become spacers with their sizes at that size.
  recull: RefCell<Vec<(u64, element::Path)>>,
  // The frame that the window draws.
  drawn: Cell<u64>,
  animated: RefCell<Vec<usize>>,
  #[cfg(debug_assertions)]
  around: RefCell<rustc_hash::FxHashSet<usize>>,
  // Retain plans used as pointer keys to prevent address reuse.
  shared: RefCell<rustc_hash::FxHashMap<u64, Vec<element::kept::Shared>>>,
  focused: Cell<Option<usize>>,
  patches: RefCell<rustc_hash::FxHashMap<usize, element::kept::Patch>>,
  // How each absolutely positioned box was last built, to build it again in place.
  outs: RefCell<rustc_hash::FxHashSet<usize>>,
  epoch: Cell<(u64, bool)>,
  // The number of the last build, and of the last build after which any node could have changed.
  pass: Cell<(u64, u64)>,
  // The number of the last build after which each node, or a node in it, changed.
  touched: RefCell<Vec<u64>>,
  reads: RefCell<Vec<element::kept::Read>>,
  kept_frame: RefCell<([f32; 4], Vec<usize>)>,
  mismatched: RefCell<[Mismatches; 2]>,
  // The queued animation frame: true when it can composite, false when it must draw the page again.
  motion_frame: Cell<Option<bool>>,
  #[cfg(target_os = "macos")]
  canvas: Cell<(u32, u8)>,
  canvas_layers: Cell<Option<u64>>,
  rtl: Cell<bool>,
  // The content box of the canvas whose drawable content prepaints.
  drawing: Cell<renderer::Point<renderer::Pixels>>,
  // The page asked for a `paint` event after the frame.
  paint: Cell<bool>,
  pub(crate) captured: transition::Captured,
}

pub(crate) struct Frame {
  // None for the view of a `<webview>`, which main owns.
  pub(crate) browser: Option<crate::webview::Browser>,
  loaded: String,
  revision: u64,
  pub(crate) shown: bool,
  #[cfg(target_os = "macos")]
  pub(crate) native: frame::iframes::Native,
  #[cfg(not(target_os = "macos"))]
  pub(crate) bounds: [f64; 4],
  // The scale that the bounds were set at. The same bounds are other pixels on a monitor with another scale.
  #[cfg(not(target_os = "macos"))]
  pub(crate) scale: f32,
}

type Clips = Vec<(usize, [bool; 2])>;
type Origin = Rc<Cell<renderer::Point<renderer::Pixels>>>;
type Mismatches = rustc_hash::FxHashSet<(usize, [u32; 4])>;
type CompositedTransform = (renderer::Rect<renderer::Pixels>, Option<(f32, [f32; 2])>);
type LargestScale = (
  u64,
  crate::css::value::units::Lengths,
  CompositedTransform,
  Option<f32>,
);

// Layout revisions are unique across pages and reloads, so a kept box never matches a node of another page.
static LAYOUT_REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

impl ViewState {
  pub(crate) fn pseudo_origin(&self, id: usize) -> Rc<Cell<renderer::Point<renderer::Pixels>>> {
    let (origins, limit) = &mut *self.pseudo_origins.borrow_mut();
    if origins.len() > (*limit).max(4096) {
      origins.retain(|_, origin| Rc::strong_count(origin) > 1);
      *limit = origins.len() * 2;
    }
    origins.entry(id).or_default().clone()
  }

  // Takes text layouts that released hooks gave out of `text_layouts`, unless other hooks gave the node another one.
  pub(crate) fn unlay(&self, layouts: &[(usize, layout::TextLayout)]) {
    match self.store.try_borrow_mut() {
      Ok(mut store) => store.state(self.id).layout.unlay(layouts),
      Err(_) => self.unlaid.borrow_mut().extend_from_slice(layouts),
    }
  }

  #[allow(clippy::too_many_arguments)]
  fn place(
    &self,
    doc: &crate::dom::Document,
    styles: &style::ComputedStyles,
    texts: &mut rustc_hash::FxHashMap<usize, Option<Rc<crate::render::inline::InlineText>>>,
    bounds: &crate::dom::LayoutMirror,
    tree: &renderer::Tree,
    near: Option<[f32; 2]>,
    id: usize,
  ) -> Result<(), usize> {
    let kept = self.kept.borrow();
    let mut node = id;
    let place = loop {
      // An inline box that holds a block splits around it or not by its style, which its block decides. An
      // inline box that lost what gave it a box of its own goes back into the text of its block.
      if let Some(record) = kept.get(&node).filter(|_| {
        !crate::render::inline::holds_block_box(doc, styles, node)
          && crate::render::inline::own_box(doc, styles, node)
      }) {
        break record
          .in_place()
          .filter(|_| {
            doc.nodes[node].tag != "svg"
              && near.is_none_or(|[top, bottom]| {
                bounds
                  .get(&node)
                  .is_some_and(|rect| rect[1] + rect[3] >= top && rect[1] <= bottom)
              })
          })
          .map(|ancestors| Some((node, ancestors.clone())));
      }
      let inline = doc.nodes[node].tag != "svg"
        && (doc.nodes[node].tag.starts_with('#')
          || styles.values[node]
            .display()
            .is_none_or(|value| matches!(value, Display::Inline | Display::Contents)));
      match doc.nodes[node].parent {
        Some(parent) if inline => node = parent,
        _ => break (!tree.contains(node) && doc.nodes[node].tag != "svg").then_some(None),
      }
    };
    if let Some(Some((target, _ancestors))) = &place {
      self.repaint.borrow_mut().insert(*target);
      #[cfg(debug_assertions)]
      self.around.borrow_mut().extend(_ancestors.iter());
    }
    let mut path = Some(id);
    while let Some(at) = path {
      texts.remove(&at);
      // An inline box can still be a kept box of its own, like the only box of a run, so it builds again too.
      if place.is_some() && at != node && kept.contains_key(&at) {
        self.repaint.borrow_mut().insert(at);
      }
      path = doc.nodes[at].parent.filter(|_| at != node);
    }
    place.map(|_| ()).ok_or(node)
  }

  // Keeps the paint order of boxes and the snapshots of drawable elements. It gives the keys of the changed
  // snapshots when the page gets a `paint` event.
  pub(crate) fn drawn(
    &self,
    snapshots: Vec<renderer::Snapshot>,
    window: &mut Window,
  ) -> Option<Vec<u64>> {
    // The paint order of boxes, which hit tests sort by.
    if let Ok(mut store) = self.store.try_borrow_mut() {
      let dom = store.state(self.id);
      for (&id, handle) in &dom.geometry.scroll {
        dom.layout.cull.offsets.insert(id, handle.offset());
      }
      dom.layout.painted.fill(0);
      let page = self.id;
      for (order, &mark) in window.marks().iter().enumerate() {
        let id = (mark & u64::from(u32::MAX)) as usize;
        if mark >> 32 != page {
          continue;
        }
        if dom.layout.painted.len() <= id {
          dom.layout.painted.resize(id + 1, 0);
        }
        dom.layout.painted[id] = order as u64 + 1;
      }
    }
    self.captured.fresh.set(false);
    if snapshots.is_empty() && !self.paint.take() {
      return None;
    }
    let mut changed = Vec::with_capacity(snapshots.len());
    {
      let mut store = self.store.borrow_mut();
      let (doc, dom, _) = store.page_parts(self.id);
      // An element that is no longer drawable gives its pixels back.
      if let Some(doc) = doc.filter(|_| !snapshots.is_empty()) {
        let drawable =
          |id: &usize| (doc.nodes.get(*id)).is_some_and(|node| node.attrs.contains_key("drawable"));
        dom.media.snapshots.retain(|id, _| drawable(id));
        dom.geometry.drawn.retain(|id, _| drawable(id));
      }
      for renderer::Snapshot { key, size, pixels } in snapshots {
        if let Some(pixels) = tiny_skia::IntSize::from_wh(size[0], size[1])
          .and_then(|size| tiny_skia::Pixmap::from_vec(pixels, size))
        {
          dom
            .media
            .snapshots
            .insert(key as usize, (Rc::new(pixels), window.scale_factor()));
          changed.push(key);
        }
      }
    }
    if self.captured.active() {
      let mut store = self.store.borrow_mut();
      self.captured.drawn(store.state(self.id), &changed);
    }
    self.paint.set(false);
    Some(changed)
  }
}

impl ViewState {
  // The collections of the view with an entry for each node, or for some nodes.
  pub(crate) fn sizes(&self, out: &mut serde_json::Map<String, serde_json::Value>) {
    sizes!(out,
      "kept records": *self.kept.borrow(),
      "images": *self.images.borrow(),
      "frames": *self.frames.borrow(),
      "svgs": *self.svgs.borrow(),
      "composed": *self.composed.borrow(),
      "built": *self.built.borrow(),
      "culled": *self.culled.borrow(),
      "patches": *self.patches.borrow(),
      "outs": *self.outs.borrow(),
      "touched": *self.touched.borrow(),
      "reads": *self.reads.borrow(),
      "shared": *self.shared.borrow(),
      "repaint": *self.repaint.borrow(),
      "flat": *self.flat.borrow(),
    );
  }

  // Lays out the page for a script that reads geometry.
  // `full`: the read needs the prepaint too. Without it, the layout leaves the prepaint to the frame when the prepaint
  // would give the page nothing new, and the reads that need it lay out again with `full`.
  pub(crate) fn reflow(
    self: &Rc<Self>,
    window: &mut Window,
    cx: &mut App,
    full: bool,
    pointer_events: impl Fn() -> renderer::Node,
  ) {
    self.reflowing.set(true);
    let unpainted = window.layout(cx, full, |tree, window, cx| {
      self.render_page(tree, window, cx, pointer_events())
    });
    self.reflowing.set(false);
    crate::host::context::UNPAINTED.with_borrow_mut(|pages| {
      pages.retain(|&id| id != self.id);
      if unpainted {
        pages.push(self.id);
      }
    });
    #[cfg(debug_assertions)]
    if let Some(before) = self.mirrored.take()
      && window.checks_unpainted()
      && let Some(dom) = self.store.borrow().page_state(self.id)
    {
      let after = frame::mirrored(dom);
      let at = (before.iter().zip(&after)).position(|(a, b)| a != b);
      assert!(
        before == after,
        "a layout for a script left out a prepaint that changed what scripts read, at {at:?}: {:?} {:?}",
        at.map(|at| &before[at]),
        at.map(|at| &after[at])
      );
    }
    if renderer::perf::on() && !renderer::perf::framing() {
      crate::native::devtools::frame(self.id, true);
    }
  }

  // The cursor box of the terminal in element `id`, where it composes text.
  pub(crate) fn terminal_caret(&self, dom: &PageState, id: usize) -> Option<[f32; 4]> {
    let session = dom.media.terminals.borrow().session(id)?;
    Some(self.terminals.borrow().get(&session)?.caret)
  }

  pub(crate) fn new(id: u64, runtime: Rc<dyn Pages>, store: Rc<RefCell<Store>>) -> Rc<Self> {
    Rc::new(ViewState {
      id,
      runtime,
      store,
      images: RefCell::default(),
      frames: RefCell::default(),
      failed_frames: RefCell::default(),
      #[cfg(target_os = "macos")]
      holes: RefCell::default(),
      #[cfg(target_os = "macos")]
      placed: Cell::default(),
      #[cfg(target_os = "macos")]
      stacked: RefCell::default(),
      controls: RefCell::default(),
      ids: RefCell::default(),
      svgs: RefCell::default(),
      fields: RefCell::default(),
      decoding: RefCell::default(),
      pseudo_origins: RefCell::default(),
      animations: RefCell::default(),
      naturals: RefCell::default(),
      svg_sources: RefCell::default(),
      waits: RefCell::default(),
      mask_sources: RefCell::default(),
      shared_masks: RefCell::default(),
      moving: Cell::new(false),
      reflowing: Cell::new(false),
      #[cfg(debug_assertions)]
      mirrored: RefCell::default(),
      parked: RefCell::default(),
      flat: RefCell::default(),
      composited_transforms: RefCell::default(),
      largest_scales: RefCell::default(),
      reach: RefCell::default(),
      reaching: RefCell::default(),
      promote: Cell::new(None),
      caret: RefCell::default(),
      terminals: RefCell::default(),
      kept: RefCell::default(),
      hud: Default::default(),
      unlaid: RefCell::default(),
      plans: RefCell::default(),
      flags: RefCell::default(),
      repaint: RefCell::default(),
      recolors: RefCell::default(),
      recolored: RefCell::default(),
      fades: RefCell::default(),
      composed: RefCell::default(),
      built: RefCell::default(),
      culled: RefCell::default(),
      recull: RefCell::default(),
      drawn: Cell::default(),
      animated: RefCell::default(),
      #[cfg(debug_assertions)]
      around: RefCell::default(),
      shared: RefCell::default(),
      focused: Cell::default(),
      patches: RefCell::default(),
      outs: RefCell::default(),
      epoch: Cell::default(),
      pass: Cell::default(),
      touched: RefCell::default(),
      reads: RefCell::default(),
      #[cfg(target_os = "macos")]
      canvas: Cell::default(),
      canvas_layers: Cell::default(),
      rtl: Cell::default(),
      drawing: Cell::default(),
      paint: Cell::default(),
      captured: Default::default(),
      kept_frame: RefCell::default(),
      mismatched: RefCell::default(),
      motion_frame: Cell::default(),
    })
  }
}
