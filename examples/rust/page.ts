import { openExternal } from './preload.ts'

for (const link of document.querySelectorAll('a')) {
  link.onclick = event => {
    event.preventDefault()
    openExternal(link.href)
  }
}
