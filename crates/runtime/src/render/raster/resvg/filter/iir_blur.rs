// Copyright 2020 the Resvg Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Based on http://www.getreuer.info/home/gaussianiir
// Licensed under 'Simplified BSD License'.

const STEPS: usize = 4;

pub fn apply(sigma: f64, src: &mut tiny_skia::Pixmap) {
  let (width, height) = (src.width() as usize, src.height() as usize);
  let mut buf = vec![0.; width * height];
  let data = src.data_mut();
  let lambda = sigma * sigma / (2. * STEPS as f64);
  let dnu = (1. + 2. * lambda - (1. + 4. * lambda).sqrt()) / (2. * lambda);
  let post_scale = ((dnu * dnu).sqrt() / (lambda * lambda).sqrt()).powi(2 * STEPS as i32);

  for channel in 0..4 {
    for (v, pixel) in buf.iter_mut().zip(data.as_chunks::<4>().0) {
      *v = pixel[channel] as f64 / 255.;
    }

    // Process four independent rows together, with vertical passes in memory order.
    for rows in buf.chunks_mut(width * 4) {
      let n = rows.len() / width;
      for _ in 0..STEPS {
        for x in 1..width {
          for row in 0..n {
            rows[row * width + x] += dnu * rows[row * width + x - 1];
          }
        }
        for x in (1..width).rev() {
          for row in 0..n {
            rows[row * width + x - 1] += dnu * rows[row * width + x];
          }
        }
      }
    }

    for _ in 0..STEPS {
      for y in 1..height {
        let (done, rest) = buf.split_at_mut(y * width);
        for (out, prev) in rest[..width].iter_mut().zip(&done[(y - 1) * width..]) {
          *out += dnu * prev;
        }
      }
      for y in (1..height).rev() {
        let (rest, done) = buf.split_at_mut(y * width);
        for (out, next) in rest[(y - 1) * width..].iter_mut().zip(&done[..width]) {
          *out += dnu * next;
        }
      }
    }

    for (pixel, &v) in data.as_chunks_mut::<4>().0.iter_mut().zip(&buf) {
      pixel[channel] = (v * post_scale * 255.) as u8;
    }
  }
}
