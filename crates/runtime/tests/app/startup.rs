use std::{
  fs,
  io::Write,
  process::{Command, Stdio},
};

#[test]
fn runs_a_streamed_bundle_with_project_assets_and_metadata() {
  let directory = tempfile::tempdir().unwrap();
  fs::create_dir(directory.path().join("public")).unwrap();
  fs::write(directory.path().join("public/asset.txt"), "project asset").unwrap();
  let code = r#"
        const {app, BrowserWindow, fs} = globalThis.__omapp;
        if (app.isPackaged || app.getVersion() !== '1.2.3') throw Error('metadata');
        if (fs.readFileSync('public/asset.txt', 'utf8') !== 'project asset') throw Error('asset');
        app.whenReady().then(() => new BrowserWindow().loadFile('app:///page.html'));
    "#;
  let definition = serde_json::json!({
      "id":0,"code":code,"imports":[],"exports":[],"stars":[],"commonjs":false
  });
  let bundle = omapp_runtime::bundle::Bundle {
        files: bbtree::unsync::BBTreeMap::from([
            ("app.js".into(), format!("$omappDefine({definition});")),
            ("package.json".into(), r#"{"name":"MemoryApp","version":"1.2.3"}"#.into()),
            ("page.html".into(), "<h1>In memory</h1><script type='preload'>if(__omapp.fs.readFileSync('public/asset.txt','utf8')!=='project asset')throw Error('preload');</script><script type='module'>if(document.querySelector('h1').textContent!=='In memory')throw Error('renderer');</script>".into()),
        ]),
        ..Default::default()
    };
  let mut child = Command::new(env!("CARGO_BIN_EXE_omapp-runtime"))
    .args(["--bundle-fd=0", "--check"])
    .current_dir(directory.path())
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
  serde_json::to_writer(child.stdin.take().unwrap(), &bundle).unwrap();
  let output = child.wait_with_output().unwrap();
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert!(String::from_utf8_lossy(&output.stdout).contains("checked 1 window(s)"));
  assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
}

#[test]
fn rejects_invalid_streamed_bundles_and_conflicting_arguments() {
  for (input, error) in [
    ("{", "Cannot read the app bundle"),
    (r#"{"files":[],"pages":[]}"#, "Missing app.js"),
    (
      r#"{"files":[["app.js",""],["app.js",""]],"pages":[]}"#,
      "Duplicate bundle key",
    ),
  ] {
    let mut child = Command::new(env!("CARGO_BIN_EXE_omapp-runtime"))
      .args(["--bundle-fd=0", "--check"])
      .stdin(Stdio::piped())
      .stderr(Stdio::piped())
      .spawn()
      .unwrap();
    child
      .stdin
      .take()
      .unwrap()
      .write_all(input.as_bytes())
      .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(!output.status.success());
    assert!(
      String::from_utf8_lossy(&output.stderr).contains(error),
      "{}",
      String::from_utf8_lossy(&output.stderr)
    );
  }
  let output = Command::new(env!("CARGO_BIN_EXE_omapp-runtime"))
    .args([".", "--bundle-fd=0", "--check"])
    .stdin(Stdio::null())
    .output()
    .unwrap();
  assert!(!output.status.success());
  assert!(
    String::from_utf8_lossy(&output.stderr).contains("Cannot use a directory with --bundle-fd")
  );
}

#[test]
#[ignore = "release performance measurement"]
fn engine_launch() {
  use omapp_runtime::{engine::LightJs, engine::Role, host::context::JsContext};
  let api = LightJs::load().unwrap();
  let host: std::rc::Rc<std::cell::RefCell<omapp_runtime::host::Host>> = std::rc::Rc::default();
  let mut times = Vec::new();
  for id in 1..=9 {
    host.borrow().store.borrow_mut().pages.insert(
      id,
      omapp_runtime::render::Page {
        doc: omapp_runtime::dom::Document::parse("<body></body>"),
        dirty: false,
        ..Default::default()
      },
    );
    let start = std::time::Instant::now();
    let preload =
      JsContext::new(api.clone(), std::rc::Rc::clone(&host), Role::Preload(id)).unwrap();
    let page = JsContext::new(api.clone(), std::rc::Rc::clone(&host), Role::Renderer(id)).unwrap();
    times.push(start.elapsed().as_secs_f64() * 1000.);
    drop((preload, page));
  }
  println!("window_engines_first_ms={:.3}", times[0]);
  times.sort_by(f64::total_cmp);
  println!("window_engines_median_ms={:.3}", times[4]);
}

#[cfg(unix)]
#[test]
fn process_exit_argv_and_non_utf8_environment() {
  let code = r#"
        process.on('exit', code => process.stdout.write(`exit ${code} ${JSON.stringify(process.argv.slice(1))} ${process.env.OMAPP_BAD}\n`));
        process.env.OMAPP_NUMBER = 42; process.env.OMAPP_UNDEFINED = undefined;
        process.stdout.write([process.env.OMAPP_NUMBER, process.env.OMAPP_UNDEFINED, 'OMAPP_UNDEFINED' in process.env].join() + '\n');
        setTimeout(() => process.stdout.write('timer\n'), 0);
        process.exitCode = 2;
        const reallyExit = process.reallyExit;
        process.reallyExit = code => { process.stdout.write(`really ${code}\n`); reallyExit(code); };
        process.exit(3);
        process.stdout.write('after\n');
    "#;
  let definition = serde_json::json!({
      "id":0,"code":code,"imports":[],"exports":[],"stars":[],"commonjs":false
  });
  let bundle = omapp_runtime::bundle::Bundle {
    files: bbtree::unsync::BBTreeMap::from([(
      "app.js".into(),
      format!("$omappDefine({definition});"),
    )]),
    ..Default::default()
  };
  let mut child = Command::new(env!("CARGO_BIN_EXE_omapp-runtime"))
    .args(["--bundle-fd=0", "--", "/app/main.js", "a", "--b"])
    .env(
      "OMAPP_BAD",
      <std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(b"\xff"),
    )
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
  serde_json::to_writer(child.stdin.take().unwrap(), &bundle).unwrap();
  let output = child.wait_with_output().unwrap();
  assert_eq!(
    output.status.code(),
    Some(3),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert_eq!(
    String::from_utf8_lossy(&output.stdout),
    "42,undefined,true\nexit 3 [\"/app/main.js\",\"a\",\"--b\"] \u{fffd}\nreally 3\n"
  );
}

#[test]
#[cfg_attr(unix, ignore = "requires a window server")]
fn interactive_a_busy_window_keeps_timers_captures_and_the_exit_code() {
  let code = r#"
        const {app, BrowserWindow} = globalThis.__omapp;
        app.setActivationPolicy?.('prohibited');
        app.whenReady().then(async () => {
            const win = new BrowserWindow({width: 900, height: 640, focusable: false, skipTaskbar: true});
            await win.loadFile('app:///page.html');
            const start = performance.now();
            await new Promise(resolve => setTimeout(resolve, 1000));
            console.log('TIMER ' + (performance.now() - start < 3000));
            const frames = await win.webContents.executeJavaScript('frames');
            console.log('FRAMES ' + (frames > 1));
            const image = await win.webContents.capturePage();
            console.log('PNG ' + (image.toPNG().length > 0 && image.toBitmap().length > 0));
            app.quit();
        });
    "#;
  let definition = serde_json::json!({
      "id":0,"code":code,"imports":[],"exports":[],"stars":[],"commonjs":false
  });
  let boxes = "<div></div>".repeat(24);
  let page = format!(
    "<style>div{{width:300px;height:300px;position:absolute;filter:blur(12px);background:red}}</style>{boxes}\
        <script>globalThis.frames=0;(function frame(){{frames++;document.querySelectorAll('div').forEach((div,i)=>div.style.left=i*25+frames%50+'px');requestAnimationFrame(frame)}})();\
        const channel=new MessageChannel();channel.port1.onmessage=()=>channel.port2.postMessage(0);channel.port2.postMessage(0)</script>"
  );
  let bundle = omapp_runtime::bundle::Bundle {
    files: bbtree::unsync::BBTreeMap::from([
      ("app.js".into(), format!("$omappDefine({definition});")),
      ("package.json".into(), "{}".into()),
      ("page.html".into(), page),
    ]),
    ..Default::default()
  };
  let (reader, mut sender) = std::io::pipe().unwrap();
  let mut command = Command::new(env!("CARGO_BIN_EXE_omapp-runtime"));
  #[cfg(windows)]
  let handle = {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation};
    let handle = reader.as_raw_handle();
    unsafe { SetHandleInformation(HANDLE(handle), HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT) }
      .unwrap();
    handle as usize
  };
  #[cfg(unix)]
  let handle = {
    use std::os::{fd::AsRawFd, unix::process::CommandExt};
    let fd = reader.as_raw_fd();
    unsafe {
      command.pre_exec(move || match libc::fcntl(fd, libc::F_SETFD, 0) {
        ..0 => Err(std::io::Error::last_os_error()),
        _ => Ok(()),
      });
    }
    fd
  };
  let mut child = command
    .arg(format!("--bundle-fd={handle}"))
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
  drop(reader);
  serde_json::to_writer(&mut sender, &bundle).unwrap();
  drop(sender);
  let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
  while child.try_wait().unwrap().is_none() && std::time::Instant::now() < deadline {
    std::thread::sleep(std::time::Duration::from_millis(50));
  }
  let _ = child.kill();
  let output = child.wait_with_output().unwrap();
  let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
  assert!(output.status.success(), "{}: {text}", output.status);
  for step in ["TIMER true", "FRAMES true", "PNG true"] {
    assert!(text.contains(step), "{step}: {text}");
  }
}

#[cfg(unix)]
#[test]
fn a_bundle_on_its_own_descriptor_leaves_stdin_to_the_app() {
  use std::os::{fd::AsRawFd, unix::process::CommandExt};
  let code = "process.stdout.write('got ' + globalThis.__omapp.fs.readFileSync(0, 'utf8'));";
  let definition = serde_json::json!({
      "id":0,"code":code,"imports":[],"exports":[],"stars":[],"commonjs":false
  });
  let bundle = omapp_runtime::bundle::Bundle {
    files: bbtree::unsync::BBTreeMap::from([(
      "app.js".into(),
      format!("$omappDefine({definition});"),
    )]),
    ..Default::default()
  };
  let (reader, mut sender) = std::io::pipe().unwrap();
  let fd = reader.as_raw_fd();
  let mut command = Command::new(env!("CARGO_BIN_EXE_omapp-runtime"));
  unsafe {
    command.pre_exec(move || {
      if libc::fcntl(fd, libc::F_SETFD, 0) < 0 {
        return Err(std::io::Error::last_os_error());
      }
      Ok(())
    });
  }
  let mut child = command
    .arg(format!("--bundle-fd={fd}"))
    .arg("--check")
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
  drop(reader);
  serde_json::to_writer(&mut sender, &bundle).unwrap();
  sender.write_all(b"\n").unwrap();
  child.stdin.take().unwrap().write_all(b"hello\n").unwrap();
  let output = child.wait_with_output().unwrap();
  assert!(
    String::from_utf8_lossy(&output.stdout).starts_with("got hello\n"),
    "{}{}",
    String::from_utf8_lossy(&output.stdout),
    String::from_utf8_lossy(&output.stderr)
  );
  drop(sender);
}

#[cfg(unix)]
#[test]
fn a_bundle_update_on_another_base_stops_the_app_for_a_restart() {
  // `--check` waits for top-level await, not for timers, so the reload thread reads the update first.
  let code = "await new Promise(resolve => setTimeout(resolve, 10000));";
  let definition = serde_json::json!({
      "id":0,"code":code,"imports":[],"exports":[],"stars":[],"commonjs":false,"async":2
  });
  let bundle = omapp_runtime::bundle::Bundle {
    files: bbtree::unsync::BBTreeMap::from([
      ("app.js".into(), format!("$omappDefine({definition});")),
      ("index.html".into(), "<p>one</p>".into()),
    ]),
    ..Default::default()
  };
  let mut child = Command::new(env!("CARGO_BIN_EXE_omapp-runtime"))
    .args(["--bundle-fd=0", "--check"])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
  let mut input = child.stdin.take().unwrap();
  serde_json::to_writer(&mut input, &bundle).unwrap();
  let update = serde_json::json!({"files": {"index.html": [3, 4, "two", 99]}, "pages": {"index.html": "reload"}});
  writeln!(input, "\n{update}").unwrap();
  let output = child.wait_with_output().unwrap();
  assert_eq!(
    output.status.code(),
    Some(75),
    "{}: {}",
    output.status,
    String::from_utf8_lossy(&output.stderr)
  );
}

#[test]
fn checks_run_every_timer_that_is_due_at_startup() {
  let code = r#"
        let ran = 0;
        for (let i = 0; i < 16; i++) setTimeout(() => { const end = performance.now() + 1.5; while (performance.now() < end); ran++; });
        setTimeout(() => console.log(`LAST AFTER ${ran}`));
        const wait = performance.now() + 5; while (performance.now() < wait);
    "#;
  let definition = serde_json::json!({
      "id":0,"code":code,"imports":[],"exports":[],"stars":[],"commonjs":false
  });
  let bundle = omapp_runtime::bundle::Bundle {
    files: bbtree::unsync::BBTreeMap::from([
      ("app.js".into(), format!("$omappDefine({definition});")),
      ("package.json".into(), "{}".into()),
    ]),
    ..Default::default()
  };
  let mut child = Command::new(env!("CARGO_BIN_EXE_omapp-runtime"))
    .args(["--bundle-fd=0", "--check"])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
  serde_json::to_writer(child.stdin.take().unwrap(), &bundle).unwrap();
  let output = child.wait_with_output().unwrap();
  let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
  assert!(output.status.success(), "{text}");
  assert!(text.contains("LAST AFTER 16"), "{text}");
}

#[test]
fn ticks_of_the_module_body_run_before_ready_and_ready_listeners_can_throw() {
  let code = r#"
        const log = [];
        process.nextTick(() => log.push('tick'));
        Promise.resolve().then(() => log.push('micro'));
        const { app } = globalThis.__omapp;
        app.on('ready', () => console.log(`ORDER ${log.join()}`));
        // A listener that throws does not end the app, as in Electron.
        app.on('ready', () => { process.nextTick(() => log.push('ready tick')); throw new Error('bad listener'); });
        process.on('uncaughtException', error => log.push(error.message));
        app.whenReady().then(() => console.log(`READY ${log.join()}`));
    "#;
  let definition = serde_json::json!({
      "id":0,"code":code,"imports":[],"exports":[],"stars":[],"commonjs":false
  });
  let bundle = omapp_runtime::bundle::Bundle {
    files: bbtree::unsync::BBTreeMap::from([
      ("app.js".into(), format!("$omappDefine({definition});")),
      ("package.json".into(), "{}".into()),
    ]),
    ..Default::default()
  };
  let mut child = Command::new(env!("CARGO_BIN_EXE_omapp-runtime"))
    .args(["--bundle-fd=0", "--check"])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
  serde_json::to_writer(child.stdin.take().unwrap(), &bundle).unwrap();
  let output = child.wait_with_output().unwrap();
  let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
  assert!(output.status.success(), "{text}");
  assert!(text.contains("ORDER micro,tick\n"), "{text}");
  assert!(
    text.contains("READY micro,tick,bad listener,ready tick\n"),
    "{text}"
  );
}

#[test]
fn headless_scripts_exit_with_code_1_on_uncaught_errors() {
  let directory = tempfile::tempdir().unwrap();
  let exit = "process.on('exit', code => console.log(`exit ${code}`));";
  let bundle = omapp_runtime::bundle::Bundle {
    files: bbtree::unsync::BBTreeMap::from([
      (
        "app.js".into(),
        format!(
          "$omappDefine({{id:0,code:{:?},exports:[]}});",
          format!("{exit} process.exitCode = 4;")
        ),
      ),
      ("package.json".into(), "{}".into()),
      (
        "rejection.js".into(),
        format!("{exit} Promise.reject(new Error('no handler'));"),
      ),
      (
        "throw.js".into(),
        format!("{exit} setTimeout(() => {{ throw new Error('no listener'); }});"),
      ),
      (
        "caught.js".into(),
        format!(
          "{exit} process.on('uncaughtException', (error, origin) => console.log(origin)); Promise.reject(new Error('a')); setTimeout(() => {{ throw new Error('b'); }}, 20);"
        ),
      ),
    ]),
    ..Default::default()
  };
  let path = directory.path().join("bundle.json");
  fs::write(&path, serde_json::to_vec(&bundle).unwrap()).unwrap();
  for (script, code, text) in [
    ("app.js", 4, "exit 4"),
    ("rejection.js", 1, "exit 1"),
    ("throw.js", 1, "exit 1"),
    (
      "caught.js",
      0,
      "unhandledRejection\nuncaughtException\nexit 0",
    ),
  ] {
    let output = Command::new(env!("CARGO_BIN_EXE_omapp-runtime"))
      .arg(script)
      .env("ELECTRON_RUN_AS_NODE", "1")
      .env("OMAPP_DEV_BUNDLE", &path)
      .output()
      .unwrap();
    let all = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(code), "{script}: {all}");
    assert!(all.contains(text), "{script}: {all}");
  }
}
