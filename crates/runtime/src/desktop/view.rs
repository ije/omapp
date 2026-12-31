use super::Desktop;
use crate::css::{self, properties::Prop};
use crate::host::{
  Host,
  context::{JsContext, UNPAINTED},
};
use crate::render::{Pages, Store, ViewState, paint};
use crate::style;
use anyhow::Context as _;
use renderer::{
  App, Event, Pixels, Point, Rect, Utf16Selection, Window, WindowId, point, px, size,
};
use std::{
  cell::{Cell, RefCell},
  collections::HashMap,
  ops::Range,
  path::PathBuf,
  rc::{Rc, Weak},
  time::Instant,
};

// The node under the pointer when a scroll began, its revision then, where the pointer was, and the time of the last
// wheel event.
type WheelTarget = (usize, u64, [f32; 2], Instant);

const BUTTONS: [u8; 5] = [1, 4, 2, 8, 16];

type Views = (Weak<ViewState>, Weak<Input>);

thread_local! {
    static SCRIPTS: Cell<Option<(*mut App, Option<*mut Window>)>> = const { Cell::new(None) };
    static VIEWS: RefCell<HashMap<u64, Views>> = RefCell::default();
}

// The window glue of a page view: input, page scripts and the desktop.
pub(crate) struct Input {
  pub(super) accessibility: RefCell<super::accessibility::Tree>,
  desktop: Rc<RefCell<Desktop>>,
  host: Rc<RefCell<Host>>,
  store: Rc<RefCell<Store>>,
  id: u64,
  window: WindowId,
  queued: Cell<bool>,
  // `__omappLayout` runs at the start of the next frame, and the scroll moves it last saw.
  layout_queued: Cell<bool>,
  moves: Cell<u64>,
  buttons: Cell<u8>,
  origin: Cell<Option<Point<Pixels>>>,
  dropped: RefCell<Vec<PathBuf>>,
  select: RefCell<Option<Select>>,
  // Where the pointer was last, for a menu that opens with no place.
  pointer: Cell<[f32; 2]>,
  bubble: RefCell<Option<Bubble>>,
  // Like in Chrome, the wheel events of a scroll go to the node where it began while it stays in the document.
  wheel_target: Cell<Option<WheelTarget>>,
}

#[derive(Clone)]
pub(crate) struct PageView {
  pub(crate) page: Rc<ViewState>,
  pub(crate) input: Rc<Input>,
}

impl PageView {
  pub(crate) fn new(
    desktop: Rc<RefCell<Desktop>>,
    host: Rc<RefCell<Host>>,
    id: u64,
    window: WindowId,
  ) -> Self {
    let store = host.borrow().store.clone();
    let input = Rc::new(Input {
      accessibility: RefCell::default(),
      desktop,
      host,
      store: store.clone(),
      id,
      window,
      queued: Cell::new(false),
      layout_queued: Cell::new(false),
      moves: Cell::new(0),
      buttons: Cell::new(0),
      origin: Cell::new(None),
      dropped: RefCell::default(),
      select: RefCell::default(),
      pointer: Cell::default(),
      bubble: RefCell::default(),
      wheel_target: Cell::new(None),
    });
    let page = ViewState::new(id, input.clone(), store);
    VIEWS.with_borrow_mut(|views| {
      views.retain(|_, (page, _)| page.strong_count() > 0);
      views.insert(id, (Rc::downgrade(&page), Rc::downgrade(&input)));
    });
    Self { page, input }
  }
}

impl Input {
  // Resize and scroll run before animation frame callbacks. Observers run after layout, in `laid_out`.
  fn frame(self: &Rc<Self>, window: &mut Window, cx: &mut App) {
    let resized = window.will_draw()
      && self.store.try_borrow_mut().is_ok_and(|mut store| {
        let size = window.viewport_size();
        let port = [f32::from(size.width), f32::from(size.height)];
        if !store.resize(self.id, port, false) {
          return false;
        }
        if let Some(page) = store.pages.get_mut(&self.id) {
          page.state.attach_window(window);
          page.dirty = true;
          page.state.geometry.mirror.set_moved();
        }
        true
      });
    let moves = renderer::scroll_moves();
    if !self.layout_queued.replace(false) && self.moves.get() == moves && !resized {
      return;
    }
    self.moves.set(moves);
    if let Some(renderer) = self.try_renderer()
      && let Err(error) = scripted(cx, Some(window), || {
        let arg = if resized { "true" } else { "false" };
        renderer.call_logged("__omappLayout", &[arg], "omapp:layout")
      })
    {
      eprintln!("omapp: {error}");
    }
    // A callback that a listener requests runs in this frame.
    if self.store.try_borrow_mut().ok().is_some_and(|mut store| {
      store
        .page_state_mut(self.id)
        .is_some_and(|dom| std::mem::take(&mut dom.frame_requested))
    }) {
      queue_animation_frame(self.clone(), window);
    }
    self.defer_drive(cx);
  }

  fn renderer(&self) -> Option<Rc<JsContext>> {
    self.desktop.borrow().views.get(&self.id)?.renderer.clone()
  }

  fn try_renderer(&self) -> Option<Rc<JsContext>> {
    self
      .desktop
      .try_borrow()
      .ok()?
      .views
      .get(&self.id)?
      .renderer
      .clone()
  }

  // Only the text in `range`, when it is set.
  fn editing(&self, range: Option<Range<usize>>) -> Option<serde_json::Value> {
    let range = range.map_or_else(Vec::new, |range| {
      vec![range.start.to_string(), range.end.to_string()]
    });
    let range: Vec<&str> = range.iter().map(String::as_str).collect();
    self
      .renderer()?
      .call_value("__omappEditing", &range)
      .ok()
      .filter(|value| !value.is_null())
  }

  fn input(
    &self,
    text: &str,
    range: Option<Range<usize>>,
    marked: bool,
    selected: Option<Range<usize>>,
    window: &mut Window,
    cx: &mut App,
  ) {
    let start = range.as_ref().map(|r| r.start);
    let end = range.as_ref().map(|r| r.end);
    let selected = selected.map(|r| [r.start, r.end]);
    self.run(
      "__omappInput",
      &[
        &serde_json::json!(text).to_string(),
        &serde_json::json!(start).to_string(),
        &serde_json::json!(end).to_string(),
        &marked.to_string(),
        &serde_json::json!(selected).to_string(),
      ],
      window,
      cx,
    );
  }

  fn run(&self, name: &'static str, arguments: &[&str], window: &mut Window, cx: &mut App) {
    if let Err(error) = scripted(cx, Some(window), || {
      let renderer = self.renderer().context("Page is not loaded")?;
      renderer.call_logged(name, arguments, "omapp:input")
    }) {
      eprintln!("omapp: {error}");
    }
    self.defer_drive(cx);
    window.refresh();
  }

  fn defer_drive(&self, cx: &mut App) {
    let desktop = self.desktop.clone();
    cx.defer(move |cx| Desktop::drive(desktop, cx));
  }

  fn drag_files(
    &self,
    kind: &str,
    position: Point<Pixels>,
    types: &[String],
    window: &mut Window,
    cx: &mut App,
  ) {
    let names: Vec<_> = self
      .dropped
      .borrow()
      .iter()
      .map(|path| {
        path
          .file_name()
          .unwrap_or_default()
          .to_string_lossy()
          .into_owned()
      })
      .collect();
    self.run(
      "__omappDrag",
      &[
        &serde_json::json!(kind).to_string(),
        &serde_json::json!(f32::from(position.x)).to_string(),
        &serde_json::json!(f32::from(position.y)).to_string(),
        &serde_json::json!(names).to_string(),
        &serde_json::json!(types).to_string(),
      ],
      window,
      cx,
    );
  }

  fn drop_files(
    &self,
    position: Point<Pixels>,
    items: &[(String, Vec<u8>)],
    window: &mut Window,
    cx: &mut App,
  ) {
    // A drop of files carries only the files.
    let items = match self.dropped.borrow().is_empty() {
      true => page_items(items.to_vec()),
      false => serde_json::json!({}),
    };
    // The page gets the name, size and an index of each file, and reads its bytes when it needs them.
    let mut files = Vec::new();
    for path in self.dropped.take() {
      let Ok(metadata) = std::fs::metadata(&path) else {
        continue;
      };
      let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |time| time.as_millis() as u64);
      let mut host = self.host.borrow_mut();
      let paths = host.dropped.entry(self.id).or_default();
      paths.push(path.to_string_lossy().into_owned());
      files.push(serde_json::json!({"directory":metadata.is_dir(),"name":path.file_name().unwrap_or_default().to_string_lossy(),"file":paths.len() - 1,"size":if metadata.is_dir() { 0 } else { metadata.len() },"lastModified":modified}));
    }
    let payload = crate::engine::payload::Payload {
      value: serde_json::json!([files, f32::from(position.x), f32::from(position.y), items]),
      buffers: Vec::new(),
    };
    if let Err(error) = scripted(cx, Some(window), || {
      let renderer = self.renderer().context("Page is not loaded")?;
      renderer.deliver("__omappDrop", payload)
    }) {
      eprintln!("omapp: {error}");
    }
    self.defer_drive(cx);
    window.refresh();
  }

  fn screen(&self, window: &Window, at: Point<Pixels>) -> [f32; 2] {
    let origin = self.origin.get().unwrap_or_else(|| {
      let origin = window.window_state().content.origin;
      self.origin.set(Some(origin));
      origin
    });
    let at = origin + at * window.zoom();
    [f32::from(at.x), f32::from(at.y)]
  }

  fn pointer(
    &self,
    window: &Window,
    at: Point<Pixels>,
    modifiers: renderer::Modifiers,
    pen: Option<renderer::Pen>,
  ) -> serde_json::Value {
    let [x, y] = self.screen(window, at);
    let mut fields = serde_json::json!({"clientX":f32::from(at.x),"clientY":f32::from(at.y),"screenX":x,"screenY":y,"buttons":self.buttons.get(),"ctrlKey":modifiers.ctrl(),"metaKey":modifiers.command(),"altKey":modifiers.alt(),"shiftKey":modifiers.shift()});
    if let Some(pen) = pen {
      fields["pointerType"] = "pen".into();
      fields["pressure"] = pen.pressure.into();
      (fields["tiltX"], fields["tiltY"]) = (pen.tilt[0].round().into(), pen.tilt[1].round().into());
    }
    fields
  }
}

impl Pages for Input {
  fn drive(&self, cx: &mut App) {
    Desktop::drive(self.desktop.clone(), cx);
  }

  fn queue_layout(self: Rc<Self>, window: &mut Window) {
    if !self.layout_queued.replace(true) {
      window.request_frame();
    }
  }

  // Animation handlers can hide or remove a popup, so run them before its final frame is painted.
  fn animation_events(&self, events: Vec<(usize, &'static str, String, f64)>, cx: &mut App) {
    let renderer = self.renderer();
    for (node, kind, name, elapsed) in events {
      let (pseudo, name) = name.split_once('\0').unwrap_or(("", &name));
      let data = if kind.starts_with("animation") {
        serde_json::json!({"animationName": name, "elapsedTime": elapsed, "pseudoElement": pseudo})
      } else {
        serde_json::json!({"propertyName": name, "elapsedTime": elapsed, "pseudoElement": pseudo})
      };
      if let Some(renderer) = &renderer
        && let Err(error) = renderer.call_logged(
          "__omappDispatch",
          &[
            &serde_json::json!(kind).to_string(),
            &format!("[{node}]"),
            &data.to_string(),
          ],
          "omapp:animation",
        )
      {
        eprintln!("omapp: {error}");
      }
    }
    Desktop::drive(self.desktop.clone(), cx);
  }

  fn popup(self: Rc<Self>) -> Option<renderer::Node> {
    let port = self
      .store
      .try_borrow()
      .ok()?
      .viewports
      .get(&self.id)
      .copied();
    let mut guard = self.select.borrow_mut();
    let Some(select) = guard.as_mut() else {
      let bubble = self.bubble.borrow();
      let Bubble {
        x,
        y,
        tip,
        up,
        lines,
      } = bubble.as_ref()?;
      let (up, tip) = (*up, *tip);
      let gray = renderer::Color::hex(0x888888ff);
      // The arrow paints over the top or bottom border of the box, so it looks open into the box.
      let arrow = renderer::canvas(
        |_, _| (),
        move |bounds, _, window| {
          let tip = bounds.left() + px(tip);
          for row in 0..9 {
            let y = if up {
              bounds.bottom() - px(row as f32 + 1.)
            } else {
              bounds.top() + px(row as f32)
            };
            let half = px(row.min(8) as f32 + 1.);
            if row < 8 {
              window.draw_rect(
                Rect::new(point(tip - half, y), size(half * 2., px(1.))),
                gray,
              );
            }
            if row > 0 {
              let half = half - px(if row < 8 { 1.5 } else { 2. });
              window.draw_rect(
                Rect::new(point(tip - half, y), size(half * 2., px(1.))),
                renderer::Color::WHITE,
              );
            }
          }
        },
      )
      .absolute()
      .left_0()
      .w_full()
      .h(px(9.));
      let icon = renderer::canvas(
        |_, _| (),
        |bounds, _, window| {
          let at = |x: f32, y: f32, h: f32| {
            Rect::new(bounds.origin + point(px(x), px(y)), size(px(3.), px(h)))
          };
          window.draw_box(
            bounds,
            px(2.),
            renderer::Color::hex(0xff8c00ff),
            renderer::Border::default(),
          );
          window.draw_rect(at(10., 5., 7.), renderer::Color::WHITE);
          window.draw_rect(at(10., 15., 3.), renderer::Color::WHITE);
        },
      )
      .size(px(23.))
      .flex_shrink_0();
      let mut text = renderer::node()
        .flex()
        .flex_col()
        .child(renderer::text(lines[0].clone(), None));
      if !lines[1].is_empty() {
        text = text.child(
          renderer::text(lines[1].clone(), None)
            .text_size(px(13.))
            .line_height(px(17.))
            .text_color(renderer::Color::hex(0x444444ff)),
        );
      }
      let mut card = renderer::node()
        .flex()
        .gap_x(px(10.))
        .pt(px(8.))
        .pr(px(8.))
        .pb(px(8.))
        .pl(px(8.))
        .bg(renderer::Color::WHITE)
        .border(px(1.))
        .border_color(gray)
        .font_family("system-ui")
        .text_size(px(14.))
        .line_height(px(23.))
        .text_color(renderer::Color::BLACK)
        .whitespace_nowrap()
        .child(icon)
        .child(text);
      let style = card.style();
      style.corner_radii = renderer::Corners::all(renderer::Length::Px(px(4.))).into();
      style.box_shadow = vec![renderer::BoxShadow {
        color: renderer::Color::BLACK.fade(0.3),
        offset: point(px(2.), px(2.)),
        blur_radius: px(2.),
        spread_radius: px(0.),
        inset: false,
      }];
      let arrow = if up {
        arrow.bottom(px(0.))
      } else {
        arrow.top_0()
      };
      let node = renderer::node()
        .absolute()
        .left(px(*x))
        .top(px(*y))
        .child(card)
        .child(arrow);
      return Some(if up { node.pb(px(8.)) } else { node.pt(px(8.)) });
    };
    let [x, y, width, height] = select.at;
    // The list goes below the select, or above it when there is more room there, with as many rows as fit.
    let below = port.map_or(f32::MAX, |port| port[1]) - y - height;
    let room = below.max(y);
    select.rows = select
      .items
      .len()
      .min(ROWS)
      .min(((room - 2.) / ROW).max(1.) as usize);
    if let Some(current) = select.current {
      select.go(current as isize, 1);
    }
    let tall = select.rows as f32 * ROW + 2.;
    let top = if below >= tall || below >= y {
      y + height
    } else {
      (y - tall).max(0.)
    };
    let colors = if select.dark {
      [0x3b3b3bff, 0xffffffff, 0x9d9d9dff]
    } else {
      [0xffffffff, 0x000000ff, 0x6d6d6dff]
    };
    let [back, text, muted] = colors.map(renderer::Color::hex);
    let line = renderer::Color::hex(0x767676ff);
    let side = if select.menu.is_some() { 12. } else { 4. };
    let rows = select
      .items
      .iter()
      .enumerate()
      .skip(select.top)
      .take(select.rows)
      .map(|(index, item)| {
        let row = renderer::node()
          .h(px(ROW))
          .flex()
          .items_center()
          .pl(px(side))
          .pr(px(side));
        let Some((label, disabled)) = item else {
          return row.child(renderer::node().h(px(1.)).flex_1().bg(line));
        };
        let disabled = *disabled;
        let row = match (select.current == Some(index), disabled) {
          (true, _) => row
            .bg(renderer::Color::hex(0x1967d2ff))
            .text_color(renderer::Color::WHITE),
          (_, true) => row.text_color(muted),
          _ => row,
        };
        let input = self.clone();
        let keys = select.menu.as_ref().map(|menu| &menu.1[index].1);
        let row = row.child(renderer::text(label.clone(), None));
        let row = match keys.filter(|keys| !keys.is_empty()) {
          Some(keys) => row.child(renderer::node().flex_1().min_w(px(32.))).child(
            renderer::node()
              .opacity(0.6)
              .child(renderer::text(keys.clone(), None)),
          ),
          None => row,
        };
        row.on_pointer(move |event, window, cx| match event {
          Event::PointerMove { .. } if !disabled => {
            let mut select = input.select.borrow_mut();
            if select
              .as_mut()
              .is_some_and(|select| select.current.replace(index) != Some(index))
            {
              drop(select);
              input.repaint(Some(window));
            }
          }
          Event::PointerUp { .. } if !disabled => {
            cx.stop_event();
            input.close_select(Some(index), window, cx);
          }
          _ => {}
        })
      });
    let input = self.clone();
    let list = renderer::node()
      .absolute()
      .left(px(x))
      .top(px(top))
      .min_w(px(width))
      .flex()
      .flex_col()
      .bg(back)
      .text_color(text)
      .border(px(1.))
      .border_color(line)
      .text_size(px(13.))
      .line_height(px(ROW))
      .whitespace_nowrap()
      .children(rows)
      .on_pointer(move |event, window, cx| {
        let Event::Wheel { delta, lines, .. } = *event else {
          // A press in the list is not a press outside it.
          if let Event::PointerDown { .. } = event {
            cx.stop_event();
          }
          return;
        };
        let mut guard = input.select.borrow_mut();
        let Some(select) = guard.as_mut() else {
          return;
        };
        select.wheel -= delta.y * if lines { ROW } else { 1. };
        let rows = (select.wheel / ROW).trunc();
        select.wheel -= rows * ROW;
        let last = select.items.len().saturating_sub(select.rows);
        let top = (select.top as isize + rows as isize).clamp(0, last as isize) as usize;
        if select.top != top {
          select.top = top;
          drop(guard);
          input.repaint(Some(window));
        }
      });
    let input = self.clone();
    Some(
      renderer::node()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .on_pointer(move |event, window, cx| match event {
          Event::PointerDown { .. } => {
            cx.stop_event();
            input.close_select(None, window, cx);
          }
          Event::Wheel { .. } => cx.stop_event(),
          _ => {}
        })
        .child(list),
    )
  }

  fn lint(&self, warnings: Vec<String>) {
    for text in warnings {
      crate::native::devtools::log(crate::engine::Role::Renderer(self.id), "error", &text);
    }
  }
}

// Do not use cx or window inside f: reflow accesses them through pointers.
pub(crate) fn scripted<R>(cx: &mut App, window: Option<&mut Window>, f: impl FnOnce() -> R) -> R {
  let previous = SCRIPTS.replace(Some((cx, window.map(|window| window as *mut Window))));
  let result = f();
  SCRIPTS.set(previous);
  result
}

// The page form of clipboard items: an object of types and text, with the bytes of `image/png` in base64.
fn page_items(items: Vec<(String, Vec<u8>)>) -> serde_json::Value {
  use base64::{Engine as _, engine::general_purpose::STANDARD};
  let items = items.into_iter().map(|(kind, data)| {
    let value = match kind.as_str() {
      "image/png" => STANDARD.encode(data),
      _ => String::from_utf8(data)
        .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned()),
    };
    (kind, value.into())
  });
  serde_json::Value::Object(items.collect())
}

pub(super) fn system_items(items: &serde_json::Value) -> Vec<(String, Vec<u8>)> {
  use base64::{Engine as _, engine::general_purpose::STANDARD};
  let items = items.as_object().into_iter().flatten();
  items
    .filter_map(|(kind, value)| {
      let value = value.as_str()?;
      let data = match kind.as_str() {
        "image/png" => STANDARD.decode(value).ok()?,
        _ => value.as_bytes().to_vec(),
      };
      Some((kind.clone(), data))
    })
    .collect()
}

// Reads the clipboard for `None`, else writes the items. `None` when no page script runs from the app's event loop.
pub(super) fn clipboard(items: Option<serde_json::Value>) -> Option<serde_json::Value> {
  let (cx, _) = SCRIPTS.get()?;
  // SAFETY: the pointer comes from `scripted`, whose caller does not touch it until the script returns.
  let cx = unsafe { &*cx };
  Some(match items {
    Some(items) => {
      cx.write_clipboard(system_items(&items));
      serde_json::Value::Null
    }
    None => page_items(cx.read_clipboard()),
  })
}

pub(crate) fn edit(
  renderer: &JsContext,
  app: Option<(&mut App, Option<&mut Window>)>,
  command: &str,
  text: &str,
) {
  let paste = matches!(command, "paste" | "pasteAndMatchStyle");
  let run = |data: &serde_json::Value| {
    let command = serde_json::json!(command).to_string();
    renderer.call("__omappEdit", &[&command, &data.to_string()])
  };
  let result = match app {
    Some((cx, window)) => {
      let data = match paste {
        true => page_items(cx.read_clipboard()),
        false => serde_json::json!(text),
      };
      let result = scripted(cx, window, || run(&data));
      if let Ok(copied) = &result
        && matches!(command, "copy" | "cut")
        && let Ok(items) = serde_json::from_str::<serde_json::Value>(copied)
        && items.is_object()
      {
        cx.write_clipboard(system_items(&items));
      }
      result
    }
    None if paste => run(&serde_json::json!({"text/plain": text})),
    None => run(&serde_json::json!(text)),
  };
  if let Err(error) = result {
    eprintln!("omapp: {error}");
  }
}

// `full`: a read that needs the prepaint, which the last layout for a script left to the frame.
pub(super) fn reflow(id: u64, full: bool) {
  let Some((cx, window)) = SCRIPTS.get() else {
    return;
  };
  let Some(view) = VIEWS.with_borrow(|views| {
    let (page, input) = views.get(&id)?;
    Some(PageView {
      page: page.upgrade()?,
      input: input.upgrade()?,
    })
  }) else {
    return;
  };
  // Reflow after composite frames even if the page is clean: boxes moved without layout. User scrolls move the
  // mirror without one.
  let unpainted = full && UNPAINTED.with_borrow(|pages| pages.contains(&id));
  if view.input.host.try_borrow_mut().is_err()
    || view.page.store.try_borrow_mut().map_or(true, |mut store| {
      let shifted = !unpainted
        && !store.pages.get(&id).is_some_and(|page| page.dirty)
        && store
          .page_state_mut(id)
          .is_some_and(|dom| dom.shift_scrolls());
      shifted
        || !unpainted
          && !store.pages.get(&id).is_some_and(|page| page.dirty)
          && !store
            .page_state(id)
            .is_some_and(|dom| dom.geometry.mirror.moved() || dom.layout.cull.reskipped)
    })
  {
    return;
  }
  let run = |window: &mut Window, cx: &mut App| {
    view.page.reflow(window, cx, full, || events(view.clone()));
    window.refresh();
  };
  // SAFETY: the pointers come from `scripted`, whose caller does not touch them until the script returns.
  let cx = unsafe { &mut *cx };
  match window.map(|window| unsafe { &mut *window }) {
    Some(window) if window.id() == view.input.window => run(window, cx),
    _ => {
      cx.update_window(view.input.window, run);
    }
  }
}

// Builds the accessibility tree, or arms a timer for the changes that must wait.
fn accessibility(input: &Rc<Input>, window: &mut Window, cx: &mut App) {
  // A user scroll moves boxes without a layout, so the mirror needs the move before the tree reads it. An armed
  // timer does it later.
  let moves = renderer::scroll_moves();
  let mut tree = input.accessibility.borrow_mut();
  if tree.active() && tree.moves != moves && !tree.armed {
    tree.moves = moves;
    drop(tree);
    scripted(cx, Some(window), || reflow(input.id, false));
  } else {
    drop(tree);
  }
  let Ok(store) = input.store.try_borrow() else {
    return;
  };
  let mut tree = input.accessibility.borrow_mut();
  let Some(wait) = tree.update(window, input.id, store.pages.get(&input.id)) else {
    return;
  };
  if std::mem::replace(&mut tree.armed, true) {
    return;
  }
  let weak = Rc::downgrade(input);
  cx.timer(wait, move |cx| {
    let Some(input) = weak.upgrade() else {
      return;
    };
    input.accessibility.borrow_mut().armed = false;
    cx.update_window(input.window, |window, cx| accessibility(&input, window, cx));
  })
  .detach();
}

// Run animation callbacks at most once per frame, or recursive requests accumulate.
pub(crate) fn queue_animation_frame(input: Rc<Input>, window: &mut Window) {
  if !input.queued.replace(true) {
    window.next_frame(move |window, cx| animation_frame(input, window, cx));
  }
}

fn animation_frame(input: Rc<Input>, window: &mut Window, cx: &mut App) {
  input.queued.set(false);
  let gap = (window.frame_gap().as_secs_f64() * 1000.).to_string();
  if let Some(renderer) = input.try_renderer()
    && let Err(error) = scripted(cx, Some(window), || {
      renderer.call_logged("__omappAnimationFrame", &[&gap], "omapp:frame")
    })
  {
    eprintln!("omapp: {error}");
  }
  // A frame whose callbacks changed nothing draws nothing.
  if input.store.try_borrow().map_or(true, |store| {
    store.pages.get(&input.id).is_some_and(|page| page.dirty)
      || store
        .graphics
        .get(&input.id)
        .is_some_and(|gpu| gpu.presented())
  }) {
    window.refresh();
  }
  if input
    .store
    .try_borrow_mut()
    .ok()
    .and_then(|mut store| {
      store
        .page_state_mut(input.id)
        .map(|dom| std::mem::take(&mut dom.frame_requested))
    })
    .unwrap_or(false)
  {
    queue_animation_frame(input.clone(), window);
  }
  let desktop = input.desktop.clone();
  cx.defer(move |cx| Desktop::drive(desktop, cx));
}

impl renderer::View for PageView {
  fn render(
    &mut self,
    tree: &renderer::Tree,
    window: &mut Window,
    cx: &mut App,
  ) -> renderer::Child {
    if !window.redrawing()
      && let Some(hud) = self.page.hud.get()
    {
      hud.started.set(std::time::Instant::now());
    }
    self
      .page
      .render_page(tree, window, cx, events(self.clone()))
  }

  fn frame(&mut self, window: &mut Window, cx: &mut App) {
    self.input.frame(window, cx);
  }

  // Resize observers run after the layout of the frame, and intersection observers after them.
  fn laid_out(&mut self, first: bool, window: &mut Window, cx: &mut App) -> bool {
    let input = &self.input;
    if !(input.store.try_borrow())
      .is_ok_and(|store| store.page_state(input.id).is_some_and(|dom| dom.observers))
    {
      return false;
    }
    let Some(renderer) = input.try_renderer() else {
      return false;
    };
    match scripted(cx, Some(window), || {
      renderer.call_logged("__omappObserve", &[&first.to_string()], "omapp:observe")
    }) {
      Ok(changed) => changed == "true",
      Err(error) => {
        eprintln!("omapp: {error}");
        false
      }
    }
  }

  fn suppressed(&self) -> bool {
    crate::render::transition::Captured::suppressed(&self.page)
  }

  fn drawn(&mut self, snapshots: Vec<renderer::Snapshot>, window: &mut Window, cx: &mut App) {
    if self.input.accessibility.borrow().active() {
      accessibility(&self.input, window, cx);
    }
    #[cfg(target_os = "macos")]
    self.page.place_frames(window);
    crate::native::devtools::frame(self.input.id, false);
    // Both entries can belong to the first frame.
    if let Some(timing) = window.paint_timing()
      && let Some(at) = timing
        .fcp
        .or(timing.first)
        .filter(|at| *at >= window.drawn_at())
    {
      let first = timing.first == Some(at);
      let contentful = timing.fcp == Some(at);
      let input = self.input.clone();
      cx.defer(move |cx| {
        if let Some(renderer) = input.try_renderer() {
          let ago = at.elapsed().as_secs_f64() * 1000.;
          if let Err(error) = scripted(cx, None, || {
            renderer.call_logged(
              "__omappPaintTiming",
              &[
                &first.to_string(),
                &contentful.to_string(),
                &ago.to_string(),
              ],
              "omapp:paint-timing",
            )
          }) {
            eprintln!("omapp: {error}");
          }
        }
      });
    }
    // The next frame is a whole interval away, so a collection fits after the tasks of this one.
    crate::engine::SHOWN.store(true, std::sync::atomic::Ordering::Relaxed);
    let desktop = self.input.desktop.clone();
    cx.defer(move |_| Desktop::slack(&desktop));
    let Some(changed) = self.page.drawn(snapshots, window) else {
      return;
    };
    // The script can lay out the page, which needs the view that this call holds.
    let input = self.input.clone();
    cx.defer(move |cx| {
      cx.update_window(input.window, |window, cx| {
        let renderer = input.try_renderer();
        if let Some(renderer) = renderer
          && let Err(error) = scripted(cx, Some(window), || {
            let list = changed
              .iter()
              .map(u64::to_string)
              .collect::<Vec<_>>()
              .join(", ");
            renderer.call_logged("__omappPaint", &[&format!("[{list}]")], "omapp:paint")
          })
        {
          eprintln!("omapp: {error}");
        }
        let desktop = input.desktop.clone();
        cx.defer(move |cx| Desktop::drive(desktop, cx));
      });
    });
  }

  fn window_changed(&mut self, window: &mut Window, cx: &mut App) {
    let input = &self.input;
    input.origin.set(None);
    if let (Ok(mut host), Ok(mut store)) =
      (input.host.try_borrow_mut(), input.store.try_borrow_mut())
    {
      if let Some(state) = store.page_state_mut(input.id) {
        state.window = window.window_state();
      }
      if !host.window_changes.contains(&input.id) {
        host.window_changes.push(input.id);
      }
    }
    input.defer_drive(cx);
  }

  fn event(&mut self, event: &Event, window: &mut Window, cx: &mut App) {
    let (id, input) = (self.input.id, &*self.input);
    match event {
      Event::KeyDown {
        key: named,
        modifiers,
        repeat,
        ime,
      } => {
        let key = named.name.as_str();
        if input.select.borrow().is_some() {
          input.select_key(key, window, cx);
          cx.stop_event();
          return;
        }
        let allowed = Desktop::dispatch(
          input.desktop.clone(),
          id,
          "keydown",
          &[],
          serde_json::json!({"nativeKey":named.name,"keyChar":named.text,"code":named.code,"ctrlKey":modifiers.ctrl(),"metaKey":modifiers.command(),"altKey":modifiers.alt(),"shiftKey":modifiers.shift(),"repeat":repeat,"ime":ime}),
          Some(window),
          cx,
        );
        if !allowed {
          cx.stop_event();
          return;
        }
        if *ime {
          return;
        }
        let primary = if cfg!(target_os = "macos") {
          modifiers.command() && !modifiers.ctrl()
        } else {
          modifiers.ctrl() && !modifiers.command()
        };
        if primary && !modifiers.alt() && matches!(key, "c" | "x" | "v") {
          let renderer = input.renderer();
          if let Some(renderer) = renderer {
            let command = match key {
              "c" => "copy",
              "x" => "cut",
              _ => "paste",
            };
            edit(&renderer, Some((cx, Some(&mut *window))), command, "");
          }
          cx.stop_event();
          window.refresh();
        }
      }
      Event::KeyUp {
        key,
        modifiers,
        ime,
      } => {
        Desktop::dispatch(
          input.desktop.clone(),
          id,
          "keyup",
          &[],
          serde_json::json!({"nativeKey":key.name,"keyChar":key.text,"code":key.code,"ctrlKey":modifiers.ctrl(),"metaKey":modifiers.command(),"altKey":modifiers.alt(),"shiftKey":modifiers.shift(),"ime":ime}),
          Some(window),
          cx,
        );
      }
      Event::ModifiersChanged { modifiers, .. } => {
        Desktop::dispatch(
          input.desktop.clone(),
          id,
          "modifiers",
          &[],
          serde_json::json!({"ctrlKey":modifiers.ctrl(),"metaKey":modifiers.command(),"altKey":modifiers.alt(),"shiftKey":modifiers.shift()}),
          Some(window),
          cx,
        );
      }
      Event::FileEnter { paths, at, types } => {
        *input.dropped.borrow_mut() = paths.clone();
        input.drag_files("enter", *at, types, window, cx);
      }
      Event::FileOver { at } => input.drag_files("over", *at, &[], window, cx),
      Event::FileLeave => input.drag_files("leave", Point::default(), &[], window, cx),
      Event::FileDrop { at, items } => input.drop_files(*at, items, window, cx),
      _ => {}
    }
  }

  fn text_in(
    &mut self,
    range: Range<usize>,
    actual: &mut Option<Range<usize>>,
    _: &mut Window,
    _: &mut App,
  ) -> Option<String> {
    let state = self.input.editing(Some(range.clone()))?;
    let end = range.end.min(state["length"].as_u64()? as usize);
    *actual = Some(range.start.min(end)..end);
    Some(state["text"].as_str()?.to_owned())
  }

  fn selection(&mut self, _: &mut Window, _: &mut App) -> Option<Utf16Selection> {
    let state = self.input.editing(Some(0..0))?;
    let start = state["start"].as_u64()? as usize;
    let end = state["end"].as_u64()? as usize;
    Some(Utf16Selection {
      range: start.min(end)..start.max(end),
      reversed: start > end,
    })
  }

  fn composition(&mut self, _: &mut Window, _: &mut App) -> Option<Range<usize>> {
    let state = self.input.editing(Some(0..0))?;
    Some(state["marked"][0].as_u64()? as usize..state["marked"][1].as_u64()? as usize)
      .filter(|range| range.start <= range.end)
  }

  fn end_composition(&mut self, window: &mut Window, cx: &mut App) {
    if let Some(marked) = self.composition(window, cx)
      && let Some(state) = self.input.editing(Some(marked.clone()))
      && let Some(text) = state["text"].as_str()
      && state["length"]
        .as_u64()
        .is_some_and(|length| marked.end as u64 <= length)
    {
      self
        .input
        .input(text, Some(marked), false, None, window, cx);
    }
  }

  fn insert(&mut self, range: Option<Range<usize>>, text: &str, window: &mut Window, cx: &mut App) {
    self.input.input(text, range, false, None, window, cx);
  }

  fn compose(
    &mut self,
    range: Option<Range<usize>>,
    text: &str,
    selected: Option<Range<usize>>,
    window: &mut Window,
    cx: &mut App,
  ) {
    self.input.input(text, range, true, selected, window, cx);
  }

  fn rect_of(
    &mut self,
    range: Range<usize>,
    window: &mut Window,
    cx: &mut App,
  ) -> Option<Rect<Pixels>> {
    let mut state = self.input.editing(Some(range.end..range.end))?;
    // A password needs the text before the range.
    let id = state["id"].as_u64()? as usize;
    if (self.page.store.borrow().pages.get(&self.input.id))
      .and_then(|page| page.doc.nodes.get(id))
      .is_some_and(|node| node.password())
    {
      state = self.input.editing(Some(0..range.end))?;
    }
    // The IME asks right after an edit, before the next frame lays out the new text, so reflow first.
    scripted(cx, Some(window), || reflow(self.input.id, true));
    let store = self.page.store.borrow();
    let dom = store.page_state(self.input.id)?;
    let password = paint::field::password(&store, self.input.id, id, &state);
    let caret = state["node"]
      .as_u64()
      .map(|node| node as usize)
      .filter(|node| {
        state["end"].as_u64() == Some(range.start as u64)
          && dom.layout.text_layouts.contains_key(node)
      });
    let (node, range) = if dom.layout.text_layouts.contains_key(&id) {
      (id, range)
    } else if let Some(node) = caret {
      let at = state["offset"].as_u64()? as usize;
      (node, at..at + range.len())
    } else {
      let nodes = &store.pages.get(&self.input.id)?.doc.nodes;
      let (mut offset, mut pending, mut found) = (0, vec![id], None);
      while let Some(node) = pending.pop() {
        let current = nodes.get(node)?;
        if current.tag != "#text" {
          pending.extend(current.children.iter().rev());
          continue;
        }
        let length = current.text.encode_utf16().count();
        if range.start <= offset + length {
          found = Some((node, range.start - offset..range.end - offset));
          break;
        }
        offset += length;
      }
      found.unwrap_or((id, range))
    };
    if let Some((layout, text, span, rows, _)) = dom.layout.text_layouts.get(&node) {
      let content = &text[span.clone()];
      let [start, end] = [range.start, range.end].map(|index| {
        let index = password.map_or(index, |value| crate::dom::text::bullets(value, index));
        span.start + crate::dom::text::utf16_index(content, index)
      });
      let at = paint::text::text_position(layout, text, rows, start)?;
      let to = paint::text::text_position(layout, text, rows, end)
        .filter(|to| to.y == at.y && to.x >= at.x)
        .unwrap_or(at);
      let [dx, dy] = dom.geometry.scroll_shift(&dom.styles.walk, node);
      return Some(Rect::new(
        at + point(px(dx), px(dy)),
        size(to.x - at.x, layout.line_height()),
      ));
    }
    // A terminal composes text at its cursor.
    let caret = self.page.terminal_caret(dom, id);
    let bounds = caret.as_ref().or_else(|| dom.geometry.mirror.get(&id))?;
    Some(Rect::new(
      point(px(bounds[0]), px(bounds[1])),
      size(px(bounds[2]), px(bounds[3])),
    ))
  }

  // The web view of a frame takes the pointer only where the frame is the topmost element.
  #[cfg(target_os = "macos")]
  fn passes(&mut self, at: Point<Pixels>, _: &mut Window, _: &mut App) -> bool {
    let Ok(store) = self.page.store.try_borrow() else {
      return true;
    };
    let viewport = *(store.viewports.get(&self.page.id)).unwrap_or(&[800., 600.]);
    let Some(page) = store.pages.get(&self.page.id) else {
      return false;
    };
    let state = &page.state;
    let seen = state.layout.cull.seen.as_ref().map(|seen| &seen.2);
    let Some(computed) = seen.or(state.styles.computed.as_ref()) else {
      return false;
    };
    use crate::render::hit::{Hit, hit_test};
    let at = [at.x, at.y].map(f32::from);
    let hit = hit_test(&page.doc, state, computed, viewport, at, Hit::First);
    let frames = self.page.frames.borrow();
    hit.first().is_some_and(|id| frames.contains_key(id))
  }

  fn index_at(&mut self, point: Point<Pixels>, window: &mut Window, _: &mut App) -> Option<usize> {
    let mut state = self.input.editing(Some(0..0))?;
    let id = state["id"].as_u64()? as usize;
    let whole = {
      let store = self.page.store.borrow();
      let password = (store.pages.get(&self.input.id))
        .and_then(|page| page.doc.nodes.get(id))
        .is_some_and(|node| node.password());
      password
        || store
          .page_state(self.input.id)
          .is_none_or(|dom| !dom.layout.text_layouts.contains_key(&id))
    };
    if whole {
      state = self.input.editing(None)?;
    }
    let store = self.page.store.borrow();
    let dom = store.page_state(self.input.id)?;
    if let Some((layout, text, span, rows, _)) = dom.layout.text_layouts.get(&id) {
      let [dx, dy] = dom.geometry.scroll_shift(&dom.styles.walk, id);
      let point = point - renderer::point(px(dx), px(dy));
      let index = paint::text::text_index(layout, text, rows, point, false)
        .unwrap_or_else(|index| index)
        .clamp(span.start, span.end);
      let index = text[span.start..index].encode_utf16().count();
      return Some(
        paint::field::password(&store, self.input.id, id, &state)
          .map_or(index, |value| crate::dom::text::unbullet(value, index)),
      );
    }
    let bounds = dom.geometry.mirror.get(&id)?;
    let style = dom.styles.computed.as_ref()?.values.get(id)?;
    let face = style::font(style);
    let text = state["text"].as_str()?;
    let font_size = css::value::length(
      style.get(Prop::FONT_SIZE).unwrap_or("16px"),
      16.,
      16.,
      bounds[2],
      bounds[3],
    );
    let line_height = css::value::length(
      style.get(Prop::LINE_HEIGHT).unwrap_or("20px"),
      font_size,
      font_size,
      bounds[2],
      bounds[3],
    )
    .max(1.);
    let row = ((f32::from(point.y) - bounds[1]).max(0.) / line_height) as usize;
    let mut offset = 0;
    let mut selected = "";
    for (index, line) in text.split('\n').enumerate() {
      selected = line;
      if index == row {
        break;
      }
      offset += line.encode_utf16().count() + 1;
    }
    let run = renderer::TextRun {
      len: selected.len(),
      font: face,
      color: renderer::Color::BLACK,
      ..Default::default()
    };
    let line = window
      .text_system()
      .shape_line(selected, px(font_size), &run);
    let index = line.line.nearest_index(point.x - px(bounds[0]));
    Some((offset + selected[..index].encode_utf16().count()).min(text.encode_utf16().count()))
  }
}

// Presses go to the page in the bubble phase, after drag areas and scrollbars could stop them.
fn events(data: PageView) -> renderer::Node {
  renderer::canvas_painting(move |_, _, window| {
        window.paint_volatile();
        data.page.wake_parked(window);
        let view = data.input.clone();
        window.on_capture(move |event, window, cx| {
            let (Event::PointerLeave { at: position } | Event::PointerMove { at: position, .. } | Event::PointerUp { at: position, .. }) = *event else {
                return;
            };
            view.pointer.set([position.x.into(), position.y.into()]);
            if view.select.borrow().is_some() {
                if let Event::PointerUp { button, .. } = *event {
                    view.buttons.set(view.buttons.get() & !BUTTONS[usize::from(button as u8)]);
                }
                return;
            }
            let (kind, button) = match *event {
                Event::PointerLeave { .. } => {
                    let [x, y] = view.screen(window, position);
                    Desktop::dispatch(view.desktop.clone(), view.id, "pointerexit", &[], serde_json::json!({"clientX":f32::from(position.x),"clientY":f32::from(position.y),"screenX":x,"screenY":y}), Some(window), cx);
                    return;
                }
                Event::PointerMove { held, .. } => {
                    if held.is_none() {
                        view.buttons.set(0);
                    }
                    ("pointermove", None)
                }
                Event::PointerUp { button, .. } => {
                    let button = button as u8;
                    view.buttons.set(view.buttons.get() & !BUTTONS[usize::from(button)]);
                    ("pointerup", Some(button))
                }
                _ => return,
            };
            let pen = match *event {
                Event::PointerMove { pen, .. } | Event::PointerUp { pen, .. } => pen,
                _ => None,
            };
            let mut fields = view.pointer(window, position, event.modifiers().unwrap_or_default(), pen);
            if let Some(button) = button {
                fields["button"] = button.into();
            }
            Desktop::dispatch(view.desktop.clone(), view.id, kind, &[], fields, Some(window), cx);
        });
        let view = data.input.clone();
        window.on_bubble(move |event, window, cx| {
            if let Event::PointerDown { at, button, modifiers, clicks, pen } = *event {
                let button = button as u8;
                view.buttons.set(view.buttons.get() | BUTTONS[usize::from(button)]);
                let mut fields = view.pointer(window, at, modifiers, pen);
                (fields["button"], fields["detail"]) = (button.into(), clicks.into());
                Desktop::dispatch(view.desktop.clone(), view.id, "pointerdown", &[], fields, Some(window), cx);
            }
        });
        let view = data.input.clone();
        window.on_capture(move |event, window, cx| {
            let (position, delta, lines, phase, modifiers, pinch) = match *event {
                Event::Wheel { at, delta, lines, phase, modifiers } => (at, delta, lines, phase, modifiers, false),
                // Like Chrome, a pinch is a wheel with `ctrlKey` whose deltaY is -100 ln(scale), and it scrolls nothing.
                Event::Pinch { at, scale, modifiers } => {
                    (at, point(0., 100. * scale.max(0.01).ln()), false, renderer::WheelPhase::None, modifiers.with(renderer::Modifiers::CTRL, true), true)
                }
                _ => return,
            };
            if view.select.borrow().is_some() {
                return;
            }
            if let (renderer::WheelPhase::Began | renderer::WheelPhase::Ended, Ok(host)) =
                (phase, view.host.try_borrow())
                && let Some(link) = &host.link
            {
                let kind = if phase == renderer::WheelPhase::Began {
                    "gestureScrollBegin"
                } else {
                    "gestureScrollEnd"
                };
                link.event(
                    "input-event",
                    view.id,
                    Some(serde_json::json!({"type": kind})),
                    "omapp:input",
                );
            }
            view.clone().queue_layout(window);
            let (mut target, mut wheel, mut terminal) = (None, false, None);
            if let Ok(store) = view.store.try_borrow() {
                let viewport = *store.viewports.get(&view.id).unwrap_or(&[800., 600.]);
                if let Some(page) = store.pages.get(&view.id) {
                    let state = &page.state;
                    let seen = state.layout.cull.seen.as_ref().map(|seen| seen.2.clone()).or_else(|| state.styles.computed.clone());
                    let nodes = &page.doc.nodes;
                    let (at, now) = ([position.x, position.y].map(f32::from), Instant::now());
                    let latched = view.wheel_target.get().filter(|&(.., from, last)| match phase {
                        renderer::WheelPhase::Began => false,
                        // Like Chrome, wheel steps without a gesture are one scroll while they come within 500 ms
                        // and the pointer stays within 10 px of the first one.
                        renderer::WheelPhase::None => now - last < renderer::WHEEL_END && (at[0] - from[0]).hypot(at[1] - from[1]) <= 10.,
                        _ => true,
                    });
                    let up = |id: usize| nodes[id].parent.or_else(|| state.tree.hosts.get(&id).copied());
                    target = match latched {
                        Some((node, revision, ..)) if node < nodes.len() && nodes.revision(node) == revision && std::iter::successors(Some(node), |&id| up(id)).last() == Some(0) => Some(node),
                        _ => seen.as_ref().and_then(|computed| {
                            crate::render::hit::hit_test(&page.doc, state, computed, viewport, at, crate::render::hit::Hit::First).first().copied()
                        }),
                    };
                    let from = latched.map_or(at, |(.., from, _)| from);
                    let ends = phase == renderer::WheelPhase::MomentumEnded;
                    view.wheel_target.set(target.filter(|_| !ends).map(|node| (node, nodes.revision(node), from, now)));
                    if let Some(target) = target {
                        let mut chain = Vec::new();
                        let mut node = Some(target);
                        while let Some(id) = node {
                            if terminal.is_none() && page.doc.nodes[id].tag == "terminal" {
                                terminal = Some((id, state.media.terminals.clone()));
                            }
                            chain.extend(state.geometry.scroll.get(&id).cloned());
                            node = seen.as_ref().and_then(|computed| crate::dom::tree::flat_parent(&page.doc, computed, id));
                        }
                        if !pinch {
                            window.scroll_only(chain);
                        }
                    }
                    wheel = state.wheel;
                }
            }
            if wheel {
                // Like Chrome, a notch of a wheel is 120 in `wheelDelta`: one line on macOS, three lines elsewhere. 40 px
                // are a notch on macOS, and a pinch step is one too.
                let legacy = delta.map(|value| match (pinch, lines) {
                    (true, _) if value == 0. => 0.,
                    (true, _) => 120f32.copysign(value),
                    (_, true) => value * if cfg!(target_os = "macos") { 120. } else { 40. },
                    _ => value * if cfg!(target_os = "macos") { 3. } else { 1. },
                });
                let delta = if lines { delta.map(|value| value * 16.) } else { delta };
                let mut fields = view.pointer(window, position, modifiers, None);
                (fields["wheelDeltaX"], fields["wheelDeltaY"]) = (legacy.x.into(), legacy.y.into());
                (fields["deltaX"], fields["deltaY"]) = ((-delta.x).into(), (-delta.y).into());
                if !Desktop::dispatch(view.desktop.clone(), view.id, "wheel", target.as_slice(), fields, Some(window), cx) {
                    cx.stop_event();
                    return;
                }
            }
            if pinch {
                return cx.stop_event();
            }
            // A terminal scrolls its own rows, or sends the wheel to its program.
            if let Some((node, terminals)) = terminal
                && let Some(terminal) = terminals.borrow_mut().shown(node)
            {
                let mods = u32::from(modifiers.shift()) | u32::from(modifiers.ctrl()) << 1 | u32::from(modifiers.alt()) << 2 | u32::from(modifiers.command()) << 3;
                let rows = delta.y * if lines { 16. } else { 1. };
                terminal.wheel(-rows, mods, position.x.into(), position.y.into());
                crate::engine::Waker::current().wake();
                cx.stop_event();
                window.refresh();
            }
        });
    })
    .absolute()
    .size_full()
}

const ROW: f32 = 20.;
const ROWS: usize = 20;

// The list of a `<select>` where the system has no menu for it.
struct Select {
  id: u64,
  // The label of each option, and whether it is disabled. Separators are `None`.
  items: Vec<Option<(String, bool)>>,
  // The border box of the select.
  at: [f32; 4],
  dark: bool,
  current: Option<usize>,
  // The first row that shows, the rows that show, and the wheel distance that has not scrolled a row yet.
  top: usize,
  rows: usize,
  wheel: f32,
  // For a `Menu.popup` of the app: its request, and the click number and the key text of each row.
  menu: Option<(u64, Vec<(u64, String)>)>,
}

impl Select {
  fn enabled(&self, index: usize) -> bool {
    matches!(self.items.get(index), Some(Some((_, false))))
  }

  // Moves to the nearest enabled option from `target`, first toward `step`.
  fn go(&mut self, target: isize, step: isize) {
    let last = self.items.len() as isize - 1;
    let target = target.clamp(0, last.max(0));
    let found = [step, -step].into_iter().find_map(|step| {
      (0..=last)
        .map(|offset| target + offset * step)
        .take_while(|index| (0..=last).contains(index))
        .find(|index| self.enabled(*index as usize))
    });
    if let Some(index) = found {
      let index = index as usize;
      self.current = Some(index);
      self.top = self
        .top
        .min(index)
        .max((index + 1).saturating_sub(self.rows));
    }
  }
}

// macOS shows a system menu from main instead.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) fn open_select(page: u64, popup: &serde_json::Value) {
  let Some(input) = VIEWS.with_borrow(|views| views.get(&page)?.1.upgrade()) else {
    return;
  };
  let items = popup["items"].as_array().into_iter().flatten();
  let items = items.map(|item| Some((item[0].as_str()?.to_owned(), item[1].as_u64()? != 0)));
  let mut select = Select {
    id: popup["id"].as_u64().unwrap_or(0),
    items: items.collect(),
    at: ["x", "y", "width", "height"].map(|name| popup[name].as_f64().unwrap_or(0.) as f32),
    dark: popup["dark"] == true,
    current: None,
    top: 0,
    rows: ROWS,
    wheel: 0.,
    menu: None,
  };
  if let Some(index) = popup["selected"].as_u64() {
    select.go(index as isize, 1);
  }
  input.select.replace(Some(select));
  input.repaint(None);
}

// A `Menu.popup` of the app, as the same list. Its rows are `[label, enabled, click, keys]`, or `null` for a
// separator.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) fn open_menu(page: u64, menu: &serde_json::Value) {
  let Some(input) = VIEWS.with_borrow(|views| views.get(&page)?.1.upgrade()) else {
    return;
  };
  let rows = menu["items"].as_array().into_iter().flatten();
  let [x, y] = input.pointer.get();
  input.select.replace(Some(Select {
    id: 0,
    items: rows
      .clone()
      .map(|row| Some((row[0].as_str()?.to_owned(), row[1] != true)))
      .collect(),
    at: [
      menu["x"].as_f64().map_or(x, |x| x as f32),
      menu["y"].as_f64().map_or(y, |y| y as f32),
      0.,
      0.,
    ],
    dark: menu["dark"] == true,
    current: None,
    top: 0,
    rows: ROWS,
    wheel: 0.,
    menu: Some((
      menu["request"].as_u64().unwrap_or(0),
      rows
        .map(|row| {
          (
            row[2].as_u64().unwrap_or(0),
            row[3].as_str().unwrap_or_default().to_owned(),
          )
        })
        .collect(),
    )),
  }));
  input.repaint(None);
}

// The validation message of a form control. It goes below the control, or above it when there is no room below, as
// in Chrome.
struct Bubble {
  x: f32,
  y: f32,
  tip: f32,
  up: bool,
  lines: [String; 2],
}

pub(crate) fn show_bubble(page: u64, bubble: &serde_json::Value) {
  let Some(input) = VIEWS.with_borrow(|views| views.get(&page)?.1.upgrade()) else {
    return;
  };
  let shown = (!bubble.is_null())
    .then(|| {
      let store = input.store.try_borrow().ok()?;
      let port = store.viewports.get(&page)?;
      let fonts = &store.pages.get(&page)?.state.fonts;
      let system = fonts.system.as_ref()?;
      let lines = ["message", "title"].map(|name| bubble[name].as_str().unwrap_or("").to_owned());
      let width = |text: &str, font| {
        f32::from(
          crate::render::raster::canvas::text::line(
            system,
            &fonts.aliases,
            font,
            text,
            [0.; 2],
            false,
          )
          .0
          .width,
        )
      };
      let width = 1.
        + 8.
        + 23.
        + 10.
        + width(&lines[0], "14px system-ui").max(width(&lines[1], "13px system-ui"))
        + 9.;
      let height = 49. + if lines[1].is_empty() { 0. } else { 17. };
      let [left, top, wide, tall] =
        ["x", "y", "width", "height"].map(|name| bubble[name].as_f64().unwrap_or(0.) as f32);
      // Chrome places it by the pixels that the control covers.
      let (left, top, wide, tall) = (
        left.floor(),
        top.floor(),
        (left + wide).ceil() - left.floor(),
        (top + tall).ceil() - top.floor(),
      );
      let x = (left + wide / 2. - width / 2.)
        .min(port[0] - width)
        .max(0.)
        .round();
      let up = top + tall + height > port[1] && top >= height;
      Some(Bubble {
        x,
        y: if up { top - height } else { top + tall },
        tip: (left + 14.5).max(x + 17.5).min(x + width - 17.5) - x,
        up,
        lines,
      })
    })
    .flatten();
  input.bubble.replace(shown);
  input.repaint(None);
}

impl Input {
  fn repaint(&self, window: Option<&mut Window>) {
    if let Ok(mut store) = self.store.try_borrow_mut()
      && let Some(page) = store.pages.get_mut(&self.id)
    {
      page.dirty = true;
    }
    if let Some(window) = window {
      window.refresh();
    }
  }

  fn close_select(&self, picked: Option<usize>, window: &mut Window, cx: &mut App) {
    let Some(select) = self.select.take() else {
      return;
    };
    self.repaint(None);
    let picked = picked.filter(|index| select.enabled(*index));
    if let Some((request, clicks)) = &select.menu {
      if let Ok(host) = self.host.try_borrow()
        && let Some(link) = &host.link
      {
        let click = picked.map(|index| clicks[index].0);
        link.event(
          "menu-closed",
          self.id,
          Some(serde_json::json!({"request": request, "click": click})),
          "omapp:menu",
        );
      }
      return window.refresh();
    }
    let index = picked.map_or(-1, |index| index as i64);
    self.run(
      "__omappSelectPicked",
      &[&select.id.to_string(), &index.to_string()],
      window,
      cx,
    );
  }

  // The open list takes all keys.
  fn select_key(&self, key: &str, window: &mut Window, cx: &mut App) {
    let mut guard = self.select.borrow_mut();
    let Some(select) = guard.as_mut() else {
      return;
    };
    let current = select.current.map_or(-1, |index| index as isize);
    let page = select.rows as isize - 1;
    match key {
      "down" => select.go(current + 1, 1),
      "up" => select.go(current - 1, -1),
      "pagedown" => select.go(current + page, 1),
      "pageup" => select.go(current - page, -1),
      "home" => select.go(0, 1),
      "end" => select.go(isize::MAX / 2, -1),
      "enter" | "space" | "tab" | "escape" => {
        let picked = select.current.filter(|_| key != "escape");
        drop(guard);
        return self.close_select(picked, window, cx);
      }
      _ => return,
    }
    drop(guard);
    self.repaint(Some(window));
  }
}
