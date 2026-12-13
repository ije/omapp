// From the repo root, run bun benchmarks/glob.mjs and ELECTRON_RUN_AS_NODE=1 omapp run benchmarks/glob.mjs.
import assert from 'node:assert/strict'

const { Glob } = globalThis.Bun ?? require('omapp')
const cwd = process.env.GLOB_CWD ?? 'crates'
const pattern = process.env.GLOB_PATTERN ?? '**/*.rs'
const glob = new Glob(pattern)
const files = [...new Glob('**/*').scanSync(cwd)]
const expected = files.filter(file => glob.match(file)).sort()
assert.deepEqual([...glob.scanSync(cwd)].sort(), expected)
assert.deepEqual((await Array.fromAsync(glob.scan(cwd))).sort(), expected)
console.log(pattern, expected.length, 'matches in', files.length, 'files')

for (const op of ['match', 'scanSync', 'scan']) {
  const times = []
  const passes = op === 'match' ? 5 : 1
  for (let i = 0; i < 20; i++) {
    let count = 0
    const start = performance.now()
    if (op === 'scan') {
      for await (const file of glob.scan(cwd)) count++
    } else if (op === 'scanSync') {
      for (const file of glob.scanSync(cwd)) count++
    } else {
      for (let pass = 0; pass < passes; pass++) {
        for (const file of files) if (glob.match(file)) count++
      }
    }
    const ms = (performance.now() - start) / passes
    assert.equal(count, expected.length * passes)
    if (i >= 5) times.push(ms)
  }
  console.log(op, times.sort((a, b) => a - b)[7].toFixed(3), 'ms median')
}
