use ::wry::{WebContext, WebView, WebViewBuilder};
use anyhow::{Context, Result, bail, ensure};
use base64::Engine;
use raw_window_handle::RawWindowHandle;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
  cell::RefCell,
  collections::{HashMap, HashSet, VecDeque},
  fmt::Write,
  rc::Rc,
  sync::{Arc, Mutex},
};

#[cfg(target_os = "linux")]
#[path = "platform/linux.rs"]
mod linux;
#[cfg(target_os = "linux")]
use linux::Window;
#[cfg(target_os = "windows")]
#[path = "platform/windows.rs"]
mod windows;
#[cfg(target_os = "windows")]
use windows::Window;

// The events for the runtime, and the ids of the evaluations that wait for their result.
#[derive(Default)]
pub(crate) struct Events(Mutex<VecDeque<Value>>, Mutex<HashSet<u64>>);

impl Events {
  pub(crate) fn take(&self) -> Vec<Value> {
    self.0.lock().unwrap().drain(..).collect()
  }

  fn push(&self, mut event: Value) {
    // A snapshot has the size of the view.
    if event["value"]["png"].is_null() && event.to_string().len() > 4 * 1024 * 1024 {
      event = match event["type"].as_str() {
        Some("evaluation") => {
          json!({"type":"evaluation", "id":event["id"], "error":"Browser result exceeds 4 MiB"})
        }
        Some("message") => {
          json!({"type":"message", "data":{"kind":"error", "message":"A message of the page exceeds 4 MiB and was dropped"}, "url":event["url"], "mainFrame":event["mainFrame"]})
        }
        _ => return,
      };
    }
    // A new page never sends the results of the old one, so they end with an error, as on macOS.
    if event["type"] == "did-start-loading" {
      for id in std::mem::take(&mut *self.1.lock().unwrap()) {
        self.0.lock().unwrap().push_back(
          json!({"type":"evaluation", "id":id, "error":"The page navigated before the script ended"}),
        );
      }
    }
    let mut queue = self.0.lock().unwrap();
    // Never drop results or navigation events: callers wait for them.
    if queue.len() >= 4096 && matches!(event["type"].as_str(), Some("message" | "window-open")) {
      return;
    }
    queue.push_back(event);
    drop(queue);
    crate::wake();
  }

  fn evaluation(&self, token: &str, mut data: Value) {
    if data["token"] == token
      && data["type"] == "evaluation"
      && data["id"]
        .as_u64()
        .is_some_and(|id| self.1.lock().unwrap().remove(&id))
    {
      if let Some(object) = data.as_object_mut() {
        object.remove("token");
      }
      self.push(data);
    }
  }

  fn complete(&self, id: &Value, result: Result<Value>) {
    self.push(match result {
      Ok(value) => json!({"type":"evaluation", "id":id, "value":value}),
      Err(error) => json!({"type":"evaluation", "id":id, "error":error.to_string()}),
    });
  }

  fn capture(&self, arguments: &Value, png: Result<Vec<u8>>, scale: f64) {
    self.complete(&arguments["id"], (|| {
            let mut image = image::load_from_memory(&png?)?;
            if let Some(rect) = arguments.get("rect") {
                let x = rect["x"].as_f64().unwrap() * scale;
                let y = rect["y"].as_f64().unwrap() * scale;
                let width = rect["width"].as_f64().unwrap() * scale;
                let height = rect["height"].as_f64().unwrap() * scale;
                ensure!(x >= 0. && y >= 0. && x + width <= image.width() as f64 && y + height <= image.height() as f64, "Capture bounds exceed the browser viewport");
                ensure!(width >= 1. && height >= 1., "Capture bounds are smaller than a pixel");
                image = image.crop_imm(x as u32, y as u32, width as u32, height as u32);
            }
            let mut output = std::io::Cursor::new(Vec::new());
            image.write_to(&mut output, image::ImageFormat::Png)?;
            Ok(json!({"png":base64::engine::general_purpose::STANDARD.encode(output.into_inner()), "width":image.width(), "height":image.height()}))
        })());
  }
}

struct Session {
  context: RefCell<WebContext>,
  _temporary: Option<tempfile::TempDir>,
}

thread_local! {
    static SESSIONS: RefCell<HashMap<String, Rc<Session>>> = RefCell::default();
}

pub(super) struct Browser {
  view: WebView,
  pub(crate) window: Window,
  _session: Rc<Session>,
  pub(crate) events: Arc<Events>,
  token: String,
}

impl Browser {
  pub fn new(parent: Option<RawWindowHandle>, scale: f64, options: &Value) -> Result<Self> {
    let events = Arc::new(Events::default());
    let window = Window::new(parent, scale, options, events.clone())?;
    let partition = options["partition"].as_str().unwrap_or("");
    let application = options["application"]
      .as_str()
      .filter(|name| !name.is_empty())
      .map(str::to_owned)
      .unwrap_or(std::env::current_exe()?.to_string_lossy().into_owned());
    let session_key = json!([application, partition]).to_string();
    let session = SESSIONS.with(|sessions| -> Result<Rc<Session>> {
      let mut sessions = sessions.borrow_mut();
      if !partition.is_empty()
        && let Some(session) = sessions.get(&session_key)
      {
        return Ok(session.clone());
      }
      let temporary = if partition.starts_with("persist:") {
        None
      } else {
        Some(
          tempfile::Builder::new()
            .prefix("omapp-webview-")
            .tempdir()?,
        )
      };
      let directory = if let Some(temporary) = &temporary {
        temporary.path().to_owned()
      } else {
        #[cfg(target_os = "windows")]
        let root = std::env::var_os("LOCALAPPDATA")
          .map(std::path::PathBuf::from)
          .context("LOCALAPPDATA is unavailable")?;
        #[cfg(target_os = "linux")]
        let root = std::env::var_os("XDG_DATA_HOME")
          .map(std::path::PathBuf::from)
          .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".local/share"))
          })
          .context("User data directory is unavailable")?;
        let mut hash = String::with_capacity(64);
        for byte in Sha256::digest(session_key.as_bytes()) {
          write!(hash, "{byte:02x}")?;
        }
        root.join("omapp/webview").join(hash)
      };
      std::fs::create_dir_all(&directory)?;
      let session = Rc::new(Session {
        context: RefCell::new(WebContext::new(Some(directory))),
        _temporary: temporary,
      });
      if !partition.is_empty() {
        sessions.insert(session_key, session.clone());
      }
      Ok(session)
    })?;
    let mut random = [0; 16];
    getrandom::fill(&mut random)
      .map_err(|error| anyhow::anyhow!("Browser randomness failed: {error}"))?;
    let token = base64::engine::general_purpose::STANDARD.encode(random);
    let ipc_events = events.clone();
    let ipc_token = token.clone();
    let popup_events = events.clone();
    // A message of the page, with the URL of the page. `frame` says if it comes from the main frame, where
    // the platform knows that.
    let on_message = move |url: String, body: &str, frame: Option<bool>| {
      if body.len() > 4 * 1024 * 1024 {
        ipc_events.push(json!({"type":"message", "data":{"kind":"error", "message":"A message of the page exceeds 4 MiB and was dropped"}, "url":url, "mainFrame":frame}));
        return;
      }
      let Ok(data) = serde_json::from_str::<Value>(body) else {
        return;
      };
      if data["type"] == "evaluation" {
        ipc_events.evaluation(&ipc_token, data);
      } else if data["message"]["kind"] == "dom-ready" {
        // On Linux only the frame that the platform names counts.
        if frame.unwrap_or(cfg!(windows) && data["mainFrame"] == true) {
          ipc_events.push(json!({"type":"dom-ready"}));
        }
      } else if data["message"].is_object() {
        // The page controls the body, so the frame is only known when the platform names it.
        ipc_events
          .push(json!({"type":"message", "data":data["message"], "url":url, "mainFrame":frame}));
      }
    };
    // How the bridge sends a message. On Linux it goes through the script that knows the frame.
    #[cfg(target_os = "linux")]
    macro_rules! send {
      () => {
        ")(data=>document.dispatchEvent(new CustomEvent('omapp-frame',{detail:JSON.stringify({message:data})})))"
      };
    }
    #[cfg(windows)]
    macro_rules! send {
      () => {
        ")(data=>(window.ipc??window.webkit.messageHandlers.omapp).postMessage(JSON.stringify({message:data,mainFrame:window===window.top})))"
      };
    }
    let mut context = session.context.borrow_mut();
    let mut builder = WebViewBuilder::new_with_web_context(&mut context);
    if let Some(agent) = options["userAgent"].as_str() {
      builder = builder.with_user_agent(agent);
    }
    builder = builder
      .with_devtools(false)
      .with_initialization_script_for_main_only(
        concat!("(", include_str!("../js/bridge.js"), send!()),
        false,
      )
      .with_new_window_req_handler(move |url, _| {
        popup_events.push(json!({"type":"window-open", "url":url}));
        ::wry::NewWindowResponse::Deny
      });
    if options["javascript"] == false {
      builder = builder.with_javascript_disabled();
    }
    #[cfg(target_os = "windows")]
    let view = window.build(
      builder.with_ipc_handler(move |request| {
        on_message(request.uri().to_string(), request.body(), None)
      }),
      events.clone(),
    )?;
    #[cfg(target_os = "linux")]
    let view = window.build(builder, events.clone(), on_message)?;
    drop(context);
    Ok(Self {
      view,
      window,
      _session: session,
      events,
      token,
    })
  }

  pub fn command(&self, operation: &str, arguments: &Value) -> Result<()> {
    match operation {
      "visible" => self.window.set_visible(arguments.as_bool().unwrap())?,
      #[cfg(target_os = "windows")]
      "decide" => {}
      "loadURL" => {
        let url = arguments.as_str().unwrap();
        ensure!(
          matches!(
            url::Url::parse(url)?.scheme(),
            "http" | "https" | "file" | "about" | "data"
          ),
          "Unsupported browser URL scheme"
        );
        #[cfg(target_os = "linux")]
        self.window.own_load();
        self.view.load_url(url)?;
      }
      "evaluate" => {
        let id = arguments["id"].as_u64().context("Expected evaluation ID")?;
        ensure!(
          self.events.1.lock().unwrap().insert(id),
          "Evaluation ID is already pending"
        );
        let result = self.view.evaluate_script(&format!(r#"(()=>{{const send=result=>{{let text;try{{text=JSON.stringify({{type:'evaluation',id:{id},token:{token},...result}});if(new TextEncoder().encode(text).length>4*1024*1024)throw Error('Browser result exceeds 4 MiB')}}catch(error){{text=JSON.stringify({{type:'evaluation',id:{id},token:{token},error:String(error.message||error)}})}}(window.ipc??window.webkit.messageHandlers.omapp).postMessage(text)}};Promise.resolve().then(()=>(0,eval)({script})).then(value=>send(value===undefined?{{}}:{{value}}),error=>send({{error:String(error)}}))}})()"#, id=arguments["id"], token=json!(self.token), script=arguments["script"]));
        if result.is_err() {
          self.events.1.lock().unwrap().remove(&id);
        }
        result?;
      }
      "cookies.get" | "cookies.remove" => {
        let filter = &arguments["filter"];
        let cookies = if let Some(url) = filter["url"].as_str() {
          ensure!(
            matches!(url::Url::parse(url)?.scheme(), "http" | "https"),
            "Cookies require an HTTP URL"
          );
          self.view.cookies_for_url(url)?
        } else {
          self.view.cookies()?
        };
        let mut matches = Vec::new();
        for cookie in cookies {
          if filter["name"]
            .as_str()
            .is_some_and(|name| name != cookie.name())
            || filter["domain"].as_str().is_some_and(|domain| {
              Some(domain.trim_start_matches('.'))
                != cookie.domain().map(|d| d.trim_start_matches('.'))
            })
            || filter["path"]
              .as_str()
              .is_some_and(|path| Some(path) != cookie.path())
          {
            continue;
          }
          if operation == "cookies.remove" {
            self.view.delete_cookie(&cookie)?;
          } else {
            matches.push(json!({"name":cookie.name(),"value":cookie.value(),"domain":cookie.domain(),"path":cookie.path(),"secure":cookie.secure().unwrap_or(false),"httpOnly":cookie.http_only().unwrap_or(false),"session":cookie.expires_datetime().is_none(),"expirationDate":cookie.expires_datetime().map(|date|date.unix_timestamp())}));
          }
        }
        // WebView2 changes cookies later. A read waits for the change.
        #[cfg(target_os = "windows")]
        if operation == "cookies.remove" {
          self.view.cookies()?;
        }
        self.events.complete(
          &arguments["id"],
          Ok(if operation == "cookies.get" {
            json!(matches)
          } else {
            Value::Null
          }),
        );
      }
      "cookies.set" => {
        let details = &arguments["details"];
        let url = url::Url::parse(details["url"].as_str().unwrap())?;
        let mut cookie = wry::cookie::Cookie::new(
          details["name"].as_str().unwrap().to_owned(),
          details["value"].as_str().unwrap().to_owned(),
        );
        cookie.set_domain(
          details["domain"]
            .as_str()
            .unwrap_or(url.host_str().unwrap())
            .to_owned(),
        );
        cookie.set_path(details["path"].as_str().unwrap_or("/").to_owned());
        cookie.set_secure(details["secure"].as_bool().unwrap_or(false));
        cookie.set_http_only(details["httpOnly"].as_bool().unwrap_or(false));
        if let Some(time) = details["expirationDate"].as_f64() {
          cookie.set_expires(wry::cookie::time::OffsetDateTime::from_unix_timestamp(
            time as i64,
          )?);
        }
        self.view.set_cookie(&cookie)?;
        #[cfg(target_os = "windows")]
        self.view.cookies()?;
        self.events.complete(&arguments["id"], Ok(Value::Null));
      }
      "focus" => self.view.focus()?,
      "zoom" => self.view.zoom(arguments.as_f64().unwrap())?,
      // wry has no per-view color scheme, so guests follow the system.
      "appearance" => {}
      _ => self
        .window
        .command(&self.view, operation, arguments, &self.events)?,
    }
    Ok(())
  }

  #[cfg(any(target_os = "linux", test))]
  pub fn poll(&self) -> Vec<Value> {
    self.events.take()
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use raw_window_handle::HasWindowHandle;
  use std::time::{Duration, Instant};

  fn wait(browser: &Browser, matches: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
      #[cfg(target_os = "windows")]
      unsafe {
        use ::windows::Win32::UI::WindowsAndMessaging::*;
        let mut message = MSG::default();
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
          let _ = TranslateMessage(&message);
          DispatchMessageW(&message);
        }
      }
      #[cfg(target_os = "linux")]
      while gtk::events_pending() {
        gtk::main_iteration();
      }
      for event in browser.poll() {
        if matches(&event) {
          return event;
        }
      }
      assert!(
        Instant::now() < deadline,
        "Timed out waiting for a browser event"
      );
      std::thread::sleep(Duration::from_millis(5));
    }
  }

  #[test]
  fn big_messages_become_errors_and_big_captures_pass() {
    let events = Events::default();
    let big = "x".repeat(5 << 20);
    events.push(
      json!({"type":"message", "data":{"kind":"message", "data":big}, "url":"a", "mainFrame":null}),
    );
    events.push(json!({"type":"evaluation", "id":1, "value":{"png":big, "width":1, "height":1}}));
    events.push(json!({"type":"console", "data":big}));
    let events = events.0.lock().unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["data"]["kind"], "error");
    assert_eq!(
      events[1]["value"]["png"].as_str().map(str::len),
      Some(5 << 20)
    );
  }

  #[test]
  fn evaluation_results_require_a_pending_id_and_are_delivered_once() {
    let events = Events::default();
    events.1.lock().unwrap().insert(42);
    events.evaluation(
      "secret",
      json!({"type":"evaluation","token":"secret","id":999,"value":"forged"}),
    );
    events.evaluation(
      "secret",
      json!({"type":"evaluation","token":"wrong","id":42,"value":"forged"}),
    );
    assert!(events.0.lock().unwrap().is_empty());
    events.evaluation(
      "secret",
      json!({"type":"evaluation","token":"secret","id":42,"value":"ok"}),
    );
    events.evaluation(
      "secret",
      json!({"type":"evaluation","token":"secret","id":42,"value":"duplicate"}),
    );
    assert!(events.1.lock().unwrap().is_empty());
    let events = events.0.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["value"], "ok");
  }

  #[test]
  fn a_navigation_ends_the_evaluations_that_wait() {
    let events = Events::default();
    events.1.lock().unwrap().insert(7);
    events.push(json!({"type":"did-start-loading", "url":"about:blank"}));
    events.evaluation(
      "secret",
      json!({"type":"evaluation","token":"secret","id":7,"value":"late"}),
    );
    let events = events.0.lock().unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["id"], 7);
    assert!(events[0]["error"].is_string());
    assert_eq!(events[1]["type"], "did-start-loading");
  }

  #[test]
  #[ignore = "requires a desktop display and the installed WebKitGTK or WebView2 runtime"]
  fn system_webview() {
    // WebKitGTK can hang when the thread that uses it ends, so this thread stays until the process exits.
    let (done, result) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
      let _ = done.send(std::panic::catch_unwind(check_system_webview));
      loop {
        std::thread::park();
      }
    });
    if let Err(panic) = result.recv().unwrap() {
      std::panic::resume_unwind(panic);
    }
  }

  fn check_system_webview() {
    let parent = Window::new(None, 1., &json!({"show":true}), Arc::default()).unwrap();
    let browser =
      Browser::new(None, 1., &json!({"show":false,"partition":"browser-smoke"})).unwrap();
    browser.window.set_bounds([10., 20., 320., 240.]).unwrap();
    browser
      .window
      .attach(parent.window_handle().unwrap().as_raw(), 1.)
      .unwrap();
    browser.command("loadHTML", &json!({"html":"<!doctype html><title>System browser</title><h1 id='value'>你好</h1>","baseURL":"https://example.test/base/"})).unwrap();
    let loaded = wait(&browser, |event| event["type"] == "did-finish-load");
    assert_eq!(loaded["title"], "System browser");
    browser.command("evaluate", &json!({"id":1,"script":"Promise.resolve(document.getElementById('value').textContent + ':' + (6*7) + ':' + typeof process + ':' + document.baseURI)"})).unwrap();
    assert_eq!(
      wait(&browser, |event| event["id"] == 1)["value"],
      "你好:42:undefined:https://example.test/base/"
    );
    browser
      .command(
        "evaluate",
        &json!({"id":2,"script":"Promise.reject(new Error('expected failure'))"}),
      )
      .unwrap();
    assert_eq!(
      wait(&browser, |event| event["id"] == 2)["error"],
      "Error: expected failure"
    );
    browser
      .command(
        "evaluate",
        &json!({"id":3,"script":"'界'.repeat(2*1024*1024)"}),
      )
      .unwrap();
    assert_eq!(
      wait(&browser, |event| event["id"] == 3)["error"],
      "Browser result exceeds 4 MiB"
    );
    browser
      .command(
        "evaluate",
        &json!({"id":4,"script":"omapp.postMessage({text:'hello'})"}),
      )
      .unwrap();
    assert_eq!(
      wait(&browser, |event| event["type"] == "message"
        && event["data"]["kind"] == "message")["data"]["data"]["text"],
      "hello"
    );
    browser.command("cookies.set", &json!({"id":5,"details":{"url":"https://example.test/","name":"test","value":"shared","httpOnly":true,"secure":true}})).unwrap();
    assert!(wait(&browser, |event| event["id"] == 5)["error"].is_null());
    let shared =
      Browser::new(None, 1., &json!({"show":false,"partition":"browser-smoke"})).unwrap();
    shared
      .command(
        "cookies.get",
        &json!({"id":6,"filter":{"url":"https://example.test/"}}),
      )
      .unwrap();
    let cookies = wait(&shared, |event| event["id"] == 6);
    assert_eq!(cookies["value"][0]["value"], "shared");
    assert_eq!(cookies["value"][0]["httpOnly"], true);
    let separate = Browser::new(None, 1., &json!({"show":false})).unwrap();
    separate
      .command("cookies.get", &json!({"id":7,"filter":{}}))
      .unwrap();
    assert_eq!(
      wait(&separate, |event| event["id"] == 7)["value"],
      json!([])
    );
    browser
      .command(
        "cookies.remove",
        &json!({"id":8,"filter":{"url":"https://example.test/","name":"test"}}),
      )
      .unwrap();
    assert!(wait(&browser, |event| event["id"] == 8)["error"].is_null());
    shared
      .command("cookies.get", &json!({"id":9,"filter":{}}))
      .unwrap();
    assert_eq!(wait(&shared, |event| event["id"] == 9)["value"], json!([]));
    browser
      .command(
        "capture",
        &json!({"id":10,"rect":{"x":0,"y":0,"width":80,"height":60}}),
      )
      .unwrap();
    let capture = wait(&browser, |event| event["id"] == 10);
    assert!(capture["error"].is_null(), "{capture}");
    assert!(capture["value"]["width"].as_u64().unwrap() >= 80);
    assert!(capture["value"]["height"].as_u64().unwrap() >= 60);
    assert!(
      capture["value"]["png"]
        .as_str()
        .unwrap()
        .starts_with("iVBOR")
    );
    browser.command("clearStorage", &json!({"id":11})).unwrap();
    assert!(wait(&browser, |event| event["id"] == 11)["error"].is_null());
    browser.window.set_bounds([0., 0., 0., 0.]).unwrap();
    browser.window.set_bounds([10., 20., 320., 240.]).unwrap();
    browser
      .window
      .attach(parent.window_handle().unwrap().as_raw(), 1.)
      .unwrap();
    browser
      .command(
        "evaluate",
        &json!({"id":12,"script":"document.getElementById('value').textContent"}),
      )
      .unwrap();
    assert_eq!(wait(&browser, |event| event["id"] == 12)["value"], "你好");
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", port.local_addr().unwrap());
    drop(port);
    browser.command("loadURL", &json!(url)).unwrap();
    assert!(wait(&browser, |event| event["type"] == "did-fail-load")["error"].is_string());
  }
}
