import { ipcRenderer } from 'omapp'

export function greet(name: string) {
  return ipcRenderer.invoke('greet', name)
}

export function onOpened(callback: (text: string) => void) {
  ipcRenderer.on('opened', (_event, text: string) => callback(text))
}

export const copy = (text: string) => ipcRenderer.send('copy', text)
export const paste = (): string => ipcRenderer.sendSync('paste')
export const openSettings = () => ipcRenderer.send('settings')
