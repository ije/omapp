use crate::build_target::BuildTarget;
use anyhow::Result;
use std::path::PathBuf;

pub fn run() -> Result<i32> {
  let os = std::env::consts::OS;
  let mut failed = false;
  let mut report = |state: Option<bool>, name: &str, detail: String| {
    failed |= state == Some(false);
    let mark = match state {
      Some(true) => "ok  ",
      Some(false) => "fail",
      None => "--  ",
    };
    println!("{mark}  {name}: {detail}");
  };
  // Loading a library also loads what it links to, so the error names a missing dependency or a too old OS.
  let load = |path: &std::path::Path| unsafe { libloading::Library::new(path) }.map(drop);

  let runtime = match std::env::var_os("OMAPP_RUNTIME") {
    Some(path) => PathBuf::from(path),
    None => std::env::current_exe()?
      .canonicalize()?
      .with_file_name(if os == "windows" {
        "omapp-runtime.exe"
      } else {
        "omapp-runtime"
      }),
  };
  let host = BuildTarget::new(os, std::env::consts::ARCH)?;
  match host.validate_binary(&runtime) {
    Ok(()) => report(Some(true), "runtime", runtime.display().to_string()),
    Err(error) => report(Some(false), "runtime", format!("{error:#}")),
  }
  let runtime = runtime.canonicalize().unwrap_or(runtime);
  match omapp_runtime::jsc::library_path(&runtime, os) {
    Ok(path) => match load(&path) {
      Ok(()) => report(Some(true), "JavaScriptCore", path.display().to_string()),
      Err(error) => report(Some(false), "JavaScriptCore", error.to_string()),
    },
    Err(error) => report(Some(false), "JavaScriptCore", format!("{error:#}")),
  }

  if os == "macos" {
    let version = std::process::Command::new("sw_vers")
      .arg("-productVersion")
      .output()
      .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
      .unwrap_or_default();
    let major: u32 = version
      .split('.')
      .next()
      .and_then(|major| major.parse().ok())
      .unwrap_or(0);
    // JavaScriptCore and FFmpeg are built for macOS 13.
    if major >= 13 {
      report(Some(true), "macOS", version);
    } else {
      report(
        Some(false),
        "macOS",
        format!("{version}; omapp needs macOS 13 or later"),
      );
    }
  }

  if os == "windows" {
    let run = |program: &str, args: &[&str]| {
      std::process::Command::new(program)
        .args(args)
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .unwrap_or_default()
    };
    // `ver` prints `Microsoft Windows [Version 10.0.19045.1234]`.
    let ver = run("cmd", &["/c", "ver"]);
    let version = ver
      .split_once("Version ")
      .map_or("", |(_, rest)| rest.trim().trim_end_matches(']'));
    let build: u32 = version
      .split('.')
      .nth(2)
      .and_then(|build| build.parse().ok())
      .unwrap_or(0);
    // JavaScriptCore links the ICU of Windows, and the one of Windows 10 is too old.
    if build >= 22000 {
      report(Some(true), "Windows", version.into());
    } else {
      report(
        Some(false),
        "Windows",
        format!("{version}; omapp needs Windows 11"),
      );
    }
    // The key of the Evergreen runtime, for the machine and for the user.
    let client = r"Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    let found = [
      r"HKLM\SOFTWARE\WOW6432Node",
      r"HKLM\SOFTWARE",
      r"HKCU\Software",
    ]
    .iter()
    .find_map(|root| {
      let text = run("reg", &["query", &format!(r"{root}\{client}"), "/v", "pv"]);
      let version = text.split_whitespace().last()?.to_owned();
      (version != "0.0.0.0" && version.contains('.')).then_some(version)
    });
    match found {
      Some(version) => report(Some(true), "WebView2", version),
      None => report(
        None,
        "WebView2",
        "missing, needed for <iframe> and browser views. Install the WebView2 Runtime".into(),
      ),
    }
  }

  let devtools = libloading::library_filename("OmaDevtools");
  let libraries = [
    ("omapp dev", devtools.to_str()),
    ("the webgpu feature", omapp_runtime::gpu::library_name(os)),
    (
      "the media feature",
      Some(omapp_runtime::player::library_name(os)),
    ),
    (
      "the media feature",
      Some(omapp_runtime::player::ffmpeg_name(os)),
    ),
    (
      "the terminal feature",
      Some(omapp_runtime::terminal::library_name(os)),
    ),
    (
      "the system web views",
      omapp_runtime::native::webview_library(os),
    ),
    (
      "omapp build --aot",
      Some(omapp_runtime::jsc::aot::engine_library(os)),
    ),
    (
      "omapp build --aot",
      Some(omapp_runtime::jsc::aot::compiler_library(os)),
    ),
    (
      "omapp build --aot",
      Some(omapp_runtime::jsc::aot::front_end_library(os)),
    ),
  ];
  for (user, name) in libraries {
    let Some(name) = name else { continue };
    let path = runtime.with_file_name(name);
    match path.is_file().then(|| load(&path)) {
      None => report(None, name, format!("missing, needed for {user}")),
      Some(Ok(())) => report(Some(true), name, format!("for {user}")),
      Some(Err(error)) => report(Some(false), name, error.to_string()),
    }
  }

  if os == "linux" {
    // The loader of the system names the first library that the runtime links to and the system lacks.
    let started = std::process::Command::new(&runtime)
      .args(["--check", "/omapp-doctor"])
      .output();
    if let Ok(output) = started {
      let error = String::from_utf8_lossy(&output.stderr);
      let line = error.lines().find(|line| line.contains("shared libraries"));
      match line {
        Some(line) => report(Some(false), "runtime start", line.to_owned()),
        None => report(
          Some(true),
          "runtime start",
          "all linked libraries load".into(),
        ),
      }
    }
    // The runtime uses packed relocations, which the loader knows from glibc 2.36.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
      // SAFETY: glibc returns a static C string.
      let version = unsafe { std::ffi::CStr::from_ptr(libc::gnu_get_libc_version()) };
      let version = version.to_string_lossy();
      let mut parts = version.split('.').map(|part| part.parse().unwrap_or(0u32));
      let new = (parts.next(), parts.next()) >= (Some(2), Some(36));
      let needs = if new {
        ""
      } else {
        ", the runtime needs 2.36 or later"
      };
      report(Some(new), "glibc", format!("{version}{needs}"));
    }
    let display = ["WAYLAND_DISPLAY", "DISPLAY"]
      .into_iter()
      .find(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()));
    match display {
      Some(name) => report(Some(true), "display", name.into()),
      None => report(
        None,
        "display",
        "no WAYLAND_DISPLAY and no DISPLAY, an app needs one to open a window".into(),
      ),
    }
    let found = std::process::Command::new("cc").arg("--version").output();
    match found.is_ok_and(|output| output.status.success()) {
      true => report(Some(true), "cc", "for omapp build --aot".into()),
      false => report(None, "cc", "missing, needed for omapp build --aot".into()),
    }
    for (name, user, required) in [
      ("libxkbcommon.so.0", "keyboard input", true),
      ("libvulkan.so.1", "the GPU with Vulkan", false),
      (
        "libEGL.so.1",
        "the GPU with OpenGL, when Vulkan is not available",
        false,
      ),
      ("libwayland-client.so.0", "Wayland windows", false),
      ("libwebkit2gtk-4.1.so.0", "system web views", false),
      ("libva.so.2", "hardware video decoding", false),
    ] {
      match unsafe { libloading::Library::new(name) } {
        Ok(_) => report(Some(true), name, format!("for {user}")),
        Err(_) => report(
          required.then_some(false),
          name,
          format!("missing, needed for {user}"),
        ),
      }
    }
  }
  Ok(i32::from(failed))
}
