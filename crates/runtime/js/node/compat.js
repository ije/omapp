globalThis.__omappNodeCompat = (EventEmitter, stream, EventSource, { get, set, track }) => {
  // The async context is a Map from storage to store, never changed once set. The engine keeps it for promise
  // reactions and await, and bootstrap.js for timers, immediates and ticks.
  const within = (context, fn, self, args) => { const saved = get(); set(context); try { return Reflect.apply(fn, self, args); } finally { set(saved); } };
  const without = (storage) => { const context = new Map(get()); context.delete(storage); return context; };
  class AsyncLocalStorage {
    constructor() { track(); }
    static bind(fn) { return AsyncResource.bind(fn); }
    static snapshot() { const context = get(); return (fn, ...args) => within(context, fn, undefined, args); }
    disable() { if (get()?.has(this)) set(without(this)); }
    enterWith(store) { set(new Map(get()).set(this, store)); }
    exit(fn, ...args) { return within(without(this), fn, undefined, args); }
    getStore() { return get()?.get(this); }
    run(store, fn, ...args) { return within(new Map(get()).set(this, store), fn, undefined, args); }
  }
  let nextAsyncId = 1;
  class AsyncResource {
    #context = get(); #id = ++nextAsyncId;
    constructor(type) { if (typeof type !== 'string') throw Object.assign(new TypeError('The "type" argument must be of type string.'), { code: 'ERR_INVALID_ARG_TYPE' }); this.type = type; }
    static bind(fn, type, thisArg) { return new AsyncResource(type ?? (fn.name || 'bound-anonymous-fn')).bind(fn, thisArg); }
    bind(fn, thisArg) { const resource = this; return function (...args) { return resource.runInAsyncScope(fn, thisArg ?? this, ...args); }; }
    runInAsyncScope(fn, thisArg, ...args) { return within(this.#context, fn, thisArg, args); }
    emitDestroy() { return this; }
    asyncId() { return this.#id; }
    triggerAsyncId() { return 0; }
  }
  class EventEmitterAsyncResource extends EventEmitter {
    #resource;
    constructor(options = {}) { super(options); this.#resource = Object.assign(new AsyncResource(options.name ?? new.target.name), { eventEmitter: this }); }
    emit(...args) { return this.#resource.runInAsyncScope(super.emit, this, ...args); }
    emitDestroy() { this.#resource.emitDestroy(); }
    get asyncResource() { return this.#resource; }
    get asyncId() { return this.#resource.asyncId(); }
    get triggerAsyncId() { return this.#resource.triggerAsyncId(); }
  }
  const async_hooks = { AsyncLocalStorage, AsyncResource, createHook: () => ({ enable() { return this; }, disable() { return this; } }), executionAsyncId: () => 0, triggerAsyncId: () => 0, executionAsyncResource: () => ({}) };

  // As in Node.js, a channel with no subscribers is held weakly, so channels of many names don't stay.
  const channels = new Map(), active = new Set(), registry = new FinalizationRegistry(name => { if (!channels.get(name)?.deref()) channels.delete(name); });
  class Channel {
    #subscribers = [];
    constructor(name) { this.name = name; }
    get hasSubscribers() { return this.#subscribers.length > 0; }
    subscribe(fn) { this.#subscribers = [...this.#subscribers, fn]; active.add(this); }
    unsubscribe(fn) { const list = this.#subscribers, index = list.indexOf(fn); if (index < 0) return false; this.#subscribers = list.toSpliced(index, 1); if (!this.#subscribers.length) active.delete(this); return true; }
    publish(message) { for (const fn of this.#subscribers) try { fn(message, this.name); } catch (error) { queueMicrotask(() => { throw error; }); } }
    bindStore() {} unbindStore() { return false; }
    runStores(data, fn, thisArg, ...args) { this.publish(data); return Reflect.apply(fn, thisArg, args); }
  }
  const channel = name => { let item = channels.get(name)?.deref(); if (!item) { channels.set(name, new WeakRef(item = new Channel(name))); registry.register(item, name); } return item; };
  const events = ['start', 'end', 'asyncStart', 'asyncEnd', 'error'];
  class TracingChannel {
    constructor(name) { for (const event of events) this[event] = typeof name === 'string' ? channel(`tracing:${name}:${event}`) : name[event]; }
    get hasSubscribers() { return events.some(event => this[event].hasSubscribers); }
    subscribe(handlers) { for (const event of events) if (handlers[event]) this[event].subscribe(handlers[event]); }
    unsubscribe(handlers) { let done = true; for (const event of events) if (handlers[event] && !this[event].unsubscribe(handlers[event])) done = false; return done; }
    traceSync(fn, context = {}, thisArg, ...args) {
      this.start.publish(context);
      try { return context.result = Reflect.apply(fn, thisArg, args); }
      catch (error) { context.error = error; this.error.publish(context); throw error; }
      finally { this.end.publish(context); }
    }
    tracePromise(fn, context = {}, thisArg, ...args) {
      const settle = () => { this.asyncStart.publish(context); this.asyncEnd.publish(context); };
      return Promise.resolve(this.traceSync(fn, context, thisArg, ...args)).then(result => { context.result = result; settle(); return result; }, error => { context.error = error; this.error.publish(context); settle(); throw error; });
    }
    traceCallback(fn, position = -1, context = {}, thisArg, ...args) {
      const callback = args.at(position), tracer = this;
      args[position < 0 ? args.length + position : position] = function (error, result) {
        if (error) { context.error = error; tracer.error.publish(context); } else context.result = result;
        tracer.asyncStart.publish(context);
        try { return Reflect.apply(callback, this, arguments); } finally { tracer.asyncEnd.publish(context); }
      };
      return this.traceSync(fn, context, thisArg, ...args);
    }
  }
  const diagnostics_channel = { Channel, channel, hasSubscribers: name => channel(name).hasSubscribers, subscribe: (name, fn) => channel(name).subscribe(fn), unsubscribe: (name, fn) => channel(name).unsubscribe(fn), tracingChannel: name => new TracingChannel(name) };

  const absent = name => Object.assign(new Error(`Cannot get SEA asset ${name}: this is not a single executable application`), { code: 'ERR_NOT_IN_SINGLE_EXECUTABLE_APPLICATION' });
  const sea = { isSea: () => false, getAssetKeys: () => [], getAsset(name) { throw absent(name); }, getAssetAsBlob(name) { throw absent(name); }, getRawAsset(name) { throw absent(name); } };

  const body = response => {
    const { Readable } = stream(), output = response.body ? Readable.fromWeb(response.body) : Readable.from([]);
    // As in undici, a body reads once.
    let used = false;
    const read = () => new Promise((resolve, reject) => {
      if (used || stream().isDisturbed(output)) return reject(output.errored ?? new TypeError('unusable'));
      used = true;
      const chunks = []; output.on('data', chunk => chunks.push(chunk)).once('end', () => resolve(Buffer.concat(chunks))).once('error', reject);
    });
    return Object.assign(output, {
      text: async () => (await read()).toString(), json: async () => JSON.parse((await read()).toString()), bytes: async () => new Uint8Array(await read()),
      arrayBuffer: async () => { const bytes = await read(); return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength); },
      blob: async () => new Blob([await read()], { type: response.headers.get('content-type') ?? '' }),
      dump: async () => { output.destroy(); },
    });
  };
  class Dispatcher extends EventEmitter {
    #closed = false;
    get closed() { return this.#closed; }
    get destroyed() { return this.#closed; }
    request(options, callback) {
      const reply = this.#request(options);
      if (!callback) return reply;
      reply.then(value => queueMicrotask(() => callback(null, value)), error => queueMicrotask(() => callback(error)));
    }
    async #request(options) {
      if (this.#closed) throw Object.assign(new Error('The client is destroyed'), { code: 'UND_ERR_DESTROYED' });
      const { origin, path = '/', method = 'GET', headers, signal, opaque, query } = options;
      const url = new URL(path, origin);
      for (const [name, value] of Object.entries(query ?? {})) url.searchParams.append(name, value);
      const list = new Headers();
      if (Array.isArray(headers)) for (let index = 0; index < headers.length; index += 2) list.append(headers[index], headers[index + 1]);
      else for (const [name, value] of Object.entries(headers ?? {})) if (value !== undefined) for (const item of Array.isArray(value) ? value : [value]) list.append(name, item);
      const init = { method, headers: list, signal, redirect: 'manual' };
      if (options.body != null && method !== 'GET' && method !== 'HEAD') {
        const source = options.body;
        init.body = typeof source.pipe === 'function' || typeof source[Symbol.asyncIterator] === 'function' ? stream().Readable.toWeb(stream().Readable.from(source)) : source;
        if (init.body instanceof ReadableStream) init.duplex = 'half';
      }
      const response = await fetch(url, init), result = {};
      for (const [name, value] of response.headers) result[name] = name === 'set-cookie' ? response.headers.getSetCookie() : value;
      return { statusCode: response.status, statusText: response.statusText, headers: result, trailers: {}, opaque, context: {}, body: body(response) };
    }
    dispatch() { throw Object.assign(new Error('undici dispatch() is not supported'), { code: 'UND_ERR_NOT_SUPPORTED' }); }
    close(callback) { this.#closed = true; if (callback) queueMicrotask(callback); else return Promise.resolve(); }
    destroy(error, callback) { this.#closed = true; if (typeof (callback ?? error) === 'function') queueMicrotask(callback ?? error); else return Promise.resolve(); }
  }
  class Agent extends Dispatcher {}
  class Client extends Dispatcher { #origin; constructor(origin) { super(); this.#origin = origin; } request(options, callback) { return super.request({ origin: this.#origin, ...options }, callback); } }
  class Pool extends Client {}
  let global = new Agent();
  const undici = {
    Dispatcher, Agent, Client, Pool, Headers, Request, Response, FormData, WebSocket: globalThis.WebSocket, EventSource, fetch: (...args) => fetch(...args), getGlobalDispatcher: () => global, setGlobalDispatcher: value => { global = value; },
    request: (url, options = {}) => { const target = new URL(url); return (options.dispatcher ?? global).request({ ...options, origin: target.origin, path: options.path ?? target.pathname + target.search }); },
  };
  // The V8 serialization format, version 15, which Node.js uses for `v8.serialize()` and `serialization: 'advanced'`.
  // Views are host objects, as in Node.js. `ipc` adds the tag that Node.js puts before them in IPC messages.
  const viewTypes = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array, DataView, Buffer, BigInt64Array, BigUint64Array, globalThis.Float16Array];
  const errorTypes = { E: EvalError, R: RangeError, F: ReferenceError, S: SyntaxError, T: TypeError, U: URIError };
  const serialize = (root, ipc = false) => {
    let out = Buffer.allocUnsafeSlow(256), at = 0;
    const ids = new Map();
    const grow = size => { if (at + size > out.length) { const next = Buffer.allocUnsafeSlow(Math.max(out.length * 2, at + size)); out.copy(next, 0, 0, at); out = next; } };
    const tag = text => { grow(1); out[at++] = text.charCodeAt(0); };
    const varint = value => { grow(5); while (value > 127) { out[at++] = value & 127 | 128; value >>>= 7; } out[at++] = value; };
    const double = value => { grow(8); at = out.writeDoubleLE(value, at); };
    const string = text => {
      if (!/[^\x00-\xff]/.test(text)) { tag('"'); varint(text.length); grow(text.length); at += out.latin1Write(text, at); return; }
      const size = text.length * 2;
      let width = 1; for (let rest = size; rest > 127; rest >>>= 7) width++;
      if (at + 1 + width & 1) tag('\0');
      tag('c'); varint(size); grow(size); at += out.ucs2Write(text, at);
    };
    const bigint = value => {
      const digits = []; for (let rest = value < 0n ? -value : value; rest; rest >>= 64n) digits.push(rest & 0xffffffffffffffffn);
      varint(digits.length * 16 | (value < 0n ? 1 : 0)); grow(digits.length * 8);
      for (const digit of digits) at = out.writeBigUInt64LE(digit, at);
    };
    const properties = (object, keys) => { let count = 0; for (const key of keys) if (Object.hasOwn(object, key)) { const first = key.charCodeAt(0); if (first > 47 && first < 58 && String(key >>> 0) === key) write(key >>> 0); else string(key); write(object[key]); count++; } return count; };
    const uncloneable = value => { throw new DOMException(`${typeof value === 'symbol' ? String(value) : typeof value === 'function' ? value : Object.prototype.toString.call(value).replace('[object ', '#<').replace(']', '>')} could not be cloned.`, 'DataCloneError'); };
    const write = value => {
      if (value === undefined) return tag('_');
      if (value === null) return tag('0');
      if (value === true) return tag('T');
      if (value === false) return tag('F');
      if (typeof value === 'number') { if ((value | 0) === value && !Object.is(value, -0)) { tag('I'); varint((value << 1 ^ value >> 31) >>> 0); } else { tag('N'); double(value); } return; }
      if (typeof value === 'string') return string(value);
      if (typeof value === 'bigint') { tag('Z'); return bigint(value); }
      if (typeof value !== 'object') uncloneable(value);
      const id = ids.get(value);
      if (id !== undefined) { tag('^'); return varint(id); }
      ids.set(value, ids.size);
      if (ArrayBuffer.isView(value)) {
        const index = value.constructor === Buffer ? 10 : viewTypes.findIndex(type => type && value instanceof type);
        tag('\\'); if (ipc) varint(0); varint(index); varint(value.byteLength); grow(value.byteLength);
        out.set(new Uint8Array(value.buffer, value.byteOffset, value.byteLength), at); at += value.byteLength;
      } else if (Array.isArray(value)) {
        const length = value.length, keys = Object.keys(value), sparse = length > 0 && keys[length - 1] !== String(length - 1);
        tag(sparse ? 'a' : 'A'); varint(length);
        if (!sparse) for (let index = 0; index < length; index++) if (index in value) write(value[index]); else tag('-');
        const count = properties(value, sparse || keys.length > length || keys.length && String(keys.length - 1) !== keys.at(-1) ? sparse ? keys : keys.filter(key => !(key >>> 0 < length && String(key >>> 0) === key)) : []);
        tag(sparse ? '@' : '$'); varint(count); varint(length);
      } else if (value instanceof Date) { tag('D'); double(value.getTime()); }
      else if (value instanceof Map) { const entries = [...value]; tag(';'); for (const [key, item] of entries) { write(key); write(item); } tag(':'); varint(entries.length * 2); }
      else if (value instanceof Set) { const entries = [...value]; tag('\''); for (const item of entries) write(item); tag(','); varint(entries.length); }
      else if (value instanceof RegExp) { tag('R'); string(value.source); varint([...'gimyusdv'].reduce((flags, flag, index) => value.flags.includes(flag) ? flags | 1 << index : flags, 0)); }
      else if (value instanceof ArrayBuffer) {
        if (value.detached) throw new DOMException('An ArrayBuffer is detached and could not be cloned.', 'DataCloneError');
        tag(value.resizable ? '~' : 'B'); varint(value.byteLength); if (value.resizable) varint(value.maxByteLength); grow(value.byteLength); out.set(new Uint8Array(value), at); at += value.byteLength;
      } else if (value instanceof Error) {
        tag('r');
        const type = Object.keys(errorTypes).find(key => errorTypes[key].name === value.name), message = Object.getOwnPropertyDescriptor(value, 'message'), cause = Object.getOwnPropertyDescriptor(value, 'cause');
        if (type) tag(type);
        if (message && 'value' in message) { tag('m'); string(String(message.value)); }
        if (typeof value.stack === 'string') { tag('s'); string(value.stack); }
        if (cause && 'value' in cause) { tag('c'); write(cause.value); }
        tag('.');
      } else if (value instanceof Boolean) tag(value.valueOf() ? 'y' : 'x');
      else if (value instanceof Number) { tag('n'); double(value.valueOf()); }
      else if (value instanceof BigInt) { tag('z'); bigint(value.valueOf()); }
      else if (value instanceof String) { tag('s'); string(value.valueOf()); }
      else if (value instanceof Promise || value instanceof WeakMap || value instanceof WeakSet || value instanceof WeakRef || value instanceof Symbol || value instanceof SharedArrayBuffer) uncloneable(value);
      else { tag('o'); const count = properties(value, Object.keys(value)); tag('{'); varint(count); }
    };
    grow(2); out[at++] = 255; out[at++] = 15;
    write(root);
    return out.subarray(0, at);
  };
  const deserialize = (input, ipc = false) => {
    const bytes = Buffer.from(input.buffer ?? input, input.byteOffset ?? 0, input.byteLength), objects = [], end = Symbol();
    let at = 0;
    const invalid = () => { throw new Error('Unable to deserialize cloned data.'); };
    const varint = () => { let value = 0, shift = 0, byte; do { if (at >= bytes.length) invalid(); byte = bytes[at++]; if (shift < 32) value |= (byte & 127) << shift; shift += 7; } while (byte > 127); return value >>> 0; };
    const take = size => { if (size > bytes.length - at) invalid(); at += size; return at - size; };
    const next = () => { let byte; do { if (at >= bytes.length) invalid(); byte = bytes[at++]; } while (byte === 0); return String.fromCharCode(byte); };
    const keep = value => { objects.push(value); return value; };
    const bigint = () => { const field = varint(); let value = 0n; const size = field >>> 1, start = take(size); if (size % 8) invalid(); for (let index = size - 8; index >= 0; index -= 8) value = value << 64n | bytes.readBigUInt64LE(start + index); return field & 1 ? -value : value; };
    const text = (kind = next()) => {
      const size = varint(), start = take(size);
      return kind === '"' ? bytes.latin1Slice(start, start + size) : kind === 'c' ? bytes.ucs2Slice(start, start + size) : kind === 'S' ? bytes.utf8Slice(start, start + size) : invalid();
    };
    const properties = (object, stop) => { for (let key; (key = read(stop)) !== end;) { if (typeof key !== 'string' && typeof key !== 'number') invalid(); const value = read(); if (key === '__proto__') Object.defineProperty(object, key, { value, writable: true, enumerable: true, configurable: true }); else object[key] = value; } varint(); return object; };
    const copy = (start, size) => bytes.buffer.slice(bytes.byteOffset + start, bytes.byteOffset + start + size);
    const read = stop => {
      const kind = next();
      if (kind === stop) return end;
      switch (kind) {
        case '_': return undefined;
        case '0': return null;
        case 'T': return true;
        case 'F': return false;
        case 'I': { const value = varint(); return value >>> 1 ^ -(value & 1); }
        case 'U': return varint();
        case 'N': return bytes.readDoubleLE(take(8));
        case 'Z': return bigint();
        case '"': case 'c': case 'S': return text(kind);
        case '^': { const id = varint(); return id < objects.length ? objects[id] : invalid(); }
        case 'o': return properties(keep({}), '{');
        case 'A': {
          const length = varint();
          if (length > bytes.length - at) invalid();
          const array = keep(new Array(length));
          for (let index = 0; index < length; index++) { const value = read('-'); if (value !== end) array[index] = value; }
          properties(array, '$'); varint(); return array;
        }
        case 'a': { const array = keep([]); array.length = varint(); properties(array, '@'); varint(); return array; }
        case 'D': return keep(new Date(bytes.readDoubleLE(take(8))));
        case 'y': case 'x': return keep(Object(kind === 'y'));
        case 'n': return keep(Object(bytes.readDoubleLE(take(8))));
        case 'z': return keep(Object(bigint()));
        case 's': return keep(Object(text()));
        case 'R': { const source = text(), flags = varint(); return keep(new RegExp(source, [...'gimyusdv'].filter((_, index) => flags & 1 << index).join(''))); }
        case ';': { const map = keep(new Map()); for (let key; (key = read(':')) !== end;) map.set(key, read()); varint(); return map; }
        case '\'': { const set = keep(new Set()); for (let item; (item = read(',')) !== end;) set.add(item); varint(); return set; }
        case 'B': case '~': {
          const size = varint(), maxByteLength = kind === '~' ? varint() : undefined, start = take(size);
          let buffer = copy(start, size);
          if (kind === '~') { const fixed = buffer; buffer = new ArrayBuffer(size, { maxByteLength }); new Uint8Array(buffer).set(new Uint8Array(fixed)); }
          keep(buffer);
          if (bytes[at] !== 86) return buffer;
          at++;
          const type = { b: Int8Array, B: Uint8Array, C: Uint8ClampedArray, w: Int16Array, W: Uint16Array, d: Int32Array, D: Uint32Array, h: globalThis.Float16Array, f: Float32Array, F: Float64Array, q: BigInt64Array, Q: BigUint64Array, '?': DataView }[next()] ?? invalid(), offset = varint(), length = varint();
          varint();
          return keep(new type(buffer, offset, length / (type.BYTES_PER_ELEMENT ?? 1)));
        }
        case 'r': {
          const slot = objects.push(undefined) - 1;
          let type = Error, message, stack, cause = end;
          for (let part; (part = next()) !== '.';) if (part === 'm') message = text(); else if (part === 's') stack = text(); else if (part === 'c') cause = read(); else type = errorTypes[part] ?? invalid();
          const error = objects[slot] = new type(message, cause === end ? undefined : { cause });
          Object.defineProperty(error, 'stack', { value: stack, writable: true, configurable: true });
          return error;
        }
        case '\\': {
          if (ipc && varint() !== 0) { const slot = objects.push(undefined) - 1; return objects[slot] = read(); }
          const type = viewTypes[varint()] ?? invalid(), size = varint(), start = take(size);
          return keep(type === Buffer ? Buffer.from(copy(start, size)) : new type(copy(start, size)));
        }
        default: return invalid();
      }
    };
    if (bytes[at] === 255) { at++; if (varint() > 15) invalid(); }
    return read();
  };
  const v8 = {
    getHeapStatistics() { const rss = process.memoryUsage.rss(); return { total_heap_size: rss, total_heap_size_executable: 0, total_physical_size: rss, total_available_size: 0, used_heap_size: rss, heap_size_limit: 0, malloced_memory: 0, peak_malloced_memory: 0, does_zap_garbage: 0, number_of_native_contexts: 1, number_of_detached_contexts: 0, total_global_handles_size: 0, used_global_handles_size: 0, external_memory: 0 }; },
    // The engine has one heap, without the spaces of V8.
    getHeapSpaceStatistics() { const { heapTotal, heapUsed } = process.memoryUsage(); return [{ space_name: 'old_space', space_size: heapTotal, space_used_size: heapUsed, space_available_size: Math.max(heapTotal - heapUsed, 0), physical_space_size: heapTotal }]; },
    getHeapSnapshot() { throw Object.assign(new Error('Heap snapshots are not supported'), { code: 'ERR_FEATURE_UNAVAILABLE_ON_PLATFORM' }); },
    writeHeapSnapshot() { throw Object.assign(new Error('Heap snapshots are not supported'), { code: 'ERR_FEATURE_UNAVAILABLE_ON_PLATFORM' }); },
    setFlagsFromString() {},
    // There is no code cache, so any fixed tag works.
    cachedDataVersionTag: () => 0x6f6d6170,
    isStringOneByteRepresentation(text) { if (typeof text !== 'string') throw Object.assign(new TypeError(`The "content" argument must be of type string. Received type ${typeof text} (${String(text)})`), { code: 'ERR_INVALID_ARG_TYPE' }); return !/[^\x00-\xff]/.test(text); },
    // As in Node.js without NODE_V8_COVERAGE, they do nothing.
    takeCoverage() {}, stopCoverage() {},
    serialize: value => serialize(value),
    deserialize: bytes => { if (!ArrayBuffer.isView(bytes) && !(bytes instanceof ArrayBuffer)) throw Object.assign(new TypeError('The "buffer" argument must be an instance of Buffer, TypedArray, or DataView'), { code: 'ERR_INVALID_ARG_TYPE' }); return deserialize(bytes); },
  };
  // These modules exist so that imports build. Their calls that need a feature of Node.js that omapp lacks throw.
  const unsupported = (name, code = 'ERR_FEATURE_UNAVAILABLE_ON_PLATFORM', message = `${name}() is not supported`) => function() { throw Object.assign(new Error(message), { code }); };
  const constants = {};
  for (const pair of 'NGHTTP2_ERR_FRAME_SIZE_ERROR:-522 NGHTTP2_SESSION_SERVER:0 NGHTTP2_SESSION_CLIENT:1 NGHTTP2_STREAM_STATE_IDLE:1 NGHTTP2_STREAM_STATE_OPEN:2 NGHTTP2_STREAM_STATE_RESERVED_LOCAL:3 NGHTTP2_STREAM_STATE_RESERVED_REMOTE:4 NGHTTP2_STREAM_STATE_HALF_CLOSED_LOCAL:5 NGHTTP2_STREAM_STATE_HALF_CLOSED_REMOTE:6 NGHTTP2_STREAM_STATE_CLOSED:7 NGHTTP2_FLAG_NONE:0 NGHTTP2_FLAG_END_STREAM:1 NGHTTP2_FLAG_END_HEADERS:4 NGHTTP2_FLAG_ACK:1 NGHTTP2_FLAG_PADDED:8 NGHTTP2_FLAG_PRIORITY:32 DEFAULT_SETTINGS_HEADER_TABLE_SIZE:4096 DEFAULT_SETTINGS_ENABLE_PUSH:1 DEFAULT_SETTINGS_MAX_CONCURRENT_STREAMS:4294967295 DEFAULT_SETTINGS_INITIAL_WINDOW_SIZE:65535 DEFAULT_SETTINGS_MAX_FRAME_SIZE:16384 DEFAULT_SETTINGS_MAX_HEADER_LIST_SIZE:65535 DEFAULT_SETTINGS_ENABLE_CONNECT_PROTOCOL:0 MAX_MAX_FRAME_SIZE:16777215 MIN_MAX_FRAME_SIZE:16384 MAX_INITIAL_WINDOW_SIZE:2147483647 NGHTTP2_SETTINGS_HEADER_TABLE_SIZE:1 NGHTTP2_SETTINGS_ENABLE_PUSH:2 NGHTTP2_SETTINGS_MAX_CONCURRENT_STREAMS:3 NGHTTP2_SETTINGS_INITIAL_WINDOW_SIZE:4 NGHTTP2_SETTINGS_MAX_FRAME_SIZE:5 NGHTTP2_SETTINGS_MAX_HEADER_LIST_SIZE:6 NGHTTP2_SETTINGS_ENABLE_CONNECT_PROTOCOL:8 PADDING_STRATEGY_NONE:0 PADDING_STRATEGY_ALIGNED:1 PADDING_STRATEGY_MAX:2 PADDING_STRATEGY_CALLBACK:1 NGHTTP2_NO_ERROR:0 NGHTTP2_PROTOCOL_ERROR:1 NGHTTP2_INTERNAL_ERROR:2 NGHTTP2_FLOW_CONTROL_ERROR:3 NGHTTP2_SETTINGS_TIMEOUT:4 NGHTTP2_STREAM_CLOSED:5 NGHTTP2_FRAME_SIZE_ERROR:6 NGHTTP2_REFUSED_STREAM:7 NGHTTP2_CANCEL:8 NGHTTP2_COMPRESSION_ERROR:9 NGHTTP2_CONNECT_ERROR:10 NGHTTP2_ENHANCE_YOUR_CALM:11 NGHTTP2_INADEQUATE_SECURITY:12 NGHTTP2_HTTP_1_1_REQUIRED:13 NGHTTP2_DEFAULT_WEIGHT:16'.split(' ')) { const at = pair.indexOf(':'); constants[pair.slice(0, at)] = +pair.slice(at + 1); }
  for (const name of 'STATUS METHOD AUTHORITY SCHEME PATH PROTOCOL'.split(' ')) constants['HTTP2_HEADER_' + name] = ':' + name.toLowerCase();
  for (const name of 'ACCEPT_ENCODING ACCEPT_LANGUAGE ACCEPT_RANGES ACCEPT ACCESS_CONTROL_ALLOW_CREDENTIALS ACCESS_CONTROL_ALLOW_HEADERS ACCESS_CONTROL_ALLOW_METHODS ACCESS_CONTROL_ALLOW_ORIGIN ACCESS_CONTROL_EXPOSE_HEADERS ACCESS_CONTROL_REQUEST_HEADERS ACCESS_CONTROL_REQUEST_METHOD AGE AUTHORIZATION CACHE_CONTROL CONNECTION CONTENT_DISPOSITION CONTENT_ENCODING CONTENT_LENGTH CONTENT_TYPE COOKIE DATE ETAG FORWARDED HOST IF_MODIFIED_SINCE IF_NONE_MATCH IF_RANGE LAST_MODIFIED LINK LOCATION RANGE REFERER SERVER SET_COOKIE STRICT_TRANSPORT_SECURITY TRANSFER_ENCODING TE UPGRADE_INSECURE_REQUESTS UPGRADE USER_AGENT VARY X_CONTENT_TYPE_OPTIONS X_FRAME_OPTIONS KEEP_ALIVE PROXY_CONNECTION X_XSS_PROTECTION ALT_SVC CONTENT_SECURITY_POLICY EARLY_DATA EXPECT_CT ORIGIN PURPOSE TIMING_ALLOW_ORIGIN X_FORWARDED_FOR PRIORITY ACCEPT_CHARSET ACCESS_CONTROL_MAX_AGE ALLOW CONTENT_LANGUAGE CONTENT_LOCATION CONTENT_MD5 CONTENT_RANGE DNT EXPECT EXPIRES FROM IF_MATCH IF_UNMODIFIED_SINCE MAX_FORWARDS PREFER PROXY_AUTHENTICATE PROXY_AUTHORIZATION REFRESH RETRY_AFTER TRAILER TK VIA WARNING WWW_AUTHENTICATE HTTP2_SETTINGS'.split(' ')) constants['HTTP2_HEADER_' + name] = name.toLowerCase().replaceAll('_', '-');
  for (const name of 'ACL BASELINE_CONTROL BIND CHECKIN CHECKOUT CONNECT COPY DELETE GET HEAD LABEL LINK LOCK MERGE MKACTIVITY MKCALENDAR MKCOL MKREDIRECTREF MKWORKSPACE MOVE OPTIONS ORDERPATCH PATCH POST PRI PROPFIND PROPPATCH PUT REBIND REPORT SEARCH TRACE UNBIND UNCHECKOUT UNLINK UNLOCK UPDATE UPDATEREDIRECTREF VERSION_CONTROL'.split(' ')) constants['HTTP2_METHOD_' + name] = name.replaceAll('_', '-');
  for (const pair of 'CONTINUE:100 SWITCHING_PROTOCOLS:101 PROCESSING:102 EARLY_HINTS:103 OK:200 CREATED:201 ACCEPTED:202 NON_AUTHORITATIVE_INFORMATION:203 NO_CONTENT:204 RESET_CONTENT:205 PARTIAL_CONTENT:206 MULTI_STATUS:207 ALREADY_REPORTED:208 IM_USED:226 MULTIPLE_CHOICES:300 MOVED_PERMANENTLY:301 FOUND:302 SEE_OTHER:303 NOT_MODIFIED:304 USE_PROXY:305 TEMPORARY_REDIRECT:307 PERMANENT_REDIRECT:308 BAD_REQUEST:400 UNAUTHORIZED:401 PAYMENT_REQUIRED:402 FORBIDDEN:403 NOT_FOUND:404 METHOD_NOT_ALLOWED:405 NOT_ACCEPTABLE:406 PROXY_AUTHENTICATION_REQUIRED:407 REQUEST_TIMEOUT:408 CONFLICT:409 GONE:410 LENGTH_REQUIRED:411 PRECONDITION_FAILED:412 PAYLOAD_TOO_LARGE:413 URI_TOO_LONG:414 UNSUPPORTED_MEDIA_TYPE:415 RANGE_NOT_SATISFIABLE:416 EXPECTATION_FAILED:417 TEAPOT:418 MISDIRECTED_REQUEST:421 UNPROCESSABLE_ENTITY:422 LOCKED:423 FAILED_DEPENDENCY:424 TOO_EARLY:425 UPGRADE_REQUIRED:426 PRECONDITION_REQUIRED:428 TOO_MANY_REQUESTS:429 REQUEST_HEADER_FIELDS_TOO_LARGE:431 UNAVAILABLE_FOR_LEGAL_REASONS:451 INTERNAL_SERVER_ERROR:500 NOT_IMPLEMENTED:501 BAD_GATEWAY:502 SERVICE_UNAVAILABLE:503 GATEWAY_TIMEOUT:504 HTTP_VERSION_NOT_SUPPORTED:505 VARIANT_ALSO_NEGOTIATES:506 INSUFFICIENT_STORAGE:507 LOOP_DETECTED:508 BANDWIDTH_LIMIT_EXCEEDED:509 NOT_EXTENDED:510 NETWORK_AUTHENTICATION_REQUIRED:511'.split(' ')) { const at = pair.indexOf(':'); constants['HTTP_STATUS_' + pair.slice(0, at)] = +pair.slice(at + 1); }
  const http2 = {
    connect: unsupported('http2.connect'), constants, createServer: unsupported('http2.createServer'), createSecureServer: unsupported('http2.createSecureServer'),
    getDefaultSettings: () => ({ __proto__: null, headerTableSize: 4096, enablePush: true, initialWindowSize: 65535, maxFrameSize: 16384, maxConcurrentStreams: 4294967295, maxHeaderSize: 65535, maxHeaderListSize: 65535, enableConnectProtocol: false }),
    getPackedSettings: unsupported('http2.getPackedSettings'), getUnpackedSettings: unsupported('http2.getUnpackedSettings'), performServerHandshake: unsupported('http2.performServerHandshake'),
    sensitiveHeaders: Symbol('sensitiveHeaders'), Http2ServerRequest: class Http2ServerRequest extends EventEmitter {}, Http2ServerResponse: class Http2ServerResponse extends EventEmitter {},
  };
  const dgram = { createSocket: unsupported('dgram.createSocket'), Socket: class Socket extends EventEmitter { constructor() { super(); unsupported('dgram.Socket')(); } } };
  const notAvailable = unsupported('', 'ERR_INSPECTOR_NOT_AVAILABLE', 'Inspector is not available');
  const inspector = { open: notAvailable, close() {}, url: () => undefined, waitForDebugger: unsupported('', 'ERR_INSPECTOR_NOT_ACTIVE', 'Inspector is not active'), console,
    Session: class Session extends EventEmitter { connect() { notAvailable(); } connectToMainThread() { notAvailable(); } post() { notAvailable(); } disconnect() {} } };
  // Its Session has a post() that gives a Promise.
  const inspectorPromises = { ...inspector, Session: class Session extends inspector.Session { async post() { notAvailable(); } } };
  // This process is always the primary. It can't fork workers.
  const cluster = Object.assign(new EventEmitter(), { isWorker: false, isPrimary: true, workers: {}, settings: {}, SCHED_NONE: 1, SCHED_RR: 2, schedulingPolicy: 2,
    setupPrimary(settings) { Object.assign(this.settings, settings); }, fork: unsupported('cluster.fork'), disconnect(callback) { if (callback) queueMicrotask(callback); } });
  return { async_hooks, cluster, dgram, diagnostics_channel, http2, inspector, inspectorPromises, sea, undici, v8, EventEmitterAsyncResource, wire: { serialize, deserialize } };
};
