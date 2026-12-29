use super::Client;
use crate::platform::linux::gpu::Drawn;
use crate::platform::linux::{Action, Drawable, Handles, Native};
use crate::{
  Pixels, Rect, Size, WindowOptions, WindowState,
  platform::{Callbacks, events},
  point, px, size,
};
use anyhow::Result;
use raw_window_handle::{RawDisplayHandle, RawWindowHandle, XcbDisplayHandle, XcbWindowHandle};
use std::{
  cell::Cell,
  cell::RefCell,
  num::NonZeroU32,
  ptr::NonNull,
  rc::Rc,
  rc::Weak,
  sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
  },
  time::{Duration, Instant},
};
use x11rb::connection::Connection as _;
use x11rb::properties::{AspectRatio, WmHints, WmSizeHints, WmSizeHintsSpecification};
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::sync;
use x11rb::protocol::xinput::{ConnectionExt as _, XIEventMask};
use x11rb::protocol::xproto::{self, AtomEnum, ConnectionExt as _, EventMask, PropMode};
use x11rb::wrapper::ConnectionExt as _;
use xim::Client as _;

struct Shape {
  bounds: Rect,
  active: bool,
  fullscreen: bool,
  // Vertical and horizontal.
  maximized: [bool; 2],
  hidden: bool,
  // The window manager waits for this counter after a resize, until the frame of the new size is drawn.
  counter: sync::Counter,
  synced: Option<sync::Int64>,
  drawing_sync: Option<sync::Int64>,
}

// The parts of `WM_NORMAL_HINTS`, in device pixels. 0 is no limit.
struct Limits {
  min: [i32; 2],
  max: [i32; 2],
  // The largest side that the GPU can draw.
  side: i32,
  resizable: bool,
  aspect: f32,
  at: Option<[i32; 2]>,
}

pub(super) struct Toplevel {
  // No frame of the window manager, so the window finds its own resize edges.
  bare: bool,
  // The cursor of the app, and the resize edge under the pointer, whose cursor shows in its place.
  cursor: Cell<crate::Cursor>,
  // 0 while the focus of the page takes no text: then no key goes to the input method.
  pub(super) typing: Cell<u8>,
  edge: Cell<Option<(i8, i8)>>,
  id: xproto::Window,
  visual: xproto::Visualid,
  // The server keeps a colormap and a counter until the client frees them, not until the window closes.
  colormap: Option<xproto::Colormap>,
  pub calls: Callbacks,
  client: Weak<Client>,

  shape: RefCell<Shape>,
  limits: RefCell<Limits>,
  mapped: Cell<bool>,
  // An expose came, so the window lost its pixels.
  exposed: Cell<bool>,
  obscured: Cell<bool>,
  wants: Cell<bool>,
  // Frames come from a timer at the display refresh while this is set. Changing `round` stops a timer.
  ticking: Cell<bool>,
  round: Arc<AtomicU64>,
}

fn handle(id: xproto::Window, visual: xproto::Visualid) -> RawWindowHandle {
  let mut handle = XcbWindowHandle::new(NonZeroU32::new(id).expect("X11 window ids are not zero"));
  handle.visual_id = NonZeroU32::new(visual);
  RawWindowHandle::Xcb(handle)
}

impl Toplevel {
  pub fn open(
    client: &Rc<Client>,
    options: &WindowOptions,
    calls: Callbacks,
  ) -> Result<(Rc<Self>, Handles)> {
    let xcb = &*client.xcb;
    let atoms = &client.atoms;
    let screen = &xcb.setup().roots[client.screen];
    // Transparent windows need a 32-bit visual with alpha.
    let rgb = |visual: &&xproto::Visualtype| {
      (visual.red_mask, visual.green_mask, visual.blue_mask) == (0xff0000, 0xff00, 0xff)
    };
    let deep = screen
      .allowed_depths
      .iter()
      .filter(|depth| depth.depth == 32 && options.transparent);
    let argb = deep
      .flat_map(|depth| {
        depth
          .visuals
          .iter()
          .find(rgb)
          .map(|visual| (visual.visual_id, depth.depth))
      })
      .next();
    let own_colormap = match argb {
      Some((visual, _)) => {
        let colormap = xcb.generate_id()?;
        xcb
          .create_colormap(xproto::ColormapAlloc::NONE, colormap, screen.root, visual)?
          .check()?;
        Some(colormap)
      }
      None => None,
    };
    let colormap = own_colormap.unwrap_or(screen.default_colormap);
    let (visual, depth) = argb.unwrap_or((screen.root_visual, screen.root_depth));
    let scale = client.scale.get();
    let mut pixels = options.bounds.to_device(scale);
    if pixels.size.width <= 0 || pixels.size.height <= 0 {
      pixels.size = size(800, 600);
    }
    let heard = [
      EventMask::EXPOSURE,
      EventMask::STRUCTURE_NOTIFY,
      EventMask::FOCUS_CHANGE,
      EventMask::KEY_PRESS,
      EventMask::KEY_RELEASE,
      EventMask::PROPERTY_CHANGE,
      EventMask::VISIBILITY_CHANGE,
    ];
    let heard = heard
      .into_iter()
      .fold(EventMask::NO_EVENT, |all, one| all | one);
    let aux = xproto::CreateWindowAux::new()
      .border_pixel(screen.black_pixel)
      .colormap(colormap)
      .event_mask(heard);
    let window = xcb.generate_id()?;
    let (x, y) = (pixels.origin.x as i16, pixels.origin.y as i16);
    let (width, height) = (pixels.size.width as u16, pixels.size.height as u16);
    let class = xproto::WindowClass::INPUT_OUTPUT;
    xcb
      .create_window(
        depth,
        window,
        screen.root,
        x,
        y,
        width,
        height,
        0,
        class,
        visual,
        &aux,
      )?
      .check()?;
    let made = (|| -> Result<(sync::Counter, Handles)> {
      let put = |property, kind: AtomEnum, values: &[u32]| -> Result<()> {
        xcb
          .change_property32(PropMode::REPLACE, window, property, kind, values)?
          .check()?;
        Ok(())
      };
      put(atoms.Pid, AtomEnum::CARDINAL, &[std::process::id()])?;
      put(
        atoms.Protocols,
        AtomEnum::ATOM,
        &[atoms.DeleteWindow, atoms.SyncRequest],
      )?;
      let counter = xcb.generate_id()?;
      sync::create_counter(xcb, counter, sync::Int64 { lo: 0, hi: 0 })?.check()?;
      put(atoms.SyncCounter, AtomEnum::CARDINAL, &[counter])?;
      // Drops speak XDND version 5.
      put(atoms.DndAware, AtomEnum::ATOM, &[5])?;
      if options.titlebar_hidden || options.frameless {
        // Motif hints with only the decorations flag, and no decorations.
        let hints = [2, 0, 0, 0, 0];
        xcb
          .change_property32(
            PropMode::REPLACE,
            window,
            atoms.MotifHints,
            atoms.MotifHints,
            &hints,
          )?
          .check()?;
      }
      let pointer = XIEventMask::MOTION | XIEventMask::BUTTON_PRESS | XIEventMask::BUTTON_RELEASE;
      let pointer = pointer | XIEventMask::ENTER | XIEventMask::LEAVE;
      let devices = XIEventMask::HIERARCHY | XIEventMask::DEVICE_CHANGED;
      // Device 1 is all master devices, and 0 all devices.
      for (deviceid, mask) in [(1u16, pointer), (0, devices)] {
        let masks = [x11rb::protocol::xinput::EventMask {
          deviceid,
          mask: vec![mask],
        }];
        xcb.xinput_xi_select_events(window, &masks)?.check()?;
      }
      xcb.flush()?;
      let raw = NonNull::new(xcb.get_raw_xcb_connection());
      let display = RawDisplayHandle::Xcb(XcbDisplayHandle::new(raw, client.screen as i32));
      let handles = Handles(display, handle(window, visual));
      Ok((counter, handles))
    })();
    let (counter, handles) = match made {
      Ok(made) => made,
      Err(error) => {
        let _ = xcb.destroy_window(window);
        if let Some(colormap) = own_colormap {
          let _ = xcb.free_colormap(colormap);
        }
        let _ = xcb.flush();
        return Err(error);
      }
    };
    let bounds = pixels.map(|value| px(value as f32 / scale));
    let shape = Shape {
      bounds,
      active: false,
      fullscreen: false,
      maximized: [false; 2],
      hidden: false,
      counter,
      synced: None,
      drawing_sync: None,
    };
    let made = Rc::new(Self {
      bare: options.titlebar_hidden || options.frameless,
      cursor: Cell::default(),
      typing: Cell::new(1),
      edge: Cell::new(None),
      id: window,
      visual,
      colormap: own_colormap,
      calls,
      client: Rc::downgrade(client),
      shape: RefCell::new(shape),
      limits: RefCell::new(Limits {
        min: [0; 2],
        max: [0; 2],
        side: 0,
        resizable: options.resizable,
        aspect: 0.,
        // Without this hint most window managers choose the place.
        at: Some([i32::from(x), i32::from(y)]),
      }),
      mapped: Cell::new(false),
      exposed: Cell::new(false),
      obscured: Cell::new(false),
      wants: Cell::new(false),
      ticking: Cell::new(false),
      round: Arc::default(),
    });
    client
      .live
      .borrow_mut()
      .windows
      .insert(window, Rc::downgrade(&made));
    made.hint(xcb);
    made.act(Action::Title(options.title.clone()));
    let name = super::super::app_name();
    let class = [name.as_bytes(), b"\0", name.as_bytes(), b"\0"].concat();
    let _ = xcb.change_property8(
      PropMode::REPLACE,
      window,
      AtomEnum::WM_CLASS,
      AtomEnum::STRING,
      &class,
    );
    // The startup notification protocol: the message goes to the root in pieces of 20 bytes.
    if let Some(id) = client.startup.take() {
      let id = id
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace(' ', "\\ ");
      let text = format!("remove: ID={id}\0");
      for (index, piece) in text.as_bytes().chunks(20).enumerate() {
        let mut data = [0; 20];
        data[..piece.len()].copy_from_slice(piece);
        let kind = match index {
          0 => client.atoms.StartupBegin,
          _ => client.atoms.StartupInfo,
        };
        let event = xproto::ClientMessageEvent::new(8, window, kind, data);
        let _ = xcb.send_event(false, client.root, EventMask::PROPERTY_CHANGE, event);
      }
    }
    if options.show {
      let _ = xcb.map_window(window);
    }
    let _ = xcb.flush();
    Ok((made, handles))
  }

  fn hint(&self, xcb: &x11rb::xcb_ffi::XCBConnection) {
    let limits = self.limits.borrow();
    let mut hints = WmSizeHints::new();
    let pair = |[width, height]: [i32; 2]| (width, height);
    if limits.resizable {
      let side = |index: usize| match (limits.max[index], limits.side) {
        (0, side) => side,
        (max, 0) => max,
        (max, side) => max.min(side),
      };
      let max = [side(0), side(1)];
      hints.min_size = (limits.min != [0; 2]).then(|| pair(limits.min.map(|side| side.max(1))));
      hints.max_size =
        (max != [0; 2]).then(|| pair(max.map(|side| if side == 0 { i32::MAX } else { side })));
    } else {
      let extent = self.shape.borrow().bounds.size.to_device(self.scale());
      hints.min_size = Some((extent.width.max(1), extent.height.max(1)));
      hints.max_size = hints.min_size;
    }
    if limits.aspect > 0. {
      let ratio = AspectRatio::new((limits.aspect * 10000.) as i32, 10000);
      hints.aspect = Some((ratio, ratio));
    }
    hints.position = limits
      .at
      .map(|[x, y]| (WmSizeHintsSpecification::UserSpecified, x, y));
    let _ = hints.set_normal_hints(xcb, self.id);
  }

  // Changes a `_NET_WM_STATE` atom: the window manager does it for a mapped window, and reads the property at
  // the map of a hidden one.
  fn set_state(&self, client: &Client, state: xproto::Atom, on: bool) {
    if self.mapped.get() {
      return client.ask_manager(self.id, client.atoms.State, [on as u32, state, 0, 1, 0]);
    }
    let (xcb, property) = (&*client.xcb, client.atoms.State);
    let asked = xcb.get_property(false, self.id, property, AtomEnum::ATOM, 0, u32::MAX);
    let reply = asked.ok().and_then(|cookie| cookie.reply().ok());
    let kept = reply.as_ref().and_then(|reply| reply.value32());
    let mut states: Vec<u32> = kept
      .into_iter()
      .flatten()
      .filter(|kept| *kept != state)
      .collect();
    if on {
      states.push(state);
    }
    let _ = xcb.change_property32(
      PropMode::REPLACE,
      self.id,
      property,
      AtomEnum::ATOM,
      &states,
    );
  }

  fn visible(&self) -> bool {
    self.mapped.get() && !self.obscured.get() || crate::PACE_HIDDEN.load(Ordering::Relaxed)
  }

  fn start(&self) {
    if self.ticking.get() || !self.visible() {
      return;
    }
    self.ticking.set(true);
    let Some(client) = self.client.upgrade() else {
      return;
    };
    let screen = client.monitor(self.shape.borrow().bounds);
    let refresh = screen.map_or(crate::platform::DEFAULT_REFRESH, |screen| {
      Duration::from_secs_f32(1. / screen.refresh)
    });
    let round = self.round.clone();
    let number = round.load(Ordering::Acquire);
    let calls = self.calls;
    crate::platform::post(
      calls.thread,
      Box::new(move || tick(calls, round, number, Instant::now(), refresh)),
    );
  }

  fn stop(&self) {
    self.ticking.set(false);
    self.round.fetch_add(1, Ordering::AcqRel);
  }

  fn visibility_changed(&self) {
    if !self.visible() {
      self.stop();
    } else if self.wants.get() {
      self.start();
    }
    events().changed(self.calls);
  }

  pub fn set_mapped(&self, mapped: bool) {
    self.mapped.set(mapped);
    self.visibility_changed();
  }

  pub fn set_obscured(&self, obscured: bool) {
    if self.obscured.replace(obscured) != obscured {
      self.visibility_changed();
    }
  }

  // The window lost its pixels, so the next frame draws whole.
  pub fn expose(&self) {
    if self.mapped.get() {
      self.exposed.set(true);
      events().appearance_changed(self.calls);
    }
  }

  pub fn focus(&self, active: bool) {
    self.shape.borrow_mut().active = active;
    events().focus_changed(self.calls);
  }

  pub fn sync_request(&self, value: sync::Int64) {
    self.shape.borrow_mut().synced = Some(value);
  }

  /// The resize edge under the pointer. Shows its cursor, or the one of the app again.
  pub fn edge(&self, at: crate::Point<Pixels>, held: bool) -> Option<(i8, i8)> {
    let shape = self.shape.borrow();
    let free = self.bare
      && !held
      && self.limits.borrow().resizable
      && !shape.fullscreen
      && shape.maximized == [false; 2];
    let edge = free.then(|| super::super::resize_edge(at, shape.bounds.size));
    let edge = edge.flatten();
    drop(shape);
    if self.edge.replace(edge) != edge
      && let Some(client) = self.client.upgrade()
    {
      let cursor = edge.map_or(self.cursor.get(), super::super::edge_cursor);
      client.show_cursor(self.id, cursor);
      let _ = client.xcb.flush();
    }
    edge
  }

  /// Lets the window manager move the window (8) or resize it from an edge (0 to 7, from the top left).
  pub fn move_resize(&self, direction: u32) {
    let Some(client) = self.client.upgrade() else {
      return;
    };
    // The window manager can't grab the pointer while the press keeps it grabbed for this window.
    let _ = client.xcb.ungrab_pointer(x11rb::CURRENT_TIME);
    let asked = client.xcb.query_pointer(self.id);
    let Some(pointer) = asked.ok().and_then(|cookie| cookie.reply().ok()) else {
      return;
    };
    // With button 1, from a normal application.
    let (x, y) = (pointer.root_x as u32, pointer.root_y as u32);
    client.ask_manager(self.id, client.atoms.MoveResize, [x, y, direction, 1, 1]);
    let _ = client.xcb.flush();
  }

  pub fn bounds(&self) -> Rect {
    self.shape.borrow().bounds
  }

  // A configure in device pixels.
  pub fn configure(&self, x: i32, y: i32, width: i32, height: i32) {
    let Some(scale) = self.client.upgrade().map(|client| client.scale.get()) else {
      return;
    };
    let extent = size(px(width as f32 / scale), px(height as f32 / scale));
    let resized = {
      let mut shape = self.shape.borrow_mut();
      let resized = extent != shape.bounds.size;
      shape.bounds = Rect::new(point(px(x as f32 / scale), px(y as f32 / scale)), extent);
      resized
    };
    match resized {
      true => events().resized(self.calls, extent, scale),
      false => events().changed(self.calls),
    }
  }

  // A new size from the app applies at once where no `ConfigureNotify` tells it later: no window manager sizes
  // a window that is not mapped, and a window that the user can't resize has its size as both limits, which
  // move first.
  fn sized(&self, xcb: &x11rb::xcb_ffi::XCBConnection, width: u32, height: u32) {
    let fixed = !self.limits.borrow().resizable;
    if !fixed && self.mapped.get() {
      return;
    }
    let scale = self.scale();
    let extent = size(px(width as f32 / scale), px(height as f32 / scale));
    let changed = std::mem::replace(&mut self.shape.borrow_mut().bounds.size, extent) != extent;
    if fixed {
      self.hint(xcb);
    }
    if changed {
      events().resized(self.calls, extent, scale);
      if !self.mapped.get() {
        super::super::frame(self.calls);
      }
    }
  }

  pub fn read_wm_state(&self) {
    let Some(client) = self.client.upgrade() else {
      return;
    };
    let atoms = &client.atoms;
    let asked = client
      .xcb
      .get_property(false, self.id, atoms.State, AtomEnum::ATOM, 0, u32::MAX);
    let Some(property) = asked.ok().and_then(|cookie| cookie.reply().ok()) else {
      return;
    };
    {
      let mut shape = self.shape.borrow_mut();
      (shape.fullscreen, shape.maximized, shape.hidden) = (false, [false; 2], false);
      for atom in property.value32().into_iter().flatten() {
        match atom {
          _ if atom == atoms.Focused => shape.active = true,
          _ if atom == atoms.Fullscreen => shape.fullscreen = true,
          _ if atom == atoms.Tall => shape.maximized[0] = true,
          _ if atom == atoms.Wide => shape.maximized[1] = true,
          _ if atom == atoms.Hidden => shape.hidden = true,
          _ => {}
        }
      }
    }
    events().changed(self.calls);
  }
}

fn tick(calls: Callbacks, round: Arc<AtomicU64>, number: u64, at: Instant, refresh: Duration) {
  if round.load(Ordering::Acquire) != number {
    return;
  }
  if events().frame(calls) == Some(false) {
    super::super::WindowControl(calls.id.0).post(move |native| {
      if round.load(Ordering::Acquire) == number {
        native.frame_done(false);
      }
    });
    return;
  }
  let now = Instant::now();
  let mut next = at + refresh;
  while next < now {
    next += refresh;
  }
  crate::platform::run_after(next.saturating_duration_since(now), move || {
    tick(calls, round, number, next, refresh)
  });
}

impl Native for Toplevel {
  fn scale(&self) -> f32 {
    self
      .client
      .upgrade()
      .map_or(1., |client| client.scale.get())
  }

  fn extent(&self) -> Size<Pixels> {
    self.shape.borrow().bounds.size
  }

  fn state(&self) -> WindowState {
    let shape = self.shape.borrow();
    let client = self.client.upgrade();
    let screen = client.and_then(|client| client.monitor(shape.bounds));
    let (display, work_area) =
      screen.map_or_else(Default::default, |screen| (screen.bounds, screen.work_area));
    WindowState {
      frame: shape.bounds,
      content: shape.bounds,
      minimized: shape.hidden,
      maximized: shape.maximized == [true; 2] && !shape.hidden && !shape.fullscreen,
      fullscreen: shape.fullscreen,
      visible: self.mapped.get(),
      occluded: self.obscured.get(),
      resizing: false,
      display,
      work_area,
    }
  }

  fn active(&self) -> bool {
    self.shape.borrow().active
  }

  fn want_frames(&self) {
    self.wants.set(true);
    self.start();
  }

  fn frame_done(&self, _: bool) {
    self.wants.set(false);
    self.stop();
  }

  fn place_ime(&self, caret: Rect) {
    let Some(client) = self.client.upgrade() else {
      return;
    };
    let mut live = client.live.borrow_mut();
    if live.focus != Some(self.id) {
      return;
    }
    let Some((im, link)) = &mut live.ime else {
      return;
    };
    let corner =
      (caret.origin + point(caret.size.width, caret.size.height)).scale(client.scale.get());
    let spot = xim::Point {
      x: corner.x as i16,
      y: corner.y as i16,
    };
    let attributes = link.attributes(im, Some(spot));
    let _ = im.set_ic_values(link.im, link.ic, attributes);
  }

  fn limit_size(&self, max: i32) {
    if let Some(client) = self.client.upgrade() {
      self.limits.borrow_mut().side = max;
      self.hint(&client.xcb);
    }
  }

  fn before_draw(&self) -> Drawable {
    let mut shape = self.shape.borrow_mut();
    if let Some(sync) = shape.synced.take() {
      shape.drawing_sync = Some(sync);
    }
    let size = shape.bounds.size.to_device(self.scale());
    let pixels = [size.width.max(1) as u32, size.height.max(1) as u32];
    Drawable::Ready(pixels, self.exposed.take())
  }

  // A skipped frame keeps the pixels, which fit the last configure, so the window manager stops its wait.
  fn after_draw(&self, drawn: Drawn) {
    if !matches!(drawn, Drawn::Shown | Drawn::Skipped) {
      return;
    }
    let (counter, synced) = {
      let mut shape = self.shape.borrow_mut();
      (shape.counter, shape.drawing_sync.take())
    };
    if let (Some(value), Some(client)) = (synced, self.client.upgrade()) {
      let _ = sync::set_counter(&*client.xcb, counter, value);
      let _ = client.xcb.flush();
    }
  }

  fn act(&self, action: Action) {
    let Some(client) = self.client.upgrade() else {
      return;
    };
    let (xcb, atoms, id) = (&client.xcb, &client.atoms, self.id);
    match action {
      Action::Title(title) => {
        let (name, string) = (AtomEnum::WM_NAME.into(), AtomEnum::STRING.into());
        for (property, kind) in [(name, string), (atoms.Name, atoms.UTF8_STRING)] {
          let _ = xcb.change_property8(PropMode::REPLACE, id, property, kind, title.as_bytes());
        }
      }
      // ICCCM iconic state.
      Action::Minimize => client.ask_manager(id, atoms.ChangeState, [3, 0, 0, 0, 0]),
      // Toggles of window manager states, from a normal application.
      Action::Zoom => client.ask_manager(id, atoms.State, [2, atoms.Tall, atoms.Wide, 1, 0]),
      Action::Fullscreen => client.ask_manager(id, atoms.State, [2, atoms.Fullscreen, 0, 1, 0]),
      Action::Raise => {
        if !self.mapped.get() {
          let _ = xcb.map_window(id);
        }
        client.ask_manager(id, atoms.ActiveWindow, [1, x11rb::CURRENT_TIME, 0, 0, 0]);
      }
      Action::Resize(extent) => {
        let pixels = extent.to_device(client.scale.get());
        let [width, height] = [pixels.width, pixels.height].map(|side| side.max(1) as u32);
        self.sized(xcb, width, height);
        let _ = xcb.configure_window(
          id,
          &xproto::ConfigureWindowAux::new()
            .width(width)
            .height(height),
        );
      }
      Action::Place(frame) => {
        let pixels = frame.to_device(client.scale.get());
        let [width, height] =
          [pixels.size.width, pixels.size.height].map(|side| side.max(1) as u32);
        self.limits.borrow_mut().at = Some([pixels.origin.x, pixels.origin.y]);
        self.sized(xcb, width, height);
        self.hint(xcb);
        let _ = xcb.configure_window(
          id,
          &xproto::ConfigureWindowAux::new()
            .x(pixels.origin.x)
            .y(pixels.origin.y)
            .width(width)
            .height(height),
        );
      }
      Action::Center => {
        let bounds = self.shape.borrow().bounds;
        let screen = client
          .monitor(bounds)
          .map_or_else(Rect::default, |screen| screen.work_area);
        let at = screen.origin
          + point(
            (screen.size.width - bounds.size.width) / 2.,
            (screen.size.height - bounds.size.height) / 2.,
          );
        return self.act(Action::Place(Rect::new(at, bounds.size)));
      }
      Action::Show => {
        if !self.mapped.get() {
          // A user time of 0 asks the window manager not to give the focus at the map.
          let _ = xcb.change_property32(
            PropMode::REPLACE,
            id,
            atoms.UserTime,
            AtomEnum::CARDINAL,
            &[0],
          );
          let _ = xcb.map_window(id);
        }
      }
      Action::Hide => {
        let _ = xcb.unmap_window(id);
        // ICCCM: a synthetic unmap also withdraws a window that is iconic.
        let event = xproto::UnmapNotifyEvent {
          response_type: xproto::UNMAP_NOTIFY_EVENT,
          sequence: 0,
          event: client.root,
          window: id,
          from_configure: false,
        };
        let to = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        let _ = xcb.send_event(false, client.root, to, event);
      }
      Action::Restore => {
        let (hidden, maximized) = {
          let shape = self.shape.borrow();
          (shape.hidden, shape.maximized != [false; 2])
        };
        if hidden {
          client.ask_manager(id, atoms.ActiveWindow, [1, x11rb::CURRENT_TIME, 0, 0, 0]);
        } else if maximized {
          client.ask_manager(id, atoms.State, [0, atoms.Tall, atoms.Wide, 1, 0]);
        }
      }
      Action::Limits(min, max) => {
        let device = |extent: Size<Pixels>| {
          let pixels = extent.to_device(client.scale.get());
          [pixels.width.max(0), pixels.height.max(0)]
        };
        {
          let mut limits = self.limits.borrow_mut();
          (limits.min, limits.max) = (device(min), device(max));
        }
        self.hint(xcb);
      }
      Action::Resizable(on) => {
        self.limits.borrow_mut().resizable = on;
        self.hint(xcb);
      }
      Action::Aspect(ratio) => {
        self.limits.borrow_mut().aspect = ratio;
        self.hint(xcb);
      }
      Action::Above(on) => self.set_state(&client, atoms.Above, on),
      Action::Sticky(on) => {
        self.set_state(&client, atoms.Sticky, on);
        let current = || {
          let asked = xcb.get_property(
            false,
            client.root,
            atoms.CurrentDesktop,
            AtomEnum::CARDINAL,
            0,
            1,
          );
          let reply = asked.ok()?.reply().ok()?;
          reply.value32()?.next()
        };
        let desktop = if on { Some(u32::MAX) } else { current() };
        if let Some(desktop) = desktop {
          match self.mapped.get() {
            true => client.ask_manager(id, atoms.Desktop, [desktop, 1, 0, 0, 0]),
            false => {
              let _ = xcb.change_property32(
                PropMode::REPLACE,
                id,
                atoms.Desktop,
                AtomEnum::CARDINAL,
                &[desktop],
              );
            }
          }
        }
      }
      Action::Opacity(opacity) => {
        let _ = match opacity < 1. {
          true => {
            let value = (f64::from(opacity.max(0.)) * f64::from(u32::MAX)) as u32;
            xcb.change_property32(
              PropMode::REPLACE,
              id,
              atoms.Opacity,
              AtomEnum::CARDINAL,
              &[value],
            )
          }
          false => xcb.delete_property(id, atoms.Opacity),
        };
      }
      Action::IgnoreMouse(on) => {
        // An empty input shape lets the pointer through to the windows below.
        let _ = match on {
          true => xcb.shape_rectangles(
            shape::SO::SET,
            shape::SK::INPUT,
            xproto::ClipOrdering::UNSORTED,
            id,
            0,
            0,
            &[],
          ),
          false => xcb.shape_mask(shape::SO::SET, shape::SK::INPUT, id, 0, 0, x11rb::NONE),
        };
      }
      Action::Focusable(on) => {
        let mut hints = WmHints::new();
        hints.input = Some(on);
        let _ = hints.set(xcb, id);
      }
      Action::Move => self.move_resize(8),
      Action::Parent(parent, modal) => {
        let transient = AtomEnum::WM_TRANSIENT_FOR;
        let _ = match parent {
          Some(parent) => {
            let owner = [parent as u32];
            xcb.change_property32(PropMode::REPLACE, id, transient, AtomEnum::WINDOW, &owner)
          }
          _ => xcb.delete_property(id, transient.into()),
        };
        self.set_state(&client, atoms.Modal, modal && parent.is_some());
      }
      Action::CancelComposition => client.reset_ime(),
      Action::TextInput(kind) => self.typing.set(kind),
      Action::Cursor(cursor) => {
        self.cursor.set(cursor);
        if self.edge.get().is_none() {
          client.show_cursor(id, cursor);
        }
      }
    }
    let _ = xcb.flush();
  }

  fn handle(&self) -> RawWindowHandle {
    handle(self.id, self.visual)
  }

  fn parent_handle(&self) -> Option<String> {
    Some(format!("x11:{:x}", self.id))
  }
}

impl Drop for Toplevel {
  fn drop(&mut self) {
    self.stop();
    let Some(client) = self.client.upgrade() else {
      return;
    };
    {
      let mut live = client.live.borrow_mut();
      live.windows.remove(&self.id);
      if live.focus == Some(self.id) {
        live.focus = None;
      }
    }
    let _ = client.xcb.destroy_window(self.id);
    let _ = sync::destroy_counter(&*client.xcb, self.shape.borrow().counter);
    if let Some(colormap) = self.colormap {
      let _ = client.xcb.free_colormap(colormap);
    }
    let _ = client.xcb.flush();
  }
}
