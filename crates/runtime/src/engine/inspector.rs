// Answers the part of the Web Inspector protocol that `crates/devtools` uses, with the debugger of LightJS.
//
// All realms of a thread share one debugger, so a stop goes to the session of its realm, and other stops go on.
use super::{LightJs, Ptr, value, well_formed};
use anyhow::{Context as _, Result, bail, ensure};
use lightjs as ljs;
use serde_json::{Value, json};
use std::{
  cell::RefCell,
  ffi::{CStr, CString, c_char},
  rc::Rc,
  sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering::Relaxed},
  },
};

// The script of code without a place.
const NATIVE: &str = "4294967295";

struct Breakpoint {
  id: String,
  // The engine finds scripts by name. Several scripts can have the name of `source`.
  names: Vec<CString>,
  source: Option<usize>,
  // The end of the URLs of scripts, also of ones that load later.
  url: Option<String>,
  line: u32,
  column: u32,
  condition: String,
}

struct Session {
  ctx: usize,
  api: Rc<LightJs>,
  // The object of inspector.js.
  tools: Ptr,
  enabled: bool,
  statements: bool,
  throws: i32,
  // The devtools wait for the next statement.
  requested: bool,
  // The count of sources that the devtools know.
  sent: usize,
  breakpoints: Vec<Breakpoint>,
}

#[derive(Default)]
struct State {
  sessions: Vec<Session>,
  messages: Vec<(usize, String)>,
  breakpoints: u64,
  // The flag of the pause handler that runs now.
  done: Option<*mut bool>,
  // A stop is in work, so code that the devtools run does not stop.
  busy: bool,
  // The step that runs, and the count of frames at its start.
  step: i32,
  depth: usize,
  // The named scripts that run now.
  scripts: u32,
  // The engine lost its own place of the step at a stop that went on.
  lost: bool,
}

thread_local! {
  static STATE: RefCell<State> = RefCell::default();
}
#[cfg(test)]
thread_local! {
  pub(crate) static DEBUGGING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

static ENABLED: AtomicBool = AtomicBool::new(false);

/// Engines that load from now on have debug code, which is slower. Call it before the first engine loads.
pub fn enable_debugger() {
  ENABLED.store(true, Relaxed);
}

pub(super) fn debugging() -> bool {
  static ON: OnceLock<bool> = OnceLock::new();
  #[cfg(test)]
  if DEBUGGING.get() {
    return true;
  }
  ENABLED.load(Relaxed)
    || crate::native::devtools::enabled()
    || tracing()
    || *ON.get_or_init(|| std::env::var_os("OMAPP_DEBUG_JS").is_some_and(|on| on == "1"))
}

// `OMAPP_TRACE_THROWS=1` prints the place of each exception.
fn tracing() -> bool {
  static ON: OnceLock<bool> = OnceLock::new();
  *ON.get_or_init(|| std::env::var_os("OMAPP_TRACE_THROWS").is_some_and(|on| on == "1"))
}

pub(crate) type PauseHandler = unsafe extern "C" fn(usize, *mut bool);

static PAUSE_HANDLER: OnceLock<PauseHandler> = OnceLock::new();

// The handler runs while a context is paused. It must dispatch protocol messages until `done` is set.
pub(crate) fn set_pause_handler(handler: PauseHandler) {
  let _ = PAUSE_HANDLER.set(handler);
}

fn with<T>(ctx: usize, run: impl FnOnce(&mut Session) -> T) -> Option<T> {
  STATE.with_borrow_mut(|state| {
    let session = state.sessions.iter_mut().find(|item| item.ctx == ctx)?;
    Some(run(session))
  })
}

fn push(ctx: usize, message: String) {
  STATE.with_borrow_mut(|state| state.messages.push((ctx, message)));
}

fn text<'a>(text: *const c_char) -> std::borrow::Cow<'a, str> {
  match text.is_null() {
    true => "".into(),
    false => value::utf8(unsafe { CStr::from_ptr(text) }.to_bytes()),
  }
}

// The list is valid until the next call.
fn sources<'a>(api: &LightJs) -> &'a [ljs::ljs_source] {
  let mut list = std::ptr::null();
  match unsafe { ljs::ljs_sources(api.root, &mut list) } {
    0 => &[],
    count => unsafe { std::slice::from_raw_parts(list, count) },
  }
}

impl LightJs {
  fn script_id(&self, source: usize) -> String {
    (self.root as usize + source + 1).to_string()
  }
}

fn code(source: &ljs::ljs_source) -> &[u8] {
  match source.text.is_null() {
    true => &[],
    false => unsafe { std::slice::from_raw_parts(source.text.cast(), source.length) },
  }
}

fn line(source: &ljs::ljs_source, line: usize) -> &[u8] {
  let mut lines = code(source).split(|&byte| byte == b'\n');
  lines.nth(line).unwrap_or_default()
}

fn pragma<'a>(source: &'a ljs::ljs_source, name: &str) -> Option<&'a str> {
  let text = std::str::from_utf8(code(source)).ok()?;
  let name = format!("\n//# {name}=");
  let value = text[text.rfind(&name)? + name.len()..].lines().next()?;
  // Code that makes such comments has the name in a string.
  (!value.contains([' ', '"', '\'', '`'])).then_some(value)
}

fn url(source: &ljs::ljs_source) -> String {
  pragma(source, "sourceURL").map_or_else(|| text(source.name).into_owned(), str::to_owned)
}

// The protocol counts lines and UTF-16 units from 0, and the engine lines and bytes from 1.
fn location(api: &LightJs, sources: &[ljs::ljs_source], frame: &ljs::ljs_frame) -> Value {
  let (row, index) = (frame.line as usize, frame.source as usize);
  let Some(source) = sources.get(index).filter(|_| row > 0) else {
    return json!({"scriptId": NATIVE, "lineNumber": 0, "columnNumber": 0});
  };
  let text = line(source, row - 1);
  let before = &text[..text.len().min((frame.column as usize).saturating_sub(1))];
  json!({"scriptId": api.script_id(index), "lineNumber": row - 1, "columnNumber": value::units(before).count()})
}

// The glue of prelude.js is no code of the app.
fn is_app(sources: &[ljs::ljs_source], frame: &ljs::ljs_frame) -> bool {
  let source = sources
    .get(frame.source as usize)
    .filter(|_| frame.line > 0);
  source.is_none_or(|source| text(source.name) != "omapp:prelude")
}

fn set_breakpoint(api: &LightJs, name: &CStr, line: u32, column: u32, on: bool) {
  unsafe { ljs::ljs_set_breakpoint(api.root, name.as_ptr(), line, column, on.into()) };
}

// While a named script runs, each exception stops, because `run` needs its value. The engine tells only
// uncaught ones apart if it stops at nothing else.
pub(super) fn set_throws(root: *mut ljs::ljs_script) {
  let mode = STATE.with_borrow(|state| {
    let wants = |throws| {
      let mut sessions = state.sessions.iter();
      sessions.any(|item| item.api.root == root && item.throws == throws)
    };
    match () {
      _ if tracing() || wants(ljs::THROWS_ALL) => ljs::THROWS_ALL,
      _ if state.scripts == 0 || wants(ljs::THROWS_UNCAUGHT) => ljs::THROWS_UNCAUGHT,
      _ => ljs::THROWS_ALL,
    }
  });
  unsafe { ljs::ljs_pause_on_throw(root, mode) };
}

// An outermost call starts. The step of the last one ended with it.
pub(super) fn begin() {
  STATE.with_borrow_mut(|state| state.step = ljs::STEP_NONE);
}

// A named script is about to run, so the breakpoints for its URL need its name.
pub(super) fn loading(api: &LightJs, ctx: Ptr, name: &CStr) {
  STATE.with_borrow_mut(|state| state.scripts += 1);
  set_throws(api.root);
  with(ctx as usize, |session| {
    let url = name.to_string_lossy();
    for point in &mut session.breakpoints {
      if (point.url.as_ref()).is_some_and(|end| url.ends_with(end.as_str()))
        && !point.names.iter().any(|item| **item == *name)
      {
        set_breakpoint(api, name, point.line, point.column, true);
        point.names.push(name.into());
      }
    }
  });
}

pub(super) fn loaded(api: &LightJs) {
  STATE.with_borrow_mut(|state| state.scripts -= 1);
  set_throws(api.root);
}

fn evaluate_in_frame(api: &LightJs, ctx: Ptr, frame: usize, source: &str) -> Result<Ptr, Ptr> {
  api.enter(ctx, |out| unsafe {
    ljs::ljs_frame_eval(api.root, frame, source.as_ptr().cast(), source.len(), out)
  })
}

// The engine stopped a script. Returns how it goes on. Adds the value of an exception to `thrown`.
pub(super) fn paused(api: &LightJs, thrown: &mut Vec<Ptr>) -> i32 {
  let reason = unsafe { ljs::ljs_pause_reason(api.root) };
  let ctx: Ptr = unsafe { ljs::ljs_host_realm(api.root) }.cast();
  let mut args = std::ptr::null();
  if reason == ljs::PAUSE_THROW && unsafe { ljs::ljs_host_args(api.root, &mut args) } > 0 {
    thrown.push(api.lift(ctx.cast(), unsafe { &*args }));
  }
  if STATE.with_borrow_mut(|state| std::mem::replace(&mut state.busy, true)) {
    return ljs::STEP_NONE;
  }
  let _scope = api.scope();
  let step = stopped(api, ctx, reason, thrown.last().copied());
  STATE.with_borrow_mut(|state| state.busy = false);
  step
}

fn stopped(api: &LightJs, ctx: Ptr, reason: i32, error: Option<Ptr>) -> i32 {
  let error = error.filter(|_| reason == ljs::PAUSE_THROW);
  let sources = sources(api);
  let mut list = std::ptr::null();
  let depth = unsafe { ljs::ljs_frames(api.root, &mut list) };
  let frames = match depth {
    0 => &[],
    _ => unsafe { std::slice::from_raw_parts(list, depth) },
  };
  let hidden = frames.first().is_none_or(|frame| !is_app(sources, frame));
  // The breakpoint of this stop is the last one before it: others stop at or before that one.
  let conditions = STATE.with_borrow(|state| {
    let top = frames.first().filter(|_| reason == ljs::PAUSE_BREAKPOINT)?;
    let name = sources.get(top.source as usize)?.name;
    let name = (!name.is_null()).then(|| unsafe { CStr::from_ptr(name) })?;
    let points = || {
      (state.sessions.iter())
        .filter(|item| item.api.root == api.root)
        .flat_map(|item| item.breakpoints.iter().map(move |point| (item.ctx, point)))
        .filter(|(_, point)| point.names.iter().any(|item| **item == *name))
        .map(|(ctx, point)| ((point.line, point.column), ctx, point))
        .filter(|(at, ..)| *at <= (top.line, top.column))
    };
    let last = points().map(|(at, ..)| at).max()?;
    let hit = points().filter(|(at, owner, point)| {
      *at == last
        && *owner == ctx as usize
        && point
          .source
          .is_none_or(|source| source == top.source as usize)
    });
    Some(
      hit
        .map(|(.., point)| point.condition.clone())
        .collect::<Vec<_>>(),
    )
  });
  if tracing()
    && let Some(error) = error
  {
    let places = frames.iter().filter(|frame| is_app(sources, frame));
    let places = places.take(8).map(|frame| {
      let source = sources.get(frame.source as usize);
      let url = source
        .filter(|_| frame.line > 0)
        .map(url)
        .unwrap_or_default();
      format!(
        "\n    at {} ({url}:{}:{})",
        Some(text(frame.function))
          .filter(|name| !name.is_empty())
          .unwrap_or("(anonymous)".into()),
        frame.line,
        frame.column
      )
    });
    let places: String = places.collect();
    eprintln!("omapp: throw {}{places}", api.text(ctx, error));
  }
  // Each condition runs: one can be a logpoint.
  let hit = (conditions.into_iter().flatten())
    .filter(|condition| {
      condition.is_empty()
        || evaluate_in_frame(api, ctx, 0, &format!("!!({condition}\n)"))
          .is_ok_and(|value| value == value::boolean(true))
    })
    .count()
    > 0;
  let stop = STATE.with_borrow_mut(|state| {
    let step = state.step;
    let session = (state.sessions.iter_mut()).find(|item| item.ctx == ctx as usize && item.enabled);
    let stop = session.is_some_and(|session| {
      let wanted = match reason {
        ljs::PAUSE_THROW => session.throws != ljs::THROWS_NONE,
        ljs::PAUSE_STATEMENT => session.statements,
        ljs::PAUSE_REQUEST => session.requested && !hidden,
        ljs::PAUSE_BREAKPOINT => hit,
        _ => !hidden && !state.lost,
      };
      let stepped = reason != ljs::PAUSE_THROW
        && !hidden
        && match step {
          ljs::STEP_INTO => true,
          ljs::STEP_OVER => depth <= state.depth,
          ljs::STEP_OUT => depth < state.depth,
          _ => false,
        };
      let stop = wanted || stepped;
      session.requested &= !stop;
      stop
    });
    if stop {
      state.step = ljs::STEP_NONE;
      return Ok(());
    }
    if state
      .sessions
      .iter()
      .any(|item| item.api.root == api.root && item.requested)
    {
      unsafe { ljs::ljs_pause(api.root) };
    }
    Err(match step {
      ljs::STEP_OVER | ljs::STEP_OUT if hidden || depth > state.depth => {
        state.lost = true;
        ljs::STEP_OUT
      }
      step => step,
    })
  });
  if let Err(step) = stop {
    return step;
  }

  // The lists above ended with the code that ran since.
  let sources = self::sources(api);
  let frames = match unsafe { ljs::ljs_frames(api.root, &mut list) } {
    0 => &[],
    count => unsafe { std::slice::from_raw_parts(list, count) },
  };
  let frames: Vec<_> = (frames.iter().enumerate())
    .filter(|(_, frame)| is_app(sources, frame))
    .take(100)
    .map(|(index, frame)| {
      let mut names = std::ptr::null();
      let count = unsafe { ljs::ljs_frame_names(api.root, index, &mut names) };
      let names = match count {
        0 => &[],
        _ => unsafe { std::slice::from_raw_parts(names, count) },
      };
      let mut scopes: Vec<_> = names.iter().map(|name| name.scope).collect();
      scopes.dedup();
      let scopes = scopes.into_iter().map(|scope| {
        let kind = if scope == 0 { "local" } else { "closure" };
        json!({"type": kind, "object": {"type": "object", "objectId": format!("scope:{index}:{scope}")}})
      });
      json!({"callFrameId": index.to_string(), "functionName": text(frame.function), "location": location(api, sources, frame), "scopeChain": scopes.collect::<Vec<_>>()})
    })
    .collect();
  let data = error.and_then(|error| {
    let answer = tool(
      api,
      ctx,
      "answer",
      &[error, value::boolean(true), api.make_text(ctx, "pause")],
    );
    let mut answer: Value = serde_json::from_str(&answer.ok()?).ok()?;
    Some(answer["result"].take())
  });
  let reason = match reason {
    ljs::PAUSE_BREAKPOINT => "Breakpoint",
    ljs::PAUSE_STATEMENT => "DebuggerStatement",
    ljs::PAUSE_THROW => "exception",
    ljs::PAUSE_REQUEST => "PauseOnNextStatement",
    _ => "other",
  };
  let ctx = ctx as usize;
  push(
    ctx,
    json!({"method": "Debugger.paused", "params": {"reason": reason, "callFrames": frames, "data": data}}).to_string(),
  );
  let mut done = false;
  STATE.with_borrow_mut(|state| {
    state.done = Some(&raw mut done);
    state.depth = depth;
  });
  if let Some(handler) = PAUSE_HANDLER.get() {
    unsafe { handler(ctx, &raw mut done) };
  }
  let _ = tool(
    api,
    ctx as Ptr,
    "release",
    &[api.make_text(ctx as Ptr, "pause")],
  );
  STATE.with_borrow_mut(|state| {
    state.done = None;
    state.lost = false;
    state
      .messages
      .push((ctx, r#"{"method":"Debugger.resumed","params":{}}"#.into()));
    state.step
  })
}

pub(crate) fn connect(ctx: usize) -> Result<()> {
  let api = super::engine(ctx as Ptr).context("The JavaScript context is closed")?;
  let context = ctx as Ptr;
  let _scope = api.scope();
  let error = |error| anyhow::anyhow!("{}", api.text(context, error));
  let make = include_str!("inspector.js").trim_end();
  let make =
    (api.script(context, &format!("({make}\n)"), "omapp:inspector", true)).map_err(error)?;
  let reply = api.function(context, "reply", reply, false);
  let tools = (api.invoke_boxed(context, make, value::UNDEFINED, &[reply])).map_err(error)?;
  api.protect(tools);
  STATE.with_borrow_mut(|state| {
    state.sessions.push(Session {
      ctx,
      api: api.clone(),
      tools,
      enabled: false,
      statements: false,
      throws: ljs::THROWS_NONE,
      requested: false,
      sent: 0,
      breakpoints: Vec::new(),
    });
  });
  Ok(())
}

pub(crate) fn disconnect(ctx: usize) {
  disable(ctx);
  let session = STATE.with_borrow_mut(|state| {
    let index = state.sessions.iter().position(|item| item.ctx == ctx)?;
    Some(state.sessions.swap_remove(index))
  });
  if let Some(session) = session {
    session.api.unprotect(session.tools);
  }
}

fn disable(ctx: usize) {
  let ids = with(ctx, |session| {
    session.enabled = false;
    session.statements = false;
    session.requested = false;
    session.throws = ljs::THROWS_NONE;
    let ids = session.breakpoints.iter().map(|point| point.id.clone());
    (ids.collect::<Vec<_>>(), session.api.clone())
  });
  if let Some((ids, api)) = ids {
    set_throws(api.root);
    for id in ids {
      remove_breakpoint(ctx, &id);
    }
  }
}

fn remove_breakpoint(ctx: usize, id: &str) {
  STATE.with_borrow_mut(|state| {
    let session = state.sessions.iter_mut().find(|item| item.ctx == ctx)?;
    let index = session.breakpoints.iter().position(|item| item.id == id)?;
    let (api, old) = (session.api.clone(), session.breakpoints.remove(index));
    for name in &old.names {
      let used = (state.sessions.iter())
        .filter(|item| item.api.root == api.root)
        .flat_map(|item| &item.breakpoints)
        .any(|item| {
          (item.line, item.column) == (old.line, old.column) && item.names.contains(name)
        });
      if !used {
        set_breakpoint(&api, name, old.line, old.column, false);
      }
    }
    Some(())
  });
}

fn reply(api: &Rc<LightJs>, ctx: Ptr, args: &[Ptr]) -> Result<Ptr> {
  if let [id, result] = *args {
    let (id, result) = (api.to_f64(ctx, id) as u64, api.json(ctx, result));
    push(ctx as usize, format!(r#"{{"id":{id},"result":{result}}}"#));
  }
  Ok(value::UNDEFINED)
}

// Calls a function of inspector.js.
fn tool(api: &LightJs, ctx: Ptr, name: &str, args: &[Ptr]) -> Result<String> {
  let tools = with(ctx as usize, |session| session.tools).context("No inspector session")?;
  let result = api.get(ctx, tools, name);
  let result = result.and_then(|function| api.invoke(ctx, function, args));
  match result {
    Ok(result) => Ok(api.json(ctx, result)),
    Err(error) => bail!("{}", api.text(ctx, error)),
  }
}

pub(crate) fn dispatch(ctx: usize, message: &str) -> Result<()> {
  let mut message: Value = serde_json::from_str(message)?;
  let (id, params) = (message["id"].take(), message["params"].take());
  let api = with(ctx, |session| session.api.clone()).context("No inspector session")?;
  let _scope = api.scope();
  let method = message["method"].as_str().unwrap_or_default();
  match answer(&api, ctx as Ptr, &id, method, &params) {
    Ok(Some(result)) => push(ctx, format!(r#"{{"id":{id},"result":{result}}}"#)),
    Ok(None) => {}
    Err(error) => push(
      ctx,
      json!({"id": id, "error": {"message": format!("{error:#}")}}).to_string(),
    ),
  }
  Ok(())
}

// The result as JSON, or nothing if it comes later.
fn answer(
  api: &Rc<LightJs>,
  ctx: Ptr,
  id: &Value,
  method: &str,
  params: &Value,
) -> Result<Option<String>> {
  let key = ctx as usize;
  let string = |name: &str| params[name].as_str().unwrap_or_default();
  let flag = |name: &str| value::boolean(params[name] == true);
  let group = || api.make_text(ctx, string("objectGroup"));
  let paused = || STATE.with_borrow(|state| state.done.is_some());
  let empty = || Ok(Some("{}".to_owned()));
  match method {
    "Runtime.evaluate" => {
      let (value, thrown) = match api.script(ctx, string("expression"), "", true) {
        Ok(value) => (value, false),
        Err(error) => (error, true),
      };
      let args = [
        value,
        value::boolean(thrown),
        group(),
        flag("generatePreview"),
        flag("returnByValue"),
      ];
      tool(api, ctx, "answer", &args).map(Some)
    }
    "Runtime.callFunctionOn" => {
      let function = format!("({}\n)", string("functionDeclaration"));
      let function = (api.script(ctx, &function, "", true))
        .map_err(|error| anyhow::anyhow!("{}", api.text(ctx, error)))?;
      let id = value::number(id.as_f64().context("Expected an id")?);
      let object = api.make_text(ctx, string("objectId"));
      tool(api, ctx, "call", &[id, object, function])?;
      Ok(None)
    }
    "Runtime.releaseObjectGroup" => {
      tool(api, ctx, "release", &[group()])?;
      empty()
    }
    "Debugger.evaluateOnCallFrame" => {
      ensure!(paused(), "The context is not paused");
      let (frame, expression) = (string("callFrameId").parse()?, string("expression"));
      tool(api, ctx, "arm", &[group(), flag("generatePreview")])?;
      let result = evaluate_in_frame(
        api,
        ctx,
        frame,
        &format!("$omappInspect(() => ({expression}\n))"),
      );
      if let Ok(result) = result {
        return Ok(Some(api.json(ctx, result)));
      }
      tool(api, ctx, "disarm", &[])?;
      // Statements are no expression. The value of an exception is its text here.
      let (value, thrown) = match evaluate_in_frame(api, ctx, frame, expression) {
        Ok(value) => (value, false),
        Err(error) => (error, true),
      };
      let args = [
        value,
        value::boolean(thrown),
        group(),
        flag("generatePreview"),
      ];
      tool(api, ctx, "answer", &args).map(Some)
    }
    "Runtime.getProperties" => {
      let scope = string("objectId")
        .strip_prefix("scope:")
        .filter(|_| paused());
      let (frame, scope) = scope
        .and_then(|scope| scope.split_once(':'))
        .context("Only the scopes of a paused frame have properties")?;
      let (frame, scope): (usize, u32) = (frame.parse()?, scope.parse()?);
      let mut names = std::ptr::null();
      let names = match unsafe { ljs::ljs_frame_names(api.root, frame, &mut names) } {
        0 => &[],
        count => unsafe { std::slice::from_raw_parts(names, count) },
      };
      let mut seen = rustc_hash::FxHashSet::default();
      let mut list = String::from("$omappInspect([");
      let mut count = 0;
      for item in names {
        let name = text(item.name);
        // The compiler has variables of its own, with other characters.
        let valid = !name.starts_with("$omapp")
          && name != "arguments"
          && (name.chars()).all(|char| char.is_alphanumeric() || matches!(char, '_' | '$'));
        if seen.insert(name.clone()) && item.scope == scope && valid && count < 100 {
          list += &format!("[\"{name}\", () => {name}],");
          count += 1;
        }
      }
      list += "])";
      tool(
        api,
        ctx,
        "arm",
        &[api.make_text(ctx, "pause"), flag("generatePreview")],
      )?;
      match evaluate_in_frame(api, ctx, frame, &list) {
        Ok(result) => Ok(Some(api.json(ctx, result))),
        Err(error) => {
          tool(api, ctx, "disarm", &[])?;
          bail!("{}", api.text(ctx, error))
        }
      }
    }
    "Debugger.enable" => {
      ensure!(
        api.debug,
        "The context has no debug code. Start the app with OMAPP_DEBUG_JS=1"
      );
      with(key, |session| (session.enabled, session.sent) = (true, 0));
      empty()
    }
    "Debugger.disable" => {
      disable(key);
      empty()
    }
    "Debugger.setBreakpointsActive" => empty(),
    "Debugger.setPauseOnDebuggerStatements" => {
      with(key, |session| {
        session.statements = params["enabled"] == true
      });
      empty()
    }
    "Debugger.setPauseOnExceptions" => {
      let throws = match string("state") {
        "all" => ljs::THROWS_ALL,
        "uncaught" => ljs::THROWS_UNCAUGHT,
        _ => ljs::THROWS_NONE,
      };
      with(key, |session| session.throws = throws);
      set_throws(api.root);
      empty()
    }
    "Debugger.pause" => {
      with(key, |session| session.requested = true);
      unsafe { ljs::ljs_pause(api.root) };
      empty()
    }
    "Debugger.resume" | "Debugger.stepOver" | "Debugger.stepInto" | "Debugger.stepOut" => {
      let step = match method {
        "Debugger.stepOver" => ljs::STEP_OVER,
        "Debugger.stepInto" => ljs::STEP_INTO,
        "Debugger.stepOut" => ljs::STEP_OUT,
        _ => ljs::STEP_NONE,
      };
      STATE.with_borrow_mut(|state| {
        let done = state.done.context("The context is not paused")?;
        state.step = step;
        // SAFETY: `stopped` clears the pointer before the flag goes away.
        unsafe { done.write_volatile(true) };
        empty()
      })
    }
    "Debugger.setBreakpoint" | "Debugger.setBreakpointByUrl" => {
      let by_url = method == "Debugger.setBreakpointByUrl";
      let place = if by_url { params } else { &params["location"] };
      let number = |name: &str| place[name].as_u64().unwrap_or(0) as u32;
      let (row, units) = (number("lineNumber"), number("columnNumber"));
      let sources = sources(api);
      let end = by_url.then(|| string("url").to_owned());
      let found: Vec<usize> = match &end {
        Some(end) => (sources.iter().enumerate())
          .filter(|(_, source)| source.realm.cast() == ctx && url(source).ends_with(end.as_str()))
          .map(|(index, _)| index)
          .collect(),
        None => {
          let index = place["scriptId"]
            .as_str()
            .and_then(|id| id.parse::<usize>().ok());
          let index = index.and_then(|id| id.checked_sub(api.root as usize + 1));
          vec![
            index
              .filter(|&index| index < sources.len())
              .context("No such script")?,
          ]
        }
      };
      // The bytes before a column of UTF-16 units.
      let mut column = units;
      if let [index] = found[..] {
        let text = String::from_utf8_lossy(line(&sources[index], row as usize));
        let mut left = units as usize;
        let before = text.chars().take_while(|char| {
          let more = left > 0;
          left = left.saturating_sub(char.len_utf16());
          more
        });
        column = before.map(char::len_utf8).sum::<usize>() as u32;
      }
      let mut names: Vec<CString> = (found.iter())
        .map(|&index| sources[index].name)
        .filter(|name| !name.is_null())
        .map(|name| unsafe { CStr::from_ptr(name) }.into())
        .collect();
      names.sort_unstable();
      names.dedup();
      let point = Breakpoint {
        id: String::new(),
        names,
        source: (!by_url).then(|| found[0]),
        url: end,
        line: row + 1,
        column: column + 1,
        condition: params["options"]["condition"].as_str().unwrap_or("").into(),
      };
      for name in &point.names {
        set_breakpoint(api, name, point.line, point.column, true);
      }
      let id = STATE.with_borrow_mut(|state| {
        state.breakpoints += 1;
        state.breakpoints.to_string()
      });
      with(key, |session| {
        session.breakpoints.push(Breakpoint {
          id: id.clone(),
          ..point
        })
      });
      let locations: Vec<_> = (found.iter())
        .map(|&index| json!({"scriptId": api.script_id(index), "lineNumber": row, "columnNumber": units}))
        .collect();
      // The engine does not tell the place of the statement that it found.
      Ok(Some(
        json!({"breakpointId": id, "actualLocation": locations.first(), "locations": locations})
          .to_string(),
      ))
    }
    "Debugger.removeBreakpoint" => {
      remove_breakpoint(key, string("breakpointId"));
      empty()
    }
    "ScriptProfiler.startTracking" => {
      let status = unsafe { ljs::ljs_profile_start(api.root, 0) };
      ensure!(status == ljs::OK, "Cannot start a profile: status {status}");
      empty()
    }
    // The profile is a .cpuprofile of Chrome. `scripts` plus an id of it is the id of the script.
    "ScriptProfiler.stopTracking" => {
      let profile = taken(|length| unsafe { ljs::ljs_profile_stop(api.root, length) });
      let profile = profile.context("No profile is running")?;
      let scripts = api.root as usize;
      push(
        key,
        format!(
          r#"{{"method":"ScriptProfiler.trackingComplete","params":{{"scripts":{scripts},"profile":{profile}}}}}"#
        ),
      );
      empty()
    }
    // The snapshot is a .heapsnapshot of Chrome.
    "Heap.snapshot" => {
      api.arena.settle();
      let snapshot = taken(|length| unsafe { ljs::ljs_heap_snapshot(ctx.cast(), length) });
      api.release_memory();
      let snapshot = snapshot.context("Cannot take a heap snapshot")?;
      Ok(Some(json!({"snapshotData": snapshot}).to_string()))
    }
    _ => bail!("Unknown inspector method: {method}"),
  }
}

// JSON that the engine allocated.
fn taken(make: impl FnOnce(*mut usize) -> *mut c_char) -> Option<String> {
  let mut length = 0;
  let data = make(&mut length);
  if data.is_null() {
    return None;
  }
  let bytes = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), length) };
  let mut json = String::from_utf8_lossy(bytes).into_owned();
  unsafe { libc::free(data.cast()) };
  well_formed(&mut json);
  Some(json)
}

pub(crate) fn messages() -> Vec<(usize, String)> {
  STATE.with_borrow_mut(|state| {
    let mut list = Vec::new();
    for session in state.sessions.iter_mut().filter(|item| item.enabled) {
      let sources = sources(&session.api);
      for (index, source) in sources.iter().enumerate().skip(session.sent) {
        let url = url(source);
        if source.realm as usize != session.ctx || url.is_empty() {
          continue;
        }
        let params = json!({
          "scriptId": session.api.script_id(index),
          "url": url,
          "sourceMapURL": pragma(source, "sourceMappingURL"),
        });
        let message = json!({"method": "Debugger.scriptParsed", "params": params});
        list.push((session.ctx, message.to_string()));
      }
      session.sent = sources.len();
    }
    list.append(&mut state.messages);
    list
  })
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::{engine::Role, host::context::JsContext};

  thread_local! {
    // The requests for each pause, and the messages of all pauses.
    static PLAN: RefCell<std::collections::VecDeque<Vec<(&'static str, Value)>>> = RefCell::default();
    static SEEN: RefCell<Vec<Value>> = RefCell::default();
  }

  unsafe extern "C" fn on_pause(ctx: usize, done: *mut bool) {
    for (method, params) in PLAN
      .with_borrow_mut(|plan| plan.pop_front())
      .unwrap_or_default()
    {
      ask(ctx, method, params);
    }
    if !unsafe { *done } {
      ask(ctx, "Debugger.resume", json!({}));
    }
  }

  // Sends a request and gives its answer. The events go to `SEEN`.
  fn ask(ctx: usize, method: &str, params: Value) -> Value {
    let message = json!({"id": 7, "method": method, "params": params}).to_string();
    crate::host::context::inspect(ctx, &message).unwrap();
    let mut answer = Value::Null;
    for (_, message) in messages() {
      let message: Value = serde_json::from_str(&message).unwrap();
      if message["id"] == 7 {
        answer = message.clone();
      }
      SEEN.with_borrow_mut(|seen| seen.push(message));
    }
    answer
  }

  fn seen(method: &str) -> Vec<Value> {
    messages().into_iter().for_each(|(_, message)| {
      SEEN.with_borrow_mut(|seen| seen.push(serde_json::from_str(&message).unwrap()));
    });
    SEEN.with_borrow(|seen| {
      let events = seen.iter().filter(|message| message["method"] == method);
      events.map(|message| message["params"].clone()).collect()
    })
  }

  fn answers() -> Vec<Value> {
    SEEN.with_borrow(|seen| {
      let answers = seen.iter().filter(|message| message["id"] == 7);
      answers.map(|message| message["result"].clone()).collect()
    })
  }

  // The function, and the line from 1, of the top frame of each pause.
  fn stops() -> Vec<(String, u64)> {
    (seen("Debugger.paused").iter())
      .map(|event| {
        let frame = &event["callFrames"][0];
        let line = frame["location"]["lineNumber"].as_u64().unwrap() + 1;
        (frame["functionName"].as_str().unwrap().into(), line)
      })
      .collect()
  }

  fn start() -> (JsContext, usize) {
    DEBUGGING.set(true);
    set_pause_handler(on_pause);
    let engine = JsContext::new(LightJs::load().unwrap(), Rc::default(), Role::Main).unwrap();
    let ctx = crate::host::context::contexts()[0].0;
    ask(ctx, "Debugger.enable", json!({}));
    (engine, ctx)
  }

  const APP: &str = "globalThis.add = function add(a, b) {
  const é = 'é', sum = a + b; let list = [sum, 'x'];
  return sum;
}
globalThis.run = function run(n) {
  let total = 0;
  for (let i = 0; i < n; i++) total = add(total, i);
  total += 100;
  return total;
}
//# sourceURL=app:///src/app.js
//# sourceMappingURL=data:,{}";

  #[test]
  fn breakpoints_steps_and_frames() {
    let (engine, ctx) = start();
    engine.eval(APP, "app:///src/app.js").unwrap();
    let script = seen("Debugger.scriptParsed").pop().unwrap();
    assert_eq!(
      (&script["url"], &script["sourceMapURL"]),
      (&json!("app:///src/app.js"), &json!("data:,{}"))
    );
    // The second statement of line 2, after characters of two bytes.
    let at = json!({"scriptId": script["scriptId"], "lineNumber": 1, "columnNumber": 30});
    let point = ask(
      ctx,
      "Debugger.setBreakpoint",
      json!({"location": at, "options": {"condition": "a === 1"}}),
    );
    let point = &point["result"]["breakpointId"];
    PLAN.set(
      [
        vec![
          (
            "Debugger.evaluateOnCallFrame",
            json!({"callFrameId": "0", "expression": "[a, b, sum]", "generatePreview": true}),
          ),
          (
            "Debugger.evaluateOnCallFrame",
            json!({"callFrameId": "1", "expression": "if (n) total = 40"}),
          ),
          (
            "Debugger.evaluateOnCallFrame",
            json!({"callFrameId": "0", "expression": "missing"}),
          ),
          (
            "Runtime.getProperties",
            json!({"objectId": "scope:0:0", "generatePreview": true}),
          ),
          ("Debugger.stepOver", json!({})),
        ],
        vec![("Debugger.stepOut", json!({}))],
        vec![("Debugger.stepOver", json!({}))],
      ]
      .into(),
    );
    SEEN.take();
    assert_eq!(engine.eval("run(3)", "test").unwrap(), "103");
    let paused = seen("Debugger.paused");
    assert_eq!(paused[0]["reason"], "Breakpoint");
    assert_eq!(paused[0]["callFrames"][0]["location"], at);
    assert_eq!(paused[0]["callFrames"][1]["functionName"], "run");
    let stops = stops();
    assert_eq!(stops[0], ("add".into(), 2));
    assert_eq!(stops[1], ("add".into(), 3));
    assert_eq!(stops[2].0, "run");
    assert_eq!(seen("Debugger.resumed").len(), stops.len());
    let answers = answers();
    assert_eq!(
      answers[0]["result"]["preview"]["properties"],
      json!([{"name": "0", "type": "number", "value": "1"}, {"name": "1", "type": "number", "value": "2"}, {"name": "2", "type": "number", "value": "3"}])
    );
    assert_eq!(answers[1]["result"]["value"], 40);
    assert_eq!(
      (&answers[2]["wasThrown"], &answers[2]["result"]["className"]),
      (&json!(true), &json!("ReferenceError"))
    );
    let names = answers[3]["properties"].as_array().unwrap();
    assert!(
      names
        .iter()
        .any(|item| item["name"] == "sum" && item["value"]["value"] == 3),
      "{names:?}"
    );

    ask(
      ctx,
      "Debugger.removeBreakpoint",
      json!({"breakpointId": point}),
    );
    SEEN.take();
    engine.eval("run(3)", "test").unwrap();
    assert!(seen("Debugger.paused").is_empty());
  }

  #[test]
  fn a_breakpoint_by_url_waits_for_its_script() {
    let (engine, ctx) = start();
    let params =
      json!({"url": "late.js", "lineNumber": 1, "columnNumber": 0, "options": {"condition": ""}});
    ask(ctx, "Debugger.setBreakpointByUrl", params);
    engine.eval("var a = 1;\na++;", "app:///late.js").unwrap();
    assert_eq!(stops(), [("".into(), 2)]);
  }

  #[test]
  fn exceptions_stop_and_keep_their_values() {
    let (engine, ctx) = start();
    let throws = "globalThis.caught = () => { try { throw new TypeError('in') } catch { return 1 } }; caught()";
    let lost = "class Lost extends Error {}\nthrow new Lost('x')";
    ask(
      ctx,
      "Debugger.setPauseOnExceptions",
      json!({"state": "uncaught"}),
    );
    engine.eval(throws, "caught").unwrap();
    assert!(seen("Debugger.paused").is_empty());
    assert_eq!(
      engine.eval(lost, "lost").unwrap_err().to_string(),
      "Error: x"
    );
    let paused = seen("Debugger.paused");
    assert_eq!(
      (paused.len(), &paused[0]["data"]["className"]),
      (1, &json!("Lost"))
    );
    ask(
      ctx,
      "Debugger.setPauseOnExceptions",
      json!({"state": "all"}),
    );
    engine.eval(throws, "caught").unwrap();
    ask(
      ctx,
      "Debugger.setPauseOnExceptions",
      json!({"state": "none"}),
    );
    engine.eval(throws, "caught").unwrap();
    assert_eq!(seen("Debugger.paused").len(), 2);

    // A named script gives its exception as the value, also inside of another script that has a `try`.
    let api = super::super::engine(ctx as Ptr).unwrap();
    let _scope = api.scope();
    for source in ["throw globalThis.boom = { code: 7 }", "class {"] {
      let error = api.run(ctx as Ptr, source, "named", false).unwrap_err();
      assert_eq!(api.kind(ctx as Ptr, error), 5, "{source}");
    }
    let run = api.function(
      ctx as Ptr,
      "run",
      |api, ctx, args| api.compile(ctx, args),
      false,
    );
    api.set_global(ctx as Ptr, "runNamed", run);
    let inner = "globalThis.ran = 0; let same; try { runNamed(\"ran++; throw boom\", \"inner\") } catch (error) { same = error === boom } `${same} ${ran}`";
    assert_eq!(engine.eval(inner, "outer").unwrap(), "true 1");
  }

  #[test]
  fn profiles_and_promises() {
    let (engine, ctx) = start();
    ask(ctx, "ScriptProfiler.startTracking", json!({}));
    let slow = "globalThis.slow = function slow() { const end = Date.now() + 60; while (Date.now() < end); }; slow()";
    engine.eval(slow, "app:///slow.js").unwrap();
    ask(ctx, "ScriptProfiler.stopTracking", json!({}));
    let profile = &seen("ScriptProfiler.trackingComplete")[0];
    let nodes = profile["profile"]["nodes"].as_array().unwrap();
    let node = (nodes.iter())
      .find(|node| node["callFrame"]["functionName"] == "slow")
      .unwrap();
    assert!(node["hitCount"].as_u64().unwrap() > 5 && node["callFrame"]["url"] == "app:///slow.js");
    let script = profile["scripts"].as_u64().unwrap()
      + node["callFrame"]["scriptId"]
        .as_str()
        .unwrap()
        .parse::<u64>()
        .unwrap();
    let scripts = seen("Debugger.scriptParsed");
    let named = scripts
      .iter()
      .find(|item| item["scriptId"].as_str() == Some(&script.to_string()));
    assert_eq!(named.unwrap()["url"], "app:///slow.js");

    let object = ask(
      ctx,
      "Runtime.evaluate",
      json!({"expression": "Promise.resolve([1])", "objectGroup": "g"}),
    );
    let id = &object["result"]["result"]["objectId"];
    SEEN.take();
    let call = json!({"objectId": id, "functionDeclaration": "function() { return this.then(list => list.length) }"});
    ask(ctx, "Runtime.callFunctionOn", call);
    seen("");
    assert_eq!(answers().last().unwrap()["result"]["value"], 1);
    ask(
      ctx,
      "Runtime.releaseObjectGroup",
      json!({"objectGroup": "g"}),
    );
  }

  #[test]
  fn heap_snapshots() {
    let api = LightJs::load().unwrap();
    let context = crate::engine::context::Context::new(api.clone(), false).unwrap();
    let ctx = context.ptr();
    crate::engine::register(ctx, api.clone(), Rc::new(()));
    connect(ctx as usize).unwrap();
    let source = "class Item {}; globalThis.items = [new Item, new Item, '\\ud800']";
    api.run(ctx, source, "test", false).unwrap();
    dispatch(ctx as usize, r#"{"id":1,"method":"Heap.snapshot"}"#).unwrap();
    let answer: Value = serde_json::from_str(&messages()[0].1).unwrap();
    let snapshot = answer["result"]["snapshotData"].as_str().unwrap();
    let snapshot: Value = serde_json::from_str(snapshot).unwrap();
    let strings = snapshot["strings"].as_array().unwrap();
    let item = strings.iter().position(|name| name == "Item").unwrap();
    let nodes = snapshot["nodes"].as_array().unwrap().chunks(7);
    assert!(nodes.filter(|node| node[1] == item).count() >= 2);
    disconnect(ctx as usize);
    crate::engine::forget(ctx);
  }
}
