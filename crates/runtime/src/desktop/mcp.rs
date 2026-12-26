use super::{Desktop, main::state_json, png};
use crate::{
  engine,
  engine::Role,
  host::link::Link,
  native::devtools::{Done, Host},
};
use anyhow::{Context as _, Result, anyhow, bail};
use renderer::{App, Button, Event, Key, Modifiers, WheelPhase, WindowId, point, px};
use serde_json::{Value, json};
use std::{
  ffi::c_void,
  sync::{Arc, Mutex, OnceLock, PoisonError},
  time::{Duration, Instant, UNIX_EPOCH},
};

static LINK: OnceLock<Link> = OnceLock::new();
static LAUNCH: OnceLock<Instant> = OnceLock::new();
static HOST: Host = Host {
  connect,
  inspect,
  messages,
  contexts,
  wake,
  call,
};

pub(crate) fn start(port: u16, link: Link) -> Result<()> {
  // Convert the CLI's launch time once. Frame timestamps use the monotonic clock.
  if let Ok(start) = std::env::var("OMAPP_DEVTOOLS_START_US")
    && let Ok(us) = start.parse()
    && let Some(at) = UNIX_EPOCH.checked_add(Duration::from_micros(us))
    && let Ok(elapsed) = at.elapsed()
    && let Some(launch) = Instant::now().checked_sub(elapsed)
  {
    let _ = LAUNCH.set(launch);
  }
  let _ = LINK.set(link);
  crate::native::devtools::start(port, &HOST)
}

pub(crate) fn poll(desktop: &Desktop, cx: &mut App) -> bool {
  let mut app = (desktop, cx);
  crate::native::devtools::poll((&raw mut app).cast())
}

extern "C" fn connect(ctx: usize) -> i32 {
  crate::host::context::connect_inspector(ctx).map_or(-1, i32::from)
}

extern "C" fn inspect(ctx: usize, message: *const u8, len: usize) -> bool {
  let message = unsafe { std::slice::from_raw_parts(message, len) };
  crate::host::context::inspect(ctx, &String::from_utf8_lossy(message)).is_ok()
}

extern "C" fn messages(
  list: *mut c_void,
  push: extern "C" fn(*mut c_void, usize, *const u8, usize),
) {
  for (ctx, message) in engine::inspector::messages() {
    push(list, ctx, message.as_ptr(), message.len());
  }
}

extern "C" fn contexts(list: *mut c_void, push: extern "C" fn(*mut c_void, usize, u32, u64)) {
  for (ctx, role) in crate::host::context::contexts() {
    let (role, id) = match role {
      Role::Main => (0, 0),
      Role::Preload(id) => (1, id),
      Role::Renderer(id) => (2, id),
    };
    push(list, ctx, role, id);
  }
}

extern "C" fn wake(key: u64) {
  match LINK.get() {
    Some(link) if key == u64::MAX => link.wake_main(),
    Some(link) => link.wake_page(key),
    None => {}
  }
}

struct Slot(*mut c_void, Done);

unsafe impl Send for Slot {}

// Always reply, even on error: the library waits for each call.
impl Drop for Slot {
  fn drop(&mut self) {
    let text = "The window closed";
    (self.1)(
      self.0,
      false,
      text.as_ptr(),
      text.len(),
      std::ptr::null(),
      0,
    );
  }
}

#[derive(Clone)]
struct Reply(Arc<Mutex<Option<Slot>>>);

impl Reply {
  fn send(&self, result: Result<Value>) {
    self.send_image(result.map(|value| (value, Vec::new())));
  }

  fn send_image(&self, result: Result<(Value, Vec<u8>)>) {
    if let Some(slot) = self.0.lock().unwrap_or_else(PoisonError::into_inner).take() {
      let (ok, data, image) = match result {
        Ok((value, image)) => (true, value.to_string(), image),
        Err(error) => (false, format!("{error:#}"), Vec::new()),
      };
      let image_ptr = if image.is_empty() {
        std::ptr::null()
      } else {
        image.as_ptr()
      };
      (slot.1)(
        slot.0,
        ok,
        data.as_ptr(),
        data.len(),
        image_ptr,
        image.len(),
      );
      std::mem::forget(slot);
    }
  }
}

extern "C" fn call(
  app: *mut c_void,
  op: *const u8,
  op_len: usize,
  args: *const u8,
  args_len: usize,
  reply: *mut c_void,
  done: Done,
) {
  let reply = Reply(Arc::new(Mutex::new(Some(Slot(reply, done)))));
  let op = unsafe { std::slice::from_raw_parts(op, op_len) };
  let args: Value = serde_json::from_slice(unsafe { std::slice::from_raw_parts(args, args_len) })
    .unwrap_or_default();
  let app = unsafe { app.cast::<(&Desktop, &mut App)>().as_mut() };
  let result = match (op, app) {
    (b"cpu", _) => crate::node::system::call("process.cpu", &Value::Null).map(Some),
    (b"perf", _) => {
      renderer::perf::set(args["on"] == true);
      Ok(Some(Value::Null))
    }
    (b"dialog", _) => Ok(Some(super::app::stub_dialogs(&args))),
    (b"clipboard", _) => match args["text"].as_str() {
      Some(text) => super::app::clipboard::write_text(text).map(|()| Some("Written".into())),
      None => super::app::clipboard::read_text().map(|text| Some(text.into())),
    },
    (b"network" | b"ipc", _) => Ok(Some(crate::native::devtools::report(op, &args))),
    (b"emulate", _) => (|| {
      use std::sync::atomic::Ordering;
      let emulated = &crate::native::devtools::EMULATED;
      let mut state = emulated.load(Ordering::Relaxed);
      for (key, bit, on, off) in [
        ("color_scheme", 1, "dark", "light"),
        ("reduced_motion", 32, "reduce", "no-preference"),
      ] {
        let Some(value) = args[key].as_str() else {
          continue;
        };
        let set = match value {
          "system" => 0,
          _ if value == on => bit << 32 | bit,
          _ if value == off => bit << 32,
          _ => bail!("Invalid {key}: {value}"),
        };
        state = state & !(bit << 32 | bit) | set;
      }
      emulated.store(state, Ordering::Relaxed);
      if let Some(link) = LINK.get() {
        link.wake_main();
      }
      Ok(Some(Value::Null))
    })(),
    (b"windows", Some((desktop, cx))) => Ok(Some(desktop.windows(cx))),
    (b"paint", Some((desktop, cx))) => (|| {
      let (id, handle) = desktop.window(args["window"].as_u64())?;
      let timing = cx.update_window(handle, |window, _| {
        let t = window.paint_timing().context("No page loaded")?;
        let ms = |at: Instant, start| at.duration_since(start).as_micros() as f64 / 1000.;
        let startup = t
          .startup
          .zip(LAUNCH.get())
          .map(|(at, &start)| ms(at, start));
        Ok(Some(json!({
          "window": id, "startup": startup,
          "fcp": t.fcp.map(|at| ms(at, t.start)),
          "lcp": t.lcp.map(|at| ms(at, t.start)),
          "size": t.size, "type": t.lcp.map(|_| if t.image { "image" } else { "text" }),
          "final": t.stopped,
        })))
      });
      timing.context("Window unavailable")?
    })(),
    (b"navigate", Some((desktop, _))) => desktop.navigate(&args).map(Some),
    (b"overlay", Some((desktop, cx))) => {
      desktop.window(args["window"].as_u64()).map(|(_, handle)| {
        cx.update_window(handle, |window, _| {
          window.set_frame_debug(args["on"] == true)
        });
        Some(Value::Null)
      })
    }
    (b"screenshot", Some((desktop, cx))) => screenshot(&args, desktop, cx, &reply),
    (b"input", Some((desktop, cx))) => input(&args, desktop, cx, &reply),
    (b"memory", Some((desktop, cx))) => desktop.memory(args["gc"] == true, cx).map(Some),
    (b"maps", Some((desktop, _))) => Ok(Some(
      (desktop.host.borrow().memory(true).into_iter())
        .map(|(id, page)| {
          let maps = page["maps"].as_object().into_iter().flatten();
          let maps = maps.filter(|(_, size)| size[1].as_u64() > Some(0));
          let maps: Vec<_> = maps
            .map(|(name, size)| format!("{name} {}/{}", size[0], size[1]))
            .collect();
          (format!("window {id}"), maps.join(", ").into())
        })
        .collect::<serde_json::Map<_, _>>()
        .into(),
    )),
    _ => Err(anyhow!("Unknown devtools operation")),
  };
  match result {
    Ok(Some(value)) => reply.send(Ok(value)),
    Ok(None) => {}
    Err(error) => reply.send(Err(error)),
  }
}

impl Desktop {
  // The window `id`, or the first one, and its native handle.
  fn window(&self, id: Option<u64>) -> Result<(u64, WindowId)> {
    let window = match id {
      Some(id) => id,
      None => self
        .views
        .keys()
        .copied()
        .min()
        .context("The app has no windows")?,
    };
    let handle = self
      .views
      .get(&window)
      .and_then(|view| view.handle)
      .context("No such window")?;
    Ok((window, handle))
  }

  // The `navigate` tool of a Rust main: starts a load like a page navigation, or with `since` tells the count of
  // ended loads, the URL and the error of the last one.
  pub(crate) fn navigate(&self, args: &Value) -> Result<Value> {
    let id = args["window"].as_u64().context("Expected a window id")?;
    let view = self
      .views
      .get(&id)
      .with_context(|| format!("No window {id}"))?;
    let url = self.host.borrow().page_url(id).map(String::from);
    if args["since"].is_u64() {
      return Ok(json!({"loads": view.loads.0, "url": url, "error": view.loads.1}));
    }
    let target = (args["url"].as_str().map(str::to_owned))
      .or(url)
      .context("The window has no page")?;
    let command = json!({"op":"window","args":["loadFile", id, target, "page"]});
    self
      .link
      .page(crate::host::link::ToPage::Window(id, command));
    Ok(json!({ "loads": view.loads.0 }))
  }

  fn windows(&self, cx: &mut App) -> Value {
    let host = self.host.borrow();
    let mut ids: Vec<_> = self.views.keys().copied().collect();
    ids.sort_unstable();
    let mut list = Vec::new();
    for id in ids {
      let view = &self.views[&id];
      let state = view.handle.and_then(|handle| {
        cx.update_window(handle, |window, _| {
          let mut state = state_json(&window.window_state(), window.is_active());
          state["cursor"] = format!("{:?}", window.cursor()).into();
          if let Some(debug) = window.frame_debug() {
            let built: Vec<_> = (debug.built.iter())
              .map(|bounds| {
                [
                  bounds.origin.x.0,
                  bounds.origin.y.0,
                  bounds.size.width.0,
                  bounds.size.height.0,
                ]
              })
              .collect();
            state["overlay"] = json!({"damage": debug.damage, "built": built});
          }
          state
        })
      });
      list.push(json!({
          "id": id,
          "title": view.title,
          "url": host.page_url(id).as_ref().map(url::Url::as_str),
          "state": state,
          "preload": view.preload.is_some(),
      }));
    }
    json!(list)
  }

  fn memory(&self, gc: bool, cx: &mut App) -> Result<Value> {
    let engine = self
      .views
      .iter()
      .filter_map(|(&id, view)| view.renderer.as_deref().map(|engine| (id, engine)))
      .min_by_key(|(id, _)| *id)
      .map(|(_, engine)| engine);
    if gc && let Some(engine) = engine {
      engine.collect_garbage();
    }
    let heap = engine
      .map(|engine| engine.heap())
      .transpose()?
      .unwrap_or(Value::Null);
    // The native parts of each window, in bytes, with their counts.
    let mut windows = self.host.borrow().memory(true);
    for (id, view) in &self.views {
      let Some(window) = windows.get_mut(&id.to_string()) else {
        continue;
      };
      let mut native = serde_json::Map::new();
      if let Some(parts) = view
        .handle
        .and_then(|handle| cx.update_window(handle, |window, _| window.memory()))
      {
        for (name, count, bytes) in parts {
          native.insert(name.into(), json!({"count": count, "bytes": bytes}));
        }
      }
      // The pixels of canvases and of the canvas images that the window did not take yet.
      let view = view.data.upgrade();
      if let Some(view) = &view
        && let Ok(store) = view.store.try_borrow()
        && let Some(state) = store.page_state(view.id)
      {
        let canvases = &state.media.canvases;
        let bytes = (canvases.values())
          .map(|canvas| canvas.pixels.data().len() + canvas.image.bytes().len())
          .sum::<usize>();
        native.insert(
          "canvas pixels".into(),
          json!({"count": canvases.len(), "bytes": bytes}),
        );
      }
      window["native"] = native.into();
      if let (Some(view), Some(maps)) = (view, window["maps"].as_object_mut()) {
        view.sizes(maps);
      }
    }
    #[cfg(target_os = "macos")]
    let cached = crate::native::malloc::cached();
    #[cfg(not(target_os = "macos"))]
    let cached = 0;
    Ok(json!({
        "rss": crate::node::system::call("process.memory", &Value::Null)?,
        "heap": heap,
        "windows": windows,
        "allocatorCache": cached,
    }))
  }
}

fn screenshot(
  args: &Value,
  desktop: &Desktop,
  cx: &mut App,
  reply: &Reply,
) -> Result<Option<Value>> {
  let (window, handle) = desktop.window(args["window"].as_u64())?;
  let (crop, css, reply) = (
    args["crop"].clone(),
    args["device_pixels"] != true,
    reply.clone(),
  );
  let data = desktop.views.get(&window).map(|view| view.data.clone());
  cx.update_window(handle, |view, _| {
    let (scale, points) = (view.scale_factor(), view.scale_factor() / view.zoom());
    view.capture(move |frame, _| {
      let send = move |frame: Result<super::Frame>| {
        let result = frame.and_then(|frame| png(frame, scale, &crop, css));
        reply.send_image(result.map(|([width, height], bytes)| {
          (
            format!("Window {window}, {width}x{height} pixels").into(),
            bytes,
          )
        }));
      };
      let views = data.and_then(|data| data.upgrade());
      if let Some(frame) =
        super::with_views(views.as_deref(), f64::from(points), frame, send.clone())
      {
        send(frame);
      }
    });
  })
  .context("The window closed")?;
  Ok(None)
}

fn input(args: &Value, desktop: &Desktop, cx: &mut App, reply: &Reply) -> Result<Option<Value>> {
  let (window, handle) = desktop.window(args["window"].as_u64())?;
  let action = args["action"].as_str().context("Expected an action")?;
  let at = point(
    px(args["x"].as_f64().unwrap_or(0.) as f32),
    px(args["y"].as_f64().unwrap_or(0.) as f32),
  );
  let button = match args["button"].as_str() {
    Some("right") => Button::Right,
    Some("middle") => Button::Middle,
    _ => Button::Left,
  };
  let count = args["count"].as_u64().unwrap_or(1).max(1) as usize;
  let modifiers = match args["modifiers"].as_str() {
    Some(held) => {
      Key::parse(&format!("{held}-x"))
        .with_context(|| format!("Invalid modifiers: {held}"))?
        .1
    }
    None => Modifiers::NONE,
  };
  let pen = args["pressure"].as_f64().map(|pressure| renderer::Pen {
    pressure: pressure as f32,
    tilt: ["tilt_x", "tilt_y"].map(|name| args[name].as_f64().unwrap_or(0.) as f32),
  });
  let moved = |at, held| Event::PointerMove {
    at,
    held,
    modifiers,
    pen,
  };
  let down = |at, clicks| Event::PointerDown {
    at,
    button,
    modifiers,
    clicks,
    pen,
  };
  let up = |at, clicks| Event::PointerUp {
    at,
    button,
    modifiers,
    clicks,
    pen,
  };
  let mut events = Vec::new();
  let mut keys = Vec::new();
  match action {
    "click" => {
      events.push(moved(at, None));
      for clicks in 1..=count {
        events.push(down(at, clicks));
        events.push(up(at, clicks));
      }
    }
    "move" => events.push(moved(at, None)),
    "drop" => {
      let paths = args["paths"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|path| path.as_str().map(std::path::PathBuf::from))
        .collect();
      // `data` is an object of types and text, with the bytes of `image/png` in base64, as the page gets them.
      let data = super::view::system_items(&args["data"]);
      let types = data.iter().map(|(kind, _)| kind.clone()).collect();
      events.push(Event::FileEnter { at, paths, types });
      let end = point(
        px(args["to_x"].as_f64().map_or(at.x.0, |x| x as f32)),
        px(args["to_y"].as_f64().map_or(at.y.0, |y| y as f32)),
      );
      events.push(Event::FileOver { at: end });
      if args["hold"].as_bool() != Some(true) {
        events.push(if args["leave"].as_bool() == Some(true) {
          Event::FileLeave
        } else {
          Event::FileDrop {
            at: end,
            items: data,
          }
        });
      }
    }
    "press" => events.push(down(at, 1)),
    "pressed_move" => events.push(moved(at, Some(button))),
    "release" => events.push(up(at, 1)),
    "drag" => {
      let end = point(
        px(args["to_x"].as_f64().context("Expected to_x")? as f32),
        px(args["to_y"].as_f64().context("Expected to_y")? as f32),
      );
      events.push(moved(at, None));
      events.push(down(at, 1));
      for step in 1..=8 {
        events.push(moved(at + (end - at) * (step as f32 / 8.), Some(button)));
      }
      events.push(up(end, 1));
    }
    "scroll" => events.push(Event::Wheel {
      at,
      delta: point(
        -args["delta_x"].as_f64().unwrap_or(0.) as f32,
        -args["delta_y"].as_f64().unwrap_or(0.) as f32,
      ),
      lines: args["lines"].as_bool() == Some(true),
      phase: match args["phase"].as_str() {
        Some("began") => WheelPhase::Began,
        Some("changed") => WheelPhase::Changed,
        Some("ended") => WheelPhase::Ended,
        Some("momentum") => WheelPhase::Momentum,
        Some("momentum_ended") => WheelPhase::MomentumEnded,
        _ => WheelPhase::None,
      },
      modifiers,
    }),
    "pinch" => events.push(Event::Pinch {
      at,
      scale: args["scale"].as_f64().context("Expected a scale")? as f32,
      modifiers,
    }),
    "key" => {
      let key = args["key"].as_str().context("Expected a key")?;
      for part in key.split_whitespace() {
        keys.push(Key::parse(part).with_context(|| format!("Invalid key: {part}"))?);
      }
    }
    "type" => {
      for character in args["text"].as_str().context("Expected text")?.chars() {
        let text = character.to_string();
        let name = text.to_lowercase();
        keys.push((
          Key {
            name,
            text: Some(text),
            code: "",
          },
          modifiers,
        ));
      }
    }
    _ => bail!("Unknown input action: {action}"),
  }
  // A scroll with a phase moves like a trackpad gesture, spread over frames.
  let gesture = action == "scroll" && args["phase"].is_string();
  let reply = reply.clone();
  let sent = format!("Sent {action} to window {window}");
  // Input handlers borrow the desktop, which `Desktop::drive` holds now.
  cx.defer(move |cx| {
    let result = cx.update_window(handle, |window, cx| {
      for event in events {
        match gesture {
          true => window.dispatch_event_at(event, Instant::now(), cx),
          false => window.dispatch_event(event, cx),
        };
      }
      for (key, modifiers) in keys {
        window.press_key(key, modifiers, cx);
      }
    });
    reply.send(result.map(|_| sent.into()).context("The window closed"));
  });
  Ok(None)
}

#[cfg(test)]
mod tests {
  use crate::{
    engine::Role,
    engine::{self, LightJs},
    host::context::JsContext,
  };

  #[test]
  fn inspector_evaluates_pauses_and_disconnects() {
    engine::inspector::DEBUGGING.set(true);
    let engine =
      JsContext::new(LightJs::load().unwrap(), std::rc::Rc::default(), Role::Main).unwrap();
    let [(ctx, Role::Main)] = crate::host::context::contexts()[..] else {
      panic!("Expected one main context");
    };
    assert!(crate::host::context::connect_inspector(ctx).unwrap());
    for message in [
      r#"{"id":1,"method":"Runtime.evaluate","params":{"expression":"6 * 7","returnByValue":true}}"#,
      r#"{"id":2,"method":"Debugger.enable","params":{}}"#,
      r#"{"id":3,"method":"Debugger.setPauseOnDebuggerStatements","params":{"enabled":true}}"#,
    ] {
      crate::host::context::inspect(ctx, message).unwrap();
    }
    let messages: Vec<_> = engine::inspector::messages()
      .into_iter()
      .map(|(_, message)| message)
      .collect();
    assert!(
      messages
        .iter()
        .any(|message| message.contains(r#""id":1"#) && message.contains(r#""value":42"#))
    );
    assert!(
      messages
        .iter()
        .any(|message| message.contains("omapp:bootstrap"))
    );
    assert_eq!(engine.eval("debugger; 'after'", "test").unwrap(), "after");
    drop(engine);
    assert!(crate::host::context::contexts().is_empty());
  }
}
