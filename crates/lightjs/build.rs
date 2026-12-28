use std::{env, path::PathBuf};

// Builds LightJS from its checkout: `OMAPP_LIGHTJS_DIR`, or `target/lightjs` from scripts/fetch-lightjs.sh.
fn main() {
  println!("cargo:rerun-if-env-changed=OMAPP_LIGHTJS_DIR");
  let root = env::var_os("OMAPP_LIGHTJS_DIR").map_or_else(
    || PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../../target/lightjs"),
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
    "LightJS is missing in {}. Run bash scripts/fetch-lightjs.sh, or set OMAPP_LIGHTJS_DIR",
    root.display()
  );
  println!("cargo:rerun-if-changed={}", root.join("src").display());
  println!("cargo:rerun-if-changed={}", root.join("include").display());
  // CI keeps the libraries in this folder between runs. The build script of the runtime uses LightJS too, so a build
  // for another target has two.
  println!("cargo:rerun-if-env-changed=OMAPP_LIGHTJS_LIB");
  let lib = env::var_os("OMAPP_LIGHTJS_LIB")
    .map(|folder| PathBuf::from(folder).join(env::var_os("TARGET").unwrap()));
  if let Some(lib) = &lib
    && lib.join("liblightjs.a").is_file()
  {
    println!("cargo:rustc-link-search=native={}", lib.display());
    println!("cargo:rustc-link-lib=static=lightjs");
    return;
  }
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
  let sources = std::fs::read_dir(root.join("src")).unwrap();
  build
    .files(sources.map(|file| file.unwrap().path()).filter(|path| {
      path
        .extension()
        .is_some_and(|extension| extension == "c" || extension == "S")
        && !path.ends_with("win32.c")
        // Writes the data of intl_file.S to a file. It is linked here.
        && !path.ends_with("intl_file.c")
    }))
    .compile("lightjs");
  if let Some(lib) = lib {
    // Both builds can end at the same time.
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let temporary = lib.join(format!("{}.tmp", std::process::id()));
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::copy(out.join("liblightjs.a"), &temporary).unwrap();
    std::fs::rename(temporary, lib.join("liblightjs.a")).unwrap();
  }
}
