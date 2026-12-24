use super::{source_map::SourceMap, *};

pub(super) fn debugger(args: &Value, reply: &Reply) -> Result<Option<Value>> {
  let action = args["action"].as_str().context("Expected an action")?;
  let paused = STATE.with_borrow(|state| state.paused.as_ref().map(|(ctx, _)| *ctx));
  if matches!(
    action,
    "state" | "resume" | "step_over" | "step_into" | "step_out"
  ) && let Some(ctx) = paused
  {
    ensure!(target(args)? == ctx, "A different context is paused");
  }
  let text = match action {
    "state" => return state(args).map(Some),
    "resume" | "step_over" | "step_into" | "step_out" => {
      let ctx = paused.context("The app is not paused")?;
      let method = match action {
        "resume" => "Debugger.resume",
        "step_over" => "Debugger.stepOver",
        "step_into" => "Debugger.stepInto",
        _ => "Debugger.stepOut",
      };
      if action != "resume" {
        STATE.with_borrow_mut(|state| state.stepping = Some(reply.clone()));
      }
      if let Err(error) = request(ctx, method, json!({})) {
        STATE.with_borrow_mut(|state| state.stepping = None);
        return Err(error);
      }
      if action != "resume" {
        return Ok(None);
      }
      "Resumed.".into()
    }
    "pause" => {
      let ctx = target(args)?;
      debug(ctx)?;
      request(ctx, "Debugger.pause", json!({}))?;
      "The debugger pauses at the next statement that runs. Make the app run code, then use action state.".into()
    }
    "exceptions" => {
      let ctx = target(args)?;
      let mode = args
        .get("state")
        .map(|v| v.as_str().unwrap_or(""))
        .unwrap_or("uncaught");
      ensure!(
        matches!(mode, "none" | "uncaught" | "all"),
        "Expected none, uncaught or all for state"
      );
      debug(ctx)?;
      request(ctx, "Debugger.setPauseOnExceptions", json!({"state": mode}))?;
      format!("Pause on exceptions: {mode}.")
    }
    "break" => {
      let ctx = target(args)?;
      breakpoint(ctx, args)?
    }
    "watch" | "unwatch" => {
      let ctx = target(args)?;
      let expression = args["expression"].as_str().filter(|s| !s.trim().is_empty());
      ensure!(
        expression.is_some() || (action == "unwatch" && args.get("expression").is_none()),
        "Expected an expression"
      );
      debug(ctx)?;
      STATE
        .with_borrow_mut(|state| {
          let watches = &mut state.sessions.get_mut(&ctx)?.watches;
          match expression {
            Some(expression) if action == "watch" => {
              if !watches.iter().any(|watch| watch == expression) {
                watches.push(expression.into());
              }
            }
            _ => watches.retain(|watch| expression.is_some_and(|expression| expression != watch)),
          }
          Some(format!("Watching {} expression(s).", watches.len()))
        })
        .context("No debugger session")?
    }
    "clear" => {
      let ctx = target(args)?;
      let id = args
        .get("id")
        .map(|id| id.as_str().context("Expected a breakpoint id"))
        .transpose()?;
      let ids = STATE.with_borrow(|state| {
        state
          .sessions
          .get(&ctx)
          .into_iter()
          .flat_map(|session| &session.breakpoints)
          .filter(|(found, _)| id.is_none_or(|id| id == found))
          .map(|(id, _)| id.clone())
          .collect::<Vec<_>>()
      });
      for id in &ids {
        request(
          ctx,
          "Debugger.removeBreakpoint",
          json!({"breakpointId": id}),
        )?;
        STATE.with_borrow_mut(|state| {
          if let Some(session) = state.sessions.get_mut(&ctx) {
            session.breakpoints.retain(|(found, _)| found != id);
          }
        });
      }
      format!("Removed {} breakpoint(s).", ids.len())
    }
    _ => bail!("Unknown debugger action: {action}"),
  };
  Ok(Some(text.into()))
}

fn breakpoint(ctx: usize, args: &Value) -> Result<String> {
  let url = args["url"]
    .as_str()
    .filter(|s| !s.trim().is_empty())
    .context("Expected a url")?;
  let position = |value: &Value| {
    value
      .as_u64()
      .filter(|n| (1..=i32::MAX as u64).contains(n))
      .map(|n| n as u32 - 1)
  };
  let line = position(&args["line"]).context("Expected a positive line number")?;
  let column = match args.get("column") {
    Some(value) => position(value).context("Expected a positive column number")?,
    None => 0,
  };
  for field in ["log", "condition"] {
    ensure!(
      args.get(field).is_none_or(Value::is_string),
      "Expected a string for {field}"
    );
  }
  debug(ctx)?;
  // A logpoint is a condition that logs and is always false, as in Chrome.
  let condition = match (args["condition"].as_str(), args["log"].as_str()) {
    (condition, Some(log)) => format!(
      "({}\n)&&(console.log({log}\n),false)",
      condition.unwrap_or("true")
    ),
    (condition, None) => condition.unwrap_or("").into(),
  };
  let options = json!({"condition": condition});
  let wanted = url
    .strip_prefix("file://")
    .unwrap_or(url)
    .trim_start_matches("./")
    .replace('\\', "/");
  let absolute = std::path::absolute(&wanted)
    .map(|path| path.to_string_lossy().replace('\\', "/"))
    .unwrap_or_default();
  let matches = |source: &str| {
    let source = source
      .strip_prefix("file://")
      .unwrap_or(source)
      .replace('\\', "/");
    source == absolute || source == wanted || source.ends_with(&format!("/{wanted}"))
  };
  let locations: Vec<(String, u32, u32)> = STATE.with_borrow(|state| {
    let Some(session) = state.sessions.get(&ctx) else {
      return Vec::new();
    };
    // Several scripts can map to the same HTML file. Don't also break in every later script.
    let mut locations = Vec::new();
    let mut best = (u32::MAX, true, u32::MAX);
    for (id, script) in &session.scripts {
      // A module that maps only to its own URL needs no disk read for other source files.
      if script.raw.borrow().starts_with("omapp-map:own:") && !matches(&script.url) {
        continue;
      }
      let Some(((row, col), (original, offset))) =
        source_map(script).and_then(|map| map.generated(matches, line, column))
      else {
        continue;
      };
      let distance = (original, offset < column, offset.abs_diff(column));
      if distance < best {
        best = distance;
        locations.clear();
      }
      if distance == best {
        locations.push((id.clone(), row, col));
      }
    }
    locations
  });
  let mut placed = Vec::new();
  if locations.is_empty() {
    let pattern: String = wanted
      .chars()
      .flat_map(|c| {
        if c.is_ascii_alphanumeric() || c == '/' {
          vec![c]
        } else {
          vec!['\\', c]
        }
      })
      .collect();
    let response = request(
      ctx,
      "Debugger.setBreakpointByUrl",
      json!({"lineNumber": line, "columnNumber": column, "urlRegex": format!("{pattern}$"), "options": options}),
    )?;
    let id = response["breakpointId"].as_str().unwrap_or("").to_owned();
    let found = response["locations"].as_array().map_or(0, Vec::len);
    placed.push((
      id,
      format!(
        "{url}:{} ({found} loaded script(s) match; scripts loaded later match by URL)",
        line + 1
      ),
    ));
  }
  for (script, generated, generated_column) in locations {
    let response = request(
      ctx,
      "Debugger.setBreakpoint",
      json!({"location": {"scriptId": script, "lineNumber": generated, "columnNumber": generated_column}, "options": options}),
    )?;
    let at = STATE.with_borrow(|state| location(state, &response["actualLocation"]));
    placed.push((
      response["breakpointId"].as_str().unwrap_or("").to_owned(),
      at,
    ));
  }
  let text = placed
    .iter()
    .map(|(id, at)| format!("Breakpoint {id} at {at}"))
    .collect::<Vec<_>>()
    .join("\n");
  STATE.with_borrow_mut(|state| {
    if let Some(session) = state.sessions.get_mut(&ctx) {
      session.breakpoints.extend(placed);
    }
  });
  Ok(text)
}

pub(super) fn state(args: &Value) -> Result<Value> {
  pump();
  let Some((ctx, paused)) = STATE.with_borrow(|state| state.paused.clone()) else {
    ensure!(args.get("frame").is_none(), "The app is not paused");
    let ctx = if args["window"].is_null() {
      context(Role::Main)
    } else {
      Some(target(args)?)
    };
    let breakpoints = STATE.with_borrow(|state| {
      ctx
        .and_then(|ctx| state.sessions.get(&ctx))
        .into_iter()
        .flat_map(|session| &session.breakpoints)
        .map(|(id, at)| format!("\n  {id} at {at}"))
        .collect::<String>()
    });
    return Ok(
      format!(
        "Running. Breakpoints:{}",
        if breakpoints.is_empty() {
          " none"
        } else {
          &breakpoints
        }
      )
      .into(),
    );
  };
  let frames = paused["callFrames"].as_array().cloned().unwrap_or_default();
  let mut text = format!("Paused ({})", paused["reason"].as_str().unwrap_or("pause"));
  if let Some(description) = paused["data"]["description"].as_str() {
    text += &format!(": {description}");
  }
  STATE.with_borrow(|state| {
    for (index, frame) in frames.iter().enumerate().take(30) {
      text += &format!(
        "\n#{index} {}  {}",
        name(frame),
        location(state, &frame["location"])
      );
    }
  });
  let frame = frames
    .get(args["frame"].as_u64().unwrap_or(0) as usize)
    .context("No such call frame")?;
  let watches = STATE.with_borrow(|state| {
    state
      .sessions
      .get(&ctx)
      .map(|session| session.watches.clone())
  });
  if let Some(watches) = watches.filter(|watches| !watches.is_empty()) {
    text += "\nWatch:";
    for expression in watches {
      let value = request(
        ctx,
        "Debugger.evaluateOnCallFrame",
        json!({"callFrameId": frame["callFrameId"], "expression": expression, "objectGroup": "mcp", "generatePreview": true}),
      )
      .map(|response| {
        let value = short(&response["result"]);
        match response["wasThrown"] == true {
          true => format!("Uncaught {value}"),
          false => value,
        }
      });
      text += &format!(
        "\n  {expression} = {}",
        value.unwrap_or_else(|error| format!("{error:#}"))
      );
    }
    let _ = request(
      ctx,
      "Runtime.releaseObjectGroup",
      json!({"objectGroup": "mcp"}),
    );
  }
  for scope in frame["scopeChain"].as_array().into_iter().flatten() {
    let kind = scope["type"].as_str().unwrap_or("scope");
    let Some(id) = scope["object"]["objectId"]
      .as_str()
      .filter(|_| !matches!(kind, "global" | "globalLexicalEnvironment"))
    else {
      continue;
    };
    let properties = request(
      ctx,
      "Runtime.getProperties",
      json!({"objectId": id, "ownProperties": true, "generatePreview": true}),
    )?;
    let variables: String = properties["properties"]
      .as_array()
      .into_iter()
      .flatten()
      .filter(|property| {
        property["name"]
          .as_str()
          .is_some_and(|name| !name.starts_with("$omapp") && name != "$out")
      })
      .take(50)
      .map(|property| {
        format!(
          "\n  {} = {}",
          property["name"].as_str().unwrap_or("?"),
          short(&property["value"])
        )
      })
      .collect();
    if !variables.is_empty() {
      text += &format!(
        "\n{kind}{}:{variables}",
        scope["name"]
          .as_str()
          .map(|name| format!(" {name}"))
          .unwrap_or_default()
      );
    }
  }
  Ok(text.into())
}

pub(super) fn name(frame: &Value) -> &str {
  frame["functionName"]
    .as_str()
    .filter(|name| !name.is_empty())
    .unwrap_or("(anonymous)")
}

fn short(object: &Value) -> String {
  let text = match (object["type"].as_str(), object.get("value")) {
    (Some("undefined"), _) => "undefined".into(),
    (_, Some(value)) => value.to_string(),
    _ => match object["preview"]["properties"].as_array() {
      Some(properties) => {
        let array = object["subtype"] == "array";
        let items = properties.iter().map(|property| {
          let value = property["value"].as_str().unwrap_or("");
          let value = if property["type"] == "string" {
            json!(value).to_string()
          } else {
            value.to_owned()
          };
          if array {
            value
          } else {
            format!("{}: {value}", property["name"].as_str().unwrap_or(""))
          }
        });
        let mut items: Vec<_> = items.collect();
        if object["preview"]["overflow"] == true {
          items.push("…".into());
        }
        let (open, close) = if array { ("[", "]") } else { ("{", "}") };
        let class = object["className"]
          .as_str()
          .filter(|class| *class != "Object" && !array);
        format!(
          "{}{open}{}{close}",
          class.map(|class| format!("{class} ")).unwrap_or_default(),
          items.join(", ")
        )
      }
      None => object["description"]
        .as_str()
        .unwrap_or("?")
        .lines()
        .next()
        .unwrap_or("")
        .into(),
    },
  };
  if text.len() > 300 {
    format!("{}…", &text[..text.floor_char_boundary(300)])
  } else {
    text
  }
}

pub(super) fn location(state: &State, location: &Value) -> String {
  let id = location["scriptId"].as_str().unwrap_or("");
  let line = location["lineNumber"].as_i64().unwrap_or(0).max(0) as u32;
  let column = location["columnNumber"].as_i64().unwrap_or(0).max(0) as u32;
  let Some(script) = state
    .sessions
    .values()
    .find_map(|session| session.scripts.get(id))
  else {
    return if id == "4294967295" {
      "[native code]".into()
    } else {
      format!("script {id}:{}:{}", line + 1, column + 1)
    };
  };
  if let Some(map) = source_map(script)
    && let Some((source, line, column)) = map.original(line, column)
  {
    return format!(
      "{}:{}:{}",
      source.strip_prefix("file://").unwrap_or(source),
      line + 1,
      column + 1
    );
  }
  format!("{}:{}:{}", script.url, line + 1, column + 1)
}

pub(super) fn source_map(script: &Script) -> Option<Rc<SourceMap>> {
  script
    .map
    .get_or_init(|| SourceMap::parse(&script.raw.take()).map(Rc::new))
    .clone()
}

#[cfg(test)]
mod tests {
  use super::super::tests::{SENT, event, fake, result};
  use super::*;

  fn call(args: Value) -> Result<String> {
    let (reply, _) = mpsc::channel();
    Ok(debugger(&args, &reply)?.map_or(String::new(), |text| text.as_str().unwrap().to_owned()))
  }

  fn sent(method: &str) -> Vec<Value> {
    SENT.with_borrow(|sent| {
      (sent.iter())
        .filter(|message| message["method"] == method)
        .map(|message| message["params"].clone())
        .collect()
    })
  }

  #[test]
  fn invalid_arguments_do_not_change_the_debugger() {
    fake();
    for value in [json!(0), json!(-1), json!(4294967296u64), json!("1")] {
      assert!(call(json!({"action":"break","url":"a.js","line":value})).is_err());
      assert!(call(json!({"action":"break","url":"a.js","line":1,"column":value})).is_err());
    }
    assert!(call(json!({"action":"exceptions","state":"invalid"})).is_err());
    assert!(call(json!({"action":"clear","id":null})).is_err());
    assert!(call(json!({"action":"unwatch","expression":false})).is_err());
    assert!(SENT.with_borrow(Vec::is_empty));
  }

  #[test]
  fn breakpoints_by_url_and_logpoints_are_listed_and_cleared() {
    fake();
    result(
      "Debugger.setBreakpointByUrl",
      json!({"breakpointId": "b1", "locations": [{}]}),
    );
    let text =
      call(json!({"action": "break", "url": "./src/app.ts", "line": 12, "log": "'x is', x"}))
        .unwrap();
    let at = "./src/app.ts:12 (1 loaded script(s) match; scripts loaded later match by URL)";
    assert_eq!(text, format!("Breakpoint b1 at {at}"));
    assert_eq!(
      sent("Debugger.setBreakpointByUrl"),
      [
        json!({"lineNumber": 11, "columnNumber": 0, "urlRegex": "src/app\\.ts$", "options": {"condition": "(true\n)&&(console.log('x is', x\n),false)"}})
      ]
    );
    assert_eq!(sent("Debugger.enable").len(), 1);
    assert_eq!(
      state(&json!({})).unwrap(),
      format!("Running. Breakpoints:\n  b1 at {at}")
    );
    assert_eq!(
      call(json!({"action": "clear"})).unwrap(),
      "Removed 1 breakpoint(s)."
    );
    assert_eq!(
      sent("Debugger.removeBreakpoint"),
      [json!({"breakpointId": "b1"})]
    );
    assert_eq!(state(&json!({})).unwrap(), "Running. Breakpoints: none");
    let error = |args| format!("{:#}", call(args).unwrap_err());
    assert_eq!(
      error(json!({"action": "step_over"})),
      "The app is not paused"
    );
    assert_eq!(error(json!({"action": "watch"})), "Expected an expression");
    assert_eq!(
      error(json!({"action": "jump"})),
      "Unknown debugger action: jump"
    );
  }

  #[test]
  fn a_breakpoint_in_html_matches_only_the_nearest_script() {
    fake();
    call(json!({"action": "exceptions"})).unwrap();
    for (id, mappings) in [("1", "AAII"), ("2", "AAIY"), ("3", "AAOI")] {
      let map = json!({"sources": ["/app/index.html"], "mappings": mappings});
      event(
        "Debugger.scriptParsed",
        json!({"scriptId": id, "sourceMapURL": format!("data:,{map}")}),
      );
    }
    for (column, id) in [(1, "1"), (13, "2")] {
      call(json!({"action": "break", "url": "index.html", "line": 5, "column": column})).unwrap();
      assert_eq!(
        sent("Debugger.setBreakpoint").last().unwrap()["location"]["scriptId"],
        id
      );
    }
    assert_eq!(sent("Debugger.setBreakpoint").len(), 2);
  }

  #[test]
  fn a_pause_shows_source_mapped_frames_watches_and_variables() {
    fake();
    assert_eq!(
      call(json!({"action": "exceptions"})).unwrap(),
      "Pause on exceptions: uncaught."
    );
    // Generated line 1 column 4 comes from line 0 column 4 of it's.ts, and line 2 column 0 from line 1 column 4.
    let map = "data:,%7B%22sources%22%3A%5B%22%2Fapp%2Fit%27s.ts%22%5D%2C%22mappings%22%3A%22%3BAAAA%2CIAAI%3BAACA%22%7D";
    event(
      "Debugger.scriptParsed",
      json!({"scriptId": "5", "url": "file:///app/out.js", "sourceMapURL": map}),
    );
    result(
      "Debugger.setBreakpoint",
      json!({"breakpointId": "b2", "actualLocation": {"scriptId": "5", "lineNumber": 1, "columnNumber": 4}}),
    );
    let text =
      call(json!({"action": "break", "url": "/app/it's.ts", "line": 1, "column": 5})).unwrap();
    assert_eq!(text, "Breakpoint b2 at /app/it's.ts:1:5");
    assert_eq!(
      sent("Debugger.setBreakpoint")[0]["location"],
      json!({"scriptId": "5", "lineNumber": 1, "columnNumber": 4})
    );
    call(json!({"action": "watch", "expression": "n"})).unwrap();
    call(json!({"action": "watch", "expression": "boom"})).unwrap();
    assert_eq!(
      call(json!({"action": "unwatch", "expression": "boom"})).unwrap(),
      "Watching 1 expression(s)."
    );
    call(json!({"action": "watch", "expression": "boom"})).unwrap();

    event(
      "Debugger.paused",
      json!({"reason": "other", "callFrames": [
        {"callFrameId": "f0", "functionName": "run", "location": {"scriptId": "5", "lineNumber": 2, "columnNumber": 0},
         "scopeChain": [{"type": "local", "object": {"objectId": "s1"}}, {"type": "global", "object": {"objectId": "g"}}]},
        {"callFrameId": "f1", "functionName": "", "location": {"scriptId": "4294967295", "lineNumber": 0, "columnNumber": 0}, "scopeChain": []},
      ]}),
    );
    result(
      "Debugger.evaluateOnCallFrame",
      json!({"result": {"type": "number", "value": 3}}),
    );
    result(
      "Debugger.evaluateOnCallFrame",
      json!({"result": {"type": "object", "description": "Error: x\n    at run"}, "wasThrown": true}),
    );
    result(
      "Runtime.getProperties",
      json!({"properties": [
        {"name": "items", "value": {"type": "object", "subtype": "array", "preview": {"overflow": true, "properties": [{"type": "number", "value": "1"}, {"type": "string", "value": "a"}]}}},
        {"name": "$omappHidden", "value": {"type": "number", "value": 1}},
        {"name": "user", "value": {"type": "object", "className": "User", "preview": {"properties": [{"name": "id", "type": "number", "value": "7"}]}}},
        {"name": "f", "value": {"type": "function", "description": "function f() {\n}"}},
        {"name": "u", "value": {"type": "undefined"}},
      ]}),
    );
    assert_eq!(
      state(&json!({})).unwrap(),
      "Paused (other)\n#0 run  /app/it's.ts:2:5\n#1 (anonymous)  [native code]\nWatch:\n  n = 3\n  boom = Uncaught Error: x\nlocal:\n  items = [1, \"a\", …]\n  user = User {id: 7}\n  f = function f() {\n  u = undefined"
    );
    assert_eq!(sent("Runtime.getProperties").len(), 1);
    assert_eq!(
      format!("{:#}", state(&json!({"frame": 2})).unwrap_err()),
      "No such call frame"
    );

    assert_eq!(call(json!({"action": "resume"})).unwrap(), "Resumed.");
    assert_eq!(sent("Debugger.resume").len(), 1);
    event("Debugger.resumed", json!({}));
    assert_eq!(
      state(&json!({})).unwrap(),
      "Running. Breakpoints:\n  b2 at /app/it's.ts:1:5"
    );
  }

  #[test]
  fn long_values_are_cut_at_a_char_boundary() {
    let text = short(&json!({"type": "string", "value": "é".repeat(400)}));
    assert!(
      text.ends_with('…') && text.len() <= 300 + '…'.len_utf8(),
      "{text}"
    );
    assert_eq!(
      short(&json!({"type": "object", "description": "Map(2)"})),
      "Map(2)"
    );
  }
}
