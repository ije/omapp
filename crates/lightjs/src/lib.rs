//! The part of `lightjs.h` that omapp uses.
#![allow(non_camel_case_types)]

use std::ffi::{c_char, c_int, c_void};

pub const PAUSED: c_int = 4;
pub const HOST: c_int = 2;
pub const PENDING: c_int = 1;
pub const OK: c_int = 0;
pub const INVALID: c_int = -1;
pub const LIMIT: c_int = -3;
pub const THROWN: c_int = -7;
pub const INTERRUPTED: c_int = -8;

pub const UNDEFINED: u32 = 0;
pub const NULL: u32 = 1;
pub const BOOLEAN: u32 = 2;
pub const NUMBER: u32 = 3;
pub const STRING: u32 = 4;
pub const BYTES: u32 = 5;
pub const ARRAY: u32 = 6;
pub const OBJECT: u32 = 7;
pub const JSON: u32 = 8;
pub const ERROR: u32 = 9;
pub const EXTERNAL: u32 = 10;
pub const REF: u32 = 11;
pub const SCRIPT: u32 = 12;
pub const SHARED: u32 = 13;
pub const CODE: u32 = 14;
/// A flag of text from script: only the characters U+0001 to U+007F.
pub const ASCII: u32 = 1;

pub const STEP_NONE: c_int = 0;
pub const STEP_INTO: c_int = 1;
pub const STEP_OVER: c_int = 2;
pub const STEP_OUT: c_int = 3;

pub const PAUSE_BREAKPOINT: c_int = 1;
pub const PAUSE_STATEMENT: c_int = 2;
pub const PAUSE_STEP: c_int = 3;
pub const PAUSE_REQUEST: c_int = 4;
pub const PAUSE_THROW: c_int = 5;

pub const THROWS_NONE: c_int = 0;
pub const THROWS_UNCAUGHT: c_int = 1;
pub const THROWS_ALL: c_int = 2;

#[repr(C)]
pub struct ljs_script {
  _private: [u8; 0],
}

#[repr(C)]
pub struct ljs_shared {
  _private: [u8; 0],
}

pub type ljs_ref = u64;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ljs_value {
  pub kind: u32,
  pub flags: u32,
  pub number: f64,
  pub data: *const c_char,
  pub length: usize,
}

impl ljs_value {
  pub const fn new(kind: u32) -> Self {
    Self {
      kind,
      flags: 0,
      number: 0.,
      data: std::ptr::null(),
      length: 0,
    }
  }
}

#[repr(C)]
pub struct ljs_module {
  pub name: *const c_char,
  pub source: *const c_char,
  pub byte_length: usize,
}

#[repr(C)]
pub struct ljs_code {
  pub name: *const c_char,
  pub source: *const c_char,
  pub length: usize,
  pub skeleton: *const c_void,
  pub skeleton_length: usize,
}

pub type ljs_loader =
  unsafe extern "C" fn(*const c_char, *const c_char, *mut c_void) -> *const ljs_module;

#[repr(C)]
pub struct ljs_source {
  pub name: *const c_char,
  pub text: *const c_char,
  pub length: usize,
  pub realm: *mut ljs_script,
}

#[repr(C)]
pub struct ljs_frame {
  pub function: *const c_char,
  pub source: u32,
  pub line: u32,
  pub column: u32,
}

#[repr(C)]
pub struct ljs_name {
  pub name: *const c_char,
  pub scope: u32,
}

unsafe extern "C" {
  static js_intl_file: u8;
  static js_intl_file_end: u8;
  fn ljs_set_intl_data(data: *const c_void, length: usize) -> c_int;
  pub fn ljs_compile_script(
    script: *mut *mut ljs_script,
    source: *const ljs_module,
    load: Option<ljs_loader>,
    context: *mut c_void,
    error_offset: *mut usize,
  ) -> c_int;
  pub fn ljs_set_loader(
    script: *mut ljs_script,
    load: Option<ljs_loader>,
    context: *mut c_void,
  ) -> c_int;
  pub fn ljs_set_realm_host(script: *mut ljs_script, setup: *const c_char);
  pub fn ljs_poll(script: *mut ljs_script, result: *mut *const c_char) -> c_int;
  pub fn ljs_free(script: *mut ljs_script);
  pub fn ljs_share(script: *mut ljs_script, value: *const ljs_value) -> *mut ljs_shared;
  pub fn ljs_unshare(shared: *mut ljs_shared);
  pub fn ljs_fix_prototype(script: *mut ljs_script);
  pub fn ljs_allow_wait(script: *mut ljs_script, on: c_int);
  pub fn ljs_set_host(script: *mut ljs_script, name: *const c_char);
  pub fn ljs_host_args(script: *mut ljs_script, args: *mut *const ljs_value) -> usize;
  pub fn ljs_host_realm(script: *mut ljs_script) -> *mut ljs_script;
  pub fn ljs_resume(
    script: *mut ljs_script,
    result: *const ljs_value,
    out: *mut ljs_value,
  ) -> c_int;
  pub fn ljs_start(script: *mut ljs_script, out: *mut ljs_value) -> c_int;
  pub fn ljs_hold(script: *mut ljs_script, value: *const ljs_value) -> ljs_ref;
  pub fn ljs_drop(script: *mut ljs_script, reference: ljs_ref);
  pub fn ljs_call_ref(
    script: *mut ljs_script,
    function: ljs_ref,
    args: *const ljs_value,
    count: usize,
    out: *mut ljs_value,
  ) -> c_int;
  pub fn ljs_eval(
    script: *mut ljs_script,
    name: *const c_char,
    source: *const c_char,
    length: usize,
    out: *mut ljs_value,
  ) -> c_int;
  fn ljs_skeleton(source: *const c_char, length: usize, skeleton_length: *mut usize)
  -> *mut c_void;
  pub fn ljs_interrupt(script: *mut ljs_script);
  pub fn ljs_drain(script: *mut ljs_script, out: *mut ljs_value) -> c_int;
  pub fn ljs_new_realm(script: *mut ljs_script, prelude: *const c_char) -> *mut ljs_script;
  pub fn ljs_next_event(script: *mut ljs_script) -> f64;
  pub fn ljs_set_wake(
    script: *mut ljs_script,
    wake: Option<unsafe extern "C" fn(*mut c_void)>,
    context: *mut c_void,
  );
  pub fn ljs_gc(script: *mut ljs_script);
  pub fn ljs_slack(script: *mut ljs_script) -> c_int;
  pub fn ljs_charge(script: *mut ljs_script, bytes: isize);
  pub fn ljs_released(script: *mut ljs_script) -> *mut c_void;
  pub fn ljs_heap_bytes(script: *mut ljs_script) -> usize;

  pub fn ljs_set_debug(on: c_int);
  pub fn ljs_pause_reason(script: *mut ljs_script) -> c_int;
  pub fn ljs_continue(script: *mut ljs_script, step: c_int, out: *mut ljs_value) -> c_int;
  pub fn ljs_set_breakpoint(
    script: *mut ljs_script,
    name: *const c_char,
    line: u32,
    column: u32,
    on: c_int,
  ) -> c_int;
  pub fn ljs_pause(script: *mut ljs_script);
  pub fn ljs_pause_on_throw(script: *mut ljs_script, mode: c_int);
  pub fn ljs_sources(script: *mut ljs_script, sources: *mut *const ljs_source) -> usize;
  pub fn ljs_frames(script: *mut ljs_script, frames: *mut *const ljs_frame) -> usize;
  pub fn ljs_frame_names(
    script: *mut ljs_script,
    frame: usize,
    names: *mut *const ljs_name,
  ) -> usize;
  pub fn ljs_frame_eval(
    script: *mut ljs_script,
    frame: usize,
    source: *const c_char,
    length: usize,
    out: *mut ljs_value,
  ) -> c_int;
  pub fn ljs_profile_start(script: *mut ljs_script, interval: u32) -> c_int;
  pub fn ljs_profile_stop(script: *mut ljs_script, length: *mut usize) -> *mut c_char;
  pub fn ljs_heap_snapshot(script: *mut ljs_script, length: *mut usize) -> *mut c_char;
}

/// The list of functions with which `ljs_code` runs a script in place. A script with an error has none.
pub fn skeleton(source: &str) -> Option<Vec<u8>> {
  unsafe extern "C" {
    fn free(data: *mut c_void);
  }
  let mut length = 0;
  unsafe {
    let data = ljs_skeleton(source.as_ptr().cast(), source.len(), &mut length);
    if data.is_null() {
      return None;
    }
    let bytes = std::slice::from_raw_parts(data.cast(), length).to_vec();
    free(data);
    Some(bytes)
  }
}

/// Gives `Intl` all languages. Only the first call has an effect.
pub fn load_intl() {
  unsafe {
    let start = &raw const js_intl_file;
    let length = (&raw const js_intl_file_end).offset_from_unsigned(start);
    ljs_set_intl_data(start.cast(), length);
  }
}
