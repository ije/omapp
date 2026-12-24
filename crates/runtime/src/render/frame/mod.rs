pub(crate) mod anchor;
mod changes;
pub(crate) mod iframes;
mod lint;
mod motion;
mod page;
mod patch;
pub(crate) mod snap;
pub(crate) mod timeline;
mod visibility;

use super::element::{Build, element};
use super::layout::cull;
use super::paint::native;
use super::{ViewState, effects};
use crate::css::properties::{Prop, Style};
use crate::dom::{Document, LayoutMirror};
use crate::render::inline::InlineText;
use crate::style::ComputedStyles;
use motion::animate;
use renderer::{App, Window};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use visibility::{clips, parks};

pub(super) type Flags = rustc_hash::FxHashMap<
  (*const Style, u8),
  Vec<(Rc<Style>, crate::css::value::units::Lengths, u32, u32)>,
>;

// What the stages of one page frame read: the page, the last frame and the box tree.
struct Cx<'a> {
  view: &'a Rc<ViewState>,
  doc: &'a Document,
  tree: &'a renderer::Tree,
  // Width, height, scale factor and font loads.
  frame: [f32; 4],
  // With culling, the part of the page near the viewport, where boxes can build in place.
  near: Option<[f32; 2]>,
  last: Option<&'a (u64, Option<usize>, Rc<ComputedStyles>)>,
  walked: &'a Rc<Vec<(u32, u32)>>,
  serial: u64,
  // The tree, the focus and the styles are the ones of the last frame.
  same: bool,
  visible: &'a [bool],
  // Animated boxes that draw in composited layers, and whether they turn.
  composited: &'a [(usize, bool)],
  // Pseudo-elements that animate only their opacity.
  pseudo_layers: &'a [usize],
  // The cascade values of animated pseudo-elements.
  restore_pseudos: &'a [(usize, Rc<[Style; 2]>)],
  // The nodes whose animated values move boxes, sorted.
  restored: &'a [usize],
}

impl Cx<'_> {
  #[inline]
  fn shown(&self, id: usize) -> bool {
    visibility::shown(self.doc, self.visible, id)
  }

  #[inline]
  fn place(
    &self,
    styles: &ComputedStyles,
    texts: &mut rustc_hash::FxHashMap<usize, Option<Rc<InlineText>>>,
    bounds: &LayoutMirror,
    id: usize,
  ) -> Result<(), usize> {
    self
      .view
      .place(self.doc, styles, texts, bounds, self.tree, self.near, id)
  }
}

impl ViewState {
  // `pointer_events` is the box of the window glue that takes the pointer for the page.
  pub(crate) fn render_page(
    self: &Rc<Self>,
    tree: &renderer::Tree,
    window: &mut Window,
    cx: &mut App,
    pointer_events: renderer::Node,
  ) -> renderer::Child {
    let mut at = renderer::perf::start();
    {
      let mut store = self.store.borrow_mut();
      let state = store.state(self.id);
      state.attach_window(window);
      unread(self, state, window);
      state.geometry.unshift();
      state.geometry.sync_scroll();
      state.geometry.mirror.touch();
      if changes::repaint(state) {
        window.repaint();
      }
    }
    let mut store = self.store.borrow_mut();
    let size = window.viewport_size();
    let width = f32::from(size.width);
    let height = f32::from(size.height);
    // Opening a window or forcing a layout can reach here before the next frame.
    if store.resize(self.id, [width, height], true) {
      let runtime = self.runtime.clone();
      cx.defer(move |cx| runtime.drive(cx));
    }
    let development = !store.app.production;
    crate::css::sheet::parser::PAGE.set(self.id);
    let state = &mut *store;
    let Some(page) = state.pages.get_mut(&self.id) else {
      return renderer::node().size_full().into();
    };
    page.dirty = false;
    let mut doc = std::mem::take(&mut page.doc);
    let dom = &mut page.state;
    super::paint::cursor::page(dom.base.as_ref(), window.scale_factor());
    // Clear node-ID caches on reload or navigation: the new DOM reuses IDs. Stamp its layout revision on
    // the first frame.
    let fresh = dom.layout.layout_revision == 0;
    // Warning: the boxes of the last frame belong to the old DOM, under the same IDs.
    let empty;
    let tree = match fresh {
      true => {
        empty = renderer::Tree::default();
        &empty
      }
      false => tree,
    };
    if fresh {
      window.forget_states();
      self.kept.take();
      self.patches.take();
      self.outs.take();
      self.kept_frame.take();
      self.svgs.take();
      self.fields.take();
      self.decoding.take();
      self.naturals.take();
      self.waits.take();
      self.flat.take();
      self.parked.take();
      self.caret.take();
      self.mismatched.take();
      self.frames.take();
      self.terminals.take();
      self.culled.take();
      self.animated.take();
      self.reach.take();
      self.fades.take();
      self.recull.take();
      self.failed_frames.take();
      self.pseudo_origins.take();
    }
    // The drawings of ended terminal sessions go now, with their images and timers.
    if !self.terminals.borrow().is_empty() {
      let sessions = dom.media.terminals.borrow();
      self
        .terminals
        .borrow_mut()
        .retain(|session, _| sessions.contains(*session));
    }
    {
      // Redraw once per mismatch until a pass has none, to stop alternating sizes from causing endless
      // frames.
      let [current, seen] = &mut *self.mismatched.borrow_mut();
      if current.is_empty() || seen.len() > 1024 {
        seen.clear();
      }
      seen.extend(current.drain());
    }
    // A new decode takes another tile, so copies of the last paint would draw the old one.
    if dom.media.take_redecoded() {
      window.repaint();
    }
    dom.media.painted += 1;
    let mut settling = false;
    for canvas in dom.media.canvases.values_mut() {
      settling |= canvas.settle(window);
    }
    let now = std::time::Instant::now();
    if settling && dom.media.settle.as_ref().is_none_or(|(due, _)| *due <= now) {
      let wait = std::time::Duration::from_millis(500);
      let timer = window.timer(wait, |window, _| window.refresh());
      dom.media.settle = Some((now + wait, timer));
    }
    // The pixels of `<img>` files go once the window uploaded them: a later draw without the tile decodes again.
    if !dom.media.fresh.is_empty() {
      let media = &mut dom.media;
      let (images, files, animations) = (&mut media.images, &media.files, &media.animations);
      // Elements that share an image share its stub, so the tile goes with the last of them.
      let stubs = &mut media.stubs;
      stubs.retain(|_, stub| stub.strong_count() > 0);
      media.fresh.retain(|id| {
        let Some(image) = (images.get_mut(id)).filter(|image| {
          files.contains_key(id) && !animations.contains_key(id) && !image.is_dropped()
        }) else {
          return false;
        };
        if !window.hold_image(image) {
          return true;
        }
        *image = match stubs.get(&image.id).and_then(std::sync::Weak::upgrade) {
          Some(stub) => stub,
          None => {
            let stub = Arc::new(image.without_bytes());
            stubs.insert(stub.id, Arc::downgrade(&stub));
            stub
          }
        };
        false
      });
    }
    // Elements with one file share its image.
    let stubs = &dom.media.stubs;
    for image in dom.media.retired.drain(..) {
      // A stub of the image holds the tile for other elements.
      let shared = (stubs.get(&image.id)).is_some_and(|stub| {
        stub.strong_count() > 0 && !std::ptr::eq(stub.as_ptr(), Arc::as_ptr(&image))
      });
      if Arc::strong_count(&image) == 1 && !shared {
        window.release_image(image);
      }
    }
    for (node, image) in dom.media.recycled.drain(..) {
      window.release_image(image.clone());
      if let Ok(image) = Arc::try_unwrap(image)
        && let Some(player) = state.players.get_mut(&self.id)
      {
        player.recycle(node as u64, image);
      }
    }
    dom.media.retired_nodes.clear();
    dom.media.recycled_nodes.clear();
    if std::mem::take(&mut dom.paint_requested) {
      self.paint.set(true);
    }
    self.captured.update(dom, window);
    let cached = dom.styles.computed.clone();
    renderer::perf::lap(&mut at, renderer::perf::Stage::Prepare);
    dom.load_first_fonts(&mut doc, [width, height], &state.app.assets);
    let mut styles = dom.restyle(&mut doc, [width, height]);
    if (cached.is_none_or(|cached| !std::rc::Rc::ptr_eq(&cached, &styles))
      || dom.fonts.downloaded())
      && dom.load_fonts(&doc, &state.app.assets)
    {
      styles = dom.restyle(&mut doc, [width, height]);
    }
    renderer::perf::lap(&mut at, renderer::perf::Stage::Restyle);
    if !dom.fonts.families.is_empty() {
      // Text keeps the fonts that it resolved, so boxes that name a new family change like new boxes.
      let families = std::mem::take(&mut dom.fonts.families);
      // Nodes share their styles, so each style reads its families once.
      let mut seen = rustc_hash::FxHashMap::default();
      let mut named = |style: &Style| {
        *seen.entry(std::ptr::from_ref(style)).or_insert_with(|| {
          style.get(Prop::FONT_FAMILY).is_some_and(|value| {
            value.split(',').any(|name| {
              let name = name.trim().trim_matches(['"', '\'']);
              families
                .iter()
                .any(|family| family.eq_ignore_ascii_case(name))
            })
          })
        })
      };
      let nodes = &mut dom.layout.layout_nodes;
      for id in 0..nodes.len().min(styles.values.len()) {
        if styles.every(id).any(&mut named) {
          nodes[id] = None;
        }
      }
      self.plans.borrow_mut().clear();
      self.shared.borrow_mut().clear();
    }
    if !self.waits.borrow().is_empty() {
      super::paint::background::wake_waits(self, &doc, dom, window);
    }
    visibility::wake(self, &doc, dom, &styles);
    // The build reads the composed children in the document. The lists of the last frame keep their memory.
    let mut lists = self.composed.take();
    let mut children: Vec<_> = styles
      .children
      .iter()
      .map(|(&node, composed)| {
        let mut list = lists.remove(&node).unwrap_or_default();
        list.clear();
        list.extend_from_slice(composed);
        (node, doc.nodes.compose_children(node, list))
      })
      .collect();
    lists.clear();
    let seen = (doc.nodes.latest(), dom.interaction.focus);
    // Remove cull.seen's extra Rc during the frame so animated styles can swap values without copying.
    let last = dom.layout.cull.seen.take();
    let (walked, serial) = (dom.layout.cull.walk.snapshot(), dom.layout.cull.walk.serial);
    // Animated values that the last frame swapped in are gone from `styles`, so their nodes changed.
    let same = dom.layout.cull.swapped.is_empty()
      && last.as_ref().is_some_and(|(latest, focus, computed)| {
        (*latest, *focus) == seen && Rc::ptr_eq(computed, &styles)
      });
    let (mut visible, mut previous, flips) =
      visibility::update(&doc, dom, &styles, last.as_ref(), same, &walked, serial);
    let mut events = Vec::new();
    // The passes of a frame show one time, also the ones after resize observers, or a transition that the
    // first pass started would be late in the next. So do the passes that boxes with anchors settle in.
    let now = (dom.layout.anchors.now.take())
      .filter(|_| window.redrawing())
      .filter(|_| window.reading())
      .or_else(|| (!window.reading()).then(|| window.drawn_at()))
      .unwrap_or_else(std::time::Instant::now);
    if styles.anchors.is_some() {
      dom.layout.anchors.now = Some(now);
    }
    dom.styles.motion.pass = match window.reading() {
      true => crate::style::animation::Pass::Read,
      false => crate::style::animation::Pass::Frame,
    };
    if dom.styles.motion.scrolls {
      let timelines = timeline::Timelines::new(
        &doc,
        &styles,
        &dom.tree,
        &dom.geometry,
        &dom.timeline_scopes,
      );
      dom
        .styles
        .motion
        .measure(&styles, &|id, scroll| timelines.progress(id, scroll));
    }
    let bounds = &dom.geometry.mirror;
    let side = |id| {
      bounds
        .get(&id)
        .map_or(f32::INFINITY, |rect| rect[2].min(rect[3]))
    };
    let crate::style::Frame {
      mut animated,
      next,
      custom,
      pseudos,
      backdrops,
      mut painted,
    } = dom.styles.motion.update(
      &doc,
      &styles,
      &visible,
      &|id, moves| parks(&doc, &styles, bounds, [width, height], id, moves),
      &side,
      now,
      dom.layout.container_pass,
      &mut events,
    );
    let scrolls = dom.styles.motion.scrolls;
    let mut images = HashMap::new();
    if let Some(gpu) = state.graphics.get_mut(&self.id) {
      for &id in &dom.layout.cull.canvases {
        match gpu.image(id, 0) {
          Ok(Some(image)) => {
            images.insert(id, image);
          }
          Err(error) => eprintln!("omapp: canvas presentation failed: {error}"),
          _ => {}
        }
      }
    }
    let old = std::mem::replace(&mut *self.images.borrow_mut(), images);
    for (id, old) in old {
      if self
        .images
        .borrow()
        .get(&id)
        .is_none_or(|image| image.id != old.id)
      {
        window.release_image(old);
      }
    }
    if let Some(painted) = painted.take() {
      previous.get_or_insert(std::mem::replace(&mut visible, painted));
      dom.layout.cull.cascaded = false;
    }
    let flipped = previous.is_some();
    if let Some(previous) = previous {
      if walked.len() + dom.layout.cull.walk.order().len() < visible.len() {
        let walks = walked.iter().chain(dom.layout.cull.walk.order().iter());
        let nodes = walks
          .map(|&(id, _)| id as usize)
          .chain(previous.len()..visible.len());
        dom.geometry.mirror.hide(&visible, &previous, nodes);
      } else {
        dom
          .geometry
          .mirror
          .hide(&visible, &previous, 0..visible.len());
      }
    }
    *self.parked.borrow_mut() = dom
      .styles
      .motion
      .parked()
      .iter()
      .map(|&id| (id, clips(&doc, &styles, id).collect()))
      .collect();
    let mut lengths = motion::restyle(
      &mut doc,
      dom,
      &styles,
      &mut children,
      [width, height],
      custom,
      &mut animated,
    );
    let (composited, pseudo_layers) = motion::layers(self, &doc, &styles, &animated, &pseudos);
    // A transform can move the script-visible box without changing the layout tree.
    if composited.iter().any(|&(_, turns)| turns) {
      window.need_prepaint();
    }
    let compositing = !animated.is_empty()
      && composited.len() == animated.len()
      && pseudo_layers.len() == pseudos.len()
      && backdrops.is_empty();
    animate(self, dom, next, now, compositing, window, cx);
    // Paint and the next frame read the cascade values, so they go back to `computed` after the frame.
    let taken = !pseudos.is_empty() || !animated.is_empty() || !lengths.is_empty();
    let (mut restore, restore_pseudos, paint) =
      motion::swap(dom, &mut styles, animated, pseudos, &mut lengths);
    let relaid = !restore.is_empty() || !lengths.is_empty();
    // Animated units are not in the values, so the change pass visits their nodes by this list.
    (dom.layout.cull.swapped).extend(lengths.iter().map(|(id, _)| *id));
    let frame = [width, height, window.scale_factor(), dom.fonts.loads as f32];
    // The mirror has the places of the last frame, so the view moved by the scroll since then.
    let near = dom.layout.cull.enabled.then(|| {
      let moved = (dom.geometry.scroll.get(&0))
        .zip(dom.layout.cull.offsets.get(&0))
        .filter(|_| !window.redrawing())
        .map_or(0., |(handle, last)| f32::from(last.y - handle.offset().y));
      [moved - height, moved + 2. * height]
    });
    let mut restored: Vec<usize> = restore.iter().map(|(id, _)| *id).collect();
    restored.sort_unstable();
    let fcx = Cx {
      view: self,
      doc: &doc,
      tree,
      frame,
      near,
      last: last.as_ref(),
      walked: &walked,
      serial,
      same,
      visible: &visible,
      composited: &composited,
      pseudo_layers: &pseudo_layers,
      restore_pseudos: &restore_pseudos,
      restored: &restored,
    };
    visibility::forget(&fcx, dom, &styles, flips, flipped, window);
    native::sync(&self.controls, &doc, &styles.values);
    iframes::sync(
      &fcx,
      &dom.tree,
      &dom.layout.cull.iframes,
      &styles,
      &paint,
      &dom.media.guests,
      window,
    );
    let (html, body, background) =
      page::canvas(&fcx, &styles, || state.backgrounds.get(&self.id).copied());
    // Never set a transparent window's native color: it prevents later transparency.
    #[cfg(target_os = "macos")]
    if background.1 == 255
      && state
        .backgrounds
        .get(&self.id)
        .is_none_or(|color| color.1 != 0)
      && self.canvas.replace(background) != background
    {
      window.change_window(renderer::WindowChange::Background(renderer::Color::hex(
        (background.0 << 8) | 255,
      )));
    }
    dom
      .layout
      .layout_nodes
      .resize_with(doc.nodes.len(), || None);
    let mut info = std::mem::take(&mut dom.layout.cull.info);
    let paint_flags: Vec<u32> = (paint.iter())
      .map(|(id, style)| {
        cull::flags(&doc.nodes[*id].tag, style, &styles.lengths[*id], height)
          & (cull::MOVES_CONTENT | cull::UNCULLABLE | cull::PINNED)
      })
      .collect();
    let unchanged = same
      && !relaid
      && (paint.iter().zip(&paint_flags)).all(|((id, _), &flags)| {
        info
          .get(*id)
          .is_some_and(|info| info.flags & flags == flags)
      });
    let settled = unchanged && !dom.layout.container_pass;
    const PER_FRAME: u32 = cull::CHANGED
      | cull::CHILDREN_CHANGED
      | cull::COMPOSITED
      | cull::COMPOSITED_PSEUDO
      | cull::TRANSFORMED
      | cull::ANIMATED;
    let mut fresh = match dom.layout.cull.fresh.take() {
      Some(mut fresh) => {
        for id in fresh.drain(..) {
          if let Some(info) = info.get_mut(id) {
            info.flags &= !PER_FRAME;
          }
        }
        Some(fresh)
      }
      None => {
        for info in &mut info {
          info.flags &= !PER_FRAME;
        }
        Some(Vec::new())
      }
    };
    if !window.redrawing() && !window.reading() && !dom.layout.container_pass {
      dom.layout.cull.since = super::LAYOUT_REVISION.load(std::sync::atomic::Ordering::Relaxed);
    }
    let (changed, sources, framed) = if unchanged {
      let parents = &dom.layout.cull.parents;
      let mut touched = Vec::new();
      for &(mut id, _) in paint.iter() {
        touched.push(id);
        while let Some(&parent) = parents.get(id).filter(|&&parent| parent != u32::MAX) {
          id = parent as usize;
          touched.push(id);
        }
      }
      dom.layout.cull.touched = Some(touched);
      dom
        .layout
        .cull
        .painted
        .extend(paint.iter().map(|(id, _)| *id));
      dom.layout.cull.painted.sort_unstable();
      dom.layout.cull.painted.dedup();
      (Vec::new(), None, false)
    } else {
      changes::detect(
        &fcx,
        dom,
        &styles,
        &paint,
        &paint_flags,
        &mut info,
        &mut fresh,
      )
    };
    // Changes built in place move no box, so boxes that read the last frame can keep it, also in a reflow.
    let quiet = (unchanged
      || sources
        .is_some_and(|ids: Vec<usize>| ids.iter().all(|&id| dom.layout.cull.walk.contains(id))))
      && !relaid
      && !flipped
      && !framed
      && changed.is_empty()
      && !dom.layout.container_pass
      && paint
        .iter()
        .map(|(id, _)| *id)
        .chain(restore_pseudos.iter().map(|(id, _)| *id))
        .all(|id| {
          dom
            .layout
            .layout_nodes
            .get(id)
            .and_then(Option::as_ref)
            .is_some_and(|node| {
              (node.flags | node.marks) & (cull::READS_LAST_FRAME | cull::READS_AROUND) == 0
            })
        });
    self.composited_transforms.borrow_mut().clear();
    self
      .promote
      .set((!composited.is_empty()).then(|| (now + std::time::Duration::from_millis(300), false)));
    let relayouts = changes::animate(
      &fcx,
      dom,
      &mut styles,
      &mut info,
      &mut fresh,
      paint,
      &mut restore,
    );
    changes::remeasure(&fcx, dom, &styles, &changed, &mut info, &mut fresh);
    let mut warnings = if development && !dom.styles.linted {
      lint::lint(&doc, dom, &styles, &changed, self.id)
    } else {
      Vec::new()
    };
    for error in crate::css::sheet::parser::ERRORS.take() {
      if dom.styles.warned.insert(error.clone()) {
        warnings.push(error);
      }
    }
    let viewport = page::viewport(&doc, dom, &styles, html, body, background);
    if !dom.layout.container_pass {
      let mut moved = 0.;
      dom.layout.cull.scrolled.clear();
      // Warning: the prepaint before a settle pass made the mirror with the offsets that its scroll anchors moved.
      let settling = window.redrawing();
      for (&id, handle) in &dom.geometry.scroll {
        let offset = handle.offset();
        let last = (dom.layout.cull.offsets.insert(id, offset))
          .filter(|_| !settling)
          .unwrap_or(offset);
        moved += f32::from((offset.x - last.x).abs() + (offset.y - last.y).abs());
        // Warning: a scroll anchor takes the places of the last layout, so with a change the spacers stay where that
        // layout had them, and the ones that the new offset shows build again in the next pass.
        if offset.y != last.y && changed.is_empty() {
          dom
            .layout
            .cull
            .scrolled
            .insert(id, f32::from(last.y - offset.y));
        }
      }
      dom.layout.cull.resized = dom.layout.cull.frame[..2] != frame[..2];
      dom.layout.cull.enabled = dom.layout.cull.frame[2] == frame[2];
      // Warning: sizes of another pixel ratio or of old fonts are not the sizes of the boxes.
      if dom.layout.cull.frame[2] != frame[2] {
        dom.layout.cull.spaced.clear();
      } else if dom.layout.cull.frame[3] != frame[3] {
        dom.layout.cull.spaced.retain(|_, entry| {
          if entry.block.is_none() {
            return false;
          }
          entry.sizes.fill(f32::NAN);
          entry.item = None;
          entry.built = 0;
          entry.missed.set(0);
          true
        });
      }
      let opened = *dom.layout.cull.opened.get_or_insert(now);
      dom.layout.cull.opening = dom.layout.cull.resized
        && now - opened < std::time::Duration::from_secs(1)
        && !cull::asked(self.id);
      if dom.layout.cull.resized && !dom.layout.cull.opening {
        dom.layout.cull.resizing = Some(now);
      }
      // Warning: a window that keeps changing its size lays out the woken boxes faster than it builds them again, also
      // when the page scrolls between its sizes.
      if moved >= height / 2.
        && (dom.layout.cull.resizing).is_none_or(|at| now - at > std::time::Duration::from_secs(1))
      {
        dom.layout.cull.woke.clear();
      }
      if moved >= height / 2. {
        // Row runs keep two view heights of cells on either side. Their watchers wake them as they approach.
        let jump = moved >= height * 2.;
        self
          .kept
          .borrow_mut()
          .retain(|_, kept| !kept.culled[0] && !(jump && kept.culled[1]));
      }
      dom.layout.cull.frame = frame;
    }
    let zone = dom.layout.cull.enabled.then(|| {
      let moved = dom.layout.cull.scrolled.get(&0).copied().unwrap_or(0.);
      Rc::new(cull::Zone {
        reshaped: false,
        top: moved,
        bottom: height + moved,
        clips: Vec::new(),
        resized: dom.layout.cull.resized,
        opening: dom.layout.cull.opening,
        since: dom.layout.cull.since,
      })
    });
    let (top_layer, left, relayered) = page::top_layer(&fcx, dom, &styles);
    let measured = &dom.layout.measurements;
    for (&id, &shown) in &measured.shown {
      if let Some(info) = info.get_mut(id) {
        info.flags = info.flags & !cull::SHOWN | (u32::from(shown) * cull::SHOWN);
      }
    }
    // A script reads geometry in a forced box, so neither it nor a box around it becomes a spacer.
    for &id in &measured.forced {
      let mut node = Some(id);
      while let Some(id) = node {
        if let Some(info) = info.get_mut(id) {
          info.flags |= cull::SHOWN;
        }
        node = crate::dom::tree::flat_parent(&doc, &styles.children, id);
      }
    }
    let autos = !dom.layout.autos.is_empty();
    let anchored = styles.anchors.is_some() || !dom.layout.anchors.boxes.is_empty();
    let measured = RefCell::new(std::mem::take(&mut dom.layout.measurements));
    let walk = dom.styles.walk.snapshot();
    let touched = dom
      .layout
      .cull
      .touched
      .take()
      .filter(|_| !relaid && !flipped && !dom.layout.container_pass);
    drop(store);
    if !warnings.is_empty() {
      self.runtime.lint(warnings);
    }
    let text_system = window.text_system().clone();
    let ids = {
      let mut ids = self.ids.borrow_mut();
      if ids.0 != doc.nodes.latest() {
        *ids = (doc.nodes.latest(), Rc::new(effects::Ids::of(walk)));
      }
      ids.1.clone()
    };
    let reads = RefCell::new(std::mem::take(&mut *self.reads.borrow_mut()));
    let mut build = Build {
      doc: &doc,
      styles: &styles,
      text: &text_system,
      pixel_ratio: window.scale_factor(),
      view: self,
      ancestors: Default::default(),
      place: Default::default(),
      measured: &measured,
      perspective: None,
      siblings: &RefCell::default(),
      breaks: &RefCell::default(),
      blocks: &RefCell::default(),
      ids: &ids,
      info: &info,
      zone,
      top_layer: &top_layer,
      tree,
      culls: &Cell::new([0; 2]),
      port: [width - viewport.space[1], height - viewport.space[0]],
      resized: false,
      settled: false,
      reads: &reads,
      epoch: 0,
      pass: 0,
      #[cfg(debug_assertions)]
      prints: &RefCell::default(),
      #[cfg(debug_assertions)]
      checking: false,
      #[cfg(debug_assertions)]
      extra: Default::default(),
      #[cfg(debug_assertions)]
      plan: Default::default(),
    };
    {
      let frame = [build.port[0], build.port[1], frame[2], frame[3]];
      let mut kept = self.kept_frame.borrow_mut();
      let turned = self.rtl.replace(viewport.rtl) != viewport.rtl;
      if kept.0[2] != frame[2] || turned {
        self.kept.borrow_mut().clear();
        self.plans.borrow_mut().clear();
        self.shared.borrow_mut().clear();
      } else {
        let mut records = self.kept.borrow_mut();
        for id in &relayered {
          records.remove(id);
        }
        let frame = window.frames_drawn();
        self.drawn.set(frame);
        self.recull.borrow_mut().retain(|(woke, path)| {
          if *woke >= frame {
            return true;
          }
          for id in path.iter() {
            records.remove(&id);
          }
          false
        });
      }
      if kept.1 != top_layer {
        kept.1 = top_layer.clone();
      }
      {
        let mut records = self.kept.borrow_mut();
        if records.is_empty() {
          records.reserve(doc.nodes.len().min(1 << 20) / 2);
        }
      }
      let swapped = !restore.is_empty() || !restore_pseudos.is_empty() || !lengths.is_empty();
      let (epoch, last) = self.epoch.get();
      build.epoch = epoch + u64::from(!same || swapped || last || kept.0 != frame);
      self.epoch.set((build.epoch, swapped));
      build.resized = kept.0[..2] != frame[..2];
      build.settled =
        (settled && !self.reflowing.get() || quiet) && !build.resized && !window.redrawing();
      let (pass, mut full) = self.pass.get();
      build.pass = pass + 1;
      let touched = touched.filter(|_| !build.resized && !window.redrawing());
      let mut marks = self.touched.borrow_mut();
      marks.resize(doc.nodes.len(), 0);
      match touched {
        Some(touched) => (touched.into_iter()).for_each(|id| {
          if let Some(mark) = marks.get_mut(id) {
            *mark = build.pass;
          }
        }),
        None => full = build.pass,
      }
      self.pass.set((build.pass, full));
      kept.0 = frame;
    }
    #[cfg(debug_assertions)]
    let zone = build.zone.clone();
    let port = build.port;
    renderer::perf::lap(&mut at, renderer::perf::Stage::Prepare);
    let root = element(&build, 0, port, port);
    let lost = super::element::LOST.take();
    if (self.recull.borrow().iter()).any(|(woke, _)| *woke == self.drawn.get()) {
      window.request_animation_frame();
    }
    build.zone = None;
    let (mut overlay, transition) = page::overlay(&build, &backdrops);
    overlay.extend(self.runtime.clone().popup().map(Into::into));
    if !same {
      patch::patch(&build, window);
    }
    patch::place(
      &build,
      window,
      #[cfg(debug_assertions)]
      zone,
      #[cfg(debug_assertions)]
      port,
    );
    drop(build);
    let mut reads = reads.into_inner();
    reads.clear();
    *self.reads.borrow_mut() = reads;
    for (node, light) in children.into_iter().rev() {
      lists.insert(node, doc.nodes.compose_children(node, light));
    }
    *self.composed.borrow_mut() = lists;
    let (repass, lost) = {
      let mut store = self.store.borrow_mut();
      if super::paint::cursor::waiting() {
        super::paint::cursor::load(&store.app.assets);
      }
      let dom = store.state(self.id);
      let lost = lost & !dom.lost;
      dom.lost |= lost;
      // Decodes that the build started, or that ended during it.
      if !self.waits.borrow().is_empty()
        && super::paint::background::wake_waits(self, &doc, dom, window)
      {
        window.redraw();
      }
      for id in dom.styles.unanchored.drain(..) {
        window.suppress_anchoring(id);
      }
      #[cfg(debug_assertions)]
      if let Some(fresh) = &fresh {
        let fresh: rustc_hash::FxHashSet<usize> = fresh.iter().copied().collect();
        assert!(
          info
            .iter()
            .enumerate()
            .all(|(id, info)| info.flags & PER_FRAME == 0 || fresh.contains(&id)),
          "per-frame flags outside `fresh`"
        );
      }
      dom.layout.cull.info = info;
      dom.layout.cull.fresh = fresh;
      dom.layout.cull.visible = visible;
      dom.layout.measurements = measured.into_inner();
      motion::restore(
        dom,
        &mut styles,
        restore,
        restore_pseudos,
        lengths,
        relayouts,
      );
      dom.layout.cull.seen = Some((seen.0, seen.1, styles.clone()));
      if taken {
        dom.styles.computed = Some(styles);
      }
      if !left.is_empty() {
        dom.interaction.top_layer.retain(|id| !left.contains(id));
        for id in left {
          if let Some(node) = doc.nodes.edit(id) {
            node.state &= !crate::dom::LEAVING;
          }
        }
        dom.styles.invalidate();
      }
      // Allow at most one extra pass per frame to bound container-query resize loops.
      let changed = dom.update_containers(&doc);
      let repass = changed && !dom.layout.container_pass;
      dom.layout.container_pass = repass;
      if let Some(page) = store.pages.get_mut(&self.id) {
        page.doc = doc;
      }
      (repass, lost)
    };
    if lost != 0 {
      let kinds = [
        (
          super::element::LOST_DEEP,
          "Elements more than 256 levels deep are not drawn.",
        ),
        (
          super::element::LOST_STACK,
          "Elements too deep for the stack are not drawn, with all their children.",
        ),
      ];
      let kinds = kinds.iter().filter(|(kind, _)| lost & kind != 0);
      self
        .runtime
        .lint(kinds.map(|(_, text)| text.to_string()).collect());
    }
    if repass {
      window.rebuild();
    }
    #[cfg(debug_assertions)]
    if self.reflowing.get()
      && let Ok(store) = self.store.try_borrow()
      && let Some(dom) = store.page_state(self.id)
    {
      *self.mirrored.borrow_mut() = Some(mirrored(dom));
    }
    if !events.is_empty() {
      // Events of scroll-driven animations at the first frames of a page stalled its frames when they ran
      // inside the frame, so pages with scroll timelines run them after it.
      if self.reflowing.get() || scrolls {
        let runtime = self.runtime.clone();
        cx.defer(move |cx| runtime.animation_events(events, cx));
      } else {
        self.runtime.animation_events(events, cx);
        window.restart();
      }
    }
    if !window.redrawing() && !self.reflowing.get() && !repass {
      self.runtime.clone().queue_layout(window);
    }
    renderer::perf::lap(&mut at, renderer::perf::Stage::Build);
    page::node(
      self,
      viewport,
      pointer_events,
      root,
      overlay,
      [autos, anchored, transition],
    )
  }
}

// Warning: out of `render_page`, as code there changes how the build of each element compiles.
#[inline(never)]
fn unread(view: &ViewState, state: &crate::render::PageState, window: &mut Window) {
  // Prepaint moves the boxes for scrolls, and puts back the mirror that user scrolls moved.
  let geometry = &state.geometry;
  if !geometry.scroll_shifts.is_empty()
    || geometry.mirror.moved()
    || state.layout.cull.reskipped
    || state.layout.containers_changed
    || state.styles.motion.scrolls
    || !geometry.scroll.values().all(renderer::ScrollRef::rests)
  {
    window.need_prepaint();
  }
  if !view.reflowing.get() {
    crate::host::context::UNPAINTED.with_borrow_mut(|pages| pages.retain(|&id| id != view.id));
  }
}

// What scripts read of the page from the last prepaint, as text for a debug check.
#[cfg(debug_assertions)]
pub(super) fn mirrored(dom: &crate::render::PageState) -> Vec<String> {
  let geometry = &dom.geometry;
  let sorted = |mut list: Vec<String>| {
    list.sort_unstable();
    list
  };
  let mut out = geometry.mirror.debug_slots();
  out.extend(sorted(
    (geometry.fragments.iter())
      .map(|(id, parts)| format!("fragments {id} {parts:?}"))
      .collect(),
  ));
  out.extend(sorted(
    (geometry.pieces.iter())
      .map(|(id, parts)| format!("pieces {id} {parts:?}"))
      .collect(),
  ));
  out.extend(sorted(
    (geometry.shapes.iter())
      .map(|(id, shape)| format!("shapes {id} {shape:?}"))
      .collect(),
  ));
  out.extend(sorted(
    (geometry.text_transforms.iter())
      .map(|(id, text)| format!("text {id} {:?} {:?}", text.bounds, text.parts))
      .collect(),
  ));
  out.extend(sorted(
    (dom.layout.blocks.iter())
      .map(|(id, block)| format!("block {id} {block:?}"))
      .collect(),
  ));
  out
}
