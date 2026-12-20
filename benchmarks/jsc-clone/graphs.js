import assert from 'node:assert/strict';

export function graphCases(rows) {
  const early = {}, late = { rows };
  early.self = early;
  early.rows = rows;
  late.self = late;
  const cyclic = v => v.self === v && v.rows.length === rows.length && v.rows.at(-1).id === rows.length - 1;
  const leaf = { id: 7 }, shared = Array(5000).fill(leaf);
  const set = new Set(Array.from({ length: 5000 }, (_, i) => i));
  set.add(set);
  const bytes = new Uint8Array(1024 * 1024).fill(42);
  return [
    ['set', set, 5, 1, v => v.size === 5001 && v.has(4999) && v.has(v)],
    ['cycle-first', early, 1, 1, cyclic],
    ['cycle-last', late, 1, 1, cyclic],
    ['shared', shared, 5, 1, v => v.length === 5000 && v[0] === v.at(-1) && v[0].id === 7],
    ['small-mixed', { id: 7n, bytes: bytes.slice(0, 3) }, 500, 20, v => v.id === 7n && v.bytes[2] === 42],
    ['wrapped-bytes', { bytes }, 10, 3, v => v.bytes.buffer !== bytes.buffer && v.bytes.length === bytes.length && v.bytes.at(-1) === 42],
  ];
}

export async function checkGraphs(encode, echo, selective) {
  const item = { id: 1 };
  assert.equal(encode([item]).text, '{"p":[{"id":1}]}');
  const binary = value => encode(value).text === '1';
  assert.ok(!binary(Array(8).fill(item)));
  assert.equal(binary(Array(9).fill(item)), selective);
  assert.equal(binary({ nested: new Set([1]) }), selective);
  assert.ok(!binary({ item, selected: item, bytes: new Uint8Array(3) }));
  const cycle = {};
  cycle.self = cycle;
  assert.ok(!binary(cycle));
  assert.ok(!binary([Array(2000).fill(1), new Map()]));
  const graph = new Map();
  const bytes = new Uint8Array([7, 8, 9]);
  graph.set(graph, [bytes, bytes.subarray(1), bytes.buffer]);
  assert.equal(binary(graph), selective);
  assert.equal(binary(new Set([new Uint8Array(16384)])), selective);
  assert.ok(!binary(new Set([new Uint8Array(16385)])));
  assert.ok(!binary(new Set([new ArrayBuffer(4, { maxByteLength: 8 })])));
  if (selective) assert.equal(benchGraph(new Set([new SharedArrayBuffer(4)])), undefined);
  const copy = await echo(graph);
  const [full, tail, buffer] = copy.get(copy);
  assert.ok(full.buffer === buffer && tail.buffer === buffer && buffer !== bytes.buffer);
  assert.ok(tail.byteOffset === 1 && tail[1] === 9 && bytes[2] === 9);

  // If native code reads the getter before declining the graph, fallback will read it twice.
  let reads = 0;
  const getter = { get n() { return ++reads; } };
  const mixed = new Map([[1, getter], [2, getter], [3, new Blob(['abc'])]]);
  if (selective) assert.equal(benchGraph(mixed), undefined);
  assert.equal(reads, 0);
  const local = structuredClone(mixed);
  const remote = await echo(mixed);
  assert.ok(reads === 2 && local.get(1).n === 1 && remote.get(1).n === 2);
  assert.ok(remote.get(1) === remote.get(2) && remote.get(3) instanceof Blob && remote.get(3).size === 3);
  const date = new Date(5);
  const dates = new Map([[date, date]]);
  assert.ok(!binary(dates));
  const [[key, value]] = await echo(dates);
  assert.ok(key === value && key.getTime() === 5);
  const view = new Uint8Array([42]);
  const [moved] = structuredClone(new Set([view]), { transfer: [view.buffer] });
  assert.ok(view.buffer.detached && moved[0] === 42);
  const array = [1, 2];
  Object.defineProperty(array, 1, { get() { return ++reads; } });
  if (selective) assert.equal(benchGraph(new Set([array])), undefined);
  assert.equal((await echo(array))[1], 3);
  assert.equal(reads, 3);
  const sparse = [, undefined, -0, NaN, 3n];
  const cloned = await echo(sparse);
  assert.ok(!(0 in cloned) && 1 in cloned && Object.is(cloned[2], -0) && Number.isNaN(cloned[3]) && cloned[4] === 3n);
  assert.throws(() => structuredClone({ fn() {} }), { name: 'DataCloneError' });
  assert.throws(() => structuredClone({ get x() { throw Error('stop'); } }), /stop/);
  console.log('Graph compatibility checks passed');
}
