use anyhow::{Context, Result, ensure};

static DEV: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

// The executable whose folder holds the library `name`.
#[doc(hidden)]
// Only debug builds read `name`.
#[cfg_attr(not(debug_assertions), allow(unused_variables))]
pub fn exe(name: &str) -> std::io::Result<std::path::PathBuf> {
  if let Some(exe) = DEV.get() {
    return Ok(exe.clone());
  }
  let exe = std::env::current_exe()?.canonicalize()?;
  // Since Cargo 1.100, a test runs in `build/<package>/<hash>/out` of the profile folder, and a library that
  // only a test needs stays in such a folder. The newest one goes to the profile folder, where FFmpeg is.
  #[cfg(debug_assertions)]
  if let Some(profile) = exe
    .ancestors()
    .nth(4)
    .filter(|build| {
      build.ends_with("build") && exe.parent().is_some_and(|out| out.ends_with("out"))
    })
    .and_then(std::path::Path::parent)
    .or(exe.parent())
    && let Some(file) = exe.file_name()
  {
    let package = name
      .trim_start_matches("lib")
      .split('.')
      .next()
      .unwrap_or(name);
    let package = match package.strip_prefix("Oma") {
      Some(name) => format!("omapp-{}", name.to_lowercase()),
      None => "omapp-terminal".to_owned(),
    };
    let modified = |path: &std::path::Path| path.metadata().and_then(|file| file.modified()).ok();
    let target = profile.join(name);
    let built = std::fs::read_dir(profile.join("build").join(package))
      .into_iter()
      .flatten()
      .flatten()
      .filter_map(|hash| {
        let path = hash.path().join("out").join(name);
        Some((modified(&path)?, path))
      })
      .max();
    // The threads of a test share the name of the temporary file, so one of them copies at a time.
    static COPY: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _copy = COPY.lock();
    if let Some((time, path)) = built
      && modified(&target).is_none_or(|old| old < time)
    {
      // MacOS kills processes that load a library rewritten in place, so copy to a new file.
      let temporary = profile.join(format!(".{name}.{}", std::process::id()));
      if std::fs::copy(&path, &temporary).is_ok() {
        let _ = std::fs::rename(&temporary, &target);
      }
    }
    return Ok(profile.join(file));
  }
  Ok(exe)
}

pub(crate) fn set_dev_path(path: std::path::PathBuf) {
  let _ = DEV.set(path);
}

// Like LightJs, the library only loads from the app, never from the environment. It is never unloaded,
// because its threads may outlive every page and device.
// `missing` ends the error text when the file is not there.
pub(crate) fn open(name: &str, what: &str, missing: &str) -> Result<&'static libloading::Library> {
  let executable = exe(name)?;
  let directory = executable
    .parent()
    .context("Missing executable directory")?;
  // A macOS app keeps its libraries in Contents/Frameworks, and Cargo puts some of a debug build in deps.
  let folders = [
    cfg!(target_os = "macos").then_some("../Frameworks"),
    Some("."),
    cfg!(debug_assertions).then_some("deps"),
  ];
  let path = folders
    .into_iter()
    .flatten()
    .map(|folder| directory.join(folder).join(name))
    .find(|path| path.is_file())
    .with_context(|| {
      format!("The {what} library {name} is missing next to the runtime{missing}")
    })?;
  let library = unsafe { libloading::Library::new(&path) }
    .with_context(|| format!("Cannot load the {what} library from {}", path.display()))?;
  Ok(Box::leak(Box::new(library)))
}

// Loads a library of omapp, which must have the ABI of this runtime.
pub(crate) fn load(
  name: &str,
  what: &str,
  abi_symbol: &[u8],
  abi: u32,
  missing: &str,
) -> Result<&'static libloading::Library> {
  let library = open(name, what, missing)?;
  let version: libloading::Symbol<extern "C" fn() -> u32> = unsafe { library.get(abi_symbol)? };
  ensure!(version() == abi, "{name} does not match this runtime");
  Ok(library)
}
