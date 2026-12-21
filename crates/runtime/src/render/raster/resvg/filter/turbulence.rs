// Copyright 2020 the Resvg Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use filtra::types::{Turbulence, TurbulenceType};

pub(super) fn apply(t: &Turbulence, pixels: &mut [[u8; 4]], width: u32, ts: tiny_skia::Transform) {
  let (sx, sy) = (ts.sx, ts.sy);
  let height = (pixels.len() / width as usize) as u32;
  // The SVG 1.1 permutation and gradients. Skia stores each signed
  // gradient component in a normalized 16-bit texture before sampling.
  let mut seed = t.seed as i64;
  seed = if seed <= 0 {
    1 - seed % 2147483646
  } else {
    seed.min(2147483646)
  };
  let mut next = || {
    seed = seed * 16807 % 2147483647;
    seed
  };
  let mut lattice = [[[0f32; 2]; 4]; 256];
  for c in 0..4 {
    for entry in &mut lattice {
      let [x, y] = [(); 2].map(|_| (next() % 512 - 256) as f32);
      let inv = (x * x + y * y).sqrt().max(1.).recip();
      entry[c] = [x, y].map(|v| ((v * inv + 1.) * 32767.5).round().mul_add(2. / 65535., -1.));
    }
  }
  let mut perm: [usize; 256] = std::array::from_fn(|i| i);
  for i in (1..256).rev() {
    perm.swap(i, next() as usize & 255);
  }
  let fractal = t.kind == TurbulenceType::FractalNoise;
  let axes = [
    (t.base_frequency_x, width, sx),
    (t.base_frequency_y, height, sy),
  ];
  let [[fx, wx], [fy, wy]] = axes.map(|(mut f, len, scale)| {
    if !t.stitch_tiles || f <= 0. {
      // Match the incremental decimal rounding of SVG base frequencies.
      if let Some((_, digits)) = f.to_string().split_once('.') {
        let mut place = 1f32;
        f = digits.bytes().fold(f.trunc(), |v, d| {
          place *= 0.1;
          v + f32::from(d - b'0') * place
        });
      }
      return [f, f32::INFINITY];
    }
    let span = len as f32 / scale;
    let cells = span * f;
    let n = if cells / cells.floor() < cells.ceil() / cells {
      cells.floor()
    } else {
      cells.ceil()
    };
    [n / span, n]
  });
  // The coordinates of each column are the same for every scanline.
  let axis = |p: f32, n: f32| {
    let v = p - p.floor();
    let coord = [p.floor(), p.floor() + 1.].map(|q| {
      let q = if q >= n { q - n } else { q };
      q as i32 as usize & 255
    });
    (coord, v, v * v * (3. - 2. * v))
  };
  let w = width as usize;
  let octaves = t.num_octaves.clamp(0, 24) as usize;
  let columns: Vec<_> = (0..octaves)
    .map(|octave| {
      let scale = (1 << octave) as f32;
      (0..w)
        .map(|x| {
          let px = ((x as f32 + 0.5 - ts.tx) / sx + 0.5) * fx;
          let (ix, u, tx) = axis(px * scale, wx * scale);
          (ix.map(|i| perm[i]), u, tx)
        })
        .collect::<Vec<_>>()
    })
    .collect();
  let mut sums = vec![[0f32; 4]; w];
  for (y, row) in pixels.chunks_exact_mut(w).enumerate() {
    let py = ((y as f32 + 0.5 - ts.ty) / sy + 0.5) * fy;
    sums.fill([0.; 4]);
    for (octave, cols) in columns.iter().enumerate() {
      let scale = (1 << octave) as f32;
      let ([y0, y1], v, ty) = axis(py * scale, wy * scale);
      let at = |x: usize, y: usize| &lattice[perm[(x + y) & 255]];
      for (&([x0, x1], u, tx), sum) in cols.iter().zip(&mut sums) {
        let [a, b, c, d] = [at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1)];
        for i in 0..4 {
          let dot = |[x, y]: [f32; 2], a: f32, b: f32| x.mul_add(a, y * b);
          let mix = |a: f32, b: f32, t: f32| (b - a).mul_add(t, a);
          let top = mix(dot(a[i], u, v), dot(b[i], u - 1., v), tx);
          let bot = mix(dot(c[i], u, v - 1.), dot(d[i], u - 1., v - 1.), tx);
          let n = mix(top, bot, ty);
          sum[i] += (if fractal { n } else { n.abs() }) / scale;
        }
      }
    }
    for (&sum, dst) in sums.iter().zip(row) {
      let mut sum = if fractal {
        sum.map(|v| 0.5 * v + 0.5)
      } else {
        sum
      };
      let a = sum[3].clamp(0., 1.);
      for c in &mut sum[..3] {
        *c = c.clamp(0., 1.) * a;
      }
      *dst = sum.map(|v| (v * 255.).round_ties_even() as u8);
    }
  }
}
