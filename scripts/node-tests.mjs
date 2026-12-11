#!/usr/bin/env node
// Runs tests of Node.js test/parallel with `ELECTRON_RUN_AS_NODE=1 omapp run`.
//
//   git clone --depth 1 --filter=blob:none --sparse --branch $(node --version) https://github.com/nodejs/node.git <dir>
//   git -C <dir> sparse-checkout set test/parallel test/common test/fixtures
//   node scripts/node-tests.mjs <dir> [module...] [--update] [--log <file>] [-j <jobs>]
//
// It prints pass, fail and skip counts for each module. scripts/node-tests.expected lists the tests that fail now,
// and tests to skip by hand. The script exits with 1 when a test fails that is not in that list, or a listed test
// passes. --update writes the list of failures again. --log writes the first error line of each failed test.
// Writes test/node_modules/internal in the checkout: test/common names Node.js internals in branches that do not run,
// and the bundler must resolve them. Writes test/package.json too, to turn on the jsExecute feature for vm contexts.
import { spawn } from 'node:child_process'
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs'
import { availableParallelism } from 'node:os'
import { join } from 'node:path'

const MODULES = {
  buffer: /^test-buffer-/,
  path: /^test-path[-.]/,
  url: /^test-(url|whatwg-url)[-.]/,
  querystring: /^test-querystring/,
  events: /^test-(events?|event-emitter|eventtarget)[-.]/,
  stream: /^test-stream/,
  util: /^test-util[-.]/,
  string_decoder: /^test-string-decoder/,
  zlib: /^test-zlib/,
  fs: /^test-fs-/,
  timers: /^test-timers/,
  http: /^test-http[-.]/,
  // No crypto: test/common skips each crypto test when process.versions.openssl is missing, and omapp has no OpenSSL.
  net: /^test-net[-.]/
}
const RULES = [
  ['internals', /--expose[-_]internals|internalBinding|process\.binding\(|require\('internal\//],
  ['flags', /^\/\/ Flags:/m],
  ['deprecated', /expectWarning\(\s*['"]DeprecationWarning|DEP0\d{3}/],
  ['spawns itself', /process\.execPath[\s\S]*__filename|__filename[\s\S]*process\.execPath|process\.argv\[1\]/],
  // Only the fs tests with no callbacks and no promises: the sync API.
  ['fs async', (source, name) => name.startsWith('test-fs-') && /mustCall|mustNotCall|promises|await|\.then\(/.test(source)]
]

const root = join(import.meta.dirname, '..')
const args = process.argv.slice(2)
const value = flag => args.includes(flag) ? args.splice(args.indexOf(flag), 2)[1] : undefined
const log = value('--log'), jobs = Number(value('-j') ?? Math.max(1, availableParallelism() >> 1))
const update = args.includes('--update')
const [checkout, ...names] = args.filter(arg => arg !== '--update')
if (!checkout || !existsSync(join(checkout, 'test/parallel')) || names.some(name => !MODULES[name])) {
  console.error(`Usage: node scripts/node-tests.mjs <node checkout> [${Object.keys(MODULES).join('|')}]... [--update] [--log <file>] [-j <jobs>]`)
  process.exit(2)
}
const modules = names.length ? names : Object.keys(MODULES)
const omapp = process.env.OMAPP ?? join(root, 'target/debug/omapp')
// A stale default build gives wrong results for every test, so name the binary.
console.log(`omapp: ${omapp}`)
const parallel = join(checkout, 'test/parallel')
const internal = join(checkout, 'test/node_modules/internal')
mkdirSync(internal, { recursive: true })
writeFileSync(join(internal, 'package.json'), '{"name":"internal","exports":{"./*":"./index.js"}}')
writeFileSync(join(internal, 'index.js'), "throw new Error('Node.js internals are not available')\n")
writeFileSync(join(checkout, 'test/package.json'), '{"features":["jsExecute"]}')

const expectedFile = join(root, 'scripts/node-tests.expected')
const lines = existsSync(expectedFile) ? readFileSync(expectedFile, 'utf8').split('\n') : []
const manual = new Map(lines.filter(line => line.startsWith('skip ')).map(line => [line.split(' ')[1], line.split('# ')[1] ?? 'listed']))
const expected = new Set(lines.filter(line => line.startsWith('fail ')).map(line => line.split(' ')[1]))

const tests = []
const counts = {}
for (const name of readdirSync(parallel).sort()) {
  const module = modules.find(module => MODULES[module].test(name))
  if (!module || !/\.(js|cjs|mjs)$/.test(name)) continue
  counts[module] ??= { pass: 0, fail: 0, skip: 0 }
  const source = readFileSync(join(parallel, name), 'utf8')
  const rule = manual.get(name) ?? RULES.find(([, test]) => typeof test === 'function' ? test(source, name) : test.test(source))?.[0]
  if (rule) counts[module].skip++
  else tests.push({ name, module })
}

const failed = [], errors = []
const run = (test, slot) => new Promise(resolve => {
  // Tests run from the root of the checkout, as in Node.js.
  const child = spawn(omapp, ['run', join('test/parallel', test.name)], {
    cwd: checkout,
    env: { ...process.env, ELECTRON_RUN_AS_NODE: '1', TEST_THREAD_ID: String(slot) },
    stdio: ['ignore', 'pipe', 'pipe']
  })
  let output = ''
  child.stdout.on('data', data => (output += data))
  child.stderr.on('data', data => (output += data))
  // SIGINT makes the CLI end the process group of the app. SIGKILL would leave the app running.
  const timer = setTimeout(() => {
    child.kill('SIGINT')
    setTimeout(() => child.kill('SIGKILL'), 5000).unref()
  }, 60000)
  child.on('close', code => {
    clearTimeout(timer)
    const count = counts[test.module]
    if (code === 0 && /^1\.\.0 # Skipped/m.test(output)) count.skip++
    else if (code === 0) count.pass++
    else {
      count.fail++
      failed.push(test.name)
      const line = output.split('\n').find(line => /Error|error:|Cannot|not a function|undefined/.test(line) && !line.startsWith('omapp: compiled'))
      errors.push(`${test.name}\t${code === 130 || code === null ? 'timeout' : code}\t${(line ?? output.trim().split('\n').at(-1) ?? '').trim().slice(0, 300)}`)
    }
    resolve()
  })
})
let next = 0
await Promise.all(Array.from({ length: jobs }, async (_, slot) => {
  while (next < tests.length) await run(tests[next++], slot)
}))

for (const [module, { pass, fail, skip }] of Object.entries(counts)) console.log(`${module.padEnd(15)} pass ${pass}, fail ${fail}, skip ${skip}`)
if (log) writeFileSync(log, errors.sort().join('\n') + '\n')
if (update) {
  const kept = lines.filter(line => line.startsWith('#') || line.startsWith('skip ') || (line.startsWith('fail ') && !tests.some(test => test.name === line.split(' ')[1])))
  writeFileSync(expectedFile, [...kept, ...failed.map(name => `fail ${name}`)].sort((a, b) => (a[0] === '#' ? -1 : b[0] === '#' ? 1 : a.localeCompare(b))).join('\n') + '\n')
  process.exit(0)
}
const added = failed.filter(name => !expected.has(name))
const passed = tests.filter(test => expected.has(test.name) && !failed.includes(test.name)).map(test => test.name)
for (const name of added.sort()) console.log(`new failure: ${name}`)
for (const name of passed.sort()) console.log(`passes now (remove from scripts/node-tests.expected): ${name}`)
process.exit(added.length || passed.length ? 1 : 0)
