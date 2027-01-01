//! The terminal library, and one terminal for each session of a page.

use super::gpu::{Alloc, Output, alloc, drop_waker, wake, waker};
use anyhow::{Context, Result, anyhow, ensure};
use serde_json::{Value, json};
use std::{ffi::c_void, ptr::NonNull, sync::OnceLock};

use omapp_abi::terminal::{ABI, Host};
pub(crate) use omapp_abi::terminal::{Cell, Frame, Placement};

pub const LICENSE: &str = "Ghostty.LICENSE";

static HOST: Host = Host {
  waker,
  wake,
  drop_waker,
  decode_png,
  decode_image,
};

// Reads an image file of OSC 1337. The threads of a terminal call it too.
extern "C" fn decode_image(
  data: *const u8,
  length: usize,
  size: *mut u32,
  output: *mut c_void,
  alloc: Alloc,
) -> bool {
  use crate::render::raster::image;
  let bytes = unsafe { std::slice::from_raw_parts(data, length) };
  let of = |image: &renderer::RenderImage| [image.size().width as u32, image.size().height as u32];
  if output.is_null() {
    let natural = match bytes {
      [b'G', b'I', b'F', b'8', _, _, a, b, c, d, ..] => {
        let side = [[*a, *b], [*c, *d]].map(|side| u32::from(u16::from_le_bytes(side)));
        image::fits(side[0] as usize, side[1] as usize).then_some(side)
      }
      // The header of the other images does not say enough.
      _ => image::probe(bytes).or_else(|| Some(of(&image::decode_frames(bytes.into()).ok()?.0))),
    };
    let Some(natural) = natural else {
      return false;
    };
    unsafe { size.copy_from(natural.as_ptr(), 2) };
    return true;
  }
  let want = unsafe { [*size, *size.add(1)] };
  let Ok((mut picture, natural, _)) = image::decode_at(bytes.into(), want) else {
    return false;
  };
  // An animation keeps its size.
  if of(&picture) == natural
    && let Some(size) = image::smaller(natural, want)
  {
    picture = image::shrink(&picture, size);
  }
  let target = alloc(output, picture.bytes().len());
  if target.is_null() {
    return false;
  }
  let target = unsafe { std::slice::from_raw_parts_mut(target, picture.bytes().len()) };
  for (to, &[b, g, r, a]) in target
    .as_chunks_mut::<4>()
    .0
    .iter_mut()
    .zip(picture.bytes().as_chunks::<4>().0)
  {
    *to = [r, g, b, a];
  }
  unsafe { size.copy_from(of(&picture).as_ptr(), 2) };
  true
}

// Decodes a PNG image of the Kitty graphics protocol. The terminal keeps RGBA pixels, and its memory has
// a limit, so `alloc` can return null.
extern "C" fn decode_png(
  data: *const u8,
  length: usize,
  size: *mut u32,
  output: *mut c_void,
  alloc: Alloc,
) -> bool {
  let bytes = unsafe { std::slice::from_raw_parts(data, length) };
  let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
  decoder.set_transformations(png::Transformations::normalize_to_color8());
  let Ok(mut reader) = decoder.read_info() else {
    return false;
  };
  let (width, height) = reader.info().size();
  if !crate::render::raster::image::fits(width as usize, height as usize) {
    return false;
  }
  let channels = reader.output_color_type().0.samples();
  let length = width as usize * height as usize * 4;
  let Some(needed) = reader.output_buffer_size() else {
    return false;
  };
  let target = alloc(output, length);
  if target.is_null() {
    return false;
  }
  let target = unsafe { std::slice::from_raw_parts_mut(target, length) };
  // RGBA decodes in place. Other layouts expand to RGBA in one pass.
  if channels == 4 && needed == length {
    if reader.next_frame(target).is_err() {
      return false;
    }
  } else {
    let mut pixels = vec![0; needed];
    if reader.next_frame(&mut pixels).is_err() {
      return false;
    }
    let to = target.as_chunks_mut::<4>().0.iter_mut();
    match channels {
      4 => to
        .zip(pixels.as_chunks::<4>().0)
        .for_each(|(to, from)| *to = *from),
      3 => to
        .zip(pixels.as_chunks::<3>().0)
        .for_each(|(to, &[r, g, b])| *to = [r, g, b, 255]),
      2 => to
        .zip(pixels.as_chunks::<2>().0)
        .for_each(|(to, &[l, a])| *to = [l, l, l, a]),
      _ => to.zip(&pixels).for_each(|(to, &l)| *to = [l, l, l, 255]),
    }
  }
  unsafe { size.copy_from([width, height].as_ptr(), 2) };
  true
}

pub(crate) const BOLD: u16 = 1;
pub(crate) const ITALIC: u16 = 1 << 1;
pub(crate) const FAINT: u16 = 1 << 2;
pub(crate) const INVERSE: u16 = 1 << 4;
pub(crate) const INVISIBLE: u16 = 1 << 5;
pub(crate) const STRIKETHROUGH: u16 = 1 << 6;
pub(crate) const OVERLINE: u16 = 1 << 7;
pub(crate) const UNDERLINE: u16 = 7 << 8;
pub(crate) const SPACER: u16 = 1 << 12;
pub(crate) const SELECTED: u16 = 1 << 13;

type Raw = *mut c_void;

struct Library {
  new: unsafe extern "C" fn(*const Host, u16, u16) -> Raw,
  free: unsafe extern "C" fn(Raw),
  spawn: unsafe extern "C" fn(
    Raw,
    *const u8,
    usize,
    bool,
    *const u8,
    usize,
    *const u8,
    usize,
    *mut c_void,
    Alloc,
  ) -> i64,
  write: unsafe extern "C" fn(Raw, u32, *const u8, usize),
  key: unsafe extern "C" fn(Raw, u32, *const u8, usize, u32, *const u8, usize) -> bool,
  mouse: unsafe extern "C" fn(Raw, u32, u32, u32, f64, f64, bool) -> u32,
  wheel: unsafe extern "C" fn(Raw, i32, u32, f64, f64),
  control: unsafe extern "C" fn(Raw, u32, f64),
  resize: unsafe extern "C" fn(Raw, u16, u16, u32, u32),
  theme: unsafe extern "C" fn(Raw, *const u32, bool, u32, bool),
  poll: unsafe extern "C" fn(Raw, *mut c_void, Alloc) -> bool,
  woken: unsafe extern "C" fn(Raw) -> bool,
  version: unsafe extern "C" fn(Raw) -> u64,
  info: unsafe extern "C" fn(Raw, bool, *mut c_void, Alloc),
  text: unsafe extern "C" fn(Raw, bool, *mut c_void, Alloc) -> bool,
  rows: unsafe extern "C" fn(Raw, bool, *mut c_void, Alloc),
  select: unsafe extern "C" fn(Raw, *const u32),
  read: unsafe extern "C" fn(Raw, bool, f64, f64, bool, *mut c_void, Alloc) -> bool,
  serialize: unsafe extern "C" fn(Raw, usize, *mut c_void, Alloc) -> bool,
  link: unsafe extern "C" fn(Raw, u32, u32, *mut c_void, Alloc) -> bool,
  track: unsafe extern "C" fn(Raw, u32) -> u32,
  tracked: unsafe extern "C" fn(Raw, u32, bool) -> i64,
  mark: unsafe extern "C" fn(Raw, u32, *const u32, usize),
  list: unsafe extern "C" fn(Raw, u32, *const u32, usize),
  frame: unsafe extern "C" fn(Raw, *mut Frame) -> bool,
  image: unsafe extern "C" fn(Raw, u32, u64, *mut u32, *mut c_void, Alloc) -> bool,
  file: unsafe extern "C" fn(Raw, u32, u32, *const u8, usize),
}

pub fn library_name(platform: &str) -> &'static str {
  match platform {
    "macos" => "libGhostty.dylib",
    "windows" => "Ghostty.dll",
    _ => "libGhostty.so",
  }
}

fn load() -> Result<Library> {
  let library = crate::native::library::load(
    library_name(std::env::consts::OS),
    "terminal",
    b"omapp_terminal_abi\0",
    ABI,
    "",
  )
  .context("The terminal library needs libghostty-vt: run bash scripts/build-ghostty.sh")?;
  unsafe {
    Ok(Library {
      new: *library.get(b"omapp_terminal_new\0")?,
      free: *library.get(b"omapp_terminal_free\0")?,
      spawn: *library.get(b"omapp_terminal_spawn\0")?,
      write: *library.get(b"omapp_terminal_write\0")?,
      key: *library.get(b"omapp_terminal_key\0")?,
      mouse: *library.get(b"omapp_terminal_mouse\0")?,
      wheel: *library.get(b"omapp_terminal_wheel\0")?,
      control: *library.get(b"omapp_terminal_control\0")?,
      resize: *library.get(b"omapp_terminal_resize\0")?,
      theme: *library.get(b"omapp_terminal_theme\0")?,
      poll: *library.get(b"omapp_terminal_poll\0")?,
      woken: *library.get(b"omapp_terminal_woken\0")?,
      version: *library.get(b"omapp_terminal_version\0")?,
      info: *library.get(b"omapp_terminal_info\0")?,
      text: *library.get(b"omapp_terminal_text\0")?,
      rows: *library.get(b"omapp_terminal_rows\0")?,
      select: *library.get(b"omapp_terminal_select\0")?,
      read: *library.get(b"omapp_terminal_read\0")?,
      serialize: *library.get(b"omapp_terminal_serialize\0")?,
      link: *library.get(b"omapp_terminal_link\0")?,
      track: *library.get(b"omapp_terminal_track\0")?,
      tracked: *library.get(b"omapp_terminal_tracked\0")?,
      mark: *library.get(b"omapp_terminal_mark\0")?,
      list: *library.get(b"omapp_terminal_list\0")?,
      frame: *library.get(b"omapp_terminal_frame\0")?,
      image: *library.get(b"omapp_terminal_image\0")?,
      file: *library.get(b"omapp_terminal_file\0")?,
    })
  }
}

pub(crate) const FOCUS: u32 = 0;
pub(crate) const SCROLL_ROW: u32 = 8;
pub(crate) const KILL: u32 = 7;
const SCROLLBACK: u32 = 9;
const SCROLLBACK_LINES: u32 = 11;
const FOLLOW: u32 = 12;
const IMAGES: u32 = 13;
const FILES: u32 = 14;
const SCALE: u32 = 15;
const ATTRIBUTES: u32 = 0;
const SEPARATORS: u32 = 1;

/// The options that a page can change, and their first values.
const OPTIONS: [(&str, Value); 5] = [
  ("scrollbackLines", Value::Null),
  ("scrollOnInput", Value::Bool(true)),
  ("deviceAttributes", Value::Null),
  ("wordSeparators", Value::Null),
  ("inlineImages", Value::Bool(true)),
];

pub(crate) struct Terminal {
  raw: NonNull<c_void>,
  library: &'static Library,
  /// Columns and rows.
  size: [u16; 2],
  available: [u16; 2],
  pub(crate) limit: [u16; 2],
  /// The size that the app gave, which the box of the element doesn't change.
  pub(crate) held: Option<[u16; 2]>,
  /// The size of a cell in CSS pixels, and in the pixels that the program sees.
  cell: [f32; 2],
  cell_pixels: [u32; 2],
  /// The scale of the window, as of the last frame.
  scale: f32,
  /// The top left of the grid in the page, as of the last frame.
  origin: [f32; 2],
  focused: bool,
  /// The text that an input method composes.
  preedit: String,
  /// The cell where an input method composes, in place of the cursor.
  pub(crate) compose_at: Option<[u16; 2]>,
  /// Events from this side for the scripts.
  events: Vec<Value>,
  /// The contexts that have an object for the session: bit 0 is the page, and bit 1 is its preload script.
  worlds: u8,
  /// The context that answers for image files.
  reader: Option<usize>,
  title: Value,
  status: Value,
  wheel: f32,
  /// A call of the app can have made events since the last poll.
  touched: bool,
  /// The session had a program. Its events come in a later task, and the ones of other sessions with the call that
  /// causes them.
  spawned: bool,
  options: [Value; OPTIONS.len()],
  last_mark: u32,
  /// The last arguments of `theme`.
  theme: Option<([u32; 19], bool, u32, bool)>,
  /// Counts the changes of what `info` gives from this side: the size, the title and the status.
  changes: u64,
}

impl Drop for Terminal {
  fn drop(&mut self) {
    unsafe { (self.library.free)(self.raw.as_ptr()) };
  }
}

impl Terminal {
  pub fn new() -> Result<Self> {
    static LIBRARY: OnceLock<Result<Library, String>> = OnceLock::new();
    let library = LIBRARY
      .get_or_init(|| load().map_err(|error| format!("{error:#}")))
      .as_ref()
      .map_err(|error| anyhow!("{error}"))?;
    let raw = NonNull::new(unsafe { (library.new)(&HOST, 80, 24) })
      .context("Cannot create the terminal")?;
    Ok(Self {
      raw,
      library,
      size: [80, 24],
      available: [80, 24],
      limit: [u16::MAX; 2],
      held: None,
      cell: [8., 16.],
      cell_pixels: [8, 16],
      scale: 0.,
      origin: [0.; 2],
      focused: false,
      preedit: String::new(),
      compose_at: None,
      events: Vec::new(),
      worlds: 0,
      reader: None,
      title: json!(""),
      status: json!([]),
      wheel: 0.,
      touched: false,
      spawned: false,
      options: OPTIONS.map(|option| option.1),
      last_mark: 0,
      theme: None,
      changes: 0,
    })
  }

  /// Starts a program in a PTY. An empty `argv` is the login shell of the user, and with `shell` the first string
  /// of `argv` is a command line for that shell. An empty `env` is the environment of the app.
  pub fn spawn(&mut self, argv: &[String], shell: bool, env: &[String], cwd: &str) -> Result<u32> {
    let list = |items: &[String]| {
      let mut bytes = Vec::new();
      for item in items {
        bytes.extend_from_slice(item.as_bytes());
        bytes.push(0);
      }
      bytes
    };
    let (argv, env) = (list(argv), list(env));
    (self.touched, self.spawned) = (true, true);
    let mut output = Output::default();
    let pid = unsafe {
      (self.library.spawn)(
        self.raw.as_ptr(),
        argv.as_ptr(),
        argv.len(),
        shell,
        env.as_ptr(),
        env.len(),
        cwd.as_ptr(),
        cwd.len(),
        (&raw mut output).cast(),
        alloc,
      )
    };
    ensure!(
      pid >= 0,
      "Cannot start the program: {}",
      String::from_utf8_lossy(&output.finish())
    );
    Ok(pid as u32)
  }

  /// `kind` is 0 for typed input, 1 for a paste, 2 for output of the program, and 3 for old output.
  pub fn write(&mut self, kind: u32, bytes: &[u8]) {
    self.touched = true;
    unsafe { (self.library.write)(self.raw.as_ptr(), kind, bytes.as_ptr(), bytes.len()) };
  }

  pub fn control(&mut self, op: u32, value: f64) {
    self.touched = true;
    unsafe { (self.library.control)(self.raw.as_ptr(), op, value) };
  }

  /// Fits the grid to a frame: its top left in the page, its columns and rows, and the size of a cell in CSS
  /// pixels at a scale. Returns whether the grid has a new size.
  pub fn fit(&mut self, origin: [f32; 2], available: [u16; 2], cell: [f32; 2], scale: f32) -> bool {
    self.origin = origin;
    let size = self
      .held
      .unwrap_or_else(|| [0, 1].map(|i| available[i].min(self.limit[i])));
    let resize = size != self.size || cell != self.cell || scale != self.scale;
    if scale != self.scale {
      self.control(SCALE, f64::from(scale));
    }
    if !resize && available == self.available {
      return false;
    }
    self.available = available;
    self.size = size;
    self.cell = cell;
    self.scale = scale;
    // The program sees cells of whole pixels.
    self.cell_pixels = cell.map(|side| (side * scale).round().max(1.) as u32);
    let [width, height] = self.cell_pixels;
    self.touched = true;
    self.changes += 1;
    if resize {
      unsafe { (self.library.resize)(self.raw.as_ptr(), size[0], size[1], width, height) };
    }
    self.events.push(json!(["resize"]));
    true
  }

  /// The cells of a size that have room in a box, or `None` when not one has.
  pub(crate) fn cells(size: [f32; 2], cell: [f32; 2]) -> Option<([u16; 2], [f32; 2])> {
    // Layout rounds the box to device pixels, so a box of `80ch` can be a little narrower than 80 cells.
    (size[0] >= cell[0] && size[1] >= cell[1]).then(|| {
      let cells = [0, 1].map(|axis| (size[axis] / cell[axis] + 0.1).clamp(1., 2000.) as u16);
      (cells, cell)
    })
  }

  /// Fits the grid outside a frame, to the cells that have room and their size, or else as in the last frame.
  pub(crate) fn refit(&mut self, room: Option<([u16; 2], [f32; 2])>, ratio: f32) {
    let (available, cell) = room.unwrap_or((self.available, self.cell));
    let scale = if self.scale > 0. { self.scale } else { ratio };
    self.fit(self.origin, available, cell, scale);
  }

  pub(crate) fn size(&self) -> [u16; 2] {
    self.size
  }

  /// The cells that have room, and the size of a cell, as of the last frame.
  pub(crate) fn room(&self) -> ([u16; 2], [f32; 2]) {
    (self.available, self.cell)
  }

  /// There can be events for the scripts.
  pub(crate) fn pending(&self) -> bool {
    self.touched || !self.events.is_empty()
  }

  /// Reads an option, or sets it to `value`.
  pub(crate) fn option(&mut self, name: &str, value: Option<&Value>) -> Result<Value> {
    let index = OPTIONS
      .iter()
      .position(|option| option.0 == name)
      .with_context(|| format!("Unknown terminal option: {name}"))?;
    let Some(value) = value else {
      return Ok(self.options[index].clone());
    };
    let value = if value.is_null() {
      OPTIONS[index].1.clone()
    } else {
      value.clone()
    };
    match name {
      "scrollbackLines" => {
        let lines = match &value {
          Value::Null => -1.,
          value => value
            .as_f64()
            .filter(|lines| *lines >= 0.)
            .context("scrollbackLines must be a row count")?,
        };
        self.control(SCROLLBACK_LINES, lines);
      }
      "scrollOnInput" => self.control(FOLLOW, f64::from(u8::from(value == true))),
      "inlineImages" => self.control(IMAGES, f64::from(u8::from(value == true))),
      _ => {
        let (kind, list): (u32, Vec<u32>) = if name == "wordSeparators" {
          let text = value.as_str().unwrap_or("");
          // An empty cell always ends a word.
          let end = (!value.is_null()).then_some(0);
          (
            SEPARATORS,
            end.into_iter().chain(text.chars().map(u32::from)).collect(),
          )
        } else {
          let codes = value.as_array().into_iter().flatten().map(|code| {
            code
              .as_u64()
              .filter(|code| *code <= u16::MAX.into())
              .map(|code| code as u32)
          });
          (
            ATTRIBUTES,
            codes
              .collect::<Option<_>>()
              .context("deviceAttributes must be numbers")?,
          )
        };
        unsafe { (self.library.list)(self.raw.as_ptr(), kind, list.as_ptr(), list.len()) };
      }
    }
    self.options[index] = value;
    Ok(Value::Null)
  }

  /// Sets the context that answers for the image files that the program names, or none.
  pub(crate) fn read_files(&mut self, reader: Option<usize>) {
    self.reader = reader;
    self.control(FILES, f64::from(u8::from(reader.is_some())));
  }

  /// Answers for an image file: `kind` is 0 to refuse it, 1 to read it here, and 2 for its bytes.
  pub(crate) fn file(&mut self, id: u32, kind: u32, bytes: &[u8]) {
    self.touched = true;
    unsafe { (self.library.file)(self.raw.as_ptr(), id, kind, bytes.as_ptr(), bytes.len()) };
  }

  pub(crate) fn scrollback(&mut self, bytes: f64) {
    self.control(SCROLLBACK, bytes);
  }

  pub fn focus(&mut self, focused: bool) {
    if focused != self.focused {
      self.focused = focused;
      self.control(FOCUS, f64::from(u8::from(focused)));
    }
  }

  pub(crate) fn themed(&self) -> bool {
    self.theme.is_some()
  }

  pub fn preedit(&self) -> &str {
    &self.preedit
  }

  pub(crate) fn set_preedit(&mut self, text: &str) {
    text.clone_into(&mut self.preedit);
  }

  /// A context of `world` got an object for the session.
  pub(crate) fn open_in(&mut self, world: usize) {
    self.worlds |= 1 << world;
  }

  fn opened_in(&self, world: usize) -> bool {
    self.worlds >> world & 1 != 0
  }

  pub(crate) fn key(&mut self, action: u32, name: &str, mods: u32, text: &str) -> bool {
    self.touched = true;
    unsafe {
      (self.library.key)(
        self.raw.as_ptr(),
        action,
        name.as_ptr(),
        name.len(),
        mods,
        text.as_ptr(),
        text.len(),
      )
    }
  }

  pub(crate) fn mouse(
    &mut self,
    action: u32,
    button: u32,
    mods: u32,
    x: f64,
    y: f64,
    any: bool,
  ) -> u32 {
    let [x, y] = self.at(x, y);
    self.touched = true;
    unsafe { (self.library.mouse)(self.raw.as_ptr(), action, button, mods, x, y, any) }
  }

  /// A number that changes with each change of what `info` gives without the process.
  pub(crate) fn version(&self) -> u64 {
    self.changes + unsafe { (self.library.version)(self.raw.as_ptr()) }
  }

  /// The state for `info`: the library's fields, with the size, title and status.
  pub(crate) fn info(&mut self, process: bool) -> Result<Value> {
    let (_, json) = self.json(|library, raw, output| unsafe {
      (library.info)(raw, process, output, alloc);
      true
    });
    let mut info: Value = serde_json::from_slice(&json)?;
    info["cols"] = json!(self.size[0]);
    info["rows"] = json!(self.size[1]);
    info["available"] = json!(self.available);
    info["title"] = self.title.clone();
    info["status"] = self.status.clone();
    Ok(info)
  }

  /// The text of the screen and the scrollback, or of the selection.
  pub(crate) fn text(&mut self, selected: bool) -> Option<String> {
    let (found, text) =
      self.json(|library, raw, output| unsafe { (library.text)(raw, selected, output, alloc) });
    found.then(|| String::from_utf8_lossy(&text).into_owned())
  }

  /// The JSON of the rows with the scrollback: `cols`, `prompts`, and with `text` the `lines`.
  pub(crate) fn rows(&mut self, text: bool) -> String {
    let (_, json) = self.json(|library, raw, output| unsafe {
      (library.rows)(raw, text, output, alloc);
      true
    });
    String::from_utf8_lossy(&json).into_owned()
  }

  /// Selects from one cell to another, both included, as columns and rows from the top of the scrollback.
  pub(crate) fn select(&mut self, cells: [u32; 4]) {
    unsafe { (self.library.select)(self.raw.as_ptr(), cells.as_ptr()) };
  }

  /// The JSON of the rows `start..end`. `None` when the normal screen can't be read.
  pub(crate) fn read(
    &mut self,
    normal: bool,
    start: f64,
    end: f64,
    styles: bool,
  ) -> Option<String> {
    let (found, json) = self.json(|library, raw, output| unsafe {
      (library.read)(raw, normal, start, end, styles, output, alloc)
    });
    found.then(|| String::from_utf8_lossy(&json).into_owned())
  }

  /// VT text that restores the terminal.
  pub(crate) fn serialize(&mut self, scrollback: usize) -> Option<String> {
    let (done, text) = self
      .json(|library, raw, output| unsafe { (library.serialize)(raw, scrollback, output, alloc) });
    done.then(|| String::from_utf8_lossy(&text).into_owned())
  }

  /// The link of a cell: its URL, and the column and the row of its first and of its last cell.
  pub(crate) fn link(&mut self, x: u32, y: u32) -> Result<Value> {
    let (found, json) =
      self.json(|library, raw, output| unsafe { (library.link)(raw, x, y, output, alloc) });
    Ok(match found {
      true => serde_json::from_slice(&json)?,
      false => Value::Null,
    })
  }

  /// Follows a row. Returns 0 when it is not there.
  pub(crate) fn track(&mut self, row: u32) -> u32 {
    unsafe { (self.library.track)(self.raw.as_ptr(), row) }
  }

  pub(crate) fn tracked(&mut self, id: u32, end: bool) -> i64 {
    unsafe { (self.library.tracked)(self.raw.as_ptr(), id, end) }
  }

  /// Marks cells in place of the marks of `set`, or as a new set with 0. Returns the set.
  pub(crate) fn mark(&mut self, set: u32, marks: &[[u32; 7]]) -> u32 {
    let set = if set == 0 {
      self.last_mark += 1;
      self.last_mark
    } else {
      set
    };
    unsafe { (self.library.mark)(self.raw.as_ptr(), set, marks.as_ptr().cast(), marks.len()) };
    set
  }

  /// Events for the scripts, from this side and from the library. Returns whether the screen changed.
  fn poll(&mut self) -> (bool, Vec<Value>) {
    if !std::mem::take(&mut self.touched)
      && self.events.is_empty()
      && !unsafe { (self.library.woken)(self.raw.as_ptr()) }
    {
      return (false, Vec::new());
    }
    let (changed, json) =
      self.json(|library, raw, output| unsafe { (library.poll)(raw, output, alloc) });
    // Only this session loses its events when they are invalid.
    let polled: Vec<Value> = serde_json::from_slice(&json).unwrap_or_else(|error| {
      vec![json!([
        "error",
        format!("Invalid terminal events: {error}")
      ])]
    });
    let mut events = std::mem::take(&mut self.events);
    for mut event in polled {
      match event[0].as_str() {
        Some("title") => (self.title, self.changes) = (event[1].take(), self.changes + 1),
        Some("status") => (self.status, self.changes) = (event[1].take(), self.changes + 1),
        _ => {}
      }
      events.push(event);
    }
    (changed, events)
  }

  /// Sets the default colors: foreground, background, cursor and the 16 palette colors.
  /// `cursor` is 1 for a bar, 2 for a block and 3 for an underline, and 4 more when it blinks.
  pub fn theme(
    &mut self,
    colors: &[u32; 19],
    dark: bool,
    cursor: u32,
    bold_bright: bool,
    redraw: bool,
  ) {
    let theme = Some((*colors, dark, cursor, bold_bright));
    // Measuring can reuse the theme. A new font or contrast needs all rows even with the same colors.
    if !redraw && self.theme == theme {
      return;
    }
    self.theme = theme;
    self.touched = true;
    unsafe {
      (self.library.theme)(
        self.raw.as_ptr(),
        colors.as_ptr(),
        dark,
        cursor,
        bold_bright,
      )
    };
  }

  pub fn frame(&mut self, frame: &mut Frame) -> bool {
    unsafe { (self.library.frame)(self.raw.as_ptr(), frame) }
  }

  /// The pixels of an image of the last frame.
  pub fn image(&self, placement: &Placement) -> Option<renderer::RenderImage> {
    let (mut size, mut output) = ([0; 2], Output::default());
    unsafe {
      (self.library.image)(
        self.raw.as_ptr(),
        placement.id,
        placement.image,
        size.as_mut_ptr(),
        (&raw mut output).cast(),
        alloc,
      )
    }
    .then(|| renderer::RenderImage::new(size[0], size[1], output.finish()))
  }

  // A position of the page in the cell pixels that the program sees.
  fn at(&self, x: f64, y: f64) -> [f64; 2] {
    [0, 1].map(|axis| {
      ([x, y][axis] - self.origin[axis] as f64) / self.cell[axis] as f64
        * self.cell_pixels[axis] as f64
    })
  }

  /// Scrolls by a distance in CSS pixels, down when it is positive.
  pub fn wheel(&mut self, delta: f32, mods: u32, x: f32, y: f32) {
    self.wheel_rows(delta / self.cell[1], mods, x, y);
  }

  pub(crate) fn wheel_rows(&mut self, rows: f32, mods: u32, x: f32, y: f32) {
    self.wheel += rows;
    let rows = self.wheel.trunc();
    if rows == 0. {
      return;
    }
    self.wheel -= rows;
    let [x, y] = self.at(x as f64, y as f64);
    self.touched = true;
    unsafe { (self.library.wheel)(self.raw.as_ptr(), rows as i32, mods, x, y) };
  }

  fn json(&mut self, read: impl FnOnce(&Library, Raw, *mut c_void) -> bool) -> (bool, Vec<u8>) {
    let mut output = Output::default();
    let result = read(self.library, self.raw.as_ptr(), (&raw mut output).cast());
    (result, output.finish())
  }
}

/// The sessions of a page by ID, and the session that each `<terminal>` element shows.
#[derive(Default)]
pub(crate) struct Terminals {
  sessions: rustc_hash::FxHashMap<u32, Terminal>,
  /// The session of an element. A session stays until `close()`, also when its element leaves the document.
  views: rustc_hash::FxHashMap<usize, u32>,
  /// The bar of an element: its scroll position, and the offset that the last frame gave it.
  pub bars: rustc_hash::FxHashMap<usize, (renderer::ScrollRef, renderer::Pixels)>,
  /// The events for the page, and for its preload script.
  events: [Vec<Value>; 2],
}

impl Terminals {
  /// The session that an element shows.
  pub fn session(&self, node: usize) -> Option<u32> {
    self.views.get(&node).copied()
  }

  /// The terminal that an element shows.
  pub fn shown(&mut self, node: usize) -> Option<&mut Terminal> {
    self.sessions.get_mut(self.views.get(&node)?)
  }

  /// The element that shows a session.
  pub(crate) fn node(&self, session: u32) -> Option<usize> {
    self
      .views
      .iter()
      .find(|view| *view.1 == session)
      .map(|view| *view.0)
  }

  /// The session that an element shows, with its terminal and the bar of the element. Without a session, the
  /// bar has no range.
  pub fn drawn(
    &mut self,
    node: usize,
  ) -> Option<(
    u32,
    &mut Terminal,
    &mut (renderer::ScrollRef, renderer::Pixels),
  )> {
    let bar = self.bars.get_mut(&node)?;
    let session = self.views.get(&node).copied();
    let terminal = session.and_then(|session| self.sessions.get_mut(&session));
    if terminal.is_none() {
      bar.0.set_range(Default::default(), Default::default());
      bar.0.set_offset(Default::default());
      bar.1 = Default::default();
    }
    Some((session?, terminal?, bar))
  }

  pub(crate) fn get(&mut self, session: u32) -> Option<&mut Terminal> {
    self.sessions.get_mut(&session)
  }

  pub fn contains(&self, session: u32) -> bool {
    self.sessions.contains_key(&session)
  }

  pub(crate) fn create(&mut self, mut terminal: Terminal) -> u32 {
    // Only a preload script creates sessions.
    terminal.open_in(1);
    // IDs are unique in the process, so a reloaded page never takes the drawing of an old session.
    static LAST: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let session = LAST.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    self.sessions.insert(session, terminal);
    session
  }

  // Shows a session in an element, or nothing. A session shows in one element.
  pub(crate) fn attach(&mut self, node: usize, session: Option<u32>) -> Result<()> {
    self.views.remove(&node);
    if let Some(session) = session {
      ensure!(
        self.sessions.contains_key(&session),
        "The terminal session is closed"
      );
      self.views.retain(|_, view| *view != session);
      self.views.insert(node, session);
    }
    Ok(())
  }

  /// The events of all sessions for one world. Only sessions that can have events are read.
  pub(crate) fn poll(&mut self, world: usize) -> (bool, Vec<Value>) {
    let mut dirty = false;
    for (session, terminal) in &mut self.sessions {
      dirty |= Self::collect(*session, terminal, &mut self.events);
    }
    (dirty, std::mem::take(&mut self.events[world]))
  }

  /// The events of a session without a program for the world that called it. The other world gets them in its next
  /// task.
  pub(crate) fn caused(&mut self, session: u32, world: usize) -> Vec<Value> {
    let Some(terminal) = self.sessions.get_mut(&session).filter(|it| !it.spawned) else {
      return Vec::new();
    };
    Self::collect(session, terminal, &mut self.events);
    if !self.events[1 - world].is_empty() {
      crate::engine::Waker::current().wake();
    }
    self.events[world]
      .extract_if(.., |event| event[0] == session)
      .collect()
  }

  fn collect(session: u32, terminal: &mut Terminal, worlds: &mut [Vec<Value>; 2]) -> bool {
    let (changed, events) = terminal.poll();
    for mut event in events {
      if let Some(event) = event.as_array_mut() {
        event.insert(0, json!(session));
      }
      for (world, events) in worlds.iter_mut().enumerate() {
        let asked = event[1] == "file" && terminal.reader != Some(world);
        if terminal.opened_in(world) && !asked {
          events.push(event.clone());
        }
      }
    }
    changed
  }

  /// Forgets an element that is gone. Its session stays.
  pub fn release(&mut self, node: usize) {
    self.bars.remove(&node);
    self.views.remove(&node);
  }

  pub(crate) fn close(&mut self, session: u32) {
    let Some(terminal) = self.sessions.remove(&session) else {
      return;
    };
    self.views.retain(|_, view| *view != session);
    for (world, events) in self.events.iter_mut().enumerate() {
      if terminal.opened_in(world) {
        events.push(json!([session, "close"]));
      }
    }
  }
}
