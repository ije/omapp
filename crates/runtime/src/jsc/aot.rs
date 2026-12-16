use super::Ptr;
use anyhow::{Context, Result, anyhow, ensure};
use libloading::Library;
use std::{
  collections::HashMap,
  ffi::{CStr, c_char},
  path::Path,
  sync::OnceLock,
};

pub const AOT_PREFIX: &str = "\"omapp:aot:";

pub fn source(build: &str, name: &str) -> String {
  format!("{AOT_PREFIX}{build}:{name}\";throw Error(\"Missing AOT image\");")
}

pub fn image_name(platform: &str) -> &'static str {
  match platform {
    "windows" => "app.aot",
    "linux" => "app.so",
    _ => "app.dylib",
  }
}

pub fn engine_library(platform: &str) -> &'static str {
  match platform {
    "windows" => "JavaScriptCoreAOT.dll",
    "linux" => "libJavaScriptCoreAOT.so",
    _ => "libJavaScriptCoreAOT.dylib",
  }
}

pub fn compiler_library(platform: &str) -> &'static str {
  match platform {
    "windows" => "JavaScriptCoreAOTCompiler.dll",
    "linux" => "libJavaScriptCoreAOTCompiler.so",
    _ => "libJavaScriptCoreAOTCompiler.dylib",
  }
}

pub fn front_end_library(platform: &str) -> &'static str {
  match platform {
    "windows" => "OmaAOTFrontend.dll",
    "linux" => "libOmaAOTFrontend.so",
    _ => "libOmaAOTFrontend.dylib",
  }
}

#[derive(serde::Deserialize)]
struct Manifest {
  version: u32,
  runtime: String,
  build: String,
  scripts: HashMap<String, u32>,
}

pub(super) struct Image {
  #[cfg(unix)]
  _library: Library,
  #[cfg(windows)]
  _mapping: memmap2::Mmap,
  build: String,
  modules: HashMap<String, u32>,
  attach: unsafe extern "C" fn(Ptr),
  function: unsafe extern "C" fn(Ptr, u32, *mut Ptr) -> Ptr,
}

// Register before the first context group: JSC reads the image options during registration.
pub(super) fn load(jsc: &Library, path: &Path) -> Result<Option<&'static Image>> {
  // Keep the image mapped: JSC retains the image in process-wide tables.
  static IMAGE: OnceLock<std::result::Result<Option<Image>, String>> = OnceLock::new();
  let image = IMAGE.get_or_init(|| read(jsc, path).map_err(|error| format!("{error:#}")));
  image
    .as_ref()
    .map(Option::as_ref)
    .map_err(|error| anyhow!("{error}"))
}

fn read(jsc: &Library, path: &Path) -> Result<Option<Image>> {
  if !path.is_file() {
    return Ok(None);
  }
  let register: unsafe extern "C" fn(
    *const u8,
    usize,
    *mut c_char,
    usize,
    #[cfg(windows)] isize,
  ) -> bool = *unsafe { jsc.get(b"JSLoadAOT\0") }.with_context(|| {
    format!(
      "{} needs the JavaScriptCore of its build",
      image_name(std::env::consts::OS)
    )
  })?;
  #[cfg(unix)]
  let library = unsafe { Library::new(path) }?;
  #[cfg(unix)]
  let (bytes, size, manifest) = unsafe {
    let manifest = manifest(std::slice::from_raw_parts(
      *library.get::<*const u8>(b"omapp_aot_manifest\0")?,
      **library.get::<*const usize>(b"omapp_aot_manifest_size\0")?,
    ))?;
    (
      *library.get::<*const u8>(b"omapp_aot_image\0")?,
      **library.get::<*const usize>(b"omapp_aot_image_size\0")?,
      manifest,
    )
  };
  #[cfg(windows)]
  let file = std::fs::File::open(path)?;
  #[cfg(windows)]
  let mapping = unsafe { memmap2::Mmap::map(&file) }?;
  #[cfg(windows)]
  let (bytes, size, manifest) = {
    let (image, json) = split_image(&mapping)?;
    (image.as_ptr(), image.len(), manifest(json)?)
  };
  unsafe {
    let attach = *jsc.get(b"JSAttachAOT\0")?;
    let function = *jsc.get(b"JSGetAOTFunction\0")?;
    let mut error = [0; 1024];
    #[cfg(unix)]
    let loaded = register(bytes, size, error.as_mut_ptr(), error.len());
    #[cfg(windows)]
    let loaded = {
      use std::os::windows::io::AsRawHandle;
      register(
        bytes,
        size,
        error.as_mut_ptr(),
        error.len(),
        file.as_raw_handle() as isize,
      )
    };
    ensure!(
      loaded,
      "{}",
      CStr::from_ptr(error.as_ptr()).to_string_lossy()
    );
    Ok(Some(Image {
      attach,
      function,
      #[cfg(unix)]
      _library: library,
      #[cfg(windows)]
      _mapping: mapping,
      build: manifest.build,
      modules: manifest.scripts,
    }))
  }
}

#[cfg(any(windows, test))]
fn split_image(bytes: &[u8]) -> Result<(&[u8], &[u8])> {
  let (data, length) = bytes.split_last_chunk::<8>().context("Invalid AOT image")?;
  let length = usize::try_from(u64::from_le_bytes(*length))?;
  ensure!(
    length > 0 && length < data.len(),
    "Invalid AOT manifest size"
  );
  Ok(data.split_at(data.len() - length))
}

#[test]
fn windows_image_has_a_manifest_after_the_code() {
  let mut bytes = b"BUNAOT01{}".to_vec();
  bytes.extend_from_slice(&2u64.to_le_bytes());
  let (image, json) = split_image(&bytes).unwrap();
  assert_eq!(image, b"BUNAOT01");
  assert_eq!(json, b"{}");
  for invalid in [&bytes[..7], &bytes[..12], &[0; 16], &[255; 16]] {
    assert!(split_image(invalid).is_err());
  }
}

fn manifest(bytes: &[u8]) -> Result<Manifest> {
  let manifest: Manifest = serde_json::from_slice(bytes).context("Invalid AOT manifest")?;
  ensure!(manifest.version == 1, "Unsupported AOT manifest version");
  ensure!(
    manifest.runtime == super::RUNTIME_SCRIPTS,
    "{} was built for another runtime",
    image_name(std::env::consts::OS)
  );
  ensure!(
    manifest.scripts.values().all(|&module| module != 0),
    "Invalid AOT module ID"
  );
  Ok(manifest)
}

impl Image {
  // Call once per context, after the host installed its globals and before compiled code runs.
  pub(super) fn attach(&self, ctx: Ptr) {
    unsafe { (self.attach)(ctx) }
  }

  pub(super) fn runtime(&self, url: &str) -> Option<u32> {
    self.modules.get(url).copied()
  }

  pub(super) fn find(&self, source: &[u8]) -> Result<Option<u32>> {
    let Some(reference) = source.strip_prefix(AOT_PREFIX.as_bytes()) else {
      return Ok(None);
    };
    let reference = reference
      .split(|&byte| byte == b'"')
      .next()
      .unwrap_or_default();
    let (build, name) = std::str::from_utf8(reference)
      .ok()
      .and_then(|reference| reference.split_once(':'))
      .context("Invalid AOT reference")?;
    ensure!(
      build == self.build,
      "{} does not match app.bundle",
      image_name(std::env::consts::OS)
    );
    self
      .modules
      .get(name)
      .copied()
      .map(Some)
      .with_context(|| format!("Missing AOT code for {name}"))
  }

  // The compiled function of `module`, or null with `exception` set.
  pub(super) fn function(&self, ctx: Ptr, module: u32, exception: *mut Ptr) -> Ptr {
    unsafe { (self.function)(ctx, module, exception) }
  }
}

#[cfg(all(test, unix))]
mod tests {
  use super::*;

  unsafe extern "C" fn attach(_: Ptr) {}
  unsafe extern "C" fn function(_: Ptr, _: u32, _: *mut Ptr) -> Ptr {
    std::ptr::null_mut()
  }

  #[test]
  fn refuses_images_that_do_not_fit() {
    // The test executable has no JSLoadAOT, like the JavaScriptCore library without AOT.
    let plain = || Library::from(libloading::os::unix::Library::this());
    assert!(
      read(&plain(), Path::new("missing/app.dylib"))
        .unwrap()
        .is_none()
    );
    let error = read(
      &plain(),
      &Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"),
    )
    .err()
    .unwrap()
    .to_string();
    assert!(
      error.ends_with("needs the JavaScriptCore of its build"),
      "{error}"
    );

    let text = |runtime: &str| {
      format!(r#"{{"version":1,"runtime":"{runtime}","build":"b","scripts":{{"app.js":1}}}}"#)
    };
    assert_eq!(
      manifest(text(super::super::RUNTIME_SCRIPTS).as_bytes())
        .unwrap()
        .scripts["app.js"],
      1
    );
    let error = manifest(text("0").as_bytes()).err().unwrap().to_string();
    assert!(error.ends_with("was built for another runtime"), "{error}");

    let image = Image {
      _library: plain(),
      build: "b".into(),
      modules: HashMap::from([("app.js".into(), 1)]),
      attach,
      function,
    };
    assert_eq!(
      image.find(source("b", "app.js").as_bytes()).unwrap(),
      Some(1)
    );
    assert_eq!(image.find(b"console.log(1)").unwrap(), None);
    let error = image
      .find(source("a", "app.js").as_bytes())
      .err()
      .unwrap()
      .to_string();
    assert!(error.ends_with("does not match app.bundle"), "{error}");
  }
}
