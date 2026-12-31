use super::*;

extern "C" fn waker() -> *mut c_void {
  std::ptr::null_mut()
}

extern "C" fn wake(_: *mut c_void) {}

extern "C" fn alloc(output: *mut c_void, length: usize) -> *mut u8 {
  let output = unsafe { &mut *output.cast::<Vec<u8>>() };
  *output = vec![0; length];
  output.as_mut_ptr()
}

// A decoder that makes one pixel from any data.
extern "C" fn decode_png(
  _: *const u8,
  _: usize,
  size: *mut u32,
  output: *mut c_void,
  alloc: Alloc,
) -> bool {
  let pixel = alloc(output, 4);
  unsafe {
    *size = 1;
    *size.add(1) = 1;
    pixel.copy_from(b"\x01\x02\x03\x04".as_ptr(), 4);
  }
  true
}

// Reads a file of `I`, the width and the height in units of 10 pixels, and the gray of all pixels.
extern "C" fn decode_image(
  data: *const u8,
  length: usize,
  size: *mut u32,
  output: *mut c_void,
  alloc: Alloc,
) -> bool {
  let &[b'I', width, height, gray] = (unsafe { std::slice::from_raw_parts(data, length) }) else {
    return false;
  };
  if output.is_null() {
    unsafe { size.copy_from([width, height].map(|side| u32::from(side) * 10).as_ptr(), 2) };
  } else {
    let length = unsafe { *size * *size.add(1) * 4 } as usize;
    unsafe { alloc(output, length).write_bytes(gray, length) };
  }
  true
}

struct Test(*mut Terminal);

impl Drop for Test {
  fn drop(&mut self) {
    unsafe { omapp_terminal_free(self.0) };
  }
}

impl Test {
  fn new(cols: u16, rows: u16) -> Self {
    let host = Host {
      waker,
      wake,
      drop_waker: wake,
      decode_png,
      decode_image,
    };
    let terminal = unsafe { omapp_terminal_new(&host, cols, rows) };
    assert!(!terminal.is_null());
    Self(terminal)
  }

  fn feed(&self, text: &str) {
    unsafe { omapp_terminal_write(self.0, OUTPUT, text.as_ptr(), text.len()) };
  }

  fn poll(&self) -> String {
    let mut out = Vec::new();
    unsafe { omapp_terminal_poll(self.0, (&raw mut out).cast(), alloc) };
    String::from_utf8(out).unwrap()
  }

  fn info(&self) -> String {
    let mut out = Vec::new();
    unsafe { omapp_terminal_info(self.0, true, (&raw mut out).cast(), alloc) };
    String::from_utf8(out).unwrap()
  }

  fn text(&self, selected: bool) -> Option<String> {
    let mut out = Vec::new();
    unsafe { omapp_terminal_text(self.0, selected, (&raw mut out).cast(), alloc) }
      .then(|| String::from_utf8(out).unwrap())
  }

  // The changed rows as (row, cells).
  fn frame(&self) -> (Frame, Vec<(u16, Vec<Cell>)>) {
    let mut frame: Frame = unsafe { std::mem::zeroed() };
    assert!(unsafe { omapp_terminal_frame(self.0, &mut frame) });
    let cols = frame.cols as usize;
    let rows = (0..frame.count as usize)
      .map(|index| unsafe {
        (
          *frame.ys.add(index),
          std::slice::from_raw_parts(frame.cells.add(index * cols), cols).to_vec(),
        )
      })
      .collect();
    (frame, rows)
  }

  fn rows(&self, text: bool) -> String {
    let mut out = Vec::new();
    unsafe { omapp_terminal_rows(self.0, text, (&raw mut out).cast(), alloc) };
    String::from_utf8(out).unwrap()
  }

  fn key(&self, name: &str, mods: u32, text: &str) -> bool {
    unsafe {
      omapp_terminal_key(
        self.0,
        1,
        name.as_ptr(),
        name.len(),
        mods,
        text.as_ptr(),
        text.len(),
      )
    }
  }

  fn spawn(&self, argv: &[&str], cwd: &str) -> u32 {
    let argv: String = argv.iter().map(|arg| format!("{arg}\0")).collect();
    let mut error = Vec::new();
    let pid = unsafe {
      omapp_terminal_spawn(
        self.0,
        argv.as_ptr(),
        argv.len(),
        false,
        std::ptr::null(),
        0,
        cwd.as_ptr(),
        cwd.len(),
        (&raw mut error).cast(),
        alloc,
      )
    };
    assert!(pid > 0, "{}", String::from_utf8_lossy(&error));
    pid as u32
  }

  fn wait(&self, what: &mut dyn FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !what() {
      assert!(Instant::now() < deadline, "{:?}", self.text(false));
      std::thread::sleep(Duration::from_millis(5));
    }
  }
}

#[test]
fn frames_have_only_the_rows_that_changed() {
  let test = Test::new(10, 4);
  test.feed("hi \x1b[1;31mred\x1b[0m\r\n\x1b[48;2;1;2;3m \x1b[0m\u{4e2d}e\u{301}");
  let (frame, rows) = test.frame();
  assert_eq!((frame.cols, frame.rows, frame.full), (10, 4, 1));
  assert_eq!(rows.len(), 4);
  let first = &rows[0].1;
  assert_eq!(first[0].ch, 'h' as u32);
  assert_eq!((first[0].fg, first[0].flags), (0, 0));
  assert_eq!(first[3].ch, 'r' as u32);
  assert_eq!(first[3].flags & 1, 1);
  assert_eq!(first[3].fg >> 24, 1);
  let second = &rows[1].1;
  assert_eq!(second[0].bg, 0x01010203);
  assert_eq!(second[1].ch, 0x4e2d);
  assert_eq!(second[1].flags & 1 << 11, 1 << 11);
  assert_eq!(second[2].flags & 1 << 12, 1 << 12);
  assert_eq!((second[3].ch, second[3].extra), ('e' as u32, 1));
  assert_eq!(unsafe { *frame.extras }, 0x301);
  assert_eq!((frame.cursor, frame.cursor_x, frame.cursor_y), (2, 4, 1));

  assert_eq!(test.frame().1.len(), 0);
  test.feed("\x1b[4;1Hx");
  let (frame, rows) = test.frame();
  assert_eq!(frame.full, 0);
  assert_eq!(rows.iter().map(|row| row.0).collect::<Vec<_>>(), [1, 3]);
  assert_eq!(test.text(false).unwrap(), "hi red\n \u{4e2d}e\u{301}\n\nx");
  assert_eq!(test.text(true), None);
}

#[test]
fn input_without_a_program_goes_to_the_page() {
  let test = Test::new(20, 4);
  assert!(test.key("a", 0, "a"));
  assert!(test.key("c", 2, ""));
  assert!(test.key("up", 0, ""));
  assert!(test.key("enter", 0, "\n"));
  assert!(test.key("f5", 0, ""));
  // A modifier alone sends nothing.
  assert!(!test.key("shift", 1, ""));
  assert_eq!(
    test.poll(),
    r#"[["data","a"],["data","\u0003"],["data","\u001b[A"],["data","\u000d"],["data","\u001b[15~"]]"#
  );
  // Option types a character on macOS, or is an Alt key. Other platforms have no Option key, so Alt sends ESC and
  // the text.
  assert!(test.key("f", 4, "\u{192}"));
  assert!(test.key("f", 4 | 16, "\u{192}"));
  let [typed, alt] = if cfg!(target_os = "macos") {
    ["\u{192}", "\\u001bf"]
  } else {
    ["\\u001b\u{192}"; 2]
  };
  assert_eq!(
    test.poll(),
    format!(r#"[["data","{typed}"],["data","{alt}"]]"#)
  );
  // Application cursor keys and a bracketed paste.
  test.feed("\x1b[?1h\x1b[?2004h");
  assert!(test.key("up", 0, ""));
  unsafe { omapp_terminal_write(test.0, PASTE, "a\nb".as_ptr(), 3) };
  assert_eq!(
    test.poll(),
    r#"[["data","\u001bOA"],["data","\u001b[200~a\u000ab\u001b[201~"]]"#
  );
  // The terminal answers queries of the program.
  test.feed("\x1b[6n\x1b]7501;?\x1b\\");
  let replies = test.poll();
  assert!(replies.contains(r#"\u001b[1;1R"#), "{replies}");
  assert!(replies.contains(r#"\u001b]7501;?"#), "{replies}");
}

#[test]
fn events_report_the_title_the_directory_and_the_bell() {
  let test = Test::new(20, 4);
  test.feed("\x1b]2;my \"title\"\x07\x1b]7;file://host/tmp/a%20b\x07\x07");
  assert_eq!(
    test.poll(),
    r#"[["title","my \"title\""],["cwd","/tmp/a b"],["bell"]]"#
  );
  let info = test.info();
  assert!(info.contains(r#""title":"my \"title\"""#), "{info}");
  assert!(info.contains(r#""cwd":"/tmp/a b""#), "{info}");
  assert!(info.contains(r#""process":null"#), "{info}");
  test.feed("\x1bc");
  assert_eq!(test.poll(), r#"[["title",""],["cwd",""]]"#);
  assert_eq!(test.poll(), "[]");
}

#[test]
fn events_of_a_busy_page_have_a_limit() {
  let test = Test::new(20, 4);
  for _ in 0..100 {
    test.feed(&"\x07".repeat(10_000));
  }
  test.feed("\x1b]2;old\x07\x1b]2;new\x07\x1b]7;file:///tmp\x07\x1b]52;c;aGk=\x07");
  let events = test.poll();
  assert!(events.len() < 1 << 20, "{}", events.len());
  assert!(
    events.ends_with(r#"["bell"],["title","new"],["cwd","/tmp"],["copy","hi"]]"#),
    "{}",
    &events[events.len() - 100..]
  );
  test.feed("\x07");
  assert_eq!(test.poll(), r#"[["bell"]]"#);
}

#[test]
fn copies_of_the_program_go_to_the_app() {
  let test = Test::new(20, 4);
  // OSC 52 with base64 text, and a read that gets no answer.
  test.feed("\x1b]52;c;aGkgdGhlcmU=\x07\x1b]52;c;?\x07");
  assert_eq!(test.poll(), r#"[["copy","hi there"]]"#);
}

#[test]
fn program_status_records_follow_the_protocol() {
  let test = Test::new(20, 4);
  let status = || {
    let events = test.poll();
    events
      .strip_prefix(r#"[["status","#)
      .and_then(|rest| rest.strip_suffix("]]"))
      .unwrap_or(&events)
      .to_owned()
  };
  // "Deploying" and "Pushing image", as in the examples of the specification.
  test.feed("\x1b]7501;state=working:app=deploy:msg=RGVwbG95aW5n\x1b\\");
  test.feed("\x1b]7501;state=working:id=us-east:title=VVMgRWFzdA==:progress=40:msg=UHVzaGluZyBpbWFnZQ==\x07");
  assert_eq!(
    status(),
    concat!(
      r#"[{"id":"","state":"working","kind":null,"progress":null,"app":"deploy","title":"","message":"Deploying"},"#,
      r#"{"id":"us-east","state":"working","kind":null,"progress":40,"app":"deploy","title":"US East","message":"Pushing image"}]"#
    )
  );
  // A report replaces its record, and invalid reports change nothing.
  test.feed("\x1b]7501;state=blocked:kind=auth:id=us-east\x07");
  test.feed("\x1b]7501;state=unknown:id=us-east\x07\x1b]7501;state=done:msg=A\x07");
  assert_eq!(
    status(),
    concat!(
      r#"[{"id":"","state":"working","kind":null,"progress":null,"app":"deploy","title":"","message":"Deploying"},"#,
      r#"{"id":"us-east","state":"blocked","kind":"auth","progress":null,"app":"deploy","title":"","message":""}]"#
    )
  );
  assert_eq!(test.poll(), "[]");
  // A clear removes the record and the records below it.
  test.feed("\x1b]7501;state=done:id=us-east/a\x07\x1b]7501;state=done:id=us-eastern\x07");
  test.feed("\x1b]7501;state=clear:id=us-east\x07");
  assert_eq!(
    status(),
    concat!(
      r#"[{"id":"","state":"working","kind":null,"progress":null,"app":"deploy","title":"","message":"Deploying"},"#,
      r#"{"id":"us-eastern","state":"done","kind":null,"progress":null,"app":"deploy","title":"","message":""}]"#
    )
  );
  // A new shell prompt ends the work, but what finished stays until the user types.
  test.feed("\x1b]133;A\x07");
  assert_eq!(
    status(),
    r#"[{"id":"us-eastern","state":"done","kind":null,"progress":null,"app":"","title":"","message":""}]"#
  );
  assert!(test.key("a", 0, "a"));
  assert_eq!(test.poll(), r#"[["data","a"],["status",[]]]"#);
  // A full reset removes all records.
  test.feed("\x1b]7501;state=error\x07\x1bc");
  assert_eq!(test.poll(), r#"[["title",""],["cwd",""],["status",[]]]"#);
  test.feed("\x1bc");
  assert_eq!(test.poll(), r#"[["title",""],["cwd",""]]"#);
  // The oldest record leaves when there are too many.
  for index in 0..RECORDS + 1 {
    test.feed(&format!("\x1b]7501;state=idle:id=r{index}\x07"));
  }
  let records = status();
  assert_eq!(records.matches("\"id\"").count(), RECORDS);
  assert!(!records.contains(r#""id":"r0""#) && records.contains(r#""id":"r256""#));
}

#[test]
fn the_mouse_selects_text_or_goes_to_the_program() {
  let test = Test::new(20, 4);
  test.feed("hello world\r\nsecond line");
  unsafe { omapp_terminal_resize(test.0, 20, 4, 10, 20) };
  let mouse = |kind, button, x: f64, y: f64, held| unsafe {
    omapp_terminal_mouse(test.0, kind, button, 0, x, y, held) & 1 != 0
  };
  assert!(!mouse(0, 1, 2., 8., true));
  assert!(!mouse(2, 0, 46., 8., true));
  assert!(!mouse(1, 1, 46., 8., false));
  assert_eq!(test.text(true).unwrap(), "hello");
  let (_, rows) = test.frame();
  let selected = |cells: &[Cell]| {
    cells
      .iter()
      .filter(|cell| cell.flags & 1 << 13 != 0)
      .count()
  };
  assert_eq!(selected(&rows[0].1), 5);
  unsafe { omapp_terminal_control(test.0, SELECT_ALL, 0.) };
  assert_eq!(test.text(true).unwrap(), "hello world\nsecond line");
  unsafe { omapp_terminal_control(test.0, SELECT_NONE, 0.) };
  assert_eq!(test.text(true), None);
  assert_eq!(test.poll(), r#"[["selectionchange"]]"#);
  // With mouse tracking, the program gets the buttons and the wheel.
  test.feed("\x1b[?1000h\x1b[?1006h");
  assert!(mouse(0, 1, 25., 30., true));
  assert!(mouse(1, 1, 25., 30., false));
  unsafe { omapp_terminal_wheel(test.0, -1, 0, 25., 30.) };
  assert_eq!(
    test.poll(),
    r#"[["data","\u001b[<0;3;2M"],["data","\u001b[<0;3;2m"],["data","\u001b[<64;3;2M"]]"#
  );
}

#[test]
fn the_wheel_scrolls_the_scrollback() {
  let test = Test::new(10, 2);
  test.feed("1\r\n2\r\n3\r\n4");
  let top = |test: &Test| char::from_u32(test.frame().1[0].1[0].ch).unwrap();
  assert_eq!(top(&test), '3');
  unsafe { omapp_terminal_wheel(test.0, -2, 0, 0., 0.) };
  assert_eq!(top(&test), '1');
  assert!(
    test
      .info()
      .contains(r#""bottom":false,"total":4,"offset":0"#),
    "{}",
    test.info()
  );
  // Typing goes back to the newest rows.
  assert!(test.key("a", 0, "a"));
  assert_eq!(top(&test), '3');
  unsafe { omapp_terminal_control(test.0, RESET, 0.) };
  assert_eq!(test.text(false).unwrap(), "");
}

#[test]
fn the_scrollback_keeps_thousands_of_rows() {
  let test = Test::new(113, 32);
  for row in 1..=5000 {
    test.feed(&format!("{row}\r\n"));
  }
  assert!(test.info().contains(r#""total":5001"#), "{}", test.info());
}

#[test]
fn frames_have_the_images_of_the_screen() {
  let test = Test::new(10, 4);
  unsafe { omapp_terminal_resize(test.0, 10, 4, 10, 20) };
  let placements = |test: &Test| {
    let frame = test.frame().0;
    (0..frame.placed as usize)
      .map(|index| unsafe { *frame.placements.add(index) })
      .collect::<Vec<_>>()
  };
  let pixels = |placement: &Placement, generation: u64| {
    let (mut size, mut out) = ([0u32; 2], Vec::<u8>::new());
    unsafe {
      omapp_terminal_image(
        test.0,
        placement.id,
        generation,
        size.as_mut_ptr(),
        (&raw mut out).cast(),
        alloc,
      )
    }
    .then_some((size, out))
  };
  assert_eq!(placements(&test), []);
  // Two RGBA pixels in two columns and one row, below the text, and a PNG image above it.
  test.feed("\x1b_Ga=T,f=32,s=2,v=1,i=7,c=2,r=1,z=-1;/wAA/wD/AIA=\x1b\\");
  test.feed("\x1b_Ga=T,f=100,i=8;iVBORw==\x1b\\");
  let placed = placements(&test);
  assert_eq!(placed.len(), 2, "{placed:?}");
  let [below, above] = [placed[0], placed[1]];
  assert_eq!((below.id, below.layer, below.col, below.row), (7, 1, 0, 0));
  assert_eq!(
    (below.width, below.height, below.source),
    (20, 20, [0, 0, 2, 1])
  );
  assert_eq!(
    pixels(&below, below.image),
    Some(([2, 1], vec![0, 0, 255, 255, 0, 255, 0, 128]))
  );
  assert_eq!((above.id, above.layer, above.col), (8, 2, 2));
  assert_eq!(
    pixels(&above, above.image),
    Some(([1, 1], vec![3, 2, 1, 4]))
  );
  assert_eq!(pixels(&above, below.image), None);
  // RGB pixels get an alpha channel, and a new picture of an image blends over the old one.
  test.feed("\x1b_Ga=T,f=24,s=1,v=1,i=11,C=1;/wAA\x1b\\");
  let found = |test: &Test| {
    *placements(test)
      .iter()
      .find(|image| image.id == 11)
      .unwrap()
  };
  let rgb = found(&test);
  assert_eq!(
    pixels(&rgb, rgb.image),
    Some(([1, 1], vec![0, 0, 255, 255]))
  );
  test.feed("\x1b_Ga=f,i=11,r=1,f=32,s=1,v=1;AP8AgA==\x1b\\");
  let blended = found(&test);
  assert_ne!(blended.image, rgb.image);
  let (_, pixel) = pixels(&blended, blended.image).unwrap();
  assert!(
    pixel[0] == 0 && pixel[1] > 100 && pixel[2] > 100 && pixel[3] == 255,
    "{pixel:?}"
  );
  test.feed("\x1b_Ga=d,d=I,i=11\x1b\\");
  // New pixels for an image give it a new generation.
  test.feed("\x1b_Ga=t,f=32,s=1,v=1,i=7;AAAAAA==\x1b\\");
  assert_eq!(pixels(&below, below.image), None);
  // Images move with the text.
  test.feed("\x1b_Ga=d\x1b\\\x1b[2J\x1b[3;1H\x1b_Ga=T,f=100,i=9;iVBORw==\x1b\\\n\n\n");
  let placed = placements(&test);
  assert_eq!((placed.len(), placed[0].id, placed[0].row), (1, 9, 0));
  // The cells of a placeholder draw the image, not the character.
  test.feed("\x1b[2J\x1b[H\x1b_Ga=T,U=1,f=100,i=5,c=1,r=1;iVBORw==\x1b\\\x1b[38;5;5m\u{10EEEE}\u{305}\u{305}");
  let (frame, rows) = test.frame();
  assert_eq!(rows[0].1[0].ch, 0);
  assert_eq!(frame.placed, 1);
}

#[test]
fn lists_keep_empty_strings() {
  let list = |bytes: &[u8]| unsafe { list(bytes.as_ptr(), bytes.len()) };
  assert!(list(b"").is_empty());
  assert_eq!(list(b"\0"), [""]);
  assert_eq!(list(b"git\0-m\0\0x\0"), ["git", "-m", "", "x"]);
}

#[test]
fn a_program_runs_in_a_pty() {
  let test = Test::new(40, 4);
  let (argv, cwd): (&[&str], _) = if cfg!(windows) {
    let line = "echo in !CD!& set /p line=& echo got !line!& exit 7";
    (&["cmd.exe", "/d", "/v:on", "/c", line], "C:\\")
  } else {
    let line = "printf 'in %s' \"$PWD\"; read line; echo \"got $line\"; exit 7";
    (&["/bin/sh", "-c", line], "/")
  };
  let pid = test.spawn(argv, cwd);
  let shown = |what: &str| test.text(false).is_some_and(|text| text.contains(what));
  test.wait(&mut || shown(&format!("in {cwd}")));
  let info = test.info();
  let name = if cfg!(windows) { "cmd" } else { "" };
  assert!(
    info.contains(&format!(r#""process":{{"pid":{pid},"name":"{name}"#)),
    "{info}"
  );
  assert!(!info.contains(r#""name":"""#), "{info}");
  let cwd = cwd.replace('\\', "\\\\");
  assert!(info.contains(&format!(r#""cwd":"{cwd}""#)), "{info}");
  unsafe { omapp_terminal_write(test.0, INPUT, "hi\r".as_ptr(), 3) };
  let mut events = String::new();
  test.wait(&mut || {
    events.push_str(&test.poll());
    events.contains("exit")
  });
  assert!(events.contains(r#"["exit",7,null]"#), "{events}");
  test.wait(&mut || shown("got hi"));
  assert!(test.info().contains(r#""pid":null"#));
}

#[cfg(unix)]
#[test]
fn closing_hangs_up_the_group_and_frees_the_state() {
  let test = Test::new(40, 4);
  // The leader ignores the hangup and keeps the PTY open. The other sleep is an orphan, so it is reaped
  // when it ends.
  let line = "trap '' HUP; ((trap - HUP; exec sleep 30) & echo \"bg $!\"); exec sleep 1000";
  let pid = test.spawn(&["/bin/sh", "-c", line], "");
  let mut sleep = 0;
  test.wait(&mut || {
    sleep = test
      .text(false)
      .and_then(|text| {
        text
          .split("bg ")
          .nth(1)?
          .split_whitespace()
          .next()?
          .parse()
          .ok()
      })
      .unwrap_or(0);
    sleep > 0
  });
  let shared = Arc::downgrade(&unsafe { &*test.0 }.shared);
  drop(test);
  let deadline = Instant::now() + Duration::from_secs(60);
  while shared.strong_count() > 0 || unsafe { libc::kill(sleep, 0) } == 0 {
    assert!(Instant::now() < deadline);
    std::thread::sleep(Duration::from_millis(5));
  }
  // The leader gets SIGKILL after a short wait, and the wait thread reaps it.
  let deadline = Instant::now() + Duration::from_secs(10);
  while unsafe { libc::kill(pid as i32, 0) } == 0 && Instant::now() < deadline {
    std::thread::sleep(Duration::from_millis(5));
  }
  let ran = unsafe { libc::kill(-(pid as i32), libc::SIGKILL) } == 0;
  assert!(!ran, "the leader still runs");
}

#[cfg(windows)]
#[test]
fn closing_ends_the_programs_and_frees_the_state() {
  let test = Test::new(80, 24);
  test.spawn(&["cmd.exe", "/d", "/c", "ping -n 120 127.0.0.1"], "");
  // The newest process of the shell is in the foreground.
  let mut info = String::new();
  test.wait(&mut || {
    info = test.info();
    info.to_lowercase().contains(r#""name":"ping""#)
  });
  let pid = info.split("\"process\":{\"pid\":").nth(1).unwrap();
  let pid: u32 = pid.split(',').next().unwrap().parse().unwrap();
  let shared = Arc::downgrade(&unsafe { &*test.0 }.shared);
  drop(test);
  let deadline = Instant::now() + Duration::from_secs(60);
  while shared.strong_count() > 0 || !pty::process(pid).0.is_empty() {
    assert!(Instant::now() < deadline);
    std::thread::sleep(Duration::from_millis(5));
  }
  // A program that just starts ends too.
  let test = Test::new(80, 24);
  test.spawn(&["cmd.exe", "/d", "/k"], "");
  let shared = Arc::downgrade(&unsafe { &*test.0 }.shared);
  drop(test);
  while shared.strong_count() > 0 {
    assert!(Instant::now() < deadline);
    std::thread::sleep(Duration::from_millis(5));
  }
}

#[test]
fn signals_end_a_program() {
  let argv: &[&str] = if cfg!(windows) {
    &["cmd.exe", "/d", "/k", "echo started"]
  } else {
    &["/bin/sh", "-c", "echo started; sleep 30"]
  };
  let test = Test::new(80, 24);
  // Hangup, kill and terminate.
  for signal in [1., 9., 15.] {
    test.spawn(argv, "");
    test.wait(&mut || {
      test
        .text(false)
        .is_some_and(|text| text.contains("started"))
    });
    unsafe { omapp_terminal_control(test.0, KILL, signal) };
    test.wait(&mut || test.poll().contains("exit"));
    unsafe { omapp_terminal_control(test.0, RESET, 0.) };
  }
  // An interrupt goes to the process in the foreground.
  let argv: &[&str] = if cfg!(windows) {
    &["cmd.exe", "/d", "/c", "ping -n 120 127.0.0.1"]
  } else {
    &["/bin/sh", "-c", "echo 127.0.0.1; sleep 120"]
  };
  test.spawn(argv, "");
  test.wait(&mut || {
    test
      .text(false)
      .is_some_and(|text| text.contains("127.0.0.1"))
  });
  unsafe { omapp_terminal_control(test.0, KILL, 2.) };
  test.wait(&mut || test.poll().contains("exit"));
  // With job control, the shell runs a command in its own process group, and the interrupt goes to that group.
  #[cfg(unix)]
  {
    unsafe { omapp_terminal_control(test.0, RESET, 0.) };
    test.spawn(
      &[
        "/bin/sh",
        "-c",
        "trap : INT; set -m; echo go; sleep 120; echo after",
      ],
      "",
    );
    test.wait(&mut || test.text(false).is_some_and(|text| text.contains("go")));
    test.wait(&mut || {
      unsafe { omapp_terminal_control(test.0, KILL, 2.) };
      std::thread::sleep(Duration::from_millis(50));
      test.text(false).is_some_and(|text| text.contains("after"))
    });
    test.wait(&mut || test.poll().contains("exit"));
  }
}

#[test]
fn input_after_the_exit_goes_to_the_page() {
  let test = Test::new(80, 24);
  let argv: &[&str] = if cfg!(windows) {
    &["cmd.exe", "/d", "/c", "exit 0"]
  } else {
    &["/bin/sh", "-c", "exit 0"]
  };
  test.spawn(argv, "");
  test.wait(&mut || test.poll().contains("exit"));
  unsafe { omapp_terminal_write(test.0, INPUT, "a".as_ptr(), 1) };
  assert!(test.poll().contains(r#"["data","a"]"#));
}

#[test]
fn a_program_sees_a_resize() {
  let test = Test::new(80, 24);
  let argv: &[&str] = if cfg!(windows) {
    &["cmd.exe", "/d", "/v:on", "/c", "set /p a=go & mode con"]
  } else {
    &["/bin/sh", "-c", "echo go; read a; stty size"]
  };
  test.spawn(argv, "");
  test.wait(&mut || test.text(false).is_some_and(|text| text.contains("go")));
  unsafe { omapp_terminal_resize(test.0, 101, 33, 8, 16) };
  unsafe { omapp_terminal_write(test.0, INPUT, "\r".as_ptr(), 1) };
  test.wait(&mut || test.text(false).is_some_and(|text| text.contains("101")));
}

#[test]
fn a_resize_to_more_rows_with_the_same_cells_draws_them_all() {
  let test = Test::new(80, 24);
  assert_eq!(test.frame().1.len(), 24);
  unsafe { omapp_terminal_resize(test.0, 40, 48, 8, 16) };
  test.feed("\x1b[48;1Hx");
  let (frame, rows) = test.frame();
  assert_eq!((frame.cols, frame.rows, frame.full), (40, 48, 1));
  assert_eq!(
    rows.iter().map(|row| row.0).collect::<Vec<_>>(),
    (0..48).collect::<Vec<_>>()
  );
  assert_eq!(rows[47].1[0].ch, 'x' as u32);
}

#[test]
fn a_held_screen_gives_the_time_until_the_hold_ends() {
  let test = Test::new(10, 2);
  test.frame();
  test.feed("\x1b[?2026hx");
  let mut frame: Frame = unsafe { std::mem::zeroed() };
  assert!(!unsafe { omapp_terminal_frame(test.0, &mut frame) });
  assert!((1..=1001).contains(&frame.wait), "{}", frame.wait);
  test.feed("\x1b[?2026l");
  assert_eq!(test.frame().1.len(), 1);
}

#[test]
fn exit_comes_after_the_last_output_and_ends_the_hold() {
  let test = Test::new(40, 4);
  let argv: &[&str] = if cfg!(windows) {
    let line = "$e = [char]27; [Console]::Write(\"$e[?2026hlast\")";
    &["powershell.exe", "-NoProfile", "-Command", line]
  } else {
    &["/bin/sh", "-c", "printf '\\033[?2026hlast'"]
  };
  test.spawn(argv, "");
  let deadline = Instant::now() + Duration::from_secs(60);
  while !test.poll().contains("exit") {
    assert!(Instant::now() < deadline);
    std::thread::sleep(Duration::from_millis(5));
  }
  assert!(test.text(false).is_some_and(|text| text.contains("last")));
  assert!(test.frame().1.iter().any(|row| row.1[0].ch == 'l' as u32));
}

#[test]
fn input_that_the_program_does_not_read_has_a_limit() {
  let argv: &[&str] = if cfg!(windows) {
    &[
      "cmd.exe",
      "/d",
      "/k",
      "echo started& ping -n 60 127.0.0.1 > nul",
    ]
  } else {
    &["/bin/sh", "-c", "echo started; sleep 60"]
  };
  let test = Test::new(80, 24);
  test.spawn(argv, "");
  test.wait(&mut || {
    test
      .text(false)
      .is_some_and(|text| text.contains("started"))
  });
  let chunk = vec![b'a'; 1 << 20];
  for _ in 0..20 {
    unsafe { omapp_terminal_write(test.0, INPUT, chunk.as_ptr(), chunk.len()) };
  }
  let events = test.poll();
  assert!(
    events.contains(
      r#"["error","The program does not read its input, so 1048576 bytes were not sent"]"#
    ),
    "{events}"
  );
}

#[cfg(unix)]
#[test]
fn env_changes_the_environment_of_the_app() {
  let test = Test::new(80, 4);
  let argv = "/bin/sh\0-c\0echo \"[$OMAPP_TEST|$HOME|${PATH:+path}|$TERM]\"\0";
  let env = "OMAPP_TEST=set\0HOME\0";
  let mut error = Vec::new();
  let pid = unsafe {
    omapp_terminal_spawn(
      test.0,
      argv.as_ptr(),
      argv.len(),
      false,
      env.as_ptr(),
      env.len(),
      "/".as_ptr(),
      1,
      (&raw mut error).cast(),
      alloc,
    )
  };
  assert!(pid > 0, "{}", String::from_utf8_lossy(&error));
  test.wait(&mut || {
    test
      .text(false)
      .is_some_and(|text| text.contains("[set||path|xterm-256color]"))
  });
}

#[test]
fn only_output_of_the_program_marks_a_session_to_poll() {
  let test = Test::new(40, 4);
  let woken = || unsafe { omapp_terminal_woken(test.0) };
  test.feed("from the app");
  assert!(!woken());
  let argv: &[&str] = if cfg!(windows) {
    &["cmd.exe", "/d", "/c", "echo out"]
  } else {
    &["/bin/sh", "-c", "echo out"]
  };
  test.spawn(argv, "");
  test.wait(&mut || woken());
  test.wait(&mut || test.poll().contains("exit"));
  assert!(!woken());
}

#[test]
fn links_underline_under_the_pointer_and_a_click_reports_them() {
  let test = Test::new(20, 2);
  test.feed("\x1b]8;;https://a.test/\x1b\\link\x1b]8;;\x1b\\ plain");
  unsafe { omapp_terminal_resize(test.0, 20, 2, 10, 20) };
  let mouse = |kind, button, x: f64, held| unsafe {
    omapp_terminal_mouse(test.0, kind, button, 0, x, 10., held)
  };
  let underlined = |test: &Test| {
    let (_, rows) = test.frame();
    rows[0].1[..6]
      .iter()
      .map(|cell| cell.flags & 7 << 8 != 0)
      .collect::<Vec<_>>()
  };
  test.frame();
  assert_eq!(mouse(2, 0, 15., false), 2);
  assert_eq!(underlined(&test), [true, true, true, true, false, false]);
  assert_eq!(mouse(2, 0, 25., false), 0);
  // A click gives the link to the app, and a drag selects text.
  mouse(0, 1, 15., true);
  mouse(1, 1, 15., false);
  assert_eq!(test.poll(), r#"[["link","https://a.test/",0]]"#);
  mouse(0, 1, 5., true);
  mouse(2, 0, 25., true);
  mouse(1, 1, 25., false);
  assert_eq!(test.poll(), r#"[["selectionchange"]]"#);
  assert_eq!(test.text(true).unwrap(), "li");
  assert_eq!(mouse(2, 0, 75., false), 2);
  assert_eq!(underlined(&test), [false; 6]);
}

#[test]
fn rows_have_the_lines_and_the_prompts() {
  let test = Test::new(6, 3);
  test.feed(
    "\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07abcdefgh\r\n日本 x\r\n\x1b]133;A\x07$ ",
  );
  assert_eq!(
    test.rows(true),
    r#"{"cols":6,"revision":1,"prompts":[0,4],"lines":[[0,"$ ls"],[1,"abcdefgh"],[3,"日本 x",[0,2,4,5]],[4,"$"]]}"#
  );
  assert_eq!(
    test.rows(false),
    r#"{"cols":6,"revision":1,"prompts":[0,4],"lines":[]}"#
  );
  let top = |test: &Test| char::from_u32(test.frame().1[0].1[0].ch).unwrap();
  test.frame();
  unsafe { omapp_terminal_control(test.0, SCROLL_PROMPTS, -1.) };
  assert_eq!(top(&test), '$');
  // A selection of cells scrolls into view.
  unsafe { omapp_terminal_control(test.0, SCROLL_BOTTOM, 0.) };
  unsafe { omapp_terminal_select(test.0, [2, 1, 4, 1].as_ptr()) };
  assert_eq!(test.text(true).unwrap(), "cde");
  assert!(
    test.info().contains(r#""total":5,"offset":0"#),
    "{}",
    test.info()
  );
  // Only a change of the text gives a new revision.
  assert!(test.rows(false).contains(r#""revision":1,"#));
  test.feed("x");
  assert!(test.rows(false).contains(r#""revision":2,"#));
  // `info` gives the revision without reading the rows.
  assert!(test.info().contains(r#""revision":2,"#), "{}", test.info());
  // The prompts of an unchanged terminal come from the last read of the rows.
  let terminal = unsafe { &*test.0 };
  assert_eq!(terminal.shared.state().prompts, (2, "0,4".to_owned()));
  terminal.shared.state().prompts.1 = "9".into();
  assert!(test.rows(false).contains(r#""prompts":[9]"#));
  test.feed("\r\n");
  assert!(test.rows(false).contains(r#""prompts":[0,4]"#));
  // Each change that `info` shows moves the version, and reads leave it.
  let version = || unsafe { omapp_terminal_version(test.0) };
  let before = version();
  test.info();
  test.rows(true);
  assert_eq!(version(), before);
  unsafe { omapp_terminal_control(test.0, SCROLL_TOP, 0.) };
  assert!(version() > before);
}

#[test]
fn the_scrollback_size_is_an_option() {
  let test = Test::new(10, 2);
  unsafe { omapp_terminal_control(test.0, SCROLLBACK, 0.) };
  for row in 1..=5000 {
    test.feed(&format!("{row}\r\n"));
  }
  assert!(test.info().contains(r#""total":2,"#), "{}", test.info());
}

impl Test {
  fn write(&self, kind: u32, text: &str) {
    unsafe { omapp_terminal_write(self.0, kind, text.as_ptr(), text.len()) };
  }

  fn control(&self, op: u32, value: f64) {
    unsafe { omapp_terminal_control(self.0, op, value) };
  }

  fn read(&self, normal: bool, start: f64, end: f64, styles: bool) -> String {
    let mut out = Vec::new();
    assert!(unsafe {
      omapp_terminal_read(
        self.0,
        normal,
        start,
        end,
        styles,
        (&raw mut out).cast(),
        alloc,
      )
    });
    String::from_utf8(out).unwrap()
  }

  fn serialize(&self, scrollback: usize) -> String {
    let mut out = Vec::new();
    assert!(unsafe { omapp_terminal_serialize(self.0, scrollback, (&raw mut out).cast(), alloc) });
    String::from_utf8(out).unwrap()
  }

  // What a restored terminal has like the first one.
  fn state(&self) -> [String; 4] {
    let info = self.info();
    let part = |from: &str, to: &str| {
      let start = info.find(from).unwrap();
      info[start..start + info[start..].find(to).unwrap()].to_owned()
    };
    [
      self.read(false, 0., f64::INFINITY, true),
      self.read(true, 0., f64::INFINITY, true),
      part("\"cursor\"", ",\"mouse\""),
      part("\"modes\"", ",\"title\""),
    ]
  }
}

#[test]
fn reads_give_a_range_of_rows() {
  let test = Test::new(6, 3);
  test.feed("abcdefgh\r\n日x \r\n\x1b[1;31mR\x1b[0;44m \x1b[0m\x1b[4:3;58;2;1;2;3mu\x1b[0m\r\n\x1b[42m\x1b[K");
  assert_eq!(
    test.read(false, 0., 3., false),
    r#"[["abcdef",6,0,0],["gh",2,1,0],["日x ",4,0,[0, 2, 3]]]"#
  );
  assert_eq!(
    test.read(false, -2., f64::INFINITY, true),
    concat!(
      r#"[["R u",3,0,0,[[0,1,1,30172774,0,0],[1,2,0,0,25273022,0],[2,3,768,0,0,16843267]]],"#,
      r#"["",0,0,0,[[0,6,0,0,28687720,0]]]]"#
    )
  );
  assert_eq!(test.read(false, 9., 12., true), "[]");
  // The normal screen stays readable behind the alternate one, also in the middle of a sequence.
  let normal = test.read(false, 0., f64::INFINITY, true);
  test.feed("\x1b[?1049halt\x1b[3");
  assert_eq!(
    test.read(false, -1., f64::INFINITY, false),
    r#"[["alt",3,0,0]]"#
  );
  assert_eq!(test.read(true, 0., f64::INFINITY, true), normal);
  test.feed("1mred\x1b[?1049l");
  assert_eq!(test.read(false, 0., f64::INFINITY, true), normal);
}

#[test]
fn a_row_never_has_the_styles_of_the_row_above() {
  let test = Test::new(10, 3);
  let marked = format!("a{}", "\u{301}".repeat(7));
  test.feed(&format!(
    "\x1b[48;2;1;2;3m{}\x1b[0m{}",
    "x".repeat(10),
    marked.repeat(10)
  ));
  assert!(
    test
      .read(false, 0., 1., true)
      .ends_with(",[[0,10,0,0,16843267,0]]]]")
  );
  let rows = test.read(false, 0., 2., true);
  assert!(rows.ends_with(",[]]]"), "{rows}");
}

#[test]
fn serialized_terminals_come_back() {
  let normal = "\x1b[?2004h\x1b[?1000h\x1b[?1006h\x1b]133;A\x07$ ls\r\n\x1b[1;32mgreen \x1b[48;5;20mlong wrapped line that goes on\x1b[0m\r\n日本語 e\u{301}\r\n\r\n   indented\r\n\x1b]8;;https://a.test/\x07link\x1b]8;;\x07\r\n1\r\n2\r\n3\r\n4\r\n5\r\n\x1b[7mprompt\x1b[0m $ \x1b[3m";
  for (name, output) in [
    ("empty", String::new()),
    ("normal", normal.to_owned()),
    ("cursor up", format!("{normal}\x1b[2;3H")),
    ("blank rows", "a\r\n\r\n\r\n\x1b[1;1H".to_owned()),
    ("pending wrap", "0123456789abcdefghij".to_owned()),
    (
      "region",
      format!("{normal}\x1b[2;4r\x1b[?6h\x1b[?1h\x1b=\x1b[2;2H"),
    ),
    (
      "alternate",
      format!("{normal}\x1b[?1049h\x1b[>1u\x1b[2J\x1b[2;5H\x1b[44mTUI\x1b[0m\x1b[?25l\x1b[?7l"),
    ),
    ("alternate 47", format!("{normal}\x1b[?47hx")),
  ] {
    let (test, copy) = (Test::new(20, 5), Test::new(20, 5));
    test.feed(&output);
    let text = test.serialize(usize::MAX);
    copy.write(REPLAY, &text);
    assert_eq!(copy.state(), test.state(), "{name}: {text:?}");
    assert!(!copy.poll().contains("data"), "{name}");
    // Both go on in the same way.
    for terminal in [&test, &copy] {
      terminal.feed("z\x1b[?1049l\x1b[?47lback");
    }
    assert_eq!(copy.state(), test.state(), "{name} later: {text:?}");
  }
  let test = Test::new(20, 5);
  test.feed(&"row\r\n".repeat(50));
  let copy = Test::new(20, 5);
  copy.write(REPLAY, &test.serialize(10));
  assert!(copy.info().contains("\"total\":15,"), "{}", copy.info());
  // A color and a cursor that the program changed.
  test.feed("\x1b]4;1;rgb:12/34/56\x07\x1b]11;rgb:01/02/03\x07\x1b[5 q");
  let text = test.serialize(0);
  assert!(
    text.contains("\x1b]4;1;rgb:12/34/56\x1b\\\x1b]11;rgb:01/02/03\x1b\\\x1b[5 q"),
    "{text:?}"
  );
}

#[test]
fn old_output_has_no_effects() {
  let test = Test::new(20, 5);
  let output = "\x1b[c\x1b[6n\x07\x1b]52;c;aGk=\x07\x1b]2;a\x07\x1b]2;b\x07";
  test.write(REPLAY, output);
  assert_eq!(test.poll(), r#"[["title","b"]]"#);
  test.feed(output);
  assert_eq!(
    test.poll(),
    r#"[["data","\u001b[?62;22c",true],["data","\u001b[1;1R",true],["bell"],["copy","hi"],["title","a"],["title","b"]]"#
  );
  unsafe { omapp_terminal_list(test.0, ATTRIBUTES, [1, 2].as_ptr(), 2) };
  test.feed("\x1b[c\x1b[>c");
  assert_eq!(
    test.poll(),
    r#"[["data","\u001b[?1;2c",true],["data","\u001b[>1;0;0c",true]]"#
  );
}

#[test]
fn moves_give_events() {
  let test = Test::new(10, 3);
  test.feed("1\r\n2\r\n3");
  assert_eq!(test.poll(), "[]");
  test.feed("\r\n4\r\n5");
  assert_eq!(test.poll(), r#"[["scroll"]]"#);
  test.control(SCROLL_TOP, 0.);
  test.control(SELECT_ALL, 0.);
  assert_eq!(test.poll(), r#"[["scroll"],["selectionchange"]]"#);
  test.control(SCROLL_TOP, 0.);
  assert_eq!(test.poll(), "[]");
  // Input scrolls to the bottom only when it should.
  test.control(FOLLOW, 0.);
  test.write(INPUT, "x");
  assert_eq!(test.poll(), r#"[["data","x"]]"#);
  test.control(FOLLOW, 1.);
  test.write(INPUT, "x");
  assert_eq!(test.poll(), r#"[["data","x"],["scroll"]]"#);
  test.feed("\x1b[?1049h");
  assert_eq!(
    test.poll(),
    r#"[["scroll"],["screenchange"],["selectionchange"]]"#
  );
}

#[test]
fn rows_and_marks_follow_the_text() {
  let test = Test::new(10, 3);
  test.control(SCROLLBACK_LINES, 100.);
  test.feed("one\r\ntwo\r\n");
  let row = unsafe { omapp_terminal_track(test.0, 1) };
  let at = |end| unsafe { omapp_terminal_tracked(test.0, row, end) };
  assert_eq!(unsafe { omapp_terminal_track(test.0, 99) }, 0);
  let marks = [1, 1, 2, 1, 0x01ff0000, 0x0100ff00, 1];
  unsafe { omapp_terminal_mark(test.0, 7, marks.as_ptr(), 1) };
  let marked = || {
    test
      .frame()
      .1
      .into_iter()
      .flat_map(|(y, cells)| {
        cells
          .into_iter()
          .enumerate()
          .filter(|(_, cell)| cell.bg == 0x0100ff00)
          .map(move |(x, cell)| (y, x, cell.fg, cell.flags))
      })
      .collect::<Vec<_>>()
  };
  assert_eq!(marked(), [(1, 1, 0x01ff0000, 256), (1, 2, 0x01ff0000, 256)]);
  test.feed("3\r\n");
  assert_eq!(
    (at(false), marked().first().map(|cell| cell.0)),
    (1, Some(0))
  );
  test.control(SCROLL_TOP, 0.);
  assert_eq!(marked().first().map(|cell| cell.0), Some(1));
  // The marks of the normal screen are not on the alternate one.
  test.feed("\x1b[?1049h");
  assert!(marked().is_empty());
  test.feed("\x1b[?1049l");
  test.control(SCROLL_TOP, 0.);
  assert_eq!(marked().len(), 2);
  unsafe { omapp_terminal_mark(test.0, 7, std::ptr::null(), 0) };
  let (_, rows) = test.frame();
  assert_eq!(rows.len(), 3);
  assert!(marked().is_empty());
  test.feed(&"x\r\n".repeat(5000));
  assert_eq!(at(true), -1);
  assert_eq!(at(false), -1);
  let info = test.info();
  let total: usize = info[info.find("\"total\":").unwrap() + 8..]
    .split(',')
    .next()
    .unwrap()
    .parse()
    .unwrap();
  assert!((100..1500).contains(&total), "{total}");
}

#[test]
fn links_have_a_url_and_a_range() {
  let test = Test::new(10, 3);
  test.feed("ab\x1b]8;;https://a.test/\x07 long link here\x1b]8;;\x07 x");
  let link = |x, y| {
    let mut out = Vec::new();
    unsafe { omapp_terminal_link(test.0, x, y, (&raw mut out).cast(), alloc) }
      .then(|| String::from_utf8(out).unwrap())
  };
  assert_eq!(link(1, 0), None);
  assert_eq!(link(5, 0).unwrap(), r#"["https://a.test/",2,0,6,1]"#);
  assert_eq!(link(0, 1), link(5, 0));
  assert_eq!(link(7, 1), None);
}

#[test]
fn bold_text_can_be_bright() {
  let test = Test::new(10, 3);
  let mut colors = [0x01000000; 19];
  colors[4] = 0x01aa0000;
  colors[12] = 0x01ff0000;
  for (bright, color) in [(false, 0x01aa0000), (true, 0x01ff0000)] {
    unsafe { omapp_terminal_theme(test.0, colors.as_ptr(), true, 5, bright) };
    test.feed("\r\x1b[1;31mb\x1b[0;31mn");
    let (frame, rows) = test.frame();
    assert_eq!((rows[0].1[0].fg, rows[0].1[1].fg), (color, 0x01aa0000));
    assert_eq!((frame.cursor, frame.cursor_blinks), (1, 1));
  }
  test.feed("\x1b[2 q");
  assert_eq!(test.frame().0.cursor, 2);
  test.feed("\x1b[4 q");
  test.frame();
  assert!(test.info().starts_with("{\"cursor\":[2,0,true,3]"));
}

fn image(test: &Test, placement: &Placement) -> Option<([u32; 2], Vec<u8>)> {
  let (mut size, mut out) = ([0u32; 2], Vec::<u8>::new());
  unsafe {
    omapp_terminal_image(
      test.0,
      placement.id,
      placement.image,
      size.as_mut_ptr(),
      (&raw mut out).cast(),
      alloc,
    )
  }
  .then_some((size, out))
}

fn placed(test: &Test) -> Vec<Placement> {
  let (frame, _) = test.frame();
  match frame.placed {
    0 => Vec::new(),
    count => unsafe { std::slice::from_raw_parts(frame.placements, count as usize) }.to_vec(),
  }
}

fn inline(arguments: &str, file: &[u8]) -> String {
  let mut data = Vec::new();
  images::encode(file, &mut data);
  let data = String::from_utf8(data).unwrap();
  format!("\x1b]1337;File=inline=1;{arguments}:{data}\x07")
}

#[test]
fn sixel_decoder_reads_colors_repeats_and_sizes() {
  let decode = |data: &str| {
    // The result does not depend on how the data arrives.
    let mut whole = Sixel::new(false);
    whole.feed(data.as_bytes());
    let mut parts = Sixel::new(false);
    data.bytes().for_each(|byte| parts.feed(&[byte]));
    let whole = whole.finish();
    assert_eq!(whole, parts.finish());
    whole
  };
  let (red, green, none) = ([255, 0, 0, 255], [0, 255, 0, 255], [0; 4]);
  // A red column of 6 pixels, then the top pixel in green 2 times, and an empty column.
  let (pixels, size) = decode("#1;2;100;0;0~#2;2;0;100;0!2@?").unwrap();
  assert_eq!(size, [3, 6]);
  assert_eq!(pixels[..6], [red, green, green, red, none, none]);
  // `$` goes to the start of the band, `-` to the next band. The height ends at the last pixel.
  let (pixels, size) = decode("#1;2;100;0;0@$#2;2;0;100;0A-#1@").unwrap();
  assert_eq!(size, [1, 7]);
  assert_eq!(pixels, [red, green, none, none, none, none, red]);
  // The raster attributes give the least size, and a wide image after a narrow one keeps its rows.
  let (pixels, size) = decode("\"1;1;2;3#1;2;100;0;0@-!100@").unwrap();
  assert_eq!(size, [100, 7]);
  assert_eq!(
    (pixels[0], pixels[1], pixels[600], pixels[699]),
    (red, none, red, red)
  );
  assert_eq!(decode("\"1;1;4;9#1;2;100;0;0@").unwrap().1, [4, 9]);
  // HLS starts at blue: 120 is red and 240 is green.
  let (pixels, _) = decode("#1;1;0;50;100@#1;1;120;50;100@#1;1;240;50;100@").unwrap();
  assert_eq!(pixels, [[0, 0, 255, 255], red, green]);
  // Sizes that no terminal shows take no memory.
  assert_eq!(
    decode("\"1;1;99999999;99999999#1!99999999~").unwrap().1,
    [10000, 6]
  );
  assert_eq!(decode("!99999999999?"), None);
  let mut long = Sixel::new(false);
  for _ in 0..4000 {
    long.feed(b"!10000~-");
  }
  assert!(long.finish().unwrap().0.len() * 4 <= images::LIMIT);
}

#[test]
fn base64_and_sizes_of_inline_images() {
  for file in [&b""[..], b"a", b"ab", b"abc", b"abcd\xff\x00\xfe"] {
    let mut data = Vec::new();
    images::encode(file, &mut data);
    for size in 1..6 {
      let mut read = Base64::default();
      data.chunks(size).for_each(|part| read.feed(part));
      assert_eq!(read.bytes, file);
    }
  }
  let mut read = Base64::default();
  read.feed(b"YWI=YW\r\nJj");
  assert_eq!(read.bytes, b"ababc");
  // An image of 100 by 50 CSS pixels in a grid of 80 by 24 cells of 10 by 20, with 2 pixels for a CSS pixel.
  let fit = |arguments| images::fit(arguments, [100, 50], [10, 20], [80, 24], 2.);
  assert_eq!(fit(""), [200., 100.]);
  assert_eq!(fit("width=auto;height=auto"), [200., 100.]);
  assert_eq!(fit("width=10"), [100., 50.]);
  assert_eq!(fit("height=10px"), [40., 20.]);
  assert_eq!(fit("width=50%"), [400., 200.]);
  assert_eq!(fit("width=10;height=10"), [100., 50.]);
  assert_eq!(
    fit("width=10;height=10;preserveAspectRatio=0"),
    [100., 200.]
  );
  assert_eq!(
    images::fit("", [1000, 50], [10, 20], [80, 24], 2.),
    [800., 40.]
  );
}

#[test]
fn sixel_images_are_placed_and_scroll() {
  let test = Test::new(10, 4);
  unsafe { omapp_terminal_resize(test.0, 10, 4, 10, 20) };
  // 12 by 24 pixels are 2 by 2 cells. The sequence comes in parts, and the cursor goes to the last row.
  let sixel = "\x1bPq#1;2;100;0;0!12~-!12~-!12~-!12~\x1b\\";
  test.feed("abcd\r\nab");
  for part in sixel.as_bytes().chunks(3) {
    test.feed(std::str::from_utf8(part).unwrap());
  }
  test.feed("x");
  let found = placed(&test);
  assert_eq!(found.len(), 1);
  let at = found[0];
  assert_eq!(
    (at.col, at.row, at.width, at.height, at.layer),
    (2, 1, 12, 24, 1)
  );
  let (size, pixels) = image(&test, &at).unwrap();
  assert_eq!((size, &pixels[..4]), ([12, 24], &[0, 0, 255, 255][..]));
  assert_eq!(test.text(false).unwrap(), "abcd\nab\n  x");
  // It scrolls into the scrollback and back, and `CSI 2 J` removes it.
  test.feed("\r\n\n\n");
  assert_eq!(placed(&test)[0].row, -1);
  test.feed("\n\n");
  assert_eq!(placed(&test).len(), 0);
  unsafe { omapp_terminal_control(test.0, SCROLL_TOP, 0.) };
  assert_eq!(placed(&test)[0].row, 1);
  unsafe { omapp_terminal_control(test.0, SCROLL_BOTTOM, 0.) };
  test.feed("\x1b[3J");
  unsafe { omapp_terminal_control(test.0, SCROLL_TOP, 0.) };
  assert_eq!(placed(&test).len(), 0);
  unsafe { omapp_terminal_control(test.0, SCROLL_BOTTOM, 0.) };
  test.feed(&format!("\x1b[H{sixel}"));
  assert_eq!(placed(&test).len(), 1);
  test.feed("\x1b[2J");
  assert_eq!(placed(&test).len(), 0);
  // An image at the bottom scrolls the screen.
  test.feed(&format!("\x1b[4;1H{sixel}"));
  assert_eq!(placed(&test)[0].row, 2);
  assert!(test.info().contains("\"cursor\":[0,3,"), "{}", test.info());
  // The display mode (DECSDM) shows it at the top left and keeps the cursor.
  test.feed(&format!("\x1b[2J\x1b[3;4H\x1b[?80h{sixel}"));
  assert_eq!((placed(&test)[0].col, placed(&test)[0].row), (0, 0));
  assert!(test.info().contains("\"cursor\":[3,2,"), "{}", test.info());
  // CAN cancels an image, and an ESC that starts another sequence ends it.
  test.feed("\x1b[2J\x1b[?80l\x1b[H\x1bPq~~\x18A\x1bPq~~\x1b[2CB");
  assert_eq!(placed(&test).len(), 1);
  assert_eq!(test.text(false).unwrap().trim_start(), "A  B");
}

#[test]
fn inline_images_fit_their_cells() {
  let test = Test::new(20, 10);
  unsafe { omapp_terminal_resize(test.0, 20, 10, 10, 20) };
  // 30 by 50 pixels take 3 by 3 cells and keep their height, and the cursor goes to the right.
  test.feed(&inline("", b"I\x03\x05\x07"));
  test.feed("x");
  let at = placed(&test)[0];
  assert_eq!((at.col, at.row, at.width, at.height), (0, 0, 30, 50));
  assert_eq!(image(&test, &at), Some(([30, 50], vec![7; 6000])));
  assert_eq!(test.text(false).unwrap(), "\n\n   x");
  // Parts, an argument that keeps the cursor, and a file that is not inline.
  test.feed("\x1b[2J\x1b[H\x1b]1337;MultipartFile=inline=1;width=2;doNotMoveCursor=1\x07");
  test.feed("\x1b]1337;FilePart=SQE=\x1b\\\x1b]1337;FilePart=AQk=\x07\x1b]1337;FileEnd\x07y");
  let at = placed(&test)[0];
  assert_eq!((at.width, at.height), (20, 20));
  assert_eq!(test.text(false).unwrap(), "y");
  test.feed("\x1b[2J\x1b[H\x1b]1337;File=name=eA==:SQEBCQ==\x07\x1b]1337;File=inline=1:AAAA\x07z");
  assert_eq!(placed(&test).len(), 0);
  assert_eq!(test.text(false).unwrap(), "z");
}

#[test]
fn large_inline_images_get_their_pixels_later() {
  let test = Test::new(20, 10);
  unsafe { omapp_terminal_resize(test.0, 20, 10, 10, 20) };
  let ready = |test: &Test| {
    for _ in 0..500 {
      if let Some(found) = placed(test).first().and_then(|at| image(test, at)) {
        return found;
      }
      std::thread::sleep(Duration::from_millis(2));
    }
    panic!("no pixels");
  };
  // 2000 by 1000 pixels show in 200 by 100, so only these stay in memory.
  test.feed(&inline("", b"I\xc8\x64\x07"));
  let at = placed(&test)[0];
  assert_eq!((at.width, at.height), (200, 100));
  assert_eq!(ready(&test), ([200, 100], vec![7; 80000]));
  // The pixels come while the other screen is active.
  test.feed(&format!(
    "\x1b[2J\x1b[H{}\x1b[?1049h",
    inline("", b"I\xc8\x64\x08")
  ));
  std::thread::sleep(Duration::from_millis(100));
  assert_eq!(placed(&test).len(), 0);
  test.feed("\x1b[?1049l");
  assert_eq!(ready(&test).1[0], 8);
}

#[test]
fn image_queries_and_the_option() {
  let test = Test::new(20, 10);
  unsafe { omapp_terminal_resize(test.0, 20, 10, 10, 20) };
  test.poll();
  test.feed("\x1b[?1;1;0S\x1b[?2;1S\x1b[?2;4;0S\x1b[?3;1;0S\x1b[14t\x1b[16t");
  let events = test.poll();
  for answer in [
    "[?1;0;1024S",
    "[?2;0;200;200S",
    "[?2;0;10000;10000S",
    "[?3;1S",
    "[4;200;200t",
    "[6;20;10t",
  ] {
    assert!(events.contains(answer), "{answer} in {events}");
  }
  test.feed("\x1bPq~~\x1b\\");
  assert_eq!(placed(&test).len(), 1);
  unsafe { omapp_terminal_control(test.0, IMAGES, 0.) };
  assert_eq!(placed(&test).len(), 0);
  test.poll();
  test.feed("\x1bPq~~\x1b\\\x1b[?1;1;0S\x1b_Ga=T,f=32,s=1,v=1,i=3;AAAAAA==\x1b\\a");
  test.feed(&inline("", b"I\x03\x05\x07"));
  assert_eq!(placed(&test).len(), 0);
  assert!(!test.poll().contains("data"));
  assert_eq!(test.text(false).unwrap(), "a");
  unsafe { omapp_terminal_control(test.0, IMAGES, 1.) };
  test.feed("\x1bPq~~\x1b\\");
  assert_eq!(placed(&test).len(), 1);
}

#[test]
fn the_app_answers_for_kitty_files() {
  let test = Test::new(20, 4);
  let answer = |id: u32, kind: u32, data: &[u8]| unsafe {
    omapp_terminal_file(test.0, id, kind, data.as_ptr(), data.len());
  };
  let path = std::env::temp_dir().join(format!("omapp-image-{}", std::process::id()));
  std::fs::write(&path, [1, 2, 3, 4]).unwrap();
  let mut name = Vec::new();
  images::encode(path.to_str().unwrap().as_bytes(), &mut name);
  let name = String::from_utf8(name).unwrap();
  let file = |id: u32| format!("\x1b_Ga=T,t=f,f=32,s=1,v=1,i={id},S=4,O=0;{name}\x1b\\");
  // Without an app that answers, no file is read.
  test.feed(&file(1));
  assert!(test.poll().contains("EINVAL"));
  assert_eq!(placed(&test).len(), 0);
  unsafe { omapp_terminal_control(test.0, FILES, 1.) };
  // The output waits for each answer.
  test.feed(&format!("a{}b{}c{}d", file(2), file(3), file(4)));
  let events = test.poll();
  assert!(
    events.contains("[\"file\",1,\"file\",") && events.contains(",0,4]"),
    "{events}"
  );
  assert_eq!(test.text(false).unwrap(), "a");
  answer(9, REFUSE, b"");
  assert_eq!(test.text(false).unwrap(), "a");
  answer(1, REFUSE, b"");
  let events = test.poll();
  assert!(
    events.contains("i=2;EINVAL") && events.contains("[\"file\",2,"),
    "{events}"
  );
  assert_eq!(test.text(false).unwrap(), "ab");
  answer(2, BYTES, &[5, 6, 7, 8]);
  assert!(test.poll().contains("i=3;OK"));
  answer(3, READ, b"");
  assert!(test.poll().contains("i=4;OK"));
  assert!(test.text(false).unwrap().ends_with('d'));
  let mut found = placed(&test);
  found.sort_by_key(|at| at.id);
  let pixels: Vec<_> = found.iter().map(|at| image(&test, at).unwrap().1).collect();
  assert_eq!(pixels, [[7, 6, 5, 8], [3, 2, 1, 4]]);
  // A large PNG file decodes on another thread, and the output after it waits.
  test.feed(&format!(
    "\x1b[2J\x1b[H\x1b_Ga=T,t=t,f=100,i=5;{name}\x1b\\"
  ));
  test.feed("end");
  assert!(test.poll().contains("\"temporary-file\""));
  answer(4, BYTES, &[0; 70000]);
  for _ in 0..500 {
    if test.text(false).unwrap().contains("end") {
      break;
    }
    std::thread::sleep(Duration::from_millis(2));
  }
  assert_eq!(test.text(false).unwrap(), " end");
  assert_eq!(
    image(&test, &placed(&test)[0]),
    Some(([1, 1], vec![3, 2, 1, 4]))
  );
  // Old output gets no reply.
  let old = file(7);
  unsafe { omapp_terminal_write(test.0, REPLAY, old.as_ptr(), old.len()) };
  assert!(test.poll().contains("[\"file\",5,"));
  answer(5, BYTES, &[5, 6, 7, 8]);
  assert!(!test.poll().contains("i=7"));
  // An app that stops to answer refuses the file.
  test.feed(&format!("{}!", file(6)));
  unsafe { omapp_terminal_control(test.0, FILES, 0.) };
  assert!(test.poll().contains("i=6;EINVAL"));
  assert!(test.text(false).unwrap().ends_with('!'));
  std::fs::remove_file(path).unwrap();
}

#[test]
#[ignore = "a measurement"]
fn image_speed() {
  // 1000 by 1000 pixels in 256 colors with much noise, as img2sixel writes a photo.
  let mut data = String::from("\"1;1;1000;1000");
  for color in 0..256 {
    data.push_str(&format!(
      "#{color};2;{};{};{}",
      color % 101,
      color * 7 % 101,
      color * 13 % 101
    ));
  }
  for band in 0..167 {
    for pass in 0..32 {
      let _ = write!(data, "#{}", (band * 5 + pass * 7) % 256);
      for x in 0..250 {
        let bits = (x * 7 + pass * 13 + band) % 64;
        if x % 3 == 0 {
          let _ = write!(data, "!2{}", (63 + bits as u8) as char);
        } else {
          data.push((63 + bits as u8) as char);
        }
      }
      data.push('$');
    }
    data.push('-');
  }
  let start = Instant::now();
  let mut sixel = Sixel::new(false);
  sixel.feed(data.as_bytes());
  let size = sixel.finish().unwrap().1;
  eprintln!(
    "Sixel {size:?} of {} KB: {:?}",
    data.len() / 1000,
    start.elapsed()
  );
  let test = Test::new(80, 24);
  let start = Instant::now();
  test.feed(&format!("\x1bPq{data}\x1b\\"));
  eprintln!("Sixel to its place: {:?}", start.elapsed());
  let bytes = vec![9; 8 << 20];
  let mut text = Vec::new();
  images::encode(&bytes, &mut text);
  let start = Instant::now();
  let mut read = Base64::default();
  read.feed(&text);
  eprintln!("Base64 of 8 MB: {:?}", start.elapsed());
  let output =
    "\x1b[38;5;12mword\x1b[0m and \x1b[1mmore\x1b[0m text in a line of output\r\n".repeat(400_000);
  for images in [0., 1., 0., 1.] {
    let test = Test::new(80, 24);
    unsafe { omapp_terminal_control(test.0, IMAGES, images) };
    let start = Instant::now();
    for part in output.as_bytes().chunks(65536) {
      unsafe { omapp_terminal_write(test.0, OUTPUT, part.as_ptr(), part.len()) };
    }
    eprintln!(
      "{} MB of output, images {images}: {:?}",
      output.len() >> 20,
      start.elapsed()
    );
  }
}
