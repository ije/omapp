//! A small FSEvents stream for `fs.watch()` on macOS. It waits a short time and gives each callback batch with one
//! record for each path, because FSEvents gives one change of a file as several records.
use anyhow::{Result, ensure};
use std::{
  ffi::{CStr, c_char, c_void},
  os::unix::ffi::OsStrExt,
  path::{Path, PathBuf},
};

type Ref = *const c_void;
type Callback =
  extern "C" fn(Ref, *mut c_void, usize, *const *const c_char, *const u32, *const u64);
type Handler = Box<dyn FnMut(Vec<(PathBuf, bool)>) + Send>;

#[repr(C)]
struct Context {
  version: isize,
  info: *mut c_void,
  retain: Ref,
  release: Ref,
  description: Ref,
}

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
  static kCFTypeArrayCallBacks: c_void;
  fn CFStringCreateWithBytes(
    alloc: Ref,
    bytes: *const u8,
    length: isize,
    encoding: u32,
    external: u8,
  ) -> Ref;
  fn CFArrayCreate(alloc: Ref, values: *const Ref, count: isize, callbacks: *const c_void) -> Ref;
  fn CFRelease(value: Ref);
  fn FSEventStreamCreate(
    alloc: Ref,
    callback: Callback,
    context: *const Context,
    paths: Ref,
    since: u64,
    latency: f64,
    flags: u32,
  ) -> Ref;
  fn FSEventStreamSetDispatchQueue(stream: Ref, queue: *mut c_void);
  fn FSEventStreamStart(stream: Ref) -> u8;
  fn FSEventStreamStop(stream: Ref);
  fn FSEventStreamInvalidate(stream: Ref);
  fn FSEventStreamRelease(stream: Ref);
  fn dispatch_queue_create(label: *const c_char, attributes: *const c_void) -> *mut c_void;
  fn dispatch_sync_f(queue: *mut c_void, context: *mut c_void, work: extern "C" fn(*mut c_void));
  fn dispatch_release(object: *mut c_void);
}

const FILE_EVENTS: u32 = 0x10;
const SINCE_NOW: u64 = u64::MAX;
// Created, removed or renamed. As in libuv, a path with one of these flags gives "rename", and else "change".
const RENAME: u32 = 0x100 | 0x200 | 0x800;

pub struct Stream {
  stream: Ref,
  queue: *mut c_void,
  handler: *mut Handler,
}

// The stream is only changed from the thread that owns it. Its callbacks run on its own serial queue.
unsafe impl Send for Stream {}

extern "C" fn callback(
  _: Ref,
  info: *mut c_void,
  count: usize,
  paths: *const *const c_char,
  flags: *const u32,
  _: *const u64,
) {
  let handler = unsafe { &mut *(info as *mut Handler) };
  let mut batch: Vec<(PathBuf, bool)> = Vec::with_capacity(count);
  let mut seen = std::collections::HashMap::<&Path, usize>::with_capacity(count);
  for index in 0..count {
    let (path, flags) = unsafe { (CStr::from_ptr(*paths.add(index)), *flags.add(index)) };
    let path = Path::new(std::ffi::OsStr::from_bytes(path.to_bytes()));
    let rename = flags & RENAME != 0;
    match seen.entry(path) {
      std::collections::hash_map::Entry::Occupied(at) => batch[*at.get()].1 |= rename,
      std::collections::hash_map::Entry::Vacant(at) => {
        at.insert(batch.len());
        batch.push((path.to_owned(), rename));
      }
    }
  }
  if !batch.is_empty() {
    handler(batch);
  }
}

extern "C" fn nothing(_: *mut c_void) {}

impl Stream {
  /// Watches the paths and all that is under them. `handler` gets each path once per batch, and whether it is a rename.
  pub fn new(
    paths: &[PathBuf],
    handler: impl FnMut(Vec<(PathBuf, bool)>) + Send + 'static,
  ) -> Result<Self> {
    let handler: *mut Handler = Box::into_raw(Box::new(Box::new(handler)));
    let context = Context {
      version: 0,
      info: handler.cast(),
      retain: std::ptr::null(),
      release: std::ptr::null(),
      description: std::ptr::null(),
    };
    unsafe {
      let strings: Vec<Ref> = paths
        .iter()
        .map(|path| {
          let bytes = path.as_os_str().as_bytes();
          CFStringCreateWithBytes(
            std::ptr::null(),
            bytes.as_ptr(),
            bytes.len() as isize,
            0x0800_0100,
            0,
          )
        })
        .filter(|string| !string.is_null())
        .collect();
      let array = CFArrayCreate(
        std::ptr::null(),
        strings.as_ptr(),
        strings.len() as isize,
        &kCFTypeArrayCallBacks,
      );
      for string in strings {
        CFRelease(string);
      }
      // A short latency lets FSEvents give all the records of one change in one callback.
      let stream = FSEventStreamCreate(
        std::ptr::null(),
        callback,
        &context,
        array,
        SINCE_NOW,
        0.01,
        FILE_EVENTS,
      );
      CFRelease(array);
      if stream.is_null() {
        drop(Box::from_raw(handler));
        anyhow::bail!("Cannot create an FSEvents stream");
      }
      let queue = dispatch_queue_create(c"omapp.fs.watch".as_ptr(), std::ptr::null());
      let this = Self {
        stream,
        queue,
        handler,
      };
      FSEventStreamSetDispatchQueue(stream, queue);
      ensure!(
        FSEventStreamStart(stream) != 0,
        "Cannot start an FSEvents stream"
      );
      Ok(this)
    }
  }
}

impl Drop for Stream {
  fn drop(&mut self) {
    unsafe {
      FSEventStreamStop(self.stream);
      FSEventStreamInvalidate(self.stream);
      FSEventStreamRelease(self.stream);
      // Wait for a callback that runs now, before the handler goes.
      dispatch_sync_f(self.queue, std::ptr::null_mut(), nothing);
      dispatch_release(self.queue);
      drop(Box::from_raw(self.handler));
    }
  }
}
