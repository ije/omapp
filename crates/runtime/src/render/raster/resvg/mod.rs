// Copyright 2017 the Resvg Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// A copy of resvg 0.46.0, adapted to usvg 0.51.0, whose raster images decode through
// `raster::image`, so it must stay in step with the usvg version.

#![allow(clippy::too_many_arguments)]

mod filter;
mod pixmap;

pub use filter::blur;
use filtra::types::{ColorInterpolation, Input, Primitive};
use std::sync::Arc;
use tiny_skia::Transform;

#[derive(Clone, Copy, Default)]
struct Layer<'a> {
  tiled: bool,
  split: [u32; 2],
  origin: [f32; 2],
  parent: Option<&'a Projection>,
  // The place of the pixmap in the image, and the filtered layers that the tiles of the image share.
  at: [i32; 2],
  shared: Option<&'a Shared>,
}

// The filtered layers by group and place in the image, with their bytes.
type Shared = std::cell::RefCell<(usize, rustc_hash::FxHashMap<(usize, [i32; 4]), SharedLayer>)>;
type SharedLayer = std::rc::Rc<(tiny_skia::Pixmap, Option<ColorInterpolation>)>;
// The bytes that the shared layers of one raster can hold.
const SHARED_MAX: usize = 256 << 20;

#[derive(Clone, Copy)]
struct Projection {
  global: Transform,
  to_layer: Transform,
  to_page: Transform,
}

// Filter sampling uses single-precision matrix products. Keep the translation
// in the same sum as the projected coordinates when mapping into a layer.
fn concat(a: Transform, b: Transform, dot: impl Fn(f32, f32, f32, f32, f32) -> f32) -> Transform {
  Transform::from_row(
    dot(b.sx, b.ky, a.sx, a.kx, 0.),
    dot(b.sx, b.ky, a.ky, a.sy, 0.),
    dot(b.kx, b.sy, a.sx, a.kx, 0.),
    dot(b.kx, b.sy, a.ky, a.sy, 0.),
    dot(b.tx, b.ty, a.sx, a.kx, a.tx),
    dot(b.tx, b.ty, a.ky, a.sy, a.ty),
  )
}

fn scale_of(ts: Transform) -> Transform {
  let length = |x: f32, y: f32| (x * x + y * y).sqrt();
  Transform::from_scale(length(ts.sx, ts.ky), length(ts.kx, ts.sy))
}

pub fn render(
  tree: &usvg::Tree,
  transform: tiny_skia::Transform,
  pixmap: &mut tiny_skia::PixmapMut,
  fractions: Option<&mut Vec<[u8; 4]>>,
  origin: [f32; 2],
) {
  let [width, height] = [pixmap.width(), pixmap.height()];
  let max_bbox = tiny_skia::IntRect::from_xywh(
    -(width as i32) * 2,
    -(height as i32) * 2,
    width * 5,
    height * 5,
  )
  .unwrap();
  render_nodes(
    tree.root(),
    max_bbox,
    transform,
    pixmap,
    fractions,
    Layer {
      origin,
      ..Default::default()
    },
  );
}

fn render_nodes(
  parent: &usvg::Group,
  max_bbox: tiny_skia::IntRect,
  transform: tiny_skia::Transform,
  pixmap: &mut tiny_skia::PixmapMut,
  mut fractions: Option<&mut Vec<[u8; 4]>>,
  space: Layer<'_>,
) {
  // Only the final draw can defer its blend to the page. Earlier draws
  // must be available as ordinary pixels for later SVG operations.
  for (i, node) in parent.children().iter().enumerate() {
    let last = if i + 1 == parent.children().len() {
      fractions.take()
    } else {
      None
    };
    match node {
      usvg::Node::Group(group) => {
        render_group(group, max_bbox, transform, pixmap, last, space);
      }
      usvg::Node::Path(path) => {
        render_path(path, max_bbox, transform, pixmap, None);
      }
      usvg::Node::Image(image) => {
        render_image(image, transform, pixmap);
      }
      usvg::Node::Text(text) => {
        render_group(text.flattened(), max_bbox, transform, pixmap, last, space);
      }
    }
  }
}

fn standalone_offset(group: &usvg::Group) -> Option<&filtra::types::Offset> {
  if let [filter] = group.filters()
    && let [node] = filter.nodes()
    && let Primitive::Offset(offset) = &node.primitive
    && node.inputs == [Input::SourceGraphic]
    && node.subregion == Default::default()
    && group.clip_path().is_none()
    && group.mask().is_none()
  {
    Some(offset)
  } else {
    None
  }
}

fn render_group(
  group: &usvg::Group,
  max_bbox: tiny_skia::IntRect,
  transform: tiny_skia::Transform,
  pixmap: &mut tiny_skia::PixmapMut,
  fractions: Option<&mut Vec<[u8; 4]>>,
  space: Layer<'_>,
) -> Option<()> {
  let Layer {
    tiled,
    split,
    origin,
    parent,
    at,
    shared,
  } = space;
  let local = transform.pre_concat(group.transform());
  let project = |x, y, s, k, t| x * s + (y * k + t);
  let mut transform = local;

  if !group.should_isolate() {
    let mapped = parent.map(|p| Projection {
      global: concat(p.global, group.transform(), project),
      ..*p
    });
    render_nodes(
      group,
      max_bbox,
      transform,
      pixmap,
      fractions,
      Layer {
        parent: mapped.as_ref(),
        ..space
      },
    );
    return Some(());
  }

  // Filter in the group's own axes. Rotate, skew or reflect the finished layer.
  let mut composite = tiny_skia::Transform::identity();
  if !group.filters().is_empty() && (transform.has_skew() || transform.sx < 0. || transform.sy < 0.)
  {
    // Keep the matrix decomposition in single precision. A one-bit
    // difference in scale can move a clip edge across a subpixel boundary.
    let scale = scale_of(transform);
    composite = transform.pre_concat(scale.invert()?);
    transform = scale;
  }
  let bbox = group.layer_bounding_box()?.transform(transform)?;
  let offset = standalone_offset(group);
  let matrix = if let [filter] = group.filters()
    && let [node] = filter.nodes()
  {
    matches!(node.primitive, Primitive::ColorMatrix(_))
      && node.inputs == [Input::SourceGraphic]
      && node.subregion == Default::default()
  } else {
    false
  };

  let ibbox = if group.filters().is_empty() {
    // Limit unfiltered layers to parent bounds. Per-pixel effects need no extra area.
    let parent = tiny_skia::IntRect::from_xywh(0, 0, pixmap.width(), pixmap.height())?;
    tiny_skia::IntRect::from_xywh(
      (bbox.x().floor() as i32).checked_sub(2)?,
      (bbox.y().floor() as i32).checked_sub(2)?,
      (bbox.width().ceil() as u32).checked_add(4)?,
      (bbox.height().ceil() as u32).checked_add(4)?,
    )?
    .intersect(&parent)?
  } else if composite.is_identity() {
    // The filter region already clips the layer.
    bbox.to_rect().round_out()?.intersect(&max_bbox)?
  } else {
    // Keep the same pixel budget around the viewport center after undoing the transform.
    let limit = max_bbox.to_rect();
    let local = limit.transform(composite.invert()?)?;
    let fit = (limit.width() / local.width() * (limit.height() / local.height())).sqrt();
    let inset = (1. - fit).max(0.) * 0.5;
    let clip = local.inset(local.width() * inset, local.height() * inset)?;
    let mut rect = bbox.to_rect().intersect(&clip)?;
    // A color matrix reads one source pixel. Keep one extra texel for interpolation.
    if matrix {
      let view = tiny_skia::Rect::from_xywh(0., 0., pixmap.width() as f32, pixmap.height() as f32)?;
      rect = rect.intersect(&view.transform(composite.invert()?)?.outset(1., 1.)?)?;
    }
    if offset.is_some() {
      // Scale decomposition can put an integer filter edge one float below the pixel.
      let snap = |v: f32| {
        if (v - v.round()).abs() <= v.abs() * f32::EPSILON * 2. {
          v.round()
        } else {
          v
        }
      };
      rect = tiny_skia::Rect::from_ltrb(
        snap(rect.left()),
        snap(rect.top()),
        snap(rect.right()),
        snap(rect.bottom()),
      )
      .unwrap_or(rect);
    }
    rect.round_out()?
  };

  if let [filter] = group.filters()
    && let [node] = filter.nodes()
    && let Primitive::Flood(flood) = node.primitive
    && node.color_interpolation == ColorInterpolation::Srgb
    && composite.has_skew()
    && group.blend_mode() == usvg::BlendMode::Normal
    && group.clip_path().is_none()
    && group.mask().is_none()
  {
    let region = filter.subregions()[0];
    let rect = tiny_skia::Rect::from_xywh(region.x, region.y, region.width, region.height)?
      .transform(transform)?
      .round_out()?
      .intersect(&ibbox)?
      .to_rect();
    let color = flood
      .color
      .with_opacity(flood.opacity * group.opacity().get());
    let rgba = [
      color.r * color.a,
      color.g * color.a,
      color.b * color.a,
      color.a,
    ];
    return pixmap::draw_rect(pixmap, rect, composite, true, None, |_, dst, _, a| {
      pixmap::over(dst, rgba.map(|v| (v * f32::from(a)).round() as u8))
    });
  }
  // Move the input of a standalone offset before clipping to the filter region.
  let mut filters = group.filters();
  // Keep a bitmap's color space until the final sample. Filter graphs
  // that already returned sRGB use full precision for interpolation.
  let mut sampling = None;

  let mut layer = ibbox;
  let mut fraction = (0., 0.);
  if let Some(offset) = offset {
    if group.filters()[0].nodes()[0].color_interpolation == ColorInterpolation::Srgb {
      sampling = Some(ColorInterpolation::Srgb);
    }
    filters = &[];
    let (x, y) = (offset.dx * transform.sx, offset.dy * transform.sy);
    transform = transform.post_translate(x.round(), y.round());
    // A whole-pixel offset can pick up one bit of scale error.
    let remainder = |v: f32| {
      let f = v - v.round();
      if f.abs() <= v.abs() * f32::EPSILON {
        0.
      } else {
        f
      }
    };
    fraction = (remainder(x), remainder(y));
    if fraction != (0., 0.) {
      // Include the offset's paint bounds and any child effects extending beyond them.
      let mut region = group
        .stroke_bounding_box()?
        .transform(transform.post_translate(x, y))?;
      for child in group.children() {
        let bounds = match child {
          usvg::Node::Group(g) => {
            let ts = transform.pre_concat(g.transform());
            if let Some(inner) = standalone_offset(g)
              && !g
                .children()
                .iter()
                .any(|n| matches!(n, usvg::Node::Group(_)))
            {
              g.stroke_bounding_box()
                .and_then(|r| r.transform(ts.pre_translate(inner.dx, inner.dy)))
            } else {
              g.layer_bounding_box()
                .and_then(|r| r.to_rect().transform(ts))
            }
          }
          _ => child
            .stroke_bounding_box()
            .and_then(|r| r.transform(transform)),
        };
        if let Some(bounds) = bounds {
          region = region.join(&bounds)?;
        }
      }
      let clip = ibbox
        .to_rect()
        .transform(tiny_skia::Transform::from_translate(
          -fraction.0,
          -fraction.1,
        ))?;
      layer = region.intersect(&clip)?.round_out()?;
    }
  }

  let blur = if let [filter] = filters
    && let [node] = filter.nodes()
    && let Primitive::GaussianBlur(blur) = &node.primitive
    && node.inputs == [Input::SourceGraphic]
    && node.subregion == Default::default()
    && blur.edge_mode == filtra::types::EdgeMode::None
    && group.clip_path().is_none()
    && group.mask().is_none()
    && blur.std_dev_x * transform.sx <= 135.
    && blur.std_dev_y * transform.sy <= 135.
  {
    Some((blur.std_dev_x * transform.sx, blur.std_dev_y * transform.sy))
  } else {
    None
  };
  // Each filter allocates its input in its own axes. Clipping before the
  // child draw also sets the origin of its ordered dither pattern.
  let ibbox = if tiled && (blur.is_some() || offset.is_some() && fraction == (0., 0.)) {
    let viewport =
      tiny_skia::Rect::from_xywh(0., 0., pixmap.width() as f32, pixmap.height() as f32)?;
    let bounds = ibbox.to_rect().transform(composite)?.round_out()?.to_rect();
    let visible = viewport.intersect(&bounds)?;
    layer = ibbox.intersect(&visible.transform(composite.invert()?)?.round_out()?)?;
    layer
  } else {
    ibbox
  };
  let clipped = || {
    group
      .stroke_bounding_box()
      .and_then(|r| r.transform(transform))
      .is_some_and(|r| {
        r.left() < ibbox.left() as f32
          || r.top() < ibbox.top() as f32
          || r.bottom() > ibbox.bottom() as f32
          || r.right() > ibbox.right() as f32
      })
  };
  // A rotated offset samples transparent texels outside its filter region.
  let pad = offset.is_some()
    && !composite.is_identity()
    && fraction == (0., 0.)
    && sampling.is_none()
    && group.opacity() == usvg::Opacity::ONE
    && group.blend_mode() == usvg::BlendMode::Normal
    && clipped();
  if pad {
    layer = ibbox.to_rect().outset(1., 1.)?.round_out()?;
  } else if let Some((sx, sy)) = blur
    && (tiled || clipped())
  {
    // Chrome requests three sigmas of input on each side of a tile.
    let radius = |s: f32| {
      if tiled {
        (3. * s).ceil()
      } else {
        filter::gaussian::kernel(s).2 as f32
      }
    };
    layer = ibbox
      .to_rect()
      .outset(radius(sx), radius(sy))?
      .round_out()?;
  }

  // The sampling origin uses the nearest three-sigma radius plus the
  // transparent border. The input allocation above rounds outwards.
  // A tile draws the whole layer of a filter that is no plain blur or offset, so the tiles filter it once.
  let key = shared
    .filter(|_| !filters.is_empty() && blur.is_none())
    .map(|shared| {
      let key = (
        std::ptr::from_ref(group) as usize,
        [
          at[0] + layer.x(),
          at[1] + layer.y(),
          layer.width() as i32,
          layer.height() as i32,
        ],
      );
      (shared, key)
    });
  let kept = key.and_then(|(shared, key)| shared.borrow().1.get(&key).cloned());
  let mut child = Layer {
    tiled,
    at: [at[0] + layer.x(), at[1] + layer.y()],
    shared: shared.filter(|_| key.is_none()),
    ..Default::default()
  };
  let projection;
  if let Some((sx, sy)) = blur
    && !composite.is_identity()
    && group
      .children()
      .iter()
      .any(|n| matches!(n, usvg::Node::Group(_)))
  {
    // Preserve the padded input origin without allocating its transparent border.
    let (x, y) = if layer != ibbox {
      (
        (3. * sx).round() + 1. - ibbox.x() as f32,
        (3. * sy).round() + 1. - ibbox.y() as f32,
      )
    } else {
      let r = group
        .stroke_bounding_box()
        .and_then(|b| b.transform(transform))
        .unwrap_or(bbox.to_rect());
      (
        (3. * sx).ceil() + 1. - r.left().floor(),
        (3. * sy).ceil() + 1. - r.top().floor(),
      )
    };
    let page = composite.post_translate(origin[0], origin[1]);
    projection = Projection {
      global: local.post_translate(origin[0], origin[1]),
      to_layer: page.invert()?.post_translate(x, y),
      to_page: concat(page, Transform::from_translate(-x, -y), project),
    };
    child.origin = [x + layer.x() as f32, y + layer.y() as f32];
    child.parent = Some(&projection);
  }
  let transform = tiny_skia::Transform::from_translate(-layer.x() as f32, -layer.y() as f32)
    .pre_concat(transform);
  let mut sub_pixmap = match &kept {
    Some(kept) => kept.0.clone(),
    None => tiny_skia::Pixmap::new(layer.width(), layer.height())?,
  };
  let mut clip = group.clip_path();
  // A plain clip applies to each draw, so overlapping shapes accumulate edge coverage.
  if let Some(path) = clip
    && path.clip_path().is_none()
    && filters.is_empty()
    && group.children().len() > 1
    && group
      .children()
      .iter()
      .all(|n| matches!(n, usvg::Node::Path(_)))
    && let Some(mask) = clip_mask(path, transform, &sub_pixmap)
  {
    for child in group.children() {
      if let usvg::Node::Path(p) = child {
        render_path(
          p,
          max_bbox,
          transform,
          &mut sub_pixmap.as_mut(),
          Some(&mask),
        );
      }
    }
    clip = None;
  } else if kept.is_none() {
    render_nodes(
      group,
      max_bbox,
      transform,
      &mut sub_pixmap.as_mut(),
      None,
      child,
    );
  }

  // A fractional offset moves the sampled layer, including its antialiased bounds.
  if fraction != (0., 0.) {
    let (x, y) = fraction;
    // Sample the lower texel on ties, while keeping the bounds at their exact position.
    let sample = |v: f32| {
      if composite.is_identity() {
        (v + 0.5).floor()
      } else {
        v
      }
    };
    let shift = tiny_skia::Transform::from_translate(
      layer.x() as f32 + sample(x),
      layer.y() as f32 + sample(y),
    );
    let rect = layer
      .to_rect()
      .transform(tiny_skia::Transform::from_translate(x, y))?
      .intersect(&ibbox.to_rect())?;
    if group.opacity() == usvg::Opacity::ONE && group.blend_mode() == usvg::BlendMode::Normal {
      let w = layer.width() as usize;
      let src = sub_pixmap.data().as_chunks::<4>().0;
      let mut low = fractions;
      let len = pixmap.data_mut().len() / 4;
      let inv = composite.invert()?;
      return pixmap::draw_rect(
        pixmap,
        rect,
        composite,
        true,
        None,
        |index, dst, mut p, a| {
          inv.map_point(&mut p);
          let u = ((p.x - shift.tx) as usize).min(w - 1);
          let v = ((p.y - shift.ty) as usize).min(layer.height() as usize - 1);
          let src = src[v * w + u];
          pixmap::bitmap(dst, src, a, low.as_deref_mut(), index, len);
        },
      );
    }
    let paint = tiny_skia::Paint {
      shader: tiny_skia::Pattern::new(
        sub_pixmap.as_ref(),
        tiny_skia::SpreadMode::Pad,
        tiny_skia::FilterQuality::Nearest,
        group.opacity().get(),
        shift,
      ),
      anti_alias: true,
      blend_mode: pixmap::convert_blend_mode(group.blend_mode()),
      ..Default::default()
    };
    pixmap.fill_rect(rect, &paint, composite, None);
    return Some(());
  }

  if pad {
    let w = layer.width() as usize;
    let rows = sub_pixmap.data_mut().as_chunks_mut::<4>().0;
    rows[..w].fill([0; 4]);
    for row in rows.chunks_exact_mut(w) {
      row[0] = [0; 4];
      row[w - 1] = [0; 4];
    }
    let start = rows.len() - w;
    rows[start..].fill([0; 4]);
  }
  let ibbox = if pad { layer } else { ibbox };
  if let Some(kept) = &kept {
    sampling = kept.1;
  } else if !filters.is_empty() {
    sampling = filter::apply(filters, transform, &mut sub_pixmap);
    if layer != ibbox {
      let rect = tiny_skia::IntRect::from_xywh(
        ibbox.x() - layer.x(),
        ibbox.y() - layer.y(),
        ibbox.width(),
        ibbox.height(),
      )?;
      sub_pixmap = sub_pixmap.clone_rect(rect)?;
    }
    if let Some((shared, key)) = key {
      let (bytes, layers) = &mut *shared.borrow_mut();
      if *bytes + sub_pixmap.data().len() <= SHARED_MAX {
        *bytes += sub_pixmap.data().len();
        layers.insert(key, std::rc::Rc::new((sub_pixmap.clone(), sampling)));
      }
    }
  }
  let blend_mode = pixmap::convert_blend_mode(group.blend_mode());
  let direct = blend_mode == tiny_skia::BlendMode::SourceOver
    && group.opacity() == usvg::Opacity::ONE
    && clip.is_none()
    && group.mask().is_none();
  let resample = direct && !composite.is_identity() && !group.filters().is_empty();
  let linear = sampling == Some(ColorInterpolation::LinearRgb);
  if linear && !direct {
    filter::color::convert(sub_pixmap.data_mut().as_chunks_mut::<4>().0, false);
  }

  if let Some(clip_path) = clip {
    self::clip(clip_path, transform, &mut sub_pixmap);
  }

  if let Some(mask) = group.mask() {
    self::mask(mask, max_bbox, transform, &mut sub_pixmap);
  }

  if blend_mode == tiny_skia::BlendMode::SourceOver && composite.is_identity() {
    if group.opacity() != usvg::Opacity::ONE {
      let scale = u16::from(group.opacity().to_u8()) + 1;
      for c in sub_pixmap.data_mut() {
        *c = ((u16::from(*c) * scale) >> 8) as u8;
      }
    }
    pixmap::draw_over(
      pixmap,
      sub_pixmap.as_ref(),
      ibbox.x(),
      ibbox.y(),
      1.,
      linear && direct,
    );
  } else if resample {
    // Restoring a translucent layer maps its padded origin through the page.
    // An edge just short of an integer loses one step of horizontal coverage.
    if let Some(move_by) = offset
      && sampling == Some(ColorInterpolation::Srgb)
      && let [usvg::Node::Group(g)] = group.children()
      && g.opacity() != usvg::Opacity::ONE
      && let Some(bounds) = group
        .stroke_bounding_box()
        .and_then(|r| r.transform(transform))
      && (bounds.right() - bounds.right().round()).abs() <= bounds.right().abs() * f32::EPSILON
    {
      let (dx, dy) = (
        (move_by.dx * transform.sx).round(),
        (move_by.dy * transform.sy).round(),
      );
      let (w, h) = (pixmap.width(), pixmap.height());
      let inv = composite.invert()?;
      for (top, bottom, y, b) in spans(h, split[1]) {
        for (left, right, x, r) in spans(w, split[0]) {
          let view =
            tiny_skia::Rect::from_xywh(x as f32, y as f32, (r - x) as f32, (b - y) as f32)?;
          let visible = view.transform(inv)?.round_out()?;
          let edge = bounds.right().round() as i32;
          if edge <= 0 || edge > sub_pixmap.width() as i32 || edge + ibbox.x() > visible.right() {
            continue;
          }
          let l = (bounds.left().round() + ibbox.x() as f32).max(visible.x() as f32);
          let t = (bounds.top().round() + ibbox.y() as f32).max(visible.y() as f32);
          let page = composite.post_translate(
            if x == 0 { origin[0] } else { -(x as f32) },
            if y == 0 { origin[1] } else { -(y as f32) },
          );
          let (u, v) = (l - dx - 1., t - dy - 1.);
          let to_layer = page.invert()?.post_translate(-u, -v);
          let to_page = concat(page, Transform::from_translate(u, v), project);
          let child = concat(to_page, Transform::from_translate(1., 1.), project);
          let restore = concat(to_layer, child, project);
          let width = (edge + ibbox.x()) as f32 - l;
          if restore.tx + width < 1. + width {
            let stride = sub_pixmap.width() as usize;
            for (j, row) in sub_pixmap
              .data_mut()
              .as_chunks_mut::<4>()
              .0
              .chunks_exact_mut(stride)
              .enumerate()
            {
              let mut p = tiny_skia::Point::from_xy(
                (edge + ibbox.x()) as f32 - 0.5,
                j as f32 + ibbox.y() as f32 + 0.5,
              );
              composite.map_point(&mut p);
              if (left as f32..right as f32).contains(&p.x)
                && (top as f32..bottom as f32).contains(&p.y)
              {
                for c in &mut row[edge as usize - 1] {
                  *c = ((u16::from(*c) * 255) >> 8) as u8;
                }
              }
            }
          }
        }
      }
    }
    let (w, h) = (sub_pixmap.width() as usize, sub_pixmap.height() as usize);
    let src = sub_pixmap.data().as_chunks::<4>().0;
    let mut output = ibbox.to_rect();
    // A blur expands the source and its output by one kernel radius each.
    // Offsets need only a transparent border for bilinear sampling.
    // Keep the texture origin fixed while clipping the rotated draw.
    let mut source = None;
    if sampling.is_some()
      && (blur.is_some() || offset.is_some())
      && let Some(bounds) = group.stroke_bounding_box().and_then(|b| {
        b.transform(transform.post_translate(
          (layer.x() - ibbox.x()) as f32,
          (layer.y() - ibbox.y()) as f32,
        ))
      })
    {
      let (rx, ry) = blur.map_or((1., 1.), |(sx, sy)| ((3. * sx).ceil(), (3. * sy).ceil()));
      let rect = bounds.outset(2. * rx, 2. * ry).and_then(|b| b.round_out());
      let image = tiny_skia::IntRect::from_xywh(0, 0, w as u32, h as u32)?;
      if let Some(rect) = rect.and_then(|r| r.intersect(&image))
        && rect != image
      {
        // A child filter may paint outside the stroke. Allow one transparent
        // texel at each cropped edge for bilinear sampling.
        let left = rect.left() as usize + usize::from(rect.left() > 0);
        let right = rect.right() as usize - usize::from(rect.right() < image.right());
        let top = rect.top() as usize + usize::from(rect.top() > 0);
        let bottom = rect.bottom() as usize - usize::from(rect.bottom() < image.bottom());
        let clear = |p: &[u8; 4]| p[3] == 0;
        let paths = offset.is_some()
          && group
            .children()
            .iter()
            .all(|n| matches!(n, usvg::Node::Path(_)));
        if paths
          || src.chunks_exact(w).enumerate().all(|(y, row)| {
            if (top..bottom).contains(&y) {
              row[..left].iter().all(clear) && row[right..].iter().all(clear)
            } else {
              row.iter().all(clear)
            }
          })
        {
          output = rect.translate(ibbox.x(), ibbox.y())?.to_rect();
          // A single blur pass starts at the output edge on its active axis.
          // Two linear passes sample the padded input before rounding its bounds.
          let mut x = bounds.left().floor() - rx + ibbox.x() as f32;
          let mut y = bounds.top().floor() - ry + ibbox.y() as f32;
          if linear && let Some((sx, sy)) = blur {
            let horizontal = filter::gaussian::kernel(sx).2 > 0;
            let vertical = filter::gaussian::kernel(sy).2 > 0;
            if horizontal && vertical {
              x = (bounds.left() - 3. * sx).floor() + ibbox.x() as f32 - 1.;
              y = (bounds.top() - 3. * sy).floor() + ibbox.y() as f32 - 1.;
            } else if horizontal {
              x = output.left();
            } else if vertical {
              y = output.top();
            }
          }
          source = Some([x, y]);
        }
      }
    }
    // Choose the sampler once per layer so the pixel loop only runs
    // the color conversion and rounding needed for that layer.
    let draw = if sampling == Some(ColorInterpolation::Srgb) {
      resample_layer::<true, false, false>
    } else if filters.is_empty() {
      resample_layer::<false, true, false>
    } else if linear {
      resample_layer::<false, false, true>
    } else {
      resample_layer::<false, false, false>
    };

    let mut sample = None;
    if let Some(parent) = parent
      && let Some(offset) = offset
    {
      // The offset moves the padded source after its rotation is mapped
      // back to the parent. Preserve each layer origin through that step.
      let global = concat(parent.global, group.transform(), project);
      let ts = concat(parent.to_layer, global, |x, y, s, k, t| {
        if pad {
          y.mul_add(k, x * s) + t
        } else {
          project(x, y, s, k, t)
        }
      });
      let rotation = ts.pre_concat(scale_of(ts).invert()?);
      let page = concat(parent.to_page, rotation, project);
      let (dx, dy) = (
        (offset.dx * transform.sx).round(),
        (offset.dy * transform.sy).round(),
      );
      let (dx, dy) = if pad {
        (dx, dy)
      } else {
        let bounds = group
          .stroke_bounding_box()
          .and_then(|b| b.transform(transform))
          .unwrap_or(ibbox.to_rect());
        (
          dx + 1. - (bounds.left() + 0.001).floor(),
          dy + 1. - (bounds.top() + 0.001).floor(),
        )
      };
      let x = ibbox.x() as f32 - dx;
      let y = ibbox.y() as f32 - dy;
      let image = if pad {
        let image = page.pre_translate(x, y);
        concat(parent.to_layer, image, |x, y, s, k, t| {
          x.mul_add(s, y.mul_add(k, t))
        })
      } else {
        let image = concat(page, Transform::from_translate(x, y), project);
        concat(parent.to_layer, image, project)
      };
      sample = Some(image.invert()?.post_translate(-dx, -dy));
    }
    let mut fractions = fractions;
    let mut paint = |pixmap: &mut tiny_skia::PixmapMut,
                     region: tiny_skia::IntRect,
                     origin: [f32; 2],
                     clip|
     -> Option<()> {
      let output = output.intersect(&region.to_rect())?;
      let mut offset = [ibbox.x() as f32, ibbox.y() as f32];
      let mut sample = sample;
      if matrix
        && let Some(bounds) = group
          .stroke_bounding_box()
          .and_then(|r| r.transform(transform))
      {
        let page = composite.post_translate(origin[0], origin[1]);
        let x = ((bounds.left() + 0.001).floor() + offset[0]).max(region.x() as f32) - 1.;
        let y = ((bounds.top() + 0.001).floor() + offset[1]).max(region.y() as f32) - 1.;
        sample = Some(concat(page, Transform::from_translate(x, y), project).invert()?);
        offset[0] -= x;
        offset[1] -= y;
      } else if blur.is_some() {
        let page = composite.post_translate(origin[0], origin[1]);
        let [l, t] = [region.x() as f32, region.y() as f32];
        let mut anchor = [l, t];
        if let Some([x, y]) = source {
          // Keep the sampling border when both leading edges are clipped.
          if output.left() > l || output.top() > t {
            anchor = [x.max(l), y.max(t)];
          } else if x > l && y > t {
            anchor = [x - 1., y - 1.];
          }
        }
        let [x, y] = anchor;
        let image = if x == l && y == t {
          page.pre_translate(x, y)
        } else {
          concat(page, Transform::from_translate(x, y), project)
        };
        sample = Some(image.invert()?);
        offset[0] -= x;
        offset[1] -= y;
      } else if sample.is_some() {
        offset = [0.; 2];
      }
      let origin =
        if matrix || blur.is_some() || (filters.is_empty() && sampling.is_none()) || linear {
          origin
        } else {
          [0.; 2]
        };
      let inv = match sample {
        Some(inv) => inv,
        None => composite.post_translate(origin[0], origin[1]).invert()?,
      };
      draw(
        pixmap,
        output,
        composite,
        &sub_pixmap,
        fractions.as_deref_mut(),
        pad,
        sample.is_some(),
        origin,
        inv,
        offset,
        clip,
      )
    };
    // A filter can share its pixels across tiles. Only the sampling matrix
    // and the antialiased edges depend on the tile coordinates.
    if split == [0; 2] || blur.is_none() && !matrix {
      return paint(pixmap, ibbox, origin, None);
    }
    let inv = composite.invert()?;
    let (w, h) = (pixmap.width(), pixmap.height());
    for (top, bottom, y, b) in spans(h, split[1]) {
      for (left, right, x, r) in spans(w, split[0]) {
        let viewport = tiny_skia::IntRect::from_xywh(x as i32, y as i32, r - x, b - y)?;
        if let Some(region) = ibbox.intersect(&viewport.to_rect().transform(inv)?.round_out()?) {
          let clip =
            tiny_skia::IntRect::from_xywh(left as i32, top as i32, right - left, bottom - top)?;
          let at = [
            if x == 0 { origin[0] } else { -(x as f32) },
            if y == 0 { origin[1] } else { -(y as f32) },
          ];
          paint(pixmap, region, at, Some(clip));
        }
      }
    }
    return Some(());
  } else {
    let paint = tiny_skia::PixmapPaint {
      opacity: group.opacity().get(),
      blend_mode,
      quality: tiny_skia::FilterQuality::Bilinear,
    };
    pixmap.draw_pixmap(
      ibbox.x(),
      ibbox.y(),
      sub_pixmap.as_ref(),
      &paint,
      composite,
      None,
    );
  }

  Some(())
}

fn resample_layer<const BITMAP: bool, const OFFSET: bool, const LINEAR: bool>(
  pixmap: &mut tiny_skia::PixmapMut,
  output: tiny_skia::Rect,
  composite: tiny_skia::Transform,
  image: &tiny_skia::Pixmap,
  mut low: Option<&mut Vec<[u8; 4]>>,
  pad: bool,
  projected: bool,
  [ox, oy]: [f32; 2],
  inv: Transform,
  [dx, dy]: [f32; 2],
  clip: Option<tiny_skia::IntRect>,
) -> Option<()> {
  let (w, h) = (image.width() as usize, image.height() as usize);
  let src = image.data().as_chunks::<4>().0;
  let len = pixmap.data_mut().len() / 4;
  let precise = low.is_some();
  let cropped = LINEAR && dx < 0. && dy < 0.;
  let mut row = 0.;
  let mut remaining = 0;
  let mut span_alpha = 0;
  let mut u = 0i64;
  let mut v = 0i64;
  // Start each span at a mapped pixel center and advance at 32.32 precision.
  let fixed = |x: f32| (x * 4_294_967_296.) as i64;
  let step = [fixed(inv.sx), fixed(inv.ky)];
  let can_copy = !LINEAR && (!OFFSET || !precise);
  pixmap::draw_rect(
    pixmap,
    output,
    composite,
    !pad,
    clip,
    |index, dest, mut p, alpha| {
      if !BITMAP && (!OFFSET || pad || projected) {
        let (x, y) = (p.x + ox, p.y + oy);
        p.x = x.mul_add(inv.sx, y.mul_add(inv.kx, inv.tx));
        p.y = x.mul_add(inv.ky, y.mul_add(inv.sy, inv.ty));
      } else if BITMAP {
        if (remaining == 0) | (p.y != row) | (span_alpha != alpha) {
          row = p.y;
          span_alpha = alpha;
          remaining = 64;
          let (x, y) = (p.x + ox, p.y + oy);
          u = fixed(x * inv.sx + y * inv.kx + inv.tx).saturating_sub(fixed(dx + 0.5));
          v = fixed(x * inv.ky + y * inv.sy + inv.ty).saturating_sub(fixed(dy + 0.5));
        }
        remaining -= 1;
      } else {
        if OFFSET {
          p.x += ox;
          p.y += oy;
        }
        inv.map_point(&mut p);
      }
      let (l, t, fx, fy, ix, iy) = if BITMAP {
        let x = (u >> 28).clamp(0, (w as i64 - 1) * 16) as usize;
        let y = (v >> 28).clamp(0, (h as i64 - 1) * 16) as usize;
        u = u.saturating_add(step[0]);
        v = v.saturating_add(step[1]);
        (x >> 4, y >> 4, 0., 0., (x & 15) as u16, (y & 15) as u16)
      } else {
        let u = (p.x - dx - 0.5).clamp(0., (w - 1) as f32);
        let v = (p.y - dy - 0.5).clamp(0., (h - 1) as f32);
        // Subtract the texel center in layer coordinates before a large
        // integer offset can round away the fraction.
        let (fx, fy) = if !OFFSET && (!LINEAR || cropped) {
          (
            (p.x - 0.5 - (u.floor() + dx)).clamp(0., 1.),
            (p.y - 0.5 - (v.floor() + dy)).clamp(0., 1.),
          )
        } else {
          (u.fract(), v.fract())
        };
        (u as usize, v as usize, fx, fy, 0, 0)
      };
      let r = (l + 1).min(w - 1);
      let (t, b) = (t * w, (t + 1).min(h - 1) * w);
      let (tl, tr, bl, br) = (src[t + l], src[t + r], src[b + l], src[b + r]);
      if tl[3] | tr[3] | bl[3] | br[3] == 0 {
        return;
      }
      // Copy flat samples only at full coverage with no backdrop contribution.
      if can_copy
        && alpha == 255
        && (dest[3] == 0 || tl[3] == 255)
        && tl == tr
        && tl == bl
        && tl == br
      {
        *dest = tl;
        return;
      }
      if !BITMAP {
        let coverage = f32::from(alpha) / 255.;
        let padded = OFFSET && pad && !precise && dest[3] == 0;
        let sample: [f32; 4] = if LINEAR || padded {
          // Interpolate normalized channels before unpremultiplying for the transfer curve.
          let [a, b, c, d] = [
            (1. - fx) * (1. - fy),
            fx * (1. - fy),
            (1. - fx) * fy,
            fx * fy,
          ];
          let unit = |v: u8| f32::from(v) * (1. / 255.);
          std::array::from_fn(|i| {
            if LINEAR {
              unit(tl[i]) * a + unit(tr[i]) * b + unit(bl[i]) * c + unit(br[i]) * d
            } else {
              unit(br[i]).mul_add(
                d,
                unit(bl[i]).mul_add(c, unit(tr[i]).mul_add(b, unit(tl[i]) * a)),
              )
            }
          })
        } else {
          std::array::from_fn(|c| {
            let top = f32::from(tl[c]) * (1. - fx) + f32::from(tr[c]) * fx;
            let bottom = f32::from(bl[c]) * (1. - fx) + f32::from(br[c]) * fx;
            top * (1. - fy) + bottom * fy
          })
        };
        let a = sample[3];
        if a == 0. {
          return;
        }
        // A padded offset already includes coverage. On a clear backdrop
        // check all channels together before doing a color round trip.
        if padded {
          use fearless_simd::{Level, dispatch, f32x4, prelude::*, u32x4};
          dispatch!(Level::baseline(), simd => {
            let rgba = f32x4::simd_from(simd, sample) * 255.;
            let rounded = rgba.round();
            let values: [u32; 4] = u32x4::truncate_from(rounded).into();
            *dest = values.map(|v| v as u8);
            let limit = 0.5 - filter::color::ROUND_TRIP_ERROR * (rgba[3] + 1.);
            let diff = (rgba - rounded).abs();
            if (diff.reduce_max() >= limit) | (rgba.reduce_max() > rgba[3]) {
              for c in 0..3 {
                if rgba[c] > rgba[3] || diff[c] >= limit {
                  let v = filter::color::linear(sample[c] * (1. / a));
                  dest[c] = (filter::color::srgb(v) * a * 255.).round_ties_even() as u8;
                }
              }
            }
          });
          return;
        }
        let alpha = a * coverage;
        let dst = if LINEAR && dest[3] == 0 {
          [0.; 4]
        } else {
          let inv = if LINEAR {
            (1. - alpha) * (1. / 255.)
          } else {
            1. - alpha / 255.
          };
          dest.map(|d| f32::from(d) * inv)
        };
        let mut rgba: [f32; 4] = if LINEAR {
          let rgb = filter::color::srgb_pixel(sample);
          [
            rgb[0] * a * coverage + dst[0],
            rgb[1] * a * coverage + dst[1],
            rgb[2] * a * coverage + dst[2],
            alpha + dst[3],
          ]
        } else {
          std::array::from_fn(|c| sample[c] * coverage + dst[c])
        };
        if OFFSET {
          // Scale the round-trip bound by opacity, with one extra unit for blend rounding.
          let limit = 0.5 - filter::color::ROUND_TRIP_ERROR * (alpha + 1.);
          let mut rounded = rgba.map(f32::round);
          for c in 0..3 {
            if precise || sample[c] > a || (rgba[c] - rounded[c]).abs() >= limit {
              rgba[c] = filter::color::srgb(filter::color::linear(sample[c] / a)) * alpha + dst[c];
              rounded[c] = rgba[c].round();
            }
          }
          if !precise {
            *dest = rounded.map(|v| v as u8);
            return;
          }
        }
        // Linear RGB can leave a color within 1/256 of a rounding boundary
        // after the page blend. Keep the next byte of the fraction too.
        if LINEAR && let Some(low) = low.as_deref_mut() {
          if low.is_empty() {
            low.reserve(len * 2);
            low.resize(len, [128; 4]);
            low.resize(len * 2, [0; 4]);
          }
          // Preserve the side of a half-step through the two additions in
          // the compositor. Each can round by half a fractional unit.
          use fearless_simd::{Level, dispatch, f32x4, prelude::*, u32x4};
          let (high, fixed): ([u32; 4], [u32; 4]) = dispatch!(Level::baseline(), simd => {
            let v = f32x4::simd_from(simd, rgba);
            let high = (v * 255.).round_ties_even();
            // Cropped blurs round the sampled color to byte scale before packing.
            // For a full layer, keep the product through the subtraction.
            let (mut bits, fraction) = if cropped {
              let f = (v * 255. - high + 0.5) * 65536.;
              (f.round_ties_even(), f)
            } else {
              let f = v.mul_add(255. * 65536., (high - 0.5) * -65536.);
              (f.ceil(), f)
            };
            bits[3] = fraction[3];
            let bits = u32x4::truncate_from(bits);
            (u32x4::truncate_from(high).into(), bits.min(u32x4::splat(simd, 65534)).into())
          });
          *dest = high.map(|v| v as u8);
          low[index] = fixed.map(|v| (v >> 8) as u8);
          low[len + index] = fixed.map(|v| v as u8);
        } else {
          if LINEAR {
            rgba = rgba.map(|v| v * 255.);
          }
          pixmap::store(dest, rgba, low.as_deref_mut(), index, len);
        }
      } else {
        // Four fractional bits per axis keep the weighted sum within 255 * 256.
        let (fx, fy) = (ix, iy);
        let pixel = std::array::from_fn(|c| {
          let top = u16::from(tl[c]) * (16 - fx) + u16::from(tr[c]) * fx;
          let bottom = u16::from(bl[c]) * (16 - fx) + u16::from(br[c]) * fx;
          ((top * (16 - fy) + bottom * fy) >> 8) as u8
        });
        pixmap::bitmap(dest, pixel, alpha, low.as_deref_mut(), index, len);
      }
    },
  )
}

type Decoded = Vec<(Arc<Vec<u8>>, Arc<renderer::RenderImage>)>;

thread_local! {
    static DECODED: std::cell::RefCell<Decoded> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The data of an image that draws `bitmap` inside `decoded()`. usvg reads only the size of its PNG header.
pub fn stub(bitmap: &renderer::RenderImage) -> Arc<Vec<u8>> {
  let size = bitmap.size();
  let mut data = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
  data.extend((size.width as u32).to_be_bytes());
  data.extend((size.height as u32).to_be_bytes());
  Arc::new(data)
}

/// Runs `run` with the bitmaps of `stub()` data, so they draw without a decode.
pub fn decoded<R>(bitmaps: Decoded, run: impl FnOnce() -> R) -> R {
  DECODED.set(bitmaps);
  let result = run();
  DECODED.take();
  result
}

fn render_image(
  image: &usvg::Image,
  transform: tiny_skia::Transform,
  pixmap: &mut tiny_skia::PixmapMut,
) {
  if !image.is_visible() {
    return;
  }

  match image.kind() {
    usvg::ImageKind::SVG(tree) => {
      render_vector(tree, transform, pixmap);
    }
    usvg::ImageKind::JPEG(data)
    | usvg::ImageKind::PNG(data)
    | usvg::ImageKind::GIF(data)
    | usvg::ImageKind::WEBP(data) => {
      let bitmap = DECODED.with_borrow(|bitmaps| {
        bitmaps
          .iter()
          .find(|(stub, _)| Arc::ptr_eq(stub, data))
          .map(|(_, bitmap)| bitmap.clone())
      });
      let pixels = match bitmap {
        Some(bitmap) => {
          let size = bitmap.size();
          let [width, height] = [size.width, size.height].map(|side| side as usize);
          Some((bitmap.bytes().to_vec(), width, height))
        }
        None => crate::render::raster::image::pixels(data)
          .map(|(pixels, width, height, _)| (pixels, width, height))
          .map_err(|error| log::warn!("Failed to decode an image: {error}."))
          .ok(),
      };
      if let Some(pixels) = pixels {
        render_raster(pixels, transform, image.rendering_mode(), pixmap);
      }
    }
  }
}

fn render_vector(
  tree: &usvg::Tree,
  transform: tiny_skia::Transform,
  pixmap: &mut tiny_skia::PixmapMut,
) {
  let mut sub_pixmap = tiny_skia::Pixmap::new(pixmap.width(), pixmap.height()).unwrap();
  render(tree, transform, &mut sub_pixmap.as_mut(), None, [0.; 2]);
  pixmap::draw_over(pixmap, sub_pixmap.as_ref(), 0, 0, 1.0, false);
}

fn render_raster(
  (mut pixels, width, height): (Vec<u8>, usize, usize),
  transform: tiny_skia::Transform,
  rendering_mode: usvg::ImageRendering,
  pixmap: &mut tiny_skia::PixmapMut,
) -> Option<()> {
  for pixel in pixels.as_chunks_mut::<4>().0 {
    let [b, g, r, a] = *pixel;
    let color = tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
    *pixel = [color.red(), color.green(), color.blue(), a];
  }
  let raster = tiny_skia::Pixmap::from_vec(
    pixels,
    tiny_skia::IntSize::from_wh(width as u32, height as u32)?,
  )?;

  let rect =
    tiny_skia::Size::from_wh(raster.width() as f32, raster.height() as f32)?.to_rect(0.0, 0.0)?;

  let quality = match rendering_mode {
    usvg::ImageRendering::OptimizeQuality | usvg::ImageRendering::HighQuality => {
      tiny_skia::FilterQuality::Bicubic
    }
    usvg::ImageRendering::OptimizeSpeed
    | usvg::ImageRendering::CrispEdges
    | usvg::ImageRendering::Pixelated => tiny_skia::FilterQuality::Nearest,
    usvg::ImageRendering::Smooth => tiny_skia::FilterQuality::Bilinear,
  };

  let pattern = tiny_skia::Pattern::new(
    raster.as_ref(),
    tiny_skia::SpreadMode::Pad,
    quality,
    1.0,
    tiny_skia::Transform::default(),
  );
  let paint = tiny_skia::Paint {
    shader: pattern,
    ..Default::default()
  };

  pixmap.fill_rect(rect, &paint, transform, None);

  Some(())
}

fn oval(path: &usvg::Path, ts: tiny_skia::Transform) -> Option<tiny_skia::Path> {
  let bounds = path.data().bounds();
  // usvg represents an ellipse as four cubic arcs. Restore the conic
  // approximation in device space so its subdivision follows the scale.
  let (cx, cy) = (
    bounds.x() + bounds.width() * 0.5,
    bounds.y() + bounds.height() * 0.5,
  );
  let points = path.data().points();
  use usvg::tiny_skia_path::PathVerb::{Close, Cubic, Move};
  let oval = path.rendering_mode().use_shape_antialiasing()
    && !ts.has_skew()
    && points.len() == 13
    && path.data().verbs() == [Move, Cubic, Cubic, Cubic, Cubic, Close]
    && points.iter().enumerate().all(|(i, p)| {
      const K: f32 = 0.5522848;
      const ARC: [f32; 12] = [1., 1., K, 0., -K, -1., -1., -1., -K, 0., K, 1.];
      (p.x - (cx + bounds.width() * 0.5 * ARC[i % 12])).abs() < 0.0001
        && (p.y - (cy + bounds.height() * 0.5 * ARC[(i + 9) % 12])).abs() < 0.0001
    });

  if !oval {
    return None;
  }
  tiny_skia::PathBuilder::from_oval(bounds.transform(ts)?)
}

fn clip_mask(
  clip: &usvg::ClipPath,
  transform: tiny_skia::Transform,
  pixmap: &tiny_skia::Pixmap,
) -> Option<tiny_skia::Mask> {
  // A single path can fill a mask directly. Keep pixmaps for multiple paths: overlap rounding differs.
  let mut ts = transform.pre_concat(clip.transform());
  let mut group = clip.root();
  let path = loop {
    match group.children() {
      [usvg::Node::Path(path)] => break path,
      [usvg::Node::Group(child)] if child.clip_path().is_none() => {
        ts = ts.pre_concat(child.transform());
        group = child;
      }
      [usvg::Node::Text(text)] => group = text.flattened(),
      _ => return None,
    }
  };
  let mut mask = tiny_skia::Mask::new(pixmap.width(), pixmap.height())?;
  let bounds = path.data().bounds();
  if let Some(fill) = path.fill()
    && path.is_visible()
    && bounds.width() != 0.0
    && bounds.height() != 0.0
  {
    let rule = match fill.rule() {
      usvg::FillRule::NonZero => tiny_skia::FillRule::Winding,
      usvg::FillRule::EvenOdd => tiny_skia::FillRule::EvenOdd,
    };
    let anti_alias = path.rendering_mode().use_shape_antialiasing();
    if let Some(oval) = oval(path, ts) {
      let (w, h) = (mask.width() as usize, mask.height() as usize);
      let bytes = mask.data_mut();
      pixmap::coverage(w, h, oval.points(), true, false, |x, y, alpha, _| {
        bytes[y * w + x] = alpha
      });
    } else {
      mask.fill_path(path.data(), rule, anti_alias, ts);
    }
  }
  Some(mask)
}

fn clip(clip: &usvg::ClipPath, transform: tiny_skia::Transform, pixmap: &mut tiny_skia::Pixmap) {
  if let Some(mask) = clip_mask(clip, transform, pixmap) {
    if let Some(clip) = clip.clip_path() {
      self::clip(clip, transform, pixmap);
    }
    pixmap::apply_mask(pixmap, &mask);
    return;
  }

  let mut clip_pixmap = tiny_skia::Pixmap::new(pixmap.width(), pixmap.height()).unwrap();
  clip_pixmap.fill(tiny_skia::Color::BLACK);

  clip_children(
    clip.root(),
    tiny_skia::BlendMode::Clear,
    transform.pre_concat(clip.transform()),
    &mut clip_pixmap.as_mut(),
  );

  if let Some(clip) = clip.clip_path() {
    self::clip(clip, transform, pixmap);
  }

  let mut mask = tiny_skia::Mask::from_pixmap(clip_pixmap.as_ref(), tiny_skia::MaskType::Alpha);
  mask.invert();
  pixmap::apply_mask(pixmap, &mask);
}

fn clip_children(
  parent: &usvg::Group,
  mode: tiny_skia::BlendMode,
  transform: tiny_skia::Transform,
  pixmap: &mut tiny_skia::PixmapMut,
) {
  for child in parent.children() {
    match child {
      usvg::Node::Path(path) => {
        if !path.is_visible() {
          continue;
        }

        let max_bbox = tiny_skia::IntRect::from_xywh(0, 0, 1, 1).unwrap();
        fill_path(path, mode, max_bbox, transform, pixmap, None);
      }
      usvg::Node::Text(text) => {
        clip_children(text.flattened(), mode, transform, pixmap);
      }
      usvg::Node::Group(group) => {
        let transform = transform.pre_concat(group.transform());

        if let Some(clip) = group.clip_path() {
          clip_group(group, clip, transform, pixmap);
        } else {
          clip_children(group, mode, transform, pixmap);
        }
      }
      _ => {}
    }
  }
}

fn clip_group(
  children: &usvg::Group,
  clip: &usvg::ClipPath,
  transform: tiny_skia::Transform,
  pixmap: &mut tiny_skia::PixmapMut,
) {
  let mut clip_pixmap = tiny_skia::Pixmap::new(pixmap.width(), pixmap.height()).unwrap();

  clip_children(
    children,
    tiny_skia::BlendMode::SourceOver,
    transform,
    &mut clip_pixmap.as_mut(),
  );
  self::clip(clip, transform, &mut clip_pixmap);

  let paint = tiny_skia::PixmapPaint {
    blend_mode: tiny_skia::BlendMode::Xor,
    ..Default::default()
  };
  pixmap.draw_pixmap(
    0,
    0,
    clip_pixmap.as_ref(),
    &paint,
    tiny_skia::Transform::identity(),
    None,
  );
}

fn mask(
  mask: &usvg::Mask,
  max_bbox: tiny_skia::IntRect,
  transform: tiny_skia::Transform,
  pixmap: &mut tiny_skia::Pixmap,
) {
  if mask.root().children().is_empty() {
    pixmap.fill(tiny_skia::Color::TRANSPARENT);
    return;
  }

  let mut mask_pixmap = tiny_skia::Pixmap::new(pixmap.width(), pixmap.height()).unwrap();

  {
    let mut alpha_mask = tiny_skia::Mask::new(pixmap.width(), pixmap.height()).unwrap();
    alpha_mask.fill_path(
      &tiny_skia::PathBuilder::from_rect(mask.rect().to_rect()),
      tiny_skia::FillRule::Winding,
      true,
      transform,
    );

    render_nodes(
      mask.root(),
      max_bbox,
      transform,
      &mut mask_pixmap.as_mut(),
      None,
      Layer::default(),
    );

    pixmap::apply_mask(&mut mask_pixmap, &alpha_mask);
  }

  if let Some(mask) = mask.mask() {
    self::mask(mask, max_bbox, transform, pixmap);
  }

  let mask_type = match mask.kind() {
    usvg::MaskType::Luminance => tiny_skia::MaskType::Luminance,
    usvg::MaskType::Alpha => tiny_skia::MaskType::Alpha,
  };

  let mask = tiny_skia::Mask::from_pixmap(mask_pixmap.as_ref(), mask_type);
  pixmap::apply_mask(pixmap, &mask);
}

fn render_path(
  path: &usvg::Path,
  max_bbox: tiny_skia::IntRect,
  transform: tiny_skia::Transform,
  pixmap: &mut tiny_skia::PixmapMut,
  mask: Option<&tiny_skia::Mask>,
) {
  if !path.is_visible() {
    return;
  }

  let blend_mode = tiny_skia::BlendMode::SourceOver;
  if path.paint_order() == usvg::PaintOrder::FillAndStroke {
    fill_path(path, blend_mode, max_bbox, transform, pixmap, mask);
    stroke_path(path, max_bbox, transform, pixmap, mask);
  } else {
    stroke_path(path, max_bbox, transform, pixmap, mask);
    fill_path(path, blend_mode, max_bbox, transform, pixmap, mask);
  }
}

fn fill_path(
  path: &usvg::Path,
  blend_mode: tiny_skia::BlendMode,
  max_bbox: tiny_skia::IntRect,
  transform: tiny_skia::Transform,
  pixmap: &mut tiny_skia::PixmapMut,
  mask: Option<&tiny_skia::Mask>,
) -> Option<()> {
  let fill = path.fill()?;

  if path.data().bounds().width() == 0.0 || path.data().bounds().height() == 0.0 {
    return None;
  }

  use usvg::tiny_skia_path::PathVerb::{Close, Line, Move};
  let rect = if !transform.has_skew()
    && blend_mode == tiny_skia::BlendMode::SourceOver
    && let [a, b, c, d] = path.data().points()
    && a.x == d.x
    && b.x == c.x
    && a.y == b.y
    && c.y == d.y
    && path.data().verbs() == [Move, Line, Line, Line, Close]
  {
    path.data().bounds().transform(transform)
  } else {
    None
  };
  // Interpolate straight colors and opacity before applying the fill opacity.
  if let Some(rect) = rect
    && let usvg::Paint::LinearGradient(g) = fill.paint()
    && g.spread_method() == usvg::SpreadMethod::Pad
    && mask.is_none()
    && [rect.left(), rect.top(), rect.right(), rect.bottom()]
      .iter()
      .all(|v| (*v - v.round()).abs() <= v.abs() * f32::EPSILON * 2.)
    && let Some(mat) = transform.pre_concat(g.transform()).invert()
    && (g.x1() != g.x2() || g.y1() != g.y2())
    && g.stops().len() >= 2
    && g
      .stops()
      .windows(2)
      .all(|pair| pair[1].offset() > pair[0].offset())
  {
    let dx = g.x2() - g.x1();
    let dy = g.y2() - g.y1();
    let k = 1. / (dx * dx + dy * dy);
    let (sx, sy) = (
      (mat.sx * dx + mat.ky * dy) * k,
      (mat.kx * dx + mat.sy * dy) * k,
    );
    let tx = ((mat.tx - g.x1()) * dx + (mat.ty - g.y1()) * dy) * k;
    let opacity = fill.opacity().to_u8() as f32;
    let color = |s: &usvg::Stop| {
      let c = s.color();
      [
        c.red as f32 / 255.,
        c.green as f32 / 255.,
        c.blue as f32 / 255.,
        s.opacity().get(),
      ]
    };
    let segments: Vec<_> = g
      .stops()
      .windows(2)
      .map(|p| {
        let (a, b) = (color(&p[0]), color(&p[1]));
        let (start, end) = (p[0].offset().get(), p[1].offset().get());
        let m: [f32; 4] = std::array::from_fn(|i| (b[i] - a[i]) / (end - start));
        let bias: [f32; 4] = std::array::from_fn(|i| a[i] - m[i] * start);
        (start, end, m, bias)
      })
      .collect();
    let (w, h) = (pixmap.width() as usize, pixmap.height() as usize);
    let pixels = pixmap.data_mut().as_chunks_mut::<4>().0;
    let left = (rect.left().round() as usize).min(w);
    let right = (rect.right().round() as usize).min(w);
    use fearless_simd::{Level, dispatch, f32x4, prelude::*, u32x4};
    dispatch!(Level::baseline(), simd => {
      // Process four neighboring pixels at once. A span can cross a stop.
      let x0 = f32x4::from_fn(simd, |j| (left + j) as f32 + 0.5);
      let mut i = 0;
      let dither: [[_; 2]; 8] = std::array::from_fn(|y| {
        // The same 8 by 8 ordered dither as the gradient shader.
        std::array::from_fn(|k| {
          f32x4::from_fn(simd, |j| {
            let x = left + k * 4 + j;
            let z = x ^ y;
            let n = ((z & 1) << 5)
              | ((x & 1) << 4)
              | ((z & 2) << 2)
              | ((x & 2) << 1)
              | ((z & 4) >> 1)
              | ((x & 4) >> 2);
            (n as f32 - 31.5) / 64.
          })
        })
      });
      for y in rect.top().round() as usize..h.min(rect.bottom().round() as usize) {
        let row = (y as f32 + 0.5) * sy;
        let noise = dither[y & 7];
        let mut x = x0;
        for (k, chunk) in pixels[y * w + left..y * w + right]
          .chunks_mut(4)
          .enumerate()
        {
          let t = x.mul_add(sx, row) + tx;
          x += 4.;
          let (lo, hi) = if sx < 0. { (t[3], t[0]) } else { (t[0], t[3]) };
          while i + 1 < segments.len() && lo >= segments[i].1 {
            i += 1;
          }
          while i > 0 && lo < segments[i].0 {
            i -= 1;
          }
          let eval = |(a, b, m, bias): (f32, f32, [f32; 4], [f32; 4])| {
            let t = t.max(a).min(b);
            [0, 1, 2, 3].map(|c| t * m[c] + bias[c])
          };
          let mut rgba = eval(segments[i]);
          while i + 1 < segments.len() && hi >= segments[i].1 {
            i += 1;
            let mask = t.simd_ge(segments[i].0);
            let next = eval(segments[i]);
            rgba = std::array::from_fn(|c| mask.select(next[c], rgba[c]));
          }
          let alpha = rgba[3] * opacity;
          let byte = |v: f32x4<_>| u32x4::truncate_from(v.round());
          let channel =
            |c: usize| byte(rgba[c].mul_add(alpha, noise[k & 1]).min(alpha).max(0.));
          let words: [u32; 4] =
            (channel(0) | (channel(1) << 8) | (channel(2) << 16) | (byte(alpha) << 24)).into();
          let src = words.map(u32::to_le_bytes);
          if chunk == [[0; 4]; 4] {
            chunk.copy_from_slice(&src);
          } else {
            for (d, p) in chunk.iter_mut().zip(src) {
              pixmap::over(d, p);
            }
          }
        }
      }
    });
    return Some(());
  }
  if let usvg::Paint::Color(color) = fill.paint()
    && mask.is_none()
    && blend_mode == tiny_skia::BlendMode::SourceOver
    && let Some(oval) = oval(path, transform)
  {
    let alpha = fill.opacity().to_u8();
    let src =
      tiny_skia::ColorU8::from_rgba(color.red, color.green, color.blue, alpha).premultiply();
    let src = [src.red(), src.green(), src.blue(), alpha];
    let (w, h) = (pixmap.width() as usize, pixmap.height() as usize);
    let pixels = pixmap.data_mut().as_chunks_mut::<4>().0;
    let small = oval.bounds().width() <= 32. && oval.bounds().height() <= 32.;
    pixmap::coverage(w, h, oval.points(), true, small, |x, y, c, pair| {
      // Two-pixel spans round after combining both colors.
      if pair && c < 255 {
        let scale = c as u32 + 1;
        let inv = 256 - src[3] as u32 * scale / 255;
        for (d, s) in pixels[y * w + x].iter_mut().zip(src) {
          *d = ((s as u32 * scale + *d as u32 * inv) >> 8) as u8;
        }
        return;
      }
      let src = src.map(|v| ((u16::from(v) * (c as u16 + 1)) >> 8) as u8);
      let inv = 256 - src[3] as u16;
      for (d, s) in pixels[y * w + x].iter_mut().zip(src) {
        *d = s + ((u16::from(*d) * inv) >> 8) as u8;
      }
    });
    return Some(());
  }
  // Match Skia's 8-bit coverage on translucent or fractional solid rectangles.
  if let Some(rect) = rect
    && let usvg::Paint::Color(color) = fill.paint()
    && path.rendering_mode().use_shape_antialiasing()
    && (mask.is_some()
      || fill.opacity() != usvg::Opacity::ONE
      || [rect.left(), rect.top(), rect.right(), rect.bottom()]
        .iter()
        .any(|v| v.fract() != 0.))
  {
    let alpha = fill.opacity().to_u8();
    let src =
      tiny_skia::ColorU8::from_rgba(color.red, color.green, color.blue, alpha).premultiply();
    let src = [src.red(), src.green(), src.blue(), alpha];
    let (w, h) = (pixmap.width(), pixmap.height());
    let rect = rect.intersect(&tiny_skia::Rect::from_xywh(0., 0., w as f32, h as f32)?)?;
    let dst = pixmap.data_mut().as_chunks_mut::<4>().0;
    pixmap::rect_coverage(rect, |x, y, mut coverage| {
      let i = y * w as usize + x;
      if let Some(mask) = mask {
        coverage = (coverage * usize::from(mask.data()[i])) >> 8;
      }
      let mut src = src;
      if coverage < 255 {
        src = src.map(|v| ((usize::from(v) * (coverage + 1)) >> 8) as u8);
      }
      let inv = 256 - u16::from(src[3]);
      for (d, s) in dst[i].iter_mut().zip(src) {
        *d = s + ((u16::from(*d) * inv) >> 8) as u8;
      }
    });
    return Some(());
  }
  let rule = match fill.rule() {
    usvg::FillRule::NonZero => tiny_skia::FillRule::Winding,
    usvg::FillRule::EvenOdd => tiny_skia::FillRule::EvenOdd,
  };

  let mut pattern = None;
  let mut paint = convert_paint(
    fill.paint(),
    fill.opacity(),
    max_bbox,
    transform,
    &mut pattern,
  )?;
  paint.anti_alias = path.rendering_mode().use_shape_antialiasing();
  paint.blend_mode = blend_mode;

  pixmap.fill_path(path.data(), &paint, rule, transform, mask);
  Some(())
}

fn stroke_path(
  path: &usvg::Path,
  max_bbox: tiny_skia::IntRect,
  transform: tiny_skia::Transform,
  pixmap: &mut tiny_skia::PixmapMut,
  mask: Option<&tiny_skia::Mask>,
) -> Option<()> {
  let stroke = path.stroke()?;
  let mut pattern = None;
  let mut paint = convert_paint(
    stroke.paint(),
    stroke.opacity(),
    max_bbox,
    transform,
    &mut pattern,
  )?;
  paint.anti_alias = path.rendering_mode().use_shape_antialiasing();

  pixmap.stroke_path(path.data(), &paint, &stroke.to_tiny_skia(), transform, mask);

  Some(())
}

fn convert_paint<'a>(
  paint: &'a usvg::Paint,
  opacity: usvg::Opacity,
  max_bbox: tiny_skia::IntRect,
  transform: tiny_skia::Transform,
  pattern_pixmap: &'a mut Option<tiny_skia::Pixmap>,
) -> Option<tiny_skia::Paint<'a>> {
  let mut result = tiny_skia::Paint::default();
  match paint {
    usvg::Paint::Color(c) => {
      result.set_color_rgba8(c.red, c.green, c.blue, opacity.to_u8());
    }
    usvg::Paint::LinearGradient(lg) => {
      result.shader = convert_linear_gradient(lg, opacity)?;
    }
    usvg::Paint::RadialGradient(rg) => {
      result.shader = convert_radial_gradient(rg, opacity)?;
    }
    usvg::Paint::Pattern(pattern) => {
      let (patt_pix, patt_ts) = render_pattern_pixmap(pattern, max_bbox, transform)?;
      result.shader = tiny_skia::Pattern::new(
        pattern_pixmap.insert(patt_pix).as_ref(),
        tiny_skia::SpreadMode::Repeat,
        tiny_skia::FilterQuality::Bicubic,
        opacity.get(),
        patt_ts,
      );
    }
  }
  Some(result)
}

fn convert_linear_gradient(
  gradient: &usvg::LinearGradient,
  opacity: usvg::Opacity,
) -> Option<tiny_skia::Shader<'_>> {
  let (mode, points) = convert_base_gradient(gradient, opacity);

  let shader = tiny_skia::LinearGradient::new(
    (gradient.x1(), gradient.y1()).into(),
    (gradient.x2(), gradient.y2()).into(),
    points,
    mode,
    gradient.transform(),
  )?;

  Some(shader)
}

fn convert_radial_gradient(
  gradient: &usvg::RadialGradient,
  opacity: usvg::Opacity,
) -> Option<tiny_skia::Shader<'_>> {
  let (mode, points) = convert_base_gradient(gradient, opacity);

  let shader = tiny_skia::RadialGradient::new(
    (gradient.fx(), gradient.fy()).into(),
    gradient.fr().get(),
    (gradient.cx(), gradient.cy()).into(),
    gradient.r().get(),
    points,
    mode,
    gradient.transform(),
  )?;

  Some(shader)
}

fn convert_base_gradient(
  gradient: &usvg::BaseGradient,
  opacity: usvg::Opacity,
) -> (tiny_skia::SpreadMode, Vec<tiny_skia::GradientStop>) {
  let mode = match gradient.spread_method() {
    usvg::SpreadMethod::Pad => tiny_skia::SpreadMode::Pad,
    usvg::SpreadMethod::Reflect => tiny_skia::SpreadMode::Reflect,
    usvg::SpreadMethod::Repeat => tiny_skia::SpreadMode::Repeat,
  };

  let mut points = Vec::with_capacity(gradient.stops().len());
  for stop in gradient.stops() {
    let alpha = stop.opacity() * opacity;
    let color = tiny_skia::Color::from_rgba8(
      stop.color().red,
      stop.color().green,
      stop.color().blue,
      alpha.to_u8(),
    );
    points.push(tiny_skia::GradientStop::new(stop.offset().get(), color));
  }

  (mode, points)
}

fn render_pattern_pixmap(
  pattern: &usvg::Pattern,
  max_bbox: tiny_skia::IntRect,
  transform: tiny_skia::Transform,
) -> Option<(tiny_skia::Pixmap, tiny_skia::Transform)> {
  let (sx, sy) = {
    let ts2 = transform.pre_concat(pattern.transform());
    ts2.get_scale()
  };

  let rect = pattern.rect();
  let img_size = tiny_skia::IntSize::from_wh(
    (rect.width() * sx).round() as u32,
    (rect.height() * sy).round() as u32,
  )?;
  let mut pixmap = tiny_skia::Pixmap::new(img_size.width(), img_size.height())?;

  let transform = tiny_skia::Transform::from_scale(sx, sy);
  render_nodes(
    pattern.root(),
    max_bbox,
    transform,
    &mut pixmap.as_mut(),
    None,
    Layer::default(),
  );

  let mut ts = tiny_skia::Transform::default();
  ts = ts.pre_concat(pattern.transform());
  ts = ts.pre_translate(rect.x(), rect.y());
  ts = ts.pre_scale(1.0 / sx, 1.0 / sy);

  Some((pixmap, ts))
}

// Chrome's 512px tiles overlap by one texel on either side.
pub const TILE_STRIDE: u32 = 512 - 2;

fn spans(end: u32, first: u32) -> impl Iterator<Item = (u32, u32, u32, u32)> {
  let mut start = 0;
  std::iter::from_fn(move || {
    if start >= end {
      return None;
    }
    let a = start;
    start = if a == 0 {
      if first == 0 { end } else { first.min(end) }
    } else {
      (a + TILE_STRIDE).min(end)
    };
    Some((a, start, a.saturating_sub(1), (start + 1).min(end)))
  })
}

// Render the overlap but keep only the interior of each tile.
pub fn render_tiles(
  tree: &usvg::Tree,
  transform: tiny_skia::Transform,
  pixmap: &mut tiny_skia::PixmapMut,
  low: &mut Vec<[u8; 4]>,
  split: [u32; 2],
  origin: [f32; 2],
) {
  let (w, h) = (pixmap.width(), pixmap.height());
  let limit =
    tiny_skia::IntRect::from_xywh(-(w as i32) * 2, -(h as i32) * 2, w * 5, h * 5).unwrap();
  // Filtered gradients also need a separate dither origin per tile.
  if tree.linear_gradients().is_empty() {
    render_nodes(
      tree.root(),
      limit,
      transform,
      pixmap,
      Some(low),
      Layer {
        split,
        origin,
        ..Default::default()
      },
    );
    return;
  }
  let dst = pixmap.data_mut().as_chunks_mut::<4>().0;
  let shared = Shared::default();
  for (top, bottom, y, b) in spans(h, split[1]) {
    for (left, right, x, r) in spans(w, split[0]) {
      let mut pixels = tiny_skia::Pixmap::new(r - x, b - y).unwrap();
      let mut fractions = Vec::new();
      render_nodes(
        tree.root(),
        limit,
        transform.post_translate(-(x as f32), -(y as f32)),
        &mut pixels.as_mut(),
        Some(&mut fractions),
        Layer {
          tiled: true,
          split: [0; 2],
          origin: [
            if x == 0 { origin[0] } else { 0. },
            if y == 0 { origin[1] } else { 0. },
          ],
          parent: None,
          at: [x as i32, y as i32],
          shared: Some(&shared),
        },
      );
      let src = pixels.data().as_chunks::<4>().0;
      let n = src.len();
      if !fractions.is_empty() && low.is_empty() {
        low.resize(dst.len(), [128; 4]);
      }
      if fractions.len() > n {
        low.resize(dst.len() * 2, [0; 4]);
      }
      for row in top..bottom {
        let start = (row * w + left) as usize;
        let offset = ((row - y) * (r - x) + left - x) as usize;
        let len = (right - left) as usize;
        dst[start..start + len].copy_from_slice(&src[offset..offset + len]);
        for (out, part) in low
          .chunks_exact_mut(dst.len())
          .zip(fractions.chunks_exact(n))
        {
          out[start..start + len].copy_from_slice(&part[offset..offset + len]);
        }
      }
    }
  }
}
