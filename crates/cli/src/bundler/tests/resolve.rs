use super::*;

#[test]
fn export_conditions_keep_order_and_accept_arrays() {
  let dir = tempfile::tempdir().unwrap();
  let package = dir.path().join("node_modules/ordered");
  fs::create_dir_all(&package).unwrap();
  fs::write(
    package.join("package.json"),
    r#"{"exports":{"default":[{"unsupported":"./bad.js"},"./good.js"],"node":"./bad.js"}}"#,
  )
  .unwrap();
  fs::write(package.join("good.js"), "export default 42").unwrap();
  let entry = dir.path().join("app.js");
  fs::write(
    &entry,
    "import answer from 'ordered';if(answer!==42)throw Error('conditions')",
  )
  .unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  let engine = omapp_runtime::host::context::JsContext::new(
    omapp_runtime::engine::LightJs::load().unwrap(),
    Rc::default(),
    omapp_runtime::engine::Role::Main,
  )
  .unwrap();
  engine.load_bundle(&files, "app.js").unwrap();
}

#[test]
fn package_loaders_transform_files_with_source_maps() {
  let dir = tempfile::tempdir().unwrap();
  fs::write(
    dir.path().join("package.json"),
    r#"{"loaders":{".txt":"./loader.ts"}}"#,
  )
  .unwrap();
  fs::write(dir.path().join("note.txt"), "hello\nsecond\nthird").unwrap();
  let entry = dir.path().join("app.ts");
  fs::write(
    &entry,
    "import text, {fail} from './note.txt';globalThis.text=text;globalThis.fail=fail;",
  )
  .unwrap();
  let cache = Rc::new(Cache::default());
  for version in ["first", "second"] {
    fs::write(dir.path().join("loader.ts"), format!("import {{basename}} from 'node:path';\nexport default {{\n  async load({{filename, content}}: {{filename: string; content: string}}) {{\n    await new Promise(resolve => setTimeout(resolve, 1));\n    const text = basename(filename) + ':' + content + ':{version}';\n    return {{type: 'ts', code: `const text: string = ${{JSON.stringify(text)}};\\nexport default text;\\nexport function fail() {{ throw new Error(text) }}`, map: {{version: 3, sources: ['note.txt'], sourcesContent: [content], names: [], mappings: 'AAAA;AACA;AACA'}}}};\n  }},\n}};\n")).unwrap();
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
      let engine = omapp_runtime::host::context::JsContext::new(
        omapp_runtime::engine::LightJs::load().unwrap(),
        Rc::default(),
        omapp_runtime::engine::Role::Main,
      )
      .unwrap();
      engine.load_bundle(&files, "app.js").unwrap();
      assert_eq!(
        engine.eval("globalThis.text", "omapp:test").unwrap(),
        format!("note.txt:hello\nsecond\nthird:{version}")
      );
      if production {
        assert!(!files["package.json"].contains("\"loaders\""));
        assert!(files.values().all(|code| !code.contains("loader.ts")));
        continue;
      }
      let stack = engine
        .eval(
          "(()=>{try{fail()}catch(error){return error.stack}})()",
          "omapp:test",
        )
        .unwrap();
      // The message has more lines: find the first frame.
      let mut location = stack
        .lines()
        .find(|line| line.starts_with("    at "))
        .unwrap()
        .trim_end_matches(')')
        .rsplitn(3, ':');
      let column: u32 = location.next().unwrap().parse().unwrap();
      let line: u32 = location.next().unwrap().parse().unwrap();
      let definition: Value = files["app.js"]
        .lines()
        .map(|line| {
          serde_json::from_str::<Value>(
            line
              .strip_prefix("$omappDefine(")
              .unwrap()
              .strip_suffix(");")
              .unwrap(),
          )
          .unwrap()
        })
        .find(|definition| {
          definition["url"]
            .as_str()
            .is_some_and(|url| url.ends_with("note.txt"))
        })
        .unwrap();
      let json = definition["map"].to_string();
      let map = oxc_sourcemap::SourceMap::from_json_string(&json).unwrap();
      let token = map
        .lookup_token(&map.generate_lookup_table(), line - 1, column - 1)
        .unwrap();
      assert_eq!(token.get_src_line(), 2, "{stack}");
      assert_eq!(
        map.get_source_content(token.get_source_id().unwrap()),
        Some("hello\nsecond\nthird")
      );
    }
  }
  fs::write(
    dir.path().join("loader.ts"),
    "export default {load() { throw new TypeError('bad note') }}",
  )
  .unwrap();
  let error = compile(&entry, Realm::Main, None, Rc::default(), false, Some(cache)).unwrap_err();
  let message = format!("{error:#}");
  assert!(
    message.contains("Loader ./loader.ts failed on") && message.contains("TypeError: bad note"),
    "{message}"
  );
}

#[test]
fn nearest_package_version_reaches_dev_and_production_apps() {
  let dir = tempfile::tempdir().unwrap();
  let source = dir.path().join("src");
  fs::create_dir(&source).unwrap();
  let entry = source.join("app.ts");
  let package = dir.path().join("package.json");
  fs::write(&package, r#"{"name":"package_name","productName":"My_App","version":"1.2.3","scripts":{"dev":"private command"}}"#).unwrap();
  let watched = Rc::default();
  for (local_package, version) in [
    (None, "1.2.3"),
    (Some("{}"), "0.0.0"),
    (Some(r#"{"version":"2.0.0"}"#), "2.0.0"),
    (Some(r#"{"version":"2.0.0-beta_1"}"#), "2.0.0-beta_1"),
  ] {
    if let Some(package) = local_package {
      fs::write(source.join("package.json"), package).unwrap();
    }
    for production in [false, true] {
      fs::write(
        &entry,
        format!(
          r#"
            import {{app}} from 'omapp';
            if (app.getVersion() !== '{version}') throw Error('App version');
            if (process.versions.omapp !== '{}') throw Error('Runtime version');
            if (app.isPackaged !== {production}) throw Error('Packaged status');
            const {{NODE_ENV}} = process.env;
            if (NODE_ENV !== process.env.NODE_ENV) throw Error('NODE_ENV: ' + NODE_ENV);
          "#,
          omapp_runtime::VERSION
        ),
      )
      .unwrap();
      let files = compile(
        &entry,
        Realm::Main,
        None,
        Rc::clone(&watched),
        production,
        None,
      )
      .unwrap();
      let metadata: Value = serde_json::from_str(&files["package.json"]).unwrap();
      assert!(metadata.get("scripts").is_none());
      assert_eq!(
        metadata["name"],
        if local_package.is_none() {
          "package_name"
        } else {
          "App"
        }
      );
      assert_eq!(
        metadata["identifier"],
        if local_package.is_none() {
          "com.omapp.package-name"
        } else {
          "com.omapp.App"
        }
      );
      if !production {
        assert_eq!(
          omapp_runtime::desktop::Desktop::new(&files)
            .unwrap()
            .check()
            .unwrap(),
          0
        );
      } else {
        let output = tempfile::tempdir().unwrap();
        omapp_runtime::bundle::write(&output.path().join("app.bundle"), &files).unwrap();
        let bundle = omapp_runtime::bundle::read(output.path()).unwrap();
        assert_eq!(
          omapp_runtime::desktop::Desktop::load_bundle(bundle, false)
            .unwrap()
            .check()
            .unwrap(),
          0
        );
      }
    }
  }
  assert!(watched.borrow().contains(&package));
  assert!(watched.borrow().contains(&source.join("package.json")));
}

#[cfg(unix)]
#[test]
fn node_gyp_build_bindings_and_loaders_find_addons_at_build_time() {
  let dir = tempfile::tempdir().unwrap();
  let modules = dir.path().join("node_modules");
  let platform = match std::env::consts::OS {
    "macos" => "darwin",
    os => os,
  };
  let arch = match std::env::consts::ARCH {
    "aarch64" => "arm64",
    _ => "x64",
  };
  let library = dir.path().join("addon.node");
  let mut command = std::process::Command::new("cc");
  if cfg!(target_os = "macos") {
    command.args(["-dynamiclib", "-undefined", "dynamic_lookup"]);
  } else {
    command.args(["-shared", "-fPIC"]);
  }
  let output = command
    .arg("-o")
    .arg(&library)
    .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../runtime/tests/node/napi.c"))
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  for (name, addon, code) in [
    (
      "gyp",
      Some(format!("prebuilds/{platform}-{arch}/gyp.napi.node")),
      "module.exports=require('node-gyp-build')(__dirname);",
    ),
    (
      "bound",
      Some("build/Release/bound.node".into()),
      "module.exports=require('bindings')('bound');",
    ),
    (
      "missing",
      None,
      "try{module.exports=require('node-gyp-build')(__dirname)}catch(error){module.exports=error.message}",
    ),
  ] {
    let package = modules.join(name);
    fs::create_dir_all(package.join("lib")).unwrap();
    fs::write(
      package.join("package.json"),
      format!(r#"{{"name":"{name}","main":"lib/index.js"}}"#),
    )
    .unwrap();
    fs::write(package.join("lib/index.js"), code).unwrap();
    if let Some(addon) = addon {
      fs::create_dir_all(package.join(&addon).parent().unwrap()).unwrap();
      fs::copy(&library, package.join(addon)).unwrap();
    }
  }
  fs::write(dir.path().join("package.json"), r#"{"name":"gyp_app"}"#).unwrap();
  let entry = dir.path().join("app.js");
  fs::write(&entry, "import gyp from 'gyp'; import bound from 'bound'; import missing from 'missing'; if(gyp.add(1,2)!==4 || bound.add(2,2)!==5 || !missing.startsWith('No native build was found'))throw Error('addons '+missing);").unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  let native: std::collections::BTreeMap<String, PathBuf> =
    serde_json::from_str(&files["native.json"]).unwrap();
  assert_eq!(native.len(), 2, "{native:?}");
  assert_eq!(
    omapp_runtime::desktop::Desktop::new(&files)
      .unwrap()
      .check()
      .unwrap(),
    0
  );
  // A cross build takes the prebuild of the target, not a local build, and fails when there is none.
  let gyp = modules.join("gyp");
  fs::create_dir_all(gyp.join("build/Release")).unwrap();
  fs::copy(&library, gyp.join("build/Release/gyp.node")).unwrap();
  let other = if platform == "linux" {
    "win32"
  } else {
    "linux"
  };
  fs::create_dir_all(gyp.join(format!("prebuilds/{other}-x64"))).unwrap();
  fs::write(gyp.join(format!("prebuilds/{other}-x64/gyp.napi.node")), "").unwrap();
  let cross = Some(crate::build_target::BuildTarget::new(other, "x64").unwrap());
  let build = |code: &str| {
    fs::write(&entry, code).unwrap();
    compile_with_options(
      &entry,
      Realm::Main,
      None,
      Rc::default(),
      Options {
        production: true,
        cross,
        ..Default::default()
      },
    )
  };
  let files = build("import gyp from 'gyp'; console.log(gyp);").unwrap();
  let native: Vec<PathBuf> =
    serde_json::from_str::<std::collections::BTreeMap<String, PathBuf>>(&files["native.json"])
      .unwrap()
      .into_values()
      .collect();
  assert_eq!(
    native,
    [gyp
      .join(format!("prebuilds/{other}-x64/gyp.napi.node"))
      .canonicalize()
      .unwrap()]
  );
  let error = build("import missing from 'missing'; console.log(missing);").unwrap_err();
  let error = format!("{error:#}");
  assert!(
    error.contains(&format!(
      "No native build was found for platform={other} arch=x64"
    )),
    "{error}"
  );

  // A loader uses the host addon even for a cross build. Only the result ships with the app.
  let compiler = modules.join("compiler");
  let binding = modules.join("compiler-native");
  fs::create_dir(&compiler).unwrap();
  fs::create_dir(&binding).unwrap();
  fs::copy(&library, binding.join("binding.node")).unwrap();
  fs::write(binding.join("package.json"), r#"{"main":"binding.node"}"#).unwrap();
  fs::write(
    compiler.join("package.json"),
    r#"{"optionalDependencies":{"compiler-native":"1","compiler-missing":"1"}}"#,
  )
  .unwrap();
  fs::write(
    compiler.join("index.js"),
    "const name = 'compiler-native'; module.exports = require(name);",
  )
  .unwrap();
  fs::write(
    dir.path().join("package.json"),
    r#"{"name":"app","loaders":{".txt":"./loader.ts"}}"#,
  )
  .unwrap();
  fs::write(dir.path().join("loader.ts"), "import compiler from 'compiler'; export default {load({content}) {return {type:'js', code:'export default '+compiler.add(Number(content),21)}}}").unwrap();
  fs::write(dir.path().join("value.txt"), "20").unwrap();
  let files =
    build("import value from './value.txt'; if (value !== 42) throw Error('native loader')")
      .unwrap();
  assert!(!files.contains_key("native.json"));
  assert_eq!(
    omapp_runtime::desktop::Desktop::new(&files)
      .unwrap()
      .check()
      .unwrap(),
    0
  );
}

#[cfg(unix)]
#[test]
fn native_addons_copy_package_paths_and_survive_relocation() {
  for production in [false, true] {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("source");
    let package = input.join("node_modules/@fixture/native");
    fs::create_dir_all(package.join("build")).unwrap();
    fs::create_dir_all(input.join("local/build")).unwrap();
    fs::write(
      input.join("package.json"),
      r#"{"name":"local_app","productName":"Local App"}"#,
    )
    .unwrap();
    fs::write(
      package.join("package.json"),
      r#"{"name":"@fixture/native","main":"index.cjs"}"#,
    )
    .unwrap();
    fs::write(
      package.join("index.cjs"),
      "module.exports=require('./build/addon');",
    )
    .unwrap();
    let library = package.join("build/addon.node");
    let mut command = std::process::Command::new("cc");
    if cfg!(target_os = "macos") {
      command.args(["-dynamiclib", "-undefined", "dynamic_lookup"]);
    } else {
      command.args(["-shared", "-fPIC"]);
    }
    let output = command
      .arg("-o")
      .arg(&library)
      .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../runtime/tests/node/napi.c"))
      .output()
      .unwrap();
    assert!(
      output.status.success(),
      "{}",
      String::from_utf8_lossy(&output.stderr)
    );
    fs::copy(&library, input.join("local/build/own.node")).unwrap();
    let entry = input.join("app.js");
    fs::write(&entry, "import addon, {add} from '@fixture/native/build/addon.node'; import wrapper from '@fixture/native'; import local from './local/build/own.node'; import {app, BrowserWindow} from 'omapp'; if(add(20,21)!==42 || addon!==wrapper || addon.state()!==1 || local.state()!==1)throw Error('native imports'); app.whenReady().then(()=>new BrowserWindow().loadFile(import.meta.resolve('./index.html')));").unwrap();
    fs::write(input.join("index.html"), "<script type='preload'>import addon from '@fixture/native/build/addon.node'; if(addon.add(1,2)!==4 || addon.state()!==1)throw Error('preload addon');</script><body>Native addon</body>").unwrap();
    let watched = Rc::default();
    let files = compile(
      &entry,
      Realm::Main,
      None,
      Rc::clone(&watched),
      production,
      None,
    )
    .unwrap();
    assert!(watched.borrow().contains(&library.canonicalize().unwrap()));
    assert_eq!(
      omapp_runtime::desktop::Desktop::new(&files)
        .unwrap()
        .check()
        .unwrap(),
      0
    );
    let output = dir.path().join("dist");
    crate::packaging::package_app(
      &output,
      &files,
      &entry,
      &input,
      crate::build_target::BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH).unwrap(),
      None,
    )
    .unwrap();
    let moved = dir.path().join("relocated");
    fs::rename(output, &moved).unwrap();
    fs::rename(&input, dir.path().join("hidden-source")).unwrap();
    let assets = if cfg!(target_os = "macos") {
      moved.join("Local App.app/Contents/Resources")
    } else {
      moved.clone()
    };
    let bundle = omapp_runtime::bundle::read(&moved).unwrap();
    assert!(!bundle.files["native.json"].contains(input.to_str().unwrap()));
    let native: std::collections::BTreeMap<String, PathBuf> =
      serde_json::from_str(&bundle.files["native.json"]).unwrap();
    assert_eq!(native.len(), 2);
    for name in [
      "@fixture/native/build/addon.node",
      "local_app/local/build/own.node",
    ] {
      let path = assets.join("node_modules").join(name);
      assert!(!path.exists(), "Copied packed addon: {name}");
      assert!(bundle.scripts.contains_key(&format!("node_modules/{name}")));
    }
    assert_eq!(
      omapp_runtime::desktop::Desktop::load_bundle(bundle, false)
        .unwrap()
        .check()
        .unwrap(),
      0
    );
  }
}

#[test]
fn native_addons_reject_renderer_imports_and_output_collisions() {
  let dir = tempfile::tempdir().unwrap();
  let first = dir.path().join("node_modules/native/addon.node");
  let second = dir
    .path()
    .join("node_modules/parent/node_modules/native/addon.node");
  fs::create_dir_all(first.parent().unwrap()).unwrap();
  fs::create_dir_all(second.parent().unwrap()).unwrap();
  fs::write(&first, [0, 255, 128]).unwrap();
  fs::write(&second, [0, 255, 129]).unwrap();
  let entry = dir.path().join("app.js");
  fs::write(
    &entry,
    "import addon from './node_modules/native/addon.node';",
  )
  .unwrap();
  assert!(
    compile(&entry, Realm::Renderer, None, Rc::default(), false, None)
      .unwrap_err()
      .to_string()
      .contains("unavailable in page scripts")
  );
  fs::write(&entry, "import a from './node_modules/native/addon.node';import b from './node_modules/parent/node_modules/native/addon.node';").unwrap();
  assert!(
    compile(&entry, Realm::Main, None, Rc::default(), false, None)
      .unwrap_err()
      .to_string()
      .contains("output collision")
  );
}

#[test]
fn resolves_dotted_files_package_imports_browser_fields_and_type_only_imports() {
  let dir = tempfile::tempdir().unwrap();
  let modules = dir.path().join("node_modules");
  for (path, source) in [
    (
      "app.config.ts",
      "export interface Shape { value: string } export const value = 'dotted';",
    ),
    (
      "app.ts",
      "import { Shape, value } from './app.config'; import { emit } from 'emitter'; import { path } from 'scoped'; const shape: Shape = { value }; globalThis.result = [shape.value, emit(), path].join(':');",
    ),
    ("style.css", "@import './base.css' é;"),
    (
      "node_modules/emitter/package.json",
      r#"{"main":"node.js","browser":"browser.js"}"#,
    ),
    (
      "node_modules/emitter/node.js",
      "const {EventEmitter}=require('events');exports.emit=()=>'node:'+typeof EventEmitter;",
    ),
    (
      "node_modules/emitter/browser.js",
      "const {EventEmitter}=require('events');exports.emit=()=>new EventEmitter().kind;",
    ),
    (
      "node_modules/events/package.json",
      r#"{"main":"events.js"}"#,
    ),
    (
      "node_modules/events/events.js",
      "class EventEmitter{kind='polyfill'};module.exports={EventEmitter};",
    ),
    (
      "node_modules/scoped/package.json",
      r##"{"type":"module","exports":"./index.js","imports":{"#path":{"node":"./node.js","default":"./browser.js"},"#*":"./lib/*.js"}}"##,
    ),
    (
      "node_modules/scoped/index.js",
      "import {name} from '#path'; import {suffix} from '#suffix'; export const path = name + suffix;",
    ),
    ("node_modules/scoped/node.js", "export const name = 'node';"),
    (
      "node_modules/scoped/browser.js",
      "export const name = 'browser';",
    ),
    (
      "node_modules/scoped/lib/suffix.js",
      "export const suffix = '!';",
    ),
  ] {
    fs::create_dir_all(dir.path().join(path).parent().unwrap()).unwrap();
    fs::write(dir.path().join(path), source).unwrap();
  }
  assert!(modules.is_dir());
  for (realm, expected) in [
    (Realm::Main, "dotted:node:function:node!"),
    (Realm::Renderer, "dotted:polyfill:browser!"),
  ] {
    let files = compile(
      &dir.path().join("app.ts"),
      realm,
      None,
      Rc::default(),
      false,
      None,
    )
    .unwrap();
    let engine = omapp_runtime::host::context::JsContext::new(
      omapp_runtime::engine::LightJs::load().unwrap(),
      Rc::default(),
      omapp_runtime::engine::Role::Main,
    )
    .unwrap();
    engine.load_bundle(&files, "app.js").unwrap();
    assert_eq!(engine.eval("result", "test").unwrap(), expected);
  }
  assert!(
    css(
      &dir.path().join("style.css"),
      None,
      &mut Vec::new(),
      &Shared::default()
    )
    .is_err()
  );
}

#[test]
fn app_imports_map_bare_specifiers_in_dependencies() {
  let dir = tempfile::tempdir().unwrap();
  for (path, source) in [
    (
      "package.json",
      r##"{"imports":{"heavy":"./fake.js","heavy/*":{"node":"./fake.js","default":"./missing.js"},"swap":"other","#local":"./local.js"}}"##,
    ),
    (
      "app.ts",
      "import { dep } from 'dep'; import { other } from 'swap'; import { local } from '#local'; globalThis.result = [dep, other, local].join(':');",
    ),
    ("fake.js", "export const name = 'fake', core = '!';"),
    ("local.js", "export const local = 'local';"),
    (
      "node_modules/dep/package.json",
      r#"{"type":"module","main":"index.js"}"#,
    ),
    (
      "node_modules/dep/index.js",
      "import { name } from 'heavy'; import { core } from 'heavy/core'; export const dep = name + core;",
    ),
    (
      "node_modules/heavy/package.json",
      r#"{"type":"module","main":"index.js"}"#,
    ),
    ("node_modules/heavy/index.js", "export const name = 'real';"),
    ("node_modules/heavy/core.js", "export const core = '?';"),
    (
      "node_modules/other/package.json",
      r#"{"type":"module","main":"index.js"}"#,
    ),
    (
      "node_modules/other/index.js",
      "export const other = 'other';",
    ),
  ] {
    fs::create_dir_all(dir.path().join(path).parent().unwrap()).unwrap();
    fs::write(dir.path().join(path), source).unwrap();
  }
  let entry = dir.path().join("app.ts");
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  let engine = omapp_runtime::host::context::JsContext::new(
    omapp_runtime::engine::LightJs::load().unwrap(),
    Rc::default(),
    omapp_runtime::engine::Role::Main,
  )
  .unwrap();
  engine.load_bundle(&files, "app.js").unwrap();
  assert_eq!(engine.eval("result", "test").unwrap(), "fake!:other:local");
  fs::write(
    dir.path().join("package.json"),
    r#"{"imports":{"swap":"heavy","heavy":"swap"}}"#,
  )
  .unwrap();
  let error = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap_err();
  assert!(format!("{error:#}").contains("maps again"), "{error:#}");
}

#[test]
fn tsconfig_paths_and_css_package_exports() {
  let dir = tempfile::tempdir().unwrap();
  for (path, source) in [
    (
      "tsconfig.base.json",
      r#"{"compilerOptions":{"baseUrl":".","paths":{"@/*":["./missing/*","./src/*"],"exact":["./src/exact.ts"]}}}"#,
    ),
    (
      "tsconfig.json",
      "{\n  // \"extends\": \"./other\",\n  \"extends\": \"./tsconfig.base\",\n  /* , */ \"compilerOptions\": { \"strict\": true, \"jsx\": \"a//b\", },\n}",
    ),
    (
      "app.ts",
      "import { a } from '@/lib/a'; import { exact } from 'exact'; import { dep } from 'dep'; globalThis.result = [a, exact, dep].join(':'); console.log(import.meta.resolve('./index.html'));",
    ),
    ("src/lib/a.ts", "export const a = 'a';"),
    ("src/exact.ts", "export const exact = 'exact';"),
    (
      "node_modules/dep/package.json",
      r#"{"type":"module","main":"index.js"}"#,
    ),
    ("node_modules/dep/index.js", "export const dep = 'dep';"),
    (
      "node_modules/kit/package.json",
      r#"{"exports":{".":{"types":"./index.d.ts","default":"./index.js"},"./theme.css":"./dist/theme.css"}}"#,
    ),
    ("node_modules/kit/dist/theme.css", ".kit{color:red}"),
    ("style.css", "@import 'kit/theme.css';"),
    ("index.html", "<link rel='stylesheet' href='style.css'>"),
  ] {
    fs::create_dir_all(dir.path().join(path).parent().unwrap()).unwrap();
    fs::write(dir.path().join(path), source).unwrap();
  }
  let entry = dir.path().join("app.ts");
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  assert!(files["index.html"].contains(".kit{color:red}"));
  let engine = omapp_runtime::host::context::JsContext::new(
    omapp_runtime::engine::LightJs::load().unwrap(),
    Rc::default(),
    omapp_runtime::engine::Role::Main,
  )
  .unwrap();
  engine.load_bundle(&files, "app.js").unwrap();
  assert_eq!(engine.eval("result", "test").unwrap(), "a:exact:dep");
}

#[test]
fn workers_keep_native_addons_from_earlier_modules() {
  let dir = tempfile::tempdir().unwrap();
  fs::create_dir_all(dir.path().join("node_modules/native")).unwrap();
  fs::write(dir.path().join("node_modules/native/addon.node"), [0]).unwrap();
  fs::write(
    dir.path().join("native.js"),
    "import addon from './node_modules/native/addon.node'; export default addon;",
  )
  .unwrap();
  fs::write(dir.path().join("worker.js"), "postMessage(1);").unwrap();
  fs::write(
    dir.path().join("spawn.js"),
    "export const worker = () => new Worker(new URL('./worker.js', import.meta.url));",
  )
  .unwrap();
  let entry = dir.path().join("app.js");
  fs::write(&entry, "import addon from './native.js'; import {worker} from './spawn.js'; globalThis.x = [addon, worker];").unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  let native: std::collections::BTreeMap<String, PathBuf> =
    serde_json::from_str(&files["native.json"]).unwrap();
  assert_eq!(
    native["native/addon.node"],
    dir
      .path()
      .join("node_modules/native/addon.node")
      .canonicalize()
      .unwrap()
  );
}

#[test]
fn package_folders_css_packages_and_asset_urls() {
  let dir = tempfile::tempdir().unwrap();
  let package = dir.path().join("node_modules/pkg");
  fs::create_dir_all(package.join("constants")).unwrap();
  fs::create_dir_all(package.join("dist")).unwrap();
  fs::write(
    package.join("constants/package.json"),
    r#"{"main":"../dist/constants.js"}"#,
  )
  .unwrap();
  fs::write(package.join("package.json"), r#"{"name":"pkg"}"#).unwrap();
  fs::write(
    package.join("dist/constants.js"),
    "export const answer = 42",
  )
  .unwrap();
  let style = dir.path().join("node_modules/anim");
  fs::create_dir_all(&style).unwrap();
  fs::write(
    style.join("package.json"),
    r#"{"exports":{".":{"style":"./anim.css"}}}"#,
  )
  .unwrap();
  fs::write(style.join("anim.css"), ".spin{color:red}").unwrap();
  fs::write(dir.path().join("logo.png"), b"png").unwrap();
  fs::write(dir.path().join("x_bg.wasm"), b"wasm").unwrap();
  fs::write(dir.path().join("style.css"), "@import 'anim';").unwrap();
  fs::write(
    dir.path().join("index.html"),
    "<link rel='stylesheet' href='style.css'>",
  )
  .unwrap();
  let entry = dir.path().join("app.js");
  fs::write(
    &entry,
    "import { answer } from 'pkg/constants';
        const logo = new URL('./logo.png', import.meta.url).href;
        const wasm = new URL('x_bg.wasm', import.meta.url).href;
        if (answer !== 42 || !logo.startsWith('app:///assets/') || !wasm.endsWith('.wasm') || !wasm.startsWith('app:///assets/')) throw Error(logo + wasm);
        console.log(import.meta.resolve('./index.html'));",
  )
  .unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  assert!(files["index.html"].contains(".spin{color:red}"));
  let assets: std::collections::BTreeMap<String, PathBuf> =
    serde_json::from_str(&files["assets.json"]).unwrap();
  assert_eq!(assets.len(), 2);
  let engine = omapp_runtime::host::context::JsContext::new(
    omapp_runtime::engine::LightJs::load().unwrap(),
    Rc::default(),
    omapp_runtime::engine::Role::Main,
  )
  .unwrap();
  engine.load_bundle(&files, "app.js").unwrap();
}

#[test]
fn http_imports_download_with_the_feature() {
  use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
  };
  let listener = TcpListener::bind("127.0.0.1:0").unwrap();
  let address = listener.local_addr().unwrap();
  let origin = format!("http://{address}");
  let server = std::thread::spawn(move || {
    for mut socket in listener.incoming().flatten() {
      let (mut request, mut byte) = (Vec::new(), [0]);
      while !request.ends_with(b"\r\n\r\n") && socket.read_exact(&mut byte).is_ok() {
        request.push(byte[0]);
      }
      if request.is_empty() {
        break;
      }
      let body = match String::from_utf8_lossy(&request)
        .split(' ')
        .nth(1)
        .unwrap_or("")
      {
        "/lib/a.js" => {
          // A computed import in a remote module must not make the build scan a local directory.
          "import b from './b.js'; import c from '/c.js'; export default b + c; export const url = import.meta.url; export const load = name => import(`./${name}.js`);"
        }
        "/lib/b.js" => "export default 40",
        "/c.js" => "export default 2",
        "/style.css" => "@import './more.css'; .a{background:url(img/a.png)}",
        "/more.css" => ".b{color:red}",
        _ => "",
      };
      let _ = write!(
        socket,
        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
      );
    }
  });
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("main.js");
  fs::write(
        &entry,
        format!("import a, {{url}} from '{origin}/lib/a.js'; globalThis.result = a + ' ' + url; globalThis.page = import.meta.resolve('./index.html'); globalThis.later = () => import(globalThis.name);"),
    )
    .unwrap();
  fs::write(
        dir.path().join("index.html"),
        format!(r#"<link rel="stylesheet" href="{origin}/style.css"><script type="module" src="{origin}/c.js"></script>"#),
    )
    .unwrap();
  let package = dir.path().join("package.json");
  fs::write(&package, r#"{"name":"remote"}"#).unwrap();
  let error = compile(&entry, Realm::Main, None, Rc::default(), true, None)
    .unwrap_err()
    .to_string();
  assert!(error.contains("httpImport"), "{error}");
  let dynamic = dir.path().join("dynamic.js");
  fs::write(&dynamic, "import(globalThis.name)").unwrap();
  let error = compile(&dynamic, Realm::Main, None, Rc::default(), true, None)
    .unwrap_err()
    .to_string();
  assert!(error.contains("jsExecute or httpImport"), "{error}");
  fs::write(&package, r#"{"name":"remote","features":["httpImport"]}"#).unwrap();
  fs::write(&dynamic, "import('data:text/javascript,export default 1')").unwrap();
  let error = compile(&dynamic, Realm::Main, None, Rc::default(), true, None)
    .unwrap_err()
    .to_string();
  assert!(error.contains("needs the jsExecute feature"), "{error}");
  for production in [false, true] {
    let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
    if production {
      let css = linked_css(&files["index.html"]);
      assert!(
        css.contains(".b{color:red}") && css.contains(&format!("\"{origin}/img/a.png\"")),
        "{css}"
      );
    }
    let engine = omapp_runtime::host::context::JsContext::new(
      omapp_runtime::engine::LightJs::load().unwrap(),
      Rc::default(),
      omapp_runtime::engine::Role::Main,
    )
    .unwrap();
    engine.load_bundle(&files, "app.js").unwrap();
    assert_eq!(
      engine.eval("result", "test").unwrap(),
      format!("42 {origin}/lib/a.js")
    );
  }
  drop(TcpStream::connect(address).unwrap());
  server.join().unwrap();
}

#[test]
fn require_of_a_folder_uses_main() {
  let dir = tempfile::tempdir().unwrap();
  let package = dir.path().join("node_modules/pkg");
  fs::create_dir_all(package.join("lib")).unwrap();
  fs::write(package.join("package.json"), r#"{"main":"./index.js"}"#).unwrap();
  fs::write(
    package.join("index.js"),
    "module.exports = require('./lib');",
  )
  .unwrap();
  fs::write(
    package.join("lib/package.json"),
    r#"{"main":"./cjs.js","module":"./esm.js"}"#,
  )
  .unwrap();
  fs::write(package.join("lib/cjs.js"), "module.exports = 'CJS_MARKER';").unwrap();
  fs::write(package.join("lib/esm.js"), "export default 'ESM_MARKER';").unwrap();
  let entry = dir.path().join("app.ts");
  fs::write(&entry, "import value from 'pkg'; globalThis.value = value;").unwrap();
  let files = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap();
  assert!(files["app.js"].contains("CJS_MARKER"));
  assert!(!files["app.js"].contains("ESM_MARKER"));
}

#[test]
fn node_env_matches_nested_exports_in_loaders_and_pages() {
  let dir = tempfile::tempdir().unwrap();
  fs::create_dir_all(dir.path().join("node_modules/pkg")).unwrap();
  for (name, source) in [
    ("package.json", r#"{"loaders":{".txt":"./loader.js"}}"#),
    (
      "node_modules/pkg/package.json",
      r#"{"exports":{".":{
        "browser":{"development":{"default":"./web-dev.js"},"default":"./web.js"},
        "node":{"development":"./dev.js","production":"./prod.js"}
      }}}"#,
    ),
    ("node_modules/pkg/dev.js", "export default 'development'"),
    ("node_modules/pkg/prod.js", "export default 'production'"),
    (
      "node_modules/pkg/web-dev.js",
      "export default 'web-development'",
    ),
    ("node_modules/pkg/web.js", "export default 'web-production'"),
    (
      "loader.js",
      r#"
        import mode from 'pkg';
        import { env } from 'node:process';
        export default { load({ isDev }) {
          if (isDev !== (mode === 'development')) throw Error('Unexpected loader isDev flag: ' + isDev);
          const values = [mode, env.NODE_ENV, process.env.NODE_ENV, import.meta.env.MODE];
          return { type: 'js', code: 'export default ' + JSON.stringify(values) };
        }};
      "#,
    ),
    ("data.txt", ""),
    (
      "page.js",
      r#"
        import mode from 'pkg';
        import loader from './data.txt';
        globalThis.result = [...loader, process.env.NODE_ENV, mode].join();
      "#,
    ),
  ] {
    fs::write(dir.path().join(name), source).unwrap();
  }
  let cache = Rc::new(Cache::default());
  for (production, expected) in [(false, "development"), (true, "production")] {
    let files = compile(
      &dir.path().join("page.js"),
      Realm::Renderer,
      None,
      Rc::default(),
      production,
      Some(cache.clone()),
    )
    .unwrap();
    let engine = JsContext::new(LightJs::load().unwrap(), Rc::default(), Role::Main).unwrap();
    engine.load_bundle(&files, "app.js").unwrap();
    assert_eq!(
      engine.eval("result", "test").unwrap(),
      format!("{},web-{expected}", [expected; 5].join(","))
    );
  }
}

#[test]
fn export_conditions_follow_the_build_mode_and_module() {
  let dir = tempfile::tempdir().unwrap();
  let package = dir.path().join("node_modules/esm-env");
  fs::create_dir_all(&package).unwrap();
  fs::write(
    package.join("package.json"),
    r#"{"exports":{"./development":{"types":"./a.d.ts","development":"./true.js","production":"./false.js","default":"./fallback.js"},"./module":{"module":"./esm.js","require":"./other.js","default":"./other.js"}}}"#,
  )
  .unwrap();
  for (name, source) in [
    ("true.js", "export default true"),
    ("false.js", "export default false"),
    ("fallback.js", "export default 'fallback'"),
    ("esm.js", "export default 'module'"),
    ("other.js", "export default 'default'"),
  ] {
    fs::write(package.join(name), source).unwrap();
  }
  let entry = dir.path().join("app.js");
  fs::write(
    &entry,
    "import dev from 'esm-env/development';import kind from 'esm-env/module';import {createRequire} from 'node:module';const require=createRequire(import.meta.url);globalThis.result=dev+':'+kind+':'+(require('esm-env/module')===kind)",
  )
  .unwrap();
  for (production, expected) in [(false, "true:module:true"), (true, "false:module:true")] {
    let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
    let engine = omapp_runtime::host::context::JsContext::new(
      omapp_runtime::engine::LightJs::load().unwrap(),
      Rc::default(),
      omapp_runtime::engine::Role::Main,
    )
    .unwrap();
    engine.load_bundle(&files, "app.js").unwrap();
    assert_eq!(engine.eval("result", "test").unwrap(), expected);
  }
}

#[test]
fn browser_field_maps_files_and_modules_in_page_code() {
  let dir = tempfile::tempdir().unwrap();
  let package = dir.path().join("node_modules/both");
  fs::create_dir_all(package.join("lib")).unwrap();
  for (name, source) in [
    (
      "package.json",
      r#"{"main":"./lib/node.js","browser":{"./lib/node.js":"./lib/web.js","./lib/extra":false,"fs":false,"other":"./lib/shim.js","alias":"aliased"}}"#,
    ),
    // A package.json with no name in a folder of the package keeps the map of the package.
    ("lib/package.json", r#"{"type":"commonjs"}"#),
    ("lib/node.js", "module.exports = 'node';"),
    (
      "lib/web.js",
      "const fs = require('fs'); const extra = require('./extra'); module.exports = ['web', typeof fs, Object.keys(extra).length, require('other'), require('alias')].join(':');",
    ),
    ("lib/extra.js", "module.exports = {extra: 1};"),
    ("lib/shim.js", "module.exports = 'shim';"),
  ] {
    fs::write(package.join(name), source).unwrap();
  }
  let aliased = dir.path().join("node_modules/aliased");
  fs::create_dir_all(&aliased).unwrap();
  fs::write(aliased.join("package.json"), "{}").unwrap();
  fs::write(aliased.join("index.js"), "module.exports = 'aliased';").unwrap();
  let entry = dir.path().join("page.js");
  fs::write(&entry, "import both from 'both'; globalThis.result = both;").unwrap();
  for (realm, expected) in [
    (Realm::Renderer, "web:object:0:shim:aliased"),
    (Realm::Main, "node"),
  ] {
    for production in [false, true] {
      let files = compile(&entry, realm, None, Rc::default(), production, None).unwrap();
      let engine = omapp_runtime::host::context::JsContext::new(
        omapp_runtime::engine::LightJs::load().unwrap(),
        Rc::default(),
        omapp_runtime::engine::Role::Main,
      )
      .unwrap();
      engine.load_bundle(&files, "test").unwrap();
      assert_eq!(engine.eval("result", "test").unwrap(), expected);
    }
  }
}

#[test]
fn tsconfig_extends_packages_and_arrays_and_sets_jsx_and_classes() {
  let dir = tempfile::tempdir().unwrap();
  for (path, source) in [
    (
      "node_modules/@cfg/base/tsconfig.json",
      r#"{"compilerOptions":{"experimentalDecorators":true,"target":"ES2020","jsx":"react-jsx"}}"#,
    ),
    (
      "local.json",
      r#"{"compilerOptions":{"jsx":"react","jsxFactory":"h","jsxFragmentFactory":"Frag"}}"#,
    ),
    (
      "tsconfig.json",
      r#"{"extends":["@missing/cfg","@cfg/base/tsconfig.json","./local"]}"#,
    ),
    (
      "other/tsconfig.json",
      r#"{"compilerOptions":{"jsxImportSource":"mini"}}"#,
    ),
    ("other/view.tsx", "export const view = <i>v</i>;"),
    (
      "node_modules/mini/package.json",
      r#"{"exports":{"./jsx-runtime":"./runtime.js","./jsx-dev-runtime":"./runtime.js"}}"#,
    ),
    (
      "node_modules/mini/runtime.js",
      "export const Fragment = 'f'; export const jsx = (type) => 'mini ' + type; export const jsxs = jsx, jsxDEV = jsx;",
    ),
    (
      "app.tsx",
      "import {view} from './other/view'; const Frag = 'frag'; function h(type: string, props: unknown, ...children: string[]) { return type + '(' + children.join() + ')'; } function mark(...args: unknown[]) { (args[0] as any).count = args.length; } @mark class A {} class B { x: number; } globalThis.result = [<b>x</b>, <>y</>, (A as any).count, 'x' in new B(), view].join(':');",
    ),
  ] {
    fs::create_dir_all(dir.path().join(path).parent().unwrap()).unwrap();
    fs::write(dir.path().join(path), source).unwrap();
  }
  let entry = dir.path().join("app.tsx");
  let cache = Rc::new(Cache::default());
  let run = |production: bool| {
    let files = compile(
      &entry,
      Realm::Main,
      None,
      Rc::default(),
      production,
      (!production).then(|| cache.clone()),
    )
    .unwrap();
    let engine = omapp_runtime::host::context::JsContext::new(
      omapp_runtime::engine::LightJs::load().unwrap(),
      Rc::default(),
      omapp_runtime::engine::Role::Main,
    )
    .unwrap();
    engine.load_bundle(&files, "app.js").unwrap();
    engine.eval("result", "test").unwrap()
  };
  for production in [false, true] {
    assert_eq!(run(production), "b(x):frag(y):1:false:mini i");
  }
  fs::write(
    dir.path().join("local.json"),
    r#"{"compilerOptions":{"jsx":"react","jsxFactory":"h","jsxFragmentFactory":"Frag","useDefineForClassFields":true}}"#,
  )
  .unwrap();
  assert_eq!(run(false), "b(x):frag(y):1:true:mini i");
}

#[test]
fn dev_source_maps_cover_classic_scripts_and_inline_html() {
  use base64::{Engine, engine::general_purpose::STANDARD};
  let dir = tempfile::tempdir().unwrap();
  let html = "<!-- <script>same()</script> -->\r\n😀<script>same()</script>\r\n<script type=module>\n  new Worker(new URL('./worker.js', import.meta.url))\n</script>\n<script src='old.js'></script><script src='mapped.js'></script>";
  let old = "let text = '😀'; same()\r\nsame()";
  let lib = "type N = number;\nfunction helper(): N { return 42 }";
  let mapped = "same()\n//# sourceMappingURL=data:application/json;base64,e30=";
  for (name, source) in [
    (
      "main.ts",
      "console.log(import.meta.resolve('./index.html'))",
    ),
    ("index.html", html),
    ("old.js", old),
    ("mapped.js", mapped),
    ("worker.js", "importScripts('./lib.ts')"),
    ("lib.ts", lib),
  ] {
    fs::write(dir.path().join(name), source).unwrap();
  }
  let entry = dir.path().join("main.ts");
  let marker = "\n//# sourceMappingURL=data:application/json;charset=utf-8;base64,";
  for production in [false, true] {
    let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
    assert!(files.values().any(|text| text == mapped));
    let scripts: Vec<_> = files
      .values()
      .filter_map(|text| text.rsplit_once(marker))
      .collect();
    if production {
      assert!(scripts.is_empty());
      continue;
    }
    assert_eq!(scripts.len(), 3);
    for (code, data) in scripts {
      let json = String::from_utf8(STANDARD.decode(data).unwrap()).unwrap();
      let map = oxc_sourcemap::SourceMap::from_json_string(&json).unwrap();
      if code == old {
        assert!(map.get_source(0).unwrap().ends_with("old.js"));
        assert_eq!(map.get_source_content(0), Some(old));
        let col = "let text = '😀'; ".encode_utf16().count() as u32;
        let token = map
          .lookup_token(&map.generate_lookup_table(), 0, col)
          .unwrap();
        assert_eq!((token.get_src_line(), token.get_src_col()), (0, col));
        assert!(map.get_tokens().any(|t| t.get_src_line() == 1));
      } else if code == "same()" {
        assert!(map.get_source(0).unwrap().ends_with("index.html"));
        let token = map.get_token(0).unwrap();
        assert_eq!((token.get_src_line(), token.get_src_col()), (1, 10));
      } else {
        assert!(map.get_source(0).unwrap().ends_with("lib.ts"));
        assert_eq!(map.get_source_content(0), Some(lib));
        let token = map.get_token(0).unwrap();
        assert_eq!((token.get_dst_line(), token.get_src_line()), (0, 1));
      }
    }
    let module = files
      .values()
      .flat_map(|code| code.lines())
      .find_map(|line| {
        let json = line.strip_prefix("$omappDefine(")?.strip_suffix(");")?;
        let module: Value = serde_json::from_str(json).ok()?;
        module["url"]
          .as_str()?
          .ends_with("index.html")
          .then_some(module)
      })
      .unwrap();
    let json = module["map"].to_string();
    let map = oxc_sourcemap::SourceMap::from_json_string(&json).unwrap();
    let token = map.get_token(0).unwrap();
    assert_eq!((token.get_src_line(), token.get_src_col()), (3, 2));
    assert_eq!(token.get_dst_line(), 1);
  }
}

#[test]
fn production_source_maps_point_to_source_lines() {
  let dir = tempfile::tempdir().unwrap();
  for (name, source) in [
    (
      "lib.ts",
      "type T = string;\nexport function fail(n: number): T {\n  // comment\n  throw new Error('flat ' + n);\n}\n",
    ),
    (
      "late.ts",
      "await 0;\n\nexport function late(): never {\n  throw new Error('late');\n}\n",
    ),
    (
      "app.ts",
      "import { fail } from './lib';\nimport { late } from './late';\nconst stack = (f: () => void) => { try { f(); } catch (error) { return (error as Error).stack; } };\nglobalThis.stacks = [stack(() => fail(1)), stack(late)];\n",
    ),
  ] {
    fs::write(dir.path().join(name), source).unwrap();
  }
  let entry = dir.path().join("app.ts");
  let files = compile_with_options(
    &entry,
    Realm::Main,
    None,
    Rc::default(),
    Options {
      production: true,
      maps: true,
      ..Default::default()
    },
  )
  .unwrap();
  assert!(
    !compile(&entry, Realm::Main, None, Rc::default(), true, None)
      .unwrap()
      .contains_key("app.js.map")
  );
  let engine = omapp_runtime::host::context::JsContext::new(
    omapp_runtime::engine::LightJs::load().unwrap(),
    Rc::default(),
    omapp_runtime::engine::Role::Main,
  )
  .unwrap();
  let mut app = files.clone();
  app.remove("app.js.map");
  engine.load_bundle(&app, "app.js").unwrap();
  let map = oxc_sourcemap::SourceMap::from_json_string(&files["app.js.map"]).unwrap();
  let table = map.generate_lookup_table();
  for (index, (source, line)) in [("lib.ts", 3), ("late.ts", 3)].into_iter().enumerate() {
    let stack = engine
      .eval(&format!("globalThis.stacks[{index}]"), "test")
      .unwrap();
    let place = stack.lines().nth(1).unwrap().trim_end_matches(')');
    let mut parts = place.rsplitn(3, ':');
    let column: u32 = parts.next().unwrap().parse().unwrap();
    let row: u32 = parts.next().unwrap().parse().unwrap();
    let token = map.lookup_token(&table, row - 1, column - 1).unwrap();
    assert!(
      map
        .get_source(token.get_source_id().unwrap())
        .unwrap()
        .ends_with(source)
        && token.get_src_line() == line,
      "{stack} {}:{}",
      token.get_src_line(),
      token.get_src_col()
    );
  }
}

#[test]
fn production_source_maps_keep_loader_sources_without_embedded_content() {
  let dir = tempfile::tempdir().unwrap();
  for (name, source) in [
    ("package.json", r#"{"loaders":{".txt":"./loader.js"}}"#),
    ("app.js", "import './input.txt'"),
    ("input.txt", "globalThis.loaded = 1"),
    (
      "loader.js",
      r#"export default {
        load({content}) {
          return {type: 'js', code: content, map: {version: 3, sources: [null, 'input.txt'], names: [], mappings: 'ACAA'}};
        }
      }"#,
    ),
  ] {
    fs::write(dir.path().join(name), source).unwrap();
  }
  let files = compile_with_options(
    &dir.path().join("app.js"),
    Realm::Main,
    None,
    Rc::default(),
    Options {
      production: true,
      maps: true,
      ..Default::default()
    },
  )
  .unwrap();
  let map = oxc_sourcemap::SourceMap::from_json_string(&files["app.js.map"]).unwrap();
  assert!(
    map
      .get_source_view_tokens()
      .any(|token| token.get_source() == Some("input.txt"))
  );
}

#[test]
fn production_source_maps_cover_pages_preloads_and_workers() {
  let dir = tempfile::tempdir().unwrap();
  for (name, source) in [
    ("package.json", r#"{"name":"maps","preload":"preload.ts"}"#),
    (
      "lib.ts",
      "type T = string;\nexport function fail(where: string): T {\n  throw new Error('boom ' + where);\n}\n",
    ),
    (
      "preload.ts",
      "import { ipcRenderer } from 'electron';\nimport { fail } from './lib';\ntry { fail('preload'); } catch {}\nexport const done = () => ipcRenderer.send('done');\n",
    ),
    (
      "page.ts",
      "import { done } from './preload';\nimport { fail } from './lib';\ntry { fail('page'); } catch {}\ndone();\n",
    ),
    (
      "w.ts",
      "import { parentPort } from 'node:worker_threads';\nparentPort!.postMessage(1);\n",
    ),
    (
      "index.html",
      "<script type=\"module\" src=\"./page.ts\"></script>",
    ),
    (
      "main.ts",
      "import { app, BrowserWindow } from 'omapp';\nimport { Worker } from 'node:worker_threads';\nnew Worker(new URL('./w.ts', import.meta.url));\napp.whenReady().then(() => new BrowserWindow().loadFile('index.html'));\n",
    ),
  ] {
    fs::write(dir.path().join(name), source).unwrap();
  }
  let files = compile_with_options(
    &dir.path().join("main.ts"),
    Realm::Main,
    None,
    Rc::default(),
    Options {
      production: true,
      maps: true,
      ..Default::default()
    },
  )
  .unwrap();
  let scripts: Vec<_> = files
    .keys()
    .filter(|name| name.starts_with("script-") && name.ends_with(".js"))
    .collect();
  assert!(scripts.len() >= 2, "{:?}", files.keys().collect::<Vec<_>>());
  for name in scripts {
    let map = oxc_sourcemap::SourceMap::from_json_string(&files[&format!("{name}.map")]).unwrap();
    assert!(
      map
        .get_sources()
        .flatten()
        .any(|source| source.ends_with(".ts")),
      "{name}"
    );
  }
}

#[test]
fn browser_field_holds_after_rebuilds_and_in_the_app_package() {
  let dir = tempfile::tempdir().unwrap();
  for (name, source) in [
    (
      "package.json",
      r#"{"browser":{"path":false,"./node.js":"./web.js"}}"#,
    ),
    ("node.js", "export default 'node';"),
    ("web.js", "export default 'web';"),
    (
      "node_modules/both/package.json",
      r#"{"main":"index.js","browser":{"fs":false,"lib/a.js":"./lib/b.js","./lib/c.js":"other","x":"y","y":"x"}}"#,
    ),
    (
      "node_modules/both/index.js",
      "const {readFileSync} = require('fs'); module.exports = [typeof readFileSync, require('./lib/a.js'), require('./lib/c.js')].join(':');",
    ),
    ("node_modules/both/lib/a.js", "module.exports = 'a';"),
    ("node_modules/both/lib/b.js", "module.exports = 'b';"),
    ("node_modules/both/lib/c.js", "module.exports = 'c';"),
    ("node_modules/other/package.json", "{}"),
    ("node_modules/other/index.js", "module.exports = 'other';"),
    (
      "page.js",
      "import both from 'both'; import {join} from 'path'; import where from './node.js'; globalThis.result = [both, typeof join, where].join(':');",
    ),
    ("cycle.js", "import 'both/x';"),
  ] {
    fs::create_dir_all(dir.path().join(name).parent().unwrap()).unwrap();
    fs::write(dir.path().join(name), source).unwrap();
  }
  let cache = Rc::new(Cache::default());
  for production in [false, false, true] {
    let files = compile(
      &dir.path().join("page.js"),
      Realm::Renderer,
      None,
      Rc::default(),
      production,
      (!production).then(|| cache.clone()),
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
      "undefined:b:other:undefined:web"
    );
  }
  fs::write(dir.path().join("cycle.js"), "import 'x';").unwrap();
  fs::write(
    dir.path().join("package.json"),
    r#"{"browser":{"x":"y","y":"x"}}"#,
  )
  .unwrap();
  assert!(
    compile(
      &dir.path().join("cycle.js"),
      Realm::Renderer,
      None,
      Rc::default(),
      false,
      None
    )
    .is_err()
  );
}

#[test]
fn broken_tsconfigs_only_warn() {
  for config in [
    "{ not json",
    r#"{"extends":"./missing.json","compilerOptions":{"jsx":"react"}}"#,
    r#"{"extends":"./tsconfig.json"}"#,
  ] {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("tsconfig.json"), config).unwrap();
    let entry = dir.path().join("app.ts");
    fs::write(
      &entry,
      "import { join } from 'node:path'; globalThis.result = typeof join;",
    )
    .unwrap();
    let files = compile(&entry, Realm::Main, None, Rc::default(), false, None)
      .unwrap_or_else(|error| panic!("{config}: {error:#}"));
    assert!(files.contains_key("app.js"));
  }
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("app.js");
  fs::write(
    &entry,
    "import helper from '@oxc-project/runtime/helpers/other';",
  )
  .unwrap();
  let error = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap_err();
  assert!(
    format!("{error:#}").contains("Cannot find the package @oxc-project/runtime"),
    "{error:#}"
  );
}

#[test]
fn folder_manifests_are_watched() {
  let dir = tempfile::tempdir().unwrap();
  let lib = dir.path().join("lib");
  fs::create_dir_all(&lib).unwrap();
  fs::write(lib.join("package.json"), r#"{"main":"./main.js"}"#).unwrap();
  fs::write(lib.join("main.js"), "export default 1").unwrap();
  let entry = dir.path().join("app.ts");
  fs::write(
    &entry,
    "import value from './lib'; globalThis.value = value;",
  )
  .unwrap();
  let files: Rc<RefCell<BTreeSet<PathBuf>>> = Rc::default();
  compile(&entry, Realm::Main, None, Rc::clone(&files), false, None).unwrap();
  assert!(
    files.borrow().contains(&lib.join("package.json")),
    "{:?}",
    files.borrow()
  );
}

fn write_files(dir: &Path, files: &[(&str, &str)]) {
  for (path, source) in files {
    fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
    fs::write(dir.join(path), source).unwrap();
  }
}

fn run_main(files: &BBTreeMap<String, String>, expression: &str) -> String {
  let engine = omapp_runtime::host::context::JsContext::new(
    omapp_runtime::engine::LightJs::load().unwrap(),
    Rc::default(),
    omapp_runtime::engine::Role::Main,
  )
  .unwrap();
  engine.load_bundle(files, "app.js").unwrap();
  engine.eval(expression, "test").unwrap()
}

#[test]
fn es_modules_in_packages_can_require() {
  let dir = tempfile::tempdir().unwrap();
  write_files(
    dir.path(),
    &[
      (
        "node_modules/mixed/package.json",
        r#"{"type":"module","main":"index.js"}"#,
      ),
      (
        "node_modules/mixed/index.js",
        "export const a = require('./dep.cjs').x; export function lazy() { if (globalThis.never) require('missing'); return require('./dep.cjs').x * 5; }",
      ),
      ("node_modules/mixed/dep.cjs", "exports.x = 7;"),
      (
        "app.js",
        "import {a, lazy} from 'mixed'; globalThis.result = a + lazy();",
      ),
    ],
  );
  for production in [false, true] {
    let files = compile(
      &dir.path().join("app.js"),
      Realm::Main,
      None,
      Rc::default(),
      production,
      None,
    )
    .unwrap();
    assert_eq!(run_main(&files, "result"), "42");
  }
}

#[test]
fn json_top_level_keys_are_named_exports() {
  let dir = tempfile::tempdir().unwrap();
  write_files(
    dir.path(),
    &[
      (
        "info.json",
        r#"{"version":"1.2.3","name":"app","class":1,"my-key":2}"#,
      ),
      ("node_modules/cj/package.json", r#"{"main":"index.js"}"#),
      (
        "node_modules/cj/index.js",
        "module.exports = require('../../info.json').name;",
      ),
      (
        "app.js",
        "import info, {version, class as kind} from './info.json'; import name from 'cj'; globalThis.result = [version, info['my-key'], kind, name].join(':');",
      ),
    ],
  );
  for production in [false, true] {
    let files = compile(
      &dir.path().join("app.js"),
      Realm::Main,
      None,
      Rc::default(),
      production,
      None,
    )
    .unwrap();
    assert_eq!(run_main(&files, "result"), "1.2.3:2:1:app");
  }
}

#[test]
fn css_imports_without_a_dot_are_relative_first() {
  let dir = tempfile::tempdir().unwrap();
  write_files(
    dir.path(),
    &[
      ("theme.css", ".local{color:blue}"),
      ("node_modules/kit/package.json", r#"{"style":"kit.css"}"#),
      ("node_modules/kit/kit.css", ".kit{color:red}"),
      ("style.css", "@import \"theme.css\"; @import 'kit';"),
      ("index.html", "<link rel='stylesheet' href='style.css'>"),
      (
        "app.js",
        "console.log(import.meta.resolve('./index.html'));",
      ),
    ],
  );
  let files = compile(
    &dir.path().join("app.js"),
    Realm::Main,
    None,
    Rc::default(),
    false,
    None,
  )
  .unwrap();
  assert!(files["index.html"].contains(".local{color:blue}"));
  assert!(files["index.html"].contains(".kit{color:red}"));
}

#[test]
fn tsconfig_base_url_and_references() {
  for (config, extra) in [
    (r#"{"compilerOptions":{"baseUrl":"src"}}"#, ""),
    (
      r#"{"files":[],"references":[{"path":"./tsconfig.node.json"},{"path":"./tsconfig.app.json"}]}"#,
      r#"{"compilerOptions":{"paths":{"lib/*":["./src/lib/*"]}}}"#,
    ),
  ] {
    let dir = tempfile::tempdir().unwrap();
    write_files(
      dir.path(),
      &[
        ("tsconfig.json", config),
        (
          "tsconfig.node.json",
          r#"{"compilerOptions":{"strict":true}}"#,
        ),
        ("tsconfig.app.json", extra),
        ("src/lib/a.ts", "export const a = 'a';"),
        ("app.ts", "import {a} from 'lib/a'; globalThis.result = a;"),
      ],
    );
    let files = compile(
      &dir.path().join("app.ts"),
      Realm::Main,
      None,
      Rc::default(),
      false,
      None,
    )
    .unwrap_or_else(|error| panic!("{config}: {error:#}"));
    assert_eq!(run_main(&files, "result"), "a");
  }
}

#[test]
fn node_builtins_in_page_packages_are_empty() {
  let dir = tempfile::tempdir().unwrap();
  write_files(
    dir.path(),
    &[
      (
        "node_modules/uni/package.json",
        r#"{"type":"module","main":"index.js"}"#,
      ),
      (
        "node_modules/uni/index.js",
        "import fs from 'fs'; export const read = async () => { try { return (await import('node:fs')).readFileSync; } catch { return null; } }; export const kind = typeof fs.readFileSync;",
      ),
      (
        "app.js",
        "import {kind, read} from 'uni'; console.log(kind, read);",
      ),
    ],
  );
  compile(
    &dir.path().join("app.js"),
    Realm::Renderer,
    None,
    Rc::default(),
    false,
    None,
  )
  .unwrap();
  fs::write(dir.path().join("app.js"), "import fs from 'fs';").unwrap();
  let error = compile(
    &dir.path().join("app.js"),
    Realm::Renderer,
    None,
    Rc::default(),
    false,
    None,
  )
  .unwrap_err();
  assert!(format!("{error:#}").contains("unavailable in page scripts"));
}

#[test]
fn import_meta_resolve_takes_packages_and_expressions() {
  let dir = tempfile::tempdir().unwrap();
  write_files(
    dir.path(),
    &[
      ("node_modules/pkg/package.json", r#"{"type":"module"}"#),
      ("node_modules/pkg/worker.js", "postMessage(1);"),
      (
        "node_modules/pkg/index.js",
        "export const other = () => import.meta.resolve('missing-package');",
      ),
      (
        "app.js",
        "import {other} from 'pkg'; const name = './x.js'; globalThis.result = [import.meta.resolve('fs'), import.meta.resolve('pkg/worker.js').startsWith('app:///script-')]; for (const run of [other, () => import.meta.resolve(name)]) try { run(); } catch (error) { result.push(error.code); }",
      ),
    ],
  );
  let files = compile(
    &dir.path().join("app.js"),
    Realm::Main,
    None,
    Rc::default(),
    false,
    None,
  )
  .unwrap();
  assert_eq!(
    run_main(&files, "result.join()"),
    "node:fs,true,ERR_MODULE_NOT_FOUND,ERR_MODULE_NOT_FOUND"
  );
}

#[test]
fn resolve_errors_name_the_importer_line_and_tried_paths() {
  let dir = tempfile::tempdir().unwrap();
  write_files(
    dir.path(),
    &[
      (
        "node_modules/kit/package.json",
        r#"{"exports":{".":"./index.js"}}"#,
      ),
      ("node_modules/kit/index.js", "export default 1;"),
      ("a.js", "\n  import x from './nope.js';"),
      ("b.js", "import x from 'missing-package';"),
      ("c.js", "const x = await import('kit/sub');"),
    ],
  );
  for (file, messages) in [
    (
      "a.js",
      &[
        "\"./nope.js\" imported in",
        "a.js:2:17",
        "tried the extensions .ts",
      ][..],
    ),
    (
      "b.js",
      &["b.js:1:15", "Cannot find the package missing-package"],
    ),
    (
      "c.js",
      &["c.js:1:17", "Cannot resolve ./sub in", "package.json"],
    ),
  ] {
    let error = compile(
      &dir.path().join(file),
      Realm::Main,
      None,
      Rc::default(),
      false,
      None,
    )
    .unwrap_err();
    let text = format!("{error:#}");
    for message in messages {
      assert!(text.contains(message), "{text}");
    }
  }
}

#[test]
fn standard_decorators_fail_and_legacy_ones_emit_metadata() {
  let dir = tempfile::tempdir().unwrap();
  write_files(
    dir.path(),
    &[(
      "app.ts",
      "function mark(value: unknown) { return value; }\n@mark class A {}",
    )],
  );
  let entry = dir.path().join("app.ts");
  let error = compile(&entry, Realm::Main, None, Rc::default(), false, None).unwrap_err();
  let text = format!("{error:#}");
  assert!(
    text.contains("Standard decorators are not supported, at") && text.contains("app.ts:2:1"),
    "{text}"
  );
  write_files(
    dir.path(),
    &[
      (
        "tsconfig.json",
        r#"{"compilerOptions":{"experimentalDecorators":true,"emitDecoratorMetadata":true}}"#,
      ),
      (
        "app.ts",
        "const seen: unknown[] = []; (Reflect as any).metadata = (key: string, value: unknown) => () => { if (Array.isArray(value)) seen.push(key + '=' + value.map((type: any) => type.name).join()); }; function mark(target: object, key: string) {} class A { @mark method(name: string, count: number) {} } globalThis.result = seen.join(';');",
      ),
    ],
  );
  for production in [false, true] {
    let files = compile(&entry, Realm::Main, None, Rc::default(), production, None).unwrap();
    assert!(run_main(&files, "result").contains("design:paramtypes=String,Number"));
  }
}

#[test]
fn small_gaps_assets_html_rewrites_letter_case_and_interop() {
  let dir = tempfile::tempdir().unwrap();
  write_files(
    dir.path(),
    &[
      ("doc.pdf", "pdf"),
      ("notes.txt", "txt"),
      ("table.csv", "csv"),
      ("font.eot", "eot"),
      ("icon.svg", "<svg></svg>"),
      ("frame.html", "<p>frame</p>"),
      (
        "index.html",
        "<link rel='icon' href='icon.svg'><object data='doc.pdf'></object><svg><use href='icon.svg#a'></use></svg><iframe src='frame.html#top'></iframe>",
      ),
      (
        "app.js",
        "import pdf from './doc.pdf'; import txt from './notes.txt'; import csv from './table.csv'; import eot from './font.eot'; globalThis.result = [pdf, txt, csv, eot].every(url => url.startsWith('app:///assets/')); console.log(import.meta.resolve('./index.html'));",
      ),
    ],
  );
  let files = compile(
    &dir.path().join("app.js"),
    Realm::Main,
    None,
    Rc::default(),
    false,
    None,
  )
  .unwrap();
  assert_eq!(run_main(&files, "result"), "true");
  let page = &files["index.html"];
  for expected in [
    "rel=\"icon\" href=\"app:///assets/",
    "data=\"app:///assets/",
    ".svg#a\"",
    "src=\"app:///frame.html#top\"",
  ] {
    assert!(page.contains(expected), "{expected} in {page}");
  }
  assert!(files.contains_key("frame.html"));

  write_files(
    dir.path(),
    &[
      ("Lib.js", "export default 1;"),
      ("app.js", "import lib from './lib.js';"),
    ],
  );
  let result = compile(
    &dir.path().join("app.js"),
    Realm::Main,
    None,
    Rc::default(),
    false,
    None,
  );
  if dir.path().join("lib.js").is_file() {
    let error = format!("{:#}", result.unwrap_err());
    assert!(error.contains("with another letter case"), "{error}");
  }

  write_files(
    dir.path(),
    &[
      ("node_modules/es/package.json", "{}"),
      (
        "node_modules/es/index.js",
        "Object.defineProperty(exports, '__esModule', {value: true}); exports.default = 'default'; exports.named = 'named';",
      ),
      (
        "app.js",
        "import value, {named} from 'es'; globalThis.result = (typeof value === 'string' ? value : 'exports') + ':' + named;",
      ),
    ],
  );
  for (realm, role, expected) in [
    (
      Realm::Main,
      omapp_runtime::engine::Role::Main,
      "exports:named",
    ),
    (
      Realm::Renderer,
      omapp_runtime::engine::Role::Renderer(1),
      "default:named",
    ),
  ] {
    for production in [false, true] {
      let files = compile(
        &dir.path().join("app.js"),
        realm,
        None,
        Rc::default(),
        production,
        None,
      )
      .unwrap();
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
      assert_eq!(engine.eval("result", "test").unwrap(), expected);
    }
  }
}

#[cfg(unix)]
#[test]
fn addons_with_libraries_in_their_folder_or_other_packages_load_in_packaged_apps() {
  // The library is beside the addon, or in another package, like the libvips of sharp.
  for (folder, rpath) in [
    ("dep-addon/build", ""),
    ("dep-lib/lib", "/../../dep-lib/lib"),
  ] {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("source");
    let build = input.join("node_modules/dep-addon/build");
    let libraries = input.join("node_modules").join(folder);
    fs::create_dir_all(&build).unwrap();
    fs::create_dir_all(&libraries).unwrap();
    fs::write(
      input.join("package.json"),
      r#"{"name":"dep_app","productName":"Dep App"}"#,
    )
    .unwrap();
    fs::write(
      input.join("node_modules/dep-addon/package.json"),
      r#"{"name":"dep-addon","main":"build/addon.node"}"#,
    )
    .unwrap();
    fs::write(
      dir.path().join("dep.c"),
      "int omapp_dep_value(void){return 41;}",
    )
    .unwrap();
    fs::write(dir.path().join("addon.c"), "typedef void*napi_env;typedef void*napi_value;extern int napi_create_int32(napi_env,int,napi_value*);extern int napi_set_named_property(napi_env,napi_value,const char*,napi_value);int omapp_dep_value(void);napi_value napi_register_module_v1(napi_env env,napi_value exports){napi_value v;napi_create_int32(env,omapp_dep_value()+1,&v);napi_set_named_property(env,exports,\"value\",v);return exports;}").unwrap();
    let (name, library, addon): (&str, &[&str], &[String]) = if cfg!(target_os = "macos") {
      (
        "libomappdep.dylib",
        &["-dynamiclib", "-install_name", "@rpath/libomappdep.dylib"],
        &[
          "-dynamiclib".into(),
          "-undefined".into(),
          "dynamic_lookup".into(),
          format!("-Wl,-rpath,@loader_path{rpath}"),
        ],
      )
    } else {
      (
        "libomappdep.so",
        &["-shared", "-fPIC", "-Wl,-soname,libomappdep.so"],
        &[
          "-shared".into(),
          "-fPIC".into(),
          format!("-Wl,-rpath,$ORIGIN{rpath}"),
        ],
      )
    };
    let lib = libraries.join(name);
    let library: Vec<String> = library.iter().map(|arg| arg.to_string()).collect();
    for (args, output, source) in [
      (&library[..], &lib, "dep.c"),
      (addon, &build.join("addon.node"), "addon.c"),
    ] {
      let mut command = std::process::Command::new("cc");
      command
        .args(args)
        .arg("-o")
        .arg(output)
        .arg(dir.path().join(source));
      if source == "addon.c" {
        command.arg(&lib);
      }
      let result = command.output().unwrap();
      assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
      );
    }
    let entry = input.join("app.js");
    fs::write(
      &entry,
      "import addon from 'dep-addon'; if(addon.value!==42)throw Error('value '+addon.value);",
    )
    .unwrap();
    let files = compile(&entry, Realm::Main, None, Rc::default(), true, None).unwrap();
    let output = dir.path().join("dist");
    crate::packaging::package_app(
      &output,
      &files,
      &entry,
      &input,
      crate::build_target::BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH).unwrap(),
      None,
    )
    .unwrap();
    let moved = dir.path().join("relocated");
    fs::rename(output, &moved).unwrap();
    fs::rename(&input, dir.path().join("hidden-source")).unwrap();
    let assets = if cfg!(target_os = "macos") {
      moved.join("Dep App.app/Contents/Resources")
    } else {
      moved.clone()
    };
    for file in [
      format!("{folder}/{name}"),
      "dep-addon/build/addon.node".into(),
    ] {
      assert!(assets.join("node_modules").join(&file).is_file(), "{file}");
    }
    let bundle = omapp_runtime::bundle::read(&moved).unwrap();
    assert_eq!(
      omapp_runtime::desktop::Desktop::load_bundle(bundle, false)
        .unwrap()
        .check()
        .unwrap(),
      0
    );
  }
}

#[test]
fn a_package_imports_itself_by_its_name_with_its_own_tsconfig() {
  let dir = tempfile::tempdir().unwrap();
  for (path, source) in [
    (
      "package.json",
      r#"{"name":"myapp","exports":{"./util":"./util.ts"}}"#,
    ),
    (
      "tsconfig.json",
      r#"{"compilerOptions":{"experimentalDecorators":true}}"#,
    ),
    (
      "util.ts",
      "const mark = (target: any) => { target.marked = true; }; @mark class A {} export const util = A.marked && 'self';",
    ),
    // Like Node, the package itself goes before node_modules.
    (
      "node_modules/myapp/package.json",
      r#"{"name":"myapp","exports":{"./util":"./util.js"}}"#,
    ),
    (
      "node_modules/myapp/util.js",
      "export const util = 'node_modules';",
    ),
    (
      "app.ts",
      "import { util } from 'myapp/util'; const mark = (target: any) => { target.marked = true; }; @mark class B {} globalThis.result = util + ':' + (B as any).marked;",
    ),
  ] {
    fs::create_dir_all(dir.path().join(path).parent().unwrap()).unwrap();
    fs::write(dir.path().join(path), source).unwrap();
  }
  let files = compile(
    &dir.path().join("app.ts"),
    Realm::Main,
    None,
    Rc::default(),
    false,
    None,
  )
  .unwrap();
  let engine = omapp_runtime::host::context::JsContext::new(
    omapp_runtime::engine::LightJs::load().unwrap(),
    Rc::default(),
    omapp_runtime::engine::Role::Main,
  )
  .unwrap();
  engine.load_bundle(&files, "app.js").unwrap();
  assert_eq!(engine.eval("result", "test").unwrap(), "self:true");
}

#[test]
fn folders_and_packages_can_have_a_json_index() {
  let dir = tempfile::tempdir().unwrap();
  write_files(
    dir.path(),
    &[
      (
        "node_modules/licenses/package.json",
        r#"{"files":["index.json"]}"#,
      ),
      ("node_modules/licenses/index.json", r#"["MIT"]"#),
      ("node_modules/both/package.json", "{}"),
      ("node_modules/both/index.js", "module.exports = 'js';"),
      ("node_modules/both/index.json", "0"),
      ("node_modules/user/package.json", "{}"),
      (
        "node_modules/user/index.js",
        "module.exports = require('licenses')[0];",
      ),
      ("data/index.json", r#"{"n":7}"#),
      (
        "app.js",
        "import first from 'user'; import {n} from './data'; import both from 'both'; globalThis.result = [first, n, both].join(':');",
      ),
    ],
  );
  for production in [false, true] {
    let files = compile(
      &dir.path().join("app.js"),
      Realm::Main,
      None,
      Rc::default(),
      production,
      None,
    )
    .unwrap();
    assert_eq!(run_main(&files, "result"), "MIT:7:js");
  }
}

#[test]
fn code_can_use_the_names_scope_and_out() {
  let dir = tempfile::tempdir().unwrap();
  write_files(
    dir.path(),
    &[
      (
        "scoped.js",
        "const $scope = 1, $out = 2; export const sum = eval('$scope + $out');",
      ),
      (
        "app.js",
        "import {sum} from './scoped.js'; const $out = 2; const controller = ($scope) => $scope + $out; globalThis.result = [controller(40), sum].join(':');",
      ),
    ],
  );
  for production in [false, true] {
    let files = compile(
      &dir.path().join("app.js"),
      Realm::Main,
      None,
      Rc::default(),
      production,
      None,
    )
    .unwrap();
    assert_eq!(run_main(&files, "result"), "42:3");
  }
}

#[test]
fn star_exports_run_in_source_order() {
  let dir = tempfile::tempdir().unwrap();
  write_files(
    dir.path(),
    &[
      (
        "setup.js",
        "(globalThis.order ??= ['glob']).push('setup'); export const a = 1;",
      ),
      ("main.js", "(globalThis.order ??= ['glob']).push('main');"),
      (
        "app.js",
        "export * from './setup.js'; import './main.js'; globalThis.result = order.join(':');",
      ),
    ],
  );
  for production in [false, true] {
    let files = compile(
      &dir.path().join("app.js"),
      Realm::Main,
      None,
      Rc::default(),
      production,
      None,
    )
    .unwrap();
    assert_eq!(run_main(&files, "result"), "glob:setup:main");
  }
}

#[test]
fn browser_fields_replace_the_entry_of_a_package() {
  let dir = tempfile::tempdir().unwrap();
  write_files(
    dir.path(),
    &[
      (
        "node_modules/off/package.json",
        r#"{"main":"./index.js","browser":{"./index.js":false}}"#,
      ),
      ("node_modules/off/index.js", "module.exports = {node: 1};"),
      (
        "node_modules/swap/package.json",
        r#"{"main":"./index.js","browser":{"./index.js":"other"}}"#,
      ),
      ("node_modules/swap/index.js", "module.exports = 'node';"),
      ("node_modules/other/package.json", "{}"),
      ("node_modules/other/index.js", "module.exports = 'other';"),
      (
        "page.js",
        "import off from 'off'; import swap from 'swap'; globalThis.result = [Object.keys(off).length, swap].join(':');",
      ),
    ],
  );
  for production in [false, true] {
    let files = compile(
      &dir.path().join("page.js"),
      Realm::Renderer,
      None,
      Rc::default(),
      production,
      None,
    )
    .unwrap();
    assert_eq!(run_main(&files, "result"), "0:other");
  }
}

#[test]
fn es_modules_of_packages_can_guard_module_exports() {
  let dir = tempfile::tempdir().unwrap();
  write_files(
    dir.path(),
    &[
      (
        "node_modules/guarded/package.json",
        r#"{"type":"module","main":"index.js"}"#,
      ),
      (
        "node_modules/guarded/index.js",
        "export const a = 1; if (typeof module !== 'undefined' && module.exports) module.exports = {a};",
      ),
      (
        "app.js",
        "import {a} from 'guarded'; globalThis.result = String(a);",
      ),
    ],
  );
  for production in [false, true] {
    let files = compile(
      &dir.path().join("app.js"),
      Realm::Main,
      None,
      Rc::default(),
      production,
      None,
    )
    .unwrap();
    assert_eq!(run_main(&files, "result"), "1");
  }
}

#[test]
fn packages_prefer_javascript_files_over_their_sources() {
  let dir = tempfile::tempdir().unwrap();
  write_files(
    dir.path(),
    &[
      ("node_modules/both/package.json", r#"{"main":"index"}"#),
      (
        "node_modules/both/index.js",
        "module.exports = [require('./dep'), require('./lib'), require('./' + 'dep'.slice(0)), 'js'].join(':');",
      ),
      ("node_modules/both/index.ts", "throw new Error('source');"),
      ("node_modules/both/dep.js", "module.exports = 'js';"),
      ("node_modules/both/dep.ts", "module.exports = 'ts';"),
      ("node_modules/both/lib/index.js", "module.exports = 'js';"),
      ("node_modules/both/lib/index.ts", "module.exports = 'ts';"),
      ("own.js", "export default 'js';"),
      ("own.ts", "export default 'ts';"),
      (
        "app.js",
        "import both from 'both'; import own from './own'; globalThis.result = [both, own].join(':');",
      ),
    ],
  );
  for production in [false, true] {
    let files = compile(
      &dir.path().join("app.js"),
      Realm::Main,
      None,
      Rc::default(),
      production,
      None,
    )
    .unwrap();
    assert_eq!(run_main(&files, "result"), "js:js:js:js:ts");
  }
}

#[test]
fn json_files_can_start_with_a_byte_order_mark() {
  let dir = tempfile::tempdir().unwrap();
  write_files(
    dir.path(),
    &[
      (
        "tsconfig.json",
        "\u{feff}{\"compilerOptions\":{\"paths\":{\"@/*\":[\"./lib/*\"]}}}",
      ),
      ("package.json", "\u{feff}{\"name\":\"marked-app\"}"),
      ("lib/b.ts", "export default 4;"),
      ("a.json", "\u{feff}{\"a\":7}"),
      ("b.data", "\u{feff}{\"a\":9}"),
      (
        "node_modules/marked/package.json",
        "\u{feff}{\"main\":\"lib.js\"}",
      ),
      ("node_modules/marked/lib.js", "module.exports = 8;"),
      (
        "app.js",
        "import {a} from './a.json'; import marked from 'marked'; import data from './b.data' with {type: 'json'}; import b from '@/b'; globalThis.result = [a, marked, data.a, b].join(':');",
      ),
    ],
  );
  for production in [false, true] {
    let files = compile(
      &dir.path().join("app.js"),
      Realm::Main,
      None,
      Rc::default(),
      production,
      None,
    )
    .unwrap();
    assert_eq!(run_main(&files, "result"), "7:8:9:4");
  }
}

#[test]
fn css_files_can_start_with_a_byte_order_mark() {
  let dir = tempfile::tempdir().unwrap();
  write_files(
    dir.path(),
    &[
      ("app.css", "\u{feff}@import './a.css'; .b { x: y }"),
      ("a.css", "\u{feff}.a { x: y }"),
    ],
  );
  let text = css(
    &dir.path().join("app.css"),
    None,
    &mut Vec::new(),
    &Shared::default(),
  )
  .unwrap();
  assert!(!text.contains('\u{feff}'), "{text:?}");
}
