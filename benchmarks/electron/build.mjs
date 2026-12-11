// Builds the Electron twins of examples/ui-sink and examples/diffshub, then packages them.
import { build as vite } from 'vite'
import tailwind from '@tailwindcss/vite'
import { build as esbuild } from 'esbuild'
import { packager } from '@electron/packager'
import fs from 'node:fs'
import path from 'node:path'

const here = import.meta.dirname
const examples = path.resolve(here, '../../examples')
const electron = JSON.parse(fs.readFileSync(path.join(here, 'node_modules/electron/package.json'), 'utf8')).version
const apps = {
  'ui-sink': { width: 1280, height: 900, title: 'UI Sink' },
  diffshub: { width: 1280, height: 820, title: 'DiffsHub', preload: true },
}

for (const [name, { width, height, title, preload }] of Object.entries(apps)) {
  // Copy the example so that tailwindcss of this folder resolves. Its own node_modules stay linked.
  const source = path.join(examples, name)
  const root = path.join(here, 'dist', 'src', name)
  const out = path.join(here, 'dist', name, 'app')
  fs.rmSync(path.join(here, 'dist', name), { recursive: true, force: true })
  fs.rmSync(root, { recursive: true, force: true })
  fs.cpSync(source, root, { recursive: true, filter: (file) => !/[\\/](node_modules|dist)$/.test(file) })
  fs.symlinkSync(path.join(source, 'node_modules'), path.join(root, 'node_modules'))
  await vite({
    root,
    base: '/',
    configFile: false,
    logLevel: 'warn',
    plugins: [
      tailwind(),
      // omapp build takes the preload script out of the page. Electron gets it from webPreferences.
      { name: 'preload', transformIndexHtml: { order: 'pre', handler: (html) => html.replace(/<script type="preload"[^>]*><\/script>\s*/, '') } },
    ],
    resolve: { alias: [{ find: /^shiki(\/.*)?$/, replacement: path.join(root, 'shiki.ts') }] },
    oxc: { jsx: { runtime: 'automatic' } },
    build: { outDir: path.join(out, 'page'), emptyOutDir: true, minify: true, assetsInlineLimit: 0 },
  })
  if (preload)
    await esbuild({
      entryPoints: [path.join(root, 'preload.ts')],
      outfile: path.join(out, 'preload.js'),
      bundle: true, minify: true, platform: 'node', format: 'cjs', external: ['electron'],
      alias: { omapp: 'electron' },
    })
  fs.writeFileSync(path.join(out, 'main.js'), `
const { app, BrowserWindow, protocol, net, ipcMain, shell } = require('electron')
const path = require('node:path'), url = require('node:url')
protocol.registerSchemesAsPrivileged([{ scheme: 'app', privileges: { standard: true, secure: true, supportFetchAPI: true, corsEnabled: true } }])
const page = path.join(__dirname, 'page')
function createWindow() {
  const window = new BrowserWindow({ width: ${width}, height: ${height}, useContentSize: true, title: ${JSON.stringify(title)}${preload ? `,
    webPreferences: { preload: path.join(__dirname, 'preload.js'), sandbox: false }` : ''} })
  window.loadURL('app://bench/')
}
ipcMain.on('open-external', (_event, href) => { if (/^https?:\\/\\//.test(href)) shell.openExternal(href) })
app.whenReady().then(() => {
  protocol.handle('app', (request) => {
    const file = path.join(page, decodeURIComponent(new URL(request.url).pathname))
    const found = file.startsWith(page) && path.extname(file) && require('node:fs').existsSync(file)
    return net.fetch(url.pathToFileURL(found ? file : path.join(page, 'index.html')).href)
  })
  createWindow()
  app.on('activate', () => { if (!BrowserWindow.getAllWindows().length) createWindow() })
})
app.on('window-all-closed', () => { if (process.platform !== 'darwin') app.quit() })
`)
  fs.writeFileSync(path.join(out, 'package.json'), JSON.stringify({ name: name.replace('-', '_'), productName: title, version: '1.0.0', main: 'main.js' }))
  const [dir] = await packager({ dir: out, out: path.join(here, 'dist', name), name: name.replace('-', '_'), electronVersion: electron, overwrite: true, asar: true, quiet: true })
  console.log(name, '->', dir)
}
