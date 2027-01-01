#[path = "../../build/electron_platform.rs"]
mod electron_platform;

fn load_macos_shell(engine: &omapp_runtime::host::context::JsContext) {
  engine
    .eval(
      &electron_platform::Platform::new("macos")
        .javascript(include_str!("../../js/electron/browser.js")),
      "browser",
    )
    .unwrap();
}

fn wait_for(engine: &omapp_runtime::host::context::JsContext, condition: &str) {
  let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
  loop {
    let delay = engine.tick_all().unwrap();
    if engine.eval(condition, "platform").unwrap() == "true" {
      return;
    }
    assert!(
      std::time::Instant::now() < deadline,
      "Timed out waiting for {condition}"
    );
    std::thread::sleep(std::time::Duration::from_millis(delay.clamp(1, 10) as u64));
  }
}

// Windows of parallel tests take the focus from each other, so the window tests run one at a time.
fn window_lock() -> std::sync::MutexGuard<'static, ()> {
  static WINDOWS: std::sync::Mutex<()> = std::sync::Mutex::new(());
  WINDOWS
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires the macOS window server"]
fn interactive_native_desktop_dispatches_application_events() {
  let _windows = window_lock();
  use std::{path::Path, process::Command};
  let root = Path::new(env!("CARGO_MANIFEST_DIR"));
  let output = tempfile::tempdir().unwrap();
  let engine = omapp_runtime::host::context::JsContext::new(
    omapp_runtime::engine::LightJs::load().unwrap(),
    std::rc::Rc::default(),
    omapp_runtime::engine::Role::Main,
  )
  .unwrap();
  load_macos_shell(&engine);
  engine.eval(include_str!("menu.js"), "menu-tests").unwrap();
  let template = output.path().join("menu.json");
  std::fs::write(
    &template,
    engine.eval("JSON.stringify(menuTemplate)", "menu").unwrap(),
  )
  .unwrap();
  let binary = output.path().join("desktop-smoke");
  let result = Command::new("xcrun")
    .args(["clang", "-fobjc-arc", "-Wno-incompatible-pointer-types"])
    .arg(root.join("native/desktop.m"))
    .arg(root.join("tests/app/desktop_native.m"))
    .args([
      "-framework",
      "AppKit",
      "-framework",
      "Foundation",
      "-framework",
      "Security",
      "-framework",
      "UserNotifications",
      "-framework",
      "Carbon",
      "-framework",
      "IOKit",
      "-framework",
      "CoreGraphics",
      "-framework",
      "ImageIO",
      "-framework",
      "ServiceManagement",
      "-framework",
      "SystemConfiguration",
      "-framework",
      "UniformTypeIdentifiers",
      "-o",
    ])
    .arg(&binary)
    .output()
    .unwrap();
  assert!(
    result.status.success(),
    "{}: {}",
    result.status,
    String::from_utf8_lossy(&result.stderr)
  );
  for argument in [Path::new("--tray"), &template] {
    let result = Command::new(&binary).arg(argument).output().unwrap();
    assert!(
      result.status.success(),
      "{argument:?} {}: {}",
      result.status,
      String::from_utf8_lossy(&result.stderr)
    );
  }
}

#[test]
fn application_menu_defaults_and_overrides() {
  let engine = omapp_runtime::host::context::JsContext::new(
    omapp_runtime::engine::LightJs::load().unwrap(),
    std::rc::Rc::default(),
    omapp_runtime::engine::Role::Main,
  )
  .unwrap();
  load_macos_shell(&engine);
  engine.eval(include_str!("menu.js"), "menu-tests").unwrap();
}

#[test]
fn native_theme_properties_and_events() {
  let engine = omapp_runtime::host::context::JsContext::new(
    omapp_runtime::engine::LightJs::load().unwrap(),
    std::rc::Rc::default(),
    omapp_runtime::engine::Role::Main,
  )
  .unwrap();
  load_macos_shell(&engine);
  engine
    .eval(include_str!("native_theme.js"), "native-theme-tests")
    .unwrap();
  wait_for(&engine, "notificationFailures.length > 0");
  assert_eq!(
    engine
      .eval("notificationFailures.join()", "notification")
      .unwrap(),
    "function:Notifications require an app bundle identifier"
  );
}

#[test]
fn power_save_blocker_and_system_preferences() {
  let engine = omapp_runtime::host::context::JsContext::new(
    omapp_runtime::engine::LightJs::load().unwrap(),
    std::rc::Rc::default(),
    omapp_runtime::engine::Role::Main,
  )
  .unwrap();
  load_macos_shell(&engine);
  engine
    .eval(include_str!("native_shell.js"), "native-shell-tests")
    .unwrap();
  engine.tick().unwrap();
  assert_eq!(
    engine
      .eval("nativeShellAsync.sort().join()", "test")
      .unwrap(),
    "Canceled,true"
  );
  assert_eq!(engine.eval("nativeShellHistory", "test").unwrap(), "0");
}

#[test]
#[cfg(unix)]
#[ignore = "requires a window server"]
fn interactive_oversized_windows_open_and_report_their_size() {
  let _windows = window_lock();
  let main = r#"
        const { app, BrowserWindow, ipcMain } = __omapp;
        ipcMain.on('size', (_, width, height) => {
            // X11 without a window manager keeps the size, and then no resize event comes.
            if (!(width > 0 && height > 0 && (process.platform === 'linux' || width < 6000))) throw Error('Wrong size: ' + width + 'x' + height);
            console.log('OVERSIZED_OK'); app.quit();
        });
        app.whenReady().then(() => {
            new BrowserWindow({ width: 6000, height: 5000, focusable: false }).loadFile('app:///index.html');
            setTimeout(() => process.exit(1), 5000);
        });
    "#;
  let page = r#"
        <body>
        <script type='preload'>__omapp.contextBridge.exposeInMainWorld('report', (...args) => __omapp.ipcRenderer.send('size', ...args));</script>
        <script>
            addEventListener('resize', () => report(innerWidth, innerHeight));
            if (navigator.platform.startsWith('Linux')) report(innerWidth, innerHeight);
        </script>
    "#;
  let output = run_window_test(main, page);
  let stdout = String::from_utf8_lossy(&output.stdout);
  let stderr = String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && stdout.contains("OVERSIZED_OK"),
    "{stdout}\n{stderr}"
  );
}

#[test]
#[cfg(unix)]
#[ignore = "requires a window server"]
fn page_zoom_shrinks_the_viewport_and_survives_reloads() {
  let _windows = window_lock();
  let main = r#"
        const { app, BrowserWindow } = __omapp;
        app.whenReady().then(async () => {
            // Centering on a screen with an odd work area can give a half-point origin.
            const win = new BrowserWindow({ x: 40.5, y: 40.5, width: 400, height: 300, useContentSize: true, show: false, focusable: false });
            await win.loadFile('app:///index.html');
            const page = win.webContents;
            const draw = () => page.capturePage({ x: 0, y: 0, width: 1, height: 1 });
            await draw();
            const base = await page.executeJavaScript('devicePixelRatio');
            const initial = await page.executeJavaScript('viewport()');
            if (initial !== '400,300,' + base) throw Error('Initial ' + initial);

            page.zoomFactor = 2;
            // A hidden window processes the resize when it draws.
            await draw();
            const zoomed = await page.executeJavaScript('globalThis.resized');
            if (zoomed !== '200,150,' + base * 2) throw Error('Zoomed ' + zoomed);

            const loaded = new Promise(resolve => page.once('did-finish-load', resolve));
            page.reload();
            await loaded;
            const reloaded = await page.executeJavaScript('viewport()');
            if (reloaded !== zoomed || page.getZoomFactor() !== 2) throw Error('Reloaded ' + reloaded);
            const size = (await page.capturePage({ x: 0, y: 0, width: 100, height: 100 })).getSize();
            if (size.width !== 100 * base || size.height !== 100 * base) throw Error('Capture ' + JSON.stringify(size));
            console.log('ZOOM_OK'); app.quit();
        }).catch(error => { console.error(error); process.exit(2); });
    "#;
  let page = r#"
        <body><script>
            globalThis.viewport = () => [innerWidth, innerHeight, devicePixelRatio].join();
            addEventListener('resize', () => globalThis.resized = viewport());
        </script>
    "#;
  let output = run_window_test(main, page);
  let stdout = String::from_utf8_lossy(&output.stdout);
  let stderr = String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && stdout.contains("ZOOM_OK"),
    "{stdout}\n{stderr}"
  );
}

fn run_window_test(main: &str, page: &str) -> std::process::Output {
  run_window_bundle(main, page, "{}", false)
}

#[cfg(target_os = "macos")]
fn run_foreground(main: &str, page: &str) -> std::process::Output {
  run_window_bundle(main, page, "{}", true)
}

fn run_window_bundle(
  main: &str,
  page: &str,
  package: &str,
  foreground: bool,
) -> std::process::Output {
  use std::{
    io::Write,
    process::{Command, Stdio},
    time::{Duration, Instant},
  };
  let main = if foreground {
    main.to_owned()
  } else {
    format!("__omapp.app.setActivationPolicy?.('prohibited');\n{main}")
  };
  let bundle = serde_json::json!({"files": [
        ["app.js", format!("$omappDefine({});", serde_json::json!({"id":0,"imports":[],"exports":[],"stars":[],"code":main}))],
        ["index.html", page],
        ["package.json", package],
    ], "pages": []});
  let mut command = Command::new(env!("CARGO_BIN_EXE_omapp-runtime"));
  let _token = (cfg!(target_os = "macos") && main.contains("OMAPP_DEVTOOLS_MCP_FILE")).then(|| {
    let file = tempfile::NamedTempFile::new().unwrap();
    command
      .arg("--devtools-mcp=0")
      .env("OMAPP_DEVTOOLS_MCP_FILE", file.path());
    file
  });
  let mut child = command
    .arg("--bundle-fd=0")
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
  child
    .stdin
    .take()
    .unwrap()
    .write_all(bundle.to_string().as_bytes())
    .unwrap();
  let deadline = Instant::now() + Duration::from_secs(12);
  while child.try_wait().unwrap().is_none() {
    if Instant::now() >= deadline {
      child.kill().unwrap();
      break;
    }
    std::thread::sleep(Duration::from_millis(50));
  }
  child.wait_with_output().unwrap()
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires the macOS window server"]
fn interactive_dock_visibility_survives_launch() {
  let _windows = window_lock();
  for (setup, visible) in [
    ("", true),
    ("app.dock.hide()", false),
    ("app.setActivationPolicy('prohibited')", false),
  ] {
    let main = format!(
      "const {{ app, BrowserWindow }} = __omapp;
       {setup};
       const before = app.dock.isVisible();
       app.whenReady().then(() => {{
         new BrowserWindow({{ show: false, focusable: false }});
         console.log('DOCK', before, app.dock.isVisible());
         app.quit();
       }});"
    );
    let output = run_foreground(&main, "<body></body>");
    let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert!(
      output.status.success() && text.contains(&format!("DOCK {visible} {visible}")),
      "{setup}: {text}"
    );
  }
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires the macOS window server"]
fn interactive_native_glass_appearance_preserves_focus() {
  let _windows = window_lock();
  let main = r#"
        const { app, BrowserWindow } = __omapp;
        const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
        app.whenReady().then(async () => {
            setTimeout(() => process.exit(3), 8000);
            const owner = new BrowserWindow({ width: 300, height: 200 });
            await owner.loadFile('app:///index.html');
            if (!owner.isFocused()) await new Promise(resolve => owner.once('focus', resolve));
            for (const visualEffectState of ['followWindow', 'active', 'inactive']) {
                const float = new BrowserWindow({ width: 260, height: 76, frame: false, transparent: true, focusable: false, show: false, visualEffectState });
                let focused = false;
                float.on('focus', () => { focused = true; });
                await float.loadFile('app:///index.html');
                for (let i = 0; i < 2; i++) {
                    float.showInactive();
                    await sleep(100);
                    if (!float.isVisible() || float.isFocused() || focused || BrowserWindow.getFocusedWindow() !== owner)
                        throw Error(visualEffectState + ' glass changed keyboard focus');
                    float.hide();
                    await sleep(50);
                }
                const closed = new Promise(resolve => float.once('closed', resolve));
                float.close();
                await closed;
            }
            console.log('GLASS_FOCUS_OK'); app.quit();
        });
    "#;
  let output = run_foreground(
    main,
    r#"<body style="margin:0;background:transparent"><div style="-macos-glass:clear;width:236px;height:52px;border-radius:26px">Glass</div></body>"#,
  );
  let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && text.contains("GLASS_FOCUS_OK"),
    "{text}"
  );
}

#[test]
#[ignore = "requires a window server"]
fn native_window_handles_are_the_system_handles() {
  let _windows = window_lock();
  let main = r#"
        const { app, BrowserWindow } = __omapp;
        app.whenReady().then(async () => {
            setTimeout(() => process.exit(3), 8000);
            const first = new BrowserWindow({ width: 200, height: 100, show: false });
            const handle = first.getNativeWindowHandle();
            const second = new BrowserWindow({ width: 200, height: 100, show: false }).getNativeWindowHandle();
            await first.loadFile('app:///index.html');
            const [a, b] = [handle.readBigUInt64LE(), second.readBigUInt64LE()];
            if (handle.length !== 8 || a < 4096n || b < 4096n || a === b || !first.getNativeWindowHandle().equals(handle))
                throw Error('Handles ' + a + ' ' + b);
            console.log('WINDOW_HANDLE_OK'); app.quit();
        });
    "#;
  let output = run_window_test(main, "<body></body>");
  let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && text.contains("WINDOW_HANDLE_OK"),
    "{text}"
  );
}

#[test]
#[cfg(unix)]
#[ignore = "requires a window server, which is X11 on Linux"]
fn pages_see_the_window_frame_and_levels_apply() {
  let _windows = window_lock();
  let main = r#"
        const { app, BrowserWindow } = __omapp;
        app.whenReady().then(async () => {
            setTimeout(() => process.exit(3), 8000);
            const win = new BrowserWindow({ x: 80, y: 90, width: 400, height: 300, show: false });
            await win.loadFile('app:///index.html');
            const frame = async () => JSON.stringify(await win.webContents.executeJavaScript('[screenX, screenY, screenLeft, screenTop, outerWidth, outerHeight]'));
            const first = await frame();
            const moved = new Promise(resolve => win.once('move', resolve));
            win.setBounds({ x: 120, y: 130, width: 420 });
            await moved;
            // The page takes the new frame on its own thread, which can be after the event of main.
            let second = await frame();
            for (let i = 0; i < 100 && second !== '[120,130,120,130,420,300]'; i++) { await new Promise(resolve => setTimeout(resolve, 20)); second = await frame(); }
            if (first !== '[80,90,80,90,400,300]' || second !== '[120,130,120,130,420,300]') throw Error('Frame ' + first + ' ' + second);
            win.setAlwaysOnTop(true, 'status');
            win.setDocumentEdited(true);
            console.log('WINDOW_FRAME_OK'); app.quit();
        });
    "#;
  let output = run_window_test(main, "<body></body>");
  let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && text.contains("WINDOW_FRAME_OK"),
    "{text}"
  );
}

#[test]
#[ignore = "requires a window server"]
fn interactive_page_visibility_follows_the_window() {
  let _windows = window_lock();
  let main = r#"
        const { app, BrowserWindow } = __omapp;
        const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
        app.whenReady().then(async () => {
            setTimeout(() => process.exit(3), 8000);
            const win = new BrowserWindow({ width: 300, height: 200, show: false, focusable: false });
            await win.loadFile('app:///index.html');
            const state = () => win.webContents.executeJavaScript('[document.visibilityState, document.hidden, changes.join()].join()');
            const wait = async expected => { for (let i = 0; i < 100 && await state() !== expected; i++) await sleep(20); return state(); };
            const steps = [await state()];
            win.show(); steps.push(await wait('visible,false,visible'));
            // A Linux desktop can have no minimize.
            const mac = process.platform === 'darwin';
            mac ? win.minimize() : win.hide(); steps.push(await wait('hidden,true,visible,hidden'));
            mac ? win.restore() : win.show(); steps.push(await wait('visible,false,visible,hidden,visible'));
            if (steps.join('|') !== 'hidden,true,|visible,false,visible|hidden,true,visible,hidden|visible,false,visible,hidden,visible') throw Error('Visibility ' + steps.join('|'));
            console.log('VISIBILITY_OK'); app.quit();
        });
    "#;
  let output = run_window_test(
    main,
    "<body><script>globalThis.changes = []; document.addEventListener('visibilitychange', () => changes.push(document.visibilityState));</script></body>",
  );
  let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && text.contains("VISIBILITY_OK"),
    "{text}"
  );
}

// GTK allows one thread, and each window has its own render thread.
#[test]
#[cfg(target_os = "linux")]
#[ignore = "requires an X11 window server"]
fn iframes_of_two_windows_and_a_view_share_the_gtk_thread() {
  let _windows = window_lock();
  let main = r#"
        const { app, BrowserWindow, WebContentsView } = __omapp;
        const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
        app.whenReady().then(async () => {
            setTimeout(() => process.exit(3), 10000);
            const first = new BrowserWindow({ width: 300, height: 200 }), second = new BrowserWindow({ width: 300, height: 200 });
            await Promise.all([first.loadFile('app:///index.html'), second.loadFile('app:///index.html')]);
            await sleep(500);
            const view = new WebContentsView();
            second.contentView.addChildView(view);
            await view.webContents.loadURL('data:text/html,<p>guest</p>');
            if (await view.webContents.executeJavaScript('document.body.textContent') !== 'guest') throw Error('Guest');
            first.close();
            await sleep(300);
            console.log('GTK_THREAD_OK'); app.quit();
        });
    "#;
  let output = run_window_test(
    main,
    "<body><iframe src='data:text/html,<p>frame</p>' style='width:200px;height:100px'></iframe></body>",
  );
  let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && text.contains("GTK_THREAD_OK"),
    "{text}"
  );
}

#[test]
#[cfg(unix)]
#[ignore = "requires a window server, which is X11 on Linux"]
fn user_agents_reach_the_page() {
  let _windows = window_lock();
  let main = r#"
        const { app, BrowserWindow, session } = __omapp;
        app.whenReady().then(async () => {
            setTimeout(() => process.exit(3), 8000);
            const chrome = /^Mozilla\/5\.0 \((Macintosh; Intel Mac OS X 10_15_7|X11; Linux x86_64)\) AppleWebKit\/537\.36 \(KHTML, like Gecko\) omapp\/[\d.]+ Chrome\/\d+\.0\.0\.0 Safari\/537\.36$/;
            const first = new BrowserWindow({ show: false }), second = new BrowserWindow({ show: false });
            if (!chrome.test(app.userAgentFallback) || first.webContents.getUserAgent() !== app.userAgentFallback || session.defaultSession.getUserAgent() !== app.userAgentFallback) throw Error('Default ' + first.webContents.getUserAgent());
            app.userAgentFallback = 'App/1';
            first.webContents.setUserAgent('Window/1');
            await Promise.all([first.loadFile('app:///index.html'), second.loadFile('app:///index.html')]);
            const agents = [await first.webContents.executeJavaScript('navigator.userAgent'), await second.webContents.executeJavaScript('navigator.userAgent'), first.webContents.getUserAgent()].join();
            if (agents !== 'Window/1,App/1,Window/1') throw Error('Agents ' + agents);
            await second.loadURL('app:///index.html', { userAgent: 'Load/1' });
            session.fromPartition('persist:agent').setUserAgent('Guest/1');
            const view = new __omapp.WebContentsView({ webPreferences: { partition: 'persist:agent' } });
            second.contentView.addChildView(view);
            await view.webContents.loadURL('data:text/html,<p>guest</p>');
            const loaded = [await second.webContents.executeJavaScript('navigator.userAgent'), await view.webContents.executeJavaScript('navigator.userAgent'), view.webContents.getUserAgent()].join();
            if (loaded !== 'Load/1,Guest/1,Guest/1') throw Error('Load agents ' + loaded);
            console.log('USER_AGENT_OK'); app.quit();
        });
    "#;
  let output = run_window_test(main, "<body></body>");
  let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && text.contains("USER_AGENT_OK"),
    "{text}"
  );
}

#[test]
#[ignore = "requires a window server"]
fn base_windows_show_web_contents_views() {
  let _windows = window_lock();
  let main = r#"
        const { app, BaseWindow, WebContentsView } = __omapp;
        app.whenReady().then(async () => {
            setTimeout(() => process.exit(3), 8000);
            const base = new BaseWindow({ width: 320, height: 240, show: false });
            const view = new WebContentsView();
            base.contentView.addChildView(view);
            view.setBounds({ x: 0, y: 0, width: 320, height: 240 });
            await view.webContents.loadURL('data:text/html,<p>guest</p>');
            const text = await view.webContents.executeJavaScript('document.body.textContent');
            const closed = new Promise(resolve => base.once('closed', resolve));
            base.close();
            await closed;
            if (text !== 'guest' || BaseWindow.getAllWindows().length) throw Error('Base window ' + text);
            console.log('BASE_WINDOW_OK'); app.quit();
        });
    "#;
  let output = run_window_test(main, "<body></body>");
  let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && text.contains("BASE_WINDOW_OK"),
    "{text}"
  );
}

#[test]
#[ignore = "requires a window server"]
fn web_contents_view_edit_methods_follow_electron() {
  let _windows = window_lock();
  let main = r#"
        const { app, BaseWindow, WebContentsView } = __omapp;
        const wait = () => new Promise(resolve => setTimeout(resolve, 100));
        app.whenReady().then(async () => {
            setTimeout(() => process.exit(3), 8000);
            const base = new BaseWindow({ width: 320, height: 240, show: false });
            const view = new WebContentsView(), contents = view.webContents, log = [];
            base.contentView.addChildView(view);
            view.setBounds({ x: 0, y: 0, width: 320, height: 240 });
            await contents.loadURL('data:text/html,<input id=i value=abc>');
            const step = async run => { run(); await wait(); log.push(await contents.executeJavaScript('[i.value, i.selectionStart, i.selectionEnd].join()')); };
            await contents.executeJavaScript('i.focus(); i.setSelectionRange(3, 3)');
            await step(() => contents.insertText('def'));
            await step(() => contents.selectAll());
            await step(() => contents.replace('xyz'));
            await step(() => { contents.selectAll(); contents.delete(); });
            await step(() => contents.undo());
            await step(() => contents.redo());
            await step(() => { contents.insertText('ab'); contents.selectAll(); contents.unselect(); });
            await step(() => contents.replaceMisspelling('q'));
            const text = log.join('|');
            base.close();
            // WebKit on macOS undoes the replace and the delete in one step, where Chrome undoes one edit.
            const undone = process.platform === 'darwin' ? 'abcdef,0,6' : log[4];
            if (text !== `abcdef,6,6|abcdef,0,6|xyz,3,3|,0,0|${undone}|,0,0|ab,2,2|ab,2,2`) throw Error('Edit ' + text);
            console.log('EDIT_OK'); app.quit();
        });
    "#;
  let output = run_window_test(main, "<body></body>");
  let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && text.contains("EDIT_OK"),
    "{text}"
  );
}

#[cfg(target_os = "macos")]
const OBJC: &str = r#"
        const native = (name, args, result) => new __omapp.ffi.DynamicLibrary(null).getFunction(name, { arguments: args, return: result });
        const send1 = native('objc_msgSend', ['ptr', 'ptr', 'ptr'], 'ptr'), selector = native('sel_registerName', ['string'], 'ptr');
        const send = (object, name, argument = null) => send1(object, selector(name), argument);
        const objcClass = native('objc_getClass', ['string'], 'ptr');
        const viewOf = win => win.getNativeWindowHandle().readBigUInt64LE();
"#;

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires the macOS window server"]
fn interactive_held_keys_without_text_repeat_in_the_page() {
  let _windows = window_lock();
  let main = r#"
        const { app, BrowserWindow } = __omapp;
        app.whenReady().then(async () => {
            setTimeout(() => process.exit(3), 8000);
            const win = new BrowserWindow({ width: 300, height: 200, show: false });
            await win.loadFile('app:///index.html');
            const create = native('CGEventCreateKeyboardEvent', ['ptr', 'u16', 'u8'], 'ptr');
            const field = native('CGEventSetIntegerValueField', ['ptr', 'u32', 'i64'], 'void');
            const release = native('CFRelease', ['ptr'], 'void');
            const view = viewOf(win);
            send(send(view, 'window'), 'makeFirstResponder:', view);
            send(send(view, 'inputContext'), 'activate');
            // Send each press and repeat directly to the hidden view.
            for (const code of [123, 51, 0]) for (const held of [0, 1]) {
                const event = create(null, code, 1);
                try {
                    field(event, 8, held); // kCGKeyboardEventAutorepeat
                    send(view, 'keyDown:', send(objcClass('NSEvent'), 'eventWithCGEvent:', event));
                } finally {
                    release(event);
                }
            }
            const keys = await win.webContents.executeJavaScript('keys');
            if (keys !== 'ArrowLeft false,ArrowLeft true,Backspace false,Backspace true,KeyA false,KeyA true') throw Error('Keys ' + keys);
            console.log('REPEAT_OK'); app.quit();
        });
    "#;
  let output = run_window_test(
    &(OBJC.to_owned() + main),
    r#"<body><script>
        globalThis.keys = new Promise(resolve => {
            const seen = [];
            addEventListener('keydown', event => {
                seen.push(event.code + ' ' + event.repeat);
                if (seen.length === 6) resolve(seen.join());
            });
        });
    </script></body>"#,
  );
  let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && text.contains("REPEAT_OK"),
    "{text}"
  );
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires the macOS window server"]
fn native_controls_stay_in_their_box_when_the_window_height_changes() {
  let _windows = window_lock();
  let main = r#"
        const { app, BrowserWindow } = __omapp;
        app.whenReady().then(async () => {
            setTimeout(() => process.exit(3), 8000);
            const win = new BrowserWindow({ width: 300, height: 200, useContentSize: true, show: false });
            await win.loadFile('app:///index.html');
            // The last subview is the clip of the control. A hidden window draws only for a capture.
            const frame = async () => {
                await win.webContents.capturePage();
                await new Promise(resolve => setTimeout(resolve, 100));
                const frames = send(send(viewOf(win), 'subviews'), 'valueForKey:', send(objcClass('NSString'), 'stringWithUTF8String:', Buffer.from('frame\0')));
                return __omapp.ffi.toString(send(send(send(frames, 'lastObject'), 'description'), 'UTF8String'));
            };
            const before = await frame();
            win.setContentSize(300, 320);
            const after = await frame();
            // From the bottom of the window: it grew by 120 points.
            if (before !== 'NSRect: {{0, 168}, {208, 32}}' || after !== 'NSRect: {{0, 288}, {208, 32}}') throw Error('Control ' + before + ' ' + after);
            console.log('CONTROL_OK'); app.quit();
        });
    "#;
  let output = run_window_test(
    &(OBJC.to_owned() + main),
    "<body style='margin:0'><div style='height:60px;overflow:hidden'><input style='appearance:system;width:200px;height:24px'></div></body>",
  );
  let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && text.contains("CONTROL_OK"),
    "{text}"
  );
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires the macOS window server"]
fn a_capture_of_a_hidden_window_gives_its_gpu_memory_back() {
  let _windows = window_lock();
  let main = r#"
        const { app, BrowserWindow } = __omapp;
        app.whenReady().then(async () => {
            setTimeout(() => process.exit(3), 8000);
            const win = new BrowserWindow({ width: 300, height: 200, show: false });
            await win.loadFile('app:///index.html');
            await win.webContents.capturePage();
            await new Promise(resolve => setTimeout(resolve, 2500));
            const [port, token] = __omapp.fs.readFileSync(process.env.OMAPP_DEVTOOLS_MCP_FILE, 'utf8').split(' ');
            const body = JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name: 'memory', arguments: {} } });
            const { result } = await fetch(`http://127.0.0.1:${port}/${token}/mcp`, { method: 'POST', body }).then(r => r.json());
            const native = Object.values(JSON.parse(result.content[0].text).windows)[0].native;
            const { bytes } = native['GPU drawables, at most'];
            if (bytes > 4096) throw Error('GPU memory ' + bytes);
            console.log('RELEASE_OK');
            app.quit();
        });
    "#;
  let output = run_window_test(main, "<body style='background:red'>x</body>");
  let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && text.contains("RELEASE_OK"),
    "{text}"
  );
}

#[test]
#[ignore = "requires a window server"]
fn web_request_listeners_cancel_redirect_and_change_page_requests() {
  use std::io::{Read, Write};
  let _windows = window_lock();
  let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
  let port = server.local_addr().unwrap().port();
  std::thread::spawn(move || {
    for mut stream in server.incoming().flatten() {
      let mut request = [0; 4096];
      let size = stream.read(&mut request).unwrap_or(0);
      let request = String::from_utf8_lossy(&request[..size]).to_lowercase();
      let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
      let header = request
        .lines()
        .find_map(|line| line.strip_prefix("x-test: "))
        .unwrap_or("none");
      let body = format!("{path}|{header}");
      let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nx-name: caf\xe9\r\n");
      let _ = write!(
        stream,
        "access-control-allow-origin: *\r\naccess-control-expose-headers: *\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
      );
    }
  });
  let main = r#"
        const { app, BrowserWindow, session } = __omapp;
        const base = 'http://127.0.0.1:PORT', web = session.defaultSession.webRequest, log = [];
        app.whenReady().then(async () => {
            setTimeout(() => process.exit(3), 8000);
            const win = new BrowserWindow({ show: false });
            await win.loadFile('app:///index.html');
            web.onBeforeRequest({ urls: ['http://127.0.0.1/*'] }, (details, callback) => {
                const path = new URL(details.url).pathname;
                log.push([path, details.resourceType, details.method, details.webContents === win.webContents].join(':'));
                callback(path === '/block' ? { cancel: true } : path === '/old' ? { redirectURL: base + '/new' } : {});
            });
            web.onBeforeSendHeaders((details, callback) => callback({ requestHeaders: { ...details.requestHeaders, 'X-Test': 'added' } }));
            web.onHeadersReceived({ urls: ['*://*/new'] }, (details, callback) => {
                const name = details.responseHeaders['x-name'][0];
                callback({ responseHeaders: { ...details.responseHeaders, 'x-hook': [details.statusCode + ' ' + name] } });
            });
            const result = await win.webContents.executeJavaScript(`Promise.all([
                fetch('${base}/old').then(async response => [await response.text(), response.headers.get('x-hook'), response.redirected].join()),
                fetch('${base}/block').then(() => 'loaded', () => 'blocked')])`);
            web.onBeforeRequest(null);
            web.onBeforeSendHeaders(null);
            web.onHeadersReceived(null);
            const plain = await win.webContents.executeJavaScript(`fetch('${base}/plain').then(response => response.text())`);
            const text = [result.join(), log.sort().join(), plain].join(' ');
            if (text !== '/new|added,200 café,true,blocked /block:xhr:GET:true,/new:xhr:GET:true,/old:xhr:GET:true /plain|none') throw Error(text);
            console.log('WEB_REQUEST_OK'); app.quit();
        });
    "#
  .replace("PORT", &port.to_string());
  let output = run_window_bundle(
    &main,
    "<body></body>",
    r#"{"features":["localNetwork"]}"#,
    false,
  );
  let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && text.contains("WEB_REQUEST_OK"),
    "{text}"
  );
}

#[test]
#[ignore = "requires a window server"]
fn pages_load_files_from_protocol_handlers() {
  let _windows = window_lock();
  let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
  let clip = root.join("tests/media/long.mp4");
  let font = root.join("tests/fonts/test.woff2");
  let main = format!(
    r##"
      const {{ app, BrowserWindow, protocol, net, session }} = __omapp, {{ pathToFileURL }} = __omapp.url;
      protocol.registerSchemesAsPrivileged([{{ scheme: 'test-api', privileges: {{ supportFetchAPI: true }} }}]);
      protocol.registerSchemesAsPrivileged([{{ scheme: 'test-media', privileges: {{ standard: true, secure: true, stream: true }} }}, {{ scheme: 'app', privileges: {{ standard: true }} }}, {{ scheme: 'test-api', privileges: {{ supportFetchAPI: true }} }}]);
      const fail = what => {{ console.error('PROTOCOL_FAIL ' + what); process.exit(2); }};
      app.whenReady().then(async () => {{
        setTimeout(() => fail('timeout'), 20000);
        const win = new BrowserWindow({{ width: 400, height: 268, show: false, focusable: false }});
        const wait = ms => new Promise(resolve => setTimeout(resolve, ms)), run = code => win.webContents.executeJavaScript(code);
        const appears = async (look, done, what) => {{
          for (const end = Date.now() + 5000; ; await wait(20)) {{
            await win.webContents.capturePage({{ x: 0, y: 0, width: 1, height: 1 }});
            const value = await look();
            if (done(value)) return value;
            if (Date.now() > end) fail(what + ': ' + value);
          }}
        }};
        const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M/wHwAEBgIApD5fRAAAAABJRU5ErkJggg==', 'base64');
        const log = [], ranges = [], waves = [];
        let canceled = 0, served = 0, made = 0;
        const waveHeader = Buffer.alloc(44);
        waveHeader.write('RIFF'); waveHeader.writeUInt32LE(100e6 - 8, 4); waveHeader.write('WAVEfmt ', 8); waveHeader.writeUInt32LE(16, 16);
        waveHeader.writeUInt16LE(1, 20); waveHeader.writeUInt16LE(1, 22); waveHeader.writeUInt32LE(8000, 24); waveHeader.writeUInt32LE(16000, 28);
        waveHeader.writeUInt16LE(2, 32); waveHeader.writeUInt16LE(16, 34); waveHeader.write('data', 36); waveHeader.writeUInt32LE(100e6 - 44, 40);
        if (session.defaultSession.protocol !== protocol) fail('session.protocol');
        protocol.handle('test-media', async request => {{
          const url = new URL(request.url);
          log.push(url.pathname);
          if (url.pathname === '/clip') {{ ranges.push(request.headers.get('range')); return net.fetch(pathToFileURL({clip:?}).href, {{ headers: request.headers }}); }}
          if (url.pathname === '/wave') {{
            waves.push(request.headers.get('range'));
            let at = Number(/\d+/.exec(waves.at(-1))[0]);
            return new Response(new ReadableStream({{ pull(controller) {{
              const chunk = new Uint8Array(Math.min(1 << 16, 100e6 - at));
              if (!chunk.length) return controller.close();
              if (at < 44) chunk.set(waveHeader.subarray(at));
              at += chunk.length; made += chunk.length; controller.enqueue(chunk);
            }} }}), {{ status: 206, headers: {{ 'content-range': `bytes ${{at}}-${{100e6 - 1}}/${{100e6}}` }} }});
          }}
          if (url.pathname === '/font') return net.fetch(pathToFileURL({font:?}).href);
          if (url.pathname === '/image') return new Response(png, {{ headers: {{ 'content-type': 'image/png' }} }});
          if (url.pathname === '/moved') return Response.redirect('test-media://host/image');
          if (url.pathname === '/sheet') return new Response('#styled {{ width: 123px }}');
          if (url.pathname === '/missing') return new Response(png, {{ status: 404 }});
          if (url.pathname === '/throws') throw new Error('secret of main');
          if (url.pathname === '/nothing') return;
          if (url.pathname === '/never') return new Promise((resolve, reject) => request.signal.addEventListener('abort', () => {{ canceled++; reject(request.signal.reason); }}));
          if (url.pathname === '/endless') return new Response(new ReadableStream({{ pull(controller) {{ served += 1 << 16; controller.enqueue(new Uint8Array(1 << 16)); }}, cancel() {{ canceled++; }} }}));
        }});
        protocol.handle('app', () => fail('omapp loads the files of the bundle itself'));
        protocol.handle('test-api', async request => new Response([request.method, request.headers.get('x-test'), await request.text(), request.url].join('|'), {{ status: 201, headers: {{ 'x-reply': 'yes', 'content-type': 'text/plain' }} }}));
        await win.loadFile('app:///index.html');
        const check = async (name, code, expected) => {{
          const value = JSON.stringify(await run(code));
          if (value !== JSON.stringify(expected)) fail(name + ': ' + value);
        }};
        await run(`globalThis.image = (name, set = 'src') => new Promise(resolve => {{ const image = new Image(); image.onload = () => resolve([image.naturalWidth, image.naturalHeight]); image.onerror = () => resolve('error'); image[set] = name; }}); 1`);
        await check('image', `Promise.all(['/image', '/moved', '/missing', '/throws', '/nothing'].map(path => image('test-media://host' + path)))`, [[1, 1], [1, 1], 'error', 'error', 'error']);
        await check('srcset', `image('test-media://host/image 1x', 'srcset')`, [1, 1]);
        await check('no handler', `image('test-none://host/image')`, 'error');
        await check('fetch without supportFetchAPI', `fetch('test-media://host/image').then(() => 'loaded', error => error.name)`, 'TypeError');
        await check('fetch', `fetch('test-api://host/a?b#c', {{ method: 'POST', headers: {{ 'x-test': '1' }}, body: 'data' }}).then(async r => [r.status, r.headers.get('x-reply'), r.url, await r.text()])`, [201, 'yes', 'test-api://host/a?b', 'POST|1|data|test-api://host/a?b']);
        await check('XMLHttpRequest', `new Promise(resolve => {{ const xhr = new XMLHttpRequest(); xhr.onloadend = () => resolve([xhr.status, xhr.responseText]); xhr.open('GET', 'test-api://host/x'); xhr.send(); }})`, [201, 'GET|||test-api://host/x']);
        await check('standard URL', `[new URL('test-media://HOST/a/../b').href, new URL('test-media://host').origin, new URL('test-api://host/x').origin]`, ['test-media://host/b', 'test-media://host', 'null']);
        await check('FontFace', `(async () => {{ const face = new FontFace('Custom', 'url(test-media://host/font)'); await face.load(); return face.status; }})()`, 'loaded');
        await check('font error', `new FontFace('Bad', 'url(test-media://host/missing)').load().then(() => 'loaded', () => 'failed')`, 'failed');
        await appears(() => run(`[...document.fonts].find(face => face.family.includes('Rule'))?.status`), status => status === 'loaded', '@font-face');
        await appears(async () => (await win.webContents.capturePage({{ x: 5, y: 5, width: 1, height: 1 }})).toBitmap().subarray(0, 3).join(), color => color !== '255,255,255', 'background');
        await check('stylesheet', `new Promise(resolve => {{ const link = document.createElement('link'); link.rel = 'stylesheet'; link.href = 'test-media://host/sheet'; link.onload = () => resolve(document.getElementById('styled').offsetWidth); link.onerror = () => resolve('error'); document.head.append(link); }})`, 123);
        // An abort and a body that nobody reads reach the handler.
        await run(`globalThis.stuck = image('test-media://host/never'); globalThis.video = document.createElement('video'); video.muted = true; video.src = 'test-media://host/endless'; document.body.append(video); 1`);
        await wait(300);
        const read = served;
        await wait(200);
        if (!read || read > 64 << 20) fail('read-ahead ' + read);
        await run(`video.removeAttribute('src'); video.load(); 1`);
        await appears(() => canceled, count => count === 1, 'the end of a body');
        await run(`globalThis.clip = document.createElement('video'); clip.muted = true; clip.preload = 'auto'; clip.src = 'test-media://host/clip'; document.body.append(clip); 1`);
        const duration = await appears(() => run('clip.readyState >= 2 && clip.duration'), Boolean, 'video');
        await run(`clip.onseeked = () => globalThis.seeked = clip.currentTime; clip.currentTime = ${{duration * 0.8}}; 1`);
        const seeked = await appears(() => run('globalThis.seeked'), Boolean, 'seek');
        if (Math.abs(seeked - duration * 0.8) > 0.5) fail('seeked to ' + seeked);
        if (ranges[0] !== 'bytes=0-') fail('ranges ' + ranges);
        // A seek in a file of 100 MB asks for the bytes there, and main makes only what the player reads.
        await run(`globalThis.long = new Audio('test-media://host/wave'); long.muted = true; long.preload = 'auto'; long.onseeked = () => globalThis.sought = long.currentTime; 1`);
        const length = await appears(() => run('long.readyState >= 2 && long.duration'), Boolean, 'audio');
        await run(`long.currentTime = ${{length * 0.9}}; 1`);
        await appears(() => run('globalThis.sought'), time => Math.abs(time - length * 0.9) < 1, 'far seek');
        const starts = waves.map(range => Number(/^bytes=(\d+)-$/.exec(range)[1]));
        if (starts[0] !== 0 || !starts.some(start => Math.abs(start - 90e6) < 2e6) || made > 50e6) fail('wave ranges ' + waves + ' ' + made);
        console.log('RANGES ' + [read, waves.join(), made].join(' '));
        await check('media error', `new Promise(resolve => {{ const video = document.createElement('video'); video.muted = true; video.onerror = () => resolve(video.error.code); video.src = 'test-media://host/missing'; }})`, 4);
        // A window that closes drops its requests.
        const other = new BrowserWindow({{ show: false, focusable: false }});
        await other.loadFile('app:///index.html');
        other.webContents.executeJavaScript(`new Image().src = 'test-media://host/never'; 1`);
        await appears(() => log.filter(path => path === '/never').length, count => count === 2, 'the request');
        other.destroy();
        await appears(() => canceled, count => count === 2, 'the end of a request');
        protocol.unhandle('test-media');
        await check('app URLs', `[location.href, new URL('b.png', location.href).href]`, ['app:///index.html', 'app:///b.png']);
        await check('app files', `image('app:///b.png')`, 'error');
        await check('unhandle', `image('test-media://host/image')`, 'error');
        console.log('PROTOCOL_OK'); app.quit();
      }}).catch(error => fail(error.stack));
    "##
  );
  let page = "<style>@font-face{font-family:Rule;src:url(test-media://host/font)}#box{width:20px;height:20px;background:url(test-media://host/image)}#styled{font-family:Rule}</style><body style='margin:0;background:#fff'><div id=box></div><div id=styled>text</div></body>";
  let output = run_window_bundle(&main, page, r#"{"features":["media"]}"#, false);
  let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && text.contains("PROTOCOL_OK"),
    "{text}"
  );
}

#[test]
#[ignore = "requires a window server"]
fn send_input_event_reaches_the_page_as_real_input() {
  let _windows = window_lock();
  let main = r#"
        const { app, BrowserWindow } = __omapp;
        const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
        app.whenReady().then(async () => {
            setTimeout(() => process.exit(3), 8000);
            const win = new BrowserWindow({ width: 300, height: 200, show: false });
            await win.loadFile('app:///index.html');
            await sleep(200);
            const send = event => win.webContents.sendInputEvent(event);
            send({ type: 'mouseDown', x: 20, y: 15, button: 'left', clickCount: 1 });
            send({ type: 'mouseUp', x: 20, y: 15, button: 'left', clickCount: 1 });
            for (const type of ['keyDown', 'char', 'keyUp']) send({ type, keyCode: 'a' });
            send({ type: 'keyDown', keyCode: 'Backspace' });
            for (const type of ['keyDown', 'char', 'keyUp']) send({ type, keyCode: 'B', modifiers: ['shift'] });
            await sleep(300);
            const result = await win.webContents.executeJavaScript('log.join() + "|" + document.querySelector("input").value');
            if (result !== 'mousedown,mouseup,click,keydown:a,keyup:a,keydown:Backspace,keydown:B,keyup:B|B') throw Error('Input ' + result);
            console.log('SEND_INPUT_OK'); app.quit();
        });
    "#;
  let output = run_window_test(
    main,
    "<body style='margin:0'><input style='width:200px;height:30px'><script>globalThis.log = []; for (const name of ['mousedown', 'mouseup', 'click', 'keydown', 'keyup']) addEventListener(name, event => log.push(name + (event.key ? ':' + event.key : '')));</script></body>",
  );
  let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && text.contains("SEND_INPUT_OK"),
    "{text}"
  );
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires the macOS window server"]
fn interactive_focus_moves_the_keyboard_to_a_native_text_field_and_back() {
  let _windows = window_lock();
  let main = r#"
        const { app, BrowserWindow } = __omapp;
        const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
        app.whenReady().then(async () => {
            setTimeout(() => process.exit(3), 8000);
            // A hidden window draws no frames, so its controls would not follow the focus of the page.
            const win = new BrowserWindow({ width: 300, height: 200 });
            await win.loadFile('app:///index.html');
            await sleep(200);
            const run = code => win.webContents.executeJavaScript(code);
            const type = async key => { for (const type of ['keyDown', 'char', 'keyUp']) win.webContents.sendInputEvent({ type, keyCode: key }); await sleep(200); };
            const read = 'document.querySelector("input").value + "|" + keys.join()';
            await type('x');
            await run('document.querySelector("input").focus()');
            await sleep(100);
            await type('y');
            const typed = await run(read);
            await run('document.querySelector("input").blur()');
            await sleep(100);
            await type('z');
            const after = await run(read);
            if (typed !== 'y|x' || after !== 'y|x,z') throw Error('Focus ' + typed + ' ' + after);
            console.log('NATIVE_FOCUS_OK'); app.quit();
        });
    "#;
  let output = run_foreground(
    main,
    "<body style='margin:0'><input style='appearance:system;width:200px;height:24px'><script>globalThis.keys = []; addEventListener('keydown', event => keys.push(event.key));</script></body>",
  );
  let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && text.contains("NATIVE_FOCUS_OK"),
    "{text}"
  );
}

#[test]
#[cfg(unix)]
#[ignore = "requires a window server, which is X11 on Linux"]
fn interactive_pages_copy_and_paste_html_and_custom_types_through_the_system_clipboard() {
  let _windows = window_lock();
  let main = r#"
        const { app, BrowserWindow, clipboard } = __omapp;
        const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
        app.whenReady().then(async () => {
            setTimeout(() => process.exit(3), 8000);
            const old = clipboard.readText();
            try {
                const win = new BrowserWindow({ width: 300, height: 200, show: false });
                await win.loadFile('app:///index.html');
                clipboard.write({ text: 'plain', html: '<b onclick="x()">bold</b><script>globalThis.ran = 1</script>' });
                win.webContents.paste();
                await sleep(100);
                const pasted = await win.webContents.executeJavaScript('JSON.stringify([log, document.querySelector("div").innerHTML, !!globalThis.ran])');
                if (pasted !== '[["text/plain,text/html",""],"<b>bold</b>",false]') throw Error('Paste ' + pasted);
                await win.webContents.executeJavaScript('getSelection().selectAllChildren(document.querySelector("div")), 1');
                win.webContents.copy();
                await sleep(100);
                if (clipboard.readText() !== 'bold' || !clipboard.readHTML().includes('<b>bold</b>')) throw Error('Copy ' + clipboard.readHTML());
                await win.webContents.executeJavaScript('addEventListener("copy", event => { event.clipboardData.setData("application/x-app", "custom"); event.preventDefault(); }), 1');
                win.webContents.copy();
                await sleep(100);
                if (clipboard.readBuffer('application/x-app').toString() !== 'custom') throw Error('Custom copy');
                win.webContents.paste();
                await sleep(100);
                const custom = await win.webContents.executeJavaScript('JSON.stringify(log.slice(2))');
                if (custom !== '["application/x-app","custom"]') throw Error('Custom paste ' + custom);
                if (process.platform === 'darwin') {
                    const [port, token] = __omapp.fs.readFileSync(process.env.OMAPP_DEVTOOLS_MCP_FILE, 'utf8').split(' ');
                    const tool = async args => {
                        const body = JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name: 'clipboard', arguments: args } });
                        const { result } = await fetch(`http://127.0.0.1:${port}/${token}/mcp`, { method: 'POST', body }).then(r => r.json());
                        return result.content[0].text;
                    };
                    if (await tool({ text: 'devtools clip' }) !== 'Written' || await tool({}) !== 'devtools clip') throw Error('Devtools clipboard');
                }
                console.log('CLIPBOARD_OK');
            } finally {
                clipboard.writeText(old);
            }
            app.quit();
        });
    "#;
  let output = run_window_test(
    main,
    "<body><div contenteditable></div><script>globalThis.log = []; const div = document.querySelector('div'); div.focus(); addEventListener('paste', event => log.push(event.clipboardData.types.join(), event.clipboardData.getData('application/x-app')));</script></body>",
  );
  let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && text.contains("CLIPBOARD_OK"),
    "{text}"
  );
}

#[test]
#[cfg(unix)]
#[ignore = "requires a window server"]
fn native_captures_repeat_and_timer_errors_keep_the_app() {
  let _windows = window_lock();
  let capture = r#"
        const { app, BrowserWindow } = __omapp;
        app.whenReady().then(async () => {
            setTimeout(() => process.exit(3), 8000);
            const win = new BrowserWindow({ width: 300, height: 200, show: false });
            await win.loadFile('app:///index.html');
            for (let i = 0; i < 4; i++) if ((await win.webContents.capturePage()).isEmpty()) throw Error('empty capture');
            console.log('CAPTURE_OK'); app.quit();
        });
    "#;
  let timer = "__omapp.app.whenReady().then(() => { new __omapp.BrowserWindow({ show: false }); setTimeout(() => { throw Error('ERROR_IN_TIMER'); }, 50); setTimeout(() => { console.log('WENT_ON'); __omapp.app.quit(); }, 200); });";
  for (main, marker) in [(capture, "CAPTURE_OK"), (timer, "ERROR_IN_TIMER")] {
    let output = run_window_test(main, "<body style='background:red'>x</body>");
    let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert!(
      output.status.success()
        && text.contains(marker)
        && (main == capture || text.contains("WENT_ON")),
      "{:?} {text}",
      output.status
    );
  }
}

#[test]
#[ignore = "requires a window server"]
fn closing_a_loading_window_keeps_the_app() {
  let _windows = window_lock();
  // The big value makes the bridge sync of the page slow, so a close can stop it.
  let page = "<script type='preload'>__omapp.contextBridge.exposeInMainWorld('big', Array.from({length: 1500000}, (_, i) => ({i, s: 'x' + i})))</script><script>for (const end = Date.now() + 300; Date.now() < end;);</script><body>x</body>";
  let common = r#"
        const { app, BrowserWindow } = __omapp;
        const closeLoading = async delay => {
            const win = new BrowserWindow({ width: 200, height: 150, show: false });
            const load = win.loadFile('app:///index.html').then(() => 'resolved', error => error.code);
            const closed = new Promise(resolve => win.once('closed', resolve));
            if (delay < 0) win.close(); else setTimeout(() => win.close(), delay);
            await closed;
            const result = await load;
            if (result !== 'ERR_ABORTED' && (delay <= 0 || result !== 'resolved')) throw Error('Load settled with ' + result);
        };
        const run = async () => {
            setTimeout(() => process.exit(3), 11000);
            for (const delay of [-1, 0, 25, 50, 75, 100, 125, 150, 175, 200, 250, 300, 350]) await closeLoading(delay);
            new BrowserWindow({ show: false }).loadFile('app:///index.html');
        };
    "#;
  let others = r#"
        app.whenReady().then(async () => {
            const other = new BrowserWindow({ width: 200, height: 150, show: false });
            await run();
            if (other.isDestroyed()) throw Error('Other window is gone');
            console.log('CLOSE_LOADING_OK'); app.quit();
        });
    "#;
  let listener = r#"
        app.on('window-all-closed', () => {});
        app.whenReady().then(async () => {
            await run();
            console.log('CLOSE_LOADING_OK'); app.quit();
        });
    "#;
  for main in [others, listener] {
    let output = run_window_test(&format!("{common}{main}"), page);
    let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert!(
      output.status.success() && text.contains("CLOSE_LOADING_OK"),
      "{:?} {text}",
      output.status
    );
  }
}

#[test]
#[ignore = "requires a window server"]
fn animation_end_handlers_run_before_the_final_frame() {
  let _windows = window_lock();
  use base64::Engine;

  let main = r#"
        const { app, BrowserWindow } = __omapp;
        app.whenReady().then(async () => {
            const win = new BrowserWindow({ width: 300, height: 200, show: false });
            await win.loadFile('app:///index.html');
            await win.webContents.capturePage();
            await win.webContents.executeJavaScript("document.querySelector('div').style.animation = 'exit .3s linear'");
            // The animation starts after its first frame, which can take long. So the loop runs until 200 ms after
            // the box is gone.
            let gone = 0;
            for (const limit = Date.now() + 5000; Date.now() < (gone || limit);) {
                const image = await win.webContents.capturePage({ x: 40, y: 40, width: 1, height: 1 });
                if (!gone && image.toBitmap()[1] === 255) gone = Date.now() + 200;
                console.log('FRAME ' + Buffer.from(image.toPNG()).toString('base64'));
            }
            console.log('ANIMATION_PAINT_OK'); app.quit();
        });
    "#;
  let page = r#"
        <style>
            body { margin:0; background:lime; }
            div { width:100px; height:100px; background:red; }
            @keyframes exit { to { opacity:0; transform:scale(.95); } }
        </style>
        <div></div>
        <script>
            const box = document.querySelector('div');
            box.addEventListener('animationend', () => queueMicrotask(() => box.remove()));
        </script>
    "#;
  let output = run_window_test(main, page);
  let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && text.contains("ANIMATION_PAINT_OK"),
    "{text}"
  );
  let red: Vec<_> = text
    .lines()
    .filter_map(|line| line.strip_prefix("FRAME "))
    .map(|encoded| {
      let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .unwrap();
      image::load_from_memory(&bytes)
        .unwrap()
        .to_rgba8()
        .get_pixel(0, 0)[0]
    })
    .collect();
  assert!(red.len() >= 10, "{text}");
  assert!(red.iter().any(|&value| value > 0 && value < 250), "{red:?}");
  assert_eq!(red.last(), Some(&0), "{red:?}");
  assert!(
    red
      .windows(2)
      .all(|pair| pair[1] <= pair[0].saturating_add(2)),
    "The closing popup flashed: {red:?}"
  );
}

#[test]
#[ignore = "requires a window server"]
fn textarea_content_sizing_follows_text_and_constraints() {
  let _windows = window_lock();
  let main = r#"
        const { app, BrowserWindow, ipcMain } = __omapp;
        let finished = false;
        ipcMain.on('done', () => { finished = true; console.log('FIELD_SIZING_OK'); app.quit(); });
        app.whenReady().then(async () => {
            const win = new BrowserWindow({ width: 600, height: 500, show: false, focusable: false });
            await win.loadFile('app:///index.html');
            while (!finished) await win.webContents.capturePage({ x: 0, y: 0, width: 1, height: 1 });
        });
    "#;
  let page = r#"
        <style>
            textarea { display:block; font:16px/20px monospace; padding:6px; border:1px solid; width:200px; box-sizing:border-box; }
            #content { field-sizing:content; }
            section { display:flex; width:240px; }
            section textarea { field-sizing:content; width:100%; }
            aside { width:32px; flex-shrink:0; }
            main { display:grid; grid-template-columns:200px; }
            main textarea { field-sizing:content; width:100%; }
        </style>
        <textarea id=content rows=8 placeholder='Add a comment'></textarea>
        <textarea id=fixed rows=2></textarea>
        <section><aside></aside><textarea id=flex rows=2 placeholder='Add a comment'></textarea></section>
        <main><textarea rows=8>one
two
three</textarea></main>
        <script type='preload'>__omapp.contextBridge.exposeInMainWorld('done', () => __omapp.ipcRenderer.send('done'));</script>
        <script>
            const frame = () => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
            const field = document.getElementById('content');
            const height = element => element.getBoundingClientRect().height;
            const check = (actual, expected, label) => { if (Math.abs(actual - expected) > 1) throw Error(`${label}: ${actual}, expected ${expected}`); };
            setTimeout(async () => {
                check(height(field), 34, 'placeholder ignores rows');
                check(height(document.getElementById('fixed')), 54, 'fixed keeps rows');
                check(height(document.getElementById('flex')), 34, 'flex percentage width');
                check(height(document.querySelector('main')), 74, 'grid content height');
                field.value = 'one\ntwo\nthree'; await frame();
                check(height(field), 74, 'multiline value');
                field.value = 'word '.repeat(20); await frame();
                if (height(field) <= 74) throw Error('text does not wrap');
                field.style.maxHeight = '64px'; await frame();
                check(height(field), 64, 'maximum height');
                field.style.height = '44px'; await frame();
                check(height(field), 44, 'explicit height');
                field.style.height = ''; field.style.maxHeight = ''; field.value = ''; await frame();
                check(height(field), 34, 'shrinks to placeholder');
                field.removeAttribute('placeholder'); await frame();
                check(height(field), 34, 'empty line');
                field.style.minHeight = '80px'; await frame();
                check(height(field), 80, 'minimum height');
                done();
            }, 200);
        </script>
    "#;
  let output = run_window_test(main, page);
  let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && text.contains("FIELD_SIZING_OK"),
    "{text}"
  );
}

#[test]
#[ignore = "requires a window server"]
fn interactive_layout_callbacks_can_request_the_next_frame() {
  let _windows = window_lock();
  let main = r#"
        const { app, BrowserWindow, ipcMain } = __omapp;
        ipcMain.on('done', () => { console.log('FRAME_OK'); app.quit(); });
        app.whenReady().then(() => {
            new BrowserWindow({ width: 280, height: 120, focusable: false }).loadFile('app:///index.html');
        });
    "#;
  let page = r#"
        <body><div style='height:10px'></div>
        <script type='preload'>__omapp.contextBridge.exposeInMainWorld('done', () => __omapp.ipcRenderer.send('done'));</script>
        <script>
            const box = document.querySelector('div');
            let frames = 0;
            const observer = new ResizeObserver(() => requestAnimationFrame(() => {
                if (++frames === 4) done();
                else box.style.height = (20 + frames) + 'px';
            }));
            setTimeout(() => { observer.observe(box); box.style.height = '20px'; }, 300);
        </script>
    "#;
  let output = run_window_test(main, page);
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert!(String::from_utf8_lossy(&output.stdout).contains("FRAME_OK"));
}

#[test]
#[cfg(unix)]
#[ignore = "requires a window server"]
fn native_theme_updates_hidden_renderers_and_cached_styles() {
  let _windows = window_lock();
  let main = r#"
        const { app, BrowserWindow, ipcMain, nativeTheme } = __omapp;
        nativeTheme.themeSource = 'dark';
        let reports = 0;
        const updates = [];
        const finish = () => {
            if (reports !== 3 || !updates.includes(false) || updates.at(-1) !== true) return;
            nativeTheme.themeSource = 'system';
            console.log('NATIVE_THEME_OK'); app.quit();
        };
        nativeTheme.on('updated', () => { updates.push(nativeTheme.shouldUseDarkColors); finish(); });
        ipcMain.on('theme', (_, dark, light, color, changes) => {
            const expected = reports !== 1;
            if (dark !== expected || light === expected || color !== (expected ? 'rgb(255, 255, 255)' : 'rgb(0, 0, 0)') || changes !== reports)
                throw Error('Theme mismatch: ' + JSON.stringify({ dark, light, color, changes, reports }));
            reports++;
            if (reports < 3) setTimeout(() => { nativeTheme.themeSource = reports === 1 ? 'light' : 'dark'; }, 40);
            else finish();
        });
        app.whenReady().then(() => {
            new BrowserWindow({ show: false }).loadFile('app:///index.html');
            setTimeout(() => { throw Error('Theme notification did not wake the idle runtime: ' + JSON.stringify({ reports, updates })); }, 5000);
        });
    "#;
  let page = r#"
        <style>body { color: black } @media (prefers-color-scheme: dark) { body { color: white } }</style>
        <body>
        <script type='preload'>__omapp.contextBridge.exposeInMainWorld('report', (...args) => __omapp.ipcRenderer.send('theme', ...args));</script>
        <script>
            const dark = matchMedia('(prefers-color-scheme: dark)'), light = matchMedia('(prefers-color-scheme: light)');
            let changes = 0;
            dark.addEventListener('change', event => {
                if (event.matches !== dark.matches || event.media !== dark.media) throw Error('MediaQueryListEvent');
                report(dark.matches, light.matches, getComputedStyle(document.body).color, ++changes);
            });
            report(dark.matches, light.matches, getComputedStyle(document.body).color, changes);
        </script>
    "#;
  let output = run_window_test(main, page);
  let stdout = String::from_utf8_lossy(&output.stdout);
  let stderr = String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && stdout.contains("NATIVE_THEME_OK"),
    "{stdout}\n{stderr}"
  );
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires the macOS window server"]
fn interactive_native_browser_window_geometry_state_and_close() {
  let _windows = window_lock();
  use std::{
    io::Write,
    process::{Command, Stdio},
    time::{Duration, Instant},
  };
  let main = r#"
        const { app, BrowserWindow } = __omapp;
        const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
        const once = (win, name) => new Promise((resolve, reject) => { const timer = setTimeout(() => reject(Error('No ' + name + ' event')), 5000); win.once(name, () => { clearTimeout(timer); resolve(); }); });
        const expect = (ok, what) => { if (!ok) throw Error(what + ': ' + JSON.stringify([win.getBounds(), win.getContentBounds()])); };
        let win;
        app.on('window-all-closed', () => {});
        app.whenReady().then(async () => {
            setTimeout(() => { throw Error('Window test timed out'); }, 20000);
            win = new BrowserWindow({ x: 80, y: 90, width: 400, height: 300, minWidth: 200, minHeight: 150, show: false });
            win.load('<title>Native</title><body></body>');
            await once(win, 'ready-to-show');
            const bar = win.getSize()[1] - win.getContentSize()[1];
            expect(same(win.getBounds(), { x: 80, y: 90, width: 400, height: 300 }) && bar > 0 && !win.isVisible(), 'initial bounds');
            const focus = once(win, 'focus');
            win.show();
            await focus;
            expect(win.isVisible() && win.isFocused() && BrowserWindow.getFocusedWindow() === win, 'show');
            win.setBounds({ x: 120, y: 130, width: 500, height: 350 });
            await once(win, 'resized');
            expect(same(win.getBounds(), { x: 120, y: 130, width: 500, height: 350 }), 'setBounds');
            win.setContentSize(100, 100);
            await once(win, 'resized');
            expect(same(win.getSize(), [200, 150]), 'minimum size');
            const maximized = once(win, 'resized');
            win.maximize();
            await once(win, 'maximize');
            await maximized;
            expect(win.isMaximized() && win.getSize()[0] > 500, 'maximize');
            const restored = once(win, 'resized');
            win.unmaximize();
            await once(win, 'unmaximize');
            await restored;
            expect(!win.isMaximized() && same(win.getSize(), [200, 150]), 'unmaximize');
            win.minimize();
            await once(win, 'minimize');
            expect(win.isMinimized() && !win.isVisible(), 'minimize');
            win.restore();
            await once(win, 'restore');
            expect(!win.isMinimized() && win.isVisible(), 'restore');
            win.hide();
            await once(win, 'hide');
            win.show();
            await once(win, 'show');
            let closes = 0;
            win.on('close', event => { if (++closes === 1) event.preventDefault(); });
            win.close();
            await new Promise(resolve => setTimeout(resolve, 100));
            expect(!win.isDestroyed(), 'close prevented');
            win.close();
            await once(win, 'closed');
            console.log('BROWSER_WINDOW_OK');
            app.quit();
        });
    "#;
  let bundle = serde_json::json!({"files": [
        ["app.js", format!("$omappDefine({});", serde_json::json!({"id":0,"imports":[],"exports":[],"stars":[],"code":main}))],
    ], "pages": []});
  let mut child = Command::new(env!("CARGO_BIN_EXE_omapp-runtime"))
    .arg("--bundle-fd=0")
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
  child
    .stdin
    .take()
    .unwrap()
    .write_all(bundle.to_string().as_bytes())
    .unwrap();
  let deadline = Instant::now() + Duration::from_secs(25);
  while child.try_wait().unwrap().is_none() {
    if Instant::now() >= deadline {
      child.kill().unwrap();
      break;
    }
    std::thread::sleep(Duration::from_millis(50));
  }
  let output = child.wait_with_output().unwrap();
  let stdout = String::from_utf8_lossy(&output.stdout);
  let stderr = String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && stdout.contains("BROWSER_WINDOW_OK"),
    "{stdout}\n{stderr}"
  );
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires the macOS window server"]
fn interactive_native_browser_window_extras_and_child_windows() {
  let _windows = window_lock();
  use std::{
    io::Write,
    process::{Command, Stdio},
    time::{Duration, Instant},
  };
  let lister = r#"
        #import <Foundation/Foundation.h>
        #import <CoreGraphics/CoreGraphics.h>
        int main(int argc, char **argv) {
            NSArray *windows = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionAll, kCGNullWindowID));
            NSMutableArray *found = [NSMutableArray new];
            for (NSDictionary *window in windows) if ([window[(id)kCGWindowOwnerPID] intValue] == atoi(argv[1]) && [window[(id)kCGWindowLayer] intValue] == 0)
                [found addObject:@{ @"alpha": window[(id)kCGWindowAlpha], @"sharing": window[(id)kCGWindowSharingState], @"width": window[(id)kCGWindowBounds][@"Width"], @"height": window[(id)kCGWindowBounds][@"Height"] }];
            puts([[NSString alloc] initWithData:[NSJSONSerialization dataWithJSONObject:found options:0 error:nil] encoding:NSUTF8StringEncoding].UTF8String);
        }
    "#;
  let dir = tempfile::tempdir().unwrap();
  std::fs::write(dir.path().join("windows.m"), lister).unwrap();
  let binary = dir.path().join("windows");
  let result = Command::new("xcrun")
    .args([
      "clang",
      "-fobjc-arc",
      "-framework",
      "Foundation",
      "-framework",
      "CoreGraphics",
      "-o",
    ])
    .arg(&binary)
    .arg(dir.path().join("windows.m"))
    .output()
    .unwrap();
  assert!(
    result.status.success(),
    "{}",
    String::from_utf8_lossy(&result.stderr)
  );
  let main = r#"
        const { app, BrowserWindow, child_process } = __omapp;
        const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
        const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
        const once = (win, name) => new Promise((resolve, reject) => { const timer = setTimeout(() => reject(Error('No ' + name + ' event')), 5000); win.once(name, () => { clearTimeout(timer); resolve(); }); });
        const expect = (ok, what) => { if (!ok) throw Error(what); };
        const native = (width, height) => new Promise((resolve, reject) => child_process.execFile(process.env.OMAPP_WINDOW_LIST, [String(process.pid)], (error, stdout) => error ? reject(error) : resolve(JSON.parse(stdout).find(win => win.width === width && win.height === height))));
        const threw = call => { try { call(); return false; } catch { return true; } };
        app.on('window-all-closed', () => {});
        app.whenReady().then(async () => {
            setTimeout(() => { throw Error('Window test timed out'); }, 25000);
            const parent = new BrowserWindow({ x: 100, y: 100, width: 420, height: 320, opacity: 0.5, hasShadow: false, show: false });
            parent.load('<body></body>');
            await once(parent, 'ready-to-show');
            const focus = once(parent, 'focus');
            parent.show();
            await focus;
            await sleep(200);
            let info = await native(420, 320);
            expect(info && Math.abs(info.alpha - 0.5) < 0.01 && info.sharing !== 0 && !parent.hasShadow(), 'opacity option: ' + JSON.stringify(info));
            parent.setOpacity(2);
            parent.setContentProtection(true);
            parent.setVisibleOnAllWorkspaces(true, { skipTransformProcessType: true });
            await sleep(200);
            info = await native(420, 320);
            expect(info.alpha === 1 && info.sharing === 0 && parent.getOpacity() === 1 && parent.isContentProtected() && parent.isVisibleOnAllWorkspaces(), 'setters: ' + JSON.stringify(info));
            parent.setContentProtection(false);
            parent.setVisibleOnAllWorkspaces(false, { skipTransformProcessType: true });
            const normal = parent.getBounds(), resized = once(parent, 'resized');
            parent.maximize();
            await once(parent, 'maximize');
            await resized;
            expect(parent.isMaximized() && same(parent.getNormalBounds(), normal) && !same(parent.getBounds(), normal), 'normal bounds ' + JSON.stringify([normal, parent.getNormalBounds(), parent.getBounds()]));
            const restored = once(parent, 'resized');
            parent.unmaximize();
            await once(parent, 'unmaximize');
            await restored;
            expect(same(parent.getNormalBounds(), parent.getBounds()), 'normal bounds after restore');

            const child = new BrowserWindow({ parent, x: 150, y: 160, width: 200, height: 120, show: false });
            expect(child.getParentWindow() === parent && same(parent.getChildWindows(), [child]), 'child links');
            child.show();
            await once(child, 'show');
            const [x, y] = child.getPosition(), [left, top] = parent.getPosition();
            const moved = once(child, 'move');
            parent.setPosition(left + 40, top + 30);
            await moved;
            expect(same(child.getPosition(), [x + 40, y + 30]), 'child follows its parent: ' + JSON.stringify(child.getPosition()));
            // The window server moves children a moment after the parent, so a child detached at once can still follow.
            await sleep(300);
            child.setParentWindow(null);
            parent.setPosition(left, top);
            await once(parent, 'move');
            await sleep(100);
            expect(same(child.getPosition(), [x + 40, y + 30]) && !parent.getChildWindows().length, 'detached child stays: ' + JSON.stringify([x, y, child.getPosition(), parent.getPosition(), parent.getChildWindows().length]));

            const passive = new BrowserWindow({ x: 400, y: 300, width: 180, height: 110, focusable: false });
            await sleep(300);
            expect(passive.isVisible() && !passive.isFocused() && !passive.isFocusable(), 'focusable option');
            passive.setFocusable(true);
            const focused = once(passive, 'focus');
            passive.focus();
            await focused;

            for (const round of [1, 2]) {
                const sheet = new BrowserWindow({ parent, modal: true, width: 240, height: 140 - round, show: false });
                expect(sheet.isModal() && threw(() => sheet.setParentWindow(null)), 'modal');
                const shown = once(sheet, 'show');
                sheet.show();
                await shown;
                await sleep(400);
                const outer = parent.getBounds(), inner = sheet.getBounds();
                expect(Math.abs(inner.x + inner.width / 2 - (outer.x + outer.width / 2)) <= 1 && inner.y > outer.y, 'sheet ' + round + ' on its parent: ' + JSON.stringify([outer, inner]));
                sheet.close();
                await once(sheet, 'closed');
            }

            child.setParentWindow(parent);
            child.setIgnoreMouseEvents(true, { forward: true });
            child.setIgnoreMouseEvents(false);
            child.setAspectRatio(16 / 9, { width: 10, height: 0 });
            child.setAspectRatio(0);
            child.setProgressBar(0.5);
            child.setProgressBar(2);
            child.setProgressBar(-1);
            child.flashFrame(true);
            child.flashFrame(false);
            child.setSkipTaskbar(true);
            child.setMenu(null);
            child.removeMenu();
            expect(threw(() => child.setMenu({})) && threw(() => child.setParentWindow(child)), 'misc');
            const glass = new BrowserWindow({ width: 260, height: 160, vibrancy: 'sidebar', visualEffectState: 'active' });
            glass.load('<body>glass</body>');
            await once(glass, 'ready-to-show');
            glass.setVibrancy('under-window');
            glass.setVibrancy(null);
            glass.close();
            await once(glass, 'closed');
            parent.close();
            await once(parent, 'closed');
            expect(child.isDestroyed(), 'closing a parent closes its children');
            console.log('BROWSER_WINDOW_EXTRAS_OK');
            app.quit();
        });
    "#;
  let bundle = serde_json::json!({"files": [
        ["app.js", format!("$omappDefine({});", serde_json::json!({"id":0,"imports":[],"exports":[],"stars":[],"code":main}))],
    ], "pages": []});
  let mut child = Command::new(env!("CARGO_BIN_EXE_omapp-runtime"))
    .arg("--bundle-fd=0")
    .env("OMAPP_WINDOW_LIST", &binary)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
  child
    .stdin
    .take()
    .unwrap()
    .write_all(bundle.to_string().as_bytes())
    .unwrap();
  let deadline = Instant::now() + Duration::from_secs(30);
  while child.try_wait().unwrap().is_none() {
    if Instant::now() >= deadline {
      child.kill().unwrap();
      break;
    }
    std::thread::sleep(Duration::from_millis(50));
  }
  let output = child.wait_with_output().unwrap();
  let stdout = String::from_utf8_lossy(&output.stdout);
  let stderr = String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && stdout.contains("BROWSER_WINDOW_EXTRAS_OK"),
    "{stdout}\n{stderr}"
  );
}

#[test]
#[cfg(unix)]
#[ignore = "requires a window server"]
fn bundle_updates_swap_sheets_and_reload_only_the_named_pages() {
  let _windows = window_lock();
  use std::{
    io::{BufRead, Write},
    process::{Command, Stdio},
    time::{Duration, Instant},
  };
  let main = r#"
        const { app, BrowserWindow, ipcMain } = __omapp;
        app.setActivationPolicy?.('prohibited');
        ipcMain.on('report', (_, ...values) => console.log('REPORT ' + JSON.stringify(values)));
        app.whenReady().then(() => {
            new BrowserWindow({ show: false }).loadFile('app:///index.html');
            new BrowserWindow({ show: false }).loadFile('app:///other.html');
            new BrowserWindow({ show: false }).loadFile('app:///gone.html');
            setTimeout(() => process.exit(3), 20000);
        });
    "#;
  let preload = "<script type='preload'>__omapp.contextBridge.exposeInMainWorld('report', (...args) => __omapp.ipcRenderer.send('report', ...args));</script>";
  let index = format!(
    "<style>h1{{color:rgb(1,1,1)}}</style><link rel=stylesheet omapp-sheet='p{{color:rgb(2,2,2)}}'><h1>a</h1><p>b</p>{preload}\
        <script>const id = Math.random(); let last; setInterval(() => {{ const now = ['h1', 'p'].map(tag => getComputedStyle(document.querySelector(tag)).color).join(); if (now !== last) report('index', id, last = now); }}, 20);</script>"
  );
  let other = format!(
    "<b>one</b>{preload}<script>report('other', Math.random(), document.querySelector('b').textContent)</script>"
  );
  let gone = format!(
    "<style>b{{color:rgb(1,1,1)}}</style><b>x</b>{preload}<script>document.querySelector('style').remove(); report('gone', Math.random())</script>"
  );
  let doc = omapp_runtime::bundle::page(&index);
  let node = |tag: &str| doc.nodes.iter().position(|node| node.tag == tag).unwrap();
  let bundle = serde_json::json!({"files": [
        ["app.js", format!("$omappDefine({});", serde_json::json!({"id":0,"imports":[],"exports":[],"stars":[],"code":main}))],
        ["index.html", index],
        ["other.html", &other],
        ["gone.html", &gone],
    ], "pages": []});
  let mut child = Command::new(env!("CARGO_BIN_EXE_omapp-runtime"))
    .arg("--bundle-fd=0")
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
  let mut input = child.stdin.take().unwrap();
  writeln!(input, "{bundle}").unwrap();
  let (sender, reports) = std::sync::mpsc::channel();
  let stdout = child.stdout.take().unwrap();
  std::thread::spawn(move || {
    for line in std::io::BufReader::new(stdout)
      .lines()
      .map_while(Result::ok)
    {
      if let Some(report) = line.strip_prefix("REPORT ") {
        let _ = sender.send(serde_json::from_str::<serde_json::Value>(report).unwrap());
      }
    }
  });
  let deadline = Instant::now() + Duration::from_secs(15);
  let next = || {
    reports
      .recv_timeout(deadline.saturating_duration_since(Instant::now()))
      .unwrap_or_else(|_| panic!("Expected a report"))
  };
  let mut seen = std::collections::HashMap::new();
  while seen.len() < 3 {
    let report = next();
    seen.insert(report[0].as_str().unwrap().to_owned(), report);
  }
  assert_eq!(seen["index"][2], "rgb(1, 1, 1),rgb(2, 2, 2)");
  let update = serde_json::json!({"files": {}, "pages": {"index.html": [[node("style"), "h1{color:rgb(3,3,3)}"], [node("link"), "p{color:rgb(4,4,4)}"]]}});
  writeln!(input, "{update}").unwrap();
  let report = next();
  assert_eq!(report[0], "index");
  assert_eq!(report[1], seen["index"][1], "The page reloaded");
  assert_eq!(report[2], "rgb(3, 3, 3),rgb(4, 4, 4)");
  let end = other.len() - "<b>one".len();
  let update = serde_json::json!({"files": {"other.html": ["<b>".len(), end, "two", other.len()]}, "pages": {"other.html": "reload"}});
  writeln!(input, "{update}").unwrap();
  let report = next();
  assert_eq!(report[0], "other");
  assert_ne!(report[1], seen["other"][1]);
  assert_eq!(report[2], "two");
  assert!(
    reports.recv_timeout(Duration::from_millis(300)).is_err(),
    "Only the named page reloads"
  );
  let style = omapp_runtime::bundle::page(&gone)
    .nodes
    .iter()
    .position(|node| node.tag == "style")
    .unwrap();
  let update =
    serde_json::json!({"files": {}, "pages": {"gone.html": [[style, "b{color:rgb(2,2,2)}"]]}});
  writeln!(input, "{update}").unwrap();
  let report = next();
  assert_eq!(report[0], "gone");
  assert_ne!(
    report[1], seen["gone"][1],
    "A sheet that the page removed reloads the page"
  );
  child.kill().unwrap();
  let _ = child.wait();
}

#[test]
#[ignore = "requires a window server"]
fn late_window_states_keep_the_size_of_set_size() {
  let _windows = window_lock();
  let main = r#"
        const { app, BrowserWindow } = __omapp;
        app.whenReady().then(async () => {
            setTimeout(() => process.exit(3), 8000);
            const win = new BrowserWindow({ width: 300, height: 200, show: false });
            await win.loadFile('app:///index.html');
            for (let i = 1; i <= 40; i++) {
                win.setSize(300 + i * 4, 200);
                await new Promise(resolve => setImmediate(resolve));
                const [width] = win.getSize();
                if (width !== 300 + i * 4) throw Error(`getSize() gave ${width} after setSize(${300 + i * 4})`);
            }
            await new Promise(resolve => setTimeout(resolve, 100));
            if (win.getSize()[0] !== 460) throw Error('Final size ' + win.getSize());
            console.log('SIZE_OK'); app.quit();
        });
    "#;
  let output = run_window_test(main, "<body></body>");
  let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && text.contains("SIZE_OK"),
    "{text}"
  );
}

#[test]
#[cfg(unix)]
#[ignore = "requires a window server, which is X11 on Linux"]
fn session_data_works_without_a_web_view_and_stays_on_disk() {
  let _windows = window_lock();
  let common = r#"
        const { app, session, webContents } = __omapp;
        const cookies = session.defaultSession.cookies, url = 'https://omapp-session-test.example/';
        const names = async () => (await cookies.get({ url })).map(cookie => cookie.name).sort().join();
        const check = (ok, what) => { if (!ok) { console.error('SESSION_FAIL ' + what); process.exit(2); } };
        app.whenReady().then(async () => {
            setTimeout(() => process.exit(3), 8000);
    "#;
  // The first run writes with `flushStore()`, and the second run writes at quit.
  let first = r#"
            await session.defaultSession.clearStorageData();
            await cookies.set({ url, name: 'kept', value: '1', expirationDate: Date.now() / 1000 + 600 });
            await cookies.set({ url, name: 'gone', value: '2', expirationDate: Date.now() / 1000 + 600 });
            await cookies.remove(url, 'gone');
            check(await names() === 'kept', 'first run ' + await names());
            check(webContents.getAllWebContents().length === 0, 'web contents');
            await cookies.flushStore();
            console.log('SESSION_OK'); app.quit();
        });
    "#;
  let second = r#"
            check(await names() === 'kept', 'after flushStore() ' + await names());
            await cookies.set({ url, name: 'late', value: '3', expirationDate: Date.now() / 1000 + 600 });
            console.log('SESSION_OK'); app.quit();
        });
    "#;
  let third = r#"
            check(await names() === 'kept,late', 'after quit ' + await names());
            await session.defaultSession.clearStorageData();
            check(await names() === '', 'cleared ' + await names());
            console.log('SESSION_OK'); app.quit();
        });
    "#;
  for main in [first, second, third] {
    let output = run_window_test(&format!("{common}{main}"), "<body></body>");
    let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    assert!(
      output.status.success() && text.contains("SESSION_OK"),
      "{text}"
    );
  }
}

#[test]
fn public_electron_platform_behavior() {
  use omapp_runtime::{
    engine::{LightJs, Role},
    host::context::JsContext,
  };
  let engine = JsContext::new(LightJs::load().unwrap(), Default::default(), Role::Main).unwrap();
  engine
    .eval(include_str!("platform.js"), "platform")
    .unwrap();
  wait_for(&engine, "typeof platformResult !== 'undefined'");
  assert_eq!(
    engine
      .eval("globalThis.platformResult", "platform")
      .unwrap(),
    "ok"
  );
}

#[test]
fn platform_methods_use_the_target_dispatch() {
  use omapp_runtime::{
    engine::{LightJs, Role},
    host::context::JsContext,
  };
  let engine = JsContext::new(LightJs::load().unwrap(), Default::default(), Role::Main).unwrap();
  for (target, os) in [
    ("macos", "darwin"),
    ("windows", "win32"),
    ("linux", "linux"),
  ] {
    let platform = electron_platform::Platform::new(target);
    let source = platform.javascript(include_str!("../../js/electron/browser.js"));
    engine.eval(&source, "browser").unwrap();
    engine
      .eval(&format!("globalThis.testPlatform = '{os}'"), "platform")
      .unwrap();
    let result = engine.eval(r#"
      (() => { try {
        const calls = [];
        const shell = __omappNativeShell((name, value) => { calls.push(name); throw Error('Backend failure'); }, __omapp.events.EventEmitter, false, __omapp.nativeImage);
        const app = {};
        shell.bindApp(app, 'platform');
        if (('dock' in app) !== (testPlatform === 'darwin')) throw Error('Dock presence');
        const mac = testPlatform === 'darwin', windows = testPlatform === 'win32';
        const failing = run => { try { return run(); } catch (error) { if (error.message !== 'Backend failure') throw error; } };
        failing(() => shell.dialog.showErrorBox('x', 'y'));
        const response = failing(() => shell.dialog.showMessageBoxSync({ buttons: ['Delete', 'Cancel'] }));
        if (calls.join() !== 'native.dialog.message,native.dialog.message' || response !== undefined) throw Error(calls);
        if (windows) {
          calls.length = 0;
          for (const run of [() => shell.globalShortcut.register('A', () => {}), () => shell.screen.getCursorScreenPoint(), () => shell.screen.on('display-added', () => {}), () => shell.powerMonitor.on('resume', () => {}), () => shell.powerSaveBlocker.start('prevent-display-sleep'), () => shell.Menu.buildFromTemplate([{ label: 'A' }]).popup(), () => app.getLoginItemSettings(), () => shell.clipboard.readText(), () => shell.safeStorage.encryptString('x'), () => shell.shell.beep()]) failing(run);
          if (calls.join() !== 'native.shortcut.register,native.screen.cursor,native.screen.displays,native.power.init,native.power.block,native.menu.popup,native.app.loginItem,native.clipboard.readText,native.safeStorage.encrypt,native.shell.beep') throw Error('Windows ' + calls);
        }
        if (('setBadgeCount' in app) !== !windows) throw Error('Badge presence');
        if (!mac && !windows) {
          calls.length = 0;
          failing(() => app.setBadgeCount(2));
          if (calls.join() !== 'native.app.badge' || app.getBadgeCount() !== 0 || app.isEmojiPanelSupported()) throw Error('Badge ' + calls);
        }
        if (shell.Notification.isSupported() !== !windows) throw Error('Notification support');
        calls.length = 0;
        app.getPath = name => '/data/' + name;
        try { app.requestSingleInstanceLock(); } catch (error) { if (error.message !== 'Backend failure') throw error; }
        if (calls.join() !== 'native.app.singleInstance' || app.hasSingleInstanceLock()) throw Error('Native lock ' + calls);
        // Without a menu bar, the accelerators of the application menu run on key input.
        const ran = [], contents = { copy: () => ran.push('copy'), reload: () => ran.push('reload') }, win = { webContents: contents };
        let changed = 0;
        const keyApp = { isReady: () => false };
        shell.bindApp(keyApp, 'keys', () => win, () => changed++);
        calls.length = 0;
        shell.Menu.setApplicationMenu(shell.Menu.buildFromTemplate([
          { label: 'File', submenu: [{ label: 'Save', accelerator: 'CmdOrCtrl+Shift+S', click: (item, window, event) => ran.push(item.label + ':' + (window === win) + ':' + event.triggeredByAccelerator) }, { label: 'Off', accelerator: 'F5', enabled: false, click: () => ran.push('off') }] },
          { label: 'Edit', submenu: [{ role: 'copy' }, { role: 'reload' }, { label: 'Zoom', accelerator: 'Ctrl+Plus', click: () => ran.push('zoom') }] },
        ]));
        const key = (code, held = {}) => shell.accelerate({ type: 'keyDown', code, shift: false, control: false, alt: false, meta: false, ...held }, win);
        const pressed = [key('s', { control: true, shift: true }), key('s', { control: true }), key('f5'), key('c', { control: true }), key('r', { control: true }), key('+', { control: true }), shell.accelerate({ type: 'keyUp', code: 's', control: true, shift: true }, win)].join();
        const keysExpected = mac ? 'false,false,false,false,false,false,false|' : 'true,false,false,true,true,true,false|Save:true:true,copy,reload,zoom';
        if (pressed + '|' + ran.join() !== keysExpected || changed !== +!mac || shell.menuKeys() !== !mac) throw Error('Accelerators ' + pressed + '|' + ran.join() + ' ' + changed);
        return 'ok'; } catch (error) { return testPlatform + ': ' + error; }
      })();
    "#,"platform").unwrap();
    assert_eq!(result, "ok");
    let dispatch = platform.native_dispatch();
    assert_eq!(
      dispatch.contains(
        "\"power.thermal\" => (\"power.thermal\", Some(\"powerMonitor.getCurrentThermalState\"))"
      ),
      target == "linux"
    );
    let window = platform.javascript(include_str!("../../js/bootstrap.js"));
    assert!(!window.contains("__platform"));
    assert!(!window.contains("'setProgressBar'") && !window.contains("'flashFrame'"));
  }
}
