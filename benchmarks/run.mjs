#!/usr/bin/env node
// Builds the bench app for omapp and for Electron, runs both, and prints their numbers side by side.
//
//   bash scripts/build-npm.sh 0.0.0     (the omapp CLI and runtime of this checkout)
//   npm ci --prefix benchmarks          (Electron, its packager and esbuild)
//   node benchmarks/run.mjs [filter] [--quick] [--runs 3] [--only omapp|electron] [--no-build] [--shots]
//
// `filter` is a part of a test id, like `Style/` or `click`. The engines run one after the other, `--runs` times
// each, and a number of the report is the median of the runs. The window must show: a hidden window, a locked screen
// or a sleeping display draws no frames. The results also go to benchmarks/dist/results.json. `--shots` writes a
// picture of the window after each test to benchmarks/dist/shots/<engine>, to compare the rendering.
import { spawn, execFileSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

const here = import.meta.dirname, app = path.join(here, 'app'), out = path.join(here, 'dist')
const args = process.argv.slice(2)
const flag = (name) => args.includes(name)
const option = (name, fallback) => (args.includes(name) ? args[args.indexOf(name) + 1] : fallback)
const filter = args.find((arg, at) => !arg.startsWith('--') && !['--runs', '--only'].includes(args[at - 1])) ?? 'all'
const runs = Number(option('--runs', 3)), only = option('--only')
const mac = process.platform === 'darwin', target = `${process.platform}-${process.arch}`
const exes = {
  omapp: path.join(app, 'dist', mac ? 'Bench.app/Contents/MacOS/bench' : 'bench'),
  electron: path.join(out, `Bench-${target}`, mac ? 'Bench.app/Contents/MacOS/Bench' : 'Bench'),
}
const engines = Object.keys(exes).filter((engine) => !only || engine === only)

if (!flag('--no-build')) {
  if (engines.includes('omapp')) execFileSync(path.join(here, `../packages/omapp-${target}/bin/omapp`), ['build'], { cwd: app, stdio: 'inherit' })
  if (engines.includes('electron')) {
    // The twin has the same main, preload and page code, minified as `omapp build` does.
    const { build } = await import('esbuild'), { packager } = await import('@electron/packager')
    const twin = path.join(out, 'twin')
    fs.rmSync(twin, { recursive: true, force: true })
    const common = { bundle: true, minify: true, outdir: twin, logLevel: 'warning' }
    await build({ ...common, entryPoints: [path.join(app, 'main.ts'), path.join(app, 'preload.ts')], platform: 'node', format: 'cjs', external: ['electron'] })
    await build({ ...common, entryPoints: [path.join(app, 'page.ts'), path.join(app, 'app.css')], format: 'iife' })
    fs.writeFileSync(path.join(twin, 'index.html'), fs.readFileSync(path.join(app, 'index.html'), 'utf8').replace('type="module" src="./page.ts"', 'defer src="./page.js"'))
    fs.writeFileSync(path.join(twin, 'package.json'), JSON.stringify({ name: 'bench', productName: 'Bench', version: '1.0.0', main: 'main.js' }))
    const electronVersion = JSON.parse(fs.readFileSync(path.join(here, 'node_modules/electron/package.json'), 'utf8')).version
    await packager({ dir: twin, out, name: 'Bench', electronVersion, overwrite: true, asar: true, quiet: true })
  }
}

const exec = (file, list) => { try { return execFileSync(file, list, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'], maxBuffer: 1 << 28 }) } catch { return '' } }
// The process with all its children, and their CPU time in ms.
const tree = (root) => {
  const rows = exec('ps', ['-A', '-o', 'pid=,ppid=,time=']).trim().split('\n').map((line) => line.trim().split(/\s+/))
  const pids = new Set([String(root)])
  for (let grew = true; grew;) { grew = false; for (const [pid, parent] of rows) if (pids.has(parent) && !pids.has(pid)) pids.add(pid), grew = true }
  let cpu = 0
  for (const [pid, , time] of rows) if (pids.has(pid)) cpu += time.split(/[:-]/).reduce((total, part) => total * 60 + Number(part), 0) * 1000
  return { pids: [...pids], cpu }
}
// Memory of all processes in MB: the footprint on macOS, where shared memory counts one time, and the proportional
// set size on Linux.
const memory = (pids) => {
  if (mac) return Number(exec('footprint', ['-f', 'bytes', '--noCategories', ...pids]).match(/Footprint: \d+ B/g)?.pop().split(' ')[1] ?? 0) / 2 ** 20
  return pids.reduce((total, pid) => total + Number(/Pss:\s+(\d+)/.exec(exec('cat', [`/proc/${pid}/smaps_rollup`]))?.[1] ?? 0) / 1024, 0)
}
// GPU time of all processes in ms, on Apple silicon.
const gpu = (pids) => {
  let time = null
  for (const block of mac ? exec('ioreg', ['-l', '-w0', '-r', '-c', 'AGXDeviceUserClient']).split('+-o ') : []) {
    const owner = /IOUserClientCreator" = "pid (\d+)/.exec(block)?.[1]
    if (pids.includes(owner)) for (const match of block.matchAll(/accumulatedGPUTime"=(\d+)/g)) time = (time ?? 0) + Number(match[1]) / 1e6
  }
  return time
}
// Instructions of all processes in millions, from proc_pid_rusage on macOS.
const instructions = (pids) => (mac ? Number(exec('python3', [path.join(here, 'rusage.py'), ...pids]).split(' ')[1]) / 1e6 : null)
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms))

// One start of the app: the start time, the idle numbers, and the result of each test with the CPU of its time.
// A `warm` start runs no test: it fills the file cache, and the OS checks the new executable.
const run = (engine, warm) => new Promise((resolve, reject) => {
  const user = path.join(out, 'electron-profile'), shots = path.join(out, 'shots', engine)
  if (flag('--shots')) fs.mkdirSync(shots, { recursive: true })
  const started = performance.timeOrigin + performance.now()
  const child = spawn(exes[engine], engine === 'electron' ? [`--user-data-dir=${user}`] : [], {
    env: { ...process.env, BENCH_RUN: warm ? '-' : filter, BENCH_IDLE: warm ? '0' : '9000', BENCH_QUICK: flag('--quick') ? '1' : '', BENCH_SHOTS: flag('--shots') ? shots : '', OMAPP_TRACE_FCP: '1' },
    stdio: ['ignore', 'pipe', 'pipe'],
  })
  const result = { tests: {} }
  let buffer = '', queue = Promise.resolve(), mark
  const handle = async (line) => {
    if (warm) result.refresh ??= line.refresh
    else if (line.e === 'ready') {
      Object.assign(result, { engine: line.engine, fcp: line.fcp && line.fcp - started, viewport: `${line.width}x${line.height}@${line.ratio}` })
      await sleep(3000)
      const before = tree(child.pid)
      await sleep(5000)
      const after = tree(child.pid)
      Object.assign(result, { idleCpu: (after.cpu - before.cpu) / 50, idleMemory: memory(after.pids) })
      result.work = { cpu: after.cpu, gpu: gpu(after.pids), at: performance.now() }
    } else if (line.e === 'start') {
      const { pids, cpu } = tree(child.pid)
      mark = { cpu, at: performance.now(), instructions: instructions(pids) }
    } else if (line.e === 'result') {
      const { e, id, ...test } = line, { pids, cpu } = tree(child.pid), count = instructions(pids)
      result.tests[id] = { ...test, cpu: (cpu - mark.cpu) / (performance.now() - mark.at) * 100, instructions: count == null ? null : count - mark.instructions }
    } else if (line.e === 'done') {
      const { pids, cpu } = tree(child.pid), time = gpu(pids), { work } = result
      Object.assign(result, { refresh: line.refresh, memory: memory(pids), cpu: cpu - work.cpu, gpu: time == null ? null : time - work.gpu, seconds: (performance.now() - work.at) / 1000 })
      delete result.work
    }
  }
  child.stdout.on('data', (data) => {
    const lines = (buffer + data).split('\n')
    buffer = lines.pop()
    for (const text of lines) if (text.startsWith('BENCH ')) queue = queue.then(() => handle(JSON.parse(text.slice(6))))
  })
  let log = ''
  child.stderr.on('data', (data) => {
    log += data
    const paint = !result.traced && /first contentful paint at ([\d.]+)/.exec(log)
    if (paint) result.traced = Number(paint[1]) - started
  })
  child.once('exit', () => queue.then(() => ('refresh' in result ? resolve(result) : reject(new Error(`${engine} did not finish:\n${log.slice(-2000)}`)))))
})

if (mac && /CGSSessionScreenIsLocked"?\s*=\s*Yes/.test(exec('ioreg', ['-n', 'Root', '-d1']))) {
  console.error('The screen is locked, so no window draws. Unlock it and run again.')
  process.exit(1)
}
const load = os.loadavg()[0]
if (load > 4) console.error(`The load of this machine is ${load.toFixed(1)}: stop other work, or the times mean little.`)
const all = Object.fromEntries(engines.map((engine) => [engine, []]))
for (const engine of engines) await run(engine, true)
for (let index = 0; index < runs; index++) {
  for (const engine of engines) {
    console.error(`run ${index + 1}/${runs}: ${engine}`)
    all[engine].push(await run(engine))
  }
}
fs.mkdirSync(out, { recursive: true })
fs.writeFileSync(path.join(out, 'results.json'), JSON.stringify({ date: new Date().toISOString(), filter, quick: flag('--quick'), runs: all }, null, 2))

// The report: the median of the runs for each number.
const median = (list) => { const sorted = list.filter((value) => value != null).sort((a, b) => a - b); return sorted[sorted.length >> 1] }
const of = (engine, pick) => median((all[engine] ?? []).map(pick))
const show = (value, digits = 1) => (value == null || Number.isNaN(value) ? 'n/a' : value.toFixed(digits))
const ratio = (a, b) => (a == null || b == null || !b ? '' : `${a / b > 1.1 ? '**' : ''}${(a / b).toFixed(2)}x${a / b > 1.1 ? '**' : ''}`)
const head = (...cells) => console.log(`| ${cells.join(' | ')} |\n|${cells.map(() => '---').join('|')}|`)

const first = all[engines[0]][0]
console.log(`\n${engines.map((engine) => all[engine][0].engine).join(' and ')}, commit ${exec('git', ['-C', here, 'rev-parse', '--short', 'HEAD']).trim()}, ${os.cpus()[0].model}, ${os.type()} ${os.release()}.`)
console.log(`Display ${show(1000 / first.refresh, 0)} Hz, viewport ${first.viewport}, ${runs} runs${flag('--quick') ? ', quick' : ''}, load ${load.toFixed(1)} to ${os.loadavg()[0].toFixed(1)}. Times in ms. Ratio is omapp / Electron.\n`)
head('App', 'omapp', 'Electron', 'Ratio')
for (const [name, pick, digits] of [
  ['First contentful paint, ms', (run) => run.fcp ?? run.traced],
  ['Idle memory, MB', (run) => run.idleMemory],
  ['Idle CPU, % of one core', (run) => run.idleCpu, 2],
  ['Memory after the tests, MB', (run) => run.memory],
  ['CPU time of the tests, s', (run) => run.cpu / 1000],
  ['GPU time of the tests, s', (run) => run.gpu == null ? null : run.gpu / 1000],
]) {
  const [a, b] = [of('omapp', pick), of('electron', pick)]
  console.log(`| ${name} | ${show(a, digits)} | ${show(b, digits)} | ${ratio(a, b)} |`)
}
const ids = Object.keys(first.tests)
for (const group of new Set(ids.map((id) => id.split('/')[0]))) {
  console.log(`\n### ${group}\n`)
  head('Test', 'omapp script / wait / frame', 'p50', 'p95', 'max', 'long', 'CPU %', 'M instr', 'Electron script / wait / frame', 'p50', 'p95', 'max', 'long', 'CPU %', 'M instr', 'Ratio p50')
  for (const id of ids.filter((id) => id.startsWith(group + '/'))) {
    const cells = (engine) => {
      const value = (key) => of(engine, (run) => run.tests[id]?.[key])
      const error = all[engine]?.map((run) => run.tests[id]?.error).find(Boolean)
      if (error || !all[engine]) return [error ? `failed: ${error}` : 'n/a', '', '', '', '', '', '']
      return [`${show(value('script'), 2)} / ${show(value('wait'), 2)} / ${show(value('frame'), 2)}`, show(value('p50'), 2), show(value('p95'), 2), show(value('max')), String(value('long')), show(value('cpu'), 0), show(value('instructions'), 0)]
    }
    console.log(`| ${id.split('/')[1]} | ${[...cells('omapp'), ...cells('electron')].join(' | ')} | ${ratio(of('omapp', (run) => run.tests[id]?.p50), of('electron', (run) => run.tests[id]?.p50))} |`)
  }
}
console.log('\nscript: the change of a frame, or the event handlers of an action. wait: from the handlers to the start of the frame. frame: style, layout and paint on the thread of the page. Electron draws and presents in other processes after that, so compare CPU % and M instr too, which are of all processes for the whole test (macOS). Instruction counts change little with the load of the machine, unlike times. p50, p95 and max are script + frame of a frame, or the whole latency of an action. long: frames over 1.5 refresh intervals, or actions over 50 ms.')
// The esbuild service would keep this process alive.
process.exit(0)
