---
name: health-check
description: Audit the whole omapp project for code that is broken, inconsistent, inefficient, or no longer needed. Fix what is sure and list the rest for review. Use it when asked for a health check, an audit, or a cleanup of the project.
---

# Health check

Read this entire project and find everything that is broken, inconsistent, inefficient, or no longer needed. Fix what you are sure about and list the rest for review.

## Read

The project has about 290,000 lines of Rust and 35,000 lines of runtime JavaScript, so split the read by area and give each area to one sub-agent. Validate what they report before you act on it.

| Area | Paths |
|---|---|
| Renderer | `crates/renderer/src/app`, `gpu`, `text`, `platform/{macos,windows,linux}` |
| Style and CSS | `crates/runtime/src/style` (including `style/css`) |
| DOM and page | `crates/runtime/src/dom`, `render`, `crates/runtime/js/dom` |
| Host and APIs | `crates/runtime/src/{host,jsc,desktop,node,web,native}`, `crates/runtime/js/{electron,node,web}`, `bootstrap.js`, `crates/runtime/build/electron_platform.rs` |
| CLI | `crates/cli` (bundler, AOT, packaging, `run`), `packages`, `scripts`, `.github` |
| Plugins | `crates/{abi,media,terminal,webgpu,webview,devtools}`, `src` |
| Outside the code | `docs`, `AGENTS.md`, `skills`, `.agents/skills`, `examples`, `benchmarks`, `Cargo.toml` |

Skip `target`, `dist`, `node_modules`, `packages/omapp-*/bin` and the generated parts of `scripts/jsc-patches`.

## Look for

**Broken**

- Bugs, wrong edge cases, panics (`unwrap()` on input from a page or a file), leaks, and races between the main thread, the render threads, the pools and the network thread.
- Code for one platform that the others miss. A fix in `platform/macos` often has a twin in `platform/windows` and `platform/linux`, and Metal, D3D11 and wgpu share the shader logic in three files.
- The about 200 `debug_assertions` checks compare incremental results with fresh ones. A check that is off, or that a test never reaches, hides bugs.
- Tests with `#[ignore]` and no reason, tests that can't fail, tests that wait for a fixed time and not for a frame or an event, and each `TODO`/`FIXME` mark.

**Inconsistent**

- Docs against code: `docs/ARCHITECTURE.md`, the five `docs/COMPATIBILITY*.md` files, `docs/RUST_APPS.md` (against `src` and `examples/rust`), `skills/omapp-devtools/SKILL.md` (the CLI embeds it: compare it with `TOOLS` in `crates/devtools/src/mcp.rs` and the counts in `crates/renderer/src/perf.rs`), the skills in `.agents/skills`, the help of each CLI command, and the types in `packages/omapp/types`. Each sentence there is a claim: check the ones near code that changed.
- The lists of known gaps: `scripts/api-diff.expected`, `scripts/node-tests.expected`, `scripts/chrome-diff.expected` and `crates/runtime/tests/page/wpt/expected.txt`. Their runners (`docs/ARCHITECTURE.md`, "Compatibility checks") fail on a new gap and on a listed gap that is fixed. Run the ones whose inputs are on this machine.
- The platform matrix in `COMPATIBILITY_ELECTRON.md` comes from `electron_platform.rs`. Run `OMAPP_UPDATE_ELECTRON_DOCS=1 cargo test -p omapp-runtime --test desktop compatibility_matrix`, and a diff is a finding.
- Rust and JavaScript that must agree: the host operations and their callers in `crates/runtime/js`, the layout mirror offsets, the bridge message words, the ABI records of `crates/abi`.
- Versions in `Cargo.toml`, the seven `packages/*/package.json` files, and the Bun revision of the JavaScriptCore and AOT builds.
- The about 50 `allow(clippy::…)` and 16 `allow(dead_code)`/`allow(unused…)` attributes: each needs a reason that still holds.

**Inefficient**, against the goals in `AGENTS.md` (120 FPS, 0 FPS at idle, a runtime under 15 MB, a launch under 150 ms, under 80 MB)

- Work per frame, per box or per node in style, build, layout, prepaint and paint that can be skipped, kept or made smaller.
- Wakes of an idle app: timers, polls, display links and threads that don't stop.
- Copies and allocations on IPC, structured clone, the bundle mapping and text shaping.
- Dependencies and features that add size. A crate in `[profile.release.package]` with `opt-level = "s"` must not run per frame.

**No longer needed**

- Dead code that the `allow` attributes hide, and `pub` items with no user outside their crate.
- Workspace dependencies and crate features that nothing uses.
- `OMAPP_*` environment switches with one mention, files in `scripts`, examples that no test or doc names, test fixtures without a test.
- Workarounds for a JavaScriptCore, wgpu or OS problem that is gone. Check each hunk of `scripts/jsc-patches`, which `scripts/jsc-patch.md` lists, against its users.
- Comments that only repeat the code. `AGENTS.md` keeps only the warnings.

## Fix

Fix a finding only when you are sure: you can show the problem with a test or a trace, the fix is small and clear, and the checks pass. A renderer fix must match Chrome, without tricks in tests or examples. The working tree often holds changes of the user: keep them, and don't format files that you didn't change.

## Check

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked --no-fail-fast
# macOS: 465 tests need the window server and an unlocked screen
cargo test -p omapp-runtime --test render --test desktop -- --ignored
# a change on a hot path: before and after
cargo test --release -p omapp-runtime --test bench -- --ignored <name>
node scripts/perf-check.mjs <react app executable>    # launch, idle memory and idle CPU against the goals
node benchmarks/run.mjs <filter> --only omapp         # the bench app: frame times, action latency, long frames
```

`bash scripts/check.sh` runs the Linux set. After a change of the CLI, the runtime or a library, build the npm bin: `bash scripts/build-npm.sh 0.0.0`. For frame times, CPU and memory of a running app, use the `omapp-devtools` skill. Wall times are useless while other builds or agents run: compare counts, or run again on a quiet machine.

## Report

1. **Fixed**: one line for each fix, with `file:line` and how you proved it.
2. **For review**: the findings you did not fix, most important first. For each: `file:line`, the problem, the fix you suggest, and why you were not sure.

Don't list style opinions, or limits that the compatibility docs already state.
