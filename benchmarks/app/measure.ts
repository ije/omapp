// Measures a test with the same code in each engine.
export type Step = (i: number, last: boolean) => void
export type Action = { on: string; end?: string; fire(i: number): unknown }
export type Test = { name: string; note: string; action?: boolean; setup(stage: HTMLElement): Step | Action | Promise<Step | Action> }
export type Result = { script?: number; wait?: number; frame?: number; p50?: number; p95?: number; max?: number; long?: number; count?: number; error?: string }

const bench = (window as any).bench
const now = () => performance.now()
export const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms))
export const nextFrame = () => new Promise<number>(requestAnimationFrame)

// A task that is posted in a frame runs after the style, layout and paint of that frame.
const channel = new MessageChannel()
let afterFrame = () => {}
channel.port1.onmessage = () => afterFrame()
const after = (run: () => void) => { afterFrame = run; channel.port2.postMessage(0) }

const quantile = (sorted: number[], part: number) => sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * part))]
const median = (list: number[]) => quantile([...list].sort((a, b) => a - b), 0.5)
const summary = (samples: number[][], total: number[], long: number): Result => {
  const sorted = [...total].sort((a, b) => a - b)
  const [script, wait, frame] = [0, 1, 2].map((at) => median(samples.map((sample) => sample[at])))
  return { script, wait, frame, p50: quantile(sorted, 0.5), p95: quantile(sorted, 0.95), max: sorted[sorted.length - 1], long, count: total.length }
}

// The refresh interval of the display in ms.
let refresh = 0
export const refreshInterval = async () => {
  if (refresh) return refresh
  const stamps = []
  for (let i = 0; i < 30; i++) stamps.push(await nextFrame())
  return (refresh = median(stamps.slice(1).map((stamp, i) => stamp - stamps[i])))
}

// Runs `step` in each of `count` frames. A sample is the time of the step and the time of the rest of the frame.
export const frames = (step: Step, count: number) => new Promise<Result>((resolve, reject) => {
  const samples: number[][] = [], starts: number[] = []
  const tick = () => {
    const start = now()
    try { step(samples.length, samples.length === count - 1) } catch (error) { return reject(error) }
    const stepped = now()
    after(() => {
      starts.push(start)
      samples.push([stepped - start, 0, now() - stepped])
      if (samples.length < count) return requestAnimationFrame(tick)
      const long = starts.slice(1).filter((at, i) => at - starts[i] > refresh * 1.5).length
      resolve(summary(samples, samples.map((sample) => sample[0] + sample[2]), long))
    })
  }
  requestAnimationFrame(tick)
})

// Fires `count` actions with `gap` ms between them and no frames in between. A sample is the time of the handlers and
// their microtasks, the wait for the frame, and the frame.
export const actions = async (action: Action, count: number, gap: number) => {
  const samples: number[][] = []
  for (let i = 0; i < count; i++) {
    await sleep(gap)
    samples.push(await new Promise<number[]>((resolve, reject) => {
      let start = 0, handled = 0
      const timer = setTimeout(() => reject(new Error(`No ${action.on} event came`)), 3000)
      addEventListener(action.on, () => {
        start = now()
        requestAnimationFrame(() => {
          const began = now()
          after(() => { clearTimeout(timer); resolve([handled - start, began - handled, now() - began]) })
        })
      }, { capture: true, once: true })
      addEventListener(action.end ?? action.on, () => queueMicrotask(() => { handled = now() }), { once: true })
      action.fire(i)
    }))
  }
  const total = samples.map((sample) => sample[0] + sample[1] + sample[2])
  return summary(samples, total, total.filter((time) => time > 50).length)
}

// Real input when the app runs in omapp or Electron, and script events in a browser.
const center = (target: Element) => {
  const rect = target.getBoundingClientRect()
  return { x: Math.round(rect.left + rect.width / 2), y: Math.round(rect.top + rect.height / 2) }
}
export const click = (target: Element) => {
  if (!bench) return (target as HTMLElement).click()
  const at = { ...center(target), button: 'left', clickCount: 1 }
  bench.input({ type: 'mouseDown', ...at })
  bench.input({ type: 'mouseUp', ...at })
}
export const press = (target: Element) => bench?.input({ type: 'mouseDown', ...center(target), button: 'left', clickCount: 1 })
export const release = (x: number, y: number) => bench?.input({ type: 'mouseUp', x, y, button: 'left', clickCount: 1 })
// `held`: the left button is down, so the move is a drag.
export const move = (x: number, y: number, held = false) => bench?.input({ type: 'mouseMove', x: Math.round(x), y: Math.round(y), ...(held && { button: 'left', modifiers: ['leftButtonDown'] }) })
export const wheel = (target: Element, deltaY: number) => bench?.input({ type: 'mouseWheel', ...center(target), deltaX: 0, deltaY, hasPreciseScrollingDeltas: true, canScroll: true })
export const type = (target: HTMLElement, text: string) => {
  if (bench) return bench.input({ type: 'char', keyCode: text })
  ;(target as HTMLInputElement).value += text
  target.dispatchEvent(new Event('input', { bubbles: true }))
}
export const resize = (width: number, height: number) => bench?.resize(width, height)
