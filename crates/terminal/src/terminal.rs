use std::{
  cell::RefCell,
  collections::VecDeque,
  ffi::c_void,
  fmt::Write as _,
  io::Write,
  sync::{
    Arc, Condvar, Mutex, MutexGuard, OnceLock,
    atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering},
    mpsc,
  },
  time::{Duration, Instant},
};

#[path = "images.rs"]
mod images;
#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(unix, path = "unix.rs")]
mod pty;

use images::{Base64, Sixel, Start};
pub use omapp_abi::{
  Alloc,
  terminal::{ABI, Cell, Frame, Host, Placement},
};

#[repr(C)]
#[derive(Clone, Copy)]
struct Str {
  ptr: *const u8,
  len: usize,
}

impl Str {
  fn text(&self) -> String {
    if self.len == 0 {
      return String::new();
    }
    String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(self.ptr, self.len) }).into_owned()
  }
}

#[repr(C)]
struct VtHost {
  user: *mut c_void,
  reply: extern "C" fn(*mut c_void, *const u8, usize),
  event: extern "C" fn(*mut c_void, u32, *const u8, usize),
  status: extern "C" fn(*mut c_void, u32, u32, i32, *const Str),
}

#[repr(C)]
struct Info {
  cols: u16,
  rows: u16,
  cursor_x: u16,
  cursor_y: u16,
  cursor_visible: u8,
  alternate: u8,
  mouse: u8,
  bottom: u8,
  cursor_style: u8,
  total: u64,
  offset: u64,
  title: Str,
  pwd: Str,
  selection: [u32; 4],
  selected: bool,
  modes: u32,
  kitty: u32,
}

enum Vt {}

unsafe extern "C" {
  fn vt_new(cols: u16, rows: u16, host: *const VtHost) -> *mut Vt;
  fn vt_free(vt: *mut Vt);
  fn vt_write(vt: *mut Vt, data: *const u8, len: usize);
  fn vt_resize(vt: *mut Vt, cols: u16, rows: u16, cell_w: u32, cell_h: u32);
  fn vt_theme(vt: *mut Vt, colors: *const u32, dark: bool, cursor: u32, bold_bright: bool);
  fn vt_key(
    vt: *mut Vt,
    action: u32,
    name: *const u8,
    name_len: usize,
    mods: u32,
    text: *const u8,
    text_len: usize,
    out: *mut u8,
    cap: usize,
  ) -> usize;
  fn vt_paste(vt: *mut Vt, data: *mut u8, len: usize);
  fn vt_focus(vt: *mut Vt, focused: bool);
  fn vt_scroll(vt: *mut Vt, kind: u32, rows: i32);
  fn vt_mouse(
    vt: *mut Vt,
    kind: u32,
    button: u32,
    mods: u32,
    x: f64,
    y: f64,
    held: bool,
    time: u64,
  ) -> u32;
  fn vt_wheel(vt: *mut Vt, rows: i32, mods: u32, x: f64, y: f64);
  fn vt_select(vt: *mut Vt, all: bool);
  fn vt_select_cells(vt: *mut Vt, from: *const u32, to: *const u32);
  fn vt_row(
    vt: *mut Vt,
    y: u32,
    points: *mut u32,
    cols: *mut u16,
    cap: usize,
    len: *mut usize,
  ) -> i32;
  fn vt_scrollback(vt: *mut Vt, bytes: usize, lines: usize);
  fn vt_lines(vt: *mut Vt, normal: bool) -> i64;
  fn vt_line(
    vt: *mut Vt,
    y: u32,
    points: *mut u32,
    cols: *mut u16,
    cap: usize,
    len: *mut usize,
    width: *mut u16,
    styles: *mut Cell,
  ) -> i32;
  fn vt_serialize(
    vt: *mut Vt,
    scrollback: usize,
    user: *mut c_void,
    write: extern "C" fn(*mut c_void, *const u8, usize),
  ) -> bool;
  fn vt_link(vt: *mut Vt, x: u32, y: u32, len: *mut usize, range: *mut u32) -> *mut u8;
  fn vt_track(vt: *mut Vt, y: u32) -> *mut c_void;
  fn vt_tracked(row: *mut c_void) -> i64;
  fn vt_untrack(row: *mut c_void);
  fn vt_mark(vt: *mut Vt, set: u32, marks: *const u32, count: usize);
  fn vt_unmark(vt: *mut Vt, set: u32);
  fn vt_attributes(vt: *mut Vt, codes: *const u16, len: usize);
  fn vt_separators(vt: *mut Vt, points: *const u32, len: usize);
  fn vt_reset(vt: *mut Vt);
  fn vt_text(vt: *mut Vt, selected: bool, text: *mut *mut u8, len: *mut usize) -> bool;
  fn vt_text_free(text: *mut u8, len: usize);
  fn vt_info(vt: *mut Vt, info: *mut Info);
  fn vt_frame_begin(vt: *mut Vt, now: u64);
  fn vt_frame_end(vt: *mut Vt, frame: *mut Frame) -> bool;
  fn vt_image(
    vt: *mut Vt,
    id: u32,
    generation: u64,
    size: *mut u32,
    out: *mut c_void,
    alloc: Alloc,
  ) -> bool;
  fn vt_own(vt: *mut Vt, id: u32, width: f32, height: f32, waiting: bool) -> u64;
  fn vt_fill(vt: *mut Vt, id: u32, generation: u64, pixels: *const u8, len: usize);
  fn vt_images(vt: *mut Vt, limit: u64);
  fn vt_media(vt: *mut Vt, on: bool, directory: *const u8, len: usize);
  fn free(memory: *mut c_void);
  fn vt_png(decode: extern "C" fn(*const u8, usize, *mut u32, *mut c_void, Alloc) -> bool);
}

struct Waker(*mut c_void, Host);

unsafe impl Send for Waker {}
unsafe impl Sync for Waker {}

impl Drop for Waker {
  fn drop(&mut self) {
    (self.1.drop_waker)(self.0);
  }
}

const WORKING: u32 = 1;
const DONE: u32 = 2;
const BLOCKED: u32 = 3;
const ERROR: u32 = 4;
const CLEAR: u32 = 5;
const STATES: [&str; 5] = ["idle", "working", "done", "blocked", "error"];
const KINDS: [&str; 4] = ["", "permission", "question", "auth"];
// The protocol allows 256 records at most.
const RECORDS: usize = 256;

struct Record {
  id: String,
  state: u32,
  kind: u32,
  progress: i32,
  app: String,
  title: String,
  message: String,
}

// What the terminal asks for while it reads output. The callbacks of the C side fill it.
#[derive(Default)]
struct Effects {
  replies: Vec<Vec<u8>>,
  events: Vec<(u32, String)>,
  reports: Vec<Record>,
}

extern "C" fn on_reply(user: *mut c_void, data: *const u8, len: usize) {
  let effects = unsafe { &mut *user.cast::<Effects>() };
  effects
    .replies
    .push(unsafe { std::slice::from_raw_parts(data, len) }.to_vec());
}

extern "C" fn on_text(user: *mut c_void, data: *const u8, len: usize) {
  unsafe { &mut *user.cast::<Vec<u8>>() }.extend_from_slice(unsafe { bytes(data, len) });
}

extern "C" fn on_event(user: *mut c_void, kind: u32, text: *const u8, len: usize) {
  let effects = unsafe { &mut *user.cast::<Effects>() };
  effects.events.push((kind, Str { ptr: text, len }.text()));
}

extern "C" fn on_status(
  user: *mut c_void,
  state: u32,
  kind: u32,
  progress: i32,
  strings: *const Str,
) {
  let effects = unsafe { &mut *user.cast::<Effects>() };
  let strings = unsafe { std::slice::from_raw_parts(strings, 4) };
  effects.reports.push(Record {
    id: strings[0].text(),
    state,
    kind,
    progress,
    app: strings[1].text(),
    title: strings[2].text(),
    message: strings[3].text(),
  });
}

// What the output is in the middle of, when it is not for libghostty-vt.
enum Scan {
  Text,
  // An ESC ended a string. The backslash after it belongs to the string.
  Ended,
  Sixel(Box<Sixel>),
  // The arguments of an inline image, and whether its data comes in parts.
  Arguments(Vec<u8>, bool),
  // The data of an inline image. The last field is false for a part, which does not end the image.
  Data(bool),
  FileEnd,
  // Kitty graphics from a file: the control data, and the path as Base64.
  Path(Vec<u8>, Vec<u8>),
}

// An image that a program sends as a file.
struct Inline {
  arguments: String,
  data: Base64,
}

// Kitty graphics from a file, for which the app must answer. No output is read until then.
struct Asked {
  id: u32,
  // The answer came, and its file decodes.
  answered: bool,
  // It is in old output, which gets no replies.
  replay: bool,
  control: Vec<u8>,
  path: Vec<u8>,
}

// Work for the thread that decodes large images.
enum Job {
  // The image of this library that gets the pixels, its generation and size, and the file.
  Inline(u32, u64, [u32; 2], Vec<u8>),
  // Kitty graphics with the PNG file that the app gave.
  Png(Asked, Vec<u8>),
}

struct Pixels {
  size: [u32; 2],
  // Empty for a transparent image.
  bytes: Vec<u8>,
}

thread_local! {
  // The pixels for the next PNG image that libghostty-vt decodes on this thread. So an image goes into its storage
  // as Kitty graphics, but without a way through PNG or Base64.
  static PIXELS: RefCell<Option<Pixels>> = const { RefCell::new(None) };
}
static HOST: OnceLock<Host> = OnceLock::new();

extern "C" fn decode_png(
  data: *const u8,
  length: usize,
  size: *mut u32,
  output: *mut c_void,
  alloc: Alloc,
) -> bool {
  let Some(pixels) = PIXELS.take() else {
    return HOST
      .get()
      .is_some_and(|host| (host.decode_png)(data, length, size, output, alloc));
  };
  let length = pixels.size[0] as usize * pixels.size[1] as usize * 4;
  let target = alloc(output, length);
  if target.is_null() {
    return false;
  }
  unsafe {
    size.copy_from(pixels.size.as_ptr(), 2);
    if pixels.bytes.len() == length {
      target.copy_from(pixels.bytes.as_ptr(), length);
    } else {
      target.write_bytes(0, length);
    }
  }
  true
}

// Images of more pixels decode on their own thread.
const SMALL: usize = 512 * 512;
// The most output that waits for the answer of the app.
const QUEUE: usize = 16 << 20;

// After this many bytes, keep only the last bell, title, directory and copy.
const EVENTS: usize = 256 << 10;

struct State {
  vt: *mut Vt,
  host: Host,
  images: bool,
  // The app answers for Kitty graphics from files.
  files: bool,
  scan: Scan,
  // The start of a sequence, until more output says what it is.
  begun: Vec<u8>,
  inline: Option<Inline>,
  // DECSDM: a Sixel image goes to the top left and does not scroll.
  sixel_display: bool,
  // Pixels of the program in a CSS pixel.
  scale: f32,
  last_image: u32,
  asked: Option<Asked>,
  last_asked: u32,
  // Output after a question, and whether it is old output.
  queue: VecDeque<(Vec<u8>, bool)>,
  jobs: VecDeque<Job>,
  decoding: bool,
  // Boxed, because the C side keeps its address.
  effects: Box<Effects>,
  // With the count of bytes that wait for the program.
  input: Option<(mpsc::Sender<Vec<u8>>, Arc<AtomicUsize>)>,
  pty: Option<pty::Pty>,
  // Of the program, until it is reaped.
  pid: Option<u32>,
  // Counts the programs, so the threads of an old program stop.
  program: u64,
  // The newest record is last.
  records: Vec<Record>,
  reported: bool,
  // JSON events for the page, each with a comma after it.
  events: String,
  // The last bell, title, directory and copy that came when `events` was full.
  late: [String; 4],
  // The program holds the screen for a synchronized update.
  held: Option<Instant>,
  // The screen changed since the last poll.
  changed: bool,
  // Counts the changes of the text of the rows, so `find` searches again only after one.
  revision: u64,
  // The rows where a prompt starts, as a JSON list, and the revision that they are of.
  prompts: (u64, String),
  size: [u32; 4],
  // Typed input and pastes scroll to the bottom.
  follow: bool,
  // The most bytes of the scrollback when the app set them, and the most rows.
  limits: [Option<usize>; 2],
  // The rows that the app follows, by ID.
  tracked: Vec<(u32, *mut c_void)>,
  last_tracked: u32,
  // The first row of the viewport, the alternate screen and the selection, as the app knows them, and which of them
  // have an event to come.
  seen: (u64, bool, Option<[u32; 4]>),
  moved: [bool; 3],
}

unsafe impl Send for State {}

impl Drop for State {
  fn drop(&mut self) {
    for (_, row) in &self.tracked {
      unsafe { vt_untrack(*row) };
    }
    unsafe { vt_free(self.vt) };
  }
}

fn quote(out: &mut String, text: &str) {
  out.push('"');
  for c in text.chars() {
    match c {
      '"' => out.push_str("\\\""),
      '\\' => out.push_str("\\\\"),
      c if (c as u32) < 0x20 => {
        let _ = write!(out, "\\u{:04x}", c as u32);
      }
      c => out.push(c),
    }
  }
  out.push('"');
}

// Shells report the directory as a `file://host/path` URL (OSC 7) or as a path.
fn path_of(pwd: &str) -> String {
  let Some(rest) = pwd.strip_prefix("file://") else {
    return pwd.to_owned();
  };
  let path = &rest.as_bytes()[rest.find('/').unwrap_or(rest.len())..];
  let mut bytes = Vec::with_capacity(path.len());
  let mut index = 0;
  while index < path.len() {
    let hex = |at: usize| path.get(at).and_then(|digit| (*digit as char).to_digit(16));
    if path[index] == b'%'
      && let (Some(high), Some(low)) = (hex(index + 1), hex(index + 2))
    {
      bytes.push((high * 16 + low) as u8);
      index += 3;
    } else {
      bytes.push(path[index]);
      index += 1;
    }
  }
  let path = String::from_utf8_lossy(&bytes).into_owned();
  match path.as_bytes() {
    // A path with a drive, like `/C:/folder`.
    [b'/', _, b':', ..] if cfg!(windows) => path[1..].replace('/', "\\"),
    _ => path,
  }
}

// Where an image goes, and the cursor after it.
#[derive(Clone, Copy)]
enum Place {
  // The cursor goes to the last row of the image, in the same column.
  Below,
  // The cursor goes after the last row of the image.
  Right,
  // The cursor stays.
  Still,
  // The image goes to the top left, and the cursor stays.
  Home,
}

unsafe extern "C" {
  fn memchr(data: *const c_void, byte: i32, len: usize) -> *const c_void;
}

extern "C" fn no_memory(_: *mut c_void, _: usize) -> *mut u8 {
  std::ptr::null_mut()
}

extern "C" fn memory(output: *mut c_void, length: usize) -> *mut u8 {
  let output = unsafe { &mut *output.cast::<Vec<u8>>() };
  *output = vec![0; length];
  output.as_mut_ptr()
}

// Decodes an image file to RGBA pixels of about a size, and cuts or pads them to it.
fn decode(host: &Host, bytes: &[u8], [width, height]: [u32; 2]) -> Option<Vec<u8>> {
  let (mut size, mut pixels) = ([width, height], Vec::<u8>::new());
  let done = (host.decode_image)(
    bytes.as_ptr(),
    bytes.len(),
    size.as_mut_ptr(),
    (&raw mut pixels).cast(),
    memory,
  );
  if !done || size.contains(&0) {
    return None;
  }
  if size != [width, height] {
    let stride = size[0] as usize * 4;
    let mut fitted = vec![0; width as usize * height as usize * 4];
    for (to, from) in fitted
      .chunks_exact_mut(width as usize * 4)
      .zip(pixels.chunks_exact(stride))
    {
      let shared = to.len().min(stride);
      to[..shared].copy_from_slice(&from[..shared]);
    }
    pixels = fitted;
  }
  Some(pixels)
}

// The Kitty graphics are a PNG file that is not compressed again.
fn png(control: &[u8]) -> bool {
  let mut pairs = control.split(|byte| *byte == b',');
  pairs.clone().any(|pair| pair == b"f=100") && !pairs.any(|pair| pair.starts_with(b"o="))
}

// Kitty graphics from a file as ones that have their data in the sequence.
fn direct(control: &[u8], data: &[u8]) -> Vec<u8> {
  let mut sequence = b"\x1b_G".to_vec();
  for pair in control.split(|byte| *byte == b',') {
    if !matches!(pair, [b't' | b'S' | b'O' | b'm', b'=', ..]) {
      sequence.extend_from_slice(pair);
      sequence.push(b',');
    }
  }
  sequence.extend_from_slice(b"t=d;");
  sequence.extend_from_slice(data);
  sequence.extend_from_slice(b"\x1b\\");
  sequence
}

impl State {
  fn send(&mut self, bytes: Vec<u8>, reply: bool) {
    if bytes.is_empty() {
      return;
    }
    // A program that does not read its input must not make the queue grow without end.
    match &self.input {
      Some((_, queued)) if queued.load(Ordering::Acquire) + bytes.len() > QUEUE => {
        if self.events.len() < EVENTS {
          let _ = write!(
            self.events,
            "[\"error\",\"The program does not read its input, so {} bytes were not sent\"],",
            bytes.len()
          );
        }
      }
      Some((input, queued)) => {
        let length = bytes.len();
        queued.fetch_add(length, Ordering::AcqRel);
        if input.send(bytes).is_err() {
          queued.fetch_sub(length, Ordering::AcqRel);
        }
      }
      // Without a program, the page gets the input.
      None => {
        self.events.push_str("[\"data\",");
        quote(&mut self.events, &String::from_utf8_lossy(&bytes));
        if reply {
          self.events.push_str(",true");
        }
        self.events.push_str("],");
      }
    }
  }

  // Removes the records in these states.
  fn forget(&mut self, states: [u32; 2]) {
    let count = self.records.len();
    self
      .records
      .retain(|record| !states.contains(&record.state));
    self.reported |= count != self.records.len();
  }

  // Applies what the terminal asked for in the last call.
  fn settle(&mut self, reply: bool, mods: u32) {
    let effects = std::mem::take(&mut *self.effects);
    // A page gets each answer as an event, so it can change one. Input stays together.
    if reply && self.input.is_none() {
      for bytes in effects.replies {
        self.send(bytes, true);
      }
    } else {
      self.send(effects.replies.concat(), reply);
    }
    for (kind, mut text) in effects.events {
      // A full reset removes the title and the directory without their events.
      let kinds: &[(usize, &str)] = match kind {
        0 => &[(0, "bell")],
        1 => &[(1, "title")],
        2 => &[(2, "cwd")],
        3 => &[(1, "title"), (2, "cwd")],
        7 => &[(3, "copy")],
        _ => &[],
      };
      if kind == 2 {
        text = path_of(&text);
      }
      for (slot, name) in kinds {
        let out = if self.events.len() < EVENTS {
          &mut self.events
        } else {
          self.late[*slot].clear();
          &mut self.late[*slot]
        };
        let _ = write!(out, "[\"{name}\"");
        if *slot > 0 {
          out.push(',');
          quote(out, &text);
        }
        out.push_str("],");
      }
      match kind {
        3 => self.sixel_display = false,
        4 => self.forget([WORKING, BLOCKED]),
        5 => self.held = Some(Instant::now()),
        6 => self.held = None,
        8 => {
          self.events.push_str("[\"link\",");
          quote(&mut self.events, &text);
          let _ = write!(self.events, ",{mods}],");
        }
        _ => {}
      }
    }
    for report in effects.reports {
      let id = &report.id;
      if report.state == CLEAR {
        let count = self.records.len();
        self.records.retain(|record| {
          !id.is_empty()
            && record.id != *id
            && !(record.id.starts_with(id.as_str()) && record.id.as_bytes()[id.len()] == b'/')
        });
        self.reported |= count != self.records.len();
        continue;
      }
      self.reported = true;
      self.records.retain(|record| record.id != *id);
      if self.records.len() == RECORDS {
        self.records.remove(0);
      }
      self.records.push(report);
    }
  }

  fn write(&mut self, bytes: &[u8], replay: bool) {
    if self.asked.is_some() {
      self.queue.push_back((bytes.to_vec(), replay));
      if self.queue.iter().map(|part| part.0.len()).sum::<usize>() > QUEUE {
        self.answer(None);
      }
      return;
    }
    self.output(bytes, replay);
    self.changed = true;
    self.revision += 1;
    if replay {
      // Old output asks for nothing. The title and the directory have one event each, for their last value.
      self.effects.replies.clear();
      let events = &mut self.effects.events;
      let last = [1, 2].map(|kind| {
        events
          .iter()
          .rposition(|event| event.0 == kind || event.0 == 3)
      });
      let mut index = 0;
      events.retain(|event| {
        index += 1;
        matches!(event.0, 4..=6) || last.contains(&Some(index - 1))
      });
    }
    self.settle(true, 0);
    self.notice(false);
  }

  fn show(&mut self, bytes: &[u8]) {
    unsafe { vt_write(self.vt, bytes.as_ptr(), bytes.len()) };
  }

  // Gives output to libghostty-vt, and takes the images out of it that the library does not know.
  fn output(&mut self, bytes: &[u8], replay: bool) {
    let joined;
    let mut data = bytes;
    if !self.begun.is_empty() {
      self.begun.extend_from_slice(bytes);
      joined = std::mem::take(&mut self.begun);
      data = &joined;
    }
    while !data.is_empty() {
      if matches!(self.scan, Scan::Ended) {
        self.scan = Scan::Text;
        if data[0] == b'\\' {
          data = &data[1..];
        } else {
          self.begun.push(0x1b);
          self.begun.extend_from_slice(data);
          let rest = std::mem::take(&mut self.begun);
          self.output(&rest, replay);
          return;
        }
      } else if matches!(self.scan, Scan::Text) {
        data = self.text(data);
      } else {
        data = self.string(data, replay);
        if self.asked.is_some() {
          if !data.is_empty() {
            self.queue.push_front((data.to_vec(), replay));
          }
          return;
        }
      }
    }
  }

  // Shows output up to an image. Returns the output after the start of the image.
  fn text<'a>(&mut self, data: &'a [u8]) -> &'a [u8] {
    if !self.images {
      self.show(data);
      return &[];
    }
    let mut from = 0;
    loop {
      // Each ESC starts a sequence, also in the middle of another one.
      let rest = &data[from..];
      let found = unsafe { memchr(rest.as_ptr().cast(), 0x1b, rest.len()) };
      if found.is_null() {
        self.show(data);
        return &[];
      }
      let at = found as usize - data.as_ptr() as usize;
      // Most sequences are colors and moves.
      if data.len() > at + 2 && data[at + 1] == b'[' && data[at + 2] != b'?' {
        from = at + 2;
        continue;
      }
      let (before, rest) = data.split_at(at);
      let length;
      (self.scan, length) = match images::start(rest, self.files) {
        Start::Other => {
          from = at + 1;
          continue;
        }
        Start::More => {
          self.show(before);
          self.begun.extend_from_slice(rest);
          return &[];
        }
        Start::Private(numbers, kind) => {
          let end = at + numbers.end + 1;
          let numbers = std::str::from_utf8(&rest[numbers]).unwrap_or("");
          if kind != b'S' {
            if numbers.split(';').any(|mode| mode == "80") {
              self.sixel_display = kind == b'h';
            }
            from = end;
            continue;
          }
          // The answer comes after the ones to the queries before it.
          self.show(&data[..end]);
          self.answer_graphics(numbers);
          return &data[end..];
        }
        Start::Sixel(transparent, length) => {
          (Scan::Sixel(Box::new(Sixel::new(transparent))), length)
        }
        Start::File(length) => (Scan::Arguments(Vec::new(), false), length),
        Start::Files(length) => (Scan::Arguments(Vec::new(), true), length),
        Start::Part(length) => (Scan::Data(false), length),
        Start::FileEnd(length) => (Scan::FileEnd, length),
        Start::Path(control) => (
          Scan::Path(rest[control.clone()].to_vec(), Vec::new()),
          control.end + 1,
        ),
      };
      self.show(before);
      return &rest[length..];
    }
  }

  // Reads a string up to its end. Returns the output after it.
  fn string<'a>(&mut self, data: &'a [u8], replay: bool) -> &'a [u8] {
    let bell = !matches!(self.scan, Scan::Sixel(_) | Scan::Path(..));
    let end = data
      .iter()
      .position(|byte| matches!(byte, 0x1b | 0x18 | 0x1a) || bell && *byte == 7);
    let mut part = &data[..end.unwrap_or(data.len())];
    if let Scan::Arguments(arguments, false) = &mut self.scan
      && let Some(colon) = part.iter().position(|byte| *byte == b':')
    {
      arguments.extend_from_slice(&part[..colon]);
      part = &part[colon + 1..];
      let arguments = String::from_utf8_lossy(arguments).into_owned();
      self.scan = Scan::Data(true);
      self.inline = (images::argument(&arguments, "inline") == Some("1")).then(|| Inline {
        arguments,
        data: Base64::default(),
      });
    }
    match &mut self.scan {
      Scan::Sixel(sixel) => sixel.feed(part),
      Scan::Data(_) => {
        if let Some(inline) = &mut self.inline {
          inline.data.feed(part);
          if inline.data.bytes.len() > images::LIMIT {
            self.inline = None;
          }
        }
      }
      Scan::Arguments(text, _) | Scan::Path(_, text) if text.len() + part.len() <= 16384 => {
        text.extend_from_slice(part);
      }
      Scan::Arguments(..) | Scan::Path(..) => self.scan = Scan::FileEnd,
      _ => {}
    }
    let Some(end) = end else {
      return &[];
    };
    let next = if data[end] == 0x1b {
      Scan::Ended
    } else {
      Scan::Text
    };
    let scan = std::mem::replace(&mut self.scan, next);
    // CAN and SUB cancel the string.
    if matches!(data[end], 0x18 | 0x1a) {
      self.inline = None;
      return &data[end + 1..];
    }
    match scan {
      Scan::Sixel(sixel) => {
        let transparent = sixel.transparent;
        if let Some((pixels, size)) = sixel.finish() {
          let [cols, rows] = [0, 1].map(|axis| size[axis].div_ceil(self.size[2 + axis]));
          let bytes = pixels.into_flattened();
          let place = if self.sixel_display {
            Place::Home
          } else {
            Place::Below
          };
          self.place(
            Pixels { size, bytes },
            [cols, rows],
            None,
            !transparent,
            place,
          );
        }
      }
      Scan::Arguments(arguments, true) => {
        let arguments = String::from_utf8_lossy(&arguments).into_owned();
        self.inline = (images::argument(&arguments, "inline") == Some("1")).then(|| Inline {
          arguments,
          data: Base64::default(),
        });
      }
      Scan::Data(true) | Scan::FileEnd => {
        if let Some(inline) = self.inline.take() {
          self.inline(inline);
        }
      }
      Scan::Path(control, path) => {
        let mut file = Base64::default();
        file.feed(&path);
        let control_text = String::from_utf8_lossy(&control).into_owned();
        let value = |key: &str| {
          control_text
            .split(',')
            .find_map(|pair| pair.strip_prefix(key)?.strip_prefix('='))
        };
        let number = |key: &str| value(key).and_then(|text| text.parse::<u32>().ok());
        self.last_asked += 1;
        let _ = write!(
          self.events,
          "[\"file\",{},\"{}\",",
          self.last_asked,
          match value("t") {
            Some("t") => "temporary-file",
            Some("s") => "shared-memory",
            _ => "file",
          }
        );
        quote(&mut self.events, &String::from_utf8_lossy(&file.bytes));
        let _ = write!(
          self.events,
          ",{},{}],",
          number("O").unwrap_or(0),
          number("S").unwrap_or(0)
        );
        self.asked = Some(Asked {
          id: self.last_asked,
          answered: false,
          replay,
          control,
          path,
        });
      }
      _ => {}
    }
    &data[end + 1..]
  }

  // XTSMGRAPHICS: the count of color registers, and the largest Sixel image.
  fn answer_graphics(&mut self, numbers: &str) {
    let mut numbers = numbers
      .split(';')
      .map(|number| number.parse::<u32>().unwrap_or(0));
    let [item, action] = [(); 2].map(|()| numbers.next().unwrap_or(0));
    let [cols, rows, width, height] = self.size;
    let side = images::SIDE;
    let answer = match (item, action) {
      (1 | 2, 0 | 5..) => format!("{item};2"),
      // The count of colors does not change.
      (1, _) => format!("1;0;{}", images::COLORS),
      (2, 4) => format!("2;0;{side};{side}"),
      (2, 1) => format!(
        "2;0;{};{}",
        (cols * width).min(side),
        (rows * height).min(side)
      ),
      (2, _) => "2;3".into(),
      _ => format!("{item};1"),
    };
    self
      .effects
      .replies
      .push(format!("\x1b[?{answer}S").into_bytes());
  }

  // Shows the file of an inline image. A large one gets its place now and its pixels later.
  fn inline(&mut self, inline: Inline) {
    let bytes = inline.data.bytes;
    let mut natural = [0; 2];
    if !(self.host.decode_image)(
      bytes.as_ptr(),
      bytes.len(),
      natural.as_mut_ptr(),
      std::ptr::null_mut(),
      no_memory,
    ) || natural.contains(&0)
    {
      return;
    }
    let cell = [self.size[2], self.size[3]];
    let shown = images::fit(
      &inline.arguments,
      natural,
      cell,
      [self.size[0], self.size[1]],
      self.scale,
    );
    let cells = [0, 1].map(|axis| (shown[axis] / cell[axis] as f32 - 0.01).ceil().max(1.) as u32);
    let part = [0, 1].map(|axis| shown[axis] / (cells[axis] * cell[axis]) as f32);
    // An image that is much larger than its place keeps only the pixels that show.
    let ratio = [0, 1]
      .map(|axis| shown[axis] / natural[axis] as f32)
      .into_iter()
      .fold(0., f32::max);
    let size = if ratio <= 0.5 {
      natural.map(|side| ((side as f32 * ratio).ceil() as u32).max(1))
    } else {
      natural
    };
    let place = if images::argument(&inline.arguments, "doNotMoveCursor") == Some("1") {
      Place::Still
    } else {
      Place::Right
    };
    let waiting: usize = self
      .jobs
      .iter()
      .map(|job| match job {
        Job::Inline(.., bytes) | Job::Png(_, bytes) => bytes.len(),
      })
      .sum();
    let later =
      natural[0] as usize * natural[1] as usize > SMALL && waiting + bytes.len() <= images::LIMIT;
    let mut pixels = Pixels {
      size,
      bytes: Vec::new(),
    };
    if !later {
      let Some(decoded) = decode(&self.host, &bytes, size) else {
        return;
      };
      pixels.bytes = decoded;
    }
    if let Some((id, generation)) = self.place(pixels, cells, Some((part, later)), true, place)
      && later
    {
      self
        .jobs
        .push_back(Job::Inline(id, generation, size, bytes));
    }
  }

  // Puts an image at the cursor, as Kitty graphics below the text, so libghostty-vt moves and drops it as those.
  // `own` has the part of the cells that the image fills, and whether its pixels come later. Without it the image has
  // its natural size. `erase` clears the cells.
  fn place(
    &mut self,
    pixels: Pixels,
    [cols, rows]: [u32; 2],
    own: Option<([f32; 2], bool)>,
    erase: bool,
    place: Place,
  ) -> Option<(u32, u64)> {
    // IDs that programs and libghostty-vt do not choose.
    self.last_image = (self.last_image + 1) & 0xff_ffff;
    let id = 0xe000_0000 | self.last_image;
    let mut info: Info = unsafe { std::mem::zeroed() };
    let still = matches!(place, Place::Home | Place::Still);
    if still {
      unsafe { vt_info(self.vt, &mut info) };
    }
    let mut text = String::new();
    if let Place::Home = place {
      text.push_str("\x1b[H");
    }
    let _ = write!(text, "\x1b_Ga=T,f=100,q=2,z=-1,C=1,i={id}");
    if own.is_some() {
      let _ = write!(text, ",c={cols},r={rows}");
    }
    text.push_str(";AAAA\x1b\\");
    PIXELS.set(Some(pixels));
    self.show(text.as_bytes());
    // The image did not get to the decoder when the images of the terminal are off.
    PIXELS.set(None);
    let ([width, height], waiting) = own.unwrap_or(([1.; 2], false));
    let generation = unsafe { vt_own(self.vt, id, width, height, waiting) };
    text.clear();
    if generation != 0 {
      let rows = if still { rows.min(self.size[1]) } else { rows };
      for row in 0..rows {
        if row > 0 {
          text.push_str(if still { "\x1b[B" } else { "\x1bD" });
        }
        if erase {
          let _ = write!(text, "\x1b[{cols}X");
        }
      }
    }
    match place {
      Place::Below => {}
      Place::Right if generation != 0 => {
        let _ = write!(text, "\x1b[{cols}C");
      }
      Place::Right => {}
      Place::Home | Place::Still => {
        let _ = write!(text, "\x1b[{};{}H", info.cursor_y + 1, info.cursor_x + 1);
      }
    }
    self.show(text.as_bytes());
    (generation != 0).then_some((id, generation))
  }

  // Shows the Kitty graphics that the app was asked for, and the output after them. `None` refuses the file, and an
  // empty `Some` lets libghostty-vt read it.
  fn answer(&mut self, file: Option<Option<Vec<u8>>>) {
    let Some(asked) = self.asked.take() else {
      return;
    };
    match file {
      _ if asked.answered => {}
      Some(Some(bytes)) if bytes.len() > 65536 && png(&asked.control) => {
        // The question stays, so the output waits.
        self.asked = Some(Asked {
          id: asked.id,
          answered: true,
          replay: asked.replay,
          control: Vec::new(),
          path: Vec::new(),
        });
        self.jobs.push_back(Job::Png(asked, bytes));
        return;
      }
      Some(Some(bytes)) => {
        let mut data = Vec::new();
        images::encode(&bytes, &mut data);
        self.show(&direct(&asked.control, &data));
      }
      file => {
        let directory = std::env::temp_dir();
        let directory = directory.to_string_lossy();
        let vt = self.vt;
        let media = |on: bool| unsafe {
          vt_media(vt, on, directory.as_ptr(), directory.len());
        };
        media(file.is_some());
        let sequence = [b"\x1b_G", &asked.control[..], b";", &asked.path, b"\x1b\\"].concat();
        self.show(&sequence);
        media(false);
      }
    }
    self.resume(asked.replay);
  }

  // Reads the output that waited for an answer.
  fn resume(&mut self, replay: bool) {
    if replay {
      self.effects.replies.clear();
    }
    self.changed = true;
    self.revision += 1;
    self.settle(true, 0);
    while self.asked.is_none()
      && let Some((bytes, replay)) = self.queue.pop_front()
    {
      // What waits longer stays behind the rest of this part.
      let queue = std::mem::take(&mut self.queue);
      self.write(&bytes, replay);
      self.queue.extend(queue);
    }
    self.notice(false);
  }

  // Forgets the sequence that the output is in the middle of, and the output that waits.
  fn forget_output(&mut self) {
    self.scan = Scan::Text;
    self.begun.clear();
    self.inline = None;
    self.asked = None;
    self.queue.clear();
  }

  // Finds what moved since the last call. Output moves the rows of a selection when the scrollback drops old rows, so
  // only its end counts there. `all` also compares its cells.
  fn notice(&mut self, all: bool) {
    let mut info: Info = unsafe { std::mem::zeroed() };
    unsafe { vt_info(self.vt, &mut info) };
    let selection = info.selected.then_some(info.selection);
    let now = (info.offset, info.alternate != 0, selection);
    self.moved[0] |= now.0 != self.seen.0;
    self.moved[1] |= now.1 != self.seen.1;
    self.moved[2] |= if all {
      now.2 != self.seen.2
    } else {
      now.2.is_some() != self.seen.2.is_some()
    };
    self.seen = now;
  }

  // Applies the limits of the scrollback. A limit of rows alone replaces the default limit of bytes.
  fn limit(&mut self) {
    let [bytes, lines] = self.limits;
    let bytes = match (bytes, lines) {
      (_, Some(0)) => 0,
      (Some(bytes), _) => bytes,
      (None, Some(_)) => usize::MAX,
      (None, None) => 10_000_000,
    };
    unsafe { vt_scrollback(self.vt, bytes, lines.unwrap_or(usize::MAX)) };
  }

  // A record without an app takes it from its nearest ancestor that has one.
  fn app<'a>(&'a self, record: &'a Record) -> &'a str {
    let mut id = record.id.as_str();
    let mut app = record.app.as_str();
    while app.is_empty() && !id.is_empty() {
      id = id.rfind('/').map_or("", |end| &id[..end]);
      app = self
        .records
        .iter()
        .find(|other| other.id == id)
        .map_or("", |other| &other.app);
    }
    app
  }

  fn poll(&mut self) -> String {
    let mut json = String::from("[");
    json.push_str(&std::mem::take(&mut self.events));
    for late in &mut self.late {
      json.push_str(&std::mem::take(late));
    }
    if std::mem::take(&mut self.reported) {
      json.push_str("[\"status\",[");
      for record in &self.records {
        json.push_str("{\"id\":");
        quote(&mut json, &record.id);
        let _ = write!(
          json,
          ",\"state\":\"{}\",\"kind\":",
          STATES.get(record.state as usize).unwrap_or(&"idle")
        );
        match KINDS.get(record.kind as usize) {
          Some(kind) if record.kind > 0 && record.state == BLOCKED => quote(&mut json, kind),
          _ => json.push_str("null"),
        }
        json.push_str(",\"progress\":");
        if record.progress >= 0 {
          let _ = write!(json, "{}", record.progress);
        } else {
          json.push_str("null");
        }
        for (key, text) in [
          ("app", self.app(record)),
          ("title", &record.title),
          ("message", &record.message),
        ] {
          let _ = write!(json, ",\"{key}\":");
          quote(&mut json, text);
        }
        json.push_str("},");
      }
      if json.ends_with(',') {
        json.pop();
      }
      json.push_str("]],");
    }
    for (kind, moved) in ["scroll", "screenchange", "selectionchange"]
      .iter()
      .zip(std::mem::take(&mut self.moved))
    {
      if moved {
        let _ = write!(json, "[\"{kind}\"],");
      }
    }
    if json.ends_with(',') {
      json.pop();
    }
    json.push(']');
    json
  }

  // Ends a program that still runs.
  fn hang_up(&mut self) {
    self.program += 1;
    self.held = None;
    self.input = None;
    let pid = self.pid.take();
    if let Some(pty) = self.pty.take() {
      pty.hang_up(pid);
    }
  }
}

struct Shared {
  state: Mutex<State>,
  // The output goes on after the answer for a file.
  answered: Condvar,
  waker: Waker,
  // The count of threads of the app that wait for the lock.
  waiting: AtomicU32,
  // The app has a wake that it did not answer with a poll yet.
  woken: AtomicBool,
  // Counts the changes of the state that `info` gives, so the app reads it again only after one.
  version: AtomicU64,
}

impl Shared {
  fn state(&self) -> MutexGuard<'_, State> {
    self.waiting.fetch_add(1, Ordering::Relaxed);
    let state = self
      .state
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
    self.waiting.fetch_sub(1, Ordering::Relaxed);
    state
  }

  // The lock for a call that changes the state.
  fn change(&self) -> MutexGuard<'_, State> {
    let state = self.state();
    self.version.fetch_add(1, Ordering::Release);
    state
  }

  // The lock for the thread that reads the PTY. A program with much output takes the lock again and
  // again, and the lock is not fair, so this thread lets the app go first.
  fn reading(&self) -> MutexGuard<'_, State> {
    while self.waiting.load(Ordering::Relaxed) > 0 {
      std::thread::yield_now();
    }
    self
      .state
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner)
  }

  // Starts the thread that decodes, when there is work for it.
  fn decode(self: &Arc<Self>, state: &mut State) {
    if state.decoding || state.jobs.is_empty() {
      return;
    }
    let shared = Arc::downgrade(self);
    let host = state.host;
    let run = move || {
      while let Some(shared) = shared.upgrade() {
        let mut state = shared.state();
        let Some(job) = state.jobs.pop_front() else {
          state.decoding = false;
          return;
        };
        drop(state);
        // The page can use the terminal while an image decodes.
        let mut state = match job {
          Job::Inline(id, generation, size, bytes) => {
            let pixels = decode(&host, &bytes, size).unwrap_or_default();
            let state = shared.state();
            unsafe { vt_fill(state.vt, id, generation, pixels.as_ptr(), pixels.len()) };
            state
          }
          Job::Png(asked, bytes) => {
            let (mut size, mut pixels) = ([0; 2], Vec::<u8>::new());
            let decoded = (host.decode_png)(
              bytes.as_ptr(),
              bytes.len(),
              size.as_mut_ptr(),
              (&raw mut pixels).cast(),
              memory,
            );
            let mut state = shared.change();
            // A new program or a reset took the question away.
            if state.asked.as_ref().is_some_and(|now| now.id == asked.id) {
              state.asked = None;
              PIXELS.set(decoded.then_some(Pixels {
                size,
                bytes: pixels,
              }));
              state.show(&direct(&asked.control, b"AAAA"));
              PIXELS.set(None);
              state.resume(asked.replay);
              shared.answered.notify_all();
            }
            state
          }
        };
        state.changed = true;
        shared.wake(state);
      }
    };
    state.decoding = std::thread::Builder::new()
      .name("omapp-terminal-image".into())
      .spawn(run)
      .is_ok();
  }

  // One wake is enough until the app polls. The flag is set under the lock, as a poll clears it under the lock:
  // else a poll can take the change and leave the wake of it.
  fn wake(&self, state: MutexGuard<'_, State>) {
    let first = !self.woken.swap(true, Ordering::AcqRel);
    drop(state);
    if first {
      (self.waker.1.wake)(self.waker.0);
    }
  }
}

pub struct Terminal {
  shared: Arc<Shared>,
  // The C side reads frames without the lock, so it has its own pointer.
  vt: *mut Vt,
  start: Instant,
}

impl Drop for Terminal {
  fn drop(&mut self) {
    let mut state = self.shared.state();
    state.hang_up();
    state.jobs.clear();
    drop(state);
    self.shared.answered.notify_all();
  }
}

impl Terminal {
  fn new(host: Host, cols: u16, rows: u16) -> Option<Self> {
    let mut effects = Box::<Effects>::default();
    let vt_host = VtHost {
      user: (&raw mut *effects).cast(),
      reply: on_reply,
      event: on_event,
      status: on_status,
    };
    HOST.get_or_init(|| {
      unsafe { vt_png(decode_png) };
      host
    });
    let vt = unsafe { vt_new(cols.max(1), rows.max(1), &vt_host) };
    if vt.is_null() {
      return None;
    }
    Some(Self {
      shared: Arc::new(Shared {
        state: Mutex::new(State {
          vt,
          host,
          images: true,
          files: false,
          scan: Scan::Text,
          begun: Vec::new(),
          inline: None,
          sixel_display: false,
          scale: 1.,
          last_image: 0,
          asked: None,
          last_asked: 0,
          queue: VecDeque::new(),
          jobs: VecDeque::new(),
          decoding: false,
          effects,
          input: None,
          pty: None,
          pid: None,
          program: 0,
          records: Vec::new(),
          reported: false,
          events: String::new(),
          late: Default::default(),
          held: None,
          changed: false,
          revision: 0,
          prompts: (u64::MAX, String::new()),
          size: [cols.max(1) as u32, rows.max(1) as u32, 8, 16],
          follow: true,
          limits: [None; 2],
          tracked: Vec::new(),
          last_tracked: 0,
          seen: (0, false, None),
          moved: [false; 3],
        }),
        answered: Condvar::new(),
        waker: Waker((host.waker)(), host),
        waiting: AtomicU32::new(0),
        woken: AtomicBool::new(false),
        version: AtomicU64::new(0),
      }),
      vt,
      start: Instant::now(),
    })
  }

  fn spawn(&self, argv: &[&str], shell: bool, env: &[&str], cwd: &str) -> std::io::Result<u32> {
    let mut state = self.shared.change();
    state.hang_up();
    state.forget_output();
    self.shared.answered.notify_all();
    let pty::Program {
      pty,
      mut reader,
      mut writer,
      child,
      pid,
    } = pty::spawn(argv, shell, env, cwd, state.size)?;
    let (input, bytes) = mpsc::channel::<Vec<u8>>();
    let queued = Arc::new(AtomicUsize::new(0));
    state.pty = Some(pty);
    state.input = Some((input, queued.clone()));
    state.pid = Some(pid);
    let program = state.program;
    let thread = |name: &str, run: Box<dyn FnOnce() + Send>| {
      std::thread::Builder::new().name(name.into()).spawn(run)
    };
    let shared = self.shared.clone();
    // Dropped when the reader ends, so `exit` can come after the last output.
    let (read, drained) = mpsc::channel::<()>();
    thread(
      "omapp-terminal-read",
      Box::new(move || {
        let _read = read;
        let mut bytes = vec![0; 65536];
        loop {
          let count = reader.read(&mut bytes);
          if count == 0 {
            return;
          }
          let mut state = shared.reading();
          // A console of Windows ends only when its output is read.
          if state.program != program {
            continue;
          }
          shared.version.fetch_add(1, Ordering::Release);
          state.write(&bytes[..count], false);
          shared.decode(&mut state);
          let asked = state.asked.is_some();
          shared.wake(state);
          if asked {
            let state = shared.reading();
            drop(shared.answered.wait_while(state, |state| {
              state.asked.is_some() && state.program == program
            }));
          }
        }
      }),
    )?;
    thread(
      "omapp-terminal-write",
      Box::new(move || {
        while let Ok(bytes) = bytes.recv() {
          if writer.write_all(&bytes).is_err() {
            break;
          }
          queued.fetch_sub(bytes.len(), Ordering::AcqRel);
        }
      }),
    )?;
    let shared = Arc::downgrade(&self.shared);
    thread(
      "omapp-terminal-wait",
      Box::new(move || {
        child.wait();
        if drained.recv_timeout(pty::DRAIN) == Err(mpsc::RecvTimeoutError::Timeout) {
          child.end_rest();
        }
        let Some(shared) = shared.upgrade() else {
          child.reap();
          return;
        };
        let mut state = shared.change();
        let current = state.program == program;
        // Never signal a reaped child; its PID may belong to another process.
        if current {
          state.pid = None;
          state.input = None;
        }
        let exit = child.reap();
        if !current {
          return;
        }
        state.forget([WORKING, BLOCKED]);
        if state.held.take().is_some() {
          state.changed = true;
        }
        state.events.push_str("[\"exit\",");
        let _ = match exit.0 {
          Some(code) => write!(state.events, "{code},"),
          None => write!(state.events, "null,"),
        };
        match exit.1 {
          Some(signal) => quote(&mut state.events, &signal),
          None => state.events.push_str("null"),
        }
        state.events.push_str("],");
        shared.wake(state);
      }),
    )?;
    Ok(pid)
  }

  fn info(&self, process: bool) -> String {
    let state = self.shared.state();
    let mut info: Info = unsafe { std::mem::zeroed() };
    unsafe { vt_info(state.vt, &mut info) };
    let mut json = format!(
      "{{\"cursor\":[{},{},{},{}],\"alternate\":{},\"mouse\":{},\"bottom\":{},\"total\":{},\"offset\":{},\"revision\":{},\"modes\":[{},{}],\"title\":",
      info.cursor_x,
      info.cursor_y,
      info.cursor_visible != 0,
      info.cursor_style,
      info.alternate != 0,
      info.mouse != 0,
      info.bottom != 0,
      info.total,
      info.offset,
      state.revision,
      info.modes,
      info.kitty,
    );
    quote(&mut json, &info.title.text());
    if info.selected {
      let _ = write!(json, ",\"selection\":{:?}", info.selection);
    }
    let mut cwd = path_of(&info.pwd.text());
    let pid = state.pid;
    let foreground = match (&state.pty, pid) {
      (Some(pty), Some(pid)) if process => Some(pty.foreground(pid)),
      _ => None,
    };
    // Finding the process can take long, and the thread that reads the PTY must not wait for it.
    drop(state);
    json.push_str(",\"process\":");
    match foreground.and_then(|find| find()) {
      Some(pid) => {
        let (name, directory) = pty::process(pid);
        let _ = write!(json, "{{\"pid\":{pid},\"name\":");
        quote(&mut json, &name);
        json.push('}');
        // Shells that don't report their directory still have one.
        if cwd.is_empty() {
          cwd = directory;
        }
      }
      _ => json.push_str("null"),
    }
    json.push_str(",\"cwd\":");
    quote(&mut json, &cwd);
    let _ = match pid {
      Some(pid) => write!(json, ",\"pid\":{pid}}}"),
      None => write!(json, ",\"pid\":null}}"),
    };
    json
  }
}

fn output(out: *mut c_void, alloc: Alloc, bytes: &[u8]) {
  let target = alloc(out, bytes.len());
  unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len()) };
}

unsafe fn bytes<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
  if len == 0 {
    &[]
  } else {
    unsafe { std::slice::from_raw_parts(ptr, len) }
  }
}

// Strings in a list end with a NUL byte. Empty strings stay, as they can be arguments.
unsafe fn list<'a>(ptr: *const u8, len: usize) -> Vec<&'a str> {
  let Some(bytes) = unsafe { bytes(ptr, len) }.strip_suffix(&[0]) else {
    return Vec::new();
  };
  bytes
    .split(|byte| *byte == 0)
    .map(|text| std::str::from_utf8(text).unwrap_or_default())
    .collect()
}

#[unsafe(no_mangle)]
pub extern "C" fn omapp_terminal_abi() -> u32 {
  ABI
}

/// Makes a terminal with no program. Returns null when it cannot.
///
/// # Safety
/// `host` points to a `Host`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_new(
  host: *const Host,
  cols: u16,
  rows: u16,
) -> *mut Terminal {
  Terminal::new(unsafe { *host }, cols, rows).map_or(std::ptr::null_mut(), |terminal| {
    Box::into_raw(Box::new(terminal))
  })
}

/// # Safety
/// `terminal` comes from `omapp_terminal_new` and is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_free(terminal: *mut Terminal) {
  drop(unsafe { Box::from_raw(terminal) });
}

/// Starts a program in a PTY, and ends the program before it. `argv` and `env` are lists of strings that
/// each end with a NUL byte. An empty `argv` is the login shell, and with `shell` the first string of `argv` is
/// a command line for that shell. An empty `env` is the environment of the app. Returns the process ID, or -1 with the error text in `out`.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`, and the pointers hold their lengths.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_spawn(
  terminal: *mut Terminal,
  argv: *const u8,
  argv_len: usize,
  shell: bool,
  env: *const u8,
  env_len: usize,
  cwd: *const u8,
  cwd_len: usize,
  out: *mut c_void,
  alloc: Alloc,
) -> i64 {
  let terminal = unsafe { &*terminal };
  let cwd = std::str::from_utf8(unsafe { bytes(cwd, cwd_len) }).unwrap_or("");
  match terminal.spawn(
    &unsafe { list(argv, argv_len) },
    shell,
    &unsafe { list(env, env_len) },
    cwd,
  ) {
    Ok(pid) => pid as i64,
    Err(error) => {
      output(out, alloc, error.to_string().as_bytes());
      -1
    }
  }
}

/// What `omapp_terminal_write` does with the bytes.
pub const INPUT: u32 = 0;
pub const PASTE: u32 = 1;
pub const OUTPUT: u32 = 2;
pub const REPLAY: u32 = 3;

/// Sends bytes to the program as typed input (`INPUT`) or as a paste (`PASTE`), or shows bytes on the
/// screen as output of the program (`OUTPUT`). `REPLAY` shows old output: the terminal gives no answers, bells and
/// copies for it.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`, and `data` points to `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_write(
  terminal: *mut Terminal,
  kind: u32,
  data: *const u8,
  len: usize,
) {
  let mut state = unsafe { &*terminal }.shared.change();
  let data = unsafe { bytes(data, len) };
  match kind {
    OUTPUT | REPLAY => {
      state.write(data, kind == REPLAY);
      unsafe { &*terminal }.shared.decode(&mut state);
    }
    PASTE => {
      let mut data = data.to_vec();
      unsafe { vt_paste(state.vt, data.as_mut_ptr(), data.len()) };
      state.settle(false, 0);
    }
    _ => state.send(data.to_vec(), false),
  }
  if kind < OUTPUT && state.follow {
    unsafe { vt_scroll(state.vt, 1, 0) };
    state.notice(false);
  }
}

/// Sends a key to the program. `action` is 0 for a release, 1 for a press and 2 for a repeat. `name` is
/// the key name of the renderer, `text` is the text that the key types, and `mods` has the bits shift 1,
/// ctrl 2, alt 4 and super 8. Bit 16 makes the Option key of macOS an Alt key. Returns false when the key
/// sends nothing.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`, and the pointers hold their lengths.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_key(
  terminal: *mut Terminal,
  action: u32,
  name: *const u8,
  name_len: usize,
  mods: u32,
  text: *const u8,
  text_len: usize,
) -> bool {
  let mut state = unsafe { &*terminal }.shared.change();
  let mut encoded = [0; 128];
  let len = unsafe {
    vt_key(
      state.vt,
      action,
      name,
      name_len,
      mods,
      text,
      text_len,
      encoded.as_mut_ptr(),
      encoded.len(),
    )
  };
  if len == 0 {
    return false;
  }
  if action != 0 {
    // The user is at the terminal, so they have seen what finished.
    state.forget([DONE, ERROR]);
    if state.follow {
      unsafe { vt_scroll(state.vt, 1, 0) };
      state.notice(false);
    }
  }
  state.send(encoded[..len].to_vec(), false);
  true
}

/// A pointer event at a position in cell pixels from the top left of the grid. `kind` is 0 for a press,
/// 1 for a release and 2 for a move. `button` is 1 left, 2 right, 3 middle, or 0. `held` says that the left
/// button is down. Returns bit 0 when the program got the event, and bit 1 when the link under the pointer
/// changed, which draws it with an underline. A click on a link (OSC 8) gives a `link` event.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_mouse(
  terminal: *mut Terminal,
  kind: u32,
  button: u32,
  mods: u32,
  x: f64,
  y: f64,
  held: bool,
) -> u32 {
  let terminal = unsafe { &*terminal };
  let mut state = terminal.shared.change();
  let time = terminal.start.elapsed().as_nanos() as u64;
  let taken = unsafe { vt_mouse(state.vt, kind.min(2), button, mods, x, y, held, time) };
  state.settle(false, mods);
  state.notice(true);
  taken
}

/// Scrolls by rows, down when `rows` is positive. The program gets the wheel when it tracks the mouse.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_wheel(
  terminal: *mut Terminal,
  rows: i32,
  mods: u32,
  x: f64,
  y: f64,
) {
  let mut state = unsafe { &*terminal }.shared.change();
  unsafe { vt_wheel(state.vt, rows, mods, x, y) };
  state.settle(false, 0);
  state.notice(false);
}

pub const FOCUS: u32 = 0;
pub const SCROLL_TOP: u32 = 1;
pub const SCROLL_BOTTOM: u32 = 2;
pub const SCROLL_ROWS: u32 = 3;
pub const SELECT_ALL: u32 = 4;
pub const SELECT_NONE: u32 = 5;
pub const RESET: u32 = 6;
pub const KILL: u32 = 7;
pub const SCROLL_ROW: u32 = 8;
pub const SCROLLBACK: u32 = 9;
pub const SCROLL_PROMPTS: u32 = 10;
pub const SCROLLBACK_LINES: u32 = 11;
pub const FOLLOW: u32 = 12;
pub const IMAGES: u32 = 13;
pub const FILES: u32 = 14;
pub const SCALE: u32 = 15;

/// Runs one of the operations above. `value` is the focus state, the row count, the row from the top of the
/// scrollback, the signal number, the most bytes or rows of the scrollback, where a negative number is no limit, the
/// prompt count, whether input scrolls to the bottom, whether images show, whether the app answers `file` events, or
/// the count of pixels in a CSS pixel.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_control(terminal: *mut Terminal, op: u32, value: f64) {
  let shared = &unsafe { &*terminal }.shared;
  let mut state = shared.change();
  let vt = state.vt;
  if matches!(op, SCROLLBACK | SCROLLBACK_LINES | RESET) {
    state.revision += 1;
  }
  unsafe {
    match op {
      FOCUS => vt_focus(vt, value != 0.),
      SCROLL_TOP => vt_scroll(vt, 0, 0),
      SCROLL_BOTTOM => vt_scroll(vt, 1, 0),
      SCROLL_ROWS => vt_scroll(vt, 2, value as i32),
      SCROLL_ROW => vt_scroll(vt, 3, value as i32),
      SCROLL_PROMPTS => vt_scroll(vt, 4, value as i32),
      SCROLLBACK | SCROLLBACK_LINES => {
        state.limits[usize::from(op == SCROLLBACK_LINES)] = (value >= 0.).then_some(value as usize);
        state.limit();
      }
      FOLLOW => state.follow = value != 0.,
      IMAGES => {
        state.images = value != 0.;
        vt_images(
          vt,
          if state.images {
            images::LIMIT as u64
          } else {
            0
          },
        );
        if !state.images {
          state.jobs.clear();
          state.answer(None);
        }
      }
      FILES => {
        state.files = value != 0.;
        if !state.files {
          state.answer(None);
        }
      }
      SCALE => state.scale = value as f32,
      SELECT_ALL => vt_select(vt, true),
      SELECT_NONE => vt_select(vt, false),
      RESET => {
        state.forget_output();
        vt_reset(vt);
      }
      KILL => {
        // Windows has no signals. The console turns this key into an interrupt.
        if cfg!(windows) && value == 2. && state.pid.is_some() {
          state.send(vec![3], false);
        } else if let (Some(pty), Some(pid)) = (&state.pty, state.pid) {
          pty.signal(pid, value as i32);
        }
      }
      _ => {}
    }
  }
  // The report of the focus is no input of the user.
  state.settle(op == FOCUS, 0);
  state.notice(true);
  if matches!(op, RESET | IMAGES | FILES) {
    shared.answered.notify_all();
  }
}

pub const REFUSE: u32 = 0;
pub const READ: u32 = 1;
pub const BYTES: u32 = 2;

/// Answers a `file` event by its ID: `REFUSE`, `READ` to read the file or the shared memory here, or `BYTES` with the
/// part of the file that the event names. The output after the image waits for the answer. An old ID does nothing.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`, and `data` points to `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_file(
  terminal: *mut Terminal,
  id: u32,
  kind: u32,
  data: *const u8,
  len: usize,
) {
  let shared = &unsafe { &*terminal }.shared;
  let mut state = shared.change();
  if state
    .asked
    .as_ref()
    .is_none_or(|asked| asked.id != id || asked.answered)
  {
    return;
  }
  state.answer(match kind {
    REFUSE => None,
    READ => Some(None),
    _ => Some(Some(unsafe { bytes(data, len) }.to_vec())),
  });
  shared.decode(&mut state);
  shared.answered.notify_all();
}

/// Selects from cell `cells[0..2]` to cell `cells[2..4]`, both included, each as the column and the row from
/// the top of the scrollback, and scrolls the selection into view.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`, and `cells` points to 4 numbers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_select(terminal: *mut Terminal, cells: *const u32) {
  let mut state = unsafe { &*terminal }.shared.change();
  unsafe { vt_select_cells(state.vt, cells, cells.add(2)) };
  state.notice(true);
}

/// Writes the rows `start..end` as a JSON list, from the active screen, or with `normal` from the normal screen also
/// behind the alternate one. Rows count from the top of the scrollback, and a negative number counts from the end.
/// Each row is a list: the text up to the last cell with text, the count of columns that it takes, 1 when it continues
/// the row above, and the column of each UTF-16 unit, or 0 when unit `n` is in column `n`. With `styles` it also has a
/// list of the runs of cells with the same style: the first column, the column after the last one, the flags of `Cell`,
/// and the text, background and underline colors. Returns false when the normal screen can't be read.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_read(
  terminal: *mut Terminal,
  normal: bool,
  start: f64,
  end: f64,
  styles: bool,
  out: *mut c_void,
  alloc: Alloc,
) -> bool {
  let state = unsafe { &*terminal }.shared.state();
  let total = unsafe { vt_lines(state.vt, normal) };
  if total < 0 {
    return false;
  }
  let [start, end] = [start, end].map(|row| {
    let row = if row < 0. { row + total as f64 } else { row };
    row.clamp(0., total as f64) as u32
  });
  let cols = state.size[0] as usize;
  let cap = cols * 4;
  let (mut points, mut columns) = (vec![0; cap], vec![0u16; cap]);
  let mut cells = vec![Cell::default(); if styles { cols } else { 0 }];
  let (mut json, mut line, mut units) = (String::from("["), String::new(), Vec::<u16>::new());
  for y in start..end {
    let (mut len, mut width) = (0, 0);
    // A row with many combining characters ends before its last column.
    cells.fill(Cell::default());
    let cells_ptr = if styles {
      cells.as_mut_ptr()
    } else {
      std::ptr::null_mut()
    };
    let wrapped = unsafe {
      vt_line(
        state.vt,
        y,
        points.as_mut_ptr(),
        columns.as_mut_ptr(),
        cap,
        &mut len,
        &mut width,
        cells_ptr,
      )
    };
    if wrapped < 0 {
      break;
    }
    line.clear();
    units.clear();
    for (point, column) in points[..len].iter().zip(&columns) {
      let point = char::from_u32(*point).unwrap_or(char::REPLACEMENT_CHARACTER);
      line.push(point);
      units.extend(std::iter::repeat_n(*column, point.len_utf16()));
    }
    json.push('[');
    quote(&mut json, &line);
    let _ = write!(json, ",{width},{wrapped},");
    if units
      .iter()
      .enumerate()
      .all(|(unit, column)| unit == *column as usize)
    {
      json.push('0');
    } else {
      let _ = write!(json, "{units:?}");
    }
    if styles {
      json.push_str(",[");
      let mut x = 0;
      for run in cells.chunk_by(|a, b| a == b) {
        let (cell, from) = (run[0], x);
        x += run.len();
        if cell != Cell::default() {
          let _ = write!(
            json,
            "[{from},{x},{},{},{},{}],",
            cell.flags, cell.fg, cell.bg, cell.underline
          );
        }
      }
      if json.ends_with(',') {
        json.pop();
      }
      json.push(']');
    }
    json.push_str("],");
  }
  if json.ends_with(',') {
    json.pop();
  }
  json.push(']');
  drop(state);
  output(out, alloc, json.as_bytes());
  true
}

/// Writes VT text that restores the terminal in a new one of the same size: the normal screen with `scrollback` rows
/// at most, the alternate screen, the modes and the cursor. Returns false when the terminal can't be read.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_serialize(
  terminal: *mut Terminal,
  scrollback: usize,
  out: *mut c_void,
  alloc: Alloc,
) -> bool {
  let state = unsafe { &*terminal }.shared.state();
  let mut text = Vec::<u8>::new();
  let done = unsafe { vt_serialize(state.vt, scrollback, (&raw mut text).cast(), on_text) };
  drop(state);
  if done {
    output(out, alloc, &text);
  }
  done
}

/// Writes the link (OSC 8) of a cell as a JSON list: the URL, and the column and the row of its first and of its last
/// cell. Returns false when the cell has no link.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_link(
  terminal: *mut Terminal,
  x: u32,
  y: u32,
  out: *mut c_void,
  alloc: Alloc,
) -> bool {
  let state = unsafe { &*terminal }.shared.state();
  let (mut len, mut range) = (0, [0; 4]);
  let url = unsafe { vt_link(state.vt, x, y, &mut len, range.as_mut_ptr()) };
  drop(state);
  if url.is_null() {
    return false;
  }
  let mut json = String::from("[");
  quote(&mut json, &Str { ptr: url, len }.text());
  unsafe { free(url.cast()) };
  let [from_x, from_y, to_x, to_y] = range;
  let _ = write!(json, ",{from_x},{from_y},{to_x},{to_y}]");
  output(out, alloc, json.as_bytes());
  true
}

/// Follows a row of the active screen while the scrollback drops rows. Returns its ID, or 0 when there is no such row.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_track(terminal: *mut Terminal, row: u32) -> u32 {
  let mut state = unsafe { &*terminal }.shared.state();
  let tracked = unsafe { vt_track(state.vt, row) };
  if tracked.is_null() {
    return 0;
  }
  state.last_tracked += 1;
  let id = state.last_tracked;
  state.tracked.push((id, tracked));
  id
}

/// Returns where a followed row is now, or -1 when it is gone. `end` stops to follow it.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_tracked(
  terminal: *mut Terminal,
  id: u32,
  end: bool,
) -> i64 {
  let mut state = unsafe { &*terminal }.shared.state();
  let Some(index) = state.tracked.iter().position(|row| row.0 == id) else {
    return -1;
  };
  let row = state.tracked[index].1;
  let at = unsafe { vt_tracked(row) };
  if end {
    state.tracked.swap_remove(index);
    unsafe { vt_untrack(row) };
  }
  at
}

/// Marks ranges of cells, in place of the marks that the set `set` had. A mark has 7 numbers: the column and the row of
/// its first and of its last cell, and the text, background and underline colors as `0x01RRGGBB`, or 0 for none. An
/// underline of 1 has the color of the text. The marks follow their cells.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`, and `marks` points to `7 * count` numbers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_mark(
  terminal: *mut Terminal,
  set: u32,
  marks: *const u32,
  count: usize,
) {
  let state = unsafe { &*terminal }.shared.state();
  unsafe {
    vt_unmark(state.vt, set);
    vt_mark(state.vt, set, marks, count);
  }
}

pub const ATTRIBUTES: u32 = 0;
pub const SEPARATORS: u32 = 1;

/// Sets a list of numbers: the codes of the answer to a device attributes query (`ATTRIBUTES`), or the characters that
/// end a word (`SEPARATORS`). An empty list gives the default.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`, and `list` points to `len` numbers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_list(
  terminal: *mut Terminal,
  kind: u32,
  list: *const u32,
  len: usize,
) {
  let state = unsafe { &*terminal }.shared.state();
  let list = if len == 0 {
    &[]
  } else {
    unsafe { std::slice::from_raw_parts(list, len) }
  };
  if kind == ATTRIBUTES {
    let codes: Vec<u16> = list.iter().map(|code| *code as u16).collect();
    unsafe { vt_attributes(state.vt, codes.as_ptr(), codes.len()) };
  } else {
    unsafe { vt_separators(state.vt, list.as_ptr(), len) };
  }
}

/// Writes the rows of the screen with the scrollback as a JSON object: `cols`, `revision`, which changes with the
/// text of the rows, and `prompts` with the rows
/// where a shell prompt starts (OSC 133). With `text` it also has `lines`, the lines that are not empty,
/// each as its first row, its text, and when a cell is not one UTF-16 unit, the cell of each unit. A cell
/// counts from the first cell of the line, so a cell of a wrapped line is past `cols`. Rows count from the
/// top of the scrollback.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_rows(
  terminal: *mut Terminal,
  text: bool,
  out: *mut c_void,
  alloc: Alloc,
) {
  let mut state = unsafe { &*terminal }.shared.state();
  let (cols, revision) = (state.size[0], state.revision);
  // Only a change of the text moves the prompts, so an unchanged terminal answers without reading its rows.
  if !text && state.prompts.0 == revision {
    let json = format!(
      "{{\"cols\":{cols},\"revision\":{revision},\"prompts\":[{}],\"lines\":[]}}",
      state.prompts.1
    );
    output(out, alloc, json.as_bytes());
    return;
  }
  let cap = if text { cols as usize * 4 } else { 0 };
  let (mut points, mut columns) = (vec![0; cap], vec![0; cap]);
  let (mut lines, mut prompts) = (String::new(), String::new());
  // The line so far: its first row, its text, and the cell of each UTF-16 unit.
  let (mut start, mut line, mut cells) = (0, String::new(), Vec::<u32>::new());
  let mut flush = |start: u32, line: &mut String, cells: &mut Vec<u32>| {
    let kept = line.trim_end_matches(' ').len();
    cells.truncate(cells.len() - (line.len() - kept));
    line.truncate(kept);
    if !line.is_empty() {
      let _ = write!(lines, "[{start},");
      quote(&mut lines, line);
      if cells
        .iter()
        .enumerate()
        .any(|(index, cell)| *cell != index as u32)
      {
        lines.push_str(",[");
        for cell in cells.iter() {
          let _ = write!(lines, "{cell},");
        }
        lines.pop();
        lines.push(']');
      }
      lines.push_str("],");
    }
    line.clear();
    cells.clear();
  };
  for y in 0.. {
    let mut len = 0;
    let points = if text {
      points.as_mut_ptr()
    } else {
      std::ptr::null_mut()
    };
    let flags = unsafe { vt_row(state.vt, y, points, columns.as_mut_ptr(), cap, &mut len) };
    if flags < 0 {
      break;
    }
    if flags & 2 != 0 {
      let _ = write!(prompts, "{y},");
    }
    if !text {
      continue;
    }
    let offset = (y - start) * cols;
    for (point, column) in unsafe { std::slice::from_raw_parts(points, len) }
      .iter()
      .zip(&columns)
    {
      let point = char::from_u32(*point).unwrap_or(char::REPLACEMENT_CHARACTER);
      line.push(point);
      cells.extend(std::iter::repeat_n(
        offset + u32::from(*column),
        point.len_utf16(),
      ));
    }
    if flags & 1 == 0 {
      flush(start, &mut line, &mut cells);
      start = y + 1;
    }
  }
  flush(start, &mut line, &mut cells);
  for list in [&mut lines, &mut prompts] {
    if list.ends_with(',') {
      list.pop();
    }
  }
  let json = format!(
    "{{\"cols\":{cols},\"revision\":{revision},\"prompts\":[{prompts}],\"lines\":[{lines}]}}"
  );
  output(out, alloc, json.as_bytes());
  state.prompts = (revision, prompts);
}

/// Returns a number that changes with each change of what `omapp_terminal_info` gives without the process. It takes
/// no lock.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_version(terminal: *mut Terminal) -> u64 {
  unsafe { &*terminal }.shared.version.load(Ordering::Acquire)
}

/// Sets the grid size in cells and the cell size in pixels.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_resize(
  terminal: *mut Terminal,
  cols: u16,
  rows: u16,
  cell_w: u32,
  cell_h: u32,
) {
  let mut state = unsafe { &*terminal }.shared.change();
  let (cols, rows) = (cols.max(1), rows.max(1));
  state.size = [cols as u32, rows as u32, cell_w.max(1), cell_h.max(1)];
  state.revision += 1;
  unsafe { vt_resize(state.vt, cols, rows, cell_w.max(1), cell_h.max(1)) };
  state.settle(true, 0);
  state.notice(false);
  if let Some(pty) = &state.pty {
    pty.resize(state.size);
  }
}

/// Sets the default colors: foreground, background, cursor, and the 16 colors of the palette, each as
/// `0x01RRGGBB`. A cursor or palette color of 0 keeps the default of the terminal. `cursor` is the style of the
/// cursor when the program sets none: 1 bar, 2 block or 3 underline, and 4 more when it blinks. With `bold_bright`,
/// bold text in one of the first 8 palette colors gets the bright color.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`, and `colors` points to 19 colors.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_theme(
  terminal: *mut Terminal,
  colors: *const u32,
  dark: bool,
  cursor: u32,
  bold_bright: bool,
) {
  let mut state = unsafe { &*terminal }.shared.state();
  unsafe { vt_theme(state.vt, colors, dark, cursor, bold_bright) };
  state.settle(true, 0);
}

/// Writes the events since the last poll as a JSON array of `[kind, ...values]`. The kinds are `title`,
/// `cwd`, `bell`, `exit` with the exit code and the signal, `status` with all program status records, and
/// `data` with the input for the program when there is no program, `file` with the ID, the medium, the path, the offset
/// and the length (or 0) of Kitty graphics from a file, and `scroll`, `screenchange` and `selectionchange`. Returns true when the program changed the screen since the last poll.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_poll(
  terminal: *mut Terminal,
  out: *mut c_void,
  alloc: Alloc,
) -> bool {
  let shared = &unsafe { &*terminal }.shared;
  let mut state = shared.state();
  shared.woken.store(false, Ordering::Release);
  output(out, alloc, state.poll().as_bytes());
  std::mem::take(&mut state.changed)
}

/// Returns true when the threads of the program changed the terminal since the last poll. Changes from
/// calls of the app are not in it. It takes no lock.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_woken(terminal: *mut Terminal) -> bool {
  unsafe { &*terminal }.shared.woken.load(Ordering::Acquire)
}

/// Writes the state of the terminal as a JSON object. With `process` it has the foreground process and its
/// directory, which take longer to find.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_info(
  terminal: *mut Terminal,
  process: bool,
  out: *mut c_void,
  alloc: Alloc,
) {
  output(out, alloc, unsafe { &*terminal }.info(process).as_bytes());
}

/// Writes the selected text, or all text with the scrollback. Returns false when there is none.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_text(
  terminal: *mut Terminal,
  selected: bool,
  out: *mut c_void,
  alloc: Alloc,
) -> bool {
  let state = unsafe { &*terminal }.shared.state();
  let (mut text, mut len) = (std::ptr::null_mut(), 0);
  if !unsafe { vt_text(state.vt, selected, &mut text, &mut len) } {
    return false;
  }
  output(out, alloc, unsafe { bytes(text, len) });
  unsafe { vt_text_free(text, len) };
  true
}

/// Reads the rows that changed since the last frame. Returns false when the frame has no data, which is
/// also the case while the program holds the screen for a synchronized update. Then `wait` of the frame is
/// the time in ms until the hold ends.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`, `frame` points to a `Frame`, and only one thread calls this.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_frame(terminal: *mut Terminal, frame: *mut Frame) -> bool {
  let terminal = unsafe { &*terminal };
  let state = terminal.shared.state();
  // A program that never ends its update must not freeze the screen.
  if let Some(left) = state
    .held
    .and_then(|since| Duration::from_secs(1).checked_sub(since.elapsed()))
    .filter(|left| !left.is_zero())
  {
    unsafe { (*frame).wait = left.as_millis() as u32 + 1 };
    return false;
  }
  unsafe { vt_frame_begin(state.vt, terminal.start.elapsed().as_millis() as u64) };
  drop(state);
  unsafe { vt_frame_end(terminal.vt, frame) }
}

/// Writes the pixels of an image of a frame as BGRA, and its width and height to `size`. Returns false
/// when the terminal no longer has the image with this generation.
///
/// # Safety
/// `terminal` comes from `omapp_terminal_new`, and `size` points to two numbers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn omapp_terminal_image(
  terminal: *mut Terminal,
  id: u32,
  generation: u64,
  size: *mut u32,
  out: *mut c_void,
  alloc: Alloc,
) -> bool {
  let state = unsafe { &*terminal }.shared.state();
  unsafe { vt_image(state.vt, id, generation, size, out, alloc) }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
