import { cards, fill, row, rows } from '../fixtures'
import type { Test } from '../measure'

export default [
  { name: 'class on 1 row', note: 'Restyle of one leaf. The floor of a frame with a change.', setup(stage) {
    const list = rows(fill(stage), 300)
    return (i) => list[5].classList.toggle('on', i % 2 === 0)
  } },
  { name: 'class on 300 rows', note: 'Restyle of 300 nodes with a descendant rule.', setup(stage) {
    const list = rows(fill(stage), 300)
    return (i) => { for (const node of list) node.classList.toggle('sel', i % 2 === 0) }
  } },
  { name: 'class on the root', note: 'One class on an ancestor, descendant rules and variables for all nodes below it.', setup(stage) {
    const box = fill(stage)
    rows(box, 150), cards(box, 40)
    return (i) => box.classList.toggle('dark', i % 2 === 0)
  } },
  { name: 'custom property', note: 'A variable on the root that 120 cards read through :has().', setup(stage) {
    const box = fill(stage), { list } = cards(box, 120)
    for (const node of list) node.querySelector('.tag')!.setAttribute('data-on', '')
    return (i) => box.style.setProperty('--accent', i % 2 ? '#2563eb' : '#db2777')
  } },
  { name: ':has() on 120 cards', note: 'An attribute on a descendant changes the style of its card.', setup(stage) {
    const tags = cards(fill(stage), 120).list.map((node) => node.querySelector('.tag')!)
    return (i) => { for (const tag of tags) tag.toggleAttribute('data-on', i % 2 === 0) }
  } },
  { name: 'attribute on 300 rows', note: 'Attribute selectors.', setup(stage) {
    const list = rows(fill(stage), 300)
    return (i) => { for (const node of list) node.toggleAttribute('data-mark', i % 2 === 0) }
  } },
  { name: 'prepend 1 row', note: ':nth-child of 300 siblings changes.', setup(stage) {
    const box = fill(stage), first = row(999)
    rows(box, 300)
    return (i) => i % 2 ? first.remove() : box.prepend(first)
  } },
  { name: 'insertRule', note: 'CSS-in-JS: one new rule in a sheet for each frame.', setup(stage) {
    const list = rows(fill(stage), 300), sheet = new CSSStyleSheet()
    document.adoptedStyleSheets = [sheet]
    return (i) => {
      if (sheet.cssRules.length > 50) sheet.replaceSync('')
      sheet.insertRule(`.s${i} .name { color: hsl(${i * 7} 70% 40%) }`, sheet.cssRules.length)
      list[i % 300].classList.add('s' + i)
    }
  } },
  { name: 'inline style on 300 rows', note: 'style.color on each row.', setup(stage) {
    const list = rows(fill(stage), 300)
    return (i) => { for (const node of list) node.style.color = i % 2 ? '' : '#db2777' }
  } },
] satisfies Test[]
