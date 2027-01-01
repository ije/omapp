use crate::engine::payload::Payload;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
  cell::RefCell,
  collections::HashMap,
  fmt::Write,
  sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc,
  },
};

#[derive(Clone)]
enum Event {
  Online,
  // The JSON text of a message. The parent gets it as it is and parses it once.
  Message(String, Vec<bytes::Bytes>),
  Error(Value),
  Exit(i32),
}

struct Port {
  events: mpsc::Sender<Event>,
  // The `events` flag of the owner context, so it polls workers only after a wake that brought events.
  woken: Arc<AtomicBool>,
  wake: crate::engine::Waker,
}
// The connections of a worker: one with ID 0 for a dedicated worker, and one for each `new SharedWorker()` of a
// shared worker, with the ID of its link in the page.
type Ports = Arc<Mutex<HashMap<u64, Port>>>;
// The bundle, the script URL and the name of a shared worker.
type Key = (usize, String, String);

struct Shared {
  id: u64,
  worker: Worker,
  ports: Ports,
}
// The shared workers of the process, which pages of all windows connect to.
static SHARED: std::sync::LazyLock<Mutex<HashMap<Key, Shared>>> =
  std::sync::LazyLock::new(Default::default);

struct Parent {
  ports: Ports,
  // The name and the URL of a shared worker.
  name: Option<String>,
  url: Option<String>,
  data: Value,
  id: u64,
  // A worker of `node:worker_threads`, which has no page globals.
  node: bool,
  // The window of the page that made a dedicated worker, for its user agent.
  window: Option<u64>,
  stop: Arc<AtomicBool>,
  received: Vec<bytes::Bytes>,
  code: Option<i32>,
}

// As in browsers, a worker whose script does not load gives its parent an `error` event with no details.
pub(crate) fn failed(message: &str) {
  notify(
    None,
    Event::Error(json!({"message": message, "load": true})),
  );
}

pub(crate) fn in_worker() -> bool {
  PARENT.with(|parent| parent.borrow().is_some())
}

pub(crate) fn window() -> Option<u64> {
  PARENT.with(|parent| parent.borrow().as_ref().and_then(|parent| parent.window))
}

pub(crate) fn exit(code: i32) -> bool {
  PARENT.with(|parent| {
    parent.borrow_mut().as_mut().is_some_and(|parent| {
      parent.code = Some(code);
      parent.stop.store(true, Ordering::Release);
      true
    })
  })
}
thread_local! { static PARENT: RefCell<Option<Parent>> = const { RefCell::new(None) }; }

// Sends an event of the worker on this thread to one connection, or to all with `None`.
fn notify(port: Option<u64>, event: Event) -> bool {
  PARENT.with(|parent| {
    let parent = parent.borrow();
    let Some(parent) = parent.as_ref() else {
      return false;
    };
    let ports = parent.ports.lock().unwrap_or_else(PoisonError::into_inner);
    let send = |port: &Port, event| {
      let sent = port.events.send(event).is_ok();
      port.woken.store(true, Ordering::Release);
      port.wake.wake();
      sent
    };
    match port {
      Some(port) => ports.get(&port).is_some_and(|port| send(port, event)),
      None => {
        for port in ports.values() {
          send(port, event.clone());
        }
        true
      }
    }
  })
}

// The buffers of a message, in the order of its arguments. A number is memory that `web.buffer.take` moved or
// shared, and other bytes still belong to the caller, so they are copied.
fn buffers(items: Option<&[Value]>) -> Result<Vec<bytes::Bytes>> {
  let items = items.unwrap_or_default();
  // Take all the held memory first, so that an error does not leave some of it behind.
  let held: Vec<_> = items
    .iter()
    .map(|item| item.as_u64().map(crate::engine::payload::held))
    .collect();
  items
    .iter()
    .zip(held)
    .map(|(item, held)| match held {
      Some(bytes) => bytes.context("Expected held memory"),
      None => crate::engine::payload::read(item).context("Expected message bytes")?,
    })
    .collect()
}
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

struct Subscriber {
  // Pages and their workers reach only each other, and native contexts only each other.
  page: bool,
  events: Arc<AtomicBool>,
  names: Vec<String>,
  queue: Vec<(String, Payload)>,
  wake: crate::engine::Waker,
}
static CHANNELS: std::sync::LazyLock<std::sync::Mutex<HashMap<u64, Subscriber>>> =
  std::sync::LazyLock::new(Default::default);
// A `MessagePort` that went to another context is a pair of channel names with this prefix and the ends `a` and `b`.
// Each name has one reader. The messages of a name without a reader, as one on its way to another context, wait in
// its mailbox. `None` is an end that closed: messages to it are dropped. Lock `CHANNELS` first.
const PORT: &str = "\0port:";
static MAILBOXES: std::sync::LazyLock<Mutex<HashMap<String, Option<Vec<Payload>>>>> =
  std::sync::LazyLock::new(Default::default);

// A message of a channel: its text, then its buffers.
fn payload(mut message: Vec<Value>) -> Result<Payload> {
  let buffers = buffers(message.get(1..))?;
  for (index, item) in message.iter_mut().skip(1).enumerate() {
    *item = json!({"$omappBytes": index});
  }
  Ok(Payload {
    value: Value::Array(message),
    buffers,
  })
}

// The VM of a worker while its thread runs, and the function that stops its script from another thread.
pub(crate) type Running = Arc<std::sync::Mutex<Option<crate::engine::Terminator>>>;

struct Worker {
  input: mpsc::Sender<Payload>,
  stop: Arc<AtomicBool>,
  running: Running,
}

// A connection of this context to a worker.
struct Link {
  events: mpsc::Receiver<Event>,
  input: mpsc::Sender<Payload>,
  owner: Owner,
}
enum Owner {
  // A dedicated worker ends with its link.
  Thread(Worker),
  // A shared worker ends with its last link. The link has this port in the worker.
  Shared(Key, u64),
}
impl Drop for Link {
  fn drop(&mut self) {
    let Owner::Shared(key, id) = &self.owner else {
      return;
    };
    let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
    // The entry can be a new worker with the same key, after the old one ended.
    let last = shared.get(key).is_some_and(|entry| {
      let mut ports = entry.ports.lock().unwrap_or_else(PoisonError::into_inner);
      ports.remove(id).is_some() && ports.is_empty()
    });
    if last {
      shared.remove(key);
    } else {
      // The worker closes its side of the port.
      let _ = self.input.send(json!([null, id]).into());
    }
  }
}
impl Worker {
  fn stop(&self) {
    self.stop.store(true, Ordering::Release);
    let _ = self.input.send(Value::Null.into());
    // The flag stops a script only while it runs. This also ends a wait in `Atomics.wait`.
    let running = self
      .running
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(terminator) = &*running {
      terminator.terminate();
    }
  }
}
impl Drop for Worker {
  fn drop(&mut self) {
    self.stop();
  }
}

// The script of a worker: its text, a file of the app that the worker thread reads, or a module that it imports.
pub(crate) enum Script {
  Text(bytes::Bytes),
  File(std::path::PathBuf),
  Module,
}

// The script of a new worker, for the function that runs it in a JavaScript context on the worker thread.
pub(crate) struct Job {
  pub(crate) app: crate::bundle::AppInfo,
  pub(crate) source: Script,
  // The name of the script in stacks: its bundled file, so a build's source map of that name applies.
  pub(crate) url: String,
  // Main process and preload workers get the Node.js APIs.
  pub(crate) native: bool,
  // Ends when it has no work left, like a worker of `node:worker_threads`.
  pub(crate) ends: bool,
  pub(crate) stop: Arc<AtomicBool>,
  pub(crate) inbox: mpsc::Receiver<Payload>,
  pub(crate) running: Running,
}

impl Job {
  // Tells the parent that the worker runs.
  pub(crate) fn online(&self) {
    notify(None, Event::Online);
  }
}

pub(crate) type Run = fn(Job) -> Result<()>;

pub(crate) struct State {
  workers: HashMap<u64, Link>,
  app: crate::bundle::AppInfo,
  channels: Vec<u64>,
  page: bool,
  window: Option<u64>,
  events: Arc<AtomicBool>,
  run: Run,
}

// Close one end and return the peer's name. When both ends close, neither keeps a mailbox.
fn close_port(mailboxes: &mut HashMap<String, Option<Vec<Payload>>>, name: &str) -> String {
  mailboxes.remove(name);
  let mut peer = name.to_owned();
  let end = if peer.pop() == Some('a') { 'b' } else { 'a' };
  peer.push(end);
  if matches!(mailboxes.get(&peer), Some(None)) {
    mailboxes.remove(&peer);
  } else {
    mailboxes.insert(name.to_owned(), None);
  }
  peer
}

// A preload context ends without its thread ending, so its subscribers leave with its state. Their ports close, or
// the messages that their peers post wait in mailboxes forever. The peers get "0", as from `close()` of a port.
impl Drop for State {
  fn drop(&mut self) {
    if self.channels.is_empty() {
      return;
    }
    let mut channels = CHANNELS
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut mailboxes = MAILBOXES.lock().unwrap_or_else(PoisonError::into_inner);
    for id in &self.channels {
      for name in channels.remove(id).into_iter().flat_map(|gone| gone.names) {
        if name.starts_with(PORT) {
          let peer = close_port(&mut mailboxes, &name);
          let closed = Payload::from(json!(["0"]));
          if let Some(subscriber) = channels
            .values_mut()
            .find(|subscriber| subscriber.names.contains(&peer))
          {
            subscriber.queue.push((peer, closed));
            subscriber.events.store(true, Ordering::Release);
            subscriber.wake.wake();
          } else if let Some(Some(waiting)) = mailboxes.get_mut(&peer) {
            waiting.push(closed);
          }
        }
      }
    }
  }
}

impl State {
  pub(crate) fn new(run: Run, page: bool, events: Arc<AtomicBool>) -> Self {
    Self {
      workers: HashMap::new(),
      app: crate::bundle::AppInfo::default(),
      channels: Vec::new(),
      page,
      window: None,
      events,
      run,
    }
  }

  pub(crate) fn configure(&mut self, app: &crate::bundle::AppInfo, window: Option<u64>) {
    self.app = app.clone();
    self.window = self::window().or(window);
  }

  // The script of a new worker: a bundled script or another file of the app for its URL, or the text of a data: or
  // blob: URL. `app` is true for an app URL, or "module" for a module worker.
  fn source(&self, source: &Value, app: &Value, native: bool) -> Result<(Script, String)> {
    let source = source.as_str().context("Expected worker source")?;
    if app != true && app != "module" {
      ensure!(
        native || self.app.features.has(crate::bundle::Feature::JsExecute),
        "Page workers from data: and blob: URLs need the jsExecute feature"
      );
      return Ok((
        Script::Text(source.to_owned().into()),
        "omapp:worker".into(),
      ));
    }
    let name = source
      .strip_prefix("app:///")
      .context("Expected an app URL")?;
    if let Some(script) = self.app.scripts.get(name) {
      return Ok((Script::Text(script.clone()), name.to_owned()));
    }
    // The same files as `fetch()` of an app URL.
    let path = crate::bundle::app_asset(&self.app.assets, &url::Url::parse(source)?)
      .with_context(|| format!("Missing worker script: {source}"))?;
    let script = if app == "module" {
      Script::Module
    } else {
      Script::File(path)
    };
    Ok((script, source.to_owned()))
  }

  fn spawn(
    &self,
    (source, url): (Script, String),
    native: bool,
    ends: bool,
    data: Payload,
    ports: Ports,
    key: Option<Key>,
  ) -> Result<(u64, Worker)> {
    // A worker gets the bundled scripts and assets of the app, not its native addons.
    let app = crate::bundle::AppInfo {
      name: Some(self.app.name.as_deref().unwrap_or("omapp").into()),
      packaged: self.app.packaged,
      production: self.app.production,
      features: self.app.features,
      scripts: self.app.scripts.clone(),
      assets: self.app.assets.clone(),
      ..Default::default()
    };
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let (input, inbox) = mpsc::channel::<Payload>();
    let stop = Arc::new(AtomicBool::new(false));
    let cancelled = stop.clone();
    let running = Running::default();
    let own = input.clone();
    let run = self.run;
    let job = Job {
      app,
      source,
      url,
      native,
      ends,
      stop: cancelled.clone(),
      inbox,
      running: running.clone(),
    };
    let (name, location) = key
      .as_ref()
      .map(|key| (key.2.clone(), key.1.clone()))
      .unzip();
    // A shared worker serves the pages of all windows.
    let window = if key.is_none() { self.window } else { None };
    std::thread::Builder::new()
      .name(format!("omapp-worker-{id}"))
      .spawn(move || {
        crate::engine::Waker::install(move || {
          let _ = own.send(Value::Null.into());
        });
        PARENT.with(|parent| {
          *parent.borrow_mut() = Some(Parent {
            ports,
            name,
            url: location,
            data: data.value,
            id,
            node: ends,
            window,
            stop: cancelled.clone(),
            received: data.buffers,
            code: None,
          })
        });
        // A panic must still end the worker with its error and exit events, so that `terminate()` resolves.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(job)))
          .unwrap_or_else(|_| Err(anyhow::anyhow!("Worker thread panicked")));
        if let Some(key) = key {
          let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
          if shared.get(&key).is_some_and(|entry| entry.id == id) {
            shared.remove(&key);
          }
        }
        let terminated = cancelled.load(Ordering::Acquire);
        let code = PARENT
          .with(|parent| parent.borrow().as_ref().and_then(|parent| parent.code))
          .unwrap_or(if result.is_ok() && !terminated { 0 } else { 1 });
        if !terminated && let Err(error) = &result {
          notify(None, Event::Error(json!({"message":format!("{error:#}")})));
        }
        notify(None, Event::Exit(code));
        PARENT.with(|parent| *parent.borrow_mut() = None);
      })?;
    Ok((
      id,
      Worker {
        input,
        stop,
        running,
      },
    ))
  }

  pub(crate) fn call(&mut self, op: &str, args: &mut Value) -> Result<Value> {
    match op {
      "info" => Ok(PARENT.with(|parent| {
        parent.borrow().as_ref().map_or(
          json!({"main":true,"id":0,"data":null}),
          |p| json!({"main":false,"id":p.id,"data":p.data,"name":p.name,"url":p.url,"node":p.node}),
        )
      })),
      "post" => {
        let buffers = buffers(args.as_array().and_then(|args| args.get(2..)))?;
        let Value::String(text) = args[1].take() else {
          bail!("Expected worker message");
        };
        // A page that closed drops the messages of a shared worker to it.
        let shared = PARENT.with(|parent| parent.borrow().as_ref().map(|p| p.name.is_some()));
        ensure!(
          notify(args[0].as_u64(), Event::Message(text, buffers)) || shared == Some(true),
          "Worker parent is closed"
        );
        Ok(Value::Null)
      }
      "error" => {
        notify(
          None,
          Event::Error(json!({
              "message": args[0], "filename": args[1], "lineno": args[2], "colno": args[3], "uncaught": true,
          })),
        );
        Ok(Value::Null)
      }
      // The script of a module worker or one of its imports did not load.
      "failed" => {
        failed(args[0].as_str().unwrap_or_default());
        Ok(Value::Null)
      }
      "buffers" => Ok(json!(
        PARENT
          .with(|parent| parent
            .borrow_mut()
            .as_mut()
            .map(|parent| std::mem::take(&mut parent.received)))
          .unwrap_or_default()
          .into_iter()
          .map(crate::engine::payload::write)
          .collect::<Vec<_>>()
      )),
      "close" => {
        PARENT.with(|parent| {
          if let Some(parent) = parent.borrow_mut().as_mut() {
            // A worker that closes itself ends cleanly.
            parent.code.get_or_insert(0);
            parent.stop.store(true, Ordering::Release);
          }
        });
        Ok(Value::Null)
      }
      "channel.open" => {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        CHANNELS
          .lock()
          .unwrap_or_else(std::sync::PoisonError::into_inner)
          .insert(
            id,
            Subscriber {
              page: self.page,
              events: self.events.clone(),
              names: Vec::new(),
              queue: Vec::new(),
              wake: crate::engine::Waker::current(),
            },
          );
        self.channels.push(id);
        Ok(json!(id))
      }
      "channel.subscribe" => {
        let name = args[1]
          .as_str()
          .context("Expected channel name")?
          .to_owned();
        let name = name.as_str();
        let mut channels = CHANNELS
          .lock()
          .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(subscriber) = channels.get_mut(&args[0].as_u64().context("Expected subscriber")?)
        else {
          return Ok(Value::Null);
        };
        subscriber.names.retain(|other| other != name);
        if args[2] == true {
          subscriber.names.push(name.to_owned());
        }
        if !name.starts_with(PORT) {
          return Ok(Value::Null);
        }
        let mut mailboxes = MAILBOXES.lock().unwrap_or_else(PoisonError::into_inner);
        if args[2] == true {
          if let Some(Some(waiting)) = mailboxes.remove(name)
            && !waiting.is_empty()
          {
            subscriber.queue.extend(
              waiting
                .into_iter()
                .map(|message| (name.to_owned(), message)),
            );
            subscriber.events.store(true, Ordering::Release);
            subscriber.wake.wake();
          }
        } else if let Some(pending) = args.get_mut(3).and_then(Value::as_array_mut) {
          // The end goes to another context: the messages that it did not read yet wait for it, in order.
          let mut waiting = pending
            .drain(..)
            .map(|message| match message {
              Value::Array(message) => payload(message),
              _ => bail!("Expected port message"),
            })
            .collect::<Result<Vec<_>>>()?;
          let (read, other) = std::mem::take(&mut subscriber.queue)
            .into_iter()
            .partition(|(other, _)| other == name);
          subscriber.queue = other;
          waiting.extend(
            read
              .into_iter()
              .map(|(_, message): (String, Payload)| message),
          );
          if let Some(Some(later)) = mailboxes.remove(name) {
            waiting.extend(later);
          }
          mailboxes.insert(name.to_owned(), Some(waiting));
        } else {
          subscriber.queue.retain(|(other, _)| other != name);
          close_port(&mut mailboxes, name);
        }
        Ok(Value::Null)
      }
      "channel.post" => {
        let id = args[0].as_u64().context("Expected subscriber")?;
        let name = args[1]
          .as_str()
          .context("Expected channel name")?
          .to_owned();
        let message = payload(
          args
            .as_array_mut()
            .context("Expected channel message")?
            .split_off(2),
        )?;
        let mut channels = CHANNELS
          .lock()
          .unwrap_or_else(std::sync::PoisonError::into_inner);
        if name.starts_with(PORT) {
          if let Some(subscriber) = channels
            .values_mut()
            .find(|subscriber| subscriber.names.contains(&name))
          {
            subscriber.queue.push((name, message));
            subscriber.events.store(true, Ordering::Release);
            subscriber.wake.wake();
          } else if let Some(waiting) = MAILBOXES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(name)
            .or_insert_with(|| Some(Vec::new()))
          {
            waiting.push(message);
          }
          return Ok(Value::Null);
        }
        for (other, subscriber) in channels.iter_mut() {
          if *other == id || subscriber.page != self.page || !subscriber.names.contains(&name) {
            continue;
          }
          // A reader that fell this far behind misses new messages until it reads. It stays
          // subscribed: only its own end removes it.
          if subscriber.queue.len() < 4096 {
            subscriber.queue.push((name.clone(), message.clone()));
          }
          subscriber.events.store(true, Ordering::Release);
          subscriber.wake.wake();
        }
        Ok(Value::Null)
      }
      "channel.poll" => {
        let queue = CHANNELS
          .lock()
          .unwrap_or_else(std::sync::PoisonError::into_inner)
          .get_mut(&args[0].as_u64().context("Expected subscriber")?)
          .map(|subscriber| std::mem::take(&mut subscriber.queue))
          .unwrap_or_default();
        Ok(json!(
          queue
            .into_iter()
            .map(|(name, message)| json!({"name": name, "data": message.into_value()}))
            .collect::<Vec<_>>()
        ))
      }
      "start" => {
        // The worker data comes like a message: its text, then its buffers.
        let received = buffers(args.as_array().and_then(|args| args.get(5..)))?;
        ensure!(self.workers.len() < 64, "Too many workers");
        let native = args[1] == true;
        let source = self.source(&args[0], &args[2], native)?;
        let (output, events) = mpsc::channel::<Event>();
        let ports = HashMap::from([(
          0,
          Port {
            events: output,
            woken: self.events.clone(),
            wake: crate::engine::Waker::current(),
          },
        )]);
        // Web workers must not end when idle: they wait for messages.
        let data = Payload {
          value: args[4].take(),
          buffers: received,
        };
        let (id, worker) = self.spawn(
          source,
          native,
          native && args[3] == true,
          data,
          Arc::new(Mutex::new(ports)),
          None,
        )?;
        let input = worker.input.clone();
        self.workers.insert(
          id,
          Link {
            events,
            input,
            owner: Owner::Thread(worker),
          },
        );
        Ok(json!(id))
      }
      "shared" => {
        ensure!(self.workers.len() < 64, "Too many workers");
        let url = args[0].as_str().context("Expected worker URL")?;
        let key: Key = (
          Arc::as_ptr(&self.app.scripts) as usize,
          url.to_owned(),
          args[1].as_str().unwrap_or_default().to_owned(),
        );
        let port = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let (output, events) = mpsc::channel::<Event>();
        let target = Port {
          events: output,
          woken: self.events.clone(),
          wake: crate::engine::Waker::current(),
        };
        let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
        let input = match shared.get(&key) {
          Some(entry) => {
            entry
              .ports
              .lock()
              .unwrap_or_else(PoisonError::into_inner)
              .insert(port, target);
            entry.worker.input.clone()
          }
          None => {
            let source = self.source(&args[2], &args[3], false)?;
            let ports = Arc::new(Mutex::new(HashMap::from([(port, target)])));
            let (id, worker) = self.spawn(
              source,
              false,
              false,
              Value::Null.into(),
              ports.clone(),
              Some(key.clone()),
            )?;
            let input = worker.input.clone();
            shared.insert(key.clone(), Shared { id, worker, ports });
            input
          }
        };
        drop(shared);
        // The worker fires `connect` for this message.
        let _ = input.send(json!([port]).into());
        self.workers.insert(
          port,
          Link {
            events,
            input,
            owner: Owner::Shared(key, port),
          },
        );
        Ok(json!(port))
      }
      "send" => {
        let id = args[0].as_u64().context("Expected worker ID")?;
        let mut message = args
          .as_array_mut()
          .context("Expected worker message")?
          .split_off(1);
        let buffers = buffers(message.get(1..))?;
        message.truncate(1);
        // A worker can end before its parent reads the exit event. As in browsers, the message is dropped.
        if let Some(link) = self.workers.get(&id) {
          if let Owner::Shared(_, port) = link.owner {
            message.push(json!(port));
          }
          let _ = link.input.send(Payload {
            value: Value::Array(message),
            buffers,
          });
        }
        Ok(Value::Null)
      }
      "terminate" => {
        if let Some(Link {
          owner: Owner::Thread(worker),
          ..
        }) = self
          .workers
          .get(&args[0].as_u64().context("Expected worker ID")?)
        {
          worker.stop();
        }
        Ok(Value::Null)
      }
      "poll" => {
        let (mut events, mut more) = (String::from("["), false);
        self.workers.retain(|id, link| {
          for index in 0..=64 {
            // The rest waits for the next tick, and nothing else wakes the thread for it.
            if index == 64 {
              more = true;
              break;
            }
            let event = match link.events.try_recv() {
              Ok(event) => event,
              Err(mpsc::TryRecvError::Empty) => break,
              Err(mpsc::TryRecvError::Disconnected) => return false,
            };
            if events.len() > 1 {
              events.push(',');
            }
            let _ = match event {
              Event::Online => write!(events, r#"{{"kind":"online","id":{id}}}"#),
              Event::Message(text, buffers) => {
                let _ = write!(events, r#"{{"kind":"message","id":{id},"data":[{text}"#);
                for bytes in buffers {
                  let _ = write!(events, ",{}", crate::engine::payload::write(bytes));
                }
                write!(events, "]}}")
              }
              Event::Error(mut error) => {
                error["kind"] = json!("error");
                error["id"] = json!(id);
                write!(events, "{error}")
              }
              Event::Exit(code) => {
                let _ = write!(events, r#"{{"kind":"exit","id":{id},"code":{code}}}"#);
                return false;
              }
            };
          }
          true
        });
        if more {
          self.events.store(true, Ordering::Release);
          crate::engine::Waker::current().wake();
        }
        events.push(']');
        Ok(crate::engine::payload::raw(events))
      }
      _ => bail!("Unsupported worker operation: {op}"),
    }
  }
}

#[cfg(test)]
mod tests {
  #[test]
  fn dropped_contexts_remove_their_channel_subscribers() {
    let mut state = super::State::new(|_| Ok(()), false, Default::default());
    let id = state
      .call("channel.open", &mut serde_json::Value::Null)
      .unwrap()
      .as_u64()
      .unwrap();
    assert!(super::CHANNELS.lock().unwrap().contains_key(&id));
    drop(state);
    assert!(!super::CHANNELS.lock().unwrap().contains_key(&id));
  }

  #[test]
  fn ports_of_dropped_contexts_drop_new_messages() {
    use serde_json::json;
    let mut state = super::State::new(|_| Ok(()), false, Default::default());
    let id = state.call("channel.open", &mut json!(null)).unwrap();
    let name = "\0port:dropped-test:a";
    state
      .call("channel.subscribe", &mut json!([id, name, true]))
      .unwrap();
    drop(state);
    let mut peer = super::State::new(|_| Ok(()), false, Default::default());
    let other = peer.call("channel.open", &mut json!(null)).unwrap();
    for _ in 0..3 {
      peer
        .call("channel.post", &mut json!([other, name, "1"]))
        .unwrap();
    }
    assert!(matches!(
      super::MAILBOXES.lock().unwrap().get(name),
      Some(None)
    ));
  }

  #[test]
  fn ports_of_dropped_contexts_close_their_peers() {
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    let events = std::sync::Arc::new(AtomicBool::new(false));
    let mut state = super::State::new(|_| Ok(()), false, Default::default());
    let mut peer = super::State::new(|_| Ok(()), false, events.clone());
    let id = state.call("channel.open", &mut json!(null)).unwrap();
    let other = peer.call("channel.open", &mut json!(null)).unwrap();
    let names = ["\0port:close-test:a", "\0port:close-test:b"];
    state
      .call("channel.subscribe", &mut json!([id, names[0], true]))
      .unwrap();
    peer
      .call("channel.subscribe", &mut json!([other, names[1], true]))
      .unwrap();
    drop(state);
    assert!(events.load(Relaxed));
    assert_eq!(
      peer.call("channel.poll", &mut json!([other])).unwrap(),
      json!([{"name": names[1], "data": ["0"]}])
    );
    peer
      .call("channel.subscribe", &mut json!([other, names[1], false]))
      .unwrap();
    let mailboxes = super::MAILBOXES.lock().unwrap();
    assert!(names.iter().all(|name| !mailboxes.contains_key(*name)));
  }

  #[test]
  fn a_poll_that_leaves_messages_wakes_the_thread_again() {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    let woken = std::sync::Arc::new(AtomicBool::new(false));
    let flag = woken.clone();
    crate::engine::Waker::install(move || flag.store(true, Relaxed));
    let events = std::sync::Arc::new(AtomicBool::new(false));
    let mut state = super::State::new(
      |_| {
        for index in 0..100 {
          super::notify(None, super::Event::Message(index.to_string(), Vec::new()));
        }
        Ok(())
      },
      false,
      events.clone(),
    );
    let mut start = serde_json::json!(["", true, false, false, null]);
    state.call("start", &mut start).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(50));
    let (mut seen, mut full) = (String::new(), false);
    for _ in 0..500 {
      woken.store(false, Relaxed);
      events.store(false, Relaxed);
      let poll = state.call("poll", &mut serde_json::Value::Null).unwrap();
      let text = poll["$omappRaw"].as_str().unwrap();
      if text.matches(r#""kind":"message""#).count() == 64 {
        assert!(
          woken.load(Relaxed) && events.load(Relaxed),
          "a full poll must wake the thread again and flag its events"
        );
        full = true;
      }
      seen += text;
      if seen.contains(r#""kind":"exit""#) {
        break;
      }
      std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(full, "{seen}");
    assert_eq!(seen.matches(r#""kind":"message""#).count(), 100);
  }

  #[test]
  fn a_worker_thread_that_panics_reports_an_error_and_its_exit() {
    let mut state = super::State::new(|_| panic!("test panic"), false, Default::default());
    let mut start = serde_json::json!(["", true, false, false, null]);
    state.call("start", &mut start).unwrap();
    let mut events = String::new();
    for _ in 0..500 {
      let poll = state.call("poll", &mut serde_json::Value::Null).unwrap();
      events += poll["$omappRaw"].as_str().unwrap();
      if events.contains(r#""kind":"exit""#) {
        break;
      }
      std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(events.contains("Worker thread panicked"), "{events}");
    assert!(events.contains(r#""code":1"#), "{events}");
  }
}
