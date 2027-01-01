use super::super::element::margin::viewport_overflow;
use super::super::layout::cull;
use super::super::paint::{background, spacer};
use super::super::{PageState, ViewState, layout};
use super::Cx;
use crate::css;
use crate::css::properties::{Display, Overflow, Position, Prop};
use crate::dom::Document;
use crate::style;
use crate::style::ComputedStyles;
use std::{rc::Rc, sync::Arc};

pub(super) fn in_view(
  bounds: &crate::dom::LayoutMirror,
  [width, height]: [f32; 2],
  id: usize,
  mut clips: impl Iterator<Item = (usize, [bool; 2])>,
) -> bool {
  let Some(&[x, y, w, h]) = bounds.get(&id).filter(|rect| rect[2] > 0. && rect[3] > 0.) else {
    return true;
  };
  let pad = w.max(h) / 2.;
  let [left, top, right, bottom] = [x - pad, y - pad, x + w + pad, y + h + pad];
  let overlaps = |[a, b, c, d]: [f32; 4], [horizontal, vertical]: [bool; 2]| {
    (!horizontal || left.max(a) < right.min(a + c)) && (!vertical || top.max(b) < bottom.min(b + d))
  };
  overlaps([0., 0., width, height], [true; 2])
    && clips.all(|(clip, axes)| bounds.get(&clip).is_none_or(|&rect| overlaps(rect, axes)))
}

// The box whose view decides whether an animation of `id` can park: the box itself, or for an animation that moves
// the box, the nearest box that clips it on both axes. Returns that box when it is out of view.
pub(super) fn parks(
  doc: &crate::dom::Document,
  styles: &style::ComputedStyles,
  bounds: &crate::dom::LayoutMirror,
  viewport: [f32; 2],
  id: usize,
  moves: bool,
) -> Option<usize> {
  let watched = if moves {
    clips(doc, styles, id)
      .find(|(_, axes)| *axes == [true; 2])?
      .0
  } else {
    id
  };
  (!in_view(bounds, viewport, watched, clips(doc, styles, watched))).then_some(watched)
}

pub(super) fn clips<'a>(
  doc: &'a crate::dom::Document,
  styles: &'a style::ComputedStyles,
  id: usize,
) -> impl Iterator<Item = (usize, [bool; 2])> + 'a {
  let mut node = Some(id);
  std::iter::from_fn(move || {
    loop {
      let child = node?;
      node = doc.nodes[child].parent.filter(|_| {
        !styles.values[child]
          .position()
          .is_some_and(Position::is_absolute)
      });
      let parent = node?;
      let style = &styles.values[parent];
      let axes = style
        .overflow()
        .map(|axis| axis.is_some_and(|value| value != Overflow::Visible));
      if axes != [false; 2]
        && !viewport_overflow(doc, styles, parent)
        && style
          .display()
          .is_some_and(|value| !matches!(value, Display::Inline | Display::Contents))
      {
        return Some((parent, axes));
      }
    }
  })
}

// Returns whether the walk changed by a patch that kept the lists of cells, canvases and iframes.
pub(super) fn walk(
  doc: &crate::dom::Document,
  dom: &mut crate::render::PageState,
  styles: &style::ComputedStyles,
) -> bool {
  let serial = dom.layout.cull.walk.serial;
  let cull = &mut dom.layout.cull;
  if !cull
    .walk
    .update(doc, &styles.children, Some(&dom.styles.walk))
  {
    if cull.parents.len() < doc.nodes.len() {
      cull.parents.resize(doc.nodes.len(), u32::MAX);
      cull.kinds.resize(doc.nodes.len(), 0);
    }
    return false;
  }
  let kind = |id: usize| match doc.nodes[id].tag.as_str() {
    // Rows show when anything in them shows, as an anonymous cell can hold text or a block.
    _ if style::role(styles, id) == style::CELL
      || doc.nodes[id]
        .parent
        .is_some_and(|row| (style::ROW..=style::FOOTER).contains(&style::role(styles, row))) =>
    {
      1
    }
    "canvas" => 2,
    "iframe" => 3,
    _ => 0,
  };
  let patched = cull.parents.len() == cull.kinds.len()
    && cull.kinds.len() <= doc.nodes.len()
    && cull.walk.since(serial).is_some_and(|touched| {
      touched.iter().all(|&id| {
        let id = id as usize;
        cull.kinds.get(id) != Some(&1) && (!cull.walk.contains(id) || kind(id) != 1)
      })
    });
  if patched {
    cull.parents.resize(doc.nodes.len(), u32::MAX);
    cull.kinds.resize(doc.nodes.len(), 0);
    let mut media = false;
    for &id in cull.walk.since(serial).into_iter().flatten() {
      let id = id as usize;
      let parent = cull.walk.parent(id);
      cull.parents[id] = parent.unwrap_or(u32::MAX);
      let new = parent.map_or(0, |_| kind(id));
      let old = std::mem::replace(&mut cull.kinds[id], new);
      media |= old != 0 || new != 0;
      if old != new {
        match new {
          2 => cull.canvases.push(id),
          3 => cull.iframes.push(id),
          _ => {}
        }
      }
    }
    // Media lists follow walk order, but unlike table cells they don't change ancestor visibility.
    if media {
      for (kind, list) in [(2, &mut cull.canvases), (3, &mut cull.iframes)] {
        list.retain(|&id| cull.kinds[id] == kind);
        list.sort_unstable_by_key(|&id| cull.walk.place(id));
      }
    }
  }
  if patched && !cfg!(debug_assertions) {
    return true;
  }
  if !patched {
    renderer::count!(FullLists);
  }
  let mut parents = vec![u32::MAX; doc.nodes.len()];
  let mut kinds = vec![0; doc.nodes.len()];
  let mut lists = [const { Vec::new() }; 3];
  for &(id, parent) in cull.walk.order().iter() {
    let id = id as usize;
    parents[id] = parent;
    kinds[id] = kind(id);
    if kinds[id] != 0 {
      lists[usize::from(kinds[id]) - 1].push(id);
    }
  }
  let [cells, canvases, iframes] = lists;
  assert!(
    !patched
      || (&parents, &kinds, &cells, &canvases, &iframes)
        == (
          &cull.parents,
          &cull.kinds,
          &cull.cells,
          &cull.canvases,
          &cull.iframes
        ),
    "patched walk lists differ"
  );
  (cull.parents, cull.kinds) = (parents, kinds);
  (cull.cells, cull.canvases, cull.iframes) = (cells, canvases, iframes);
  patched
}

fn visibility(
  doc: &crate::dom::Document,
  dom: &crate::render::PageState,
  styles: &style::ComputedStyles,
) -> Vec<bool> {
  let mut visible = vec![false; doc.nodes.len()];
  for &(node, parent) in dom.layout.cull.walk.order().iter() {
    let node = node as usize;
    if parent != u32::MAX
      && (!visible[parent as usize]
        || cull::skipping(doc, &dom.layout, styles, parent as usize, true))
    {
      continue;
    }
    let style = &styles.values[node];
    visible[node] = !match dom.layout.layout_nodes.get(node).and_then(Option::as_ref) {
      Some(old) if Rc::ptr_eq(&old.style, style) => old.flags & cull::HIDDEN != 0,
      _ => style.display() == Some(Display::None),
    };
  }
  for &node in &dom.layout.cull.cells {
    if visible[node] {
      let mut parent = doc.nodes[node].parent;
      while let Some(id) = parent.filter(|&id| {
        !visible[id] && (style::ROW..=style::FOOTER).contains(&style::role(styles, id))
      }) {
        visible[id] = true;
        parent = doc.nodes[id].parent;
      }
    }
  }
  visible
}

// Whether a node shows. The hidden node of a `::before` or `::after` shows with its element.
pub(super) fn shown(doc: &Document, visible: &[bool], id: usize) -> bool {
  match visible.get(id) {
    Some(true) => true,
    _ => {
      doc.pseudo_index(id) != 0
        && doc.nodes[id]
          .parent
          .is_some_and(|parent| visible.get(parent) == Some(&true))
    }
  }
}

pub(super) fn drop_hidden_images(
  doc: &Document,
  dom: &mut crate::render::PageState,
  visible: &[bool],
  styles: &style::ComputedStyles,
  mut release: impl FnMut(Arc<renderer::RenderImage>),
) {
  let visible = |id: usize| shown(doc, visible, id);
  dom.rasters.svgs.retain(|id, (_, image, _)| {
    visible(*id) || {
      if Arc::strong_count(image) == 1 {
        release(image.clone());
      }
      false
    }
  });
  (dom.rasters.svg_trees).retain(|id, _| visible(*id));
  dom.rasters.masks.retain(|&(id, slot), (_, image)| {
    let masked = |style: &css::properties::Style, props: &[Prop]| {
      props
        .iter()
        .find_map(|&prop| style.get(prop))
        .is_some_and(|value| !value.is_empty() && value != "none")
    };
    let images = [Prop::MASK_IMAGE, Prop::WEBKIT_MASK_IMAGE];
    visible(id)
      && match slot {
        // A clip path shape also makes a mask of the box.
        0 => styles.values.get(id).is_some_and(|style| {
          masked(style, &images) || masked(style, &[Prop::CLIP_PATH, Prop::WEBKIT_CLIP_PATH])
        }),
        _ => styles
          .generated(id)
          .and_then(|pseudos| pseudos.get(usize::from(slot) - 1))
          .is_some_and(|style| masked(style, &images)),
      }
      || {
        // Boxes with the same mask share its image.
        if let Some(image) = image
          && Arc::strong_count(image) == 1
        {
          release(image.clone());
        }
        false
      }
  });
  for (id, canvas) in &dom.media.canvases {
    if canvas.present && !visible(*id) {
      release(canvas.image.clone());
    }
  }
  // Control rasters use layer usize::MAX minus control kind.
  dom.rasters.backgrounds.retain(|&(id, layer), (_, image)| {
    // A grouped tile stays while boxes hold it.
    let keep = if id == usize::MAX {
      Arc::strong_count(image) > 1
    } else if layer > usize::MAX - 64 {
      visible(id)
        && match layer.checked_sub(background::BORDER_IMAGE) {
          Some(slot) if slot < 8 => match slot {
            0 => styles.values.get(id).map(|style| &**style),
            _ => styles
              .generated(id)
              .and_then(|pseudos| pseudos.get(slot - 1)),
          }
          .and_then(|style| style.get(Prop::BORDER_IMAGE_SOURCE))
          .is_some_and(|value| value != "none"),
          _ => true,
        }
    } else {
      let image = |style: Option<&crate::css::properties::Style>, prop| {
        style
          .and_then(|style| style.get(prop))
          .is_some_and(crate::css::value::image::holds_image)
      };
      visible(id)
        && match layer / background::LAYERS {
          // The parts of a `box-decoration-break: clone` box, of the element or of a pseudo-element.
          slot @ background::CLONE_SLOT.. => match (slot - background::CLONE_SLOT) % 3 {
            0 => styles.values.get(id).map(|style| &**style),
            pseudo => styles
              .generated(id)
              .and_then(|pseudos| pseudos.get(pseudo - 1)),
          }
          .and_then(|style| style.get(Prop::BACKGROUND_IMAGE))
          .is_some_and(|value| value != "none"),
          slot @ background::CONTENT_SLOT.. => match (slot - background::CONTENT_SLOT) / 16 {
            2 => {
              image(
                styles.values.get(id).map(|style| &**style),
                Prop::LIST_STYLE_IMAGE,
              ) || image(
                (styles.extras(id).text.as_ref()).and_then(|pseudos| pseudos[0].as_ref()),
                Prop::CONTENT,
              )
            }
            // An image in the `content` of the element itself.
            3 => image(styles.values.get(id).map(|style| &**style), Prop::CONTENT),
            pseudo => image(
              styles.generated(id).and_then(|pseudos| pseudos.get(pseudo)),
              Prop::CONTENT,
            ),
          },
          slot => match slot {
            // The root also paints the canvas background of the body.
            0 if doc.nodes[id].tag == "html" => {
              background::canvas_source(doc, styles).map(|source| &*styles.values[source])
            }
            0 => styles.values.get(id).map(|style| &**style),
            3 => styles.extras(id).backdrop.as_deref(),
            slot => styles
              .generated(id)
              .and_then(|pseudos| pseudos.get(slot - 1)),
          }
          .and_then(|style| style.get(Prop::BACKGROUND_IMAGE))
          .is_some_and(|value| value != "none"),
        }
    };
    if !keep && Arc::strong_count(image) == 1 {
      release(image.clone());
    }
    keep
  });
  let backgrounds = &dom.rasters.backgrounds;
  dom
    .rasters
    .layer_sources
    .retain(|key, _| backgrounds.contains_key(key));
  // A mutable access takes a new revision, and paint checks the bitmaps again.
  if (dom.rasters.bitmaps.values()).any(|image| Arc::strong_count(image) == 1) {
    dom.rasters.bitmaps.retain(|_, image| {
      Arc::strong_count(image) > 1 || {
        release(image.clone());
        false
      }
    });
  }
  dom.rasters.controls.retain(|_, image| {
    Arc::strong_count(image) > 1 || {
      release(image.clone());
      false
    }
  });
}

// Boxes forced to show their contents for a script skip them again in the next frame.
pub(super) fn wake(
  view: &Rc<ViewState>,
  doc: &Document,
  dom: &mut PageState,
  styles: &ComputedStyles,
) {
  let mut waking = std::mem::take(&mut dom.layout.measurements.waking);
  if !view.reflowing.get() {
    waking.extend(dom.layout.measurements.forced.drain());
  }
  if !waking.is_empty() {
    let mut nodes = rustc_hash::FxHashSet::default();
    for id in waking {
      let path: Vec<_> = std::iter::successors(Some(id), |&node| {
        crate::dom::tree::flat_parent(doc, styles, node)
      })
      .collect();
      for node in path {
        if let Some(info) = dom.layout.cull.info.get_mut(node) {
          info.flags &= !cull::SHOWN;
        }
        nodes.insert(node);
      }
      // The boxes inside kept records of the other state, like the boxes of nested `auto` boxes.
      let mut pending = doc
        .nodes
        .get(id)
        .map_or_else(Vec::new, |node| node.children.clone());
      while let Some(node) = pending.pop() {
        nodes.insert(node);
        pending.extend(&doc.nodes[node].children);
        pending.extend(dom.tree.shadows.get(&node));
      }
    }
    spacer::reskip(view, dom, &nodes);
  }
}

// The nodes that show, the list of the last frame when all nodes were visited again, and the nodes that a
// patched walk showed or hid.
pub(super) fn update(
  doc: &Document,
  dom: &mut PageState,
  styles: &ComputedStyles,
  last: Option<&(u64, Option<usize>, Rc<ComputedStyles>)>,
  same: bool,
  walked: &Rc<Vec<(u32, u32)>>,
  serial: u64,
) -> (Vec<bool>, Option<Vec<bool>>, Vec<usize>) {
  let mut visible = std::mem::take(&mut dom.layout.cull.visible);
  let mut previous = None;
  let patched = !same && walk(doc, dom, styles);
  let none = |style: &Rc<css::properties::Style>| style.display() == Some(Display::None);
  let skips = |id: usize, style: &Rc<css::properties::Style>| {
    let value = style.get(Prop::CONTENT_VISIBILITY);
    let tag = doc.nodes.get(id).map_or("", |node| node.tag.as_str());
    (
      cull::skippable(tag, style),
      value == Some("hidden"),
      value == Some("auto"),
    )
  };
  let rewalked = !dom.layout.cull.walk.holds(walked);
  // A patched walk changes the visibility of the nodes it touched only. Table cells also show their rows,
  // so their lists must be the same.
  let touched = dom.layout.cull.walk.since(serial).filter(|_| patched);
  // A `content-visibility: auto` box that shows or skips its contents shows or hides all nodes in it.
  let reskipped = std::mem::take(&mut dom.layout.cull.reskipped);
  // The nodes that got or lost `display: none` or skip their contents in another way. The nodes in them show or
  // hide, but a table cell in them also shows its rows.
  let mut styled = Vec::new();
  let steady = !reskipped
    && (same
      || dom.layout.cull.cascaded
        && (!rewalked || touched.is_some())
        && last.as_ref().is_some_and(|(.., computed)| {
          // Hidden pseudo-element nodes show with their elements.
          (styles.values.differing(&computed.values).flatten()).all(|id| {
            let (Some(old), Some(new)) = (computed.values.get(id), styles.values.get(id)) else {
              return computed.values.get(id).is_none();
            };
            if !Rc::ptr_eq(old, new)
              && doc.pseudo_index(id) == 0 && (none(old) != none(new) || skips(id, old) != skips(id, new)) {
              styled.push(id);
            }
            true
          })
        })
        // The rows that a cell in such a node shows are in it too, unless the node is a cell or in a row.
        && styled
          .iter()
          .all(|&id| dom.layout.cull.kinds.get(id) != Some(&1)));
  // The nodes that a patched walk showed or hid.
  let mut flips = Vec::new();
  if steady {
    let start = visible.len();
    if start < doc.nodes.len() {
      visible.resize(doc.nodes.len(), false);
      dom
        .geometry
        .mirror
        .hide(&visible, &[], start..visible.len());
    }
    let walk = &dom.layout.cull.walk;
    let mut placed: Vec<(u32, u32)> = Vec::new();
    for &id in &styled {
      if let Some(at) = walk.place(id) {
        placed.extend((at..at + walk.span(id) as u32).map(|at| (at, walk.order()[at as usize].0)));
      }
    }
    for &id in touched.into_iter().flatten() {
      match walk.place(id as usize) {
        Some(at) => placed.push((at, id)),
        None if visible[id as usize] => {
          visible[id as usize] = false;
          flips.push(id as usize);
        }
        None => {}
      }
    }
    placed.sort_unstable();
    placed.dedup();
    let mut cells = Vec::new();
    for (at, id) in placed {
      let (id, parent) = (id as usize, walk.order()[at as usize].1);
      let style = &styles.values[id];
      let shown = (parent == u32::MAX
        || visible[parent as usize]
          && !cull::skipping(doc, &dom.layout, styles, parent as usize, true))
        && !match dom.layout.layout_nodes.get(id).and_then(Option::as_ref) {
          Some(old) if Rc::ptr_eq(&old.style, style) => old.flags & cull::HIDDEN != 0,
          _ => none(style),
        };
      if visible[id] != shown {
        visible[id] = shown;
        flips.push(id);
      }
      if style::role(styles, id) == style::CELL {
        cells.push(id);
      }
    }
    // As in the full pass, rows and row groups out of the walk show only when a cell in them shows.
    let grouping = |id: usize| (style::ROW..=style::FOOTER).contains(&style::role(styles, id));
    let mut rows = Vec::new();
    for &cell in &cells {
      let mut parent = doc.nodes[cell].parent;
      while let Some(row) = parent.filter(|&row| grouping(row) && !walk.contains(row)) {
        rows.push(row);
        parent = doc.nodes[row].parent;
      }
    }
    rows.sort_unstable();
    rows.dedup();
    let old: Vec<bool> = (rows.iter())
      .map(|&row| std::mem::replace(&mut visible[row], false))
      .collect();
    for cell in cells {
      let mut parent = doc.nodes[cell].parent.filter(|_| visible[cell]);
      while let Some(row) = parent.filter(|&row| !visible[row] && grouping(row)) {
        visible[row] = true;
        parent = doc.nodes[row].parent;
      }
    }
    flips.extend(
      (rows.into_iter().zip(old)).filter_map(|(row, old)| (visible[row] != old).then_some(row)),
    );
    for &id in &flips {
      dom.geometry.mirror.show(id, visible[id]);
    }
  } else {
    renderer::count!(FullVisibility);
    if renderer::perf::counting() {
      if reskipped {
        renderer::count!(VisReskipped);
      } else if !dom.layout.cull.cascaded {
        renderer::count!(VisUncascaded);
      } else if rewalked && touched.is_none() {
        renderer::count!(VisRewalked);
      } else if last.is_none() {
        renderer::count!(VisNoLast);
      } else {
        renderer::count!(VisFlipped);
      }
    }
    previous = Some(std::mem::replace(
      &mut visible,
      visibility(doc, dom, styles),
    ));
    dom.layout.cull.cascaded = true;
  }
  #[cfg(debug_assertions)]
  if steady && !same {
    assert!(
      visible == visibility(doc, dom, styles),
      "kept visibility differs"
    );
  }
  (visible, previous, flips)
}

// Clear node-ID caches for hidden or removed nodes here, and freed nodes in dom.release. New nodes
// can reuse their IDs.
// After its upload, an `<img>` file has its pixels only in a tile. The tile goes when each box of the file is more
// than two window sizes away, and the file decodes again when a box comes within one window size, so a scroll back
// finds it decoded. A decode that the window has not uploaded yet goes too. Returns the images to decode again.
pub(super) fn drop_far_images(
  dom: &mut PageState,
  viewport: renderer::Size<renderer::Pixels>,
  has: impl Fn(&renderer::RenderImage) -> bool,
  mut release: impl FnMut(Arc<renderer::RenderImage>),
) -> Vec<(usize, [u32; 2])> {
  let media = &mut dom.media;
  let mut decode = Vec::new();
  if media.stubs.is_empty() && media.fresh.is_empty() {
    return decode;
  }
  let place = |id: usize| dom.geometry.mirror.get(&id).copied();
  let within = |id: usize, margin: f32| {
    place(id).is_some_and(|rect| !super::super::element::svg::far(Some(rect), viewport, margin))
  };
  let (images, stubs) = (&mut media.images, &mut media.stubs);
  let tracked = |id: usize, image: &renderer::RenderImage| {
    media.files.contains_key(&id)
      && !media.animations.contains_key(&id)
      && (stubs.contains_key(&image.id) || !image.is_dropped() && media.fresh.contains(&id))
  };
  // By file: whether a box is within two window sizes.
  let mut kept = rustc_hash::FxHashMap::<u64, bool>::default();
  for (&id, image) in images.iter() {
    if tracked(id, image) {
      *kept.entry(image.id).or_default() |= within(id, 2.);
    }
  }
  let mut stubbed = Vec::new();
  for (&id, image) in images.iter() {
    match kept.get(&image.id) {
      Some(false) if !image.is_dropped() => stubbed.push(id),
      Some(false) if has(image) => release(image.clone()),
      Some(true) if image.is_dropped() && !has(image) && within(id, 1.) => {
        decode.push((
          id,
          [image.size().width, image.size().height].map(|side| side as u32),
        ));
      }
      _ => {}
    }
  }
  // Only a replaced image takes a new revision of the map, so frames that drop nothing leave paint unchecked.
  for id in stubbed {
    let image = images.get_mut(&id).unwrap();
    *image = Arc::new(image.without_bytes());
    stubs.insert(image.id, Arc::downgrade(image));
  }
  decode
}

pub(super) fn forget(
  cx: &Cx,
  dom: &mut PageState,
  styles: &ComputedStyles,
  flips: Vec<usize>,
  flipped: bool,
  window: &mut renderer::Window,
) {
  // The sweeps of the caches run after a change and in the frame after it, which drops the boxes of that change, or
  // after a scroll of half the window.
  let viewport = window.viewport_size();
  let scroll = (dom.geometry.scroll.get(&0)).map_or([0.; 2], |handle| {
    let at = handle.offset();
    [at.x.0, at.y.0]
  });
  let changed = (
    styles.pass,
    cx.doc.nodes.latest(),
    [viewport.width.0, viewport.height.0],
  );
  let (last, last_scroll, again) = dom.swept;
  let fresh = flipped || !flips.is_empty() || last != changed;
  let far_scroll = (0..2).any(|axis| {
    (scroll[axis] - last_scroll[axis]).abs() > [viewport.width.0, viewport.height.0][axis] / 2.
  });
  if fresh || again || far_scroll {
    dom.swept = (changed, scroll, fresh);
    // An animation goes with the last box that draws its file.
    let mut animations = cx.view.animations.borrow_mut();
    if !animations.is_empty() {
      animations.retain(|file, animation| {
        (dom.rasters.bitmaps.get(file))
          .is_some_and(|image| Arc::strong_count(image) > 1 + usize::from(animation.shows(image)))
      });
    }
    drop(animations);
    drop_hidden_images(cx.doc, dom, cx.visible, styles, |image| {
      window.release_image(image)
    });
    // Paint skips boxes far outside the window, so their SVG rasters go here. A box rasters again when it
    // comes within one window size. A far spill draws near the window, so its raster stays.
    let far = |id: usize| {
      !dom.layout.cull.spills.contains(&id)
        && crate::render::element::svg::far(dom.geometry.mirror.get(&id).copied(), viewport, 2.)
    };
    dom.rasters.svgs.retain(|&id, (_, image, _)| {
      !far(id) || {
        if Arc::strong_count(image) == 1 {
          window.release_image(image.clone());
        }
        false
      }
    });
    dom.rasters.svg_trees.retain(|&id, _| !far(id));
    cx.view
      .mask_sources
      .borrow_mut()
      .retain(|key, _| dom.rasters.masks.contains_key(key));
  }
  let has = |image: &renderer::RenderImage| window.has_image(image);
  let mut released = Vec::new();
  let decode = drop_far_images(dom, viewport, has, |image| released.push(image));
  for image in released {
    window.release_image(image);
  }
  for (id, size) in decode {
    dom.media.redecode(id, size);
  }
  let hidden: rustc_hash::FxHashSet<usize> =
    flips.into_iter().filter(|&id| !cx.shown(id)).collect();
  {
    let view = cx.view;
    let (mut svgs, mut kept, mut patches, mut outs, mut fields, mut fades) = (
      view.svgs.borrow_mut(),
      view.kept.borrow_mut(),
      view.patches.borrow_mut(),
      view.outs.borrow_mut(),
      view.fields.borrow_mut(),
      view.fades.borrow_mut(),
    );
    let layout = &mut dom.layout;
    for &id in &hidden {
      kept.remove(&id);
      if !svgs.is_empty() {
        svgs.remove(&id);
      }
      if !patches.is_empty() {
        patches.remove(&id);
      }
      if !outs.is_empty() {
        outs.remove(&id);
      }
      if !fields.is_empty() {
        fields.remove(&id);
      }
      if !fades.is_empty() {
        fades.remove(&id);
      }
      if !layout.containers.is_empty() {
        layout.containers.remove(&id);
      }
      if !layout.scroll_states.is_empty() {
        layout.scroll_states.remove(&id);
      }
      if !layout.blocks.is_empty() {
        layout.blocks.remove(&id);
      }
    }
  }
  if !hidden.is_empty() {
    cx.view
      .decoding
      .borrow_mut()
      .retain(|_, (node, _)| !hidden.contains(node));
  }
  if flipped {
    cx.view.svgs.borrow_mut().retain(|&id, _| cx.shown(id));
    cx.view.kept.borrow_mut().retain(|&id, _| cx.shown(id));
    cx.view.patches.borrow_mut().retain(|&id, _| cx.shown(id));
    cx.view.outs.borrow_mut().retain(|&id| cx.shown(id));
    cx.view.fields.borrow_mut().retain(|&id, _| cx.shown(id));
    cx.view.fades.borrow_mut().retain(|&id, _| cx.shown(id));
    cx.view
      .decoding
      .borrow_mut()
      .retain(|_, (id, _)| cx.shown(*id));
    dom.layout.containers.retain(|&id, _| cx.shown(id));
    dom.layout.scroll_states.retain(|&id, _| cx.shown(id));
    dom.layout.blocks.retain(|&id, _| cx.shown(id));
  }
  {
    let mut reach = cx.view.reach.borrow_mut();
    if reach.len() > cx.doc.nodes.len() {
      reach.truncate(cx.doc.nodes.len());
      reach.shrink_to_fit();
    }
  }
  // The boxes around an `<svg>` whose spill changed build again, so spacers follow its flags.
  for id in std::mem::take(&mut dom.layout.cull.respilled) {
    let mut kept = cx.view.kept.borrow_mut();
    let mut node = Some(id).filter(|&id| id < cx.doc.nodes.len());
    while let Some(id) = node {
      kept.remove(&id);
      node = crate::dom::tree::flat_parent(cx.doc, styles, id);
    }
  }
  if cx.view.focused.replace(dom.interaction.focus) != dom.interaction.focus
    && let Some(focus) = dom.interaction.focus.filter(|&id| id < cx.doc.nodes.len())
  {
    let mut kept = cx.view.kept.borrow_mut();
    let mut node = Some(focus);
    while let Some(id) = node {
      kept.remove(&id);
      node = crate::dom::tree::flat_parent(cx.doc, styles, id);
    }
  }
  if !cx.same {
    let unscrolled: Vec<usize> = dom
      .geometry
      .scroll
      .keys()
      .copied()
      .filter(|&id| {
        cx.shown(id)
          && id != 0
          && !layout::size::text_field(&cx.doc.nodes[id], &styles.values[id])
          && (viewport_overflow(cx.doc, styles, id)
            || styles.values[id]
              .overflow()
              .into_iter()
              .flatten()
              .all(|value| matches!(value, Overflow::Visible | Overflow::Clip)))
      })
      .collect();
    // Pages read offsets from the layout mirror, which only handles write.
    for id in unscrolled {
      dom.geometry.scroll.remove(&id);
      dom.geometry.snaps.remove(&id);
      dom.geometry.turned.remove(&id);
      dom.geometry.mirror.unscroll(id);
    }
  }
}

impl ViewState {
  // Parked animations come back when their boxes come into view.
  pub(crate) fn wake_parked(&self, window: &mut renderer::Window) {
    let parked = self.parked.take();
    let size = window.viewport_size();
    if !parked.is_empty()
      && self.store.try_borrow().is_ok_and(|store| {
        store.page_state(self.id).is_some_and(|dom| {
          parked.iter().any(|(id, clips)| {
            in_view(
              &dom.geometry.mirror,
              [f32::from(size.width), f32::from(size.height)],
              *id,
              clips.iter().copied(),
            )
          })
        })
      })
    {
      window.request_animation_frame();
    }
  }
}

#[cfg(test)]
mod tests {
  use super::super::super::raster;
  use super::*;

  #[test]
  fn boxes_out_of_view_or_in_closed_clips_are_not_in_view() {
    let mut doc = crate::dom::Document::parse(
      "<div id=panel style='height:0;overflow:hidden'><i id=a></i><i id=b style='position:absolute'></i></div><b id=c></b><span style='overflow:hidden'><b id=d></b></span>",
    );
    let styles = crate::render::PageState::default().restyle(&mut doc, [800., 600.]);
    let id = |name: &str| {
      (0..doc.nodes.len())
        .find(|&id| {
          doc.nodes[id]
            .attrs
            .get("id")
            .is_some_and(|value| value == name)
        })
        .unwrap()
    };
    let mut bounds = crate::dom::LayoutMirror::default();
    let check = |bounds: &crate::dom::LayoutMirror, name| {
      in_view(
        bounds,
        [800., 600.],
        id(name),
        clips(&doc, &styles, id(name)),
      )
    };
    assert!(check(&bounds, "a"));
    bounds.insert(id("panel"), [0., 0., 800., 0.]);
    for name in ["a", "b", "c", "d"] {
      bounds.insert(id(name), [10., 10., 16., 16.]);
    }
    assert_eq!(
      ["a", "b", "c", "d"].map(|name| check(&bounds, name)),
      [false, true, true, true]
    );
    bounds.insert(id("panel"), [0., 0., 800., 40.]);
    bounds.insert(id("c"), [10., 620., 16., 16.]);
    assert!(check(&bounds, "a") && !check(&bounds, "c"));
    bounds.insert(id("c"), [10., 600., 16., 0.]);
    assert!(check(&bounds, "c"));
  }

  #[test]
  fn moving_boxes_park_on_the_box_that_clips_them_on_both_axes() {
    let mut doc = crate::dom::Document::parse(
      "<div id=track style='overflow:hidden'><i id=a></i><i id=b style='position:absolute'></i></div><p id=row style='overflow-x:hidden'><i id=c></i></p>",
    );
    let styles = crate::render::PageState::default().restyle(&mut doc, [800., 600.]);
    let id = |name: &str| {
      (0..doc.nodes.len())
        .find(|&id| {
          doc.nodes[id]
            .attrs
            .get("id")
            .is_some_and(|value| value == name)
        })
        .unwrap()
    };
    let mut bounds = crate::dom::LayoutMirror::default();
    for name in ["track", "a", "b", "row", "c"] {
      bounds.insert(id(name), [10., 9000., 100., 4.]);
    }
    let park = |bounds: &crate::dom::LayoutMirror, name, moves| {
      parks(&doc, &styles, bounds, [800., 600.], id(name), moves)
    };
    assert_eq!(park(&bounds, "a", false), Some(id("a")));
    assert_eq!(park(&bounds, "a", true), Some(id("track")));
    // An absolute box can leave the clip, and one clipped axis lets the box move into view on the other.
    assert_eq!(park(&bounds, "b", true), None);
    assert_eq!(park(&bounds, "c", true), None);
    bounds.insert(id("track"), [10., 300., 100., 4.]);
    assert_eq!(park(&bounds, "a", true), None);
  }

  #[test]
  fn a_node_that_gets_or_loses_display_none_shows_or_hides_only_the_nodes_in_it() {
    let mut doc = crate::dom::Document::parse(
      "<div id=a><p><i>x</i></p></div><div id=b><p>y</p></div><p>z</p><div id=c><table><tr><td>t</td></tr></table></div>",
    );
    let id = |doc: &Document, name: &str| {
      (0..doc.nodes.len())
        .find(|&id| {
          doc.nodes[id]
            .attrs
            .get("id")
            .is_some_and(|value| value == name)
        })
        .unwrap()
    };
    let (a, b, c) = (id(&doc, "a"), id(&doc, "b"), id(&doc, "c"));
    let full = || {
      let names = renderer::perf::names().split(' ');
      let at = names
        .clone()
        .position(|name| name == "FullVisibility")
        .unwrap();
      renderer::perf::take()[at]
    };
    let mut dom = crate::render::PageState::default();
    let mut last = None;
    for step in 0..5 {
      let none = || Some(css::sheet::Declarations::parse("display:none"));
      match step {
        0 => doc.nodes[b].inline = none(),
        1 => doc.nodes[a].inline = none(),
        2 => doc.nodes[b].inline = None,
        // A table cell in the node shows its row.
        3 => doc.nodes[c].inline = none(),
        _ => doc.nodes[c].inline = None,
      }
      dom.styles.invalidate();
      let styles = dom.restyle(&mut doc, [800., 600.]);
      let (walked, serial) = (dom.layout.cull.walk.snapshot(), dom.layout.cull.walk.serial);
      full();
      let (visible, ..) = update(
        &doc,
        &mut dom,
        &styles,
        last.as_ref(),
        false,
        &walked,
        serial,
      );
      assert_eq!(full(), u64::from(step == 0), "step {step}");
      let inside = |root: usize| {
        let mut nodes = vec![root];
        let mut at = 0;
        while let Some(&node) = nodes.get(at) {
          nodes.extend(&doc.nodes[node].children);
          at += 1;
        }
        nodes
      };
      assert!(inside(a).iter().all(|&node| visible[node] == (step == 0)));
      assert!(inside(b).iter().all(|&node| visible[node] == (step >= 2)));
      assert!(inside(c).iter().all(|&node| visible[node] == (step != 3)));
      dom.layout.cull.visible = visible;
      last = Some((0, None, styles));
    }
  }

  #[test]
  fn hidden_nodes_release_textures_but_canvases_keep_pixels() {
    let mut doc = crate::dom::Document::parse(
      "<style>p{background-image:linear-gradient(red,blue)}</style><canvas></canvas><p></p><p></p>",
    );
    let mut dom = crate::render::PageState::default();
    let canvas = doc
      .nodes
      .iter()
      .position(|node| node.tag == "canvas")
      .unwrap();
    let paragraphs: Vec<usize> = (0..doc.nodes.len())
      .filter(|&id| doc.nodes[id].tag == "p")
      .collect();
    let [first, second] = [paragraphs[0], paragraphs[1]];
    let styles = dom.restyle(&mut doc, [800., 600.]);
    let mut drawn = raster::canvas::Canvas::new(2, 2).unwrap();
    drawn
      .draw(
        &[4., 7., 21., 0., 0., 2., 2.],
        "#ff0000",
        &[],
        &|_| None,
        None,
        None,
      )
      .unwrap();
    dom.media.canvases.insert(canvas, drawn);
    let image = |size: u32| {
      Arc::new(renderer::RenderImage::new(
        size,
        size,
        vec![0; (size * size * 4) as usize],
      ))
    };
    let shared = image(1);
    dom.rasters.backgrounds.insert(
      (first, 0),
      (
        crate::render::raster::Inputs::new("a".into(), []),
        shared.clone(),
      ),
    );
    dom.rasters.backgrounds.insert(
      (second, 0),
      (
        crate::render::raster::Inputs::new("a".into(), []),
        shared.clone(),
      ),
    );
    dom.rasters.bitmaps.insert("a".into(), shared);
    dom.rasters.backgrounds.insert(
      (second, background::LAYERS),
      (crate::render::raster::Inputs::new("b".into(), []), image(2)),
    );
    // A tiled layer draws a raster of its own, and keeps its decoded source.
    let tile = image(3);
    dom.rasters.bitmaps.insert("t".into(), tile.clone());
    dom.rasters.layer_sources.insert((second, 0), tile);
    let mut released = Vec::new();
    let mut visible = vec![false; doc.nodes.len()];
    (visible[0], visible[second]) = (true, true);
    drop_hidden_images(&doc, &mut dom, &visible, &styles, |image| {
      released.push(image.id)
    });
    assert_eq!(dom.media.canvases[&canvas].pixels.pixels()[0].red(), 255);
    assert_eq!(released.len(), 2);
    assert!(released.contains(&dom.media.canvases[&canvas].image.id));
    assert!(dom.rasters.backgrounds.contains_key(&(second, 0)));
    assert!(!dom.rasters.backgrounds.contains_key(&(first, 0)));
    assert!(
      !dom
        .rasters
        .backgrounds
        .contains_key(&(second, background::LAYERS))
    );
    assert!(dom.rasters.bitmaps.contains_key("t"));
    released.clear();
    for _ in 0..2 {
      drop_hidden_images(&doc, &mut dom, &[], &styles, |image| {
        released.push(image.id)
      });
    }
    assert!(
      dom.rasters.backgrounds.is_empty()
        && dom.rasters.bitmaps.is_empty()
        && dom.rasters.layer_sources.is_empty()
    );
    assert!(dom.media.canvases.contains_key(&canvas));
  }

  #[test]
  fn far_img_files_lose_their_tile_and_decode_again_when_near() {
    use crate::render::media::File;
    let mut dom = crate::render::PageState::default();
    let viewport = renderer::size(renderer::px(400.), renderer::px(300.));
    let stub = |size: u32| {
      Arc::new(
        renderer::RenderImage::new(size, size, vec![0; (size * size * 4) as usize]).without_bytes(),
      )
    };
    let file = (File::Bytes(Arc::from(&b"x"[..])), [8, 8], None);
    // Node 1 is near, node 2 is far and shares a file with node 3 near, node 4 is far, node 5 is a decode that
    // was not uploaded and is far.
    let (shared, far) = (stub(2), stub(3));
    let decoded = Arc::new(renderer::RenderImage::new(4, 4, vec![0; 64]));
    let near = stub(1);
    for (id, image) in [
      (1, &near),
      (2, &shared),
      (3, &shared),
      (4, &far),
      (5, &decoded),
    ] {
      dom.media.images.insert(id, image.clone());
      dom.media.files.insert(id, file.clone());
      dom.media.stubs.insert(image.id, Arc::downgrade(image));
    }
    dom.media.stubs.remove(&decoded.id);
    dom.media.fresh.push(5);
    dom.geometry.mirror.extend([
      (1, [0., 350., 10., 10.]),
      (2, [0., 5000., 10., 10.]),
      (3, [0., 100., 10., 10.]),
      (4, [0., 950., 10., 10.]),
      (5, [0., -2000., 10., 10.]),
    ]);
    let mut released = Vec::new();
    let has = |image: &renderer::RenderImage| image.id != near.id;
    let decode = drop_far_images(&mut dom, viewport, has, |image| released.push(image.id));
    assert_eq!(released, [far.id]);
    assert_eq!(decode, [(1, [1, 1])]);
    assert!(dom.media.images[&5].is_dropped());
    assert!(dom.media.stubs.contains_key(&decoded.id));
  }

  #[test]
  fn masks_release_their_image_when_the_box_has_no_mask() {
    let doc = crate::dom::Document::parse(
      "<i style='mask-image:url(m.png)'></i><b style='clip-path:circle()'></b><u></u>",
    );
    let mut dom = crate::render::PageState::default();
    let styles = dom.restyle(&mut doc.clone(), [800., 600.]);
    let ids = ["i", "b", "u"].map(|tag| doc.nodes.iter().position(|node| node.tag == tag).unwrap());
    for id in ids {
      let image = Arc::new(renderer::RenderImage::new(1, 1, vec![0; 4]));
      dom
        .rasters
        .masks
        .insert((id, 0), (Default::default(), Some(image)));
    }
    let mut released = Vec::new();
    drop_hidden_images(
      &doc,
      &mut dom,
      &vec![true; doc.nodes.len()],
      &styles,
      |image| released.push(image.id),
    );
    assert_eq!(released.len(), 1);
    assert!(
      dom.rasters.masks.contains_key(&(ids[0], 0)) && dom.rasters.masks.contains_key(&(ids[1], 0))
    );
  }

  #[test]
  fn shared_control_rasters_go_with_the_last_control_that_draws_them() {
    let doc = crate::dom::Document::parse("<input type=checkbox><input type=checkbox>");
    let mut dom = crate::render::PageState::default();
    let styles = dom.restyle(&mut doc.clone(), [800., 600.]);
    let ids: Vec<usize> = (doc.nodes.iter().enumerate())
      .filter(|(_, node)| node.tag == "input")
      .map(|(id, _)| id)
      .collect();
    let image = Arc::new(renderer::RenderImage::new(1, 1, vec![0; 4]));
    let key: (std::rc::Rc<str>, [u32; 2]) = ("<svg/>".into(), [1, 1]);
    dom.rasters.controls.insert(key.clone(), image.clone());
    for &id in &ids {
      let inputs = crate::render::raster::Inputs::new(key.0.clone(), []);
      (dom.rasters.backgrounds).insert((id, usize::MAX - 1), (inputs, image.clone()));
    }
    drop(image);
    let mut released = Vec::new();
    let mut visible = vec![true; doc.nodes.len()];
    visible[ids[0]] = false;
    drop_hidden_images(&doc, &mut dom, &visible, &styles, |image| {
      released.push(image.id)
    });
    assert!(released.is_empty() && dom.rasters.controls.contains_key(&key));
    visible[ids[1]] = false;
    drop_hidden_images(&doc, &mut dom, &visible, &styles, |image| {
      released.push(image.id)
    });
    assert_eq!(released.len(), 1);
    assert!(dom.rasters.controls.is_empty());
  }

  #[test]
  fn the_root_keeps_the_canvas_image_of_the_body() {
    let mut doc = crate::dom::Document::parse(
      "<style>body{background:linear-gradient(red,blue)}</style><body></body>",
    );
    let mut dom = crate::render::PageState::default();
    let styles = dom.restyle(&mut doc, [800., 600.]);
    let html = (doc.nodes.iter().position(|node| node.tag == "html")).unwrap();
    let image = Arc::new(renderer::RenderImage::new(1, 1, vec![0; 4]));
    (dom.rasters.backgrounds).insert((html, 0), (Default::default(), image));
    let visible = vec![true; doc.nodes.len()];
    drop_hidden_images(&doc, &mut dom, &visible, &styles, |_| panic!("released"));
    assert!(dom.rasters.backgrounds.contains_key(&(html, 0)));
  }
}
