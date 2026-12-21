// Runs WPT testharness.js tests on a page with no window and no layout:
//
// Use the full checkout at WPT_COMMIT in nightly.yml. Tests load helpers and IDL files from other folders.
//   git init <dir>
//   git -C <dir> fetch --depth 1 https://github.com/web-platform-tests/wpt.git "$WPT_COMMIT"
//   git -C <dir> checkout FETCH_HEAD
//   WPT_DIR=<dir> cargo test -p omapp-runtime --test wpt -- --ignored --nocapture
//
// The `<script>` tags of a parsed page do not run here, so the runner evaluates them in order, with a report hook in
// place of testharnessreport.js. `.any.js` and `.window.js` files run in a page too. expected.txt lists each file that
// does not pass all its subtests, with its passed and total counts. The test fails when a count differs. Set
// WPT_UPDATE=1 to write that file again, WPT_LOG=<file> to write each failed subtest, and WPT_FOLDERS to run other
// folders or files. skip.txt lists files that hang or crash the runner, and folders (with a trailing /) to skip.
use omapp_runtime::{
  dom::Document,
  host::Host,
  host::context::JsContext,
  jsc::{JavaScriptCore, Role},
  render::Page,
};
use std::{
  cell::RefCell,
  collections::BTreeMap,
  fmt::Write,
  fs,
  path::{Path, PathBuf},
  rc::Rc,
  time::{Duration, Instant},
};

const FOLDERS: &str = "dom/nodes dom/events dom/ranges dom/traversal url encoding html/dom html/browsers/the-window-object/named-access-on-the-window-object streams compression IndexedDB FileAPI fetch/api/headers fetch/api/request WebCryptoAPI/digest WebCryptoAPI/import_export WebCryptoAPI/generateKey WebCryptoAPI/sign_verify WebCryptoAPI/encrypt_decrypt WebCryptoAPI/derive_bits_keys WebCryptoAPI/wrapKey_unwrapKey WebCryptoAPI/serialization WebCryptoAPI/getRandomValues.any.js WebCryptoAPI/randomUUID.https.any.js WebCryptoAPI/crypto_key_cached_slots.https.any.js WebCryptoAPI/export-key-error-order.https.any.js WebCryptoAPI/normalize-algorithm-name.https.any.js WebCryptoAPI/sharedarraybuffer.https.any.js WebCryptoAPI/modern-algos/supports.https.any.js WebCryptoAPI/modern-algos/getPublicKey.https.any.js webmessaging/with-options html/webappapis/structured-clone/structured-clone.any.js fetch/api/body dom/abort xhr/formdata html/webappapis/atob html/webappapis/microtask-queuing console webidl/ecmascript-binding/es-exceptions workers/examples workers/constructors/SharedWorker workers/interfaces/DedicatedWorkerGlobalScope workers/interfaces/SharedWorkerGlobalScope workers/interfaces/WorkerGlobalScope/close workers/interfaces/WorkerUtils";
// The WPT server adds this to `.any.js` tests.
const GLOBAL: &str =
  "self.GLOBAL = { isWindow: () => true, isWorker: () => false, isShadowRealm: () => false };";
// The JSON report needs no HTML table or record of every assertion.
const HOOK: &str = "setup({ output: false }); add_completion_callback((tests, status) => { globalThis.__wpt = JSON.stringify([status.status, status.message, tests.map(test => [test.name, test.status, test.message])]); });";

#[test]
#[ignore = "needs a WPT checkout in WPT_DIR"]
fn wpt() {
  let root = PathBuf::from(std::env::var("WPT_DIR").expect("Set WPT_DIR to a WPT checkout"));
  let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/page/wpt");
  let skip = fs::read_to_string(here.join("skip.txt")).unwrap();
  let skip: Vec<_> = skip
    .lines()
    .filter_map(|line| line.split('#').next().map(str::trim))
    .filter(|line| !line.is_empty())
    .collect();
  let folders = std::env::var("WPT_FOLDERS").unwrap_or(FOLDERS.into());
  // Each file gets its own storage: the app name of a file is its path, and the data folder is new for each run.
  let data = std::env::temp_dir().join(format!("omapp-wpt-{}", std::process::id()));
  let _ = fs::remove_dir_all(&data);
  // SAFETY: no other thread reads the environment here.
  unsafe { std::env::set_var("OMAPP_DATA_DIR", &data) };
  let (wake, woken) = std::sync::mpsc::channel();
  omapp_runtime::jsc::Waker::install(move || {
    let _ = wake.send(());
  });
  // Pages load from app:///<path from the WPT root>, so relative fetches of test resources work.
  let mut assets = std::collections::HashMap::new();
  let mut pending = vec![root.clone()];
  while let Some(dir) = pending.pop() {
    for entry in fs::read_dir(&dir).unwrap().flatten() {
      let path = entry.path();
      if path.is_dir() {
        pending.push(path);
      } else {
        let rel = path
          .strip_prefix(&root)
          .unwrap()
          .to_string_lossy()
          .replace('\\', "/");
        assets.insert(rel, path);
      }
    }
  }
  let assets = std::sync::Arc::new(assets);
  let api = JavaScriptCore::load().unwrap();
  let mut results = BTreeMap::new();
  let (mut log, mut summary) = (String::new(), String::new());
  for folder in folders.split_whitespace() {
    // A folder can also be one file.
    let start = root.join(folder);
    let mut files = if start.is_file() {
      vec![start.clone()]
    } else {
      vec![]
    };
    let mut pending = if start.is_file() { vec![] } else { vec![start] };
    while let Some(dir) = pending.pop() {
      for entry in fs::read_dir(&dir).unwrap().flatten() {
        let (path, name) = (
          entry.path(),
          entry.file_name().to_string_lossy().into_owned(),
        );
        if path.is_dir() {
          if !matches!(name.as_str(), "resources" | "support" | "tools") {
            pending.push(path);
          }
        } else if name.ends_with(".any.js")
          || name.ends_with(".window.js")
          || (name.ends_with(".html") && !name.contains("-ref"))
        {
          files.push(path);
        }
      }
    }
    files.sort();
    let (mut passed, mut total, mut errors, mut run) = (0, 0, 0, 0);
    for path in files {
      let rel = path
        .strip_prefix(&root)
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/");
      let source = fs::read_to_string(&path).unwrap_or_default();
      let html = rel.ends_with(".html");
      if skip
        .iter()
        .any(|skip| rel == *skip || (skip.ends_with('/') && rel.starts_with(skip)))
        || (html && !source.contains("/resources/testharness.js"))
        || source.lines().any(|line| {
          line.starts_with("// META: global=")
            && !line.contains("window")
            && !line.contains("default")
        })
      {
        continue;
      }
      // Each script is (file, inline source).
      let mut scripts: Vec<(Option<PathBuf>, String)> = vec![];
      let page = if html {
        source.clone()
      } else {
        scripts.push((None, GLOBAL.into()));
        scripts.push((Some(root.join("resources/testharness.js")), String::new()));
        scripts.push((None, HOOK.into()));
        for line in source.lines() {
          if let Some(src) = line.strip_prefix("// META: script=") {
            scripts.push((Some(resolve(&root, &path, src.trim())), String::new()));
          }
        }
        scripts.push((Some(path.clone()), String::new()));
        // Copying several 2 GiB parts can take more than 10 seconds on CI.
        if rel == "FileAPI/blob/Blob-constructor-large-part.tentative.window.js"
          || source
            .lines()
            .any(|line| line.trim() == "// META: timeout=long")
        {
          "<!doctype html><meta name=timeout content=long><body></body>".into()
        } else {
          "<!doctype html><body></body>".into()
        }
      };
      let host = Rc::new(RefCell::new(Host::default()));
      host.borrow_mut().update_app(|app| {
        app.assets = assets.clone();
        app.name = Some(rel.clone());
      });
      host.borrow().store.borrow_mut().pages.insert(
        1,
        Page {
          doc: Document::parse(&page),
          ..Default::default()
        },
      );
      let engine = JsContext::new(api.clone(), host, Role::Renderer(1)).unwrap();
      // A page with variants runs its first one. A `.any.js` file without its variant runs all its subtests.
      let variant = html
        .then(|| source.split("<meta name=\"variant\" content=\"").nth(1))
        .flatten()
        .and_then(|rest| rest.split('"').next())
        .unwrap_or("");
      let location = serde_json::to_string(&format!("app:///{rel}{variant}")).unwrap();
      engine.call("__omappSetLocation", &[&location]).unwrap();
      // Give testharness.js time to report after its 10 or 60 second timeout.
      let long = engine
        .eval(
          "document.querySelector('meta[name=timeout]')?.content === 'long'",
          "wpt",
        )
        .unwrap();
      let limit = Duration::from_secs(if long == "true" { 65 } else { 15 });
      if html {
        let list = engine
          .eval("JSON.stringify([...document.querySelectorAll('script')].map(s => [s.getAttribute('src'), s.textContent]))", "wpt")
          .unwrap();
        for (src, text) in serde_json::from_str::<Vec<(Option<String>, String)>>(&list).unwrap() {
          scripts.push(match src {
            Some(src) if src.ends_with("testharnessreport.js") => (None, HOOK.into()),
            Some(src) => (Some(resolve(&root, &path, &src)), String::new()),
            None => (None, text),
          });
        }
      }
      for (file, text) in scripts {
        let (text, url) = match file {
          Some(file) => (
            fs::read_to_string(&file)
              .unwrap_or_else(|_| format!("throw Error('Missing {}')", file.display())),
            file.to_string_lossy().into_owned(),
          ),
          None => (text, rel.clone()),
        };
        if let Err(error) = engine.eval_page(&text, &url) {
          let message = serde_json::to_string(&error.to_string()).unwrap();
          let _ = engine.eval(&format!("reportError(new Error({message}))"), "wpt");
        }
      }
      let _ = engine.call("__omappLoaded", &[]);
      let started = Instant::now();
      let report = loop {
        let report = engine
          .eval("globalThis.__wpt ?? ''", "wpt")
          .unwrap_or_default();
        if !report.is_empty() || started.elapsed() > limit {
          break report;
        }
        let _ = woken.recv_timeout(Duration::from_millis(2));
        let _ = engine.tick();
      };
      drop(engine);
      run += 1;
      let (status, message, tests) =
        serde_json::from_str::<(u8, Option<String>, Vec<(String, u8, Option<String>)>)>(&report)
          .unwrap_or((2, Some("no report".into()), vec![]));
      let ok = tests.iter().filter(|test| test.1 == 0).count();
      (passed, total) = (passed + ok, total + tests.len());
      if status != 0 {
        errors += 1;
        writeln!(
          log,
          "{rel}\tHARNESS {status}\t{}",
          message.unwrap_or_default().lines().next().unwrap_or("")
        )
        .unwrap();
      }
      for (name, _, message) in tests.iter().filter(|test| test.1 != 0) {
        writeln!(
          log,
          "{rel}\t{name}\t{}",
          message
            .as_deref()
            .unwrap_or("")
            .lines()
            .next()
            .unwrap_or("")
        )
        .unwrap();
      }
      if ok < tests.len() || status != 0 {
        results.insert(
          rel,
          format!(
            "{ok}/{}{}",
            tests.len(),
            if status != 0 { " error" } else { "" }
          ),
        );
      }
    }
    let line = format!(
      "{folder}: {run} files, {passed}/{total} subtests pass, {errors} harness errors or timeouts\n"
    );
    print!("{line}");
    summary.push_str(&line);
  }
  let _ = fs::remove_dir_all(&data);
  print!("\n{summary}");
  if let Ok(file) = std::env::var("WPT_LOG") {
    fs::write(file, &log).unwrap();
  }
  let expected_path = here.join("expected.txt");
  let expected = fs::read_to_string(&expected_path).unwrap_or_default();
  let expected: BTreeMap<_, _> = expected
    .lines()
    .filter_map(|line| line.split_once(' '))
    .filter(|(file, _)| {
      folders
        .split_whitespace()
        .any(|folder| *file == folder || file.starts_with(&format!("{folder}/")))
    })
    .map(|(file, counts)| (file.to_owned(), counts.to_owned()))
    .collect();
  if std::env::var_os("WPT_UPDATE").is_some() {
    let mut all: BTreeMap<String, String> = fs::read_to_string(&expected_path)
      .unwrap_or_default()
      .lines()
      .filter_map(|line| line.split_once(' '))
      .filter(|(file, _)| !expected.contains_key(*file))
      .map(|(file, counts)| (file.to_owned(), counts.to_owned()))
      .collect();
    all.extend(results);
    let text: String = all
      .iter()
      .map(|(file, counts)| format!("{file} {counts}\n"))
      .collect();
    fs::write(expected_path, text).unwrap();
    return;
  }
  let mut changed = String::new();
  for file in expected
    .keys()
    .chain(results.keys())
    .collect::<std::collections::BTreeSet<_>>()
  {
    let (old, new) = (expected.get(file), results.get(file));
    if old != new {
      writeln!(
        changed,
        "{file}: expected {}, got {}",
        old.map_or("all", |s| s),
        new.map_or("all", |s| s)
      )
      .unwrap();
    }
  }
  assert!(
    changed.is_empty(),
    "WPT results changed. Run with WPT_UPDATE=1 when this is intended:\n{changed}"
  );
}

// `/x` is from the WPT root. Queries do not change the file.
fn resolve(root: &Path, file: &Path, src: &str) -> PathBuf {
  let src = src.split(['?', '#']).next().unwrap();
  // The WPT server serves this file from the webidl2 package.
  if src == "/resources/WebIDLParser.js" {
    return root.join("resources/webidl2/lib/webidl2.js");
  }
  match src.strip_prefix('/') {
    Some(path) => root.join(path),
    None => file.parent().unwrap().join(src),
  }
}
