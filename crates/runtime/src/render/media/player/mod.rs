mod capture;
mod codec;
mod download;
mod sound;
mod wave;

use crate::engine::Waker;
use anyhow::{Context, Result};
pub use capture::{TONE, access};
use codec::Library;
use codec::{Codec, Held, Input, Step};
use download::Download;
pub use download::WAITS;
use rustc_hash::FxHashMap;
use serde_json::{Value, json};
use sound::{Sound, Stretch, mixer};
use std::{
  collections::VecDeque,
  path::Path,
  sync::{
    Arc, Condvar, Mutex, MutexGuard, PoisonError,
    atomic::{AtomicU32, Ordering::Relaxed},
  },
  time::{Duration, Instant},
};

const PLAY: u32 = 0;
const PAUSE: u32 = 1;
const SEEK: u32 = 2;
const VOLUME: u32 = 3;
const MUTED: u32 = 4;
const SPEED: u32 = 5;
const LOOP: u32 = 6;
const PITCH: u32 = 7;
const START: u32 = 8;

const AHEAD: f64 = 0.3;
const FRAMES: usize = 3;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
  mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Picture {
  // Empty for a surface.
  pixels: Vec<u8>,
  width: u32,
  height: u32,
  time: f64,
  surface: Option<Held>,
}

#[derive(Default)]
struct State {
  playing: bool,
  ready: bool,
  closed: bool,
  seek: Option<f64>,
  speed: Option<f64>,
  // Whether a speed keeps the pitch, as `preservesPitch` says.
  pitch: Option<bool>,
  generation: u64,
  frames: VecDeque<Picture>,
  spare: Vec<Picture>,
  show: bool,
  woken: bool,
  // Each is `[kind, ...values]`.
  events: Vec<Value>,
  duration: Option<f64>,
  parked: Option<Decoder>,
  looping: bool,
  // With `loop`, the clock goes on at the end, so the clock times where the next loops start, and that of the loop
  // that plays.
  loops: VecDeque<f64>,
  base: f64,
  has_video: bool,
  has_audio: bool,
  // Playing stopped because a read waits for bytes.
  stalled: bool,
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
  download: Option<Arc<Download>>,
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
      || state.pitch.is_some()
      || state.show && !state.frames.is_empty();
    if let Some(decoder) = state
      .parked
      .take_if(|decoder| busy || decoder.target.is_some())
    {
      let waker = decoder.waker.clone();
      spawn(self, state, &waker, move |shared| run(shared, decoder));
    }
  }

  // Stops the clock when the played media runs out while a read waits for bytes, as Chrome does. Returns false when
  // it can't stop the clock again before the read ends, because only the decoder makes the player ready.
  fn waiting(&self, state: &mut State, waker: &Waker) -> bool {
    let dry =
      state.has_video && state.frames.is_empty() || state.has_audio && self.sound.queued() == 0;
    if state.playing && state.ready && !state.closed && dry {
      (state.ready, state.stalled) = (false, true);
      self.update(state);
      state.events.push(json!(["waiting"]));
      waker.wake();
    }
    state.ready && !state.closed
  }

  fn update(&self, state: &State) {
    let running = state.playing && state.ready && !state.closed;
    // A sound without a ring has no audio track, so it takes no slot and doesn't run the output.
    if self.sound.run(running)
      && self.sound.ring.get().is_some()
      && let Some(mixer) = mixer()
    {
      mixer.set(&self.sound, running);
    }
  }
}

struct Element {
  shared: Arc<Shared>,
  video: bool,
  volume: f32,
  muted: bool,
}

impl Drop for Element {
  fn drop(&mut self) {
    if let Some(download) = &self.shared.download {
      download.cancel();
    }
    let mut state = lock(&self.shared.state);
    state.closed = true;
    state.frames.clear();
    state.spare.clear();
    self.shared.update(&state);
    self.shared.wake(&mut state);
  }
}

// The decoder and its progress, kept while the player has no thread.
struct Decoder {
  codec: Codec,
  waker: Waker,
  duration: f64,
  has_video: bool,
  has_audio: bool,
  video_done: bool,
  audio_done: bool,
  speed: f64,
  pitch: bool,
  stretch: Stretch,
  generation: u64,
  audio_end: f64,
  last_frame: f64,
  target: Option<f64>,
  loaded: bool,
  pending: Vec<f32>,
  pending_time: f64,
  pending_step: f64,
  skipped: Option<(f64, u32, u32)>,
  blocked: u8,
  failures: u32,
  converted: f64,
  tick: Instant,
  // The clock time of the start of the loop that the decoder reads.
  offset: f64,
  // The media gave a frame or a sample since its start, so it can loop.
  filled: bool,
}

fn spawn(
  shared: &Arc<Shared>,
  state: &mut State,
  waker: &Waker,
  work: impl FnOnce(Arc<Shared>) + Send + 'static,
) {
  let player = shared.clone();
  if let Err(error) = std::thread::Builder::new()
    .name("omapp-media".into())
    .spawn(move || work(player))
  {
    state.events.push(json!(["error", 4, error.to_string()]));
    waker.wake();
  }
}

fn open(
  shared: Arc<Shared>,
  library: Option<&'static Library>,
  input: Input,
  video: bool,
  waker: Waker,
) {
  let (rate, channels) = mixer().map_or((8000, 1), |mixer| (mixer.rate, mixer.channels));
  let event = |event: Value| {
    lock(&shared.state).events.push(event);
    waker.wake();
  };
  let (codec, info) = match Codec::open(library, input, video, rate, channels) {
    Ok(opened) => opened,
    Err(error) => {
      return event(json!([
        "error",
        4,
        format!("Cannot open the media: {error}")
      ]));
    }
  };
  let duration = info.duration;
  let (has_video, has_audio) = (info.width > 0, info.audio != 0);
  {
    let mut state = lock(&shared.state);
    (state.duration, state.has_video, state.has_audio) = (Some(duration), has_video, has_audio);
  }
  // An infinite duration is null in JSON.
  event(json!([
    "meta",
    duration,
    info.width,
    info.height,
    info.audio
  ]));
  if has_audio {
    let length = ((rate as usize * channels) as f64 * AHEAD) as usize;
    let ring = (0..length.next_power_of_two()).map(|_| AtomicU32::new(0));
    shared.sound.ring.get_or_init(|| (ring.collect(), channels));
  }
  let decoder = Decoder {
    codec,
    waker,
    duration,
    has_video,
    has_audio,
    video_done: !has_video,
    audio_done: !has_audio,
    speed: 1.,
    pitch: true,
    stretch: Stretch::new(rate, channels),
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
    filled: false,
  };
  run(shared, decoder);
}

fn run(shared: Arc<Shared>, decoder: Decoder) {
  let Decoder {
    mut codec,
    waker,
    duration,
    has_video,
    has_audio,
    mut video_done,
    mut audio_done,
    mut speed,
    mut pitch,
    mut stretch,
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
    mut filled,
  } = decoder;
  let output = mixer().map(|mixer| (mixer.rate, mixer.channels));
  let (rate, channels) = output.unwrap_or((8000, 1));
  let fail = |message: String| {
    let network = shared
      .download
      .as_ref()
      .is_some_and(|download| download.failed());
    let mut state = lock(&shared.state);
    state.ready = false;
    shared.update(&state);
    state
      .events
      .push(json!(["error", if network { 2 } else { 3 }, message]));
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
      let _ = codec.seek(time);
      (video_done, audio_done) = (!has_video, !has_audio);
      (audio_end, last_frame, target, skipped) = (time, time - 1. / 30., Some(time), None);
      (blocked, converted, offset) = (0, f64::NEG_INFINITY, 0.);
      // A seek to the end gives nothing, and the media still loops.
      filled = true;
      pending.clear();
      stretch.clear();
      continue;
    }
    // Reads the start again at the end, so the loop has no gap.
    if video_done && audio_done && target.is_none() && state.looping && filled {
      drop(state);
      if codec.seek(0.).is_err() {
        fail("Cannot loop the media".into());
        break;
      }
      offset = if duration.is_finite() && duration > 0. {
        offset + duration
      } else {
        audio_end.max(last_frame)
      };
      (video_done, audio_done, filled) = (!has_video, !has_audio, false);
      let mut state = lock(&shared.state);
      if state.generation == generation {
        state.loops.push_back(offset);
      }
      continue;
    }
    if state.speed.is_some() || state.pitch.is_some() {
      speed = state.speed.take().unwrap_or(speed);
      pitch = state.pitch.take().unwrap_or(pitch);
      codec.set_speed(if pitch { 1. } else { speed });
      stretch.clear();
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
        .push(json!([if loaded { "seeked" } else { "loaded" }]));
      loaded = true;
      shared.update(&state);
      waker.wake();
    }
    if state.stalled && ready && state.generation == generation {
      (state.stalled, state.ready) = (false, true);
      state.events.push(json!(["playing"]));
      shared.update(&state);
      waker.wake();
    }
    let want = (u8::from(!video_done && state.frames.len() < FRAMES)
      | u8::from(!audio_done && buffered < AHEAD && pending.is_empty()) << 1)
      & !blocked;
    if want != 0 && (state.playing || target.is_some()) {
      drop(state);
      let mut step = codec.next(want, channels);
      let last = matches!(step, Ok(Step::End)) && want & 1 != 0 && skipped.is_some();
      if last && let Some((time, width, height)) = skipped.take() {
        step = Ok(Step::Video(time - offset, width, height));
      }
      match step {
        Ok(Step::Video(time, width, height)) => {
          (blocked, filled) = (0, true);
          let time = if time.is_finite() {
            time + offset
          } else {
            last_frame + 1. / 30.
          };
          let next = time + (time - last_frame).max(0.);
          last_frame = time;
          if !last && target.is_some_and(|target| time < target - 0.02) {
            skipped = Some((time, width, height));
            continue;
          }
          skipped = None;
          let (now, running) = sound.time();
          if running && next <= now && time - converted < 0.1 {
            continue;
          }
          if renderer::supports_surfaces()
            && let Some(surface) = codec.surface()
          {
            let frame = Picture {
              pixels: Vec::new(),
              width,
              height,
              time,
              surface: Some(surface),
            };
            (failures, converted) = (0, time);
            let mut state = lock(&shared.state);
            if state.generation == generation {
              state.frames.push_back(frame);
            }
            continue;
          }
          let spare = lock(&shared.state).spare.pop().filter(|picture| {
            picture.surface.is_none() && picture.width == width && picture.height == height
          });
          let length = width as usize * height as usize * 4;
          let mut picture = spare.unwrap_or(Picture {
            pixels: Vec::new(),
            width,
            height,
            time,
            surface: None,
          });
          // Media files pick the frame size, so a failed allocation is an error instead of an abort.
          let fits = !picture.pixels.is_empty() || picture.pixels.try_reserve_exact(length).is_ok();
          if !fits || !unsafe { codec.pixels(picture.pixels.as_mut_ptr()) } {
            failures += 1;
            if failures == 3 {
              fail("Cannot convert the video frames".into());
              break;
            }
            continue;
          }
          unsafe { picture.pixels.set_len(length) };
          (picture.time, failures, converted) = (time, 0, time);
          let mut state = lock(&shared.state);
          if state.generation == generation {
            state.frames.push_back(picture);
          } else {
            state.spare.push(picture);
          }
        }
        Ok(Step::Audio(time, mut samples)) => {
          blocked = 0;
          filled |= !samples.is_empty();
          let mut time = if time.is_finite() {
            time + offset
          } else {
            audio_end
          };
          let step = speed / rate as f64;
          if pitch && speed != 1. {
            (samples, time) = stretch.run(samples, time, speed, rate as f64);
          }
          if let Some(target) = target
            && time < target
          {
            let skip = (((target - time) / step).ceil() as usize).min(samples.len() / channels);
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
        Ok(Step::Blocked) => blocked = want,
        Ok(Step::End) => {
          video_done |= want & 1 != 0;
          // The last windows of a stretch, unless a loop goes on with the start.
          if want & 2 != 0 && pitch && speed != 1. && !lock(&shared.state).looping {
            let silence = vec![0.; rate as usize / 10 * channels];
            let (samples, time) = stretch.run(&silence, audio_end, speed, rate as f64);
            let step = speed / rate as f64;
            let state = lock(&shared.state);
            if state.generation == generation && !samples.is_empty() {
              let taken = sound.push(samples, time, step);
              pending.extend_from_slice(&samples[taken..]);
              (pending_time, pending_step) = (time + (taken / channels) as f64 * step, step);
            }
            stretch.clear();
          }
          audio_done |= want & 2 != 0;
        }
        Err(error) => {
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
          state.events.push(json!(["looped"]));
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
          state.events.push(json!(["ended"]));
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
        state.events.push(json!(["ended"]));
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
        state.events.push(json!(["time"]));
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
        codec,
        waker,
        duration,
        has_video,
        has_audio,
        video_done,
        audio_done,
        speed,
        pitch,
        stretch,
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
        filled,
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
}

pub fn ffmpeg_name(platform: &str) -> &'static str {
  match platform {
    "macos" => "libFFmpeg.dylib",
    "windows" => "FFmpeg.dll",
    _ => "libFFmpeg.so",
  }
}

pub enum Source<'a> {
  File(&'a Path),
  Bytes(&'a [u8]),
  // An http or https URL, or one of a `protocol.handle()` scheme, which downloads while the media plays.
  Url(&'a str),
}

// The media elements of a window.
#[derive(Default)]
pub struct Player {
  elements: FxHashMap<u64, Element>,
  // The stream id of the frames of each element and the number of the last one.
  streams: FxHashMap<u64, [u64; 2]>,
  // The audio inputs that the page opened, their events, and the last id of an input, a tap or a device list.
  inputs: FxHashMap<u64, capture::Input>,
  input_events: capture::Events,
  input_id: u64,
}

impl Player {
  /// Starts to load `source` for element `id`. `poll` gives its events.
  pub fn open(&mut self, id: u64, source: Source, video: bool, ffmpeg: bool) -> Result<()> {
    let library = ffmpeg.then(codec::library).transpose()?;
    let input = match source {
      Source::File(path) => Input::Path(
        path
          .to_str()
          .context("The media path is not UTF-8")?
          .to_owned(),
      ),
      Source::Bytes(bytes) => Input::Bytes(bytes.to_vec()),
      Source::Url(url) => Input::Stream(Download::new(url)),
    };
    let download = match &input {
      Input::Stream(download) => Some(download.clone()),
      _ => None,
    };
    let shared = Arc::new(Shared {
      state: Mutex::default(),
      signal: Condvar::new(),
      sound: Arc::new(Sound::new()),
      download,
    });
    let waker = Waker::current();
    if let Some(download) = &shared.download {
      let (weak, waker) = (Arc::downgrade(&shared), waker.clone());
      download.on_wait(Box::new(move || {
        (weak.upgrade()).is_some_and(|shared| shared.waiting(&mut lock(&shared.state), &waker))
      }));
    }
    self.elements.remove(&id);
    spawn(
      &shared,
      &mut lock(&shared.state),
      &waker.clone(),
      move |shared| open(shared, library, input, video, waker),
    );
    self.elements.insert(
      id,
      Element {
        shared,
        video,
        volume: 1.,
        muted: false,
      },
    );
    Ok(())
  }

  pub fn control(&mut self, id: u64, op: u32, value: f64) {
    let Some(element) = self.elements.get_mut(&id) else {
      return;
    };
    let shared = &element.shared;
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
        (state.ready, state.stalled) = (false, false);
        let State { frames, spare, .. } = &mut *state;
        spare.extend(frames.drain(..).filter(|frame| frame.surface.is_none()));
        state.woken = false;
        shared.sound.flush();
        shared.sound.set(Some(time), None, None);
      }
      VOLUME | MUTED => {
        if op == VOLUME {
          element.volume = if value >= 0. {
            value.min(1.) as f32
          } else {
            0.
          };
        } else {
          element.muted = value != 0.;
        }
        let gain = if element.muted { 0. } else { element.volume };
        shared.sound.gain.store(gain.to_bits(), Relaxed);
      }
      LOOP => state.looping = value != 0.,
      START => {
        let at = Instant::now() + Duration::from_secs_f64(value.clamp(0., 60.));
        shared.sound.start.store(sound::ticks(at).max(1), Relaxed);
      }
      PITCH => state.pitch = Some(value != 0.),
      // Keep speed within 1/16 to 16 so the integer resampler rate stays valid.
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

  pub fn close(&mut self, id: u64) {
    self.streams.remove(&id);
    self.elements.remove(&id);
  }

  /// The current time of element `id` in seconds.
  pub fn time(&self, id: u64) -> f64 {
    self.elements.get(&id).map_or(0., |element| {
      let time = element.shared.sound.time().0;
      lock(&element.shared.state).media(time)
    })
  }

  /// Whether a remote source still downloads, and whether its load moved since the last call.
  pub fn network(&self, id: u64) -> (bool, bool, bool) {
    let download = self
      .elements
      .get(&id)
      .and_then(|element| element.shared.download.as_ref());
    download.map_or((false, false, false), |download| download.progress())
  }

  /// The end of the seekable range and the buffered time ranges of element `id`. As in Chrome, the downloaded bytes
  /// of a remote source map to times in proportion to the size, and a server without range requests seeks only to
  /// the start.
  pub fn ranges(&self, id: u64) -> (f64, Vec<[f64; 2]>) {
    let Some(element) = self.elements.get(&id) else {
      return (0., Vec::new());
    };
    let Some(duration) = lock(&element.shared.state).duration else {
      return (0., Vec::new());
    };
    let Some(download) = &element.shared.download else {
      return (duration, vec![[0., duration]]);
    };
    let (size, loaded, ranges) = download.loaded();
    let seekable = if ranges == Some(false) && duration.is_finite() {
      0.
    } else {
      duration
    };
    let buffered = match size {
      Some(size) if size > 0 && duration.is_finite() => loaded
        .iter()
        .map(|range| range.map(|at| (at.min(size) as f64 / size as f64) * duration))
        .collect(),
      _ => Vec::new(),
    };
    (seekable, buffered)
  }

  /// The events since the last poll, as `[id, kind, ...values]`. Kind `frame` means that `frame` has a new
  /// frame for the element.
  pub fn poll(&mut self) -> Vec<Value> {
    let mut events = std::mem::take(&mut *lock(&self.input_events));
    for (&id, element) in &self.elements {
      let mut state = lock(&element.shared.state);
      for mut event in state.events.drain(..) {
        if let Value::Array(values) = &mut event {
          values.insert(0, id.into());
        }
        events.push(event);
      }
      if element.video
        && let Some(head) = state.frames.front()
        && (state.show || head.time <= element.shared.sound.time().0)
      {
        events.push(json!([id, "frame"]));
      }
    }
    events
  }

  /// The latest due frame of element `id` and its media time.
  pub fn frame(&mut self, id: u64) -> Option<(renderer::RenderImage, f64)> {
    let element = self.elements.get(&id)?;
    let mut state = lock(&element.shared.state);
    let now = element.shared.sound.time().0;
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
    element.shared.wake(&mut state);
    let picture = shown?;
    let time = state.media(picture.time);
    let (width, height) = (picture.width, picture.height);
    if let Some(surface) = picture.surface {
      let image = renderer::RenderImage::from_surface(width, height, Arc::new(surface));
      return Some((image, time));
    }
    let stream = self
      .streams
      .entry(id)
      .or_insert([renderer::Stream::new_id(), 0]);
    stream[1] += 1;
    let image = renderer::RenderImage::new(width, height, picture.pixels);
    Some((
      image.streamed(renderer::Stream {
        id: stream[0],
        frame: stream[1],
        changed: [0, 0, width, height],
      }),
      time,
    ))
  }

  /// Does an `input.` operation of the page. The answers of `devices` and `open` come with `poll`, as
  /// `["input", id, kind, ...values]`.
  pub fn input(&mut self, op: &str, args: &Value) -> Result<Value> {
    let input = || {
      (args[0].as_u64())
        .and_then(|id| self.inputs.get(&id))
        .context("Unknown audio input")
    };
    let tap = args[1].as_u64().unwrap_or(0);
    match op {
      "access" => return Ok(json!(capture::access())),
      "devices" | "open" | "tap" => {
        self.input_id += 1;
        let (id, events, waker) = (self.input_id, self.input_events.clone(), Waker::current());
        match op {
          "devices" => capture::devices(id, events, waker),
          "open" => {
            let (device, exact, stereo) = (
              args[0].as_str().map(str::to_owned),
              args[1] == true,
              args[2] == true,
            );
            let input = capture::open(id, device, exact, stereo, events, waker);
            self.inputs.insert(id, input);
          }
          _ => input()?.tap(
            id,
            args[1].as_u64().context("Expected a sample rate")? as u32,
          ),
        }
        return Ok(json!(id));
      }
      "read" => {
        let samples = input()?.read(tap);
        // SAFETY: the bytes of the samples, which the copy below reads only.
        let bytes =
          unsafe { std::slice::from_raw_parts(samples.as_ptr().cast::<u8>(), samples.len() * 4) };
        return Ok(crate::engine::payload::write(
          bytes::Bytes::copy_from_slice(bytes),
        ));
      }
      "untap" => input()?.untap(tap),
      "close" => drop(self.inputs.remove(&args[0].as_u64().unwrap_or(0))),
      _ => anyhow::bail!("Unknown media operation: input.{op}"),
    }
    Ok(Value::Null)
  }

  /// Gives the pixels of a frame back to element `id`, so its next frames reuse them.
  pub fn recycle(&mut self, id: u64, image: renderer::RenderImage) {
    let Some(element) = self.elements.get(&id) else {
      return;
    };
    let size = image.size();
    let pixels = image.into_bytes();
    // A surface has no pixels.
    if pixels.is_empty() {
      return;
    }
    let mut state = lock(&element.shared.state);
    if state.spare.len() < FRAMES {
      state.spare.push(Picture {
        pixels,
        width: size.width as u32,
        height: size.height as u32,
        time: 0.,
        surface: None,
      });
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn seeks_stay_in_the_media() {
    let mut player = Player::default();
    let shared = Arc::new(Shared {
      state: Mutex::default(),
      signal: Condvar::new(),
      sound: Arc::new(Sound::new()),
      download: None,
    });
    player.elements.insert(
      1,
      Element {
        shared: shared.clone(),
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
      player.control(1, SEEK, value);
      assert_eq!(lock(&shared.state).seek, Some(expected));
      assert_eq!(shared.sound.time().0, expected);
    }
  }

  // A player of `frames` 16-bit samples at 8 kHz, which plays without the audio output.
  fn wave_player(frames: usize) -> (Player, Arc<Shared>, usize) {
    let data: Vec<u8> = (0..frames).flat_map(|_| 16384i16.to_le_bytes()).collect();
    let mut bytes =
      b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data"
        .to_vec();
    bytes.extend((data.len() as u32).to_le_bytes());
    bytes.extend(data);
    let mut player = Player::default();
    player.open(1, Source::Bytes(&bytes), false, false).unwrap();
    let shared = player.elements[&1].shared.clone();
    shared.sound.unmixed.store(true, Relaxed);
    (player, shared, bytes.len())
  }

  // As in Chrome, a 440 Hz sine at speed 1.5 keeps its pitch with `preservesPitch`, and goes up to 660 Hz without.
  #[test]
  fn stretches_keep_the_pitch() {
    let rate = 48000u32;
    let data: Vec<u8> = (0..rate)
      .flat_map(|at| {
        let phase = at as f64 * 440. * std::f64::consts::TAU / rate as f64;
        ((phase.sin() * 16000.) as i16).to_le_bytes()
      })
      .collect();
    let mut bytes = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    bytes.extend(rate.to_le_bytes());
    bytes.extend((rate * 2).to_le_bytes());
    bytes.extend(b"\x02\0\x10\0data");
    bytes.extend((data.len() as u32).to_le_bytes());
    bytes.extend(data);
    let play = |speed: f64, stretch: Option<&mut Stretch>| {
      let mut wave = wave::open(std::io::Cursor::new(bytes.clone()), rate as f64, 1).unwrap();
      wave.speed = speed;
      let mut out = Vec::new();
      let mut stretch = stretch;
      while let Some((time, samples)) = wave.next().unwrap() {
        match stretch.as_deref_mut() {
          Some(stretch) => out.extend_from_slice(stretch.run(samples, time, 1.5, rate as f64).0),
          None => out.extend_from_slice(samples),
        }
      }
      // Rising zero crossings for each second, away from the ends.
      let middle = &out[out.len() / 8..out.len() * 7 / 8];
      let rises = middle
        .windows(2)
        .filter(|pair| pair[0] < 0. && pair[1] >= 0.)
        .count();
      (out.len(), rises as f64 * rate as f64 / middle.len() as f64)
    };
    let (length, pitch) = play(1.5, None);
    assert!(
      (length as i64 - 32000).abs() < 100 && (pitch - 660.).abs() < 5.,
      "{length} {pitch}"
    );
    let (length, pitch) = play(1., Some(&mut Stretch::new(rate, 1)));
    assert!(
      (length as i64 - 32000).abs() < 2000 && (pitch - 440.).abs() < 5.,
      "{length} {pitch}"
    );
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
    let (mut player, shared, _) = wave_player(2000);
    wait(&shared, &|state| state.ready);
    lock(&shared.state).events.clear();
    player.control(1, LOOP, 1.);
    player.control(1, PLAY, 0.);
    let (mut ahead, mut events) = (false, Vec::new());
    while events.len() < 4 {
      let mut state = lock(&shared.state);
      let now = shared.sound.time().0;
      ahead |= state.loops.front().is_some_and(|start| now < *start);
      events.extend(
        state
          .events
          .drain(..)
          .filter(|event| *event != json!(["time"])),
      );
      assert!((0. ..=0.25).contains(&state.media(now)), "{now}");
      drop(state);
      std::thread::sleep(Duration::from_millis(1));
    }
    assert!(ahead, "The player read the start only after the end");
    assert!(
      events.iter().all(|event| *event == json!(["looped"])),
      "{events:?}"
    );
    player.control(1, LOOP, 0.);
    wait(&shared, &|state| !state.playing);
    let mut state = lock(&shared.state);
    state.events.retain(|event| *event != json!(["time"]));
    assert_eq!(state.events, [json!(["ended"])]);
    let time = state.media(shared.sound.time().0);
    assert!((0.24..=0.25).contains(&time), "{time}");
    drop(state);
    drop(player);
  }

  #[test]
  fn loops_without_samples_end() {
    let (mut player, shared, _) = wave_player(0);
    player.control(1, LOOP, 1.);
    wait(&shared, &|state| state.ready);
    player.control(1, PLAY, 0.);
    wait(&shared, &|state| {
      assert!(state.loops.len() < 100, "The player loops without samples");
      state.events.iter().any(|event| *event == json!(["ended"]))
    });
    // A seek to the end gives no samples either, but the media still loops.
    let (mut player, shared, _) = wave_player(2000);
    player.control(1, LOOP, 1.);
    wait(&shared, &|state| state.ready);
    player.control(1, SEEK, 0.25);
    wait(&shared, &|state| state.ready);
    player.control(1, PLAY, 0.);
    wait(&shared, &|state| {
      state.events.iter().any(|event| *event == json!(["looped"]))
    });
  }

  #[test]
  fn paused_players_keep_their_bytes() {
    // One second fills the ring at any output rate, also 8 kHz mono without an output.
    let (mut player, shared, length) = wave_player(8000);
    wait(&shared, &|state| state.parked.is_some() && state.ready);
    // A paused player starts no thread for frames and controls.
    for _ in 0..100 {
      assert!(player.frame(1).is_none());
      player.control(1, VOLUME, 0.5);
      assert!(lock(&shared.state).parked.is_some());
    }
    // Freed bytes would get these values.
    let reused: Vec<_> = (0..64).map(|_| vec![0x55u8; length]).collect();
    player.control(1, PLAY, 0.);
    wait(&shared, &|state| {
      state.events.iter().any(|event| *event == json!(["ended"]))
    });
    let (ring, channels) = shared.sound.ring.get().unwrap();
    // The last two frames of the file lead into silence. The rest has the value of the file.
    let rate = mixer().map_or(8000, |mixer| mixer.rate) as usize;
    let other = (ring.iter().enumerate())
      .filter(|(index, sample)| index % channels < 2 && f32::from_bits(sample.load(Relaxed)) != 0.5)
      .count();
    assert!(
      other <= (2 * rate).div_ceil(8000) * (*channels).min(2),
      "{other}"
    );
    drop(reused);
    drop(player);
  }
}
