import { add, cards, fill, prose, rows } from '../fixtures'
import type { Test } from '../measure'

const icon = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="9"/><path d="M8 12l3 3 5-6"/></svg>'

export default [
  { name: 'background of 1 card', note: 'A small damage region.', setup(stage) {
    const { list } = cards(fill(stage), 60)
    return (i) => { list[2].style.background = i % 2 ? '' : '#fde68a' }
  } },
  { name: 'background of 300 rows', note: 'Damage over the whole stage.', setup(stage) {
    const list = rows(fill(stage), 300)
    return (i) => { for (const node of list) node.style.background = i % 2 ? '' : '#fde68a' }
  } },
  { name: 'shadow on 60 cards', note: 'box-shadow comes and goes.', setup(stage) {
    const { list } = cards(fill(stage), 60)
    return (i) => { for (const node of list) node.classList.toggle('lift', i % 2 === 0) }
  } },
  { name: 'radius and gradient', note: 'Round corners and a gradient on 60 cards.', setup(stage) {
    const { list } = cards(fill(stage), 60)
    return (i) => { for (const node of list) node.classList.toggle('round', i % 2 === 0) }
  } },
  { name: 'opacity of a group', note: 'A box with 60 cards gets an opacity, so it draws as a group.', setup(stage) {
    const { grid } = cards(fill(stage), 60)
    return (i) => { grid.style.opacity = i % 2 ? '' : '0.6' }
  } },
  { name: 'transform of a group', note: 'A box with 60 cards moves. No layout.', setup(stage) {
    const { grid } = cards(fill(stage), 60)
    return (i) => { grid.style.transform = `translateX(${i % 2 ? 0 : 6}px)` }
  } },
  { name: 'filter blur', note: 'A blur over 60 cards.', setup(stage) {
    const { grid } = cards(fill(stage), 60)
    return (i) => grid.classList.toggle('blur', i % 2 === 0)
  } },
  { name: 'backdrop blur', note: 'A panel with backdrop-filter over text that changes color.', setup(stage) {
    const box = prose(fill(stage), 20)
    add(stage, 'glass')
    return (i) => { box.style.color = `hsl(${i * 9} 70% 35%)` }
  } },
  { name: 'clip path', note: 'A clip-path that changes on a box of 60 cards.', setup(stage) {
    const { grid } = cards(fill(stage), 60)
    return (i) => { grid.style.clipPath = `circle(${40 + i % 30}% at 50% 40%)` }
  } },
  { name: 'color of 300 SVG icons', note: 'Inline SVG that draws with currentColor.', setup(stage) {
    const box = add(fill(stage), 'icons')
    box.innerHTML = icon.repeat(300)
    return (i) => { box.style.color = `hsl(${i * 9} 70% 45%)` }
  } },
] satisfies Test[]
