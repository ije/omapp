'use strict';
globalThis.__omappWorkers = (call, nativeAccess, task, fail, each, blobs, take, jsExecute, eventState, errorPlace, clonePlain) => {
  const internal = globalThis.__omappInternal;
  const cryptoCodec = globalThis.__omappCryptoCodec, { decode: decodeBytes } = globalThis.__omappBytes, transformOf = globalThis.__omappTransformOf;
  delete globalThis.__omappTransformOf;
  const stringify = JSON.stringify.bind(JSON), parse = JSON.parse.bind(JSON);
  delete globalThis.__omappCryptoCodec;
  if (!nativeAccess) delete globalThis.__omappBytes;
  const fresh = new WeakSet();
  // `take` moves the memory of an ArrayBuffer out of this thread, or shares the value. It gives a number for the
  // native side, or undefined when it can't, like for the memory of a WebAssembly instance that is not shared.
  const shared = value => globalThis.SharedArrayBuffer !== undefined && value instanceof SharedArrayBuffer;
  // A compiled module and a shared memory are the same object in every thread that gets them.
  const wasm = value => globalThis.WebAssembly !== undefined && (value instanceof WebAssembly.Memory || value instanceof WebAssembly.Module);
  const uncloneable = () => { throw new DOMException('An object could not be cloned.', 'DataCloneError'); }, detached = () => { throw new DOMException('An ArrayBuffer is detached and could not be cloned.', 'DataCloneError'); };
  // Dropped files keep their index on the way to the preload script, for `webUtils.getPathForFile()`.
  const files = new WeakMap(), boxes = [Number, String, Boolean, BigInt];
  // Clone text can come from a page, so its names find classes only in these fixed lists, never on `globalThis`.
  const errors = Object.assign(Object.create(null), { EvalError, RangeError, ReferenceError, SyntaxError, TypeError, URIError });
  const TypedArray = Object.getPrototypeOf(Uint8Array), typedName = Object.getOwnPropertyDescriptor(TypedArray.prototype, Symbol.toStringTag).get;
  // Values of the first format name subclasses too, like `Buffer`.
  const views = Object.assign(Object.create(null), { DataView, Buffer: Uint8Array });
  for (const name of ['Int8Array', 'Uint8Array', 'Uint8ClampedArray', 'Int16Array', 'Uint16Array', 'Int32Array', 'Uint32Array', 'Float16Array', 'Float32Array', 'Float64Array', 'BigInt64Array', 'BigUint64Array']) if (globalThis[name]) views[name] = globalThis[name];
  let uncloneables = null, untransferables = null;
  // Avoid inherited setters, including __proto__.
  const put = (result, key, value) => {
    if (key in result) Object.defineProperty(result, key, { value, enumerable: true, writable: true, configurable: true });
    else result[key] = value;
  };
  // DOMMatrix, DOMPoint, DOMRect and DOMQuad clone as in Chrome, with their read-only kinds.
  const geometry = ['DOMMatrix', 'DOMMatrixReadOnly', 'DOMPoint', 'DOMPointReadOnly', 'DOMRect', 'DOMRectReadOnly', 'DOMQuad'];
  // Until a page worker loads the DOM script, it has no value of these classes, and a read of the names would load it.
  const isDom = (value, name) => !internal.__omappDomWaits && globalThis[name] !== undefined && value instanceof globalThis[name];
  const geometryOf = value => {
    const name = geometry.find(name => isDom(value, name));
    if (!name) return null;
    if (name[3] === 'M') return [name, [...value.toFloat64Array()], value.is2D];
    if (name === 'DOMQuad') return [name, [value.p1, value.p2, value.p3, value.p4].flatMap(p => [p.x, p.y, p.z, p.w])];
    return [name, name[3] === 'R' ? [value.x, value.y, value.width, value.height] : [value.x, value.y, value.z, value.w]];
  };
  const geometryFrom = ([, name, values, flat]) => {
    const Type = geometry.includes(name) && globalThis[name];
    if (!Type) throw new DOMException('Invalid clone data', 'DataCloneError');
    if (name[3] === 'M') return new Type(flat ? [0, 1, 4, 5, 12, 13].map(i => values[i]) : values);
    if (name !== 'DOMQuad') return new Type(...values);
    const points = [0, 4, 8, 12].map(i => ({ x: values[i], y: values[i + 1], z: values[i + 2], w: values[i + 3] }));
    return new Type(...points);
  };
  // The cross-realm transform streams of the Streams standard: the two ends of a transferred stream talk over a port.
  const noop = () => {};
  const post = (port, type, value) => { const message = Object.create(null); message.type = type; message.value = value; port.postMessage(message); };
  const postOrError = (port, type, value) => { try { post(port, type, value); } catch (error) { post(port, 'error', error); throw error; } };
  const cloneError = () => new DOMException('A message could not be deserialized', 'DataCloneError');
  const crossReadable = port => {
    let controller;
    const run = fn => { try { fn(); } catch {} };
    port.onmessage = ({ data }) => {
      if (data?.type === 'chunk') run(() => controller.enqueue(data.value));
      else if (data?.type === 'close') { run(() => controller.close()); port.close(); }
      else if (data?.type === 'error') { controller.error(data.value); port.close(); }
    };
    port.onmessageerror = () => { const error = cloneError(); post(port, 'error', error); controller.error(error); port.close(); };
    return new ReadableStream({
      start(c) { controller = c; },
      pull() { post(port, 'pull'); },
      cancel(reason) { try { postOrError(port, 'error', reason); } finally { port.close(); } },
    }, { highWaterMark: 0 });
  };
  const crossWritable = port => {
    let controller, backpressure = Promise.withResolvers();
    const release = () => { backpressure?.resolve(); backpressure = undefined; };
    port.onmessage = ({ data }) => {
      if (data?.type === 'pull') release();
      else if (data?.type === 'error') { controller.error(data.value); release(); }
    };
    port.onmessageerror = () => { const error = cloneError(); post(port, 'error', error); controller.error(error); port.close(); };
    return new WritableStream({
      start(c) { controller = c; },
      async write(chunk) {
        await backpressure?.promise;
        backpressure = Promise.withResolvers();
        try { postOrError(port, 'chunk', chunk); } catch (error) { port.close(); throw error; }
      },
      close() { post(port, 'close'); port.close(); },
      abort(reason) { try { postOrError(port, 'error', reason); } finally { port.close(); } },
    }, { highWaterMark: 1 });
  };
  // The runtime and the engine give the classes of platform objects a tag that can't be written, and such objects
  // can't be cloned. A class of the app has a getter or a writable tag, and its objects clone as plain objects.
  const ordinary = value => {
    for (let proto = Object.getPrototypeOf(value); proto && proto !== Object.prototype; proto = Object.getPrototypeOf(proto)) {
      const tag = Object.getOwnPropertyDescriptor(proto, Symbol.toStringTag);
      if (tag) return tag.get ? typeof globalThis[tag.get.call(value)] !== 'function' : tag.writable;
    }
    return true;
  };
  // A view without a fixed length follows the size of its resizable buffer. Only a change of the size shows it.
  const tracks = view => {
    const buffer = view.buffer, size = buffer.byteLength, length = view.byteLength, step = view.BYTES_PER_ELEMENT ?? 1;
    if (!buffer.resizable || size - view.byteOffset - length >= step) return false;
    if (size + step <= buffer.maxByteLength) { buffer.resize(size + step); const grown = view.byteLength !== length; buffer.resize(size); return grown; }
    if (size < step) return true;
    const tail = new Uint8Array(buffer.slice(size - step));
    buffer.resize(size - step);
    const cut = view.byteLength !== length;
    buffer.resize(size); new Uint8Array(buffer).set(tail, size - step);
    return cut;
  };
  // `extend` gives the node of a value that only the context bridge can send, like a function or a long string, or undefined.
  // `local` is a clone in this thread: a transferred port goes in `buffers` as it is.
  const encode = (value, buffers, transfer, extend, local) => {
    const seen = new Map(), nodes = [], shapes = [], piped = [];
    // A transferred stream goes as a port of a new channel. The ends here pipe into it after the whole value.
    const pipe = (kind, stream) => {
      const { port1, port2 } = new MessageChannel();
      piped.push(kind, stream, port1);
      return local ? buffers.push(port2) - 1 : port2._wire();
    };
    // Within a run of plain data, null introduces an array length, a negative key-list
    // number or another null for a literal null. Special values keep their graph tags.
    let count = 0, names, shape;
    const write = (data, value) => {
      if (value === null) { data.push(null, null); return; }
      const type = typeof value;
      if (type === 'string' && !(extend && value.length >= 4096) || type === 'boolean' || type === 'number' && (local || Number.isFinite(value) && !Object.is(value, -0))
          || local && (type === 'undefined' || type === 'bigint')) {
        data.push(value);
        return;
      }
      if (type === 'object' && !seen.has(value) && !uncloneables?.has(value)) {
        const proto = Object.getPrototypeOf(value);
        if (proto === Object.prototype || proto === null || proto === Array.prototype && Array.isArray(value)) {
          record(value, data);
          return;
        }
      }
      data.push(visit(value));
    };
    const record = (value, data = []) => {
      // Negative numbers in seen refer to records in traversal order. Other numbers index nodes.
      seen.set(value, -1 - count++);
      if (Array.isArray(value)) {
        const length = value.length;
        data.push(null, length);
        for (let i = 0; i < length; i++) {
          if (Object.hasOwn(value, i)) write(data, value[i]); else data.push({ h: true });
        }
      } else {
        const keys = Object.keys(value);
        let same = names && keys.length === names.length;
        for (let i = 0; same && i < keys.length; i++) same = keys[i] === names[i];
        if (!same) { names = keys; shape = -shapes.push(keys); }
        data.push(null, shape);
        for (let i = 0; i < keys.length; i++) write(data, value[keys[i]]);
      }
      return data;
    };
    const visit = value => {
      const type = typeof value;
      if (type === 'number') return Number.isFinite(value) && !Object.is(value, -0) ? value : { n: Object.is(value, -0) ? '-0' : String(value) };
      if (type === 'string') { const node = extend && value.length >= 4096 ? extend(value) : undefined; return node ? { r: nodes.push(node) - 1 } : value; }
      if (type === 'boolean' || value === null) return value;
      if (type === 'undefined') return { u: true };
      if (type === 'bigint') return { b: String(value) };
      if (type === 'symbol' || type === 'function' && !extend) uncloneable();
      const ref = seen.get(value);
      if (ref !== undefined) return ref < 0 ? { t: -1 - ref } : { r: ref };
      if (uncloneables?.has(value)) throw new DOMException('Cannot clone object of unsupported type.', 'DataCloneError');
      const proto = Object.getPrototypeOf(value);
      if (Array.isArray(value)) {
        if (proto !== Array.prototype && !ordinary(value)) uncloneable();
        return { d: record(value) };
      }
      if (proto === Object.prototype || proto === null) return { d: record(value) };
      const id = nodes.length; seen.set(value, id); nodes.push(null);
      let node, box;
      if (extend && (node = extend(value)) !== undefined);
      else if (type === 'function') uncloneable();
      else if (globalThis.CryptoKey && value instanceof CryptoKey) node = ['crypto', cryptoCodec.encode(value)];
      else if (internal.__omappKeyObjects?.is(value)) node = ['keyobject', internal.__omappKeyObjects.encode(value)];
      else if (isDom(value, 'ImageBitmap')) { const [width, height, bytes] = value._wire(); fresh.add(bytes.buffer); node = ['bitmap', width, height, visit(bytes.buffer)]; }
      else if (isDom(value, 'ElementImage')) { const [size, bytes] = value._wire(); fresh.add(bytes.buffer); node = ['element', size, visit(bytes.buffer)]; }
      else if (isDom(value, 'OffscreenCanvas')) { if (!transfer?.includes(value)) throw new DOMException('An OffscreenCanvas must be transferred', 'DataCloneError'); node = ['offscreen', ...value._wire()]; }
      else if (value instanceof MessagePort) node = transfer?.includes(value) ? ['port', local ? buffers.push(value) - 1 : value._wire()] : uncloneable();
      else if (value instanceof ArrayBuffer) node = value.detached ? detached() : ['buffer', buffers ? buffers.push(value) - 1 : new Uint8Array(value).toBase64(), ...value.resizable ? [value.maxByteLength] : []];
      else if (shared(value)) node = ['buffer', buffers ? buffers.push(value) - 1 : uncloneable()];
      else if (wasm(value)) node = ['wasm', buffers ? buffers.push(value) - 1 : uncloneable()];
      else if (ArrayBuffer.isView(value)) node = ['view', typedName.call(value) ?? 'DataView', visit(value.buffer), value.byteOffset, tracks(value) ? null : value.byteLength];
      else if (value instanceof Date) node = ['date', visit(value.getTime())];
      else if (value instanceof RegExp) node = ['regexp', value.source, value.flags];
      else if (value instanceof Map) node = ['map', [...value].map(([k, v]) => [visit(k), visit(v)])];
      else if (value instanceof Set) node = ['set', [...value].map(visit)];
      else if (value instanceof DOMException) node = ['dom', value.name, value.message];
      // As in Chrome, a clone keeps the own message and cause, and its prototype only for the standard names.
      else if (value instanceof Error) { const message = Object.getOwnPropertyDescriptor(value, 'message'), cause = Object.getOwnPropertyDescriptor(value, 'cause'), { name, stack } = value; node = ['error', typeof name === 'string' && errors[name] ? name : 'Error', message && 'value' in message ? String(message.value) : null, typeof stack === 'string' ? stack : null, ...cause && 'value' in cause ? [visit(cause.value)] : []]; }
      else if ((box = boxes.find(Type => value instanceof Type))) node = ['boxed', visit(box.prototype.valueOf.call(value))];
      else if (value instanceof Blob) node = ['blob', value.type, visit(blobs.bytes(value)), value.name ?? null, value.lastModified ?? null, files.get(value) ?? null];
      else if (isDom(value, 'ImageData')) node = ['pixels', visit(value.data), value.width, value.height];
      else if (isDom(value, 'FileList')) node = ['files', Array.from(value, visit)];
      else if (value instanceof ReadableStream || value instanceof WritableStream || value instanceof TransformStream) {
        if (!transfer?.includes(value)) uncloneable();
        node = value instanceof ReadableStream ? ['stream', 'r', pipe('r', value)] : value instanceof WritableStream ? ['stream', 'w', pipe('w', value)] : ['stream', 't', pipe('r', value.readable), pipe('w', value.writable)];
      }
      else if ((box = geometryOf(value))) node = ['geometry', box[0], box[1].map(visit), box[2]];
      else if (ordinary(value)) { nodes.pop(); return { d: record(value) }; }
      else uncloneable();
      nodes[id] = node; return { r: id };
    };
    const wire = { value: visit(value), nodes };
    if (shapes.length) wire.shapes = shapes;
    for (let i = 0; i < piped.length; i += 3) {
      const stream = piped[i + 1], port = piped[i + 2];
      if (piped[i] === 'r') stream.pipeTo(crossWritable(port)).catch(noop); else crossReadable(port).pipeTo(stream).catch(noop);
    }
    if (transfer?.some(item => item instanceof MessagePort)) wire.ports = transfer.filter(item => item instanceof MessagePort).map(visit);
    if (!nodes.length && (wire.value === null || typeof wire.value !== 'object')) return { p: wire.value };
    return wire;
  };
  const serialize = (value, buffers, transfer, extend) => stringify(encode(value, buffers, transfer, extend));
  const failure = (name, message) => Object.assign(new (errors[name] ?? Error)(message), { name });
  // `revive` makes the value of a node that `extend` gave.
  // The ports of the last decoded message, for its `ports`.
  let portsOf = [];
  const decode = (wire, buffers, revive) => {
    portsOf = [];
    if (!wire) return undefined;
    if (!wire.nodes) return wire.p;
    const created = new Map(), records = [];
    let received;
    const portOf = item => typeof item === 'number' ? (received ??= buffers())[item]._moved() : MessagePort._remote(item);
    const visit = value => {
      if (value === null || typeof value !== 'object') return value;
      // An object has one own tag. A page can add other names to `Object.prototype`.
      let tag;
      for (tag in value) break;
      if (tag === 'd') {
        const data = value.d;
        if (!Array.isArray(data)) throw cloneError();
        let pos = 0;
        const read = () => {
          const item = data[pos++];
          if (item !== null) return typeof item === 'object' ? visit(item) : item;
          const tag = data[pos++];
          if (tag === null) return null;
          if (!Number.isInteger(tag)) throw cloneError();
          if (tag >= 0) {
            if (tag > data.length - pos) throw cloneError();
            const result = new Array(tag);
            records.push(result);
            for (let i = 0; i < tag; i++) {
              if (data[pos] !== null && typeof data[pos] === 'object' && Object.hasOwn(data[pos], 'h')) { pos++; continue; }
              const child = read();
              if (i in result) put(result, i, child); else result[i] = child;
            }
            return result;
          }
          const keys = wire.shapes?.[-tag - 1], result = {};
          if (!Array.isArray(keys) || keys.length > data.length - pos) throw cloneError();
          records.push(result);
          for (let i = 0; i < keys.length; i++) put(result, keys[i], read());
          return result;
        };
        const result = read();
        if (pos !== data.length) throw cloneError();
        return result;
      }
      if (tag === 't') {
        if (!Number.isInteger(value.t) || !Object.hasOwn(records, value.t)) throw cloneError();
        return records[value.t];
      }
      if (tag === 'u') return undefined;
      if (tag === 'b') return BigInt(value.b);
      if (tag === 'n') return value.n === '-0' ? -0 : Number(value.n);
      const id = value.r;
      if (created.has(id)) return created.get(id);
      const node = wire.nodes[id]; let result;
      switch (node[0]) {
        case 'crypto': result = cryptoCodec.decode(node[1]); break;
        case 'keyobject': if (!internal.__omappKeyObjects) throw new DOMException('Invalid clone data', 'DataCloneError'); result = internal.__omappKeyObjects.decode(node[1]); break;
        case 'bitmap': result = ImageBitmap._revive(node[1], node[2], new Uint8Array(visit(node[3]))); break;
        case 'offscreen': result = OffscreenCanvas._revive(node[1], node[2], node[3]); break;
        case 'element': result = ElementImage._revive(node[1], new Uint8Array(visit(node[2]))); break;
        case 'buffer': result = typeof node[1] === 'number' ? (received ??= buffers())[node[1]].buffer : (typeof node[1] === 'string' ? decodeBytes(node[1]) : new Uint8Array(node[1])).buffer; if (node[2] != null && !result.resizable) { const bytes = new Uint8Array(result); result = new ArrayBuffer(bytes.length, { maxByteLength: node[2] }); new Uint8Array(result).set(bytes); } break;
        case 'view': {
          const buffer = visit(node[2]), Type = views[node[1]];
          if (!Type) throw new DOMException('Invalid clone data', 'DataCloneError');
          result = node[4] === null ? new Type(buffer, node[3]) : Type === DataView ? new DataView(buffer, node[3], node[4]) : new Type(buffer, node[3], node[4] / Type.BYTES_PER_ELEMENT);
          break;
        }
        case 'date': result = new Date(visit(node[1])); break;
        case 'regexp': result = new RegExp(node[1], node[2]); break;
        case 'map': result = new Map(); break;
        case 'set': result = new Set(); break;
        case 'array': result = []; break;
        case 'record':
        case 'object': result = {}; break;
        case 'dom': result = new DOMException(node[2], node[1]); break;
        // As in Chrome, an error without a stack gets none, not the frames of this decode.
        case 'error': result = new (errors[node[1]] ?? Error)(node[2] ?? undefined); if (node[3] === null) delete result.stack; else result.stack = node[3]; break;
        case 'boxed': result = Object(visit(node[1])); break;
        case 'wasm': result = (received ??= buffers())[node[1]]; break;
        case 'blob': result = node[3] === null ? new Blob([visit(node[2])], { type: node[1] }) : new File([visit(node[2])], node[3], { type: node[1], lastModified: node[4] }); if (node[5] != null) files.set(result, node[5]); break;
        case 'files': result = node[1].map(visit); if (globalThis.FileList) result = FileList._revive(result); break;
        case 'pixels': result = new ImageData(visit(node[1]), node[2], node[3]); break;
        case 'geometry': result = geometryFrom([, node[1], node[2].map(visit), node[3]]); break;
        case 'port': result = portOf(node[1]); break;
        case 'stream': result = node[1] === 'r' ? crossReadable(portOf(node[2])) : node[1] === 'w' ? crossWritable(portOf(node[2])) : transformOf(crossReadable(portOf(node[2])), crossWritable(portOf(node[3]))); break;
        default: if (!revive) throw new DOMException('Invalid clone data', 'DataCloneError'); result = revive(node);
      }
      created.set(id, result);
      // Older IndexedDB records store shared key lists or key/value pairs.
      if (node[0] === 'record') {
        const keys = typeof node[1] === 'number' ? wire.nodes[node[1]][1] : node[1];
        if (!Array.isArray(keys) || keys.length !== node.length - 2) throw cloneError();
        for (let i = 0; i < keys.length; i++) put(result, keys[i], visit(node[i + 2]));
      }
      if (node[0] === 'map') for (const [k, v] of node[1]) result.set(visit(k), visit(v));
      if (node[0] === 'set') for (const v of node[1]) result.add(visit(v));
      if (node[0] === 'array') for (const v of node[1]) if (v !== null && typeof v === 'object' && Object.hasOwn(v, 'h')) result.length++; else result.push(visit(v));
      if (node[0] === 'object') for (const [k, v] of node[1]) put(result, k, visit(v));
      if (node[0] === 'error' && node.length > 4) Object.defineProperty(result, 'cause', { value: visit(node[4]), writable: true, configurable: true });
      return result;
    };
    const value = visit(wire.value);
    if (wire.ports) portsOf = wire.ports.map(visit);
    return value;
  };
  const transfers = options => {
    const list = Array.isArray(options) ? options : options?.transfer;
    if (list == null) return [];
    if (typeof list !== 'object' || typeof list[Symbol.iterator] !== 'function') throw new TypeError('The transfer list cannot be converted to a sequence.');
    const values = Array.from(list);
    const stream = v => v instanceof ReadableStream || v instanceof WritableStream || v instanceof TransformStream;
    if (new Set(values).size !== values.length || values.some(v => !(v instanceof ArrayBuffer) && !(v instanceof MessagePort && !(v instanceof RemotePort)) && !stream(v) && !isDom(v, 'ImageBitmap') && !isDom(v, 'OffscreenCanvas') && !isDom(v, 'ElementImage'))) throw new DOMException('Only ArrayBuffer, MessagePort, ImageBitmap, ElementImage and OffscreenCanvas can be transferred', 'DataCloneError');
    if (values.some(v => untransferables?.has(v))) throw new DOMException('Cannot transfer object of unsupported type.', 'DataCloneError');
    if (values.some(v => v instanceof ArrayBuffer && v.detached)) detached();
    if (values.some(v => v._gone || v._remote)) throw new DOMException('A MessagePort was already transferred', 'DataCloneError');
    if (values.some(v => stream(v) && (v instanceof TransformStream ? v.readable.locked || v.writable.locked || values.includes(v.readable) || values.includes(v.writable) : v.locked))) throw new DOMException('A locked stream cannot be transferred', 'DataCloneError');
    return values;
  };
  // Memory that the sender gives up, and shared memory, go as a number from `take`. The native side copies other
  // bytes during the call. A message that waits in JavaScript ('wait') needs its own copy, because the caller can
  // change its buffers before the message leaves. A message with several readers ('many') moves no memory,
  // because each reader needs its own.
  const message = (value, options, mode) => {
    const transfer = transfers(options), buffers = [], text = serialize(value, buffers, transfer);
    const wire = [text, ...buffers.map(buffer => {
      if (shared(buffer) || wasm(buffer)) return take(buffer) ?? uncloneable();
      if (!fresh.has(buffer) && !transfer.includes(buffer)) return new Uint8Array(mode === 'wait' ? buffer.slice(0) : buffer);
      // A small buffer is cheaper to copy than to move.
      return mode !== 'many' && buffer.byteLength > 16384 && take(buffer) || new Uint8Array(transfer.includes(buffer) ? buffer.transfer() : buffer);
    })];
    for (const item of transfer) if (item._detach) item._detach(); else if (item instanceof ArrayBuffer && !item.detached) item.transfer(0);
    return wire;
  };
  // A clone in the same thread keeps shared memory, moves what the transfer list gives and copies other buffers.
  const clone = (value, transfer) => {
    // The engine clones plain data and gives undefined for the rest.
    const plain = transfer?.length || uncloneables ? undefined : clonePlain(value);
    if (plain !== undefined) { portsOf = []; return plain; }
    const buffers = [], wire = encode(value, buffers, transfer, undefined, true);
    return decode(wire, () => buffers.map(buffer => wasm(buffer) || buffer instanceof MessagePort ? buffer : new Uint8Array(shared(buffer) || fresh.has(buffer) ? buffer : transfer?.includes(buffer) ? buffer.transfer() : buffer.slice(0))));
  };
  // A method has the name and the length of the standard function. An array is not an options object here.
  if (!globalThis.structuredClone) globalThis.structuredClone = { structuredClone(value, options = undefined) {
    required(arguments.length, 'structuredClone', options);
    const transfer = transfers({ transfer: options?.transfer }), result = clone(value, transfer);
    for (const item of transfer) if (item._detach) item._detach(); else if (item instanceof ArrayBuffer && !item.detached) item.transfer(0);
    return result;
  } }.structuredClone;
  globalThis.__omappStorageClone = { serialize, decode, clone };
  // The ports of the last clone, for the `ports` of a message event.
  internal.__omappClonedPorts = () => portsOf;
  // Events of the runtime are trusted, as in browsers.
  const trusted = event => { if (eventState) eventState(event).trust = true; return event; }, messageEvent = internal.__omappMessage;
  // Dispatches an event of a worker or a port, then calls the Node.js listeners of `on()`. A listener that throws
  // must not stop the events that follow it.
  const fire = (target, type, value, ports) => {
    target.dispatchEvent(type === 'message' ? messageEvent(type, { data: value, ports }) : trusted(type === 'error' ? new ErrorEvent(type, { error: value, message: value.message, filename: value.filename, lineno: value.lineno, colno: value.colno }) : new Event(type)));
    const listeners = target._listeners?.get(type);
    if (listeners) for (const listener of [...listeners]) try { listener(value); } catch (error) { fail(error); }
  };
  // As in Chrome, options are an object, and a transfer list in them is not null.
  const required = (count, name, options) => {
    if (!count) throw new TypeError(`Failed to execute '${name}': 1 argument required, but only 0 present.`);
    if (options != null && typeof options !== 'object' && typeof options !== 'function' || options?.transfer === null) throw new TypeError(`Failed to execute '${name}': The provided value is not of type 'StructuredSerializeOptions'.`);
  };
  // The Node.js API of workers and ports. Pages get the classes of browsers, without it.
  class Endpoint extends EventTarget {
    _listeners = new Map();
    _messageListeners = new Set();
    _referenced = true;
    addEventListener(type, listener, options) { super.addEventListener(type, listener, options); if (type === 'message' && listener && !options?.signal?.aborted) this._messageListeners.add(listener); }
    removeEventListener(type, listener, options) { super.removeEventListener(type, listener, options); if (type === 'message') this._messageListeners.delete(listener); }
    _add(type, listener, prepend) { const list = this._listeners.get(type) ?? []; if (prepend) list.unshift(listener); else list.push(listener); this._listeners.set(type, list); return this; }
    on(type, listener) { return this._add(type, listener); }
    _once(type, listener) { const once = (...args) => { this.off(type, once); listener(...args); }; once.listener = listener; return once; }
    once(type, listener) { return this._add(type, this._once(type, listener)); }
    prependListener(type, listener) { return this._add(type, listener, true); }
    prependOnceListener(type, listener) { return this._add(type, this._once(type, listener), true); }
    // As in Node.js, this removes the last match only, and a listener of once() by its own function too.
    off(type, listener) { const list = this._listeners.get(type), index = list?.findLastIndex(fn => fn === listener || fn.listener === listener) ?? -1; if (index >= 0) list.splice(index, 1); return this; }
    addListener(type, listener) { return this._add(type, listener); }
    removeListener(type, listener) { return this.off(type, listener); }
    removeAllListeners(type) { if (type === undefined) this._listeners.clear(); else this._listeners.delete(type); return this; }
    listenerCount(type) { return this._listeners.get(type)?.length ?? 0; }
    listeners(type) { return (this._listeners.get(type) ?? []).map(fn => fn.listener ?? fn); }
    rawListeners(type) { return [...this._listeners.get(type) ?? []]; }
    eventNames() { return [...this._listeners.keys()].filter(type => this._listeners.get(type).length); }
    setMaxListeners(count) { this._maxListeners = count; return this; }
    getMaxListeners() { return this._maxListeners ?? 10; }
    emit(type, value) { const count = this.listenerCount(type); fire(this, type, value); return count > 0; }
    ref() { this._referenced = true; return this; }
    unref() { this._referenced = false; return this; }
    hasRef() { return this._referenced; }
  }
  const Base = nativeAccess ? Endpoint : EventTarget;
  // The window script dispatches trusted events on the global object of a page worker.
  const toGlobal = event => internal.__omappGlobalEvent ? internal.__omappGlobalEvent(event) : dispatchEvent(trusted(event));
  // The stdio of `node:worker_threads` goes with the messages of the worker, as `{"s":fd}` and the bytes.
  let stdioTypes;
  const stdioOf = () => stdioTypes ??= (({ Readable, Writable }) => ({
    ReadableWorkerStdio: class ReadableWorkerStdio extends Readable { _read() {} },
    WritableWorkerStdio: class WritableWorkerStdio extends Writable {
      constructor(send) { super(); this._send = send; }
      _write(chunk, _encoding, callback) { this._send(new Uint8Array(chunk)); callback(); }
      _final(callback) { this._send(null); callback(); }
    },
  }))(globalThis.__omapp.stream);
  const stdio = {
    queue: [], reader: null, types: stdioOf,
    input(bytes) { if (this.reader) this.reader(bytes); else this.queue.push(bytes); },
    write: (fd, bytes) => call('web.worker.post', 0, `{"s":${fd}}`, bytes),
  };
  const info = call('web.worker.info'), sharedScope = typeof info.name === 'string', parentPort = info.main || sharedScope ? null : new Endpoint();
  // Decoded on first use: a KeyObject in the data needs node:crypto, which loads after this module.
  let started;
  const startData = () => started ??= decode(info.data && parse(info.data), () => call('web.worker.buffers')) ?? [], environment = () => startData()[1] ??= new Map();
  if (parentPort) {
    parentPort.postMessage = { postMessage(value, options = undefined) { required(arguments.length, 'postMessage', options); call('web.worker.post', 0, ...message(value, options)); } }.postMessage;
    parentPort.close = { close() { call('web.worker.close'); } }.close;
    // As in Node.js, a worker of `node:worker_threads` has only `parentPort`, and no global `postMessage`, `close` or `onmessage`.
    // The window script keeps these. The name of a dedicated worker is the last item of its start data.
    if (!info.node) {
      Object.assign(globalThis, { postMessage: parentPort.postMessage, close: parentPort.close });
      Object.defineProperty(globalThis, 'name', Object.getOwnPropertyDescriptor({ get name() { return `${startData()[3] ?? ''}`; }, set name(value) { Object.defineProperty(globalThis, 'name', { value, writable: true, enumerable: true, configurable: true }); } }, 'name'));
      internal.__omappHandlers(globalThis, ['message', 'messageerror']);
    }
    internal.__omappWorkerReceive = (text, _, buffers) => {
      const wire = parse(text);
      if (wire?.s === 0) return stdio.input(wire.e ? null : buffers[0]);
      const data = decode(wire, () => buffers), ports = portsOf;
      fire(parentPort, 'message', data, ports);
      if (!info.node) toGlobal(messageEvent('message', { data, ports }));
    };
  }
  // One worker per `AudioContext` owns the processor instances. Its first script is the first module.
  const audioScope = sampleRate => {
    const types = new Map(), nodes = new Map();
    let port;
    Object.assign(globalThis, {
      sampleRate, currentFrame: 0, currentTime: 0,
      AudioWorkletProcessor: class AudioWorkletProcessor {
        constructor() {
          if (!port) throw new TypeError('Illegal constructor');
          this.port = port;
          port = null;
        }
      },
      registerProcessor(name, type) {
        if (!name || types.has(name)) throw new DOMException('Invalid or duplicate processor', 'NotSupportedError');
        if (typeof type?.prototype?.process !== 'function') throw new TypeError('Expected a process method');
        types.set(name, type);
      }
    });
    globalThis.onmessage = ({ data: { id, url, name, options, input, frame, parameters, channel } }) => {
      try {
        if (url) {
          if (url !== location.href) importScripts(url);
          postMessage({ url, types: [...types].map(([key, type]) => [key, type.parameterDescriptors ?? []]) });
        } else if (channel) {
          port = channel;
          const Processor = types.get(name);
          nodes.set(id, new Processor(options));
          port = null;
        } else {
          const node = nodes.get(id);
          if (!node) return;
          const output = Array.from({ length: options }, () => new Float32Array(input[0].length));
          for (let i = 0; i < input[0].length; i += 128) {
            globalThis.currentFrame = frame + i;
            globalThis.currentTime = currentFrame / sampleRate;
            const block = data => data.subarray(i, i + 128);
            node.process([input.map(block)], output.length ? [output.map(block)] : [], parameters);
          }
          if (output.length) postMessage({ id, output, frame }, output.map(data => data.buffer));
        }
      } catch (error) {
        port = null;
        nodes.delete(id);
        postMessage({ url, id, error: String(error) });
      }
    };
  };
  // As in browsers, the location of a page worker is the URL of its script.
  if (parentPort && !nativeAccess && !info.node || sharedScope) {
    const href = `${info.url ?? startData()[4] ?? 'about:blank'}`, url = new URL(href);
    class WorkerLocation {
      constructor(token) { if (token !== info) throw new TypeError('Illegal constructor'); }
      get href() { return href; }
      get origin() { return url.protocol === 'data:' ? 'null' : url.protocol === 'app:' ? 'app://app' : url.origin; }
      toString() { return href; }
    }
    for (const key of ['protocol', 'host', 'hostname', 'port', 'pathname', 'search', 'hash']) Object.defineProperty(WorkerLocation.prototype, key, { get: () => url[key], configurable: true });
    for (const key of Object.getOwnPropertyNames(WorkerLocation.prototype)) if (key !== 'constructor') Object.defineProperty(WorkerLocation.prototype, key, { enumerable: true });
    Object.defineProperty(WorkerLocation.prototype, Symbol.toStringTag, { value: 'WorkerLocation', configurable: true });
    // The window scripts run after this, so the worker scope takes these when the worker starts. The global object
    // is a `DedicatedWorkerGlobalScope` or a `SharedWorkerGlobalScope`, as in browsers. Its prototype can't change,
    // so `instanceof` asks the interfaces.
    internal.__omappWorkerGlobal = () => {
      const location = new WorkerLocation(info), name = sharedScope ? 'SharedWorkerGlobalScope' : 'DedicatedWorkerGlobalScope';
      class WorkerGlobalScope extends EventTarget {
        constructor() { throw new TypeError('Illegal constructor'); }
        static [Symbol.hasInstance](value) { return value === globalThis || Function.prototype[Symbol.hasInstance].call(this, value); }
      }
      const Scope = { [name]: class extends WorkerGlobalScope {} }[name];
      Object.defineProperty(globalThis, 'constructor', { value: Scope, writable: true, configurable: true });
      for (const Type of [WorkerGlobalScope, Scope]) {
        Object.defineProperty(Type.prototype, Symbol.toStringTag, { value: Type.name, configurable: true });
        Object.defineProperty(globalThis, Type.name, { value: Type, writable: true, configurable: true });
      }
      Object.defineProperty(globalThis, Symbol.toStringTag, { value: name, configurable: true });
      delete globalThis.Window;
      for (const name of ['Location', 'History', 'history', 'navigation', 'Navigation', 'NavigationHistoryEntry', 'NavigationDestination', 'NavigationTransition', 'NavigationActivation', 'NavigateEvent', 'NavigationCurrentEntryChangeEvent', 'NavigationPrecommitController']) delete globalThis[name];
      Object.defineProperty(globalThis, 'WorkerLocation', { value: WorkerLocation, writable: true, configurable: true });
      Object.defineProperty(globalThis, 'location', { get: () => location, enumerable: true, configurable: true });
      if (startData()[5]) audioScope(startData()[5]);
    };
    // A module worker imports its script. A script that does not load, or does not parse, gives the `Worker` an
    // `error` event with no details, and the worker ends. An exception of the module goes to `reportError()`.
    internal.__omappModuleWorker = promise => promise.then(undefined, error => {
      // The flag 16 marks the place of a syntax error. Code of `eval()` has no file.
      const [file, , , flags] = errorPlace(error);
      if (!internal.__omappImportFailures.has(error) && !(flags & 16 && file !== '<anonymous>')) return globalThis.reportError(error);
      call('web.worker.failed', String(error?.message));
      call('web.worker.close');
    });
  }
  // Classic page workers run other scripts at once, in their global scope. A blob: URL must come from this worker.
  if (parentPort && !nativeAccess || sharedScope) globalThis.importScripts = (...urls) => {
    // All scripts load before the first runs, as in browsers.
    const scripts = urls.map(source => {
      const url = new URL(String(source), globalThis.location?.href).href;
      // The bundler makes a script chunk of each app file that a worker imports. It runs as a classic script.
      if (/^app:\/\/\/script-\d+\.js$/.test(url)) return () => internal.__omappChunk(url.slice('app:///'.length));
      // Other files of the app run as they are, as `fetch()` reads them.
      if (url.startsWith('app:')) {
        if (!internal.__omappChunk(url, true)) throw new DOMException(`Failed to execute 'importScripts' on 'WorkerGlobalScope': The script at '${url}' failed to load.`, 'NetworkError');
        return () => internal.__omappChunk(url);
      }
      if (!/^(?:data|blob):/.test(url)) throw new DOMException(`Failed to execute 'importScripts' on 'WorkerGlobalScope': The script at '${url}' failed to load. importScripts() loads only files of the app, data: and blob: scripts.`, 'NetworkError');
      if (!jsExecute) throw new DOMException(`Scripts from ${url.slice(0, url.indexOf(':'))} URLs need the jsExecute feature. Add "jsExecute" to "features" in package.json`, 'NetworkError');
      let text;
      if (url.startsWith('data:')) { const comma = url.indexOf(','); text = url.slice(0, comma).endsWith(';base64') ? new TextDecoder().decode(Uint8Array.fromBase64(url.slice(comma + 1))) : decodeURIComponent(url.slice(comma + 1)); }
      else {
        const blob = blobs.objectURL(url.replace(/#.*/, ''));
        if (!blob) throw new DOMException(`Cannot load ${url}`, 'NetworkError');
        text = new TextDecoder().decode(blobs.bytes(blob));
      }
      return () => (0, eval)(text);
    });
    for (const run of scripts) run();
  };
  // As in browsers, a page worker stays alive after an error that it does not handle, and its `Worker` gets it.
  const report = parentPort && !nativeAccess ? event => call('web.worker.error', String(event.message), String(event.filename ?? ''), event.lineno >>> 0, event.colno >>> 0) : undefined;
  // The exception of the script of a page worker.
  if (!nativeAccess && !info.main) internal.__omappReportError = error => globalThis.reportError(error);
  const workers = new Map();
  let exited;
  class Worker extends Base {
    #id; #queue = []; #closed = false; #code;
    constructor(source, options = undefined, node, resourceLimits) {
      if (!arguments.length) throw new TypeError("Failed to construct 'Worker': 1 argument required, but only 0 present.");
      super();
      options ??= {};
      let url = String(source), module = false;
      if (node) this._limits = resourceLimits;
      else {
        const type = `${options.type ?? 'classic'}`;
        if (type !== 'classic' && type !== 'module') throw new TypeError(`Failed to construct 'Worker': The provided value '${type}' is not a valid enum value of type WorkerType.`);
        if (!['omit', 'same-origin', 'include'].includes(`${options.credentials ?? 'same-origin'}`)) throw new TypeError("Failed to construct 'Worker': The provided value is not a valid enum value of type RequestCredentials.");
        module = type === 'module';
      }
      // As in browsers, a page resolves the URL against its own.
      if (!nativeAccess) try { url = new URL(url, globalThis.location?.href).href; } catch { throw new DOMException(`Failed to construct 'Worker': The URL '${url}' is invalid.`, 'SyntaxError'); }
      const start = (text, bundled = false) => {
        if (this.#closed) return;
        // A worker of `node:worker_threads` also gets the environment data and its resource limits.
        this.#id = call('web.worker.start', text, nativeAccess, bundled, node === true, ...message(node === true ? [options.workerData, environment(), this._limits, options.name, !!options.stdin] : [options.workerData, null, null, `${options.name ?? ''}`, url, options[audioRate]], node === true ? options.transferList : undefined));
        workers.set(this.#id, this);
        for (const message of this.#queue.splice(0)) call('web.worker.send', this.#id, ...message);
      };
      // A module worker from a data: or blob: URL imports its text as a module.
      const run = text => start(module ? `import(${stringify('data:text/javascript;base64,' + new TextEncoder().encode(text).toBase64())}).catch(reportError)` : text);
      // As in browsers, a page gets an `error` event with no details when the script does not load.
      const failed = error => { this.#discard(); if (nativeAccess) fire(this, 'error', error); else this.dispatchEvent(trusted(new Event('error'))); };
      if (options.eval && nativeAccess) start(url);
      // A bundled worker starts at once, so that its id is known. Its load error still comes as an event.
      else if (url.startsWith('app:')) try { start(url, module && !nativeAccess ? 'module' : true); } catch (error) { Promise.resolve().then(() => failed(error)); }
      else if (/^(?:data|blob):/.test(url)) {
        if (!nativeAccess && !jsExecute) throw new DOMException(`Workers from ${url.slice(0, url.indexOf(':'))} URLs need the jsExecute feature. Add "jsExecute" to "features" in package.json`, 'SecurityError');
        Promise.resolve().then(async () => {
          if (url.startsWith('blob:')) return run(await (await fetch(url)).text());
          const comma = url.indexOf(','); run(url.slice(0, comma).endsWith(';base64') ? new TextDecoder().decode(Uint8Array.fromBase64(url.slice(comma + 1))) : decodeURIComponent(url.slice(comma + 1)));
        }).catch(failed);
      }
      else if (nativeAccess && !/^[a-z][a-z0-9+.-]+:/i.test(url.replace(/^file:/, ''))) start(__omapp.fs.readFileSync(url.startsWith('file:') ? decodeURIComponent(new URL(url).pathname) : url, 'utf8'));
      else throw new DOMException('Workers can only load bundled or local scripts', 'SecurityError');
    }
    postMessage(value, options = undefined) {
      required(arguments.length, 'postMessage', options);
      if (this.#closed) return;
      this._send(message(value, options, this.#id === undefined && 'wait'));
    }
    get _id() { return this.#id; }
    get _closed() { return this.#closed; }
    get _exitCode() { return this.#code; }
    _send(wire) { if (this.#id === undefined) this.#queue.push(wire); else call('web.worker.send', this.#id, ...wire); }
    // Messages that never leave give back the memory that they hold.
    #discard() { this.#closed = true; for (const message of this.#queue.splice(0)) for (const item of message) if (typeof item === 'number') take(item); }
    // As in browsers, `terminate()` of a page returns nothing. In Node.js it gives the exit code.
    terminate() {
      this.#discard();
      if (!nativeAccess) return void (this.#id !== undefined && call('web.worker.terminate', this.#id));
      if (this.#code !== undefined) return Promise.resolve(this.#code);
      if (this.#id === undefined) return Promise.resolve(0);
      call('web.worker.terminate', this.#id);
      return new Promise(resolve => this.once('exit', resolve));
    }
    static { exited = (worker, code) => { worker.#closed = true; worker.#code = code; }; }
  }
  // Resource limits are reported, not enforced.
  class NodeWorker extends Worker {
    constructor(source, options = {}) {
      const { maxYoungGenerationSizeMb = -1, maxOldGenerationSizeMb = -1, codeRangeSizeMb = -1, stackSizeMb = 4 } = options.resourceLimits ?? {};
      super(source, options, true, { maxYoungGenerationSizeMb, maxOldGenerationSizeMb, codeRangeSizeMb, stackSizeMb });
      this._name = options.name ?? 'WorkerThread';
      // As in Node.js, the output of the worker goes to the output of this thread unless the options keep it.
      const { ReadableWorkerStdio, WritableWorkerStdio } = stdioOf(), process = globalThis.process;
      this._stdio = [options.stdin ? new WritableWorkerStdio(bytes => this._closed || this._send(bytes ? ['{"s":0}', bytes] : ['{"s":0,"e":1}'])) : null, new ReadableWorkerStdio(), new ReadableWorkerStdio()];
      if (!options.stdout) this._stdio[1].pipe(process.stdout);
      if (!options.stderr) this._stdio[2].pipe(process.stderr);
    }
    get stdin() { return this._stdio[0]; }
    get stdout() { return this._stdio[1]; }
    get stderr() { return this._stdio[2]; }
    get threadId() { return this._exitCode === undefined ? this._id ?? -1 : -1; }
    get threadName() { return this._name; }
    get resourceLimits() { return this._exitCode === undefined ? this._limits : {}; }
  }
  // A port whose pair has an end in another context has an `_inbox` and an `_outbox` channel name. Its pending
  // messages are `Queued` raw messages of the channel or values with their ports from this context, and plain data
  // from the IPC bridge.
  const remotes = new Map();
  class Queued { constructor(data, ports, raw) { this.data = data; this.ports = ports; this.raw = raw; } }
  // Dispatch messages as tasks so React yields to style and paint. Microtasks run before the frame.
  const deliver = port => task(() => { if (!port._closed && port._pending.length) { const [data, ports] = next(port); fire(port, 'message', data, ports); } });
  const next = port => { const entry = port._pending.shift(); return !(entry instanceof Queued) ? [entry, []] : entry.raw ? [decode(parse(entry.raw[0]), () => entry.raw.slice(1)), portsOf] : [entry.data, entry.ports]; };
  const subscribe = (port, inbox) => {
    port._inbox = inbox; port._outbox = inbox.slice(0, -1) + (inbox.endsWith('a') ? 'b' : 'a');
    remotes.set(inbox, port);
    call('web.worker.channel.subscribe', subscriber ??= call('web.worker.channel.open'), inbox, true);
  };
  // As in Node.js, both ends emit 'close' once. Chrome has no such event.
  const end = port => { if (port._ended || !nativeAccess) return; port._ended = true; task(() => fire(port, 'close')); };
  class MessagePort extends Base {
    _closed = false;
    _started = false;
    _pending = [];
    postMessage(value, options = undefined) {
      required(arguments.length, 'postMessage', options);
      const list = Array.isArray(options) ? options : options?.transfer;
      if (list && Array.from(list).includes(this)) throw new DOMException('A MessagePort cannot transfer itself', 'DataCloneError');
      // A port that went to the main process sends over the IPC bridge.
      if (this._remote) return void (this._closed || this._remote.post(value, options));
      if (this._inbox && !this._closed) return void call('web.worker.channel.post', subscriber, this._outbox, ...message(value, options));
      // As in browsers, a closed port still clones the message and moves what it transfers.
      const target = this._peer, transfer = transfers(options), data = clone(value, transfer), ports = portsOf;
      for (const item of transfer) if (item._detach) item._detach(); else if (item instanceof ArrayBuffer && !item.detached) item.transfer(0);
      if (this._closed || !target || target._closed) return;
      target._pending.push(new Queued(data, ports));
      if (target._started) deliver(target);
    }
    get onmessage() { return this._handler ?? null; }
    set onmessage(handler) {
      if (this._handler) this.removeEventListener('message', this._handler);
      this._handler = typeof handler === 'function' ? handler : null;
      if (this._handler) { this.addEventListener('message', this._handler); this.start(); }
    }
    _post(data, ports) { this._pending.push(new Queued(data, ports)); if (this._started) deliver(this); }
    start() { if (this._started) return; this._started = true; for (let i = 0; i < this._pending.length; i++) deliver(this); }
    // The messages that the other end sent before it closed still arrive.
    _peerClosed() { end(this); }
    // As in browsers, a closed port can't be transferred.
    close() {
      if (this._closed) return;
      this._gone = this._closed = true; this._pending.length = 0;
      this._remote?.close();
      end(this);
      if (!this._inbox) return void (this._peer && end(this._peer));
      remotes.delete(this._inbox);
      call('web.worker.channel.subscribe', subscriber, this._inbox, false);
      call('web.worker.channel.post', subscriber, this._outbox, '0');
    }
    _add(type, listener, prepend) { super._add(type, listener, prepend); if (type === 'message') this.start(); return this; }
    static _remote(inbox) { const port = new MessagePort(); subscribe(port, inbox); return port; }
    // This end goes to another context. Its pair becomes a pair of channel names, and the messages that it did not
    // read wait in the mailbox of its name.
    _wire() {
      if (this._inbox) remotes.delete(this._inbox);
      else { const name = '\0port:' + crypto.randomUUID() + ':'; if (this._peer) subscribe(this._peer, name + 'b'); this._inbox = name + 'a'; }
      call('web.worker.channel.subscribe', subscriber ??= call('web.worker.channel.open'), this._inbox, false, this._pending.map(entry => entry instanceof Queued ? entry.raw ?? message(entry.data, entry.ports) : message(entry)));
      this._detach();
      return this._inbox;
    }
    // A transfer in this thread: a new object takes the place of this end.
    _moved() {
      const port = new MessagePort();
      port._pending = this._pending;
      if (this._inbox) { port._inbox = this._inbox; port._outbox = this._outbox; remotes.set(this._inbox, port); }
      else if ((port._peer = this._peer)) this._peer._peer = port;
      return port;
    }
    _detach() { this._gone = this._closed = true; this._pending = []; }
  }
  // A message of the channel of a port in another context.
  const receive = (port, raw) => {
    if (port._closed) return;
    if (raw[0] !== '0') { port._pending.push(new Queued(null, null, raw)); if (port._started) deliver(port); return; }
    // As in browsers, the messages sent before the close still come. Later messages of this end go nowhere.
    remotes.delete(port._inbox);
    call('web.worker.channel.subscribe', subscriber, port._inbox, false);
    port._inbox = port._outbox = port._peer = undefined;
    end(port);
  };
  // A port of a connection to a shared worker, on either side.
  class RemotePort extends MessagePort {
    _queue = [];
    constructor(op, id) { super(); this._op = op; this._id = id; }
    postMessage(value, options) {
      if (this._closed) return;
      const wire = message(value, options, this._id === undefined && 'wait');
      if (this._id === undefined) this._queue.push(wire); else call(this._op, this._id, ...wire);
    }
    _receive(data) { if (this._closed) return; this._pending.push(new Queued(data, portsOf)); if (this._started) deliver(this); }
  }
  const links = new Map();
  if (sharedScope) {
    const ports = new Map();
    Object.assign(globalThis, { name: info.name, close: () => call('web.worker.close') });
    internal.__omappHandlers(globalThis, ['connect']);
    internal.__omappWorkerConnect = id => {
      const port = new RemotePort('web.worker.post', id), event = new MessageEvent('connect', { data: '', ports: [port], source: port });
      ports.set(id, port); toGlobal(event);
    };
    internal.__omappWorkerDisconnect = id => { ports.get(id)?.close(); ports.delete(id); };
    internal.__omappWorkerReceive = (text, id, buffers) => { const data = decode(parse(text), () => buffers); ports.get(id)?._receive(data); };
  }
  // As in browsers, all pages of the app that make a SharedWorker with the same URL and name connect to one worker.
  class SharedWorker extends EventTarget {
    constructor(source, options) {
      super();
      let url = String(source);
      try { url = new URL(url, globalThis.location?.href).href; } catch { throw new DOMException(`Failed to construct 'SharedWorker': The URL '${url}' is invalid.`, 'SyntaxError'); }
      const name = String((options !== null && typeof options === 'object' ? options.name : options) ?? ''), port = this.port = new RemotePort('web.worker.send');
      const start = (text, bundled = false) => {
        if (port._closed) return;
        const id = port._id = call('web.worker.shared', url, name, text, bundled);
        links.set(id, port); port._worker = this;
        for (const wire of port._queue.splice(0)) call('web.worker.send', id, ...wire);
      };
      const failed = () => { port._queue.length = 0; this.dispatchEvent(trusted(new Event('error'))); };
      if (url.startsWith('app:')) try { start(url, true); } catch (error) { Promise.resolve().then(() => failed(error)); }
      else if (/^(?:data|blob):/.test(url)) {
        if (!jsExecute) throw new DOMException(`Workers from ${url.slice(0, url.indexOf(':'))} URLs need the jsExecute feature. Add "jsExecute" to "features" in package.json`, 'SecurityError');
        Promise.resolve().then(async () => {
          if (url.startsWith('blob:')) return start(await (await fetch(url)).text());
          const comma = url.indexOf(','); start(url.slice(0, comma).endsWith(';base64') ? new TextDecoder().decode(Uint8Array.fromBase64(url.slice(comma + 1))) : decodeURIComponent(url.slice(comma + 1)));
        }).catch(failed);
      }
      else throw new DOMException('Workers can only load bundled scripts', 'SecurityError');
    }
  }
  class MessageChannel {
    #port1 = new MessagePort(); #port2 = new MessagePort();
    constructor() { this.#port1._peer = this.#port2; this.#port2._peer = this.#port1; }
    get port1() { return this.#port1; }
    get port2() { return this.#port2; }
  }
  const channels = new Map(), unreferenced = new WeakSet();
  let subscriber = null;
  // A message of a channel comes from the same origin.
  const broadcast = (channel, data) => channel.dispatchEvent(messageEvent('message', { data, origin: globalThis.location?.origin ?? '' }));
  const dispatch = (name, data, except) => { for (const channel of channels.get(name) ?? []) if (channel !== except) { const copy = clone(data); task(() => { if (channels.get(name)?.has(channel)) broadcast(channel, copy); }); } };
  class BroadcastChannel extends EventTarget {
    #name; #closed = false;
    constructor(name) {
      if (!arguments.length) throw new TypeError("Failed to construct 'BroadcastChannel': 1 argument required, but only 0 present.");
      super(); this.#name = `${name}`;
      if (!channels.has(this.#name)) { channels.set(this.#name, new Set()); call('web.worker.channel.subscribe', subscriber ??= call('web.worker.channel.open'), this.#name, true); }
      channels.get(this.#name).add(this);
    }
    get name() { return this.#name; }
    postMessage(value) {
      required(arguments.length, 'postMessage');
      if (this.#closed) throw new DOMException('BroadcastChannel is closed', 'InvalidStateError');
      dispatch(this.#name, value, this);
      call('web.worker.channel.post', subscriber, this.#name, ...message(value, undefined, 'many'));
    }
    close() {
      if (this.#closed) return;
      this.#closed = true;
      const set = channels.get(this.#name);
      set.delete(this);
      if (!set.size) { channels.delete(this.#name); call('web.worker.channel.subscribe', subscriber, this.#name, false); }
    }
    ref() { unreferenced.delete(this); return this; }
    unref() { unreferenced.add(this); return this; }
  }
  for (const [Type, names] of [[Endpoint, ['message', 'messageerror', 'error']], [Worker, ['message', 'error']], [MessagePort, ['messageerror']], [SharedWorker, ['error']], [BroadcastChannel, ['message', 'messageerror']]]) internal.__omappHandlers(Type.prototype, names);
  // As in browsers, the members of these interfaces are enumerable and the interfaces are not. Pages don't get the
  // Node.js members.
  if (!nativeAccess) { delete BroadcastChannel.prototype.ref; delete BroadcastChannel.prototype.unref; }
  const audioRate = Symbol();
  internal.__omappAudioWorker = (url, rate) => new Worker(url, { [audioRate]: rate });
  const globals = { Worker, MessageChannel, MessagePort, BroadcastChannel, ...!nativeAccess && info.main && { SharedWorker } };
  for (const Type of Object.values(globals)) for (const key of Object.getOwnPropertyNames(Type.prototype)) if (key !== 'constructor' && key[0] !== '_') Object.defineProperty(Type.prototype, key, { enumerable: true });
  for (const [key, value] of Object.entries(globals)) {
    Object.defineProperty(value.prototype, Symbol.toStringTag, { value: key, configurable: true });
    Object.defineProperty(globalThis, key, { value, writable: true, configurable: true });
  }
  return {
    poll(woken) {
      if (woken && (channels.size || remotes.size)) each(call('web.worker.channel.poll', subscriber), event => { if (event.name.startsWith('\0port:')) { const port = remotes.get(event.name); return port && receive(port, event.data); } const [text, ...buffers] = event.data; for (const channel of channels.get(event.name) ?? []) broadcast(channel, decode(parse(text), () => buffers)); });
      if (!woken || !workers.size && !links.size) return;
      each(call('web.worker.poll'), event => {
        const link = links.get(event.id);
        if (link) {
          if (event.kind === 'message') { const [wire, ...buffers] = event.data; link._receive(decode(wire, () => buffers)); }
          else if (event.kind === 'error' && event.load) link._worker.dispatchEvent(trusted(new Event('error')));
          else if (event.kind === 'error') link._worker.dispatchEvent(new ErrorEvent('error', { error: new Error(event.message), message: event.message, filename: event.filename, lineno: event.lineno, colno: event.colno }));
          else if (event.kind === 'exit') links.delete(event.id);
          return;
        }
        const worker = workers.get(event.id); if (!worker) return;
        if (event.kind === 'message') { const [wire, ...buffers] = event.data; if (wire?.s) worker._stdio[wire.s].push(new Uint8Array(buffers[0])); else fire(worker, 'message', decode(wire, () => buffers), portsOf); }
        // As in browsers, a page gets the place of an error that its worker did not handle, but not the error.
        else if (event.kind === 'error' && event.load && !nativeAccess) worker.dispatchEvent(trusted(new Event('error')));
        else if (event.kind === 'error' && event.uncaught && !nativeAccess) worker.dispatchEvent(trusted(new ErrorEvent('error', { message: event.message, filename: event.filename, lineno: event.lineno, colno: event.colno, cancelable: true })));
        else if (event.kind === 'error') {
          // An error that ended the worker comes as the text `Name: message`.
          const [, name, text] = event.uncaught ? [] : /^(\w+): ([^]*)$/.exec(event.message) ?? [];
          fire(worker, 'error', Object.assign(name ? failure(name, text) : new Error(event.message), event.uncaught && { filename: event.filename, lineno: event.lineno, colno: event.colno }));
        }
        else if (event.kind === 'online') { if (nativeAccess) fire(worker, 'online'); }
        else if (event.kind === 'exit') {
          workers.delete(event.id); exited(worker, event.code);
          for (const output of worker._stdio?.slice(1) ?? []) if (!output.readableEnded) output.push(null);
          if (nativeAccess) fire(worker, 'exit', event.code);
        }
      });
    },
    report,
    // A worker of `node:worker_threads`, and its stdio.
    node: !!info.node,
    stdio: Object.defineProperty(stdio, 'stdin', { get: () => !!startData()[4] }),
    codec: { encode, serialize, decode, files },
    pending: () => {
      if (stdio.reading) return true;
      if (parentPort?._referenced && ((parentPort._listeners.get('message')?.length ?? 0) > 0 || parentPort._messageListeners.size > 0 || typeof parentPort.onmessage === 'function')) return true;
      for (const worker of workers.values()) if (worker._referenced) return true;
      for (const set of channels.values()) for (const channel of set) if (!unreferenced.has(channel)) return true;
      for (const port of remotes.values()) if (port._referenced && port._started) return true;
      return false;
    },
    api: { Worker: NodeWorker, MessageChannel, MessagePort, BroadcastChannel, isMainThread: info.main, parentPort, get workerData() { return startData()[0] ?? null; }, threadId: info.id, SHARE_ENV: Symbol.for('nodejs.worker_threads.SHARE_ENV'), get resourceLimits() { return startData()[2] ?? {}; },
      setEnvironmentData: (key, value) => { if (value === undefined) environment().delete(key); else environment().set(key, value); }, getEnvironmentData: key => environment().get(key),
      receiveMessageOnPort: port => port._pending?.length ? { message: next(port)[0] } : undefined,
      get threadName() { return info.main ? '' : startData()[3] ?? 'WorkerThread'; }, isInternalThread: false,
      markAsUncloneable: value => { if (value !== null && (typeof value === 'object' || typeof value === 'function')) (uncloneables ??= new WeakSet()).add(value); },
      markAsUntransferable: value => { if (value !== null && (typeof value === 'object' || typeof value === 'function')) (untransferables ??= new WeakSet()).add(value); },
      isMarkedAsUntransferable: value => !!untransferables?.has(value) },
  };
};
