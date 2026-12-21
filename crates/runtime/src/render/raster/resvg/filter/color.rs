// Evaluate the shader's power curve in single precision. The log2 and exp2
// approximations follow Paul Mineiro's fastapprox, as used in SkRasterPipeline.
pub(super) fn pow(x: f32, exponent: f32) -> f32 {
  if x <= 0. {
    return 0.;
  }
  if x == 1. {
    return 1.;
  }
  let bits = x.to_bits();
  let m = f32::from_bits((bits & 0x7fffff) | 0x3f000000);
  let log = (-1.498_030_3_f32).mul_add(m, bits as f32 / 8388608. - 124.225_52)
    - 1.725_88 / (0.352_088_72 + m);
  let p = exponent * log;
  let f = p - p.floor();
  let bits = (-1.490_129_1_f32).mul_add(f, p + 121.274_055) + 27.728_024 / (4.842_525_5 - f);
  f32::from_bits((bits * 8388608.).round() as u32)
}

pub fn linear(x: f32) -> f32 {
  if x <= 0.04045 {
    x / 12.92
  } else {
    pow((x + 0.055) / 1.055, 2.4)
  }
}

pub fn srgb(x: f32) -> f32 {
  if x <= 0.0031308 {
    x * 12.92
  } else {
    // Normalize the inverse transfer curve so white maps to exactly 1.
    let a = pow(1. / 1.055, -2.4);
    pow(a * x, 1. / 2.4) + (1. - pow(a, 1. / 2.4))
  }
}

#[inline(always)]
pub fn srgb_pixel(sample: [f32; 4]) -> [f32; 4] {
  use fearless_simd::{Level, dispatch, f32x4, prelude::*, u32x4};
  // Evaluate the same transfer curve for all color channels together.
  dispatch!(Level::baseline(), simd => {
    let c = f32x4::simd_from(simd, sample) * (1. / sample[3]);
    let k = pow(1. / 1.055, -2.4);
    let x = c * k;
    let bits: u32x4<_> = x.bitcast();
    let m: f32x4<_> = ((bits & 0x7fffff) | 0x3f000000).bitcast();
    let e = f32x4::from_fn(simd, |j| bits[j] as f32) * (1. / 8388608.) - 124.225_52;
    let log = m.mul_add(-1.498_030_3, e) - f32x4::splat(simd, 1.725_88) / (m + 0.352_088_72);
    let p = log * (1. / 2.4);
    let f = p - p.floor();
    let bits = f.mul_add(-1.490_129_1, p + 121.274_055)
      + f32x4::splat(simd, 27.728_024) / (f32x4::splat(simd, 4.842_525_5) - f);
    let power: f32x4<_> = u32x4::truncate_from(bits * 8388608.).bitcast();
    let value = x.simd_eq(1.).select(f32x4::splat(simd, 1.), power);
    c.simd_le(0.0031308).select(c * 12.92, value + (1. - pow(k, 1. / 2.4))).into()
  })
}

// Maximum normalized channel error allowed for sRGB -> linear RGB -> sRGB.
pub const ROUND_TRIP_ERROR: f32 = 1. / 8192.;

pub fn table(to_linear: bool) -> &'static [[u8; 256]] {
  use std::sync::OnceLock;
  static LINEAR: OnceLock<Vec<[u8; 256]>> = OnceLock::new();
  static SRGB: OnceLock<Vec<[u8; 256]>> = OnceLock::new();
  let table = if to_linear { &LINEAR } else { &SRGB };
  table.get_or_init(|| {
    let mut rows = vec![[0; 256]; 256];
    for (a, row) in rows.iter_mut().enumerate().skip(1) {
      for (v, entry) in row[..=a].iter_mut().enumerate() {
        let c = v as f32 / a as f32;
        // Use the rounded transfer coefficients for bitmap conversion.
        let x = if !to_linear {
          srgb(c)
        } else if c <= 0.04045 {
          c / 12.92
        } else {
          pow(
            c.mul_add((1. / 1.055_f64) as f32, (0.055 / 1.055_f64) as f32),
            2.4,
          )
        };
        *entry = (x * a as f32).round() as u8;
      }
    }
    rows
  })
}

pub fn convert(pixels: &mut [[u8; 4]], to_linear: bool) {
  let lut = table(to_linear);
  for p in pixels {
    let t = &lut[p[3] as usize];
    for c in &mut p[..3] {
      *c = t[*c as usize];
    }
  }
}

#[test]
fn linear_bitmap_rounds_premultiplied_channels() {
  assert_eq!(table(true)[98][96], 94);
}

#[test]
fn linear_rgb_round_trip_error_is_bounded() {
  // Both curves are linear below 0.04. Check every f32 from there through 1.
  for bits in 0.04f32.to_bits()..=1f32.to_bits() {
    let x = f32::from_bits(bits);
    assert!((srgb(linear(x)) - x).abs() < ROUND_TRIP_ERROR, "{x}");
  }
}
