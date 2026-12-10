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

  let devtools = libloading::library_filename("OmaDevtools");
  let mut libraries = vec![
    ("the developer tools", devtools.to_str()),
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
  ];
  if crate::supports_aot(host) {
    libraries.push((
      "omapp build --aot",
      Some(omapp_runtime::jsc::aot::engine_library(os)),
    ));
  }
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
