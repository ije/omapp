use super::*;
use crate::host::link::Target;

impl Desktop {
  fn js(&self) -> &JsContext {
    self.main.as_ref().unwrap().engine().unwrap()
  }

  fn command(&self, command: serde_json::Value) {
    let args = &command["args"];
    match crate::host::window::route(args).unwrap() {
      Target::Main => self.link.main(ToMain::Native(command)),
      Target::Window(id) => self.link.page(ToPage::Window(id, command)),
      Target::All => unreachable!(),
    }
  }

  fn commands(&self) -> Vec<serde_json::Value> {
    let mut commands = self.link.native_commands();
    for message in self.queue.take() {
      if let ToPage::Window(_, command) = &message {
        commands.push(command["args"].clone());
      }
      self.link.page(message);
    }
    commands
  }
}

fn app(code: &str, extra: &[(&str, &str)], root: std::path::PathBuf) -> Desktop {
  let mut files = BBTreeMap::from([(
    "app.js".into(),
    format!(
      "$omappDefine({});",
      serde_json::json!({"id":0,"imports":[],"exports":[],"stars":[],"code":code})
    ),
  )]);
  for (name, source) in extra {
    files.insert((*name).into(), (*source).into());
  }
  let mut desktop = Desktop::prepare(
    crate::bundle::Bundle {
      files,
      root,
      ..Default::default()
    },
    false,
    false,
  )
  .unwrap();
  desktop.js().eval("__omappEvent('ready')", "test").unwrap();
  desktop.pump(None, None).unwrap();
  desktop
}

#[test]
fn navigation_trust_and_optional_preloads() {
  let dir = tempfile::tempdir().unwrap();
  let (root, user) = (dir.path().join("app"), dir.path().join("user"));
  let page = "<script type='preload'>__omapp.ipcRenderer.send('pwned')</script><body>safe</body>";
  for directory in [&root, &user] {
    std::fs::create_dir(directory).unwrap();
    std::fs::write(directory.join("page.html"), page).unwrap();
  }
  let code = format!(
    "globalThis.pwned=0;__omapp.ipcMain.on('pwned',()=>pwned++);__omapp.app.whenReady().then(()=>{{globalThis.win=new __omapp.BrowserWindow();win.load({})}})",
    serde_json::json!(page)
  );
  let mut desktop = app(&code, &[("bundled.html", page)], root.clone());
  let step = |desktop: &mut Desktop, script: &str, preload: bool, pwned: &str| {
    if !script.is_empty() {
      desktop.js().eval(script, "test").unwrap();
      desktop.pump(None, None).unwrap();
    }
    desktop.js().tick().unwrap();
    assert_eq!(desktop.views[&1].preload.is_some(), preload, "{script}");
    assert_eq!(
      desktop.js().eval("pwned", "test").unwrap(),
      pwned,
      "{script}"
    );
  };
  step(&mut desktop, "", false, "0");
  desktop
    .js()
    .eval("win.webContents.send('unused',42)", "test")
    .unwrap();
  let url = url::Url::from_file_path(root.join("page.html")).unwrap();
  desktop.views[&1]
    .renderer
    .as_ref()
    .unwrap()
    .eval(
      &format!("location.href={}", serde_json::json!(url.as_str())),
      "test",
    )
    .unwrap();
  desktop.pump(None, None).unwrap();
  assert!(desktop.views[&1].dropped);
  step(&mut desktop, "", false, "0");
  let load = |path: &std::path::Path| format!("win.loadFile({})", serde_json::json!(path));
  step(&mut desktop, &load(&user.join("page.html")), false, "0");
  step(
    &mut desktop,
    &load(&root.join("../user/page.html")),
    false,
    "0",
  );
  step(&mut desktop, &load(&root.join("page.html")), true, "1");
  step(&mut desktop, "win.loadFile('page.html')", true, "2");
  assert_eq!(
    desktop.views[&1]
      .renderer
      .as_ref()
      .unwrap()
      .eval("location.href", "test")
      .unwrap(),
    url.as_str()
  );
  step(
    &mut desktop,
    "win.loadFile('app:///bundled.html')",
    true,
    "3",
  );
  step(&mut desktop, "win.reload()", true, "4");
  let renderer = desktop.views[&1].renderer.as_ref().unwrap();
  assert_eq!(
    renderer
      .eval("history.pushState(null, '', '/settings?tab=1#top'); [location.origin, location.href].join()", "test")
      .unwrap(),
    "app://app,app:///settings?tab=1#top"
  );
}

#[test]
fn loads_return_promises_and_failures_never_quit() {
  let code = r#"
        globalThis.log = [];
        __omapp.app.whenReady().then(() => {
            globalThis.win = new __omapp.BrowserWindow();
            for (const name of ['did-start-loading', 'did-start-navigation', 'did-navigate', 'page-title-updated', 'dom-ready', 'did-frame-finish-load', 'did-finish-load', 'did-stop-loading', 'did-fail-load', 'did-navigate-in-page', 'destroyed'])
                win.webContents.on(name, (event, ...args) => log.push(name + (/fail|navigat|title/.test(name) ? ':' + args.slice(0, 3).join(' ') : '')));
            win.on('ready-to-show', () => log.push('ready-to-show'));
            win.loadFile('missing.html').then(() => log.push('resolved'), error => log.push('rejected:' + [error.message, error.code, error.errno].join(' ')));
        });
    "#;
  let root = std::path::PathBuf::from(if cfg!(windows) { "C:/app" } else { "/app" });
  let missing = url::Url::from_file_path(root.join("missing.html")).unwrap();
  let mut desktop = app(code, &[], root);
  let eval = |desktop: &Desktop, script: &str| desktop.js().eval(script, "test").unwrap();
  assert!(!desktop.quit && desktop.views.contains_key(&1));
  assert_eq!(
    eval(&desktop, "log.join('|')"),
    format!(
      "did-start-loading|did-start-navigation:{missing} false true|did-fail-load:-6 ERR_FILE_NOT_FOUND {missing}|did-stop-loading|rejected:ERR_FILE_NOT_FOUND (-6) loading '{missing}' ERR_FILE_NOT_FOUND -6"
    )
  );
  // The order of Electron 45 for `loadURL()` two times, then `history.replaceState()`:
  // did-start-loading, did-start-navigation (first), did-start-navigation (second), ERR_ABORTED of the first,
  // did-navigate, dom-ready, did-frame-finish-load, did-finish-load, resolved, did-stop-loading,
  // did-start-loading, did-start-navigation (same document), did-navigate-in-page, did-stop-loading.
  eval(
    &desktop,
    "log.length = 0; win.load('<p>first</p>').catch(error => log.push(error.code)); win.load('<title>T</title><p>second</p>').then(() => log.push('resolved:' + win.webContents.getURL() + ':' + win.webContents.isLoading()))",
  );
  assert_eq!(
    eval(&desktop, "log.join('|')+':'+win.webContents.isLoading()"),
    "did-start-loading|did-start-navigation:app://app/ false true|did-start-navigation:app://app/ false true|ERR_ABORTED:true"
  );
  eval(&desktop, "log.length = 0");
  desktop.pump(None, None).unwrap();
  desktop.views[&1]
    .renderer
    .as_ref()
    .unwrap()
    .eval("history.replaceState(null, '', '#r')", "test")
    .unwrap();
  desktop.pump(None, None).unwrap();
  assert_eq!(
    eval(&desktop, "log.join('|')"),
    format!(
      "did-navigate:app://app/ 200 OK|page-title-updated:T true|dom-ready|did-frame-finish-load|did-finish-load|resolved:app://app/:false|did-stop-loading|ready-to-show|did-start-loading|did-start-navigation:app://app/#r true true|did-navigate-in-page:app://app/#r true {}|did-stop-loading",
      std::process::id()
    )
  );
  eval(
    &desktop,
    "globalThis.results = []; for (const code of ['document.title', 'new Promise(r => setTimeout(() => r({list: [1, 2]}), 0))', 'throw new TypeError(\"inner\")', 'undefined']) win.webContents.executeJavaScript(code).then(v => results.push(JSON.stringify(v) ?? 'undefined'), e => results.push('error:' + e.message)); win.webContents.executeJavaScript('[new Map([[1, 2]]), new Date(5), 7n, new Uint8Array([3])]').then(([map, date, big, bytes]) => globalThis.cloned = [map.get(1), date.getTime(), typeof big, bytes[0]].join())",
  );
  desktop.pump(None, None).unwrap();
  for engine in [desktop.js(), desktop.views[&1].renderer.as_deref().unwrap()] {
    engine.tick().unwrap();
  }
  desktop.pump(None, None).unwrap();
  assert_eq!(
    eval(&desktop, "results.join('|')"),
    r#""T"|error:inner|undefined|{"list":[1,2]}"#
  );
  assert_eq!(eval(&desktop, "cloned"), "2,5,bigint,3");
  assert!(
    desktop.views[&1]
      .renderer
      .as_ref()
      .unwrap()
      .eval("eval('1')", "test")
      .is_err(),
    "executeJavaScript must not unlock eval for the page"
  );
  assert!(
    eval(
      &desktop,
      "try { win.webContents.executeJavaScript('1'); win.load(1); 'ok' } catch (e) { e.message }"
    ) == "ok"
  );
  assert!(!desktop.quit);
}

#[test]
fn page_scripts_reject_when_their_page_goes_away() {
  let code = "__omapp.app.whenReady().then(()=>{globalThis.win=new __omapp.BrowserWindow();win.load('<p>a</p>');globalThis.log=[];globalThis.run=code=>win.webContents.executeJavaScript(code).then(value=>log.push(value),error=>log.push(error.message))})";
  let mut desktop = app(code, &[], std::path::PathBuf::new());
  desktop
    .js()
    .eval("run('new Promise(() => {})')", "test")
    .unwrap();
  desktop.pump(None, None).unwrap();
  desktop
    .js()
    .eval("win.reload();run('1 + 1')", "test")
    .unwrap();
  desktop.pump(None, None).unwrap();
  assert_eq!(
    desktop.js().eval("log.join('|')", "test").unwrap(),
    "The page navigated before the script ended|2"
  );
}

#[test]
fn page_scripts_that_navigate_resolve_with_their_value() {
  let code = "__omapp.app.whenReady().then(()=>{globalThis.win=new __omapp.BrowserWindow();win.loadFile('app:///page.html');globalThis.log=[];globalThis.run=code=>win.webContents.executeJavaScript(code).then(value=>log.push(value),error=>log.push(error.message))})";
  let mut desktop = app(
    code,
    &[("page.html", "<p>a</p>")],
    std::path::PathBuf::new(),
  );
  for (navigate, value) in [
    ("location.search = '?a'", "?a"),
    ("location.reload()", "undefined"),
  ] {
    for script in [
      format!("globalThis.mark = 1; String({navigate})"),
      "typeof mark".into(),
    ] {
      let script = serde_json::json!(script);
      desktop
        .js()
        .eval(&format!("run({script})"), "test")
        .unwrap();
      desktop.pump(None, None).unwrap();
    }
    assert_eq!(
      desktop
        .js()
        .eval("log.splice(0).join('|')", "test")
        .unwrap(),
      format!("{value}|undefined"),
      "{navigate}"
    );
  }
}

#[test]
fn fatal_errors_quit_with_a_failure_code() {
  let mut desktop = app("", &[], std::path::PathBuf::new());
  desktop.fail();
  assert!(desktop.quit && desktop.link.exit_code() == 1);
  desktop.link.quit(3);
  desktop.fail();
  assert_eq!(desktop.link.exit_code(), 3);
}

#[test]
fn destroy_is_synchronous_and_web_contents_are_real() {
  let code = r#"
        const {app, BrowserWindow, webContents} = __omapp;
        globalThis.log = [];
        app.on('window-all-closed', () => log.push('all-closed'));
        app.whenReady().then(() => {
            globalThis.win = new BrowserWindow();
            globalThis.other = new BrowserWindow();
            for (const name of ['close', 'closed']) win.on(name, () => log.push(name));
            win.webContents.on('destroyed', () => log.push('destroyed'));
            globalThis.ids = [win.id, win.webContents.id, other.webContents.id, webContents.fromId(other.webContents.id) === other.webContents, webContents.getAllWebContents().length, BrowserWindow.fromWebContents(win.webContents) === win].join();
            win.destroy();
            log.push(win.isDestroyed(), win.webContents.isDestroyed(), BrowserWindow.getAllWindows().length);
            for (const call of [() => win.setTitle('x'), () => win.close(), () => win.webContents.send('x'), () => win.loadFile('x.html')]) try { call(); log.push('no throw'); } catch (error) { log.push(error.message); }
            win.destroy();
        });
    "#;
  let desktop = app(code, &[], std::path::PathBuf::new());
  assert_eq!(
    desktop.js().eval("ids", "test").unwrap(),
    "1,1,2,true,2,true"
  );
  assert_eq!(
    desktop.js().eval("log.join('|')", "test").unwrap(),
    "destroyed|closed|true|true|1|Object has been destroyed|Object has been destroyed|Object has been destroyed|Object has been destroyed"
  );
  assert!(!desktop.views.contains_key(&1) && desktop.views.contains_key(&2));
  desktop.js().eval("other.destroy()", "test").unwrap();
  assert_eq!(
    desktop.js().eval("log.at(-1)", "test").unwrap(),
    "all-closed"
  );
}

#[test]
fn base_windows_have_no_page_and_browser_windows_extend_them() {
  let code = r#"
        const {app, BaseWindow, BrowserWindow, webContents} = __omapp;
        globalThis.log = [];
        app.on('browser-window-created', (_, win) => log.push('created:' + win.constructor.name));
        app.on('window-all-closed', () => log.push('all-closed'));
        app.whenReady().then(() => {
            globalThis.base = new BaseWindow({ width: 300, height: 200, title: 'Base' });
            globalThis.win = new BrowserWindow({ parent: base });
            base.on('closed', () => log.push('closed'));
            log.push('webContents' in base, typeof base.loadURL, win instanceof BaseWindow, base.getTitle(), win.getParentWindow() === base,
                BaseWindow.getAllWindows().length, BrowserWindow.getAllWindows().length, BrowserWindow.fromId(base.id), BaseWindow.fromId(win.id) === win,
                webContents.getAllWebContents().length, base.contentView.constructor.name);
            base.destroy();
        });
    "#;
  let desktop = app(code, &[], std::path::PathBuf::new());
  assert_eq!(
    desktop.js().eval("log.join('|')", "test").unwrap(),
    "created:BrowserWindow|false|undefined|true|Base|true|2|1||true|1|View|closed|all-closed"
  );
  // As in Electron, the child window closes with its parent.
  assert!(!desktop.views.contains_key(&1) && !desktop.views.contains_key(&2));
}

#[test]
fn page_navigation_stays_local_and_never_quits() {
  let dir = tempfile::tempdir().unwrap();
  let path = dir.path().join("page.html");
  std::fs::write(&path, "<script type='application/json'>{}</script><script type='text/javascript'>globalThis.ran=1</script><body>ok</body>").unwrap();
  let mut desktop = app(
    "__omapp.app.whenReady().then(()=>{globalThis.win=new __omapp.BrowserWindow();win.load('<body>first</body>')})",
    &[],
    std::path::PathBuf::new(),
  );
  let navigate = |desktop: &Desktop, url: &str| {
    desktop
      .host
      .borrow_mut()
      .call(Role::Renderer(1), "dom.navigate", serde_json::json!([url]))
  };
  for url in [
    "https://example.com/",
    "app:/../../x.html",
    "file://host/share/x.html",
  ] {
    navigate(&desktop, url).unwrap();
    desktop.pump(None, None).unwrap();
    let renderer = desktop.views[&1].renderer.clone().unwrap();
    assert_eq!(
      renderer.eval("document.body.textContent", "test").unwrap(),
      "first",
      "{url}"
    );
  }
  navigate(&desktop, "file:///missing/page.html").unwrap();
  desktop.pump(None, None).unwrap();
  assert!(!desktop.quit);
  let url = url::Url::from_file_path(&path).unwrap();
  navigate(&desktop, url.as_str()).unwrap();
  desktop.pump(None, None).unwrap();
  let renderer = desktop.views[&1].renderer.clone().unwrap();
  assert_eq!(renderer.eval("globalThis.ran", "test").unwrap(), "1");
  assert!(desktop.views[&1].preload.is_none());
}

#[test]
fn ignored_web_preferences_warn_once() {
  let desktop = app(
    "globalThis.warns=[];globalThis.console={...console,warn:text=>warns.push(text)};__omapp.app.whenReady().then(()=>{new __omapp.BrowserWindow({webPreferences:{nodeIntegration:undefined,sandbox:false,preload:null}});for(let i=0;i<2;i++)new __omapp.BrowserWindow({webPreferences:{nodeIntegration:true,contextIsolation:false,sandbox:true,preload:'/tmp/preload.js'}});new __omapp.BrowserWindow({webPreferences:{preload:'app:///script-0.js'}});for(let i=0;i<2;i++)new __omapp.BrowserWindow({type:'panel',simpleFullscreen:true,icon:__omapp.nativeImage.createEmpty(),webPreferences:{additionalArguments:['--a'],defaultFontSize:20,images:true,zoomFactor:2}})})",
    &[],
    std::path::PathBuf::new(),
  );
  let warns = desktop.js().eval("JSON.stringify(warns)", "test").unwrap();
  let warns: Vec<String> = serde_json::from_str(&warns).unwrap();
  assert_eq!(warns.len(), 6, "{warns:?}");
  assert!(
    warns[0].contains("nodeIntegration: true is ignored"),
    "{warns:?}"
  );
  assert!(
    warns[1].contains("contextIsolation: false is ignored"),
    "{warns:?}"
  );
  assert!(
    warns[2].contains("/tmp/preload.js does not run"),
    "{warns:?}"
  );
  assert_eq!(desktop.views[&4].script.as_deref(), Some("script-0.js"));
  assert!(
    warns[3].contains("defaultFontSize is not supported")
      && warns[4].contains("option type is not supported")
      && warns[5].contains("option simpleFullscreen is not supported"),
    "{warns:?}"
  );
  assert_eq!(
    desktop
      .js()
      .eval(
        "__omapp.BrowserWindow.getAllWindows().at(-1).webContents.getZoomFactor()",
        "test"
      )
      .unwrap(),
    "2"
  );
}

#[test]
fn pages_navigate_through_main_only_while_it_listens() {
  let mut desktop = app(
    "__omapp.app.whenReady().then(()=>{globalThis.win=new __omapp.BrowserWindow();win.load('<body>first</body>')})",
    &[],
    std::path::PathBuf::new(),
  );
  let mut step = |script: &str| {
    desktop.js().eval(script, "test").unwrap();
    desktop.pump(None, None).unwrap();
    desktop
      .host
      .borrow_mut()
      .call(
        Role::Renderer(1),
        "dom.navigate",
        serde_json::json!(["app:///x.html"]),
      )
      .unwrap();
    let action = desktop
      .commands()
      .into_iter()
      .find(|args| args[2] == "app:///x.html")
      .unwrap()[0]
      .clone();
    desktop.pump(None, None).unwrap();
    action
  };
  assert_eq!(step("0"), "loadFile");
  assert_eq!(
    step("win.webContents.on('will-navigate',()=>{})"),
    "navigate"
  );
  assert_eq!(
    step("win.webContents.removeAllListeners('will-navigate')"),
    "loadFile"
  );
}

#[test]
fn check_reports_page_script_errors() {
  for (script, fails) in [
    ("throw Error('page failure')", true),
    ("reportError(Error('page failure'))", true),
    (
      "queueMicrotask(() => { throw Error('page failure'); })",
      true,
    ),
    (
      "addEventListener('error', event => event.preventDefault()); reportError(Error('page failure'));",
      false,
    ),
    ("console.error('page failure')", false),
  ] {
    let files = BBTreeMap::from([(
      "app.js".into(),
      format!(
        "$omappDefine({});",
        serde_json::json!({"id":0,"imports":[],"exports":[],"stars":[],"code":format!("__omapp.app.whenReady().then(()=>new __omapp.BrowserWindow().load({}))", serde_json::json!(format!("<script>{script}</script>")))})
      ),
    )]);
    let result = Desktop::new(&files).unwrap().check();
    if fails {
      assert!(
        result
          .as_ref()
          .is_err_and(|error| error.to_string().contains("page failure")),
        "{script}: {result:?}"
      );
    } else {
      assert_eq!(result.unwrap(), 0, "{script}");
    }
  }
}

#[test]
fn window_errors_are_synchronous_and_closed_windows_are_ignored() {
  let code = "__omapp.app.whenReady().then(()=>{try{new __omapp.BrowserWindow({width:'wide'})}catch(e){globalThis.rejected=e.message}globalThis.win=new __omapp.BrowserWindow();win.close()})";
  let mut desktop = app(code, &[], std::path::PathBuf::new());
  assert_eq!(
    desktop
      .js()
      .eval(
        "rejected+':'+__omapp.BrowserWindow.getAllWindows().length+':'+win.isDestroyed()",
        "test"
      )
      .unwrap(),
    "Invalid BrowserWindow option width: \"wide\":0:true"
  );
  assert!(desktop.js().eval("win.show()", "test").is_err());
  desktop.command(serde_json::json!({"op":"window","args":["title",2,"stale"]}));
  desktop.pump(None, None).unwrap();
}

#[test]
fn pages_cannot_settle_other_windows_and_closed_errors_never_quit() {
  let code = r#"
        const {app, BrowserWindow} = __omapp;
        globalThis.log = [];
        process.on('uncaughtException', error => log.push(error.message));
        app.on('window-all-closed', () => log.push('all-closed'));
        app.whenReady().then(() => {
            globalThis.a = new BrowserWindow({title: 'a\ud83d'});
            globalThis.b = new BrowserWindow();
            a.load('<p>a</p>');
            b.load('<p>b</p>');
            a.on('closed', () => { throw new Error('closed failed'); });
        });
    "#;
  let mut desktop = app(code, &[], std::path::PathBuf::new());
  let eval = |desktop: &Desktop, script: &str| desktop.js().eval(script, "test").unwrap();
  eval(
    &desktop,
    "globalThis.results = []; for (const contents of [a.webContents, a.webContents]) contents.executeJavaScript('new Promise(() => {})').then(value => results.push(value)); a.webContents.capturePage().then(value => results.push(typeof value), error => results.push(error.message))",
  );
  desktop.pump(None, None).unwrap();
  let page = |id: u64| desktop.views[&id].renderer.clone().unwrap();
  for (id, request, value) in [
    (2, "1", "\"forged\""),
    (1, "3", "\"capture\""),
    (1, "2", "\"own\""),
  ] {
    page(id)
      .call("__omappExecuted", &[request, value, "false"])
      .unwrap();
  }
  desktop.pump(None, None).unwrap();
  desktop.js().tick().unwrap();
  assert_eq!(eval(&desktop, "results.join()"), "own");
  assert_eq!(eval(&desktop, "a.getTitle()"), "a\u{fffd}");
  eval(&desktop, "a.close(); b.close()");
  desktop.pump(None, None).unwrap();
  assert_eq!(eval(&desktop, "log.join('|')"), "closed failed|all-closed");
  assert!(!desktop.quit);
}

#[test]
fn app_lifecycle_follows_electron() {
  let code = r#"
        const {app, BrowserWindow} = __omapp;
        globalThis.log = [];
        for (const name of ['will-finish-launching', 'ready', 'web-contents-created', 'browser-window-created', 'browser-window-focus', 'activate', 'open-url', 'open-file', 'window-all-closed', 'will-quit', 'quit'])
            app.on(name, (_event, value) => log.push(value === undefined || typeof value === 'object' ? name : name + ':' + value));
        let blocked = true;
        app.on('before-quit', event => { log.push('before-quit'); if (blocked) event.preventDefault(); blocked = false; });
        app.commandLine.appendSwitch('flag', 'on');
        const {fs, path} = __omapp, data = path.join(app.getPath('temp'), `omapp-user-data-${process.pid}-${Date.now()}`);
        app.setPath('userData', data);
        const created = fs.existsSync(app.getPath('userData'));
        fs.rmSync(data, {recursive: true, force: true});
        app.setPath('userData', app.getPath('temp'));
        globalThis.state = [created, app.getPath('sessionData') === app.getPath('temp'), !!app.getAppPath(), app.commandLine.getSwitchValue('flag'), app.name].join();
        app.whenReady().then(() => new BrowserWindow());
    "#;
  let files = BBTreeMap::from([(
    "app.js".into(),
    format!(
      "$omappDefine({});",
      serde_json::json!({"id":0,"imports":[],"exports":[],"stars":[],"code":code})
    ),
  )]);
  let mut desktop = Desktop::new(&files).unwrap();
  // Electron 45 runs the microtasks of `will-finish-launching` before `ready`.
  desktop
    .js()
    .eval(
      "__omapp.app.on('will-finish-launching',()=>{queueMicrotask(()=>log.push('micro'))})",
      "test",
    )
    .unwrap();
  desktop
    .main
    .as_ref()
    .unwrap()
    .ready(|| {
      desktop
        .js()
        .eval(
          "__omappEvent('open-url',0,'myapp://x');__omappEvent('open-file',0,'/tmp/a')",
          "test",
        )
        .unwrap();
    })
    .unwrap();
  desktop.js().tick().unwrap();
  desktop.js().eval("__omappEvent('state',1,{frame:[0,0,800,600],content:[0,28,800,572],minimized:false,maximized:false,fullscreen:false,visible:true,focused:true,resizing:false});__omappEvent('activate',0,true);__omappEvent('before-quit')", "test").unwrap();
  desktop.pump(None, None).unwrap();
  assert!(!desktop.quit);
  desktop
    .js()
    .eval("__omappEvent('before-quit')", "test")
    .unwrap();
  desktop.pump(None, None).unwrap();
  assert!(desktop.quit);
  assert_eq!(
    desktop.js().eval("state", "test").unwrap(),
    "true,true,true,on,App"
  );
  assert_eq!(
    desktop.js().eval("log.join()", "test").unwrap(),
    "will-finish-launching,micro,open-url:myapp://x,open-file:/tmp/a,ready,web-contents-created,browser-window-created,browser-window-focus,activate:true,before-quit,before-quit,will-quit,quit:0"
  );
  for (listener, quits) in [
    ("", true),
    ("__omapp.app.on('window-all-closed',()=>{});", false),
  ] {
    let code =
      format!("{listener}__omapp.app.whenReady().then(()=>new __omapp.BrowserWindow().close())");
    let desktop = app(&code, &[], std::path::PathBuf::new());
    assert_eq!(desktop.quit, quits);
  }
}

#[test]
fn errors_of_lifecycle_listeners_never_stop_a_quit() {
  let code = r#"
        const {app, BrowserWindow} = __omapp;
        globalThis.log = [];
        process.on('uncaughtException', error => log.push(error.message));
        for (const name of ['before-quit', 'will-quit', 'quit']) app.on(name, () => { throw new Error(name); });
        app.whenReady().then(() => {
            const [first, second] = [new BrowserWindow(), new BrowserWindow()];
            first.on('close', () => first.destroy());
            second.on('close', () => { throw new Error('close'); });
        });
    "#;
  let mut desktop = app(code, &[], std::path::PathBuf::new());
  desktop.js().eval("__omapp.app.quit()", "test").unwrap();
  desktop.pump(None, None).unwrap();
  assert_eq!(
    desktop.js().eval("log.join()", "test").unwrap(),
    "before-quit,close,will-quit,quit"
  );
  assert!(desktop.quit);
}

#[test]
fn a_window_destroyed_in_a_prevented_close_quits_once() {
  let code = "const {app,BrowserWindow}=__omapp;globalThis.log=[];for(const name of ['will-quit','quit'])app.on(name,()=>log.push(name));app.whenReady().then(()=>{const win=new BrowserWindow();win.on('close',event=>{event.preventDefault();win.destroy()})})";
  let mut desktop = app(code, &[], std::path::PathBuf::new());
  desktop.js().eval("__omapp.app.quit()", "test").unwrap();
  desktop.pump(None, None).unwrap();
  assert_eq!(
    desktop.js().eval("log.join()", "test").unwrap(),
    "will-quit,quit"
  );
  assert!(desktop.quit);
}

#[test]
#[cfg_attr(not(target_os = "macos"), ignore = "only macOS moves windows")]
fn window_state_events_and_close_follow_electron() {
  let code = r#"
        const {app, BrowserWindow} = __omapp;
        globalThis.log = [];
        app.on('window-all-closed', () => {});
        app.whenReady().then(() => {
            globalThis.win = new BrowserWindow({width: 400, height: 300, minWidth: 200, minHeight: 100, title: 'Start', backgroundColor: '#80112233'});
            for (const name of ['resize', 'resized', 'move', 'moved', 'focus', 'blur', 'maximize', 'unmaximize', 'minimize', 'restore', 'enter-full-screen', 'leave-full-screen', 'show', 'hide', 'close', 'closed', 'page-title-updated'])
                win.on(name, () => log.push(name));
            win.on('page-title-updated', event => event.preventDefault());
            win.on('close', event => { if (!globalThis.allow) event.preventDefault(); });
            win.load('<title>Page</title>');
        });
    "#;
  let mut desktop = app(code, &[], std::path::PathBuf::new());
  let eval = |desktop: &Desktop, script: &str| desktop.js().eval(script, "test").unwrap();
  assert_eq!(
    eval(
      &desktop,
      "JSON.stringify([win.getBounds(), win.getTitle(), log])"
    ),
    r#"[{"x":0,"y":0,"width":400,"height":300},"Start",["page-title-updated"]]"#
  );
  assert_eq!(desktop.views[&1].title.as_deref(), Some("Page"));
  assert_eq!(
    desktop.host.borrow().store.borrow().backgrounds[&1],
    (0x112233, 0x80)
  );
  let state = |frame: [i32; 4], extra: &str| {
    let [x, y, width, height] = frame;
    format!(
      "__omappEvent('state',1,{{frame:[{x},{y},{width},{height}],content:[{x},{},{width},{}],minimized:false,maximized:false,fullscreen:false,visible:true,focused:true,resizing:false,{extra}}})",
      y + 28,
      height - 28
    )
  };
  for (script, events) in [
    (state([10, 20, 400, 300], ""), "focus"),
    (state([10, 20, 500, 300], "resizing:true"), "resize"),
    (state([10, 20, 500, 300], ""), "resized"),
    (state([30, 40, 500, 300], ""), "move,moved"),
    (
      state([0, 0, 900, 700], "maximized:true"),
      "maximize,resize,resized,move,moved",
    ),
    (
      state(
        [0, 0, 900, 700],
        "minimized:true,visible:false,focused:false",
      ),
      "minimize,unmaximize,hide,blur",
    ),
    (
      state([0, 0, 900, 700], "fullscreen:true"),
      "restore,enter-full-screen,show,focus",
    ),
  ] {
    eval(&desktop, &format!("log.length = 0; {script}"));
    assert_eq!(eval(&desktop, "log.join()"), events, "{script}");
  }
  assert_eq!(
    eval(
      &desktop,
      "JSON.stringify([win.getBounds(), win.getContentSize(), win.isFullScreen(), win.isNormal(), win.isFocused(), __omapp.BrowserWindow.getFocusedWindow() === win, win.contentView.getBounds()])"
    ),
    r#"[{"x":0,"y":0,"width":900,"height":700},[900,672],true,false,true,true,{"x":0,"y":0,"width":900,"height":672}]"#
  );
  desktop.queue.take();
  assert_eq!(
    eval(
      &desktop,
      "win.setSize(50.4, 50); win.setContentBounds({y: 100}); JSON.stringify([win.getBounds(), win.getContentBounds()])"
    ),
    r#"[{"x":0,"y":72,"width":200,"height":100},{"x":0,"y":100,"width":200,"height":72}]"#
  );
  assert_eq!(
    desktop.commands()[..2],
    [
      serde_json::json!(["bounds", 1, 0, 0, 200, 100, 1, false]),
      serde_json::json!(["bounds", 1, 0, 72, 200, 100, 2, true])
    ]
  );
  for script in [
    "win.setSize('x', 1)",
    "win.setMinimumSize(-1, 0)",
    "win.setBackgroundColor('nope')",
    "new __omapp.BrowserWindow({frame: 'no'})",
    "new __omapp.BrowserWindow({x: Infinity})",
  ] {
    assert_eq!(
      eval(
        &desktop,
        &format!("try {{ {script}; 'ok' }} catch {{ 'threw' }}")
      ),
      "threw",
      "{script}"
    );
  }
  eval(&desktop, "__omapp.app.quit()");
  eval(&desktop, "__omappEvent('close',1)");
  desktop.pump(None, None).unwrap();
  assert!(!desktop.quit && desktop.views.contains_key(&1));
  assert_eq!(
    eval(&desktop, "log.filter(name => name === 'close').length"),
    "2"
  );
  eval(&desktop, "allow = true; __omapp.app.quit()");
  desktop.pump(None, None).unwrap();
  assert!(desktop.quit && !desktop.views.contains_key(&1));
  assert_eq!(eval(&desktop, "log.slice(-2).join()"), "close,closed");
}

#[test]
#[cfg_attr(
  not(target_os = "macos"),
  ignore = "uses window methods that only macOS has"
)]
fn window_extras_follow_electron() {
  let code = r#"
        const {app, BrowserWindow} = __omapp;
        app.on('window-all-closed', () => {});
        app.whenReady().then(() => {
            globalThis.parent = new BrowserWindow({width: 400, height: 300, opacity: 3, vibrancy: 'sidebar', hasShadow: false, focusable: false, skipTaskbar: true, icon: 'icon.png'});
            globalThis.child = new BrowserWindow({parent, show: false});
            globalThis.sheet = new BrowserWindow({parent, modal: true});
        });
    "#;
  let mut desktop = app(code, &[], std::path::PathBuf::new());
  let eval = |desktop: &Desktop, script: &str| desktop.js().eval(script, "test").unwrap();
  let thrown = |desktop: &Desktop, script: &str| {
    eval(
      desktop,
      &format!(
        "(() => {{ try {{ {script}; return 'ok' }} catch (error) {{ return error.message }} }})()"
      ),
    )
  };
  assert_eq!(
    eval(
      &desktop,
      "JSON.stringify([parent.getOpacity(), parent.hasShadow(), parent.isFocusable(), parent.getChildWindows().map(win => win.id), child.getParentWindow() === parent, sheet.isModal(), child.isModal(), parent.getParentWindow(), parent.setIcon])"
    ),
    "[1,false,false,[2,3],true,true,false,null,null]"
  );
  if cfg!(target_os = "macos") {
    assert_eq!(desktop.host.borrow().store.borrow().backgrounds[&1], (0, 0));
  }
  for (script, error) in [
    (
      "sheet.setParentWindow(null)",
      "Can not be called for modal window",
    ),
    (
      "parent.setParentWindow(child)",
      "A window cannot be its own ancestor",
    ),
    ("child.setParentWindow({})", "Expected a BaseWindow or null"),
    ("child.setOpacity(NaN)", "Expected a number for opacity"),
    ("child.setMenu({})", "Invalid Menu"),
    (
      "new __omapp.BrowserWindow({vibrancy: 'nope'})",
      "Invalid vibrancy type: nope",
    ),
    (
      "new __omapp.BrowserWindow({visualEffectState: 'x'})",
      "Invalid visualEffectState: x",
    ),
    (
      "new __omapp.BrowserWindow({opacity: '1'})",
      "Invalid BrowserWindow option opacity: \"1\"",
    ),
    (
      "new __omapp.BrowserWindow({parent: {}})",
      "Expected a BaseWindow for parent",
    ),
  ] {
    assert_eq!(thrown(&desktop, script), error, "{script}");
  }
  let state = |frame: [i32; 4], extra: &str| {
    let [x, y, width, height] = frame;
    format!(
      "__omappEvent('state',1,{{frame:[{x},{y},{width},{height}],content:[{x},{y},{width},{height}],minimized:false,maximized:false,fullscreen:false,visible:true,focused:true,resizing:false,{extra}}})"
    )
  };
  eval(&desktop, &state([10, 20, 400, 300], ""));
  eval(&desktop, &state([0, 0, 900, 700], "maximized:true"));
  assert_eq!(
    eval(
      &desktop,
      "JSON.stringify([parent.getNormalBounds(), parent.getBounds()])"
    ),
    r#"[{"x":10,"y":20,"width":400,"height":300},{"x":0,"y":0,"width":900,"height":700}]"#
  );
  eval(&desktop, &state([0, 0, 900, 700], ""));
  desktop.queue.take();
  eval(
    &desktop,
    "globalThis.order = []; for (const [name, win] of [['sheet', sheet], ['parent', parent]]) for (const event of ['close', 'closed']) win.on(event, () => order.push(name + ' ' + event)); child.setParentWindow(null); parent.setOpacity(0.5); parent.setAspectRatio(-1, {width: 5}); parent.setVibrancy(''); parent.setSkipTaskbar(true); parent.removeMenu(); parent.close()",
  );
  let commands = desktop.commands();
  assert_eq!(
    serde_json::Value::from(commands),
    serde_json::json!([
      ["parent", 2, null],
      ["opacity", 1, 0.5],
      ["aspectRatio", 1, 0, 5, 0],
      ["close", 3],
      ["close", 1],
      ["vibrancy", 1, null, 0],
      ["background", 1, "#fff"]
    ])
  );
  desktop.pump(None, None).unwrap();
  assert_eq!(
    eval(
      &desktop,
      "JSON.stringify([parent.isDestroyed(), sheet.isDestroyed(), child.isDestroyed(), child.getParentWindow(), order])"
    ),
    r#"[true,true,false,null,["parent close","sheet closed","parent closed"]]"#
  );
  assert_eq!(
    eval(
      &desktop,
      "globalThis.seen = []; child.on('always-on-top-changed', (event, on) => seen.push(on)).on('will-resize', (event, bounds, details) => { seen.push(bounds.width, details.edge); event.preventDefault(); }); for (const args of [[true, 'screen-saver', 1], [true], [true, 'normal'], [false], [true, 'toString']]) child.setAlwaysOnTop(...args); child.setDocumentEdited(true); seen.push(__omappWillChange(2, ['right', 2, 2, 30, 40]), child.isDocumentEdited(), child.isAlwaysOnTop()); child.removeAllListeners('will-resize'); JSON.stringify(seen)"
    ),
    r#"[true,false,30,"right",true,true,false]"#
  );
  assert_eq!(
    serde_json::Value::from(desktop.commands()),
    serde_json::json!([
      ["willChange", 2, true],
      ["alwaysOnTop", 2, 1001],
      ["alwaysOnTop", 2, 3],
      ["alwaysOnTop", 2, 0],
      ["alwaysOnTop", 2, 0],
      ["alwaysOnTop", 2, 0],
      ["edited", 2, true],
      ["willChange", 2, false]
    ])
  );
}

#[test]
fn window_titles_follow_the_document() {
  for (html, title) in [
    ("<h1>Page</h1>", None),
    (
      "<html><head><title> Initial   title </title></head><body></body></html>",
      Some("Initial title"),
    ),
    (
      "<title>Initial</title><script>document.title = 'Startup'</script>",
      Some("Startup"),
    ),
  ] {
    let code = format!(
      "__omapp.app.whenReady().then(()=>{{new __omapp.BrowserWindow().load({});new __omapp.BrowserWindow().load('<title>Other</title>')}})",
      serde_json::json!(html)
    );
    let mut desktop = app(&code, &[], std::path::PathBuf::new());
    assert_eq!(desktop.views[&1].title.as_deref(), title);
    let renderer = desktop.views[&1].renderer.clone().unwrap();
    for (script, title) in [
      ("document.title = 'New title'", Some("New title")),
      (
        "document.querySelector('title').textContent = 'DOM title'",
        Some("DOM title"),
      ),
      (
        "document.querySelector('title').firstChild.data = 'Text title'",
        Some("Text title"),
      ),
      (
        "document.title = '  Spaced \\n title  '",
        Some("Spaced title"),
      ),
      (
        "document.implementation.createHTMLDocument('Detached')",
        Some("Spaced title"),
      ),
      ("document.querySelector('title').remove()", None),
      ("document.title = 'Restored'", Some("Restored")),
      ("document.title = ''", Some("")),
      (
        "globalThis.held = document.createElement('div'); held.innerHTML = '<title>Held</title>'",
        Some(""),
      ),
      ("document.head.prepend(held)", Some("Held")),
      ("held.remove()", Some("")),
      ("document.head.remove()", None),
      ("document.documentElement.prepend(held)", Some("Held")),
      (
        "held.remove(); document.body.innerHTML = '<svg><title>Icon</title></svg>'",
        None,
      ),
      ("document.body.append(document.createElement('p'))", None),
      ("document.body.append(held)", Some("Held")),
    ] {
      renderer.eval(script, "test").unwrap();
      desktop.pump(None, None).unwrap();
      assert_eq!(desktop.views[&1].title.as_deref(), title, "{script}");
      assert_eq!(desktop.views[&2].title.as_deref(), Some("Other"));
      assert_eq!(
        renderer.eval("document.title", "test").unwrap(),
        title.unwrap_or("")
      );
    }
    renderer
      .eval(
        "getComputedStyle(document.querySelector('title')).color",
        "test",
      )
      .unwrap();
    assert!(
      desktop.host.borrow().store.borrow().pages[&1]
        .state
        .styles
        .computed
        .is_some()
    );
    desktop.command(serde_json::json!({
        "op":"window", "args":["load",1,"<html><body style='color:purple'>New page</body></html>"]
    }));
    desktop.pump(None, None).unwrap();
    let renderer = desktop.views[&1].renderer.as_ref().unwrap();
    assert_eq!(
      renderer
        .eval("getComputedStyle(document.body).color", "test")
        .unwrap(),
      "rgb(128, 0, 128)"
    );
  }
}

#[test]
fn web_contents_zoom_css_and_edit_commands() {
  let page = "<style>p{color:red;margin:1px}</style><p id=p>x</p><input id=i value=hello><div id=e contenteditable>ab</div>";
  let code = format!(
    "__omapp.app.whenReady().then(()=>{{globalThis.win=new __omapp.BrowserWindow();win.load({})}})",
    serde_json::json!(page)
  );
  let mut desktop = app(&code, &[], std::path::PathBuf::new());
  let main = |desktop: &mut Desktop, script: &str| {
    let value = desktop.js().eval(script, "test").unwrap();
    desktop.js().tick().unwrap();
    desktop.pump(None, None).unwrap();
    value
  };
  let page = |desktop: &Desktop, script: &str| {
    let renderer = desktop.views[&1].renderer.as_ref().unwrap();
    renderer.eval(script, "test").unwrap()
  };
  assert_eq!(
    main(
      &mut desktop,
      "win.webContents.zoomLevel=1;[win.webContents.getZoomFactor(),win.webContents.zoomLevel,(win.webContents.setZoomFactor(1.5),win.webContents.zoomFactor),win.webContents.getZoomLevel().toFixed(3)].join()"
    ),
    "1.2,1,1.5,2.224"
  );
  assert!(
    main(
      &mut desktop,
      "try{win.webContents.setZoomFactor(0)}catch(e){e.message}"
    )
    .contains("greater than 0")
  );
  let style = "(s=>[s.color,s.marginTop,s.paddingTop].join())(getComputedStyle(document.getElementById('p')))";
  main(
    &mut desktop,
    "win.webContents.insertCSS('p{color:blue!important;margin:2px}',{cssOrigin:'user'}).then(key=>globalThis.user=key);win.webContents.insertCSS('p{padding:3px}')",
  );
  assert_eq!(page(&desktop, style), "rgb(0, 0, 255),1px,3px");
  main(&mut desktop, "win.webContents.removeInsertedCSS(user)");
  assert_eq!(page(&desktop, style), "rgb(255, 0, 0),1px,3px");
  main(&mut desktop, "win.reload()");
  assert_eq!(page(&desktop, style), "rgb(255, 0, 0),1px,0px");
  let field = "(i=>[i.value,i.selectionStart,i.selectionEnd].join())(document.getElementById('i'))";
  page(
    &desktop,
    "document.getElementById('i').focus();document.getElementById('i').setSelectionRange(5,5)",
  );
  main(
    &mut desktop,
    "const contents=win.webContents;contents.insertText(' world');contents.selectAll();contents.replace('hi');contents.undo();contents.undo();contents.redo();contents.delete()",
  );
  assert_eq!(page(&desktop, field), "hello worl,10,10");
  main(&mut desktop, "contents.selectAll();contents.unselect()");
  assert_eq!(page(&desktop, field), "hello worl,10,10");
  assert_eq!(
    page(
      &desktop,
      "(i=>[document.queryCommandSupported('insertText'),document.queryCommandSupported('bold'),document.execCommand('insertText',false,'!'),i.value,document.execCommand('undo'),i.value,document.execCommand('redo'),i.value,document.queryCommandEnabled('copy'),document.execCommand('copy'),document.execCommand('delete'),i.value].join())(document.getElementById('i'))"
    ),
    "true,false,true,hello worl!,true,hello worl,true,hello worl!,false,false,true,hello worl"
  );
  assert_eq!(
    page(
      &desktop,
      "(e=>{e.focus();getSelection().collapse(e.firstChild,2);document.execCommand('insertText',false,'c');const typed=e.textContent;document.execCommand('undo');return typed+','+e.textContent})(document.getElementById('e'))"
    ),
    "abc,ab"
  );
}

#[test]
fn window_open_children_of_page_files_get_no_preload() {
  let dir = tempfile::tempdir().unwrap();
  for name in ["index.html", "child.html"] {
    std::fs::write(dir.path().join(name), "<body>page</body>").unwrap();
  }
  let code = "__omapp.app.whenReady().then(()=>{const webPreferences={preload:'app:///script-0.js'};globalThis.win=new __omapp.BrowserWindow({webPreferences});win.webContents.setWindowOpenHandler(()=>({action:'allow',overrideBrowserWindowOptions:{webPreferences}}));win.loadFile('index.html')})";
  let mut desktop = app(
    code,
    &[("script-0.js", "globalThis.ran=1")],
    dir.path().to_path_buf(),
  );
  assert!(desktop.views[&1].preload.is_some());
  let renderer = desktop.views[&1].renderer.clone().unwrap();
  renderer.eval("open('child.html')", "test").unwrap();
  desktop.pump(None, None).unwrap();
  let child = &desktop.views[&2];
  assert!(child.renderer.is_some() && child.script.is_some() && child.preload.is_none());
}

#[test]
fn window_open_asks_the_open_handler() {
  let dir = tempfile::tempdir().unwrap();
  std::fs::write(dir.path().join("child.html"), "<title>child</title>").unwrap();
  std::fs::write(
    dir.path().join("index.html"),
    "<a id=a href='child.html' target='_blank'>x</a>",
  )
  .unwrap();
  let code = r#"
        globalThis.log = [];
        __omapp.app.whenReady().then(() => {
            globalThis.win = new __omapp.BrowserWindow();
            win.webContents.on('did-create-window', (child, details) => log.push('created:' + child.id + ':' + details.disposition + ':' + details.options.width));
            win.loadFile('index.html');
        });
    "#;
  let mut desktop = app(code, &[], dir.path().to_path_buf());
  let page = |desktop: &mut Desktop, script: &str| {
    let renderer = desktop.views[&1].renderer.clone().unwrap();
    let value = renderer.eval(script, "test").unwrap();
    desktop.pump(None, None).unwrap();
    value
  };
  assert_eq!(
    page(
      &mut desktop,
      "globalThis.child=open('child.html','','width=300,height=200');[open('https://example.com/'),child===null,child.closed].join()"
    ),
    ",false,false"
  );
  assert!(desktop.views[&2].renderer.is_some());
  desktop
        .js()
        .eval(
            "win.webContents.setWindowOpenHandler(details => { log.push([details.url.endsWith('/child.html'), details.frameName, details.features, details.disposition, details.referrer.url.endsWith('/index.html')].join()); return details.frameName === 'deny' ? { action: 'deny' } : { action: 'allow', overrideBrowserWindowOptions: { width: 320 } }; })",
            "test",
        )
        .unwrap();
  assert_eq!(
    page(
      &mut desktop,
      "[open('child.html','deny'),document.getElementById('a').click(),child.close()].join()"
    ),
    ",,"
  );
  assert!(desktop.views.contains_key(&3) && !desktop.views.contains_key(&2));
  assert_eq!(page(&mut desktop, "child.closed"), "true");
  assert_eq!(
    desktop.js().eval("log.join('|')", "test").unwrap(),
    "created:2:new-window:300|true,deny,,foreground-tab,true|true,_blank,,foreground-tab,true|created:3:foreground-tab:320"
  );
}

#[test]
fn window_close_of_a_page_closes_its_window() {
  let dir = tempfile::tempdir().unwrap();
  std::fs::write(dir.path().join("index.html"), "<body>page</body>").unwrap();
  let code = r#"
        globalThis.log = [];
        __omapp.app.whenReady().then(() => {
            globalThis.win = new __omapp.BrowserWindow();
            win.on('close', event => { log.push('close'); if (log.length === 1) event.preventDefault(); });
            win.on('closed', () => log.push('closed'));
            win.loadFile('index.html');
        });
    "#;
  let mut desktop = app(code, &[], dir.path().to_path_buf());
  let renderer = desktop.views[&1].renderer.clone().unwrap();
  for _ in 0..2 {
    assert_eq!(
      renderer
        .eval("close(); [closed, opener, isSecureContext].join()", "test")
        .unwrap(),
      "false,,true"
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let count = desktop.js().eval("log.length", "test").unwrap();
    while desktop.js().eval("log.length", "test").unwrap() == count {
      assert!(std::time::Instant::now() < deadline);
      desktop.js().tick().unwrap();
      desktop.pump(None, None).unwrap();
    }
  }
  desktop.pump(None, None).unwrap();
  assert_eq!(
    desktop.js().eval("log.join()", "test").unwrap(),
    "close,close,closed"
  );
  assert!(!desktop.views.contains_key(&1));
}

#[test]
fn dialogs_of_main_and_pages_show_a_message_box() {
  let dir = tempfile::tempdir().unwrap();
  std::fs::write(dir.path().join("index.html"), "<p>x</p>").unwrap();
  let code =
    "__omapp.app.whenReady().then(() => new __omapp.BrowserWindow().loadFile('index.html'));";
  let desktop = app(code, &[], dir.path().to_path_buf());
  crate::host::context::NATIVE.set(Some(|op, args| {
    assert_eq!(op, "dialog.message");
    let buttons = args["buttons"].as_array().map_or(0, Vec::len);
    Ok(serde_json::json!({
        // A page names its origin in `message` and has its text in `detail`.
        "response": u8::from(args["message"] == "no" || args["detail"] == "no" && args["message"] == "This page says"),
        "input": format!("{}:{buttons}", args["input"].as_str().unwrap_or("-")),
    }))
  }));
  let script = "[alert('hi'),confirm('yes'),confirm('no'),prompt('name','x'),prompt('no','x'),prompt()].join()";
  let page = desktop.views[&1].renderer.clone().unwrap();
  for engine in [&*page, desktop.js()] {
    assert_eq!(engine.eval(script, "test").unwrap(), ",true,false,x:2,,:2");
  }
}

#[test]
fn context_menu_params_follow_electron() {
  let dir = tempfile::tempdir().unwrap();
  let page = "<p id=p>hello world</p><input id=i type=tel><textarea id=t></textarea><select id=s multiple></select><button id=b>b</button><audio id=a loop></audio>";
  std::fs::write(dir.path().join("index.html"), page).unwrap();
  let code = "globalThis.menus=[];__omapp.app.whenReady().then(() => { const win = new __omapp.BrowserWindow(); win.webContents.on('context-menu', (_, params) => menus.push([params.formControlType, params.selectionText, params.frameCharset, params.referrerPolicy, params.mediaType, params.mediaFlags.isLooping, params.mediaFlags.canLoop].join())); win.loadFile('index.html'); });";
  let mut desktop = app(code, &[], dir.path().to_path_buf());
  let page = desktop.views[&1].renderer.clone().unwrap();
  let ids = page
    .eval(
      "const range=document.createRange();range.selectNodeContents(p);getSelection().addRange(range);JSON.stringify([p,i,t,s,b,a].map(node=>node._id))",
      "test",
    )
    .unwrap();
  for id in serde_json::from_str::<Vec<usize>>(&ids).unwrap() {
    let path = serde_json::json!([id]).to_string();
    page
      .call(
        "__omappDispatch",
        &[
          "\"pointerdown\"",
          &path,
          r#"{"clientX":1,"clientY":1,"button":2,"buttons":2,"detail":1}"#,
        ],
      )
      .unwrap();
  }
  desktop.pump(None, None).unwrap();
  assert_eq!(
    desktop.js().eval("menus.join(';')", "test").unwrap(),
    "none,hello world,UTF-8,default,none,false,false;input-telephone,hello world,UTF-8,default,none,false,false;text-area,hello world,UTF-8,default,none,false,false;select-multiple,hello world,UTF-8,default,none,false,false;submit-button,hello world,UTF-8,default,none,false,false;none,hello world,UTF-8,default,audio,true,true"
  );
}

#[test]
fn disabled_dialogs_of_pages_return_the_dismissed_value() {
  let dir = tempfile::tempdir().unwrap();
  std::fs::write(dir.path().join("index.html"), "<p>x</p>").unwrap();
  let code = "__omapp.app.whenReady().then(() => new __omapp.BrowserWindow({ webPreferences: { disableDialogs: true } }).loadFile('index.html'));";
  let desktop = app(code, &[], dir.path().to_path_buf());
  crate::host::context::NATIVE.set(Some(|_, _| panic!("no dialog")));
  let page = desktop.views[&1].renderer.clone().unwrap();
  assert_eq!(
    page
      .eval(
        "JSON.stringify([alert('hi'),confirm('yes'),prompt('name','x')])",
        "test"
      )
      .unwrap(),
    "[null,false,null]"
  );
}

#[test]
fn dialogs_convert_their_arguments_as_in_chrome() {
  static SHOWN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
  let dir = tempfile::tempdir().unwrap();
  std::fs::write(dir.path().join("index.html"), "<p>x</p>").unwrap();
  let code =
    "__omapp.app.whenReady().then(() => new __omapp.BrowserWindow().loadFile('index.html'));";
  let desktop = app(code, &[], dir.path().to_path_buf());
  // A page may show its text as the detail under a title.
  crate::host::context::NATIVE.set(Some(|_, args| {
    let text = args["detail"].as_str().or(args["message"].as_str()).unwrap_or("-");
    SHOWN.lock().unwrap().push(text.into());
    Ok(serde_json::json!({ "response": 0, "input": format!("in:{}", args["input"].as_str().unwrap_or("-")) }))
  }));
  let script = "const name = f => { try { return f(); } catch (e) { return e.name; } };
    [alert(), alert(undefined), alert(null), confirm(undefined), confirm(null), prompt(undefined, undefined), prompt(null, null), name(() => alert(Symbol())), name(() => prompt('', Symbol())), alert.length, confirm.length, prompt.length].join()";
  let page = desktop.views[&1].renderer.clone().unwrap();
  for engine in [&*page, desktop.js()] {
    SHOWN.lock().unwrap().clear();
    assert_eq!(
      engine.eval(script, "test").unwrap(),
      ",,,true,true,in:,in:null,TypeError,TypeError,0,0,0"
    );
    assert_eq!(
      *SHOWN.lock().unwrap(),
      ["", "undefined", "null", "", "null", "", "null"]
    );
  }
}

#[test]
fn dialogs_without_a_message_box_warn_once_and_return_the_dismissed_value() {
  let dir = tempfile::tempdir().unwrap();
  std::fs::write(dir.path().join("index.html"), "<p>x</p>").unwrap();
  let code = "globalThis.logged=[];globalThis.console={...console,warn:text=>logged.push(text)};__omapp.app.whenReady().then(() => new __omapp.BrowserWindow().loadFile('index.html'));";
  let desktop = app(code, &[], dir.path().to_path_buf());
  crate::host::context::NATIVE.set(Some(|_, _| anyhow::bail!("no message box")));
  let script = "JSON.stringify([alert('hi'),confirm('yes'),prompt('name','x')])";
  let page = desktop.views[&1].renderer.clone().unwrap();
  for engine in [&*page, desktop.js()] {
    assert_eq!(engine.eval(script, "test").unwrap(), "[null,false,null]");
  }
  assert_eq!(
    desktop.js().eval("JSON.stringify(logged)", "test").unwrap(),
    r#"["alert(), confirm() and prompt() cannot show a message box: no message box"]"#
  );
}

#[test]
fn main_runs_before_input_event_only_while_it_listens() {
  let code = "__omapp.app.whenReady().then(()=>{globalThis.win=new __omapp.BrowserWindow();globalThis.contents=win.webContents;globalThis.f=e=>e.preventDefault();globalThis.calls=0;const real=__omappBeforeInput;globalThis.__omappBeforeInput=(...args)=>(calls++,real(...args));win.load('<body></body>')})";
  let mut desktop = app(code, &[], std::path::PathBuf::new());
  let main = desktop.main.clone().unwrap();
  let down = renderer::Event::KeyDown {
    key: renderer::Key::default(),
    modifiers: renderer::Modifiers::NONE,
    repeat: false,
    ime: false,
  };
  let mut key = |script: &str| {
    desktop.js().eval(script, "test").unwrap();
    desktop.pump(None, None).unwrap();
    let prevented = main.before_input(1, &down, &|| false);
    match desktop
      .js()
      .eval("[calls,calls=0][0]", "test")
      .unwrap()
      .as_str()
    {
      "0" => "skipped",
      _ if prevented => "prevented",
      _ => "passed",
    }
  };
  assert_eq!(key("contents.on('other',f)"), "skipped");
  for method in [
    "on",
    "once",
    "addListener",
    "prependListener",
    "prependOnceListener",
  ] {
    assert_eq!(
      key(&format!("contents.{method}('before-input-event',f)")),
      "prevented",
      "{method}"
    );
    assert_eq!(
      key("contents.off('before-input-event',f)"),
      "skipped",
      "{method}"
    );
  }
  assert_eq!(key("contents.on('before-input-event',()=>{})"), "passed");
  assert_eq!(key("contents.on('before-input-event',f)"), "prevented");
  assert_eq!(
    key("contents.removeAllListeners('before-input-event')"),
    "skipped"
  );
  assert_eq!(key("contents.once('before-input-event',f)"), "prevented");
  assert_eq!(key(""), "skipped");
}

#[test]
fn closed_windows_never_reach_main() {
  let page = "<script type='preload'>globalThis.send=()=>__omapp.ipcRenderer.send('late')</script>";
  let code = "globalThis.late=[];__omapp.ipcMain.on('late',e=>late.push(e.sender===null));__omapp.app.whenReady().then(()=>{globalThis.win=new __omapp.BrowserWindow();win.loadFile('app:///page.html')})";
  let mut desktop = app(code, &[("page.html", page)], std::path::PathBuf::new());
  let preload = desktop.views[&1].preload.clone().unwrap();
  preload.eval("send()", "test").unwrap();
  desktop.pump(None, None).unwrap();
  desktop.js().tick().unwrap();
  desktop.js().eval("win.close()", "test").unwrap();
  desktop.main.as_ref().unwrap().receive();
  preload.eval("send()", "test").unwrap();
  desktop.pump(None, None).unwrap();
  desktop.js().tick().unwrap();
  assert_eq!(desktop.js().eval("late.join()", "test").unwrap(), "false");
  assert!(!desktop.views.contains_key(&1));
}

#[test]
fn main_answers_pages_with_data_for_fixed_functions() {
  let code = "__omapp.app.whenReady().then(()=>{globalThis.win=new __omapp.BrowserWindow();win.load('<body></body>')})";
  let mut desktop = app(code, &[], std::path::PathBuf::new());
  let renderer = desktop.views[&1].renderer.clone().unwrap();
  renderer
    .eval_scoped(
      "this.__omappInternal.__omappFilesPicked=(...args)=>{globalThis.picked=args}",
      "test",
    )
    .unwrap();
  let files = serde_json::json!([7, [{"name":"a\");evil(\"","data":""}]]);
  desktop.command(serde_json::json!({"op":"window","args":["deliver",1,"filesPicked",files]}));
  desktop.pump(None, None).unwrap();
  assert_eq!(
    renderer.eval("JSON.stringify(picked)", "test").unwrap(),
    "[7,[]]"
  );
  for args in [
    serde_json::json!(["deliver", 1, "eval", []]),
    serde_json::json!(["deliver", 1, "filesPicked", "[7]"]),
    serde_json::json!(["input", 1, 1]),
  ] {
    assert!(crate::host::window::route(&args).is_err(), "{args}");
  }
}

#[test]
fn picked_files_are_read_when_the_page_reads_them() {
  let dir = tempfile::tempdir().unwrap();
  let (note, big) = (dir.path().join("note.txt"), dir.path().join("big.bin"));
  std::fs::write(&note, "hello").unwrap();
  let mut file = std::fs::File::create(&big).unwrap();
  file.set_len(65 << 20).unwrap();
  std::io::Seek::seek(&mut file, std::io::SeekFrom::End(-3)).unwrap();
  std::io::Write::write_all(&mut file, b"end").unwrap();
  let page = "<script type='preload'>__omapp.contextBridge.exposeInMainWorld('api',{path:file=>__omapp.webUtils.getPathForFile(file)})</script><input type=file multiple>";
  let code = format!(
    "__omapp.dialog.showOpenDialog=async()=>({{canceled:false,filePaths:{}}});__omapp.app.whenReady().then(()=>{{globalThis.win=new __omapp.BrowserWindow();win.loadFile('app:///page.html')}})",
    serde_json::json!([note, big])
  );
  let mut desktop = app(&code, &[("page.html", page)], dir.path().into());
  let renderer = desktop.views[&1].renderer.clone().unwrap();
  let ids = renderer
    .eval(
      "JSON.stringify([document.querySelector('input')._id])",
      "test",
    )
    .unwrap();
  renderer
    .call("__omappDispatch", &["\"click\"", &ids])
    .unwrap();
  for _ in 0..3 {
    desktop.pump(None, None).unwrap();
    desktop.js().tick().unwrap();
  }
  renderer
    .eval("globalThis.files=[...document.querySelector('input').files];Promise.all([files[0].text(),files[1].slice(-3).text(),files[1].stream().getReader().read().then(({value})=>value.length)]).then(values=>{globalThis.read=values.join()})", "test")
    .unwrap();
  renderer.tick().unwrap();
  assert_eq!(
    renderer
      .eval("files.map(file=>file.name+':'+file.size+':'+file.type).join()+'|'+read+'|'+files.map(api.path).join()", "test")
      .unwrap(),
    format!("note.txt:5:text/plain,big.bin:68157440:application/octet-stream|hello,end,65536|{},{}", note.display(), big.display())
  );
}

#[test]
fn window_pages_emit_ipc_messages_and_find_text() {
  let page = "<script type='preload'>__omapp.ipcRenderer.send('ping',1,2);globalThis.reply=__omapp.ipcRenderer.sendSync('sync',3)</script><p>One apple</p><p>Two APPLE apple</p>";
  let code = "globalThis.log=[];__omapp.ipcMain.on('sync',event=>{event.returnValue='ok'});__omapp.app.whenReady().then(()=>{globalThis.win=new __omapp.BrowserWindow();for(const name of ['ipc-message','ipc-message-sync'])win.webContents.on(name,(event,...args)=>log.push(name+':'+args.join()+':'+(event.sender===win.webContents)));win.webContents.on('found-in-page',(event,result)=>log.push(['found',result.requestId,result.activeMatchOrdinal,result.matches,result.finalUpdate].join()));win.loadFile('app:///page.html')})";
  let mut desktop = app(code, &[("page.html", page)], std::path::PathBuf::new());
  let eval = |desktop: &Desktop, script: &str| desktop.js().eval(script, "test").unwrap();
  let renderer = desktop.views[&1].renderer.clone().unwrap();
  for script in [
    "log.push(win.webContents.findInPage('apple'))",
    "win.webContents.findInPage('apple',{findNext:true})",
    "win.webContents.findInPage('apple',{findNext:true})",
    "win.webContents.findInPage('apple',{findNext:true,forward:false})",
    "win.webContents.findInPage('APPLE',{matchCase:true})",
    "win.webContents.findInPage('pear')",
  ] {
    eval(&desktop, script);
    desktop.pump(None, None).unwrap();
    renderer.tick().unwrap();
    desktop.pump(None, None).unwrap();
    desktop.js().tick().unwrap();
    if script.contains("APPLE") {
      assert_eq!(
        renderer.eval("CSS.highlights.get('omapp-find').size+':'+[...CSS.highlights.get('omapp-find-active')][0]+':'+getSelection().toString()", "test").unwrap(),
        "1:APPLE:"
      );
    }
  }
  assert_eq!(
    renderer
      .eval(
        "CSS.highlights.get('omapp-find').size+':'+CSS.highlights.has('omapp-find-active')",
        "test"
      )
      .unwrap(),
    "0:false"
  );
  eval(
    &desktop,
    "win.webContents.findInPage('two');win.webContents.stopFindInPage('keepSelection')",
  );
  desktop.pump(None, None).unwrap();
  assert_eq!(
    renderer
      .eval("getSelection().toString()+':'+CSS.highlights.size", "test")
      .unwrap(),
    "Two:0"
  );
  assert_eq!(
    eval(&desktop, "log.join('|')"),
    "ipc-message:ping,1,2:true|ipc-message-sync:sync,3:true|0|found,0,1,3,true|found,1,2,3,true|found,2,3,3,true|found,3,2,3,true|found,4,1,1,true|found,5,0,0,true|found,6,1,1,true"
  );
}

#[test]
fn downloads_save_link_and_url_files_through_will_download() {
  let dir = tempfile::tempdir().unwrap();
  let code = format!(
    "const {{app,BrowserWindow,session,fs,path}}=__omapp;globalThis.log=[];globalThis.warns=[];globalThis.console={{...console,warn:text=>warns.push(text)}};const dir={};let next=0;session.defaultSession.on('will-download',(event,item,contents)=>{{if(item.getFilename()==='no.txt')return event.preventDefault();item.setSavePath(path.join(dir,++next+'-'+item.getFilename()));item.on('done',(_,state)=>log.push([state,item.getFilename(),item.getMimeType(),item.getTotalBytes(),contents===win.webContents,fs.readFileSync(item.getSavePath(),'utf8')].join(':')))}});session.defaultSession.setProxy({{proxyRules:'x'}});session.defaultSession.setProxy({{proxyRules:'y'}});app.whenReady().then(()=>{{globalThis.win=new BrowserWindow({{webPreferences:{{partition:'persist:other'}}}});win.load('<body></body>')}})",
    serde_json::json!(dir.path())
  );
  let mut desktop = app(&code, &[], std::path::PathBuf::new());
  let renderer = desktop.views[&1].renderer.clone().unwrap();
  renderer
    .eval("for (const [href, name] of [[URL.createObjectURL(new Blob(['blob bytes'], {type: 'text/plain'})), 'saved.txt'], ['data:text/csv,a%2Cb', ''], ['data:text/plain,no', 'no.txt']]) { const link = Object.assign(document.createElement('a'), {href, download: name}); document.body.append(link); link.click(); URL.revokeObjectURL(href); }", "test")
    .unwrap();
  desktop
    .js()
    .eval("win.webContents.downloadURL('data:,url%20bytes')", "test")
    .unwrap();
  // The files are written off the thread, so wait for the three downloads.
  let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
  while desktop.js().eval("log.length", "test").unwrap() != "3"
    && std::time::Instant::now() < deadline
  {
    desktop.pump(None, None).unwrap();
    desktop.js().tick().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1));
  }
  assert_eq!(
    desktop
      .js()
      .eval("log.sort().join('|')+'|'+warns.join('|')", "test")
      .unwrap(),
    "completed:download::9:true:url bytes|completed:download:text/csv:3:true:a,b|completed:saved.txt:text/plain:10:true:blob bytes|omapp: session.setProxy() has no effect|omapp: webPreferences.partition is ignored. BrowserWindow pages use the default session"
  );
}

#[test]
fn web_contents_load_until_their_last_load_ends() {
  let code = "globalThis.log=[];__omapp.app.whenReady().then(()=>{globalThis.win=new __omapp.BrowserWindow();win.webContents.on('did-stop-loading',()=>log.push(win.webContents.isLoading()))})";
  let mut desktop = app(code, &[], std::path::PathBuf::new());
  let eval = |desktop: &Desktop, script: &str| desktop.js().eval(script, "test").unwrap();
  eval(
    &desktop,
    "win.load('<p>first</p>').catch(()=>{});win.load('<p>second</p>').then(()=>log.push('resolved'))",
  );
  desktop.pump(None, None).unwrap();
  assert_eq!(eval(&desktop, "log.join('|')"), "resolved|false");
  eval(
    &desktop,
    "win.load('<p>third</p>').catch(()=>{});win.destroy()",
  );
  assert_eq!(eval(&desktop, "win.webContents.isLoading()"), "false");
}

#[test]
fn late_replies_never_reach_a_reloaded_preload() {
  let page = "<script type='preload'>globalThis.ask=channel=>__omapp.ipcRenderer.invoke(channel).then(value=>globalThis.answer=value)</script>";
  let code = "globalThis.answers={};__omapp.ipcMain.handle('slow',()=>new Promise(resolve=>answers.slow=resolve));__omapp.ipcMain.handle('fast',()=>new Promise(resolve=>answers.fast=resolve));__omapp.app.whenReady().then(()=>{globalThis.win=new __omapp.BrowserWindow();win.loadFile('app:///page.html')})";
  let mut desktop = app(code, &[("page.html", page)], std::path::PathBuf::new());
  let run = |desktop: &mut Desktop| {
    for _ in 0..4 {
      desktop.pump(None, None).unwrap();
      desktop.js().tick().unwrap();
      desktop.views[&1].preload.as_ref().unwrap().tick().unwrap();
    }
  };
  desktop.views[&1]
    .preload
    .clone()
    .unwrap()
    .eval("ask('slow')", "test")
    .unwrap();
  run(&mut desktop);
  desktop.js().eval("win.reload()", "test").unwrap();
  run(&mut desktop);
  let preload = desktop.views[&1].preload.clone().unwrap();
  preload.eval("ask('fast')", "test").unwrap();
  run(&mut desktop);
  desktop.js().eval("answers.slow('old')", "test").unwrap();
  run(&mut desktop);
  assert_eq!(
    preload.eval("String(globalThis.answer)", "test").unwrap(),
    "undefined"
  );
  desktop.js().eval("answers.fast('new')", "test").unwrap();
  run(&mut desktop);
  assert_eq!(preload.eval("answer", "test").unwrap(), "new");
}

#[test]
fn focus_ready_to_show_and_late_states_follow_electron() {
  let code = r#"
        const {app, BrowserWindow} = __omapp;
        globalThis.shown = 0;
        app.whenReady().then(() => {
            globalThis.a = new BrowserWindow({width: 400, height: 300});
            globalThis.b = new BrowserWindow({width: 400, height: 300});
            a.on('ready-to-show', () => shown++);
            a.load('<p>a</p>');
        });
    "#;
  let mut desktop = app(code, &[], std::path::PathBuf::new());
  let eval = |desktop: &Desktop, script: &str| desktop.js().eval(script, "test").unwrap();
  assert_eq!(
    eval(
      &desktop,
      "a.focus(); b.focus(); [__omapp.BrowserWindow.getFocusedWindow() === b, a.isFocused()].join()"
    ),
    "true,false"
  );
  eval(&desktop, "a.webContents.reload()");
  desktop.pump(None, None).unwrap();
  eval(&desktop, "a.load('<p>again</p>')");
  desktop.pump(None, None).unwrap();
  assert_eq!(eval(&desktop, "shown"), "1");
  let state = |width: i32, sized: u64| {
    format!(
      "__omappEvent('state',1,{{frame:[0,0,{width},300],content:[0,28,{width},272],minimized:false,maximized:false,fullscreen:false,visible:true,focused:true,resizing:false,sized:{sized}}})"
    )
  };
  eval(&desktop, &state(400, 0));
  eval(&desktop, "a.setSize(500, 400)");
  eval(&desktop, &state(400, 0));
  assert_eq!(eval(&desktop, "a.getSize().join()"), "500,400");
  let sized = desktop
    .commands()
    .into_iter()
    .find(|command| command[0] == "bounds")
    .unwrap()[6]
    .as_u64()
    .unwrap();
  eval(&desktop, &state(500, sized));
  assert_eq!(eval(&desktop, "a.getSize().join()"), "500,300");
}

#[test]
fn uncaught_exceptions_of_main_log_and_go_on() {
  let code = "setTimeout(()=>{throw Error('timer failure')});queueMicrotask(()=>{throw Error('task failure')});setImmediate(()=>{throw Error('immediate failure')});setTimeout(()=>globalThis.after=1,5)";
  let desktop = app(code, &[], std::path::PathBuf::new());
  let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
  while desktop.js().eval("typeof after", "test").unwrap() != "number" {
    assert!(std::time::Instant::now() < deadline);
    desktop.js().tick().unwrap();
  }
  assert!(!desktop.quit && desktop.link.exit_code() == 0);
}

#[test]
fn protocol_schemes_match_in_any_case() {
  let mut desktop = app(
    "__omapp.protocol.handle('MyApp', () => new Response('hi')); __omapp.net.fetch('myapp://x').then(r => r.text()).then(t => globalThis.got = t + ':' + __omapp.protocol.isProtocolHandled('MYAPP'))",
    &[],
    std::path::PathBuf::new(),
  );
  desktop.js().tick().unwrap();
  desktop.pump(None, None).unwrap();
  assert_eq!(desktop.js().eval("got", "test").unwrap(), "hi:true");
}

#[test]
fn message_ports_cross_between_main_and_preload() {
  let page = "<script type='preload'>const {ipcRenderer}=__omapp;globalThis.got=[];ipcRenderer.on('port',(event,message)=>{const [port]=event.ports;port.onmessage=e=>{got.push(e.data);port.close()};port.postMessage('preload:'+message)});const {port1,port2}=new MessageChannel();port1.onmessage=e=>got.push(e.data);ipcRenderer.postMessage('give','x',[port2])</script>";
  let code = "const {app,ipcMain,BrowserWindow,MessageChannelMain}=__omapp;globalThis.log=[];ipcMain.on('give',(event,message)=>{log.push('give:'+message+':'+event.ports.length);event.ports[0].postMessage('main:'+message)});app.whenReady().then(()=>{globalThis.win=new BrowserWindow();win.loadFile('app:///page.html');const {port1,port2}=new MessageChannelMain();port1.on('message',event=>{log.push(event.data);port1.postMessage('reply')});port1.on('close',()=>log.push('closed'));port1.start();win.webContents.postMessage('port','hello',[port2]);try{win.webContents.postMessage('port',1,[port2])}catch(error){log.push(error.message)}})";
  let mut desktop = app(code, &[("page.html", page)], std::path::PathBuf::new());
  let preload = desktop.views[&1].preload.clone().unwrap();
  for _ in 0..4 {
    desktop.pump(None, None).unwrap();
    desktop.js().tick().unwrap();
    preload.tick().unwrap();
  }
  assert_eq!(
    desktop.js().eval("log.join()", "test").unwrap(),
    "The port cannot be transferred,give:x:1,preload:hello,closed"
  );
  assert_eq!(preload.eval("got.join()", "test").unwrap(), "main:x,reply");
}

#[test]
fn message_ports_deliver_their_messages_before_they_close() {
  let page = "<script type='preload'>const {ipcRenderer}=__omapp;globalThis.got=[];ipcRenderer.on('port',event=>{const [port]=event.ports;port.addEventListener('close',()=>got.push('close'));port.onmessage=e=>got.push(e.data)});const {port1,port2}=new MessageChannel();ipcRenderer.postMessage('give',null,[port2]);port1.postMessage('a');port1.postMessage('b');port1.close()</script>";
  let code = "const {app,ipcMain,BrowserWindow,MessageChannelMain}=__omapp;globalThis.logs={linked:[],started:[],late:[]};const watch=(name,port)=>{port.on('message',e=>logs[name].push(e.data));port.on('close',()=>logs[name].push('close'))};ipcMain.on('give',event=>{watch('linked',event.ports[0]);event.ports[0].start()});app.whenReady().then(()=>{globalThis.win=new BrowserWindow();win.loadFile('app:///page.html');const send=channel=>{channel.port1.postMessage(1);channel.port1.postMessage(2);channel.port1.close()};const link=new MessageChannelMain(),started=new MessageChannelMain(),late=new MessageChannelMain();win.webContents.postMessage('port',null,[link.port2]);send(link);watch('started',started.port2);started.port2.start();send(started);watch('late',late.port2);send(late);late.port2.start();late.port2.postMessage('nobody')})";
  let mut desktop = app(code, &[("page.html", page)], std::path::PathBuf::new());
  let preload = desktop.views[&1].preload.clone().unwrap();
  for _ in 0..4 {
    desktop.pump(None, None).unwrap();
    desktop.js().tick().unwrap();
    preload.tick().unwrap();
  }
  assert_eq!(
    desktop.js().eval("JSON.stringify(logs)", "test").unwrap(),
    r#"{"linked":["a","b","close"],"started":[1,2,"close"],"late":[1,2,"close"]}"#
  );
  assert_eq!(preload.eval("got.join()", "test").unwrap(), "1,2,close");
}

#[test]
fn main_ports_close_with_their_window() {
  let page = "<script type='preload'>__omapp.ipcRenderer.on('port',event=>{globalThis.port=event.ports[0]})</script>";
  let code = "const {app,BrowserWindow,MessageChannelMain}=__omapp;globalThis.log=[];app.whenReady().then(()=>{globalThis.win=new BrowserWindow();win.loadFile('app:///page.html');const {port1,port2}=new MessageChannelMain();port1.on('close',()=>log.push('closed'));win.webContents.postMessage('port',null,[port2])})";
  let mut desktop = app(code, &[("page.html", page)], std::path::PathBuf::new());
  let preload = desktop.views[&1].preload.clone().unwrap();
  for _ in 0..2 {
    desktop.pump(None, None).unwrap();
    preload.tick().unwrap();
  }
  assert_eq!(preload.eval("typeof port", "test").unwrap(), "object");
  desktop.js().eval("win.destroy()", "test").unwrap();
  assert_eq!(desktop.js().eval("log.join()", "test").unwrap(), "closed");
}

#[test]
fn main_ports_close_when_their_page_reloads() {
  let page = "<script type='preload'>__omapp.ipcRenderer.on('port',event=>{event.ports[0].postMessage('hi')})</script>";
  let code = "const {app,BrowserWindow,MessageChannelMain}=__omapp;globalThis.log=[];globalThis.give=name=>{const {port1,port2}=new MessageChannelMain();port1.on('close',()=>log.push(name+' closed'));port1.on('message',e=>log.push(name+' '+e.data));port1.start();win.webContents.postMessage('port',null,[port2])};app.whenReady().then(()=>{globalThis.win=new BrowserWindow();win.loadFile('app:///page.html');give('old')})";
  let mut desktop = app(code, &[("page.html", page)], std::path::PathBuf::new());
  let run = |desktop: &mut Desktop| {
    for _ in 0..4 {
      desktop.pump(None, None).unwrap();
      desktop.js().tick().unwrap();
      desktop.views[&1].preload.as_ref().unwrap().tick().unwrap();
    }
  };
  run(&mut desktop);
  desktop
    .js()
    .eval("win.reload();give('new')", "test")
    .unwrap();
  run(&mut desktop);
  assert_eq!(
    desktop.js().eval("log.join()", "test").unwrap(),
    "old hi,old closed,new hi"
  );
}

#[test]
fn message_ports_carry_ports_over_links_and_in_main() {
  let page = "<script type='preload'>const {ipcRenderer}=__omapp;globalThis.got=[];ipcRenderer.on('port',event=>{const [port]=event.ports;port.onmessage=e=>{const [carried]=e.ports;got.push(e.data+':'+e.ports.length);carried.onmessage=x=>got.push('carried:'+x.data);carried.postMessage('from preload');const {port1,port2}=new MessageChannel();port1.onmessage=x=>got.push('back:'+x.data);port.postMessage('give',[port2])}})</script>";
  let code = "const {app,BrowserWindow,MessageChannelMain}=__omapp;globalThis.log=[];app.whenReady().then(()=>{globalThis.win=new BrowserWindow();win.loadFile('app:///page.html');const link=new MessageChannelMain(),carried=new MessageChannelMain(),local=new MessageChannelMain(),inner=new MessageChannelMain();win.webContents.postMessage('port','x',[link.port2]);link.port1.on('message',e=>{log.push(e.data+':'+e.ports.length);e.ports[0].postMessage('from main')});link.port1.start();carried.port1.on('message',e=>log.push('carried:'+e.data));carried.port1.start();link.port1.postMessage('carry',[carried.port2]);local.port2.on('message',e=>{log.push('local:'+e.data+':'+e.ports.length);e.ports[0].postMessage('inner')});local.port2.start();inner.port1.on('message',e=>log.push('inner:'+e.data));inner.port1.start();local.port1.postMessage('hi',[inner.port2])})";
  let mut desktop = app(code, &[("page.html", page)], std::path::PathBuf::new());
  let preload = desktop.views[&1].preload.clone().unwrap();
  for _ in 0..6 {
    desktop.pump(None, None).unwrap();
    desktop.js().tick().unwrap();
    preload.tick().unwrap();
  }
  assert_eq!(
    desktop.js().eval("log.sort().join()", "test").unwrap(),
    "carried:from preload,give:1,inner:inner,local:hi:1"
  );
  assert_eq!(
    preload.eval("got.sort().join()", "test").unwrap(),
    "back:from main,carry:1"
  );
}

#[test]
fn screenshots_clip_elements_that_start_above_or_left_of_the_window() {
  let frame = |size: u32| ([size, size], vec![255; (size * size * 4) as usize]);
  let rect = serde_json::json!({"x": -2, "y": -1, "width": 5, "height": 4});
  assert_eq!(png(frame(8), 1., &rect, true).unwrap().0, [3, 3]);
  let rect = serde_json::json!({"x": 6, "y": 6, "width": 5, "height": 5});
  assert_eq!(png(frame(8), 1., &rect, true).unwrap().0, [2, 2]);
  let rect = serde_json::json!({"x": -9, "y": 0, "width": 5, "height": 5});
  assert!(png(frame(8), 1., &rect, true).is_err());
}

#[test]
fn accessibility_features_and_native_clients_notify_open_windows() {
  let desktop = app("", &[], std::path::PathBuf::new());
  assert_eq!(desktop.js().eval(r#"
    const { app, BrowserWindow } = __omapp, seen = [];
    app.on('accessibility-support-changed', (_, on) => seen.push(on));
    app.setAccessibilitySupportEnabled(true);
    const win = new BrowserWindow({ webPreferences: { accessibleTitle: 'Reader' } });
    const features = app.getAccessibilitySupportFeatures();
    app.setAccessibilitySupportFeatures(['webContents', 'nativeAPIs', 'webContents']);
    app.getAccessibilitySupportFeatures().pop();
    const result = [features.length, app.getAccessibilitySupportFeatures().length, win.accessibleTitle];
    app.accessibilitySupportEnabled = false;
    __omappEvent('accessibilityClient', win.id, true);
    result.push(app.accessibilitySupportEnabled, app.getAccessibilitySupportFeatures().includes('screenReader'));
    __omappEvent('accessibilityClient', win.id, false);
    JSON.stringify([...result, seen])
  "#, "test").unwrap(), r#"[4,2,"Reader",true,true,[true,false,true,false]]"#);
  let states: Vec<_> = desktop
    .commands()
    .into_iter()
    .filter(|args| args[0] == "accessibility")
    .map(|args| args[2] == true)
    .collect();
  assert_eq!(states, [true, false, true, false]);
}

#[test]
fn accessibility_disconnecting_one_client_keeps_the_other_windows_active() {
  let desktop = app("", &[], std::path::PathBuf::new());
  assert_eq!(
    desktop
      .js()
      .eval(
        r#"
    const { app, BrowserWindow } = __omapp;
    const a = new BrowserWindow(), b = new BrowserWindow(), seen = [];
    app.on('accessibility-support-changed', (_, on) => seen.push(on));
    __omappEvent('accessibilityClient', a.id, true);
    __omappEvent('accessibilityClient', b.id, true);
    __omappEvent('closed', a.id);
    const active = app.accessibilitySupportEnabled;
    __omappEvent('accessibilityClient', b.id, false);
    app.setAccessibilitySupportEnabled(true);
    __omappEvent('accessibilityClient', b.id, true);
    __omappEvent('accessibilityClient', b.id, false);
    JSON.stringify([active, seen, app.accessibilitySupportEnabled])
  "#,
        "test"
      )
      .unwrap(),
    "[true,[true,false,true],true]"
  );
}

#[test]
fn browser_window_properties_and_flags_follow_electron() {
  let code = "__omapp.app.whenReady().then(()=>{globalThis.win=new __omapp.BrowserWindow({title:'Start',fullscreenable:false,backgroundColor:'#80112233',tabbingIdentifier:'tabs'})})";
  let desktop = app(code, &[], std::path::PathBuf::new());
  desktop.commands();
  let eval = |desktop: &Desktop, script: &str| desktop.js().eval(script, "test").unwrap();
  // Windows and Linux ignore some of these setters: see electron_platform.rs.
  let mac = cfg!(target_os = "macos");
  let linux = cfg!(target_os = "linux");
  assert_eq!(
    eval(
      &desktop,
      "win.title = 'Next'; win.resizable = false; win.documentEdited = true; win.setEnabled(false); win.excludedFromShownWindowsMenu = true; win.setHiddenInMissionControl(true); win.fullScreenable = true; win.accessibleTitle = 'Reader'; JSON.stringify([win.getTitle(), win.title, win.isResizable(), win.resizable, win.fullScreenable, win.isEnabled(), win.isHiddenInMissionControl(), win.excludedFromShownWindowsMenu, win.accessibleTitle, win.tabbingIdentifier, win.getBackgroundColor(), win.getContentView() === win.contentView, win.getBrowserViews(), win.getBrowserView(), win.kiosk, win.shadow, win.isTabletMode()])"
    ),
    format!(
      r##"["Next","Next",false,false,true,{linux},{mac},true,"Reader","tabs","#112233",true,[],null,false,true,false]"##
    )
  );
  let commands: Vec<_> = [
    (true, serde_json::json!(["title", 1, "Next"])),
    (true, serde_json::json!(["resizable", 1, false])),
    (true, serde_json::json!(["edited", 1, true])),
    (!linux, serde_json::json!(["enabled", 1, false])),
    (true, serde_json::json!(["windowsMenu", 1, true])),
    (mac, serde_json::json!(["missionControl", 1, true])),
    (!linux, serde_json::json!(["fullScreenable", 1, true])),
    (true, serde_json::json!(["accessibleTitle", 1, "Reader"])),
  ]
  .into_iter()
  .filter_map(|(sent, command)| sent.then_some(command))
  .collect();
  assert_eq!(
    serde_json::Value::from(desktop.commands()),
    serde_json::Value::from(commands)
  );
  assert_eq!(
    eval(
      &desktop,
      "win.setKiosk(true); const view = new __omapp.View(); win.setContentView(view); let error; try { win.setBrowserView({}); } catch (e) { error = e.message; } JSON.stringify([win.isKiosk(), win.isFullScreen(), win.contentView === view, error])"
    ),
    r#"[true,true,true,"BrowserView is not supported. Use WebContentsView"]"#
  );
}

#[test]
fn navigation_restores_entries_across_bundled_documents() {
  let mut desktop = app(
    "__omapp.app.whenReady().then(()=>{globalThis.win=new __omapp.BrowserWindow(); win.loadFile('app:///a.html')})",
    &[("a.html", "<body>A</body>"), ("b.html", "<body>B</body>")],
    std::path::PathBuf::new(),
  );
  let run = |desktop: &mut Desktop, script: &str| {
    let renderer = desktop.views[&1].renderer.as_ref().unwrap();
    let value = renderer.eval(script, "test").unwrap();
    renderer.tick().unwrap();
    desktop.pump(None, None).unwrap();
    value
  };
  let state = "[document.body.textContent, location.pathname, navigation.activation.navigationType, navigation.activation.from?.index, navigation.currentEntry.index, navigation.entries().map(e => +e.sameDocument).join(''), history.state?.v, navigation.currentEntry.getState()?.get('v')].join()";
  let key = run(
    &mut desktop,
    "history.pushState({v:1}, '', '/route'); navigation.updateCurrentEntry({state:new Map([['v',2]])}); navigation.currentEntry.key",
  );
  run(
    &mut desktop,
    "navigation.navigate('/b.html', {state:new Map([['v',3]])}); 0",
  );
  assert_eq!(run(&mut desktop, state), "B,/b.html,push,1,2,001,,3");
  run(&mut desktop, "navigation.back(); 0");
  assert_eq!(run(&mut desktop, state), "A,/route,traverse,2,1,110,1,2");
  assert_eq!(run(&mut desktop, "navigation.currentEntry.key"), key);
  run(&mut desktop, "navigation.reload(); 0");
  assert_eq!(run(&mut desktop, state), "A,/route,reload,1,1,110,1,2");
  desktop.js().eval("win.reload()", "test").unwrap();
  desktop.pump(None, None).unwrap();
  assert_eq!(run(&mut desktop, "navigation.currentEntry.key"), key);
  assert_eq!(run(&mut desktop, state), "A,/route,reload,1,1,110,1,2");
  run(&mut desktop, "navigation.forward(); 0");
  assert_eq!(run(&mut desktop, state), "B,/b.html,traverse,1,2,001,,3");
  run(&mut desktop, "navigation.reload(); 0");
  assert_eq!(run(&mut desktop, state), "B,/b.html,reload,2,2,001,,3");
  run(
    &mut desktop,
    "navigation.navigate('/a.html',{history:'replace'}); 0",
  );
  assert_eq!(run(&mut desktop, state), "A,/a.html,replace,-1,2,001,,");
  assert_eq!(
    desktop
      .js()
      .eval("win.webContents.navigationHistory.length()", "test")
      .unwrap(),
    "3"
  );
  run(
    &mut desktop,
    "navigation.navigate('/missing.html').finished.catch(e=>globalThis.failed=e.name); 0",
  );
  assert_eq!(run(&mut desktop, "globalThis.failed"), "AbortError");
  run(
    &mut desktop,
    "navigation.navigate('/b.html'); window.stop(); 0",
  );
  assert_eq!(run(&mut desktop, "location.pathname"), "/a.html");
  desktop
    .js()
    .eval(
      "win.webContents.on('will-navigate', e => e.preventDefault())",
      "test",
    )
    .unwrap();
  desktop.pump(None, None).unwrap();
  run(
    &mut desktop,
    "navigation.navigate('/b.html').committed.catch(e=>globalThis.canceled=e.name); 0",
  );
  assert_eq!(run(&mut desktop, "globalThis.canceled"), "AbortError");
  desktop
    .js()
    .eval("win.load('<body>C</body>')", "test")
    .unwrap();
  desktop.pump(None, None).unwrap();
  assert_eq!(run(&mut desktop, state), "C,/,push,,0,1,,");
  run(
    &mut desktop,
    "history.pushState({v:4}, '', '/inline'); location.reload()",
  );
  assert_eq!(run(&mut desktop, state), "C,/inline,reload,1,1,11,4,");
}

#[test]
fn navigation_history_follows_documents_and_page_entries() {
  let code = "__omapp.app.whenReady().then(()=>{globalThis.win=new __omapp.BrowserWindow();globalThis.wc=win.webContents;globalThis.h=wc.navigationHistory})";
  let desktop = app(code, &[], std::path::PathBuf::new());
  desktop.commands();
  let eval = |script: &str| desktop.js().eval(script, "test").unwrap();
  let state = "JSON.stringify([h.getActiveIndex(), h.length(), h.canGoBack(), h.canGoForward(), h.getAllEntries().map(entry => entry.url + ' ' + entry.title)])";
  eval(
    "wc._event('committed', {url: 'file:///a.html'}); wc._event('title', 'A'); wc._event('committed', {url: 'file:///b.html'}); wc._event('in-page', {url: 'file:///b.html#x', index: 1, length: 2}); wc._event('in-page', {url: 'file:///b.html#y', index: 2, length: 3})",
  );
  assert_eq!(
    eval(state),
    r#"[3,4,true,false,["file:///a.html A","file:///b.html ","file:///b.html#x ","file:///b.html#y "]]"#
  );
  eval(
    "h.goBack(); wc._event('in-page', {url: 'file:///b.html#x', index: 1, length: 3}); h.goToIndex(0)",
  );
  assert_eq!(
    eval(state),
    r#"[2,4,true,true,["file:///a.html A","file:///b.html ","file:///b.html#x ","file:///b.html#y "]]"#
  );
  assert_eq!(
    eval(
      "globalThis.warns=[];globalThis.console={...console,warn:text=>warns.push(text)};[wc.canGoBack(),wc.canGoForward(),wc.canGoToOffset(-2),wc.canGoToOffset(-3),wc.canGoBack(),warns.length]+''"
    ),
    "true,true,true,false,true,3"
  );
  let commands = serde_json::Value::from(desktop.commands());
  assert_eq!(commands[0][3], "history.go(-1)");
  assert_eq!(commands[1][0], "loadFile");
  assert_eq!(commands[1][2], "file:///a.html");
  eval(
    "wc._event('committed', {url: 'file:///a.html'}); wc._event('committed', {url: 'file:///c.html'})",
  );
  assert_eq!(
    eval(&format!(
      "h.removeEntryAtIndex(1); h.removeEntryAtIndex(0) + ',' + {state}"
    )),
    r#"true,[0,1,false,false,["file:///c.html "]]"#
  );
}

#[test]
fn navigation_history_of_data_urls_follows_electron() {
  let code = "__omapp.app.whenReady().then(()=>{globalThis.win=new __omapp.BrowserWindow();globalThis.wc=win.webContents;globalThis.h=wc.navigationHistory})";
  let mut desktop = app(code, &[], std::path::PathBuf::new());
  let mut step = |script: &str| {
    desktop.js().eval(script, "test").unwrap();
    desktop.pump(None, None).unwrap();
    desktop.js().tick().unwrap();
    desktop
      .js()
      .eval(
        "JSON.stringify([h.getActiveIndex(), h.getAllEntries().map(entry => entry.url + ' ' + entry.title), wc.getURL()])",
        "test",
      )
      .unwrap()
  };
  let (a, b) = (
    "data:text/html,<title>A</title>a",
    "data:text/html,<title>B</title>b",
  );
  assert_eq!(
    step(&format!("wc.loadURL('{a}')")),
    format!(r#"[0,["{a} A"],"{a}"]"#)
  );
  assert_eq!(
    step(&format!("wc.loadURL('{b}')")),
    format!(r#"[1,["{a} A","{b} B"],"{b}"]"#)
  );
  assert_eq!(
    step(&format!("wc.loadURL('{b}')")),
    format!(r#"[1,["{a} A","{b} B"],"{b}"]"#)
  );
  assert_eq!(
    step("h.goBack()"),
    format!(r#"[0,["{a} A","{b} B"],"{a}"]"#)
  );
  assert_eq!(
    step("wc.loadURL('data:text/html,c')"),
    format!(r#"[1,["{a} A","data:text/html,c "],"data:text/html,c"]"#)
  );
  assert_eq!(
    step("h.removeEntryAtIndex(0)"),
    r#"[0,["data:text/html,c "],"data:text/html,c"]"#
  );
  assert_eq!(
    step(
      "h.restore({ entries: [{ url: 'data:text/html,d' }] }).catch(error => globalThis.failed = error.message)"
    ),
    r#"[0,["data:text/html,c "],"data:text/html,c"]"#
  );
  assert_eq!(
    desktop.js().eval("failed", "test").unwrap(),
    "Cannot restore history on webContents that have previously loaded a page."
  );
}

#[test]
fn app_proxy_gpu_and_sandbox_follow_electron() {
  let code = "globalThis.created=0;__omapp.app.on('session-created',()=>created++);__omapp.app.whenReady().then(async()=>{const {app,session}=__omapp;session.fromPartition('persist:one');session.fromPartition('persist:one');let sandbox;try{app.enableSandbox()}catch(error){sandbox=error.message}await app.setProxy({proxyRules:'http=a.test:81;b.test:82',proxyBypassRules:'<local>,skip.test'});const rules=await Promise.all(['http://example.com','https://example.com','http://intranet','https://x.skip.test','http://localhost'].map(url=>app.resolveProxy(url)));await app.setProxy({mode:'direct'});rules.push(await app.resolveProxy('http://example.com'));const pac=await app.setProxy({pacScript:'http://x/pac'}).catch(error=>error.message);await app.setProxy({mode:'system'});globalThis.result=JSON.stringify([created,sandbox,rules,pac,app.getGPUFeatureStatus().webgl,await app.getGPUInfo('none').catch(error=>error.message)])}).catch(error=>globalThis.result=String(error))";
  let desktop = app(code, &[], std::path::PathBuf::new());
  desktop.js().tick().unwrap();
  assert_eq!(
    desktop.js().eval("result", "test").unwrap(),
    r#"[1,"app.enableSandbox() can only be called before app is ready",["PROXY a.test:81","PROXY b.test:82","DIRECT","DIRECT","DIRECT","DIRECT"],"The proxy mode pac_script is not supported","unavailable_off","Invalid info type. Use 'basic' or 'complete'"]"#
  );
}

#[test]
fn protocol_handlers_sessions_notifications_and_menus_follow_electron() {
  let code = r#"__omapp.app.whenReady().then(async () => {
    const { protocol, net, session, Notification, Menu, MenuItem } = __omapp, s = session.defaultSession, result = [];
    protocol.handle('text', request => new Response(request.url, { headers: { 'content-type': 'text/plain' } }));
    protocol.handle('https', () => new Response('handled'));
    let twice; try { protocol.handle('TEXT', () => {}); } catch (error) { twice = error.message; }
    result.push(twice, protocol.isProtocolHandled('text'));
    for (const url of ['text://a/b', 'https://example.com']) { const response = await net.fetch(url); result.push(response.headers.get('content-type'), await response.text()); }
    protocol.unhandle('https'); protocol.unhandle('text');
    let gone; try { protocol.unhandle('text'); } catch (error) { gone = error.message; }
    result.push(protocol.isProtocolHandled('https'), gone, typeof protocol.registerFileProtocol);
    const notification = new Notification({ title: 'Title', id: 'one' });
    notification.body = 'Body';
    result.push(notification.id, notification.body, notification.subtitle, notification.hasReply, (await Notification.getHistory()).length);
    const item = new MenuItem({ role: 'copy' }), menu = Menu.buildFromTemplate([{ label: 'First' }, item]);
    result.push(menu.getItemCount(), menu.getIndexOfCommandId(item.commandId), item.getDefaultRoleAccelerator(), item.userAccelerator);
    let preload; try { s.registerPreloadScript({ type: 'frame', filePath: '/preload.js' }); } catch (error) { preload = error.message; }
    result.push(preload, s.getPreloadScripts().length, s.spellCheckerEnabled, s.addWordToSpellCheckerDictionary('word'), await s.extensions.loadExtension('/x').catch(error => error.message));
    s.setPreloads([]);
    try { s.setPreloads(['/preload.js']); } catch (error) { preload = error.message; }
    result.push(s.getPreloads().length, preload === result[18]);
    protocol.handle('text', request => new Response('request ' + request.url));
    result.push(await net.fetch('text://a/b', { bypassCustomProtocolHandlers: true }).then(() => 'fetched', () => 'bypassed'), await new Promise((resolve, reject) => { const request = net.request('text://a/c'); request.on('response', response => { let data = ''; response.on('data', chunk => data += chunk); response.on('end', () => resolve(response.statusCode + ' ' + data)); }); request.on('error', reject); request.end(); }));
    protocol.unhandle('text');
    result.push(protocol.registerStringProtocol('old', (request, callback) => callback({ data: request.method + ' ' + request.uploadData[0].bytes, mimeType: 'text/plain' })), protocol.registerFileProtocol('old', () => {}), protocol.isProtocolRegistered('old'), protocol.interceptBufferProtocol('https', (request, callback) => callback(Buffer.from(request.url))), protocol.isProtocolIntercepted('https'), protocol.isProtocolRegistered('https'));
    for (const [url, init] of [['old://x', { method: 'POST', body: 'data' }], ['https://example.com/']]) { const response = await net.fetch(url, init); result.push(response.headers.get('content-type') + ' ' + await response.text()); }
    protocol.registerStreamProtocol('stream', (request, callback) => callback({ statusCode: 201, headers: { 'x-a': 'b' }, data: { pipe() {}, async *[Symbol.asyncIterator]() { yield 'a'; yield 'b'; } } }));
    protocol.registerStringProtocol('fail', (request, callback) => callback({ error: -6 }));
    const streamed = await net.fetch('stream://x');
    result.push(streamed.status, streamed.headers.get('x-a'), await streamed.text(), await net.fetch('fail://y').catch(error => error.message), protocol.unregisterProtocol('old'), protocol.uninterceptProtocol('https'), protocol.isProtocolHandled('https'));
    let seen; protocol.handle('post', request => { seen = request.text().then(body => [request.method, request.headers.get('x-a'), body].join()); return new Response('<p>ok</p>'); });
    new __omapp.BrowserWindow().loadURL('post://x', { extraHeaders: 'X-A: b\n', postData: [{ type: 'rawData', bytes: Buffer.from('body') }] }).catch(() => {});
    result.push(await seen);
    globalThis.result = JSON.stringify(result);
  }).catch(error => globalThis.result = String(error))"#;
  let desktop = app(code, &[], std::path::PathBuf::new());
  for _ in 0..3 {
    desktop.js().tick().unwrap();
  }
  assert_eq!(
    desktop.js().eval("result", "test").unwrap(),
    r#"["Failed to register protocol: text",true,"text/plain","text://a/b","text/plain;charset=UTF-8","handled",false,"Failed to unregister protocol: text","function","one","Body","",false,0,2,1,"CommandOrControl+C",null,"Session preload scripts are not supported. Use webPreferences.preload or a <script type=\"preload\">",0,false,false,"Extensions are not supported",0,true,"bypassed","200 request text://a/c",true,false,true,true,true,false,"text/plain POST data","null https://example.com/",201,"b","ab","net::ERR_FILE_NOT_FOUND",true,true,false,"POST,b,body"]"#
  );
}

#[test]
fn net_request_origin_and_referrer_policy_follow_electron() {
  let code = r#"__omapp.app.whenReady().then(async () => {
    const { net, protocol } = __omapp;
    protocol.handle('http', request => new Response([request.headers.get('origin'), request.headers.get('referer')].join()));
    const send = (options, referer) => new Promise(resolve => {
      const request = net.request({ url: 'http://a.test/x', ...options });
      if (referer) request.setHeader('Referer', referer);
      request.on('response', response => { let data = ''; response.on('data', chunk => data += chunk); response.on('end', () => resolve(data)); });
      request.on('error', error => resolve(error.message));
      request.end();
    });
    const result = [];
    for (const method of ['GET', 'POST']) result.push(await send({ method, origin: 'https://b.test/page' }));
    for (const [referrerPolicy, referer] of [[undefined, 'https://b.test/p?q'], ['unsafe-url', 'https://b.test/p?q'], ['origin', 'https://b.test/p'], ['origin', 'https://b.test/'], ['no-referrer', 'http://a.test/p'], [undefined, 'http://a.test/p#h'], ['same-origin', 'http://a.test/p']])
      result.push(await send({ referrerPolicy }, referer));
    globalThis.result = JSON.stringify(result);
  }).catch(error => globalThis.result = String(error))"#;
  let desktop = app(code, &[], std::path::PathBuf::new());
  for _ in 0..3 {
    desktop.js().tick().unwrap();
  }
  assert_eq!(
    desktop.js().eval("result", "test").unwrap(),
    r#"[",","https://b.test,","net::ERR_BLOCKED_BY_CLIENT",",https://b.test/p?q","net::ERR_BLOCKED_BY_CLIENT",",https://b.test/","net::ERR_BLOCKED_BY_CLIENT",",http://a.test/p",",http://a.test/p"]"#
  );
}

#[test]
fn touch_bar_and_store_exports_are_safe() {
  let code = r#"__omapp.app.whenReady().then(async () => {
    const { TouchBar, ShareMenu, ImageView, inAppPurchase, pushNotifications, sharedTexture, ServiceWorkerMain, BrowserWindow } = __omapp;
    const button = new TouchBar.TouchBarButton({ label: 'Go' }), bar = new TouchBar({ items: [button] }), win = new BrowserWindow();
    win.setTouchBar(bar);
    let texture; try { sharedTexture.importSharedTexture({}); } catch (error) { texture = error.message; }
    const unsupported = []; for (const name of ['BrowserView', 'netLog']) try { __omapp[name]; } catch (error) { unsupported.push(error.message); }
    globalThis.result = JSON.stringify([TouchBar.TouchBarButton.name, button.label, bar.items.length, new ShareMenu({ texts: ['a'] }).sharingItem.texts, new ImageView() instanceof __omapp.View, inAppPurchase.canMakePayments(), await inAppPurchase.getProducts(['a']), await inAppPurchase.purchaseProduct('a'), await pushNotifications.registerForAPNSNotifications().catch(() => 'rejected'), texture, new ServiceWorkerMain().isDestroyed(), unsupported]);
  }).catch(error => globalThis.result = String(error))"#;
  let desktop = app(code, &[], std::path::PathBuf::new());
  desktop.js().tick().unwrap();
  assert_eq!(
    desktop.js().eval("result", "test").unwrap(),
    r#"["TouchBarButton","Go",1,["a"],true,false,[],false,"rejected","sharedTexture is not supported",true,["electron.BrowserView is not supported","electron.netLog is not supported"]]"#
  );
}
