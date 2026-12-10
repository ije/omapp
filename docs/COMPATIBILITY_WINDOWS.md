# Windows Compatibility

These parts of the Windows backend differ from Chrome and Electron on Windows:

| Feature | Support |
|---|---|
| Mouse wheel | With the "one screen at a time" wheel setting, one notch scrolls a box to its end, where Chrome scrolls one page |
| Text antialiasing | Text is grayscale, where Chrome uses ClearType. Linux is also grayscale, where Chrome follows the fontconfig setting |
| Fonts | Only the first installed family of a `font-family` list is used. `font-variation-settings` and `font-optical-sizing` have no effect, and a variable web font draws only its default instance. Web fonts get no synthetic bold or slant. No hyphenation. `-webkit-text-stroke` draws only the fill |
| Native shell | Dialogs, `shell`, `screen`, the Electron `clipboard` and the other native calls of the main process are not there: see [the Electron table](COMPATIBILITY_ELECTRON.md). `alert()`, `confirm()` and `prompt()` show nothing |
| Window changes | Opacity, shadow, ignore mouse events, focusable, aspect ratio, Mica, the edited mark, the modal flag of a parent and the level of always on top have no effect |
| File drop | A drop from another app carries files only. Pages get the enter and the drop together, with no `dragover` or `dragleave` |
| Frame pacing | One thread paces all windows on the primary display, with the refresh rate read one time at start. A window on a second monitor with another rate does not follow that rate |
| Hidden windows | A window that other windows fully cover still draws each frame |
| Scrolling | A scroll paints the whole viewport, where macOS and Linux copy the pixels that stay |
| Cursor | Over a window that is not active, the cursor stays that of the active page |
| AOT | `omapp build --aot` is not available |
