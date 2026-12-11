//! Write the main process of an omapp app in Rust. See [`app`] and `docs/RUST_APPS.md`.

pub use omapp_runtime::app;
pub use omapp_runtime::app::{
  App, AppHandle, BrowserWindow, CloseRequest, Menu, Notification, NotificationEvent,
  NotificationOptions, Rectangle, TitleBarStyle, Tray, TrayEvent, WindowEvent, WindowOptions,
  clipboard, dialog, global_shortcut, shell,
};
pub use omapp_runtime::{Result, Value};
