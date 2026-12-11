// The shell of the bench app: groups on the left, the tests of a group with their numbers in the middle, and the
// stage on the right, where a test renders.
import { el, reseed } from './fixtures'
import { actions, frames, nextFrame, refreshInterval, sleep, type Result, type Test } from './measure'
import { groups } from './tests'

type Item = { id: string; group: string; test: Test; pace?: 'cold' | 'warm'; result?: Result; row?: HTMLElement }

const bench = (window as any).bench
const config = bench?.config ?? {}
const $ = (id: string) => document.getElementById(id)!
const stage = $('stage'), filter = $('filter') as HTMLInputElement
let quick = !!config.quick, current = Object.keys(groups)[0], running = false

// An action test runs at two paces: cold, as a user clicks, and warm, with no idle time before it.
const items: Item[] = Object.entries(groups).flatMap(([group, tests]) => tests.flatMap((test): Item[] =>
  test.action ? (['cold', 'warm'] as const).map((pace) => ({ id: `${group}/${test.name}, ${pace}`, group, test, pace })) : [{ id: `${group}/${test.name}`, group, test }]))
const shown = () => items.filter((item) => item.group === current && item.id.toLowerCase().includes(filter.value.toLowerCase()))

const number = (value?: number) => (value == null ? '' : value < 10 ? value.toFixed(2) : value.toFixed(1))
const state = (item: Item, refresh: number) => {
  const { p95 = 0, long = 0, error } = item.result!
  if (error) return 'fail'
  const [ok, warn] = item.pace ? [50, 100] : [refresh, refresh * 2]
  return p95 > warn ? 'bad' : p95 > ok || long ? 'warn' : 'ok'
}
const fillRow = (item: Item, refresh = 0) => {
  const { result, row } = item, cells = row!.children
  if (!result) return
  cells[2].textContent = (cells[2] as HTMLElement).dataset.s = state(item, refresh)
  ;[result.script, item.pace ? result.wait : undefined, result.frame, result.p50, result.p95, result.max].forEach((value, at) => { cells[3 + at].textContent = number(value) })
  cells[9].textContent = result.error ? '' : String(result.long)
  row!.title = result.error ?? item.test.note
}
const render = () => {
  $('title').textContent = current
  for (const node of $('groups').children) node.classList.toggle('active', node.firstElementChild!.nextElementSibling!.textContent === current)
  $('items').replaceChildren(...shown().map((item, at) => {
    const row = item.row = el('div', 'tr')
    row.append(el('span', '', at), el('span', '', item.id.split('/')[1]), el('span', 'state'), ...Array.from({ length: 7 }, () => el('span')))
    row.title = item.test.note
    row.onclick = () => run([item])
    fillRow(item, refresh)
    return row
  }))
}

let refresh = 0
async function run(list: Item[]) {
  if (running) return
  running = true
  refresh = await refreshInterval()
  $('status').textContent = `${config.engine || 'browser'}, ${(1000 / refresh).toFixed(0)} Hz`
  for (const item of list) {
    if (item.group !== current) { current = item.group; render() }
    item.row?.classList.add('running')
    $('test-name').textContent = item.id.split('/')[1]
    $('test-note').textContent = item.test.note
    stage.replaceChildren()
    document.adoptedStyleSheets = []
    reseed()
    await bench?.report({ e: 'start', id: item.id })
    try {
      const made = await item.test.setup(stage)
      // The frames of the setup end before the measure starts.
      await nextFrame(), await nextFrame(), await sleep(150)
      item.result = typeof made === 'function'
        ? await frames(made, quick ? 40 : 120)
        : item.pace === 'cold' ? await actions(made, quick ? 6 : 20, 400) : await actions(made, quick ? 12 : 40, 20)
    } catch (error) {
      item.result = { error: String(error) }
    }
    await bench?.report({ e: 'result', id: item.id, ...Object.fromEntries(Object.entries(item.result).map(([key, value]) => [key, typeof value === 'number' ? Math.round(value * 1000) / 1000 : value])) })
    for (const other of items) other.row?.classList.remove('active', 'running')
    item.row?.classList.add('active')
    fillRow(item, refresh)
  }
  running = false
}

for (const [name, tests] of Object.entries(groups)) {
  const node = el('div', 'nav-item')
  node.append(el('span', 'icon'), el('span', 'label', name), el('span', 'badge', tests.length))
  node.onclick = () => { current = name; render() }
  $('groups').append(node)
}
filter.oninput = render
$('run-group').onclick = () => run(shown())
$('run-all').onclick = () => run(items)
$('quick').classList.toggle('on', quick)
$('quick').onclick = () => { quick = !quick; $('quick').classList.toggle('on', quick) }
render()

// A run from the command line: report the start, stay idle, run the tests, and quit.
if (config.run) (async () => {
  const paint = await new Promise<PerformanceEntry | undefined>((resolve) => {
    new PerformanceObserver((list) => { const entry = list.getEntriesByName('first-contentful-paint')[0]; if (entry) resolve(entry) }).observe({ type: 'paint', buffered: true })
    setTimeout(resolve, 2000)
  })
  bench.report({ e: 'ready', engine: config.engine, fcp: paint ? performance.timeOrigin + paint.startTime : null, width: innerWidth, height: innerHeight, ratio: devicePixelRatio })
  await sleep(config.idle)
  const pattern = config.run === 'all' ? '' : config.run.toLowerCase()
  await run(items.filter((item) => item.id.toLowerCase().includes(pattern)))
  bench.report({ e: 'done', refresh })
})()
