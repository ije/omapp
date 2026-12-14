---
name: omapp-devtools
description: Debug a running omapp app over local HTTP with curl. Screenshots, DOM, JavaScript evaluation, console, mouse and keyboard input, network and IPC logs, storage, memory, CPU and frame profiles, and a breakpoint debugger. Use it when you run, test, or debug an app with `omapp run`.
---

# omapp devtools

`omapp run` can serve devtools on a local port. Call the tools with `curl`. No MCP setup is necessary.

## Start the app

Start the app in the background. Port `0` picks a free port:

```sh
omapp run --enable-devtools-mcp --devtools-mcp-port 0
```

Read the URL from the output line `omapp: devtools MCP server at http://127.0.0.1:<port>/<token>`. The token is random for each `omapp run`, and a request without it gets HTTP 403. MCP clients use `<URL>/mcp`.
Add `--watch` to restart on main code changes and reload pages on page code changes. The URL stays the same after a restart.
Stop the app when you are done.

## Call a tool

Send the JSON arguments as the POST body. The answer is text, JSON, or PNG. An error answers HTTP 400 with a message. An answer over 100000 bytes is cut, with a note at the end.

```sh
D=http://127.0.0.1:<port>/<token>    # the URL that the app printed
curl -s $D/                         # all tools and their arguments
curl -s $D/windows -d '{}'
curl -s $D/paint -d '{"window":1}'
curl -s $D/evaluate -d '{"expression":"document.title","window":1}'
curl -s $D/screenshot -d '{"window":1}' -o /tmp/shot.png    # then read the PNG
curl -s $D/storage -d '{"window":1,"area":"local","set":{"theme":"dark"}}'
curl -s $D/dialog -d '{"answers":[{"paths":["/tmp/in.txt"]}]}'    # the next file dialog picks /tmp/in.txt
```

With a Rust main (`"type": "rust"`), there is no main-process JavaScript: `evaluate`, `wait` and `debugger` need a `window`, `navigate` loads the page from the page thread, and `dialog` and `clipboard` answer the native dialogs of the `omapp::dialog` module and the system clipboard.

Window ids come from `windows`. Without `window`, `evaluate`, `debugger` and `wait` with an `expression` use the main process, and the other tools use the first window. While only a page is paused, `evaluate` and the debugger actions `state`, `resume` and the steps use that page. `windows` lists a busy or paused window with an `error` instead of its details. Lines and columns are 1-based and refer to your source files. Like Playwright, pages count as focused while this server runs, so hidden windows get focus events and `:focus` styles, and pages get no `focus` or `blur` on `window`.

| Tool | Use |
|---|---|
| `windows` | Open windows: id, title, URL, bounds, cursor |
| `paint` | Pass an optional `window`. `startup` measures ms from CLI launch to the window's first contentful paint. `fcp` and `lcp` measure ms from the current page load to first and largest contentful paint. Times are `null` before paint. `type` and `size` describe the largest visible text block or image in square CSS pixels. A click, key press or scroll sets `final` and stops LCP updates. Navigation resets the page measurements and keeps `startup` |
| `evaluate` | Run JavaScript in the main process or a page. Promises are awaited |
| `screenshot` | PNG of a window, or of one element with `selector` |
| `dom` | HTML of the page or of an element, its box, computed `styles`, and with `"rules":true` the CSS rules that match it. `shadow` is the HTML of its shadow root. In the selectors of all tools, `>>>` goes into a shadow root: `my-app >>> button` |
| `input` | Real input: `click`, `move`, `press`, `pressed_move` and `release` for a paced drag, `drag` (from `x`, `y` to `to_x`, `to_y`), `drop` (`paths`, or `data` by type like `{"text/plain":"hi"}`, dragged in from another app, with `hold` or `leave`), `scroll` (trackpad pixels, or mouse wheel lines with `"lines":true`, and a gesture `"phase"`: `began`, `changed`, `ended`, `momentum`, `momentum_ended`, which spreads the scroll over the next frames), `pinch` (one trackpad pinch step by `scale`, like 1.1), `key` (`enter`, `cmd-a`), `type`. `modifiers` holds keys during a mouse, scroll or drop action, like `shift` or `cmd-shift`. `pressure` (0 to 1) makes the pointer a pen, with `tilt_x` and `tilt_y` |
| `text` | The visible text of a page, one line for each row on the screen from top to bottom, each with the `[x,y]` of its start |
| `dialog` | Stub dialogs so that none stops the app: `dialog.show*`, page `alert`, `confirm` and `prompt`, and `<input type=file>` take the next of the queued `answers` (`{"paths":[...]}`, `{"path":"..."}`, `{"response":1,"checkbox":true,"text":"..."}`, `{"canceled":true}`), or cancel when none is left. Answers the dialogs that showed since the last call. `"off":true` removes the stub |
| `clipboard` | Read the clipboard text, or write `text` |
| `console` | Console messages and uncaught errors since the last call. Each message starts with its number. When more clients read, pass `since` with the last number you read |
| `wait` | Wait until a `selector` matches in a page or an `expression` is true, or with `until` until the window drew a `frame` with all changes before the call, or is `idle` (its pixels stay the same for 100 ms). `timeout` in ms, default 5000 |
| `emulate` | Resize the content of a window with `width` and `height`. Set `color_scheme` (`light`, `dark`) and `reduced_motion` (`reduce`, `no-preference`) for all windows, until you set them to `system`. `"overlay":true` turns on the debug overlays of a window: each frame shows its damage regions in red and the boxes it built in blue (macOS), and `windows` gives them in `state.overlay` |
| `navigate` | Load a `url` in a `window`, or reload its page, and wait for the load |
| `network` | The last 1000 requests of `fetch`, XHR, `EventSource`, WebSocket and remote images and fonts: method, URL, status, type, bytes `sent` and received (`size`), `start` and `duration` in ms. Filter with `window` and `since` (the last `id` you read). `body` adds the first bytes of each response, `clear` empties the list. Only requests after the server started are there |
| `ipc` | The last 1000 bridge messages: IPC between main and preload scripts, and `contextBridge` calls between a page and its preload, with `time`, `from`, `to`, `kind`, `channel` and `size`. Filter with `window` and `since`, empty with `clear` |
| `memory` | Without `window`: process memory, the heap of the main process (`main`), and for each window its JavaScript heap, DOM arena `slots` (`attached`, `free`), `native` parts in bytes (box tree, text cache, scene, canvas pixels, GPU atlas, layer textures and drawables on macOS and Linux, view caches) and `maps`, the collections with node keys as `[length, capacity, bytes]`, and `nativeTotal`. With `window`: that window only. `gc`, `snapshot` (a heap snapshot file, which the next snapshot replaces and the app removes when it quits) |
| `profile` | JavaScript samples of the main process and all windows, frames and the layouts that scripts force outside of frames, CPU. `{"duration":3000}`, or `action` `start` and `stop`. `"cpuprofile":"<folder>"` also writes a call tree for each thread, which Chrome DevTools and speedscope open. `"records":"<file>"` writes the values of each frame and layout as JSON, to find the long frames |
| `sample` | macOS and Linux. Samples the app each millisecond for `duration` ms (default 3000), with the system `sample` command on macOS and a signal on Linux, and gives the native functions with the most self time in the render threads, or in the threads with `thread` in their name, with demangled Rust names. A release build shows addresses: build the runtime with `cargo build --profile profiling` for names. On Linux the names come from `llvm-addr2line` or `addr2line`. Do not time a run while it samples: it keeps the CPU busy |
| `compare` | Compare a window, or one element with `selector`, with headless Chrome: the page as it shows now, without its scripts and with all its style rules, loads in Chrome at the same viewport. Gives the boxes whose rects differ by more than `tolerance` CSS pixels (default 1) and the percent of pixels that differ. `save` writes Chrome's screenshot to a PNG file. `chrome` is the path of another Chrome. Each step, like the start of Chrome, fails after `timeout` ms (default 60000). Needs Node.js and `npx @puppeteer/browsers install chrome-headless-shell@156.0.8078.80 --path ~/.cache/puppeteer`. Files of the app, like `omapp://` images and fonts, do not load in Chrome |
| `storage` | `localStorage`, `sessionStorage`, `document.cookie` and the IndexedDB databases with the record count of each store. To change one `area` (`local`, `session`, `cookie`) first, pass `set` (an object), `remove` (a list of keys) or `clear` |
| `debugger` | Breakpoints, logpoints, pause, step, call stack, variables and watch expressions |

## Read a profile

For each window, `profile` gives the frames and the forced layouts in separate lines, each with the time from the frame start to the GPU submit (avg, p95, max), then:

- `Stages, avg/max ms`: `Script` (scroll events, animation frame callbacks, resize observers, and the layouts that they force), `Restyle`, `Prepare` (visibility, animations, change detection), `Build` (elements), `Commit`, `Layout`, `Prepaint`, `Paint`, `Diff` (scene diff), `Gpu` (record and submit), `Finish`, and `Other`, the time that no stage covers.
- `Counts, sum/avg/max` for each record, only the ones above 0. Style: `Restyles`, `Restyled` nodes, `Matches`. Build: `Elements`, `Creates`, `Kept`, `Recolors` (kept boxes that took new colors in place), `Reads`, `Replays`, `Spacers`, `Wakes`, `InlineTexts` and `InlineShares`, `ShareTries` and `ShareHits`, `PlanMisses`, `ReadScans`. Layout: `Passes`, `Settles`, `Builds`, `Layouts`, `Perform` and `Size` Taffy computes, `Cached` cache hits, `Hidden`, `Text`. Paint: `Prepaints`, `Unpainted` (layouts for scripts that left the prepaint to the frame), `Keeps`, `Skips`, `Shifts`, `Paints`, `Restarts`, `Culls`, `Copies` of old paint with the instances they `Replayed` and the copies that `Moved`, `Instances` in the scene, `Hashed` by the diff, `Regions` of damage, `Recorded` instances, bytes `Uploaded` to atlas textures, `TextLookups`, `TextMisses`, `TextSwept`. Host: `HostCalls`, `Wrappers` made, nodes `Removed` and `Released`, `Collections` (sweeps after a GC that freed nodes). Slow paths: `FullCascades`, `WalkFull`, `WalkGiveUps`, `WalkMost`, `FullChanges`, `RewalkScans`, `FullVisibility` with its cause (`VisReskipped`, `VisUncascaded`, `VisRewalked`, `VisNoLast`, `VisFlipped`), `FullLists`, `FlatLists`, `LogOverflows`, `LogScans`, and `ArenaCopies` with their `ArenaBytes`.
- `Node maps ... length/capacity` at the stop.

Timers and counters run only while a profile runs, in all builds. A profile keeps at most 65536 frames and 65536 JavaScript samples for each thread, and the report says when it stopped at a limit. The work of a frame that drew nothing goes into the next record. A profile keeps the CPU busy, so its times are shorter than the times of an app that was idle before the frame.

The `records` file has `names` and `records`. Each record is `[window, layout, values]` in frame order: `layout` is true for a layout that a script forced outside of a frame, and `values` follow `names`, where a name with `ns:` is a time in nanoseconds (`ns:Total` first, then each stage) and the others are the counts.

## Read the network and IPC

```sh
curl -s $D/network -d '{"window":1,"body":200}'    # JSON list, with the first 200 bytes of each body
curl -s $D/ipc -d '{"window":1}'                   # IPC messages to and from window 1
```

## Debug with breakpoints

1. Set a breakpoint: `curl -s $D/debugger -d '{"action":"break","url":"src/app.ts","line":12}'`. Add `"window":1` for page code.
2. Make the code run, for example `curl -s $D/input -d '{"action":"click","selector":"#save","window":1}'`. A call that hits the breakpoint answers `The app paused in the debugger at ...`.
3. Read the call stack and variables: `curl -s $D/debugger -d '{"action":"state"}'`. `evaluate` runs in the paused frame.
4. Continue with `step_over`, `step_into`, `step_out` or `resume`.

A logpoint logs without a pause: add `"log":"'x is', x"` to `break`, and read the messages with `console`. `{"action":"watch","expression":"items.length"}` adds an expression that `state` shows for the selected frame. `unwatch` removes one `expression`, or all.

While the app is paused, its windows do not draw, and `windows`, `screenshot`, `input` and `memory` fail. Resume before you use them. Remove breakpoints with `{"action":"clear"}`.
