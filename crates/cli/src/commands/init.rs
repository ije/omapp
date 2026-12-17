use anyhow::{Context, Result, ensure};
use crossterm::{
  cursor::MoveUp,
  event::{self, KeyCode, KeyModifiers},
  execute, terminal,
};
use std::{
  fs,
  io::{self, IsTerminal, Write},
  path::Path,
};

type Files = &'static [(&'static str, &'static [u8])];
const TEMPLATES: &[(&str, Files)] = include!(concat!(env!("OUT_DIR"), "/templates.rs"));
const FRAMEWORKS: &[(&str, &str)] = &[
  ("vanilla", "Vanilla (TS)"),
  ("react", "React (TSX)"),
  ("preact", "Preact + Signals (TSX)"),
  ("vue", "Vue (.vue + TS)"),
  ("svelte", "Svelte (.svelte + TS)"),
  ("solid", "Solid 2 (TSX + JSX)"),
];

pub fn run(directory: &Path, template: Option<&str>) -> Result<i32> {
  ensure!(
    !directory.exists() || fs::read_dir(directory)?.next().is_none(),
    "{} is not empty",
    directory.display()
  );
  let template = if let Some(name) = template {
    name
  } else {
    let mut term = io::stderr().lock();
    ensure!(
      io::stdin().is_terminal() && term.is_terminal(),
      "Use --template <name> to select a framework without a terminal"
    );
    struct RawMode;
    impl Drop for RawMode {
      fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
      }
    }
    terminal::enable_raw_mode()?;
    let _raw = RawMode;
    let mut selected = 0;
    let count = FRAMEWORKS.len();
    write!(
      term,
      "Select a framework (↑/↓ to move, Enter to confirm)\r\n"
    )?;
    'menu: loop {
      for (i, (_, label)) in FRAMEWORKS.iter().enumerate() {
        let marker = if i == selected { ">" } else { " " };
        write!(term, "  {marker} {label}\r\n")?;
      }
      term.flush()?;
      loop {
        let Some(key) = event::read()?.as_key_press_event() else {
          continue;
        };
        match key.code {
          KeyCode::Up => selected = (selected + count - 1) % count,
          KeyCode::Down => selected = (selected + 1) % count,
          KeyCode::Enter => break 'menu FRAMEWORKS[selected].0,
          KeyCode::Esc => return Ok(130),
          KeyCode::Char('c' | 'd') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            return Ok(130);
          }
          _ => continue,
        }
        execute!(term, MoveUp(count as u16))?;
        break;
      }
    }
  };
  let templates = || {
    TEMPLATES
      .iter()
      .filter(|(name, _)| *name != "rust" || crate::rust::sdk().is_some())
  };
  let (_, files) = templates()
    .find(|(name, _)| *name == template)
    .with_context(|| {
      format!(
        "Unknown template {template:?}; expected {}",
        templates()
          .map(|(name, _)| *name)
          .collect::<Vec<_>>()
          .join(", ")
      )
    })?;
  let name = std::path::absolute(directory)?
    .file_name()
    .context("Missing app folder name")?
    .to_string_lossy()
    .into_owned();
  let npm = template != "rust";
  for (path, bytes) in *files {
    let path = directory.join(path);
    fs::create_dir_all(path.parent().unwrap())?;
    if path.ends_with("package.json") && path.parent() == Some(directory) {
      let mut package: serde_json::Value = serde_json::from_slice(bytes)?;
      package["name"] = name.as_str().into();
      package.as_object_mut().unwrap().shift_remove("productName");
      if npm {
        let dev = &mut package["devDependencies"];
        dev["omapp"] = env!("CARGO_PKG_VERSION").into();
        dev["typescript"] = "^6".into();
        dev["@types/node"] = "^24".into();
        if template == "react" {
          dev["@types/react"] = "^19".into();
          dev["@types/react-dom"] = "^19".into();
        }
      }
      fs::write(&path, serde_json::to_string_pretty(&package)? + "\n")?;
    } else {
      fs::write(&path, bytes)?;
    }
  }
  println!(
    "omapp: created {} from the {template} template\n",
    directory.display()
  );
  if directory != Path::new(".") {
    println!("  cd {}", directory.display());
  }
  if npm {
    println!("  npm install\n  npm run dev");
  } else {
    println!("  omapp dev");
  }
  Ok(0)
}
