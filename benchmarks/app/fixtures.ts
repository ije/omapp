// Content of the tests. The same seed gives the same page in each engine and each run.
const words = 'layout paint frame style node text grid flex cache scroll layer glyph atlas window event input render build commit diff region damage clip offset opacity scale shadow border radius color theme token state view panel list table card badge label'.split(' ')
let seed = 7
export const reseed = () => { seed = 7 }
export const rnd = (n: number) => ((seed = (seed * 1103515245 + 12345) & 0x7fffffff) >>> 8) % n
export const phrase = (n: number) => Array.from({ length: n }, () => words[rnd(words.length)]).join(' ')

export const el = (tag: string, cls = '', text?: string | number) => {
  const node = document.createElement(tag)
  if (cls) node.className = cls
  if (text != null) node.textContent = String(text)
  return node
}
export const add = (parent: Element, cls: string, tag = 'div') => parent.appendChild(el(tag, cls))
// A box with its own scroll that fills the stage.
export const fill = (stage: Element) => add(stage, 'fill')

export const row = (i: number) => {
  const node = el('div', 'row'), state = el('span', 'state', ['ok', 'warn', 'bad'][i % 3])
  state.dataset.s = state.textContent!
  node.append(el('span', 'num', i), el('span', 'name', phrase(4)), el('span', 'owner', phrase(2)), state, el('span', 'amount', (rnd(100000) / 100).toFixed(2)))
  return node
}
export const rows = (parent: Element, count: number) => {
  const list = Array.from({ length: count }, (_, i) => row(i))
  parent.append(...list)
  return list
}
export const card = () => {
  const node = el('article', 'card'), tags = el('div', 'tags')
  for (let i = 0; i < 3; i++) tags.append(el('span', 'tag', phrase(1)))
  node.append(el('h3', '', phrase(3)), el('p', '', phrase(12)), tags)
  return node
}
export const cards = (parent: Element, count: number) => {
  const grid = add(parent, 'cards'), list = Array.from({ length: count }, card)
  grid.append(...list)
  return { grid, list }
}
export const table = (parent: Element, count: number) => {
  const body = add(add(parent, 'grid-table', 'table'), '', 'tbody')
  for (let i = 0; i < count; i++) {
    const tr = add(body, '', 'tr')
    for (const text of [i, phrase(3), phrase(2), '2026-12-' + (1 + i % 28), rnd(9000) + ' KB']) tr.append(el('td', '', text))
  }
  return body
}
export const prose = (parent: Element, count: number, length = 60) => {
  const box = add(parent, 'prose')
  for (let i = 0; i < count; i++) box.append(el('p', '', phrase(length)))
  return box
}
export const dots = (parent: Element, count: number, cls = '') => {
  const box = add(parent, 'dots ' + cls), list = Array.from({ length: count }, () => el('div', 'dot'))
  box.append(...list)
  return { box, list }
}
// The HTML of a diff view: one line with syntax spans for each row.
export const code = (count: number, salt: number) => {
  let html = ''
  for (let i = 0; i < count; i++) {
    const kind = ['', '', '', 'add', 'del'][(i + salt) % 5]
    html += `<div class="${kind}"><span class="n">${i + 1}</span><span class="k">const</span> ${words[(i + salt) % words.length]}_${i} = <span class="s">'${words[(i * 7 + salt) % words.length]}'</span> <span class="c">// ${words[(i * 3 + salt) % words.length]} ${words[(i * 5) % words.length]}</span></div>`
  }
  return html
}
