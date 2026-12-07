import { ipcRenderer } from 'omapp'

export function greet(name: string) {
  return ipcRenderer.invoke('greet', name)
}
