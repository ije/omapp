// The crate has the name of its file, libOmaWebGPU.
#![allow(non_snake_case)]

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
  borrow::Cow,
  collections::{HashMap, HashSet},
  ffi::c_void,
  sync::{
    Arc, Condvar, Mutex, OnceLock,
    atomic::{AtomicU8, AtomicUsize, Ordering},
    mpsc::Sender,
  },
};
use wgpu::*;

pub use omapp_abi::{
  Alloc,
  webgpu::{ABI, Host},
};

static HOST: OnceLock<Host> = OnceLock::new();

fn host() -> &'static Host {
  HOST.get().expect("omapp_webgpu_new sets the host")
}

struct Waker(*mut c_void);

// SAFETY: runtime wakers are `Send + Sync`, so wgpu threads may wake the loop with them.
unsafe impl Send for Waker {}
unsafe impl Sync for Waker {}

impl Waker {
  fn current() -> Self {
    Self((host().waker)())
  }

  fn wake(&self) {
    (host().wake)(self.0)
  }
}

impl Drop for Waker {
  fn drop(&mut self) {
    (host().drop_waker)(self.0)
  }
}

fn base64(bytes: &[u8]) -> Value {
  match (host().write)(bytes.as_ptr(), bytes.len()) {
    usize::MAX => Value::String(STANDARD.encode(bytes)),
    index => json!({"$omappBytes": index}),
  }
}

fn output(output: *mut c_void, alloc: Alloc, bytes: &[u8]) {
  let target = alloc(output, bytes.len());
  unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len()) };
}

#[unsafe(no_mangle)]
pub extern "C" fn omapp_webgpu_abi() -> u32 {
  ABI
}

/// # Safety
/// `host` points to a `Host`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_webgpu_new(host: *const c_void) -> *mut c_void {
  HOST.get_or_init(|| unsafe { *host.cast::<Host>() });
  Box::into_raw(Box::<Gpu>::default()).cast()
}

/// # Safety
/// `gpu` comes from `omapp_webgpu_new` and is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_webgpu_free(gpu: *mut c_void) {
  drop(unsafe { Box::from_raw(gpu.cast::<Gpu>()) });
}

/// Writes the JSON result, or the error message when it returns false.
///
/// # Safety
/// `gpu` comes from `omapp_webgpu_new`, and `op` and `args` point to UTF-8 text.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_webgpu_call(
  gpu: *mut c_void,
  op: *const u8,
  op_length: usize,
  args: *const u8,
  args_length: usize,
  out: *mut c_void,
  alloc: Alloc,
) -> bool {
  let gpu = unsafe { &mut *gpu.cast::<Gpu>() };
  let result = (|| -> Result<Vec<u8>> {
    let op = std::str::from_utf8(unsafe { std::slice::from_raw_parts(op, op_length) })?;
    let args = serde_json::from_slice(unsafe { std::slice::from_raw_parts(args, args_length) })?;
    Ok(serde_json::to_vec(&gpu.call(op, &args)?)?)
  })();
  match result {
    Ok(json) => {
      output(out, alloc, &json);
      true
    }
    Err(error) => {
      output(out, alloc, error.to_string().as_bytes());
      false
    }
  }
}

/// Returns 0 when the canvas has no image, 1 when its last image is current, 2 after writing a new
/// BGRA frame of `size`, and -1 after writing an error message. While a frame is on its way to the CPU,
/// it waits up to `wait` ms for it, and an error ends a wait that times out. The result has 4 more when a
/// frame is still on its way.
///
/// # Safety
/// `gpu` comes from `omapp_webgpu_new`, and `size` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_webgpu_image(
  gpu: *mut c_void,
  node: usize,
  size: *mut [u32; 2],
  out: *mut c_void,
  alloc: Alloc,
  wait: u32,
) -> i32 {
  let gpu = unsafe { &mut *gpu.cast::<Gpu>() };
  let deadline = std::time::Instant::now() + std::time::Duration::from_millis(wait.into());
  let (result, reading) = loop {
    let done = gpu.done.clone();
    let seen = *done.readbacks.0.lock().unwrap();
    let result = gpu.image(node, unsafe { &mut *size }, out, alloc);
    // A frame can get ready after the read above, so a frame in any state but idle is on its way.
    let reading = gpu.canvases.get(&node).is_some_and(|canvas| {
      (canvas.readbacks.iter()).any(|(_, state, _)| state.load(Ordering::Acquire) != IDLE)
    });
    if wait == 0 || !matches!(result, Ok(None | Some(false))) || !reading {
      break (result, reading);
    }
    let left = deadline.saturating_duration_since(std::time::Instant::now());
    let timeout = (done.readbacks.1)
      .wait_timeout_while(done.readbacks.0.lock().unwrap(), left, |count| {
        *count == seen
      })
      .unwrap()
      .1;
    if timeout.timed_out() {
      break (
        Err(anyhow::anyhow!(
          "The WebGPU canvas frame did not reach the CPU in {wait} ms"
        )),
        true,
      );
    }
  };
  match result {
    Ok(image) => image.map_or(0, |fresh| 1 + i32::from(fresh)) + 4 * i32::from(reading),
    Err(error) => {
      output(out, alloc, error.to_string().as_bytes());
      -1
    }
  }
}

/// # Safety
/// `gpu` comes from `omapp_webgpu_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_webgpu_presented(gpu: *const c_void) -> bool {
  unsafe { &*gpu.cast::<Gpu>() }.presented()
}

/// Returns and resets the GPU bytes allocated since the last call.
///
/// # Safety
/// `gpu` comes from `omapp_webgpu_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_webgpu_allocated(gpu: *mut c_void) -> u64 {
  std::mem::take(&mut unsafe { &mut *gpu.cast::<Gpu>() }.allocated)
}

const FEATURES: &[(&str, Features)] = &[
  ("depth-clip-control", Features::DEPTH_CLIP_CONTROL),
  ("depth32float-stencil8", Features::DEPTH32FLOAT_STENCIL8),
  ("texture-compression-bc", Features::TEXTURE_COMPRESSION_BC),
  (
    "texture-compression-etc2",
    Features::TEXTURE_COMPRESSION_ETC2,
  ),
  (
    "texture-compression-astc",
    Features::TEXTURE_COMPRESSION_ASTC,
  ),
  ("shader-f16", Features::SHADER_F16),
  ("float32-filterable", Features::FLOAT32_FILTERABLE),
  (
    "rg11b10ufloat-renderable",
    Features::RG11B10UFLOAT_RENDERABLE,
  ),
  ("bgra8unorm-storage", Features::BGRA8UNORM_STORAGE),
  ("timestamp-query", Features::TIMESTAMP_QUERY),
];

// Turns the GPU ticks of resolved timestamps into nanoseconds: each 64-bit value times `scale`, a 16.16 fixed-point
// period, in 16-bit limbs.
const TICKS_TO_NS: &str = "
struct Params { count: u32, scale: u32 }
@group(0) @binding(0) var<storage, read_write> times: array<vec2<u32>>;
@group(0) @binding(1) var<uniform> params: Params;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
  if (id.x >= params.count) { return; }
  let t = times[id.x];
  var a = array<u32, 4>(t.x & 0xffffu, t.x >> 16u, t.y & 0xffffu, t.y >> 16u);
  var b = array<u32, 2>(params.scale & 0xffffu, params.scale >> 16u);
  var r = array<u32, 6>();
  for (var i = 0u; i < 4u; i++) {
    var carry = 0u;
    for (var j = 0u; j < 2u; j++) {
      let v = a[i] * b[j] + r[i + j] + carry;
      r[i + j] = v & 0xffffu;
      carry = v >> 16u;
    }
    r[i + 2u] = carry;
  }
  times[id.x] = vec2<u32>(r[1] | (r[2] << 16u), r[3] | (r[4] << 16u));
}";

#[derive(Default)]
struct Gpu {
  instance: Option<Instance>,
  adapters: HashMap<u64, Adapter>,
  devices: HashMap<u64, (Device, Queue, Poller)>,
  resources: HashMap<u64, (u64, Resource)>,
  canvases: HashMap<usize, Canvas>,
  textures: HashMap<u64, HashSet<u64>>,
  mapped: HashMap<u64, std::ops::Range<u64>>,
  maps: HashMap<u64, (u64, std::ops::Range<u64>)>,
  done: Arc<Done>,
  allocated: u64,
  next: u64,
  // The timestamp query sets, and by device the pipeline that turns ticks into ns when a tick is not 1 ns.
  timestamps: HashSet<u64>,
  stamps: HashMap<u64, ComputePipeline>,
}

const IDLE: u8 = 0;
const PENDING: u8 = 1;
const READY: u8 = 2;
const FAILED: u8 = 3;

// The poll thread of a device and its count of pending callbacks. Each device has its own, so the 1 ms wait loop of
// one device does not run while only another device has work.
#[derive(Clone)]
struct Poller {
  signal: Sender<()>,
  pending: Arc<AtomicUsize>,
}

#[derive(Default)]
struct Done {
  list: Mutex<Vec<(u64, bool)>>,
  // The token of each lost device, with the message.
  lost: Mutex<Vec<(u64, String)>>,
  // Held while the poll thread polls. A map that completes there leaves its buffer unmapped for a moment, so
  // an unmap of a pending map in that moment fails: it takes this lock first.
  polls: Mutex<()>,
  // The count of finished canvas readbacks, for a wait for the next frame.
  readbacks: (Mutex<u64>, Condvar),
}

impl Done {
  fn start(self: &Arc<Self>, token: u64, poller: &Poller) -> impl FnOnce(bool) + Send + 'static {
    poller.pending.fetch_add(1, Ordering::AcqRel);
    let (done, pending, wake) = (self.clone(), poller.pending.clone(), Waker::current());
    move |ok| {
      done.list.lock().unwrap().push((token, ok));
      pending.fetch_sub(1, Ordering::AcqRel);
      wake.wake();
    }
  }
}

struct Canvas {
  device: u64,
  texture: u64,
  opaque: bool,
  dirty: bool,
  image: bool,
  readbacks: [(Buffer, Arc<AtomicU8>, u64); 2],
  frames: u64,
}

enum Resource {
  Buffer(Buffer),
  Texture(Texture),
  View(TextureView),
  Sampler(Sampler),
  Shader(ShaderModule),
  BindLayout(BindGroupLayout),
  BindGroup(BindGroup),
  PipelineLayout(PipelineLayout),
  RenderPipeline(RenderPipeline),
  ComputePipeline(ComputePipeline),
  QuerySet(QuerySet),
  External(ExternalTexture),
}

macro_rules! resource {
  ($self:expr, $device:expr, $id:expr, $kind:ident) => {{
    match $self.resources.get(&Key::key($id)?) {
      Some((owner, Resource::$kind(value))) if *owner == $device => value,
      _ => bail!(
        "Invalid {} or resource belongs to another device",
        stringify!($kind)
      ),
    }
  }};
}

fn number(value: &Value) -> Result<u64> {
  value.as_u64().context("Expected an unsigned integer")
}

// The ID of an object: a JSON number, or a word of the command stream.
trait Key {
  fn key(self) -> Result<u64>;
}

impl Key for &Value {
  fn key(self) -> Result<u64> {
    number(self)
  }
}

impl Key for u32 {
  fn key(self) -> Result<u64> {
    Ok(self.into())
  }
}

// The command stream of a submit: u32 words, with u64 values as two words, low first.
struct Words<'a>(std::slice::Iter<'a, [u8; 4]>);

impl Words<'_> {
  fn u32(&mut self) -> Result<u32> {
    let word = self.0.next().context("The GPU commands end too early")?;
    Ok(u32::from_le_bytes(*word))
  }

  fn u64(&mut self) -> Result<u64> {
    Ok(u64::from(self.u32()?) | u64::from(self.u32()?) << 32)
  }

  fn f32(&mut self) -> Result<f32> {
    Ok(f32::from_bits(self.u32()?))
  }

  fn text(&mut self) -> Result<String> {
    let length = self.u32()?;
    let units = (0..length)
      .map(|_| Ok(self.u32()? as u16))
      .collect::<Result<Vec<_>>>()?;
    Ok(String::from_utf16_lossy(&units))
  }
}

// The opcodes of the command stream, as `GPUCommands` in crates/runtime/js/web/gpu.js writes them.
const END: u32 = 0;
const RENDER: u32 = 1;
const COMPUTE: u32 = 2;
const COMMAND: u32 = 3;
const SET_PIPELINE: u32 = 10;
const SET_BIND_GROUP: u32 = 11;
// With RANGE, an offset and a size follow, and u64::MAX is no size.
const SET_VERTEX_BUFFER: u32 = 12;
const SET_INDEX_BUFFER: u32 = 13;
const DRAW: u32 = 14;
const DRAW_INDEXED: u32 = 15;
const DRAW_INDIRECT: u32 = 16;
const DRAW_INDEXED_INDIRECT: u32 = 17;
const SET_VIEWPORT: u32 = 18;
const SET_SCISSOR_RECT: u32 = 19;
const SET_STENCIL_REFERENCE: u32 = 20;
const SET_BLEND_CONSTANT: u32 = 21;
const DISPATCH: u32 = 22;
const DISPATCH_INDIRECT: u32 = 23;
const PUSH_DEBUG_GROUP: u32 = 24;
const POP_DEBUG_GROUP: u32 = 25;
const INSERT_DEBUG_MARKER: u32 = 26;
const BEGIN_OCCLUSION_QUERY: u32 = 27;
const END_OCCLUSION_QUERY: u32 = 28;
const RANGE: u32 = 0x100;

fn decode<T: DeserializeOwned>(value: &Value, default: Value) -> Result<T> {
  Ok(serde_json::from_value(if value.is_null() {
    default
  } else {
    value.clone()
  })?)
}

// Host bytes stay valid only until the current call returns.
fn bytes(value: &Value) -> Result<Cow<'_, [u8]>> {
  if let Some(index) = value.get("$omappBytes").and_then(Value::as_u64) {
    let mut length = 0;
    let data = (host().read)(index as usize, &mut length);
    ensure!(!data.is_null(), "Invalid binary argument");
    return Ok(Cow::Borrowed(unsafe {
      std::slice::from_raw_parts(data, length)
    }));
  }
  Ok(Cow::Owned(match value.as_str() {
    Some(text) => STANDARD.decode(text)?,
    None => Vec::deserialize(value)?,
  }))
}

fn list(value: &Value) -> &[Value] {
  value.as_array().map_or(&[], Vec::as_slice)
}

fn at<'a>(value: &'a Value, index: usize, name: &str) -> &'a Value {
  if value.is_array() {
    &value[index]
  } else {
    &value[name]
  }
}

fn extent(value: &Value) -> Result<Extent3d> {
  Ok(Extent3d {
    width: u32::try_from(number(at(value, 0, "width"))?)?,
    height: u32::try_from(at(value, 1, "height").as_u64().unwrap_or(1))?,
    depth_or_array_layers: u32::try_from(at(value, 2, "depthOrArrayLayers").as_u64().unwrap_or(1))?,
  })
}

fn color(value: &Value) -> Color {
  let channel = |index, name| at(value, index, name).as_f64().unwrap_or(0.);
  Color {
    r: channel(0, "r"),
    g: channel(1, "g"),
    b: channel(2, "b"),
    a: channel(3, "a"),
  }
}

fn feature_names(features: Features) -> Vec<&'static str> {
  let mut names: Vec<_> = FEATURES
    .iter()
    .filter(|(_, f)| features.contains(*f))
    .map(|(n, _)| *n)
    .collect();
  names.push("core-features-and-limits");
  names
}

fn layout(value: &Value) -> Result<TexelCopyBufferLayout> {
  Ok(TexelCopyBufferLayout {
    offset: value["offset"].as_u64().unwrap_or(0),
    bytes_per_row: decode(&value["bytesPerRow"], Value::Null)?,
    rows_per_image: decode(&value["rowsPerImage"], Value::Null)?,
  })
}

impl Gpu {
  fn insert(&mut self, device: u64, resource: Resource) -> Value {
    self.next += 1;
    self.resources.insert(self.next, (device, resource));
    json!(self.next)
  }

  fn bind_group(
    &self,
    device: u64,
    words: &mut Words<'_>,
    touched: &mut HashSet<u64>,
  ) -> Result<(u32, Option<&BindGroup>, Vec<u32>)> {
    let (index, group, count) = (words.u32()?, words.u32()?, words.u32()?);
    let offsets = (0..count)
      .map(|_| words.u32())
      .collect::<Result<Vec<_>>>()?;
    // A null bind group clears the slot in both render and compute passes.
    let group = if group == 0 {
      None
    } else {
      touched.extend(self.textures.get(&group.into()).into_iter().flatten());
      Some(resource!(self, device, group, BindGroup))
    };
    Ok((index, group, offsets))
  }

  fn copy_texture<'a>(&'a self, device: u64, value: &Value) -> Result<TexelCopyTextureInfo<'a>> {
    let origin = &value["origin"];
    Ok(TexelCopyTextureInfo {
      texture: resource!(self, device, &value["texture"], Texture),
      mip_level: decode(&value["mipLevel"], json!(0))?,
      origin: Origin3d {
        x: decode(at(origin, 0, "x"), json!(0))?,
        y: decode(at(origin, 1, "y"), json!(0))?,
        z: decode(at(origin, 2, "z"), json!(0))?,
      },
      aspect: decode(&value["aspect"], json!("all"))?,
    })
  }

  fn call(&mut self, op: &str, args: &Value) -> Result<Value> {
    if op == "stats" {
      return Ok(json!({"devices": self.devices.len(), "resources": self.resources.len()}));
    }
    if op == "adapter" {
      let instance = self.instance.get_or_insert_with(|| {
        let mut descriptor = InstanceDescriptor::new_without_display_handle();
        descriptor.backends = Backends::METAL | Backends::VULKAN | Backends::DX12;
        Instance::new(descriptor)
      });
      let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
        power_preference: decode(&args[0]["powerPreference"], json!("none"))?,
        force_fallback_adapter: args[0]["forceFallbackAdapter"] == true,
        compatible_surface: None,
        apply_limit_buckets: false,
      }));
      let Ok(adapter) = adapter else {
        return Ok(Value::Null);
      };
      self.next += 1;
      let info = adapter.get_info();
      let result = json!({"id":self.next,"features":feature_names(adapter.features()),"limits":adapter.limits(),"info":{"vendor":format!("{:x}",info.vendor),"architecture":"","device":format!("{:x}",info.device),"description":info.name,"isFallbackAdapter":info.device_type==DeviceType::Cpu}});
      self.adapters.insert(self.next, adapter);
      return Ok(result);
    }
    if op == "device" {
      let adapter = self
        .adapters
        .get(&number(&args[0])?)
        .context("Invalid adapter")?;
      let desc = &args[1];
      let mut features = Features::empty();
      for name in list(&desc["requiredFeatures"]) {
        if name == "core-features-and-limits" {
          continue;
        }
        features |= FEATURES
          .iter()
          .find(|(n, _)| name == *n)
          .context("Unsupported WebGPU feature")?
          .1;
      }
      let limits: Limits = decode(&desc["requiredLimits"], json!({}))?;
      let (device, queue) = pollster::block_on(adapter.request_device(&DeviceDescriptor {
        label: desc["label"].as_str(),
        // importExternalTexture() needs this wgpu feature, which WebGPU doesn't name.
        required_features: features | (adapter.features() & Features::EXTERNAL_TEXTURE),
        required_limits: limits,
        default_queue: QueueDescriptor { label: None },
        memory_hints: MemoryHints::MemoryUsage,
        trace: Trace::Off,
        experimental_features: ExperimentalFeatures::disabled(),
      }))?;
      device.on_uncaptured_error(std::sync::Arc::new(|error| {
        eprintln!("omapp: WebGPU error: {error}")
      }));
      // The token that resolves device.lost.
      self.next += 1;
      let (lost, done, wake) = (self.next, self.done.clone(), Waker::current());
      device.set_device_lost_callback(move |_, message| {
        done.lost.lock().unwrap().push((lost, message));
        wake.wake();
      });
      self.next += 1;
      if features.contains(Features::TIMESTAMP_QUERY) && queue.get_timestamp_period() != 1. {
        let module = device.create_shader_module(ShaderModuleDescriptor {
          label: Some("timestamps"),
          source: ShaderSource::Wgsl(TICKS_TO_NS.into()),
        });
        let pipeline = device.create_compute_pipeline(&ComputePipelineDescriptor {
          label: Some("timestamps"),
          layout: None,
          module: &module,
          entry_point: None,
          compilation_options: Default::default(),
          cache: None,
        });
        self.stamps.insert(self.next, pipeline);
      }
      let result = json!({"id":self.next,"lost":lost,"features":feature_names(features),"limits":device.limits()});
      let (signal, wait) = std::sync::mpsc::channel::<()>();
      let pending = Arc::new(AtomicUsize::new(0));
      // wgpu panics when the poll of a lost device fails, so poll the core device, which returns the error.
      let poller = device.as_core().context("GPU device is not native")?;
      let (done, count) = (self.done.clone(), pending.clone());
      std::thread::Builder::new()
        .name("omapp-gpu".into())
        .spawn(move || {
          while wait.recv().is_ok() {
            // Keep poll waits short: they hold the lock that destroy() needs.
            while count.load(Ordering::Acquire) > 0 {
              let wait = wgt::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_millis(1)),
              };
              let status = {
                let _poll = done.polls.lock().unwrap();
                poller.poll(wait)
              };
              if let Ok(PollStatus::QueueEmpty) | Err(wgc::device::WaitIdleError::Device(_)) =
                status
              {
                break;
              }
            }
          }
        })?;
      self
        .devices
        .insert(self.next, (device, queue, Poller { signal, pending }));
      return Ok(result);
    }
    if op == "releaseAdapter" {
      self.adapters.remove(&number(&args[0])?);
      return Ok(Value::Null);
    }
    if op == "poll" {
      let done = std::mem::take(&mut *self.done.list.lock().unwrap());
      let mut results = Vec::with_capacity(done.len());
      for (token, message) in std::mem::take(&mut *self.done.lost.lock().unwrap()) {
        results.push(json!([token, message]));
      }
      for (token, ok) in done {
        let Some((key, range)) = self.maps.remove(&token) else {
          results.push(json!([token, ok]));
          continue;
        };
        let Some((_, Resource::Buffer(buffer))) = self.resources.get(&key) else {
          results.push(json!([token, null]));
          continue;
        };
        // wgpu gives no read view of a buffer that is mapped for writing, so the page keeps what it wrote.
        let data = match ok {
          true if buffer.usage().contains(BufferUsages::MAP_WRITE) => Some(json!(true)),
          true => (buffer.slice(range.clone()).get_mapped_range().ok()).map(|view| base64(&view)),
          false => None,
        };
        match data {
          Some(data) => {
            results.push(json!([token, data]));
            self.mapped.insert(key, range);
          }
          None => {
            buffer.unmap();
            results.push(json!([token, null]));
          }
        }
      }
      return Ok(json!(results));
    }
    if op == "resetCanvas" {
      if let Some(canvas) = self.canvases.remove(&(number(&args[0])? as usize)) {
        self.resources.remove(&canvas.texture);
      }
      return Ok(Value::Null);
    }
    let id = number(&args[0])?;
    let (device, queue, _) = self
      .devices
      .get(&id)
      .context("GPU device is destroyed or invalid")?
      .clone();
    let validation = device.push_error_scope(ErrorFilter::Validation);
    let oom = device.push_error_scope(ErrorFilter::OutOfMemory);
    let result = self.execute(op, id, &device, &queue, &args[1]);
    let oom = pollster::block_on(oom.pop());
    let validation = pollster::block_on(validation.pop());
    // A wrong type or enum value throws, as a TypeError does in browsers. Other failed checks, like an unknown or
    // destroyed object, are validation errors.
    let (error, kind, result) = match (oom.or(validation), result) {
      (Some(error), result) => {
        let kind = if matches!(error, Error::OutOfMemory { .. }) {
          "out-of-memory"
        } else {
          "validation"
        };
        (error.to_string(), kind, result.ok())
      }
      (None, Err(error)) if !error.is::<serde_json::Error>() => {
        (format!("{error:#}"), "validation", None)
      }
      (None, result) => return result,
    };
    if op == "canvasTexture"
      && let Some(node) = args[1]["canvas"].as_u64()
    {
      self.canvases.remove(&(node as usize));
    } else if let Some(key) = result
      .as_ref()
      .and_then(Value::as_u64)
      .and_then(|key| match op {
        "createBuffer" => self.mapped.remove(&key).map(|_| key),
        "mapBuffer" => self.maps.remove(&key).map(|(key, _)| key),
        _ => None,
      })
      && let Some((_, Resource::Buffer(buffer))) = self.resources.get(&key)
    {
      buffer.unmap();
    }
    Ok(json!({"gpuError":error,"kind":kind,"value":result}))
  }

  fn execute(
    &mut self,
    op: &str,
    id: u64,
    device: &Device,
    queue: &Queue,
    p: &Value,
  ) -> Result<Value> {
    let label = p["label"].as_str();
    let resource = match op {
      "createBuffer" => {
        let size = number(&p["size"])?;
        let mut usage: BufferUsages =
          wgt::BufferUsagesWebGPU::from_bits(number(&p["usage"])? as u32)
            .context("Invalid buffer usage")?
            .into();
        // The pass that turns timestamps into ns writes into the buffers they resolve into.
        if usage.contains(BufferUsages::QUERY_RESOLVE) && self.stamps.contains_key(&id) {
          usage |= BufferUsages::STORAGE;
        }
        let buffer = device.create_buffer(&BufferDescriptor {
          label,
          size,
          usage,
          mapped_at_creation: p["mappedAtCreation"] == true,
        });
        self.allocated = self.allocated.saturating_add(size);
        let key = self.insert(id, Resource::Buffer(buffer));
        if p["mappedAtCreation"] == true {
          self.mapped.insert(self.next, 0..size);
        }
        return Ok(key);
      }
      "createTexture" => {
        let formats: Vec<TextureFormat> = decode(&p["viewFormats"], json!([]))?;
        let texture = device.create_texture(&TextureDescriptor {
          label,
          size: extent(&p["size"])?,
          mip_level_count: decode(&p["mipLevelCount"], json!(1))?,
          sample_count: decode(&p["sampleCount"], json!(1))?,
          dimension: decode(&p["dimension"], json!("2d"))?,
          format: decode(&p["format"], Value::Null)?,
          usage: TextureUsages::from_bits(number(&p["usage"])? as u32)
            .context("Invalid texture usage")?,
          view_formats: &formats,
          texture_binding_view_dimension: None,
        });
        // The size of an invalid texture can overflow, and the wgpu estimate panics for some formats.
        let format = texture.format();
        let (width, height) = format.block_dimensions();
        let size = texture.size();
        self.allocated = [
          size.width.div_ceil(width),
          size.height.div_ceil(height),
          size.depth_or_array_layers,
          texture.sample_count(),
        ]
        .into_iter()
        .fold(
          format.block_copy_size(None).unwrap_or(4).into(),
          |total: u64, count| total.saturating_mul(count.into()),
        )
        .saturating_add(self.allocated);
        Resource::Texture(texture)
      }
      "createView" => Resource::View(resource!(self, id, &p[0], Texture).create_view(
        &TextureViewDescriptor {
          label: p[1]["label"].as_str(),
          format: decode(&p[1]["format"], Value::Null)?,
          dimension: decode(&p[1]["dimension"], Value::Null)?,
          aspect: decode(&p[1]["aspect"], json!("all"))?,
          base_mip_level: decode(&p[1]["baseMipLevel"], json!(0))?,
          mip_level_count: decode(&p[1]["mipLevelCount"], Value::Null)?,
          base_array_layer: decode(&p[1]["baseArrayLayer"], json!(0))?,
          array_layer_count: decode(&p[1]["arrayLayerCount"], Value::Null)?,
          usage: None,
          swizzle: TextureComponentSwizzle::default(),
        },
      )),
      "createSampler" => Resource::Sampler(device.create_sampler(&SamplerDescriptor {
        label,
        address_mode_u: decode(&p["addressModeU"], json!("clamp-to-edge"))?,
        address_mode_v: decode(&p["addressModeV"], json!("clamp-to-edge"))?,
        address_mode_w: decode(&p["addressModeW"], json!("clamp-to-edge"))?,
        mag_filter: decode(&p["magFilter"], json!("nearest"))?,
        min_filter: decode(&p["minFilter"], json!("nearest"))?,
        mipmap_filter: decode(&p["mipmapFilter"], json!("nearest"))?,
        lod_min_clamp: decode(&p["lodMinClamp"], json!(0))?,
        lod_max_clamp: decode(&p["lodMaxClamp"], json!(32))?,
        compare: decode(&p["compare"], Value::Null)?,
        anisotropy_clamp: decode(&p["maxAnisotropy"], json!(1))?,
        border_color: None,
      })),
      "getCompilationInfo" => {
        let info = pollster::block_on(resource!(self, id, p, Shader).get_compilation_info());
        return Ok(
          json!({"messages":info.messages.into_iter().map(|message| json!({
                    "message":message.message,
                    "type":match message.message_type { CompilationMessageType::Error => "error", CompilationMessageType::Warning => "warning", CompilationMessageType::Info => "info" },
                    "lineNum":message.location.map_or(0, |l| l.line_number),
                    "linePos":0,"offset":0,"length":0
                })).collect::<Vec<_>>()}),
        );
      }
      "createShaderModule" => {
        Resource::Shader(device.create_shader_module(ShaderModuleDescriptor {
          label,
          source: ShaderSource::Wgsl(p["code"].as_str().context("Missing WGSL shader")?.into()),
        }))
      }
      "createBindGroupLayout" => {
        let entries = list(&p["entries"])
          .iter()
          .map(|e| -> Result<_> {
            let ty = if e["buffer"].is_object() {
              BindingType::Buffer {
                ty: match e["buffer"]["type"].as_str().unwrap_or("uniform") {
                  "uniform" => BufferBindingType::Uniform,
                  "storage" => BufferBindingType::Storage { read_only: false },
                  "read-only-storage" => BufferBindingType::Storage { read_only: true },
                  _ => bail!("Invalid buffer binding type"),
                },
                has_dynamic_offset: e["buffer"]["hasDynamicOffset"] == true,
                min_binding_size: BufferSize::new(
                  e["buffer"]["minBindingSize"].as_u64().unwrap_or(0),
                ),
              }
            } else if e["sampler"].is_object() {
              BindingType::Sampler(decode(&e["sampler"]["type"], json!("filtering"))?)
            } else if e["texture"].is_object() {
              BindingType::Texture {
                sample_type: match e["texture"]["sampleType"].as_str().unwrap_or("float") {
                  "float" => TextureSampleType::Float { filterable: true },
                  "unfilterable-float" => TextureSampleType::Float { filterable: false },
                  "depth" => TextureSampleType::Depth,
                  "sint" => TextureSampleType::Sint,
                  "uint" => TextureSampleType::Uint,
                  _ => bail!("Invalid texture sample type"),
                },
                view_dimension: decode(&e["texture"]["viewDimension"], json!("2d"))?,
                multisampled: e["texture"]["multisampled"] == true,
              }
            } else if e["externalTexture"].is_object() {
              BindingType::ExternalTexture
            } else if e["storageTexture"].is_object() {
              BindingType::StorageTexture {
                access: decode(&e["storageTexture"]["access"], json!("write-only"))?,
                format: decode(&e["storageTexture"]["format"], Value::Null)?,
                view_dimension: decode(&e["storageTexture"]["viewDimension"], json!("2d"))?,
              }
            } else {
              bail!("Unsupported binding layout")
            };
            Ok(BindGroupLayoutEntry {
              binding: decode(&e["binding"], Value::Null)?,
              visibility: wgt::ShaderStagesWebGPU::from_bits(number(&e["visibility"])? as u32)
                .context("Invalid shader visibility")?
                .into(),
              ty,
              count: None,
            })
          })
          .collect::<Result<Vec<_>>>()?;
        Resource::BindLayout(device.create_bind_group_layout(&BindGroupLayoutDescriptor {
          label,
          entries: &entries,
        }))
      }
      "createPipelineLayout" => {
        let layouts = list(&p["bindGroupLayouts"])
          .iter()
          .map(|v| -> Result<_> {
            Ok(if v.is_null() {
              None
            } else {
              Some(resource!(self, id, v, BindLayout))
            })
          })
          .collect::<Result<Vec<_>>>()?;
        // wgpu panics above its own limit.
        ensure!(
          layouts.len() <= device.limits().max_bind_groups as usize,
          "Too many bind group layouts"
        );
        Resource::PipelineLayout(device.create_pipeline_layout(&PipelineLayoutDescriptor {
          label,
          bind_group_layouts: &layouts,
          immediate_size: 0,
        }))
      }
      "createBindGroup" => {
        let entries = list(&p["entries"])
          .iter()
          .map(|e| -> Result<_> {
            let r = &e["resource"];
            let resource = if r.is_object() {
              BindingResource::Buffer(BufferBinding {
                buffer: resource!(self, id, &r["buffer"], Buffer),
                offset: r["offset"].as_u64().unwrap_or(0),
                size: r["size"].as_u64().and_then(BufferSize::new),
              })
            } else {
              match self.resources.get(&number(r)?) {
                Some((owner, Resource::View(view))) if *owner == id => {
                  BindingResource::TextureView(view)
                }
                Some((owner, Resource::Sampler(sampler))) if *owner == id => {
                  BindingResource::Sampler(sampler)
                }
                Some((owner, Resource::External(texture))) if *owner == id => {
                  BindingResource::ExternalTexture(texture)
                }
                _ => bail!("Invalid bind group resource"),
              }
            };
            Ok(BindGroupEntry {
              binding: decode(&e["binding"], Value::Null)?,
              resource,
            })
          })
          .collect::<Result<Vec<_>>>()?;
        Resource::BindGroup(device.create_bind_group(&BindGroupDescriptor {
          label,
          layout: resource!(self, id, &p["layout"], BindLayout),
          entries: &entries,
        }))
      }
      "createRenderPipeline" => {
        let vertex = &p["vertex"];
        let fragment = &p["fragment"];
        let attributes = list(&vertex["buffers"])
          .iter()
          .map(|b| decode::<Vec<VertexAttribute>>(&b["attributes"], json!([])))
          .collect::<Result<Vec<_>>>()?;
        // wgpu panics with more vertex buffers than it has room for, and on an attribute offset that overflows.
        let limits = device.limits();
        ensure!(
          attributes.len() <= limits.max_vertex_buffers as usize
            && list(&fragment["targets"]).len() <= limits.max_color_attachments as usize
            && (attributes.iter().flatten()).all(|a| {
              (a.offset.checked_add(a.format.size()))
                .is_some_and(|end| end <= limits.max_vertex_buffer_array_stride.into())
            }),
          "Too many vertex buffers or color targets, or a vertex attribute outside the stride limit"
        );
        let buffers = list(&vertex["buffers"])
          .iter()
          .zip(&attributes)
          .map(|(b, attrs)| -> Result<_> {
            if b.is_null() {
              return Ok(None);
            }
            Ok(Some(VertexBufferLayout {
              array_stride: number(&b["arrayStride"])?,
              step_mode: decode(&b["stepMode"], json!("vertex"))?,
              attributes: attrs,
            }))
          })
          .collect::<Result<Vec<_>>>()?;
        let targets = list(&fragment["targets"])
          .iter()
          .map(|t| -> Result<_> {
            if t.is_null() {
              return Ok(None);
            }
            let blend = if t["blend"].is_null() {
              None
            } else {
              let component = |c: &Value| -> Result<_> {
                Ok(BlendComponent {
                  src_factor: decode(&c["srcFactor"], json!("one"))?,
                  dst_factor: decode(&c["dstFactor"], json!("zero"))?,
                  operation: decode(&c["operation"], json!("add"))?,
                })
              };
              Some(BlendState {
                color: component(&t["blend"]["color"])?,
                alpha: component(&t["blend"]["alpha"])?,
              })
            };
            Ok(Some(ColorTargetState {
              format: decode(&t["format"], Value::Null)?,
              blend,
              write_mask: ColorWrites::from_bits(t["writeMask"].as_u64().unwrap_or(15) as u32)
                .context("Invalid color write mask")?,
            }))
          })
          .collect::<Result<Vec<_>>>()?;
        let primitive = &p["primitive"];
        let depth = &p["depthStencil"];
        let stencil = |v: &Value| -> Result<_> {
          Ok(StencilFaceState {
            compare: decode(&v["compare"], json!("always"))?,
            fail_op: decode(&v["failOp"], json!("keep"))?,
            depth_fail_op: decode(&v["depthFailOp"], json!("keep"))?,
            pass_op: decode(&v["passOp"], json!("keep"))?,
          })
        };
        let vertex_constants: HashMap<String, f64> = decode(&vertex["constants"], json!({}))?;
        let fragment_constants: HashMap<String, f64> = decode(&fragment["constants"], json!({}))?;
        let vertex_constants: Vec<_> = vertex_constants
          .iter()
          .map(|(k, v)| (k.as_str(), *v))
          .collect();
        let fragment_constants: Vec<_> = fragment_constants
          .iter()
          .map(|(k, v)| (k.as_str(), *v))
          .collect();
        Resource::RenderPipeline(device.create_render_pipeline(&RenderPipelineDescriptor {
          label,
          layout: if p["layout"].is_number() {
            Some(resource!(self, id, &p["layout"], PipelineLayout))
          } else {
            None
          },
          vertex: VertexState {
            module: resource!(self, id, &vertex["module"], Shader),
            entry_point: vertex["entryPoint"].as_str(),
            compilation_options: PipelineCompilationOptions {
              constants: &vertex_constants,
              ..Default::default()
            },
            buffers: &buffers,
          },
          fragment: if fragment.is_null() {
            None
          } else {
            Some(FragmentState {
              module: resource!(self, id, &fragment["module"], Shader),
              entry_point: fragment["entryPoint"].as_str(),
              compilation_options: PipelineCompilationOptions {
                constants: &fragment_constants,
                ..Default::default()
              },
              targets: &targets,
            })
          },
          primitive: PrimitiveState {
            topology: decode(&primitive["topology"], json!("triangle-list"))?,
            strip_index_format: decode(&primitive["stripIndexFormat"], Value::Null)?,
            front_face: decode(&primitive["frontFace"], json!("ccw"))?,
            cull_mode: if primitive["cullMode"] == "none" {
              None
            } else {
              decode(&primitive["cullMode"], Value::Null)?
            },
            unclipped_depth: primitive["unclippedDepth"] == true,
            ..Default::default()
          },
          depth_stencil: if depth.is_null() {
            None
          } else {
            Some(DepthStencilState {
              format: decode(&depth["format"], Value::Null)?,
              depth_write_enabled: Some(depth["depthWriteEnabled"] == true),
              depth_compare: decode(&depth["depthCompare"], json!("always"))?,
              stencil: StencilState {
                front: stencil(&depth["stencilFront"])?,
                back: stencil(&depth["stencilBack"])?,
                read_mask: decode(&depth["stencilReadMask"], json!(u32::MAX))?,
                write_mask: decode(&depth["stencilWriteMask"], json!(u32::MAX))?,
              },
              bias: DepthBiasState {
                constant: decode(&depth["depthBias"], json!(0))?,
                slope_scale: decode(&depth["depthBiasSlopeScale"], json!(0))?,
                clamp: decode(&depth["depthBiasClamp"], json!(0))?,
              },
            })
          },
          multisample: MultisampleState {
            count: decode(&p["multisample"]["count"], json!(1))?,
            mask: p["multisample"]["mask"].as_u64().unwrap_or(u64::MAX),
            alpha_to_coverage_enabled: p["multisample"]["alphaToCoverageEnabled"] == true,
          },
          multiview_mask: None,
          cache: None,
        }))
      }
      "createComputePipeline" => {
        let constants: HashMap<String, f64> = decode(&p["compute"]["constants"], json!({}))?;
        Resource::ComputePipeline(
          device.create_compute_pipeline(&ComputePipelineDescriptor {
            label,
            layout: if p["layout"].is_number() {
              Some(resource!(self, id, &p["layout"], PipelineLayout))
            } else {
              None
            },
            module: resource!(self, id, &p["compute"]["module"], Shader),
            entry_point: p["compute"]["entryPoint"].as_str(),
            compilation_options: PipelineCompilationOptions {
              constants: &constants
                .iter()
                .map(|(k, v)| (k.as_str(), *v))
                .collect::<Vec<_>>(),
              ..Default::default()
            },
            cache: None,
          }),
        )
      }
      "getBindGroupLayout" => {
        let index = decode(&p[1], Value::Null)?;
        let value = match self.resources.get(&number(&p[0])?) {
          Some((owner, Resource::RenderPipeline(pipeline))) if *owner == id => {
            pipeline.get_bind_group_layout(index)
          }
          Some((owner, Resource::ComputePipeline(pipeline))) if *owner == id => {
            pipeline.get_bind_group_layout(index)
          }
          _ => bail!("Invalid pipeline"),
        };
        Resource::BindLayout(value)
      }
      "createQuerySet" => {
        let timestamp = p["type"] == "timestamp";
        ensure!(
          timestamp || p["type"] == "occlusion",
          "Invalid query set type"
        );
        let set = Resource::QuerySet(device.create_query_set(&QuerySetDescriptor {
          label,
          ty: if timestamp {
            QueryType::Timestamp
          } else {
            QueryType::Occlusion
          },
          count: decode(&p["count"], Value::Null)?,
        }));
        let key = self.insert(id, set);
        if timestamp {
          self.timestamps.insert(self.next);
        }
        return Ok(key);
      }
      "destroyQuerySet" => {
        resource!(self, id, p, QuerySet).destroy();
        self.resources.remove(&number(p)?);
        self.timestamps.remove(&number(p)?);
        return Ok(Value::Null);
      }
      // A copy of a video frame in an RGBA texture, which shaders read as texture_external.
      "createExternalTexture" => {
        let texture = resource!(self, id, p, Texture);
        let identity = [1., 0., 0., 1., 0., 0.];
        Resource::External(device.create_external_texture(
          &ExternalTextureDescriptor {
            label: None,
            width: texture.width(),
            height: texture.height(),
            format: ExternalTextureFormat::Rgba,
            yuv_conversion_matrix: [0.; 16],
            gamut_conversion_matrix: [1., 0., 0., 0., 1., 0., 0., 0., 1.],
            src_transfer_function: Default::default(),
            dst_transfer_function: Default::default(),
            sample_transform: identity,
            load_transform: identity,
          },
          &[&texture.create_view(&TextureViewDescriptor::default())],
        ))
      }
      "writeBuffer" => {
        queue.write_buffer(
          resource!(self, id, &p[0], Buffer),
          number(&p[1])?,
          &bytes(&p[2])?,
        );
        return Ok(Value::Null);
      }
      "writeTexture" => {
        queue.write_texture(
          self.copy_texture(id, &p[0])?,
          &bytes(&p[1])?,
          layout(&p[2])?,
          extent(&p[3])?,
        );
        for canvas in self
          .canvases
          .values_mut()
          .filter(|canvas| p[0]["texture"] == canvas.texture)
        {
          canvas.dirty = true;
        }
        return Ok(Value::Null);
      }
      "mapBuffer" => {
        let key = number(&p[0])?;
        let buffer = resource!(self, id, &p[0], Buffer);
        let offset = number(&p[2])?;
        let size = number(&p[3])?;
        let end = offset.checked_add(size).context("Buffer range overflow")?;
        ensure!(
          !self.mapped.contains_key(&key) && !self.maps.values().any(|(k, _)| *k == key),
          "Buffer is already mapped"
        );
        ensure!(
          size > 0 && offset % 8 == 0 && size % 4 == 0 && end <= buffer.size(),
          "Invalid mapped buffer range"
        );
        queue.submit([]);
        self.next += 1;
        self.maps.insert(self.next, (key, offset..end));
        let poller = &self.devices.get(&id).context("GPU device is destroyed")?.2;
        let done = self.done.start(self.next, poller);
        buffer.slice(offset..end).map_async(
          if p[1] == 1 {
            MapMode::Read
          } else {
            MapMode::Write
          },
          move |result| done(result.is_ok()),
        );
        let _ = poller.signal.send(());
        return Ok(json!(self.next));
      }
      "unmapBuffer" => {
        let key = number(&p[0])?;
        let buffer = resource!(self, id, &p[0], Buffer);
        let before = self.maps.len();
        self.maps.retain(|_, (k, _)| *k != key);
        if self.maps.len() < before {
          let _poll = self.done.polls.lock().unwrap();
          buffer.unmap();
          return Ok(Value::Null);
        }
        let Some(mapped) = self.mapped.get(&key) else {
          return Ok(Value::Null);
        };
        for range in list(&p[1]) {
          let bytes = bytes(&range[1])?;
          let offset = number(&range[0])?;
          if !bytes.is_empty() {
            let end = offset
              .checked_add(bytes.len() as u64)
              .context("Buffer range overflow")?;
            ensure!(
              offset % 8 == 0
                && bytes.len() % 4 == 0
                && mapped.start <= offset
                && end <= mapped.end,
              "Invalid mapped buffer range"
            );
            buffer
              .slice(offset..end)
              .get_mapped_range_mut()?
              .copy_from_slice(&bytes);
          }
        }
        buffer.unmap();
        self.mapped.remove(&key);
        return Ok(Value::Null);
      }
      "destroyBuffer" => {
        resource!(self, id, p, Buffer).destroy();
        self.resources.remove(&number(p)?);
        self.mapped.remove(&number(p)?);
        return Ok(Value::Null);
      }
      "destroyTexture" => {
        resource!(self, id, p, Texture).destroy();
        self.resources.remove(&number(p)?);
        self.canvases.retain(|_, canvas| *p != canvas.texture);
        return Ok(Value::Null);
      }
      "release" => {
        for value in list(p) {
          let key = number(value)?;
          if self
            .resources
            .get(&key)
            .is_some_and(|(owner, _)| *owner == id)
          {
            self.resources.remove(&key);
            self.textures.remove(&key);
            self.mapped.remove(&key);
            self.timestamps.remove(&key);
          }
        }
        return Ok(Value::Null);
      }
      "destroyDevice" => {
        device.destroy();
        self.resources.retain(|_, (owner, _)| *owner != id);
        self.stamps.remove(&id);
        (self.timestamps).retain(|key| self.resources.contains_key(key));
        self
          .textures
          .retain(|key, _| self.resources.contains_key(key));
        self
          .mapped
          .retain(|key, _| self.resources.contains_key(key));
        self.canvases.retain(|_, c| c.device != id);
        self.devices.remove(&id);
        return Ok(Value::Null);
      }
      "workDone" => {
        self.next += 1;
        let poller = &self.devices.get(&id).context("GPU device is destroyed")?.2;
        let done = self.done.start(self.next, poller);
        queue.on_submitted_work_done(move || done(true));
        let _ = poller.signal.send(());
        return Ok(json!(self.next));
      }
      "canvasTexture" => {
        let node = number(&p["canvas"])? as usize;
        let width = decode(&p["width"], Value::Null)?;
        let height = decode(&p["height"], Value::Null)?;
        ensure!(
          width > 0
            && height > 0
            && width <= device.limits().max_texture_dimension_2d
            && height <= device.limits().max_texture_dimension_2d,
          "Canvas dimensions exceed GPU limits"
        );
        let format: TextureFormat = decode(&p["format"], Value::Null)?;
        ensure!(
          matches!(
            format,
            TextureFormat::Bgra8Unorm | TextureFormat::Rgba8Unorm | TextureFormat::Rgba16Float
          ),
          "Canvas format must be bgra8unorm, rgba8unorm or rgba16float"
        );
        let formats: Vec<TextureFormat> = decode(&p["viewFormats"], json!([]))?;
        let usage = TextureUsages::from_bits(p["usage"].as_u64().unwrap_or(16) as u32)
          .context("Invalid canvas usage")?
          | TextureUsages::COPY_SRC;
        if let Some(canvas) = self.canvases.get(&node)
          && canvas.device == id
          && let Some((_, Resource::Texture(t))) = self.resources.get(&canvas.texture)
          && t.width() == width
          && t.height() == height
          && t.format() == format
          && t.usage() == usage
        {
          return Ok(json!(canvas.texture));
        }
        if let Some(old) = self.canvases.remove(&node) {
          self.resources.remove(&old.texture);
        }
        let texture = device.create_texture(&TextureDescriptor {
          label: Some("canvas"),
          size: Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
          },
          mip_level_count: 1,
          sample_count: 1,
          dimension: TextureDimension::D2,
          format,
          usage,
          view_formats: &formats,
          texture_binding_view_dimension: None,
        });
        // Use u64: a 32768×32768 readback needs 4 GiB.
        let pixel = format.block_copy_size(None).unwrap_or(4);
        let size = u64::from(
          (width * pixel).div_ceil(COPY_BYTES_PER_ROW_ALIGNMENT) * COPY_BYTES_PER_ROW_ALIGNMENT,
        ) * u64::from(height);
        ensure!(
          size <= device.limits().max_buffer_size,
          "Canvas is too large to read back"
        );
        let key = self.insert(id, Resource::Texture(texture));
        self.allocated =
          (self.allocated).saturating_add(u64::from(width * height * pixel) + 2 * size);
        let readback = || {
          let buffer = device.create_buffer(&BufferDescriptor {
            label: Some("canvas readback"),
            size,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
          });
          (buffer, Arc::default(), 0)
        };
        self.canvases.insert(
          node,
          Canvas {
            device: id,
            texture: number(&key)?,
            opaque: p["alphaMode"] != "premultiplied",
            dirty: true,
            image: false,
            readbacks: [readback(), readback()],
            frames: 0,
          },
        );
        return Ok(key);
      }
      "submit" => {
        let mut touched = HashSet::new();
        let mut buffers = Vec::new();
        for commands in list(p) {
          let side = list(&commands[0]);
          let bytes = bytes(&commands[1])?;
          let mut words = Words(bytes.as_chunks::<4>().0.iter());
          let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor::default());
          while let Some(op) = words.0.next().map(|word| u32::from_le_bytes(*word)) {
            let d = match op {
              COMMAND => {
                let c = side
                  .get(words.u32()? as usize)
                  .context("Invalid GPU command")?;
                match c[0].as_str().unwrap_or("") {
                  "copyBufferToBuffer" => encoder.copy_buffer_to_buffer(
                    resource!(self, id, &c[1], Buffer),
                    number(&c[2])?,
                    resource!(self, id, &c[3], Buffer),
                    number(&c[4])?,
                    number(&c[5])?,
                  ),
                  "copyTextureToTexture" => {
                    touched.extend(c[2]["texture"].as_u64());
                    encoder.copy_texture_to_texture(
                      self.copy_texture(id, &c[1])?,
                      self.copy_texture(id, &c[2])?,
                      extent(&c[3])?,
                    )
                  }
                  "copyTextureToBuffer" => encoder.copy_texture_to_buffer(
                    self.copy_texture(id, &c[1])?,
                    TexelCopyBufferInfo {
                      buffer: resource!(self, id, &c[2]["buffer"], Buffer),
                      layout: layout(&c[2])?,
                    },
                    extent(&c[3])?,
                  ),
                  "copyBufferToTexture" => {
                    touched.extend(c[2]["texture"].as_u64());
                    encoder.copy_buffer_to_texture(
                      TexelCopyBufferInfo {
                        buffer: resource!(self, id, &c[1]["buffer"], Buffer),
                        layout: layout(&c[1])?,
                      },
                      self.copy_texture(id, &c[2])?,
                      extent(&c[3])?,
                    )
                  }
                  "clearBuffer" => encoder.clear_buffer(
                    resource!(self, id, &c[1], Buffer),
                    c[2].as_u64().unwrap_or(0),
                    c[3].as_u64(),
                  ),
                  "resolveQuerySet" => {
                    let first = decode(&c[2], Value::Null)?;
                    let count: u32 = decode(&c[3], Value::Null)?;
                    let (buffer, offset) = (resource!(self, id, &c[4], Buffer), number(&c[5])?);
                    let timestamp = self.timestamps.contains(&Key::key(&c[1])?);
                    // Metal reads 0 from timestamps that the same submit wrote.
                    if timestamp {
                      let next =
                        device.create_command_encoder(&CommandEncoderDescriptor::default());
                      buffers.push(std::mem::replace(&mut encoder, next).finish());
                      queue.submit(buffers.drain(..));
                    }
                    encoder.resolve_query_set(
                      resource!(self, id, &c[1], QuerySet),
                      first..first.checked_add(count).context("Query range overflow")?,
                      buffer,
                      offset,
                    );
                    // WebGPU gives ns, and wgpu gives GPU ticks.
                    if let Some(pipeline) = self.stamps.get(&id)
                      && timestamp
                      && count > 0
                    {
                      let scale = (queue.get_timestamp_period() * 65536.).round() as u32;
                      use util::DeviceExt as _;
                      let params = device.create_buffer_init(&util::BufferInitDescriptor {
                        label: Some("timestamps"),
                        contents: &[count.to_le_bytes(), scale.to_le_bytes()].concat(),
                        usage: BufferUsages::UNIFORM,
                      });
                      let group = device.create_bind_group(&BindGroupDescriptor {
                        label: Some("timestamps"),
                        layout: &pipeline.get_bind_group_layout(0),
                        entries: &[
                          BindGroupEntry {
                            binding: 0,
                            resource: BindingResource::Buffer(BufferBinding {
                              buffer,
                              offset,
                              size: std::num::NonZeroU64::new(u64::from(count) * 8),
                            }),
                          },
                          BindGroupEntry {
                            binding: 1,
                            resource: params.as_entire_binding(),
                          },
                        ],
                      });
                      let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor::default());
                      pass.set_pipeline(pipeline);
                      pass.set_bind_group(0, &group, &[]);
                      pass.dispatch_workgroups(count.div_ceil(64), 1, 1);
                    }
                  }
                  name => bail!("Unsupported GPU command: {name}"),
                }
                continue;
              }
              PUSH_DEBUG_GROUP => {
                encoder.push_debug_group(&words.text()?);
                continue;
              }
              POP_DEBUG_GROUP => {
                encoder.pop_debug_group();
                continue;
              }
              INSERT_DEBUG_MARKER => {
                encoder.insert_debug_marker(&words.text()?);
                continue;
              }
              RENDER | COMPUTE => side
                .get(words.u32()? as usize)
                .context("Invalid GPU pass")?,
              op => bail!("Invalid GPU command {op}"),
            };
            if op == COMPUTE {
              let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
                label: d["label"].as_str(),
                timestamp_writes: match &d["timestampWrites"] {
                  Value::Null => None,
                  w => Some(ComputePassTimestampWrites {
                    query_set: resource!(self, id, &w["querySet"], QuerySet),
                    beginning_of_pass_write_index: decode(
                      &w["beginningOfPassWriteIndex"],
                      Value::Null,
                    )?,
                    end_of_pass_write_index: decode(&w["endOfPassWriteIndex"], Value::Null)?,
                  }),
                },
              });
              loop {
                match words.u32()? {
                  END => break,
                  SET_PIPELINE => {
                    pass.set_pipeline(resource!(self, id, words.u32()?, ComputePipeline))
                  }
                  SET_BIND_GROUP => {
                    let (index, group, offsets) = self.bind_group(id, &mut words, &mut touched)?;
                    pass.set_bind_group(index, group, &offsets);
                  }
                  DISPATCH => pass.dispatch_workgroups(words.u32()?, words.u32()?, words.u32()?),
                  DISPATCH_INDIRECT => pass.dispatch_workgroups_indirect(
                    resource!(self, id, words.u32()?, Buffer),
                    words.u64()?,
                  ),
                  PUSH_DEBUG_GROUP => pass.push_debug_group(&words.text()?),
                  POP_DEBUG_GROUP => pass.pop_debug_group(),
                  INSERT_DEBUG_MARKER => pass.insert_debug_marker(&words.text()?),
                  op => bail!("Invalid compute command {op}"),
                }
              }
              continue;
            }
            ensure!(
              list(&d["colorAttachments"]).len() <= device.limits().max_color_attachments as usize,
              "Too many color attachments"
            );
            let colors = list(&d["colorAttachments"])
              .iter()
              .map(|a| -> Result<_> {
                if a.is_null() {
                  return Ok(None);
                }
                for key in ["view", "resolveTarget"] {
                  touched.extend(
                    a[key]
                      .as_u64()
                      .and_then(|view| self.textures.get(&view))
                      .into_iter()
                      .flatten(),
                  );
                }
                Ok(Some(RenderPassColorAttachment {
                  view: resource!(self, id, &a["view"], View),
                  depth_slice: None,
                  resolve_target: if a["resolveTarget"].is_null() {
                    None
                  } else {
                    Some(resource!(self, id, &a["resolveTarget"], View))
                  },
                  ops: Operations {
                    load: match a["loadOp"].as_str() {
                      Some("clear") => LoadOp::Clear(color(&a["clearValue"])),
                      Some("load") => LoadOp::Load,
                      _ => bail!("Invalid color loadOp"),
                    },
                    store: decode(&a["storeOp"], Value::Null)?,
                  },
                }))
              })
              .collect::<Result<Vec<_>>>()?;
            let dsa = &d["depthStencilAttachment"];
            touched.extend(
              dsa["view"]
                .as_u64()
                .and_then(|view| self.textures.get(&view))
                .into_iter()
                .flatten(),
            );
            let depth_stencil_attachment = if dsa.is_null() {
              None
            } else {
              Some(RenderPassDepthStencilAttachment {
                view: resource!(self, id, &dsa["view"], View),
                depth_ops: if dsa["depthReadOnly"] == true || dsa["depthLoadOp"].is_null() {
                  None
                } else {
                  Some(Operations {
                    load: if dsa["depthLoadOp"] == "clear" {
                      LoadOp::Clear(decode(&dsa["depthClearValue"], json!(1))?)
                    } else {
                      LoadOp::Load
                    },
                    store: decode(&dsa["depthStoreOp"], Value::Null)?,
                  })
                },
                stencil_ops: if dsa["stencilReadOnly"] == true || dsa["stencilLoadOp"].is_null() {
                  None
                } else {
                  Some(Operations {
                    load: if dsa["stencilLoadOp"] == "clear" {
                      LoadOp::Clear(decode(&dsa["stencilClearValue"], json!(0))?)
                    } else {
                      LoadOp::Load
                    },
                    store: decode(&dsa["stencilStoreOp"], Value::Null)?,
                  })
                },
              })
            };
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
              label: d["label"].as_str(),
              color_attachments: &colors,
              depth_stencil_attachment,
              timestamp_writes: match &d["timestampWrites"] {
                Value::Null => None,
                w => Some(RenderPassTimestampWrites {
                  query_set: resource!(self, id, &w["querySet"], QuerySet),
                  beginning_of_pass_write_index: decode(
                    &w["beginningOfPassWriteIndex"],
                    Value::Null,
                  )?,
                  end_of_pass_write_index: decode(&w["endOfPassWriteIndex"], Value::Null)?,
                }),
              },
              occlusion_query_set: match &d["occlusionQuerySet"] {
                Value::Null => None,
                set => Some(resource!(self, id, set, QuerySet)),
              },
              multiview_mask: None,
            });
            loop {
              match words.u32()? {
                END => break,
                SET_PIPELINE => {
                  pass.set_pipeline(resource!(self, id, words.u32()?, RenderPipeline))
                }
                SET_BIND_GROUP => {
                  let (index, group, offsets) = self.bind_group(id, &mut words, &mut touched)?;
                  pass.set_bind_group(index, group, &offsets);
                }
                op if matches!(op & !RANGE, SET_VERTEX_BUFFER | SET_INDEX_BUFFER) => {
                  // The buffer, then the slot or the index format.
                  let (buffer, other) = (words.u32()?, words.u32()?);
                  let (offset, size) = match op & RANGE {
                    0 => (0, u64::MAX),
                    _ => (words.u64()?, words.u64()?),
                  };
                  let buffer = resource!(self, id, buffer, Buffer);
                  let end = match size {
                    u64::MAX => buffer.size(),
                    size => offset.checked_add(size).context("Buffer range overflow")?,
                  };
                  ensure!(offset < end && end <= buffer.size(), "Invalid buffer slice");
                  let slice = buffer.slice(offset..end);
                  match (op & !RANGE, other) {
                    (SET_VERTEX_BUFFER, slot) => pass.set_vertex_buffer(slot, slice),
                    (_, 1) => pass.set_index_buffer(slice, IndexFormat::Uint32),
                    _ => pass.set_index_buffer(slice, IndexFormat::Uint16),
                  }
                }
                op @ (DRAW | DRAW_INDEXED) => {
                  let (count, instances, first) = (words.u32()?, words.u32()?, words.u32()?);
                  let base = if op == DRAW_INDEXED {
                    words.u32()? as i32
                  } else {
                    0
                  };
                  let first_instance = words.u32()?;
                  let range = first..first.checked_add(count).context("Draw range overflow")?;
                  let instances = first_instance
                    ..first_instance
                      .checked_add(instances)
                      .context("Instance range overflow")?;
                  if op == DRAW_INDEXED {
                    pass.draw_indexed(range, base, instances);
                  } else {
                    pass.draw(range, instances);
                  }
                }
                DRAW_INDIRECT => {
                  pass.draw_indirect(resource!(self, id, words.u32()?, Buffer), words.u64()?)
                }
                DRAW_INDEXED_INDIRECT => pass
                  .draw_indexed_indirect(resource!(self, id, words.u32()?, Buffer), words.u64()?),
                SET_VIEWPORT => pass.set_viewport(
                  words.f32()?,
                  words.f32()?,
                  words.f32()?,
                  words.f32()?,
                  words.f32()?,
                  words.f32()?,
                ),
                SET_SCISSOR_RECT => {
                  pass.set_scissor_rect(words.u32()?, words.u32()?, words.u32()?, words.u32()?)
                }
                SET_STENCIL_REFERENCE => pass.set_stencil_reference(words.u32()?),
                SET_BLEND_CONSTANT => pass.set_blend_constant(Color {
                  r: words.f32()?.into(),
                  g: words.f32()?.into(),
                  b: words.f32()?.into(),
                  a: words.f32()?.into(),
                }),
                PUSH_DEBUG_GROUP => pass.push_debug_group(&words.text()?),
                POP_DEBUG_GROUP => pass.pop_debug_group(),
                INSERT_DEBUG_MARKER => pass.insert_debug_marker(&words.text()?),
                BEGIN_OCCLUSION_QUERY => pass.begin_occlusion_query(words.u32()?),
                END_OCCLUSION_QUERY => pass.end_occlusion_query(),
                op => bail!("Invalid render command {op}"),
              }
            }
          }
          buffers.push(encoder.finish());
        }
        queue.submit(buffers);
        for canvas in self
          .canvases
          .values_mut()
          .filter(|c| c.device == id && touched.contains(&c.texture))
        {
          canvas.dirty = true;
        }
        return Ok(Value::Null);
      }
      _ => bail!("Unsupported WebGPU operation: {op}"),
    };
    let textures = match op {
      "createView" => HashSet::from([number(&p[0])?]),
      "createBindGroup" => list(&p["entries"])
        .iter()
        .filter_map(|entry| {
          entry["resource"]
            .as_u64()
            .and_then(|id| self.textures.get(&id))
        })
        .flatten()
        .copied()
        .collect(),
      _ => HashSet::new(),
    };
    let key = self.insert(id, resource);
    if !textures.is_empty() {
      self.textures.insert(number(&key)?, textures);
    }
    Ok(key)
  }

  fn presented(&self) -> bool {
    self.canvases.values().any(|canvas| {
      canvas
        .readbacks
        .iter()
        .any(|(_, state, _)| state.load(Ordering::Acquire) >= READY)
    })
  }

  fn image(
    &mut self,
    node: usize,
    size: &mut [u32; 2],
    out: *mut c_void,
    alloc: Alloc,
  ) -> Result<Option<bool>> {
    let Some(canvas) = self.canvases.get_mut(&node) else {
      return Ok(None);
    };
    let (device, queue, poller) = self
      .devices
      .get(&canvas.device)
      .context("Canvas device is destroyed")?;
    let Some((_, Resource::Texture(texture))) = self.resources.get(&canvas.texture) else {
      return Ok(None);
    };
    let (width, height) = (texture.width(), texture.height());
    let pixel = texture.format().block_copy_size(None).unwrap_or(4);
    let stride =
      (width * pixel).div_ceil(COPY_BYTES_PER_ROW_ALIGNMENT) * COPY_BYTES_PER_ROW_ALIGNMENT;
    let mut fresh = false;
    // One read of the states: a readback that gets ready later stays for the next call.
    let states = canvas
      .readbacks
      .each_ref()
      .map(|(_, state, _)| state.load(Ordering::Acquire));
    let newest = (canvas.readbacks.iter().zip(states))
      .filter(|(_, status)| *status == READY)
      .map(|((_, _, frame), _)| *frame)
      .max();
    for ((buffer, state, frame), status) in canvas.readbacks.iter().zip(states) {
      if status < READY {
        continue;
      }
      let written = (newest == Some(*frame))
        .then(|| buffer.slice(..).get_mapped_range())
        .map(|view| -> Result<_> {
          let view = view?;
          let row = width as usize * 4;
          let length = row * height as usize;
          let target = alloc(out, length);
          let half = texture.format() == TextureFormat::Rgba16Float;
          for (index, source) in view
            .chunks(stride as usize)
            .take(height as usize)
            .enumerate()
          {
            if half {
              // Clamp each f16 channel to 0..1, as on a display without HDR, and write RGBA bytes.
              let target = unsafe { std::slice::from_raw_parts_mut(target.add(index * row), row) };
              for (byte, half) in target.iter_mut().zip(source.as_chunks::<2>().0) {
                let half = u16::from_le_bytes(*half);
                *byte = match half {
                  0x8000.. | ..0x0400 => 0,
                  0x3c00.. => 255,
                  _ => (f32::from_bits((u32::from(half) + 0x1_c000) << 13) * 255. + 0.5) as u8,
                };
              }
              continue;
            }
            unsafe {
              std::ptr::copy_nonoverlapping(source[..row].as_ptr(), target.add(index * row), row)
            };
          }
          let pixels = unsafe { std::slice::from_raw_parts_mut(target, length) };
          let rgba = texture.format() != TextureFormat::Bgra8Unorm;
          let alpha = if canvas.opaque { 0xff00_0000 } else { 0 };
          if rgba || canvas.opaque {
            for pixel in pixels.as_chunks_mut::<4>().0 {
              let value = u32::from_le_bytes(*pixel);
              let value = if rgba {
                value & 0xff00_ff00 | (value & 0xff) << 16 | (value >> 16) & 0xff
              } else {
                value
              };
              *pixel = (value | alpha).to_le_bytes();
            }
          }
          Ok(())
        });
      buffer.unmap();
      state.store(IDLE, Ordering::Release);
      if let Some(written) = written {
        written?;
        *size = [width, height];
        fresh = true;
      }
    }
    if canvas.dirty
      && let Some((buffer, state, frame)) = canvas
        .readbacks
        .iter_mut()
        .find(|(_, state, _)| state.load(Ordering::Acquire) == IDLE)
    {
      canvas.dirty = false;
      let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor::default());
      encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        TexelCopyBufferInfo {
          buffer,
          layout: TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(stride),
            rows_per_image: Some(height),
          },
        },
        texture.size(),
      );
      queue.submit([encoder.finish()]);
      canvas.frames += 1;
      *frame = canvas.frames;
      state.store(PENDING, Ordering::Release);
      poller.pending.fetch_add(1, Ordering::AcqRel);
      let (state, pending, wake) = (state.clone(), poller.pending.clone(), Waker::current());
      let done = self.done.clone();
      buffer.slice(..).map_async(MapMode::Read, move |result| {
        state.store(
          if result.is_ok() { READY } else { FAILED },
          Ordering::Release,
        );
        pending.fetch_sub(1, Ordering::AcqRel);
        *done.readbacks.0.lock().unwrap() += 1;
        done.readbacks.1.notify_all();
        wake.wake();
      });
      let _ = poller.signal.send(());
    }
    canvas.image |= fresh;
    Ok(canvas.image.then_some(fresh))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  extern "C" fn read(_: usize, _: *mut usize) -> *const u8 {
    std::ptr::null()
  }
  extern "C" fn write(_: *const u8, _: usize) -> usize {
    usize::MAX
  }
  extern "C" fn waker() -> *mut c_void {
    std::ptr::null_mut()
  }
  extern "C" fn wake(_: *mut c_void) {}

  // The state and an adapter, or None when this machine has no GPU adapter.
  fn adapter() -> Option<(Gpu, Value)> {
    HOST.get_or_init(|| Host {
      read,
      write,
      waker,
      wake,
      drop_waker: wake,
    });
    let mut gpu = Gpu::default();
    let adapter = gpu.call("adapter", &json!([{}])).unwrap();
    if adapter.is_null() {
      eprintln!("Skipped: no GPU adapter");
      return None;
    }
    Some((gpu, adapter["id"].clone()))
  }

  #[test]
  fn wrong_arguments_never_panic() {
    static PANICS: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let Some((mut gpu, adapter)) = adapter() else {
      return;
    };
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|info| {
      let thread = std::thread::current();
      (PANICS.lock().unwrap()).push(format!("{:?}: {info}", thread.name()));
    }));
    fn call(gpu: &mut Gpu, op: &str, args: Value) -> Option<Value> {
      let call = std::panic::AssertUnwindSafe(|| gpu.call(op, &args));
      match std::panic::catch_unwind(call) {
        Ok(result) => result.ok(),
        Err(_) => {
          PANICS.lock().unwrap().push(format!("{op} {args}"));
          None
        }
      }
    }
    extern "C" fn alloc(out: *mut c_void, length: usize) -> *mut u8 {
      let out = unsafe { &mut *out.cast::<Vec<u8>>() };
      out.resize(length, 0);
      out.as_mut_ptr()
    }
    let bad = [
      json!(null),
      json!(-1),
      json!(0),
      json!(3),
      json!(1.5),
      json!(u32::MAX),
      json!(u64::MAX),
      json!(1e300),
      json!("x"),
      json!([]),
      json!({}),
      json!([u64::MAX, u64::MAX, u64::MAX]),
      json!([u32::MAX, u32::MAX, u32::MAX]),
    ];
    // Each value with one of its parts, or itself, replaced by a wrong value.
    fn mutations(value: &Value, bad: &[Value], out: &mut Vec<Value>) {
      out.extend(bad.iter().cloned());
      let parts: Vec<(Value, Value)> = match value {
        Value::Array(items) => (items.iter().enumerate())
          .map(|(index, item)| (json!(index), item.clone()))
          .collect(),
        Value::Object(map) => (map.iter())
          .map(|(key, item)| (json!(key), item.clone()))
          .collect(),
        _ => return,
      };
      for (key, item) in parts {
        let mut inner = Vec::new();
        mutations(&item, bad, &mut inner);
        for replaced in inner {
          let mut copy = value.clone();
          match (&mut copy, &key) {
            (Value::Array(items), Value::Number(index)) => {
              items[index.as_u64().unwrap() as usize] = replaced
            }
            (Value::Object(map), Value::String(key)) => {
              map.insert(key.clone(), replaced);
            }
            _ => unreachable!(),
          }
          out.push(copy);
        }
      }
    }
    let wgsl = "@group(0) @binding(0) var<storage, read_write> data: array<u32>;
      @vertex fn vs(@location(0) p: vec2f) -> @builtin(position) vec4f { return vec4f(p, 0., 1.); }
      @fragment fn fs() -> @location(0) vec4f { return vec4f(1.); }
      @compute @workgroup_size(1) fn cs() { data[0] = 1u; }";
    let device = call(&mut gpu, "device", json!([adapter, {}])).unwrap()["id"].clone();
    let other = call(&mut gpu, "device", json!([adapter, {}])).unwrap()["id"].clone();
    let mut make = |op: &str, args: Value| call(&mut gpu, op, json!([device, args])).unwrap();
    let buffer = make("createBuffer", json!({"size": 256, "usage": 0x3ec}));
    let read = make("createBuffer", json!({"size": 256, "usage": 9}));
    let texture = make(
      "createTexture",
      json!({"size": [4, 4], "format": "rgba8unorm", "usage": 31}),
    );
    let view = make("createView", json!([texture, {}]));
    let sampler = make("createSampler", json!({}));
    let shader = make("createShaderModule", json!({"code": wgsl}));
    let layout = make(
      "createBindGroupLayout",
      json!({"entries": [{"binding": 0, "visibility": 4, "buffer": {"type": "storage"}}]}),
    );
    let group = make(
      "createBindGroup",
      json!({"layout": layout, "entries": [{"binding": 0, "resource": {"buffer": buffer, "offset": 0, "size": 16}}]}),
    );
    let pipelines = make(
      "createPipelineLayout",
      json!({"bindGroupLayouts": [layout]}),
    );
    let queries = make("createQuerySet", json!({"type": "occlusion", "count": 2}));
    let render = json!({"layout": "auto",
      "vertex": {"module": shader, "entryPoint": "vs", "buffers": [{"arrayStride": 8, "attributes": [{"format": "float32x2", "offset": 0, "shaderLocation": 0}]}]},
      "fragment": {"module": shader, "entryPoint": "fs", "targets": [{"format": "rgba8unorm", "blend": {"color": {}, "alpha": {}}, "writeMask": 15}]},
      "primitive": {"topology": "triangle-list", "cullMode": "back"},
      "depthStencil": {"format": "depth24plus", "depthWriteEnabled": true, "depthCompare": "less", "stencilFront": {}, "stencilBack": {}},
      "multisample": {"count": 1}});
    let compute = json!({"layout": pipelines, "compute": {"module": shader, "entryPoint": "cs"}});
    let pipeline = make("createRenderPipeline", render.clone());
    let worker = make("createComputePipeline", compute.clone());
    let copy = json!({"texture": texture, "mipLevel": 0, "origin": [0, 0, 0], "aspect": "all"});
    let to_buffer = json!({"buffer": buffer, "offset": 0, "bytesPerRow": 256, "rowsPerImage": 4});
    let [one, four] = [1f32.to_bits(), 4f32.to_bits()];
    let id = |value: &Value| value.as_u64().unwrap() as u32;
    #[rustfmt::skip]
    let words = vec![
      RENDER, 0,
      SET_PIPELINE, id(&pipeline),
      SET_BIND_GROUP, 0, id(&group), 1, 0,
      SET_VERTEX_BUFFER | RANGE, id(&buffer), 0, 0, 0, 16, 0,
      SET_VERTEX_BUFFER, id(&buffer), 1,
      SET_INDEX_BUFFER | RANGE, id(&buffer), 0, 0, 0, 8, 0,
      SET_INDEX_BUFFER, id(&buffer), 1,
      DRAW, 3, 1, 0, 0,
      DRAW_INDEXED, 3, 1, 0, 0, 0,
      DRAW_INDIRECT, id(&buffer), 0, 0,
      DRAW_INDEXED_INDIRECT, id(&buffer), 0, 0,
      SET_VIEWPORT, 0, 0, four, four, 0, one,
      SET_SCISSOR_RECT, 0, 0, 4, 4,
      SET_STENCIL_REFERENCE, 0,
      SET_BLEND_CONSTANT, 0, 0, 0, one,
      PUSH_DEBUG_GROUP, 1, 97, POP_DEBUG_GROUP, INSERT_DEBUG_MARKER, 1, 97,
      BEGIN_OCCLUSION_QUERY, 0, END_OCCLUSION_QUERY,
      END,
      COMPUTE, 1,
      SET_PIPELINE, id(&worker),
      SET_BIND_GROUP, 0, id(&group), 0,
      DISPATCH, 1, 1, 1,
      DISPATCH_INDIRECT, id(&buffer), 0, 0,
      PUSH_DEBUG_GROUP, 1, 97, POP_DEBUG_GROUP, INSERT_DEBUG_MARKER, 1, 97,
      END,
      COMMAND, 2, COMMAND, 3, COMMAND, 4, COMMAND, 5, COMMAND, 6, COMMAND, 7,
      PUSH_DEBUG_GROUP, 1, 97, POP_DEBUG_GROUP, INSERT_DEBUG_MARKER, 1, 97,
    ];
    let side = json!([
      {"colorAttachments": [{"view": view, "loadOp": "clear", "storeOp": "store", "clearValue": [0, 0, 0, 1]}], "occlusionQuerySet": queries},
      {},
      ["copyBufferToBuffer", buffer, 0, read, 0, 16],
      ["copyTextureToTexture", copy, copy, [1, 1, 1]],
      ["copyTextureToBuffer", copy, to_buffer, [4, 4, 1]],
      ["copyBufferToTexture", to_buffer, copy, [4, 4, 1]],
      ["clearBuffer", buffer, 0, 16],
      ["resolveQuerySet", queries, 0, 2, buffer, 0]
    ]);
    let commands = json!([side, words]);
    let ops = [
      (
        "createBuffer",
        json!({"size": 16, "usage": 9, "mappedAtCreation": true}),
      ),
      (
        "createTexture",
        json!({"size": [4, 4, 1], "format": "rgba8unorm", "usage": 23, "mipLevelCount": 1, "sampleCount": 1, "dimension": "2d", "viewFormats": []}),
      ),
      (
        "createView",
        json!([texture, {"format": "rgba8unorm", "dimension": "2d", "baseMipLevel": 0, "mipLevelCount": 1, "baseArrayLayer": 0, "arrayLayerCount": 1}]),
      ),
      (
        "createSampler",
        json!({"addressModeU": "repeat", "magFilter": "linear", "lodMinClamp": 0, "lodMaxClamp": 32, "maxAnisotropy": 1, "compare": null}),
      ),
      ("createShaderModule", json!({"code": wgsl})),
      ("getCompilationInfo", shader.clone()),
      (
        "createBindGroupLayout",
        json!({"entries": [
          {"binding": 0, "visibility": 4, "buffer": {"type": "storage", "hasDynamicOffset": false, "minBindingSize": 4}},
          {"binding": 1, "visibility": 2, "texture": {"sampleType": "float", "viewDimension": "2d", "multisampled": false}},
          {"binding": 2, "visibility": 2, "sampler": {"type": "filtering"}},
          {"binding": 3, "visibility": 4, "storageTexture": {"format": "rgba8unorm", "access": "write-only", "viewDimension": "2d"}},
          {"binding": 4, "visibility": 2, "externalTexture": {}}
        ]}),
      ),
      (
        "createPipelineLayout",
        json!({"bindGroupLayouts": [layout, null, layout, layout, layout, layout, layout, layout, layout]}),
      ),
      (
        "createBindGroup",
        json!({"layout": layout, "entries": [{"binding": 0, "resource": {"buffer": buffer, "offset": 0, "size": 16}}, {"binding": 1, "resource": view}, {"binding": 2, "resource": sampler}]}),
      ),
      ("createRenderPipeline", render),
      ("createComputePipeline", compute),
      ("getBindGroupLayout", json!([pipeline, 0])),
      ("writeBuffer", json!([buffer, 0, [1, 2, 3, 4]])),
      (
        "writeTexture",
        json!([copy, vec![0; 64], {"offset": 0, "bytesPerRow": 16, "rowsPerImage": 4}, [4, 4, 1]]),
      ),
      ("mapBuffer", json!([read, 1, 0, 16])),
      ("unmapBuffer", json!([read, [[0, [0, 0, 0, 0]]]])),
      (
        "canvasTexture",
        json!({"canvas": 1, "width": 4, "height": 4, "format": "rgba8unorm", "usage": 16, "alphaMode": "opaque"}),
      ),
      (
        "canvasTexture",
        json!({"canvas": 2, "width": 4, "height": 4, "format": "rgba16float", "usage": 16, "alphaMode": "premultiplied"}),
      ),
      ("createQuerySet", json!({"type": "occlusion", "count": 2})),
      ("createExternalTexture", texture.clone()),
      ("submit", json!([commands])),
      // Above the limits.
      (
        "createRenderPipeline",
        json!({"vertex": {"module": shader, "entryPoint": "vs", "buffers": vec![Value::Null; 17]}, "fragment": {"module": shader, "entryPoint": "fs", "targets": vec![Value::Null; 9]}}),
      ),
      (
        "submit",
        json!([[[{"colorAttachments": vec![Value::Null; 9]}], [RENDER, 0, END]]]),
      ),
      ("workDone", Value::Null),
    ];
    let run = |gpu: &mut Gpu| {
      for (op, args) in &ops {
        let mut variants = vec![args.clone()];
        mutations(args, &bad, &mut variants);
        for mut variant in variants {
          // The words of a command stream go as bytes.
          if *op == "submit" {
            for commands in variant.as_array_mut().into_iter().flatten() {
              if let Some(words) = commands.get_mut(1).and_then(Value::as_array_mut) {
                *words = (words.iter())
                  .flat_map(
                    |word| match word.as_u64().and_then(|word| u32::try_from(word).ok()) {
                      Some(word) => word.to_le_bytes().map(|byte| json!(byte)).to_vec(),
                      None => vec![word.clone()],
                    },
                  )
                  .collect();
              }
            }
          }
          for target in [&device, &other] {
            call(gpu, op, json!([target, variant]));
          }
          // Keep the buffers usable for the next calls.
          call(gpu, "unmapBuffer", json!([device, [read, []]]));
        }
        for args in [json!(null), json!([]), json!([device]), json!("x")] {
          call(gpu, op, args);
        }
        let (mut size, mut out) = ([0; 2], Vec::<u8>::new());
        let image = std::panic::AssertUnwindSafe(|| {
          let _ = gpu.image(1, &mut size, (&raw mut out).cast(), alloc);
        });
        if std::panic::catch_unwind(image).is_err() {
          PANICS.lock().unwrap().push(format!("image after {op}"));
        }
      }
    };
    run(&mut gpu);
    // Destroyed objects, then a lost device.
    call(&mut gpu, "destroyBuffer", json!([device, read]));
    call(&mut gpu, "destroyTexture", json!([device, texture]));
    run(&mut gpu);
    gpu.devices[&device.as_u64().unwrap()].0.destroy();
    run(&mut gpu);
    std::panic::set_hook(hook);
    let panics = PANICS.lock().unwrap();
    assert!(
      panics.is_empty(),
      "{} panics:\n{}",
      panics.len(),
      panics.join("\n")
    );
  }

  #[test]
  fn submits_only_dirty_used_canvases() {
    let Some((mut gpu, adapter)) = adapter() else {
      return;
    };
    let device = gpu.call("device", &json!([adapter, {}])).unwrap()["id"].clone();
    let texture = gpu
      .call(
        "canvasTexture",
        &json!([device,{"canvas":1,"width":4,"height":4,"format":"rgba8unorm","usage":16}]),
      )
      .unwrap();
    gpu
      .call(
        "canvasTexture",
        &json!([device,{"canvas":2,"width":4,"height":4,"format":"rgba8unorm","usage":16}]),
      )
      .unwrap();
    for canvas in gpu.canvases.values_mut() {
      canvas.dirty = false;
    }
    gpu
      .call(
        "submit",
        &json!([device, [[[{}], [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]]]]),
      )
      .unwrap();
    assert!(gpu.canvases.values().all(|canvas| !canvas.dirty));
    let view = gpu
      .call("createView", &json!([device, [texture, {}]]))
      .unwrap();
    let pass = json!({"colorAttachments":[{"view":view,"loadOp":"clear","storeOp":"store","clearValue":[1,0,0,1]}]});
    gpu
      .call(
        "submit",
        &json!([device, [[[pass], [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]]]]),
      )
      .unwrap();
    assert!(gpu.canvases[&1].dirty);
    assert!(!gpu.canvases[&2].dirty);
    gpu.call("destroyDevice", &json!([device, null])).unwrap();
  }

  #[test]
  fn timestamp_ticks_turn_into_nanoseconds() {
    let Some((mut gpu, adapter)) = adapter() else {
      return;
    };
    let device = gpu.call("device", &json!([adapter, {}])).unwrap();
    let (device, queue, _) = gpu.devices[&device["id"].as_u64().unwrap()].clone();
    let ticks = [
      0,
      5,
      u64::from(u32::MAX),
      1_000_000_000_123,
      0x0000_ABCD_1234_5678,
    ];
    let scale = (41.666_668_f32 * 65536.).round() as u32;
    use util::DeviceExt as _;
    let init = |contents: &[u8], usage| {
      let label = None;
      device.create_buffer_init(&util::BufferInitDescriptor {
        label,
        contents,
        usage,
      })
    };
    let times = init(
      &ticks.map(u64::to_le_bytes).concat(),
      BufferUsages::STORAGE | BufferUsages::COPY_SRC,
    );
    let params = init(
      &[5u32, scale].map(u32::to_le_bytes).concat(),
      BufferUsages::UNIFORM,
    );
    let read = device.create_buffer(&BufferDescriptor {
      label: None,
      size: 40,
      usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
      mapped_at_creation: false,
    });
    let module = device.create_shader_module(ShaderModuleDescriptor {
      label: None,
      source: ShaderSource::Wgsl(TICKS_TO_NS.into()),
    });
    let pipeline = device.create_compute_pipeline(&ComputePipelineDescriptor {
      label: None,
      layout: None,
      module: &module,
      entry_point: None,
      compilation_options: Default::default(),
      cache: None,
    });
    let group = device.create_bind_group(&BindGroupDescriptor {
      label: None,
      layout: &pipeline.get_bind_group_layout(0),
      entries: &[
        BindGroupEntry {
          binding: 0,
          resource: times.as_entire_binding(),
        },
        BindGroupEntry {
          binding: 1,
          resource: params.as_entire_binding(),
        },
      ],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
      let mut pass = encoder.begin_compute_pass(&Default::default());
      pass.set_pipeline(&pipeline);
      pass.set_bind_group(0, &group, &[]);
      pass.dispatch_workgroups(1, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&times, 0, &read, 0, 40);
    queue.submit([encoder.finish()]);
    read.slice(..).map_async(MapMode::Read, |_| {});
    device.poll(PollType::wait_indefinitely()).unwrap();
    let view = read.slice(..).get_mapped_range().unwrap();
    let got: Vec<u64> = (view.as_chunks::<8>().0.iter())
      .map(|bytes| u64::from_le_bytes(*bytes))
      .collect();
    let want: Vec<u64> = (ticks.iter())
      .map(|&tick| ((u128::from(tick) * u128::from(scale)) >> 16) as u64)
      .collect();
    assert_eq!(got, want);
  }

  #[test]
  fn a_lost_device_sends_its_lost_token() {
    let Some((mut gpu, adapter)) = adapter() else {
      return;
    };
    let device = gpu.call("device", &json!([adapter, {}])).unwrap();
    let wgpu = gpu.devices[&device["id"].as_u64().unwrap()].0.clone();
    wgpu.destroy();
    let _ = wgpu.poll(PollType::Poll);
    let results = gpu.call("poll", &json!([])).unwrap();
    assert!(
      list(&results)
        .iter()
        .any(|result| result[0] == device["lost"])
    );
  }

  #[test]
  fn each_device_counts_its_own_pending_work() {
    let Some((mut gpu, adapter)) = adapter() else {
      return;
    };
    let [first, second] = [(); 2].map(|_| {
      gpu.call("device", &json!([adapter, {}])).unwrap()["id"]
        .as_u64()
        .unwrap()
    });
    let done = gpu.done.start(1, &gpu.devices[&first].2);
    let pending = |device| gpu.devices[&device].2.pending.load(Ordering::Acquire);
    assert_eq!([pending(first), pending(second)], [1, 0]);
    done(true);
    assert_eq!(pending(first), 0);
    for device in [first, second] {
      gpu.call("destroyDevice", &json!([device, null])).unwrap();
    }
  }
}
