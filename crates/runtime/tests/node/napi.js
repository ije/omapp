const assert = (value, message) => { if (!value) throw Error(message); };
const addon = __omappLoadAddon('fixture/addon.node');
assert(addon === __omappLoadAddon('fixture/addon.node'), 'addon cache');
assert(addon.add(20, 21) === 42, 'numbers and callback data');
assert(addon.text('你好') === '你', 'UTF-8 truncation');
assert(addon.text('a\0b') === 'a\0b', 'embedded null');
const bytes = new Uint8Array([1,2,3,4]);
const copy = addon.mutate(bytes.subarray(1, 3));
assert(bytes.join() === '1,3,4,4' && copy.join() === '3,4', 'buffer offsets and copying');
assert(Buffer.isBuffer(copy) && copy.toString('base64') === 'AwQ=', 'addon buffers are Node buffers');
for (const View of [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array,
                    Float16Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array, DataView]) {
  const backing = new Uint8Array(32), view = new View(backing.buffer, 8, 2), length = view.byteLength;
  Object.defineProperty(view, 'byteLength', { value: 1 });
  assert(addon.isBuffer(view) && addon.mutate(view).length === length, View.name + ' byte length');
  assert(backing.every((v, i) => v === +(i >= 8 && i < 8 + length)), View.name + ' byte range');
  const empty = new View(backing.buffer, 8, 0);
  assert(addon.isBuffer(empty) && addon.mutate(empty).length === 0, 'empty ' + View.name);
}
for (const value of [bytes.buffer, {}, Object.create(DataView.prototype), new Proxy(bytes, {})]) {
  assert(!addon.isBuffer(value), 'expected a non-view');
  let rejected = false;
  try { addon.mutate(value); } catch (error) { rejected = error.code === 'ERR_FIXTURE'; }
  assert(rejected, 'buffer info requires a view');
}
const viewBytes = new Uint8Array([1, 2, 3, 4]);
assert(addon.view(new DataView(viewBytes.buffer, 1, 2)) === 2 && viewBytes.join() === '1,3,4,4', 'dataview info');
for (const fake of [{ __proto__: DataView.prototype, buffer: 1 }, { __proto__: DataView.prototype, buffer: viewBytes.buffer, byteOffset: 2, byteLength: 1e9 }]) {
  let rejected = false;
  try { addon.view(fake); } catch (error) { rejected = error.code === 'ERR_FIXTURE'; }
  assert(rejected, 'spoofed dataview');
}
assert(addon.int64(-42.9) === -42 && addon.int64(Infinity) === 0 && addon.int64(NaN) === 0, 'int64 conversion');
assert(addon.call(value => addon.add(value, 2), 3) === 6, 'reentrant callbacks');
const error = new Error('caught');
assert(addon.caught(() => { throw error; }) === error, 'pending exceptions');
assert(addon.scoped() === 'escaped', 'escaped handle');
const object = {};
assert(addon.reference(object) === object, 'reference identity');
assert(addon.bigint(-9223372036854775808n) === -9223372036854775808n, 'signed bigint');
let failed = false;
try { addon.add('wrong', 1); } catch(error) { failed = error instanceof TypeError && error.code === 'ERR_FIXTURE'; }
assert(failed, 'native exceptions');
const counter = new addon.Counter();
assert(counter instanceof addon.Counter && counter.increment() === 1 && counter.increment() === 2, 'wrapped class');
assert(addon.state() === 1, 'context instance data');
globalThis.napiPromise = false;
addon.promise(42).then(value => { globalThis.napiPromise = value === 42; });
const node8 = addon.node8({ b: 1, 2: 2, [Symbol('s')]: 3, __proto__: { inherited: 1 } }, function (name) { return this.b + ':' + name; });
assert(node8.major === 24 && node8.noLoop === 1 && node8.detached === 1 && node8.mismatch === 1 && node8.memory === 1, 'Node-API 8 helpers');
assert(node8.keys.length === 2 && node8.keys[0] === 2 && node8.keys[1] === 'b', 'all property names');
assert(node8.words === -(2n ** 64n + 1n), 'bigint words');
assert(node8.needed === 1, 'a short buffer still reports the words a bigint needs');
assert(node8.called === '1:fixture', 'make callback');
assert(node8.status === 6 && node8.message === 'A number was expected', 'last error info');
const shared = new Uint8Array([1, 2, 3, 4]);
const node10 = addon.node10(shared.buffer);
assert(node10.version === 10 && process.versions.napi === '10', 'Node-API version');
assert(node10.symbol === Symbol.for('fixture'), 'registered symbol');
assert(node10.error instanceof SyntaxError && node10.error.message === 'bad syntax', 'syntax error');
assert(node10.file.startsWith('file:///') && node10.file.endsWith('.node'), 'module file name');
assert(node10.key === 'key' && node10.external === 'latin1' && node10.copied === 1, 'property key and external string');
assert(Buffer.isBuffer(node10.buffer) && node10.buffer.buffer === shared.buffer && node10.buffer.join() === '2,3' && node10.notBuffer === 19, 'buffer from arraybuffer');
assert(node10.primitive === 'bad syntax' && node10.emptied === 1, 'reference to a primitive');
globalThis.threadsafeValues = [];
globalThis.threadsafeStart = addon.threadsafeCount();
addon.threadsafe(value => threadsafeValues.push(value));
addon.work();
