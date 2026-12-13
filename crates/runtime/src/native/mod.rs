// The services of the operating system, and the optional native libraries next to the runtime.
pub(crate) mod browser;
#[cfg(target_os = "linux")]
mod dbus;
pub(crate) mod devtools;
#[cfg(any(not(target_os = "macos"), test))]
mod instance;
pub mod library;
#[cfg(target_os = "linux")]
pub(crate) mod linux;
#[cfg(target_os = "macos")]
pub(crate) mod malloc;
#[cfg(target_os = "linux")]
pub(crate) mod tray;
#[cfg(target_os = "linux")]
pub mod webview;

// Linux loads the system web view from this library, next to the runtime.
pub fn webview_library(platform: &str) -> Option<&'static str> {
  (platform == "linux").then_some("libOmaWebview.so")
}

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
#[cfg(target_os = "macos")]
use std::ffi::{CStr, CString, c_char};

#[cfg(target_os = "macos")]
unsafe extern "C" {
  fn omapp_native_call(operation: *const c_char, arguments: *const c_char) -> *mut c_char;
  fn omapp_native_free(text: *mut c_char);
  fn omapp_theme_state() -> u32;
  fn omapp_date_patterns() -> *mut c_char;
  fn omapp_theme_observe(wake: extern "C" fn());
  fn omapp_dock_menu() -> *mut std::ffi::c_void;
  fn omapp_native_image(
    arguments: *const c_char,
    bytes: *const u8,
    length: usize,
    allocate: extern "C" fn(*mut std::ffi::c_void, usize) -> *mut u8,
    out: *mut std::ffi::c_void,
    size: *mut [usize; 2],
  ) -> bool;
}

pub(crate) fn theme_state() -> u32 {
  #[cfg(target_os = "macos")]
  let state = unsafe { omapp_theme_state() };
  #[cfg(target_os = "linux")]
  let state = linux::theme_state();
  #[cfg(windows)]
  let state = {
    let system = renderer::system_theme();
    match THEME_SOURCE.load(std::sync::atomic::Ordering::Relaxed) {
      1 => system & !1,
      2 => system | 1,
      _ => system,
    }
  };
  let emulated = devtools::EMULATED.load(std::sync::atomic::Ordering::Relaxed);
  state & !(emulated >> 32) as u32 | emulated as u32
}

// `system`, `light` or `dark`.
#[cfg(windows)]
static THEME_SOURCE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// The patterns of dates, times and months, the names of the halves of the day and of the months, one on each line.
pub(crate) fn date_patterns() -> String {
  #[cfg(target_os = "macos")]
  unsafe {
    let text = omapp_date_patterns();
    let lines = CStr::from_ptr(text).to_string_lossy().into_owned();
    omapp_native_free(text);
    lines
  }
  #[cfg(not(target_os = "macos"))]
  {
    let locale = ["LC_ALL", "LC_TIME", "LANG"]
      .iter()
      .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
      .unwrap_or_default();
    let (date, time) = match locale.starts_with("en_US") {
      true => ("MM/dd/yyyy", "hh:mm a"),
      false => ("dd/MM/yyyy", "HH:mm"),
    };
    format!(
      "{date}\n{time}\nMMMM yyyy\nAM\nPM\nJanuary\nFebruary\nMarch\nApril\nMay\nJune\nJuly\nAugust\n\
             September\nOctober\nNovember\nDecember"
    )
  }
}

#[cfg(target_os = "linux")]
pub(crate) use linux::observe;

#[cfg(target_os = "macos")]
pub(crate) fn observe() {
  static WAKER: std::sync::OnceLock<crate::jsc::Waker> = std::sync::OnceLock::new();
  extern "C" fn wake() {
    if let Some(waker) = WAKER.get() {
      waker.wake();
    }
  }
  let _ = WAKER.set(crate::jsc::Waker::current());
  unsafe { omapp_theme_observe(wake) };
}

// The menu that `app.dock.setMenu()` set last, or null.
#[cfg(target_os = "macos")]
pub(crate) fn dock_menu() -> *mut std::ffi::c_void {
  // SAFETY: a read of a pointer that the native code keeps, on main.
  unsafe { omapp_dock_menu() }
}

fn validate_menu(template: &Value) -> Result<()> {
  for item in template.as_array().context("Expected menu template")? {
    let options = item.as_object().context("Expected menu item")?;
    for name in [
      "label",
      "role",
      "type",
      "accelerator",
      "toolTip",
      "sublabel",
      "icon",
    ] {
      ensure!(
        options.get(name).is_none_or(Value::is_string),
        "Expected menu text: {name}"
      );
    }
    for name in ["enabled", "visible", "checked"] {
      ensure!(
        options.get(name).is_none_or(Value::is_boolean),
        "Expected menu boolean: {name}"
      );
    }
    ensure!(
      options.get("click").is_none_or(Value::is_u64),
      "Expected menu callback id"
    );
    if let Some(submenu) = options.get("submenu") {
      validate_menu(submenu)?;
    }
  }
  Ok(())
}

include!(concat!(env!("OUT_DIR"), "/electron_platform.rs"));

pub(crate) fn native_call(operation: &str, arguments: &Value) -> Result<Value> {
  let (operation, unsupported) = native_operation(operation);
  if operation.starts_with("tray.") {
    ensure!(
      arguments["id"].as_u64().is_some_and(|id| id > 0),
      "Expected tray id"
    );
  }
  match operation {
    "poll"
    | "power.init"
    | "power.idle"
    | "power.thermal"
    | "power.battery"
    | "app.releaseInstance"
    | "app.locale"
    | "app.emojiPanel"
    | "app.state"
    | "window.titleBar"
    | "app.recentDocuments"
    | "app.gpu"
    | "screen.displays"
    | "screen.cursor"
    | "prefs.appearance"
    | "prefs.animation"
    | "prefs.swipe"
    | "prefs.touchID" => {}
    "power.block" | "prefs.trusted" => {
      ensure!(arguments.is_boolean(), "Expected boolean argument")
    }
    "power.unblock" => ensure!(
      arguments.as_u64().is_some_and(|v| v <= u32::MAX as u64),
      "Expected an assertion id"
    ),
    "prefs.color" => ensure!(
      arguments.as_str().is_some_and(
        |name| name.ends_with("Color") && name.bytes().all(|c| c.is_ascii_alphabetic())
      ),
      "Invalid color name"
    ),
    "prefs.media" => ensure!(
      matches!(arguments.as_str(), Some("microphone" | "camera" | "screen")),
      "Invalid media type"
    ),
    "prefs.askMedia" => ensure!(
      matches!(arguments["type"].as_str(), Some("microphone" | "camera"))
        && arguments["async"].is_u64(),
      "Invalid media type"
    ),
    "prefs.promptTouchID" => ensure!(
      arguments["reason"].as_str().is_some_and(|v| !v.is_empty()) && arguments["async"].is_u64(),
      "reason must be non-empty"
    ),
    "prefs.getDefault" | "prefs.setDefault" => ensure!(
      arguments["key"].is_string()
        && matches!(
          arguments["type"].as_str(),
          Some(
            "string" | "boolean" | "integer" | "float" | "double" | "url" | "array" | "dictionary"
          )
        ),
      "Invalid user default"
    ),
    "prefs.registerDefaults" => ensure!(arguments.is_object(), "Expected user defaults"),
    "prefs.subscribe" | "prefs.post" => ensure!(
      matches!(
        arguments["center"].as_str(),
        Some("distributed" | "local" | "workspace")
      ) && (arguments["name"].is_string()
        || operation == "prefs.subscribe" && arguments["name"].is_null())
        && (operation == "prefs.post" || arguments["id"].is_u64())
        && (arguments["userInfo"].is_null() || arguments["userInfo"].is_object()),
      "Invalid notification"
    ),
    "prefs.unsubscribe" => ensure!(arguments.is_u64(), "Expected a subscription id"),
    "app.hidden" => ensure!(arguments.is_boolean(), "Expected boolean argument"),
    "app.secureInput" => ensure!(arguments.is_boolean(), "Expected boolean argument"),
    "app.loginItem" => ensure!(
      arguments.is_null() || arguments.is_boolean(),
      "Expected login item state"
    ),
    "app.attention" => ensure!(
      matches!(arguments.as_str(), Some("critical" | "informational")),
      "Invalid attention type"
    ),
    "app.cancelAttention" => ensure!(arguments.is_u64(), "Expected attention request id"),
    "app.progress" => ensure!(arguments.is_number(), "Expected a progress number"),
    "app.activationPolicy" => ensure!(
      arguments.is_null()
        || matches!(
          arguments.as_str(),
          Some("regular" | "accessory" | "prohibited")
        ),
      "Invalid activation policy"
    ),
    "app.recentDocument" => ensure!(
      arguments.is_null() || arguments.is_string(),
      "Expected a document path"
    ),
    "app.protocolClient" => ensure!(arguments["scheme"].is_string(), "Expected a scheme"),
    "app.about" => {
      if !arguments.is_null() {
        let options = arguments
          .as_object()
          .context("Expected about panel options")?;
        for name in [
          "applicationName",
          "applicationVersion",
          "version",
          "copyright",
          "credits",
          "iconPath",
        ] {
          ensure!(
            options.get(name).is_none_or(Value::is_string),
            "Expected text option: {name}"
          );
        }
      }
    }
    "app.singleInstance" => {
      ensure!(
        arguments["id"].as_str().is_some_and(|v| !v.is_empty())
          && arguments["cwd"].is_string()
          && arguments["dir"].is_string()
          && arguments["argv"]
            .as_array()
            .is_some_and(|v| v.iter().all(Value::is_string)),
        "Invalid application instance request"
      );
    }
    "menu.set" | "app.dockMenu" => {
      if !arguments.is_null() {
        validate_menu(arguments)?;
      }
    }
    "tray.create" | "tray.image" | "tray.pressedImage" => {
      ensure!(arguments["image"].is_string(), "Expected a tray image path");
      ensure!(
        arguments.get("guid").is_none_or(Value::is_string),
        "Expected a GUID"
      );
    }
    "tray.menu" | "tray.popup" => {
      if !arguments["template"].is_null() {
        validate_menu(&arguments["template"])?;
      }
      if operation == "tray.popup" {
        ensure!(
          arguments["request"].as_u64().is_some_and(|id| id > 0),
          "Expected tray popup id"
        );
      }
    }
    "tray.toolTip" | "tray.title" => {
      ensure!(arguments["text"].is_string(), "Expected tray text");
      ensure!(
        arguments.get("fontType").is_none_or(Value::is_string),
        "Expected tray font type"
      );
    }
    "tray.ignoreDoubleClick" => ensure!(arguments["ignore"].is_boolean(), "Expected boolean"),
    "tray.destroy"
    | "tray.close"
    | "tray.getTitle"
    | "tray.guid"
    | "tray.bounds"
    | "tray.getIgnoreDoubleClick" => {}
    "window.icon" => ensure!(
      arguments["window"].is_u64() && arguments["image"].is_string(),
      "Expected a window and an image"
    ),
    "menu.popup" => {
      validate_menu(&arguments["template"])?;
      ensure!(
        arguments["request"].as_u64().is_some_and(|id| id > 0),
        "Expected menu popup id"
      );
      for name in ["x", "y", "positioningItem", "minWidth"] {
        ensure!(
          arguments
            .get(name)
            .is_none_or(|v| v.as_f64().is_some_and(f64::is_finite)),
          "Invalid menu position"
        );
      }
    }
    "shortcut.register" => {
      ensure!(
        arguments["id"]
          .as_u64()
          .is_some_and(|v| v > 0 && v <= u32::MAX as u64)
          && arguments["accelerator"].is_string(),
        "Invalid shortcut registration"
      );
    }
    "shortcut.unregister" => {
      ensure!(arguments.is_u64(), "Expected shortcut id");
    }

    "clipboard.readText"
    | "clipboard.primary"
    | "clipboard.readHTML"
    | "clipboard.formats"
    | "clipboard.clear"
    | "theme.get"
    | "safeStorage.available" => {}
    "clipboard.write" => ensure!(
      arguments
        .as_object()
        .is_some_and(|items| items.values().all(Value::is_string)),
      "Expected clipboard data"
    ),
    // As in Electron, any scheme goes to the system, but not local files or script URLs.
    "shell.openExternal" => ensure!(
      (arguments.as_str().or_else(|| arguments["url"].as_str()))
        .and_then(|url| url::Url::parse(url).ok())
        .is_some_and(|url| !matches!(
          url.scheme(),
          "file" | "javascript" | "vbscript" | "data" | "blob" | "about"
        )),
      "Unsupported external URL scheme"
    ),
    "shell.beep" => {}
    "shell.openPath" if cfg!(target_os = "linux") => ensure!(
      arguments["path"].is_string() && arguments["async"].is_u64(),
      "Expected a path"
    ),
    "shell.openPath" => ensure!(arguments.is_string(), "Expected text argument"),
    "clipboard.read"
    | "shell.trash"
    | "shell.showItemInFolder"
    | "safeStorage.encrypt"
    | "safeStorage.decrypt"
    | "notification.close"
    | "app.badge"
    | "app.icon"
    | "app.downloadFinished"
    | "app.protocolApp"
    | "menu.action"
    | "prefs.removeDefault" => {
      ensure!(arguments.is_string(), "Expected text argument");
    }
    "theme.set" => {
      ensure!(
        matches!(arguments.as_str(), Some("system" | "dark" | "light")),
        "Invalid theme source"
      );
    }
    "dialog.open" | "dialog.save" | "dialog.message" | "notification.show" => {
      let options = arguments.as_object().context("Expected native options")?;
      for name in [
        "title",
        "defaultPath",
        "message",
        "detail",
        "body",
        "id",
        "checkboxLabel",
        "buttonLabel",
        "nameFieldLabel",
        "type",
        "input",
        "subtitle",
        "sound",
      ] {
        ensure!(
          options.get(name).is_none_or(Value::is_string),
          "Expected text option: {name}"
        );
      }
      for name in ["properties", "buttons"] {
        ensure!(
          options.get(name).is_none_or(|v| v
            .as_array()
            .is_some_and(|items| items.iter().all(Value::is_string))),
          "Expected text array option: {name}"
        );
      }
      for name in ["silent", "checkboxChecked"] {
        ensure!(
          options.get(name).is_none_or(Value::is_boolean),
          "Expected boolean option: {name}"
        );
      }
      for name in ["async", "defaultId", "cancelId"] {
        ensure!(
          options.get(name).is_none_or(Value::is_u64),
          "Expected integer option: {name}"
        );
      }
      ensure!(
        options
          .get("filters")
          .is_none_or(
            |filters| filters.as_array().is_some_and(|filters| filters
              .iter()
              .all(|filter| filter["extensions"]
                .as_array()
                .is_some_and(|items| items.iter().all(Value::is_string))))
          ),
        "Expected dialog filters with extensions"
      );
    }
    _ => bail!("Unknown native operation: {operation}"),
  }
  if let Some(method) = unsupported {
    bail!("{method}{UNSUPPORTED}");
  }
  #[cfg(target_os = "macos")]
  {
    let operation = CString::new(operation)?;
    let arguments = CString::new(arguments.to_string())?;
    let pointer = unsafe { omapp_native_call(operation.as_ptr(), arguments.as_ptr()) };
    ensure!(!pointer.is_null(), "Native operation returned no response");
    let result = serde_json::from_slice::<Value>(unsafe { CStr::from_ptr(pointer) }.to_bytes());
    unsafe { omapp_native_free(pointer) };
    let value = result?;
    if let Some(error) = value["error"].as_str() {
      bail!("{error}");
    }
    Ok(value["value"].clone())
  }
  #[cfg(not(target_os = "macos"))]
  {
    match operation {
      "app.singleInstance" => return Ok(instance::request(arguments)?.into()),
      "app.releaseInstance" => {
        instance::release();
        return Ok(Value::Null);
      }
      #[cfg(windows)]
      "poll" => return Ok(instance::take().into()),
      _ => {}
    }
    #[cfg(target_os = "linux")]
    if let Some(mut value) = linux::call(operation, arguments)? {
      if let Some(events) = value.as_array_mut().filter(|_| operation == "poll") {
        events.extend(instance::take());
      }
      return Ok(value);
    }
    #[cfg(windows)]
    {
      use std::sync::atomic::{AtomicU32, Ordering};
      const SOURCES: [&str; 3] = ["system", "light", "dark"];
      // The theme that `poll` reported last. An event comes for each change after the first poll.
      static SEEN: AtomicU32 = AtomicU32::new(u32::MAX);
      match operation {
        "poll" => {
          let state = theme_state();
          let seen = SEEN.swap(state, Ordering::Relaxed);
          return Ok(match seen != u32::MAX && seen != state {
            true => serde_json::json!([{"type": "theme"}]),
            false => serde_json::json!([]),
          });
        }
        "theme.get" => {
          let state = theme_state();
          let dark = state & 1 != 0;
          return Ok(serde_json::json!({
            "themeSource": SOURCES[usize::from(THEME_SOURCE.load(Ordering::Relaxed))],
            "shouldUseDarkColors": dark, "shouldUseHighContrastColors": false,
            "shouldUseDarkColorsForSystemIntegratedUI": dark, "shouldUseInvertedColorScheme": false,
            "inForcedColorsMode": false, "prefersReducedTransparency": false, "shouldDifferentiateWithoutColor": false,
          }));
        }
        "theme.set" => {
          let source = SOURCES
            .iter()
            .position(|source| Some(*source) == arguments.as_str());
          THEME_SOURCE.store(source.unwrap_or(0) as u8, Ordering::Relaxed);
          return Ok(Value::Null);
        }
        _ => {}
      }
    }
    bail!("Unknown native operation: {operation}");
  }
}

// The image operations of nativeImage: PNG or JPEG bytes and their size, or the premultiplied BGRA pixels of
// `bitmap`. `fileIcon` needs the system.
#[cfg(target_os = "macos")]
pub(crate) fn image(arguments: &Value, data: &[u8]) -> Result<(Vec<u8>, u32, u32)> {
  extern "C" fn allocate(out: *mut std::ffi::c_void, length: usize) -> *mut u8 {
    let out = unsafe { &mut *out.cast::<Vec<u8>>() };
    out.resize(length, 0);
    out.as_mut_ptr()
  }
  let arguments = CString::new(arguments.to_string())?;
  let (mut out, mut size) = (Vec::new(), [0; 2]);
  ensure!(
    unsafe {
      omapp_native_image(
        arguments.as_ptr(),
        data.as_ptr(),
        data.len(),
        allocate,
        (&raw mut out).cast(),
        &raw mut size,
      )
    },
    "Cannot read the image"
  );
  Ok((out, size[0] as u32, size[1] as u32))
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn image(arguments: &Value, data: &[u8]) -> Result<(Vec<u8>, u32, u32)> {
  use crate::render::raster::image::{encode, pixels};
  use image::{RgbImage, RgbaImage, codecs::jpeg::JpegEncoder, imageops};
  if arguments["op"] == "fileIcon"
    && let (_, Some(method)) = native_operation("image.fileIcon")
  {
    bail!("{method}{UNSUPPORTED}");
  }
  let number = |name: &str| arguments[name].as_f64().unwrap_or(0.) as u32;
  let (width, height) = (number("width"), number("height"));
  let operation = arguments["op"].as_str().unwrap_or_default();
  ensure!(width <= 16384 && height <= 16384, "Image is too large");
  // The bitmaps of `fromBitmap` and `bitmap` are premultiplied BGRA.
  let (mut bytes, width_in, height_in) = match operation {
    "fromBitmap" => (data.to_vec(), width as usize, height as usize),
    _ => {
      let (bytes, width, height, _) = pixels(data)?;
      (bytes, width, height)
    }
  };
  ensure!(
    width_in > 0 && height_in > 0 && bytes.len() >= width_in * height_in * 4,
    "Cannot read the image"
  );
  bytes.truncate(width_in * height_in * 4);
  for pixel in bytes.as_chunks_mut::<4>().0 {
    pixel.swap(0, 2);
    let alpha = u32::from(pixel[3]);
    if alpha != 255 && operation != "jpeg" {
      for value in &mut pixel[..3] {
        *value = match operation {
          "fromBitmap" => (*value).min(alpha as u8),
          _ => ((u32::from(*value) * alpha + 127) / 255) as u8,
        };
      }
    }
  }
  let mut image = RgbaImage::from_raw(width_in as u32, height_in as u32, bytes)
    .context("Cannot read the image")?;
  match operation {
    "decode" | "fromBitmap" => {}
    "bitmap" => {
      let (width, height) = image.dimensions();
      let mut bytes = image.into_raw();
      for pixel in bytes.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
      }
      return Ok((bytes, width, height));
    }
    "jpeg" => {
      let (width, height) = image.dimensions();
      let rgb = image
        .pixels()
        .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]]);
      let rgb = RgbImage::from_raw(width, height, rgb.collect()).context("Invalid image")?;
      let mut bytes = Vec::new();
      let quality = arguments["quality"].as_f64().unwrap_or(90.).clamp(1., 100.) as u8;
      rgb.write_with_encoder(JpegEncoder::new_with_quality(&mut bytes, quality))?;
      return Ok((bytes, width, height));
    }
    "resize" => {
      ensure!(width > 0 && height > 0, "Invalid image size");
      image = imageops::resize(&image, width, height, imageops::FilterType::Triangle);
    }
    "crop" => {
      let (x, y) = (number("x"), number("y"));
      image = imageops::crop_imm(&image, x, y, width, height).to_image();
      ensure!(image.width() > 0 && image.height() > 0, "Empty crop area");
    }
    _ => bail!("Unknown image operation: {operation}"),
  }
  let (width, height) = image.dimensions();
  let image = tiny_skia::IntSize::from_wh(width, height)
    .and_then(|size| tiny_skia::Pixmap::from_vec(image.into_raw(), size))
    .context("Cannot read the image")?;
  Ok((encode(&image, "image/png", 0.)?.0, width, height))
}

#[cfg(test)]
mod tests {
  #[test]
  fn external_urls_skip_local_and_script_schemes() {
    for url in [
      "file:///etc/hosts",
      "javascript:alert(1)",
      "data:text/html,x",
      "not a url",
    ] {
      let error = super::native_call("shell.openExternal", &serde_json::json!(url)).unwrap_err();
      assert_eq!(
        error.to_string(),
        "Unsupported external URL scheme",
        "{url}"
      );
    }
  }
}
