use super::color::pow;

pub(super) fn apply(
  pixels: &mut [[u8; 4]],
  w: usize,
  transform: tiny_skia::Transform,
  node: &filtra::types::Primitive<usvg::Group>,
) {
  use filtra::types::{LightSource, Primitive};
  let (light, color, scale, gain, specular) = match node {
    Primitive::DiffuseLighting(l) => (
      l.light_source,
      l.lighting_color,
      l.surface_scale,
      l.diffuse_constant,
      None,
    ),
    Primitive::SpecularLighting(l) => (
      l.light_source,
      l.lighting_color,
      l.surface_scale,
      l.specular_constant,
      Some(l.specular_exponent),
    ),
    _ => unreachable!(),
  };
  let normalize = |[x, y, z]: [f32; 3]| {
    let inv = 1. / (x * x + y * y + z * z).sqrt().max(f32::MIN_POSITIVE);
    [x * inv, y * inv, z * inv]
  };
  let spot = if let LightSource::Spot(l) = light {
    let axis = normalize([
      l.x - l.points_at_x,
      l.y - l.points_at_y,
      l.z - l.points_at_z,
    ]);
    Some((
      axis,
      l.limiting_cone_angle.unwrap_or(90.).to_radians().cos(),
      l.specular_exponent,
    ))
  } else {
    None
  };
  let h = pixels.len() / w;
  let heights: Vec<_> = pixels.iter().map(|p| p[3]).collect();
  let (sx, sy) = (transform.sx, transform.sy);
  for (y, row) in pixels.chunks_exact_mut(w).enumerate() {
    let top = y.saturating_sub(1);
    let bottom = (y + 1).min(h - 1);
    for (x, out) in row.iter_mut().enumerate() {
      let left = x.saturating_sub(1);
      let right = (x + 1).min(w - 1);
      let z = |i: usize, j: usize| f32::from(heights[j * w + i]) * (scale / 255.);
      let dx = |j| z(left, j) - z(right, j);
      let dy = |i| z(i, top) - z(i, bottom);
      // Use one-sided Sobel differences at the filter boundary.
      let span_x = (right - left) as f32;
      let span_y = (bottom - top) as f32;
      let nx = 2. * sx * (dx(top) + span_y * dx(y) + dx(bottom)) / (span_x.max(1.) * (2. + span_y));
      let ny = 2. * sy * (dy(left) + span_x * dy(x) + dy(right)) / (span_y.max(1.) * (2. + span_x));
      let normal = normalize([nx, ny, 1.]);
      let px = (x as f32 + 0.5 - transform.tx) / sx;
      let py = (y as f32 + 0.5 - transform.ty) / sy;
      let mut dir = match light {
        LightSource::Point(p) => normalize([p.x - px, p.y - py, p.z - z(x, y)]),
        LightSource::Spot(p) => normalize([p.x - px, p.y - py, p.z - z(x, y)]),
        LightSource::Distant(p) => {
          let (a, b) = p.azimuth.to_radians().sin_cos();
          let (c, d) = p.elevation.to_radians().sin_cos();
          [d * b, d * a, c]
        }
      };
      // Keep the dot products in double precision through the specular divide.
      let dot = |v: [f32; 3], u: [f32; 3]| {
        let [a, b, c] = v.map(f64::from);
        let [x, y, z] = u.map(f64::from);
        a * x + b * y + c * z
      };
      let mut intensity = gain;
      if let Some((axis, limit, k)) = spot {
        let cos = dot(dir, axis) as f32;
        intensity *= pow(cos.min(1.), k) * ((cos - limit) / 0.016).clamp(0., 1.);
      }
      intensity *= if let Some(k) = specular {
        dir[2] += 1.;
        let cos = dot(normal, dir) / dot(dir, dir).sqrt().max(f64::MIN_POSITIVE);
        pow((cos as f32).min(1.), k)
      } else {
        dot(normal, dir).max(0.) as f32
      };
      let [r, g, b] = [color.r, color.g, color.b].map(|v| (v * intensity * 255.).round() as u8);
      *out = [
        r,
        g,
        b,
        if specular.is_some() {
          r.max(g).max(b)
        } else {
          255
        },
      ];
    }
  }
}
