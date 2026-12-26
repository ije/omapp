#[path = "../../scripts/napi_exports.rs"]
mod napi_exports;

use std::{fmt::Write, path::Path};

fn main() {
  let source = napi_exports::export_symbols(Path::new("../runtime/src/node/napi"));
  // Rust apps link with the same exports.
  let out = std::env::var_os("OUT_DIR").unwrap();
  std::fs::write(Path::new(&out).join("napi.txt"), source).unwrap();

  // The bundler and `omapp dev` run LightJS too, see `crates/runtime/build.rs`.
  let target = |name| std::env::var(name).unwrap();
  if target("CARGO_CFG_TARGET_OS") == "linux" && target("CARGO_CFG_TARGET_ARCH") == "aarch64" {
    println!("cargo:rustc-link-arg=-no-pie");
  }

  // `omapp init` copies these examples. Build output, packages and lock files stay out.
  let mut templates = String::from("&[");
  for name in [
    "vanilla", "react", "preact", "vue", "svelte", "solid", "rust",
  ] {
    let root = Path::new("../../examples")
      .join(name)
      .canonicalize()
      .unwrap();
    write!(templates, "({name:?}, &[").unwrap();
    let mut directories = vec![root.clone()];
    while let Some(directory) = directories.pop() {
      println!("cargo:rerun-if-changed={}", directory.display());
      let mut entries: Vec<_> = std::fs::read_dir(&directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
      entries.sort();
      for path in entries {
        let file = path.file_name().unwrap().to_str().unwrap();
        if file.starts_with('.')
          || matches!(
            file,
            "node_modules" | "dist" | "target" | "package-lock.json"
          )
        {
          continue;
        }
        if path.is_dir() {
          directories.push(path);
        } else {
          let relative = path
            .strip_prefix(&root)
            .unwrap()
            .to_str()
            .unwrap()
            .replace('\\', "/");
          write!(
            templates,
            "({relative:?}, include_bytes!({:?}).as_slice()),",
            path.display().to_string()
          )
          .unwrap();
        }
      }
    }
    templates.push_str("]),");
  }
  templates.push(']');
  std::fs::write(Path::new(&out).join("templates.rs"), templates).unwrap();
}
