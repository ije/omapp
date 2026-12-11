---
name: simplify-codebase
description: Audit the omapp codebase for parts that are unnecessary, too complicated, or based on weak assumptions, then delete and simplify them. Use it when asked to simplify the codebase, reduce complexity, or challenge the current design.
---

# Simplify codebase

Audit the codebase. Is anything here unnecessary, too complicated in the current setup, or based on weak assumptions? Challenge them.

1. What can be deleted entirely?
2. What can be simplified now that the unnecessary pieces are gone?

Then make the changes. Prefer deleting over simplifying, simplifying over optimizing, and optimizing over automating. Look again after each deletion: it often makes the next part simple.

`AGENTS.md` allows a redesign of bad architecture, algorithms and APIs without asking. Thousands of customers use the product, so do not cut any corners: each change needs proof.

## Where the complexity is

The cost of this codebase is in its special cases. Start with these:

| Part | Challenge |
|---|---|
| Incremental paths: `Child::Kept`, paint chunks, shifts, calm boxes, spacers and `StandIn`, scroll anchors (`crates/renderer/src/app/window/tree`, `crates/runtime/src/render/{element,layout,paint}`) | Each has a list of exceptions in `docs/ARCHITECTURE.md`. Is each exception still reached? Does one rule now cover two of them? Does a fast path still pay in `--test bench`? |
| Flags that grew one by one: `Window` (15 booleans), `Cx` (14), `Slot` (12), `DomBox` (11), `Build` (10) | Which flags are always equal, never set, or read in one place? |
| Three GPU backends: `platform/macos/metal`, `platform/windows/d3d.rs`, `platform/linux/gpu.rs`, with `shaders.wgsl` and `shaders.hlsl` | Logic that is copied three times and can live in `gpu/` once |
| Build modes: JIT, `--aot`, the compiled module cache in `node_modules/.cache/omapp`, dev module factories and production export slots | Does each mode still have a user and a measured gain? |
| Numbers without a source: 8 ms tick, 30 display link ticks, 3 ms drawable wait, 500 ms and 10 px wheel latch, 64 MB limits, the full GC after each 512 MB of native memory, 150% and half-view margins, pool sizes | A constant needs a measurement, or the value of Chrome or of the OS. Else it is a weak assumption |
| Workarounds: hunks of `scripts/jsc-patches` (see `jsc-patch.md`), code for old wgpu, naga or OS versions, the `MallocSpaceEfficient` restart | Is the cause still there with the versions in `Cargo.lock`? |
| Node and Electron shims in `crates/runtime/js/{node,web}` and `electron.js` | Two implementations of one thing, like a second URL, stream or event code |
| Around the code: about 50 `OMAPP_*` switches, `scripts`, 17 `examples`, `benchmarks`, 22 test targets of `omapp-runtime`, the four runners of compatibility checks with their lists of known gaps, workspace dependencies and crate features | Switches with one mention, examples and fixtures that nothing names, tests that check the same thing twice, counts of `perf.rs` that no one reads |

## Proof

- **Delete**: search all crates, `crates/runtime/js`, `crates/webview/js`, `scripts`, `packages`, `.github` and `docs`. Code behind `cfg(target_os)` has users that this machine does not compile: read them, and check the other targets with `cargo check --target` where the target is installed.
- **Public API**: the `omapp` crate (`src`, `docs/RUST_APPS.md`), `packages/omapp/types`, the CLI flags and the documented `OMAPP_*` variables are what customers use. A part of them goes only when the docs never promised it, and say so in the report.
- **Behavior**: what `docs/COMPATIBILITY*.md` says works must still work, and rendering must still match Chrome. No tricks in tests or examples.
- **Fast paths and caches**: run the bench before and after. A path goes only when the numbers show no loss against the goals in `AGENTS.md` (120 FPS, 0 FPS at idle, a runtime under 15 MB, a launch under 150 ms, under 80 MB). Debug builds compare incremental results with fresh ones, so run the tests in debug too.
- **Tests**: delete a test only with the code that it tests, or when another test checks the same.

## Check

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked --no-fail-fast
# macOS: 465 tests need the window server and an unlocked screen
cargo test -p omapp-runtime --test render --test desktop -- --ignored
cargo test --release -p omapp-runtime --test bench -- --ignored <name>
node scripts/perf-check.mjs <app executable>    # after `omapp build examples/react`: launch, idle memory, idle CPU
node benchmarks/run.mjs <filter> --only omapp   # the bench app: frame times, action latency, long frames
```

Build the npm bin after a change of the CLI, the runtime or a library: `bash scripts/build-npm.sh 0.0.0`, and compare the size of `packages/omapp-*/bin` with the size before. Update `docs/ARCHITECTURE.md` and the compatibility docs where they describe what you changed. Keep the changes of the user in the working tree.

## Report

1. **Deleted**, then **Simplified**: one line each, with `file:line`, the lines removed, and the proof.
2. **Numbers**: size of the runtime, and bench or FCP times, before and after, in a table.
3. **Not changed**: the parts you challenged and kept, or were not sure about, with the reason, for review.
