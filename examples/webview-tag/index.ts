const port = new URLSearchParams(location.search).get('port')
const views = [...document.querySelectorAll('webview')]
const shown = () => views.find(view => !view.hidden)!
const get = (id: string) => document.getElementById(id)!
const log = document.querySelector('pre')!

const write = (...values: unknown[]) => {
  log.textContent += values.map(value => typeof value === 'string' ? value : JSON.stringify(value)).join(' ') + '\n'
  log.scrollTop = log.scrollHeight
}

for (const view of views) {
  view.addEventListener('did-navigate', event => write(view.id, 'did-navigate', event.url))
  view.addEventListener('did-redirect-navigation', event => write(view.id, 'did-redirect-navigation', event.url))
  view.addEventListener('page-title-updated', event => write(view.id, 'page-title-updated', event.title))
  view.addEventListener('ipc-message', event => write(view.id, event.channel, event.args))
  view.addEventListener('found-in-page', event => write(view.id, 'found-in-page', event.result))
}
views[0].src = `http://127.0.0.1:${port}/`
views[1].src = `http://127.0.0.1:${port}/two`

get('menu').onclick = () => { document.querySelector('menu')!.toggleAttribute('hidden') }
get('tab').onclick = () => { for (const view of views) view.hidden = !view.hidden }
get('back').onclick = () => { if (shown().canGoBack()) shown().goBack() }
get('ping').onclick = () => { shown().send('ping', Date.now() % 1000) }
get('find').oninput = event => {
  const text = (event.target as HTMLInputElement).value
  if (text) shown().findInPage(text)
  else shown().stopFindInPage('clearSelection')
}
