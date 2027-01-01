//! The operations of terminal sessions for page and preload scripts.

use crate::render::media::terminal::{KILL, Terminal};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

const SIGNALS: [(&str, i32); 5] = [
  ("SIGHUP", 1),
  ("SIGINT", 2),
  ("SIGQUIT", 3),
  ("SIGKILL", 9),
  ("SIGTERM", 15),
];

/// Runs an operation of a terminal session for the page, or for its preload script.
pub(crate) fn call(
  store: &mut crate::render::Store,
  id: u64,
  preload: bool,
  op: &str,
  args: &Value,
) -> Result<Value> {
  ensure!(
    store.app.features.has(crate::bundle::Feature::Terminal),
    "The terminal feature is disabled. Add \"terminal\" to \"features\" in package.json"
  );
  // Only a preload script starts programs, and only the page has elements.
  ensure!(
    if preload {
      op != "attach"
    } else {
      !matches!(op, "create" | "spawn")
    },
    "terminal.{op} is unavailable in this context"
  );
  let page = store.pages.get_mut(&id).context("Window is closed")?;
  let state = &mut page.state;
  let terminals = state.media.terminals.clone();
  let session = args[0].as_u64().unwrap_or(0) as u32;
  let number = |index: usize| args[index].as_f64().unwrap_or(0.);
  // Programs ask for the colors also before the first frame, or in a hidden window that has none.
  let themed = op == "measure"
    || op == "write"
      && number(1) == 2.
      && (terminals.borrow_mut().get(session)).is_some_and(|terminal| !terminal.themed());
  let mut look = None;
  // The cells that have room in the box of the element, which can be hidden from the screen, and their size.
  let room = (themed || op == "resize" && number(1) == 0.)
    .then(|| terminals.borrow().node(session))
    .flatten()
    .and_then(|node| {
      let viewport = *store.viewports.get(&id).unwrap_or(&[800., 600.]);
      let styles = state.restyle(&mut page.doc, viewport);
      let units = state.units(&styles, node);
      look = themed.then(|| {
        let selection = styles.extras(node).selection.as_ref();
        crate::render::paint::terminal::look(&styles.values[node], selection, &units)
      });
      let rect = *state.geometry.mirror.get(&node)?;
      let parent = page.doc.nodes[node].parent?;
      let width = state
        .geometry
        .mirror
        .get(&parent)
        .map_or(viewport[0], |rect| rect[2]);
      let [top, right, bottom, left] =
        crate::render::element::query::insets(&page.doc, &styles, node, width);
      Terminal::cells(
        [rect[2] - left - right, rect[3] - top - bottom],
        crate::render::paint::terminal::cell(&styles.values[node], &units),
      )
    });
  let mut terminals = terminals.borrow_mut();
  let terminals = &mut *terminals;
  let world = usize::from(preload);
  if op == "poll" {
    let (changed, events) = terminals.poll(world);
    page.dirty |= changed;
    return Ok(json!(events));
  }
  // A string is a command line for the login shell of the user.
  let program = || -> Result<_> {
    let argv = match &args[1] {
      Value::String(command) => vec![command.as_str()],
      list => list
        .as_array()
        .into_iter()
        .flatten()
        .map(|arg| arg.as_str().context("Expected argument strings"))
        .collect::<Result<Vec<_>>>()?,
    };
    let argv: Vec<String> = argv.into_iter().map(str::to_owned).collect();
    let env = args[2]["env"]
      .as_object()
      .into_iter()
      .flatten()
      .map(|(key, value)| match value {
        Value::Null => Ok(key.clone()),
        value => Ok(format!(
          "{key}={}",
          value.as_str().context("Expected environment strings")?
        )),
      })
      .collect::<Result<Vec<_>>>()?;
    Ok((
      argv,
      args[1].is_string(),
      env,
      args[2]["cwd"].as_str().unwrap_or(""),
    ))
  };
  match op {
    "create" => {
      let mut terminal = Terminal::new()?;
      if let Some(bytes) = args[2].get("scrollback").filter(|bytes| !bytes.is_null()) {
        let bytes = bytes.as_f64().filter(|bytes| *bytes >= 0.);
        terminal.scrollback(bytes.context("scrollback must be a byte count")?);
      }
      for (name, value) in args[2]["options"].as_object().into_iter().flatten() {
        terminal.option(name, Some(value))?;
      }
      if args[2]["files"] == true {
        terminal.read_files(Some(world));
      }
      if args[0] != true {
        let (argv, shell, env, cwd) = program()?;
        terminal.spawn(&argv, shell, &env, cwd)?;
      }
      return Ok(json!(terminals.create(terminal)));
    }
    "attach" => {
      let node = args[0].as_u64().context("Invalid node")? as usize;
      ensure!(
        page
          .doc
          .nodes
          .get(node)
          .is_some_and(|node| node.tag == "terminal"),
        "Expected a terminal element"
      );
      terminals.attach(node, args[1].as_u64().map(|session| session as u32))?;
      page.dirty = true;
      return Ok(Value::Null);
    }
    _ => {}
  }
  if op == "close" {
    terminals.close(session);
    page.dirty = true;
    return Ok(Value::Null);
  }
  if op == "events" {
    return Ok(json!(terminals.caused(session, world)));
  }
  let terminal = terminals.get(session);
  if op == "open" {
    return Ok(json!(
      terminal.map(|terminal| terminal.open_in(world)).is_some()
    ));
  }
  let terminal = terminal.context("The terminal session is closed")?;
  if let Some(look) = look {
    look.apply(terminal, false);
  }
  // Reads draw no frame, and neither does a pointer that only moves above the terminal.
  page.dirty |= !matches!(
    op,
    "info"
      | "version"
      | "text"
      | "rows"
      | "read"
      | "serialize"
      | "measure"
      | "option"
      | "link"
      | "track"
      | "tracked"
  ) && !(op == "mouse" && args[1] == 2 && args[6] != true);
  match op {
    "spawn" => {
      let (argv, shell, env, cwd) = program()?;
      return Ok(json!(terminal.spawn(&argv, shell, &env, cwd)?));
    }
    "write" => {
      terminal.write(number(1) as u32, crate::node::bytes(&args[2])?);
      let events = terminals.caused(session, world);
      return Ok(if events.is_empty() {
        Value::Null
      } else {
        json!(events)
      });
    }
    "limit" => {
      terminal.limit = [1, 2].map(|i| match number(i) as u16 {
        0 => u16::MAX,
        n => n,
      });
      terminal.refit(None, state.pixel_ratio);
    }
    "resize" => {
      terminal.held =
        (number(1) > 0.).then(|| [1, 2].map(|index| number(index).clamp(1., 2000.) as u16));
      terminal.refit(room, state.pixel_ratio);
    }
    "measure" => return Ok(json!(room.unwrap_or_else(|| terminal.room()))),
    "option" => return terminal.option(args[1].as_str().unwrap_or(""), args.get(2)),
    "files" => terminal.read_files((args[1] == true).then_some(world)),
    "file" => {
      let id = number(1) as u32;
      match &args[2] {
        Value::Null => terminal.file(id, 0, &[]),
        Value::Bool(true) => {
          ensure!(
            preload,
            "Only a preload script lets the terminal read a file"
          );
          terminal.file(id, 1, &[]);
        }
        bytes => terminal.file(id, 2, crate::node::bytes(bytes)?),
      }
    }
    "wheel" => terminal.wheel_rows(
      number(1) as f32,
      number(2) as u32,
      number(3) as f32,
      number(4) as f32,
    ),
    "read" => {
      return Ok(json!(terminal.read(
        args[1] == true,
        number(2),
        number(3),
        args[4] == true
      )));
    }
    "serialize" => return Ok(json!(terminal.serialize(number(1) as usize))),
    "link" => return terminal.link(number(1) as u32, number(2) as u32),
    "track" => return Ok(json!(terminal.track(number(1) as u32))),
    "tracked" => return Ok(json!(terminal.tracked(number(1) as u32, args[2] == true))),
    "mark" => {
      let marks = args[2]
        .as_array()
        .into_iter()
        .flatten()
        .map(|mark| {
          let mut numbers = [0; 7];
          for (index, number) in numbers.iter_mut().enumerate() {
            *number = match &mark[index] {
              Value::Bool(true) => 1,
              Value::String(color) => {
                let (color, _) = crate::css::value::color::color(color)
                  .with_context(|| format!("Expected a color: {color}"))?;
                1 << 24 | color
              }
              value => value.as_f64().unwrap_or(0.) as u32,
            };
          }
          Ok(numbers)
        })
        .collect::<Result<Vec<_>>>()?;
      return Ok(json!(terminal.mark(number(1) as u32, &marks)));
    }
    "key" => {
      let name = args[2].as_str().unwrap_or("");
      let text = args[3].as_str().unwrap_or("");
      return Ok(json!(terminal.key(
        number(1) as u32,
        name,
        number(4) as u32,
        text
      )));
    }
    "mouse" => {
      let result = terminal.mouse(
        number(1) as u32,
        number(2) as u32,
        number(3) as u32,
        number(4),
        number(5),
        args[6].as_bool().unwrap_or(false),
      );
      // The link under the pointer changed its underline.
      page.dirty |= result & 2 != 0;
      return Ok(json!(result & 1 != 0));
    }
    "control" => {
      let op = number(1) as u32;
      let value = match args[2].as_str() {
        Some(signal) if op == KILL => {
          SIGNALS
            .iter()
            .find(|(name, _)| *name == signal)
            .with_context(|| format!("Unsupported signal {signal}"))?
            .1 as f64
        }
        _ => number(2),
      };
      terminal.control(op, value);
    }
    "info" => return terminal.info(args[1] == true),
    "version" => return Ok(json!(terminal.version())),
    "text" => return Ok(json!(terminal.text(args[1].as_bool().unwrap_or(false)))),
    // The page parses the JSON, as a JavaScript value from Rust takes much longer for the whole scrollback.
    "rows" => return Ok(json!(terminal.rows(args[1] == true))),
    "select" => terminal.select([1, 2, 3, 4].map(|index| number(index) as u32)),
    "preedit" => terminal.set_preedit(args[1].as_str().unwrap_or("")),
    "compose" => {
      terminal.compose_at = args[1]
        .is_number()
        .then(|| [number(1) as u16, number(2) as u16]);
    }
    _ => bail!("Unknown terminal operation: {op}"),
  }
  Ok(Value::Null)
}
