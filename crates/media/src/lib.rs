//! FFmpeg as the decoder of the player in the runtime.

// The crate has the name of its file, libOmaMedia.
#![allow(non_snake_case)]

#[cfg(ffmpeg)]
mod ffmpeg {
  use omapp_abi::media::{Codec, Info, Read, Size, Surface};
  use std::ffi::{c_char, c_int, c_void};

  unsafe extern "C" {
    fn omapp_ffmpeg_open(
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

  static CODEC: Codec = Codec {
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

  #[unsafe(no_mangle)]
  pub extern "C" fn omapp_media_codec() -> &'static Codec {
    &CODEC
  }
}

/// Zero means that the library was built without FFmpeg.
#[unsafe(no_mangle)]
pub extern "C" fn omapp_media_abi() -> u32 {
  if cfg!(ffmpeg) {
    omapp_abi::media::ABI
  } else {
    0
  }
}
