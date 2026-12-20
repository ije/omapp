use crate::jsc::payload::Payload;
use anyhow::{Context, Result, bail};
use rustls::{
  CertificateError, ClientConfig,
  client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
  pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime, pem::PemObject},
};
use serde_json::{Value, json};
use std::{
  collections::HashMap,
  sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
  },
  task::Poll,
  time::Duration,
};
use tokio::{
  io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
  net::{TcpSocket, TcpStream},
  sync::{mpsc, watch},
  task::JoinHandle,
};

enum Command {
  Write(Vec<u8>),
  End,
  NoDelay(bool),
  // Enable, then the delay and the interval in seconds, and the probe count.
  KeepAlive(bool, u64, Option<u64>, Option<u32>),
  Tos(u32),
  // Closes with a TCP RST.
  Reset,
  Tls(Box<Upgrade>),
}
enum Upgrade {
  Connect(Arc<ClientConfig>, ServerName<'static>, Arc<Checked>),
  Accept(Arc<rustls::ServerConfig>),
  // Gives the stream to a WebSocket.
  Take(tokio::sync::oneshot::Sender<Accepted>),
}
struct Checked {
  verifier: Arc<dyn ServerCertVerifier>,
  native: bool,
  // A custom checkServerIdentity replaces the host name check, as in Node.js.
  hostname: bool,
  reject: bool,
  // The Node.js code and message of the last failed check.
  failure: Mutex<Option<(&'static str, String)>>,
}
// rustls needs `Debug`. A short text lets the linker drop the `Debug` code of the verifier and its roots.
impl std::fmt::Debug for Checked {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.write_str("Checked")
  }
}

impl ServerCertVerifier for Checked {
  fn verify_server_cert(
    &self,
    end_entity: &CertificateDer<'_>,
    intermediates: &[CertificateDer<'_>],
    server_name: &ServerName<'_>,
    ocsp_response: &[u8],
    now: UnixTime,
  ) -> Result<ServerCertVerified, rustls::Error> {
    let error = match self.verifier.verify_server_cert(
      end_entity,
      intermediates,
      server_name,
      ocsp_response,
      now,
    ) {
      Err(rustls::Error::InvalidCertificate(
        CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
      )) if !self.hostname => return Ok(ServerCertVerified::assertion()),
      Err(rustls::Error::InvalidCertificate(error)) => error,
      result => return result,
    };
    let own = |cert| {
      webpki::EndEntityCert::try_from(cert).is_ok_and(|cert| cert.issuer() == cert.subject())
    };
    let (code, message) = match &error {
      CertificateError::Expired | CertificateError::ExpiredContext { .. } => {
        ("CERT_HAS_EXPIRED", "certificate has expired".into())
      }
      CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. } => {
        ("CERT_NOT_YET_VALID", "certificate is not yet valid".into())
      }
      CertificateError::Revoked => ("CERT_REVOKED", "certificate revoked".into()),
      CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
        let presented = match &error {
          CertificateError::NotValidForNameContext { presented, .. } => presented.as_slice(),
          _ => &[],
        };
        (
          "ERR_TLS_CERT_ALTNAME_INVALID",
          format!(
            "Hostname/IP does not match certificate's altnames: {}",
            altnames(server_name, presented)
          ),
        )
      }
      CertificateError::UnknownIssuer if intermediates.is_empty() && own(end_entity) => (
        "DEPTH_ZERO_SELF_SIGNED_CERT",
        "self-signed certificate".into(),
      ),
      CertificateError::UnknownIssuer if intermediates.last().is_some_and(own) => (
        "SELF_SIGNED_CERT_IN_CHAIN",
        "self-signed certificate in certificate chain".into(),
      ),
      CertificateError::UnknownIssuer if intermediates.is_empty() => (
        "UNABLE_TO_VERIFY_LEAF_SIGNATURE",
        "unable to verify the first certificate".into(),
      ),
      CertificateError::UnknownIssuer => (
        "UNABLE_TO_GET_ISSUER_CERT_LOCALLY",
        "unable to get local issuer certificate".into(),
      ),
      CertificateError::BadSignature => (
        "CERT_SIGNATURE_FAILURE",
        "certificate signature failure".into(),
      ),
      _ => ("CERT_UNTRUSTED", "certificate not trusted".into()),
    };
    *self.failure.lock().unwrap() = Some((code, message));
    if self.reject {
      Err(rustls::Error::InvalidCertificate(error))
    } else {
      Ok(ServerCertVerified::assertion())
    }
  }
  fn verify_tls12_signature(
    &self,
    message: &[u8],
    cert: &CertificateDer<'_>,
    dss: &rustls::DigitallySignedStruct,
  ) -> Result<HandshakeSignatureValid, rustls::Error> {
    let result = self.verifier.verify_tls12_signature(message, cert, dss);
    let key = result
      .is_err()
      .then(|| crate::web::version1(cert))
      .flatten();
    let key = key
      .as_ref()
      .and_then(|key| webpki::RawPublicKeyEntity::try_from(key).ok());
    match (&result, key) {
      (Err(_), Some(key)) => rustls::crypto::ring::default_provider()
        .signature_verification_algorithms
        .mapping
        .iter()
        .filter(|(scheme, _)| *scheme == dss.scheme)
        .flat_map(|(_, algs)| algs.iter())
        .find(|alg| {
          key
            .verify_signature(**alg, message, dss.signature())
            .is_ok()
        })
        .map(|_| HandshakeSignatureValid::assertion())
        .ok_or(rustls::Error::InvalidCertificate(
          CertificateError::BadSignature,
        )),
      _ => result,
    }
  }
  fn verify_tls13_signature(
    &self,
    message: &[u8],
    cert: &CertificateDer<'_>,
    dss: &rustls::DigitallySignedStruct,
  ) -> Result<HandshakeSignatureValid, rustls::Error> {
    let result = self.verifier.verify_tls13_signature(message, cert, dss);
    match (
      &result,
      result
        .is_err()
        .then(|| crate::web::version1(cert))
        .flatten(),
    ) {
      (Err(_), Some(key)) => rustls::crypto::verify_tls13_signature_with_raw_key(
        message,
        &key,
        dss,
        &rustls::crypto::ring::default_provider().signature_verification_algorithms,
      ),
      _ => result,
    }
  }
  fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
    self.verifier.supported_verify_schemes()
  }
}
// The reason of ERR_TLS_CERT_ALTNAME_INVALID, as Node.js words it.
fn altnames(server_name: &ServerName<'_>, presented: &[String]) -> String {
  let presented = presented
    .iter()
    .map(|name| {
      name
        .replace("DnsName(\"", "DNS:")
        .replace("IpAddress(", "IP Address:")
        .trim_end_matches(['"', ')'])
        .to_owned()
    })
    .collect::<Vec<_>>()
    .join(", ");
  match server_name {
    ServerName::IpAddress(_) => format!(
      "IP: {} is not in the cert's list: {presented}",
      server_name.to_str()
    ),
    _ => format!(
      "Host: {}. is not in the cert's altnames: {presented}",
      server_name.to_str()
    ),
  }
}

trait Transport: AsyncRead + AsyncWrite + Send + Unpin + 'static {
  fn control(&self) -> std::io::Result<socket2::Socket>;
  fn address(&self) -> Value;
}
impl Transport for TcpStream {
  fn control(&self) -> std::io::Result<socket2::Socket> {
    socket2::SockRef::from(self).try_clone()
  }
  fn address(&self) -> Value {
    let local = self.local_addr().ok();
    let peer = self.peer_addr().ok();
    json!({"localAddress":local.map(|a|a.ip().to_string()),"localPort":local.map(|a|a.port()),"localFamily":local.map(|a|if a.is_ipv4(){"IPv4"}else{"IPv6"}),"remoteAddress":peer.map(|a|a.ip().to_string()),"remotePort":peer.map(|a|a.port()),"remoteFamily":peer.map(|a|if a.is_ipv4(){"IPv4"}else{"IPv6"})})
  }
}
impl Transport for tokio_rustls::client::TlsStream<Accepted> {
  fn control(&self) -> std::io::Result<socket2::Socket> {
    self.get_ref().0.control()
  }
  fn address(&self) -> Value {
    self.get_ref().0.address()
  }
}
impl Transport for tokio_rustls::server::TlsStream<Accepted> {
  fn control(&self) -> std::io::Result<socket2::Socket> {
    self.get_ref().0.control()
  }
  fn address(&self) -> Value {
    self.get_ref().0.address()
  }
}
#[cfg(unix)]
impl Transport for tokio::net::UnixStream {
  fn control(&self) -> std::io::Result<socket2::Socket> {
    socket2::SockRef::from(self).try_clone()
  }
  fn address(&self) -> Value {
    json!({})
  }
}
#[cfg(windows)]
impl Transport for tokio::net::windows::named_pipe::NamedPipeClient {
  fn control(&self) -> std::io::Result<socket2::Socket> {
    Err(std::io::ErrorKind::Unsupported.into())
  }
  fn address(&self) -> Value {
    json!({})
  }
}
#[cfg(windows)]
impl Transport for tokio::net::windows::named_pipe::NamedPipeServer {
  fn control(&self) -> std::io::Result<socket2::Socket> {
    Err(std::io::ErrorKind::Unsupported.into())
  }
  fn address(&self) -> Value {
    json!({})
  }
}

type Failure = (std::io::Error, &'static str, Value);

fn failure((error, syscall, mut details): Failure) -> Value {
  details["kind"] = "error".into();
  if syscall == "tls" {
    return details;
  }
  let (code, errno) = if syscall == "getaddrinfo" {
    ("ENOTFOUND", Some(-3008))
  } else {
    (crate::node::code(&error), crate::node::errno(&error))
  };
  let mut text = error.to_string();
  text.truncate(text.find(" (os error").unwrap_or(text.len()));
  if let Some(first) = text.get_mut(..1) {
    first.make_ascii_lowercase();
  }
  details["code"] = code.into();
  details["errno"] = errno.into();
  details["syscall"] = syscall.into();
  details["description"] = text.into();
  details
}

async fn run(
  (mut stream, extra): (Accepted, Value),
  mut pending: Option<Box<Upgrade>>,
  mut commands: mpsc::UnboundedReceiver<Command>,
  mut paused: watch::Receiver<bool>,
  unread: &Unread,
  output: mpsc::Sender<Payload>,
  wake: &crate::jsc::Waker,
) -> Result<(), Failure> {
  let events = async |event: Payload| {
    let sent = output.send(event).await.is_ok();
    wake.wake();
    sent
  };
  let io = |syscall| move |error| (error, syscall, json!({}));
  if !events(json!({"kind":"connect","address":stream.address(),"attempted":extra}).into()).await {
    return Ok(());
  }
  // A tunnel has no socket of its own to set options on.
  let control = match stream.control() {
    Err(error) if error.kind() == std::io::ErrorKind::Unsupported => None,
    control => Some(control.map_err(io("connect"))?),
  };
  loop {
    // A TLS server socket starts here, before it reads a byte.
    if let Some(upgrade) = pending.take() {
      let plain = stream;
      let (config, name, checked) = match *upgrade {
        Upgrade::Connect(config, name, checked) => (config, name, checked),
        Upgrade::Take(sender) => {
          let _ = sender.send(plain);
          return Ok(());
        }
        Upgrade::Accept(config) => {
          if !events(json!({"kind":"tls","address":plain.address()}).into()).await {
            return Ok(());
          }
          let secure = tokio_rustls::TlsAcceptor::from(config)
            .accept(plain)
            .await
            .map_err(|error| {
              let details =
                json!({"code":"ERR_SSL_HANDSHAKE_FAILURE","message":"handshake failure"});
              (error, "tls", details)
            })?;
          let event = secure_event(secure.get_ref().1, None, Vec::new());
          if !events(event).await {
            return Ok(());
          }
          stream = Box::new(secure);
          continue;
        }
      };
      if checked.native {
        crate::web::load_roots().await;
      }
      if !events(json!({"kind":"tls","address":plain.address()}).into()).await {
        return Ok(());
      }
      let secure = tokio_rustls::TlsConnector::from(config)
        .connect(name, plain)
        .await
        .map_err(|error| {
          let found = checked.failure.lock().unwrap().take();
          let inner = error.get_ref().and_then(|inner| inner.downcast_ref());
          let details = match (found, inner) {
            (Some((code, message)), _) => json!({"code":code,"message":message}),
            // JavaScript names alerts and cipher suites: the rustls texts cost 33 KB.
            (None, Some(rustls::Error::AlertReceived(alert))) => {
              json!({"alert":u8::from(*alert)})
            }
            (None, Some(rustls::Error::InvalidMessage(_))) => {
              json!({"code":"ERR_SSL_WRONG_VERSION_NUMBER","message":"wrong version number"})
            }
            (None, Some(_)) => {
              json!({"code":"ERR_SSL_HANDSHAKE_FAILURE","message":"handshake failure"})
            }
            (None, None) if error.kind() == std::io::ErrorKind::UnexpectedEof => json!({
                "code": "ECONNRESET",
                "message": concat!(
                    "Client network socket disconnected ",
                    "before secure TLS connection was established"
                ),
            }),
            (None, None) => return (error, "read", json!({})),
          };
          (error, "tls", details)
        })?;
      let event = {
        let session = &secure.get_ref().1;
        let cert = session
          .peer_certificates()
          .and_then(|certs| certs.first())
          .map_or(Vec::new(), |cert| cert.to_vec());
        let error = checked.failure.lock().unwrap().take().map(|(code, _)| code);
        secure_event(session, error, cert)
      };
      if !events(event).await {
        return Ok(());
      }
      stream = Box::new(secure);
    }
    let (mut reader, mut writer) = tokio::io::split(stream);
    let upgrading = tokio::sync::Notify::new();
    // Reads go on while a write waits for the peer, or two sockets piped into each other deadlock.
    // A read stops only while it waits, so no plain byte that arrives before a TLS upgrade is lost.
    let read = async {
      let mut bytes = [0; 16384];
      let reading = async {
        loop {
          let _ = paused.wait_for(|paused| !paused).await;
          while unread.0.load(Ordering::Relaxed) >= READ_AHEAD {
            unread.1.notified().await;
          }
          let Ok(permit) = output.reserve().await else {
            return Ok(());
          };
          let mut size = match reader.read(&mut bytes).await {
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => 0,
            result => result.map_err(io("read"))?,
          };
          let (mut data, mut last) = (bytes[..size].to_vec(), None);
          // After a full read, take what already waits in the socket into the same event.
          while size == bytes.len() && data.len() + unread.0.load(Ordering::Relaxed) < READ_AHEAD {
            match futures_util::FutureExt::now_or_never(reader.read(&mut bytes)) {
              Some(Ok(more @ 1..)) => {
                data.extend_from_slice(&bytes[..more]);
                size = more;
              }
              None => break,
              result => {
                last = result;
                break;
              }
            }
          }
          let ended = data.is_empty();
          permit.send(if ended {
            json!({"kind":"end"}).into()
          } else {
            unread.0.fetch_add(data.len(), Ordering::Relaxed);
            Payload::with_bytes(json!({"kind":"data","size":data.len()}), "bytes", data)
          });
          wake.wake();
          if ended {
            return Ok(());
          }
          if let Some(result) = last {
            if let Err(error) = result
              && error.kind() != std::io::ErrorKind::UnexpectedEof
            {
              return Err(io("read")(error));
            }
            if let Ok(permit) = output.reserve().await {
              permit.send(json!({"kind":"end"}).into());
              wake.wake();
            }
            return Ok(());
          }
        }
      };
      tokio::select! {
          result = reading => result,
          _ = upgrading.notified() => Ok(()),
      }
    };
    let write = async {
      while let Some(command) = commands.recv().await {
        match command {
          Command::Write(data) => {
            writer.write_all(&data).await.map_err(io("write"))?;
            writer.flush().await.map_err(io("write"))?;
            if !events(json!({"kind":"written","bytes":data.len()}).into()).await {
              break;
            }
          }
          Command::End => {
            writer.shutdown().await.map_err(io("shutdown"))?;
            events(json!({"kind":"finish"}).into()).await;
            break;
          }
          Command::NoDelay(value) => {
            let _ = control
              .as_ref()
              .map(|control| control.set_tcp_nodelay(value));
          }
          Command::KeepAlive(value, delay, interval, count) => {
            let Some(control) = &control else { continue };
            let _ = control.set_keepalive(value);
            if value {
              let mut keepalive = socket2::TcpKeepalive::new();
              if delay > 0 {
                keepalive = keepalive.with_time(Duration::from_secs(delay));
              }
              if let Some(interval) = interval {
                keepalive = keepalive.with_interval(Duration::from_secs(interval));
              }
              #[cfg(not(windows))]
              if let Some(count) = count {
                keepalive = keepalive.with_retries(count);
              }
              #[cfg(windows)]
              let _ = count;
              let _ = control.set_tcp_keepalive(&keepalive);
            }
          }
          Command::Tos(value) => {
            let Some(control) = &control else { continue };
            #[cfg(not(windows))]
            if let Ok(address) = control.local_addr()
              && address.is_ipv6()
            {
              let _ = control.set_tclass_v6(value);
              continue;
            }
            let _ = control.set_tos_v4(value);
          }
          Command::Reset => {
            let _ = control
              .as_ref()
              .map(|control| control.set_linger(Some(Duration::ZERO)));
            upgrading.notify_one();
            return Ok(None);
          }
          Command::Tls(upgrade) => {
            upgrading.notify_one();
            return Ok(Some(upgrade));
          }
        }
      }
      Ok(None)
    };
    let Some(upgrade) = tokio::try_join!(read, write)?.1 else {
      return Ok(());
    };
    stream = reader.unsplit(writer);
    pending = Some(upgrade);
  }
}

// The `secure` event of a TLS socket, with the certificate of the peer.
fn secure_event(session: &rustls::CommonState, error: Option<&str>, cert: Vec<u8>) -> Payload {
  let modern = session.protocol_version() == Some(rustls::ProtocolVersion::TLSv1_3);
  let mut event = json!({
      "kind": "secure",
      "protocol": if modern { "TLSv1.3" } else { "TLSv1.2" },
      "cipher": session.negotiated_cipher_suite().map(|suite| u16::from(suite.suite())),
      "alpn": session.alpn_protocol().map(String::from_utf8_lossy),
      "error": error,
      "resumed": session.handshake_kind() == Some(rustls::HandshakeKind::Resumed),
      "group": session.negotiated_key_exchange_group().map(|group| u16::from(group.name())),
  });
  for (name, algorithm) in [
    ("fingerprint", &ring::digest::SHA1_FOR_LEGACY_USE_ONLY),
    ("fingerprint256", &ring::digest::SHA256),
  ] {
    let digest = ring::digest::digest(algorithm, &cert);
    event[name] = digest
      .as_ref()
      .iter()
      .map(|byte| format!("{byte:02X}"))
      .collect::<Vec<_>>()
      .join(":")
      .into();
  }
  Payload::with_bytes(event, "bytes", cert)
}

type Accepted = Box<dyn Transport>;
// A stream that opens, and the fields that it adds to its `connect` event.
type Opening =
  std::pin::Pin<Box<dyn std::future::Future<Output = Result<(Accepted, Value), Failure>> + Send>>;
// Bytes read but not yet taken by the reader in JavaScript. Reads stop at READ_AHEAD, so a paused socket stops reading.
type Unread = (AtomicUsize, tokio::sync::Notify);
const READ_AHEAD: usize = 256 << 10;
struct Connection {
  unread: Arc<Unread>,
  commands: mpsc::UnboundedSender<Command>,
  paused: watch::Sender<bool>,
  events: mpsc::Receiver<Payload>,
  task: JoinHandle<()>,
}
impl Drop for Connection {
  fn drop(&mut self) {
    self.task.abort();
  }
}
enum Listener {
  Tcp(tokio::net::TcpListener),
  #[cfg(unix)]
  Unix(tokio::net::UnixListener, String),
  // The instance that waits for the next client, and the pipe name.
  #[cfg(windows)]
  Pipe(
    Arc<tokio::net::windows::named_pipe::NamedPipeServer>,
    String,
  ),
}
struct Server {
  events: mpsc::Receiver<Accepted>,
  // A TLS server starts TLS on each connection that it accepts.
  tls: Option<Arc<rustls::ServerConfig>>,
  // `pauseOnConnect`: a socket reads nothing before JavaScript resumes it.
  paused: bool,
  listener: Arc<Mutex<Option<Listener>>>,
  task: JoinHandle<()>,
  _port: Option<crate::web::Listening>,
}
impl Drop for Server {
  fn drop(&mut self) {
    // The listener closes here, on the JavaScript thread, so `close()` frees the address before `listen()` runs again.
    if let Ok(mut listener) = self.listener.lock() {
      #[cfg(unix)]
      if let Some(Listener::Unix(_, path)) = listener.as_ref() {
        let _ = std::fs::remove_file(path);
      }
      listener.take();
    }
    self.task.abort();
  }
}
#[derive(Default)]
pub(crate) struct State {
  connections: HashMap<u64, Connection>,
  servers: HashMap<u64, Server>,
  next_id: u64,
}

impl State {
  fn start(
    &mut self,
    future: impl std::future::Future<Output = Result<(Accepted, Value), Failure>> + Send + 'static,
  ) -> Result<u64> {
    // Boxed, so the task below is compiled once for all kinds of sockets.
    let future: Opening = Box::pin(future);
    self.spawn(future, None, false)
  }
  fn spawn(&mut self, future: Opening, pending: Option<Box<Upgrade>>, paused: bool) -> Result<u64> {
    let (commands, incoming) = mpsc::unbounded_channel();
    let (paused, pausing) = watch::channel(paused);
    let unread = Arc::new(Unread::default());
    let reading = unread.clone();
    let (output, events) = mpsc::channel(64);
    let wake = crate::jsc::Waker::current();
    let task = crate::web::network()?.spawn(crate::web::boxed(async move {
      let result = async {
        run(
          future.await?,
          pending,
          incoming,
          pausing,
          &reading,
          output.clone(),
          &wake,
        )
        .await
      }
      .await;
      let failed = result.is_err();
      if let Err(error) = result {
        let _ = output.send(failure(error).into()).await;
      }
      let _ = output
        .send(json!({"kind":"close","hadError":failed}).into())
        .await;
      wake.wake();
    }));
    self.next_id += 1;
    self.connections.insert(
      self.next_id,
      Connection {
        commands,
        unread,
        paused,
        events,
        task,
      },
    );
    Ok(self.next_id)
  }
  /// Takes the stream of a socket after the writes before it. The socket closes there.
  pub(crate) fn take(
    &self,
    id: u64,
  ) -> Result<
    impl Future<Output = Result<impl AsyncRead + AsyncWrite + Unpin + Send + 'static>> + Send + 'static,
  > {
    let socket = self.connections.get(&id).context("Socket is closed")?;
    let (sender, receiver) = tokio::sync::oneshot::channel();
    socket
      .commands
      .send(Command::Tls(Box::new(Upgrade::Take(sender))))
      .ok()
      .context("Socket is closed")?;
    Ok(async move { receiver.await.context("Socket is closed") })
  }
  pub(crate) fn call(&mut self, op: &str, args: &Value) -> Result<Value> {
    match op {
      "ip" => Ok(json!(args[0].as_str().map_or(0, |value| {
        match value.split_once('%') {
          Some((ip, zone)) => {
            if !zone.is_empty()
              && zone
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-.:".contains(&byte))
              && ip.parse::<std::net::Ipv6Addr>().is_ok()
            {
              6
            } else {
              0
            }
          }
          None => value
            .parse::<std::net::IpAddr>()
            .map_or(0, |ip| if ip.is_ipv4() { 4 } else { 6 }),
        }
      }))),
      #[cfg(unix)]
      "open" => {
        use std::os::fd::FromRawFd;
        // A copy, so destroying the socket leaves the inherited descriptor to its owner.
        let fd = unsafe {
          libc::fcntl(
            args[0].as_i64().context("Expected descriptor")? as i32,
            libc::F_DUPFD_CLOEXEC,
            64,
          )
        };
        if fd < 0 {
          return Err(std::io::Error::last_os_error().into());
        }
        let stream = unsafe { std::os::unix::net::UnixStream::from_raw_fd(fd) };
        stream.set_nonblocking(true)?;
        let id = self.start(async move {
          tokio::net::UnixStream::from_std(stream)
            .map(|stream| (Box::new(stream) as Accepted, Value::Null))
            .map_err(|error| (error, "connect", json!({})))
        })?;
        Ok(json!(id))
      }
      "connect" => {
        let options = args[0].clone();
        let id = self.start(async move {
          if let Some(path) = options["path"].as_str() {
            #[cfg(unix)]
            return tokio::net::UnixStream::connect(path)
              .await
              .map(|stream| (Box::new(stream) as Accepted, Value::Null))
              .map_err(|error| (error, "connect", json!({"address":path})));
            // While all instances are busy (ERROR_PIPE_BUSY), the server makes the next one. libuv waits 30 s too.
            #[cfg(windows)]
            {
              let deadline = std::time::Instant::now() + Duration::from_secs(30);
              loop {
                match tokio::net::windows::named_pipe::ClientOptions::new().open(path) {
                  Ok(pipe) => return Ok((Box::new(pipe) as Accepted, Value::Null)),
                  Err(error)
                    if error.raw_os_error() == Some(231)
                      && std::time::Instant::now() < deadline =>
                  {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                  }
                  Err(error) => return Err((error, "connect", json!({"address":path}))),
                }
              }
            }
          }
          use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
          let host = options["host"].as_str().unwrap_or("localhost");
          let port = options["port"]
            .as_u64()
            .and_then(|port| u16::try_from(port).ok())
            .unwrap_or(0);
          let lookup = || {
            (
              std::io::Error::from(std::io::ErrorKind::NotFound),
              "getaddrinfo",
              json!({"hostname":host}),
            )
          };
          let family = options["family"].as_u64();
          let local_port = options["localPort"].as_u64().unwrap_or_default() as u16;
          let local = options["localAddress"].as_str().filter(|ip| !ip.is_empty());
          let bind_error = |error| (error, "bind", json!({"address":local,"port":local_port}));
          let local = local
            .map(|ip| ip.parse::<IpAddr>())
            .transpose()
            .map_err(|_| bind_error(std::io::ErrorKind::InvalidInput.into()))?;
          // The addresses of a `lookup` function of JavaScript, or of the system.
          let mut addresses: Vec<SocketAddr> = match options["addresses"].as_array() {
            Some(list) => list
              .iter()
              .filter_map(|ip| ip.as_str()?.parse().ok())
              .map(|ip| SocketAddr::new(ip, port))
              .collect(),
            None => tokio::net::lookup_host((host, port))
              .await
              .map_err(|_| lookup())?
              .filter(|address| {
                !matches!(family, Some(4 | 6)) || address.is_ipv4() == (family == Some(4))
              })
              .collect(),
          };
          // With `autoSelectFamily`, as in Node.js, the families take turns, from the family of the first address, and
          // each attempt but the last has a time limit. Without it, only the first address is tried.
          let limit = options["attempt"].as_u64().map(Duration::from_millis);
          if limit.is_some() && !addresses.is_empty() {
            let mut unique = Vec::new();
            for address in addresses {
              if !unique.contains(&address) {
                unique.push(address);
              }
            }
            let first = unique[0].is_ipv4();
            let (mut same, mut other): (Vec<_>, Vec<_>) = unique
              .into_iter()
              .partition(|address| address.is_ipv4() == first);
            same.reverse();
            other.reverse();
            addresses = Vec::new();
            while !same.is_empty() || !other.is_empty() {
              addresses.extend(same.pop());
              addresses.extend(other.pop());
            }
          } else {
            addresses.truncate(1);
          }
          let count = addresses.len();
          let names = |list: &[SocketAddr]| -> Vec<String> {
            list
              .iter()
              .map(|address| format!("{}:{}", address.ip(), address.port()))
              .collect()
          };
          let mut errors = Vec::new();
          for (index, address) in addresses.iter().copied().enumerate() {
            let attempt = async {
              if local.is_some() || local_port != 0 {
                if local.is_some_and(|ip| ip.is_ipv4() != address.is_ipv4()) {
                  return Err(bind_error(std::io::ErrorKind::InvalidInput.into()));
                }
                let (socket, any) = if address.is_ipv4() {
                  (TcpSocket::new_v4(), IpAddr::V4(Ipv4Addr::UNSPECIFIED))
                } else {
                  (TcpSocket::new_v6(), IpAddr::V6(Ipv6Addr::UNSPECIFIED))
                };
                let socket = socket.map_err(bind_error)?;
                let source = SocketAddr::new(local.unwrap_or(any), local_port);
                socket.bind(source).map_err(|error| {
                  (
                    error,
                    "bind",
                    json!({"address":source.ip(),"port":local_port}),
                  )
                })?;
                socket.connect(address).await
              } else {
                TcpStream::connect(address).await
              }
              .map_err(|error| {
                (
                  error,
                  "connect",
                  json!({"address":address.ip().to_string(),"port":port}),
                )
              })
            };
            let result = match limit {
              Some(limit) if index + 1 < count => {
                match tokio::time::timeout(limit, attempt).await {
                  Ok(result) => result,
                  Err(_) => continue,
                }
              }
              _ => attempt.await,
            };
            match result {
              Ok(stream) => {
                let attempted = (count > 1).then(|| names(&addresses[..=index]));
                return Ok((Box::new(stream) as Accepted, json!(attempted)));
              }
              Err(error) => errors.push(error),
            }
          }
          if count > 1 {
            let list: Vec<_> = errors.into_iter().map(failure).collect();
            return Err((
              std::io::ErrorKind::TimedOut.into(),
              "connect",
              json!({"errors":list,"attempted":names(&addresses)}),
            ));
          }
          Err(errors.pop().unwrap_or_else(lookup))
        })?;
        Ok(json!(id))
      }
      "listen" => {
        let options = &args[0];
        let tls = (!options["tls"].is_null())
          .then(|| crate::web::server_tls(&options["tls"]))
          .transpose()?;
        let runtime = crate::web::network()?;
        let _guard = runtime.enter();
        let named = |address: std::net::SocketAddr| json!({"address":address.ip().to_string(),"family":if address.is_ipv4(){"IPv4"}else{"IPv6"},"port":address.port()});
        let (listener, address, bound) = if let Some(fd) = options["fd"].as_i64() {
          // A listening socket that the process inherited. A copy, so closing the server leaves the descriptor to its owner.
          #[cfg(unix)]
          {
            use std::os::fd::FromRawFd;
            let adopt = || -> std::io::Result<_> {
              let copy = unsafe { libc::fcntl(fd as i32, libc::F_DUPFD_CLOEXEC, 64) };
              if copy < 0 {
                return Err(std::io::Error::last_os_error());
              }
              let socket = unsafe { socket2::Socket::from_raw_fd(copy) };
              let local = socket.local_addr()?;
              socket.listen(511)?;
              socket.set_nonblocking(true)?;
              Ok(match local.as_socket() {
                Some(address) => (
                  Listener::Tcp(tokio::net::TcpListener::from_std(socket.into())?),
                  named(address),
                  Some(crate::web::Listening::new(address)),
                ),
                None => (
                  Listener::Unix(
                    tokio::net::UnixListener::from_std(socket.into())?,
                    String::new(),
                  ),
                  json!({"path":local.as_pathname().map_or(String::new(), |path| path.to_string_lossy().into())}),
                  None,
                ),
              })
            };
            match adopt() {
              Ok(adopted) => adopted,
              Err(error) => return Ok(json!({"error":failure((error, "listen", json!({})))})),
            }
          }
          #[cfg(windows)]
          {
            let _ = fd;
            return Ok(
              json!({"error":failure((std::io::ErrorKind::Unsupported.into(), "listen", json!({})))}),
            );
          }
        } else if let Some(path) = options["path"].as_str() {
          #[cfg(unix)]
          {
            let bound = tokio::net::UnixListener::bind(path).and_then(|listener| {
              use std::os::unix::fs::PermissionsExt;
              // `readableAll` and `writableAll` add the read and write rights for all users, as libuv does.
              let mode = if options["readableAll"] == true {
                0o444
              } else {
                0
              } | if options["writableAll"] == true {
                0o222
              } else {
                0
              };
              if mode != 0 {
                let rights = std::fs::metadata(path)?.permissions().mode() | mode;
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(rights))?;
              }
              Ok(listener)
            });
            match bound {
              Ok(listener) => (
                Listener::Unix(listener, path.into()),
                json!({"path":path}),
                None,
              ),
              Err(error) => {
                return Ok(json!({"error":failure((error, "listen", json!({"address":path})))}));
              }
            }
          }
          #[cfg(windows)]
          {
            match tokio::net::windows::named_pipe::ServerOptions::new()
              .first_pipe_instance(true)
              .create(path)
            {
              Ok(pipe) => (
                Listener::Pipe(Arc::new(pipe), path.into()),
                json!({"path":path}),
                None,
              ),
              Err(error) => {
                // A name in use fails with ERROR_ACCESS_DENIED, and libuv gives EADDRINUSE.
                let error = match error.raw_os_error() {
                  Some(5) => std::io::Error::from_raw_os_error(10048),
                  _ => error,
                };
                return Ok(json!({"error":failure((error, "listen", json!({"address":path})))}));
              }
            }
          }
        } else {
          let host = options["host"].as_str().unwrap_or("0.0.0.0");
          let port = u16::try_from(options["port"].as_u64().unwrap_or(0))?;
          let backlog = options["backlog"]
            .as_i64()
            .filter(|&backlog| backlog > 0)
            .unwrap_or(511) as i32;
          let bind = || -> std::io::Result<std::net::TcpListener> {
            let mut last = None;
            for address in std::net::ToSocketAddrs::to_socket_addrs(&(host, port))? {
              let socket = socket2::Socket::new(
                socket2::Domain::for_address(address),
                socket2::Type::STREAM,
                None,
              )?;
              #[cfg(unix)]
              socket.set_reuse_address(true)?;
              // As in libuv, only some systems balance connections between sockets on one port.
              if options["reusePort"] == true {
                #[cfg(any(target_os = "linux", target_os = "freebsd"))]
                socket.set_reuse_port(true)?;
                #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
                return Err(std::io::ErrorKind::Unsupported.into());
              }
              if address.is_ipv6() && options["ipv6Only"] == true {
                socket.set_only_v6(true)?;
              }
              match socket
                .bind(&address.into())
                .and_then(|()| socket.listen(backlog))
              {
                Ok(()) => return Ok(socket.into()),
                Err(error) => last = Some(error),
              }
            }
            Err(last.unwrap_or_else(|| std::io::ErrorKind::AddrNotAvailable.into()))
          };
          let listener = match bind() {
            Ok(listener) => listener,
            Err(error) => {
              return Ok(
                json!({"error":failure((error, "listen", json!({"address":host,"port":port})))}),
              );
            }
          };
          let address = listener.local_addr()?;
          listener.set_nonblocking(true)?;
          (
            Listener::Tcp(tokio::net::TcpListener::from_std(listener)?),
            named(address),
            Some(crate::web::Listening::new(address)),
          )
        };
        let listener = Arc::new(Mutex::new(Some(listener)));
        let accepting = listener.clone();
        let (sender, events) = mpsc::channel(64);
        let wake = crate::jsc::Waker::current();
        let task = runtime.spawn(crate::web::boxed(async move {
          loop {
            #[cfg(windows)]
            let pipe = match accepting.lock().as_deref() {
              Ok(Some(Listener::Pipe(pipe, name))) => Some((pipe.clone(), name.clone())),
              _ => None,
            };
            let accept = std::future::poll_fn(|cx| match accepting.lock().as_deref() {
              Ok(Some(Listener::Tcp(listener))) => listener
                .poll_accept(cx)
                .map_ok(|(stream, _)| Box::new(stream) as Accepted),
              #[cfg(unix)]
              Ok(Some(Listener::Unix(listener, _))) => listener
                .poll_accept(cx)
                .map_ok(|(stream, _)| Box::new(stream) as Accepted),
              _ => Poll::Pending,
            });
            #[cfg(unix)]
            let accepted = accept.await;
            #[cfg(windows)]
            let accepted = async {
              // A client takes the waiting instance, and a new one waits for the next client.
              if let Some((pipe, name)) = pipe {
                let connected = pipe.connect().await;
                let next =
                  Arc::new(tokio::net::windows::named_pipe::ServerOptions::new().create(&name)?);
                if let Ok(Some(Listener::Pipe(waiting, _))) = accepting.lock().as_deref_mut() {
                  *waiting = next;
                }
                connected?;
                return Arc::try_unwrap(pipe)
                  .map(|pipe| Box::new(pipe) as Accepted)
                  .map_err(|_| std::io::ErrorKind::BrokenPipe.into());
              }
              accept.await
            }
            .await;
            match accepted {
              Ok(stream) => {
                if sender.send(stream).await.is_err() {
                  break;
                }
                wake.wake();
              }
              Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
            }
          }
        }));
        self.next_id += 1;
        self.servers.insert(
          self.next_id,
          Server {
            events,
            tls,
            paused: options["pauseOnConnect"] == true,
            listener,
            task,
            _port: bound,
          },
        );
        Ok(json!({"id":self.next_id,"address":address}))
      }
      "taken" => {
        // A closed socket has no reader left to wait for.
        if let Some(socket) = self
          .connections
          .get(&args[0].as_u64().context("Expected socket ID")?)
        {
          let size = args[1].as_u64().unwrap_or(0) as usize;
          let _ = socket
            .unread
            .0
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
              Some(value.saturating_sub(size))
            });
          socket.unread.1.notify_one();
        }
        Ok(Value::Null)
      }
      "write" | "end" | "pause" | "noDelay" | "keepAlive" | "tos" | "reset" | "tls" => {
        let socket = self
          .connections
          .get(&args[0].as_u64().context("Expected socket ID")?)
          .context("Socket is closed")?;
        let command = match op {
          "write" => Command::Write(crate::web::bytes(&args[1])?),
          "end" => Command::End,
          "reset" => Command::Reset,
          "pause" => {
            socket.paused.send_replace(args[1] == true);
            if args[1] != true {
              // The reader drained the buffer, so the bytes before the pause count as taken.
              socket.unread.0.store(0, Ordering::Relaxed);
              socket.unread.1.notify_one();
            }
            return Ok(Value::Null);
          }
          "noDelay" => Command::NoDelay(args[1] == true),
          "tos" => Command::Tos(args[1].as_u64().unwrap_or(0) as u32),
          "tls" => {
            let options = &args[1];
            let verifier: Arc<dyn ServerCertVerifier> = match options["ca"].as_str() {
              Some(ca) => {
                let mut roots = rustls::RootCertStore::empty();
                for cert in CertificateDer::pem_slice_iter(ca.as_bytes()) {
                  roots.add(cert?)?;
                }
                rustls::client::WebPkiServerVerifier::builder(Arc::new(roots)).build()?
              }
              None => crate::web::roots(true),
            };
            let checked = Arc::new(Checked {
              verifier,
              native: options["ca"].is_null(),
              hostname: options["check"] != true,
              reject: options["reject"] != false,
              failure: Mutex::default(),
            });
            let builder = ClientConfig::builder()
              .dangerous()
              .with_custom_certificate_verifier(checked.clone());
            let mut config = match (options["cert"].as_str(), options["key"].as_str()) {
              (Some(cert), Some(key)) => builder.with_client_auth_cert(
                CertificateDer::pem_slice_iter(cert.as_bytes()).collect::<Result<_, _>>()?,
                PrivateKeyDer::from_pem_slice(key.as_bytes())?,
              )?,
              _ => builder.with_no_client_auth(),
            };
            config.alpn_protocols = serde_json::from_value::<Vec<String>>(options["alpn"].clone())?
              .into_iter()
              .map(String::into_bytes)
              .collect();
            let name = ServerName::try_from(
              options["servername"]
                .as_str()
                .context("Expected server name")?
                .to_owned(),
            )?;
            Command::Tls(Box::new(Upgrade::Connect(Arc::new(config), name, checked)))
          }
          _ => Command::KeepAlive(
            args[1] == true,
            args[2].as_u64().unwrap_or(0),
            args[3].as_u64(),
            args[4].as_u64().map(|count| count as u32),
          ),
        };
        // A task that ended has queued its error and close events, which tell the socket.
        let _ = socket.commands.send(command);
        Ok(Value::Null)
      }
      // `tls.checkServerIdentity()`: the reason why a certificate is not valid for a host name, or null.
      "name" => {
        let cert = CertificateDer::from(crate::web::bytes(&args[0])?);
        let host = args[1].as_str().context("Expected host name")?;
        let name = ServerName::try_from(host.to_owned())?;
        Ok(
          match webpki::EndEntityCert::try_from(&cert)?.verify_is_valid_for_subject_name(&name) {
            Ok(()) => Value::Null,
            Err(webpki::Error::CertNotValidForName(context)) => {
              json!(altnames(&name, &context.presented))
            }
            Err(_) => json!(altnames(&name, &[])),
          },
        )
      }
      // A new certificate and key for the next connections of a TLS server.
      "secure" => {
        let tls = crate::web::server_tls(&args[1])?;
        // With no server, this only checks the certificate and key.
        if let Some(server) = args[0].as_u64().and_then(|id| self.servers.get_mut(&id)) {
          server.tls = Some(tls);
        }
        Ok(Value::Null)
      }
      // The root certificates of the system, or the ones of NODE_EXTRA_CA_CERTS, in PEM.
      "roots" => {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        let certs: Vec<Vec<u8>> = if args[0] == "extra" {
          std::env::var_os("NODE_EXTRA_CA_CERTS")
            .and_then(|path| std::fs::read(path).ok())
            .map(|pem| {
              CertificateDer::pem_slice_iter(&pem)
                .flatten()
                .map(|cert| cert.to_vec())
                .collect()
            })
            .unwrap_or_default()
        } else {
          rustls_native_certs::load_native_certs()
            .certs
            .into_iter()
            .map(|cert| cert.to_vec())
            .collect()
        };
        Ok(json!(
          certs
            .iter()
            .map(|der| {
              let text = STANDARD.encode(der);
              let lines: Vec<_> = text
                .as_bytes()
                .chunks(64)
                .map(String::from_utf8_lossy)
                .collect();
              format!(
                "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----",
                lines.join("\n")
              )
            })
            .collect::<Vec<_>>()
        ))
      }
      "destroy" => {
        self
          .connections
          .remove(&args[0].as_u64().context("Expected socket ID")?);
        Ok(Value::Null)
      }
      "stop" => {
        self
          .servers
          .remove(&args[0].as_u64().context("Expected server ID")?);
        Ok(Value::Null)
      }
      "poll" => {
        let mut events = Vec::new();
        let mut accepted = Vec::new();
        for (&id, server) in &mut self.servers {
          for _ in 0..64 {
            let Ok(stream) = server.events.try_recv() else {
              break;
            };
            accepted.push((id, stream, server.tls.clone(), server.paused));
          }
        }
        for (server, stream, tls, paused) in accepted {
          let address = stream.address();
          let socket = self.spawn(
            Box::pin(async { Ok((stream, Value::Null)) }),
            tls.map(|config| Box::new(Upgrade::Accept(config))),
            paused,
          )?;
          events.push(json!({"server":server,"id":socket,"kind":"connection","address":address}));
        }
        self.connections.retain(|&id, socket| {
          crate::web::drain(&mut events, id, &mut socket.events, &["close"]).is_none()
        });
        Ok(json!(events))
      }
      _ => bail!("Unsupported TCP operation: {op}"),
    }
  }
}
