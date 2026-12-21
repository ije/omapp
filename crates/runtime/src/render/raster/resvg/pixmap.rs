// Copyright 2018 the Resvg Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Integrate the signed area to the left of each edge of a convex outline.
// Skia snaps scanlines to quarters and edge intersections to sixteenths.
pub(super) fn coverage(
  w: usize,
  h: usize,
  points: &[tiny_skia::Point],
  oval: bool,
  small_mask: bool,
  mut emit: impl FnMut(usize, usize, u8, bool),
) {
  struct Edge {
    top: f32,
    bottom: f32,
    x: f32,
    slope: f32,
    sign: f32,
    inv: f32,
  }
  let mut edges = Vec::with_capacity(points.len() * if oval { 2 } else { 1 });
  let snap = |y: f32| (y * 4.).round() * 0.25;
  let fixed = |p: tiny_skia::Point| {
    tiny_skia::Point::from_xy((p.x * 256.).trunc() / 256., (p.y * 256.).trunc() / 256.)
  };
  let slope = |dx: f32, dy: f32| {
    let (x, y) = ((dx * 64.).floor(), (dy * 64.).floor());
    if y == 0. {
      0.
    } else if (8.0..1024.).contains(&y) && x.abs() < 4096. {
      // Short edges use Skia's fixed-point reciprocal of a 26.6 divisor.
      let inverse = (4_194_304. / y).trunc();
      (x * inverse / 64.).floor() / 65536.
    } else {
      (x * 65536. / y).trunc() / 65536.
    }
  };
  if oval {
    // Walk the quadratic arcs from top to bottom. Long segments meet on
    // whole rows, but keep their slope from before the endpoint was snapped.
    let end = points.iter().map(|p| snap(p.y)).fold(f32::MIN, f32::max);
    let last_arc = points
      .iter()
      .step_by(2)
      .map(|p| snap(p.y))
      .filter(|&y| y < end)
      .fold(f32::MIN, f32::max);
    for arc in points.windows(3).step_by(2) {
      let [a, b, c] = [arc[0], arc[1], arc[2]].map(fixed);
      let (p, q, sign) = if a.y < c.y { (a, c, 1.) } else { (c, a, -1.) };
      let steps = ((a - b - b + c).length().sqrt().ceil() as u32)
        .clamp(2, 64)
        .next_power_of_two();
      let (mut x, mut top) = (p.x, snap(p.y));
      let mut last_y = top;
      let start = edges.len();
      for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let u = 1. - t;
        let nx = u * u * p.x + 2. * u * t * b.x + t * t * q.x;
        let ny = if i == steps {
          snap(q.y)
        } else {
          u * u * p.y + 2. * u * t * b.y + t * t * q.y + (snap(p.y) - p.y)
        };
        let long = ny - last_y >= 2. && i < steps;
        let bottom = if long { ny.round() } else { snap(ny) }.min(snap(q.y));
        let dx = slope(nx - x, if long { ny - top } else { bottom - top });
        if top < bottom {
          edges.push(Edge {
            top,
            bottom,
            x,
            slope: dx,
            inv: 64. / (dx * 64.).floor().abs().max(1.),
            sign,
          });
        }
        x = if long { nx + (bottom - ny) * dx } else { nx };
        last_y = ny;
        top = bottom;
      }
      if sign < 0. {
        edges[start..].reverse();
      }
    }
    // Continue smooth edges to the end of the row until the arcs meet at the bottom.
    for i in 0..edges.len() {
      let j = if edges[i].sign > 0. {
        (i + 1) % edges.len()
      } else {
        (i + edges.len() - 1) % edges.len()
      };
      let (a, b) = (&edges[i], &edges[j]);
      if a.sign != b.sign || a.bottom != b.top || a.top >= last_arc {
        continue;
      }
      if a.bottom - a.top >= 1. && b.bottom - b.top >= 1. && (a.slope - b.slope).abs() <= 1. {
        let y = a.bottom.ceil();
        edges[j].x += (y - b.top) * b.slope;
        edges[i].bottom = y;
        edges[j].top = y;
      }
    }
  } else {
    let Some(&last) = points.last() else {
      return;
    };
    let mut a = last;
    for &b in points {
      let (p, q, sign) = if a.y < b.y { (a, b, 1.) } else { (b, a, -1.) };
      a = b;
      if q.y <= 0. || p.y >= h as f32 || q.y == p.y {
        continue;
      }
      // Clip before snapping so the visible segment keeps its edge slope.
      if p.x <= 0. && q.x <= 0. {
        continue;
      }
      let at = |v: tiny_skia::Point| {
        if v.x >= 0. {
          v
        } else {
          tiny_skia::Point::from_xy(0., p.y + (q.y - p.y) * (-p.x / (q.x - p.x)))
        }
      };
      let (p, q) = (at(p), at(q));
      let clip = |v: tiny_skia::Point| {
        let y = v.y.clamp(0., h as f32);
        if y == v.y {
          return fixed(v);
        }
        fixed(tiny_skia::Point::from_xy(
          p.x + (q.x - p.x) * ((y - p.y) / (q.y - p.y)),
          y,
        ))
      };
      let (p, q) = (clip(p), clip(q));
      let (top, bottom) = (snap(p.y), snap(q.y));
      if top < bottom {
        let dx = ((q.x - p.x) * 64.).floor() / 64.;
        edges.push(Edge {
          top,
          bottom,
          x: p.x,
          slope: slope(dx, bottom - top),
          inv: slope(bottom - top, dx.abs()),
          sign,
        });
      }
    }
  }
  // A row is solid between edges. Only the two edge spans need area integration.
  let mut delta = vec![0f32; w + 1];
  for row in 0..h {
    let y = row as f32;
    delta.fill(0.);
    let mut partial = false;
    let mut area = 0.;
    let mut pair = [usize::MAX; 2];
    // Split both edges at the same y when a corner falls inside a row.
    let mut start = y;
    while start < y + 1. {
      let mut end = y + 1.;
      if !oval {
        for edge in &edges {
          for v in [edge.top, edge.bottom] {
            if v > start {
              end = end.min(v);
            }
          }
        }
      }
      // At a shared corner, subtract the uncovered area of both sides.
      let mut overlap = None;
      if end - start < 1. {
        let mut left = f32::NEG_INFINITY;
        let mut right = f32::INFINITY;
        for edge in &edges {
          if edge.bottom <= start || edge.top >= end {
            continue;
          }
          let x = edge.x + edge.slope * (end - start);
          if edge.sign < 0. {
            left = edge.x.max(x);
          } else {
            right = edge.x.min(x);
          }
        }
        if left.ceil() > right.floor() {
          overlap = Some(left.floor());
        }
      }
      for edge in &mut edges {
        let Edge {
          top: y0,
          bottom: y1,
          x,
          slope,
          inv,
          sign,
        } = *edge;
        let (top, bottom) = (y0.max(start), y1.min(end));
        if bottom <= top {
          continue;
        }
        // Step in 16.16 fixed point before snapping the intersections.
        let (x0, x1) = if oval {
          (x + (top - y0) * slope, x + (bottom - y0) * slope)
        } else {
          edge.x += ((bottom - top) * slope * 65536.).floor() / 65536.;
          (x, edge.x)
        };
        let (x0, x1) = ((x0 * 16.).round() / 16., (x1 * 16.).round() / 16.);
        // A clipped left edge that starts inside a row keeps full
        // coverage until the next scanline. Its slope still advances.
        if !oval && sign < 0. && top == y0 && top > y && x == 0. && x1 <= 1. {
          continue;
        }
        let (l, r) = (x0.min(x1), x0.max(x1));
        let full = ((bottom - top) * 255.).round();
        partial |= full < 255.;
        let dy = sign * full;
        area += dy;
        let span = r.ceil() - l.floor();

        if span == 2. && l >= 0. {
          pair[usize::from(sign > 0.)] = l as usize;
        }
        let mut last = dy;
        for (x, d) in delta
          .iter_mut()
          .enumerate()
          .take((r.ceil() as usize).min(w))
          .skip(l as usize)
        {
          let a = x as f32;
          // Integrate a single trapezoid, the end triangles or the interior strip.
          let value = if span <= 1. {
            let fraction = (l + r) * 0.5 - a;
            let unit = if full == 255. { 256. } else { full };
            if (sign > 0.) != (overlap == Some(a)) {
              (fraction * unit).floor()
            } else {
              full - ((1. - fraction) * unit).floor()
            }
          } else if a <= l || a + 1. >= r {
            let width = if a <= l { a + 1. - l } else { r - a };
            let scale = if span == 2. || (a <= l) == (sign < 0.) {
              (inv * 32.).floor() * 4.
            } else {
              inv * 128.
            };
            let triangle = (width * width * scale).floor();
            if a <= l { full - triangle } else { triangle }
          } else if sign > 0. {
            full - ((a + 0.5 - l) * inv * 256.).floor()
          } else {
            ((r - a - 0.5) * inv * 256.).floor()
          };
          let value = value.clamp(0., full);
          *d += last - sign * value;
          last = sign * value;
        }
        delta[(r.ceil() as usize).min(w)] += last;
      }
      start = end;
    }
    // Walk left to right so bitmap spans start at their first covered pixel.
    for (x, d) in delta[..w].iter().enumerate() {
      area -= *d;
      let mut alpha = area.abs() as u8;
      // Skia accumulates partial rows into runs and snaps the end bins when flushing.
      if partial && !small_mask {
        alpha = match alpha {
          0..=7 => 0,
          248.. => 255,
          _ => alpha,
        };
      }
      if alpha > 0 {
        emit(
          x,
          row,
          alpha,
          !small_mask && !partial && pair.iter().any(|&p| x.wrapping_sub(p) < 2),
        );
      }
    }
  }
}

pub(super) fn rect_coverage(rect: tiny_skia::Rect, mut emit: impl FnMut(usize, usize, usize)) {
  let [left, top, right, bottom] =
    [rect.left(), rect.top(), rect.right(), rect.bottom()].map(|v| (v * 256.).round() as usize);
  for y in top / 256..bottom.div_ceil(256) {
    let dy = bottom.min(y * 256 + 256) - top.max(y * 256);
    for x in left / 256..right.div_ceil(256) {
      let dx = right.min(x * 256 + 256) - left.max(x * 256);
      emit(x, y, (dx * dy) >> 8);
    }
  }
}

pub(super) fn bitmap(
  dst: &mut [u8; 4],
  src: [u8; 4],
  a: u8,
  low: Option<&mut Vec<[u8; 4]>>,
  index: usize,
  len: usize,
) {
  if src[3] == 0 {
    return;
  }
  if a == 255 {
    if dst[3] == 0 || src[3] == 255 {
      *dst = src;
      return;
    }
    return over(dst, src);
  }
  // Skia truncates the covered bitmap and backdrop together. Keep
  // the fraction centered between the first and last truncation bins.
  let scale = u32::from(a) + 1;
  let inv = 256 - u32::from(src[3]) * scale / 255;
  let alpha = 255. - (255. - f32::from(dst[3])) * inv as f32 / 256.;
  // The rounded pixel stays premultiplied. Keep fractional color from
  // the covered sample until the page backdrop is added.
  let limit = alpha.round() + 127. / 256.;
  let mut rgba = [alpha; 4];
  for c in 0..3 {
    let sum = u32::from(src[c]) * scale + u32::from(dst[c]) * inv;
    rgba[c] = ((sum as f32 - 127.5) / 256.).clamp(0., limit);
  }
  store(dst, rgba, low, index, len);
}

pub(super) fn store(
  dst: &mut [u8; 4],
  rgba: [f32; 4],
  low: Option<&mut Vec<[u8; 4]>>,
  index: usize,
  len: usize,
) {
  *dst = rgba.map(|v| v.round() as u8);
  if let Some(low) = low {
    if low.is_empty() {
      low.resize(len, [128; 4]);
    }
    let residual: [f32; 4] = std::array::from_fn(|i| (rgba[i] - f32::from(dst[i])) * 256.);
    let mut encoded = residual.map(|v| (v + 128.).round() as u8);
    // Quantizing color and alpha separately can turn a near tie into
    // an exact half. Keep their difference on the original side of the tie.
    for c in 0..3 {
      if encoded[c].abs_diff(encoded[3]) == 128 {
        let error = residual[c] - residual[3] - (f32::from(encoded[c]) - f32::from(encoded[3]));
        if error != 0. {
          encoded[c] = encoded[c].saturating_add_signed(error.signum() as i8);
        }
      }
    }
    low[index] = encoded;
  }
}

pub(super) fn draw_rect(
  dst: &mut tiny_skia::PixmapMut,
  rect: tiny_skia::Rect,
  ts: tiny_skia::Transform,
  antialias: bool,
  clip: Option<tiny_skia::IntRect>,
  mut draw: impl FnMut(usize, &mut [u8; 4], tiny_skia::Point, u8),
) -> Option<()> {
  if ts.is_identity() {
    let (w, h) = (dst.width(), dst.height());
    let rect = rect.intersect(&tiny_skia::Rect::from_xywh(0., 0., w as f32, h as f32)?)?;
    let pixels = dst.data_mut().as_chunks_mut::<4>().0;
    rect_coverage(rect, |x, y, a| {
      let i = y * w as usize + x;
      draw(
        i,
        &mut pixels[i],
        tiny_skia::Point::from_xy(x as f32 + 0.5, y as f32 + 0.5),
        a.min(255) as u8,
      );
    });
    return Some(());
  }
  // Include the overlap when snapping edges, then write only the tile interior.
  let w = dst.width() as usize;
  let clip = clip.unwrap_or(tiny_skia::IntRect::from_xywh(
    0,
    0,
    dst.width(),
    dst.height(),
  )?);
  let (ox, oy) = ((clip.left() - 1).max(0), (clip.top() - 1).max(0));
  let path = tiny_skia::PathBuilder::from_rect(rect)
    .transform(ts.post_translate(-(ox as f32), -(oy as f32)))?;
  let view = tiny_skia::IntRect::from_xywh(
    0,
    0,
    (clip.right() - ox) as u32,
    (clip.bottom() - oy) as u32,
  )?;
  let area = path.bounds().round_out()?.intersect(&view)?;
  let local = path.transform(tiny_skia::Transform::from_translate(
    -area.x() as f32,
    -area.y() as f32,
  ))?;
  let area = area.translate(ox, oy)?;
  let pixels = dst.data_mut().as_chunks_mut::<4>().0;
  // A transparent border already antialiases the draw through bilinear sampling.
  if !antialias {
    let pts = local.points();
    for y in 0..area.height() as usize {
      let cy = y as f32 + 0.5;
      let mut left = area.width() as f32;
      let mut right = 0f32;
      let mut a = pts.last()?;
      for b in pts {
        if (a.y > cy) != (b.y > cy) {
          let x = a.x + (cy - a.y) / (b.y - a.y) * (b.x - a.x);
          left = left.min(x);
          right = right.max(x);
        }
        a = b;
      }
      let y = y + area.y() as usize;
      for x in left as usize..(right.ceil() as usize).min(area.width() as usize) {
        let x = x + area.x() as usize;
        let i = y * w + x;
        draw(
          i,
          &mut pixels[i],
          tiny_skia::Point::from_xy(x as f32 + 0.5, y as f32 + 0.5),
          255,
        );
      }
    }
    return Some(());
  }
  coverage(
    area.width() as usize,
    area.height() as usize,
    local.points(),
    false,
    false,
    |x, y, alpha, _| {
      let x = x + area.x() as usize;
      let y = y + area.y() as usize;
      if x < clip.x() as usize || y < clip.y() as usize {
        return;
      }
      let i = y * w + x;
      let pt = tiny_skia::Point::from_xy(x as f32 + 0.5, y as f32 + 0.5);
      draw(i, &mut pixels[i], pt, alpha);
    },
  );
  Some(())
}

pub(super) fn over(dst: &mut [u8; 4], src: [u8; 4]) {
  let inv = 255 - u16::from(src[3]);
  for (d, s) in dst.iter_mut().zip(src) {
    *d = s + ((u16::from(*d) * inv + 127) / 255) as u8;
  }
}

// Match tiny-skia's highp f32 SourceOver arithmetic without FMA. Skip transparent pixels and copy opaque
// ones. Negative offsets must not repeat edge pixels.
pub fn draw_over(
  dst: &mut tiny_skia::PixmapMut,
  src: tiny_skia::PixmapRef,
  x: i32,
  y: i32,
  opacity: f32,
  linear: bool,
) {
  use super::filter::color;
  let srgb = linear.then(|| color::table(false));
  let (dw, sw) = (dst.width() as i32, src.width() as i32);
  let [left, top] = [x.max(0), y.max(0)];
  let right = (x + sw).min(dw);
  let bottom = (y + src.height() as i32).min(dst.height() as i32);
  if left >= right || top >= bottom {
    return;
  }
  let len = (right - left) as usize * 4;
  let k = 1.0 / 255.0;
  let (src, dst) = (src.data(), dst.data_mut());
  for row in top..bottom {
    let from = &src[((row - y) * sw + left - x) as usize * 4..][..len];
    let to = &mut dst[(row * dw + left) as usize * 4..][..len];
    for (d, s) in to
      .as_chunks_mut::<4>()
      .0
      .iter_mut()
      .zip(from.as_chunks::<4>().0)
    {
      if *s == [0; 4] {
        continue;
      }
      if let Some(lut) = srgb {
        let alpha = usize::from(s[3]);
        if opacity == 1. && (d[3] == 0 || alpha == 255) {
          *d = [
            lut[alpha][s[0] as usize],
            lut[alpha][s[1] as usize],
            lut[alpha][s[2] as usize],
            s[3],
          ];
        } else {
          let a = alpha as f32;
          let inv = 1. - a * opacity / 255.;
          for c in 0..3 {
            d[c] = (color::srgb(f32::from(s[c]) / a) * a * opacity + f32::from(d[c]) * inv).round()
              as u8;
          }
          d[3] = (a * opacity + f32::from(d[3]) * inv).round() as u8;
        }
        continue;
      }
      if s[3] == 255 && opacity == 1.0 {
        *d = *s;
        continue;
      }
      let inv = 1.0 - s[3] as f32 * k * opacity;
      for (d, s) in d.iter_mut().zip(s) {
        let v = *d as f32 * k * inv + *s as f32 * k * opacity;
        *d = (v.clamp(0.0, 1.0) * 255.0).round_ties_even() as u8;
      }
    }
  }
}

// Match Pixmap::apply_mask: (d * m + 255) >> 8. Mask 255 preserves pixels. Mask 0 clears them.
pub fn apply_mask(pixmap: &mut tiny_skia::Pixmap, mask: &tiny_skia::Mask) {
  for (pixel, &m) in pixmap
    .data_mut()
    .as_chunks_mut::<4>()
    .0
    .iter_mut()
    .zip(mask.data())
  {
    match m {
      255 => {}
      0 => *pixel = [0; 4],
      m => {
        for c in pixel {
          *c = ((*c as u16 * m as u16 + 255) >> 8) as u8;
        }
      }
    }
  }
}

pub fn convert_blend_mode(mode: usvg::BlendMode) -> tiny_skia::BlendMode {
  match mode {
    usvg::BlendMode::Normal => tiny_skia::BlendMode::SourceOver,
    usvg::BlendMode::Multiply => tiny_skia::BlendMode::Multiply,
    usvg::BlendMode::Screen => tiny_skia::BlendMode::Screen,
    usvg::BlendMode::Overlay => tiny_skia::BlendMode::Overlay,
    usvg::BlendMode::Darken => tiny_skia::BlendMode::Darken,
    usvg::BlendMode::Lighten => tiny_skia::BlendMode::Lighten,
    usvg::BlendMode::ColorDodge => tiny_skia::BlendMode::ColorDodge,
    usvg::BlendMode::ColorBurn => tiny_skia::BlendMode::ColorBurn,
    usvg::BlendMode::HardLight => tiny_skia::BlendMode::HardLight,
    usvg::BlendMode::SoftLight => tiny_skia::BlendMode::SoftLight,
    usvg::BlendMode::Difference => tiny_skia::BlendMode::Difference,
    usvg::BlendMode::Exclusion => tiny_skia::BlendMode::Exclusion,
    usvg::BlendMode::Hue => tiny_skia::BlendMode::Hue,
    usvg::BlendMode::Saturation => tiny_skia::BlendMode::Saturation,
    usvg::BlendMode::Color => tiny_skia::BlendMode::Color,
    usvg::BlendMode::Luminosity => tiny_skia::BlendMode::Luminosity,
    usvg::BlendMode::PlusLighter => tiny_skia::BlendMode::Plus,
  }
}

#[cfg(test)]
mod tests {
  #[test]
  fn pixel_helpers_match_tiny_skia() {
    let mut seed = 0x9e37_79b9u32;
    let mut next = |n: u32| {
      seed ^= seed << 13;
      seed ^= seed >> 17;
      seed ^= seed << 5;
      seed % n
    };
    for _ in 0..2000 {
      let mut images = [0, 0].map(|_| {
        let mut pixmap = tiny_skia::Pixmap::new(next(9) + 1, next(9) + 1).unwrap();
        for pixel in pixmap.data_mut().as_chunks_mut::<4>().0 {
          let alpha = [0, 255, next(256)][next(3) as usize];
          *pixel = [0, 0, 0, 0].map(|_| (next(256) % (alpha + 1)) as u8);
          pixel[3] = alpha as u8;
        }
        pixmap
      });
      let [x, y] = [next(6) as i32, next(6) as i32];
      let opacity = [1.0, 0.5, 0.3, 0.77][next(4) as usize];
      let [src, dst] = &mut images;
      let mut expected = dst.clone();
      let paint = tiny_skia::PixmapPaint {
        opacity,
        ..Default::default()
      };
      let identity = tiny_skia::Transform::identity();
      expected.draw_pixmap(x, y, src.as_ref(), &paint, identity, None);
      super::draw_over(&mut dst.as_mut(), src.as_ref(), x, y, opacity, false);
      assert_eq!(dst.data(), expected.data());

      let mut mask = tiny_skia::Mask::new(dst.width(), dst.height()).unwrap();
      for value in mask.data_mut() {
        *value = [0, 255, next(256) as u8][next(3) as usize];
      }
      let mut expected = dst.clone();
      expected.apply_mask(&mask);
      super::apply_mask(dst, &mask);
      assert_eq!(dst.data(), expected.data());
    }
  }
}
