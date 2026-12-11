import { add, cards, el, fill, prose, rows, table } from '../fixtures'
import { resize, type Test } from '../measure'

export default [
  { name: 'text of 1 cell', note: 'One text node changes. Layout of one line.', setup(stage) {
    const cell = rows(fill(stage), 300)[10].children[4]
    return (i) => { cell.textContent = (i * 37.13).toFixed(2) }
  } },
  { name: 'text of 300 cells', note: 'A table that updates all its numbers.', setup(stage) {
    const cells = rows(fill(stage), 300).map((node) => node.children[4])
    return (i) => { for (let k = 0; k < 300; k++) cells[k].textContent = ((i + k) * 37.13).toFixed(2) }
  } },
  { name: 'container width', note: 'A grid of 120 cards and 20 paragraphs wrap again.', setup(stage) {
    const box = fill(stage)
    cards(box, 120), prose(box, 20)
    return (i) => box.classList.toggle('narrow', i % 2 === 0)
  } },
  { name: 'font size', note: 'All text and boxes below the root get a new size.', setup(stage) {
    const box = fill(stage)
    rows(box, 150), cards(box, 40)
    return (i) => box.classList.toggle('big', i % 2 === 0)
  } },
  { name: 'grid columns', note: 'New track sizes for a grid of 120 cards.', setup(stage) {
    const { grid } = cards(fill(stage), 120)
    return (i) => grid.classList.toggle('three', i % 2 === 0)
  } },
  { name: 'table column', note: 'A cell that makes its column wider in an auto table of 200 rows.', setup(stage) {
    const cell = table(fill(stage), 200).children[3].children[1]
    return (i) => { cell.textContent = i % 2 ? 'short' : 'a much longer text of this cell' }
  } },
  { name: 'hide 200 rows', note: 'display: none on two of three rows.', setup(stage) {
    const list = rows(fill(stage), 300)
    return (i) => { for (let k = 0; k < 300; k++) list[k].classList.toggle('hide', i % 2 === 0 && k % 3 !== 0) }
  } },
  { name: 'deep tree', note: 'A text change at the end of 60 nested flex boxes.', setup(stage) {
    let box = fill(stage)
    for (let i = 0; i < 60; i++) box = add(box, 'nest')
    return (i) => { box.textContent = 'depth ' + 'x'.repeat(i % 20) }
  } },
  { name: 'forced layout x100', note: 'Layout thrash: a write and an offsetWidth read, 100 times in a frame.', setup(stage) {
    const box = add(fill(stage), 'thrash'), list = Array.from({ length: 100 }, () => box.appendChild(el('div')))
    return (i) => { for (const node of list) node.style.width = 40 + (node.offsetWidth + i) % 40 + 'px' }
  } },
  { name: 'window width', note: 'The window gets a new width in each frame.', setup(stage) {
    const box = fill(stage)
    cards(box, 60), prose(box, 10)
    return (i, last) => { resize(last || i % 2 ? 1440 : 1400, 900) }
  } },
] satisfies Test[]
