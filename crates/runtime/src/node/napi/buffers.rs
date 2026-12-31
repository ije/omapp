use super::{
  State, check,
  objects::{Finalize, Finalizer, Kind, release_holder},
};
use crate::engine::Ptr;
use std::ptr;

unsafe extern "C" fn free_buffer(_: Ptr, context: Ptr) {
  unsafe {
    drop(Box::from_raw(context.cast::<Vec<u8>>()));
  }
}

impl State {
  // The `napi_typedarray_type` of a value, 11 for an ArrayBuffer, or -1.
  fn view(&self, value: Ptr) -> std::result::Result<i32, i32> {
    let kind = self.js("view", &[value])?;
    Ok(self.api.to_f64(self.ctx, kind) as i32)
  }

  api!(napi_is_dataview(env, value: Ptr, result: *mut bool) {
      check(!result.is_null(), 1)?;
      *result = env.truthy("is_dataview", &[value])?;
      Ok(())
  });
  api!(napi_create_arraybuffer(env, length: usize, data: *mut Ptr, result: *mut Ptr) {
      env.ready()?;
      check(!result.is_null(), 1)?;
      let mut bytes = Vec::new();
      bytes.try_reserve_exact(length).map_err(|_| 9)?;
      bytes.resize(length, 0);
      let mut bytes = Box::new(bytes);
      let pointer = bytes.as_mut_ptr().cast();
      let value = env.api.external_buffer(env.ctx, pointer, length, free_buffer, Box::into_raw(bytes).cast());
      if !data.is_null() {
          *data = pointer;
      }
      env.value(result, env.api.hold(env.ctx, value))
  });
  api!(napi_create_external_arraybuffer(
      env,
      data: Ptr,
      length: usize,
      callback: Option<Finalize>,
      hint: Ptr,
      result: *mut Ptr,
  ) {
      env.ready()?;
      check((!data.is_null() || length == 0) && !result.is_null(), 1)?;
      // The finalizer follows the bytes, not the wrapper, because ArrayBuffer.transfer() moves them.
      let (id, holder) = env.objects.holder();
      let value = env.api.external_buffer(env.ctx, data, length, release_holder, holder.cast());
      if let Some(callback) = callback {
          env.objects.insert(id, Kind::Finalizer, Some(Finalizer { callback, data, hint }));
      }
      env.value(result, env.api.hold(env.ctx, value))
  });
  api!(napi_is_arraybuffer(env, value: Ptr, result: *mut bool) {
      check(!value.is_null() && !result.is_null(), 1)?;
      *result = env.view(value)? == 11;
      Ok(())
  });
  api!(napi_get_arraybuffer_info(
      env,
      value: Ptr,
      data: *mut Ptr,
      length: *mut usize,
  ) {
      check(!value.is_null(), 1)?;
      check(
          env.view(value)? == 11,
          19,
      )?;
      let (bytes, size) = env.api.memory(env.ctx, value).ok_or(1)?;
      if !data.is_null() {
          *data = bytes.cast();
      }
      if !length.is_null() {
          *length = size;
      }
      Ok(())
  });
  api!(napi_create_typedarray(
      env,
      kind: u32,
      length: usize,
      buffer: Ptr,
      offset: usize,
      result: *mut Ptr,
  ) {
      env.ready()?;
      check(kind <= 10, 1)?;
      env.value(
          result,
          env.js(
              "typed",
              &[
                  env.number(kind as f64),
                  buffer,
                  env.number(offset as f64),
                  env.number(length as f64),
              ],
          )?,
      )
  });
  api!(napi_is_typedarray(env, value: Ptr, result: *mut bool) {
      check(!value.is_null() && !result.is_null(), 1)?;
      *result = (0..=10).contains(&env.view(value)?);
      Ok(())
  });
  api!(napi_get_typedarray_info(
      env,
      value: Ptr,
      kind: *mut u32,
      length: *mut usize,
      data: *mut Ptr,
      buffer: *mut Ptr,
      offset: *mut usize,
  ) {
      check(!value.is_null(), 1)?;
      let ty = env.view(value)?;
      check((0..=10).contains(&ty), 1)?;
      let (bytes, size) = env.api.memory(env.ctx, value).ok_or(1)?;
      if !kind.is_null() {
          *kind = ty as u32;
      }
      if !length.is_null() {
          *length = size / [1, 1, 1, 2, 2, 4, 4, 4, 8, 8, 8][ty as usize];
      }
      if !data.is_null() {
          *data = bytes.cast();
      }
      if !offset.is_null() {
          let start = env.js("get", &[value, env.text("byteOffset")])?;
          *offset = env.api.to_f64(env.ctx, start) as usize;
      }
      if !buffer.is_null() {
          *buffer = env.js("get", &[value, env.text("buffer")])?;
      }
      Ok(())
  });
  api!(napi_create_buffer(env, length: usize, data: *mut Ptr, result: *mut Ptr) {
      env.ready()?;
      let mut buffer = ptr::null_mut();
      let status = Self::napi_create_arraybuffer(env, length, data, &mut buffer);
      check(status == 0, status)?;
      env.value(result, env.js("buffer", &[buffer])?)
  });
  api!(napi_create_buffer_copy(
      env,
      length: usize,
      data: Ptr,
      copied: *mut Ptr,
      result: *mut Ptr,
  ) {
      env.ready()?;
      check(!data.is_null() || length == 0, 1)?;
      let mut pointer = ptr::null_mut();
      let status = Self::napi_create_buffer(env, length, &mut pointer, result);
      check(status == 0, status)?;
      if length > 0 {
          ptr::copy_nonoverlapping(data.cast::<u8>(), pointer.cast::<u8>(), length);
      }
      if !copied.is_null() {
          *copied = pointer;
      }
      Ok(())
  });
  api!(napi_create_external_buffer(
      env,
      length: usize,
      data: Ptr,
      callback: Option<Finalize>,
      hint: Ptr,
      result: *mut Ptr,
  ) {
      env.ready()?;
      let mut buffer = ptr::null_mut();
      let status = Self::napi_create_external_arraybuffer(env, data, length, callback, hint, &mut buffer);
      check(status == 0, status)?;
      env.value(result, env.js("buffer", &[buffer])?)
  });
  api!(node_api_create_buffer_from_arraybuffer(
      env,
      buffer: Ptr,
      offset: usize,
      length: usize,
      result: *mut Ptr,
  ) {
      env.ready()?;
      check(!buffer.is_null(), 1)?;
      check(env.view(buffer)? == 11, 19)?;
      env.value(
          result,
          env.js("buffer", &[buffer, env.number(offset as f64), env.number(length as f64)])?,
      )
  });
  api!(napi_is_buffer(env, value: Ptr, result: *mut bool) {
      check(!value.is_null() && !result.is_null(), 1)?;
      *result = env.view(value)? == 1;
      Ok(())
  });
  api!(napi_get_buffer_info(env, value: Ptr, data: *mut Ptr, length: *mut usize) {
      check(!value.is_null(), 1)?;
      check(
          env.view(value)? == 1,
          1,
      )?;
      let status = Self::napi_get_typedarray_info(
          env,
          value,
          ptr::null_mut(),
          length,
          data,
          ptr::null_mut(),
          ptr::null_mut(),
      );
      check(status == 0, status)
  });
  api!(napi_create_dataview(
      env,
      length: usize,
      buffer: Ptr,
      offset: usize,
      result: *mut Ptr,
  ) {
      env.ready()?;
      env.value(
          result,
          env.js(
              "dataview",
              &[buffer, env.number(offset as f64), env.number(length as f64)],
          )?,
      )
  });
  api!(napi_get_dataview_info(
      env,
      value: Ptr,
      length: *mut usize,
      data: *mut Ptr,
      buffer: *mut Ptr,
      offset: *mut usize,
  ) {
      check(env.truthy("is_dataview", &[value])?, 1)?;
      let (bytes, size) = env.api.memory(env.ctx, value).ok_or(1)?;
      if !buffer.is_null() {
          *buffer = env.js("get", &[value, env.text("buffer")])?;
      }
      if !offset.is_null() {
          let start = env.js("get", &[value, env.text("byteOffset")])?;
          *offset = env.api.to_f64(env.ctx, start) as usize;
      }
      if !data.is_null() {
          *data = bytes.cast();
      }
      if !length.is_null() {
          *length = size;
      }
      Ok(())
  });
  api!(napi_detach_arraybuffer(env, value: Ptr) {
      check(!value.is_null(), 1)?;
      check(env.view(value)? == 11, 19)?;
      check(env.truthy("detach", &[value])?, 20)
  });
  api!(napi_is_detached_arraybuffer(env, value: Ptr, result: *mut bool) {
      check(!value.is_null() && !result.is_null(), 1)?;
      *result = env.view(value)? == 11
          && env.truthy("get", &[value, env.text("detached")])?;
      Ok(())
  });
}
