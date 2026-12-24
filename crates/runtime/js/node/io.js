globalThis.__omappNodeIO = ({ call, sync, asyncCall, output, codes, Buffer, buffer, typeError, rangeError, stream, EventEmitter, StringDecoder, webcrypto, cryptoKey, importKey, inspect, codec }) => {
  // The first `.buffer` read of a new array makes JSC allocate an ArrayBuffer, so own byte arrays pass as they are.
  // Kept values stay fixed views: a length-tracking view would follow later resizes. Empty ones may be detached.
  const input = (value, encoding, kept) => typeof value === 'string' ? Buffer.from(value, encoding) : ArrayBuffer.isView(value) ? (!kept && value instanceof Uint8Array && value.length && (Object.getPrototypeOf(value) === Buffer.prototype || Object.getPrototypeOf(value) === Uint8Array.prototype) ? value : new Uint8Array(value.buffer, value.byteOffset, value.byteLength)) : value instanceof ArrayBuffer ? new Uint8Array(value) : (() => { throw Object.assign(new TypeError('The "data" argument must be of type string or an instance of Buffer, TypedArray, or DataView'), { code: 'ERR_INVALID_ARG_TYPE' }); })();
  const encoded = (data, encoding) => encoding && encoding !== 'buffer' ? data.toString(encoding) : data;

  const makeZlib = () => {
    const kMaxLength = buffer.kMaxLength;
    const constants = Object.freeze({ Z_NO_FLUSH: 0, Z_PARTIAL_FLUSH: 1, Z_SYNC_FLUSH: 2, Z_FULL_FLUSH: 3, Z_FINISH: 4, Z_BLOCK: 5, Z_OK: 0, Z_STREAM_END: 1, Z_NEED_DICT: 2, Z_ERRNO: -1, Z_STREAM_ERROR: -2, Z_DATA_ERROR: -3, Z_MEM_ERROR: -4, Z_BUF_ERROR: -5, Z_VERSION_ERROR: -6, Z_NO_COMPRESSION: 0, Z_BEST_SPEED: 1, Z_BEST_COMPRESSION: 9, Z_DEFAULT_COMPRESSION: -1, Z_FILTERED: 1, Z_HUFFMAN_ONLY: 2, Z_RLE: 3, Z_FIXED: 4, Z_DEFAULT_STRATEGY: 0, ZLIB_VERNUM: 4880, DEFLATE: 1, INFLATE: 2, GZIP: 3, GUNZIP: 4, DEFLATERAW: 5, INFLATERAW: 6, UNZIP: 7, BROTLI_DECODE: 8, BROTLI_ENCODE: 9, ZSTD_DECOMPRESS: 11, ZSTD_COMPRESS: 10, Z_MIN_WINDOWBITS: 8, Z_MAX_WINDOWBITS: 15, Z_DEFAULT_WINDOWBITS: 15, Z_MIN_CHUNK: 64, Z_MAX_CHUNK: Infinity, Z_DEFAULT_CHUNK: 16384, Z_MIN_MEMLEVEL: 1, Z_MAX_MEMLEVEL: 9, Z_DEFAULT_MEMLEVEL: 8, Z_MIN_LEVEL: -1, Z_MAX_LEVEL: 9, Z_DEFAULT_LEVEL: -1, BROTLI_OPERATION_PROCESS: 0, BROTLI_OPERATION_FLUSH: 1, BROTLI_OPERATION_FINISH: 2, BROTLI_OPERATION_EMIT_METADATA: 3, BROTLI_PARAM_MODE: 0, BROTLI_MODE_GENERIC: 0, BROTLI_MODE_TEXT: 1, BROTLI_MODE_FONT: 2, BROTLI_DEFAULT_MODE: 0, BROTLI_PARAM_QUALITY: 1, BROTLI_MIN_QUALITY: 0, BROTLI_MAX_QUALITY: 11, BROTLI_DEFAULT_QUALITY: 11, BROTLI_PARAM_LGWIN: 2, BROTLI_MIN_WINDOW_BITS: 10, BROTLI_MAX_WINDOW_BITS: 24, BROTLI_LARGE_MAX_WINDOW_BITS: 30, BROTLI_DEFAULT_WINDOW: 22, BROTLI_PARAM_LGBLOCK: 3, BROTLI_MIN_INPUT_BLOCK_BITS: 16, BROTLI_MAX_INPUT_BLOCK_BITS: 24, BROTLI_PARAM_DISABLE_LITERAL_CONTEXT_MODELING: 4, BROTLI_PARAM_SIZE_HINT: 5, BROTLI_PARAM_LARGE_WINDOW: 6, BROTLI_PARAM_NPOSTFIX: 7, BROTLI_PARAM_NDIRECT: 8, BROTLI_DECODER_PARAM_DISABLE_RING_BUFFER_REALLOCATION: 0, BROTLI_DECODER_PARAM_LARGE_WINDOW: 1, ZSTD_e_continue: 0, ZSTD_e_flush: 1, ZSTD_e_end: 2, ZSTD_fast: 1, ZSTD_dfast: 2, ZSTD_greedy: 3, ZSTD_lazy: 4, ZSTD_lazy2: 5, ZSTD_btlazy2: 6, ZSTD_btopt: 7, ZSTD_btultra: 8, ZSTD_btultra2: 9, ZSTD_c_compressionLevel: 100, ZSTD_c_windowLog: 101, ZSTD_c_hashLog: 102, ZSTD_c_chainLog: 103, ZSTD_c_searchLog: 104, ZSTD_c_minMatch: 105, ZSTD_c_targetLength: 106, ZSTD_c_strategy: 107, ZSTD_c_enableLongDistanceMatching: 160, ZSTD_c_ldmHashLog: 161, ZSTD_c_ldmMinMatch: 162, ZSTD_c_ldmBucketSizeLog: 163, ZSTD_c_ldmHashRateLog: 164, ZSTD_c_contentSizeFlag: 200, ZSTD_c_checksumFlag: 201, ZSTD_c_dictIDFlag: 202, ZSTD_c_nbWorkers: 400, ZSTD_c_jobSize: 401, ZSTD_c_overlapLog: 402, ZSTD_d_windowLogMax: 100, ZSTD_CLEVEL_DEFAULT: 3, ZSTD_error_no_error: 0, ZSTD_error_GENERIC: 1, ZSTD_error_prefix_unknown: 10, ZSTD_error_version_unsupported: 12, ZSTD_error_frameParameter_unsupported: 14, ZSTD_error_frameParameter_windowTooLarge: 16, ZSTD_error_corruption_detected: 20, ZSTD_error_checksum_wrong: 22, ZSTD_error_literals_headerWrong: 24, ZSTD_error_dictionary_corrupted: 30, ZSTD_error_dictionary_wrong: 32, ZSTD_error_dictionaryCreation_failed: 34, ZSTD_error_parameter_unsupported: 40, ZSTD_error_parameter_combination_unsupported: 41, ZSTD_error_parameter_outOfBound: 42, ZSTD_error_tableLog_tooLarge: 44, ZSTD_error_maxSymbolValue_tooLarge: 46, ZSTD_error_maxSymbolValue_tooSmall: 48, ZSTD_error_stabilityCondition_notRespected: 50, ZSTD_error_stage_wrong: 60, ZSTD_error_init_missing: 62, ZSTD_error_memory_allocation: 64, ZSTD_error_workSpace_tooSmall: 66, ZSTD_error_dstSize_tooSmall: 70, ZSTD_error_srcSize_wrong: 72, ZSTD_error_dstBuffer_null: 74, ZSTD_error_noForwardProgress_destFull: 80, ZSTD_error_noForwardProgress_inputEmpty: 82 });
    const zlib = { constants }, codes = {};
    // As in Node.js, the constants other than Brotli ones are also hidden properties of the module, and `codes` maps
    // the results both ways.
    for (const name in constants) if (!name.startsWith('BROTLI')) Object.defineProperty(zlib, name, { value: constants[name] });
    for (const name of ['Z_OK', 'Z_STREAM_END', 'Z_NEED_DICT', 'Z_ERRNO', 'Z_STREAM_ERROR', 'Z_DATA_ERROR', 'Z_MEM_ERROR', 'Z_BUF_ERROR', 'Z_VERSION_ERROR']) codes[codes[name] = constants[name]] = name;
    Object.defineProperty(zlib, 'codes', { value: Object.freeze(codes), enumerable: true });
    // The Zstd errors that the decoder can tell, by their libzstd messages.
    const zstdErrors = { 'Unknown frame descriptor': 'prefix_unknown', 'Frame requires too much memory for decoding': 'frameParameter_windowTooLarge', 'Data corruption detected': 'corruption_detected', "Restored data doesn't match checksum": 'checksum_wrong', 'Dictionary mismatch': 'dictionary_wrong' };
    const zlibError = error => {
      const { message } = error, zstd = zstdErrors[message];
      if (message === 'Setting parameter failed') return Object.assign(error, { code: 'ERR_ZLIB_INITIALIZATION_FAILED' });
      if (zstd) return Object.assign(error, { code: 'ZSTD_error_' + zstd, errno: constants['ZSTD_error_' + zstd] });
      if (/^Cannot create a Buffer/.test(message)) return Object.assign(new RangeError(message), { code: 'ERR_BUFFER_TOO_LARGE' });
      if (/^Trailing junk/.test(message)) return Object.assign(new TypeError(message), { code: 'ERR_TRAILING_JUNK_AFTER_STREAM_END' });
      return Object.assign(error, message === 'unexpected end of file' ? { code: 'Z_BUF_ERROR', errno: -5 } : /dictionary$/.test(message) ? { code: 'Z_NEED_DICT', errno: 2 } : /^Brotli compression is only/.test(message) ? { code: 'ERR_FEATURE_UNAVAILABLE_ON_PLATFORM' } : { code: 'Z_DATA_ERROR', errno: -3 });
    };
    const number = (value, name, min, max, fallback) => {
      if (value === undefined || Number.isNaN(value)) return fallback;
      if (typeof value !== 'number') throw typeError(name, 'of type number', value);
      if (!Number.isFinite(value)) throw rangeError(name, 'a finite number', value);
      if (value < min || value > max) throw rangeError(name, max === Infinity ? `>= ${min}` : `>= ${min} and <= ${max}`, value);
      return value;
    };
    const viewLength = Function.prototype.call.bind(Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), 'byteLength').get);
    const view = value => {
      if (!(value instanceof DataView) && value.byteLength !== viewLength(value)) throw rangeError('buffer.byteLength', `<= ${viewLength(value)}`, value.byteLength);
      return input(value);
    };
    const bytesOf = (value, name, encoding) => typeof value === 'string' && name === 'buffer' ? Buffer.from(value, encoding) : ArrayBuffer.isView(value) ? view(value) : value instanceof ArrayBuffer || value instanceof SharedArrayBuffer ? new Uint8Array(value) : (() => { throw typeError(name, `${name === 'buffer' ? 'of type string or ' : ''}an instance of Buffer, TypedArray, DataView, or ArrayBuffer`, value); })();
    // The checked options of a stream, which also hold the state of its native codec.
    const settings = (format, inflate, o) => {
      o = Object(o ?? {});
      const brotli = format === 'brotli', zstd = format === 'zstd', top = zstd ? 2 : brotli ? 3 : 5;
      const s = { format, inflate, id: null, ended: false, head: null, emitted: false, incomplete: false, writing: false, chunkSize: number(o.chunkSize, 'options.chunkSize', 64, Infinity, 16384), flush: number(o.flush, 'options.flush', 0, top, 0), finishFlush: number(o.finishFlush, 'options.finishFlush', 0, top, brotli || zstd ? 2 : 4), maxOutputLength: number(o.maxOutputLength, 'options.maxOutputLength', 1, kMaxLength, kMaxLength), level: -1, bits: 15, strategy: 0, dictionary: null, info: Boolean(o.info), reject: o.rejectGarbageAfterEnd === undefined ? false : o.rejectGarbageAfterEnd };
      if (typeof s.reject !== 'boolean') throw typeError('options.rejectGarbageAfterEnd', 'of type boolean', s.reject);
      if (brotli) {
        const params = [];
        if (o.params != null) for (const key of Object.keys(o.params)) {
          const id = +key, value = o.params[key];
          if (!Number.isInteger(id) || id < 0 || id > 8 || params[id] !== undefined) throw Object.assign(new RangeError(`${key} is not a valid Brotli parameter`), { code: 'ERR_BROTLI_INVALID_PARAM' });
          if (typeof value !== 'number' && typeof value !== 'boolean') throw typeError('options.params[key]', 'of type number', value);
          params[id] = +value;
        }
        if (!inflate) { s.level = params[1] ?? -1; s.bits = params[2] ?? 15; }
      } else if (zstd) {
        const params = [], max = inflate ? 100 : 402;
        if (o.params != null) for (const key of Object.keys(o.params)) {
          const id = +key, value = o.params[key];
          if (Number.isNaN(id) || id < 0 || id > max || params[id] !== undefined) throw Object.assign(new RangeError(`${key} is not a valid zstd parameter`), { code: 'ERR_ZSTD_INVALID_PARAM' });
          if (typeof value !== 'number' && typeof value !== 'boolean') throw typeError('options.params[key]', 'of type number', value);
          params[id] = +value;
        }
        // The decoder has one parameter, ZSTD_d_windowLogMax.
        if (inflate && params.some((value, id) => id !== 100 || !(value >= 10 && value <= 31))) throw Object.assign(new Error('Setting parameter failed'), { code: 'ERR_ZLIB_INITIALIZATION_FAILED' });
        if (inflate) s.bits = params[100] ?? 27;
        else s.level = { ...params };
      } else {
        s.bits = inflate && format !== 'deflate-raw' && (o.windowBits == null || o.windowBits === 0) ? 0 : number(o.windowBits, 'options.windowBits', format === 'gzip' && !inflate ? 9 : 8, 15, 15);
        s.level = number(o.level, 'options.level', -1, 9, -1);
        number(o.memLevel, 'options.memLevel', 1, 9, 8);
        s.strategy = number(o.strategy, 'options.strategy', 0, 4, 0);
      }
      if (o.dictionary !== undefined) s.dictionary = bytesOf(o.dictionary, 'options.dictionary');
      s.window = zstd ? s.bits : s.bits === 0 ? 15 : Math.max(s.bits, 9);
      return s;
    };
    const codecs = new FinalizationRegistry(id => { try { sync('zlib.free', id); } catch {} }), flushes = new WeakMap();
    const close = self => { const h = self._handle; if (h?.id != null) { codecs.unregister(h); sync('zlib.free', h.id); } self._handle = null; };
    // Opens the native codec at the first input: Unzip needs two bytes to choose gzip or deflate. Returns false when it must wait.
    const open = (h, chunk, flush) => {
      if (h.incomplete) throw Object.assign(new Error('Cannot reset a gzip stream with an incomplete member; end the stream or start a new gzip compressor'), { code: 'ERR_ZLIB_INCOMPLETE_FRAME' });
      if (h.id !== null) return chunk;
      if (h.format === 'unzip') {
        if (h.head) { chunk = Buffer.concat([h.head, chunk]); h.head = null; }
        if (chunk.length < 2 && flush !== 4) { h.head = Buffer.from(chunk); return null; }
      }
      h.kind = h.format === 'unzip' ? (chunk[0] === 0x1f && chunk[1] === 0x8b ? 'gzip' : 'deflate') : h.format;
      h.id = sync('zlib.new', h.kind, h.inflate, h.level, h.window, h.dictionary, h.reject);
      codecs.register(h, h.id, h);
      return chunk;
    };
    const junk = () => Object.assign(new TypeError('Trailing junk found after the end of the compressed stream'), { code: 'ERR_TRAILING_JUNK_AFTER_STREAM_END' });
    // Output comes in pieces of `chunkSize` bytes. A full piece can have more after it, which waits while the readable side is full.
    const run = (self, chunk, flush, callback) => {
      const h = self._handle;
      // Input after junk that ended the readable side is dropped.
      if (!h || h.done) return callback();
      for (const size = self._chunkSize; ;) {
        let result;
        try { if ((chunk = open(h, chunk, flush)) === null) return callback(); result = sync('zlib.write', h.id, chunk, flush, size); } catch (error) { self._hadError = true; return callback(error.code ? error : zlibError(error)); }
        h.ended = result.ended; h.emitted ||= result.bytes.length > 0; self.bytesWritten += result.read;
        if (h.reject && h.ended && result.read < chunk.length) { self._hadError = true; return callback(junk()); }
        const data = result.bytes.length ? output(result.bytes) : null;
        // Input after the end of the stream ends the readable side, as in Node.js.
        if (h.ended && result.read < chunk.length && result.bytes.length < size) { if (data) self.push(data); self.push(null); h.done = true; return callback(); }
        if (result.bytes.length < size) return callback(null, data);
        chunk = chunk.subarray(result.read);
        if (!self.push(data)) { self._pending = () => run(self, chunk, flush, callback); return; }
      }
    };
    // The rank of each flush kind, from Z_NO_FLUSH and Z_BLOCK up to Z_FINISH.
    const flushiness = [0, 2, 3, 4, 5, 1];
    const finish = self => self._handle?.format === 'brotli' || self._handle?.format === 'zstd' ? 2 : 4;
    function ZlibBase(format, inflate, o) {
      const h = settings(format, inflate, o);
      // Node.js tests call reset() on the handle too.
      h.reset = () => this.reset();
      stream.Transform.call(this, { ...Object(o ?? {}), objectMode: false, readableObjectMode: false, writableObjectMode: false });
      Object.assign(this, { bytesWritten: 0, _handle: h, _chunkSize: h.chunkSize, _defaultFlushFlag: h.flush, _finishFlushFlag: h.finishFlush, _defaultFullFlushFlag: format === 'brotli' || format === 'zstd' ? 1 : 3, _info: h.info, _maxOutputLength: h.maxOutputLength, _rejectGarbageAfterEnd: h.reject, _level: h.level, _strategy: h.strategy, _hadError: false, _outOffset: 0 });
    }
    Object.setPrototypeOf(ZlibBase.prototype, stream.Transform.prototype);
    Object.setPrototypeOf(ZlibBase, stream.Transform);
    Object.defineProperty(ZlibBase.prototype, '_closed', { get() { return !this._handle; }, configurable: true });
    Object.assign(ZlibBase.prototype, {
      // Native codecs work at once, so the work waits for a microtask to keep the order of callbacks and events of Node.js.
      _transform(chunk, encoding, callback) {
        if (typeof chunk === 'string') chunk = Buffer.from(chunk, encoding);
        if (this._handle) this._handle.writing = true;
        let flush = flushes.get(chunk) ?? this._defaultFlushFlag;
        // As in Node.js, the last chunk of an ended stream finishes it.
        if (this.writableEnded && this.writableLength === chunk.length && flushiness[this._finishFlushFlag] > flushiness[flush]) flush = this._finishFlushFlag;
        queueMicrotask(() => run(this, chunk, flush, (error, data) => { if (this._handle) this._handle.writing = false; callback(error, data); }));
      },
      _flush(callback) {
        if (this._handle) this._handle.writing = true;
        queueMicrotask(() => run(this, Buffer.alloc(0), this._finishFlushFlag, (error, data) => {
          const h = this._handle;
          if (h) h.writing = false;
          if (!error && h?.inflate && !h.ended && this._finishFlushFlag === finish(this)) { this._hadError = true; error = Object.assign(new Error('unexpected end of file'), { code: 'Z_BUF_ERROR', errno: -5 }); }
          callback(error, data);
        }));
      },
      // Output that waits for a reader goes on when the reader asks for more.
      _read(size) { const pending = this._pending; this._pending = null; if (pending) pending(); else stream.Transform.prototype._read.call(this, size); },
      _destroy(error, callback) { close(this); callback(error); },
      _processChunk(chunk, flush, callback) {
        if (typeof callback === 'function') return run(this, input(chunk), flush, callback);
        const h = this._handle;
        if (!h) throw Object.assign(new Error('zlib binding closed'), { code: 'ERR_ZLIB_BINDING_CLOSED' });
        if (!(this._outOffset >= 0 && this._outOffset <= this._chunkSize)) throw rangeError('this._outOffset', `>= 0 and <= ${this._chunkSize}`, this._outOffset);
        try {
          if ((chunk = open(h, input(chunk), 4)) === null) return Buffer.alloc(0);
          const result = sync('zlib.write', h.id, chunk, flush, this._maxOutputLength + 1);
          this.bytesWritten += result.read;
          if (result.bytes.length > this._maxOutputLength) throw new Error(`Cannot create a Buffer larger than ${this._maxOutputLength} bytes`);
          if (h.reject && result.ended && result.read < chunk.length) throw junk();
          if (h.inflate && !result.ended && flush === finish(this)) throw new Error('unexpected end of file');
          return output(result.bytes);
        } catch (error) { throw error.code ? error : zlibError(error); } finally { close(this); }
      },
      flush(kind, callback) {
        if (typeof kind === 'function') [kind, callback] = [undefined, kind];
        kind = number(kind, 'kind', 0, { brotli: 3, zstd: 2 }[this._handle?.format] ?? 5, this._defaultFullFlushFlag);
        if (this.writableFinished) { if (callback) queueMicrotask(callback); } else if (this.writableEnded) { if (callback) this.once('end', callback); } else { const marker = Buffer.alloc(0); flushes.set(marker, kind); this.write(marker, callback); }
      },
      params(level, strategy, callback) {
        level = number(level, 'level', -1, 9);
        strategy = number(strategy, 'strategy', 0, 4);
        if (this._level === level && this._strategy === strategy) { if (callback) queueMicrotask(callback); return; }
        this.flush(2, error => {
          if (error) return callback?.(error);
          const h = this._handle;
          if (h?.id != null) sync('zlib.params', h.id, level); else if (h) h.level = level;
          if (!this._hadError) { this._level = level; this._strategy = strategy; callback?.(); }
        });
      },
      reset() {
        const h = this._handle;
        if (!h) throw Object.assign(new Error('zlib binding closed'), { code: 'ERR_ZLIB_BINDING_CLOSED' });
        if (h.writing) throw new Error('Cannot reset zlib stream while a write is in progress');
        if (h.id !== null) { codecs.unregister(h); sync('zlib.free', h.id); }
        h.incomplete = h.kind === 'gzip' && !h.inflate && h.emitted && !h.ended;
        Object.assign(h, { id: null, ended: false, head: null, emitted: false });
      },
      close(callback) { if (callback) stream.finished(this, callback); this.destroy(); }
    });
    let table, castagnoli;
    const crc = (data, value, make) => {
      if (typeof data !== 'string' && !ArrayBuffer.isView(data)) throw typeError('data', 'of type string or an instance of Buffer, TypedArray, or DataView', data);
      if (typeof value !== 'number') throw typeError('value', 'of type number', value);
      if (!Number.isInteger(value) || value < 0 || value > 0xffffffff) throw rangeError('value', '>= 0 and <= 4294967295', value);
      const bytes = input(data, 'utf8'), lookup = make();
      let sum = ~value;
      for (let i = 0; i < bytes.length; i++) sum = lookup[(sum ^ bytes[i]) & 255] ^ (sum >>> 8);
      return ~sum >>> 0;
    };
    const crcTable = poly => Int32Array.from({ length: 256 }, (_, n) => { for (let k = 0; k < 8; k++) n = n & 1 ? poly ^ (n >>> 1) : n >>> 1; return n; });
    zlib.crc32 = (data, value = 0) => typeof data !== 'string' && data?.length > 512 && typeof value === 'number' && value >>> 0 === value ? sync('zlib.crc32', input(data), value) : crc(data, value, () => table ??= crcTable(0xEDB88320));
    zlib.crc32c = (data, value = 0) => crc(data, value, () => castagnoli ??= crcTable(0x82F63B78));
    for (const [name, format, inflate] of [['Deflate', 'deflate', false], ['Inflate', 'deflate', true], ['Gzip', 'gzip', false], ['Gunzip', 'gzip', true], ['DeflateRaw', 'deflate-raw', false], ['InflateRaw', 'deflate-raw', true], ['Unzip', 'unzip', true], ['BrotliCompress', 'brotli', false], ['BrotliDecompress', 'brotli', true], ['ZstdCompress', 'zstd', false], ['ZstdDecompress', 'zstd', true]]) {
      const Class = { [name]: function (o) { if (!(this instanceof Class)) return new Class(o); ZlibBase.call(this, format, inflate, o); } }[name];
      Object.setPrototypeOf(Class.prototype, ZlibBase.prototype);
      Object.setPrototypeOf(Class, ZlibBase);
      const method = name[0].toLowerCase() + name.slice(1);
      const args = (data, h) => [format, inflate, data, h.level, h.maxOutputLength, h.window, h.dictionary, h.finishFlush, h.reject];
      zlib[method + 'Sync'] = (data, o) => {
        data = bytesOf(data, 'buffer');
        if (o?.info) { const engine = new Class(o); return { buffer: engine._processChunk(data, engine._finishFlushFlag), engine }; }
        const h = settings(format, inflate, o);
        try { return output(sync('zlib', ...args(data, h))); } catch (error) { throw zlibError(error); }
      };
      zlib[method] = (data, o, callback) => {
        if (typeof o === 'function') [o, callback] = [{}, o];
        if (typeof callback !== 'function') throw typeError('callback', 'of type function', callback);
        data = bytesOf(data, 'buffer', o?.defaultEncoding);
        if (!o?.info) return void asyncCall('zlib', ...args(data, settings(format, inflate, o))).then(result => globalThis.process.nextTick(callback, null, output(result)), error => globalThis.process.nextTick(callback, zlibError(error)));
        const engine = new Class(o), chunks = [];
        let size = 0;
        engine.on('data', chunk => { chunks.push(chunk); if ((size += chunk.length) > engine._maxOutputLength) { engine.close(); engine.removeAllListeners('end'); callback(zlibError(new Error(`Cannot create a Buffer larger than ${engine._maxOutputLength} bytes`))); } });
        engine.on('error', callback).on('end', () => { engine.close(); callback(null, { buffer: Buffer.concat(chunks, size), engine }); });
        engine.end(data);
      };
      zlib[name] = Class;
      zlib['create' + name] = o => new Class(o);
    }
    return zlib;
  };
  let zlibMade;

  // readline as in Node.js: emitKeypressEvents() decodes the keys of a raw terminal, and an Interface on a terminal edits the line.
  const kKeypress = Symbol('keypress-decoder'), kEscape = Symbol('escape-decoder'), kSawKeyPress = Symbol('_sawKeyPress'), kQuestion = Symbol('kQuestion'), kQuestionCancel = Symbol('kQuestionCancel');
  const charLengthAt = (text, i) => text.length <= i ? 1 : text.codePointAt(i) >= 0x10000 ? 2 : 1;
  const charLengthLeft = (text, i) => i <= 0 ? 0 : (i > 1 && text.codePointAt(i - 2) >= 0x10000) || text.codePointAt(i - 1) >= 0x10000 ? 2 : 1;
  const keyNames = Object.fromEntries('f1 [P OP [11~ [[A,f2 [Q OQ [12~ [[B,f3 [R OR [13~ [[C,f4 [S OS [14~ [[D,f5 [15~ [[E,f6 [17~,f7 [18~,f8 [19~,f9 [20~,f10 [21~,f11 [23~,f12 [24~,paste-start [200~,paste-end [201~,up [A OA,down [B OB,right [C OC,left [D OD,clear [E OE,end [F OF [4~ [8~,home [H OH [1~ [7~,insert [2~,delete [3~,pageup [5~ [[5~,pagedown [6~ [[6~,up+shift [a,down+shift [b,right+shift [c,left+shift [d,clear+shift [e,insert+shift [2$,delete+shift [3$,pageup+shift [5$,pagedown+shift [6$,home+shift [7$,end+shift [8$,up+ctrl Oa,down+ctrl Ob,right+ctrl Oc,left+ctrl Od,clear+ctrl Oe,insert+ctrl [2^,delete+ctrl [3^,pageup+ctrl [5^,pagedown+ctrl [6^,home+ctrl [7^,end+ctrl [8^,tab+shift [Z'.split(',').flatMap(entry => { const [name, ...list] = entry.split(' '); return list.map(code => [code, name]); }));
  // Takes one character at a time, and '' when the escape timeout ends a sequence.
  function* emitKeys(stream) {
    for (;;) {
      let ch = yield, s = ch, escaped = false;
      const key = { sequence: null, name: undefined, ctrl: false, meta: false, shift: false };
      if (ch === '\x1b') { escaped = true; s += (ch = yield); if (ch === '\x1b') s += (ch = yield); }
      if (escaped && (ch === 'O' || ch === '[')) {
        let code = ch, modifier = 0;
        if (ch === 'O') {
          s += (ch = yield);
          if (ch >= '0' && ch <= '9') { modifier = (ch >> 0) - 1; s += (ch = yield); }
          code += ch;
        } else {
          s += (ch = yield);
          if (ch === '[') { code += ch; s += (ch = yield); }
          // Reads just enough for `\x1b[24;5~` (code [24~, modifier 5) or `\x1b[1;5H` (code [H, modifier 5).
          const start = s.length - 1;
          if (ch >= '0' && ch <= '9') { s += (ch = yield); if (ch >= '0' && ch <= '9') { s += (ch = yield); if (ch >= '0' && ch <= '9') s += (ch = yield); } }
          if (ch === ';') { s += (ch = yield); if (ch >= '0' && ch <= '9') s += yield; }
          const cmd = s.slice(start);
          let match;
          if ((match = /^(?:(\d\d?)(?:;(\d))?([~^$])|(\d{3}~))$/.exec(cmd))) { if (match[4]) code += match[4]; else { code += match[1] + match[3]; modifier = (match[2] || 1) - 1; } }
          else if ((match = /^((\d;)?(\d))?([A-Za-z])$/.exec(cmd))) { code += match[4]; modifier = (match[3] || 1) - 1; }
          else code += cmd;
        }
        Object.assign(key, { ctrl: !!(modifier & 4), meta: !!(modifier & 10), shift: !!(modifier & 1), code });
        const [name, flag] = (keyNames[code] ?? 'undefined').split('+');
        key.name = name;
        if (flag) key[flag] = true;
      } else if (ch === '\r' || ch === '\n' || ch === '\t' || ch === '\b' || ch === '\x7f' || ch === '\x1b' || ch === ' ') {
        key.name = { '\r': 'return', '\n': 'enter', '\t': 'tab', '\b': 'backspace', '\x7f': 'backspace', '\x1b': 'escape', ' ': 'space' }[ch];
        key.meta = escaped;
      } else if (!escaped && ch <= '\x1a') { key.name = String.fromCharCode(ch.charCodeAt(0) + 96); key.ctrl = true; }
      else if (/^[0-9A-Za-z]$/.test(ch)) { key.name = ch.toLowerCase(); key.shift = /^[A-Z]$/.test(ch); key.meta = escaped; }
      else if (escaped) { key.name = ch.length ? undefined : 'escape'; key.meta = true; }
      key.sequence = s;
      if (s.length !== 0 && (key.name !== undefined || escaped)) stream.emit('keypress', escaped ? undefined : s, key);
      else if (charLengthAt(s, 0) === s.length) stream.emit('keypress', s, key);
    }
  }
  const emitKeypressEvents = (stream, iface = {}) => {
    if (stream[kKeypress]) return;
    stream[kKeypress] = new StringDecoder('utf8');
    (stream[kEscape] = emitKeys(stream)).next();
    const { escapeCodeTimeout = 500 } = iface;
    let timer;
    const onData = data => {
      if (stream.listenerCount('keypress') > 0) {
        const text = stream[kKeypress].write(data);
        if (!text) return;
        clearTimeout(timer);
        iface[kSawKeyPress] = charLengthAt(text, 0) === text.length;
        iface.isCompletionEnabled = false;
        let length = 0;
        for (const ch of text) {
          length += ch.length;
          if (length === text.length) iface.isCompletionEnabled = true;
          try {
            stream[kEscape].next(ch);
            if (length === text.length && ch === '\x1b') timer = setTimeout(() => stream[kEscape].next(''), escapeCodeTimeout);
          } catch (error) { (stream[kEscape] = emitKeys(stream)).next(); throw error; }
        }
      } else { stream.removeListener('data', onData); stream.on('newListener', onListener); }
    };
    const onListener = name => { if (name === 'keypress') { stream.on('data', onData); stream.removeListener('newListener', onListener); } };
    if (stream.listenerCount('keypress') > 0) stream.on('data', onData); else stream.on('newListener', onListener);
  };
  const lineEnding = /\r?\n|\r(?!\n)|\u2028|\u2029/g, controls = /\u001B\][\s\S]*?(?:\u0007|\u001B\\|\u009C)|[\u001B\u009B][[\]()#;?]*(?:\d{1,4}(?:[;:]\d{0,4})*)?[\dA-PR-TZcf-nq-uy=><~]/g;
  // The terminal width of a character, near the ICU one of Node.js.
  const wide = /\p{Emoji_Presentation}|[\u1100-\u115f\u2329\u232a\u2630-\u2637\u268a-\u268f\u2e80-\u303e\u3041-\u3247\u3250-\u4dff\u4e00-\ua4c6\ua960-\ua97c\uac00-\ud7a3\uf900-\ufaff\ufe10-\ufe19\ufe30-\ufe6b\uff01-\uff60\uffe0-\uffe6\u{16fe0}-\u{16fe4}\u{16ff0}-\u{16ff6}\u{17000}-\u{18cd5}\u{18cff}-\u{18d1e}\u{18d80}-\u{18df2}\u{1aff0}-\u{1b122}\u{1b132}\u{1b150}-\u{1b152}\u{1b155}\u{1b164}-\u{1b167}\u{1b170}-\u{1b2fb}\u{1d300}-\u{1d376}\u{1f200}-\u{1f202}\u{1f210}-\u{1f23b}\u{1f240}-\u{1f248}\u{1f250}\u{1f251}\u{1f260}-\u{1f265}\u{20000}-\u{2fffd}\u{30000}-\u{3fffd}]/u;
  const narrow = /(?!\u00ad)[\p{Mn}\p{Me}\p{Cf}\p{Cc}]/u;
  const charWidth = ch => ch < '\u0300' ? (ch >= ' ' && ch !== '\x7f' && !(ch >= '\x80' && ch < '\xa0') ? 1 : 0) : wide.test(ch) ? 2 : narrow.test(ch) ? 0 : 1;
  const textWidth = text => { let width = 0; for (const ch of text.replace(controls, '')) width += charWidth(ch); return width; };
  const abortError = (message = 'The operation was aborted', cause) => Object.assign(new Error(message, cause === undefined ? undefined : { cause }), { name: 'AbortError', code: 'ABORT_ERR' });
  const closedError = () => Object.assign(new Error('readline was closed'), { code: 'ERR_USE_AFTER_CLOSE' });
  const invalid = (name, value) => Object.assign(new TypeError(`The argument '${name}' is invalid. Received ${inspect(value)}`), { code: 'ERR_INVALID_ARG_VALUE' });
  const send = (stream, data) => { if (stream != null && data) stream.write(data); };
  class History {
    #rl; #size; #dedupe;
    constructor(rl, o) {
      if (o.history !== undefined && !Array.isArray(o.history)) throw typeError('history', 'an instance of Array', o.history);
      if (o.size !== undefined && (typeof o.size !== 'number' || !(o.size >= 0))) throw typeof o.size !== 'number' ? typeError('size', 'of type number', o.size) : rangeError('size', '>= 0', o.size);
      this.#rl = rl; this.#size = o.size ?? rl.historySize ?? 30; this.#dedupe = o.removeHistoryDuplicates || false;
      this.history = o.history ?? []; this.index = -1;
    }
    get size() { return this.#size; }
    get isFlushing() { return false; }
    addHistory() {
      const line = this.#rl.line, history = this.history;
      if (line.length === 0) return '';
      if (this.#size === 0 || line.trim().length === 0) return line;
      if (history.length === 0 || history[0] !== line) {
        if (this.#dedupe) { const at = history.indexOf(line); if (at !== -1) history.splice(at, 1); }
        history.unshift(line);
        if (history.length > this.#size) history.pop();
      }
      this.index = -1;
      // A listener can remove the line from the history, a password for example.
      const added = history[0];
      this.#rl.emit('history', history);
      return added;
    }
    canNavigateToNext() { return this.index > -1 && this.history.length > 0; }
    canNavigateToPrevious() { return this.history.length !== this.index && this.history.length > 0; }
    #find(step, search = '') {
      const history = this.history;
      let index = this.index + step;
      while (index >= 0 && index < history.length && (!history[index].startsWith(search) || this.#rl.line === history[index])) index += step;
      this.index = index;
      return index === -1 || index === history.length ? search : history[index];
    }
    navigateToNext(search) { return this.canNavigateToNext() ? this.#find(-1, search || '') : null; }
    navigateToPrevious(search) { return this.canNavigateToPrevious() ? this.#find(1, search || '') : null; }
  }
  const historyFields = Object.fromEntries([['history', 'history', true], ['historyIndex', 'index', true], ['historySize', 'size'], ['isFlushing', 'isFlushing']].map(([name, field, writable]) => [name, { enumerable: true, configurable: true, get() { return this.historyManager[field]; }, ...writable ? { set(value) { this.historyManager[field] = value; } } : {} }]));
  class Interface extends EventEmitter {
    #prompt = '> '; #oldPrompt; #question = null; #buffer; #decoder; #previousKey = null; #sawReturnAt = 0; #search = null; #lines;
    #undo = []; #redo = []; #kills = []; #killAt = 0; #yanking = false; #reject;
    constructor(input, output, completer, terminal) {
      super();
      Object.assign(this, { isCompletionEnabled: true, escapeCodeTimeout: 500, tabSize: 8 });
      this[kSawKeyPress] = false;
      let crlfDelay, prompt = '> ', signal, history;
      if (input?.input) {
        const o = input;
        ({ output, completer, terminal, signal, crlfDelay } = o);
        if (o.tabSize !== undefined) {
          if (typeof o.tabSize !== 'number') throw typeError('tabSize', 'of type number', o.tabSize);
          if (!Number.isInteger(o.tabSize)) throw rangeError('tabSize', 'an integer', o.tabSize);
          if (o.tabSize < 1 || o.tabSize > 4294967295) throw rangeError('tabSize', '>= 1 && <= 4294967295', o.tabSize);
          this.tabSize = o.tabSize;
        }
        if (o.prompt !== undefined) prompt = o.prompt;
        if (o.escapeCodeTimeout !== undefined) { if (!Number.isFinite(o.escapeCodeTimeout)) throw invalid('input.escapeCodeTimeout', this.escapeCodeTimeout); this.escapeCodeTimeout = o.escapeCodeTimeout; }
        if (signal && !(signal instanceof AbortSignal)) throw typeError('options.signal', 'an instance of AbortSignal', signal);
        history = { size: o.historySize, history: o.history, removeHistoryDuplicates: o.removeHistoryDuplicates };
        input = o.input;
      }
      this.setupHistoryManager(history ?? input);
      if (completer !== undefined && typeof completer !== 'function') throw invalid('completer', completer);
      if (terminal === undefined && output != null) terminal = !!output.isTTY;
      Object.assign(this, { line: '', output, input, crlfDelay: crlfDelay ? Math.max(100, crlfDelay) : 100, completer });
      this.setPrompt(prompt);
      this.terminal = !!terminal;
      const onError = error => this.emit('error', error);
      input.on('error', onError);
      if (!this.terminal) {
        const onData = data => this._normalWrite(data), onEnd = () => { if (typeof this.#buffer === 'string' && this.#buffer.length > 0) this.emit('line', this.#buffer); this.close(); };
        input.on('data', onData).on('end', onEnd);
        this.once('close', () => input.removeListener('data', onData).removeListener('error', onError).removeListener('end', onEnd));
        this.#decoder = new StringDecoder('utf8');
      } else {
        const onKeypress = (s, key) => {
          this._ttyWrite(s, key);
          // Half of a surrogate pair shows once the line is drawn again.
          const ch = key?.sequence?.codePointAt(0);
          if (ch >= 0xd800 && ch <= 0xdfff) this._refreshLine();
        };
        const onEnd = () => { if (typeof this.line === 'string' && this.line.length > 0) this.emit('line', this.line); this.close(); }, onResize = () => this._refreshLine();
        emitKeypressEvents(input, this);
        input.on('keypress', onKeypress).on('end', onEnd);
        this._setRawMode(true);
        this.cursor = 0;
        output?.on('resize', onResize);
        this.once('close', () => { input.removeListener('keypress', onKeypress).removeListener('error', onError).removeListener('end', onEnd); output?.removeListener('resize', onResize); });
      }
      if (signal) {
        const onAbort = () => this.close();
        if (signal.aborted) globalThis.process.nextTick(onAbort);
        else { signal.addEventListener('abort', onAbort); this.once('close', () => signal.removeEventListener('abort', onAbort)); }
      }
      this.line = '';
      input.resume();
    }
    get columns() { return this.output?.columns || Infinity; }
    get _prompt() { return this.#prompt; }
    get _oldPrompt() { return this.#oldPrompt; }
    get _questionCallback() { return this.#question; }
    get _previousKey() { return this.#previousKey; }
    get _sawReturnAt() { return this.#sawReturnAt; }
    get _line_buffer() { return this.#buffer; }
    get _decoder() { return this.#decoder; }
    get _sawKeyPress() { return this[kSawKeyPress]; }
    setPrompt(prompt) { this.#prompt = prompt; }
    getPrompt() { return this.#prompt; }
    setupHistoryManager(o) { this.historyManager = new History(this, o); if (o.onHistoryFileLoaded) o.onHistoryFileLoaded(null, this); Object.defineProperties(this, historyFields); }
    prompt(preserveCursor) {
      if (this.paused) this.resume();
      if (this.terminal && globalThis.process.env.TERM !== 'dumb') { if (!preserveCursor) this.cursor = 0; this._refreshLine(); }
      else this._writeToOutput(this.#prompt);
    }
    close() { if (this.closed) return; this.pause(); if (this.terminal) this._setRawMode(false); this.closed = true; this.emit('close'); }
    pause() { if (this.closed) throw closedError(); if (this.paused) return; this.input.pause(); this.paused = true; this.emit('pause'); return this; }
    resume() { if (this.closed) throw closedError(); if (!this.paused) return; this.input.resume(); this.paused = false; this.emit('resume'); return this; }
    write(data, key) { if (this.closed) throw closedError(); if (this.paused) this.resume(); if (this.terminal) this._ttyWrite(data, key); else this._normalWrite(data); }
    clearLine() { this._moveCursor(Infinity); this._writeToOutput('\r\n'); this.line = ''; this.cursor = 0; this.prevRows = 0; }
    getCursorPos() { return this._getDisplayPos(this.#prompt + this.line.slice(0, this.cursor)); }
    _getCursorPos() { return this.getCursorPos(); }
    [kQuestion](query, callback, reject) {
      if (this.closed) throw closedError();
      this.#reject = reject;
      if (this.#question) this.prompt();
      else { this.#oldPrompt = this.#prompt; this.setPrompt(query); this.#question = callback; this.prompt(); }
    }
    [kQuestionCancel]() { if (this.#question) { this.#question = null; this.setPrompt(this.#oldPrompt); this.clearLine(); } }
    _setRawMode(mode) { const was = this.input.isRaw; if (typeof this.input.setRawMode === 'function') this.input.setRawMode(mode); return was; }
    _onLine(line) {
      const callback = this.#question;
      if (!callback) return this.emit('line', line);
      this.#question = null; this.setPrompt(this.#oldPrompt); callback(line);
    }
    _writeToOutput(text) { if (typeof text !== 'string') throw typeError('stringToWrite', 'of type string', text); this.output?.write(text); }
    _addHistory() { return this.historyManager.addHistory(); }
    _refreshLine() {
      const end = this._getDisplayPos(this.#prompt + this.line), cursor = this.getCursorPos(), output = this.output;
      if (this.prevRows > 0) send(output, codes.moveCursor(0, -this.prevRows));
      send(output, codes.cursorTo(0));
      send(output, '\x1b[0J');
      this._writeToOutput(this.#prompt + this.line);
      if (end.cols === 0) this._writeToOutput(' ');
      send(output, codes.cursorTo(cursor.cols));
      if (end.rows > cursor.rows) send(output, codes.moveCursor(0, cursor.rows - end.rows));
      this.prevRows = cursor.rows;
    }
    _normalWrite(data) {
      if (data === undefined) return;
      let text = this.#decoder.write(data);
      if (this.#sawReturnAt && Date.now() - this.#sawReturnAt <= this.crlfDelay) { if (text.codePointAt(0) === 10) text = text.slice(1); this.#sawReturnAt = 0; }
      if (!text) return;
      const lines = /[\r\u2028\u2029]/.test(text) ? text.split(lineEnding) : text.split('\n'), last = lines.length - 1;
      if (last === 0) { this.#buffer = (this.#buffer || '') + text; return; }
      this.#sawReturnAt = text.endsWith('\r') ? Date.now() : 0;
      const first = (this.#buffer || '') + lines[0];
      this.#buffer = lines[last];
      this._onLine(first);
      for (let i = 1; i < last; i++) this._onLine(lines[i]);
    }
    #edit() { if (this.#undo.push({ text: this.line, cursor: this.cursor }) > 2048) this.#undo.shift(); }
    _insertString(c) {
      this.#edit();
      const tail = this.cursor < this.line.length;
      if (!this.isCompletionEnabled) {
        this.line = tail ? this.line.slice(0, this.cursor) + c + this.line.slice(this.cursor) : this.line + c;
        this.cursor += c.length;
        return this._writeToOutput(c);
      }
      if (tail) { this.line = this.line.slice(0, this.cursor) + c + this.line.slice(this.cursor); this.cursor += c.length; return this._refreshLine(); }
      const before = this.getCursorPos();
      this.line += c; this.cursor += c.length;
      if (before.rows < this.getCursorPos().rows) this._refreshLine(); else this._writeToOutput(c);
    }
    async _tabComplete(again) {
      this.pause();
      let value;
      try { value = await this.completer(this.line.slice(0, this.cursor)); }
      catch (error) { this._writeToOutput(`Tab completion error: ${inspect(error)}`); return; }
      finally { this.resume(); }
      this._tabCompleter(again, value);
    }
    _tabCompleter(again, { 0: completions, 1: completeOn }) {
      if (!completions || completions.length === 0) return;
      const sorted = completions.filter(item => item !== '').sort(), min = sorted[0] ?? '', max = sorted.at(-1) ?? '';
      let prefix = min;
      for (let i = 0; i < min.length; i++) if (min[i] !== max[i]) { prefix = min.slice(0, i); break; }
      if (prefix.startsWith(completeOn) && prefix.length > completeOn.length) return this._insertString(prefix.slice(completeOn.length));
      if (!completeOn.startsWith(prefix)) {
        this.line = this.line.slice(0, this.cursor - completeOn.length) + prefix + this.line.slice(this.cursor);
        this.cursor = this.cursor - completeOn.length + prefix.length;
        return this._refreshLine();
      }
      if (!again) return;
      this.#edit();
      const widths = completions.map(textWidth), width = Math.max(...widths) + 2;
      let columns = Math.floor(this.columns / width) || 1, out = '\r\n', index = 0, space = 0;
      if (columns === Infinity) columns = 1;
      completions.forEach((item, i) => {
        if (item === '' || index === columns) { out += '\r\n'; index = 0; space = 0; } else out += ' '.repeat(space);
        if (item !== '') { out += item; space = width - widths[i]; index++; } else out += '\r\n';
      });
      if (index !== 0) out += '\r\n\r\n';
      this._writeToOutput(out);
      this._refreshLine();
    }
    #wordLeft() { return /^\s*(?:[^\w\s]+|\w+)?/.exec([...this.line.slice(0, this.cursor)].reverse().join(''))[0].length; }
    _wordLeft() { if (this.cursor > 0) this._moveCursor(-this.#wordLeft()); }
    _wordRight() { if (this.cursor < this.line.length) this._moveCursor(/^(?:\s+|[^\w\s]+|\w+)\s*/.exec(this.line.slice(this.cursor))[0].length); }
    _deleteLeft() {
      if (this.cursor <= 0 || this.line.length <= 0) return;
      this.#edit();
      const size = charLengthLeft(this.line, this.cursor);
      this.line = this.line.slice(0, this.cursor - size) + this.line.slice(this.cursor);
      this.cursor -= size;
      this._refreshLine();
    }
    _deleteRight() {
      if (this.cursor >= this.line.length) return;
      this.#edit();
      this.line = this.line.slice(0, this.cursor) + this.line.slice(this.cursor + charLengthAt(this.line, this.cursor));
      this._refreshLine();
    }
    _deleteWordLeft() {
      if (this.cursor <= 0) return;
      this.#edit();
      const leading = this.line.slice(0, this.cursor - this.#wordLeft());
      this.line = leading + this.line.slice(this.cursor);
      this.cursor = leading.length;
      this._refreshLine();
    }
    _deleteWordRight() {
      if (this.cursor >= this.line.length) return;
      this.#edit();
      const trailing = this.line.slice(this.cursor);
      this.line = this.line.slice(0, this.cursor) + trailing.slice(/^(?:\s+|\W+|\w+)\s*/.exec(trailing)[0].length);
      this._refreshLine();
    }
    #kill(text) { if (!text || text === this.#kills[0]) return; this.#kills.unshift(text); this.#killAt = 0; if (this.#kills.length > 32) this.#kills.pop(); }
    _deleteLineLeft() { this.#edit(); const text = this.line.slice(0, this.cursor); this.line = this.line.slice(this.cursor); this.cursor = 0; this.#kill(text); this._refreshLine(); }
    _deleteLineRight() { this.#edit(); const text = this.line.slice(this.cursor); this.line = this.line.slice(0, this.cursor); this.#kill(text); this._refreshLine(); }
    _line() {
      const line = this._addHistory();
      this.#undo = []; this.#redo = [];
      this.clearLine();
      this._onLine(line);
    }
    #history(next) {
      const manager = this.historyManager;
      if (!(next ? manager.canNavigateToNext() : manager.canNavigateToPrevious())) return;
      this.#edit();
      this.line = next ? manager.navigateToNext(this.#search) : manager.navigateToPrevious(this.#search);
      this.cursor = this.line.length;
      this._refreshLine();
    }
    _historyNext() { this.#history(true); }
    _historyPrev() { this.#history(false); }
    _getDisplayPos(text) {
      const columns = this.columns;
      let offset = 0, rows = 0;
      for (const ch of text.replace(controls, '')) {
        if (ch === '\n') { rows += Math.ceil(offset / columns) || 1; offset = 0; continue; }
        if (ch === '\t') { offset += this.tabSize - (offset % this.tabSize); continue; }
        const width = charWidth(ch);
        if (width === 2 && (offset + 1) % columns === 0) offset++;
        offset += width;
      }
      const cols = offset % columns;
      return { cols, rows: rows + (offset - cols) / columns };
    }
    _moveCursor(dx) {
      if (dx === 0) return;
      const before = this.getCursorPos();
      this.cursor = Math.min(Math.max(this.cursor + dx, 0), this.line.length);
      const after = this.getCursorPos();
      if (before.rows === after.rows) send(this.output, codes.moveCursor(after.cols - before.cols, 0)); else this._refreshLine();
    }
    #restore(from, to) {
      if (!from.length) return;
      to.push({ text: this.line, cursor: this.cursor });
      ({ text: this.line, cursor: this.cursor } = from.pop());
      this._refreshLine();
    }
    _ttyWrite(s, key) {
      const previous = this.#previousKey;
      key ||= {};
      this.#previousKey = key;
      if (!key.meta || key.name !== 'y') this.#yanking = false;
      // Up and down find the history lines that start with the text before the cursor.
      if ((key.name === 'up' || key.name === 'down') && !key.ctrl && !key.meta && !key.shift) this.#search ??= this.line.slice(0, this.cursor);
      else if (this.#search !== null) { this.#search = null; if (this.history.length === this.historyIndex) this.historyIndex = -1; }
      if (typeof key.sequence === 'string') {
        const code = key.sequence.codePointAt(0);
        if (code === 0x1f) return this.#restore(this.#undo, this.#redo);
        if (code === 0x1e) return this.#restore(this.#redo, this.#undo);
      }
      if (key.name === 'escape') return;
      const process = globalThis.process;
      if (key.ctrl && key.shift) {
        if (key.name === 'backspace') this._deleteLineLeft(); else if (key.name === 'delete') this._deleteLineRight();
      } else if (key.ctrl) {
        switch (key.name) {
          case 'c':
            if (this.listenerCount('SIGINT') > 0) this.emit('SIGINT');
            else { this.close(); this.#reject?.(abortError('Aborted with Ctrl+C')); }
            break;
          case 'h': this._deleteLeft(); break;
          case 'd':
            if (this.cursor === 0 && this.line.length === 0) { this.close(); this.#reject?.(abortError('Aborted with Ctrl+D')); }
            else if (this.cursor < this.line.length) this._deleteRight();
            break;
          case 'u': this._deleteLineLeft(); break;
          case 'k': this._deleteLineRight(); break;
          case 'a': this._moveCursor(-Infinity); break;
          case 'e': this._moveCursor(Infinity); break;
          case 'b': this._moveCursor(-charLengthLeft(this.line, this.cursor)); break;
          case 'f': this._moveCursor(charLengthAt(this.line, this.cursor)); break;
          case 'l': send(this.output, codes.cursorTo(0, 0)); send(this.output, '\x1b[0J'); this._refreshLine(); break;
          case 'n': this._historyNext(); break;
          case 'p': this._historyPrev(); break;
          case 'y': if (this.#kills.length) { this.#yanking = true; this._insertString(this.#kills[this.#killAt]); } break;
          case 'z':
            if (process.platform === 'win32') break;
            if (this.listenerCount('SIGTSTP') > 0) { this.emit('SIGTSTP'); break; }
            process.once('SIGCONT', () => {
              if (!this.paused) { this.pause(); this.emit('SIGCONT'); }
              this._setRawMode(true);
              this._refreshLine();
            });
            this._setRawMode(false);
            process.kill(process.pid, 'SIGTSTP');
            break;
          case 'w': case 'backspace': this._deleteWordLeft(); break;
          case 'delete': this._deleteWordRight(); break;
          case 'left': this._wordLeft(); break;
          case 'right': this._wordRight(); break;
        }
      } else if (key.meta) {
        switch (key.name) {
          case 'b': this._wordLeft(); break;
          case 'f': this._wordRight(); break;
          case 'd': case 'delete': this._deleteWordRight(); break;
          case 'backspace': this._deleteWordLeft(); break;
          case 'y':
            if (this.#yanking && this.#kills.length > 1) {
              const last = this.#kills[this.#killAt];
              this.#killAt = (this.#killAt + 1) % this.#kills.length;
              const text = this.#kills[this.#killAt], head = this.line.slice(0, this.cursor - last.length);
              this.line = head + text + this.line.slice(this.cursor);
              this.cursor = head.length + text.length;
              this._refreshLine();
            }
            break;
        }
      } else {
        if (this.#sawReturnAt && key.name !== 'enter') this.#sawReturnAt = 0;
        switch (key.name) {
          case 'return': this.#sawReturnAt = Date.now(); this._line(); break;
          case 'enter': if (this.#sawReturnAt === 0 || Date.now() - this.#sawReturnAt > this.crlfDelay) this._line(); this.#sawReturnAt = 0; break;
          case 'backspace': this._deleteLeft(); break;
          case 'delete': this._deleteRight(); break;
          case 'left': this._moveCursor(-charLengthLeft(this.line, this.cursor)); break;
          case 'right': this._moveCursor(charLengthAt(this.line, this.cursor)); break;
          case 'home': this._moveCursor(-Infinity); break;
          case 'end': this._moveCursor(Infinity); break;
          case 'up': this._historyPrev(); break;
          case 'down': this._historyNext(); break;
          case 'tab':
            if (typeof this.completer === 'function' && this.isCompletionEnabled) { this._tabComplete(previous?.name === 'tab'); break; }
          // falls through
          default:
            if (typeof s === 'string' && s) {
              let at = 0, match;
              for (lineEnding.lastIndex = 0; (match = lineEnding.exec(s)) !== null;) {
                this._insertString(s.slice(at, match.index));
                at = lineEnding.lastIndex;
                this._line();
                lineEnding.lastIndex = at;
              }
              this._insertString(s.slice(at));
            }
        }
      }
    }
    #lineStream;
    [Symbol.asyncIterator]() {
      if (this.#lineStream) return this.#lineStream;
      const events = EventEmitter.on(this, 'line', { close: ['close'], highWaterMark: 1024 });
      return this.#lineStream = { __proto__: events, next: () => events.next().then(result => result.done ? result : { value: result.value[0], done: false }) };
    }
    [Symbol.dispose]() { this.close(); }
  }
  class ReadlineInterface extends Interface {
    constructor(input, output, completer, terminal) {
      // The legacy completer takes a callback, so a function of another length gives its result at once.
      if (input?.input && typeof input.completer === 'function' && input.completer.length !== 2) { const { completer } = input; input.completer = (v, callback) => callback(null, completer(v)); }
      else if (typeof completer === 'function' && completer.length !== 2) { const plain = completer; completer = (v, callback) => callback(null, plain(v)); }
      super(input, output, completer, terminal);
    }
    question(query, options, callback) {
      callback = typeof options === 'function' ? options : callback;
      const signal = options !== null && typeof options === 'object' ? options.signal : undefined;
      if (signal) {
        if (signal.aborted) return;
        const onAbort = () => this[kQuestionCancel](), done = callback;
        signal.addEventListener('abort', onAbort);
        callback = answer => { signal.removeEventListener('abort', onAbort); return done?.(answer); };
      }
      if (typeof callback === 'function') this[kQuestion](query, callback);
    }
    _tabComplete(again) {
      this.pause();
      this.completer(this.line.slice(0, this.cursor), (error, value) => {
        this.resume();
        if (error) return this._writeToOutput(`Tab completion error: ${inspect(error)}`);
        this._tabCompleter(again, value);
      });
    }
  }
  ReadlineInterface.prototype.question[Symbol.for('nodejs.util.promisify.custom')] = function question(query, options) {
    const signal = options !== null && typeof options === 'object' ? options.signal : undefined;
    if (signal?.aborted) return Promise.reject(abortError(undefined, signal.reason));
    return new Promise((resolve, reject) => {
      let callback = resolve;
      if (signal) {
        const onAbort = () => reject(abortError(undefined, signal.reason));
        signal.addEventListener('abort', onAbort);
        callback = answer => { signal.removeEventListener('abort', onAbort); resolve(answer); };
      }
      this.question(query, options, callback);
    });
  };
  class PromiseInterface extends Interface {
    question(query, options = {}) {
      return new Promise((resolve, reject) => {
        let callback = resolve;
        const signal = options?.signal;
        if (signal) {
          if (signal.aborted) return reject(abortError(undefined, signal.reason));
          const onAbort = () => { this[kQuestionCancel](); reject(abortError(undefined, signal.reason)); };
          signal.addEventListener('abort', onAbort);
          callback = answer => { signal.removeEventListener('abort', onAbort); resolve(answer); };
        }
        this[kQuestion](query, callback, reject);
      });
    }
  }
  const terminal = (stream, data, callback) => { if (stream == null || !data) { if (typeof callback === 'function') globalThis.process.nextTick(callback, null); return true; } return stream.write(data, callback); };
  class Readline {
    #stream; #auto; #todo = [];
    constructor(stream, { autoCommit = false } = {}) { this.#stream = stream; this.#auto = autoCommit; }
    #add(data) { if (this.#auto) this.#stream.write(data); else this.#todo.push(data); return this; }
    clearLine(direction) { return this.#add(codes.clearLine(direction)); }
    clearScreenDown() { return this.#add('\x1b[0J'); }
    cursorTo(x, y) { return this.#add(codes.cursorTo(x, y)); }
    moveCursor(dx, dy) { return dx || dy ? this.#add(codes.moveCursor(dx, dy)) : this; }
    commit() { const data = this.#todo.splice(0).join(''); return new Promise(resolve => this.#stream.write(data, () => resolve())); }
    rollback() { this.#todo = []; return this; }
  }
  const readline = {
    Interface: new Proxy(ReadlineInterface, { apply: (target, self, args) => new target(...args) }), createInterface: function createInterface(input, output, completer, terminal) { return new ReadlineInterface(input, output, completer, terminal); },
    clearLine: (stream, direction, callback) => terminal(stream, codes.clearLine(direction), callback),
    clearScreenDown: (stream, callback) => terminal(stream, '\x1b[0J', callback),
    cursorTo: (stream, x, y, callback) => { if (typeof y === 'function') { callback = y; y = undefined; } return terminal(stream, codes.cursorTo(x, y), callback); },
    moveCursor: (stream, dx, dy, callback) => terminal(stream, codes.moveCursor(dx, dy), callback),
    emitKeypressEvents,
    promises: { Interface: PromiseInterface, Readline, createInterface: function createInterface(input, output, completer, terminal) { return new PromiseInterface(input, output, completer, terminal); } },
  };

  const hashes = ['md5', 'ripemd160', 'sha1', 'sha224', 'sha256', 'sha3-224', 'sha3-256', 'sha3-384', 'sha3-512', 'sha384', 'sha512', 'sha512-256', 'shake128', 'shake256'];
  let shakeWarned = false;
  // The output length of a hash: any length for SHAKE, and only the digest size for other hashes.
  const outputLength = (name, o, invalid) => {
    const length = o?.outputLength;
    if (length !== undefined) uint32(length, 'options.outputLength');
    if (!name.startsWith('shake')) { if (length !== undefined && length !== output(codec.digest(name, new Uint8Array(0), null)).length) invalid(length); return undefined; }
    if (length === undefined && !shakeWarned) { shakeWarned = true; globalThis.process?.emitWarning?.('Creating SHAKE128/256 digests without an explicit options.outputLength is deprecated.', 'DeprecationWarning', 'DEP0198'); }
    return length ?? (name === 'shake128' ? 16 : 32);
  };
  const digest = algorithm => {
    const lower = String(algorithm).toLowerCase().replace(/^rsa-/, ''), name = hashes.includes(lower) ? lower : lower === 'ripemd' || lower === 'rmd160' ? 'ripemd160' : lower.replace('-', '');
    if (!hashes.includes(name)) throw new Error('Digest method not supported');
    return name;
  };
  const handles = new FinalizationRegistry(id => { try { sync('hash.free', id); } catch {} }), aeads = new FinalizationRegistry(id => { try { sync('aead.free', id); } catch {} });
  class Hash extends stream.Transform {
    #algorithm; #secret; #chunks = []; #size = 0; #id = null; #done = false; #flushed = null;
    constructor(algorithm, options, secret = null, state) {
      if (typeof algorithm !== 'string') throw typeError('algorithm', 'of type string', algorithm);
      super();
      this.#algorithm = digest(algorithm); this.#secret = secret;
      const length = secret ? undefined : outputLength(this.#algorithm, options, () => fail('ERR_OSSL_EVP_NOT_XOF_OR_INVALID_LENGTH', 'error:030000B2:digital envelope routines::not XOF or invalid length'));
      if (state) { this.#chunks = [...state.chunks]; this.#size = state.size; if (state.id !== null) { this.#id = sync('hash.copy', state.id, null, length); handles.register(this, this.#id, this); } }
      // SHAKE always hashes natively, with its output length.
      if (length !== undefined && this.#id === null) { this.#id = sync('hash.new', this.#algorithm, null, length); handles.register(this, this.#id, this); }
    }
    _transform(chunk, encoding, callback) { this.update(chunk, encoding); callback(); }
    // As in Node.js, one digest() after the stream end gives the digest again.
    _flush(callback) { callback(null, this.#flushed = this.digest()); }
    update(data, encoding) {
      if (this.#done) throw Object.assign(new Error('Digest already called'), { code: 'ERR_CRYPTO_HASH_FINALIZED' });
      // Copy views before digest(): callers can mutate their bytes. String bytes are already private.
      data = typeof data === 'string' ? input(data, encoding) : Buffer.from(input(data, encoding));
      this.#chunks.push(data); this.#size += data.length;
      if (this.#size >= 65536) {
        if (this.#id === null) { this.#id = sync('hash.new', this.#algorithm, this.#secret); handles.register(this, this.#id, this); }
        sync('hash.update', this.#id, Buffer.concat(this.#chunks)); this.#chunks = []; this.#size = 0;
      }
      return this;
    }
    digest(encoding) {
      if (this.#flushed) { const result = this.#flushed; this.#flushed = null; return encoded(result, encoding); }
      if (this.#done) throw Object.assign(new Error('Digest already called'), { code: 'ERR_CRYPTO_HASH_FINALIZED' });
      this.#done = true;
      const data = this.#chunks.length === 1 ? this.#chunks[0] : Buffer.concat(this.#chunks);
      this.#chunks = [];
      let result;
      if (this.#id === null) result = codec.digest(this.#algorithm, data, this.#secret);
      else { if (data.length) sync('hash.update', this.#id, data); result = sync('hash.digest', this.#id); handles.unregister(this); }
      return encoded(output(result), encoding);
    }
    copy(options) { if (this.#done || this.#secret) throw Object.assign(new Error('Digest already called'), { code: 'ERR_CRYPTO_HASH_FINALIZED' }); return new Hash(this.#algorithm, options, null, { chunks: this.#chunks, size: this.#size, id: this.#id }); }
  }
  const invalidTag = length => Object.assign(new TypeError(`Invalid authentication tag length: ${length}`), { code: 'ERR_CRYPTO_INVALID_AUTH_TAG' });
  const invalidState = name => Object.assign(new Error(`Invalid state for operation ${name}`), { code: 'ERR_CRYPTO_INVALID_STATE' });
  // The mode and key size of a cipher name.
  // The AES OIDs of NIST end with 1, 2, 3, 4 or 6 for these modes, plus 20 for 192 bits or 40 for 256 bits.
  const aesModes = ['ecb', 'cbc', 'ofb', 'cfb', , 'gcm'];
  const cipherOf = name => {
    const id = /^2\.16\.840\.1\.101\.3\.4\.1\.(\d+)$/.exec(name);
    if (id && aesModes[id[1] % 20 - 1] && id[1] < 60) name = `aes-${128 + 64 * Math.floor(id[1] / 20)}-${aesModes[id[1] % 20 - 1]}`;
    const match = /^(?:aes-(128|192|256)-(cbc|ctr|ecb|cfb|cfb8|ofb|gcm)|aes(128|192|256)|id-aes(128|192|256)-(gcm)|(chacha20-poly1305))$/i.exec(name);
    return match && [(match[2] ?? match[5] ?? match[6] ?? 'cbc').toLowerCase(), Number(match[1] ?? match[3] ?? match[4] ?? 256) / 8];
  };
  const tagLengths = length => length === 4 || length === 8 || (length >= 12 && length <= 16);
  class Cipher extends stream.Transform {
    #decrypt; #key; #iv; #mode; #aad = new Uint8Array(0); #tag = null; #tagLength = 16; #done = false; #size = 0; #decoder = null; #encoding; #rest = Buffer.alloc(0); #padding = true; #counter; #mask = null; #id = null;
    constructor(decrypt, algorithm, key, iv, options) {
      super();
      const found = cipherOf(algorithm) ?? fail('ERR_CRYPTO_UNKNOWN_CIPHER', 'Unknown cipher');
      this.#decrypt = decrypt; this.#key = secret(key); this.#mode = found[0];
      if (this.#key.length !== found[1]) throw Object.assign(new RangeError('Invalid key length'), { code: 'ERR_CRYPTO_INVALID_KEYLEN' });
      const mode = this.#mode;
      this.#iv = iv === null && mode === 'ecb' ? Buffer.alloc(0) : input(iv, undefined, true);
      if (mode === 'gcm' ? !this.#iv.length || this.#iv.length > 128 : this.#iv.length !== (mode === 'ecb' ? 0 : mode === 'chacha20-poly1305' ? 12 : 16)) throw Object.assign(new TypeError('Invalid initialization vector'), { code: 'ERR_CRYPTO_INVALID_IV' });
      const length = options?.authTagLength;
      if (length !== undefined && !(Number.isInteger(length) && (decrypt ? length === 16 : mode === 'chacha20-poly1305' ? length >= 1 && length <= 16 : tagLengths(length)))) throw invalidTag(length);
      this.#tagLength = length ?? 16;
      if (mode === 'ecb') this.#iv = Buffer.alloc(16);
      // CFB and OFB keep the register and the keystream block.
      else if (mode === 'cfb' || mode === 'cfb8' || mode === 'ofb') this.#iv = Buffer.concat([this.#iv, Buffer.alloc(16)]);
      else if (mode === 'gcm') {
        // GCM encrypts with AES-CTR from J0 + 1 in the last 32 bits. J0 of an IV that is not 12 bytes is the GHASH of the IV.
        const h = call('web.crypto.aes', 'ctr', this.#key, new Uint8Array(16), new Uint8Array(16), false, 0, 128);
        let j0 = Buffer.concat([this.#iv, Buffer.of(0, 0, 0, 1)]);
        if (this.#iv.length !== 12) { const id = sync('aead.new', 'gcm', h, new Uint8Array(16), new Uint8Array(0)); sync('aead.update', id, this.#iv, false); j0 = output(sync('aead.final', id, null)); }
        this.#mask = [h, call('web.crypto.aes', 'ctr', this.#key, j0, new Uint8Array(16), false, 0, 32)];
        this.#counter = Buffer.from(j0); this.#counter.writeUInt32BE((j0.readUInt32BE(12) + 1) >>> 0, 12);
      } else this.#counter = this.#iv;
    }
    _transform(chunk, encoding, callback) { callback(null, this.update(chunk, encoding)); }
    _flush(callback) { try { callback(null, this.final()); } catch (error) { callback(error); } }
    // As in Node.js, the output encoding can't change once text came out.
    #text(data, encoding) {
      if (!encoding || encoding === 'buffer') return data;
      if (encoding !== this.#encoding) {
        const decoder = new StringDecoder(encoding);
        this.#decoder ??= decoder;
        if (decoder.encoding !== this.#decoder.encoding) fail('ERR_INVALID_ARG_VALUE', `The argument 'outputEncoding' cannot be changed from '${this.#decoder.encoding}'. Received ${inspect(encoding)}`, TypeError);
        this.#encoding = encoding;
      }
      return this.#decoder.write(data);
    }
    get #aead() { return this.#mode === 'gcm' || this.#mode === 'chacha20-poly1305'; }
    get #block() { return this.#mode === 'cbc' || this.#mode === 'ecb'; }
    // The native tag state starts with the first data, as the AAD can't change after it.
    get #state() {
      if (this.#id === null) {
        this.#id = sync('aead.new', this.#mode, ...this.#mask ?? [this.#key, this.#iv], this.#aad);
        aeads.register(this, this.#id, this);
      }
      return this.#id;
    }
    update(data, inputEncoding, outputEncoding) {
      if (this.#done) throw Object.assign(new Error('Unsupported state'), { code: 'ERR_CRYPTO_INVALID_STATE' });
      let bytes = input(data, inputEncoding), out;
      if (this.#block) {
        // A decipher keeps the last block for final(), which removes the padding.
        const length = this.#rest.length + bytes.length, end = Math.max(0, length - (length % 16 || (this.#decrypt && this.#padding ? 16 : 0)));
        if (end) {
          const head = end - this.#rest.length;
          out = output(call('web.crypto.aes', this.#mode, this.#key, this.#iv, head === bytes.length ? bytes : bytes.subarray(0, head), this.#decrypt, false, null, this.#rest.length ? this.#rest : null));
          if (this.#mode === 'cbc') this.#iv = Buffer.from((this.#decrypt ? (head >= 16 ? bytes.subarray(head - 16, head) : Buffer.concat([this.#rest, bytes]).subarray(end - 16, end)) : out.subarray(end - 16, end)));
          this.#rest = Buffer.from(bytes.subarray(head));
        } else { out = Buffer.alloc(0); this.#rest = Buffer.concat([this.#rest, bytes]); }
      } else if (this.#mode === 'chacha20-poly1305') out = output(sync('aead.update', this.#state, bytes, this.#decrypt));
      else if (this.#mode === 'ctr' || this.#mode === 'gcm') {
        out = output(call('web.crypto.aes', 'ctr', this.#key, this.#counter, bytes, false, this.#size, this.#mode === 'gcm' ? 32 : 128));
        if (this.#aead) sync('aead.update', this.#state, this.#decrypt ? bytes : out, false);
        this.#size += bytes.length;
      } else {
        const result = output(call('web.crypto.aes.stream', this.#mode, this.#key, this.#iv, this.#size, bytes, this.#decrypt));
        out = result.subarray(0, -32); this.#iv = result.subarray(-32); this.#size += bytes.length;
      }
      return this.#text(out, outputEncoding);
    }
    final(outputEncoding) {
      if (this.#done) throw Object.assign(new Error('Unsupported state'), { code: 'ERR_CRYPTO_INVALID_STATE' });
      this.#done = true;
      let out = Buffer.alloc(0);
      if (this.#block) {
        try { out = output(call('web.crypto.aes', this.#mode, this.#key, this.#iv, this.#rest, this.#decrypt, this.#padding)); }
        catch (error) { error.message === 'bad decrypt' ? fail('ERR_OSSL_BAD_DECRYPT', 'error:1C800064:Provider routines::bad decrypt') : fail('ERR_OSSL_WRONG_FINAL_BLOCK_LENGTH', 'error:1C80006B:Provider routines::wrong final block length'); }
        this.#rest = Buffer.alloc(0);
      } else if (this.#aead) {
        if (this.#decrypt && !this.#tag) throw new Error('Unsupported state or unable to authenticate data');
        const id = this.#state;
        this.#id = null; aeads.unregister(this);
        if (!this.#decrypt) this.#tag = output(sync('aead.final', id, null));
        else try { sync('aead.final', id, this.#tag); } catch { throw new Error('Unsupported state or unable to authenticate data'); }
      }
      return outputEncoding && outputEncoding !== 'buffer' ? this.#text(out, outputEncoding) + (this.#decoder?.end() ?? '') : out;
    }
    setAAD(data) { if (!this.#aead || this.#id !== null || this.#done) throw invalidState('setAAD'); this.#aad = input(data, undefined, true); return this; }
    getAuthTag() { if (this.#decrypt || !this.#tag) throw invalidState('getAuthTag'); return Buffer.from(this.#tag.subarray(0, this.#tagLength)); }
    setAuthTag(tag) {
      if (!this.#decrypt || !this.#aead || this.#tag || this.#done) throw invalidState('setAuthTag');
      tag = input(tag);
      if (tag.length !== this.#tagLength) throw invalidTag(tag.length);
      this.#tag = Buffer.from(tag);
      return this;
    }
    setAutoPadding(padding = true) { if (this.#done) throw invalidState('setAutoPadding'); this.#padding = !!padding; return this; }
  }
  // OpenSSL errors also have the library and the reason of their message.
  const fail = (code, message, Type = Error) => { const [, library, reason] = /^error:\w+:([^:]*):[^:]*:(.*)$/.exec(message) ?? []; throw Object.assign(new Type(message), library ? { library, reason, code } : { code }); };
  const unsupported = () => fail('ERR_OSSL_UNSUPPORTED', 'error:1E08010C:DECODER routines::unsupported');
  const der = (bytes, at = 0) => {
    let length = bytes[at + 1], start = at + 2;
    if (length > 127) { const count = length & 127; length = 0; for (let i = 0; i < count; i++) length = length * 256 + bytes[start++]; }
    if (!(start + length <= bytes.length)) unsupported();
    return [bytes[at], bytes.subarray(start, start + length), start + length];
  };
  const items = bytes => { const list = []; for (let at = 0; at < bytes.length;) { const [tag, value, next] = der(bytes, at); list.push([tag, value]); at = next; } return list; };
  const tlv = (tag, ...parts) => { const n = parts.reduce((sum, part) => sum + part.length, 0); return Buffer.concat([Buffer.from([tag, ...(n < 128 ? [n] : n < 256 ? [129, n] : n < 65536 ? [130, n >> 8, n & 255] : [131, n >> 16, n >> 8 & 255, n & 255])]), ...parts]); };
  const trim = value => { let i = 0; while (i < value.length - 1 && !value[i]) i++; return value.subarray(i); };
  const pad = (value, size) => value.length < size ? Buffer.concat([Buffer.alloc(size - value.length), value]) : value;
  const int = value => { value = trim(value); return tlv(2, ...(value[0] > 127 ? [Buffer.of(0)] : []), value); };
  const oid = hex => tlv(6, Buffer.from(hex, 'hex'));
  const kinds = { rsa: '2a864886f70d010101', 'rsa-pss': '2a864886f70d01010a', ec: '2a8648ce3d0201', ed25519: '2b6570', x25519: '2b656e', dh: '2a864886f70d010301' }, curves = { 'P-256': ['2a8648ce3d030107', 'prime256v1', 32], 'P-384': ['2b81040022', 'secp384r1', 48], 'P-521': ['2b81040023', 'secp521r1', 66] };
  const hashIds = { sha1: '2b0e03021a', sha224: '608648016503040204', sha256: '608648016503040201', sha384: '608648016503040202', sha512: '608648016503040203', md5: '2a864886f70d0205', ripemd160: '2b24030201', 'sha512-256': '608648016503040206', 'sha3-224': '608648016503040207', 'sha3-256': '608648016503040208', 'sha3-384': '608648016503040209', 'sha3-512': '60864801650304020a' }, mgf1Id = '2a864886f70d010108';
  const kindOf = id => Object.keys(kinds).find(kind => kinds[kind] === id) ?? unsupported();
  const curveOf = name => Object.keys(curves).find(curve => curve === name || curves[curve][1] === name || curves[curve][0] === name || (curve === 'P-256' && name === 'secp256r1'));
  const point = data => { const size = curves[data.curve]?.[2]; if (!size || data.x.length !== 1 + 2 * size || data.x[0] !== 4 || (data.d && data.d.length !== size)) unsupported(); return data; };
  const rsaKey = (bytes, type, kind = 'rsa', pss) => { const [n, e, d, p, q, dp, dq, qi] = items(der(bytes)[1]).slice(type === 'private' ? 1 : 0).map(([, value]) => trim(value)); if (!e || (type === 'private' && !qi)) unsupported(); return { type, kind, n, e, ...(type === 'private' ? { d, p, q, dp, dq, qi } : {}), ...(pss ? { pss } : {}) }; };
  // The RSASSA-PSS-params of RFC 4055, with its defaults: SHA-1, MGF1 with SHA-1 and a 20-byte salt.
  const pssOf = parameter => {
    if (!parameter) return;
    const pss = { hash: 'sha1', mgf1: 'sha1', salt: 20 }, hash = value => { const id = items(value)[0][1].toString('hex'); return Object.keys(hashIds).find(name => hashIds[name] === id) ?? unsupported(); };
    for (const [tag, value] of items(parameter[1])) {
      const [[, inner]] = items(value);
      if (tag === 0xa0) pss.hash = hash(inner);
      else if (tag === 0xa1) { const [[, id], [, params]] = items(inner); if (id.toString('hex') !== mgf1Id) unsupported(); pss.mgf1 = hash(params); }
      // OpenSSL drops the parameters when the salt length is negative.
      else if (tag === 0xa2) { if (inner[0] & 0x80) return; pss.salt = inner.reduce((sum, byte) => sum * 256 + byte, 0); }
    }
    return pss;
  };
  const pssParams = ({ hash, mgf1, salt }) => tlv(0x30, ...(hash !== 'sha1' ? [tlv(0xa0, tlv(0x30, oid(hashIds[hash]), Buffer.of(5, 0)))] : []), ...(mgf1 !== 'sha1' ? [tlv(0xa1, tlv(0x30, oid(mgf1Id), tlv(0x30, oid(hashIds[mgf1]), Buffer.of(5, 0))))] : []), ...(salt !== 20 ? [tlv(0xa2, int(Buffer.of(salt >> 24, salt >> 16, salt >> 8, salt)))] : []));
  const ecKey = (bytes, curve) => {
    const list = items(der(bytes)[1]), params = list.find(([tag]) => tag === 0xa0), x = list.find(([tag]) => tag === 0xa1);
    if (params) curve = curveOf(der(params[1])[1].toString('hex'));
    const d = pad(list[1][1], curves[curve]?.[2]);
    return point({ type: 'private', kind: 'ec', curve, x: x ? der(x[1])[1].subarray(1) : output(call('web.crypto.generate', curve, d).public), d });
  };
  const spki = bytes => {
    const [[, algorithm], [, bits]] = items(der(bytes)[1]), [[, id], parameter] = items(algorithm), x = bits.subarray(1), kind = kindOf(id.toString('hex'));
    if (kind.startsWith('rsa')) return rsaKey(x, 'public', kind, kind === 'rsa-pss' ? pssOf(parameter) : undefined);
    if (kind === 'ec') { const curve = curveOf(parameter?.[1].toString('hex')); return point({ type: 'public', kind, curve, x: x[0] === 2 || x[0] === 3 ? output(call('web.crypto.point', curve, x)) : x }); }
    if (kind === 'dh') { const [[, prime], [, generator]] = items(parameter[1]); return { type: 'public', kind, prime: trim(prime), generator: trim(generator), x: trim(der(x)[1]) }; }
    return x.length === 32 ? { type: 'public', kind, x } : unsupported();
  };
  const pkcs8 = bytes => {
    const [, [, algorithm], [, key], ...rest] = items(der(bytes)[1]), [[, id], parameter] = items(algorithm), kind = kindOf(id.toString('hex'));
    if (kind.startsWith('rsa')) return rsaKey(key, 'private', kind, kind === 'rsa-pss' ? pssOf(parameter) : undefined);
    if (kind === 'ec') return ecKey(key, curveOf(parameter?.[1].toString('hex')));
    if (kind === 'dh') { const [[, prime], [, generator]] = items(parameter[1]), d = trim(der(key)[1]); return { type: 'private', kind, prime: trim(prime), generator: trim(generator), d, x: modpow(generator, d, prime) }; }
    const d = der(key)[1], x = rest.find(([tag]) => tag === 0x81)?.[1].subarray(1);
    if (d.length !== 32) unsupported();
    return { type: 'private', kind, d, x: x ?? output(call('web.crypto.generate', kind, d).public) };
  };
  const algorithmId = data => tlv(0x30, oid(kinds[data.kind]), ...(data.kind === 'rsa' ? [Buffer.of(5, 0)] : data.kind === 'ec' ? [oid(curves[data.curve][0])] : data.kind === 'dh' ? [tlv(0x30, int(data.prime), int(data.generator))] : data.pss ? [pssParams(data.pss)] : []));
  const rsaDer = (data, type) => tlv(0x30, ...(type === 'private' ? [Buffer.of(0), data.n, data.e, data.d, data.p, data.q, data.dp, data.dq, data.qi] : [data.n, data.e]).map(int));
  const sec1 = (data, named) => tlv(0x30, int(Buffer.of(1)), tlv(4, data.d), ...(named ? [tlv(0xa0, oid(curves[data.curve][0]))] : []), tlv(0xa1, tlv(3, Buffer.of(0), data.x)));
  const encode = (data, type) => type === 'pkcs1' ? rsaDer(data, data.type) : type === 'sec1' ? sec1(data, true)
    : type === 'spki' ? tlv(0x30, algorithmId(data), tlv(3, Buffer.of(0), data.kind.startsWith('rsa') ? rsaDer(data, 'public') : data.kind === 'dh' ? int(data.x) : data.x))
    : tlv(0x30, int(Buffer.of(0)), algorithmId(data), tlv(4, data.kind.startsWith('rsa') ? rsaDer(data, 'private') : data.kind === 'ec' ? sec1(data, false) : data.kind === 'dh' ? int(data.d) : tlv(4, data.d)));
  const jwk = data => {
    const field = value => Buffer.from(value).toString('base64url'), d = data.d ? { d: field(data.d) } : {};
    if (data.type === 'secret') return { kty: 'oct', k: field(data.key) };
    if (data.kind === 'ec') { const size = curves[data.curve][2]; return { kty: 'EC', x: field(data.x.subarray(1, 1 + size)), y: field(data.x.subarray(1 + size)), crv: data.curve, ...d }; }
    if (data.kind === 'ed25519' || data.kind === 'x25519') return { crv: data.kind === 'ed25519' ? 'Ed25519' : 'X25519', ...d, x: field(data.x), kty: 'OKP' };
    if (data.kind !== 'rsa') fail('ERR_CRYPTO_JWK_UNSUPPORTED_KEY_TYPE', 'Unsupported JWK Key Type.');
    return Object.fromEntries([['kty', 'RSA'], ...['n', 'e', 'd', 'p', 'q', 'dp', 'dq', 'qi'].filter(name => data[name]).map(name => [name, field(data[name])])]);
  };
  const fromJwk = (value, want) => {
    const kty = value.kty, invalid = (message = `Invalid JWK ${kty} key`) => fail('ERR_CRYPTO_INVALID_JWK', message, TypeError);
    const field = name => typeof value[name] === 'string' ? Buffer.from(value[name], 'base64url') : invalid();
    if (typeof kty !== 'string') invalid('Invalid JWK format');
    if (kty !== 'RSA' && kty !== 'EC' && kty !== 'OKP') invalid(`${kty} is not a supported JWK key type`);
    const type = value.d === undefined ? 'public' : 'private';
    if (want === 'private' && type === 'public') invalid('JWK does not contain private key material');
    if (kty === 'RSA') {
      if (type === 'public') return { type, kind: 'rsa', n: trim(field('n')), e: trim(field('e')) };
      const data = { type, kind: 'rsa', ...Object.fromEntries(['n', 'e', 'd', 'p', 'q', 'dp', 'dq', 'qi'].map(name => [name, trim(field(name))])) };
      if (bigOf(data.n) !== bigOf(data.p) * bigOf(data.q)) invalid();
      return data;
    }
    // The public key must be valid and, for a private key, match the private key.
    const derived = (curve, d) => { try { return output(call('web.crypto.generate', curve, d).public); } catch { invalid(); } };
    if (kty === 'EC') {
      // As in Node.js, coordinates may have fewer or more leading zeros.
      const curve = curveOf(value.crv) ?? fail('ERR_CRYPTO_INVALID_CURVE', 'Invalid EC curve name', TypeError), size = curves[curve][2];
      const number = name => { const bytes = trim(field(name)); return bytes.length > size ? invalid() : pad(bytes, size); };
      const point = Buffer.concat([Buffer.of(4), number('x'), number('y')]);
      try { call('web.crypto.point', curve, point); } catch { invalid(); }
      if (type === 'public') return { type, kind: 'ec', curve, x: point };
      const d = number('d');
      if (!derived(curve, d).equals(point)) invalid();
      return { type, kind: 'ec', curve, x: point, d };
    }
    if (value.crv !== 'Ed25519' && value.crv !== 'X25519') invalid();
    const x = field('x'), kind = value.crv.toLowerCase();
    if (x.length !== 32) invalid();
    if (type === 'public') return { type, kind, x };
    const d = field('d');
    if (d.length !== 32 || !derived(kind, d).equals(x)) invalid();
    return { type, kind, x, d };
  };
  // Encrypted keys: PKCS #8 with PBES2, PBKDF2 and AES, and the PEM encryption of OpenSSL (DEK-Info) for PKCS #1 and SEC1.
  const prfIds = { '2a864886f70d0207': 'sha1', '2a864886f70d0208': 'sha224', '2a864886f70d0209': 'sha256', '2a864886f70d020a': 'sha384', '2a864886f70d020b': 'sha512' };
  const pbes2Id = '2a864886f70d01050d', pbkdf2Id = '2a864886f70d01050c', aesPrefix = '6086480165030401';
  const keyCipher = name => {
    const [mode, size] = cipherOf(String(name)) ?? fail('ERR_CRYPTO_UNKNOWN_CIPHER', 'Unknown cipher');
    if (!(aesModes.indexOf(mode) in [0, 1, 2, 3])) fail('ERR_OSSL_EVP_CIPHER_PARAMETER_ERROR', 'error:0300007A:digital envelope routines::cipher parameter error');
    return [`aes-${size * 8}-${mode}`, mode, size];
  };
  const crypt = (decrypt, cipher, key, iv, data) => {
    const engine = new Cipher(decrypt, cipher, key, iv);
    try { return Buffer.concat([engine.update(data), engine.final()]); } catch (error) { if (error.code !== 'ERR_OSSL_WRONG_FINAL_BLOCK_LENGTH') throw error; fail('ERR_OSSL_BAD_DECRYPT', 'error:1C800064:Provider routines::bad decrypt'); }
  };
  // EVP_BytesToKey of OpenSSL with MD5, one round and the first 8 bytes of the IV as salt.
  const bytesToKey = (password, salt, size) => { let key = Buffer.alloc(0), block = Buffer.alloc(0); while (key.length < size) key = Buffer.concat([key, block = hashOf('md5', Buffer.concat([block, password, salt]))]); return key.subarray(0, size); };
  const pbes2 = (bytes, password) => {
    const [[, algorithm], [, data]] = items(der(bytes)[1]), [[, id], [, params]] = items(algorithm);
    if (id.toString('hex') !== pbes2Id) unsupported();
    const [[, kdf], [, scheme]] = items(params), [[, kdfId], [, kdfParams]] = items(kdf), [[, cipherId], iv] = items(scheme), [[, salt], [, count], ...rest] = items(kdfParams);
    const hex = cipherId.toString('hex'), prf = rest.find(([tag]) => tag === 0x30), hash = prf ? prfIds[items(prf[1])[0][1].toString('hex')] : 'sha1';
    if (kdfId.toString('hex') !== pbkdf2Id || hex.length !== 18 || !hex.startsWith(aesPrefix) || !hash) unsupported();
    const [cipher, mode, size] = keyCipher('2.16.840.1.101.3.4.1.' + cipherId.at(-1));
    return crypt(true, cipher, output(sync('pbkdf2', password, salt, count.reduce((sum, byte) => sum * 256 + byte, 0), size, hash)), mode === 'ecb' ? null : iv?.[1], data);
  };
  const encrypt = (bytes, type, o) => {
    const [cipher, mode, size] = keyCipher(o.cipher), password = Buffer.from(input(o.passphrase)), iv = mode === 'ecb' ? null : fill(Buffer.alloc(16));
    if (type !== 'pkcs8') return iv ? [crypt(false, cipher, bytesToKey(password, iv.subarray(0, 8), size), iv, bytes), `Proc-Type: 4,ENCRYPTED\nDEK-Info: ${cipher.toUpperCase()},${iv.toString('hex').toUpperCase()}\n\n`] : fail('ERR_OSSL_PEM_UNSUPPORTED_CIPHER', 'error:04800071:PEM routines::unsupported cipher');
    const salt = fill(Buffer.alloc(16)), key = output(sync('pbkdf2', password, salt, 2048, size, 'sha256'));
    const kdf = tlv(0x30, oid(pbkdf2Id), tlv(0x30, tlv(4, salt), int(Buffer.of(8, 0)), tlv(0x30, oid(Object.keys(prfIds)[2]), Buffer.of(5, 0))));
    const scheme = tlv(0x30, oid(aesPrefix + ((size - 16) * 2.5 + aesModes.indexOf(mode) + 1).toString(16).padStart(2, '0')), iv ? tlv(4, iv) : Buffer.of(5, 0));
    return [tlv(0x30, tlv(0x30, oid(pbes2Id), tlv(0x30, kdf, scheme)), tlv(4, crypt(false, cipher, key, iv, bytes))), ''];
  };
  const publicOf = ({ d, p, q, dp, dq, qi, ...data }) => ({ ...data, type: 'public' });
  const keys = new WeakMap(), token = Symbol();
  class KeyObject {
    static from(key) {
      if (!cryptoKey(key)) throw typeError('key', 'an instance of CryptoKey', key);
      const data = cryptoKey(key), { name, namedCurve } = data.algorithm;
      const d = data.private && Buffer.from(data.private), x = data.public && Buffer.from(data.public);
      return wrap(data.type === 'secret' ? { type: 'secret', key: d } : name.startsWith('RSA') ? rsaKey(d ?? x, data.type) : namedCurve ? { type: data.type, kind: 'ec', curve: namedCurve, x, ...(d ? { d } : {}) } : { type: data.type, kind: name.toLowerCase(), x, ...(d ? { d } : {}) });
    }
    constructor(type, data) { if (type !== token && ['secret', 'public', 'private'].includes(type)) throw typeError('handle', 'of type object', data); if (type !== token) fail('ERR_INVALID_ARG_VALUE', `The argument 'type' is invalid. Received ${typeof type === 'string' ? `'${type}'` : type}`, TypeError); keys.set(this, data); }
    get [Symbol.toStringTag]() { return 'KeyObject'; }
    get type() { return slots(this).type; }
    toCryptoKey(algorithm, extractable, usages) {
      const data = slots(this), format = data.type === 'secret' ? 'raw' : data.type === 'public' ? 'spki' : 'pkcs8';
      return importKey(format, data.type === 'secret' ? data.key : encode(data, format), algorithm, extractable, usages);
    }
    equals(other) {
      const a = keys.get(this), b = keys.get(other) ?? fail('ERR_INVALID_ARG_TYPE', 'The "otherKeyObject" argument must be an instance of KeyObject', TypeError);
      return a.type === b.type && (a.type === 'secret' ? a.key.length === b.key.length && codec.equal(a.key, b.key) : encode(a, a.type === 'public' ? 'spki' : 'pkcs8').equals(encode(b, b.type === 'public' ? 'spki' : 'pkcs8')));
    }
    export(o) {
      const data = keys.get(this);
      if (data.type === 'secret') { if (o?.format !== undefined && o.format !== 'buffer' && o.format !== 'jwk') fail('ERR_INVALID_ARG_VALUE', `The property 'options.format' must be one of: undefined, 'buffer', 'jwk'. Received ${inspect(o.format)}`, TypeError); return o?.format === 'jwk' ? jwk(data) : Buffer.from(data.key); }
      if (o === null || typeof o !== 'object') fail('ERR_INVALID_ARG_TYPE', `The "options" argument must be of type object. Received ${o === null ? 'null' : typeof o === 'undefined' ? 'undefined' : `type ${typeof o}`}`, TypeError);
      if (o.format === 'jwk') { keyEncoding(data, o, 'options'); return jwk(data); }
      // The raw forms of EC, Ed25519 and X25519 keys.
      if (o.format === (data.type === 'public' ? 'raw-public' : 'raw-private') || (data.type === 'private' && o.format === 'raw-seed')) {
        if (o.format === 'raw-seed' || !['ec', 'ed25519', 'x25519'].includes(data.kind)) fail('ERR_CRYPTO_INCOMPATIBLE_KEY_OPTIONS', 'The selected key encoding is incompatible with the key type');
        if (data.type === 'private') return Buffer.from(data.kind === 'ec' ? pad(data.d, curves[data.curve][2]) : data.d);
        if (data.kind !== 'ec') return Buffer.from(data.x);
        if (o.type !== undefined && o.type !== 'compressed' && o.type !== 'uncompressed') fail('ERR_INVALID_ARG_VALUE', `The property 'options.type' must be one of: 'compressed', 'uncompressed'. Received ${inspect(o.type)}`, TypeError);
        return Buffer.from(pointOut(data.x, o.type, curves[data.curve][2]));
      }
      if (String(o.format).startsWith('raw-')) fail('ERR_INVALID_ARG_VALUE', `The property 'options.format' is invalid. Received ${inspect(o.format)}`, TypeError);
      keyEncoding(data, o, 'options');
      const encrypted = data.type === 'private' && o.cipher != null;
      let bytes = encode(data, o.type), headers = '', label = `${o.type === 'pkcs1' ? 'RSA ' : o.type === 'sec1' ? 'EC ' : ''}${data.type.toUpperCase()} KEY`;
      if (encrypted) { [bytes, headers] = encrypt(bytes, o.type, o); if (o.type === 'pkcs8') label = 'ENCRYPTED PRIVATE KEY'; }
      return o.format === 'der' ? bytes : `-----BEGIN ${label}-----\n${headers}${bytes.toString('base64').match(/.{1,64}/g).join('\n')}\n-----END ${label}-----\n`;
    }
  }
  // Checks the PEM, DER or JWK encoding of a key, in the order of Node.js.
  const keyEncoding = (data, o, prefix) => {
    const invalid = (name, value, reason = 'is invalid') => fail('ERR_INVALID_ARG_VALUE', `The property '${prefix}.${name}' ${reason}. Received ${inspect(value)}`, TypeError);
    const incompatible = message => fail('ERR_CRYPTO_INCOMPATIBLE_KEY_OPTIONS', `The selected key encoding ${message}.`);
    if (o.format === 'jwk') { if (data.type === 'private' && (o.cipher != null || o.passphrase !== undefined)) incompatible('jwk does not support encryption'); return; }
    if (o.format !== 'pem' && o.format !== 'der') invalid('format', o.format);
    if ((o.type === 'pkcs1' && data.kind !== 'rsa') || (o.type === 'sec1' && data.kind !== 'ec')) incompatible(`${o.type} can only be used for ${o.type === 'sec1' ? 'EC' : 'RSA'} keys`);
    if (!(data.type === 'public' ? ['spki', 'pkcs1'] : ['pkcs8', 'pkcs1', 'sec1']).includes(o.type)) invalid('type', o.type);
    if (data.type !== 'private') return;
    if (o.cipher != null) {
      if (typeof o.cipher !== 'string') invalid('cipher', o.cipher);
      if (o.format === 'der' && o.type !== 'pkcs8') incompatible(`${o.type} does not support encryption`);
      if (typeof o.passphrase !== 'string' && !ArrayBuffer.isView(o.passphrase) && !(o.passphrase instanceof ArrayBuffer)) invalid('passphrase', o.passphrase);
    } else if (o.passphrase !== undefined) invalid('cipher', o.cipher, 'is required when a passphrase is specified');
  };
  const wrap = data => new (data.type === 'secret' ? SecretKeyObject : data.type === 'public' ? PublicKeyObject : PrivateKeyObject)(token, data);
  // As in Node.js, the getters check that `this` is a key of their kind.
  const slots = (self, secret) => { const data = keys.get(self); return data && (secret === undefined || (data.type === 'secret') === secret) ? data : fail('ERR_INVALID_THIS', 'Value of "this" must be of type KeyObject', TypeError); };
  class SecretKeyObject extends KeyObject { get symmetricKeySize() { return slots(this, true).key.length; } }
  class AsymmetricKeyObject extends KeyObject {
    get asymmetricKeyType() { return slots(this, false).kind; }
    get asymmetricKeyDetails() {
      const data = slots(this, false);
      if (data.kind === 'ec') return { namedCurve: curves[data.curve][1] };
      if (data.kind.startsWith('rsa')) return { modulusLength: data.n.length * 8 - Math.clz32(data.n[0]) + 24, publicExponent: BigInt('0x' + data.e.toString('hex')), ...(data.pss ? { hashAlgorithm: data.pss.hash, mgf1HashAlgorithm: data.pss.mgf1, saltLength: data.pss.salt } : {}) };
      return {};
    }
  }
  class PublicKeyObject extends AsymmetricKeyObject {}
  class PrivateKeyObject extends AsymmetricKeyObject {}
  const load = (value, want, name = 'key') => {
    if (keys.has(value) || keys.has(value?.key)) {
      const data = keys.get(value.key ?? value);
      if (data.type === want || (want === 'public' && data.type === 'private')) return want === 'public' ? publicOf(data) : data;
      fail('ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE', `Invalid key object type ${data.type}, expected ${want === 'public' ? 'private or public' : want}.`, TypeError);
    }
    const opts = typeof value === 'string' || ArrayBuffer.isView(value) || value instanceof ArrayBuffer ? { key: value } : value ?? {}, format = opts.format ?? 'pem';
    let data;
    if (format === 'jwk') { if (typeof opts.key !== 'object' || opts.key === null) throw typeError(`${name}.key`, 'of type object', opts.key); data = fromJwk(opts.key, want); }
    else if (format === 'raw-public' || format === 'raw-private' || format === 'raw-seed') {
      if (!ArrayBuffer.isView(opts.key) && !(opts.key instanceof ArrayBuffer)) throw typeError(`${name}.key`, 'an instance of ArrayBuffer, Buffer, TypedArray, or DataView', opts.key);
      const kind = opts.asymmetricKeyType, bytes = Buffer.from(input(opts.key)), invalid = () => fail('ERR_INVALID_ARG_VALUE', 'Invalid key data', TypeError);
      if (typeof kind !== 'string') throw typeError(`${name}.asymmetricKeyType`, 'of type string', kind);
      if (want === 'private' && format === 'raw-seed') fail('ERR_CRYPTO_INCOMPATIBLE_KEY_OPTIONS', 'The selected key encoding is incompatible with the key type');
      if (!['rsa', 'rsa-pss', 'dsa', 'ec', 'ed25519', 'ed448', 'x25519', 'x448', 'dh', 'ml-dsa-44', 'ml-dsa-65', 'ml-dsa-87', 'ml-kem-512', 'ml-kem-768', 'ml-kem-1024'].includes(kind) && !kind.startsWith('slh-dsa-')) fail('ERR_INVALID_ARG_VALUE', `Invalid asymmetricKeyType: ${kind.split('\0')[0]}`, TypeError);
      // As with OpenSSL 3.0, which has no ML-DSA, ML-KEM or SLH-DSA.
      if (kind.startsWith('ml-') || kind.startsWith('slh-')) fail('ERR_INVALID_ARG_VALUE', 'Unsupported key type', TypeError);
      if (want === 'private' && format === 'raw-public') fail('ERR_INVALID_ARG_VALUE', `The property '${name}.format' is invalid. Received 'raw-public'`, TypeError);
      if (format === 'raw-seed' || !['ec', 'ed25519', 'x25519'].includes(kind)) fail('ERR_CRYPTO_INCOMPATIBLE_KEY_OPTIONS', 'The selected key encoding is incompatible with the key type');
      let curve = kind;
      if (kind === 'ec') {
        if (typeof opts.namedCurve !== 'string') throw typeError(`${name}.namedCurve`, 'of type string', opts.namedCurve);
        curve = curveOf(opts.namedCurve) ?? fail('ERR_CRYPTO_INVALID_CURVE', 'Invalid EC curve name', TypeError);
      }
      try {
        if (format === 'raw-public') data = kind === 'ec' ? { type: 'public', kind, curve, x: output(call('web.crypto.point', curve, bytes)) } : bytes.length === 32 ? { type: 'public', kind, x: bytes } : invalid();
        else if (bytes.length !== (kind === 'ec' ? curves[curve][2] : 32)) invalid();
        else data = { type: 'private', kind, ...(kind === 'ec' ? { curve } : {}), d: bytes, x: output(call('web.crypto.generate', curve, bytes).public) };
      } catch (error) { if (error.code) throw error; invalid(); }
    } else {
      if (typeof opts.key !== 'string' && !ArrayBuffer.isView(opts.key) && !(opts.key instanceof ArrayBuffer)) fail('ERR_INVALID_ARG_TYPE', `The "${name}.key" property must be of type string or an instance of ArrayBuffer, Buffer, TypedArray, or DataView.`, TypeError);
      let bytes = Buffer.from(input(opts.key, opts.encoding)), type = opts.type;
      // OpenSSL asks for a missing PEM passphrase, and Node.js cancels the prompt.
      const password = () => opts.passphrase != null ? Buffer.from(input(opts.passphrase)) : format === 'pem' ? fail('ERR_OSSL_CRYPTO_INTERRUPTED_OR_CANCELLED', 'error:07880109:common libcrypto routines::interrupted or cancelled') : fail('ERR_MISSING_PASSPHRASE', 'Passphrase required for encrypted key', TypeError);
      if (format === 'pem') {
        const text = bytes.toString('latin1'), match = /-----BEGIN ([A-Z0-9 ]+)-----([^]*?)-----END \1-----/.exec(text);
        type = { 'PUBLIC KEY': 'spki', 'RSA PUBLIC KEY': 'pkcs1-public', 'PRIVATE KEY': 'pkcs8', 'ENCRYPTED PRIVATE KEY': 'pkcs8', 'RSA PRIVATE KEY': 'pkcs1', 'EC PRIVATE KEY': 'sec1', CERTIFICATE: 'x509' }[match?.[1]] ?? unsupported();
        const body = match[2], blank = body.includes('Proc-Type:') ? body.search(/\r?\n\r?\n/) : -1, headers = blank < 0 ? '' : body.slice(0, blank), dek = /DEK-Info:\s*([\w-]+),([0-9A-Fa-f]+)/.exec(headers);
        bytes = Buffer.from(body.slice(Math.max(blank, 0)).replace(/\s+/g, ''), 'base64');
        if (match[1] === 'ENCRYPTED PRIVATE KEY') bytes = pbes2(bytes, password());
        else if (/Proc-Type:\s*4,ENCRYPTED/.test(headers)) {
          const [cipher, , size] = dek && cipherOf(dek[1]) ? keyCipher(dek[1]) : unsupported(), iv = Buffer.from(dek[2], 'hex');
          bytes = crypt(true, cipher, bytesToKey(password(), iv.subarray(0, 8), size), iv, bytes);
        }
      } else if (format !== 'der') fail('ERR_INVALID_ARG_VALUE', `The property '${name}.format' is invalid. Received ${inspect(format)}`, TypeError);
      else if (!(want === 'private' ? ['pkcs8', 'pkcs1', 'sec1'] : ['spki', 'pkcs1', 'pkcs8', 'sec1']).includes(type)) fail('ERR_INVALID_ARG_VALUE', `The property '${name}.type' is invalid. Received ${inspect(type)}`, TypeError);
      else if (type === 'pkcs1') { try { if (items(der(bytes)[1]).length === 2) type = 'pkcs1-public'; } catch {} }
      else if (type === 'pkcs8' && bytes[0] === 0x30) { let first; try { first = items(der(bytes)[1])[0][0]; } catch {} if (first === 0x30) bytes = pbes2(bytes, password()); }
      try {
        if (type === 'x509') { const fields = items(der(der(bytes)[1])[1]); bytes = tlv(0x30, fields[fields[0][0] === 0xa0 ? 6 : 5][1]); type = 'spki'; }
        data = type === 'spki' ? spki(bytes) : type === 'pkcs8' ? pkcs8(bytes) : type === 'sec1' ? ecKey(bytes) : type === 'pkcs1' ? rsaKey(bytes, 'private') : type === 'pkcs1-public' ? rsaKey(bytes, 'public') : fail('ERR_INVALID_ARG_VALUE', `The property '${name}.type' is invalid. Received ${inspect(type)}`, TypeError);
      } catch (error) { if (error.code) throw error; unsupported(); }
    }
    if (data.type === 'secret') fail('ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE', `Invalid key object type ${data.type}, expected ${want === 'public' ? 'private or public' : want}.`, TypeError);
    if (want === 'private' && data.type === 'public') unsupported();
    return want === 'public' ? publicOf(data) : data;
  };
  const secret = (value, encoding) => keys.has(value) ? keys.get(value).key ?? fail('ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE', `Invalid key object type ${keys.get(value).type}, expected secret.`, TypeError) : Buffer.from(input(value, encoding));
  const signing = { sha1: ['SHA-1', 20], sha256: ['SHA-256', 32], sha384: ['SHA-384', 48], sha512: ['SHA-512', 64] };
  // PKCS #1 padding over the raw RSA operation, for the digests, key sizes and options that the native code does not take.
  const bits = data => data.n.length * 8 - Math.clz32(data.n[0]) + 24;
  const rsaRaw = (data, privateOp, bytes) => output(call('web.crypto.rsa', privateOp, rsaDer(data, privateOp ? 'private' : 'public'), bytes));
  const hashOf = (name, data) => output(codec.digest(name, data, null));
  const mgf1 = (name, seed, length) => {
    const parts = [];
    for (let i = 0, size = 0; size < length; i++) { const block = hashOf(name, Buffer.concat([seed, Buffer.of(i >>> 24, i >> 16 & 255, i >> 8 & 255, i & 255)])); parts.push(block); size += block.length; }
    return Buffer.concat(parts).subarray(0, length);
  };
  const xor = (a, b) => { for (let i = 0; i < a.length; i++) a[i] ^= b[i]; return a; };
  // 00 01 FF... 00 data.
  const pkcs1Pad = (data, k) => { const em = Buffer.alloc(k, 255); em[0] = 0; em[1] = 1; em[k - data.length - 1] = 0; data.copy(em, k - data.length); return em; };
  const oaep = (value, decrypt, bytes, hash, mgf, label) => {
    const k = Math.ceil(bits(value) / 8), lHash = hashOf(hash, label), h = lHash.length;
    if (!decrypt) {
      if (bytes.length > k - 2 * h - 2) fail('ERR_OSSL_RSA_DATA_TOO_LARGE_FOR_KEY_SIZE', 'error:0200006E:rsa routines::data too large for key size');
      const db = Buffer.concat([lHash, Buffer.alloc(k - bytes.length - 2 * h - 2), Buffer.of(1), bytes]), seed = fill(Buffer.alloc(h));
      xor(db, mgf1(mgf, seed, db.length)); xor(seed, mgf1(mgf, db, h));
      return rsaRaw(value, false, Buffer.concat([Buffer.of(0), seed, db]));
    }
    const em = bytes.length === k ? rsaRaw(value, true, bytes) : null, seed = em && xor(Buffer.from(em.subarray(1, 1 + h)), mgf1(mgf, em.subarray(1 + h), h)), db = em && xor(Buffer.from(em.subarray(1 + h)), mgf1(mgf, seed, k - h - 1));
    let at = h;
    while (db && at < db.length && !db[at]) at++;
    if (!db || em[0] || !db.subarray(0, h).equals(lHash) || db[at] !== 1) fail('ERR_OSSL_RSA_OAEP_DECODING_ERROR', 'error:02000079:rsa routines::oaep decoding error');
    return Buffer.from(db.subarray(at + 1));
  };
  const signature = (algorithm, data, key, signed, label = 'key') => {
    const bytesLike = value => typeof value === 'string' || ArrayBuffer.isView(value) || value instanceof ArrayBuffer;
    if (!bytesLike(data)) throw typeError('data', 'of type string or an instance of ArrayBuffer, Buffer, TypedArray, or DataView', data);
    if (signed === undefined && !key) fail('ERR_CRYPTO_SIGN_KEY_REQUIRED', 'No key provided to sign');
    if (signed !== undefined && !bytesLike(signed)) throw typeError('signature', 'of type string or an instance of ArrayBuffer, Buffer, TypedArray, or DataView', signed);
    const verify = signed !== undefined, opts = key !== null && typeof key === 'object' && !ArrayBuffer.isView(key) ? key : {}, value = load(key, verify ? 'public' : 'private', label);
    for (const option of ['padding', 'saltLength']) if (opts[option] !== undefined && opts[option] !== opts[option] >> 0) fail('ERR_INVALID_ARG_VALUE', `The property 'options.${option}' is invalid. Received ${inspect(opts[option])}`, TypeError);
    let name = 'sha256';
    if (algorithm != null) try { name = digest(String(algorithm)); } catch { fail('ERR_CRYPTO_INVALID_DIGEST', `Invalid digest: ${algorithm}`, TypeError); }
    const bytes = input(data, 'utf8'), sig = verify ? input(signed) : null;
    let kind = value.kind;
    // Contexts need OpenSSL 3.2, and omapp reports OpenSSL 3.0.
    if (opts.context?.byteLength) fail('ERR_CRYPTO_OPERATION_FAILED', 'Context parameter is unsupported');
    if (kind === 'ec') {
      if (name.startsWith('shake')) fail('ERR_OSSL_INVALID_DIGEST', 'error:1C80007A:Provider routines::invalid digest');
      // The EC crates sign and verify the r and s of IEEE P1363. A DER signature is changed here, and must be strict DER as with OpenSSL.
      const size = curves[value.curve][2], der1363 = opts.dsaEncoding !== 'ieee-p1363';
      let raw = sig;
      if (verify && der1363) { try { const [[, r], [, s]] = items(der(raw)[1]); raw = r.length <= size + 1 && s.length <= size + 1 && tlv(0x30, int(r), int(s)).equals(raw) ? Buffer.concat([pad(trim(r), size), pad(trim(s), size)]) : null; } catch { raw = null; } }
      if (verify && raw?.length !== 2 * size) return false;
      const result = call('web.crypto.' + (verify ? 'verify' : 'sign'), 'ECDSA', verify ? new Uint8Array(0) : value.d, value.x, signing[name] ? bytes : hashOf(name, bytes), raw ?? new Uint8Array(0), signing[name]?.[0] ?? 'none', value.curve);
      if (verify) return result;
      const out = output(result);
      return der1363 ? tlv(0x30, int(out.subarray(0, size)), int(out.subarray(size))) : out;
    }
    if (kind === 'x25519') fail('ERR_OSSL_EVP_OPERATION_NOT_SUPPORTED_FOR_THIS_KEYTYPE', 'error:03000096:digital envelope routines::operation not supported for this keytype');
    if (kind === 'ed25519') {
      if (algorithm != null) fail('ERR_OSSL_INVALID_DIGEST', 'error:1C80007A:Provider routines::invalid digest');
      const empty = new Uint8Array(0), args = [kind, verify ? empty : value.d, value.x, bytes, verify ? sig : empty, 'SHA-256', null];
      return verify ? call('web.crypto.verify', ...args) : output(call('web.crypto.sign', ...args));
    }
    const k = Math.ceil(bits(value) / 8);
    if (name.startsWith('shake')) fail('ERR_OSSL_DIGEST_NOT_ALLOWED', 'error:1C8000AE:Provider routines::digest not allowed');
    if (verify && sig.length !== k) return false;
    // `saltLength` -1 is the digest length, and -2 the longest salt for a signature and any salt for a verification.
    // An rsa-pss key signs only with PSS, with the digest and the shortest salt of its parameters.
    if (kind === 'rsa-pss' && opts.padding !== undefined && opts.padding !== 6) fail('ERR_OSSL_ILLEGAL_OR_UNSUPPORTED_PADDING_MODE', 'error:1C8000A5:Provider routines::illegal or unsupported padding mode');
    if (kind === 'rsa-pss' || (kind === 'rsa' && opts.padding === 6)) {
      const pss = value.pss, salt = opts.saltLength ?? (kind === 'rsa-pss' && !verify ? pss?.salt ?? -1 : -2);
      if (pss && pss.hash !== name) fail('ERR_OSSL_DIGEST_NOT_ALLOWED', 'error:1C8000AE:Provider routines::digest not allowed');
      if (!Number.isInteger(salt) || salt < -2) fail('ERR_INVALID_ARG_VALUE', `The property 'options.saltLength' is invalid. Received ${inspect(opts.saltLength)}`, TypeError);
      if (pss && salt >= 0 && salt < pss.salt) fail('ERR_OSSL_PSS_SALTLEN_TOO_SMALL', 'error:1C8000AC:Provider routines::pss saltlen too small');
      const hashed = hashOf(name, bytes), h = hashed.length, emBits = bits(value) - 1, emLen = Math.ceil(emBits / 8), mask = 0xff >> (8 * emLen - emBits), mgf = pss?.mgf1 ?? name;
      const sLen = salt === -1 ? h : salt >= 0 ? salt : verify ? -1 : emLen - h - 2;
      if (!verify) {
        if (sLen < 0 || emLen < h + sLen + 2) fail('ERR_OSSL_RSA_DATA_TOO_LARGE_FOR_KEY_SIZE', 'error:0200006E:rsa routines::data too large for key size');
        const random = fill(Buffer.alloc(sLen)), H = hashOf(name, Buffer.concat([Buffer.alloc(8), hashed, random])), db = Buffer.alloc(emLen - h - 1);
        db[db.length - sLen - 1] = 1; random.copy(db, db.length - sLen);
        xor(db, mgf1(mgf, H, db.length))[0] &= mask;
        return rsaRaw(value, true, Buffer.concat([db, H, Buffer.of(0xbc)]));
      }
      let em;
      try { em = rsaRaw(value, false, sig); } catch { return false; }
      if (emLen < k) { if (em[0]) return false; em = em.subarray(1); }
      if (emLen < h + 2 || em[emLen - 1] !== 0xbc || em[0] & ~mask) return false;
      const H = em.subarray(emLen - h - 1, emLen - 1), db = xor(Buffer.from(em.subarray(0, emLen - h - 1)), mgf1(mgf, H, emLen - h - 1));
      db[0] &= mask;
      let at = 0;
      while (at < db.length && !db[at]) at++;
      if (db[at] !== 1 || (sLen >= 0 && db.length - at - 1 !== sLen)) return false;
      return hashOf(name, Buffer.concat([Buffer.alloc(8), hashed, db.subarray(at + 1)])).equals(H);
    }
    if (opts.padding === 3) fail('ERR_OSSL_INVALID_PADDING_MODE', 'error:1C8000A8:Provider routines::invalid padding mode');
    if (opts.padding !== undefined && opts.padding !== 1) fail('ERR_OSSL_ILLEGAL_OR_UNSUPPORTED_PADDING_MODE', 'error:1C8000A5:Provider routines::illegal or unsupported padding mode');
    // ring signs faster, but only with SHA-2 and from 2048 bits.
    if (signing[name] && name !== 'sha1' && k >= 256 && k <= 1024) {
      const empty = new Uint8Array(0), args = ['rsa', verify ? empty : rsaDer(value, 'private'), verify ? rsaDer(value, 'public') : empty, bytes, verify ? sig : empty, signing[name][0], null];
      return verify ? call('web.crypto.verify', ...args) : output(call('web.crypto.sign', ...args));
    }
    if (!hashIds[name]) fail('ERR_OSSL_EVP_INVALID_DIGEST', 'Invalid digest used');
    const info = tlv(0x30, tlv(0x30, oid(hashIds[name]), Buffer.of(5, 0)), tlv(4, hashOf(name, bytes)));
    if (k < info.length + 11) fail('ERR_OSSL_RSA_DIGEST_TOO_BIG_FOR_RSA_KEY', 'error:02000070:rsa routines::digest too big for rsa key');
    if (!verify) return rsaRaw(value, true, pkcs1Pad(info, k));
    try { return rsaRaw(value, false, sig).equals(pkcs1Pad(info, k)); } catch { return false; }
  };
  let signed;
  class Signer extends stream.Writable {
    #algorithm; #chunks = [];
    static { signed = (self, key, value) => signature(self.#algorithm, Buffer.concat(self.#chunks), key, value, value === undefined ? 'privateKey' : 'key'); }
    constructor(algorithm, o) {
      if (typeof algorithm !== 'string') throw typeError('algorithm', 'of type string', algorithm);
      try { digest(algorithm); } catch { fail('ERR_CRYPTO_INVALID_DIGEST', 'Invalid digest', TypeError); }
      super(o); this.#algorithm = algorithm;
    }
    _write(chunk, encoding, callback) { this.update(chunk, encoding); callback(); }
    update(data, encoding) { if (typeof data !== 'string' && !ArrayBuffer.isView(data)) throw typeError('data', 'of type string or an instance of Buffer, TypedArray, or DataView', data); this.#chunks.push(Buffer.from(input(data, encoding))); return this; }
  }
  class Hmac extends Hash { constructor(algorithm, secret, options) { super(digest(algorithm), options, key(secret)); } }
  class Cipheriv extends Cipher { constructor(algorithm, secret, iv, options) { super(false, algorithm, secret, iv, options); } }
  class Decipheriv extends Cipher { constructor(algorithm, secret, iv, options) { super(true, algorithm, secret, iv, options); } }
  // The ciphers of createCipheriv(), with the names and numbers of OpenSSL. GCM and ChaCha20-Poly1305 take only 12-byte IVs here.
  const ciphers = [['aes-128-cbc', 'cbc', 419, 16], ['aes-192-cbc', 'cbc', 423, 24], ['aes-256-cbc', 'cbc', 427, 32], ['aes-128-ctr', 'ctr', 904, 16], ['aes-192-ctr', 'ctr', 905, 24], ['aes-256-ctr', 'ctr', 906, 32], ['aes-128-ecb', 'ecb', 418, 16], ['aes-192-ecb', 'ecb', 422, 24], ['aes-256-ecb', 'ecb', 426, 32], ['aes-128-cfb', 'cfb', 421, 16], ['aes-192-cfb', 'cfb', 425, 24], ['aes-256-cfb', 'cfb', 429, 32], ['aes-128-cfb8', 'cfb', 653, 16], ['aes-192-cfb8', 'cfb', 654, 24], ['aes-256-cfb8', 'cfb', 655, 32], ['aes-128-ofb', 'ofb', 420, 16], ['aes-192-ofb', 'ofb', 424, 24], ['aes-256-ofb', 'ofb', 428, 32], ['aes-128-gcm', 'gcm', 895, 16, 'id-aes128-gcm'], ['aes-192-gcm', 'gcm', 898, 24, 'id-aes192-gcm'], ['aes-256-gcm', 'gcm', 901, 32, 'id-aes256-gcm'], ['chacha20-poly1305', 'stream', 1018, 32]];
  const getCipherInfo = (nameOrNid, options = {}) => {
    if (typeof nameOrNid !== 'string' && typeof nameOrNid !== 'number') throw typeError('nameOrNid', 'one of type string or number', nameOrNid);
    if (typeof options !== 'object' || options === null || Array.isArray(options)) throw typeError('options', 'of type object', options);
    const { keyLength, ivLength } = options;
    for (const [name, value] of [['options.keyLength', keyLength], ['options.ivLength', ivLength]]) if (value !== undefined) int32(value, name, -2147483648);
    const name = typeof nameOrNid === 'string' ? nameOrNid.toLowerCase().replace(/^aes(128|192|256)$/, 'aes-$1-cbc') : null;
    const found = ciphers.find(([cipher, , nid, , alias]) => cipher === name || alias === name || nid === nameOrNid);
    if (!found) return undefined;
    const [cipher, mode, nid, size, alias] = found, iv = mode === 'ecb' ? undefined : mode === 'gcm' || mode === 'stream' ? 12 : 16;
    if (keyLength !== undefined && keyLength !== size || ivLength !== undefined && (mode === 'gcm' ? ivLength < 1 : ivLength !== iv)) return undefined;
    return { mode, name: alias ?? cipher, nid, keyLength: size, ...(mode === 'stream' ? {} : { blockSize: mode === 'cbc' || mode === 'ecb' ? 16 : 1 }), ...(iv ? { ivLength: ivLength ?? iv } : {}) };
  };
  class Sign extends Signer { sign(key, encoding) { return encoded(signed(this, key), encoding); } }
  class Verify extends Signer { verify(key, value, encoding) { return signed(this, key, typeof value === 'string' ? Buffer.from(value, encoding) : value); } }
  const kem = (callback, key, want, ciphertext, run, message) => {
    if (key === null || (typeof key !== 'object' && typeof key !== 'string')) throw typeError('key', 'of type string or an instance of ArrayBuffer, Buffer, TypedArray, DataView, KeyObject, or CryptoKey', key);
    if (want === 'private' && !ArrayBuffer.isView(ciphertext) && !(ciphertext instanceof ArrayBuffer)) throw typeError('ciphertext', 'an instance of ArrayBuffer, Buffer, TypedArray, or DataView', ciphertext);
    if (callback !== undefined && typeof callback !== 'function') throw typeError('callback', 'of type function', callback);
    const value = load(key, want), bytes = ciphertext && Buffer.from(input(ciphertext));
    const job = () => { if (value.kind !== 'rsa') fail('ERR_CRYPTO_OPERATION_FAILED', message); try { return run(value, bytes); } catch { fail('ERR_CRYPTO_OPERATION_FAILED', message); } };
    if (callback === undefined) return job();
    later(callback, job);
  };
  const later = (callback, run) => { let result, failure = null; try { result = run(); } catch (error) { failure = error; } queueMicrotask(() => failure ? callback(failure) : callback(null, ...(Array.isArray(result) ? result : [result]))); };
  // The modulus length and public exponent of an RSA key, checked before the slow generation.
  const rsaArgs = (type, o) => {
    const { modulusLength, publicExponent = 0x10001, hashAlgorithm, mgf1HashAlgorithm, saltLength } = o, hash = hashAlgorithm ?? 'sha1';
    uint32(modulusLength, 'options.modulusLength');
    uint32(publicExponent, 'options.publicExponent');
    if (saltLength !== undefined) int32(saltLength, 'options.saltLength', 0);
    if (modulusLength < 512) fail('ERR_OSSL_KEY_SIZE_TOO_SMALL', 'error:1C8000AB:Provider routines::key size too small');
    if (!publicExponent) fail(undefined, 'Key generation job failed');
    if (publicExponent < 3 || publicExponent % 2 === 0) fail('ERR_OSSL_RSA_PUB_EXPONENT_OUT_OF_RANGE', 'error:020000B2:rsa routines::pub exponent out of range');
    if (type === 'rsa-pss' && (hashAlgorithm ?? mgf1HashAlgorithm ?? saltLength) !== undefined) for (const [key, value] of [['hashAlgorithm', hash], ['mgf1HashAlgorithm', mgf1HashAlgorithm ?? hash]]) if (!hashIds[value]) fail('ERR_CRYPTO_INVALID_DIGEST', `Invalid ${key === 'hashAlgorithm' ? '' : 'MGF1 '}digest: ${value}`, TypeError);
    return [modulusLength, Buffer.from(publicExponent.toString(16).padStart(publicExponent.toString(16).length + 1 & ~1, '0'), 'hex')];
  };
  // As in Node.js, these key types need options.
  const keygenOptions = (type, o) => {
    if (typeof type !== 'string') throw typeError('type', 'of type string', type);
    if ((o !== undefined || ['rsa', 'rsa-pss', 'dsa', 'ec', 'dh'].includes(type)) && (typeof o !== 'object' || o === null)) throw typeError('options', 'of type object', o);
    return o ?? {};
  };
  const generateKeyPairSync = (type, o, parts) => {
    o = keygenOptions(type, o);
    for (const [name, kind] of [['publicKeyEncoding', 'public'], ['privateKeyEncoding', 'private']]) {
      const value = o[name];
      if (value == null) continue;
      if (typeof value !== 'object') fail('ERR_INVALID_ARG_VALUE', `The property 'options.${name}' is invalid. Received ${inspect(value)}`, TypeError);
      if (!String(value.format).startsWith('raw-')) keyEncoding({ type: kind, kind: type }, value, `options.${name}`);
    }
    let data;
    if (type === 'ec' || type === 'ed25519' || type === 'x25519') {
      if (type === 'ec') {
        if (typeof o.namedCurve !== 'string') throw typeError('options.namedCurve', 'of type string', o.namedCurve);
        if (o.paramEncoding !== undefined && o.paramEncoding !== 'named' && o.paramEncoding !== 'explicit') fail('ERR_INVALID_ARG_VALUE', `The property 'options.paramEncoding' is invalid. Received ${inspect(o.paramEncoding)}`, TypeError);
      }
      const curve = type === 'ec' ? curveOf(o.namedCurve) ?? fail('ERR_CRYPTO_INVALID_CURVE', 'Invalid EC curve name', TypeError) : type, { private: d, public: x } = call('web.crypto.generate', curve);
      data = { type: 'private', kind: type, ...(type === 'ec' ? { curve } : {}), d: output(d), x: output(x) };
    } else if (type === 'rsa' || type === 'rsa-pss') {
      const [n, e, d, p, q, dp, dq, qi] = (parts ?? call('web.crypto.generate', 'rsa', ...rsaArgs(type, o))).map(output);
      data = { type: 'private', kind: type, n, e, d, p, q, dp, dq, qi };
      const { hashAlgorithm, mgf1HashAlgorithm, saltLength } = o, hash = hashAlgorithm ?? 'sha1';
      if (type === 'rsa-pss' && (hashAlgorithm ?? mgf1HashAlgorithm ?? saltLength) !== undefined) data.pss = { hash, mgf1: mgf1HashAlgorithm ?? hash, salt: saltLength ?? signing[hash]?.[1] ?? 28 };
    } else if (type === 'dh') {
      const { group, prime, primeLength, generator } = o;
      if (group !== undefined) { for (const [name, value] of [['prime', prime], ['primeLength', primeLength], ['generator', generator]]) if (value !== undefined) fail('ERR_INCOMPATIBLE_OPTION_PAIR', `Option "group" cannot be used in combination with option "${name}"`, TypeError); }
      else if (prime !== undefined && primeLength !== undefined) fail('ERR_INCOMPATIBLE_OPTION_PAIR', 'Option "prime" cannot be used in combination with option "primeLength"', TypeError);
      else if (prime === undefined && primeLength === undefined) fail('ERR_MISSING_OPTION', 'At least one of the group, prime, or primeLength options is required', TypeError);
      if (group !== undefined && typeof group !== 'string') throw typeError('options.group', 'of type string', group);
      if (prime !== undefined && !ArrayBuffer.isView(prime)) throw typeError('options.prime', 'an instance of Buffer, TypedArray, or DataView', prime);
      if (primeLength !== undefined) int32(primeLength, 'options.primeLength', 0);
      if (generator !== undefined) int32(generator, 'options.generator', 0);
      const dh = group !== undefined ? new DiffieHellmanGroup(group) : new DiffieHellman(prime ?? primeLength, generator ?? 2);
      dh.generateKeys();
      data = { type: 'private', kind: 'dh', prime: dh.getPrime(), generator: dh.getGenerator(), d: dh.getPrivateKey(), x: dh.getPublicKey() };
    } else fail('ERR_INVALID_ARG_VALUE', `The argument 'type' must be a supported key type. Received ${inspect(type)}`, TypeError);
    const privateKey = wrap(data), publicKey = wrap(publicOf(data));
    return { publicKey: o.publicKeyEncoding ? publicKey.export(o.publicKeyEncoding) : publicKey, privateKey: o.privateKeyEncoding ? privateKey.export(o.privateKeyEncoding) : privateKey };
  };
  const ecdhCurve = name => { if (typeof name !== 'string') fail('ERR_INVALID_ARG_TYPE', `The "curve" argument must be of type string. Received ${inspect(name)}`, TypeError); return curveOf(name) ?? fail('ERR_CRYPTO_INVALID_CURVE', 'Invalid EC curve name', TypeError); };
  const pointOut = (x, format, size) => format === undefined || format === null || format === 'uncompressed' ? x : format === 'compressed' ? Buffer.concat([Buffer.of(2 | x[2 * size] & 1), x.subarray(1, 1 + size)]) : format === 'hybrid' ? Buffer.concat([Buffer.of(6 | x[2 * size] & 1), x.subarray(1)]) : fail('ERR_CRYPTO_ECDH_INVALID_FORMAT', `Invalid ECDH format: ${format}`, TypeError);
  const pointIn = (curve, key, encoding, converting) => {
    const bytes = Buffer.from(input(key, encoding)), hybrid = bytes[0] === 6 || bytes[0] === 7;
    try {
      const x = output(call('web.crypto.point', curve, hybrid ? Buffer.concat([Buffer.of(4), bytes.subarray(1)]) : bytes));
      if (!hybrid || (bytes[0] & 1) === (x[x.length - 1] & 1)) return x;
    } catch {}
    converting ? fail('ERR_CRYPTO_OPERATION_FAILED', 'Failed to convert Buffer to EC_POINT') : fail('ERR_CRYPTO_ECDH_INVALID_PUBLIC_KEY', 'Public key is not valid for specified curve');
  };
  class ECDH {
    #curve; #d = null; #x = null;
    constructor(curve) { this.#curve = ecdhCurve(curve); }
    static convertKey(key, curve, inputEncoding, outputEncoding, format) { curve = ecdhCurve(curve); return encoded(pointOut(pointIn(curve, key, inputEncoding, true), format, curves[curve][2]), outputEncoding); }
    generateKeys(encoding, format) { const pair = call('web.crypto.generate', this.#curve); this.#d = output(pair.private); this.#x = output(pair.public); return this.getPublicKey(encoding, format); }
    computeSecret(key, inputEncoding, outputEncoding) {
      if (!this.#d) fail('ERR_CRYPTO_INVALID_STATE', 'Invalid state for operation computeSecret');
      return encoded(output(call('web.crypto.ecdh', this.#curve, this.#d, pointIn(this.#curve, key, inputEncoding))), outputEncoding);
    }
    getPrivateKey(encoding) { return encoded(Buffer.from(trim(this.#d ?? fail('ERR_CRYPTO_OPERATION_FAILED', 'Failed to get ECDH private key'))), encoding); }
    getPublicKey(encoding, format) { return encoded(pointOut(this.#x ?? fail('ERR_CRYPTO_OPERATION_FAILED', 'Failed to get ECDH public key'), format, curves[this.#curve][2]), encoding); }
    setPrivateKey(key, encoding) {
      const d = Buffer.from(input(key, encoding)), size = curves[this.#curve][2];
      try { if (d.length > size) throw 0; this.#x = output(call('web.crypto.generate', this.#curve, pad(d, size)).public); } catch { fail('ERR_CRYPTO_INVALID_KEYTYPE', 'Private key is not valid for specified curve.'); }
      this.#d = pad(d, size);
      return this;
    }
    setPublicKey(key, encoding) { this.#x = pointIn(this.#curve, key, encoding); return this; }
  }
  // Big numbers as big-endian bytes, for Diffie-Hellman and primes.
  const bigOf = bytes => bytes.length ? BigInt('0x' + Buffer.from(bytes).toString('hex')) : 0n;
  const bytesOfBig = value => { const hex = value.toString(16); return Buffer.from(hex.length & 1 ? '0' + hex : hex, 'hex'); };
  const modpow = (base, exponent, modulus) => output(call('web.crypto.modpow', base, exponent, modulus));
  const isPrime = (bytes, safe = false) => call('web.crypto.prime', bytes, safe);
  // The MODP groups of RFC 2409 and RFC 3526: 2^n - 2^(n-64) - 1 + 2^64 * (floor(2^(n-130) * pi) + k), and the bits of their private keys.
  const groups = { modp1: [768, 149686n], modp2: [1024, 129093n], modp5: [1536, 741804n], modp14: [2048, 124476n, 225], modp15: [3072, 1690314n, 257], modp16: [4096, 240904n, 305], modp17: [6144, 929484n, 353], modp18: [8192, 4743158n, 401] };
  let pi;
  const groupPrime = name => {
    const [n, k] = groups[name];
    if (!groups[name].prime) {
      // floor(2^8062 * pi) by the formula of Machin, with 38 guard bits.
      pi ??= (() => { const one = 1n << 8100n, atan = x => { let sum = 0n, power = one / x; for (let k = 1n; power; k += 2n, power /= x * x) sum += (k & 2n ? -power : power) / k; return sum; }; return (16n * atan(5n) - 4n * atan(239n)) >> 38n; })();
      groups[name].prime = bytesOfBig((1n << BigInt(n)) - (1n << BigInt(n - 64)) - 1n + (1n << 64n) * ((pi >> BigInt(8192 - n)) + k));
    }
    return groups[name].prime;
  };
  const groupOf = prime => Object.keys(groups).find(name => groups[name][0] === prime.length * 8 && groupPrime(name).equals(prime));
  const dhKey = (prime, bits) => { const key = fill(Buffer.alloc(Math.ceil(bits / 8))); key[0] &= 0xff >> (-bits & 7); if (bigOf(key) < 2n) key[key.length - 1] |= 2; return key; };
  // The private key comes last: Node.js checks the peer key first.
  const dhSecret = (prime, d, key) => {
    const value = bigOf(key);
    if (value <= 1n) fail('ERR_CRYPTO_INVALID_KEYLEN', 'Supplied key is too small', RangeError);
    if (value >= bigOf(prime) - 1n) fail('ERR_CRYPTO_INVALID_KEYLEN', 'Supplied key is too large', RangeError);
    return pad(modpow(key, d(), prime), prime.length);
  };
  let dhState, dhKeys;
  const dhToken = Symbol();
  class DiffieHellmanGroup {
    #p; #g; #d = null; #x = null; #bits;
    constructor(name) {
      if (name === dhToken) return;
      if (!groups[name]) fail('ERR_CRYPTO_UNKNOWN_DH_GROUP', 'Unknown DH group');
      this.#p = groupPrime(name); this.#g = Buffer.of(2); this.#bits = groups[name][2] ?? groups[name][0] - 1;
      Object.defineProperty(this, 'verifyError', { value: 0, enumerable: true });
    }
    static {
      dhState = (self, prime, generator, bits) => { self.#p = prime; self.#g = generator; self.#bits = bits; };
      dhKeys = (self, d, x) => { if (d !== undefined) self.#d = d; if (x !== undefined) self.#x = x; };
    }
    // As OpenSSL 3, which uses no prime under 512 bits.
    generateKeys(encoding) { if (this.#small()) fail('ERR_CRYPTO_OPERATION_FAILED', 'Key generation failed'); this.#d ??= dhKey(this.#p, this.#bits); this.#x = modpow(this.#g, this.#d, this.#p); return encoded(Buffer.from(this.#x), encoding); }
    #small() { return !this.#p.length || this.#p.length * 8 - Math.clz32(this.#p[0]) + 24 < 512; }
    computeSecret(key, inputEncoding, outputEncoding) { if (this.#small()) fail('ERR_CRYPTO_OPERATION_FAILED', 'Failed to compute shared secret'); return encoded(dhSecret(this.#p, () => this.#d ?? fail('ERR_CRYPTO_INVALID_STATE', 'Invalid state for operation computeSecret'), input(key, inputEncoding)), outputEncoding); }
    getPrime(encoding) { return encoded(Buffer.from(this.#p), encoding); }
    getGenerator(encoding) { return encoded(Buffer.from(this.#g), encoding); }
    getPublicKey(encoding) { return encoded(Buffer.from(this.#x ?? fail('ERR_CRYPTO_INVALID_STATE', 'No public key - did you forget to generate one?')), encoding); }
    getPrivateKey(encoding) { return encoded(Buffer.from(this.#d ?? fail('ERR_CRYPTO_INVALID_STATE', 'No private key - did you forget to generate one?')), encoding); }
  }
  const badGenerator = () => fail('ERR_OSSL_DH_BAD_GENERATOR', 'error:02800065:Diffie-Hellman routines::bad generator');
  // The checks of DH_check() in OpenSSL. The known groups are valid.
  const dhCheck = (p, g) => {
    const generator = bigOf(g) >= bigOf(p) - 1n ? 8 : 0;
    if (groupOf(p)) return generator;
    const bits = p.length * 8 - Math.clz32(p[0]) + 24, prime = p.length > 0 && isPrime(p);
    return (bits < 512 ? 0x80 : bits > 10000 ? 0x100 : 0) | generator | (!prime ? 1 : isPrime(p, true) ? 0 : 2);
  };
  class DiffieHellman extends DiffieHellmanGroup {
    constructor(sizeOrKey, keyEncoding, generator, genEncoding) {
      if (typeof sizeOrKey !== 'number' && typeof sizeOrKey !== 'string' && !ArrayBuffer.isView(sizeOrKey) && !(sizeOrKey instanceof ArrayBuffer)) throw typeError('sizeOrKey', 'of type number or string or an instance of ArrayBuffer, Buffer, TypedArray, or DataView', sizeOrKey);
      if (typeof sizeOrKey === 'number') int32(sizeOrKey, 'sizeOrKey', -2147483648);
      if (keyEncoding && !Buffer.isEncoding(keyEncoding) && keyEncoding !== 'buffer') { genEncoding = generator; generator = keyEncoding; keyEncoding = false; }
      if (!generator) generator = 2;
      else if (typeof generator === 'number') int32(generator, 'generator', -2147483648);
      else if (typeof generator !== 'string' && !ArrayBuffer.isView(generator) && !(generator instanceof ArrayBuffer)) throw typeError('generator', 'of type number or string or an instance of ArrayBuffer, Buffer, TypedArray, or DataView', generator);
      // As in Node.js, 'buffer' reads strings as UTF-8.
      const bytesOf = (value, encoding) => trim(Buffer.from(input(value, encoding === 'buffer' ? undefined : encoding || undefined)));
      const g = typeof generator === 'number' ? bytesOfBig(BigInt(Math.max(generator, 0))) : bytesOf(generator, genEncoding);
      let p;
      if (typeof sizeOrKey === 'number') {
        if (sizeOrKey < 2) fail('ERR_OSSL_DH_MODULUS_TOO_SMALL', 'error:0280007E:Diffie-Hellman routines::modulus too small');
        if (sizeOrKey < 512) fail('ERR_INVALID_ARG_VALUE', 'Invalid DH parameters', TypeError);
      } else p = bytesOf(sizeOrKey, keyEncoding);
      if (bigOf(g) <= 1n || (p?.length >= 64 && bigOf(g) >= bigOf(p))) badGenerator();
      p ??= output(call('web.crypto.prime', sizeOrKey, true));
      super(dhToken);
      dhState(this, p, g, p.length * 8 - Math.clz32(p[0]) + 23);
      Object.defineProperty(this, 'verifyError', { value: typeof sizeOrKey === 'number' ? 0 : dhCheck(p, g), enumerable: true });
    }
    setPublicKey(key, encoding) { dhKeys(this, undefined, Buffer.from(input(key, encoding))); return this; }
    setPrivateKey(key, encoding) { dhKeys(this, Buffer.from(input(key, encoding))); return this; }
  }
  // generatePrime() and checkPrime(). As in OpenSSL, `add` and `rem` give primes with prime % add === rem, and rem defaults to 1, or 3 for a safe prime.
  const bigInput = (value, name) => {
    if (typeof value === 'bigint') { if (value < 0n) fail('ERR_OUT_OF_RANGE', `The value of "${name}" is out of range. It must be >= 0. Received ${value}n`, RangeError); return value; }
    if (ArrayBuffer.isView(value) || value instanceof ArrayBuffer || value instanceof SharedArrayBuffer) return bigOf(input(value instanceof SharedArrayBuffer ? new Uint8Array(value) : value));
    throw typeError(name, 'of type bigint or an instance of ArrayBuffer, Buffer, TypedArray, or DataView', value);
  };
  const primeArgs = (size, o = {}) => {
    int32(size, 'size', 1);
    if (typeof o !== 'object' || o === null || Array.isArray(o)) throw typeError('options', 'of type object', o);
    const { safe = false, bigint = false } = o;
    if (typeof safe !== 'boolean') throw typeError('options.safe', 'of type boolean', safe);
    if (typeof bigint !== 'boolean') throw typeError('options.bigint', 'of type boolean', bigint);
    const add = o.add === undefined ? undefined : bigInput(o.add, 'options.add'), rem = o.rem === undefined ? undefined : bigInput(o.rem, 'options.rem');
    if (add !== undefined) {
      if (add.toString(2).length > size) fail('ERR_OUT_OF_RANGE', 'invalid options.add', RangeError);
      if (rem !== undefined && rem >= add) fail('ERR_OUT_OF_RANGE', 'invalid options.rem', RangeError);
    }
    return [size, safe, bigint, add, rem];
  };
  const primeResult = (bytes, bigint) => bigint ? bigOf(bytes) : arrayBuffer(bytes);
  const generatePrime = ([size, safe, bigint, add, rem]) => {
    if (add === undefined) return primeResult(output(call('web.crypto.prime', size, safe)), bigint);
    rem ??= safe ? 3n : 1n;
    const top = 3n << BigInt(size - 2 < 0 ? 0 : size - 2), limit = 1n << BigInt(size);
    for (let tries = 0; tries < 1e6; tries++) {
      let value = bigOf(fill(Buffer.alloc(Math.ceil(size / 8)))) % limit | (size > 1 ? top : 1n);
      value = value - value % add + rem;
      if (value < limit && value >= top && isPrime(bytesOfBig(value), safe)) return primeResult(bytesOfBig(value), bigint);
    }
    fail('ERR_CRYPTO_OPERATION_FAILED', 'Prime generation failed');
  };
  const checkPrimeArgs = (candidate, o = {}) => {
    const bytes = typeof candidate === 'bigint' ? bytesOfBig(bigInput(candidate, 'candidate')) : ArrayBuffer.isView(candidate) || candidate instanceof ArrayBuffer || candidate instanceof SharedArrayBuffer ? Buffer.from(input(candidate instanceof SharedArrayBuffer ? new Uint8Array(candidate) : candidate)) : (() => { throw typeError('candidate', 'of type bigint or an instance of ArrayBuffer, Buffer, TypedArray, or DataView', candidate); })();
    if (typeof o !== 'object' || o === null || Array.isArray(o)) throw typeError('options', 'of type object', o);
    if (o.checks !== undefined) { if (typeof o.checks !== 'number') throw typeError('options.checks', 'of type number', o.checks); int32(o.checks, 'options.checks', 0); }
    if (bytes.length > 8192) fail('ERR_OSSL_BN_BIGNUM_TOO_LONG', 'error:0280006A:bignum routines::bignum too long');
    return trim(bytes);
  };
  const diffieHellman = o => {
    if (typeof o !== 'object' || o === null || Array.isArray(o)) throw typeError('options', 'of type object', o);
    for (const name of ['privateKey', 'publicKey']) if (o[name] == null) fail('ERR_INVALID_ARG_VALUE', `The property 'options.${name}' is invalid. Received ${inspect(o[name])}`, TypeError);
    const a = load(o.privateKey, 'private', 'options.privateKey'), b = load(o.publicKey, 'public', 'options.publicKey');
    if (a.kind !== b.kind || (a.kind !== 'ec' && a.kind !== 'x25519' && a.kind !== 'dh')) fail('ERR_CRYPTO_INCOMPATIBLE_KEY', `Incompatible key types for Diffie-Hellman: ${a.kind} and ${b.kind}`);
    if (a.curve !== b.curve || (a.kind === 'dh' && (!a.prime.equals(b.prime) || !a.generator.equals(b.generator)))) fail('ERR_OSSL_MISMATCHING_DOMAIN_PARAMETERS', 'error:1C8000CB:Provider routines::mismatching domain parameters');
    if (a.kind === 'dh') return dhSecret(a.prime, () => a.d, b.x);
    try { return output(call('web.crypto.ecdh', a.curve ?? 'X25519', a.d, b.x)); } catch { fail('ERR_OSSL_FAILED_DURING_DERIVATION', 'error:1C8000A4:Provider routines::failed during derivation'); }
  };
  // RSA encryption with OAEP (the default) or PKCS #1 v1.5, and the private key encryption of PKCS #1 v1.5 signatures.
  const rsaCipher = (decrypt, privateOp) => (key, data) => {
    const opts = key !== null && typeof key === 'object' && !ArrayBuffer.isView(key) && !(keys.has(key)) ? key : {}, value = load(key, privateOp ? 'private' : 'public');
    for (const name of ['oaepHash', 'mgf1Hash']) if (opts[name] !== undefined && typeof opts[name] !== 'string') throw typeError(`key.${name}`, 'of type string', opts[name]);
    if (opts.oaepLabel !== undefined && typeof opts.oaepLabel !== 'string' && !ArrayBuffer.isView(opts.oaepLabel) && !(opts.oaepLabel instanceof ArrayBuffer)) throw typeError('key.oaepLabel', 'of type string or an instance of ArrayBuffer, Buffer, TypedArray, or DataView', opts.oaepLabel);
    if (value.kind !== 'rsa') fail('ERR_OSSL_EVP_OPERATION_NOT_SUPPORTED_FOR_THIS_KEYTYPE', 'error:03000096:digital envelope routines::operation not supported for this keytype');
    const padding = opts.padding ?? (decrypt === privateOp ? 4 : 1);
    const k = Math.ceil(bits(value) / 8);
    let bytes = Buffer.from(input(data, opts.encoding));
    if (padding !== 1 && padding !== 3 && (padding !== 4 || decrypt !== privateOp)) fail('ERR_OSSL_ILLEGAL_OR_UNSUPPORTED_PADDING_MODE', 'error:1C8000A5:Provider routines::illegal or unsupported padding mode');
    if (padding === 3) {
      // As OpenSSL, a decryption takes a shorter input as a number, and a longer one is greater than the modulus.
      if (decrypt && bytes.length > k) fail('ERR_OSSL_RSA_DATA_GREATER_THAN_MOD_LEN', 'error:0200006C:rsa routines::data greater than mod len');
      if (decrypt && bytes.length) bytes = pad(bytes, k);
      if (bytes.length !== k) fail(bytes.length > k ? 'ERR_OSSL_RSA_DATA_TOO_LARGE_FOR_KEY_SIZE' : 'ERR_OSSL_RSA_DATA_TOO_SMALL_FOR_KEY_SIZE', `error:0200006${bytes.length > k ? 'E' : 'F'}:rsa routines::data too ${bytes.length > k ? 'large' : 'small'} for key size`);
      try { return rsaRaw(value, privateOp, bytes); } catch { fail('ERR_OSSL_RSA_DATA_TOO_LARGE_FOR_MODULUS', 'error:02000084:rsa routines::data too large for modulus'); }
    }
    if (padding === 4) {
      const hash = String(opts.oaepHash ?? 'sha1').toLowerCase(), mgf = opts.mgf1Hash === undefined ? hash : String(opts.mgf1Hash).toLowerCase(), label = opts.oaepLabel ? input(opts.oaepLabel) : new Uint8Array(0);
      if (!hashes.includes(hash) || !hashes.includes(mgf)) fail('ERR_OSSL_EVP_INVALID_DIGEST', 'Invalid digest used');
      if (hash.startsWith('shake')) fail('ERR_OSSL_RSA_INVALID_LENGTH', 'error:020000B5:rsa routines::invalid length');
      if (mgf.startsWith('shake')) fail('ERR_OSSL_EVP_PROVIDER_ASYM_CIPHER_FAILURE', 'error:030000E8:digital envelope routines::provider asym cipher failure');
      if (!signing[hash] || mgf !== hash) return oaep(value, decrypt, bytes, hash, mgf, label);
    }
    if (!decrypt && bytes.length > k - (padding === 4 ? 2 * signing[String(opts.oaepHash ?? 'sha1').toLowerCase()][1] + 2 : 11)) fail('ERR_OSSL_RSA_DATA_TOO_LARGE_FOR_KEY_SIZE', 'error:0200006E:rsa routines::data too large for key size');
    if (privateOp !== decrypt) {
      if (!decrypt) return rsaRaw(value, true, pkcs1Pad(bytes, k));
      let em;
      try { em = bytes.length === k ? rsaRaw(value, false, bytes) : null; } catch {}
      let at = 2;
      while (em && at < k && em[at] === 255) at++;
      if (!em || em[0] || em[1] !== 1 || at < 10 || at === k || em[at]) fail('ERR_OSSL_RSA_PADDING_CHECK_FAILED', 'error:02000072:rsa routines::padding check failed');
      return Buffer.from(em.subarray(at + 1));
    }
    try { return output(call('web.crypto.oaep', decrypt, rsaDer(value, decrypt ? 'private' : 'public'), bytes, padding === 4 ? signing[String(opts.oaepHash ?? 'sha1').toLowerCase()][0] : null, opts.oaepLabel ? input(opts.oaepLabel) : new Uint8Array(0))); }
    catch { fail(decrypt && padding === 4 ? 'ERR_OSSL_RSA_OAEP_DECODING_ERROR' : 'ERR_OSSL_RSA_OPERATION_FAILED', decrypt && padding === 4 ? 'error:02000079:rsa routines::oaep decoding error' : 'RSA operation failed'); }
  };
  const generateKeySync = (type, o) => {
    if (typeof type !== 'string') throw typeError('type', 'of type string', type);
    if (typeof o !== 'object' || o === null || Array.isArray(o)) throw typeError('options', 'of type object', o);
    const { length } = o;
    if (type === 'hmac') int32(length, 'options.length', 8);
    else if (type !== 'aes') fail('ERR_INVALID_ARG_VALUE', `The argument 'type' must be a supported key type. Received ${inspect(type)}`, TypeError);
    else if (![128, 192, 256].includes(length)) fail('ERR_INVALID_ARG_VALUE', `The property 'options.length' must be one of: 128, 192, 256. Received ${inspect(length)}`, TypeError);
    return wrap({ type: 'secret', key: fill(Buffer.alloc(length >> 3)) });
  };
  const source = (value, name, types = 'of type string or an instance of ArrayBuffer, Buffer, TypedArray, or DataView') => {
    if (typeof value === 'string' || ArrayBuffer.isView(value)) return Buffer.from(input(value));
    if (value instanceof ArrayBuffer || value instanceof SharedArrayBuffer) return Buffer.from(new Uint8Array(value));
    throw typeError(name, types, value);
  };
  // The checks and their order are the ones of Node.js.
  const hkdf = (name, ikm, salt, info, length) => {
    if (typeof name !== 'string') throw typeError('digest', 'of type string', name);
    ikm = keys.has(ikm) ? secret(ikm) : source(ikm, 'ikm', 'of type string or an instance of SecretKeyObject, ArrayBuffer, TypedArray, DataView, or Buffer');
    salt = source(salt, 'salt');
    info = source(info, 'info');
    if (typeof length !== 'number') throw typeError('length', 'of type number', length);
    if (!Number.isInteger(length)) throw rangeError('length', 'an integer', length);
    if (length < 0 || length > buffer.kMaxLength) throw rangeError('length', `>= 0 && <= ${buffer.kMaxLength}`, length);
    if (info.length > 1024) fail('ERR_OUT_OF_RANGE', `The value of "info" is out of range. It must not contain more than 1024 bytes. Received ${info.length}`, RangeError);
    name = name.toLowerCase();
    const size = { md5: 16, ripemd160: 20, sha1: 20, sha224: 28, sha256: 32, 'sha3-224': 28, 'sha3-256': 32, 'sha3-384': 48, 'sha3-512': 64, sha384: 48, sha512: 64, 'sha512-256': 32 }[name] ?? fail('ERR_CRYPTO_INVALID_DIGEST', `Invalid digest: ${name}`, TypeError);
    if (length > 255 * size) fail('ERR_CRYPTO_INVALID_KEYLEN', 'Invalid key length', RangeError);
    return [name, ikm, salt, info, length];
  };
  // Reads each option once, as Node.js does. 0 takes the default.
  const scrypt = (password, salt, length, o) => {
    const args = [source(password, 'password'), source(salt, 'salt')];
    int32(length, 'keylen', 0);
    const option = (short, long, fallback) => {
      let value = o[short];
      const has = value !== undefined;
      if (has) uint32(value, short);
      const other = o[long];
      if (other !== undefined) {
        if (has) fail('ERR_INCOMPATIBLE_OPTION_PAIR', `Option "${short}" cannot be used in combination with option "${long}"`, TypeError);
        value = uint32(other, long);
      }
      return value || fallback;
    };
    let [N, r, p, maxmem] = [16384, 8, 1, 32 << 20];
    if (o) {
      [N, r, p] = [option('N', 'cost', N), option('r', 'blockSize', r), option('p', 'parallelization', p)];
      const memory = o.maxmem;
      if (memory !== undefined) {
        if (typeof memory !== 'number') throw typeError('maxmem', 'of type number', memory);
        if (!Number.isInteger(memory)) throw rangeError('maxmem', 'an integer', memory);
        if (memory < 0 || memory > Number.MAX_SAFE_INTEGER) throw rangeError('maxmem', `>= 0 && <= ${Number.MAX_SAFE_INTEGER}`, memory);
        maxmem = memory || maxmem;
      }
    }
    const invalid = message => fail('ERR_CRYPTO_INVALID_SCRYPT_PARAMS', message, RangeError);
    if (N < 2 || !Number.isInteger(Math.log2(N))) invalid('Invalid scrypt params');
    // As in OpenSSL, these limits are memory errors.
    if (r * p >= 2 ** 30 || 16 * r < 64 && N >= 2 ** (16 * r) || 128 * r * (N + 2 + p) > maxmem) invalid('Invalid scrypt params: memory limit exceeded');
    return [...args, N, r, p, length, maxmem];
  };
  const scryptError = error => error.code ? error : Object.assign(error, { code: 'ERR_CRYPTO_INVALID_SCRYPT_PARAMS' });
  const arrayBuffer = data => data.buffer.slice(data.byteOffset, data.byteOffset + data.byteLength);
  const key = value => typeof value === 'string' ? Buffer.from(value) : secret(value);
  const uint32 = (value, name) => {
    if (typeof value !== 'number') throw typeError(name, 'of type number', value);
    if (!Number.isInteger(value)) throw rangeError(name, 'an integer', value);
    if (value < 0 || value > 4294967295) throw rangeError(name, '>= 0 && <= 4294967295', value);
    return value;
  };
  const int32 = (value, name, min) => {
    if (typeof value !== 'number') throw typeError(name, 'of type number', value);
    if (!Number.isInteger(value)) throw rangeError(name, 'an integer', value);
    if (value < min || value > 2147483647) throw rangeError(name, `>= ${min} && <= 2147483647`, value);
    return value;
  };
  const pbkdf2 = (password, salt, iterations, length, name) => {
    if (typeof name !== 'string') throw typeError('digest', 'of type string', name);
    const args = [source(password, 'password'), source(salt, 'salt'), int32(iterations, 'iterations', 1), int32(length, 'keylen', 0)];
    try { return [...args, digest(name)]; } catch { fail('ERR_CRYPTO_INVALID_DIGEST', `Invalid digest: ${name}`, TypeError); }
  };
  // randomFill() reads the bytes, offset and size through the intrinsic getters, as Node.js does. Offset and size count elements.
  const getter = (proto, name) => Object.getOwnPropertyDescriptor(proto, name).get;
  const viewGetters = [Object.getPrototypeOf(Uint8Array.prototype), DataView.prototype].map(proto => ['buffer', 'byteOffset', 'byteLength'].map(name => getter(proto, name)));
  const bufferGetters = [ArrayBuffer, globalThis.SharedArrayBuffer].filter(Boolean).map(type => getter(type.prototype, 'byteLength'));
  const fill = (target, offset, size) => {
    let bytes, unit = 1;
    if (ArrayBuffer.isView(target)) {
      const typed = (() => { try { viewGetters[0][0].call(target); return true; } catch { return false; } })(), [buffer, start, length] = viewGetters[typed ? 0 : 1].map(get => get.call(target));
      bytes = new Uint8Array(buffer, start, length); if (typed) unit = Object.getPrototypeOf(target).constructor.BYTES_PER_ELEMENT ?? 1;
    } else if (bufferGetters.some(get => { try { get.call(target); return true; } catch { return false; } })) bytes = new Uint8Array(target);
    else throw typeError('buf', 'an instance of ArrayBuffer or ArrayBufferView', target);
    const range = (value, name, max) => {
      if (typeof value !== 'number') throw typeError(name, 'of type number', value);
      value *= unit;
      if (!(value >= 0 && value <= max)) throw rangeError(name, `>= 0 && <= ${max}`, value);
      return value;
    };
    offset = offset === undefined ? 0 : range(offset, 'offset', bytes.length);
    size = size === undefined ? bytes.length - offset : range(size, 'size', 2147483647);
    if (offset + size > bytes.length) throw rangeError('size + offset', `<= ${bytes.length}`, offset + size);
    for (let at = offset; at < offset + size; at += 65536) webcrypto.getRandomValues(bytes.subarray(at, Math.min(at + 65536, offset + size)));
    return target;
  };
  // X.509 certificates. The text forms are the ones of OpenSSL.
  const nodes = bytes => { const list = []; for (let at = 0; at < bytes.length;) { const [tag, value, next] = der(bytes, at); list.push({ tag, value, raw: bytes.subarray(at, next) }); at = next; } return list; };
  const oidText = bytes => { const parts = bytes[0] < 80 ? [Math.floor(bytes[0] / 40), bytes[0] % 40] : [2, bytes[0] - 80]; for (let i = 1, value = 0; i < bytes.length; i++) { value = value * 128 + (bytes[i] & 127); if (!(bytes[i] & 128)) { parts.push(value); value = 0; } } return parts.join('.'); };
  const nameIds = { '2.5.4.3': 'CN', '2.5.4.6': 'C', '2.5.4.7': 'L', '2.5.4.8': 'ST', '2.5.4.10': 'O', '2.5.4.11': 'OU', '1.2.840.113549.1.9.1': 'emailAddress', '2.5.4.5': 'serialNumber', '0.9.2342.19200300.100.1.25': 'DC', '0.9.2342.19200300.100.1.1': 'UID', '2.5.4.9': 'street', '2.5.4.12': 'title', '2.5.4.42': 'GN', '2.5.4.4': 'SN', '2.5.4.17': 'postalCode', '2.5.4.15': 'businessCategory', '2.5.4.97': 'organizationIdentifier', '2.5.4.46': 'dnQualifier', '2.5.4.43': 'initials', '2.5.4.13': 'description', '1.3.6.1.4.1.311.60.2.1.3': 'jurisdictionC' };
  const signatureIds = { '1.2.840.113549.1.1.5': ['sha1WithRSAEncryption', 'sha1'], '1.2.840.113549.1.1.11': ['sha256WithRSAEncryption', 'sha256'], '1.2.840.113549.1.1.12': ['sha384WithRSAEncryption', 'sha384'], '1.2.840.113549.1.1.13': ['sha512WithRSAEncryption', 'sha512'], '1.2.840.113549.1.1.14': ['sha224WithRSAEncryption', 'sha224'], '1.2.840.113549.1.1.4': ['md5WithRSAEncryption', 'md5'], '1.2.840.10045.4.1': ['ecdsa-with-SHA1', 'sha1'], '1.2.840.10045.4.3.1': ['ecdsa-with-SHA224', 'sha224'], '1.2.840.10045.4.3.2': ['ecdsa-with-SHA256', 'sha256'], '1.2.840.10045.4.3.3': ['ecdsa-with-SHA384', 'sha384'], '1.2.840.10045.4.3.4': ['ecdsa-with-SHA512', 'sha512'], '1.3.101.112': ['ED25519', null], '1.2.840.113549.1.1.10': ['rsassaPss', null] };
  // Strings of a name. Other types are null, as in Node.js.
  const nameText = ({ tag, value }) => tag === 0x0c ? value.toString('utf8') : tag === 0x1e ? Buffer.from(value).swap16().toString('utf16le') : [0x12, 0x13, 0x14, 0x16, 0x1a].includes(tag) ? value.toString('latin1') : null;
  const certTime = ({ tag, value }) => { const text = value.toString('latin1'), full = tag === 0x18 ? text : (Number(text.slice(0, 2)) < 50 ? '20' : '19') + text; return new Date(Date.UTC(+full.slice(0, 4), full.slice(4, 6) - 1, +full.slice(6, 8), +full.slice(8, 10), +full.slice(10, 12), +full.slice(12, 14))); };
  const months = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
  const timeText = date => `${months[date.getUTCMonth()]} ${String(date.getUTCDate()).padStart(2)} ${date.toISOString().slice(11, 19)} ${date.getUTCFullYear()} GMT`;
  const invalidCert = () => fail('ERR_CRYPTO_INVALID_X509_CERTIFICATE', 'Invalid X509 certificate');
  const rdnsOf = node => nodes(node.value).map(set => { const entries = nodes(set.value); return entries.length ? entries.map(entry => { const [id, value] = nodes(entry.value); return { oid: oidText(id.value), value: nameText(value) ?? value.raw }; }) : invalidCert(); });
  // As in RFC 2253, with one line for each name.
  const escapeName = value => value.replace(/[,+"\\<>;]/g, '\\$&').replace(/^[ #]| $/g, '\\$&');
  const nameString = node => rdnsOf(node).map(rdn => rdn.map(({ oid, value }) => `${nameIds[oid] ?? oid}=${typeof value === 'string' ? escapeName(value).replace(/[\0-\x1f\x7f]/g, c => '\\' + c.charCodeAt(0).toString(16).padStart(2, '0').toUpperCase()) : '#' + value.toString('hex').toUpperCase()}`).join(' + ')).join('\n');
  const nameObject = node => { const result = { __proto__: null }; for (const { oid, value } of rdnsOf(node).flat()) { const key = nameIds[oid] ?? oid; if (typeof value !== 'string') continue; result[key] = key in result ? [].concat(result[key], value) : value; } return result; };
  // Each name is [label, text, utf8]. The text of a name with unsafe characters is quoted, as in Node.js.
  const generalNames = bytes => nodes(bytes).map(({ tag, value }) => {
    const kind = tag & 0x1f;
    if (kind === 7) return ['IP Address', value.length === 4 ? [...value].join('.') : value.length === 16 ? Array.from({ length: 8 }, (_, i) => value.readUInt16BE(2 * i).toString(16).toUpperCase()).join(':') : `<invalid length=${value.length}>`];
    if (kind === 4) return ['DirName', rdnsOf(nodes(value)[0]).reverse().map(rdn => rdn.map(({ oid, value }) => `${nameIds[oid] ?? oid}=${typeof value === 'string' ? escapeName(value) : '#' + value.toString('hex').toUpperCase()}`).join('+')).join(','), true];
    if (kind === 8) return ['Registered ID', oidText(value)];
    if (kind === 0) {
      const [id, inner] = nodes(value), oid = oidText(id.value), text = inner && nodes(inner.value)[0];
      const known = { '1.3.6.1.5.5.7.8.5': ['XmppAddr', 0x0c], '1.3.6.1.5.5.7.8.7': ['SRVName', 0x16] }[oid];
      return known && text?.tag === known[1] ? ['othername', `${known[0]}:${known[1] === 0x0c ? text.value.toString('utf8') : text.value.toString('latin1')}`, known[1] === 0x0c] : ['othername', '<unsupported>'];
    }
    return [{ 1: 'email', 2: 'DNS', 6: 'URI' }[kind] ?? { 3: 'X400Name', 5: 'EdiPartyName' }[kind], kind === 3 || kind === 5 ? '<unsupported>' : value.toString('latin1')];
  });
  const altText = ([label, text, utf8]) => `${label}:${/^[^"\\,']*$/.test(text) && (utf8 ? !/[\0-\x1f\x7f]/.test(text) : /^[ -~]*$/.test(text)) || text[0] === '<' ? text : `"${text.replace(/["\\]/g, '\\$&').replace(utf8 ? /[,'\0-\x1f\x7f]/g : /[,'\0-\x1f\x7f-\xff]/g, c => '\\u' + c.charCodeAt(0).toString(16).padStart(4, '0'))}"`}`;
  const parseCert = raw => {
    let cert;
    try {
      const [{ value }] = nodes(raw), [tbs, algorithm, signature] = nodes(value), fields = nodes(tbs.value), versioned = fields[0].tag === 0xa0;
      const version = versioned ? nodes(fields[0].value)[0].value : Buffer.of(0);
      const [serial, inner, issuer, validity, subject, key, ...rest] = fields.slice(versioned ? 1 : 0), [from, to] = nodes(validity.value), [id, parameters] = nodes(algorithm.value);
      const extensions = rest.find(({ tag }) => tag === 0xa3);
      cert = { raw, tbs, inner: inner.raw, outer: algorithm.raw, version, serial: serial.value, issuer, subject, key, from: certTime(from), to: certTime(to), algorithm: oidText(id.value), parameters: parameters?.raw, signature: signature.value.subarray(1),
        extensions: extensions ? nodes(nodes(extensions.value)[0].value).map(({ value }) => { const parts = nodes(value); return { oid: oidText(parts[0].value), critical: parts.length === 3 && parts[1].value[0] !== 0, value: parts.at(-1).value }; }) : [] };
    } catch (error) { if (error.code && error.code !== 'ERR_OSSL_UNSUPPORTED') throw error; fail('ERR_OSSL_ASN1_WRONG_TAG', 'error:0680007B:asn1 encoding routines::wrong tag'); }
    if (cert.version.length > 1 || cert.version[0] > 2) fail('ERR_OSSL_X509_INVALID_VERSION', 'error:05800088:x509 certificate routines::invalid version');
    return cert;
  };
  const extension = (cert, oid) => cert.extensions.find(item => item.oid === oid)?.value;
  const fingerprint = (cert, name) => hashOf(name, cert.raw).toString('hex').toUpperCase().match(/../g).join(':');
  const altNames = cert => { const value = extension(cert, '2.5.29.17'); return value ? generalNames(der(value)[1]) : []; };
  const infoAccess = cert => { const value = extension(cert, '1.3.6.1.5.5.7.1.1'); return value && nodes(der(value)[1]).map(({ value }) => { const [method, name] = nodes(value), [kind, text, utf8] = generalNames(name.raw)[0]; return [`${{ '1.3.6.1.5.5.7.48.1': 'OCSP', '1.3.6.1.5.5.7.48.2': 'CA Issuers' }[oidText(method.value)] ?? oidText(method.value)} - ${kind}`, text, utf8]; }); };
  const certKey = cert => wrap(spki(cert.key.raw));
  const certs = new WeakMap();
  const certOf = self => certs.get(self) ?? fail('ERR_INVALID_THIS', 'Value of "this" must be of type X509Certificate', TypeError);
  const pemOf = cert => `-----BEGIN CERTIFICATE-----\n${cert.raw.toString('base64').match(/.{1,64}/g).join('\n')}\n-----END CERTIFICATE-----\n`;
  const certFields = {
    subject: cert => nameString(cert.subject),
    subjectAltName: cert => { const names = altNames(cert); return names.length ? names.map(altText).join(', ') : undefined; },
    issuer: cert => nameString(cert.issuer),
    issuerCertificate: () => undefined,
    infoAccess: cert => infoAccess(cert)?.map(altText).join('\n'),
    validFrom: cert => timeText(cert.from), validTo: cert => timeText(cert.to),
    validFromDate: cert => new Date(cert.from), validToDate: cert => new Date(cert.to),
    fingerprint: cert => fingerprint(cert, 'sha1'), fingerprint256: cert => fingerprint(cert, 'sha256'), fingerprint512: cert => fingerprint(cert, 'sha512'),
    keyUsage: cert => { const value = extension(cert, '2.5.29.37'); return value && nodes(der(value)[1]).map(({ value }) => oidText(value)); },
    serialNumber: cert => trim(cert.serial).toString('hex').toUpperCase(),
    signatureAlgorithm: cert => signatureIds[cert.algorithm]?.[0], signatureAlgorithmOid: cert => cert.algorithm,
    raw: cert => cert.copy ??= Buffer.from(cert.raw), publicKey: certKey,
    ca: cert => { const value = extension(cert, '2.5.29.19'); return !!value && nodes(der(value)[1])[0]?.tag === 1 && nodes(der(value)[1])[0].value[0] !== 0; },
  };
  const hostMatch = (pattern, host) => {
    pattern = pattern.toLowerCase(); host = host.toLowerCase();
    if (!pattern.startsWith('*.')) return pattern === host;
    const dot = host.indexOf('.');
    return dot > 0 && host.slice(dot) === pattern.slice(1) && pattern.split('.').length > 2;
  };
  // The details of tls getPeerCertificate() and X509Certificate.toLegacyObject().
  const legacyOf = cert => {
    // A peer certificate may hold a key type that omapp does not read.
    let key; try { key = keys.get(certKey(cert)); } catch {}
    const access = infoAccess(cert), get = name => certFields[name](cert);
    const rsa = key?.kind.startsWith('rsa'), ec = key?.kind === 'ec';
    // As in Node.js, the object has every field, and the ones that do not apply are undefined.
    return {
      subject: nameObject(cert.subject), issuer: nameObject(cert.issuer), subjectaltname: get('subjectAltName'), infoAccess: access && access.reduce((all, [kind, text]) => { (all[kind] ??= []).push(text); return all; }, { __proto__: null }), ca: get('ca'),
      modulus: rsa ? key.n.toString('hex').toUpperCase() : undefined, exponent: rsa ? '0x' + bigOf(key.e).toString(16) : undefined,
      pubkey: key && Buffer.from(rsa ? cert.key.raw : key.x), bits: rsa ? bits(key) : ec ? curves[key.curve][2] * 8 - (key.curve === 'P-521' ? 7 : 0) : undefined,
      valid_from: get('validFrom'), valid_to: get('validTo'), fingerprint: get('fingerprint'), fingerprint256: get('fingerprint256'), fingerprint512: get('fingerprint512'), ext_key_usage: get('keyUsage'), serialNumber: get('serialNumber'), raw: Buffer.from(cert.raw),
      asn1Curve: ec ? curves[key.curve][1] : undefined, nistCurve: ec ? key.curve : undefined,
    };
  };
  class X509Certificate {
    constructor(buffer) {
      if (typeof buffer !== 'string' && !ArrayBuffer.isView(buffer)) throw typeError('buffer', 'of type string or an instance of ArrayBuffer, Buffer, TypedArray, or DataView', buffer);
      let bytes = Buffer.from(input(buffer));
      const pem = /-----BEGIN (?:X509 |TRUSTED )?CERTIFICATE-----([^]*?)-----END/.exec(bytes.toString('latin1'));
      if (pem) bytes = Buffer.from(pem[1].replace(/\s+/g, ''), 'base64');
      else if (bytes[0] !== 0x30) fail('ERR_OSSL_PEM_NO_START_LINE', 'error:0480006C:PEM routines::no start line');
      certs.set(this, parseCert(Buffer.from(bytes)));
    }
    get version() { return Number(certOf(this).version[0]) + 1; }
    get subjectName() { const cert = certOf(this); return { raw: Buffer.from(cert.subject.raw), rdns: rdnsOf(cert.subject) }; }
    get issuerName() { const cert = certOf(this); return { raw: Buffer.from(cert.issuer.raw), rdns: rdnsOf(cert.issuer) }; }
    get extensions() { return certOf(this).extensions.map(({ oid, critical, value }) => ({ oid, critical, value: Buffer.from(value) })); }
    get tbs() { return Buffer.from(certOf(this).tbs.raw); }
    get signature() { const cert = certOf(this); return { algorithm: { oid: cert.algorithm, parameters: cert.parameters && Buffer.from(cert.parameters) }, value: Buffer.from(cert.signature) }; }
    checkHost(name, o) {
      if (typeof name !== 'string') throw typeError('name', 'of type string', name);
      const cert = certOf(this), dns = altNames(cert).filter(([kind]) => kind === 'DNS').map(([, text]) => text);
      const names = dns.length && o?.subject !== 'always' ? dns : o?.subject === 'never' ? [] : rdnsOf(cert.subject).flat().filter(({ oid }) => oid === '2.5.4.3').map(({ value }) => value);
      return names.find(pattern => typeof pattern === 'string' && (o?.wildcards === false ? pattern.toLowerCase() === name.toLowerCase() : hostMatch(pattern, name)));
    }
    checkEmail(email, o) {
      if (typeof email !== 'string') throw typeError('email', 'of type string', email);
      const cert = certOf(this), emails = altNames(cert).filter(([kind]) => kind === 'email').map(([, text]) => text);
      const names = emails.length && o?.subject !== 'always' ? emails : o?.subject === 'never' ? [] : rdnsOf(cert.subject).flat().filter(({ oid }) => oid === '1.2.840.113549.1.9.1').map(({ value }) => value);
      return names.some(value => typeof value === 'string' && value.toLowerCase() === email.toLowerCase()) ? email : undefined;
    }
    checkIP(ip) {
      if (typeof ip !== 'string') throw typeError('ip', 'of type string', ip);
      // The form of OpenSSL: IPv6 groups in upper-case hex without leading zeros.
      const parse = text => !text.includes(':') ? (/^\d+\.\d+\.\d+\.\d+$/.test(text) ? text.split('.').map(Number).join('.') : null) : (() => { const [head, tail] = text.split('::'), part = value => value ? value.split(':').map(x => parseInt(x, 16).toString(16).toUpperCase()) : []; const a = part(head), b = part(tail); return tail === undefined ? a.join(':') : [...a, ...Array(8 - a.length - b.length).fill('0'), ...b].join(':'); })();
      const wanted = parse(ip);
      return wanted && altNames(certOf(this)).some(([kind, text]) => kind === 'IP Address' && text === wanted) ? ip : undefined;
    }
    checkIssued(other) { if (!certs.has(other)) throw typeError('otherCert', 'an instance of X509Certificate', other); return certOf(this).issuer.raw.equals(certOf(other).subject.raw); }
    checkPrivateKey(key) {
      if (keys.get(key)?.type !== 'private') fail('ERR_INVALID_ARG_VALUE', `The argument 'pkey' must be a private key. Received ${inspect(key)}`, TypeError);
      return encode(publicOf(keys.get(key)), 'spki').equals(certOf(this).key.raw);
    }
    verify(key) {
      if (keys.get(key)?.type !== 'public') fail('ERR_INVALID_ARG_VALUE', `The argument 'pkey' must be a public key. Received ${inspect(key)}`, TypeError);
      // As OpenSSL: the two algorithm fields must be the same, and the algorithm must be one of the key type.
      const cert = certOf(this), kind = keys.get(key).kind, id = cert.algorithm;
      if (!signatureIds[id] || !cert.inner.equals(cert.outer)) return false;
      if (id.startsWith('1.2.840.113549.1.1.') ? kind !== (id.endsWith('.10') ? 'rsa-pss' : 'rsa') && !(id.endsWith('.10') && kind === 'rsa') : id.startsWith('1.2.840.10045.4.') ? kind !== 'ec' : kind !== 'ed25519') return false;
      try {
        if (!id.endsWith('.10')) return signature(signatureIds[id][1], cert.tbs.raw, key, cert.signature);
        const pss = pssOf(cert.parameters && der(cert.parameters)) ?? {};
        return pss.mgf1 === pss.hash && signature(pss.hash, cert.tbs.raw, { key, padding: 6, saltLength: pss.salt }, cert.signature);
      } catch { return false; }
    }
    toString() { return pemOf(certOf(this)); }
    toJSON() { return pemOf(certOf(this)); }
    toLegacyObject() { return legacyOf(certOf(this)); }
    [Symbol.for('nodejs.util.inspect.custom')](depth, options, inspect) {
      const cert = certOf(this), names = ['subject', 'subjectAltName', 'issuer', 'infoAccess', 'validFrom', 'validTo', 'validFromDate', 'validToDate', 'fingerprint', 'fingerprint256', 'fingerprint512', 'keyUsage', 'serialNumber', 'signatureAlgorithm', 'signatureAlgorithmOid'];
      return `X509Certificate ${inspect(Object.fromEntries(names.map(name => [name, certFields[name](cert)])), { ...options, depth })}`;
    }
  }
  for (const name in certFields) Object.defineProperty(X509Certificate.prototype, name, { get() { return certFields[name](certOf(this)); }, configurable: true });
  const randomBytes = (size, callback) => {
    if (typeof size !== 'number') throw typeError('size', 'of type number', size);
    if (!(size >= 0 && size <= 2147483647)) throw rangeError('size', '>= 0 && <= 2147483647', size);
    if (callback !== undefined && typeof callback !== 'function') throw typeError('callback', 'of type function', callback);
    const result = fill(Buffer.allocUnsafe(size));
    if (!callback) return result;
    queueMicrotask(() => callback(null, result));
  };
  let randomWarned = false;
  function deprecatedRandom(size, callback) {
    if (!randomWarned) { randomWarned = true; globalThis.process?.emitWarning?.('crypto.pseudoRandomBytes is deprecated.', 'DeprecationWarning', 'DEP0115'); }
    return randomBytes(size, callback);
  }
  // SPKAC of Netscape: the public key and challenge, the signature algorithm and the signature. Bad input gives null.
  const spkac = value => {
    if (typeof value !== 'string' && !ArrayBuffer.isView(value) && !(value instanceof ArrayBuffer)) throw typeError('spkac', 'of type string or an instance of ArrayBuffer, Buffer, TypedArray, or DataView', value);
    const bytes = Buffer.from(input(value));
    if (bytes.length > 2147483647) throw rangeError('spkac.byteLength', '<= 2147483647', bytes.length);
    try {
      const [signed, algorithm, signature] = nodes(der(Buffer.from(bytes.toString('latin1').trim(), 'base64'))[1]), [key, challenge] = nodes(signed.value);
      return { signed: signed.raw, key: certKey({ key }), challenge: challenge.value, algorithm: oidText(nodes(algorithm.value)[0].value), signature: signature.value.subarray(1) };
    } catch { return null; }
  };
  const certificate = {
    verifySpkac(value) { const data = spkac(value); try { return !!data && signature(signatureIds[data.algorithm]?.[1] ?? null, data.signed, data.key, data.signature); } catch { return false; } },
    exportPublicKey(value) { const data = spkac(value); return data ? Buffer.from(data.key.export({ type: 'spki', format: 'pem' })) : ''; },
    exportChallenge(value) { const data = spkac(value); return data ? Buffer.from(data.challenge) : ''; },
  };
  function Certificate() { if (!new.target) return new Certificate(); }
  Object.assign(Certificate, certificate);
  Object.assign(Certificate.prototype, certificate);
  // As in Node.js, these classes also work without `new`.
  const deprecated = (Class, message, code) => {
    let warned = false;
    const warn = () => { if (!warned) { warned = true; globalThis.process?.emitWarning?.(message, 'DeprecationWarning', code); } };
    const proxy = new Proxy(Class, { apply: (target, self, args) => (warn(), new target(...args)), construct: (target, args, next) => (warn(), Reflect.construct(target, args, next === proxy ? target : next)) });
    return proxy;
  };
  const callable = Class => { const proxy = new Proxy(Class, { apply: (target, self, args) => new target(...args) }); Class.prototype.constructor = proxy; return proxy; };
  const crypto = {
    webcrypto, subtle: webcrypto.subtle, getRandomValues: array => webcrypto.getRandomValues(array),
    Hash: deprecated(Hash, 'crypto.Hash constructor is deprecated.', 'DEP0179'), Hmac: deprecated(Hmac, 'crypto.Hmac constructor is deprecated.', 'DEP0181'), Cipheriv: callable(Cipheriv), Decipheriv: callable(Decipheriv), getCipherInfo,
    createHash: (algorithm, options) => new Hash(algorithm, options),
    createHmac: (algorithm, secret, options) => new Hmac(algorithm, secret, options),
    hash: (algorithm, data, options) => {
      if (options !== undefined && typeof options !== 'string' && (typeof options !== 'object' || options === null)) throw typeError('options', 'of type object', options);
      const encoding = (typeof options === 'string' ? options : options?.outputEncoding) ?? 'hex';
      if (typeof algorithm !== 'string') throw typeError('algorithm', 'of type string', algorithm);
      if (typeof data !== 'string' && !ArrayBuffer.isView(data)) throw typeError('input', 'of type string or an instance of Buffer, TypedArray, or DataView', data);
      if (encoding !== 'buffer') {
        if (typeof encoding !== 'string') throw typeError('outputEncoding', 'of type string', encoding);
        if (!Buffer.isEncoding(encoding)) fail('ERR_INVALID_ARG_VALUE', `The argument 'outputEncoding' is invalid. Received ${inspect(encoding)}`, TypeError);
      }
      const name = digest(algorithm), length = outputLength(name, typeof options === 'object' ? options : undefined, length => { throw new Error(`Output length ${length} is invalid for ${name}, which does not support XOF`); });
      if (length === undefined) return encoded(output(codec.digest(name, input(data), null)), encoding);
      const id = sync('hash.new', name, null, length);
      sync('hash.update', id, input(data));
      return encoded(output(sync('hash.digest', id)), encoding);
    },
    getHashes: () => [...hashes],
    getCiphers: () => [...ciphers.flatMap(([name, , , , alias]) => alias ? [name, alias] : [name]), 'aes128', 'aes192', 'aes256'].sort(),
    getFips: () => 0,
    // There is no FIPS provider.
    setFips: value => { if (value) fail('ERR_FEATURE_UNAVAILABLE_ON_PLATFORM', 'FIPS mode is not available'); },
    setEngine: (id, flags) => { if (typeof id !== 'string') throw typeError('id', 'of type string', id); if (flags !== undefined) int32(flags, 'flags', -2147483648); fail('ERR_CRYPTO_ENGINE_UNKNOWN', `Engine "${id}" was not found`); },
    secureHeapUsed: () => ({ total: 0, used: 0, utilization: NaN, min: 2 }),
    getCurves: () => ['prime256v1', 'secp384r1', 'secp521r1'],
    KeyObject, Sign: callable(Sign), Verify: callable(Verify), ECDH: callable(ECDH),
    createECDH: curve => new ECDH(curve), X509Certificate, Certificate,
    DiffieHellman: callable(DiffieHellman), DiffieHellmanGroup: callable(DiffieHellmanGroup),
    createDiffieHellman: (...args) => new DiffieHellman(...args),
    getDiffieHellman: name => new DiffieHellmanGroup(name), createDiffieHellmanGroup: name => new DiffieHellmanGroup(name),
    generatePrimeSync: (size, o) => generatePrime(primeArgs(size, o)),
    generatePrime(size, o, callback) {
      if (typeof o === 'function') [o, callback] = [undefined, o];
      const args = primeArgs(size, o);
      if (typeof callback !== 'function') throw typeError('callback', 'of type function', callback);
      if (args[3] !== undefined) return void later(callback, () => generatePrime(args));
      asyncCall('prime', size, args[1]).then(result => globalThis.process.nextTick(callback, null, primeResult(output(result), args[2])), error => globalThis.process.nextTick(callback, error));
    },
    checkPrimeSync: (candidate, o) => isPrime(checkPrimeArgs(candidate, o)),
    checkPrime(candidate, o, callback) {
      if (typeof o === 'function') [o, callback] = [undefined, o];
      const bytes = checkPrimeArgs(candidate, o);
      if (typeof callback !== 'function') throw typeError('callback', 'of type function', callback);
      later(callback, () => isPrime(bytes));
    },
    // RSASVE of NIST SP 800-56B, the only KEM of OpenSSL 3.0.
    encapsulate: (key, callback) => kem(callback, key, 'public', null, value => {
      const k = Math.ceil(bits(value) / 8), n = bigOf(value.n), z = Buffer.alloc(k);
      do { fill(z); z[0] &= 0xff >> (8 * k - bits(value)); } while (!(bigOf(z) > 1n && bigOf(z) < n - 1n));
      return { sharedKey: z, ciphertext: pad(rsaRaw(value, false, z), k) };
    }, 'Encapsulation failed'),
    decapsulate: (key, ciphertext, callback) => kem(callback, key, 'private', ciphertext, (value, bytes) => {
      const k = Math.ceil(bits(value) / 8), c = bigOf(bytes);
      if (bytes.length !== k || !(c > 1n && c < bigOf(value.n) - 1n)) throw 0;
      return pad(rsaRaw(value, true, bytes), k);
    }, 'Decapsulation failed'),
    diffieHellman: (o, callback) => { if (callback === undefined) return diffieHellman(o); if (typeof callback !== 'function') throw typeError('callback', 'of type function', callback); later(callback, () => diffieHellman(o)); },
    publicEncrypt: rsaCipher(false, false), privateDecrypt: rsaCipher(true, true), privateEncrypt: rsaCipher(false, true), publicDecrypt: rsaCipher(true, false),
    createSecretKey: (value, encoding) => wrap({ type: 'secret', key: secret(value, encoding) }),
    createPublicKey: value => {
      const object = keys.has(value) ? value : keys.has(value?.key) ? value.key : null;
      if (object && keys.get(object).type !== 'private') fail('ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE', `Invalid key object type ${keys.get(object).type}, expected private.`, TypeError);
      return wrap(load(value, 'public'));
    },
    createPrivateKey: value => {
      const object = keys.has(value) ? value : keys.has(value?.key) ? value.key : null;
      if (object) throw typeError('key', 'of type string or an instance of ArrayBuffer, Buffer, TypedArray, DataView, or URL', object);
      return wrap(load(value, 'private'));
    },
    createSign: (algorithm, o) => new Sign(algorithm, o),
    createVerify: (algorithm, o) => new Verify(algorithm, o),
    sign: (algorithm, data, key, callback) => callback ? later(callback, () => signature(algorithm, data, key)) : signature(algorithm, data, key),
    verify: (algorithm, data, key, value, callback) => callback ? later(callback, () => signature(algorithm, data, key, value)) : signature(algorithm, data, key, value),
    generateKeyPairSync,
    // As in Node.js, bad arguments throw at once. An RSA key comes from the blocking pool.
    generateKeyPair: (type, o, callback) => {
      if (typeof o === 'function') [o, callback] = [undefined, o];
      if (typeof callback !== 'function') throw typeError('callback', 'of type function', callback);
      o = keygenOptions(type, o);
      const done = (error, pair) => globalThis.process.nextTick(() => error ? callback(error) : callback(null, pair.publicKey, pair.privateKey));
      if (type !== 'rsa' && type !== 'rsa-pss') return void done(null, generateKeyPairSync(type, o));
      // As in Node.js, OpenSSL errors go to the callback.
      let args;
      try { args = rsaArgs(type, o); } catch (error) { if (error.code && !error.code.startsWith('ERR_OSSL')) throw error; return void done(error); }
      asyncCall('keygen', 'rsa', ...args).then(parts => { let pair; try { pair = generateKeyPairSync(type, o, parts); } catch (error) { return done(error); } done(null, pair); }, done);
    },
    generateKeySync,
    generateKey: (type, o, callback) => {
      if (typeof o === 'function') [o, callback] = [undefined, o];
      if (typeof callback !== 'function') throw typeError('callback', 'of type function', callback);
      const key = generateKeySync(type, o);
      queueMicrotask(() => callback(null, key));
    },
    hkdfSync: (...args) => arrayBuffer(sync('hkdf', ...hkdf(...args))),
    hkdf: (name, ikm, salt, info, length, callback) => { const args = hkdf(name, ikm, salt, info, length); if (typeof callback !== 'function') throw typeError('callback', 'of type function', callback); asyncCall('hkdf', ...args).then(result => globalThis.process.nextTick(callback, null, arrayBuffer(result)), error => globalThis.process.nextTick(callback, error)); },
    scryptSync: (...args) => { try { return output(sync('scrypt', ...scrypt(...args))); } catch (error) { throw scryptError(error); } },
    scrypt: (password, salt, length, o, callback) => {
      if (typeof o === 'function') [o, callback] = [undefined, o];
      const args = scrypt(password, salt, length, o);
      if (typeof callback !== 'function') throw typeError('callback', 'of type function', callback);
      asyncCall('scrypt', ...args).then(result => globalThis.process.nextTick(callback, null, output(result)), error => globalThis.process.nextTick(callback, scryptError(error)));
    },
    timingSafeEqual: (a, b) => { a = input(a); b = input(b); if (a.length !== b.length) throw Object.assign(new RangeError('Input buffers must have the same byte length'), { code: 'ERR_CRYPTO_TIMING_SAFE_EQUAL_LENGTH' }); return codec.equal(a, b); },
    constants: { OPENSSL_VERSION_NUMBER: 0x30000100, RSA_PKCS1_PADDING: 1, RSA_NO_PADDING: 3, RSA_PKCS1_OAEP_PADDING: 4, RSA_X931_PADDING: 5, RSA_PKCS1_PSS_PADDING: 6, RSA_PSS_SALTLEN_DIGEST: -1, RSA_PSS_SALTLEN_MAX_SIGN: -2, RSA_PSS_SALTLEN_AUTO: -2, POINT_CONVERSION_COMPRESSED: 2, POINT_CONVERSION_UNCOMPRESSED: 4, POINT_CONVERSION_HYBRID: 6, DH_CHECK_P_NOT_SAFE_PRIME: 2, DH_CHECK_P_NOT_PRIME: 1, DH_UNABLE_TO_CHECK_GENERATOR: 4, DH_NOT_SUITABLE_GENERATOR: 8 },
    createCipheriv: (algorithm, secret, iv, options) => new Cipheriv(algorithm, secret, iv, options),
    createDecipheriv: (algorithm, secret, iv, options) => new Decipheriv(algorithm, secret, iv, options),
    pbkdf2Sync: (...args) => output(sync('pbkdf2', ...pbkdf2(...args))),
    pbkdf2: (password, salt, iterations, length, name, callback) => {
      if (typeof name === 'function') [name, callback] = [undefined, name];
      const args = pbkdf2(password, salt, iterations, length, name);
      if (typeof callback !== 'function') throw typeError('callback', 'of type function', callback);
      asyncCall('pbkdf2', ...args).then(result => globalThis.process.nextTick(callback, null, output(result)), error => globalThis.process.nextTick(callback, error));
    },
    randomUUID(o) {
      if (o !== undefined && (typeof o !== 'object' || o === null || Array.isArray(o))) throw typeError('options', 'of type object', o);
      if (o?.disableEntropyCache !== undefined && typeof o.disableEntropyCache !== 'boolean') throw typeError('options.disableEntropyCache', 'of type boolean', o.disableEntropyCache);
      return webcrypto.randomUUID();
    },
    randomUUIDv7(o) {
      crypto.randomUUID(o);
      const bytes = fill(Buffer.alloc(16));
      bytes.writeUIntBE(Date.now(), 0, 6); bytes[6] = bytes[6] & 0x0f | 0x70; bytes[8] = bytes[8] & 0x3f | 0x80;
      const hex = bytes.toString('hex');
      return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
    },
    randomFillSync: fill, randomBytes,
    randomFill(target, offset, size, callback) {
      if (typeof offset === 'function') [offset, callback] = [undefined, offset];
      else if (typeof size === 'function') [size, callback] = [undefined, size];
      if (typeof callback !== 'function') throw typeError('callback', 'of type function', callback);
      fill(target, offset, size);
      queueMicrotask(() => callback(null, target));
    },
    randomInt(min, max, callback) {
      const one = max === undefined || typeof max === 'function';
      if (one) [min, max, callback] = [0, min, max];
      if (callback !== undefined && typeof callback !== 'function') throw typeError('callback', 'of type function', callback);
      if (!Number.isSafeInteger(min)) throw typeError('min', 'a safe integer', min);
      if (!Number.isSafeInteger(max)) throw typeError('max', 'a safe integer', max);
      if (max <= min) throw rangeError('max', `greater than the value of "min" (${min})`, max);
      if (max - min > 0xffffffffffff) throw rangeError(one ? 'max' : 'max - min', '<= 281474976710655', max - min);
      const range = max - min, limit = 2 ** 48 - 2 ** 48 % range, words = new Uint16Array(3);
      let value;
      do { webcrypto.getRandomValues(words); value = words[0] * 2 ** 32 + words[1] * 2 ** 16 + words[2]; } while (value >= limit);
      if (!callback) return min + value % range;
      queueMicrotask(() => callback(null, min + value % range));
    },
  };
  Object.defineProperty(crypto, 'fips', { get: crypto.getFips, set: crypto.setFips });
  crypto.generateKeyPair[Symbol.for('nodejs.util.promisify.custom')] = (type, o) => new Promise((resolve, reject) => crypto.generateKeyPair(type, o, (error, publicKey, privateKey) => error ? reject(error) : resolve({ publicKey, privateKey })));
  // As in Node.js, the deprecated names are not enumerable.
  for (const name of ['pseudoRandomBytes', 'prng', 'rng']) Object.defineProperty(crypto, name, { value: deprecatedRandom, writable: true, configurable: true });
  const keyEquals = KeyObject.prototype.equals;
  return {
    get zlib() { return zlibMade ??= makeZlib(); }, readline, crypto, isKeyObject: value => keys.has(value),
    // A KeyObject goes to other threads as its DER or secret bytes.
    keyWire: {
      equal: (a, b) => keys.has(a) && keys.has(b) && keyEquals.call(a, b),
      encode: key => { const data = keys.get(key); return [data.type, (data.type === 'secret' ? data.key : encode(data, data.type === 'public' ? 'spki' : 'pkcs8')).toString('base64')]; },
      decode: ([type, bytes]) => { const key = Buffer.from(bytes, 'base64'); return wrap(type === 'secret' ? { type, key } : load({ key, format: 'der', type: type === 'public' ? 'spki' : 'pkcs8' }, type)); },
    },
    // The parsed certificate in the form of tls getPeerCertificate(), from DER bytes.
    certificateDetails: der => legacyOf(parseCert(Buffer.from(der))),
  };
};
