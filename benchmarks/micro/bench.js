// The same page code runs in omapp and in Electron.
const $ = (s) => document.querySelector(s)
const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e }
const words = 'layout paint frame style node text grid flex cache scroll layer glyph atlas window event input render build commit diff region damage clip offset opacity scale shadow border radius color theme token state view panel list table card badge label'.split(' ')
let seed = 7
const rnd = (n) => ((seed = (seed * 1103515245 + 12345) & 0x7fffffff) >>> 8) % n
const phrase = (n) => Array.from({ length: n }, () => words[rnd(words.length)]).join(' ')

const side = $('#side'), cards = $('#cards'), rows = $('#rows'), tbody = $('#tbody'), prose = $('#prose'), bar = $('#bar'), main = $('#main'), pane = $('#pane'), app = $('#app')
for (let i = 0; i < 400; i++) {
  const a = el('a', 'nav-item')
  a.append(el('span', 'icon'), el('span', 'label', phrase(2) + ' ' + i), el('span', 'badge', String(rnd(99))))
  side.append(a)
}
bar.append(Object.assign(el('input', 'field'), { id: 'filter', placeholder: 'Filter rows' }))
for (let i = 0; i < 5; i++) bar.append(el('button', i ? 'btn' : 'btn primary', phrase(1)))
for (let i = 0; i < 120; i++) {
  const c = el('article', 'card')
  const tags = el('div', 'tags'); for (let j = 0; j < 4; j++) tags.append(el('span', 'tag', words[rnd(words.length)]))
  const foot = el('footer'); foot.append(el('button', 'btn', 'Open'), el('button', 'btn', 'Share'))
  c.append(el('h3', '', phrase(3)), el('p', '', phrase(14)), tags, el('div', 'more', phrase(30)), foot)
  cards.append(c)
}
const makeRow = (i) => {
  const r = el('div', 'row')
  const s = el('span', 'state', ['ok', 'warn', 'bad'][i % 3]); s.dataset.s = ['ok', 'warn', 'bad'][i % 3]
  r.append(el('span', 'num', String(i)), el('span', 'name', phrase(4)), el('span', 'owner', phrase(2)), s, el('span', 'amount', (rnd(100000) / 100).toFixed(2)), el('span', 'note', phrase(3)))
  return r
}
for (let i = 0; i < 300; i++) rows.append(makeRow(i))
for (let i = 0; i < 150; i++) {
  const tr = el('tr'); for (const t of [i, phrase(3), phrase(2), '2026-12-' + (1 + i % 28), rnd(9000) + ' KB']) tr.append(el('td', '', String(t)))
  tbody.append(tr)
}
for (let i = 0; i < 40; i++) prose.append(el('p', '', phrase(70)))

const navs = [...side.children], cardList = [...cards.children], rowList = [...rows.children]
const extra = Array.from({ length: 100 }, (_, i) => makeRow(1000 + i))
const cells = rowList.map((r) => r.children[4])
const oneTags = cardList.map((c) => c.querySelector('.tag'))
const first = makeRow(9999)

// Each case changes the page for iteration i. Even and odd iterations undo each other where it applies.
const cases = {
  noop() {},
  // Restyle
  'style-leaf-class'(i) { navs[5].classList.toggle('active', i % 2 === 0) },
  'style-theme-class'(i) { app.classList.toggle('dark', i % 2 === 0) },
  'style-root-var'(i) { document.documentElement.style.setProperty('--accent', i % 2 ? '#2563eb' : '#db2777') },
  'style-300-classes'(i) { const on = i % 2 === 0; for (const r of rowList) r.classList.toggle('sel', on) },
  'style-has-120'(i) { const on = i % 2 === 0; for (const t of oneTags) on ? t.setAttribute('data-on', '') : t.removeAttribute('data-on') },
  'style-inline-1'(i) { cardList[3].style.borderColor = i % 2 ? '' : '#db2777' },
  // Reflow
  'flow-text-1'(i) { cells[10].textContent = (i * 37.13).toFixed(2) },
  'flow-text-300'(i) { for (let k = 0; k < cells.length; k++) cells[k].textContent = ((i + k) * 37.13).toFixed(2) },
  'flow-side-width'(i) { side.classList.toggle('wide', i % 2 === 0) },
  'flow-font-size'(i) { app.classList.toggle('big', i % 2 === 0) },
  'flow-append-100'(i) { if (i % 2 === 0) rows.append(...extra); else for (const r of extra) r.remove() },
  'flow-prepend-1'(i) { if (i % 2 === 0) rows.prepend(first); else first.remove() },
  'flow-hide-cards'(i) { cards.classList.toggle('hidden', i % 2 === 0) },
  'flow-card-tall'(i) { cardList[0].classList.toggle('tall', i % 2 === 0) },
  'flow-open-card'(i) { i % 2 === 0 ? cardList[1].setAttribute('data-open', '') : cardList[1].removeAttribute('data-open') },
  'flow-filter-rows'(i) { const on = i % 2 === 0; for (let k = 0; k < rowList.length; k++) rowList[k].classList.toggle('hide', on && k % 3 !== 0) },
  // Repaint
  'paint-bg-1'(i) { cardList[2].style.background = i % 2 ? '' : '#fde68a' },
  'paint-transform'(i) { cards.style.transform = `translateX(${i % 2 ? 0 : 6}px)` },
  'paint-opacity'(i) { cards.style.opacity = i % 2 ? '' : '0.6' },
  'paint-shadow-120'(i) { const on = i % 2 === 0; for (const c of cardList) c.classList.toggle('lift', on) },
  'paint-scroll'(i) { const m = (i % 40) < 20 ? 1 : -1; main.scrollTop += m * 90 },
  'paint-scroll-cards'(i) { const m = (i % 40) < 20 ? 1 : -1; pane.scrollTop += m * 90 },
}

const stats = (a) => {
  if (!a.length) return null
  const s = [...a].sort((x, y) => x - y), q = (p) => s[Math.min(s.length - 1, Math.floor(s.length * p))]
  return { n: s.length, mean: +(s.reduce((x, y) => x + y, 0) / s.length).toFixed(3), median: +q(0.5).toFixed(3), p95: +q(0.95).toFixed(3), max: +s[s.length - 1].toFixed(3) }
}
const reset = () => { main.scrollTop = 0; side.scrollTop = 0; pane.scrollTop = 0 }

// Change, then read a size: the time of style and layout with no frame.
window.__sync = (name, n) => {
  const fn = cases[name]; reset()
  for (let i = 0; i < 20; i++) { fn(i); void document.body.offsetHeight }
  const t0 = performance.now()
  for (let i = 0; i < n; i++) { fn(i); void document.body.offsetHeight }
  const total = performance.now() - t0
  if (n % 2) { fn(n); void document.body.offsetHeight }
  return +(total / n).toFixed(4)
}

// The change alone, with no read: the time of the DOM calls.
window.__js = (name, n) => {
  const fn = cases[name]; reset()
  for (let i = 0; i < 20; i++) fn(i)
  void document.body.offsetHeight
  const t0 = performance.now()
  for (let i = 0; i < n; i++) fn(i)
  const total = performance.now() - t0
  if (n % 2) fn(n)
  void document.body.offsetHeight
  return +(total / n).toFixed(4)
}

// One change in each animation frame. `work` is the time from the frame callback to the first task after the frame.
window.__frame = (name, n) => new Promise((resolve) => {
  const fn = cases[name]; reset()
  const ch = new MessageChannel(), work = [], gaps = []
  let i = -20, t0 = 0, last = 0
  ch.port1.onmessage = () => {
    const t = performance.now()
    if (i > 0) work.push(t - t0)
    if (i < n) return requestAnimationFrame(tick)
    if (n % 2) fn(n)
    const interval = stats(gaps).median
    resolve({ work: stats(work), gap: stats(gaps), late: +(gaps.filter((g) => g > interval * 1.5).length / gaps.length).toFixed(3) })
  }
  const tick = () => {
    const now = performance.now()
    if (i > 0) gaps.push(now - last)
    last = now; t0 = now
    fn(i++)
    ch.port2.postMessage(0)
  }
  requestAnimationFrame(tick)
})

// Real input: the time from the event handler to the first task after the next frame.
const seen = []
const ich = new MessageChannel()
let pending = []
ich.port1.onmessage = () => { const t = performance.now(); for (const p of pending) seen.push(t - p); pending = [] }
const mark = () => { const t = performance.now(); if (!pending.length) requestAnimationFrame(() => ich.port2.postMessage(0)); pending.push(t) }
side.addEventListener('mouseover', mark)
$('#filter').addEventListener('input', (e) => {
  mark()
  const q = e.target.value
  for (const r of rowList) r.classList.toggle('hide', q !== '' && !r.children[1].textContent.includes(q))
})
cards.addEventListener('click', (e) => {
  const c = e.target.closest('.card'); if (!c) return
  mark(); c.toggleAttribute('data-open')
})
window.__input = () => { const s = stats(seen); seen.length = 0; return s }
window.__spots = () => ({
  navs: navs.slice(0, 24).map((n) => { const r = n.getBoundingClientRect(); return [Math.round(r.x + r.width / 2), Math.round(r.y + r.height / 2)] }),
  card: (() => { const r = cardList[1].querySelector('button').getBoundingClientRect(); return [Math.round(r.x + r.width / 2), Math.round(r.y + r.height / 2)] })(),
  filter: (() => { const r = $('#filter').getBoundingClientRect(); return [Math.round(r.x + 20), Math.round(r.y + r.height / 2)] })(),
  nodes: document.querySelectorAll('*').length,
})
window.__cases = Object.keys(cases)
window.__ready = true
