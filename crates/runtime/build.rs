#[allow(dead_code)]
#[path = "src/dom/html/entities.rs"]
mod entities;
#[path = "../../scripts/napi_exports.rs"]
mod napi_exports;
#[path = "src/style/tailwind/text.rs"]
mod tailwind;

#[path = "build/electron_platform.rs"]
mod electron_platform;

use std::{
  env, fs,
  path::{Path, PathBuf},
};

const DOM_PARTS: &[&str] = &[
  "host.js",
  "geometry.js",
  "tree.js",
  "event-dispatch.js",
  "activation.js",
  "mutation.js",
  "collections.js",
  "node.js",
  "style.js",
  "element.js",
  "forms.js",
  "top-layer.js",
  "media.js",
  "events.js",
  "stylesheets.js",
  "shadow-root.js",
  "traversal.js",
  "document.js",
  "xml.js",
  "range.js",
  "selection.js",
  "observers.js",
  "matrix.js",
  "canvas-2d.js",
  "media-stream.js",
  "audio.js",
  "canvas.js",
  "window.js",
  "fonts-and-viewport.js",
  "animation-timeline.js",
  "animation.js",
  "view-transition.js",
  "media-query.js",
  "embedded-views.js",
  "webview.js",
  "observer-delivery.js",
  "editing.js",
  "text-input.js",
  "clipboard.js",
  "input.js",
];

fn main() {
  let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
  napi_exports::export_symbols(&root.join("src/node/napi"));
  let target = env::var("CARGO_CFG_TARGET_OS").unwrap();
  let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap();
  // Debug layout uses about 500 KB of stack per DOM level. The default 8 MB main stack is too small.
  match (target.as_str(), env::var("CARGO_CFG_TARGET_ENV").as_deref()) {
    ("macos", _) => {
      println!("cargo:rustc-link-arg-bin=omapp-runtime=-Wl,-stack_size,0x4000000");
      // The code of libffi and its trampoline page are 16 KB aligned. First in the section, they need no padding.
      println!(
        "cargo:rustc-link-arg-bin=omapp-runtime=-Wl,-order_file,{}",
        root.join("build/ffi.order").display()
      );
    }
    // Only MSVC is supported on Windows. The manifest gives Common Controls 6 for task dialogs, the DPI awareness
    // before the first window, and long paths.
    ("windows", _) => {
      println!("cargo:rustc-link-arg-bin=omapp-runtime=/STACK:67108864");
      println!("cargo:rustc-link-arg-bin=omapp-runtime=/MANIFEST:EMBED");
      println!(
        "cargo:rustc-link-arg-bin=omapp-runtime=/MANIFESTINPUT:{}",
        root.join("build/app.manifest").display()
      );
    }
    ("linux", Ok("gnu")) => {
      // Packed relative relocations (glibc 2.36) save about 850 KB. The arm64 executable has none, see below.
      if arch != "aarch64" {
        println!("cargo:rustc-link-arg-bin=omapp-runtime=-Wl,-z,pack-relative-relocs");
      }
      // The release profile aborts on a panic, so its unwind tables (1.6 MB) only serve backtraces. The bitcode of
      // std keeps them for all functions, so the linker drops them. A build with debug info keeps them for profilers.
      if env::var("PROFILE").as_deref() == Ok("release")
        && env::var("DEBUG").as_deref() == Ok("false")
      {
        println!(
          "cargo:rustc-link-arg-bin=omapp-runtime=-Wl,-T,{}",
          root.join("build/no-unwind.ld").display()
        );
      }
    }
    _ => {}
  }
  // Values of LightJS hold 47-bit addresses. Linux loads position-independent code above them on arm64.
  if target == "linux" && arch == "aarch64" {
    println!("cargo:rustc-link-arg=-no-pie");
  }
  let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
  // Zopfli is slow without optimization, so debug builds use miniz.
  let release = env::var("PROFILE").as_deref() == Ok("release");
  let fnv = |bytes: &[u8]| {
    (bytes.iter()).fold(0xcbf29ce484222325u64, |hash, &byte| {
      (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
    })
  };
  // Zopfli takes seconds for the scripts, so an output whose text did not change stays.
  let pack = |path: PathBuf, text: &[u8]| {
    let stamp = path.with_added_extension("hash");
    let hash = format!("{:016x}", fnv(text));
    if path.exists() && fs::read_to_string(&stamp).is_ok_and(|old| old == hash) {
      return;
    }
    let data = if release {
      let mut data = Vec::new();
      zopfli::compress(
        zopfli::Options::default(),
        zopfli::Format::Deflate,
        text,
        &mut data,
      )
      .unwrap();
      data
    } else {
      miniz_oxide::deflate::compress_to_vec(text, 10)
    };
    fs::write(&path, data).unwrap();
    fs::write(stamp, hash).unwrap();
  };
  for file in [
    "js",
    "build",
    "src/dom/html/entities.rs",
    "src/style/tailwind/text.rs",
    "src/style/tailwind/theme.css",
    "src/style/tailwind/preflight.css",
    "src/style/ua.css",
  ] {
    println!("cargo:rerun-if-changed={}", root.join(file).display());
  }
  let read = |path: &str| fs::read_to_string(root.join(path)).unwrap();
  pack(out.join("entities"), entities::ENTITIES.as_bytes());
  pack(out.join("ua.css"), read("src/style/ua.css").as_bytes());
  pack(
    out.join("tailwind"),
    &[
      tailwind::PROPERTIES,
      tailwind::ORDER,
      tailwind::STATIC,
      tailwind::SPECS,
      &read("src/style/tailwind/theme.css"),
      &read("src/style/tailwind/preflight.css"),
    ]
    .join("\0")
    .as_bytes(),
  );
  let platform = electron_platform::Platform::new(&target);
  fs::write(out.join("electron_platform.rs"), platform.native_dispatch()).unwrap();
  let mut jobs = Vec::new();
  for dir in ["js", "js/electron", "js/node", "js/web"] {
    fs::create_dir_all(out.join(dir)).unwrap();
    let files = fs::read_dir(root.join(dir))
      .unwrap()
      .map(|entry| entry.unwrap().path())
      .filter(|path| path.extension().is_some_and(|ext| ext == "js"));
    jobs.extend(files.map(|path| (dir, path)));
    if dir == "js" {
      jobs.push((dir, root.join("js/dom.js")));
    }
  }
  let dom = root.join("js/dom.js");
  let script = |(dir, path): &(&str, PathBuf)| {
    let mut source = if *path == dom {
      assert!(!dom.exists(), "js/dom.js is assembled from js/dom/");
      let parts = root.join("js/dom");
      let mut files: std::collections::HashSet<_> = fs::read_dir(&parts)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| {
          std::path::Path::new(name)
            .extension()
            .is_some_and(|ext| ext == "js")
        })
        .collect();
      let mut body = String::from("'use strict';\n(() => {\n");
      for &name in DOM_PARTS {
        assert!(
          files.remove(std::ffi::OsStr::new(name)),
          "Missing or duplicate DOM part: {name}"
        );
        body.push_str(&fs::read_to_string(parts.join(name)).unwrap());
        body.push('\n');
      }
      assert!(files.is_empty(), "Unlisted DOM parts: {files:?}");
      body.push_str("})();\n");
      body
    } else {
      fs::read_to_string(path).unwrap()
    };
    // Strip whitespace and comments and shorten local names, but don't compress:
    // compression loses script completion values.
    if source.contains("__platform") {
      source = platform.javascript(&source);
    }
    let allocator = oxc_allocator::Allocator::default();
    let parsed = oxc_parser::Parser::new(&allocator, &source, oxc_span::SourceType::script())
      .with_options(oxc_parser::ParseOptions {
        allow_return_outside_function: true,
        ..Default::default()
      })
      .parse();
    assert!(
      !parsed.diagnostics.has_errors(),
      "Cannot parse {}",
      path.display()
    );
    // Top-level names and the `name` of functions and classes stay.
    let mangled = oxc_mangler::Mangler::new()
      .with_options(oxc_mangler::MangleOptions {
        top_level: Some(false),
        keep_names: oxc_mangler::MangleOptionsKeepNames::all_true(),
        ..Default::default()
      })
      .build(&parsed.program);
    let text = oxc_codegen::Codegen::new()
      .with_options(oxc_codegen::CodegenOptions {
        ascii_only: true,
        comments: oxc_codegen::CommentOptions::disabled(),
        ..oxc_codegen::CodegenOptions::minify()
      })
      .with_scoping(Some(mangled.scoping))
      .build(&parsed.program)
      .code;
    assert!(text.is_ascii(), "{} must stay ASCII", path.display());
    // See `engine::script` for the other end.
    let mut packed = text.clone().into_bytes();
    packed.resize((text.len() + 1).next_multiple_of(4), 0);
    // The other file, modules.js, is a function body for `engine::script_source`.
    if !path.ends_with("modules.js") {
      let skeleton = lightjs::skeleton(&text);
      packed.extend(skeleton.unwrap_or_else(|| panic!("LightJS cannot read {}", path.display())));
    }
    pack(out.join(dir).join(path.file_name().unwrap()), &packed);
    // A sum of the hashes does not depend on the order of the files.
    let name = path
      .strip_prefix(&root)
      .unwrap()
      .to_string_lossy()
      .into_owned();
    fnv((name + &text).as_bytes())
  };
  // The scripts build on a few threads, as Cargo runs this script alone.
  let next = std::sync::atomic::AtomicUsize::new(0);
  let threads = std::thread::available_parallelism().map_or(1, |count| count.get().min(4));
  let scripts = std::thread::scope(|scope| {
    let workers: Vec<_> = (0..threads)
      .map(|_| {
        scope.spawn(|| {
          let mut sum = 0u64;
          while let Some(job) = jobs.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            sum = sum.wrapping_add(script(job));
          }
          sum
        })
      })
      .collect();
    (workers.into_iter()).fold(0u64, |sum, worker| sum.wrapping_add(worker.join().unwrap()))
  });
  println!("cargo:rustc-env=OMAPP_RUNTIME_SCRIPTS={scripts:016x}");
  let ffmpeg = root.join(format!("../../target/ffmpeg/{target}-{arch}"));
  println!("cargo:rustc-check-cfg=cfg(ffmpeg)");
  println!("cargo:rerun-if-changed=native/ffmpeg.c");
  println!("cargo:rerun-if-changed=native/ffmpeg.inc");
  let name = match target.as_str() {
    "macos" => "libFFmpeg.dylib",
    "windows" => "FFmpeg.dll",
    _ => "libFFmpeg.so",
  };
  let library = ffmpeg.join("lib").join(name);
  if library.is_file() {
    println!("cargo:rustc-cfg=ffmpeg");
    // Cargo runs this script in each build when a watched path is missing. build-ffmpeg.sh touches ffmpeg.c for that.
    println!("cargo:rerun-if-changed={}", ffmpeg.display());
    let calls: String = (read("native/ffmpeg.inc").lines())
      .filter_map(|line| line.strip_prefix("FFMPEG(")?.strip_suffix(')'))
      .map(|name| format!("#define {name} ffmpeg.{name}\n"))
      .collect();
    fs::write(out.join("ffmpeg-calls.h"), calls).unwrap();
    cc::Build::new()
      .file(root.join("native/ffmpeg.c"))
      .include(ffmpeg.join("include"))
      .include(&out)
      .flag_if_supported("-Wno-unused-parameter")
      .compile("omapp_ffmpeg");
    // Cargo 1.100 moved the output folder one level down, so find the profile folder by name. Older versions
    // run tests in its `deps` folder.
    let profile = (out.ancestors())
      .find(|folder| folder.ends_with("build"))
      .and_then(Path::parent)
      .unwrap();
    for folder in [profile.to_owned(), profile.join("deps")] {
      if !folder.is_dir() {
        continue;
      }
      let target = folder.join(name);
      // MacOS kills processes that load a library rewritten in place, so copy to a new file.
      if fs::read(&target).ok() != Some(fs::read(&library).unwrap()) {
        let temporary = folder.join(format!(".{name}"));
        fs::copy(&library, &temporary).unwrap();
        fs::rename(&temporary, &target).unwrap();
      }
      fs::copy(ffmpeg.join("FFmpeg.LICENSE"), folder.join("FFmpeg.LICENSE")).unwrap();
    }
  } else {
    println!(
      "cargo:warning=FFmpeg is missing, so the media feature will not work. Run bash scripts/build-ffmpeg.sh"
    );
  }
  if target == "macos" {
    cc::Build::new()
      .file(root.join("native/desktop.m"))
      .flag("-fobjc-arc")
      .flag("-Wno-incompatible-pointer-types")
      .compile("omapp_native");
    println!("cargo:rerun-if-changed=native/desktop.m");
    for framework in [
      "AppKit",
      "Foundation",
      "Security",
      "UserNotifications",
      "Carbon",
      "IOKit",
      "CoreGraphics",
      "CoreText",
      "ImageIO",
      "ServiceManagement",
      "SystemConfiguration",
      "UniformTypeIdentifiers",
    ] {
      println!("cargo:rustc-link-lib=framework={framework}");
    }
    // With a deployment target, `@available` calls `__isPlatformVersionAtLeast` of the Clang runtime, which rustc
    // does not link.
    if let Ok(output) = std::process::Command::new("xcrun")
      .args(["clang", "--print-file-name=libclang_rt.osx.a"])
      .output()
      && let Some(directory) =
        std::path::Path::new(String::from_utf8_lossy(&output.stdout).trim()).parent()
      && directory.is_dir()
    {
      println!("cargo:rustc-link-search=native={}", directory.display());
      println!("cargo:rustc-link-lib=static=clang_rt.osx");
    }
  }
}
