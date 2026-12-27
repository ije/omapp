// The decoders of the player: the WAV reader of the runtime, and FFmpeg in an optional library.
use super::{
  download::Download,
  wave::{self, Wave},
};
use anyhow::{Context, Result, anyhow, ensure};
use std::{
  ffi::{CStr, CString, c_char, c_int, c_void},
  io::{Read, Seek, SeekFrom},
  ptr::NonNull,
  sync::{Arc, OnceLock},
};

/// `OmappMediaInfo` of `native/ffmpeg.c`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct Info {
  /// In seconds, or infinity when it is not known.
  pub duration: f64,
  pub width: c_int,
  pub height: c_int,
  /// 1 when the media has audio.
  pub audio: c_int,
}

/// A decoded NV12 frame in GPU memory: `OmappSurface` of `native/ffmpeg.c`.
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Surface {
  pub handle: *mut c_void,
  pub width: u32,
  pub height: u32,
  /// `SWS_CS_*` of FFmpeg.
  pub matrix: u32,
  pub full_range: u32,
  pub fds: [c_int; 2],
  pub offsets: [u32; 2],
  pub pitches: [u32; 2],
  pub modifiers: [u64; 2],
}

/// Copies up to `size` bytes at `position` of the source. Returns the count, 0 at the end, or a negative number on an
/// error.
type InputRead =
  extern "C" fn(source: *mut c_void, position: i64, buffer: *mut u8, size: c_int) -> c_int;
/// The size of the source in bytes, or a negative number when it is not known.
type InputSize = extern "C" fn(source: *mut c_void) -> i64;

/// The functions of `native/ffmpeg.c`.
pub(super) struct Library {
  /// Opens the file at `path`, or else `source`, which must live until `close`. Returns null and writes `error` when
  /// this fails.
  open: unsafe extern "C" fn(
    path: *const c_char,
    source: *mut c_void,
    read: InputRead,
    size: InputSize,
    video: c_int,
    rate: c_int,
    channels: c_int,
    info: *mut Info,
    error: *mut c_char,
    error_size: c_int,
  ) -> *mut c_void,
  /// Reads video when `want` has bit 0, or audio when it has bit 1. Returns 0 at the end, 1 for video, 2 for audio, 4
  /// when the other track must be read first, or a negative number on an error. The samples are valid until the next
  /// call.
  next: unsafe extern "C" fn(
    media: *mut c_void,
    want: c_int,
    time: *mut f64,
    width: *mut c_int,
    height: *mut c_int,
    samples: *mut *const f32,
    count: *mut c_int,
  ) -> c_int,
  /// Writes the last video frame as BGRA pixels.
  pixels: unsafe extern "C" fn(media: *mut c_void, pixels: *mut u8) -> c_int,
  /// Returns 0 when the GPU can't read the last video frame in place.
  surface: unsafe extern "C" fn(media: *mut c_void, surface: *mut Surface) -> c_int,
  /// Copies a surface to BGRA pixels. `read` and `release` can run on any thread.
  read: unsafe extern "C" fn(
    handle: *mut c_void,
    width: c_int,
    height: c_int,
    pixels: *mut u8,
  ) -> c_int,
  release: unsafe extern "C" fn(handle: *mut c_void),
  seek: unsafe extern "C" fn(media: *mut c_void, time: f64) -> c_int,
  speed: unsafe extern "C" fn(media: *mut c_void, speed: f64),
  close: unsafe extern "C" fn(media: *mut c_void),
}

#[cfg(ffmpeg)]
fn load() -> Result<&'static Library> {
  unsafe extern "C" {
    fn omapp_ffmpeg_load(
      find: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
      library: *mut c_void,
    ) -> *const c_char;
    fn omapp_ffmpeg_open(
      path: *const c_char,
      source: *mut c_void,
      read: InputRead,
      size: InputSize,
      video: c_int,
      rate: c_int,
      channels: c_int,
      info: *mut Info,
      error: *mut c_char,
      error_size: c_int,
    ) -> *mut c_void;
    fn omapp_ffmpeg_next(
      media: *mut c_void,
      want: c_int,
      time: *mut f64,
      width: *mut c_int,
      height: *mut c_int,
      samples: *mut *const f32,
      count: *mut c_int,
    ) -> c_int;
    fn omapp_ffmpeg_pixels(media: *mut c_void, pixels: *mut u8) -> c_int;
    fn omapp_ffmpeg_surface(media: *mut c_void, surface: *mut Surface) -> c_int;
    fn omapp_ffmpeg_read(
      handle: *mut c_void,
      width: c_int,
      height: c_int,
      pixels: *mut u8,
    ) -> c_int;
    fn omapp_ffmpeg_release(handle: *mut c_void);
    fn omapp_ffmpeg_seek(media: *mut c_void, time: f64) -> c_int;
    fn omapp_ffmpeg_speed(media: *mut c_void, speed: f64);
    fn omapp_ffmpeg_close(media: *mut c_void);
  }
  static LIBRARY: Library = Library {
    open: omapp_ffmpeg_open,
    next: omapp_ffmpeg_next,
    pixels: omapp_ffmpeg_pixels,
    surface: omapp_ffmpeg_surface,
    read: omapp_ffmpeg_read,
    release: omapp_ffmpeg_release,
    seek: omapp_ffmpeg_seek,
    speed: omapp_ffmpeg_speed,
    close: omapp_ffmpeg_close,
  };
  unsafe extern "C" fn find(library: *mut c_void, name: *const c_char) -> *mut c_void {
    let (library, name) = unsafe {
      (
        &*library.cast::<libloading::Library>(),
        CStr::from_ptr(name),
      )
    };
    unsafe { library.get::<*mut c_void>(name.to_bytes_with_nul()) }
      .map_or(std::ptr::null_mut(), |symbol| *symbol)
  }
  let name = super::ffmpeg_name(std::env::consts::OS);
  let library = crate::native::library::open(name, "media", "")?;
  let missing = unsafe { omapp_ffmpeg_load(find, (&raw const *library).cast_mut().cast()) };
  if !missing.is_null() {
    let function = unsafe { CStr::from_ptr(missing) }.to_string_lossy();
    return Err(anyhow!("{name} has no {function}"));
  }
  Ok(&LIBRARY)
}

#[cfg(not(ffmpeg))]
fn load() -> Result<&'static Library> {
  Err(anyhow!(
    "This runtime was built without FFmpeg. Run bash scripts/build-ffmpeg.sh, then build it again"
  ))
}

pub(super) fn library() -> Result<&'static Library> {
  static LIBRARY: OnceLock<Result<&'static Library, String>> = OnceLock::new();
  LIBRARY
    .get_or_init(|| load().map_err(|error| format!("{error:#}")))
    .as_ref()
    .copied()
    .map_err(|error| anyhow!("{error}"))
}

pub(super) enum Input {
  Path(String),
  Bytes(Vec<u8>),
  Stream(Arc<Download>),
}

impl Input {
  // Returns the count, 0 at the end, or -1 after an error.
  fn read(&self, position: u64, buffer: &mut [u8]) -> isize {
    match self {
      Input::Path(_) => -1,
      Input::Bytes(bytes) => {
        let start = (position as usize).min(bytes.len());
        let count = buffer.len().min(bytes.len() - start);
        buffer[..count].copy_from_slice(&bytes[start..][..count]);
        count as isize
      }
      Input::Stream(download) => download.read(position, buffer),
    }
  }

  fn size(&self) -> i64 {
    match self {
      Input::Path(_) => -1,
      Input::Bytes(bytes) => bytes.len() as i64,
      Input::Stream(download) => download.size(),
    }
  }
}

extern "C" fn input_read(input: *mut c_void, position: i64, buffer: *mut u8, size: c_int) -> c_int {
  let buffer = unsafe { std::slice::from_raw_parts_mut(buffer, size as usize) };
  unsafe { &*input.cast::<Input>() }.read(position as u64, buffer) as c_int
}

extern "C" fn input_size(input: *mut c_void) -> i64 {
  unsafe { &*input.cast::<Input>() }.size()
}

struct Reader {
  input: Input,
  position: u64,
}

impl Read for Reader {
  fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
    let count = self.input.read(self.position, buffer);
    if count < 0 {
      return Err(std::io::ErrorKind::Other.into());
    }
    self.position += count as u64;
    Ok(count as usize)
  }
}

impl Seek for Reader {
  fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
    let (base, offset) = match to {
      SeekFrom::Start(offset) => (0, offset as i64),
      SeekFrom::Current(offset) => (self.position as i64, offset),
      SeekFrom::End(offset) => (self.input.size(), offset),
    };
    if base < 0 || base + offset < 0 {
      return Err(std::io::ErrorKind::InvalidInput.into());
    }
    self.position = (base + offset) as u64;
    Ok(self.position)
  }
}

// A decoded frame in GPU memory.
pub(super) struct Held {
  pub surface: Surface,
  library: &'static Library,
}

// SAFETY: FFmpeg permits reads and the release of a surface on any thread.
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
    unsafe {
      (self.library.read)(
        self.surface.handle,
        width as c_int,
        height as c_int,
        pixels.as_mut_ptr(),
      )
    };
    pixels
  }
}

impl Drop for Held {
  fn drop(&mut self) {
    unsafe { (self.library.release)(self.surface.handle) }
  }
}

pub(super) struct FFmpeg {
  library: &'static Library,
  media: NonNull<c_void>,
  // FFmpeg reads the input in place until `close`.
  _input: Box<Input>,
}

// SAFETY: only one player thread at a time uses the FFmpeg context.
unsafe impl Send for FFmpeg {}

impl Drop for FFmpeg {
  fn drop(&mut self) {
    unsafe { (self.library.close)(self.media.as_ptr()) }
  }
}

pub(super) enum Codec {
  Wave(Wave),
  FFmpeg(FFmpeg),
}

pub(super) enum Step<'a> {
  End,
  // The time, the width and the height. `surface` or `pixels` gives the picture.
  Video(f64, u32, u32),
  Audio(f64, &'a [f32]),
  // The codec needs to read the other track first.
  Blocked,
}

impl Codec {
  // Without `library`, only WAV files open.
  pub fn open(
    library: Option<&'static Library>,
    input: Input,
    video: bool,
    rate: u32,
    channels: usize,
  ) -> Result<(Self, Info)> {
    let mut info = Info::default();
    let Some(library) = library else {
      let wave = match input {
        Input::Path(path) => wave::open(std::fs::File::open(path)?, rate as f64, channels),
        input => wave::open(Reader { input, position: 0 }, rate as f64, channels),
      }
      .context(
        "Only PCM WAV files play without the media feature. Add \"media\" to \"features\" in package.json",
      )?;
      (info.duration, info.audio) = (wave.duration(), 1);
      return Ok((Self::Wave(wave), info));
    };
    let path = match &input {
      Input::Path(path) => Some(CString::new(path.as_str())?),
      _ => None,
    };
    let input = Box::new(input);
    let mut error = [0 as c_char; 256];
    let media = unsafe {
      (library.open)(
        path.as_ref().map_or(std::ptr::null(), |path| path.as_ptr()),
        (&raw const *input).cast_mut().cast(),
        input_read,
        input_size,
        c_int::from(video),
        rate as c_int,
        channels as c_int,
        &mut info,
        error.as_mut_ptr(),
        error.len() as c_int,
      )
    };
    let media = NonNull::new(media).with_context(|| {
      unsafe { CStr::from_ptr(error.as_ptr()) }
        .to_string_lossy()
        .into_owned()
    })?;
    let ffmpeg = FFmpeg {
      library,
      media,
      _input: input,
    };
    Ok((Self::FFmpeg(ffmpeg), info))
  }

  // Reads the next video frame when `want` has bit 0, or audio when it has bit 1.
  pub fn next(&mut self, want: u8, channels: usize) -> Result<Step<'_>> {
    let ffmpeg = match self {
      Self::Wave(wave) => {
        return Ok(match wave.next()? {
          Some((time, samples)) => Step::Audio(time, samples),
          None => Step::End,
        });
      }
      Self::FFmpeg(ffmpeg) => ffmpeg,
    };
    let (mut time, mut width, mut height) = (0., 0, 0);
    let (mut samples, mut count) = (std::ptr::null(), 0);
    let kind = unsafe {
      (ffmpeg.library.next)(
        ffmpeg.media.as_ptr(),
        c_int::from(want),
        &mut time,
        &mut width,
        &mut height,
        &mut samples,
        &mut count,
      )
    };
    Ok(match kind {
      0 => Step::End,
      1 => Step::Video(time, width as u32, height as u32),
      2 if count > 0 => Step::Audio(time, unsafe {
        std::slice::from_raw_parts(samples, count as usize * channels)
      }),
      2 => Step::Audio(time, &[]),
      4 => Step::Blocked,
      error => return Err(anyhow!("{error}")),
    })
  }

  // The last video frame, when the GPU can read it in place.
  pub fn surface(&mut self) -> Option<Held> {
    let Self::FFmpeg(ffmpeg) = self else {
      return None;
    };
    let mut surface = std::mem::MaybeUninit::uninit();
    let shared =
      unsafe { (ffmpeg.library.surface)(ffmpeg.media.as_ptr(), surface.as_mut_ptr()) } != 0;
    shared.then(|| Held {
      surface: unsafe { surface.assume_init() },
      library: ffmpeg.library,
    })
  }

  // Writes the last video frame as BGRA pixels into memory of its size.
  pub unsafe fn pixels(&mut self, pixels: *mut u8) -> bool {
    match self {
      Self::Wave(_) => false,
      Self::FFmpeg(ffmpeg) => unsafe {
        (ffmpeg.library.pixels)(ffmpeg.media.as_ptr(), pixels) >= 0
      },
    }
  }

  pub fn seek(&mut self, time: f64) -> Result<()> {
    match self {
      Self::Wave(wave) => wave.seek(time),
      Self::FFmpeg(ffmpeg) => ensure!(
        unsafe { (ffmpeg.library.seek)(ffmpeg.media.as_ptr(), time) } >= 0,
        "Cannot seek"
      ),
    }
    Ok(())
  }

  pub fn set_speed(&mut self, speed: f64) {
    match self {
      Self::Wave(wave) => wave.speed = speed,
      Self::FFmpeg(ffmpeg) => unsafe { (ffmpeg.library.speed)(ffmpeg.media.as_ptr(), speed) },
    }
  }
}
