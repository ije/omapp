use super::{LightJs, Ptr};
use lightjs::{self as ljs, ljs_ref, ljs_script, ljs_value};
use std::{
  borrow::Cow,
  cell::{Cell, RefCell},
  ffi::c_char,
};

// A value of a script is a `Ptr`: a number with an offset, a small constant, or the address of a `Slot`. Null is no
// value. A slot lives until the call from Rust or from a script that made it ends, or while it is protected.
const OFFSET: u64 = 1 << 49;
pub(crate) const UNDEFINED: Ptr = 2 as Ptr;
pub(crate) const NULL: Ptr = 4 as Ptr;
const FALSE: Ptr = 6 as Ptr;
const TRUE: Ptr = 8 as Ptr;

pub(crate) type Release = unsafe extern "C" fn(Ptr, Ptr);

pub(crate) enum Data {
  // Text of the engine: WTF-8 with NUL as C0 80. It is borrowed until the engine runs again. The flag is set for text
  // of ASCII without NUL, which is UTF-8 as it is.
  Borrowed(*const u8, usize, bool),
  Wtf(Vec<u8>),
  // Text of Rust: UTF-8.
  Text(String),
  Json(String),
  // The memory of a buffer or a view of a script, and the value itself while it is an argument or a new result.
  View(ljs_value),
  Bytes(Vec<u8>),
  External(Ptr, usize, Release, Ptr),
  // The engine took the memory.
  Taken,
  Array(Vec<Ptr>),
  // An array of Rust without handles and buffers, as the engine takes it, and what it points to.
  Ready(ljs_value, #[allow(dead_code)] Vec<Kept>),
  // A value that the realm keeps, and its word in the engine.
  Held {
    id: ljs_ref,
    word: *const c_char,
    kind: Cell<u8>,
  },
  // A function of prelude.js, which the realm owns.
  Helper(ljs_ref),
  Shared(*mut ljs::ljs_shared),
}

pub(crate) struct Slot {
  refs: Cell<u32>,
  pub(crate) realm: *mut ljs_script,
  pub(crate) data: RefCell<Data>,
}

pub(crate) fn number(value: f64) -> Ptr {
  let bits = if value.is_nan() { f64::NAN } else { value }.to_bits();
  (bits + OFFSET) as Ptr
}

pub(crate) fn boolean(value: bool) -> Ptr {
  if value { TRUE } else { FALSE }
}

pub(crate) fn as_number(value: Ptr) -> Option<f64> {
  let bits = value as u64;
  (bits >= OFFSET).then(|| f64::from_bits(bits - OFFSET))
}

pub(crate) fn as_boolean(value: Ptr) -> Option<bool> {
  match value {
    TRUE => Some(true),
    FALSE => Some(false),
    _ => None,
  }
}

pub(crate) fn slot<'a>(value: Ptr) -> Option<&'a Slot> {
  // SAFETY: the other values are not addresses, and callers keep to the lifetime of a slot.
  (value as u64 > TRUE as u64 && (value as u64) < OFFSET).then(|| unsafe { &*value.cast::<Slot>() })
}

// Whether a value is an array with a handle in it.
pub(crate) fn holds_handle(value: Ptr) -> bool {
  let holds = |item: &Ptr| {
    holds_handle(*item)
      || slot(*item).is_some_and(|slot| matches!(*slot.data.borrow(), Data::Held { .. }))
  };
  slot(value).is_some_and(
    |slot| matches!(&*slot.data.borrow(), Data::Array(items) if items.iter().any(holds)),
  )
}

// The slots of a thread's engine, in the order they were made.
#[derive(Default)]
pub(crate) struct Arena {
  slots: RefCell<Vec<Ptr>>,
  borrowed: RefCell<Vec<Ptr>>,
  // Slots for the next values, so that a call allocates none.
  free: RefCell<Vec<Ptr>>,
}

const FREE_SLOTS: usize = 64;

impl Drop for Arena {
  fn drop(&mut self) {
    for slot in self.free.get_mut().drain(..) {
      drop(unsafe { Box::from_raw(slot.cast::<Slot>()) });
    }
  }
}

impl Arena {
  pub(crate) fn mark(&self) -> usize {
    self.slots.borrow().len()
  }

  pub(crate) fn add(&self, realm: *mut ljs_script, data: Data) -> Ptr {
    let borrowed = matches!(data, Data::Borrowed(..));
    let new = Slot {
      refs: Cell::new(1),
      realm,
      data: RefCell::new(data),
    };
    let value = match self.free.borrow_mut().pop() {
      Some(slot) => {
        // SAFETY: nothing else knows a free slot, and its data is `Taken`.
        unsafe { slot.cast::<Slot>().write(new) };
        slot
      }
      None => Box::into_raw(Box::new(new)).cast(),
    };
    self.slots.borrow_mut().push(value);
    if borrowed {
      self.borrowed.borrow_mut().push(value);
    }
    value
  }

  // The engine is about to run, so borrowed text is copied.
  pub(crate) fn settle(&self) {
    self.copy_borrowed(0);
  }

  // The same at the end of a native call. The text of a slot without another owner goes with the slot, right after the
  // engine took the result.
  pub(crate) fn settle_protected(&self) {
    self.copy_borrowed(1);
  }

  pub(crate) fn has_borrowed(&self) -> bool {
    !self.borrowed.borrow().is_empty()
  }

  fn copy_borrowed(&self, owners: u32) {
    for value in self.borrowed.borrow_mut().drain(..) {
      if slot(value).unwrap().refs.get() <= owners {
        continue;
      }
      let mut data = slot(value).unwrap().data.borrow_mut();
      if let Data::Borrowed(text, length, ascii) = *data {
        let text = unsafe { std::slice::from_raw_parts(text, length) }.to_vec();
        *data = match ascii {
          true => Data::Text(unsafe { String::from_utf8_unchecked(text) }),
          false => Data::Wtf(text),
        };
      }
    }
  }
}

impl LightJs {
  // Drops the slots after `mark` that nothing protects.
  pub(crate) fn unwind(&self, mark: usize) {
    while self.arena.mark() > mark {
      let value = self.arena.slots.borrow_mut().pop();
      self.unprotect(value.unwrap());
    }
  }

  pub(crate) fn protect(&self, value: Ptr) {
    if let Some(slot) = slot(value) {
      slot.refs.set(slot.refs.get() + 1);
    }
  }

  // Keeps a value until the current scope ends.
  pub(crate) fn retain(&self, value: Ptr) {
    if slot(value).is_some() {
      self.protect(value);
      self.arena.slots.borrow_mut().push(value);
    }
  }

  pub(crate) fn unprotect(&self, value: Ptr) {
    let Some(item) = slot(value) else { return };
    if item.refs.get() > 1 {
      return item.refs.set(item.refs.get() - 1);
    }
    let (realm, data) = (item.realm, item.data.replace(Data::Taken));
    if matches!(data, Data::Borrowed(..)) {
      let mut borrowed = self.arena.borrowed.borrow_mut();
      if let Some(index) = borrowed.iter().rposition(|&other| other == value) {
        borrowed.swap_remove(index);
      }
    }
    let mut free = self.arena.free.borrow_mut();
    if free.len() < FREE_SLOTS {
      free.push(value);
    } else {
      drop(unsafe { Box::from_raw(value.cast::<Slot>()) });
    }
    drop(free);
    match data {
      Data::Held { id, .. } if self.live(realm) => unsafe { ljs::ljs_drop(realm, id) },
      Data::External(bytes, _, release, owner) => unsafe { release(bytes, owner) },
      Data::Array(items) => items.into_iter().for_each(|item| self.unprotect(item)),
      _ => {}
    }
  }

  pub(crate) fn add(&self, realm: Ptr, data: Data) -> Ptr {
    self.arena.add(realm.cast(), data)
  }

  // Reads a value that the engine passed or returned.
  pub(crate) fn lift(&self, realm: *mut ljs_script, value: &ljs_value) -> Ptr {
    match value.kind {
      ljs::UNDEFINED => UNDEFINED,
      ljs::NULL => NULL,
      ljs::BOOLEAN => boolean(value.number != 0.),
      ljs::NUMBER => number(value.number),
      ljs::STRING => {
        let ascii = value.flags & ljs::ASCII != 0;
        let data = Data::Borrowed(value.data.cast(), value.length, ascii);
        self.arena.add(realm, data)
      }
      ljs::BYTES => self.arena.add(realm, Data::View(*value)),
      ljs::ARRAY => {
        let items = match value.length {
          0 => &[][..],
          length => unsafe { std::slice::from_raw_parts(value.data.cast::<ljs_value>(), length) },
        };
        let items = items
          .iter()
          .map(|item| {
            let item = self.lift(realm, item);
            self.protect(item);
            item
          })
          .collect();
        self.arena.add(realm, Data::Array(items))
      }
      _ => {
        let id = unsafe { ljs::ljs_hold(realm, value) };
        self.arena.add(
          realm,
          Data::Held {
            id,
            word: value.data,
            kind: Cell::new(0),
          },
        )
      }
    }
  }

  // A value for the engine. `kept` holds the arrays and texts of it until the engine took them.
  pub(crate) fn lower(&self, realm: Ptr, value: Ptr, kept: &mut Vec<Kept>) -> ljs_value {
    if let Some(number) = as_number(value) {
      return ljs_value {
        number,
        ..ljs_value::new(ljs::NUMBER)
      };
    }
    let bytes = |kind, bytes: &[u8]| ljs_value {
      data: bytes.as_ptr().cast(),
      length: bytes.len(),
      ..ljs_value::new(kind)
    };
    let Some(slot) = slot(value) else {
      return match value {
        NULL => ljs_value::new(ljs::NULL),
        TRUE | FALSE => ljs_value {
          number: f64::from(value == TRUE),
          ..ljs_value::new(ljs::BOOLEAN)
        },
        _ => ljs_value::new(ljs::UNDEFINED),
      };
    };
    let external = match *slot.data.borrow() {
      Data::External(address, length, release, owner) => Some((address, length, release, owner)),
      _ => None,
    };
    if let Some((address, length, release, owner)) = external {
      // The engine takes the memory until `release_memory`. It never gives back empty memory.
      if length > 0 {
        slot.data.replace(Data::Taken);
        let mut external = self.external.borrow_mut();
        let owners = external.entry(address as usize).or_default();
        owners.push((release, owner));
      }
      return ljs_value {
        data: address.cast::<c_char>(),
        length,
        ..ljs_value::new(ljs::EXTERNAL)
      };
    }
    match &*slot.data.borrow() {
      Data::Borrowed(text, length, true) => ljs_value {
        data: text.cast(),
        length: *length,
        ..ljs_value::new(ljs::STRING)
      },
      Data::Borrowed(text, length, false) => {
        self.wtf(unsafe { std::slice::from_raw_parts(*text, *length) }, kept)
      }
      Data::Wtf(text) => self.wtf(text, kept),
      Data::Text(text) => bytes(ljs::STRING, text.as_bytes()),
      Data::Json(text) => bytes(ljs::JSON, text.as_bytes()),
      Data::Helper(id) => ljs_value {
        length: *id as usize,
        ..ljs_value::new(ljs::REF)
      },
      Data::View(view) => ljs_value {
        kind: ljs::BYTES,
        ..*view
      },
      Data::Bytes(data) => bytes(ljs::BYTES, data),
      Data::Array(items) => {
        let items: Vec<_> = items
          .iter()
          .map(|&item| self.lower(realm, item, kept))
          .collect();
        let value = ljs_value {
          data: items.as_ptr().cast(),
          length: items.len(),
          ..ljs_value::new(ljs::ARRAY)
        };
        kept.push(Kept::Items(items));
        value
      }
      Data::Ready(value, _) => *value,
      Data::Held { id, .. } => {
        // A reference belongs to its realm.
        debug_assert!(slot.realm == realm.cast(), "A value crossed realms");
        ljs_value {
          length: *id as usize,
          ..ljs_value::new(ljs::REF)
        }
      }
      Data::Shared(shared) => ljs_value {
        data: shared.cast_const().cast(),
        ..ljs_value::new(ljs::SHARED)
      },
      Data::External(..) | Data::Taken => unreachable!("A buffer was passed twice"),
    }
  }

  // Text from a script goes back as UTF-8. Lone surrogates need JSON escapes.
  fn wtf(&self, text: &[u8], kept: &mut Vec<Kept>) -> ljs_value {
    let (kind, text) = match plain(text) {
      Ok(Cow::Borrowed(text)) => {
        return ljs_value {
          data: text.as_ptr().cast(),
          length: text.len(),
          ..ljs_value::new(ljs::STRING)
        };
      }
      Ok(Cow::Owned(text)) => (ljs::STRING, text),
      Err(json) => (ljs::JSON, json),
    };
    let value = ljs_value {
      data: text.as_ptr().cast(),
      length: text.len(),
      ..ljs_value::new(kind)
    };
    kept.push(Kept::Text(text));
    value
  }
}

// What an `ljs_value` points to.
pub(crate) enum Kept {
  #[allow(dead_code)]
  Items(Vec<ljs_value>),
  #[allow(dead_code)]
  Text(String),
}

// The UTF-8 of engine text, or its JSON when it has lone surrogates.
fn plain(text: &[u8]) -> Result<Cow<'_, str>, String> {
  if let Ok(text) = std::str::from_utf8(text) {
    return Ok(Cow::Borrowed(text));
  }
  let units: Vec<u16> = units(text).collect();
  String::from_utf16(&units)
    .map(Cow::Owned)
    .map_err(|_| json_units(&units))
}

fn json_units(units: &[u16]) -> String {
  use std::fmt::Write;
  let mut out = String::with_capacity(units.len() + 2);
  out.push('"');
  for item in char::decode_utf16(units.iter().copied()) {
    match item {
      Ok(char @ ('"' | '\\')) => out.extend(['\\', char]),
      Ok(char) if char >= ' ' => out.push(char),
      Ok(char) => write!(out, "\\u{:04x}", char as u32).unwrap(),
      Err(lone) => write!(out, "\\u{:04x}", lone.unpaired_surrogate()).unwrap(),
    }
  }
  out.push('"');
  out
}

// Engine text of UTF-16 units, which can have lone surrogates.
pub(crate) fn wtf(units: &[u16]) -> Vec<u8> {
  let mut out = Vec::with_capacity(units.len());
  for item in char::decode_utf16(units.iter().copied()) {
    match item {
      Ok(char) => out.extend_from_slice(char.encode_utf8(&mut [0; 4]).as_bytes()),
      Err(lone) => {
        let unit = lone.unpaired_surrogate();
        out.extend([
          0xED,
          0x80 | (unit >> 6 & 0x3F) as u8,
          0x80 | (unit & 0x3F) as u8,
        ]);
      }
    }
  }
  out
}

// The UTF-16 units of engine text.
pub(crate) fn units(text: &[u8]) -> impl Iterator<Item = u16> + '_ {
  let (mut at, mut low) = (0, None);
  std::iter::from_fn(move || {
    if let Some(unit) = low.take() {
      return Some(unit);
    }
    let first = u32::from(*text.get(at)?);
    let next = |index: usize| u32::from(text.get(at + index).copied().unwrap_or(0) & 0x3F);
    let (code, size) = match first {
      0..0x80 => (first, 1),
      0x80..0xE0 => ((first & 0x1F) << 6 | next(1), 2),
      0xE0..0xF0 => ((first & 0x0F) << 12 | next(1) << 6 | next(2), 3),
      _ => (
        (first & 0x07) << 18 | next(1) << 12 | next(2) << 6 | next(3),
        4,
      ),
    };
    at += size;
    if code < 0x10000 {
      return Some(code as u16);
    }
    let code = code - 0x10000;
    low = Some(0xDC00 | (code & 0x3FF) as u16);
    Some(0xD800 | (code >> 10) as u16)
  })
}

// Engine text as UTF-8, with U+FFFD for lone surrogates.
pub(crate) fn utf8(text: &[u8]) -> Cow<'_, str> {
  match std::str::from_utf8(text) {
    Ok(text) => Cow::Borrowed(text),
    Err(_) => {
      let units: Vec<u16> = units(text).collect();
      Cow::Owned(String::from_utf16_lossy(&units))
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  // Text that a script passed, without the engine.
  fn borrowed(engine: &LightJs, text: &'static str) -> Ptr {
    let data = Data::Borrowed(text.as_ptr(), text.len(), true);
    engine.arena.add(std::ptr::null_mut(), data)
  }

  #[test]
  fn text_that_outlives_a_native_call_is_copied() {
    let engine = LightJs::load().unwrap();
    let mark = engine.arena.mark();
    let (gone, kept) = (borrowed(&engine, "gone"), borrowed(&engine, "kept"));
    engine.protect(kept);
    engine.arena.settle_protected();
    let data = |value| slot(value).unwrap().data.borrow();
    assert!(matches!(*data(gone), Data::Borrowed(..)));
    assert!(matches!(&*data(kept), Data::Text(text) if text == "kept"));
    engine.unwind(mark);
    assert!(!engine.arena.has_borrowed());
    assert_eq!(engine.utf8_text(kept).unwrap(), "kept");
    engine.unprotect(kept);
  }

  #[test]
  fn protected_text_is_copied_after_its_scope_ended() {
    let engine = LightJs::load().unwrap();
    let mark = engine.arena.mark();
    let kept = borrowed(&engine, "kept");
    engine.protect(kept);
    engine.unwind(mark);
    engine.arena.settle();
    assert!(matches!(&*slot(kept).unwrap().data.borrow(), Data::Text(text) if text == "kept"));
    engine.unprotect(kept);
  }

  #[test]
  fn a_new_value_takes_a_free_slot() {
    let engine = LightJs::load().unwrap();
    let mark = engine.arena.mark();
    let first = borrowed(&engine, "first");
    engine.unwind(mark);
    assert_eq!(borrowed(&engine, "second"), first);
    engine.unwind(mark);
    assert!(!engine.arena.has_borrowed());
  }

  #[test]
  fn numbers_and_constants_are_no_addresses() {
    for value in [0., -0., 1.5, f64::MAX, f64::INFINITY, f64::NEG_INFINITY] {
      let packed = number(value);
      assert_eq!(as_number(packed).map(f64::to_bits), Some(value.to_bits()));
      assert!(slot(packed).is_none());
    }
    assert!(as_number(number(-f64::NAN)).is_some_and(f64::is_nan));
    for value in [UNDEFINED, NULL, boolean(true), boolean(false)] {
      assert!(slot(value).is_none() && as_number(value).is_none());
    }
  }

  #[test]
  fn engine_text_becomes_utf8() {
    assert_eq!(utf8(b"a\xC0\x80b"), "a\0b");
    assert_eq!(utf8(b"a\xED\xA0\x80"), "a\u{FFFD}");
    assert_eq!(
      plain(b"\"\xED\xA0\x80\n").unwrap_err(),
      r#""\"\ud800\u000a""#
    );
    assert_eq!(
      units("a😀é".as_bytes()).collect::<Vec<_>>(),
      "a😀é".encode_utf16().collect::<Vec<_>>()
    );
  }
}
