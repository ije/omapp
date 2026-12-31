pub(crate) mod crypto;
pub mod dom;
pub(crate) mod net;
pub(crate) mod platform;
pub(crate) mod storage;
pub(crate) mod terminal;
mod tls;
pub(crate) mod url_parser;
pub(crate) mod worker;

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use http_body_util::BodyExt;
use hyper_util::client::legacy::Client;
use net::{hooks, scheme};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
  collections::HashMap,
  io::Write,
  sync::{Arc, OnceLock},
  time::Duration,
};
use tokio::sync::mpsc::{self, Receiver, Sender, error::TryRecvError};
use url::Url;

static NETWORK: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
static TLS: [OnceLock<Arc<rustls::ClientConfig>>; 2] = [OnceLock::new(), OnceLock::new()];
static ROOTS: [OnceLock<Arc<NativeRoots>>; 2] = [OnceLock::new(), OnceLock::new()];
type Verifier = Option<Arc<rustls::client::WebPkiServerVerifier>>;
// The OS roots, and the OS roots with NODE_EXTRA_CA_CERTS for Node APIs.
static LOADED: OnceLock<[Verifier; 2]> = OnceLock::new();

// The Chrome version that the user agent of pages names.
pub(crate) const CHROME: u32 = 156;
// User agents that the app set: the one of a window, or with no window the one of the app.
static AGENTS: std::sync::Mutex<Option<HashMap<Option<u64>, Arc<str>>>> =
  std::sync::Mutex::new(None);

pub(crate) fn user_agent(window: Option<u64>) -> Arc<str> {
  static DEFAULT: OnceLock<Arc<str>> = OnceLock::new();
  let agents = AGENTS
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner);
  if let Some(agent) = agents.as_ref().and_then(|agents| {
    window
      .and_then(|window| agents.get(&Some(window)))
      .or_else(|| agents.get(&None))
  }) {
    return agent.clone();
  }
  DEFAULT
    .get_or_init(|| {
      let system = if cfg!(target_os = "macos") {
        "Macintosh; Intel Mac OS X 10_15_7"
      } else if cfg!(windows) {
        "Windows NT 10.0; Win64; x64"
      } else {
        "X11; Linux x86_64"
      };
      format!("Mozilla/5.0 ({system}) AppleWebKit/537.36 (KHTML, like Gecko) omapp/{} Chrome/{CHROME}.0.0.0 Safari/537.36", crate::VERSION).into()
    })
    .clone()
}

// Boxed, so all network tasks share one compiled task.
pub(crate) fn boxed(
  future: impl std::future::Future<Output = ()> + Send + 'static,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
  Box::pin(future)
}

pub(crate) fn network() -> Result<&'static tokio::runtime::Runtime> {
  if NETWORK.get().is_none() {
    let mut builder = tokio::runtime::Builder::new_current_thread();
    #[cfg(target_os = "macos")]
    builder.on_thread_park(crate::native::malloc::flush);
    let runtime = builder.enable_all().build()?;
    // A current-thread runtime runs its tasks and IO only while a thread waits in its `block_on`.
    if NETWORK.set(runtime).is_ok() {
      std::thread::Builder::new()
        .name("omapp-network".into())
        .spawn(|| {
          NETWORK
            .get()
            .unwrap()
            .block_on(std::future::pending::<()>())
        })?;
    }
  }
  Ok(NETWORK.get().unwrap())
}

pub(crate) struct NativeRoots(bool, rustls::crypto::WebPkiSupportedAlgorithms);

impl std::fmt::Debug for NativeRoots {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.write_str("NativeRoots")
  }
}

impl rustls::client::danger::ServerCertVerifier for NativeRoots {
  fn verify_server_cert(
    &self,
    end_entity: &rustls::pki_types::CertificateDer<'_>,
    intermediates: &[rustls::pki_types::CertificateDer<'_>],
    server_name: &rustls::pki_types::ServerName<'_>,
    ocsp_response: &[u8],
    now: rustls::pki_types::UnixTime,
  ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
    self
      .verifier()
      .ok_or_else(|| rustls::Error::General("No root certificates".into()))?
      .verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
  }

  fn verify_tls12_signature(
    &self,
    message: &[u8],
    cert: &rustls::pki_types::CertificateDer<'_>,
    dss: &rustls::DigitallySignedStruct,
  ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
    rustls::crypto::verify_tls12_signature(message, cert, dss, &self.1)
  }

  fn verify_tls13_signature(
    &self,
    message: &[u8],
    cert: &rustls::pki_types::CertificateDer<'_>,
    dss: &rustls::DigitallySignedStruct,
  ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
    rustls::crypto::verify_tls13_signature(message, cert, dss, &self.1)
  }

  fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
    self.1.supported_schemes()
  }
}

impl NativeRoots {
  fn verifier(&self) -> Option<&Arc<rustls::client::WebPkiServerVerifier>> {
    LOADED.get_or_init(|| {
      use rustls::pki_types::{CertificateDer, pem::PemObject};
      let mut roots = rustls::RootCertStore::empty();
      roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
      let build = |roots| {
        rustls::client::WebPkiServerVerifier::builder_with_provider(
          Arc::new(roots),
          tls::PROVIDER.clone(),
        )
        .build()
        .ok()
      };
      let plain = build(roots.clone());
      let Some(path) = std::env::var_os("NODE_EXTRA_CA_CERTS") else {
        return [plain.clone(), plain];
      };
      match std::fs::read(&path) {
        Ok(pem) => {
          roots.add_parsable_certificates(CertificateDer::pem_slice_iter(&pem).flatten());
          [plain, build(roots)]
        }
        Err(error) => {
          eprintln!(
            "Warning: Ignoring extra certs from `{}`, load failed: {error}",
            path.display()
          );
          [plain.clone(), plain]
        }
      }
    })[usize::from(self.0)]
    .as_ref()
  }
}

// Loading the OS root certificates takes about 100 ms, so it runs on a thread of its own, not on the network thread.
// One thread loads them, and all connections that start meanwhile wait for it.
pub(crate) async fn load_roots() {
  static LOADING: OnceLock<tokio::sync::watch::Receiver<bool>> = OnceLock::new();
  if LOADED.get().is_none() {
    let mut loaded = LOADING
      .get_or_init(|| {
        let (done, loaded) = tokio::sync::watch::channel(false);
        let _ = std::thread::Builder::new().spawn(move || {
          roots(false).verifier();
          done.send_replace(true);
        });
        loaded
      })
      .clone();
    let _ = loaded.wait_for(|loaded| *loaded).await;
  }
}

/// `node` adds the certificates of NODE_EXTRA_CA_CERTS, as Node.js does for its APIs.
pub(crate) fn roots(node: bool) -> Arc<NativeRoots> {
  ROOTS[usize::from(node)]
    .get_or_init(|| {
      Arc::new(NativeRoots(
        node,
        tls::PROVIDER.signature_verification_algorithms,
      ))
    })
    .clone()
}

// webpki cannot read X.509 v1 certificates, which Node.js accepts when `rejectUnauthorized` is false.
// A client that checks the certificate fails on it first, so only the handshake signature and the key check of a server use this.
// This gives the SubjectPublicKeyInfo of a v1 certificate: the field after the subject in tbsCertificate.
pub(crate) fn version1<'a>(
  cert: &'a rustls::pki_types::CertificateDer<'_>,
) -> Option<rustls::pki_types::SubjectPublicKeyInfoDer<'a>> {
  if !matches!(
    webpki::EndEntityCert::try_from(cert),
    Err(webpki::Error::UnsupportedCertVersion)
  ) {
    return None;
  }
  // One DER item: (whole item, content, rest).
  let item = |data: &'a [u8]| -> Option<(&'a [u8], &'a [u8], &'a [u8])> {
    let first = *data.get(1)?;
    let (size, head) = match first {
      0..=0x7f => (first as usize, 2),
      0x81..=0x84 => {
        let count = (first & 0x7f) as usize;
        let size = data
          .get(2..2 + count)?
          .iter()
          .fold(0, |n, b| n << 8 | *b as usize);
        (size, 2 + count)
      }
      _ => return None,
    };
    let end = head.checked_add(size)?;
    Some((data.get(..end)?, data.get(head..end)?, data.get(end..)?))
  };
  let mut rest = item(item(cert)?.1)?.1;
  if rest.first() == Some(&0xa0) {
    rest = item(rest)?.2;
  }
  // serialNumber, signature, issuer, validity and subject
  for _ in 0..5 {
    rest = item(rest)?.2;
  }
  Some(item(rest)?.0.into())
}
// A TLS server configuration from a PEM certificate chain and key, and the ALPN protocols.
pub(crate) fn server_tls(options: &serde_json::Value) -> Result<Arc<rustls::ServerConfig>> {
  use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
  let alpn = options["alpn"]
    .as_array()
    .into_iter()
    .flatten()
    .filter_map(|name| Some(name.as_str()?.as_bytes().to_vec()))
    .collect();
  // A server with `SNICallback` may have no certificate of its own.
  let Some(cert) = options["cert"].as_str() else {
    ensure!(options["sni"] == true, "A TLS server needs a certificate");
    #[derive(Debug)]
    struct Nothing;
    impl rustls::server::ResolvesServerCert for Nothing {
      fn resolve(
        &self,
        _: rustls::server::ClientHello<'_>,
      ) -> Option<Arc<rustls::sign::CertifiedKey>> {
        None
      }
    }
    let mut config = tls::server()
      .with_no_client_auth()
      .with_cert_resolver(Arc::new(Nothing));
    config.alpn_protocols = alpn;
    return Ok(Arc::new(config));
  };
  let key = options["key"]
    .as_str()
    .context("A TLS server needs a key")?;
  let certified = rustls::sign::CertifiedKey::new(
    CertificateDer::pem_slice_iter(cert.as_bytes()).collect::<Result<_, _>>()?,
    tls::PROVIDER
      .key_provider
      .load_private_key(PrivateKeyDer::from_pem_slice(key.as_bytes())?)?,
  );
  if let Err(error) = certified.keys_match() {
    let spki = certified.end_entity_cert().ok().and_then(version1);
    // The OpenSSL text that Node.js gives.
    if matches!(
      error,
      rustls::Error::InconsistentKeys(rustls::InconsistentKeys::KeyMismatch)
    ) || spki.is_some() && spki != certified.key.public_key()
    {
      bail!("error:05800074:x509 certificate routines::key values mismatch");
    }
    if spki.is_none() {
      return Err(error.into());
    }
  }
  let mut config = tls::server()
    .with_no_client_auth()
    .with_cert_resolver(Arc::new(rustls::sign::SingleCertAndKey::from(certified)));
  config.alpn_protocols = alpn;
  Ok(Arc::new(config))
}

fn tls_client() -> rustls::ConfigBuilder<rustls::ClientConfig, rustls::WantsVerifier> {
  rustls::ClientConfig::builder_with_provider(tls::PROVIDER.clone())
    .with_safe_default_protocol_versions()
    .unwrap()
}

pub(crate) fn tls(node: bool) -> Arc<rustls::ClientConfig> {
  TLS[usize::from(node)]
    .get_or_init(|| {
      Arc::new(
        tls_client()
          .dangerous()
          .with_custom_certificate_verifier(roots(node))
          .with_no_client_auth(),
      )
    })
    .clone()
}

type Getter = Client<hyper_rustls::HttpsConnector<Connector>, http_body_util::Empty<bytes::Bytes>>;

fn getter(restricted: bool) -> Getter {
  Client::builder(hyper_util::rt::TokioExecutor::new())
    .pool_timer(hyper_util::rt::TokioTimer::new())
    .build(hyper_rustls::HttpsConnector::new(
      Connector(restricted),
      tls(false),
      false,
      Arc::new(hyper_rustls::DefaultServerNameResolver::default()),
    ))
}

// Sends a GET from byte `from` on, and follows redirects. A `kind` is a page request that `webRequest` sees.
async fn respond(
  client: &Getter,
  url: &str,
  from: Option<u64>,
  kind: Option<&str>,
) -> Result<(Url, hyper::Response<scheme::Body>)> {
  let mut url = Url::parse(url)?;
  let mut hook = 0;
  let mut from_web = false;
  for _ in 0..20 {
    let custom = kind.is_some() && scheme::handled(url.scheme());
    let web = scheme::web(url.scheme());
    ensure!(web || custom && !from_web, "Cannot download {url}");
    from_web = web;
    let mut headers = vec![("user-agent".to_owned(), user_agent(None).to_string())];
    if let Some(from) = from {
      headers.push(("range".into(), format!("bytes={from}-")));
    }
    if let Some(kind) = kind
      && let Some(next) = hooks::before(&mut hook, &url, kind, "GET", None, &mut headers).await?
    {
      url = next;
      continue;
    }
    let mut response = if custom {
      scheme::request(&url, "GET", &headers, Default::default()).await?
    } else {
      let mut request = hyper::Request::get(url.as_str());
      for (name, value) in &headers {
        request = request.header(name, header_value(value)?);
      }
      let response = client.request(request.body(Default::default())?).await?;
      response.map(|body| body.map_err(anyhow::Error::from).boxed_unsync())
    };
    if let Some(kind) = kind {
      hooks::received(&mut hook, &url, kind, "GET", None, &mut response).await?;
    }
    if response.status().is_redirection()
      && let Some(value) = response.headers().get("location")
    {
      url = location(&url, value)?;
      continue;
    }
    return Ok((url, response));
  }
  bail!("Too many redirects: {url}")
}

// JavaScript maps each header byte to one Latin-1 character.
fn header_text(value: &hyper::header::HeaderValue) -> String {
  value.as_bytes().iter().copied().map(char::from).collect()
}

fn header_value(text: &str) -> Result<hyper::header::HeaderValue> {
  let bytes = text
    .chars()
    .map(u8::try_from)
    .collect::<Result<Vec<_>, _>>()
    .context("Invalid header value")?;
  Ok(hyper::header::HeaderValue::from_bytes(&bytes)?)
}

// As in Chrome, the bytes of a `Location` outside ASCII are percent-encoded.
fn location(base: &Url, value: &hyper::header::HeaderValue) -> Result<Url> {
  let text = percent_encoding::percent_encode(value.as_bytes(), percent_encoding::CONTROLS);
  Ok(base.join(&text.to_string())?)
}

async fn get(client: &Getter, url: &str, limit: usize, kind: Option<&str>) -> Result<Vec<u8>> {
  let (url, response) = respond(client, url, None, kind).await?;
  let status = response.status();
  ensure!(status.is_success(), "Cannot download {url}: HTTP {status}");
  let body = http_body_util::Limited::new(response.into_body(), limit);
  match body.collect().await {
    Ok(body) => Ok(body.to_bytes().to_vec()),
    Err(error) => bail!("Cannot download {url}: {error}"),
  }
}

// The client of downloads that pages start. Like the `fetch()` of a page, it reaches no private address.
fn page_getter() -> &'static Getter {
  static CLIENT: OnceLock<Getter> = OnceLock::new();
  CLIENT.get_or_init(|| getter(true))
}

// Requests a media file of a page from byte `from` on.
pub(crate) async fn media_request(url: &str, from: u64) -> Result<hyper::Response<scheme::Body>> {
  Ok(
    respond(page_getter(), url, Some(from), Some("media"))
      .await?
      .1,
  )
}

pub fn download(url: &str) -> Result<Vec<u8>> {
  network()?.block_on(get(&getter(false), url, usize::MAX, None))
}

// Downloads a file that a page names in CSS, of at most `limit` bytes and within 30 seconds, and calls `done` on the
// network thread. Like the `fetch()` of a page, it reaches no private address.
pub(crate) fn download_later(
  url: String,
  kind: &'static str,
  limit: usize,
  done: impl FnOnce(Result<Vec<u8>>) + Send + 'static,
) {
  match network() {
    Ok(network) => {
      let record = crate::native::devtools::request(None, kind, "GET", &url, 0);
      network.spawn(async move {
        let result = match tokio::time::timeout(
          Duration::from_secs(30),
          get(page_getter(), &url, limit, Some(kind)),
        )
        .await
        {
          Ok(result) => result,
          Err(_) => Err(anyhow::anyhow!("Cannot download {url}: timed out")),
        };
        crate::native::devtools::update(record, |request| match &result {
          Ok(data) => {
            request.received(data);
            request.end(None);
          }
          Err(error) => request.end(Some(format!("{error:#}"))),
        });
        done(result)
      });
    }
    Err(error) => done(Err(error)),
  }
}

// Moves up to 64 events of one source. `None` while it stays open, `Some(false)` when it ended without a last event.
pub(crate) fn drain(
  events: &mut Vec<Value>,
  id: u64,
  receiver: &mut Receiver<crate::engine::payload::Payload>,
  last: &[&str],
) -> Option<bool> {
  for _ in 0..64 {
    match receiver.try_recv() {
      Ok(event) => {
        let mut event = event.into_value();
        let done = last.iter().any(|kind| event["kind"] == *kind);
        event["id"] = json!(id);
        events.push(event);
        if done {
          return Some(true);
        }
      }
      Err(TryRecvError::Empty) => return None,
      Err(TryRecvError::Disconnected) => return Some(false),
    }
  }
  None
}

pub(crate) fn bytes(value: &Value) -> Result<Vec<u8>> {
  if let Some(bytes) = crate::engine::payload::read(value) {
    return bytes.map(Vec::from);
  }
  Ok(match value.as_str() {
    Some(text) => STANDARD.decode(text)?,
    None => Vec::deserialize(value)?,
  })
}

static LISTENING: std::sync::Mutex<Vec<std::net::SocketAddr>> = std::sync::Mutex::new(Vec::new());

pub(crate) struct Listening(std::net::SocketAddr);

impl Listening {
  pub(crate) fn new(address: std::net::SocketAddr) -> Self {
    LISTENING
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner)
      .push(address);
    Self(address)
  }
}

impl Drop for Listening {
  fn drop(&mut self) {
    let mut addresses = LISTENING
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(index) = addresses.iter().position(|&address| address == self.0) {
      addresses.swap_remove(index);
    }
  }
}

pub(crate) static LOCAL_NETWORK: std::sync::atomic::AtomicBool =
  std::sync::atomic::AtomicBool::new(false);

// The error of an address that the private-network rule blocks.
#[derive(Debug)]
pub(crate) struct PrivateNetwork;
impl std::fmt::Display for PrivateNetwork {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.write_str("Pages cannot access private networks")
  }
}
impl std::error::Error for PrivateNetwork {}
impl PrivateNetwork {
  // Only this rule ends an `EventSource`. Other permission errors, like a sandbox or a firewall, let it connect again.
  fn caused(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
      cause
        .downcast_ref::<std::io::Error>()
        .and_then(std::io::Error::get_ref)
        .is_some_and(|inner| inner.is::<PrivateNetwork>())
    })
  }
}

// An HTTP proxy, with the Basic credentials of its URL.
pub(crate) struct Proxy {
  host: String,
  port: u16,
  auth: Option<String>,
}

// The fixed proxies of `app.setProxy()` for HTTP and HTTPS, and the hosts that skip them. `None` follows the
// environment and the system.
static RULES: std::sync::Mutex<Option<[Option<String>; 3]>> = std::sync::Mutex::new(None);

// Reads the `proxyRules` of Chromium, like `http=a:80;https=b:80` or `a:80`. Only HTTP proxies work.
fn proxy_rules(config: &serde_json::Map<String, Value>) -> Result<Option<[Option<String>; 3]>> {
  let text = |name: &str| config.get(name).and_then(Value::as_str).unwrap_or("");
  let mode = match text("mode") {
    "" if !text("proxyRules").is_empty() => "fixed_servers",
    "" if !text("pacScript").is_empty() => "pac_script",
    "" => "direct",
    mode => mode,
  };
  let (mut all, mut http, mut https) = (None, None, None);
  match mode {
    "system" => return Ok(None),
    "direct" => {}
    "fixed_servers" => {
      for rule in text("proxyRules").split(';') {
        let (scheme, list) = rule.split_once('=').unwrap_or(("", rule));
        let first = list
          .split([',', ' '])
          .find(|entry| !entry.is_empty() && *entry != "direct://")
          .map(str::to_owned);
        match scheme.trim() {
          "" => all = first,
          "http" => http = first,
          "https" => https = first,
          _ => {}
        }
      }
    }
    _ => bail!("The proxy mode {mode} is not supported"),
  }
  let bypass = Some(text("proxyBypassRules").to_owned());
  Ok(Some([http.or(all.clone()), https.or(all), bypass]))
}

// The proxy of a host: from `app.setProxy()`, or `HTTPS_PROXY` or `HTTP_PROXY`, then `ALL_PROXY`, with the hosts of
// `NO_PROXY` that skip it. Without these variables, the proxies of the system settings on macOS and of the desktop portal on Linux. Each new connection
// reads them, as the settings can change. As in Chrome, loopback hosts never go through a proxy.
pub(crate) fn proxy(secure: bool, host: &str) -> Option<Proxy> {
  let variable = |names: &[&str]| {
    names
      .iter()
      .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
  };
  let host = host.trim_matches(['[', ']']).to_ascii_lowercase();
  if matches!(host.as_str(), "localhost" | "::1")
    || host.starts_with("127.")
    || host.ends_with(".localhost")
  {
    return None;
  }
  let names = if secure {
    ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"]
  } else {
    ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"]
  };
  let rules = RULES
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
    .clone();
  #[cfg(any(target_os = "macos", target_os = "linux"))]
  let fixed = rules.is_some();
  #[cfg_attr(target_os = "linux", expect(unused_mut))]
  #[cfg_attr(not(any(target_os = "macos", target_os = "linux")), expect(unused_mut))]
  let (mut value, mut bypass) = match rules {
    Some([http, https, bypass]) => (if secure { https } else { http }, bypass),
    None => (variable(&names), variable(&["NO_PROXY", "no_proxy"])),
  };
  #[cfg(target_os = "macos")]
  if !fixed
    && value.is_none()
    && variable(&["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"]).is_none()
  {
    unsafe extern "C" {
      fn omapp_system_proxies() -> *mut std::ffi::c_char;
      fn omapp_native_free(text: *mut std::ffi::c_char);
    }
    // Lines of `https`, `http` and `no`, each with its value after a space.
    let text = unsafe {
      let text = omapp_system_proxies();
      let lines = std::ffi::CStr::from_ptr(text)
        .to_string_lossy()
        .into_owned();
      omapp_native_free(text);
      lines
    };
    for (name, text) in text.lines().filter_map(|line| line.split_once(' ')) {
      match name {
        "no" => bypass = Some(text.to_owned()),
        _ if (name == "https") == secure => value = Some(text.to_owned()),
        _ => {}
      }
    }
  }
  #[cfg(target_os = "linux")]
  if !fixed
    && value.is_none()
    && variable(&["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"]).is_none()
  {
    value = crate::native::linux::system_proxy(secure, &host);
  }
  let skipped = bypass.unwrap_or_default().split([',', ' ']).any(|entry| {
    let entry = entry
      .trim()
      .trim_start_matches("*.")
      .trim_start_matches('.');
    let entry = (entry.rsplit_once(':'))
      .filter(|(_, port)| port.parse::<u16>().is_ok())
      .map_or(entry, |(name, _)| name);
    entry == "*"
      || entry == "<local>" && !host.contains('.')
      || !entry.is_empty() && (host == entry || host.ends_with(&format!(".{entry}")))
  });
  let value = value.filter(|_| !skipped)?;
  let url = Url::parse(&if value.contains("://") {
    value
  } else {
    format!("http://{value}")
  })
  .ok()
  .filter(|url| url.scheme() == "http")?;
  let text = |text: &str| {
    percent_encoding::percent_decode_str(text)
      .decode_utf8_lossy()
      .into_owned()
  };
  Some(Proxy {
    host: url.host_str()?.to_owned(),
    port: url.port_or_known_default()?,
    auth: (!url.username().is_empty()).then(|| {
      STANDARD.encode(format!(
        "{}:{}",
        text(url.username()),
        text(url.password().unwrap_or(""))
      ))
    }),
  })
}

// A connection to `host` through the tunnel of an HTTP `CONNECT` request.
pub(crate) async fn tunnel(
  proxy: &Proxy,
  host: &str,
  port: u16,
) -> std::io::Result<tokio::net::TcpStream> {
  use tokio::io::{AsyncReadExt, AsyncWriteExt};
  let mut stream = connect(&proxy.host, proxy.port, false).await?;
  let auth = (proxy.auth.as_ref())
    .map(|auth| format!("Proxy-Authorization: Basic {auth}\r\n"))
    .unwrap_or_default();
  let request = format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n{auth}\r\n");
  stream.write_all(request.as_bytes()).await?;
  // Read the head byte by byte, so no byte of the tunnel is read.
  let mut head = Vec::new();
  while !head.ends_with(b"\r\n\r\n") {
    if head.len() > 8192 {
      return Err(std::io::Error::other("The proxy answer is too long"));
    }
    head.push(stream.read_u8().await?);
  }
  let status = head.split(|byte| *byte == b' ').nth(1).unwrap_or_default();
  if status != b"200" {
    let status = String::from_utf8_lossy(status);
    return Err(std::io::Error::other(format!(
      "The proxy refused the connection with {status}"
    )));
  }
  Ok(stream)
}

// A connection of the fetch client. A request to a proxy that is not a tunnel sends the absolute URL.
pub(crate) struct Stream(hyper_util::rt::TokioIo<tokio::net::TcpStream>, bool);

impl hyper::rt::Read for Stream {
  fn poll_read(
    mut self: std::pin::Pin<&mut Self>,
    cx: &mut std::task::Context<'_>,
    buf: hyper::rt::ReadBufCursor<'_>,
  ) -> std::task::Poll<std::io::Result<()>> {
    std::pin::Pin::new(&mut self.0).poll_read(cx, buf)
  }
}

impl hyper::rt::Write for Stream {
  fn poll_write(
    mut self: std::pin::Pin<&mut Self>,
    cx: &mut std::task::Context<'_>,
    buf: &[u8],
  ) -> std::task::Poll<std::io::Result<usize>> {
    std::pin::Pin::new(&mut self.0).poll_write(cx, buf)
  }
  fn poll_flush(
    mut self: std::pin::Pin<&mut Self>,
    cx: &mut std::task::Context<'_>,
  ) -> std::task::Poll<std::io::Result<()>> {
    std::pin::Pin::new(&mut self.0).poll_flush(cx)
  }
  fn poll_shutdown(
    mut self: std::pin::Pin<&mut Self>,
    cx: &mut std::task::Context<'_>,
  ) -> std::task::Poll<std::io::Result<()>> {
    std::pin::Pin::new(&mut self.0).poll_shutdown(cx)
  }
  fn is_write_vectored(&self) -> bool {
    self.0.is_write_vectored()
  }
  fn poll_write_vectored(
    mut self: std::pin::Pin<&mut Self>,
    cx: &mut std::task::Context<'_>,
    bufs: &[std::io::IoSlice<'_>],
  ) -> std::task::Poll<std::io::Result<usize>> {
    std::pin::Pin::new(&mut self.0).poll_write_vectored(cx, bufs)
  }
}

impl hyper_util::client::legacy::connect::Connection for Stream {
  fn connected(&self) -> hyper_util::client::legacy::connect::Connected {
    self.0.connected().proxy(self.1)
  }
}

// Check every resolved address, including redirects. Permit private networks only on loopback ports bound by
// this app.
pub(crate) async fn connect(
  host: &str,
  port: u16,
  restricted: bool,
) -> std::io::Result<tokio::net::TcpStream> {
  let mut addresses: Vec<_> = tokio::net::lookup_host((host.trim_matches(['[', ']']), port))
    .await
    .map_err(|error| std::io::Error::new(std::io::ErrorKind::NotFound, error))?
    .collect();
  if restricted && !LOCAL_NETWORK.load(std::sync::atomic::Ordering::Relaxed) {
    let listening = LISTENING
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
    addresses.retain(|address| {
      !private_address(address.ip())
        || address.ip().is_loopback()
          && listening.iter().any(|bound| {
            bound.port() == address.port()
              && (bound.ip() == address.ip()
                || bound.ip().is_unspecified() && bound.is_ipv4() == address.is_ipv4())
          })
    });
    if addresses.is_empty() {
      return Err(std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        PrivateNetwork,
      ));
    }
  }
  use futures_util::future::{Either, select};
  let ipv6 = addresses
    .first()
    .ok_or(std::io::ErrorKind::NotFound)?
    .is_ipv6();
  let (preferred, other): (Vec<_>, Vec<_>) = addresses
    .into_iter()
    .partition(|address| address.is_ipv6() == ipv6);
  let mut first = std::pin::pin!(tokio::net::TcpStream::connect(preferred.as_slice()));
  let stream = match tokio::time::timeout(Duration::from_millis(300), &mut first).await {
    Ok(Ok(stream)) => stream,
    Ok(Err(error)) if other.is_empty() => return Err(error),
    Ok(Err(_)) => tokio::net::TcpStream::connect(other.as_slice()).await?,
    Err(_) if other.is_empty() => first.await?,
    Err(_) => {
      let second = std::pin::pin!(tokio::net::TcpStream::connect(other.as_slice()));
      match select(first, second).await {
        Either::Left((Ok(stream), _)) | Either::Right((Ok(stream), _)) => stream,
        Either::Left((Err(_), rest)) | Either::Right((Err(_), rest)) => rest.await?,
      }
    }
  };
  let _ = stream.set_nodelay(true);
  Ok(stream)
}

fn private_address(ip: std::net::IpAddr) -> bool {
  match ip {
    std::net::IpAddr::V4(ip) => {
      let [a, b, _, _] = ip.octets();
      ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || a == 0
        || a >= 240
        || (a == 100 && (64..=127).contains(&b))
    }
    std::net::IpAddr::V6(ip) => {
      let s = ip.segments();
      // NAT64 prefixes reach the embedded IPv4 address, so check that address instead.
      if s[0] == 0x64 && s[1] == 0xff9b && (s[2..6] == [0; 4] || s[2] == 1) {
        let [a, b, c, d] = [(s[6] >> 8) as u8, s[6] as u8, (s[7] >> 8) as u8, s[7] as u8];
        return private_address(std::net::Ipv4Addr::new(a, b, c, d).into());
      }
      ip.to_ipv4_mapped().map_or_else(
        || {
          ip.is_loopback()
            || ip.is_unspecified()
            || ip.is_multicast()
            || s[..6] == [0; 6]
            || (s[0] & 0xfe00) == 0xfc00
            || (s[0] & 0xffc0) == 0xfe80
            || (s[0] & 0xffc0) == 0xfec0
        },
        |ip| private_address(ip.into()),
      )
    }
  }
}

type Agent = Client<
  hyper_rustls::HttpsConnector<Connector>,
  http_body_util::combinators::UnsyncBoxBody<bytes::Bytes, std::io::Error>,
>;

#[derive(Clone)]
struct Connector(bool);

impl tower_service::Service<hyper::Uri> for Connector {
  type Response = Stream;
  type Error = std::io::Error;
  type Future = std::pin::Pin<Box<dyn Future<Output = std::io::Result<Self::Response>> + Send>>;

  fn poll_ready(&mut self, _: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
    std::task::Poll::Ready(Ok(()))
  }

  fn call(&mut self, uri: hyper::Uri) -> Self::Future {
    let restricted = self.0;
    Box::pin(async move {
      let host = uri.host().ok_or(std::io::ErrorKind::InvalidInput)?;
      let port = uri
        .port_u16()
        .unwrap_or(if uri.scheme_str() == Some("https") {
          443
        } else {
          80
        });
      let https = uri.scheme_str() == Some("https");
      // Warning: a page reaches private networks through a proxy, which resolves the host.
      let proxy = proxy(https, host);
      let proxied = proxy.is_some() && !https;
      let connecting = tokio::time::timeout(Duration::from_secs(30), async {
        match &proxy {
          Some(proxy) if https => tunnel(proxy, host, port).await,
          Some(proxy) => connect(&proxy.host, proxy.port, false).await,
          None => connect(host, port, restricted).await,
        }
      });
      let (stream, ()) = if https {
        tokio::join!(connecting, load_roots())
      } else {
        (connecting.await, ())
      };
      let stream = stream.map_err(|_| std::io::Error::from(std::io::ErrorKind::TimedOut))??;
      Ok(Stream(hyper_util::rt::TokioIo::new(stream), proxied))
    })
  }
}

struct Fetch {
  events: Receiver<crate::engine::payload::Payload>,
  demand: Sender<()>,
  upload: Sender<Option<bytes::Bytes>>,
  task: tokio::task::JoinHandle<()>,
}

impl Drop for Fetch {
  fn drop(&mut self) {
    self.task.abort();
  }
}

pub struct State {
  role: crate::engine::Role,
  // Set by other contexts when they queue a storage event or a channel message for this one.
  pub(crate) events: Arc<std::sync::atomic::AtomicBool>,
  platform: platform::State,
  servers: net::serve::State,
  sockets: net::websocket::State,
  workers: worker::State,
  pub(crate) tcp: net::tcp::State,
  storage: storage::State,
  indexeddb: storage::indexeddb::State,
  next_id: u64,
  fetches: HashMap<u64, Fetch>,
  agent: Option<Agent>,
  assets: std::sync::Arc<HashMap<String, std::path::PathBuf>>,
  // Files of the app that the blocking pool has read for `fetch()`.
  reads: (
    std::sync::mpsc::Sender<crate::engine::payload::Payload>,
    std::sync::mpsc::Receiver<crate::engine::payload::Payload>,
  ),
  canceled: HashMap<u64, std::sync::Arc<std::sync::atomic::AtomicBool>>,
  // Results of crypto work that runs on the blocking pool.
  jobs: (
    std::sync::mpsc::Sender<crate::engine::payload::Payload>,
    std::sync::mpsc::Receiver<crate::engine::payload::Payload>,
  ),
}

impl State {
  pub(crate) fn new(
    role: crate::engine::Role,
    assets: std::sync::Arc<HashMap<String, std::path::PathBuf>>,
    run_worker: worker::Run,
  ) -> Self {
    let events = Arc::<std::sync::atomic::AtomicBool>::default();
    Self {
      role,
      platform: Default::default(),
      servers: Default::default(),
      sockets: Default::default(),
      workers: worker::State::new(run_worker, !role.has_node_apis(), events.clone()),
      tcp: Default::default(),
      storage: storage::State::new(events.clone()),
      indexeddb: storage::indexeddb::State::new(events.clone()),
      events,
      next_id: 0,
      fetches: HashMap::new(),
      agent: None,
      assets,
      reads: std::sync::mpsc::channel(),
      canceled: HashMap::new(),
      jobs: std::sync::mpsc::channel(),
    }
  }

  pub fn configure_storage(&mut self, app: &crate::bundle::AppInfo, window: Option<u64>) {
    let namespace = app.name.as_deref().unwrap_or("omapp");
    self.storage.configure(namespace, window);
    self.indexeddb.configure(self.storage.path.clone());
    self.workers.configure(app, window);
  }
  pub fn call(&mut self, op: &str, args: &mut Value) -> Result<Value> {
    match op {
      "params.parse" => Ok(json!(
        url::form_urlencoded::parse(args[0].as_str().context("Expected query")?.as_bytes())
          .collect::<Vec<_>>()
      )),
      // A read of a small file costs less than a hop to the pool, so it returns the bytes at once.
      "asset" => {
        let url = Url::parse(args[0].as_str().context("Expected URL")?)?;
        let Some(path) = crate::bundle::app_asset(&self.assets, &url) else {
          return Ok(Value::Null);
        };
        if std::fs::metadata(&path).is_ok_and(|meta| meta.len() <= 256 << 10) {
          return Ok(std::fs::read(&path).map_or(Value::Null, crate::engine::payload::write));
        }
        self.next_id += 1;
        let (id, sender, wake) = (
          self.next_id,
          self.reads.0.clone(),
          crate::engine::Waker::current(),
        );
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.canceled.insert(id, cancel.clone());
        crate::node::blocking(move || {
          let canceled = || cancel.load(std::sync::atomic::Ordering::Relaxed);
          let data = (!canceled()).then(|| std::fs::read(path).ok()).flatten();
          let event = match data.filter(|_| !canceled()) {
            Some(data) => {
              crate::engine::payload::Payload::with_bytes(json!({"id": id}), "bytes", data)
            }
            None => json!({"id": id}).into(),
          };
          if sender.send(event).is_ok() {
            wake.wake();
          }
        })?;
        Ok(json!(id))
      }
      "asset.cancel" => {
        if let Some(cancel) = self
          .canceled
          .remove(&args[0].as_u64().context("Expected read ID")?)
        {
          cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(Value::Null)
      }
      "asset.poll" => Ok(json!(
        self
          .reads
          .1
          .try_iter()
          .map(|event| {
            let value = event.into_value();
            self
              .canceled
              .remove(&value["id"].as_u64().unwrap_or_default());
            value
          })
          .collect::<Vec<_>>()
      )),
      "fetch.start" => {
        ensure!(self.fetches.len() < 256, "Too many active fetch requests");
        let mut url = Url::parse(args[0]["url"].as_str().context("Expected URL")?)?;
        let page = self.role.window();
        // The API of a page request: none for `fetch()`, or like `xhr` or `image`.
        let kind = args[0]["kind"].as_str();
        ensure!(
          scheme::web(url.scheme()) || page.is_some() && scheme::allowed(url.scheme(), kind),
          "URL scheme {:?} is not supported",
          url.scheme()
        );
        ensure!(
          url.username().is_empty() && url.password().is_none(),
          "URL credentials are not supported"
        );
        url.set_fragment(None);
        let mut method = args[0]["method"]
          .as_str()
          .context("Expected method")?
          .to_owned();
        let mut headers: Vec<(String, String)> =
          serde_json::from_value(args[0]["headers"].clone())?;
        headers.retain(|(name, _)| {
          let name = name.to_ascii_lowercase();
          !matches!(
            name.as_str(),
            "host"
              | "content-length"
              | "transfer-encoding"
              | "connection"
              | "upgrade"
              | "keep-alive"
              | "te"
              | "trailer"
              | "expect"
          ) && !name.starts_with("proxy-")
        });
        if let crate::engine::Role::Preload(window) | crate::engine::Role::Renderer(window) =
          self.role
          && !headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
        {
          let window = worker::window().unwrap_or(window);
          headers.push(("user-agent".into(), user_agent(Some(window)).to_string()));
        }
        let mut body = bytes::Bytes::from(bytes(&args[0]["body"])?);
        let redirect = args[0]["redirect"].as_str().unwrap_or("follow").to_owned();
        let network = network()?;
        let renderer = !self.role.has_node_apis();
        let agent = self
          .agent
          .get_or_insert_with(|| {
            Client::builder(hyper_util::rt::TokioExecutor::new())
              .pool_timer(hyper_util::rt::TokioTimer::new())
              .build(hyper_rustls::HttpsConnector::new(
                Connector(renderer),
                tls(self.role.trusts_extra_web_roots()),
                false,
                Arc::new(hyper_rustls::DefaultServerNameResolver::default()),
              ))
          })
          .clone();
        let (events_tx, events) = mpsc::channel(64);
        let (demand, mut demand_rx) = mpsc::channel(1);
        let (upload, upload_rx) = mpsc::channel::<Option<bytes::Bytes>>(16);
        let mut upload_rx = (args[0]["stream"] == true).then_some(upload_rx);
        // A picked file streams with its size, as servers like S3 refuse chunked uploads.
        let length = args[0]["length"].as_u64();
        // XHR reports upload progress: a body in memory goes in parts, and each part that hyper takes is an event.
        let progress = args[0]["progress"] == true;
        let wake = crate::engine::Waker::current();
        // The names of the request in devtools and in `webRequest`.
        let (label, kind) = match kind {
          Some("xhr") => ("xhr", "xhr"),
          Some("eventsource") => ("eventsource", "xhr"),
          Some("image") => ("image", "image"),
          Some("font") => ("font", "font"),
          Some("stylesheet") => ("stylesheet", "stylesheet"),
          Some("media") => ("media", "media"),
          _ => ("fetch", "xhr"),
        };
        let record =
          crate::native::devtools::request(page, label, &method, url.as_str(), body.len() as u64);
        let task = network.spawn(boxed(async move {
                    let result: Result<()> = async {
                        if upload_rx.is_some() { for _ in 0..16 { if events_tx.send(json!({"kind":"upload"}).into()).await.is_err() { return Ok(()); } } wake.wake(); }
                        let (mut redirects, mut hook) = (0, 0);
                        let response = loop {
                            let mut sent = headers.clone();
                            let has = |name: &str| headers.iter().any(|(key, _)| key.eq_ignore_ascii_case(name));
                            if !has("accept") { sent.push(("accept".into(), "*/*".into())); }
                            if !has("accept-encoding") && !has("range") { sent.push(("accept-encoding".into(), "gzip, zstd".into())); }
                            if let Some(window) = page && let Some(next) = hooks::before(&mut hook, &url, kind, &method, Some(window), &mut sent).await? {
                                ensure!(redirects < 20 && scheme::redirects(&url, &next), "Invalid redirect {next}");
                                url = next;
                                redirects += 1;
                                continue;
                            }
                            let mut request = hyper::Request::builder().method(method.as_bytes()).uri(url.as_str());
                            for (name, value) in &sent { request = request.header(name, header_value(value)?); }
                            if url.scheme() == "http" && let Some(auth) = proxy(false, url.host_str().unwrap_or("")).and_then(|proxy| proxy.auth) { request = request.header("proxy-authorization", format!("Basic {auth}")); }
                            let streaming = upload_rx.is_some();
                            let parts = progress && !streaming && body.len() > 1 << 16;
                            if parts { request = request.header("content-length", body.len()); }
                            else if streaming && let Some(length) = length { request = request.header("content-length", length); }
                            let request_body = if parts {
                                let sender = (events_tx.clone(), wake.clone());
                                http_body_util::StreamBody::new(futures_util::stream::unfold((body.clone(), 0, sender), |(body, sent, sender)| async move {
                                    if sent >= body.len() { return None; }
                                    if sent > 0 {
                                        sender.0.send(json!({"kind": "sent", "bytes": sent}).into()).await.ok()?;
                                        sender.1.wake();
                                    }
                                    let end = body.len().min(sent + (1 << 16));
                                    Some((Ok::<_, std::io::Error>(hyper::body::Frame::data(body.slice(sent..end))), (body, end, sender)))
                                })).boxed_unsync()
                            } else if let Some(receiver) = upload_rx.take() {
                                let sender = (events_tx.clone(), wake.clone());
                                http_body_util::StreamBody::new(futures_util::stream::unfold((receiver, sender), |(mut receiver, sender)| async move {
                                    let chunk = receiver.recv().await.flatten()?;
                                    sender.0.send(json!({"kind": "upload"}).into()).await.ok()?;
                                    sender.1.wake();
                                    Some((Ok::<_, std::io::Error>(hyper::body::Frame::data(chunk)), (receiver, sender)))
                                })).boxed_unsync()
                            } else { http_body_util::Full::new(body.clone()).map_err(|never| match never {}).boxed_unsync() };
                            let mut response = if page.is_some() && scheme::handled(url.scheme()) {
                                scheme::request(&url, &method, &sent, request_body.collect().await?.to_bytes()).await?
                            } else {
                                agent.request(request.body(request_body)?).await?.map(|body| body.map_err(anyhow::Error::from).boxed_unsync())
                            };
                            if let Some(window) = page { hooks::received(&mut hook, &url, kind, &method, Some(window), &mut response).await?; }
                            let status = response.status().as_u16();
                            if !matches!(status, 301 | 302 | 303 | 307 | 308) { break response; }
                            ensure!(redirect != "error", "Redirect is not allowed");
                            if redirect == "manual" { break response; }
                            let Some(value) = response.headers().get("location") else { break response; };
                            ensure!(redirects < 20, "Too many redirects");
                            let mut next = location(&url, value)?;
                            ensure!(scheme::redirects(&url, &next), "Invalid redirect scheme");
                            ensure!(next.username().is_empty() && next.password().is_none(), "Redirect credentials are not supported");
                            next.set_fragment(None);
                            if url.origin() != next.origin() {
                                headers.retain(|(name, _)| !matches!(name.as_str(), "authorization" | "proxy-authorization" | "cookie"));
                            }
                            ensure!(!streaming || status == 303, "Cannot replay a stream body after a redirect");
                            if (matches!(status, 301 | 302) && method == "POST") || (status == 303 && method != "GET" && method != "HEAD") {
                                method = "GET".into();
                                body = bytes::Bytes::new();
                                headers.retain(|(name, _)| !matches!(name.as_str(), "content-type" | "content-length" | "content-encoding" | "content-language" | "content-location"));
                            }
                            url = next;
                            redirects += 1;
                        };
                        let (parts, mut response) = response.into_parts();
                        let encoded = |name: &str| parts.headers.get_all("content-encoding").iter().any(|value| value == name);
                        let mut gzip = encoded("gzip").then(|| flate2::write::GzDecoder::new(Vec::new()));
                        // The codec, whether its stream ended, whether it has more output, and whether it got input. As Chrome, the window is at most 8 MB.
                        let mut zstd = if encoded("zstd") { Some((crate::node::system::Codec::new("zstd", true, None, Some(23), None)?, false, false, false)) } else { None };
                        let headers: Vec<_> = parts.headers.iter().filter(|(name, _)| gzip.is_none() && zstd.is_none() || !matches!(name.as_str(), "content-encoding" | "content-length")).map(|(name, value)| {
                            (name.as_str(), header_text(value))
                        }).collect();
                        crate::native::devtools::update(record, |request| {
                            request.status = Some(parts.status.as_u16());
                            request.mime = parts.headers.get("content-type").and_then(|value| value.to_str().ok()).map(Into::into);
                        });
                        // hyper keeps only a reason phrase that is not the usual one of its status.
                        let reason: String = match parts.extensions.get::<hyper::ext::ReasonPhrase>() {
                            Some(reason) => reason.as_bytes().iter().map(|&byte| char::from(byte)).collect(),
                            None => parts.status.canonical_reason().unwrap_or("").into(),
                        };
                        let metadata = json!({"kind": "headers", "status": parts.status.as_u16(),
                            "statusText": reason, "headers": headers,
                            "url": url.as_str(), "redirected": redirects > 0});
                        if events_tx.send(metadata.into()).await.is_err() { return Ok(()); }
                        wake.wake();
                        let (mut buffer, mut input, mut wanted, mut ended, mut pulled) = (Vec::new(), bytes::Bytes::new(), false, false, false);
                        loop {
                            // Limit read-ahead before the first pull: unread bodies retain buffers until GC.
                            let limit = if pulled { 1 << 20 } else { 64 << 10 };
                            // Gzip data can inflate 1000 times, so inflate it in small steps.
                            while (!input.is_empty() || zstd.as_ref().is_some_and(|zstd| zstd.2)) && buffer.len() < limit {
                                match (&mut gzip, &mut zstd) {
                                    (Some(decoder), _) => {
                                        let mut chunk = input.split_to(input.len().min(4096));
                                        while !chunk.is_empty() {
                                            // As Chrome, data after the end of the gzip stream is dropped.
                                            match decoder.write(&chunk)? { 0 => { input.clear(); break; } read => { let _ = chunk.split_to(read); } }
                                        }
                                        buffer.append(decoder.get_mut());
                                    }
                                    (_, Some((codec, done, more, got))) => {
                                        let (output, read) = codec.write(&input, 0, done, limit - buffer.len())?;
                                        (*more, *got) = (output.len() == limit - buffer.len(), *got || !input.is_empty());
                                        buffer.extend_from_slice(&output);
                                        // Data after the end of the stream is dropped, as in Node.js.
                                        input = if read < input.len() { bytes::Bytes::new() } else { input.split_off(read) };
                                    }
                                    _ => buffer.extend_from_slice(&std::mem::take(&mut input)),
                                }
                            }
                            if wanted && (ended || !buffer.is_empty()) {
                                wanted = false;
                                let done = buffer.is_empty();
                                ensure!(!done || zstd.as_ref().is_none_or(|zstd| zstd.1 || !zstd.3), "Incomplete Zstd data");
                                crate::native::devtools::update(record, |request| if done { request.end(None) } else { request.received(&buffer) });
                                let event = if done { json!({"kind": "done"}).into() } else { crate::engine::payload::Payload::with_bytes(json!({"kind":"chunk"}), "bytes", std::mem::take(&mut buffer)) };
                                if events_tx.send(event).await.is_err() { break; }
                                wake.wake();
                                if done { break; }
                                continue;
                            }
                            tokio::select! {
                                demand = demand_rx.recv() => { if demand.is_none() { break; } wanted = true; pulled = true; }
                                frame = response.frame(), if !ended && input.is_empty() && buffer.len() < limit => match frame.transpose()? {
                                    Some(frame) => input = frame.into_data().unwrap_or_default(),
                                    None => {
                                        if let Some(decoder) = gzip.as_mut().filter(|decoder| decoder.header().is_some()) { decoder.try_finish()?; buffer.append(decoder.get_mut()); }
                                        ended = true;
                                    }
                                },
                            }
                        }
                        Ok(())
                    }.await;
                    if let Err(error) = result {
                        crate::native::devtools::update(record, |request| request.end(Some(format!("{error:#}"))));
                        let mut event = json!({"kind": "error", "message": format!("{error:#}"), "blocked": PrivateNetwork::caused(&error)});
                        // Node contexts get the system error, as the `cause` of Node's fetch has it.
                        if let Some(io) = error.chain().find_map(|error| error.downcast_ref::<std::io::Error>()).filter(|_| !renderer) {
                            let lookup = io.kind() == std::io::ErrorKind::NotFound && io.raw_os_error().is_none();
                            event["code"] = (if lookup { "ENOTFOUND" } else { crate::node::code(io) }).into();
                            event["errno"] = (if lookup { Some(-3008) } else { crate::node::errno(io) }).into();
                            event["syscall"] = (if lookup { "getaddrinfo" } else { "connect" }).into();
                        }
                        let _ = events_tx.send(event.into()).await;
                        wake.wake();
                    }
                }));
        self.next_id += 1;
        self.fetches.insert(
          self.next_id,
          Fetch {
            events,
            demand,
            upload,
            task,
          },
        );
        Ok(json!(self.next_id))
      }
      "fetch.upload" => {
        if let Some(fetch) = self
          .fetches
          .get(&args[0].as_u64().context("Expected fetch ID")?)
        {
          let chunk = if args[1].is_null() {
            None
          } else {
            Some(bytes::Bytes::from(bytes(&args[1])?))
          };
          if let Err(mpsc::error::TrySendError::Full(_)) = fetch.upload.try_send(chunk) {
            bail!("Upload is not ready");
          }
        }
        Ok(Value::Null)
      }
      "fetch.pull" => {
        if let Some(fetch) = self
          .fetches
          .get(&args[0].as_u64().context("Expected fetch ID")?)
          && let Err(mpsc::error::TrySendError::Closed(())) = fetch.demand.try_send(())
        {
          // The task ended before this read, and its last event waits unread: poll again.
          crate::engine::Waker::current().wake();
        }
        Ok(Value::Null)
      }
      "fetch.cancel" => {
        self
          .fetches
          .remove(&args[0].as_u64().context("Expected fetch ID")?);
        Ok(Value::Null)
      }
      "fetch.poll" => {
        let mut events = Vec::new();
        self.fetches.retain(|&id, fetch| {
          match drain(&mut events, id, &mut fetch.events, &["done", "error"]) {
            None => true,
            Some(clean) => {
              if !clean {
                events.push(json!({"id": id, "kind": "error", "message": "Fetch worker closed"}));
              }
              false
            }
          }
        });
        Ok(json!(events))
      }
      "standard" => {
        Ok((self.role.window().is_some() && args[0].as_str().is_some_and(scheme::standard)).into())
      }
      // Main sets the user agent of a window, or with no window the one of the app. A page reads its own.
      "userAgent" => {
        let window = match self.role {
          crate::engine::Role::Main => args[0].as_u64(),
          crate::engine::Role::Preload(window) | crate::engine::Role::Renderer(window) => {
            Some(worker::window().unwrap_or(window))
          }
        };
        if let (crate::engine::Role::Main, Some(agent)) = (self.role, args[1].as_str()) {
          AGENTS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert_default()
            .insert(window, agent.into());
        }
        Ok(json!(&*user_agent(window)))
      }
      // Main can set the proxy rules. Gives the proxy of a URL in the form of a PAC result.
      "proxy" => {
        if let (crate::engine::Role::Main, Some(config)) = (self.role, args[1].as_object()) {
          let rules = proxy_rules(config)?;
          *RULES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = rules;
        }
        let Some(url) = args[0].as_str() else {
          return Ok(Value::Null);
        };
        let url = Url::parse(url)?;
        let secure = matches!(url.scheme(), "https" | "wss");
        Ok(json!(proxy(secure, url.host_str().unwrap_or("")).map_or(
          "DIRECT".to_owned(),
          |proxy| format!("PROXY {}:{}", proxy.host, proxy.port)
        )))
      }
      // A CSS color as `#RRGGBB`, without its alpha.
      "color" => Ok(
        (args[0].as_str())
          .and_then(crate::css::value::color::color)
          .map_or(Value::Null, |(rgb, _)| json!(format!("#{rgb:06X}"))),
      ),
      // Slow crypto work, like RSA keys and PBKDF2, runs on the blocking pool so that the page keeps its frames.
      "crypto.async" => {
        let op = args[0]
          .as_str()
          .context("Expected crypto operation")?
          .to_owned();
        let input = crate::engine::payload::Payload::snapshot(Value::Array(
          args.as_array().map_or(&[][..], |args| &args[1..]).to_vec(),
        ));
        self.next_id += 1;
        let (id, sender, wake) = (
          self.next_id,
          self.jobs.0.clone(),
          crate::engine::Waker::current(),
        );
        crate::node::blocking(move || {
          let crate::engine::payload::Payload { value, buffers } = input;
          let mut failure = None;
          let mut result = crate::engine::payload::Payload::capture(buffers, || {
            crypto::call(&op, &value).unwrap_or_else(|error| {
              failure = Some(format!("{error:#}"));
              Value::Null
            })
          });
          result.value = match failure {
            Some(error) => json!({"id": id, "error": error}),
            None => json!({"id": id, "value": result.value}),
          };
          if sender.send(result).is_ok() {
            wake.wake();
          }
        })?;
        Ok(json!(id))
      }
      "crypto.poll" => Ok(json!(
        self
          .jobs
          .1
          .try_iter()
          .map(crate::engine::payload::Payload::into_value)
          .collect::<Vec<_>>()
      )),
      "cpus" => Ok(
        std::thread::available_parallelism()
          .map_or(1, |count| count.get())
          .into(),
      ),
      _ => match op.split_once('.') {
        Some(("platform", op)) => self.platform.call(op, args),
        Some(("serve", op)) => self.servers.call(op, args, &mut self.sockets),
        Some(("socket", op)) => self.sockets.call(op, args, self.role),
        Some(("crypto", op)) => crate::web::crypto::call(op, args),
        Some(("worker", op)) => self.workers.call(op, args),
        // An HTTP server of `node:http` gives the connection of an upgrade request to a WebSocket.
        Some(("tcp", "websocket")) => {
          let stream = self
            .tcp
            .take(args[0].as_u64().context("Expected socket ID")?)?;
          let key = args[1].as_str().context("Expected WebSocket key")?;
          Ok(json!(self.sockets.upgrade(
            stream,
            key,
            args[2].as_str().unwrap_or("")
          )?))
        }
        Some(("tcp", op)) => self.tcp.call(op, args),
        Some(("storage", op)) => self.storage.call(op, args),
        Some(("indexeddb", op)) => self.indexeddb.call(op, args),
        _ => bail!("Unknown web operation: {op}"),
      },
    }
  }
}

#[cfg(test)]
mod tests {
  #[test]
  fn only_the_private_network_rule_blocks() {
    let blocked = |inner: std::io::Error| {
      super::PrivateNetwork::caused(&anyhow::Error::new(inner).context("Fetch failed"))
    };
    let denied = std::io::ErrorKind::PermissionDenied;
    assert!(blocked(std::io::Error::new(denied, super::PrivateNetwork)));
    assert!(!blocked(std::io::Error::new(
      denied,
      "Operation not permitted"
    )));
    assert!(!blocked(std::io::Error::from(denied)));
  }

  // No other test of this binary reaches a private address, so the flag of the process can change here.
  #[test]
  fn the_local_network_feature_lets_pages_reach_private_addresses() {
    use std::sync::atomic::Ordering::Relaxed;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let connect = || {
      let network = super::network().unwrap();
      network
        .block_on(super::connect("127.0.0.1", port, true))
        .map(drop)
    };
    assert!(!super::LOCAL_NETWORK.load(Relaxed));
    assert_eq!(
      connect().unwrap_err().kind(),
      std::io::ErrorKind::PermissionDenied
    );
    super::LOCAL_NETWORK.store(true, Relaxed);
    let reached = connect();
    super::LOCAL_NETWORK.store(false, Relaxed);
    reached.unwrap();
  }
}
