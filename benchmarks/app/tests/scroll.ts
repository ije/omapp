import { add, cards, code, el, fill, row, rows } from '../fixtures'
import { wheel, type Test } from '../measure'

// Down for 30 frames, then up for 30 frames.
const way = (i: number) => (i % 60 < 30 ? 1 : -1)

export default [
  { name: 'scrollTop, 2000 rows', note: 'A script scrolls a long list by 90 px in each frame.', setup(stage) {
    const box = fill(stage)
    rows(box, 2000)
    return (i) => { box.scrollTop += way(i) * 90 }
  } },
  { name: 'wheel, 2000 rows', note: 'Wheel input of 90 px in each frame, through the input path of the window.', setup(stage) {
    const box = fill(stage)
    rows(box, 2000)
    return (i) => { wheel(stage, way(i) * -90) }
  } },
  { name: 'fling, 5000 code lines', note: 'A fast scroll of 600 px in each frame over a large diff.', setup(stage) {
    const box = fill(stage)
    add(box, 'code').innerHTML = code(5000, 0)
    return (i) => { box.scrollTop += way(i) * 600 }
  } },
  { name: 'virtual list', note: 'A list that keeps 40 rows and gives them new content while it scrolls.', setup(stage) {
    const box = fill(stage), space = add(box, ''), list = rows(space, 40)
    space.style.height = 5000 * 30 + 'px'
    for (const node of list) node.style.cssText = 'position:absolute;left:12px;right:12px;height:30px'
    return (i) => {
      box.scrollTop += way(i) * 240
      const first = Math.floor(box.scrollTop / 30)
      for (let k = 0; k < 40; k++) {
        list[k].style.top = (first + k) * 30 + 'px'
        list[k].children[0].textContent = String(first + k)
        list[k].children[4].textContent = ((first + k) * 37.13).toFixed(2)
      }
    }
  } },
  { name: 'sticky headers', note: 'A list with a sticky header each 20 rows.', setup(stage) {
    const box = fill(stage)
    for (let i = 0; i < 600; i++) box.append(i % 20 ? row(i) : el('div', 'sticky', 'Section ' + i / 20))
    return (i) => { box.scrollTop += way(i) * 90 }
  } },
  { name: 'nested scrollers', note: 'A page of 30 boxes that scroll, and the page scrolls too.', setup(stage) {
    const box = fill(stage), inner = Array.from({ length: 30 }, () => add(box, 'inner'))
    for (const node of inner) rows(node, 30)
    return (i) => { box.scrollTop += way(i) * 60; inner[i % 30].scrollTop += 40 }
  } },
  { name: 'cards with shadows', note: 'A scroll over 300 cards with box-shadow.', setup(stage) {
    const box = fill(stage)
    for (const node of cards(box, 300).list) node.classList.add('lift')
    return (i) => { box.scrollTop += way(i) * 90 }
  } },
] satisfies Test[]
