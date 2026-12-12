---
name: check-state-machine
description: Find implicit state machines in the omapp codebase, or in one directory or module, and make explicit the ones that give concrete improvements. Use it when asked to audit state machines, lifecycle or mode bugs, or state that is spread over flags.
---

# Check state machines

Audit the codebase, or the directory or module that the user names, and find the implicit state machines that would drive concrete improvements if made explicit. There are probably many.

Fewer words, big visuals.

## Find

An implicit state machine is state that the code keeps in parts and checks in many places:

- Booleans and `Option`s of one struct where only some combinations are valid.
- A lifecycle in the order of calls, or in a counter, a generation or an `Instant`.
- The same `if` chain on the same fields in more than one function.
- State on two sides that must agree: main and render thread, Rust and JavaScript, the runtime and a plugin library.

The model in this codebase is `SnapPhase` in `crates/renderer/src/app/window/scroll.rs` (`Free`, `Grabbed`, `Settling`). Other explicit ones are the animation `Phase` in `style/animation/timing.rs`, the IndexedDB open request `Phase` in `web/storage/indexeddb.rs`, `WheelPhase` in `renderer/src/input.rs` and the parser `Mode` in `dom/html/mod.rs`. Most other state is flags.

Start here:

| Place | Fields |
|---|---|
| Frame loop, `Window` in `crates/renderer/src/app/window/mod.rs` | `dirty`, `drawing`, `reading`, `again`, `settling`, `rebar`, `restart`, `rebuild`, `repaint`, `wanted`, `patch`, `closed`, with the counters `rebars` and `restarts` |
| Scroll, `ScrollState` in `app/window/scroll.rs` | `driven`, `loose`, `scrolled`, `ending`, `waking`, `held`, with `animation`, `spring` and `glide`, beside `phase` |
| Box reuse, `Slot` and `SubtreeReuse` in `app/window/tree/mod.rs` | 12 booleans for kept, calm, shifted, spacer and woken boxes |
| Wayland pacing, `Pace` in `platform/linux/wayland/window.rs` | `wants`, `queued`, `configured`, `shown`, `presented`, `drew`, `timed`, `outstanding`, `requested`, with `waiting` and `started` |
| Display link and drawable waits | `Pacer`, `Link` and `Pulse` in `platform/macos/vsync.rs`, with `spare` in `platform/macos/window.rs` for the first frame after an idle time, and `Pacing` of the DWM thread in `platform/windows/mod.rs` |
| Media player, `State` in `crates/runtime/src/render/media/player/mod.rs` | `playing`, `ready`, `closed`, `show`, `woken`, `looping`, `seek`, `speed`, `parked`, `generation` |
| Page lifecycle | load, `will-navigate`, `dom-ready`, the navigation history, reload and close in `crates/runtime/src/{desktop,host,render/page}` |
| JavaScript objects with a `readyState` or flags | `js/web/index.js` (`fetch`, `WebSocket`, `EventSource`, `XMLHttpRequest`), `js/node/http.js`, `js/node/net.js`, `js/node/stream.js`, `js/web/streams.js`, `js/web/indexeddb.js`, `js/dom/media.js`, `js/dom/audio.js`, `js/dom/animation.js`, `js/dom/view-transition.js` |
| Sessions and children | terminal sessions (`crates/terminal`, `render/media/terminal.rs`), workers, `child_process`, the context bridge calls in `js/electron/bridge.js` |
| Tools | the `--watch` loop and the exit code 75 restart in `crates/cli/src/commands`, the debugger pause (`paused` in `crates/devtools/src/mcp.rs`, the actions in `mcp/debug.rs`) and the running profile in `mcp/profile.rs` |

## Decide

Make a machine explicit only when it gives a concrete improvement. Choose the design that is better for all three, without breaking anything:

- **UX**, the user of an app: an invalid state can't occur, so no stuck frame, lost `scrollend`, window that stays open, or app that wakes when idle.
- **DX**, the developer of omapp and of apps: one type and one place for the transitions, and an error that names the state.
- **AX**, the agent: states with names that `OMAPP_TRACE_LAYOUT`, the logs and the devtools tools (`windows`, `profile`, `debugger`) can show, so an agent can read and test them.

Keep a machine implicit when the explicit form adds code without one of these gains, makes a hot struct bigger, or adds a branch per box or per frame. `Slot` is about 1 KB for each box, so measure.

## Show

Start with one table of all machines: name, place, states, problem, decision (explicit or keep). Then for each machine one diagram and three lines:

```mermaid
stateDiagram-v2
  [*] --> Free
  Free --> Grabbed: gesture begins
  Grabbed --> Settling: fingers lift
  Settling --> Free: at rest, fire scrollsnapchange
  Settling --> Grabbed: new gesture
```

- **Where**: `file:line` of the fields and of each check.
- **Problem**: the invalid combinations or transitions that the code allows today, and the bug or the cost.
- **Gain**: one phrase each for UX, DX and AX.

Draw the invalid transitions that exist today in red (`classDef bad stroke:#d00`).

## Make explicit

When the user asks only for an audit, stop after the report. Otherwise change the code, one machine for each commit-sized change:

- One `enum` with the data of each state inside it, like `SnapPhase`. In the runtime JavaScript, one field with string or number states, as `readyState` does.
- One function for the transitions. An invalid transition is a `debug_assert!`, as the other debug checks of the project, and costs nothing in release.
- Delete the flags that the enum replaces. Don't keep both.
- State that crosses threads stays one atomic or one message, not an enum behind a new lock.
- Keep the behavior and the public API. Rendering must still match Chrome.
- Add a test for each transition that was a bug.

## Check

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked --no-fail-fast
# macOS: 465 tests need the window server and an unlocked screen
cargo test -p omapp-runtime --test render --test desktop -- --ignored
cargo test --release -p omapp-runtime --test bench -- --ignored <name>    # state on a hot path
```

Code for Windows and Linux doesn't compile on a Mac: read each user, and check with `cargo check --target` where the target is installed. Build the npm bin after a change of the CLI, the runtime or a library: `bash scripts/build-npm.sh 0.0.0`. Update `docs/ARCHITECTURE.md` where it describes the state. Keep the changes of the user in the working tree.
