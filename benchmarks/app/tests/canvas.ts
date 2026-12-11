import { add, el, fill } from '../fixtures'
import type { Test } from '../measure'

const canvas = (stage: Element, width = 560, height = 420) => {
  const node = fill(stage).appendChild(el('canvas')) as HTMLCanvasElement
  node.width = width * devicePixelRatio
  node.height = height * devicePixelRatio
  node.style.width = width + 'px'
  node.style.height = height + 'px'
  const context = node.getContext('2d')!
  context.scale(devicePixelRatio, devicePixelRatio)
  return context
}
// A picture of `size` pixels as a PNG data URL.
const picture = (size: number, hue: number) => {
  const node = el('canvas') as HTMLCanvasElement, context = node.getContext('2d')!
  node.width = node.height = size
  for (let i = 0; i < 40; i++) {
    context.fillStyle = `hsl(${hue + i * 9} 70% ${30 + i}%)`
    context.fillRect((i * 37) % size, (i * 61) % size, size / 3, size / 3)
  }
  return node.toDataURL('image/png')
}

export default [
  { name: 'canvas, 2000 rects', note: 'fillRect 2000 times in each frame.', setup(stage) {
    const context = canvas(stage)
    return (i) => {
      context.clearRect(0, 0, 560, 420)
      for (let k = 0; k < 2000; k++) {
        context.fillStyle = `hsl(${(k + i) % 360} 70% 50%)`
        context.fillRect((k * 37 + i * 3) % 540, (k * 61) % 400, 18, 18)
      }
    }
  } },
  { name: 'canvas, paths and text', note: '200 curves and 200 texts in each frame.', setup(stage) {
    const context = canvas(stage)
    context.font = '12px sans-serif'
    return (i) => {
      context.clearRect(0, 0, 560, 420)
      for (let k = 0; k < 200; k++) {
        context.beginPath()
        context.moveTo(k * 3, 200)
        context.bezierCurveTo(k * 3 + 40, 100 + (i + k) % 100, 300, 300 - k, 560 - k, (k * 7 + i) % 420)
        context.strokeStyle = `hsl(${k * 2} 70% 45%)`
        context.stroke()
        context.fillText('frame ' + i, (k * 53) % 500, (k * 29 + i) % 420)
      }
    }
  } },
  { name: 'new images x36', note: '36 images get a new PNG source of 256 px each 10 frames.', setup(stage) {
    const box = add(fill(stage), 'photos'), sources = Array.from({ length: 12 }, (_, i) => picture(256, i * 30))
    const list = Array.from({ length: 36 }, () => box.appendChild(el('img')) as HTMLImageElement)
    return (i) => { if (i % 10 === 0) for (let k = 0; k < 36; k++) list[k].src = sources[(k + i / 10) % 12] }
  } },
  { name: 'scale a large image', note: 'A 2048 px image whose transform changes in each frame.', setup(stage) {
    const image = fill(stage).appendChild(el('img')) as HTMLImageElement
    image.src = picture(2048, 200)
    image.style.width = '100%'
    return (i) => { image.style.transform = `scale(${1 + Math.sin(i / 10) * 0.2})` }
  } },
] satisfies Test[]
