use super::PageState;
use crate::css;
use crate::css::properties::{Display, Overflow, Position, Prop};
use crate::dom::Document;
use crate::dom::{LEAVING, TOP_LAYER};
use crate::style;

thread_local! {
  // The breadth-first order of the bounds of the subtrees, kept for its memory.
  static ORDER: std::cell::Cell<Vec<(usize, usize)>> = const { std::cell::Cell::new(Vec::new()) };
  // The parsed shapes of `url()` clip paths, so a pointer that moves over the box only rasters a pixel.
  static CUTS: std::cell::RefCell<rustc_hash::FxHashMap<String, Option<std::rc::Rc<usvg::Tree>>>> =
    std::cell::RefCell::default();
}

const NONE: [f32; 4] = [
  f32::INFINITY,
  f32::INFINITY,
  f32::NEG_INFINITY,
  f32::NEG_INFINITY,
];

// Builds the bounds of the boxes in each subtree of the flat tree, with the parent and the place of each node.
fn build(
  doc: &Document,
  computed: &style::ComputedStyles,
  mirror: &crate::dom::LayoutMirror,
  ink: &mut crate::dom::geometry::Ink,
) {
  ink.rects.clear();
  ink.rects.resize(doc.nodes.len(), NONE);
  ink.up.clear();
  ink.up.resize(doc.nodes.len(), (u32::MAX, u32::MAX));
  ink.shared = false;
  let mut order = ORDER.take();
  order.push((0, usize::MAX));
  let mut at = 0;
  while let Some(&(id, parent)) = order.get(at) {
    ink.shared |= ink.up[id].1 != u32::MAX;
    ink.up[id] = (parent as u32, at as u32);
    order.extend((computed.flat_children(doc, id).iter()).map(|&child| (child, id)));
    order.extend((0..2).filter_map(|index| Some((doc.pseudo(id, index)?, id))));
    at += 1;
  }
  let rects = &mut ink.rects;
  for (id, parent) in order.drain(..).rev() {
    let [left, top, right, bottom] = &mut rects[id];
    if mirror.is_transformed(id) {
      [*left, *top, *right, *bottom] = [
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
        f32::INFINITY,
        f32::INFINITY,
      ];
    } else if let Some(&[x, y, width, height]) = mirror.get(&id)
      && width > 0.
      && height > 0.
    {
      (*left, *top) = (left.min(x), top.min(y));
      (*right, *bottom) = (right.max(x + width), bottom.max(y + height));
    }
    let own = rects[id];
    if let Some([left, top, right, bottom]) = rects.get_mut(parent) {
      (*left, *top) = (left.min(own[0]), top.min(own[1]));
      (*right, *bottom) = (right.max(own[2]), bottom.max(own[3]));
    }
  }
  ORDER.set(order);
}

// Whether a convex shape holds a point.
fn in_shape(
  shape: &[renderer::Point<renderer::Pixels>],
  at: renderer::Point<renderer::Pixels>,
) -> bool {
  // Twice the area of the triangle of a side and a point, with the sign of the whole shape.
  let cross = |a: usize, b: usize, c: renderer::Point<renderer::Pixels>| {
    let (ab, ac) = (shape[b] - shape[a], c - shape[a]);
    f64::from(ab.x.0) * f64::from(ac.y.0) - f64::from(ab.y.0) * f64::from(ac.x.0)
  };
  let turn: f64 = (2..shape.len())
    .map(|last| cross(0, last - 1, shape[last]))
    .sum();
  turn.abs() > 1e-3
    && (0..shape.len()).all(|side| cross(side, (side + 1) % shape.len(), at) * turn.signum() >= 0.)
}

// An ancestor, the clip in it, the blocks it makes once read, whether the point is in its border, and its matrix
// with 1 when that is 2D.
type Around = (
  usize,
  [f32; 4],
  Option<crate::render::effects::Establishes>,
  bool,
  Option<[f32; 5]>,
);

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Hit {
  // All the elements at the point, the topmost first.
  All,
  // The topmost element, like `elementFromPoint()`.
  First,
  // The text node nearest to the point, else the topmost element, like `caretPositionFromPoint()`.
  Caret,
}

// Where a node is with respect to the drawable content of a canvas.
#[derive(Clone, Copy, PartialEq)]
enum Drawn {
  Page,
  // In the drawable content of a canvas, which takes no pointer.
  Hidden,
  // In an element that the canvas drew.
  Shown,
}

// A node to visit, or a node that the point hit.
struct Pending {
  id: usize,
  clip: [f32; 4],
  hit: bool,
  depth: usize,
  drawn: Drawn,
  ring: bool,
}

// `First` and `Caret` give one node at most.
pub(crate) fn hit_test(
  doc: &Document,
  state: &PageState,
  computed: &style::ComputedStyles,
  viewport: [f32; 2],
  [x, y]: [f32; 2],
  mode: Hit,
) -> Vec<usize> {
  let mut nearest = Vec::new();
  // Built only when a `url()` clip path needs it.
  let ids = crate::render::effects::Ids::default();
  // Like Chrome, a box at the height of the point comes first, then the boxes below it, then the boxes above it.
  // Then the vertical and the horizontal distance of the point to the box.
  let gap = |[left, top, width, height]: [f32; 4]| {
    let rank = if y < top {
      1.
    } else if y > top + height {
      2.
    } else {
      0.
    };
    [
      rank,
      (top - y).max(y - top - height).max(0.),
      (left - x).max(x - left - width).max(0.),
    ]
  };
  let order = |a: &[f32; 3], b: &[f32; 3]| {
    (a[0].total_cmp(&b[0]))
      .then(a[1].total_cmp(&b[1]))
      .then(a[2].total_cmp(&b[2]))
  };
  let screen = [0., 0., viewport[0], viewport[1]];
  let up = |id: usize| {
    doc.nodes[id]
      .parent
      .or_else(|| state.tree.hosts.get(&id).copied())
  };
  let top: Vec<usize> = state
    .interaction
    .top_layer
    .iter()
    .copied()
    .filter(|&id| {
      doc.nodes[id].state & (TOP_LAYER | LEAVING) != 0
        && doc.nodes[id].tag != "html"
        && std::iter::successors(Some(id), |&id| up(id)).all(|id| {
          computed
            .values
            .get(id)
            .is_none_or(|style| style.display() != Some(Display::None))
        })
        && std::iter::successors(Some(id), |&id| up(id)).last() == Some(0)
    })
    .collect();
  let mut pending: Vec<Pending> = std::iter::once(0)
    .chain(top.iter().copied())
    .map(|id| Pending {
      id,
      clip: screen,
      hit: false,
      depth: 0,
      drawn: Drawn::Page,
      ring: false,
    })
    .collect();
  let mut hits = Vec::new();
  // The ancestors of the current node with the clips inside them and, once read, the containing blocks they
  // make. The last field is the matrix from the box to the window, once read.
  let mut path: Vec<Around> = Vec::new();
  let inside = |clip: [f32; 4]| x >= clip[0] && x < clip[2] && y >= clip[1] && y < clip[3];
  // A box hits only in its rectangle of the mirror unless it is transformed, so a subtree whose rectangles don't hold
  // the point has no hit. A caret takes text far from the point, so it visits all.
  let mirror = &state.geometry.mirror;
  let mut ink = state.geometry.ink.borrow_mut();
  let generation = mirror.generation();
  let key = (generation, doc.nodes.tree(), doc.nodes.hidden());
  if mode != Hit::Caret && ink.key != key {
    let same = (ink.key.1, ink.key.2) == (key.1, key.2)
      && !ink.shared
      && (ink.children.as_ref())
        .is_some_and(|children| std::rc::Rc::ptr_eq(children, &computed.children));
    match mirror.changed_since(ink.key.0).filter(|_| same) {
      // Only the changed nodes and the nodes above them take their bounds again, children first.
      Some(changed) => {
        const TAKEN: u32 = 1 << 31;
        let crate::dom::geometry::Ink { rects, up, .. } = &mut *ink;
        let mut order = ORDER.take();
        for &id in changed {
          // A node out of the tree has the place u32::MAX, which counts as taken.
          let mut id = id as usize;
          while let Some(&(parent, place)) = up.get(id)
            && place & TAKEN == 0
          {
            up[id].1 |= TAKEN;
            order.push((place as usize, id));
            id = parent as usize;
          }
        }
        order.sort_unstable_by(|a, b| b.cmp(a));
        for &(_, id) in &order {
          up[id].1 &= !TAKEN;
          rects[id] = match mirror.is_transformed(id) {
            true => [
              f32::NEG_INFINITY,
              f32::NEG_INFINITY,
              f32::INFINITY,
              f32::INFINITY,
            ],
            false => (computed.flat_children(doc, id).iter().copied())
              .chain((0..2).filter_map(|index| doc.pseudo(id, index)))
              .map(|child| rects[child])
              .chain(
                mirror
                  .get(&id)
                  .filter(|rect| rect[2] > 0. && rect[3] > 0.)
                  .map(|&[x, y, width, height]| [x, y, x + width, y + height]),
              )
              .fold(NONE, |[left, top, right, bottom], own| {
                [
                  left.min(own[0]),
                  top.min(own[1]),
                  right.max(own[2]),
                  bottom.max(own[3]),
                ]
              }),
          };
        }
        order.clear();
        ORDER.set(order);
        #[cfg(debug_assertions)]
        {
          let mut fresh = crate::dom::geometry::Ink::default();
          build(doc, computed, mirror, &mut fresh);
          assert!(
            fresh.rects == ink.rects && fresh.up == ink.up,
            "kept hit bounds differ"
          );
        }
      }
      None => {
        renderer::count!(InkBuilds);
        build(doc, computed, mirror, &mut ink);
        ink.children = Some(computed.children.clone());
      }
    }
    ink.key = key;
  }
  let ink = (mode != Hit::Caret).then_some(&ink.rects);
  while let Some(Pending {
    id,
    mut clip,
    hit,
    depth,
    mut drawn,
    mut ring,
  }) = pending.pop()
  {
    if hit {
      hits.push(id);
      continue;
    }
    if let Some(&[left, top, right, bottom]) = ink.and_then(|ink| ink.get(id))
      && !(x >= left && x <= right && y >= top && y <= bottom)
    {
      continue;
    }
    // The last frame marked each subtree with an out-of-flow box uncullable.
    if !inside(clip)
      && state
        .layout
        .cull
        .info
        .get(id)
        .is_some_and(|info| info.flags & crate::render::layout::cull::UNCULLABLE == 0)
    {
      continue;
    }
    if !state.layout.anchors.boxes.is_empty()
      && (state.layout.anchors.boxes.get(&id)).is_some_and(|found| found.hidden.get())
    {
      continue;
    }
    let node = &doc.nodes[id];
    let Some(style) = computed.values.get(id) else {
      continue;
    };
    if state.styles.inert(id) || style.display() == Some(Display::None) {
      continue;
    }
    path.truncate(depth);
    if drawn != Drawn::Page {
      drawn = match state.geometry.drawn.get(&id) {
        Some(place) => {
          // The clip is in the content box of the canvas.
          let canvas = (path.iter().rev()).find(|(id, ..)| doc.nodes[*id].tag == "canvas");
          if let (Some([x, y, width, height]), Some(&(canvas, ..))) = (place.clip, canvas)
            && let Some(&[left, top, wide, _]) = state.geometry.mirror.get(&canvas)
          {
            let (style, units) = (&computed.values[canvas], &computed.lengths[canvas]);
            let (border, padding) = (
              units.borders(style, wide),
              units.edges(style, css::properties::PADDING, wide),
            );
            let [x, y] = [
              x + left + border[3] + padding[3],
              y + top + border[0] + padding[0],
            ];
            clip = [
              clip[0].max(x),
              clip[1].max(y),
              clip[2].min(x + width),
              clip[3].min(y + height),
            ];
          }
          Drawn::Shown
        }
        None if node.attrs.contains_key("drawable") => Drawn::Hidden,
        None => drawn,
      };
    }
    // An out-of-flow box gets only the clip of its containing block, as the renderer draws it. That clip
    // holds the clip of each box between, so a box without a clip keeps it.
    if (clip != screen || ring)
      && let Some(escape) = style.position().filter(|position| position.is_absolute())
    {
      (clip, ring) = path
        .iter_mut()
        .rev()
        .find_map(|(id, clip, made, ring, _)| {
          let made =
            made.get_or_insert_with(|| crate::render::effects::establishes(&computed.values[*id]));
          (if escape == Position::Fixed {
            made.fixed
          } else {
            made.absolute
          })
          .then_some((*clip, *ring))
        })
        .unwrap_or((screen, false));
    }
    // In the border of such a box, its boxes with layers of their own miss the pointer.
    if ring && layered(doc, computed, id, style, up(id)) {
      clip = [f32::INFINITY; 4];
    }
    let canvas = style::drawable_canvas(node, style);
    if inside(clip)
      && let Some(&[left, top, width, height]) = state.geometry.mirror.get(&id)
    {
      let size = renderer::size(renderer::px(width), renderer::px(height));
      let rect = renderer::Rect::new(renderer::point(renderer::px(left), renderer::px(top)), size);
      let at = renderer::point(renderer::px(x), renderer::px(y));
      let contained = style.get(Prop::CONTAIN).is_some_and(|value| {
        ["paint", "strict", "content"]
          .iter()
          .any(|kind| value.contains(kind))
      }) && !matches!(
        style.display().unwrap_or(Display::Inline),
        Display::Inline | Display::Contents
      ) || style
        .get(Prop::CONTENT_VISIBILITY)
        .is_some_and(|value| value != "visible")
        && (state.layout.cull.info.get(id))
          .is_some_and(|info| info.flags & crate::render::layout::cull::SKIPS != 0);
      let axes = style.overflow().map(|value| {
        canvas
          || contained
          || drawn != Drawn::Hidden
            && value.is_some_and(|value| {
              matches!(
                value,
                Overflow::Hidden | Overflow::Clip | Overflow::Auto | Overflow::Scroll
              )
            })
      });
      let clips = canvas
        || drawn != Drawn::Hidden
          && axes.contains(&true)
          && !super::viewport_overflow(doc, computed, id);
      let out = x < left || x >= left + width || y < top || y >= top + height;
      let margin = clips && style.contains(Prop::OVERFLOW_CLIP_MARGIN);
      let rounded = !node.tag.starts_with('#')
        && (clips || !out)
        && crate::render::effects::clip::RADII
          .iter()
          .any(|&prop| style.contains(prop));
      // A point outside the bounds is outside a clip on both axes.
      let far = clips && out && axes == [true; 2] && !margin;
      let clip_value = (!node.tag.starts_with('#'))
        .then(|| {
          style
            .get(Prop::CLIP_PATH)
            .or(style.get(Prop::WEBKIT_CLIP_PATH))
        })
        .flatten();
      let clip_url = clip_value.filter(|value| value.starts_with("url("));
      let clip_path = clip_value.and_then(css::value::shape::Shaped::parse);
      path.push((id, clip, None, ring, None));
      // The size of a transformed box and the point in it.
      let local = (!far
        && (clips || !out || clip_path.is_some() || clip_url.is_some())
        && state.geometry.mirror.is_transformed(id)
        && !state.geometry.text_transforms.contains_key(&id)
        && !node.tag.starts_with('#'))
      .then(|| local_point(&mut path, computed, state, [x, y]))
      .flatten();
      path.pop();
      let point = at;
      let (rect, at) = match local {
        Some((size, [x, y])) => (
          renderer::Rect::new(
            Default::default(),
            renderer::size(renderer::px(size[0]), renderer::px(size[1])),
          ),
          renderer::point(renderer::px(x), renderer::px(y)),
        ),
        None => (rect, at),
      };
      let corners = match rounded && !far {
        false => renderer::Radii::default(),
        true => crate::render::effects::clip::radii(style, &computed.lengths[id], || {
          [rect.size.width, rect.size.height].map(f32::from)
        })
        .resolve(rect.size),
      };
      // Like Chrome, a point outside the shape of a `clip-path` misses the box and the boxes in it.
      let cut_url = || {
        let (size, [x, y]) = local.unwrap_or(([width, height], [x - left, y - top]));
        let units = &computed.lengths[id];
        let clip = clip_url.and_then(|value| {
          crate::render::effects::clip::clip(value, style, units, size, doc, Some(computed), &ids)
        });
        let Some(crate::render::effects::clip::Clip::Shape(shape, _)) = clip else {
          return false;
        };
        let tree = CUTS.with_borrow_mut(|cuts| {
          if let Some(tree) = cuts.get(&shape) {
            return tree.clone();
          }
          if cuts.len() >= 16 {
            cuts.clear();
          }
          let source = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1\" height=\"1\" viewBox=\"0 0 1 1\">{shape}</svg>"
          );
          let tree = crate::render::raster::svg::svg_tree(&source, &Default::default()).ok();
          cuts.entry(shape).insert_entry(tree.map(std::rc::Rc::new)).get().clone()
        });
        // The pixel at the origin covers the point.
        let at = ([1.; 2], [1., 0., 0., 1., 0.5 - x, 0.5 - y]);
        tree.is_some_and(|tree| {
          crate::render::raster::svg::svg_pixels(&tree, 1, 1, Some(at))
            .is_ok_and(|pixels| pixels.pixel(0, 0).is_none_or(|pixel| pixel.alpha() < 128))
        })
      };
      let cut = clip_url.is_some() && cut_url()
        || clip_path.is_some_and(|clip_path| {
          use css::value::shape;
          let (size, [x, y]) = local.unwrap_or(([width, height], [x - left, y - top]));
          let units = &computed.lengths[id];
          let reference = clip_path.reference;
          let [top, right, bottom, left] =
            crate::render::effects::clip::insets(reference, style, units, size);
          let inner = [
            (size[0] - left - right).max(0.),
            (size[1] - top - bottom).max(0.),
          ];
          let outline = match &clip_path.shape {
            Some(shape) => shape.outline(units, inner, None),
            None => Some(shape::rounded(
              [0., 0., inner[0], inner[1]],
              crate::render::effects::clip::edge_radii(reference, style, units, size),
            )),
          };
          let Some(outline) = outline else {
            return false;
          };
          let [x, y] = [x - left, y - top];
          let points = shape::Track::new(&outline).points();
          let mut winding = 0;
          for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
            if (a[1] <= y) != (b[1] <= y) {
              let cross = (b[0] - a[0]) * (y - a[1]) - (x - a[0]) * (b[1] - a[1]);
              winding += if b[1] > a[1] {
                i32::from(cross > 0.)
              } else {
                -i32::from(cross < 0.)
              };
            }
          }
          match clip_path.shape.as_ref().is_some_and(|shape| shape.even()) {
            true => winding % 2 == 0,
            false => winding == 0,
          }
        });
      let selectable = !style
        .get(Prop::POINTER_EVENTS)
        .is_some_and(|value| value == "none")
        && !style
          .get(Prop::VISIBILITY)
          .is_some_and(|value| matches!(value, "hidden" | "collapse"));
      if mode == Hit::Caret && node.tag == "#text" && selectable && height > 0. {
        nearest.push((id, gap([left, top, width, height])));
      }
      let within = |[left, top, width, height]: [f32; 4], x, y| {
        width > 0. && height > 0. && x >= left && x < left + width && y >= top && y < top + height
      };
      // A node without a shape of its own is hidden with the box around it.
      let shapes = &state.geometry.shapes;
      let shape_of = |id: usize| {
        (shapes.get(&id)).filter(|_| computed.values[id].display() != Some(Display::Contents))
      };
      let shape = shape_of(id).filter(|_| !shapes.is_empty());
      let shown = shapes.is_empty()
        || shape.is_some()
        || (path.iter().rev())
          .find_map(|(id, ..)| shape_of(*id))
          .is_none_or(|shape| !shape.is_empty());
      let hit = || {
        if let Some(shape) = shape {
          return in_shape(shape, point);
        }
        if let Some(text) = state.geometry.text_transforms.get(&id) {
          let [dx, dy] = state.geometry.scroll_shift(&state.styles.walk, id);
          let point = point - renderer::point(renderer::px(dx), renderer::px(dy));
          return text.transform.local_point(point).is_some_and(|p| {
            if text.parts.is_empty() {
              within(text.bounds, p.x.0, p.y.0)
            } else {
              text.parts.iter().any(|r| within(*r, p.x.0, p.y.0))
            }
          });
        }
        if let Some(parts) = state.geometry.fragments.get(&id) {
          return parts.iter().any(|r| within(*r, x, y));
        }
        if local.is_some() {
          return rect.contains(at);
        }
        !out && width > 0. && height > 0.
      };
      if shown
        && !cut
        && (mode == Hit::Caret || !node.tag.starts_with('#'))
        && hit()
        && (node.tag.starts_with('#')
          || shape.is_some_and(|shape| shape.len() != 4)
          || corners.contains(rect, at))
        && selectable
        && drawn != Drawn::Hidden
      {
        pending.push(Pending {
          id,
          clip,
          hit: true,
          depth,
          drawn,
          ring: false,
        });
      }
      // A canvas shows its drawable content only inside its box.
      if canvas {
        drawn = Drawn::Hidden;
      }
      let nowhere = [
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
      ];
      if far || cut {
        clip = nowhere;
      }
      let (size, [x, y]) = local.unwrap_or(([width, height], [x - left, y - top]));
      // Most points are farther from the edges than all of the borders and paddings.
      let deep = || {
        state.layout.content_size(id).is_some_and(|inner| {
          let room = [size[0] - inner[0], size[1] - inner[1]];
          (room[0]..=size[0] - room[0]).contains(&x) && (room[1]..=size[1] - room[1]).contains(&y)
        })
      };
      if clips && !far && (rounded || margin || !deep()) {
        let units = &computed.lengths[id];
        let borders = units.borders(style, size[0]);
        let mut edges = borders;
        let clipped = margin
          && style.overflow().into_iter().all(|value| {
            value == Some(Overflow::Clip)
              || contained && value.is_none_or(|value| value == Overflow::Visible)
          });
        if let Some(value) = style.get(Prop::OVERFLOW_CLIP_MARGIN).filter(|_| clipped)
          && let Some(renderer::ClipMargin { sides, reach }) =
            crate::render::effects::clip::margin(value, style, units, size[0])
        {
          let sides = [sides.top, sides.right, sides.bottom, sides.left];
          edges = std::array::from_fn(|side| borders[side] - f32::from(sides[side] + reach));
        }
        // Like Chrome, a box with a layer of its own lets the pointer in to its border box, and corners turn
        // the clip margin off.
        let past = |edges: [f32; 4], axes: [bool; 2]| {
          axes[0] && !(edges[3]..size[0] - edges[1]).contains(&x)
            || axes[1] && !(edges[0]..size[1] - edges[2]).contains(&y)
        };
        let shut = if !corners.is_zero() {
          let edges: [f32; 4] = std::array::from_fn(|side| edges[side].max(borders[side]));
          let at = renderer::point(renderer::px(x), renderer::px(y));
          let inner = renderer::Rect::between(
            renderer::point(renderer::px(edges[3]), renderer::px(edges[0])),
            renderer::point(
              renderer::px(size[0] - edges[1]),
              renderer::px(size[1] - edges[2]),
            ),
          );
          let [top, right, bottom, left] = edges.map(renderer::px);
          past(edges, [true; 2]) || !corners.inset(top, right, bottom, left).contains(inner, at)
        } else {
          past(edges, axes) && {
            ring = layered(doc, computed, id, style, up(id));
            !ring || past(edges.map(|side| side.min(0.)), axes)
          }
        };
        if shut {
          clip = nowhere;
        }
      }
    }
    // The fallback content of a canvas has no boxes, and skipped contents take no pointer.
    if node.tag == "canvas" && !canvas
      || crate::render::layout::cull::skipping(doc, &state.layout, computed, id, false)
    {
      continue;
    }
    path.push((id, clip, None, ring, None));
    pending.extend(
      (computed.flat_children(doc, id).iter().copied())
        .chain((0..2).filter_map(|index| doc.pseudo(id, index)))
        .filter(|child| !top.contains(child))
        .map(|id| Pending {
          id,
          clip,
          hit: false,
          depth: depth + 1,
          drawn,
          ring,
        }),
    );
  }
  hits.sort_by_cached_key(|&id| {
    let painted = |id: usize| {
      std::iter::successors(Some(id), |&id| up(id))
        .find_map(|id| {
          state
            .layout
            .painted
            .get(id)
            .copied()
            .filter(|&order| order > 0)
        })
        .unwrap_or(0)
    };
    // Elements that a canvas drew are above the canvas, the last one drawn first.
    let drawn = std::iter::successors(Some(id), |&id| doc.nodes[id].parent)
      .filter(|_| !state.geometry.drawn.is_empty())
      .find_map(|at| Some((at, state.geometry.drawn.get(&at)?.order)));
    std::cmp::Reverse(match drawn {
      Some((element, order)) => {
        let canvas = std::iter::successors(doc.nodes[element].parent, |&id| doc.nodes[id].parent)
          .find(|&id| doc.nodes[id].tag == "canvas");
        (canvas.map_or(0, painted), order, painted(id))
      }
      None => (painted(id), 0, 0),
    })
  });
  // A box of `::before` or `::after` hits its element.
  if !doc.pseudos.is_empty() {
    let mut seen = rustc_hash::FxHashSet::default();
    hits = (hits.into_iter())
      .map(|id| match doc.pseudo_index(id) {
        0 => id,
        _ => doc.nodes[id].parent.unwrap_or(id),
      })
      .filter(|&id| seen.insert(id))
      .collect();
  }
  for &id in top.iter().rev() {
    if hits
      .first()
      .is_some_and(|&hit| std::iter::successors(Some(hit), |&hit| up(hit)).any(|hit| hit == id))
    {
      break;
    }
    if !state.styles.inert(id)
      && computed
        .extras(id)
        .backdrop
        .as_ref()
        .is_some_and(|backdrop| {
          backdrop.get(Prop::POINTER_EVENTS) != Some("none")
            && backdrop
              .get(Prop::VISIBILITY)
              .is_none_or(|value| value == "visible")
            && backdrop.display() != Some(Display::None)
        })
      && x >= 0.
      && y >= 0.
      && x < viewport[0]
      && y < viewport[1]
    {
      hits.insert(0, id);
      break;
    }
  }
  if mode == Hit::Caret {
    if let Some(&id) = hits.first()
      && doc.nodes[id].tag == "#text"
    {
      return vec![id];
    }
    let target = hits.first().copied();
    let editable = |id: usize| {
      std::iter::successors(Some(id), |&id| doc.nodes[id].parent)
        .find_map(|id| doc.nodes[id].content_editable())
        .unwrap_or(false)
    };
    let editing = target.is_some_and(editable);
    // Like Chrome: the line nearest to the point, then the nearest text on it. An editable target takes
    // only its editable text.
    let text = nearest
      .into_iter()
      .filter(|&(id, _)| {
        std::iter::successors(doc.nodes[id].parent, |&id| doc.nodes[id].parent)
          .any(|id| Some(id) == target)
          && (!editing || editable(id))
      })
      .map(|(id, key)| {
        let distance = state
          .geometry
          .fragments
          .get(&id)
          .filter(|_| key[0] == 0.)
          .and_then(|parts| parts.iter().copied().map(gap).min_by(order))
          .unwrap_or(key);
        (id, distance)
      })
      .min_by(|a, b| order(&a.1, &b.1))
      .map(|(id, _)| id);
    return text.or(target).into_iter().collect();
  }
  if mode == Hit::First {
    hits.truncate(1);
    if hits.is_empty() && x >= 0. && y >= 0. && x < viewport[0] && y < viewport[1] {
      hits.extend((doc.nodes[0].children.iter()).find(|&&id| !doc.nodes[id].tag.starts_with('#')));
    }
  }
  hits
}

// Whether Chrome gives the box a paint layer of its own.
fn layered(
  doc: &Document,
  computed: &crate::style::ComputedStyles,
  id: usize,
  style: &css::properties::Style,
  parent: Option<usize>,
) -> bool {
  let made = crate::render::effects::establishes(style);
  made.stacking
    || made.absolute
    || matches!(
      doc.nodes[id].tag.as_str(),
      "iframe" | "svg" | "input" | "textarea" | "video" | "canvas" | "embed" | "object"
    )
    || style
      .get(Prop::Z_INDEX)
      .is_some_and(|value| value.parse::<i32>().is_ok())
      && parent
        .and_then(|parent| computed.values.get(parent)?.display())
        .is_some_and(|display| display.is_flex() || display.is_grid())
}

// The size of the last box of a path without its transforms, and the point in its space. The center of a box stays
// the center of its bounds.
fn local_point(
  path: &mut [Around],
  computed: &crate::style::ComputedStyles,
  state: &super::PageState,
  point: [f32; 2],
) -> Option<([f32; 2], [f32; 2])> {
  let size = |node: usize| {
    let (style, units) = (computed.values.get(node)?, computed.lengths.get(node)?);
    let inner = state.layout.content_size(node)?;
    let sides = crate::render::effects::clip::insets(Some("content-box"), style, units, inner);
    Some([
      inner[0] + sides[1] + sides[3],
      inner[1] + sides[0] + sides[2],
    ])
  };
  // Each box resolves its transform once in a hit test: the boxes in it take its matrix.
  let known = path.iter().rposition(|entry| entry.4.is_some());
  let mut m = known
    .and_then(|at| path[at].4)
    .unwrap_or([1., 0., 0., 1., 1.]);
  for entry in &mut path[known.map_or(0, |at| at + 1)..] {
    let node = entry.0;
    let style = (state.styles.animating.get(&node)).or(computed.values.get(node))?;
    if super::effects::TRANSFORM_PROPS
      .iter()
      .any(|&prop| style.get(prop).is_some_and(|value| value != "none"))
      && let Some(size) = size(node)
    {
      let [w, h] = size.map(renderer::px);
      let bounds = renderer::Rect::new(Default::default(), renderer::size(w, h));
      if let Some(t) =
        css::value::transform::transform(style, &computed.lengths[node], bounds, None)
      {
        let flat = [t[2], t[3], t[6], t[7], t[8], t[9], t[11]] == [0.; 7];
        m = [
          m[0] * t[0] + m[2] * t[1],
          m[1] * t[0] + m[3] * t[1],
          m[0] * t[4] + m[2] * t[5],
          m[1] * t[4] + m[3] * t[5],
          if flat { m[4] } else { 0. },
        ];
      }
    }
    entry.4 = Some(m);
  }
  let id = path.last()?.0;
  let &[left, top, width, height] = state.geometry.mirror.get(&id)?;
  let det = m[0] * m[3] - m[1] * m[2];
  // The bounds of a box give its size, unless its turn is near 45 degrees or in 3D.
  let [a, b, c, d, flat] = m.map(f32::abs);
  let share = a * d - b * c;
  let size = match flat != 0. && share.abs() > 0.2 {
    true => [
      (width * d - height * c) / share,
      (height * a - width * b) / share,
    ],
    false => size(id)?,
  };
  let [x, y] = [point[0] - left - width / 2., point[1] - top - height / 2.];
  (det.abs() > 1e-6).then(|| {
    (
      size,
      [
        size[0] / 2. + (x * m[3] - y * m[2]) / det,
        size[1] / 2. + (y * m[0] - x * m[1]) / det,
      ],
    )
  })
}

#[cfg(test)]
mod tests {
  use super::{Hit, hit_test};
  use crate::dom::Document;
  use crate::render::PageState;

  const VIEWPORT: [f32; 2] = [800., 600.];

  // A page with boxes from `rects` by id attribute. Other boxes get no rectangle.
  fn page(html: &str, rects: &[(&str, [f32; 4])]) -> (Document, PageState) {
    let mut doc = Document::parse(html);
    let mut state = PageState::default();
    state.restyle(&mut doc, VIEWPORT);
    for (id, node) in doc.nodes.iter().enumerate() {
      if let Some(&(_, rect)) =
        (node.attrs.get("id")).and_then(|name| rects.iter().find(|(other, _)| other == name))
      {
        state.geometry.mirror.insert(id, rect);
      } else if matches!(node.tag.as_str(), "html" | "body") {
        state
          .geometry
          .mirror
          .insert(id, [0., 0., VIEWPORT[0], VIEWPORT[1]]);
      }
    }
    (doc, state)
  }

  fn first(doc: &mut Document, state: &mut PageState, at: [f32; 2]) -> Option<String> {
    let computed = state.restyle(doc, VIEWPORT);
    let hits = hit_test(doc, state, &computed, VIEWPORT, at, Hit::First);
    hits.first().map(|&id| {
      let node = &doc.nodes[id];
      node
        .attrs
        .get("id")
        .cloned()
        .unwrap_or_else(|| node.tag.clone())
    })
  }

  #[test]
  fn hits_boxes_outside_their_parents() {
    let (mut doc, mut state) = page(
      "<body><div id=a style='height:20px'><p id=b></p></div>\
       <div id=c style='position:relative'><i id=d style='position:absolute'></i></div>\
       <div id=e><b id=f style='transform:translateX(300px)'></b></div></body>",
      &[
        ("a", [0., 0., 100., 20.]),
        ("b", [0., 0., 100., 200.]),
        ("c", [0., 300., 100., 50.]),
        ("d", [500., 500., 50., 50.]),
        ("e", [0., 400., 100., 50.]),
        ("f", [300., 400., 50., 50.]),
      ],
    );
    let f = doc.nodes.iter().position(|node| node.tag == "b").unwrap();
    state.geometry.mirror.transformed(f, true);
    let mut hit = |at| first(&mut doc, &mut state, at);
    assert_eq!(hit([50., 150.]).as_deref(), Some("b"));
    assert_eq!(hit([520., 520.]).as_deref(), Some("d"));
    assert_eq!(hit([320., 420.]).as_deref(), Some("f"));
    assert_eq!(hit([50., 320.]).as_deref(), Some("c"));
    assert_eq!(hit([700., 100.]).as_deref(), Some("body"));
  }

  // The shape of a `url()` clip path parses once, and each point still hits by it.
  #[test]
  fn url_clip_paths_hit_by_their_shape() {
    let (mut doc, mut state) = page(
      "<body><svg width=0 height=0><clipPath id=c><circle cx=50 cy=50 r=40 /></clipPath></svg>\
       <div id=u style='clip-path:url(#c)'><div id=k></div></div></body>",
      &[("u", [0., 0., 100., 100.]), ("k", [0., 0., 100., 100.])],
    );
    let mut hit = |at| first(&mut doc, &mut state, at);
    for _ in 0..2 {
      assert_eq!(hit([5., 5.]).as_deref(), Some("body"));
      assert_eq!(hit([50., 50.]).as_deref(), Some("k"));
      assert_eq!(hit([15., 50.]).as_deref(), Some("k"));
      assert_eq!(hit([95., 50.]).as_deref(), Some("body"));
    }
    assert_eq!(super::CUTS.with_borrow(|cuts| cuts.len()), 1);
  }

  #[test]
  fn hits_a_box_where_it_moved_since_the_last_hit() {
    let (mut doc, mut state) = page(
      "<body><div id=a><p id=b></p></div><div id=c></div></body>",
      &[
        ("a", [0., 0., 100., 20.]),
        ("b", [0., 0., 100., 20.]),
        ("c", [0., 20., 100., 20.]),
      ],
    );
    assert_eq!(
      first(&mut doc, &mut state, [50., 300.]).as_deref(),
      Some("body")
    );
    let b = doc.nodes.iter().position(|node| node.tag == "p").unwrap();
    state.geometry.mirror.insert(b, [0., 290., 100., 20.]);
    assert_eq!(
      first(&mut doc, &mut state, [50., 300.]).as_deref(),
      Some("b")
    );
    state.geometry.mirror.insert(b, [200., 290., 100., 20.]);
    assert_eq!(
      first(&mut doc, &mut state, [250., 300.]).as_deref(),
      Some("b")
    );
    assert_eq!(
      first(&mut doc, &mut state, [50., 300.]).as_deref(),
      Some("body")
    );
  }

  // Nested scrollers with sticky and fixed boxes, a transformed box, a dialog in the top layer and a list.
  const SCROLLS: &str = "<style>#s1,#s2{overflow:auto}#st{position:sticky}#fx{position:fixed}\
    #d::backdrop{display:none}.b::before{content:'x';display:block}</style><body><div id=s1><div id=c1><p id=a1></p><p id=a2></p>\
    <div id=s2><div id=c2><i id=b1></i><i id=b2></i></div></div><span id=st></span><em id=fx></em></div></div>\
    <div id=t style='transform:translateX(0)'><b id=tb></b></div><dialog id=d popover open><a id=da></a></dialog>\
    <section id=list><u id=u1></u><u id=u2></u></section></body>";
  const RECTS: &[(&str, [f32; 4])] = &[
    ("s1", [0., 0., 400., 300.]),
    ("c1", [0., 0., 400., 1000.]),
    ("a1", [0., 0., 400., 50.]),
    ("a2", [0., 100., 400., 50.]),
    ("s2", [0., 200., 200., 100.]),
    ("c2", [0., 200., 200., 500.]),
    ("b1", [0., 200., 200., 50.]),
    ("b2", [0., 350., 200., 50.]),
    ("st", [300., 0., 100., 20.]),
    ("fx", [600., 500., 100., 50.]),
    ("t", [500., 0., 100., 100.]),
    ("tb", [700., 150., 50., 50.]),
    ("d", [450., 300., 100., 100.]),
    ("da", [450., 300., 50., 50.]),
    ("list", [0., 320., 400., 200.]),
    ("u1", [0., 320., 400., 50.]),
    ("u2", [0., 380., 400., 50.]),
  ];

  fn named(doc: &Document, name: &str) -> usize {
    (doc.nodes.iter())
      .position(|node| node.attrs.get("id").is_some_and(|id| id == name))
      .unwrap()
  }

  fn scrolls_page() -> (Document, PageState) {
    let (mut doc, mut state) = page(SCROLLS, RECTS);
    let [t, d] = ["t", "d"].map(|name| named(&doc, name));
    state.geometry.mirror.transformed(t, true);
    doc.nodes[d].state |= crate::dom::POPOVER;
    state.interaction.top_layer.push(d);
    (doc, state)
  }

  // Moves the boxes in a scroller as a scroll does: fixed boxes and the top layer stay, sticky boxes get a place.
  fn scroll(doc: &Document, state: &mut PageState, name: &str, by: [f32; 2]) {
    let walk = &state.styles.walk;
    let id = if name == "html" { 1 } else { named(doc, name) };
    let start = walk.place(id).unwrap() as usize;
    let (nodes, range) = (walk.snapshot(), start + 1..start + walk.span(id));
    state.geometry.shift(&nodes[range.clone()], by);
    for name in ["fx", "d", "da"] {
      let id = named(doc, name);
      if nodes[range.clone()]
        .iter()
        .any(|&(node, _)| node as usize == id)
      {
        state.geometry.mirror.shift(id, [-by[0], -by[1]]);
      }
    }
    let st = named(doc, "st");
    if let Some(&[x, y, width, height]) = state.geometry.mirror.get(&st) {
      state
        .geometry
        .mirror
        .insert(st, [x, y.max(0.), width, height]);
    }
  }

  fn builds() -> u64 {
    let at = (renderer::perf::names().split(' '))
      .position(|name| name == "InkBuilds")
      .unwrap();
    renderer::perf::take()[at]
  }

  #[test]
  fn hits_stay_right_after_scrolls_and_changes() {
    let (mut doc, mut state) = scrolls_page();
    assert_eq!(
      first(&mut doc, &mut state, [10., 110.]).as_deref(),
      Some("a2")
    );
    assert_eq!(
      first(&mut doc, &mut state, [10., 260.]).as_deref(),
      Some("c2")
    );
    assert_eq!(
      first(&mut doc, &mut state, [710., 160.]).as_deref(),
      Some("tb")
    );
    builds();
    // A scroller inside a scroller.
    scroll(&doc, &mut state, "s2", [0., -100.]);
    assert_eq!(
      first(&mut doc, &mut state, [10., 260.]).as_deref(),
      Some("b2")
    );
    assert_eq!(
      first(&mut doc, &mut state, [10., 210.]).as_deref(),
      Some("c2")
    );
    // The scroller around it, with sticky and fixed boxes.
    scroll(&doc, &mut state, "s1", [0., -150.]);
    assert_eq!(
      first(&mut doc, &mut state, [10., 110.]).as_deref(),
      Some("b2")
    );
    assert_eq!(
      first(&mut doc, &mut state, [310., 5.]).as_deref(),
      Some("st")
    );
    assert_eq!(
      first(&mut doc, &mut state, [610., 510.]).as_deref(),
      Some("fx")
    );
    assert_eq!(
      first(&mut doc, &mut state, [10., 10.]).as_deref(),
      Some("c1")
    );
    // The root, with the transformed box and the top layer.
    scroll(&doc, &mut state, "html", [0., -120.]);
    assert_eq!(
      first(&mut doc, &mut state, [710., 40.]).as_deref(),
      Some("tb")
    );
    assert_eq!(
      first(&mut doc, &mut state, [710., 160.]).as_deref(),
      Some("body")
    );
    assert_eq!(
      first(&mut doc, &mut state, [460., 310.]).as_deref(),
      Some("da")
    );
    assert_eq!(
      first(&mut doc, &mut state, [610., 510.]).as_deref(),
      Some("fx")
    );
    assert_eq!(
      first(&mut doc, &mut state, [10., 210.]).as_deref(),
      Some("u1")
    );
    assert_eq!(builds(), 0, "a scroll builds no bounds");
    // A layout after the scroll.
    let u2 = named(&doc, "u2");
    state.geometry.mirror.insert(u2, [600., 250., 50., 50.]);
    assert_eq!(
      first(&mut doc, &mut state, [610., 260.]).as_deref(),
      Some("u2")
    );
    let t = named(&doc, "t");
    state.geometry.mirror.transformed(t, false);
    assert_eq!(
      first(&mut doc, &mut state, [710., 40.]).as_deref(),
      Some("tb")
    );
    assert_eq!(builds(), 0, "a layout builds no bounds");
    // A new node and a removed node.
    let list = named(&doc, "list");
    doc.nodes.push(crate::dom::Node {
      tag: "u".into(),
      parent: Some(list),
      ..Default::default()
    });
    let added = doc.nodes.len() - 1;
    doc.nodes[list].children.push(added);
    state.geometry.mirror.insert(added, [700., 500., 50., 50.]);
    assert_eq!(
      first(&mut doc, &mut state, [710., 510.]).as_deref(),
      Some("u")
    );
    doc.nodes[list].children.retain(|&id| id != u2);
    doc.nodes[u2].parent = None;
    state.geometry.forget(u2);
    assert_eq!(
      first(&mut doc, &mut state, [610., 260.]).as_deref(),
      Some("body")
    );
    scroll(&doc, &mut state, "html", [0., -10.]);
    assert_eq!(
      first(&mut doc, &mut state, [710., 495.]).as_deref(),
      Some("u")
    );
    assert_eq!(builds(), 2);
  }

  // The kept bounds, after scrolls, layouts, transforms, pseudo-elements and new and removed nodes, hit as bounds
  // built from nothing.
  #[test]
  fn kept_bounds_hit_like_new_bounds() {
    let (mut doc, mut state) = scrolls_page();
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut random = |below: u64| {
      seed ^= seed << 13;
      seed ^= seed >> 7;
      seed ^= seed << 17;
      seed % below
    };
    let mut added = Vec::new();
    let mut scrolled = 0;
    first(&mut doc, &mut state, [0., 0.]);
    for step in 0..400 {
      let elements: Vec<usize> = (doc.nodes.iter().enumerate())
        .filter(|(id, node)| *id > 1 && node.tag.len() <= 7 && !node.tag.starts_with(['#', ':']))
        .filter(|(id, _)| state.styles.walk.contains(*id))
        .map(|(id, _)| id)
        .collect();
      let pick = elements[random(elements.len() as u64) as usize];
      let op = random(10);
      match op {
        0..=3 => {
          let by = [random(9) as f32 - 4., random(61) as f32 - 30.];
          scroll(
            &doc,
            &mut state,
            ["html", "s1", "s2"][random(3) as usize],
            by,
          );
          scrolled += 1;
        }
        4 | 5 => {
          let rect = [
            random(800) as f32 - 50.,
            random(700) as f32 - 50.,
            random(300) as f32,
            random(200) as f32,
          ];
          state.geometry.mirror.insert(pick, rect);
        }
        6 => {
          let on = !state.geometry.mirror.is_transformed(pick);
          state.geometry.mirror.transformed(pick, on);
        }
        7 => {
          let list = named(&doc, "list");
          let parent = [list, pick][random(2) as usize];
          doc.nodes.push(crate::dom::Node {
            tag: "u".into(),
            parent: Some(parent),
            ..Default::default()
          });
          let id = doc.nodes.len() - 1;
          doc.nodes[parent].children.push(id);
          let rect = [random(700) as f32, random(500) as f32, 60., 40.];
          state.geometry.mirror.insert(id, rect);
          added.push(id);
        }
        8 if !added.is_empty() => {
          let id = added.swap_remove(random(added.len() as u64) as usize);
          let parent = doc.nodes[id].parent.unwrap();
          doc.nodes[parent].children.retain(|&child| child != id);
          doc.nodes[id].parent = None;
          state.geometry.forget(id);
        }
        _ => {
          let node = doc.nodes.edit(pick).unwrap();
          match node.attrs.contains_key("class") {
            true => {
              node.attrs.remove("class");
            }
            false => node.attrs.set("class", "b"),
          }
          state.styles.invalidate();
        }
      }
      let computed = state.restyle(&mut doc, VIEWPORT);
      for (&element, slots) in &doc.pseudos {
        for &pseudo in slots.iter().filter(|&&pseudo| pseudo != 0) {
          if state.geometry.mirror.get(&pseudo).is_none() {
            let &[x, y, ..] = state.geometry.mirror.get(&element).unwrap_or(&[0.; 4]);
            state
              .geometry
              .mirror
              .insert(pseudo, [x + 300., y + 200., 30., 20.]);
          }
        }
      }
      builds();
      let points: Vec<[f32; 2]> = (0..60)
        .map(|_| [random(900) as f32 - 50., random(700) as f32 - 50.])
        .collect();
      let kept: Vec<_> = (points.iter())
        .map(|&at| hit_test(&doc, &state, &computed, VIEWPORT, at, Hit::All))
        .collect();
      if op <= 6 {
        assert_eq!(builds(), 0, "step {step} built the bounds again");
      }
      let old = state.geometry.ink.take();
      for (at, kept) in points.iter().zip(&kept) {
        let new = hit_test(&doc, &state, &computed, VIEWPORT, *at, Hit::All);
        assert_eq!(&new, kept, "step {step} at {at:?}");
      }
      assert!(
        old.rects == state.geometry.ink.borrow().rects,
        "step {step}"
      );
      state.geometry.ink.replace(old);
    }
    assert!(scrolled > 100 && !doc.pseudos.is_empty());
  }

  // cargo test -p omapp-runtime --release --lib render::hit -- --ignored --nocapture hover_on_a_long_page
  #[test]
  #[ignore = "benchmark"]
  fn hover_on_a_long_page() {
    let rows = 2500;
    let html = format!(
      "<body>{}</body>",
      "<div><p><span>a</span><span>b</span></p></div>".repeat(rows)
    );
    let mut doc = Document::parse(&html);
    let mut state = PageState::default();
    let computed = state.restyle(&mut doc, VIEWPORT);
    let (mut row, mut x) = (0., 0.);
    for (id, node) in doc.nodes.iter().enumerate() {
      let rect = match node.tag.as_str() {
        "html" | "body" => [0., 0., VIEWPORT[0], rows as f32 * 40.],
        "div" => {
          row += 1.;
          x = 0.;
          [0., row * 40. - 40., VIEWPORT[0], 40.]
        }
        "p" => [0., row * 40. - 40., VIEWPORT[0], 20.],
        "span" => {
          x += 100.;
          [x - 100., row * 40. - 40., 100., 20.]
        }
        _ => [x - 100., row * 40. - 40., 100., 20.],
      };
      state.geometry.mirror.insert(id, rect);
    }
    println!("{} nodes", doc.nodes.len());
    let points: Vec<[f32; 2]> = (0..1000)
      .map(|n| [(n * 37 % 800) as f32, (n * 53 % 600) as f32])
      .collect();
    let mut found = 0;
    let start = std::time::Instant::now();
    found += hit_test(&doc, &state, &computed, VIEWPORT, points[0], Hit::First).len();
    let cold = start.elapsed();
    let start = std::time::Instant::now();
    for &at in &points {
      found += hit_test(&doc, &state, &computed, VIEWPORT, at, Hit::First).len();
    }
    let warm = start.elapsed() / points.len() as u32;
    let start = std::time::Instant::now();
    for &at in &points[..100] {
      state
        .geometry
        .mirror
        .insert(1, [0., 0., VIEWPORT[0], rows as f32 * 40.]);
      state.geometry.mirror.shift(1, [0., 1.]);
      found += hit_test(&doc, &state, &computed, VIEWPORT, at, Hit::First).len();
    }
    let changed = start.elapsed() / 100;
    // Scrolls of 100 rows and of all rows, as the mirror moves for a scroll.
    let walk = &state.styles.walk;
    let body = (doc.nodes.iter())
      .position(|node| node.tag == "body")
      .unwrap();
    let first = walk.place(body).unwrap() as usize + 1;
    let (nodes, row) = (walk.snapshot(), walk.span(doc.nodes[body].children[0]));
    let mut scrolled = |rows: usize, found: &mut usize| {
      let start = std::time::Instant::now();
      for (step, &at) in points[..100].iter().enumerate() {
        let by = [0., if step % 2 == 0 { -1. } else { 1. }];
        state.geometry.shift(&nodes[first..first + rows * row], by);
        *found += hit_test(&doc, &state, &computed, VIEWPORT, at, Hit::First).len();
      }
      start.elapsed() / 100
    };
    let (part, all) = (scrolled(100, &mut found), scrolled(rows, &mut found));
    println!(
      "first {cold:?}, each hover {warm:?}, each hover after a mirror change {changed:?}, after a scroll of 100 rows \
       {part:?}, after a scroll of all rows {all:?}, {found} hits"
    );
  }
}
