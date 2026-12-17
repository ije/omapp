import { ipcRenderer } from 'omapp'

export function openExternal(url: string) {
  ipcRenderer.send('open-external', url)
}
