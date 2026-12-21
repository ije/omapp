// Copyright 2018 the Resvg Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

mod box_blur;
pub(super) mod color;
pub(super) mod gaussian;
mod iir_blur;
mod lighting;
mod turbulence;

pub(super) fn apply(
  filters: &[std::sync::Arc<usvg::filter::Filter>],
  transform: tiny_skia::Transform,
  pixmap: &mut tiny_skia::Pixmap,
) -> Option<filtra::types::ColorInterpolation> {
  use filtra::types::{
    BlendMode, ColorChannel, ColorInterpolation, ColorMatrix, CompositeOperator, Filter, Input,
    LightSource, Node, Primitive,
  };
  let (width, height) = (pixmap.width(), pixmap.height());
  let (sx, sy) = (transform.sx, transform.sy);
  if let [filter] = filters
    && filter
      .nodes()
      .iter()
      .all(|n| n.subregion == Default::default())
  {
    let nodes = filter.nodes();
    let pixels = pixmap.data_mut().as_chunks_mut::<4>().0;
    if let [node] = nodes
      && let Primitive::Turbulence(t) = &node.primitive
      && sx > 0.
      && sy > 0.
      && t.base_frequency_x >= 0.
      && t.base_frequency_y >= 0.
      && (!t.stitch_tiles || (transform.tx == 0. && transform.ty == 0.))
    {
      turbulence::apply(t, pixels, width, transform);
      if node.color_interpolation == ColorInterpolation::LinearRgb {
        color::convert(pixels, false);
      }
      return None;
    }
    if gaussian::shadow(nodes, pixels, width as usize, sx, sy).is_some() {
      return None;
    }
    if let [node] = nodes
      && matches!(
        node.inputs.as_slice(),
        [Input::SourceGraphic | Input::SourceAlpha]
      )
      && node.color_interpolation == ColorInterpolation::Srgb
      && (matches!(node.primitive,Primitive::DiffuseLighting(l) if l.kernel_unit_length.is_none())
        || matches!(node.primitive,Primitive::SpecularLighting(l) if l.kernel_unit_length.is_none()))
    {
      lighting::apply(pixels, width as usize, transform, &node.primitive);
      return None;
    }
    if let [node] = nodes
      && node.inputs == [Input::SourceGraphic]
    {
      let linear = node.color_interpolation == ColorInterpolation::LinearRgb;
      match &node.primitive {
        Primitive::GaussianBlur(b)
          if b.edge_mode == filtra::types::EdgeMode::None
            && b.std_dev_x * sx <= 135.
            && b.std_dev_y * sy <= 135. =>
        {
          if linear {
            color::convert(pixels, true);
          }
          gaussian::apply(pixels, width as usize, b.std_dev_x * sx, b.std_dev_y * sy);
          // A transformed blur is sampled before returning to sRGB.
          return Some(node.color_interpolation);
        }
        Primitive::ColorMatrix(m)
          if linear && matches!(m, ColorMatrix::Saturate(_) | ColorMatrix::HueRotate(_)) =>
        {
          // Keep the intermediate linear RGB values in floating point through the matrix.
          let (sin, cos) = match m {
            ColorMatrix::Saturate(s) => (0., *s),
            ColorMatrix::HueRotate(a) => a.to_radians().sin_cos(),
            _ => unreachable!(),
          };
          for p in pixels {
            let alpha = f32::from(p[3]);
            if alpha == 0. {
              continue;
            }
            let [r, g, b] = [p[0], p[1], p[2]].map(|c| color::linear(f32::from(c) / alpha));
            let luma = 0.213 * r + 0.715 * g + 0.072 * b;
            let hue = [b - luma, 0.143 * r + 0.140 * g - 0.283 * b, luma - r];
            for (i, c) in [r, g, b].into_iter().enumerate() {
              let out = luma + cos * (c - luma) + sin * hue[i];
              p[i] = (color::srgb(out.clamp(0., 1.)) * alpha).round() as u8;
            }
          }
          return None;
        }
        Primitive::ConvolveMatrix(k)
          if !linear
            && !k.preserve_alpha
            && k.bias == 0.
            && k.kernel_unit_length.is_none()
            && (k.order_x, k.order_y, k.kernel.len()) == (3, 3, 9)
            && sx > 0.
            && sy > 0.
            && k.target_x.unwrap_or(1) == 1
            && k.target_y.unwrap_or(1) == 1 =>
        {
          // Accumulate normalized channels before rounding ties to even. Pad
          // three scanlines so the inner loop has no edge-mode branches.
          use filtra::types::EdgeMode;
          let w = width as usize;
          let sum = k.kernel.iter().map(|&v| f64::from(v)).sum::<f64>();
          let divisor = k
            .divisor
            .filter(|d| d.is_finite() && *d != 0.)
            .map(f64::from)
            .unwrap_or(if sum == 0. { 1. } else { sum });
          let kernel: [f32; 9] =
            std::array::from_fn(|i| (f64::from(k.kernel[8 - i]) / divisor) as f32);
          let mut rows = [(); 3].map(|_| vec![[0.; 4]; w + 2]);
          let wrap = k.edge_mode == EdgeMode::Wrap;
          let pad = k.edge_mode != EdgeMode::None;
          let (left, right) = if wrap { (w, 1) } else { (1, w) };
          let first = wrap.then(|| pixels[..w].to_vec());
          let h = height as usize;
          for i in 0..h + 2 {
            rows.rotate_left(1);
            let row = &mut rows[2];
            let input = if i == 0 {
              pad.then(|| {
                if wrap {
                  &pixels[pixels.len() - w..]
                } else {
                  &pixels[..w]
                }
              })
            } else if i > h {
              pad.then(|| first.as_deref().unwrap_or(&pixels[pixels.len() - w..]))
            } else {
              Some(&pixels[(i - 1) * w..i * w])
            };
            if let Some(input) = input {
              for (out, p) in row[1..=w].iter_mut().zip(input) {
                *out = p.map(|v| f32::from(v) * (1. / 255.));
              }
              if pad {
                row[0] = row[left];
                row[w + 1] = row[right];
              }
            } else {
              row.fill([0.; 4]);
            }
            if i < 2 {
              continue;
            }
            for (x, out) in pixels[(i - 2) * w..(i - 1) * w].iter_mut().enumerate() {
              let mut sum = [0f32; 4];
              for (j, &weight) in kernel.iter().enumerate() {
                let sample = rows[j / 3][x + j % 3];
                for c in 0..4 {
                  sum[c] = sample[c].mul_add(weight, sum[c]);
                }
              }
              *out = sum.map(|v| (v.min(sum[3]) * 255.).round_ties_even() as u8);
            }
          }
          return None;
        }
        Primitive::ComponentTransfer(t) => {
          use filtra::types::TransferFunction::*;
          let tables = [&t.red, &t.green, &t.blue, &t.alpha].map(|func| {
            std::array::from_fn::<_, 256, _>(|i| {
              let x = i as f64 / 255.;
              match func {
                Linear { slope, intercept } => (slope * i as f32 + intercept * 255.) as u8,
                Gamma {
                  amplitude,
                  exponent,
                  offset,
                } => {
                  (255.
                    * (f64::from(*amplitude) * x.powf(f64::from(*exponent)) + f64::from(*offset)))
                    as u8
                }
                Table(v) if !v.is_empty() => {
                  let p = x * (v.len() - 1) as f64;
                  let k = p.floor() as usize;
                  let a = f64::from(v[k]);
                  let b = f64::from(v[(k + 1).min(v.len() - 1)]);
                  ((a + p.fract() * (b - a)) * 255.) as u8
                }
                Discrete(v) if !v.is_empty() => {
                  (v[((x * v.len() as f64) as usize).min(v.len() - 1)] * 255.) as u8
                }
                _ => i as u8,
              }
            })
          });
          let encode: [f32; 256] = std::array::from_fn(|i| {
            if linear {
              color::srgb(i as f32 / 255.)
            } else {
              i as f32 / 255.
            }
          });
          for p in pixels {
            let alpha = tables[3][p[3] as usize];
            let div = f32::from(p[3].max(1));
            for c in 0..3 {
              let mut value = f32::from(p[c]) / div;
              if linear {
                value = color::linear(value);
              }
              let mapped = tables[c][(value * 255.).round().min(255.) as usize];
              p[c] = (encode[mapped as usize] * f32::from(alpha)).round() as u8;
            }
            p[3] = alpha;
          }
          return None;
        }
        _ => {}
      }
    }
    if let [first, op] = nodes
      && first.inputs == [Input::SourceGraphic]
      && op.inputs == [Input::SourceGraphic, Input::Result(0)]
      && let Primitive::Offset(offset) = first.primitive
      && (offset.dx * sx).fract() == 0.
      && (offset.dy * sy).fract() == 0.
    {
      let (x, y) = ((offset.dx * sx) as isize, (offset.dy * sy) as isize);
      let (w, h) = (width as usize, height as usize);
      // Traverse against the offset so a source pixel is never overwritten before its last read.
      let mut combine = |blend: &mut dyn FnMut([u8; 4], [u8; 4]) -> [u8; 4]| {
        for i in 0..pixels.len() {
          let k = if y > 0 || y == 0 && x > 0 {
            pixels.len() - 1 - i
          } else {
            i
          };
          let u = (k % w).wrapping_sub_signed(x);
          let v = (k / w).wrapping_sub_signed(y);
          let dst = if u < w && v < h {
            pixels[v * w + u]
          } else {
            [0; 4]
          };
          pixels[k] = blend(pixels[k], dst);
        }
      };
      match op.primitive {
        Primitive::Composite(filtra::types::Composite {
          operator: CompositeOperator::Arithmetic { k1, k2, k3, k4 },
        }) if op.color_interpolation == ColorInterpolation::LinearRgb => {
          let channel =
            |a: f32, b: f32| (k1 / 255. * a * b + k2 * a + k3 * b + 255. * k4).round() as u8;
          let table = color::table(false);
          combine(&mut |src, dst| {
            let (a, b) = (f32::from(src[3]), f32::from(dst[3]));
            let alpha = channel(a, b);
            let mut result = [alpha; 4];
            for i in 0..3 {
              let f = color::linear(f32::from(src[i]) / a.max(1.)) * a;
              let g = color::linear(f32::from(dst[i]) / b.max(1.)) * b;
              result[i] = table[alpha as usize][channel(f, g).min(alpha) as usize];
            }
            result
          });
          return None;
        }
        Primitive::Blend(b)
          if op.color_interpolation == ColorInterpolation::Srgb
            && b.mode == BlendMode::Difference
            && !b.no_composite =>
        {
          combine(&mut |src, dst| {
            let (s, d) = (src.map(u32::from), dst.map(u32::from));
            std::array::from_fn(|i| {
              let min = ((s[i] * d[3]).min(d[i] * s[3]) + 127) / 255;
              (s[i] + d[i] - if i == 3 { min } else { 2 * min }) as u8
            })
          });
          return None;
        }
        _ => {}
      }
    }
  }
  // Chrome's three box passes have width one below sqrt(2/pi) device pixels.
  let sigma = |v: f32, scale: f32| {
    if v * scale < std::f32::consts::FRAC_2_PI.sqrt() {
      0.
    } else {
      v
    }
  };
  let blur = |x, y| (sigma(x, sx), sigma(y, sy));
  let mut pool = filtra::cpu::BufferPool::new(2);
  for filter in filters {
    // Keep the source pixels for nearest-neighbor sampling of a final sRGB map.
    let mut nodes = filter.nodes();
    let displacement = if let Some((last, inputs)) = nodes.split_last()
      && let Primitive::DisplacementMap(map) = &last.primitive
      && let [Input::SourceGraphic, Input::Result(i)] = last.inputs.as_slice()
      && *i + 1 == inputs.len()
      && filters.len() == 1
      && last.color_interpolation == ColorInterpolation::Srgb
      && last.subregion == Default::default()
    {
      nodes = inputs;
      Some((map, pixmap.clone()))
    } else {
      None
    };
    let mut noise = false;
    let mut adjust = displacement.is_some();
    for node in nodes {
      adjust |= match &node.primitive {
        Primitive::DiffuseLighting(_) | Primitive::SpecularLighting(_) => true,
        Primitive::Turbulence(_) => {
          noise = true;
          break;
        }
        Primitive::GaussianBlur(b) => blur(b.std_dev_x, b.std_dev_y) != (b.std_dev_x, b.std_dev_y),
        Primitive::DropShadow(s) => blur(s.std_dev_x, s.std_dev_y) != (s.std_dev_x, s.std_dev_y),
        _ => false,
      };
    }

    // Chrome samples noise half a user unit past the pixel center. Move the origin
    // and compensate absolute coordinates so the rest of the graph stays put.
    let (dx, dy) = if noise {
      (0.5 + 0.5 / sx, 0.5 + 0.5 / sy)
    } else {
      (0., 0.)
    };
    let ts = filtra::Transform::new(sx, sy, transform.tx - dx * sx, transform.ty - dy * sy);
    let pixels = filtra::cpu::PixmapMut::from_data(pixmap.data_mut(), width, height);
    if !noise && !adjust {
      run(filter, pixels, &mut pool, ts);
      continue;
    }

    let mut adjusted = Filter::new(filter.region);
    adjusted.region.x += dx;
    adjusted.region.y += dy;
    // Lights are sampled at pixel centers, even when the noise origin moves.
    let (lx, ly) = (dx - 0.5 / sx, dy - 0.5 / sy);
    let light = |source: &mut LightSource| match source {
      LightSource::Distant(_) => {}
      LightSource::Point(p) => {
        p.x += lx;
        p.y += ly;
      }
      LightSource::Spot(p) => {
        p.x += lx;
        p.y += ly;
        p.points_at_x += lx;
        p.points_at_y += ly;
      }
    };
    let encode_noise = displacement.is_none()
      && filters.len() == 1
      && noise
      && matches!(nodes,[n] if n.color_interpolation==ColorInterpolation::LinearRgb);
    for node in nodes {
      let mut primitive = node.primitive.as_ref();
      match &mut primitive {
        Primitive::GaussianBlur(b) => (b.std_dev_x, b.std_dev_y) = blur(b.std_dev_x, b.std_dev_y),
        Primitive::DropShadow(s) => (s.std_dev_x, s.std_dev_y) = blur(s.std_dev_x, s.std_dev_y),
        Primitive::DiffuseLighting(l) => light(&mut l.light_source),
        Primitive::SpecularLighting(l) => light(&mut l.light_source),
        _ => {}
      }
      let mut subregion = node.subregion;
      subregion.x = subregion.x.map(|x| x + dx);
      subregion.y = subregion.y.map(|y| y + dy);
      adjusted.push(Node {
        primitive,
        inputs: node.inputs.clone(),
        subregion,
        color_interpolation: if encode_noise {
          ColorInterpolation::Srgb
        } else {
          node.color_interpolation
        },
      });
    }
    run(&adjusted, pixels, &mut pool, ts);

    if encode_noise {
      color::convert(pixmap.data_mut().as_chunks_mut::<4>().0, false);
    }
    if let Some((map, source)) = displacement {
      let (w, h) = (width as usize, height as usize);
      let src = source.data().as_chunks::<4>().0;
      let pixels = pixmap.data_mut().as_chunks_mut::<4>().0;
      for (y, row) in pixels.chunks_exact_mut(w).enumerate() {
        for (x, p) in row.iter_mut().enumerate() {
          // Chrome selects the lower source pixel on a tie, in either direction.
          let sample = |pos: usize, channel: ColorChannel, scale: f32| {
            let alpha = if channel == ColorChannel::A {
              255
            } else {
              p[3].max(1)
            } as f32;
            let delta =
              (2. * p[channel as usize] as f32 - alpha) * (0.5 * map.scale * scale) / alpha;
            pos.wrapping_add_signed((delta - 0.5).ceil() as isize)
          };
          let u = sample(x, map.x_channel, sx);
          let v = sample(y, map.y_channel, sy);
          *p = if u < w && v < h {
            src[v * w + u]
          } else {
            [0; 4]
          };
        }
      }
    }
  }
  None
}

fn run<I: std::borrow::Borrow<usvg::Group>>(
  filter: &filtra::types::Filter<I>,
  pixels: filtra::cpu::PixmapMut<'_>,
  pool: &mut filtra::cpu::BufferPool,
  ts: filtra::Transform,
) {
  filtra::apply(filter, pixels, pool, ts, |root, region, rect, data| {
    let (width, height) = (rect.width(), rect.height());
    let Some(mut target) = tiny_skia::PixmapMut::from_bytes(data, width, height) else {
      return;
    };
    // usvg places feImage content relative to the top left of the filter subregion.
    let x = region.x * ts.sx + ts.tx - rect.x0 as f32;
    let y = region.y * ts.sy + ts.ty - rect.y0 as f32;
    let transform = tiny_skia::Transform::from_row(ts.sx, 0., 0., ts.sy, x, y);
    let bounds = tiny_skia::IntRect::from_xywh(0, 0, width, height).unwrap();
    super::render_nodes(
      root.borrow(),
      bounds,
      transform,
      &mut target,
      None,
      Default::default(),
    );
  });
}

pub fn blur(pixmap: &mut tiny_skia::Pixmap, sigma: f32) {
  if sigma >= 2. {
    box_blur::apply(sigma, pixmap);
  } else if sigma >= 0.05 {
    iir_blur::apply(f64::from(sigma), pixmap);
  }
}

#[cfg(test)]
mod tests {
  #[test]
  fn component_transfer_takes_a_color_above_its_alpha() {
    let tree = crate::render::raster::svg::svg_tree(
      r#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="1">
        <filter id="f" color-interpolation-filters="sRGB">
          <feComponentTransfer><feFuncR type="linear" slope="1"/></feComponentTransfer>
        </filter>
        <rect width="2" height="1" filter="url(#f)"/>
      </svg>"#,
      &Default::default(),
    )
    .unwrap();
    // No valid premultiplied pixels: the color is above the alpha, also at alpha 0.
    let mut pixmap = tiny_skia::Pixmap::new(2, 1).unwrap();
    pixmap
      .data_mut()
      .copy_from_slice(&[101, 0, 0, 100, 255, 255, 255, 0]);
    super::apply(tree.filters(), Default::default(), &mut pixmap);
    assert_eq!(pixmap.data(), [100, 0, 0, 100, 0, 0, 0, 0]);
  }
}
