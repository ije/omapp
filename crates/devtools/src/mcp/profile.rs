use super::*;

struct Running {
  started: Instant,
  cpu: f64,
  threads: Vec<Option<u64>>,
  timed: bool,
}

static PROFILE: Mutex<Option<Running>> = Mutex::new(None);

fn cpu_time() -> Result<f64> {
  let usage = desktop_now(std::ptr::null_mut(), "cpu", &Value::Null)?;
  Ok(
    (usage["user"].as_f64().context("Missing user CPU time")?
      + usage["system"]
        .as_f64()
        .context("Missing system CPU time")?)
      / 1000.,
  )
}

fn label(key: Option<u64>) -> String {
  match key {
    None => "Main".into(),
    Some(0) => "Pages".into(),
    Some(window) => format!("Window {window}"),
  }
}

fn collect(threads: &[Option<u64>], args: Value) -> Vec<(Option<u64>, Result<Answer>)> {
  let calls: Vec<_> = threads
    .iter()
    .map(|&key| (key, post("profile", args.clone(), key)))
    .collect();
  let start = Instant::now();
  calls
    .into_iter()
    .map(|(key, call)| {
      let timeout = Duration::from_secs(30).saturating_sub(start.elapsed());
      (key, call.and_then(|call| wait(call, timeout)))
    })
    .collect()
}

pub(super) fn profile(args: &Value) -> Result<Answer> {
  let duration = args
    .get("duration")
    .map(|value| {
      value
        .as_u64()
        .filter(|ms| (1..=60_000).contains(ms))
        .context("Expected a duration of 1 to 60000 ms")
    })
    .transpose()?;
  let action = match (args.get("action"), duration) {
    (Some(value), None) => value.as_str().context("Expected a profile action")?,
    (None, Some(_)) => "start",
    _ => bail!("Pass action start, stop or status, or a duration"),
  };
  for field in ["records", "cpuprofile"] {
    if let Some(value) = args.get(field) {
      ensure!(
        duration.is_some() || action == "stop",
        "Pass {field} with stop or duration"
      );
      ensure!(
        value.as_str().is_some_and(|path| !path.is_empty()),
        "Expected a path for {field}"
      );
    }
  }
  let mut running = lock(&PROFILE);
  match action {
    "status" => {
      let status = match running.as_ref() {
        Some(run) => {
          json!({"running": true, "elapsed": run.started.elapsed().as_millis(), "timed": run.timed})
        }
        None => json!({"running": false}),
      };
      return Ok(status.into());
    }
    "start" => {
      ensure!(running.is_none(), "A profile is already running");
      let mut threads: Vec<_> = lock(&PAGES).keys().map(|key| Some(*key)).collect();
      if !ONE_THREAD.load(Ordering::Acquire) {
        threads.insert(0, None);
      }
      let start = collect(&threads, json!({"action": "start"}))
        .into_iter()
        .try_for_each(|(key, result)| {
          result
            .map(drop)
            .with_context(|| format!("Cannot start profiling {}", label(key)))
        })
        .and_then(|()| desktop_now(std::ptr::null_mut(), "perf", &json!({"on": true})))
        .and_then(|_| cpu_time());
      let cpu = match start {
        Ok(cpu) => cpu,
        Err(error) => {
          let _ = desktop_now(std::ptr::null_mut(), "perf", &json!({"on": false}));
          collect(&threads, json!({"action": "stop"}));
          return Err(error);
        }
      };
      *running = Some(Running {
        started: Instant::now(),
        cpu,
        threads,
        timed: duration.is_some(),
      });
      let Some(ms) = duration else {
        return Ok(
          Value::from("Profiling. Call profile with action stop to get the report.").into(),
        );
      };
      drop(running);
      std::thread::sleep(Duration::from_millis(ms));
      running = lock(&PROFILE);
    }
    "stop" => ensure!(
      !running.as_ref().is_some_and(|run| run.timed),
      "A timed profile is already running"
    ),
    _ => bail!("Unknown profile action: {action}"),
  }
  let Running {
    started,
    cpu,
    threads,
    ..
  } = running.take().context("No profile is running")?;
  let elapsed = started.elapsed().as_secs_f64() * 1000.;
  let end_cpu = cpu_time();
  let disabled = desktop_now(std::ptr::null_mut(), "perf", &json!({"on": false}));
  let folder = args["cpuprofile"].as_str().map(std::path::Path::new);
  let reports = collect(
    &threads,
    json!({"action": "stop", "cpuprofile": folder.is_some()}),
  );
  drop(running);
  disabled?;
  let cpu = end_cpu? - cpu;
  let (mut records, mut names, mut maps) = (Vec::new(), Vec::new(), Vec::new());
  let (mut functions, mut samples) = (HashMap::new(), 0);
  let mut text = String::new();
  for (key, report) in reports {
    let report = match report {
      Ok(report) => report.value,
      Err(error) => {
        text += &format!("{}: {error:#}\n", label(key));
        continue;
      }
    };
    if let Some(error) = report["error"].as_str() {
      text += &format!("{}: {error}\n", label(key));
    }
    samples += report["samples"].as_u64().unwrap_or(0);
    for (label, tree) in report["cpuprofiles"].as_object().into_iter().flatten() {
      let Some(folder) = folder else { break };
      let path = folder.join(format!("{}.cpuprofile", label.replace(' ', "-")));
      match std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&path, tree.to_string())) {
        Ok(()) => text += &format!("Wrote the call tree of {label} to {}\n", path.display()),
        Err(error) => text += &format!("Cannot write {}: {error}\n", path.display()),
      }
    }
    if report["full"] == true {
      text += &format!("Frame times stop after {FRAME_LIMIT} frames of one thread.\n");
    }
    if report["samples_full"] == true {
      text +=
        &format!("JavaScript samples stop after {SAMPLE_LIMIT} stack traces of one thread.\n");
    }
    if let Some(list) = report["names"].as_str().filter(|list| !list.is_empty()) {
      names = list.split(' ').map(str::to_owned).collect();
    }
    for record in report["records"].as_array().into_iter().flatten() {
      let values = record[2].as_array().into_iter().flatten();
      records.push((
        record[0].as_u64().unwrap_or(0),
        record[1] == true,
        values
          .map(|value| value.as_u64().unwrap_or(0))
          .collect::<Vec<_>>(),
      ));
    }
    for (page, list) in report["maps"].as_object().into_iter().flatten() {
      maps.push(format!(
        "Node maps of {page} at the stop, length/capacity: {}\n",
        list.as_str().unwrap_or("")
      ));
    }
    for function in report["functions"].as_array().into_iter().flatten() {
      let entry: &mut (u64, u64) = functions
        .entry(function[0].as_str().unwrap_or("").to_owned())
        .or_default();
      entry.0 += function[1].as_u64().unwrap_or(0);
      entry.1 += function[2].as_u64().unwrap_or(0);
    }
  }
  text.insert_str(
    0,
    &format!(
      "Profiled {elapsed:.0} ms. Process CPU {cpu:.0} ms ({:.1}% of one core).\n",
      cpu / elapsed * 100.
    ),
  );
  if !records.iter().any(|(_, reflow, _)| !reflow) {
    text += "No window drew a frame.\n";
  }
  if let Some(path) = args["records"].as_str() {
    let list: Vec<_> = (records.iter())
      .map(|(window, reflow, values)| json!([window, reflow, values]))
      .collect();
    match std::fs::write(path, json!({"names": names, "records": list}).to_string()) {
      Ok(()) => text += &format!("Wrote {} records to {path}\n", records.len()),
      Err(error) => text += &format!("Cannot write {path}: {error}\n"),
    }
  }
  records.sort_by_key(|(window, reflow, values)| (*window, *reflow, values.first().copied()));
  let ms = |nanos: u64| nanos as f64 / 1e6;
  for group in records.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
    let (window, reflow, count) = (group[0].0, group[0].1, group.len());
    let total = |at: usize| ms(group[at].2.first().copied().unwrap_or(0));
    let average = group
      .iter()
      .map(|(_, _, values)| ms(values.first().copied().unwrap_or(0)))
      .sum::<f64>()
      / count as f64;
    let (p95, max) = (total((count * 95).div_ceil(100) - 1), total(count - 1));
    text += &match reflow {
      false => format!(
        "Window {window}: {count} frames ({:.1} fps). Frame CPU time from the frame start to the GPU submit: avg {average:.2} ms, p95 {p95:.2} ms, max {max:.2} ms.\n",
        count as f64 / elapsed * 1000.
      ),
      true => format!(
        "Window {window}: {count} layouts for scripts outside of frames: avg {average:.2} ms, p95 {p95:.2} ms, max {max:.2} ms.\n"
      ),
    };
    let (mut stages, mut counts, mut timed) = (String::new(), String::new(), 0.);
    for (at, name) in names.iter().enumerate().skip(1) {
      let column = group
        .iter()
        .map(|(_, _, values)| values.get(at).copied().unwrap_or(0));
      let (sum, most) = column.fold((0, 0), |(sum, most), value| (sum + value, most.max(value)));
      if let Some(stage) = name.strip_prefix("ns:") {
        timed += ms(sum);
        stages += &format!(" {stage} {:.2}/{:.2}", ms(sum) / count as f64, ms(most));
      } else if sum > 0 {
        counts += &format!(" {name} {sum}/{:.1}/{most}", sum as f64 / count as f64);
      }
    }
    if timed > 0. {
      text += &format!(
        "  Stages, avg/max ms:{stages} Other {:.2}\n",
        average - timed / count as f64
      );
    }
    if !counts.is_empty() {
      text += &format!("  Counts, sum/avg/max:{counts}\n");
    }
  }
  for line in maps {
    text += &line;
  }
  if samples == 0 {
    text += "No JavaScript samples.";
    return Ok(Value::from(text).into());
  }
  let mut functions: Vec<_> = functions.into_iter().collect();
  functions.sort_unstable_by_key(|(_, counts)| std::cmp::Reverse(*counts));
  text += &format!(
    "JavaScript: {samples} samples, about 1 ms each.\n   self   total  context  function  location\n"
  );
  for (name, (own, total)) in functions.into_iter().take(30) {
    text += &format!("{own:7} {total:7}  {name}\n");
  }
  Ok(Value::from(text).into())
}

// The self time of each native function in the threads with `thread` in their name: on macOS from a run of the
// `sample` command on this process, on Linux from a signal that reads where each thread is, once a millisecond.
pub(super) fn sample(args: &Value) -> Result<String> {
  ensure!(
    cfg!(any(target_os = "macos", target_os = "linux")),
    "The sample tool works on macOS and Linux. On Windows use the Windows Performance Recorder"
  );
  let seconds = args["duration"]
    .as_u64()
    .unwrap_or(3000)
    .clamp(1000, 30_000)
    .div_ceil(1000);
  let thread = args["thread"].as_str().unwrap_or("omapp-render");
  let top = args["top"].as_u64().unwrap_or(30) as usize;
  #[cfg(target_os = "linux")]
  {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    // The program counters that the handler read, and their count.
    const ROOM: usize = 1 << 17;
    static TAKEN: AtomicUsize = AtomicUsize::new(ROOM);
    static PLACES: [AtomicUsize; ROOM] = [const { AtomicUsize::new(0) }; ROOM];
    // Warning: a signal handler, so it only stores.
    extern "C" fn take(_: libc::c_int, _: *mut libc::siginfo_t, context: *mut c_void) {
      // SAFETY: the kernel passes the context of the thread that the signal stopped.
      let context = unsafe { &*context.cast::<libc::ucontext_t>() };
      #[cfg(target_arch = "aarch64")]
      let place = context.uc_mcontext.pc as usize;
      #[cfg(target_arch = "x86_64")]
      let place = context.uc_mcontext.gregs[libc::REG_RIP as usize] as usize;
      if let Some(slot) = PLACES.get(TAKEN.fetch_add(1, Relaxed)) {
        slot.store(place, Relaxed);
      }
    }
    static BUSY: Mutex<()> = Mutex::new(());
    let _one = lock(&BUSY);
    // Threads that a driver started from a render thread have its name, and block signals.
    let takes = |task: &std::path::Path| {
      let read = |file: &str| std::fs::read_to_string(task.join(file)).unwrap_or_default();
      let status = read("status");
      let mask = status.lines().find_map(|line| line.strip_prefix("SigBlk:"));
      let mask = mask.and_then(|mask| u64::from_str_radix(mask.trim(), 16).ok());
      read("comm").contains(thread) && mask.is_some_and(|mask| mask >> (libc::SIGPROF - 1) & 1 == 0)
    };
    let tasks = std::fs::read_dir("/proc/self/task")?;
    let threads: Vec<libc::pid_t> = (tasks.flatten())
      .filter(|task| takes(&task.path()))
      .filter_map(|task| task.file_name().to_str()?.parse().ok())
      .collect();
    ensure!(!threads.is_empty(), "No thread has {thread} in its name");
    // The handler stays for good: a signal that arrives late must not end the process.
    static TAKES: std::sync::Once = std::sync::Once::new();
    // SAFETY: the handler is async-signal-safe.
    TAKES.call_once(|| unsafe {
      let mut action: libc::sigaction = std::mem::zeroed();
      action.sa_sigaction = take as *const () as usize;
      action.sa_flags = libc::SA_SIGINFO | libc::SA_RESTART;
      libc::sigaction(libc::SIGPROF, &action, std::ptr::null_mut());
    });
    TAKEN.store(0, Relaxed);
    let (end, pid) = (
      Instant::now() + Duration::from_secs(seconds),
      std::process::id(),
    );
    while Instant::now() < end {
      for thread in &threads {
        // SAFETY: a signal to a thread of this process, which the handler above takes.
        unsafe { libc::syscall(libc::SYS_tgkill, pid, *thread, libc::SIGPROF) };
      }
      std::thread::sleep(Duration::from_millis(1));
    }
    // The last signals arrive, and later ones find no room.
    std::thread::sleep(Duration::from_millis(20));
    let samples = TAKEN.swap(ROOM, Relaxed).min(ROOM);
    // The places by library, as offsets from its start, which `addr2line` gives names to.
    let mut libraries: HashMap<String, HashMap<usize, (u64, Option<String>)>> = HashMap::new();
    for place in PLACES[..samples].iter().map(|slot| slot.load(Relaxed)) {
      // SAFETY: `dladdr` fills `found` or leaves it zeroed, and its strings live as long as their library.
      let (library, offset, symbol) = unsafe {
        let mut found: libc::Dl_info = std::mem::zeroed();
        libc::dladdr(place as *const c_void, &mut found);
        let text = |text: *const libc::c_char| {
          (!text.is_null()).then(|| {
            std::ffi::CStr::from_ptr(text)
              .to_string_lossy()
              .into_owned()
          })
        };
        let offset = place.wrapping_sub(found.dli_fbase as usize);
        // The nearest exported symbol is far from a function that has no symbol.
        let near = place.wrapping_sub(found.dli_saddr as usize) < 2048;
        let symbol = text(found.dli_sname).filter(|_| near);
        (text(found.dli_fname), offset, symbol)
      };
      let places = libraries.entry(library.unwrap_or_default()).or_default();
      places.entry(offset).or_insert((0, symbol)).0 += 1;
    }
    let mut functions: HashMap<String, u64> = HashMap::new();
    for (library, places) in libraries {
      let offsets: Vec<usize> = places.keys().copied().collect();
      let list = std::env::temp_dir().join(format!("omapp-sample-{}.txt", std::process::id()));
      let lines: String = offsets
        .iter()
        .map(|offset| format!("{offset:#x}\n"))
        .collect();
      // /tmp is shared, so the file is new and private: a link in its place stops the write.
      let _ = std::fs::remove_file(&list);
      let named = std::os::unix::fs::OpenOptionsExt::mode(
        std::fs::OpenOptions::new().write(true).create_new(true),
        0o600,
      )
      .open(&list)
        .and_then(|mut file| std::io::Write::write_all(&mut file, lines.as_bytes()))
        .ok()
        .and_then(|()| {
        // The LLVM tool is about ten times as fast on a debug build.
        ["llvm-addr2line", "addr2line"].iter().find_map(|tool| {
          let mut tool = std::process::Command::new(tool);
          tool.args(["-f", "-C", "-e", &library]);
          tool.stdin(std::fs::File::open(&list).ok()?);
          Some(String::from_utf8_lossy(&tool.output().ok()?.stdout).into_owned())
        })
      });
      let _ = std::fs::remove_file(&list);
      // Two lines for each place: the function, then the file and line.
      let named = named.unwrap_or_default();
      let mut names = named.lines().step_by(2);
      let file = library.rsplit('/').next().unwrap_or_default();
      for offset in offsets {
        let (count, symbol) = &places[&offset];
        let name = names.next().filter(|name| !name.starts_with("??"));
        let symbol = symbol
          .as_ref()
          .map(|name| format!("{:#}", rustc_demangle::demangle(name)));
        let name = name.map(str::to_owned).or(symbol);
        let name = name.unwrap_or_else(|| format!("{offset:#x}"));
        *functions.entry(format!("{name}  (in {file})")).or_default() += count;
      }
    }
    let mut functions: Vec<_> = functions.into_iter().collect();
    functions.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut report = format!(
      "{} threads with {thread} in their name, {samples} samples of 1 ms in {seconds} s. Self time:\n",
      threads.len()
    );
    for (name, count) in functions.into_iter().take(top) {
      report += &format!(
        "{count:7} {:5.1}%  {name}\n",
        count as f64 * 100. / samples.max(1) as f64
      );
    }
    Ok(report)
  }
  #[cfg(not(target_os = "linux"))]
  {
    // Each call has its own file: two clients can sample at the same time.
    static CALLS: AtomicU64 = AtomicU64::new(0);
    let call = CALLS.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("omapp-sample-{}-{call}.txt", std::process::id()));
    let output = std::process::Command::new("/usr/bin/sample")
      .args([
        std::process::id().to_string(),
        seconds.to_string(),
        "1".into(),
      ])
      .arg("-mayDie")
      .arg("-file")
      .arg(&path)
      .output()
      .context("Cannot run /usr/bin/sample")?;
    let text = std::fs::read_to_string(&path);
    let _ = std::fs::remove_file(&path);
    let text = text.with_context(|| String::from_utf8_lossy(&output.stderr).into_owned())?;
    // The call graph has a tree for each thread: a header line with its count and name, then lines with prefixes of
    // ` +!:|` two characters for each level, a count and the frame.
    let (mut on, mut threads, mut samples) = (false, 0, 0);
    let mut nodes: Vec<(usize, u64, String)> = Vec::new();
    let mut functions: HashMap<String, u64> = HashMap::new();
    let mut flush = |nodes: &mut Vec<(usize, u64, String)>| {
      for (at, (depth, count, name)) in nodes.iter().enumerate() {
        let children: u64 = (nodes[at + 1..].iter())
          .take_while(|(inner, ..)| inner > depth)
          .filter(|(inner, ..)| *inner == depth + 1)
          .map(|(_, count, _)| count)
          .sum();
        if *count > children {
          *functions.entry(name.clone()).or_default() += count - children;
        }
      }
      nodes.clear();
    };
    for line in text.lines() {
      let body = line.trim_start_matches([' ', '+', '!', ':', '|']);
      if let Some(rest) = line.strip_prefix("    ").filter(|rest| {
        rest
          .split_once(' ')
          .is_some_and(|(count, name)| count.parse::<u64>().is_ok() && name.starts_with("Thread_"))
      }) {
        flush(&mut nodes);
        on = rest.contains(thread);
        if on {
          threads += 1;
          samples += rest
            .split(' ')
            .next()
            .and_then(|count| count.parse::<u64>().ok())
            .unwrap_or(0);
        }
        continue;
      }
      let Some((count, frame)) = body.split_once(' ').filter(|_| on) else {
        if on && !line.starts_with("    ") {
          on = false;
          flush(&mut nodes);
        }
        continue;
      };
      let Ok(count) = count.parse::<u64>() else {
        continue;
      };
      // `name  (in library) + 12  [0x1234,0x5678]` without the offset and the addresses.
      let frame = frame.split("  [0x").next().unwrap_or(frame);
      let frame = match frame.rsplit_once(") + ") {
        Some((name, _)) => format!("{name})"),
        None => frame.to_owned(),
      };
      let frame = match frame.split_once("  (in ") {
        Some((name, library)) => format!("{:#}  (in {library}", rustc_demangle::demangle(name)),
        None => frame,
      };
      nodes.push(((line.len() - body.len()) / 2, count, frame));
    }
    flush(&mut nodes);
    ensure!(threads > 0, "No thread has {thread} in its name");
    let mut functions: Vec<_> = functions.into_iter().collect();
    functions.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut report = format!(
      "{threads} threads with {thread} in their name, {samples} samples of 1 ms in {seconds} s. Self time:\n"
    );
    for (name, count) in functions.into_iter().take(top) {
      report += &format!(
        "{count:7} {:5.1}%  {name}\n",
        count as f64 * 100. / samples.max(1) as f64
      );
    }
    Ok(report)
  }
}

fn detach(attached: Vec<usize>) {
  // Only the debugger tool keeps the debugger on.
  for ctx in attached {
    if STATE.with_borrow(|state| {
      state
        .sessions
        .get(&ctx)
        .is_some_and(|session| !session.debugging)
    }) {
      let _ = request(ctx, "Debugger.disable", json!({}));
      STATE.with_borrow_mut(|state| state.sessions.remove(&ctx));
    }
  }
}

pub(super) fn profile_thread(args: &Value, app: *mut c_void) -> Result<Value> {
  if args["action"] == "start" {
    if STATE.with_borrow(|state| state.profile.is_some()) {
      return Ok(Value::Null);
    }
    let contexts = contexts();
    let one = ONE_THREAD.load(Ordering::Acquire);
    // Sampling covers a whole VM: main has one, and the pages of a thread share one.
    let mut tracked: Vec<(usize, String)> = Vec::new();
    for (ctx, role) in &contexts {
      let label = match role {
        Role::Main => "main".into(),
        _ if one => "pages".into(),
        Role::Preload(id) | Role::Renderer(id) => format!("window {id}"),
      };
      if !tracked.iter().any(|(_, found)| *found == label) {
        tracked.push((*ctx, label));
      }
    }
    let attached = contexts
      .iter()
      .map(|(ctx, _)| *ctx)
      .filter(|ctx| STATE.with_borrow(|state| !state.sessions.contains_key(ctx)))
      .collect();
    for (ctx, _) in &contexts {
      if let Err(error) = attach(*ctx) {
        detach(attached);
        return Err(error);
      }
    }
    for (index, (ctx, _)) in tracked.iter().enumerate() {
      if let Err(error) = request(
        *ctx,
        "ScriptProfiler.startTracking",
        json!({"includeSamples": true}),
      ) {
        for (ctx, _) in &tracked[..index] {
          let _ = request(*ctx, "ScriptProfiler.stopTracking", json!({}));
        }
        detach(attached);
        return Err(error);
      }
    }
    STATE.with_borrow_mut(|state| {
      state.samples.clear();
      state.profile = Some(Profile {
        tracked,
        attached,
        taken: Instant::now(),
        error: None,
      });
    });
    FRAMES.set(Some(Vec::new()));
    return Ok(Value::Null);
  }
  let profile = STATE
    .with_borrow_mut(|state| state.profile.take())
    .context("No profile is running")?;
  let records = FRAMES.take().unwrap_or_default();
  let full = records.len() == FRAME_LIMIT;
  let records: Vec<_> = (records.into_iter())
    .map(|(window, reflow, values)| json!([window, reflow, values]))
    .collect();
  let maps = match app.is_null() {
    true => Value::Null,
    false => desktop_now(app, "maps", &Value::Null).unwrap_or_default(),
  };
  let mut error = profile.error;
  for (ctx, _) in &profile.tracked {
    if let Err(err) = request(*ctx, "ScriptProfiler.stopTracking", json!({})) {
      error.get_or_insert_with(|| format!("Cannot stop JavaScript sampling: {err:#}"));
    }
  }
  let traces = STATE.with_borrow_mut(|state| std::mem::take(&mut state.samples));
  let samples_full = (traces.iter())
    .any(|(_, data)| data["stackTraces"].as_array().map_or(0, Vec::len) == SAMPLE_LIMIT);
  let mut functions: HashMap<String, (u64, u64)> = HashMap::new();
  let mut samples = 0;
  let tree = args["cpuprofile"] == true;
  let mut trees = serde_json::Map::new();
  STATE.with_borrow(|state| {
    for (ctx, data) in &traces {
      let label = profile
        .tracked
        .iter()
        .find_map(|(found, label)| (found == ctx).then_some(label.as_str()))
        .unwrap_or("");
      // A Chrome .cpuprofile: nodes from the root, and for each sample its leaf node and the time since the
      // last sample.
      let mut nodes = vec![json!({"id": 1, "callFrame": {"functionName": "(root)", "scriptId": "0", "url": "", "lineNumber": -1, "columnNumber": -1}, "hitCount": 0, "children": []})];
      let (mut ids, mut leaves, mut deltas, mut times) = (HashMap::new(), Vec::new(), Vec::new(), (0., 0.));
      for trace in data["stackTraces"].as_array().into_iter().flatten() {
        samples += 1;
        // The frames from the leaf to the root.
        let frames: Vec<(&str, String, &Value)> = trace["stackFrames"]
          .as_array()
          .into_iter()
          .flatten()
          .map(|frame| {
            let at = json!({
                "scriptId": frame["sourceID"],
                "lineNumber": frame["line"].as_i64().unwrap_or(0) - 1,
                "columnNumber": frame["column"].as_i64().unwrap_or(0) - 1,
            });
            let name = frame["name"].as_str().unwrap_or("");
            (name, location(state, &at), &frame["sourceID"])
          })
          .collect();
        let mut seen = Vec::new();
        for (index, (name, at, _)) in frames.iter().enumerate() {
          let name = if name.is_empty() { "(anonymous)" } else { name };
          let key = format!("{label}  {name}  {at}");
          if seen.contains(&key) {
            continue;
          }
          let entry = functions.entry(key.clone()).or_default();
          entry.0 += u64::from(index == 0);
          entry.1 += 1;
          seen.push(key);
        }
        if !tree {
          continue;
        }
        let mut parent = 1;
        for (name, at, script) in frames.into_iter().rev() {
          parent = *ids.entry((parent, name, at.clone())).or_insert_with(|| {
            let mut parts = at.rsplitn(3, ':');
            let (column, line, url) = (parts.next(), parts.next(), parts.next());
            let number = |part: Option<&str>| part.and_then(|part| part.parse::<i64>().ok());
            let (url, line, column) = match (url, number(line), number(column)) {
              (Some(url), Some(line), Some(column)) => (url, line - 1, column - 1),
              _ => ("", -1, -1),
            };
            let id = nodes.len() + 1;
            nodes[parent - 1]["children"]
              .as_array_mut()
              .unwrap()
              .push(id.into());
            let frame = json!({"functionName": name, "scriptId": script, "url": url, "lineNumber": line, "columnNumber": column});
            nodes.push(json!({"id": id, "callFrame": frame, "hitCount": 0, "children": []}));
            id
          });
        }
        let hits = &mut nodes[parent - 1]["hitCount"];
        *hits = (hits.as_u64().unwrap_or(0) + 1).into();
        let time = trace["timestamp"].as_f64().unwrap_or(0.) * 1e6;
        if leaves.is_empty() {
          times = (time, time);
        }
        deltas.push((time - times.1).round() as i64);
        times.1 = time;
        leaves.push(parent);
      }
      if tree && !leaves.is_empty() {
        trees.insert(label.into(), json!({"nodes": nodes, "startTime": times.0.round() as i64, "endTime": times.1.round() as i64, "samples": leaves, "timeDeltas": deltas}));
      }
    }
  });
  detach(profile.attached);
  Ok(json!({
      "error": error,
      "names": NAMES.take(),
      "records": records,
      "maps": maps,
      "full": full,
      "samples_full": samples_full,
      "cpuprofiles": trees,
      "samples": samples,
      "functions": functions.into_iter().map(|(name, (own, total))| json!([name, own, total])).collect::<Vec<_>>(),
  }))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_profile_without_stop_keeps_a_limited_number_of_frames() {
    FRAMES.set(Some(Vec::new()));
    let names = "ns:Total";
    for _ in 0..FRAME_LIMIT + 10 {
      unsafe { omapp_devtools_mcp_frame(1, false, names.as_ptr(), names.len(), &1000, 1) };
    }
    assert_eq!(
      FRAMES.with_borrow(|frames| frames.as_ref().map(Vec::len)),
      Some(FRAME_LIMIT)
    );
    FRAMES.set(None);
  }

  #[test]
  fn a_profile_without_stop_keeps_a_limited_number_of_samples() {
    let mut state = State::default();
    let batch = || json!({"stackTraces": vec![json!({"timestamp": 0}); SAMPLE_LIMIT / 2 + 1]});
    add_samples(&mut state, 1, batch());
    add_samples(&mut state, 1, batch());
    add_samples(&mut state, 2, batch());
    let count = |at: usize| state.samples[at].1["stackTraces"].as_array().unwrap().len();
    assert_eq!(
      (state.samples.len(), count(0), count(1)),
      (2, SAMPLE_LIMIT, SAMPLE_LIMIT / 2 + 1)
    );
  }
}
