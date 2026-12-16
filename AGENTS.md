# Agents Guide

A tiny, high performance, and low memory usage electron alternative with compatible API.

## Goals

- 120FPS max vsync, 0 FPS when idle, low CPU load
- Small runtime size (less than 15MB)
- Fast launch (react example app less than 150ms)
- Low memory usage (react example app less then 80mb)

## Important Rules

- Redesign the architecture, algorithms or APIs as needed without asking.
  Large refactors are fine during development.
- Use the `omapp-devtools` skill (`skills/omapp-devtools/SKILL.md`) for profile/debugger.

## Testing

- Run `node scripts/test.mjs` or `bash scripts/check.sh` by default. The `--headless` option on the test runner skips the render suite.
- Use `run_hidden` for render tests. Send input to the page and use `draw()` for frames. Keep keyboard focus in the user's app unless the test needs native focus.
- Prefix tests that need visible windows, native focus, the Dock, or the system clipboard with `interactive_`. Run only the ones you need with `node scripts/test.mjs --interactive <test-name>`. CI runs the full set.
- Compare DOM, CSS, and Tailwind rendering with Chrome. Never change tests or examples to hide rendering differences.

## Code Style

- Add comments in code only it's vary important.
- Use Simple Tech English.
- Check code format and lint always.
- Use two spance indent.

## Architecture

Read `docs/ARCHITECTURE.md` before you change how a part works: threads, the bundle, the page pipeline, incremental work, or a platform backend. Read only the section of that part.

## Compatibility

Read the file for the area before you change its behavior, and update it when the behavior changes:

- DOM: `docs/COMPATIBILITY_DOM.md`
- CSS: `docs/COMPATIBILITY_CSS.md`
- Electron API: `docs/COMPATIBILITY_ELECTRON.md`
- Node.js: `docs/COMPATIBILITY_NODEJS.md`
- Windows: `docs/COMPATIBILITY_WINDOWS.md`
- Linux: `docs/COMPATIBILITY_LINUX.md`
