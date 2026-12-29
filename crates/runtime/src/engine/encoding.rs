use super::{
  Callback, LightJs, Ptr,
  value::{self, Data, UNDEFINED},
};
use anyhow::{Context, Result, bail, ensure};
use std::{borrow::Cow, rc::Rc};

impl LightJs {
  // The text of a string value as the engine has it: WTF-8 with NUL as C0 80. It is valid until a script runs.
  pub(crate) fn wtf_text<'a>(&self, value: Ptr) -> Option<&'a [u8]> {
    let slot = value::slot(value)?;
    let text: *const [u8] = match &*slot.data.borrow() {
      Data::Borrowed(text, length, _) => std::ptr::slice_from_raw_parts(*text, *length),
      Data::Wtf(text) => text.as_slice(),
      Data::Text(text) => text.as_bytes(),
      _ => return None,
    };
    Some(unsafe { &*text })
  }

  // The same as UTF-8, with U+FFFD for lone surrogates.
  pub(crate) fn utf8_text<'a>(&self, value: Ptr) -> Option<Cow<'a, str>> {
    let text = self.wtf_text(value)?;
    let known = matches!(
      *value::slot(value)?.data.borrow(),
      Data::Text(_) | Data::Borrowed(_, _, true)
    );
    Some(match known {
      true => Cow::Borrowed(unsafe { std::str::from_utf8_unchecked(text) }),
      false => value::utf8(text),
    })
  }

  // The memory of a buffer or a view, valid until a script runs. For bytes that are only read: two arguments can be
  // the same buffer, and two `&mut` to it are not allowed.
  pub(crate) fn view<'a>(&self, ctx: Ptr, value: Ptr) -> Option<&'a [u8]> {
    self.memory(ctx, value).map(|(bytes, length)| match length {
      0 => &[][..],
      _ => unsafe { std::slice::from_raw_parts(bytes, length) },
    })
  }

  pub(crate) fn bytes<'a>(&self, ctx: Ptr, value: Ptr) -> Option<&'a mut [u8]> {
    self.memory(ctx, value).map(|(bytes, length)| match length {
      0 => &mut [][..],
      _ => unsafe { std::slice::from_raw_parts_mut(bytes, length) },
    })
  }

  pub(crate) fn memory(&self, ctx: Ptr, value: Ptr) -> Option<(*mut u8, usize)> {
    let slot = value::slot(value)?;
    match &mut *slot.data.borrow_mut() {
      Data::View(view) => return Some((view.data.cast_mut().cast(), view.length)),
      Data::Bytes(bytes) => return Some((bytes.as_mut_ptr(), bytes.len())),
      Data::External(bytes, length, ..) => return Some((bytes.cast(), *length)),
      Data::Held { .. } => {}
      _ => return None,
    }
    let open = self.plain(ctx, value);
    match &*value::slot(open)?.data.borrow() {
      Data::View(view) => Some((view.data.cast_mut().cast(), view.length)),
      _ => None,
    }
  }

  fn latin1(&self, ctx: Ptr, text: &[u8]) -> Ptr {
    self.add(
      ctx,
      Data::Text(text.iter().map(|&byte| byte as char).collect()),
    )
  }

  pub(crate) fn utf16(&self, ctx: Ptr, units: &[u16]) -> Ptr {
    self.add(
      ctx,
      match String::from_utf16(units) {
        Ok(text) => Data::Text(text),
        Err(_) => Data::Wtf(value::wtf(units)),
      },
    )
  }
}

// Writes the characters of a text that fit, as UTF-8. Gives the UTF-16 units read and the bytes written.
fn encode_text(text: &str, out: &mut [u8]) -> (usize, usize) {
  let end = text.floor_char_boundary(out.len());
  out[..end].copy_from_slice(&text.as_bytes()[..end]);
  let read = text[..end].chars().map(char::len_utf16).sum();
  (read, end)
}

fn incomplete(bytes: &[u8]) -> usize {
  for back in 1..=bytes.len().min(3) {
    let start = bytes.len() - back;
    if bytes[start] & 0xC0 != 0x80 {
      return match std::str::from_utf8(&bytes[start..]) {
        Err(error) if error.valid_up_to() == 0 && error.error_len().is_none() => back,
        _ => 0,
      };
    }
  }
  0
}

const CP1252: [u16; 32] = [
  0x20AC, 0x81, 0x201A, 0x192, 0x201E, 0x2026, 0x2020, 0x2021, 0x2C6, 0x2030, 0x160, 0x2039, 0x152,
  0x8D, 0x17D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x2DC, 0x2122,
  0x161, 0x203A, 0x153, 0x9D, 0x17E, 0x178,
];

const INVALID: &str = "The encoded data was not valid";

pub(crate) fn arg(args: &[Ptr], index: usize) -> Ptr {
  args.get(index).copied().unwrap_or(UNDEFINED)
}

fn number(api: &LightJs, ctx: Ptr, value: Ptr) -> f64 {
  api.to_f64(ctx, value)
}

// Start and end that callers already checked. They are clamped here only to keep the slice in bounds.
fn range(api: &LightJs, ctx: Ptr, start: Ptr, end: Ptr, length: usize) -> std::ops::Range<usize> {
  let end = (number(api, ctx, end) as usize).min(length);
  (number(api, ctx, start) as usize).min(end)..end
}

fn encode(api: &Rc<LightJs>, ctx: Ptr, args: &[Ptr]) -> Result<Ptr> {
  let input = arg(args, 0);
  let text = api.wtf_text(input).context("Expected a string")?;
  let bytes = match number(api, ctx, arg(args, 1)) as u32 {
    0 => api.utf8_text(input).unwrap().into_owned().into_bytes(),
    1 if text.is_ascii() => text.to_vec(),
    1 => value::units(text).map(|unit| unit as u8).collect(),
    _ => value::units(text).flat_map(u16::to_le_bytes).collect(),
  };
  Ok(api.add(ctx, Data::Bytes(bytes)))
}

fn encode_into(api: &Rc<LightJs>, ctx: Ptr, args: &[Ptr]) -> Result<Ptr> {
  let text = api.utf8_text(arg(args, 0)).context("Expected a string")?;
  let mut out = api
    .bytes(ctx, arg(args, 1))
    .context("Expected a Uint8Array")?;
  if args.len() > 2 {
    let range = range(api, ctx, arg(args, 2), arg(args, 3), out.len());
    out = &mut out[range];
  }
  let (read, written) = encode_text(&text, out);
  Ok(api.array(
    ctx,
    &[value::number(read as f64), value::number(written as f64)],
  ))
}

thread_local! {
  static DECODERS: std::cell::RefCell<rustc_hash::FxHashMap<(usize, u64), encoding_rs::Decoder>> = Default::default();
}

pub(super) fn forget(ctx: Ptr) {
  DECODERS.with_borrow_mut(|map| map.retain(|&(owner, _), _| owner != ctx as usize));
}

// Keep the state of multi-byte encodings only between streaming calls.
fn multibyte(api: &Rc<LightJs>, ctx: Ptr, args: &[Ptr]) -> Result<Ptr> {
  let key = (ctx as usize, number(api, ctx, arg(args, 0)) as u64);
  let decoder = DECODERS.with_borrow_mut(|map| map.remove(&key));
  if args.len() == 1 {
    return Ok(UNDEFINED);
  }
  let label = api.text(ctx, arg(args, 1));
  let Some(encoding) = encoding_rs::Encoding::for_label_no_replacement(label.as_bytes()) else {
    return Ok(UNDEFINED);
  };
  if args.len() == 2 {
    return Ok(api.latin1(ctx, encoding.name().to_ascii_lowercase().as_bytes()));
  }
  let mut decoder = decoder.unwrap_or_else(|| encoding.new_decoder_without_bom_handling());
  let fatal = api.to_bool(ctx, arg(args, 3));
  let stream = api.to_bool(ctx, arg(args, 4));
  let bytes = api
    .view(ctx, arg(args, 2))
    .context("Expected an ArrayBuffer or a view")?;
  let mut text = String::with_capacity(
    decoder
      .max_utf8_buffer_length(bytes.len())
      .context("Input too large")?,
  );
  let (result, _, errors) = decoder.decode_to_string(bytes, &mut text, !stream);
  ensure!(
    result == encoding_rs::CoderResult::InputEmpty && !(fatal && errors),
    INVALID
  );
  if stream {
    DECODERS.with_borrow_mut(|map| map.insert(key, decoder));
  }
  Ok(api.add(ctx, Data::Text(text)))
}

fn decode(api: &Rc<LightJs>, ctx: Ptr, args: &[Ptr]) -> Result<Ptr> {
  let mut bytes = api
    .view(ctx, arg(args, 0))
    .context("Expected an ArrayBuffer or a view")?;
  if args.len() > 4 {
    bytes = &bytes[range(api, ctx, arg(args, 4), arg(args, 5), bytes.len())];
  }
  let kind = number(api, ctx, arg(args, 1)) as u32;
  let (fatal, stream) = (
    api.to_bool(ctx, arg(args, 2)),
    api.to_bool(ctx, arg(args, 3)),
  );
  let mut pending = 0;
  let text = match kind {
    0 => {
      pending = if stream { incomplete(bytes) } else { 0 };
      let bytes = &bytes[..bytes.len() - pending];
      ensure!(!fatal || std::str::from_utf8(bytes).is_ok(), INVALID);
      api.add(ctx, Data::Text(String::from_utf8_lossy(bytes).into_owned()))
    }
    1 => api.latin1(ctx, bytes),
    2 if bytes.is_ascii() => api.latin1(ctx, bytes),
    2 => api.latin1(
      ctx,
      &bytes.iter().map(|byte| byte & 0x7F).collect::<Vec<_>>(),
    ),
    3..=5 => {
      let end = bytes.len() & !1;
      // All supported targets are little-endian, so aligned UTF-16LE bytes are already units.
      let (head, units, _) = unsafe { bytes[..end].align_to::<u16>() };
      let lone = |units: &[u16]| {
        units.iter().enumerate().position(|(index, &unit)| {
          unit & 0xF800 == 0xD800
            && if unit < 0xDC00 {
              units
                .get(index + 1)
                .is_none_or(|&next| next & 0xFC00 != 0xDC00)
            } else {
              index == 0 || units[index - 1] & 0xFC00 != 0xD800
            }
        })
      };
      let mut units = if kind != 5 && head.is_empty() && (kind == 3 || lone(units).is_none()) {
        std::borrow::Cow::Borrowed(units)
      } else {
        bytes[..end]
          .as_chunks::<2>()
          .0
          .iter()
          .map(|&pair| match kind {
            5 => u16::from_be_bytes(pair),
            _ => u16::from_le_bytes(pair),
          })
          .collect()
      };
      pending = bytes.len() - end;
      if kind > 3 {
        if stream && units.last().is_some_and(|&unit| unit & 0xFC00 == 0xD800) {
          pending += 2;
          units.to_mut().pop();
        }
        // A lead surrogate cut by the end of the input is one error with its odd byte.
        let cut = units.last().is_some_and(|&unit| unit & 0xFC00 == 0xD800);
        let mut from = 0;
        while let Some(index) = lone(&units[from..]) {
          ensure!(!fatal, INVALID);
          units.to_mut()[from + index] = 0xFFFD;
          from += index + 1;
        }
        if !stream && pending > 0 {
          ensure!(!fatal, INVALID);
          if !cut {
            units.to_mut().push(0xFFFD);
          }
          pending = 0;
        }
      }
      api.utf16(ctx, &units)
    }
    6 if !bytes.iter().any(|byte| (0x80..0xA0).contains(byte)) => api.latin1(ctx, bytes),
    6 => api.utf16(
      ctx,
      &bytes
        .iter()
        .map(|&byte| match byte {
          0x80..0xA0 => CP1252[byte as usize - 0x80],
          _ => byte as u16,
        })
        .collect::<Vec<_>>(),
    ),
    8.. if bytes.is_ascii() => api.latin1(ctx, bytes),
    8.. => {
      let table = super::single_byte::SINGLE_BYTE
        .get(kind as usize - 8)
        .context("Unknown encoding")?;
      let units = bytes
        .iter()
        .map(|&byte| match byte {
          0x80.. => table[byte as usize - 0x80],
          _ => byte as u16,
        })
        .collect::<Vec<_>>();
      ensure!(!fatal || !units.contains(&0xFFFD), INVALID);
      api.utf16(ctx, &units)
    }
    _ => bail!("Unknown encoding"),
  };
  if !stream {
    return Ok(text);
  }
  let items = [text, value::number(pending as f64)];
  Ok(api.array(ctx, &items))
}

fn utf8_length(api: &Rc<LightJs>, _: Ptr, args: &[Ptr]) -> Result<Ptr> {
  let text = api.utf8_text(arg(args, 0)).context("Expected a string")?;
  Ok(value::number(text.len() as f64))
}

fn valid(api: &Rc<LightJs>, ctx: Ptr, args: &[Ptr]) -> Result<Ptr> {
  let bytes = api.view(ctx, arg(args, 0)).context("Expected bytes")?;
  let valid = if api.to_bool(ctx, arg(args, 1)) {
    bytes.is_ascii()
  } else {
    std::str::from_utf8(bytes).is_ok()
  };
  Ok(value::boolean(valid))
}

fn index_of(api: &Rc<LightJs>, ctx: Ptr, args: &[Ptr]) -> Result<Ptr> {
  let haystack = api.view(ctx, arg(args, 0)).context("Expected bytes")?;
  let needle = api.view(ctx, arg(args, 1)).context("Expected bytes")?;
  let from = (number(api, ctx, arg(args, 2)).max(0.) as usize).min(haystack.len());
  let found = if api.to_bool(ctx, arg(args, 3)) {
    memchr::memmem::rfind(
      &haystack[..(from + needle.len()).min(haystack.len())],
      needle,
    )
  } else {
    memchr::memmem::find(&haystack[from..], needle).map(|index| index + from)
  };
  Ok(value::number(found.map_or(-1., |index| index as f64)))
}

fn compare(api: &Rc<LightJs>, ctx: Ptr, args: &[Ptr]) -> Result<Ptr> {
  let a = api.view(ctx, arg(args, 0)).context("Expected bytes")?;
  let b = api.view(ctx, arg(args, 1)).context("Expected bytes")?;
  Ok(value::number(a.cmp(b) as i8 as f64))
}

// The Base64 text of a binary string, or undefined when a character is above U+00FF.
fn btoa(api: &Rc<LightJs>, ctx: Ptr, args: &[Ptr]) -> Result<Ptr> {
  use base64::{Engine as _, engine::general_purpose::STANDARD};
  let text = api.wtf_text(arg(args, 0)).context("Expected a string")?;
  let narrow;
  let bytes = if text.is_ascii() {
    text
  } else {
    let Ok(units) = value::units(text)
      .map(u8::try_from)
      .collect::<Result<Vec<_>, _>>()
    else {
      return Ok(UNDEFINED);
    };
    narrow = units;
    &narrow
  };
  Ok(api.add(ctx, Data::Text(STANDARD.encode(bytes))))
}

thread_local! {
    static ENTROPY: std::cell::RefCell<(Vec<u8>, usize)> = const { std::cell::RefCell::new((Vec::new(), 0)) };
}

// Consume each cached entropy byte at most once to prevent duplicate random output.
fn random(api: &Rc<LightJs>, ctx: Ptr, args: &[Ptr]) -> Result<Ptr> {
  let out = api
    .bytes(ctx, arg(args, 0))
    .context("Expected a typed array")?;
  ensure!(out.len() <= 65536, "Random byte quota exceeded");
  fill(out)?;
  Ok(UNDEFINED)
}

fn fill(out: &mut [u8]) -> Result<()> {
  let failed = |error| anyhow::anyhow!("Random source failed: {error}");
  if out.len() > 256 {
    return getrandom::fill(out).map_err(failed);
  }
  ENTROPY.with_borrow_mut(|(block, at)| {
    if *at + out.len() > block.len() {
      block.resize(4096, 0);
      getrandom::fill(block).map_err(failed)?;
      *at = 0;
    }
    out.copy_from_slice(&block[*at..*at + out.len()]);
    *at += out.len();
    Ok(())
  })
}

// A version 4 UUID as text.
fn uuid(api: &Rc<LightJs>, ctx: Ptr, _: &[Ptr]) -> Result<Ptr> {
  let mut bytes = [0; 16];
  fill(&mut bytes)?;
  bytes[6] = (bytes[6] & 15) | 64;
  bytes[8] = (bytes[8] & 63) | 128;
  let (mut text, mut at) = ([b'-'; 36], 0);
  for (index, byte) in bytes.into_iter().enumerate() {
    if matches!(index, 4 | 6 | 8 | 10) {
      at += 1;
    }
    text[at] = b"0123456789abcdef"[usize::from(byte >> 4)];
    text[at + 1] = b"0123456789abcdef"[usize::from(byte & 15)];
    at += 2;
  }
  Ok(api.latin1(ctx, &text))
}

fn equal(api: &Rc<LightJs>, ctx: Ptr, args: &[Ptr]) -> Result<Ptr> {
  let a = api.view(ctx, arg(args, 0)).context("Expected bytes")?;
  let b = api.view(ctx, arg(args, 1)).context("Expected bytes")?;
  #[allow(deprecated)]
  let same = ring::constant_time::verify_slices_are_equal(a, b).is_ok();
  Ok(value::boolean(same))
}

fn drain(api: &Rc<LightJs>, _: Ptr, _: &[Ptr]) -> Result<Ptr> {
  api.drain();
  Ok(UNDEFINED)
}

// The heap statistics, like `heapSize` and `heapCapacity`.
fn memory(api: &Rc<LightJs>, ctx: Ptr, _: &[Ptr]) -> Result<Ptr> {
  Ok(api.add(ctx, Data::Json(api.heap().to_string())))
}

// `services` are the fast functions of other modules, like digests and URLs.
pub(crate) fn install(api: &LightJs, ctx: Ptr, services: &[(&str, Callback)]) {
  let object = api.object(ctx);
  for &(name, callback) in [
    ("encode", encode as Callback),
    ("encodeInto", encode_into),
    ("decode", decode),
    ("multibyte", multibyte),
    ("utf8Length", utf8_length),
    ("valid", valid),
    ("indexOf", index_of),
    ("compare", compare),
    ("btoa", btoa),
    ("random", random),
    ("uuid", uuid),
    ("equal", equal),
    ("drain", drain),
    ("memory", memory),
  ]
  .iter()
  .chain(services)
  {
    api.set(ctx, object, name, api.function(ctx, name, callback, false));
  }
  for (name, helper) in [
    // The async context that promise reactions and await capture and put back, for AsyncLocalStorage.
    ("asyncContext", super::Helper::AsyncContext),
    ("setAsyncContext", super::Helper::AsyncContext),
    ("isProxy", super::Helper::IsProxy),
    ("errorPlace", super::Helper::Place),
    ("clonePlain", super::Helper::Clone),
    // UTF-8 without a call to Rust. They return undefined for what only `decode` and `encodeInto` can do.
    ("decodeText", super::Helper::Decode),
    ("encodeText", super::Helper::Encode),
    // Reports a number after a collection found the target of a `WeakRef` dead. The DOM finds its dead wrappers with it.
    ("watchRef", super::Helper::WatchRef),
  ] {
    api.set(ctx, object, name, api.helper_function(ctx, helper));
  }
  api.set_global(ctx, "__omappEncoding", object);
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn encodes_the_characters_that_fit() {
    let mut out = [0; 4];
    assert_eq!(encode_text("a😀", &mut out), (1, 1));
    assert_eq!(encode_text("aéb", &mut out[..2]), (1, 1));
    assert_eq!(encode_text("aéb", &mut out), (3, 4));
    assert_eq!(&out, "aéb".as_bytes());
    let mut out = [0; 5];
    assert_eq!(encode_text("😀x", &mut out), (3, 5));
  }

  #[test]
  fn keeps_cut_sequences_for_streams() {
    for (bytes, kept) in [
      (&b"ab"[..], 0),
      (b"a\xE2\x82", 2),
      (b"\xF0\x9F\x98", 3),
      (b"\xF0\x9F\x98\x80", 0),
      (b"a\xE0\x80", 0),
      (b"\xC3", 1),
      (b"\xFF", 0),
    ] {
      assert_eq!(incomplete(bytes), kept, "{bytes:?}");
    }
  }
}
