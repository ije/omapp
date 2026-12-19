mod aot;
mod build_target;
mod bundler;
mod commands;
#[path = "../../../scripts/napi_exports.rs"]
#[allow(dead_code)]
mod napi_exports;
mod packaging;
mod pe;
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

fn run_cli() -> Result<i32> {
  let mut args = std::env::args_os()
    .skip(1)
    .map(|arg| arg.to_string_lossy().into_owned())
    .peekable();
  let command = args.next().unwrap_or_else(|| "--help".into());
  let help = match command.as_str() {
    "run" => "Usage: omapp run [entry] [--] [app arguments]

Compile and run the app from source with production settings. No package is written.
The entry is a file or a folder. For a folder, or with no entry, the entry is main in
package.json, else index.ts, index.mts, index.mjs or index.js.
Use omapp dev to watch files, reload pages and start MCP.",
    "dev" => "Usage: omapp dev [entry] [options] [--] [app arguments]

Run the app, watch files and start the local MCP server. Its URL stays the same across restarts.
Changes to main code restart the app. Page changes reload the affected pages.
Press Ctrl+C to stop watching.
The entry is a file or a folder. For a folder, or with no entry,
the entry is main in package.json, else index.ts, index.mts, index.mjs or index.js.
Apps with type rust in package.json use Cargo for their main executable.
Other arguments after the entry, and all arguments after --, go to the app in process.argv.

Options:
  --perf-hub                  Show FPS, frame times and resource use in each window.
  --devtools-mcp-port <port>  Port of the MCP server. Default 0 picks a free port.
  -h, --help                  Show this help.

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
  --aot                             Compile modules to native code for this machine.
                                    Uses xcrun clang on macOS and cc on Linux. Windows needs no C compiler.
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
    "init" => "Usage: omapp init [directory] [options]

Create an app in a new or empty directory (default: current directory).
Use the up and down arrows to select a framework and Enter to confirm.

Options:
  -t, --template <name>  Skip the prompt. Use vanilla, react, preact, vue, svelte or solid.
                         The rust template needs a CLI built from source or OMAPP_RUST_SDK.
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
  run [entry]    Run from source with production settings.
  dev [entry]    Run with file watching, hot reload and MCP.
  build [entry]  Build an app for distribution.
  init [dir]     Create an app from a template.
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
    let mut template = None;
    while let Some(arg) = args.next() {
      match arg.as_str() {
        "--help" | "-h" => {
          println!("{help}");
          return Ok(0);
        }
        "--template" | "-t" => template = Some(args.next().context("Expected template")?),
        _ if let Some(name) = arg.strip_prefix("--template=") => template = Some(name.into()),
        _ if !arg.starts_with('-') && directory.is_none() => directory = Some(PathBuf::from(arg)),
        _ => bail!("Unknown option: {arg}"),
      }
    }
    return commands::init::run(
      &directory.unwrap_or_else(|| ".".into()),
      template.as_deref(),
    );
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
  let mut dev = commands::run::Dev::default();
  let mut app_args = Vec::new();
  while let Some(arg) = args.next() {
    match arg.as_str() {
      "--help" | "-h" => {
        println!("{help}");
        return Ok(0);
      }
      "--" if command != "build" => {
        app_args.extend(args.by_ref());
        break;
      }
      "--perf-hub" | "---perf-hub" if command == "dev" => dev.perf_hub = true,
      "--devtools-mcp-port" if command == "dev" => {
        dev.mcp_port = args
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
      _ if command != "build" && entry.is_some() => app_args.push(arg),
      _ if !arg.starts_with('-') => {
        ensure!(entry.is_none(), "Unexpected argument: {arg}");
        entry = Some(PathBuf::from(arg));
      }
      _ => bail!("Unknown option: {arg}"),
    }
  }
  ensure!(
    !aot || target == host,
    "--aot requires a native build for {}-{}",
    host.platform,
    host.arch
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
    "run" | "dev" => commands::run::run(
      &entry,
      &runtime,
      rust.as_deref(),
      (command == "dev").then_some(dev),
      &app_args,
    ),
    "build" => {
      let out = out.unwrap_or_else(|| {
        // Next to the package.json whose `main` is the entry, also when the entry is in a folder like src.
        let out = root
          .ancestors()
          .find(|folder| folder.join("package.json").is_file())
          .filter(|folder| {
            std::fs::read_to_string(folder.join("package.json"))
              .ok()
              .and_then(|source| serde_json::from_str::<serde_json::Value>(&source).ok())
              .and_then(|package| Some(folder.join(package["main"].as_str()?)))
              .and_then(|main| main.canonicalize().ok())
              .is_some_and(|main| main == entry)
          })
          .unwrap_or(root)
          .join("dist");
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
