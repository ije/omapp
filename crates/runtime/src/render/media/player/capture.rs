// Reads the audio input devices for the pages.
use super::lock;
use crate::engine::Waker;
use rustc_hash::FxHashMap;
use serde_json::{Value, json};
use std::{
  sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicU32, Ordering::Relaxed},
    mpsc,
  },
  time::{Duration, Instant},
};

/// The frequency of a tone that stands in for the input devices, for tests. 0 reads the real devices.
pub static TONE: AtomicU32 = AtomicU32::new(0);

// The events of the inputs of a window, each `["input", id, kind, ...values]`.
pub(super) type Events = Arc<Mutex<Vec<Value>>>;

const PHASES: usize = 32;

// Changes the sample rate of a stream with a windowed sinc of 8 zero crossings on each side, from a table of the
// weights at 32 places between two frames.
struct Resample {
  step: f64,
  half: usize,
  kernel: Vec<f32>,
  // The frames that the next output samples read, and the place of the next one in them.
  rest: Vec<f32>,
  at: f64,
}

impl Resample {
  fn new(from: u32, to: u32, channels: usize) -> Self {
    use std::f64::consts::PI;
    // Going down, the cut moves to the new rate, so the sound above it does not alias.
    let cut = (to as f64 / from as f64).min(1.);
    let half = (8. / cut).ceil() as usize;
    let kernel = (0..=PHASES)
      .flat_map(|phase| {
        (0..2 * half).map(move |tap| {
          let x = (tap as f64 + 1. - half as f64 - phase as f64 / PHASES as f64) * cut;
          let sinc = if x == 0. {
            1.
          } else {
            (PI * x).sin() / (PI * x)
          };
          let window = if x.abs() < 8. {
            0.5 + 0.5 * (PI * x / 8.).cos()
          } else {
            0.
          };
          (sinc * window * cut) as f32
        })
      })
      .collect();
    Self {
      step: from as f64 / to as f64,
      half,
      kernel,
      rest: vec![0.; (half - 1) * channels],
      at: (half - 1) as f64,
    }
  }

  fn run(&mut self, input: &[f32], channels: usize, out: &mut Vec<f32>) {
    self.rest.extend_from_slice(input);
    let (half, width) = (self.half, 2 * self.half);
    let frames = self.rest.len() / channels;
    while self.at + (half as f64) < frames as f64 {
      let center = self.at as usize;
      let phase = (self.at - center as f64) * PHASES as f64;
      let (row, mix) = (phase as usize, phase.fract() as f32);
      let (low, high) = self.kernel[row * width..(row + 2) * width].split_at(width);
      let first = (center + 1 - half) * channels;
      for channel in 0..channels {
        let mut sum = 0.;
        for tap in 0..width {
          sum +=
            self.rest[first + tap * channels + channel] * (low[tap] + (high[tap] - low[tap]) * mix);
        }
        out.push(sum);
      }
      self.at += self.step;
    }
    let done = (self.at as usize + 1 - half).min(frames);
    self.rest.drain(..done * channels);
    self.at -= done as f64;
  }
}

// What one reader of an input did not read yet, at the rate that it asked for.
struct Tap {
  rate: u32,
  resample: Option<Resample>,
  samples: Vec<f32>,
}

#[derive(Default)]
struct Shared {
  taps: Mutex<FxHashMap<u64, Tap>>,
  // The sample rate and the channels of the frames that the device gives.
  format: OnceLock<(u32, usize)>,
}

impl Shared {
  // Runs on the audio callback. Without a tap the frames go nowhere.
  fn push(&self, frames: &[f32]) {
    let Some(&(_, channels)) = self.format.get() else {
      return;
    };
    for tap in lock(&self.taps).values_mut() {
      // A page that does not read keeps at most 30 seconds.
      if tap.samples.len() > tap.rate as usize * channels * 30 {
        continue;
      }
      match &mut tap.resample {
        Some(resample) => resample.run(frames, channels, &mut tap.samples),
        None => tap.samples.extend_from_slice(frames),
      }
    }
  }
}

// An open device. The thread that owns its stream ends when this drops.
pub(super) struct Input {
  shared: Arc<Shared>,
  _open: mpsc::Sender<()>,
}

impl Input {
  pub fn tap(&self, id: u64, rate: u32) {
    let Some(&(from, channels)) = self.shared.format.get() else {
      return;
    };
    let rate = rate.clamp(3000, 768000);
    lock(&self.shared.taps).insert(
      id,
      Tap {
        rate,
        resample: (rate != from).then(|| Resample::new(from, rate, channels)),
        samples: Vec::new(),
      },
    );
  }

  pub fn untap(&self, id: u64) {
    lock(&self.shared.taps).remove(&id);
  }

  // The interleaved samples of a tap since the last read. The tap keeps its memory, so the audio callback does not
  // allocate, but at most that of a second of samples.
  pub fn read(&self, id: u64) -> Vec<f32> {
    let channels = self.shared.format.get().map_or(1, |format| format.1);
    lock(&self.shared.taps)
      .get_mut(&id)
      .map(|tap| {
        let samples = tap.samples.clone();
        tap.samples.clear();
        tap.samples.shrink_to(tap.rate as usize * channels);
        samples
      })
      .unwrap_or_default()
  }
}

fn spawn(work: impl FnOnce() + Send + 'static) {
  let _ = std::thread::Builder::new()
    .name("omapp-audio-input".into())
    .spawn(work);
}

/// What the user said about the microphone: `granted`, `denied`, or `prompt` before they answered.
pub fn access() -> &'static str {
  #[cfg(target_os = "macos")]
  if TONE.load(Relaxed) == 0 {
    return match unsafe { omapp_microphone_access(false) } {
      3 => "granted",
      0 => "prompt",
      _ => "denied",
    };
  }
  "granted"
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
  fn omapp_microphone_access(ask: bool) -> i32;
}

// Sends the input devices as `[id, label]`, the default one first.
pub(super) fn devices(id: u64, events: Events, waker: Waker) {
  spawn(move || {
    use cpal::traits::{DeviceTrait, HostTrait};
    let mut list = Vec::new();
    if TONE.load(Relaxed) != 0 {
      list.push(json!(["tone", "Test tone"]));
    } else {
      let host = cpal::default_host();
      let first = host
        .default_input_device()
        .and_then(|device| device.id().ok());
      for device in host.input_devices().into_iter().flatten() {
        let (Ok(id), Ok(description)) = (device.id(), device.description()) else {
          continue;
        };
        let at = if Some(&id) == first.as_ref() {
          0
        } else {
          list.len()
        };
        list.insert(at, json!([id.to_string(), description.name()]));
      }
    }
    lock(&events).push(json!(["input", id, "devices", list]));
    waker.wake();
  });
}

// Opens `device`, or the default one, and sends `open` with its label, id, sample rate and channels, or `error` with
// the name and the message of a DOMException. Sends `ended` when the device goes away.
pub(super) fn open(
  id: u64,
  device: Option<String>,
  exact: bool,
  stereo: bool,
  events: Events,
  waker: Waker,
) -> Input {
  let shared = Arc::<Shared>::default();
  let (open, closed) = mpsc::channel::<()>();
  let input = shared.clone();
  spawn(move || {
    let send = move |kind: &str, values: Value| {
      let mut event = vec![json!("input"), json!(id), json!(kind)];
      event.extend(values.as_array().into_iter().flatten().cloned());
      lock(&events).push(Value::Array(event));
      waker.wake();
    };
    let tone = TONE.load(Relaxed);
    if tone != 0 {
      let _ = input.format.set((48000, 1));
      send("open", json!(["Test tone", "tone", 48000, 1]));
      let (start, mut frame) = (Instant::now(), 0u64);
      while closed.recv_timeout(Duration::from_millis(5)) == Err(mpsc::RecvTimeoutError::Timeout) {
        let due = (start.elapsed().as_secs_f64() * 48000.) as u64;
        let block: Vec<f32> = (frame..due)
          .map(|at| (std::f32::consts::TAU * (at * tone as u64 % 48000) as f32 / 48000.).sin() / 2.)
          .collect();
        input.push(&block);
        frame = due;
      }
      return;
    }
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let failed = |error: cpal::Error| {
      let name = match error.kind() {
        cpal::ErrorKind::PermissionDenied => "NotAllowedError",
        cpal::ErrorKind::DeviceNotAvailable => "NotFoundError",
        _ => "NotReadableError",
      };
      (name, error.to_string())
    };
    let stream = (|| -> Result<_, (&str, String)> {
      #[cfg(target_os = "macos")]
      match unsafe { omapp_microphone_access(true) } {
        3 => {}
        -1 => {
          return Err((
            "NotAllowedError",
            "The microphone needs NSMicrophoneUsageDescription in the app's Info.plist".into(),
          ));
        }
        _ => return Err(("NotAllowedError", "Permission denied".into())),
      }
      let host = cpal::default_host();
      let wanted = device
        .as_deref()
        .filter(|id| *id != "default")
        .map(|id| id.parse().ok().and_then(|id| host.device_by_id(&id)));
      let device = match wanted {
        Some(None) if exact => return Err(("OverconstrainedError", "deviceId".into())),
        Some(Some(device)) => device,
        _ => host
          .default_input_device()
          .ok_or(("NotFoundError", "Requested device not found".into()))?,
      };
      let config = device.default_input_config().map_err(failed)?;
      let (rate, from, format) = (
        config.sample_rate(),
        config.channels() as usize,
        config.sample_format(),
      );
      if format.is_dsd() {
        return Err((
          "NotReadableError",
          format!("Unsupported sample format {format}"),
        ));
      }
      // Mono is the two first channels of the device together, as Chrome gives a microphone.
      let to = if stereo && from > 1 { 2 } else { 1 };
      let _ = input.format.set((rate, to));
      let (shared, mut frames) = (input.clone(), Vec::new());
      let ended = send.clone();
      let stream = device
        .build_input_stream_raw(
          config.config(),
          format,
          move |data: &cpal::Data, _: &_| {
            if lock(&shared.taps).is_empty() {
              return;
            }
            frames.clear();
            use cpal::SampleFormat::*;
            match format {
              I8 => convert::<i8>(data, from, to, &mut frames),
              I16 => convert::<i16>(data, from, to, &mut frames),
              I24 => convert::<cpal::I24>(data, from, to, &mut frames),
              I32 => convert::<i32>(data, from, to, &mut frames),
              I64 => convert::<i64>(data, from, to, &mut frames),
              U8 => convert::<u8>(data, from, to, &mut frames),
              U16 => convert::<u16>(data, from, to, &mut frames),
              U24 => convert::<cpal::U24>(data, from, to, &mut frames),
              U32 => convert::<u32>(data, from, to, &mut frames),
              U64 => convert::<u64>(data, from, to, &mut frames),
              F32 => convert::<f32>(data, from, to, &mut frames),
              F64 => convert::<f64>(data, from, to, &mut frames),
              _ => {}
            }
            shared.push(&frames);
          },
          move |error| {
            use cpal::ErrorKind::*;
            if matches!(
              error.kind(),
              DeviceNotAvailable | StreamInvalidated | HostUnavailable
            ) {
              ended("ended", Value::Null);
            }
          },
          None,
        )
        .map_err(failed)?;
      stream.play().map_err(failed)?;
      let label = device
        .description()
        .map(|description| description.name().to_owned())
        .unwrap_or_default();
      let id = device.id().map(|id| id.to_string()).unwrap_or_default();
      Ok((stream, json!([label, id, rate, to])))
    })();
    match stream {
      Ok((stream, info)) => {
        send("open", info);
        let _ = closed.recv();
        drop(stream);
      }
      Err((name, message)) => send("error", json!([name, message])),
    }
  });
  Input {
    shared,
    _open: open,
  }
}

// Adds the frames of `data` to `out` as one channel, or as the two first ones.
fn convert<T: cpal::SizedSample>(data: &cpal::Data, from: usize, to: usize, out: &mut Vec<f32>)
where
  f32: cpal::FromSample<T>,
{
  use cpal::Sample;
  for frame in data.as_slice::<T>().unwrap_or_default().chunks_exact(from) {
    let (left, right) = (
      f32::from_sample(frame[0]),
      f32::from_sample(frame[from.min(2) - 1]),
    );
    match to {
      1 => out.push((left + right) / 2.),
      _ => out.extend([left, right]),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  // The level of a tone of `hertz` after a change of rate, from its RMS after the start.
  fn level(from: u32, to: u32, hertz: f32) -> f32 {
    let mut resample = Resample::new(from, to, 1);
    let tone: Vec<f32> = (0..from)
      .map(|at| (std::f32::consts::TAU * hertz * at as f32 / from as f32).sin())
      .collect();
    let mut out = Vec::new();
    for block in tone.chunks(441) {
      resample.run(block, 1, &mut out);
    }
    assert!((out.len() as i64 - to as i64).abs() < 64, "{}", out.len());
    let steady = &out[out.len() / 2..];
    (steady.iter().map(|sample| sample * sample).sum::<f32>() / steady.len() as f32).sqrt()
      * 2f32.sqrt()
  }

  #[test]
  fn a_change_of_rate_keeps_the_sound_below_the_new_rate_and_drops_the_rest() {
    for (from, to) in [(48000, 16000), (44100, 48000), (16000, 48000)] {
      let low = level(from, to, 1000.);
      assert!((0.98..1.02).contains(&low), "{from} {to} {low}");
    }
    // 10 kHz is above the half of 16 kHz, where it would alias to 6 kHz.
    let high = level(48000, 16000, 10000.);
    assert!(high < 0.01, "{high}");
  }

  #[test]
  fn frames_convert_to_one_or_two_channels() {
    let mut words = [i16::MAX, 0, 0, i16::MIN, i16::MIN, 0];
    let data =
      unsafe { cpal::Data::from_parts(words.as_mut_ptr().cast(), 6, cpal::SampleFormat::I16) };
    let mut out = Vec::new();
    convert::<i16>(&data, 3, 1, &mut out);
    convert::<i16>(&data, 3, 2, &mut out);
    convert::<i16>(&data, 1, 1, &mut out);
    let round: Vec<_> = out
      .iter()
      .map(|sample| (sample * 2.).round() / 2.)
      .collect();
    assert_eq!(
      round,
      [0.5, -1., 1., 0., -1., -1., 1., 0., 0., -1., -1., 0.]
    );
  }

  #[test]
  fn each_tap_reads_the_input_at_its_rate() {
    let (open, _closed) = mpsc::channel();
    let input = Input {
      shared: Arc::default(),
      _open: open,
    };
    input.shared.format.set((48000, 2)).unwrap();
    input.shared.push(&[1.; 960]);
    input.tap(1, 48000);
    input.tap(2, 24000);
    for _ in 0..10 {
      input.shared.push(&[1.; 960]);
    }
    assert_eq!(input.read(1), [1.; 9600]);
    assert_eq!(input.read(1), [0.; 0]);
    let half = input.read(2);
    assert!((2380..=2400).contains(&(half.len() / 2)), "{}", half.len());
    assert!(half[400..].iter().all(|sample| (sample - 1.).abs() < 0.01));
    input.untap(1);
    input.shared.push(&[1.; 960]);
    assert_eq!(input.read(1), [0.; 0]);
  }
}
