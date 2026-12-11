use crate::host::link::Link;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
  collections::HashMap,
  sync::{
    Mutex, PoisonError,
    atomic::{AtomicU8, AtomicU64, Ordering},
  },
};
use url::Url;

// The `session.webRequest` listeners of main that can change page requests, as bits of `ACTIVE`.
const BEFORE_REQUEST: usize = 0;
const BEFORE_SEND_HEADERS: usize = 1;
const HEADERS_RECEIVED: usize = 2;
const NAMES: [&str; 3] = [
  "onBeforeRequest",
  "onBeforeSendHeaders",
  "onHeadersReceived",
];

// A page request reads only this while no listener is set.
static ACTIVE: AtomicU8 = AtomicU8::new(0);
static NEXT: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
struct Hooks {
  link: Option<Link>,
  filters: [Option<Filter>; 3],
  waiting: HashMap<u64, tokio::sync::oneshot::Sender<Value>>,
  next: u64,
}

static HOOKS: Mutex<Option<Hooks>> = Mutex::new(None);

struct Filter {
  urls: Vec<Pattern>,
  exclude: Vec<Pattern>,
  types: Option<Vec<String>>,
}

// A Chromium URL pattern: `<all_urls>`, or `scheme://host/path` with `*` globs.
enum Pattern {
  All,
  Parts {
    scheme: String,
    host: String,
    port: Option<String>,
    path: String,
  },
}

impl Pattern {
  fn parse(text: &str) -> Result<Self> {
    if text == "<all_urls>" {
      return Ok(Self::All);
    }
    let invalid = || anyhow::anyhow!("Invalid url pattern {text}");
    let (scheme, rest) = text.split_once("://").ok_or_else(invalid)?;
    let (authority, path) = rest.find('/').map_or((rest, ""), |at| rest.split_at(at));
    let (host, port) = match authority.rsplit_once(':') {
      Some((host, port)) if !host.ends_with(']') || authority.starts_with('[') => {
        (host, Some(port.to_owned()))
      }
      _ => (authority, None),
    };
    if path.is_empty()
      || !matches!(scheme, "*" | "http" | "https" | "ws" | "wss" | "file")
      || host.is_empty() && scheme != "file"
      || host.get(1..).is_some_and(|rest| rest.contains('*'))
      || host.starts_with('*') && host.len() > 1 && !host.starts_with("*.")
    {
      return Err(invalid());
    }
    Ok(Self::Parts {
      scheme: scheme.into(),
      host: host.to_ascii_lowercase(),
      port,
      path: path.into(),
    })
  }

  fn matches(&self, url: &Url) -> bool {
    let Self::Parts {
      scheme,
      host,
      port,
      path,
    } = self
    else {
      return true;
    };
    let name = url.host_str().unwrap_or_default();
    (scheme == url.scheme()
      || scheme == "*" && matches!(url.scheme(), "http" | "https" | "ws" | "wss"))
      && (host == "*"
        || host == name
        || host
          .strip_prefix("*.")
          .is_some_and(|domain| name == domain || name.ends_with(&format!(".{domain}"))))
      && port.as_ref().is_none_or(|port| {
        port == "*"
          || url
            .port_or_known_default()
            .is_some_and(|known| port == &known.to_string())
      })
      && glob(
        path,
        &url[url::Position::BeforePath..url::Position::AfterQuery],
      )
  }
}

fn glob(pattern: &str, text: &str) -> bool {
  let Some((first, rest)) = pattern.split_once('*') else {
    return pattern == text;
  };
  let Some(mut text) = text.strip_prefix(first) else {
    return false;
  };
  let parts: Vec<_> = rest.split('*').collect();
  for (index, part) in parts.iter().enumerate() {
    if index == parts.len() - 1 {
      return text.ends_with(part);
    }
    match text.find(part) {
      Some(at) => text = &text[at + part.len()..],
      None => return false,
    }
  }
  true
}

fn patterns(value: &Value) -> Result<Vec<Pattern>> {
  value
    .as_array()
    .map(Vec::as_slice)
    .unwrap_or_default()
    .iter()
    .map(|item| Pattern::parse(item.as_str().context("Expected a URL pattern")?))
    .collect()
}

// Sets or clears the listener of one event. `filter` is the `WebRequestFilter` of the listener.
pub(crate) fn set(link: &Link, name: &str, filter: Option<&Value>) -> Result<()> {
  let Some(event) = NAMES.iter().position(|item| *item == name) else {
    bail!("Unknown webRequest event {name}")
  };
  let filter = filter
    .map(|filter| -> Result<Filter> {
      Ok(Filter {
        urls: patterns(&filter["urls"])?,
        exclude: patterns(&filter["excludeUrls"])?,
        types: filter["types"].as_array().map(|types| {
          types
            .iter()
            .filter_map(Value::as_str)
            .map(Into::into)
            .collect()
        }),
      })
    })
    .transpose()?;
  let mut hooks = HOOKS.lock().unwrap_or_else(PoisonError::into_inner);
  let hooks = hooks.get_or_insert_with(Hooks::default);
  hooks.link.get_or_insert_with(|| link.clone());
  let bit = 1 << event;
  match filter.is_some() {
    true => ACTIVE.fetch_or(bit, Ordering::Release),
    false => ACTIVE.fetch_and(!bit, Ordering::Release),
  };
  hooks.filters[event] = filter;
  Ok(())
}

pub(crate) fn answer(id: u64, response: Value) {
  let mut hooks = HOOKS.lock().unwrap_or_else(PoisonError::into_inner);
  if let Some(sender) = hooks.as_mut().and_then(|hooks| hooks.waiting.remove(&id)) {
    let _ = sender.send(response);
  }
}

fn active(event: usize) -> bool {
  ACTIVE.load(Ordering::Acquire) & 1 << event != 0
}

// The ID that the details of one request keep across its redirects.
fn request_id() -> u64 {
  NEXT.fetch_add(1, Ordering::Relaxed) + 1
}

// Asks the main listener of `event` about a page request, and waits for its answer. `None` when no listener takes
// the request or main went away.
async fn ask(event: usize, url: &Url, kind: &str, mut details: Value) -> Option<Value> {
  if !active(event) {
    return None;
  }
  let receiver = {
    let mut hooks = HOOKS.lock().unwrap_or_else(PoisonError::into_inner);
    let hooks = hooks.as_mut()?;
    let filter = hooks.filters[event].as_ref()?;
    if !filter.urls.is_empty() && !filter.urls.iter().any(|pattern| pattern.matches(url))
      || filter.exclude.iter().any(|pattern| pattern.matches(url))
      || filter
        .types
        .as_ref()
        .is_some_and(|types| !types.iter().any(|item| item == kind))
    {
      return None;
    }
    hooks.next += 1;
    let (sender, receiver) = tokio::sync::oneshot::channel();
    hooks.waiting.insert(hooks.next, sender);
    details["url"] = url.as_str().into();
    details["resourceType"] = kind.into();
    details["referrer"] = "".into();
    details["timestamp"] = std::time::SystemTime::now()
      .duration_since(std::time::UNIX_EPOCH)
      .map_or(0., |time| time.as_secs_f64() * 1000.)
      .into();
    let data = json!({"event": NAMES[event], "details": details});
    hooks
      .link
      .as_ref()?
      .event("webRequest", hooks.next, Some(data), "omapp:webRequest");
    receiver
  };
  receiver.await.ok()
}

fn details(id: &mut u64, method: &str, window: Option<u64>) -> Value {
  if *id == 0 {
    *id = request_id();
  }
  json!({"id": *id, "method": method, "window": window})
}

// Runs `onBeforeRequest` and `onBeforeSendHeaders` for one hop of a page request. `Some` is a redirect.
pub(crate) async fn before(
  id: &mut u64,
  url: &Url,
  kind: &str,
  method: &str,
  window: Option<u64>,
  headers: &mut Vec<(String, String)>,
) -> Result<Option<Url>> {
  if active(BEFORE_REQUEST)
    && let Some(answer) = ask(BEFORE_REQUEST, url, kind, details(id, method, window)).await
  {
    anyhow::ensure!(answer["cancel"] != true, "net::ERR_BLOCKED_BY_CLIENT");
    if let Some(to) = answer["redirectURL"].as_str() {
      return Ok(Some(url.join(to)?));
    }
  }
  if active(BEFORE_SEND_HEADERS) {
    let mut data = details(id, method, window);
    data["requestHeaders"] = headers
      .iter()
      .map(|(name, value)| (name.clone(), Value::from(value.as_str())))
      .collect::<serde_json::Map<_, _>>()
      .into();
    if let Some(answer) = ask(BEFORE_SEND_HEADERS, url, kind, data).await {
      anyhow::ensure!(answer["cancel"] != true, "net::ERR_BLOCKED_BY_CLIENT");
      if let Some(map) = answer["requestHeaders"].as_object() {
        *headers = map
          .iter()
          .flat_map(|(name, value)| {
            let values = match value {
              Value::Array(values) => values.iter().filter_map(Value::as_str).collect(),
              value => vec![value.as_str().unwrap_or_default()],
            };
            values
              .into_iter()
              .map(|value| (name.clone(), value.to_owned()))
          })
          .collect();
      }
    }
  }
  Ok(None)
}

// Runs `onHeadersReceived` for one response of a page request, and applies its changes to the response.
pub(crate) async fn received<B>(
  id: &mut u64,
  url: &Url,
  kind: &str,
  method: &str,
  window: Option<u64>,
  response: &mut hyper::Response<B>,
) -> Result<()> {
  if !active(HEADERS_RECEIVED) {
    return Ok(());
  }
  let status = response.status();
  let line = format!(
    "HTTP/1.1 {} {}",
    status.as_u16(),
    status.canonical_reason().unwrap_or_default()
  );
  let mut headers = serde_json::Map::new();
  for (name, value) in response.headers() {
    let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
    if let Value::Array(values) = headers.entry(name.as_str()).or_insert_with(|| json!([])) {
      values.push(value.into());
    }
  }
  let mut data = details(id, method, window);
  data["statusCode"] = status.as_u16().into();
  data["statusLine"] = line.into();
  data["responseHeaders"] = headers.into();
  let Some(answer) = ask(HEADERS_RECEIVED, url, kind, data).await else {
    return Ok(());
  };
  anyhow::ensure!(answer["cancel"] != true, "net::ERR_BLOCKED_BY_CLIENT");
  if let Some(map) = answer["responseHeaders"].as_object() {
    let headers = response.headers_mut();
    headers.clear();
    for (name, value) in map {
      let name = hyper::header::HeaderName::from_bytes(name.as_bytes())?;
      let values = match value {
        Value::Array(values) => values.iter().filter_map(Value::as_str).collect(),
        value => vec![value.as_str().unwrap_or_default()],
      };
      for value in values {
        headers.append(&name, value.parse()?);
      }
    }
  }
  if let Some(code) = answer["statusLine"]
    .as_str()
    .and_then(|line| line.split(' ').nth(1)?.parse::<u16>().ok())
  {
    *response.status_mut() = hyper::StatusCode::from_u16(code)?;
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn url_patterns_match_as_in_chromium() {
    let url = |text| Url::parse(text).unwrap();
    let matches = |pattern, text| Pattern::parse(pattern).unwrap().matches(&url(text));
    assert!(matches("<all_urls>", "https://a.test/x"));
    assert!(matches("*://*/*", "http://a.test/"));
    assert!(matches("*://*.example.com/*", "https://example.com/a"));
    assert!(matches(
      "*://*.example.com/*",
      "https://cdn.example.com/a?b"
    ));
    assert!(!matches("*://*.example.com/*", "https://badexample.com/a"));
    assert!(matches("https://a.test/api/*", "https://a.test/api/v1?x=1"));
    assert!(!matches("https://a.test/api/*", "https://a.test/other"));
    assert!(!matches("http://a.test/*", "https://a.test/"));
    assert!(matches("https://a.test:8443/*", "https://a.test:8443/x"));
    assert!(!matches("https://a.test:8443/*", "https://a.test/x"));
    assert!(matches("*://a.test/*.png", "https://a.test/i/b.png"));
    for bad in [
      "a.test",
      "https://a.test",
      "ftp://a.test/*",
      "https://a*.test/*",
      "https:///*",
    ] {
      assert!(Pattern::parse(bad).is_err(), "{bad}");
    }
  }
}
