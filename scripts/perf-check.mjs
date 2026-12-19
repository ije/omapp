#!/usr/bin/env node
// Checks the goals of AGENTS.md on a release build of the react example: first contentful paint, idle memory and
// idle CPU. It prints `name=value` lines and exits 1 when a value misses its goal by more than the margin.
//
//   omapp build examples/react
//   node scripts/perf-check.mjs examples/react/dist/React.app/Contents/MacOS/react [runs] [margin]
//   node scripts/perf-check.mjs examples/react/dist/react [runs] [margin]    (Linux)
//
// FCP is the median of `runs` starts (default 5) after one cold start. Memory is the footprint on macOS, as in Activity
// Monitor, the resident size on Linux, and the private working set on Windows, as in Task Manager.
// Measure CPU over 5 s starting 3 s after paint. On macOS, also measure after the system launch polling ends.
// The window must show so the measurement includes any frames the app draws while idle.
// The margin is a fraction of the goal (default 0.2), and idle CPU may use 1% of one core.
import { spawn, execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'

const [exe, runs = '5', margin = '0.2'] = process.argv.slice(2)
if (!exe) {
  console.error('Usage: node scripts/perf-check.mjs <app executable> [runs] [margin]')
  process.exit(1)
}
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms))
const env = { ...process.env, OMAPP_TRACE_FCP: '1' }
// A direct exec skips LSEnvironment in Info.plist and the runtime would have to restart.
if (process.platform === 'darwin') env.MallocSpaceEfficient = '1'
const ticks = process.platform === 'linux' ? Number(execFileSync('getconf', ['CLK_TCK'], { encoding: 'utf8' })) : 0
// The CPU time in ms and the memory in MB.
const usage = (pid, readMemory) => {
  if (process.platform === 'win32') {
    const memory = readMemory ? `(Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter 'IDProcess=${pid}').WorkingSetPrivate` : '0'
    const script = `$cpu = (Get-Process -Id ${pid}).TotalProcessorTime.TotalMilliseconds; $m = ${memory}; "$cpu $m"`
    const [cpu, bytes] = execFileSync('powershell', ['-NoProfile', '-Command', script], { encoding: 'utf8' }).trim().split(/\s+/).map(Number)
    return { cpu, memory: bytes / 1048576 }
  }
  const [rss, time] = execFileSync('ps', ['-o', 'rss=,time=', '-p', String(pid)], { encoding: 'utf8' }).trim().split(/\s+/)
  const parts = time.split(/[:-]/).map(Number)
  let seconds = parts.reduce((total, part) => total * 60 + part, 0)
  // The `ps` time of Linux has whole seconds, so read the clock ticks of the process.
  if (process.platform === 'linux') {
    const stat = readFileSync(`/proc/${pid}/stat`, 'utf8')
    const fields = stat.slice(stat.lastIndexOf(')') + 2).split(' ')
    seconds = (Number(fields[11]) + Number(fields[12])) / ticks
  }
  let memory = Number(rss) / 1024
  // The same number as the HUD: private pages and shared memory, without the file pages of the libraries.
  if (readMemory && process.platform === 'linux') {
    const status = readFileSync(`/proc/${pid}/status`, 'utf8')
    memory = ['RssAnon', 'RssShmem'].reduce((total, name) => total + Number(new RegExp(name + ':\\s+(\\d+)').exec(status)?.[1] ?? 0), 0) / 1024
  }
  if (readMemory && process.platform === 'darwin') {
    const [, size, unit] = /Footprint: ([\d.]+) (\w+)/.exec(execFileSync('footprint', [String(pid)], { encoding: 'utf8' }))
    memory = Number(size) * { KB: 1 / 1024, MB: 1, GB: 1024 }[unit]
  }
  return { cpu: seconds * 1000, memory }
}

// Starts the app and resolves the ms from the start to the first paint. `idle` measures the app after it.
const run = idle => new Promise((resolve, reject) => {
  const start = performance.timeOrigin + performance.now()
  const child = spawn(exe, [], { env, stdio: ['ignore', 'ignore', 'pipe'] })
  const timer = setTimeout(() => child.kill('SIGKILL'), idle ? 40000 : 20000)
  let log = '', result
  child.stderr.on('data', async data => {
    log += data
    const match = !result && /first contentful paint at ([\d.]+)\r?\n/.exec(log)
    if (!match) return
    result = { fcp: Number(match[1]) - start }
    if (idle) {
      // On macOS 15 libapp_launch_measurement can poll the main queue for 10 s, even for an empty window.
      const painted = performance.now()
      const mac = process.platform === 'darwin'
      for (const second of mac ? [3, 12] : [3]) {
        await sleep(painted + second * 1000 - performance.now())
        const since = performance.now()
        const before = usage(child.pid, false)
        await sleep(5000)
        const elapsed = performance.now() - since
        const after = usage(child.pid, second === 3)
        if (second === 3) result.memory = after.memory
        const cpu = 100 * (after.cpu - before.cpu) / elapsed
        if (mac && second === 3) console.log(`post_launch_cpu_percent=${cpu.toFixed(1)}`)
        else result.cpu = cpu
      }
    }
    child.kill()
  })
  child.once('exit', () => {
    clearTimeout(timer)
    if (result && (!idle || Number.isFinite(result.cpu))) resolve(result)
    else reject(new Error(`Incomplete ${result ? 'idle' : 'first paint'} measurement:\n${log}`))
  })
})

await run(false)
const times = []
for (let index = 0; index < Number(runs); index++) times.push((await run(false)).fcp)
times.sort((a, b) => a - b)
const { memory, cpu } = await run(true)
// Name, value, goal, and the most that passes.
const checks = [
  ['fcp_ms', times[times.length >> 1], 150, 150 * (1 + Number(margin))],
  ['idle_memory_mb', memory, 80, 80 * (1 + Number(margin))],
  ['idle_cpu_percent', cpu, 0, 1],
]
let failed = false
for (const [name, value, goal, most] of checks) {
  const missed = value > most
  failed ||= missed
  console.log(`${name}=${value.toFixed(1)} goal=${goal}${missed ? ' MISSED' : ''}`)
}
process.exit(failed ? 1 : 0)
