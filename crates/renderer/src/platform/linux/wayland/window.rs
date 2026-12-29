use super::{Client, Hub, route};
use crate::platform::linux::gpu::Drawn;
use crate::platform::linux::{
  Action, Drawable, Handles, Native, WindowControl, display_after, soon,
};
use crate::{
  Pixels, Rect, Size, WindowOptions, WindowState,
  platform::{Callbacks, events},
  point, px,
};
use anyhow::Result;
use raw_window_handle::{RawWindowHandle, WaylandDisplayHandle, WaylandWindowHandle};
use std::time::{Duration, Instant};
use std::{cell::Cell, cell::RefCell, ptr::NonNull, rc::Rc, rc::Weak};
use wayland_backend::client::ObjectId;
use wayland_client::protocol::{wl_callback, wl_region, wl_surface, wl_surface::WlSurface};
use wayland_client::{Proxy as _, WEnum};
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1;
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1 as decoration;
use wayland_protocols::xdg::foreign::zv2::client::zxdg_exported_v2;
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel};

// A frame that drew nothing gets no frame callback, so the next one waits this long instead.
const RETRY: Duration = Duration::from_micros(16_667);

route! {
    WlSurface, () => on_surface;
    wl_callback::WlCallback, ObjectId => on_callback;
    xdg_surface::XdgSurface, ObjectId => on_xdg;
    xdg_toplevel::XdgToplevel, ObjectId => on_toplevel;
    decoration::ZxdgToplevelDecorationV1, ObjectId => on_decoration;
    wp_fractional_scale_v1::WpFractionalScaleV1, ObjectId => on_fraction;
    zxdg_exported_v2::ZxdgExportedV2, ObjectId => on_exported;
}

// What a toplevel configure asks for, applied when its surface configure comes.
#[derive(Default)]
struct Asked {
  extent: Option<Size<Pixels>>,
  maximized: bool,
  fullscreen: bool,
  resizing: bool,
  suspended: bool,
}

struct Shape {
  extent: Size<Pixels>,
  windowed: Size<Pixels>,
  scale: f32,
  // A buffer scale takes effect with the buffer that matches it, so it waits for the next present.
  buffer_scale: Option<i32>,
  applied_scale: i32,
  outputs: Vec<ObjectId>,
  asked: Option<Asked>,
  maximized: bool,
  fullscreen: bool,
  resizing: bool,
  suspended: bool,
  active: bool,
}

#[derive(Default)]
struct Pace {
  wants: Cell<bool>,
  // The commits whose frame callbacks did not come yet.
  waiting: Cell<u32>,
  queued: Cell<bool>,
  configured: Cell<bool>,
  shown: Cell<bool>,
  presented: Cell<bool>,
  // The last frame committed a buffer, so a frame callback comes for it.
  drew: Cell<bool>,
  timed: Cell<bool>,
  outstanding: Cell<bool>,
  requested: Cell<bool>,
  started: Cell<Option<Instant>>,
}

impl Pace {
  // Whether frames run: the window is shown and configured, or hidden windows get frames too.
  fn live(&self) -> bool {
    self.shown.get() && self.configured.get()
      || crate::PACE_HIDDEN.load(std::sync::atomic::Ordering::Relaxed)
  }
}

// Dropping them destroys the roles before their surface.
struct Roles {
  surface: WlSurface,
  xdg: xdg_surface::XdgSurface,
  role: xdg_toplevel::XdgToplevel,
  frame: Option<decoration::ZxdgToplevelDecorationV1>,
  viewport: Option<WpViewport>,
  fraction: Option<wp_fractional_scale_v1::WpFractionalScaleV1>,
  exported: Option<zxdg_exported_v2::ZxdgExportedV2>,
}

impl Drop for Roles {
  fn drop(&mut self) {
    self
      .exported
      .iter()
      .for_each(zxdg_exported_v2::ZxdgExportedV2::destroy);
    self
      .frame
      .iter()
      .for_each(decoration::ZxdgToplevelDecorationV1::destroy);
    self.role.destroy();
    self.xdg.destroy();
    self.viewport.iter().for_each(WpViewport::destroy);
    self
      .fraction
      .iter()
      .for_each(wp_fractional_scale_v1::WpFractionalScaleV1::destroy);
    self.surface.destroy();
  }
}

pub(super) struct Surface {
  me: Weak<Surface>,
  pub calls: Callbacks,
  client: Weak<Client>,
  transparent: bool,
  draw_scale: Cell<Option<i32>>,
  // The largest side in device pixels, 0 when the window has no limit.
  max_side: Cell<i32>,
  // The smallest and largest size and the resizable flag. A hide drops them and the title in the compositor.
  limits: Cell<(Size<Pixels>, Size<Pixels>, bool)>,
  title: RefCell<String>,
  // No frame of the compositor, so the window finds its own resize edges.
  bare: bool,
  // The resize edge under the pointer, whose cursor shows in place of the one of the app.
  pub edge: Cell<Option<(i8, i8)>>,
  // The name that another app, like the portal, uses to put a dialog over this window.
  exported: RefCell<Option<String>>,
  hide_waiting: Cell<bool>,
  pub cursor: Cell<crate::Cursor>,
  // 0 while the focus of the page takes no text, 2 for a password.
  pub typing: Cell<u8>,
  configure_waiting: Cell<Option<(u32, Option<Asked>)>>,
  resize_waiting: Cell<Option<Size<Pixels>>>,
  drawing: Cell<bool>,
  roles: Roles,
  shape: RefCell<Shape>,
  pace: Pace,
}

fn handle(surface: &WlSurface) -> RawWindowHandle {
  let pointer = NonNull::new(surface.id().as_ptr().cast()).expect("a live Wayland surface");
  RawWindowHandle::Wayland(WaylandWindowHandle::new(pointer))
}

impl Surface {
  pub fn open(
    client: &Rc<Client>,
    options: &WindowOptions,
    calls: Callbacks,
  ) -> Result<(Rc<Self>, Handles)> {
    let (qh, globals) = (&client.qh, &client.globals);
    let surface = globals.compositor.create_surface(qh, ());
    let id = surface.id();
    let xdg = globals.wm_base.get_xdg_surface(&surface, qh, id.clone());
    let role = xdg.get_toplevel(qh, id.clone());
    role.set_title(options.title.clone());
    role.set_app_id(super::super::app_name());
    let frame = globals.decorations.as_ref().map(|manager| {
      let frame = manager.get_toplevel_decoration(&role, qh, id.clone());
      let bare = options.titlebar_hidden || options.frameless;
      frame.set_mode(if bare {
        decoration::Mode::ClientSide
      } else {
        decoration::Mode::ServerSide
      });
      frame
    });
    let fraction = globals
      .fractions
      .as_ref()
      .map(|maker| maker.get_fractional_scale(&surface, qh, id.clone()));
    let viewport = globals
      .viewporter
      .as_ref()
      .map(|maker| maker.get_viewport(&surface, qh, ()));
    let exported = globals
      .exporter
      .as_ref()
      .map(|maker| maker.export_toplevel(&surface, qh, id.clone()));
    let roles = Roles {
      surface,
      xdg,
      role,
      frame,
      viewport,
      fraction,
      exported,
    };
    let extent = options.bounds.size;
    let display = NonNull::new(client.conn.backend().display_ptr().cast())
      .map(|display| {
        raw_window_handle::RawDisplayHandle::Wayland(WaylandDisplayHandle::new(display))
      })
      .ok_or_else(|| anyhow::anyhow!("no Wayland display"));
    let handles = Handles(display?, handle(&roles.surface));
    let shape = Shape {
      extent,
      windowed: extent,
      scale: 1.,
      buffer_scale: None,
      applied_scale: 1,
      outputs: Vec::new(),
      asked: None,
      maximized: false,
      fullscreen: false,
      resizing: false,
      suspended: false,
      active: false,
    };
    let window = Rc::new_cyclic(|me| Self {
      me: me.clone(),
      calls,
      client: Rc::downgrade(client),
      draw_scale: Cell::default(),
      max_side: Cell::default(),
      limits: Cell::new((Size::default(), Size::default(), options.resizable)),
      title: RefCell::new(options.title.clone()),
      bare: options.titlebar_hidden || options.frameless,
      edge: Cell::new(None),
      exported: RefCell::new(None),
      hide_waiting: Cell::default(),
      cursor: Cell::default(),
      typing: Cell::new(1),
      configure_waiting: Cell::default(),
      resize_waiting: Cell::default(),
      drawing: Cell::default(),
      roles,
      transparent: options.transparent,
      shape: RefCell::new(shape),
      pace: Pace::default(),
    });
    window.pace.shown.set(options.show);
    window.limit();
    client
      .live
      .borrow_mut()
      .windows
      .insert(id, Rc::downgrade(&window));
    // The first commit has no buffer and asks for the first configure.
    window.roles.surface.commit();
    Ok((window, handles))
  }

  pub fn surface(&self) -> &WlSurface {
    &self.roles.surface
  }

  /// Finds the resize edge under the pointer. True when it changed, so the cursor must change too.
  pub fn find_edge(&self, at: crate::Point<Pixels>, held: bool) -> bool {
    let shape = self.shape.borrow();
    let (.., resizable) = self.limits.get();
    let free = self.bare && !held && resizable && !shape.fullscreen && !shape.maximized;
    let edge = free.then(|| super::super::resize_edge(at, shape.extent));
    let edge = edge.flatten();
    self.edge.replace(edge) != edge
  }

  /// Lets the compositor resize the window from the edge under the pointer.
  pub fn resize(
    &self,
    seat: &wayland_client::protocol::wl_seat::WlSeat,
    serial: u32,
    (across, down): (i8, i8),
  ) {
    // Top is 1, bottom 2, left 4 and right 8.
    let bits = [1, 0, 2][(down + 1) as usize] | [4, 0, 8][(across + 1) as usize];
    if let Ok(edge) = xdg_toplevel::ResizeEdge::try_from(bits) {
      self.roles.role.resize(seat, serial, edge);
    }
  }

  pub fn focus(&self, active: bool) {
    self.shape.borrow_mut().active = active;
    let calls = self.calls;
    soon(move || events().focus_changed(calls));
  }

  fn kick(&self) {
    let pace = &self.pace;
    if !pace.wants.get() || !pace.live() || pace.waiting.get() > 1 || pace.queued.replace(true) {
      return;
    }
    let me = self.me.clone();
    soon(move || {
      if let Some(window) = me.upgrade() {
        window.pace.queued.set(false);
        window.tick();
      }
    });
  }

  fn tick(&self) {
    let pace = &self.pace;
    // A hidden window gets frames again from `kick` once it is shown and configured.
    if pace.outstanding.get() || !pace.live() {
      return;
    }
    let now = Instant::now();
    let period = self
      .client
      .upgrade()
      .map_or(RETRY, |client| client.period(&self.shape.borrow().outputs));
    // The compositor sends the frame callback only after the GPU drew the frame, so one frame
    // draws ahead of it after a refresh, and the CPU works while the GPU draws.
    let due = pace
      .started
      .get()
      .map(|at| at + period - Duration::from_millis(1));
    match (pace.waiting.get(), due) {
      // A frame that drew nothing has no callback to pace the next one.
      (0, Some(due)) if !pace.drew.get() && due > now => return self.later(due - now),
      (0, _) => {}
      (1, Some(due)) if due > now => return self.later(due - now),
      (1, _) => {}
      _ => return,
    }
    pace.started.set(Some(now));
    pace.drew.set(false);
    pace.outstanding.set(true);
    pace.requested.set(false);
    let calls = self.calls;
    crate::platform::post(
      calls.thread,
      Box::new(move || {
        let more = events().frame(calls) != Some(false);
        WindowControl(calls.id.0).post(move |native| native.frame_done(more));
      }),
    );
  }

  fn later(&self, delay: Duration) {
    if self.pace.timed.replace(true) {
      return;
    }
    let me = self.me.clone();
    display_after(delay, move || {
      if let Some(window) = me.upgrade() {
        window.pace.timed.set(false);
        if window.pace.wants.get() {
          window.tick();
        }
      }
    });
  }

  fn set_size(&self, extent: Option<Size<Pixels>>, scale: Option<f32>) {
    let Some(client) = self.client.upgrade() else {
      return;
    };
    let mut shape = self.shape.borrow_mut();
    let extent = extent.unwrap_or(shape.extent);
    let scale = scale.unwrap_or(shape.scale);
    let changed = extent != shape.extent || scale != shape.scale;
    // An unmaximize goes back to the size that the app asked for last.
    if !shape.maximized && !shape.fullscreen {
      shape.windowed = extent;
    }
    let [width, height] = [extent.width, extent.height].map(|side| (side.0.round() as i32).max(1));
    if changed {
      (shape.extent, shape.scale) = (extent, scale);
      if let Some(viewport) = &self.roles.viewport {
        viewport.set_destination(width, height);
      }
    }
    drop(shape);
    if changed {
      self.limit();
    }
    self.roles.xdg.set_window_geometry(0, 0, width, height);
    if !self.transparent {
      let region = client.globals.compositor.create_region(&client.qh, ());
      region.add(0, 0, width, height);
      self.roles.surface.set_opaque_region(Some(&region));
      region.destroy();
    }
    if changed {
      let calls = self.calls;
      let hidden = !self.pace.shown.get();
      soon(move || {
        events().resized(calls, extent, scale);
        if hidden {
          super::super::frame(calls);
        }
      });
    }
  }

  fn configure(&self, serial: u32, asked: Option<Asked>) {
    // Only the last serial is acked. A configure without toplevel state keeps the state of the one before.
    if self.drawing.get() {
      let kept = self.configure_waiting.take().and_then(|(_, kept)| kept);
      self.configure_waiting.set(Some((serial, asked.or(kept))));
      return;
    }
    let extent = {
      let shape = &mut *self.shape.borrow_mut();
      asked.and_then(|asked| {
        let restored = shape.maximized && !asked.maximized;
        shape.maximized = asked.maximized;
        shape.fullscreen = asked.fullscreen;
        shape.resizing = asked.resizing;
        shape.suspended = asked.suspended;
        if asked.maximized || asked.fullscreen {
          return asked.extent;
        }
        let extent = if restored {
          Some(shape.windowed)
        } else {
          asked.extent
        };
        shape.windowed = extent.unwrap_or(shape.windowed);
        extent
      })
    };
    // The ack goes first, so the next commit answers this configure.
    self.roles.xdg.ack_configure(serial);
    self.set_size(extent, None);
    let first = !self.pace.configured.replace(true);
    let calls = self.calls;
    soon(move || {
      if !first {
        events().appearance_changed(calls);
      }
      events().changed(calls);
    });
    if first {
      self.kick();
    }
  }

  fn limit(&self) {
    let (min, max, resizable) = self.limits.get();
    let shape = self.shape.borrow();
    let whole =
      |extent: Size<Pixels>| [extent.width, extent.height].map(|side| side.0.round() as i32);
    let (min, max) = match resizable {
      true => {
        let side = (self.max_side.get() as f32 / shape.scale) as i32;
        let most = |max: i32| match (max, side) {
          (0, side) => side,
          (max, 0) => max,
          (max, side) => max.min(side),
        };
        (whole(min), whole(max).map(most))
      }
      // A window that the user can't resize has its size as both limits.
      false => (whole(shape.extent), whole(shape.extent)),
    };
    self.roles.role.set_min_size(min[0], min[1]);
    self.roles.role.set_max_size(max[0], max[1]);
  }

  // Takes the buffer off the surface. The compositor then forgets the state of the toplevel, so it is sent
  // again, and the commit without a buffer asks for the configure that a later show waits for.
  fn hide(&self) {
    let pace = &self.pace;
    pace.shown.set(false);
    pace.configured.set(false);
    pace.presented.set(false);
    pace.waiting.set(0);
    pace.drew.set(false);
    let (surface, role) = (&self.roles.surface, &self.roles.role);
    surface.attach(None, 0, 0);
    surface.commit();
    role.set_title(self.title.borrow().clone());
    role.set_app_id(super::super::app_name());
    self.limit();
    surface.commit();
    let calls = self.calls;
    soon(move || events().changed(calls));
  }

  fn integer_scale(&self, scale: i32) {
    let scale = scale.max(1);
    self.shape.borrow_mut().buffer_scale = Some(scale);
    self.set_size(None, Some(scale as f32));
  }
}

impl Native for Surface {
  fn scale(&self) -> f32 {
    self.shape.borrow().scale
  }

  fn extent(&self) -> Size<Pixels> {
    self.shape.borrow().extent
  }

  fn state(&self) -> WindowState {
    let shape = self.shape.borrow();
    let bounds = Rect::new(point(px(0.), px(0.)), shape.extent);
    let display = self
      .client
      .upgrade()
      .and_then(|client| client.screen(&shape.outputs));
    let display = display.unwrap_or_default();
    WindowState {
      frame: bounds,
      content: bounds,
      minimized: false,
      maximized: shape.maximized && !shape.fullscreen,
      fullscreen: shape.fullscreen,
      visible: self.pace.shown.get() && !shape.suspended,
      occluded: false,
      resizing: shape.resizing,
      display,
      work_area: display,
    }
  }

  fn active(&self) -> bool {
    self.shape.borrow().active
  }

  fn want_frames(&self) {
    self.pace.wants.set(true);
    self.pace.requested.set(true);
    self.kick();
  }

  fn frame_done(&self, more: bool) {
    self.pace.outstanding.set(false);
    self.pace.wants.set(more || self.pace.requested.get());
    match self.pace.wants.get() {
      true if self.pace.drew.get() || self.pace.waiting.get() > 0 => self.tick(),
      true => {
        let client = self.client.upgrade();
        let period = client.map_or(RETRY, |client| client.period(&self.shape.borrow().outputs));
        self.later(period)
      }
      false => {}
    }
  }

  fn limit_size(&self, max: i32) {
    self.max_side.set(max);
    self.limit();
  }

  fn before_draw(&self) -> Drawable {
    let size = || {
      let shape = self.shape.borrow();
      let size = shape.extent.to_device(shape.scale);
      [size.width.max(1) as u32, size.height.max(1) as u32]
    };
    let Some(client) = self.client.upgrade() else {
      return Drawable::Hidden(size());
    };
    let pace = &self.pace;
    if !pace.shown.get() {
      return Drawable::Hidden(size());
    }
    if !pace.configured.get() {
      return Drawable::Waiting;
    }
    self.drawing.set(true);
    // The present commits this request with its buffer.
    pace.waiting.set(pace.waiting.get() + 1);
    pace.drew.set(true);
    self
      .roles
      .surface
      .frame(&client.qh, self.roles.surface.id());
    let scale = self.shape.borrow_mut().buffer_scale.take();
    if let Some(scale) = scale {
      self.roles.surface.set_buffer_scale(scale);
    }
    self.draw_scale.set(scale);
    // A hide took the buffer, so a frame that drew nothing would leave the window unmapped.
    Drawable::Ready(size(), !pace.presented.get())
  }

  fn after_draw(&self, drawn: Drawn) {
    let pace = &self.pace;
    let scale = self.draw_scale.take();
    let mut shape = self.shape.borrow_mut();
    match (drawn, scale) {
      (Drawn::Shown, Some(scale)) => shape.applied_scale = scale,
      // The old buffer stays, so its scale must too.
      (_, Some(scale)) => {
        self.roles.surface.set_buffer_scale(shape.applied_scale);
        shape.buffer_scale = Some(scale);
      }
      _ => {}
    }
    drop(shape);
    match drawn {
      Drawn::Shown => pace.presented.set(true),
      // A commit without a buffer still gets the frame callback, once a buffer is on screen.
      _ if pace.presented.get() => self.roles.surface.commit(),
      _ => {
        pace.waiting.set(pace.waiting.get() - 1);
        pace.drew.set(false);
      }
    }
    self.drawing.set(false);
    if let Some(extent) = self.resize_waiting.take() {
      self.set_size(Some(extent), None);
    }
    if self.hide_waiting.take() {
      self.hide();
    }
    if let Some((serial, asked)) = self.configure_waiting.take() {
      self.configure(serial, asked);
    }
  }

  fn act(&self, action: Action) {
    let client = self.client.upgrade();
    let role = &self.roles.role;
    match action {
      Action::Title(title) => {
        role.set_title(title.clone());
        *self.title.borrow_mut() = title;
      }
      Action::Minimize => role.set_minimized(),
      Action::Zoom if self.shape.borrow().maximized => role.unset_maximized(),
      Action::Zoom => role.set_maximized(),
      Action::Fullscreen if self.shape.borrow().fullscreen => role.unset_fullscreen(),
      Action::Fullscreen => role.set_fullscreen(None),
      Action::Raise | Action::Restore | Action::Show => {
        self.hide_waiting.set(false);
        if !self.pace.shown.replace(true) {
          self.want_frames();
          let calls = self.calls;
          soon(move || events().changed(calls));
        }
        if let Some(client) = client
          && !matches!(action, Action::Show)
        {
          client.activate(&self.roles.surface);
        }
      }
      // The buffer of a frame that draws now would show the window again.
      Action::Hide if self.drawing.get() => self.hide_waiting.set(true),
      Action::Hide => {
        if self.pace.shown.get() {
          self.hide();
        }
      }
      Action::Limits(min, max) => {
        let (.., resizable) = self.limits.get();
        self.limits.set((min, max, resizable));
        self.limit();
      }
      Action::Resizable(on) => {
        let (min, max, _) = self.limits.get();
        self.limits.set((min, max, on));
        self.limit();
      }
      // A client can't place a Wayland window.
      Action::Place(frame) => self.act(Action::Resize(frame.size)),
      Action::IgnoreMouse(on) => {
        if let Some(client) = client {
          // An empty input region lets the pointer through. It applies with the next frame.
          let region = on.then(|| client.globals.compositor.create_region(&client.qh, ()));
          self.roles.surface.set_input_region(region.as_ref());
          region.iter().for_each(wl_region::WlRegion::destroy);
          let calls = self.calls;
          soon(move || events().appearance_changed(calls));
        }
      }
      // Wayland has no protocol for these.
      Action::Center
      | Action::Above(_)
      | Action::Sticky(_)
      | Action::Opacity(_)
      | Action::Focusable(_)
      | Action::Aspect(_) => {}
      // The size applies with a commit, so one during a draw would stretch the old frame.
      Action::Resize(extent) if self.drawing.get() => self.resize_waiting.set(Some(extent)),
      Action::Resize(extent) => self.set_size(Some(extent), None),
      Action::Move => {
        if let Some(client) = client
          && let live = client.live.borrow()
          && let Some((serial, _)) = &live.press
        {
          role._move(&live.seat, *serial);
        }
      }
      Action::Parent(parent, _) => {
        let parent = parent.zip(client).and_then(|(parent, client)| {
          let live = client.live.borrow();
          let mut windows = live.windows.values().filter_map(Weak::upgrade);
          windows.find(|window| window.roles.surface.id().as_ptr() as usize == parent)
        });
        role.set_parent(parent.as_ref().map(|parent| &parent.roles.role));
      }
      Action::Cursor(cursor) => {
        if self.cursor.replace(cursor) != cursor
          && let Some(client) = client
        {
          client.show_cursor();
        }
      }
      Action::CancelComposition => {
        if let Some(client) = client {
          client.cancel_composition();
        }
      }
      Action::TextInput(kind) => {
        if self.typing.replace(kind) != kind
          && let Some(client) = client
        {
          client.enable_ime();
        }
      }
    }
  }

  fn handle(&self) -> RawWindowHandle {
    handle(&self.roles.surface)
  }

  fn parent_handle(&self) -> Option<String> {
    let exported = self.exported.borrow();
    Some(format!("wayland:{}", exported.as_ref()?))
  }
}

impl Drop for Surface {
  fn drop(&mut self) {
    if let Some(client) = self.client.upgrade() {
      client.forget(&self.roles.surface.id());
    }
  }
}

impl Client {
  fn window_of(&self, id: &ObjectId) -> Option<Rc<Surface>> {
    self.live.borrow().window(Some(id))
  }

  fn on_surface(&self, surface: &WlSurface, message: wl_surface::Event, _: &()) {
    let Some(window) = self.window_of(&surface.id()) else {
      return;
    };
    // With fractional scales, the scale comes from its own object.
    let integer = window.roles.fraction.is_none();
    let entered = matches!(message, wl_surface::Event::Enter { .. });
    match message {
      wl_surface::Event::PreferredBufferScale { factor } if integer => {
        window.integer_scale(factor);
      }
      wl_surface::Event::Enter { output } | wl_surface::Event::Leave { output } => {
        let largest = {
          let mut shape = window.shape.borrow_mut();
          shape.outputs.retain(|kept| *kept != output.id());
          if entered {
            shape.outputs.push(output.id());
          }
          // Before version 6 the scale is the largest of the outputs the surface is on.
          if !integer || surface.version() >= 6 {
            return;
          }
          let live = self.live.borrow();
          let on = live
            .screens
            .values()
            .filter(|(kept, _)| shape.outputs.contains(&kept.id()));
          on.map(|(_, screen)| screen.scale).max().unwrap_or(1)
        };
        window.integer_scale(largest);
      }
      _ => {}
    }
  }

  fn on_callback(
    &self,
    _: &wl_callback::WlCallback,
    message: wl_callback::Event,
    surface: &ObjectId,
  ) {
    if let wl_callback::Event::Done { .. } = message
      && let Some(window) = self.window_of(surface)
    {
      let waiting = &window.pace.waiting;
      waiting.set(waiting.get().saturating_sub(1));
      window.kick();
    }
  }

  fn on_xdg(&self, _: &xdg_surface::XdgSurface, message: xdg_surface::Event, surface: &ObjectId) {
    if let xdg_surface::Event::Configure { serial } = message
      && let Some(window) = self.window_of(surface)
    {
      let asked = window.shape.borrow_mut().asked.take();
      window.configure(serial, asked);
    }
  }

  fn on_toplevel(
    &self,
    _: &xdg_toplevel::XdgToplevel,
    message: xdg_toplevel::Event,
    surface: &ObjectId,
  ) {
    let Some(window) = self.window_of(surface) else {
      return;
    };
    match message {
      xdg_toplevel::Event::Configure {
        width,
        height,
        states,
      } => {
        let given = width > 0 && height > 0;
        let extent = given.then(|| crate::size(px(width as f32), px(height as f32)));
        let mut asked = Asked {
          extent,
          ..Asked::default()
        };
        // The states come as an array of 32-bit words.
        for word in states.as_chunks::<4>().0 {
          match xdg_toplevel::State::try_from(u32::from_ne_bytes(*word)) {
            Ok(xdg_toplevel::State::Maximized) => asked.maximized = true,
            Ok(xdg_toplevel::State::Fullscreen) => asked.fullscreen = true,
            Ok(xdg_toplevel::State::Resizing) => asked.resizing = true,
            Ok(xdg_toplevel::State::Suspended) => asked.suspended = true,
            _ => {}
          }
        }
        window.shape.borrow_mut().asked = Some(asked);
      }
      xdg_toplevel::Event::Close => {
        let calls = window.calls;
        soon(move || {
          crate::native::window_event(calls.id, crate::native::WindowEvent::CloseRequested)
        });
      }
      _ => {}
    }
  }

  fn on_decoration(
    &self,
    _: &decoration::ZxdgToplevelDecorationV1,
    message: decoration::Event,
    surface: &ObjectId,
  ) {
    if let decoration::Event::Configure {
      mode: WEnum::Value(_),
    } = message
      && let Some(window) = self.window_of(surface)
    {
      let calls = window.calls;
      soon(move || events().appearance_changed(calls));
    }
  }

  fn on_exported(
    &self,
    _: &zxdg_exported_v2::ZxdgExportedV2,
    message: zxdg_exported_v2::Event,
    surface: &ObjectId,
  ) {
    if let zxdg_exported_v2::Event::Handle { handle } = message
      && let Some(window) = self.window_of(surface)
    {
      window.exported.replace(Some(handle));
    }
  }

  fn on_fraction(
    &self,
    _: &wp_fractional_scale_v1::WpFractionalScaleV1,
    message: wp_fractional_scale_v1::Event,
    surface: &ObjectId,
  ) {
    if let wp_fractional_scale_v1::Event::PreferredScale { scale } = message
      && let Some(window) = self.window_of(surface)
    {
      window.set_size(None, Some(scale as f32 / 120.));
    }
  }
}
