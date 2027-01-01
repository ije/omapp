use super::query::href;
use crate::css;
use crate::css::properties::{Display, Prop};
use crate::{
  dom::Document,
  style::{self, ComputedStyles},
};
use renderer::{Child, Rect, point, px, size};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

pub(super) const SVG_SOURCE: [Prop; 13] = [
  Prop::TRANSLATE,
  Prop::ROTATE,
  Prop::SCALE,
  Prop::TRANSFORM_BOX,
  Prop::CX,
  Prop::CY,
  Prop::R,
  Prop::RX,
  Prop::RY,
  Prop::X,
  Prop::Y,
  Prop::WIDTH,
  Prop::HEIGHT,
];

pub(super) struct SvgSource<'a> {
  pub(super) doc: &'a Document,
  pub(super) styles: &'a ComputedStyles,
  pub(super) root: usize,
  pub(super) scale: f32,
  pub(super) view: [f32; 2],
  pub(super) header: String,
  pub(super) ids: &'a super::super::effects::Ids,
}

impl SvgSource<'_> {
  pub(super) fn attrs(
    &self,
    element: usize,
    paint: bool,
    transform: bool,
  ) -> Vec<(&'static str, String)> {
    let (doc, root) = (self.doc, self.root);
    let own = &self.styles.values[element];
    let units = &self.styles.lengths[element].unzoomed();
    let tag = doc.nodes[element].tag.as_str();
    let mut attrs = Vec::new();
    if element != root {
      for prop in &SVG_SOURCE[4..] {
        let applies = match *prop {
          Prop::CX | Prop::CY => matches!(tag, "circle" | "ellipse"),
          Prop::R => tag == "circle",
          Prop::RX | Prop::RY => matches!(tag, "ellipse" | "rect"),
          _ => matches!(tag, "rect" | "image" | "foreignObject"),
        };
        if let Some(value) = own.get(*prop).filter(|value| applies && *value != "auto") {
          let value = if value.ends_with('%') || value.parse::<f32>().is_ok() {
            value.to_owned()
          } else {
            units
              .resolve(value, f32::NAN)
              .map_or_else(|| value.to_owned(), |length| length.to_string())
          };
          attrs.push((prop.name(), value));
        }
      }
    }
    // Keep an unchanged SVG transform in its original form. Converting
    // rotations through a CSS matrix rounds them differently from SVG images.
    let props = &super::super::effects::TRANSFORM_PROPS;
    if transform
      && element != root
      && props.iter().any(|&prop| own.get(prop).is_some())
      && !(own.get(Prop::TRANSFORM_ORIGIN) == Some("0 0")
        && own.get(Prop::TRANSFORM_BOX).is_none_or(|v| v == "view-box")
        && props[1..].iter().all(|&prop| own.get(prop).is_none())
        && doc.nodes[element]
          .attrs
          .get("transform")
          .and_then(|value| crate::style::svg_transform(value))
          .is_some_and(|value| Some(value.as_str()) == own.get(Prop::TRANSFORM)))
    {
      let fill = own
        .get(Prop::TRANSFORM_BOX)
        .is_some_and(|value| value != "view-box");
      let [x, y, w, h] = fill
        .then(|| self.shape(element))
        .flatten()
        .map_or([0., 0., self.view[0], self.view[1]], |(rect, _)| rect);
      let bounds = Rect::new(point(px(x), px(y)), size(px(w), px(h)));
      attrs.push((
        "transform",
        crate::css::value::transform::transform(own, units, bounds, None).map_or(
          String::new(),
          |m| {
            format!(
              "matrix({} {} {} {} {} {})",
              m[0], m[1], m[4], m[5], m[12], m[13]
            )
          },
        ),
      ));
    }
    if !paint {
      return attrs;
    }
    let parent = doc.nodes[element]
      .parent
      .map(|parent| &self.styles.values[parent]);
    // resvg ignores `vector-effect: non-scaling-stroke` and `pathLength`, so stroke widths and dashes are
    // scaled here.
    let width = if element != root
      && self.scale != 1.
      && own.get(Prop::VECTOR_EFFECT) == Some("non-scaling-stroke")
    {
      1. / self.scale
    } else {
      1.
    };
    let dashed = own
      .get(Prop::STROKE_DASHARRAY)
      .is_some_and(|value| value != "none")
      || own
        .get(Prop::STROKE_DASHOFFSET)
        .is_some_and(|value| value.trim_end_matches("px").parse::<f32>() != Ok(0.));
    let dashes = width
      * doc.nodes[element]
        .attrs
        .get("pathLength")
        .and_then(|value| value.trim().parse::<f32>().ok())
        .filter(|length| *length > 0. && dashed && element != root)
        .and_then(|length| Some(self.shape(element)?.1 / length))
        .filter(|ratio| *ratio > 0.)
        .unwrap_or(1.);
    let mut result = String::new();
    for prop in style::SVG {
      // A style holds the lines of a text decoration, and SVG reads the short form. The lines include the
      // ones of ancestors, which don't reach into an image, so only a change from the parent counts.
      let value = own.get(prop).or_else(|| {
        let outer = parent.and_then(|parent| parent.get(Prop::TEXT_DECORATION_LINE));
        own
          .get(Prop::TEXT_DECORATION_LINE)
          .filter(|line| prop == Prop::TEXT_DECORATION && outer != Some(*line))
      });
      let Some(value) = value else { continue };
      let factor = match prop {
        Prop::TRANSFORM | Prop::TRANSFORM_ORIGIN => continue,
        Prop::STROKE_WIDTH => width,
        Prop::STROKE_DASHARRAY | Prop::STROKE_DASHOFFSET => dashes,
        _ => 1.,
      };
      if if element == root {
        !prop.inherited()
      } else {
        prop.inherited()
          && factor == 1.
          && !doc.nodes[element].attrs.contains_key(prop.name())
          && parent.and_then(|parent| parent.get(prop)) == Some(value)
      } {
        continue;
      }
      let value = match prop {
        Prop::DISPLAY if own.display() != Some(Display::None) => continue,
        Prop::CLIP_PATH | Prop::MASK | Prop::FILTER if !value.starts_with("url(") => {
          continue;
        }
        Prop::VECTOR_EFFECT => continue,
        Prop::FONT_SIZE => format!("{}px", units.font.em),
        // Resolve currentColor from the <use> element's inherited color, not the referenced
        // definition.
        Prop::FILL | Prop::STROKE | Prop::STOP_COLOR | Prop::FLOOD_COLOR | Prop::LIGHTING_COLOR
          if value.eq_ignore_ascii_case("currentcolor") =>
        {
          "currentColor".to_owned()
        }
        Prop::FILL
        | Prop::STROKE
        | Prop::COLOR
        | Prop::STOP_COLOR
        | Prop::FLOOD_COLOR
        | Prop::LIGHTING_COLOR => css::value::color::color(value)
          .map_or(value.to_owned(), |(rgb, alpha)| {
            format!("#{rgb:06x}{alpha:02x}")
          }),
        _ if factor != 1. => value
          .split(|c: char| c == ',' || c.is_ascii_whitespace())
          .filter(|part| !part.is_empty())
          .map(|part| {
            part
              .strip_suffix("px")
              .unwrap_or(part)
              .parse::<f32>()
              .map_or(part.to_owned(), |length| (length * factor).to_string())
          })
          .collect::<Vec<_>>()
          .join(" "),
        _ => value.to_owned(),
      };
      result.push_str(prop.name());
      result.push(':');
      result.push_str(&value);
      result.push(';');
    }
    if !result.is_empty() {
      attrs.push(("style", result));
    }
    attrs
  }

  pub(super) fn shape(&self, element: usize) -> Option<([f32; 4], f32)> {
    let attrs = |node| {
      let mut attrs = self.attrs(node, false, node != element);
      // resvg drops shapes without paint.
      attrs.push(("fill", "#000".into()));
      if node == element {
        attrs.extend([("id", "omapp-shape".into()), ("transform", String::new())]);
        if self.doc.nodes[node].tag == "use" {
          attrs.extend([("x", String::new()), ("y", String::new())]);
        }
      }
      attrs
    };
    let (mut targets, mut pending) = (Vec::new(), vec![element]);
    while let Some(node) = pending.pop() {
      let node = &self.doc.nodes[node];
      if node.tag == "use"
        && let Some(target) = href(node).and_then(|name| {
          super::super::effects::index(self.ids, self.doc)
            .get(name)?
            .first()
            .copied()
        })
        && !targets.contains(&target)
      {
        targets.push(target);
        pending.push(target);
      }
      pending.extend(&node.children);
    }
    let mut source = format!("{}><defs>", self.header);
    for target in targets {
      source.push_str(&self.doc.serialize_svg(target, false, &attrs));
    }
    source.push_str("</defs>");
    source.push_str(&self.doc.serialize_svg(element, false, &attrs));
    source.push_str("</svg>");
    super::super::raster::svg::svg_shape(&source)
  }
}

/// The SVG text of `root`, with the computed paint of each node, for a `<mask>` or `<clipPath>` that another SVG
/// document draws. Without computed styles, only `style` attributes apply.
pub(crate) fn computed_svg(
  doc: &Document,
  styles: Option<&ComputedStyles>,
  ids: &super::super::effects::Ids,
  root: usize,
) -> String {
  let own = |node: usize| {
    doc.nodes[node]
      .attrs
      .get("style")
      .map(|style| vec![("style", style.clone())])
      .unwrap_or_default()
  };
  let Some(styles) = styles.filter(|styles| styles.values.len() > root) else {
    return doc.serialize_svg(root, false, &own);
  };
  let svg = SvgSource {
    doc,
    styles,
    root,
    scale: 1.,
    view: [0.; 2],
    header: "<svg xmlns=\"http://www.w3.org/2000/svg\"".into(),
    ids,
  };
  doc.serialize_svg(root, false, &|node| match styles.values.len() > node {
    true => svg.attrs(node, true, true),
    false => own(node),
  })
}

// The device pixels above which the raster of a box outside the window is made on another thread.
const AHEAD: u32 = 128 * 128;

// The raster that another thread makes, or its error.
pub(crate) type Raster = Arc<Mutex<Option<Result<Arc<renderer::RenderImage>, String>>>>;

fn redraw_when_made(slot: Raster) -> impl FnOnce(&mut renderer::Window, &mut renderer::App) {
  move |window, _| {
    let made = slot
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .is_some();
    match made || Arc::strong_count(&slot) == 1 {
      true => window.refresh(),
      false => window.next_frame(redraw_when_made(slot)),
    }
  }
}

pub(crate) type Svg = (Vec<Rc<css::properties::Style>>, ([f32; 2], u64));

/// `padding` places the drawing in the content box, as the layer is absolute in the padding box.
/// How an SVG file shows in the content box of its `<img>`.
pub(super) struct Fit {
  pub(super) fit: renderer::ObjectFit,
  /// `object-position` when it isn't centered.
  pub(super) position: Option<(Rc<str>, css::value::units::Lengths)>,
  pub(super) corners: renderer::Radii<renderer::Pixels>,
}

fn box_node(names: &[(String, usize)]) -> impl Fn(&str) -> Option<usize> {
  // Small icons are faster to scan. Reverse the entries so the first duplicate wins in both paths.
  let ids = (names.len() > 16).then(|| {
    (names.iter().rev())
      .filter(|(name, _)| !name.is_empty())
      .map(|(name, node)| (name.as_str(), *node))
      .collect::<rustc_hash::FxHashMap<_, _>>()
  });
  move |name| {
    if let Some(mark) = name.strip_prefix("omapp-") {
      return Some(names.get(mark.parse::<usize>().ok()?)?.1);
    }
    match &ids {
      Some(ids) => ids.get(name).copied(),
      None => names.iter().find(|(other, _)| other == name).map(|v| v.1),
    }
  }
}

pub(super) fn svg_layer(
  id: usize,
  file: Option<Fit>,
  spill: bool,
  view: Rc<super::super::ViewState>,
  padding: [f32; 4],
) -> Child {
  let inline = file.is_none();
  let geometry = view.clone();
  let prepaint = move |bounds: Rect<renderer::Pixels>, window: &mut renderer::Window| {
    let [width, height] = [f32::from(bounds.size.width), f32::from(bounds.size.height)];
    if !inline || width <= 0. || height <= 0. {
      return;
    }
    let mut store = geometry.store.borrow_mut();
    let state = store.state(geometry.id);
    if let Some(source) = state.media.svg_sources.get(&id)
      && let Some(entry) = state.rasters.svg_boxes.get_mut(&id)
    {
      if entry.0 != *source {
        let (size, content, boxes, painted) = match state.rasters.svg_cache.get(source) {
          Some((geometry, _)) => geometry.clone(),
          None => {
            let tree = super::super::raster::svg::svg_tree(source, &state.fonts.svg)
              .inspect_err(|error| eprintln!("omapp: SVG: {error}"))
              .ok();
            let geometry = tree
              .as_ref()
              .map(super::super::raster::svg::svg_boxes)
              .unwrap_or_default();
            if let Some(tree) = tree {
              state.rasters.svg_trees.insert(id, (source.clone(), tree));
              // Bound the cache here: this is the only place that adds sources.
              if state.rasters.svg_cache.len() >= 256 {
                for image in state
                  .rasters
                  .svg_cache
                  .drain()
                  .flat_map(|(_, entry)| entry.1)
                {
                  if Arc::strong_count(&image) == 1 {
                    window.release_image(image);
                  }
                }
              }
              state
                .rasters
                .svg_cache
                .insert(source.clone(), (geometry.clone(), Vec::new()));
            }
            geometry
          }
        };
        let node = box_node(&entry.1);
        entry.2 = size;
        entry.4 = content;
        entry.5 = painted;
        entry.3 = boxes
          .into_iter()
          .filter_map(|(name, canvas, object)| Some((node(&name)?, canvas, object)))
          .collect();
        entry.0 = source.clone();
      }
      let [scale_x, scale_y] =
        [0, 1].map(|axis| [width, height][axis] / entry.2[axis].max(f32::EPSILON));
      let [x, y, w, h] = entry.5;
      let reach = (-x * scale_x)
        .max(-y * scale_y)
        .max((x + w) * scale_x - width)
        .max((y + h) * scale_y - height);
      // Like the cull margin of a box shadow.
      let far = spill && reach >= f32::from(window.viewport_size().height);
      if far != state.layout.cull.spills.contains(&id) {
        match far {
          true => state.layout.cull.spills.insert(id),
          false => state.layout.cull.spills.remove(&id),
        };
        state.layout.cull.swapped.push(id);
        state.layout.cull.respilled.push(id);
        window.redraw();
      }
      for &(node, [x, y, w, h], _) in &entry.3 {
        let rect = window.transformed_bounds(Rect::new(
          point(
            bounds.left() + px(x * scale_x),
            bounds.top() + px(y * scale_y),
          ),
          size(px(w * scale_x), px(h * scale_y)),
        ));
        state.geometry.shapes.remove(&node);
        state.geometry.mirror.insert(
          node,
          [
            rect.origin.x.into(),
            rect.origin.y.into(),
            rect.size.width.into(),
            rect.size.height.into(),
          ],
        );
      }
    }
  };
  let paint = move |bounds: Rect<renderer::Pixels>, _: &(), window: &mut renderer::Window| {
    let scale = window.scale_factor();
    let view = &*view;
    let mut store = view.store.borrow_mut();
    let state = store.state(view.id);
    let (content, mut bounds) = (bounds, bounds);
    if let Some(Fit { fit, position, .. }) = &file
      && let Some((_, natural)) = state.media.svg_images.get(&id)
      && *fit != renderer::ObjectFit::Fill
    {
      bounds = fit.place(content, size(px(natural[0]), px(natural[1])));
      if let Some((position, units)) = position {
        let free = content.size - bounds.size;
        let [x, y] = super::super::effects::gradient::place(
          position,
          [f32::from(free.width), f32::from(free.height)],
          units,
        );
        bounds.origin = content.origin + point(px(x), px(y));
      }
    }
    let [width, height] = [f32::from(bounds.size.width), f32::from(bounds.size.height)];
    if width <= 0. || height <= 0. {
      return;
    }
    // The painted area in the box, in CSS pixels on device pixel edges. A long spill or a large box
    // paints only near the content mask, in steps, so it keeps the device scale.
    let mask = window.content_mask().bounds;
    let mut cut = false;
    let area = match state.rasters.svg_boxes.get(&id) {
      Some((_, _, [sw, sh], _, _, [x, y, w, h], _)) => {
        let mut edges = [0., 0., width, height];
        if spill {
          let [kx, ky] = [width / sw.max(f32::EPSILON), height / sh.max(f32::EPSILON)];
          edges = [
            (x * kx).min(0.),
            (y * ky).min(0.),
            ((x + w) * kx).max(width),
            ((y + h) * ky).max(height),
          ];
        }
        // Above 4 MB of pixels, or a side that a raster can't hold.
        let [w, h] = [edges[2] - edges[0], edges[3] - edges[1]].map(|side| side * scale);
        let large = w * h > 1024. * 1024. || w.max(h) > 8192.;
        if (spill || large) && mask.size.width < px(1e5) {
          const STEP: f32 = 256.;
          let [left, top] = [mask.left() - bounds.left(), mask.top() - bounds.top()]
            .map(|at| ((f32::from(at) - STEP) / STEP).floor() * STEP);
          let [right, bottom] = [mask.right() - bounds.left(), mask.bottom() - bounds.top()]
            .map(|at| ((f32::from(at) + STEP) / STEP).ceil() * STEP);
          let near = [
            edges[0].max(left),
            edges[1].max(top),
            edges[2].min(right),
            edges[3].min(bottom),
          ];
          cut = near != edges;
          edges = near;
        }
        if !spill && !cut {
          [0., 0., width, height]
        } else {
          let [left, top] = [edges[0], edges[1]].map(|at| (at * scale).floor() / scale);
          let [right, bottom] = [edges[2], edges[3]].map(|at| (at * scale).ceil() / scale);
          [left, top, right - left, bottom - top]
        }
      }
      _ => [0., 0., width, height],
    };
    if cut {
      window.paint_volatile();
    }
    if area[2] <= 0. || area[3] <= 0. {
      return;
    }
    let target = Rect::new(
      point(bounds.left() + px(area[0]), bounds.top() + px(area[1])),
      size(px(area[2]), px(area[3])),
    );
    // A box outside the content mask keeps no raster.
    if target.intersect(mask).is_empty() {
      window.cull();
      if let Some((_, old, _)) = state.rasters.svgs.remove(&id)
        && Arc::strong_count(&old) == 1
      {
        window.release_image(old);
      }
      state.rasters.svg_jobs.remove(&id);
      return;
    }
    let moved = area != [0., 0., width, height];
    // A transform that shows the box smaller gets fewer pixels. A raster with up to twice the pixels it
    // shows stays, so an animated transform doesn't draw it again in each frame.
    let shown = window.transform_scale().clamp(1. / 8., 1.);
    let kept = state
      .rasters
      .svgs
      .get(&id)
      .map(|(_, image, _)| image.size().width as f32 / (area[2] * scale).max(1.));
    let ratio = match kept {
      Some(kept) if kept >= shown && kept <= shown * 2. && kept < 1. => kept,
      _ => (shown * 8.).ceil() / 8.,
    };
    let raster = super::super::raster::svg::raster_size(
      [area[2], area[3]].map(|extent| extent * scale * ratio),
    );
    let source = if inline {
      state
        .media
        .svg_sources
        .get(&id)
        .map(|source| (source, None))
    } else {
      state
        .media
        .svg_images
        .get(&id)
        .map(|(source, size)| (source, Some(*size)))
    };
    let Some((source, natural)) = source else {
      return;
    };
    let source = source.clone();
    // An SVG image is a document of its own, without the web fonts of the page.
    let faces = match inline {
      true => state.fonts.svg.clone(),
      false => Default::default(),
    };
    let kept = state.rasters.svgs.get(&id);
    let filtered = match kept.filter(|(old, _, _)| inline || *old == source) {
      Some((_, _, split)) => split.is_some(),
      None => {
        let transformed = source.contains("transform")
          && (source.contains("feGaussianBlur")
            || source.contains("feColorMatrix")
            || source.contains("feOffset") && source.contains("opacity"));
        // The words can be in a class name or a style, so the parsed tree decides.
        (transformed || source.contains("linearGradient") && source.contains("filter")) && {
          let trees = &mut state.rasters.svg_trees;
          if trees.get(&id).is_none_or(|(old, _)| *old != source)
            && let Ok(tree) = super::super::raster::svg::svg_tree(&source, &faces)
          {
            trees.insert(id, (source.clone(), tree));
          }
          trees.get(&id).is_some_and(|(old, tree)| {
            *old == source
              && !tree.filters().is_empty()
              && (transformed || !tree.linear_gradients().is_empty())
          })
        }
      }
    };
    let mut origin = [0.; 2];
    let split = filtered.then(|| {
      // Like Chrome, the tiles belong to a layer, so a raster keeps its seams when the layer moves. The layer is
      // the page, a fixed or sticky box, or the SVG when an animation or `will-change` transforms it.
      let shown = window.transformed_bounds(target);
      let mirror = &state.geometry.mirror;
      let computed = state.styles.computed.as_ref();
      let mut at = shown.origin;
      let mut scrolled = renderer::Point::default();
      for node in std::iter::successors(Some(id), |&node| {
        (state.styles.walk.parent(node))
          .filter(|&parent| parent != crate::dom::ABSENT)
          .map(|parent| parent as usize)
      }) {
        if let Some(handle) = state.geometry.scroll.get(&node) {
          scrolled += handle.offset();
        }
        let Some(computed) = computed else { continue };
        let style = computed.values.get(node);
        let has = |prop, find: &dyn Fn(&str) -> bool| {
          style.and_then(|style| style.get(prop)).is_some_and(find)
        };
        if has(Prop::WILL_CHANGE, &|value| value.contains("transform"))
          || computed
            .extras(node)
            .animations
            .as_ref()
            .is_some_and(|list| {
              list
                .iter()
                .flat_map(|animation| &animation.tracks)
                .any(|(prop, _)| super::super::effects::TRANSFORM_PROPS.contains(prop))
            })
        {
          (at, scrolled) = (point(px(area[0]), px(area[1])), Default::default());
          break;
        }
        // Both places come from the mirror, so they are of the same frame.
        if has(Prop::POSITION, &|value| matches!(value, "fixed" | "sticky"))
          && let (Some(own), Some(layer)) = (mirror.get(&id), mirror.get(&node))
        {
          at = point(
            px(own[0] - layer[0] + area[0]),
            px(own[1] - layer[1] + area[1]),
          );
          break;
        }
      }
      at -= scrolled;
      let viewport = window.viewport_size();
      let axis =
        |at: renderer::Pixels, size: renderer::Pixels, extent: renderer::Pixels, len: u32| {
          use super::super::raster::resvg::TILE_STRIDE;
          // A seam is on a device pixel, so a raster of another scale has none.
          if (f32::from(extent) * scale - len as f32).abs() >= 1. {
            return (0, 0.);
          }
          let start = (f32::from(at) * scale).round() as i32;
          let stride = i64::from(TILE_STRIDE);
          // The first tile has no outer border at the page origin.
          let first = if start <= 0 {
            stride + 1 - i64::from(start)
          } else {
            stride - (i64::from(start) - 1) % stride
          };
          if f32::from(size) * scale > (TILE_STRIDE + 2) as f32 {
            (
              if first < i64::from(len) {
                first as u32
              } else {
                0
              },
              (stride + 1 - first) as f32,
            )
          } else {
            (0, start as f32)
          }
        };
      let (w, x) = axis(at.x, viewport.width, shown.size.width, raster[0]);
      let (h, y) = axis(at.y, viewport.height, shown.size.height, raster[1]);
      // Sample in tile coordinates on a fresh raster. Moving within the
      // same tile can still reuse the image.
      origin = [x, y];
      [w, h]
    });
    let tiles = split.unwrap_or_default();
    // The prepaint gives a source that doesn't parse no size, so it isn't parsed again in each paint.
    let broken = inline
      && (state.rasters.svg_boxes.get(&id))
        .is_some_and(|entry| entry.0 == source && entry.2 == [0.; 2]);
    if broken {
      return;
    }
    if kept.is_none_or(|(old, image, old_split)| {
      *old_split != split
        || !inline && *old != source
        || (image.size().width as u32) != raster[0]
        || (image.size().height as u32) != raster[1]
    }) || moved
      && state
        .rasters
        .svg_boxes
        .get(&id)
        .is_some_and(|entry| entry.6 != area)
    {
      let shared = state
        .rasters
        .svg_cache
        .get(&source)
        .filter(|_| inline && !moved && tiles == [0; 2])
        .and_then(|(_, images)| {
          images
            .iter()
            .find(|image| [image.size().width as u32, image.size().height as u32] == raster)
        })
        .cloned();
      // A box far outside the window makes no raster, but draws the one it has, as a copy of its last paint
      // does, until `forget` drops it. The layout mirror places boxes in layers too, which paint without the
      // clips around them. A far box paints again in each frame, so it rasters when it comes near.
      // A spill draws an area near the content mask, which can be far from the box.
      let drawn = (state.geometry.mirror.get(&id)).map(|&[x, y, w, h]| match moved {
        true => [x + area[0], y + area[1], area[2], area[3]],
        false => [x, y, w, h],
      });
      if shared.is_none() && far(drawn, window.viewport_size(), 1.) {
        window.paint_volatile();
        return;
      }
      // A large raster of a box that is still outside the window is made on another thread, so a scroll
      // that brings the box near doesn't stop for it. The box draws its old raster until then.
      let job = (state.rasters.svg_jobs.remove(&id))
        .filter(|job| job.0 == source && job.1 == raster && job.2 == area && job.4 == tiles);
      let made =
        (job.as_ref()).and_then(|job| job.3.lock().unwrap_or_else(PoisonError::into_inner).take());
      let outside = far(drawn, window.viewport_size(), 0.);
      if made.is_none()
        && (job.is_some() || outside && shared.is_none() && raster[0] * raster[1] > AHEAD)
      {
        let job = job.unwrap_or_else(|| {
          let slot = Raster::default();
          let (text, done, faces) = (source.to_string(), slot.clone(), faces.clone());
          super::super::raster::image::decode_later(Box::new(move || {
            let image = super::super::raster::svg::svg_tree(&text, &faces).and_then(|tree| {
              let image = (!inline).then_some(&*text);
              let fit =
                super::super::raster::svg::placement(&tree, image, [width, height], area, raster);
              super::super::raster::svg::render_svg_at(
                &tree, raster[0], raster[1], fit, tiles, origin,
              )
            });
            *done.lock().unwrap_or_else(PoisonError::into_inner) =
              Some(image.map_err(|error| error.to_string()));
          }));
          window.next_frame(redraw_when_made(slot.clone()));
          (source.clone(), raster, area, slot, tiles)
        });
        state.rasters.svg_jobs.insert(id, job);
        window.paint_volatile();
        return;
      }
      if let Some(entry) = state.rasters.svg_boxes.get_mut(&id) {
        entry.6 = area;
      }
      let image = match (made, &shared) {
        (Some(made), _) => made.map_err(anyhow::Error::msg),
        (_, Some(image)) => Ok(image.clone()),
        (None, None) => {
          // The parsed tree stays while the raster does, so a new size or area draws without a parse.
          let trees = &mut state.rasters.svg_trees;
          match trees.get(&id).is_none_or(|(old, _)| *old != source) {
            true => super::super::raster::svg::svg_tree(&source, &faces).map(|tree| {
              trees.insert(id, (source.clone(), tree));
            }),
            false => Ok(()),
          }
          .and_then(|()| {
            let tree = &trees[&id].1;
            super::super::raster::svg::render_svg_at(
              tree,
              raster[0],
              raster[1],
              super::super::raster::svg::placement(
                tree,
                (!inline).then_some(&*source),
                [width, height],
                area,
                raster,
              ),
              tiles,
              origin,
            )
          })
        }
      };
      match image {
        Ok(image) => {
          if inline
            && shared.is_none()
            && tiles == [0; 2]
            && raster[0] <= 96
            && raster[1] <= 96
            && !moved
            && let Some((_, images)) = state.rasters.svg_cache.get_mut(&source)
          {
            // Keep the rasters of the last few sizes, so a resized icon doesn't grow the list.
            if images.len() >= 4 {
              let old = images.remove(0);
              if Arc::strong_count(&old) == 1 {
                window.release_image(old);
              }
            }
            images.push(image.clone());
          }
          if let Some((_, old, _)) = state.rasters.svgs.insert(id, (source, image, split))
            && Arc::strong_count(&old) == 1
          {
            window.release_image(old);
          }
        }
        Err(error) => eprintln!("omapp: SVG: {error}"),
      }
    }
    let image = state
      .rasters
      .svgs
      .get(&id)
      .map(|(_, image, _)| image.clone());
    drop(store);
    if let Some(image) = image {
      let draw = |window: &mut renderer::Window| match &file {
        None => window.draw_image(target, target, renderer::Corners::default(), image, false),
        Some(Fit { fit, corners, .. }) => {
          let clip = match fit {
            renderer::ObjectFit::Cover | renderer::ObjectFit::None => content,
            _ => bounds,
          };
          window.draw_image(clip, target, *corners, image, false);
        }
      };
      match natural {
        Some(_) => window.with_content(natural, draw),
        None => draw(window),
      }
    }
  };
  // Without a spill, the drawing stays in the box.
  match spill {
    true => renderer::canvas(prepaint, paint),
    false => renderer::canvas_within(prepaint, paint),
  }
  .absolute()
  .top(px(padding[0]))
  .right(px(padding[1]))
  .bottom(px(padding[2]))
  .left(px(padding[3]))
  .into()
}

// Whether a rect in window coordinates is more than `margin` window sizes outside the window.
pub(crate) fn far(
  rect: Option<[f32; 4]>,
  window: renderer::Size<renderer::Pixels>,
  margin: f32,
) -> bool {
  let [width, height] = [f32::from(window.width), f32::from(window.height)];
  rect.is_some_and(|[x, y, w, h]| {
    x + w < -width * margin
      || y + h < -height * margin
      || x > width * (1. + margin)
      || y > height * (1. + margin)
  })
}

#[cfg(test)]
mod tests {
  #[test]
  fn svg_boxes_resolve_generated_ids_and_the_first_duplicate() {
    for count in [0, 128] {
      let mut names = vec![(String::new(), 7), ("rect".into(), 3), ("rect".into(), 5)];
      names.extend((0..count).map(|i| (format!("path-{i}"), i + 10)));
      let node = super::box_node(&names);
      assert_eq!(node("omapp-0"), Some(7));
      assert_eq!(node("rect"), Some(3));
      assert_eq!(node("missing"), None);
      assert_eq!(node("omapp-999"), None);
    }
  }
}
