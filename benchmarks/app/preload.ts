import { contextBridge, ipcRenderer } from 'electron'

contextBridge.exposeInMainWorld('bench', {
  config: ipcRenderer.sendSync('bench:config'),
  // Real input: the event goes to the window, not to the page.
  input: (event: object) => ipcRenderer.invoke('bench:input', event),
  resize: (width: number, height: number) => ipcRenderer.invoke('bench:resize', width, height),
  report: (line: object) => ipcRenderer.invoke('bench:report', line),
})
