use crate::{engine::payload, node::sqlite::ffi as sql};
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde_json::{Value, json};
use std::{
  cell::RefCell,
  collections::HashMap,
  ffi::{CStr, CString},
  path::{Path, PathBuf},
  ptr,
  sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
  },
};

// Keys are stored in an order-keeping byte form that JavaScript makes (see js/web/indexeddb.js), so SQLite sorts
// them as the standard does. Values are the JSON text of the clone codec, with its buffers as bytes in `bytes`.
const SCHEMA: &CStr = c"PRAGMA journal_mode=WAL;\
  CREATE TABLE IF NOT EXISTS idb_databases (name TEXT PRIMARY KEY, version INTEGER NOT NULL);\
  CREATE TABLE IF NOT EXISTS idb_stores (id INTEGER PRIMARY KEY, db TEXT NOT NULL, name TEXT NOT NULL, key_path TEXT, auto_increment INTEGER NOT NULL, next_key REAL NOT NULL DEFAULT 1, UNIQUE(db, name));\
  CREATE TABLE IF NOT EXISTS idb_indexes (id INTEGER PRIMARY KEY, store INTEGER NOT NULL, name TEXT NOT NULL, key_path TEXT NOT NULL, is_unique INTEGER NOT NULL, multi_entry INTEGER NOT NULL, UNIQUE(store, name));\
  CREATE TABLE IF NOT EXISTS idb_records (store INTEGER NOT NULL, key BLOB NOT NULL, value TEXT NOT NULL, bytes BLOB, PRIMARY KEY(store, key)) WITHOUT ROWID;\
  CREATE TABLE IF NOT EXISTS idb_index_records (idx INTEGER NOT NULL, key BLOB NOT NULL, primary_key BLOB NOT NULL, store INTEGER NOT NULL, PRIMARY KEY(idx, key, primary_key)) WITHOUT ROWID;\
  CREATE INDEX IF NOT EXISTS idb_index_records_owner ON idb_index_records(store, primary_key);\
  CREATE TRIGGER IF NOT EXISTS idb_records_update AFTER UPDATE ON idb_records BEGIN DELETE FROM idb_index_records WHERE store=old.store AND primary_key=old.key; END;\
  CREATE TRIGGER IF NOT EXISTS idb_records_delete AFTER DELETE ON idb_records BEGIN DELETE FROM idb_index_records WHERE store=old.store AND primary_key=old.key; END;";

// Serialize journal-mode changes and the schema setup: SQLite ignores the busy timeout for them.
static SETUP: Mutex<()> = Mutex::new(());
static FILES: Mutex<Vec<(PathBuf, Shared)>> = Mutex::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(1);
// The commits on the blocking pool. The process waits for them before it ends.
static FLYING: Mutex<usize> = Mutex::new(0);
static SETTLED: std::sync::Condvar = std::sync::Condvar::new();

// Waits for the commits that pages asked for, at most 3 seconds so a hung disk cannot block the exit.
pub(crate) fn settle() {
  let flying = FLYING
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  let _ = SETTLED.wait_timeout_while(flying, std::time::Duration::from_secs(3), |count| {
    *count > 0
  });
}

enum Arg<'a> {
  Int(i64),
  Real(f64),
  Text(&'a str),
  Blob(&'a [u8]),
  Null,
}

struct Connection(
  *mut sql::sqlite3,
  RefCell<HashMap<String, *mut sql::sqlite3_stmt>>,
);

// SQLite is built thread safe, and a connection moves to a commit thread only while no other thread has it.
unsafe impl Send for Connection {}

impl Drop for Connection {
  fn drop(&mut self) {
    unsafe {
      for &statement in self.1.get_mut().values() {
        sql::sqlite3_finalize(statement);
      }
      sql::sqlite3_close(self.0);
    }
  }
}

struct Row(*mut sql::sqlite3_stmt);

impl Row {
  fn int(&self, index: i32) -> i64 {
    unsafe { sql::sqlite3_column_int64(self.0, index) }
  }
  fn real(&self, index: i32) -> f64 {
    unsafe { sql::sqlite3_column_double(self.0, index) }
  }
  fn null(&self, index: i32) -> bool {
    unsafe { sql::sqlite3_column_type(self.0, index) == sql::SQLITE_NULL }
  }
  fn bytes(&self, index: i32) -> &[u8] {
    unsafe {
      let data = sql::sqlite3_column_blob(self.0, index);
      let size = sql::sqlite3_column_bytes(self.0, index) as usize;
      if data.is_null() {
        &[]
      } else {
        std::slice::from_raw_parts(data.cast(), size)
      }
    }
  }
  fn text(&self, index: i32) -> &str {
    unsafe {
      let data = sql::sqlite3_column_text(self.0, index);
      let size = sql::sqlite3_column_bytes(self.0, index) as usize;
      if data.is_null() {
        ""
      } else {
        std::str::from_utf8(std::slice::from_raw_parts(data, size)).unwrap_or("")
      }
    }
  }
}

impl Connection {
  fn open(path: &Path) -> Result<Self> {
    let mut raw = ptr::null_mut();
    let name = CString::new(path.to_string_lossy().as_bytes())?;
    let code = unsafe {
      sql::sqlite3_open_v2(
        name.as_ptr(),
        &mut raw,
        sql::SQLITE_OPEN_READWRITE | sql::SQLITE_OPEN_CREATE | sql::SQLITE_OPEN_NOMUTEX,
        ptr::null(),
      )
    };
    ensure!(!raw.is_null(), "Cannot allocate browser storage");
    let connection = Self(raw, RefCell::default());
    ensure!(code == sql::SQLITE_OK, "Cannot open browser storage");
    unsafe { sql::sqlite3_busy_timeout(raw, 1000) };
    connection.exec(c"PRAGMA synchronous=NORMAL")?;
    Ok(connection)
  }

  fn error(&self) -> anyhow::Error {
    let message = unsafe { CStr::from_ptr(sql::sqlite3_errmsg(self.0)) }.to_string_lossy();
    if message.contains("UNIQUE constraint") {
      anyhow!("ConstraintError: A record with this key exists already")
    } else if message.contains("database or disk is full") {
      anyhow!("QuotaExceededError: {message}")
    } else {
      anyhow!("UnknownError: {message}")
    }
  }

  fn exec(&self, source: &CStr) -> Result<()> {
    let code = unsafe {
      sql::sqlite3_exec(
        self.0,
        source.as_ptr(),
        None,
        ptr::null_mut(),
        ptr::null_mut(),
      )
    };
    if code != sql::SQLITE_OK {
      return Err(self.error());
    }
    Ok(())
  }

  // Runs a cached statement and calls `row` for each result row.
  fn run(&self, source: &str, args: &[Arg], mut row: impl FnMut(&Row) -> Result<()>) -> Result<()> {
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
        if code != sql::SQLITE_OK || raw.is_null() {
          return Err(self.error());
        }
        self.1.borrow_mut().insert(source.to_owned(), raw);
        raw
      }
    });
    for (index, arg) in args.iter().enumerate() {
      let index = index as i32 + 1;
      let code = unsafe {
        match *arg {
          Arg::Int(value) => sql::sqlite3_bind_int64(statement.0, index, value),
          Arg::Real(value) => sql::sqlite3_bind_double(statement.0, index, value),
          Arg::Text(value) => sql::sqlite3_bind_text(
            statement.0,
            index,
            value.as_ptr().cast(),
            i32::try_from(value.len())?,
            sql::SQLITE_TRANSIENT(),
          ),
          Arg::Blob(value) => sql::sqlite3_bind_blob(
            statement.0,
            index,
            value.as_ptr().cast(),
            i32::try_from(value.len())?,
            sql::SQLITE_TRANSIENT(),
          ),
          Arg::Null => sql::sqlite3_bind_null(statement.0, index),
        }
      };
      ensure!(code == sql::SQLITE_OK, "Cannot bind browser storage value");
    }
    loop {
      match unsafe { sql::sqlite3_step(statement.0) } {
        sql::SQLITE_DONE => return Ok(()),
        sql::SQLITE_ROW => row(&Row(statement.0))?,
        _ => return Err(self.error()),
      }
    }
  }

  fn execute(&self, source: &str, args: &[Arg]) -> Result<()> {
    self.run(source, args, |_| Ok(()))
  }
}

// The events of a context: other contexts add to them and wake it.
struct Inbox {
  events: Mutex<Vec<Value>>,
  flag: Arc<AtomicBool>,
  waker: crate::engine::Waker,
}

impl Inbox {
  fn post(&self, event: Value) {
    self
      .events
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner)
      .push(event);
    self.flag.store(true, Ordering::Release);
    self.waker.wake();
  }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
  Normal,
  // The request, and the version that the commit gives the database.
  Upgrade(u64, u64),
  Delete(u64),
}

struct Transaction {
  id: u64,
  owner: u64,
  inbox: Arc<Inbox>,
  connection: u64,
  db: String,
  // Empty for all stores of the database.
  scope: Vec<String>,
  writes: bool,
  strict: bool,
  kind: Kind,
  started: bool,
  // Its commit runs on another thread, which finishes it.
  committing: bool,
}

struct Open {
  id: u64,
  owner: u64,
  inbox: Arc<Inbox>,
  db: String,
  closing: bool,
}

enum Phase {
  Queued,
  Notified {
    waiting: Vec<u64>,
    blocked: bool,
    old: u64,
    new: Option<u64>,
  },
  Running {
    old: u64,
    new: Option<u64>,
  },
}

struct Request {
  id: u64,
  owner: u64,
  inbox: Arc<Inbox>,
  db: String,
  // `None` opens the current version. `Some(0)` deletes the database.
  version: Option<u64>,
  phase: Phase,
}

// What all contexts of the process know about one storage file: the open connections, the transactions in the
// order of their creation, and the open and delete requests in their order.
#[derive(Default)]
struct Shared {
  versions: HashMap<String, u64>,
  connections: Vec<Open>,
  transactions: Vec<Transaction>,
  requests: Vec<Request>,
}

impl Shared {
  // Moves requests and transactions on until nothing changes.
  fn pump(&mut self) {
    loop {
      let mut changed = false;
      let transactions = &self.transactions;
      let before = self.connections.len();
      self.connections.retain(|open| {
        !open.closing
          || transactions
            .iter()
            .any(|transaction| transaction.connection == open.id)
      });
      changed |= before != self.connections.len();
      let mut heads: Vec<&str> = Vec::new();
      let mut finished = Vec::new();
      for request in &mut self.requests {
        if heads.contains(&request.db.as_str()) {
          continue;
        }
        heads.push(&request.db);
        // The context of this version change ended, and its commit still runs.
        if self.transactions.iter().any(|transaction| {
          transaction.committing && transaction.kind != Kind::Normal && transaction.db == request.db
        }) {
          continue;
        }
        let old = self.versions.get(&request.db).copied().unwrap_or(0);
        match &mut request.phase {
          Phase::Queued => {
            let new = match request.version {
              Some(0) => None,
              version => {
                let target = version.unwrap_or(old.max(1));
                if target < old {
                  request.inbox.post(json!([
                    "error",
                    request.id,
                    "VersionError",
                    "The requested version is less than the existing version"
                  ]));
                  finished.push(request.id);
                  continue;
                }
                if target == old {
                  let id = NEXT.fetch_add(1, Ordering::Relaxed);
                  self.connections.push(Open {
                    id,
                    owner: request.owner,
                    inbox: request.inbox.clone(),
                    db: request.db.clone(),
                    closing: false,
                  });
                  request.inbox.post(json!(["open", request.id, id, old]));
                  finished.push(request.id);
                  continue;
                }
                Some(target)
              }
            };
            let mut waiting = Vec::new();
            for open in self
              .connections
              .iter()
              .filter(|open| open.db == request.db && !open.closing)
            {
              open
                .inbox
                .post(json!(["versionchange", open.id, old, new, request.id]));
              waiting.push(open.id);
            }
            request.phase = Phase::Notified {
              waiting,
              blocked: false,
              old,
              new,
            };
            changed = true;
          }
          Phase::Notified {
            waiting,
            blocked,
            old,
            new,
          } => {
            waiting.retain(|id| {
              self
                .connections
                .iter()
                .any(|open| open.id == *id && !open.closing)
            });
            if !waiting.is_empty() {
              continue;
            }
            if self.connections.iter().any(|open| open.db == request.db) {
              if !*blocked {
                *blocked = true;
                request.inbox.post(json!(["blocked", request.id, old, new]));
              }
              continue;
            }
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let connection = if new.is_some() {
              self.connections.push(Open {
                id,
                owner: request.owner,
                inbox: request.inbox.clone(),
                db: request.db.clone(),
                closing: false,
              });
              id
            } else {
              0
            };
            self.transactions.push(Transaction {
              id: NEXT.fetch_add(1, Ordering::Relaxed),
              owner: request.owner,
              inbox: request.inbox.clone(),
              connection,
              db: request.db.clone(),
              scope: Vec::new(),
              writes: true,
              strict: false,
              kind: match *new {
                Some(new) => Kind::Upgrade(request.id, new),
                None => Kind::Delete(request.id),
              },
              started: false,
              committing: false,
            });
            request.phase = Phase::Running {
              old: *old,
              new: *new,
            };
            changed = true;
          }
          Phase::Running { .. } => {}
        }
      }
      if !finished.is_empty() {
        self
          .requests
          .retain(|request| !finished.contains(&request.id));
        changed = true;
      }
      // As the standard says, a transaction waits for the older ones whose scope overlaps, unless both only read.
      // SQLite has one writer for each file, so writers also wait for older writers of other stores.
      for index in 0..self.transactions.len() {
        let (older, rest) = self.transactions.split_at_mut(index);
        let transaction = &mut rest[0];
        if transaction.started
          || older.iter().any(|other| {
            (other.writes && transaction.writes)
              || (other.db == transaction.db
                && (other.writes || transaction.writes)
                && (other.scope.is_empty()
                  || transaction.scope.is_empty()
                  || other
                    .scope
                    .iter()
                    .any(|name| transaction.scope.contains(name))))
          })
        {
          continue;
        }
        transaction.started = true;
        changed = true;
        let event = match transaction.kind {
          Kind::Normal => json!(["start", transaction.id]),
          Kind::Upgrade(request, _) | Kind::Delete(request) => {
            let Some(Request {
              phase: Phase::Running { old, new },
              ..
            }) = self.requests.iter().find(|item| item.id == request)
            else {
              continue;
            };
            match transaction.kind {
              Kind::Upgrade(..) => json!([
                "upgrade",
                request,
                transaction.connection,
                old,
                new,
                transaction.id
              ]),
              _ => json!(["delete", request, old, transaction.id]),
            }
          }
        };
        transaction.inbox.post(event);
      }
      if !changed {
        break;
      }
    }
  }

  fn finish(&mut self, id: u64, committed: bool) {
    let Some(index) = self
      .transactions
      .iter()
      .position(|transaction| transaction.id == id)
    else {
      return;
    };
    let transaction = self.transactions.remove(index);
    // The request is gone when its context ended during the commit.
    let change = match transaction.kind {
      Kind::Normal => None,
      Kind::Upgrade(request, new) => Some((request, new)),
      Kind::Delete(request) => Some((request, 0)),
    };
    if let Some((request, new)) = change {
      if committed {
        self.versions.insert(transaction.db, new);
      }
      self.requests.retain(|item| item.id != request);
    }
    self.pump();
  }
}

fn shared<T>(path: &Path, action: impl FnOnce(&mut Shared) -> T) -> T {
  let mut files = FILES
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  let index = match files.iter().position(|(file, _)| file == path) {
    Some(index) => index,
    None => {
      files.push((path.to_owned(), Shared::default()));
      files.len() - 1
    }
  };
  action(&mut files[index].1)
}

struct Active {
  connection: Connection,
  db: String,
  strict: bool,
  writes: bool,
  // Key generators that this transaction changed. They are written at commit, so an abort drops them.
  generators: HashMap<i64, f64>,
}

impl Active {
  // Commits or rolls back, and gives the connection back when it has no open transaction.
  fn end(self, commit: bool) -> (Result<()>, Option<Connection>) {
    let mut result = Ok(());
    if commit {
      for (store, next) in &self.generators {
        result = self.connection.execute(
          "UPDATE idb_stores SET next_key=? WHERE id=?",
          &[Arg::Real(*next), Arg::Int(*store)],
        );
        if result.is_err() {
          break;
        }
      }
      if result.is_ok() {
        result = self.connection.exec(c"COMMIT");
      }
    }
    if !commit || result.is_err() {
      let _ = self.connection.exec(c"ROLLBACK");
    }
    if self.strict {
      let _ = self.connection.exec(c"PRAGMA synchronous=NORMAL");
    }
    let idle = unsafe { sql::sqlite3_get_autocommit(self.connection.0) } != 0;
    (result, idle.then_some(self.connection))
  }
}

pub(crate) struct State {
  path: PathBuf,
  owner: u64,
  flag: Arc<AtomicBool>,
  inbox: Option<Arc<Inbox>>,
  meta: Option<Connection>,
  // Commit threads give their connections back here.
  idle: Arc<Mutex<Vec<Connection>>>,
  active: HashMap<u64, Active>,
}

impl Drop for State {
  fn drop(&mut self) {
    if self.inbox.is_none() {
      return;
    }
    // Roll back first, so the next writer does not wait for these connections. A commit in flight finishes its
    // transaction itself, so later transactions of its scope still wait for it.
    self.active.clear();
    let owner = self.owner;
    shared(&self.path, |shared| {
      shared.connections.retain(|open| open.owner != owner);
      shared
        .transactions
        .retain(|transaction| transaction.owner != owner || transaction.committing);
      shared.requests.retain(|request| request.owner != owner);
      shared.pump();
    });
  }
}

fn blob(value: &Value) -> Result<Option<&[u8]>> {
  if value.is_null() {
    return Ok(None);
  }
  payload::slice(value)
    .context("Expected key bytes")?
    .map(Some)
}

fn id(value: &Value) -> Result<u64> {
  value.as_u64().context("Expected an ID")
}

fn hex(text: &str) -> Vec<u8> {
  (0..text.len() / 2)
    .filter_map(|index| u8::from_str_radix(text.get(index * 2..index * 2 + 2)?, 16).ok())
    .collect()
}

// Rows of a scan: each key, then the primary key of an index row, then the value bytes, each with a 32-bit length.
fn put_item(pack: &mut Vec<u8>, bytes: Option<&[u8]>) {
  match bytes {
    Some(bytes) => {
      pack.extend((bytes.len() as u32).to_le_bytes());
      pack.extend(bytes);
    }
    None => pack.extend(u32::MAX.to_le_bytes()),
  }
}

const SAFE: f64 = 9007199254740992.;

impl State {
  pub(crate) fn new(flag: Arc<AtomicBool>) -> Self {
    Self {
      path: PathBuf::new(),
      owner: NEXT.fetch_add(1, Ordering::Relaxed),
      flag,
      inbox: None,
      meta: None,
      idle: Arc::default(),
      active: HashMap::new(),
    }
  }

  pub(crate) fn configure(&mut self, path: PathBuf) {
    self.path = path;
  }

  fn inbox(&mut self) -> Arc<Inbox> {
    self
      .inbox
      .get_or_insert_with(|| {
        Arc::new(Inbox {
          events: Mutex::default(),
          flag: self.flag.clone(),
          waker: crate::engine::Waker::current(),
        })
      })
      .clone()
  }

  fn meta(&mut self) -> Result<&Connection> {
    if self.meta.is_none() {
      ensure!(
        !self.path.as_os_str().is_empty(),
        "Browser storage namespace is not configured"
      );
      let _setup = SETUP
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
      let folder = self.path.parent().unwrap();
      std::fs::create_dir_all(folder)?;
      #[cfg(unix)]
      {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
      }
      let connection = Connection::open(&self.path)?;
      connection.exec(SCHEMA)?;
      let mut old = false;
      connection.run(
        "SELECT 1 FROM sqlite_master WHERE name='entries'",
        &[],
        |_| {
          old = true;
          Ok(())
        },
      )?;
      if old {
        migrate(&connection)?;
      }
      self.meta = Some(connection);
    }
    Ok(self.meta.as_ref().unwrap())
  }

  // The connection of a started transaction. It begins its SQLite transaction at the first operation.
  fn active(&mut self, value: &Value) -> Result<&mut Active> {
    let id = id(value)?;
    if !self.active.contains_key(&id) {
      self.meta()?;
      let owner = self.owner;
      let (db, writes, strict) = shared(&self.path, |shared| {
        shared
          .transactions
          .iter()
          .find(|transaction| {
            transaction.id == id && transaction.owner == owner && transaction.started
          })
          .map(|transaction| {
            (
              transaction.db.clone(),
              transaction.writes,
              transaction.strict,
            )
          })
      })
      .context("TransactionInactiveError: The transaction is not active")?;
      let idle = self
        .idle
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .pop();
      let connection = match idle {
        Some(connection) => connection,
        None => Connection::open(&self.path)?,
      };
      if strict {
        connection.exec(c"PRAGMA synchronous=FULL")?;
      }
      // Writers of this process wait in the scheduler, so a busy file has a writer in another process. The page
      // tries again later and does not block its thread.
      unsafe { sql::sqlite3_busy_timeout(connection.0, if writes { 0 } else { 1000 }) };
      let begun = connection.exec(if writes { c"BEGIN IMMEDIATE" } else { c"BEGIN" });
      let busy = unsafe { sql::sqlite3_extended_errcode(connection.0) } & 0xff == sql::SQLITE_BUSY;
      unsafe { sql::sqlite3_busy_timeout(connection.0, 1000) };
      if let Err(error) = begun {
        self
          .idle
          .lock()
          .unwrap_or_else(std::sync::PoisonError::into_inner)
          .push(connection);
        return Err(if busy {
          anyhow!("BusyError: The database is in use")
        } else {
          error
        });
      }
      self.active.insert(
        id,
        Active {
          connection,
          db,
          strict,
          writes,
          generators: HashMap::new(),
        },
      );
    }
    Ok(self.active.get_mut(&id).unwrap())
  }

  pub(crate) fn call(&mut self, op: &str, args: &Value) -> Result<Value> {
    match op {
      "events" => {
        let Some(inbox) = &self.inbox else {
          return Ok(json!([]));
        };
        Ok(Value::Array(std::mem::take(
          &mut *inbox
            .events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        )))
      }
      "open" | "delete" => {
        let name = args[0]
          .as_str()
          .context("Expected a database name")?
          .to_owned();
        let version = if op == "delete" {
          Some(0)
        } else {
          args[1].as_u64()
        };
        // Read the version before the lock. A version in the map is newer, because only commits write it.
        let mut stored = 0;
        let cached = shared(&self.path, |shared| shared.versions.contains_key(&name));
        if !cached {
          self.meta()?.run(
            "SELECT version FROM idb_databases WHERE name=?",
            &[Arg::Text(&name)],
            |row| {
              stored = row.int(0) as u64;
              Ok(())
            },
          )?;
        }
        let inbox = self.inbox();
        let (owner, id) = (self.owner, NEXT.fetch_add(1, Ordering::Relaxed));
        shared(&self.path, |shared| {
          shared.versions.entry(name.clone()).or_insert(stored);
          shared.requests.push(Request {
            id,
            owner,
            inbox,
            db: name,
            version,
            phase: Phase::Queued,
          });
          shared.pump();
        });
        Ok(json!(id))
      }
      "fired" => {
        let (request, connection) = (id(&args[0])?, id(&args[1])?);
        shared(&self.path, |shared| {
          if let Some(Request {
            phase: Phase::Notified { waiting, .. },
            ..
          }) = shared.requests.iter_mut().find(|item| item.id == request)
          {
            waiting.retain(|id| *id != connection);
          }
          shared.pump();
        });
        Ok(Value::Null)
      }
      "close" => {
        let connection = id(&args[0])?;
        shared(&self.path, |shared| {
          if let Some(open) = shared
            .connections
            .iter_mut()
            .find(|open| open.id == connection)
          {
            open.closing = true;
          }
          shared.pump();
        });
        Ok(Value::Null)
      }
      "begin" => {
        let connection = id(&args[0])?;
        let scope = args[1]
          .as_str()
          .context("Expected the store names")?
          .split('\0')
          .map(str::to_owned)
          .collect();
        let (writes, strict) = (args[2] == "readwrite", args[3] == "strict");
        let (inbox, owner, id) = (
          self.inbox(),
          self.owner,
          NEXT.fetch_add(1, Ordering::Relaxed),
        );
        shared(&self.path, |shared| {
          let db = shared
            .connections
            .iter()
            .find(|open| open.id == connection)
            .map(|open| open.db.clone())?;
          shared.transactions.push(Transaction {
            id,
            owner,
            inbox,
            connection,
            db,
            scope,
            writes,
            strict,
            kind: Kind::Normal,
            started: false,
            committing: false,
          });
          shared.pump();
          Some(())
        })
        .context("InvalidStateError: The database connection is closed")?;
        Ok(json!(id))
      }
      "abort" => {
        let id = id(&args[0])?;
        let result = self.active.remove(&id).map_or(Ok(()), |active| {
          let (result, connection) = active.end(false);
          (self.idle.lock())
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .extend(connection);
          result
        });
        shared(&self.path, |shared| shared.finish(id, false));
        result.map(|()| Value::Null)
      }
      // A write commit, with its fsync, runs off the page thread, which gets a `committed` event after it. The
      // transaction holds its scope until then. Other commits write nothing and end here, which gives `true`.
      "commit" => {
        let id = id(&args[0])?;
        let writes = self.active.get(&id).is_some_and(|active| active.writes);
        let network = if writes {
          Some(crate::web::network()?)
        } else {
          None
        };
        let (network, active) = match (network, self.active.remove(&id)) {
          (Some(network), Some(active)) => (network, active),
          (_, active) => {
            let (result, connection) = active.map_or((Ok(()), None), |active| active.end(true));
            (self.idle.lock())
              .unwrap_or_else(std::sync::PoisonError::into_inner)
              .extend(connection);
            shared(&self.path, |shared| shared.finish(id, result.is_ok()));
            return result.map(|()| json!(true));
          }
        };
        let (inbox, path, idle) = (self.inbox(), self.path.clone(), self.idle.clone());
        shared(&self.path, |shared| {
          if let Some(transaction) = shared.transactions.iter_mut().find(|item| item.id == id) {
            transaction.committing = true;
          }
        });
        *FLYING
          .lock()
          .unwrap_or_else(std::sync::PoisonError::into_inner) += 1;
        network.spawn_blocking(move || {
          let (result, connection) = active.end(true);
          idle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .extend(connection);
          inbox.post(match &result {
            Ok(()) => json!(["committed", id]),
            Err(error) => json!(["committed", id, error.to_string()]),
          });
          shared(&path, |shared| shared.finish(id, result.is_ok()));
          *FLYING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) -= 1;
          SETTLED.notify_all();
        });
        Ok(Value::Null)
      }
      "schema" => {
        let name = args[0].as_str().context("Expected a database name")?;
        let meta = self.meta()?;
        let mut stores = Vec::new();
        meta.run(
          "SELECT id,name,key_path,auto_increment FROM idb_stores WHERE db=? ORDER BY name",
          &[Arg::Text(name)],
          |row| {
            stores.push(json!([
              row.int(0),
              row.text(1),
              (!row.null(2)).then(|| row.text(2)),
              row.int(3) != 0,
              []
            ]));
            Ok(())
          },
        )?;
        for store in &mut stores {
          let mut indexes = Vec::new();
          meta.run(
            "SELECT id,name,key_path,is_unique,multi_entry FROM idb_indexes WHERE store=? ORDER BY name",
            &[Arg::Int(store[0].as_i64().unwrap_or(0))],
            |row| {
              indexes.push(json!([row.int(0), row.text(1), row.text(2), row.int(3) != 0, row.int(4) != 0]));
              Ok(())
            },
          )?;
          store[4] = json!(indexes);
        }
        Ok(json!(stores))
      }
      "databases" => {
        let mut list = Vec::new();
        self.meta()?.run(
          "SELECT name,version FROM idb_databases ORDER BY name",
          &[],
          |row| {
            list.push(json!({"name": row.text(0), "version": row.int(1)}));
            Ok(())
          },
        )?;
        Ok(json!(list))
      }
      _ => self.operate(op, args),
    }
  }

  // Operations inside a started transaction. The first argument is its ID.
  fn operate(&mut self, op: &str, args: &Value) -> Result<Value> {
    let active = self.active(&args[0])?;
    let db = active.connection.0;
    let connection = &active.connection;
    let int = |index: usize| args[index].as_i64().context("Expected a number");
    let text = |index: usize| args[index].as_str().context("Expected text");
    match op {
      "put" => {
        // [id, store, key, value, bytes, flags, (index, unique, key)...]. Flag 1 overwrites, flag 2 moves the key
        // generator past a number key.
        let (store, key) = (int(1)?, blob(&args[2])?.context("Expected a key")?);
        let flags = int(5)?;
        let entries = args
          .as_array()
          .map_or(&[][..], |args| args.get(6..).unwrap_or_default());
        for entry in entries.chunks(3) {
          if entry.get(1) == Some(&Value::from(1)) {
            let index_key = blob(&entry[2])?.context("Expected an index key")?;
            let mut taken = false;
            connection.run(
              "SELECT 1 FROM idb_index_records WHERE idx=? AND key=? AND primary_key<>? LIMIT 1",
              &[
                Arg::Int(entry[0].as_i64().unwrap_or(0)),
                Arg::Blob(index_key),
                Arg::Blob(key),
              ],
              |_| {
                taken = true;
                Ok(())
              },
            )?;
            ensure!(
              !taken,
              "ConstraintError: A unique index has a record with this key already"
            );
          }
        }
        let bytes = match blob(&args[4])? {
          Some(bytes) => Arg::Blob(bytes),
          None => Arg::Null,
        };
        connection.execute(
          if flags & 1 != 0 {
            "INSERT INTO idb_records(store,key,value,bytes) VALUES(?,?,?,?) ON CONFLICT(store,key) DO UPDATE SET value=excluded.value,bytes=excluded.bytes"
          } else {
            "INSERT INTO idb_records(store,key,value,bytes) VALUES(?,?,?,?)"
          },
          &[Arg::Int(store), Arg::Blob(key), Arg::Text(text(3)?), bytes],
        )?;
        for entry in entries.chunks(3) {
          connection.execute(
            "INSERT OR IGNORE INTO idb_index_records(idx,key,primary_key,store) VALUES(?,?,?,?)",
            &[
              Arg::Int(entry[0].as_i64().unwrap_or(0)),
              Arg::Blob(blob(&entry[2])?.context("Expected an index key")?),
              Arg::Blob(key),
              Arg::Int(store),
            ],
          )?;
        }
        if flags & 2 != 0 && key.len() == 9 && key[0] == 0x10 {
          let bits = u64::from_be_bytes(key[1..].try_into()?);
          let number = f64::from_bits(if bits >> 63 == 1 {
            bits ^ (1 << 63)
          } else {
            !bits
          });
          let next = generator(active, store)?;
          // 2^53 + 1 is not an f64, so an exhausted generator holds infinity.
          if number >= *next {
            *next = if number >= SAFE {
              f64::INFINITY
            } else {
              number.floor() + 1.
            };
          }
        }
        Ok(Value::Null)
      }
      "generate" => {
        let next = generator(active, int(1)?)?;
        // A request that fails gives its key back.
        if let Some(key) = args[2].as_f64() {
          *next = key;
          return Ok(Value::Null);
        }
        ensure!(
          *next <= SAFE,
          "ConstraintError: The key generator has no keys left"
        );
        let key = *next;
        *next = if key >= SAFE { f64::INFINITY } else { key + 1. };
        Ok(json!(key))
      }
      "index" => {
        // [id, store, index, unique, primary key, key]: an entry of an index that is being created.
        let (index, key, primary) = (
          int(2)?,
          blob(&args[5])?.context("Expected a key")?,
          blob(&args[4])?.context("Expected a key")?,
        );
        if args[3] == 1 {
          let mut taken = false;
          connection.run(
            "SELECT 1 FROM idb_index_records WHERE idx=? AND key=? AND primary_key<>? LIMIT 1",
            &[Arg::Int(index), Arg::Blob(key), Arg::Blob(primary)],
            |_| {
              taken = true;
              Ok(())
            },
          )?;
          ensure!(
            !taken,
            "ConstraintError: A unique index has a record with this key already"
          );
        }
        connection.execute(
          "INSERT OR IGNORE INTO idb_index_records(idx,key,primary_key,store) VALUES(?,?,?,?)",
          &[
            Arg::Int(index),
            Arg::Blob(key),
            Arg::Blob(primary),
            Arg::Int(int(1)?),
          ],
        )?;
        Ok(Value::Null)
      }
      "deleteRange" => {
        let (lower, upper) = (
          blob(&args[2])?.unwrap_or_default(),
          blob(&args[3])?.unwrap_or_default(),
        );
        connection.execute(
          "DELETE FROM idb_records WHERE store=? AND key>=? AND key<?",
          &[Arg::Int(int(1)?), Arg::Blob(lower), Arg::Blob(upper)],
        )?;
        Ok(Value::Null)
      }
      "clear" => {
        let store = int(1)?;
        connection.execute(
          "DELETE FROM idb_index_records WHERE store=?",
          &[Arg::Int(store)],
        )?;
        connection.execute("DELETE FROM idb_records WHERE store=?", &[Arg::Int(store)])?;
        Ok(Value::Null)
      }
      "scan" => scan(connection, args),
      "version" => {
        connection.execute(
          "INSERT INTO idb_databases(name,version) VALUES(?,?) ON CONFLICT(name) DO UPDATE SET version=excluded.version",
          &[Arg::Text(&active.db), Arg::Int(int(1)?)],
        )?;
        Ok(Value::Null)
      }
      "createStore" => {
        let key_path = match args[2].as_str() {
          Some(path) => Arg::Text(path),
          None => Arg::Null,
        };
        connection.execute(
          "INSERT INTO idb_stores(db,name,key_path,auto_increment) VALUES(?,?,?,?)",
          &[
            Arg::Text(&active.db),
            Arg::Text(text(1)?),
            key_path,
            Arg::Int(i64::from(args[3] == true)),
          ],
        )?;
        Ok(json!(unsafe { sql::sqlite3_last_insert_rowid(db) }))
      }
      "deleteStore" => {
        let store = int(1)?;
        connection.execute(
          "DELETE FROM idb_index_records WHERE store=?",
          &[Arg::Int(store)],
        )?;
        connection.execute("DELETE FROM idb_records WHERE store=?", &[Arg::Int(store)])?;
        connection.execute("DELETE FROM idb_indexes WHERE store=?", &[Arg::Int(store)])?;
        connection.execute("DELETE FROM idb_stores WHERE id=?", &[Arg::Int(store)])?;
        active.generators.remove(&store);
        Ok(Value::Null)
      }
      "renameStore" => {
        connection.execute(
          "UPDATE idb_stores SET name=? WHERE id=?",
          &[Arg::Text(text(2)?), Arg::Int(int(1)?)],
        )?;
        Ok(Value::Null)
      }
      "createIndex" => {
        connection.execute(
          "INSERT INTO idb_indexes(store,name,key_path,is_unique,multi_entry) VALUES(?,?,?,?,?)",
          &[
            Arg::Int(int(1)?),
            Arg::Text(text(2)?),
            Arg::Text(text(3)?),
            Arg::Int(i64::from(args[4] == true)),
            Arg::Int(i64::from(args[5] == true)),
          ],
        )?;
        Ok(json!(unsafe { sql::sqlite3_last_insert_rowid(db) }))
      }
      "deleteIndex" => {
        let index = int(1)?;
        connection.execute(
          "DELETE FROM idb_index_records WHERE idx=?",
          &[Arg::Int(index)],
        )?;
        connection.execute("DELETE FROM idb_indexes WHERE id=?", &[Arg::Int(index)])?;
        Ok(Value::Null)
      }
      "renameIndex" => {
        connection.execute(
          "UPDATE idb_indexes SET name=? WHERE id=?",
          &[Arg::Text(text(2)?), Arg::Int(int(1)?)],
        )?;
        Ok(Value::Null)
      }
      "remove" => {
        let name = Arg::Text(&active.db);
        for source in [
          "DELETE FROM idb_index_records WHERE store IN (SELECT id FROM idb_stores WHERE db=?)",
          "DELETE FROM idb_records WHERE store IN (SELECT id FROM idb_stores WHERE db=?)",
          "DELETE FROM idb_indexes WHERE store IN (SELECT id FROM idb_stores WHERE db=?)",
          "DELETE FROM idb_stores WHERE db=?",
          "DELETE FROM idb_databases WHERE name=?",
        ] {
          connection.execute(source, std::slice::from_ref(&name))?;
        }
        Ok(Value::Null)
      }
      _ => bail!("Unknown IndexedDB operation: {op}"),
    }
  }
}

fn generator(active: &mut Active, store: i64) -> Result<&mut f64> {
  if !active.generators.contains_key(&store) {
    let mut next = 1.;
    active.connection.run(
      "SELECT next_key FROM idb_stores WHERE id=?",
      &[Arg::Int(store)],
      |row| {
        next = row.real(0);
        Ok(())
      },
    )?;
    active.generators.insert(store, next);
  }
  Ok(active.generators.get_mut(&store).unwrap())
}

// [id, index, source, lower, lower primary, upper, upper primary, direction, limit, offset, what]. A store
// (index 0) scans keys in [lower, upper). An index scans (key, primary key) pairs in [lower, upper). Directions:
// 0 next, 1 nextunique, 2 prev, 3 prevunique. `what`: 0 count, 1 keys, 2 keys and values.
fn scan(connection: &Connection, args: &Value) -> Result<Value> {
  let index = args[1] == 1;
  let source = args[2].as_i64().context("Expected a source")?;
  let part = |at: usize| blob(&args[at]).map(Option::unwrap_or_default);
  let (lower, lower_primary, upper, upper_primary) = (part(3)?, part(4)?, part(5)?, part(6)?);
  let direction = args[7].as_u64().unwrap_or(0);
  let (limit, offset) = (
    args[8].as_i64().filter(|limit| *limit > 0).unwrap_or(-1),
    args[9].as_i64().unwrap_or(0),
  );
  let what = args[10].as_u64().unwrap_or(2);
  let order = if direction >= 2 { "DESC" } else { "ASC" };
  let unique = index && direction % 2 == 1;
  let source_text = match (index, what) {
    (false, 0) => "SELECT count(*) FROM idb_records WHERE store=?1 AND key>=?2 AND key<?4".to_owned(),
    (true, 0) => "SELECT count(*) FROM idb_index_records WHERE idx=?1 AND (key,primary_key)>=(?2,?3) AND (key,primary_key)<(?4,?5)".to_owned(),
    (false, 1) => format!("SELECT key FROM idb_records WHERE store=?1 AND key>=?2 AND key<?4 ORDER BY key {order} LIMIT ?6 OFFSET ?7"),
    (false, _) => format!("SELECT key,value,bytes FROM idb_records WHERE store=?1 AND key>=?2 AND key<?4 ORDER BY key {order} LIMIT ?6 OFFSET ?7"),
    (true, 1) if unique => format!("SELECT key,min(primary_key) FROM idb_index_records WHERE idx=?1 AND (key,primary_key)>=(?2,?3) AND (key,primary_key)<(?4,?5) GROUP BY key ORDER BY key {order} LIMIT ?6 OFFSET ?7"),
    (true, 1) => format!("SELECT key,primary_key FROM idb_index_records WHERE idx=?1 AND (key,primary_key)>=(?2,?3) AND (key,primary_key)<(?4,?5) ORDER BY key {order},primary_key {order} LIMIT ?6 OFFSET ?7"),
    (true, _) if unique => format!("SELECT i.key,min(i.primary_key),r.value,r.bytes FROM idb_index_records i JOIN idb_records r ON r.store=i.store AND r.key=i.primary_key WHERE i.idx=?1 AND (i.key,i.primary_key)>=(?2,?3) AND (i.key,i.primary_key)<(?4,?5) GROUP BY i.key ORDER BY i.key {order} LIMIT ?6 OFFSET ?7"),
    (true, _) => format!("SELECT i.key,i.primary_key,r.value,r.bytes FROM idb_index_records i JOIN idb_records r ON r.store=i.store AND r.key=i.primary_key WHERE i.idx=?1 AND (i.key,i.primary_key)>=(?2,?3) AND (i.key,i.primary_key)<(?4,?5) ORDER BY i.key {order},i.primary_key {order} LIMIT ?6 OFFSET ?7"),
  };
  let parameters = [
    Arg::Int(source),
    Arg::Blob(lower),
    Arg::Blob(lower_primary),
    Arg::Blob(upper),
    Arg::Blob(upper_primary),
    Arg::Int(limit),
    Arg::Int(offset),
  ];
  // A count statement names fewer parameters, and SQLite rejects a bind past the last one.
  if what == 0 {
    let mut count = 0;
    connection.run(
      &source_text,
      &parameters[..if index { 5 } else { 4 }],
      |row| {
        count = row.int(0);
        Ok(())
      },
    )?;
    return Ok(json!(count));
  }
  let mut pack = Vec::new();
  let mut values = String::from("[[");
  let mut rows = 0;
  connection.run(&source_text, &parameters, |row| {
    put_item(&mut pack, Some(row.bytes(0)));
    let mut column = 1;
    if index {
      put_item(&mut pack, Some(row.bytes(1)));
      column = 2;
    }
    if what == 2 {
      if rows > 0 {
        values.push(',');
      }
      values.push_str(row.text(column));
      put_item(
        &mut pack,
        (!row.null(column + 1)).then(|| row.bytes(column + 1)),
      );
    }
    rows += 1;
    Ok(())
  })?;
  values.push_str("],");
  if pack.is_empty() {
    values.push_str("null");
  } else {
    values.push_str(&payload::write(pack).to_string());
  }
  values.push(']');
  Ok(payload::raw(values))
}

// Moves the tables of the first IndexedDB format: keys as hex text and store options as JSON.
fn migrate(connection: &Connection) -> Result<()> {
  connection.exec(c"BEGIN IMMEDIATE")?;
  let result = (|| -> Result<()> {
    connection.execute(
      "INSERT OR IGNORE INTO idb_databases(name,version) SELECT name,version FROM databases",
      &[],
    )?;
    let mut stores = Vec::new();
    connection.run("SELECT db,name,options FROM stores", &[], |row| {
      stores.push((
        row.text(0).to_owned(),
        row.text(1).to_owned(),
        row.text(2).to_owned(),
      ));
      Ok(())
    })?;
    for (db, name, options) in stores {
      let options: Value = serde_json::from_str(&options).unwrap_or_default();
      let key_path = (!options["keyPath"].is_null()).then(|| options["keyPath"].to_string());
      connection.execute(
        "INSERT INTO idb_stores(db,name,key_path,auto_increment) VALUES(?,?,?,0)",
        &[
          Arg::Text(&db),
          Arg::Text(&name),
          key_path.as_deref().map_or(Arg::Null, Arg::Text),
        ],
      )?;
      let store = unsafe { sql::sqlite3_last_insert_rowid(connection.0) };
      let mut entries = Vec::new();
      connection.run(
        "SELECT key,value FROM entries WHERE db=? AND store=?",
        &[Arg::Text(&db), Arg::Text(&name)],
        |row| {
          entries.push((hex(row.text(0)), row.text(1).to_owned()));
          Ok(())
        },
      )?;
      for (key, value) in entries {
        connection.execute(
          "INSERT INTO idb_records(store,key,value) VALUES(?,?,?)",
          &[Arg::Int(store), Arg::Blob(&key), Arg::Text(&value)],
        )?;
      }
    }
    connection.exec(c"DROP TABLE entries;DROP TABLE stores;DROP TABLE databases;COMMIT")
  })();
  if result.is_err() {
    let _ = connection.exec(c"ROLLBACK");
  }
  result
}

#[cfg(test)]
mod tests {
  use super::*;

  fn inbox() -> Arc<Inbox> {
    Arc::new(Inbox {
      events: Mutex::default(),
      flag: Arc::default(),
      waker: crate::engine::Waker::current(),
    })
  }

  fn transaction(shared: &mut Shared, id: u64, db: &str, scope: &[&str], writes: bool) {
    shared.transactions.push(Transaction {
      id,
      owner: 1,
      inbox: inbox(),
      connection: 1,
      db: db.to_owned(),
      scope: scope.iter().map(|name| name.to_string()).collect(),
      writes,
      strict: false,
      kind: Kind::Normal,
      started: false,
      committing: false,
    });
    shared.pump();
  }

  #[test]
  fn transactions_start_by_the_scope_rules() {
    let mut shared = Shared::default();
    transaction(&mut shared, 1, "a", &["x"], false);
    transaction(&mut shared, 2, "a", &["x"], false);
    transaction(&mut shared, 3, "a", &["x", "y"], true);
    transaction(&mut shared, 4, "a", &["y"], false);
    transaction(&mut shared, 5, "a", &["z"], false);
    transaction(&mut shared, 6, "b", &["x"], true);
    let started = |shared: &Shared| {
      shared
        .transactions
        .iter()
        .filter(|t| t.started)
        .map(|t| t.id)
        .collect::<Vec<_>>()
    };
    assert_eq!(started(&shared), [1, 2, 5]);
    shared.finish(1, true);
    shared.finish(2, true);
    assert_eq!(started(&shared), [3, 5]);
    shared.finish(3, true);
    assert_eq!(started(&shared), [4, 5, 6]);
  }

  #[test]
  fn commits_run_off_the_page_thread_and_hold_the_scope() {
    let directory = tempfile::tempdir().unwrap();
    let mut state = State::new(Arc::default());
    state.configure(directory.path().join("idb.sqlite"));
    state.meta().unwrap();
    shared(&state.path, |shared| {
      transaction(shared, 1, "a", &["x"], true);
      transaction(shared, 2, "a", &["x"], false);
      shared.transactions[0].owner = state.owner;
    });
    state.active(&json!(1)).unwrap();
    // The commit thread gives its connection back to `idle`, so it waits while the test holds it.
    let idle = state.idle.clone();
    let held = idle.lock().unwrap();
    state.call("commit", &json!([1])).unwrap();
    let started = |state: &State| {
      shared(&state.path, |shared| {
        (shared.transactions.iter())
          .filter(|t| t.started)
          .map(|t| t.id)
          .collect::<Vec<_>>()
      })
    };
    assert_eq!(state.call("events", &json!([])).unwrap(), json!([]));
    assert_eq!(started(&state), [1]);
    drop(held);
    let start = std::time::Instant::now();
    while started(&state) != [2] {
      assert!(start.elapsed() < std::time::Duration::from_secs(5));
      std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(
      state.call("events", &json!([])).unwrap(),
      json!([["committed", 1]])
    );
    assert_eq!(idle.lock().unwrap().len(), 1);
  }

  #[test]
  fn a_reader_commits_on_the_page_thread() {
    let directory = tempfile::tempdir().unwrap();
    let mut state = State::new(Arc::default());
    state.configure(directory.path().join("idb.sqlite"));
    state.meta().unwrap();
    shared(&state.path, |shared| {
      transaction(shared, 1, "a", &["x"], false);
      transaction(shared, 2, "a", &["x"], true);
      shared.transactions[0].owner = state.owner;
    });
    state.active(&json!(1)).unwrap();
    assert_eq!(state.call("commit", &json!([1])).unwrap(), json!(true));
    let started = shared(&state.path, |shared| {
      (shared.transactions.iter())
        .map(|t| (t.id, t.started))
        .collect::<Vec<_>>()
    });
    assert_eq!(started, [(2, true)]);
    assert_eq!(state.call("events", &json!([])).unwrap(), json!([]));
    assert_eq!(state.idle.lock().unwrap().len(), 1);
  }

  #[test]
  fn a_commit_in_flight_holds_the_scope_after_its_context_ends() {
    let directory = tempfile::tempdir().unwrap();
    let mut state = State::new(Arc::default());
    let path = directory.path().join("idb.sqlite");
    state.configure(path.clone());
    state.meta().unwrap();
    // The reader belongs to another context.
    shared(&path, |shared| {
      transaction(shared, 1, "a", &["x"], true);
      transaction(shared, 2, "a", &["x"], false);
      shared.transactions[0].owner = state.owner;
      shared.transactions[1].owner = u64::MAX;
    });
    state.active(&json!(1)).unwrap();
    let idle = state.idle.clone();
    let held = idle.lock().unwrap();
    state.call("commit", &json!([1])).unwrap();
    drop(state);
    let started = || {
      shared(&path, |shared| {
        shared
          .transactions
          .iter()
          .filter(|t| t.started)
          .map(|t| t.id)
          .collect::<Vec<_>>()
      })
    };
    assert_eq!(started(), [1]);
    drop(held);
    let start = std::time::Instant::now();
    while started() != [2] {
      assert!(start.elapsed() < std::time::Duration::from_secs(5));
      std::thread::sleep(std::time::Duration::from_millis(1));
    }
  }

  #[test]
  fn a_writer_of_another_process_does_not_block_the_page() {
    let directory = tempfile::tempdir().unwrap();
    let mut state = State::new(Arc::default());
    state.configure(directory.path().join("idb.sqlite"));
    state.meta().unwrap();
    shared(&state.path, |shared| {
      transaction(shared, 1, "a", &["x"], true);
      shared.transactions[0].owner = state.owner;
    });
    let other = Connection::open(&state.path).unwrap();
    other.exec(c"BEGIN IMMEDIATE").unwrap();
    let start = std::time::Instant::now();
    let error = state.call("generate", &json!([1, 1])).unwrap_err();
    assert!(error.to_string().starts_with("BusyError"), "{error}");
    assert!(start.elapsed() < std::time::Duration::from_millis(500));
    other.exec(c"ROLLBACK").unwrap();
    assert!(state.active(&json!(1)).is_ok());
  }

  #[test]
  fn an_upgrade_in_flight_keeps_its_version_after_its_context_ends() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("idb.sqlite");
    let mut state = State::new(Arc::default());
    state.configure(path.clone());
    state.call("open", &json!(["a", 3])).unwrap();
    let events = state.call("events", &json!([])).unwrap();
    assert_eq!(events[0][0], "upgrade", "{events}");
    state.active(&events[0][5]).unwrap();
    let idle = state.idle.clone();
    let held = idle.lock().unwrap();
    state.call("commit", &json!([events[0][5]])).unwrap();
    drop(state);
    // The next page opens the database before the commit ends.
    let mut next = State::new(Arc::default());
    next.configure(path);
    next.call("open", &json!(["a", 3])).unwrap();
    assert_eq!(next.call("events", &json!([])).unwrap(), json!([]));
    drop(held);
    let start = std::time::Instant::now();
    let events = loop {
      let events = next.call("events", &json!([])).unwrap();
      if events != json!([]) {
        break events;
      }
      assert!(start.elapsed() < std::time::Duration::from_secs(5));
      std::thread::sleep(std::time::Duration::from_millis(1));
    };
    assert_eq!((&events[0][0], &events[0][3]), (&json!("open"), &json!(3)));
  }
}
