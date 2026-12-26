//! The `protocol.handle()` handlers of main, for the requests of pages.
//!
//! A request starts on the network thread, which posts it to main and waits there, so a page thread never waits for
//! main. Main sends the head of the response and then its chunks.

use super::super::url_parser;
use crate::host::link::Link;
use anyhow::{Context, Result, anyhow, bail};
use bytes::Bytes;
use http_body_util::{BodyExt, StreamBody, combinators::UnsyncBoxBody};
use hyper::{Response, body::Frame};
use serde_json::{Value, json};
use std::{
  collections::{HashMap, HashSet},
  sync::{
    Mutex, MutexGuard, PoisonError,
    atomic::{AtomicU8, Ordering},
  },
};
use tokio::sync::{mpsc, oneshot};
use url::Url;

pub(crate) type Body = UnsyncBoxBody<Bytes, anyhow::Error>;

// Main stops reading a response at this many bytes that the page has not taken, and goes on at half of them.
const AHEAD: usize = 1 << 20;

const HANDLERS: u8 = 1;
const STANDARD: u8 = 2;
// A page request and the URL parser read only this while main has no handler and no standard scheme.
static ACTIVE: AtomicU8 = AtomicU8::new(0);

#[derive(Default)]
struct Schemes {
  link: Option<Link>,
  handlers: HashSet<String>,
  standard: HashSet<String>,
  // The schemes with `supportFetchAPI`, and the ones with `corsEnabled`.
  fetch: HashSet<String>,
  cors: HashSet<String>,
  open: HashMap<u64, Open>,
  next: u64,
}

struct Open {
  head: Option<oneshot::Sender<Result<Response<()>>>>,
  chunks: mpsc::UnboundedSender<Chunk>,
  body: Bytes,
  // The bytes that wait for the page, and whether main waits until it takes them.
  ahead: usize,
  paused: bool,
}

enum Chunk {
  Data(Bytes),
  End,
  Failed(String),
}

static SCHEMES: Mutex<Option<Schemes>> = Mutex::new(None);

fn schemes() -> MutexGuard<'static, Option<Schemes>> {
  SCHEMES.lock().unwrap_or_else(PoisonError::into_inner)
}

fn has(flag: u8, test: impl FnOnce(&Schemes) -> bool) -> bool {
  ACTIVE.load(Ordering::Acquire) & flag != 0 && schemes().as_ref().is_some_and(test)
}

/// Whether main handles the requests of `scheme`.
pub(crate) fn handled(scheme: &str) -> bool {
  has(HANDLERS, |schemes| schemes.handlers.contains(scheme))
}

pub(crate) fn standard(scheme: &str) -> bool {
  has(STANDARD, |schemes| schemes.standard.contains(scheme))
}

/// Whether a page request of `kind` can go to the handler of `scheme`. As in Electron, `fetch()` needs
/// `supportFetchAPI`, and XHR and `EventSource` need it or `corsEnabled`. Elements load all schemes.
pub(crate) fn allowed(scheme: &str, kind: Option<&str>) -> bool {
  has(HANDLERS, |schemes| {
    schemes.handlers.contains(scheme)
      && match kind {
        None => schemes.fetch.contains(scheme),
        Some("xhr" | "eventsource") => {
          schemes.fetch.contains(scheme) || schemes.cors.contains(scheme)
        }
        Some(_) => true,
      }
  })
}

pub(crate) fn web(scheme: &str) -> bool {
  matches!(scheme, "http" | "https")
}

// The schemes that omapp loads itself. `app:///` has the files of the bundle.
fn own(scheme: &str) -> bool {
  matches!(scheme, "app" | "file" | "data" | "blob" | "about")
}

/// Whether a request can go on from `from` to `to`. As in Chrome, a website can't redirect to a custom scheme.
pub(crate) fn redirects(from: &Url, to: &Url) -> bool {
  web(to.scheme()) || !web(from.scheme()) && handled(to.scheme())
}

// An open request. When it goes, main stops its handler.
struct Pending {
  id: u64,
  link: Link,
  chunks: mpsc::UnboundedReceiver<Chunk>,
}

impl Pending {
  fn tell(&self, data: Value) {
    self
      .link
      .event("protocol", self.id, Some(data), "omapp:protocol");
  }
}

impl Drop for Pending {
  fn drop(&mut self) {
    let open = schemes()
      .as_mut()
      .and_then(|schemes| schemes.open.remove(&self.id));
    if open.is_some() {
      self.tell(json!({"cancel": true}));
    }
  }
}

/// Asks the handler of main for a page request.
pub(crate) async fn request(
  url: &Url,
  method: &str,
  headers: &[(String, String)],
  body: Bytes,
) -> Result<Response<Body>> {
  let (head, answer) = oneshot::channel();
  let (sender, chunks) = mpsc::unbounded_channel();
  // The handler of a standard scheme gets the same URL as from the `URL` of a page.
  let url = &url[..url::Position::AfterQuery];
  let url = url_parser::parse(url, None, true).map_or_else(|| url.to_owned(), |url| url.href);
  let data = json!({
    "url": url,
    "method": method,
    "headers": headers.iter().filter(|(name, _)| name != "accept-encoding").collect::<Vec<_>>(),
    "body": !body.is_empty(),
  });
  let pending = {
    let mut schemes = schemes();
    let schemes = schemes.as_mut().context("net::ERR_UNKNOWN_URL_SCHEME")?;
    let link = schemes.link.clone().context("net::ERR_FAILED")?;
    schemes.next += 1;
    schemes.open.insert(
      schemes.next,
      Open {
        head: Some(head),
        chunks: sender,
        body,
        ahead: 0,
        paused: false,
      },
    );
    Pending {
      id: schemes.next,
      link,
      chunks,
    }
  };
  pending.tell(data);
  let (parts, ()) = answer.await.context("net::ERR_ABORTED")??.into_parts();
  let body = futures_util::stream::unfold(Some(pending), |pending| async {
    let mut pending = pending?;
    Some(match pending.chunks.recv().await {
      Some(Chunk::Data(data)) => {
        let resume = schemes().as_mut().is_some_and(|schemes| {
          schemes.open.get_mut(&pending.id).is_some_and(|open| {
            open.ahead -= data.len();
            open.paused && open.ahead <= AHEAD / 2 && std::mem::take(&mut open.paused)
          })
        });
        if resume {
          pending.tell(json!({"pull": true}));
        }
        (Ok(Frame::data(data)), Some(pending))
      }
      Some(Chunk::End) => return None,
      Some(Chunk::Failed(error)) => (Err(anyhow!(error)), None),
      None => (Err(anyhow!("net::ERR_ABORTED")), None),
    })
  });
  Ok(Response::from_parts(
    parts,
    BodyExt::boxed_unsync(StreamBody::new(body)),
  ))
}

/// The operations of main: `protocol` with a name and its arguments.
pub(crate) fn call(link: Option<&Link>, args: &Value) -> Result<Value> {
  let mut schemes = schemes();
  let schemes = schemes.get_or_insert_default();
  if schemes.link.is_none() {
    schemes.link = link.cloned();
  }
  let text = |index: usize| args[index].as_str().context("Expected a string");
  let id = || args[1].as_u64().context("Expected a request id");
  match args[0].as_str().context("Expected an operation")? {
    "handle" => {
      let scheme = text(1)?;
      if !own(scheme) {
        schemes.handlers.insert(scheme.into());
      }
    }
    "unhandle" => {
      schemes.handlers.remove(text(1)?);
    }
    // As in Electron, each call replaces the privileges of the last one. Standard schemes stay.
    "privileges" => {
      let list = args[1].as_array().context("Expected schemes")?;
      let with = |name: &str| {
        (list.iter())
          .filter(|item| item["privileges"][name] == true)
          .filter_map(|item| item["scheme"].as_str())
          .map(str::to_ascii_lowercase)
          .filter(|scheme| !own(scheme))
          .collect::<HashSet<_>>()
      };
      schemes.standard.extend(with("standard"));
      (schemes.fetch, schemes.cors) = (with("supportFetchAPI"), with("corsEnabled"));
    }
    "body" => {
      return Ok(match schemes.open.get_mut(&id()?) {
        Some(open) => crate::engine::payload::write(std::mem::take(&mut open.body)),
        None => Value::Null,
      });
    }
    // Gives whether the request still waits for the body.
    "head" => {
      let Some(open) = schemes.open.get_mut(&id()?) else {
        return Ok(json!(false));
      };
      let status = args[2].as_u64().context("Expected a status")?;
      let mut response = Response::builder().status(u16::try_from(status)?);
      let list: Vec<(String, String)> = serde_json::from_value(args[3].clone())?;
      // The body of a `Response` has no encoding, so its encoded size is wrong too.
      let encoded = (list.iter()).any(|(name, _)| name.eq_ignore_ascii_case("content-encoding"));
      for (name, value) in &list {
        if !encoded
          || !name.eq_ignore_ascii_case("content-encoding")
            && !name.eq_ignore_ascii_case("content-length")
        {
          // A header value is Latin-1 text.
          let value: Vec<u8> = (value.chars())
            .map(|c| u8::try_from(c).context("Invalid header value"))
            .collect::<Result<_>>()?;
          response = response.header(name, value);
        }
      }
      let head = open.head.take().context("The response has started")?;
      return Ok(json!(head.send(Ok(response.body(())?)).is_ok()));
    }
    // Gives false when main must wait for a pull.
    "chunk" => {
      if let Some(open) = schemes.open.get_mut(&id()?) {
        let data = Bytes::from(crate::web::bytes(&args[2])?);
        open.ahead += data.len();
        open.paused = open.ahead >= AHEAD;
        let _ = open.chunks.send(Chunk::Data(data));
        return Ok(json!(!open.paused));
      }
    }
    // The request ends here, so its `Pending` has nothing to cancel.
    "end" => {
      if let Some(open) = schemes.open.remove(&id()?) {
        let _ = open.chunks.send(Chunk::End);
      }
    }
    "fail" => {
      if let Some(open) = schemes.open.remove(&id()?) {
        let error = text(2)?.to_owned();
        let _ = match open.head {
          Some(head) => head.send(Err(anyhow!(error))).is_ok(),
          None => open.chunks.send(Chunk::Failed(error)).is_ok(),
        };
      }
    }
    op => bail!("Unknown protocol operation {op}"),
  }
  let flags = [(HANDLERS, &schemes.handlers), (STANDARD, &schemes.standard)];
  let flags = (flags.iter())
    .filter(|(_, names)| !names.is_empty())
    .fold(0, |flags, (flag, _)| flags | flag);
  ACTIVE.store(flags, Ordering::Release);
  Ok(Value::Null)
}
