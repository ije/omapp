import { contextBridge, ipcRenderer } from 'electron'

contextBridge.exposeInMainWorld('api', { greet: (from: string) => ipcRenderer.sendToHost('greet', from) })
ipcRenderer.on('ping', async (_event, value) => {
  ipcRenderer.sendToHost('pong', value, process.argv.at(-1), await ipcRenderer.invoke('versions'))
})
