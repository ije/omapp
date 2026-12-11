#!/usr/bin/env node
// Loads HTML pages in headless Chrome and in omapp, and compares the rect of each element and the screenshots.
//
//   node scripts/chrome-diff.mjs <pages dir> [--chrome <chrome-headless-shell>] [--out <dir>] [--tolerance <px>] [--update]
//
// Corpora: crates/runtime/tests/page/chrome, and the pages of the render tests, which this command writes:
//   OMAPP_RENDER_PAGES=<dir> cargo test -p omapp-runtime --test render -- --ignored
// Chrome loads a page with no doctype in standards mode, as omapp does. Both sides get the viewport of a hidden 400x300 omapp window, as in the render tests. Elements are keyed by id, or
// by a path from the nearest ancestor with an id. Pages that load more files, scroll or take input in their test
// only show their first state here. scripts/chrome-diff.expected lists the pages with rect differences and their
// count, or `skip` for pages that change with time. The script exits with 1 when a count changes. --out keeps the screenshots and a JSON report of all diffs.
import { spawn } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { homedir, tmpdir } from 'node:os'
import { join, relative, resolve } from 'node:path'
import { inflateSync } from 'node:zlib'

const root = join(import.meta.dirname, '..')
const args = process.argv.slice(2)
const value = flag => args.includes(flag) ? args.splice(args.indexOf(flag), 2)[1] : undefined
const tolerance = Number(value('--tolerance') ?? 1)
const out = value('--out') ?? mkdtempSync(join(tmpdir(), 'chrome-diff-'))
// The Chrome for Testing build nearest to the Chrome 156 of Electron 45, which the CSS work checks against:
//   npx @puppeteer/browsers install chrome-headless-shell@156.0.8078.80 --path ~/.cache/puppeteer
const version = '156.0.8078.80'
const chrome = value('--chrome') ?? (() => {
  const base = join(homedir(), `.cache/puppeteer/chrome-headless-shell/mac_arm-${version}`)
  return existsSync(base) && join(base, 'chrome-headless-shell-mac-arm64/chrome-headless-shell')
})()
const update = args.includes('--update')
const dir = args.find(arg => !arg.startsWith('--')) && resolve(args.find(arg => !arg.startsWith('--')))
if (!dir || !existsSync(dir) || !chrome || !existsSync(chrome)) {
  console.error('Usage: node scripts/chrome-diff.mjs <pages dir> [--chrome <chrome-headless-shell>] [--out <dir>] [--tolerance <px>] [--update]')
  console.error(`The default Chrome is chrome-headless-shell ${version} in ~/.cache/puppeteer.`)
  process.exit(2)
}
mkdirSync(out, { recursive: true })
const runtime = process.env.OMAPP_RUNTIME ?? join(root, 'target/debug/omapp-runtime')

const files = []
const walk = folder => {
  for (const entry of readdirSync(folder, { withFileTypes: true })) {
    const path = join(folder, entry.name)
    if (entry.isDirectory()) walk(path)
    else files.push(relative(dir, path))
  }
}
walk(dir)
files.sort()
const pages = files.filter(name => name.endsWith('.html'))

// Rects of the elements in body, after fonts, images and two frames. `w` is the keys of the `.w [id]` elements that the
// render tests check. A hidden omapp window draws frames only for capturePage(), so omapp waits with that.
const dump = frames => `(async () => {
  await document.fonts.ready;
  await Promise.all([...document.images].map(img => img.decode().catch(() => {})));
  ${frames ? 'await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));' : ''}
  const rects = {}, checked = [];
  const key = el => {
    if (el.id) return '#' + el.id;
    const parent = el.parentElement;
    if (!parent || parent === document.documentElement) return el.localName;
    return key(parent) + '>' + el.localName + ':' + [...parent.children].indexOf(el);
  };
  for (const el of document.body ? [document.body, ...document.body.querySelectorAll('*')] : []) {
    if (el.closest('script,style,template,svg *') || el.localName === 'script' || el.localName === 'style') continue;
    const box = el.getBoundingClientRect(), name = key(el);
    rects[name] = [box.x, box.y, box.width, box.height].map(v => Math.round(v * 100) / 100);
    if (el.id && el.closest('.w')) checked.push(name);
  }
  return JSON.stringify({ viewport: [innerWidth, innerHeight, devicePixelRatio], rects, checked });
})()`

// omapp: one runtime for all pages, as in the render harness. A crash goes on with the next page.
const omapp = {}
let index = 0
while (index < pages.length) {
  const rest = pages.slice(index)
  const main = `const { app, BrowserWindow } = __omapp; app.setActivationPolicy('prohibited');
    const fs = __omapp.module.createRequire()('fs');
    app.whenReady().then(async () => {
      const win = new BrowserWindow({ width: 400, height: 300, show: false, focusable: false });
      for (const [i, name] of ${JSON.stringify(rest)}.entries()) {
        console.log('START ' + name);
        const page = (async () => {
          await win.loadFile('omapp:///' + name);
          await win.webContents.capturePage();
          await win.webContents.capturePage();
          const dump = await win.webContents.executeJavaScript(${JSON.stringify(dump(false))});
          fs.writeFileSync(${JSON.stringify(out)} + '/' + name.replaceAll('/', '__') + '.omapp.png', (await win.webContents.capturePage()).toPNG());
          return dump;
        })();
        const dump = await Promise.race([page, new Promise(resolve => setTimeout(() => resolve(null), 15000))]).catch(error => JSON.stringify({ error: String(error) }));
        console.log('PAGE ' + JSON.stringify([name, dump ?? JSON.stringify({ error: 'timeout' })]));
      }
      app.quit();
    });`
  const bundle = {
    files: [['app.js', `$omappDefine(${JSON.stringify({ id: 0, imports: [], exports: [], stars: [], code: main })});`], ...files.map(name => [name, readFileSync(join(dir, name), 'utf8')])],
    pages: []
  }
  const child = spawn(runtime, ['--bundle-fd=0'], { stdio: ['pipe', 'pipe', 'inherit'] })
  child.stdin.end(JSON.stringify(bundle))
  let text = '', started
  child.stdout.on('data', data => {
    text += data
    let line
    while ((line = text.indexOf('\n')) >= 0) {
      const row = text.slice(0, line)
      text = text.slice(line + 1)
      if (row.startsWith('START ')) started = row.slice(6)
      if (row.startsWith('PAGE ')) {
        const [name, dump] = JSON.parse(row.slice(5))
        omapp[name] = JSON.parse(dump)
        index++
      }
    }
  })
  await new Promise(resolve => child.on('close', resolve))
  if (index < pages.length && pages[index] === started) omapp[pages[index++]] = { error: 'crash' }
  else if (index < pages.length && !started) throw new Error('omapp did not start')
}

// Chrome over the DevTools protocol.
const profile = mkdtempSync(join(tmpdir(), 'chrome-diff-profile-'))
const browser = spawn(chrome, ['--remote-debugging-port=0', `--user-data-dir=${profile}`, '--allow-file-access-from-files', '--force-color-profile=srgb', 'about:blank'], { stdio: ['ignore', 'ignore', 'pipe'] })
const endpoint = await new Promise((resolve, reject) => {
  let log = ''
  browser.stderr.on('data', data => {
    log += data
    const match = /DevTools listening on (ws:\S+)/.exec(log)
    if (match) resolve(match[1])
  })
  browser.on('close', () => reject(new Error(`Chrome ended: ${log}`)))
})
const socket = new WebSocket(endpoint)
await new Promise(resolve => socket.addEventListener('open', resolve, { once: true }))
let id = 0
const waiting = new Map(), listeners = new Set()
socket.addEventListener('message', event => {
  const message = JSON.parse(event.data)
  if (message.id) waiting.get(message.id)?.(message)
  else for (const listener of listeners) listener(message)
})
const send = (method, params = {}, sessionId) => new Promise((resolve, reject) => {
  waiting.set(++id, message => (message.error ? reject(new Error(`${method}: ${message.error.message}`)) : resolve(message.result)))
  socket.send(JSON.stringify({ id, method, params, sessionId }))
})
const { targetId } = await send('Target.createTarget', { url: 'about:blank' })
const { sessionId } = await send('Target.attachToTarget', { targetId, flatten: true })
const page = (method, params) => send(method, params, sessionId)
await page('Page.enable')
const viewport = Object.values(omapp).find(dump => dump.viewport)?.viewport ?? [400, 300, 1]
// The generic families of Chrome on macOS, and the system font as the default font, as in omapp. Chrome for Testing
// has no default font settings.
await page('Page.setFontFamilies', { fontFamilies: { standard: 'system-ui', serif: 'Times', sansSerif: 'Helvetica' } })
await page('Emulation.setDeviceMetricsOverride', { width: viewport[0], height: viewport[1], deviceScaleFactor: viewport[2], mobile: false })
const results = {}
for (const name of pages) {
  const loaded = new Promise(resolve => {
    const listener = message => message.method === 'Page.loadEventFired' && message.sessionId === sessionId && (listeners.delete(listener), resolve())
    listeners.add(listener)
  })
  // omapp has no quirks mode, so Chrome gets a page with no doctype in standards mode too, from a copy beside it.
  const source = readFileSync(join(dir, name), 'latin1'), quirks = !/^\s*<!doctype/i.test(source)
  const file = quirks ? join(dir, name.replace(/[^/]+$/, base => `.std-${base}`)) : join(dir, name)
  if (quirks) writeFileSync(file, `<!doctype html>${source}`, 'latin1')
  await page('Page.navigate', { url: `file://${file}` })
  await Promise.race([loaded, new Promise(resolve => setTimeout(resolve, 10000))])
  const result = await page('Runtime.evaluate', { expression: dump(true), awaitPromise: true, returnByValue: true }).catch(error => ({ result: { value: JSON.stringify({ error: String(error) }) } }))
  if (quirks) rmSync(file)
  const shot = await page('Page.captureScreenshot', { format: 'png' })
  writeFileSync(join(out, `${name.replaceAll('/', '__')}.chrome.png`), Buffer.from(shot.data, 'base64'))
  results[name] = JSON.parse(result.result.value ?? '{"error":"no result"}')
}
socket.close()
browser.kill()

// 8-bit RGB or RGBA PNG, not interlaced: the two encoders write these.
const decode = path => {
  if (!existsSync(path)) return null
  const buf = readFileSync(path), parts = []
  let width, height, channels
  for (let i = 8; i < buf.length;) {
    const length = buf.readUInt32BE(i), type = buf.toString('latin1', i + 4, i + 8)
    if (type === 'IHDR') (width = buf.readUInt32BE(i + 8)), (height = buf.readUInt32BE(i + 12)), (channels = { 2: 3, 6: 4 }[buf[i + 17]])
    if (type === 'IDAT') parts.push(buf.subarray(i + 8, i + 8 + length))
    i += length + 12
  }
  if (!channels || buf[24] !== 8) return null
  const raw = inflateSync(Buffer.concat(parts)), stride = width * channels, data = Buffer.alloc(stride * height)
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (stride + 1)], line = raw.subarray(y * (stride + 1) + 1, (y + 1) * (stride + 1))
    for (let x = 0; x < stride; x++) {
      const a = x >= channels ? data[y * stride + x - channels] : 0, b = y ? data[(y - 1) * stride + x] : 0
      const c = x >= channels && y ? data[(y - 1) * stride + x - channels] : 0
      const p = a + b - c, pa = Math.abs(p - a), pb = Math.abs(p - b), pc = Math.abs(p - c)
      const predict = [0, a, b, (a + b) >> 1, pa <= pb && pa <= pc ? a : pb <= pc ? b : c][filter]
      data[y * stride + x] = line[x] + predict
    }
  }
  return { width, height, channels, data }
}

const report = {}
let same = 0
for (const name of pages) {
  const ours = omapp[name], theirs = results[name]
  if (ours.error || theirs.error) {
    report[name] = { error: ours.error ?? `chrome: ${theirs.error}` }
    continue
  }
  const diffs = []
  for (const [key, rect] of Object.entries(theirs.rects)) {
    const mine = ours.rects[key]
    if (!mine) diffs.push([key, rect, null])
    else if (rect.some((v, i) => Math.abs(v - mine[i]) > tolerance)) diffs.push([key, rect, mine, theirs.checked.includes(key)])
  }
  const [a, b] = [decode(join(out, `${name.replaceAll('/', '__')}.omapp.png`)), decode(join(out, `${name.replaceAll('/', '__')}.chrome.png`))]
  let pixels = null
  if (a && b && a.width === b.width && a.height === b.height) {
    let count = 0
    for (let i = 0, j = 0; i < a.data.length; i += a.channels, j += b.channels)
      if (Math.abs(a.data[i] - b.data[j]) > 32 || Math.abs(a.data[i + 1] - b.data[j + 1]) > 32 || Math.abs(a.data[i + 2] - b.data[j + 2]) > 32) count++
    pixels = Math.round((count / (a.width * a.height)) * 10000) / 100
  }
  if (diffs.length) report[name] = { rects: Object.keys(theirs.rects).length, diffs, pixels }
  else same++
  if (!diffs.length && pixels) report[name] = { rects: Object.keys(theirs.rects).length, diffs, pixels }
}
writeFileSync(join(out, 'report.json'), JSON.stringify(report, null, 1))

const counts = Object.fromEntries(Object.entries(report).filter(([, entry]) => entry.error || entry.diffs.length).map(([name, entry]) => [name, entry.error ? 'error' : String(entry.diffs.length)]))
const errors = Object.values(report).filter(entry => entry.error).length
console.log(`${pages.length} pages: ${same} with the same rects, ${Object.keys(counts).length - errors} with rect differences, ${errors} errors. Screenshots and report.json: ${out}`)
const expectedFile = join(root, 'scripts/chrome-diff.expected')
const lines = existsSync(expectedFile) ? readFileSync(expectedFile, 'utf8').split('\n').filter(Boolean) : []
const expected = new Map(lines.map(line => line.split(' ')))
if (update) {
  for (const name of pages) if (expected.get(name) !== 'skip') expected.delete(name)
  for (const [name, count] of Object.entries(counts)) if (expected.get(name) !== 'skip') expected.set(name, count)
  writeFileSync(expectedFile, [...expected].sort().map(entry => entry.join(' ')).join('\n') + '\n')
  process.exit(0)
}
let changed = 0
for (const name of pages) {
  if (expected.get(name) !== 'skip' && expected.get(name) !== counts[name]) {
    changed++
    console.log(`${name}: expected ${expected.get(name) ?? 'no'} rect differences, got ${counts[name] ?? 'none'}`)
  }
}
process.exit(changed ? 1 : 0)
