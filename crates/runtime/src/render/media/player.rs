use super::gpu::{Alloc, Output, alloc, drop_waker, wake, waker};
use anyhow::{Context, Result, anyhow};
use std::{
  ffi::c_void,
  mem::MaybeUninit,
  path::Path,
  ptr::NonNull,
  sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError},
};

// The source of the media library, compiled here without FFmpeg: the built-in player of WAV files.
#[path = "../../../../media/src/lib.rs"]
mod audio;
use audio::{ABI, Frame, Host, Stream, Surface};

static HOST: Host = Host {
  waker,
  wake,
  drop_waker,
  alloc: alloc_pixels,
  free: free_pixels,
  surfaces: renderer::supports_surfaces,
};

struct Held {
  surface: Surface,
  library: &'static Library,
}

// SAFETY: the media library permits reads and the release of a surface on any thread.
unsafe impl Send for Held {}
unsafe impl Sync for Held {}

impl renderer::Surface for Held {
  fn planes(&self) -> renderer::Planes {
    let surface = &self.surface;
    renderer::Planes {
      size: [surface.width, surface.height],
      // FFmpeg numbers: 1 is BT.709 and 9 is BT.2020.
      matrix: match surface.matrix {
        1 => renderer::ColorMatrix::Bt709,
        9 => renderer::ColorMatrix::Bt2020,
        _ => renderer::ColorMatrix::Bt601,
      },
      full_range: surface.full_range != 0,
      fds: surface.fds,
      offsets: surface.offsets,
      pitches: surface.pitches,
      modifiers: surface.modifiers,
    }
  }

  fn read(&self, width: u32, height: u32) -> Vec<u8> {
    let mut pixels = vec![0; width as usize * height as usize * 4];
    unsafe { (self.library.read)(self.surface.handle, width, height, pixels.as_mut_ptr()) };
    pixels
  }
}

impl Drop for Held {
  fn drop(&mut self) {
    unsafe { (self.library.release)(self.surface.handle) }
  }
}

extern "C" fn alloc_pixels(length: usize) -> *mut u8 {
  // Media files pick the frame size, so a failed allocation returns null instead of aborting.
  let mut pixels = Vec::<MaybeUninit<u8>>::new();
  if pixels.try_reserve_exact(length).is_err() {
    return std::ptr::null_mut();
  }
  unsafe { pixels.set_len(length) };
  Box::into_raw(pixels.into_boxed_slice()).cast()
}

extern "C" fn free_pixels(bytes: *mut u8, length: usize) {
  drop(unsafe {
    Box::from_raw(std::ptr::slice_from_raw_parts_mut(
      bytes.cast::<MaybeUninit<u8>>(),
      length,
    ))
  });
}

struct Library {
  new: unsafe extern "C" fn(*const c_void) -> *mut c_void,
  free: unsafe extern "C" fn(*mut c_void),
  open: unsafe extern "C" fn(*mut c_void, u64, *const u8, *const u8, usize, *const Stream, bool),
  control: unsafe extern "C" fn(*mut c_void, u64, u32, f64),
  close: unsafe extern "C" fn(*mut c_void, u64),
  time: unsafe extern "C" fn(*mut c_void, u64) -> f64,
  poll: unsafe extern "C" fn(*mut c_void, *mut c_void, Alloc),
  frame: unsafe extern "C" fn(*mut c_void, u64, *mut Frame) -> bool,
  recycle: unsafe extern "C" fn(*mut c_void, u64, *mut u8, u32, u32),
  read: unsafe extern "C" fn(*mut c_void, u32, u32, *mut u8) -> bool,
  release: unsafe extern "C" fn(*mut c_void),
}

static BUILTIN: Library = Library {
  new: audio::omapp_media_new,
  free: audio::omapp_media_free,
  open: audio::omapp_media_open,
  control: audio::omapp_media_control,
  close: audio::omapp_media_close,
  time: audio::omapp_media_time,
  poll: audio::omapp_media_poll,
  frame: audio::omapp_media_frame,
  recycle: audio::omapp_media_recycle,
  read: audio::omapp_media_read,
  release: audio::omapp_media_release,
};

pub fn library_name(platform: &str) -> &'static str {
  match platform {
    "macos" => "libOmaMedia.dylib",
    "windows" => "OmaMedia.dll",
    _ => "libOmaMedia.so",
  }
}

pub fn ffmpeg_name(platform: &str) -> &'static str {
  match platform {
    "macos" => "libFFmpeg.dylib",
    "windows" => "FFmpeg.dll",
    _ => "libFFmpeg.so",
  }
}

fn load() -> Result<Library> {
  let library = crate::native::library::load(
    library_name(std::env::consts::OS),
    "media",
    b"omapp_media_abi\0",
    ABI,
    "",
  )?;
  unsafe {
    Ok(Library {
      new: *library.get(b"omapp_media_new\0")?,
      free: *library.get(b"omapp_media_free\0")?,
      open: *library.get(b"omapp_media_open\0")?,
      control: *library.get(b"omapp_media_control\0")?,
      close: *library.get(b"omapp_media_close\0")?,
      time: *library.get(b"omapp_media_time\0")?,
      poll: *library.get(b"omapp_media_poll\0")?,
      frame: *library.get(b"omapp_media_frame\0")?,
      recycle: *library.get(b"omapp_media_recycle\0")?,
      read: *library.get(b"omapp_media_read\0")?,
      release: *library.get(b"omapp_media_release\0")?,
    })
  }
}

// The download stops this far ahead of the reads, and keeps this much behind them for short seeks back.
const AHEAD: u64 = 16 << 20;
const BEHIND: u64 = 4 << 20;
// A read at most this far after the downloaded bytes waits for them, in place of a new request.
const GAP: u64 = 1 << 20;

// A remote media file that downloads while the decoder thread reads it. With range requests, a read far from the
// bytes in memory starts a new request there. Without them, the body comes in order from the start, so a read ahead
// waits and a read before the bytes in memory starts again from 0.
struct Download {
  url: String,
  window: Mutex<Window>,
  arrived: Condvar,
  read: tokio::sync::Notify,
}

#[derive(Default)]
struct Window {
  start: u64,
  bytes: Vec<u8>,
  read: u64,
  size: Option<u64>,
  // Unknown until the first response starts.
  ranges: Option<bool>,
  ended: bool,
  failed: bool,
  generation: u64,
  task: Option<tokio::task::AbortHandle>,
}

impl Download {
  fn window(&self) -> MutexGuard<'_, Window> {
    self.window.lock().unwrap_or_else(PoisonError::into_inner)
  }

  fn wait<'a>(&self, window: MutexGuard<'a, Window>) -> MutexGuard<'a, Window> {
    self
      .arrived
      .wait(window)
      .unwrap_or_else(PoisonError::into_inner)
  }

  fn start(self: &Arc<Self>, window: &mut Window, from: u64) {
    window.generation += 1;
    if let Some(task) = window.task.take() {
      task.abort();
    }
    (window.start, window.ended) = (from, false);
    window.bytes.clear();
    let Ok(network) = crate::web::network() else {
      window.failed = true;
      return;
    };
    let (download, generation) = (self.clone(), window.generation);
    let task = network.spawn(crate::web::boxed(async move {
      let record = crate::native::devtools::request(None, "media", "GET", &download.url, 0);
      let result: Result<()> = async {
        use http_body_util::BodyExt;
        let response = crate::web::media_request(&download.url, from).await?;
        let status = response.status().as_u16();
        crate::native::devtools::update(record, |request| request.status = Some(status));
        let header = |name| {
          response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
        };
        // `bytes 0-99/100`, or `bytes */100` in a 416 response.
        let (range, total) = header("content-range")
          .trim_start_matches("bytes ")
          .split_once('/')
          .unwrap_or_default();
        let total = total.parse().ok();
        {
          let mut window = download.window();
          if window.generation != generation {
            return Ok(());
          }
          match status {
            206 => {
              window.start = range
                .split('-')
                .next()
                .and_then(|start| start.parse().ok())
                .context("Invalid Content-Range")?;
              window.size = total.or(window.size);
              window.ranges = Some(true);
            }
            200 => {
              window.start = 0;
              window.size = header("content-length").parse().ok();
              window.ranges = Some(false);
            }
            416 => {
              window.size = total.or(Some(from));
              window.ranges.get_or_insert(true);
              window.ended = true;
            }
            _ => anyhow::bail!("Media request failed: {status}"),
          }
          download.arrived.notify_all();
          if window.ended {
            return Ok(());
          }
        }
        let mut body = response.into_body();
        while let Some(frame) = body.frame().await {
          let Ok(data) = frame?.into_data() else {
            continue;
          };
          crate::native::devtools::update(record, |request| request.received(&data));
          loop {
            {
              let mut window = download.window();
              if window.generation != generation {
                return Ok(());
              }
              if window.start + window.bytes.len() as u64 <= window.read + AHEAD {
                window.bytes.extend_from_slice(&data);
                download.arrived.notify_all();
                break;
              }
            }
            download.read.notified().await;
          }
        }
        let mut window = download.window();
        if window.generation == generation {
          window.ended = true;
          let end = window.start + window.bytes.len() as u64;
          window.size.get_or_insert(end);
          download.arrived.notify_all();
        }
        Ok(())
      }
      .await;
      crate::native::devtools::update(record, |request| {
        request.end(result.as_ref().err().map(|error| format!("{error:#}")))
      });
      if result.is_err() {
        let mut window = download.window();
        if window.generation == generation {
          window.failed = true;
          download.arrived.notify_all();
        }
      }
    }));
    window.task = Some(task.abort_handle());
  }

  extern "C" fn read(data: *mut c_void, position: u64, bytes: *mut u8, length: usize) -> isize {
    let download = unsafe { &*data.cast::<Arc<Download>>() };
    let mut window = download.window();
    window.read = position;
    download.read.notify_one();
    loop {
      if window.failed {
        return -1;
      }
      let end = window.start + window.bytes.len() as u64;
      if (window.start..end).contains(&position) {
        let at = (position - window.start) as usize;
        let count = length.min(window.bytes.len() - at);
        unsafe { std::ptr::copy_nonoverlapping(window.bytes[at..].as_ptr(), bytes, count) };
        if position - window.start > 2 * BEHIND {
          let behind = (position - window.start - BEHIND) as usize;
          window.bytes.drain(..behind);
          window.start += behind as u64;
        }
        return count as isize;
      }
      if window.size.is_some_and(|size| position >= size) {
        return 0;
      }
      let waits = match window.ranges {
        None => true,
        Some(ranges) => {
          !window.ended && position >= window.start && (!ranges || position <= end + GAP)
        }
      };
      if !waits {
        let from = if window.ranges == Some(true) {
          position
        } else {
          0
        };
        download.start(&mut window, from);
      }
      window = download.wait(window);
    }
  }

  extern "C" fn size(data: *mut c_void) -> i64 {
    let download = unsafe { &*data.cast::<Arc<Download>>() };
    let mut window = download.window();
    while window.ranges.is_none() && !window.failed {
      window = download.wait(window);
    }
    window.size.map_or(-1, |size| size as i64)
  }

  extern "C" fn cancel(data: *mut c_void) {
    let download = unsafe { &*data.cast::<Arc<Download>>() };
    let mut window = download.window();
    window.failed = true;
    window.generation += 1;
    if let Some(task) = window.task.take() {
      task.abort();
    }
    download.arrived.notify_all();
  }

  extern "C" fn free(data: *mut c_void) {
    Self::cancel(data);
    drop(unsafe { Box::from_raw(data.cast::<Arc<Download>>()) });
  }
}

pub enum Source<'a> {
  File(&'a Path),
  Bytes(&'a [u8]),
  // An http or https URL, which downloads while the media plays.
  Url(&'a str),
}

#[derive(Default)]
pub struct Player {
  raw: Option<(NonNull<c_void>, &'static Library)>,
  // The stream id of the frames of each element and the number of the last one.
  streams: rustc_hash::FxHashMap<u64, [u64; 2]>,
}

impl Player {
  fn raw(&mut self, ffmpeg: bool) -> Result<(NonNull<c_void>, &'static Library)> {
    if let Some(raw) = self.raw {
      return Ok(raw);
    }
    static LIBRARY: OnceLock<Result<Library, String>> = OnceLock::new();
    let library = if ffmpeg {
      LIBRARY
        .get_or_init(|| load().map_err(|error| format!("{error:#}")))
        .as_ref()
        .map_err(|error| anyhow!("{error}"))?
    } else {
      &BUILTIN
    };
    let raw = NonNull::new(unsafe { (library.new)((&raw const HOST).cast()) })
      .context("Cannot create the media state")?;
    Ok(*self.raw.insert((raw, library)))
  }

  pub fn open(&mut self, id: u64, source: Source, video: bool, ffmpeg: bool) -> Result<()> {
    let (raw, library) = self.raw(ffmpeg)?;
    let (data, file, stream) = match source {
      Source::File(path) => (
        path
          .to_str()
          .context("The media path is not UTF-8")?
          .as_bytes(),
        true,
        None,
      ),
      Source::Bytes(bytes) => (bytes, false, None),
      Source::Url(url) => {
        let download = Arc::new(Download {
          url: url.into(),
          window: Mutex::default(),
          arrived: Condvar::new(),
          read: tokio::sync::Notify::new(),
        });
        download.start(&mut download.window(), 0);
        let stream = Stream {
          data: Box::into_raw(Box::new(download)).cast(),
          read: Download::read,
          size: Download::size,
          cancel: Download::cancel,
          free: Download::free,
        };
        (&[][..], false, Some(stream))
      }
    };
    unsafe {
      (library.open)(
        raw.as_ptr(),
        id,
        if file {
          data.as_ptr()
        } else {
          std::ptr::null()
        },
        data.as_ptr(),
        data.len(),
        stream
          .as_ref()
          .map_or(std::ptr::null(), |stream| stream as *const Stream),
        video,
      )
    };
    Ok(())
  }

  pub fn control(&mut self, id: u64, op: u32, value: f64) {
    if let Some((raw, library)) = self.raw {
      unsafe { (library.control)(raw.as_ptr(), id, op, value) };
    }
  }

  pub fn close(&mut self, id: u64) {
    self.streams.remove(&id);
    if let Some((raw, library)) = self.raw {
      unsafe { (library.close)(raw.as_ptr(), id) };
    }
  }

  pub fn time(&self, id: u64) -> f64 {
    self.raw.map_or(0., |(raw, library)| unsafe {
      (library.time)(raw.as_ptr(), id)
    })
  }

  pub fn poll(&mut self) -> Vec<u8> {
    let Some((raw, library)) = self.raw else {
      return b"[]".to_vec();
    };
    let mut output = Output::default();
    unsafe { (library.poll)(raw.as_ptr(), (&raw mut output).cast(), alloc) };
    output.finish()
  }

  /// The new frame of element `id` and its media time.
  pub fn frame(&mut self, id: u64) -> Option<(renderer::RenderImage, f64)> {
    let (raw, library) = self.raw?;
    let mut frame = MaybeUninit::<Frame>::uninit();
    if !unsafe { (library.frame)(raw.as_ptr(), id, frame.as_mut_ptr()) } {
      return None;
    }
    let frame = unsafe { frame.assume_init() };
    if frame.pixels.is_null() {
      let surface = frame.surface;
      return Some((
        renderer::RenderImage::from_surface(
          frame.width,
          frame.height,
          std::sync::Arc::new(Held { surface, library }),
        ),
        frame.time,
      ));
    }
    let length = frame.width as usize * frame.height as usize * 4;
    let pixels = unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(frame.pixels, length)) };
    let stream = self
      .streams
      .entry(id)
      .or_insert([renderer::Stream::new_id(), 0]);
    stream[1] += 1;
    let image = renderer::RenderImage::new(frame.width, frame.height, pixels.into_vec());
    Some((
      image.streamed(renderer::Stream {
        id: stream[0],
        frame: stream[1],
        changed: [0, 0, frame.width, frame.height],
      }),
      frame.time,
    ))
  }

  pub fn recycle(&mut self, id: u64, image: renderer::RenderImage) {
    let Some((raw, library)) = self.raw else {
      return;
    };
    let size = image.size();
    let pixels = image.into_bytes();
    // A surface has no pixels.
    if pixels.is_empty() {
      return;
    }
    let pixels = Box::into_raw(pixels.into_boxed_slice());
    unsafe {
      (library.recycle)(
        raw.as_ptr(),
        id,
        pixels.cast(),
        size.width as u32,
        size.height as u32,
      )
    };
  }
}

impl Drop for Player {
  fn drop(&mut self) {
    if let Some((raw, library)) = self.raw {
      unsafe { (library.free)(raw.as_ptr()) };
    }
  }
}
