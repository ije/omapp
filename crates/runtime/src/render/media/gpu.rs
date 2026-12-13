use anyhow::{Context, Result, anyhow, bail, ensure};
use serde_json::Value;
use std::{
  collections::HashMap,
  ffi::c_void,
  ptr::NonNull,
  sync::{
    Arc, OnceLock,
    atomic::{AtomicU32, Ordering},
  },
};

pub(crate) use omapp_abi::Alloc;
#[cfg(not(target_os = "linux"))]
use omapp_abi::webgpu::ABI;
use omapp_abi::webgpu::Host;

static HOST: Host = Host {
  read,
  write,
  waker: gpu_waker,
  wake: gpu_wake,
  drop_waker: gpu_drop_waker,
};

extern "C" fn read(index: usize, length: *mut usize) -> *const u8 {
  let Some((bytes, size)) = crate::jsc::payload::get(index) else {
    return std::ptr::null();
  };
  unsafe { *length = size };
  bytes
}

extern "C" fn write(bytes: *const u8, length: usize) -> usize {
  crate::jsc::payload::write(unsafe { std::slice::from_raw_parts(bytes, length) }.to_vec())["$omappBytes"]
        .as_u64()
        .map_or(usize::MAX, |index| index as usize)
}

pub(crate) extern "C" fn waker() -> *mut c_void {
  Box::into_raw(Box::new(crate::jsc::Waker::current())).cast()
}

pub(crate) extern "C" fn wake(waker: *mut c_void) {
  unsafe { &*waker.cast::<crate::jsc::Waker>() }.wake();
}

pub(crate) extern "C" fn drop_waker(waker: *mut c_void) {
  drop(unsafe { Box::from_raw(waker.cast::<crate::jsc::Waker>()) });
}

thread_local! {
  // Set when the GPU has results for `gpu.poll`: a map, a `onSubmittedWorkDone`, a lost device or a canvas frame.
  // Pages read it in an `ArrayBuffer`, so a page polls only then.
  pub(crate) static READY: Arc<AtomicU32> = Arc::default();
}

// The GPU library wakes the thread that made the waker through it.
type GpuWaker = (crate::jsc::Waker, Arc<AtomicU32>);

extern "C" fn gpu_waker() -> *mut c_void {
  let ready = READY.with(Arc::clone);
  Box::into_raw(Box::new((crate::jsc::Waker::current(), ready))).cast()
}

extern "C" fn gpu_wake(waker: *mut c_void) {
  let (waker, ready) = unsafe { &*waker.cast::<GpuWaker>() };
  ready.store(1, Ordering::Release);
  waker.wake();
}

extern "C" fn gpu_drop_waker(waker: *mut c_void) {
  drop(unsafe { Box::from_raw(waker.cast::<GpuWaker>()) });
}

pub(crate) unsafe extern "C" fn release_ready(_: *mut c_void, owner: *mut c_void) {
  drop(unsafe { Arc::from_raw(owner.cast::<AtomicU32>()) });
}

#[derive(Default)]
pub(crate) struct Output {
  bytes: Vec<u8>,
  length: usize,
}

impl Output {
  pub(crate) fn finish(mut self) -> Vec<u8> {
    unsafe { self.bytes.set_len(self.length) };
    self.bytes
  }
}

pub(crate) extern "C" fn alloc(output: *mut c_void, length: usize) -> *mut u8 {
  let output = unsafe { &mut *output.cast::<Output>() };
  output.bytes.clear();
  output.bytes.reserve_exact(length);
  output.length = length;
  output.bytes.as_mut_ptr()
}

struct Library {
  new: unsafe extern "C" fn(*const c_void) -> *mut c_void,
  free: unsafe extern "C" fn(*mut c_void),
  call: unsafe extern "C" fn(
    *mut c_void,
    *const u8,
    usize,
    *const u8,
    usize,
    *mut c_void,
    Alloc,
  ) -> bool,
  image: unsafe extern "C" fn(*mut c_void, usize, *mut [u32; 2], *mut c_void, Alloc, u32) -> i32,
  presented: unsafe extern "C" fn(*const c_void) -> bool,
  allocated: unsafe extern "C" fn(*mut c_void) -> u64,
}

pub fn library_name(platform: &str) -> Option<&'static str> {
  match platform {
    "macos" => Some("libOmaWebGPU.dylib"),
    "windows" => Some("OmaWebGPU.dll"),
    _ => None,
  }
}

#[cfg(target_os = "linux")]
fn load() -> Result<Library> {
  use OmaWebGPU as webgpu;
  Ok(Library {
    new: webgpu::omapp_webgpu_new,
    free: webgpu::omapp_webgpu_free,
    call: webgpu::omapp_webgpu_call,
    image: webgpu::omapp_webgpu_image,
    presented: webgpu::omapp_webgpu_presented,
    allocated: webgpu::omapp_webgpu_allocated,
  })
}

#[cfg(not(target_os = "linux"))]
fn load() -> Result<Library> {
  let name =
    library_name(std::env::consts::OS).context("WebGPU is unavailable on this platform")?;
  let library = crate::native::library::load(name, "WebGPU", b"omapp_webgpu_abi\0", ABI, "")?;
  unsafe {
    Ok(Library {
      new: *library.get(b"omapp_webgpu_new\0")?,
      free: *library.get(b"omapp_webgpu_free\0")?,
      call: *library.get(b"omapp_webgpu_call\0")?,
      image: *library.get(b"omapp_webgpu_image\0")?,
      presented: *library.get(b"omapp_webgpu_presented\0")?,
      allocated: *library.get(b"omapp_webgpu_allocated\0")?,
    })
  }
}

#[derive(Default)]
pub struct Gpu {
  raw: Option<(NonNull<c_void>, &'static Library)>,
  images: HashMap<usize, Arc<renderer::RenderImage>>,
  // The image before the last of each canvas. Once the window drops it, the next frame reads into its buffer.
  old: HashMap<usize, Arc<renderer::RenderImage>>,
  // The stream id of the frames of each canvas and the number of the last one.
  streams: HashMap<usize, [u64; 2]>,
  /// The last `image()` call left a frame on its way to the CPU.
  pub late: bool,
}

impl Gpu {
  pub fn call(&mut self, op: &str, args: &[u8]) -> Result<Value> {
    // A released node is never asked for its image again, so its last frame must go here.
    if op == "resetCanvas"
      && let Ok([node]) = serde_json::from_slice::<[usize; 1]>(args)
    {
      self.images.remove(&node);
      self.old.remove(&node);
    }
    let (raw, library) = match self.raw {
      Some(raw) => raw,
      None => {
        static LIBRARY: OnceLock<Result<Library, String>> = OnceLock::new();
        let library = LIBRARY
          .get_or_init(|| load().map_err(|error| format!("{error:#}")))
          .as_ref()
          .map_err(|error| anyhow!("{error}"))?;
        let raw = NonNull::new(unsafe { (library.new)((&raw const HOST).cast()) })
          .context("Cannot create WebGPU state")?;
        *self.raw.insert((raw, library))
      }
    };
    if op == "poll" {
      READY.with(|ready| ready.store(0, Ordering::Release));
    }
    let mut output = Output::default();
    let ok = unsafe {
      (library.call)(
        raw.as_ptr(),
        op.as_ptr(),
        op.len(),
        args.as_ptr(),
        args.len(),
        (&raw mut output).cast(),
        alloc,
      )
    };
    let bytes = output.finish();
    if !ok {
      bail!("{}", String::from_utf8_lossy(&bytes));
    }
    Ok(serde_json::from_slice(&bytes)?)
  }

  pub fn presented(&self) -> bool {
    self
      .raw
      .is_some_and(|(raw, library)| unsafe { (library.presented)(raw.as_ptr()) })
  }

  /// `wait` is the time in ms to wait for a frame that is on its way to the CPU.
  pub fn image(&mut self, node: usize, wait: u32) -> Result<Option<Arc<renderer::RenderImage>>> {
    let Some((raw, library)) = self.raw else {
      return Ok(None);
    };
    let spare = (self.old.remove(&node))
      .and_then(Arc::into_inner)
      .map(renderer::RenderImage::into_bytes);
    let (mut size, mut output) = (
      [0; 2],
      Output {
        bytes: spare.unwrap_or_default(),
        length: 0,
      },
    );
    let status = unsafe {
      (library.image)(
        raw.as_ptr(),
        node,
        &mut size,
        (&raw mut output).cast(),
        alloc,
        wait,
      )
    };
    self.late = status >= 4;
    match status & !4 {
      0 => {
        self.images.remove(&node);
        self.old.remove(&node);
        self.streams.remove(&node);
        Ok(None)
      }
      1 => Ok(self.images.get(&node).cloned()),
      2 => {
        let pixels = output.finish();
        ensure!(
          pixels.len() == size[0] as usize * size[1] as usize * 4,
          "Invalid canvas pixels"
        );
        let stream = self
          .streams
          .entry(node)
          .or_insert([renderer::Stream::new_id(), 0]);
        stream[1] += 1;
        let image = Arc::new(
          renderer::RenderImage::new(size[0], size[1], pixels).streamed(renderer::Stream {
            id: stream[0],
            frame: stream[1],
            changed: [0, 0, size[0], size[1]],
          }),
        );
        if let Some(old) = self.images.insert(node, image.clone()) {
          self.old.insert(node, old);
        }
        Ok(Some(image))
      }
      _ => bail!("{}", String::from_utf8_lossy(&output.finish())),
    }
  }

  pub fn take_allocated(&mut self) -> u64 {
    self.raw.map_or(0, |(raw, library)| unsafe {
      (library.allocated)(raw.as_ptr())
    })
  }
}

impl Drop for Gpu {
  fn drop(&mut self) {
    if let Some((raw, library)) = self.raw {
      unsafe { (library.free)(raw.as_ptr()) };
    }
  }
}

#[cfg(test)]
mod tests {
  use crate::{
    dom::Document, host::Host, host::context::JsContext, jsc::JavaScriptCore, jsc::Role,
    render::Page,
  };
  use std::{cell::RefCell, rc::Rc};

  fn page() -> Option<(Rc<RefCell<Host>>, JsContext)> {
    let host = Rc::new(RefCell::new(Host::default()));
    host.borrow().store.borrow_mut().pages.insert(
      1,
      Page {
        doc: Document::parse("<body></body>"),
        dirty: false,
        ..Default::default()
      },
    );
    let engine = JsContext::new(
      JavaScriptCore::load().unwrap(),
      host.clone(),
      Role::Renderer(1),
    )
    .unwrap();
    // Without a GPU adapter, the test is skipped.
    let gpu = host
      .borrow()
      .store
      .borrow_mut()
      .graphics
      .entry(1)
      .or_default()
      .call("adapter", b"[{}]");
    if gpu.unwrap().is_null() {
      eprintln!("Skipped: no GPU adapter");
      return None;
    }
    Some((host, engine))
  }

  fn stats(host: &Rc<RefCell<Host>>, key: &str) -> u64 {
    host
      .borrow()
      .store
      .borrow_mut()
      .graphics
      .get_mut(&1)
      .unwrap()
      .call("stats", b"[]")
      .unwrap()[key]
      .as_u64()
      .unwrap()
  }

  #[test]
  fn sweep_destroys_unreachable_devices() {
    let Some((host, engine)) = page() else {
      return;
    };
    engine.eval("globalThis.created=0;(async()=>{const adapter=await navigator.gpu.requestAdapter();for(let i=0;i<100;i++){await adapter.requestDevice();created++}})()","test").unwrap();
    for _ in 0..30 {
      engine.collect_garbage();
      engine.tick().unwrap();
      if engine.eval("created", "test").unwrap() == "100" && stats(&host, "devices") == 0 {
        break;
      }
      engine
        .eval(
          "(()=>{const data=Array.from({length:10000},()=>({}))})()",
          "test",
        )
        .unwrap();
    }
    assert_eq!(engine.eval("created", "test").unwrap(), "100");
    assert_eq!(stats(&host, "devices"), 0);
  }

  #[test]
  fn reports_gpu_memory_so_unreachable_buffers_are_released() {
    let Some((host, engine)) = page() else {
      return;
    };
    engine.eval("(async()=>{globalThis.device=await (await navigator.gpu.requestAdapter()).requestDevice()})()", "test").unwrap();
    let mut peak = 0;
    for _ in 0..100 {
      engine
        .eval(
          "for(let i=0;i<2;i++)device.createBuffer({size:16<<20,usage:GPUBufferUsage.COPY_DST})",
          "test",
        )
        .unwrap();
      engine.tick().unwrap();
      peak = peak.max(stats(&host, "resources"));
    }
    // A full GC comes at the latest after 512 MB of reports, 32 of these buffers, also when the machine is busy.
    assert!(peak <= 40, "{peak} unreachable buffers stayed alive");
  }
}
