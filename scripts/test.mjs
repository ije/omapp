// Build once. Cargo normally runs test binaries one at a time, even for a single slow test.
import { execFile, spawnSync } from 'node:child_process'
import { availableParallelism } from 'node:os'
import { dirname, join, relative } from 'node:path'
import { promisify } from 'node:util'

process.chdir(join(import.meta.dirname, '..'))
const cargo = ['test', '--workspace', '--locked']
const maxBuffer = 32 << 20
const build = spawnSync('cargo', [...cargo, '--no-run', '--message-format=json-render-diagnostics'], {
  stdio: ['ignore', 'pipe', 'inherit'], encoding: 'utf8', maxBuffer
})
if (build.error) throw build.error
if (build.status !== 0) process.exit(build.status ?? 1)

const binaries = build.stdout.trim().split('\n').map(line => JSON.parse(line)).filter(item => item.executable)
const suites = binaries.filter(item => item.profile.test)
if (!suites.length) throw Error('Cargo built no tests')

// Cargo adds these directories to PATH when it runs tests. OmaMedia.dll loads FFmpeg.dll from there.
if (process.platform === 'win32') {
  const dir = dirname(binaries.find(item => item.target.name === 'omapp-runtime' && !item.profile.test).executable)
  process.env.PATH = [dir, join(dir, 'deps'), process.env.PATH].join(';')
}

const exec = promisify(execFile)
const run = async (name, cwd, file, args) => {
  try {
    const { stdout } = await exec(file, args, { cwd, maxBuffer })
    for (const line of stdout.match(/test result:.*/g) ?? []) {
      if (!line.includes('ok. 0 passed')) console.log(name, line)
    }
  } catch (error) {
    process.exitCode = 1
    console.error(name, error.signal ?? '', error.message, error.stdout)
  }
}

const cpus = availableParallelism()
const jobs = Math.min(4, Math.ceil(cpus / 2))
const threads = process.env.RUST_TEST_THREADS ?? Math.ceil(cpus / jobs)
const args = process.argv.slice(2)
const headless = args.includes('--headless')
const flags = args.filter(arg => arg !== '--headless' && arg !== '--interactive')
if (!args.includes('--interactive')) flags.push('--skip', 'interactive_')

// Start the longest suites first. Only interactive tests may show windows or use the clipboard.
const first = ['omapp_runtime', 'runtime', 'omapp_renderer']
suites.sort((a, b) => first.includes(b.target.name) - first.includes(a.target.name))
const windows = []
const queue = []
for (const { executable, target, manifest_path } of suites) {
  const name = relative(process.cwd(), target.src_path)
  const test = (...args) => run(name, dirname(manifest_path), executable, ['--quiet', ...args, ...flags])
  if (!headless && process.platform === 'darwin' && target.name === 'render') {
    windows.push(() => test('--include-ignored'))
  } else if (!headless && (process.platform === 'darwin' && target.name === 'desktop'
    || process.platform === 'win32' && target.name === 'browser')) {
    windows.push(() => test('--include-ignored', '--test-threads=1'))
  } else {
    queue.push(() => test('--test-threads=' + threads))
  }
}
queue.push(() => run('Doc tests', process.cwd(), 'cargo', [...cargo, '--doc', '--no-fail-fast', '--', '--quiet', ...flags]))
await Promise.all(Array.from({ length: jobs }, async () => {
  while (queue.length) await queue.shift()()
}))
for (const test of windows) await test()
