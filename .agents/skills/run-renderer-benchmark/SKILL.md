---
name: run-renderer-benchmark
description: Measure the rendering performance of omapp and compare it with Electron, with the bench app in benchmarks/app. It has a test for each part of the renderer (style, layout, text, paint, motion, scroll, DOM, input, canvas) and gives script and frame times, the latency of each action, long frames, CPU, GPU, memory and start time. Use it when asked to benchmark or profile the renderer, to compare omapp with Electron, to find why a page or an interaction is slow, or to prove a performance fix.
---

# Run renderer benchmark

All performance work goes through one app: `benchmarks/app`. The same main, preload and page code runs in omapp and in Electron. `benchmarks/run.mjs` builds both, runs them, and prints the numbers side by side.

Do not measure or change the example apps. When an app shows a performance problem (an example, or the app of a user), find the pattern that is slow, add it as a test here, and work on that test.

## The app

- Left: the groups of tests, one for each part of the renderer: `Style`, `Layout`, `Text`, `Paint`, `Motion`, `Scroll`, `DOM`, `Input`, `Canvas`.
- Middle: the tests of the group, with their numbers after a run. A click on a row runs that test. `Run group` and `Run all` run more, `Quick` uses fewer frames.
- Right: the stage, where the test renders.

A test is one of two kinds:

| Kind | What runs | Numbers |
|---|---|---|
| Frames | A change in each of 120 frames | `script` (the change), `frame` (style, layout and paint after it), p50, p95 and max of `script + frame`, and the long frames: the frames whose interval is over 1.5 refresh intervals |
| Action | One input and one visible change, 20 times with 400 ms between them (`cold`, as a user does) and 40 times with 20 ms (`warm`) | `script` (the handlers and their microtasks), `wait` (until the frame starts), `frame`, p50, p95 and max of the whole latency, and the actions over 50 ms |

Clicks, keys, pointer moves and wheel scrolls come from `webContents.sendInputEvent()` in the main process, so they take the input path of the window in both engines.

## Run

```sh
bash scripts/build-npm.sh 0.0.0     # the CLI and the runtime of this checkout, in release mode
npm ci --prefix benchmarks          # one time: Electron, its packager and esbuild
node benchmarks/run.mjs [filter] [--quick] [--runs 3] [--only omapp|electron] [--no-build] [--shots]
```

- `filter` is a part of a test id, like `Style/`, `click` or `"Scroll/virtual list"`. Without it, all tests run: about 2 minutes for each run of each engine.
- The script starts each engine one time to warm the file cache. Then the engines run one after the other, `--runs` times each, and each number of the report is the median of the runs.
- The report is Markdown on stdout. All values of all runs are in `benchmarks/dist/results.json`.
- Use `--quick` only to see that a test works. Its numbers are from too few frames.

Before a run:

- Keep the screen on and unlocked and the window in front: a hidden window, a locked screen or a sleeping display draws no frames. macOS: `caffeinate -d -u` keeps the display on.
- Stop other builds, agents and heavy apps. The report prints the load of the machine: above 4, wall times mean little.
- Use the same power source and display for runs that you compare.

## Read the report

- The first table is the app as a whole: first contentful paint from the process start, memory and CPU of all processes while the app is idle (the goal for omapp is 0 frames and about 0%), memory after the tests, and the CPU and GPU time of all tests. GPU time is only there on Apple silicon.
- Then one table for each group. `Ratio p50` is omapp divided by Electron, in bold when omapp is more than 10% slower.
- `M instr` is the instructions of all processes during the test, on macOS. Use it to compare runs on a loaded machine.
- `frame` is the work on the thread of the page. In omapp it ends after the GPU submit. In Electron, raster and present run in other processes after it, so `frame` is too good for Electron. `CPU %` is of all processes during the test: compare it too.
- Electron rounds the times of a page to 0.1 ms.
- `wait` of a cold action is frame pacing: how long the first frame after an idle time takes to start.
- The CPU is slow after an idle time, so `cold` is several times slower than `warm` in both engines. One busy process on the machine makes `cold` look like `warm`. Compare cold with cold, from runs on a quiet machine.
- A test with long frames, or an action over 50 ms, is a finding also when its median is good.

## The micro page

`benchmarks/micro` is one page with 6,115 elements (a sidebar, a pane of rows, a table, cards) and a list of cases that each change it in one way. `benchmarks/micro.mjs` runs it in both engines and gives, for each case, the time of style and layout for one change (a change, then a read of `offsetHeight`, with no frame), the work of a frame with one change, and the instructions, cycles and GPU time of all processes for each frame, less those of a frame with no change. It also sends real input (hover, click, typing).

```sh
node benchmarks/micro.mjs [--runs 3] [--only omapp|electron] [--cases style-inline-1,paint-bg-1] [--stages] [--no-build]
```

- It runs `omapp run` with devtools, from `packages/omapp-<platform>-<arch>/bin` or `$OMAPP`, so a build of `omapp` and `omapp-runtime` of the checkout is enough. It packages the Electron twin into `benchmarks/dist`.
- Use it to prove a fix of one stage: instruction and cycle counts change little with the load of the machine, unlike times. `--stages` gives the stage split of each frame: the omapp profile, and a Chrome trace.
- Instructions, cycles and GPU time need macOS.

## Check the rendering

`--shots` writes a picture of the window after each test to `benchmarks/dist/shots/<engine>`. Compare the two pictures of a test before you trust its numbers: a test that renders less in one engine is not a comparison. Report a difference as a rendering bug of omapp. Do not change the test to hide it.

## Find the cause

1. Start the app with devtools: `(cd benchmarks/app && $OMAPP run --enable-devtools-mcp --devtools-mcp-port 0)`, with `OMAPP=packages/omapp-<platform>-<arch>/bin/omapp`. Use the `omapp-devtools` skill.
2. Open the group and run the test under a profile:
   ```sh
   curl -s $D/input -d '{"action":"click","selector":"#groups .nav-item:nth-child(7)","window":1}'    # the 7th group, DOM
   curl -s $D/profile -d '{"action":"start"}'
   curl -s $D/input -d '{"action":"click","selector":"#items .tr:nth-child(3)","window":1}'           # its 3rd test
   curl -s $D/wait -d '{"window":1,"selector":"#items .tr.active","timeout":30000}'
   curl -s $D/profile -d '{"action":"stop","records":"/tmp/records.json"}'
   ```
3. Read where the time goes: the stage with most of the time (`Restyle`, `Build`, `Layout`, `Paint`, …), and the counts. Work that grows with the page and not with the change is the problem. Look at the slow-path counts first (`FullCascades`, `WalkFull`, `FullChanges`, `FullVisibility`, `FullLists`, `ArenaCopies`).
4. For long frames, sort the records of the `records` file by `ns:Total` and compare the worst frames with the median frame: which stage and which counts stand out. A long interval between short frames is not frame work: look for a long script, a garbage collection (`Collections`), or a late present.
5. For an action, split by its parts: `script` is JavaScript and host calls (`HostCalls`, layouts that scripts force), `wait` is frame pacing (`docs/ARCHITECTURE.md`, "Event loop and frames"), `frame` is the stages.
6. For native time, use the `sample` tool on macOS with a build that has symbols, and `perf` on Linux. For memory, `memory` with `gc` gives the JavaScript heaps and the native parts.
7. Read the section of that part in `docs/ARCHITECTURE.md`, then name the cause in the code as `file:line`.

`omapp run` makes a development bundle, and a profile keeps the CPU warm. So the times of a profile explain a result, and the numbers of the report come from `run.mjs`.

To prove a fix, run the test before and after with `node benchmarks/run.mjs <filter> --only omapp`, on a quiet machine, and run the whole suite one time to see that no other test got slower. Wall times of small differences change from run to run: use the counts of `profile` as the second proof.

## Add a test

A test is one object in `benchmarks/app/tests/<group>.ts`. A new group is one more file and one line in `tests/index.ts`.

```ts
{ name: 'class on 300 rows', note: 'Restyle of 300 nodes with a descendant rule.', setup(stage) {
  const list = rows(fill(stage), 300)
  return (i) => { for (const node of list) node.classList.toggle('sel', i % 2 === 0) }
} },
{ name: 'click, file switch', note: 'A click that gives a view 500 new code lines.', action: true, setup(stage) {
  …
  return { on: 'click', fire: () => click(target) }
} },
```

- `setup` builds the page of the test in the stage and returns the change of frame `i`, or for an action the event that starts it and a function that fires the input.
- Build content with `fixtures.ts`. Its random numbers start from the same seed for each test, so the page is the same in each engine and each run.
- Make even and odd frames undo each other, so the page does not grow during the test.
- Keep all nodes in the stage. Send input with the helpers of `measure.ts` (`click`, `type`, `move`, `wheel`), not with `element.click()`.
- One test measures one thing. Say in `note` what it stresses.
- Use only what works in both engines, and no code path for one engine.
- Run the new test with `--shots` and compare the pictures.

## Report

Give the header lines of `run.mjs` (versions, commit, machine, display, runs, load), then:

1. The app table.
2. The tests where omapp is slower than Electron, the worst first: test, `script / wait / frame`, p50, p95, max, long, CPU %, for both engines, and the ratio.
3. The tests with long frames or slow actions in omapp, with the stage and the counts that explain them.
4. The goals of `AGENTS.md`: 120 FPS, 0 FPS when idle, fast launch, low memory.
5. A table of the causes, the worst first: test, cost, cause (`file:line`), and a proposed fix.

Give medians with the unit. Write `n/a` and the reason for a number that you could not measure. Fix a cause only when asked, and then run its tests again.
