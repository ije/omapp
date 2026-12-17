import { BrowserWindow, shell, type AppModule } from 'omapp'

function createWindow() {
  const window = new BrowserWindow({ width: 860, height: 640 })
  window.webContents.setWindowOpenHandler(({ url }) => {
    if (url.startsWith('https://')) shell.openExternal(url)
    return { action: 'deny' }
  })
  window.loadFile(import.meta.resolve('./index.html'))
}

export default {
  ready: createWindow,
  activate(app) {
    if (!app.hasWindows) createWindow()
  },
  windowClose(app) {
    if (!app.hasWindows && app.platform !== 'darwin') app.quit()
  },
} satisfies AppModule
