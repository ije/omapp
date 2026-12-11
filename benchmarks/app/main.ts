// The same main script runs in omapp and in Electron.
import { app, BrowserWindow, ipcMain } from 'electron'
import fs from 'node:fs'
import path from 'node:path'

const config = {
  engine: process.versions.omapp ? `omapp ${process.versions.omapp}` : `Electron ${process.versions.electron}`,
  run: process.env.BENCH_RUN ?? '',
  quick: !!process.env.BENCH_QUICK,
  idle: Number(process.env.BENCH_IDLE ?? 0),
}
const shots = process.env.BENCH_SHOTS

app.whenReady().then(() => {
  const window = new BrowserWindow({
    width: 1440,
    height: 900,
    useContentSize: true,
    title: 'Bench',
    webPreferences: { preload: path.join(__dirname, 'preload.js') },
  })
  ipcMain.on('bench:config', (event) => { event.returnValue = config })
  ipcMain.handle('bench:input', (_event, input) => window.webContents.sendInputEvent(input))
  ipcMain.handle('bench:resize', (_event, width, height) => window.setContentSize(width, height))
  ipcMain.handle('bench:report', async (_event, line) => {
    console.log('BENCH ' + JSON.stringify(line))
    // A picture of the window after each test, to compare the rendering of the engines.
    if (shots && line.e === 'result') fs.writeFileSync(path.join(shots, line.id.replace(/[^\w]+/g, '-') + '.png'), (await window.webContents.capturePage()).toPNG())
    // The runner reads the memory and the CPU time of the processes before they go.
    if (line.e === 'done') setTimeout(() => app.quit(), 1500)
  })
  window.loadFile(path.join(__dirname, 'index.html'))
})
app.on('window-all-closed', () => app.quit())
