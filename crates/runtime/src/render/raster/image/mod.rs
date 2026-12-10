#[cfg(not(target_os = "macos"))]
pub mod avif;

use anyhow::Context;
use std::io::Cursor;
use std::sync::{Arc, Mutex, PoisonError};

fn fits(width: usize, height: usize) -> bool {
  width <= 16384 && height <= 16384 && width * height <= 64 << 20
}

fn bgra(mut pixels: Vec<u8>, channels: usize) -> Vec<u8> {
  if channels == 4 {
    for pixel in pixels.as_chunks_mut::<4>().0 {
      pixel.swap(0, 2);
    }
    return pixels;
  }
  let mut out = vec![255; pixels.len() / channels * 4];
  let out_pixels = out.as_chunks_mut::<4>().0.iter_mut();
  match channels {
    3 => {
      for (out, &[r, g, b]) in out_pixels.zip(pixels.as_chunks::<3>().0) {
        *out = [b, g, r, 255];
      }
    }
    2 => {
      for (out, &[luma, alpha]) in out_pixels.zip(pixels.as_chunks::<2>().0) {
        *out = [luma, luma, luma, alpha];
      }
    }
    _ => {
      for (out, &luma) in out_pixels.zip(&pixels) {
        *out = [luma, luma, luma, 255];
      }
    }
  }
  out
}

pub fn decode(bytes: &[u8]) -> anyhow::Result<renderer::RenderImage> {
  let (pixels, width, height) = pixels(bytes)?;
  Ok(renderer::RenderImage::new(
    width as u32,
    height as u32,
    pixels,
  ))
}

pub(crate) fn pixels(bytes: &[u8]) -> anyhow::Result<(Vec<u8>, usize, usize)> {
  Ok(match bytes {
    [0xFF, 0xD8, 0xFF, ..] => {
      use zune_jpeg::JpegDecoder;
      use zune_jpeg::zune_core::{colorspace::ColorSpace, options::DecoderOptions};
      let mut decoder = JpegDecoder::new(Cursor::new(bytes));
      decoder.decode_headers()?;
      let (width, height) = decoder.dimensions().context("Invalid JPEG")?;
      anyhow::ensure!(fits(width, height), "Image is too large");
      // zune-jpeg converts only YCbCr to BGRA, and picks the converter when it reads the headers.
      let ycbcr = decoder.input_colorspace() == Some(ColorSpace::YCbCr);
      if ycbcr {
        decoder = JpegDecoder::new_with_options(
          Cursor::new(bytes),
          DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::BGRA),
        );
      }
      let mut pixels = decoder.decode()?;
      if !ycbcr {
        pixels = bgra(pixels, 3);
      }
      // The orientation tag of the first IFD of the EXIF data.
      let orientation = decoder.exif().and_then(|exif| {
        let big = exif.starts_with(b"MM");
        let number = |at: usize, size: usize| {
          let bytes = exif.get(at..at.checked_add(size)?)?;
          Some(bytes.iter().enumerate().fold(0, |value, (index, &byte)| {
            value | usize::from(byte) << (8 * if big { size - 1 - index } else { index })
          }))
        };
        let ifd = number(4, 4)?;
        (0..number(ifd, 2)?)
          .map(|index| ifd + 2 + index * 12)
          .find(|&at| number(at, 2) == Some(0x112))
          .and_then(|at| number(at + 8, 2))
      });
      match orientation {
        Some(orientation @ 2..=8) => {
          let mut turned = vec![0; pixels.len()];
          let (source, target) = (pixels.as_chunks::<4>().0, turned.as_chunks_mut::<4>().0);
          let stride = if orientation >= 5 { height } else { width };
          for y in 0..height {
            for x in 0..width {
              let (left, top) = match orientation {
                2 => (width - 1 - x, y),
                3 => (width - 1 - x, height - 1 - y),
                4 => (x, height - 1 - y),
                5 => (y, x),
                6 => (height - 1 - y, x),
                7 => (height - 1 - y, width - 1 - x),
                _ => (y, width - 1 - x),
              };
              target[top * stride + left] = source[y * width + x];
            }
          }
          if orientation >= 5 {
            (turned, height, width)
          } else {
            (turned, width, height)
          }
        }
        _ => (pixels, width, height),
      }
    }
    [0x89, b'P', b'N', b'G', ..] => {
      let mut decoder = png::Decoder::new(Cursor::new(bytes));
      decoder.set_transformations(png::Transformations::normalize_to_color8());
      let mut reader = decoder.read_info()?;
      let (width, height) = reader.info().size();
      let (width, height) = (width as usize, height as usize);
      anyhow::ensure!(fits(width, height), "Image is too large");
      let mut pixels = vec![0; reader.output_buffer_size().context("Image is too large")?];
      let frame = reader.next_frame(&mut pixels)?;
      pixels.truncate(frame.buffer_size());
      (bgra(pixels, frame.color_type.samples()), width, height)
    }
    [b'G', b'I', b'F', b'8', ..] => {
      let mut options = gif::DecodeOptions::new();
      options.set_color_output(gif::ColorOutput::RGBA);
      options.set_memory_limit(gif::MemoryLimit::Bytes(
        const { std::num::NonZeroU64::new(256 << 20).unwrap() },
      ));
      let mut decoder = options.read_info(bytes)?;
      let (width, height) = (decoder.width() as usize, decoder.height() as usize);
      anyhow::ensure!(fits(width, height), "Image is too large");
      let frame = decoder.read_next_frame()?.context("Empty GIF")?;
      let mut pixels = vec![0; width * height * 4];
      let left = (frame.left as usize).min(width);
      let (top, columns) = (frame.top as usize, frame.width as usize);
      let row = columns.min(width - left) * 4;
      for y in 0..(frame.height as usize).min(height.saturating_sub(top)) {
        let at = ((top + y) * width + left) * 4;
        pixels[at..at + row].copy_from_slice(&frame.buffer[y * columns * 4..][..row]);
      }
      (bgra(pixels, 4), width, height)
    }
    #[cfg(target_os = "macos")]
    _ => {
      type Image = (Vec<u8>, [usize; 2]);
      #[allow(improper_ctypes)]
      unsafe extern "C" {
        fn omapp_image_decode(
          bytes: *const u8,
          length: usize,
          allocate: extern "C" fn(&mut Image, usize, usize) -> *mut u8,
          image: &mut Image,
        ) -> bool;
      }
      extern "C" fn allocate(image: &mut Image, width: usize, height: usize) -> *mut u8 {
        if !fits(width, height) {
          return std::ptr::null_mut();
        }
        *image = (vec![0; width * height * 4], [width, height]);
        image.0.as_mut_ptr()
      }
      let mut image = Image::default();
      anyhow::ensure!(
        unsafe { omapp_image_decode(bytes.as_ptr(), bytes.len(), allocate, &mut image) },
        "Unsupported or too large image"
      );
      let (mut pixels, [width, height]) = image;
      for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha != 0 && alpha != 255 {
          for value in &mut pixel[..3] {
            *value = ((u32::from(*value) * 255 + alpha / 2) / alpha) as u8;
          }
        }
      }
      (pixels, width, height)
    }
    #[cfg(not(target_os = "macos"))]
    _ => {
      let mut limits = image::Limits::default();
      limits.max_image_width = Some(16384);
      limits.max_image_height = Some(16384);
      limits.max_alloc = Some(256 * 1024 * 1024);
      let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
      let image = if reader.format() == Some(image::ImageFormat::Avif) {
        avif::decode_avif(bytes, limits)?
      } else {
        reader.limits(limits);
        reader.decode()?.into_rgba8()
      };
      let (width, height) = image.dimensions();
      (bgra(image.into_raw(), 4), width as usize, height as usize)
    }
  })
}

// png's default level and its adaptive filter are several times slower than these, and
// `capturePage()` and `toDataURL()` encode a whole frame per call.
// Gives PNG for types other than JPEG and WebP, as browsers do. The WebP encoder is lossless only.
pub(crate) fn encode(
  image: &tiny_skia::Pixmap,
  mime: &str,
  quality: f64,
) -> anyhow::Result<(Vec<u8>, &'static str)> {
  use image::{ExtendedColorType, ImageEncoder, codecs};
  let (width, height) = (image.width(), image.height());
  let mut bytes = Vec::new();
  if mime == "image/jpeg" {
    // Premultiplied colors without alpha put transparent pixels on black, as in Chrome.
    let rgb: Vec<u8> = (image.data().as_chunks::<4>().0.iter())
      .flat_map(|&[red, green, blue, _]| [red, green, blue])
      .collect();
    codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, (quality * 100.).round().max(1.) as u8)
      .write_image(&rgb, width, height, ExtendedColorType::Rgb8)?;
    return Ok((bytes, "image/jpeg"));
  }
  let mut straight = image.data().to_vec();
  for (pixel, out) in (image.pixels().iter()).zip(straight.as_chunks_mut::<4>().0) {
    if pixel.alpha() != 255 {
      let color = pixel.demultiply();
      *out = [color.red(), color.green(), color.blue(), color.alpha()];
    }
  }
  if mime == "image/webp" {
    codecs::webp::WebPEncoder::new_lossless(&mut bytes).write_image(
      &straight,
      width,
      height,
      ExtendedColorType::Rgba8,
    )?;
    return Ok((bytes, "image/webp"));
  }
  let mut encoder = png::Encoder::new(&mut bytes, width, height);
  encoder.set_color(png::ColorType::Rgba);
  encoder.set_depth(png::BitDepth::Eight);
  encoder.set_compression(png::Compression::Fast);
  encoder.set_filter(png::Filter::Sub);
  encoder.write_header()?.write_image_data(&straight)?;
  Ok((bytes, "image/png"))
}

pub(crate) fn decode_later(job: Box<dyn FnOnce() + Send>) {
  type Job = Box<dyn FnOnce() + Send>;
  static JOBS: Mutex<(std::collections::VecDeque<Job>, usize)> =
    Mutex::new((std::collections::VecDeque::new(), 0));
  let mut jobs = JOBS.lock().unwrap_or_else(PoisonError::into_inner);
  jobs.0.push_back(job);
  if jobs.1 < 2
    && std::thread::Builder::new()
      .name("omapp-image".into())
      .spawn(|| {
        while let Some(job) = {
          let mut jobs = JOBS.lock().unwrap_or_else(PoisonError::into_inner);
          let job = jobs.0.pop_front();
          jobs.1 -= usize::from(job.is_none());
          job
        } {
          job();
        }
      })
      .is_ok()
  {
    jobs.1 += 1;
  }
}

pub(crate) fn url_file(
  source: &str,
  base: Option<&url::Url>,
  assets: &std::collections::HashMap<String, std::path::PathBuf>,
) -> Option<std::path::PathBuf> {
  let source = source.trim().trim_matches(['"', '\'']);
  data_file(source).or_else(|| {
    let base = base?;
    let url = base.join(source).ok()?;
    match url.scheme() {
      "http" | "https" => Some(String::from(url).into()),
      _ => crate::bundle::local_path(assets, base, &url),
    }
  })
}

// The files of remote URLs stay in memory after their download, like `data:` URLs: the most recent ones, up to 64 MB.
// A failed download is `None`.
type Remote = (
  rustc_hash::FxHashMap<String, (Option<Arc<[u8]>>, u64)>,
  u64,
  usize,
);
static REMOTE: Mutex<Option<Remote>> = Mutex::new(None);

// The URL of a path that `url_file()` made for a remote file.
pub(crate) fn remote(path: &std::path::Path) -> Option<&str> {
  path
    .to_str()
    .filter(|path| path.starts_with("http://") || path.starts_with("https://"))
}

// Runs `job` on an image thread when `read()` has the file of `path`: at once, or after the download of a remote file.
pub(crate) fn read_later(path: &std::path::Path, job: Box<dyn FnOnce() + Send>) {
  let Some(url) = remote(path).filter(|url| {
    let files = REMOTE.lock().unwrap_or_else(PoisonError::into_inner);
    !(files.as_ref())
      .is_some_and(|(files, ..)| files.get(*url).is_some_and(|file| file.0.is_some()))
  }) else {
    return decode_later(job);
  };
  let url = url.to_owned();
  crate::web::download_later(url.clone(), "image", 64 << 20, move |result| {
    if let Err(error) = &result {
      eprintln!("omapp: CSS image {url}: {error:#}");
    }
    let file: Option<Arc<[u8]>> = result.ok().map(Into::into);
    let size = file.as_ref().map_or(0, |file| file.len());
    let mut files = REMOTE.lock().unwrap_or_else(PoisonError::into_inner);
    let (files, tick, bytes) = files.get_or_insert_default();
    *tick += 1;
    *bytes -= (files.remove(&url)).map_or(0, |(file, _)| file.map_or(0, |file| file.len()));
    while *bytes + size > 64 << 20
      && let Some(oldest) =
        (files.iter().min_by_key(|(_, (_, used))| *used)).map(|(url, _)| url.clone())
    {
      *bytes -= (files.remove(&oldest)).map_or(0, |(file, _)| file.map_or(0, |file| file.len()));
    }
    *bytes += size;
    files.insert(url, (file, *tick));
    decode_later(job);
  });
}

// A `data:` URL stays in memory under a short name, so boxes that build again on each frame cost a hash, and its
// payload decodes on the decode thread. The most recent URLs stay, up to 256 of them and 64 MB.
type DataUrls = (rustc_hash::FxHashMap<u64, (Arc<str>, u64)>, u64, usize);
static DATA_URLS: Mutex<Option<DataUrls>> = Mutex::new(None);
pub(crate) const DATA_PREFIX: &str = "omapp-data:";

pub(crate) fn data_file(url: &str) -> Option<std::path::PathBuf> {
  use std::hash::BuildHasher;
  url.strip_prefix("data:")?.split_once(',')?;
  let key = rustc_hash::FxBuildHasher.hash_one(url);
  let mut urls = DATA_URLS.lock().unwrap_or_else(PoisonError::into_inner);
  let (urls, tick, bytes) = urls.get_or_insert_default();
  *tick += 1;
  match urls.get_mut(&key) {
    Some((known, _)) if **known != *url => return None,
    Some((_, used)) => *used = *tick,
    None => {
      while !urls.is_empty() && (urls.len() >= 256 || *bytes + url.len() > 64 << 20) {
        let oldest = *urls.iter().min_by_key(|(_, (_, used))| *used)?.0;
        *bytes -= urls.remove(&oldest).map_or(0, |(url, _)| url.len());
      }
      *bytes += url.len();
      urls.insert(key, (url.into(), *tick));
    }
  }
  Some(format!("{DATA_PREFIX}{key:016x}").into())
}

// The bytes of a file, of a `data:` URL that `data_file()` named, or of a remote file that `read_later()` downloaded.
pub(crate) fn read(path: &std::path::Path) -> anyhow::Result<Vec<u8>> {
  if let Some(url) = remote(path) {
    let mut files = REMOTE.lock().unwrap_or_else(PoisonError::into_inner);
    let (files, tick, _) = files.get_or_insert_default();
    *tick += 1;
    let (file, used) = files.get_mut(url).context("Image data is gone")?;
    *used = *tick;
    return Ok(file.as_deref().context("Image is not downloaded")?.into());
  }
  let Some(key) = path
    .to_str()
    .and_then(|path| path.strip_prefix(DATA_PREFIX))
  else {
    anyhow::ensure!(
      std::fs::metadata(path)?.len() <= 64 * 1024 * 1024,
      "Image is too large"
    );
    return Ok(std::fs::read(path)?);
  };
  let url = DATA_URLS
    .lock()
    .unwrap_or_else(PoisonError::into_inner)
    .as_ref()
    .and_then(|(urls, ..)| Some(urls.get(&u64::from_str_radix(key, 16).ok()?)?.0.clone()))
    .context("Image data is gone")?;
  let (header, payload) = url
    .strip_prefix("data:")
    .and_then(|url| url.split_once(','))
    .context("Invalid data URL")?;
  if header.ends_with(";base64") {
    return Ok(base64::Engine::decode(
      &base64::engine::general_purpose::STANDARD,
      payload.trim(),
    )?);
  }
  let input = payload.as_bytes();
  let mut bytes = Vec::with_capacity(input.len());
  let mut index = 0;
  while index < input.len() {
    let hex = (input[index] == b'%')
      .then(|| input.get(index + 1..index + 3))
      .flatten()
      .and_then(|hex| std::str::from_utf8(hex).ok())
      .and_then(|hex| u8::from_str_radix(hex, 16).ok());
    bytes.push(hex.unwrap_or(input[index]));
    index += if hex.is_some() { 3 } else { 1 };
  }
  Ok(bytes)
}

#[cfg(test)]
mod tests {
  #[test]
  fn remote_urls_are_files_that_read_after_their_download() {
    let base = url::Url::parse("omapp:///index.html").unwrap();
    let path = super::url_file(
      "'https://example.com/a.png'",
      Some(&base),
      &Default::default(),
    );
    let path = path.unwrap();
    assert_eq!(super::remote(&path), Some("https://example.com/a.png"));
    assert!(super::read(&path).is_err());
    assert!(super::url_file("ftp://example.com/a.png", Some(&base), &Default::default()).is_none());
  }

  #[test]
  fn data_urls_stay_in_memory_and_the_oldest_leave() {
    let first = super::data_file("data:text/plain;base64,aGk=").unwrap();
    assert_eq!(super::read(&first).unwrap(), b"hi");
    let svg = super::data_file("data:image/svg+xml,%3Csvg%3E").unwrap();
    assert_eq!(super::read(&svg).unwrap(), b"<svg>");
    for index in 0..300 {
      super::data_file(&format!("data:,{index}")).unwrap();
    }
    assert!(super::read(&first).is_err());
    assert_eq!(
      super::read(&super::data_file("data:,299").unwrap()).unwrap(),
      b"299"
    );
  }
}
