import { add, code, el, fill, rows } from '../fixtures'
import { click, move, press, release, type, type Test } from '../measure'

const button = (stage: Element, text: string) => stage.appendChild(el('button', 'btn', text))

export default [
  { name: 'click, 1 class', note: 'The least work for a click: one class on one row.', action: true, setup(stage) {
    const target = button(stage, 'Toggle'), list = rows(fill(stage), 100)
    ;(list[0].parentElement as HTMLElement).style.top = '48px'
    target.onclick = () => list[3].classList.toggle('on')
    return { on: 'click', fire: () => click(target) }
  } },
  { name: 'click, file switch', note: 'A click that gives a view 500 new code lines.', action: true, setup(stage) {
    const target = button(stage, 'Next file'), box = fill(stage), view = add(box, 'code')
    box.style.top = '48px'
    let file = 0
    target.onclick = () => { view.innerHTML = code(500, ++file) }
    target.onclick(null!)
    return { on: 'click', fire: () => click(target) }
  } },
  { name: 'click, filter 300 rows', note: 'A click that hides two of three rows.', action: true, setup(stage) {
    const target = button(stage, 'Filter'), list = rows(fill(stage), 300)
    ;(list[0].parentElement as HTMLElement).style.top = '48px'
    let on = false
    target.onclick = () => { on = !on; for (let k = 0; k < 300; k++) list[k].classList.toggle('hide', on && k % 3 !== 0) }
    return { on: 'click', fire: () => click(target) }
  } },
  { name: 'click, overlay', note: 'A click that opens or closes a dialog with a shadow over a dimmed page.', action: true, setup(stage) {
    const target = button(stage, 'Open'), list = rows(fill(stage), 100), overlay = add(stage, 'overlay')
    ;(list[0].parentElement as HTMLElement).style.top = '48px'
    add(overlay, 'dialog').textContent = 'A dialog over the page. '.repeat(8)
    overlay.style.pointerEvents = 'none'
    target.onclick = () => overlay.classList.toggle('open')
    return { on: 'click', fire: () => click(target) }
  } },
  { name: 'type in a field', note: 'One character in a text field.', action: true, setup(stage) {
    const field = stage.appendChild(el('input', 'field')) as HTMLInputElement
    rows(fill(stage), 100)[0].parentElement!.style.top = '48px'
    field.focus()
    return { on: 'input', fire: (i) => type(field, 'abcdefgh'[i % 8]) }
  } },
  { name: 'type in a long text', note: 'One character at the end of a textarea with 500 lines.', action: true, setup(stage) {
    const area = stage.appendChild(el('textarea', 'area')) as HTMLTextAreaElement
    area.value = Array.from({ length: 500 }, (_, i) => `line ${i} of the text in this area`).join('\n')
    area.focus()
    area.setSelectionRange(area.value.length, area.value.length)
    return { on: 'input', fire: (i) => type(area, 'abcdefgh'[i % 8]) }
  } },
  { name: 'hover over rows', note: 'The pointer moves over 30 rows, one row for each frame, so :hover styles change.', setup(stage) {
    rows(fill(stage), 100)
    const rect = stage.getBoundingClientRect()
    return (i) => { move(rect.left + 100 + i % 7, rect.top + 20 + (i % 30) * 28) }
  } },
  { name: 'drag a slider', note: 'A range input that the pointer drags. Its input event sets the width of 100 rows.', setup(stage) {
    const slider = stage.appendChild(el('input', 'slider')) as HTMLInputElement, box = fill(stage)
    slider.type = 'range'
    box.style.top = '48px'
    rows(box, 100)
    slider.oninput = () => { box.style.width = 50 + Number(slider.value) / 2 + '%' }
    const rect = slider.getBoundingClientRect(), y = rect.top + rect.height / 2
    return (i, last) => {
      if (i === 0) press(slider)
      move(rect.left + rect.width * (0.5 + Math.sin(i / 10) * 0.4), y, true)
      if (last) release(rect.left + rect.width / 2, y)
    }
  } },
] satisfies Test[]
