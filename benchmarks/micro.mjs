#!/usr/bin/env node
// Runs the micro page (benchmarks/micro: 6,115 elements, one change for each case) in omapp and in Electron, and
// prints for each case the time of style and layout for one change, the work of a frame with one change, with the
// instructions and cycles of all processes, and real input.
//
//   node benchmarks/micro.mjs [--runs 3] [--only omapp|electron] [--cases a,b] [--stages] [--no-build]
//
// omapp runs with `omapp run` and devtools, from packages/omapp-<platform>-<arch>/bin or $OMAPP. Instructions and
// cycles come from proc_pid_rusage, so they need macOS. With --stages it prints the stage split of each frame instead:
// the omapp profile and a Chrome trace. The results go to benchmarks/dist/micro.json.
import { spawn, execFileSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

const here = import.meta.dirname, page = path.join(here, 'micro'), out = path.join(here, 'dist')
const args = process.argv.slice(2)
const option = (name, fallback) => (args.includes(name) ? args[args.indexOf(name) + 1] : fallback)
const runs = Number(option('--runs', 3)), only = option('--only'), stages = args.includes('--stages')
const cases = option('--cases')?.split(',')
const target = `${process.platform}-${process.arch}`
const OMAPP = process.env.OMAPP ?? path.join(here, `../packages/omapp-${target}/bin/omapp`)
const twin = path.join(out, `Micro-${target}`, 'Micro.app/Contents/MacOS/Micro')
const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
const FRAMES = 360, SYNC = 200, TRACE_FRAMES = 240

if (process.platform !== 'darwin') throw new Error('The micro benchmark reads instructions and GPU time of macOS')
if (!args.includes('--no-build') && only !== 'omapp') {
  const { packager } = await import('@electron/packager')
  const dir = path.join(out, 'micro-twin')
  fs.rmSync(dir, { recursive: true, force: true })
  fs.mkdirSync(dir, { recursive: true })
  for (const file of ['index.html', 'bench.js']) fs.copyFileSync(path.join(page, file), path.join(dir, file))
  // The same content size as the omapp window, whose title bar is 32 px of its 900.
  fs.writeFileSync(path.join(dir, 'main.js'), `const { app, BrowserWindow } = require('electron')
app.whenReady().then(() => new BrowserWindow({ width: 1280, height: 868, useContentSize: true, title: 'micro' }).loadFile(require('node:path').join(__dirname, 'index.html')))
app.on('window-all-closed', () => app.quit())`)
  fs.writeFileSync(path.join(dir, 'package.json'), JSON.stringify({ name: 'micro', productName: 'Micro', version: '1.0.0', main: 'main.js' }))
  const electronVersion = JSON.parse(fs.readFileSync(path.join(here, 'node_modules/electron/package.json'), 'utf8')).version
  await packager({ dir, out, name: 'Micro', electronVersion, overwrite: true, asar: true, quiet: true })
}

const tree = (root) => {
  const rows = execFileSync('ps', ['-A', '-o', 'pid=,ppid=']).toString().trim().split('\n').map((l) => l.trim().split(/\s+/).map(Number))
  const pids = new Set([root])
  for (let grew = true; grew;) { grew = false; for (const [p, pp] of rows) if (pids.has(pp) && !pids.has(p)) pids.add(p), grew = true }
  return [...pids]
}
const gpuTime = (pids) => {
  const text = execFileSync('ioreg', ['-l', '-w0', '-r', '-c', 'AGXDeviceUserClient'], { maxBuffer: 1 << 26 }).toString()
  let ns = 0
  for (const block of text.split('+-o ')) {
    const owner = /IOUserClientCreator" = "pid (\d+)/.exec(block)
    if (owner && pids.includes(+owner[1])) for (const m of block.matchAll(/accumulatedGPUTime"=(\d+)/g)) ns += +m[1]
  }
  return ns / 1e6
}

// One start of an engine: all cases, then real input.
const run = async (engine) => {
  let child, evaluate, move, click, type, backspace, startStages, stopStages
  if (engine === 'omapp') {
    child = spawn(OMAPP, ['run', '--enable-devtools-mcp', '--devtools-mcp-port', '0'], { cwd: page, stdio: ['ignore', 'pipe', 'pipe'] })
    let log = '', url
    child.stdout.on('data', (d) => (log += d)); child.stderr.on('data', (d) => (log += d))
    while (!(url = /http:\/\/127\.0\.0\.1:\d+\/[0-9a-f]+/.exec(log)?.[0])) await sleep(100)
    const call = async (tool, body) => {
      const r = await fetch(`${url}/${tool}`, { method: 'POST', body: JSON.stringify({ window: 1, ...body }) })
      const t = await r.text()
      if (!r.ok) throw new Error(`${tool}: ${t}`)
      return t
    }
    evaluate = async (expr) => JSON.parse(await call('evaluate', { expression: `Promise.resolve(${expr}).then(JSON.stringify)` }))
    move = (x, y) => call('input', { action: 'move', x, y })
    click = (x, y) => call('input', { action: 'click', x, y })
    type = (text) => call('input', { action: 'type', text })
    backspace = () => call('input', { action: 'key', key: 'backspace' })
    startStages = () => call('profile', { action: 'start' })
    stopStages = async () => {
      const text = await call('profile', { action: 'stop' })
      const split = {}, counts = {}
      for (const m of (/Stages, avg\/max ms: (.*)/.exec(text)?.[1] ?? '').matchAll(/(\w+) ([\d.]+)/g)) split[m[1]] = +m[2]
      for (const m of (/Counts, sum\/avg\/max: (.*)/.exec(text)?.[1] ?? '').matchAll(/(\w+) (\d+)\/([\d.]+)\/(\d+)/g)) counts[m[1]] = +m[3]
      return { split, counts }
    }
  } else {
    const profile = path.join(out, 'micro-profile')
    fs.rmSync(path.join(profile, 'DevToolsActivePort'), { force: true })
    child = spawn(twin, ['--remote-debugging-port=0', `--user-data-dir=${profile}`], { stdio: 'ignore' })
    let port
    while (!port) { try { port = fs.readFileSync(path.join(profile, 'DevToolsActivePort'), 'utf8').split('\n')[0] } catch { await sleep(100) } }
    const open = async (url) => {
      const ws = new WebSocket(url); await new Promise((r) => (ws.onopen = r))
      let id = 0; const waits = new Map(), on = {}
      ws.onmessage = (m) => {
        const d = JSON.parse(m.data)
        if (d.id) { const w = waits.get(d.id); waits.delete(d.id); d.error ? w[1](new Error(JSON.stringify(d.error))) : w[0](d.result) } else on[d.method]?.(d.params)
      }
      return { send: (method, params = {}) => new Promise((res, rej) => { waits.set(++id, [res, rej]); ws.send(JSON.stringify({ id, method, params })) }), on }
    }
    let found
    while (!(found = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((t) => t.type === 'page'))) await sleep(100)
    const tab = await open(found.webSocketDebuggerUrl)
    const browser = await open((await (await fetch(`http://127.0.0.1:${port}/json/version`)).json()).webSocketDebuggerUrl)
    await tab.send('Emulation.setFocusEmulationEnabled', { enabled: true })
    evaluate = async (expr) => {
      const r = await tab.send('Runtime.evaluate', { expression: `Promise.resolve(${expr}).then(JSON.stringify)`, awaitPromise: true, returnByValue: true })
      if (r.exceptionDetails) throw new Error(JSON.stringify(r.exceptionDetails))
      return JSON.parse(r.result.value)
    }
    const mouse = (type, x, y) => tab.send('Input.dispatchMouseEvent', { type, x, y, button: 'left', clickCount: 1 })
    move = (x, y) => tab.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y })
    click = async (x, y) => { await mouse('mousePressed', x, y); await mouse('mouseReleased', x, y) }
    type = async (text) => { for (const c of text) { await tab.send('Input.dispatchKeyEvent', { type: 'keyDown', key: c, text: c }); await tab.send('Input.dispatchKeyEvent', { type: 'keyUp', key: c }) } }
    const key = { key: 'Backspace', code: 'Backspace', windowsVirtualKeyCode: 8, nativeVirtualKeyCode: 51 }
    backspace = async () => { await tab.send('Input.dispatchKeyEvent', { type: 'rawKeyDown', ...key }); await tab.send('Input.dispatchKeyEvent', { type: 'keyUp', ...key }) }
    let events = [], complete
    browser.on['Tracing.dataCollected'] = (p) => events.push(...p.value)
    browser.on['Tracing.tracingComplete'] = () => complete()
    startStages = () => {
      events = []
      return browser.send('Tracing.start', { traceConfig: { includedCategories: ['devtools.timeline', 'disabled-by-default-devtools.timeline', 'toplevel'] }, transferMode: 'ReportEvents' })
    }
    stopStages = async () => {
      const end = new Promise((r) => (complete = r))
      await browser.send('Tracing.end'); await end
      const split = {}
      for (const e of events) if (e.ph === 'X' && e.dur && ['UpdateLayoutTree', 'Layout', 'PrePaint', 'Paint', 'Layerize'].includes(e.name)) split[e.name] = (split[e.name] ?? 0) + e.dur / 1000 / TRACE_FRAMES
      return { split }
    }
  }
  // A covered window draws no frames, so the window comes to the front before each measure.
  const front = () => {
    for (const pid of tree(child.pid)) try { execFileSync('osascript', ['-e', `tell application "System Events" to set frontmost of (first process whose unix id is ${pid}) to true`], { stdio: 'ignore' }) } catch {}
  }
  const sample = () => {
    const pids = tree(child.pid)
    const [ns, ins, cyc] = execFileSync('python3', [path.join(here, 'rusage.py'), ...pids.map(String)]).toString().trim().split(' ').map(Number)
    return { ns, ins, cyc, gpu: gpuTime(pids) }
  }
  while (!(await evaluate('window.__ready === true').catch(() => false))) await sleep(200)
  front(); await sleep(1500)
  const spots = await evaluate('__spots()')
  const names = (await evaluate('__cases')).filter((c) => !cases || cases.includes(c) || c === 'noop')
  const result = { cases: {}, input: {} }
  for (const name of names) {
    const json = JSON.stringify(name)
    front()
    if (stages) {
      await evaluate(`__frame(${json}, 30)`)
      await startStages()
      await evaluate(`__frame(${json}, ${TRACE_FRAMES})`)
      result.cases[name] = await stopStages()
      continue
    }
    const sync = name === 'noop' || name.startsWith('paint-scroll') ? null : await evaluate(`__sync(${json}, ${SYNC})`)
    await evaluate(`__frame(${json}, 30)`)
    const a = sample(), frame = await evaluate(`__frame(${json}, ${FRAMES})`), b = sample(), n = FRAMES + 20
    result.cases[name] = { sync, work: frame.work?.median, fps: 1000 / frame.gap?.median, cpu: (b.ns - a.ns) / 1e6 / n, minstr: (b.ins - a.ins) / 1e6 / n, mcycles: (b.cyc - a.cyc) / 1e6 / n, gpu: (b.gpu - a.gpu) / n }
  }
  if (!stages) {
    // Real input: the steps and the waits are the same in both engines.
    const input = async (name, steps, body) => {
      await evaluate('__input()')
      const a = sample()
      for (let i = 0; i < steps; i++) { await body(i); await sleep(40) }
      await sleep(100)
      const b = sample()
      result.input[name] = { ...(await evaluate('__input()')), minstr: (b.ins - a.ins) / 1e6 / steps }
    }
    await evaluate('__frame("noop", 2)')
    await move(...spots.navs[0]); await sleep(200)
    await input('idle-40ms', 120, async () => {})
    await input('hover-nav', 120, (i) => move(...spots.navs[1 + (i % 23)]))
    await input('click-open-card', 80, () => click(...spots.card))
    await click(...spots.filter); await sleep(200)
    await input('type-filter', 80, (i) => (i % 6 < 3 ? type('lay'[i % 6]) : backspace()))
  }
  for (const pid of tree(child.pid).reverse()) try { process.kill(pid) } catch {}
  await sleep(1000)
  return result
}

if (/CGSSessionScreenIsLocked"?\s*=\s*Yes/.test(execFileSync('ioreg', ['-n', 'Root', '-d1']).toString())) {
  console.error('The screen is locked, so no window draws. Unlock it and run again.')
  process.exit(1)
}
const caffeinate = spawn('caffeinate', ['-d', '-u', '-w', String(process.pid)], { stdio: 'ignore' })
const load = os.loadavg()[0]
const engines = ['omapp', 'electron'].filter((engine) => !only || engine === only)
const all = Object.fromEntries(engines.map((engine) => [engine, []]))
for (let index = 0; index < runs; index++) {
  for (const engine of engines) {
    console.error(`run ${index + 1}/${runs}: ${engine}`)
    all[engine].push(await run(engine))
  }
}
fs.mkdirSync(out, { recursive: true })
fs.writeFileSync(path.join(out, 'micro.json'), JSON.stringify({ date: new Date().toISOString(), stages, runs: all }, null, 1))
caffeinate.kill()

const median = (list) => { const sorted = list.filter((v) => v != null && !Number.isNaN(v)).sort((a, b) => a - b); return sorted.length ? sorted[sorted.length >> 1] : null }
const of = (engine, pick) => median((all[engine] ?? []).map((run) => { try { return pick(run) } catch { return null } }))
const show = (value, digits = 2) => (value == null ? 'n/a' : value.toFixed(digits))
const head = (...cells) => console.log(`| ${cells.join(' | ')} |\n|${cells.map(() => '---').join('|')}|`)
const names = Object.keys(all[engines[0]][0].cases).filter((name) => name !== 'noop')
console.log(`\nomapp and Electron ${JSON.parse(fs.readFileSync(path.join(here, 'node_modules/electron/package.json'), 'utf8')).version}, commit ${execFileSync('git', ['-C', here, 'rev-parse', '--short', 'HEAD']).toString().trim()}, ${os.cpus()[0].model}, ${runs} runs, load ${load.toFixed(1)} to ${os.loadavg()[0].toFixed(1)}. Medians.\n`)
if (stages) {
  for (const engine of engines) {
    const keys = [...new Set(names.flatMap((name) => Object.keys(all[engine][0].cases[name].split)))]
    console.log(`\n${engine}, ms in each frame\n`)
    head('Case', ...keys)
    for (const name of names) console.log(`| ${name} | ${keys.map((key) => show(of(engine, (run) => run.cases[name].split[key]))).join(' | ')} |`)
  }
  process.exit(0)
}
// Frame numbers less the noop frame loop. Chrome rounds `sync` and `work` to 0.1 ms in a page.
const less = (engine, name, key) => { const v = of(engine, (run) => run.cases[name][key]), base = of(engine, (run) => run.cases.noop?.[key]); return v == null ? null : v - (base ?? 0) }
head('Case', ...engines.flatMap((e) => [`${e}: forced layout ms`, 'frame work ms', 'fps', 'M instructions', 'M cycles', 'GPU ms']))
for (const name of names) {
  const cells = engines.flatMap((e) => [show(of(e, (run) => run.cases[name].sync), 3), show(of(e, (run) => run.cases[name].work)), show(of(e, (run) => run.cases[name].fps), 0), show(less(e, name, 'minstr')), show(less(e, name, 'mcycles')), show(less(e, name, 'gpu'))])
  console.log(`| ${name} | ${cells.join(' | ')} |`)
}
console.log()
head('Input', ...engines.flatMap((e) => [`${e}: median ms`, 'p95 ms', 'M instructions per step']))
for (const name of ['hover-nav', 'click-open-card', 'type-filter']) {
  const cells = engines.flatMap((e) => [show(of(e, (run) => run.input[name].median)), show(of(e, (run) => run.input[name].p95)), show(of(e, (run) => run.input[name].minstr - run.input['idle-40ms'].minstr))])
  console.log(`| ${name} | ${cells.join(' | ')} |`)
}
console.log('\nforced layout: one change, then a read of `document.body.offsetHeight`, with no frame. frame work: from the frame callback to the first task after the frame; omapp does all of a frame there, Chrome raster and GPU work in other threads. Instructions, cycles and GPU time are of all processes, for each frame.')
process.exit(0)
