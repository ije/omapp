import { add, dots, fill } from '../fixtures'
import type { Test } from '../measure'

export default [
  { name: 'CSS transform x200', note: 'Keyframes that rotate 200 boxes. The script does nothing.', setup(stage) {
    dots(fill(stage), 200, 'spin')
    return () => {}
  } },
  { name: 'CSS width x60', note: 'Keyframes on a layout property of 60 boxes in a flex wrap box.', setup(stage) {
    dots(fill(stage), 60, 'grow')
    return () => {}
  } },
  { name: 'transition x200', note: 'Opacity and transform transitions that start again each 20 frames.', setup(stage) {
    const { box } = dots(fill(stage), 200, 'fade')
    return (i) => { if (i % 20 === 0) box.classList.toggle('out') }
  } },
  { name: 'element.animate x200', note: 'Web Animations on 200 boxes.', setup(stage) {
    for (const node of dots(fill(stage), 200).list) node.animate([{ transform: 'translateY(0)' }, { transform: 'translateY(14px)' }], { duration: 600, iterations: Infinity, direction: 'alternate' })
    return () => {}
  } },
  { name: 'rAF transform x200', note: 'A script sets the transform of 200 boxes in each frame.', setup(stage) {
    const { list } = dots(fill(stage), 200)
    return (i) => { for (let k = 0; k < 200; k++) list[k].style.transform = `translateY(${Math.sin((i + k) / 8) * 8}px)` }
  } },
  { name: 'skeleton shimmer x30', note: 'A background-position animation, which paints in each frame.', setup(stage) {
    const box = fill(stage)
    for (let i = 0; i < 30; i++) add(box, 'skeleton')
    return () => {}
  } },
] satisfies Test[]
