use std::process::Command;

#[test]
fn reports_defaults_and_rejects_invalid_arguments() {
  let directory = tempfile::tempdir().unwrap();
  for (args, expected) in [
    (vec!["--help"], "Usage: omapp <command> [options]"),
    (vec!["run", "--help"], "production settings"),
    (
      vec!["dev", "--help"],
      "watch files and start the local MCP server",
    ),
    (vec!["dev", "--watch"], "Unknown option: --watch"),
    (vec!["dev", "-W"], "Unknown option: -W"),
    (vec!["dev", "index.js", "-h"], "--devtools-mcp-port <port>"),
    (vec!["build", "--help"], "--out-dir <directory>"),
    (vec!["init", "--help"], "--template <name>"),
    (vec!["init", "demo"], "Use --template"),
    (vec!["init", "--template"], "Expected template"),
    (vec!["init", "-t", "shadcn"], "Unknown template"),
    (vec!["skill", "--help"], "Usage: omapp skill"),
    (vec!["run"], "No entry found"),
    (vec!["build"], "No entry found"),
    (vec!["dev"], "No entry found"),
    (vec!["run", "--watch"], "Unknown option: --watch"),
    (vec!["run", "--perf-hub"], "Unknown option: --perf-hub"),
    (
      vec!["run", "--devtools-mcp-port"],
      "Unknown option: --devtools-mcp-port",
    ),
    (vec!["run", "-D"], "Unknown option: -D"),
    (vec!["run", "--devtools"], "Unknown option: --devtools"),
    (vec!["run", "--invalid"], "Unknown option: --invalid"),
    (
      vec!["run", "--out-dir", "output"],
      "Unknown option: --out-dir",
    ),
    (vec!["build", "--watch"], "Unknown option: --watch"),
    (vec!["build", "-D"], "Unknown option: -D"),
    (vec!["check"], "Unknown command: check"),
    (vec!["check", "--help"], "Unknown command: check"),
    (
      vec!["build", "one.js", "two.js"],
      "Unexpected argument: two.js",
    ),
  ] {
    let output = Command::new(env!("CARGO_BIN_EXE_omapp"))
      .args(&args)
      .current_dir(directory.path())
      .output()
      .unwrap();
    let text = format!(
      "{}{}",
      String::from_utf8_lossy(&output.stdout),
      String::from_utf8_lossy(&output.stderr)
    );
    assert!(text.contains(expected), "{args:?}: {text}");
    assert!(!text.contains("omapp check"));
    assert_eq!(
      output.status.success(),
      (args.contains(&"--help") || args.contains(&"-h")) && args[0] != "check"
    );
  }
}

#[test]
fn doctor_reports_each_part_on_one_line() {
  let directory = tempfile::tempdir().unwrap();
  let output = Command::new(env!("CARGO_BIN_EXE_omapp"))
    .arg("doctor")
    .env("OMAPP_RUNTIME", directory.path().join("missing"))
    .output()
    .unwrap();
  let text = String::from_utf8_lossy(&output.stdout);
  assert_eq!(output.status.code(), Some(1), "{text}");
  assert!(
    text.lines().next().unwrap().starts_with("fail  runtime: "),
    "{text}"
  );
  assert!(text.contains("missing, needed for omapp dev"), "{text}");
  assert!(
    text.lines().all(|line| ["ok  ", "fail", "--  "]
      .iter()
      .any(|mark| line.starts_with(mark))),
    "{text}"
  );
}

#[test]
fn init_copies_a_template_from_the_examples() {
  let directory = tempfile::tempdir().unwrap();
  for (template, files) in [
    ("vanilla", &["main.ts", "page.ts", "index.html"][..]),
    ("react", &["main.ts", "page.tsx", "index.html"]),
    ("preact", &["main.ts", "page.tsx", "index.html"]),
    ("vue", &["page.ts", "App.vue", "vue-loader.ts"]),
    ("svelte", &["page.ts", "App.svelte", "svelte-loader.ts"]),
    ("solid", &["page.tsx", "solid-loader.ts", "index.html"]),
    ("rust", &["src/main.rs", "preload.ts", "page.ts"]),
  ] {
    let app = directory.path().join(format!("@acme-{template}"));
    let output = Command::new(env!("CARGO_BIN_EXE_omapp"))
      .args(["init", "--template", template])
      .arg(&app)
      .output()
      .unwrap();
    assert!(
      output.status.success(),
      "{}",
      String::from_utf8_lossy(&output.stderr)
    );
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
      .join("../../examples")
      .join(template);
    for file in files.iter().copied().chain(["tsconfig.json"]) {
      assert_eq!(
        std::fs::read(app.join(file)).unwrap(),
        std::fs::read(example.join(file)).unwrap(),
        "{template} {file}"
      );
    }
    for skipped in ["package-lock.json", "node_modules", "dist"] {
      assert!(!app.join(skipped).exists(), "{template} {skipped}");
    }
    let css = std::fs::read_to_string(app.join("style.css")).unwrap();
    assert!(css.contains(r#"@import "tailwindcss""#), "{template}");
    assert_eq!(
      css,
      include_str!("../../../examples/vanilla/style.css"),
      "{template}"
    );
    for icon in ["logo", "globe", "docs", "github"] {
      assert!(
        app.join(format!("assets/{icon}.svg")).is_file(),
        "{template} {icon}"
      );
    }
    let html = std::fs::read_to_string(app.join("index.html")).unwrap();
    assert!(html.contains(r#"href="./style.css""#), "{template}");
    let package: serde_json::Value =
      serde_json::from_slice(&std::fs::read(app.join("package.json")).unwrap()).unwrap();
    assert_eq!(package["name"], format!("@acme-{template}"));
    assert!(package.get("productName").is_none());
    let dev = &package["devDependencies"];
    assert_eq!(dev["omapp"], env!("CARGO_PKG_VERSION"));
    assert_eq!(dev["typescript"], "^7");
    if template != "rust" {
      assert_eq!(package["scripts"]["dev"], "omapp dev");
    }
    if template == "preact" {
      assert!(package["dependencies"]["preact"].is_string());
      assert!(package["dependencies"]["@preact/signals"].is_string());
    }
    for suffix in match template {
      "vue" => &[".vue"][..],
      "svelte" => &[".svelte"],
      "solid" => &[".tsx", ".jsx"],
      _ => &[],
    } {
      assert_eq!(
        package["loaders"][*suffix],
        format!("./{template}-loader.ts")
      );
    }
    let output = Command::new(env!("CARGO_BIN_EXE_omapp"))
      .args(["init", "--template", template])
      .arg(&app)
      .output()
      .unwrap();
    assert!(String::from_utf8_lossy(&output.stderr).contains("is not empty"));
  }
  // A CLI with no omapp crate has no rust template.
  let output = Command::new(env!("CARGO_BIN_EXE_omapp"))
    .args(["init", "--template", "rust"])
    .arg(directory.path().join("no-sdk"))
    .env("OMAPP_RUST_SDK", directory.path().join("missing"))
    .output()
    .unwrap();
  let error = String::from_utf8_lossy(&output.stderr);
  assert!(
    error
      .split_once("Unknown template \"rust\"; expected")
      .is_some_and(|(_, list)| list.contains("react") && !list.contains("rust")),
    "{error}"
  );
}

#[test]
fn init_defaults_to_the_current_directory() {
  let directory = tempfile::tempdir().unwrap();
  let output = Command::new(env!("CARGO_BIN_EXE_omapp"))
    .args(["init", "--template=vanilla"])
    .current_dir(directory.path())
    .output()
    .unwrap();
  assert!(output.status.success(), "{output:?}");
  assert!(output.stderr.is_empty());
  assert!(directory.path().join("page.ts").is_file());
  let instructions = String::from_utf8(output.stdout).unwrap();
  assert!(!instructions.contains("cd "));
  assert!(instructions.contains("npm install\n  npm run dev"));
}

#[cfg(unix)]
mod process {
  use super::*;
  use std::{
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::{Child, ExitStatus, Stdio},
    time::{Duration, Instant},
  };

  struct App {
    directory: tempfile::TempDir,
    root: PathBuf,
    child: Option<Child>,
  }

  impl App {
    fn new() -> Self {
      let directory = tempfile::tempdir().unwrap();
      let root = directory.path().canonicalize().unwrap().join("project");
      fs::create_dir(&root).unwrap();
      let runtime = directory.path().join("runtime");
      fs::write(&runtime, "#!/bin/sh\nfd=${1#--bundle-fd=}; shift\nhead -n 1 <&$fd > \"$OMAPP_RUN_BUNDLE\"\nprintf '%s\\n' \"$*\" >> \"$OMAPP_RUN_LOG\"\n[ -z \"$OMAPP_RUN_SIGNAL\" ] || kill -$OMAPP_RUN_SIGNAL $$\nexit \"${OMAPP_RUN_EXIT:-0}\"\n").unwrap();
      fs::set_permissions(runtime, fs::Permissions::from_mode(0o755)).unwrap();
      Self {
        directory,
        root,
        child: None,
      }
    }

    fn launch(&self, mode: &str) -> Command {
      let mut command = Command::new(env!("CARGO_BIN_EXE_omapp"));
      command
        .arg(mode)
        .current_dir(&self.root)
        .env("OMAPP_RUNTIME", self.directory.path().join("runtime"))
        .env(
          "OMAPP_RUN_BUNDLE",
          self.directory.path().join("bundle.json"),
        )
        .env("OMAPP_RUN_LOG", self.directory.path().join("launches"));
      command
    }

    fn dev(&mut self, args: &[&str]) {
      self.child = Some(
        self
          .launch("dev")
          .args(args)
          .stdout(Stdio::null())
          .spawn()
          .unwrap(),
      );
    }

    fn launches(&self) -> String {
      fs::read_to_string(self.directory.path().join("launches")).unwrap_or_default()
    }

    fn wait(&mut self, count: usize) {
      let deadline = Instant::now() + Duration::from_secs(60);
      loop {
        let launches = self.launches().lines().count();
        if launches == count {
          break;
        }
        assert!(launches < count, "Unexpected launch: {}", self.launches());
        assert!(
          self.child.as_mut().unwrap().try_wait().unwrap().is_none(),
          "Watcher exited"
        );
        assert!(
          Instant::now() < deadline,
          "Expected {count} launches, got {launches}"
        );
        std::thread::sleep(Duration::from_millis(25));
      }
    }

    fn stop(&mut self) -> Option<ExitStatus> {
      let child = self.child.as_mut()?;
      if let Some(status) = child.try_wait().unwrap() {
        return Some(status);
      }
      let _ = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .output();
      let deadline = Instant::now() + Duration::from_secs(3);
      while Instant::now() < deadline {
        if let Some(status) = child.try_wait().unwrap() {
          return Some(status);
        }
        std::thread::sleep(Duration::from_millis(25));
      }
      let _ = child.kill();
      child.wait().ok()
    }
  }

  impl Drop for App {
    fn drop(&mut self) {
      self.stop();
    }
  }

  #[test]
  fn apps_run_in_the_folder_of_their_package() {
    let app = App::new();
    fs::create_dir(app.root.join("src")).unwrap();
    fs::write(app.root.join("package.json"), r#"{"main":"src/main.js"}"#).unwrap();
    fs::write(app.root.join("src/main.js"), "console.log(1)").unwrap();
    fs::write(
      app.directory.path().join("runtime"),
      "#!/bin/sh\nfd=${1#--bundle-fd=}\nhead -n 1 <&$fd > /dev/null\npwd -P > \"$OMAPP_RUN_LOG\"\n",
    )
    .unwrap();
    let output = app.launch("run").output().unwrap();
    assert!(
      output.status.success(),
      "{}",
      String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(app.launches().trim(), app.root.to_str().unwrap());
  }

  #[test]
  fn scripts_run_as_node_keep_the_working_directory() {
    let app = App::new();
    let script = app.root.join("script.js");
    fs::write(
      &script,
      "class ScriptName {} console.log(__filename, ScriptName.name, process.env.NODE_ENV);",
    )
    .unwrap();
    let log = app.directory.path().join("launches");
    fs::write(
      app.directory.path().join("runtime"),
      "#!/bin/sh\npwd -P > \"$OMAPP_RUN_LOG\"\ncp \"$OMAPP_DEV_BUNDLE\" \"$OMAPP_RUN_BUNDLE\"\n",
    )
    .unwrap();
    let caller = app.directory.path().canonicalize().unwrap();
    let output = app
      .launch("run")
      .arg("project/script.js")
      .current_dir(&caller)
      .env("ELECTRON_RUN_AS_NODE", "1")
      .output()
      .unwrap();
    assert!(
      output.status.success(),
      "{}",
      String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
      fs::read_to_string(log).unwrap().trim(),
      caller.to_str().unwrap()
    );
    let bundle: omapp_runtime::bundle::Bundle =
      serde_json::from_slice(&fs::read(app.directory.path().join("bundle.json")).unwrap()).unwrap();
    assert!(bundle.files["app.js"].contains(script.to_str().unwrap()));
    assert!(bundle.files["app.js"].contains("ScriptName"));
    assert!(bundle.production);
    assert!(bundle.files["app.js"].contains("production"));
  }

  #[test]
  fn run_uses_production_settings_without_packaging() {
    let app = App::new();
    fs::write(
      app.root.join("index.js"),
      "console.log(import.meta.env.MODE, process.env.NODE_ENV);",
    )
    .unwrap();
    let output = app
      .launch("run")
      .args(["index.js", "hello"])
      .env("OMAPP_RUN_EXIT", "7")
      .output()
      .unwrap();
    assert_eq!(
      output.status.code(),
      Some(7),
      "{}",
      String::from_utf8_lossy(&output.stderr)
    );
    let bundle: omapp_runtime::bundle::Bundle =
      serde_json::from_slice(&fs::read(app.directory.path().join("bundle.json")).unwrap()).unwrap();
    assert!(bundle.production && !bundle.packaged);
    assert!(bundle.files["app.js"].contains("production"));
    assert!(!bundle.files["app.js"].contains("\"map\":"));
    assert_eq!(
      app.launches(),
      format!("-- {} hello\n", app.root.join("index.js").display())
    );
    assert!(!app.root.join("dist").exists());
  }

  #[test]
  fn dev_resolves_default_entries_and_forwards_mcp_and_app_arguments() {
    let mut app = App::new();
    fs::write(
      app.root.join("index.ts"),
      "const n: number = 42; console.log(n);",
    )
    .unwrap();
    fs::write(app.root.join("index.js"), "invalid javascript !!!").unwrap();
    app.dev(&[]);
    app.wait(1);
    assert_eq!(app.stop().unwrap().code(), Some(130));
    let bundle: omapp_runtime::bundle::Bundle =
      serde_json::from_slice(&fs::read(app.directory.path().join("bundle.json")).unwrap()).unwrap();
    assert!(bundle.files["app.js"].contains("42"));
    assert!(bundle.files["app.js"].contains("\"map\":"));
    assert!(!bundle.production && !bundle.packaged);
    assert!(!app.root.join(".apps").exists());
    assert!(!app.root.join("dist").exists());
    fs::remove_file(app.root.join("index.ts")).unwrap();
    fs::write(app.root.join("index.js"), "console.log(42);").unwrap();
    for (index, args) in [
      vec!["---perf-hub"],
      vec!["--devtools-mcp-port", "4321", "index.js"],
      vec!["index.js", "--perf-hub"],
      vec!["index.js", "a", "--flag", "--", "--perf-hub"],
    ]
    .iter()
    .enumerate()
    {
      app.dev(args);
      app.wait(index + 2);
      assert_eq!(app.stop().unwrap().code(), Some(130));
    }
    let (ts, js) = (app.root.join("index.ts"), app.root.join("index.js"));
    let (ts, js) = (ts.display(), js.display());
    assert_eq!(
      app.launches(),
      format!(
        "--devtools-mcp=0 -- {ts}\n--perf-hub --devtools-mcp=0 -- {js}\n--devtools-mcp=4321 -- {js}\n--perf-hub --devtools-mcp=0 -- {js}\n--devtools-mcp=0 -- {js} a --flag --perf-hub\n"
      )
    );
  }

  #[test]
  fn runs_the_main_of_a_folder_and_reports_signals_as_exit_codes() {
    let app = App::new();
    fs::create_dir(app.root.join("src")).unwrap();
    fs::write(app.root.join("src/main.js"), "console.log(1);").unwrap();
    fs::write(app.root.join("package.json"), r#"{"main":"src/main.js"}"#).unwrap();
    fs::create_dir(app.root.join("other")).unwrap();
    fs::write(app.root.join("other/index.js"), "console.log(2);").unwrap();
    for (args, signal, code) in [
      (vec!["."], "", 0),
      (vec!["other"], "", 0),
      (vec!["."], "TERM", 128 + libc::SIGTERM),
      (vec!["."], "KILL", 128 + libc::SIGKILL),
    ] {
      let output = app
        .launch("run")
        .args(&args)
        .env("OMAPP_RUN_SIGNAL", signal)
        .output()
        .unwrap();
      assert_eq!(
        output.status.code(),
        Some(code),
        "{args:?} {signal}: {}",
        String::from_utf8_lossy(&output.stderr)
      );
    }
    let (main, other) = (
      app.root.join("src/main.js"),
      app.root.join("other/index.js"),
    );
    let (main, other) = (main.display(), other.display());
    assert_eq!(
      app.launches(),
      format!("-- {main}\n-- {other}\n-- {main}\n-- {main}\n")
    );
  }

  #[test]
  fn devtools_server_keeps_its_port_file_across_restarts() {
    let mut app = App::new();
    // Like the devtools library: reuse the saved port and token, or save new ones.
    fs::write(
      app.directory.path().join("runtime"),
      "#!/bin/sh\nfd=${1#--bundle-fd=}; shift\nhead -n 1 <&$fd > /dev/null\nprintf '%s %s\\n' \"$*\" \"$(cat \"$OMAPP_DEVTOOLS_MCP_FILE\" 2>/dev/null)\" >> \"$OMAPP_RUN_LOG\"\nprintf '4242 token' > \"$OMAPP_DEVTOOLS_MCP_FILE\"\n",
    )
    .unwrap();
    let entry = app.root.join("index.js");
    fs::write(&entry, "console.log(1);").unwrap();
    app.dev(&[]);
    app.wait(1);
    fs::write(&entry, "console.log(2);").unwrap();
    app.wait(2);
    let entry = entry.display();
    assert_eq!(
      app.launches(),
      format!("--devtools-mcp=0 -- {entry} \n--devtools-mcp=0 -- {entry} 4242 token\n")
    );
    // The folder of the token is private, also where the temp folder is shared, like /tmp on Linux.
    let folder = fs::read_dir(std::env::temp_dir())
      .unwrap()
      .flatten()
      .map(|entry| entry.path())
      .find(|path| fs::read_to_string(path.join("devtools")).is_ok_and(|text| text == "4242 token"))
      .unwrap();
    assert_eq!(
      fs::metadata(folder).unwrap().permissions().mode() & 0o777,
      0o700
    );
  }

  #[test]
  fn starts_the_app_with_the_variables_of_env_files() {
    let mut app = App::new();
    fs::write(
      app.directory.path().join("runtime"),
      "#!/bin/sh\nfd=${1#--bundle-fd=}; shift\nhead -n 1 <&$fd > \"$OMAPP_RUN_BUNDLE\"\nprintf '%s %s %s %s\\n' \"$SECRET\" \"$KEEP\" \"$LOCAL\" \"$NODE_ENV\" >> \"$OMAPP_RUN_LOG\"\n",
    )
    .unwrap();
    fs::write(app.root.join("package.json"), "{}").unwrap();
    fs::write(app.root.join(".env"), "SECRET=hidden\nKEEP=file\nLOCAL=a\n").unwrap();
    fs::write(app.root.join(".env.development.local"), "LOCAL=b\n").unwrap();
    fs::write(
      app.root.join("index.js"),
      "console.log(process.env.SECRET);",
    )
    .unwrap();
    app.child = Some(
      app
        .launch("dev")
        .env("KEEP", "real")
        .env("NODE_ENV", "production")
        .stdout(Stdio::null())
        .spawn()
        .unwrap(),
    );
    app.wait(1);
    assert_eq!(app.launches(), "hidden real b development\n");
    let bundle = fs::read_to_string(app.directory.path().join("bundle.json")).unwrap();
    assert!(!bundle.contains("hidden"));
  }

  #[test]
  fn streams_large_bundles_from_read_only_projects() {
    let mut app = App::new();
    let value = "large bundle 🫖".repeat(16384);
    fs::write(
      app.root.join("index.js"),
      format!("console.log({value:?});"),
    )
    .unwrap();
    fs::set_permissions(&app.root, fs::Permissions::from_mode(0o555)).unwrap();
    app.child = Some(
      app
        .launch("dev")
        .env("OMAPP_RUNTIME", "../runtime")
        .stdout(Stdio::null())
        .spawn()
        .unwrap(),
    );
    app.wait(1);
    fs::set_permissions(&app.root, fs::Permissions::from_mode(0o755)).unwrap();
    let bundle: omapp_runtime::bundle::Bundle =
      serde_json::from_slice(&fs::read(app.directory.path().join("bundle.json")).unwrap()).unwrap();
    let app_js = &bundle.files["app.js"];
    assert!(app_js.is_ascii());
    let module: serde_json::Value = serde_json::from_str(
      app_js
        .trim_end()
        .strip_prefix("$omappDefine(")
        .and_then(|source| source.strip_suffix(");"))
        .unwrap(),
    )
    .unwrap();
    assert!(
      module["code"]
        .as_str()
        .unwrap()
        .contains(&value.replace('🫖', "\\u{1FAD6}"))
    );
    // The map is in the file of the development maps.
    assert!(module["map"].as_str().unwrap().starts_with("omapp-map:"));
    assert_eq!(fs::read_dir(&app.root).unwrap().count(), 1);
  }

  #[test]
  fn watches_imports_atomic_saves_and_dependency_changes() {
    let mut app = App::new();
    let shared = app.directory.path().join("shared.ts");
    fs::write(&shared, "export const value = 1;").unwrap();
    let package = app.root.join("node_modules/dep");
    fs::create_dir_all(&package).unwrap();
    fs::write(
      package.join("package.json"),
      r#"{"main":"index.js","type":"module"}"#,
    )
    .unwrap();
    fs::write(package.join("index.js"), "export const other = 2;").unwrap();
    let entry = app.root.join("index.ts");
    let source =
      "import {value} from '../shared.ts'; import {other} from 'dep'; console.log(value, other);";
    fs::write(&entry, source).unwrap();
    app.dev(&[]);
    app.wait(1);
    fs::write(app.root.join("unused.ts"), "console.log('unused');").unwrap();
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(app.launches().lines().count(), 1);
    let saved = shared.with_extension("tmp");
    fs::write(&saved, "export const value = 3;").unwrap();
    fs::rename(saved, &shared).unwrap();
    app.wait(2);
    fs::write(package.join("index.js"), "export const other = 4;").unwrap();
    app.wait(3);
    fs::write(app.root.join("next.ts"), "export const next = 5;").unwrap();
    fs::write(&entry, "import {next} from './next.ts'; console.log(next);").unwrap();
    app.wait(4);
    fs::write(&shared, "export const value = 6;").unwrap();
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(app.launches().lines().count(), 4);
    fs::write(app.root.join("next.ts"), "export const next = 7;").unwrap();
    app.wait(5);
    fs::remove_file(app.root.join("next.ts")).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(app.launches().lines().count(), 5);
    fs::write(app.root.join("next.ts"), "export const next = 8;").unwrap();
    app.wait(6);
    assert!(
      app
        .launches()
        .lines()
        .all(|line| line.starts_with("--devtools-mcp=0 -- "))
    );
    assert!(!app.root.join(".apps").exists());
  }

  #[test]
  fn watch_resolves_again_after_an_edit_of_an_extended_tsconfig() {
    let mut app = App::new();
    for (path, source) in [
      ("tsconfig.json", r#"{"extends":"./tsconfig.base.json"}"#),
      (
        "tsconfig.base.json",
        r#"{"compilerOptions":{"paths":{"@/*":["./a/*"]}}}"#,
      ),
      ("a/x.ts", "export const x = 'A_MARKER';"),
      ("b/x.ts", "export const x = 'B_MARKER';"),
      ("index.ts", "import {x} from '@/x'; console.log(x);"),
    ] {
      fs::create_dir_all(app.root.join(path).parent().unwrap()).unwrap();
      fs::write(app.root.join(path), source).unwrap();
    }
    let bundle = app.directory.path().join("bundle.json");
    app.dev(&[]);
    app.wait(1);
    assert!(fs::read_to_string(&bundle).unwrap().contains("A_MARKER"));
    fs::write(
      app.root.join("tsconfig.base.json"),
      r#"{"compilerOptions":{"paths":{"@/*":["./b/*"]}}}"#,
    )
    .unwrap();
    app.wait(2);
    assert!(fs::read_to_string(&bundle).unwrap().contains("B_MARKER"));
  }

  #[test]
  fn watch_updates_only_changed_pages_and_restarts_for_main_changes() {
    let mut app = App::new();
    let reloads = app.directory.path().join("reloads");
    fs::write(
            app.directory.path().join("runtime"),
            "#!/bin/sh\nfd=${1#--bundle-fd=}; shift\nhead -n 1 <&$fd > \"$OMAPP_RUN_BUNDLE\"\nprintf '%s\\n' \"$*\" >> \"$OMAPP_RUN_LOG\"\nexec cat <&$fd > \"$OMAPP_RUN_RELOADS\"\n",
        )
        .unwrap();
    let entry = app.root.join("index.js");
    let main = "import {BrowserWindow} from 'electron'; new BrowserWindow().loadFile('index.html'); new BrowserWindow().loadFile('other.html');";
    fs::write(&entry, main).unwrap();
    fs::write(
      app.root.join("index.html"),
      "<style>h1{color:red}</style><link rel=stylesheet href=./a.css><script type=module src=./page.js></script>",
    )
    .unwrap();
    fs::write(
      app.root.join("other.html"),
      "<script type=module src=./other.js></script>",
    )
    .unwrap();
    fs::write(app.root.join("a.css"), "p{color:red}").unwrap();
    fs::write(app.root.join("b.css"), "b{color:red}").unwrap();
    fs::write(
      app.root.join("page.js"),
      "import './b.css'; console.log('page 1');",
    )
    .unwrap();
    fs::write(app.root.join("other.js"), "console.log('other 1');").unwrap();
    app.child = Some(
      app
        .launch("dev")
        .env("OMAPP_RUN_RELOADS", &reloads)
        .stdout(Stdio::null())
        .spawn()
        .unwrap(),
    );
    app.wait(1);
    let mut count = 0;
    let mut next = |change: &dyn Fn()| {
      change();
      count += 1;
      let deadline = Instant::now() + Duration::from_secs(60);
      loop {
        let text = fs::read_to_string(&reloads).unwrap_or_default();
        if text.ends_with('\n')
          && let Some(line) = text.lines().nth(count - 1)
        {
          break serde_json::from_str::<serde_json::Value>(line).unwrap();
        }
        assert!(Instant::now() < deadline, "Expected update {count}");
        std::thread::sleep(Duration::from_millis(25));
      }
    };
    let update = next(&|| {
      fs::write(
        app.root.join("page.js"),
        "import './b.css'; console.log('page 2');",
      )
      .unwrap()
    });
    assert_eq!(update["pages"], serde_json::json!({"index.html": "reload"}));
    let patch = update["files"].as_object().unwrap();
    assert_eq!(patch.len(), 1);
    let [_, _, middle, _] = patch
      .values()
      .next()
      .unwrap()
      .as_array()
      .unwrap()
      .as_slice()
    else {
      panic!("Expected a patch");
    };
    // The map is not in the script, so only the changed text is in the patch.
    assert_eq!(middle, "2");
    let update = next(&|| fs::write(app.root.join("other.js"), "console.log('other 2');").unwrap());
    assert_eq!(update["pages"], serde_json::json!({"other.html": "reload"}));
    let update = next(&|| fs::write(app.root.join("a.css"), "p{color:blue}").unwrap());
    let sheets = &update["pages"]["index.html"];
    assert_eq!(sheets[0][1], "p{color:blue}");
    assert!(sheets[0][0].is_u64() && update["pages"].as_object().unwrap().len() == 1);
    let update = next(&|| fs::write(app.root.join("b.css"), "b{color:blue}").unwrap());
    assert_eq!(
      update["pages"]["index.html"],
      serde_json::json!([[app.root.join("b.css"), "b{color:blue}"]])
    );
    let html = "<style>h1{color:blue}</style><link rel=stylesheet href=./a.css><script type=module src=./page.js></script>";
    let update = next(&|| fs::write(app.root.join("index.html"), html).unwrap());
    assert_eq!(update["pages"]["index.html"][0][1], "h1{color:blue}");
    let update = next(&|| fs::write(app.root.join("index.html"), format!("<p>{html}")).unwrap());
    assert_eq!(update["pages"], serde_json::json!({"index.html": "reload"}));
    assert_eq!(app.launches().lines().count(), 1);
    fs::write(&entry, format!("{main} console.log('main 2');")).unwrap();
    app.wait(2);
  }

  #[test]
  fn watch_swaps_a_sheet_that_a_page_script_names_without_a_restart() {
    let mut app = App::new();
    let reloads = app.directory.path().join("reloads");
    fs::write(
            app.directory.path().join("runtime"),
            "#!/bin/sh\nfd=${1#--bundle-fd=}; shift\nhead -n 1 <&$fd > \"$OMAPP_RUN_BUNDLE\"\nprintf '%s\\n' \"$*\" >> \"$OMAPP_RUN_LOG\"\nexec cat <&$fd > \"$OMAPP_RUN_RELOADS\"\n",
        )
        .unwrap();
    fs::write(
      app.root.join("index.js"),
      "import {BrowserWindow} from 'electron'; new BrowserWindow().loadFile('index.html'); new BrowserWindow().loadFile('other.html');",
    )
    .unwrap();
    fs::create_dir(app.root.join("themes")).unwrap();
    fs::write(app.root.join("themes/dark.css"), "p{color:red}").unwrap();
    fs::write(app.root.join("themes/light.css"), "p{color:black}").unwrap();
    fs::write(
      app.root.join("index.html"),
      "<link id=theme rel=stylesheet href=themes/light.css><script type=module src=./page.js></script>",
    )
    .unwrap();
    fs::write(app.root.join("other.html"), "<p>other</p>").unwrap();
    fs::write(
      app.root.join("page.js"),
      "document.getElementById('theme').href = '/themes/dark.css';",
    )
    .unwrap();
    app.child = Some(
      app
        .launch("dev")
        .env("OMAPP_RUN_RELOADS", &reloads)
        .stdout(Stdio::null())
        .spawn()
        .unwrap(),
    );
    app.wait(1);
    let bundle = fs::read_to_string(app.directory.path().join("bundle.json")).unwrap();
    assert!(bundle.contains("sheet-themes/dark.css"), "{bundle}");
    fs::write(app.root.join("themes/dark.css"), "p{color:blue}").unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    let update = loop {
      let text = fs::read_to_string(&reloads).unwrap_or_default();
      if let Some(line) = text.lines().next().filter(|_| text.ends_with('\n')) {
        break serde_json::from_str::<serde_json::Value>(line).unwrap();
      }
      assert!(Instant::now() < deadline, "Expected an update");
      std::thread::sleep(Duration::from_millis(25));
    };
    assert!(
      update["files"]["sheet-themes/dark.css"].is_array(),
      "{update}"
    );
    for page in ["index.html", "other.html"] {
      let sheets = &update["pages"][page];
      assert_eq!(sheets[0][0], "sheet-themes/dark.css", "{update}");
      assert!(sheets[0][1].as_str().unwrap().contains("blue"), "{update}");
    }
    assert_eq!(app.launches().lines().count(), 1);
  }

  #[test]
  fn the_bundle_pipe_keeps_descriptors_that_the_cli_inherited() {
    let app = App::new();
    fs::write(
      app.directory.path().join("runtime"),
      "#!/bin/sh\nfd=${1#--bundle-fd=}; shift\nhead -n 1 <&$fd > \"$OMAPP_RUN_BUNDLE\"\ncat <&3 >> \"$OMAPP_RUN_LOG\"\n",
    )
    .unwrap();
    fs::write(app.root.join("index.js"), "console.log(1);").unwrap();
    let inherited = app.directory.path().join("inherited");
    fs::write(&inherited, "inherited\n").unwrap();
    let command = app.launch("run");
    let status = Command::new("sh")
      .args(["-c", "exec 3<\"$0\"; exec \"$@\""])
      .arg(&inherited)
      .arg(command.get_program())
      .args(command.get_args())
      .envs(
        command
          .get_envs()
          .filter_map(|(key, value)| Some((key, value?))),
      )
      .current_dir(&app.root)
      .status()
      .unwrap();
    assert!(status.success());
    assert_eq!(app.launches(), "inherited\n");
    let bundle: omapp_runtime::bundle::Bundle =
      serde_json::from_slice(&fs::read(app.directory.path().join("bundle.json")).unwrap()).unwrap();
    assert!(bundle.files["app.js"].contains("console.log(1)"));
  }

  #[test]
  fn forked_children_of_preloads_find_their_code_after_changes() {
    let mut app = App::new();
    let reloads = app.directory.path().join("reloads");
    fs::write(
      app.directory.path().join("runtime"),
      "#!/bin/sh\nfd=${1#--bundle-fd=}; shift\nhead -n 1 <&$fd > \"$OMAPP_RUN_BUNDLE\"\nprintf '%s\\n' \"$OMAPP_DEV_BUNDLE\" >> \"$OMAPP_RUN_LOG\"\nexec cat <&$fd > \"$OMAPP_RUN_RELOADS\"\n",
    )
    .unwrap();
    fs::write(
      app.root.join("package.json"),
      r#"{"main":"index.js","preload":"preload.js"}"#,
    )
    .unwrap();
    fs::write(
      app.root.join("index.js"),
      "import {BrowserWindow} from 'electron'; new BrowserWindow().loadFile('index.html');",
    )
    .unwrap();
    fs::write(app.root.join("index.html"), "<p>page</p>").unwrap();
    fs::write(
      app.root.join("preload.js"),
      "import {fork} from 'node:child_process'; fork(import.meta.resolve('./child.js'));",
    )
    .unwrap();
    fs::write(app.root.join("child.js"), "console.log('child 1');").unwrap();
    let output = app
      .launch("run")
      .env("OMAPP_RUN_RELOADS", &reloads)
      .output()
      .unwrap();
    assert!(
      output.status.success(),
      "{}",
      String::from_utf8_lossy(&output.stderr)
    );
    let bundle: omapp_runtime::bundle::Bundle =
      serde_json::from_slice(&fs::read(app.directory.path().join("bundle.json")).unwrap()).unwrap();
    let scripts: Vec<String> = serde_json::from_str(&bundle.files["processes.json"]).unwrap();
    assert!(
      scripts
        .iter()
        .any(|name| bundle.files[name].contains("child 1"))
    );
    fs::remove_file(app.directory.path().join("launches")).unwrap();
    app.child = Some(
      app
        .launch("dev")
        .env("OMAPP_RUN_RELOADS", &reloads)
        .stdout(Stdio::null())
        .spawn()
        .unwrap(),
    );
    app.wait(1);
    let path = PathBuf::from(app.launches().trim());
    let has = |text: &str| {
      let deadline = Instant::now() + Duration::from_secs(60);
      loop {
        let found = fs::read(&path)
          .ok()
          .and_then(|bytes| serde_json::from_slice::<omapp_runtime::bundle::Bundle>(&bytes).ok())
          .is_some_and(|bundle| bundle.files.values().any(|code| code.contains(text)));
        if found {
          return;
        }
        assert!(
          Instant::now() < deadline,
          "Expected {text} in the dev bundle"
        );
        std::thread::sleep(Duration::from_millis(25));
      }
    };
    has("child 1");
    fs::write(app.root.join("child.js"), "console.log('child 2');").unwrap();
    has("child 2");
    assert_eq!(app.launches().lines().count(), 1);
  }

  #[test]
  fn watch_restarts_an_app_whose_update_does_not_fit() {
    let mut app = App::new();
    fs::write(
      app.directory.path().join("runtime"),
      "#!/bin/sh\nfd=${1#--bundle-fd=}; shift\nhead -n 1 <&$fd > \"$OMAPP_RUN_BUNDLE\"\nprintf '%s\\n' \"$*\" >> \"$OMAPP_RUN_LOG\"\n[ -f \"$OMAPP_RUN_BUNDLE.once\" ] && exec cat <&$fd > /dev/null\ntouch \"$OMAPP_RUN_BUNDLE.once\"\nhead -n 1 <&$fd > /dev/null\nexit 75\n",
    )
    .unwrap();
    let main =
      "import {BrowserWindow} from 'electron'; new BrowserWindow().loadFile('index.html');";
    fs::write(app.root.join("index.js"), main).unwrap();
    fs::write(
      app.root.join("index.html"),
      "<script type=module src=./page.js></script>",
    )
    .unwrap();
    fs::write(app.root.join("page.js"), "console.log('page 1');").unwrap();
    app.child = Some(
      app
        .launch("dev")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap(),
    );
    app.wait(1);
    fs::write(app.root.join("page.js"), "console.log('page 2');").unwrap();
    app.wait(2);
    let bundle: omapp_runtime::bundle::Bundle =
      serde_json::from_slice(&fs::read(app.directory.path().join("bundle.json")).unwrap()).unwrap();
    assert!(bundle.files.values().any(|code| code.contains("page 2")));
  }

  #[test]
  fn watch_reloads_pages_that_read_the_text_of_a_changed_css_module() {
    let mut app = App::new();
    let reloads = app.directory.path().join("reloads");
    fs::write(
      app.directory.path().join("runtime"),
      "#!/bin/sh\nfd=${1#--bundle-fd=}; shift\nhead -n 1 <&$fd > \"$OMAPP_RUN_BUNDLE\"\nprintf '%s\\n' \"$*\" >> \"$OMAPP_RUN_LOG\"\nexec cat <&$fd > \"$OMAPP_RUN_RELOADS\"\n",
    )
    .unwrap();
    fs::write(
      app.root.join("index.js"),
      "import {BrowserWindow} from 'electron'; new BrowserWindow().loadFile('index.html');",
    )
    .unwrap();
    fs::write(
      app.root.join("index.html"),
      "<script type=module src=./page.js></script>",
    )
    .unwrap();
    fs::write(app.root.join("a.css"), "p{color:red}").unwrap();
    fs::write(app.root.join("b.css"), "b{color:red}").unwrap();
    fs::write(
      app.root.join("page.js"),
      "import './a.css'; import text from './b.css'; new CSSStyleSheet().replaceSync(text);",
    )
    .unwrap();
    app.child = Some(
      app
        .launch("dev")
        .env("OMAPP_RUN_RELOADS", &reloads)
        .stdout(Stdio::null())
        .spawn()
        .unwrap(),
    );
    app.wait(1);
    let mut count = 0;
    let mut next = |file: &str, text: &str| {
      fs::write(app.root.join(file), text).unwrap();
      count += 1;
      let deadline = Instant::now() + Duration::from_secs(60);
      loop {
        let text = fs::read_to_string(&reloads).unwrap_or_default();
        if text.ends_with('\n')
          && let Some(line) = text.lines().nth(count - 1)
        {
          break serde_json::from_str::<serde_json::Value>(line).unwrap()["pages"]["index.html"]
            .clone();
        }
        assert!(Instant::now() < deadline, "Expected update {count}");
        std::thread::sleep(Duration::from_millis(25));
      }
    };
    assert!(next("a.css", "p{color:blue}").is_array());
    assert_eq!(next("b.css", "b{color:blue}"), "reload");
  }

  #[test]
  fn watch_does_not_restart_an_app_that_exits_with_75_by_itself() {
    let mut app = App::new();
    fs::write(
      app.directory.path().join("runtime"),
      "#!/bin/sh\nfd=${1#--bundle-fd=}; shift\nhead -n 1 <&$fd > \"$OMAPP_RUN_BUNDLE\"\nprintf '%s\\n' \"$*\" >> \"$OMAPP_RUN_LOG\"\n[ -z \"$OMAPP_RUN_SIGNAL\" ] || kill -$OMAPP_RUN_SIGNAL $$\nexit 75\n",
    )
    .unwrap();
    fs::write(app.root.join("index.js"), "console.log(1);").unwrap();
    app.dev(&[]);
    app.wait(1);
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(app.launches().lines().count(), 1);
  }

  #[test]
  fn dev_reads_the_terminal_on_stdin() {
    let mut app = App::new();
    fs::write(
      app.directory.path().join("runtime"),
      "#!/bin/sh\nfd=${1#--bundle-fd=}; shift\nhead -n 1 <&$fd > \"$OMAPP_RUN_BUNDLE\"\nread line\nprintf '%s\\n' \"$line\" >> \"$OMAPP_RUN_LOG\"\n",
    )
    .unwrap();
    fs::write(app.root.join("index.js"), "console.log(1);").unwrap();
    let mut child = app
      .launch("dev")
      .stdin(Stdio::piped())
      .stdout(Stdio::null())
      .spawn()
      .unwrap();
    child.stdin.take().unwrap().write_all(b"hello\n").unwrap();
    app.child = Some(child);
    app.wait(1);
    assert_eq!(app.launches(), "hello\n");
    let bundle: omapp_runtime::bundle::Bundle =
      serde_json::from_slice(&fs::read(app.directory.path().join("bundle.json")).unwrap()).unwrap();
    assert!(bundle.files["app.js"].contains("console.log(1)"));
  }

  #[test]
  fn watch_waits_for_a_fix_when_the_first_build_fails() {
    let mut app = App::new();
    let entry = app.root.join("index.js");
    fs::write(&entry, "invalid javascript !!!").unwrap();
    app.child = Some(
      app
        .launch("dev")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap(),
    );
    std::thread::sleep(Duration::from_millis(600));
    assert!(app.child.as_mut().unwrap().try_wait().unwrap().is_none());
    assert_eq!(app.launches(), "");
    fs::write(&entry, "console.log(1);").unwrap();
    app.wait(1);
  }

  #[test]
  fn interrupt_stops_a_runtime_that_does_not_read_the_bundle() {
    let mut app = App::new();
    fs::write(
      app.directory.path().join("runtime"),
      "#!/bin/sh\nprintf '%s\\n' \"$$\" >> \"$OMAPP_RUN_LOG\"\nexec sleep 30\n",
    )
    .unwrap();
    fs::write(
      app.root.join("index.js"),
      format!("console.log({:?});", "large bundle".repeat(16384)),
    )
    .unwrap();
    app.dev(&[]);
    app.wait(1);
    assert_eq!(app.stop().unwrap().code(), Some(130));
  }

  #[test]
  fn the_node_launcher_passes_termination_to_the_cli() {
    use std::io::Read;

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let bin = root.join("omapp/bin");
    fs::create_dir_all(&bin).unwrap();
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packages/omapp/bin");
    for name in ["cli.mjs", "omapp.mjs"] {
      fs::copy(source.join(name), bin.join(name)).unwrap();
    }
    // Stand in for the native CLI with a script that reports each signal by its exit code.
    let platform = Command::new("node")
      .args(["-p", "`${process.platform}-${process.arch}`"])
      .output()
      .unwrap();
    assert!(platform.status.success());
    let package = root
      .join("node_modules/@omapp")
      .join(String::from_utf8(platform.stdout).unwrap().trim());
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join("package.json"), r#"{"exports":"./index.mjs"}"#).unwrap();
    fs::write(package.join("index.mjs"), "export default process.execPath").unwrap();
    let cli = root.join("cli.mjs");
    fs::write(
      &cli,
      r#"
        process.on('SIGTERM', () => process.exit(7))
        process.on('SIGHUP', () => process.exit(8))
        setTimeout(() => process.exit(9), 10000)
        process.stdout.write('ready')
      "#,
    )
    .unwrap();
    for (signal, code) in [(libc::SIGTERM, 7), (libc::SIGHUP, 8)] {
      let mut child = Command::new("node")
        .arg(bin.join("omapp.mjs"))
        .arg(&cli)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
      let mut ready = [0; 5];
      child.stdout.take().unwrap().read_exact(&mut ready).unwrap();
      assert_eq!(&ready, b"ready");
      assert_eq!(unsafe { libc::kill(child.id() as i32, signal) }, 0);
      assert_eq!(child.wait().unwrap().code(), Some(code));
    }
  }

  #[test]
  fn only_dev_restarts_the_app_and_interrupt_stops_children() {
    for mode in ["run", "dev"] {
      let mut app = App::new();
      fs::write(
                app.directory.path().join("runtime"),
                "#!/bin/sh\nfd=${1#--bundle-fd=}; shift\nhead -n 1 <&$fd > \"$OMAPP_RUN_BUNDLE\"\nprintf '%s\\n' \"$$\" >> \"$OMAPP_RUN_LOG\"\nexec sleep 30\n",
            )
            .unwrap();
      let entry = app.root.join("index.js");
      fs::write(&entry, "console.log(1);").unwrap();
      app.child = Some(app.launch(mode).stdout(Stdio::null()).spawn().unwrap());
      app.wait(1);
      fs::write(&entry, "console.log(2);").unwrap();
      if mode == "dev" {
        app.wait(2);
      } else {
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(app.launches().lines().count(), 1);
      }
      assert_eq!(app.stop().unwrap().code(), Some(130));
      for pid in app.launches().lines() {
        assert!(
          !Command::new("kill")
            .args(["-0", pid])
            .output()
            .unwrap()
            .status
            .success(),
          "App process {pid} is still running"
        );
      }
    }
  }

  #[test]
  fn restarts_and_stops_end_the_processes_that_the_app_started() {
    let mut app = App::new();
    fs::write(
      app.directory.path().join("runtime"),
      "#!/bin/sh\nfd=${1#--bundle-fd=}; shift\nhead -n 1 <&$fd > \"$OMAPP_RUN_BUNDLE\"\nsleep 30 &\nprintf '%s\\n' \"$!\" >> \"$OMAPP_RUN_LOG\"\nexec sleep 30\n",
    )
    .unwrap();
    let entry = app.root.join("index.js");
    fs::write(&entry, "console.log(1);").unwrap();
    app.dev(&[]);
    app.wait(1);
    let alive = |pid: &str| {
      Command::new("kill")
        .args(["-0", pid])
        .output()
        .unwrap()
        .status
        .success()
    };
    let first = app.launches().trim().to_owned();
    assert!(alive(&first));
    fs::write(&entry, "console.log(2);").unwrap();
    app.wait(2);
    assert!(
      !alive(&first),
      "Process {first} of the first app is still running"
    );
    assert_eq!(app.stop().unwrap().code(), Some(130));
    for pid in app.launches().lines() {
      assert!(!alive(pid), "Process {pid} is still running");
    }
  }
}
