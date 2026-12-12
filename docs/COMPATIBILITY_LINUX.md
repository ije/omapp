# Linux Compatibility

These parts of the Linux backend differ from Chrome and Electron on Linux:

| Feature | Support |
|---|---|
| Display server | Wayland first. X11 first when the app code has web views, or when Wayland fails. A compositor without server-side decorations (GNOME) gives no title bar on Wayland, so with `DISPLAY` set the app uses XWayland there |
| System floor | glibc 2.36 and the ICU of the build system (ICU 74 on Ubuntu 24.04). `omapp doctor` starts the runtime and names a library that the system lacks |
| Window position | X11 only. On Wayland `x`, `y`, `center()`, `setPosition()` and the position of `setBounds()` have no effect, and `getBounds()` has no real position |
| Window changes | `setAlwaysOnTop()`, `setVisibleOnAllWorkspaces()`, `setOpacity()`, `setFocusable()` and `setAspectRatio()` work on X11 when the window manager follows the hint, and have no effect on Wayland. `setAlwaysOnTop()` ignores the level. `blur()`, `setHasShadow()`, `setMovable()`, `setMinimizable()`, `setMaximizable()`, `setClosable()` and `setContentProtection()` have no effect |
| Window state | Sizes and bounds are the content area. On Wayland `isMinimized()` is always `false`, and `restore()` focuses the window |
| Child windows | A child window stays above its parent. A modal child sets the modal state on X11 only |
| Frameless windows | `frame: false` and a hidden title bar remove the window border, so the window can't be resized from its edges |
| Page visibility | A page is `hidden` when its window is hidden, minimized (X11), fully covered without a compositing window manager (X11), or suspended by the compositor (Wayland) |
| Displays | `screen` lists the monitors with their scale and refresh rate, and sends the display events. X11 has one scale for all monitors, takes the work area from `_NET_WORKAREA` and knows the pointer place. Wayland has no primary display (the one at the origin is first), no work area and no pointer place: `getCursorScreenPoint()` is (0, 0). The bounds of a Wayland display come from `xdg-output` when the compositor has it. `center()` on X11 uses the work area |
| No display | An app without windows runs without Wayland and X11, for example a server over SSH. Its clipboard is empty and `screen` gives the one stand-in display. The first window ends the app with exit code 1 and the reason |
| Power | `powerMonitor` reads the battery state from UPower and the sleep and shutdown events from the login service, on the system bus. The idle and thermal calls throw. `powerSaveBlocker` asks `org.freedesktop.ScreenSaver` (display) or `org.freedesktop.PowerManagement.Inhibit` (system), else `org.gnome.SessionManager`; a desktop with none of them prints a message and does not block |
| OpenGL | Used only when no Vulkan GPU can draw. On Wayland the presents then do not wait for the display (`vblank_mode=0` for Mesa), because a waiting present of a hidden window would stop all windows. OpenGL cannot read the window, so `capturePage()` draws one more frame into a texture, as it does for a window that is not on screen |
| Cursor | `url()` cursors show their fallback keyword |
| Touch, pen, pinch | Not read |
| File drop | A drop from another app carries files only |
| Clipboard | A Wayland write needs a window of the app with the keyboard focus. No primary selection. On X11 the clipboard goes to the clipboard manager at quit |
| Text | Text is grayscale. `sans-serif`, `serif`, `monospace` and `system-ui` are the families that fontconfig picks (`fc-match`), as in Chrome; without `fc-match` a fixed list is used. Only the first installed family of a `font-family` list is used, and glyphs that it lacks come from a fallback by script. No hyphenation. Color glyphs need COLRv0 or bitmaps |
| Theme | `nativeTheme`, `prefers-color-scheme` and `prefers-reduced-motion` follow the `color-scheme`, `contrast` and `reduced-motion` settings of the XDG desktop portal. No accent color |
| Desktop services | File dialogs need a portal with a file chooser. On X11 a dialog stays above the window that the call names; on Wayland it has no parent window. `shell.openExternal()` uses the portal or `xdg-open`, `openPath()` runs `xdg-open` and fails when it exits with an error, `showItemInFolder()` the file manager. `trashItem()` moves the file to the freedesktop trash |
| `safeStorage` | The key is 32 random bytes in the Secret Service (GNOME Keyring, KWallet), one item per executable name, and the text is AES-256-GCM. A locked keyring asks for its password. With no Secret Service, `isEncryptionAvailable()` is `false` and the other calls throw; there is no plain text fallback |
| Context menus | `Menu.popup()` draws one list inside the window, at `x`/`y` or at the pointer, so it can't go outside the window. A submenu shows as a title with its items below it. Icons and `positioningItem` are not shown, and `closePopup()` does nothing. Roles of edit commands, `close`, `minimize`, `quit`, `toggleDevTools` and `toggleFullScreen` run; other roles do nothing |
| Proxy | Without `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY` and `app.setProxy()`, each host asks the portal (`ProxyResolver.Lookup`), so the proxy settings and PAC rules of GNOME and KDE apply. Only an `http://` proxy is used; SOCKS is not. An answer is kept for one minute |
| Accent color | `systemPreferences.getAccentColor()` and `accent-color-changed` read `accent-color` of the portal. Without one the color is `0075ff`, the accent color of pages. CSS `AccentColor` does not follow the desktop |
| Window icon | The `icon` option and `BrowserWindow.setIcon()` set `_NET_WM_ICON` on X11 and XWayland, from a path or a `nativeImage`. A Wayland window has no icon of its own: the desktop takes it from the `.desktop` file |
| Global shortcuts | `globalShortcut` works on X11 and XWayland only, with key grabs on the root window. `register()` returns `false` on Wayland, for a key that the layout lacks, and for a key that another app has. A shortcut keeps its key code when the layout changes |
| Tray | `Tray` is a StatusNotifierItem with a `com.canonical.dbusmenu` menu, so it needs a tray host (KDE, most bars, GNOME with the AppIndicator extension). Without a host the tray lives and shows when a host starts. The host opens the menu: `popUpContextMenu()` does nothing, `getBounds()` is all zero, and there is no pressed image, double click or mouse move event. Menu items show the label, check or radio state, enabled, visible and submenus; no icons or accelerators |
| Missing native parts | Message boxes and a menu bar. `new Tray()` gives an instance that shows nothing: see [the Electron table](COMPATIBILITY_ELECTRON.md) |
| Web views | `<iframe>` and `WebContentsView` need WebKitGTK 4.1 and X11 or XWayland. All web views run on one GTK thread of `libOmaWebview.so`. The iframes of an app share one temporary store, which ends with the app. `will-navigate` fires for navigations of the page, also of its frames, and can be cancelled; it does not fire for `loadURL()`, `reload()`, back and forward. `senderFrame` is `null` |
| Media | VA-API frames go to the GPU only as NV12. AV1 decodes only in hardware. Sound needs `libasound.so.2` |
| WebGPU | Vulkan only, no `texture_external` |
| Node.js | A recursive `fs.watch` adds one inotify watch per folder. Brotli compression throws. No system proxy |
| Packaging | `omapp build` writes a folder. The folder has `<name>.desktop` and the `linux.icon` of `package.json`, but nothing installs them. It writes no AppImage or package. `--aot` needs a C compiler |
