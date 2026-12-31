use crate::web::bytes;
use anyhow::{Context, Result, bail, ensure};
use futures_util::{SinkExt, StreamExt};
use rustls::pki_types::ServerName;
use serde_json::{Value, json};
use std::{
  collections::HashMap,
  sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
  },
};
use tokio::{
  io::{AsyncRead, AsyncWrite},
  sync::mpsc,
  task::JoinHandle,
};
use tokio_rustls::TlsConnector;
use tokio_tungstenite::{
  WebSocketStream,
  tungstenite::{
    Error, Message,
    client::IntoClientRequest,
    error::ProtocolError,
    protocol::{CloseFrame, WebSocketConfig, frame::coding::CloseCode},
  },
};

pub(crate) struct Socket {
  commands: mpsc::UnboundedSender<Message>,
  events: mpsc::Receiver<crate::engine::payload::Payload>,
  written: Arc<AtomicUsize>,
  task: JoinHandle<()>,
}

impl Drop for Socket {
  fn drop(&mut self) {
    self.task.abort();
  }
}

pub(crate) trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}
type Stream = WebSocketStream<Box<dyn Io>>;

async fn run(
  socket: Stream,
  mut commands: mpsc::UnboundedReceiver<Message>,
  events: mpsc::Sender<crate::engine::payload::Payload>,
  written: Arc<AtomicUsize>,
  wake: crate::engine::Waker,
  record: Option<u64>,
) -> Result<()> {
  let (writer, mut reader) = socket.split();
  let writer = tokio::sync::Mutex::new(writer);
  // Reads must go on while a send waits for the peer, or two peers that both stream can deadlock.
  let read = async {
    while let Some(message) = reader.next().await {
      let event = match message {
        // As in Chrome, a lost connection gives only `close`. Protocol errors also give `error`.
        Err(Error::Io(_) | Error::ConnectionClosed | Error::AlreadyClosed)
        | Err(Error::Protocol(ProtocolError::ResetWithoutClosingHandshake)) => break,
        Err(error) => return Err(error.into()),
        Ok(message) => message,
      };
      let event = match event {
        Message::Text(text) => {
          crate::native::devtools::update(record, |request| request.received(text.as_bytes()));
          json!({"kind":"message","text":text.as_str()}).into()
        }
        Message::Binary(bytes) => {
          crate::native::devtools::update(record, |request| request.received(&bytes));
          crate::engine::payload::Payload::with_bytes(json!({"kind":"message"}), "bytes", bytes)
        }
        Message::Close(frame) => {
          let (code, reason) = frame
            .map(|f| (u16::from(f.code), f.reason.to_string()))
            .unwrap_or((1005, String::new()));
          let _ = writer.lock().await.close().await;
          let _ = events
            .send(json!({"kind":"close","code":code,"reason":reason,"clean":true}).into())
            .await;
          wake.wake();
          return Ok(());
        }
        _ => continue,
      };
      if events.send(event).await.is_err() {
        return Ok(());
      }
      wake.wake();
    }
    let _ = events
      .send(json!({"kind":"close","code":1006,"reason":"","clean":false}).into())
      .await;
    wake.wake();
    Ok(())
  };
  let write = async {
    while let Some(command) = commands.recv().await {
      let (size, closing) = (command.len(), command.is_close());
      writer.lock().await.send(command).await?;
      written.fetch_add(size, Ordering::Relaxed);
      crate::native::devtools::update(record, |request| request.sent += size as u64);
      if commands.is_empty() {
        wake.wake();
      }
      if closing {
        // A peer that never answers the close frame would keep the socket CLOSING forever.
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        let _ = events
          .send(json!({"kind":"close","code":1006,"reason":"","clean":false}).into())
          .await;
        wake.wake();
        break;
      }
    }
    anyhow::Ok(())
  };
  tokio::select! {
      result = read => result,
      result = write => result,
  }
}

fn limits() -> WebSocketConfig {
  WebSocketConfig::default()
    .max_message_size(Some(16 << 20))
    .max_frame_size(Some(16 << 20))
}

#[derive(Default)]
pub(crate) struct State {
  sockets: HashMap<u64, Socket>,
  next_id: u64,
}

impl State {
  fn start(
    &mut self,
    open: impl Future<Output = Result<(Stream, String)>> + Send + 'static,
    record: Option<u64>,
  ) -> Result<u64> {
    let (commands, command_rx) = mpsc::unbounded_channel();
    let (event_tx, events) = mpsc::channel(64);
    let written = Arc::new(AtomicUsize::new(0));
    let counter = written.clone();
    let wake = crate::engine::Waker::current();
    let task = crate::web::network()?.spawn(crate::web::boxed(async move {
      let result = async {
        let (socket, protocol) = open.await?;
        crate::native::devtools::update(record, |request| {
          request.status = Some(101);
          request.end(None);
        });
        let _ = event_tx
          .send(json!({"kind":"open","protocol":protocol}).into())
          .await;
        wake.wake();
        run(
          socket,
          command_rx,
          event_tx.clone(),
          counter,
          wake.clone(),
          record,
        )
        .await
      }
      .await;
      if let Err(error) = result {
        crate::native::devtools::update(record, |request| request.end(Some(format!("{error:#}"))));
        let _ = event_tx
          .send(json!({"kind":"error","message":format!("{error:#}")}).into())
          .await;
        wake.wake();
      }
    }));
    self.next_id += 1;
    self.sockets.insert(
      self.next_id,
      Socket {
        commands,
        events,
        written,
        task,
      },
    );
    Ok(self.next_id)
  }

  pub(crate) fn is_open(&self, id: u64) -> bool {
    self.sockets.contains_key(&id)
  }

  pub(crate) fn close(&mut self, ids: &[u64]) {
    for id in ids {
      self.sockets.remove(id);
    }
  }

  pub(crate) fn accept<T: Io + 'static>(
    &mut self,
    stream: impl Future<Output = Result<T>> + Send + 'static,
    protocol: String,
  ) -> Result<u64> {
    ensure!(self.sockets.len() < 1024, "Too many WebSockets");
    self.start(
      async move {
        let transport: Box<dyn Io> = Box::new(stream.await?);
        let socket = WebSocketStream::from_raw_socket(
          transport,
          tokio_tungstenite::tungstenite::protocol::Role::Server,
          Some(limits()),
        )
        .await;
        Ok((socket, protocol))
      },
      None,
    )
  }

  /// Answers the upgrade request that came on `stream` and makes it a WebSocket.
  pub(crate) fn upgrade<T: Io + 'static>(
    &mut self,
    stream: impl Future<Output = Result<T>> + Send + 'static,
    key: &str,
    protocol: &str,
  ) -> Result<u64> {
    ensure!(
      base64::Engine::decode(&base64::engine::general_purpose::STANDARD, key)?.len() == 16,
      "Invalid WebSocket key"
    );
    let mut head = format!(
      "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n",
      tokio_tungstenite::tungstenite::handshake::derive_accept_key(key.as_bytes())
    );
    if !protocol.is_empty() {
      head += &format!("Sec-WebSocket-Protocol: {protocol}\r\n");
    }
    head += "\r\n";
    self.accept(
      async move {
        let mut stream = stream.await?;
        tokio::io::AsyncWriteExt::write_all(&mut stream, head.as_bytes()).await?;
        Ok(stream)
      },
      protocol.to_owned(),
    )
  }

  pub(crate) fn call(
    &mut self,
    op: &str,
    args: &Value,
    role: crate::engine::Role,
  ) -> Result<Value> {
    match op {
      "connect" => {
        ensure!(self.sockets.len() < 256, "Too many WebSockets");
        let url = url::Url::parse(args[0].as_str().context("Expected WebSocket URL")?)?;
        ensure!(
          matches!(url.scheme(), "ws" | "wss") && url.fragment().is_none(),
          "Invalid WebSocket URL"
        );
        let mut request = url.as_str().into_client_request()?;
        let protocols: Vec<String> = serde_json::from_value(args[1].clone())?;
        if !protocols.is_empty() {
          request
            .headers_mut()
            .insert("sec-websocket-protocol", protocols.join(", ").parse()?);
        }
        if let Some(headers) = args[2].as_object() {
          ensure!(role.has_node_apis(), "Pages can't set WebSocket headers");
          for (name, value) in headers {
            request.headers_mut().append(
              hyper::header::HeaderName::from_bytes(name.as_bytes())?,
              crate::web::header_value(value.as_str().context("Expected a header value")?)?,
            );
          }
        }
        if !role.has_node_apis() {
          for name in ["pragma", "cache-control"] {
            (request.headers_mut())
              .insert(name, hyper::header::HeaderValue::from_static("no-cache"));
          }
        }
        // Electron sends this origin for the pages of an app.
        if role != crate::engine::Role::Main && !request.headers().contains_key("origin") {
          (request.headers_mut())
            .insert("origin", hyper::header::HeaderValue::from_static("file://"));
        }
        if let crate::engine::Role::Preload(window) | crate::engine::Role::Renderer(window) = role
          && !request.headers().contains_key("user-agent")
        {
          (request.headers_mut()).insert(
            "user-agent",
            crate::web::user_agent(Some(crate::web::worker::window().unwrap_or(window))).parse()?,
          );
        }
        let record =
          crate::native::devtools::request(role.window(), "websocket", "GET", url.as_str(), 0);
        let id = self.start(
          async move {
            let host = url.host_str().context("Missing WebSocket host")?;
            let port = url
              .port_or_known_default()
              .context("Missing WebSocket port")?;
            let stream = match crate::web::proxy(url.scheme() == "wss", host) {
              Some(proxy) => crate::web::tunnel(&proxy, host, port).await?,
              None => crate::web::connect(host, port, !role.has_node_apis()).await?,
            };
            let stream: Box<dyn Io> = if url.scheme() == "wss" {
              let name = ServerName::try_from(host.trim_matches(['[', ']']).to_owned())?;
              crate::web::load_roots().await;
              Box::new(
                TlsConnector::from(crate::web::tls(role.trusts_extra_web_roots()))
                  .connect(name, stream)
                  .await?,
              )
            } else {
              Box::new(stream)
            };
            // As in Chrome, a client takes messages of any size.
            let config = WebSocketConfig::default()
              .max_message_size(None)
              .max_frame_size(None);
            let (socket, response) =
              tokio_tungstenite::client_async_with_config(request, stream, Some(config)).await?;
            ensure!(
              !response.headers().contains_key("sec-websocket-extensions"),
              "Server selected an unrequested extension"
            );
            let protocol = response
              .headers()
              .get("sec-websocket-protocol")
              .map(|v| v.to_str())
              .transpose()?
              .unwrap_or("");
            ensure!(
              protocol.is_empty() || protocols.iter().any(|p| p == protocol),
              "Server selected an unrequested protocol"
            );
            Ok((socket, protocol.to_owned()))
          },
          record,
        )?;
        Ok(json!(id))
      }
      "send" | "close" => {
        let id = args[0].as_u64().context("Expected socket ID")?;
        let socket = self.sockets.get(&id).context("WebSocket is closed")?;
        let message = if op == "close" {
          // Without a code, the close frame is empty.
          Message::Close(args[1].as_u64().map(|code| CloseFrame {
            code: CloseCode::from(code as u16),
            reason: args[2].as_str().unwrap_or("").to_owned().into(),
          }))
        } else if args[2] == true {
          Message::Binary(bytes(&args[1])?.into())
        } else {
          Message::Text(args[1].as_str().context("Expected text")?.to_owned().into())
        };
        let size = message.len();
        let _ = socket.commands.send(message);
        Ok(json!(size))
      }
      "abort" => {
        self
          .sockets
          .remove(&args[0].as_u64().context("Expected socket ID")?);
        Ok(Value::Null)
      }
      "poll" => {
        let mut events = Vec::new();
        self.sockets.retain(|id, socket| {
          let written = socket.written.swap(0, Ordering::Relaxed);
          if written > 0 {
            events.push(json!({"id":id,"kind":"written","bytes":written}));
          }
          crate::web::drain(&mut events, *id, &mut socket.events, &["close", "error"]).is_none()
        });
        Ok(json!(events))
      }
      _ => bail!("Unknown WebSocket operation: {op}"),
    }
  }
}
