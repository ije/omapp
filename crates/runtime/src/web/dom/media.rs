use crate::dom::{Document, Node};
use crate::render::PageState;
use crate::render::media::Placeholder;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::{
  collections::HashMap,
  rc::Rc,
  sync::{LazyLock, Mutex, PoisonError},
};

static PLACEHOLDERS: LazyLock<Mutex<HashMap<u64, Placeholder>>> = LazyLock::new(Default::default);

// `None` for a canvas over the limit. As in Chrome, it draws nothing and reads as transparent.
fn new_canvas(node: &Node) -> Result<Option<crate::render::raster::canvas::Canvas>> {
  let size = |name, default| {
    node
      .attrs
      .get(name)
      .and_then(|value| crate::render::layout::size::dimension(value, true))
      .map_or(default, |value| value as u32)
  };
  let [width, height] = [size("width", 300), size("height", 150)];
  // A canvas without pixels, like one too large, has no bitmap.
  if width.min(height) == 0 || width.max(height) > crate::render::raster::canvas::MAX_SIDE {
    return Ok(None);
  }
  let mut canvas = crate::render::raster::canvas::Canvas::new(width, height)?;
  canvas.present = node.tag == "canvas";
  Ok(Some(canvas))
}

// Added to the node of a drawable element, this draws its snapshot and not the image of the node.
const SNAPSHOT: usize = 1 << 32;

pub(super) fn decoded(doc: &mut Document, state: &mut PageState) -> Result<Value> {
  let decoded = std::mem::take(
    &mut *state
      .media
      .decoded
      .lock()
      .unwrap_or_else(PoisonError::into_inner),
  );
  let mut results = Vec::with_capacity(decoded.len());
  let sheets = std::mem::take(
    &mut *state
      .media
      .sheets
      .lock()
      .unwrap_or_else(PoisonError::into_inner),
  );
  for (id, request, text) in sheets {
    let current = state.media.decoding.get(&id) == Some(&request) && id < doc.nodes.len();
    if current {
      state.media.decoding.remove(&id);
      doc.nodes[id].stylesheet = text
        .as_deref()
        .map(|text| Rc::new(crate::css::sheet::Stylesheet::parse(text)));
      state.styles.cache.cssom.remove(&id);
      state.styles.invalidate();
      state.dirty = true;
    }
    results.push(json!([request, current && text.is_some()]));
  }
  for (id, request, result) in decoded {
    if state.media.decoding.get(&id) != Some(&request) {
      results.push(json!([request, null]));
      continue;
    }
    state.media.decoding.remove(&id);
    state.media.wants.remove(&id);
    let density = state.media.densities.get(&id).copied().unwrap_or(1.);
    state.dirty |= result.is_ok();
    if result.is_ok() {
      state.layout.relayout(id);
    }
    results.push(json!([
      request,
      match result {
        Ok(Ok((image, natural, frames, file, key, pixels))) => {
          state.media.svg_images.remove(&id);
          state.media.files.insert(id, (file, natural, key));
          state.media.fresh.push(id);
          match frames {
            Some((frames, delay)) => state.media.animations.insert(
              id,
              Rc::new(crate::render::raster::image::Animation::new(
                image.clone(),
                delay,
                frames,
              )),
            ),
            None => state.media.animations.remove(&id),
          };
          let stub = image.id;
          state
            .media
            .retired
            .extend(state.media.images.insert(id, image));
          if let Some(pixels) = pixels {
            state.media.keep_pixels(id, stub, pixels);
          }
          json!(natural)
        }
        Ok(Err((text, size))) => {
          let natural = size.map(|side| side / density);
          state.media.animations.remove(&id);
          state.media.files.remove(&id);
          state.media.retired.extend(state.media.images.remove(&id));
          state.media.svg_images.insert(id, (text.into(), natural));
          json!(size)
        }
        Err(error) => json!(error.to_string()),
      }
    ]));
  }
  Ok(json!(results))
}

pub(super) fn frames(state: &mut PageState) -> Result<Value> {
  let frames = std::mem::take(
    &mut *state
      .media
      .frames
      .lock()
      .unwrap_or_else(PoisonError::into_inner),
  );
  let mut results = Vec::with_capacity(frames.len());
  for (node, image) in frames {
    let size = image.size();
    results.push(json!([node, size.width as u32, size.height as u32]));
    let old = state.media.images.insert(node, image);
    state.media.retire(node, old);
    state.dirty = true;
  }
  Ok(json!(results))
}

pub(super) fn canvas(
  id: usize,
  args: &Value,
  doc: &mut Document,
  state: &mut PageState,
) -> Result<Value> {
  if let Some(ops) = crate::engine::payload::slice(&args[1]) {
    let ops: Vec<f64> = ops?
      .as_chunks::<8>()
      .0
      .iter()
      .map(|bytes| f64::from_ne_bytes(*bytes))
      .collect();
    let data = args
      .as_array()
      .into_iter()
      .flatten()
      .skip(3)
      .map(|value| crate::engine::payload::slice(value).context("Expected image data")?)
      .collect::<Result<Vec<_>>>()?;
    let mut canvas = match state.media.canvases.remove(&id) {
      Some(canvas) => canvas,
      None => {
        let Some(canvas) = new_canvas(&doc.nodes[id])? else {
          return Ok(Value::Null);
        };
        state.tree.note_created(canvas.pixels.data().len());
        canvas
      }
    };
    let result = canvas.draw(
      &ops,
      args[2].as_str().unwrap_or(""),
      &data,
      &|(source, size)| match source.checked_sub(SNAPSHOT) {
        Some(element) => state
          .media
          .snapshots
          .get(&element)
          .map(|(pixels, _)| crate::render::raster::canvas::Source::Shared(pixels.clone())),
        None => state.media.source_pixels(source, Some(size)),
      },
      state
        .fonts
        .system
        .as_deref()
        .map(|system| (system, &state.fonts.aliases)),
      Some(&*doc),
    );
    state.media.canvases.insert(id, canvas);
    let Some(old) = result? else {
      // A batch that changed no pixel, or offscreen drawing, needs no page frame.
      return Ok(Value::Null);
    };
    state.media.retire(id, Some(old));
  } else {
    state.media.retired.extend(
      state
        .media
        .canvases
        .remove(&id)
        .filter(|canvas| canvas.present)
        .map(|canvas| canvas.image),
    );
    state.media.retired.extend(state.media.images.remove(&id));
    state.media.sources.get_mut().remove(&id);
  }
  // Offscreen drawing changes nothing on the page, so it must not cost page frames.
  state.dirty |= doc.nodes[id].tag == "canvas";
  Ok(Value::Null)
}

pub(super) fn canvas_url(
  id: usize,
  args: &Value,
  doc: &mut Document,
  state: &mut PageState,
) -> Result<Value> {
  use base64::Engine as _;
  let base64 = base64::engine::general_purpose::STANDARD;
  let quality = args[3].as_f64().filter(|q| (0. ..=1.).contains(q));
  let (mime, quality) = (args[2].as_str().unwrap_or(""), quality.unwrap_or(0.92));
  let (bytes, mime) = match state.media.source_pixels(id, None) {
    Some(pixels) => crate::render::raster::image::encode(&pixels, mime, quality)?,
    None => match new_canvas(&doc.nodes[id])? {
      Some(canvas) => crate::render::raster::image::encode(&canvas.pixels, mime, quality)?,
      None => return Ok(Value::Null),
    },
  };
  Ok(if args[1] == true {
    json!([crate::engine::payload::write(bytes), mime])
  } else {
    json!(format!("data:{mime};base64,{}", base64.encode(bytes)))
  })
}

pub(super) fn canvas_pixels(
  id: usize,
  args: &Value,
  doc: &mut Document,
  state: &mut PageState,
) -> Result<Value> {
  let x = args[1].as_i64().unwrap_or(0);
  let y = args[2].as_i64().unwrap_or(0);
  let width = args[3].as_u64().context("Expected width")? as usize;
  let height = args[4].as_u64().context("Expected height")? as usize;
  let max = crate::render::raster::canvas::MAX_SIDE as usize;
  ensure!(
    width > 0 && height > 0 && width <= max && height <= max,
    "Invalid pixel region"
  );
  let mut bytes = vec![0u8; width * height * 4];
  let pixels = match state.media.source_pixels(id, None) {
    Some(pixels) => pixels,
    None => match new_canvas(&doc.nodes[id])? {
      Some(canvas) => crate::render::raster::canvas::Source::Shared(Rc::new(canvas.pixels)),
      None => return Ok(crate::engine::payload::write(bytes)),
    },
  };
  let (w, h) = (i64::from(pixels.width()), i64::from(pixels.height()));
  let [left, right] = [x, x.saturating_add(width as i64)].map(|edge| edge.clamp(0, w));
  for sy in (y.max(0)..y.saturating_add(height as i64).min(h)).filter(|_| left < right) {
    let from = (sy * w + left) as usize..(sy * w + right) as usize;
    let at = (((sy - y) * width as i64 + left - x) * 4) as usize;
    let out = &mut bytes[at..at + from.len() * 4];
    if args[5] == true {
      out.copy_from_slice(&pixels.data()[from.start * 4..from.end * 4]);
      continue;
    }
    for (out, pixel) in out
      .as_chunks_mut::<4>()
      .0
      .iter_mut()
      .zip(&pixels.pixels()[from])
    {
      let color = pixel.demultiply();
      *out = [color.red(), color.green(), color.blue(), color.alpha()];
    }
  }
  Ok(crate::engine::payload::write(bytes))
}

pub(super) fn canvas_take(
  id: usize,
  args: &Value,
  doc: &mut Document,
  state: &mut PageState,
) -> Result<Value> {
  let to = args[1].as_u64().context("Expected node id")? as usize;
  ensure!(to < doc.nodes.len(), "Invalid node id");
  let mut taken = match state.media.canvases.get_mut(&id) {
    Some(canvas) => canvas.take()?,
    None => {
      let mut taken = new_canvas(&doc.nodes[id])?.context("The canvas is too large")?;
      if let Some(pixels) = state.media.source_pixels(id, None) {
        taken.pixels = (*pixels).clone();
      }
      taken
    }
  };
  taken.present = doc.nodes[to].tag == "canvas";
  if taken.present {
    taken.image = crate::render::raster::render_image(&taken.pixels, Vec::new());
  }
  state.tree.note_created(taken.pixels.data().len());
  state.dirty |= taken.present;
  let old = state.media.canvases.insert(to, taken);
  state
    .media
    .retire(to, old.filter(|old| old.present).map(|old| old.image));
  Ok(Value::Null)
}

pub(super) fn canvas_adopt(
  id: usize,
  args: &Value,
  doc: &mut Document,
  state: &mut PageState,
) -> Result<Value> {
  let mut canvas = new_canvas(&doc.nodes[id])?.context("The canvas is too large")?;
  canvas.pixels = tiny_skia::Pixmap::from_vec(
    crate::web::bytes(&args[1])?,
    tiny_skia::IntSize::from_wh(canvas.pixels.width(), canvas.pixels.height())
      .context("Invalid canvas size")?,
  )
  .context("Invalid canvas pixels")?;
  state.tree.note_created(canvas.pixels.data().len());
  state.media.canvases.insert(id, canvas);
  Ok(Value::Null)
}

// The size of the last drawing of a drawable element in CSS pixels. With a node, that canvas gets a copy.
pub(super) fn snapshot(id: usize, args: &Value, state: &mut PageState) -> Result<Value> {
  let Some((pixels, scale)) = state.media.snapshots.get(&id).cloned() else {
    return Ok(Value::Null);
  };
  if let Some(to) = args[1].as_u64() {
    let mut canvas = crate::render::raster::canvas::Canvas::new(pixels.width(), pixels.height())?;
    canvas.pixels = (*pixels).clone();
    state.tree.note_created(canvas.pixels.data().len());
    state.media.canvases.insert(to as usize, canvas);
  }
  Ok(json!([
    pixels.width() as f32 / scale,
    pixels.height() as f32 / scale,
    pixels.width(),
    pixels.height()
  ]))
}

// Where a canvas drew a drawable element: `get`, `clear`, or `set` with a matrix and a clip, each of
// which stays as it is when null.
pub(super) fn drawn(id: usize, args: &Value, state: &mut PageState) -> Result<Value> {
  let floats = |value: &Value| {
    let list = value.as_array()?.iter().map(|v| Some(v.as_f64()? as f32));
    list.collect::<Option<Vec<f32>>>()
  };
  match args[1].as_str() {
    Some("get") => Ok(json!(
      state.geometry.drawn.get(&id).map(|drawn| drawn.matrix)
    )),
    Some("clear") => {
      state.dirty |= state.geometry.drawn.remove(&id).is_some();
      Ok(Value::Null)
    }
    _ => {
      let matrix = floats(&args[2]).and_then(|list| <[f32; 16]>::try_from(list).ok());
      let clip = floats(&args[3]).and_then(|list| <[f32; 4]>::try_from(list).ok());
      // The boxes take the pointer at their new place after the next frame.
      state.dirty |= state.geometry.draw(id, matrix, clip, args[4] == true);
      Ok(Value::Null)
    }
  }
}

pub(super) fn canvas_link(id: usize, state: &mut PageState) -> Result<Value> {
  static NEXT: AtomicU64 = AtomicU64::new(0);
  let token = NEXT.fetch_add(1, Ordering::Relaxed);
  let placeholder = state
    .media
    .placeholders
    .remove(&id)
    .unwrap_or_else(|| Placeholder {
      frames: state.media.frames.clone(),
      node: id,
      wake: crate::engine::Waker::current(),
    });
  PLACEHOLDERS
    .lock()
    .unwrap_or_else(PoisonError::into_inner)
    .insert(token, placeholder);
  Ok(json!(token))
}

pub(super) fn canvas_bind(id: usize, args: &Value, state: &mut PageState) -> Result<Value> {
  let token = args[1].as_u64().context("Expected a token")?;
  let placeholder = PLACEHOLDERS
    .lock()
    .unwrap_or_else(PoisonError::into_inner)
    .remove(&token)
    .context("The canvas was already transferred")?;
  state.media.placeholders.insert(id, placeholder);
  Ok(Value::Null)
}

pub(super) fn image(
  id: usize,
  args: &Value,
  doc: &Document,
  state: &mut PageState,
) -> Result<Value> {
  let bytes = crate::web::bytes(&args[1])?;
  ensure!(bytes.len() <= 64 * 1024 * 1024, "Image is too large");
  state.media.set_density(id, &args[2]);
  let key = args[3]
    .as_str()
    .filter(|key| !key.is_empty())
    .map(Into::into);
  let file = crate::render::media::File::Bytes(bytes.into());
  let canvas = !state.tree.reaches(doc, id, 0);
  Ok(state.media.load_image(id, key, file, canvas))
}

pub(super) fn canvas_font(args: &Value) -> Result<Value> {
  Ok(json!(crate::render::raster::canvas::text::font(
    args[1].as_str().unwrap_or("")
  )))
}

// As a canvas serializes a color: `#rrggbb`, or `rgba()` with the shortest alpha that rounds back.
pub(super) fn canvas_color(args: &Value) -> Result<Value> {
  Ok(
    match crate::css::value::color::color(args[1].as_str().unwrap_or("")) {
      Some((rgb, 255)) => json!(format!("#{:06x}", rgb & 0xff_ffff)),
      Some((rgb, alpha)) => {
        let [_, r, g, b] = rgb.to_be_bytes();
        let value = (1..=3)
          .map(|digits| format!("{:.*}", digits, f64::from(alpha) / 255.))
          .find(|text| {
            text
              .parse::<f64>()
              .is_ok_and(|v| (v * 255.).round() as u8 == alpha)
          })
          .unwrap_or_else(|| format!("{:.3}", f64::from(alpha) / 255.));
        let value = value.trim_end_matches('0').trim_end_matches('.');
        json!(format!("rgba({r}, {g}, {b}, {value})"))
      }
      None => Value::Null,
    },
  )
}

// The geometry of an SVG shape as path data: its length, the point at a length, and whether a point is in its fill
// or stroke. A point on an edge is inside, as in Chrome.
pub(super) fn svg_path(args: &Value) -> Result<Value> {
  use kurbo::{ParamCurve, ParamCurveArclen, ParamCurveNearest, Shape};
  const ACCURACY: f64 = 1e-4;
  let path =
    kurbo::BezPath::from_svg(args[0].as_str().context("Expected path data")?).unwrap_or_default();
  let number = |index: usize| args[index].as_f64().unwrap_or(0.);
  let point = kurbo::Point::new(number(2), number(3));
  let touches = |path: &kurbo::BezPath| {
    path
      .segments()
      .any(|segment| segment.nearest(point, ACCURACY).distance_sq < 1e-9)
  };
  match args[1].as_str() {
    Some("length") => Ok(json!(path.perimeter(ACCURACY))),
    Some("point") => {
      let Some(start) = path
        .elements()
        .first()
        .and_then(|element| element.end_point())
      else {
        return Ok(Value::Null);
      };
      let mut left = number(2).max(0.);
      let mut at = start;
      for segment in path.segments() {
        let length = segment.arclen(ACCURACY);
        at = segment.end();
        if left <= length {
          at = segment.eval(segment.inv_arclen(left, ACCURACY));
          break;
        }
        left -= length;
      }
      Ok(json!([at.x, at.y]))
    }
    Some("fill") => {
      let winding = path.winding(point);
      Ok(json!(
        touches(&path)
          || if args[4] == true {
            winding % 2 != 0
          } else {
            winding != 0
          }
      ))
    }
    Some("stroke") => {
      let width = number(4);
      if width <= 0. {
        return Ok(json!(false));
      }
      let caps = match args[5].as_str() {
        Some("round") => kurbo::Cap::Round,
        Some("square") => kurbo::Cap::Square,
        _ => kurbo::Cap::Butt,
      };
      let join = match args[6].as_str() {
        Some("round") => kurbo::Join::Round,
        Some("bevel") => kurbo::Join::Bevel,
        _ => kurbo::Join::Miter,
      };
      let style = kurbo::Stroke::new(width)
        .with_caps(caps)
        .with_join(join)
        .with_miter_limit(args[7].as_f64().unwrap_or(4.));
      let outline = kurbo::stroke(path, &style, &kurbo::StrokeOpts::default(), ACCURACY);
      Ok(json!(outline.winding(point) != 0 || touches(&outline)))
    }
    _ => anyhow::bail!("Unsupported path query"),
  }
}

pub(super) fn svg_box(id: usize, doc: &mut Document, state: &mut PageState) -> Result<Value> {
  let boxes = std::iter::successors(Some(id), |&node| doc.nodes[node].parent)
    .find_map(|node| state.rasters.svg_boxes(node).map(|boxes| (node, boxes)));
  Ok(json!(
    boxes
      .and_then(|(root, (_, _, _, boxes, content, ..))| if root == id {
        Some(*content)
      } else {
        boxes
          .iter()
          .find(|(node, ..)| *node == id)
          .map(|(.., object)| *object)
      })
      .unwrap_or_default()
  ))
}

pub(super) fn measure_text(args: &Value, state: &mut PageState) -> Result<Value> {
  let system = state
    .fonts
    .system
    .as_ref()
    .context("Text measurement requires a displayed window")?;
  let (line, [ascent, descent, em_ascent, em_descent]) = crate::render::raster::canvas::text::line(
    system,
    &state.fonts.aliases,
    args[2].as_str().unwrap_or("10px sans-serif"),
    args[1].as_str().context("Expected text")?,
    [
      args[3].as_f64().unwrap_or(0.) as f32,
      args[4].as_f64().unwrap_or(0.) as f32,
    ],
    args[5] == true,
  );
  let [left, right, top, bottom] = crate::render::raster::canvas::text::ink(system, &line);
  Ok(json!([
    f32::from(line.width),
    left,
    right,
    top,
    bottom,
    ascent,
    descent,
    em_ascent,
    em_descent
  ]))
}

pub(super) fn canvas_query(id: usize, args: &Value, state: &mut PageState) -> Result<Value> {
  let Some(canvas) = state.media.canvases.get(&id) else {
    return Ok(json!(if args[1].is_number() {
      json!(false)
    } else {
      json!([1, 0, 0, 1, 0, 0])
    }));
  };
  Ok(match args[1].as_f64() {
    Some(x) => json!(canvas.hit(
      x as f32,
      args[2].as_f64().unwrap_or(0.) as f32,
      args[3].as_bool().unwrap_or(false),
      args[4].as_bool().unwrap_or(false),
      args[5].as_u64(),
    )),
    None => json!(canvas.transform()),
  })
}
