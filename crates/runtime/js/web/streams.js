'use strict';
// Follows the WHATWG Streams standard. Function names map to its abstract operations.
(() => {
  const P = Promise, apply = Reflect.apply, react = Function.prototype.call.bind(P.prototype.then), noop = () => {};
  const RESOLVED = P.resolve(), resolvedNoop = () => RESOLVED;
  const isObject = v => (typeof v === 'object' && v !== null) || typeof v === 'function';
  const resolveWith = v => isObject(v) ? new P(resolve => resolve(v)) : P.resolve(v);
  const promiseCall = (f, self, args) => { try { return resolveWith(apply(f, self, args)); } catch (error) { return P.reject(error); } };
  const handled = p => { react(p, undefined, noop); return p; };
  const upon = (p, ok, fail = noop) => { react(p, ok, fail); };
  const microtask = f => { react(RESOLVED, f); };
  const illegal = () => new TypeError('Illegal invocation');
  const EMPTY = Object.freeze(Object.create(null));
  const dict = v => { if (v === undefined || v === null) return EMPTY; if (!isObject(v)) throw new TypeError('Expected an object'); return v; };
  const callback = (v, name) => { if (v !== undefined && typeof v !== 'function') throw new TypeError(`${name} must be a function`); return v; };
  const enforceRange = v => {
    const n = Math.trunc(+v);
    if (!Number.isFinite(n) || n < 0 || n > Number.MAX_SAFE_INTEGER) throw new TypeError('Value is out of range');
    return n + 0;
  };
  const strategyOf = v => { const o = dict(v), hwm = o.highWaterMark; return [hwm === undefined ? undefined : +hwm, callback(o.size, 'size')]; };
  const highWaterMark = (hwm, fallback) => {
    if (hwm === undefined) return fallback;
    if (Number.isNaN(hwm) || hwm < 0) throw new RangeError('Invalid highWaterMark');
    return hwm;
  };
  const typedTag = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), Symbol.toStringTag).get, typed = {};
  for (const name of ['Int8Array', 'Uint8Array', 'Uint8ClampedArray', 'Int16Array', 'Uint16Array', 'Int32Array', 'Uint32Array', 'Float16Array', 'Float32Array', 'Float64Array', 'BigInt64Array', 'BigUint64Array']) typed[name] = globalThis[name];
  const Shared = globalThis.SharedArrayBuffer;
  const checkView = v => { if (!ArrayBuffer.isView(v) || (Shared && v.buffer instanceof Shared)) throw new TypeError('Expected an ArrayBufferView'); };
  const transfer = buffer => buffer.transfer();
  const cloneBytes = view => new Uint8Array(new Uint8Array(view.buffer, view.byteOffset, view.byteLength));
  class Deferred {
    constructor() { this.state = 0; this.promise = new P((resolve, reject) => { this.res = resolve; this.rej = reject; }); }
    resolve(value) { if (!this.state) { this.state = 1; this.res(value); } }
    reject(error) { if (!this.state) { this.state = 2; this.rej(error); } }
  }
  const rejectWith = (d, error) => { if (d.state) d = new Deferred(); d.reject(error); handled(d.promise); return d; };
  class Queue {
    items = [];
    head = 0;
    get length() { return this.items.length - this.head; }
    get first() { return this.items[this.head]; }
    set first(value) { this.items[this.head] = value; }
    push(value) { this.items.push(value); }
    shift() {
      const value = this.items[this.head];
      this.items[this.head++] = undefined;
      if (this.head === this.items.length) { this.items.length = 0; this.head = 0; }
      else if (this.head > 1024 && this.head * 2 > this.items.length) { this.items = this.items.slice(this.head); this.head = 0; }
      return value;
    }
    clear() { this.items.length = 0; this.head = 0; }
  }
  // Records hold the internal slots. A public object gets its record through a private field.
  let slot;
  class Stamp extends class { constructor(o) { return o; } } {
    #r;
    constructor(o, r) { super(o); this.#r = r; }
    static { slot = o => isObject(o) && #r in o ? o.#r : undefined; }
  }
  const stamp = (o, r) => { new Stamp(o, r); r.api = o; return r; };
  const brand = (o, Type) => { const r = slot(o); if (r instanceof Type) return r; throw illegal(); };
  const resetQueue = c => { c.queue.clear(); c.total = 0; };
  const enqueueWithSize = (c, value, size) => {
    if (!(size >= 0) || size === Infinity) throw new RangeError('Invalid chunk size');
    c.queue.push(value); c.queue.push(size); c.total += size;
  };
  const dequeue = c => {
    const value = c.queue.shift();
    c.total -= c.queue.shift();
    if (c.total < 0) c.total = 0;
    return value;
  };

  class RS { state = 'readable'; reader = undefined; storedError = undefined; disturbed = false; controller = undefined; ended = undefined; api = undefined; }
  class Reader {
    stream = undefined; closed = undefined; requests = new Queue(); api = undefined; byob;
    constructor(byob) { this.byob = byob; }
  }
  // Records declare all slots as fields, so a patched Object.prototype setter is never called.
  class RController {
    queue = new Queue(); total = 0; started = false; closeRequested = false; pulling = false; pullAgain = false;
    pull = undefined; cancel = undefined; size = undefined; auto = undefined; byobRequest = null; pending = new Queue(); api = undefined;
    stream; bytes; hwm; pulled; pullFailed;
    constructor(stream, bytes, hwm) {
      this.stream = stream; this.bytes = bytes; this.hwm = hwm;
      this.pulled = () => { this.pulling = false; if (this.pullAgain) { this.pullAgain = false; callPullIfNeeded(this); } };
      this.pullFailed = error => rcError(this, error);
    }
  }
  class PullInto {
    filled = 0; buffer; bufferByteLength; byteOffset; byteLength; min; elementSize; ctor; type;
    constructor(buffer, byteOffset, byteLength, min, elementSize, ctor, type) {
      this.buffer = buffer; this.bufferByteLength = buffer.byteLength; this.byteOffset = byteOffset; this.byteLength = byteLength;
      this.min = min; this.elementSize = elementSize; this.ctor = ctor; this.type = type;
    }
  }
  class BYOBRequest { api = undefined; controller; view; constructor(controller, view) { this.controller = controller; this.view = view; } }
  class ReadRequest {
    promise = undefined;
    res = undefined;
    rej = undefined;
    chunk(value) { this.settle({ value, done: false }); }
    close(value) { this.settle({ value, done: true }); }
    settle(result) { if (this.res) this.res(result); else this.promise = P.resolve(result); }
    error(error) { if (this.rej) this.rej(error); else this.promise = P.reject(error); }
    wait() { return this.promise ?? new P((resolve, reject) => { this.res = resolve; this.rej = reject; }); }
  }

  const readableClose = s => {
    s.state = 'closed';
    s.ended?.resolve();
    const r = s.reader;
    if (!r) return;
    r.closed.resolve();
    if (!r.byob && r.requests.length) {
      const requests = r.requests;
      r.requests = new Queue();
      while (requests.length) requests.shift().close();
    }
  };
  const errorRequests = (r, error) => {
    const requests = r.requests;
    if (!requests.length) return;
    r.requests = new Queue();
    while (requests.length) requests.shift().error(error);
  };
  const readableError = (s, error) => {
    s.state = 'errored'; s.storedError = error;
    s.ended?.reject(error);
    const r = s.reader;
    if (!r) return;
    r.closed.reject(error); handled(r.closed.promise);
    errorRequests(r, error);
  };
  const readableCancel = (s, reason) => {
    s.disturbed = true;
    if (s.state === 'closed') return P.resolve();
    if (s.state === 'errored') return P.reject(s.storedError);
    readableClose(s);
    const r = s.reader;
    if (r?.byob && r.requests.length) {
      const requests = r.requests;
      r.requests = new Queue();
      while (requests.length) requests.shift().close(undefined);
    }
    const c = s.controller;
    if (c.bytes) clearPendingPullIntos(c);
    resetQueue(c);
    const result = c.cancel(reason);
    clearAlgorithms(c);
    return react(result, noop);
  };
  const acquireReader = (s, byob, api) => {
    if (s.reader) throw new TypeError('ReadableStream is locked');
    if (byob && !s.controller.bytes) throw new TypeError('Expected a readable byte stream');
    const r = stamp(api ?? Object.create((byob ? ReadableStreamBYOBReader : ReadableStreamDefaultReader).prototype), new Reader(byob));
    r.stream = s; s.reader = r; r.closed = new Deferred();
    if (s.state === 'closed') r.closed.resolve();
    else if (s.state === 'errored') { r.closed.reject(s.storedError); handled(r.closed.promise); }
    return r;
  };
  const readerRelease = r => {
    const s = r.stream, c = s.controller;
    r.closed = rejectWith(r.closed, new TypeError('Reader was released'));
    if (c.bytes && c.pending.length) {
      const first = c.pending.first;
      first.type = 'none'; c.pending.clear(); c.pending.push(first);
    }
    s.reader = undefined; r.stream = undefined;
    errorRequests(r, new TypeError('Reader was released'));
  };
  const readerRead = (r, request) => {
    const s = r.stream;
    s.disturbed = true;
    if (s.state === 'closed') request.close();
    else if (s.state === 'errored') request.error(s.storedError);
    else pullSteps(s.controller, request);
  };
  const byobRead = (r, view, min, request) => {
    const s = r.stream;
    s.disturbed = true;
    if (s.state === 'errored') request.error(s.storedError);
    else pullInto(s.controller, view, min, request);
  };
  const pullSteps = (c, request) => {
    const s = c.stream;
    if (c.bytes) {
      if (c.total > 0) return fillReadRequestFromQueue(c, request);
      if (c.auto !== undefined) {
        let buffer;
        try { buffer = new ArrayBuffer(c.auto); } catch (error) { return request.error(error); }
        c.pending.push(new PullInto(buffer, 0, c.auto, 1, 1, Uint8Array, 'default'));
      }
    } else if (c.queue.length) {
      const chunk = dequeue(c);
      if (c.closeRequested && !c.queue.length) { clearAlgorithms(c); readableClose(s); }
      else callPullIfNeeded(c);
      return request.chunk(chunk);
    }
    s.reader.requests.push(request);
    callPullIfNeeded(c);
  };

  const canCloseOrEnqueue = c => !c.closeRequested && c.stream.state === 'readable';
  const desiredSize = c => { const state = c.stream.state; return state === 'errored' ? null : state === 'closed' ? 0 : c.hwm - c.total; };
  const shouldCallPull = c => c.started && canCloseOrEnqueue(c) && (c.stream.reader?.requests.length > 0 || desiredSize(c) > 0);
  const callPullIfNeeded = c => {
    if (!shouldCallPull(c)) return;
    if (c.pulling) { c.pullAgain = true; return; }
    c.pulling = true;
    react(c.pull(), c.pulled, c.pullFailed);
  };
  const clearAlgorithms = c => { c.pull = undefined; c.cancel = undefined; c.size = undefined; };
  const rcClose = c => {
    if (!canCloseOrEnqueue(c)) return;
    c.closeRequested = true;
    if (!c.queue.length) { clearAlgorithms(c); readableClose(c.stream); }
  };
  const rcEnqueue = (c, chunk) => {
    if (!canCloseOrEnqueue(c)) return;
    const r = c.stream.reader;
    if (r?.requests.length) r.requests.shift().chunk(chunk);
    else {
      try { enqueueWithSize(c, chunk, c.size === undefined ? 1 : +apply(c.size, undefined, [chunk])); }
      catch (error) { rcError(c, error); throw error; }
    }
    callPullIfNeeded(c);
  };
  const rcError = (c, error) => {
    const s = c.stream;
    if (s.state !== 'readable') return;
    if (c.bytes) clearPendingPullIntos(c);
    resetQueue(c); clearAlgorithms(c); readableError(s, error);
  };
  const readableController = (s, bytes, hwm) => {
    const c = stamp(Object.create((bytes ? ReadableByteStreamController : ReadableStreamDefaultController).prototype), new RController(s, bytes, hwm));
    s.controller = c;
    return c;
  };
  const startReadable = (c, result) => upon(resolveWith(result), () => { c.started = true; callPullIfNeeded(c); }, error => rcError(c, error));
  const createReadable = (start, pull, cancel, hwm, size, bytes = false) => {
    const s = new RS();
    stamp(Object.create(ReadableStream.prototype), s);
    const c = readableController(s, bytes, hwm);
    c.size = size; c.pull = pull; c.cancel = cancel;
    startReadable(c, start);
    return s;
  };

  const clearPendingPullIntos = c => { invalidateBYOBRequest(c); c.pending.clear(); };
  const invalidateBYOBRequest = c => {
    const request = c.byobRequest;
    if (!request) return;
    request.controller = undefined; request.view = null; c.byobRequest = null;
  };
  const getBYOBRequest = c => {
    if (c.byobRequest === null && c.pending.length) {
      const d = c.pending.first;
      c.byobRequest = stamp(Object.create(ReadableStreamBYOBRequest.prototype), new BYOBRequest(c, new Uint8Array(d.buffer, d.byteOffset + d.filled, d.byteLength - d.filled)));
    }
    return c.byobRequest;
  };
  const byteClose = c => {
    if (c.closeRequested || c.stream.state !== 'readable') return;
    if (c.total > 0) { c.closeRequested = true; return; }
    if (c.pending.length) {
      const first = c.pending.first;
      if (first.filled % first.elementSize) {
        const error = new TypeError('Insufficient bytes to fill elements in the given buffer');
        rcError(c, error);
        throw error;
      }
    }
    clearAlgorithms(c); readableClose(c.stream);
  };
  const enqueueChunk = (c, buffer, byteOffset, byteLength) => { c.queue.push(new Uint8Array(buffer, byteOffset, byteLength)); c.total += byteLength; };
  const enqueueCloned = (c, buffer, byteOffset, byteLength) => {
    let clone;
    try { clone = buffer.slice(byteOffset, byteOffset + byteLength); } catch (error) { rcError(c, error); throw error; }
    enqueueChunk(c, clone, 0, byteLength);
  };
  const enqueueDetachedPullInto = (c, d) => {
    if (d.filled > 0) enqueueCloned(c, d.buffer, d.byteOffset, d.filled);
    c.pending.shift();
  };
  const byteEnqueue = (c, chunk) => {
    const s = c.stream;
    if (c.closeRequested || s.state !== 'readable') return;
    const { buffer, byteOffset, byteLength } = chunk;
    if (buffer.detached) throw new TypeError('Chunk buffer is detached');
    const transferred = transfer(buffer);
    if (c.pending.length) {
      const first = c.pending.first;
      if (first.buffer.detached) throw new TypeError('BYOB request buffer is detached');
      invalidateBYOBRequest(c);
      first.buffer = transfer(first.buffer);
      if (first.type === 'none') enqueueDetachedPullInto(c, first);
    }
    const r = s.reader;
    if (r && !r.byob) {
      processReadRequests(c, r);
      if (!r.requests.length) enqueueChunk(c, transferred, byteOffset, byteLength);
      else {
        if (c.pending.length) c.pending.shift();
        r.requests.shift().chunk(new Uint8Array(transferred, byteOffset, byteLength));
      }
    } else if (r) {
      enqueueChunk(c, transferred, byteOffset, byteLength);
      commitAll(s, processPullIntos(c));
    } else enqueueChunk(c, transferred, byteOffset, byteLength);
    callPullIfNeeded(c);
  };
  const fillPullIntoFromQueue = (c, d) => {
    const maxFilled = d.filled + Math.min(c.total, d.byteLength - d.filled), aligned = maxFilled - maxFilled % d.elementSize;
    let remaining = maxFilled - d.filled, ready = false;
    if (aligned >= d.min) { remaining = aligned - d.filled; ready = true; }
    while (remaining > 0) {
      const head = c.queue.first, count = Math.min(remaining, head.byteLength);
      new Uint8Array(d.buffer, d.byteOffset + d.filled, count).set(count === head.byteLength ? head : new Uint8Array(head.buffer, head.byteOffset, count));
      if (count === head.byteLength) c.queue.shift();
      else c.queue.first = new Uint8Array(head.buffer, head.byteOffset + count, head.byteLength - count);
      c.total -= count; d.filled += count; remaining -= count;
    }
    return ready;
  };
  const fillReadRequestFromQueue = (c, request) => {
    const view = c.queue.shift();
    c.total -= view.byteLength;
    handleQueueDrain(c);
    request.chunk(view);
  };
  const handleQueueDrain = c => {
    if (c.total === 0 && c.closeRequested) { clearAlgorithms(c); readableClose(c.stream); }
    else callPullIfNeeded(c);
  };
  const processReadRequests = (c, r) => { while (r.requests.length && c.total > 0) fillReadRequestFromQueue(c, r.requests.shift()); };
  const processPullIntos = c => {
    const filled = [];
    while (c.pending.length && c.total > 0) {
      const d = c.pending.first;
      if (fillPullIntoFromQueue(c, d)) { c.pending.shift(); filled.push(d); }
    }
    return filled;
  };
  const convertPullInto = d => new d.ctor(transfer(d.buffer), d.byteOffset, d.filled / d.elementSize);
  const commitPullInto = (s, d) => {
    const done = s.state === 'closed', view = convertPullInto(d), request = s.reader.requests.shift();
    if (!done) request.chunk(view);
    else request.close(d.type === 'default' ? undefined : view);
  };
  const commitAll = (s, filled) => { for (const d of filled) commitPullInto(s, d); };
  const pullInto = (c, view, min, request) => {
    const s = c.stream, name = apply(typedTag, view, []), ctor = name ? typed[name] : DataView, elementSize = name ? ctor.BYTES_PER_ELEMENT : 1;
    const byteOffset = view.byteOffset, byteLength = view.byteLength;
    let buffer;
    try { buffer = transfer(view.buffer); } catch (error) { return request.error(error); }
    const d = new PullInto(buffer, byteOffset, byteLength, min * elementSize, elementSize, ctor, 'byob');
    if (c.pending.length) { c.pending.push(d); s.reader.requests.push(request); return; }
    if (s.state === 'closed') return request.close(new ctor(d.buffer, d.byteOffset, 0));
    if (c.total > 0) {
      if (fillPullIntoFromQueue(c, d)) {
        const filled = convertPullInto(d);
        handleQueueDrain(c);
        return request.chunk(filled);
      }
      if (c.closeRequested) {
        const error = new TypeError('Insufficient bytes to fill elements in the given buffer');
        rcError(c, error);
        return request.error(error);
      }
    }
    c.pending.push(d); s.reader.requests.push(request);
    callPullIfNeeded(c);
  };
  const respondInternal = (c, bytesWritten) => {
    const first = c.pending.first, s = c.stream;
    invalidateBYOBRequest(c);
    if (s.state === 'closed') {
      if (first.type === 'none') c.pending.shift();
      const r = s.reader;
      if (r?.byob) {
        const filled = [];
        while (filled.length < r.requests.length) filled.push(c.pending.shift());
        commitAll(s, filled);
      }
    } else {
      first.filled += bytesWritten;
      if (first.type === 'none') {
        enqueueDetachedPullInto(c, first);
        commitAll(s, processPullIntos(c));
      } else if (first.filled >= first.min) {
        c.pending.shift();
        const remainder = first.filled % first.elementSize;
        if (remainder > 0) enqueueCloned(c, first.buffer, first.byteOffset + first.filled - remainder, remainder);
        first.filled -= remainder;
        const filled = processPullIntos(c);
        commitPullInto(s, first);
        commitAll(s, filled);
      }
    }
    callPullIfNeeded(c);
  };
  const respond = (c, bytesWritten) => {
    const first = c.pending.first;
    if (c.stream.state === 'closed') { if (bytesWritten !== 0) throw new TypeError('bytesWritten must be 0 when the stream is closed'); }
    else {
      if (bytesWritten === 0) throw new TypeError('bytesWritten must be greater than 0 when the stream is readable');
      if (first.filled + bytesWritten > first.byteLength) throw new RangeError('bytesWritten out of range');
    }
    first.buffer = transfer(first.buffer);
    respondInternal(c, bytesWritten);
  };
  const respondWithNewView = (c, view) => {
    const first = c.pending.first, byteLength = view.byteLength;
    if (c.stream.state === 'closed') { if (byteLength !== 0) throw new TypeError('The view must be empty when the stream is closed'); }
    else if (byteLength === 0) throw new TypeError('The view must not be empty when the stream is readable');
    if (first.byteOffset + first.filled !== view.byteOffset) throw new RangeError('The view has a different offset');
    if (first.bufferByteLength !== view.buffer.byteLength) throw new RangeError('The view has a different buffer length');
    if (first.filled + byteLength > first.byteLength) throw new RangeError('The view is too long');
    first.buffer = transfer(view.buffer);
    respondInternal(c, byteLength);
  };

  const pipe = (source, dest, preventClose, preventAbort, preventCancel, signal) => {
    const reader = acquireReader(source, false), writer = acquireWriter(dest), result = new Deferred();
    source.disturbed = true;
    let shuttingDown = false, currentWrite = RESOLVED, abort;
    const finalize = (isError, error) => {
      writerRelease(writer); readerRelease(reader);
      if (signal) signal.removeEventListener('abort', abort);
      if (isError) result.reject(error); else result.resolve();
    };
    const waitWrites = () => { const write = currentWrite; return react(write, () => write !== currentWrite ? waitWrites() : undefined); };
    const shutdown = (action, isError, error) => {
      if (shuttingDown) return;
      shuttingDown = true;
      const rest = action ? () => upon(action(), () => finalize(isError, error), error => finalize(true, error)) : () => finalize(isError, error);
      if (dest.state === 'writable' && !closeQueuedOrInFlight(dest)) upon(waitWrites(), rest);
      else rest();
    };
    let chunk;
    const write = () => {
      if (!writer.stream) return;
      currentWrite = react(writerWrite(writer, chunk), undefined, noop);
      chunk = undefined;
      loop();
    };
    const request = { chunk(value) { chunk = value; microtask(write); }, close: noop, error: noop };
    const read = () => { if (!shuttingDown) readerRead(reader, request); };
    const loop = () => { if (!shuttingDown) upon(writer.ready.promise, read); };
    if (signal) {
      abort = () => {
        const error = signal.reason, actions = [];
        if (!preventAbort) actions.push(() => dest.state === 'writable' ? writableAbort(dest, error) : P.resolve());
        if (!preventCancel) actions.push(() => source.state === 'readable' ? readableCancel(source, error) : P.resolve());
        shutdown(() => {
          const all = new Deferred();
          let count = actions.length;
          if (!count) all.resolve();
          for (const action of actions) upon(action(), () => { if (!--count) all.resolve(); }, error => all.reject(error));
          return all.promise;
        }, true, error);
      };
      if (signal.aborted) { abort(); return result.promise; }
      signal.addEventListener('abort', abort);
    }
    const sourceErrored = error => shutdown(preventAbort ? undefined : () => writableAbort(dest, error), true, error);
    const destErrored = error => shutdown(preventCancel ? undefined : () => readableCancel(source, error), true, error);
    const sourceClosed = () => shutdown(preventClose ? undefined : () => writerCloseWithErrorPropagation(writer));
    if (source.state === 'errored') sourceErrored(source.storedError); else upon(reader.closed.promise, undefined, sourceErrored);
    if (dest.state === 'errored') destErrored(dest.storedError); else upon(writer.closed.promise, undefined, destErrored);
    if (source.state === 'closed') sourceClosed(); else upon(reader.closed.promise, sourceClosed);
    if (closeQueuedOrInFlight(dest) || dest.state === 'closed') destErrored(new TypeError('The destination stream closed before all data could be piped to it'));
    loop();
    return result.promise;
  };

  const defaultTee = s => {
    const reader = acquireReader(s, false), cancelled = new Deferred();
    let reading = false, again = false, canceled1 = false, canceled2 = false, reason1, reason2, branch1, branch2, pending;
    const deliver = () => {
      again = false;
      if (!canceled1) rcEnqueue(branch1.controller, pending);
      if (!canceled2) rcEnqueue(branch2.controller, pending);
      pending = undefined; reading = false;
      if (again) pull();
    };
    const request = {
      chunk(chunk) { pending = chunk; microtask(deliver); },
      close() {
        reading = false;
        if (!canceled1) rcClose(branch1.controller);
        if (!canceled2) rcClose(branch2.controller);
        if (!canceled1 || !canceled2) cancelled.resolve();
      },
      error() { reading = false; },
    };
    const pull = () => {
      if (reading) again = true;
      else { reading = true; readerRead(reader, request); }
      return RESOLVED;
    };
    const cancel1 = reason => { canceled1 = true; reason1 = reason; if (canceled2) cancelled.resolve(readableCancel(s, [reason1, reason2])); return cancelled.promise; };
    const cancel2 = reason => { canceled2 = true; reason2 = reason; if (canceled1) cancelled.resolve(readableCancel(s, [reason1, reason2])); return cancelled.promise; };
    branch1 = createReadable(undefined, pull, cancel1, 1);
    branch2 = createReadable(undefined, pull, cancel2, 1);
    upon(reader.closed.promise, undefined, error => {
      rcError(branch1.controller, error); rcError(branch2.controller, error);
      if (!canceled1 || !canceled2) cancelled.resolve();
    });
    return [branch1.api, branch2.api];
  };
  const byteTee = s => {
    const cancelled = new Deferred();
    let reader = acquireReader(s, false), reading = false, again1 = false, again2 = false, canceled1 = false, canceled2 = false, reason1, reason2, branch1, branch2;
    const forwardError = r => upon(r.closed.promise, undefined, error => {
      if (r !== reader) return;
      rcError(branch1.controller, error); rcError(branch2.controller, error);
      if (!canceled1 || !canceled2) cancelled.resolve();
    });
    const readDone = () => { reading = false; if (again1) pull1(); else if (again2) pull2(); };
    const cloneFailed = (error, a, b) => { rcError(a.controller, error); rcError(b.controller, error); cancelled.resolve(readableCancel(s, error)); };
    const pullDefault = () => {
      if (reader.byob) { readerRelease(reader); reader = acquireReader(s, false); forwardError(reader); }
      readerRead(reader, {
        chunk: chunk => microtask(() => {
          again1 = again2 = false;
          let chunk2 = chunk;
          if (!canceled1 && !canceled2) {
            try { chunk2 = cloneBytes(chunk); } catch (error) { return cloneFailed(error, branch1, branch2); }
          }
          if (!canceled1) byteEnqueue(branch1.controller, chunk);
          if (!canceled2) byteEnqueue(branch2.controller, chunk2);
          readDone();
        }),
        close: () => {
          reading = false;
          if (!canceled1) byteClose(branch1.controller);
          if (!canceled2) byteClose(branch2.controller);
          if (branch1.controller.pending.length) respond(branch1.controller, 0);
          if (branch2.controller.pending.length) respond(branch2.controller, 0);
          if (!canceled1 || !canceled2) cancelled.resolve();
        },
        error: () => { reading = false; },
      });
    };
    const pullBYOB = (view, forBranch2) => {
      if (!reader.byob) { readerRelease(reader); reader = acquireReader(s, true); forwardError(reader); }
      const byobBranch = forBranch2 ? branch2 : branch1, otherBranch = forBranch2 ? branch1 : branch2;
      byobRead(reader, view, 1, {
        chunk: chunk => microtask(() => {
          again1 = again2 = false;
          const byobCanceled = forBranch2 ? canceled2 : canceled1, otherCanceled = forBranch2 ? canceled1 : canceled2;
          if (!otherCanceled) {
            let clone;
            try { clone = cloneBytes(chunk); } catch (error) { return cloneFailed(error, byobBranch, otherBranch); }
            if (!byobCanceled) respondWithNewView(byobBranch.controller, chunk);
            byteEnqueue(otherBranch.controller, clone);
          } else if (!byobCanceled) respondWithNewView(byobBranch.controller, chunk);
          readDone();
        }),
        close: chunk => {
          reading = false;
          const byobCanceled = forBranch2 ? canceled2 : canceled1, otherCanceled = forBranch2 ? canceled1 : canceled2;
          if (!byobCanceled) byteClose(byobBranch.controller);
          if (!otherCanceled) byteClose(otherBranch.controller);
          if (chunk !== undefined) {
            if (!byobCanceled) respondWithNewView(byobBranch.controller, chunk);
            if (!otherCanceled && otherBranch.controller.pending.length) respond(otherBranch.controller, 0);
          }
          if (!byobCanceled || !otherCanceled) cancelled.resolve();
        },
        error: () => { reading = false; },
      });
    };
    const pull1 = () => {
      if (reading) { again1 = true; return RESOLVED; }
      reading = true;
      const request = getBYOBRequest(branch1.controller);
      if (request) pullBYOB(request.view, false); else pullDefault();
      return RESOLVED;
    };
    const pull2 = () => {
      if (reading) { again2 = true; return RESOLVED; }
      reading = true;
      const request = getBYOBRequest(branch2.controller);
      if (request) pullBYOB(request.view, true); else pullDefault();
      return RESOLVED;
    };
    const cancel1 = reason => { canceled1 = true; reason1 = reason; if (canceled2) cancelled.resolve(readableCancel(s, [reason1, reason2])); return cancelled.promise; };
    const cancel2 = reason => { canceled2 = true; reason2 = reason; if (canceled1) cancelled.resolve(readableCancel(s, [reason1, reason2])); return cancelled.promise; };
    branch1 = createReadable(undefined, pull1, cancel1, 0, undefined, true);
    branch2 = createReadable(undefined, pull2, cancel2, 0, undefined, true);
    forwardError(reader);
    return [branch1.api, branch2.api];
  };

  const readableFrom = iterable => {
    if (!isObject(iterable)) throw new TypeError('Expected an iterable object');
    let method = iterable[Symbol.asyncIterator], sync = false;
    if (method == null) { method = iterable[Symbol.iterator]; sync = true; }
    if (method == null) throw new TypeError('Expected an iterable object');
    if (typeof method !== 'function') throw new TypeError('Iterator method is not a function');
    const iterator = apply(method, iterable, []);
    if (!isObject(iterator)) throw new TypeError('Iterator is not an object');
    const next = iterator.next;
    let s;
    const step = result => {
      if (!isObject(result)) throw new TypeError('Iterator result is not an object');
      if (result.done) rcClose(s.controller); else rcEnqueue(s.controller, result.value);
    };
    const pull = () => {
      try {
        let result = apply(next, iterator, []);
        if (sync) {
          if (!isObject(result)) throw new TypeError('Iterator result is not an object');
          const done = !!result.done;
          result = react(P.resolve(result.value), value => ({ value, done }), error => {
            if (!done) { const close = iterator.return; if (close != null) apply(close, iterator, []); }
            throw error;
          });
        }
        return react(resolveWith(result), step);
      } catch (error) { return P.reject(error); }
    };
    const cancel = reason => {
      try {
        const close = iterator.return;
        if (close == null) return P.resolve();
        if (typeof close !== 'function') throw new TypeError('Iterator return is not a function');
        let result = apply(close, iterator, [reason]);
        if (sync) {
          if (!isObject(result)) throw new TypeError('Iterator result is not an object');
          result = react(P.resolve(result.value), value => ({ value, done: true }));
        }
        return react(resolveWith(result), result => { if (!isObject(result)) throw new TypeError('Iterator result is not an object'); });
      } catch (error) { return P.reject(error); }
    };
    s = createReadable(undefined, pull, cancel, 0);
    return s;
  };

  class Iter { ongoing = null; finished = false; api = undefined; reader; preventCancel; constructor(reader, preventCancel) { this.reader = reader; this.preventCancel = preventCancel; } }
  const END = {};
  const iterNext = it => {
    if (it.finished) return P.resolve({ value: undefined, done: true });
    const r = it.reader, d = new Deferred();
    readerRead(r, {
      chunk: chunk => d.resolve(chunk),
      close: () => { readerRelease(r); d.resolve(END); },
      error: error => { readerRelease(r); d.reject(error); },
    });
    return react(d.promise, value => {
      it.ongoing = null;
      if (value !== END) return { value, done: false };
      it.finished = true;
      return { value: undefined, done: true };
    }, error => { it.ongoing = null; it.finished = true; throw error; });
  };
  const iterReturn = (it, value) => {
    if (it.finished) return P.resolve();
    it.finished = true;
    const r = it.reader;
    if (it.preventCancel) { readerRelease(r); return P.resolve(); }
    const result = readableCancel(r.stream, value);
    readerRelease(r);
    return result;
  };
  const IteratorProto = Object.setPrototypeOf({
    next() {
      const it = slot(this);
      if (!(it instanceof Iter)) return P.reject(illegal());
      const steps = () => iterNext(it);
      return it.ongoing = it.ongoing ? react(it.ongoing, steps, steps) : steps();
    },
    return(value) {
      const it = slot(this);
      if (!(it instanceof Iter)) return P.reject(illegal());
      const steps = () => iterReturn(it, value);
      it.ongoing = it.ongoing ? react(it.ongoing, steps, steps) : steps();
      return react(it.ongoing, () => ({ value, done: true }));
    },
  }, Object.getPrototypeOf(Object.getPrototypeOf(async function* () {}).prototype));
  Object.defineProperty(IteratorProto, Symbol.toStringTag, { value: 'ReadableStream AsyncIterator', configurable: true });

  class ReadableStream {
    constructor(source = undefined, strategy = undefined) {
      if (source !== undefined && !isObject(source)) throw new TypeError('The underlying source must be an object');
      const [hwm, size] = strategyOf(strategy), src = source ?? EMPTY;
      const auto = src.autoAllocateChunkSize, autoSize = auto === undefined ? undefined : enforceRange(auto);
      const cancel = callback(src.cancel, 'cancel'), pull = callback(src.pull, 'pull'), start = callback(src.start, 'start'), type = src.type;
      if (type !== undefined && `${type}` !== 'bytes') throw new TypeError('Invalid stream type');
      const s = stamp(this, new RS()), bytes = type !== undefined;
      let c;
      if (bytes) {
        if (size !== undefined) throw new RangeError('Byte streams cannot have a size function');
        c = readableController(s, true, highWaterMark(hwm, 0));
        if (autoSize === 0) throw new TypeError('autoAllocateChunkSize must be greater than 0');
        c.auto = autoSize;
      } else {
        c = readableController(s, false, highWaterMark(hwm, 1));
        c.size = size;
      }
      const args = [c.api];
      c.pull = pull ? () => promiseCall(pull, source, args) : resolvedNoop;
      c.cancel = cancel ? reason => promiseCall(cancel, source, [reason]) : resolvedNoop;
      startReadable(c, start ? apply(start, source, args) : undefined);
    }
    get locked() { return brand(this, RS).reader !== undefined; }
    cancel(reason = undefined) {
      try {
        const s = brand(this, RS);
        if (s.reader) throw new TypeError('ReadableStream is locked');
        return readableCancel(s, reason);
      } catch (error) { return P.reject(error); }
    }
    getReader(options = undefined) {
      const s = brand(this, RS), mode = dict(options).mode;
      if (mode === undefined) return acquireReader(s, false).api;
      if (`${mode}` !== 'byob') throw new TypeError('Invalid reader mode');
      return acquireReader(s, true).api;
    }
    pipeThrough(transform, options = undefined) {
      const s = brand(this, RS), pair = dict(transform), readable = slot(pair.readable);
      if (!(readable instanceof RS)) throw new TypeError('transform.readable must be a ReadableStream');
      const writable = slot(pair.writable);
      if (!(writable instanceof WS)) throw new TypeError('transform.writable must be a WritableStream');
      const [preventAbort, preventCancel, preventClose, signal] = pipeOptions(options);
      if (s.reader) throw new TypeError('ReadableStream is locked');
      if (writable.writer) throw new TypeError('WritableStream is locked');
      handled(pipe(s, writable, preventClose, preventAbort, preventCancel, signal));
      return readable.api;
    }
    pipeTo(destination, options = undefined) {
      try {
        const s = brand(this, RS), dest = slot(destination);
        if (!(dest instanceof WS)) throw new TypeError('destination must be a WritableStream');
        const [preventAbort, preventCancel, preventClose, signal] = pipeOptions(options);
        if (s.reader) throw new TypeError('ReadableStream is locked');
        if (dest.writer) throw new TypeError('WritableStream is locked');
        return pipe(s, dest, preventClose, preventAbort, preventCancel, signal);
      } catch (error) { return P.reject(error); }
    }
    tee() { const s = brand(this, RS); return s.controller.bytes ? byteTee(s) : defaultTee(s); }
    values(options = undefined) {
      const s = brand(this, RS), preventCancel = !!dict(options).preventCancel;
      return stamp(Object.create(IteratorProto), new Iter(acquireReader(s, false), preventCancel)).api;
    }
    static from(asyncIterable) { return readableFrom(asyncIterable).api; }
  }
  Object.defineProperty(ReadableStream.prototype, Symbol.asyncIterator, { value: ReadableStream.prototype.values, writable: true, configurable: true });
  const pipeOptions = options => {
    const o = dict(options), preventAbort = !!o.preventAbort, preventCancel = !!o.preventCancel, preventClose = !!o.preventClose, signal = o.signal;
    if (signal !== undefined && !(signal instanceof globalThis.AbortSignal)) throw new TypeError('signal must be an AbortSignal');
    return [preventAbort, preventCancel, preventClose, signal];
  };
  const readerOf = (o, byob) => { const r = slot(o); if (r instanceof Reader && r.byob === byob) return r; throw illegal(); };
  const released = () => new TypeError('Reader was released');
  class ReadableStreamDefaultReader {
    constructor(stream) { acquireReader(brand(stream, RS), false, this); }
    read() {
      let r;
      try { r = readerOf(this, false); } catch (error) { return P.reject(error); }
      if (!r.stream) return P.reject(released());
      const request = new ReadRequest();
      readerRead(r, request);
      return request.wait();
    }
    releaseLock() { const r = readerOf(this, false); if (r.stream) readerRelease(r); }
    get closed() { try { return readerOf(this, false).closed.promise; } catch (error) { return P.reject(error); } }
    cancel(reason = undefined) {
      try {
        const r = readerOf(this, false);
        return r.stream ? readableCancel(r.stream, reason) : P.reject(released());
      } catch (error) { return P.reject(error); }
    }
  }
  class ReadableStreamBYOBReader {
    constructor(stream) { acquireReader(brand(stream, RS), true, this); }
    read(view, options = undefined) {
      try {
        const r = readerOf(this, true);
        checkView(view);
        const o = dict(options), min = o.min === undefined ? 1 : enforceRange(o.min);
        if (view.byteLength === 0) throw new TypeError('view must have non-zero byteLength');
        if (view.buffer.byteLength === 0) throw new TypeError('view buffer must have non-zero byteLength');
        if (view.buffer.detached) throw new TypeError('view buffer is detached');
        if (min === 0) throw new TypeError('min must be greater than 0');
        const name = apply(typedTag, view, []);
        if (min > (name ? view.byteLength / typed[name].BYTES_PER_ELEMENT : view.byteLength)) throw new RangeError('min is larger than the view');
        if (!r.stream) throw released();
        const request = new ReadRequest();
        byobRead(r, view, min, request);
        return request.wait();
      } catch (error) { return P.reject(error); }
    }
    releaseLock() { const r = readerOf(this, true); if (r.stream) readerRelease(r); }
    get closed() { try { return readerOf(this, true).closed.promise; } catch (error) { return P.reject(error); } }
    cancel(reason = undefined) {
      try {
        const r = readerOf(this, true);
        return r.stream ? readableCancel(r.stream, reason) : P.reject(released());
      } catch (error) { return P.reject(error); }
    }
  }
  const controllerOf = (o, bytes) => { const c = slot(o); if (c instanceof RController && c.bytes === bytes) return c; throw illegal(); };
  class ReadableStreamDefaultController {
    constructor() { throw new TypeError('Illegal constructor'); }
    get desiredSize() { return desiredSize(controllerOf(this, false)); }
    close() {
      const c = controllerOf(this, false);
      if (!canCloseOrEnqueue(c)) throw new TypeError('The stream is not in a state that permits close');
      rcClose(c);
    }
    enqueue(chunk = undefined) {
      const c = controllerOf(this, false);
      if (!canCloseOrEnqueue(c)) throw new TypeError('The stream is not in a state that permits enqueue');
      rcEnqueue(c, chunk);
    }
    error(error = undefined) { rcError(controllerOf(this, false), error); }
  }
  class ReadableByteStreamController {
    constructor() { throw new TypeError('Illegal constructor'); }
    get byobRequest() { return getBYOBRequest(controllerOf(this, true))?.api ?? null; }
    get desiredSize() { return desiredSize(controllerOf(this, true)); }
    close() {
      const c = controllerOf(this, true);
      if (c.closeRequested) throw new TypeError('The stream is already closing');
      if (c.stream.state !== 'readable') throw new TypeError('The stream is not readable');
      byteClose(c);
    }
    enqueue(chunk) {
      const c = controllerOf(this, true);
      checkView(chunk);
      if (chunk.byteLength === 0) throw new TypeError('chunk must have non-zero byteLength');
      if (chunk.buffer.byteLength === 0) throw new TypeError('chunk buffer must have non-zero byteLength');
      if (c.closeRequested) throw new TypeError('The stream is already closing');
      if (c.stream.state !== 'readable') throw new TypeError('The stream is not readable');
      byteEnqueue(c, chunk);
    }
    error(error = undefined) { rcError(controllerOf(this, true), error); }
  }
  class ReadableStreamBYOBRequest {
    constructor() { throw new TypeError('Illegal constructor'); }
    get view() { return brand(this, BYOBRequest).view; }
    respond(bytesWritten) {
      const request = brand(this, BYOBRequest), count = enforceRange(bytesWritten);
      if (!request.controller) throw new TypeError('This BYOB request has been invalidated');
      if (request.view.buffer.detached) throw new TypeError('The BYOB request buffer is detached');
      respond(request.controller, count);
    }
    respondWithNewView(view) {
      const request = brand(this, BYOBRequest);
      checkView(view);
      if (!request.controller) throw new TypeError('This BYOB request has been invalidated');
      if (view.buffer.detached) throw new TypeError('The view buffer is detached');
      respondWithNewView(request.controller, view);
    }
  }

  class WS {
    state = 'writable'; storedError = undefined; writer = undefined; controller = undefined; backpressure = false;
    inFlightWrite = undefined; closeRequest = undefined; inFlightClose = undefined; pendingAbort = undefined; writeRequests = new Queue(); ended = undefined; api = undefined;
  }
  class Writer { stream = undefined; ready = undefined; closed = undefined; api = undefined; }
  class WController {
    queue = new Queue(); total = 0; started = false; write = undefined; close = undefined; abort = undefined;
    abortController = undefined; aborted = false; abortReason = undefined; api = undefined;
    stream; hwm; size; written; writeFailed;
    constructor(stream, hwm, size) {
      this.stream = stream; this.hwm = hwm; this.size = size;
      this.written = () => {
        const s = this.stream;
        s.inFlightWrite.resolve(); s.inFlightWrite = undefined;
        dequeue(this);
        if (!closeQueuedOrInFlight(s) && s.state === 'writable') updateBackpressure(s, this.hwm - this.total <= 0);
        wcAdvance(this);
      };
      this.writeFailed = error => {
        const s = this.stream;
        if (s.state === 'writable') wcClearAlgorithms(this);
        s.inFlightWrite.reject(error); s.inFlightWrite = undefined;
        dealWithRejection(s, error);
      };
    }
  }
  const CLOSE = {};
  const closeQueuedOrInFlight = s => s.closeRequest !== undefined || s.inFlightClose !== undefined;
  const acquireWriter = (s, api) => {
    if (s.writer) throw new TypeError('WritableStream is locked');
    const w = stamp(api ?? Object.create(WritableStreamDefaultWriter.prototype), new Writer());
    w.stream = s; s.writer = w; w.ready = new Deferred(); w.closed = new Deferred();
    const state = s.state;
    if (state === 'writable') { if (closeQueuedOrInFlight(s) || !s.backpressure) w.ready.resolve(); }
    else if (state === 'erroring') w.ready = rejectWith(w.ready, s.storedError);
    else if (state === 'closed') { w.ready.resolve(); w.closed.resolve(); }
    else { w.ready = rejectWith(w.ready, s.storedError); w.closed = rejectWith(w.closed, s.storedError); }
    return w;
  };
  const writableAbort = (s, reason) => {
    if (s.state === 'closed' || s.state === 'errored') return P.resolve();
    const c = s.controller;
    if (c.abortController) c.abortController.abort(reason);
    else if (!c.aborted) { c.aborted = true; c.abortReason = reason; }
    const state = s.state;
    if (state === 'closed' || state === 'errored') return P.resolve();
    if (s.pendingAbort) return s.pendingAbort.promise;
    const wasErroring = state === 'erroring', d = new Deferred();
    d.reason = wasErroring ? undefined : reason; d.wasErroring = wasErroring;
    s.pendingAbort = d;
    if (!wasErroring) startErroring(s, reason);
    return d.promise;
  };
  const writableClose = s => {
    if (s.state === 'closed' || s.state === 'errored') return P.reject(new TypeError('The stream is closed or errored'));
    const d = new Deferred();
    s.closeRequest = d;
    if (s.writer && s.backpressure && s.state === 'writable') s.writer.ready.resolve();
    enqueueWithSize(s.controller, CLOSE, 0);
    wcAdvance(s.controller);
    return d.promise;
  };
  const dealWithRejection = (s, error) => { if (s.state === 'writable') startErroring(s, error); else finishErroring(s); };
  const startErroring = (s, reason) => {
    s.state = 'erroring'; s.storedError = reason;
    if (s.writer) s.writer.ready = rejectWith(s.writer.ready, reason);
    if (!s.inFlightWrite && !s.inFlightClose && s.controller.started) finishErroring(s);
  };
  const finishErroring = s => {
    s.state = 'errored';
    const c = s.controller, error = s.storedError;
    resetQueue(c);
    const requests = s.writeRequests;
    if (requests.length) { s.writeRequests = new Queue(); while (requests.length) requests.shift().reject(error); }
    const abort = s.pendingAbort;
    if (!abort) return rejectCloseIfNeeded(s);
    s.pendingAbort = undefined;
    if (abort.wasErroring) { abort.reject(error); return rejectCloseIfNeeded(s); }
    const result = c.abort(abort.reason);
    wcClearAlgorithms(c);
    upon(result, () => { abort.resolve(); rejectCloseIfNeeded(s); }, reason => { abort.reject(reason); rejectCloseIfNeeded(s); });
  };
  const rejectCloseIfNeeded = s => {
    if (s.closeRequest) { s.closeRequest.reject(s.storedError); s.closeRequest = undefined; }
    if (s.writer) s.writer.closed = rejectWith(s.writer.closed, s.storedError);
    s.ended?.reject(s.storedError);
  };
  const updateBackpressure = (s, backpressure) => {
    const w = s.writer;
    if (w && backpressure !== s.backpressure) { if (backpressure) w.ready = new Deferred(); else w.ready.resolve(); }
    s.backpressure = backpressure;
  };
  const writerCloseWithErrorPropagation = w => {
    const s = w.stream;
    if (closeQueuedOrInFlight(s) || s.state === 'closed') return P.resolve();
    if (s.state === 'errored') return P.reject(s.storedError);
    return writableClose(s);
  };
  const writerRelease = w => {
    const error = new TypeError('Writer was released');
    w.ready = rejectWith(w.ready, error); w.closed = rejectWith(w.closed, error);
    w.stream.writer = undefined; w.stream = undefined;
  };
  const writerWrite = (w, chunk) => {
    const s = w.stream, c = s.controller;
    let size = 1;
    if (c.size !== undefined) {
      try { size = +apply(c.size, undefined, [chunk]); } catch (error) { if (s.state === 'writable') wcError(c, error); }
    }
    if (s !== w.stream) return P.reject(released());
    const state = s.state;
    if (state === 'errored') return P.reject(s.storedError);
    if (closeQueuedOrInFlight(s) || state === 'closed') return P.reject(new TypeError('The stream is closing or closed'));
    if (state === 'erroring') return P.reject(s.storedError);
    const d = new Deferred();
    s.writeRequests.push(d);
    try { enqueueWithSize(c, chunk, size); } catch (error) { if (s.state === 'writable') wcError(c, error); return d.promise; }
    if (!closeQueuedOrInFlight(s) && s.state === 'writable') updateBackpressure(s, c.hwm - c.total <= 0);
    wcAdvance(c);
    return d.promise;
  };
  const wcAdvance = c => {
    const s = c.stream;
    if (!c.started || s.inFlightWrite) return;
    if (s.state === 'erroring') return finishErroring(s);
    if (!c.queue.length) return;
    const value = c.queue.first;
    if (value === CLOSE) {
      s.inFlightClose = s.closeRequest; s.closeRequest = undefined;
      dequeue(c);
      const result = c.close();
      wcClearAlgorithms(c);
      upon(result, () => {
        s.inFlightClose.resolve(); s.inFlightClose = undefined;
        if (s.state === 'erroring') {
          s.storedError = undefined;
          if (s.pendingAbort) { s.pendingAbort.resolve(); s.pendingAbort = undefined; }
        }
        s.state = 'closed';
        if (s.writer) s.writer.closed.resolve();
        s.ended?.resolve();
      }, error => {
        s.inFlightClose.reject(error); s.inFlightClose = undefined;
        if (s.pendingAbort) { s.pendingAbort.reject(error); s.pendingAbort = undefined; }
        dealWithRejection(s, error);
      });
    } else {
      s.inFlightWrite = s.writeRequests.shift();
      react(c.write(value), c.written, c.writeFailed);
    }
  };
  const wcClearAlgorithms = c => { c.write = undefined; c.close = undefined; c.abort = undefined; c.size = undefined; };
  const wcError = (c, error) => { wcClearAlgorithms(c); startErroring(c.stream, error); };
  const wcErrorIfNeeded = (c, error) => { if (c.stream.state === 'writable') wcError(c, error); };
  const writableController = (s, hwm, size) => {
    const c = stamp(Object.create(WritableStreamDefaultController.prototype), new WController(s, hwm, size));
    s.controller = c;
    updateBackpressure(s, hwm <= 0);
    return c;
  };
  const startWritable = (c, result) => upon(resolveWith(result), () => { c.started = true; wcAdvance(c); }, error => { c.started = true; dealWithRejection(c.stream, error); });

  class WritableStream {
    constructor(sink = undefined, strategy = undefined) {
      if (sink !== undefined && !isObject(sink)) throw new TypeError('The underlying sink must be an object');
      const [hwm, size] = strategyOf(strategy), dest = sink ?? EMPTY;
      const abort = callback(dest.abort, 'abort'), close = callback(dest.close, 'close'), start = callback(dest.start, 'start'), type = dest.type, write = callback(dest.write, 'write');
      if (type !== undefined) throw new RangeError('Invalid sink type');
      const s = stamp(this, new WS()), c = writableController(s, highWaterMark(hwm, 1), size), args = [c.api];
      c.write = write ? chunk => promiseCall(write, sink, [chunk, c.api]) : resolvedNoop;
      c.close = close ? () => promiseCall(close, sink, []) : resolvedNoop;
      c.abort = abort ? reason => promiseCall(abort, sink, [reason]) : resolvedNoop;
      startWritable(c, start ? apply(start, sink, args) : undefined);
    }
    get locked() { return brand(this, WS).writer !== undefined; }
    abort(reason = undefined) {
      try {
        const s = brand(this, WS);
        if (s.writer) throw new TypeError('WritableStream is locked');
        return writableAbort(s, reason);
      } catch (error) { return P.reject(error); }
    }
    close() {
      try {
        const s = brand(this, WS);
        if (s.writer) throw new TypeError('WritableStream is locked');
        if (closeQueuedOrInFlight(s)) throw new TypeError('The stream is already closing');
        return writableClose(s);
      } catch (error) { return P.reject(error); }
    }
    getWriter() { return acquireWriter(brand(this, WS)).api; }
  }
  class WritableStreamDefaultWriter {
    constructor(stream) { acquireWriter(brand(stream, WS), this); }
    get closed() { try { return brand(this, Writer).closed.promise; } catch (error) { return P.reject(error); } }
    get desiredSize() {
      const w = brand(this, Writer), s = w.stream;
      if (!s) throw released();
      return s.state === 'errored' || s.state === 'erroring' ? null : s.state === 'closed' ? 0 : s.controller.hwm - s.controller.total;
    }
    get ready() { try { return brand(this, Writer).ready.promise; } catch (error) { return P.reject(error); } }
    abort(reason = undefined) {
      try {
        const w = brand(this, Writer);
        return w.stream ? writableAbort(w.stream, reason) : P.reject(released());
      } catch (error) { return P.reject(error); }
    }
    close() {
      try {
        const w = brand(this, Writer), s = w.stream;
        if (!s) throw released();
        if (closeQueuedOrInFlight(s)) throw new TypeError('The stream is already closing');
        return writableClose(s);
      } catch (error) { return P.reject(error); }
    }
    releaseLock() { const w = brand(this, Writer); if (w.stream) writerRelease(w); }
    write(chunk = undefined) {
      let w;
      try { w = brand(this, Writer); } catch (error) { return P.reject(error); }
      return w.stream ? writerWrite(w, chunk) : P.reject(released());
    }
  }
  class WritableStreamDefaultController {
    constructor() { throw new TypeError('Illegal constructor'); }
    get signal() {
      const c = brand(this, WController);
      if (!c.abortController) {
        c.abortController = new globalThis.AbortController();
        if (c.aborted) c.abortController.abort(c.abortReason);
      }
      return c.abortController.signal;
    }
    error(error = undefined) { const c = brand(this, WController); if (c.stream.state === 'writable') wcError(c, error); }
  }

  class TS { backpressure = undefined; backpressureChange = undefined; controller = undefined; readable = undefined; writable = undefined; api = undefined; }
  class TController { stream = undefined; transform = undefined; flush = undefined; cancel = undefined; finish = undefined; api = undefined; }
  const tsSetBackpressure = (ts, backpressure) => {
    ts.backpressureChange?.resolve();
    ts.backpressureChange = new Deferred();
    ts.backpressure = backpressure;
  };
  const tsUnblockWrite = ts => { if (ts.backpressure) tsSetBackpressure(ts, false); };
  const tsErrorWritable = (ts, error) => {
    tcClearAlgorithms(ts.controller);
    wcErrorIfNeeded(ts.writable.controller, error);
    tsUnblockWrite(ts);
  };
  const tsError = (ts, error) => { rcError(ts.readable.controller, error); tsErrorWritable(ts, error); };
  const tcClearAlgorithms = c => { c.transform = undefined; c.flush = undefined; c.cancel = undefined; };
  const tcEnqueue = (c, chunk) => {
    const ts = c.stream, rc = ts.readable.controller;
    if (!canCloseOrEnqueue(rc)) throw new TypeError('Readable side is not in a state that permits enqueue');
    try { rcEnqueue(rc, chunk); } catch (error) { tsErrorWritable(ts, error); throw ts.readable.storedError; }
    if (!shouldCallPull(rc) !== ts.backpressure) tsSetBackpressure(ts, true);
  };
  const tcTerminate = c => {
    const ts = c.stream;
    rcClose(ts.readable.controller);
    tsErrorWritable(ts, new TypeError('TransformStream terminated'));
  };
  const tsTransform = (c, chunk) => react(c.transform(chunk), undefined, error => { tsError(c.stream, error); throw error; });
  // Settles the shared finish promise of close, abort and cancel, as the spec requires.
  const tsFinish = (ts, run, ok, fail) => {
    const c = ts.controller;
    if (c.finish) return c.finish.promise;
    // An error of the stream clears the algorithms, and a later abort still settles.
    // The algorithms return promises: no extra wrap, so the reaction runs in the same tick as in the spec.
    const finish = c.finish = new Deferred();
    let result;
    try { result = run(c); } catch (error) { result = P.reject(error); }
    tcClearAlgorithms(c);
    upon(result, () => ok(finish), error => { fail(error); finish.reject(error); });
    return finish.promise;
  };
  const initTransform = (ts, start, writableHWM, writableSize, readableHWM, readableSize) => {
    const ws = stamp(Object.create(WritableStream.prototype), new WS()), wc = writableController(ws, writableHWM, writableSize);
    wc.write = chunk => {
      if (!ts.backpressure) return tsTransform(ts.controller, chunk);
      return react(ts.backpressureChange.promise, () => {
        if (ws.state === 'erroring') throw ws.storedError;
        return tsTransform(ts.controller, chunk);
      });
    };
    wc.close = () => tsFinish(ts, c => c.flush(), finish => {
      if (ts.readable.state === 'errored') finish.reject(ts.readable.storedError);
      else { rcClose(ts.readable.controller); finish.resolve(); }
    }, error => rcError(ts.readable.controller, error));
    wc.abort = reason => tsFinish(ts, c => c.cancel(reason), finish => {
      if (ts.readable.state === 'errored') finish.reject(ts.readable.storedError);
      else { rcError(ts.readable.controller, reason); finish.resolve(); }
    }, error => rcError(ts.readable.controller, error));
    startWritable(wc, start);
    ts.writable = ws;
    ts.readable = createReadable(start, () => { tsSetBackpressure(ts, false); return ts.backpressureChange.promise; }, reason => tsFinish(ts, c => c.cancel(reason), finish => {
      if (ws.state === 'errored') finish.reject(ws.storedError);
      else { wcErrorIfNeeded(wc, reason); tsUnblockWrite(ts); finish.resolve(); }
    }, error => { wcErrorIfNeeded(wc, error); tsUnblockWrite(ts); }), readableHWM, readableSize);
    tsSetBackpressure(ts, true);
  };
  class TransformStream {
    constructor(transformer = undefined, writableStrategy = undefined, readableStrategy = undefined) {
      if (transformer !== undefined && !isObject(transformer)) throw new TypeError('The transformer must be an object');
      const [writableHWM, writableSize] = strategyOf(writableStrategy), [readableHWM, readableSize] = strategyOf(readableStrategy), t = transformer ?? EMPTY;
      const cancel = callback(t.cancel, 'cancel'), flush = callback(t.flush, 'flush'), readableType = t.readableType, start = callback(t.start, 'start'),
        transform = callback(t.transform, 'transform'), writableType = t.writableType;
      if (readableType !== undefined) throw new RangeError('Invalid readableType');
      if (writableType !== undefined) throw new RangeError('Invalid writableType');
      const rh = highWaterMark(readableHWM, 0), wh = highWaterMark(writableHWM, 1), started = new Deferred();
      const ts = stamp(this, new TS());
      initTransform(ts, started.promise, wh, writableSize, rh, readableSize);
      const c = stamp(Object.create(TransformStreamDefaultController.prototype), new TController()), args = [c.api];
      c.stream = ts; ts.controller = c;
      c.transform = transform ? chunk => promiseCall(transform, transformer, [chunk, c.api]) : chunk => {
        try { tcEnqueue(c, chunk); return RESOLVED; } catch (error) { return P.reject(error); }
      };
      c.flush = flush ? () => promiseCall(flush, transformer, args) : resolvedNoop;
      c.cancel = cancel ? reason => promiseCall(cancel, transformer, [reason]) : resolvedNoop;
      started.resolve(start ? apply(start, transformer, args) : undefined);
    }
    get readable() { return brand(this, TS).readable.api; }
    get writable() { return brand(this, TS).writable.api; }
  }
  class TransformStreamDefaultController {
    constructor() { throw new TypeError('Illegal constructor'); }
    get desiredSize() { return desiredSize(brand(this, TController).stream.readable.controller); }
    enqueue(chunk = undefined) { tcEnqueue(brand(this, TController), chunk); }
    error(reason = undefined) { tsError(brand(this, TController).stream, reason); }
    terminate() { tcTerminate(brand(this, TController)); }
  }

  const strategyInit = init => {
    const hwm = dict(init).highWaterMark;
    if (hwm === undefined) throw new TypeError('highWaterMark is required');
    return +hwm;
  };
  const byteLengthSize = { size(chunk) { return chunk.byteLength; } }.size, countSize = { size() { return 1; } }.size;
  class ByteLengthQueuingStrategy {
    #hwm;
    constructor(init) { this.#hwm = strategyInit(init); }
    get highWaterMark() { return this.#hwm; }
    get size() { this.#hwm; return byteLengthSize; }
  }
  class CountQueuingStrategy {
    #hwm;
    constructor(init) { this.#hwm = strategyInit(init); }
    get highWaterMark() { return this.#hwm; }
    get size() { this.#hwm; return countSize; }
  }
  // A TransformStream that a transfer made from its two transferred ends.
  globalThis.__omappTransformOf = (readable, writable) => {
    const ts = stamp(Object.create(TransformStream.prototype), new TS());
    ts.readable = slot(readable); ts.writable = slot(writable);
    return ts.api;
  };
  globalThis.__omappStreamDisturbed = stream => { const s = slot(stream); return s instanceof RS && s.disturbed; };
  // For `finished()` and `addAbortSignal()` of node:stream, also while the stream is locked.
  globalThis.__omappWebStreams = {
    // A promise that settles when the stream closes or errors.
    ended(stream) {
      const s = slot(stream);
      if (!s.ended) {
        s.ended = new Deferred();
        if (s.state === 'closed') s.ended.resolve(); else if (s.state === 'errored') s.ended.reject(s.storedError);
      }
      return s.ended.promise;
    },
    error(stream, error) { const s = slot(stream); (s instanceof RS ? rcError : wcErrorIfNeeded)(s.controller, error); },
  };
  // As in Chrome, members are enumerable and interfaces are not.
  for (const Type of [ReadableStream, ReadableStreamDefaultReader, ReadableStreamBYOBReader, ReadableStreamDefaultController,
    ReadableByteStreamController, ReadableStreamBYOBRequest, WritableStream, WritableStreamDefaultWriter, WritableStreamDefaultController,
    TransformStream, TransformStreamDefaultController, ByteLengthQueuingStrategy, CountQueuingStrategy]) {
    for (const key of Object.getOwnPropertyNames(Type.prototype)) if (key !== 'constructor') Object.defineProperty(Type.prototype, key, { enumerable: true });
    Object.defineProperty(Type.prototype, Symbol.toStringTag, { value: Type.name, configurable: true });
    Object.defineProperty(globalThis, Type.name, { value: Type, writable: true, configurable: true });
  }
  Object.defineProperty(ReadableStream, 'from', { enumerable: true });
})();
