---
name: run-renderer-benchmark
description: Compare the rendering performance of omapp with Electron on the ui-sink and diffshub example apps. Measures FCP, LCP, idle memory, CPU and GPU, scroll, interaction and animation, finds the bottlenecks in omapp, and reports the results in tables. Use it when asked to benchmark the renderer, to compare omapp with Electron, or to find why a page is slow.
---

# Run renderer benchmark

Run `examples/ui-sink` and `examples/diffshub` in omapp and in Electron, measure the same scenarios on both, find what makes omapp slower, and report the numbers in tables.

A number is only useful when both engines got it the same way. When a measure exists on one engine only, report it as extra data, not as a comparison.

## Prepare

1. Build omapp for this platform in release mode, as `scripts/build-npm.sh` does. `OMAPP=packages/omapp-<platform>-<arch>/bin/omapp` is the CLI.
2. Build the two apps: `(cd examples/ui-sink && $OMAPP build)`, and the same for `examples/diffshub`. The app is in `dist`.
3. Build the Electron twins in `benchmarks/electron` with the latest stable Electron. Git ignores `dist` and `node_modules` there. A twin must run the same page code:
   - Bundle `page.tsx` and `app.css` of the example without changes to them. Minify, as `omapp build` does.
   - Write a small main script with the same window size as `main.ts` of the example (ui-sink 1280x900, diffshub 1280x820).
   - diffshub: `preload.ts` becomes the `webPreferences.preload` of the window, with `omapp` resolved to `electron` and `sandbox: false`. Serve the page from a custom standard scheme, because its routes are paths like `/oven-sh/bun/pull/30412`.
   - Package the twin (`@electron/packager`), and measure the packaged app, not `electron .`.
4. Check that each twin looks the same as the omapp app: take a screenshot of both and compare them. Do not measure a twin that renders less.

## Rules

- Use the same machine, power source, display, refresh rate and window size for both engines. Record them, with the commit of omapp and the version of Electron.
- Close other heavy apps. Keep the window visible and in front: a hidden window draws no frames.
- Run the engines one after the other, never together.
- Do each measure at least 5 times and report the median. Drop the first run of a start time, because it fills the file cache.
- Electron is many processes. Add up the main, renderer, GPU and utility processes for memory, CPU and GPU.
- A probe changes the result. Stop every `requestAnimationFrame` probe, profile and poll before an idle measure, and keep the FPS HUD off.
- Do not change the examples or the page code to make a number better.
- The diffshub pull request comes from GitHub, so the load time includes the network. Load it one time before the measures to fill the cache, and never report network time as render time. Without a token, GitHub limits the request rate.

## Drive the apps

| | omapp | Electron |
|---|---|---|
| Start time, idle, memory | The built app in `dist`. It has no devtools | The packaged app |
| Scripted scenarios | `$OMAPP run --enable-devtools-mcp --devtools-mcp-port 0` in the example. Use the `omapp-devtools` skill: `evaluate`, `input`, `wait`, `profile`, `memory` | The packaged app with `--remote-debugging-port=0 --user-data-dir=<temp dir>`. Read the port from `DevToolsActivePort` in that directory and use the Chrome DevTools Protocol: `Runtime.evaluate`, `Input.dispatchMouseEvent`, `Input.synthesizeScrollGesture`, `Performance.getMetrics` |

Write one driver script that runs a scenario on both engines with the same steps, the same page expressions and the same waits. Put it and its output in `~/.agents/tmp/omapp-renderer-benchmark`.

## Measure

| Metric | How, on both engines |
|---|---|
| FCP | Time from process start to the first frame with text or images. omapp: `node scripts/fcp.mjs <executable> 10`. Electron: spawn time to `performance.timeOrigin` + the `first-contentful-paint` entry |
| LCP | omapp has no paint entries, so use one definition for both: time from process start to the first frame that shows the main content. ui-sink: the first tile row. diffshub: the first lines of code of the diff, after the route `/oven-sh/bun/pull/30412` opens from a warm cache. Also report Chrome's own `largest-contentful-paint` entry as a cross-check |
| Idle memory | 10 s after the page is ready, physical footprint of all processes of the app. macOS: `footprint <pid>...`. Linux: sum of `Pss` in `smaps_rollup`. Windows: private bytes |
| Idle CPU | CPU time of all processes over 30 s with no input, as a percentage of one core. The goal for omapp is 0 frames and about 0% |
| Idle GPU | macOS: `sudo powermetrics --samplers tasks --show-process-gpu -i 1000 -n 30`, GPU ms/s for each process. If `sudo` is not possible, write `n/a`. Do not compare the HUD number of omapp with nothing |
| Frame pacing | Record `requestAnimationFrame` intervals in the page with the same script. Report the median, p95, max, and the share of frames that are longer than 1.5 refresh intervals |
| Work per frame | CPU and GPU of all processes during the scenario. For omapp also the frame CPU time of `profile` |

## Scenarios

| App | Scenario | Steps |
|---|---|---|
| Both | Start | FCP and LCP |
| Both | Idle | Memory, CPU and GPU with the page ready and no input |
| ui-sink | Scroll | Trackpad scroll from the top to the bottom and back, at a constant speed, for 10 s |
| ui-sink | Interaction | Hover and click controls in the tiles, open and close an overlay, type in a field, drag a slider, set and clear the filter. Measure the time from the input to the next frame that shows the change, and the frame pacing |
| ui-sink | Animation | 10 s with the tiles of `tiles/motion.tsx` in view and their animations running |
| diffshub | Scroll stress | Open the bun pull request and wait until all files are in the tree. Scroll the diff for 20 s: 10 s at a reading speed, then 10 s of fast flings from the top to the bottom. Look for blank areas during the flings and count them as a failure, with a screenshot |
| diffshub | Interaction | Click files in the tree, collapse and expand a file, switch the split and unified layout, switch the theme |
| diffshub | Memory under load | Footprint after the scroll stress, and again after 30 s of idle |

Send the same scroll deltas at the same rate to both engines. For omapp use `input` `scroll` with the gesture `phase` values, so that the scroll goes through the real path.

## Find the bottlenecks

For each scenario where omapp is slower than Electron or misses the refresh rate:

1. Run `profile` during the scenario. It gives the frame rate, the frame CPU time (average, p95, max), the process CPU and the hot JavaScript functions.
2. Decide where the time goes: JavaScript, style, layout, paint or GPU. A debug build with `OMAPP_TRACE_LAYOUT=1` prints the layout work of each frame. For native time, sample the process (`sample <pid> 5` on macOS, `perf` on Linux).
3. Read the section of that part in `docs/ARCHITECTURE.md`, then name the cause in the code as `file:line`.
4. For memory, use `memory` with `gc`, and `snapshot` when the JavaScript heap is the large part.

Report the cause with its evidence. Fix it only when asked, and then run the scenario again on both engines.

## Report

Start with the machine, the OS, the display and refresh rate, the omapp commit and the Electron version. Then one table for each app:

| Scenario | Metric | omapp | Electron | Ratio |
|---|---|---|---|---|
| Start | FCP | 92 ms | 310 ms | 0.30x |

- Ratio is omapp divided by Electron. Mark each row where omapp is worse.
- Give medians, with the unit. Write `n/a` and the reason for a number that you could not measure.
- Compare omapp with the goals in `AGENTS.md`: 120 FPS, 0 FPS when idle, fast launch, low memory.
- End with a table of the bottlenecks, the worst first: scenario, cost, cause (`file:line`), and a proposed fix.
