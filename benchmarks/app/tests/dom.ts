import { add, card, code, fill, row, rows } from '../fixtures'
import type { Test } from '../measure'

export default [
  { name: 'append 300 rows', note: 'New nodes: 300 rows come, and go in the next frame.', setup(stage) {
    const box = fill(stage)
    rows(box, 100)
    const extra = Array.from({ length: 300 }, (_, i) => row(1000 + i))
    return (i) => { if (i % 2) for (const node of extra) node.remove(); else box.append(...extra) }
  } },
  { name: 'create 300 rows', note: 'createElement for 300 rows with 5 cells in each frame.', setup(stage) {
    const box = fill(stage)
    return () => box.replaceChildren(...Array.from({ length: 300 }, (_, i) => row(i)))
  } },
  { name: 'innerHTML, 500 code lines', note: 'A file switch: the parser makes 500 lines with syntax spans.', setup(stage) {
    const view = add(fill(stage), 'code')
    return (i) => { view.innerHTML = code(500, i) }
  } },
  { name: 'reverse 300 rows', note: 'A sort: all rows of a list move.', setup(stage) {
    const box = fill(stage)
    rows(box, 300)
    return () => box.append(...[...box.children].reverse())
  } },
  { name: 'log tail', note: 'One row comes at the end and one goes at the start of 500 rows.', setup(stage) {
    const box = fill(stage)
    rows(box, 500)
    return (i) => { box.firstElementChild!.remove(); box.append(row(500 + i)) }
  } },
  { name: 'clone 60 cards', note: 'cloneNode(true) of 60 cards in each frame.', setup(stage) {
    const box = add(fill(stage), 'cards'), source = card()
    return () => box.replaceChildren(...Array.from({ length: 60 }, () => source.cloneNode(true)))
  } },
  { name: 'data attributes x1500', note: 'Attributes that no rule reads. Only the DOM cost.', setup(stage) {
    const cells = rows(fill(stage), 300).flatMap((node) => [...node.children]) as HTMLElement[]
    return (i) => { for (const cell of cells) cell.dataset.tick = String(i) }
  } },
  { name: 'shadow roots x60', note: '60 elements with a shadow root get new content and a new slot.', setup(stage) {
    const box = add(fill(stage), 'cards'), hosts = Array.from({ length: 60 }, () => add(box, 'card'))
    for (const host of hosts) host.attachShadow({ mode: 'open' })
    return (i) => { for (const host of hosts) host.shadowRoot!.innerHTML = `<style>b { color: hsl(${i * 9} 70% 40%) }</style><b>shadow ${i}</b> <slot></slot>` }
  } },
] satisfies Test[]
