import { app, BrowserWindow, ipcMain } from 'electron'
import http from 'node:http'
import path from 'node:path'

// The pages of the guests.
const server = http.createServer((request, response) => {
  if (request.url === '/redirect') return void response.writeHead(302, { location: '/two' }).end()
  const name = request.url === '/two' ? 'Two' : 'One'
  response.setHeader('content-type', 'text/html')
  response.end(`<title>${name}</title><body style="margin:0;padding:80px 16px;font:16px system-ui;background:${name === 'One' ? '#dbeafe' : '#dcfce7'}">
    <h1>Page ${name}</h1><p>A page of a system web view.</p><input placeholder="Type here"> <a href="${name === 'One' ? '/redirect' : '/'}">Next page</a>
    <button onclick="api.greet('button')">Send to the host</button><div style="height:1200px"></div>`)
})

ipcMain.handle('versions', () => process.versions.electron)

app.whenReady().then(() => {
  server.listen(0, '127.0.0.1', () => {
    // WEBVIEW_HIDDEN=1 keeps the window hidden, for tests with the devtools.
    const window = new BrowserWindow({ width: 900, height: 640, show: !process.env.WEBVIEW_HIDDEN, webPreferences: { webviewTag: true } })
    window.webContents.on('will-attach-webview', (event, webPreferences, params) => {
      if (!params.src?.startsWith('http://127.0.0.1:')) return event.preventDefault()
      webPreferences.preload = path.join(__dirname, 'guest.ts')
      webPreferences.additionalArguments = ['--example']
    })
    window.webContents.on('did-attach-webview', (_event, guest) => console.log('attached', guest.id, guest.getType()))
    window.loadFile('index.html', { query: { port: String((server.address() as { port: number }).port) } })
  })
})
app.on('window-all-closed', () => app.quit())
