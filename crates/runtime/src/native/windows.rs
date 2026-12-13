// The desktop services of Windows: the shell, dialogs, menus, the tray, global shortcuts, power, the screen and
// settings. A hidden window of the main thread gets their messages. It opens on first use.
use anyhow::{Context as _, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD as base64};
use serde_json::{Value as Json, json};
use std::cell::{Cell, RefCell};
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Security::Cryptography::{
  CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Power::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::RemoteDesktop::{
  NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
};
use windows::Win32::System::SystemInformation::{
  GetTickCount, IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_ARM64,
};
use windows::Win32::System::SystemServices::{
  LOCALE_NAME_MAX_LENGTH, POWER_REQUEST_CONTEXT_VERSION,
};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HRESULT, HSTRING, Interface, PCWSTR, PWSTR, s, w};

static EVENTS: Mutex<Vec<Json>> = Mutex::new(Vec::new());
static WAKER: OnceLock<crate::jsc::Waker> = OnceLock::new();
// `system`, `light` or `dark`.
static SOURCE: AtomicU8 = AtomicU8::new(0);
const SOURCES: [&str; 3] = ["system", "light", "dark"];
const WM_TRAY: u32 = WM_APP + 1;

#[derive(Default)]
struct State {
  window: HWND,
  taskbar: u32,
  trays: Vec<Tray>,
  next_tray: u32,
  // The hot key ids of the window and the ids of their shortcuts.
  hotkeys: Vec<(i32, u64)>,
  blockers: Vec<(u64, HANDLE, POWER_REQUEST_TYPE)>,
  next_blocker: u64,
  battery: Option<bool>,
  power: bool,
  screen: bool,
}

struct Tray {
  id: u64,
  // The id of the icon for the shell, which gives it back in 16 bits.
  uid: u32,
  icon: HICON,
  balloon: HICON,
  tip: String,
  title: String,
  guid: Json,
  menu: Json,
  ignore: bool,
}

thread_local! {
  static STATE: RefCell<State> = RefCell::default();
}

#[link(name = "user32")]
unsafe extern "system" {
  fn MessageBeep(kind: u32) -> BOOL;
}

fn emit(event: Json) {
  EVENTS
    .lock()
    .unwrap_or_else(PoisonError::into_inner)
    .push(event);
  if let Some(waker) = WAKER.get() {
    waker.wake();
  }
}

pub(crate) fn observe() {
  let _ = WAKER.set(crate::jsc::Waker::current());
}

pub(crate) fn theme_state() -> u32 {
  let system = renderer::system_theme();
  match SOURCE.load(Ordering::Relaxed) {
    1 => system & !1,
    2 => system | 1,
    _ => system,
  }
}

/// The date, time and month patterns of the user's locale, its names of the halves of the day and of the months.
pub(crate) fn date_patterns() -> String {
  let info = |kind: u32| {
    let mut text = [0u16; 128];
    // SAFETY: the buffer is a local, and a null name is the locale of the user.
    let length = unsafe { GetLocaleInfoEx(PCWSTR::null(), kind, Some(&mut text)) };
    String::from_utf16_lossy(&text[..(length.max(1) - 1) as usize])
  };
  let or = |text: String, default: &str| match text.is_empty() {
    true => default.to_owned(),
    false => text,
  };
  // Time fields show hours and minutes, and Windows writes `tt` for the half of the day.
  let time = info(LOCALE_STIMEFORMAT);
  let separator = (time.chars())
    .find(|c| !c.is_alphabetic() && *c != ' ' && *c != '\'')
    .unwrap_or(':');
  let half_first = (time.find('t')).is_some_and(|t| time.find('h').is_some_and(|h| t < h));
  let time = match (time.contains('h'), half_first) {
    (true, true) => format!("a h{separator}mm"),
    (true, false) => format!("h{separator}mm a"),
    _ => format!("HH{separator}mm"),
  };
  let mut lines = vec![
    or(info(LOCALE_SSHORTDATE), "MM/dd/yyyy"),
    time,
    or(info(LOCALE_SYEARMONTH), "MMMM yyyy"),
    or(info(LOCALE_S1159), "AM"),
    or(info(LOCALE_S2359), "PM"),
  ];
  lines.extend((0..12).map(|month| info(LOCALE_SMONTHNAME1 + month)));
  lines.join("\n")
}

/// The folders of `app.getPath()` that the user can move, like Documents to OneDrive.
pub(crate) fn known_folder(name: &str) -> Option<PathBuf> {
  let folder = match name {
    "desktop" => FOLDERID_Desktop,
    "documents" => FOLDERID_Documents,
    "downloads" => FOLDERID_Downloads,
    "music" => FOLDERID_Music,
    "pictures" => FOLDERID_Pictures,
    "videos" => FOLDERID_Videos,
    "recent" => FOLDERID_Recent,
    _ => return None,
  };
  // SAFETY: the shell allocates the path, which is freed after the copy.
  unsafe {
    let path = SHGetKnownFolderPath(&folder, KF_FLAG_DEFAULT, None).ok()?;
    let text = path.to_string().ok();
    CoTaskMemFree(Some(path.0 as _));
    text.map(PathBuf::from)
  }
}

fn window() -> Result<HWND> {
  let hwnd = STATE.with_borrow(|state| state.window);
  if !hwnd.is_invalid() {
    return Ok(hwnd);
  }
  // SAFETY: a hidden window of this thread.
  unsafe {
    let instance = GetModuleHandleW(None)?;
    let class = WNDCLASSW {
      lpfnWndProc: Some(procedure),
      hInstance: instance.into(),
      lpszClassName: w!("OmappNative"),
      ..Default::default()
    };
    RegisterClassW(&class);
    // A top-level window, unlike a message-only one, gets the broadcasts of power, display and taskbar changes.
    let hwnd = CreateWindowExW(
      WS_EX_TOOLWINDOW,
      class.lpszClassName,
      None,
      WINDOW_STYLE::default(),
      0,
      0,
      0,
      0,
      None,
      None,
      Some(class.hInstance),
      None,
    )?;
    let taskbar = RegisterWindowMessageW(w!("TaskbarCreated"));
    STATE.with_borrow_mut(|state| {
      state.window = hwnd;
      state.taskbar = taskbar;
    });
    Ok(hwnd)
  }
}

// Shell calls can send messages to this window before they return, so the procedure skips a state in use.
fn read<R>(read: impl FnOnce(&State) -> Option<R>) -> Option<R> {
  STATE.with(|state| read(&*state.try_borrow().ok()?))
}

unsafe extern "system" fn procedure(
  hwnd: HWND,
  message: u32,
  wparam: WPARAM,
  lparam: LPARAM,
) -> LRESULT {
  match message {
    WM_HOTKEY => {
      let hotkey = wparam.0 as i32;
      if let Some(id) = read(|state| Some(state.hotkeys.iter().find(|(key, _)| *key == hotkey)?.1))
      {
        emit(json!({"type": "shortcut", "id": id}));
      }
    }
    WM_POWERBROADCAST => {
      let event = match wparam.0 as u32 {
        PBT_APMSUSPEND => Some("suspend"),
        PBT_APMRESUMEAUTOMATIC => Some("resume"),
        PBT_APMPOWERSTATUSCHANGE => {
          let battery = on_battery();
          let old = STATE.with(|state| {
            let mut state = state.try_borrow_mut().ok()?;
            state.battery.replace(battery)
          });
          old
            .filter(|old| *old != battery)
            .map(|_| if battery { "on-battery" } else { "on-ac" })
        }
        _ => None,
      };
      if let Some(event) = event {
        emit(json!({"type": "power", "event": event}));
      }
      return LRESULT(1);
    }
    // WTS_SESSION_LOCK and WTS_SESSION_UNLOCK.
    WM_WTSSESSION_CHANGE => match wparam.0 {
      7 => emit(json!({"type": "power", "event": "lock-screen"})),
      8 => emit(json!({"type": "power", "event": "unlock-screen"})),
      _ => {}
    },
    WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE
      if message != WM_SETTINGCHANGE || wparam.0 == SPI_SETWORKAREA.0 as usize =>
    {
      if read(|state| Some(state.screen)) == Some(true) {
        emit(json!({"type": "screen"}));
      }
    }
    WM_TRAY => tray_message(wparam, lparam),
    // Explorer started again, so the icons go back to the new taskbar.
    _ if message != 0 && read(|state| Some(state.taskbar)) == Some(message) => {
      STATE.with_borrow(|state| {
        for tray in &state.trays {
          add(hwnd, tray);
        }
      });
    }
    // SAFETY: the default handling of a message that this window got.
    _ => return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
  }
  LRESULT(0)
}

fn on_battery() -> bool {
  let mut status = SYSTEM_POWER_STATUS::default();
  // SAFETY: a plain query into a local.
  unsafe { GetSystemPowerStatus(&mut status) }.is_ok() && status.ACLineStatus == 0
}

fn keys(event: &mut Json) {
  // SAFETY: plain key state queries.
  let held = |key: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(key.0)) } < 0;
  event["shift"] = held(VK_SHIFT).into();
  event["control"] = held(VK_CONTROL).into();
  event["alt"] = held(VK_MENU).into();
  event["meta"] = (held(VK_LWIN) || held(VK_RWIN)).into();
}

// Screen points are device pixels, and each monitor scales its own.
fn scale_at(point: POINT) -> f64 {
  let (mut x, mut y) = (USER_DEFAULT_SCREEN_DPI, USER_DEFAULT_SCREEN_DPI);
  // SAFETY: plain monitor queries into locals.
  unsafe {
    let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
    let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
  }
  f64::from(x) / f64::from(USER_DEFAULT_SCREEN_DPI)
}

fn cursor() -> POINT {
  let mut point = POINT::default();
  // SAFETY: a plain query into a local.
  let _ = unsafe { GetCursorPos(&mut point) };
  point
}

fn fill(target: &mut [u16], text: &str) {
  let units = text.encode_utf16().take(target.len() - 1).chain([0]);
  for (slot, unit) in target.iter_mut().zip(units) {
    *slot = unit;
  }
}

// An icon of `size` pixels from a file path or a data URL, centered and scaled to fit.
fn icon(source: &str, size: u32) -> Result<HICON> {
  let bytes = match source.strip_prefix("data:") {
    Some(url) => base64.decode(
      url
        .split_once("base64,")
        .context("Expected a base64 data URL")?
        .1,
    )?,
    None => std::fs::read(source)?,
  };
  let image = image::load_from_memory(&bytes)?.into_rgba8();
  let (width, height) = image.dimensions();
  let scale = f64::from(size) / f64::from(width.max(height));
  let (width, height) = (
    ((f64::from(width) * scale).round() as u32).max(1),
    ((f64::from(height) * scale).round() as u32).max(1),
  );
  let image = image::imageops::resize(&image, width, height, image::imageops::FilterType::Triangle);
  let mut square = image::RgbaImage::new(size, size);
  image::imageops::overlay(
    &mut square,
    &image,
    i64::from((size - width) / 2),
    i64::from((size - height) / 2),
  );
  let color: Vec<u8> = (square.pixels())
    .flat_map(|pixel| [pixel[2], pixel[1], pixel[0], pixel[3]])
    .collect();
  // The mask has rows of whole 16-bit words. The alpha of the colors replaces it.
  let mask = vec![0u8; (size as usize).div_ceil(16) * 2 * size as usize];
  // SAFETY: both bitmaps have the size of the icon.
  Ok(unsafe {
    CreateIcon(
      None,
      size as i32,
      size as i32,
      1,
      32,
      mask.as_ptr(),
      color.as_ptr(),
    )?
  })
}

fn notify(hwnd: HWND, tray: &Tray, flags: NOTIFY_ICON_DATA_FLAGS) -> NOTIFYICONDATAW {
  let mut data = NOTIFYICONDATAW {
    cbSize: size_of::<NOTIFYICONDATAW>() as u32,
    hWnd: hwnd,
    uID: tray.uid,
    uFlags: flags,
    uCallbackMessage: WM_TRAY,
    hIcon: tray.icon,
    ..Default::default()
  };
  fill(&mut data.szTip, &tray.tip);
  data
}

fn add(hwnd: HWND, tray: &Tray) -> bool {
  let mut data = notify(hwnd, tray, NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP);
  data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
  // SAFETY: the data is a local.
  unsafe {
    Shell_NotifyIconW(NIM_ADD, &data).as_bool()
      && Shell_NotifyIconW(NIM_SETVERSION, &data).as_bool()
  }
}

fn bounds(hwnd: HWND, uid: u32) -> Option<Json> {
  let identifier = NOTIFYICONIDENTIFIER {
    cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
    hWnd: hwnd,
    uID: uid,
    ..Default::default()
  };
  // SAFETY: the identifier is a local.
  let rect = unsafe { Shell_NotifyIconGetRect(&identifier) }.ok()?;
  let scale = scale_at(POINT {
    x: rect.left,
    y: rect.top,
  });
  let value = |pixels: i32| (f64::from(pixels) / scale).round();
  Some(json!({
    "x": value(rect.left), "y": value(rect.top),
    "width": value(rect.right - rect.left), "height": value(rect.bottom - rect.top),
  }))
}

// With version 4, the low word of `lparam` is the event and the high word the icon. `wparam` holds the point.
fn tray_message(wparam: WPARAM, lparam: LPARAM) {
  let (event, uid) = (lparam.0 as u32 & 0xffff, (lparam.0 as u32 >> 16) & 0xffff);
  let Some((id, menu, hwnd, ignore)) = read(|state| {
    let tray = state.trays.iter().find(|tray| tray.uid == uid)?;
    Some((tray.id, tray.menu.clone(), state.window, tray.ignore))
  }) else {
    return;
  };
  let name = match event {
    WM_LBUTTONUP => "click",
    WM_LBUTTONDBLCLK if ignore => "click",
    WM_LBUTTONDBLCLK => "double-click",
    WM_CONTEXTMENU => "right-click",
    WM_MOUSEMOVE => "mouse-move",
    NIN_BALLOONSHOW => "balloon-show",
    NIN_BALLOONUSERCLICK => "balloon-click",
    NIN_BALLOONTIMEOUT | NIN_BALLOONHIDE => "balloon-closed",
    _ => return,
  };
  let mut message = json!({"type": "tray", "id": id, "event": name});
  keys(&mut message);
  if matches!(name, "click" | "double-click" | "right-click") {
    message["bounds"] = bounds(hwnd, uid).unwrap_or_default();
  }
  if matches!(name, "click" | "mouse-move") {
    let point = POINT {
      x: i32::from(wparam.0 as i16),
      y: i32::from((wparam.0 >> 16) as i16),
    };
    let scale = scale_at(point);
    message["position"] = json!({
      "x": (f64::from(point.x) / scale).floor(), "y": (f64::from(point.y) / scale).floor(),
    });
  }
  emit(message);
  if name == "right-click" && menu.is_array() {
    show_menu(&menu, hwnd, cursor());
  }
}

fn build_menu(template: &Json, clicks: &mut Vec<u64>) -> Result<HMENU> {
  // SAFETY: items go to a new menu, which owns its submenus.
  unsafe {
    let menu = CreatePopupMenu()?;
    let mut position = 0;
    for item in template.as_array().into_iter().flatten() {
      if item["visible"] == false {
        continue;
      }
      let kind = item["type"].as_str().unwrap_or("normal");
      let mut flags = if item["enabled"] == false {
        MF_GRAYED
      } else {
        MF_STRING
      };
      let id = if kind == "separator" {
        flags |= MF_SEPARATOR;
        0
      } else if item["submenu"].is_array() {
        flags |= MF_POPUP;
        build_menu(&item["submenu"], clicks)?.0 as usize
      } else {
        if kind == "checkbox" && item["checked"] == true {
          flags |= MF_CHECKED;
        }
        clicks.push(item["click"].as_u64().unwrap_or(0));
        clicks.len()
      };
      let mut label = item["label"].as_str().unwrap_or_default().to_owned();
      // The keys show after a tab, with the names of Windows.
      if let Some(accelerator) = item["accelerator"].as_str() {
        let parts = accelerator
          .split('+')
          .map(|part| match part.to_ascii_lowercase().as_str() {
            "commandorcontrol" | "cmdorctrl" | "control" | "ctrl" => "Ctrl",
            "command" | "cmd" | "super" | "meta" => "Win",
            "alt" | "option" | "altgr" => "Alt",
            "shift" => "Shift",
            "plus" => "+",
            _ => part,
          });
        label = format!("{label}\t{}", parts.collect::<Vec<_>>().join("+"));
      }
      AppendMenuW(menu, flags, id, &HSTRING::from(label))?;
      if kind == "radio" && item["checked"] == true {
        CheckMenuRadioItem(menu, position, position, position, MF_BYPOSITION.0)?;
      }
      position += 1;
    }
    Ok(menu)
  }
}

// Shows a menu at a screen point until it closes, and sends the click of its chosen item.
fn show_menu(template: &Json, owner: HWND, point: POINT) {
  let mut clicks = Vec::new();
  let menu = match build_menu(template, &mut clicks) {
    Ok(menu) => menu,
    Err(error) => return eprintln!("omapp: menu: {error:#}"),
  };
  // SAFETY: a menu of this thread, destroyed after it closes.
  let chosen = unsafe {
    // A menu closes on a click outside only when its owner is in the foreground.
    let _ = SetForegroundWindow(owner);
    let flags = TPM_RETURNCMD.0 | TPM_RIGHTBUTTON.0;
    let chosen = TrackPopupMenuEx(menu, flags, point.x, point.y, owner, None).0;
    let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
    let _ = DestroyMenu(menu);
    chosen
  };
  if let Some(click) = (chosen as usize)
    .checked_sub(1)
    .and_then(|index| clicks.get(index))
  {
    let mut event = json!({"type": "menu", "id": click});
    keys(&mut event);
    emit(event);
  }
}

// Parses an accelerator like `CmdOrCtrl+Shift+K` into the modifiers and virtual key of a hot key.
fn hotkey(accelerator: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
  let mut parts: Vec<&str> = accelerator.split('+').collect();
  let mut key = parts.pop()?;
  if key.is_empty() {
    parts.pop();
    key = "+";
  }
  let mut modifiers = MOD_NOREPEAT;
  for part in parts {
    modifiers |= match part.to_ascii_lowercase().as_str() {
      "commandorcontrol" | "cmdorctrl" | "control" | "ctrl" => MOD_CONTROL,
      "alt" | "option" | "altgr" => MOD_ALT,
      "shift" => MOD_SHIFT,
      "command" | "cmd" | "super" | "meta" => MOD_WIN,
      _ => return None,
    };
  }
  const NAMED: [(&str, u32); 34] = [
    ("plus", 0xbb),
    ("space", 0x20),
    ("tab", 0x09),
    ("capslock", 0x14),
    ("numlock", 0x90),
    ("scrolllock", 0x91),
    ("backspace", 0x08),
    ("delete", 0x2e),
    ("insert", 0x2d),
    ("return", 0x0d),
    ("enter", 0x0d),
    ("up", 0x26),
    ("down", 0x28),
    ("left", 0x25),
    ("right", 0x27),
    ("home", 0x24),
    ("end", 0x23),
    ("pageup", 0x21),
    ("pagedown", 0x22),
    ("escape", 0x1b),
    ("esc", 0x1b),
    ("volumeup", 0xaf),
    ("volumedown", 0xae),
    ("volumemute", 0xad),
    ("medianexttrack", 0xb0),
    ("mediaprevioustrack", 0xb1),
    ("mediastop", 0xb2),
    ("mediaplaypause", 0xb3),
    ("printscreen", 0x2c),
    ("numdec", 0x6e),
    ("numadd", 0x6b),
    ("numsub", 0x6d),
    ("nummult", 0x6a),
    ("numdiv", 0x6f),
  ];
  let lower = key.to_lowercase();
  let number = |prefix: &str, last: u32| {
    let number = lower.strip_prefix(prefix)?.parse::<u32>().ok();
    number.filter(|number| (u32::from(prefix == "f")..=last).contains(number))
  };
  let key = if let Some((_, key)) = NAMED.iter().find(|(name, _)| *name == lower) {
    *key
  } else if let Some(number) = number("f", 24) {
    0x6f + number
  } else if let Some(number) = number("num", 9) {
    0x60 + number
  } else {
    // Other keys are one character of the keyboard layout, which may need Shift.
    let mut units = lower.encode_utf16();
    let (Some(unit), None) = (units.next(), units.next()) else {
      return None;
    };
    // SAFETY: a plain layout query.
    let scan = unsafe { VkKeyScanW(unit) } as u16;
    if scan == u16::MAX {
      return None;
    }
    if scan & 0x100 != 0 {
      modifiers |= MOD_SHIFT;
    }
    u32::from(scan & 0xff)
  };
  Some((modifiers, key))
}

fn registry(key: &str, name: Option<&str>) -> Option<String> {
  let (key, name) = (HSTRING::from(key), name.map(HSTRING::from));
  let name = name
    .as_ref()
    .map_or(PCWSTR::null(), |name| PCWSTR(name.as_ptr()));
  let mut size = 0;
  // SAFETY: the first call measures the value, and the second fills a buffer of that size.
  unsafe {
    let flags = RRF_RT_REG_SZ;
    RegGetValueW(
      HKEY_CURRENT_USER,
      &key,
      name,
      flags,
      None,
      None,
      Some(&mut size),
    )
    .ok()
    .ok()?;
    let mut data = vec![0u16; size as usize / 2];
    let target = Some(data.as_mut_ptr().cast());
    RegGetValueW(
      HKEY_CURRENT_USER,
      &key,
      name,
      flags,
      None,
      target,
      Some(&mut size),
    )
    .ok()
    .ok()?;
    Some(String::from_utf16_lossy(
      &data[..(size as usize / 2).saturating_sub(1)],
    ))
  }
}

fn set_registry(key: &str, name: Option<&str>, value: &str) -> Result<()> {
  let name = name.map(HSTRING::from);
  let name = name
    .as_ref()
    .map_or(PCWSTR::null(), |name| PCWSTR(name.as_ptr()));
  let data: Vec<u16> = value.encode_utf16().chain([0]).collect();
  // SAFETY: the value is a local string with its NUL.
  unsafe {
    let size = (data.len() * 2) as u32;
    RegSetKeyValueW(
      HKEY_CURRENT_USER,
      &HSTRING::from(key),
      name,
      REG_SZ.0,
      Some(data.as_ptr().cast()),
      size,
    )
    .ok()?;
  }
  Ok(())
}

fn file_dialog(open: bool, args: &Json, owner: isize) -> Result<Json> {
  let has = |name: &str| {
    args["properties"]
      .as_array()
      .is_some_and(|list| list.iter().any(|item| item == name))
  };
  let filters: Vec<(HSTRING, HSTRING)> = (args["filters"].as_array().into_iter().flatten())
    .map(|filter| {
      let extensions = filter["extensions"].as_array().into_iter().flatten();
      let patterns = extensions
        .filter_map(Json::as_str)
        .map(|extension| match extension {
          "*" => "*.*".to_owned(),
          extension => format!("*.{extension}"),
        });
      let spec = patterns.collect::<Vec<_>>().join(";");
      let name = filter["name"].as_str().unwrap_or(&spec);
      (HSTRING::from(name), HSTRING::from(spec.as_str()))
    })
    .collect();
  // SAFETY: COM calls on this thread, and the texts live until the dialog closes.
  unsafe {
    let class = if open {
      &FileOpenDialog
    } else {
      &FileSaveDialog
    };
    let dialog: IFileDialog = CoCreateInstance(class, None, CLSCTX_INPROC_SERVER)?;
    let mut options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR;
    for (name, option, both) in [
      ("openDirectory", FOS_PICKFOLDERS, false),
      ("multiSelections", FOS_ALLOWMULTISELECT, false),
      ("showHiddenFiles", FOS_FORCESHOWHIDDEN, true),
      ("dontAddToRecent", FOS_DONTADDTORECENT, true),
    ] {
      if has(name) && (open || both) {
        options |= option;
      }
    }
    if !open {
      options |= FOS_OVERWRITEPROMPT;
    }
    dialog.SetOptions(options)?;
    if let Some(title) = args["title"].as_str() {
      dialog.SetTitle(&HSTRING::from(title))?;
    }
    if let Some(label) = args["buttonLabel"].as_str() {
      dialog.SetOkButtonLabel(&HSTRING::from(label))?;
    }
    if !filters.is_empty() {
      let specs: Vec<_> = (filters.iter())
        .map(|(name, spec)| COMDLG_FILTERSPEC {
          pszName: PCWSTR(name.as_ptr()),
          pszSpec: PCWSTR(spec.as_ptr()),
        })
        .collect();
      dialog.SetFileTypes(&specs)?;
      // A typed name without an extension gets the first one of the filters.
      if let Some(extension) = args["filters"][0]["extensions"][0]
        .as_str()
        .filter(|e| *e != "*")
      {
        dialog.SetDefaultExtension(&HSTRING::from(extension))?;
      }
    }
    if let Some(path) = args["defaultPath"].as_str().filter(|path| !path.is_empty()) {
      let path = std::path::absolute(path)?;
      let (folder, name) = match path.is_dir() {
        true => (Some(path.as_path()), None),
        false => (
          path.parent().filter(|parent| parent.is_dir()),
          path.file_name(),
        ),
      };
      if let Some(folder) = folder {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(folder), None)?;
        dialog.SetFolder(&item)?;
      }
      if let Some(name) = name {
        dialog.SetFileName(&HSTRING::from(name))?;
      }
    }
    let owner = Some(HWND(owner as _)).filter(|owner| !owner.is_invalid());
    match dialog.Show(owner) {
      Err(error) if error.code() == ERROR_CANCELLED.to_hresult() => {
        return Ok(match open {
          true => json!({"canceled": true, "filePaths": []}),
          false => json!({"canceled": true, "filePath": null}),
        });
      }
      result => result?,
    }
    let path = |item: IShellItem| -> Result<String> {
      let name = item.GetDisplayName(SIGDN_FILESYSPATH)?;
      let path = name.to_string();
      CoTaskMemFree(Some(name.0 as _));
      Ok(path?)
    };
    Ok(match open {
      true => {
        let items = dialog.cast::<IFileOpenDialog>()?.GetResults()?;
        let paths = (0..items.GetCount()?).map(|index| path(items.GetItemAt(index)?));
        json!({"canceled": false, "filePaths": paths.collect::<Result<Vec<_>>>()?})
      }
      false => json!({"canceled": false, "filePath": path(dialog.GetResult()?)?}),
    })
  }
}

fn message_box(args: &Json, owner: isize) -> Json {
  type TaskDialog =
    unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut BOOL) -> HRESULT;
  let mut buttons: Vec<HSTRING> = (args["buttons"].as_array().into_iter().flatten())
    .filter_map(Json::as_str)
    .map(HSTRING::from)
    .collect();
  if buttons.is_empty() {
    buttons.push(HSTRING::from("OK"));
  }
  // As in Electron, Escape answers the first button named Cancel or No, or else the first one.
  let cancel = args["cancelId"].as_u64().map_or_else(
    || {
      (buttons.iter())
        .position(|label| matches!(label.to_string().to_lowercase().as_str(), "cancel" | "no"))
        .unwrap_or(0)
    },
    |id| id as usize,
  );
  let default = args["defaultId"].as_u64().unwrap_or(0) as usize;
  let text = |name: &str| HSTRING::from(args[name].as_str().unwrap_or_default());
  let (title, message, detail, checkbox) = (
    text("title"),
    text("message"),
    text("detail"),
    text("checkboxLabel"),
  );
  let pointer = |text: &HSTRING| match text.is_empty() {
    true => PCWSTR::null(),
    false => PCWSTR(text.as_ptr()),
  };
  let mut checked = BOOL::from(args["checkboxChecked"] == true);
  let owner = HWND(owner as _);
  let kind = args["type"].as_str().unwrap_or_default();
  // SAFETY: the texts live until the dialog closes. Only an exe with the manifest of Common Controls 6 has
  // TaskDialogIndirect, so it is looked up.
  let response = unsafe {
    let found = LoadLibraryW(w!("comctl32.dll"))
      .ok()
      .and_then(|module| GetProcAddress(module, s!("TaskDialogIndirect")));
    match found {
      Some(function) => {
        let items: Vec<_> = (buttons.iter().enumerate())
          .map(|(index, label)| TASKDIALOG_BUTTON {
            nButtonID: 100 + index as i32,
            pszButtonText: PCWSTR(label.as_ptr()),
          })
          .collect();
        let mut flags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW;
        if checked.as_bool() {
          flags |= TDF_VERIFICATION_FLAG_CHECKED;
        }
        let icon = match kind {
          "error" => TD_ERROR_ICON,
          "warning" => TD_WARNING_ICON,
          "info" => TD_INFORMATION_ICON,
          _ => PCWSTR::null(),
        };
        let config = TASKDIALOGCONFIG {
          cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
          hwndParent: owner,
          dwFlags: flags,
          pszWindowTitle: pointer(&title),
          Anonymous1: TASKDIALOGCONFIG_0 { pszMainIcon: icon },
          pszMainInstruction: pointer(&message),
          pszContent: pointer(&detail),
          cButtons: items.len() as u32,
          pButtons: items.as_ptr(),
          nDefaultButton: 100 + default as i32,
          pszVerificationText: pointer(&checkbox),
          ..Default::default()
        };
        let function: TaskDialog = std::mem::transmute(function);
        let mut pressed = 0;
        let shown = function(&config, &mut pressed, std::ptr::null_mut(), &mut checked).is_ok();
        match shown && pressed >= 100 {
          true => pressed as usize - 100,
          false => cancel,
        }
      }
      None => {
        // Without Common Controls 6, the box has OK, or OK and Cancel when there are more buttons.
        let text = match detail.is_empty() {
          true => message.clone(),
          false => HSTRING::from(format!("{message}\n\n{detail}")),
        };
        let icon = match kind {
          "error" => MB_ICONERROR,
          "warning" => MB_ICONWARNING,
          "info" => MB_ICONINFORMATION,
          _ => MB_OK,
        };
        let buttons = if buttons.len() > 1 {
          MB_OKCANCEL
        } else {
          MB_OK
        };
        let owner = Some(owner).filter(|owner| !owner.is_invalid());
        match MessageBoxW(owner, &text, pointer(&title), buttons | icon) {
          IDCANCEL => cancel,
          _ => default,
        }
      }
    }
  };
  json!({
    "response": response, "checkboxChecked": checked.as_bool(),
    "input": args["input"].as_str().unwrap_or_default(),
  })
}

fn tray(operation: &str, args: &Json) -> Result<Json> {
  let id = args["id"].as_u64().unwrap_or_default();
  let hwnd = window()?;
  // SAFETY: a scale query of a plain system setting.
  let small = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) } as u32;
  let image = |size: u32| match args["image"].as_str().unwrap_or_default() {
    "" => Ok(HICON::default()),
    image => icon(image, size).context("Cannot load the tray image"),
  };
  if operation == "tray.create" {
    ensure!(
      STATE.with_borrow(|state| !state.trays.iter().any(|tray| tray.id == id)),
      "Tray already exists"
    );
    let uid = STATE.with_borrow_mut(|state| {
      state.next_tray = state.next_tray % 0xffff + 1;
      state.next_tray
    });
    let tray = Tray {
      id,
      uid,
      icon: image(small)?,
      balloon: HICON::default(),
      tip: String::new(),
      title: String::new(),
      guid: args["guid"].clone(),
      menu: Json::Null,
      ignore: false,
    };
    if !add(hwnd, &tray) {
      // SAFETY: the icon is not in use.
      let _ = unsafe { DestroyIcon(tray.icon) };
      anyhow::bail!("Cannot add the tray icon");
    }
    STATE.with_borrow_mut(|state| state.trays.push(tray));
    return Ok(Json::Null);
  }
  let found = STATE.with_borrow(|state| {
    let tray = state.trays.iter().find(|tray| tray.id == id)?;
    Some((tray.uid, tray.menu.clone()))
  });
  let (uid, menu) = found.context("Tray is destroyed")?;
  let update = |change: &dyn Fn(&mut Tray)| {
    STATE.with_borrow_mut(|state| {
      if let Some(tray) = state.trays.iter_mut().find(|tray| tray.id == id) {
        change(tray);
      }
    });
  };
  let modify = |flags: NOTIFY_ICON_DATA_FLAGS, change: &dyn Fn(&mut NOTIFYICONDATAW)| {
    let data = STATE.with_borrow(|state| {
      let tray = state.trays.iter().find(|tray| tray.id == id)?;
      let mut data = notify(hwnd, tray, flags);
      change(&mut data);
      Some(data)
    });
    // SAFETY: the data is a local.
    data.is_some_and(|data| unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool())
  };
  let text = || args["text"].as_str().unwrap_or_default().to_owned();
  Ok(match operation {
    "tray.image" => {
      let icon = image(small)?;
      let old = Cell::new(HICON::default());
      update(&|tray| old.set(std::mem::replace(&mut tray.icon, icon)));
      modify(NIF_ICON, &|_| {});
      // SAFETY: the shell has the new icon.
      let _ = unsafe { DestroyIcon(old.get()) };
      Json::Null
    }
    "tray.toolTip" => {
      let tip = text();
      update(&|tray| tray.tip.clone_from(&tip));
      modify(NIF_TIP | NIF_SHOWTIP, &|_| {});
      Json::Null
    }
    "tray.balloon" => {
      let custom = match args["icon"].as_str().filter(|icon| !icon.is_empty()) {
        // SAFETY: a scale query of a plain system setting.
        Some(source) => icon(
          source,
          unsafe { GetSystemMetricsForDpi(SM_CXICON, GetDpiForSystem()) } as u32,
        )?,
        None => HICON::default(),
      };
      let old = Cell::new(HICON::default());
      update(&|tray| old.set(std::mem::replace(&mut tray.balloon, custom)));
      let title = args["title"].as_str().unwrap_or_default();
      let content = args["content"].as_str().unwrap_or_default();
      modify(NIF_INFO, &|data| {
        fill(&mut data.szInfoTitle, title);
        // An empty text removes the balloon.
        fill(&mut data.szInfo, content);
        data.hBalloonIcon = custom;
        let mut flags = match args["iconType"].as_str() {
          Some("none") => NIIF_NONE,
          Some("info") => NIIF_INFO,
          Some("warning") => NIIF_WARNING,
          Some("error") => NIIF_ERROR,
          _ => NIIF_USER,
        };
        if flags == NIIF_USER && args["largeIcon"] != false {
          flags |= NIIF_LARGE_ICON;
        }
        if args["noSound"] == true {
          flags |= NIIF_NOSOUND;
        }
        if args["respectQuietTime"] == true {
          flags |= NIIF_RESPECT_QUIET_TIME;
        }
        data.dwInfoFlags = flags;
      });
      // SAFETY: the shell has the new icon.
      let _ = unsafe { DestroyIcon(old.get()) };
      Json::Null
    }
    "tray.focus" => {
      let data = STATE.with_borrow(|state| {
        let tray = state.trays.iter().find(|tray| tray.id == id)?;
        Some(notify(hwnd, tray, NOTIFY_ICON_DATA_FLAGS(0)))
      });
      // SAFETY: the data is a local.
      if let Some(data) = data {
        let _ = unsafe { Shell_NotifyIconW(NIM_SETFOCUS, &data) };
      }
      Json::Null
    }
    "tray.title" => {
      let title = text();
      update(&|tray| tray.title.clone_from(&title));
      Json::Null
    }
    "tray.getTitle" => STATE.with_borrow(|state| {
      let tray = state.trays.iter().find(|tray| tray.id == id);
      tray.map(|tray| tray.title.clone()).into()
    }),
    "tray.guid" => STATE.with_borrow(|state| {
      let tray = state.trays.iter().find(|tray| tray.id == id);
      tray.map_or(Json::Null, |tray| tray.guid.clone())
    }),
    "tray.ignoreDoubleClick" => {
      let ignore = args["ignore"] == true;
      update(&|tray| tray.ignore = ignore);
      Json::Null
    }
    "tray.getIgnoreDoubleClick" => STATE.with_borrow(|state| {
      let tray = state.trays.iter().find(|tray| tray.id == id);
      tray.is_some_and(|tray| tray.ignore).into()
    }),
    "tray.bounds" => bounds(hwnd, uid).unwrap_or_default(),
    "tray.menu" => {
      let template = args["template"].clone();
      update(&|tray| tray.menu.clone_from(&template));
      Json::Null
    }
    "tray.popup" => {
      let template = match &args["template"] {
        Json::Null => menu,
        template => template.clone(),
      };
      let request = args["request"].clone();
      let point = cursor();
      renderer::post_main_after(Duration::ZERO, move || {
        if template.is_array() {
          show_menu(&template, hwnd, point);
        }
        emit(json!({"type": "tray", "id": id, "request": request}));
      });
      Json::Null
    }
    // SAFETY: closes the menu of this thread, if one is open.
    "tray.close" => {
      let _ = unsafe { EndMenu() };
      Json::Null
    }
    "tray.destroy" => {
      let tray = STATE.with_borrow_mut(|state| {
        let index = state.trays.iter().position(|tray| tray.id == id)?;
        Some(state.trays.remove(index))
      });
      if let Some(tray) = tray {
        let data = notify(hwnd, &tray, NOTIFY_ICON_DATA_FLAGS(0));
        // SAFETY: the shell drops the icon before the handles go.
        unsafe {
          let _ = Shell_NotifyIconW(NIM_DELETE, &data);
          let _ = DestroyIcon(tray.icon);
          let _ = DestroyIcon(tray.balloon);
        }
      }
      Json::Null
    }
    // A pressed image is for the menu bar of macOS.
    _ => Json::Null,
  })
}

/// The operations of `native_call` that Windows has, or `None`.
pub(crate) fn call(operation: &str, args: &Json) -> Result<Option<Json>> {
  // The theme that `poll` reported last. An event comes for each change after the first poll.
  static SEEN: AtomicU32 = AtomicU32::new(u32::MAX);
  let text = || args.as_str().unwrap_or_default();
  Ok(Some(match operation {
    "poll" => {
      let mut events = std::mem::take(&mut *EVENTS.lock().unwrap_or_else(PoisonError::into_inner));
      let state = theme_state();
      let seen = SEEN.swap(state, Ordering::Relaxed);
      if seen != u32::MAX && seen != state {
        events.push(json!({"type": "theme"}));
      }
      events.into()
    }
    "theme.get" => {
      let state = theme_state();
      let (dark, contrast) = (state & 1 != 0, state & 2 != 0);
      json!({
        "themeSource": SOURCES[usize::from(SOURCE.load(Ordering::Relaxed))],
        "shouldUseDarkColors": dark, "shouldUseHighContrastColors": contrast,
        "shouldUseDarkColorsForSystemIntegratedUI": dark, "shouldUseInvertedColorScheme": false,
        "inForcedColorsMode": contrast, "prefersReducedTransparency": state & 8 != 0,
        "shouldDifferentiateWithoutColor": false,
      })
    }
    "theme.set" => {
      let source = (SOURCES.iter())
        .position(|source| *source == text())
        .context("Invalid theme source")?;
      let old = theme_state();
      SOURCE.store(source as u8, Ordering::Relaxed);
      if theme_state() != old {
        emit(json!({"type": "theme"}));
      }
      Json::Null
    }
    "shell.openExternal" | "shell.openPath" => {
      let target = match operation {
        "shell.openPath" => std::path::absolute(text())?,
        _ => PathBuf::from(text()),
      };
      if operation == "shell.openPath" && !target.exists() {
        return Ok(Some(false.into()));
      }
      // SAFETY: the texts are locals. A result above 32 is a success.
      let result = unsafe {
        let target = HSTRING::from(target.as_path());
        ShellExecuteW(
          None,
          w!("open"),
          &target,
          PCWSTR::null(),
          PCWSTR::null(),
          SW_SHOWNORMAL,
        )
      };
      (result.0 as isize > 32).into()
    }
    "shell.showItemInFolder" => {
      let path = HSTRING::from(std::path::absolute(text())?.as_path());
      // SAFETY: the item list is freed after use. With no items, the folder of the item opens with it selected.
      unsafe {
        let mut item = std::ptr::null_mut();
        SHParseDisplayName(&path, None, &mut item, 0, None)?;
        let shown = SHOpenFolderAndSelectItems(item, None, 0);
        ILFree(Some(item));
        shown?;
      }
      Json::Null
    }
    // Without FOF_NOCONFIRMATION, the shell asks before it deletes an item that can't go to the Recycle Bin.
    "shell.trash" => {
      let path = std::path::absolute(text())?;
      ensure!(
        path.symlink_metadata().is_ok(),
        "Cannot find {}",
        path.display()
      );
      let from: Vec<u16> = path.as_os_str().encode_wide().chain([0, 0]).collect();
      let mut operation = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOERRORUI | FOF_SILENT).0 as u16,
        ..Default::default()
      };
      // SAFETY: the list of paths is a local with two NULs at its end.
      let result = unsafe { SHFileOperationW(&mut operation) };
      ensure!(
        result == 0 && !operation.fAnyOperationsAborted.as_bool(),
        "Cannot move the item to the trash"
      );
      Json::Null
    }
    "shell.beep" => {
      // SAFETY: plays the default sound.
      let _ = unsafe { MessageBeep(MB_OK.0) };
      Json::Null
    }
    "dialog.open" | "dialog.save" | "dialog.message" => {
      // SAFETY: a plain query of this thread.
      let owner = unsafe { GetActiveWindow() }.0 as isize;
      let (open, message) = (operation == "dialog.open", operation == "dialog.message");
      let run = move |args: &Json| match message {
        true => Ok(message_box(args, owner)),
        false => file_dialog(open, args, owner),
      };
      let Some(id) = args["async"].as_u64() else {
        return run(args).map(Some);
      };
      let args = args.clone();
      std::thread::Builder::new()
        .name("omapp-dialog".into())
        .spawn(move || {
          // SAFETY: COM for the dialog, on its own thread.
          let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
          let value = run(&args).unwrap_or_else(|error| {
            eprintln!("omapp: dialog: {error:#}");
            json!({"canceled": true, "filePaths": [], "filePath": null})
          });
          // SAFETY: the dialog is closed.
          unsafe { CoUninitialize() };
          emit(json!({"type": "reply", "id": id, "value": value}));
        })?;
      Json::Null
    }
    "safeStorage.available" => true.into(),
    "safeStorage.encrypt" | "safeStorage.decrypt" => {
      let encrypt = operation == "safeStorage.encrypt";
      let input = match encrypt {
        true => text().as_bytes().to_vec(),
        false => base64.decode(text())?,
      };
      let blob = CRYPT_INTEGER_BLOB {
        cbData: input.len() as u32,
        pbData: input.as_ptr().cast_mut(),
      };
      let mut out = CRYPT_INTEGER_BLOB::default();
      // SAFETY: DPAPI reads the local input and allocates the output, which is freed after the copy.
      let bytes = unsafe {
        let flags = CRYPTPROTECT_UI_FORBIDDEN;
        match encrypt {
          true => CryptProtectData(&blob, PCWSTR::null(), None, None, None, flags, &mut out),
          false => CryptUnprotectData(&blob, None, None, None, None, flags, &mut out),
        }
        .context("Encrypted data is invalid or of another user")?;
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(out.pbData.cast())));
        bytes
      };
      match encrypt {
        true => base64.encode(bytes).into(),
        false => String::from_utf8(bytes)
          .ok()
          .context("Decrypted data is not UTF-8")?
          .into(),
      }
    }
    "app.locale" => {
      let mut name = [0u16; LOCALE_NAME_MAX_LENGTH as usize];
      // SAFETY: plain queries into local buffers, the second one of the measured size.
      let (system, mut languages) = unsafe {
        let length = GetUserDefaultLocaleName(&mut name);
        let system = String::from_utf16_lossy(&name[..(length.max(1) - 1) as usize]);
        let (mut count, mut size) = (0, 0);
        let mut list = Vec::new();
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut size).is_ok() {
          list = vec![0u16; size as usize];
          let buffer = Some(PWSTR(list.as_mut_ptr()));
          if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, buffer, &mut size).is_err()
          {
            list.clear();
          }
        }
        let languages = list
          .split(|&unit| unit == 0)
          .filter(|name| !name.is_empty());
        (
          system,
          languages.map(String::from_utf16_lossy).collect::<Vec<_>>(),
        )
      };
      if languages.is_empty() {
        languages.push(system.clone());
      }
      json!({"system": system, "languages": languages})
    }
    "app.loginItem" => {
      const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
      let exe = std::env::current_exe()?;
      let name = exe
        .file_stem()
        .context("Expected the app name")?
        .to_string_lossy()
        .into_owned();
      let command = format!("\"{}\"", exe.display());
      match args.as_bool() {
        Some(true) => set_registry(RUN, Some(&name), &command)?,
        // SAFETY: plain registry calls with local strings.
        Some(false) => unsafe {
          let _ = RegDeleteKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(RUN),
            &HSTRING::from(name.as_str()),
          );
        },
        None => {}
      }
      let open = registry(RUN, Some(&name)).is_some_and(|value| value == command);
      json!({"openAtLogin": open, "executableWillLaunchAtLogin": open})
    }
    "app.protocolClient" => {
      let scheme = args["scheme"].as_str().unwrap_or_default();
      ensure!(
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
          && scheme
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"+.-".contains(&c)),
        "Invalid protocol scheme"
      );
      let key = format!(r"Software\Classes\{scheme}");
      let open = format!(r"{key}\shell\open\command");
      let command = format!("\"{}\" \"%1\"", std::env::current_exe()?.display());
      let ours = registry(&open, None).is_some_and(|value| value == command);
      match args["action"].as_str() {
        Some("set") => {
          set_registry(&key, None, &format!("URL:{scheme}"))?;
          set_registry(&key, Some("URL Protocol"), "")?;
          set_registry(&open, None, &command)?;
          true
        }
        // Only the app that the scheme opens removes it.
        // SAFETY: a plain registry call with a local string.
        Some("remove") => {
          ours && unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) }.is_ok()
        }
        _ => ours,
      }
      .into()
    }
    "app.recentDocument" => {
      // SAFETY: the path is a local string.
      match args.as_str() {
        Some(path) => unsafe {
          let path = HSTRING::from(std::path::absolute(path)?.as_path());
          SHAddToRecentDocs(SHARD_PATHW.0 as u32, Some(path.as_ptr().cast()));
        },
        None => unsafe { SHAddToRecentDocs(0, None) },
      }
      Json::Null
    }
    // Windows opens the emoji panel for Win and period, as Chromium sends it.
    "app.emojiPanel" => {
      let key = |key: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
          ki: KEYBDINPUT {
            wVk: key,
            dwFlags: flags,
            ..Default::default()
          },
        },
      };
      let (down, up) = (KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP);
      let keys = [
        key(VK_LWIN, down),
        key(VK_OEM_PERIOD, down),
        key(VK_OEM_PERIOD, up),
        key(VK_LWIN, up),
      ];
      // SAFETY: the inputs are locals of the given size.
      unsafe { SendInput(&keys, size_of::<INPUT>() as i32) };
      Json::Null
    }
    // An x64 build on Windows on Arm runs under emulation, which IsWow64Process2 shows only by the machine.
    "app.translated" => {
      let (mut process, mut native) = (IMAGE_FILE_MACHINE(0), IMAGE_FILE_MACHINE(0));
      // SAFETY: a plain query of this process into locals.
      let known =
        unsafe { IsWow64Process2(GetCurrentProcess(), &mut process, Some(&mut native)) }.is_ok();
      (known && native == IMAGE_FILE_MACHINE_ARM64 && !cfg!(target_arch = "aarch64")).into()
    }
    "app.userModelId" => {
      // SAFETY: the id is a local string.
      unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(text()))? };
      Json::Null
    }
    "prefs.accent" => {
      let color = renderer::accent_color().context("Cannot read the accent color")?;
      format!("#{:06X}FF", color & 0xff_ffff).into()
    }
    "power.init" => {
      let hwnd = window()?;
      if !STATE.with_borrow_mut(|state| std::mem::replace(&mut state.power, true)) {
        let battery = on_battery();
        STATE.with_borrow_mut(|state| state.battery = Some(battery));
        // SAFETY: the window lives as long as the process.
        unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION)? };
      }
      Json::Null
    }
    "power.battery" => on_battery().into(),
    "power.idle" => {
      let mut input = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
      };
      // SAFETY: plain queries into a local.
      let idle = unsafe {
        let _ = GetLastInputInfo(&mut input);
        GetTickCount().wrapping_sub(input.dwTime)
      };
      (f64::from(idle) / 1000.).into()
    }
    "power.thermal" => "unknown".into(),
    // A power request holds for the process, unlike SetThreadExecutionState, which holds for one thread.
    "power.block" => {
      let mut reason: Vec<u16> = "Power save blocker\0".encode_utf16().collect();
      let context = REASON_CONTEXT {
        Version: POWER_REQUEST_CONTEXT_VERSION,
        Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
        Reason: REASON_CONTEXT_0 {
          SimpleReasonString: PWSTR(reason.as_mut_ptr()),
        },
      };
      let kind = match args.as_bool() {
        Some(true) => PowerRequestDisplayRequired,
        _ => PowerRequestSystemRequired,
      };
      // SAFETY: the request is closed when it stops.
      let request = unsafe {
        let request = PowerCreateRequest(&context)?;
        if let Err(error) = PowerSetRequest(request, kind) {
          let _ = CloseHandle(request);
          return Err(error.into());
        }
        request
      };
      STATE
        .with_borrow_mut(|state| {
          state.next_blocker = state.next_blocker % u64::from(u32::MAX) + 1;
          state.blockers.push((state.next_blocker, request, kind));
          state.next_blocker
        })
        .into()
    }
    "power.unblock" => {
      let blocker = STATE.with_borrow_mut(|state| {
        let index = (state.blockers.iter()).position(|(id, ..)| Some(*id) == args.as_u64())?;
        Some(state.blockers.remove(index))
      });
      if let Some((_, request, kind)) = blocker {
        // SAFETY: the request of this blocker, which ends here.
        unsafe {
          let _ = PowerClearRequest(request, kind);
          let _ = CloseHandle(request);
        }
      }
      Json::Null
    }
    "shortcut.register" => {
      let accelerator = args["accelerator"].as_str().unwrap_or_default();
      let (modifiers, key) = hotkey(accelerator).context("Unsupported shortcut accelerator")?;
      let hwnd = window()?;
      // Applications get the hot key ids below 0xC000.
      let hotkey = STATE.with_borrow(|state| {
        (1..0xc000).find(|id| !state.hotkeys.iter().any(|(used, _)| used == id))
      });
      let hotkey = hotkey.context("Too many global shortcuts")?;
      // SAFETY: a hot key of the window of this thread. It fails when another app has the keys.
      let registered = unsafe { RegisterHotKey(Some(hwnd), hotkey, modifiers, key) }.is_ok();
      if registered {
        let id = args["id"].as_u64().unwrap_or_default();
        STATE.with_borrow_mut(|state| state.hotkeys.push((hotkey, id)));
      }
      registered.into()
    }
    "shortcut.unregister" => {
      let (hwnd, hotkeys) = STATE.with_borrow_mut(|state| {
        let (gone, kept) =
          (state.hotkeys.drain(..)).partition(|(_, id)| Some(*id) == args.as_u64());
        state.hotkeys = kept;
        (state.window, gone)
      });
      for (hotkey, _) in hotkeys {
        // SAFETY: a hot key of the window of this thread.
        let _ = unsafe { UnregisterHotKey(Some(hwnd), hotkey) };
      }
      Json::Null
    }
    "menu.popup" => {
      // SAFETY: plain window queries of this thread.
      let (owner, point) = unsafe {
        let active = GetActiveWindow();
        let owner = if active.is_invalid() {
          window()?
        } else {
          active
        };
        let point = match (args["x"].as_f64(), args["y"].as_f64()) {
          (Some(x), Some(y)) if !active.is_invalid() => {
            let scale = f64::from(GetDpiForWindow(active)) / f64::from(USER_DEFAULT_SCREEN_DPI);
            let mut point = POINT {
              x: (x * scale).round() as i32,
              y: (y * scale).round() as i32,
            };
            let _ = ClientToScreen(active, &mut point);
            point
          }
          _ => cursor(),
        };
        (owner, point)
      };
      let template = args["template"].clone();
      let request = args["request"].clone();
      // As on macOS, the menu opens after this call returns.
      renderer::post_main_after(Duration::ZERO, move || {
        show_menu(&template, owner, point);
        emit(json!({"type": "popup", "id": request}));
      });
      Json::Null
    }
    operation if operation.starts_with("tray.") => tray(operation, args)?,
    "screen.displays" => {
      if args["watch"] == true {
        window()?;
        STATE.with_borrow_mut(|state| state.screen = true);
      }
      unsafe extern "system" fn each(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        list: LPARAM,
      ) -> BOOL {
        // SAFETY: `list` is the vector of the caller.
        unsafe { (*(list.0 as *mut Vec<HMONITOR>)).push(monitor) };
        TRUE
      }
      let mut monitors: Vec<HMONITOR> = Vec::new();
      // SAFETY: the callback fills the local list before this returns.
      let _ =
        unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut monitors as isize)) };
      // The renderer reads the same switch, like Chrome's `--force-device-scale-factor`.
      let forced = std::env::var("OMAPP_FORCE_DEVICE_SCALE_FACTOR")
        .ok()
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|scale| *scale > 0.);
      let mut displays: Vec<(bool, Json)> = (monitors.into_iter())
        .filter_map(|monitor| {
          let mut info = MONITORINFOEXW::default();
          info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
          let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
          };
          let (mut x, mut y) = (USER_DEFAULT_SCREEN_DPI, USER_DEFAULT_SCREEN_DPI);
          // SAFETY: plain monitor queries into sized locals.
          let rotation = unsafe {
            GetMonitorInfoW(monitor, (&raw mut info).cast()).as_bool().then_some(())?;
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            let _ = EnumDisplaySettingsW(PCWSTR(info.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode);
            mode.Anonymous1.Anonymous2.dmDisplayOrientation.0 * 90
          };
          let scale = forced.unwrap_or(f64::from(x) / f64::from(USER_DEFAULT_SCREEN_DPI));
          let length = info.szDevice.iter().position(|&unit| unit == 0).unwrap_or(32);
          let device = String::from_utf16_lossy(&info.szDevice[..length]);
          // `\\.\DISPLAY1` has the id 1.
          let id = device.trim_start_matches(|c: char| !c.is_ascii_digit()).parse::<u64>().unwrap_or(0);
          let value = |pixels: i32| (f64::from(pixels) / scale).round();
          let rect = |rect: RECT| {
            json!({
              "x": value(rect.left), "y": value(rect.top),
              "width": value(rect.right - rect.left), "height": value(rect.bottom - rect.top),
            })
          };
          let size = |rect: RECT| {
            json!({"width": value(rect.right - rect.left), "height": value(rect.bottom - rect.top)})
          };
          let (bounds, work) = (info.monitorInfo.rcMonitor, info.monitorInfo.rcWork);
          let primary = info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0;
          Some((primary, json!({
            "id": id, "label": "", "bounds": rect(bounds), "workArea": rect(work), "size": size(bounds),
            "workAreaSize": size(work), "scaleFactor": scale, "rotation": rotation, "internal": false,
            "monochrome": false, "accelerometerSupport": "unknown", "touchSupport": "unknown",
            "colorDepth": mode.dmBitsPerPel, "depthPerComponent": 8, "colorSpace": "",
            "displayFrequency": mode.dmDisplayFrequency, "detected": true,
          })))
        })
        .collect();
      displays.sort_by_key(|(primary, _)| !primary);
      displays
        .into_iter()
        .map(|(_, display)| display)
        .collect::<Vec<_>>()
        .into()
    }
    "screen.cursor" => {
      let point = cursor();
      let scale = scale_at(point);
      json!({"x": (f64::from(point.x) / scale).floor(), "y": (f64::from(point.y) / scale).floor()})
    }
    _ => return Ok(None),
  }))
}

#[cfg(test)]
mod tests {
  #[test]
  fn accelerators_become_hot_keys() {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let key = |accelerator| super::hotkey(accelerator).map(|(modifiers, key)| (modifiers.0, key));
    let control = (MOD_NOREPEAT | MOD_CONTROL).0;
    assert_eq!(key("CmdOrCtrl+K"), Some((control, 0x4b)));
    assert_eq!(
      key("Ctrl+Shift+F12"),
      Some(((MOD_NOREPEAT | MOD_CONTROL | MOD_SHIFT).0, 0x7b))
    );
    assert_eq!(key("Super+Space"), Some(((MOD_NOREPEAT | MOD_WIN).0, 0x20)));
    assert_eq!(key("MediaPlayPause"), Some((MOD_NOREPEAT.0, 0xb3)));
    assert_eq!(key("Alt+num5"), Some(((MOD_NOREPEAT | MOD_ALT).0, 0x65)));
    assert_eq!(key("Hyper+K"), None);
    assert_eq!(key("Ctrl+Nope"), None);
  }

  #[test]
  fn date_patterns_have_all_lines() {
    let patterns = super::date_patterns();
    let lines: Vec<_> = patterns.lines().collect();
    assert_eq!(lines.len(), 17, "{patterns}");
    assert!(
      lines[1].contains("mm") && lines[0].contains('d'),
      "{patterns}"
    );
  }
}
