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
// An `<img>` image: its pixels, its natural size, its animation, its file and its URL.
type Loaded = (
  Arc<renderer::RenderImage>,
  [u32; 2],
  Animated,
  File,
  Option<Arc<str>>,
);
// A decoded `<img>` file, or the text and size of an SVG image.
pub(crate) type Decoded = anyhow::Result<Result<Loaded, (String, [f32; 2])>>;
// The file of an `<img>`, its natural size and its URL.
pub(crate) type Image = (File, [u32; 2], Option<Arc<str>>);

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
}

// The images of `<img>` files by URL and decode size, which elements share, while one holds them.
type Shared = rustc_hash::FxHashMap<
  (Arc<str>, [u32; 2]),
  Arc<Mutex<(std::sync::Weak<renderer::RenderImage>, [u32; 2])>>,
>;
static SHARED: Mutex<Option<Shared>> = Mutex::new(None);

// A decode of an image at another size.
type Redecode = ([u32; 2], Arc<Mutex<Option<Arc<renderer::RenderImage>>>>);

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
    let shared = shared.get_or_insert_default();
    shared.retain(|_, slot| {
      Arc::strong_count(slot) > 1 || slot.lock().is_ok_and(|slot| slot.0.strong_count() > 0)
    });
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
  pub(crate) wake: crate::jsc::Waker,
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

// Retain SVG sources used as pointer keys to prevent address reuse. The last number is the time of the last use.
pub(crate) type CanvasSource = (
  (u64, usize, [u32; 2]),
  Option<Rc<str>>,
  Rc<tiny_skia::Pixmap>,
  u64,
);

// A node, its request and the text of its sheet, or `None` when the file can't be read.
pub(crate) type Sheet = (usize, u64, Option<String>);

// Image and sheet loads share one count, because the page waits for both by request.
static NEXT_REQUEST: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
pub struct Media {
  pub canvases: rustc_hash::FxHashMap<usize, crate::render::raster::canvas::Canvas>,
  pub(crate) terminals: Rc<std::cell::RefCell<terminal::Terminals>>,
  pub(crate) sources: std::cell::RefCell<rustc_hash::FxHashMap<usize, CanvasSource>>,
  pub images: rustc_hash::FxHashMap<usize, Arc<renderer::RenderImage>>,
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
  pub(crate) svg_images: rustc_hash::FxHashMap<usize, (Rc<str>, [f32; 2])>,
  pub(crate) animations: rustc_hash::FxHashMap<usize, Rc<crate::render::raster::image::Animation>>,
  // The last drawing of each drawable element of a canvas, with its device pixels per CSS pixel.
  pub(crate) snapshots: rustc_hash::FxHashMap<usize, (Rc<tiny_skia::Pixmap>, f32)>,
  // The time and the timer of the next frame that lets canvas images drop their pixels.
  pub(crate) settle: Option<(std::time::Instant, renderer::Timer)>,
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
    let tick = cache.values().map(|source| source.3).max().unwrap_or(0) + 1;
    if let Some((old, _, pixels, used)) = cache.get_mut(&id)
      && *old == key
    {
      *used = tick;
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
    // The least recently drawn sources go first, so sources drawn on each frame stay.
    let mut kept: usize = cache.values().map(|source| source.2.data().len()).sum();
    while kept + pixels.data().len() > 64 << 20
      && let Some(oldest) = (cache.iter().min_by_key(|(_, source)| source.3)).map(|(id, _)| *id)
    {
      kept -= cache
        .remove(&oldest)
        .map_or(0, |source| source.2.data().len());
    }
    cache.insert(
      id,
      (
        key,
        svg.map(|(source, _)| source.clone()),
        pixels.clone(),
        tick,
      ),
    );
    Some(Source::Shared(pixels))
  }

  // Reads a local style sheet off this thread. Like images, only a regular file of at most 64 MB.
  pub(crate) fn load_sheet(&mut self, id: usize, path: std::path::PathBuf) -> Value {
    let request = NEXT_REQUEST.fetch_add(1, Ordering::Relaxed);
    self.decoding.insert(id, request);
    let (sheets, wake) = (self.sheets.clone(), crate::jsc::Waker::current());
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

  // Decodes the file of an `<img>` at the size of its box when a paint gave it, or else reads its size.
  pub(crate) fn load_image(&mut self, id: usize, key: Option<Arc<str>>, file: File) -> Value {
    let request = NEXT_REQUEST.fetch_add(1, Ordering::Relaxed);
    self.decoding.insert(id, request);
    let want = self.wants.entry(id).or_default().clone();
    let (decoded, wake) = (self.decoded.clone(), crate::jsc::Waker::current());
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
          && let Some(natural) = crate::render::raster::image::probe(bytes)
        {
          let image = Arc::new(renderer::RenderImage::empty(natural[0], natural[1]));
          return Ok(Ok((image, natural, None, file, key)));
        }
        match decode_shared(key.clone(), want, &source) {
          Ok((image, natural, frames)) => Ok(Ok((image, natural, frames, file, key))),
          Err(error) => {
            let bytes = source.read()?;
            let options = crate::render::raster::svg::svg_options(false, &Default::default());
            let size = usvg::Tree::from_data(&bytes, &options)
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
  pub(crate) fn redecode(&self, id: usize, size: [u32; 2], window: &mut renderer::Window) {
    let Some((file, _, key)) = self.files.get(&id) else {
      return;
    };
    let mut redecodes = self.redecodes.borrow_mut();
    if redecodes.get(&id).is_some_and(|(old, _)| *old == size) {
      return;
    }
    let slot = Redecode::default().1;
    redecodes.insert(id, (size, slot.clone()));
    let (file, key, done) = (file.clone(), key.clone(), slot.clone());
    crate::render::raster::image::decode_later(Box::new(move || {
      if let Ok((image, ..)) = decode_shared(key, size, &file) {
        *done.lock().unwrap_or_else(PoisonError::into_inner) = Some(image);
      }
    }));
    fn poll(
      slot: Arc<Mutex<Option<Arc<renderer::RenderImage>>>>,
    ) -> impl FnOnce(&mut renderer::Window, &mut renderer::App) {
      move |window, _| match Arc::strong_count(&slot) == 1
        || slot.lock().is_ok_and(|slot| slot.is_some())
      {
        true => window.refresh(),
        false => window.next_frame(poll(slot)),
      }
    }
    window.next_frame(poll(slot));
  }

  // Takes the images that decoded again. Returns true when one changed.
  pub(crate) fn take_redecoded(&mut self) -> bool {
    let redecodes = self.redecodes.get_mut();
    if redecodes.is_empty() {
      return false;
    }
    let done: Vec<_> = redecodes
      .extract_if(|_, (_, slot)| slot.lock().is_ok_and(|slot| slot.is_some()))
      .collect();
    for (id, (_, slot)) in &done {
      let image = slot.lock().unwrap_or_else(PoisonError::into_inner).take();
      if let Some(image) = image
        && self.images.contains_key(id)
      {
        self.retired.extend(self.images.insert(*id, image));
        self.fresh.push(*id);
      }
    }
    !done.is_empty()
  }

  // An `<img>` at its natural size, for a canvas: its pixels are smaller or gone after their upload.
  pub(crate) fn natural_image(&self, id: usize) -> Option<Arc<renderer::RenderImage>> {
    let image = self.images.get(&id)?;
    match self.files.get(&id) {
      Some((file, natural, _))
        if image.is_dropped()
          || [image.size().width, image.size().height] != natural.map(|side| side as i32) =>
      {
        decode_file(file, [0; 2])
          .ok()
          .map(|(image, ..)| Arc::new(image))
      }
      _ => Some(image.clone()),
    }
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
    sources.insert(2, ((0, 0, [0; 2]), None, pixmap(4096, 2048), 1));
    sources.insert(3, ((0, 0, [0; 2]), None, pixmap(2048, 3072), 2));
    assert!(media.source_pixels(1, Some([1500; 2])).is_some());
    let sources = media.sources.get_mut();
    assert!(!sources.contains_key(&2) && sources.contains_key(&3) && sources.contains_key(&1));
  }
}
