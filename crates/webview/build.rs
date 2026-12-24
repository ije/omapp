fn main() {
  if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
    cc::Build::new()
      .file("src/platform/macos.m")
      .flag("-fobjc-arc")
      .compile("omapp_webview");
    println!("cargo:rerun-if-changed=src/platform/macos.m");
    println!("cargo:rerun-if-changed=src/platform/recording.h");
    for framework in [
      "AppKit",
      "WebKit",
      "Foundation",
      "AVFoundation",
      "CoreMedia",
      "CoreVideo",
      "QuartzCore",
    ] {
      println!("cargo:rustc-link-lib=framework={framework}");
    }
  }
}
