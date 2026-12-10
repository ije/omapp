use super::{
  Host, WORKER_PAGE,
  context::{JsContext, NEXT},
};
use crate::{
  dom::Document,
  jsc::{JavaScriptCore, Role, payload::Payload},
  web::worker::Job,
};
use anyhow::Result;
use serde_json::{Value, json};
use std::{
  cell::RefCell,
  rc::Rc,
  sync::{atomic::Ordering, mpsc},
};

// Runs the script of a worker in a new JavaScript context, on the worker thread.
pub(crate) fn run(mut job: Job) -> Result<()> {
  let host = Rc::new(RefCell::new(Host::new(std::mem::take(&mut job.app))));
  let role = if job.native {
    Role::Main
  } else {
    host.borrow().store.borrow_mut().pages.insert(
      WORKER_PAGE,
      crate::render::Page {
        doc: Document::parse("<html><body></body></html>"),
        dirty: false,
        ..Default::default()
      },
    );
    Role::Renderer(WORKER_PAGE)
  };
  let api = JavaScriptCore::load()?;
  let engine = JsContext::new_interruptible(api.clone(), host, role, Some(job.stop.clone()))?;
  // Declared after the engine, so it is cleared before the VM goes away.
  struct Clear(crate::web::worker::Running);
  impl Drop for Clear {
    fn drop(&mut self) {
      self
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    }
  }
  *job
    .running
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(api.terminator());
  let _clear = Clear(job.running.clone());
  // A shared worker keeps its own `name` and `close()`.
  // Workers of `node:worker_threads` have no `self`, and they keep the web storage of the main process, as in Node.js.
  let node = job.ends;
  engine.eval(&format!("for (const name of ['document', 'window', 'screen', 'screenX', 'screenY', 'screenLeft', 'screenTop', 'outerWidth', 'outerHeight', {}'opener', 'closed', 'focus', 'blur', 'print', 'stop', ...('onconnect' in globalThis ? [] : ['name', 'close'])]) delete globalThis[name];{}", if node {""} else {"'localStorage', 'sessionStorage', "}, if node {""} else {"globalThis.self=globalThis;"}), "omapp:worker-scope")?;
  if node {
    engine.eval(super::context::NODE_GLOBALS, "omapp:node-globals")?;
  }
  if job.native {
    engine.eval(
      if node {
        "Object.defineProperty(globalThis, 'require', { value: globalThis.__omapp.module.createRequire(), writable: true, configurable: true });"
      } else {
        "globalThis.require = globalThis.__omapp.module.createRequire(); globalThis.onmessage = null;"
      },
      "omapp:worker-modules",
    )?;
  }
  job.online();
  engine.eval_page(std::str::from_utf8(&job.source)?, &job.url)?;
  while engine.eval_page(NEXT, &job.url)? == "true" {}
  let (stop, inbox) = (&job.stop, &job.inbox);
  if stop.load(Ordering::Acquire) {
    return Ok(());
  }
  engine.run_idle(
    job.ends,
    false,
    |wait| match wait {
      Some(wait) => inbox.recv_timeout(wait),
      None => inbox
        .recv()
        .map_err(|_| mpsc::RecvTimeoutError::Disconnected),
    },
    |message| {
      match message {
        Ok(message) => {
          for message in std::iter::once(message).chain(inbox.try_iter().take(63)) {
            // A message has its text and, from a shared worker connection, its port. A port alone connects.
            let port = message.value[1].as_u64().unwrap_or(0);
            match &message.value[0] {
              // The text goes to JavaScript as a string with one copy, and the buffers as an array after it.
              Value::String(_) => {
                let Payload { mut value, buffers } = message;
                if let Some(items) = value.as_array_mut() {
                  items.resize(2, Value::Null);
                  items.push(
                    (0..buffers.len())
                      .map(|index| json!({"$omappBytes": index}))
                      .collect(),
                  );
                }
                engine.deliver("__omappWorkerReceive", Payload { value, buffers })?;
              }
              Value::Number(port) => {
                engine.call("__omappWorkerConnect", &[&port.to_string()])?;
              }
              Value::Null if message.value[1].is_u64() => {
                engine.call("__omappWorkerDisconnect", &[&port.to_string()])?;
              }
              _ => {}
            }
          }
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {}
        Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(false),
      }
      Ok(!stop.load(Ordering::Acquire))
    },
  )?;
  Ok(())
}
