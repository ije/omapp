---
name: health-check
description: Audit the whole omapp project for code that is broken, inconsistent, inefficient, or no longer needed. Fix what is sure and list the rest for review. Use it when asked for a health check, an audit, or a cleanup of the project.
---

# Health check

Read this entire project and find everything that is broken, inconsistent, inefficient, or no longer needed. Fix what you are sure about and list the rest for review.

## Read

The project has about 265,000 lines of Rust and 32,000 lines of runtime JavaScript, so split the read by area and give each area to one sub-agent. Validate what they report before you act on it.

| Area | Paths |
|---|---|
| Renderer | `crates/renderer/src/app`, `gpu`, `text`, `platform/{macos,windows,linux}` |
| Style and CSS | `crates/runtime/src/css`, `style` |
| DOM and page | `crates/runtime/src/dom`, `render`, `crates/runtime/js/dom` |
| Host and APIs | `crates/runtime/src/{host,jsc,desktop,node,web,native}`, `crates/runtime/js/{node,web}`, `bootstrap.js`, `bridge.js`, `electron.js`, `electron_platform.rs` |
| CLI | `crates/cli` (bundler, AOT, packaging, `run`), `packages`, `scripts`, `.github` |
| Plugins | `crates/{abi,media,terminal,webgpu,webview,devtools}`, `src` |
| Outside the code | `docs`, `AGENTS.md`, `skills`, `examples`, `benchmarks`, `Cargo.toml` |

Skip `target`, `dist`, `node_modules`, `packages/omapp-*/bin` and the generated parts of `scripts/jsc-patches`.

## Look for

**Broken**

- Bugs, wrong edge cases, panics (`unwrap()` on input from a page or a file), leaks, and races between the main thread, the render threads, the pools and the network thread.
- Code for one platform that the others miss. A fix in `platform/macos` often has a twin in `platform/windows` and `platform/linux`, and Metal, D3D11 and wgpu share the shader logic in three files.
- The 185 `debug_assertions` checks compare incremental results with fresh ones. A check that is off, or that a test never reaches, hides bugs.
- Tests with `#[ignore]` and no reason, tests that can't fail, and the 3 `TODO`/`FIXME` marks.

**Inconsistent**

- Docs against code: `docs/ARCHITECTURE.md`, the five `docs/COMPATIBILITY*.md` files, `skills/omapp-devtools/SKILL.md` (the CLI embeds it), and the types in `packages/omapp/types`. Each sentence there is a claim: check the ones near code that changed.
- The platform matrix in `COMPATIBILITY_ELECTRON.md` comes from `electron_platform.rs`. Run `OMAPP_UPDATE_ELECTRON_DOCS=1 cargo test -p omapp-runtime --test desktop compatibility_matrix`, and a diff is a finding.
- Rust and JavaScript that must agree: the host operations and their callers in `crates/runtime/js`, the layout mirror offsets, the bridge message words, the ABI records of `crates/abi`.
- Versions in `Cargo.toml`, the seven `packages/*/package.json` files, and the Bun revision of the JavaScriptCore and AOT builds.
- The 50 `allow(clippy::…)` and 11 `allow(dead_code)`/`allow(unused…)` attributes: each needs a reason that still holds.

**Inefficient**, against the goals in `AGENTS.md` (120 FPS, 0 FPS at idle, under 12 MB, FCP under 300 ms, under 80 MB)

- Work per frame, per box or per node in style, build, layout, prepaint and paint that can be skipped, kept or made smaller.
- Wakes of an idle app: timers, polls, display links and threads that don't stop.
- Copies and allocations on IPC, structured clone, the bundle mapping and text shaping.
- Dependencies and features that add size. A crate in `[profile.release.package]` with `opt-level = "s"` must not run per frame.

**No longer needed**

- Dead code that the `allow` attributes hide, and `pub` items with no user outside their crate.
- Workspace dependencies and crate features that nothing uses.
- `OMAPP_*` environment switches with one mention, files in `scripts`, examples that no test or doc names, test fixtures without a test.
- Workarounds for a JavaScriptCore, wgpu or OS problem that is gone. Check each hunk in `scripts/jsc-patch.md` against its users.
- Comments that only repeat the code. `AGENTS.md` keeps only the warnings.

## Fix

Fix a finding only when you are sure: you can show the problem with a test or a trace, the fix is small and clear, and the checks pass. A renderer fix must match Chrome, without tricks in tests or examples. The working tree often holds changes of the user: keep them, and don't format files that you didn't change.

## Check

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked --no-fail-fast
# macOS: 422 tests need the window server
cargo test -p omapp-runtime --test render --test dom --test desktop -- --ignored
# a change on a hot path: before and after
cargo test --release -p omapp-runtime --test bench -- --ignored <name>
```

`bash scripts/check.sh` runs the Linux set. After a change of the CLI, the runtime or a library, build the npm bin: `bash scripts/build-npm.sh 0.0.0`. For frame times, CPU and memory of a running app, use the `omapp-devtools` skill.

## Report

1. **Fixed**: one line for each fix, with `file:line` and how you proved it.
2. **For review**: the findings you did not fix, most important first. For each: `file:line`, the problem, the fix you suggest, and why you were not sure.

Don't list style opinions, or limits that the compatibility docs already state.
