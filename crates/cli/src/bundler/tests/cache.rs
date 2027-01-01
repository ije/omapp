use super::*;

#[test]
fn watch_cache_reuses_modules_with_stable_ids() {
  let dir = tempfile::tempdir().unwrap();
  fs::write(
    dir.path().join("value.ts"),
    "export const value: number = 1;",
  )
  .unwrap();
  fs::write(
    dir.path().join("other.ts"),
    "export const OTHER_MARKER = 2;",
  )
  .unwrap();
  fs::write(dir.path().join("dep.js"), "export default 'js';").unwrap();
  let entry = dir.path().join("app.ts");
  fs::write(&entry, "import {value} from './value.ts'; import {OTHER_MARKER} from './other.ts'; import dep from './dep'; globalThis.result = [value, OTHER_MARKER, dep].join(':');").unwrap();
  let cache = Rc::new(Cache::default());
  let run = |files: &BBTreeMap<String, String>| {
    let engine = omapp_runtime::host::context::JsContext::new(
      omapp_runtime::engine::LightJs::load().unwrap(),
      Rc::default(),
      omapp_runtime::engine::Role::Main,
    )
    .unwrap();
    engine.load_bundle(files, "app.js").unwrap();
    engine.eval("result", "test").unwrap()
  };
  let line = |files: &BBTreeMap<String, String>| {
    files["app.js"]
      .lines()
      .find(|line| line.contains("OTHER_MARKER = 2"))
      .unwrap()
      .to_owned()
  };
  let first = compile(
    &entry,
    Realm::Main,
    None,
    Rc::default(),
    false,
    Some(cache.clone()),
  )
  .unwrap();
  assert_eq!(run(&first), "1:2:js");
  fs::write(
    dir.path().join("value.ts"),
    "export const value: number = 30;",
  )
  .unwrap();
  let watched = Rc::default();
  let second = compile(
    &entry,
    Realm::Main,
    None,
    Rc::clone(&watched),
    false,
    Some(cache.clone()),
  )
  .unwrap();
  assert_eq!(run(&second), "30:2:js");
  assert_eq!(line(&first), line(&second));
  assert!(
    watched
      .borrow()
      .contains(&dir.path().join("other.ts").canonicalize().unwrap())
  );
  fs::write(&entry, "import {OTHER_MARKER} from './other.ts'; import dep from './dep'; import {value} from './value.ts'; globalThis.result = [value, OTHER_MARKER, dep].join(':');").unwrap();
  fs::write(dir.path().join("dep.ts"), "export default 'ts';").unwrap();
  cache.resolutions.borrow_mut().clear();
  let third = compile(
    &entry,
    Realm::Main,
    None,
    Rc::default(),
    false,
    Some(cache.clone()),
  )
  .unwrap();
  assert_eq!(run(&third), "30:2:ts");
  assert_eq!(line(&first), line(&third));
}

#[test]
fn watch_cache_keeps_css_imports_and_assets() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("page.ts");
  fs::write(&entry, "import './a.css';").unwrap();
  fs::write(
    dir.path().join("a.css"),
    "@import './theme.css'; .a{background:url(./bg.png)}",
  )
  .unwrap();
  fs::write(dir.path().join("bg.png"), b"png").unwrap();
  let cache = Rc::new(Cache::default());
  for color in ["red", "blue"] {
    fs::write(dir.path().join("theme.css"), format!(".t{{color:{color}}}")).unwrap();
    let watched = Rc::new(RefCell::new(BTreeSet::new()));
    let files = compile(
      &entry,
      Realm::Renderer,
      None,
      watched.clone(),
      false,
      Some(cache.clone()),
    )
    .unwrap();
    assert!(files["app.js"].contains(color), "{color}");
    let root = dir.path().canonicalize().unwrap();
    for name in ["theme.css", "bg.png"] {
      assert!(
        watched.borrow().contains(&root.join(name)),
        "{name} {:?}",
        watched.borrow()
      );
    }
  }
}

#[test]
fn watch_cache_follows_package_env() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("app.ts");
  fs::write(&entry, "globalThis.x = import.meta.env.X;").unwrap();
  let cache = Rc::new(Cache::default());
  for value in ["first-env", "second-env"] {
    fs::write(
      dir.path().join("package.json"),
      json!({"env": {"X": value}}).to_string(),
    )
    .unwrap();
    cache.resolutions.borrow_mut().clear();
    let files = compile(
      &entry,
      Realm::Main,
      None,
      Rc::default(),
      false,
      Some(cache.clone()),
    )
    .unwrap();
    assert!(files["app.js"].contains(value), "{value}");
  }
}

#[test]
fn failed_builds_still_watch_package_json() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("app.ts");
  fs::write(&entry, "").unwrap();
  fs::write(dir.path().join("package.json"), "{").unwrap();
  let watched = Rc::new(RefCell::new(BTreeSet::new()));
  assert!(compile(&entry, Realm::Main, None, watched.clone(), false, None).is_err());
  let root = dir.path().canonicalize().unwrap();
  assert!(watched.borrow().contains(&root.join("package.json")));
  assert!(watched.borrow().contains(&entry));
}

#[test]
fn watch_cache_reparses_modules_whose_optional_dependency_is_gone() {
  let dir = tempfile::tempdir().unwrap();
  for (path, source) in [
    (
      "node_modules/wrap/index.js",
      "let value; try { value = require('opt'); } catch { value = 'none'; } module.exports = value;",
    ),
    ("node_modules/wrap/package.json", "{}"),
    ("node_modules/opt/package.json", "{}"),
    ("node_modules/opt/index.js", "module.exports = 'opt';"),
    (
      "app.js",
      "import value from 'wrap'; globalThis.result = value;",
    ),
  ] {
    fs::create_dir_all(dir.path().join(path).parent().unwrap()).unwrap();
    fs::write(dir.path().join(path), source).unwrap();
  }
  let entry = dir.path().join("app.js");
  let cache = Rc::new(Cache::default());
  let run = || {
    let files = compile(
      &entry,
      Realm::Main,
      None,
      Rc::default(),
      false,
      Some(cache.clone()),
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
  assert_eq!(run(), "opt");
  fs::remove_dir_all(dir.path().join("node_modules/opt")).unwrap();
  cache.resolutions.borrow_mut().clear();
  assert_eq!(run(), "none");
}

#[test]
fn watch_includes_the_tsconfig_chain_without_paths() {
  let dir = tempfile::tempdir().unwrap();
  for (path, source) in [
    (
      "tsconfig.base.json",
      r#"{"compilerOptions":{"strict":true}}"#,
    ),
    ("tsconfig.json", r#"{"extends":"./tsconfig.base"}"#),
    ("src/a.ts", "export const dep = 'A_MARKER';"),
    (
      "node_modules/dep/package.json",
      r#"{"type":"module","main":"index.js"}"#,
    ),
    ("node_modules/dep/index.js", "export const dep = 'dep';"),
    (
      "app.ts",
      "import { dep } from 'dep'; globalThis.result = dep;",
    ),
  ] {
    fs::create_dir_all(dir.path().join(path).parent().unwrap()).unwrap();
    fs::write(dir.path().join(path), source).unwrap();
  }
  let root = dir.path().canonicalize().unwrap();
  let entry = dir.path().join("app.ts");
  let cache = Rc::new(Cache::default());
  let build = || {
    let watched = Rc::<RefCell<BTreeSet<PathBuf>>>::default();
    let files = compile(
      &entry,
      Realm::Main,
      None,
      watched.clone(),
      false,
      Some(cache.clone()),
    )
    .unwrap();
    for name in ["tsconfig.json", "tsconfig.base.json"] {
      assert!(
        watched.borrow().contains(&root.join(name)),
        "{name} {:?}",
        watched.borrow()
      );
    }
    files
  };
  build();
  // Cached resolutions skip the tsconfig lookup.
  build();
  fs::write(
    dir.path().join("tsconfig.base.json"),
    r#"{"compilerOptions":{"paths":{"dep":["./src/a.ts"]}}}"#,
  )
  .unwrap();
  cache.resolutions.borrow_mut().clear();
  assert!(build()["app.js"].contains("A_MARKER"));
}

#[test]
fn disk_cache_reuses_modules_of_unchanged_files_in_a_new_process() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::create_dir(root.join("node_modules")).unwrap();
  fs::write(root.join("package.json"), r#"{"name":"app"}"#).unwrap();
  let value = root.join("value.ts");
  fs::write(&value, "export const value: string = 'FIRST_VALUE';").unwrap();
  fs::write(root.join("other.ts"), "export const other = 'OTHER_VALUE';").unwrap();
  let entry = root.join("app.ts");
  fs::write(
    &entry,
    "import {value} from './value.ts';import {other} from './other.ts';console.log(value, other);",
  )
  .unwrap();
  for production in [false, true] {
    let build = || {
      compile(
        &entry,
        Realm::Main,
        None,
        Rc::default(),
        production,
        Some(Rc::new(Cache::persistent())),
      )
      .unwrap()["app.js"]
        .clone()
    };
    let first = build();
    assert!(first.contains("OTHER_VALUE"), "{first}");
    let folder = root.join("node_modules/.cache/omapp");
    let graphs: Vec<_> = fs::read_dir(&folder)
      .unwrap()
      .map(|entry| entry.unwrap().path())
      .collect();
    assert!(!graphs.is_empty());
    // A changed cache entry shows that the next build takes the module from the disk.
    for graph in &graphs {
      let text = fs::read_to_string(graph).unwrap();
      fs::write(graph, text.replace("OTHER_VALUE", "CACHED_VALUE")).unwrap();
    }
    assert!(build().contains("CACHED_VALUE"));
    // The same size and time, but other content, is no hit.
    let modified = fs::metadata(&value).unwrap().modified().unwrap();
    fs::write(&value, "export const value: string = 'OTHER_VALUE';").unwrap();
    fs::File::options()
      .write(true)
      .open(&value)
      .unwrap()
      .set_modified(modified)
      .unwrap();
    let third = build();
    assert!(
      third.contains("OTHER_VALUE") && !third.contains("FIRST_VALUE"),
      "{third}"
    );
    fs::write(&value, "export const value: string = 'FIRST_VALUE';").unwrap();
    fs::remove_dir_all(&folder).unwrap();
  }
}

#[test]
fn a_warm_build_after_a_new_import_matches_a_cold_build() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::create_dir(root.join("node_modules")).unwrap();
  fs::write(root.join("package.json"), r#"{"name":"app"}"#).unwrap();
  for (name, code) in [
    (
      "first.ts",
      "import {shared} from './shared.ts'; export const first = shared + 1;",
    ),
    (
      "shared.ts",
      "export let shared = 1; export const bump = () => shared++;",
    ),
    ("old.cjs", "exports.old = require('./shared.ts').shared;"),
    ("late.ts", "export default 'LATE';"),
    (
      "added.ts",
      "import {bump} from './shared.ts'; export const added = bump;",
    ),
    ("added.cjs", "module.exports = require('./old.cjs');"),
  ] {
    fs::write(root.join(name), code).unwrap();
  }
  let entry = root.join("app.ts");
  fs::write(&entry, "import {first} from './first.ts'; import {old} from './old.cjs'; console.log(first, old, import('./late.ts'));").unwrap();
  let build = || {
    compile(
      &entry,
      Realm::Main,
      None,
      Rc::default(),
      true,
      Some(Rc::new(Cache::persistent())),
    )
    .unwrap()
  };
  build();
  fs::write(&entry, "import {added} from './added.ts'; import {first} from './first.ts'; import {old} from './old.cjs'; console.log(require('./added.cjs'), added, first, old, import('./late.ts'));").unwrap();
  let warm = build();
  fs::remove_dir_all(root.join("node_modules/.cache/omapp")).unwrap();
  let cold = build();
  assert_eq!(warm, cold);
}

#[test]
fn the_disk_cache_is_written_at_a_flush_without_dead_modules() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::create_dir(root.join("node_modules")).unwrap();
  fs::write(root.join("package.json"), r#"{"name":"app"}"#).unwrap();
  fs::write(root.join("dead.ts"), "export const dead = 'DEAD_MARKER';").unwrap();
  let entry = root.join("app.ts");
  fs::write(&entry, "import {dead} from './dead.ts';console.log(dead);").unwrap();
  let cache = Rc::new(Cache::persistent());
  let build = || {
    compile(
      &entry,
      Realm::Main,
      None,
      Rc::default(),
      false,
      Some(cache.clone()),
    )
    .unwrap()
  };
  build();
  let folder = root.join("node_modules/.cache/omapp");
  // The build itself writes nothing.
  assert!(!folder.exists());
  cache.flush();
  let text = || {
    fs::read_dir(&folder)
      .unwrap()
      .map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap())
      .collect::<String>()
  };
  assert!(text().contains("DEAD_MARKER"));
  fs::write(&entry, "console.log('ALIVE_MARKER');").unwrap();
  build();
  cache.flush();
  let after = text();
  assert!(
    after.contains("ALIVE_MARKER") && !after.contains("DEAD_MARKER"),
    "{after}"
  );
}

#[test]
fn the_disk_cache_follows_the_folder_of_the_main_entry() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  for folder in ["node_modules", "src", "page"] {
    fs::create_dir(root.join(folder)).unwrap();
  }
  for (name, source) in [
    ("package.json", r#"{"name":"app"}"#),
    (
      "main.js",
      "console.log(import.meta.resolve('./page/index.html'));",
    ),
    (
      "src/main.js",
      "console.log(import.meta.resolve('../page/index.html'));",
    ),
    (
      "page/index.html",
      "<script type=module src=page.js></script>",
    ),
    (
      "page/page.js",
      "import logo from './logo.png'; console.log(logo);",
    ),
    ("page/logo.png", "png"),
  ] {
    fs::write(root.join(name), source).unwrap();
  }
  for entry in ["main.js", "src/main.js"] {
    let files = compile(
      &root.join(entry),
      Realm::Main,
      None,
      Rc::default(),
      true,
      Some(Rc::new(Cache::persistent())),
    )
    .unwrap();
    let assets: Value = serde_json::from_str(&files["assets.json"]).unwrap();
    let url = format!(
      "app:///{}",
      assets.as_object().unwrap().keys().next().unwrap()
    );
    assert!(
      files.values().any(|text| text.contains(&url)),
      "{entry}: {url} in {files:?}"
    );
  }
}

#[test]
fn a_failed_preload_build_keeps_its_modules() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("main.js");
  fs::write(&entry, "console.log(import.meta.resolve('./index.html'));").unwrap();
  fs::write(
    dir.path().join("index.html"),
    "<script type=preload src=preload.js></script>",
  )
  .unwrap();
  fs::write(dir.path().join("value.js"), "export const value = 1;").unwrap();
  let preload = dir.path().join("preload.js");
  let cache = Rc::new(Cache::default());
  let build = |source: &str| {
    fs::write(&preload, source).unwrap();
    compile(
      &entry,
      Realm::Main,
      None,
      Rc::default(),
      false,
      Some(cache.clone()),
    )
  };
  build("import {value} from './value.js'; console.log(value);").unwrap();
  assert!(build("import {value} from './value.js'; console.log(value").is_err());
  let graphs = cache.graphs.borrow();
  let graph = graphs
    .iter()
    .find(|((realm, _), _)| *realm == Realm::Preload);
  assert!(graph.is_some_and(|(_, graph)| graph.modules.len() == 2));
}
