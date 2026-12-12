# Agents Guide

A tiny, high performance, and low memory usage electron alternative with compatible API.

## Goals

- 120FPS max vsync, 0 FPS when idle, low CPU load
- Small runtime size (less than 15MB)
- Fast launch (react example app less than 150ms)
- Low memory usage (react example app less then 80mb)

## Important Rules

- Redesign bad architecture/algorithm/api without asking, the project is under development.
- Use the `omapp-devtools` skill (`skills/omapp-devtools/SKILL.md`) for profile/debugger.
- When working on renderer(dom,css,tailwind), compare with chrome rendering.
- Don't use workaround/trick in testings/examples to make falsely the rendering look same as chrome.
- Build npm bin for current platform after source code changes.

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
