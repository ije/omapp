// Tray icons of Linux: StatusNotifierItem objects with a `com.canonical.dbusmenu` menu, on one bus connection.
use super::dbus::{Bus, Message, Value};
use super::linux::emit;
use anyhow::Result;
use base64::{Engine as _, engine::general_purpose::STANDARD as base64};
use serde_json::{Value as Json, json};
use std::sync::{Mutex, OnceLock, PoisonError, mpsc};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";
const MENU: &str = "com.canonical.dbusmenu";

#[derive(Default)]
struct Tray {
  // Width, height and the pixels as ARGB bytes.
  icon: (i32, i32, Vec<u8>),
  tip: String,
  title: String,
  menu: Json,
  revision: u32,
}

type Command = (u64, String, Json);

// The title of each tray, which `getTitle` reads without a wait for the tray thread.
static TITLES: Mutex<Vec<(u64, String)>> = Mutex::new(Vec::new());

pub(super) fn title(id: u64) -> String {
  let titles = TITLES.lock().unwrap_or_else(PoisonError::into_inner);
  let found = titles.iter().find(|(known, _)| *known == id);
  found.map(|(_, title)| title.clone()).unwrap_or_default()
}

/// Sends a `tray.*` operation to the tray thread. False without a session bus.
pub(super) fn call(operation: &str, args: &Json) -> bool {
  static TRAYS: OnceLock<Option<(mpsc::Sender<Command>, std::io::PipeWriter)>> = OnceLock::new();
  let started = TRAYS.get_or_init(|| {
    let (send, commands) = mpsc::channel();
    let (wake, writer) = std::io::pipe().ok()?;
    let thread = std::thread::Builder::new()
      .name("omapp-tray".into())
      .stack_size(256 << 10);
    let run = move || {
      if let Err(error) = serve(&commands, wake) {
        eprintln!("omapp: tray: {error:#}");
      }
    };
    thread.spawn(run).ok()?;
    Some((send, writer))
  });
  let Some((send, wake)) = started else {
    return false;
  };
  let id = args["id"].as_u64().unwrap_or(0);
  if matches!(operation, "tray.title" | "tray.destroy") {
    let mut titles = TITLES.lock().unwrap_or_else(PoisonError::into_inner);
    titles.retain(|(known, _)| *known != id);
    if operation == "tray.title" {
      titles.push((id, args["text"].as_str().unwrap_or_default().to_owned()));
    }
  }
  send.send((id, operation.to_owned(), args.clone())).is_ok()
    && std::io::Write::write_all(&mut &*wake, &[0]).is_ok()
}

fn path(id: u64) -> String {
  format!("/org/omapp/tray/{id}")
}

// A path or the data URL of a nativeImage, as straight ARGB bytes.
pub(super) fn icon(image: &str) -> Result<(i32, i32, Vec<u8>)> {
  let bytes = match image.split_once("base64,") {
    Some((_, data)) if image.starts_with("data:") => base64.decode(data)?,
    _ => std::fs::read(image)?,
  };
  let (mut pixels, width, height, _) = crate::render::raster::image::pixels(&bytes)?;
  // The decoder gives premultiplied BGRA.
  for pixel in pixels.as_chunks_mut::<4>().0 {
    let alpha = u32::from(pixel[3]);
    let straight = |part: u8| match alpha {
      0 => 0,
      alpha => (u32::from(part) * 255 / alpha).min(255) as u8,
    };
    let [blue, green, red] = [pixel[0], pixel[1], pixel[2]].map(straight);
    pixel.copy_from_slice(&[alpha as u8, red, green, blue]);
  }
  Ok((width as i32, height as i32, pixels))
}

fn pixmaps(icon: &(i32, i32, Vec<u8>)) -> Value {
  let bytes = icon.2.iter().map(|byte| Value::Byte(*byte)).collect();
  let image = Value::Struct(vec![
    Value::I32(icon.0),
    Value::I32(icon.1),
    Value::Array("y".into(), bytes),
  ]);
  let images = if icon.2.is_empty() {
    Vec::new()
  } else {
    vec![image]
  };
  Value::Array("(iiay)".into(), images)
}

// The item of a template with the click number `id`, or the list of the root for 0.
fn find(items: &Json, id: u64) -> Option<&Json> {
  items.as_array()?.iter().find_map(|item| {
    if item["click"].as_u64() == Some(id) {
      return Some(item);
    }
    find(&item["submenu"], id)
  })
}

fn properties(item: &Json) -> Value {
  let mut entries = Vec::new();
  if item["type"] == "separator" {
    entries.push(("type", Value::str("separator")));
  } else {
    // An underscore marks the access key of a label.
    let label = item["label"].as_str().unwrap_or_default();
    entries.push(("label", Value::str(label.replace('_', "__"))));
  }
  entries.push(("enabled", Value::Bool(item["enabled"] != false)));
  entries.push(("visible", Value::Bool(item["visible"] != false)));
  if let Some(kind) = item["type"]
    .as_str()
    .filter(|kind| matches!(*kind, "checkbox" | "radio"))
  {
    let kind = if kind == "radio" {
      "radio"
    } else {
      "checkmark"
    };
    entries.push(("toggle-type", Value::str(kind)));
    entries.push((
      "toggle-state",
      Value::I32(i32::from(item["checked"] == true)),
    ));
  }
  if item["submenu"].is_array() {
    entries.push(("children-display", Value::str("submenu")));
  }
  Value::dict(entries)
}

// `(ia{sv}av)` of an item and the items below it, down to `depth` levels (-1 for all).
fn layout(id: i32, own: Value, children: &Json, depth: i32) -> Value {
  let children = children.as_array().filter(|_| depth != 0);
  let children = children.into_iter().flatten().map(|item| {
    let id = item["click"].as_u64().unwrap_or(0) as i32;
    let below = layout(id, properties(item), &item["submenu"], depth - 1);
    Value::Variant(Box::new(below))
  });
  Value::Struct(vec![
    Value::I32(id),
    own,
    Value::Array("v".into(), children.collect()),
  ])
}

// Flips the check box with the click number `id`, or picks it in its group of radio items.
fn toggle(items: &mut Json, id: u64) -> bool {
  let Some(items) = items.as_array_mut() else {
    return false;
  };
  let Some(at) = items.iter().position(|item| item["click"] == id) else {
    return items
      .iter_mut()
      .any(|item| toggle(&mut item["submenu"], id));
  };
  let radio = |item: &Json| item["type"] == "radio";
  if items[at]["type"] == "checkbox" {
    items[at]["checked"] = (items[at]["checked"] != true).into();
  } else if radio(&items[at]) {
    let from = items[..at]
      .iter()
      .rposition(|item| !radio(item))
      .map_or(0, |last| last + 1);
    let to = items[at..]
      .iter()
      .position(|item| !radio(item))
      .map_or(items.len(), |next| at + next);
    for (place, item) in items[from..to].iter_mut().enumerate() {
      item["checked"] = (from + place == at).into();
    }
  } else {
    return false;
  }
  true
}

// A tray with no host stays, and shows when a host starts.
fn register(bus: &mut Bus, id: u64) {
  let args = [Value::str(path(id))];
  let _ = bus.call(
    WATCHER,
    "/StatusNotifierWatcher",
    WATCHER,
    "RegisterStatusNotifierItem",
    &args,
  );
}

fn serve(commands: &mpsc::Receiver<Command>, mut wake: std::io::PipeReader) -> Result<()> {
  // WARNING: each tray has its own connection, because a host removes an icon only when its bus name goes away.
  let mut trays: Vec<(u64, Bus, Tray)> = Vec::new();
  let app = std::env::current_exe().ok();
  let app = app.and_then(|path| Some(path.file_stem()?.to_string_lossy().into_owned()));
  let app = app.unwrap_or_default();
  loop {
    let mut ready = vec![std::os::fd::AsRawFd::as_raw_fd(&wake)];
    ready.extend(trays.iter().map(|(_, bus, _)| bus.fd()));
    let mut ready: Vec<libc::pollfd> = ready
      .into_iter()
      .map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
      })
      .collect();
    // SAFETY: the list lives for the call and the count is its length.
    if unsafe { libc::poll(ready.as_mut_ptr(), ready.len() as libc::nfds_t, -1) } < 0 {
      continue;
    }
    // A tray whose connection fails goes away.
    let mut at = 0;
    trays.retain_mut(|(id, bus, tray)| {
      at += 1;
      let mut messages = Vec::new();
      if ready[at].revents != 0 {
        match bus.signal() {
          Ok(message) => messages.push(message),
          Err(_) => return false,
        }
      }
      // A call below can queue more messages while it waits for its reply.
      let mut messages = messages.into_iter();
      while let Some(message) = messages.next().or_else(|| bus.queued()) {
        if message.signal {
          // A new host: the first value is the name, the third its new owner.
          if message.body.get(2).and_then(Value::as_str) != Some("") {
            register(bus, *id);
          }
          continue;
        }
        let answer = answer(&message, *id, tray, &app);
        let clicked = (message.interface.as_str(), message.member.as_str()) == (MENU, "Event")
          && message.body.get(1).and_then(Value::as_str) == Some("clicked");
        let item = match message.body.first() {
          Some(Value::I32(item)) => *item as u64,
          _ => 0,
        };
        let mut sent = bus.reply(&message, answer.as_deref());
        if clicked && toggle(&mut tray.menu, item) {
          tray.revision += 1;
          let changed = [Value::U32(tray.revision), Value::I32(0)];
          let menu = format!("{}/menu", path(*id));
          sent = sent.and(bus.emit(&menu, MENU, "LayoutUpdated", &changed));
        }
        if sent.is_err() {
          return false;
        }
      }
      true
    });
    if ready[0].revents == 0 {
      continue;
    }
    std::io::Read::read(&mut wake, &mut [0; 64])?;
    for (id, operation, args) in commands.try_iter() {
      if operation == "tray.create" {
        let rule = format!(
          "type='signal',interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0='{WATCHER}'"
        );
        match Bus::session().and_then(|mut bus| bus.watch(&rule).map(|()| bus)) {
          Ok(bus) => trays.push((id, bus, Tray::default())),
          Err(error) => eprintln!("omapp: tray: {error:#}"),
        }
      }
      let Some(at) = trays.iter().position(|(known, ..)| *known == id) else {
        continue;
      };
      let (_, bus, tray) = &mut trays[at];
      let (item, text) = (path(id), args["text"].as_str().unwrap_or_default());
      let sent = match operation.as_str() {
        "tray.create" | "tray.image" => {
          let image = args["image"].as_str().unwrap_or_default();
          match icon(image) {
            Ok(icon) => tray.icon = icon,
            Err(error) => eprintln!("omapp: tray image: {error:#}"),
          }
          match operation.as_str() {
            "tray.create" => {
              register(bus, id);
              Ok(())
            }
            _ => bus.emit(&item, ITEM, "NewIcon", &[]),
          }
        }
        "tray.toolTip" => {
          tray.tip = text.to_owned();
          bus.emit(&item, ITEM, "NewToolTip", &[])
        }
        "tray.title" => {
          tray.title = text.to_owned();
          bus.emit(&item, ITEM, "NewTitle", &[])
        }
        "tray.menu" => {
          tray.menu = args["template"].clone();
          tray.revision += 1;
          let changed = [Value::U32(tray.revision), Value::I32(0)];
          bus.emit(&format!("{item}/menu"), MENU, "LayoutUpdated", &changed)
        }
        "tray.destroy" => Err(anyhow::anyhow!("closed")),
        _ => Ok(()),
      };
      if sent.is_err() {
        trays.remove(at);
      }
    }
  }
}

// The reply to a method call on a tray or its menu, or `None` for a method that it lacks.
fn answer(call: &Message, id: u64, tray: &Tray, app: &str) -> Option<Vec<Value>> {
  let rest = call.path.strip_prefix(path(id).as_str())?;
  let on_menu = match rest {
    "" => false,
    "/menu" => true,
    _ => return None,
  };
  let text = |at: usize| {
    call
      .body
      .get(at)
      .and_then(Value::as_str)
      .unwrap_or_default()
  };
  let number = |value: Option<&Value>| match value.map(Value::plain) {
    Some(Value::I32(number)) => *number,
    _ => 0,
  };
  let variant = |value: Value| Value::Variant(Box::new(value));
  let tip = || {
    Value::Struct(vec![
      Value::str(""),
      Value::Array("(iiay)".into(), Vec::new()),
      Value::str(tray.tip.as_str()),
      Value::str(""),
    ])
  };
  let item = |name: &str| -> Option<Value> {
    Some(match name {
      "Category" => Value::str("ApplicationStatus"),
      "Id" => Value::str(app),
      "Title" => Value::str(match tray.title.as_str() {
        "" => app,
        title => title,
      }),
      "Status" => Value::str("Active"),
      "IconName" | "OverlayIconName" | "AttentionIconName" | "IconThemePath" => Value::str(""),
      "IconPixmap" => pixmaps(&tray.icon),
      "ToolTip" => tip(),
      "ItemIsMenu" => Value::Bool(false),
      "Menu" => Value::Path(format!("{}/menu", path(id))),
      "WindowId" => Value::I32(0),
      _ => return None,
    })
  };
  let menu = |name: &str| -> Option<Value> {
    Some(match name {
      "Version" => Value::U32(3),
      "Status" => Value::str("normal"),
      "TextDirection" => Value::str("ltr"),
      "IconThemePath" => Value::Array("s".into(), Vec::new()),
      _ => return None,
    })
  };
  let own = |name: &str| if on_menu { menu(name) } else { item(name) };
  let event = |name: &str| emit(json!({"type": "tray", "id": id, "event": name}));
  let clicked = |item: i32, kind: &str| {
    if kind == "clicked" {
      emit(json!({"type": "menu", "id": item}));
    }
  };
  let rows = |ids: &[Value]| -> Vec<Value> {
    let ids = ids.iter().map(|id| number(Some(id)) as u64);
    let found = ids.filter_map(|id| Some((id, find(&tray.menu, id)?)));
    found
      .map(|(id, item)| Value::Struct(vec![Value::I32(id as i32), properties(item)]))
      .collect()
  };
  let none = || Value::Array("i".into(), Vec::new());
  Some(match (call.interface.as_str(), call.member.as_str()) {
    ("org.freedesktop.DBus.Properties", "Get") => vec![variant(own(text(1))?)],
    ("org.freedesktop.DBus.Properties", "GetAll") => {
      let names: &[&str] = match on_menu {
        true => &["Version", "Status", "TextDirection", "IconThemePath"],
        false => &[
          "Category",
          "Id",
          "Title",
          "Status",
          "IconName",
          "IconPixmap",
          "ToolTip",
          "ItemIsMenu",
          "Menu",
        ],
      };
      let entries = names.iter().filter_map(|name| Some((*name, own(name)?)));
      vec![Value::dict(entries.collect())]
    }
    (ITEM, "Activate") => {
      event("click");
      Vec::new()
    }
    (ITEM, "SecondaryActivate") => {
      event("middle-click");
      Vec::new()
    }
    (ITEM, "ContextMenu") => {
      event("right-click");
      Vec::new()
    }
    (ITEM, "Scroll") => Vec::new(),
    (MENU, "GetLayout") => {
      let parent = number(call.body.first());
      let depth = number(call.body.get(1));
      let (own, children) = match parent {
        0 => (
          Value::dict(vec![("children-display", Value::str("submenu"))]),
          &tray.menu,
        ),
        parent => {
          let item = find(&tray.menu, parent as u64)?;
          (properties(item), &item["submenu"])
        }
      };
      vec![
        Value::U32(tray.revision),
        layout(parent, own, children, depth),
      ]
    }
    (MENU, "GetGroupProperties") => {
      let ids = call.body.first().map(Value::items).unwrap_or_default();
      vec![Value::Array("(ia{sv})".into(), rows(ids))]
    }
    (MENU, "GetProperty") => {
      let item = find(&tray.menu, number(call.body.first()) as u64)?;
      vec![variant(properties(item).get(text(1))?.clone())]
    }
    (MENU, "Event") => {
      clicked(number(call.body.first()), text(1));
      Vec::new()
    }
    (MENU, "EventGroup") => {
      for event in call.body.first().map(Value::items).unwrap_or_default() {
        let fields = event.items();
        clicked(
          number(fields.first()),
          fields.get(1).and_then(Value::as_str)?,
        );
      }
      vec![none()]
    }
    (MENU, "AboutToShow") => vec![Value::Bool(false)],
    (MENU, "AboutToShowGroup") => vec![none(), none()],
    _ => return None,
  })
}
