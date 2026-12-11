use core::ffi::{c_char, c_int, c_void};

pub const ABI: u32 = 6;

/// `OmappMediaInfo` of `crates/media/native/ffmpeg.c`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Info {
  /// In seconds, or infinity when it is not known.
  pub duration: f64,
  pub width: c_int,
  pub height: c_int,
  /// 1 when the media has audio.
  pub audio: c_int,
}

/// A decoded NV12 frame in GPU memory: `OmappSurface` of `crates/media/native/ffmpeg.c`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Surface {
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
pub type Read =
  extern "C" fn(source: *mut c_void, position: i64, buffer: *mut u8, size: c_int) -> c_int;
/// The size of the source in bytes, or a negative number when it is not known.
pub type Size = extern "C" fn(source: *mut c_void) -> i64;

/// The functions of `crates/media/native/ffmpeg.c`.
#[repr(C)]
pub struct Codec {
  /// Opens the file at `path`, or else `source`, which must live until `close`. Returns null and writes `error` when
  /// this fails.
  pub open: unsafe extern "C" fn(
    path: *const c_char,
    source: *mut c_void,
    read: Read,
    size: Size,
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
  pub next: unsafe extern "C" fn(
    media: *mut c_void,
    want: c_int,
    time: *mut f64,
    width: *mut c_int,
    height: *mut c_int,
    samples: *mut *const f32,
    count: *mut c_int,
  ) -> c_int,
  /// Writes the last video frame as BGRA pixels.
  pub pixels: unsafe extern "C" fn(media: *mut c_void, pixels: *mut u8) -> c_int,
  /// Returns 0 when the GPU can't read the last video frame in place.
  pub surface: unsafe extern "C" fn(media: *mut c_void, surface: *mut Surface) -> c_int,
  /// Copies a surface to BGRA pixels. `read` and `release` can run on any thread.
  pub read: unsafe extern "C" fn(
    handle: *mut c_void,
    width: c_int,
    height: c_int,
    pixels: *mut u8,
  ) -> c_int,
  pub release: unsafe extern "C" fn(handle: *mut c_void),
  pub seek: unsafe extern "C" fn(media: *mut c_void, time: f64) -> c_int,
  pub speed: unsafe extern "C" fn(media: *mut c_void, speed: f64),
  pub close: unsafe extern "C" fn(media: *mut c_void),
}
