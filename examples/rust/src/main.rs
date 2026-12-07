use omapp::{BrowserWindow, WindowOptions, app};

fn main() -> omapp::Result<()> {
  app::run(|app| {
    app.handle("greet", |_window, args| {
      let name = args.first().and_then(|arg| arg.as_str()).unwrap_or("world");
      Ok(format!("Hello, {name}!").into())
    })?;
    BrowserWindow::new(app, WindowOptions::default())?.load_file("index.html")
  })
}
