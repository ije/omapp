// The desktop services of Linux: the clipboard of the display, and portals and the file manager on the session bus.
use super::dbus::{Bus, Value};
use super::{EVENTS, SOURCE, SOURCES, emit};
use anyhow::{Context as _, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD as base64};
use serde_json::{Value as Json, json};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Condvar, Mutex, Once, OnceLock, PoisonError, mpsc};
use std::time::Duration;

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const DESKTOP: &str = "/org/freedesktop/portal/desktop";

// The theme of the system: 1 is dark and 2 high contrast. None until the portal answers.
static SYSTEM: (Mutex<Option<u32>>, Condvar) = (Mutex::new(None), Condvar::new());

/// The HTTP proxy that the desktop settings give for a host, from the portal. PAC rules run in the portal.
pub(crate) fn system_proxy(secure: bool, host: &str) -> Option<String> {
  type Known = Vec<(bool, String, std::time::Instant, Option<String>)>;
  // WARNING: each new connection asks, so an answer is kept for a minute.
  static KNOWN: Mutex<Known> = Mutex::new(Vec::new());
  let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
  known.retain(|(.., at, _)| at.elapsed().as_secs() < 60);
  let found = known.iter().find(|(s, h, ..)| *s == secure && h == host);
  if let Some((.., proxy)) = found {
    return proxy.clone();
  }
  let scheme = if secure { "https" } else { "http" };
  let proxies = Bus::session().and_then(|mut bus| {
    bus.call(
      "org.freedesktop.portal.Desktop",
      "/org/freedesktop/portal/desktop",
      "org.freedesktop.portal.ProxyResolver",
      "Lookup",
      &[Value::str(format!("{scheme}://{host}/"))],
    )
  });
  // The first entry is the one to use; `direct://` and SOCKS give no HTTP proxy.
  let first = proxies.ok().and_then(|body| {
    let first = body.first()?.items().first()?.as_str()?;
    first.starts_with("http://").then(|| first.to_owned())
  });
  known.push((
    secure,
    host.to_owned(),
    std::time::Instant::now(),
    first.clone(),
  ));
  first
}

// Each app window: its X11 window, and its control, which names the parent of a dialog for the portal.
static PARENTS: Mutex<Vec<(u64, Option<u32>, renderer::WindowControl)>> = Mutex::new(Vec::new());

// The `_NET_WM_ICON` words of each window that has an icon: width, height, then ARGB pixels.
static ICONS: Mutex<Vec<(u64, Vec<u32>)>> = Mutex::new(Vec::new());

pub(crate) fn parent(id: u64, window: Option<(Option<u32>, renderer::WindowControl)>) {
  let mut parents = PARENTS.lock().unwrap_or_else(PoisonError::into_inner);
  parents.retain(|(known, ..)| *known != id);
  let x11 = window.as_ref().map(|(x11, _)| *x11);
  parents.extend(window.map(|(x11, control)| (id, x11, control)));
  drop(parents);
  let mut icons = ICONS.lock().unwrap_or_else(PoisonError::into_inner);
  match x11 {
    // An icon that was set before the window came.
    Some(Some(window)) => {
      let source = SOURCE.load(Ordering::Relaxed);
      if source != 0 {
        renderer::window_theme(window, Some(source == 2));
      }
      if let Some((_, icon)) = icons.iter().find(|(known, _)| *known == id) {
        renderer::window_icon(window, icon.clone());
      }
    }
    Some(None) => {}
    None => icons.retain(|(known, _)| *known != id),
  }
}

// The first page waited for the portal, and the pages that came before its answer used 0.
static WAITED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static DEFAULTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

static ACCENT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub(crate) fn theme_state() -> u32 {
  static WATCH: Once = Once::new();
  WATCH.call_once(|| {
    let watcher = std::thread::Builder::new()
      .name("omapp-theme".into())
      .stack_size(128 << 10);
    let started = watcher.spawn(|| {
      if let Err(error) = watch_theme() {
        set_system(0);
        eprintln!("omapp: theme: {error:#}");
      }
    });
    if started.is_err() {
      set_system(0);
    }
  });
  let (lock, ready) = &SYSTEM;
  let mut system = lock.lock().unwrap_or_else(PoisonError::into_inner);
  // The first page waits for the portal once, so a dark desktop doesn't first show a light page. A slow portal
  // sends the theme later as a change.
  if !WAITED.swap(true, Ordering::Relaxed) {
    system = ready
      .wait_timeout_while(system, Duration::from_millis(200), |system| {
        system.is_none()
      })
      .unwrap_or_else(PoisonError::into_inner)
      .0;
  }
  if system.is_none() {
    DEFAULTED.store(true, Ordering::Relaxed);
  }
  let system = system.unwrap_or(0);
  match SOURCE.load(Ordering::Relaxed) {
    1 => system & !1,
    2 => system | 1,
    _ => system,
  }
}

fn set_system(state: u32) {
  let (lock, ready) = &SYSTEM;
  let old = lock
    .lock()
    .unwrap_or_else(PoisonError::into_inner)
    .replace(state);
  ready.notify_all();
  let old = old.or_else(|| DEFAULTED.load(Ordering::Relaxed).then_some(0));
  if old.is_some_and(|old| old != state) {
    emit(json!({"type": "theme"}));
  }
}

fn watch_theme() -> Result<()> {
  let mut bus = Bus::session()?;
  const GNOME: &str = "org.gnome.desktop.interface";
  bus.watch("type='signal',interface='org.freedesktop.portal.Settings',member='SettingChanged',arg0='org.freedesktop.appearance'")?;
  bus.watch(&format!("type='signal',interface='org.freedesktop.portal.Settings',member='SettingChanged',arg0='{GNOME}',arg1='enable-animations'"))?;
  // A portal that the bus must start first takes long, so the first page does not wait for it: the theme
  // comes as a change then.
  let owned = bus.call(
    "org.freedesktop.DBus",
    "/org/freedesktop/DBus",
    "org.freedesktop.DBus",
    "NameHasOwner",
    &[Value::str(PORTAL)],
  );
  if !matches!(owned.ok().as_deref(), Some([Value::Bool(true)])) {
    set_system(0);
  }
  let mut setting = |space: &str, key: &str| {
    let args = [Value::str(space), Value::str(key)];
    // Old portals have only `Read`, which wraps the value in one more variant.
    let value = ["ReadOne", "Read"].into_iter().find_map(|method| {
      let settings = "org.freedesktop.portal.Settings";
      bus.call(PORTAL, DESKTOP, settings, method, &args).ok()
    });
    value.and_then(|value| value.into_iter().next())
  };
  let mut value = |key: &str| setting("org.freedesktop.appearance", key);
  // Red, green and blue from 0 to 1. Numbers out of this range mean no accent color.
  let accent = |value: Option<&Value>| {
    let mut color = 1u32;
    for part in value.map(Value::items).unwrap_or_default() {
      match part {
        Value::F64(part) if (0. ..=1.).contains(part) => {
          color = color << 8 | (part * 255.).round() as u32;
        }
        _ => return 0,
      }
    }
    // The bit above the color says that the desktop has one.
    if color >> 24 == 1 { color } else { 0 }
  };
  let mut read = |key: &str| value(key).and_then(|value| value.as_u32());
  // `color-scheme` is 1 for dark, `contrast` is 1 for high, `reduced-motion` is 1 for less motion.
  let (mut scheme, mut contrast) = (read("color-scheme"), read("contrast"));
  let motion = read("reduced-motion");
  ACCENT.store(accent(value("accent-color").as_ref()), Ordering::Relaxed);
  // Portals before `reduced-motion` still give the GNOME setting that turns animations off.
  let still =
    |value: Option<&Value>| value.is_some_and(|value| *value.plain() == Value::Bool(false));
  let (old, mut motion) = match motion {
    Some(motion) => (false, motion),
    None => (
      true,
      u32::from(still(setting(GNOME, "enable-animations").as_ref())),
    ),
  };
  loop {
    let state = u32::from(scheme == Some(1))
      | u32::from(contrast == Some(1)) << 1
      | u32::from(motion == 1) << 5;
    set_system(state);
    let signal = bus.signal()?;
    let value = signal.body.get(2).and_then(Value::as_u32);
    match signal.body.get(1).and_then(Value::as_str) {
      Some("color-scheme") => scheme = value,
      Some("contrast") => contrast = value,
      Some("reduced-motion") => motion = value.unwrap_or(0),
      Some("enable-animations") if old => motion = u32::from(still(signal.body.get(2))),
      Some("accent-color") => {
        let color = accent(signal.body.get(2));
        if ACCENT.swap(color, Ordering::Relaxed) != color {
          let color = if color == 0 {
            0x0075ff
          } else {
            color & 0xff_ffff
          };
          emit(json!({"type": "accent", "color": format!("{color:06x}ff")}));
        }
      }
      _ => {}
    }
  }
}

fn file_uri(path: &str) -> Result<String> {
  let path = std::path::absolute(path)?;
  Ok(
    url::Url::from_file_path(&path)
      .ok()
      .context("Expected a file path")?
      .into(),
  )
}

// The name of the program, which is also the name of its desktop file.
fn program() -> String {
  let path = std::env::current_exe().ok();
  path
    .and_then(|path| Some(path.file_stem()?.to_string_lossy().into_owned()))
    .unwrap_or_default()
}

fn xdg_open(target: &str) -> bool {
  std::process::Command::new("xdg-open")
    .arg(target)
    .spawn()
    .is_ok_and(|mut child| {
      std::thread::spawn(move || child.wait());
      true
    })
}

// The freedesktop trash: the file moves into `files`, and a `.trashinfo` file keeps its old path and the time.
fn trash(path: &str) -> Result<()> {
  use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _};
  let path = std::path::absolute(path)?;
  let device = std::fs::symlink_metadata(&path)?.dev();
  let data = std::env::var_os("XDG_DATA_HOME")
    .filter(|folder| Path::new(folder).is_absolute())
    .map(std::path::PathBuf::from)
    .or_else(|| Some(Path::new(&std::env::var_os("HOME")?).join(".local/share")))
    .context("No home folder")?;
  let mut private = std::fs::DirBuilder::new();
  private.recursive(true).mode(0o700);
  let home = data.join("Trash");
  private.create(&home)?;
  // A file of another disk goes to the trash of that disk, since a move between disks is a copy.
  let (bin, kept) = if std::fs::metadata(&home)?.dev() == device {
    (home, path.clone())
  } else {
    let mut top = path.parent().context("Expected a file path")?;
    while let Some(parent) = top
      .parent()
      .filter(|parent| std::fs::metadata(parent).is_ok_and(|parent| parent.dev() == device))
    {
      top = parent;
    }
    let bin = top.join(format!(".Trash-{}", unsafe { libc::getuid() }));
    (bin, path.strip_prefix(top)?.to_owned())
  };
  let (files, info) = (bin.join("files"), bin.join("info"));
  private.create(&files)?;
  private.create(&info)?;
  let name = path.file_name().context("Expected a file path")?;
  let mut stamp = [0u8; 20];
  // SAFETY: `strftime` writes at most the size of the buffer, and the time values are local.
  let length = unsafe {
    let now = libc::time(std::ptr::null_mut());
    let mut local = std::mem::zeroed();
    libc::localtime_r(&now, &mut local);
    let format = c"%Y-%m-%dT%H:%M:%S";
    libc::strftime(
      stamp.as_mut_ptr().cast(),
      stamp.len(),
      format.as_ptr(),
      &local,
    )
  };
  const SET: percent_encoding::AsciiSet = percent_encoding::NON_ALPHANUMERIC
    .remove(b'/')
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');
  let record = format!(
    "[Trash Info]\nPath={}\nDeletionDate={}\n",
    percent_encoding::percent_encode(kept.as_os_str().as_encoded_bytes(), &SET),
    String::from_utf8_lossy(&stamp[..length])
  );
  // The info file takes the name first, so two deletes of one name can't share it.
  for count in 0.. {
    let mut unique = name.to_owned();
    if count > 0 {
      unique.push(format!(".{count}"));
    }
    let mut note = unique.clone();
    note.push(".trashinfo");
    let note = info.join(note);
    let made = std::fs::File::create_new(&note);
    match made {
      Ok(mut file) => {
        let moved = std::io::Write::write_all(&mut file, record.as_bytes())
          .and_then(|()| std::fs::rename(&path, files.join(unique)));
        return moved
          .inspect_err(|_| drop(std::fs::remove_file(&note)))
          .map_err(Into::into);
      }
      Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
      Err(error) => return Err(error.into()),
    }
  }
  unreachable!()
}

enum Note {
  Show(Json),
  Close(String),
}

// A sleep blocker lives as long as the connection that made it, so one thread keeps the connection.
// `Some(display)` starts the blocker of that id, `None` ends it.
fn blockers() -> &'static mpsc::Sender<(u32, Option<bool>)> {
  static BLOCKERS: OnceLock<mpsc::Sender<(u32, Option<bool>)>> = OnceLock::new();
  BLOCKERS.get_or_init(|| {
    let (send, commands) = mpsc::channel::<(u32, Option<bool>)>();
    let run = move || {
      let mut bus = Bus::session().ok();
      // The service and the cookie of each blocker.
      let mut held: Vec<(u32, &str, u32)> = Vec::new();
      const GNOME: &str = "org.gnome.SessionManager";
      let path = |service: &str| format!("/{}", service.replace('.', "/"));
      let app = Value::str(program());
      let why = Value::str("Electron power save blocker");
      for (id, start) in commands {
        let Some(bus) = bus.as_mut() else { continue };
        match start {
          Some(display) => {
            // The screen saver service keeps the display on, the power service of KDE only keeps the system awake.
            // GNOME has its own service for both, with flags for suspend (4) and idle (8).
            let service = match display {
              true => "org.freedesktop.ScreenSaver",
              false => "org.freedesktop.PowerManagement.Inhibit",
            };
            let flags = Value::U32(if display { 8 } else { 4 });
            let own = [app.clone(), Value::U32(0), why.clone(), flags];
            let tries = [
              (service, &[app.clone(), why.clone()][..]),
              (GNOME, &own[..]),
            ];
            let cookie = tries.into_iter().find_map(|(service, args)| {
              let cookie = bus
                .call(service, &path(service), service, "Inhibit", args)
                .ok()?;
              Some((service, cookie.first()?.as_u32()?))
            });
            match cookie {
              Some((service, cookie)) => held.push((id, service, cookie)),
              None => eprintln!("omapp: powerSaveBlocker: the desktop has no service for it"),
            }
          }
          None => {
            if let Some(at) = held.iter().position(|(held, ..)| *held == id) {
              let (_, service, cookie) = held.swap_remove(at);
              let end = if service == GNOME {
                "Uninhibit"
              } else {
                "UnInhibit"
              };
              let _ = bus.call(service, &path(service), service, end, &[Value::U32(cookie)]);
            }
          }
        }
      }
    };
    let thread = std::thread::Builder::new()
      .name("omapp-power".into())
      .stack_size(128 << 10);
    let _ = thread.spawn(run);
    send
  })
}

// Whether the system runs on its battery. False without the UPower service.
fn on_battery() -> bool {
  static BUS: Mutex<Option<Bus>> = Mutex::new(None);
  let mut bus = BUS.lock().unwrap_or_else(PoisonError::into_inner);
  let mut read = || {
    let args = [
      Value::str("org.freedesktop.UPower"),
      Value::str("OnBattery"),
    ];
    if bus.is_none() {
      *bus = Some(Bus::system()?);
    }
    let reply = bus.as_mut().context("No system bus")?.call(
      "org.freedesktop.UPower",
      "/org/freedesktop/UPower",
      "org.freedesktop.DBus.Properties",
      "Get",
      &args,
    );
    if reply.is_err() {
      *bus = None;
    }
    anyhow::Ok(reply?.first().map(Value::plain) == Some(&Value::Bool(true)))
  };
  read().unwrap_or(false)
}

// Sends the power events of the login service and of UPower.
fn watch_power() {
  static STARTED: Once = Once::new();
  STARTED.call_once(|| {
    let run = || -> Result<()> {
      let mut bus = Bus::system()?;
      bus.watch(
        "type='signal',interface='org.freedesktop.login1.Manager',member='PrepareForSleep'",
      )?;
      bus.watch(
        "type='signal',interface='org.freedesktop.login1.Manager',member='PrepareForShutdown'",
      )?;
      bus.watch(
        "type='signal',interface='org.freedesktop.DBus.Properties',path='/org/freedesktop/UPower'",
      )?;
      let mut battery = on_battery();
      loop {
        let signal = bus.signal()?;
        let starts = signal.body.first() == Some(&Value::Bool(true));
        let event = match &*signal.member {
          "PrepareForSleep" if starts => "suspend",
          "PrepareForSleep" => "resume",
          "PrepareForShutdown" if starts => "shutdown",
          "PropertiesChanged" => {
            let now = signal
              .body
              .get(1)
              .and_then(|changed| changed.get("OnBattery"));
            let Some(now) = now
              .map(|now| *now == Value::Bool(true))
              .filter(|now| *now != battery)
            else {
              continue;
            };
            battery = now;
            if now { "on-battery" } else { "on-ac" }
          }
          _ => continue,
        };
        emit(json!({"type": "power", "event": event}));
      }
    };
    let thread = std::thread::Builder::new()
      .name("omapp-power-events".into())
      .stack_size(128 << 10);
    let _ = thread.spawn(move || {
      if let Err(error) = run() {
        eprintln!("omapp: powerMonitor: {error:#}");
      }
    });
  });
}

// The notification server sends the signals of a notification to the connection that made it, so one thread
// keeps one connection for the calls and the signals. A byte on the pipe wakes it for a command.
fn notes() -> Option<&'static (mpsc::Sender<Note>, std::io::PipeWriter)> {
  static NOTES: OnceLock<Option<(mpsc::Sender<Note>, std::io::PipeWriter)>> = OnceLock::new();
  let started = NOTES.get_or_init(|| {
    let (send, commands) = mpsc::channel();
    let (wake, writer) = std::io::pipe().ok()?;
    let thread = std::thread::Builder::new()
      .name("omapp-notify".into())
      .stack_size(128 << 10);
    let run = move || {
      if let Err(error) = notify(&commands, wake) {
        eprintln!("omapp: notifications: {error:#}");
      }
      // Without a bus the notifications that wait fail, and later ones fail at `show`.
      for note in commands.try_iter() {
        if let Note::Show(options) = note {
          emit(json!({"type": "notification", "id": options["id"], "event": "failed", "error": "No notification server"}));
        }
      }
    };
    thread.spawn(run).ok()?;
    Some((send, writer))
  });
  started.as_ref()
}

fn notify(commands: &mpsc::Receiver<Note>, mut wake: std::io::PipeReader) -> Result<()> {
  const NAME: &str = "org.freedesktop.Notifications";
  const PATH: &str = "/org/freedesktop/Notifications";
  let mut bus = Bus::session()?;
  bus.watch("type='signal',interface='org.freedesktop.Notifications'")?;
  // The server number and the Electron id of each shown notification.
  let mut shown: Vec<(u32, String)> = Vec::new();
  let app = program();
  loop {
    let mut ready = [bus.fd(), std::os::fd::AsRawFd::as_raw_fd(&wake)].map(|fd| libc::pollfd {
      fd,
      events: libc::POLLIN,
      revents: 0,
    });
    // SAFETY: the array lives for the call and has two entries.
    if unsafe { libc::poll(ready.as_mut_ptr(), 2, -1) } < 0 {
      continue;
    }
    let mut signals = Vec::new();
    if ready[0].revents != 0 {
      signals.push(bus.signal()?);
    }
    if ready[1].revents != 0 {
      std::io::Read::read(&mut wake, &mut [0; 64])?;
      for note in commands.try_iter() {
        match note {
          Note::Show(options) => {
            let text = |key: &str| Value::str(options[key].as_str().unwrap_or_default());
            let id = options["id"].as_str().unwrap_or_default().to_owned();
            let mut hints = Vec::new();
            if options["silent"] == true {
              hints.push(("suppress-sound", Value::Bool(true)));
            }
            let urgency = ["low", "normal", "critical"]
              .iter()
              .position(|name| options["urgency"] == *name);
            if let Some(urgency) = urgency {
              hints.push(("urgency", Value::Byte(urgency as u8)));
            }
            let icon = options["icon"]
              .as_str()
              .filter(|icon| !icon.starts_with("data:"));
            let args = [
              Value::str(&app),
              Value::U32(0),
              Value::str(icon.unwrap_or_default()),
              text("title"),
              text("body"),
              // The `default` action is the click on the notification.
              Value::Array("s".into(), vec![Value::str("default"), Value::str("")]),
              Value::dict(hints),
              Value::I32(if options["timeoutType"] == "never" {
                0
              } else {
                -1
              }),
            ];
            let number = bus.call(NAME, PATH, NAME, "Notify", &args);
            let number = number.map(|reply| reply.first().and_then(Value::as_u32));
            let event = match number {
              Ok(Some(number)) => {
                shown.push((number, id.clone()));
                json!({"type": "notification", "id": id, "event": "show"})
              }
              Ok(None) => {
                json!({"type": "notification", "id": id, "event": "failed", "error": "No notification id"})
              }
              Err(error) => {
                json!({"type": "notification", "id": id, "event": "failed", "error": error.to_string()})
              }
            };
            emit(event);
          }
          Note::Close(id) => {
            if let Some(index) = shown.iter().position(|(_, kept)| *kept == id) {
              let (number, _) = shown.swap_remove(index);
              let _ = bus.call(NAME, PATH, NAME, "CloseNotification", &[Value::U32(number)]);
            }
          }
        }
      }
    }
    signals.extend(std::iter::from_fn(|| bus.queued()));
    for signal in signals {
      let number = signal.body.first().and_then(Value::as_u32);
      let Some(index) = shown.iter().position(|(kept, _)| Some(*kept) == number) else {
        continue;
      };
      let event = match &*signal.member {
        "ActionInvoked" => "click",
        "NotificationClosed" => "close",
        _ => continue,
      };
      emit(json!({"type": "notification", "id": shown[index].1, "event": event}));
      if event == "close" {
        shown.swap_remove(index);
      }
    }
  }
}

// The portal opens only web and mail links for apps outside a sandbox, and desktops without it still have xdg-open.
// Blocks until the desktop answers, which can be after the user picked an app.
fn open_uri(uri: &str) -> bool {
  let portal = Bus::session().and_then(|mut bus| {
    let sender = bus.name.trim_start_matches(':').replace('.', "_");
    let request = format!("{DESKTOP}/request/{sender}/omappopen");
    bus.watch(&format!(
      "type='signal',interface='org.freedesktop.portal.Request',member='Response',path='{request}'"
    ))?;
    let options = Value::dict(vec![("handle_token", Value::str("omappopen"))]);
    let args = [Value::str(""), Value::str(uri), options];
    let open = "org.freedesktop.portal.OpenURI";
    bus.call(PORTAL, DESKTOP, open, "OpenURI", &args)?;
    loop {
      let signal = bus.signal()?;
      if signal.path == request && signal.member == "Response" {
        return Ok(signal.body.first().and_then(Value::as_u32));
      }
    }
  });
  match portal {
    Ok(Some(0)) => true,
    // The user said no.
    Ok(Some(1)) => false,
    _ => (std::process::Command::new("xdg-open").arg(uri).status())
      .is_ok_and(|status| status.success()),
  }
}

fn dialog(open: bool, args: &Json) -> Result<Json> {
  static TOKENS: AtomicU32 = AtomicU32::new(0);
  let mut bus = Bus::session()?;
  let token = format!("omapp{}", TOKENS.fetch_add(1, Ordering::Relaxed));
  let sender = bus.name.trim_start_matches(':').replace('.', "_");
  let request = format!("{DESKTOP}/request/{sender}/{token}");
  bus.watch(&format!(
    "type='signal',interface='org.freedesktop.portal.Request',member='Response',path='{request}'"
  ))?;
  let properties = |name: &str| {
    args["properties"]
      .as_array()
      .is_some_and(|list| list.iter().any(|item| item == name))
  };
  let folder = |path: &Path| {
    let mut bytes = path.as_os_str().as_encoded_bytes().to_vec();
    bytes.push(0);
    Value::Bytes(bytes)
  };
  let mut options = vec![
    ("handle_token", Value::str(token)),
    ("modal", Value::Bool(true)),
  ];
  if let Some(label) = args["buttonLabel"].as_str() {
    options.push(("accept_label", Value::str(label)));
  }
  let filters = args["filters"]
    .as_array()
    .into_iter()
    .flatten()
    .map(|filter| {
      let extensions: Vec<&str> = filter["extensions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Json::as_str)
        .collect();
      let name = filter["name"]
        .as_str()
        .map_or_else(|| extensions.join(", "), str::to_owned);
      let patterns = extensions.iter().map(|extension| {
        let glob = if *extension == "*" {
          "*".into()
        } else {
          format!("*.{extension}")
        };
        Value::Struct(vec![Value::U32(0), Value::Str(glob)])
      });
      Value::Struct(vec![
        Value::Str(name),
        Value::Array("(us)".into(), patterns.collect()),
      ])
    });
  let filters: Vec<Value> = filters.collect();
  if !filters.is_empty() {
    options.push(("filters", Value::Array("(sa(us))".into(), filters)));
  }
  let default = args["defaultPath"]
    .as_str()
    .map(std::path::absolute)
    .transpose()?;
  if open {
    options.push(("multiple", Value::Bool(properties("multiSelections"))));
    options.push(("directory", Value::Bool(properties("openDirectory"))));
    if let Some(path) = default.as_deref().and_then(|path| {
      if path.is_dir() {
        Some(path)
      } else {
        path.parent()
      }
    }) {
      options.push(("current_folder", folder(path)));
    }
  } else if let Some(path) = &default {
    if let Some(name) = path.file_name() {
      options.push(("current_name", Value::str(name.to_string_lossy())));
    }
    if let Some(parent) = path.parent().filter(|parent| parent.is_dir()) {
      options.push(("current_folder", folder(parent)));
    }
  }
  let title = args["title"]
    .as_str()
    .unwrap_or(if open { "Open" } else { "Save" });
  let method = if open { "OpenFile" } else { "SaveFile" };
  let parents = PARENTS.lock().unwrap_or_else(PoisonError::into_inner);
  let parent = parents
    .iter()
    .find(|(id, ..)| Some(*id) == args["window"].as_u64())
    .map(|(.., control)| control.clone());
  drop(parents);
  let parent = parent.and_then(|control| control.parent_handle());
  let call = [
    Value::Str(parent.unwrap_or_default()),
    Value::str(title),
    Value::dict(options),
  ];
  bus.call(
    PORTAL,
    DESKTOP,
    "org.freedesktop.portal.FileChooser",
    method,
    &call,
  )?;
  let mut wait = move || -> Result<Json> {
    loop {
      let signal = bus.signal()?;
      if signal.path != request || signal.member != "Response" {
        continue;
      }
      let chosen = signal.body.first().and_then(Value::as_u32) == Some(0);
      let uris = signal.body.get(1).and_then(|results| results.get("uris"));
      let paths: Vec<String> = uris
        .map(Value::items)
        .unwrap_or_default()
        .iter()
        .filter_map(|uri| url::Url::parse(uri.as_str()?).ok()?.to_file_path().ok())
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
      let canceled = !chosen || paths.is_empty();
      return Ok(match open {
        true => json!({"canceled": canceled, "filePaths": paths}),
        false => json!({"canceled": canceled, "filePath": paths.first()}),
      });
    }
  };
  let Some(id) = args["async"].as_u64() else {
    return wait();
  };
  std::thread::spawn(move || {
    let value = wait().unwrap_or_else(|error| {
      eprintln!("omapp: dialog: {error:#}");
      json!({"canceled": true, "filePaths": [], "filePath": null})
    });
    emit(json!({"type": "reply", "id": id, "value": value}));
  });
  Ok(Json::Null)
}

// The id of a shortcut, with its trigger, its description and where the answer of the portal goes, or `None`
// to give the shortcut back.
type Shortcut = (u32, Option<(String, String, mpsc::Sender<bool>)>);

// Binds a global shortcut through the portal, or gives it back with `None`. False when the portal has no global
// shortcuts or refuses the app. The bind goes on after the answer: the desktop can ask the user about the key
// first.
fn portal_shortcut(id: u32, bind: Option<(String, String)>) -> bool {
  static SHORTCUTS: OnceLock<Option<(mpsc::Sender<Shortcut>, std::io::PipeWriter)>> =
    OnceLock::new();
  let started = SHORTCUTS.get_or_init(|| {
    let mut bus = Bus::session().ok()?;
    // The portal takes global shortcuts only from an app that it knows: one that the desktop started in a
    // systemd scope of its own, or one that names its desktop file here, before its other calls.
    let app = [Value::str(program()), Value::dict(Vec::new())];
    let registry = "org.freedesktop.host.portal.Registry";
    let _ = bus.call(PORTAL, DESKTOP, registry, "Register", &app);
    let version = [
      Value::str("org.freedesktop.portal.GlobalShortcuts"),
      Value::str("version"),
    ];
    let properties = "org.freedesktop.DBus.Properties";
    bus
      .call(PORTAL, DESKTOP, properties, "Get", &version)
      .ok()?;
    let (send, commands) = mpsc::channel();
    let (wake, writer) = std::io::pipe().ok()?;
    let thread = std::thread::Builder::new()
      .name("omapp-shortcuts".into())
      .stack_size(128 << 10);
    let run = move || {
      if let Err(error) = portal_shortcuts(bus, &commands, wake) {
        eprintln!("omapp: global shortcuts: {error:#}");
      }
    };
    thread.spawn(run).ok()?;
    Some((send, writer))
  });
  let Some((send, wake)) = started else {
    return false;
  };
  let (done, answer) = mpsc::channel();
  let binds = bind.is_some();
  let bind = bind.map(|(trigger, description)| (trigger, description, done));
  send.send((id, bind)).is_ok()
    && std::io::Write::write_all(&mut &*wake, &[0]).is_ok()
    && (!binds || answer.recv() == Ok(true))
}

// Each shortcut has its own portal session, as a session binds its shortcuts one time.
fn portal_shortcuts(
  mut bus: Bus,
  commands: &mpsc::Receiver<Shortcut>,
  mut wake: std::io::PipeReader,
) -> Result<()> {
  const SHORTCUTS: &str = "org.freedesktop.portal.GlobalShortcuts";
  bus.watch("type='signal',interface='org.freedesktop.portal.Request',member='Response'")?;
  bus.watch(&format!(
    "type='signal',interface='{SHORTCUTS}',member='Activated'"
  ))?;
  let sender = bus.name.trim_start_matches(':').replace('.', "_");
  // The shortcuts that wait for their session, by request path, and the sessions that are bound.
  let mut asked: Vec<(String, u32, String, String)> = Vec::new();
  let mut sessions: Vec<(u32, String)> = Vec::new();
  // The requests of shortcuts that went away before their session came. Their sessions close when they come.
  let mut dropped: Vec<String> = Vec::new();
  // A new token for each request, so a shortcut that comes again does not reuse the session of the last one.
  let mut tokens = 0u64;
  loop {
    let mut ready = [bus.fd(), std::os::fd::AsRawFd::as_raw_fd(&wake)].map(|fd| libc::pollfd {
      fd,
      events: libc::POLLIN,
      revents: 0,
    });
    // SAFETY: the array lives for the call and has two entries.
    if unsafe { libc::poll(ready.as_mut_ptr(), 2, -1) } < 0 {
      continue;
    }
    let mut signals = Vec::new();
    if ready[0].revents != 0 {
      signals.push(bus.signal()?);
    }
    if ready[1].revents != 0 {
      std::io::Read::read(&mut wake, &mut [0; 64])?;
      for (id, bind) in commands.try_iter() {
        let Some((trigger, description, done)) = bind else {
          asked.retain(|(request, known, ..)| {
            if *known == id {
              dropped.push(request.clone());
            }
            *known != id
          });
          if let Some(at) = sessions.iter().position(|(known, _)| *known == id) {
            let (_, session) = sessions.remove(at);
            let _ = bus.call(
              PORTAL,
              &session,
              "org.freedesktop.portal.Session",
              "Close",
              &[],
            );
          }
          continue;
        };
        tokens += 1;
        let token = format!("omapp{id}_{tokens}");
        let options = Value::dict(vec![
          ("handle_token", Value::str(token.as_str())),
          ("session_handle_token", Value::str(token.as_str())),
        ]);
        let made = bus.call(PORTAL, DESKTOP, SHORTCUTS, "CreateSession", &[options]);
        let _ = done.send(made.is_ok());
        if let Err(error) = made {
          eprintln!("omapp: global shortcuts: {error:#}");
          continue;
        }
        let request = format!("{DESKTOP}/request/{sender}/{token}");
        asked.push((request, id, trigger, description));
      }
    }
    // A call below can queue more signals while it waits for its reply, so the queue is read to its end.
    let mut signals = signals.into_iter();
    while let Some(signal) = signals.next().or_else(|| bus.queued()) {
      if signal.member == "Activated" {
        let session = signal.body.first().and_then(Value::as_str);
        let found = sessions
          .iter()
          .find(|(_, known)| Some(known.as_str()) == session);
        if let Some((id, _)) = found {
          emit(json!({"type": "shortcut", "id": id}));
        }
        continue;
      }
      let session = signal
        .body
        .get(1)
        .and_then(|results| results.get("session_handle"));
      let Some(at) = asked
        .iter()
        .position(|(request, ..)| *request == signal.path)
      else {
        if let Some(at) = dropped.iter().position(|request| *request == signal.path) {
          dropped.remove(at);
          if let Some(session) = session.and_then(Value::as_str) {
            let _ = bus.call(
              PORTAL,
              session,
              "org.freedesktop.portal.Session",
              "Close",
              &[],
            );
          }
        }
        continue;
      };
      let (_, id, trigger, description) = asked.remove(at);
      let (Some(0), Some(session)) = (
        signal.body.first().and_then(Value::as_u32),
        session.and_then(Value::as_str),
      ) else {
        continue;
      };
      let shortcut = Value::Struct(vec![
        Value::str(id.to_string()),
        Value::dict(vec![
          ("description", Value::str(description)),
          ("preferred_trigger", Value::str(trigger)),
        ]),
      ]);
      let bind = [
        Value::Path(session.to_owned()),
        Value::Array("(sa{sv})".into(), vec![shortcut]),
        Value::str(""),
        Value::dict(vec![(
          "handle_token",
          Value::str(format!("omapp{id}b{tokens}")),
        )]),
      ];
      match bus.call(PORTAL, DESKTOP, SHORTCUTS, "BindShortcuts", &bind) {
        Ok(_) => sessions.push((id, session.to_owned())),
        Err(error) => eprintln!("omapp: global shortcuts: {error:#}"),
      }
    }
  }
}

// A message box is a `zenity` or `kdialog` process, as the portal has none. Without these tools the box counts as
// dismissed, and the text goes to stderr.
fn message(args: &Json) -> Result<Json> {
  let text = |name: &str| args[name].as_str().unwrap_or_default().to_owned();
  let mut buttons: Vec<String> = args["buttons"]
    .as_array()
    .into_iter()
    .flatten()
    .filter_map(|label| Some(label.as_str()?.replace('&', "")))
    .collect();
  if buttons.is_empty() {
    buttons.push("OK".into());
  }
  let cancel = args["cancelId"].as_u64().map_or_else(
    || {
      let dismiss = |label: &String| matches!(label.to_lowercase().as_str(), "cancel" | "no");
      buttons.iter().position(dismiss).unwrap_or(0)
    },
    |id| id as usize,
  );
  let (title, kind) = (text("title"), text("type"));
  let body = [text("message"), text("detail")];
  let body = body.iter().filter(|part| !part.is_empty());
  let body = body.cloned().collect::<Vec<_>>().join("\n\n");
  let input = args["input"].as_str().map(str::to_owned);
  let checked = args["checkboxChecked"] == true;
  let wait = move || -> Json {
    let run = |tool: &str, options: &[&str]| {
      let mut command = std::process::Command::new(tool);
      command.args(["--title", &title]).args(options);
      command.stdin(std::process::Stdio::null());
      command.stderr(std::process::Stdio::null());
      let done = command.output().ok()?;
      let out = String::from_utf8_lossy(&done.stdout);
      Some((
        done.status.code().unwrap_or(1),
        out.trim_end_matches('\n').to_owned(),
      ))
    };
    let labels: Vec<&str> = buttons.iter().map(String::as_str).collect();
    let zenity = || {
      if let Some(value) = &input {
        return run(
          "zenity",
          &["--entry", "--text", &body, "--entry-text", value],
        );
      }
      if let [only] = labels[..] {
        let kind = match kind.as_str() {
          "error" => "--error",
          "warning" => "--warning",
          _ => "--info",
        };
        let shown = run(
          "zenity",
          &[kind, "--no-markup", "--text", &body, "--ok-label", only],
        );
        return shown.map(|_| (0, String::new()));
      }
      // `--switch` leaves only the extra buttons, and the pressed one prints its label.
      let mut options = vec!["--question", "--switch", "--no-markup", "--text", &body];
      for label in &labels {
        options.extend(["--extra-button", label]);
      }
      let (_, pressed) = run("zenity", &options)?;
      let at = labels.iter().position(|label| *label == pressed);
      Some((at.unwrap_or(cancel) as i32, String::new()))
    };
    // `kdialog` has at most three buttons.
    let kdialog = || {
      if let Some(value) = &input {
        return run("kdialog", &["--inputbox", &body, value]);
      }
      let shown = match labels[..] {
        [_] => {
          let kind = match kind.as_str() {
            "error" => "--error",
            "warning" => "--sorry",
            _ => "--msgbox",
          };
          run("kdialog", &[kind, &body]).map(|_| 0)
        }
        [yes, no] => run(
          "kdialog",
          &["--yesno", &body, "--yes-label", yes, "--no-label", no],
        )
        .map(|(code, _)| if code > 1 { cancel as i32 } else { code }),
        [yes, no, last] => {
          let labels = ["--yes-label", yes, "--no-label", no, "--cancel-label", last];
          let options = [&["--yesnocancel", &body][..], &labels].concat();
          run("kdialog", &options).map(|(code, _)| code.min(2))
        }
        _ => None,
      };
      Some((shown?, String::new()))
    };
    let Some((response, text)) = zenity().or_else(kdialog) else {
      eprintln!("omapp: a message box needs zenity or kdialog: {body}");
      return json!({"response": cancel, "checkboxChecked": checked, "input": null});
    };
    // An input box answers 0 for OK and 1 for a cancel.
    match input {
      Some(_) => json!({"response": response.min(1), "checkboxChecked": checked, "input": text}),
      None => json!({"response": response, "checkboxChecked": checked}),
    }
  };
  let Some(id) = args["async"].as_u64() else {
    return Ok(wait());
  };
  std::thread::spawn(move || emit(json!({"type": "reply", "id": id, "value": wait()})));
  Ok(Json::Null)
}

// The key of `safeStorage`: 32 random bytes that the Secret Service (GNOME Keyring, KWallet) keeps for the app, as
// Chromium does. The app is the name of the executable.
// A failure is kept too, as in Chromium, so a dismissed password prompt does not come again on each call.
fn secret_key() -> Result<[u8; 32]> {
  static KEY: Mutex<Option<std::result::Result<[u8; 32], String>>> = Mutex::new(None);
  let mut key = KEY.lock().unwrap_or_else(PoisonError::into_inner);
  let key = key.get_or_insert_with(|| read_key().map_err(|error| format!("{error:#}")));
  key.clone().map_err(|error| anyhow::anyhow!(error))
}

fn read_key() -> Result<[u8; 32]> {
  const NAME: &str = "org.freedesktop.secrets";
  const ROOT: &str = "/org/freedesktop/secrets";
  const DEFAULT: &str = "/org/freedesktop/secrets/aliases/default";
  let mut bus = Bus::session()?;
  bus.watch("type='signal',interface='org.freedesktop.Secret.Prompt',member='Completed'")?;
  let service = "org.freedesktop.Secret.Service";
  let opened = bus.call(
    NAME,
    ROOT,
    service,
    "OpenSession",
    &[
      Value::str("plain"),
      Value::Variant(Box::new(Value::str(""))),
    ],
  )?;
  let session = Value::Path(
    opened
      .get(1)
      .and_then(Value::as_str)
      .context("No secret session")?
      .into(),
  );
  let paths =
    |paths: Vec<String>| Value::Array("o".into(), paths.into_iter().map(Value::Path).collect());
  let listed = |value: Option<&Value>| -> Vec<String> {
    let items = value.map(Value::items).unwrap_or_default();
    items
      .iter()
      .filter_map(Value::as_str)
      .map(str::to_owned)
      .collect()
  };
  // The keyring asks the user for its password when it is locked.
  let unlock = |bus: &mut Bus, locked: Vec<String>| -> Result<()> {
    let reply = bus.call(NAME, ROOT, service, "Unlock", &[paths(locked)])?;
    let prompt = reply
      .get(1)
      .and_then(Value::as_str)
      .unwrap_or("/")
      .to_owned();
    if prompt == "/" {
      return Ok(());
    }
    bus.call(
      NAME,
      &prompt,
      "org.freedesktop.Secret.Prompt",
      "Prompt",
      &[Value::str("")],
    )?;
    loop {
      let signal = bus.signal()?;
      if signal.path == prompt && signal.member == "Completed" {
        ensure!(
          signal.body.first() != Some(&Value::Bool(true)),
          "The keyring stays locked"
        );
        return Ok(());
      }
    }
  };
  let app = program();
  let entry =
    |name: &str, value: &str| Value::Entry(Box::new(Value::str(name)), Box::new(Value::str(value)));
  let attributes = Value::Array(
    "{ss}".into(),
    vec![
      entry("application", &app),
      entry("use", "omapp safeStorage"),
    ],
  );
  let found = bus.call(
    NAME,
    ROOT,
    service,
    "SearchItems",
    std::slice::from_ref(&attributes),
  )?;
  let (mut items, locked) = (listed(found.first()), listed(found.get(1)));
  if items.is_empty() && !locked.is_empty() {
    unlock(&mut bus, locked.clone())?;
    items = locked;
  }
  let made = match items.first() {
    Some(item) => {
      let secret = bus.call(
        NAME,
        item,
        "org.freedesktop.Secret.Item",
        "GetSecret",
        &[session],
      )?;
      let bytes = secret.first().map(Value::items).unwrap_or_default();
      let bytes = bytes.get(2).map(Value::items).unwrap_or_default();
      let text: Vec<u8> = bytes
        .iter()
        .filter_map(|byte| match byte {
          Value::Byte(byte) => Some(*byte),
          _ => None,
        })
        .collect();
      base64
        .decode(text)?
        .try_into()
        .ok()
        .context("Invalid key in the keyring")?
    }
    None => {
      unlock(&mut bus, vec![DEFAULT.into()])?;
      let mut made = [0; 32];
      getrandom::fill(&mut made)?;
      let text = base64.encode(made).into_bytes();
      let secret = Value::Struct(vec![
        session,
        Value::Bytes(Vec::new()),
        Value::Bytes(text),
        Value::str("text/plain"),
      ]);
      let properties = Value::dict(vec![
        (
          "org.freedesktop.Secret.Item.Label",
          Value::str(format!("{app} Safe Storage")),
        ),
        ("org.freedesktop.Secret.Item.Attributes", attributes),
      ]);
      let reply = bus.call(
        NAME,
        DEFAULT,
        "org.freedesktop.Secret.Collection",
        "CreateItem",
        &[properties, secret, Value::Bool(true)],
      )?;
      ensure!(
        reply
          .first()
          .and_then(Value::as_str)
          .is_some_and(|item| item != "/"),
        "The keyring did not keep the key"
      );
      made
    }
  };
  Ok(made)
}

/// The operations of `native_call` that Linux has, or `None`.
pub(crate) fn call(operation: &str, args: &Json) -> Result<Option<Json>> {
  use renderer::clipboard;
  let text = || args.as_str().unwrap_or_default();
  Ok(Some(match operation {
    "poll" => std::mem::take(&mut *EVENTS.lock().unwrap_or_else(PoisonError::into_inner)).into(),
    // The primary selection: a text sets it, and no text reads it.
    "clipboard.primary" => match args.as_str() {
      Some(text) => {
        clipboard::write_primary(text.to_owned());
        Json::Null
      }
      None => clipboard::primary().unwrap_or_default().into(),
    },
    "shell.openExternal" => {
      let (uri, id) = (
        args["url"].as_str().unwrap_or_default().to_owned(),
        args["async"].clone(),
      );
      std::thread::spawn(move || {
        emit(json!({"type": "reply", "id": id, "value": open_uri(&uri)}));
      });
      Json::Null
    }
    "notification.show" | "notification.close" => {
      let note = match operation {
        "notification.show" => Note::Show(args.clone()),
        _ => Note::Close(text().to_owned()),
      };
      let (send, wake) = notes().context("No notification server")?;
      send.send(note).ok().context("No notification server")?;
      std::io::Write::write_all(&mut &*wake, &[0])?;
      Json::Null
    }
    // X11 only: a Wayland app can't take a key of other apps without the portal.
    "shortcut.register" => {
      static WATCH: Once = Once::new();
      WATCH.call_once(|| {
        renderer::shortcut::watch(|id| emit(json!({"type": "shortcut", "id": id})));
      });
      let accelerator = args["accelerator"].as_str().unwrap_or_default();
      let mut parts: Vec<&str> = accelerator.split('+').collect();
      // `Ctrl++` ends with the plus key.
      let key = match parts.pop() {
        Some("") => {
          parts.pop();
          "plus"
        }
        key => key.unwrap_or_default(),
      };
      let mut held = [false; 4];
      for part in parts {
        let at = match part.to_ascii_lowercase().as_str() {
          "shift" => 0,
          "ctrl" | "control" | "cmdorctrl" | "commandorcontrol" => 1,
          "alt" | "option" | "altgr" => 2,
          "super" | "meta" | "cmd" | "command" => 3,
          _ => return Ok(Some(false.into())),
        };
        held[at] = true;
      }
      // The names of Electron that XKB spells in another way.
      let key = match key.to_ascii_lowercase().as_str() {
        "enter" => "Return",
        "esc" => "Escape",
        "pageup" => "Prior",
        "pagedown" => "Next",
        "plus" => "plus",
        "printscreen" => "Print",
        "capslock" => "Caps_Lock",
        "numlock" => "Num_Lock",
        "scrolllock" => "Scroll_Lock",
        "volumeup" => "XF86AudioRaiseVolume",
        "volumedown" => "XF86AudioLowerVolume",
        "volumemute" => "XF86AudioMute",
        "medianexttrack" => "XF86AudioNext",
        "mediaprevioustrack" => "XF86AudioPrev",
        "mediastop" => "XF86AudioStop",
        "mediaplaypause" => "XF86AudioPlay",
        _ => key,
      };
      let id = args["id"].as_u64().unwrap_or(0) as u32;
      if renderer::shortcut::grabs() {
        return Ok(Some(
          renderer::shortcut::register(id, key.to_owned(), held).into(),
        ));
      }
      // The trigger of the portal: modifier names, then the XKB key name.
      let mut trigger = String::new();
      for (name, held) in ["SHIFT", "CTRL", "ALT", "LOGO"].into_iter().zip(held) {
        if held {
          trigger += name;
          trigger.push('+');
        }
      }
      trigger += &match key.chars().count() {
        1 => key.to_lowercase(),
        _ => key.to_owned(),
      };
      portal_shortcut(id, Some((trigger, accelerator.to_owned()))).into()
    }
    "shortcut.unregister" => {
      let id = args.as_u64().unwrap_or(0) as u32;
      match renderer::shortcut::grabs() {
        true => renderer::shortcut::unregister(id),
        false => {
          portal_shortcut(id, None);
        }
      }
      Json::Null
    }
    // A host shows the menu and has no place, pressed image or double click to tell.
    "tray.getTitle" => super::tray::title(args["id"].as_u64().unwrap_or(0)).into(),
    "tray.bounds" => json!({"x": 0, "y": 0, "width": 0, "height": 0}),
    "tray.getIgnoreDoubleClick" => false.into(),
    // Only the host can open the menu, so the popup ends at once.
    "tray.popup" => {
      emit(json!({"type": "tray", "id": args["id"], "request": args["request"]}));
      Json::Null
    }
    operation if operation.starts_with("tray.") => {
      super::tray::call(operation, args);
      Json::Null
    }
    // X11 only: a Wayland window takes its icon from the desktop entry.
    "window.icon" => {
      let id = args["window"].as_u64().unwrap_or(0);
      let image = args["image"].as_str().unwrap_or_default();
      let mut words = Vec::new();
      if !image.is_empty() {
        let (width, height, pixels) = super::tray::icon(image)?;
        words.extend([width as u32, height as u32]);
        words.extend(
          pixels
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| u32::from_be_bytes(*pixel)),
        );
      }
      let parents = PARENTS.lock().unwrap_or_else(PoisonError::into_inner);
      if let Some((_, Some(window), _)) = parents.iter().find(|(known, ..)| *known == id) {
        renderer::window_icon(*window, words.clone());
      }
      let mut icons = ICONS.lock().unwrap_or_else(PoisonError::into_inner);
      icons.retain(|(known, _)| *known != id);
      icons.push((id, words));
      Json::Null
    }
    "safeStorage.available" => secret_key().is_ok().into(),
    // The bytes are `OMAPP`, a 12 byte nonce, and the AES-256-GCM text with its tag.
    "safeStorage.encrypt" => {
      use ring::aead;
      let key = aead::UnboundKey::new(&aead::AES_256_GCM, &secret_key()?);
      let key = aead::LessSafeKey::new(key.ok().context("Invalid key")?);
      let mut nonce = [0; 12];
      getrandom::fill(&mut nonce)?;
      let mut data = text().as_bytes().to_vec();
      let nonce_of = aead::Nonce::assume_unique_for_key;
      let sealed =
        key.seal_in_place_append_tag(nonce_of(nonce), aead::Aad::from(b"OMAPP"), &mut data);
      sealed.ok().context("Encryption failed")?;
      base64.encode([b"OMAPP", &nonce[..], &data].concat()).into()
    }
    "safeStorage.decrypt" => {
      use ring::aead;
      let mut data = base64.decode(text())?;
      ensure!(
        data.len() >= 33 && data.starts_with(b"OMAPP"),
        "Invalid encrypted data"
      );
      let key = aead::UnboundKey::new(&aead::AES_256_GCM, &secret_key()?);
      let key = aead::LessSafeKey::new(key.ok().context("Invalid key")?);
      let nonce = aead::Nonce::try_assume_unique_for_key(&data[5..17]);
      let nonce = nonce.ok().context("Invalid encrypted data")?;
      let plain = key
        .open_in_place(nonce, aead::Aad::from(b"OMAPP"), &mut data[17..])
        .ok()
        .context("Encrypted data authentication failed")?;
      String::from_utf8(plain.to_vec())
        .ok()
        .context("Decrypted data is not UTF-8")?
        .into()
    }
    "shell.trash" => {
      trash(text())?;
      Json::Null
    }
    "shell.openPath" => {
      let (path, id) = (
        args["path"].as_str().unwrap_or_default().to_owned(),
        args["async"].clone(),
      );
      // xdg-open ends when the app took the file, so its exit code is the answer.
      std::thread::spawn(move || {
        let opened = Path::new(&path).exists()
          && std::process::Command::new("xdg-open")
            .arg(&path)
            .status()
            .is_ok_and(|status| status.success());
        emit(json!({"type": "reply", "id": id, "value": opened}));
      });
      Json::Null
    }
    "power.init" => {
      watch_power();
      Json::Null
    }
    // The progress and the count on the launcher icon of docks with the Unity launcher API, like Ubuntu Dock and
    // KDE Plasma. The icon is the one of the desktop file with the name of the program.
    "app.progress" | "app.badge" => {
      // One connection for all updates: docks drop the progress of a sender that leaves the bus.
      static SHOWN: Mutex<((f64, i64), Option<Bus>)> = Mutex::new(((-1., 0), None));
      let mut shown = SHOWN.lock().unwrap_or_else(PoisonError::into_inner);
      let (shown, bus) = &mut *shown;
      let next = match operation {
        "app.progress" => (args.as_f64().unwrap_or(-1.), shown.1),
        _ => (
          shown.0,
          (args.as_str())
            .and_then(|count| count.parse().ok())
            .unwrap_or(0),
        ),
      };
      if next == *shown {
        return Ok(Some(Json::Null));
      }
      *shown = next;
      let (progress, count) = next;
      let update = [
        Value::str(format!("application://{}.desktop", program())),
        Value::dict(vec![
          ("progress", Value::F64(progress.clamp(0., 1.))),
          (
            "progress-visible",
            Value::Bool((0. ..=1.).contains(&progress)),
          ),
          ("count", Value::I64(count)),
          ("count-visible", Value::Bool(count > 0)),
        ]),
      ];
      let path = format!("/com/canonical/unity/launcherentry/{}", std::process::id());
      if bus.is_none() {
        *bus = Bus::session().ok();
      }
      // Without a session bus there is no dock to show it, and Electron does not throw.
      if let Some(connection) = bus
        && connection
          .emit(
            &path,
            "com.canonical.Unity.LauncherEntry",
            "Update",
            &update,
          )
          .is_err()
      {
        *bus = None;
      }
      Json::Null
    }
    "power.battery" => on_battery().into(),
    // Seconds without input: from mutter, from the screen saver service of KDE, or from the X server.
    "power.idle" => {
      let services = [
        (
          "org.gnome.Mutter.IdleMonitor",
          "/org/gnome/Mutter/IdleMonitor/Core",
          "GetIdletime",
        ),
        (
          "org.freedesktop.ScreenSaver",
          "/org/freedesktop/ScreenSaver",
          "GetSessionIdleTime",
        ),
      ];
      // The connection and the first service that answered stay for the next calls.
      static IDLE: Mutex<(Option<Bus>, usize)> = Mutex::new((None, 0));
      let mut idle = IDLE.lock().unwrap_or_else(PoisonError::into_inner);
      let (bus, first) = &mut *idle;
      if bus.is_none() {
        *bus = Bus::session().ok();
      }
      let asked = bus.as_mut().and_then(|bus| {
        (*first..services.len()).find_map(|at| {
          let (name, path, method) = services[at];
          let answer = bus.call(name, path, name, method, &[]).ok()?;
          let time = match answer.first()?.plain() {
            Value::U64(time) => *time,
            Value::U32(time) => u64::from(*time),
            _ => return None,
          };
          *first = at;
          Some(time)
        })
      });
      if asked.is_none() {
        *first = services.len();
      }
      let time = asked.or_else(|| renderer::screen::idle().map(u64::from));
      (time.unwrap_or(0) as f64 / 1000.).into()
    }
    "power.block" => {
      static NEXT: AtomicU32 = AtomicU32::new(1);
      let id = NEXT.fetch_add(1, Ordering::Relaxed);
      let _ = blockers().send((id, Some(args == true)));
      id.into()
    }
    "power.unblock" => {
      let _ = blockers().send((args.as_u64().unwrap_or(0) as u32, None));
      Json::Null
    }
    "screen.displays" => {
      renderer::screen::watch(|| emit(json!({"type": "screen"})));
      let rect = |rect: renderer::Rect| {
        let [x, y, width, height] = [
          rect.origin.x,
          rect.origin.y,
          rect.size.width,
          rect.size.height,
        ]
        .map(|side| side.0.round());
        json!({"x": x, "y": y, "width": width, "height": height})
      };
      let screens = renderer::screen::all().into_iter().map(|screen| {
        let (bounds, work) = (rect(screen.bounds), rect(screen.work_area));
        json!({
          "id": screen.id, "label": "", "bounds": bounds, "workArea": work,
          "size": {"width": bounds["width"], "height": bounds["height"]},
          "workAreaSize": {"width": work["width"], "height": work["height"]},
          "scaleFactor": screen.scale, "rotation": 0, "internal": false, "monochrome": false,
          "touchSupport": "unknown", "accelerometerSupport": "unknown", "colorDepth": 24,
          "depthPerComponent": 8, "displayFrequency": screen.refresh.round(), "detected": true,
        })
      });
      screens.collect::<Vec<_>>().into()
    }
    "screen.cursor" => {
      let at = renderer::screen::pointer().unwrap_or_default();
      json!({"x": at.x.0.round(), "y": at.y.0.round()})
    }
    "shell.showItemInFolder" => {
      let uri = file_uri(text())?;
      let shown = Bus::session().and_then(|mut bus| {
        let args = [
          Value::Array("s".into(), vec![Value::str(&uri)]),
          Value::str(""),
        ];
        bus.call(
          "org.freedesktop.FileManager1",
          "/org/freedesktop/FileManager1",
          "org.freedesktop.FileManager1",
          "ShowItems",
          &args,
        )
      });
      if shown.is_err() {
        let parent = Path::new(text()).parent().context("Expected a file path")?;
        xdg_open(&parent.to_string_lossy());
      }
      Json::Null
    }
    // The accent color of the desktop, or the one that pages draw with.
    "prefs.color" => {
      theme_state();
      let color = match ACCENT.load(Ordering::Relaxed) {
        0 => 0x0075ff,
        color => color & 0xff_ffff,
      };
      format!("#{color:06x}ff").into()
    }
    // As in Electron, the desktop file of the app handles the scheme.
    "app.protocolClient" => {
      let (file, scheme) = (format!("{}.desktop", program()), args["scheme"].as_str());
      let scheme = scheme.unwrap_or_default().trim_end_matches("://");
      let mut settings = std::process::Command::new("xdg-settings");
      match args["action"].as_str() {
        Some("set") => (settings.args(["set", "default-url-scheme-handler", scheme, &file]))
          .status()
          .is_ok_and(|status| status.success()),
        _ => (settings.args(["get", "default-url-scheme-handler", scheme]))
          .output()
          .is_ok_and(|output| output.stdout.trim_ascii() == file.as_bytes()),
      }
      .into()
    }
    "prefs.animation" => {
      let still = theme_state() & 32 != 0;
      json!({
          "shouldRenderRichAnimation": !still, "scrollAnimationsEnabledBySystem": !still,
          "prefersReducedMotion": still,
      })
    }
    "theme.get" => {
      let state = theme_state();
      let dark = state & 1 != 0;
      json!({
          "themeSource": SOURCES[usize::from(SOURCE.load(Ordering::Relaxed))],
          "shouldUseDarkColors": dark, "shouldUseHighContrastColors": state & 2 != 0,
          "shouldUseDarkColorsForSystemIntegratedUI": dark, "shouldUseInvertedColorScheme": false,
          "inForcedColorsMode": false, "prefersReducedTransparency": false, "shouldDifferentiateWithoutColor": false,
      })
    }
    "theme.set" => {
      let source = SOURCES
        .iter()
        .position(|source| *source == text())
        .context("Invalid theme source")?;
      let old = theme_state();
      SOURCE.store(source as u8, Ordering::Relaxed);
      // The title bars that the window manager draws follow the source too.
      let parents = PARENTS.lock().unwrap_or_else(PoisonError::into_inner);
      for window in parents.iter().filter_map(|(_, window, _)| *window) {
        renderer::window_theme(window, (source != 0).then_some(source == 2));
      }
      drop(parents);
      if theme_state() != old {
        emit(json!({"type": "theme"}));
      }
      Json::Null
    }
    "dialog.open" | "dialog.save" => dialog(operation == "dialog.open", args)?,
    "dialog.message" => message(args)?,
    _ => return Ok(None),
  }))
}

#[cfg(test)]
mod tests {
  #[test]
  fn trash_keeps_the_file_and_its_old_path() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a b.txt");
    for _ in 0..2 {
      std::fs::write(&file, "x").unwrap();
      super::trash(file.to_str().unwrap()).unwrap();
      assert!(!file.exists());
    }
    // The trash is the one of the home folder or of the disk of the file.
    let uid = unsafe { libc::getuid() };
    let mut top = dir.path();
    let bins = std::iter::from_fn(|| {
      top = top.parent()?;
      Some(top.join(format!(".Trash-{uid}")))
    });
    let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
    let data = std::env::var_os("XDG_DATA_HOME").map_or(home.join(".local/share"), Into::into);
    let found = bins.chain([data.join("Trash")]).any(|bin| {
      let mut found = true;
      for name in ["a b.txt", "a b.txt.1"] {
        let info = bin.join("info").join(format!("{name}.trashinfo"));
        let Ok(text) = std::fs::read_to_string(&info) else {
          return false;
        };
        found &=
          text.starts_with("[Trash Info]\nPath=") && text.contains("a%20b.txt\nDeletionDate=");
        found &= std::fs::remove_file(bin.join("files").join(name)).is_ok();
        std::fs::remove_file(info).unwrap();
      }
      found
    });
    assert!(found);
  }

  #[test]
  fn paths_become_file_uris() {
    assert_eq!(
      super::file_uri("/tmp/a b%.txt").unwrap(),
      "file:///tmp/a%20b%25.txt"
    );
  }
}
