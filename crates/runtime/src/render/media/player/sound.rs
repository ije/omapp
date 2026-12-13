// Mixes the sounds of all players into the audio output.
use super::lock;
use std::{
  collections::VecDeque,
  sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering::*, fence},
    mpsc,
  },
  time::{Duration, Instant},
};

static PLAYING: [AtomicPtr<Sound>; 64] = [const { AtomicPtr::new(std::ptr::null_mut()) }; 64];
// Odd while the audio callback reads `PLAYING`. Do not free removed sounds until that read ends.
static MIXING: AtomicU64 = AtomicU64::new(0);
// How far the device is behind the scheduled starts, in nanoseconds. A sound that is late starts in full, and the
// sounds after it move by the same time, so they keep their places to each other.
static LATE: AtomicU64 = AtomicU64::new(0);

pub(super) fn ticks(at: Instant) -> u64 {
  static BASE: OnceLock<Instant> = OnceLock::new();
  at.saturating_duration_since(*BASE.get_or_init(Instant::now))
    .as_nanos() as u64
}

// Only the decoder writes samples. Only the audio callback reads them. Neither can wait for the other.
pub(super) struct Sound {
  pub ring: OnceLock<(Box<[AtomicU32]>, usize)>,
  write: AtomicUsize,
  read: AtomicUsize,
  // Samples before `skip` are stale after a seek. Only the audio callback, or `drop_played` without output,
  // can advance `read`.
  skip: AtomicUsize,
  pub gain: AtomicU32,
  // The ticks when the device must play the first sample, or 0 to play as soon as possible.
  pub start: AtomicU64,
  // Sequence, read position, callback ticks, and the ticks when the device plays that position.
  played: [AtomicU64; 4],
  // Set for good when the mixer had no slot. The sound's player then reads the ring in place of the output.
  pub unmixed: AtomicBool,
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
  pub fn new() -> Self {
    Self {
      ring: OnceLock::new(),
      write: AtomicUsize::new(0),
      read: AtomicUsize::new(0),
      skip: AtomicUsize::new(0),
      gain: AtomicU32::new(1f32.to_bits()),
      start: AtomicU64::new(0),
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
  pub fn run(&self, running: bool) -> bool {
    let mut clock = lock(&self.clock);
    if clock.running == running {
      return false;
    }
    clock.time = self.now(&clock);
    clock.at = Instant::now();
    clock.running = running;
    true
  }

  pub fn queued(&self) -> usize {
    self.write.load(Acquire) - self.read.load(Acquire).max(self.skip.load(Acquire))
  }

  // Runs on the audio callback: no locks, allocations or frees.
  fn mix(&self, mut out: &mut [f32], now: u64, mut playback: u64, rate: u32) {
    let Some((ring, channels)) = self.ring.get() else {
      return;
    };
    let start = self.start.load(Relaxed);
    if start != 0 {
      let frame = 1e9 / rate as f64;
      let wait = ((start + LATE.load(Relaxed)) as f64 - playback as f64) / frame;
      if wait >= (out.len() / channels) as f64 {
        return;
      }
      if wait < 0. {
        LATE.fetch_add((-wait * frame) as u64, Relaxed);
      }
      let wait = wait.max(0.).round() as usize;
      out = &mut out[wait * channels..];
      playback += (wait as f64 * frame) as u64;
      self.start.store(0, Relaxed);
    }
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
    // A sound that the device plays holds the clock until the device plays it, so the clock never runs ahead of the
    // sound and then goes back.
    if self.ring.get().is_some() && !self.unmixed.load(Relaxed) && mixer().is_some() {
      return clock.time;
    }
    clock.time + clock.at.elapsed().as_secs_f64() * clock.speed
  }

  pub fn time(&self) -> (f64, bool) {
    let clock = lock(&self.clock);
    (self.now(&clock), clock.running)
  }

  pub fn set(&self, time: Option<f64>, running: Option<bool>, speed: Option<f64>) {
    let mut clock = lock(&self.clock);
    clock.time = time.unwrap_or_else(|| self.now(&clock));
    clock.at = Instant::now();
    clock.running = running.unwrap_or(clock.running);
    clock.speed = speed.unwrap_or(clock.speed);
  }

  // Hold the state lock to prevent the decoder from queuing samples at the old position.
  pub fn flush(&self) {
    lock(&self.clock).marks.clear();
    self.skip.store(self.write.load(Acquire), Release);
  }

  pub fn push(&self, samples: &[f32], time: f64, step: f64) -> usize {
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
  pub fn drop_played(&self) {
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

// Changes the speed of sound but not its pitch, with WSOLA: each block of the output adds the second half of the last
// window of the input to the first half of the next, which starts near its place at the speed where it best continues
// the last.
pub(super) struct Stretch {
  channels: usize,
  half: usize,
  search: usize,
  window: Box<[f32]>,
  input: Vec<f32>,
  // The media time of the first frame of `input`, the frame where the next window should start, and where the last
  // window goes on.
  time: f64,
  at: f64,
  next: Option<usize>,
  tail: Box<[f32]>,
  output: Vec<f32>,
}

impl Stretch {
  pub fn new(rate: u32, channels: usize) -> Self {
    // Windows of 30 ms that start up to 10 ms from their place.
    let half = (rate as usize / 66).max(8);
    let window = (0..2 * half)
      .map(|at| 0.5 - 0.5 * (std::f32::consts::PI * at as f32 / half as f32).cos())
      .collect();
    Self {
      channels,
      half,
      search: half * 2 / 3,
      window,
      input: Vec::new(),
      time: 0.,
      at: 0.,
      next: None,
      tail: vec![0.; half * channels].into(),
      output: Vec::new(),
    }
  }

  pub fn clear(&mut self) {
    self.input.clear();
    (self.at, self.next) = (0., None);
    self.tail.fill(0.);
  }

  // Stretches `samples`, which start at media `time`, to play `speed` times as fast at `rate` frames per second.
  // Gives the output and the media time of its start. The output lags the input by about a window.
  pub fn run(&mut self, samples: &[f32], time: f64, speed: f64, rate: f64) -> (&[f32], f64) {
    let (channels, half, search) = (self.channels, self.half, self.search);
    if self.input.is_empty() {
      (self.time, self.at, self.next) = (time, 0., None);
    }
    self.input.extend_from_slice(samples);
    self.output.clear();
    let start = self.time + self.at / rate;
    let input = &self.input;
    while self.at as usize + search + 2 * half <= input.len() / channels {
      let place = self.at as usize;
      // The window that best matches the continuation of the last one, by the first channel.
      let chosen = self.next.map_or(place, |next| {
        let score = |from: usize| {
          let (mut product, mut energy) = (0f32, 1e-9f32);
          for at in (0..half).step_by(2) {
            let sample = input[(from + at) * channels];
            product += sample * input[(next + at) * channels];
            energy += sample * sample;
          }
          product / energy.sqrt()
        };
        let best = |candidates: &mut dyn Iterator<Item = usize>| {
          (candidates.map(|from| (score(from), from)))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(place, |(_, from)| from)
        };
        // Each fourth place first, then the places near the best one.
        let rough = best(&mut (place.saturating_sub(search)..=place + search).step_by(4));
        best(&mut (rough.saturating_sub(3)..=(rough + 3).min(place + search)))
      });
      for at in 0..half * channels {
        let sample = chosen * channels + at;
        self
          .output
          .push(self.tail[at] + input[sample] * self.window[at / channels]);
        self.tail[at] = input[sample + half * channels] * self.window[half + at / channels];
      }
      self.next = Some(chosen + half);
      self.at += half as f64 * speed;
    }
    // Keeps the input that the next windows can read.
    let keep = (self.at as usize).saturating_sub(search);
    let keep = self.next.map_or(keep, |next| keep.min(next));
    self.input.drain(..keep * channels);
    self.at -= keep as f64;
    self.next = self.next.map(|next| next - keep);
    self.time += keep as f64 / rate;
    (&self.output, start)
  }
}

pub(super) struct Mixer {
  pub rate: u32,
  pub channels: usize,
  retired: Mutex<Vec<(Arc<Sound>, u64)>>,
  control: mpsc::Sender<bool>,
}

impl Mixer {
  pub fn set(&self, sound: &Arc<Sound>, on: bool) {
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

pub(super) fn mixer() -> Option<&'static Mixer> {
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
            // The level comes back in about a quarter of a second.
            let release = 1. - (-4. / rate as f32).exp();
            let mut level = 1.;
            let mut mix = move |out: &mut [f32], info: &cpal::OutputCallbackInfo| {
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
                  unsafe { &*sound }.mix(out, now, playback, rate);
                }
              }
              MIXING.fetch_add(1, SeqCst);
              limit(out, channels, &mut level, release);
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
                      LATE.store(0, Relaxed);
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

// Turns the level down at once when the sum of the sounds is over full scale, and slowly up again, so the device
// does not clip the sum.
fn limit(out: &mut [f32], channels: usize, level: &mut f32, release: f32) {
  if *level == 1. && out.iter().all(|sample| sample.abs() <= 1.) {
    return;
  }
  for frame in out.chunks_exact_mut(channels) {
    let peak = frame
      .iter()
      .fold(1f32, |peak, sample| peak.max(sample.abs()));
    *level = (*level + (1. - *level) * release).min(1. / peak);
    for sample in frame {
      *sample *= *level;
    }
  }
  if *level > 0.999 {
    *level = 1.;
  }
}

fn convert<T: cpal::SizedSample + cpal::FromSample<f32>>(data: &mut cpal::Data, mixed: &[f32]) {
  for (out, &sample) in data.as_slice_mut::<T>().unwrap().iter_mut().zip(mixed) {
    *out = T::from_sample(sample.clamp(-1., 1.));
  }
}

#[cfg(test)]
mod tests {
  use super::*;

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
    sound.mix(
      &mut out,
      ticks(Instant::now()),
      ticks(Instant::now()),
      48000,
    );
    assert_eq!(out, [1.; 4]);
    let (now, running) = sound.time();
    assert!(running && (1. ..1.25).contains(&now), "{now}");
    assert_eq!(sound.push(&[3.; 6], 2.5, 0.5), 4);
    sound.flush();
    assert_eq!(sound.queued(), 0);
    let mut out = [0.; 4];
    sound.mix(
      &mut out,
      ticks(Instant::now()),
      ticks(Instant::now()),
      48000,
    );
    assert_eq!(out, [0.; 4]);
    assert_eq!(sound.push(&[4.; 2], 7., 0.5), 2);
    sound.set(Some(7.), None, None);
    sound.mix(
      &mut out,
      ticks(Instant::now()),
      ticks(Instant::now()),
      48000,
    );
    assert_eq!(out, [4., 4., 0., 0.]);
    assert!((7. ..7.25).contains(&sound.time().0));
  }

  #[test]
  fn scheduled_sounds_start_on_their_sample_and_late_ones_move_the_rest() {
    // At 1000 frames per second a frame is a millisecond.
    let sound = |start: u64| {
      let sound = Sound::new();
      sound
        .ring
        .get_or_init(|| ((0..8).map(|_| AtomicU32::new(0)).collect(), 1));
      sound.push(&[1.; 4], 0., 1e-3);
      sound.start.store(start, Relaxed);
      sound
    };
    let mix = |sound: &Sound, playback: u64| {
      let mut out = [0.; 4];
      sound.mix(&mut out, 0, playback, 1000);
      out
    };
    LATE.store(0, Relaxed);
    let early = sound(5_000_000);
    assert_eq!(mix(&early, 0), [0.; 4]);
    assert_eq!(mix(&early, 3_000_000), [0., 0., 1., 1.]);
    assert_eq!(mix(&early, 7_000_000), [1., 1., 0., 0.]);
    // A sound that is 2 ms late plays in full, and the next one keeps its 3 ms after it.
    let (late, next) = (sound(1_000_000), sound(4_000_000));
    assert_eq!(mix(&late, 3_000_000), [1.; 4]);
    assert_eq!(mix(&next, 3_000_000), [0., 0., 0., 1.]);
    LATE.store(0, Relaxed);
  }

  #[test]
  fn sums_over_full_scale_play_lower_and_not_clipped() {
    let (rate, release) = (48000., 1. - (-4f32 / 48000.).exp());
    let tone = |from: usize, scale: f32| -> Vec<f32> {
      (from..from + 4800)
        .flat_map(|at| [scale * (std::f32::consts::TAU * 440. * at as f32 / rate).sin(); 2])
        .collect()
    };
    let mut level = 1.;
    let mut quiet = tone(0, 0.9);
    limit(&mut quiet, 2, &mut level, release);
    assert_eq!((quiet, level), (tone(0, 0.9), 1.));
    let mut loud = tone(0, 4.);
    limit(&mut loud, 2, &mut level, release);
    assert!(loud.iter().all(|sample| sample.abs() <= 1.));
    // After the first peak the tone keeps its shape: it is the input at a quarter of its level.
    let error = (loud.iter().zip(tone(0, 1.)).skip(2400))
      .fold(0f32, |error, (out, wanted)| error.max((out - wanted).abs()));
    assert!(
      error < 0.02 && (0.25..0.26).contains(&level),
      "{error} {level}"
    );
    // The level is back after two seconds of sound under full scale.
    for part in 1..21 {
      limit(&mut tone(part * 4800, 0.5), 2, &mut level, release);
    }
    assert_eq!(level, 1.);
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
    sound.mix(&mut [0.; 4], now, now + 200_000_000, 48000);
    let time = sound.time().0;
    assert!((0.75..0.85).contains(&time), "{time}");
  }
}
