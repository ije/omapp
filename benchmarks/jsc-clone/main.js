import { app, powerSaveBlocker } from 'electron';
import { readFileSync } from 'node:fs';
import assert from 'node:assert/strict';
import { Worker, markAsUncloneable } from 'node:worker_threads';
import { checkGraphs, graphCases } from './graphs.js';

const selective = !process.env.OMAPP_BENCH_NO_GRAPH;

// Get the private codec without replacing the app's Worker or structuredClone.
const source = readFileSync(process.env.OMAPP_BENCH_ROOT + '/crates/runtime/js/web/worker.js', 'utf8');
const scope = Object.create(globalThis);
scope.__omappInternal = { __omappHandlers() {} };
scope.__omappBytes = {};
scope.__omappPlainJSON = globalThis.benchPlainJSON;
scope.__omappGraph = globalThis.benchGraph;
scope.__omappReadGraph = globalThis.benchReadGraph;
new Function('globalThis', source)(scope);
const { codec } = scope.__omappWorkers(() => ({ main: true }), true);
const encode = value => {
  const buffers = [];
  const text = codec.serialize(value, buffers);
  return { text, bytes: buffers.map(buffer => new Uint8Array(text === '1' ? buffer : buffer.slice(0))) };
};
const decode = wire => codec.decode(JSON.parse(wire.text), () => wire.bytes);

const rows = Array.from({ length: 14000 }, (_, i) => ({
  id: i, name: 'item ' + i, tags: ['a', 'b'], value: i * 1.5, on: i % 2 === 0,
}));
const mixed = { rows, selected: rows[0], bytes: new Uint8Array([1, 2, 3]) };
const validMixed = v => v.rows.length === rows.length && v.selected === v.rows[0]
  && v.bytes instanceof Uint8Array && v.bytes.buffer !== mixed.bytes.buffer && v.bytes[2] === 3;
const graph = new Map();
for (let i = 0; i < 2000; i++) graph.set(BigInt(i), new Set([new Date(i), graph]));
const cases = [
  ['small', { a: 1, b: 'x' }, 10000, 40, v => v.a === 1 && v.b === 'x'],
  ['plain', rows, 1, 1, v => v.length === rows.length && v[13999].tags[1] === 'b' && v[13999].value === 20998.5],
  ['mixed', mixed, 1, 1, validMixed],
  ['mixed-first', { bytes: mixed.bytes, rows, selected: rows[0] }, 1, 1, validMixed],
  ['graph', graph, 3, 1, v => v.size === graph.size && v.get(1999n).has(v) && [...v.get(1n)][0].getTime() === 1],
  ['bytes', new Uint8Array(1024 * 1024).fill(42), 20, 5,
    v => v instanceof Uint8Array && v.length === 1024 * 1024 && v.at(-1) === 42],
  ...graphCases(rows),
];

// Keep macOS from throttling the windowless app after its first worker message.
const blocker = powerSaveBlocker.start('prevent-app-suspension');
const options = { eval: true, stdout: true, stderr: true };
const current = new Worker(`
  const { parentPort } = require('node:worker_threads');
  parentPort.on('message', value => parentPort.postMessage(value, value instanceof ArrayBuffer ? [value] : undefined));
`, options);
const binary = new Worker(`
  const { parentPort } = require('node:worker_threads');
  parentPort.on('message', bytes => {
    const reply = benchEncode(benchDecode(bytes));
    parentPort.postMessage(reply, [reply.buffer]);
  });
`, options);
const native = new Worker(`
  const { parentPort } = require('node:worker_threads');
  parentPort.on('message', () => {
    const value = benchDecode();
    parentPort.postMessage(benchSend(value, value instanceof ArrayBuffer ? [value] : undefined));
  });
`, options);

async function echo(worker, value) {
  const transfer = value instanceof ArrayBuffer ? [value] : undefined;
  const reply = await new Promise(resolve => {
    worker.once('message', resolve);
    if (worker === current) worker.postMessage(value, transfer);
    else if (worker === native) worker.postMessage(benchSend(value, transfer));
    else {
      const bytes = benchEncode(value);
      worker.postMessage(bytes, [bytes.buffer]);
    }
  });
  if (transfer && !value.detached) throw new Error('Transfer left the source attached');
  if (worker === native) return benchDecode();
  return worker === binary ? benchDecode(reply) : reply;
}

async function compare(name, count, check, ...methods) {
  const samples = methods.map(() => []);
  for (let round = 0; round < 27; round++) {
    for (let j = 0; j < methods.length; j++) {
      const index = (round + j) % methods.length;
      const run = methods[index];
      let result;
      const start = performance.now();
      if (name === 'echo' || name === 'transfer') {
        for (let i = 0; i < count; i++) result = await run();
      } else {
        for (let i = 0; i < count; i++) result = run();
      }
      const us = (performance.now() - start) * 1000 / count;
      if (!check(result, index)) throw new Error(name + ' failed for ' + (index ? 'JSC' : 'omapp'));
      if (round >= 6) samples[index].push(us);
    }
  }
  const times = samples.map(values => values.sort((a, b) => a - b)[10]);
  console.log(name, ...times.map(t => t.toFixed(3)), ...times.slice(1).map(t => (times[0] / t).toFixed(2) + 'x'));
}

async function run() {
  for (const name of ['__omappPlainJSON', '__omappGraph', '__omappReadGraph']) {
    assert.ok(!(name in globalThis), 'Rebuild the release runtime to include the new worker codec.');
  }
  assert.equal(typeof globalThis.benchGraph === 'function', selective, 'Rebuild JSC to include the graph codec.');
  await checkGraphs(encode, v => echo(current, v), selective);
  const storage = scope.__omappStorageClone;
  const saved = storage.serialize(graph, []);
  assert.ok(saved.startsWith('{'));
  const restored = storage.decode(JSON.parse(saved));
  assert.ok(restored.get(1n).has(restored));
  if (encode(rows).text !== JSON.stringify({ p: rows })) throw new Error('Plain JSON path inactive. Rebuild JSC.');
  console.log('µs per operation | omapp | JSC | JSC native handoff (extra echo column) | speedups');
  for (const [name, value, count, trips, valid] of cases) {
    const wire = encode(value), bytes = benchEncode(value);
    const size = Buffer.byteLength(wire.text) + wire.bytes.reduce((n, b) => n + b.length, 0);
    const check = v => v !== value && (!value.buffer || v.buffer !== value.buffer) && valid(v);
    const route = wire.text === '1' ? 'binary' : wire.text.startsWith('{"p":') ? 'plain' : 'graph';
    console.log(name, 'route', route);
    console.log(name, 'wire size', size, bytes.length);
    await compare('encode', count, (w, index) => check(index ? benchDecode(w) : decode(w)),
      () => encode(value), () => benchEncode(value));
    await compare('decode', count, check, () => decode(wire), () => benchDecode(bytes));
    await compare('clone', count, check, () => structuredClone(value), () => benchEncode(value, true));
    await compare('echo', trips, check, () => echo(current, value), () => echo(binary, value), () => echo(native, value));
  }
  let buffer = new Uint8Array(1024 * 1024).fill(42).buffer;
  console.log('1 MiB ArrayBuffer transfer | omapp | JSC native handoff');
  await compare('transfer', 40, v => v.byteLength === 1024 * 1024 && new Uint8Array(v).at(-1) === 42,
    ...[current, native].map(worker => async () => buffer = await echo(worker, buffer)));

  console.log('compatibility | omapp | JSC');
  for (const [name, value, check] of [
    ['Error.cause', new Error('oops', { cause: { id: 1 } }), v => v.cause?.id === 1],
    ['Blob', new Blob(['abc']), v => v instanceof Blob && v.size === 3],
    ['DOMException', new DOMException('msg', 'AbortError'), v => v instanceof DOMException && v.name === 'AbortError'],
  ]) {
    const results = [structuredClone, v => benchEncode(v, true)].map(clone => {
      try { return check(clone(value)) ? 'ok' : 'changed'; } catch { return 'rejected'; }
    });
    console.log(name, ...results);
    assert.equal(results[0], 'ok');
  }
  const marked = {};
  markAsUncloneable(marked);
  assert.throws(() => structuredClone(new Set([marked])), { name: 'DataCloneError' });
}

const fail = error => { console.error(error.stack || error); app.exit(1); };
current.on('error', fail);
binary.on('error', fail);
native.on('error', fail);
run().finally(() => powerSaveBlocker.stop(blocker)).then(() => app.exit(), fail);
