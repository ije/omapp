use crate::engine::Role;
use anyhow::{Context, Result, bail, ensure};
#[cfg(not(target_os = "macos"))]
pub(crate) use libsqlite3_sys as ffi;
use serde_json::{Value, json};
use std::{
  collections::HashMap,
  ffi::{CStr, CString},
  ptr,
  rc::Rc,
};

// Use macOS system SQLite directly: pkg-config can make libsqlite3-sys link a different copy.
#[cfg(target_os = "macos")]
#[allow(non_camel_case_types)]
pub(crate) mod ffi {
  use std::ffi::{c_char, c_int, c_uint, c_void};
  pub enum sqlite3 {}
  pub enum sqlite3_stmt {}
  pub enum sqlite3_backup {}
  pub enum sqlite3_context {}
  pub enum sqlite3_value {}
  type Destructor = Option<unsafe extern "C" fn(*mut c_void)>;
  type Authorizer = Option<
    unsafe extern "C" fn(
      *mut c_void,
      c_int,
      *const c_char,
      *const c_char,
      *const c_char,
      *const c_char,
    ) -> c_int,
  >;
  type Callback =
    Option<unsafe extern "C" fn(*mut c_void, c_int, *mut *mut c_char, *mut *mut c_char) -> c_int>;
  #[allow(non_snake_case)]
  pub fn SQLITE_TRANSIENT() -> Destructor {
    Some(unsafe { std::mem::transmute::<isize, unsafe extern "C" fn(*mut c_void)>(-1) })
  }
  macro_rules! constants {
        ($($name:ident = $value:literal),*) => { $(pub const $name: c_int = $value;)* };
    }
  constants! {
      SQLITE_OK = 0, SQLITE_BUSY = 5, SQLITE_LOCKED = 6, SQLITE_ROW = 100, SQLITE_DONE = 101,
      SQLITE_INTEGER = 1, SQLITE_FLOAT = 2, SQLITE_TEXT = 3, SQLITE_BLOB = 4, SQLITE_NULL = 5,
      SQLITE_OPEN_READONLY = 0x1, SQLITE_OPEN_READWRITE = 0x2, SQLITE_OPEN_CREATE = 0x4,
      SQLITE_OPEN_NOMUTEX = 0x8000, SQLITE_OPEN_FULLMUTEX = 0x10000,
      SQLITE_DBCONFIG_ENABLE_FKEY = 1002, SQLITE_DBCONFIG_DEFENSIVE = 1010,
      SQLITE_DBCONFIG_DQS_DML = 1013, SQLITE_DBCONFIG_DQS_DDL = 1014,
      SQLITE_DENY = 1, SQLITE_IGNORE = 2, SQLITE_UTF8 = 1, SQLITE_DETERMINISTIC = 0x800,
      SQLITE_DIRECTONLY = 0x80000
  }
  pub const SQLITE_PREPARE_PERSISTENT: c_uint = 1;
  #[link(name = "sqlite3")]
  unsafe extern "C" {
    pub fn sqlite3_open_v2(
      name: *const c_char,
      db: *mut *mut sqlite3,
      flags: c_int,
      vfs: *const c_char,
    ) -> c_int;
    pub fn sqlite3_close(db: *mut sqlite3) -> c_int;
    pub fn sqlite3_libversion() -> *const c_char;
    pub fn sqlite3_db_filename(db: *mut sqlite3, name: *const c_char) -> *const c_char;
    pub fn sqlite3_serialize(
      db: *mut sqlite3,
      schema: *const c_char,
      size: *mut i64,
      flags: c_uint,
    ) -> *mut u8;
    pub fn sqlite3_deserialize(
      db: *mut sqlite3,
      schema: *const c_char,
      data: *mut u8,
      size: i64,
      capacity: i64,
      flags: c_uint,
    ) -> c_int;
    pub fn sqlite3_malloc64(size: u64) -> *mut c_void;
    pub fn sqlite3_stmt_status(statement: *mut sqlite3_stmt, op: c_int, reset: c_int) -> c_int;
    pub fn sqlite3_errmsg(db: *mut sqlite3) -> *const c_char;
    pub fn sqlite3_errstr(code: c_int) -> *const c_char;
    pub fn sqlite3_extended_errcode(db: *mut sqlite3) -> c_int;
    pub fn sqlite3_busy_timeout(db: *mut sqlite3, ms: c_int) -> c_int;
    pub fn sqlite3_db_config(db: *mut sqlite3, op: c_int, ...) -> c_int;
    pub fn sqlite3_set_authorizer(
      db: *mut sqlite3,
      callback: Authorizer,
      data: *mut c_void,
    ) -> c_int;
    pub fn sqlite3_exec(
      db: *mut sqlite3,
      sql: *const c_char,
      callback: Callback,
      data: *mut c_void,
      error: *mut *mut c_char,
    ) -> c_int;
    pub fn sqlite3_get_autocommit(db: *mut sqlite3) -> c_int;
    pub fn sqlite3_changes64(db: *mut sqlite3) -> i64;
    pub fn sqlite3_last_insert_rowid(db: *mut sqlite3) -> i64;
    pub fn sqlite3_prepare_v2(
      db: *mut sqlite3,
      sql: *const c_char,
      size: c_int,
      statement: *mut *mut sqlite3_stmt,
      tail: *mut *const c_char,
    ) -> c_int;
    pub fn sqlite3_prepare_v3(
      db: *mut sqlite3,
      sql: *const c_char,
      size: c_int,
      flags: c_uint,
      statement: *mut *mut sqlite3_stmt,
      tail: *mut *const c_char,
    ) -> c_int;
    pub fn sqlite3_finalize(statement: *mut sqlite3_stmt) -> c_int;
    pub fn sqlite3_reset(statement: *mut sqlite3_stmt) -> c_int;
    pub fn sqlite3_step(statement: *mut sqlite3_stmt) -> c_int;
    pub fn sqlite3_clear_bindings(statement: *mut sqlite3_stmt) -> c_int;
    pub fn sqlite3_sql(statement: *mut sqlite3_stmt) -> *const c_char;
    pub fn sqlite3_expanded_sql(statement: *mut sqlite3_stmt) -> *mut c_char;
    pub fn sqlite3_free(data: *mut c_void);
    pub fn sqlite3_create_function_v2(
      db: *mut sqlite3,
      name: *const c_char,
      count: c_int,
      flags: c_int,
      data: *mut c_void,
      function: Option<unsafe extern "C" fn(*mut sqlite3_context, c_int, *mut *mut sqlite3_value)>,
      step: Option<unsafe extern "C" fn(*mut sqlite3_context, c_int, *mut *mut sqlite3_value)>,
      last: Option<unsafe extern "C" fn(*mut sqlite3_context)>,
      destroy: Destructor,
    ) -> c_int;
    pub fn sqlite3_user_data(context: *mut sqlite3_context) -> *mut c_void;
    pub fn sqlite3_aggregate_context(context: *mut sqlite3_context, size: c_int) -> *mut c_void;
    pub fn sqlite3_create_window_function(
      db: *mut sqlite3,
      name: *const c_char,
      count: c_int,
      flags: c_int,
      data: *mut c_void,
      step: Option<unsafe extern "C" fn(*mut sqlite3_context, c_int, *mut *mut sqlite3_value)>,
      last: Option<unsafe extern "C" fn(*mut sqlite3_context)>,
      value: Option<unsafe extern "C" fn(*mut sqlite3_context)>,
      inverse: Option<unsafe extern "C" fn(*mut sqlite3_context, c_int, *mut *mut sqlite3_value)>,
      destroy: Destructor,
    ) -> c_int;
    pub fn sqlite3_value_type(value: *mut sqlite3_value) -> c_int;
    pub fn sqlite3_value_int64(value: *mut sqlite3_value) -> i64;
    pub fn sqlite3_value_double(value: *mut sqlite3_value) -> f64;
    pub fn sqlite3_value_text(value: *mut sqlite3_value) -> *const u8;
    pub fn sqlite3_value_blob(value: *mut sqlite3_value) -> *const c_void;
    pub fn sqlite3_value_bytes(value: *mut sqlite3_value) -> c_int;
    pub fn sqlite3_result_null(context: *mut sqlite3_context);
    pub fn sqlite3_result_int64(context: *mut sqlite3_context, value: i64);
    pub fn sqlite3_result_double(context: *mut sqlite3_context, value: f64);
    pub fn sqlite3_result_text(
      context: *mut sqlite3_context,
      text: *const c_char,
      size: c_int,
      destructor: Destructor,
    );
    pub fn sqlite3_result_blob(
      context: *mut sqlite3_context,
      data: *const c_void,
      size: c_int,
      destructor: Destructor,
    );
    pub fn sqlite3_result_error(context: *mut sqlite3_context, message: *const c_char, size: c_int);
    pub fn sqlite3_bind_parameter_count(statement: *mut sqlite3_stmt) -> c_int;
    pub fn sqlite3_bind_parameter_name(statement: *mut sqlite3_stmt, index: c_int)
    -> *const c_char;
    pub fn sqlite3_bind_null(statement: *mut sqlite3_stmt, index: c_int) -> c_int;
    pub fn sqlite3_bind_int64(statement: *mut sqlite3_stmt, index: c_int, value: i64) -> c_int;
    pub fn sqlite3_bind_double(statement: *mut sqlite3_stmt, index: c_int, value: f64) -> c_int;
    pub fn sqlite3_bind_text(
      statement: *mut sqlite3_stmt,
      index: c_int,
      value: *const c_char,
      size: c_int,
      free: Destructor,
    ) -> c_int;
    pub fn sqlite3_bind_blob(
      statement: *mut sqlite3_stmt,
      index: c_int,
      value: *const c_void,
      size: c_int,
      free: Destructor,
    ) -> c_int;
    pub fn sqlite3_column_count(statement: *mut sqlite3_stmt) -> c_int;
    pub fn sqlite3_column_type(statement: *mut sqlite3_stmt, index: c_int) -> c_int;
    pub fn sqlite3_column_name(statement: *mut sqlite3_stmt, index: c_int) -> *const c_char;
    pub fn sqlite3_column_decltype(statement: *mut sqlite3_stmt, index: c_int) -> *const c_char;
    pub fn sqlite3_column_database_name(
      statement: *mut sqlite3_stmt,
      index: c_int,
    ) -> *const c_char;
    pub fn sqlite3_column_table_name(statement: *mut sqlite3_stmt, index: c_int) -> *const c_char;
    pub fn sqlite3_column_origin_name(statement: *mut sqlite3_stmt, index: c_int) -> *const c_char;
    pub fn sqlite3_column_int64(statement: *mut sqlite3_stmt, index: c_int) -> i64;
    pub fn sqlite3_column_double(statement: *mut sqlite3_stmt, index: c_int) -> f64;
    pub fn sqlite3_column_text(statement: *mut sqlite3_stmt, index: c_int) -> *const u8;
    pub fn sqlite3_column_blob(statement: *mut sqlite3_stmt, index: c_int) -> *const c_void;
    pub fn sqlite3_column_bytes(statement: *mut sqlite3_stmt, index: c_int) -> c_int;
    pub fn sqlite3_backup_init(
      target: *mut sqlite3,
      target_name: *const c_char,
      source: *mut sqlite3,
      source_name: *const c_char,
    ) -> *mut sqlite3_backup;
    pub fn sqlite3_backup_step(backup: *mut sqlite3_backup, pages: c_int) -> c_int;
    pub fn sqlite3_backup_finish(backup: *mut sqlite3_backup) -> c_int;
    pub fn sqlite3_backup_remaining(backup: *mut sqlite3_backup) -> c_int;
    pub fn sqlite3_backup_pagecount(backup: *mut sqlite3_backup) -> c_int;
  }
}

pub(crate) type AuthorizerCallback = Rc<dyn Fn(u64, i32, [Option<String>; 4]) -> Result<i32>>;
struct Authorization {
  database: u64,
  callback: AuthorizerCallback,
}
unsafe extern "C" fn authorize(
  data: *mut std::ffi::c_void,
  action: i32,
  a: *const std::ffi::c_char,
  b: *const std::ffi::c_char,
  c: *const std::ffi::c_char,
  d: *const std::ffi::c_char,
) -> i32 {
  std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
    let data = unsafe { &*(data as *const Authorization) };
    let values = [a, b, c, d].map(|value| {
      if value.is_null() {
        None
      } else {
        Some(
          unsafe { CStr::from_ptr(value) }
            .to_string_lossy()
            .into_owned(),
        )
      }
    });
    (data.callback)(data.database, action, values)
      .ok()
      .filter(|value| {
        matches!(
          *value,
          ffi::SQLITE_OK | ffi::SQLITE_DENY | ffi::SQLITE_IGNORE
        )
      })
      .unwrap_or(ffi::SQLITE_DENY)
  }))
  .unwrap_or(ffi::SQLITE_DENY)
}

// Calls a JavaScript function with the function id and the arguments, as JSON both ways.
pub(crate) type FunctionCallback = Rc<dyn Fn(u64, String) -> Result<String>>;
struct Function {
  id: u64,
  callback: FunctionCallback,
}
unsafe extern "C" fn drop_function(data: *mut std::ffi::c_void) {
  drop(unsafe { Box::from_raw(data.cast::<Function>()) });
}
// Integers go as text and blobs as base64, so they keep all of their bits through JSON.
unsafe fn arguments(count: std::ffi::c_int, values: *mut *mut ffi::sqlite3_value) -> Value {
  use base64::{Engine as _, engine::general_purpose::STANDARD as base64};
  (0..count.max(0) as usize)
    .map(|index| unsafe {
      let value = *values.add(index);
      let bytes = |data: *const u8| {
        let size = ffi::sqlite3_value_bytes(value).max(0) as usize;
        if data.is_null() {
          &[][..]
        } else {
          std::slice::from_raw_parts(data, size)
        }
      };
      match ffi::sqlite3_value_type(value) {
        ffi::SQLITE_INTEGER => json!({"integer": ffi::sqlite3_value_int64(value).to_string()}),
        ffi::SQLITE_FLOAT => {
          let number = ffi::sqlite3_value_double(value);
          if number.is_finite() {
            json!(number)
          } else {
            json!({"real": number.to_string()})
          }
        }
        ffi::SQLITE_TEXT => json!(String::from_utf8_lossy(bytes(ffi::sqlite3_value_text(
          value
        )))),
        ffi::SQLITE_BLOB => {
          json!({"base64": base64.encode(bytes(ffi::sqlite3_value_blob(value).cast()))})
        }
        _ => Value::Null,
      }
    })
    .collect()
}
// Calls the JavaScript side and sets the result, or only an error for the steps of an aggregate.
// `{"error": message}` fails the call.
unsafe fn run(context: *mut ffi::sqlite3_context, payload: impl FnOnce() -> Value, step: bool) {
  use base64::{Engine as _, engine::general_purpose::STANDARD as base64};
  let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<Value> {
    let function = unsafe { &*ffi::sqlite3_user_data(context).cast::<Function>() };
    Ok(serde_json::from_str(&(function.callback)(
      function.id,
      serde_json::to_string(&payload())?,
    )?)?)
  }));
  let fail = |message: &str| unsafe {
    ffi::sqlite3_result_error(context, message.as_ptr().cast(), message.len() as _)
  };
  unsafe {
    match result {
      Ok(Ok(value)) if step => {
        if let Some(message) = value["error"].as_str() {
          fail(message);
        }
      }
      Ok(Ok(Value::Null)) => ffi::sqlite3_result_null(context),
      Ok(Ok(Value::Number(number))) => {
        ffi::sqlite3_result_double(context, number.as_f64().unwrap_or_default())
      }
      Ok(Ok(Value::String(text))) => ffi::sqlite3_result_text(
        context,
        text.as_ptr().cast(),
        text.len() as _,
        ffi::SQLITE_TRANSIENT(),
      ),
      Ok(Ok(value)) => {
        if let Some(integer) = value["integer"].as_str().and_then(|text| text.parse().ok()) {
          ffi::sqlite3_result_int64(context, integer);
        } else if let Some(real) = value["real"].as_str().and_then(|text| text.parse().ok()) {
          ffi::sqlite3_result_double(context, real);
        } else if let Some(data) = value["base64"]
          .as_str()
          .and_then(|text| base64.decode(text).ok())
        {
          ffi::sqlite3_result_blob(
            context,
            data.as_ptr().cast(),
            data.len() as _,
            ffi::SQLITE_TRANSIENT(),
          );
        } else {
          fail(
            value["error"]
              .as_str()
              .unwrap_or("User-defined function failed"),
          );
        }
      }
      Ok(Err(error)) => fail(&error.to_string()),
      Err(_) => fail("User-defined function failed"),
    }
  }
}
unsafe extern "C" fn call_function(
  context: *mut ffi::sqlite3_context,
  count: std::ffi::c_int,
  values: *mut *mut ffi::sqlite3_value,
) {
  unsafe { run(context, || arguments(count, values), false) };
}
// Each group of an aggregate gets a key in its aggregate context. Key 0 is a group without rows.
unsafe fn group(context: *mut ffi::sqlite3_context, create: bool) -> u64 {
  static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
  let slot =
    unsafe { ffi::sqlite3_aggregate_context(context, if create { 8 } else { 0 }) }.cast::<u64>();
  if slot.is_null() {
    return 0;
  }
  unsafe {
    if *slot == 0 {
      *slot = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    }
    *slot
  }
}
unsafe extern "C" fn aggregate_step(
  context: *mut ffi::sqlite3_context,
  count: std::ffi::c_int,
  values: *mut *mut ffi::sqlite3_value,
) {
  unsafe {
    run(
      context,
      || json!({"op": "step", "key": group(context, true), "args": arguments(count, values)}),
      true,
    )
  };
}
unsafe extern "C" fn aggregate_inverse(
  context: *mut ffi::sqlite3_context,
  count: std::ffi::c_int,
  values: *mut *mut ffi::sqlite3_value,
) {
  unsafe {
    run(
      context,
      || json!({"op": "inverse", "key": group(context, true), "args": arguments(count, values)}),
      true,
    )
  };
}
unsafe extern "C" fn aggregate_value(context: *mut ffi::sqlite3_context) {
  unsafe {
    run(
      context,
      || json!({"op": "value", "key": group(context, true)}),
      false,
    )
  };
}
unsafe extern "C" fn aggregate_final(context: *mut ffi::sqlite3_context) {
  unsafe {
    run(
      context,
      || json!({"op": "final", "key": group(context, false)}),
      false,
    )
  };
}

struct Backup {
  raw: *mut ffi::sqlite3_backup,
  _destination: Database,
  source: u64,
}
impl Drop for Backup {
  fn drop(&mut self) {
    unsafe {
      ffi::sqlite3_backup_finish(self.raw);
    }
  }
}

struct Database(*mut ffi::sqlite3);

impl Database {
  fn check(&self, code: i32) -> Result<()> {
    if matches!(code, ffi::SQLITE_OK | ffi::SQLITE_ROW | ffi::SQLITE_DONE) {
      return Ok(());
    }
    // sqlite.js splits the message at U+0001 into message, errcode and errstr.
    let code = unsafe { ffi::sqlite3_extended_errcode(self.0) };
    bail!(
      "{}\u{1}{code}\u{1}{}",
      unsafe { CStr::from_ptr(ffi::sqlite3_errmsg(self.0)) }.to_string_lossy(),
      unsafe { CStr::from_ptr(ffi::sqlite3_errstr(code)) }.to_string_lossy()
    )
  }
}

impl Drop for Database {
  fn drop(&mut self) {
    unsafe {
      ffi::sqlite3_close(self.0);
    }
  }
}

struct Statement {
  raw: *mut ffi::sqlite3_stmt,
  database: u64,
}

impl Drop for Statement {
  fn drop(&mut self) {
    unsafe {
      ffi::sqlite3_finalize(self.raw);
    }
  }
}

// Fields drop in order: backups and statements before their databases.
#[derive(Default)]
pub(crate) struct State {
  backups: HashMap<u64, Backup>,
  statements: HashMap<u64, Statement>,
  databases: HashMap<u64, Database>,
  authorizers: HashMap<u64, Box<Authorization>>,
  authorizer_callback: Option<AuthorizerCallback>,
  function_callback: Option<FunctionCallback>,
  next_id: u64,
}

impl State {
  pub(crate) fn set_authorizer_callback(&mut self, callback: AuthorizerCallback) {
    self.authorizer_callback = Some(callback);
  }
  pub(crate) fn set_function_callback(&mut self, callback: FunctionCallback) {
    self.function_callback = Some(callback);
  }
  pub(crate) fn call(&mut self, role: Role, op: &str, args: &Value) -> Result<Value> {
    ensure!(
      !matches!(role, Role::Renderer(_)),
      "SQLite is unavailable in page scripts"
    );
    // Handles belong to this JSC context. Statements must be finalized before their database closes.
    unsafe {
      if op == "sqlite.open" {
        let path = CString::new(args[0].as_str().context("Expected database path")?)?;
        let options = &args[1];
        let flags = if options["readOnly"] == true {
          ffi::SQLITE_OPEN_READONLY
        } else {
          ffi::SQLITE_OPEN_READWRITE | ffi::SQLITE_OPEN_CREATE
        };
        let mut raw = ptr::null_mut();
        let code = ffi::sqlite3_open_v2(
          path.as_ptr(),
          &mut raw,
          flags | ffi::SQLITE_OPEN_NOMUTEX,
          ptr::null(),
        );
        ensure!(!raw.is_null(), "Cannot allocate SQLite database");
        let database = Database(raw);
        database.check(code)?;
        database.check(ffi::sqlite3_busy_timeout(
          raw,
          options["timeout"].as_i64().unwrap_or(0).try_into()?,
        ))?;
        for (setting, enabled) in [
          (
            ffi::SQLITE_DBCONFIG_ENABLE_FKEY,
            options["enableForeignKeyConstraints"] != false,
          ),
          (
            ffi::SQLITE_DBCONFIG_DQS_DML,
            options["enableDoubleQuotedStringLiterals"] == true,
          ),
          (
            ffi::SQLITE_DBCONFIG_DQS_DDL,
            options["enableDoubleQuotedStringLiterals"] == true,
          ),
          (
            ffi::SQLITE_DBCONFIG_DEFENSIVE,
            options["defensive"] != false,
          ),
        ] {
          database.check(ffi::sqlite3_db_config(
            raw,
            setting,
            i32::from(enabled),
            ptr::null_mut::<i32>(),
          ))?;
        }
        // The macOS SQLite turns recursive triggers on by default, and Node's doesn't.
        database.check(ffi::sqlite3_exec(
          raw,
          c"PRAGMA recursive_triggers = OFF".as_ptr(),
          None,
          ptr::null_mut(),
          ptr::null_mut(),
        ))?;
        self.next_id += 1;
        self.databases.insert(self.next_id, database);
        return Ok(json!(self.next_id));
      }
      let id = args[0].as_u64().context("Invalid SQLite handle")?;
      if op == "sqlite.backup.step" {
        let backup = self.backups.get(&id).context("Backup is closed")?;
        let pages = i32::try_from(args[1].as_i64().unwrap_or(100))?;
        ensure!(pages > 0, "Backup page count must be positive");
        let code = ffi::sqlite3_backup_step(backup.raw, pages);
        ensure!(
          matches!(
            code,
            ffi::SQLITE_OK | ffi::SQLITE_DONE | ffi::SQLITE_BUSY | ffi::SQLITE_LOCKED
          ),
          "SQLite backup failed: {code}"
        );
        return Ok(
          json!({"done":code == ffi::SQLITE_DONE,"remainingPages":ffi::sqlite3_backup_remaining(backup.raw),"totalPages":ffi::sqlite3_backup_pagecount(backup.raw)}),
        );
      }
      if op == "sqlite.backup.finish" {
        self.backups.remove(&id);
        return Ok(Value::Null);
      }
      if matches!(op, "sqlite.close" | "sqlite.releaseDatabase") {
        ensure!(
          op == "sqlite.releaseDatabase" || self.databases.contains_key(&id),
          "Database is not open"
        );
        self
          .statements
          .retain(|_, statement| statement.database != id);
        self.backups.retain(|_, backup| backup.source != id);
        self.databases.remove(&id);
        self.authorizers.remove(&id);
        return Ok(Value::Null);
      }
      if op == "sqlite.authorizer" {
        let database = self.databases.get(&id).context("Database is not open")?;
        if args[1] == true {
          let mut authorization = Box::new(Authorization {
            database: id,
            callback: self
              .authorizer_callback
              .clone()
              .context("SQLite authorizer bridge is unavailable")?,
          });
          database.check(ffi::sqlite3_set_authorizer(
            database.0,
            Some(authorize),
            (&mut *authorization as *mut Authorization).cast(),
          ))?;
          self.authorizers.insert(id, authorization);
        } else {
          database.check(ffi::sqlite3_set_authorizer(
            database.0,
            None,
            ptr::null_mut(),
          ))?;
          self.authorizers.remove(&id);
        }
        return Ok(Value::Null);
      }
      if op == "sqlite.backup.start" {
        let source = self.databases.get(&id).context("Database is not open")?;
        let path = CString::new(args[1].as_str().context("Expected backup path")?)?;
        let mut raw = ptr::null_mut();
        let code = ffi::sqlite3_open_v2(
          path.as_ptr(),
          &mut raw,
          ffi::SQLITE_OPEN_READWRITE | ffi::SQLITE_OPEN_CREATE | ffi::SQLITE_OPEN_NOMUTEX,
          ptr::null(),
        );
        ensure!(!raw.is_null(), "Cannot open backup database");
        let destination = Database(raw);
        destination.check(code)?;
        let source_name = CString::new(args[2].as_str().unwrap_or("main"))?;
        let target_name = CString::new(args[3].as_str().unwrap_or("main"))?;
        let raw = ffi::sqlite3_backup_init(
          destination.0,
          target_name.as_ptr(),
          source.0,
          source_name.as_ptr(),
        );
        ensure!(!raw.is_null(), "Cannot initialize SQLite backup");
        self.next_id += 1;
        self.backups.insert(
          self.next_id,
          Backup {
            raw,
            _destination: destination,
            source: id,
          },
        );
        return Ok(json!(self.next_id));
      }
      // A function or an aggregate of JavaScript: its name, id, argument count (-1 for any), deterministic, direct
      // only, and for an aggregate 1, or 2 when it has an inverse and is also a window function.
      if op == "sqlite.function" {
        let database = self.databases.get(&id).context("Database is not open")?;
        let name = CString::new(args[1].as_str().context("Expected function name")?)?;
        let function = Box::into_raw(Box::new(Function {
          id: args[2].as_u64().context("Expected function id")?,
          callback: self
            .function_callback
            .clone()
            .context("SQLite function bridge is unavailable")?,
        }))
        .cast();
        let count = args[3].as_i64().unwrap_or(-1).try_into()?;
        let flags = ffi::SQLITE_UTF8
          | if args[4] == true {
            ffi::SQLITE_DETERMINISTIC
          } else {
            0
          }
          | if args[5] == true {
            ffi::SQLITE_DIRECTONLY
          } else {
            0
          };
        // SQLite drops the function when it is replaced, when the call fails, and when the database closes.
        database.check(match args[6].as_u64() {
          Some(2) => ffi::sqlite3_create_window_function(
            database.0,
            name.as_ptr(),
            count,
            flags,
            function,
            Some(aggregate_step),
            Some(aggregate_final),
            Some(aggregate_value),
            Some(aggregate_inverse),
            Some(drop_function),
          ),
          Some(1) => ffi::sqlite3_create_function_v2(
            database.0,
            name.as_ptr(),
            count,
            flags,
            function,
            None,
            Some(aggregate_step),
            Some(aggregate_final),
            Some(drop_function),
          ),
          _ => ffi::sqlite3_create_function_v2(
            database.0,
            name.as_ptr(),
            count,
            flags,
            function,
            Some(call_function),
            None,
            None,
            Some(drop_function),
          ),
        })?;
        return Ok(Value::Null);
      }
      if matches!(
        op,
        "sqlite.location" | "sqlite.defensive" | "sqlite.serialize" | "sqlite.deserialize"
      ) {
        let database = self.databases.get(&id).context("Database is not open")?;
        let schema = CString::new(args[1].as_str().unwrap_or("main"))?;
        return match op {
          "sqlite.location" => {
            let name = ffi::sqlite3_db_filename(database.0, schema.as_ptr());
            // A database in memory has an empty name.
            Ok(if name.is_null() || *name == 0 {
              Value::Null
            } else {
              json!(CStr::from_ptr(name).to_string_lossy())
            })
          }
          "sqlite.defensive" => {
            database.check(ffi::sqlite3_db_config(
              database.0,
              ffi::SQLITE_DBCONFIG_DEFENSIVE,
              i32::from(args[2] == true),
              ptr::null_mut::<i32>(),
            ))?;
            Ok(Value::Null)
          }
          "sqlite.serialize" => {
            let mut size = 0;
            let data = ffi::sqlite3_serialize(database.0, schema.as_ptr(), &mut size, 0);
            if data.is_null() {
              ensure!(size == 0, "Cannot serialize the database");
              return Ok(crate::engine::payload::write(Vec::new()));
            }
            let bytes = std::slice::from_raw_parts(data, size as usize).to_vec();
            ffi::sqlite3_free(data.cast());
            Ok(crate::engine::payload::write(bytes))
          }
          _ => {
            let bytes = crate::node::bytes(&args[2])?;
            let data = ffi::sqlite3_malloc64(bytes.len().max(1) as u64).cast::<u8>();
            ensure!(!data.is_null(), "Cannot allocate the database");
            ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
            let size = bytes.len() as i64;
            // SQLite owns the copy (FREEONCLOSE) and can grow it (RESIZEABLE).
            database.check(ffi::sqlite3_deserialize(
              database.0,
              schema.as_ptr(),
              data,
              size,
              size,
              3,
            ))?;
            Ok(Value::Null)
          }
        };
      }
      if op == "sqlite.releaseStatement" {
        self.statements.remove(&id);
        return Ok(Value::Null);
      }
      if matches!(
        op,
        "sqlite.exec" | "sqlite.prepare" | "sqlite.isTransaction"
      ) {
        let database = self.databases.get(&id).context("Database is not open")?;
        if op == "sqlite.isTransaction" {
          return Ok(json!(ffi::sqlite3_get_autocommit(database.0) == 0));
        }
        let sql = CString::new(args[1].as_str().context("Expected SQL string")?)?;
        if op == "sqlite.exec" {
          database.check(ffi::sqlite3_exec(
            database.0,
            sql.as_ptr(),
            None,
            ptr::null_mut(),
            ptr::null_mut(),
          ))?;
          return Ok(Value::Null);
        }
        let mut raw = ptr::null_mut();
        let code = ffi::sqlite3_prepare_v2(database.0, sql.as_ptr(), -1, &mut raw, ptr::null_mut());
        let statement = Statement { raw, database: id };
        database.check(code)?;
        ensure!(!raw.is_null(), "SQL contains no statement");
        let parameters: Vec<_> = (1..=ffi::sqlite3_bind_parameter_count(raw))
          .map(|index| {
            let name = ffi::sqlite3_bind_parameter_name(raw, index);
            if name.is_null() {
              Value::Null
            } else {
              json!(CStr::from_ptr(name).to_string_lossy())
            }
          })
          .collect();
        let source = CStr::from_ptr(ffi::sqlite3_sql(raw))
          .to_string_lossy()
          .into_owned();
        self.next_id += 1;
        self.statements.insert(self.next_id, statement);
        return Ok(json!({"id": self.next_id, "parameters": parameters, "sourceSQL": source}));
      }
      let statement = self
        .statements
        .get(&id)
        .context("Statement is closed or its database is not open")?;
      let database = self
        .databases
        .get(&statement.database)
        .context("Database is not open")?;
      let raw = statement.raw;
      let bind = |bindings: &[Value]| -> Result<()> {
        ffi::sqlite3_reset(raw);
        ffi::sqlite3_clear_bindings(raw);
        for binding in bindings.chunks(3) {
          let [index, kind, value] = binding else {
            bail!("Invalid SQLite parameter");
          };
          let index: i32 = index
            .as_i64()
            .context("Invalid parameter index")?
            .try_into()?;
          let code = match kind.as_u64().context("Invalid parameter type")? {
            0 => ffi::sqlite3_bind_null(raw, index),
            1 => ffi::sqlite3_bind_int64(
              raw,
              index,
              value.as_str().context("Expected integer")?.parse()?,
            ),
            2 => ffi::sqlite3_bind_double(
              raw,
              index,
              match value.as_f64() {
                Some(value) => value,
                None => value.as_str().context("Expected number")?.parse()?,
              },
            ),
            3 => {
              let text = value.as_str().context("Expected string")?;
              ffi::sqlite3_bind_text(
                raw,
                index,
                text.as_ptr().cast(),
                text.len().try_into()?,
                ffi::SQLITE_TRANSIENT(),
              )
            }
            4 => {
              let bytes = crate::node::bytes(value)?;
              ffi::sqlite3_bind_blob(
                raw,
                index,
                bytes.as_ptr().cast(),
                bytes.len().try_into()?,
                ffi::SQLITE_TRANSIENT(),
              )
            }
            _ => bail!("Unsupported SQLite parameter type"),
          };
          database.check(code)?;
        }
        Ok(())
      };
      let rest = |from: usize| {
        args
          .as_array()
          .and_then(|args| args.get(from..))
          .unwrap_or_default()
      };
      match op {
        "sqlite.columns" => {
          let columns: Vec<_> = (0..ffi::sqlite3_column_count(raw)).map(|index| {
                        let text = |value: *const std::ffi::c_char| if value.is_null() { Value::Null } else { json!(CStr::from_ptr(value).to_string_lossy()) };
                        json!({"name":text(ffi::sqlite3_column_name(raw,index)),"column":text(ffi::sqlite3_column_origin_name(raw,index)),"table":text(ffi::sqlite3_column_table_name(raw,index)),"database":text(ffi::sqlite3_column_database_name(raw,index)),"type":text(ffi::sqlite3_column_decltype(raw,index))})
                    }).collect();
          Ok(json!(columns))
        }
        "sqlite.reset" => {
          database.check(ffi::sqlite3_reset(raw))?;
          Ok(Value::Null)
        }
        // A counter of sqlite3_stmt_status(), or no counter to reset them all.
        "sqlite.stat" => match args[1].as_i64() {
          Some(counter) => Ok(json!(ffi::sqlite3_stmt_status(raw, counter as i32, 0))),
          None => {
            for counter in [1, 2, 3, 4, 5, 6, 7, 8, 99] {
              ffi::sqlite3_stmt_status(raw, counter, 1);
            }
            Ok(Value::Null)
          }
        },
        "sqlite.expandedSQL" => {
          let text = ffi::sqlite3_expanded_sql(raw);
          ensure!(!text.is_null(), "Cannot expand SQL");
          let result = json!(CStr::from_ptr(text).to_string_lossy());
          ffi::sqlite3_free(text.cast());
          Ok(result)
        }
        "sqlite.run" => {
          bind(rest(1))?;
          let code = ffi::sqlite3_step(raw);
          let result = database.check(code);
          let reset = ffi::sqlite3_reset(raw);
          result?;
          database.check(reset)?;
          let number = |value: i64| {
            if value.unsigned_abs() < 1 << 53 {
              json!(value)
            } else {
              json!(value.to_string())
            }
          };
          Ok(json!([
            number(ffi::sqlite3_changes64(database.0)),
            number(ffi::sqlite3_last_insert_rowid(database.0)),
          ]))
        }
        "sqlite.rows" => {
          let mode = args[1].as_str().context("Expected query mode")?;
          let bigints = args[2] == true;
          if args[3] == true {
            bind(rest(4))?;
          }
          // The rows go to JavaScript as JSON text, written here without a Value tree.
          let result = (|| -> Result<(Value, usize)> {
            use std::io::Write;
            let mut code = ffi::sqlite3_step(raw);
            database.check(code)?;
            let count = ffi::sqlite3_column_count(raw);
            let mut out = b"{\"columns\":[".to_vec();
            for index in 0..count {
              if index > 0 {
                out.push(b',');
              }
              serde_json::to_writer(
                &mut out,
                &CStr::from_ptr(ffi::sqlite3_column_name(raw, index)).to_string_lossy(),
              )?;
            }
            out.extend_from_slice(b"],\"rows\":[");
            let (mut rows, mut blobs) = (0, Vec::new());
            while code == ffi::SQLITE_ROW {
              out.extend_from_slice(if rows > 0 { b",[" } else { b"[" });
              let mut markers = Vec::new();
              for index in 0..count {
                if index > 0 {
                  out.push(b',');
                }
                match ffi::sqlite3_column_type(raw, index) {
                  ffi::SQLITE_NULL => out.extend_from_slice(b"null"),
                  ffi::SQLITE_INTEGER => {
                    let value = ffi::sqlite3_column_int64(raw, index);
                    if !bigints && value.unsigned_abs() < 1 << 53 {
                      write!(out, "{value}")?;
                    } else {
                      write!(out, "{{\"integer\":\"{value}\"}}")?;
                    }
                  }
                  ffi::SQLITE_FLOAT => {
                    let value = ffi::sqlite3_column_double(raw, index);
                    if value.is_finite() {
                      serde_json::to_writer(&mut out, &value)?;
                    } else {
                      write!(out, "{{\"real\":\"{value}\"}}")?;
                    }
                  }
                  kind @ (ffi::SQLITE_TEXT | ffi::SQLITE_BLOB) => {
                    let text = kind == ffi::SQLITE_TEXT;
                    let data = if text {
                      ffi::sqlite3_column_text(raw, index)
                    } else {
                      ffi::sqlite3_column_blob(raw, index).cast()
                    };
                    let size = ffi::sqlite3_column_bytes(raw, index) as usize;
                    ensure!(!data.is_null() || size == 0, "Cannot read SQLite value");
                    let bytes = if size == 0 {
                      &[]
                    } else {
                      std::slice::from_raw_parts(data, size)
                    };
                    if text {
                      serde_json::to_writer(&mut out, &String::from_utf8_lossy(bytes))?;
                    } else {
                      let marker = json!({"blob": crate::engine::payload::write(bytes.to_vec())});
                      serde_json::to_writer(&mut out, &marker)?;
                      markers.resize(index as usize, Value::Null);
                      markers.push(marker);
                    }
                  }
                  _ => bail!("Unsupported SQLite value"),
                }
              }
              out.push(b']');
              if !markers.is_empty() {
                blobs.resize(rows, Value::Null);
                blobs.push(Value::Array(markers));
              }
              rows += 1;
              if mode != "all" {
                break;
              }
              code = ffi::sqlite3_step(raw);
              database.check(code)?;
            }
            out.extend_from_slice(b"]}");
            let tree = if blobs.is_empty() {
              Value::Null
            } else {
              json!({"rows": blobs})
            };
            Ok((
              crate::engine::payload::raw(String::from_utf8(out)?, tree),
              rows,
            ))
          })();
          let reset = if mode != "next" || result.as_ref().map_or(true, |(_, rows)| *rows == 0) {
            ffi::sqlite3_reset(raw)
          } else {
            ffi::SQLITE_OK
          };
          let (value, _) = result?;
          database.check(reset)?;
          Ok(value)
        }
        _ => bail!("Unsupported SQLite operation: {op}"),
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn renderer_cannot_open_or_access_databases() {
    let mut state = State::default();
    for op in [
      "sqlite.open",
      "sqlite.prepare",
      "sqlite.rows",
      "sqlite.close",
    ] {
      assert!(
        state
          .call(Role::Renderer(1), op, &json!([":memory:"]))
          .unwrap_err()
          .to_string()
          .contains("unavailable in page scripts")
      );
    }
  }
}
