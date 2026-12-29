use crate::bundler;
use anyhow::{Context, Result};
use bbtree::unsync::BBTreeMap;
use notify::{PathOp, Watcher};
use omapp_runtime::{
  bundle::Bundle, dom::Document, engine::LightJs, engine::Role, host::context::JsContext,
};
use serde_json::{Value, json};
use std::{
  cell::RefCell,
  collections::{BTreeMap, BTreeSet, HashMap},
  io::{BufWriter, PipeWriter, Write},
  path::{Path, PathBuf},
  process::Command,
  rc::Rc,
  sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
  },
  time::{Duration, Instant},
};

// What wakes the loop of the CLI: a file change, the end of the app, Ctrl+C, or a sent bundle.
enum Wake {
  Watch(notify::Result<notify::Event>),
  Exit,
  Stop,
  // The writer of this launch sent the bundle.
  Sent(u64),
}

#[derive(Default)]
pub struct Dev {
  pub perf_hub: bool,
  pub mcp_port: u16,
}

pub fn run(
  entry: &Path,
  runtime: &Path,
  rust: Option<&Path>,
  dev: Option<Dev>,
  hidden: bool,
  args: &[String],
) -> Result<i32> {
  let watch = dev.is_some();
  let as_node = rust.is_none()
    && std::env::var_os("ELECTRON_RUN_AS_NODE")
      .is_some_and(|value| !value.is_empty() && value != "0");
  let production = !watch;
  let perf_hub = dev.as_ref().is_some_and(|dev| dev.perf_hub);
  let mcp = dev.map(|dev| dev.mcp_port);
  let root = rust
    .or_else(|| entry.parent())
    .context("Missing project directory")?;
  // The app path and the working directory, also when the entry is in a folder like src.
  let project = root
    .ancestors()
    .find(|folder| folder.join("package.json").is_file())
    .unwrap_or(root);
  let runtime = runtime.canonicalize().context(
    "Cannot find the runtime. Build the workspace or set OMAPP_RUNTIME to an executable",
  )?;
  let mut files = Rc::new(RefCell::new(BTreeSet::new()));
  let mut cache = bundler::Cache::persistent();
  if watch {
    cache.dev_maps = Some(tempfile::NamedTempFile::new()?);
  }
  let cache = Some(Rc::new(cache));
  let started = Instant::now();
  let compile = |files: Rc<RefCell<BTreeSet<PathBuf>>>| {
    if rust.is_some() {
      files.borrow_mut().extend([
        entry.to_owned(),
        root.join("Cargo.toml"),
        root.join("Cargo.lock"),
      ]);
    }
    bundler::compile_with_options(
      entry,
      bundler::Realm::Main,
      None,
      files,
      bundler::Options {
        production,
        as_node,
        cache: cache.clone(),
        ..Default::default()
      },
    )
  };
  let build = || match rust {
    Some(root) => crate::rust::build(root, entry, production),
    None => Ok(runtime.clone()),
  };
  let mut binary = None;
  let mut bundle = match compile(files.clone()).and_then(|bundle| Ok((build()?, bundle))) {
    Ok((path, bundle)) => {
      println!(
        "omapp: compiled {} bytes in {} ms",
        bundle.values().map(String::len).sum::<usize>(),
        started.elapsed().as_millis()
      );
      binary = Some(path);
      Some(bundle)
    }
    Err(error) if watch => {
      eprintln!("omapp: {error:#}");
      println!("omapp: waiting for changes");
      None
    }
    Err(error) => return Err(error),
  };
  let mut validator = None;
  let stop = Arc::new(AtomicBool::new(false));
  let signal = stop.clone();
  let (tx, rx) = std::sync::mpsc::channel();
  let wake = tx.clone();
  ctrlc::set_handler(move || {
    signal.store(true, Ordering::Relaxed);
    let _ = wake.send(Wake::Stop);
  })?;
  // An FSEvents stream takes at most 4096 folders, so a large app has more than one watcher.
  const WATCHER_FOLDERS: usize = 4096;
  let mut watchers = Vec::<notify::RecommendedWatcher>::new();
  // The watched folders and the watcher of each.
  let mut watched = BTreeMap::<PathBuf, usize>::new();
  let mut child = None;
  let mut writer = None;
  let mut input: Option<PipeWriter> = None;
  let mut running: Option<BBTreeMap<String, String>> = None;
  // The variables of the `.env` files that the app started with. The real environment wins.
  let mut env = BTreeMap::new();
  // Whether the running app got an update line.
  let mut updated = false;
  let children = bundle
    .as_ref()
    .is_some_and(|files| files.contains_key("processes.json"));
  // A private folder (0700), so no other user can read the bundle or the devtools token, or plant a link. Drop
  // removes it.
  let dev_folder = (watch || as_node || children)
    .then(|| {
      #[cfg(unix)]
      return tempfile::Builder::new()
        .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
        .tempdir();
      #[cfg(not(unix))]
      tempfile::Builder::new().tempdir()
    })
    .transpose()?;
  let dev_bundle = dev_folder
    .as_ref()
    .filter(|_| rust.is_none())
    .map(|folder| folder.path().join("bundle.json"));
  let result = (|| -> Result<i32> {
    let mut fresh = true;
    let mut failed = bundle.is_none();
    // Counts the launches of the app, and whether the writer of the last one sent its bundle.
    let (mut launches, mut delivered) = (0, false);
    let mut changed: Option<Instant> = None;
    // Asset and addon bytes are not in the bundle text.
    let (mut asset, mut addon) = (false, false);
    loop {
      if stop.load(Ordering::Relaxed) {
        return Ok(130);
      }
      if fresh {
        fresh = false;
        if watch {
          let mut directories: BTreeSet<_> = files
            .borrow()
            .iter()
            .filter_map(|path| path.parent())
            .filter_map(|path| path.ancestors().find(|path| path.is_dir()))
            .map(Path::to_owned)
            .collect();
          let src = root.join("src");
          if rust.is_some() && src.is_dir() {
            directories.insert(src.clone());
          }
          let mut changes: Vec<Vec<PathOp>> = watchers.iter().map(|_| Vec::new()).collect();
          let mut counts = vec![0; watchers.len()];
          watched.retain(|path, index| {
            let keep = directories.remove(path);
            if keep {
              counts[*index] += 1;
            } else {
              changes[*index].push(PathOp::unwatch(path));
            }
            keep
          });
          for path in directories {
            let index = match counts.iter().position(|count| *count < WATCHER_FOLDERS) {
              Some(index) => index,
              None => {
                let tx = tx.clone();
                watchers.push(notify::recommended_watcher(move |event| {
                  let _ = tx.send(Wake::Watch(event));
                })?);
                changes.push(Vec::new());
                counts.push(0);
                counts.len() - 1
              }
            };
            counts[index] += 1;
            changes[index].push(if rust.is_some() && path == src {
              PathOp::watch_recursive(&path)
            } else {
              PathOp::watch_non_recursive(&path)
            });
            watched.insert(path, index);
          }
          for (watcher, mut paths) in watchers.iter_mut().zip(changes) {
            if paths.is_empty() {
              continue;
            }
            while let Err(error) = watcher.update_paths(paths) {
              // A removed directory may already have lost its watch.
              if !matches!(error.origin, Some(PathOp::Unwatch(_))) {
                return Err(error.source.into());
              }
              paths = error.remaining;
            }
          }
        }
      }
      if let Some(files) = bundle.take() {
        let mut cmd = Command::new(binary.as_ref().unwrap());
        if let Some(maps) = cache.as_ref().and_then(|cache| cache.dev_maps.as_ref()) {
          cmd.env("OMAPP_DEV_MAPS", maps.path());
        }
        // The bundle and its updates go on their own pipe, so the app reads the terminal on stdin.
        let (reader, sender) = std::io::pipe()?;
        // Keep the number of the pipe: a descriptor that the CLI inherited, like a Node IPC channel, stays.
        #[cfg(unix)]
        let fd = {
          use std::os::{fd::AsRawFd, unix::process::CommandExt};
          let fd = reader.as_raw_fd();
          unsafe {
            cmd.pre_exec(move || {
              if libc::fcntl(fd, libc::F_SETFD, 0) < 0 {
                return Err(std::io::Error::last_os_error());
              }
              Ok(())
            });
          }
          fd
        };
        #[cfg(windows)]
        let fd = {
          use std::os::windows::io::AsRawHandle;
          use windows::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation};
          let handle = reader.as_raw_handle();
          unsafe {
            SetHandleInformation(HANDLE(handle), HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT)?
          };
          handle as usize
        };
        if rust.is_some() {
          cmd
            .env("OMAPP_RUST_BUNDLE_FD", fd.to_string())
            .env("OMAPP_RUST_LIBRARIES", &runtime)
            .env_remove("OMAPP_RUST_HEADLESS")
            .env_remove("OMAPP_RUST_PERF_HUB")
            .env_remove("OMAPP_RUST_MCP_PORT");
          if hidden {
            cmd.env("OMAPP_RUST_HEADLESS", "1");
          }
          if perf_hub {
            cmd.env("OMAPP_RUST_PERF_HUB", "1");
          }
          if let Some(port) = mcp {
            cmd.env("OMAPP_RUST_MCP_PORT", port.to_string());
          }
        } else if as_node {
          write_dev_bundle(dev_bundle.as_ref().unwrap(), &files, true, production)?;
          cmd.arg("app.js");
        } else {
          cmd
            .arg(format!("--bundle-fd={fd}"))
            .args(hidden.then_some("--headless"))
            .args(perf_hub.then_some("--perf-hub"))
            .args(mcp.map(|port| format!("--devtools-mcp={port}")))
            .arg("--")
            .arg(entry);
        }
        // The runtime keeps the port and the token of the devtools server here, for the next start.
        if let Some(folder) = dev_folder.as_ref().filter(|_| watch && !as_node) {
          cmd.env("OMAPP_DEVTOOLS_MCP_FILE", folder.path().join("devtools"));
        }
        // Set MallocSpaceEfficient before launch to avoid the runtime's 10 ms restart.
        #[cfg(target_os = "macos")]
        cmd.env("MallocSpaceEfficient", "1");
        if let Some(path) = &dev_bundle {
          cmd.env("OMAPP_DEV_BUNDLE", path);
        } else {
          cmd.env_remove("OMAPP_DEV_BUNDLE");
        }
        env = bundler::env_files(root, production).0;
        cmd.envs(
          env
            .iter()
            .filter(|(key, _)| std::env::var_os(key).is_none()),
        );
        cmd.env("NODE_ENV", bundler::mode(production));
        // As with Electron, a script run as Node.js keeps the working directory of the caller.
        if !as_node {
          cmd.current_dir(project);
        }
        if mcp.is_some() && !as_node {
          let start = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
          cmd.env("OMAPP_DEVTOOLS_START_US", start.as_micros().to_string());
        }
        let app = App::spawn(cmd.args(args))?;
        app.on_exit(tx.clone());
        child = Some(app);
        drop(reader);
        let dev_bundle = dev_bundle.clone();
        running = watch.then(|| files.clone());
        updated = false;
        let sent = tx.clone();
        launches += 1;
        delivered = false;
        let launch = launches;
        writer = (!as_node)
          .then(|| {
            std::thread::Builder::new()
              .name("omapp-bundle".into())
              .spawn(move || -> Result<PipeWriter> {
                let result = (|| {
                  // ELECTRON_RUN_AS_NODE reads script chunks from this file.
                  if let Some(path) = &dev_bundle {
                    write_dev_bundle(path, &files, false, production)?;
                  }
                  let bundle = Bundle {
                    production,
                    files,
                    ..Default::default()
                  };
                  let mut sender = BufWriter::new(sender);
                  serde_json::to_writer(&mut sender, &bundle)?;
                  sender.write_all(b"\n")?;
                  Ok(sender.into_inner()?)
                })();
                let _ = sent.send(Wake::Sent(launch));
                result
              })
          })
          .transpose()?;
        if watch {
          println!("omapp: watching {} and its imports", entry.display());
        }
      }
      if writer
        .as_ref()
        .is_some_and(|writer| delivered || writer.is_finished())
      {
        delivered = false;
        let sent = writer
          .take()
          .unwrap()
          .join()
          .unwrap_or_else(|_| Err(anyhow::anyhow!("Bundle writer panicked")))
          .context("Cannot send the app bundle to the runtime");
        // While watching, an app that ends before it reads the bundle is reported below, and the
        // next change starts it again.
        input = if watch {
          sent.ok()
        } else {
          sent?;
          None
        };
      }
      if let Some(app) = &mut child
        && let Some(status) = app.process.try_wait()?
      {
        child.take().unwrap().end();
        // Ctrl+C goes to the app, which owns the terminal, so its end by SIGINT ends the run.
        #[cfg(unix)]
        if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status)
          && (!watch || signal == libc::SIGINT)
        {
          return Ok(128 + signal);
        }
        if !watch {
          return Ok(status.code().unwrap_or(1));
        }
        // The runtime stops with 75 when an update does not fit its files. A changed Rust main builds again first.
        if updated && status.code() == Some(75) && running.is_some() && binary.is_some() {
          println!("omapp: the app could not apply an update; restarting it with the whole bundle");
          if let Some(writer) = writer.take() {
            let _ = writer.join();
          }
          bundle = running.take();
          continue;
        }
        println!("omapp: App exited with {status}; waiting for changes");
      }
      // The app has its bundle or update, so the module cache goes to the disk now.
      if let Some(cache) = &cache
        && writer.is_none()
      {
        cache.flush();
      }
      // Wait for the next change, or for the end of the wait of a change before its build.
      let next = match changed {
        Some(time) => rx.recv_timeout(Duration::from_millis(150).saturating_sub(time.elapsed())),
        None => rx
          .recv()
          .map_err(|_| std::sync::mpsc::RecvTimeoutError::Disconnected),
      };
      match next {
        Ok(Wake::Watch(Ok(event))) if !matches!(event.kind, notify::EventKind::Access(_)) => {
          for path in &event.paths {
            if !path.exists() {
              watched.retain(|directory, _| !directory.starts_with(path));
            }
          }
          let files = files.borrow();
          // A new or removed file can change how imports resolve. Saves that replace a file of the build by a
          // rename can't, so they keep the resolutions.
          if let Some(cache) = &cache
            && event.paths.iter().any(|path| {
              path.ends_with("package.json")
                || path.ends_with("tsconfig.json")
                || cache.tsconfigs.borrow().contains(path)
                || !matches!(
                  event.kind,
                  notify::EventKind::Modify(
                    notify::event::ModifyKind::Data(_) | notify::event::ModifyKind::Metadata(_)
                  )
                ) && !(files.contains(path) && path.is_file())
            })
          {
            cache.resolutions.borrow_mut().clear();
          }
          for path in event.paths.iter().filter(|path| files.contains(*path)) {
            let extension = path.extension().unwrap_or_default();
            addon |= extension == "node";
            asset |= bundler::is_asset(extension);
          }
          let cargo = |path: &PathBuf| {
            rust.is_some()
              && (path.extension().is_some_and(|e| e == "rs")
                || path.ends_with("Cargo.toml")
                || path.ends_with("Cargo.lock"))
          };
          // A file of no build that gets new content, like a log, starts no build.
          let data = matches!(
            event.kind,
            notify::EventKind::Modify(
              notify::event::ModifyKind::Data(_) | notify::event::ModifyKind::Metadata(_)
            )
          );
          if event.paths.iter().any(|path| {
            cargo(path)
              || files
                .range(path.clone()..)
                .next()
                .is_some_and(|file| file.starts_with(path))
              || failed
              // A new file in a folder that a glob, the public folder or Tailwind reads.
              || path
                .parent()
                .is_some_and(|folder| files.contains(&folder.join("*")))
                && !data
          }) {
            changed = Some(Instant::now());
            fresh = true;
          }
          if event.paths.iter().any(cargo) {
            binary = None;
          }
        }
        Ok(Wake::Watch(Err(error))) => eprintln!("omapp: watch error: {error}"),
        Ok(Wake::Sent(launch)) => delivered = launch == launches,
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Ok(0),
        _ => {}
      }
      if changed.is_some_and(|time| time.elapsed() >= Duration::from_millis(150)) {
        changed = None;
        fresh = true;
        let next_files = Rc::default();
        let rebuild = Instant::now();
        // Main keeps its code. Only page code can change without a restart.
        let restart = |next: &BBTreeMap<String, String>| {
          addon
            || child.is_none()
            || binary.is_none()
            || bundler::env_files(root, production).0 != env
            || running.as_ref().is_none_or(|running| {
              let chunks: BTreeSet<_> = reach(running, "app.js")
                .into_iter()
                .chain(reach(next, "app.js"))
                .collect();
              !main_files(running, &chunks).eq(main_files(next, &chunks))
            })
        };
        let rebuilt = compile(Rc::clone(&next_files)).and_then(|bundle| {
          let restart = restart(&bundle);
          if rust.is_none() && restart {
            if validator.is_none() {
              validator = Some(JsContext::new(LightJs::load()?, Rc::default(), Role::Main)?);
            }
            validator.as_ref().unwrap().validate_bundle(&bundle)?;
          }
          Ok((bundle, restart))
        });
        match rebuilt {
          Ok((next, restart)) => {
            files = next_files;
            failed = false;
            let (assets, _) = (std::mem::take(&mut asset), std::mem::take(&mut addon));
            if !restart && let Some(old) = &running {
              let (patch, pages) = update(old, &next, assets);
              let chunks = headless(&next);
              if let Some(path) = &dev_bundle
                && !main_files(old, &chunks).eq(main_files(&next, &chunks))
                && let Err(error) = write_dev_bundle(path, &next, false, production)
              {
                eprintln!("omapp: {error:#}");
              }
              if pages.is_empty() {
                continue;
              }
              if let Some(writer) = writer.take() {
                input = writer.join().ok().and_then(Result::ok);
              }
              let line = serde_json::json!({"files": patch, "pages": pages});
              let sent = input.as_mut().is_some_and(|input| {
                let mut input = BufWriter::new(input);
                serde_json::to_writer(&mut input, &line).is_ok()
                  && input.write_all(b"\n").and_then(|()| input.flush()).is_ok()
              });
              if sent {
                running = Some(next);
                updated = true;
                println!(
                  "omapp: {} {} page(s) in {} ms",
                  if pages.values().all(serde_json::Value::is_array) {
                    "updated the styles of"
                  } else {
                    "updated"
                  },
                  pages.len(),
                  rebuild.elapsed().as_millis()
                );
                continue;
              }
            }
            match binary.take().map_or_else(build, Ok) {
              Ok(path) => {
                binary = Some(path);
                if let Some(app) = child.take() {
                  app.end();
                }
                if let Some(writer) = writer.take() {
                  let _ = writer.join();
                }
                bundle = Some(next);
                println!("omapp: restarted in {} ms", rebuild.elapsed().as_millis());
              }
              Err(error) => {
                failed = true;
                eprintln!("omapp: {error:#}");
              }
            }
          }
          Err(error) => {
            files
              .borrow_mut()
              .extend(std::mem::take(&mut *next_files.borrow_mut()));
            failed = true;
            eprintln!("omapp: {error:#}");
          }
        }
      }
    }
  })();
  if let Some(app) = child {
    app.end();
  }
  if let Some(writer) = writer {
    let _ = writer.join();
  }
  drop(dev_folder);
  result
}

// The app runs in a process group of its own, or a job object on Windows, so its end also ends the processes that
// it started.
struct App {
  process: std::process::Child,
  // The app took the terminal from the CLI, as a shell gives it to its foreground job.
  #[cfg(unix)]
  foreground: bool,
  #[cfg(windows)]
  job: windows::Win32::Foundation::HANDLE,
}

impl App {
  fn spawn(cmd: &mut Command) -> Result<Self> {
    #[cfg(unix)]
    let foreground = unsafe { libc::isatty(0) == 1 && libc::tcgetpgrp(0) == libc::getpgrp() };
    // Both sides take the terminal, as a shell does, so the app never reads it as a background job.
    #[cfg(unix)]
    unsafe {
      use std::os::unix::process::CommandExt;
      cmd.process_group(0).pre_exec(move || {
        if foreground {
          let mut ttou: libc::sigset_t = std::mem::zeroed();
          libc::sigemptyset(&mut ttou);
          libc::sigaddset(&mut ttou, libc::SIGTTOU);
          libc::sigprocmask(libc::SIG_BLOCK, &ttou, std::ptr::null_mut());
          libc::tcsetpgrp(0, libc::getpid());
          libc::sigprocmask(libc::SIG_UNBLOCK, &ttou, std::ptr::null_mut());
        }
        Ok(())
      });
    }
    let process = cmd.spawn()?;
    // The app took the terminal in `pre_exec`, so the CLI is in the background here and blocks SIGTTOU.
    #[cfg(unix)]
    if foreground {
      let pid = process.id() as i32;
      unsafe {
        let mut ttou: libc::sigset_t = std::mem::zeroed();
        let mut old = ttou;
        libc::sigemptyset(&mut ttou);
        libc::sigaddset(&mut ttou, libc::SIGTTOU);
        libc::pthread_sigmask(libc::SIG_BLOCK, &ttou, &mut old);
        libc::setpgid(pid, pid);
        libc::tcsetpgrp(0, pid);
        libc::pthread_sigmask(libc::SIG_SETMASK, &old, std::ptr::null_mut());
      }
    }
    #[cfg(windows)]
    let job = unsafe {
      use std::os::windows::io::AsRawHandle;
      use windows::Win32::{Foundation::HANDLE, System::JobObjects::*};
      let job = CreateJobObjectW(None, windows::core::PCWSTR::null())?;
      let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
      limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
      SetInformationJobObject(
        job,
        JobObjectExtendedLimitInformation,
        (&raw const limits).cast(),
        size_of_val(&limits) as u32,
      )?;
      AssignProcessToJobObject(job, HANDLE(process.as_raw_handle()))?;
      job
    };
    Ok(Self {
      process,
      #[cfg(unix)]
      foreground,
      #[cfg(windows)]
      job,
    })
  }

  // Wakes the loop when the app ends. The wait does not reap the app, so `try_wait` still gets its status.
  // When the app stops, as with Ctrl+Z, the CLI stops too, so the shell sees the job stop. It continues the app
  // when the shell continues it.
  fn on_exit(&self, wake: std::sync::mpsc::Sender<Wake>) {
    let pid = self.process.id();
    #[cfg(unix)]
    let foreground = self.foreground;
    let _ = std::thread::Builder::new()
      .name("omapp-app-wait".into())
      .spawn(move || {
        #[cfg(unix)]
        unsafe {
          let mut info: libc::siginfo_t = std::mem::zeroed();
          while libc::waitid(
            libc::P_PID,
            pid as libc::id_t,
            &mut info,
            libc::WEXITED | libc::WSTOPPED | libc::WNOWAIT,
          ) == 0
            && info.si_code == libc::CLD_STOPPED
          {
            libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, libc::WSTOPPED);
            let mut ttou: libc::sigset_t = std::mem::zeroed();
            let mut old = ttou;
            libc::sigemptyset(&mut ttou);
            libc::sigaddset(&mut ttou, libc::SIGTTOU);
            libc::pthread_sigmask(libc::SIG_BLOCK, &ttou, &mut old);
            if foreground {
              libc::tcsetpgrp(0, libc::getpgrp());
            }
            libc::kill(libc::getpid(), libc::SIGTSTP);
            // After `bg` the shell keeps the terminal.
            if foreground && libc::tcgetpgrp(0) == libc::getpgrp() {
              libc::tcsetpgrp(0, pid as i32);
            }
            libc::pthread_sigmask(libc::SIG_SETMASK, &old, std::ptr::null_mut());
            libc::kill(-(pid as i32), libc::SIGCONT);
          }
        }
        #[cfg(windows)]
        unsafe {
          use windows::Win32::{Foundation::CloseHandle, System::Threading::*};
          if let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(process, INFINITE);
            let _ = CloseHandle(process);
          }
        }
        let _ = wake.send(Wake::Exit);
      });
  }

  // Sends SIGTERM to the group, and SIGKILL to what is left of it after 1 second. On Windows it closes the windows
  // of the app, and the job ends what is left.
  fn end(mut self) {
    #[cfg(unix)]
    unsafe {
      let group = -(self.process.id() as i32);
      libc::kill(group, libc::SIGTERM);
      let deadline = Instant::now() + Duration::from_secs(1);
      while self.process.try_wait().is_ok()
        && libc::kill(group, 0) == 0
        && Instant::now() < deadline
      {
        std::thread::sleep(Duration::from_millis(10));
      }
      libc::kill(group, libc::SIGKILL);
      // The CLI is in the background now, so it takes the terminal back with SIGTTOU blocked.
      if self.foreground {
        let mut ttou: libc::sigset_t = std::mem::zeroed();
        let mut old = ttou;
        libc::sigemptyset(&mut ttou);
        libc::sigaddset(&mut ttou, libc::SIGTTOU);
        libc::pthread_sigmask(libc::SIG_BLOCK, &ttou, &mut old);
        libc::tcsetpgrp(0, libc::getpgrp());
        libc::pthread_sigmask(libc::SIG_SETMASK, &old, std::ptr::null_mut());
      }
    }
    #[cfg(windows)]
    unsafe {
      use windows::Win32::{Foundation::*, UI::WindowsAndMessaging::*};
      unsafe extern "system" fn close(window: HWND, app: LPARAM) -> windows::core::BOOL {
        let mut process = 0;
        unsafe {
          GetWindowThreadProcessId(window, Some(&mut process));
          if process as isize == app.0 && IsWindowVisible(window).as_bool() {
            let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
          }
        }
        true.into()
      }
      let _ = EnumWindows(Some(close), LPARAM(self.process.id() as isize));
      let deadline = Instant::now() + Duration::from_secs(1);
      while matches!(self.process.try_wait(), Ok(None)) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
      }
      let _ = CloseHandle(self.job);
    }
    let _ = self.process.kill();
    let _ = self.process.wait();
  }
}

// The chunks that main and children like `fork()` can run without a window, with what they load.
fn headless(files: &BBTreeMap<String, String>) -> BTreeSet<String> {
  let mut chunks = reach(files, "app.js");
  for name in reach(files, "processes.json") {
    chunks.extend(reach(files, &name));
    chunks.insert(name);
  }
  chunks
}

// Children with ELECTRON_RUN_AS_NODE read their script chunks from this file, so replace it whole.
fn write_dev_bundle(
  path: &Path,
  files: &BBTreeMap<String, String>,
  always: bool,
  production: bool,
) -> Result<()> {
  let chunks = headless(files);
  if chunks.is_empty() && !always {
    return Ok(());
  }
  let bundle = Bundle {
    production,
    files: main_files(files, &chunks)
      .map(|(name, source)| (name.clone(), source.clone()))
      .collect(),
    ..Default::default()
  };
  let temp = path.with_extension("tmp");
  let mut file = BufWriter::new(std::fs::File::create(&temp)?);
  serde_json::to_writer(&mut file, &bundle)?;
  file.flush()?;
  drop(file);
  std::fs::rename(temp, path)?;
  Ok(())
}

// The script chunks that a file loads, also through other chunks.
fn reach(files: &BBTreeMap<String, String>, start: &str) -> BTreeSet<String> {
  reach_with(files, start, &mut HashMap::new())
}

// `links` keeps the chunks that each file names, for the next calls.
fn reach_with(
  files: &BBTreeMap<String, String>,
  start: &str,
  links: &mut HashMap<String, Vec<String>>,
) -> BTreeSet<String> {
  let mut chunks = BTreeSet::new();
  let mut pending = vec![start.to_owned()];
  while let Some(name) = pending.pop() {
    let named = links.entry(name).or_insert_with_key(|name| {
      let source = files.get(name).map_or("", String::as_str);
      source
        .match_indices("script-")
        .filter_map(|(at, _)| {
          let rest = &source[at + 7..];
          let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
          (digits > 0 && rest[digits..].starts_with(".js"))
            .then(|| format!("script-{}.js", &rest[..digits]))
        })
        .collect()
    });
    for chunk in named {
      if chunks.insert(chunk.clone()) {
        pending.push(chunk.clone());
      }
    }
  }
  chunks
}

fn main_files<'a>(
  files: &'a BBTreeMap<String, String>,
  chunks: &'a BTreeSet<String>,
) -> impl Iterator<Item = (&'a String, &'a String)> {
  files.iter().filter(|(name, _)| {
    !name.ends_with(".html")
      && !name.starts_with("sheet-")
      && (!name.starts_with("script-") || chunks.contains(*name))
  })
}

// The length of the same bytes at the start of two texts, or at the end with `back`. Blocks compare fast: one
// module changes in a page chunk of many megabytes.
fn same<'a>(
  a: impl Iterator<Item = &'a [u8]>,
  b: impl Iterator<Item = &'a [u8]>,
  back: bool,
) -> usize {
  let mut count = 0;
  for (a, b) in a.zip(b) {
    if a != b {
      return count
        + if back {
          a.iter()
            .rev()
            .zip(b.iter().rev())
            .take_while(|(a, b)| a == b)
            .count()
        } else {
          a.iter().zip(b).take_while(|(a, b)| a == b).count()
        };
    }
    count += a.len();
  }
  count
}

// The changed files as `[kept start, kept end, new middle, old length]`, or null when removed, and what each page whose
// files changed does: reload, or swap the text of its sheets when only CSS changed.
fn update(
  old: &BBTreeMap<String, String>,
  new: &BBTreeMap<String, String>,
  assets: bool,
) -> (
  serde_json::Map<String, Value>,
  serde_json::Map<String, Value>,
) {
  let mut patch = serde_json::Map::new();
  for name in old
    .keys()
    .chain(new.keys().filter(|name| !old.contains_key(*name)))
  {
    let (a, b) = (old.get(name), new.get(name));
    if a == b {
      continue;
    }
    let Some(b) = b else {
      patch.insert(name.clone(), Value::Null);
      continue;
    };
    let a = a.map_or("", String::as_str);
    let mut start = same(a.as_bytes().chunks(256), b.as_bytes().chunks(256), false);
    while !a.is_char_boundary(start) {
      start -= 1;
    }
    let (rest, other) = (&a.as_bytes()[start..], &b.as_bytes()[start..]);
    let mut end = same(rest.rchunks(256), other.rchunks(256), true);
    while !a.is_char_boundary(a.len() - end) {
      end -= 1;
    }
    patch.insert(
      name.clone(),
      json!([start, end, &b[start..b.len() - end], a.len()]),
    );
  }
  // Pages share chunks, so each file finds its scripts and its sheets once.
  let (mut links_old, mut links_new) = (HashMap::new(), HashMap::new());
  let mut found = HashMap::new();
  let sheets_of = |name: &String| -> Option<Vec<Value>> {
    let mut sheets = Vec::new();
    let (a, b) = (old.get(name)?, new.get(name)?);
    if name.starts_with("sheet-") {
      sheets.push(json!([name, b]));
      Some(sheets)
    } else if name.ends_with(".html") {
      let (mut a, mut b) = (Document::parse(a), Document::parse(b));
      if a.nodes.len() != b.nodes.len() {
        return None;
      }
      for id in 0..b.nodes.len() {
        let (key, old, new) = if b.nodes[id].tag == "link" {
          let key = omapp_runtime::bundle::LINK_SHEET;
          (
            id,
            a.nodes[id].attrs.remove(key),
            b.nodes[id].attrs.remove(key),
          )
        } else if let Some(parent) = b.nodes[id].parent
          && b.nodes[parent].tag == "style"
          && b.nodes[id].tag == "#text"
        {
          let take = |node: &mut omapp_runtime::dom::Node| Some(std::mem::take(&mut node.text));
          (parent, take(&mut a.nodes[id]), take(&mut b.nodes[id]))
        } else {
          continue;
        };
        if old != new {
          sheets.push(json!([key, new]));
        }
      }
      (a.serialize(0) == b.serialize(0)).then_some(sheets)
    } else {
      let sheet = |line: &str| {
        let module: Value =
          serde_json::from_str(line.strip_prefix("$omappDefine(")?.strip_suffix(");")?).ok()?;
        // Code that reads the text of the module keeps the old text, so the page reloads.
        let id = &module["id"];
        if [
          format!("{{\"id\":{id},\"local\":\""),
          format!("$omappImport({id})"),
          format!("$omappRequire({id})"),
        ]
        .iter()
        .any(|mark| b.contains(mark.as_str()))
        {
          return None;
        }
        serde_json::from_str::<[Value; 2]>(
          module["code"]
            .as_str()?
            .strip_prefix("const $omappDefault=$omappImport.style(")?
            .strip_suffix(");")?,
        )
        .ok()
      };
      let (a, b) = (a.split('\n'), b.split('\n'));
      if a.clone().count() != b.clone().count() {
        return None;
      }
      for (a, b) in a.zip(b).filter(|(a, b)| a != b) {
        let ([file, _], [key, text]) = (sheet(a)?, sheet(b)?);
        if file != key {
          return None;
        }
        sheets.push(json!([key, text]));
      }
      Some(sheets)
    }
  };
  let mut pages = serde_json::Map::new();
  for page in new.keys().filter(|name| name.ends_with(".html")) {
    let mut files = reach_with(old, page, &mut links_old);
    files.extend(reach_with(new, page, &mut links_new));
    files.insert(page.clone());
    // Any page can load a `<link>` sheet that a page script names.
    files.extend(
      patch
        .keys()
        .filter(|name| name.starts_with("sheet-"))
        .cloned(),
    );
    if !assets && !files.iter().any(|name| patch.contains_key(name)) {
      continue;
    }
    let sheets = (!assets)
      .then(|| {
        files
          .iter()
          .filter(|name| patch.contains_key(*name))
          .try_fold(Vec::new(), |mut sheets, name| {
            let found = found.entry(name.clone()).or_insert_with(|| sheets_of(name));
            sheets.extend(found.as_ref()?.iter().cloned());
            Some(sheets)
          })
      })
      .flatten();
    pages.insert(
      page.clone(),
      sheets.map_or_else(|| "reload".into(), Value::from),
    );
  }
  (patch, pages)
}
