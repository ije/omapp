use super::*;

#[test]
fn react_compiler_memoizes_page_components() {
  let dir = tempfile::tempdir().unwrap();
  let react = dir.path().join("node_modules/react");
  fs::create_dir_all(&react).unwrap();
  fs::write(
    react.join("package.json"),
    r#"{"main":"index.js","version":"18.3.1"}"#,
  )
  .unwrap();
  fs::write(react.join("index.js"), "").unwrap();
  fs::write(react.join("compiler-runtime.js"), "let cache; exports.c = size => cache ??= new Array(size).fill(Symbol.for('react.memo_cache_sentinel'));").unwrap();
  for name in ["jsx-runtime.js", "jsx-dev-runtime.js"] {
    fs::write(
      react.join(name),
      "exports.jsx = exports.jsxs = exports.jsxDEV = (type, props) => ({type, props});",
    )
    .unwrap();
  }
  fs::write(
    react.join("dependency.jsx"),
    "export function Dependency() { return <i />; }",
  )
  .unwrap();
  let entry = dir.path().join("page.tsx");
  fs::write(&entry, "import {Dependency} from 'react/dependency.jsx'; function Greeting({name}: {name: string}) { return <b>{name.toUpperCase()}</b>; } const a = Greeting({name: 'x'}); globalThis.result = [a === Greeting({name: 'x'}), a === Greeting({name: 'y'}), Dependency() === Dependency()].join(':');").unwrap();
  for (features, expected) in [
    ("[]", "false:false:false"),
    (r#"["reactCompiler"]"#, "true:false:false"),
  ] {
    fs::write(
      dir.path().join("package.json"),
      format!(r#"{{"name":"react_compiler","features":{features}}}"#),
    )
    .unwrap();
    if features != "[]" {
      let error = compile(&entry, Realm::Renderer, None, Rc::default(), false, None)
        .unwrap_err()
        .to_string();
      assert!(error.contains("React 18.3.1"), "{error}");
      fs::write(
        react.join("package.json"),
        r#"{"main":"index.js","version":"19.0.0"}"#,
      )
      .unwrap();
    }
    for production in [false, true] {
      let files = compile(
        &entry,
        Realm::Renderer,
        None,
        Rc::default(),
        production,
        None,
      )
      .unwrap();
      let engine = omapp_runtime::host::context::JsContext::new(
        omapp_runtime::engine::LightJs::load().unwrap(),
        Rc::default(),
        omapp_runtime::engine::Role::Main,
      )
      .unwrap();
      engine.load_bundle(&files, "test").unwrap();
      assert_eq!(
        engine.eval("result", "test").unwrap(),
        expected,
        "{features}"
      );
    }
  }
}

#[test]
fn declarative_lifecycle() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("app.ts");
  fs::write(&entry, "export { default } from './config';").unwrap();
  fs::write(
    dir.path().join("dependency.ts"),
    "globalThis.calls = []; export default { ready: false, fetch: false };",
  )
  .unwrap();
  for production in [false, true] {
    for startup in [
      "",
      "await app.whenReady(); await new Promise(resolve => setTimeout(resolve, 5));",
    ] {
      fs::write(dir.path().join("config.ts"), format!(r#"
                    import {{ app, BrowserWindow }} from 'omapp';
                    import './dependency';
                    if (app.hasWindows !== false || app.platform !== process.platform) throw Error('initial app');
                    app.on('ready', () => calls.push('event'));
                    {startup}
                    export default {{
                        async ready(instance) {{
                            if (instance !== app || !app.isReady()) throw Error('ready app');
                            new BrowserWindow({{ width: 800, height: 600 }}).loadFile('index.html');
                            if (app.hasWindows !== true) throw Error('created window');
                            await new Promise(resolve => setTimeout(resolve, 5));
                            calls.push('ready');
                        }},
                        activate(instance) {{
                            if (instance !== app) throw Error('activate app');
                            if (!app.hasWindows) new BrowserWindow();
                            calls.push('activate');
                        }},
                        windowClose(instance) {{
                            if (instance !== app) throw Error('closed app');
                            calls.push('closed:' + app.hasWindows);
                            if (!app.hasWindows) instance.quit();
                        }},
                    }};
                "#)).unwrap();
      let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
      let host = Rc::new(RefCell::new(omapp_runtime::host::Host::default()));
      let engine = omapp_runtime::host::context::JsContext::new(
        omapp_runtime::engine::LightJs::load().unwrap(),
        host.clone(),
        omapp_runtime::engine::Role::Main,
      )
      .unwrap();
      engine.load_bundle(&files, "app.js").unwrap();
      engine.eval("__omappEvent('ready')", "test").unwrap();
      let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
      while engine.eval("__omappPending()", "test").unwrap() == "true" {
        engine.tick().unwrap();
        assert!(
          std::time::Instant::now() < deadline,
          "Lifecycle startup timed out"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
      }
      assert_eq!(engine.eval("calls.join()", "test").unwrap(), "event,ready");
      engine.eval("__omappEvent('activate');new __omapp.BrowserWindow();__omappEvent('closed',1);__omappEvent('closed',2);__omappEvent('closed',2);__omappEvent('activate');__omappEvent('closed',3);__omappEvent('ready')", "test").unwrap();
      assert_eq!(
        engine.eval("calls.join()", "test").unwrap(),
        "event,ready,activate,closed:true,closed:false,activate,closed:false,event"
      );
      let host = host.borrow();
      assert_eq!(
        host
          .commands
          .iter()
          .filter(|command| command["op"] == "quit")
          .count(),
        2
      );
      assert!(
        host
          .commands
          .iter()
          .any(|command| command["args"] == json!(["loadFile", 1, "index.html", 1]))
      );
    }
  }
}

#[test]
fn declarative_fetch() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("app.ts");
  for production in [false, true] {
    let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = socket.local_addr().unwrap().port();
    fs::write(&entry, format!(r#"
                export default {{
                    port: {port},
                    hostname: '127.0.0.1',
                    async ready(app) {{
                        const response = await fetch('http://127.0.0.1:{port}/hello', {{ method: 'POST', body: 'world' }});
                        if (response.status !== 201 || await response.text() !== '/hello:world') throw Error('declared fetch');
                        app.quit();
                    }},
                    async fetch(req) {{
                        return new Response(new URL(req.url).pathname + ':' + await req.text(), {{ status: 201 }});
                    }},
                }};
            "#)).unwrap();
    let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
    drop(socket);
    assert_eq!(
      omapp_runtime::desktop::Desktop::new(&files)
        .unwrap()
        .check()
        .unwrap(),
      0
    );
  }
}

#[test]
fn declarative_errors() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("app.ts");
  for production in [false, true] {
    for (source, message) in [
      (
        "export default { ready: true }",
        "Expected a function for ready",
      ),
      (
        "export default { activate: 1 }",
        "Expected a function for activate",
      ),
      (
        "export default { windowClose: null }",
        "Expected a function for windowClose",
      ),
      (
        "export default { fetch: false }",
        "Expected a function for fetch",
      ),
      ("export default { fetch() {}, port: -1 }", "Invalid port"),
      (
        "export default { async ready() { await new Promise(resolve => setTimeout(resolve, 5)); throw Error('ready failed'); } }",
        "ready failed",
      ),
    ] {
      fs::write(&entry, source).unwrap();
      let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
      let error = match omapp_runtime::desktop::Desktop::new(&files) {
        Ok(desktop) => desktop.check().unwrap_err(),
        Err(error) => error,
      };
      assert!(format!("{error:#}").contains(message), "{error:#}");
    }
  }
}

#[test]
fn declarative_handlers_are_main_only() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("app.ts");
  fs::write(&entry, "export default { ready: false, fetch: false };").unwrap();
  for production in [false, true] {
    for (realm, role) in [
      (Realm::Preload, omapp_runtime::engine::Role::Preload(1)),
      (Realm::Renderer, omapp_runtime::engine::Role::Renderer(1)),
    ] {
      let files = compile(&entry, realm, None, Rc::default(), production, None).unwrap();
      let host = Rc::new(RefCell::new(omapp_runtime::host::Host::default()));
      host.borrow().store.borrow_mut().pages.insert(
        1,
        omapp_runtime::render::Page {
          doc: Document::parse("<body></body>"),
          dirty: false,
          ..Default::default()
        },
      );
      let engine = omapp_runtime::host::context::JsContext::new(
        omapp_runtime::engine::LightJs::load().unwrap(),
        host,
        role,
      )
      .unwrap();
      engine.load_bundle(&files, "app.js").unwrap();
      assert_eq!(
        engine.eval("typeof __omappStart", "test").unwrap(),
        "undefined"
      );
    }
  }
}

#[test]
fn builtin_web_contents_view_exports() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("app.ts");
  for module in ["omapp", "electron"] {
    fs::write(&entry, format!("import omapp, {{ View, WebContentsView, BrowserWindow }} from '{module}'; if (omapp.WebContentsView !== WebContentsView || !(WebContentsView.prototype instanceof View) || typeof WebContentsView.prototype.loadURL !== 'undefined' || typeof View.prototype.addChildView !== 'function') throw Error('WebContentsView API'); omapp.app.whenReady().then(() => {{ const win = new BrowserWindow(); if (!(win.contentView instanceof View)) throw Error('contentView'); globalThis.checked = true; }});")).unwrap();
    for production in [false, true] {
      let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
      let engine = omapp_runtime::host::context::JsContext::new(
        omapp_runtime::engine::LightJs::load().unwrap(),
        Rc::default(),
        omapp_runtime::engine::Role::Main,
      )
      .unwrap();
      engine.load_bundle(&files, "view-test").unwrap();
      engine.eval("__omappEvent('ready')", "test").unwrap();
      engine.tick().unwrap();
      assert_eq!(engine.eval("checked", "test").unwrap(), "true");
    }
  }
}

#[test]
fn builtin_glob_matches_and_scans() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().join("files");
  for name in [
    "index.ts",
    ".env.ts",
    ".cache/x.ts",
    "src/a.ts",
    "src/sub/🍎.tsx",
    "src/sub/b.js",
  ] {
    let file = root.join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, "").unwrap();
  }
  for i in 1..=6 {
    let dir = root.join(format!("dir{i}"));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("data.json"), "").unwrap();
  }
  #[cfg(unix)]
  {
    use std::os::unix::fs::symlink;
    symlink("src", root.join("link")).unwrap();
    symlink("index.ts", root.join("alias")).unwrap();
    symlink("..", root.join("src/cycle")).unwrap();
    symlink("missing", root.join("broken")).unwrap();
  }
  let entry = dir.path().join("app.ts");
  fs::write(&entry, r#"
    import omapp, { Glob } from 'omapp';
    import assert from 'node:assert/strict';
    import { join, sep } from 'node:path';
    const cwd = globalThis.root;
    assert.equal(omapp.Glob, Glob);
    const glob = new Glob('**/*.ts');
    assert(glob.match('index.ts') && glob.match('src/a.ts') && !glob.match('src/a.tsx'));
    assert(!new Glob('*.ts').match('src/a.ts'));
    assert(new Glob('src/**/?.{ts,{js,tsx}}').match('src/sub/🍎.tsx'));
    assert(new Glob('[a-c][!0-9][^4-9]').match('bc2'));
    assert(new Glob('v{01..10..2}.{a..c}').match('v03.b'));
    assert(!new Glob('v{01..10..2}').match('v04'));
    assert(new Glob('+(ab|c)@(x|y)?(z)*(d)').match('abccxzdd'));
    assert(!new Glob('!(*.test).ts').match('x.test.ts'));
    assert(new Glob('!*.ts').match('foo.js'));
    assert(new Glob('\\!file\\*').match('!file*'));
    assert(new Glob('**/*.{ts,tsx}').match('a/b.tsx'));
    assert.throws(() => new Glob(0), TypeError);
    assert.throws(() => glob.match(null), TypeError);
    assert.throws(() => glob.scanSync({ cwd: 0 }), TypeError);
    assert.throws(() => glob.scanSync('x\0y'), TypeError);
    const expected = ['index.ts', join('src', 'a.ts')];
    assert.deepEqual([...glob.scanSync(cwd)].sort(), expected);
    assert.deepEqual([...new Glob('**/*.{ts,tsx}').scanSync(cwd)].sort(), [...expected, join('src','sub','🍎.tsx')]);
    assert.deepEqual([...new Glob('./*.ts').scanSync(cwd)], ['.' + sep + 'index.ts']);
    assert.deepEqual([...glob.scanSync({ cwd, dot: true })].sort(), [join('.cache','x.ts'), '.env.ts', ...expected]);
    assert.deepEqual([...new Glob('**/.*.ts').scanSync(cwd)], ['.env.ts']);
    assert.deepEqual([...new Glob('src/*/').scanSync({ cwd, onlyFiles: false })], [join('src', 'sub')]);
    assert.deepEqual([...new Glob('src/**/**/?.{tsx,js}').scanSync(cwd)].sort(), [join('src','sub','b.js'), join('src','sub','🍎.tsx')]);
    assert.deepEqual([...new Glob('src/**/*.ts').scanSync({ cwd, absolute: true })], [join(cwd, 'src', 'a.ts')]);
    assert.deepEqual([...new Glob(join(cwd, '*.ts')).scanSync()], [join(cwd, 'index.ts')]);
    if (process.platform !== 'win32') {
      assert.deepEqual([...new Glob('alias').scanSync(cwd)], ['alias']);
      assert.deepEqual([...new Glob('**/alias').scanSync(cwd)], []);
      assert.deepEqual([...new Glob('**/link/*.ts').scanSync(cwd)], []);
      assert.deepEqual([...new Glob('link/*.ts').scanSync(cwd)], ['link/a.ts']);
      assert.deepEqual([...glob.scanSync({ cwd, followSymlinks: true })].sort(), ['index.ts','link/a.ts','src/a.ts']);
      assert.throws(() => glob.scanSync({ cwd, followSymlinks: true, throwErrorOnBrokenSymlink: true }), { code: 'ENOENT' });
    }
    const found = [];
    for await (const file of glob.scan(cwd)) found.push(file);
    assert.deepEqual(found.sort(), expected);
    const json = new Glob('dir{1..6}/**/data.json');
    const paths = Array.from({ length: 6 }, (_, i) => join('dir' + (i + 1), 'data.json'));
    assert.deepEqual([...json.scanSync(cwd)].sort(), paths);
    const scans = await Promise.all(Array.from({ length: 8 }, () => Array.fromAsync(json.scan({ cwd }))));
    for (const files of scans) assert.deepEqual(files.sort(), paths);
    assert.deepEqual(await Array.fromAsync(new Glob('**/*.missing').scan({ cwd })), []);
    await assert.rejects(Array.fromAsync(glob.scan(join(cwd,'missing'))), { code: 'ENOENT' });
    globalThis.done = true;
  "#).unwrap();
  for production in [false, true] {
    let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
    let engine = omapp_runtime::host::context::JsContext::new(
      omapp_runtime::engine::LightJs::load().unwrap(),
      Rc::default(),
      omapp_runtime::engine::Role::Main,
    )
    .unwrap();
    engine
      .eval(&format!("globalThis.root = {}", json!(root)), "test")
      .unwrap();
    engine.load_bundle(&files, "glob-test").unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while engine.eval("globalThis.done", "test").unwrap() != "true" {
      engine.tick().unwrap();
      assert!(std::time::Instant::now() < deadline);
      std::thread::sleep(std::time::Duration::from_millis(1));
    }
  }
}

#[test]
fn builtin_serve_export() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("app.ts");
  fs::write(&entry, "import omapp, { serve } from 'omapp'; if (omapp.serve !== serve) throw Error('serve export'); const server = serve({ fetch: (req: Request) => new Response('hello world', {}), port: 0 }); globalThis.port = server.port; server.stop();").unwrap();
  for production in [false, true] {
    let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
    let engine = omapp_runtime::host::context::JsContext::new(
      omapp_runtime::engine::LightJs::load().unwrap(),
      Rc::default(),
      omapp_runtime::engine::Role::Main,
    )
    .unwrap();
    engine.load_bundle(&files, "serve-test").unwrap();
    assert!(
      engine
        .eval("port", "serve-test")
        .unwrap()
        .parse::<u16>()
        .unwrap()
        > 0
    );
    // After a collection the engine asks for no wake of its own.
    engine.collect_garbage();
    assert_eq!(engine.tick().unwrap(), -1);
  }
}

#[test]
fn preload_bridge_survives_minification() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("app.ts");
  fs::write(&entry,"import {app,BrowserWindow,ipcMain} from 'electron';ipcMain.handle('sum',(_event,a,b)=>a+b);ipcMain.handle('echo',(event,value)=>event.sender.send('echo',value));app.whenReady().then(()=>new BrowserWindow().loadFile(import.meta.resolve('./index.html')));").unwrap();
  fs::write(dir.path().join("index.html"),r#"<html><head><script type="preload" src="./preload.ts"></script></head><body><p id="result">waiting</p><script type="module" src="./page.ts"></script></body></html>"#).unwrap();
  fs::write(dir.path().join("preload.ts"),"import {contextBridge,ipcRenderer} from 'electron';contextBridge.exposeInMainWorld('bridge',{sum:(a,b)=>ipcRenderer.invoke('sum',a,b),echo:value=>ipcRenderer.invoke('echo',value),subscribe:callback=>{const listener=(_event,value)=>callback(value);ipcRenderer.on('echo',listener);return()=>{ipcRenderer.off('echo',listener)}}});").unwrap();
  fs::write(dir.path().join("page.ts"),"const values=[];const off=bridge.subscribe(value=>values.push(value));if(typeof off!=='function')throw Error('cleanup');if(await bridge.sum(20,22)!==42)throw Error('sum');await bridge.echo('first');off();await bridge.echo('second');if(values.join()!=='first')throw Error('events');document.getElementById('result').textContent='ok';").unwrap();
  for production in [false, true] {
    let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
    assert_eq!(
      omapp_runtime::desktop::Desktop::new(&files)
        .unwrap()
        .check()
        .unwrap(),
      0
    );
  }
}

#[test]
fn package_preload_exports_cross_isolated_contexts() {
  let dir = tempfile::tempdir().unwrap();
  let source = dir.path().join("src");
  fs::create_dir(&source).unwrap();
  fs::write(
    dir.path().join("package.json"),
    r##"{"name":"my_app","preload":"./preload.ts","imports":{"#preload":"./preload.ts"}}"##,
  )
  .unwrap();
  fs::write(
    dir.path().join("native.ts"),
    "import {basename} from 'node:path'; export const native = () => basename('/a/b');",
  )
  .unwrap();
  let entry = source.join("main.ts");
  fs::write(&entry, "import {app,BrowserWindow} from 'electron';app.whenReady().then(()=>{for(let i=0;i<2;i++)new BrowserWindow().loadFile('./index.html')});").unwrap();
  fs::write(source.join("index.html"), r#"<script type="preload">import {foo} from '../preload';if(foo()!=='24.0.0')throw Error('manual preload');</script><script type="module" src="./page.ts"></script><script type="module">import {foo} from '../preload';if(foo()!=='24.0.0')throw Error('second script');</script>"#).unwrap();
  fs::write(source.join("exports.ts"), "export * from '../preload.ts';").unwrap();
  fs::write(source.join("page.ts"), r##"
        import defaults, {foo, next, callback, config, fail, later} from '../preload';
        import * as api from '#preload';
        import {native} from './exports';
        if (foo() !== '24.0.0' || native() !== 'b' || defaults.answer() !== 42) throw Error('exports');
        if (typeof process !== 'undefined' || typeof __omapp !== 'undefined' || typeof privatePreload !== 'undefined') throw Error('isolation');
        if (next() !== 1 || api.next() !== 2) throw Error('per-page state');
        if (callback(value => value + 1) !== 42 || await later() !== 43) throw Error('callbacks');
        config.nested.value = 0;
        if (defaults.value() !== 7) throw Error('copy');
        let caught = false;
        try { fail(); } catch (error) { caught = error instanceof TypeError && error.message === 'preload error'; }
        if (!caught) throw Error('errors');
        const dynamic = await import('../preload.ts');
        if (dynamic !== api || dynamic.foo !== foo || Object.keys(api).includes('module.exports')) throw Error('namespace');
    "##).unwrap();
  for asynchronous in [false, true] {
    fs::write(
      dir.path().join("preload.ts"),
      format!(
        r#"
            export * from './native';
            globalThis.privatePreload = (globalThis.privatePreload ?? 0) + 1;
            if (globalThis.privatePreload !== 1) throw Error('duplicate preload');
            {}
            let count = 0;
            export function foo() {{ return process.versions.node; }}
            export const next = () => ++count;
            export const callback = fn => fn(41);
            export const config = {{ nested: {{ value: 7 }} }};
            export const fail = () => {{ throw new TypeError('preload error'); }};
            export async function later() {{ return 43; }}
            export default {{ answer: () => 42, value: () => config.nested.value }};
        "#,
        if asynchronous {
          "await new Promise(resolve => setTimeout(resolve, 1));"
        } else {
          ""
        }
      ),
    )
    .unwrap();
    for production in [false, true] {
      let watched = Rc::default();
      let files = compile(&entry, Realm::Main, None, watched, production, None).unwrap();
      assert_eq!(
        omapp_runtime::desktop::Desktop::new(&files)
          .unwrap()
          .check()
          .unwrap(),
        0,
        "production={production}, asynchronous={asynchronous}"
      );
    }
  }
}

#[test]
fn window_preload_runs_after_the_package_preload() {
  let dir = tempfile::tempdir().unwrap();
  fs::write(
    dir.path().join("package.json"),
    r#"{"preload":"./shared.ts"}"#,
  )
  .unwrap();
  fs::write(dir.path().join("state.ts"),
    "globalThis.loads=(globalThis.loads??0)+1;export const order=[];export const loads=globalThis.loads;").unwrap();
  fs::write(
    dir.path().join("shared.ts"),
    "import {order} from './state';order.push('package');export const read=()=>order.join();",
  )
  .unwrap();
  fs::write(dir.path().join("preload.ts"),
    "import {contextBridge} from 'electron';import {order,loads} from './state';order.push('window');contextBridge.exposeInMainWorld('api',{loads,node:process.versions.node,dynamic:async()=>(await import('./state')).order.join()});").unwrap();
  fs::write(dir.path().join("index.html"), r#"
    <script type="preload">import {order} from './state';order.push('html');</script>
    <script type="module">
      import {read} from './shared';import {order,loads} from './state';
      order.push('page');
      const want=new URLSearchParams(location.search).get('preload')==='1';
      const expected=want?'package,html,window':'package,html';
      if(read()!==expected||order.join()!=='page'||loads!==1||typeof process!=='undefined')throw Error('module state '+location.search);
      if(want?api.loads!==1||api.node!=='24.0.0'||await api.dynamic()!==expected:'api' in window)throw Error('window preload '+location.search);
    </script>"#).unwrap();
  let entry = dir.path().join("main.ts");
  fs::write(&entry, r#"
    import {app, BrowserWindow} from 'electron';
    import path from 'node:path';
    import {fileURLToPath} from 'node:url';
    function early() { return new BrowserWindow({webPreferences: {preload: later}}); }
    const preload = path.join(__dirname, 'preload.js');
    const later = path.join(__dirname, 'preload.ts');
    const preloadPath = fileURLToPath(new URL('./preload.ts', import.meta.url));
    app.whenReady().then(async () => {
      const options = {show: false, webPreferences: {sandbox: true, preload: path.join(__dirname, 'preload')}};
      const windows = [
        new BrowserWindow(options),
        new BrowserWindow({webPreferences: {preload: import.meta.resolve('./preload.ts')}}),
        new BrowserWindow({webPreferences: {preload: fileURLToPath(new URL('./preload.ts', import.meta.url))}}),
        new BrowserWindow({webPreferences: {preload}}),
        new BrowserWindow({webPreferences: {preload: preloadPath}}),
        early(),
      ];
      for (const win of windows) await win.loadFile('./index.html', {query: {preload: '1'}});
      await windows[0].loadFile('./index.html', {query: {preload: '1'}});
      await windows[0].loadURL('data:text/html,<script type="module">if("api" in window)throw Error("HTML string")</script>');
      await new BrowserWindow().loadFile('./index.html');
      app.exit(7);
    });
  "#).unwrap();
  for production in [false, true] {
    let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
    assert_eq!(
      omapp_runtime::desktop::Desktop::new(&files)
        .unwrap()
        .check()
        .unwrap(),
      7,
      "production={production}"
    );
  }
}

// The CSP of a page can block `eval`, so the scripts of a web view have functions in both modes.
#[test]
fn web_view_scripts_need_no_eval() {
  let dir = tempfile::tempdir().unwrap();
  fs::write(dir.path().join("dep.js"), "export const value = 'é';").unwrap();
  fs::write(dir.path().join("common.cjs"), "module.exports = 1;").unwrap();
  for name in ["guest.js", "page.js"] {
    fs::write(
      dir.path().join(name),
      "import {value} from './dep.js'; import one from './common.cjs'; export default [value, one];",
    )
    .unwrap();
  }
  let entry = dir.path().join("main.js");
  fs::write(&entry, "import {WebContentsView} from 'electron'; import path from 'node:path'; new WebContentsView({webPreferences: {preload: path.join(__dirname, 'guest.js'), pageScript: path.join(__dirname, 'page.js')}});").unwrap();
  for production in [false, true] {
    let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
    let scripts: Vec<_> = files
      .values()
      .filter(|code| code.starts_with("/*omapp:"))
      .collect();
    assert_eq!(scripts.len(), 2, "production={production}");
    for code in scripts {
      assert!(
        code.contains("factory") && !code.contains("\"code\":") && !code.contains("source:"),
        "production={production}: {code}"
      );
      let allocator = oxc_allocator::Allocator::default();
      let parsed = oxc_parser::Parser::new(&allocator, code, oxc_span::SourceType::cjs()).parse();
      assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    }
  }
}

#[test]
fn webview_preloads_become_guest_scripts() {
  let dir = tempfile::tempdir().unwrap();
  for name in ["a.js", "b.js", "c.js"] {
    fs::write(
      dir.path().join(name),
      format!("const {{contextBridge, ipcRenderer}} = require('electron'); contextBridge.exposeInMainWorld('api', {{}}); ipcRenderer.send('{name}');"),
    )
    .unwrap();
  }
  let entry = dir.path().join("main.js");
  fs::write(&entry, "import path from 'node:path'; import c from './c.js?guest'; const b = path.join(__dirname, 'b.js'); export default c; contents.on('will-attach-webview', (event, preferences) => { preferences.preload = event.a ? path.join(__dirname, 'a.js') : b; });").unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  for name in ["a.js", "b.js", "c.js"] {
    let scripts =
      (files.values()).filter(|code| code.starts_with("/*omapp:preload*/") && code.contains(name));
    assert_eq!(scripts.count(), 1, "{name}");
  }
  fs::write(&entry, "import path from 'node:path'; contents.on('will-attach-webview', (event, preferences) => { preferences.preload = path.join(__dirname, 'missing.js'); });").unwrap();
  let error = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap_err();
  assert!(error.to_string().contains("Cannot find the preload"));
}

#[test]
fn missing_preloads_fail_the_build() {
  let dir = tempfile::tempdir().unwrap();
  let module = dir.path().join("node_modules/pkg");
  fs::create_dir_all(&module).unwrap();
  fs::write(module.join("package.json"), r#"{"main":"index.js"}"#).unwrap();
  fs::write(module.join("index.js"), "import path from 'node:path';export const options={webPreferences:{preload:path.join(__dirname,'missing.js')}};const workerPath=path.join(__dirname,'dist','worker.js');export const start=()=>new Worker(workerPath);").unwrap();
  let entry = dir.path().join("main.ts");
  for (code, fails) in [
    (
      "if (process.env.NEVER) new BrowserWindow({webPreferences: {preload: path.join(__dirname, 'missing.js')}});",
      true,
    ),
    (
      "new WebContentsView({webPreferences: {preload: path.join(__dirname, 'missing.js')}});",
      true,
    ),
    ("import {options} from 'pkg'; console.log(options);", false),
    (
      "let file = process.argv[0]; new BrowserWindow({webPreferences: {preload: file}});",
      false,
    ),
    (
      "const file = path.join(__dirname, 'dist', 'worker.js'); new Worker(file);",
      true,
    ),
    (
      "new Worker(path.join(__dirname, 'dist', 'worker.js'));",
      true,
    ),
    ("import {start} from 'pkg'; start();", false),
  ] {
    fs::write(&entry, format!("import {{BrowserWindow, WebContentsView}} from 'electron'; import path from 'node:path'; {code}")).unwrap();
    let result = compile(&entry, Realm::Main, None, Rc::default(), false, None);
    assert_eq!(result.is_err(), fails, "{code}");
    if let Err(error) = result {
      assert!(error.to_string().contains("Cannot find the"), "{error:#}");
    }
  }
}

#[test]
fn window_open_and_modifier_clicks_ask_the_open_handler() {
  omapp_runtime::host::context::expose_hooks();
  let dir = tempfile::tempdir().unwrap();
  fs::write(
    dir.path().join("preload.ts"),
    "import {contextBridge} from 'electron';contextBridge.exposeInMainWorld('api',{ok:1});",
  )
  .unwrap();
  fs::write(dir.path().join("index.html"), "<a id='link' href='./child.html'>child</a><script type='module'>const link=document.getElementById('link');link.dispatchEvent(new MouseEvent('click',{metaKey:true,bubbles:true,cancelable:true}));link.dispatchEvent(new MouseEvent('click',{shiftKey:true,bubbles:true,cancelable:true}));link.dispatchEvent(new MouseEvent('click',{ctrlKey:true,bubbles:true,cancelable:true}));__omappDispatch('pointerdown',[link._id],{button:1,buttons:4});__omappDispatch('pointerup',[link._id],{button:1,buttons:0});open('./child.html');open(new URLSearchParams(location.search).get('file'));</script>").unwrap();
  fs::write(
    dir.path().join("child.html"),
    "<script type='module'>if(window.api?.ok!==1)throw Error('child preload');</script>",
  )
  .unwrap();
  fs::write(
    dir.path().join("plain.html"),
    "<script type='module'>if('api' in window)throw Error('file child');</script>",
  )
  .unwrap();
  let entry = dir.path().join("main.ts");
  fs::write(&entry, r#"
    import {app, BrowserWindow} from 'electron';
    import path from 'node:path';
    import {pathToFileURL} from 'node:url';
    const dispositions = [], seen = [], child = import.meta.resolve('./child.html');
    let loads = 0;
    app.whenReady().then(() => {
      const win = new BrowserWindow({show: false});
      win.webContents.on('will-navigate', (event, url) => { seen.push(url); event.preventDefault(); });
      win.webContents.setWindowOpenHandler(({disposition}) => {
        dispositions.push(disposition);
        return {action: 'allow', overrideBrowserWindowOptions: {show: false, webPreferences: {preload: path.join(__dirname, 'preload.ts')}}};
      });
      app.on('web-contents-created', (_event, contents) => contents.on('did-finish-load', () => {
        // On macOS Ctrl+click is a context menu click, so it navigates the window like a plain click.
        const mac = process.platform === 'darwin', want = ['background-tab', 'new-window', ...mac ? [] : ['background-tab'], 'background-tab', 'foreground-tab', 'foreground-tab'];
        if (++loads < want.length) return;
        app.exit(dispositions.join() === want.join() && seen.join() === (mac ? child : '') ? 7 : 3);
      }));
      win.loadFile('./index.html', {query: {file: pathToFileURL(path.join(__dirname, 'plain.html')).href}});
    });
  "#).unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  assert_eq!(
    omapp_runtime::desktop::Desktop::new(&files)
      .unwrap()
      .check()
      .unwrap(),
    7
  );
}

#[test]
fn will_navigate_lets_main_open_other_urls() {
  let dir = tempfile::tempdir().unwrap();
  fs::write(dir.path().join("index.html"), "<a id='out' href='https://example.com/'>out</a><a id='script' href='javascript:void 0'>script</a><a id='next' href='./next.html'>next</a><script type='module'>for(const id of ['out','script','next'])document.getElementById(id).click();</script>").unwrap();
  fs::write(dir.path().join("next.html"), "<script type='module'>location.href='https://example.com/next';location.href='./last.html';</script>").unwrap();
  fs::write(dir.path().join("last.html"), "<p>last</p>").unwrap();
  let entry = dir.path().join("main.ts");
  fs::write(&entry, r#"
    import {app, BrowserWindow} from 'electron';
    const opened = [], seen = [], pages = [import.meta.resolve('./next.html'), import.meta.resolve('./last.html')];
    // An app calls shell.openExternal(url) here. The test only records the URL.
    const openExternal = url => opened.push(url);
    app.whenReady().then(() => {
      const win = new BrowserWindow({show: false});
      win.webContents.on('will-navigate', (event, url) => {
        seen.push(url);
        if (event.url !== url || event.isSameDocument) app.exit(2);
        if (!url.startsWith('app:')) {
          event.preventDefault();
          openExternal(url);
        }
      });
      win.webContents.on('did-navigate', (_event, url) => {
        if (!url.endsWith('/last.html')) return;
        const want = 'https://example.com/,app:///next.html,https://example.com/next,app:///last.html';
        app.exit(seen.join() === want && opened.join() === 'https://example.com/,https://example.com/next' ? 7 : 3);
      });
      win.loadFile('./index.html');
    });
  "#).unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  assert_eq!(
    omapp_runtime::desktop::Desktop::new(&files)
      .unwrap()
      .check()
      .unwrap(),
    7
  );
}

#[test]
fn package_preload_validates_metadata_and_runs_without_imports() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("main.ts");
  fs::write(&entry, "import {app,BrowserWindow} from 'electron';app.whenReady().then(()=>new BrowserWindow().loadFile('./index.html'));").unwrap();
  fs::write(
        dir.path().join("index.html"),
        "<script>if(document.body.getAttribute('data-preload')!=='yes')throw Error('missing preload');</script>",
    )
    .unwrap();
  fs::write(
        dir.path().join("preload.ts"),
        "document.body.setAttribute('data-preload','yes');export function foo(){return process.versions.node}",
    )
    .unwrap();
  for value in [json!(null), json!(1), json!(""), json!("./missing.ts")] {
    fs::write(
      dir.path().join("package.json"),
      json!({"preload":value}).to_string(),
    )
    .unwrap();
    let error = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap_err();
    assert!(
      error.to_string().contains("package.json preload"),
      "{error:#}"
    );
  }
  fs::write(
    dir.path().join("package.json"),
    r#"{"preload":"./preload.ts"}"#,
  )
  .unwrap();
  for production in [false, true] {
    let watched = Rc::new(RefCell::new(BTreeSet::new()));
    let files = compile(&entry, Realm::Main, None, watched.clone(), production, None).unwrap();
    assert!(
      watched
        .borrow()
        .contains(&dir.path().join("preload.ts").canonicalize().unwrap())
    );
    assert_eq!(
      omapp_runtime::desktop::Desktop::new(&files)
        .unwrap()
        .check()
        .unwrap(),
      0
    );
  }
}

#[test]
fn package_preload_dynamic_imports_follow_watch_changes() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("main.ts");
  fs::write(&entry, "import {app,BrowserWindow} from 'electron';app.whenReady().then(()=>new BrowserWindow().loadFile('./index.html'));").unwrap();
  fs::write(
    dir.path().join("package.json"),
    r#"{"preload":"./preload.ts"}"#,
  )
  .unwrap();
  fs::write(dir.path().join("index.html"), r#"<script type="module">const api=await import('./preload');if(api.foo()!==document.body.getAttribute('data-version'))throw Error('stale preload');if(typeof process!=='undefined')throw Error('isolation');</script>"#).unwrap();
  let cache = Rc::new(Cache::default());
  for version in ["first", "second"] {
    fs::write(dir.path().join("preload.ts"), format!("const version={};document.body.setAttribute('data-version',version);export const foo=()=>version;", json!(version))).unwrap();
    for production in [false, true] {
      let files = compile(
        &entry,
        Realm::Main,
        None,
        Rc::default(),
        production,
        (!production).then(|| cache.clone()),
      )
      .unwrap();
      assert_eq!(
        omapp_runtime::desktop::Desktop::new(&files)
          .unwrap()
          .check()
          .unwrap(),
        0
      );
    }
  }
  fs::write(dir.path().join("index.html"), r#"<script type="module">import {missing} from './preload';globalThis.missing=missing;</script>"#).unwrap();
  for production in [false, true] {
    let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
    let error = omapp_runtime::desktop::Desktop::new(&files)
      .unwrap()
      .check()
      .unwrap_err();
    assert!(
      format!("{error:#}").contains("Missing export missing"),
      "{error:#}"
    );
  }
}

#[test]
#[ignore = "Run npm ci in examples/react first"]
fn react_counter() {
  omapp_runtime::host::context::expose_hooks();
  for production in [false, true] {
    use omapp_runtime::{
      engine::{LightJs, Role},
      host::{Host, context::JsContext},
      render::Page,
    };
    let host = Rc::new(RefCell::new(Host::default()));
    host.borrow().store.borrow_mut().pages.insert(
      1,
      Page {
        doc: Document::parse("<html><body><div id='root'></div></body></html>"),
        dirty: false,
        ..Default::default()
      },
    );
    let engine = JsContext::new(LightJs::load().unwrap(), host.clone(), Role::Renderer(1)).unwrap();
    let entry = Path::new(env!("CARGO_MANIFEST_DIR"))
      .join("../../examples/react")
      .canonicalize()
      .unwrap()
      .join("counter.tsx");
    let counter = r#"
      import { useState } from 'react'
      import { flushSync } from 'react-dom'
      import { createRoot } from 'react-dom/client'

      function Counter() {
        const [count, setCount] = useState<number>(0)
        return <div>
          <span id="count">Count: {count}</span>
          {count > 0 && <span id="message">Updated</span>}
          <button id="increment" onClick={() => setCount(n => n + 1)}>Add one</button>
          <button id="reset" onClick={() => setCount(0)}>Reset</button>
        </div>
      }
      const root = createRoot(document.getElementById('root')!)
      flushSync(() => root.render(<Counter />))
    "#;
    let files = compile(
      &entry,
      Realm::Renderer,
      Some(counter.into()),
      Rc::default(),
      production,
      None,
    )
    .unwrap();
    engine.load_bundle(&files, "react-example").unwrap();
    assert_eq!(
      engine
        .eval("document.getElementById('count').textContent", "test")
        .unwrap(),
      "Count: 0"
    );
    for (button, count) in [
      ("increment", 1),
      ("increment", 2),
      ("reset", 0),
      ("increment", 1),
    ] {
      engine.eval(
                &format!("{{ const ids = []; for (let node = document.getElementById('{button}'); node; node = node.parentNode) ids.push(node._id); __omappDispatch('click', ids); }}"),
                "test",
            ).unwrap();
      engine.tick().unwrap();
      assert_eq!(
        engine
          .eval("document.getElementById('count').textContent", "test")
          .unwrap(),
        format!("Count: {count}")
      );
      assert_eq!(
        engine
          .eval("document.getElementById('message') !== null", "test")
          .unwrap(),
        (count > 0).to_string()
      );
    }
    assert_eq!(engine.eval("typeof process", "test").unwrap(), "undefined");
    assert!(host.borrow().store.borrow().pages[&1].dirty);
  }
}

#[test]
#[ignore = "Requires a native GPU and npm install --prefix examples/three"]
fn three_webgpu_renders_a_cube() {
  for production in [false, true] {
    use omapp_runtime::{
      engine::{LightJs, Role},
      host::{Host, context::JsContext},
      render::Page,
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
      .join("../../examples/three")
      .canonicalize()
      .unwrap();
    let files = compile(
      &root.join("page.js"),
      Realm::Renderer,
      None,
      Rc::default(),
      production,
      None,
    )
    .unwrap();
    let host = Rc::new(RefCell::new(Host::default()));
    host.borrow().store.borrow_mut().pages.insert(
      1,
      Page {
        doc: Document::parse("<html><body></body></html>"),
        dirty: false,
        ..Default::default()
      },
    );
    host
      .borrow()
      .store
      .borrow_mut()
      .viewports
      .insert(1, [96., 96.]);
    let engine = JsContext::new(LightJs::load().unwrap(), host.clone(), Role::Renderer(1)).unwrap();
    engine.load_bundle(&files, "three-test").unwrap();
    for _ in 0..1000 {
      if engine
        .eval("globalThis.threeTestResult ?? 'pending'", "three-test")
        .unwrap()
        != "pending"
      {
        break;
      }
      std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(
      engine
        .eval("globalThis.threeTestResult ?? 'pending'", "three-test")
        .unwrap(),
      "ok"
    );
    assert_eq!(
      engine
        .eval("threeRenderer.backend.isWebGPUBackend", "three-test")
        .unwrap(),
      "true"
    );
    let node = host.borrow().store.borrow().pages[&1]
      .doc
      .nodes
      .iter()
      .position(|n| n.tag == "canvas")
      .unwrap();
    let present = |old: Option<*const ()>| {
      for _ in 0..5000 {
        engine.tick().unwrap();
        let image = host
          .borrow()
          .store
          .borrow_mut()
          .graphics
          .get_mut(&1)
          .unwrap()
          .image(node, 0)
          .unwrap();
        if let Some(image) = image.filter(|image| Some(std::sync::Arc::as_ptr(image).cast()) != old)
        {
          return image;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
      }
      panic!("Canvas was not presented");
    };
    let image = present(None);
    let pixels = image.bytes();
    assert_eq!(pixels.len(), 96 * 96 * 4);
    let center = &pixels[(48 * 96 + 48) * 4..(48 * 96 + 48) * 4 + 4];
    assert_ne!(center, &pixels[..4], "Cube was not drawn");
    assert!(
      center[..3].iter().any(|&channel| channel > 100),
      "Cube is too dark"
    );
    let frame = present(Some(std::sync::Arc::as_ptr(&image).cast()));
    assert_ne!(pixels, frame.bytes(), "Animation did not update the canvas");
    engine
      .eval("threeRenderer.dispose()", "three-test")
      .unwrap();
  }
}

#[test]
fn rejects_commonjs_and_privileged_page_imports() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("app.ts");
  for source in ["const fs=require('fs')", "import fs from 'node:fs'"] {
    fs::write(&entry, source).unwrap();
    assert!(compile(&entry, Realm::Renderer, None, Rc::default(), false, None).is_err());
  }
}

#[test]
fn unsupported_electron_exports_fail_at_build_time() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("main.js");
  for (source, error) in [
    (
      "import {app, contentTracing} from 'electron'; app.quit();",
      "electron.contentTracing is not supported",
    ),
    (
      "import {netLog} from 'omapp';",
      "omapp.netLog is not supported",
    ),
    (
      "export {app, contentTracing} from 'electron';",
      "electron.contentTracing is not supported",
    ),
  ] {
    fs::write(&entry, source).unwrap();
    for production in [false, true] {
      let message = compile(&entry, Realm::Main, None, Rc::default(), production, None)
        .unwrap_err()
        .to_string();
      assert!(message.contains(error), "{message}");
    }
  }
  let entry = dir.path().join("main.ts");
  let cjs_entry = dir.path().join("cjs.mjs");
  fs::write(&cjs_entry, "import 'check';").unwrap();
  fs::create_dir_all(dir.path().join("node_modules/check")).unwrap();
  fs::write(
    dir.path().join("node_modules/check/package.json"),
    r#"{"main":"index.js"}"#,
  )
  .unwrap();
  fs::write(dir.path().join("node_modules/check/index.js"), "const cjs = require('electron'); let error; try { cjs.BrowserView; } catch (e) { error = e.message; } if (error !== 'electron.BrowserView is not supported' || typeof cjs.crashReporter.start !== 'function') throw Error('CommonJS exports');").unwrap();
  let files = compile(&cjs_entry, Realm::Main, None, Rc::default(), true, None).unwrap();
  omapp_runtime::desktop::Desktop::new(&files).unwrap();
  fs::write(&entry, "import electron, {crashReporter, screen, MenuItem, Tray, webContents, powerSaveBlocker, systemPreferences, webUtils, net, TouchBar, inAppPurchase} from 'electron'; import {Tray as OmappTray} from 'omapp'; import {Socket} from 'node:net'; if (electron.crashReporter !== crashReporter || electron.Tray !== Tray || OmappTray !== Tray || typeof Tray !== 'function' || electron.screen !== screen || typeof MenuItem !== 'function' || typeof webContents.fromId !== 'function' || typeof powerSaveBlocker.start !== 'function' || typeof systemPreferences.getColor !== 'function' || typeof webUtils.getPathForFile !== 'function' || typeof net.request !== 'function' || electron.net !== net || typeof Socket !== 'function' || typeof TouchBar.TouchBarButton !== 'function' || inAppPurchase.canMakePayments()) throw Error('exports');").unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), true, None).unwrap();
  omapp_runtime::desktop::Desktop::new(&files).unwrap();
}

#[test]
fn node_file_roundtrip() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("app.ts");
  let file = serde_json::to_string(&dir.path().join("data.txt")).unwrap();
  fs::write(&entry,format!("import fs from 'node:fs'; import path from 'node:path'; const file={file}; fs.writeFileSync(file,'hello'); if(fs.readFileSync(file,'utf8')!=='hello') throw Error('read'); if(!fs.statSync(file).isFile()) throw Error('stat'); if(path.basename(file)!=='data.txt') throw Error('path'); fs.unlinkSync(file); if(fs.existsSync(file)) throw Error('unlink');")).unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  let engine = omapp_runtime::host::context::JsContext::new(
    omapp_runtime::engine::LightJs::load().unwrap(),
    std::rc::Rc::new(std::cell::RefCell::new(omapp_runtime::host::Host::default())),
    omapp_runtime::engine::Role::Main,
  )
  .unwrap();
  engine.load_bundle(&files, "app.js").unwrap();
  assert!(!dir.path().join("data.txt").exists());
}

#[test]
fn node_builtin_exports_match_runtime_objects() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("app.ts");
  let modules: Vec<_> = include_str!("../builtins.txt")
    .lines()
    .filter_map(|line| line.split(' ').next())
    .map(|name| {
      if name.starts_with("node:") || PACKAGES.contains(&name) {
        name.to_owned()
      } else {
        format!("node:{name}")
      }
    })
    .collect();
  assert!(modules.len() > 40 && modules.contains(&"node:fs".to_owned()));
  let mut source = String::new();
  for (index, name) in modules.iter().enumerate() {
    source += &format!("import * as m{index} from '{name}';");
  }
  source += "const require=__omapp.module.createRequire(),problems=[];";
  for (index, name) in modules.iter().enumerate() {
    source += &format!(
      "{{const object=require('{name}'),names=Object.keys(m{index}).filter(key=>key!=='default'&&key!=='module.exports');if(object!==m{index}.default)problems.push('{name}: default');for(const key of names)if(!(key in object)&&!(process.platform==='win32'&&/^get(e?[ug]id|groups)$/.test(key)))problems.push('{name}: missing '+key);if('{name}'!=='node:constants')for(const key of Object.keys(object))if(!key.startsWith('_')&&!names.includes(key))problems.push('{name}: not importable '+key);}}"
    );
  }
  source += "import {on, emit} from 'process';import {readFileSync} from 'fs';if(typeof on!=='function'||typeof emit!=='function'||typeof readFileSync!=='function')problems.push('named imports');";
  source += "globalThis.result=problems.join(', ')||'ok';";
  fs::write(&entry, source).unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  let engine = omapp_runtime::host::context::JsContext::new(
    omapp_runtime::engine::LightJs::load().unwrap(),
    std::rc::Rc::new(std::cell::RefCell::new(omapp_runtime::host::Host::default())),
    omapp_runtime::engine::Role::Main,
  )
  .unwrap();
  engine.load_bundle(&files, "app.js").unwrap();
  assert_eq!(engine.eval("result", "test").unwrap(), "ok");
}

#[cfg(unix)]
#[test]
fn node_ffi_imports() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("app.js");
  fs::write(&entry, r#"
            import ffi, { DynamicLibrary, getRawPointer, getInt32, setInt32, types } from 'node:ffi';
            const lib = new DynamicLibrary(null);
            const abs = lib.getFunction('abs', { arguments: [types.INT_32], return: types.INT_32 });
            if (abs(-42) !== 42 || ffi.dlsym(lib, 'abs') !== abs.pointer) throw Error('FFI import');
            const storage = new Uint8Array(4);
            const pointer = getRawPointer(storage);
            setInt32(pointer, 0, 42);
            if (getInt32(pointer) !== 42) throw Error('Memory import');
            lib.close();
        "#).unwrap();
  for (realm, role) in [
    (Realm::Main, omapp_runtime::engine::Role::Main),
    (Realm::Preload, omapp_runtime::engine::Role::Preload(1)),
  ] {
    let files = compile(&entry, realm, None, Rc::default(), false, None).unwrap();
    let engine = omapp_runtime::host::context::JsContext::new(
      omapp_runtime::engine::LightJs::load().unwrap(),
      Rc::new(RefCell::new(omapp_runtime::host::Host::default())),
      role,
    )
    .unwrap();
    engine.load_bundle(&files, "app.js").unwrap();
  }
}

#[test]
fn node_sqlite_imports_persistence_and_context_cleanup() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("app.ts");
  let file = serde_json::to_string(&dir.path().join("data.sqlite")).unwrap();
  fs::write(&entry, format!(r#"
            import sqlite, {{ DatabaseSync, StatementSync, Database, Statement }} from 'node:sqlite';
            if (sqlite.DatabaseSync !== DatabaseSync || Database !== DatabaseSync || Statement !== StatementSync) throw Error('exports');
            const db = new DatabaseSync({file});
            db.exec('CREATE TABLE data (id INTEGER PRIMARY KEY, value TEXT)');
            const insert = db.prepare('INSERT INTO data (value) VALUES (?)');
            if (!(insert instanceof StatementSync)) throw Error('statement');
            insert.run('saved');
            db.exec('BEGIN');
            insert.run('rolled back on context close');
        "#)).unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  let api = omapp_runtime::engine::LightJs::load().unwrap();
  let host = Rc::new(RefCell::new(omapp_runtime::host::Host::default()));
  {
    let engine = omapp_runtime::host::context::JsContext::new(
      api.clone(),
      host.clone(),
      omapp_runtime::engine::Role::Main,
    )
    .unwrap();
    engine.load_bundle(&files, "app.js").unwrap();
  }
  fs::write(&entry, format!(r#"
            import {{ DatabaseSync }} from 'node:sqlite';
            const db = new DatabaseSync({file}, {{ readOnly: true }});
            const rows = db.prepare('SELECT value FROM data').all();
            if (rows.length !== 1 || rows[0].value !== 'saved') throw Error('persistence');
            let rejected = false;
            try {{ db.exec("INSERT INTO data (value) VALUES ('forbidden')"); }} catch {{ rejected = true; }}
            if (!rejected) throw Error('read-only');
            db.close();
        "#)).unwrap();
  let files = compile(&entry, Realm::Preload, None, Rc::default(), false, None).unwrap();
  let engine = omapp_runtime::host::context::JsContext::new(
    api,
    host,
    omapp_runtime::engine::Role::Preload(1),
  )
  .unwrap();
  engine.load_bundle(&files, "preload.js").unwrap();
}

#[test]
fn package_features_reach_the_runtime() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("app.js");
  fs::write(&entry, "").unwrap();
  for features in [r#"["webgpu"]"#, r#"["*","-webgpu"]"#] {
    fs::write(
      dir.path().join("package.json"),
      format!(r#"{{"features":{features}}}"#),
    )
    .unwrap();
    for production in [false, true] {
      let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
      let package: Value = serde_json::from_str(&files["package.json"]).unwrap();
      assert_eq!(
        package["features"],
        serde_json::from_str::<Value>(features).unwrap()
      );
    }
  }
  let gpu = |features| {
    let mut host = omapp_runtime::host::Host::default();
    host.update_app(|app| app.features = features);
    let host = Rc::new(RefCell::new(host));
    host.borrow().store.borrow_mut().pages.insert(
      1,
      omapp_runtime::render::Page {
        doc: Document::parse("<html><body><canvas></canvas></body></html>"),
        dirty: false,
        ..Default::default()
      },
    );
    let engine = omapp_runtime::host::context::JsContext::new(
      omapp_runtime::engine::LightJs::load().unwrap(),
      host,
      omapp_runtime::engine::Role::Renderer(1),
    )
    .unwrap();
    engine.eval("const message = run => { try { run(); } catch (error) { return error.message; } }; [typeof __omappGPU, typeof GPUDevice, message(() => navigator.gpu.requestAdapter()), message(() => document.querySelector('canvas').getContext('webgpu'))].join()", "gpu-test").unwrap()
  };
  let error = r#"The webgpu feature is disabled. Add "webgpu" to "features" in package.json"#;
  assert_eq!(
    gpu(omapp_runtime::bundle::Features::NONE),
    format!("undefined,undefined,{error},{error}")
  );
  assert!(gpu(omapp_runtime::bundle::Features::default()).starts_with("undefined,function,,"));
  fs::write(dir.path().join("package.json"), r#"{"features":["webgl"]}"#).unwrap();
  let error = compile(&entry, Realm::Main, None, Rc::default(), true, None).unwrap_err();
  assert!(
    format!("{error:#}").contains(r#"Unknown feature "webgl""#),
    "{error:#}"
  );
}

// After runtime exports change, regenerate builtins.txt with `OMAPP_UPDATE_BUILTINS=1 cargo test -p omapp-cli
// builtin_table`.
// Windows has fewer functions, like no `process.getuid()`.
#[cfg(unix)]
#[test]
fn builtin_table_matches_the_runtime() {
  let engine = omapp_runtime::host::context::JsContext::new(
    omapp_runtime::engine::LightJs::load().unwrap(),
    Rc::default(),
    omapp_runtime::engine::Role::Main,
  )
  .unwrap();
  let table = engine
        .eval(
            r#"(() => {
  const require = __omapp.module.createRequire(), lines = [], packages = [['node-pty', 'pty'], ['undici', 'undici'], ['ws', 'ws']];
  const reserved = new Set('default break case catch class const continue debugger delete do else enum export extends false finally for function if import in instanceof new null return super switch this throw true try typeof var void while with yield let static implements interface package private protected public await arguments eval'.split(' '));
  const names = value => {
    const all = Object.keys(value);
    if (typeof value === 'object') for (let proto = Object.getPrototypeOf(value); proto && proto !== Object.prototype; proto = Object.getPrototypeOf(proto))
      for (const name of Object.getOwnPropertyNames(proto)) if (name !== 'constructor' && typeof Object.getOwnPropertyDescriptor(proto, name).value === 'function') all.push(name);
    return [...new Set(all)].filter(name => /^[A-Za-z$][\w$]*$/.test(name) && !name.startsWith('_') && !reserved.has(name));
  };
  const object = (key, value) => {
    if (__omapp[key] === value) return 'globalThis.__omapp.' + key;
    const slash = key.lastIndexOf('/');
    if (slash > 0) { const base = key.slice(0, slash), sub = key.slice(slash + 1); if (require(base)[sub] === value) return object(base, require(base)) + '.' + sub; }
    const other = Object.keys(__omapp).find(name => __omapp[name] === value);
    return other ? 'globalThis.__omapp.' + other : `globalThis.__omapp.module.createRequire()(${JSON.stringify(key)})`;
  };
  for (const name of [...__omapp.module.builtinModules].sort()) {
    const key = name.replace(/^node:/, ''), value = require(name);
    if (!packages.some(([name]) => name === key)) lines.push([name, object(key, value), ...(key === 'constants' ? [] : names(value))].join(' '));
  }
  for (const [name, key] of packages) lines.push([name, 'globalThis.__omapp.' + key, ...names(__omapp[key])].join(' '));
  return lines.join('\n') + '\n';
})()"#,
            "builtins",
        )
        .unwrap();
  if std::env::var_os("OMAPP_UPDATE_BUILTINS").is_some() {
    fs::write(
      Path::new(env!("CARGO_MANIFEST_DIR")).join("src/bundler/builtins.txt"),
      &table,
    )
    .unwrap();
  } else {
    assert!(
      table == include_str!("../builtins.txt"),
      "The runtime's built-in modules changed. Run OMAPP_UPDATE_BUILTINS=1 cargo test -p omapp-cli builtin_table"
    );
  }
}

#[test]
fn env_files_give_only_public_names_to_bundles() {
  let dir = tempfile::tempdir().unwrap();
  for (name, source) in [
    ("package.json", r#"{"env":{"FROM_PACKAGE":"p"}}"#),
    (".env", "SECRET=hidden1\nPUBLIC_A=a\n"),
    (".env.local", "PUBLIC_A=local\nLOCAL_SECRET=hidden2\n"),
    (".env.production", "PUBLIC_A=prod\n"),
    (
      "main.js",
      "globalThis.result = [import.meta.env.SECRET, import.meta.env.PUBLIC_A, process.env.SECRET, import.meta.env.FROM_PACKAGE].join('|');",
    ),
    (
      "page.js",
      "globalThis.result = [import.meta.env.SECRET, import.meta.env.PUBLIC_A, JSON.stringify(import.meta.env).includes('SECRET'), import.meta.env.FROM_PACKAGE].join('|');",
    ),
  ] {
    fs::write(dir.path().join(name), source).unwrap();
  }
  for (entry, realm, production, expected) in [
    ("main.js", Realm::Main, false, "|local||p"),
    ("main.js", Realm::Main, true, "|prod||p"),
    ("page.js", Realm::Renderer, false, "|local|false|p"),
    ("page.js", Realm::Renderer, true, "|prod|false|p"),
  ] {
    let files = compile(
      &dir.path().join(entry),
      realm,
      None,
      Rc::default(),
      production,
      None,
    )
    .unwrap();
    assert!(
      files.values().all(|text| !text.contains("hidden")),
      "{entry}"
    );
    let engine = omapp_runtime::host::context::JsContext::new(
      omapp_runtime::engine::LightJs::load().unwrap(),
      Rc::default(),
      omapp_runtime::engine::Role::Main,
    )
    .unwrap();
    engine.load_bundle(&files, "app.js").unwrap();
    assert_eq!(engine.eval("result", "test").unwrap(), expected);
  }
  let (env, _) = env_files(dir.path(), false);
  assert_eq!(env.get("SECRET").map(String::as_str), Some("hidden1"));
  assert_eq!(env.get("PUBLIC_A").map(String::as_str), Some("local"));
}

#[test]
fn env_files_parse_like_dotenv() {
  let mut env = BTreeMap::new();
  parse_env(
    "\u{feff}BOM=1\r\nHASH=a#b\nSPACED = x # c\nexport Q='q # in quotes' # c\nESC=\"a\\\"b\"\nNL=\"one\\ntwo\"\nRAW='one\\ntwo'\nMULTI=\"one\ntwo\"\nEMPTY=\n# NOT=1\nCOLON: yes\nOPEN=\"no end\n",
    &mut env,
  );
  let get = |key: &str| env.get(key).map(String::as_str);
  assert_eq!(get("BOM"), Some("1"));
  assert_eq!(get("HASH"), Some("a"));
  assert_eq!(get("SPACED"), Some("x"));
  assert_eq!(get("Q"), Some("q # in quotes"));
  assert_eq!(get("ESC"), Some("a\\\"b"));
  assert_eq!(get("NL"), Some("one\ntwo"));
  assert_eq!(get("RAW"), Some("one\\ntwo"));
  assert_eq!(get("MULTI"), Some("one\ntwo"));
  assert_eq!(get("EMPTY"), Some(""));
  assert_eq!(get("NOT"), None);
  assert_eq!(get("COLON"), Some("yes"));
  assert_eq!(get("OPEN"), Some("\"no end"));
}

#[test]
fn page_workers_load_the_files_of_the_public_folder() {
  let dir = tempfile::tempdir().unwrap();
  fs::write(dir.path().join("package.json"), "{}").unwrap();
  fs::create_dir_all(dir.path().join("public/work/lib")).unwrap();
  for (name, text) in [
    (
      "work/classic.js",
      "importScripts('lib/a.js'); postMessage(a + location.pathname);",
    ),
    ("work/lib/a.js", "var a = 'a';"),
    (
      "work/module.mjs",
      "import { b } from './lib/b.mjs'; postMessage(b + (await import('./lib/c.mjs')).c);",
    ),
    ("work/lib/b.mjs", "export const b = 'b';"),
    ("work/lib/c.mjs", "export const c = 'c';"),
  ] {
    fs::write(dir.path().join("public").join(name), text).unwrap();
  }
  fs::write(dir.path().join("index.html"), "<p>x</p>").unwrap();
  let entry = dir.path().join("main.js");
  fs::write(&entry, r#"
    import {app, BrowserWindow} from 'electron';
    app.whenReady().then(async () => {
      const win = new BrowserWindow();
      await win.loadFile('index.html');
      await win.webContents.executeJavaScript(`Promise.all([new Worker('/work/classic.js'), new Worker('work/module.mjs', { type: 'module' })]
        .map(worker => new Promise(resolve => { worker.onmessage = event => resolve(event.data); worker.onerror = () => resolve('error'); }))).then(list => { globalThis.result = list.join(); }); 0`);
      // A headless check ends when no call is open, and page workers don't keep it alive.
      let text;
      while (!(text = await win.webContents.executeJavaScript('globalThis.result')));
      app.exit(text === 'a/work/classic.js,bc' ? 7 : 8);
    });
  "#).unwrap();
  for production in [false, true] {
    let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
    let check = |files: &BBTreeMap<String, String>| {
      omapp_runtime::desktop::Desktop::new(files)
        .unwrap()
        .check()
        .unwrap()
    };
    assert_eq!(check(&files), 7, "production={production}");
    // A built app reads them from its own folder.
    let output = tempfile::tempdir().unwrap();
    omapp_runtime::bundle::write(&output.path().join("app.bundle"), &files).unwrap();
    let bundle = omapp_runtime::bundle::read(output.path()).unwrap();
    let mut built = files.clone();
    built.insert("assets.json".into(), bundle.files["assets.json"].clone());
    assert!(!built["assets.json"].contains(&*dir.path().to_string_lossy()));
    assert_eq!(check(&built), 7, "built, production={production}");
  }
}

#[test]
fn pages_fetch_the_files_of_the_public_folder() {
  let dir = tempfile::tempdir().unwrap();
  fs::write(dir.path().join("package.json"), "{}").unwrap();
  fs::create_dir_all(dir.path().join("public/locales")).unwrap();
  fs::write(
    dir.path().join("public/locales/en.json"),
    r#"{"hi":"hello"}"#,
  )
  .unwrap();
  fs::write(dir.path().join("public/.hidden"), "x").unwrap();
  fs::write(dir.path().join("index.html"), "<p>x</p>").unwrap();
  let entry = dir.path().join("main.js");
  fs::write(&entry, r#"
    import {app, BrowserWindow} from 'electron';
    app.whenReady().then(async () => {
      const win = new BrowserWindow();
      await win.loadFile('index.html');
      const text = await win.webContents.executeJavaScript("fetch('/locales/en.json').then(response => response.json()).then(data => data.hi)");
      app.exit(text === 'hello' ? 7 : 8);
    });
  "#).unwrap();
  for production in [false, true] {
    let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
    let assets: std::collections::BTreeMap<String, PathBuf> =
      serde_json::from_str(&files["assets.json"]).unwrap();
    assert_eq!(assets.keys().collect::<Vec<_>>(), ["locales/en.json"]);
    assert_eq!(
      omapp_runtime::desktop::Desktop::new(&files)
        .unwrap()
        .check()
        .unwrap(),
      7,
      "production={production}"
    );
    let output = tempfile::tempdir().unwrap();
    omapp_runtime::bundle::write(&output.path().join("app.bundle"), &files).unwrap();
    assert!(output.path().join("public/locales/en.json").is_file());
    let bundle = omapp_runtime::bundle::read(output.path()).unwrap();
    let assets: std::collections::BTreeMap<String, PathBuf> =
      serde_json::from_str(&bundle.files["assets.json"]).unwrap();
    assert_eq!(
      assets["locales/en.json"],
      output
        .path()
        .canonicalize()
        .unwrap()
        .join("public/locales/en.json")
    );
  }
  fs::write(dir.path().join("public/index.html"), "x").unwrap();
  let error = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap_err();
  assert!(format!("{error:#}").contains("public/index.html has the name of a file of the build"));
}
