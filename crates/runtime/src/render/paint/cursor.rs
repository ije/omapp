//! Image cursors: the `url()` and `image-set()` images of a `cursor` list.

use crate::css::value::{image, tokens::components};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

// The page that builds boxes now: its base URL and scale, which relative URLs and `image-set()` read.
type Page = (Option<Rc<url::Url>>, u32);

// The image cursor of each `cursor` value with images in each page, and those that no page loaded yet.
type Cursors = (
  rustc_hash::FxHashMap<Rc<str>, Vec<(Page, renderer::Cursor)>>,
  Vec<(Rc<str>, Page, renderer::Cursor)>,
);

thread_local! {
  static CURSORS: RefCell<Cursors> = RefCell::default();
  static PAGE: RefCell<Page> = RefCell::default();
}

/// Sets the base URL and scale of the page whose boxes the next builds make.
pub(crate) fn page(base: Option<&url::Url>, scale: f32) {
  PAGE.with_borrow_mut(|page| {
    if page.0.as_deref() != base {
      page.0 = base.cloned().map(Rc::new);
    }
    page.1 = scale.to_bits();
  });
}

/// The cursor of a `cursor` list with images. It shows `keyword`, the last of the list, until an image loads.
pub(crate) fn image_cursor(value: &str, keyword: renderer::Cursor) -> renderer::Cursor {
  PAGE.with_borrow(|page| {
    CURSORS.with_borrow_mut(|(cursors, waiting)| {
      if let Some(&(_, cursor)) =
        (cursors.get(value)).and_then(|pages| pages.iter().find(|(known, _)| known == page))
      {
        return cursor;
      }
      let cursor = renderer::Cursor::image(keyword);
      let value: Rc<str> = value.into();
      (cursors.entry(value.clone()).or_default()).push((page.clone(), cursor));
      waiting.push((value, page.clone(), cursor));
      cursor
    })
  })
}

pub(crate) fn waiting() -> bool {
  CURSORS.with_borrow(|(_, waiting)| !waiting.is_empty())
}

// Like Chrome, a larger image is skipped.
const MAX_SIZE: f32 = 128.;

/// Loads the images of new image cursors with the URLs of a page, on an image thread. The first image that loads
/// is the picture.
pub(crate) fn load(assets: &HashMap<String, std::path::PathBuf>) {
  for (value, (base, scale), cursor) in
    CURSORS.with_borrow_mut(|(_, waiting)| std::mem::take(waiting))
  {
    let (base, scale) = (base.as_deref(), f32::from_bits(scale));
    let mut images = components(&value, ',');
    images.pop();
    // Each image with its file, resolution and hotspot.
    let files: Vec<_> = images
      .iter()
      .filter_map(|part| {
        let parts = components(part.trim(), ' ');
        let numbers: Vec<f32> = parts[1..]
          .iter()
          .filter_map(|part| part.parse().ok())
          .collect();
        let (shown, resolution) = image::shown(parts.first()?, scale);
        let source = shown.strip_prefix("url(")?.strip_suffix(')')?;
        let file = super::super::raster::image::url_file(source, base, assets)?;
        Some((
          file,
          resolution,
          [0, 1].map(|axis| numbers.get(axis).copied()),
        ))
      })
      .collect();
    if files.is_empty() {
      continue;
    }
    // Downloads first, then decodes in list order.
    let remote: Vec<_> = (files.iter())
      .filter(|(file, ..)| super::super::raster::image::remote(file).is_some())
      .map(|(file, ..)| file.clone())
      .collect();
    let job = move || {
      for (file, resolution, hotspot) in files {
        if let Some(picture) = picture(&file, resolution, hotspot) {
          cursor.set_image(picture);
          return;
        }
      }
    };
    match remote.as_slice() {
      [] => super::super::raster::image::decode_later(Box::new(job)),
      // A list with remote images waits for all of them.
      [first, rest @ ..] => {
        let job = rest
          .iter()
          .fold(Box::new(job) as Box<dyn FnOnce() + Send>, |job, file| {
            let file = file.clone();
            Box::new(move || super::super::raster::image::read_later(&file, job))
          });
        super::super::raster::image::read_later(first, job);
      }
    }
  }
}

// The picture of a cursor image file at `resolution` image pixels for each CSS pixel, or `None` when it fails to
// load or is too large.
fn picture(
  file: &std::path::Path,
  resolution: f32,
  hotspot: [Option<f32>; 2],
) -> Option<renderer::CursorImage> {
  let bytes = super::super::raster::image::read(file).ok()?;
  let (rgba, size, resolution) = match super::super::raster::image::decode(&bytes) {
    Ok(image) if image.size().width > 0 => {
      let mut rgba = image.bytes().to_vec();
      for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
      }
      let size = [image.size().width as u32, image.size().height as u32];
      (rgba, size, resolution)
    }
    // An SVG image draws at its size on a screen of `resolution`.
    _ => {
      let tree =
        super::super::raster::svg::svg_tree(std::str::from_utf8(&bytes).ok()?, &Default::default())
          .ok()?;
      let size = [tree.size().width(), tree.size().height()];
      let pixels = super::super::raster::svg::svg_pixels(
        &tree,
        (size[0] * resolution).ceil() as u32,
        (size[1] * resolution).ceil() as u32,
        None,
      )
      .ok()?;
      let size = [pixels.width(), pixels.height()];
      let rgba = (pixels.pixels().iter())
        .flat_map(|pixel| {
          let pixel = pixel.demultiply();
          [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()]
        })
        .collect();
      (rgba, size, resolution)
    }
  };
  let points = size.map(|side| side as f32 / resolution);
  if points.iter().any(|side| *side > MAX_SIZE) {
    return None;
  }
  Some(renderer::CursorImage {
    rgba,
    size,
    hotspot: [0, 1].map(|axis| hotspot[axis].unwrap_or(0.).clamp(0., points[axis])),
    scale: resolution,
  })
}

#[cfg(test)]
mod tests {
  // A 2 by 1 PNG: an opaque pixel, then a transparent one.
  const PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAAD0lEQVR4nGNgYGD4D8QMAAUEAQCwBUiSAAAAAElFTkSuQmCC";

  #[test]
  fn cursor_pictures_take_the_first_image_that_loads_with_its_hotspot_and_resolution() {
    let value =
      format!("url(missing.png), image-set(url({PNG}) 2x, url(other.png) 1x) 1 5, pointer");
    let base = url::Url::parse("file:///nowhere/").unwrap();
    super::page(Some(&base), 2.);
    let cursor = crate::style::cursor(&value).unwrap();
    assert_eq!(cursor.keyword(), renderer::Cursor::Pointer);
    assert!(super::waiting());
    super::load(&Default::default());
    // Another page has its own cursor for the same value, and the first page keeps its cursor.
    super::page(None, 1.);
    crate::style::cursor(&value).unwrap();
    assert!(super::waiting());
    super::load(&Default::default());
    super::page(Some(&base), 2.);
    crate::style::cursor(&value).unwrap();
    assert!(!super::waiting());
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while cursor.picture().is_none() && std::time::Instant::now() < end {
      std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let picture = cursor.picture().expect("the picture loads");
    // Two pixels for each point, and the hotspot inside the picture.
    assert_eq!(
      (picture.size, picture.scale, picture.hotspot),
      ([2, 1], 2., [1., 0.5])
    );
    assert_eq!([picture.rgba[3], picture.rgba[7]], [255, 0]);
  }
}
