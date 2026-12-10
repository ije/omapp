use omapp::{BrowserWindow, Menu, WindowEvent, WindowOptions, app, dialog};

fn main() -> omapp::Result<()> {
  app::run(|app| {
    app.handle("greet", |_window, args| {
      let name = args.first().and_then(|arg| arg.as_str()).unwrap_or("world");
      Ok(format!("Hello, {name}!").into())
    })?;
    let window = BrowserWindow::new(
      app,
      WindowOptions {
        title: "Rust app".into(),
        min_width: Some(400),
        min_height: Some(300),
        ..Default::default()
      },
    )?;
    window.on_event(|event| {
      if let WindowEvent::CloseRequested(request) = event {
        let options = dialog::MessageOptions {
          message: "Close the window?".into(),
          buttons: vec!["Close".into(), "Cancel".into()],
          cancel_id: Some(1),
          ..Default::default()
        };
        if dialog::message(&options).is_ok_and(|button| button == 1) {
          request.prevent();
        }
      }
    })?;
    // Windows and Linux have no application menu.
    if cfg!(target_os = "macos") {
      let (handle, id) = (app.app_handle(), window.id);
      app.set_menu(
        Menu::new()
          .submenu("App", Menu::new().role("about").separator().role("quit"))
          .submenu(
            "File",
            Menu::new().item("Open…", "CmdOrCtrl+O", move || {
              let paths = dialog::open(&dialog::FileOptions::default()).unwrap_or_default();
              if let Err(error) = handle.send(id, "opened", paths) {
                eprintln!("{error:#}");
              }
            }),
          )
          .submenu(
            "Edit",
            Menu::new()
              .role("undo")
              .role("redo")
              .separator()
              .role("cut")
              .role("copy")
              .role("paste"),
          ),
      )?;
    }
    window.load_file("index.html")
  })
}
