use super::{LayoutMirror, Walk};
use renderer::ScrollEvent;
use std::rc::Rc;

// A move of the mirror for a scroll: by how much, and the nodes of the walk it moved.
type ScrollShift = ([f32; 2], Rc<Vec<(u32, u32)>>, std::ops::Range<usize>);
// The bounds of each subtree as `[left, top, right, bottom]`, for hit tests.
#[derive(Default)]
pub(crate) struct Ink {
  // The generation of the mirror, the tree and the hidden nodes, and the flat children that the bounds are for.
  pub(crate) key: (u64, u64, u64),
  pub(crate) children: Option<Rc<rustc_hash::FxHashMap<usize, Vec<usize>>>>,
  pub(crate) rects: Vec<[f32; 4]>,
  // The parent and the breadth-first place of each node, u32::MAX for none.
  pub(crate) up: Vec<(u32, u32)>,
  // A node in two lists of children has two parents, so a change can't go up from it.
  pub(crate) shared: bool,
}

// Where a canvas drew a drawable element, which takes the pointer there.
pub(crate) struct Drawn {
  // From the border box of the element to the content box of the canvas, in CSS pixels.
  pub(crate) matrix: [f32; 16],
  // The part of the content box of the canvas that shows the element.
  pub(crate) clip: Option<[f32; 4]>,
  // Elements drawn later take the pointer first.
  pub(crate) order: u32,
}

pub(crate) struct TextTransform {
  pub transform: Rc<renderer::HitTransform>,
  pub bounds: [f32; 4],
  pub parts: Box<[[f32; 4]]>,
  pub offset: [f32; 2],
}

#[derive(Default)]
pub struct Geometry {
  pub mirror: LayoutMirror,
  // Border-box fragments in viewport coordinates, in the order CSSOM returns them.
  pub(crate) fragments: rustc_hash::FxHashMap<usize, Box<[[f32; 4]]>>,
  pub(crate) text_transforms: rustc_hash::FxHashMap<usize, TextTransform>,
  // The corners of boxes in 3D, which take pointer events inside them. Boxes that show a hidden back have none.
  pub(crate) shapes: rustc_hash::FxHashMap<usize, Box<[renderer::Point<renderer::Pixels>]>>,
  // The parts of spliced inline boxes in each line of text that holds them, by the key of that text.
  pub(crate) pieces: rustc_hash::FxHashMap<usize, Vec<(usize, [f32; 4])>>,
  pub scroll: rustc_hash::FxHashMap<usize, renderer::ScrollRef>,
  pub(crate) scroll_offsets: rustc_hash::FxHashMap<usize, renderer::Point<renderer::Pixels>>,
  // The zoom of each scroll box as of the last style pass.
  pub(crate) scroll_zooms: rustc_hash::FxHashMap<usize, f32>,
  // Scroll boxes that lay out turned clockwise, so their offsets go to pages on the other axes.
  pub(crate) turned: rustc_hash::FxHashSet<usize>,
  // The scroll offsets that the mirror shows, as of the last prepaint, the moves of the mirror for user scrolls
  // since then, and whether the boxes in each scroll move as a whole, by style epoch and walk.
  pub(crate) mirror_offsets: rustc_hash::FxHashMap<usize, renderer::Point<renderer::Pixels>>,
  pub(crate) scroll_shifts: Vec<ScrollShift>,
  // Scrolls that moved since the mirror did, and whether they alone left it stale.
  pub(crate) unshifted: Vec<usize>,
  pub(crate) only_scrolled: bool,
  // The count of scroll moves of this thread when `sync_scroll` last ran.
  pub(crate) scroll_synced: u64,
  pub(crate) shiftable: rustc_hash::FxHashMap<usize, (u64, u64, bool)>,
  pub(crate) layout_epoch: u64,
  // The styles that the clip, positioned and fixed marks of the mirror come from.
  pub(crate) flagged: Option<crate::style::Chunked<Rc<crate::css::properties::Style>>>,
  pub(crate) drawn: rustc_hash::FxHashMap<usize, Drawn>,
  pub(crate) drawn_order: u32,
  // The room of the scroll bars of the page at the bottom and at the right.
  pub(crate) page_bars: [f32; 2],
  pub(crate) snaps: rustc_hash::FxHashMap<usize, crate::render::frame::snap::Key>,
  // The bounds of the boxes in each subtree, which hit tests keep while the tree and the flat children stay.
  pub(crate) ink: std::cell::RefCell<Ink>,
}

impl Geometry {
  // The scroll offset of a box that the mirror shows.
  pub(crate) fn mirror_offset(&self, id: usize) -> renderer::Point<renderer::Pixels> {
    self.mirror_offsets.get(&id).copied().unwrap_or_default()
  }

  // After prepaint, the mirror shows the scroll offsets now.
  pub(crate) fn prepainted(&mut self, scale: f32) {
    self.mirror.fragmented(!self.fragments.is_empty());
    self.mirror_offsets.clear();
    for (&id, handle) in &self.scroll {
      self
        .mirror_offsets
        .insert(id, painted_offset(handle, scale));
    }
  }

  // Prepaint moves the mirror from where it put it, so the moves for user scrolls go back first.
  pub(crate) fn unshift(&mut self) {
    self.unshifted.clear();
    self.only_scrolled = false;
    for (by, nodes, range) in std::mem::take(&mut self.scroll_shifts).into_iter().rev() {
      self.shift(&nodes[range], [-by[0], -by[1]]);
    }
  }

  // Moves the mirror, the column parts and the inline pieces of these nodes.
  pub(crate) fn shift(&mut self, nodes: &[(u32, u32)], [x, y]: [f32; 2]) {
    for &(id, _) in nodes {
      let id = id as usize;
      // A node without a box keeps an empty rectangle at the origin.
      if self.mirror.get(&id).is_some_and(|rect| *rect != [0.; 4]) {
        self.mirror.shift(id, [x, y]);
      }
      if !self.fragments.is_empty()
        && let Some(parts) = self.fragments.get_mut(&id)
      {
        parts
          .iter_mut()
          .for_each(|part| (part[0], part[1]) = (part[0] + x, part[1] + y));
      }
      if !self.pieces.is_empty()
        && let Some(pieces) = self.pieces.get_mut(&id)
      {
        pieces
          .iter_mut()
          .for_each(|(_, part)| (part[0], part[1]) = (part[0] + x, part[1] + y));
      }
    }
  }

  // How far the user scrolls since the last prepaint moved a node of the mirror. Text layouts keep their places.
  pub(crate) fn scroll_shift(&self, walk: &Walk, id: usize) -> [f32; 2] {
    let Some(place) = walk.place(id).map(|place| place as usize) else {
      return [0.; 2];
    };
    self
      .scroll_shifts
      .iter()
      .filter(|(_, nodes, range)| {
        range.contains(&place) && nodes.get(place).is_some_and(|node| node.0 as usize == id)
      })
      .fold([0.; 2], |[x, y], (by, ..)| [x + by[0], y + by[1]])
  }

  // The scroll events since the last call in their order: the box, the event (1 `scroll`, 2 `scrollsnapchanging`,
  // 3 `scrollsnapchange`, 4 `scrollend`), and the block and the inline area. It clamps offsets to their range and
  // marks the mirror as moved.
  pub(crate) fn scroll_events(&mut self, scale: f32) -> Vec<(usize, u8, Option<u64>, Option<u64>)> {
    let mut events = Vec::new();
    let mut changed = Vec::new();
    for (&id, handle) in &self.scroll {
      let offset = scroll_offset(handle, handle.offset());
      // A new place stops a smooth scroll, so this only runs when the range clamps the offset.
      if offset != handle.offset() {
        handle.limit(offset);
      }
      let (fired, ending) = handle.take_events();
      let previous = self.scroll_offsets.entry(id).or_default();
      if *previous != offset {
        *previous = offset;
        changed.push(id);
        if !fired.iter().any(|(_, event)| *event == ScrollEvent::Scroll) {
          events.push((0, (id, 1, None, None)));
          // As in Chrome, a move of a layout or a scroll anchor ends at once.
          if !ending && !fired.iter().any(|(_, event)| *event == ScrollEvent::End) {
            events.push((0, (id, 4, None, None)));
          }
        }
      }
      events.extend(fired.into_iter().map(|(order, event)| {
        let event = match event {
          ScrollEvent::Scroll => (id, 1, None, None),
          ScrollEvent::Changing([x, y]) => (id, 2, y, x),
          ScrollEvent::Change([x, y]) => (id, 3, y, x),
          ScrollEvent::End => (id, 4, None, None),
        };
        (order, event)
      }));
    }
    events.sort_unstable();
    // Prepaint moves the mirror for a scroll, so a geometry read before it moves the mirror, or lays out again.
    if !changed.is_empty() {
      self.only_scrolled = (self.only_scrolled || !self.mirror.moved())
        && changed
          .iter()
          .all(|id| self.mirror_offsets.contains_key(id));
      for &id in &changed {
        if !self.unshifted.contains(&id) {
          self.unshifted.push(id);
        }
      }
      self.mirror.set_moved();
    }
    self.sync_scroll(scale);
    events.into_iter().map(|(_, event)| event).collect()
  }

  // Moves the mirror for the user scrolls since the last prepaint, when a script reads geometry. True when the
  // mirror is then current without a layout, which needs a `key` of the styles. `whole` tells whether the boxes in a scroll, the nodes of its
  // walk range, move as a whole with it; its answer is kept by `key`.
  pub(crate) fn shift_scrolls(
    &mut self,
    walk: &Walk,
    key: Option<u64>,
    scale: f32,
    whole: impl Fn(usize, &[(u32, u32)]) -> Option<bool>,
  ) -> bool {
    let unshifted = std::mem::take(&mut self.unshifted);
    if !std::mem::take(&mut self.only_scrolled) {
      return false;
    }
    let mut shifted = true;
    for id in unshifted {
      let Some(to) = self
        .scroll
        .get(&id)
        .map(|handle| painted_offset(handle, scale))
      else {
        shifted = false;
        continue;
      };
      // Moves the mirror of the boxes in a scroll that the user moved, so geometry reads before the next
      // prepaint see the new offset. Not when its boxes don't move as a whole, like sticky or anchored boxes,
      // boxes in the top layer and boxes whose containing block is outside the scroll.
      let Some(&from) = self.mirror_offsets.get(&id).filter(|_| id != 0) else {
        shifted = false;
        continue;
      };
      let (Some(start), Some(key)) = (walk.place(id), key) else {
        shifted = false;
        continue;
      };
      let by = [f32::from(to.x - from.x), f32::from(to.y - from.y)];
      let range = start as usize + 1..start as usize + walk.span(id);
      let key = (key, walk.serial);
      let moves = match self.shiftable.get(&id) {
        Some(&(epoch, serial, moves)) if (epoch, serial) == key => moves,
        _ => {
          let Some(moves) = whole(id, &walk.order()[range.clone()]) else {
            shifted = false;
            continue;
          };
          self.shiftable.insert(id, (key.0, key.1, moves));
          moves
        }
      };
      if !moves {
        shifted = false;
        continue;
      }
      let nodes = walk.snapshot();
      self.shift(&nodes[range.clone()], by);
      self.scroll_shifts.push((by, nodes, range));
      self.mirror_offsets.insert(id, to);
    }
    if shifted {
      self.mirror.settle();
    }
    shifted
  }

  pub(crate) fn sync_scroll(&mut self, scale: f32) {
    self.scroll_synced = renderer::scroll_moves();
    for (&id, handle) in &self.scroll {
      let offset = scroll_offset(handle, handle.offset());
      let max = handle.overflow();
      let [left, top, x, y] = [-offset.x, -offset.y, max.x, max.y].map(f32::from);
      let [left, top, x, y] = match self.turned.contains(&id) {
        true => [-top, left, y, x],
        false => [left, top, x, y],
      };
      self.mirror.scroll(
        id,
        [round_scroll(left, scale), round_scroll(top, scale), x, y],
      );
    }
  }
}

// Chrome rounds half a device pixel toward positive infinity in script coordinates.
// A page without a window has no scale yet.
pub(crate) fn round_scroll(value: f32, scale: f32) -> f32 {
  let scale = if scale > 0. { scale } else { 1. };
  (f64::from(value * scale) + 0.5).floor() as f32 / scale
}

pub(crate) fn scroll_offset(
  handle: &renderer::ScrollRef,
  offset: renderer::Point<renderer::Pixels>,
) -> renderer::Point<renderer::Pixels> {
  let bounds = handle.bounds();
  match bounds.size.width > renderer::px(0.) || bounds.size.height > renderer::px(0.) {
    true => handle.clamped(offset),
    false => offset,
  }
}

pub(crate) fn painted_offset(
  handle: &renderer::ScrollRef,
  scale: f32,
) -> renderer::Point<renderer::Pixels> {
  handle.painted_at(scroll_offset(handle, handle.offset()), scale)
}

impl Geometry {
  // Where a canvas drew element `id`. A matrix or clip that is `None` stays as it was, and the element takes
  // the pointer before the others unless it `keeps` its order. True when the matrix changed.
  pub(crate) fn draw(
    &mut self,
    id: usize,
    matrix: Option<[f32; 16]>,
    clip: Option<[f32; 4]>,
    keeps: bool,
  ) -> bool {
    let old = self.drawn.remove(&id);
    if !(keeps && old.is_some()) {
      self.drawn_order += 1;
    }
    let new = Drawn {
      matrix: matrix
        .or(old.as_ref().map(|old| old.matrix))
        .unwrap_or(crate::css::value::transform::IDENTITY),
      clip: clip.or(old.as_ref().and_then(|old| old.clip)),
      order: match &old {
        Some(old) if keeps => old.order,
        _ => self.drawn_order,
      },
    };
    let moved = old.is_none_or(|old| old.matrix != new.matrix);
    self.drawn.insert(id, new);
    moved
  }

  // Sets the marks of the mirror that come from styles, once for each style pass `epoch`.
  pub(crate) fn style_flags(
    &mut self,
    styles: &crate::style::Chunked<Rc<crate::css::properties::Style>>,
    epoch: u64,
    flags: impl Fn(&crate::css::properties::Style) -> [bool; 3],
  ) {
    if self.layout_epoch == epoch {
      return;
    }
    self.layout_epoch = epoch;
    let last = self.flagged.take().unwrap_or_default();
    let mut known = rustc_hash::FxHashMap::default();
    let changed = styles
      .differing(&last)
      .flatten()
      .filter(|&id| last.get(id).is_none_or(|old| !Rc::ptr_eq(old, &styles[id])));
    for id in changed {
      let style = &styles[id];
      let bits = *known
        .entry(Rc::as_ptr(style))
        .or_insert_with(|| flags(style));
      self.mirror.style_flags(id, bits);
    }
    self.flagged = Some(styles.clone());
  }

  pub(crate) fn forget(&mut self, id: usize) {
    self.mirror.remove(&id);
    // A new style that no node has makes the next pass mark the node again.
    if let Some(flagged) = self.flagged.as_mut().filter(|flagged| id < flagged.len()) {
      flagged[id] = Rc::default();
    }
    self.fragments.remove(&id);
    self.text_transforms.remove(&id);
    self.shapes.remove(&id);
    self.pieces.remove(&id);
    self.scroll.remove(&id);
    self.snaps.remove(&id);
    self.scroll_offsets.remove(&id);
    self.scroll_zooms.remove(&id);
    self.turned.remove(&id);
    self.mirror_offsets.remove(&id);
    self.drawn.remove(&id);
    self.shiftable.remove(&id);
    self.unshifted.retain(|&other| other != id);
  }
}

#[cfg(test)]
mod tests {
  #[test]
  fn forget_drops_the_turned_axis_and_mirror_offset() {
    let mut geometry = super::Geometry::default();
    geometry.scroll.insert(7, Default::default());
    geometry.turned.insert(7);
    geometry.mirror_offsets.insert(7, Default::default());
    geometry.forget(7);
    assert!(!geometry.turned.contains(&7) && !geometry.mirror_offsets.contains_key(&7));
  }
}
