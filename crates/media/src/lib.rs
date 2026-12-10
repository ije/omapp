// The crate has the name of its file, libOmaMedia.
#![allow(non_snake_case)]

use std::{
  collections::{HashMap, VecDeque},
  ffi::{c_char, c_int, c_void},
  fmt::Write as _,
  sync::{
    Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError,
    atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering::*, fence},
    mpsc,
  },
  time::{Duration, Instant},
};

pub const ABI: u32 = 5;

pub type Alloc = extern "C" fn(output: *mut c_void, length: usize) -> *mut u8;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Host {
  pub waker: extern "C" fn() -> *mut c_void,
  pub wake: extern "C" fn(waker: *mut c_void),
  pub drop_waker: extern "C" fn(waker: *mut c_void),
  pub alloc: extern "C" fn(length: usize) -> *mut u8,
  pub free: extern "C" fn(bytes: *mut u8, length: usize),
  /// True when the renderer can read surfaces.
  pub surfaces: extern "C" fn() -> bool,
}

/// A decoded NV12 frame in GPU memory.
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

/// A source that the runtime downloads while the decoder reads it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Stream {
  pub data: *mut c_void,
  /// Copies up to `length` bytes at `position` and blocks until they arrive. Returns the count, 0 at the end, or -1
  /// after an error or `cancel`.
  pub read: extern "C" fn(data: *mut c_void, position: u64, bytes: *mut u8, length: usize) -> isize,
  /// The size in bytes, or -1 when it is not known. Blocks until the response starts.
  pub size: extern "C" fn(data: *mut c_void) -> i64,
  /// Makes the current and later reads fail. Any thread can call it.
  pub cancel: extern "C" fn(data: *mut c_void),
  pub free: extern "C" fn(data: *mut c_void),
}

struct Remote(Stream);

// SAFETY: the runtime permits all functions of a stream on any thread.
unsafe impl Send for Remote {}
unsafe impl Sync for Remote {}

impl Drop for Remote {
  fn drop(&mut self) {
    (self.0.free)(self.0.data)
  }
}

/// Without `pixels`, the frame is a `surface`.
#[repr(C)]
pub struct Frame {
  pub pixels: *mut u8,
  pub width: u32,
  pub height: u32,
  pub surface: Surface,
  /// The media time of the frame in seconds.
  pub time: f64,
}

const PLAY: u32 = 0;
const PAUSE: u32 = 1;
const SEEK: u32 = 2;
const VOLUME: u32 = 3;
const MUTED: u32 = 4;
const SPEED: u32 = 5;
const LOOP: u32 = 6;

const AHEAD: f64 = 0.3;
const FRAMES: usize = 3;

static HOST: OnceLock<Host> = OnceLock::new();

fn host() -> &'static Host {
  HOST.get().expect("omapp_media_new sets the host")
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
  mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Waker(*mut c_void);

// SAFETY: runtime wakers are `Send + Sync`, so player threads may wake the loop with them.
unsafe impl Send for Waker {}

impl Waker {
  fn wake(&self) {
    (host().wake)(self.0)
  }
}

impl Drop for Waker {
  fn drop(&mut self) {
    (host().drop_waker)(self.0)
  }
}

struct Pixels {
  bytes: *mut u8,
  width: u32,
  height: u32,
  time: f64,
  surface: Option<Surface>,
}

unsafe impl Send for Pixels {}

impl Drop for Pixels {
  fn drop(&mut self) {
    match self.surface {
      Some(surface) => unsafe { omapp_ffmpeg_release(surface.handle) },
      None => (host().free)(self.bytes, self.width as usize * self.height as usize * 4),
    }
  }
}

#[repr(C)]
#[derive(Default)]
struct Info {
  duration: f64,
  width: c_int,
  height: c_int,
  audio: c_int,
}

#[cfg(all(ffmpeg, not(test)))]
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
  fn omapp_ffmpeg_read(handle: *mut c_void, width: c_int, height: c_int, pixels: *mut u8) -> c_int;
  fn omapp_ffmpeg_release(handle: *mut c_void);
  fn omapp_ffmpeg_seek(media: *mut c_void, time: f64) -> c_int;
  fn omapp_ffmpeg_speed(media: *mut c_void, speed: f64);
  fn omapp_ffmpeg_close(media: *mut c_void);
}

type Read =
  extern "C" fn(source: *mut c_void, position: i64, buffer: *mut u8, size: c_int) -> c_int;
type Size = extern "C" fn(source: *mut c_void) -> i64;

extern "C" fn source_read(
  source: *mut c_void,
  position: i64,
  buffer: *mut u8,
  size: c_int,
) -> c_int {
  match unsafe { &*source.cast::<Source>() } {
    Source::Bytes(bytes) => {
      let start = (position as usize).min(bytes.len());
      let count = (size as usize).min(bytes.len() - start);
      unsafe { std::ptr::copy_nonoverlapping(bytes[start..].as_ptr(), buffer, count) };
      count as c_int
    }
    Source::Stream(remote) => {
      (remote.0.read)(remote.0.data, position as u64, buffer, size as usize).max(-1) as c_int
    }
    Source::Path(_) => -1,
  }
}

extern "C" fn source_size(source: *mut c_void) -> i64 {
  match unsafe { &*source.cast::<Source>() } {
    Source::Bytes(bytes) => bytes.len() as i64,
    Source::Stream(remote) => (remote.0.size)(remote.0.data),
    Source::Path(_) => -1,
  }
}

// Decodes PCM WAV files in place of `native/ffmpeg.c`, with the same functions, in builds without FFmpeg.
// The runtime compiles this file that way as its built-in audio player.
#[cfg(any(not(ffmpeg), test))]
mod wave {
  use super::*;
  use std::io::{Read, Seek, SeekFrom};

  trait Input: Read + Seek {}
  impl<T: Read + Seek> Input for T {}

  pub struct Wave {
    input: Box<dyn Input>,
    start: u64,
    frames: u64,
    float: bool,
    width: usize,
    channels: usize,
    rate: f64,
    output: (f64, usize),
    speed: f64,
    position: f64,
    bytes: Vec<u8>,
    samples: Vec<f32>,
  }

  pub fn open(mut input: impl Read + Seek + 'static, rate: f64, channels: usize) -> Option<Wave> {
    let mut head = [0; 12];
    input.read_exact(&mut head).ok()?;
    if &head[..4] != b"RIFF" || &head[8..] != b"WAVE" {
      return None;
    }
    let mut format = None;
    let (start, size) = loop {
      let mut chunk = [0; 8];
      input.read_exact(&mut chunk).ok()?;
      let size = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]) as u64;
      match &chunk[..4] {
        b"fmt " if size >= 16 => {
          let mut fields = [0; 26];
          let length = size.min(26) as usize;
          input.read_exact(&mut fields[..length]).ok()?;
          let skip = size - length as u64 + (size & 1);
          input.seek(SeekFrom::Current(skip as i64)).ok()?;
          format = Some(fields);
        }
        b"data" => {
          let start = input.stream_position().ok()?;
          let rest = input.seek(SeekFrom::End(0)).ok()?.saturating_sub(start);
          // Recorders that cannot seek back leave the size 0.
          break (start, if size == 0 { rest } else { size.min(rest) });
        }
        _ => {
          let skip = size + (size & 1);
          input.seek(SeekFrom::Current(skip as i64)).ok()?;
        }
      }
    };
    let format = format?;
    let field = |at: usize| u16::from_le_bytes([format[at], format[at + 1]]);
    // An extensible format has its real tag at the start of the subformat.
    let tag = if field(0) == 0xfffe {
      field(24)
    } else {
      field(0)
    };
    let (input_channels, block) = (field(2) as usize, field(12) as usize);
    let input_rate = u32::from_le_bytes([format[4], format[5], format[6], format[7]]);
    if input_channels == 0 || input_rate == 0 || block % input_channels != 0 {
      return None;
    }
    let width = block / input_channels;
    if !matches!((tag, width), (1, 1..=4) | (3, 4 | 8)) {
      return None;
    }
    Some(Wave {
      input: Box::new(input),
      start,
      frames: size / block as u64,
      float: tag == 3,
      width,
      channels: input_channels,
      rate: input_rate as f64,
      output: (rate.max(1.), channels.max(1)),
      speed: 1.,
      position: 0.,
      bytes: Vec::new(),
      samples: Vec::new(),
    })
  }

  impl Wave {
    pub fn seek(&mut self, time: f64) {
      self.position = (time.max(0.) * self.rate).min(self.frames as f64);
    }

    // Up to 4096 frames at the output rate and channels, and the media time of the first one.
    pub fn next(&mut self) -> std::io::Result<Option<(f64, &[f32])>> {
      let first = self.position as u64;
      if first >= self.frames {
        return Ok(None);
      }
      let step = self.rate * self.speed / self.output.0;
      let left = ((self.frames as f64 - self.position) / step).ceil().max(1.) as usize;
      let count = ((4096. / step) as usize).clamp(64, 4096).min(left);
      // The curve through four frames needs one frame before the position and two after it.
      let from = first.saturating_sub(1);
      let to = ((self.position + (count - 1) as f64 * step) as u64 + 3).min(self.frames);
      let (width, channels, block) = (self.width, self.channels, self.width * self.channels);
      self.bytes.resize((to - from) as usize * block, 0);
      self
        .input
        .seek(SeekFrom::Start(self.start + from * block as u64))?;
      self.input.read_exact(&mut self.bytes)?;
      let (bytes, float) = (&self.bytes, self.float);
      let sample = |frame: i64, channel: usize| {
        let frame = (frame.max(from as i64) as u64).min(to - 1) - from;
        let bytes = &bytes[frame as usize * block + channel * width..][..width];
        match (float, width) {
          (true, 4) => f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
          (true, _) => f64::from_le_bytes(bytes.try_into().unwrap()) as f32,
          (false, 1) => (bytes[0] as f32 - 128.) / 128.,
          (false, _) => {
            let mut value = [0; 4];
            value[4 - width..].copy_from_slice(bytes);
            i32::from_le_bytes(value) as f32 / 2147483648.
          }
        }
      };
      let outputs = self.output.1;
      self.samples.clear();
      for index in 0..count {
        let position = self.position + index as f64 * step;
        let (frame, t) = (position as i64, position.fract() as f32);
        let value = |channel| {
          let [a, b, c, d] = [-1, 0, 1, 2].map(|offset| sample(frame + offset, channel));
          b + 0.5 * t * (c - a + t * (2. * a - 5. * b + 4. * c - d + t * (3. * (b - c) + d - a)))
        };
        for output in 0..outputs {
          self.samples.push(match (channels, outputs) {
            (_, 1) => (0..channels).map(value).sum::<f32>() / channels as f32,
            (1, _) if output < 2 => value(0),
            _ if output < channels && channels > 1 => value(output),
            _ => 0.,
          });
        }
      }
      let time = self.position / self.rate;
      self.position += count as f64 * step;
      Ok(Some((time, &self.samples)))
    }
  }

  // The source of `omapp_ffmpeg_open`, which lives until `omapp_ffmpeg_close`.
  struct Reader {
    source: *mut c_void,
    read: super::Read,
    size: super::Size,
    position: u64,
  }

  impl Read for Reader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
      let length = buffer.len().min(c_int::MAX as usize) as c_int;
      let count = (self.read)(
        self.source,
        self.position as i64,
        buffer.as_mut_ptr(),
        length,
      );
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
        SeekFrom::End(offset) => ((self.size)(self.source), offset),
      };
      if base < 0 || base + offset < 0 {
        return Err(std::io::ErrorKind::InvalidInput.into());
      }
      self.position = (base + offset) as u64;
      Ok(self.position)
    }
  }

  #[allow(clippy::too_many_arguments)]
  pub unsafe fn omapp_ffmpeg_open(
    path: *const c_char,
    source: *mut c_void,
    read: super::Read,
    size: super::Size,
    _: c_int,
    rate: c_int,
    channels: c_int,
    info: *mut Info,
    error: *mut c_char,
    error_size: c_int,
  ) -> *mut c_void {
    let (rate, channels) = (rate as f64, channels as usize);
    let wave = if path.is_null() {
      Ok(open(
        Reader {
          source,
          read,
          size,
          position: 0,
        },
        rate,
        channels,
      ))
    } else {
      unsafe { std::ffi::CStr::from_ptr(path) }
        .to_str()
        .map_err(|error| error.to_string())
        .and_then(|path| std::fs::File::open(path).map_err(|error| error.to_string()))
        .map(|file| open(file, rate, channels))
    };
    let message = match wave {
            Ok(Some(wave)) => {
                unsafe {
                    *info = Info {
                        duration: wave.frames as f64 / wave.rate,
                        audio: 1,
                        ..Info::default()
                    }
                };
                return Box::into_raw(Box::new(wave)).cast();
            }
            Ok(None) if env!("CARGO_PKG_NAME") == "omapp-media" => {
                "FFmpeg is missing from this build, so only PCM WAV files play. Run bash scripts/build-ffmpeg.sh".into()
            }
            Ok(None) => {
                "Only PCM WAV files play without the media feature. Add \"media\" to \"features\" in package.json".into()
            }
            Err(message) => message,
        };
    let length = message.len().min((error_size as usize).saturating_sub(1));
    unsafe {
      std::ptr::copy_nonoverlapping(message.as_ptr().cast(), error, length);
      *error.add(length) = 0;
    }
    std::ptr::null_mut()
  }

  pub unsafe fn omapp_ffmpeg_next(
    media: *mut c_void,
    want: c_int,
    time: *mut f64,
    _: *mut c_int,
    _: *mut c_int,
    samples: *mut *const f32,
    count: *mut c_int,
  ) -> c_int {
    let wave = unsafe { &mut *media.cast::<Wave>() };
    if want & 2 == 0 {
      return 0;
    }
    let channels = wave.output.1;
    match wave.next() {
      Ok(Some((start, frames))) => {
        unsafe {
          *time = start;
          *samples = frames.as_ptr();
          *count = (frames.len() / channels) as c_int;
        }
        2
      }
      Ok(None) => 0,
      Err(_) => -1,
    }
  }

  pub unsafe fn omapp_ffmpeg_pixels(_: *mut c_void, _: *mut u8) -> c_int {
    -1
  }

  pub unsafe fn omapp_ffmpeg_surface(_: *mut c_void, _: *mut super::Surface) -> c_int {
    0
  }

  pub unsafe fn omapp_ffmpeg_read(_: *mut c_void, _: c_int, _: c_int, _: *mut u8) -> c_int {
    -1
  }

  pub unsafe fn omapp_ffmpeg_release(_: *mut c_void) {}

  pub unsafe fn omapp_ffmpeg_seek(media: *mut c_void, time: f64) -> c_int {
    unsafe { &mut *media.cast::<Wave>() }.seek(time);
    0
  }

  pub unsafe fn omapp_ffmpeg_speed(media: *mut c_void, speed: f64) {
    unsafe { &mut *media.cast::<Wave>() }.speed = speed;
  }

  pub unsafe fn omapp_ffmpeg_close(media: *mut c_void) {
    drop(unsafe { Box::from_raw(media.cast::<Wave>()) });
  }
}
#[cfg(any(not(ffmpeg), test))]
use wave::*;

static PLAYING: [AtomicPtr<Sound>; 64] = [const { AtomicPtr::new(std::ptr::null_mut()) }; 64];
// Odd while the audio callback reads `PLAYING`. Do not free removed sounds until that read ends.
static MIXING: AtomicU64 = AtomicU64::new(0);

fn ticks(at: Instant) -> u64 {
  static BASE: OnceLock<Instant> = OnceLock::new();
  at.saturating_duration_since(*BASE.get_or_init(Instant::now))
    .as_nanos() as u64
}

// Only the decoder writes samples. Only the audio callback reads them. Neither can wait for the other.
struct Sound {
  ring: OnceLock<(Box<[AtomicU32]>, usize)>,
  write: AtomicUsize,
  read: AtomicUsize,
  // Samples before `skip` are stale after a seek. Only the audio callback, or `drop_played` without output,
  // can advance `read`.
  skip: AtomicUsize,
  gain: AtomicU32,
  // Sequence, read position, callback ticks, and the ticks when the device plays that position.
  played: [AtomicU64; 4],
  // Set for good when the mixer had no slot. The sound's player then reads the ring in place of the output.
  unmixed: AtomicBool,
  clock: Mutex<Clock>,
}

struct Clock {
  time: f64,
  at: Instant,
  running: bool,
  speed: f64,
  marks: VecDeque<(usize, f64, f64)>,
}

impl Sound {
  fn new() -> Self {
    Self {
      ring: OnceLock::new(),
      write: AtomicUsize::new(0),
      read: AtomicUsize::new(0),
      skip: AtomicUsize::new(0),
      gain: AtomicU32::new(1f32.to_bits()),
      played: Default::default(),
      unmixed: AtomicBool::new(false),
      clock: Mutex::new(Clock {
        time: 0.,
        at: Instant::now(),
        running: false,
        speed: 1.,
        marks: VecDeque::new(),
      }),
    }
  }

  // Starts or stops the clock. Returns whether it changed.
  fn run(&self, running: bool) -> bool {
    let mut clock = lock(&self.clock);
    if clock.running == running {
      return false;
    }
    clock.time = self.now(&clock);
    clock.at = Instant::now();
    clock.running = running;
    true
  }

  fn queued(&self) -> usize {
    self.write.load(Acquire) - self.read.load(Acquire).max(self.skip.load(Acquire))
  }

  // Runs on the audio callback: no locks, allocations or frees.
  fn mix(&self, out: &mut [f32], now: u64, playback: u64) {
    let Some((ring, _)) = self.ring.get() else {
      return;
    };
    let read = self.read.load(Relaxed).max(self.skip.load(Acquire));
    let count = (self.write.load(Acquire) - read).min(out.len());
    if count > 0 {
      let sequence = self.played[0].load(Relaxed);
      self.played[0].store(sequence + 1, Relaxed);
      fence(Release);
      self.played[1].store(read as u64, Relaxed);
      self.played[2].store(now, Relaxed);
      self.played[3].store(playback, Relaxed);
      self.played[0].store(sequence + 2, Release);
    }
    let gain = f32::from_bits(self.gain.load(Relaxed));
    for (index, out) in out[..count].iter_mut().enumerate() {
      *out += f32::from_bits(ring[(read + index) & (ring.len() - 1)].load(Relaxed)) * gain;
    }
    self.read.store(read + count, Release);
  }

  fn played(&self) -> Option<(usize, u64, u64)> {
    for _ in 0..64 {
      let sequence = self.played[0].load(Acquire);
      let [_, position, at, playback] = self.played.each_ref().map(|value| value.load(Relaxed));
      fence(Acquire);
      if sequence & 1 == 0 && self.played[0].load(Relaxed) == sequence {
        return (sequence > 0).then_some((position as usize, at, playback));
      }
      std::hint::spin_loop();
    }
    None
  }

  fn now(&self, clock: &Clock) -> f64 {
    if !clock.running {
      return clock.time;
    }
    if let Some((position, at, playback)) = self.played()
      && at >= ticks(clock.at)
      && position >= self.skip.load(Acquire)
      && let Some((_, channels)) = self.ring.get()
      && let Some(&(start, time, step)) = clock
        .marks
        .iter()
        .rev()
        .find(|(start, ..)| *start <= position)
    {
      // Negative until the device plays `position`, so the clock does not run ahead by the output latency.
      let elapsed = (ticks(Instant::now()) as f64 - playback as f64) / 1e9;
      return (time + ((position - start) / channels) as f64 * step + elapsed * clock.speed)
        .max(clock.time);
    }
    clock.time + clock.at.elapsed().as_secs_f64() * clock.speed
  }

  fn time(&self) -> (f64, bool) {
    let clock = lock(&self.clock);
    (self.now(&clock), clock.running)
  }

  fn set(&self, time: Option<f64>, running: Option<bool>, speed: Option<f64>) {
    let mut clock = lock(&self.clock);
    clock.time = time.unwrap_or_else(|| self.now(&clock));
    clock.at = Instant::now();
    clock.running = running.unwrap_or(clock.running);
    clock.speed = speed.unwrap_or(clock.speed);
  }

  // Hold the state lock to prevent the decoder from queuing samples at the old position.
  fn flush(&self) {
    lock(&self.clock).marks.clear();
    self.skip.store(self.write.load(Acquire), Release);
  }

  fn push(&self, samples: &[f32], time: f64, step: f64) -> usize {
    let Some((ring, channels)) = self.ring.get() else {
      return samples.len();
    };
    let write = self.write.load(Relaxed);
    let free = ring.len() - (write - self.read.load(Acquire).max(self.skip.load(Acquire)));
    let count = samples.len().min(free / channels * channels);
    if count == 0 {
      return 0;
    }
    for (index, sample) in samples[..count].iter().enumerate() {
      ring[(write + index) & (ring.len() - 1)].store(sample.to_bits(), Relaxed);
    }
    let keep = self
      .played()
      .map_or(self.read.load(Acquire), |(position, ..)| position)
      .max(self.skip.load(Acquire));
    let mut clock = lock(&self.clock);
    while clock.marks.get(1).is_some_and(|(start, ..)| *start <= keep) {
      clock.marks.pop_front();
    }
    clock.marks.push_back((write, time, step));
    drop(clock);
    self.write.store(write + count, Release);
    count
  }

  // Call only without audio output or for an unmixed sound. Otherwise, the audio callback owns `read`.
  fn drop_played(&self) {
    let Some((_, channels)) = self.ring.get() else {
      return;
    };
    let clock = lock(&self.clock);
    let now = self.now(&clock);
    let write = self.write.load(Acquire);
    let mut read = self.read.load(Relaxed).max(self.skip.load(Acquire));
    for (index, &(start, time, step)) in clock.marks.iter().enumerate() {
      let end = clock.marks.get(index + 1).map_or(write, |(next, ..)| *next);
      if end > read && time + ((end - start) / channels) as f64 * step > now {
        break;
      }
      read = read.max(end);
    }
    self.read.store(read, Release);
  }
}

struct Mixer {
  rate: u32,
  channels: usize,
  retired: Mutex<Vec<(Arc<Sound>, u64)>>,
  control: mpsc::Sender<bool>,
}

impl Mixer {
  fn set(&self, sound: &Arc<Sound>, on: bool) {
    let mut retired = lock(&self.retired);
    let idle = PLAYING.iter().all(|slot| slot.load(Relaxed).is_null());
    let pointer = Arc::as_ptr(sound).cast_mut();
    match PLAYING.iter().find(|slot| slot.load(Relaxed) == pointer) {
      Some(slot) if !on => {
        slot.store(std::ptr::null_mut(), SeqCst);
        retired.push((unsafe { Arc::from_raw(pointer) }, MIXING.load(SeqCst)));
      }
      // Without a slot the sound plays silently and still ends. It never takes a slot later, because
      // only one side may read its ring.
      None if on => match PLAYING
        .iter()
        .find(|slot| slot.load(Relaxed).is_null())
        .filter(|_| !sound.unmixed.load(Relaxed))
      {
        Some(slot) => slot.store(Arc::into_raw(sound.clone()).cast_mut(), SeqCst),
        None => sound.unmixed.store(true, Relaxed),
      },
      _ => {}
    }
    let mixing = MIXING.load(SeqCst);
    retired.retain(|(_, at)| at % 2 == 1 && *at == mixing);
    if idle != PLAYING.iter().all(|slot| slot.load(Relaxed).is_null()) {
      let _ = self.control.send(idle);
    }
  }
}

fn mixer() -> Option<&'static Mixer> {
  static MIXER: OnceLock<Option<Mixer>> = OnceLock::new();
  MIXER
    .get_or_init(|| {
      use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
      // Sets the time base here, so the audio callback never waits to set it.
      ticks(Instant::now());
      let (ready, config) = mpsc::channel();
      let (control, commands) = mpsc::channel::<bool>();
      // cpal streams are not `Send` on every platform, so one thread owns the stream for the app's life.
      std::thread::Builder::new()
        .name("omapp-audio".into())
        .spawn(move || {
          let stream = (|| -> Result<_, String> {
            let device = cpal::default_host()
              .default_output_device()
              .ok_or("No audio output device")?;
            let config = device
              .default_output_config()
              .map_err(|error| error.to_string())?;
            let (rate, channels) = (config.sample_rate(), config.channels() as usize);
            let format = config.sample_format();
            let mix = move |out: &mut [f32], info: &cpal::OutputCallbackInfo| {
              out.fill(0.);
              let now = ticks(Instant::now());
              let stamp = info.timestamp();
              let playback = now
                + stamp
                  .playback
                  .saturating_duration_since(stamp.callback)
                  .as_nanos() as u64;
              MIXING.fetch_add(1, SeqCst);
              for slot in &PLAYING {
                let sound = slot.load(SeqCst);
                if !sound.is_null() {
                  unsafe { &*sound }.mix(out, now, playback);
                }
              }
              MIXING.fetch_add(1, SeqCst);
            };
            if format.is_dsd() {
              return Err(format!("Unsupported sample format {format}"));
            }
            let mut buffer = Vec::new();
            let stream = device
              .build_output_stream_raw(
                config.config(),
                format,
                move |data: &mut cpal::Data, info: &_| {
                  if let Some(out) = data.as_slice_mut::<f32>() {
                    return mix(out, info);
                  }
                  buffer.resize(data.len(), 0.);
                  mix(&mut buffer, info);
                  use cpal::SampleFormat::*;
                  match format {
                    I8 => convert::<i8>(data, &buffer),
                    I16 => convert::<i16>(data, &buffer),
                    I24 => convert::<cpal::I24>(data, &buffer),
                    I32 => convert::<i32>(data, &buffer),
                    I64 => convert::<i64>(data, &buffer),
                    U8 => convert::<u8>(data, &buffer),
                    U16 => convert::<u16>(data, &buffer),
                    U24 => convert::<cpal::U24>(data, &buffer),
                    U32 => convert::<u32>(data, &buffer),
                    U64 => convert::<u64>(data, &buffer),
                    F64 => convert::<f64>(data, &buffer),
                    _ => {}
                  }
                },
                |error| eprintln!("omapp: audio output: {error}"),
                None,
              )
              .map_err(|error| error.to_string())?;
            let _ = stream.pause();
            Ok((stream, rate, channels))
          })();
          match stream {
            Ok((stream, rate, channels)) => {
              let _ = ready.send(Some((rate, channels)));
              // Stopping and starting the device for each short sound pops and delays the next
              // sound, so the output keeps running for a while after the last one.
              let mut stopping = false;
              loop {
                let play = if stopping {
                  match commands.recv_timeout(Duration::from_secs(2)) {
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                      let _ = stream.pause();
                      stopping = false;
                      continue;
                    }
                    command => command.ok(),
                  }
                } else {
                  commands.recv().ok()
                };
                match play {
                  Some(true) if !std::mem::take(&mut stopping) => {
                    let _ = stream.play();
                  }
                  Some(play) => stopping = !play,
                  None => break,
                }
              }
            }
            Err(error) => {
              eprintln!("omapp: audio output: {error}");
              let _ = ready.send(None);
            }
          }
        })
        .ok()?;
      let (rate, channels) = config.recv().ok().flatten()?;
      Some(Mixer {
        rate,
        channels,
        retired: Mutex::default(),
        control,
      })
    })
    .as_ref()
}

fn convert<T: cpal::SizedSample + cpal::FromSample<f32>>(data: &mut cpal::Data, mixed: &[f32]) {
  for (out, &sample) in data.as_slice_mut::<T>().unwrap().iter_mut().zip(mixed) {
    *out = T::from_sample(sample.clamp(-1., 1.));
  }
}

#[derive(Default)]
struct State {
  playing: bool,
  ready: bool,
  closed: bool,
  seek: Option<f64>,
  speed: Option<f64>,
  generation: u64,
  frames: VecDeque<Pixels>,
  spare: Vec<Pixels>,
  show: bool,
  woken: bool,
  events: Vec<String>,
  duration: Option<f64>,
  parked: Option<Decoder>,
  looping: bool,
  // With `loop`, the clock goes on at the end, so the clock times where the next loops start, and that of the loop
  // that plays.
  loops: VecDeque<f64>,
  base: f64,
}

impl State {
  // The media time of a clock time.
  fn media(&self, time: f64) -> f64 {
    time
      - self
        .loops
        .iter()
        .rev()
        .find(|start| **start <= time)
        .copied()
        .unwrap_or(self.base)
  }
}

struct Shared {
  state: Mutex<State>,
  signal: Condvar,
  sound: Arc<Sound>,
}

impl Shared {
  // An idle player parks its decoder and its thread ends, so a new thread takes it back here when the
  // player has work. A paused player keeps it parked.
  fn wake(self: &Arc<Self>, state: &mut State) {
    if state.parked.is_none() {
      return self.signal.notify_one();
    }
    let busy = state.closed
      || state.playing
      || state.seek.is_some()
      || state.speed.is_some()
      || state.show && !state.frames.is_empty();
    if let Some(decoder) = state
      .parked
      .take_if(|decoder| busy || decoder.target.is_some())
    {
      spawn(self, state, move |shared| run(shared, decoder));
    }
  }

  fn update(&self, state: &State) {
    let running = state.playing && state.ready && !state.closed;
    if self.sound.run(running)
      && let Some(mixer) = mixer()
    {
      mixer.set(&self.sound, running);
    }
  }
}

fn json(text: &str) -> String {
  let mut json = String::with_capacity(text.len() + 2);
  json.push('"');
  for character in text.chars() {
    match character {
      '"' => json.push_str("\\\""),
      '\\' => json.push_str("\\\\"),
      character if character < ' ' => {
        let _ = write!(json, "\\u{:04x}", character as u32);
      }
      character => json.push(character),
    }
  }
  json.push('"');
  json
}

struct Player {
  shared: Arc<Shared>,
  stream: Option<Arc<Remote>>,
  video: bool,
  volume: f32,
  muted: bool,
}

#[derive(Default)]
struct Media {
  players: HashMap<u64, Player>,
}

enum Source {
  Path(std::ffi::CString),
  Bytes(Vec<u8>),
  Stream(Arc<Remote>),
}

// The decoder and its progress, kept while the player has no thread.
struct Decoder {
  media: *mut c_void,
  // FFmpeg and the WAV reader read the source in place, so it lives until `omapp_ffmpeg_close`.
  source: Box<Source>,
  waker: Waker,
  duration: f64,
  has_video: bool,
  has_audio: bool,
  video_done: bool,
  audio_done: bool,
  speed: f64,
  generation: u64,
  audio_end: f64,
  last_frame: f64,
  target: Option<f64>,
  loaded: bool,
  pending: Vec<f32>,
  pending_time: f64,
  pending_step: f64,
  skipped: Option<(f64, c_int, c_int, c_int)>,
  blocked: c_int,
  failures: u32,
  converted: f64,
  tick: Instant,
  // The clock time of the start of the loop that the decoder reads.
  offset: f64,
}

// SAFETY: only one player thread at a time uses the FFmpeg context.
unsafe impl Send for Decoder {}

fn spawn(shared: &Arc<Shared>, state: &mut State, work: impl FnOnce(Arc<Shared>) + Send + 'static) {
  let player = shared.clone();
  if let Err(error) = std::thread::Builder::new()
    .name("omapp-media".into())
    .spawn(move || work(player))
  {
    state
      .events
      .push(format!("\"error\",4,{}", json(&error.to_string())));
  }
}

fn open(shared: Arc<Shared>, source: Box<Source>, video: bool, waker: Waker) {
  let (rate, channels) = mixer().map_or((8000, 1), |mixer| (mixer.rate, mixer.channels));
  let event = |text: String| {
    lock(&shared.state).events.push(text);
    waker.wake();
  };
  let mut info = Info::default();
  let mut error = [0 as c_char; 256];
  let path = match &*source {
    Source::Path(path) => path.as_ptr(),
    _ => std::ptr::null(),
  };
  let media = unsafe {
    omapp_ffmpeg_open(
      path,
      (&raw const *source).cast_mut().cast(),
      source_read,
      source_size,
      c_int::from(video),
      rate as c_int,
      channels as c_int,
      &mut info,
      error.as_mut_ptr(),
      error.len() as c_int,
    )
  };
  if media.is_null() {
    let message = unsafe { std::ffi::CStr::from_ptr(error.as_ptr()) }.to_string_lossy();
    return event(format!(
      "\"error\",4,{}",
      json(&format!("Cannot open the media: {message}"))
    ));
  }
  let duration = info.duration;
  lock(&shared.state).duration = Some(duration);
  event(format!(
    "\"meta\",{},{},{},{}",
    if duration.is_finite() {
      duration.to_string()
    } else {
      "null".into()
    },
    info.width,
    info.height,
    info.audio
  ));
  let (has_video, has_audio) = (info.width > 0, info.audio != 0);
  if has_audio {
    let length = ((rate as usize * channels) as f64 * AHEAD) as usize;
    let ring = (0..length.next_power_of_two()).map(|_| AtomicU32::new(0));
    shared.sound.ring.get_or_init(|| (ring.collect(), channels));
  }
  let decoder = Decoder {
    media,
    source,
    waker,
    duration,
    has_video,
    has_audio,
    video_done: !has_video,
    audio_done: !has_audio,
    speed: 1.,
    generation: 0,
    audio_end: 0.,
    last_frame: -1. / 30.,
    target: Some(0.),
    loaded: false,
    pending: Vec::new(),
    pending_time: 0.,
    pending_step: 0.,
    skipped: None,
    blocked: 0,
    failures: 0,
    converted: f64::NEG_INFINITY,
    tick: Instant::now(),
    offset: 0.,
  };
  run(shared, decoder);
}

fn run(shared: Arc<Shared>, decoder: Decoder) {
  let Decoder {
    media,
    source,
    waker,
    duration,
    has_video,
    has_audio,
    mut video_done,
    mut audio_done,
    mut speed,
    mut generation,
    mut audio_end,
    mut last_frame,
    mut target,
    mut loaded,
    mut pending,
    mut pending_time,
    mut pending_step,
    mut skipped,
    mut blocked,
    mut failures,
    mut converted,
    mut tick,
    mut offset,
  } = decoder;
  let output = mixer().map(|mixer| (mixer.rate, mixer.channels));
  let (rate, channels) = output.unwrap_or((8000, 1));
  let fail = |message: String| {
    let mut state = lock(&shared.state);
    state.ready = false;
    shared.update(&state);
    state.events.push(format!("\"error\",3,{}", json(&message)));
    waker.wake();
  };
  let sound = &shared.sound;
  let samples_per_second = (rate as usize * channels).max(1) as f64;
  loop {
    let mut state = lock(&shared.state);
    if state.closed {
      break;
    }
    if let Some(time) = state.seek.take() {
      generation = state.generation;
      drop(state);
      unsafe { omapp_ffmpeg_seek(media, time) };
      (video_done, audio_done) = (!has_video, !has_audio);
      (audio_end, last_frame, target, skipped) = (time, time - 1. / 30., Some(time), None);
      (blocked, converted, offset) = (0, f64::NEG_INFINITY, 0.);
      pending.clear();
      continue;
    }
    // Reads the start again at the end, so the loop has no gap.
    if video_done && audio_done && target.is_none() && state.looping {
      drop(state);
      if unsafe { omapp_ffmpeg_seek(media, 0.) } < 0 {
        fail("Cannot loop the media".into());
        break;
      }
      offset = if duration.is_finite() && duration > 0. {
        offset + duration
      } else {
        audio_end.max(last_frame)
      };
      (video_done, audio_done) = (!has_video, !has_audio);
      let mut state = lock(&shared.state);
      if state.generation == generation {
        state.loops.push_back(offset);
      }
      continue;
    }
    if let Some(value) = state.speed.take() {
      speed = value;
      unsafe { omapp_ffmpeg_speed(media, value) };
    }
    if output.is_none() || sound.unmixed.load(Relaxed) {
      sound.drop_played();
    }
    if !pending.is_empty() && state.generation == generation {
      let taken = sound.push(&pending, pending_time, pending_step);
      pending.drain(..taken);
      pending_time += (taken / channels) as f64 * pending_step;
    }
    let queued = sound.queued() as f64 / samples_per_second;
    let buffered = queued + pending.len() as f64 / samples_per_second;
    let ready = (video_done || !state.frames.is_empty() || blocked & 1 != 0)
      && (audio_done || buffered >= AHEAD / 2. || blocked & 2 != 0);
    if target.is_some() && ready && state.generation == generation {
      target = None;
      state.ready = true;
      state.show = true;
      state
        .events
        .push(if loaded { "\"seeked\"" } else { "\"loaded\"" }.into());
      loaded = true;
      shared.update(&state);
      waker.wake();
    }
    let want = (c_int::from(!video_done && state.frames.len() < FRAMES)
      | c_int::from(!audio_done && buffered < AHEAD && pending.is_empty()) << 1)
      & !blocked;
    if want != 0 && (state.playing || target.is_some()) {
      drop(state);
      let (mut time, mut width, mut height) = (0., 0, 0);
      let (mut samples, mut count) = (std::ptr::null(), 0);
      let mut kind = unsafe {
        omapp_ffmpeg_next(
          media,
          want,
          &mut time,
          &mut width,
          &mut height,
          &mut samples,
          &mut count,
        )
      };
      if time.is_finite() {
        time += offset;
      }
      let last = kind == 0 && want & 1 != 0 && skipped.is_some();
      if last && let Some(frame) = skipped.take() {
        (time, width, height, kind) = frame;
      }
      match kind {
        1 => {
          blocked = 0;
          let time = if time.is_finite() {
            time
          } else {
            last_frame + 1. / 30.
          };
          let next = time + (time - last_frame).max(0.);
          last_frame = time;
          if !last && target.is_some_and(|target| time < target - 0.02) {
            skipped = Some((time, width, height, 1));
            continue;
          }
          skipped = None;
          let (now, running) = sound.time();
          if running && next <= now && time - converted < 0.1 {
            continue;
          }
          let (width, height) = (width as u32, height as u32);
          let mut surface = std::mem::MaybeUninit::uninit();
          if (host().surfaces)()
            && unsafe { omapp_ffmpeg_surface(media, surface.as_mut_ptr()) } != 0
          {
            let frame = Pixels {
              bytes: std::ptr::null_mut(),
              width,
              height,
              time,
              surface: Some(unsafe { surface.assume_init() }),
            };
            (failures, converted) = (0, time);
            let mut state = lock(&shared.state);
            if state.generation == generation {
              state.frames.push_back(frame);
            }
            continue;
          }
          let spare = lock(&shared.state).spare.pop().filter(|pixels| {
            pixels.surface.is_none() && pixels.width == width && pixels.height == height
          });
          let pixels = spare.or_else(|| {
            let bytes = (host().alloc)(width as usize * height as usize * 4);
            (!bytes.is_null()).then_some(Pixels {
              bytes,
              width,
              height,
              time,
              surface: None,
            })
          });
          let Some(mut pixels) =
            pixels.filter(|pixels| unsafe { omapp_ffmpeg_pixels(media, pixels.bytes) >= 0 })
          else {
            failures += 1;
            if failures == 3 {
              fail("Cannot convert the video frames".into());
              break;
            }
            continue;
          };
          (pixels.time, failures, converted) = (time, 0, time);
          let mut state = lock(&shared.state);
          if state.generation == generation {
            state.frames.push_back(pixels);
          } else {
            state.spare.push(pixels);
          }
        }
        2 => {
          blocked = 0;
          let mut time = if time.is_finite() { time } else { audio_end };
          let step = speed / rate as f64;
          let mut samples =
            unsafe { std::slice::from_raw_parts(samples, count as usize * channels) };
          if let Some(target) = target
            && time < target
          {
            let skip = (((target - time) / step).ceil() as usize).min(count as usize);
            samples = &samples[skip * channels..];
            time += skip as f64 * step;
          }
          audio_end = time + (samples.len() / channels) as f64 * step;
          let state = lock(&shared.state);
          if state.generation == generation && !samples.is_empty() {
            // FFmpeg reuses the sample buffer, so what doesn't fit in the ring waits in a copy.
            let taken = sound.push(samples, time, step);
            pending.extend_from_slice(&samples[taken..]);
            (pending_time, pending_step) = (time + (taken / channels) as f64 * step, step);
          }
        }
        3 => {}
        4 => blocked = want,
        0 => {
          video_done |= want & 1 != 0;
          audio_done |= want & 2 != 0;
        }
        error => {
          fail(format!("Cannot decode the media ({error})"));
          break;
        }
      }
      continue;
    }
    let mut wait = None::<f64>;
    let mut until = |seconds: f64| wait = Some(wait.map_or(seconds, |wait| wait.min(seconds)));
    if state.playing && state.ready {
      let (now, _) = sound.time();
      if let Some(&start) = state.loops.front() {
        if now < start {
          until((start - now) / speed);
        } else if state.looping {
          state.loops.pop_front();
          state.base = start;
          state.events.push("\"looped\"".into());
          waker.wake();
        } else {
          // `loop` turned off after the decoder read the start again.
          state.playing = false;
          state.loops.clear();
          shared.update(&state);
          sound.flush();
          sound.set(Some(start), None, None);
          let State { frames, spare, .. } = &mut *state;
          spare.extend(frames.drain(..).filter(|frame| frame.surface.is_none()));
          pending.clear();
          state.events.push("\"ended\"".into());
          waker.wake();
          continue;
        }
      }
      if video_done && audio_done && state.frames.is_empty() && buffered == 0. {
        state.playing = false;
        shared.update(&state);
        sound.set(
          Some(if duration.is_finite() {
            state.base + duration
          } else {
            now
          }),
          None,
          None,
        );
        state.events.push("\"ended\"".into());
        waker.wake();
        continue;
      }
      if let Some(head) = state.frames.front() {
        let due = (head.time - now) / speed;
        if due > 0. {
          until(due);
        } else if !state.woken {
          state.woken = true;
          waker.wake();
        }
      }
      if !audio_done && blocked & 2 == 0 {
        until((queued - AHEAD / 2.).max(0.005));
      } else if buffered > 0. {
        until(queued + 0.005);
      } else if video_done && state.frames.is_empty() {
        until(0.005);
      }
      let elapsed = tick.elapsed().as_secs_f64();
      if elapsed >= 0.25 {
        tick = Instant::now();
        state.events.push("\"time\"".into());
        waker.wake();
        until(0.25);
      } else {
        until(0.25 - elapsed);
      }
    }
    if state.show && !state.frames.is_empty() && !state.woken {
      state.woken = true;
      waker.wake();
    }
    let Some(wait) = wait else {
      state.parked = Some(Decoder {
        media,
        source,
        waker,
        duration,
        has_video,
        has_audio,
        video_done,
        audio_done,
        speed,
        generation,
        audio_end,
        last_frame,
        target,
        loaded,
        pending,
        pending_time,
        pending_step,
        skipped,
        blocked,
        failures,
        converted,
        tick,
        offset,
      });
      return;
    };
    drop(
      shared
        .signal
        .wait_timeout(
          state,
          Duration::try_from_secs_f64(wait).unwrap_or(Duration::MAX),
        )
        .unwrap_or_else(PoisonError::into_inner),
    );
  }
  unsafe { omapp_ffmpeg_close(media) };
}

impl Media {
  fn close(&mut self, id: u64) {
    if let Some(player) = self.players.remove(&id) {
      if let Some(remote) = &player.stream {
        (remote.0.cancel)(remote.0.data);
      }
      let mut state = lock(&player.shared.state);
      state.closed = true;
      state.frames.clear();
      state.spare.clear();
      player.shared.update(&state);
      player.shared.wake(&mut state);
    }
  }
}

#[unsafe(no_mangle)]
pub extern "C" fn omapp_media_abi() -> u32 {
  ABI
}

/// # Safety
/// `host` points to a `Host`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_media_new(host: *const c_void) -> *mut c_void {
  HOST.get_or_init(|| unsafe { *host.cast::<Host>() });
  Box::into_raw(Box::<Media>::default()).cast()
}

/// # Safety
/// `media` comes from `omapp_media_new` and is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_media_free(media: *mut c_void) {
  let mut media = unsafe { Box::from_raw(media.cast::<Media>()) };
  for id in media.players.keys().copied().collect::<Vec<_>>() {
    media.close(id);
  }
}

/// Starts to load element `id` from `stream` when it is not null, else from the UTF-8 file path, or from a copy
/// of the bytes when `path` is null. The player owns the stream. Its events arrive through `omapp_media_poll`.
///
/// # Safety
/// `media` comes from `omapp_media_new`, and `path` and `bytes` point to `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_media_open(
  media: *mut c_void,
  id: u64,
  path: *const u8,
  bytes: *const u8,
  length: usize,
  stream: *const Stream,
  video: bool,
) {
  let media = unsafe { &mut *media.cast::<Media>() };
  media.close(id);
  let remote = (!stream.is_null()).then(|| Arc::new(Remote(unsafe { *stream })));
  let source = Box::new(if let Some(remote) = &remote {
    Source::Stream(remote.clone())
  } else if path.is_null() {
    Source::Bytes(unsafe { std::slice::from_raw_parts(bytes, length) }.to_vec())
  } else {
    let path = unsafe { std::slice::from_raw_parts(path, length) };
    Source::Path(std::ffi::CString::new(path).unwrap_or_default())
  });
  let shared = Arc::new(Shared {
    state: Mutex::default(),
    signal: Condvar::new(),
    sound: Arc::new(Sound::new()),
  });
  let waker = Waker((host().waker)());
  spawn(&shared, &mut lock(&shared.state), move |shared| {
    open(shared, source, video, waker)
  });
  media.players.insert(
    id,
    Player {
      shared,
      stream: remote,
      video,
      volume: 1.,
      muted: false,
    },
  );
}

/// # Safety
/// `media` comes from `omapp_media_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_media_control(media: *mut c_void, id: u64, op: u32, value: f64) {
  let media = unsafe { &mut *media.cast::<Media>() };
  let Some(player) = media.players.get_mut(&id) else {
    return;
  };
  let shared = &player.shared;
  let mut state = lock(&shared.state);
  match op {
    PLAY => state.playing = true,
    PAUSE => state.playing = false,
    SEEK => {
      let end = state
        .duration
        .filter(|duration| *duration >= 0.)
        .unwrap_or(f64::INFINITY)
        .min(1e9);
      let time = if value.is_finite() {
        value.max(0.).min(end)
      } else {
        0.
      };
      state.generation += 1;
      state.seek = Some(time);
      state.loops.clear();
      state.base = 0.;
      state.ready = false;
      let State { frames, spare, .. } = &mut *state;
      spare.extend(frames.drain(..).filter(|frame| frame.surface.is_none()));
      state.woken = false;
      shared.sound.flush();
      shared.sound.set(Some(time), None, None);
    }
    VOLUME | MUTED => {
      if op == VOLUME {
        player.volume = if value >= 0. {
          value.min(1.) as f32
        } else {
          0.
        };
      } else {
        player.muted = value != 0.;
      }
      let gain = if player.muted { 0. } else { player.volume };
      shared.sound.gain.store(gain.to_bits(), Relaxed);
    }
    // Keep speed within 1/16 to 16 so the integer resampler rate stays valid.
    LOOP => state.looping = value != 0.,
    SPEED if value > 0. && value.is_finite() => {
      let value = value.clamp(1. / 16., 16.);
      state.speed = Some(value);
      shared.sound.set(None, None, Some(value));
    }
    _ => {}
  }
  shared.update(&state);
  shared.wake(&mut state);
}

/// # Safety
/// `media` comes from `omapp_media_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_media_close(media: *mut c_void, id: u64) {
  unsafe { &mut *media.cast::<Media>() }.close(id);
}

/// The current time of element `id` in seconds.
///
/// # Safety
/// `media` comes from `omapp_media_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_media_time(media: *mut c_void, id: u64) -> f64 {
  let media = unsafe { &*media.cast::<Media>() };
  media.players.get(&id).map_or(0., |player| {
    let time = player.shared.sound.time().0;
    lock(&player.shared.state).media(time)
  })
}

/// Writes the events since the last poll as a JSON array of `[id, kind, ...values]`. Kind `frame` means
/// that `omapp_media_frame` has a new frame for the element.
///
/// # Safety
/// `media` comes from `omapp_media_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_media_poll(media: *mut c_void, out: *mut c_void, alloc: Alloc) {
  let media = unsafe { &*media.cast::<Media>() };
  let mut json = String::from("[");
  for (id, player) in &media.players {
    let mut state = lock(&player.shared.state);
    for event in state.events.drain(..) {
      let _ = write!(json, "[{id},{event}],");
    }
    if player.video
      && let Some(head) = state.frames.front()
      && (state.show || head.time <= player.shared.sound.time().0)
    {
      let _ = write!(json, "[{id},\"frame\"],");
    }
  }
  if json.len() > 1 {
    json.pop();
  }
  json.push(']');
  let target = alloc(out, json.len());
  unsafe { std::ptr::copy_nonoverlapping(json.as_ptr(), target, json.len()) };
}

/// Takes the latest due frame of element `id`. The runtime owns its pixels.
///
/// # Safety
/// `media` comes from `omapp_media_new`, and `frame` points to a `Frame`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_media_frame(media: *mut c_void, id: u64, frame: *mut Frame) -> bool {
  let media = unsafe { &*media.cast::<Media>() };
  let Some(player) = media.players.get(&id) else {
    return false;
  };
  let mut state = lock(&player.shared.state);
  let now = player.shared.sound.time().0;
  let mut shown = None;
  while let Some(head) = state.frames.front()
    && (state.show || head.time <= now)
  {
    state.show = false;
    let next = state.frames.pop_front();
    if let Some(late) = std::mem::replace(&mut shown, next)
      && late.surface.is_none()
    {
      state.spare.push(late);
    }
  }
  state.woken = false;
  player.shared.wake(&mut state);
  let Some(pixels) = shown else {
    return false;
  };
  unsafe {
    *frame = Frame {
      pixels: pixels.bytes,
      width: pixels.width,
      height: pixels.height,
      surface: pixels.surface.unwrap_or(std::mem::zeroed()),
      time: state.media(pixels.time),
    }
  };
  std::mem::forget(pixels);
  true
}

/// Copies a surface to BGRA pixels. Returns false when this fails.
///
/// # Safety
/// `handle` comes from a frame and is not released, and `pixels` has `width * height * 4` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_media_read(
  handle: *mut c_void,
  width: u32,
  height: u32,
  pixels: *mut u8,
) -> bool {
  unsafe { omapp_ffmpeg_read(handle, width as c_int, height as c_int, pixels) >= 0 }
}

/// # Safety
/// `handle` comes from a frame, and nothing uses it after this.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_media_release(handle: *mut c_void) {
  unsafe { omapp_ffmpeg_release(handle) }
}

/// Gives the pixels of a frame from `omapp_media_frame` back to element `id`, so its next frames reuse
/// them. They are freed when the element is closed or keeps enough buffers.
///
/// # Safety
/// `media` comes from `omapp_media_new`, and `pixels` comes from `omapp_media_frame` with its size.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_media_recycle(
  media: *mut c_void,
  id: u64,
  pixels: *mut u8,
  width: u32,
  height: u32,
) {
  let media = unsafe { &*media.cast::<Media>() };
  let pixels = Pixels {
    bytes: pixels,
    width,
    height,
    time: 0.,
    surface: None,
  };
  if let Some(player) = media.players.get(&id) {
    let mut state = lock(&player.shared.state);
    if state.spare.len() < FRAMES {
      state.spare.push(pixels);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn events_escape_text_as_json() {
    let text = json("a\"b\\c\n\u{1b}é\u{2028}");
    assert_eq!(text, "\"a\\\"b\\\\c\\u000a\\u001bé\u{2028}\"");
    assert!(text.starts_with('"') && text.ends_with('"'));
  }

  #[test]
  fn sounds_beyond_the_mixer_slots_play_silently() {
    let (control, _events) = mpsc::channel();
    let mixer = Mixer {
      rate: 48000,
      channels: 2,
      retired: Mutex::new(Vec::new()),
      control,
    };
    let sounds: Vec<_> = (0..=PLAYING.len())
      .map(|_| Arc::new(Sound::new()))
      .collect();
    for sound in &sounds {
      mixer.set(sound, true);
    }
    let (extra, mixed) = sounds.split_last().unwrap();
    assert!(mixed.iter().all(|sound| !sound.unmixed.load(Relaxed)));
    assert!(extra.unmixed.load(Relaxed));
    for sound in &sounds {
      mixer.set(sound, false);
    }
    mixer.set(extra, true);
    assert!(PLAYING.iter().all(|slot| slot.load(Relaxed).is_null()));
  }

  #[test]
  fn sounds_queue_play_and_flush_in_whole_frames() {
    let sound = Sound::new();
    sound
      .ring
      .get_or_init(|| ((0..8).map(|_| AtomicU32::new(0)).collect(), 2));
    assert_eq!(sound.push(&[1.; 6], 1., 0.5), 6);
    assert_eq!(sound.push(&[2.; 6], 2.5, 0.5), 2);
    assert_eq!(sound.queued(), 8);
    sound.set(None, Some(true), None);
    let mut out = [0.; 4];
    sound.mix(&mut out, ticks(Instant::now()), ticks(Instant::now()));
    assert_eq!(out, [1.; 4]);
    let (now, running) = sound.time();
    assert!(running && (1. ..1.25).contains(&now), "{now}");
    assert_eq!(sound.push(&[3.; 6], 2.5, 0.5), 4);
    sound.flush();
    assert_eq!(sound.queued(), 0);
    let mut out = [0.; 4];
    sound.mix(&mut out, ticks(Instant::now()), ticks(Instant::now()));
    assert_eq!(out, [0.; 4]);
    assert_eq!(sound.push(&[4.; 2], 7., 0.5), 2);
    sound.set(Some(7.), None, None);
    sound.mix(&mut out, ticks(Instant::now()), ticks(Instant::now()));
    assert_eq!(out, [4., 4., 0., 0.]);
    assert!((7. ..7.25).contains(&sound.time().0));
  }

  #[test]
  fn output_samples_convert_to_the_device_format() {
    let mut words = [0u16; 3];
    let mut data =
      unsafe { cpal::Data::from_parts(words.as_mut_ptr().cast(), 3, cpal::SampleFormat::U16) };
    convert::<u16>(&mut data, &[0., 1., -2.]);
    assert_eq!(words, [32768, 65535, 0]);
    let mut longs = [0i32; 3];
    let mut data =
      unsafe { cpal::Data::from_parts(longs.as_mut_ptr().cast(), 3, cpal::SampleFormat::I32) };
    convert::<i32>(&mut data, &[0., 2., -1.]);
    assert_eq!(longs, [0, i32::MAX, i32::MIN]);
  }

  #[test]
  fn the_clock_waits_for_the_output_latency() {
    let sound = Sound::new();
    sound
      .ring
      .get_or_init(|| ((0..8).map(|_| AtomicU32::new(0)).collect(), 2));
    sound.push(&[1.; 8], 1., 0.5);
    sound.set(None, Some(true), None);
    let now = ticks(Instant::now());
    sound.mix(&mut [0.; 4], now, now + 200_000_000);
    let time = sound.time().0;
    assert!((0.75..0.85).contains(&time), "{time}");
  }

  #[test]
  fn wave_files_decode_resample_and_seek() {
    let file = |tag: u16, channels: u16, rate: u32, width: u16, data: &[u8]| {
      let mut bytes = b"RIFF\0\0\0\0WAVELIST\x03\0\0\0abc\0fmt \x10\0\0\0".to_vec();
      bytes.extend(tag.to_le_bytes());
      bytes.extend(channels.to_le_bytes());
      bytes.extend(rate.to_le_bytes());
      bytes.extend((rate * (channels * width) as u32).to_le_bytes());
      bytes.extend((channels * width).to_le_bytes());
      bytes.extend((width * 8).to_le_bytes());
      bytes.extend(b"data");
      bytes.extend((data.len() as u32).to_le_bytes());
      bytes.extend(data);
      std::io::Cursor::new(bytes)
    };
    let all = |mut wave: wave::Wave| {
      let mut samples = Vec::new();
      while let Some((_, block)) = wave.next().unwrap() {
        samples.extend_from_slice(block);
      }
      samples
    };
    let pcm = |values: &[i16]| {
      values
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect::<Vec<_>>()
    };
    let stereo = pcm(&[16384, -32768, 0, 8192]);
    assert_eq!(
      all(wave::open(file(1, 2, 8000, 2, &stereo), 8000., 2).unwrap()),
      [0.5, -1., 0., 0.25]
    );
    assert_eq!(
      all(wave::open(file(1, 2, 8000, 2, &stereo), 8000., 1).unwrap()),
      [-0.25, 0.125]
    );
    assert_eq!(
      all(wave::open(file(1, 1, 8000, 1, &[255, 64]), 8000., 3).unwrap()),
      [127. / 128., 127. / 128., 0., -0.5, -0.5, 0.]
    );
    assert_eq!(
      all(wave::open(file(1, 1, 8000, 3, &[0, 0, 64, 0, 0, 192]), 8000., 1).unwrap()),
      [0.5, -0.5]
    );
    let floats: Vec<u8> = [0.25f32, -0.75]
      .iter()
      .flat_map(|v| v.to_le_bytes())
      .collect();
    assert_eq!(
      all(wave::open(file(3, 1, 8000, 4, &floats), 8000., 1).unwrap()),
      [0.25, -0.75]
    );
    let ramp = pcm(&[0, 8192, 16384, 24576]);
    let doubled = all(wave::open(file(1, 1, 4000, 2, &ramp), 8000., 1).unwrap());
    assert_eq!(doubled.len(), 8);
    assert_eq!(doubled[2..5], [0.25, 0.375, 0.5]);
    let mut wave = wave::open(file(1, 1, 4000, 2, &ramp), 4000., 1).unwrap();
    wave.seek(0.0005);
    assert_eq!(wave.next().unwrap(), Some((0.0005, &[0.5, 0.75][..])));
    assert_eq!(wave.next().unwrap(), None);
    wave.seek(9.);
    assert_eq!(wave.next().unwrap(), None);
    assert!(wave::open(file(6, 1, 8000, 1, &[0]), 8000., 1).is_none());
    assert!(wave::open(file(1, 0, 8000, 2, &[0, 0]), 8000., 1).is_none());
    assert!(
      wave::open(
        std::io::Cursor::new(b"ID3\x04 not a wave file".to_vec()),
        8000.,
        1
      )
      .is_none()
    );
  }

  #[test]
  fn seeks_stay_in_the_media() {
    let mut media = Media::default();
    let shared = Arc::new(Shared {
      state: Mutex::default(),
      signal: Condvar::new(),
      sound: Arc::new(Sound::new()),
    });
    media.players.insert(
      1,
      Player {
        shared: shared.clone(),
        stream: None,
        video: false,
        volume: 1.,
        muted: false,
      },
    );
    for (duration, value, expected) in [
      (None, 1e300, 1e9),
      (Some(2.5), 1e300, 2.5),
      (Some(f64::INFINITY), -1., 0.),
      (Some(f64::NAN), 3., 3.),
      (Some(2.5), f64::NAN, 0.),
    ] {
      lock(&shared.state).duration = duration;
      unsafe { omapp_media_control((&raw mut media).cast(), 1, SEEK, value) };
      assert_eq!(lock(&shared.state).seek, Some(expected));
      assert_eq!(shared.sound.time().0, expected);
    }
  }

  // A player of `frames` 16-bit samples at 8 kHz, which plays without the audio output.
  fn wave_player(frames: usize) -> (*mut c_void, Arc<Shared>, Vec<u8>) {
    extern "C" fn waker() -> *mut c_void {
      std::ptr::null_mut()
    }
    extern "C" fn wake(_: *mut c_void) {}
    extern "C" fn alloc(length: usize) -> *mut u8 {
      Box::into_raw(vec![0u8; length].into_boxed_slice()).cast()
    }
    extern "C" fn free(bytes: *mut u8, length: usize) {
      drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(bytes, length)) });
    }
    extern "C" fn surfaces() -> bool {
      false
    }
    let host = Host {
      waker,
      wake,
      drop_waker: wake,
      alloc,
      free,
      surfaces,
    };
    let media = unsafe { omapp_media_new((&raw const host).cast()) };
    let data: Vec<u8> = (0..frames).flat_map(|_| 16384i16.to_le_bytes()).collect();
    let mut bytes =
      b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data"
        .to_vec();
    bytes.extend((data.len() as u32).to_le_bytes());
    bytes.extend(data);
    unsafe {
      omapp_media_open(
        media,
        1,
        std::ptr::null(),
        bytes.as_ptr(),
        bytes.len(),
        std::ptr::null(),
        false,
      )
    };
    let shared = unsafe { &*media.cast::<Media>() }.players[&1]
      .shared
      .clone();
    shared.sound.unmixed.store(true, Relaxed);
    (media, shared, bytes)
  }

  fn wait(shared: &Shared, done: &dyn Fn(&State) -> bool) {
    let start = Instant::now();
    while !done(&lock(&shared.state)) {
      assert!(start.elapsed() < Duration::from_secs(10));
      std::thread::sleep(Duration::from_millis(1));
    }
  }

  #[test]
  fn loops_read_the_start_before_the_end() {
    let (media, shared, _bytes) = wave_player(2000);
    wait(&shared, &|state| state.ready);
    lock(&shared.state).events.clear();
    unsafe { omapp_media_control(media, 1, LOOP, 1.) };
    unsafe { omapp_media_control(media, 1, PLAY, 0.) };
    let (mut ahead, mut events) = (false, Vec::new());
    while events.len() < 4 {
      let mut state = lock(&shared.state);
      let now = shared.sound.time().0;
      ahead |= state.loops.front().is_some_and(|start| now < *start);
      events.extend(state.events.drain(..).filter(|event| event != "\"time\""));
      assert!((0. ..=0.25).contains(&state.media(now)), "{now}");
      drop(state);
      std::thread::sleep(Duration::from_millis(1));
    }
    assert!(ahead, "The player read the start only after the end");
    assert!(
      events.iter().all(|event| event == "\"looped\""),
      "{events:?}"
    );
    unsafe { omapp_media_control(media, 1, LOOP, 0.) };
    wait(&shared, &|state| !state.playing);
    let mut state = lock(&shared.state);
    state.events.retain(|event| event != "\"time\"");
    assert_eq!(state.events, ["\"ended\""]);
    let time = state.media(shared.sound.time().0);
    assert!((0.24..=0.25).contains(&time), "{time}");
    drop(state);
    unsafe { omapp_media_free(media) };
  }

  #[test]
  fn paused_players_keep_their_bytes() {
    // One second fills the ring at any output rate, also 8 kHz mono without an output.
    let (media, shared, bytes) = wave_player(8000);
    wait(&shared, &|state| state.parked.is_some() && state.ready);
    // A paused player starts no thread for frames and controls.
    for _ in 0..100 {
      let mut frame = unsafe { std::mem::zeroed() };
      assert!(!unsafe { omapp_media_frame(media, 1, &mut frame) });
      unsafe { omapp_media_control(media, 1, VOLUME, 0.5) };
      assert!(lock(&shared.state).parked.is_some());
    }
    // Freed bytes would get these values.
    let reused: Vec<_> = (0..64).map(|_| vec![0x55u8; bytes.len()]).collect();
    unsafe { omapp_media_control(media, 1, PLAY, 0.) };
    wait(&shared, &|state| {
      state.events.iter().any(|event| event == "\"ended\"")
    });
    let (ring, channels) = shared.sound.ring.get().unwrap();
    assert!(
            ring.iter()
                .enumerate()
                .all(|(index, sample)| index % channels >= 2
                    || f32::from_bits(sample.load(Relaxed)) == 0.5)
        );
    drop(reused);
    unsafe { omapp_media_free(media) };
  }
}
