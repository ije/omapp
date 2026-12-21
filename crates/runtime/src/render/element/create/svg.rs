use super::super::Build;
use super::super::svg::{SVG_SOURCE, SvgSource, svg_layer};
use super::cx::Cx;
use crate::css;
use crate::css::properties::{Display, Overflow, Prop};
use crate::render::layout::size::dimension;
use crate::style::{self};
use renderer::{Child, Rect, point, px, size};
use std::{rc::Rc, sync::Arc};

/// Writes the SVG source of an inline `<svg>` for its raster, and sizes its box.
#[inline(never)]
pub(super) fn svg_box(
  cx: &Cx<'_>,
  mut el: renderer::Node,
  content_layers: &mut Vec<Child>,
) -> renderer::Node {
  let Cx {
    reader,
    id,
    node,
    style,
    units,
    position,
    containing,
    ..
  } = *cx;
  let Build {
    doc,
    styles,
    ids,
    view,
    ..
  } = *reader;
  let (flex_parent, grid_parent) = (reader.place.flex_parent, reader.place.grid_parent);
  // Padding and borders, which the drawing doesn't fill.
  let frame = {
    let padding = units.edges(style, css::properties::PADDING, containing[0]);
    let borders = css::properties::BORDERS.map(|[width, kind, _]| {
      style
        .get(kind)
        .filter(|kind| !matches!(*kind, "none" | "hidden"))
        .and_then(|_| units.resolve(style.get(width).unwrap_or("3px"), containing[0]))
        .unwrap_or(0.)
        .max(0.)
    });
    [
      padding[1] + padding[3] + borders[1] + borders[3],
      padding[0] + padding[2] + borders[0] + borders[2],
    ]
  };
  let border_box = style.get(Prop::BOX_SIZING) == Some("border-box");
  // As in Chrome, min and max sizes limit a size before the ratio gives the other one.
  let limit = |axis: usize, size: f32| {
    let [min, max] = [
      [Prop::MIN_WIDTH, Prop::MAX_WIDTH],
      [Prop::MIN_HEIGHT, Prop::MAX_HEIGHT],
    ][axis]
      .map(|prop| {
        style
          .get(prop)
          .filter(|value| axis == 0 || !value.contains('%'))
          .and_then(|value| units.resolve(value, containing[axis]))
          .map(|value| {
            if border_box {
              value - frame[axis]
            } else {
              value
            }
          })
      });
    size
      .min(max.unwrap_or(f32::INFINITY))
      .max(min.unwrap_or(0.))
  };
  let [width, height] = [(Prop::WIDTH, "width"), (Prop::HEIGHT, "height")]
    .into_iter()
    .enumerate()
    .map(|(axis, (prop, attr))| {
      match style
        .get(prop)
        .filter(|v| !matches!(*v, "min-content" | "max-content" | "fit-content"))
      {
        Some(value) => units.resolve(value, containing[axis]),
        None => {
          (node.attrs.get(attr).and_then(|v| dimension(v, false))).map(|v| v * units.font.zoom)
        }
      }
      .map(|size| limit(axis, if border_box { size - frame[axis] } else { size }))
    })
    .collect::<Vec<_>>()[..]
  else {
    unreachable!()
  };
  let view_box = node
    .attrs
    .get("viewBox")
    .map(|value| {
      value
        .split(|c: char| c == ',' || c.is_ascii_whitespace())
        .filter_map(|part| part.parse::<f32>().ok())
        .collect::<Vec<_>>()
    })
    .filter(|parts| parts.len() == 4 && parts[2] > 0. && parts[3] > 0.);
  let ratio = view_box.as_ref().map(|parts| parts[2] / parts[3]);
  // Like browsers: an SVG with a ratio and no size fills the available width, and one with neither is
  // 300 by 150.
  let available = || {
    let margins = units.edges(style, css::properties::MARGIN, containing[0]);
    let insets = if position.is_absolute() {
      [Prop::LEFT, Prop::RIGHT].map(|prop| {
        style
          .get(prop)
          .and_then(|value| units.resolve(value, containing[0]))
          .unwrap_or(0.)
      })
    } else {
      [0.; 2]
    };
    containing[0] - margins[1] - margins[3] - insets[0] - insets[1]
  };
  // An item of a grid of the renderer fills its grid area, which is not known yet.
  let fill =
    grid_parent && width.is_none() && height.is_none() && ratio.is_some() && frame == [0.; 2];
  let [width, height] = match (width, height, ratio) {
    (None, Some(height), Some(ratio)) => [height * ratio, height],
    (Some(width), None, Some(ratio)) => [width, width / ratio],
    // A stretched flex item in a row of definite height takes that height.
    (None, None, Some(ratio))
      if flex_parent
        && reader
          .parent(id, Prop::FLEX_DIRECTION)
          .is_none_or(|value| value.starts_with("row"))
        && reader
          .parent(id, Prop::HEIGHT)
          .is_some_and(|value| value.ends_with("px"))
        && style
          .get(Prop::ALIGN_SELF)
          .filter(|value| *value != "auto")
          .or_else(|| reader.parent(id, Prop::ALIGN_ITEMS))
          .is_none_or(|value| matches!(value, "normal" | "stretch"))
        && containing[1] > 0. =>
    {
      let margins = units.edges(style, css::properties::MARGIN, containing[0]);
      let height = containing[1] - margins[0] - margins[2] - frame[1];
      [height * ratio, height]
    }
    (None, None, Some(ratio)) => {
      let width = limit(0, available() - frame[0]);
      [width, width / ratio]
    }
    _ => [
      width.unwrap_or(300. * units.font.zoom),
      height.unwrap_or(150. * units.font.zoom),
    ],
  }
  .map(|value: f32| value.max(0.));
  // The content is in CSS pixels, and the raster scales it to the zoomed box.
  let [inner_width, inner_height] = [width, height].map(|side| side / units.font.zoom);
  let [width, height] = [width + frame[0], height + frame[1]];
  let mut targets = Vec::new();
  let mut painted = Vec::new();
  let mut hasher = rustc_hash::FxHasher::default();
  reader.inputs().svg(id, |node, target| {
    std::hash::Hash::hash(&(node, doc.nodes.revision(node)), &mut hasher);
    painted.push(styles.values[node].clone());
    targets.extend(target);
  });
  let key = (
    [inner_width, inner_height],
    std::hash::Hasher::finish(&hasher),
  );
  let props = || style::SVG.iter().chain(&SVG_SOURCE);
  let kept = view.svgs.borrow().get(&id).is_some_and(|(old, at)| {
    *at == key
      && old.len() == painted.len()
      && old
        .iter()
        .zip(&painted)
        .enumerate()
        .all(|(index, (old, new))| {
          Rc::ptr_eq(old, new)
            || props()
              .all(|&prop| index == 0 && !prop.inherited() || old.get(prop) == new.get(prop))
        })
  }) && view
    .store
    .borrow()
    .page_state(view.id)
    .is_some_and(|state| state.media.svg_sources.contains_key(&id));
  if !kept {
    let mut header = format!(
      "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{inner_width}\" height=\"{inner_height}\""
    );
    for (key, value) in &node.attrs {
      if !matches!(
        key.as_str(),
        "width" | "height" | "xmlns" | "xmlns:xlink" | "style"
      ) && style::presentation(key).is_none()
      {
        header.push_str(&format!(" {key}=\"{}\"", crate::dom::escape(value)));
      }
    }
    header.push_str(" xmlns:xlink=\"http://www.w3.org/1999/xlink\"");
    let svg = SvgSource {
      doc,
      styles,
      root: id,
      scale: view_box.as_ref().map_or(1., |parts| {
        (inner_width / parts[2]).min(inner_height / parts[3])
      }),
      view: view_box
        .as_ref()
        .map_or([inner_width, inner_height], |parts| [parts[2], parts[3]]),
      header,
      ids,
    };
    let attrs = |element| svg.attrs(element, true, true);
    let mut source = svg.header.clone();
    for (name, value) in attrs(id) {
      source.push_str(&format!(" {name}=\"{}\"", crate::dom::escape(&value)));
    }
    source.push('>');
    source.push_str("<defs>");
    for &target in &targets {
      source.push_str(&doc.serialize_svg(target, false, &attrs));
    }
    source.push_str("</defs>");
    for child in &node.children {
      source.push_str(&doc.serialize_svg(*child, true, &attrs));
    }
    source.push_str("</svg>");
    let mut names = Vec::new();
    let mut counted = String::with_capacity(source.len());
    let mut rest = &*source;
    const MARK: &str = " id=\"omapp-";
    while let Some(start) = rest.find(MARK) {
      let (before, after) = rest.split_at(start + MARK.len());
      counted.push_str(before);
      rest = after;
      if let Some(end) = after.find('"')
        && let Ok(marked) = after[..end].parse()
      {
        counted.push_str(&names.len().to_string());
        names.push((String::new(), marked));
        rest = &after[end..];
      }
    }
    counted.push_str(rest);
    let source = counted;
    let mut pending = node.children.clone();
    while let Some(child) = pending.pop() {
      if let Some(name) = doc.nodes[child].attrs.get("id") {
        names.push((name.clone(), child));
      }
      pending.extend(&doc.nodes[child].children);
    }
    // CSS keywords ignore case, but resvg only reads `currentColor`.
    let lower = source.to_ascii_lowercase();
    let mut end = 0;
    let mut replaced = String::with_capacity(source.len());
    for (start, _) in lower.match_indices("currentcolor") {
      replaced.push_str(&source[end..start]);
      replaced.push_str("currentColor");
      end = start + "currentcolor".len();
    }
    replaced.push_str(&source[end..]);
    let source: Rc<str> = replaced.into();
    view.svgs.borrow_mut().insert(id, (painted, key));
    let mut store = view.store.borrow_mut();
    let state = store.state(view.id);
    // Discard the raster on source changes: paint checks only inline SVG dimensions.
    if state
      .rasters
      .svgs
      .get(&id)
      .is_some_and(|(old, _, _)| *old != source)
      && let Some((_, image, _)) = state.rasters.svgs.remove(&id)
      && Arc::strong_count(&image) == 1
    {
      state.media.retired.push(image);
    }
    state.rasters.svg_boxes.insert(
      id,
      (
        "".into(),
        names,
        [0.; 2],
        Vec::new(),
        [0.; 4],
        [0.; 4],
        [0.; 4],
      ),
    );
    state.media.svg_sources.insert(id, source);
  }
  el = match fill {
    true => {
      let margins = units.edges(style, css::properties::MARGIN, containing[0]);
      el.style().aspect_ratio = ratio;
      el.w(renderer::Length::Calc(1., px(-margins[1] - margins[3])))
    }
    false => el.w(px(width)).h(px(height)),
  };
  // As in Chrome, an `<svg>` with `overflow: visible` paints outside its box.
  let spill = style
    .overflow()
    .into_iter()
    .all(|axis| axis.is_none_or(|value| value == Overflow::Visible));
  let padding = units.edges(style, css::properties::PADDING, containing[0]);
  content_layers.push(svg_layer(id, true, spill, view.clone(), padding));
  if fill {
    return el;
  }
  // The HTML of a `<foreignObject>` lays out as boxes over the drawing, which resvg can't draw. A 2D matrix
  // `[a, b, c, d, e, f]` places them, from user units to the content box in CSS pixels.
  let zoom = units.font.zoom;
  // The matrix of the viewport of an `<svg>` of `size` and the size of its user space.
  let viewport = |aspect: Option<&str>, view_box: Option<[f32; 4]>, [width, height]: [f32; 2]| {
    let Some([vx, vy, vw, vh]) = view_box else {
      return ([1., 0., 0., 1., 0., 0.], [width, height]);
    };
    let [mut a, mut d] = [width / vw, height / vh];
    let mut origin = [0.; 2];
    let aspect = aspect.map_or("", |v| v.trim());
    if !aspect.starts_with("none") {
      let scale = match aspect.ends_with("slice") {
        true => a.max(d),
        false => a.min(d),
      };
      let align = |min, max| match () {
        _ if aspect.contains(min) => 0.,
        _ if aspect.contains(max) => 1.,
        _ => 0.5,
      };
      origin = [
        (width - vw * scale) * align("xMin", "xMax"),
        (height - vh * scale) * align("YMin", "YMax"),
      ];
      [a, d] = [scale; 2];
    }
    (
      [a, 0., 0., d, origin[0] - vx * a, origin[1] - vy * d],
      [vw, vh],
    )
  };
  // `m` after `n`.
  let then = |m: [f32; 6], n: [f32; 6]| {
    [
      m[0] * n[0] + m[2] * n[1],
      m[1] * n[0] + m[3] * n[1],
      m[0] * n[2] + m[2] * n[3],
      m[1] * n[2] + m[3] * n[3],
      m[0] * n[4] + m[2] * n[5] + m[4],
      m[1] * n[4] + m[3] * n[5] + m[5],
    ]
  };
  let root = viewport(
    node.attrs.get("preserveAspectRatio").map(String::as_str),
    view_box
      .as_deref()
      .map(|parts| [parts[0], parts[1], parts[2], parts[3]]),
    [inner_width, inner_height],
  );
  let mut pending: Vec<_> = (node.children.iter().rev())
    .map(|&child| (child, root.0, root.1))
    .collect();
  while let Some((child, m, [vw, vh])) = pending.pop() {
    let own = &styles.values[child];
    let tag = doc.nodes[child].tag.as_str();
    if !matches!(tag, "g" | "a" | "svg" | "foreignObject") || own.display() == Some(Display::None) {
      continue;
    }
    let lengths = styles.lengths[child].unzoomed();
    // The size of a nested `<svg>` is only in its attributes.
    let [x, y, width, height] = [
      (Prop::X, vw, ""),
      (Prop::Y, vh, ""),
      (Prop::WIDTH, vw, "width"),
      (Prop::HEIGHT, vh, "height"),
    ]
    .map(|(prop, base, name)| {
      let value = own
        .get(prop)
        .or_else(|| doc.nodes[child].attrs.get(name).map(String::as_str));
      let value = value?.trim();
      value.parse().ok().or_else(|| lengths.resolve(value, base))
    });
    let [x, y] = [x, y].map(|side| side.unwrap_or(0.));
    if tag == "svg" {
      let attrs = &doc.nodes[child].attrs;
      let view_box = attrs
        .get("viewBox")
        .map(|value| {
          let parts = value.split(|c: char| c == ',' || c.is_ascii_whitespace());
          parts
            .filter_map(|part| part.parse::<f32>().ok())
            .collect::<Vec<_>>()
        })
        .and_then(|parts| <[f32; 4]>::try_from(parts).ok())
        .filter(|parts| parts[2] > 0. && parts[3] > 0.);
      let (inner, size) = viewport(
        attrs.get("preserveAspectRatio").map(String::as_str),
        view_box,
        [width.unwrap_or(vw), height.unwrap_or(vh)],
      );
      let m = then(m, then([1., 0., 0., 1., x, y], inner));
      pending.extend((doc.nodes[child].children.iter().rev()).map(|&kid| (kid, m, size)));
      continue;
    }
    let bounds = Rect::new(point(px(0.), px(0.)), size(px(vw), px(vh)));
    let t = css::value::transform::transform(own, &lengths, bounds, None)
      .unwrap_or(css::value::transform::IDENTITY);
    let moves = [t[0], t[1], t[4], t[5]] == [1., 0., 0., 1.];
    if tag != "foreignObject" {
      let boxed = own
        .get(Prop::TRANSFORM_BOX)
        .is_some_and(|value| value != "view-box");
      if [t[2], t[3], t[6], t[7], t[8], t[9], t[11]] != [0.; 7] || boxed && !moves {
        continue;
      }
      let m = then(m, [t[0], t[1], t[4], t[5], t[12], t[13]]);
      pending.extend((doc.nodes[child].children.iter().rev()).map(|&kid| (kid, m, [vw, vh])));
      continue;
    }
    // The box takes its own transform from CSS, around its corner, where SVG turns its user space.
    if !moves && [x, y] != [0.; 2] {
      continue;
    }
    let mut holder = renderer::node()
      .absolute()
      .left(px(padding[3] + m[4] * zoom))
      .top(px(padding[0] + m[5] * zoom))
      .pl(px(x * zoom))
      .pt(px(y * zoom))
      .flex()
      .flex_col()
      .child(super::super::element(
        cx.build,
        child,
        [vw * zoom, vh * zoom],
        cx.container,
      ));
    if [m[0], m[1], m[2], m[3]] != [1., 0., 0., 1.] {
      holder = holder.hooks(crate::render::paint::Scaled::new([m[0], m[1], m[2], m[3]]));
    }
    content_layers.push(holder.into());
  }
  el
}
