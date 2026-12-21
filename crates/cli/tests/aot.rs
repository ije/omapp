use std::{
  fs,
  path::Path,
  process::{Command, Output, Stdio},
  time::{Duration, Instant},
};

fn run(path: &Path) -> Output {
  let mut child = Command::new(path)
    .env_remove("OMAPP_JSC_LIBRARY")
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
  let start = Instant::now();
  while child.try_wait().unwrap().is_none() {
    if start.elapsed() > Duration::from_secs(30) {
      child.kill().unwrap();
      let output = child.wait_with_output().unwrap();
      panic!(
        "AOT app timed out: {}",
        String::from_utf8_lossy(&output.stderr)
      );
    }
    std::thread::sleep(Duration::from_millis(10));
  }
  child.wait_with_output().unwrap()
}

#[test]
fn rejects_cross_compiled_aot() {
  let other = if cfg!(target_arch = "aarch64") {
    "x64"
  } else {
    "arm64"
  };
  let output = Command::new(env!("CARGO_BIN_EXE_omapp"))
    .args(["build", "--aot", "--arch", other])
    .output()
    .unwrap();
  assert!(!output.status.success());
  assert!(String::from_utf8_lossy(&output.stderr).contains("--aot requires a native build"));
}

#[test]
#[cfg(any(target_os = "linux", windows))]
#[ignore = "requires the AOT engine of scripts/build-jsc.sh --aot and omapp-runtime"]
fn packages_and_runs_a_native_image() {
  let directory = tempfile::tempdir().unwrap();
  let root = directory.path();
  fs::write(
    root.join("package.json"),
    r#"{"name":"AotTest","features":[]}"#,
  )
  .unwrap();
  fs::write(
    root.join("helper.js"),
    "export const sum = values => values.reduce((total, value) => total + value, 918273645);",
  )
  .unwrap();
  fs::write(
    root.join("main.js"),
    "import { sum } from './helper.js';
    import { Worker } from 'node:worker_threads';
    const worker = new Worker(import.meta.resolve('./worker.js'));
    worker.once('message', value => { console.log('aot-ok', sum([1, 2]), value, String(sum).includes('918273645')); process.exit(0); });",
  )
  .unwrap();
  fs::write(
    root.join("worker.js"),
    "import { parentPort } from 'node:worker_threads'; parentPort.postMessage('worker-aot-sentinel'.length);",
  )
  .unwrap();
  let mut build = Command::new(env!("CARGO_BIN_EXE_omapp"));
  build.current_dir(root).args(["build", "main.js", "--aot"]);
  let output = build.output().unwrap();
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  let out = root.join("dist");
  let image = out.join(omapp_runtime::jsc::aot::image_name(std::env::consts::OS));
  let executable = out.join(format!("AotTest{}", std::env::consts::EXE_SUFFIX));
  let native = fs::read(&image).unwrap();
  if cfg!(windows) {
    assert!(native.starts_with(b"BUNAOT01"));
  } else {
    assert_eq!(&native[..4], b"\x7fELF");
    assert!(native.windows(8).any(|bytes| bytes == b"BUNAOT01"));
  }
  // The engine that ships is the one that runs the image.
  let engine = fs::read(out.join(libloading::library_filename("JavaScriptCore"))).unwrap();
  assert!(engine.windows(9).any(|bytes| bytes == b"JSLoadAOT"));
  assert!(
    !String::from_utf8_lossy(&fs::read(out.join("app.bundle")).unwrap())
      .contains("worker-aot-sentinel")
  );
  let output = run(&executable);
  let text = String::from_utf8_lossy(&output.stdout);
  assert!(
    output.status.success() && text.contains("aot-ok 918273648 19 true"),
    "{text}{}",
    String::from_utf8_lossy(&output.stderr)
  );
  // An image that is gone fails the start: the bundle has no source to fall back to.
  fs::remove_file(&image).unwrap();
  let output = run(&executable);
  assert!(!output.status.success());
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires an AOT-enabled OMAPP_JSC_LIBRARY and omapp-runtime"]
fn packages_and_runs_native_modules() {
  use object::{Object, ObjectSection};

  let directory = tempfile::tempdir().unwrap();
  let root = directory.path();
  fs::write(
    root.join("package.json"),
    r#"{"name":"AotTest","features":[]}"#,
  )
  .unwrap();
  fs::write(root.join("sum.wasm"), b"\x00\x61\x73\x6d\x01\x00\x00\x00\x01\x06\x01\x60\x01\x7f\x01\x7f\x03\x02\x01\x00\x07\x07\x01\x03\x72\x75\x6e\x00\x00\x0a\x1b\x01\x19\x01\x01\x7f\x03\x40\x20\x01\x20\x00\x6a\x21\x01\x20\x00\x41\x01\x6b\x22\x00\x0d\x00\x0b\x20\x01\x0b").unwrap();
  fs::create_dir_all(root.join("node_modules/sloppy")).unwrap();
  fs::write(
    root.join("node_modules/sloppy/package.json"),
    r#"{"main":"index.cjs"}"#,
  )
  .unwrap();
  fs::write(
    root.join("node_modules/sloppy/index.cjs"),
    "module.exports = function () { return this === globalThis; };",
  )
  .unwrap();
  fs::write(
    root.join("lazy.js"),
    "export const answer = () => globalThis.aotValue + 2;",
  )
  .unwrap();
  fs::write(root.join("worker.js"), "import {parentPort} from 'node:worker_threads'; globalThis.workerAotMarker='worker-aot-sentinel'; parentPort.postMessage([1,2,3].map(x => x * 7).join(','));").unwrap();
  fs::write(root.join("web-worker.js"), "import {basename} from 'node:path'; globalThis.webAotMarker='web-aot-sentinel'; onmessage = event => postMessage(basename(event.data));").unwrap();
  fs::write(root.join("page-worker.js"), "globalThis.pageAotMarker='page-aot-sentinel'; postMessage(typeof require + typeof process + typeof globalThis.__omapp);").unwrap();
  fs::write(root.join("page.html"), r#"<h1>AOT</h1><script>(()=>{globalThis.classicArguments=typeof arguments;})();</script><script type="preload" src="./preload.js"></script><script type="module" src="./page.js"></script>"#).unwrap();
  fs::write(root.join("preload.js"), "import {contextBridge,ipcRenderer} from 'electron'; contextBridge.exposeInMainWorld('bridge',{done:value=>ipcRenderer.invoke('aot-page',value)});").unwrap();
  fs::write(root.join("page.js"), r#"const {answer}=await import('./page-lazy.js');
let blocked=0;
for (const call of [()=>eval('1'),()=>Function('return 1')(),()=> (function(){}).constructor('return 1')(),()=> (async function(){}).constructor('return 1')(),()=> (function*(){}).constructor('yield 1')(),()=> (async function*(){}).constructor('yield 1')()]) {
    try { call(); } catch(error) { if(error instanceof EvalError) blocked++; else throw error; }
}
const worker=new Worker(new URL('./page-worker.js',import.meta.url).href);
const reply=await new Promise((resolve,reject)=>{worker.onmessage=event=>resolve(event.data);worker.onerror=event=>reject(event.error??Error(event.message))});
worker.terminate();
const isNode=typeof process !== 'undefined' && process.versions != null && process.versions.node != null;
await bridge.done([answer(),document.querySelector('h1').textContent,globalThis.classicArguments,blocked,reply,isNode,typeof require+typeof module+typeof exports+typeof __dirname+typeof Bun].join(','));"#).unwrap();
  fs::write(root.join("page-lazy.js"), "export const answer=()=>42;").unwrap();
  fs::write(
    root.join("server.js"),
    "console.log('headless-aot'); process.exit(0);",
  )
  .unwrap();
  fs::write(root.join("unhandled.js"), "queueMicrotask(()=>{throw Error('aot-unhandled-microtask')}); setTimeout(()=>process.exit(0),10);").unwrap();
  fs::write(root.join("main.js"), r#"
import assert from 'node:assert/strict';
import {app,BrowserWindow,ipcMain} from 'electron';
import {Worker} from 'node:worker_threads';
import {AsyncLocalStorage} from 'node:async_hooks';
import {execFileSync,spawnSync} from 'node:child_process';
import {join} from 'node:path';
import sloppy from 'sloppy';
import wasmURL from './sum.wasm';
assert.equal(sloppy(), true);
assert.equal(typeof Bun !== 'undefined' ? Bun.version : typeof process + typeof require + typeof module, 'objectundefinedundefined');
function aotSource(value) { return 918273645 + value; }
assert.ok(aotSource.toString().includes(aotSource(0)));
console.log('native-runtime:' + /\{ \[native code\] \}$/.test(ipcMain.on.toString()));
assert.throws(() => globalThis.aotMissing.call918(), /evaluating 'globalThis\.aotMissing\.call918'/);
const entries = [];
for (const [key, value] of Object.entries(JSON.parse('{"left":3,"right":4}'))) entries.push(key, value);
assert.equal(entries.join(','), 'left,3,right,4');
const bytes = Uint8Array.from(atob('AGFzbQEAAAABBgFgAX8BfwMCAQAHBwEDc3VtAAAKGwEZAQF/A0AgASAAaiEBIABBAWsiAA0ACyABCw=='), c => c.charCodeAt(0));
const wasm = new WebAssembly.Instance(new WebAssembly.Module(bytes));
assert.equal(wasm.exports.sum(10000), 50005000);
const malformed = atob('AGFzbQEAAAD/');
assert.equal(malformed.length, 9);
assert.equal(WebAssembly.validate(Uint8Array.from(malformed, c => c.charCodeAt(0))), false);
globalThis.aotValue = 40;
setTimeout(async () => {
    try {
        const asset = new WebAssembly.Instance(new WebAssembly.Module(await (await fetch(wasmURL)).arrayBuffer()));
        assert.equal(asset.exports.run(10000), 50005000);
        assert.equal((await WebAssembly.instantiate(await (await fetch(wasmURL)).arrayBuffer())).instance.exports.run(100), 5050);
        assert.equal((await WebAssembly.instantiate(bytes)).instance.exports.sum(100), 5050);
        const storage = new AsyncLocalStorage();
        assert.equal(await storage.run(5, async () => { await null; await new Promise(resolve => setTimeout(resolve, 1)); return storage.getStore(); }), 5);
        const cells = new Int32Array(new SharedArrayBuffer(4));
        const wait = Atomics.waitAsync(cells, 0, 0, 10);
        assert.equal(wait.async, true);
        assert.equal(await wait.value, 'timed-out');
        let released = 0;
        const registry = new FinalizationRegistry(() => released++);
        for (let round = 0; released < 1000 && round < 500; round++) {
            for (let i = 0; i < 20000; i++) registry.register({data: new Array(16)}, i);
            await new Promise(resolve => setTimeout(resolve, 1));
        }
        assert.ok(released >= 1000, `${released} FinalizationRegistry callbacks ran`);
        const {answer} = await import('./lazy.js');
        assert.equal(answer(), 42);
        globalThis.aotValue = 41;
        assert.equal(answer(), 43);
        const worker = new Worker(new URL('./worker.js', import.meta.url));
        assert.equal(await new Promise((resolve, reject) => {worker.on('message', resolve);worker.on('error', reject)}), '7,14,21');
        await worker.terminate();
        const web = new globalThis.Worker(join(__dirname, 'web-worker.js'));
        web.postMessage('/folder/aot.txt');
        assert.equal(await new Promise((resolve, reject) => {web.onmessage = event => resolve(event.data);web.onerror = event => reject(event.error)}), 'aot.txt');
        await web.terminate();
        assert.equal(execFileSync(process.execPath, [import.meta.resolve('./server.js')], {env:{...process.env,ELECTRON_RUN_AS_NODE:'1'},encoding:'utf8'}).trim(), 'headless-aot');
        const unhandled = spawnSync(process.execPath, [import.meta.resolve('./unhandled.js')], {env:{...process.env,ELECTRON_RUN_AS_NODE:'1'},encoding:'utf8'});
        assert.equal(unhandled.status, 1);
        assert.match(unhandled.stderr, /aot-unhandled-microtask/);
        assert.throws(() => { throw Error('aot exception'); }, /aot exception/);
        const disposed = [];
        {
            using first = {[Symbol.dispose]() {disposed.push('first')}};
            await using second = {async [Symbol.asyncDispose]() {disposed.push('second')}};
        }
        assert.equal(disposed.join(), 'second,first');
        app.on('window-all-closed', () => {});
        await app.whenReady();
        app.setActivationPolicy('prohibited');
        for (let index=0; index<2; index++) {
            let done;
            const result = new Promise(resolve => {done=resolve});
            ipcMain.removeHandler('aot-page');
            ipcMain.handle('aot-page', (_event,value) => {done(value)});
            const window = new BrowserWindow({show:false, focusable:false});
            await window.loadFile(import.meta.resolve('./page.html'));
            assert.equal(await result, '42,AOT,undefined,6,undefinedundefinedundefined,false,undefinedundefinedundefinedundefinedundefined');
            window.destroy();
        }
        console.log('aot-ok');
        process.exit(0);
    } catch (error) {
        console.error(error);
        process.exit(1);
    }
}, 0);
"#).unwrap();
  let mut build = Command::new(env!("CARGO_BIN_EXE_omapp"));
  build.current_dir(root).args(["build", "main.js"]);
  let output = build.output().unwrap();
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  let baseline =
    omapp_runtime::bundle::read(&root.join("dist/AotTest.app/Contents/Resources")).unwrap();
  let [worker, web, page] = [
    "worker-aot-sentinel",
    "web-aot-sentinel",
    "page-aot-sentinel",
  ]
  .map(|marker| {
    baseline
      .scripts
      .iter()
      .find(|(_, source)| String::from_utf8_lossy(source).contains(marker))
      .unwrap()
      .0
      .clone()
  });
  drop(baseline);
  let output = build.arg("--aot").output().unwrap();
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert!(
    String::from_utf8_lossy(&output.stderr).contains(", because it is a classic page script."),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  let out = root.join("dist");
  let resources = out.join("AotTest.app/Contents/Resources");
  let dylib = resources.join("app.dylib");
  let executable = out.join("AotTest");
  let native = fs::read(&dylib).unwrap();
  assert_eq!(&native[..4], &0xfeed_facfu32.to_le_bytes());
  let file =
    object::read::macho::MachOFile64::<object::Endianness>::parse(native.as_slice()).unwrap();
  let header = file.section_by_name("__header").unwrap();
  assert_eq!(&header.data().unwrap()[..8], b"BUNAOT01");
  let header = header.file_range().unwrap().0 as usize;
  let jsc = fs::read(out.join("AotTest.app/Contents/Frameworks/libJavaScriptCore.dylib")).unwrap();
  for (bytes, prefix, names) in [
    (
      &native,
      "_omapp_aot_",
      &["_omapp_aot_image", "_omapp_aot_manifest"][..],
    ),
    (
      &jsc,
      "_JS",
      &[
        "_JSContextGroupCreate",
        "_JSLoadAOT",
        "_JSAttachAOT",
        "_JSGetAOTFunction",
      ][..],
    ),
  ] {
    let file =
      object::read::macho::MachOFile64::<object::Endianness>::parse(bytes.as_slice()).unwrap();
    let mut commands = file.macho_load_commands().unwrap();
    while let Some(command) = commands.next().unwrap() {
      if let Some(dylib) = command.dylib().unwrap() {
        let name =
          std::str::from_utf8(command.string(file.endian(), dylib.dylib.name).unwrap()).unwrap();
        assert!(
          name.starts_with("/usr/lib/") || name.starts_with("/System/Library/"),
          "AOT libraries must only depend on system libraries: {name}"
        );
      }
    }
    let exports: std::collections::BTreeSet<_> = file
      .exports()
      .unwrap()
      .map(|symbol| {
        std::str::from_utf8(symbol.unwrap().name().name().unwrap())
          .unwrap()
          .to_owned()
      })
      .collect();
    for name in names {
      assert!(exports.contains(*name), "Missing export: {name}");
    }
    assert!(!exports.contains("_JSCompileAOT"));
    assert!(!exports.contains("_JSGetAOTCompilerRevision"));
    assert!(exports.iter().all(|name| name.starts_with(prefix)));
  }
  assert_eq!(
    u32::from_le_bytes(native[header + 72..header + 76].try_into().unwrap()),
    8
  );
  assert!(
    native.windows(9).any(|bytes| bytes == b"918273645"),
    "function source must be stored as it is"
  );
  assert!(
    u32::from_le_bytes(native[header + 352..header + 356].try_into().unwrap()) > 0,
    "embedded Wasm must compile to native code"
  );
  let wasm_directory =
    u32::from_le_bytes(native[header + 280..header + 284].try_into().unwrap()) as usize;
  assert_eq!(
    u32::from_le_bytes(
      native[header + wasm_directory..header + wasm_directory + 4]
        .try_into()
        .unwrap()
    ),
    2,
    "embedded and packaged Wasm must both compile"
  );
  let bundle = omapp_runtime::bundle::read(&resources).unwrap();
  let start = native
    .windows(12)
    .position(|bytes| bytes == br#"{"version":1"#)
    .unwrap();
  let manifest: serde_json::Value = serde_json::Deserializer::from_slice(&native[start..])
    .into_iter()
    .next()
    .unwrap()
    .unwrap();
  assert_eq!(manifest["runtime"], omapp_runtime::jsc::RUNTIME_SCRIPTS);
  let id = manifest["build"].as_str().unwrap();
  let scripts = manifest["scripts"].as_object().unwrap();
  for (name, _) in omapp_runtime::jsc::runtime_scripts() {
    assert_eq!(scripts.contains_key(name), name != "omapp:gpu", "{name}");
  }
  for name in ["app.js", &worker, &web, &page] {
    assert!(scripts[name].as_u64().unwrap() > 0, "{name} must compile");
  }
  for name in scripts
    .keys()
    .filter(|name| omapp_runtime::jsc::runtime_scripts().all(|script| script.0 != *name))
  {
    let expected = omapp_runtime::jsc::aot::source(id, name);
    if let Some(source) = bundle.files.get(name) {
      assert_eq!(source, &expected);
    } else if name == "app.js" {
      assert_eq!(bundle.main.as_deref(), Some(expected.as_bytes()));
    } else {
      assert_eq!(&*bundle.scripts[name], expected.as_bytes());
    }
  }
  assert!(
    !String::from_utf8_lossy(&fs::read(resources.join("app.bundle")).unwrap())
      .contains("worker-aot-sentinel")
  );
  assert!(
    out
      .join("AotTest.app/Contents/Resources/app.dylib")
      .is_file()
  );
  assert!(
    out
      .join("AotTest.app/Contents/Frameworks/libJavaScriptCore.dylib")
      .is_file()
  );
  assert!(!out.join("AotTest.zip").exists());
  let output = run(&executable);
  if !output.status.success() {
    let path = directory.keep();
    panic!(
      "AOT app failed: {:?}\nstdout: {}\nstderr: {}\nfixture: {}",
      output.status,
      String::from_utf8_lossy(&output.stdout),
      String::from_utf8_lossy(&output.stderr),
      path.display()
    );
  }
  assert!(
    String::from_utf8_lossy(&output.stdout).contains("native-runtime:true\n")
      && String::from_utf8_lossy(&output.stdout).contains("aot-ok"),
    "stdout: {}\nstderr: {}",
    String::from_utf8_lossy(&output.stdout),
    String::from_utf8_lossy(&output.stderr)
  );

  fs::rename(&dylib, resources.join("saved.dylib")).unwrap();
  let output = run(&executable);
  assert!(!output.status.success());
  assert!(String::from_utf8_lossy(&output.stderr).contains("Missing AOT image"));
  fs::rename(resources.join("saved.dylib"), &dylib).unwrap();

  let original = fs::read(resources.join("app.bundle")).unwrap();
  let mut files = bundle.files;
  let mut assets: std::collections::BTreeMap<String, std::path::PathBuf> =
    serde_json::from_str(&files["assets.json"]).unwrap();
  for path in assets.values_mut() {
    *path = root.join("sum.wasm");
  }
  files.insert(
    "assets.json".into(),
    serde_json::to_string(&assets).unwrap(),
  );
  for (name, page) in bundle.pages {
    let page = omapp_runtime::bundle::unpack_page(&page).unwrap();
    files.insert(name, page.serialize(0));
  }
  files.insert(
    "app.js".into(),
    String::from_utf8(bundle.main.unwrap().to_vec()).unwrap(),
  );
  for (name, bytes) in bundle.scripts {
    files.insert(name, String::from_utf8(bytes.to_vec()).unwrap());
  }
  for name in ["app.js", worker.as_str()] {
    let mut changed = files.clone();
    changed.insert(name.into(), omapp_runtime::jsc::aot::source("0", name));
    omapp_runtime::bundle::write(&resources.join("app.bundle"), &changed).unwrap();
    let output = run(&executable);
    assert!(!output.status.success());
    assert!(
      String::from_utf8_lossy(&output.stderr).contains("app.dylib does not match app.bundle"),
      "{name}: {}",
      String::from_utf8_lossy(&output.stderr)
    );
  }
  fs::write(resources.join("app.bundle"), &original).unwrap();

  let jsc = std::path::PathBuf::from(std::env::var_os("OMAPP_JSC_LIBRARY").unwrap());
  let without_aot = root.join("without-aot").join(jsc.file_name().unwrap());
  fs::create_dir_all(without_aot.parent().unwrap()).unwrap();
  fs::copy(&jsc, &without_aot).unwrap();
  let output = build
    .env("OMAPP_JSC_LIBRARY", without_aot)
    .output()
    .unwrap();
  assert!(!output.status.success());
  assert_eq!(fs::read(resources.join("app.bundle")).unwrap(), original);

  let output = Command::new(env!("CARGO_BIN_EXE_omapp"))
    .current_dir(root)
    .args(["build", "main.js"])
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert!(!dylib.exists());
  assert!(
    !omapp_runtime::bundle::read(&resources)
      .unwrap()
      .main
      .unwrap()
      .starts_with(omapp_runtime::jsc::aot::AOT_PREFIX.as_bytes())
  );
  let output = run(&executable);
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert!(
    String::from_utf8_lossy(&output.stdout).contains("native-runtime:false\n")
      && String::from_utf8_lossy(&output.stdout).contains("aot-ok"),
    "stdout: {}\nstderr: {}",
    String::from_utf8_lossy(&output.stdout),
    String::from_utf8_lossy(&output.stderr)
  );

  for feature in ["jsExecute", "httpImport"] {
    fs::write(
      root.join("package.json"),
      format!(r#"{{"name":"AotTest","features":["{feature}"]}}"#),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omapp"))
      .current_dir(root)
      .args(["build", "main.js", "--aot"])
      .output()
      .unwrap();
    assert!(output.status.success());
    assert!(
      String::from_utf8_lossy(&output.stderr)
        .contains(&format!("--aot is ignored, because the {feature} feature")),
      "{}",
      String::from_utf8_lossy(&output.stderr)
    );
    assert!(!dylib.exists());
  }
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires an AOT-enabled OMAPP_JSC_LIBRARY and omapp-runtime"]
fn node_api_helpers_run_as_compiled_code() {
  let directory = tempfile::tempdir().unwrap();
  let root = directory.path();
  fs::write(root.join("package.json"), r#"{"name":"AotAddon"}"#).unwrap();
  let addon = Command::new("cc")
    .args(["-dynamiclib", "-undefined", "dynamic_lookup", "-o"])
    .arg(root.join("addon.node"))
    .arg(concat!(
      env!("CARGO_MANIFEST_DIR"),
      "/../runtime/tests/node/napi.c"
    ))
    .output()
    .unwrap();
  assert!(
    addon.status.success(),
    "{}",
    String::from_utf8_lossy(&addon.stderr)
  );
  // The functions of an addon come from a helper. Compiled without its source, it shows `[native code]`.
  fs::write(
    root.join("main.js"),
    r"import addon from './addon.node'; console.log(addon.add(20, 21), /\{ \[native code\] \}$/.test(String(addon.add))); process.exit(0);",
  )
  .unwrap();
  for (aot, expected) in [(false, "42 false"), (true, "42 true")] {
    let mut build = Command::new(env!("CARGO_BIN_EXE_omapp"));
    build.current_dir(root).args(["build", "main.js"]);
    if aot {
      build.arg("--aot");
    }
    let output = build.output().unwrap();
    assert!(
      output.status.success(),
      "{}",
      String::from_utf8_lossy(&output.stderr)
    );
    let output = run(&root.join("dist/AotAddon"));
    assert_eq!(
      String::from_utf8_lossy(&output.stdout).trim(),
      expected,
      "{}",
      String::from_utf8_lossy(&output.stderr)
    );
  }
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires an AOT-enabled OMAPP_JSC_LIBRARY and omapp-runtime"]
fn dynamic_imports_are_in_the_image() {
  let directory = tempfile::tempdir().unwrap();
  let root = directory.path();
  for (name, source) in [
    ("package.json", r#"{"name":"AotImports"}"#),
    ("dev.js", "globalThis.mode = 'dev-only';"),
    ("prod.js", "globalThis.mode = 'prod-only';"),
    ("dep.mjs", "export default () => 'esm';"),
    ("dep.cjs", "module.exports = () => 'cjs';"),
    (
      "main.js",
      r"import {join} from 'node:path';
        if (process.env.NODE_ENV === 'development') require('./dev.js'); else { require('./prod.js') }
        process.env.NODE_ENV !== 'production' && import('./dev.js');
        const loaded = [(await import('./dep.mjs')).default, require('./dep.cjs'),
          (await import(new URL('./dep.mjs', import.meta.url))).default, require(join(__dirname, './dep.cjs'))];
        console.log(mode, loaded.map(load => load()).join(), loaded.every(load => !String(load).includes('[native code]')));
        process.exit(0);",
    ),
  ] {
    fs::write(root.join(name), source).unwrap();
  }
  let build = |entry: &str| {
    Command::new(env!("CARGO_BIN_EXE_omapp"))
      .current_dir(root)
      .args(["build", entry, "--aot"])
      .output()
      .unwrap()
  };
  let output = build("main.js");
  let warnings = String::from_utf8_lossy(&output.stderr);
  assert!(
    output.status.success() && !warnings.contains("warning"),
    "{warnings}"
  );
  assert!(
    root
      .join("dist/AotImports.app/Contents/Resources/app.dylib")
      .is_file()
  );
  let output = run(&root.join("dist/AotImports"));
  assert_eq!(
    String::from_utf8_lossy(&output.stdout).trim(),
    "prod-only esm,cjs,esm,cjs true",
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  // The image has no code for a module that the build can't name.
  for source in [
    "import('./dep' + 2 + '.mjs')",
    "require('./dep' + process.argv[2])",
  ] {
    fs::write(root.join("unknown.js"), source).unwrap();
    let output = build("unknown.js");
    assert!(!output.status.success());
    assert!(
      String::from_utf8_lossy(&output.stderr).contains("Unknown import"),
      "{}",
      String::from_utf8_lossy(&output.stderr)
    );
  }
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires an AOT-enabled OMAPP_JSC_LIBRARY and omapp-runtime"]
fn classic_page_scripts_compile_and_keep_their_globals() {
  let directory = tempfile::tempdir().unwrap();
  let root = directory.path();
  fs::write(
    root.join("package.json"),
    r#"{"name":"AotClassic","features":[]}"#,
  )
  .unwrap();
  fs::write(root.join("main.js"), "import {app,BrowserWindow,ipcMain} from 'electron';\napp.on('window-all-closed', () => {});\nipcMain.handle('done', (_event, value) => { console.log('RESULT ' + value); process.exit(0); });\nawait app.whenReady();\napp.setActivationPolicy('prohibited');\nawait new BrowserWindow({show:false, focusable:false}).loadFile(import.meta.resolve('./page.html'));\n").unwrap();
  fs::write(root.join("preload.js"), "import {contextBridge,ipcRenderer} from 'electron'; contextBridge.exposeInMainWorld('bridge',{done:value=>ipcRenderer.invoke('done',value)});").unwrap();
  fs::write(
    root.join("page.html"),
    r#"<script type="preload" src="./preload.js"></script>
<script>var log = []; log.push(typeof early, typeof hoisted, hoisted(), this === window); function hoisted() { return typeof shared; } var shared = 1;</script>
<script src="./classic.js"></script>
<script type="module" src="./page.js"></script>
<script>"use strict"; log.push(this === window, typeof shared, shared, typeof later, (function () { return this; })() === undefined); var later = 'late'; function early() { return this; }</script>
<button onclick="log.push('click', typeof event, early() === undefined)">b</button>
<script>(() => log.push(typeof arguments))();</script>"#,
  )
  .unwrap();
  fs::write(root.join("classic.js"), "shared = shared + 1; var fromFile = () => 0; log.push(fromFile.name, Object.getOwnPropertyDescriptor(window, 'fromFile').configurable, Object.getOwnPropertyDescriptor(window, 'hoisted').enumerable);").unwrap();
  fs::write(root.join("page.js"), "log.push('module', typeof later, shared, typeof hoisted, window.later); document.querySelector('button').click(); await bridge.done(JSON.stringify(log));").unwrap();
  let mut results = Vec::new();
  for aot in [false, true] {
    let mut build = Command::new(env!("CARGO_BIN_EXE_omapp"));
    build.current_dir(root).args(["build", "main.js"]);
    if aot {
      build.arg("--aot");
    }
    let output = build.output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    if aot {
      // Only the script that reads `arguments` outside functions runs in the interpreter.
      assert_eq!(
        stderr.matches("--aot cannot compile").count(),
        1,
        "{stderr}"
      );
      assert!(
        stderr.contains("because it is a classic page script. It reads `arguments`"),
        "{stderr}"
      );
    }
    let output = run(&root.join("dist/AotClassic"));
    let stdout = String::from_utf8_lossy(&output.stdout);
    results.push(
      stdout
        .lines()
        .find_map(|line| line.strip_prefix("RESULT "))
        .unwrap_or_else(|| panic!("{stdout}{}", String::from_utf8_lossy(&output.stderr)))
        .to_owned(),
    );
  }
  assert_eq!(
    results[0],
    r#"["undefined","function","undefined",true,"fromFile",false,true,true,"number",2,"undefined",true,"undefined","module","string",2,"function","late","click","object",true]"#
  );
  assert_eq!(results[1], results[0]);
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires an AOT-enabled OMAPP_JSC_LIBRARY and omapp-runtime"]
fn source_maps_give_the_places_in_stacks_of_aot_code() {
  let directory = tempfile::tempdir().unwrap();
  let root = directory.path();
  fs::write(
    root.join("package.json"),
    r#"{"name":"AotMap","features":[]}"#,
  )
  .unwrap();
  fs::write(
    root.join("helper.ts"),
    "export function deep(n: number): string {\n  if (n === 0) {\n    return new Error('probe').stack!;\n  }\n  return deep(n - 1);\n}\n",
  )
  .unwrap();
  // `using` makes the build print the script again, and `process` puts text into the line.
  for main in [
    "import {deep} from './helper.ts';\nconst stack = process.pid > 0 && deep(2);\nconsole.log('STACK ' + stack.split('\\n')[1]);\nprocess.exit(0);\n",
    "import {deep} from './helper.ts';\n{ using x = {[Symbol.dispose]() {}}; }\nconst stack = process.pid > 0 && deep(2);\nconsole.log('STACK ' + stack.split('\\n')[1]);\nprocess.exit(0);\n",
  ] {
    fs::write(root.join("main.js"), main).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_omapp"))
      .current_dir(root)
      .args(["build", "main.js", "--aot", "--sourcemap"])
      .output()
      .unwrap();
    assert!(
      output.status.success(),
      "{}",
      String::from_utf8_lossy(&output.stderr)
    );
    let output = run(&root.join("dist/AotMap"));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let place = stdout
      .lines()
      .find_map(|line| line.strip_prefix("STACK "))
      .unwrap_or_else(|| panic!("{stdout}{}", String::from_utf8_lossy(&output.stderr)));
    // V8's form: "    at deep (./app.js:line:column)". The image keeps the path of the entry from its build folder.
    let place = place.split_once(" (").unwrap().1.trim_end_matches(')');
    let (file, place) = place.split_once(':').unwrap();
    assert_eq!(file, "./app.js");
    let (line, column) = place.split_once(':').unwrap();
    let map = fs::read_to_string(root.join("dist/app.js.map")).unwrap();
    let map = oxc_sourcemap::SourceMap::from_json_string(&map).unwrap();
    let token = map
      .lookup_token(
        &map.generate_lookup_table(),
        line.parse::<u32>().unwrap() - 1,
        column.parse::<u32>().unwrap() - 1,
      )
      .unwrap();
    let source = map.get_source(token.get_source_id().unwrap()).unwrap();
    assert!(source.ends_with("helper.ts"), "{source}");
    assert_eq!(
      (token.get_src_line(), token.get_src_col()),
      (2, 15),
      "{place}"
    );
  }
  // No path of the build folder goes into the image.
  let dylib = root.join("dist/AotMap.app/Contents/Resources/app.dylib");
  let image = fs::read(&dylib).unwrap();
  let output = Command::new(env!("CARGO_BIN_EXE_omapp"))
    .current_dir(root)
    .args(["build", "main.js", "--aot", "--sourcemap"])
    .output()
    .unwrap();
  assert!(output.status.success());
  assert!(fs::read(&dylib).unwrap() == image);
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires an AOT-enabled OMAPP_JSC_LIBRARY and omapp-runtime"]
fn refuses_aot_images_that_do_not_fit() {
  use object::{Object, ObjectSection};

  let directory = tempfile::tempdir().unwrap();
  let root = directory.path();
  fs::write(
    root.join("package.json"),
    r#"{"name":"AotFit","features":[]}"#,
  )
  .unwrap();
  fs::write(
    root.join("main.js"),
    "console.log('fit-ok'); process.exit(0);",
  )
  .unwrap();
  let output = Command::new(env!("CARGO_BIN_EXE_omapp"))
    .current_dir(root)
    .args(["build", "main.js", "--aot"])
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  let app = root.join("dist/AotFit.app/Contents");
  let executable = root.join("dist/AotFit");
  let dylib = app.join("Resources/app.dylib");
  let jsc = app.join("Frameworks/libJavaScriptCore.dylib");
  let expect = |message: &str| {
    let output = run(&executable);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if message.is_empty() {
      assert!(
        String::from_utf8_lossy(&output.stdout).contains("fit-ok"),
        "{stderr}"
      );
    } else {
      assert!(
        !output.status.success() && stderr.contains(message),
        "{stderr}"
      );
    }
  };
  expect("");

  let image = fs::read(&dylib).unwrap();
  // Bytes changed in place need a new signature, or macOS kills the process that loads them.
  let replace = |bytes: &[u8]| {
    fs::write(&dylib, bytes).unwrap();
    let signed = Command::new("codesign")
      .args(["--force", "--sign", "-"])
      .arg(&dylib)
      .output()
      .unwrap();
    assert!(signed.status.success());
  };
  let runtime = omapp_runtime::jsc::RUNTIME_SCRIPTS.as_bytes();
  let at = image
    .windows(runtime.len())
    .position(|bytes| bytes == runtime)
    .unwrap();
  let mut other = image.clone();
  other[at..at + runtime.len()].fill(b'0');
  replace(&other);
  expect("app.dylib was built for another runtime");

  let file =
    object::read::macho::MachOFile64::<object::Endianness>::parse(image.as_slice()).unwrap();
  let header = file
    .section_by_name("__header")
    .unwrap()
    .file_range()
    .unwrap()
    .0 as usize;
  let mut other = image.clone();
  // The identity of the engine follows the magic and the stamp of the image header.
  other[header + 16] ^= 1;
  replace(&other);
  expect("it was built for another JavaScriptCore");
  replace(&image);
  expect("");

  let aot = std::path::PathBuf::from(std::env::var_os("OMAPP_JSC_LIBRARY").unwrap());
  let saved = fs::read(&jsc).unwrap();
  fs::copy(aot.with_file_name("libJavaScriptCore.dylib"), &jsc).unwrap();
  expect("app.dylib needs the JavaScriptCore of its build");
  fs::write(&jsc, saved).unwrap();

  fs::remove_file(&dylib).unwrap();
  expect("Missing AOT image");
}
