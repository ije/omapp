use super::{
  Helper, LightJs, Ptr,
  value::{self, Data, Kept, NULL},
};
use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use lightjs::{self as ljs, ljs_value};
use serde_json::{Value, json};
use std::cell::RefCell;

// Only read and snapshot can export borrowed bytes by copying them. A slice expires on call return or another
// read of that argument.
thread_local! { static FRAMES: RefCell<Vec<Vec<Bytes>>> = const { RefCell::new(Vec::new()) }; }

// Memory that `take` moved out of a buffer or shared from it, until the next operation sends it away.
thread_local! { static HELD: RefCell<std::collections::HashMap<u64, Bytes>> = RefCell::default(); }
// The shared objects on their way to another thread, by the address of the byte that stands for each.
static TAKEN: std::sync::Mutex<Vec<(usize, usize)>> = std::sync::Mutex::new(Vec::new());
static TAKEN_COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

struct Taken {
  // The shared object behind the bytes, or null for memory of an ArrayBuffer.
  shared: usize,
  bytes: Vec<u8>,
}

impl AsRef<[u8]> for Taken {
  fn as_ref(&self) -> &[u8] {
    &self.bytes
  }
}

impl Drop for Taken {
  fn drop(&mut self) {
    if self.shared == 0 {
      return;
    }
    let mut taken = TAKEN
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
    let data = self.bytes.as_ptr() as usize;
    if let Some(index) = taken.iter().position(|&(other, _)| other == data) {
      taken.swap_remove(index);
      TAKEN_COUNT.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
    drop(taken);
    unsafe { lightjs::ljs_unshare(self.shared as *mut lightjs::ljs_shared) };
  }
}

// Copies the memory of an ArrayBuffer, which the caller detaches, or shares a SharedArrayBuffer, a shared
// WebAssembly.Memory or a WebAssembly.Module. Returns the ID that the next operation passes to `held`.
pub(crate) fn take(api: &LightJs, ctx: Ptr, buffer: Ptr) -> Option<u64> {
  static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
  let shared = api.share(buffer) as usize;
  let bytes = match shared {
    0 => api.view(ctx, buffer)?.to_vec(),
    // One byte with an address of its own stands for the object.
    _ => vec![0],
  };
  let taken = Taken { shared, bytes };
  if shared != 0 {
    TAKEN
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner)
      .push((taken.bytes.as_ptr() as usize, shared));
    TAKEN_COUNT.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
  }
  let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
  HELD.with_borrow_mut(|held| held.insert(id, Bytes::from_owner(taken)));
  Some(id)
}

pub(crate) fn held(id: u64) -> Option<Bytes> {
  HELD.with_borrow_mut(|held| held.remove(&id))
}

// The shared object that these bytes of `take` stand for.
fn shared(bytes: &Bytes) -> Option<*mut lightjs::ljs_shared> {
  if TAKEN_COUNT.load(std::sync::atomic::Ordering::Acquire) == 0 {
    return None;
  }
  let address = bytes.as_ptr() as usize;
  TAKEN
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
    .iter()
    .find(|&&(data, _)| data == address)
    .map(|&(_, shared)| shared as *mut lightjs::ljs_shared)
}

#[derive(Clone, Default)]
pub struct Payload {
  pub value: Value,
  pub buffers: Vec<Bytes>,
}

impl From<Value> for Payload {
  fn from(value: Value) -> Self {
    Self {
      value,
      buffers: Vec::new(),
    }
  }
}

impl Payload {
  pub fn capture(buffers: Vec<Bytes>, action: impl FnOnce() -> Value) -> Self {
    struct Frame;
    impl Drop for Frame {
      fn drop(&mut self) {
        FRAMES.with(|frames| {
          frames.borrow_mut().pop();
        });
      }
    }
    FRAMES.with(|frames| frames.borrow_mut().push(buffers));
    let frame = Frame;
    let value = action();
    let buffers =
      FRAMES.with(|frames| std::mem::take(frames.borrow_mut().last_mut().expect("Binary frame")));
    drop(frame);
    Self { value, buffers }
  }

  pub fn snapshot(value: Value) -> Self {
    Self {
      value,
      buffers: FRAMES.with(|frames| {
        frames
          .borrow_mut()
          .last_mut()
          .map(|frame| frame.iter_mut().map(own).collect())
          .unwrap_or_default()
      }),
    }
  }

  pub fn with_bytes(mut value: Value, key: &str, bytes: impl Into<Bytes>) -> Self {
    value[key] = json!({"$omappBytes":0});
    Self {
      value,
      buffers: vec![bytes.into()],
    }
  }

  pub fn into_value(mut self) -> Value {
    let offset = FRAMES.with(|frames| {
      let mut frames = frames.borrow_mut();
      frames.last_mut().map(|frame| {
        let offset = frame.len();
        frame.append(&mut self.buffers);
        offset
      })
    });
    let mut pending = vec![&mut self.value];
    while let Some(value) = pending.pop() {
      if let Some(index) = value.get("$omappBytes").and_then(Value::as_u64) {
        *value = if let Some(offset) = offset {
          json!({"$omappBytes": index + offset as u64})
        } else {
          Value::String(
            STANDARD.encode(
              self
                .buffers
                .get(index as usize)
                .map(Bytes::as_ref)
                .unwrap_or_default(),
            ),
          )
        };
      } else {
        match value {
          Value::Array(values) => pending.extend(values),
          Value::Object(values) => pending.extend(values.values_mut()),
          _ => {}
        }
      }
    }
    self.value
  }
}

fn own(bytes: &mut Bytes) -> Bytes {
  if bytes.is_unique() {
    std::mem::take(bytes)
  } else if shared(bytes).is_some() {
    // The address stands for the shared object.
    bytes.clone()
  } else {
    Bytes::copy_from_slice(bytes)
  }
}

pub(crate) fn read(value: &Value) -> Option<Result<Bytes>> {
  let index = value.get("$omappBytes")?.as_u64()?;
  Some(FRAMES.with(|frames| {
    Ok(own(
      frames
        .borrow_mut()
        .last_mut()
        .and_then(|frame| frame.get_mut(index as usize))
        .context("Invalid binary argument")?,
    ))
  }))
}

pub(crate) fn slice(value: &Value) -> Option<Result<&[u8]>> {
  let index = value.get("$omappBytes")?.as_u64()?;
  Some(
    get(index as usize)
      .map(|(pointer, length)| unsafe { std::slice::from_raw_parts(pointer, length) })
      .context("Invalid binary argument"),
  )
}

// The pointer stays valid only until the current call returns.
pub(crate) fn get(index: usize) -> Option<(*const u8, usize)> {
  FRAMES.with(|frames| {
    let frames = frames.borrow();
    let bytes = frames.last()?.get(index)?;
    Some((bytes.as_ptr(), bytes.len()))
  })
}

pub(crate) fn write(bytes: impl Into<Bytes>) -> Value {
  let bytes = bytes.into();
  FRAMES.with(|frames| match frames.borrow_mut().last_mut() {
    Some(frame) => {
      frame.push(bytes);
      json!({"$omappBytes": frame.len() - 1})
    }
    None => Value::String(STANDARD.encode(bytes)),
  })
}

// The slice has an unbounded lifetime, but stays valid only while the value lives and no JavaScript runs.
pub(crate) fn view<'a>(api: &LightJs, ctx: Ptr, value: Ptr) -> Result<&'a [u8]> {
  let bytes = api.bytes(ctx, value).context("Expected typed bytes")?;
  ensure!(bytes.len() <= 1 << 31, "Binary arguments are too large");
  Ok(bytes)
}

// The bytes of an array of buffers. They are valid until a script runs, so callers that keep them must copy them.
pub(crate) fn input(api: &LightJs, ctx: Ptr, values: Ptr) -> Result<Vec<Bytes>> {
  let items = api.items(ctx, values).context("Invalid binary arguments")?;
  let mut total = 0usize;
  items
    .into_iter()
    .map(|value| {
      // The bridge puts long strings next to its buffers.
      let bytes = match api.kind(ctx, value) {
        4 => Bytes::from(api.text(ctx, value)),
        _ => Bytes::from_static(view(api, ctx, value)?),
      };
      total += bytes.len();
      ensure!(total <= 1 << 31, "Binary arguments are too large");
      Ok(bytes)
    })
    .collect()
}

unsafe extern "C" fn release(_pointer: Ptr, owner: Ptr) {
  drop(unsafe { Box::from_raw(owner.cast::<Vec<u8>>()) });
}

// A call result that is JSON text already. The engine parses it as it is, so a large message is not parsed and
// serialized again here. The text has the `$omappBytes` markers of its buffers.
pub(crate) fn raw(json: String) -> Value {
  json!({"$omappRaw": json})
}

fn marker(value: &Value) -> Option<u64> {
  value.get("$omappBytes").and_then(Value::as_u64)
}

// A value for JavaScript. A `$omappBytes` marker, or an array of them, becomes its buffers. Strings become
// JavaScript strings with one copy, so the text of a message is not escaped.
fn argument(api: &LightJs, ctx: Ptr, value: Value, buffers: &mut [Bytes]) -> Ptr {
  let mut bytes = |index: u64| {
    let bytes = buffers.get_mut(index as usize).map(std::mem::take);
    buffer(api, ctx, bytes.unwrap_or_default())
  };
  match value {
    Value::Array(items) if items.iter().all(|item| marker(item).is_some()) => {
      let items: Vec<Ptr> = items.iter().filter_map(marker).map(bytes).collect();
      api.array(ctx, items)
    }
    value => match marker(&value) {
      Some(index) => bytes(index),
      None => result(api, ctx, value.into()),
    },
  }
}

// Whether `ready` can take the value: short arrays without objects. The engine makes longer ones faster from JSON.
fn is_plain(value: &Value, depth: usize) -> bool {
  match value {
    Value::Array(items) => {
      depth < 4 && items.len() <= 32 && items.iter().all(|item| is_plain(item, depth + 1))
    }
    value => !value.is_object(),
  }
}

// The value as the engine takes it. `kept` gets the items and texts that it points to.
fn ready(value: Value, kept: &mut Vec<Kept>) -> ljs_value {
  let (kind, number) = match value {
    Value::Null => (ljs::NULL, 0.),
    Value::Bool(value) => (ljs::BOOLEAN, f64::from(value)),
    Value::Number(value) => (ljs::NUMBER, value.as_f64().unwrap_or(f64::NAN)),
    Value::String(text) => {
      let value = ljs_value {
        data: text.as_ptr().cast(),
        length: text.len(),
        ..ljs_value::new(ljs::STRING)
      };
      kept.push(Kept::Text(text));
      return value;
    }
    Value::Array(items) => {
      let items: Vec<_> = items.into_iter().map(|item| ready(item, kept)).collect();
      let value = ljs_value {
        data: items.as_ptr().cast(),
        length: items.len(),
        ..ljs_value::new(ljs::ARRAY)
      };
      kept.push(Kept::Items(items));
      return value;
    }
    Value::Object(_) => unreachable!("`is_plain` takes no objects"),
  };
  ljs_value {
    number,
    ..ljs_value::new(kind)
  }
}

// An `ArrayBuffer`, or the shared object that the bytes stand for.
fn buffer_object(api: &LightJs, ctx: Ptr, bytes: Bytes) -> Ptr {
  if let Some(shared) = shared(&bytes) {
    // The realm takes the object now, while the bytes keep it alive.
    return api.shared(ctx, shared);
  }
  let bytes = Box::new(Vec::from(bytes));
  let (data, size) = (bytes.as_ptr().cast_mut().cast(), bytes.len());
  api.external_buffer(ctx, data, size, release, Box::into_raw(bytes).cast())
}

pub(crate) fn buffer(api: &LightJs, ctx: Ptr, bytes: Bytes) -> Ptr {
  // Small results are copied into the heap. External buffers cost more and escape GC accounting.
  if shared(&bytes).is_none() && bytes.len() <= 16384 {
    return api.add(ctx, Data::Bytes(bytes.into()));
  }
  api.uint8_array(ctx, buffer_object(api, ctx, bytes))
}

pub(crate) fn result(api: &LightJs, ctx: Ptr, payload: Payload) -> Ptr {
  let Payload { value, mut buffers } = payload;
  match value {
    Value::Null => NULL,
    Value::Bool(value) => value::boolean(value),
    Value::Number(value) => value::number(value.as_f64().unwrap_or(f64::NAN)),
    Value::String(text) => api.add(ctx, Data::Text(text)),
    value @ Value::Array(_) if is_plain(&value, 0) => {
      let mut kept = Vec::new();
      let array = ready(value, &mut kept);
      api.add(ctx, Data::Ready(array, kept))
    }
    Value::Array(values)
      if values.len() <= 32
        && values.iter().all(|value| match value {
          Value::Array(items) => items.iter().all(|item| marker(item).is_some()),
          value => !value.is_object() || marker(value).is_some(),
        }) =>
    {
      let items: Vec<Ptr> = values
        .into_iter()
        .map(|value| argument(api, ctx, value, &mut buffers))
        .collect();
      api.array(ctx, items)
    }
    value => {
      if let Some(bytes) = marker(&value).and_then(|index| buffers.get_mut(index as usize)) {
        return buffer(api, ctx, std::mem::take(bytes));
      }
      // See `raw`.
      let text = match value {
        Value::Object(mut raw) if raw.contains_key("$omappRaw") => match raw.remove("$omappRaw") {
          Some(Value::String(text)) => text,
          _ => return NULL,
        },
        value => value.to_string(),
      };
      if buffers.is_empty() {
        return api.add(ctx, Data::Json(text));
      }
      let buffers: Vec<Ptr> = buffers
        .into_iter()
        .map(|bytes| buffer_object(api, ctx, bytes))
        .collect();
      let (text, buffers) = (api.add(ctx, Data::Text(text)), api.array(ctx, buffers));
      (api.helper(ctx, Helper::Payload, &[text, buffers])).unwrap_or(NULL)
    }
  }
}

// Calls `receiver`, a function of a context, with the items of a payload as its arguments.
pub(crate) fn bridge(api: &LightJs, ctx: Ptr, receiver: Ptr, payload: Payload) -> Result<Ptr> {
  let Payload { value, mut buffers } = payload;
  let args: Vec<Ptr> = match value {
    Value::Array(items) => items
      .into_iter()
      .map(|item| argument(api, ctx, item, &mut buffers))
      .collect(),
    value => vec![result(api, ctx, Payload { value, buffers })],
  };
  api
    .timed(|| api.invoke(ctx, receiver, &args))
    .map_err(|error| anyhow::anyhow!("{}", api.text(ctx, error)))
}

// Delivers a bridge message and reads the answer: null, a boolean, or [mode, text, buffers].
pub(crate) fn receive(api: &LightJs, ctx: Ptr, receiver: Ptr, payload: Payload) -> Result<Payload> {
  let answer = bridge(api, ctx, receiver, payload)?;
  match api.kind(ctx, answer) {
    2 => return Ok(Value::Bool(api.to_bool(ctx, answer)).into()),
    5 => {}
    _ => return Ok(Value::Null.into()),
  }
  let text = |index| {
    let value = api.item(ctx, answer, index);
    match api.kind(ctx, value) {
      4 => Value::String(api.text(ctx, value)),
      _ => Value::Null,
    }
  };
  let list = api.item(ctx, answer, 2);
  let buffers: Vec<Bytes> = match api.kind(ctx, list) {
    5 => input(api, ctx, list)?
      .iter()
      .map(|bytes| Bytes::copy_from_slice(bytes))
      .collect(),
    _ => Vec::new(),
  };
  let markers = (0..buffers.len()).map(|index| json!({"$omappBytes": index}));
  Ok(Payload {
    value: json!([text(0), text(1), markers.collect::<Vec<_>>()]),
    buffers,
  })
}
