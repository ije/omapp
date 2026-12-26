pub(super) mod indexeddb;
pub(crate) use indexeddb::settle;

use crate::node::sqlite::ffi as sql;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
  cell::RefCell,
  collections::{BTreeMap, HashMap},
  ffi::{CStr, CString},
  path::PathBuf,
  ptr,
  sync::{Arc, Mutex, OnceLock, atomic::AtomicBool},
};

struct Database(
  *mut sql::sqlite3,
  RefCell<HashMap<String, *mut sql::sqlite3_stmt>>,
);
impl Drop for Database {
  fn drop(&mut self) {
    unsafe {
      for &statement in self.1.get_mut().values() {
        sql::sqlite3_finalize(statement);
      }
      sql::sqlite3_close(self.0);
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn local_quota_tracks_updates_and_multiple_connections() {
    let directory = tempfile::tempdir().unwrap();
    let mut first = State {
      path: directory.path().join("browser.sqlite"),
      ..State::default()
    };
    let mut second = State {
      path: first.path.clone(),
      ..State::default()
    };
    let value = "é".repeat((5 * 1024 * 1024 - 2) / 2);
    first.call("local.set", &json!(["é", value])).unwrap();
    assert!(
      second
        .call("local.set", &json!(["x", "x"]))
        .unwrap_err()
        .to_string()
        .contains("QuotaExceededError")
    );
    assert_eq!(
      second.call("local.get", &json!(["x"])).unwrap(),
      Value::Null
    );
    first.call("local.set", &json!(["é", "small"])).unwrap();
    second.call("local.set", &json!(["x", "x"])).unwrap();
    first.call("local.remove", &json!(["é"])).unwrap();
    let db = first.local_database.as_ref().unwrap();
    assert_eq!(
      db.query("SELECT bytes FROM local_size", &[]).unwrap()[0][0].as_deref(),
      Some("2")
    );
    second.call("local.clear", &json!([])).unwrap();
    assert_eq!(
      db.query("SELECT bytes FROM local_size", &[]).unwrap()[0][0].as_deref(),
      Some("0")
    );
  }

  #[test]
  fn local_values_cache_stays_small_on_writes() {
    let directory = tempfile::tempdir().unwrap();
    let mut state = State {
      path: directory.path().join("browser.sqlite"),
      ..State::default()
    };
    for index in 0..5000 {
      let key = format!("k{index}");
      state.call("local.set", &json!([key, "v"])).unwrap();
      state.call("local.remove", &json!([key])).unwrap();
    }
    assert!(state.values.len() <= 4096);
    assert_eq!(state.call("local.length", &json!([])).unwrap(), json!(0));
  }

  #[test]
  fn local_values_cache_sees_other_connections() {
    let directory = tempfile::tempdir().unwrap();
    let mut first = State {
      path: directory.path().join("browser.sqlite"),
      ..State::default()
    };
    let mut second = State {
      path: first.path.clone(),
      ..State::default()
    };
    assert_eq!(first.call("local.get", &json!(["k"])).unwrap(), Value::Null);
    assert_eq!(first.call("local.keys", &json!([])).unwrap(), json!([]));
    second.call("local.set", &json!(["k", "1"])).unwrap();
    assert_eq!(first.call("local.get", &json!(["k"])).unwrap(), json!("1"));
    assert_eq!(first.call("local.keys", &json!([])).unwrap(), json!(["k"]));
    first.call("local.set", &json!(["j", "2"])).unwrap();
    first.call("local.remove", &json!(["k"])).unwrap();
    assert_eq!(first.call("local.keys", &json!([])).unwrap(), json!(["j"]));
    assert_eq!(
      second.call("local.get", &json!(["k"])).unwrap(),
      Value::Null
    );
    second.call("local.clear", &json!([])).unwrap();
    assert_eq!(first.call("local.get", &json!(["j"])).unwrap(), Value::Null);
    assert_eq!(first.call("local.length", &json!([])).unwrap(), json!(0));
  }
}
impl Database {
  fn open(path: &std::path::Path) -> Result<Self> {
    let mut raw = ptr::null_mut();
    let path = CString::new(path.to_string_lossy().as_bytes())?;
    let code = unsafe {
      sql::sqlite3_open_v2(
        path.as_ptr(),
        &mut raw,
        sql::SQLITE_OPEN_READWRITE | sql::SQLITE_OPEN_CREATE | sql::SQLITE_OPEN_FULLMUTEX,
        ptr::null(),
      )
    };
    ensure!(!raw.is_null(), "Cannot allocate browser storage");
    let db = Self(raw, RefCell::default());
    ensure!(code == sql::SQLITE_OK, "Cannot open browser storage");
    Ok(db)
  }
  fn query(&self, source: &str, parameters: &[&str]) -> Result<Vec<Vec<Option<String>>>> {
    // A cached statement holds its read lock and bound values until it is reset.
    struct Statement(*mut sql::sqlite3_stmt);
    impl Drop for Statement {
      fn drop(&mut self) {
        unsafe {
          sql::sqlite3_reset(self.0);
          sql::sqlite3_clear_bindings(self.0);
        }
      }
    }
    let cached = self.1.borrow().get(source).copied();
    let statement = Statement(match cached {
      Some(statement) => statement,
      None => {
        let text = CString::new(source)?;
        let mut raw = ptr::null_mut();
        let code = unsafe {
          sql::sqlite3_prepare_v3(
            self.0,
            text.as_ptr(),
            -1,
            sql::SQLITE_PREPARE_PERSISTENT,
            &mut raw,
            ptr::null_mut(),
          )
        };
        ensure!(
          code == sql::SQLITE_OK && !raw.is_null(),
          "{}",
          unsafe { CStr::from_ptr(sql::sqlite3_errmsg(self.0)) }.to_string_lossy()
        );
        self.1.borrow_mut().insert(source.to_owned(), raw);
        raw
      }
    });
    let mut rows = Vec::new();
    for (index, value) in parameters.iter().enumerate() {
      ensure!(
        unsafe {
          sql::sqlite3_bind_text(
            statement.0,
            index as i32 + 1,
            value.as_ptr().cast(),
            i32::try_from(value.len())?,
            sql::SQLITE_TRANSIENT(),
          )
        } == sql::SQLITE_OK,
        "Cannot bind browser storage value"
      );
    }
    loop {
      let code = unsafe { sql::sqlite3_step(statement.0) };
      if code == sql::SQLITE_DONE {
        break;
      }
      ensure!(
        code == sql::SQLITE_ROW,
        "{}",
        unsafe { CStr::from_ptr(sql::sqlite3_errmsg(self.0)) }.to_string_lossy()
      );
      let row = (0..unsafe { sql::sqlite3_column_count(statement.0) })
        .map(|index| unsafe {
          if sql::sqlite3_column_type(statement.0, index) == sql::SQLITE_NULL {
            None
          } else {
            let data = sql::sqlite3_column_text(statement.0, index);
            let size = sql::sqlite3_column_bytes(statement.0, index) as usize;
            Some(String::from_utf8_lossy(std::slice::from_raw_parts(data, size)).into_owned())
          }
        })
        .collect();
      rows.push(row);
    }
    Ok(rows)
  }
}

type SessionKey = (String, u64);
type Session = (usize, BTreeMap<String, String>);
static SESSIONS: OnceLock<Mutex<HashMap<SessionKey, Session>>> = OnceLock::new();
// The contexts with a `storage` listener: an ID, the app namespace, the window, the events not yet read and the
// flag that tells the context to read them.
type Listener = (
  u64,
  String,
  u64,
  crate::engine::Waker,
  Vec<Value>,
  Arc<AtomicBool>,
);
static LISTENERS: Mutex<Vec<Listener>> = Mutex::new(Vec::new());
static NEXT_LISTENER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
// Counts the writes of Web Storage in the process. Contexts read it with no host call to keep their caches.
pub(crate) static WRITES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub(crate) unsafe extern "C" fn release_writes(_: *mut std::ffi::c_void, _: *mut std::ffi::c_void) {
}
// Serialize journal-mode changes: SQLite ignores the busy timeout for them, and windows open databases on
// separate threads.
static SETUP: Mutex<()> = Mutex::new(());
#[derive(Default)]
pub(crate) struct State {
  namespace: String,
  window: u64,
  local_database: Option<Database>,
  pub(crate) path: PathBuf,
  // Cached by `PRAGMA data_version`, which moves only for the commits of other connections.
  version: Option<String>,
  keys: Option<Vec<String>>,
  values: HashMap<String, Option<String>>,
  listener: Listening,
  events: Arc<AtomicBool>,
}

// The ID of the `storage` listener of a context, or 0. The context stops listening when its state drops.
#[derive(Default)]
struct Listening(u64);
impl Drop for Listening {
  fn drop(&mut self) {
    if self.0 != 0 {
      listeners().retain(|listener| listener.0 != self.0);
    }
  }
}

fn listeners() -> std::sync::MutexGuard<'static, Vec<Listener>> {
  LISTENERS
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) fn forget(window: u64) {
  if let Some(sessions) = SESSIONS.get()
    && let Ok(mut sessions) = sessions.lock()
  {
    sessions.retain(|(_, id), _| *id != window);
  }
}
impl State {
  pub(crate) fn new(events: Arc<AtomicBool>) -> Self {
    Self {
      events,
      ..Default::default()
    }
  }

  pub(crate) fn configure(&mut self, namespace: &str, window: Option<u64>) {
    self.namespace = ring::digest::digest(&ring::digest::SHA256, namespace.as_bytes())
      .as_ref()
      .iter()
      .map(|byte| format!("{byte:02x}"))
      .collect();
    self.window = window.unwrap_or(0);
    let root = std::env::var_os("OMAPP_DATA_DIR")
      .map(PathBuf::from)
      .unwrap_or_else(|| {
        if cfg!(target_os = "windows") {
          return PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("omapp");
        }
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        if cfg!(target_os = "macos") {
          home.join("Library/Application Support/omapp")
        } else {
          std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/share"))
            .join("omapp")
        }
      });
    self.path = root.join(&self.namespace).join("browser.sqlite");
  }
  pub(crate) fn call(&mut self, op: &str, args: &Value) -> Result<Value> {
    let result = self.run(op, args);
    if result.is_ok()
      && matches!(
        op,
        "local.set"
          | "local.remove"
          | "local.clear"
          | "session.set"
          | "session.remove"
          | "session.clear"
      )
    {
      WRITES.fetch_add(1, std::sync::atomic::Ordering::Release);
    }
    result
  }

  fn run(&mut self, op: &str, args: &Value) -> Result<Value> {
    if let Some(op) = op.strip_prefix("session.") {
      let mut sessions = SESSIONS
        .get_or_init(Mutex::default)
        .lock()
        .map_err(|_| anyhow::anyhow!("Session storage lock failed"))?;
      let (size, values) = sessions
        .entry((self.namespace.clone(), self.window))
        .or_default();
      let key = args[0].as_str().unwrap_or("");
      return match op {
        "get" => Ok(json!(values.get(key))),
        "keys" => Ok(json!(values.keys().collect::<Vec<_>>())),
        "length" => Ok(json!(values.len())),
        "key" => Ok(json!(
          args[0]
            .as_u64()
            .and_then(|index| values.keys().nth(index as usize))
        )),
        "set" => {
          let value = args[1].as_str().context("Expected storage value")?;
          let old = values.get(key).map_or(0, |old| key.len() + old.len());
          ensure!(
            *size - old + key.len() + value.len() <= 5 << 20,
            "QuotaExceededError: sessionStorage is full"
          );
          *size = *size - old + key.len() + value.len();
          values.insert(key.to_owned(), value.to_owned());
          Ok(Value::Null)
        }
        "remove" => {
          if let Some(old) = values.remove(key) {
            *size -= key.len() + old.len();
          }
          Ok(Value::Null)
        }
        "clear" => {
          *size = 0;
          values.clear();
          Ok(Value::Null)
        }
        _ => bail!("Unknown session storage operation"),
      };
    }
    let open = |file: &str, setup: &CStr| -> Result<Database> {
      let _setup = SETUP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
      ensure!(
        !self.path.as_os_str().is_empty(),
        "Browser storage namespace is not configured"
      );
      let folder = self.path.parent().unwrap();
      std::fs::create_dir_all(folder)?;
      #[cfg(unix)]
      {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
      }
      let database = Database::open(&self.path.with_file_name(file))?;
      unsafe { sql::sqlite3_busy_timeout(database.0, 1000) };
      ensure!(
        unsafe {
          sql::sqlite3_exec(
            database.0,
            setup.as_ptr(),
            None,
            ptr::null_mut(),
            ptr::null_mut(),
          )
        } == sql::SQLITE_OK,
        "{}",
        unsafe { CStr::from_ptr(sql::sqlite3_errmsg(database.0)) }.to_string_lossy()
      );
      Ok(database)
    };
    if let Some(op) = op.strip_prefix("local.") {
      if matches!(op, "listen" | "events") {
        let mut listeners = listeners();
        let own = listeners
          .iter()
          .position(|listener| listener.0 == self.listener.0);
        if op == "events" {
          return Ok(json!(
            own
              .map(|own| std::mem::take(&mut listeners[own].4))
              .unwrap_or_default()
          ));
        }
        match (args[0] == true, own) {
          (true, None) => {
            self.listener.0 = NEXT_LISTENER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            listeners.push((
              self.listener.0,
              self.namespace.clone(),
              self.window,
              crate::engine::Waker::current(),
              Vec::new(),
              self.events.clone(),
            ));
          }
          (false, Some(own)) => {
            listeners.swap_remove(own);
            self.listener.0 = 0;
          }
          _ => {}
        }
        return Ok(Value::Null);
      }
      if self.local_database.is_none() {
        self.local_database = Some(open("local.sqlite", c"PRAGMA journal_mode=WAL;PRAGMA synchronous=NORMAL;\
                    CREATE TABLE IF NOT EXISTS local (key TEXT PRIMARY KEY, value TEXT NOT NULL);\
                    CREATE TABLE IF NOT EXISTS cookie (name TEXT PRIMARY KEY, value TEXT NOT NULL, expires INTEGER NOT NULL);\
                    CREATE TABLE IF NOT EXISTS local_size (id INTEGER PRIMARY KEY CHECK(id=1), bytes INTEGER NOT NULL);\
                    INSERT OR IGNORE INTO local_size SELECT 1,coalesce(sum(length(CAST(key AS BLOB))+length(CAST(value AS BLOB))),0) FROM local;\
                    CREATE TRIGGER IF NOT EXISTS local_size_insert AFTER INSERT ON local BEGIN UPDATE local_size SET bytes=bytes+(length(CAST(new.key AS BLOB))+length(CAST(new.value AS BLOB))) WHERE id=1; SELECT CASE WHEN (SELECT bytes FROM local_size WHERE id=1)>5242880 THEN RAISE(ABORT,'QuotaExceededError: localStorage is full') END; END;\
                    CREATE TRIGGER IF NOT EXISTS local_size_delete AFTER DELETE ON local BEGIN UPDATE local_size SET bytes=bytes+(-length(CAST(old.key AS BLOB))-length(CAST(old.value AS BLOB))) WHERE id=1; SELECT CASE WHEN (SELECT bytes FROM local_size WHERE id=1)>5242880 THEN RAISE(ABORT,'QuotaExceededError: localStorage is full') END; END;\
                    CREATE TRIGGER IF NOT EXISTS local_size_update AFTER UPDATE ON local BEGIN UPDATE local_size SET bytes=bytes+(length(CAST(new.key AS BLOB))+length(CAST(new.value AS BLOB))-length(CAST(old.key AS BLOB))-length(CAST(old.value AS BLOB))) WHERE id=1; SELECT CASE WHEN (SELECT bytes FROM local_size WHERE id=1)>5242880 THEN RAISE(ABORT,'QuotaExceededError: localStorage is full') END; END;")?);
      }
      let db = self.local_database.as_ref().unwrap();
      let key = args[0].as_str().unwrap_or("");
      // The cookies of `document.cookie` that have an expiry date, with the expiry in ms since the Unix epoch.
      let now = || {
        std::time::SystemTime::now()
          .duration_since(std::time::UNIX_EPOCH)
          .map_or(0, |time| time.as_millis())
          .to_string()
      };
      // A read takes no write lock: expired cookies are skipped here and deleted at the next write.
      if op == "cookies" {
        return Ok(json!(db.query(
          "SELECT name,value FROM cookie WHERE expires>? ORDER BY rowid",
          &[&now()]
        )?));
      }
      if op == "cookie" {
        db.query("DELETE FROM cookie WHERE expires<=?", &[&now()])?;
        match args[1].as_str() {
          Some(value) => db.query(
            "INSERT INTO cookie(name,value,expires) VALUES(?,?,?) ON CONFLICT(name) DO UPDATE SET value=excluded.value,expires=excluded.expires",
            &[key, value, &(args[2].as_f64().unwrap_or(0.) as u64).to_string()],
          )?,
          None => db.query("DELETE FROM cookie WHERE name=?", &[key])?,
        };
        return Ok(Value::Null);
      }
      let version = db
        .query("PRAGMA data_version", &[])?
        .into_iter()
        .flatten()
        .next()
        .flatten();
      if version != self.version {
        self.version = version;
        self.keys = None;
        self.values.clear();
      }
      if matches!(op, "keys" | "length" | "key") {
        let keys = match &mut self.keys {
          Some(keys) => keys,
          keys => keys.insert(
            db.query("SELECT key FROM local ORDER BY rowid", &[])?
              .into_iter()
              .map(|row| row.into_iter().flatten().next().unwrap_or_default())
              .collect(),
          ),
        };
        return Ok(match op {
          "length" => json!(keys.len()),
          "key" => json!(args[0].as_u64().and_then(|index| keys.get(index as usize))),
          _ => json!(keys),
        });
      }
      if let Some(value) = self.values.get(key).filter(|_| op == "get") {
        return Ok(json!(value));
      }
      // Lookups of missing keys and writes of new keys must not grow the cache without end.
      if self.values.len() >= 4096 {
        self.values.clear();
      }
      // Other windows of the app get a `storage` event for a change, so read the old value only for them.
      let watched = op != "get"
        && listeners()
          .iter()
          .any(|listener| listener.1 == self.namespace && listener.2 != self.window);
      let old = if watched && op != "clear" {
        db.query("SELECT value FROM local WHERE key=?", &[key])?
          .pop()
          .and_then(|mut row| row.pop().flatten())
      } else {
        None
      };
      let event = match op {
        "get" => {
          let value = db
            .query("SELECT value FROM local WHERE key=?", &[key])?
            .pop()
            .and_then(|mut row| row.pop().flatten());
          self.values.insert(key.to_owned(), value.clone());
          return Ok(json!(value));
        }
        "set" => {
          let value = args[1].as_str().context("Expected storage value")?;
          db.query("INSERT INTO local(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",&[key,value])?;
          if let Some(keys) = &mut self.keys
            && !self.values.get(key).is_some_and(Option::is_some)
            && !keys.iter().any(|other| other == key)
          {
            keys.push(key.to_owned());
          }
          self.values.insert(key.to_owned(), Some(value.to_owned()));
          (old.as_deref() != Some(value)).then(|| json!([key, old, value, args[2]]))
        }
        "remove" => {
          db.query("DELETE FROM local WHERE key=?", &[key])?;
          if let Some(keys) = &mut self.keys {
            keys.retain(|other| other != key);
          }
          self.values.insert(key.to_owned(), None);
          old.map(|old| json!([key, old, null, args[1]]))
        }
        "clear" => {
          let full = watched && !db.query("SELECT 1 FROM local LIMIT 1", &[])?.is_empty();
          db.query("DELETE FROM local", &[])?;
          self.keys = Some(Vec::new());
          self.values.clear();
          full.then(|| json!([null, null, null, args[0]]))
        }
        _ => bail!("Unknown local storage operation"),
      };
      if let Some(event) = event.filter(|_| watched) {
        for listener in listeners().iter_mut() {
          if listener.1 == self.namespace && listener.2 != self.window && listener.4.len() < 4096 {
            listener.4.push(event.clone());
            listener.5.store(true, std::sync::atomic::Ordering::Release);
            listener.3.wake();
          }
        }
      }
      return Ok(Value::Null);
    }
    bail!("Unknown browser storage operation: {op}")
  }
}
