// Records the order of app, window and IPC events, for scripts/api-diff.mjs. Load and IPC events run at the same
// time, so each has its own list.
const { app, BrowserWindow, ipcMain } = require('electron')
const { writeFileSync } = require('node:fs')
const path = require('node:path')
const lists = { app: [], ipc: [] }
const note = (list, name) => lists[list].push(name)
for (const name of ['will-finish-launching', 'ready', 'browser-window-created', 'web-contents-created', 'before-quit', 'will-quit', 'quit'])
  app.on(name, () => note('app', 'app:' + name))
app.on('window-all-closed', () => {
  note('app', 'app:window-all-closed')
  app.quit()
})
app.on('quit', () => writeFileSync(process.env.API_WALK_OUT, JSON.stringify(lists)))
app.whenReady().then(() => {
  note('app', 'whenReady')
  ipcMain.on('send', (_, value) => note('ipc', 'ipcMain:send:' + value))
  ipcMain.handle('invoke', (_, value) => (note('ipc', 'ipcMain:invoke:' + value), value + 1))
  ipcMain.on('sync', event => {
    note('ipc', 'ipcMain:sync')
    event.returnValue = 'ok'
  })
  const win = new BrowserWindow({ show: false, webPreferences: { preload: path.join(__dirname, 'preload.cjs') } })
  for (const name of ['ready-to-show', 'show', 'close', 'closed']) win.on(name, () => note('app', 'win:' + name))
  for (const name of ['did-start-loading', 'did-start-navigation', 'did-navigate', 'page-title-updated', 'dom-ready', 'did-frame-finish-load', 'did-finish-load', 'did-stop-loading', 'destroyed'])
    win.webContents.on(name, () => note('app', 'webContents:' + name))
  win.webContents.on('ipc-message', (_, channel) => note('ipc', 'webContents:ipc-message:' + channel))
  win.webContents.on('ipc-message-sync', (_, channel) => note('ipc', 'webContents:ipc-message-sync:' + channel))
  win.webContents.ipc.on('send', (_, value) => note('ipc', 'webContents.ipc:send:' + value))
  win.once('ready-to-show', () => win.show())
  let waits = 3
  const close = () => --waits || setImmediate(() => win.close())
  win.once('show', close)
  ipcMain.once('done', close)
  win.loadFile(path.join(__dirname, 'index.html')).then(() => (note('app', 'loadFile resolved'), close()))
})
