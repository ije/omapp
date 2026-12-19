use std::{
  collections::VecDeque,
  sync::{Mutex, mpsc},
  time::{Duration, Instant},
};

const INTERVAL: Duration = Duration::from_millis(500);
const WINDOW: Duration = Duration::from_secs(3);

#[derive(Clone, Copy)]
pub struct Usage {
  pub cpu: f32,
  pub memory: u64,
  pub gpu: Option<f32>,
}

pub fn run(usage: &Mutex<Option<Usage>>, stop: &mpsc::Receiver<()>) {
  let mut history = VecDeque::<(Instant, Duration, Option<Duration>)>::new();
  // The search for the GPU clients of the process is slow, so it runs every 10th time, and the others read the
  // clients that it found.
  let (mut clients, mut count) = (Clients::default(), 0u32);
  loop {
    let now = Instant::now();
    if let (Some(cpu), Some(memory)) = (cpu_time(), memory()) {
      let gpu = gpu_time(&mut clients, count.is_multiple_of(10));
      count = count.wrapping_add(1);
      history.push_back((now, cpu, gpu));
      while history.len() > 2 && now.duration_since(history[0].0) > WINDOW {
        history.pop_front();
      }
      let (at, first_cpu, first_gpu) = history[0];
      let span = now.duration_since(at).as_secs_f32();
      if span > 0. {
        let rate = |time: Duration| time.as_secs_f32() / span * 100.;
        *usage.lock().unwrap_or_else(|error| error.into_inner()) = Some(Usage {
          cpu: rate(cpu.saturating_sub(first_cpu)),
          memory,
          gpu: first_gpu
            .zip(gpu)
            .map(|(first, gpu)| rate(gpu.saturating_sub(first))),
        });
      }
    }
    if !matches!(
      stop.recv_timeout(INTERVAL),
      Err(mpsc::RecvTimeoutError::Timeout)
    ) {
      return;
    }
  }
}

#[cfg(unix)]
fn cpu_time() -> Option<Duration> {
  let mut usage = unsafe { std::mem::zeroed::<libc::rusage>() };
  if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) } != 0 {
    return None;
  }
  let time = |time: libc::timeval| Duration::new(time.tv_sec as u64, time.tv_usec as u32 * 1000);
  Some(time(usage.ru_utime) + time(usage.ru_stime))
}

#[cfg(windows)]
fn cpu_time() -> Option<Duration> {
  use windows::Win32::{
    Foundation::FILETIME,
    System::Threading::{GetCurrentProcess, GetProcessTimes},
  };
  let mut times = [FILETIME::default(); 4];
  let [created, exited, kernel, user] = &mut times;
  unsafe { GetProcessTimes(GetCurrentProcess(), created, exited, kernel, user) }.ok()?;
  let ticks = |time: &FILETIME| (time.dwHighDateTime as u64) << 32 | time.dwLowDateTime as u64;
  Some(Duration::from_nanos(
    (ticks(&times[2]) + ticks(&times[3])) * 100,
  ))
}

#[cfg(target_os = "macos")]
fn memory() -> Option<u64> {
  let mut info = unsafe { std::mem::zeroed::<libc::rusage_info_v2>() };
  let status = unsafe {
    libc::proc_pid_rusage(
      std::process::id() as i32,
      libc::RUSAGE_INFO_V2,
      (&raw mut info).cast(),
    )
  };
  (status == 0).then_some(info.ri_phys_footprint)
}

#[cfg(target_os = "linux")]
fn memory() -> Option<u64> {
  // The private pages and the shared memory of the process, which is the closest to the footprint of macOS.
  let status = std::fs::read_to_string("/proc/self/status").ok()?;
  let pages = |name: &str| {
    let line = status.lines().find_map(|line| line.strip_prefix(name))?;
    line
      .trim()
      .trim_end_matches("kB")
      .trim()
      .parse::<u64>()
      .ok()
  };
  Some((pages("RssAnon:")? + pages("RssShmem:").unwrap_or(0)) * 1024)
}

#[cfg(windows)]
fn memory() -> Option<u64> {
  use windows::Win32::System::{
    ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
    Threading::GetCurrentProcess,
  };
  let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
  unsafe {
    K32GetProcessMemoryInfo(
      GetCurrentProcess(),
      (&raw mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
      size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
    )
  }
  .as_bool()
  .then_some(counters.PrivateUsage as u64)
}

#[cfg(target_os = "macos")]
mod iokit {
  use core_foundation::dictionary::CFDictionaryRef;
  use std::ffi::{c_char, c_void};

  #[link(name = "IOKit", kind = "framework")]
  unsafe extern "C" {
    pub fn IOServiceMatching(name: *const c_char) -> CFDictionaryRef;
    pub fn IOServiceGetMatchingServices(
      port: u32,
      matching: CFDictionaryRef,
      iterator: *mut u32,
    ) -> i32;
    pub fn IORegistryEntryGetChildIterator(
      entry: u32,
      plane: *const c_char,
      iterator: *mut u32,
    ) -> i32;
    pub fn IOIteratorNext(iterator: u32) -> u32;
    pub fn IORegistryEntryCreateCFProperties(
      entry: u32,
      properties: *mut CFDictionaryRef,
      allocator: *const c_void,
      options: u32,
    ) -> i32;
    pub fn IOObjectRelease(object: u32) -> i32;
  }
}

// The accelerator clients that the process created, which it keeps until the next search.
#[cfg(target_os = "macos")]
#[derive(Default)]
struct Clients(Vec<u32>);

#[cfg(target_os = "macos")]
impl Drop for Clients {
  fn drop(&mut self) {
    for &client in &self.0 {
      unsafe { iokit::IOObjectRelease(client) };
    }
  }
}

#[cfg(target_os = "macos")]
fn gpu_time(clients: &mut Clients, search: bool) -> Option<Duration> {
  use core_foundation::{
    array::CFArray,
    base::{CFType, TCFType},
    dictionary::{CFDictionary, CFDictionaryRef},
    number::CFNumber,
    string::CFString,
  };
  use iokit::*;
  use std::ffi::c_char;

  let creator = format!("pid {},", std::process::id());
  let [creator_key, usage_key, time_key] =
    ["IOUserClientCreator", "AppUsage", "accumulatedGPUTime"].map(CFString::from_static_string);
  let properties = |client: u32| unsafe {
    let mut properties = std::ptr::null();
    (IORegistryEntryCreateCFProperties(client, &mut properties, std::ptr::null(), 0) == 0
      && !properties.is_null())
    .then(|| CFDictionary::<CFString, CFType>::wrap_under_create_rule(properties))
  };
  if search {
    *clients = Clients::default();
    // `io_name_t` is a 128-byte array that the call copies whole.
    let mut plane = [0 as c_char; 128];
    for (slot, byte) in plane.iter_mut().zip(b"IOService") {
      *slot = *byte as c_char;
    }
    unsafe {
      let mut accelerators = 0;
      if IOServiceGetMatchingServices(
        0,
        IOServiceMatching(c"IOAccelerator".as_ptr()),
        &mut accelerators,
      ) != 0
      {
        return None;
      }
      loop {
        let accelerator = IOIteratorNext(accelerators);
        if accelerator == 0 {
          break;
        }
        let mut children = 0;
        if IORegistryEntryGetChildIterator(accelerator, plane.as_ptr(), &mut children) == 0 {
          loop {
            let client = IOIteratorNext(children);
            if client == 0 {
              break;
            }
            if properties(client).is_some_and(|properties| {
              properties
                .find(&creator_key)
                .and_then(|value| value.downcast::<CFString>())
                .is_some_and(|value| value.to_string().starts_with(&creator))
            }) {
              clients.0.push(client);
            } else {
              IOObjectRelease(client);
            }
          }
          IOObjectRelease(children);
        }
        IOObjectRelease(accelerator);
      }
      IOObjectRelease(accelerators);
    }
  }
  let mut total = None;
  for &client in &clients.0 {
    let Some(usage) = properties(client).and_then(|properties| {
      properties
        .find(&usage_key)
        .and_then(|value| value.downcast::<CFArray>())
    }) else {
      continue;
    };
    for queue in usage.iter() {
      let queue = unsafe {
        CFDictionary::<CFString, CFType>::wrap_under_get_rule(*queue as CFDictionaryRef)
      };
      if let Some(time) = queue
        .find(&time_key)
        .and_then(|value| value.downcast::<CFNumber>())
        .and_then(|value| value.to_i64())
      {
        *total.get_or_insert(0) += time as u64;
      }
    }
  }
  total.map(Duration::from_nanos)
}

// A DRM driver counts the engine time of each of its clients in the `fdinfo` of the files of the client.
// The files of DRM clients, which the process keeps until the next search.
#[cfg(target_os = "linux")]
#[derive(Default)]
struct Clients(Vec<std::path::PathBuf>);

#[cfg(target_os = "linux")]
fn gpu_time(files: &mut Clients, search: bool) -> Option<Duration> {
  if search {
    files.0 = std::fs::read_dir("/proc/self/fdinfo")
      .ok()?
      .flatten()
      .map(|file| file.path())
      .filter(|path| drm_time(&std::fs::read_to_string(path).unwrap_or_default()).is_some())
      .collect();
  }
  let mut clients = Vec::new();
  let mut total = None;
  for path in &files.0 {
    let info = std::fs::read_to_string(path).unwrap_or_default();
    if let Some((client, time)) = drm_time(&info)
      && !clients.contains(&client)
    {
      clients.push(client);
      total = Some(total.unwrap_or(0) + time);
    }
  }
  total.map(Duration::from_nanos)
}

// The client id and the nanoseconds of all engines, from lines like "drm-engine-render:\t1234 ns".
#[cfg(target_os = "linux")]
fn drm_time(info: &str) -> Option<(u64, u64)> {
  let number = |value: &str| value.split_whitespace().next()?.parse::<u64>().ok();
  let (mut client, mut time) = (None, None);
  for line in info.lines() {
    let Some((key, value)) = line.split_once(':') else {
      continue;
    };
    if key == "drm-client-id" {
      client = number(value);
    } else if key.starts_with("drm-engine-") && !key.starts_with("drm-engine-capacity-") {
      time = Some(time.unwrap_or(0) + number(value)?);
    }
  }
  Some((client?, time?))
}

#[cfg(windows)]
#[derive(Default)]
struct Clients;

#[cfg(windows)]
fn gpu_time(_: &mut Clients, _: bool) -> Option<Duration> {
  None
}

// The HUD paints on a render thread, where AppKit can't be asked. CoreGraphics answers on any thread.
#[cfg(target_os = "macos")]
pub fn refresh_period(display: u32) -> Option<f32> {
  use std::ffi::c_void;
  #[link(name = "CoreGraphics", kind = "framework")]
  unsafe extern "C" {
    fn CGMainDisplayID() -> u32;
    fn CGDisplayCopyDisplayMode(display: u32) -> *mut c_void;
    fn CGDisplayModeGetRefreshRate(mode: *mut c_void) -> f64;
    fn CGDisplayModeRelease(mode: *mut c_void);
  }
  let rate = unsafe {
    let mode = CGDisplayCopyDisplayMode(if display == 0 {
      CGMainDisplayID()
    } else {
      display
    });
    if mode.is_null() {
      return None;
    }
    let rate = CGDisplayModeGetRefreshRate(mode);
    CGDisplayModeRelease(mode);
    rate
  };
  // Displays without a fixed rate report 0.
  (rate > 0.).then(|| 1. / rate as f32)
}

// On Linux the runtime gives the refresh rate of the monitor in mHz in place of a display id.
#[cfg(target_os = "linux")]
pub fn refresh_period(rate: u32) -> Option<f32> {
  (rate > 0).then(|| 1000. / rate as f32)
}

#[cfg(windows)]
pub fn refresh_period(_: u32) -> Option<f32> {
  None
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
  #[test]
  fn drm_time_adds_the_engines_of_a_client() {
    let info = "pos:\t0\nflags:\t02100002\ndrm-driver:\ti915\ndrm-client-id:\t42\n\
      drm-engine-render:\t1500 ns\ndrm-engine-capacity-video:\t2\ndrm-engine-video:\t500 ns\n";
    assert_eq!(super::drm_time(info), Some((42, 2000)));
    assert_eq!(super::drm_time("pos:\t0\nflags:\t02\n"), None);
    assert_eq!(
      super::drm_time("drm-client-id:\t7\ndrm-total-memory:\t4 KiB\n"),
      None
    );
  }
}
