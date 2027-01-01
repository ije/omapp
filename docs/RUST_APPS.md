# Rust Apps

A Rust app has its main process in Rust and its pages in HTML, CSS and JavaScript. Pages and preload scripts work as in a JavaScript app. Rust replaces the main script: it opens windows, sets the menu and answers the messages of preload scripts.

## Start

```sh
omapp init my-app --template rust
cd my-app
omapp dev      # watch files and start MCP
omapp run      # run from source with production settings
omapp build    # make the app in dist/
```

`package.json` has `"type": "rust"`, `"main": "src/main.rs"` and the preload script. The pages are `index.html`, or the list in `"pages"`, like `["index.html", "settings.html"]`. Without a `Cargo.toml`, the CLI makes one in `.apps/cargo` that depends on the `omapp` crate, with a copy of the `Cargo.lock` of the omapp workspace, so the app builds with the crate versions that omapp tests. If the app name starts with a digit, the generated Cargo package and binary names start with `app-`, as in `app-2048`. With your own `Cargo.toml`, `main` must be a binary target of it.

The `omapp` crate is not on crates.io yet. The `rust` template works only in a CLI built from the omapp source, or with `OMAPP_RUST_SDK` set to the folder of the `omapp` crate. `omapp build` makes a Rust app only for the platform and architecture of the build machine.

The crate builds [LightJS](https://github.com/ije/lightjs), the JavaScript engine, with Clang. Run `bash scripts/fetch-lightjs.sh` in the omapp repository to download it, or set `OMAPP_LIGHTJS_DIR` to your own checkout. On Linux arm64 the executable must not be position-independent. The CLI links it so. When you run Cargo yourself, add this to the `build.rs` of the app:

```rust
fn main() {
  if std::env::var("TARGET").unwrap().starts_with("aarch64-unknown-linux") {
    println!("cargo:rustc-link-arg-bins=-no-pie");
  }
}
```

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

- `App::handle(channel, handler)` answers `ipcRenderer.invoke(channel, ...args)` from a preload script. The handler gets the window ID and the arguments as JSON values. It runs on a thread pool, so it can block. It also answers `ipcRenderer.sendSync(channel, ...args)`, which waits for the value.
- `App::on(channel, listener)` gets `ipcRenderer.send(channel, ...args)` on the main thread, with the window ID and the arguments.
- `AppHandle::send(window, channel, payload)` sends any `serde::Serialize` value to the preload script of a window, which gets it with `ipcRenderer.on(channel, (event, payload) => ...)`. `AppHandle` is `Send`, so threads can keep a clone.
- `ipcRenderer.postMessage()` throws with a Rust main.
- Downloads of a page, like a click on `<a download>`, do nothing with a Rust main.
- Pages have no Node.js API. Expose functions to the page from the preload script with `contextBridge`.

```rust
app.on("log", |window, args| println!("window {window}: {args:?}"))?;
```

```js
ipcRenderer.send('log', 'saved', { bytes: 120 })
const total = ipcRenderer.sendSync('total') // the value of the `total` handler
```

## Windows

`WindowOptions` sets the title, size, position, size limits, `resizable`, `frame`, `title_bar_style`, `transparent`, `always_on_top`, `show`, `parent` and `modal`. Fill the fields that you need and take the rest from `Default`:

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

A window with a `parent` is a child window: it stays above its parent and closes with it. With `modal: true` it is a sheet of the parent on macOS.

```rust
let settings = BrowserWindow::new(app, WindowOptions {
  parent: Some(window.id),
  modal: true,
  width: 400,
  height: 300,
  ..Default::default()
})?;
```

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

## Tray, notifications and shortcuts

They use the same native code as the JavaScript API, and work on macOS only. On Windows and Linux they return an error.

```rust
let tray = Tray::new(app, include_bytes!("../trayTemplate.png"), true)?;
tray.set_tool_tip("My app")?;
tray.set_context_menu(Some(Menu::new().item("Show", "", || println!("show")).role("quit")))?;
tray.on_event(|event| println!("{event:?}"))?;

let notification = Notification::show(app, &NotificationOptions {
  title: "Done".into(),
  body: "The export is ready.".into(),
  ..Default::default()
})?;
notification.on_event(|event| println!("{event:?}"))?;

global_shortcut::register(app, "CmdOrCtrl+Shift+K", || println!("pressed"))?;
```

- `Tray` has `set_image`, `set_title`, `set_tool_tip`, `set_context_menu`, `bounds` (to show a window next to the icon), `on_event` and `destroy`. The icon stays when the value drops.
- macOS shows notifications only for an app with a bundle ID: in `omapp run` and `omapp dev`, a notification gets `NotificationEvent::Failed`.
- `global_shortcut::register` returns an error when another app uses the shortcut. `unregister`, `unregister_all` and `is_registered` complete it.

## Reference

Run `cargo doc -p omapp --open` for the API reference. [examples/rust](../examples/rust) is the starter used by `omapp init`. [examples/rust-native](../examples/rust-native) shows handlers and listeners, a menu, a dialog, the clipboard, a modal child window, a tray and a global shortcut.
