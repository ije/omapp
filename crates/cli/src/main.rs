mod aot;
mod build_target;
mod bundler;
mod commands;
#[path = "../../../scripts/napi_exports.rs"]
#[allow(dead_code)]
mod napi_exports;
mod packaging;
mod rust;

use anyhow::{Context, Result, bail, ensure};
use build_target::BuildTarget;
use std::path::PathBuf;

fn main() {
  // Oxc recurses once for each level of nesting in the code, also on this thread. Build threads get the same stack.
  let result = std::thread::Builder::new()
    .stack_size(64 << 20)
    .spawn(run_cli)
    .map_err(anyhow::Error::from)
    .and_then(|thread| {
      thread
        .join()
        .unwrap_or_else(|_| Err(anyhow::anyhow!("Internal error")))
    });
  std::process::exit(match result {
    Ok(code) => code,
    Err(error) => {
      eprintln!("omapp: {error:#}");
      1
    }
  });
}

fn supports_aot(target: BuildTarget) -> bool {
  target.platform == "macos" && target.arch == "arm64"
    || target.platform == "linux" && matches!(target.arch, "x64" | "arm64")
}

fn run_cli() -> Result<i32> {
  let mut args = std::env::args_os()
    .skip(1)
    .map(|arg| arg.to_string_lossy().into_owned())
    .peekable();
  let command = args.next().unwrap_or_else(|| "--help".into());
  let help = match command.as_str() {
    "run" => "Usage: omapp run [entry] [options] [--] [app arguments]

Run the app in development. The entry is a file or a folder. For a folder, or with no entry,
the entry is main in package.json, else index.ts, index.mts, index.mjs or index.js.
Apps with type rust in package.json use Cargo for their main executable.
Other arguments after the entry, and all arguments after --, go to the app in process.argv.

Options:
  -W, --watch                 Restart when main code changes, and reload pages when only page code changes.
  -D, --devtools              Open Developer Tools.
  --enable-devtools-mcp       Serve devtools to agents at the printed URL, http://127.0.0.1:<port>/<token>,
                              over plain HTTP and MCP (<URL>/mcp).
  --devtools-mcp-port <port>  Port of the devtools server. Default 19876, 0 picks a free port.
  -h, --help                  Show this help.

Keys:
  Cmd+Alt+I, F12  Show or hide Developer Tools. Cmd+Alt+J opens the console and Cmd+Shift+C picks an element.
                  Ctrl+Shift+I, J and C on Windows and Linux.
  Cmd+Alt+F       Show or hide the FPS HUD of a window. Ctrl+Alt+F on Windows and Linux.

Environment:
  OMAPP_RUNTIME      A runtime executable to use.
  OMAPP_JSC_LIBRARY  A JavaScriptCore library to use.",
    "build" => "Usage: omapp build [entry] [options]

Build the app for distribution. The entry is found as for omapp run.
Bun JavaScriptCore is bundled with every app.

Options:
  --out-dir <directory>             Output directory. Default dist, or dist/<platform>-<arch> for an explicit target.
  --platform <macos|linux|windows>  Target platform. Default this machine.
  --arch <x64|arm64>                Target architecture. Default this machine.
  --target <platform>-<arch>        Target platform and architecture, like linux-x64. For another target than this
                                    machine, the build fetches the runtime package of the target from npm.
  --aot                             Compile the modules to native code in app.dylib (macOS arm64) or app.so (Linux).
                                    Needs a C compiler: xcrun clang (Xcode command line tools) on macOS, cc on Linux.
                                    Ignored with the jsExecute or httpImport feature.
  --sourcemap                       Write a source map for each script, like app.js.map, to the output directory.
  --analyze                         Print the size of each module, script, page and asset in the bundle.
  --dmg                             Also write <productName>.dmg of a macOS app, with hdiutil.
  --notarize <keychain profile>     Notarize a macOS app with notarytool and staple the ticket to it. The profile is
                                    one of xcrun notarytool store-credentials. Needs a signing identity.
  -h, --help                        Show this help.

Environment:
  OMAPP_RUNTIME      A runtime executable for the target, in place of the npm package of the target.
  OMAPP_NPM_REGISTRY The npm registry of the runtime packages. Default npm_config_registry, else npmjs.org.
  OMAPP_JSC_LIBRARY  A JavaScriptCore library for the target.
  OMAPP_TRACE_BUILD  Set to 1 to print the time of each build phase.
  CSC_NAME           The identity that signs a macOS app, when package.json has no mac.identity. Default -, an
                     ad-hoc signature.",
    "init" => "Usage: omapp init <directory> [options]

Create an app in a new or empty directory from a template.

Options:
  -t, --template <name>  react, vue, svelte or shadcn. Default react. rust needs a CLI built from
                         source, or OMAPP_RUST_SDK set to the omapp crate directory.
  -h, --help             Show this help.",
    "doctor" => "Usage: omapp doctor

Check the runtime, JavaScriptCore, the libraries of the optional features, the OS version and,
on Linux, the system libraries. Prints one line for each. Exits with 1 when a required part fails.",
    "skill" => "Usage: omapp skill

Print the agent skill that explains the devtools server.",
    "--help" | "-h" => {
      println!(
        "omapp {}

Usage: omapp <command> [options]

Commands:
  run [entry]    Run an app in development.
  build [entry]  Build an app for distribution.
  init <dir>     Create an app from a template.
  doctor         Check the runtime, its libraries and the system.
  skill          Print the agent skill that explains the devtools server.

Run omapp <command> --help for the options of a command.
The npm package also installs this command as oma.",
        env!("CARGO_PKG_VERSION")
      );
      return Ok(0);
    }
    "--version" => {
      println!("{}", env!("CARGO_PKG_VERSION"));
      return Ok(0);
    }
    _ => bail!("Unknown command: {command}"),
  };
  if command == "init" {
    let mut directory = None;
    let mut template = "react".to_owned();
    while let Some(arg) = args.next() {
      match arg.as_str() {
        "--help" | "-h" => {
          println!("{help}");
          return Ok(0);
        }
        "--template" | "-t" => template = args.next().context("Expected template")?,
        _ if !arg.starts_with('-') && directory.is_none() => directory = Some(PathBuf::from(arg)),
        _ => bail!("Unknown option: {arg}"),
      }
    }
    commands::init::run(
      &directory.context("Expected the directory of the app")?,
      &template,
    )?;
    return Ok(0);
  }
  if command == "doctor" {
    if args
      .next()
      .is_some_and(|arg| matches!(arg.as_str(), "--help" | "-h"))
    {
      println!("{help}");
      return Ok(0);
    }
    return commands::doctor::run();
  }
  if command == "skill" {
    if args
      .next()
      .is_some_and(|arg| matches!(arg.as_str(), "--help" | "-h"))
    {
      println!("{help}");
    } else {
      print!(
        "{}",
        include_str!("../../../skills/omapp-devtools/SKILL.md")
      );
    }
    return Ok(0);
  }
  let mut entry = None;
  let mut out = None;
  let host = BuildTarget::new(std::env::consts::OS, std::env::consts::ARCH)?;
  let mut target = host;
  let mut explicit_target = false;
  let mut aot = false;
  let mut sourcemap = false;
  let mut analyze = false;
  let mut dmg = false;
  let mut notarize = None;
  let mut watch = false;
  let mut devtools = false;
  let mut mcp = false;
  let mut mcp_port = 19876;
  let mut app_args = Vec::new();
  while let Some(arg) = args.next() {
    match arg.as_str() {
      "--help" | "-h" => {
        println!("{help}");
        return Ok(0);
      }
      "--" if command == "run" => {
        app_args.extend(args.by_ref());
        break;
      }
      "--watch" | "-W" if command == "run" => watch = true,
      "--devtools" | "-D" if command == "run" => devtools = true,
      "--enable-devtools-mcp" if command == "run" => mcp = true,
      "--devtools-mcp-port" if command == "run" => {
        mcp_port = args
          .next()
          .context("Expected devtools MCP port")?
          .parse()
          .context("Invalid devtools MCP port")?;
      }
      "--aot" if command == "build" => aot = true,
      "--sourcemap" if command == "build" => sourcemap = true,
      "--analyze" if command == "build" => analyze = true,
      "--dmg" if command == "build" => dmg = true,
      "--notarize" if command == "build" => {
        notarize = Some(args.next().context("Expected a keychain profile")?)
      }
      "--out-dir" if command == "build" => {
        out = Some(std::path::absolute(
          args.next().context("Expected output directory")?,
        )?);
      }
      "--platform" if command == "build" => {
        target = BuildTarget::new(&args.next().context("Expected platform")?, target.arch)?;
        explicit_target = true;
      }
      "--target" if command == "build" => {
        let value = args.next().context("Expected target")?;
        let (platform, arch) = value.rsplit_once('-').with_context(|| {
          format!("Invalid target {value}. Use <platform>-<arch>, like linux-x64.")
        })?;
        target = BuildTarget::new(platform, arch)?;
        explicit_target = true;
      }
      "--arch" if command == "build" => {
        target = BuildTarget::new(
          target.platform,
          &args.next().context("Expected architecture")?,
        )?;
        explicit_target = true;
      }
      _ if command == "run" && entry.is_some() => app_args.push(arg),
      _ if !arg.starts_with('-') => {
        ensure!(entry.is_none(), "Unexpected argument: {arg}");
        entry = Some(PathBuf::from(arg));
      }
      _ => bail!("Unknown option: {arg}"),
    }
  }
  ensure!(
    !aot || target == host && supports_aot(host),
    "--aot currently requires a native macOS arm64, Linux x64, or Linux arm64 build"
  );
  // AOT code runs in compiled entry files, so the places in its stacks are not those of app.js.
  ensure!(
    !aot || !sourcemap,
    "--aot and --sourcemap can't be combined"
  );
  let entry = entry.unwrap_or_default();
  let entry = if entry.as_os_str().is_empty() || entry.is_dir() {
    let main = match std::fs::read_to_string(entry.join("package.json")) {
      Ok(source) => serde_json::from_str::<serde_json::Value>(&source)
        .context("Invalid package.json")?["main"]
        .as_str()
        .map(|main| entry.join(main)),
      Err(_) => None,
    };
    main
      .or_else(|| {
        ["index.ts", "index.mts", "index.mjs", "index.js"]
          .into_iter()
          .map(|name| entry.join(name))
          .find(|path| path.is_file())
      })
      .context("No entry found. Provide an entry file, set main in package.json, or create index.ts, index.mts, index.mjs or index.js")?
  } else {
    entry
  };
  let entry = entry
    .canonicalize()
    .with_context(|| format!("Cannot find the entry {}", entry.display()))?;
  let rust = rust::project(&entry)?;
  ensure!(
    rust.is_none() || target == host,
    "A Rust app can't be built for {}-{} on a {}-{} machine. Build it on the target platform",
    target.platform,
    target.arch,
    host.platform,
    host.arch
  );
  ensure!(
    !aot || rust.is_none(),
    "--aot currently supports JavaScript and TypeScript apps only"
  );
  let root = rust
    .as_deref()
    .or_else(|| entry.parent())
    .context("Missing project directory")?;
  let runtime = if let Some(path) = std::env::var_os("OMAPP_RUNTIME") {
    PathBuf::from(path)
  } else if rust.is_some() && target == host {
    std::env::current_exe()?
  } else if target != host {
    target.fetch_runtime()?
  } else {
    // npm links `omapp` to this file, and macOS reports the link path.
    std::env::current_exe()?
      .canonicalize()?
      .with_file_name(if target.platform == "windows" {
        "omapp-runtime.exe"
      } else {
        "omapp-runtime"
      })
  };
  match command.as_str() {
    "run" => commands::run::run(
      &entry,
      &runtime,
      rust.as_deref(),
      watch,
      devtools,
      mcp.then_some(mcp_port),
      &app_args,
    ),
    "build" => {
      let out = out.unwrap_or_else(|| {
        let out = root.join("dist");
        if explicit_target {
          out.join(format!("{}-{}", target.platform, target.arch))
        } else {
          out
        }
      });
      ensure!(
        out != root && !entry.starts_with(&out),
        "Output must be separate from source files"
      );
      ensure!(
        target.platform == "macos" || !dmg && notarize.is_none(),
        "--dmg and --notarize are for macOS apps"
      );
      commands::build::run(
        &entry,
        &out,
        &runtime,
        rust.as_deref(),
        target,
        aot,
        sourcemap,
        analyze,
      )?;
      if target.platform == "macos" {
        packaging::sign_mac(&out, root, dmg, notarize.as_deref())?;
      }
      Ok(0)
    }
    _ => unreachable!(),
  }
}
