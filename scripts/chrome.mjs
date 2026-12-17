// Headless Chrome over the DevTools protocol, and the compare of its rects and pixels with omapp. The Chrome diff
// runner (chrome-diff.mjs) imports it, and the devtools `compare` tool runs it with node, so this file must not
// import local files.
import { spawn } from 'node:child_process'
import { existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { homedir, tmpdir } from 'node:os'
import { join } from 'node:path'
import { inflateSync } from 'node:zlib'

// The Chrome for Testing build nearest to the Chrome 156 of Electron 45, which the CSS work checks against:
//   npx @puppeteer/browsers install chrome-headless-shell@156.0.8078.80 --path ~/.cache/puppeteer
export const chromeVersion = '156.0.8078.80'
export const findChrome = () => {
  // Chrome has no Windows arm64 headless shell: the x64 one runs there.
  const [folder, file] = process.platform === 'win32' ? ['win64', 'chrome-headless-shell-win64/chrome-headless-shell.exe'] : ['mac_arm', 'chrome-headless-shell-mac-arm64/chrome-headless-shell']
  const base = join(homedir(), `.cache/puppeteer/chrome-headless-shell/${folder}-${chromeVersion}`)
  return existsSync(base) && join(base, file)
}

// An expression that gives the rects of the elements in body, or in the element of `selector` and that element,
// after fonts, images and, with `frames`, two frames. Elements are keyed by id, or by a path from the nearest ancestor with
// an id. `checked` is the keys of the `.w [id]` elements that the render tests check, and `clip` the rect of the
// element of `selector`.
export const dump = ({ frames, selector, animationTime }) => `(async () => {
  await document.fonts.ready;
  await Promise.all([...document.images].map(img => img.decode().catch(() => {})));
  ${frames ? 'await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));' : ''}
  ${animationTime == null ? '' : `
  const trees = [document];
  for (const tree of trees) {
    for (const el of tree.querySelectorAll('*')) if (el.shadowRoot) trees.push(el.shadowRoot);
    for (const animation of tree.getAnimations()) {
      if (animation.timeline !== document.timeline || animation.playState !== 'running') continue;
      animation.pause();
      animation.currentTime = ${animationTime};
    }
  }`}
  const rects = {}, checked = [], selector = ${JSON.stringify(selector ?? null)};
  const key = el => {
    if (el.id) return '#' + el.id;
    const parent = el.parentElement;
    if (!parent || parent === document.documentElement) return el.localName;
    return key(parent) + '>' + el.localName + ':' + [...parent.children].indexOf(el);
  };
  const root = selector ? document.querySelector(selector) : document.body;
  if (selector && !root) return JSON.stringify({ error: 'No element matches ' + selector });
  for (const el of root ? [root, ...root.querySelectorAll('*')] : []) {
    if (el.closest('script,style,template,svg *') || el.localName === 'script' || el.localName === 'style') continue;
    const box = el.getBoundingClientRect(), name = key(el);
    rects[name] = [box.x, box.y, box.width, box.height].map(v => Math.round(v * 100) / 100);
    if (el.id && el.closest('.w')) checked.push(name);
  }
  const box = root?.getBoundingClientRect();
  return JSON.stringify({ viewport: [innerWidth, innerHeight, devicePixelRatio], rects, checked, clip: box && [box.x, box.y, box.width, box.height] });
})()`

// The page as it shows now, for Chrome: its scripts do not run, and the rules of all its style sheets are in one
// style element at the end of head, as Chrome cannot load the files of the app.
export const snapshot = `(() => {
  const page = document.documentElement.cloneNode(true), sheets = [...document.styleSheets, ...document.adoptedStyleSheets];
  for (const script of page.querySelectorAll('script')) script.type = 'text/omapp-off';
  const style = document.createElement('style');
  style.textContent = sheets.map(sheet => { try { return [...sheet.cssRules].map(rule => rule.cssText).join('\\n') } catch { return '' } }).join('\\n');
  (page.querySelector('head') ?? page).append(style);
  const base = document.createElement('base');
  base.href = location.href;
  page.querySelector('head')?.prepend(base);
  return '<!doctype html>' + page.outerHTML;
})()`

// Rejects when `promise` takes more than `timeout` ms.
const within = (promise, timeout, what) => {
  let timer
  const late = new Promise((_, reject) => { timer = setTimeout(() => reject(new Error(`${what} took more than ${timeout / 1000} s`)), timeout) })
  return Promise.race([promise, late]).finally(() => clearTimeout(timer))
}

// Starts Chrome with one page. `page(method, params)` sends to the page, and `load(url)` waits for its load event.
// Each step fails after `timeout` ms. Chrome lays out at the device scale of its flag: an emulated scale only scales
// the pixels, and keeps the layout of scale 1.
export const openChrome = async (chrome, timeout = 60000, scale = 1) => {
  const profile = mkdtempSync(join(tmpdir(), 'chrome-diff-profile-'))
  // macOS uses its own scrollbar preference. The shell counts its value as the one allowed startup page.
  const scrollbars = process.platform === 'darwin' ? ['-AppleShowScrollBars', 'WhenScrolling'] : ['--enable-features=OverlayScrollbar', 'about:blank']
  const browser = spawn(chrome, ['--remote-debugging-port=0', `--user-data-dir=${profile}`, '--allow-file-access-from-files', '--force-color-profile=srgb', `--force-device-scale-factor=${scale}`, ...scrollbars], { stdio: ['ignore', 'ignore', 'pipe'] })
  const fail = () => { browser.kill('SIGKILL'); rmSync(profile, { recursive: true, force: true }) }
  const endpoint = await within(new Promise((resolve, reject) => {
    let log = ''
    browser.stderr.on('data', data => {
      log += data
      const match = /DevTools listening on (ws:\S+)/.exec(log)
      if (match) resolve(match[1])
    })
    browser.on('error', reject)
    browser.on('close', () => reject(new Error(`Chrome ended: ${log}`)))
  }), timeout, 'The start of Chrome').catch(error => { fail(); throw error })
  const socket = new WebSocket(endpoint)
  await within(new Promise((resolve, reject) => {
    socket.addEventListener('open', resolve, { once: true })
    socket.addEventListener('error', () => reject(new Error(`Cannot connect to Chrome at ${endpoint}`)), { once: true })
  }), timeout, 'The connection to Chrome').catch(error => { fail(); throw error })
  let id = 0
  const waiting = new Map(), listeners = new Set()
  socket.addEventListener('message', event => {
    const message = JSON.parse(event.data)
    if (message.id) waiting.get(message.id)?.(message)
    else for (const listener of listeners) listener(message)
  })
  const send = (method, params = {}, sessionId) => within(new Promise((resolve, reject) => {
    waiting.set(++id, message => (message.error ? reject(new Error(`${method}: ${message.error.message}`)) : resolve(message.result)))
    socket.send(JSON.stringify({ id, method, params, sessionId }))
  }), timeout, `Chrome's answer to ${method}`)
  const start = async () => {
    const { product } = await send('Browser.getVersion')
    const { targetId } = await send('Target.createTarget', { url: 'about:blank' })
    const { sessionId } = await send('Target.attachToTarget', { targetId, flatten: true })
    await send('Page.enable', {}, sessionId)
    return { product, sessionId }
  }
  const { product, sessionId } = await start().catch(error => { socket.close(); fail(); throw error })
  const page = (method, params) => send(method, params, sessionId)
  const load = async url => {
    const loaded = new Promise(resolve => {
      const listener = message => message.method === 'Page.loadEventFired' && message.sessionId === sessionId && (listeners.delete(listener), resolve())
      listeners.add(listener)
    })
    await page('Page.navigate', { url })
    await Promise.race([loaded, new Promise(resolve => setTimeout(resolve, 10000))])
  }
  const close = async () => {
    socket.close()
    const ended = new Promise(resolve => browser.once('exit', resolve))
    browser.kill()
    await within(ended, 5000, 'The exit of Chrome').catch(() => browser.kill('SIGKILL'))
    rmSync(profile, { recursive: true, force: true })
  }
  return { product, page, load, close }
}

// The viewport of omapp, and the generic families of Chrome on macOS with the system font as the default font, as
// in omapp. Chrome for Testing has no default font settings. Windows has neither face, and keeps Chrome's families.
export const setup = async (page, [width, height, scale]) => {
  if (process.platform !== 'win32') await page('Page.setFontFamilies', { fontFamilies: { standard: 'system-ui', serif: 'Times', sansSerif: 'Helvetica' } })
  await page('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: scale, mobile: false })
}

// 8-bit RGB or RGBA PNG, not interlaced: the encoders of omapp and Chrome write these.
export const decode = buf => {
  if (!buf) return null
  const parts = []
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

// The percent of pixels where a channel differs by more than 32, or null for images of other sizes.
export const pixelDiff = (a, b) => {
  if (!a || !b || a.width !== b.width || a.height !== b.height) return null
  let count = 0
  for (let i = 0, j = 0; i < a.data.length; i += a.channels, j += b.channels)
    if (Math.abs(a.data[i] - b.data[j]) > 32 || Math.abs(a.data[i + 1] - b.data[j + 1]) > 32 || Math.abs(a.data[i + 2] - b.data[j + 2]) > 32) count++
  return Math.round((count / (a.width * a.height)) * 10000) / 100
}

// The elements of Chrome whose rect omapp has not, or has off by more than `tolerance`: [key, chrome, omapp, checked].
export const rectDiffs = (theirs, ours, tolerance) => {
  const diffs = []
  for (const [key, rect] of Object.entries(theirs.rects)) {
    const mine = ours.rects[key]
    if (!mine) diffs.push([key, rect, null])
    else if (rect.some((v, i) => Math.abs(v - mine[i]) > tolerance)) diffs.push([key, rect, mine, theirs.checked.includes(key)])
  }
  return diffs
}

// The devtools `compare` tool: the page of `window` of the devtools server at `server`, or the element of `selector`,
// in omapp and in Chrome. Gives the rect differences, the pixels that differ, and Chrome's PNG.
export const compare = async ({ server, window, selector, tolerance = 1, chrome, timeout = 60000 }) => {
  const found = chrome ?? findChrome()
  if (!found || !existsSync(found)) throw new Error(`${chrome ? `No Chrome at ${chrome}` : `No chrome-headless-shell ${chromeVersion} in ~/.cache/puppeteer`}. Install it with: npx @puppeteer/browsers install chrome-headless-shell@${chromeVersion} --path ~/.cache/puppeteer`)
  const tool = async (name, args) => {
    const body = JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } })
    const response = await fetch(server, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body, signal: AbortSignal.timeout(timeout) })
    if (!response.ok) throw new Error(`${name}: ${await response.text()}`)
    const { result, error } = await response.json()
    if (error || result.isError) throw new Error(`${name}: ${error?.message ?? result.content[0].text}`)
    return result.content[0]
  }
  const evaluate = async expression => (await tool('evaluate', { window, expression })).text
  const ours = JSON.parse(await evaluate(dump({ selector })))
  if (ours.error) throw new Error(ours.error)
  const html = await evaluate(snapshot)
  const mine = Buffer.from((await tool('screenshot', { window, selector, device_pixels: true })).data, 'base64')
  const folder = mkdtempSync(join(tmpdir(), 'omapp-compare-')), file = join(folder, 'page.html')
  writeFileSync(file, html)
  const { product, page, load, close } = await openChrome(found, timeout, ours.viewport[2])
  try {
    await setup(page, ours.viewport)
    await load(`file://${file}`)
    const theirs = JSON.parse((await page('Runtime.evaluate', { expression: dump({ frames: true, selector }), awaitPromise: true, returnByValue: true })).result.value)
    if (theirs.error) throw new Error(`Chrome: ${theirs.error}`)
    const [x, y, width, height] = theirs.clip ?? [0, 0, 0, 0]
    const clip = selector ? { clip: { x, y, width: Math.max(width, 1), height: Math.max(height, 1), scale: 1 } } : {}
    const shot = Buffer.from((await page('Page.captureScreenshot', { format: 'png', ...clip })).data, 'base64')
    const [a, b] = [decode(mine), decode(shot)]
    return { chrome: product, boxes: Object.keys(theirs.rects).length, diffs: rectDiffs(theirs, ours, tolerance), pixels: pixelDiff(a, b), sizes: [a && [a.width, a.height], b && [b.width, b.height]], png: shot.toString('base64') }
  } finally {
    await close()
    rmSync(folder, { recursive: true, force: true })
  }
}
