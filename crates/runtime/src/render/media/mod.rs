pub mod gpu;
pub mod player;
pub mod terminal;

use anyhow::ensure;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::{
  collections::{HashMap, HashSet},
  rc::Rc,
  sync::{Arc, Mutex, PoisonError},
};

// The later frames of an animation, and the decoded image of a CSS file with them.
pub(crate) use crate::render::raster::image::Animated;
pub(crate) type Bitmap = (renderer::RenderImage, Animated);
// An `<img>` image: its pixels, its natural size, its animation, its file, its URL, and for an image out of the
// document, the pixels that a canvas draws.
type Loaded = (
  Arc<renderer::RenderImage>,
  [u32; 2],
  Animated,
  File,
  Option<Arc<str>>,
  Option<tiny_skia::Pixmap>,
);
// A decoded `<img>` file, or the text and size of an SVG image.
pub(crate) type Decoded = anyhow::Result<Result<Loaded, (String, [f32; 2])>>;
// The file of an `<img>`, its natural size and its URL.
pub(crate) type Image = (File, [u32; 2], Option<Arc<str>>);
// The source and natural size of an SVG `<img>`.
pub(crate) type SvgImage = (Rc<str>, [f32; 2]);

// The file of an `<img>`, which decodes again at another size, or at its natural size for a canvas.
#[derive(Clone)]
pub(crate) enum File {
  Path(std::path::PathBuf),
  Bytes(Arc<[u8]>),
}

impl File {
  pub(crate) fn read(&self) -> anyhow::Result<Arc<[u8]>> {
    Ok(match self {
      File::Bytes(bytes) => bytes.clone(),
      File::Path(path) => {
        let metadata = std::fs::metadata(path)?;
        ensure!(
          metadata.is_file() && metadata.len() <= 64 * 1024 * 1024,
          "Image is not a file or is too large"
        );
        std::fs::read(path)?.into()
      }
    })
  }

  fn same(&self, other: &File) -> bool {
    match (self, other) {
      (File::Path(a), File::Path(b)) => a == b,
      (File::Bytes(a), File::Bytes(b)) => Arc::ptr_eq(a, b),
      _ => false,
    }
  }
}

// The images of `<img>` files by URL and decode size, which elements share, while one holds them.
// The second value is the size at which the next sweep drops the images that no element holds.
type Shared = (
  rustc_hash::FxHashMap<
    (Arc<str>, [u32; 2]),
    Arc<Mutex<(std::sync::Weak<renderer::RenderImage>, [u32; 2])>>,
  >,
  usize,
);
static SHARED: Mutex<Option<Shared>> = Mutex::new(None);

// A decode of an image at another size: whether a thread took it, and its image once done. A canvas that needs the
// image at that size takes the decode or waits for it.
type Slot = (
  Mutex<(bool, Option<Option<Arc<renderer::RenderImage>>>)>,
  std::sync::Condvar,
);
// The size, the file that decodes, and the slot. A result of a file that the node no longer shows goes.
type Redecode = ([u32; 2], File, Arc<Slot>);

fn decode_file(
  file: &File,
  want: [u32; 2],
) -> anyhow::Result<(renderer::RenderImage, [u32; 2], Animated)> {
  crate::render::raster::image::decode_at(file.read()?, want)
}

// Decodes `file` at `want`, or takes the image of an element that decoded the URL `key` at that size. A second
// element waits for the decode of the first.
fn decode_shared(
  key: Option<Arc<str>>,
  want: [u32; 2],
  file: &File,
) -> anyhow::Result<(Arc<renderer::RenderImage>, [u32; 2], Animated)> {
  let shared = key.map(|key| {
    let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
    let (shared, sweep) = shared.get_or_insert_default();
    if shared.len() >= (*sweep).max(64) {
      shared.retain(|_, slot| {
        Arc::strong_count(slot) > 1 || slot.lock().is_ok_and(|slot| slot.0.strong_count() > 0)
      });
      *sweep = shared.len() * 2;
    }
    shared.entry((key, want)).or_default().clone()
  });
  let mut slot = (shared.as_ref()).map(|slot| slot.lock().unwrap_or_else(PoisonError::into_inner));
  if let Some((image, natural)) = slot
    .as_ref()
    .and_then(|slot| Some((slot.0.upgrade()?, slot.1)))
  {
    return Ok((image, natural, None));
  }
  let (image, natural, frames) = decode_file(file, want)?;
  let image = Arc::new(image);
  if let Some(slot) = slot.as_mut().filter(|_| frames.is_none()) {
    **slot = (Arc::downgrade(&image), natural);
  }
  Ok((image, natural, frames))
}

#[derive(Clone)]
pub(crate) struct Placeholder {
  pub(crate) frames: Frames,
  pub(crate) node: usize,
  pub(crate) wake: crate::engine::Waker,
}

pub(crate) type Frames = Arc<Mutex<HashMap<usize, Arc<renderer::RenderImage>>>>;

impl Placeholder {
  pub(crate) fn show(&self, image: Arc<renderer::RenderImage>) {
    self
      .frames
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .insert(self.node, image);
    self.wake.wake();
  }
}

// Retain SVG sources used as pointer keys to prevent address reuse. The last numbers are the time of the last use
// and the paint count then.
pub(crate) type CanvasSource = (
  (u64, usize, [u32; 2]),
  Option<Rc<str>>,
  Rc<tiny_skia::Pixmap>,
  [u64; 2],
);

const SOURCES: usize = 64 << 20;

// Keeps a source within `SOURCES` bytes. The least recently drawn go first, but not those drawn since the last
// paint, which a frame draws together, unless they pass twice the limit.
fn keep(
  cache: &mut rustc_hash::FxHashMap<usize, CanvasSource>,
  painted: u64,
  id: usize,
  source: CanvasSource,
) {
  let mut kept: usize = cache.values().map(|source| source.2.data().len()).sum();
  let size = source.2.data().len();
  while kept + size > SOURCES
    && let Some(oldest) = (cache.iter())
      .filter(|(_, source)| source.3[1] != painted || kept + size > 2 * SOURCES)
      .min_by_key(|(_, source)| source.3[0])
      .map(|(id, _)| *id)
  {
    kept -= cache
      .remove(&oldest)
      .map_or(0, |source| source.2.data().len());
  }
  cache.insert(id, source);
}

// A node, its request and the text of its sheet, or `None` when the file can't be read.
pub(crate) type Sheet = (usize, u64, Option<String>);

// Image and sheet loads share one count, because the page waits for both by request.
static NEXT_REQUEST: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
pub struct Media {
  pub canvases: rustc_hash::FxHashMap<usize, crate::render::raster::canvas::Canvas>,
  pub(crate) terminals: Rc<std::cell::RefCell<terminal::Terminals>>,
  pub(crate) sources: std::cell::RefCell<rustc_hash::FxHashMap<usize, CanvasSource>>,
  pub images: crate::render::Revised<rustc_hash::FxHashMap<usize, Arc<renderer::RenderImage>>>,
  pub retired: Vec<Arc<renderer::RenderImage>>,
  // The nodes with a replaced image in `retired` or `recycled`. Each set resets when its list is empty.
  pub(crate) retired_nodes: HashSet<usize>,
  pub(crate) recycled: Vec<(usize, Arc<renderer::RenderImage>)>,
  pub(crate) recycled_nodes: HashSet<usize>,
  pub(crate) decoded: Arc<Mutex<Vec<(usize, u64, Decoded)>>>,
  // The file, URL and natural size of each `<img>` image.
  pub(crate) files: rustc_hash::FxHashMap<usize, Image>,
  // The device size that each loading `<img>` draws at, after the last layout, as two `u32`.
  pub(crate) wants: rustc_hash::FxHashMap<usize, Arc<AtomicU64>>,
  pub(crate) redecodes: std::cell::RefCell<rustc_hash::FxHashMap<usize, Redecode>>,
  // Set when a decode at another size is done, so the page draws a frame.
  pub(crate) redecoded: Arc<std::sync::atomic::AtomicBool>,
  // Images whose pixels go after the window uploads them, and the images without pixels by their id.
  pub(crate) fresh: Vec<usize>,
  pub(crate) stubs: rustc_hash::FxHashMap<u64, std::sync::Weak<renderer::RenderImage>>,
  // The text of local style sheets that `<link>` elements read on the image threads.
  pub(crate) sheets: Arc<Mutex<Vec<Sheet>>>,
  pub(crate) frames: Frames,
  pub(crate) placeholders: rustc_hash::FxHashMap<usize, Placeholder>,
  pub(crate) decoding: rustc_hash::FxHashMap<usize, u64>,
  // The density of an `<img>` source from `srcset`, when it is not 1: the image has that many pixels per CSS pixel.
  pub(crate) densities: rustc_hash::FxHashMap<usize, f32>,
  pub(crate) svg_sources: rustc_hash::FxHashMap<usize, Rc<str>>,
  pub(crate) svg_images: crate::render::Revised<rustc_hash::FxHashMap<usize, SvgImage>>,
  pub(crate) animations: rustc_hash::FxHashMap<usize, Rc<crate::render::raster::image::Animation>>,
  // The last drawing of each drawable element of a canvas, with its device pixels per CSS pixel.
  pub(crate) snapshots: rustc_hash::FxHashMap<usize, (Rc<tiny_skia::Pixmap>, f32)>,
  // The time and the timer of the next frame that lets canvas images drop their pixels.
  pub(crate) settle: Option<(std::time::Instant, renderer::Timer)>,
  // The browser of main that each frame of a `<webview>` shows, or 0 before it has one.
  pub(crate) guests: rustc_hash::FxHashMap<usize, u64>,
  // The count of paints, which tells the canvas sources of one frame.
  pub(crate) painted: u64,
  // The last use of a canvas source, which orders them.
  used: std::cell::Cell<u64>,
}

impl Media {
  // Only the first replaced image can be on the GPU. Drop later images at once to bound memory in unrendered
  // windows.
  pub(crate) fn retire(&mut self, id: usize, old: Option<Arc<renderer::RenderImage>>) {
    if self.retired.is_empty() {
      self.retired_nodes.clear();
    }
    if let Some(old) = old
      && self.retired_nodes.insert(id)
    {
      self.retired.push(old);
    }
  }

  pub(crate) fn set_density(&mut self, id: usize, density: &serde_json::Value) {
    match density
      .as_f64()
      .filter(|density| *density > 0. && *density != 1.)
    {
      Some(density) => self.densities.insert(id, density as f32),
      None => self.densities.remove(&id),
    };
  }

  pub(crate) fn forget(&mut self, id: usize) {
    self.retired.extend(self.images.remove(&id));
    self.retired.extend(
      self
        .canvases
        .remove(&id)
        .filter(|canvas| canvas.present)
        .map(|canvas| canvas.image),
    );
    self.placeholders.remove(&id);
    self.snapshots.remove(&id);
    self.svg_sources.remove(&id);
    self.svg_images.remove(&id);
    self.animations.remove(&id);
    self.files.remove(&id);
    self.wants.remove(&id);
    self.redecodes.get_mut().remove(&id);
    self.sources.get_mut().remove(&id);
    self.decoding.remove(&id);
    self.densities.remove(&id);
    self.guests.remove(&id);
  }

  pub(crate) fn source_pixels(
    &self,
    id: usize,
    size: Option<[u32; 2]>,
  ) -> Option<crate::render::raster::canvas::Source<'_>> {
    use crate::render::raster::{self, canvas::Source};
    if let Some(canvas) = self.canvases.get(&id) {
      return Some(Source::Pixels(&canvas.pixels));
    }
    let frame = self.animations.get(&id).map(|animation| animation.frame());
    let image = frame.as_ref().or_else(|| self.images.get(&id));
    let svg = self.svg_images.get(&id).filter(|_| image.is_none());
    let size = svg.map_or([0; 2], |(_, natural)| {
      size.unwrap_or(natural.map(|side| side.ceil() as u32))
    });
    let key = (
      image.map_or(0, |image| image.id),
      svg.map_or(0, |(source, _)| Rc::as_ptr(source) as *const u8 as usize),
      size,
    );
    let mut cache = self.sources.try_borrow_mut().ok()?;
    self.used.set(self.used.get() + 1);
    let used = [self.used.get(), self.painted];
    if let Some((old, _, pixels, last)) = cache.get_mut(&id)
      && *old == key
    {
      *last = used;
      return Some(Source::Shared(pixels.clone()));
    }
    cache.remove(&id);
    let pixels = Rc::new(match (image, svg) {
      (Some(_), _) if frame.is_none() => {
        let natural = self.natural_image(id)?;
        raster::pixmap(&natural)?
      }
      (Some(image), _) => raster::pixmap(image)?,
      (_, Some((source, _))) => raster::svg::svg_pixels(
        &raster::svg::svg_tree(source, &Default::default()).ok()?,
        size[0],
        size[1],
        None,
      )
      .ok()?,
      _ => return None,
    });
    let svg = svg.map(|(source, _)| source.clone());
    keep(
      &mut cache,
      self.painted,
      id,
      (key, svg, pixels.clone(), used),
    );
    Some(Source::Shared(pixels))
  }

  // Keeps the pixels that a load decoded for a canvas, so its first draw does not decode on this thread.
  pub(crate) fn keep_pixels(&mut self, id: usize, image: u64, pixels: tiny_skia::Pixmap) {
    let cache = self.sources.get_mut();
    if pixels.data().len() <= SOURCES {
      *self.used.get_mut() += 1;
      let used = [self.used.get(), u64::MAX];
      let source = ((image, 0, [0; 2]), None, Rc::new(pixels), used);
      keep(cache, self.painted, id, source);
    }
  }

  // Reads a local style sheet off this thread. Like images, only a regular file of at most 64 MB.
  pub(crate) fn load_sheet(&mut self, id: usize, path: std::path::PathBuf) -> Value {
    let request = NEXT_REQUEST.fetch_add(1, Ordering::Relaxed);
    self.decoding.insert(id, request);
    let (sheets, wake) = (self.sheets.clone(), crate::engine::Waker::current());
    crate::render::raster::image::decode_later(Box::new(move || {
      let text =
        crate::bundle::read_file(&path, 64 << 20).and_then(|bytes| String::from_utf8(bytes).ok());
      sheets
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push((id, request, text));
      wake.wake();
    }));
    json!({ "request": request })
  }

  // Decodes the file of an `<img>` at the size of its box when a paint gave it, or else reads its size. An image out
  // of the document, which only a canvas draws, decodes at its natural size into the pixels of a canvas.
  pub(crate) fn load_image(
    &mut self,
    id: usize,
    key: Option<Arc<str>>,
    file: File,
    canvas: bool,
  ) -> Value {
    let request = NEXT_REQUEST.fetch_add(1, Ordering::Relaxed);
    self.decoding.insert(id, request);
    let want = self.wants.entry(id).or_default().clone();
    let (decoded, wake) = (self.decoded.clone(), crate::engine::Waker::current());
    crate::render::raster::image::decode_later(Box::new(move || {
      let want = want.load(Ordering::Relaxed);
      let want = [want as u32, (want >> 32) as u32].map(|side| side.min(1 << 20));
      let result: Decoded = (|| {
        // Before a paint gives the size of the box, a still image reads only its size. The first paint that
        // draws it decodes it at that size, and a canvas at the natural size.
        let source = match want {
          [0, 0] => File::Bytes(file.read()?),
          _ => file.clone(),
        };
        if let File::Bytes(bytes) = &source
          && want == [0; 2]
          && !canvas
          && let Some(natural) = crate::render::raster::image::probe(bytes)
        {
          let image = Arc::new(renderer::RenderImage::empty(natural[0], natural[1]));
          return Ok(Ok((image, natural, None, file, key, None)));
        }
        match decode_shared(key.clone(), want, &source) {
          // The page keeps only the canvas pixels, and a paint that shows the image later decodes it again.
          Ok((image, natural, None)) if canvas && want == [0; 2] => {
            let pixels = crate::render::raster::pixmap(&image);
            let stub = Arc::new(renderer::RenderImage::empty(natural[0], natural[1]));
            Ok(Ok((stub, natural, None, file, key, pixels)))
          }
          Ok((image, natural, frames)) => Ok(Ok((image, natural, frames, file, key, None))),
          Err(error) => {
            let bytes = source.read()?;
            let resolvers = crate::render::raster::svg::svg_resolvers();
            let size = usvg::Tree::from_data(&bytes, &Default::default(), &resolvers)
              .map_err(|_| error)?
              .size();
            let text = match bytes.starts_with(&[0x1f, 0x8b]) {
              true => usvg::decompress_svgz(&bytes)?,
              false => bytes.to_vec(),
            };
            Ok(Err((
              String::from_utf8_lossy(&text).into_owned(),
              [size.width(), size.height()],
            )))
          }
        }
      })();
      decoded
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push((id, request, result));
      wake.wake();
    }));
    json!(request)
  }

  // Decodes the image of `id` again at `size`, and wakes the window when it is done.
  pub(crate) fn redecode(&self, id: usize, size: [u32; 2]) {
    let Some((file, _, key)) = self.files.get(&id) else {
      return;
    };
    let mut redecodes = self.redecodes.borrow_mut();
    if (redecodes.get(&id)).is_some_and(|(old, from, _)| *old == size && from.same(file)) {
      return;
    }
    let done = Arc::<Slot>::default();
    redecodes.insert(id, (size, file.clone(), done.clone()));
    let (file, key) = (file.clone(), key.clone());
    let (redecoded, wake) = (self.redecoded.clone(), crate::engine::Waker::current());
    crate::render::raster::image::decode_later(Box::new(move || {
      let (state, wait) = &*done;
      // A decode that a new size or file replaced, or that a canvas took, does no work.
      if Arc::strong_count(&done) == 1
        || std::mem::replace(
          &mut state.lock().unwrap_or_else(PoisonError::into_inner).0,
          true,
        )
      {
        return;
      }
      let image = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        decode_shared(key, size, &file)
      }))
      .ok()
      .and_then(Result::ok)
      .map(|(image, ..)| image);
      state.lock().unwrap_or_else(PoisonError::into_inner).1 = Some(image);
      wait.notify_all();
      redecoded.store(true, std::sync::atomic::Ordering::Release);
      wake.wake();
    }));
  }

  // Takes the images that decoded again. Returns true when one changed.
  pub(crate) fn take_redecoded(&mut self) -> bool {
    let redecodes = self.redecodes.get_mut();
    if redecodes.is_empty() {
      return false;
    }
    let done: Vec<_> = redecodes
      .extract_if(|_, (_, _, slot)| {
        slot
          .0
          .lock()
          .is_ok_and(|state| matches!(state.1, Some(Some(_))))
      })
      .collect();
    for (id, (_, file, slot)) in &done {
      let image = slot
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .1
        .take()
        .flatten();
      if let Some(image) = image
        && let Some(old) = self.images.get(id)
        && (self.files.get(id)).is_some_and(|(shown, ..)| shown.same(file))
      {
        // The same file at another size: the canvas pixels of the file stay.
        if let Some(source) = self.sources.get_mut().get_mut(id)
          && source.0.0 == old.id
        {
          source.0.0 = image.id;
        }
        self.retired.extend(self.images.insert(*id, image));
        self.fresh.push(*id);
      }
    }
    !done.is_empty()
  }

  // An `<img>` at its natural size, for a canvas: its pixels are smaller or gone after their upload. A decode of the
  // box at that size is shared: the canvas waits for it, or makes it here when no thread took it yet.
  pub(crate) fn natural_image(&self, id: usize) -> Option<Arc<renderer::RenderImage>> {
    let image = self.images.get(&id)?;
    let Some((file, natural, _)) = self.files.get(&id).filter(|(_, natural, _)| {
      image.is_dropped()
        || [image.size().width, image.size().height] != natural.map(|side| side as i32)
    }) else {
      return Some(image.clone());
    };
    let redecodes = self.redecodes.try_borrow().ok();
    let slot = (redecodes.as_ref())
      .and_then(|redecodes| redecodes.get(&id))
      .filter(|(size, from, _)| size == natural && from.same(file))
      .map(|(.., slot)| &**slot);
    if let Some((state, wait)) = slot {
      let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
      if state.0 {
        while state.1.is_none() {
          state = wait.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
        return state.1.clone().flatten();
      }
      state.0 = true;
    }
    renderer::count!(CanvasDecodes);
    let image = decode_file(file, [0; 2])
      .ok()
      .map(|(image, ..)| Arc::new(image));
    if let Some((state, _)) = slot {
      state.lock().unwrap_or_else(PoisonError::into_inner).1 = Some(image.clone());
      self
        .redecoded
        .store(true, std::sync::atomic::Ordering::Release);
    }
    image
  }
}

#[cfg(test)]
mod tests {
  use crate::render::raster::canvas::Source;

  #[test]
  fn source_pixels_keep_the_raster_of_a_new_size() {
    let mut media = super::Media::default();
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10"/></svg>"#;
    media.svg_images.insert(1, (svg.into(), [10.; 2]));
    let shared = |size| match media.source_pixels(1, Some(size)) {
      Some(Source::Shared(pixels)) => pixels,
      _ => panic!("no pixels"),
    };
    let small = shared([10; 2]);
    let large = shared([20; 2]);
    assert_eq!((small.width(), large.width()), (10, 20));
    assert!(std::rc::Rc::ptr_eq(&large, &shared([20; 2])));
  }

  #[test]
  fn source_pixels_drop_the_least_recently_drawn_first() {
    let mut media = super::Media::default();
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10"/></svg>"#;
    media.svg_images.insert(1, (svg.into(), [10.; 2]));
    let pixmap = |width, height| std::rc::Rc::new(tiny_skia::Pixmap::new(width, height).unwrap());
    let sources = media.sources.get_mut();
    sources.insert(2, ((0, 0, [0; 2]), None, pixmap(4096, 2048), [1, 0]));
    sources.insert(3, ((0, 0, [0; 2]), None, pixmap(2048, 3072), [2, 0]));
    media.painted = 1;
    assert!(media.source_pixels(1, Some([1500; 2])).is_some());
    let sources = media.sources.get_mut();
    assert!(!sources.contains_key(&2) && sources.contains_key(&3) && sources.contains_key(&1));
  }

  #[test]
  fn source_pixels_of_one_frame_stay_together() {
    let mut media = super::Media::default();
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10"/></svg>"#;
    media.svg_images.insert(1, (svg.into(), [10.; 2]));
    let pixmap = |width, height| std::rc::Rc::new(tiny_skia::Pixmap::new(width, height).unwrap());
    media.painted = 5;
    let sources = media.sources.get_mut();
    sources.insert(2, ((0, 0, [0; 2]), None, pixmap(4096, 2048), [1, 5]));
    sources.insert(3, ((0, 0, [0; 2]), None, pixmap(2048, 3072), [2, 5]));
    assert!(media.source_pixels(1, Some([1500; 2])).is_some());
    assert_eq!(media.sources.get_mut().len(), 3);
    // After a paint, the oldest goes.
    media.painted = 6;
    assert!(media.source_pixels(1, Some([1600; 2])).is_some());
    let sources = media.sources.get_mut();
    assert!(!sources.contains_key(&2) && sources.contains_key(&3));
  }

  #[test]
  fn images_out_of_the_document_keep_canvas_pixels_from_their_load() {
    let bytes = {
      let mut bytes = Vec::new();
      let mut encoder = png::Encoder::new(&mut bytes, 2, 1);
      encoder.set_color(png::ColorType::Rgba);
      let mut writer = encoder.write_header().unwrap();
      writer
        .write_image_data(&[255, 0, 0, 255, 0, 0, 255, 128])
        .unwrap();
      drop(writer);
      bytes
    };
    let mut media = super::Media::default();
    media.load_image(1, None, super::File::Bytes(bytes.into()), true);
    let start = std::time::Instant::now();
    let decoded = loop {
      if let Some(decoded) = media.decoded.lock().unwrap().pop() {
        break decoded;
      }
      assert!(start.elapsed().as_secs() < 10);
      std::thread::sleep(std::time::Duration::from_millis(1));
    };
    let Ok(Ok((image, natural, None, file, _, Some(pixels)))) = decoded.2 else {
      panic!("no canvas pixels");
    };
    assert!(natural == [2, 1] && image.is_dropped());
    media.files.insert(1, (file, natural, None));
    media.keep_pixels(1, image.id, pixels);
    media.images.insert(1, image);
    let pixels = media.source_pixels(1, None).unwrap();
    assert_eq!(pixels.data(), [255, 0, 0, 255, 0, 0, 128, 128]);
  }

  #[test]
  fn shown_images_decode_for_a_canvas_once() {
    use std::{
      rc::Rc,
      sync::{Arc, atomic::AtomicU64},
    };
    let mut bytes = Vec::new();
    image::RgbaImage::from_fn(40, 30, |x, _| image::Rgba([x as u8 * 6, 0, 255, 255]))
      .write_to(
        &mut std::io::Cursor::new(&mut bytes),
        image::ImageFormat::Png,
      )
      .unwrap();
    let file = super::File::Bytes(bytes.into());
    let decodes = || {
      let at = (renderer::perf::names().split(' '))
        .position(|name| name == "CanvasDecodes")
        .unwrap();
      renderer::perf::take()[at]
    };
    let mut media = super::Media::default();
    let draw = |media: &super::Media| {
      let pixels = media.source_pixels(1, None).unwrap();
      assert_eq!((pixels.width(), pixels.height()), (40, 30));
      assert_eq!(pixels.pixel(10, 5).unwrap().red(), 60);
      match pixels {
        Source::Shared(pixels) => pixels,
        _ => panic!("not shared"),
      }
    };
    // A paint gave the box size, so the load decodes the image at its natural size.
    media
      .wants
      .insert(1, Arc::new(AtomicU64::new(40 | 30 << 32)));
    media.load_image(1, None, file.clone(), false);
    let start = std::time::Instant::now();
    let decoded = loop {
      if let Some(decoded) = media.decoded.lock().unwrap().pop() {
        break decoded;
      }
      assert!(start.elapsed().as_secs() < 10);
      std::thread::sleep(std::time::Duration::from_millis(1));
    };
    let Ok(Ok((image, natural, None, ..))) = decoded.2 else {
      panic!("not decoded");
    };
    assert!(!image.is_dropped());
    media.files.insert(1, (file.clone(), natural, None));
    media.images.insert(1, image.clone());
    decodes();
    // Before the upload, the canvas takes the decoded pixels.
    let first = draw(&media);
    assert_eq!(decodes(), 0);
    // The upload drops the pixels. The canvas keeps its own.
    media.images.insert(1, Arc::new(image.without_bytes()));
    assert!(Rc::ptr_eq(&draw(&media), &first));
    // The tile went and the box decoded again: the canvas pixels of the file stay.
    let slot = |taken, image: Option<renderer::RenderImage>| {
      let state = (taken, image.map(|image| Some(Arc::new(image))));
      Arc::new((std::sync::Mutex::new(state), std::sync::Condvar::new()))
    };
    let (small, ..) = super::decode_file(&file, [20, 15]).unwrap();
    (media.redecodes.get_mut()).insert(1, ([20, 15], file.clone(), slot(true, Some(small))));
    assert!(media.take_redecoded());
    let shown = media.images[&1].clone();
    assert_ne!(shown.id, image.id);
    assert!(Rc::ptr_eq(&draw(&media), &first));
    media.images.insert(1, Arc::new(shown.without_bytes()));
    assert!(Rc::ptr_eq(&draw(&media), &first));
    assert_eq!(decodes(), 0);
    // After the upload, a first draw has only the file.
    media.sources.get_mut().clear();
    draw(&media);
    assert_eq!(decodes(), 1);
    // A decode of the box at the natural size that no thread took yet: the canvas makes it, and the box takes it.
    media.sources.get_mut().clear();
    let queued = slot(false, None);
    (media.redecodes.get_mut()).insert(1, ([40, 30], file.clone(), queued.clone()));
    draw(&media);
    assert_eq!(decodes(), 1);
    assert!(queued.0.lock().unwrap().0);
    assert!(media.take_redecoded() && !media.images[&1].is_dropped());
    // One that a thread runs: the canvas waits for it.
    media.sources.get_mut().clear();
    media.images.insert(1, Arc::new(image.without_bytes()));
    let running = slot(true, None);
    (media.redecodes.get_mut()).insert(1, ([40, 30], file.clone(), running.clone()));
    let thread = std::thread::spawn(move || {
      std::thread::sleep(std::time::Duration::from_millis(20));
      let (image, ..) = super::decode_file(&file, [40, 30]).unwrap();
      running.0.lock().unwrap().1 = Some(Some(Arc::new(image)));
      running.1.notify_all();
    });
    draw(&media);
    assert_eq!(decodes(), 0);
    thread.join().unwrap();
  }

  #[test]
  fn decodes_of_a_file_that_the_node_no_longer_shows_go() {
    use std::sync::Arc;
    let file = |red: u8| {
      let mut bytes = Vec::new();
      image::RgbaImage::from_pixel(8, 8, image::Rgba([red, 0, 0, 255]))
        .write_to(
          &mut std::io::Cursor::new(&mut bytes),
          image::ImageFormat::Png,
        )
        .unwrap();
      super::File::Bytes(bytes.into())
    };
    let (old, new) = (file(10), file(20));
    let mut media = super::Media::default();
    let (shown, natural, _) = super::decode_file(&new, [0; 2]).unwrap();
    let shown = Arc::new(shown);
    media.files.insert(1, (new.clone(), natural, None));
    media.images.insert(1, shown.clone());
    let (small, ..) = super::decode_file(&old, [4, 4]).unwrap();
    let slot = (
      std::sync::Mutex::new((true, Some(Some(Arc::new(small))))),
      Default::default(),
    );
    (media.redecodes.get_mut()).insert(1, ([4, 4], old, Arc::new(slot)));
    media.take_redecoded();
    assert_eq!(media.images[&1].id, shown.id);
    assert!(media.redecodes.get_mut().is_empty());
  }

  #[test]
  #[ignore = "benchmark"]
  fn canvas_draws_of_a_shown_image_after_its_box_decodes_again() {
    use std::sync::Arc;
    let mut bytes = Vec::new();
    image::RgbImage::from_fn(3000, 2000, |x, y| image::Rgb([x as u8, y as u8, 128]))
      .write_to(
        &mut std::io::Cursor::new(&mut bytes),
        image::ImageFormat::Jpeg,
      )
      .unwrap();
    let file = super::File::Bytes(bytes.into());
    let mut media = super::Media::default();
    let (image, natural, _) = super::decode_file(&file, [0; 2]).unwrap();
    media.files.insert(1, (file.clone(), natural, None));
    media.images.insert(1, Arc::new(image.without_bytes()));
    let start = std::time::Instant::now();
    media.source_pixels(1, None).unwrap();
    let first = start.elapsed();
    let (small, ..) = super::decode_file(&file, [750, 500]).unwrap();
    let slot = (
      std::sync::Mutex::new((true, Some(Some(Arc::new(small))))),
      Default::default(),
    );
    (media.redecodes.get_mut()).insert(1, ([750, 500], file.clone(), Arc::new(slot)));
    media.take_redecoded();
    let start = std::time::Instant::now();
    media.source_pixels(1, None).unwrap();
    println!(
      "first draw {first:?}, draw after the box decoded again {:?}",
      start.elapsed()
    );
  }
}
