#!/usr/bin/env node
// Loads HTML pages in headless Chrome and in omapp, and compares the rect of each element and the screenshots.
//
//   node scripts/chrome-diff.mjs <pages dir> [--chrome <chrome-headless-shell>] [--out <dir>] [--tolerance <px>] [--update]
//
// Corpora: crates/runtime/tests/page/chrome, and the pages of the render tests, which this command writes:
//   cargo build --locked -p omapp-devtools
//   OMAPP_RENDER_PAGES=<dir> cargo test --locked -p omapp-runtime --test render -- --ignored --skip interactive_
// Chrome loads a page with no doctype in standards mode, as omapp does. Both sides get the 400x268 viewport
// of the hidden render tests at device scale 2. Elements are keyed by id, or
// by a path from the nearest ancestor with an id. Pages that load more files, scroll or take input in their test
// only show their first state here. scripts/chrome-diff.expected lists the pages with rect differences and their
// count, or `skip` for pages that change with time. The script exits with 1 when a count changes. --out keeps the screenshots and a JSON report of all diffs.
import { spawn } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, relative, resolve } from 'node:path'
import { chromeVersion, decode, dump, findChrome, openChrome, pixelDiff, rectDiffs, setup } from './chrome.mjs'

const root = join(import.meta.dirname, '..')
const args = process.argv.slice(2)
const value = flag => args.includes(flag) ? args.splice(args.indexOf(flag), 2)[1] : undefined
const tolerance = Number(value('--tolerance') ?? 1)
const out = value('--out') ?? mkdtempSync(join(tmpdir(), 'chrome-diff-'))
const chrome = value('--chrome') ?? findChrome()
const update = args.includes('--update')
const dir = args.find(arg => !arg.startsWith('--')) && resolve(args.find(arg => !arg.startsWith('--')))
if (!dir || !existsSync(dir) || !chrome || !existsSync(chrome)) {
  console.error('Usage: node scripts/chrome-diff.mjs <pages dir> [--chrome <chrome-headless-shell>] [--out <dir>] [--tolerance <px>] [--update]')
  console.error(`The default Chrome is chrome-headless-shell ${chromeVersion} in ~/.cache/puppeteer.`)
  process.exit(2)
}
mkdirSync(out, { recursive: true })
const runtime = process.env.OMAPP_RUNTIME ?? join(root, `target/debug/omapp-runtime${process.platform === 'win32' ? '.exe' : ''}`)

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
if (!pages.length) throw new Error(`No HTML pages in ${dir}`)

// The rects come after fonts, images and two frames. A hidden omapp window draws frames only for capturePage(), so
// omapp waits with that, not with frames. Sample running animations at two 60 Hz frames on both sides.
const animationTime = 2 * 1000 / 60
// omapp: one runtime for all pages, as in the render harness. A crash goes on with the next page.
const omapp = {}
let index = 0
while (index < pages.length) {
  const rest = pages.slice(index)
  const main = `const { app, BrowserWindow } = __omapp; app.setActivationPolicy?.('prohibited');
    const fs = __omapp.module.createRequire()('fs');
    app.whenReady().then(async () => {
      const win = new BrowserWindow({ width: 400, height: 268, useContentSize: true, show: false, focusable: false });
      const capture = () => win.webContents.capturePage().catch(error => {
        if (error.message !== 'capturePage does not support native Liquid Glass') throw error;
        return null;
      });
      for (const [i, name] of ${JSON.stringify(rest)}.entries()) {
        console.log('START ' + name);
        const page = (async () => {
          await win.loadFile('omapp:///' + name);
          await capture();
          await capture();
          const dump = await win.webContents.executeJavaScript(${JSON.stringify(dump({ animationTime }))});
          const shot = await capture();
          if (!shot) return JSON.stringify({ ...JSON.parse(dump), captureError: 'Cannot capture native Liquid Glass' });
          fs.writeFileSync(${JSON.stringify(out)} + '/' + name.replaceAll('/', '__') + '.omapp.png', shot.toPNG());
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
  const child = spawn(runtime, ['--bundle-fd=0'], { stdio: ['pipe', 'pipe', 'inherit'], env: { OMAPP_FORCE_DEVICE_SCALE_FACTOR: '2', ...process.env } })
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

const viewport = Object.values(omapp).find(dump => dump.viewport)?.viewport ?? [400, 268, 2]
const { page, load, close } = await openChrome(chrome, undefined, viewport[2])
await setup(page, viewport)
const results = {}
for (const name of pages) {
  // omapp has no quirks mode, so Chrome gets a page with no doctype in standards mode too, from a copy beside it.
  const source = readFileSync(join(dir, name), 'latin1'), quirks = !/^\s*<!doctype/i.test(source)
  const file = quirks ? join(dir, name.replace(/[^/]+$/, base => `.std-${base}`)) : join(dir, name)
  if (quirks) writeFileSync(file, `<!doctype html>${source}`, 'latin1')
  await load(`file://${file}`)
  const result = await page('Runtime.evaluate', { expression: dump({ frames: true, animationTime }), awaitPromise: true, returnByValue: true }).catch(error => ({ result: { value: JSON.stringify({ error: String(error) }) } }))
  if (quirks) rmSync(file)
  const shot = await page('Page.captureScreenshot', { format: 'png' })
  writeFileSync(join(out, `${name.replaceAll('/', '__')}.chrome.png`), Buffer.from(shot.data, 'base64'))
  results[name] = JSON.parse(result.result.value ?? '{"error":"no result"}')
}
await close()

const report = {}
let same = 0
for (const name of pages) {
  const ours = omapp[name], theirs = results[name]
  if (ours.error || theirs.error) {
    report[name] = { error: ours.error ?? `chrome: ${theirs.error}` }
    continue
  }
  const diffs = rectDiffs(theirs, ours, tolerance)
  const png = side => { const path = join(out, `${name.replaceAll('/', '__')}.${side}.png`); return existsSync(path) ? decode(readFileSync(path)) : null }
  const pixels = ours.captureError ? null : pixelDiff(png('omapp'), png('chrome'))
  if (!diffs.length) same++
  if (diffs.length || pixels || ours.captureError) report[name] = { rects: Object.keys(theirs.rects).length, diffs, pixels, captureError: ours.captureError }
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
