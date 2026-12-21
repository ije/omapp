use filtra::types::{
  ColorInterpolation, DropShadow, EdgeMode, Input, Node, Primitive, TransferFunction,
};

// Both feDropShadow and its equivalent SourceAlpha chain only need to blur one channel.
pub(super) fn shadow(
  nodes: &[Node<usvg::Group>],
  pixels: &mut [[u8; 4]],
  w: usize,
  sx: f32,
  sy: f32,
) -> Option<()> {
  use super::color;
  let (s, slope, space) = match nodes {
    [n]
      if let Primitive::DropShadow(s) = n.primitive
        && n.inputs == [Input::SourceGraphic] =>
    {
      (s, None, n.color_interpolation)
    }
    [first, steps @ .., last]
      if let Primitive::GaussianBlur(b) = first.primitive
        && b.edge_mode == EdgeMode::None
        && first.inputs == [Input::SourceAlpha]
        && matches!(last.primitive, Primitive::Merge(_))
        && last.inputs == [Input::Result(steps.len()), Input::SourceGraphic] =>
    {
      let (mut offset, mut slope) = (None, None);
      for (i, n) in steps.iter().enumerate() {
        if n.inputs != [Input::Result(i)] {
          return None;
        }
        match &n.primitive {
          Primitive::Offset(o) if offset.is_none() => offset = Some(o),
          Primitive::ComponentTransfer(t)
            if slope.is_none()
              && t.red == TransferFunction::Identity
              && t.green == TransferFunction::Identity
              && t.blue == TransferFunction::Identity
              && let TransferFunction::Linear {
                slope: k,
                intercept: 0.,
              } = t.alpha
              && (0.0..=1.).contains(&k) =>
          {
            slope = Some(k)
          }
          _ => return None,
        }
      }
      let (dx, dy) = offset.map_or((0., 0.), |o| (o.dx, o.dy));
      (
        DropShadow {
          std_dev_x: b.std_dev_x,
          std_dev_y: b.std_dev_y,
          dx,
          dy,
          ..Default::default()
        },
        slope,
        last.color_interpolation,
      )
    }
    _ => return None,
  };
  if s.std_dev_x * sx > 135.
    || s.std_dev_y * sy > 135.
    || (s.dx * sx).fract() != 0.
    || (s.dy * sy).fract() != 0.
  {
    return None;
  }
  let h = pixels.len() / w;
  let linear = space == ColorInterpolation::LinearRgb;
  let mut alpha: Vec<_> = pixels.iter().map(|p| [p[3]]).collect();

  blur(
    &mut alpha,
    w,
    s.std_dev_x * sx,
    s.std_dev_y * sy,
    |[a]| u32::from(a),
    |sum, bias, factor| [((u64::from(sum + bias) * u64::from(factor)) >> 32) as u8],
  );
  let (dx, dy) = ((s.dx * sx) as isize, (s.dy * sy) as isize);
  let flood = s.color.with_opacity(s.opacity);
  let tint = [flood.r, flood.g, flood.b, 1.].map(|x| {
    let c = if linear { color::linear(x) } else { x };
    (c * flood.a * 255.).round() as u32
  });
  let lut = linear.then(|| color::table(false));
  for (y, row) in pixels.chunks_exact_mut(w).enumerate() {
    let v = y.wrapping_sub_signed(dy);
    for (x, p) in row.iter_mut().enumerate() {
      let u = x.wrapping_sub_signed(dx);
      let a = if u < w && v < h {
        u32::from(alpha[v * w + u][0])
      } else {
        0
      };
      // feComponentTransfer truncates the alpha, flood opacity rounds.
      let shadow = if let Some(slope) = slope {
        [0, 0, 0, (slope * a as f32) as u32]
      } else {
        tint.map(|c| (c * a + 127) / 255)
      };
      let src_a = u32::from(p[3]);
      let inv = 255 - src_a;
      let out = src_a + (shadow[3] * inv + 127) / 255;
      if let Some(table) = lut {
        for c in 0..3 {
          let src = color::linear(f32::from(p[c]) / src_a.max(1) as f32) * src_a as f32;
          let value = (src + shadow[c] as f32 * inv as f32 / 255.).round() as usize;
          p[c] = table[out as usize][value];
        }
      } else {
        for c in 0..3 {
          p[c] += ((shadow[c] * inv + 127) / 255) as u8;
        }
      }
      p[3] = out as u8;
    }
  }
  Some(())
}

pub(super) fn apply(pixels: &mut [[u8; 4]], w: usize, sx: f32, sy: f32) {
  use fearless_simd::{Level, dispatch, prelude::*, u32x4};
  dispatch!(Level::baseline(), simd => blur(
    pixels,
    w,
    sx,
    sy,
    |p| u32x4::simd_from(simd, p.map(u32::from)),
    |sum, bias, factor| {
      let (lo, hi) = (sum + bias).widening_mul(factor);
      let channels: [u32; 4] = (lo >> 32).narrow(hi >> 32).into();
      channels.map(|v| v as u8)
    },
  ));
}

// Box widths and the radius of the combined kernel.
pub(in super::super) fn kernel(sigma: f32) -> (usize, usize, usize) {
  let d = (sigma * (3. * std::f32::consts::TAU.sqrt() / 4.)).round() as usize;
  if d < 2 {
    return (1, 1, 0);
  }
  let last = d + 1 - d % 2;
  (d, last, (2 * d + last - 3) / 2)
}

// Three box filters per axis, keeping the running sums unrounded between boxes.
// The even case uses a wider third box to center the kernel on a pixel.
fn blur<const N: usize, T: Copy + std::ops::AddAssign + std::ops::SubAssign>(
  pixels: &mut [[u8; N]],
  w: usize,
  sx: f32,
  sy: f32,
  widen: impl Fn([u8; N]) -> T,
  round: impl Fn(T, u32, u32) -> [u8; N],
) {
  let zero = widen([0; N]);
  let h = pixels.len() / w;
  let mut ring = Vec::new();
  for (sigma, len, lines, stride, step) in [(sx, w, h, w, 1), (sy, h, w, 1, w)] {
    // 254 is the largest window whose three sums fit in u32.
    debug_assert!(sigma <= 135.);
    let (d, last, radius) = kernel(sigma);
    if radius == 0 {
      continue;
    }
    let area = (d * d * last) as u32;
    // Quantize the reciprocal once and round only at the end of the axis.
    let factor = (((1u64 << 32) + u64::from(area / 2)) / u64::from(area)) as u32;
    let bias = area.div_ceil(2);
    ring.resize(last - 1, [zero; 3]);
    for line in 0..lines {
      let at = |pos: usize| line * stride + pos * step;
      // Keep the entire blur halo, but skip zero input at both ends.
      let mut active = (0..len).filter(|&pos| pixels[at(pos)] != [0; N]);
      let Some(start) = active.next() else {
        continue;
      };
      let end = active.next_back().unwrap_or(start) + 1;
      ring.fill([zero; 3]);
      let mut sums = [zero; 3];
      let (mut i, mut j) = (0, 0);
      for pos in start..(end + radius).min(len) + radius {
        let input = if pos < end {
          widen(pixels[at(pos)])
        } else {
          zero
        };
        sums[0] += input;
        sums[1] += sums[0];
        sums[2] += sums[1];
        if pos >= radius {
          pixels[at(pos - radius)] = round(sums[2], bias, factor);
        }
        sums[2] -= std::mem::replace(&mut ring[j][2], sums[1]);
        sums[1] -= std::mem::replace(&mut ring[i][1], sums[0]);
        sums[0] -= std::mem::replace(&mut ring[i][0], input);
        i = if i + 1 == d - 1 { 0 } else { i + 1 };
        j = if j + 1 == last - 1 { 0 } else { j + 1 };
      }
    }
  }
}

#[test]
fn sparse_blur_keeps_both_ends_of_the_kernel() {
  let mut pixels = [[0; 4]; 15];
  pixels[7] = [80, 160, 0, 240];
  apply(&mut pixels, 1, 0., 2.);
  let weights = [0, 0, 1, 3, 6, 10, 13, 14, 13, 10, 6, 3, 1, 0, 0];
  assert_eq!(pixels, weights.map(|v| [v, v * 2, 0, v * 3]));
}
