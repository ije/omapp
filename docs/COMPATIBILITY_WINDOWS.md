# Windows Compatibility

These parts of the Windows backend differ from Chrome and Electron on Windows:

| Feature | Support |
|---|---|
| System | Windows 11, x64 or arm64. `<iframe>` and browser views need the WebView2 Runtime, which Windows 11 has. `omapp doctor` checks both. The C runtime is linked statically, so an app needs no Visual C++ runtime |
| `Intl` and text | JavaScriptCore uses the ICU of Windows (`icu.dll`), so results follow the Windows version, and the app does not start on Windows 10, whose ICU is too old. `Intl.PluralRules.selectRange()` returns the category of the end value. `formatRange()` of dates before 1582 uses the Julian calendar. Time zone names are not mapped to their IANA primary name |
| Console | A release app is a GUI program: it opens no console, writes to the console of the shell that started it, and shows a start error in a message box when it has no console |
| Mouse wheel | With the "one screen at a time" wheel setting, one notch scrolls 87.5% of the window, where Chrome scrolls 87.5% of the box |
| Text antialiasing | Text is grayscale, where Chrome uses ClearType. Linux is also grayscale, where Chrome follows the fontconfig setting |
| Fonts | Only the first installed family of a `font-family` list is used. COLR v0 web fonts support `font-palette`, `font-variation-settings` and `font-optical-sizing`. Other variable web fonts draw only their default instance. Web fonts get no synthetic bold or slant. No hyphenation. `-webkit-text-stroke` draws only the fill |
| Accessibility | Windows UI Automation requests the page tree on demand. Controls report positions in screen pixels and support focus and press. Text fields support the Text and Value patterns for reading, selection and whole-value edits. See [Electron accessibility](COMPATIBILITY_ELECTRON.md) for supported roles and limits |
| Native shell | The native calls of the main process are in [the Electron table](COMPATIBILITY_ELECTRON.md). Notifications, jump lists and shortcut links are not there. `alert()`, `confirm()` and `prompt()` show nothing |
| Window changes | `setHasShadow` changes only frameless windows. `setIgnoreMouseEvents` has no `forward`. Mica, the edited mark and the level of always on top have no effect |
| File drop | A drop from another app carries files only. Pages get the enter and the drop together, with no `dragover` or `dragleave` |
| Frame pacing | Each window follows the vertical blanks of the monitor that has most of it. A window that spans two monitors with different rates follows only that one |
| Hidden windows | A window on another virtual desktop draws no frames. A window that other windows fully cover still draws each frame |
| Scrolling | For a single whole-pixel scroll in a fixed rectangle, Direct3D reuses the pixels that stay and redraws exposed edges and other changed areas. Captures, unsupported partial clears and unsafe copies use a full redraw |
| Cursor | Over a window that is not active, the cursor stays that of the active page |
| AOT | `omapp build --aot` builds for the host architecture (x64 or arm64). Keep `app.aot`, `app.bundle` and `JavaScriptCore.dll` beside the executable. The build needs no C compiler |
