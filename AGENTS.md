# omapp agent guide

omapp is a small, fast alternative to Electron. It uses little memory and provides an Electron-compatible API.

## Development

During development, you can refactor large parts of the code without approval. This includes changes to the architecture, algorithms, and APIs.

- Indent with two spaces.
- Write in simple technical English.
- Add comments only when necessary.
- Use the [omapp-devtools skill](skills/omapp-devtools/SKILL.md) to profile or debug omapp.

## Architecture and compatibility

Before you change a subsystem, read only the relevant section of [Architecture](docs/ARCHITECTURE.md).
This applies to threads, the bundle, the page pipeline, incremental work, and platform backends.

Before you change behavior, read the relevant compatibility guide. Update the guide when the behavior changes.

- [DOM](docs/COMPATIBILITY_DOM.md)
- [CSS](docs/COMPATIBILITY_CSS.md)
- [Electron API](docs/COMPATIBILITY_ELECTRON.md)
- [Node.js](docs/COMPATIBILITY_NODEJS.md)
- [Windows](docs/COMPATIBILITY_WINDOWS.md)
- [Linux](docs/COMPATIBILITY_LINUX.md)

## Releases

Before tagging a release, set `version` in every `packages/*/package.json` to the release version without the `v` prefix.
Use the same version for the `omapp` dependency in `create-omapp` and the platform dependencies in `omapp`.

## Checks and tests

Always check the code format and run Clippy.
Use `bash scripts/check.sh` to run both checks and the default tests.
If you run the checks separately, use `node scripts/test.mjs` for the tests.
Add `--headless` to `node scripts/test.mjs` to skip the render suite.

### Render tests

- Use `run_hidden`. Send input directly to the page. Call `draw()` for each frame.
- Keep keyboard focus in the user's app unless the test needs native focus.
- Compare DOM, CSS, and Tailwind output with Chrome. Never change tests or examples to hide differences.

### Interactive tests

Use the `interactive_` prefix for tests that need visible windows, native focus, the Dock, or the system clipboard.
Run only the tests you need with `node scripts/test.mjs --interactive <test-name>`. CI runs the full suite.
