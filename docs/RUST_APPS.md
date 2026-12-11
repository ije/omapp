# Rust Apps

A Rust app has its main process in Rust and its pages in HTML, CSS and JavaScript. Pages and preload scripts work as in a JavaScript app. Rust replaces the main script: it opens windows, sets the menu and answers `ipcRenderer.invoke()`.

## Start

```sh
omapp init my-app --template rust
cd my-app
omapp run      # build and start in development
omapp build    # make the app in dist/
```

`package.json` has `"type": "rust"`, `"main": "src/main.rs"` and the preload script. Without a `Cargo.toml`, the CLI makes one in `.apps/cargo` that depends on the `omapp` crate. With your own `Cargo.toml`, `main` must be a binary target of it.

The `omapp` crate is not on crates.io yet. The `rust` template works only in a CLI built from the omapp source, or with `OMAPP_RUST_SDK` set to the folder of the `omapp` crate. `omapp build` makes a Rust app only for the platform and architecture of the build machine.

## Setup

```rust
use omapp::{BrowserWindow, WindowOptions, app};

fn main() -> omapp::Result<()> {
  app::run(|app| {
    app.handle("greet", |_window, args| {
      Ok(format!("Hello, {}!", args[0].as_str().unwrap_or("world")).into())
    })?;
    BrowserWindow::new(app, WindowOptions::default())?.load_file("index.html")
  })
}
```

`app::run` calls the setup function on the main thread, then runs until the app quits. The app quits when its last window closes, or when you call `App::quit` or `AppHandle::quit`.

## Pages and Rust

- `App::handle(channel, handler)` answers `ipcRenderer.invoke(channel, ...args)` from a preload script. The handler gets the window ID and the arguments as JSON values. It runs on a thread pool, so it can block.
- `AppHandle::send(window, channel, payload)` sends any `serde::Serialize` value to the preload script of a window, which gets it with `ipcRenderer.on(channel, (event, payload) => ...)`. `AppHandle` is `Send`, so threads can keep a clone.
- Pages have no Node.js API. Expose functions to the page from the preload script with `contextBridge`.

## Windows

`WindowOptions` sets the title, size, position, size limits, `resizable`, `frame`, `title_bar_style`, `transparent`, `always_on_top` and `show`. Fill the fields that you need and take the rest from `Default`:

```rust
let window = BrowserWindow::new(app, WindowOptions {
  title: "Editor".into(),
  min_width: Some(400),
  show: false,
  ..Default::default()
})?;
window.load_file("index.html")?;
window.show();
```

A `BrowserWindow` has `show`, `hide`, `close`, `focus`, `set_title`, `set_size`, `set_position`, `center`, `minimize`, `maximize`, `unmaximize`, `restore`, `set_fullscreen` and the `is_visible`, `is_focused`, `is_minimized`, `is_maximized` and `is_fullscreen` getters. The native window opens after `new` returns: commands wait for it, and the getters return `false` until it is ready.

`BrowserWindow::on_event` gets `CloseRequested`, `Closed`, `Focus`, `Blur`, `Resize` and `Move`. Call `prevent()` on the request of `CloseRequested` to keep the window open:

```rust
window.on_event(|event| {
  if let WindowEvent::CloseRequested(request) = event {
    request.prevent();
  }
})?;
```

`App`, `BrowserWindow`, menu clicks and window events are on the main thread. Do not block in them for a long time.

## Menu

`App::set_menu` sets the application menu on macOS. A Rust app has a standard menu until it sets one. Windows and Linux have no application menu, and `set_menu` returns an error there.

```rust
app.set_menu(Menu::new()
  .submenu("App", Menu::new().role("about").separator().role("quit"))
  .submenu("File", Menu::new().item("Open…", "CmdOrCtrl+O", || println!("open"))))?;
```

The first submenu is the app menu. A role item is an item that the system runs, with its label and shortcut, like `quit`, `copy` and `minimize`.

## Dialogs, clipboard and shell

- `dialog::open`, `dialog::save` and `dialog::message` show native dialogs and wait for the user.
- `clipboard::read_text` and `clipboard::write_text` use the text of the system clipboard.
- `shell::open_external` opens a URL in the app of the system, like the web browser.

They run on the main thread. On another thread, they wait for the main thread. Where a platform has no support, they return an error. The [Electron compatibility table](COMPATIBILITY_ELECTRON.md) shows the support of each platform for `dialog`, `clipboard` and `shell`, which use the same native code.

## Reference

Run `cargo doc -p omapp --open` for the API reference. [examples/rust](../examples/rust) uses a handler, a menu, a dialog and a window event.
