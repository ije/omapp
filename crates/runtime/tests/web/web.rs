use omapp_runtime::{
  engine::LightJs, engine::Role, host::Host, host::context::JsContext, render::Page,
};
use std::{
  cell::RefCell,
  rc::Rc,
  time::{Duration, Instant},
};

#[test]
fn web_apis_in_every_context() {
  let api = LightJs::load().unwrap();
  for role in [Role::Main, Role::Preload(1), Role::Renderer(1)] {
    let host = Rc::new(RefCell::new(Host::default()));
    host.borrow().store.borrow_mut().pages.insert(
      1,
      Page {
        doc: omapp_runtime::dom::Document::parse("<html><body></body></html>"),
        dirty: false,
        ..Default::default()
      },
    );
    // A preload shares the window events of its page.
    let _page = matches!(role, Role::Preload(_))
      .then(|| JsContext::new(api.clone(), host.clone(), Role::Renderer(1)).unwrap());
    let engine = JsContext::new(api.clone(), host, role).unwrap();
    for script in [
      include_str!("web.js"),
      include_str!("web_standards.js"),
      include_str!("wasm.js"),
    ] {
      engine.eval(script, "web-tests").unwrap();
      let deadline = Instant::now() + Duration::from_secs(60);
      loop {
        engine.tick().unwrap();
        let result = engine.eval("testResult", "test-result").unwrap();
        if result != "pending" {
          assert_eq!(result, "ok", "{role:?}: {result}");
          break;
        }
        assert!(
          Instant::now() < deadline,
          "{role:?}: async test did not settle: {}",
          engine.eval("testStep", "test-step").unwrap()
        );
        std::thread::sleep(Duration::from_millis(1));
      }
    }
  }
}

#[test]
fn fetch_reads_app_files_off_the_page_thread() {
  let folder = std::env::temp_dir().join(format!("omapp-fetch-assets-{}", std::process::id()));
  std::fs::create_dir_all(&folder).unwrap();
  std::fs::write(folder.join("data.wasm"), b"\0asm").unwrap();
  std::fs::write(folder.join("empty.txt"), b"").unwrap();
  std::fs::write(folder.join("big.bin"), vec![7; 1 << 20]).unwrap();
  let assets = [
    ("data.wasm", "data.wasm"),
    ("empty.txt", "empty.txt"),
    ("gone.png", "gone.png"),
    ("big.bin", "big.bin"),
  ]
  .map(|(name, file)| (name.to_owned(), folder.join(file)));
  let host = Rc::new(RefCell::new(Host::default()));
  host.borrow_mut().app = Rc::new(omapp_runtime::bundle::AppInfo {
    assets: std::sync::Arc::new(assets.into_iter().collect()),
    ..Default::default()
  });
  host.borrow().store.borrow_mut().pages.insert(
    1,
    Page {
      doc: omapp_runtime::dom::Document::parse("<body></body>"),
      ..Default::default()
    },
  );
  let engine = JsContext::new(LightJs::load().unwrap(), host, Role::Renderer(1)).unwrap();
  engine
    .eval(
      r#"globalThis.testResult = 'pending';
      (async () => {
        const response = await fetch('app:///data.wasm'), bytes = new Uint8Array(await response.arrayBuffer());
        if (response.headers.get('content-type') !== 'application/wasm' || bytes.join() !== '0,97,115,109' || response.url !== 'app:///data.wasm') throw Error('file');
        if (await (await fetch('app:///empty.txt')).text() !== '') throw Error('empty file');
        if ((await fetch('app:///data.wasm?v=1')).headers.get('content-type') !== 'application/wasm' || (await fetch('app:///empty.txt')).headers.get('content-type') !== 'text/plain') throw Error('type');
        if ((await (await fetch('data.wasm')).arrayBuffer()).byteLength !== 4 || new Request('/a/../empty.txt').url !== 'app://app/empty.txt') throw Error('relative fetch');
        const xhr = new XMLHttpRequest(); xhr.responseType = 'arraybuffer'; xhr.open('GET', '/data.wasm');
        await new Promise((resolve, reject) => { xhr.onload = resolve; xhr.onerror = () => reject(Error('relative XHR')); xhr.send(); });
        if (xhr.response.byteLength !== 4) throw Error('relative XHR');
        try { navigator.sendBeacon('/beacon'); throw Error('relative beacon'); } catch (error) { if (error.message !== 'Beacon requires HTTP or HTTPS') throw error; }
        if ((await fetch('app:///data.wasm', { method: 'HEAD' })).body !== null) throw Error('HEAD');
        for (const url of ['app:///gone.png', 'app:///unknown.js']) if (!await fetch(url).then(() => false, error => error instanceof TypeError)) throw Error(url);
        let later = false; setTimeout(() => { later = true; });
        await fetch('app:///data.wasm');
        if (later) throw Error('a small file resolves in its task');
        const big = await (await fetch('app:///big.bin')).arrayBuffer();
        if (big.byteLength !== 1 << 20 || new Uint8Array(big)[12345] !== 7) throw Error('a big file');
        const order = [];
        await Promise.all(['big.bin', 'data.wasm', 'big.bin', 'empty.txt'].map((name, at) => fetch('app:///' + name).then(() => order.push(at))));
        if (order.join() !== '0,1,2,3') throw Error('order ' + order);
        const controller = new AbortController(), aborted = fetch('app:///big.bin', { signal: controller.signal }); controller.abort();
        if (!await aborted.then(() => false, error => error.name === 'AbortError')) throw Error('abort');
        if (await (await fetch('app:///empty.txt')).text() !== '') throw Error('a read after an abort');
      })().then(() => { testResult = 'ok'; }, error => { testResult = String(error); });"#,
      "test",
    )
    .unwrap();
  let deadline = Instant::now() + Duration::from_secs(30);
  let result = loop {
    engine.tick().unwrap();
    let result = engine.eval("testResult", "test").unwrap();
    if result != "pending" || Instant::now() > deadline {
      break result;
    }
    std::thread::sleep(Duration::from_millis(1));
  };
  let _ = std::fs::remove_dir_all(&folder);
  assert_eq!(result, "ok");
}

#[test]
fn page_uploads_files_with_their_size_and_xhr_and_sockets_follow_the_standard() {
  omapp_runtime::host::context::expose_hooks();
  let api = LightJs::load().unwrap();
  let host = Rc::new(RefCell::new(Host::default()));
  host.borrow().store.borrow_mut().pages.insert(
    1,
    Page {
      doc: omapp_runtime::dom::Document::parse("<body></body>"),
      dirty: false,
      ..Default::default()
    },
  );
  let dir = tempfile::tempdir().unwrap();
  let notes = dir.path().join("notes.txt");
  std::fs::write(&notes, "hello").unwrap();
  host
    .borrow_mut()
    .dropped
    .insert(1, vec![notes.to_string_lossy().into_owned()]);
  let main = JsContext::new(api.clone(), host.clone(), Role::Main).unwrap();
  let port = main
    .eval(
      "String(__omapp.serve({ hostname: '127.0.0.1', port: 0, fetch: async request => {
        const path = new URL(request.url).pathname;
        if (path === '/json') return new Response('{\"answer\":42}');
        if (path === '/stream') return new Response(new ReadableStream({ async start(controller) { controller.enqueue(new TextEncoder().encode('one')); await new Promise(resolve => setTimeout(resolve, 100)); controller.enqueue(new TextEncoder().encode('two')); controller.close(); } }));
        return new Response([request.headers.get('content-length'), request.headers.get('transfer-encoding'), await request.text()].join());
      } }).port)",
      "test",
    )
    .unwrap();
  let page = JsContext::new(api, host, Role::Renderer(1)).unwrap();
  page
    .eval(
      &format!(
        "globalThis.result = 'pending';
        const base = 'http://127.0.0.1:{port}', check = (ok, text) => {{ if (!ok) throw Error(text); }};
        const done = xhr => new Promise((resolve, reject) => {{ xhr.onload = resolve; xhr.onerror = reject; xhr.send(); }});
        const run = async file => {{
          const send = body => fetch(base, {{ method: 'POST', body }}).then(response => response.text());
          check((await send(file)) === '5,,hello', 'file upload');
          check((await send(new Blob(['<', file, '>']))) === '7,,<hello>', 'blob upload');
          const xhr = new XMLHttpRequest(); xhr.open('GET', base + '/json'); xhr.abort();
          check(xhr.readyState === 1, 'abort keeps an open request open');
          xhr.responseType = 'json'; await done(xhr);
          check(xhr.response.answer === 42 && xhr.response === xhr.response, 'the JSON response is parsed once');
          xhr.abort(); check(xhr.readyState === 0 && xhr.response === null, 'abort of a done request');
          const text = new XMLHttpRequest(), seen = []; text.open('GET', base + '/stream'); text.onprogress = () => seen.push(text.responseText);
          await done(text);
          check(text.responseText === 'onetwo' && seen[0] === 'one' && seen.at(-1) === 'onetwo', 'XHR text in parts: ' + seen);
          const socket = new WebSocket(base.replace('http', 'ws')), events = [];
          socket.onerror = () => events.push('error'); socket.onclose = event => events.push(`close:${{event.code}}:${{event.wasClean}}`);
          socket.close(); check(socket.readyState === 2 && !events.length, 'close while connecting');
          await new Promise(resolve => setTimeout(resolve, 10));
          check(socket.readyState === 3 && events.join() === 'error,close:1006:false', 'a failed connection: ' + events);
        }};
        document.addEventListener('dragover', event => event.preventDefault());
        document.addEventListener('drop', event => run(event.dataTransfer.files[0]).then(() => {{ result = 'ok'; }}, error => {{ result = String(error); }}));
        __omappDrag('enter', 0, 0, ['notes.txt']);
        __omappDrop([{{ name: 'notes.txt', file: 0, size: 5, lastModified: 7 }}], 0, 0);"
      ),
      "test",
    )
    .unwrap();
  let deadline = Instant::now() + Duration::from_secs(30);
  let result = loop {
    main.tick().unwrap();
    page.tick().unwrap();
    let result = page.eval("result", "test").unwrap();
    if result != "pending" || Instant::now() > deadline {
      break result;
    }
    std::thread::sleep(Duration::from_millis(1));
  };
  assert_eq!(result, "ok");
}

#[test]
fn fetch_streams_redirects_and_abort() {
  use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::{
      Arc, Mutex,
      atomic::{AtomicBool, Ordering},
    },
  };
  let listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let address = listener.local_addr().unwrap();
  listener.set_nonblocking(true).unwrap();
  let stopped = Arc::new(AtomicBool::new(false));
  let shutdown = stopped.clone();
  let beacons = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
  let server = std::thread::spawn(move || {
    while !shutdown.load(Ordering::Relaxed) {
      let (mut socket, _) = match listener.accept() {
        Ok(connection) => connection,
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
          std::thread::sleep(Duration::from_millis(1));
          continue;
        }
        Err(error) => panic!("{error}"),
      };
      let beacons = beacons.clone();
      std::thread::spawn(move || {
        socket.set_nonblocking(false).unwrap();
        socket
          .set_read_timeout(Some(Duration::from_secs(5)))
          .unwrap();
        let mut request = Vec::new();
        let end = loop {
          let mut byte = [0];
          if socket.read_exact(&mut byte).is_err() {
            return;
          }
          request.push(byte[0]);
          if request.ends_with(b"\r\n\r\n") {
            break request.len();
          }
        };
        let header = String::from_utf8_lossy(&request).to_string();
        let length = header
          .lines()
          .find_map(|line| {
            line
              .to_lowercase()
              .strip_prefix("content-length: ")
              .and_then(|n| n.parse::<usize>().ok())
          })
          .unwrap_or(0);
        request.resize(end + length, 0);
        if socket.read_exact(&mut request[end..]).is_err() {
          return;
        }
        if header.to_lowercase().contains("transfer-encoding: chunked") {
          loop {
            let mut line = Vec::new();
            while !line.ends_with(b"\r\n") {
              let mut byte = [0];
              if socket.read_exact(&mut byte).is_err() {
                return;
              }
              line.push(byte[0]);
            }
            let count = usize::from_str_radix(String::from_utf8_lossy(&line).trim(), 16).unwrap();
            if count == 0 {
              if socket.read_exact(&mut [0; 2]).is_err() {
                return;
              }
              break;
            }
            let offset = request.len();
            request.resize(offset + count, 0);
            if socket.read_exact(&mut request[offset..]).is_err() {
              return;
            }
            if socket.read_exact(&mut [0; 2]).is_err() {
              return;
            }
            if header.split_whitespace().nth(1) == Some("/early") {
              let _ = socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
              return;
            }
          }
        }
        let path = header.split_whitespace().nth(1).unwrap();
        match path {
          "/redirect" => {
            let _ = socket.write_all(b"HTTP/1.1 302 Found\r\nLocation: /json\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
          }
          "/post-redirect" => {
            let _ = socket.write_all(b"HTTP/1.1 303 See Other\r\nLocation: /method\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
          }
          "/stream" | "/abort" => {
            if socket.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n3\r\none\r\n").is_err() { return; }
            std::thread::sleep(Duration::from_millis(150));
            let _ = socket.write_all(b"3\r\ntwo\r\n0\r\n\r\n");
          }
          "/slow" => {
            std::thread::sleep(Duration::from_millis(200));
            let _ = socket
              .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
          }
          "/empty" => {
            let _ = socket.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
          }
          _ => {
            let body = if path == "/beacon" {
              beacons
                .lock()
                .unwrap()
                .push(serde_json::json!({ "header": header, "body": request[end..] }));
              Vec::new()
            } else if path == "/beacons" {
              serde_json::to_vec(&*beacons.lock().unwrap()).unwrap()
            } else if matches!(path, "/echo" | "/wasm") {
              request[end..].to_vec()
            } else if path == "/method" {
              header
                .split_whitespace()
                .next()
                .unwrap()
                .as_bytes()
                .to_vec()
            } else {
              br#"{"answer":42}"#.to_vec()
            };
            let status = if path == "/missing" {
              "404 Not Found"
            } else {
              "200 OK"
            };
            let content_type = if path == "/wasm" {
              "application/wasm"
            } else {
              "application/json"
            };
            let _ = write!(
              socket,
              "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
              body.len()
            );
            if !header.starts_with("HEAD ") {
              let _ = socket.write_all(&body);
            }
          }
        }
      });
    }
  });
  let engine = JsContext::new(
    LightJs::load().unwrap(),
    Rc::new(RefCell::new(Host::default())),
    Role::Main,
  )
  .unwrap();
  engine
    .eval(
      &format!("globalThis.base = 'http://{address}';"),
      "test-url",
    )
    .unwrap();
  engine
    .eval(include_str!("fetch.js"), "fetch-tests")
    .unwrap();
  let deadline = Instant::now() + Duration::from_secs(60);
  let result = loop {
    engine.tick().unwrap();
    let result = engine.eval("testResult", "test-result").unwrap();
    if result != "pending" {
      break result;
    }
    if Instant::now() > deadline {
      break format!("timeout: {}", engine.eval("testStep", "test-step").unwrap());
    }
    std::thread::sleep(Duration::from_millis(1));
  };
  stopped.store(true, Ordering::Relaxed);
  server.join().unwrap();
  assert_eq!(result, "ok");
}

#[test]
#[ignore = "Manual stream throughput measurement"]
fn stream_throughput() {
  let engine = JsContext::new(
    LightJs::load().unwrap(),
    Rc::new(RefCell::new(Host::default())),
    Role::Main,
  )
  .unwrap();
  engine.eval(r#"
        globalThis.benchmark = 'pending';
        (async () => {
            const results = {};
            for (const [name, count, chunk] of [['values', 100000, 1], ['bytes', 4096, new Uint8Array(65536)]]) {
                let sent = 0, received = 0;
                const start = Date.now();
                await new ReadableStream({ pull(c) { if (sent++ < count) c.enqueue(chunk); else c.close(); } })
                    .pipeTo(new WritableStream({ write() { received++; } }));
                if (received !== count) throw Error('Lost chunks');
                results[name] = { chunks: received, milliseconds: Date.now() - start };
            }
            benchmark = JSON.stringify(results);
        })().catch(error => { benchmark = String(error); });
    "#, "stream-benchmark").unwrap();
  let deadline = Instant::now() + Duration::from_secs(30);
  loop {
    engine.tick().unwrap();
    let result = engine.eval("benchmark", "benchmark-result").unwrap();
    if result != "pending" {
      assert!(result.starts_with('{'), "{result}");
      println!("{result}");
      break;
    }
    assert!(Instant::now() < deadline, "Benchmark did not settle");
  }
}

#[test]
fn runtime_imports_follow_features() {
  use std::{
    io::{Read, Write},
    net::TcpListener,
  };
  let listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let port = listener.local_addr().unwrap().port();
  std::thread::spawn(move || {
    for mut socket in listener.incoming().flatten() {
      let (mut request, mut byte) = (Vec::new(), [0]);
      while !request.ends_with(b"\r\n\r\n") && socket.read_exact(&mut byte).is_ok() {
        request.push(byte[0]);
      }
      let body = if request.starts_with(b"GET /a.js") {
        "import b from './b.js';export default b+1"
      } else {
        "export default 41"
      };
      let _ = write!(
        socket,
        "HTTP/1.1 200 OK\r\ncontent-type: text/javascript\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
      );
    }
  });
  let api = LightJs::load().unwrap();
  let run = |features: omapp_runtime::bundle::Features, role: Role, code: &str| {
    let host = Rc::new(RefCell::new(Host::default()));
    host.borrow_mut().update_app(|app| app.features = features);
    host.borrow().store.borrow_mut().pages.insert(
      1,
      Page {
        doc: omapp_runtime::dom::Document::parse("<html><body></body></html>"),
        dirty: false,
        ..Default::default()
      },
    );
    let engine = JsContext::new(api.clone(), host, role).unwrap();
    engine
            .eval(
                &format!("globalThis.result='pending';Promise.resolve().then(()=>{code}).then(v=>result=String(v),e=>result=e.message)"),
                "test",
            )
            .unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
      engine.tick().unwrap();
      let result = engine.eval("result", "test").unwrap();
      if result != "pending" {
        return result;
      }
      assert!(Instant::now() < deadline, "{code} did not settle");
      std::thread::sleep(Duration::from_millis(1));
    }
  };
  let defaults = omapp_runtime::bundle::Features::NONE;
  let data = "import('data:text/javascript,export default 6*7').then(m=>m.default)";
  let http = format!("import('http://127.0.0.1:{port}/a.js').then(m=>m.default)");
  let strings = "[eval('1'), new Function('return 2')()].join()";
  assert_eq!(
    run(
      omapp_runtime::bundle::Features::default(),
      Role::Renderer(1),
      strings
    ),
    "1,2"
  );
  assert!(run(defaults, Role::Renderer(1), strings).contains("disabled in pages"));
  assert_eq!(
    run(
      omapp_runtime::bundle::Features::default(),
      Role::Renderer(1),
      data
    ),
    "42"
  );
  assert!(run(defaults, Role::Renderer(1), data).contains("jsExecute"));
  assert_eq!(
    run(
      omapp_runtime::bundle::Features::default(),
      Role::Main,
      &http
    ),
    "42"
  );
  assert!(run(defaults, Role::Main, &http).contains("httpImport"));
  // Main loads files from disk only with `jsExecute`.
  let file = "import('file:///x.js')";
  let missing = run(omapp_runtime::bundle::Features::default(), Role::Main, file);
  assert!(missing.contains("Cannot find module"), "{missing}");
  assert!(run(defaults, Role::Main, file).contains("Cannot import"));
}

#[test]
fn storage_events_and_broadcast_channels_reach_other_windows() {
  if std::env::var_os("OMAPP_STORAGE_TEST_CHILD").is_none() {
    let root = std::env::temp_dir().join(format!("omapp-storage-events-{}", std::process::id()));
    let output = std::process::Command::new(std::env::current_exe().unwrap())
      .args([
        "--exact",
        "storage_events_and_broadcast_channels_reach_other_windows",
        "--nocapture",
      ])
      .env("OMAPP_STORAGE_TEST_CHILD", "1")
      .env("OMAPP_DATA_DIR", &root)
      .output()
      .unwrap();
    let _ = std::fs::remove_dir_all(root);
    assert!(
      output.status.success(),
      "{}\n{}",
      String::from_utf8_lossy(&output.stdout),
      String::from_utf8_lossy(&output.stderr)
    );
    return;
  }
  let api = LightJs::load().unwrap();
  let page = |id| {
    let host = Rc::new(RefCell::new(Host::default()));
    host.borrow().store.borrow_mut().pages.insert(
      id,
      Page {
        doc: omapp_runtime::dom::Document::parse("<html><body></body></html>"),
        dirty: false,
        ..Default::default()
      },
    );
    JsContext::new(api.clone(), host, Role::Renderer(id)).unwrap()
  };
  let (first, second, quiet) = (page(1), page(2), page(3));
  let main = JsContext::new(api.clone(), Rc::default(), Role::Main).unwrap();
  second
    .eval(
      "globalThis.seen=[];globalThis.messages=[];onstorage=event=>seen.push([event.key,event.oldValue,event.newValue,event.url,event.storageArea===localStorage,event instanceof StorageEvent].join());\
       new BroadcastChannel('sync').onmessage=event=>messages.push(event.data.n);\
       globalThis.order=[];globalThis.ordered=()=>{order.push('e');queueMicrotask(()=>order.push('m'));};addEventListener('storage',ordered);",
      "listen",
    )
    .unwrap();
  quiet
    .eval("globalThis.messages=[];new BroadcastChannel('other').onmessage=event=>messages.push(event.data);", "quiet")
    .unwrap();
  first
    .eval(
      "globalThis.own=[];addEventListener('storage',event=>own.push(event.key));\
       localStorage.setItem('k','1');localStorage.setItem('k','1');localStorage.k='2';localStorage.removeItem('k');localStorage.removeItem('k');\
       localStorage.clear();localStorage.setItem('x','y');localStorage.clear();sessionStorage.setItem('s','1');\
       const channel=new BroadcastChannel('sync');channel.postMessage({n:1});",
      "write",
    )
    .unwrap();
  main
    .eval(
      "localStorage.setItem('m','1');new BroadcastChannel('sync').postMessage({n:2});",
      "main",
    )
    .unwrap();
  for _ in 0..20 {
    for engine in [&first, &second, &quiet, &main] {
      engine.tick().unwrap();
    }
    std::thread::sleep(Duration::from_millis(1));
  }
  assert_eq!(
    second.eval("seen.join('|')", "seen").unwrap(),
    "k,,1,app://app/,true,true|k,1,2,app://app/,true,true|k,2,,app://app/,true,true|x,,y,app://app/,true,true|,,,app://app/,true,true|m,,1,app://app/,true,true"
  );
  // Each event is a callback of its own, with a microtask checkpoint after it.
  assert_eq!(
    second.eval("order.join('')", "order").unwrap(),
    "em".repeat(6)
  );
  assert_eq!(second.eval("messages.join()", "messages").unwrap(), "1");
  assert_eq!(first.eval("own.join()", "own").unwrap(), "m");
  assert_eq!(quiet.eval("messages.length", "quiet").unwrap(), "0");
  // A window that removed its last listener gets nothing, also when it listens again later.
  second
    .eval("onstorage = null; removeEventListener('storage', ordered); seen.length = 0; const stop = new AbortController(); addEventListener('storage', () => seen.push('signal'), { signal: stop.signal }); stop.abort(); ''", "unlisten")
    .unwrap();
  first
    .eval("localStorage.setItem('gone', '1'); ''", "write")
    .unwrap();
  second
    .eval(
      "addEventListener('storage', event => seen.push(event.key), { once: true }); ''",
      "listen",
    )
    .unwrap();
  first
    .eval("localStorage.setItem('back', '1'); ''", "write")
    .unwrap();
  for _ in 0..5 {
    second.tick().unwrap();
  }
  first
    .eval("localStorage.setItem('after', '1'); ''", "write")
    .unwrap();
  for _ in 0..5 {
    second.tick().unwrap();
  }
  assert_eq!(second.eval("seen.join()", "seen").unwrap(), "back");
  for engine in [&main, &second] {
    assert_eq!(
      engine
        .eval("Object.getOwnPropertyNames(globalThis).filter(name => /storage/i.test(name) && name.startsWith('__')).join()", "globals")
        .unwrap(),
      ""
    );
  }
}

#[test]
fn page_event_sources_follow_the_private_network_rule() {
  let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
  let host = Rc::new(RefCell::new(Host::default()));
  host.borrow().store.borrow_mut().pages.insert(
    1,
    Page {
      doc: omapp_runtime::dom::Document::parse("<html><body></body></html>"),
      dirty: false,
      ..Default::default()
    },
  );
  let engine = JsContext::new(LightJs::load().unwrap(), host, Role::Renderer(1)).unwrap();
  engine
    .eval(
      &format!(
        "globalThis.state='pending';const source=new EventSource('http://{}/');source.onerror=()=>setTimeout(()=>state=String(source.readyState),100);",
        listener.local_addr().unwrap()
      ),
      "source",
    )
    .unwrap();
  let deadline = Instant::now() + Duration::from_secs(10);
  while engine.eval("state", "state").unwrap() == "pending" && Instant::now() < deadline {
    engine.tick().unwrap();
    std::thread::sleep(Duration::from_millis(1));
  }
  assert_eq!(engine.eval("state", "state").unwrap(), "2");
}

#[test]
fn page_requests_send_the_user_agent_and_upload_progress() {
  let main = JsContext::new(
    LightJs::load().unwrap(),
    Rc::new(RefCell::new(Host::default())),
    Role::Main,
  )
  .unwrap();
  let port = main
    .eval(
      "__omapp.serve({ hostname: '127.0.0.1', port: 0, fetch: async request => new Response(request.method === 'POST' ? String((await request.bytes()).length) : request.headers.get('user-agent')) }).port",
      "server",
    )
    .unwrap();
  let host = Rc::new(RefCell::new(Host::default()));
  host.borrow().store.borrow_mut().pages.insert(
    1,
    Page {
      doc: omapp_runtime::dom::Document::parse("<body></body>"),
      ..Default::default()
    },
  );
  let page = JsContext::new(LightJs::load().unwrap(), host, Role::Renderer(1)).unwrap();
  page
    .eval(
      &format!(
        "globalThis.testResult = 'pending'; const url = 'http://127.0.0.1:{port}/';
        Promise.all([fetch(url).then(response => response.text()), fetch(url, {{ headers: {{ 'user-agent': 'Own/1' }} }}).then(response => response.text())])
          .then(([agent, own]) => {{
            if (agent !== navigator.userAgent || own !== 'Own/1') throw Error(agent + ' ' + own);
            const xhr = new XMLHttpRequest(), progress = [];
            xhr.upload.onprogress = event => progress.push(event.loaded);
            xhr.open('POST', url);
            xhr.send(new Uint8Array(1 << 22));
            return new Promise((resolve, reject) => {{ xhr.onload = resolve; xhr.onerror = reject; }}).then(() => {{
              if (xhr.responseText !== String(1 << 22) || progress.length < 2 || !(progress[0] > 0 && progress[0] < 1 << 22) || progress.at(-1) !== 1 << 22) throw Error('XHR upload progress ' + progress);
            }});
          }}).then(() => {{ testResult = 'ok'; }}, error => {{ testResult = String(error); }});"
      ),
      "test",
    )
    .unwrap();
  let deadline = Instant::now() + Duration::from_secs(30);
  let result = loop {
    main.tick().unwrap();
    page.tick().unwrap();
    let result = page.eval("testResult", "test").unwrap();
    if result != "pending" || Instant::now() > deadline {
      break result;
    }
    std::thread::sleep(Duration::from_millis(1));
  };
  assert_eq!(result, "ok");
}

#[test]
fn fetch_and_websockets_go_through_the_proxy_of_the_environment() {
  use std::io::{BufRead, BufReader, Write};
  let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
  let address = listener.local_addr().unwrap();
  let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
  let heads = seen.clone();
  std::thread::spawn(move || {
    for socket in listener.incoming().flatten() {
      let mut reader = BufReader::new(socket.try_clone().unwrap());
      let mut head = String::new();
      while reader.read_line(&mut head).is_ok_and(|read| read > 2) {}
      heads.lock().unwrap().push(head.clone());
      let mut socket = socket;
      let _ = if head.starts_with("GET http://") {
        socket
          .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\nConnection: close\r\n\r\nvia proxy")
      } else {
        socket.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
      };
    }
  });
  // SAFETY: the other tests of this binary reach only loopback hosts, which never use a proxy.
  unsafe {
    std::env::set_var("HTTP_PROXY", format!("http://user:pa%20ss@{address}"));
    std::env::set_var("HTTPS_PROXY", format!("http://{address}"));
    std::env::set_var("NO_PROXY", "skipped.invalid");
  }
  let engine = JsContext::new(
    LightJs::load().unwrap(),
    Rc::new(RefCell::new(Host::default())),
    Role::Main,
  )
  .unwrap();
  engine
    .eval(
      r#"globalThis.testResult = 'pending';
      (async () => {
        const text = await (await fetch('http://proxied.invalid/path?q=1')).text();
        if (text !== 'via proxy') throw Error('HTTP through the proxy: ' + text);
        if (await fetch('https://proxied.invalid/').then(() => true, () => false)) throw Error('a refused tunnel');
        if (await fetch('http://skipped.invalid/').then(() => true, () => false)) throw Error('NO_PROXY');
        await new Promise(resolve => { const socket = new WebSocket('ws://proxied.invalid:81/'); socket.onclose = resolve; });
      })().then(() => { testResult = 'ok'; }, error => { testResult = String(error); });"#,
      "test",
    )
    .unwrap();
  let deadline = Instant::now() + Duration::from_secs(30);
  let result = loop {
    engine.tick().unwrap();
    let result = engine.eval("testResult", "test").unwrap();
    if result != "pending" || Instant::now() > deadline {
      break result;
    }
    std::thread::sleep(Duration::from_millis(1));
  };
  unsafe {
    for name in ["HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY"] {
      std::env::remove_var(name);
    }
  }
  assert_eq!(result, "ok");
  let heads = seen.lock().unwrap().join("|");
  assert!(
    heads.contains("GET http://proxied.invalid/path?q=1 HTTP/1.1"),
    "{heads}"
  );
  assert!(
    heads.contains("proxy-authorization: Basic dXNlcjpwYSBzcw=="),
    "{heads}"
  );
  assert!(
    heads.contains("CONNECT proxied.invalid:443 HTTP/1.1"),
    "{heads}"
  );
  assert!(
    heads.contains("CONNECT proxied.invalid:81 HTTP/1.1"),
    "{heads}"
  );
  assert!(!heads.contains("skipped"), "{heads}");
}

// Runs a script of main against a server that gives one raw reply to each connection. Gives the result and the heads
// of the requests as Latin-1.
fn raw_replies(replies: &'static [&'static [u8]], script: &str) -> (String, Vec<String>) {
  use std::io::{Read, Write};
  let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
  let address = listener.local_addr().unwrap();
  let (sender, heads) = std::sync::mpsc::channel();
  std::thread::spawn(move || {
    for reply in replies {
      let (mut socket, _) = listener.accept().unwrap();
      let mut head = Vec::new();
      while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        socket.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
      }
      let _ = sender.send(head.into_iter().map(char::from).collect());
      socket.write_all(reply).unwrap();
    }
  });
  let engine = JsContext::new(LightJs::load().unwrap(), Rc::default(), Role::Main).unwrap();
  engine
    .eval(
      &format!(
        "globalThis.testResult = 'pending'; const base = 'http://{address}';
        (async () => {{ {script} }})().then(value => testResult = String(value), error => testResult = String(error));"
      ),
      "test",
    )
    .unwrap();
  let deadline = Instant::now() + Duration::from_secs(10);
  loop {
    engine.tick().unwrap();
    let result = engine.eval("testResult", "test").unwrap();
    if result != "pending" || Instant::now() > deadline {
      return (result, heads.try_iter().collect());
    }
    std::thread::sleep(Duration::from_millis(1));
  }
}

#[test]
fn fetch_sends_latin1_header_values() {
  let (result, heads) = raw_replies(
    &[b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"],
    "return (await fetch(base, { headers: { 'x-name': 'caf\\xe9' } })).text();",
  );
  assert_eq!(result, "ok");
  assert!(heads[0].contains("x-name: caf\u{e9}\r\n"), "{heads:?}");
}

#[test]
fn fetch_escapes_the_raw_bytes_of_a_location() {
  let (result, _) = raw_replies(
    &[
      b"HTTP/1.1 302 Found\r\nLocation: /caf\xc3\xa9?\xe9\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
      b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    ],
    "return (await fetch(base)).url.slice(base.length);",
  );
  assert_eq!(result, "/caf%C3%A9?%E9");
}

#[test]
fn fetch_gives_the_reason_phrase_of_the_server() {
  let (result, _) = raw_replies(
    &[
      b"HTTP/1.1 200 Fine\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
      b"HTTP/1.1 299 Own\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
      b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    ],
    "const texts = []; for (let i = 0; i < 3; i++) texts.push((await fetch(base)).statusText); return texts;",
  );
  assert_eq!(result, "Fine,Own,OK");
}
