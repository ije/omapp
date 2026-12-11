use anyhow::{Context, Result};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

// The download stops this far ahead of the reads, and keeps this much behind them for short seeks back.
const AHEAD: u64 = 16 << 20;
const BEHIND: u64 = 4 << 20;
// A read at most this far after the downloaded bytes waits for them, in place of a new request.
const GAP: u64 = 1 << 20;

// A remote media file that downloads while the decoder thread reads it. With range requests, a read far from the
// bytes in memory starts a new request there. Without them, the body comes in order from the start, so a read ahead
// waits and a read before the bytes in memory starts again from 0.
pub(super) struct Download {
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
  pub fn new(url: &str) -> Arc<Self> {
    let download = Arc::new(Self {
      url: url.into(),
      window: Mutex::default(),
      arrived: Condvar::new(),
      read: tokio::sync::Notify::new(),
    });
    download.start(&mut download.window(), 0);
    download
  }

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

  // Copies bytes from `position` and blocks until they arrive. Returns the count, 0 at the end, or -1 after an error or
  // `cancel`.
  pub fn read(self: &Arc<Self>, position: u64, bytes: &mut [u8]) -> isize {
    let mut window = self.window();
    window.read = position;
    self.read.notify_one();
    loop {
      if window.failed {
        return -1;
      }
      let end = window.start + window.bytes.len() as u64;
      if (window.start..end).contains(&position) {
        let at = (position - window.start) as usize;
        let count = bytes.len().min(window.bytes.len() - at);
        bytes[..count].copy_from_slice(&window.bytes[at..][..count]);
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
        self.start(&mut window, from);
      }
      window = self.wait(window);
    }
  }

  // The size in bytes, or -1 when it is not known. Blocks until the response starts.
  pub fn size(&self) -> i64 {
    let mut window = self.window();
    while window.ranges.is_none() && !window.failed {
      window = self.wait(window);
    }
    window.size.map_or(-1, |size| size as i64)
  }

  // Makes the current and later reads fail.
  pub fn cancel(&self) {
    let mut window = self.window();
    window.failed = true;
    window.generation += 1;
    if let Some(task) = window.task.take() {
      task.abort();
    }
    self.arrived.notify_all();
  }
}
