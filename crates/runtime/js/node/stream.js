globalThis.__omappNodeStreams = (EventEmitter, Buffer, StringDecoder, tick, inspect, webStreams) => {
  // As in Node.js, String(error) shows the code: tests match it with a RegExp.
  const kinds = new Map(), error = (Type, code, message) => {
    let Kind = kinds.get(Type);
    if (!Kind) { kinds.set(Type, Kind = class extends Type { toString() { return `${this.name} [${this.code}]: ${this.message}`; } }); Object.defineProperty(Kind, 'name', { value: Type.name }); }
    return Object.assign(new Kind(message), { code });
  };
  const nop = () => {}, marks = [65536, 16];
  const kDestroy = Symbol('kDestroy'), kSyncCallback = Symbol('kSyncCallback'), kConstruct = Symbol('kConstruct'), kCallback = Symbol('kCallback'), kEmpty = Symbol('kEmpty'), kEof = Symbol('kEof');
  const kIsDestroyed = Symbol.for('nodejs.stream.destroyed'), kIsErrored = Symbol.for('nodejs.stream.errored'), kIsReadable = Symbol.for('nodejs.stream.readable'), kIsWritable = Symbol.for('nodejs.stream.writable'), kIsDisturbed = Symbol.for('nodejs.stream.disturbed'), custom = Symbol.for('nodejs.util.promisify.custom');
  class AbortError extends Error { constructor(message = 'The operation was aborted', options) { super(message, options); this.code = 'ABORT_ERR'; this.name = 'AbortError'; } }
  const received = value => {
    if (value == null) return ` Received ${value}`;
    if (typeof value === 'function') return ` Received function ${value.name}`;
    if (typeof value === 'object') return value.constructor?.name ? ` Received an instance of ${value.constructor.name}` : ` Received ${inspect(value, { depth: -1 })}`;
    let text = inspect(value, { colors: false });
    if (text.length > 28) text = `${text.slice(0, 25)}...`;
    return ` Received type ${typeof value} (${text})`;
  };
  const argType = (name, expected, value) => error(TypeError, 'ERR_INVALID_ARG_TYPE', `The "${name}" ${name.includes('.') ? 'property' : 'argument'} must be ${expected}.${received(value)}`);
  const argValue = (name, value, reason = 'is invalid') => { let text = inspect(value); if (text.length > 128) text = `${text.slice(0, 128)}...`; return error(TypeError, 'ERR_INVALID_ARG_VALUE', `The ${name.includes('.') ? 'property' : 'argument'} '${name}' ${reason}. Received ${text}`); };
  const outOfRange = (name, range, value) => error(RangeError, 'ERR_OUT_OF_RANGE', `The value of "${name}" is out of range. It must be ${range}. Received ${typeof value === 'number' && Math.abs(value) > 2 ** 32 ? String(value).replace(/(\d)(?=(\d{3})+$)/g, '$1_') : value}`);
  const unknownEncoding = encoding => error(TypeError, 'ERR_UNKNOWN_ENCODING', `Unknown encoding: ${typeof encoding === 'string' ? encoding : inspect(encoding)}`);
  const destroyedError = op => error(Error, 'ERR_STREAM_DESTROYED', `Cannot call ${op} after a stream was destroyed`);
  const prematureClose = () => error(Error, 'ERR_STREAM_PREMATURE_CLOSE', 'Premature close');
  const multipleCallback = () => error(Error, 'ERR_MULTIPLE_CALLBACK', 'Callback called multiple times');
  const notImplemented = name => error(Error, 'ERR_METHOD_NOT_IMPLEMENTED', `The ${name} method is not implemented`);
  const nullValues = () => error(TypeError, 'ERR_STREAM_NULL_VALUES', 'May not write null values to stream');
  const invalidReturn = (input, name, value) => error(TypeError, 'ERR_INVALID_RETURN_VALUE', `Expected ${input} to be returned from the "${name}" function but got ${value == null ? String(value) : typeof value === 'object' ? `an instance of ${value.constructor?.name ?? 'Object'}` : `type ${typeof value}`}.`);
  const validateFunction = (fn, name) => { if (typeof fn !== 'function') throw argType(name, 'of type function', fn); };
  const validateObject = (value, name) => { if (value === null || typeof value !== 'object' || Array.isArray(value)) throw argType(name, 'of type object', value); };
  const validateSignal = (signal, name) => { if (signal !== undefined && (signal === null || typeof signal !== 'object' || !('aborted' in signal))) throw argType(name, 'an instance of AbortSignal', signal); };
  const validateInteger = (value, name, min) => { if (typeof value !== 'number') throw argType(name, 'of type number', value); if (!Number.isInteger(value)) throw outOfRange(name, 'an integer', value); if (value < min || value > Number.MAX_SAFE_INTEGER) throw outOfRange(name, `>= ${min} && <= ${Number.MAX_SAFE_INTEGER}`, value); };
  const once = fn => { let called = false; return function(...args) { if (called) return; called = true; return fn.apply(this, args); }; };
  const aggregate = (inner, outer) => {
    if (!inner || !outer || inner === outer) return inner || outer;
    if (Array.isArray(outer.errors)) { outer.errors.push(inner); return outer; }
    return Object.assign(new AggregateError([outer, inner], outer.message), { code: outer.code });
  };
  const toBuffer = chunk => Buffer.from(chunk.buffer, chunk.byteOffset, chunk.byteLength);
  const highWaterMark = (options, key, duplex, objectMode) => {
    const value = options.highWaterMark ?? (duplex ? options[key] : null);
    if (value == null) return marks[+objectMode];
    if (!Number.isInteger(value) || value < 0) throw argValue(duplex ? `options.${key}` : 'options.highWaterMark', value);
    return value;
  };
  const prependListener = (emitter, name, fn) => {
    if (typeof emitter.prependListener === 'function') return emitter.prependListener(name, fn);
    const events = emitter._events?.[name];
    if (!events) emitter.on(name, fn); else if (Array.isArray(events)) events.unshift(fn); else emitter._events[name] = [fn, events];
  };

  // Utilities that work on any stream-like value.
  const isReadableNodeStream = (stream, strict = false) => !!(stream && typeof stream.pipe === 'function' && typeof stream.on === 'function' && (!strict || (typeof stream.pause === 'function' && typeof stream.resume === 'function')) && (!stream._writableState || stream._readableState?.readable !== false) && (!stream._writableState || stream._readableState));
  const isWritableNodeStream = stream => !!(stream && typeof stream.write === 'function' && typeof stream.on === 'function' && (!stream._readableState || stream._writableState?.writable !== false));
  const isDuplexNodeStream = stream => !!(stream && typeof stream.pipe === 'function' && stream._readableState && typeof stream.on === 'function' && typeof stream.write === 'function');
  const isNodeStream = stream => !!(stream && (stream._readableState || stream._writableState || (typeof stream.write === 'function' && typeof stream.on === 'function') || (typeof stream.pipe === 'function' && typeof stream.on === 'function')));
  const isReadableStream = value => !!(value && !isNodeStream(value) && typeof value.pipeThrough === 'function' && typeof value.getReader === 'function' && typeof value.cancel === 'function');
  const isWritableStream = value => !!(value && !isNodeStream(value) && typeof value.getWriter === 'function' && typeof value.abort === 'function');
  const isTransformStream = value => !!(value && !isNodeStream(value) && typeof value.readable === 'object' && typeof value.writable === 'object');
  const isWebStream = value => isReadableStream(value) || isWritableStream(value) || isTransformStream(value);
  const isIterable = (value, async) => value != null && (async === true ? typeof value[Symbol.asyncIterator] === 'function' : async === false ? typeof value[Symbol.iterator] === 'function' : typeof value[Symbol.asyncIterator] === 'function' || typeof value[Symbol.iterator] === 'function');
  const isDestroyed = stream => { if (!isNodeStream(stream)) return null; const state = stream._writableState || stream._readableState; return !!(stream.destroyed || stream[kIsDestroyed] || state?.destroyed); };
  const isWritableEnded = stream => { if (!isWritableNodeStream(stream)) return null; if (stream.writableEnded === true) return true; const state = stream._writableState; if (state?.errored) return false; if (typeof state?.ended !== 'boolean') return null; return state.ended; };
  const isWritableFinished = (stream, strict) => { if (!isWritableNodeStream(stream)) return null; if (stream.writableFinished === true) return true; const state = stream._writableState; if (state?.errored) return false; if (typeof state?.finished !== 'boolean') return null; return !!(state.finished || (strict === false && state.ended === true && state.length === 0)); };
  const isReadableFinished = (stream, strict) => { if (!isReadableNodeStream(stream)) return null; const state = stream._readableState; if (state?.errored) return false; if (typeof state?.endEmitted !== 'boolean') return null; return !!(state.endEmitted || (strict === false && state.ended === true && state.length === 0)); };
  const isReadable = stream => { if (stream && stream[kIsReadable] != null) return stream[kIsReadable]; if (typeof stream?.readable !== 'boolean') return null; if (isDestroyed(stream)) return false; return isReadableNodeStream(stream) && stream.readable && !isReadableFinished(stream); };
  const isWritable = stream => { if (stream && stream[kIsWritable] != null) return stream[kIsWritable]; if (typeof stream?.writable !== 'boolean') return null; if (isDestroyed(stream)) return false; return isWritableNodeStream(stream) && stream.writable && !isWritableEnded(stream); };
  const isFinished = (stream, options) => { if (!isNodeStream(stream)) return null; if (isDestroyed(stream)) return true; if (options?.readable !== false && isReadable(stream)) return false; if (options?.writable !== false && isWritable(stream)) return false; return true; };
  const writableErrored = stream => isNodeStream(stream) ? stream.writableErrored || (stream._writableState?.errored ?? null) : null;
  const readableErrored = stream => isNodeStream(stream) ? stream.readableErrored || (stream._readableState?.errored ?? null) : null;
  const isClosed = stream => { if (!isNodeStream(stream)) return null; if (typeof stream.closed === 'boolean') return stream.closed; const w = stream._writableState, r = stream._readableState; if (typeof w?.closed === 'boolean' || typeof r?.closed === 'boolean') return w?.closed || r?.closed; return null; };
  const isOutgoingMessage = stream => typeof stream._closed === 'boolean' && typeof stream._defaultKeepAlive === 'boolean' && typeof stream._removedConnection === 'boolean' && typeof stream._removedContLen === 'boolean';
  const isServerRequest = stream => typeof stream._consuming === 'boolean' && typeof stream._dumped === 'boolean' && stream.req?.upgradeOrConnect === undefined;
  const isRequest = stream => stream?.setHeader && typeof stream.abort === 'function';
  const willEmitClose = stream => { if (!isNodeStream(stream)) return null; const state = stream._writableState || stream._readableState; return (!state && typeof stream._sent100 === 'boolean' && isOutgoingMessage(stream)) || !!(state?.autoDestroy && state.emitClose && state.closed === false); };
  const isDisturbed = stream => !!(stream && (stream[kIsDisturbed] ?? (stream.readableDidRead || stream.readableAborted)));
  const isErrored = stream => !!(stream && (stream[kIsErrored] ?? stream.readableErrored ?? stream.writableErrored ?? stream._readableState?.errorEmitted ?? stream._writableState?.errorEmitted ?? stream._readableState?.errored ?? stream._writableState?.errored));

  // Destroy and construct, shared by all node streams.
  const checkError = (err, w, r) => { if (!err) return; if (w && !w.errored) w.errored = err; if (r && !r.errored) r.errored = err; };
  const emitCloseNT = stream => {
    const r = stream._readableState, w = stream._writableState;
    if (w) w.closeEmitted = true;
    if (r) r.closeEmitted = true;
    if (w?.emitClose || r?.emitClose) stream.emit('close');
  };
  const emitErrorNT = (stream, err) => {
    const r = stream._readableState, w = stream._writableState;
    if (w?.errorEmitted || r?.errorEmitted) return;
    if (w) w.errorEmitted = true;
    if (r) r.errorEmitted = true;
    stream.emit('error', err);
  };
  const runDestroy = (stream, err, cb) => {
    let called = false;
    const done = err => {
      if (called) return;
      called = true;
      const r = stream._readableState, w = stream._writableState;
      checkError(err, w, r);
      if (w) w.closed = true;
      if (r) r.closed = true;
      if (typeof cb === 'function') cb(err);
      if (err) tick(() => { emitErrorNT(stream, err); emitCloseNT(stream); }); else tick(emitCloseNT, stream);
    };
    try { stream._destroy(err || null, done); } catch (err) { done(err); }
  };
  function destroy(err, cb) {
    const r = this._readableState, w = this._writableState, state = w || r;
    if (w?.destroyed || r?.destroyed) { if (typeof cb === 'function') cb(); return this; }
    checkError(err, w, r);
    if (w) w.destroyed = true;
    if (r) r.destroyed = true;
    if (!state.constructed) this.once(kDestroy, function(failure) { runDestroy(this, aggregate(failure, err), cb); });
    else runDestroy(this, err, cb);
    return this;
  }
  function undestroy() {
    const r = this._readableState, w = this._writableState;
    if (r) Object.assign(r, { constructed: true, closed: false, closeEmitted: false, destroyed: false, errored: null, errorEmitted: false, reading: false, ended: r.readable === false, endEmitted: r.readable === false });
    if (w) Object.assign(w, { constructed: true, destroyed: false, closed: false, closeEmitted: false, errored: null, errorEmitted: false, finalCalled: false, prefinished: false, ended: w.writable === false, ending: w.writable === false, finished: w.writable === false });
  }
  const errorOrDestroy = (stream, err, sync) => {
    const r = stream._readableState, w = stream._writableState;
    if (w?.destroyed || r?.destroyed) return;
    if (r?.autoDestroy || w?.autoDestroy) stream.destroy(err);
    else if (err) {
      if (w && !w.errored) w.errored = err;
      if (r && !r.errored) r.errored = err;
      if (sync) tick(emitErrorNT, stream, err); else emitErrorNT(stream, err);
    }
  };
  const construct = (stream, cb) => {
    if (typeof stream._construct !== 'function') return;
    const r = stream._readableState, w = stream._writableState;
    if (r) r.constructed = false;
    if (w) w.constructed = false;
    stream.once(kConstruct, cb);
    if (stream.listenerCount(kConstruct) > 1) return;
    tick(() => {
      let called = false;
      const done = err => {
        if (called) { errorOrDestroy(stream, err ?? multipleCallback()); return; }
        called = true;
        const r = stream._readableState, w = stream._writableState;
        if (r) r.constructed = true;
        if (w) w.constructed = true;
        if ((w || r).destroyed) stream.emit(kDestroy, err);
        else if (err) errorOrDestroy(stream, err, true);
        else stream.emit(kConstruct);
      };
      try { stream._construct(err => tick(done, err)); } catch (err) { tick(done, err); }
    });
  };
  const destroyer = (stream, err) => {
    if (!stream || isDestroyed(stream)) return;
    if (!err && !isFinished(stream)) err = new AbortError();
    if (isServerRequest(stream)) { stream.socket = null; stream.destroy(err); }
    else if (isRequest(stream)) stream.abort();
    else if (isRequest(stream.req)) stream.req.abort();
    else if (typeof stream.destroy === 'function') stream.destroy(err);
    else if (typeof stream.close === 'function') stream.close();
    else if (err) tick(() => { stream.emit('error', err); tick(() => stream.emit('close')); });
    else tick(() => stream.emit('close'));
    if (!stream.destroyed) stream[kIsDestroyed] = true;
  };

  function Stream(options) { EventEmitter.call(this, options); }
  Object.setPrototypeOf(Stream.prototype, EventEmitter.prototype);
  Object.setPrototypeOf(Stream, EventEmitter);
  Stream.prototype.pipe = function(dest, options) {
    const source = this;
    let ended = false;
    const ondata = chunk => { if (dest.writable && dest.write(chunk) === false && source.pause) source.pause(); };
    const ondrain = () => { if (source.readable && source.resume) source.resume(); };
    const onend = () => { if (ended) return; ended = true; dest.end(); };
    const onclose = () => { if (ended) return; ended = true; if (typeof dest.destroy === 'function') dest.destroy(); };
    function onerror(err) { cleanup(); if (this.listenerCount?.('error') === 0) this.emit('error', err); }
    const cleanup = () => {
      source.removeListener('data', ondata); dest.removeListener('drain', ondrain); source.removeListener('end', onend); source.removeListener('close', onclose);
      source.removeListener('error', onerror); dest.removeListener('error', onerror); source.removeListener('end', cleanup); source.removeListener('close', cleanup); dest.removeListener('close', cleanup);
    };
    source.on('data', ondata);
    dest.on('drain', ondrain);
    if (!dest._isStdio && options?.end !== false) { source.on('end', onend); source.on('close', onclose); }
    prependListener(source, 'error', onerror);
    prependListener(dest, 'error', onerror);
    source.on('end', cleanup); source.on('close', cleanup); dest.on('close', cleanup);
    dest.emit('pipe', source);
    return dest;
  };
  Stream.prototype.eventNames = function() { return Reflect.ownKeys(this._events ?? {}).filter(key => typeof this._events[key] === 'function' || (Array.isArray(this._events[key]) && this._events[key].length > 0)); };

  // Readable
  function ReadableState(options, stream, duplex) {
    this.objectMode = !!(options?.objectMode || (duplex && options?.readableObjectMode));
    this.highWaterMark = options ? highWaterMark(options, 'readableHighWaterMark', duplex, this.objectMode) : marks[0];
    this.buffer = []; this.bufferIndex = 0; this.length = 0; this.pipes = []; this.flowing = null;
    this.ended = false; this.endEmitted = false; this.reading = false; this.constructed = true; this.sync = true;
    this.needReadable = false; this.emittedReadable = false; this.readableListening = false; this.resumeScheduled = false;
    this.errorEmitted = false; this.emitClose = options?.emitClose !== false; this.autoDestroy = options?.autoDestroy !== false;
    this.destroyed = false; this.errored = null; this.closed = false; this.closeEmitted = false;
    const encoding = options?.defaultEncoding;
    if (encoding != null && encoding !== 'utf8' && encoding !== 'utf-8' && !Buffer.isEncoding(encoding)) throw unknownEncoding(encoding);
    this.defaultEncoding = encoding == null || encoding === 'utf-8' ? 'utf8' : encoding;
    this.awaitDrainWriters = null; this.multiAwaitDrain = false; this.readingMore = false; this.dataEmitted = false;
    this.decoder = null; this.encoding = null; this.paused = false; this.hasPaused = false; this.dataListening = false; this.endScheduled = false; this.eofPending = false;
    if (options?.encoding) { this.decoder = new StringDecoder(options.encoding); this.encoding = options.encoding; }
  }
  Object.defineProperty(ReadableState.prototype, 'pipesCount', { get() { return this.pipes.length; } });
  const onReadableConstructed = stream => { const state = stream._readableState; if (state.needReadable) maybeReadMore(stream, state); };
  function Readable(options) {
    if (!(this instanceof Readable)) return new Readable(options);
    this._events ??= { __proto__: null, close: undefined, error: undefined, data: undefined, end: undefined, readable: undefined };
    this._readableState = new ReadableState(options, this, false);
    if (options) {
      if (typeof options.read === 'function') this._read = options.read;
      if (typeof options.destroy === 'function') this._destroy = options.destroy;
      if (typeof options.construct === 'function') this._construct = options.construct;
      if (options.signal) addAbortSignal(options.signal, this);
    }
    Stream.call(this, options);
    if (this._construct != null) construct(this, () => onReadableConstructed(this));
  }
  Object.setPrototypeOf(Readable.prototype, Stream.prototype);
  Object.setPrototypeOf(Readable, Stream);
  Readable.ReadableState = ReadableState;
  const canPushMore = state => !state.ended && (state.length < state.highWaterMark || state.length === 0);
  const readableAddChunk = (stream, chunk, encoding, front) => {
    const state = stream._readableState;
    if (chunk === null) { state.reading = false; onEofChunk(stream, state); return false; }
    if (!state.objectMode) {
      if (typeof chunk === 'string') {
        encoding ||= state.defaultEncoding;
        if (state.encoding !== encoding) {
          if (front && state.encoding) chunk = Buffer.from(chunk, encoding).toString(state.encoding);
          else { chunk = Buffer.from(chunk, encoding); encoding = ''; }
        }
      } else if (chunk instanceof Buffer) encoding = '';
      else if (ArrayBuffer.isView(chunk)) { chunk = toBuffer(chunk); encoding = ''; }
      else if (chunk !== undefined) { errorOrDestroy(stream, argType('chunk', 'of type string or an instance of Buffer, TypedArray, or DataView', chunk)); return false; }
      if (!chunk || chunk.length <= 0) { if (!front) { state.reading = false; maybeReadMore(stream, state); } return canPushMore(state); }
    }
    if (front) {
      if (state.endEmitted) errorOrDestroy(stream, error(Error, 'ERR_STREAM_UNSHIFT_AFTER_END_EVENT', 'stream.unshift() after end event'));
      else if (state.destroyed || state.errored) return false;
      else addChunk(stream, state, chunk, true);
      return canPushMore(state);
    }
    if (state.ended) { errorOrDestroy(stream, error(Error, 'ERR_STREAM_PUSH_AFTER_EOF', 'stream.push() after EOF')); return false; }
    if (state.destroyed || state.errored) return false;
    state.reading = false;
    if (state.decoder && !encoding) {
      chunk = state.decoder.write(chunk);
      if (!state.objectMode && chunk.length === 0) { maybeReadMore(stream, state); return canPushMore(state); }
    }
    addChunk(stream, state, chunk, false);
    return canPushMore(state);
  };
  const addChunk = (stream, state, chunk, front) => {
    if (state.flowing && !state.sync && state.dataListening && state.length === 0) {
      if (state.multiAwaitDrain) state.awaitDrainWriters.clear(); else state.awaitDrainWriters = null;
      state.dataEmitted = true;
      stream.emit('data', chunk);
    } else {
      state.length += state.objectMode ? 1 : chunk.length;
      if (!front) state.buffer.push(chunk);
      else if (state.bufferIndex > 0) state.buffer[--state.bufferIndex] = chunk;
      else state.buffer.unshift(chunk);
      if (state.needReadable) emitReadable(stream);
    }
    maybeReadMore(stream, state);
  };
  const howMuchToRead = (n, state) => {
    if (n <= 0 || (state.length === 0 && state.ended)) return 0;
    if (state.objectMode) return 1;
    if (Number.isNaN(n)) return (!state.decoder || state.flowing) && state.length ? state.buffer[state.bufferIndex].length : state.length;
    if (n <= state.length) return n;
    return state.ended ? state.length : 0;
  };
  const fromList = (n, state) => {
    if (state.length === 0) return null;
    const buffer = state.buffer, length = buffer.length;
    let index = state.bufferIndex, result;
    if (state.objectMode) { result = buffer[index]; buffer[index++] = null; }
    else if (!n || n >= state.length) {
      if (state.decoder) { result = ''; while (index < length) { result += buffer[index]; buffer[index++] = null; } }
      else if (length - index === 1) { result = buffer[index]; buffer[index++] = null; }
      else { result = Buffer.concat(buffer.slice(index), state.length); while (index < length) buffer[index++] = null; }
    } else {
      const first = buffer[index];
      if (n < first.length) { result = first.slice(0, n); buffer[index] = first.slice(n); }
      else if (n === first.length) { result = first; buffer[index++] = null; }
      else {
        const parts = [];
        for (let left = n; index < length;) {
          const data = buffer[index];
          if (left > data.length) { parts.push(data); left -= data.length; buffer[index++] = null; continue; }
          if (left === data.length) { parts.push(data); buffer[index++] = null; } else { parts.push(data.slice(0, left)); buffer[index] = data.slice(left); }
          break;
        }
        result = state.decoder ? parts.join('') : Buffer.concat(parts, n);
      }
    }
    if (index === length) { buffer.length = 0; state.bufferIndex = 0; }
    else if (index > 1024) { buffer.splice(0, index); state.bufferIndex = 0; }
    else state.bufferIndex = index;
    return result;
  };
  const onEofChunk = (stream, state) => {
    if (state.ended) return;
    if (state.decoder) { const chunk = state.decoder.end(); if (chunk?.length) { state.buffer.push(chunk); state.length += state.objectMode ? 1 : chunk.length; } }
    state.ended = true;
    if (state.sync) {
      if (state.flowing || state.needReadable || stream.listenerCount('readable') > 0) emitReadable(stream);
      else state.eofPending = true;
    } else { state.needReadable = false; state.emittedReadable = true; emitReadableNT(stream); }
  };
  const emitReadable = stream => {
    const state = stream._readableState;
    state.needReadable = false;
    if (!state.emittedReadable) { state.emittedReadable = true; tick(emitReadableNT, stream); }
  };
  const emitReadableNT = stream => {
    const state = stream._readableState;
    if (!state.destroyed && !state.errored && (state.length || state.ended)) { stream.emit('readable'); state.emittedReadable = false; }
    if (!state.flowing && !state.ended && state.length <= state.highWaterMark) state.needReadable = true;
    flow(stream);
  };
  const maybeReadMore = (stream, state) => {
    if (state.readingMore || state.reading || !state.constructed) return;
    state.readingMore = true;
    tick(() => {
      while (!state.reading && !state.ended && (state.length < state.highWaterMark || (state.flowing && state.length === 0))) {
        const length = state.length;
        stream.read(0);
        if (length === state.length) break;
      }
      state.readingMore = false;
    });
  };
  const pipeOnDrain = (src, dest) => () => {
    const state = src._readableState;
    if (state.awaitDrainWriters === dest) state.awaitDrainWriters = null;
    else if (state.multiAwaitDrain) state.awaitDrainWriters.delete(dest);
    if ((!state.awaitDrainWriters || state.awaitDrainWriters.size === 0) && state.dataListening) src.resume();
  };
  const updateReadableListening = stream => {
    const state = stream._readableState;
    state.readableListening = stream.listenerCount('readable') > 0;
    if (state.resumeScheduled && state.hasPaused && !state.paused) state.flowing = true;
    else if (state.dataListening) stream.resume();
    else if (!state.readableListening) state.flowing = null;
  };
  const resumeNT = (stream, state) => {
    if (!state.reading) stream.read(0);
    state.resumeScheduled = false;
    stream.emit('resume');
    flow(stream);
    if (state.flowing && !state.reading) stream.read(0);
  };
  const flow = stream => { const state = stream._readableState; while (state.flowing && stream.read() !== null); };
  const endReadable = stream => {
    const state = stream._readableState;
    if (state.endEmitted || state.endScheduled) return;
    state.ended = true; state.endScheduled = true;
    tick(() => {
      state.endScheduled = false;
      if (state.errored || state.closeEmitted || state.endEmitted || state.length !== 0) return;
      state.endEmitted = true;
      stream.emit('end');
      if (stream.writable && stream.allowHalfOpen === false) tick(() => { if (stream.writable && !stream.writableEnded && !stream.destroyed) stream.end(); });
      else if (state.autoDestroy) { const w = stream._writableState; if (!w || (w.autoDestroy && (w.finished || w.writable === false))) stream.destroy(); }
    });
  };
  const createAsyncIterator = async function* (stream, options) {
    let callback = nop, failure;
    const next = function(resolve) { if (this === stream) { callback(); callback = nop; } else callback = resolve; };
    stream.on('readable', next);
    const cleanup = finished(stream, { writable: false }, err => { failure = err ? aggregate(failure, err) : null; callback(); callback = nop; });
    try {
      for (;;) {
        const chunk = stream.destroyed ? null : stream.read();
        if (chunk !== null) yield chunk;
        else if (failure) throw failure;
        else if (failure === null) return;
        else await new Promise(next);
      }
    } catch (err) {
      failure = aggregate(failure, err);
      throw failure;
    } finally {
      if ((failure || options?.destroyOnReturn !== false) && (failure === undefined || stream._readableState.autoDestroy)) destroyer(stream, null);
      else { stream.off('readable', next); cleanup(); }
    }
  };
  const streamIterator = (stream, options) => {
    if (typeof stream.read !== 'function') stream = Readable.wrap(stream, { objectMode: true });
    const iterator = createAsyncIterator(stream, options);
    iterator.stream = stream;
    return iterator;
  };
  Object.assign(Readable.prototype, {
    destroy, _undestroy: undestroy,
    _destroy(err, cb) { cb(err); },
    [EventEmitter.captureRejectionSymbol](err) { this.destroy(err); },
    async [Symbol.asyncDispose]() {
      let failure;
      if (!this.destroyed) { failure = this.readableEnded ? null : new AbortError(); this.destroy(failure); }
      await new Promise((resolve, reject) => finished(this, err => (err && err !== failure ? reject(err) : resolve(null))));
    },
    push(chunk, encoding) { return readableAddChunk(this, chunk, encoding, false); },
    unshift(chunk, encoding) { return readableAddChunk(this, chunk, encoding, true); },
    isPaused() { const state = this._readableState; return state.paused || state.flowing === false; },
    setEncoding(encoding) {
      const state = this._readableState, decoder = new StringDecoder(encoding);
      state.decoder = decoder;
      state.encoding = decoder.encoding;
      let content = '';
      for (let i = state.bufferIndex; i < state.buffer.length; i++) content += decoder.write(state.buffer[i]);
      if (state.ended) content += decoder.end();
      state.buffer.length = 0; state.bufferIndex = 0;
      if (content !== '') state.buffer.push(content);
      state.length = content.length;
      return this;
    },
    read(n) {
      if (n === undefined) n = NaN; else if (!Number.isInteger(n)) n = Number.parseInt(n, 10);
      const state = this._readableState, original = n;
      if (n > state.highWaterMark) {
        if (n > 0x40000000) throw outOfRange('size', '<= 1GiB', n);
        n--; n |= n >>> 1; n |= n >>> 2; n |= n >>> 4; n |= n >>> 8; n |= n >>> 16; n++;
        state.highWaterMark = n; n = original;
      }
      if (n !== 0) { state.emittedReadable = false; state.eofPending = false; }
      if (n === 0 && state.needReadable && ((state.highWaterMark !== 0 ? state.length >= state.highWaterMark : state.length > 0) || state.ended)) {
        if (state.length === 0 && state.ended) endReadable(this); else emitReadable(this);
        return null;
      }
      n = howMuchToRead(n, state);
      if (n === 0 && state.ended) { if (state.length === 0) endReadable(this); return null; }
      let doRead = state.needReadable || state.length === 0 || state.length - n < state.highWaterMark;
      if (state.reading || state.ended || state.destroyed || state.errored || !state.constructed) doRead = false;
      else if (doRead) {
        state.reading = true; state.sync = true;
        if (state.length === 0) state.needReadable = true;
        try { this._read(state.highWaterMark); } catch (err) { errorOrDestroy(this, err); }
        state.sync = false;
        if (!state.reading) n = howMuchToRead(original, state);
      }
      const result = n > 0 ? fromList(n, state) : null;
      if (result === null) { state.needReadable = state.needReadable || state.length <= state.highWaterMark; n = 0; }
      else { state.length -= n; if (state.multiAwaitDrain) state.awaitDrainWriters.clear(); else state.awaitDrainWriters = null; }
      if (state.length === 0) {
        if (!state.ended) state.needReadable = true;
        if (original !== n && state.ended) endReadable(this);
      }
      if (result !== null && !state.errorEmitted && !state.closeEmitted) { state.dataEmitted = true; this.emit('data', result); }
      return result;
    },
    _read() { throw notImplemented('_read()'); },
    pipe(dest, options) {
      const src = this, state = this._readableState;
      if (state.pipes.length === 1 && !state.multiAwaitDrain) { state.multiAwaitDrain = true; state.awaitDrainWriters = new Set(state.awaitDrainWriters ? [state.awaitDrainWriters] : []); }
      state.pipes.push(dest);
      const doEnd = options?.end !== false && dest !== globalThis.process?.stdout && dest !== globalThis.process?.stderr;
      let ondrain, cleanedUp = false;
      const onend = () => dest.end();
      const unpipe = () => src.unpipe(dest);
      const endFn = doEnd ? onend : unpipe;
      const onunpipe = (readable, info) => { if (readable === src && info && info.hasUnpiped === false) { info.hasUnpiped = true; cleanup(); } };
      const cleanup = () => {
        dest.removeListener('close', onclose); dest.removeListener('finish', onfinish);
        if (ondrain) dest.removeListener('drain', ondrain);
        dest.removeListener('error', onerror); dest.removeListener('unpipe', onunpipe);
        src.removeListener('end', onend); src.removeListener('end', unpipe); src.removeListener('data', ondata);
        cleanedUp = true;
        if (ondrain && state.awaitDrainWriters) ondrain();
      };
      const pause = () => {
        if (!cleanedUp) {
          if (state.pipes.length === 1 && state.pipes[0] === dest) { state.awaitDrainWriters = dest; state.multiAwaitDrain = false; }
          else if (state.pipes.length > 1 && state.pipes.includes(dest)) state.awaitDrainWriters.add(dest);
          src.pause();
        }
        if (!ondrain) { ondrain = pipeOnDrain(src, dest); dest.on('drain', ondrain); }
      };
      const ondata = chunk => { try { if (dest.write(chunk) === false) pause(); } catch (err) { dest.destroy(err); } };
      const onerror = err => {
        unpipe();
        dest.removeListener('error', onerror);
        if (dest.listenerCount('error') === 0) { const s = dest._writableState || dest._readableState; if (s && !s.errorEmitted) errorOrDestroy(dest, err); else dest.emit('error', err); }
      };
      const onclose = () => { dest.removeListener('finish', onfinish); unpipe(); };
      const onfinish = () => { dest.removeListener('close', onclose); unpipe(); };
      if (state.endEmitted) tick(endFn); else src.once('end', endFn);
      dest.on('unpipe', onunpipe);
      src.on('data', ondata);
      prependListener(dest, 'error', onerror);
      dest.once('close', onclose);
      dest.once('finish', onfinish);
      dest.emit('pipe', src);
      if (dest.writableNeedDrain === true) pause();
      else if (!state.flowing) src.resume();
      return dest;
    },
    unpipe(dest) {
      const state = this._readableState;
      if (state.pipes.length === 0) return this;
      if (!dest) {
        const dests = state.pipes;
        state.pipes = [];
        this.pause();
        for (const dest of dests) dest.emit('unpipe', this, { hasUnpiped: false });
        return this;
      }
      const index = state.pipes.indexOf(dest);
      if (index === -1) return this;
      state.pipes.splice(index, 1);
      if (state.pipes.length === 0) this.pause();
      dest.emit('unpipe', this, { hasUnpiped: false });
      return this;
    },
    on(name, fn) {
      const result = Stream.prototype.on.call(this, name, fn), state = this._readableState;
      if (name === 'data') {
        state.dataListening = true;
        if (this.listenerCount('readable') > 0) state.readableListening = true;
        if (state.flowing !== false) this.resume();
      } else if (name === 'readable' && !state.endEmitted && !state.readableListening) {
        state.readableListening = state.needReadable = true;
        state.flowing = false; state.emittedReadable = false;
        if (state.length) emitReadable(this);
        else {
          if (state.eofPending) { state.eofPending = false; emitReadable(this); }
          if (!state.reading) tick(() => this.read(0));
        }
      }
      return result;
    },
    removeListener(name, fn) {
      const result = Stream.prototype.removeListener.call(this, name, fn);
      if (name === 'readable') tick(updateReadableListening, this);
      else if (name === 'data' && this.listenerCount('data') === 0) this._readableState.dataListening = false;
      return result;
    },
    removeAllListeners(name) {
      const result = Stream.prototype.removeAllListeners.apply(this, arguments);
      if (name === 'readable' || name === undefined) tick(updateReadableListening, this);
      return result;
    },
    resume() {
      const state = this._readableState;
      if (state.destroyed) return this;
      if (!state.flowing) {
        state.flowing = !state.readableListening;
        if (!state.resumeScheduled) { state.resumeScheduled = true; tick(resumeNT, this, state); }
      }
      state.hasPaused = true; state.paused = false;
      return this;
    },
    pause() {
      const state = this._readableState;
      if (state.destroyed) return this;
      if (state.flowing !== false) { state.flowing = false; this.emit('pause'); }
      state.hasPaused = true; state.paused = true;
      return this;
    },
    wrap(stream) {
      let paused = false;
      stream.on('data', chunk => { if (!this.push(chunk) && stream.pause) { paused = true; stream.pause(); } });
      stream.on('end', () => this.push(null));
      stream.on('error', err => errorOrDestroy(this, err));
      stream.on('close', () => this.destroy());
      stream.on('destroy', () => this.destroy());
      this._read = () => { if (paused && stream.resume) { paused = false; stream.resume(); } };
      for (const key of Object.keys(stream)) if (this[key] === undefined && typeof stream[key] === 'function') this[key] = stream[key].bind(stream);
      return this;
    },
    [Symbol.asyncIterator]() { return streamIterator(this); },
    iterator(options) { if (options !== undefined) validateObject(options, 'options'); return streamIterator(this, options); },
    compose(stream, options) {
      if (options != null) validateObject(options, 'options');
      validateSignal(options?.signal ?? undefined, 'options.signal');
      const composed = compose(this, stream);
      if (options?.signal) addAbortSignal(options.signal, composed);
      return composed;
    },
  });
  Readable.prototype.addListener = Readable.prototype.on;
  Readable.prototype.off = Readable.prototype.removeListener;
  Object.defineProperties(Readable.prototype, {
    readable: { get() { const r = this._readableState; return !!r && r.readable !== false && !r.destroyed && !r.errorEmitted && !r.endEmitted; }, set(value) { if (this._readableState) this._readableState.readable = !!value; } },
    readableDidRead: { get() { return this._readableState.dataEmitted; } },
    readableAborted: { get() { const r = this._readableState; return !!(r.readable !== false && (r.destroyed || r.errored) && !r.endEmitted); } },
    readableHighWaterMark: { get() { return this._readableState.highWaterMark; } },
    readableBuffer: { get() { const r = this._readableState; return r && (r.bufferIndex ? r.buffer.slice(r.bufferIndex) : r.buffer); } },
    readableFlowing: { get() { return this._readableState.flowing; }, set(value) { if (this._readableState) this._readableState.flowing = value; } },
    readableLength: { get() { return this._readableState.length; } },
    readableObjectMode: { get() { return this._readableState ? this._readableState.objectMode : false; } },
    readableEncoding: { get() { return this._readableState ? this._readableState.encoding : null; } },
    errored: { get() { return this._readableState ? this._readableState.errored : null; } },
    closed: { get() { return this._readableState ? this._readableState.closed : false; } },
    destroyed: { get() { return this._readableState ? this._readableState.destroyed : false; }, set(value) { if (this._readableState) this._readableState.destroyed = value; } },
    readableEnded: { get() { return this._readableState ? this._readableState.endEmitted : false; } },
  });
  Readable._fromList = fromList;
  Readable.from = (iterable, options) => from(Readable, iterable, options);
  Readable.wrap = (src, options) => new Readable({ objectMode: src.readableObjectMode ?? src.objectMode ?? true, ...options, destroy(err, callback) { destroyer(src, err); callback(err); } }).wrap(src);
  const from = (Type, iterable, options) => {
    if (typeof iterable === 'string' || iterable instanceof Buffer) return new Type({ objectMode: true, ...options, read() { this.push(iterable); this.push(null); } });
    let iterator, async;
    if (iterable?.[Symbol.asyncIterator]) { async = true; iterator = iterable[Symbol.asyncIterator](); }
    else if (iterable?.[Symbol.iterator]) { async = false; iterator = iterable[Symbol.iterator](); }
    else throw argType('iterable', 'an instance of Iterable', iterable);
    const readable = new Type({ objectMode: true, highWaterMark: 1, ...options }), original = readable._destroy;
    let reading = false, asyncValues = false;
    const close = async err => {
      if (err != null && typeof iterator.throw === 'function') { const { value, done } = await iterator.throw(err); await value; if (done) return; }
      if (typeof iterator.return === 'function') { const { value } = await iterator.return(); await value; }
    };
    // Pushes values until push() asks to stop. A sync iterator with sync values stays in the same call, as in Node.js.
    const next = async pending => {
      for (;;) {
        try {
          let value;
          if (pending) { value = await pending; pending = null; }
          else {
            const step = async ? await iterator.next() : iterator.next();
            if (step.done) { readable.push(null); return; }
            value = !async && step.value && typeof step.value.then === 'function' ? await step.value : step.value;
          }
          if (value === null) { reading = false; throw nullValues(); }
          if (readable.push(value)) continue;
          reading = false;
        } catch (err) { readable.destroy(err); }
        break;
      }
    };
    const nextSync = () => {
      for (;;) {
        try {
          const { value, done } = iterator.next();
          if (done) { readable.push(null); return; }
          if (value && typeof value.then === 'function') { asyncValues = true; next(value); return; }
          if (value === null) { reading = false; throw nullValues(); }
          if (readable.push(value)) continue;
          reading = false;
        } catch (err) { readable.destroy(err); }
        break;
      }
    };
    readable._read = function() { if (!reading) { reading = true; if (async || asyncValues) next(); else nextSync(); } };
    readable._destroy = function(err, cb) {
      original.call(this, err, failure => {
        const combined = failure || err;
        close(combined).then(() => tick(cb, combined), closeError => tick(cb, aggregate(combined, closeError)));
      });
    };
    return readable;
  };

  // Writable
  function WritableState(options, stream, duplex) {
    this.objectMode = !!(options?.objectMode || (duplex && options?.writableObjectMode));
    this.highWaterMark = options ? highWaterMark(options, 'writableHighWaterMark', duplex, this.objectMode) : marks[0];
    this.finalCalled = false; this.needDrain = false; this.ending = false; this.ended = false; this.finished = false; this.destroyed = false;
    this.decodeStrings = options?.decodeStrings !== false;
    const encoding = options?.defaultEncoding;
    if (encoding != null && encoding !== 'utf8' && encoding !== 'utf-8' && !Buffer.isEncoding(encoding)) throw unknownEncoding(encoding);
    this.defaultEncoding = encoding == null || encoding === 'utf-8' ? 'utf8' : encoding;
    this.length = 0; this.writing = false; this.corked = 0; this.sync = true; this.bufferProcessing = false;
    this.onwrite = err => onwrite(stream, err);
    this.writecb = null; this.writelen = 0; this.expectWriteCb = false; this.afterWriteTickInfo = null; this.afterWritePending = false;
    this.buffered = []; this.bufferedIndex = 0; this.allBuffers = true; this.allNoop = true;
    this.pendingcb = 0; this.constructed = true; this.prefinished = false; this.errorEmitted = false;
    this.emitClose = options?.emitClose !== false; this.autoDestroy = options?.autoDestroy !== false;
    this.errored = null; this.closed = false; this.closeEmitted = false; this.onFinished = [];
  }
  WritableState.prototype.getBuffer = function() { return this.buffered.slice(this.bufferedIndex); };
  Object.defineProperty(WritableState.prototype, 'bufferedRequestCount', { get() { return this.buffered.length - this.bufferedIndex; } });
  const onWritableConstructed = stream => { const state = stream._writableState; if (!state.writing) clearBuffer(stream, state); if (state.ending) finishMaybe(stream, state); };
  function Writable(options) {
    if (!(this instanceof Writable)) return new Writable(options);
    this._events ??= { __proto__: null, close: undefined, error: undefined, prefinish: undefined, finish: undefined, drain: undefined };
    this._writableState = new WritableState(options, this, false);
    if (options) {
      if (typeof options.write === 'function') this._write = options.write;
      if (typeof options.writev === 'function') this._writev = options.writev;
      if (typeof options.destroy === 'function') this._destroy = options.destroy;
      if (typeof options.final === 'function') this._final = options.final;
      if (typeof options.construct === 'function') this._construct = options.construct;
      if (options.signal) addAbortSignal(options.signal, this);
    }
    Stream.call(this, options);
    if (this._construct != null) construct(this, () => onWritableConstructed(this));
  }
  Object.setPrototypeOf(Writable.prototype, Stream.prototype);
  Object.setPrototypeOf(Writable, Stream);
  Writable.WritableState = WritableState;
  Object.defineProperty(Writable, Symbol.hasInstance, { value: function(object) { return Function.prototype[Symbol.hasInstance].call(this, object) || (this === Writable && object?._writableState instanceof WritableState); } });
  const resetBuffer = state => { state.buffered = []; state.bufferedIndex = 0; state.allBuffers = true; state.allNoop = true; };
  const writeChunk = (stream, chunk, encoding, cb) => {
    const state = stream._writableState;
    if (typeof cb !== 'function') cb = nop;
    if (chunk === null) throw nullValues();
    if (!state.objectMode) {
      if (!encoding) encoding = state.defaultEncoding;
      else if (encoding !== 'buffer' && !Buffer.isEncoding(encoding)) throw unknownEncoding(encoding);
      if (typeof chunk === 'string') { if (encoding === 'buffer') throw unknownEncoding(encoding); if (state.decodeStrings) { chunk = Buffer.from(chunk, encoding); encoding = 'buffer'; } }
      else if (chunk instanceof Buffer) encoding = 'buffer';
      else if (ArrayBuffer.isView(chunk)) { chunk = toBuffer(chunk); encoding = 'buffer'; }
      else throw argType('chunk', 'of type string or an instance of Buffer, TypedArray, or DataView', chunk);
    }
    const err = state.ending ? error(Error, 'ERR_STREAM_WRITE_AFTER_END', 'write after end') : state.destroyed ? destroyedError('write') : null;
    if (err) { tick(cb, err); errorOrDestroy(stream, err, true); return err; }
    state.pendingcb++;
    const length = state.objectMode ? 1 : chunk.length;
    state.length += length;
    if (state.writing || state.errored || state.corked || !state.constructed) {
      state.buffered.push({ chunk, encoding, callback: cb });
      if (encoding !== 'buffer') state.allBuffers = false;
      if (cb !== nop) state.allNoop = false;
    } else {
      state.writelen = length; state.writecb = cb === nop ? null : cb; state.writing = state.sync = state.expectWriteCb = true;
      stream._write(chunk, encoding, state.onwrite);
      state.sync = false;
    }
    const ok = state.length < state.highWaterMark || state.length === 0;
    if (!ok) state.needDrain = true;
    return ok && !state.destroyed && !state.errored;
  };
  const doWrite = (stream, state, writev, length, chunk, encoding, cb) => {
    state.writelen = length; state.writecb = cb === nop ? null : cb; state.writing = state.sync = state.expectWriteCb = true;
    if (state.destroyed) state.onwrite(destroyedError('write'));
    else if (writev) stream._writev(chunk, state.onwrite);
    else stream._write(chunk, encoding, state.onwrite);
    state.sync = false;
  };
  const onwriteError = (stream, state, err, cb) => { --state.pendingcb; cb(err); errorBuffer(state); errorOrDestroy(stream, err); };
  const onwrite = (stream, err) => {
    const state = stream._writableState;
    if (!state.expectWriteCb) { errorOrDestroy(stream, multipleCallback()); return; }
    const sync = state.sync, cb = state.writecb ?? nop;
    state.writecb = null; state.writing = false; state.expectWriteCb = false;
    state.length -= state.writelen; state.writelen = 0;
    if (err) {
      if (!state.errored) state.errored = err;
      if (stream._readableState && !stream._readableState.errored) stream._readableState.errored = err;
      if (sync) tick(onwriteError, stream, state, err, cb); else onwriteError(stream, state, err, cb);
      return;
    }
    if (state.buffered.length > state.bufferedIndex) clearBuffer(stream, state);
    if (!sync) afterWrite(stream, state, 1, cb);
    else if (cb !== nop) {
      if (state.afterWriteTickInfo?.cb === cb) state.afterWriteTickInfo.count++;
      else { state.afterWriteTickInfo = { count: 1, cb, stream, state }; tick(afterWriteTick, state.afterWriteTickInfo); state.afterWritePending = true; }
    } else if (!state.afterWritePending && ((state.needDrain && state.length === 0) || state.objectMode)) { tick(afterWrite, stream, state, 1, cb); state.afterWritePending = true; }
    else { state.pendingcb--; if (state.ending) finishMaybe(stream, state, true); }
  };
  const afterWriteTick = ({ stream, state, count, cb }) => { state.afterWriteTickInfo = null; afterWrite(stream, state, count, cb); };
  const afterWrite = (stream, state, count, cb) => {
    state.afterWritePending = false;
    if (state.needDrain && !state.ending && !state.destroyed && state.length === 0) { state.needDrain = false; stream.emit('drain'); }
    while (count-- > 0) { state.pendingcb--; cb(null); }
    if (state.destroyed) errorBuffer(state);
    if (state.ending) finishMaybe(stream, state, true);
  };
  const errorBuffer = state => {
    if (state.writing) return;
    for (let n = state.bufferedIndex; n < state.buffered.length; ++n) {
      const { chunk, callback } = state.buffered[n];
      state.length -= state.objectMode ? 1 : chunk.length;
      callback(state.errored ?? destroyedError('write'));
    }
    callFinished(state, state.errored ?? destroyedError('end'));
    resetBuffer(state);
  };
  const clearBuffer = (stream, state) => {
    if (state.destroyed || state.bufferProcessing || state.corked || !state.constructed) return;
    const { buffered, bufferedIndex } = state, count = buffered.length - bufferedIndex;
    if (!count) return;
    let i = bufferedIndex;
    state.bufferProcessing = true;
    if (count > 1 && stream._writev) {
      state.pendingcb -= count - 1;
      const callback = state.allNoop ? nop : err => { for (let n = i; n < buffered.length; ++n) buffered[n].callback(err); };
      const chunks = state.allNoop && i === 0 ? buffered : buffered.slice(i);
      chunks.allBuffers = state.allBuffers;
      doWrite(stream, state, true, state.length, chunks, '', callback);
      resetBuffer(state);
    } else {
      do {
        const { chunk, encoding, callback } = buffered[i];
        buffered[i++] = null;
        doWrite(stream, state, false, state.objectMode ? 1 : chunk.length, chunk, encoding, callback);
      } while (i < buffered.length && !state.writing);
      if (i === buffered.length) resetBuffer(state);
      else if (i > 256 && i * 2 >= buffered.length) { buffered.splice(0, i); state.bufferedIndex = 0; }
      else state.bufferedIndex = i;
    }
    state.bufferProcessing = false;
  };
  const needFinish = state => state.ending && !state.destroyed && state.constructed && state.length === 0 && !state.errored && state.buffered.length === state.bufferedIndex && !state.finished && !state.writing && !state.errorEmitted && !state.closeEmitted;
  const callFinished = (state, err) => { const list = state.onFinished; if (!list.length) return; state.onFinished = []; for (const cb of list) cb(err); };
  const prefinish = (stream, state) => {
    if (state.prefinished || state.finalCalled) return;
    if (typeof stream._final === 'function' && !state.destroyed) {
      state.finalCalled = true; state.sync = true; state.pendingcb++;
      const done = err => {
        if (state.prefinished) { errorOrDestroy(stream, err ?? multipleCallback()); return; }
        state.pendingcb--;
        if (err) { callFinished(state, err); errorOrDestroy(stream, err, state.sync); }
        else if (needFinish(state)) { state.prefinished = true; stream.emit('prefinish'); state.pendingcb++; tick(finish, stream, state); }
      };
      try { stream._final(done); } catch (err) { done(err); }
      state.sync = false;
    } else { state.finalCalled = true; state.prefinished = true; stream.emit('prefinish'); }
  };
  const finishMaybe = (stream, state, sync) => {
    if (!needFinish(state)) return;
    prefinish(stream, state);
    if (state.pendingcb !== 0) return;
    if (sync) { state.pendingcb++; tick(() => { if (needFinish(state)) finish(stream, state); else state.pendingcb--; }); }
    else if (needFinish(state)) { state.pendingcb++; finish(stream, state); }
  };
  const finish = (stream, state) => {
    state.pendingcb--;
    state.finished = true;
    callFinished(state, null);
    stream.emit('finish');
    if (state.autoDestroy) { const r = stream._readableState; if (!r || (r.autoDestroy && (r.endEmitted || r.readable === false))) stream.destroy(); }
  };
  Object.assign(Writable.prototype, {
    pipe() { errorOrDestroy(this, error(Error, 'ERR_STREAM_CANNOT_PIPE', 'Cannot pipe, not readable')); },
    write(chunk, encoding, cb) { if (typeof encoding === 'function') { cb = encoding; encoding = null; } return writeChunk(this, chunk, encoding, cb) === true; },
    cork() { this._writableState.corked++; },
    uncork() { const state = this._writableState; if (state.corked) { state.corked--; if (!state.writing) clearBuffer(this, state); } },
    setDefaultEncoding(encoding) {
      if (typeof encoding === 'string') encoding = encoding.toLowerCase();
      if (!Buffer.isEncoding(encoding)) throw unknownEncoding(encoding);
      this._writableState.defaultEncoding = encoding;
      return this;
    },
    _write(chunk, encoding, cb) { if (this._writev) this._writev([{ chunk, encoding }], cb); else throw notImplemented('_write()'); },
    _writev: null,
    end(chunk, encoding, cb) {
      const state = this._writableState;
      if (typeof chunk === 'function') { cb = chunk; chunk = null; encoding = null; } else if (typeof encoding === 'function') { cb = encoding; encoding = null; }
      let err;
      if (chunk != null) { const result = writeChunk(this, chunk, encoding); if (result instanceof Error) err = result; }
      if (state.corked) { state.corked = 1; this.uncork(); }
      if (!err) {
        if (!state.ending && !state.errored) { state.ending = true; finishMaybe(this, state, true); state.ended = true; }
        else if (state.finished) err = error(Error, 'ERR_STREAM_ALREADY_FINISHED', 'Cannot call end after a stream was finished');
        else if (state.destroyed) err = destroyedError('end');
      }
      if (typeof cb === 'function') {
        if (err) tick(cb, err);
        else if (state.errored) tick(cb, state.errored);
        else if (state.finished) tick(cb, null);
        else state.onFinished.push(cb);
      }
      return this;
    },
    destroy(err, cb) {
      const state = this._writableState;
      if (!state.destroyed && (state.buffered.length > state.bufferedIndex || state.onFinished.length)) tick(errorBuffer, state);
      destroy.call(this, err, cb);
      return this;
    },
    _undestroy: undestroy,
    _destroy(err, cb) { cb(err); },
    [EventEmitter.captureRejectionSymbol](err) { this.destroy(err); },
    async [Symbol.asyncDispose]() {
      if (!this.destroyed) this.destroy(this.writableFinished ? null : new AbortError());
      await new Promise((resolve, reject) => finished(this, err => (err && err.name !== 'AbortError' ? reject(err) : resolve(null))));
    },
  });
  const writableProperties = {
    closed: { get() { return this._writableState ? this._writableState.closed : false; } },
    destroyed: { get() { return this._writableState ? this._writableState.destroyed : false; }, set(value) { if (this._writableState) this._writableState.destroyed = value; } },
    writable: { get() { const w = this._writableState; return !!w && w.writable !== false && !w.ending && !w.ended && !w.destroyed && !w.errored; }, set(value) { if (this._writableState) this._writableState.writable = !!value; } },
    writableFinished: { get() { return this._writableState ? this._writableState.finished : false; } },
    writableObjectMode: { get() { return this._writableState ? this._writableState.objectMode : false; } },
    writableBuffer: { get() { return this._writableState && this._writableState.getBuffer(); } },
    writableEnded: { get() { return this._writableState ? this._writableState.ending : false; } },
    writableNeedDrain: { get() { const w = this._writableState; return w ? !w.destroyed && !w.ending && w.needDrain : false; } },
    writableHighWaterMark: { get() { return this._writableState?.highWaterMark; } },
    writableCorked: { get() { return this._writableState ? this._writableState.corked : 0; } },
    writableLength: { get() { return this._writableState?.length; } },
    errored: { get() { return this._writableState ? this._writableState.errored : null; } },
    writableAborted: { get() { const w = this._writableState; return w.writable !== false && (w.destroyed || !!w.errored) && !w.finished; } },
  };
  Object.defineProperties(Writable.prototype, writableProperties);

  // Duplex, Transform and PassThrough
  function Duplex(options) {
    if (!(this instanceof Duplex)) return new Duplex(options);
    this._events ??= { __proto__: null, close: undefined, error: undefined, prefinish: undefined, finish: undefined, drain: undefined, data: undefined, end: undefined, readable: undefined };
    const r = this._readableState = new ReadableState(options, this, true), w = this._writableState = new WritableState(options, this, true);
    if (options) {
      this.allowHalfOpen = options.allowHalfOpen !== false;
      if (options.readable === false) { r.readable = false; r.ended = true; r.endEmitted = true; }
      if (options.writable === false) { w.writable = false; w.ending = true; w.ended = true; w.finished = true; }
      for (const name of ['read', 'write', 'writev', 'destroy', 'final', 'construct']) if (typeof options[name] === 'function') this[`_${name}`] = options[name];
      if (options.signal) addAbortSignal(options.signal, this);
    } else this.allowHalfOpen = true;
    Stream.call(this, options);
    if (this._construct != null) construct(this, () => { onReadableConstructed(this); onWritableConstructed(this); });
  }
  Object.setPrototypeOf(Duplex.prototype, Readable.prototype);
  Object.setPrototypeOf(Duplex, Readable);
  for (const name of Object.keys(Writable.prototype)) if (!Readable.prototype[name]) Duplex.prototype[name] = Writable.prototype[name];
  Duplex.prototype.destroy = Writable.prototype.destroy;
  const { closed: _closed, errored: _errored, writableAborted: _aborted, destroyed: _destroyed, ...duplexWritable } = writableProperties;
  Object.defineProperties(Duplex.prototype, { ...duplexWritable, destroyed: { get() { return this._readableState === undefined || this._writableState === undefined ? false : this._readableState.destroyed && this._writableState.destroyed; }, set(value) { if (this._readableState && this._writableState) { this._readableState.destroyed = value; this._writableState.destroyed = value; } } } });

  function Transform(options) {
    if (!(this instanceof Transform)) return new Transform(options);
    const readableMark = options ? highWaterMark(options, 'readableHighWaterMark', true, false) : null;
    if (readableMark === 0) options = { ...options, highWaterMark: null, readableHighWaterMark: readableMark, writableHighWaterMark: options.writableHighWaterMark || 0 };
    Duplex.call(this, options);
    this._readableState.sync = false;
    this[kCallback] = null;
    if (options) {
      if (typeof options.transform === 'function') this._transform = options.transform;
      if (typeof options.flush === 'function') this._flush = options.flush;
    }
    this.on('prefinish', transformPrefinish);
  }
  Object.setPrototypeOf(Transform.prototype, Duplex.prototype);
  Object.setPrototypeOf(Transform, Duplex);
  function transformFinal(cb) {
    if (typeof this._flush === 'function' && !this.destroyed) {
      this._flush((err, data) => {
        if (err) { if (cb) cb(err); else this.destroy(err); return; }
        if (data != null) this.push(data);
        this.push(null);
        cb?.();
      });
    } else { this.push(null); cb?.(); }
  }
  function transformPrefinish() { if (this._final !== transformFinal) transformFinal.call(this); }
  Object.assign(Transform.prototype, {
    _final: transformFinal,
    _transform() { throw notImplemented('_transform()'); },
    _write(chunk, encoding, callback) {
      const r = this._readableState, w = this._writableState, length = r.length;
      this._transform(chunk, encoding, (err, value) => {
        if (err) { callback(err); return; }
        if (value != null) this.push(value);
        if (r.ended) tick(callback);
        else if (w.ended || length === r.length || r.length < r.highWaterMark) callback();
        else this[kCallback] = callback;
      });
    },
    _read() { const callback = this[kCallback]; if (callback) { this[kCallback] = null; callback(); } },
  });
  function PassThrough(options) { if (!(this instanceof PassThrough)) return new PassThrough(options); Transform.call(this, options); }
  Object.setPrototypeOf(PassThrough.prototype, Transform.prototype);
  Object.setPrototypeOf(PassThrough, Transform);
  PassThrough.prototype._transform = function(chunk, _encoding, cb) { cb(null, chunk); };

  // finished, addAbortSignal, pipeline and compose
  const eosErrored = stream => { const err = writableErrored(stream) || readableErrored(stream); return (typeof err !== 'boolean' && err) || null; };
  const eosCloseError = (stream, readable, readableFinished, writable, writableFinished) => {
    const err = eosErrored(stream);
    if (err) return err;
    if (readable && !readableFinished && isReadableNodeStream(stream, true) && !isReadableFinished(stream, false)) return prematureClose();
    if (writable && !writableFinished && !isWritableFinished(stream, false)) return prematureClose();
    return null;
  };
  function finished(stream, options, callback) {
    if (arguments.length === 2) { callback = options; options = {}; } else if (options == null) options = {}; else validateObject(options, 'options');
    validateFunction(callback, 'callback');
    validateSignal(options.signal, 'options.signal');
    if (isReadableStream(stream) || isWritableStream(stream)) return webFinished(stream, options, callback);
    if (!isNodeStream(stream)) throw argType('stream', 'an instance of ReadableStream, WritableStream, or Stream', stream);
    const readable = options.readable ?? isReadableNodeStream(stream), writable = options.writable ?? isWritableNodeStream(stream);
    const w = stream._writableState, r = stream._readableState;
    let closes = willEmitClose(stream) && isReadableNodeStream(stream) === readable && isWritableNodeStream(stream) === writable;
    let writableFinished = isWritableFinished(stream, false), readableFinished = isReadableFinished(stream, false), immediate;
    if (isClosed(stream)) immediate = eosCloseError(stream, readable, readableFinished, writable, writableFinished);
    else if (w?.errorEmitted || r?.errorEmitted) { if (!closes) immediate = eosErrored(stream); }
    else if (!readable && (!closes || isReadable(stream)) && (writableFinished || isWritable(stream) === false) && (w == null || w.pendingcb === undefined || w.pendingcb === 0)) immediate = eosErrored(stream);
    else if (!writable && (!closes || isWritable(stream)) && (readableFinished || isReadable(stream) === false)) immediate = eosErrored(stream);
    else if (r && stream.req && stream.aborted) immediate = eosErrored(stream);
    let cleanup = () => { callback = nop; };
    if (immediate !== undefined) {
      if (options.error !== false) { stream.on('error', nop); cleanup = () => { callback = nop; stream.removeListener('error', nop); }; }
    } else if (options.signal?.aborted) immediate = new AbortError(undefined, { cause: options.signal.reason });
    if (immediate !== undefined) { if (options[kSyncCallback]) callback.apply(stream, immediate === null ? [] : [immediate]); else tick(() => callback.apply(stream, immediate === null ? [] : [immediate])); return cleanup; }
    callback = once(callback);
    const onlegacyfinish = () => { if (!stream.writable) onfinish(); };
    const onfinish = () => { writableFinished = true; if (stream.destroyed) closes = false; if (closes && (!stream.readable || readable)) return; if (!readable || readableFinished) callback.call(stream); };
    const onend = () => { readableFinished = true; if (stream.destroyed) closes = false; if (closes && (!stream.writable || writable)) return; if (!writable || writableFinished) callback.call(stream); };
    const onerror = err => callback.call(stream, err);
    const onclose = () => { const err = eosCloseError(stream, readable, readableFinished, writable, writableFinished); if (err === null) callback.call(stream); else callback.call(stream, err); };
    const onrequest = () => stream.req.on('finish', onfinish);
    if (isRequest(stream)) { stream.on('complete', onfinish); if (!closes) stream.on('abort', onclose); if (stream.req) onrequest(); else stream.on('request', onrequest); }
    else if (writable && !w) { stream.on('end', onlegacyfinish); stream.on('close', onlegacyfinish); }
    if (!closes && typeof stream.aborted === 'boolean') stream.on('aborted', onclose);
    stream.on('end', onend);
    stream.on('finish', onfinish);
    if (options.error !== false) stream.on('error', onerror);
    stream.on('close', onclose);
    cleanup = () => {
      callback = nop;
      for (const [name, fn] of [['aborted', onclose], ['complete', onfinish], ['abort', onclose], ['request', onrequest], ['end', onlegacyfinish], ['close', onlegacyfinish], ['finish', onfinish], ['end', onend], ['error', onerror], ['close', onclose]]) stream.removeListener(name, fn);
      if (stream.req) stream.req.removeListener('finish', onfinish);
    };
    if (options.signal) {
      const signal = options.signal, abort = () => { const end = callback; cleanup(); end.call(stream, new AbortError(undefined, { cause: signal.reason })); };
      signal.addEventListener('abort', abort, { once: true });
      const original = callback;
      callback = once((...args) => { signal.removeEventListener('abort', abort); original.apply(stream, args); });
    }
    return cleanup;
  }
  const webFinished = (stream, options, callback) => {
    callback = once(callback);
    let aborted = false;
    if (options.signal) {
      const signal = options.signal, abort = () => { aborted = true; callback.call(stream, new AbortError(undefined, { cause: signal.reason })); };
      if (signal.aborted) tick(abort);
      else {
        signal.addEventListener('abort', abort, { once: true });
        const original = callback;
        callback = once((...args) => { signal.removeEventListener('abort', abort); original.apply(stream, args); });
      }
    }
    const done = (...args) => { if (!aborted) tick(() => callback.apply(stream, args)); };
    webStreams.ended(stream).then(done, done);
    return nop;
  };
  const addAbortSignal = (signal, stream) => {
    if (typeof signal !== 'object' || signal === null || !('aborted' in signal)) throw argType('signal', 'an instance of AbortSignal', signal);
    if (!isNodeStream(stream) && !isWebStream(stream)) throw argType('stream', 'an instance of ReadableStream, WritableStream, or Stream', stream);
    const abort = () => { const error = new AbortError(undefined, { cause: signal.reason }); if (isNodeStream(stream)) stream.destroy(error); else webStreams.error(stream, error); };
    if (signal.aborted) abort();
    else { signal.addEventListener('abort', abort, { once: true }); finished(stream, () => signal.removeEventListener('abort', abort)); }
    return stream;
  };
  const pumpToNode = async (iterable, writable, finish, { end }) => {
    let failure, onresolve = null;
    const resume = err => { if (err) failure = err; if (onresolve) { const callback = onresolve; onresolve = null; callback(); } };
    const wait = () => new Promise((resolve, reject) => { if (failure) reject(failure); else onresolve = () => { if (failure) reject(failure); else resolve(); }; });
    writable.on('drain', resume);
    const cleanup = finished(writable, { readable: false }, resume);
    try {
      if (writable.writableNeedDrain) await wait();
      for await (const chunk of iterable) if (!writable.write(chunk)) await wait();
      if (end) { writable.end(); await wait(); }
      finish();
    } catch (err) { finish(failure !== err ? aggregate(failure, err) : err); }
    finally { cleanup(); writable.off('drain', resume); }
  };
  const pumpToWeb = async (readable, writable, finish, { end }) => {
    if (isTransformStream(writable)) writable = writable.writable;
    const writer = writable.getWriter();
    try {
      for await (const chunk of readable) { await writer.ready; writer.write(chunk).catch(nop); }
      await writer.ready;
      if (end) await writer.close();
      finish();
    } catch (err) { try { await writer.abort(err); finish(err); } catch (err) { finish(err); } }
  };
  const makeAsyncIterable = value => {
    if (isIterable(value)) return value;
    if (isReadableNodeStream(value)) return (async function* () { yield* Readable.prototype[Symbol.asyncIterator].call(value); })();
    throw argType('val', 'an instance of Readable, Iterable, or AsyncIterable', value);
  };
  const pipelineDestroyer = (stream, reading, writing) => {
    let done = false;
    stream.on('close', () => { done = true; });
    const cleanup = finished(stream, { readable: reading, writable: writing }, err => { done = !err; });
    return { destroy: err => { if (done) return; done = true; destroyer(stream, err || destroyedError('pipe')); }, cleanup };
  };
  const pipeTo = (src, dst, finish, finishOnlyHandleError, { end }) => {
    let ended = false;
    dst.on('close', () => { if (!ended) finishOnlyHandleError(prematureClose()); });
    src.pipe(dst, { end: false });
    if (end) {
      const endFn = () => { ended = true; dst.end(); };
      if (isReadableFinished(src)) tick(endFn); else src.once('end', endFn);
    } else finish();
    finished(src, { readable: true, writable: false }, err => {
      const r = src._readableState;
      if (err && err.code === 'ERR_STREAM_PREMATURE_CLOSE' && r?.ended && !r.errored && !r.errorEmitted) src.once('end', finish).once('error', finish);
      else finish(err);
    });
    return finished(dst, { readable: false, writable: true }, finish);
  };
  const pipelineImpl = (streams, callback, options) => {
    if (streams.length === 1 && Array.isArray(streams[0])) streams = streams[0];
    if (streams.length < 2) throw error(TypeError, 'ERR_MISSING_ARGS', 'The "streams" argument must be specified');
    const controller = new AbortController(), signal = controller.signal, outerSignal = options?.signal, lastCleanup = [], destroys = [];
    validateSignal(outerSignal, 'options.signal');
    const abort = () => finishImpl(new AbortError(undefined, { cause: outerSignal?.reason }));
    outerSignal?.addEventListener('abort', abort, { once: true });
    let failure, value, count = 0;
    const finish = err => finishImpl(err, --count === 0);
    const finishOnlyHandleError = err => finishImpl(err, false);
    const finishImpl = (err, final) => {
      if (err && (!failure || failure.code === 'ERR_STREAM_PREMATURE_CLOSE' || failure.name === 'AbortError')) failure = err;
      if (!failure && !final) return;
      while (destroys.length) destroys.shift()(failure);
      outerSignal?.removeEventListener('abort', abort);
      controller.abort();
      if (final) { if (!failure) for (const fn of lastCleanup) fn(); tick(callback, failure, value); }
    };
    let result;
    for (let i = 0; i < streams.length; i++) {
      const stream = streams[i], reading = i < streams.length - 1, writing = i > 0, next = reading ? streams[i + 1] : null, end = reading || options?.end !== false, last = i === streams.length - 1;
      if (isNodeStream(stream)) {
        if (next !== null && (next?.closed || next?.destroyed)) throw error(Error, 'ERR_STREAM_UNABLE_TO_PIPE', 'Cannot pipe to a closed or destroyed stream');
        if (end) { const { destroy, cleanup } = pipelineDestroyer(stream, reading, writing); destroys.push(destroy); if (isReadable(stream) && last) lastCleanup.push(cleanup); }
        const onError = err => { if (err && err.name !== 'AbortError' && err.code !== 'ERR_STREAM_PREMATURE_CLOSE') finishOnlyHandleError(err); };
        stream.on('error', onError);
        if (isReadable(stream) && last) lastCleanup.push(() => stream.removeListener('error', onError));
      }
      if (i === 0) {
        if (typeof stream === 'function') { result = stream({ signal }); if (!isIterable(result)) throw invalidReturn('Iterable, AsyncIterable or Stream', 'source', result); }
        else if (isIterable(stream) || isReadableNodeStream(stream) || isTransformStream(stream)) result = stream;
        else result = Duplex.from(stream);
      } else if (typeof stream === 'function') {
        result = stream(makeAsyncIterable(isTransformStream(result) ? result?.readable : result), { signal });
        if (reading) { if (!isIterable(result, true)) throw invalidReturn('AsyncIterable', `transform[${i - 1}]`, result); }
        else {
          const through = new PassThrough({ objectMode: true }), then = result?.then;
          if (typeof then === 'function') {
            count++;
            then.call(result, val => { value = val; if (val != null) through.write(val); if (end) through.end(); tick(finish); }, err => { through.destroy(err); tick(finish, err); });
          } else if (isIterable(result, true)) { count++; pumpToNode(result, through, finish, { end }); }
          else if (isReadableStream(result) || isTransformStream(result)) { count++; pumpToNode(result.readable || result, through, finish, { end }); }
          else throw invalidReturn('AsyncIterable or Promise', 'destination', result);
          result = through;
          const { destroy, cleanup } = pipelineDestroyer(result, false, true);
          destroys.push(destroy);
          if (last) lastCleanup.push(cleanup);
        }
      } else if (isNodeStream(stream)) {
        if (isReadableNodeStream(result)) { count += 2; const cleanup = pipeTo(result, stream, finish, finishOnlyHandleError, { end }); if (isReadable(stream) && last) lastCleanup.push(cleanup); }
        else if (isTransformStream(result) || isReadableStream(result)) { count++; pumpToNode(result.readable || result, stream, finish, { end }); }
        else if (isIterable(result)) { count++; pumpToNode(result, stream, finish, { end }); }
        else throw argType('val', 'an instance of Readable, Iterable, AsyncIterable, ReadableStream, or TransformStream', result);
        result = stream;
      } else if (isWebStream(stream)) {
        if (isReadableNodeStream(result)) { count++; pumpToWeb(makeAsyncIterable(result), stream, finish, { end }); }
        else if (isReadableStream(result) || isIterable(result)) { count++; pumpToWeb(result, stream, finish, { end }); }
        else if (isTransformStream(result)) { count++; pumpToWeb(result.readable, stream, finish, { end }); }
        else throw argType('val', 'an instance of Readable, Iterable, AsyncIterable, ReadableStream, or TransformStream', result);
        result = stream;
      } else result = Duplex.from(stream);
    }
    if (signal?.aborted || outerSignal?.aborted) tick(abort);
    return result;
  };
  const pipeline = (...streams) => { validateFunction(streams.at(-1), 'streams[stream.length - 1]'); return pipelineImpl(streams, once(streams.pop())); };
  const compose = (...streams) => {
    if (streams.length === 0) throw error(TypeError, 'ERR_MISSING_ARGS', 'The "streams" argument must be specified');
    if (streams.length === 1) return Duplex.from(streams[0]);
    const original = streams.slice();
    if (typeof streams[0] === 'function') streams[0] = Duplex.from(streams[0]);
    if (typeof streams.at(-1) === 'function') streams[streams.length - 1] = Duplex.from(streams.at(-1));
    for (let n = 0; n < streams.length; ++n) {
      if (!isNodeStream(streams[n]) && !isWebStream(streams[n])) continue;
      if (n < streams.length - 1 && !(isReadable(streams[n]) || isReadableStream(streams[n]) || isTransformStream(streams[n]))) throw argValue(`streams[${n}]`, original[n], 'must be readable');
      if (n > 0 && !(isWritable(streams[n]) || isWritableStream(streams[n]) || isTransformStream(streams[n]))) throw argValue(`streams[${n}]`, original[n], 'must be writable');
    }
    let ondrain, onfinish, onclose, d;
    const onfinished = err => { const cb = onclose; onclose = null; if (cb) cb(err); else if (err) d.destroy(err); else if (!readable && !writable) d.destroy(); };
    const head = streams[0], tail = pipeline(streams, onfinished);
    const writable = !!(isWritable(head) || isWritableStream(head) || isTransformStream(head)), readable = !!(isReadable(tail) || isReadableStream(tail) || isTransformStream(tail));
    d = new Duplex({ writableObjectMode: !!head?.writableObjectMode, readableObjectMode: !!tail?.readableObjectMode, writable, readable });
    if (writable) {
      if (isNodeStream(head)) {
        d._write = (chunk, encoding, callback) => { if (head.write(chunk, encoding)) callback(); else ondrain = callback; };
        d._final = callback => { head.end(); onfinish = callback; };
        head.on('drain', () => { if (ondrain) { const cb = ondrain; ondrain = null; cb(); } });
      } else if (isWebStream(head)) {
        const writer = (isTransformStream(head) ? head.writable : head).getWriter();
        d._write = async (chunk, encoding, callback) => { try { await writer.ready; writer.write(chunk).catch(nop); callback(); } catch (err) { callback(err); } };
        d._final = async callback => { try { await writer.ready; writer.close().catch(nop); onfinish = callback; } catch (err) { callback(err); } };
      }
      finished(isTransformStream(tail) ? tail.readable : tail, () => { if (onfinish) { const cb = onfinish; onfinish = null; cb(); } });
    }
    if (readable) {
      if (isNodeStream(tail)) {
        d._read = () => tail.resume();
        tail.on('data', chunk => { if (!d.push(chunk)) tail.pause(); });
        tail.on('end', () => d.push(null));
      } else if (isWebStream(tail)) {
        const reader = (isTransformStream(tail) ? tail.readable : tail).getReader();
        d._read = async () => { for (;;) { try { const { value, done } = await reader.read(); if (done) { d.push(null); return; } if (!d.push(value)) return; } catch { return; } } };
      }
    }
    d._destroy = (err, callback) => {
      if (!err && onclose !== null) err = new AbortError();
      ondrain = null; onfinish = null;
      if (isNodeStream(tail)) destroyer(tail, err);
      if (onclose === null) callback(err); else onclose = callback;
    };
    return d;
  };

  // Duplex.from
  const duplexify = (body, name) => {
    if (isDuplexNodeStream(body)) return body;
    if (isReadableNodeStream(body)) return pairDuplex({ readable: body });
    if (isWritableNodeStream(body)) return pairDuplex({ writable: body });
    if (isNodeStream(body)) return pairDuplex({ writable: false, readable: false });
    if (isReadableStream(body)) return pairDuplex({ readable: Readable.fromWeb(body) });
    if (isWritableStream(body)) return pairDuplex({ writable: Writable.fromWeb(body) });
    if (typeof body === 'function') {
      const { value, write, final, destroy } = fromAsyncGen(body);
      if (isDuplexNodeStream(value)) return value;
      if (isIterable(value)) return from(Duplex, value, { objectMode: true, write, final, destroy });
      const then = value?.then;
      if (typeof then === 'function') {
        let d, finalized = false;
        const promise = then.call(value, val => { if (val != null) throw invalidReturn('nully', 'body', val); if (!finalized) destroyer(d); }, err => destroyer(d, err));
        return d = new Duplex({ objectMode: true, readable: false, write, final(cb) { finalized = true; final(async () => { try { await promise; tick(cb, null); } catch (err) { tick(cb, err); } }); }, destroy });
      }
      throw invalidReturn('Iterable, AsyncIterable or AsyncFunction', name, value);
    }
    if (typeof Blob === 'function' && body instanceof Blob) return duplexify(body.arrayBuffer());
    if (isIterable(body)) return from(Duplex, body, { objectMode: true, writable: false });
    if (isReadableStream(body?.readable) && isWritableStream(body?.writable)) return Duplex.fromWeb(body);
    if (typeof body?.writable === 'object' || typeof body?.readable === 'object') {
      const readable = body?.readable ? isReadableNodeStream(body.readable) ? body.readable : duplexify(body.readable) : undefined;
      const writable = body?.writable ? isWritableNodeStream(body.writable) ? body.writable : duplexify(body.writable) : undefined;
      return pairDuplex({ readable, writable });
    }
    const then = body?.then;
    if (typeof then === 'function') {
      let d;
      then.call(body, val => { if (val != null) d.push(val); d.push(null); }, err => destroyer(d, err));
      return d = new Duplex({ objectMode: true, writable: false, read() {} });
    }
    throw argType(name, 'of type function or an instance of Blob, ReadableStream, WritableStream, Stream, Iterable, AsyncIterable, or Promise or { readable, writable } pair', body);
  };
  const fromAsyncGen = fn => {
    let { promise, resolve } = Promise.withResolvers();
    const controller = new AbortController(), signal = controller.signal;
    const value = fn((async function* () {
      for (;;) {
        const current = promise;
        promise = null;
        const { chunk, done, cb } = await current;
        tick(cb);
        if (done) return;
        if (signal.aborted) throw new AbortError(undefined, { cause: signal.reason });
        ({ promise, resolve } = Promise.withResolvers());
        yield chunk;
      }
    })(), { signal });
    return {
      value,
      write(chunk, encoding, cb) { const current = resolve; resolve = null; current({ chunk, done: false, cb }); },
      final(cb) { const current = resolve; resolve = null; current({ done: true, cb }); },
      destroy(err, cb) { controller.abort(err); if (resolve !== null) { const current = resolve; resolve = null; current({ done: true, cb() {} }); } cb(err); },
    };
  };
  const pairDuplex = pair => {
    const r = pair.readable && typeof pair.readable.read !== 'function' ? Readable.wrap(pair.readable) : pair.readable, w = pair.writable;
    let readable = !!isReadable(r), writable = !!isWritable(w), ondrain, onfinish, onreadable, onclose, d;
    const onfinished = err => { const cb = onclose; onclose = null; if (cb) cb(err); else if (err) d.destroy(err); };
    d = new Duplex({ readableObjectMode: !!r?.readableObjectMode, writableObjectMode: !!w?.writableObjectMode, readable, writable });
    if (writable) {
      finished(w, err => { writable = false; if (err) destroyer(r, err); onfinished(err); });
      d._write = (chunk, encoding, callback) => { if (w.write(chunk, encoding)) callback(); else ondrain = callback; };
      d._final = callback => { w.end(); onfinish = callback; };
      w.on('drain', () => { if (ondrain) { const cb = ondrain; ondrain = null; cb(); } });
      w.on('finish', () => { if (onfinish) { const cb = onfinish; onfinish = null; cb(); } });
    }
    if (readable) {
      finished(r, err => { readable = false; if (err) destroyer(w, err); onfinished(err); });
      r.on('readable', () => { if (onreadable) { const cb = onreadable; onreadable = null; cb(); } });
      r.on('end', () => d.push(null));
      d._read = () => { for (;;) { const chunk = r.read(); if (chunk === null) { onreadable = d._read; return; } if (!d.push(chunk)) return; } };
    }
    d._destroy = (err, callback) => {
      if (!err && onclose !== null) err = new AbortError();
      onreadable = null; ondrain = null; onfinish = null;
      if (onclose === null) callback(err); else { onclose = callback; destroyer(w, err); destroyer(r, err); }
    };
    return d;
  };
  Duplex.from = body => duplexify(body, 'body');

  // Web stream adapters
  const webError = err => err?.code === 'ERR_STREAM_PREMATURE_CLOSE' ? new AbortError(undefined, { cause: err }) : err;
  // Errors thrown by a callback in a promise reaction must not become unhandled rejections.
  const settle = (callback, err) => { try { callback(err); } catch (failure) { tick(() => { throw failure; }); } };
  Readable.fromWeb = (stream, options = {}) => {
    if (!isReadableStream(stream)) throw argType('readableStream', 'an instance of ReadableStream', stream);
    validateObject(options, 'options');
    const { highWaterMark, encoding, objectMode = false, signal } = options;
    if (encoding !== undefined && !Buffer.isEncoding(encoding)) throw argValue('options.encoding', encoding);
    if (typeof objectMode !== 'boolean') throw argType('options.objectMode', 'of type boolean', objectMode);
    const reader = stream.getReader();
    let closed = false;
    const readable = new Readable({ objectMode, highWaterMark, encoding, signal,
      read() { reader.read().then(({ value, done }) => { if (done) readable.push(null); else readable.push(value); }, err => destroyer(readable, err)); },
      destroy(err, callback) { if (closed) settle(callback, err); else reader.cancel(err).then(() => settle(callback, err), () => settle(callback, err)); } });
    reader.closed.then(() => { closed = true; }, err => { closed = true; destroyer(readable, err); });
    return readable;
  };
  Readable.toWeb = (stream, options = {}) => {
    if (typeof stream?._readableState !== 'object') throw argType('streamReadable', 'an instance of stream.Readable', stream);
    validateObject(options, 'options');
    if (options.type !== undefined && options.type !== 'bytes') throw argValue('options.type', options.type, "must be one of: 'bytes', undefined");
    const bytes = options.type === 'bytes', readable = isReadable(stream), objectMode = stream.readableObjectMode, mark = stream.readableHighWaterMark;
    let controller, canceled = false;
    const source = { type: bytes ? 'bytes' : undefined, start(c) { controller = c; }, cancel(reason) { canceled = true; destroyer(stream, reason); } };
    if (readable) source.pull = () => stream.resume();
    const web = new ReadableStream(source, readable ? bytes ? { highWaterMark: mark } : options.strategy ?? new (objectMode ? CountQueuingStrategy : ByteLengthQueuingStrategy)({ highWaterMark: mark }) : undefined);
    const cleanup = finished(stream, { writable: false, [kSyncCallback]: true }, err => {
      err = webError(err);
      cleanup();
      stream.on('error', nop);
      if (canceled) return;
      canceled = true;
      if (err) return controller.error(err);
      controller.close();
      if (bytes) controller.byobRequest?.respond(0);
    });
    if (canceled) cleanup();
    else if (readable) {
      stream.pause();
      stream.on('data', chunk => {
        if (canceled) return;
        controller.enqueue(Buffer.isBuffer(chunk) && !objectMode ? new Uint8Array(chunk) : chunk);
        if (controller.desiredSize <= 0) stream.pause();
      });
    }
    return web;
  };
  Writable.fromWeb = (stream, options = {}) => {
    if (!isWritableStream(stream)) throw argType('writableStream', 'an instance of WritableStream', stream);
    validateObject(options, 'options');
    const { highWaterMark, decodeStrings = true, objectMode = false, signal } = options;
    if (typeof objectMode !== 'boolean') throw argType('options.objectMode', 'of type boolean', objectMode);
    if (typeof decodeStrings !== 'boolean') throw argType('options.decodeStrings', 'of type boolean', decodeStrings);
    const writer = stream.getWriter();
    let closed = false;
    const writable = new Writable({ highWaterMark, objectMode, decodeStrings, signal,
      writev(chunks, callback) { writer.ready.then(() => Promise.all(chunks.map(({ chunk }) => writer.write(chunk)))).then(() => settle(callback), err => settle(callback, err)); },
      write(chunk, encoding, callback) {
        if (typeof chunk === 'string' && decodeStrings && !objectMode) chunk = new Uint8Array(Buffer.from(chunk, encoding));
        writer.ready.then(() => writer.write(chunk)).then(() => settle(callback), err => settle(callback, err));
      },
      destroy(err, callback) { if (closed) settle(callback, err); else (err != null ? writer.abort(err) : writer.close()).then(() => settle(callback, err), () => settle(callback, err)); },
      final(callback) { if (!closed) writer.close().then(() => settle(callback), err => settle(callback, err)); } });
    writer.closed.then(() => { closed = true; if (!isWritableEnded(writable)) destroyer(writable, prematureClose()); }, err => { closed = true; destroyer(writable, err); });
    return writable;
  };
  Writable.toWeb = stream => {
    if (!stream || typeof stream.write !== 'function' || typeof stream.on !== 'function') throw argType('streamWritable', 'an instance of stream.Writable', stream);
    if (isDestroyed(stream) || !isWritable(stream)) { const web = new WritableStream(); web.close(); return web; }
    const mark = stream.writableHighWaterMark;
    let controller, backpressure, closed;
    const cleanup = finished(stream, err => {
      err = webError(err);
      cleanup();
      stream.on('error', nop);
      if (err != null) { backpressure?.reject(err); closed?.reject(err); closed = undefined; controller?.error(err); controller = undefined; return; }
      if (closed !== undefined) { closed.resolve(); closed = undefined; return; }
      controller?.error(new AbortError());
      controller = undefined;
    });
    stream.on('drain', () => backpressure?.resolve());
    return new WritableStream({
      start(c) { controller = c; },
      write(chunk) {
        if (!stream.writableObjectMode && chunk instanceof ArrayBuffer) chunk = new Uint8Array(chunk);
        if (stream.writableNeedDrain || !stream.write(chunk)) {
          backpressure = Promise.withResolvers();
          if (!stream.writableNeedDrain) backpressure.resolve();
          return backpressure.promise.finally(() => { backpressure = undefined; });
        }
      },
      abort(reason) { destroyer(stream, reason); },
      close() {
        if (closed === undefined && !isWritableEnded(stream)) { closed = Promise.withResolvers(); stream.end(); return closed.promise; }
        controller = undefined;
        return Promise.resolve();
      },
    }, stream.writableObjectMode ? new CountQueuingStrategy({ highWaterMark: mark }) : { highWaterMark: mark, size: chunk => chunk?.byteLength ?? chunk?.length ?? 1 });
  };
  Duplex.fromWeb = (pair, options = {}) => {
    const { readableObjectMode = false, writableObjectMode = false, encoding, decodeStrings = true, signal } = options;
    return pairDuplex({ readable: Readable.fromWeb(pair.readable, { objectMode: readableObjectMode, encoding, signal }), writable: Writable.fromWeb(pair.writable, { objectMode: writableObjectMode, decodeStrings, signal }) });
  };
  Duplex.toWeb = duplex => ({ readable: Readable.toWeb(duplex), writable: Writable.toWeb(duplex) });

  // Iterator helpers on Readable.prototype
  const signalOption = options => { if (options != null) validateObject(options, 'options'); if (options?.signal != null) validateSignal(options.signal, 'options.signal'); };
  function map(fn, options) {
    validateFunction(fn, 'fn');
    signalOption(options);
    const concurrency = options?.concurrency != null ? Math.floor(options.concurrency) : 1;
    let mark = options?.highWaterMark != null ? Math.floor(options.highWaterMark) : concurrency - 1;
    validateInteger(concurrency, 'options.concurrency', 1);
    validateInteger(mark, 'options.highWaterMark', 0);
    mark += concurrency;
    return async function* () {
      const signal = AbortSignal.any([options?.signal].filter(Boolean)), stream = this, queue = [], signalOpt = { signal };
      let next, resume, done = false, count = 0;
      const maybeResume = () => { if (resume && !done && count < concurrency && queue.length < mark) { resume(); resume = null; } };
      const processed = () => { count -= 1; maybeResume(); };
      const failed = () => { done = true; processed(); };
      (async () => {
        try {
          for await (let value of stream) {
            if (done) return;
            if (signal.aborted) throw new AbortError();
            try { value = fn(value, signalOpt); if (value === kEmpty) continue; value = Promise.resolve(value); } catch (err) { value = Promise.reject(err); }
            count += 1;
            value.then(processed, failed);
            queue.push(value);
            if (next) { next(); next = null; }
            if (!done && (queue.length >= mark || count >= concurrency)) await new Promise(resolve => { resume = resolve; });
          }
          queue.push(kEof);
        } catch (err) { const value = Promise.reject(err); value.then(processed, failed); queue.push(value); }
        finally { done = true; if (next) { next(); next = null; } }
      })();
      try {
        for (;;) {
          while (queue.length > 0) {
            const value = await queue[0];
            if (value === kEof) return;
            if (signal.aborted) throw new AbortError();
            if (value !== kEmpty) yield value;
            queue.shift();
            maybeResume();
          }
          await new Promise(resolve => { next = resolve; });
        }
      } finally { done = true; if (resume) { resume(); resume = null; } }
    }.call(this);
  }
  function filter(fn, options) { validateFunction(fn, 'fn'); return map.call(this, async (value, options) => (await fn(value, options)) ? value : kEmpty, options); }
  async function some(fn, options = undefined) { for await (const unused of filter.call(this, fn, options)) return true; return false; }
  async function every(fn, options = undefined) { validateFunction(fn, 'fn'); return !(await some.call(this, async (...args) => !(await fn(...args)), options)); }
  async function find(fn, options) { for await (const result of filter.call(this, fn, options)) return result; return undefined; }
  async function forEach(fn, options) { validateFunction(fn, 'fn'); for await (const unused of map.call(this, async (value, options) => { await fn(value, options); return kEmpty; }, options)); }
  async function reduce(reducer, initial, options) {
    validateFunction(reducer, 'reducer');
    signalOption(options);
    let has = arguments.length > 1;
    if (options?.signal?.aborted) {
      const err = new AbortError(undefined, { cause: options.signal.reason });
      this.once('error', nop);
      await new Promise(resolve => finished(this.destroy(err), () => resolve()));
      throw err;
    }
    const controller = new AbortController(), signal = controller.signal;
    if (options?.signal) options.signal.addEventListener('abort', () => controller.abort(), { once: true });
    let any = false;
    try {
      for await (const value of this) {
        any = true;
        if (options?.signal?.aborted) throw new AbortError();
        if (!has) { initial = value; has = true; } else initial = await reducer(initial, value, { signal });
      }
      if (!any && !has) throw error(TypeError, 'ERR_MISSING_ARGS', 'Reduce of an empty stream requires an initial value');
    } finally { controller.abort(); }
    return initial;
  }
  async function toArray(options) {
    signalOption(options);
    const result = [];
    for await (const value of this) { if (options?.signal?.aborted) throw new AbortError(undefined, { cause: options.signal.reason }); result.push(value); }
    return result;
  }
  function flatMap(fn, options) { const values = map.call(this, fn, options); return async function* () { for await (const value of values) yield* value; }.call(this); }
  const toIntegerOrInfinity = number => { number = Number(number); if (Number.isNaN(number)) return 0; if (number < 0) throw outOfRange('number', '>= 0', number); return number; };
  function drop(number, options = undefined) {
    signalOption(options);
    number = toIntegerOrInfinity(number);
    return async function* () {
      if (options?.signal?.aborted) throw new AbortError();
      for await (const value of this) { if (options?.signal?.aborted) throw new AbortError(); if (number-- <= 0) yield value; }
    }.call(this);
  }
  function take(number, options = undefined) {
    signalOption(options);
    number = toIntegerOrInfinity(number);
    return async function* () {
      if (options?.signal?.aborted) throw new AbortError();
      for await (const value of this) { if (options?.signal?.aborted) throw new AbortError(); if (number-- > 0) yield value; if (number <= 0) return; }
    }.call(this);
  }
  for (const [op, wrap] of [[drop, true], [filter, true], [flatMap, true], [map, true], [take, true], [every, false], [forEach, false], [reduce, false], [toArray, false], [some, false], [find, false]]) {
    const fn = function(...args) { if (new.target) throw error(TypeError, 'ERR_ILLEGAL_CONSTRUCTOR', 'Illegal constructor'); return wrap ? Readable.from(op.apply(this, args)) : op.apply(this, args); };
    Object.defineProperties(fn, { name: { value: op.name }, length: { value: op.length } });
    Object.defineProperty(Readable.prototype, op.name, { value: fn, writable: true, configurable: true });
  }

  const duplexPair = options => {
    const sides = [new Duplex(options), new Duplex(options)];
    sides.forEach((side, i) => {
      const other = sides[1 - i];
      side[kCallback] = null;
      side._read = function() { const callback = this[kCallback]; if (callback) { this[kCallback] = null; callback(); } };
      side._write = (chunk, _encoding, callback) => { if (chunk.length === 0) tick(callback); else { other.push(chunk); other[kCallback] = callback; } };
      side._final = callback => { other.on('end', callback); other.push(null); };
      side._destroy = (err, callback) => {
        if (!other.destroyed) tick(() => { if (other.destroyed) return; if (err) other.destroy(); else other.push(null); });
        callback(err);
      };
    });
    return sides;
  };
  const getDefaultHighWaterMark = objectMode => marks[+!!objectMode];
  const setDefaultHighWaterMark = (objectMode, value) => { validateInteger(value, 'value', 0); marks[+!!objectMode] = value; };
  const promises = {
    finished(stream, options) {
      let auto = false;
      if (options === null) options = {};
      if (options?.cleanup) { if (typeof options.cleanup !== 'boolean') throw argType('cleanup', 'of type boolean', options.cleanup); auto = options.cleanup; }
      return new Promise((resolve, reject) => { const cleanup = finished(stream, options, err => { if (auto) cleanup(); if (err) reject(err); else resolve(); }); });
    },
    pipeline(...streams) {
      return new Promise((resolve, reject) => {
        let signal, end;
        const last = streams.at(-1);
        if (last && typeof last === 'object' && !isNodeStream(last) && !isIterable(last) && !isWebStream(last)) ({ signal, end } = streams.pop());
        pipelineImpl(streams, (err, value) => err ? reject(err) : resolve(value), { signal, end });
      });
    },
  };
  Object.defineProperty(finished, custom, { enumerable: true, get: () => promises.finished });
  Object.defineProperty(pipeline, custom, { enumerable: true, get: () => promises.pipeline });
  const collect = async stream => { const chunks = []; for await (const chunk of stream) chunks.push(typeof chunk === 'string' ? Buffer.from(chunk) : chunk); return Buffer.concat(chunks); };
  const consumers = {
    buffer: collect,
    arrayBuffer: async stream => { const data = await collect(stream); return data.buffer.slice(data.byteOffset, data.byteOffset + data.byteLength); },
    bytes: async stream => new Uint8Array(await consumers.arrayBuffer(stream)),
    text: async stream => { const decoder = new TextDecoder(); let text = ''; for await (const chunk of stream) text += typeof chunk === 'string' ? chunk : decoder.decode(chunk, { stream: true }); return text + decoder.decode(); },
    json: async stream => JSON.parse(await consumers.text(stream)),
    blob: async stream => new Blob([await collect(stream)]),
  };
  return Object.assign(Stream, {
    Stream, Readable, Writable, Duplex, Transform, PassThrough, finished, pipeline, addAbortSignal, promises, consumers, compose, duplexPair, destroy: destroyer,
    isDestroyed, isDisturbed, isErrored, isReadable, isWritable, getDefaultHighWaterMark, setDefaultHighWaterMark,
    _isArrayBufferView: ArrayBuffer.isView, _isUint8Array: value => value instanceof Uint8Array, _uint8ArrayToBuffer: toBuffer,
  });
};
