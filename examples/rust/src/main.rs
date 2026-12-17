use omapp::{BrowserWindow, WindowOptions, app, shell};

fn main() -> omapp::Result<()> {
  app::run(|app| {
    app.on("open-external", |_window, args| {
      if let Some(url) = args.first().and_then(|arg| arg.as_str())
        && url.starts_with("https://")
        && let Err(error) = shell::open_external(url)
      {
        eprintln!("{error:#}");
      }
    })?;
    let window = BrowserWindow::new(
      app,
      WindowOptions {
        title: "Rust · omapp".into(),
        width: 860,
        height: 640,
        ..Default::default()
      },
    )?;
    window.load_file("index.html")
  })
}
