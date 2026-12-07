import { contextBridge, ipcRenderer } from 'omapp'

contextBridge.exposeInMainWorld('app', {
  save: (name: string, png: string) => ipcRenderer.send('save', name, png),
})
