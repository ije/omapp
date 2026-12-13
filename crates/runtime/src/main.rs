// A packaged app must not open a console window.
#![windows_subsystem = "windows"]
use anyhow::Context;

fn main() {
  // A GUI program gets no console. Without redirected output, use the console of the terminal that started it.
  #[cfg(windows)]
  unsafe {
    #[link(name = "kernel32")]
    unsafe extern "system" {
      fn GetStdHandle(id: u32) -> isize;
      fn AttachConsole(process: u32) -> i32;
    }
    // STD_OUTPUT_HANDLE and ATTACH_PARENT_PROCESS.
    if matches!(GetStdHandle(-11i32 as u32), 0 | -1) {
      AttachConsole(u32::MAX);
    }
  }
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
    let mut devtools = false;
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
      let mut args = std::env::args().peekable();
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
      } else if arg == "--devtools" {
        devtools = true;
      } else if let Some(port) = arg.strip_prefix("--devtools-mcp=") {
        mcp = Some(port.parse().context("Invalid devtools MCP port")?);
      } else if let Some(fd) = arg.strip_prefix("--bundle-fd=") {
        bundle_fd = Some(fd.parse().context("Invalid bundle descriptor")?);
      } else {
        anyhow::ensure!(
          directory.is_none() && !arg.starts_with('-'),
          "Usage: omapp-runtime [directory | --bundle-fd=<descriptor>] [--check] [--devtools] [--devtools-mcp=<port>] [-- <arguments>]"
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
      (bundle, Some(input))
    } else {
      let directory = directory.unwrap_or(home);
      (omapp_runtime::bundle::read(&directory)?, None)
    };
    let app = omapp_runtime::desktop::Desktop::from_bundle(bundle)?;
    if let Some(input) = input {
      app.reload_from(input);
    }
    if check {
      app.check()
    } else {
      app.run(devtools, mcp)
    }
  })();
  match result {
    Ok(code) => omapp_runtime::desktop::exit(code),
    Err(error) => {
      eprintln!("omapp: {error:#}");
      std::process::exit(1);
    }
  }
}
