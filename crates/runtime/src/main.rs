// A packaged app must not open a console window.
#![windows_subsystem = "windows"]
use anyhow::Context;

fn main() {
  #[cfg(windows)]
  omapp_runtime::attach_console();
  // Release builds abort on a panic. Debug builds do the same after the message, or a panic on the render thread
  // leaves a page that does not answer, and a test sees only its timeout.
  #[cfg(debug_assertions)]
  {
    let print = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
      print(info);
      std::process::abort();
    }));
  }
  renderer::trace("start");
  let result = (|| -> anyhow::Result<i32> {
    let mut check = false;
    let mut perf_hub = false;
    let mut mcp = None;
    let mut directory = None;
    let mut bundle_fd = None;
    let mut home = std::env::current_exe()?
      .canonicalize()?
      .parent()
      .unwrap()
      .to_owned();
    if home.ends_with("Contents/MacOS") {
      home = home.parent().unwrap().join("Resources");
    }
    let packaged = home.join("app.bundle").is_file();
    if std::env::var_os("ELECTRON_RUN_AS_NODE")
      .is_some_and(|value| !value.is_empty() && value != "0")
    {
      let mut args = std::env::args_os()
        .map(|arg| arg.to_string_lossy().into_owned())
        .peekable();
      let mut argv = vec![args.next().unwrap_or_default()];
      while let Some(arg) = args.next_if(|arg| arg.starts_with('-')) {
        if arg == "--require" || arg == "-r" {
          args.next();
        }
      }
      argv.extend(args);
      // A built app runs only its own scripts. Otherwise anyone could run code as the app with a variable.
      let bundle = match std::env::var_os("OMAPP_DEV_BUNDLE").filter(|_| !packaged) {
        Some(path) => {
          serde_json::from_slice(&std::fs::read(path).context("Cannot read the app bundle")?)
            .context("Cannot read the app bundle")?
        }
        None => omapp_runtime::bundle::read(&home)?,
      };
      return omapp_runtime::node::script::run(bundle, argv);
    }
    for os in std::env::args_os().skip(1).filter(|_| !packaged) {
      let arg = os.to_string_lossy();
      if arg == "--" {
        break;
      } else if arg == "--check" {
        check = true;
      } else if arg == "--perf-hub" {
        perf_hub = true;
      } else if arg == "--headless" {
        omapp_runtime::desktop::set_headless();
      } else if let Some(port) = arg.strip_prefix("--devtools-mcp=") {
        mcp = Some(port.parse().context("Invalid devtools MCP port")?);
        omapp_runtime::engine::enable_debugger();
      } else if let Some(fd) = arg.strip_prefix("--bundle-fd=") {
        bundle_fd = Some(fd.parse().context("Invalid bundle descriptor")?);
      } else {
        anyhow::ensure!(
          directory.is_none() && !arg.starts_with('-'),
          "Usage: omapp-runtime [directory | --bundle-fd=<descriptor>] [--check] [--headless] [--perf-hub] [--devtools-mcp=<port>] [-- <arguments>]"
        );
        directory = Some(std::path::PathBuf::from(&os));
      }
    }
    let (bundle, input) = if let Some(fd) = bundle_fd {
      anyhow::ensure!(
        directory.is_none(),
        "Cannot use a directory with --bundle-fd"
      );
      let (bundle, input) =
        omapp_runtime::bundle::from_descriptor(fd).context("Cannot read the app bundle")?;
      anyhow::ensure!(bundle.files.contains_key("app.js"), "Missing app.js");
      (bundle, input)
    } else {
      let directory = directory.unwrap_or(home);
      (omapp_runtime::bundle::read(&directory)?, None)
    };
    let app = omapp_runtime::desktop::Desktop::load_bundle(bundle, !check)?;
    if let Some(input) = input {
      app.reload_from(input);
    }
    if check {
      app.check()
    } else {
      app.run(perf_hub, mcp)
    }
  })();
  match result {
    Ok(code) => omapp_runtime::desktop::exit(code),
    Err(error) => {
      eprintln!("omapp: {error:#}");
      #[cfg(windows)]
      omapp_runtime::error_box(&format!("{error:#}"));
      std::process::exit(1);
    }
  }
}
