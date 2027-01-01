use anyhow::{Context, Result, bail, ensure};
use portable_pty::{CommandBuilder, MasterPty, PtySize};
use serde_json::{Value, json};
use std::{
  collections::HashMap,
  io::Write,
  sync::mpsc,
  time::{Duration, Instant},
};

// Like node-pty, an exit waits this long for the last output.
const EXIT_WAIT: Duration = Duration::from_millis(200);
const BATCH: usize = 64;

struct Session {
  master: Option<Box<dyn MasterPty + Send>>,
  #[cfg(unix)]
  stop: Option<std::io::PipeWriter>,
  child: Option<Box<dyn portable_pty::Child + Send + Sync>>,
  input: mpsc::Sender<Vec<u8>>,
  events: mpsc::Receiver<Vec<u8>>,
  pending: Vec<u8>,
  // Data events carry bytes, not text.
  raw: bool,
  // Output stays in the channel, which stops the reader thread and then the program.
  paused: bool,
  eof: bool,
  exit: Exit,
}

enum Exit {
  Running,
  // The exit event that waits for the output, and its deadline.
  Waiting(Value, Instant),
  Reported,
}

fn output(
  master: &dyn MasterPty,
  #[cfg(unix)] stopped: std::io::PipeReader,
) -> Result<mpsc::Receiver<Vec<u8>>> {
  #[cfg(unix)]
  let mut reader = {
    use std::os::fd::BorrowedFd;
    let fd = master.as_raw_fd().context("Missing PTY descriptor")?;
    // The master owns fd while we duplicate it for the reader thread.
    std::fs::File::from(unsafe { BorrowedFd::borrow_raw(fd) }.try_clone_to_owned()?)
  };
  #[cfg(windows)]
  let mut reader = master.try_clone_reader()?;
  let (tx, events) = mpsc::sync_channel(32);
  let wake = crate::engine::Waker::current();
  std::thread::Builder::new()
    .name("omapp-pty-read".into())
    .spawn(move || {
      let mut bytes = [0; 16384];
      #[cfg(unix)]
      let mut remaining = BATCH;
      loop {
        #[cfg(unix)]
        {
          use std::os::fd::AsRawFd;
          let mut fds = [reader.as_raw_fd(), stopped.as_raw_fd()].map(|fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
          });
          if unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) } < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
              continue;
            }
            break;
          }
          // Drain ready output after exit, but a background writer cannot keep us here forever.
          if fds[1].revents != 0 {
            if fds[0].revents & libc::POLLIN == 0 || remaining == 0 {
              break;
            }
            remaining -= 1;
          }
        }
        match std::io::Read::read(&mut reader, &mut bytes) {
          Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
          Ok(0) | Err(_) => break,
          Ok(n) => {
            if tx.send(bytes[..n].to_vec()).is_err() {
              return;
            }
            wake.wake();
          }
        }
      }
      drop(tx);
      wake.wake();
    })?;
  Ok(events)
}

#[cfg(all(test, unix))]
mod tests {
  use super::*;

  fn shell() -> State {
    let mut state = State::default();
    state
      .call(
        "spawn",
        &json!(["/bin/sh", ["-c", "exit 7"], {"cols": 80, "rows": 24}]),
      )
      .unwrap();
    state
  }

  fn until(state: &mut State, kind: &str) -> Vec<Value> {
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut events = Vec::new();
    loop {
      let batch = state.call("poll", &json!([])).unwrap();
      events.extend_from_slice(batch.as_array().unwrap());
      if events.iter().any(|event| event["type"] == kind) {
        return events;
      }
      assert!(Instant::now() < deadline, "No {kind} after {events:?}");
      std::thread::sleep(Duration::from_millis(5));
    }
  }

  #[test]
  fn exit_closes_the_terminal_even_if_a_writer_keeps_it_open() {
    use std::os::unix::fs::OpenOptionsExt;
    let mut state = shell();
    // Keep a second PTY open. On macOS the shell can revoke its own slave when it exits.
    let pair = portable_pty::native_pty_system()
      .openpty(PtySize::default())
      .unwrap();
    let mut writer = std::fs::File::options()
      .write(true)
      .custom_flags(libc::O_NOCTTY)
      .open(pair.master.tty_name().unwrap())
      .unwrap();
    let session = state.sessions.get_mut(&1).unwrap();
    let (stopped, stop) = std::io::pipe().unwrap();
    session.events = output(&*pair.master, stopped).unwrap();
    session.stop = Some(stop);
    writer.write_all(b"done\xe2\x82").unwrap();
    let start = Instant::now();
    let events = until(&mut state, "close");
    assert!(start.elapsed() >= EXIT_WAIT);
    assert_eq!(
      events
        .iter()
        .filter_map(|e| e["data"].as_str())
        .collect::<String>(),
      "done�"
    );
    assert_eq!(
      events.iter().find(|e| e["type"] == "exit").unwrap()["exitCode"],
      7
    );
    assert_eq!(events.last().unwrap()["type"], "close");
    assert!(state.sessions.is_empty());
  }

  #[test]
  fn paused_output_drains_after_exit_even_when_the_reader_is_still_sending() {
    let mut state = shell();
    let (tx, events) = mpsc::channel();
    state.sessions.get_mut(&1).unwrap().events = events;
    state.call("pause", &json!([1, true])).unwrap();
    for _ in 1..BATCH {
      tx.send(vec![b'x']).unwrap();
    }
    tx.send(vec![0xe2, 0x82]).unwrap();
    let exit = until(&mut state, "exit");
    assert_eq!(exit.len(), 1);
    assert_eq!(exit[0]["exitCode"], 7);
    assert_eq!(state.call("poll", &json!([])).unwrap(), json!([]));
    state.call("pause", &json!([1, false])).unwrap();
    let first = state.call("poll", &json!([])).unwrap();
    assert_eq!(first[0]["data"], "x".repeat(BATCH - 1));
    // An empty queue does not mean EOF. The last byte can still be on the reader thread.
    assert_eq!(state.call("poll", &json!([])).unwrap(), json!([]));
    tx.send(vec![0xac]).unwrap();
    drop(tx);
    let last = until(&mut state, "close");
    assert_eq!(last[0]["data"], "€");
    assert_eq!(last[1]["type"], "close");
    assert!(state.sessions.is_empty());
  }
}
impl Drop for Session {
  fn drop(&mut self) {
    if let Some(mut child) = self
      .child
      .take()
      .filter(|_| matches!(self.exit, Exit::Running))
    {
      // kill() waits up to 200 ms for SIGHUP, so it must not run on the UI thread.
      let _ = std::thread::Builder::new()
        .name("omapp-pty-kill".into())
        .spawn(move || {
          // Never signal a reaped child; its PID may belong to another process.
          if let Ok(None) = child.try_wait()
            && child.kill().is_ok()
          {
            let _ = child.wait();
          }
        });
    }
  }
}

// Like node-pty, an exit has a code and a signal number, and one of them is 0.
fn exit_status(child: &mut dyn portable_pty::Child) -> std::io::Result<Option<(u32, i32)>> {
  #[cfg(unix)]
  if let Some(child) = child.downcast_mut::<std::process::Child>() {
    use std::os::unix::process::ExitStatusExt;
    return Ok(child.try_wait()?.map(|status| {
      (
        status.code().unwrap_or(0) as u32,
        status.signal().unwrap_or(0),
      )
    }));
  }
  Ok(child.try_wait()?.map(|status| (status.exit_code(), 0)))
}

#[cfg(target_os = "macos")]
fn process_name(pid: libc::pid_t) -> Option<String> {
  // `proc_bsdshortinfo`, which the system also gives for processes of other users, like `login`.
  const PROC_PIDT_SHORTBSDINFO: libc::c_int = 13;
  let mut info = [0u8; 64];
  let length = unsafe {
    libc::proc_pidinfo(
      pid,
      PROC_PIDT_SHORTBSDINFO,
      0,
      info.as_mut_ptr().cast(),
      info.len() as libc::c_int,
    )
  };
  let name = info[16..32].split(|byte| *byte == 0).next()?;
  (length == info.len() as libc::c_int && !name.is_empty())
    .then(|| String::from_utf8_lossy(name).into())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn process_name(pid: libc::pid_t) -> Option<String> {
  let command = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
  let name = command.split(|byte| *byte == 0).next()?;
  (!name.is_empty()).then(|| String::from_utf8_lossy(name).into())
}

#[derive(Default)]
pub(crate) struct State {
  next: u64,
  sessions: HashMap<u64, Session>,
}
impl State {
  pub(crate) fn call(&mut self, op: &str, args: &Value) -> Result<Value> {
    let size = |cols: &Value, rows: &Value, width: &Value, height: &Value| -> Result<PtySize> {
      let [cols, rows, width, height] =
        [cols, rows, width, height].map(|value| value.as_f64().unwrap_or(0.) as u64);
      ensure!(
        (1..=65535).contains(&cols) && (1..=65535).contains(&rows),
        "Invalid PTY dimensions"
      );
      Ok(PtySize {
        cols: cols as u16,
        rows: rows as u16,
        pixel_width: width.min(65535) as u16,
        pixel_height: height.min(65535) as u16,
      })
    };
    match op {
      "spawn" => {
        let options = &args[2];
        let pair = portable_pty::native_pty_system().openpty(size(
          &options["cols"],
          &options["rows"],
          &Value::Null,
          &Value::Null,
        )?)?;
        let mut command = CommandBuilder::new(args[0].as_str().context("Expected shell")?);
        for arg in args[1].as_array().context("Expected arguments")? {
          command.arg(arg.as_str().context("Expected argument string")?);
        }
        if let Some(cwd) = options["cwd"].as_str() {
          command.cwd(cwd);
        }
        if let Some(env) = options["env"].as_object() {
          command.env_clear();
          for (k, v) in env {
            command.env(k, v.as_str().context("Expected environment value")?);
          }
        }
        for token in super::LAUNCH_TOKENS {
          if options["env"][token].is_null() {
            command.env_remove(token);
          }
        }
        let child = pair.slave.spawn_command(command)?;
        drop(pair.slave);
        let pid = child.process_id();
        let mut writer = pair.master.take_writer()?;
        #[cfg(unix)]
        let (stopped, stop) = std::io::pipe()?;
        let events = output(
          &*pair.master,
          #[cfg(unix)]
          stopped,
        )?;
        let wake = crate::engine::Waker::current();
        #[cfg(unix)]
        let exit = pid.context("Missing PTY process ID")?;
        #[cfg(windows)]
        let exit = unsafe {
          std::os::windows::io::BorrowedHandle::borrow_raw(
            child
              .as_raw_handle()
              .context("Missing PTY process handle")?,
          )
        }
        .try_clone_to_owned()?;
        crate::node::on_exit(exit, move || wake.wake())?;
        let (input, rx) = mpsc::channel::<Vec<u8>>();
        std::thread::Builder::new()
          .name("omapp-pty-write".into())
          .spawn(move || {
            while let Ok(bytes) = rx.recv() {
              if writer.write_all(&bytes).is_err() {
                break;
              }
            }
          })?;
        #[cfg(unix)]
        let (fd, pty) = (pair.master.as_raw_fd(), pair.master.tty_name());
        #[cfg(not(unix))]
        let (fd, pty) = (0, Option::<std::path::PathBuf>::None);
        self.next += 1;
        self.sessions.insert(
          self.next,
          Session {
            master: Some(pair.master),
            #[cfg(unix)]
            stop: Some(stop),
            child: Some(child),
            input,
            events,
            pending: Vec::new(),
            raw: options["raw"] == true,
            paused: false,
            eof: false,
            exit: Exit::Running,
          },
        );
        Ok(json!({"id":self.next,"pid":pid,"fd":fd,"pty":pty}))
      }
      "poll" => {
        let mut events = Vec::new();
        let mut closed = Vec::new();
        for (&id, session) in &mut self.sessions {
          for batch in 0..if session.paused { 0 } else { BATCH } {
            match session.events.try_recv() {
              Ok(data) => {
                session.pending.extend(data);
                if batch + 1 == BATCH {
                  crate::engine::Waker::current().wake();
                }
              }
              Err(mpsc::TryRecvError::Empty) => break,
              Err(mpsc::TryRecvError::Disconnected) => {
                session.eof = true;
                break;
              }
            }
          }
          let data = &session.pending;
          let mut end = data.len();
          if !session.eof
            && !session.raw
            && let Some(start) = (end.saturating_sub(3)..end)
              .rev()
              .find(|&index| data[index] & 0xC0 != 0x80)
            && start + data[start].leading_ones().max(1) as usize > end
          {
            end = start;
          }
          if end > 0 {
            let rest = session.pending.split_off(end);
            let data = std::mem::replace(&mut session.pending, rest);
            let data = if session.raw {
              crate::engine::payload::write(data)
            } else {
              json!(String::from_utf8_lossy(&data))
            };
            events.push(json!({"id":id,"type":"data","data":data}));
          }
          if matches!(session.exit, Exit::Running)
            && let Some(child) = &mut session.child
            && let Some((code, signal)) = exit_status(child.as_mut())?
          {
            let event = json!({"id":id,"type":"exit","exitCode":code,"signal":signal});
            session.exit = Exit::Waiting(event, Instant::now() + EXIT_WAIT);
            if !session.eof {
              let waker = crate::engine::Waker::current();
              std::thread::Builder::new()
                .name("omapp-pty-exit".into())
                .spawn(move || {
                  std::thread::sleep(EXIT_WAIT);
                  waker.wake();
                })?;
            }
          }
          if matches!(session.exit, Exit::Waiting(_, deadline) if session.eof || Instant::now() >= deadline)
            && let Exit::Waiting(event, _) = std::mem::replace(&mut session.exit, Exit::Reported)
          {
            // A reader blocked on a full channel can still have the last bytes.
            // Ask it to finish, and wait for disconnection even after resume().
            #[cfg(unix)]
            drop(session.stop.take());
            #[cfg(windows)]
            if let Some(console) = session.master.take() {
              // Closing ConPTY can wait for the reader to drain its output.
              std::thread::Builder::new()
                .name("omapp-pty-close".into())
                .spawn(move || drop(console))?;
            }
            events.push(event);
          }
          if matches!(session.exit, Exit::Reported) && session.eof {
            events.push(json!({"id":id,"type":"close"}));
            closed.push(id);
          }
        }
        for id in closed {
          self.sessions.remove(&id);
        }
        Ok(json!(events))
      }
      "write" | "resize" | "kill" | "pause" | "group" | "process" => {
        let session = self
          .sessions
          .get_mut(&args[0].as_u64().context("Expected PTY ID")?)
          .context("PTY is closed")?;
        let master = || session.master.as_ref().context("PTY is closed");
        match op {
          "write" => session.input.send(crate::node::bytes(&args[1])?.to_vec())?,
          "resize" => master()?.resize(size(&args[1], &args[2], &args[3], &args[4])?)?,
          "pause" => {
            session.paused = args[1] == true;
            crate::engine::Waker::current().wake();
          }
          #[cfg(unix)]
          "group" => return Ok(json!(master()?.process_group_leader())),
          #[cfg(unix)]
          "process" => {
            return Ok(json!(
              master()?.process_group_leader().and_then(process_name)
            ));
          }
          #[cfg(not(unix))]
          "group" | "process" => {}
          _ => {
            // Never signal a reaped child; its PID may belong to another process.
            let Some(child) = session
              .child
              .as_mut()
              .filter(|_| matches!(session.exit, Exit::Running))
            else {
              return Ok(Value::Null);
            };
            #[cfg(unix)]
            {
              let name = args[1].as_str().context("Expected signal name")?;
              let (_, signal) = super::SIGNALS
                .iter()
                .find(|(signal, _)| *signal == name)
                .with_context(|| format!("Unknown signal: {name}"))?;
              if let Some(pid) = child.process_id() {
                unsafe { libc::kill(pid as i32, *signal) };
              }
            }
            #[cfg(not(unix))]
            child.kill()?;
          }
        }
        Ok(Value::Null)
      }
      _ => bail!("Unsupported PTY operation: {op}"),
    }
  }
}
