import { ipcRenderer } from 'omapp'

export function greet(name: string) {
  return ipcRenderer.invoke('greet', name)
}

export function onOpened(callback: (paths: string[]) => void) {
  ipcRenderer.on('opened', (_event, paths: string[]) => callback(paths))
}
