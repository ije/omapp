use std::{env, path::PathBuf};

// Builds LightJS from its checkout: `OMAPP_LIGHTJS_DIR`, or `lightjs` next to this repository.
fn main() {
  println!("cargo:rerun-if-env-changed=OMAPP_LIGHTJS_DIR");
  let root = env::var_os("OMAPP_LIGHTJS_DIR").map_or_else(
    || PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../../../lightjs"),
    PathBuf::from,
  );
  let (os, arch) = (
    env::var("CARGO_CFG_TARGET_OS").unwrap(),
    env::var("CARGO_CFG_TARGET_ARCH").unwrap(),
  );
  assert!(
    matches!(os.as_str(), "macos" | "linux") && matches!(arch.as_str(), "aarch64" | "x86_64"),
    "LightJS does not support {os}-{arch}"
  );
  assert!(
    root.join("include/lightjs.h").is_file(),
    "LightJS is missing. Clone https://github.com/ije/lightjs to {}, or set OMAPP_LIGHTJS_DIR",
    root.display()
  );
  println!("cargo:rerun-if-changed={}", root.join("src").display());
  println!("cargo:rerun-if-changed={}", root.join("include").display());
  // The assembly is the same in all profiles. The C host is not hot, so it is built small.
  let mut build = cc::Build::new();
  build
    .compiler("clang")
    .include(root.join("include"))
    // `.incbin` paths start at the root.
    .include(&root)
    .opt_level_str("s")
    .debug(false)
    .warnings(false)
    .flag("-pthread");
  if os == "linux" && arch == "aarch64" {
    build.flag("-march=armv8.2-a+dotprod");
  }
  let sources = [
    "engine.S",
    "wasm_engine.S",
    "host.c",
    "analyze.c",
    "embed.c",
    "debug.c",
    "inspect.c",
    "threads.c",
  ];
  build
    .files(
      sources
        .iter()
        .map(|file| root.join("src").join(file))
        .filter(|file| file.is_file()),
    )
    .compile("lightjs");
}
