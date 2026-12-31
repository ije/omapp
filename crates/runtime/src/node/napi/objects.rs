use super::{Env, State, Status, check};
use crate::engine::{LightJs, Ptr};
use std::{
  cell::{Cell, RefCell},
  collections::HashMap,
  ptr,
  sync::{Arc, Mutex},
};

pub(super) type Finalize = unsafe extern "C" fn(Env, Ptr, Ptr);

#[derive(Clone, Copy)]
pub(super) struct Finalizer {
  pub(super) callback: Finalize,
  pub(super) data: Ptr,
  pub(super) hint: Ptr,
}

#[derive(Clone, Copy)]
pub(super) enum Kind {
  Finalizer,
  Wrap(Ptr),
  External(Ptr),
  Function,
}

struct Tracked {
  kind: Kind,
  finalizer: Option<Finalizer>,
}

pub(super) struct Holder {
  queue: Arc<Mutex<Vec<u64>>>,
  id: u64,
  pub(super) byte: u8,
}

pub(super) unsafe extern "C" fn release_holder(_: Ptr, holder: Ptr) {
  let holder = unsafe { Box::from_raw(holder.cast::<Holder>()) };
  if let Ok(mut queue) = holder.queue.lock() {
    queue.push(holder.id);
  }
}

struct Reference {
  value: Ptr,
  weak: Ptr,
  count: u32,
}

// The JavaScript objects that addon data follows: wraps, externals, finalizers and references, and the holders of
// native functions.
#[derive(Default)]
pub(super) struct Objects {
  externals: Cell<bool>,
  holders: RefCell<HashMap<u64, Tracked>>,
  // IDs of holders that GC freed.
  finalized: Arc<Mutex<Vec<u64>>>,
  references: RefCell<HashMap<usize, Box<Reference>>>,
}

thread_local! { static NEXT: Cell<u64> = const { Cell::new(0) }; }

impl Objects {
  // A new holder ID, which no environment of this thread had, and the holder that queues the ID when GC frees it.
  pub(super) fn holder(&self) -> (u64, *mut Holder) {
    let id = NEXT.get() + 1;
    NEXT.set(id);
    let holder = Holder {
      queue: self.finalized.clone(),
      id,
      byte: 0,
    };
    (id, Box::into_raw(Box::new(holder)))
  }

  pub(super) fn insert(&self, id: u64, kind: Kind, finalizer: Option<Finalizer>) {
    if matches!(kind, Kind::External(_)) {
      self.externals.set(true);
    }
    let tracked = Tracked { kind, finalizer };
    self.holders.borrow_mut().insert(id, tracked);
  }

  pub(super) fn has_externals(&self) -> bool {
    self.externals.get()
  }

  pub(super) fn external(&self, id: u64) -> Option<Ptr> {
    match self.holders.borrow().get(&id)?.kind {
      Kind::External(data) => Some(data),
      _ => None,
    }
  }

  // The holders that GC freed: their ID, kind and finalizer.
  pub(super) fn finalized(&self) -> Vec<(u64, Kind, Option<Finalizer>)> {
    let ids = self
      .finalized
      .lock()
      .map(|mut queue| std::mem::take(&mut *queue))
      .unwrap_or_default();
    let mut holders = self.holders.borrow_mut();
    ids
      .into_iter()
      .filter_map(|id| {
        let Tracked { kind, finalizer } = holders.remove(&id)?;
        Some((id, kind, finalizer))
      })
      .collect()
  }

  // The IDs of holders with a finalizer, in the order to run them at close: wraps first.
  pub(super) fn closing(&self) -> Vec<u64> {
    let mut ids: Vec<(bool, u64)> = self
      .holders
      .borrow()
      .iter()
      .filter(|(_, tracked)| tracked.finalizer.is_some())
      .map(|(id, tracked)| (!matches!(tracked.kind, Kind::Wrap(_)), *id))
      .collect();
    ids.sort_unstable();
    ids.into_iter().map(|(_, id)| id).collect()
  }

  pub(super) fn take_finalizer(&self, id: u64) -> Option<Finalizer> {
    self
      .holders
      .borrow_mut()
      .remove(&id)
      .and_then(|tracked| tracked.finalizer)
  }

  fn reference(&self, api: &LightJs, value: Ptr, weak: Ptr, count: u32) -> Ptr {
    api.protect(weak);
    if count > 0 {
      api.protect(value);
    }
    let mut reference = Box::new(Reference { value, weak, count });
    let pointer = (&mut *reference as *mut Reference).cast();
    self
      .references
      .borrow_mut()
      .insert(pointer as usize, reference);
    pointer
  }

  fn delete_reference(&self, api: &LightJs, reference: Ptr) -> Status {
    let reference = self
      .references
      .borrow_mut()
      .remove(&(reference as usize))
      .ok_or(1)?;
    api.unprotect(reference.weak);
    if reference.count > 0 {
      api.unprotect(reference.value);
    }
    Ok(())
  }

  // The strong value, the weak holder and the count of a reference.
  fn referenced(&self, reference: Ptr) -> std::result::Result<(Ptr, Ptr, u32), i32> {
    let references = self.references.borrow();
    let reference = references.get(&(reference as usize)).ok_or(1)?;
    Ok((reference.value, reference.weak, reference.count))
  }

  // Adds one to the count, or takes one away. `value` is the current value, kept strong from a count of one.
  fn count(
    &self,
    api: &LightJs,
    reference: Ptr,
    value: Option<Ptr>,
  ) -> std::result::Result<u32, i32> {
    let mut references = self.references.borrow_mut();
    let reference = references.get_mut(&(reference as usize)).ok_or(1)?;
    match value {
      Some(value) => {
        check(reference.count < u32::MAX, 9)?;
        if reference.count == 0 {
          api.protect(value);
          reference.value = value;
        }
        reference.count += 1;
      }
      None => {
        check(reference.count > 0, 9)?;
        reference.count -= 1;
        if reference.count == 0 {
          api.unprotect(reference.value);
        }
      }
    }
    Ok(reference.count)
  }

  pub(super) fn drop_references(&self, api: &LightJs) {
    for (_, reference) in self.references.borrow_mut().drain() {
      api.unprotect(reference.weak);
      if reference.count > 0 {
        api.unprotect(reference.value);
      }
    }
  }

  fn wrap(&self, id: u64, data: Ptr, finalizer: Option<Finalizer>) {
    if let Some(tracked) = self.holders.borrow_mut().get_mut(&id) {
      tracked.kind = Kind::Wrap(data);
      tracked.finalizer = finalizer;
    }
  }

  // The data of a wrap, which ends the wrap with `remove`.
  fn wrapped(&self, id: u64, remove: bool) -> Option<Ptr> {
    let mut holders = self.holders.borrow_mut();
    let Some(Tracked {
      kind: Kind::Wrap(data),
      ..
    }) = holders.get(&id)
    else {
      return None;
    };
    let data = *data;
    if remove {
      holders.remove(&id);
    }
    Some(data)
  }
}

impl State {
  api!(napi_create_reference(env, value: Ptr, count: u32, result: *mut Ptr) {
      check(!result.is_null(), 1)?;
      let weak = env.js("weak", &[value])?;
      *result = env.objects.reference(&env.api, value, weak, count);
      Ok(())
  });
  api!(napi_delete_reference(env, reference: Ptr) {
      env.objects.delete_reference(&env.api, reference)
  });
  api!(napi_get_reference_value(env, reference: Ptr, result: *mut Ptr) {
      check(!result.is_null(), 1)?;
      let (value, weak, count) = env.objects.referenced(reference)?;
      let value = if count > 0 {
          value
      } else {
          env.js("deref", &[weak])?
      };
      *result = if env.kind(value)? == 0 {
          ptr::null_mut()
      } else {
          env.keep(value)
      };
      Ok(())
  });
  api!(napi_reference_ref(env, reference: Ptr, result: *mut u32) {
      let mut value = ptr::null_mut();
      check(
          Self::napi_get_reference_value(env, reference, &mut value) == 0 && !value.is_null(),
          9,
      )?;
      let count = env.objects.count(&env.api, reference, Some(value))?;
      if !result.is_null() {
          *result = count;
      }
      Ok(())
  });
  api!(napi_reference_unref(env, reference: Ptr, result: *mut u32) {
      let count = env.objects.count(&env.api, reference, None)?;
      if !result.is_null() {
          *result = count;
      }
      Ok(())
  });
  api!(napi_wrap(
      env,
      object: Ptr,
      data: Ptr,
      callback: Option<Finalize>,
      hint: Ptr,
      result: *mut Ptr,
  ) {
      env.ready()?;
      env.object(object)?;
      check(!env.truthy("wrap", &[object])?, 1)?;
      check(result.is_null() || callback.is_some(), 1)?;
      let id = env.track(object, Kind::Finalizer, None)?;
      env.js("wrap", &[object, env.number(id as f64)])?;
      env.objects.wrap(id, data, callback.map(|callback| Finalizer { callback, data, hint }));
      if !result.is_null() {
          check(Self::napi_create_reference(env, object, 0, result) == 0, 9)?;
      }
      Ok(())
  });
  api!(napi_unwrap(env, object: Ptr, result: *mut Ptr) {
      env.ready()?;
      check(!result.is_null(), 1)?;
      env.object(object)?;
      let id = env.js("wrap", &[object])?;
      let id = env.api.to_f64(env.ctx, id) as u64;
      *result = env.objects.wrapped(id, false).ok_or(1)?;
      Ok(())
  });
  api!(napi_remove_wrap(env, object: Ptr, result: *mut Ptr) {
      env.ready()?;
      env.object(object)?;
      let id = env.js("wrap", &[object, env.number(0.0)])?;
      let id = env.api.to_f64(env.ctx, id) as u64;
      let data = env.objects.wrapped(id, true).ok_or(1)?;
      if !result.is_null() {
          *result = data;
      }
      Ok(())
  });
  api!(napi_add_finalizer(
      env,
      object: Ptr,
      data: Ptr,
      callback: Option<Finalize>,
      hint: Ptr,
      result: *mut Ptr,
  ) {
      env.object(object)?;
      let callback = callback.ok_or(1)?;
      env.track(object, Kind::Finalizer, Some(Finalizer { callback, data, hint }))?;
      if !result.is_null() {
          check(Self::napi_create_reference(env, object, 0, result) == 0, 9)?;
      }
      Ok(())
  });
  api!(napi_create_external(
      env,
      data: Ptr,
      callback: Option<Finalize>,
      hint: Ptr,
      result: *mut Ptr,
  ) {
      env.ready()?;
      let value = env.js("object", &[])?;
      let id = env.track(value, Kind::External(data), callback.map(|callback| Finalizer { callback, data, hint }))?;
      env.js("external", &[value, env.number(id as f64)])?;
      env.value(result, value)
  });
  api!(napi_get_value_external(env, value: Ptr, result: *mut Ptr) {
      check(!result.is_null(), 1)?;
      *result = env.external(value)?.ok_or(1)?;
      Ok(())
  });
}
