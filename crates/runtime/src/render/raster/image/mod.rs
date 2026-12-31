#[cfg(not(target_os = "macos"))]
pub mod avif;

use crate::web::net::scheme;
use anyhow::Context;
use std::io::Cursor;
use std::sync::{Arc, Mutex, PoisonError};

pub(crate) fn fits(width: usize, height: usize) -> bool {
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
  let (mut pixels, width, height, profile) = pixels(bytes)?;
  let p3 = profile.is_some_and(|profile| display_p3(&mut pixels, &profile));
  let image = renderer::RenderImage::new(width as u32, height as u32, pixels);
  Ok(if p3 { image.display_p3() } else { image })
}

// Converts straight BGRA pixels of an RGB color profile to Display P3, which the window draws in on a wide-gamut
// screen and converts from on others. False for sRGB, which needs no work, and for other profiles.
fn display_p3(pixels: &mut [u8], profile: &moxcms::ColorProfile) -> bool {
  let srgb = moxcms::ColorProfile::new_srgb();
  let near = |a: moxcms::Xyzd, b: moxcms::Xyzd| {
    (a.x - b.x).abs() + (a.y - b.y).abs() + (a.z - b.z).abs() < 0.003
  };
  if profile.color_space != moxcms::DataColorSpace::Rgb
    || near(profile.red_colorant, srgb.red_colorant)
      && near(profile.green_colorant, srgb.green_colorant)
      && near(profile.blue_colorant, srgb.blue_colorant)
  {
    return false;
  }
  let Ok(transform) = profile.create_transform_8bit(
    moxcms::Layout::Rgba,
    &moxcms::ColorProfile::new_display_p3(),
    moxcms::Layout::Rgba,
    moxcms::TransformOptions::default(),
  ) else {
    return false;
  };
  let swap = |pixels: &mut [u8]| {
    for pixel in pixels.as_chunks_mut::<4>().0 {
      pixel.swap(0, 2);
    }
  };
  swap(pixels);
  let mut out = vec![0; pixels.len()];
  let done = transform.transform(pixels, &mut out).is_ok();
  if done {
    pixels.copy_from_slice(&out);
  }
  swap(pixels);
  done
}

// The orientation of the first IFD of EXIF data, 1 to 8.
fn orientation(exif: &[u8]) -> Option<usize> {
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
}

// Turns and mirrors pixels as an EXIF orientation says.
fn orient(
  pixels: Vec<u8>,
  width: usize,
  height: usize,
  orientation: Option<usize>,
) -> (Vec<u8>, usize, usize) {
  let Some(orientation @ 2..=8) = orientation else {
    return (pixels, width, height);
  };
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
  match orientation >= 5 {
    true => (turned, height, width),
    false => (turned, width, height),
  }
}

// The later frames of an animated image, and how long the first frame shows.
pub type Animated = Option<(Frames, std::time::Duration)>;

// Chrome shows frames of 10 ms or less for 100 ms, as Firefox and Safari do.
fn delay(ms: u32) -> std::time::Duration {
  std::time::Duration::from_millis(if ms <= 10 { 100 } else { ms.into() })
}

enum Decoder {
  // The decoder, and the buffer of a frame.
  Gif(Box<gif::Decoder<Cursor<Arc<[u8]>>>>, Vec<u8>),
  // The decoder, the buffer of a frame, and whether the image for plain decoders is left out.
  Png(Box<png::Reader<Cursor<Arc<[u8]>>>>, Vec<u8>, bool),
  Webp(Box<image_webp::WebPDecoder<Cursor<Arc<[u8]>>>>, Vec<u8>),
}

// A decoder at the first frame, the size and the number of plays, 0 for no end. `None` for an image with one frame.
fn open(bytes: &Arc<[u8]>) -> anyhow::Result<Option<(Decoder, [usize; 2], u32)>> {
  let gif = |skip| {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    options.skip_frame_decoding(skip);
    options.set_memory_limit(gif::MemoryLimit::Bytes(
      const { std::num::NonZeroU64::new(256 << 20).unwrap() },
    ));
    options.read_info(Cursor::new(bytes.clone()))
  };
  Ok(Some(match &bytes[..] {
    [b'G', b'I', b'F', b'8', ..] => {
      // A GIF tells its frame count and its plays only as it is read, so read past the first frame without a decode.
      // A file that ends early or has no trailer shows as a still image when it has no two whole frames.
      let mut scan = gif(true)?;
      if !matches!(scan.read_next_frame(), Ok(Some(_)))
        || !matches!(scan.read_next_frame(), Ok(Some(_)))
      {
        return Ok(None);
      }
      let plays = match scan.repeat() {
        gif::Repeat::Infinite => 0,
        // The count of the file is the plays after the first.
        gif::Repeat::Finite(count) => u32::from(count) + 1,
      };
      let decoder = gif(false)?;
      let size = [decoder.width(), decoder.height()].map(usize::from);
      (Decoder::Gif(Box::new(decoder), Vec::new()), size, plays)
    }
    [0x89, b'P', b'N', b'G', ..] => {
      let mut decoder = png::Decoder::new(Cursor::new(bytes.clone()));
      decoder.set_transformations(png::Transformations::normalize_to_color8());
      let reader = decoder.read_info()?;
      let Some(control) =
        (reader.info().animation_control).filter(|control| control.num_frames > 1)
      else {
        return Ok(None);
      };
      let (width, height) = reader.info().size();
      anyhow::ensure!(fits(width as usize, height as usize), "Image is too large");
      let plain = reader.info().frame_control.is_none();
      let buffer = vec![0; reader.output_buffer_size().context("Image is too large")?];
      let size = [width as usize, height as usize];
      (
        Decoder::Png(Box::new(reader), buffer, plain),
        size,
        control.num_plays,
      )
    }
    [
      b'R',
      b'I',
      b'F',
      b'F',
      _,
      _,
      _,
      _,
      b'W',
      b'E',
      b'B',
      b'P',
      ..,
    ] => {
      let mut decoder = image_webp::WebPDecoder::new(Cursor::new(bytes.clone()))?;
      if !decoder.is_animated() || decoder.num_frames() < 2 {
        return Ok(None);
      }
      // Browsers clear to transparent, not to the background color of the file.
      decoder.set_background_color([0; 4])?;
      let (width, height) = decoder.dimensions();
      anyhow::ensure!(fits(width as usize, height as usize), "Image is too large");
      let plays = match decoder.loop_count() {
        image_webp::LoopCount::Forever => 0,
        image_webp::LoopCount::Times(times) => times.get().into(),
      };
      let buffer = vec![0; decoder.output_buffer_size().context("Image is too large")?];
      let size = [width as usize, height as usize];
      (Decoder::Webp(Box::new(decoder), buffer), size, plays)
    }
    _ => return Ok(None),
  }))
}

// The frames of an animated GIF, PNG or WebP. They decode one at a time into one canvas, so an animation keeps a few
// frames in memory, not all of them.
pub struct Frames {
  bytes: Arc<[u8]>,
  decoder: Decoder,
  size: [usize; 2],
  // Straight BGRA.
  canvas: Vec<u8>,
  // The area of the last frame before it, which comes back after it.
  saved: Vec<u8>,
  // The area of the last frame, and what goes there before the next frame: 0 stays, 1 clears, 2 comes back.
  dispose: ([usize; 4], u8),
  // The number of plays, 0 for no end, and the plays done.
  plays: u32,
  played: u32,
  stream: [u64; 2],
}

impl Frames {
  // `None` for an image with one frame.
  pub(crate) fn new(bytes: Arc<[u8]>) -> anyhow::Result<Option<Self>> {
    let Some((decoder, size, plays)) = open(&bytes)? else {
      return Ok(None);
    };
    anyhow::ensure!(fits(size[0], size[1]), "Image is too large");
    Ok(Some(Self {
      bytes,
      decoder,
      size,
      canvas: vec![0; size[0] * size[1] * 4],
      saved: Vec::new(),
      dispose: ([0; 4], 0),
      plays,
      played: 0,
      stream: [renderer::Stream::new_id(), 0],
    }))
  }

  // Draws the next frame of this play into the canvas: its delay in ms and the area that changed. `None` at the end.
  fn step(&mut self) -> anyhow::Result<Option<(u32, [usize; 4])>> {
    let [width, height] = self.size;
    let ([left, top, columns, rows], kind) = self.dispose;
    let mut changed = [left, top, left + columns, top + rows];
    match kind {
      1 => {
        for y in top..top + rows {
          self.canvas[(y * width + left) * 4..][..columns * 4].fill(0);
        }
      }
      2 if !self.saved.is_empty() => {
        for (y, row) in (top..).zip(self.saved.chunks_exact(columns * 4)) {
          self.canvas[(y * width + left) * 4..][..columns * 4].copy_from_slice(row);
        }
      }
      _ => changed = [0; 4],
    }
    let first = self.stream[1] == 0;
    let (area, dispose, blend, ms, frame, samples) = match &mut self.decoder {
      Decoder::Gif(decoder, buffer) => {
        let Some(frame) = decoder.next_frame_info()? else {
          return Ok(None);
        };
        let area = [frame.left, frame.top, frame.width, frame.height].map(usize::from);
        let dispose = match frame.dispose {
          gif::DisposalMethod::Background => 1,
          gif::DisposalMethod::Previous => 2,
          _ => 0,
        };
        let ms = u32::from(frame.delay) * 10;
        buffer.resize(decoder.buffer_size(), 0);
        decoder.read_into_buffer(buffer)?;
        // GIF pixels are opaque or clear, so a clear pixel keeps the canvas.
        (area, dispose, true, ms, &buffer[..], 4)
      }
      Decoder::Png(reader, buffer, plain) => {
        if std::mem::take(plain) {
          reader.next_frame(buffer)?;
        }
        let Ok(output) = reader.next_frame(buffer) else {
          return Ok(None);
        };
        let control = reader.info().frame_control.unwrap_or_default();
        let area = [
          control.x_offset,
          control.y_offset,
          control.width,
          control.height,
        ]
        .map(|value| value as usize);
        let dispose = match control.dispose_op {
          // The first frame has no canvas before it to go back to.
          png::DisposeOp::Previous if !first => 2,
          png::DisposeOp::Previous | png::DisposeOp::Background => 1,
          png::DisposeOp::None => 0,
        };
        let ms = match control.delay_den {
          0 => u32::from(control.delay_num) * 10,
          den => u32::from(control.delay_num) * 1000 / u32::from(den),
        };
        let blend = control.blend_op == png::BlendOp::Over;
        let samples = output.color_type.samples();
        (area, dispose, blend, ms, &buffer[..], samples)
      }
      Decoder::Webp(decoder, buffer) => {
        let Ok(ms) = decoder.read_frame(buffer) else {
          return Ok(None);
        };
        let samples = if decoder.has_alpha() { 4 } else { 3 };
        ([0, 0, width, height], 0, false, ms, &buffer[..], samples)
      }
    };
    // A GIF frame can lie past the canvas.
    let stride = area[2];
    let [left, top] = [area[0].min(width), area[1].min(height)];
    let [columns, rows] = [area[2].min(width - left), area[3].min(height - top)];
    // Only the area of the frame comes back.
    self.saved.clear();
    if dispose == 2 {
      for y in top..top + rows {
        self
          .saved
          .extend_from_slice(&self.canvas[(y * width + left) * 4..][..columns * 4]);
      }
    }
    for y in 0..rows {
      let source = &frame[y * stride * samples..][..columns * samples];
      let target = &mut self.canvas[((top + y) * width + left) * 4..][..columns * 4];
      for (out, pixel) in
        (target.as_chunks_mut::<4>().0.iter_mut()).zip(source.chunks_exact(samples))
      {
        let [r, g, b, a] = match *pixel {
          [r, g, b, a] => [r, g, b, a],
          [r, g, b] => [r, g, b, 255],
          [l, a] => [l, l, l, a],
          [l] => [l, l, l, 255],
          _ => [0; 4],
        };
        if !blend || a == 255 || out[3] == 0 {
          if !blend || a != 0 {
            *out = [b, g, r, a];
          }
        } else if a != 0 {
          // Straight alpha over straight alpha.
          let (a, under) = (u32::from(a), u32::from(out[3]) * (255 - u32::from(a)) / 255);
          let total = a + under;
          let mix =
            |top: u8, bottom: u8| ((u32::from(top) * a + u32::from(bottom) * under) / total) as u8;
          *out = [mix(b, out[0]), mix(g, out[1]), mix(r, out[2]), total as u8];
        }
      }
    }
    self.dispose = ([left, top, columns, rows], dispose);
    let area = [left, top, left + columns, top + rows];
    let changed = match changed == [0; 4] {
      true => area,
      false => [
        changed[0].min(area[0]),
        changed[1].min(area[1]),
        changed[2].max(area[2]),
        changed[3].max(area[3]),
      ],
    };
    Ok(Some((ms, changed)))
  }

  // The next frame and how long it shows: after the end of a play, the first frame of the next. `None` when the last
  // play ended or the file is broken there. `spare` is the buffer of an old frame.
  pub fn next(&mut self, spare: Vec<u8>) -> Option<(renderer::RenderImage, std::time::Duration)> {
    let mut restarted = false;
    let (ms, changed) = loop {
      match self.step() {
        Ok(Some(frame)) => break frame,
        // A file that ends early ends the play at the last whole frame.
        Ok(None) | Err(_) if !restarted && self.stream[1] > 0 => {
          self.played += 1;
          if self.plays != 0 && self.played >= self.plays {
            return None;
          }
          match &mut self.decoder {
            Decoder::Webp(decoder, _) => decoder.reset_animation(),
            _ => self.decoder = open(&self.bytes).ok()??.0,
          }
          restarted = true;
          self.dispose = ([0, 0, self.size[0], self.size[1]], 1);
        }
        _ => return None,
      }
    };
    self.stream[1] += 1;
    let mut bytes = spare;
    bytes.clone_from(&self.canvas);
    let [width, height] = self.size.map(|side| side as u32);
    let image = renderer::RenderImage::new(width, height, bytes).streamed(renderer::Stream {
      id: self.stream[0],
      frame: self.stream[1],
      changed: changed.map(|side| side as u32),
    });
    Some((image, delay(ms)))
  }
}

// The decoder of an animation and the next frame, which an image thread decodes while the frame before shows.
#[derive(Default)]
struct Next {
  frames: Option<Frames>,
  ready: Option<(renderer::RenderImage, std::time::Duration)>,
  ended: bool,
  spare: Vec<u8>,
  // The window that waits for a late frame.
  wake: Option<renderer::Refresher>,
}

fn decode_next(next: &Arc<Mutex<Next>>) {
  let next = next.clone();
  decode_later(Box::new(move || {
    let lock = || next.lock().unwrap_or_else(PoisonError::into_inner);
    let (frames, spare) = {
      let mut next = lock();
      (next.frames.take(), std::mem::take(&mut next.spare))
    };
    let Some(mut frames) = frames else {
      return;
    };
    let frame = frames.next(spare);
    let mut next = lock();
    next.ended = frame.is_none();
    (next.ready, next.frames) = (frame, (!next.ended).then_some(frames));
    if let Some(wake) = next.wake.take() {
      wake.refresh(false);
    }
  }));
}

// An animated image: the frame that shows, and the time of the next. Frames change only while a box draws the image,
// so an image out of view or in a hidden window costs no work. Boxes with the same image share it.
pub(crate) struct Animation {
  next: Arc<Mutex<Next>>,
  frame: std::cell::RefCell<Arc<renderer::RenderImage>>,
  // How long the frame shows, and when the next shows, from the first draw.
  delay: std::cell::Cell<std::time::Duration>,
  due: std::cell::Cell<Option<std::time::Instant>>,
  timer: std::cell::RefCell<Option<(std::time::Instant, renderer::Timer)>>,
}

impl Animation {
  pub(crate) fn new(
    frame: Arc<renderer::RenderImage>,
    delay: std::time::Duration,
    frames: Frames,
  ) -> Self {
    let next = Arc::new(Mutex::new(Next {
      frames: Some(frames),
      ..Default::default()
    }));
    decode_next(&next);
    Self {
      next,
      frame: frame.into(),
      delay: delay.into(),
      due: None.into(),
      timer: None.into(),
    }
  }

  pub(crate) fn frame(&self) -> Arc<renderer::RenderImage> {
    self.frame.borrow().clone()
  }

  pub(crate) fn shows(&self, image: &Arc<renderer::RenderImage>) -> bool {
    Arc::ptr_eq(&self.frame.borrow(), image)
  }

  // The frame to draw now. It wakes the window for the next frame.
  pub(crate) fn show(&self, window: &mut renderer::Window) -> Arc<renderer::RenderImage> {
    use std::time::{Duration, Instant};
    let now = Instant::now();
    let mut next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
    if next.ended && next.ready.is_none() {
      self.timer.take();
      return self.frame.borrow().clone();
    }
    window.paint_volatile();
    let mut due = self.due.get().unwrap_or(now + self.delay.get());
    // A timer can fire just before its time.
    if now + Duration::from_millis(2) >= due {
      match next.ready.take() {
        Some((image, delay)) => {
          let old = self.frame.replace(Arc::new(image));
          self.delay.set(delay);
          // A late frame moves the clock, so the frames after it do not hurry.
          due = (due + delay).max(now + delay / 2);
          window.release_image(old.clone());
          if let Ok(old) = Arc::try_unwrap(old) {
            next.spare = old.into_bytes();
          }
          if !next.ended {
            drop(next);
            decode_next(&self.next);
          }
        }
        // The decode is late: it draws the window when it is done.
        None => next.wake = Some(window.refresher()),
      }
    }
    self.due.set(Some(due));
    let mut timer = self.timer.borrow_mut();
    if timer.as_ref().is_none_or(|(at, _)| *at != due) {
      let wait = due.saturating_duration_since(now);
      *timer = Some((due, window.timer(wait, |window, _| window.refresh())));
    }
    self.frame.borrow().clone()
  }
}

// The first frame of an image, and the decoder of the later frames of an animated GIF, PNG or WebP with how long the
// first frame shows.
pub fn decode_frames(
  bytes: Arc<[u8]>,
) -> anyhow::Result<(renderer::RenderImage, Option<(Frames, std::time::Duration)>)> {
  if let Ok(Some(mut frames)) = Frames::new(bytes.clone())
    && let Some((first, delay)) = frames.next(Vec::new())
  {
    return Ok((first, Some((frames, delay))));
  }
  Ok((decode(&bytes)?, None))
}

// The natural size of a still JPEG, PNG or WebP from its headers, with no decode. `None` for other images and for
// animations.
pub fn probe(bytes: &[u8]) -> Option<[u32; 2]> {
  let ([width, height], turn) = match bytes {
    [0xFF, 0xD8, 0xFF, ..] => {
      let mut decoder = zune_jpeg::JpegDecoder::new(Cursor::new(bytes));
      decoder.decode_headers().ok()?;
      let (width, height) = decoder.dimensions()?;
      (
        [width, height],
        decoder.exif().and_then(|exif| orientation(exif)),
      )
    }
    [0x89, b'P', b'N', b'G', ..] => {
      let reader = png::Decoder::new(Cursor::new(bytes)).read_info().ok()?;
      let info = reader.info();
      if info
        .animation_control
        .is_some_and(|control| control.num_frames > 1)
      {
        return None;
      }
      let (width, height) = info.size();
      let turn = info.exif_metadata.as_deref().and_then(orientation);
      ([width as usize, height as usize], turn)
    }
    [
      b'R',
      b'I',
      b'F',
      b'F',
      _,
      _,
      _,
      _,
      b'W',
      b'E',
      b'B',
      b'P',
      ..,
    ] => {
      let decoder = image_webp::WebPDecoder::new(Cursor::new(bytes)).ok()?;
      if decoder.is_animated() {
        return None;
      }
      let (width, height) = decoder.dimensions();
      ([width as usize, height as usize], None)
    }
    _ => return None,
  };
  let size = match turn {
    Some(5..=8) => [height, width],
    _ => [width, height],
  };
  fits(width, height).then(|| size.map(|side| side as u32))
}

// The size to decode an image of `natural` pixels that draws at `want` device pixels: `None` for the natural size,
// when the box is not much smaller or has no size.
pub fn smaller(natural: [u32; 2], want: [u32; 2]) -> Option<[u32; 2]> {
  let scale = (0..2)
    .filter(|&axis| want[axis] > 0 && natural[axis] > 0)
    .map(|axis| want[axis] as f32 / natural[axis] as f32)
    .reduce(f32::max)?;
  (scale <= 0.5).then(|| natural.map(|side| ((side as f32 * scale).ceil() as u32).max(1)))
}

// The image of a file, at about `want` device pixels when that is much smaller than the image, with its natural size
// and the later frames of an animation, which keeps its natural size.
pub fn decode_at(
  bytes: Arc<[u8]>,
  want: [u32; 2],
) -> anyhow::Result<(renderer::RenderImage, [u32; 2], Animated)> {
  // ImageIO decodes a big JPEG shown small at about its size, with no full image in memory.
  #[cfg(target_os = "macos")]
  if bytes.starts_with(&[0xFF, 0xD8, 0xFF])
    && let Some(natural) = probe(&bytes)
    && let Some(target) = smaller(natural, want)
  {
    let (mut image, mut p3) = (Image::default(), false);
    let side = target[0].max(target[1]) as usize;
    if unsafe {
      omapp_image_thumbnail(
        bytes.as_ptr(),
        bytes.len(),
        side,
        true,
        allocate,
        &mut image,
        &mut p3,
      )
    } {
      let (pixels, [width, height]) = image;
      let image = renderer::RenderImage::new(width as u32, height as u32, pixels);
      return Ok((if p3 { image.display_p3() } else { image }, natural, None));
    }
  }
  let (image, frames) = decode_frames(bytes)?;
  let natural = [image.size().width as u32, image.size().height as u32];
  Ok(match smaller(natural, want).filter(|_| frames.is_none()) {
    Some(size) => (shrink(&image, size), natural, None),
    None => (image, natural, frames),
  })
}

pub(crate) fn shrink(
  image: &renderer::RenderImage,
  [width, height]: [u32; 2],
) -> renderer::RenderImage {
  let natural = [image.size().width as u32, image.size().height as u32];
  // Each pixel is the mean of the pixels it covers, weighted by alpha.
  let [from_width, from_height] = natural.map(|side| side as usize);
  let (source, [width, height]) = (image.bytes(), [width as usize, height as usize]);
  let mut sums = vec![[0u64; 4]; width];
  let mut columns = vec![0u64; width];
  for x in 0..from_width {
    columns[x * width / from_width] += 1;
  }
  let mut out = vec![0; width * height * 4];
  let (mut y, mut ty) = (0, 0);
  while ty < height {
    let end = ((ty + 1) * from_height).div_ceil(height).min(from_height);
    sums.fill([0; 4]);
    let rows = end - y;
    for row in y..end {
      let line = &source[row * from_width * 4..][..from_width * 4];
      for (x, &[b, g, r, a]) in line.as_chunks::<4>().0.iter().enumerate() {
        let sum = &mut sums[x * width / from_width];
        let a = u64::from(a);
        sum[0] += u64::from(b) * a;
        sum[1] += u64::from(g) * a;
        sum[2] += u64::from(r) * a;
        sum[3] += a;
      }
    }
    let target = out[ty * width * 4..].as_chunks_mut::<4>().0;
    for ((&[b, g, r, a], out), columns) in sums.iter().zip(target).zip(&columns) {
      let count = rows as u64 * columns;
      *out = match a {
        0 => [0; 4],
        a => [b / a, g / a, r / a, a / count].map(|value| value.min(255) as u8),
      };
    }
    (y, ty) = (end, ty + 1);
  }
  let small = renderer::RenderImage::new(width as u32, height as u32, out);
  if image.is_display_p3() {
    small.display_p3()
  } else {
    small
  }
}

#[cfg(target_os = "macos")]
type Image = (Vec<u8>, [usize; 2]);

#[cfg(target_os = "macos")]
#[allow(improper_ctypes)]
unsafe extern "C" {
  fn omapp_image_decode(
    bytes: *const u8,
    length: usize,
    allocate: extern "C" fn(&mut Image, usize, usize) -> *mut u8,
    image: &mut Image,
  ) -> bool;
  fn omapp_image_thumbnail(
    bytes: *const u8,
    length: usize,
    side: usize,
    turn: bool,
    allocate: extern "C" fn(&mut Image, usize, usize) -> *mut u8,
    image: &mut Image,
    p3: &mut bool,
  ) -> bool;
}

#[cfg(target_os = "macos")]
extern "C" fn allocate(image: &mut Image, width: usize, height: usize) -> *mut u8 {
  if !fits(width, height) {
    return std::ptr::null_mut();
  }
  *image = (vec![0; width * height * 4], [width, height]);
  image.0.as_mut_ptr()
}

// Straight BGRA pixels, their size and their color profile.
pub(crate) fn pixels(
  bytes: &[u8],
) -> anyhow::Result<(Vec<u8>, usize, usize, Option<moxcms::ColorProfile>)> {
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
      let turn = decoder.exif().and_then(|exif| orientation(exif));
      let (pixels, width, height) = orient(pixels, width, height, turn);
      let profile =
        (decoder.icc_profile()).and_then(|icc| moxcms::ColorProfile::new_from_slice(&icc).ok());
      (pixels, width, height, profile)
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
      let info = reader.info();
      // As in Chrome, the orientation of an `eXIf` chunk applies.
      let turn = info.exif_metadata.as_deref().and_then(orientation);
      let profile = (info.icc_profile.as_deref())
        .and_then(|icc| moxcms::ColorProfile::new_from_slice(icc).ok());
      let pixels = bgra(pixels, frame.color_type.samples());
      let (pixels, width, height) = orient(pixels, width, height, turn);
      (pixels, width, height, profile)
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
      (bgra(pixels, 4), width, height, None)
    }
    #[cfg(target_os = "macos")]
    _ => {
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
      // ImageIO applies the color profile.
      (pixels, width, height, None)
    }
    #[cfg(not(target_os = "macos"))]
    _ => {
      let mut limits = image::Limits::default();
      limits.max_image_width = Some(16384);
      limits.max_image_height = Some(16384);
      limits.max_alloc = Some(256 * 1024 * 1024);
      let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
      let (image, profile, turns) = if reader.format() == Some(image::ImageFormat::Avif) {
        avif::decode_avif(bytes, limits)?
      } else {
        use image::ImageDecoder;
        reader.limits(limits);
        let mut decoder = reader.into_decoder()?;
        let profile = (decoder.icc_profile().ok().flatten())
          .and_then(|icc| moxcms::ColorProfile::new_from_slice(&icc).ok());
        let image = image::DynamicImage::from_decoder(decoder)?.into_rgba8();
        (image, profile, Vec::new())
      };
      let (width, height) = image.dimensions();
      let mut pixels = (bgra(image.into_raw(), 4), width as usize, height as usize);
      for turn in turns {
        pixels = orient(pixels.0, pixels.1, pixels.2, Some(turn));
      }
      (pixels.0, pixels.1, pixels.2, profile)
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
      name if scheme::web(name) || scheme::handled(name) => Some(String::from(url).into()),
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
  path.to_str().filter(|path| {
    path
      .split_once("://")
      .is_some_and(|(name, _)| scheme::web(name) || scheme::handled(name))
  })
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
  let mut payload: Vec<u8> = percent_encoding::percent_decode_str(payload).collect();
  if !(header.rsplit_once(';'))
    .is_some_and(|(_, end)| end.trim_start().eq_ignore_ascii_case("base64"))
  {
    return Ok(payload);
  }
  // Browsers allow whitespace and omitted padding, but reject partial padding.
  use base64::{alphabet, engine::*};
  const FORGIVING: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new()
      .with_decode_allow_trailing_bits(true)
      .with_decode_padding_mode(DecodePaddingMode::Indifferent),
  );
  payload.retain(|byte| !byte.is_ascii_whitespace());
  anyhow::ensure!(
    payload.len().is_multiple_of(4) || !payload.ends_with(b"="),
    "Invalid base64 padding"
  );
  Ok(FORGIVING.decode(payload)?)
}

#[cfg(test)]
mod tests {
  // A looping GIF of `width` by `height` with one red pixel at each place of `places`.
  fn gif(width: u16, height: u16, places: &[[u16; 2]]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = gif::Encoder::new(&mut bytes, width, height, &[]).unwrap();
    encoder.set_repeat(gif::Repeat::Infinite).unwrap();
    for &[left, top] in places {
      let mut frame = gif::Frame::from_rgba(1, 1, &mut [255, 0, 0, 255]);
      (frame.left, frame.top) = (left, top);
      encoder.write_frame(&frame).unwrap();
    }
    drop(encoder);
    bytes
  }

  #[test]
  fn gif_frames_past_the_canvas_are_cut() {
    let bytes = gif(10, 10, &[[0, 0], [200, 9], [9, 200], [65535, 65535]]);
    let (_, frames) = super::decode_frames(bytes.into()).unwrap();
    let (mut frames, _) = frames.unwrap();
    for _ in 0..8 {
      assert!(frames.next(Vec::new()).is_some());
    }
  }

  #[test]
  fn gif_frames_that_dispose_to_previous_restore_their_area() {
    let mut bytes = Vec::new();
    let mut encoder = gif::Encoder::new(&mut bytes, 4, 1, &[]).unwrap();
    encoder.set_repeat(gif::Repeat::Infinite).unwrap();
    let mut frame = |width, left, rgba: [u8; 4], dispose| {
      let mut pixels = rgba.repeat(usize::from(width));
      let mut frame = gif::Frame::from_rgba(width, 1, &mut pixels);
      (frame.left, frame.dispose) = (left, dispose);
      encoder.write_frame(&frame).unwrap();
    };
    frame(4, 0, [255, 0, 0, 255], gif::DisposalMethod::Keep);
    frame(1, 1, [0, 0, 255, 255], gif::DisposalMethod::Previous);
    frame(1, 3, [0, 255, 0, 255], gif::DisposalMethod::Keep);
    drop(encoder);
    let (_, frames) = super::decode_frames(bytes.into()).unwrap();
    let (mut frames, _) = frames.unwrap();
    let (second, _) = frames.next(Vec::new()).unwrap();
    assert_eq!(&second.bytes()[4..8], &[255, 0, 0, 255]);
    let (third, _) = frames.next(Vec::new()).unwrap();
    // BGRA: red everywhere but the last pixel, which is green.
    assert_eq!(
      third.bytes(),
      &[
        0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 255, 0, 255
      ]
    );
  }

  #[test]
  fn gifs_that_end_early_show_their_whole_frames() {
    // Without the trailer, a GIF of one frame is a still image.
    let mut bytes = gif(2, 2, &[[0, 0]]);
    assert_eq!(bytes.pop(), Some(0x3B));
    let (image, frames) = super::decode_frames(bytes.into()).unwrap();
    assert!(frames.is_none() && image.size().width == 2);
    // Without the trailer, an animation loops over its frames.
    let mut bytes = gif(2, 2, &[[0, 0], [1, 1], [0, 1]]);
    assert_eq!(bytes.pop(), Some(0x3B));
    let (_, frames) = super::decode_frames(bytes.into()).unwrap();
    let (mut frames, _) = frames.unwrap();
    for _ in 0..6 {
      assert!(frames.next(Vec::new()).is_some());
    }
  }

  #[test]
  fn huge_animated_pngs_fail_before_their_buffer() {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8], data: &[u8]| {
      bytes.extend((data.len() as u32).to_be_bytes());
      let start = bytes.len();
      bytes.extend(kind.iter().chain(data));
      let crc = crc32fast::hash(&bytes[start..]);
      bytes.extend(crc.to_be_bytes());
    };
    let side = (1u32 << 20).to_be_bytes();
    chunk(b"IHDR", &[&side[..], &side, &[8, 6, 0, 0, 0]].concat());
    chunk(b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]);
    let control = [&[0; 4][..], &side, &side, &[0; 8], &[0, 1, 0, 10, 0, 0]].concat();
    chunk(b"fcTL", &control);
    chunk(b"IDAT", &[]);
    chunk(b"IEND", &[]);
    assert_eq!(
      super::Frames::new(bytes.into()).err().unwrap().to_string(),
      "Image is too large"
    );
  }

  #[test]
  fn huge_animated_webps_fail_before_their_buffer() {
    let mut chunks = Vec::new();
    let mut chunk = |kind: &[u8], data: &[u8]| {
      chunks.extend(kind);
      chunks.extend((data.len() as u32).to_le_bytes());
      chunks.extend(data);
    };
    // An animation of 2^24 by 255 pixels: 16 GB of frame buffer.
    chunk(b"VP8X", &[0x12, 0, 0, 0, 0xff, 0xff, 0xff, 254, 0, 0]);
    chunk(b"ANIM", &[0; 6]);
    let frame = [&[0; 16][..], b"VP8L", &[0; 4]].concat();
    chunk(b"ANMF", &frame);
    chunk(b"ANMF", &frame);
    let mut bytes = b"RIFF".to_vec();
    bytes.extend((chunks.len() as u32 + 4).to_le_bytes());
    bytes.extend(b"WEBP");
    bytes.extend(chunks);
    let error = super::open(&bytes.into()).err().unwrap();
    assert_eq!(error.to_string(), "Image is too large");
  }

  #[test]
  fn smaller_decodes_keep_display_p3() {
    let mut info = png::Info::with_size(8, 8);
    (info.color_type, info.bit_depth) = (png::ColorType::Rgb, png::BitDepth::Eight);
    let profile = moxcms::ColorProfile::new_display_p3().encode().unwrap();
    info.icc_profile = Some(profile.into());
    let mut bytes = Vec::new();
    let encoder = png::Encoder::with_info(&mut bytes, info).unwrap();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[255, 0, 0].repeat(64)).unwrap();
    writer.finish().unwrap();
    for want in [[8, 8], [2, 2]] {
      let (image, natural, _) = super::decode_at(bytes.clone().into(), want).unwrap();
      assert_eq!((image.size().width as u32, natural), (want[0], [8, 8]));
      assert!(image.is_display_p3(), "{want:?}");
    }
  }

  #[test]
  fn remote_urls_are_files_that_read_after_their_download() {
    let base = url::Url::parse("app:///index.html").unwrap();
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
  fn base64_data_urls_decode_as_in_browsers() {
    for url in [
      "data:text/plain;base64,aGkh+w==",
      "data:text/plain;base64,aGkh+w",
      "data:text/plain;base64,aGkh%2Bw%3D%3D",
      "data:text/plain;base64, aGkh\n +w = =",
      "data:text/plain; BASE64,aGkh+w==",
      "data:text/plain;base64,aGkh+x==",
    ] {
      let file = super::data_file(url).unwrap();
      assert_eq!(super::read(&file).unwrap(), b"hi!\xfb", "{url}");
    }
    for url in [
      "data:;base64,YQ=",
      "data:;base64,aGkh+",
      "data:;base64,aGk=h",
      "data:;base64,a-_h",
    ] {
      assert!(
        super::read(&super::data_file(url).unwrap()).is_err(),
        "{url}"
      );
    }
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
