mod diff;
mod space;
mod span;

use crate::{
  Clip, Color, Pixels, Point, Radii, Rect, Size,
  geometry::{region, transform_bounds},
  gpu::atlas::{Texels, Tile},
  gpu::{Instance, SHADOW, bytes, rect},
  point,
};
use diff::{Damage, Entry, Map, effect_bounds};
use rustc_hash::FxHashMap;
pub(crate) use span::OPEN;
use span::moved_clip;
use std::{
  hash::{Hash, Hasher},
  mem, slice,
  sync::atomic::{AtomicU64, Ordering::Relaxed},
  sync::{Arc, OnceLock},
};

pub struct Scene {
  pub(crate) layers: Vec<SceneLayer>,
  // The layers of the last painted scene, which spans of that paint copy from.
  last: Vec<SceneLayer>,
  // The paint pass of `layers`, and of `last`.
  pass: Option<u32>,
  pub(crate) last_pass: Option<u32>,
  active: Vec<usize>,
  spare: Vec<SceneLayer>,
  keyed: Vec<(u64, usize)>,
  pub(crate) shots: Vec<Shot>,
  // The shots of `last`, and for each open offscreen layer: its layer, the layer of `last` that the same shot
  // had while this one draws the same so far, and how many instances and nested layers it checked.
  last_shots: Vec<Shot>,
  copying: Vec<(usize, Option<usize>, [usize; 2])>,
  // The window region that changed since the last drawn frame.
  pub(crate) damage: Damage,
  // What each layer draws, with its effects and its nested layers. 0 for a layer that the window doesn't show.
  pub(crate) digests: Vec<u64>,
  // Digests whose cached pixels are wrong, since an atlas tile that they read has new pixels.
  pub(crate) stale: Vec<u64>,
  // Layers that read the pixels below them, in window pixels.
  pub(crate) reads: Vec<(Rect<f32>, u32)>,
  // Atlas tiles removed since the last paint: (color page, page, texels). A span of `last` that reads one
  // can't be copied, but its box can paint again while other boxes copy theirs.
  removed: Vec<Texels>,
  entries: Vec<Entry>,
  maps: Vec<Map>,
  // Layers that patches changed since the last diff, so `maps` doesn't place what they hold.
  moved: Vec<usize>,
  prior: Vec<Entry>,
  prior_maps: Vec<Map>,
  // `prior` holds what the window shows, and `entries` this scene since `diff`.
  prior_shows: Prior,
  stage: Stage,
  // Paint that the content mask cut away: instances outside their clip, or content that paint skipped.
  culled: u32,
  // Patched regions since the last diff, which the prior entries don't know.
  patched: Damage,
  salt: u64,
  // The content of scroll containers in the window layer, in paint order, and those of the last painted scene.
  scrolls: Vec<Scroll>,
  last_scrolls: Vec<Scroll>,
  prior_scrolls: Vec<Scroll>,
  // Open scrolls of the paint, or `usize::MAX` for one outside the window layer or paused.
  open: Vec<usize>,
  // For each `pause_cuts`, the open scrolls and cuts that it ended: (depth, scroll, cut), `usize::MAX` for none.
  held: Vec<Vec<(usize, usize, usize)>>,
  cuts: Vec<Cut>,
  last_cuts: Vec<Cut>,
  // Open cuts of the paint, or `usize::MAX` for a scroll without one.
  cutting: Vec<usize>,
  // The clips that `bake` cut, while the scene is baked.
  raw: Vec<Raw>,
  // The same clips by place, the first cut only: where the instances and the nested layers of each layer start
  // in the places, then for each place the index of its clip or u32::MAX, then the clips.
  uncut: (Vec<[u32; 2]>, Vec<u32>, Vec<[f32; 4]>),
  // The buffers of the diff that find entries by hash, kept for the next diff.
  found: [(FxHashMap<u64, u32>, Vec<u32>); 2],
  baked: bool,
  owners: [Vec<u32>; 2],
  // The window region that shows a scroll container, and how far its content moved since the drawn frame, in
  // device pixels: the backend copies the last frame moved by it there and draws only `damage`.
  pub(crate) shift: Option<Shift>,
  // The window below what paints after the content of a scroll, when something there covers its viewport.
  pub(crate) under: Option<Under>,
  // Instances that paint copied from `last` and that draw the same: (layer, start, layer of `last`, its start,
  // count). Their drawing hashes come with them.
  carried: Vec<[u32; 5]>,
  // The scroll of `under`, kept while frames don't move it, and the split of the last diff.
  under_scroll: Option<u64>,
  under_split: Option<[u32; 2]>,
  // Where the holes of the window layer show the views below it.
  #[cfg(target_os = "macos")]
  pub(crate) holes: Vec<Rect<f32>>,
}

// Where the scene is in this frame.
#[derive(Clone, Copy, PartialEq)]
enum Stage {
  Painted,
  Diffed,
  // Drawn, or drawn again with patches.
  Drawn,
}

// What the prior entries know of the window.
#[derive(Clone, Copy, PartialEq)]
enum Prior {
  // The window shows a scene that was never diffed.
  Stale,
  Exact,
  // A frame drew patches since, so `patched` stays for the next diff.
  PlusPatches,
}

// The items of the window layer up to the end of a scroll's content, which a backend can keep drawn across frames, so
// a scroll draws again only what changed in them, and the items after them over it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Under {
  pub scroll: u64,
  // Where the items after the content start: an instance index and a nested layer index.
  pub split: [u32; 2],
  // What changed below the items after the content, within `damage`.
  pub damage: Damage,
}

impl Under {
  // Whether a top item of the window layer (an instance, or NESTED with a nested index) paints after the split.
  pub fn after(split: [u32; 2], top: u32) -> bool {
    match top & NESTED {
      0 => top >= split[0],
      _ => top & !NESTED >= split[1],
    }
  }
}

// A viewport region in device pixels, and how far its content moved.
pub(crate) type Shift = ([i32; 4], [i32; 2]);

// The destination of the pixels that stay in view. Their source is `by` pixels further.
pub(crate) fn scroll_destination(([x, y, width, height], [dx, dy]): Shift) -> Option<[i32; 4]> {
  let (width, height) = (width - dx.abs(), height - dy.abs());
  (width > 0 && height > 0).then(|| [x - dx.min(0), y - dy.min(0), width, height])
}

/// The copies from the last frame that start a scrolled one, as offsets of the source and regions of the window:
/// the parts around the moved area in place, then the area from the pixels `by` further. `None` when no pixels of
/// the area stay in view.
#[cfg(not(windows))]
pub(crate) fn shift_copies(
  shift @ (_, by): Shift,
  [right, bottom]: [i32; 2],
) -> Option<impl Iterator<Item = ([i32; 2], [i32; 4])>> {
  let [x, y, width, height] = scroll_destination(shift)?;
  let around = [
    [0, 0, right, y],
    [0, y + height, right, bottom - y - height],
    [0, y, x, height],
    [x + width, y, right - x - width, height],
  ];
  let around = around.into_iter().filter(|part| part[2] > 0 && part[3] > 0);
  Some(
    around
      .map(|part| ([0, 0], part))
      .chain([(by, [x, y, width, height])]),
  )
}

// The instances and nested layers of the window layer that a scroll container paints. `shift` added to their
// places gives places in the content, which scrolling doesn't change.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Scroll {
  id: u64,
  viewport: Clip<f32>,
  shift: Point<f32>,
  instances: [u32; 2],
  nested: [u32; 2],
  // The scroll around it, or u32::MAX.
  parent: u32,
}

// The content of a scroll container that painted in an interest area larger than its viewport, in any layer:
// `bake` clips it to the viewport.
#[derive(Clone, Copy, Debug)]
struct Cut {
  layer: u32,
  instances: [u32; 2],
  nested: [u32; 2],
  viewport: Clip<f32>,
}

// A clip that `bake` cut to a viewport, to put back before the scene is a source of copies.
#[derive(Clone, Copy)]
enum Raw {
  Instance(u32, u32, [f32; 4]),
  Nested(u32, u32, Rect<f32>),
  Effect(u32, Rect<f32>),
}

pub(crate) const NESTED: u32 = 1 << 31;

pub(crate) fn mix(hash: u64, value: u64) -> u64 {
  (hash.rotate_left(5) ^ value).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95)
}

// The place of a layer that its digest is relative to, so a layer that moves keeps its digest.
pub(crate) fn origin(layer: &SceneLayer) -> Point<f32> {
  layer.bounds.map_or_else(Point::default, |bounds| {
    point(bounds.origin.x.floor(), bounds.origin.y.floor())
  })
}

// A clip changes the pixels only where it cuts the instance, so the reach stands for it. Places are
// relative to `origin`.
pub(crate) fn within(area: Rect<f32>, clip: Rect<f32>) -> bool {
  area.is_empty() || area.intersect(clip) == area
}

// A layer of `push_offscreen` whose pixels the backend reads when `read` is set. `same` when it draws as the shot
// of the last paint with its key, in the same region.
pub(crate) struct Shot {
  pub key: u64,
  pub layer: usize,
  pub region: [i32; 4],
  pub read: bool,
  pub same: bool,
}

#[derive(Default)]
pub(crate) struct SceneLayer {
  pub(crate) instances: Vec<Instance>,
  pub(crate) nested: Vec<Nested>,
  pub(crate) effect: Option<EffectState>,
  pub(crate) bounds: Option<Rect<f32>>,
  // The drawing hash of each instance that the diff or a copy gave one, else 0.
  drawings: Vec<u64>,
}

// Composited before the instance at `at` of its parent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Nested {
  pub at: u32,
  pub layer: usize,
  pub bounds: Rect<f32>,
  pub clip: Clip<f32>,
  // What the layer adds to the bounds of its parent.
  pub grow: Rect<f32>,
}

// Where a paint span starts in the scene.
#[derive(Clone, Copy)]
pub(crate) struct Mark {
  layer: u32,
  instances: u32,
  nested: u32,
  layers: u32,
  keyed: u32,
  shots: u32,
  scrolls: u32,
  cuts: u32,
  culled: u32,
}

// What a paint span added to the scene: instances and nested layers of its layer, and the layers it made.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Span {
  layer: u32,
  instances: [u32; 2],
  nested: [u32; 2],
  layers: [u32; 2],
  scrolls: [u32; 2],
  cuts: [u32; 2],
}

// Where the range `own`, inside `was`, is in `now`, a copy of `was`.
pub(crate) fn rebased(own: [u32; 2], was: [u32; 2], now: [u32; 2]) -> Option<[u32; 2]> {
  (was[0] <= own[0] && own[1] <= was[1] && was[1] - was[0] == now[1] - now[0])
    .then(|| own.map(|at| at - was[0] + now[0]))
}

impl Span {
  // Where this span, inside the span `from`, is in `to`, a copy of `from`.
  pub(crate) fn rebased(&self, from: &Span, to: &Span) -> Option<Span> {
    let layers = rebased(self.layers, from.layers, to.layers)?;
    let (layer, instances, nested) = match self.layer == from.layer {
      true => (
        to.layer,
        rebased(self.instances, from.instances, to.instances)?,
        rebased(self.nested, from.nested, to.nested)?,
      ),
      // A span in a layer that `from` made.
      false => (
        rebased([self.layer, self.layer + 1], from.layers, to.layers)?[0],
        self.instances,
        self.nested,
      ),
    };
    Some(Span {
      layer,
      instances,
      nested,
      layers,
      scrolls: rebased(self.scrolls, from.scrolls, to.scrolls)?,
      cuts: rebased(self.cuts, from.cuts, to.cuts)?,
    })
  }
}

impl Nested {
  pub(crate) fn reach(&self) -> Rect<f32> {
    self.bounds.intersect(self.clip.bounds)
  }
}

impl Default for Scene {
  fn default() -> Self {
    Self {
      layers: vec![SceneLayer::default()],
      last: Vec::new(),
      pass: None,
      last_pass: None,
      active: Vec::new(),
      spare: Vec::new(),
      keyed: Vec::new(),
      shots: Vec::new(),
      last_shots: Vec::new(),
      copying: Vec::new(),
      damage: Damage {
        whole: true,
        ..Default::default()
      },
      digests: Vec::new(),
      stale: Vec::new(),
      reads: Vec::new(),
      removed: Vec::new(),
      entries: Vec::new(),
      maps: Vec::new(),
      moved: Vec::new(),
      prior: Vec::new(),
      prior_maps: Vec::new(),
      prior_shows: Prior::Stale,
      stage: Stage::Drawn,
      patched: Damage::default(),
      culled: 0,
      salt: 0,
      scrolls: Vec::new(),
      last_scrolls: Vec::new(),
      prior_scrolls: Vec::new(),
      open: Vec::new(),
      held: Vec::new(),
      cuts: Vec::new(),
      last_cuts: Vec::new(),
      cutting: Vec::new(),
      raw: Vec::new(),
      uncut: Default::default(),
      found: Default::default(),
      baked: false,
      owners: Default::default(),
      shift: None,
      under: None,
      under_scroll: None,
      under_split: None,
      #[cfg(target_os = "macos")]
      holes: Vec::new(),
      carried: Vec::new(),
    }
  }
}

impl SceneLayer {
  fn clear(&mut self) {
    self.instances.clear();
    self.nested.clear();
    self.effect = None;
    self.bounds = None;
    self.drawings.clear();
  }

  fn grow(&mut self, reach: Rect<f32>) {
    self.bounds = Some(self.bounds.map_or(reach, |all| all.union(reach)));
  }
}

impl Scene {
  // The instances that the scene, the last scene and the spare layers hold room for, and their bytes.
  pub(crate) fn bytes(&self) -> [u64; 2] {
    let room: usize = (self.layers.iter().chain(&self.last).chain(&self.spare))
      .map(|layer| layer.instances.capacity())
      .sum();
    [room as u64, (room * size_of::<Instance>()) as u64]
  }

  // Frees the buffers that only the next paint and diff use, when frames stop.
  pub(crate) fn trim(&mut self) {
    self.spare = Vec::new();
    if self.stage != Stage::Diffed {
      self.entries = Vec::new();
    }
    self.found = Default::default();
    self.owners = Default::default();
  }

  pub fn clear(&mut self) {
    self.unbake();
    #[cfg(target_os = "macos")]
    self.holes.clear();
    self.active.clear();
    self.keyed.clear();
    self.copying.clear();
    self.damage.clear();
    self.damage.whole = true;
    self.shift = None;
    self.under = None;
    self.stage = Stage::Painted;
    self.open.clear();
    self.held.clear();
    self.cutting.clear();
    // A painted scene stays as the source of the next paint's spans.
    if let Some(pass) = self.pass.take() {
      self.carry();
      mem::swap(&mut self.last_scrolls, &mut self.scrolls);
      self.scrolls.clear();
      mem::swap(&mut self.last_cuts, &mut self.cuts);
      self.cuts.clear();
      mem::swap(&mut self.last, &mut self.layers);
      mem::swap(&mut self.last_shots, &mut self.shots);
      self.shots.clear();
      // In reverse, so the next paint takes each layer's buffers back in order and the large root buffer
      // goes to the root. Else large buffers move to small layers and all spare layers grow to the largest.
      for mut layer in self.layers.drain(..).rev() {
        layer.clear();
        self.spare.push(layer);
      }
      self.last_pass = Some(pass);
      self.layers.push(self.spare.pop().unwrap_or_default());
      return;
    }
    self.shots.clear();
    self.carried.clear();
    for mut layer in self.layers.drain(1..).rev() {
      layer.clear();
      self.spare.push(layer);
    }
    self.layers[0].clear();
    self.scrolls.clear();
    self.cuts.clear();
  }

  // Gives the instances that paint copied the drawing hashes of their sources.
  fn carry(&mut self) {
    for [layer, start, from, at, count] in self.carried.drain(..) {
      let (layer, source) = (&mut self.layers[layer as usize], &self.last[from as usize]);
      let [start, at, count] = [start, at, count].map(|value| value as usize);
      if let Some(hashes) = source.drawings.get(at..at + count) {
        layer.drawings.resize(layer.instances.len(), 0);
        layer.drawings[start..start + count].copy_from_slice(hashes);
      }
    }
  }

  // The paint of a scroll container's content starts. `by` is its scroll offset in device pixels, and `viewport`
  // the mask around its content. Only the window layer keeps scrolls.
  pub(crate) fn begin_scroll(&mut self, id: u64, viewport: Clip<f32>, by: Point<f32>, open: bool) {
    let layer = self.active.last().copied().unwrap_or(0);
    self.cutting.push(match open {
      true => self.cuts.len(),
      false => usize::MAX,
    });
    if open {
      let layer = &self.layers[layer];
      self.cuts.push(Cut {
        layer: self.active.last().copied().unwrap_or(0) as u32,
        instances: [layer.instances.len() as u32, u32::MAX],
        nested: [layer.nested.len() as u32, u32::MAX],
        viewport,
      });
    }
    if !self.active.is_empty() {
      return self.open.push(usize::MAX);
    }
    let parent = self.outer();
    let outer = (parent != u32::MAX).then(|| self.scrolls[parent as usize].shift);
    let layer = &self.layers[0];
    self.open.push(self.scrolls.len());
    self.scrolls.push(Scroll {
      id,
      viewport,
      shift: outer.unwrap_or_default() + by,
      instances: [layer.instances.len() as u32, u32::MAX],
      nested: [layer.nested.len() as u32, u32::MAX],
      parent,
    });
  }

  // Ends the open cuts after the first `depth` scrolls, for content that escapes their viewports. Their scrolls end
  // too, so the content doesn't move with them. A cut that an outer pause ended stays ended.
  pub(crate) fn pause_cuts(&mut self, depth: usize) {
    let mut held = Vec::new();
    for at in depth..self.open.len() {
      let scroll = mem::replace(&mut self.open[at], usize::MAX);
      let cut = mem::replace(&mut self.cutting[at], usize::MAX);
      if scroll != usize::MAX {
        let window = &self.layers[0];
        self.scrolls[scroll].instances[1] = window.instances.len() as u32;
        self.scrolls[scroll].nested[1] = window.nested.len() as u32;
      }
      if cut != usize::MAX {
        let cut = &mut self.cuts[cut];
        let layer = &self.layers[cut.layer as usize];
        cut.instances[1] = layer.instances.len() as u32;
        cut.nested[1] = layer.nested.len() as u32;
      }
      if scroll != usize::MAX || cut != usize::MAX {
        held.push((at, scroll, cut));
      }
    }
    self.held.push(held);
  }

  // Starts the cuts that `pause_cuts` ended again, and the scrolls in a new part with the same id.
  pub(crate) fn resume_cuts(&mut self) {
    for (at, scroll, cut) in self.held.pop().unwrap_or_default() {
      if scroll != usize::MAX {
        let parent = (self.open[..at].iter().rev())
          .find(|&&outer| outer != usize::MAX)
          .map_or(u32::MAX, |&outer| outer as u32);
        let window = &self.layers[0];
        self.open[at] = self.scrolls.len();
        self.scrolls.push(Scroll {
          instances: [window.instances.len() as u32, u32::MAX],
          nested: [window.nested.len() as u32, u32::MAX],
          parent,
          ..self.scrolls[scroll]
        });
      }
      if cut != usize::MAX {
        let cut = self.cuts[cut];
        let layer = &self.layers[cut.layer as usize];
        self.cutting[at] = self.cuts.len();
        self.cuts.push(Cut {
          instances: [layer.instances.len() as u32, u32::MAX],
          nested: [layer.nested.len() as u32, u32::MAX],
          ..cut
        });
      }
    }
  }

  // Clips the content of open scrolls to their viewports, for the backend.
  fn bake(&mut self) {
    if mem::replace(&mut self.baked, true) {
      return;
    }
    let raw = &mut self.raw;
    for cut in &self.cuts {
      let (viewport, index) = (cut.viewport.bounds, cut.layer);
      let [start, end] = cut.instances.map(|at| at as usize);
      let layer = &mut self.layers[index as usize];
      for (at, instance) in (start..).zip(&mut layer.instances[start..end]) {
        let clip = rect(instance.clip);
        if !within(clip, viewport) {
          raw.push(Raw::Instance(index, at as u32, instance.clip));
          instance.clip = clip.intersect(viewport).to_array();
        }
      }
      let [start, end] = cut.nested.map(|at| at as usize);
      for at in start..end {
        let nested = &mut self.layers[index as usize].nested[at];
        if !within(nested.clip.bounds, viewport) {
          raw.push(Raw::Nested(index, at as u32, nested.clip.bounds));
          nested.clip.bounds = nested.clip.bounds.intersect(viewport);
        }
        let index = nested.layer;
        if let Some(effect) = self.layers[index].effect.as_mut()
          && !within(effect.content_mask.bounds, viewport)
        {
          raw.push(Raw::Effect(index as u32, effect.content_mask.bounds));
          effect.content_mask.bounds = effect.content_mask.bounds.intersect(viewport);
        }
      }
    }
  }

  fn unbake(&mut self) {
    self.baked = false;
    for raw in self.raw.drain(..).rev() {
      match raw {
        Raw::Instance(layer, at, clip) => {
          self.layers[layer as usize].instances[at as usize].clip = clip;
        }
        Raw::Nested(layer, at, bounds) => {
          self.layers[layer as usize].nested[at as usize].clip.bounds = bounds;
        }
        Raw::Effect(at, bounds) => {
          if let Some(effect) = self.layers[at as usize].effect.as_mut() {
            effect.content_mask.bounds = bounds;
          }
        }
      }
    }
  }

  // The innermost open scroll of the window layer, or u32::MAX.
  fn outer(&self) -> u32 {
    (self.open.iter().rev())
      .find(|&&at| at != usize::MAX)
      .map_or(u32::MAX, |&at| at as u32)
  }

  pub(crate) fn end_scroll(&mut self) {
    if let Some(at) = self.cutting.pop().filter(|&at| at != usize::MAX) {
      let cut = &mut self.cuts[at];
      let layer = &self.layers[cut.layer as usize];
      cut.instances[1] = layer.instances.len() as u32;
      cut.nested[1] = layer.nested.len() as u32;
    }
    if let Some(at) = self.open.pop().filter(|&at| at != usize::MAX) {
      let layer = &self.layers[0];
      let scroll = &mut self.scrolls[at];
      scroll.instances[1] = layer.instances.len() as u32;
      scroll.nested[1] = layer.nested.len() as u32;
    }
  }

  // Copies the scrolls that a span of the last paint made, moved by `by`.
  fn replay_scrolls(
    &mut self,
    span: &Span,
    mark: Mark,
    moved: Option<(Point<f32>, &Clip<f32>, &Clip<f32>)>,
  ) {
    let [first, end] = span.scrolls;
    if first == end || self.last_scrolls.len() < end as usize {
      return;
    }
    let outer = self.outer();
    let rebase =
      |[start, stop]: [u32; 2], from: u32, to: u32| [start - from + to, stop - from + to];
    for at in first..end {
      let scroll = self.last_scrolls[at as usize];
      let (viewport, shift) = match moved {
        Some((by, old, now)) => (moved_clip(scroll.viewport, by, old, now), scroll.shift - by),
        None => (scroll.viewport, scroll.shift),
      };
      self.scrolls.push(Scroll {
        viewport,
        shift,
        instances: rebase(scroll.instances, span.instances[0], mark.instances),
        nested: rebase(scroll.nested, span.nested[0], mark.nested),
        parent: match (first..end).contains(&scroll.parent) {
          true => scroll.parent - first + mark.scrolls,
          false => outer,
        },
        ..scroll
      });
    }
  }

  // Copies the cuts that a span of the last paint made, moved by `by`.
  fn replay_cuts(
    &mut self,
    span: &Span,
    mark: Mark,
    moved: Option<(Point<f32>, &Clip<f32>, &Clip<f32>)>,
  ) {
    let [first, end] = span.cuts;
    if first == end || self.last_cuts.len() < end as usize {
      return;
    }
    for at in first..end {
      let cut = self.last_cuts[at as usize];
      let rebase = |[start, stop]: [u32; 2], from: u32, to: u32| match cut.layer == span.layer {
        true => [start - from + to, stop - from + to],
        false => [start, stop],
      };
      self.cuts.push(Cut {
        layer: match cut.layer == span.layer {
          true => mark.layer,
          false => cut.layer + mark.layers - span.layers[0],
        },
        instances: rebase(cut.instances, span.instances[0], mark.instances),
        nested: rebase(cut.nested, span.nested[0], mark.nested),
        viewport: match moved {
          Some((by, old, now)) => moved_clip(cut.viewport, by, old, now),
          None => cut.viewport,
        },
      });
    }
  }

  // The pass of the last paint. Between frames it is still in `layers`, until the next paint begins.
  pub(crate) fn painted(&self) -> Option<u32> {
    self.pass.or(self.last_pass)
  }

  // `removed` lists the atlas tiles removed since the last paint, and gets the buffer of the last list back.
  pub(crate) fn begin_paint(&mut self, pass: u32, removed: &mut Vec<Texels>) {
    self.pass = Some(pass);
    mem::swap(&mut self.removed, removed);
  }

  /// Paint left out content, so a copy of it can't move.
  pub(crate) fn cull(&mut self) {
    self.culled += 1;
  }

  pub(crate) fn culled_since(&self, mark: Mark) -> bool {
    self.culled != mark.culled
  }

  // This paint stops, so the last one stays the source of copies.
  #[cfg_attr(debug_assertions, allow(dead_code))]
  pub(crate) fn abort(&mut self) {
    self.pass = None;
  }

  // Text and images in a drawn layer. Gradients also use atlas tiles.
  pub(crate) fn contentful(&self, layer: usize) -> bool {
    let layer = &self.layers[layer];
    if layer
      .effect
      .as_ref()
      .is_some_and(|effect| effect.opacity <= 0.)
    {
      return false;
    }
    layer
      .instances
      .iter()
      .any(|i| Self::content(i) && !i.reach().is_empty())
      || layer
        .nested
        .iter()
        .any(|child| self.contentful(child.layer))
  }

  fn content(instance: &Instance) -> bool {
    match instance.kind() {
      crate::gpu::GLYPH => instance.color[3] > 0.,
      crate::gpu::IMAGE => instance.info[2] > 0.,
      _ => false,
    }
  }

  // The visible ink of a paragraph or image in device pixels, through the enclosing layers.
  pub(crate) fn content_bounds(&self, mark: Mark) -> Option<Rect<f32>> {
    let mut bounds = self.layers[mark.layer as usize].instances[mark.instances as usize..]
      .iter()
      .filter(|i| Self::content(i))
      .map(Instance::reach)
      .reduce(|a, b| a.union(b))?;
    for &layer in self.active.iter().rev() {
      let effect = self.layers[layer].effect.as_ref()?;
      if effect.opacity <= 0. {
        return None;
      }
      if let Some((clip, _)) = effect.clip {
        bounds = bounds.intersect(clip);
      }
      if let Some(matrix) = &effect.transform {
        bounds = transform_bounds(matrix, bounds);
      }
      bounds = bounds.intersect(effect.content_mask.bounds);
      if bounds.is_empty() {
        return None;
      }
    }
    Some(bounds)
  }

  // Spans of the last paint can't be copied anymore.
  pub(crate) fn forget(&mut self) {
    self.last_pass = None;
  }

  // The atlas texels that this scene reads: (color page, page, texels). Copies of its spans read them again.
  pub(crate) fn texels(&self) -> impl Iterator<Item = (bool, u32, Rect<f32>)> + Clone + '_ {
    self.layers.iter().flat_map(|layer| {
      let mask = (layer.effect.as_ref())
        .and_then(|effect| effect.mask.as_ref())
        .map(|(tile, _)| (true, tile.page, tile.rect.map(|value| value as f32)));
      (layer.instances.iter())
        .filter_map(|instance| {
          let (color, page) = instance.page()?;
          Some((color, page, rect(instance.aux)))
        })
        .chain(mask)
    })
  }

  fn current(&mut self) -> &mut SceneLayer {
    let index = self.active.last().copied().unwrap_or(0);
    &mut self.layers[index]
  }

  pub(crate) fn at_root(&self) -> bool {
    self.active.is_empty()
  }

  #[cfg(target_os = "macos")]
  pub(crate) fn probe(&self) -> u32 {
    let window = &self.layers[0];
    (window.instances.len() + window.nested.len()) as u32
  }

  // Whether something painted at or after `step` of `probe` overlaps `reach`. Text doesn't count: a
  // glyph over a caret doesn't hide it, while a popup always paints a box.
  #[cfg(target_os = "macos")]
  pub(crate) fn covers(&self, step: u32, reach: Rect<f32>) -> bool {
    use crate::gpu::{GLYPH, LINE};
    let window = &self.layers[0];
    if window
      .nested
      .iter()
      .enumerate()
      .any(|(index, nested)| nested.at + index as u32 >= step && nested.reach().intersects(reach))
    {
      return true;
    }
    let mut before = 0;
    window
      .instances
      .iter()
      .enumerate()
      .any(|(index, instance)| {
        while window
          .nested
          .get(before)
          .is_some_and(|nested| nested.at as usize <= index)
        {
          before += 1;
        }
        (index + before) as u32 >= step
          && !matches!(instance.kind(), LINE | GLYPH)
          && instance.reach().intersects(reach)
      })
  }

  pub(crate) fn push(&mut self, instance: Instance) {
    self.push_into(self.active.last().copied().unwrap_or(0), instance);
  }

  pub(crate) fn push_into(&mut self, index: usize, instance: Instance) {
    let reach = instance.reach();
    if reach.is_empty() {
      self.culled += 1;
      return;
    }
    let layer = &mut self.layers[index];
    layer.grow(reach);
    layer.instances.push(instance);
  }

  // Cuts a hole into the open layer and into the layers around it, before the open layer draws there. Moves
  // `hole` to its place in the window, and tells whether it shows there: a layer can turn or hide it.
  #[cfg(target_os = "macos")]
  pub(crate) fn push_hole(&mut self, hole: &mut Instance) -> bool {
    let mut shows = hole.color[3] > 0.;
    if shows {
      self.push(*hole);
    }
    self.cut_hole(self.active.last().copied().unwrap_or(0), hole);
    for at in (0..self.active.len()).rev() {
      let Some(effect) = self.layers[self.active[at]].effect.as_ref() else {
        return false;
      };
      if let Some(matrix) = &effect.transform {
        let m = matrix;
        if [m[1], m[2], m[3], m[4], m[6], m[7], m[8], m[9], m[11]] != [0.; 9] || m[15] != 1. {
          shows = false;
          continue;
        }
        for area in [&mut hole.rect, &mut hole.clip, &mut hole.round] {
          *area = transform_bounds(m, rect(*area)).to_array();
        }
        let (x, y) = (m[0].abs(), m[5].abs());
        for radii in [&mut hole.radii, &mut hole.round_radii] {
          radii[..4].iter_mut().for_each(|radius| *radius *= x);
          radii[4..].iter_mut().for_each(|radius| *radius *= y);
        }
      }
      let mut clips = [None, Some(effect.content_mask)];
      clips[0] = (effect.clip).map(|(bounds, radii)| Clip {
        bounds,
        rounded: bounds,
        radii,
      });
      for clip in clips.into_iter().flatten() {
        hole.clip = rect(hole.clip).intersect(clip.bounds).to_array();
        if hole.round_radii == [0.; 8] && clip.radii != Default::default() {
          (hole.round, hole.round_radii) = (clip.rounded.to_array(), clip.radii.to_array());
          [hole.shape[2], hole.shape[3]] = clip.radii.shape_array();
        }
      }
      hole.color[3] *= effect.opacity;
      shows &= hole.color[3] > 0.;
      let parent = at.checked_sub(1).map_or(0, |at| self.active[at]);
      if shows {
        self.push_into(parent, *hole);
      }
      self.cut_hole(parent, hole);
    }
    let reach = hole.reach();
    shows &= !reach.is_empty();
    if shows {
      self.holes.push(reach);
    }
    shows
  }

  // Clips a hole to the viewports of the open scrolls of a layer, as `bake` does later for its instances.
  #[cfg(target_os = "macos")]
  fn cut_hole(&self, layer: usize, hole: &mut Instance) {
    let open = self.cutting.iter().filter_map(|&at| self.cuts.get(at));
    for cut in open.filter(|cut| cut.layer as usize == layer && cut.instances[1] == u32::MAX) {
      hole.clip = rect(hole.clip).intersect(cut.viewport.bounds).to_array();
    }
  }

  pub(crate) fn depth(&self) -> usize {
    self.active.len()
  }

  // A layer outside the tree, which an effect reads as its mask.
  pub(crate) fn mask_layer(&mut self) -> usize {
    self.layers.push(self.spare.pop().unwrap_or_default());
    self.layers.len() - 1
  }

  pub(crate) fn push_effect(&mut self, effect: EffectState, key: Option<u64>) {
    let mut layer = self.spare.pop().unwrap_or_default();
    if let Some(glass) = &effect.glass {
      layer.bounds = Some(glass.bounds);
    }
    layer.effect = Some(effect);
    if let Some(key) = key {
      self.keyed.push((key, self.layers.len()));
    }
    self.active.push(self.layers.len());
    self.layers.push(layer);
  }

  // Ends a layer. A hidden plane of a 3D rendering context doesn't draw.
  pub(crate) fn end_plane(&mut self, hidden: bool) {
    match hidden {
      true => drop(self.active.pop()),
      false => self.pop_effect(),
    }
  }

  pub(crate) fn next_layer(&self) -> usize {
    self.layers.len()
  }

  pub(crate) fn nested_len(&self) -> usize {
    self.layers[self.active.last().copied().unwrap_or(0)]
      .nested
      .len()
  }

  pub(crate) fn pop_effect(&mut self) {
    let Some(index) = self.active.pop() else {
      return;
    };
    let Some(effect) = self.layers[index].effect.as_ref() else {
      return;
    };
    let Some(bounds) = effect_bounds(&self.layers[index]) else {
      return;
    };
    let clip = effect.content_mask;
    // A keyed transform can move anywhere within its clip without a repaint.
    // `keyed` is sorted by layer, since layers are pushed in order.
    let moves = self.active.is_empty()
      && effect.transform.is_some()
      && self
        .keyed
        .binary_search_by_key(&index, |&(_, layer)| layer)
        .is_ok();
    let reach = if moves { clip.bounds } else { bounds }.intersect(clip.bounds);
    if reach.is_empty() {
      // The mask hides the layer, so a copy that moves can't show it.
      self.culled += u32::from(!bounds.is_empty());
      return;
    }
    let parent = self.current();
    parent.grow(reach);
    parent.nested.push(Nested {
      at: parent.instances.len() as u32,
      layer: index,
      bounds,
      clip,
      grow: reach,
    });
  }

  // A layer that no parent shows, for the shot `key`. Pair with pop_offscreen.
  pub(crate) fn push_offscreen(&mut self, key: Option<u64>) {
    let source = key
      .filter(|_| self.last_pass.is_some())
      .and_then(|key| self.last_shots.iter().find(|shot| shot.key == key));
    let layer = self.layers.len();
    self
      .copying
      .push((layer, source.map(|shot| shot.layer), [0, 0]));
    self.active.push(layer);
    self.layers.push(self.spare.pop().unwrap_or_default());
  }

  pub(crate) fn pop_offscreen(&mut self, shot: Option<(u64, Rect<f32>)>) {
    self.follow(None);
    let (_, source, _) = self.copying.pop().unwrap_or_default();
    if let (Some(layer), Some((key, bounds))) = (self.active.pop(), shot) {
      let region = crate::geometry::region(bounds);
      let (now, last) = (&self.layers[layer], source.and_then(|at| self.last.get(at)));
      let same = last.is_some_and(|last| {
        (last.instances.len(), last.nested.len()) == (now.instances.len(), now.nested.len())
      }) && (self.last_shots.iter())
        .any(|shot| (shot.key, Some(shot.layer), shot.region) == (key, source, region));
      self.shots.push(Shot {
        key,
        layer,
        region,
        read: false,
        same,
      });
    }
  }

  // Checks that the open offscreen layer still draws as the layer of `last` that it follows: what it drew since
  // the last check equals that layer there, and `copy`, a span about to be copied into it, comes next there.
  fn follow(&mut self, copy: Option<&Span>) {
    let Some(&mut (layer, Some(source), [start, nested])) = self.copying.last_mut() else {
      return;
    };
    if Some(&layer) != self.active.last() {
      return;
    }
    let (now, last) = (&self.layers[layer], &self.last[source]);
    let end = now.instances.len();
    let same = now.nested.len() == nested
      && (last.instances.get(start..end))
        .is_some_and(|old| crate::gpu::bytes(old) == crate::gpu::bytes(&now.instances[start..]))
      && copy.is_none_or(|span| {
        (
          span.layer as usize,
          span.instances[0] as usize,
          span.nested[0] as usize,
        ) == (source, end, nested)
      });
    let checked = copy.map_or([end, nested], |span| {
      [span.instances[1], span.nested[1]].map(|at| at as usize)
    });
    if let Some(copying) = self.copying.last_mut() {
      *copying = (layer, same.then_some(source), checked);
    }
  }

  // Reads the pixels of a layer that its parent shows, like those of `pop_offscreen`.
  pub(crate) fn shoot(&mut self, layer: usize, key: u64, bounds: Rect<f32>) {
    if self
      .layers
      .get(layer)
      .is_some_and(|layer| layer.effect.is_some())
    {
      self.shots.push(Shot {
        key,
        layer,
        region: crate::geometry::region(bounds),
        read: false,
        same: false,
      });
    }
  }

  // The glass layers that Core Animation can draw: plain glass in the window layer that nothing paints over.
  // Later glass draws above earlier glass, so it comes first.
  #[cfg(target_os = "macos")]
  // `taken` is a buffer for the layers taken so far.
  pub(crate) fn native_glass(
    &self,
    taken: &mut Vec<usize>,
    mut take: impl FnMut(usize, Rect<f32>, &GlassState),
  ) {
    taken.clear();
    for nested in self.layers[0].nested.iter().rev() {
      let index = nested.layer;
      let layer = &self.layers[index];
      let Some(effect) = &layer.effect else {
        continue;
      };
      let (Some(config), Some(bounds)) = (&effect.glass, layer.bounds) else {
        continue;
      };
      let mask = &effect.content_mask;
      if effect.transform.is_some()
        || effect.opacity != 1.
        || effect.color_matrix.is_some()
        || effect.blur != 0.
        || effect.shadow.is_some()
        || effect.blend_mode != BlendMode::Normal
        || effect.clip.is_some()
        || effect.mask.is_some()
        || effect.backdrop.is_some()
        || bounds != config.bounds
        || bounds.intersect(mask.bounds) != bounds
        || mask.radii != Default::default()
        || self.paints_over(index, bounds, |layer| taken.contains(&layer))
        || bounds.size.width > 4096.
        || bounds.size.height > 4096.
      {
        continue;
      }
      let region = region(bounds);
      if region[2] <= 0 || region[3] <= 0 {
        continue;
      }
      taken.push(index);
      take(index, bounds, config);
    }
  }

  pub(crate) fn paints_over(
    &self,
    index: usize,
    reach: Rect<f32>,
    skip: impl Fn(usize) -> bool,
  ) -> bool {
    let window = &self.layers[0];
    let Some(own) = window
      .nested
      .iter()
      .position(|nested| nested.layer == index)
    else {
      return true;
    };
    window.instances[window.nested[own].at as usize..]
      .iter()
      .any(|instance| instance.reach().intersects(reach))
      || window.nested[own + 1..]
        .iter()
        .any(|nested| !skip(nested.layer) && nested.reach().intersects(reach))
  }
}

// The shader reads these numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum BlendMode {
  #[default]
  Normal = 0,
  Multiply = 1,
  Screen = 2,
  Overlay = 3,
  Darken = 4,
  Lighten = 5,
  ColorDodge = 6,
  ColorBurn = 7,
  HardLight = 8,
  SoftLight = 9,
  Difference = 10,
  Exclusion = 11,
  Hue = 12,
  Saturation = 13,
  Color = 14,
  Luminosity = 15,
  PlusLighter = 16,
}

/// How a layer with a transform takes part in a 3D rendering context.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Space {
  // The layer is a plane of the context around it, and its transform goes to the space of that context.
  pub joins: bool,
  // Layers inside can join the context of this layer.
  pub preserves: bool,
  // The plane shows its hidden back, so only the planes inside draw.
  pub hidden: bool,
}

#[derive(Clone, Debug)]
pub struct PaintEffect {
  pub transform: Option<[f32; 16]>,
  pub opacity: f32,
  pub color_matrix: Option<[f32; 20]>,
  // The color matrix and the blur work on linear-light values.
  pub linear: bool,
  pub blur: Pixels,
  pub shadow: Option<(Point<Pixels>, Pixels, Color)>,
  pub blend_mode: BlendMode,
  pub clip: Option<(Rect<Pixels>, Radii<Pixels>)>,
  pub mask: Option<(std::sync::Arc<RenderImage>, Rect<Pixels>)>,
  pub backdrop: Option<Backdrop>,
  pub glass: Option<Glass>,
  pub key: Option<u64>,
  // The largest scale that an animation gives `transform`, for the rasters inside a layer that frames patch.
  pub scale: Option<f32>,
  pub space: Space,
  // The box of a plane of a 3D rendering context.
  pub plane: Rect<Pixels>,
  // Shows the content only through the text that `Window::with_text_clip` captures around it.
  pub text_mask: bool,
}

impl Default for PaintEffect {
  fn default() -> Self {
    Self {
      transform: None,
      opacity: 1.,
      color_matrix: None,
      linear: false,
      blur: Pixels::ZERO,
      shadow: None,
      blend_mode: BlendMode::Normal,
      clip: None,
      mask: None,
      backdrop: None,
      glass: None,
      key: None,
      scale: None,
      space: Space::default(),
      plane: Rect::default(),
      text_mask: false,
    }
  }
}

#[derive(Clone, Debug)]
pub struct Glass {
  pub key: u64,
  pub bounds: Rect<Pixels>,
  pub corner_radius: Pixels,
  pub tint: Option<Color>,
  pub clear: bool,
  pub interactive: bool,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone)]
pub(crate) struct GlassState {
  pub key: u64,
  pub bounds: Rect<f32>,
  pub corner_radius: f32,
  pub tint: Option<Color>,
  pub clear: bool,
  pub interactive: bool,
}

#[derive(Clone, Debug)]
pub struct Backdrop {
  pub bounds: Rect<Pixels>,
  pub corner_radii: Radii<Pixels>,
  pub blur: Pixels,
  pub color_matrix: Option<[f32; 20]>,
}

#[derive(Clone)]
pub(crate) struct BackdropState {
  pub bounds: Rect<f32>,
  pub corner_radii: Radii<f32>,
  pub blur: f32,
  pub color_matrix: Option<[f32; 20]>,
}

#[derive(Clone)]
pub(crate) struct EffectState {
  pub transform: Option<[f32; 16]>,
  pub opacity: f32,
  pub color_matrix: Option<[f32; 20]>,
  pub linear: bool,
  pub blur: f32,
  pub shadow: Option<(Point<f32>, f32, Color)>,
  pub blend_mode: BlendMode,
  pub clip: Option<(Rect<f32>, Radii<f32>)>,
  pub mask: Option<(Tile, Rect<f32>)>,
  pub backdrop: Option<BackdropState>,
  pub glass: Option<GlassState>,
  pub content_mask: Clip<f32>,
  // The mask layer of `PaintEffect::text_mask`.
  pub text_mask: Option<usize>,
}

static IMAGES: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, PartialEq)]
pub enum ColorMatrix {
  Bt601,
  Bt709,
  Bt2020,
}

/// The Y and UV planes of an NV12 frame, as dma-bufs that the surface owns.
#[derive(Clone, Copy)]
pub struct Planes {
  pub size: [u32; 2],
  pub matrix: ColorMatrix,
  pub full_range: bool,
  pub fds: [i32; 2],
  pub offsets: [u32; 2],
  pub pitches: [u32; 2],
  pub modifiers: [u64; 2],
}

/// A frame in GPU memory, which must not change while this exists.
pub trait Surface: Send + Sync {
  fn planes(&self) -> Planes;
  /// Copies the frame to BGRA pixels.
  fn read(&self, width: u32, height: u32) -> Vec<u8>;
}

pub struct RenderImage {
  pub id: u64,
  width: u32,
  height: u32,
  // The pixels of a surface are read when they are first needed.
  bytes: OnceLock<Vec<u8>>,
  surface: Option<Arc<dyn Surface>>,
  premultiplied: bool,
  display_p3: bool,
  stream: Option<Stream>,
  dropped: bool,
}

/// The place of an image in a source that changes each frame: a canvas, a video or an animated image. The atlas
/// writes the frames of a stream into the tiles of old frames, so a frame uploads only the area that changed.
#[derive(Clone, Copy, Debug)]
pub struct Stream {
  pub id: u64,
  /// One more than the number of the frame before. A gap makes the atlas upload the whole frame.
  pub frame: u64,
  /// The area that changed since the frame before: left, top, right and bottom.
  pub changed: [u32; 4],
}

impl Stream {
  pub fn new_id() -> u64 {
    IMAGES.fetch_add(1, Relaxed)
  }
}

impl RenderImage {
  pub fn new(width: u32, height: u32, bytes: Vec<u8>) -> Self {
    assert_eq!(bytes.len(), width as usize * height as usize * 4);
    Self {
      id: IMAGES.fetch_add(1, Relaxed),
      width,
      height,
      bytes: bytes.into(),
      surface: None,
      premultiplied: false,
      display_p3: false,
      stream: None,
      dropped: false,
    }
  }
  pub fn from_surface(width: u32, height: u32, surface: Arc<dyn Surface>) -> Self {
    Self {
      width,
      height,
      bytes: OnceLock::new(),
      surface: Some(surface),
      ..Self::new(0, 0, Vec::new())
    }
  }
  #[cfg(target_os = "linux")]
  pub(crate) fn surface(&self) -> Option<&Arc<dyn Surface>> {
    self.surface.as_ref()
  }
  pub fn new_premultiplied(width: u32, height: u32, bytes: Vec<u8>) -> Self {
    Self {
      premultiplied: true,
      ..Self::new(width, height, bytes)
    }
  }
  pub fn is_premultiplied(&self) -> bool {
    self.premultiplied
  }
  /// Rounded premultiplied BGRA with one or two fractional planes.
  /// The first fractional byte is biased by 128, the second is unsigned.
  /// With one plane, fractional alpha marks truncated RGB samples.
  pub fn new_precise(width: u32, height: u32, planes: Vec<u8>) -> Self {
    let count = if planes.len() == width as usize * height as usize * 12 {
      3
    } else {
      2
    };
    let rows = height.checked_mul(count).expect("Image is too tall");
    Self::new_premultiplied(width, rows, planes).sized(width, height)
  }
  /// The pixels are Display P3, not sRGB.
  pub fn display_p3(self) -> Self {
    Self {
      display_p3: true,
      ..self
    }
  }
  pub fn is_display_p3(&self) -> bool {
    self.display_p3
  }
  pub fn streamed(self, stream: Stream) -> Self {
    Self {
      stream: Some(stream),
      ..self
    }
  }
  pub fn stream(&self) -> Option<Stream> {
    self.stream
  }
  /// The same image with no pixels, for when its tile holds them: it draws while the tile stays.
  pub fn without_bytes(&self) -> Self {
    Self {
      id: self.id,
      dropped: true,
      display_p3: self.display_p3,
      premultiplied: self.premultiplied,
      stream: self.stream,
      ..Self::new(0, 0, Vec::new())
    }
    .sized(self.width, self.height)
  }
  /// An image of this size with no pixels and no tile, which draws nothing.
  pub fn empty(width: u32, height: u32) -> Self {
    Self {
      dropped: true,
      ..Self::new(0, 0, Vec::new())
    }
    .sized(width, height)
  }
  fn sized(self, width: u32, height: u32) -> Self {
    Self {
      width,
      height,
      ..self
    }
  }
  pub fn is_dropped(&self) -> bool {
    self.dropped
  }
  #[cfg(test)]
  pub(crate) fn with_id(self, id: u64) -> Self {
    Self { id, ..self }
  }
  pub fn size(&self) -> Size<i32> {
    Size::new(self.width as i32, self.height as i32)
  }
  pub fn bytes(&self) -> &[u8] {
    let bytes = self.atlas_bytes();
    &bytes[..bytes
      .len()
      .min(self.width as usize * self.height as usize * 4)]
  }
  pub(crate) fn atlas_bytes(&self) -> &[u8] {
    self.bytes.get_or_init(|| match &self.surface {
      Some(surface) => surface.read(self.width, self.height),
      None => Vec::new(),
    })
  }
  pub fn into_bytes(mut self) -> Vec<u8> {
    self.take_bytes()
  }
  /// Takes the pixels for the next image. The empty image keeps its id, so its tile can still be released.
  pub fn take_bytes(&mut self) -> Vec<u8> {
    let mut bytes = self.bytes.take().unwrap_or_default();
    bytes.truncate(self.width as usize * self.height as usize * 4);
    (self.width, self.height) = (0, 0);
    self.surface = None;
    bytes
  }
}

impl std::fmt::Debug for RenderImage {
  fn fmt(&self, out: &mut std::fmt::Formatter) -> std::fmt::Result {
    write!(out, "image {} of {}x{}", self.id, self.width, self.height)
  }
}

impl PartialEq for RenderImage {
  fn eq(&self, image: &RenderImage) -> bool {
    image.id == self.id
  }
}

#[cfg(test)]
pub(crate) fn effect(content_mask: Clip<f32>) -> EffectState {
  EffectState {
    transform: None,
    opacity: 1.,
    color_matrix: None,
    linear: false,
    blur: 0.,
    shadow: None,
    blend_mode: BlendMode::Normal,
    clip: None,
    mask: None,
    backdrop: None,
    glass: None,
    content_mask,
    text_mask: None,
  }
}

#[cfg(test)]
mod tests;
