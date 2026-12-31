use std::{fs, path::Path, process::Command};

fn binary(platform: &str, arch: &str) -> Vec<u8> {
  match platform {
    "macos" => {
      let mut bytes = vec![0; 32];
      bytes[..4].copy_from_slice(&0xfeed_facfu32.to_le_bytes());
      bytes[4..8].copy_from_slice(
        &(if arch == "arm64" {
          0x0100_000cu32
        } else {
          0x0100_0007u32
        })
        .to_le_bytes(),
      );
      bytes[12..16].copy_from_slice(&2u32.to_le_bytes());
      bytes
    }
    "linux" => {
      let mut bytes = vec![0; 64];
      bytes[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
      bytes[16..18].copy_from_slice(&2u16.to_le_bytes());
      bytes[18..20].copy_from_slice(&(if arch == "arm64" { 183u16 } else { 62u16 }).to_le_bytes());
      bytes[20..24].copy_from_slice(&1u32.to_le_bytes());
      bytes[52..54].copy_from_slice(&64u16.to_le_bytes());
      bytes
    }
    "windows" => {
      let mut bytes = vec![0; 512];
      bytes[..2].copy_from_slice(b"MZ");
      bytes[60..64].copy_from_slice(&128u32.to_le_bytes());
      bytes[128..132].copy_from_slice(b"PE\0\0");
      bytes[132..134].copy_from_slice(
        &(if arch == "arm64" {
          0xaa64u16
        } else {
          0x8664u16
        })
        .to_le_bytes(),
      );
      bytes[148..150].copy_from_slice(&240u16.to_le_bytes());
      bytes[150..152].copy_from_slice(&2u16.to_le_bytes());
      bytes[152..154].copy_from_slice(&0x20bu16.to_le_bytes());
      // One section, the alignments and the header size, so the build can add the resources.
      bytes[134..136].copy_from_slice(&1u16.to_le_bytes());
      bytes[184..188].copy_from_slice(&0x1000u32.to_le_bytes());
      bytes[188..192].copy_from_slice(&512u32.to_le_bytes());
      bytes[212..216].copy_from_slice(&512u32.to_le_bytes());
      bytes[392..397].copy_from_slice(b".text");
      bytes[400..404].copy_from_slice(&16u32.to_le_bytes());
      bytes[404..408].copy_from_slice(&0x1000u32.to_le_bytes());
      bytes
    }
    _ => unreachable!(),
  }
}

fn omapp(entry: &Path, runtime: &Path) -> Command {
  let mut command = Command::new(env!("CARGO_BIN_EXE_omapp"));
  command
    .arg("build")
    .arg(entry)
    .env("OMAPP_RUNTIME", runtime);
  command
}

#[test]
fn resolves_default_entries_with_build_options() {
  let dir = tempfile::tempdir().unwrap();
  let runtime = dir.path().join("runtime");
  let out = dir.path().join("output");
  fs::write(&runtime, binary("windows", "x64")).unwrap();
  fs::write(dir.path().join("index.js"), "invalid javascript !!!").unwrap();
  let mut command = Command::new(env!("CARGO_BIN_EXE_omapp"));
  command
    .args([
      "build",
      "--platform",
      "windows",
      "--arch",
      "x64",
      "--out-dir",
    ])
    .arg(&out)
    .current_dir(dir.path())
    .env("OMAPP_RUNTIME", &runtime);
  for (entry, source) in [
    (
      "index.ts",
      "const answer: number = 42; console.log(answer);",
    ),
    ("index.js", "console.log(42);"),
  ] {
    fs::write(dir.path().join(entry), source).unwrap();
    let result = command.output().unwrap();
    assert!(
      result.status.success(),
      "{}",
      String::from_utf8_lossy(&result.stderr)
    );
    let main = omapp_runtime::bundle::read(&out).unwrap().main.unwrap();
    assert!(std::str::from_utf8(&main).unwrap().contains("42"));
    fs::remove_file(dir.path().join(entry)).unwrap();
  }
}

#[test]
fn a_main_in_a_folder_builds_next_to_package_json() {
  let dir = tempfile::tempdir().unwrap();
  let runtime = dir.path().join("runtime");
  fs::write(&runtime, binary("windows", "x64")).unwrap();
  fs::create_dir(dir.path().join("src")).unwrap();
  fs::write(dir.path().join("src/main.js"), "console.log(42);").unwrap();
  fs::write(dir.path().join("package.json"), r#"{"main":"src/main.js"}"#).unwrap();
  let result = Command::new(env!("CARGO_BIN_EXE_omapp"))
    .args(["build", "--target", "windows-x64"])
    .current_dir(dir.path())
    .env("OMAPP_RUNTIME", &runtime)
    .output()
    .unwrap();
  assert!(
    result.status.success(),
    "{}",
    String::from_utf8_lossy(&result.stderr)
  );
  assert!(omapp_runtime::bundle::read(&dir.path().join("dist/windows-x64")).is_ok());
  assert!(!dir.path().join("src/dist").exists());
}

#[cfg(unix)]
#[test]
fn build_ignores_non_unicode_environment_variables() {
  use std::os::unix::ffi::OsStrExt;

  let dir = tempfile::tempdir().unwrap();
  let runtime = dir.path().join("runtime");
  let entry = dir.path().join("main.js");
  fs::write(&runtime, binary("windows", "x64")).unwrap();
  fs::write(&entry, "console.log(import.meta.env)").unwrap();
  let result = omapp(&entry, &runtime)
    .args(["--target", "windows-x64"])
    .env("PUBLIC_TEST_VALID", "keep-this-value")
    .env(
      "PUBLIC_TEST_INVALID",
      std::ffi::OsStr::from_bytes(b"bad\xff"),
    )
    .env(
      std::ffi::OsStr::from_bytes(b"VITE_TEST_\xff"),
      "skip-this-value",
    )
    .output()
    .unwrap();
  assert!(
    result.status.success(),
    "{}",
    String::from_utf8_lossy(&result.stderr)
  );
  let bundle = omapp_runtime::bundle::read(&dir.path().join("dist/windows-x64")).unwrap();
  let main = std::str::from_utf8(bundle.main.as_ref().unwrap()).unwrap();
  assert!(main.contains("keep-this-value"));
  assert!(!main.contains("PUBLIC_TEST_INVALID") && !main.contains("skip-this-value"));
}

#[test]
fn bundles_electron_pages_and_rejects_unsupported_exports() {
  let dir = tempfile::tempdir().unwrap();
  let runtime = dir.path().join("runtime");
  let out = dir.path().join("output");
  fs::write(&runtime, binary("windows", "x64")).unwrap();
  fs::write(dir.path().join("styles.css"), "p { color: #123456 }").unwrap();
  fs::write(
    dir.path().join("renderer.js"),
    "document.querySelector('p').textContent = 'renderer';",
  )
  .unwrap();
  fs::write(
    dir.path().join("index.html"),
    "<link rel='stylesheet' href='styles.css'><p>x</p><script src='./renderer.js'></script>",
  )
  .unwrap();
  let entry = dir.path().join("main.js");
  let build = || {
    omapp(&entry, &runtime)
      .args(["--platform", "windows", "--arch", "x64", "--out-dir"])
      .arg(&out)
      .output()
      .unwrap()
  };
  fs::write(&entry, "import {app, BrowserWindow} from 'electron'; app.whenReady().then(() => new BrowserWindow().loadFile('index.html'));").unwrap();
  let result = build();
  assert!(
    result.status.success(),
    "{}",
    String::from_utf8_lossy(&result.stderr)
  );
  let bundle = omapp_runtime::bundle::read(&out).unwrap();
  let main = bundle.main.unwrap();
  assert!(
    std::str::from_utf8(&main)
      .unwrap()
      .contains("app:///index.html")
  );
  let doc = &omapp_runtime::bundle::unpack_page(&bundle.pages["index.html"]).unwrap();
  let p = doc.nodes.iter().position(|node| node.tag == "p").unwrap();
  assert_eq!(
    omapp_runtime::style::styles(doc, 800., 600.)[p]["color"],
    "#123456"
  );
  assert!(doc.serialize(0).contains("app:///script-"));
  fs::write(&entry, "import {app, netLog} from 'electron'; app.quit();").unwrap();
  let result = build();
  assert!(!result.status.success());
  assert!(String::from_utf8_lossy(&result.stderr).contains("electron.netLog is not supported"));
}

#[test]
fn packages_every_platform_and_arch_with_matching_libraries() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("app.ts");
  let runtime = dir.path().join("runtime");
  fs::write(&entry, "const answer: number = 42; console.log(answer);").unwrap();
  fs::write(
    dir.path().join("package.json"),
    r#"{"name":"Tea","productName":"Tea App","files":["asset.txt"],"features":["terminal"]}"#,
  )
  .unwrap();
  fs::write(dir.path().join("asset.txt"), "asset").unwrap();
  fs::write(dir.path().join("Ghostty.LICENSE"), "library license").unwrap();
  for platform in ["macos", "linux", "windows"] {
    for arch in ["x64", "arm64"] {
      let native = binary(platform, arch);
      let library = omapp_runtime::terminal::library_name(platform);
      fs::write(&runtime, &native).unwrap();
      fs::write(dir.path().join(library), &native).unwrap();
      let result = omapp(&entry, &runtime)
        .args(["--platform", platform, "--arch", arch])
        .output()
        .unwrap();
      assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
      );
      let out = dir.path().join(format!("dist/{platform}-{arch}"));
      let executable = match platform {
        "macos" => "Tea App.app/Contents/MacOS/Tea",
        "windows" => "Tea.exe",
        _ => "Tea",
      };
      let resources = if platform == "macos" {
        "Tea App.app/Contents/Resources/"
      } else {
        ""
      };
      let built = fs::read(out.join(executable)).unwrap();
      if platform == "windows" {
        // The build writes the version info into the resources of the executable.
        let name: Vec<u8> = "Tea App"
          .encode_utf16()
          .flat_map(u16::to_le_bytes)
          .collect();
        assert!(built.starts_with(&native[..132]));
        assert!(built.windows(name.len()).any(|part| part == name));
      } else {
        assert_eq!(built, native);
      }
      let libraries = if platform == "macos" {
        "Tea App.app/Contents/Frameworks/"
      } else {
        ""
      };
      assert_eq!(
        fs::read(out.join(format!("{libraries}{library}"))).unwrap(),
        native
      );
      assert_eq!(
        fs::read(out.join(format!("{resources}Ghostty.LICENSE"))).unwrap(),
        b"library license"
      );
      assert_eq!(
        fs::read(out.join(format!("{resources}asset.txt"))).unwrap(),
        b"asset"
      );
      assert!(out.join(format!("{resources}app.bundle")).is_file());
      assert!(omapp_runtime::bundle::read(&out).unwrap().main.is_some());
      assert_eq!(
        out.join("Tea App.app/Contents/Info.plist").is_file(),
        platform == "macos"
      );
      // Only a Windows host writes a zip, to keep the executable mode.
      assert_eq!(
        out.join("Tea App.zip").is_file(),
        cfg!(windows) && platform != "windows"
      );
      #[cfg(unix)]
      if platform != "windows" {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
          fs::metadata(out.join(executable))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
          0o755
        );
      }
    }
  }
}

#[test]
fn rejects_wrong_runtime_addon_and_windows_names_without_replacing_output() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("app.js");
  // Not beside the entry: the library and the app file with its name would be one file on macOS and Windows.
  fs::create_dir(dir.path().join("bin")).unwrap();
  let runtime = dir.path().join("bin/runtime");
  let out = dir.path().join("output");
  fs::write(&entry, "console.log('hello');").unwrap();
  fs::write(&runtime, binary("windows", "x64")).unwrap();
  let mut command = omapp(&entry, &runtime);
  command
    .args(["--platform", "windows", "--arch", "x64", "--out-dir"])
    .arg(&out);
  assert!(command.output().unwrap().status.success());
  fs::write(out.join("keep.txt"), "keep").unwrap();
  for (platform, arch) in [("macos", "x64"), ("windows", "arm64"), ("linux", "x64")] {
    fs::write(&runtime, binary(platform, arch)).unwrap();
    let result = command.output().unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("does not match windows-x64"));
    assert_eq!(fs::read(out.join("keep.txt")).unwrap(), b"keep");
  }
  fs::write(&runtime, binary("windows", "x64")).unwrap();
  fs::write(
    &entry,
    "import addon from './addon.node'; console.log(addon);",
  )
  .unwrap();
  fs::write(dir.path().join("addon.node"), binary("macos", "x64")).unwrap();
  let result = command.output().unwrap();
  assert!(!result.status.success());
  assert!(String::from_utf8_lossy(&result.stderr).contains("Native addon does not match"));
  fs::write(&entry, "console.log('hello');").unwrap();
  for package in [
    r#"{"name":"CON"}"#,
    r#"{"name":"App","productName":"LPT1.zip"}"#,
  ] {
    fs::write(dir.path().join("package.json"), package).unwrap();
    let result = command.output().unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("Invalid Windows filename"));
  }
  let library = omapp_runtime::terminal::library_name("windows");
  fs::write(runtime.with_file_name(library), binary("windows", "x64")).unwrap();
  fs::write(runtime.with_file_name("Ghostty.LICENSE"), "library license").unwrap();
  let conflict = library.to_ascii_uppercase();
  fs::write(dir.path().join(&conflict), "conflict").unwrap();
  fs::write(
    dir.path().join("package.json"),
    format!(r#"{{"files":["{conflict}"],"features":["terminal"]}}"#),
  )
  .unwrap();
  let result = command.output().unwrap();
  assert!(!result.status.success());
  assert!(String::from_utf8_lossy(&result.stderr).contains("conflicts with a build file"));
  assert_eq!(fs::read(out.join("keep.txt")).unwrap(), b"keep");
}

#[test]
fn requires_matching_libraries_without_replacing_output() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("app.js");
  let runtime = dir.path().join("runtime");
  let name = omapp_runtime::terminal::library_name("macos");
  let library = dir.path().join(name);
  let native = binary("macos", "arm64");
  fs::write(&entry, "console.log('hello');").unwrap();
  fs::write(
    dir.path().join("package.json"),
    r#"{"features":["terminal"]}"#,
  )
  .unwrap();
  fs::write(&runtime, &native).unwrap();
  fs::write(&library, &native).unwrap();
  fs::write(dir.path().join("Ghostty.LICENSE"), "library license").unwrap();
  let mut command = omapp(&entry, &runtime);
  command.args(["--platform", "macos", "--arch", "arm64"]);
  let result = command.output().unwrap();
  assert!(
    result.status.success(),
    "{}",
    String::from_utf8_lossy(&result.stderr)
  );
  let shipped = dir
    .path()
    .join("dist/macos-arm64/App.app/Contents/Frameworks")
    .join(name);
  assert_eq!(fs::read(&shipped).unwrap(), native);
  fs::write(&library, binary("macos", "x64")).unwrap();
  let result = command.output().unwrap();
  assert!(!result.status.success());
  assert!(String::from_utf8_lossy(&result.stderr).contains("needs the terminal library"));
  assert_eq!(fs::read(&shipped).unwrap(), native);
  fs::remove_file(&library).unwrap();
  let result = command.output().unwrap();
  assert!(!result.status.success());
  assert!(String::from_utf8_lossy(&result.stderr).contains("needs the terminal library"));
  assert_eq!(fs::read(&shipped).unwrap(), native);
}

#[test]
fn rejects_invalid_options_and_missing_target_runtime() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("app.js");
  let runtime = dir.path().join("runtime");
  fs::write(&entry, "").unwrap();
  for (args, error) in [
    (vec!["--arch", "ia32"], "Unsupported architecture"),
    (vec!["--platform", "android"], "Unsupported platform"),
    (vec!["--arch"], "Expected architecture"),
    (vec!["--platform"], "Expected platform"),
    (vec!["--target", "linux"], "Invalid target linux"),
    (vec!["--target", "linux-ia32"], "Unsupported architecture"),
  ] {
    let result = omapp(&entry, &runtime).args(args).output().unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains(error));
  }
  let platform = if cfg!(target_os = "macos") {
    "windows"
  } else {
    "macos"
  };
  let registry = url::Url::from_directory_path(dir.path().canonicalize().unwrap()).unwrap();
  let result = omapp(&entry, &runtime)
    .args(["--platform", platform])
    .env_remove("OMAPP_RUNTIME")
    .env("OMAPP_NPM_REGISTRY", registry.as_str())
    .env("HOME", dir.path())
    .env("XDG_CACHE_HOME", dir.path())
    .env("LOCALAPPDATA", dir.path())
    .output()
    .unwrap();
  assert!(!result.status.success());
  assert!(String::from_utf8_lossy(&result.stderr).contains("Cannot read"));
  fs::write(dir.path().join("main.rs"), "fn main() {}").unwrap();
  fs::write(
    dir.path().join("package.json"),
    r#"{"name":"rusty","type":"rust","main":"main.rs"}"#,
  )
  .unwrap();
  let result = omapp(&dir.path().join("main.rs"), &runtime)
    .args(["--platform", platform])
    .output()
    .unwrap();
  assert!(!result.status.success());
  assert!(
    String::from_utf8_lossy(&result.stderr).contains("A Rust app can't be built for"),
    "{}",
    String::from_utf8_lossy(&result.stderr)
  );
}

#[test]
fn target_fetches_the_runtime_package_of_the_platform_from_the_registry() {
  use base64::Engine;
  use sha2::Digest;
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  let entry = root.join("app.js");
  fs::write(&entry, "console.log(1);").unwrap();
  fs::write(
    root.join("package.json"),
    r#"{"name":"tea","features":["terminal"]}"#,
  )
  .unwrap();
  let registry = root.join("registry");
  // Warning: the build fetches the runtime only for a platform that is not the one of this machine.
  let (platform, os, runtime, app) = if cfg!(target_os = "linux") {
    ("windows", "win32", "omapp-runtime.exe", "tea.exe")
  } else {
    ("linux", "linux", "omapp-runtime", "tea")
  };
  let library = omapp_runtime::terminal::library_name(platform);
  for (arch, valid) in [("x64", true), ("arm64", false)] {
    let package = root.join(format!("pack-{arch}/package"));
    fs::create_dir_all(package.join("bin")).unwrap();
    fs::write(
      package.join("package.json"),
      format!(r#"{{"name":"@omapp/{os}-{arch}"}}"#),
    )
    .unwrap();
    for name in [runtime, library] {
      fs::write(package.join("bin").join(name), binary(platform, arch)).unwrap();
    }
    fs::write(package.join("bin/Ghostty.LICENSE"), "library license").unwrap();
    let tarball = root.join(format!("{os}-{arch}.tgz"));
    assert!(
      Command::new("tar")
        .arg("-czf")
        .arg(&tarball)
        .arg("-C")
        .arg(package.parent().unwrap())
        .arg("package")
        .status()
        .unwrap()
        .success()
    );
    let bytes = fs::read(&tarball).unwrap();
    let hash = if valid { bytes.as_slice() } else { b"other" };
    let integrity = format!(
      "sha512-{}",
      base64::engine::general_purpose::STANDARD.encode(sha2::Sha512::digest(hash))
    );
    fs::create_dir_all(registry.join("@omapp")).unwrap();
    fs::write(
      registry.join(format!("@omapp/{os}-{arch}")),
      serde_json::json!({"versions": {env!("CARGO_PKG_VERSION"): {"dist": {
        "tarball": url::Url::from_file_path(&tarball).unwrap().as_str(),
        "integrity": integrity,
      }}}})
      .to_string(),
    )
    .unwrap();
  }
  let build = |arch: &str| {
    Command::new(env!("CARGO_BIN_EXE_omapp"))
      .args([
        "build",
        entry.to_str().unwrap(),
        "--target",
        &format!("{platform}-{arch}"),
      ])
      .env_remove("OMAPP_RUNTIME")
      .env(
        "OMAPP_NPM_REGISTRY",
        url::Url::from_directory_path(&registry).unwrap().as_str(),
      )
      .env("HOME", &root)
      .env("XDG_CACHE_HOME", &root)
      .env("LOCALAPPDATA", &root)
      .output()
      .unwrap()
  };
  let result = build("x64");
  assert!(
    result.status.success(),
    "{}",
    String::from_utf8_lossy(&result.stderr)
  );
  let out = root.join(format!("dist/{platform}-x64"));
  // The build writes the version info into the resources of a Windows executable.
  let (built, native) = (fs::read(out.join(app)).unwrap(), binary(platform, "x64"));
  assert!(if platform == "windows" {
    built.starts_with(&native[..132])
  } else {
    built == native
  });
  assert_eq!(fs::read(out.join(library)).unwrap(), native);
  let result = build("arm64");
  assert!(!result.status.success());
  assert!(
    String::from_utf8_lossy(&result.stderr).contains("does not match the integrity"),
    "{}",
    String::from_utf8_lossy(&result.stderr)
  );
  // The next build takes the package from the cache.
  fs::remove_dir_all(&registry).unwrap();
  assert!(build("x64").status.success());
}

#[test]
fn accepts_universal_macos_runtimes_and_target_aliases() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("app.js");
  let runtime = dir.path().join("runtime");
  fs::write(&entry, "").unwrap();
  let mut fat = vec![0; 64];
  fat[..4].copy_from_slice(&0xcafe_babeu32.to_be_bytes());
  fat[4..8].copy_from_slice(&2u32.to_be_bytes());
  for (index, (arch, cpu)) in [("x64", 0x0100_0007u32), ("arm64", 0x0100_000cu32)]
    .into_iter()
    .enumerate()
  {
    let start = 8 + index * 20;
    fat[start..start + 4].copy_from_slice(&cpu.to_be_bytes());
    fat[start + 8..start + 12].copy_from_slice(&(64 + index as u32 * 32).to_be_bytes());
    fat[start + 12..start + 16].copy_from_slice(&32u32.to_be_bytes());
    fat.extend(binary("macos", arch));
  }
  fs::write(&runtime, &fat).unwrap();
  for (alias, arch) in [("x86_64", "x64"), ("aarch64", "arm64")] {
    let result = omapp(&entry, &runtime)
      .args(["--platform", "darwin", "--arch", alias])
      .output()
      .unwrap();
    assert!(
      result.status.success(),
      "{}",
      String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
      fs::read(
        dir
          .path()
          .join(format!("dist/macos-{arch}/App.app/Contents/MacOS/App"))
      )
      .unwrap(),
      fat
    );
  }
  fat[4..8].copy_from_slice(&1u32.to_be_bytes());
  fs::write(&runtime, &fat).unwrap();
  let result = omapp(&entry, &runtime)
    .args(["--platform", "macos", "--arch", "arm64"])
    .output()
    .unwrap();
  assert!(!result.status.success());
  assert!(String::from_utf8_lossy(&result.stderr).contains("has no arm64 binary"));
}

#[test]
fn analyze_prints_the_size_of_each_module_and_asset() {
  let dir = tempfile::tempdir().unwrap();
  let runtime = dir.path().join("runtime");
  fs::write(&runtime, binary("windows", "x64")).unwrap();
  let entry = dir.path().join("app.js");
  fs::write(
    &entry,
    "import { big } from './big.js'; import logo from './logo.png'; console.log(big(1), big(2), logo);",
  )
  .unwrap();
  fs::write(
    dir.path().join("big.js"),
    format!(
      "export function big(n) {{ return n + '{}' + n; }}",
      "x".repeat(5000)
    ),
  )
  .unwrap();
  fs::write(dir.path().join("logo.png"), vec![7; 3000]).unwrap();
  let output = omapp(&entry, &runtime)
    .args(["--platform", "windows", "--arch", "x64", "--analyze"])
    .output()
    .unwrap();
  let text = String::from_utf8_lossy(&output.stdout);
  assert!(
    output.status.success(),
    "{}",
    String::from_utf8_lossy(&output.stderr)
  );
  let size = |name: &str| -> u64 {
    text
      .lines()
      .find_map(|line| {
        let (size, file) = line.trim().split_once("  ")?;
        (file == name).then(|| size.parse().unwrap())
      })
      .unwrap_or_else(|| panic!("{name} is missing: {text}"))
  };
  assert!((5000..5100).contains(&size("big.js")), "{text}");
  assert_eq!(size("logo.png"), 3000);
  assert!(size("app.js") < 1000, "{text}");
  assert!(!dir.path().join("dist/windows-x64/app.js.map").exists());
}

#[cfg(unix)]
#[test]
fn rust_apps_build_with_the_crate_versions_of_the_workspace_lock() {
  use std::os::unix::fs::PermissionsExt;
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::create_dir(root.join("src")).unwrap();
  fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
  fs::write(root.join("index.html"), "<p>").unwrap();
  fs::write(
    root.join("package.json"),
    r#"{"name":"rusty","type":"rust","main":"src/main.rs"}"#,
  )
  .unwrap();
  // A Cargo that keeps the lock it got and fails.
  let cargo = root.join("cargo");
  fs::write(
    &cargo,
    "#!/bin/sh\ncp .apps/cargo/Cargo.lock seen.lock\nexit 1\n",
  )
  .unwrap();
  fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755)).unwrap();
  let sdk = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
  let runtime = root.join("runtime");
  fs::write(&runtime, "").unwrap();
  let result = omapp(&root.join("src/main.rs"), &runtime)
    .current_dir(&root)
    .env("CARGO", &cargo)
    .env("OMAPP_RUST_SDK", &sdk)
    .output()
    .unwrap();
  assert!(!result.status.success());
  assert_eq!(
    fs::read(root.join("seen.lock")).unwrap(),
    fs::read(sdk.join("Cargo.lock")).unwrap(),
    "{}",
    String::from_utf8_lossy(&result.stderr)
  );
}

#[cfg(unix)]
#[test]
fn rust_app_names_can_start_with_a_digit() {
  use std::os::unix::fs::PermissionsExt;
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path().canonicalize().unwrap();
  fs::write(root.join("main.rs"), "fn main() {}").unwrap();
  fs::write(
    root.join("package.json"),
    r#"{"name":"2048","type":"rust","main":"main.rs"}"#,
  )
  .unwrap();
  // A Cargo that only reads the manifest and fails.
  let cargo = root.join("cargo");
  fs::write(
    &cargo,
    format!(
      "#!/bin/sh\n'{}' metadata --format-version=1 --no-deps --manifest-path .apps/cargo/Cargo.toml > seen.json\nexit 1\n",
      env!("CARGO")
    ),
  )
  .unwrap();
  fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755)).unwrap();
  let runtime = root.join("runtime");
  fs::write(&runtime, "").unwrap();
  let result = omapp(&root.join("main.rs"), &runtime)
    .current_dir(&root)
    .env("CARGO", &cargo)
    .env(
      "OMAPP_RUST_SDK",
      Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
    )
    .output()
    .unwrap();
  assert!(!result.status.success());
  assert!(
    fs::read_to_string(root.join("seen.json"))
      .unwrap()
      .contains(r#""name":"app-2048""#),
    "{}",
    String::from_utf8_lossy(&result.stderr)
  );
}

#[test]
#[ignore = "builds the omapp crate with fat LTO, which takes minutes and needs crates.io or a full Cargo cache"]
fn builds_the_rust_example_with_cargo() {
  let dir = tempfile::tempdir().unwrap();
  let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rust-native");
  for name in [
    "package.json",
    "index.html",
    "settings.html",
    "style.css",
    "preload.ts",
    "trayTemplate.png",
    "src/main.rs",
  ] {
    fs::create_dir_all(dir.path().join(name).parent().unwrap()).unwrap();
    fs::copy(example.join(name), dir.path().join(name)).unwrap();
  }
  let platform = match std::env::consts::OS {
    "macos" => "macos",
    "windows" => "windows",
    _ => "linux",
  };
  let arch = if cfg!(target_arch = "aarch64") {
    "arm64"
  } else {
    "x64"
  };
  let runtime = dir.path().join("runtime");
  fs::write(&runtime, binary(platform, arch)).unwrap();
  let out = dir.path().join("output");
  let result = omapp(dir.path(), &runtime)
    .arg("--out-dir")
    .arg(&out)
    // Keep the build of the omapp crate for the next run.
    .env(
      "CARGO_TARGET_DIR",
      Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/rust-example"),
    )
    .output()
    .unwrap();
  assert!(
    result.status.success(),
    "{}",
    String::from_utf8_lossy(&result.stderr)
  );
  let executable = match platform {
    "macos" => "my-app.app/Contents/MacOS/my-app",
    "windows" => "my-app.exe",
    _ => "my-app",
  };
  assert!(fs::metadata(out.join(executable)).unwrap().len() > 1 << 20);
  let bundle = omapp_runtime::bundle::read(&out).unwrap();
  assert!(bundle.main.is_none());
  assert!(bundle.pages.contains_key("index.html") || bundle.files.contains_key("index.html"));
}

#[cfg(target_os = "macos")]
#[test]
fn signs_mac_apps_ad_hoc_with_nested_code_and_writes_a_dmg() {
  let dir = tempfile::tempdir().unwrap();
  let entry = dir.path().join("app.js");
  fs::write(&entry, "console.log(1);").unwrap();
  fs::write(
    dir.path().join("package.json"),
    r#"{"name":"tea","productName":"Tea","files":["helper"],"features":["terminal"]}"#,
  )
  .unwrap();
  // Real Mach-O files, which codesign can sign.
  let runtime = dir.path().join("runtime");
  fs::copy("/usr/bin/true", &runtime).unwrap();
  fs::copy("/usr/bin/true", dir.path().join("helper")).unwrap();
  let library = omapp_runtime::terminal::library_name("macos");
  fs::copy("/usr/bin/true", dir.path().join(library)).unwrap();
  fs::write(dir.path().join("Ghostty.LICENSE"), "library license").unwrap();
  let result = omapp(&entry, &runtime).arg("--dmg").output().unwrap();
  assert!(
    result.status.success(),
    "{}",
    String::from_utf8_lossy(&result.stderr)
  );
  let out = dir.path().join("dist");
  let app = out.join("Tea.app");
  let verify = Command::new("codesign")
    .args(["--verify", "--strict", "--deep"])
    .arg(&app)
    .output()
    .unwrap();
  assert!(
    verify.status.success(),
    "{}",
    String::from_utf8_lossy(&verify.stderr)
  );
  for path in [
    app.clone(),
    app.join("Contents/Resources/helper"),
    app.join("Contents/Frameworks").join(library),
  ] {
    let details = Command::new("codesign")
      .arg("-dv")
      .arg(&path)
      .output()
      .unwrap();
    assert!(
      String::from_utf8_lossy(&details.stderr).contains("Signature=adhoc"),
      "{}: {}",
      path.display(),
      String::from_utf8_lossy(&details.stderr)
    );
  }
  assert!(out.join("Tea.dmg").is_file());
  let result = omapp(&entry, &runtime)
    .args(["--notarize", "profile"])
    .output()
    .unwrap();
  assert!(!result.status.success());
  assert!(String::from_utf8_lossy(&result.stderr).contains("needs a signing identity"));
}
