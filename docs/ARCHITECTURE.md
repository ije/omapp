# Architecture

`omapp` is a Rust desktop runtime with Electron-compatible APIs. It runs JavaScript on LightJS and implements its own DOM, CSS, layout, and GPU renderer. Rust and JavaScript modules provide the Web and Node APIs.

`BrowserWindow` uses this custom renderer. `WebContentsView` and `<iframe>` use the system web view. These are separate paths with different capabilities. The compatibility files describe the supported APIs and their limits: [DOM](COMPATIBILITY_DOM.md), [CSS](COMPATIBILITY_CSS.md), [Electron](COMPATIBILITY_ELECTRON.md), [Node.js](COMPATIBILITY_NODEJS.md), [Windows](COMPATIBILITY_WINDOWS.md), and [Linux](COMPATIBILITY_LINUX.md).

## Source layout

| Path | Responsibility |
|---|---|
| [src](../src) | The public `omapp` crate for Rust apps |
| [crates/cli](../crates/cli) | The `omapp` command, module bundler, development loop, and app packages |
| [crates/runtime](../crates/runtime) | App lifecycle, the JavaScript engine, Electron and Node APIs, DOM, CSS, and page rendering |
| [crates/renderer](../crates/renderer) | Native windows, input, retained box trees, layout, text, atlases, and GPU backends |
| [crates/webview](../crates/webview) | System web views and their native bridge |
| [crates/webgpu](../crates/webgpu) | The optional WebGPU API through wgpu |
| [crates/terminal](../crates/terminal) | The optional terminal for `<terminal>`: libghostty-vt and the PTY of the program |
| [crates/devtools](../crates/devtools) | The local MCP server and the optional performance display |
| [crates/lightjs](../crates/lightjs) | The build of LightJS and the bindings to its host API |
| [crates/abi](../crates/abi) | The C ABI types and version constants that the runtime and the native plugins share |
| [packages](../packages) | npm launcher, TypeScript declarations, and packages for each platform and architecture |
| [scripts](../scripts) | FFmpeg, libghostty-vt, and npm package builds, and test tools |

The runtime separates JavaScript API objects from native state.

- [build](../crates/runtime/build) holds the Electron platform rules and the macOS linker order file.
- [js](../crates/runtime/js) contains the event loop and scripts for DOM, Electron, Node, and Web APIs.
- [src/style](../crates/runtime/src/style) computes styles. Its [css](../crates/runtime/src/style/css) module parses CSS.
- [src/web](../crates/runtime/src/web) implements Web APIs, including [networking](../crates/runtime/src/web/net) and [storage](../crates/runtime/src/web/storage).
- [src/engine](../crates/runtime/src/engine) runs JavaScript on LightJS.
- [src/host](../crates/runtime/src/host) connects contexts to Rust and checks access by context role. It owns page documents, native resources, and commands.
- [bundle.rs](../crates/runtime/src/bundle.rs) describes the app package.

## Build and startup

```mermaid
flowchart LR
    Source[App source and package.json] --> Bundler[CLI bundler]
    Bundler --> Dev[Development bundle over a pipe]
    Bundler --> Package[Executable, app.bundle, and libraries]
    Dev --> Runtime[omapp-runtime or Rust app binary]
    Package --> Runtime
    Runtime --> Main[Main script or Rust setup]
    Main --> Windows[BrowserWindow pages]
    Windows --> DOM[DOM and CSS]
    DOM --> Renderer[Layout and GPU renderer]
```

JavaScript apps use `omapp-runtime` as their executable and `app.js` as their main entry. Apps with `"type": "rust"` use a Cargo binary linked to `omapp`. Their entry calls `app::run()`, creates windows, and registers native handlers through the [Rust app API](../crates/runtime/src/desktop/app.rs). [RUST_APPS.md](RUST_APPS.md) is the guide.

### Bundler

The [bundler](../crates/cli/src/bundler/mod.rs) uses Oxc to parse, transform, and minify JavaScript, TypeScript, and JSX. It resolves dependencies separately for main, preload, and page code. It also processes HTML, CSS, assets, workers, native addons, and custom loaders.

For each file that matches a loader in `package.json`, the bundler calls `load({ filename, content, isDev })`. In `omapp dev`, `isDev` is `true` and `process.env.NODE_ENV` is `"development"`. In `omapp run` and `omapp build`, they are `false` and `"production"`. Loaders run during compilation. The app bundle contains their output and omits the loader scripts.

The main thread resolves imports and links modules in order. Up to one build thread per core parses and transforms the next files in the queue. The queue holds at most one prepared syntax tree per worker. Linking a module releases its tree and makes room for another file. In a production build, the workers also minify the modules by levels of the import order, so each module compiles after the modules that import it. They minify the flat modules last. The result is the same for any count of threads.

`omapp dev`, `omapp run` and `omapp build` keep the compiled modules for the next build, in `node_modules/.cache/omapp` beside the app's `package.json`, or in `omapp/modules` of the system cache folder when the app has no `node_modules`. A file has one graph of modules for each realm and entry, with a hash of the CLI executable, the app root, the build mode and options, the features, `import.meta.env` and the loaders in the file name. A module is used again only when the hash of its file content and its compiler options are the same, and its imports resolve to the same modules. When the folder is larger than 512 MB, a build removes the graphs that builds used least recently. A cached module keeps the module numbers of the build that made it. So `omapp build` numbers the modules again in the order that the build reached them, and gives the same bytes as a build with no cache.

The bundler maps `electron` and `omapp` imports to runtime APIs. It finds the files of the app from literal values in the code:

- `import.meta.resolve()` identifies a page or a script chunk.
- `new Worker()`, `fork()`, and `webPreferences.preload` with a path that the bundler can read make a script chunk. In main and preload code of the app, `Worker` of `worker_threads` and `fork()` of `child_process` and `utilityProcess` must have such a path, like `new Worker(new URL('./worker.js', import.meta.url))` or `fork(join(__dirname, 'child.js'))`. Another value fails the build with `Unknown script`, because the script is not in the bundle. The build allows it with `eval: true`, with `execPath` for `fork()`, or with the `jsExecute` feature. Code of packages keeps the value as written.
- `importScripts()` of an app file in a page worker makes a script chunk that runs as a classic script, not as a module.
- A statically resolved `WebContentsView` preload and its optional `pageScript` are separate entry points. Their chunks carry a script type marker that main checks before creating the web view. The guest preload can import only the guest IPC API from omapp. The page script cannot import it.
- A worker or an `importScripts()` URL that the bundler can't read stays as written. At run time, it loads a file of the app by the asset map that `fetch()` of `app:///` uses, so only the files of the build and of the `public` folder load. The worker thread reads a classic script and runs it as it is. A module worker imports the file, and the module loader of the worker fetches its imports from the same map.
- `loadFile()` in main code includes the target HTML and its dependencies.
- An explicit `?url` import can also bundle extensionless files as binary assets. In main and preload code, `?asset` bundles the file the same way and gives its file path. A CSS import with `?inline` gives the processed CSS as a string without adding a style sheet. A CSS file that a page script or an alternate `<link>` names becomes a style sheet of the bundle.
- As in Vite, the files of the `public` folder next to the app's `package.json` are at the root of `app:///` as they are, so a page can `fetch('/locales/en.json')` in `omapp dev`, `omapp run` and built apps. A built app keeps them in `Resources/public`. A file with the name of a file of the build, like `index.html`, fails the build. Hidden files stay out.

The bundler follows the usual resolution rules:

- Package `exports` and `imports` match the conditions of the realm (`browser`, or `node` and its related conditions), `import` or `require`, and the build mode. The first matching condition in the package wins. Apps and custom loaders use `development` for `omapp dev` and `production` for `omapp run` and `omapp build`.
- Like Node.js, a package with `exports` imports itself by its name before `node_modules`, and its files keep the transform of the app.
- In page code, the object form of the `browser` field replaces files and modules. Like esbuild, a `package.json` with no name and no map in a folder of a package keeps the map of the package.
- App code takes its compiler options from the nearest `tsconfig.json`, also through `extends`. Of the decorators, only `experimentalDecorators` works. Standard decorators fail the build.
- `import.meta.glob()` works as in Vite: `**`, `!` patterns and arrays, and the options `eager`, `import`, `query`, `as`, `base` and `exhaustive`. The bundler adds the files that match at build time. With `eager` and `import`, a file without that export fails the build, as a static import does. In `omapp dev`, a new file in a folder of a glob doesn't rebuild yet.
- All code of the app is in the bundle, so the build must know the module of each `import()` and `require()` of app code. A string works. A path from `import.meta.url`, `__dirname` or `__filename` works too, like `import(new URL('./dep.mjs', import.meta.url))` and `require(join(__dirname, './dep.cjs'))`. Another name, like `require('./dep' + ext)`, fails the build with `Unknown import`. At run time, `require()` finds only the built-in modules and the modules of the bundle. `import()` of a computed name builds only with `jsExecute` or `httpImport`, to load a `data:`, `blob:` or `http(s):` URL when the code runs, and never for a name that starts with `.` or `/`. Use `import.meta.glob()` to load one of many files.
- A branch that the build mode turns off loads no module: in `if (process.env.NODE_ENV === 'development') require('./dev.js'); else require('./prod.js')`, only one file goes into the bundle, and the other call becomes `void 0`. This works for `if`, `?:`, `&&` and `||` with `process.env.NODE_ENV` and the `import.meta.env` values.
- An unresolved literal `import()` in a package rejects at run time, so packages can handle missing optional modules. A package can't fail the build for a computed name. As in Vite, its `import()` of a template that starts with `./` or `../` and ends with a file extension, like ``import(`./locales/${name}.json`)``, imports one of the files that match it, with each `${}` as `*`. A `+` chain of strings, like `import('./locales/' + name + '.json')`, works the same. Another value rejects. Like esbuild, `require()` of such a name takes the modules of the folder, with no extension needed. Like Node.js, a key without the extension and a folder with an `index` file also match. Another value throws `MODULE_NOT_FOUND`.
- A stylesheet that imports `tailwindcss` goes through the [Tailwind compiler](../crates/cli/src/bundler/tailwind/mod.rs) of the bundler, after its `@import` rules are inline. The compiler reads the theme, `@utility` and `@custom-variant` rules, writes the rules of the classes that the source files use, and replaces `@apply`, `@variant` and the theme functions. The result is plain CSS, so the runtime has no Tailwind code. The [scanner](../crates/cli/src/bundler/tailwind/scan.rs) finds the classes as Tailwind does: it reads the files of the app folder that Git does not ignore, and the files of `@source`, and takes each word that can be a class. A build scans once for all its stylesheets. `omapp dev` watches the scanned files and keeps the words of the files that did not change.
- A `.module.css` file is a CSS Module, as in Vite: its classes, ids and keyframes get a scope, `:global` and `composes` work, and the import gives the scoped names as the default export and as named exports.
- `import.meta.env` has the build mode, the `env` object of `package.json`, and the `PUBLIC_` and `VITE_` variables of the `.env` files and of the build environment. The bundler replaces `process.env.NODE_ENV` with the build mode. No other variable goes into a bundle. `omapp dev` and `omapp run` give all variables of the `.env` files to the app process.

[Electron platform rules](../crates/runtime/build/electron_platform.rs) select JavaScript overrides and native operations for the Cargo target at build time. The same rules generate the [platform matrix](COMPATIBILITY_ELECTRON.md#platform-support). Run `OMAPP_UPDATE_ELECTRON_DOCS=1 cargo test -p omapp-runtime --test desktop compatibility_matrix` to update it.

### Module execution

Development bundles use module factories, namespace objects, and export getters. Production bundles use plain functions and shared export slots for eligible modules. The bundler resolves re-exports to their source bindings.

Modules with cycles, CommonJS, top-level await, or other incompatible constructs keep the general module loader. [modules.js](../crates/runtime/js/modules.js) executes the bundle and loads script chunks.
The bundler records type-only imports before the React compiler can remove their uses, then resolves their bindings in the transformed program.
The linker follows literal `require()` calls inside TypeScript UMD factories that receive `require` and `exports`.

Production bundles read an export of a CommonJS module from its `exports` object at each use, so the export is live and the read is a plain property read. A module of the general loader gets the module record instead, because its imports can run after it is set up. Only code that uses the namespace as an object, like `import * as ns` with `Object.keys(ns)`, a computed name or `import()`, gets a proxy of `exports`. Development bundles always read through the proxy.

`import defer` gives a proxy of the module namespace. The module runs when code first reads one of its exports.

### App bundle

[bundle.rs](../crates/runtime/src/bundle.rs) defines `app.bundle`. It starts with an eight-byte header: `APP\0` and a format version. Postcard data follows the header:

- Files: main code, script chunks, style sheets for `<link>` elements, package metadata, asset maps, and native addons.
- Pages: one packed block for each page, with its parsed HTML document, stylesheets, and inline style declarations.
- Skeletons: the list of functions of each script, see [LightJS](#lightjs).

Asset files stay beside the bundle. The runtime maps `app.bundle` into memory and keeps the main script, script chunks, and pages as slices of that mapping. Each script ends with NUL, so LightJS runs it there without a copy. The mapping stays until the process ends. A window unpacks its page when it loads the page. A new build replaces the bundle file, because an active app can still hold its mapping.

On macOS, the package uses `Contents/MacOS`, `Contents/Resources`, and `Contents/Frameworks`. Windows and Linux packages keep the executable, bundle, and libraries in the output directory. [packaging.rs](../crates/cli/src/packaging.rs) selects the libraries from the app features.

### LightJS

[LightJS](https://github.com/ije/lightjs) is a small JavaScript and WebAssembly engine in assembly and C, with a JIT for arm64 and x64. It has its own `Intl` data. [crates/lightjs](../crates/lightjs) builds it with Clang and links it into the executable. [fetch-lightjs.sh](../scripts/fetch-lightjs.sh) downloads the pinned commit to `target/lightjs`. Set `OMAPP_LIGHTJS_DIR` to build from another checkout. No engine library ships with an app. It supports macOS and Linux.

Values of LightJS hold 47-bit addresses. Linux loads position-independent executables above them on arm64, so the build scripts of the runtime and the CLI link with `-no-pie` there.

[src/engine](../crates/runtime/src/engine) is the only code that knows the engine:

- **Engine and realms**: each thread that runs JavaScript has one engine with its own heap. Each context is a realm of it: the page and its preload script, or the main script. The realms of a thread share its heap and microtask queue.
- **Host calls**: [prelude.js](../crates/runtime/src/engine/prelude.js) runs first in each realm and removes the engine's globals from it. A native function is a JavaScript function that calls `host(id, ...values)`. The call suspends the script and returns to Rust, which runs the function and resumes the script with the result. Rust can enter the engine again while a host call waits.
- **Values**: in Rust, a value is a number, a small constant or the address of a cell in the arena of the engine. The cells go when the call that made them ends, unless Rust protects them. Rust copies text before the engine runs again. The engine passes the content of an array or buffer, not the object, so the prelude puts it in a `Box` when Rust needs the object itself.
- **Buffers**: a result of up to 16 KB is copied into the heap. A larger one becomes an `ArrayBuffer` over the memory of Rust. The engine gives the memory back after a collection.
- **Time limit**: the thread `omapp-watchdog` checks all engines with a limit every 100 ms while one of them runs a script. It stops a page script after 10 seconds, and any script whose window or worker closes. Time in native functions does not count.
- **Errors**: the engine records the frames of an error and gives them to the prelude as `[function, file, line, column, flags]`. A `//# sourceURL=` line names a script. The prelude gives `error.stack` the form of V8 in all contexts, with `Error.captureStackTrace()`, `stackTraceLimit` and `prepareStackTrace`.

LightJS compiles source at run time, each function at its first call. There is no bytecode cache. The build scripts of the runtime and `omapp build` store a skeleton with each script: a list of its functions, about 25 bytes for each. With it, the engine skips a function until something calls it, and runs the script in place without a copy. All windows share one text. Scripts without a skeleton, as in `omapp dev`, are parsed in full when they load. The runtime supplies timers, task queues and native operations.

## Threads and ownership

The runtime uses threads in one process, so a native crash can end the whole app.

| Thread | Work |
|---|---|
| Main | Main script or Rust setup callback, menus, system web views, and native windows on macOS and Windows |
| Per-window render | Page and preload contexts, their LightJS engine, timers, DOM, layout, and GPU frames |
| Rust handler pool | `ipcRenderer.invoke()` and `sendSync()` handlers registered with `App::handle()`. It adds a thread when all are busy, up to 64, and a thread exits after 10 s without a job |
| Shared blocking pool | Async file work, glob scans, DNS lookup, crypto, zlib, and Node-API work, on up to four threads or `UV_THREADPOOL_SIZE` |
| Network | A shared Tokio runtime for HTTP, WebSocket, TCP, and server I/O |
| JavaScript workers | One thread and LightJS engine per worker. A shared worker is one thread for all pages that connect to it. A page worker loads the DOM script when it first uses a class of it, like `OffscreenCanvas` |
| Child processes | The network thread reads the output pipes and sees the exits on macOS and Linux. Windows uses one thread per pipe and per exit |
| Terminal programs | Three threads per program: output, input, and exit |

`Glob.scan()` starts on the blocking pool. `Glob.scanSync()` starts on the caller. When four or more directories are waiting, up to three pool threads can help. The caller keeps walking and waits only for jobs that have started, so a full pool can still finish every scan.

A page and its preload have separate globals but share an engine and a host. That engine belongs to their render thread. Main and render threads exchange commands and payloads through [host/link.rs](../crates/runtime/src/host/link.rs). JavaScript objects do not cross these queues. The preload reads the zoom factor and level of its window from shared state, so a resize callback can read them while the main thread waits for a frame. Zoom changes and CSS operations use the synchronous link to main, which checks the method and applies it to the sending window.

Each platform has its own owner of native windows and frame pacing:

- macOS: the main thread owns the windows. Display links deliver frame requests directly to render threads. AppKit starts file drags on the main thread. Asynchronous safeStorage requests use a background queue so a Keychain prompt can wait while the UI handles events. ScreenCaptureKit enumerates sources and creates thumbnails asynchronously, then sends one reply through the native event queue.
- Windows: the Win32 message thread owns the windows. A pacing thread for each monitor waits for its vertical blank and posts ticks to the render threads of the windows on it. Each render thread owns its swap chain and composition device. Windows share one D3D11 device and its shaders. A thread holds the device lock while it draws a frame, because the immediate context is not thread-safe. After a device loss, each window moves to the new device when it draws.
- Linux: one display thread reads Wayland or X11 events and owns native surfaces and the clipboard. Windows share a GPU device and compiled pipelines. Wayland uses compositor frame callbacks, and X11 uses a timer.

### Event loop and frames

[bootstrap.js](../crates/runtime/js/bootstrap.js) manages timers and task phases. Native completion events wake the thread that owns the context. LightJS does not wake the thread for its own work, like `FinalizationRegistry` callbacks, async WebAssembly results and `Atomics.waitAsync()`. While some of it is pending, the loop polls the engine every 4 ms.

Each task has a microtask checkpoint. A tick runs due tasks for at most 8 ms. On a render thread, a tick returns when a frame, input, or a command waits. The loop arms the next timer and requests a frame only when the page needs one, so an idle app does not wake.

Idle callbacks run one at a time after timers, I/O and immediates. The loop checks for pending input and frames before each callback. A missed animation deadline leaves the callbacks for the next frame.

On macOS, the first frame of a visible window starts layout while AppKit opens the window. Metal waits for the native view before drawing. A focus change reaches the page but only requests a redraw if the last frame painted something that reads the window's focus, like a caret or terminal. That paint never copies into a later frame, so each frame reads focus again. Page changes from event handlers still request their own frames.

A requested frame draws at once when no frame used the last display tick, as in Chrome. So the first frame after an idle time does not wait for the display link, which stops after 30 ticks without a frame. Later frames come with the display ticks, one per refresh.

A frame does its work in this order, as in Chrome:

1. Move the scrolls that run by one step.
2. Publish viewport and pixel ratio changes, then run resize events, scroll events and animation frame callbacks.
3. Lay out the page.
4. Run resize observers. A callback that changes the page causes one more layout.
5. Paint.
6. Run intersection observer callbacks in a task after the frame.

### Communication

[bridge.js](../crates/runtime/js/electron/bridge.js) implements IPC and `contextBridge`. Rust handlers accept JSON values. `AppHandle` lets Rust threads send events to pages or request app exit.

IPC, `contextBridge`, workers, and `structuredClone()` use one structured clone, in [worker.js](../crates/runtime/js/web/worker.js).
Between a page and its preload, long strings of `contextBridge` go next to the JSON text of the message as they are.

- Rust carries the JSON envelope and buffers between JavaScript contexts without parsing them. A page and its preload share a thread and an engine, so they pass the same immutable text and copies of the buffers directly.
- The codec is JavaScript. It calls each getter once and never calls `toJSON`. It writes objects and arrays as a flat list of values. Consecutive records with the same keys in the same order share a key list. References use the order in which the encoder first visits each object. Special types use separate graph nodes.
- LightJS clones plain data for a local `structuredClone()` (`__ljsClone`). For other values, the clone reads the lists and nodes directly. History and IndexedDB save the JSON. The decoder also reads older graph formats in IndexedDB.
- Binary buffers travel beside the text. A transferred `ArrayBuffer` is copied once and detached, and a `SharedArrayBuffer` shares its memory.

A `BroadcastChannel` and the `storage` event use subscriber lists for the whole process. A change sets a flag on each other subscriber and wakes its thread. Contexts without a subscription do not wake.

Worker messages use the same flag: a context reads its workers only after a wake that brought their events.

IndexedDB ([indexeddb.rs](../crates/runtime/src/web/storage/indexeddb.rs)) keeps one scheduler for each storage file in the process. It holds the open connections, the transactions in their order, and the open and delete requests. A change moves them on and posts events, like `start`, `versionchange` and `blocked`, to the contexts that own them, with the same flag and wake. A transaction uses its own SQLite connection, and stores its values as the JSON text of the clone with the buffers as bytes. The scheduler keeps the writers of the process apart, so only a writer in another process can hold the file. Then a write transaction does not wait on the thread: its request runs again 10 ms later. A write commit, with its fsync, runs on the blocking pool of the network runtime and posts `committed` to the context; its transaction keeps its scope until then. A read-only commit writes nothing, so it ends on the page thread. The process waits at most 3 seconds for the commits in flight before it exits.

A page request for a scheme of `protocol.handle()` starts on the network thread, like other page requests. [scheme.rs](../crates/runtime/src/web/net/scheme.rs) posts it to main and waits there, so a page thread never waits for the handler. Main sends the status and the headers, then the chunks of the body. It stops at 1 MB that the page has not taken, and the network thread asks it to go on at half of that. When the page drops the request, main aborts it. While main has no handler, a request reads only one flag.

`omapp.serve()` cancels pending TLS handshakes after 30 seconds or when the server stops. If a response stream fails while its queue is full, a task on the network runtime waits for room to send the error. This keeps the client from treating a partial response as complete.

Main and pages wait for each other in few places:

- Synchronous page calls, like `ipcRenderer.sendSync()` and `window.open()`, wait for main.
- On macOS, native input and IME queries wait at most 100 ms for a page. Live resize waits at most 8 ms for a frame.
- Window commands execute on main. While main listens for `will-navigate`, a page asks main before it goes to another page.
- Close and quit requests interrupt page JavaScript, so a page script that hangs cannot prevent shutdown.
- Main dispatch uses common run loop modes, so native work continues inside modal dialogs and menus. A nested loop defers events that need main JavaScript.

## Context roles and feature flags

The runtime defines three [roles](../crates/runtime/src/engine/mod.rs): main, preload, and renderer. Rust derives Node API access and web TLS trust from the role. The bundler checks module access, and the native bridge checks each operation again.

- Main code can use desktop APIs and the supported Node APIs.
- Preloads can use the supported Node APIs and a limited Electron API. Their `document` proxy, the event methods of their `window` and their DOM interfaces access the page through the context bridge.
- Page code gets Web APIs and the APIs that its preload exposes. It has no direct Node or native bridge access.
- A worker gets the access of the context that creates it.

Rust calls JavaScript functions for native events, frames, and IPC, like `__omappDispatch` and `__omappTick`. In main and preload contexts these functions are on the global object. A page gets them on a separate object that only the runtime scripts and Rust keep, so page code cannot see, call, or replace them.

`BrowserWindow` preloads run only for bundled pages and files inside the app directory. HTML strings and external files get no preload. Package, HTML, and window preloads share a module registry for the life of the document.

The `features` array in `package.json` controls optional behavior. Each entry of `Feature` in [bundle.rs](../crates/runtime/src/bundle.rs) is off unless `package.json` turns it on.

| Feature | Effect |
|---|---|
| `jsExecute` | Permits page code generation, such as `eval()` and `new Function()`, imports and workers from `data:` or `blob:` URLs, and `ShadowRealm`. In main, preloads and Node.js children, permits modules and scripts from files on disk |
| `httpImport` | Permits remote JavaScript and CSS imports. With `jsExecute`, a page can also insert a remote classic script at runtime. Its code runs in the page and has access to the APIs exposed by preload |
| `localNetwork` | Permits page access to private network addresses |
| `webgpu` | Enables the WebGPU API |
| `media` | Enables `<video>`, and the audio formats of FFmpeg for `<audio>`. Without it, `<audio>` plays only WAV files |
| `reactCompiler` | Enables the Oxc React compiler for app page modules |
| `terminal` | Enables the `<terminal>` element and its sessions, which let preload scripts run programs |

Without `localNetwork`, page fetch, WebSocket, remote CSS images, and remote fonts reject private addresses, except loopback ports that the app itself serves. Main code also trusts `NODE_EXTRA_CA_CERTS`. Pages and preloads use the system roots.

## Page rendering

The custom page pipeline has four stages:

1. [DOM](../crates/runtime/src/dom) stores nodes, attributes, text, state, and revision counters. JavaScript wrappers in [js/dom](../crates/runtime/js/dom) expose these nodes to page code.
2. [Style](../crates/runtime/src/style) matches selectors and computes the cascade, inheritance, custom properties, and animations.
3. [Render](../crates/runtime/src/render) converts styled DOM nodes into renderer nodes, text, controls, images, and effects.
4. [Renderer](../crates/renderer/src) keeps the box tree, lays out boxes, shapes text, and submits GPU commands.

The runtime owns HTML and CSS behavior. The renderer owns windows and the lower-level box, text, and graphics APIs.

### Layout

- **Blocks**: the page collapses margins when it builds its boxes. The renderer adds the collapsed values when it places the next box.
- **Grid**: the runtime converts grid styles to a `GridStyle` for the container and a `GridCell` for each item. The renderer measures the items, sizes the tracks, and places the items in [grid.rs](../crates/renderer/src/app/window/tree/grid.rs). A grid area supplies the percentage base for its item.
- **Subgrid**: a subgrid gives its item contributions to the parent. The parent supplies the used tracks, gaps, names, and baselines.
- **Tables**: a table uses the grid algorithm. It supplies column widths, row heights, and its requested height. Row groups and rows use `display: contents`.
- **Fieldset**: a fieldset with a legend holds its content in an anonymous box. The legend sits on the top border.
- **Vertical text**: `Style::turn` swaps the axes of a frame and its inner box.
- **Inline atoms**: an inline-block, image, or control in a line is a child box. The paragraph measures it for line breaks, line height, and baseline.
- **Floats**: floats are boxes of their block column. The renderer places them as in CSS 2, in a list for the block formatting context. Boxes beside floats skip the layout cache.
- **`::before` and `::after`**: a drawn pseudo-element gets a hidden node in the DOM arena, with its element as parent. No child list holds it, it has no wrapper, and no DOM API finds it; `Document::pseudos` links it to its element. The style pass (`Styles::sync_pseudos`) makes and frees these nodes after each pass and gives them the pseudo-element styles, shared by elements with the same styles. The normal builder builds their boxes by node id, and the generated content is the content of that box (`create/pseudos.rs`). An inline one with plain text stays runs of the text of its element. Hit tests visit their boxes and give the element.
- **Columns**: the renderer lays out the flow of a multi-column box as one column. Then it finds the break chances, balances the height, and moves each box into its column.

Some build inputs depend on the containing block, like sticky insets. The runtime marks these boxes with `READS_BLOCK`. If an area that a box read changes, the runtime builds that box again in the same frame.

### Layout mirror

Page scripts read geometry from the layout mirror, a buffer that the page shares with Rust. It has the border box of each node, the scroll offsets, a count of layouts, and a count of style changes.

A read after a DOM change or a scroll lays out the page first, unless a layout came after the change. A scroll offset needs no layout. This layout skips the prepaint when the tree shows that each box stays where the last prepaint placed it, with the same size, and with hooks that give scripts the same values: a change that only paints, like the color of a box or of text, then costs only the build and the layout. New hooks are compared first, so a change that moves boxes costs no walk of the tree. The frame does the prepaint. An animated transform on a composited layer also needs prepaint for a geometry read. Reads of text ranges and hit tests need the prepaint, so they run it first. In debug builds, each second such layout runs the prepaint and checks that the mirror stays the same. Resize observers measure a box only when the mirror shows that its inputs changed, so a target without changes costs no host call.

Detached nodes have no boxes, so reading their geometry leaves pending layout work alone. For controls and other explicitly focusable elements, a style pass checks visibility and inert ancestors before focus changes. Scroll containers, shadow trees and styles that depend on layout still use the layout mirror. Setting a new element's scroll offset to zero skips layout if it has no current offset, pending scroll or snap points. Scrolling an element into view leaves the mirror valid when the scroll offset stays the same.

### Incremental work

Each stage does work only for what changed. Debug builds compare each incremental result with a fresh result.

**Style**

- DOM revisions and selector dependencies limit style updates to affected nodes. Computed styles use chunks with copy-on-write storage.
- A selector match records the tag, attributes, classes, state, children and sibling positions it reads. A change marks only the nodes that read this data. Matches along an ancestor chain share a single record stored in reverse order.
- The result of each `:has()` is kept for its node. The nodes that depend on it get a new style only when the result changes.
- A new or deleted rule marks only the nodes that can match it. Identical style elements share a parsed sheet, but each occurrence keeps its own place in the cascade. A rule whose subject has no key, like `:is(.a > *)`, marks the children or the descendants of the nodes with the key of its parent compound. A rule that any node can match uses a full style pass.
- Changed keyframes restyle only the nodes with animations.
- A style pass visits the children of a node only when values that they read changed: inherited and custom properties, font units, containers, the display, or a value that a child takes with `inherit`.
- A focus check can style just the element and its ancestors. It leaves the dirty marks and the last complete styles in place for the next frame. Shadow trees and styles that need box sizes still use layout.
- A new viewport size restyles only the nodes with a value that becomes pixels from viewport units (font size, line height, border widths, spacing) or `if(media())`, and the nodes with rules in `@media` blocks that flip. The other nodes keep their styles, and their units take the new size. The build reads the viewport from the units.
- A collapsed table with no visited node keeps the border styles of the last pass.
- Counters and list items number again only from the nearest list or `counter-reset` element around a change.
- The document keeps a short log of the nodes that changed. The style, visibility, and culling passes visit only these nodes. A change to most of the tree uses the full passes.

**Build**

- Each render subtree records its inputs: styles, dimensions, ancestor data, scroll state, and resource sizes. If the inputs match, `Child::Kept` uses the previous subtree again.
- A new window size builds only the boxes that read the viewport or the width of their containing block. Layout gives the other boxes their new sizes.
- A font load builds only the boxes whose style names a family with a new face.
- Only a new pixel ratio or text direction builds the whole page.
- When a field changes its value and its revision together, the field builds in place with its new reads. A value-only change patches the field directly.
- A kept box whose style changed only in colors (`create::recolors`) takes them in place, when its colors are fields of its own box (`create::fits`, `create::recolor`): background, one border color, text color, and the runs and hooks of a plain paragraph. Table cells, sticky boxes, and buttons that do not look like controls can take them too. It stays `Child::Kept`, and `Window::recolor` gives the renderer box a new style. Layout keeps its caches. Shadows, outlines, pseudo-elements, inline boxes, cells that a row background fills, scroll containers, and text of mixed fonts build in place, and the boxes around them stay kept. A change of more than 256 boxes builds in place at most 256 such boxes; the rest build with the boxes around them. A debug build builds the box too and checks it against the new colors.
- A layer that only fades (`DomBox::fade`) takes a new opacity under 1 the same way: the cell of its opacity changes, and its box paints again. An opacity that goes to 1 or comes from 1 builds the box again.
- A block, or a flex or grid item, whose style changed only in values of its own layout (fonts, sizes, padding) builds in place and keeps its old revision, so the boxes around it stay kept and layout places them again. Prepaint gives a kept scroll container around it its new range, offset and sticky places, as `changed` marks the path to the box. A far box that a spacer stands for is not in the tree, so it builds again with the boxes around it.

**Layout**

- Each box keeps its last layout and its sizes for other inputs. A box whose content can't wrap has one min-content and max-content size, so one cache entry answers both.
- A subgrid gives its contributions to each axis of its parent once in a layout. The other sizing passes of the parent use them again.

**Prepaint and paint**

- Paint skips a box whose reach is outside the window. A filter, a composited transform, or a 3D context makes the reach unknown, so such a box always paints.
- A box is calm when it and all boxes in it stay where they were, or all move together with a scroll offset.
- A calm box that stays skips its prepaint and copies its hit regions from the last prepaint.
- Paint keeps a chunk for each box: its instances, layers, cursors, listeners, and paint marks. A calm box copies its chunk when the window state around it (clip, offset, opacity, and scale) is the same. A chunk that pauses and resumes an outer scroll cannot be copied alone because the new clip or scroll range ends outside that chunk.
- A calm box that a scroll moved by whole device pixels shifts: prepaint and paint copy its regions and its chunk to the new place.
- A box that an offset moved, like a translation, under a mask that stayed shifts too, when it draws all of itself or nothing in the mask before and after the move.
- Hooks that read state outside the tree keep no chunk: canvases, video, text with a selection, and native controls.
- An image that loads or decodes later changes paint without a new box, so the frame paints all boxes again when the image maps changed. The maps are `Revised`: each mutable access takes a new revision, and the frame hashes the maps only when a revision changed.
- The content of a scroll container paints in an interest area around its viewport, so a small scroll needs no new paint of the content.
- When paint cannot copy a box that prepaint shifted, the frame starts again without shifts.
- Hit tests skip a subtree when the bounds of its boxes in the mirror do not hold the point. The mirror logs the nodes whose box or transform mark changed, so after a scroll or a layout only those nodes and the nodes above them take their bounds again. A change of the tree, of the flat children or of the pseudo-element nodes, or a log that dropped changes, builds all bounds again.

**Scroll anchors**

A scroll container keeps a scroll anchor, as in Chrome: the first box in tree order that the viewport shows. When the content lays out again, prepaint moves the offset by the move of the anchor. Each scroll drops the anchor.

**Spacers**

Eligible blocks, grid items, and runs of table rows far outside the viewport become spacers. A spacer is a `StandIn` leaf with the sizes that layout kept for its blocks (`Style::spaced`, `Tree::contents()`), so the boxes around it get the same sizes.

- A spacer becomes boxes again when it comes near the visible area, or when layout asks a question that its kept sizes cannot answer.
- A box that the frame built or changed becomes a spacer only from the next frame.
- A box that was a spacer when it was hidden becomes a spacer again in the frame that shows it, when nothing in it changed.
- Boxes that paint outside themselves keep the boxes around them: transformed, absolute, floated, fixed, sticky, and anchored boxes. So do replaced elements, size containers, and the focus.
- A box whose content reaches out of it, as the last prepaint of a scroll container found, stays boxes, so scroll ranges keep that overflow. The boxes in it can still become spacers.
- The code has more rules for when a box can be a spacer. Read `Style::spaced` and its users before you change them.

**Text and layers**

- The renderer caches text layout, glyphs, images, and intermediate surfaces. Like Chrome, it shapes text by words, so a long list shapes each word one time.
- Shaped lines stay when a web font loads or goes, because the fonts of other families keep their ids. The windows share their fonts, so each face belongs to its page and leaves when the page goes. Pages that load the same file share one font. A font file goes once no face uses it and the page that loaded it is gone. Its face ids stay taken, and text laid out with them draws no glyphs until it lays out again. On Windows, each font file has its own DirectWrite loader, because a loader keeps the data of its files until it goes. Over its budget, the atlas frees the least recently used glyphs that the last frame did not read, and the images that no frame drew for a second, also while frames run without a pause.
- It paints boxes in CSS order and uses separate layers for effects. A layer that draws the same in two frames keeps its texture.
- A layer that only fades its content (opacity, no other effect) keeps the mask around it, so paint culls in it and its boxes copy the chunks that they painted without the layer.
- Eligible opacity and transform animations use composited layers. On macOS, Core Animation can run these animations without new page frames.

### Anchor positioning

After prepaint, [anchor.rs](../crates/runtime/src/render/frame/anchor.rs) finds the anchors of each box in the layout mirror. It resolves the insets, sizes, and position area to pixels. The cascade puts these values over the style of the box, so a box with new values takes one more pass in the same frame. Pages without such boxes do none of this.

### View transitions

[transition.rs](../crates/runtime/src/render/transition.rs) and [view-transition.js](../crates/runtime/js/dom/view-transition.js) run same-document view transitions. The pseudo-elements are nodes under the root that the DOM tree does not link, so page APIs do not find them. The page and each named element paint into layers that are read back, and the image pseudo-elements show them as images. Pages without a transition skip all of this.

### Platform backends

| Platform | Windows | GPU | Text |
|---|---|---|---|
| macOS | AppKit | Metal and Core Animation | CoreText |
| Windows | Win32 | Direct3D 11 and DirectComposition | DirectWrite |
| Linux | X11 or Wayland | wgpu with Vulkan or OpenGL | cosmic-text |

The backend implementations are in [renderer/src/platform](../crates/renderer/src/platform). On all three platforms, page frames continue while main JavaScript runs.

- **Partial redraw**: Metal and Direct3D keep the last four scene changes per window and repair only the pixels that changed in a buffer. For a safe scroll, Direct3D passes the destination rectangle and offset to `Present1` with the dirty regions. The scroll ends the buffer repair history. On Linux, a frame draws only the regions that changed, over a copy of the last frame.
- **Pacing**: a display link stays on for 30 ticks after the last frame, because a start takes several milliseconds. Draws that wait too long for a drawable skip one tick to drain the queue of frames.
- **Scroll input**: a trackpad scroll is a gesture, and its delta spreads over the time between two events. Wayland compositors send no momentum, so the window makes it.
- **Input queue**: on macOS and Linux, pointer moves and wheel steps merge in a slot until the page takes them. The wheel steps of one scroll go to the node where the scroll began.

### Native content

System web views are WKWebView on macOS, WebView2 on Windows, and WebKitGTK on Linux. A `WebContentsView`, and an `<iframe>` on Windows and Linux, sits above the GPU page. CSS effects of the custom renderer cannot clip or blend them.

On macOS, the views of `<iframe>` and `<webview>` elements sit in one NSView below the page. The paint of such an element makes a hole: a box that clears the pixels under it, in its layer and in each layer around that one. So the paint order of the page decides what covers the view. While a frame has holes, the Metal layer is not opaque. After the frame, [iframes.rs](../crates/runtime/src/render/frame/iframes.rs) moves the views that changed to their holes. A view that has a box and no hole, like one with `opacity: 0`, stays in the window with an alpha of 0, so WebKit goes on painting. The page view answers native hit tests: over a hole it asks the page for the topmost element, and passes the event on when that is the frame. The answer has a limit of 8 ms.

A `<webview>` is a class with a closed shadow root around an `<iframe>` ([webview.js](../crates/runtime/js/dom/webview.js)). Main owns its web view, as for a `WebContentsView`, and the page tells the frame which one to show. On macOS, an NSView scales the page's logical viewport to its display frame. When a WebContentsView has edge anchors, AppKit resolves them against the current content size on each resize and whenever new bounds arrive. On macOS 13 and later, an app can pass the rectangles of overlapping controls to a `WebContentsView`. The native layer mask and pointer hit testing share the same path.

On macOS, WKWebView installs the guest preload in a private `WKContentWorld` and the page script in the page world. Only the main frame of the private world has the view's IPC message handler. WebKit runs both scripts, not the engine of the app. Both see the same document. `contextBridge` sends DOM events with secret names between them ([guest-bridge.js](../crates/runtime/js/electron/guest-bridge.js)). The view's [recorder](../crates/webview/src/platform/recording.h) requests one WebKit snapshot at a time. A background queue fits the snapshot and overlay to the fixed output size. AVFoundation encodes the resulting pixel buffers.

On Linux the web view is in its own library, `libOmaWebview.so`, which the runtime loads for the first web view. GTK may be used from one thread only, so the library has one GTK thread (`omapp-gtk`) that runs the GLib main loop and every call of the runtime; the runtime calls from its main thread and from the render threads, and reads the events of a view on its own thread. WebKitGTK can only embed in X11 windows, so an app that names a web view uses X11 or XWayland when it is available.

On macOS, inputs with `appearance: system` use AppKit controls, and Liquid Glass uses `NSGlassEffectView`. The render thread sends bounds and state to main.

When accessibility is active, the render thread sends the latest page snapshot to main. AppKit uses native elements. AccessKit connects each Windows window to UI Automation before it first shows, and each Linux window to AT-SPI over D-Bus. These adapters request snapshots on demand. A Rust main follows VoiceOver on macOS. Focus changes send a snapshot at once; other changes wait until 100 ms after the last one, so animations don't rebuild the tree each frame. A user scroll moves the mirror before the snapshot reads it. On Windows, changes wait while no UI Automation client listens, because UI Automation never tells that its clients left. Selection changes and ARIA defaults on custom elements also update the snapshot. AccessKit text runs use character indices. The page editor and AppKit use UTF-16 offsets. Focus, press, selection and edit actions return through the page queue, where the page checks the node revision before dispatch.

## Canvas, WebGPU, and media

- [Canvas 2D](../crates/runtime/src/render/raster/canvas/mod.rs) uses tiny-skia pixel buffers and the platform text system. The page renderer uploads these images. SVG uses usvg and the rasterizer of the runtime.
- `OffscreenCanvas` and `ImageBitmap` store pixels in detached canvas nodes. A transferred canvas sends its latest frame to the page through a single slot.
- Canvas, video, WebGPU and animated image frames are streams: the atlas writes each frame into the tile of an old frame of the same source, and uploads only the area that changed since that frame. A canvas image drops its pixels half a second after the window took it, and gets them again from the canvas when its tile goes.
- A canvas with `content="drawable"` paints each child with the `drawable` attribute into a layer of its own. The renderer reads back the layers that changed, and the page gets a `paint` event.
- [WebGPU](../crates/runtime/src/render/media/gpu.rs) uses `omapp-webgpu`, an optional shared library on macOS and Windows. Linux links it into the runtime. Canvas frames reach the page renderer through CPU readback. The GPU threads set a flag in an `ArrayBuffer` of the page when a map, `onSubmittedWorkDone()` or a lost device is ready, so a tick calls `gpu.poll` only then.
- [Media](../crates/runtime/src/render/media/player/mod.rs) has the player, the WAV decoder, and the audio output through cpal. Web Audio and `<audio>` with WAV files need nothing else.
- [Audio input](../crates/runtime/src/render/media/player/capture.rs) also uses cpal. Each open device has a thread that owns its stream. A recorder or a Web Audio node taps the device at its own sample rate, and the audio callback changes the rate and queues the samples of each tap. The page reads a tap when it needs the samples, so an open device does not wake the page, and a device without a tap drops its samples.
- An `AudioContext` starts a JavaScript worker when it loads its first audio worklet. The page sends input samples in batches. The worker runs the processors in blocks of 128 frames and sends output samples back to the live audio graph. Each processor has its own message port. Closing the context stops the worker.
- The `media` feature decodes with FFmpeg, in hardware where it can. [ffmpeg.c](../crates/runtime/native/ffmpeg.c) loads the shared library `libFFmpeg` when the first media opens. Only apps with the feature ship it. [ffmpeg.inc](../crates/runtime/native/ffmpeg.inc) lists the functions that the runtime calls and `libFFmpeg` exports.

## Terminal

A `<terminal>` element shows a terminal session: a terminal and the program that runs in it. [terminal.rs](../crates/runtime/src/render/media/terminal.rs) loads the optional `libGhostty` library of [crates/terminal](../crates/terminal). The library links [libghostty-vt](https://github.com/ghostty-org/ghostty), which reads the escape sequences and keeps the screen, the scrollback, and the selection.

- **Sessions**: a preload script creates a session with `terminal.Session`, and the page sets it on an element. The [bridge](../crates/runtime/js/electron/bridge.js) sends a session between them as its ID. The native side rejects a new session from page code.
- **Program**: the library starts the program in a PTY, or in a pseudoconsole (ConPTY) on Windows. A thread reads the output into the terminal, so a program with much output does not stop the page.
- **Drawing**: the element draws through a [paint hook](../crates/runtime/src/render/paint/terminal.rs), like `<canvas>`, so new output needs no style or layout work. The hook reads only the rows that changed. A cell is `1ch` wide and `1lh` tall, so the CSS box sets the columns and rows.
- **Input**: keys, pasted text, the pointer, and the wheel go to libghostty-vt, which encodes them for the program.
- **Events**: in a session that never had a program, a call returns with the events that it caused, and the script gives them to the listeners before the call ends. The other context, and all events that a program or a frame causes, wait for the next task.
- **Reads**: `readRows()` holds the lock of the terminal only for its rows, and returns them as one JSON string. libghostty-vt reads only the active screen, so the normal screen behind the alternate one comes from a snapshot of the terminal, which stays until the terminal changes. `serialize()` uses the same copy. Snapshots need a libghostty-vt from the current `scripts/build-ghostty.sh`.
- **Marks**: the ranges of `decorate()` are tracked positions of libghostty-vt. Each frame finds the ones in the viewport, and draws all rows again only when they moved.
- **Images**: libghostty-vt knows only Kitty graphics. [images.rs](../crates/terminal/src/images.rs) takes Sixel and iTerm2 images out of the output before the library reads it, and [terminal.rs](../crates/terminal/src/terminal.rs) gives their pixels to the library as Kitty graphics, through its hook for PNG files. So one storage and one paint path has all images, with one memory limit. A Sixel image decodes while its data arrives. An inline image with more than 512 by 512 pixels gets its place at once, and a thread decodes it without the lock of the terminal and then adds the pixels. When Kitty graphics name a file, the terminal reads no more output until the app answers: the thread of the PTY waits, and output of the app waits in a queue of 16 MB.
- **Extras**: the terminal supports the [program status protocol](https://www.superlogical.com/rex/docs/build/program-status) (OSC 7501).

## Memory and idle work

The runtime uses data again across frames and releases temporary resources when activity stops.

- All engines share the text of the runtime scripts. The first thread to use a script decompresses it once.
- The runtime releases detached DOM nodes without a JavaScript wrapper during event loop cleanup. Nodes that the runtime makes for the page, like the text of `textContent =`, get a wrapper only when a script reads them, so the old text goes at the next cleanup.
- Each wrapper gives its node ID to its `WeakRef` with `watchRef` (`__ljsWatchRef` of LightJS). After a collection the engine reports the IDs of the dead wrappers, and the next event loop cleanup sends them to Rust in one `dom.release` call. So the cost follows the wrappers that died, not the size of the page. The list belongs to the realm and goes with it.
- A removed node keeps its slot while its wrapper lives, but its style, match and layout data go at the next restyle. Each wrapper reports the 1 KB that its node can hold to the engine and gives it back when it dies. Removed nodes that wrappers hold count as garbage of the same size, so a GC comes before they fill the arena. After each 128 MB of native memory that a thread reports, like removed nodes and GPU memory, the engine collects at once. When the free end is more than half of the arena, the release cuts it at once.
- Each engine schedules heap cleanup after quiet periods, with one timer per thread. After a burst or the launch it checks after five quiet seconds, otherwise after 30. A cleanup also releases the idle work areas of the compilers. Between full cleanups it compares the size of the heap with the size just after the last cleanup. The growth threshold is one quarter of the last live heap size, bounded between 2 and 16 MiB. The first cleanup and cleanups due after five minutes skip this threshold. Set `OMAPP_TRACE_GC=1` to log the heap counters at each decision.
- macOS startup sets `MallocSpaceEfficient=1`. A global allocator caches small blocks per thread and returns them during idle cleanup. Linux uses mimalloc.
- After about one second without frames, a window releases spare GPU resources. Its last frame stays visible.
- An SVG far outside the window drops its raster. A large raster for a box outside the window is made on the image thread.
- A CSS image or an animation frame that decodes or downloads on an image thread wakes its window through `Window::refresher()` when it is done, so the window has no frames while it waits.
- `<img>` elements with one URL share one decoded image. A still JPEG, PNG or WebP that no box drew yet reads only its size, and the first paint that draws it decodes it. An image decodes at the size of its box when that is much smaller, and its pixels in memory go once the atlas holds them: a draw after the tile went, a larger box, or the first canvas draw or `createImageBitmap()` of the image decodes the file again. That canvas decode takes a decode of the box at the natural size, or waits for it when an image thread runs it, and the box takes the image of the canvas decode. A box that decodes again keeps the canvas pixels of its file. An image out of the document decodes on the image thread at load into the premultiplied pixels of a canvas, and the page keeps only those. `Media::sources` keeps the canvas pixels of drawn images by least recent use within 64 MB, but never drops a source drawn since the last paint before twice that. The tile of an image goes when each box of its file is more than two window sizes away, and the file decodes again when a box comes within one window size. Atlas tiles up to 512 pixels a side share 1024 × 1024 pages, and a larger tile gets a page of its own size, so a page goes with its last tile and a small tile can't keep a big page.
- A CSS background gradient has no raster. Its stops become a ramp of texels in the atlas, and the shader mixes them.
- A box takes about 1 KB in the box tree.

The allocator belongs to `omapp-runtime`, so a Rust app cannot define another global allocator. Memory policy is in [malloc.rs](../crates/runtime/src/native/malloc.rs), [engine/mod.rs](../crates/runtime/src/engine/mod.rs), and the platform renderer.

## Development and distribution

### `omapp run` and `omapp dev`

The npm package also installs the command as `oma`. Both commands send the bundle to the app as a JSON line on a dedicated pipe. The app runs in its own process group, or a job object on Windows. Processes that the app starts end with it.

`oma run` compiles from source once with the production settings of `oma build`, including `.env.production` and a release build for a Rust main. It skips packaging, file watching, hot reload and devtools. The runtime closes the bundle pipe after reading the first line. Since the app runs from source, `app.isPackaged` stays false. With `ELECTRON_RUN_AS_NODE=1`, the bundler keeps the original file paths and function names and skips minification.

`oma dev` watches files, applies updates and starts the MCP server automatically. The CLI keeps watching after the app exits. Press Ctrl+C to stop it. Add `--perf-hub` for the performance display.

- A change to main code or shared chunks starts the app again. A change to Rust source also builds the executable again.
- A change of page code sends one more line with only the changed parts. Only windows that show such a page update.
- When only style sheets changed, the page swaps their text and keeps its DOM and JavaScript state. Other changes load the page again.
- When the app cannot apply a line, it exits with code 75, and the CLI starts it again with the whole bundle.

### `omapp build`

`omapp build` writes the app to `dist/`: `<productName>.app` on macOS, and a folder with the executable on Windows and Linux. It reads these keys of `package.json`:

- `name`, or `executableName` when it is set, gives the executable name. Characters other than `a-z`, `A-Z`, `0-9` and `_` become `-`, so `@acme/my-app` gives `acme-my-app`.
- `productName` is the name of the app bundle and of `app.getName()`. It defaults to `name` when that is a valid file name, else to the executable name.
- `version` is a semantic version, like `1.2.3` or `1.0.0-beta.1+42`. `app.getVersion()` returns all of it.
- `identifier` is the bundle identifier. It defaults to `com.omapp.<executable name>`.
- `files` lists app files that ship beside the bundle, with the meaning that npm gives it: globs, folders with all their contents, and `!` to exclude. The last item that matches a path wins. `node_modules`, `.git` and the output folder never ship.
- `extraResources` lists literal files or directories inside the project to copy under `process.resourcesPath`. Paths retain their directory structure, including nested `node_modules` for helper processes. Symbolic links are rejected and `.git` is excluded. An item can also be `{ from, to, filter }`, as for electron-builder: `to` is the place under `process.resourcesPath`, `filter` has globs for the files of a folder, with `!` to exclude, and `${arch}` and `${platform}` give the build target, like `arm64` and `darwin`. The `from` of such an item can be a link, like a package folder of pnpm.
- `extraFiles` takes the same items. Their `to` starts at `Contents` of a macOS app, like `MacOS/helper`, and at the app folder elsewhere. `mac`, `win` and `linux` can have both lists for one platform.
- `mac` sets the macOS app, with the names of electron-builder: `icon` is an `.icns` file, or a `.png` file that a build on a Mac makes into an `.icns` file with `sips` and `iconutil`, in the sizes up to the size of the PNG, `minimumSystemVersion` is `LSMinimumSystemVersion` (default `13.0`), and `extendInfo` adds keys to `Info.plist`, like `LSUIElement` or `NSCameraUsageDescription`. `identity` is the signing identity, `hardenedRuntime` (default `true`) and `entitlements`, a `.plist` file, apply to a real identity.
- `linux` sets the Linux app: `icon` is a `.png` or `.svg` file, copied as `<executable name>.png`, and `category` is the `Categories` of the desktop entry (default `Utility`). The build writes `<executable name>.desktop` with `Exec` and `Icon` as names, not paths, so an installer sets them. Its `MimeType` has `x-scheme-handler/<scheme>` for each scheme of `protocols` and each `mimeType` of `fileAssociations`.
- `win` sets the Windows app: `icon` is an `.ico` file. The build writes it and the version info (product name, version, and `copyright` of `package.json`) into the resources of the executable, so sign the executable after the build.
- `protocols`, like `{"name": "My App", "schemes": ["myapp"]}`, are the URL schemes of the app. `fileAssociations`, like `{"ext": ["md"], "name": "Markdown", "role": "Editor"}`, are its file types. Each takes one object or an array.

An explicit target builds into its own folder, like `dist/linux-x64`. Building into `dist` keeps these folders when they contain the `.omapp-build` marker. A name conflict stops the build before it replaces the output.

If the CLI cannot install the new build, it restores the previous build. If it cannot restore a build or a target folder, it keeps the backup and reports its path.

`omapp build --target <platform>-<arch>`, like `linux-x64`, builds for another platform. Without `OMAPP_RUNTIME`, the build fetches the npm package of the target, like `@omapp/linux-x64`, at the version of the CLI, from the registry of `OMAPP_NPM_REGISTRY` or `npm_config_registry`, else npmjs.org. It checks the sha512 integrity of the package from the registry, and keeps the package in `omapp/runtimes` of the system cache folder, so the next build needs no network.

On a Mac, the build signs a macOS app with `codesign`: first each Mach-O file in `Contents/Frameworks`, `Contents/Resources` and `Contents/MacOS`, like the libraries and the `.node` and `.dylib` files of native addons, then the app. The identity is `mac.identity`, else the `CSC_NAME` variable, else `-`, an ad-hoc signature, which Apple silicon needs to run the app. A real identity also gets a secure timestamp and the hardened runtime, with the entitlement that the JIT of LightJS needs (`allow-jit` on arm64, `allow-unsigned-executable-memory` on x64) and no library validation, unless `mac.entitlements` names another file. When `mac.extendInfo` has `NSMicrophoneUsageDescription`, they also have the audio input entitlement, which the hardened runtime needs for the microphone. If an ad-hoc signature fails, the build warns and keeps the signatures of the linker. On other systems, the build can't sign the app and warns. `Contents/Frameworks` of a signed app holds only code, so the library licenses are in `Contents/Resources`.

- `--dmg` also writes `<productName>.dmg` with `hdiutil`, with the app and a link to `/Applications`. A real identity signs it too.
- `--notarize <profile>` sends the signed app to Apple with `xcrun notarytool submit --keychain-profile <profile> --wait`, and staples the ticket to the app with `xcrun stapler staple`. The profile comes from `xcrun notarytool store-credentials`. It needs a real identity.

`CFBundleShortVersionString` and `CFBundleVersion` are the `version` without its prerelease or build suffix. The build writes no archive of the app. Only a build on Windows for macOS or Linux also writes `<productName>.zip`, because a Windows folder can't keep the executable mode.

### Tools

- `omapp dev` keeps module source maps in a private temporary file. The bundle names byte ranges that devtools reads on demand. The CLI appends new maps on reload so existing scripts keep their offsets. Each module maps its own factory, including the line the loader adds before the code. Webview guest scripts, classic scripts and files loaded by `importScripts()` carry their maps directly. Inline scripts map to their line and column in the HTML file.
- `omapp build --sourcemap` writes a source map for each script beside the app package.
- `omapp init [directory]` creates an app in a new or empty directory. It defaults to the current directory. Use ↑ and ↓ to select a framework and Enter to confirm, or skip the prompt with `--template vanilla`, `react`, `preact`, `vue`, `svelte` or `solid`. The CLI embeds these examples without `node_modules`, `dist` or lock files. Preact uses `@preact/signals` and the Preact JSX runtime. Vue and Svelte use component loaders. The Solid 2 loader compiles JSX and TSX with `@solidjs/compiler`. Native addons used only by loaders run on the build host and stay out of the app. With the [Rust SDK](RUST_APPS.md), `--template rust` is also available.
- `omapp doctor` checks the runtime, the library of each optional feature, the macOS version and, on Linux, the system libraries, one line each. It loads each library, so a missing dependency or a too old OS shows as the error of the loader.
- `omapp build --analyze` prints the bytes of each module, script, page and asset of the bundle, largest first. The source maps give the bytes of each module in a script.
- `OMAPP_TRACE_BUILD=1 omapp build` prints the time of each bundler phase: resolve, parse and transform, CSS and HTML, link, minify and emit, and write. Work on other threads adds to its phase, so the phases can add up to more than the build time.
- The MCP tool `paint` reports startup time and the first and largest contentful paints of the current page. The CLI timestamps each app launch before it starts the process. The renderer records paint times after GPU submission. Only MCP tracks the largest visible text block or image, until the first click, key press or scroll.
- `OMAPP_TRACE_FCP=1` prints the time of the first frame with text or images. [perf-check.mjs](../scripts/perf-check.mjs) checks median startup time, idle memory and idle CPU of a built app against the goals in `AGENTS.md`. On macOS it sets the same allocator option as the app bundle. It reports CPU use 3–8 seconds after first paint as `post_launch_cpu_percent` and 12–17 seconds after paint as `idle_cpu_percent`. macOS 15 can poll the main queue for about 10 seconds during launch, even in an empty AppKit window.
- `OMAPP_FORCE_DEVICE_SCALE_FACTOR=<scale>`, like Chrome's `--force-device-scale-factor`, replaces the scale of the screens on macOS, for windows and `screen`. The render tests set 2: their numbers come from a 2x display, and layout units and snapped lengths change with the scale.
- [benchmarks/app](../benchmarks/app) is the bench app: a test for each part of the renderer, with the groups on the left, the numbers of each test in the middle, and the stage where a test renders on the right. Its main, preload and page code also run in Electron. [run.mjs](../benchmarks/run.mjs) builds it for both, runs them, and prints script and frame times, the latency of actions, long frames, CPU, GPU, memory and the first paint side by side.
- `ELECTRON_RUN_AS_NODE=1` selects the [headless script runner](../crates/runtime/src/node/script.rs): JavaScript with the supported Node APIs and no windows. `child_process.fork()` and `utilityProcess.fork()` start such a child with the message channel of Node.js. `ELECTRON_RUN_AS_NODE=1 omapp run script.js` runs the bundled script in this mode, as `electron script.js` does.
- `oma dev` prints a local MCP URL with a random token. Clients send JSON-RPC requests to that URL. The server listens on a free loopback port by default. Use `--devtools-mcp-port` for a fixed port. The URL stays the same across watch restarts. See the [devtools skill](../skills/omapp-devtools/SKILL.md) for profiling, debugging and inspection.
- With MCP on, or with `OMAPP_DEBUG_JS=1`, scripts have debug code: LightJS can stop at each statement. This code uses the JIT too, but not while the debugger can stop: with a breakpoint, a pause on exceptions, a `debugger` statement in a script, or a step. [inspector.rs](../crates/runtime/src/engine/inspector.rs) answers the part of the Web Inspector protocol that the devtools library sends.
- `OMAPP_TRACE_THROWS=1` prints each JavaScript exception with the functions, scripts, lines and columns of its place, also when a script catches it.
- `oma dev --perf-hub` shows FPS, frame times and resource use in each window.
- `oma dev --headless` and `oma run --headless` keep all windows hidden, to test an app without windows on the screen. The pages still lay out and get frames, and `capturePage()` and the MCP `screenshot` tool draw them. Pages are focused and `visible`, and main code sees a window as shown and focused after it shows the window. Calls that show, focus, minimize, restore or make a window fullscreen change no native window, and on macOS the app has no Dock icon. Dialogs, menus and notifications still show. Linux still needs a display server, like Xvfb.

The runtime loads the devtools library for MCP and the optional display. Production packages omit the library.

### Running tests

Run `node scripts/test.mjs` for the workspace tests. The macOS render and desktop tests and the Windows browser tests use hidden windows by default. Use `--headless` to skip the extra window suites. [The runner](../scripts/test.mjs) builds the test binaries once, runs independent suites in parallel and runs window suites separately. Cargo runs the documentation tests.

Use `node scripts/test.mjs --interactive` to include tests that show windows, take keyboard focus, use the Dock or change the system clipboard. CI includes these tests. Give such tests the prefix `interactive_`. A page can take input in a hidden window without taking keyboard focus from another app.

`bash scripts/check.sh` also runs formatting and Clippy. On Linux it runs the window and web view tests under Xvfb when available. Use `bash scripts/check.sh --interactive` to allow the current X11 display or include the Windows system web view test.

Most runtime integration tests share [one binary](../crates/runtime/tests/runtime.rs). Filter by module or test name, for example `cargo test -p omapp-runtime --test runtime page::dom::`. To run one group of render tests, use `cargo test -p omapp-runtime --test render -- --ignored layout::`.

### Compatibility checks

These tools compare omapp with the real Electron, Node.js and Chrome and find the next gaps. Each one has a checked-in list of known gaps. It fails on a new gap and on a listed gap that is fixed, so update the list in the same commit as the fix.

- [api-diff.mjs](../scripts/api-diff.mjs) diffs the types of `electron.d.ts` with [index.d.ts](../packages/omapp/types/index.d.ts), and runs [api-walk.cjs](../scripts/api-walk.cjs), a walk of the exports with `getOwnPropertyNames`, in Electron, Node.js and omapp. It also runs the [event-order](../scripts/event-order) app in Electron and omapp, and compares the order of its app, window and IPC events. It uses the `electron` package of [benchmarks/package.json](../benchmarks/package.json), the one pinned Electron version, or the folder of another installed `electron` package. Known gaps: [api-diff.expected](../scripts/api-diff.expected).
- [node-tests.mjs](../scripts/node-tests.mjs) runs the tests of Node.js `test/parallel` for some modules with `ELECTRON_RUN_AS_NODE=1 omapp run`. It takes a checkout of Node.js at the tag of the installed `node`. It skips tests that need Node.js internals or flags, test deprecated APIs, start `process.execPath` with their own file, or use the async `fs` API. Known failures and hand skips: [node-tests.expected](../scripts/node-tests.expected).
- The [WPT runner](../crates/runtime/tests/page/wpt/main.rs) runs `testharness.js` tests of some WPT folders on a page with no window. The `<script>` tags of a parsed page do not run there, so it evaluates them in order and reads the results with a completion callback. The page is `app:///<path in WPT>`, so the test resources load as app files. Use a full checkout of the Nightly WPT commit in `WPT_DIR` since some tests load helpers from other folders. The runner disables the HTML report and waits for the normal or long harness timeout. Known failures: [expected.txt](../crates/runtime/tests/page/wpt/expected.txt), with the passed and total subtests of each file.
- [chrome-diff.mjs](../scripts/chrome-diff.mjs) loads each HTML file of a folder in headless Chrome and in a hidden omapp window, and compares the rect of each element and the screenshots. Both use a 400 × 268 content area and overlay scrollbars. The script samples running animations on the document timeline at 33.3 ms in both engines. It leaves paused and scroll-driven animations alone. Native Liquid Glass pages still get a rect comparison when macOS cannot capture them. The corpora are the [layout pages](../crates/runtime/tests/page/chrome), with Tailwind UI pages whose Tailwind 4.3.5 CSS [tailwind-pages.mjs](../scripts/tailwind-pages.mjs) writes inline, and the pages of the render tests, which `OMAPP_RENDER_PAGES=<dir>` writes. Nightly uses the debug runtime to export the pages because some tests need its hooks. It compares the pages with the release runtime. Pages with known rect differences: [chrome-diff.expected](../scripts/chrome-diff.expected). Its Chrome code is in [chrome.mjs](../scripts/chrome.mjs), which the devtools `compare` tool also runs with node, to compare a page of a running app with Chrome. The render test `devtools_compare_reads_chrome_over_its_protocol_and_explains_failures` checks the tool with a fake Chrome. The nightly workflow runs the test with the real Chrome; it sets `OMAPP_TEST_CHROME`.
- [tailwind-diff.mjs](../scripts/tailwind-diff.mjs) compares the Tailwind output of omapp with the real Tailwind for a list of classes and a CSS file. Known differences for the classes and fixtures of the `tw_animate_and_shadcn_files_work` test: [tailwind-diff.expected](../scripts/tailwind-diff.expected).

The [nightly workflow](../.github/workflows/nightly.yml) runs these tools with pinned versions of Electron, Node.js, WPT, Chrome and Tailwind, and keeps the numbers of [perf-check.mjs](../scripts/perf-check.mjs) as artifacts.

### Node compatibility

The runtime implements Node compatibility through [JavaScript modules](../crates/runtime/js/node) and [Rust services](../crates/runtime/src/node). The `http` client is JavaScript on `net` and `tls` sockets, and `fetch()` uses hyper. Node-API addons and `node:ffi` call native code in the same process. There is no Node.js or libuv runtime.

### npm packages

On Unix, the npm launcher forwards `SIGTERM` and `SIGHUP` to the native CLI. The terminal sends Ctrl+C to both processes. The launcher waits for the CLI and exits with its status or signal.

The `omapp` npm package contains the launcher, also named `oma`, and types. An optional package for the host platform supplies the native CLI, runtime, and libraries. The `create-omapp` package runs `omapp init` for `npm create omapp`. For example, `npm create omapp my-app -- --template vue` creates a Vue app without a prompt. [build-npm.sh](../scripts/build-npm.sh) prepares these packages, and the [release workflow](../.github/workflows/release.yml) publishes them.
