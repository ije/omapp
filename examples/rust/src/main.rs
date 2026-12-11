use omapp::{
  BrowserWindow, Menu, Tray, WindowEvent, WindowOptions, app, clipboard, dialog, global_shortcut,
  shell,
};

fn main() -> omapp::Result<()> {
  app::run(|app| {
    app.handle("greet", |_window, args| {
      let name = args.first().and_then(|arg| arg.as_str()).unwrap_or("world");
      Ok(format!("Hello, {name}!").into())
    })?;
    app.handle("paste", |_window, _args| Ok(clipboard::read_text()?.into()))?;
    app.on("copy", |_window, args| {
      let text = args.first().and_then(|arg| arg.as_str()).unwrap_or_default();
      if let Err(error) = clipboard::write_text(text) {
        eprintln!("{error:#}");
      }
    })?;
    let opener = app.clone();
    app.on("settings", move |window, _args| {
      let options = WindowOptions {
        title: "Settings".into(),
        width: 360,
        height: 200,
        parent: Some(window),
        modal: true,
        ..Default::default()
      };
      let opened = BrowserWindow::new(&opener, options)
        .and_then(|settings| settings.load_file("settings.html"));
      if let Err(error) = opened {
        eprintln!("{error:#}");
      }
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
    // Windows and Linux have no application menu, tray or global shortcuts.
    if cfg!(target_os = "macos") {
      let (handle, id) = (app.app_handle(), window.id);
      let show = move |text: &str| {
        if let Err(error) = handle.send(id, "opened", [text]) {
          eprintln!("{error:#}");
        }
      };
      let opened = show.clone();
      app.set_menu(
        Menu::new()
          .submenu("App", Menu::new().role("about").separator().role("quit"))
          .submenu(
            "File",
            Menu::new().item("Open…", "CmdOrCtrl+O", move || {
              let paths = dialog::open(&dialog::FileOptions::default()).unwrap_or_default();
              for path in paths {
                opened(&path.to_string_lossy());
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
          )
          .submenu(
            "Help",
            Menu::new().item("Website", "", || {
              if let Err(error) = shell::open_external("https://github.com/ije/omapp") {
                eprintln!("{error:#}");
              }
            }),
          ),
      )?;
      let tray = Tray::new(app, include_bytes!("../trayTemplate.png"), true)?;
      tray.set_tool_tip("Rust app")?;
      let said = show.clone();
      tray.set_context_menu(Some(
        Menu::new()
          .item("Say hello", "", move || said("Hello from the tray"))
          .separator()
          .role("quit"),
      ))?;
      global_shortcut::register(app, "CmdOrCtrl+Shift+Y", move || show("Global shortcut"))?;
    }
    window.load_file("index.html")
  })
}
