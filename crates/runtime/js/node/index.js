globalThis.__omappNode = (call, EventEmitter, { inspect, format, formatWithOptions, deepEqual }, info, codec, each) => {
  const windows = info.platform === 'win32';
  // Results are new arrays. Reading `.buffer` of a new array allocates an ArrayBuffer.
  const bytes = data => Object.getPrototypeOf(data) === Uint8Array.prototype ? Object.setPrototypeOf(data, Buffer.prototype) : new FastBuffer(data.buffer, data.byteOffset, data.byteLength);
  // Own byte arrays skip `subarray()`: it allocates an ArrayBuffer, and subclasses run species code. Empty ones may be detached.
  // A brand check, as in Node.js: an object can have Uint8Array.prototype in its chain and not be one.
  const typedTag = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), Symbol.toStringTag).get, isU8 = value => typedTag.call(value) === 'Uint8Array', typedLength = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(Uint8Array.prototype), 'length').get;
  const plain = value => { if (!(value instanceof Uint8Array) || !value.length) return false; const proto = Object.getPrototypeOf(value); return proto === Buffer.prototype || proto === Uint8Array.prototype; };
  const view = (value, encoding) => typeof value === 'string' ? Buffer.from(value, encoding) : plain(value) ? value : ArrayBuffer.isView(value) ? new Uint8Array(value.buffer, value.byteOffset, value.byteLength) : Buffer.from(value);
  const encodeKinds = { __proto__: null, utf8: 0, latin1: 1, ascii: 1, utf16le: 2 }, decodeKinds = { __proto__: null, utf8: 0, latin1: 1, ascii: 2, utf16le: 3 };
  const error = (Type, code, message) => Object.assign(new Type(message), { code });
  const received = value => { if (value == null) return String(value); if (typeof value === 'function') return `function ${value.name}`; if (typeof value === 'object') return value.constructor?.name ? `an instance of ${value.constructor.name}` : inspect(value, { depth: -1 }); if (typeof value !== 'string') return `type ${typeof value} (${inspect(value)})`; if (value.length > 28) value = value.slice(0, 25) + '...'; return `type string (${value.includes("'") ? JSON.stringify(value) : `'${value}'`})`; };
  const typeError = (name, types, value) => error(TypeError, 'ERR_INVALID_ARG_TYPE', `The ${name.endsWith(' argument') ? name : `"${name}" ${name.includes('.') ? 'property' : 'argument'}`} must be ${types}. Received ${received(value)}`);
  const separated = value => String(value).replace(/\B(?=(\d{3})+$)/g, '_');
  const rangeError = (name, range, value) => error(RangeError, 'ERR_OUT_OF_RANGE', `The value of "${name}" is out of range. It must be ${range}. Received ${typeof value === 'bigint' ? (value > 2n ** 32n || value < -(2n ** 32n) ? separated(value) : value) + 'n' : Number.isInteger(value) && Math.abs(value) > 2 ** 32 ? separated(value) : inspect(value)}`);
  const integer = (value, name, min = 0, max = kMaxLength) => { if (typeof value !== 'number') throw typeError(name, 'of type number', value); if (!Number.isInteger(value)) throw rangeError(name, 'an integer', value); if (value < min || value > max) throw rangeError(name, `>= ${min} && <= ${max}`, value); return value; };
  const kMaxLength = 2 ** 32 - 1, bufferTypes = 'an instance of Buffer or Uint8Array';
  const encodings = { __proto__: null, utf8: 'utf8', 'utf-8': 'utf8', ucs2: 'utf16le', 'ucs-2': 'utf16le', utf16le: 'utf16le', 'utf-16le': 'utf16le', latin1: 'latin1', binary: 'latin1', base64: 'base64', base64url: 'base64url', hex: 'hex', ascii: 'ascii' };
  const normalize = encoding => encoding == null ? 'utf8' : encodings[encoding] ?? encodings[String(encoding).toLowerCase()];
  const encodingOf = encoding => { const value = encoding === null ? undefined : normalize(encoding); if (!value) throw error(TypeError, 'ERR_UNKNOWN_ENCODING', `Unknown encoding: ${encoding}`); return value; };
  const encode = (value, encoding = 'utf8') => {
    // Native decoders reject input Node accepts: stop at invalid hex pairs and skip non-base64 characters.
    if (encoding === 'hex') { try { return Uint8Array.fromHex(value.length & 1 ? value.slice(0, -1) : value); } catch { return Uint8Array.fromHex(value.match(/^(?:[\da-f]{2})*/i)[0]); } }
    if (encoding === 'base64' || encoding === 'base64url') { try { return Uint8Array.fromBase64(value, { alphabet: encoding }); } catch {} try { return Uint8Array.fromBase64(value, { alphabet: encoding === 'base64' ? 'base64url' : 'base64' }); } catch {} const pad = value.indexOf('='); let text = (pad < 0 ? value : value.slice(0, pad)).replace(/[^\w+/-]|_/g, c => c === '_' ? '/' : '').replace(/-/g, '+'); if (text.length % 4 === 1) text = text.slice(0, -1); return Uint8Array.fromBase64(text); }
    return codec.encode(value, encodeKinds[encoding]);
  };
  const decode = (data, encoding, start, end) => {
    if (encoding === 'hex' || encoding === 'base64' || encoding === 'base64url') {
      if (start || end < data.length) data = data.subarray(start, end);
      return long(encoding === 'hex' ? data.toHex() : data.toBase64({ alphabet: encoding, omitPadding: encoding === 'base64url' }));
    }
    try { return long(start === undefined ? codec.decode(data, decodeKinds[encoding]) : codec.decode(data, decodeKinds[encoding], false, false, start, end)); } catch (cause) { throw cause instanceof RangeError ? tooLong() : cause; }
  };
  // The limit of Node.js. The engine can have a lower one, where it throws a RangeError.
  const kStringMaxLength = 2 ** 29 - 24;
  const tooLong = () => error(Error, 'ERR_STRING_TOO_LONG', `Cannot create a string longer than 0x${kStringMaxLength.toString(16)} characters`);
  const long = text => { if (text.length > kStringMaxLength) throw tooLong(); return text; };
  const bounds = (value, length, type) => { if (Math.floor(value) !== value) { if (typeof value !== 'number') throw typeError(type || 'offset', 'of type number', value); throw rangeError(type || 'offset', 'an integer', value); } if (length < 0) throw error(RangeError, 'ERR_BUFFER_OUT_OF_BOUNDS', 'Attempt to access memory outside buffer bounds'); throw rangeError(type || 'offset', `>= ${type ? 1 : 0} and <= ${length}`, value); };
  const at = (buffer, offset, size) => { if (typeof offset !== 'number') throw typeError('offset', 'of type number', offset); if (buffer[offset] === undefined || buffer[offset + size - 1] === undefined) bounds(offset, buffer.length - size); return offset; };
  const width = size => size >= 1 && size <= 6 && Number.isInteger(size) ? size : bounds(size, 6, 'byteLength');
  const limit = (value, min, max, size) => { if (value > max || value < min) { const n = typeof min === 'bigint' ? 'n' : ''; throw rangeError('value', size <= 4 ? `>= ${min}${n} and <= ${max}${n}` : min == 0 ? `>= 0${n} and < 2${n} ** ${size * 8}${n}` : `>= -(2${n} ** ${size * 8 - 1}${n}) and < 2${n} ** ${size * 8 - 1}${n}`, value); } };
  const offsetOf = (value, name, max) => { if (value === undefined) return; value = Number.isInteger(value) ? value : +value >= Number.MIN_SAFE_INTEGER && +value <= Number.MAX_SAFE_INTEGER ? Math.floor(+value) : 0; if (value < 0 || value > max) throw rangeError(name, max === Infinity ? '>= 0' : `>= 0 && <= ${max}`, value); return value; };
  const search = (buffer, value, offset, end, encoding, last) => {
    if (!ArrayBuffer.isView(buffer)) throw typeError('buffer', 'an instance of Buffer, TypedArray, or DataView', buffer);
    if (typeof offset === 'string') { encoding = offset; offset = end = undefined; } else if (typeof end === 'string') { encoding = end; end = undefined; }
    offset = Math.trunc(Math.min(Math.max(offset, -0x80000000), 0x7fffffff));
    if (Number.isNaN(offset)) offset = last ? buffer.length : 0;
    if (offset < 0) offset += buffer.length;
    // Matches end at `end` or before.
    if (end !== undefined && !(end >= buffer.length)) buffer = buffer.subarray(0, Math.max(Math.trunc(end) || 0, 0));
    if (typeof value === 'number') return last ? (offset < 0 ? -1 : Uint8Array.prototype.lastIndexOf.call(buffer, value >>> 0 & 255, offset)) : Uint8Array.prototype.indexOf.call(buffer, value >>> 0 & 255, Math.max(offset, 0));
    let needle;
    if (typeof value === 'string') needle = encode(value, encodingOf(encoding));
    else if (value instanceof Uint8Array) needle = value;
    else throw typeError('value', 'one of type number or string or an instance of Buffer or Uint8Array', value);
    if (!needle.length) return Math.min(Math.max(offset, 0), buffer.length);
    if (last && offset < 0) return -1;
    if (encoding === undefined || normalize(encoding) !== 'utf16le') return codec.indexOf(buffer, needle, Math.max(offset, 0), last);
    // UTF-16 code units start at even bytes.
    if (buffer.length < 2 || needle.length < 2) return -1;
    for (let from = Math.max(offset, 0); from >= 0;) { const found = codec.indexOf(buffer, needle, from, last); if (found < 0 || !(found & 1)) return found; from = last ? found - 1 : found + 1; }
    return -1;
  };
  const size = value => { if (typeof value !== 'number') throw typeError('size', 'of type number', value); if (!(value >= 0 && value <= kMaxLength)) throw rangeError('size', `>= 0 && <= ${kMaxLength}`, value); return value; };
  const compare = (a, b) => {
    if (a.length + b.length > 64) return codec.compare(a, b);
    const n = Math.min(a.length, b.length);
    for (let i = 0; i < n; i++) if (a[i] !== b[i]) return a[i] < b[i] ? -1 : 1;
    return a.length < b.length ? -1 : a.length > b.length ? 1 : 0;
  };
  // Copy short ASCII strings directly: a native call and view cost 3x more.
  // Little-endian on all targets. Floats and 64-bit integers pass through these bytes: a DataView per call costs 15x more.
  const scratch = new Uint8Array(32), f32 = new Float32Array(scratch.buffer, 0, 1), f64 = new Float64Array(scratch.buffer, 0, 1), i64 = new BigInt64Array(scratch.buffer, 0, 1), u64 = new BigUint64Array(scratch.buffer, 0, 1);
  const short = text => { if (text.length > 32) return false; for (let i = 0; i < text.length; i++) if (text.charCodeAt(i) > 127) return false; return true; };
  // As in Node.js, `Buffer` is a function that works with and without `new`, and buffers are made by this class.
  class FastBuffer extends Uint8Array {
    static from(value, encoding, length) {
      if (typeof value === 'string') {
        encoding = typeof encoding === 'string' && encoding ? encodingOf(encoding) : 'utf8';
        if ((encoding === 'utf8' || encoding === 'latin1' || encoding === 'ascii') && short(value)) { const out = new FastBuffer(value.length); for (let i = 0; i < value.length; i++) out[i] = value.charCodeAt(i); return out; }
        return Object.setPrototypeOf(encode(value, encoding), Buffer.prototype);
      }
      if (typeof value === 'object' && value !== null) {
        if (types.isAnyArrayBuffer(value)) {
          const offset = +encoding || 0, max = value.byteLength - offset;
          if (max < 0) throw error(RangeError, 'ERR_BUFFER_OUT_OF_BOUNDS', '"offset" is outside of buffer bounds');
          if (length === undefined) length = max; else if ((length = +length) > 0) { if (length > max) throw error(RangeError, 'ERR_BUFFER_OUT_OF_BOUNDS', '"length" is outside of buffer bounds'); } else length = 0;
          return new FastBuffer(value, offset, length);
        }
        const primitive = value.valueOf?.();
        if (primitive != null && primitive !== value && (typeof primitive === 'string' || typeof primitive === 'object')) return Buffer.from(primitive, encoding, length);
        if (value.length !== undefined || types.isAnyArrayBuffer(value.buffer)) return typeof value.length === 'number' ? new FastBuffer(value) : new FastBuffer(0);
        if (value.type === 'Buffer' && Array.isArray(value.data)) return new FastBuffer(value.data);
        if (typeof value[Symbol.toPrimitive] === 'function') { const text = value[Symbol.toPrimitive]('string'); if (typeof text === 'string') return Buffer.from(text, encoding); }
      }
      throw typeError('first argument', 'of type string or an instance of Buffer, ArrayBuffer, or Array or an Array-like Object', value);
    }
    static alloc(length, fill, encoding) { const out = new FastBuffer(size(length)); return fill === undefined || fill === 0 || !out.length ? out : out.fill(fill, 0, out.length, encoding); }
    static allocUnsafe(length) { return new FastBuffer(size(length)); }
    static of(...items) { return new FastBuffer(items); }
    static copyBytesFrom(view, offset, length) {
      if (!ArrayBuffer.isView(view) || view instanceof DataView) throw typeError('view', 'an instance of TypedArray', view);
      if (offset !== undefined) integer(offset, 'offset', 0, Number.MAX_SAFE_INTEGER);
      if (length !== undefined) integer(length, 'length', 0, Number.MAX_SAFE_INTEGER);
      const part = offset === undefined && length === undefined ? view : Object.getPrototypeOf(Uint8Array.prototype).slice.call(view, offset, length === undefined ? undefined : (offset ?? 0) + length);
      return Buffer.from(new Uint8Array(part.buffer, part.byteOffset, part.byteLength));
    }
    static allocUnsafeSlow(length) { return new FastBuffer(size(length)); }
    static isBuffer(value) { return value instanceof FastBuffer; }
    static isEncoding(value) { return typeof value === 'string' && value.length !== 0 && normalize(value) !== undefined; }
    static byteLength(value, encoding) {
      if (typeof value !== 'string') { if (ArrayBuffer.isView(value) || types.isAnyArrayBuffer(value)) return value.byteLength; throw typeError('string', 'of type string or an instance of Buffer or ArrayBuffer', value); }
      let length = value.length;
      encoding = encoding ? normalize(encoding) ?? 'utf8' : 'utf8';
      if (encoding === 'utf16le') return length * 2;
      if (encoding === 'hex') return length >>> 1;
      if (encoding === 'base64' || encoding === 'base64url') { if (value.charCodeAt(length - 1) === 61) length--; if (length > 1 && value.charCodeAt(length - 1) === 61) length--; return (length * 3) >>> 2; }
      return encoding === 'utf8' ? codec.utf8Length(value) : length;
    }
    // The length of the string that toString() gives, as in Node.js. UTF-8 decodes to count replacement characters right.
    static stringLength(value, encoding = 'utf8') {
      if ((!ArrayBuffer.isView(value) || value instanceof DataView) && !types.isAnyArrayBuffer(value)) throw typeError('input', 'an instance of ArrayBuffer, Buffer, or TypedArray', value);
      if (typeof encoding !== 'string') throw typeError('encoding', 'of type string', encoding);
      const kind = encodingOf(encoding), size = value.byteLength;
      if (!size) return 0;
      if (kind === 'utf8') return codec.decode(ArrayBuffer.isView(value) ? value : new Uint8Array(value), 0).length;
      return kind === 'utf16le' ? size >>> 1 : kind === 'hex' ? size * 2 : kind === 'base64' ? Math.ceil(size / 3) * 4 : kind === 'base64url' ? Math.ceil(size * 4 / 3) : size;
    }
    static concat(list, length) {
      if (!Array.isArray(list)) throw typeError('list', 'an instance of Array', list);
      if (!list.length) return new FastBuffer(0);
      for (let i = 0; i < list.length; i++) if (!isU8(list[i])) throw typeError(`list[${i}]`, bufferTypes, list[i]);
      length = length === undefined ? list.reduce((n, v) => n + typedLength.call(v), 0) : integer(length, 'length');
      const out = new FastBuffer(length);
      let offset = 0;
      for (const value of list) { if (offset >= length) break; const size = typedLength.call(value), n = Math.min(size, length - offset); out.set(n === size ? value : new Uint8Array(value.buffer, value.byteOffset, n), offset); offset += n; }
      return out;
    }
    static compare(a, b) { if (!isU8(a)) throw typeError('buf1', bufferTypes, a); if (!isU8(b)) throw typeError('buf2', bufferTypes, b); return compare(a, b); }
    toString(encoding, start, end) {
      // The length getter throws the TypeError of Node.js for an object that is not a typed array.
      if (!arguments.length) try { return long(codec.decodeText(this, false) ?? codec.decode(this, 0)); } catch (error) { typedLength.call(this); throw error; }
      const length = this.length;
      if (start <= 0) start = 0; else if (start >= length) return ''; else start = Math.trunc(start) || 0;
      if (end === undefined || end > length) end = length; else end = Math.trunc(end) || 0;
      return end <= start ? '' : plain(this) ? decode(this, encodingOf(encoding), start, end) : decode(start || end < length ? this.subarray(start, end) : this, encodingOf(encoding));
    }
    equals(other) { if (!isU8(other)) throw typeError('otherBuffer', bufferTypes, other); return this === other || compare(this, other) === 0; }
    compare(target, targetStart, targetEnd, start, end) {
      if (!isU8(target)) throw typeError('target', bufferTypes, target);
      targetStart = targetStart === undefined ? 0 : integer(targetStart, 'targetStart'); targetEnd = targetEnd === undefined ? target.length : integer(targetEnd, 'targetEnd', 0, target.length);
      start = start === undefined ? 0 : integer(start, 'sourceStart'); end = end === undefined ? this.length : integer(end, 'sourceEnd', 0, this.length);
      return start >= end ? (targetStart >= targetEnd ? 0 : -1) : targetStart >= targetEnd ? 1 : compare(this.subarray(start, end), target.subarray(targetStart, targetEnd));
    }
    // Uint8Array's own subarray() looks up the species constructor, which costs 3x a direct one.
    subarray(start, end) {
      const length = this.length;
      start = start === undefined ? 0 : (start = Math.trunc(start) || 0) < 0 ? Math.max(length + start, 0) : Math.min(start, length);
      end = end === undefined ? length : (end = Math.trunc(end) || 0) < 0 ? Math.max(length + end, 0) : Math.min(end, length);
      return new FastBuffer(this.buffer, this.byteOffset + start, Math.max(end - start, 0));
    }
    slice(start, end) { return this.subarray(start, end); }
    copy(target, targetStart, start, end) {
      if (ArrayBuffer.isView(target) && !isU8(target) && typedTag.call(target)) target = new Uint8Array(target.buffer, target.byteOffset, target.byteLength);
      else if (!isU8(target)) throw typeError('target', bufferTypes, target);
      targetStart = offsetOf(targetStart, 'targetStart', Infinity) ?? 0; start = offsetOf(start, 'sourceStart', this.length) ?? 0; end = offsetOf(end, 'sourceEnd', Infinity) ?? this.length;
      const n = Math.min(end, this.length, start + target.length - targetStart) - start;
      if (targetStart >= target.length || n <= 0) return 0;
      if (n > 32 || !plain(this)) { target.set(this.subarray(start, start + n), targetStart); return n; }
      for (let i = 0; i < n; i++) scratch[i] = this[start + i];
      for (let i = 0; i < n; i++) target[targetStart + i] = scratch[i];
      return n;
    }
    write(string, offset, length, encoding) {
      if (typeof string !== 'string') throw error(TypeError, 'ERR_INVALID_ARG_TYPE', 'argument must be a string');
      if (offset === undefined) { offset = 0; length = this.length; }
      else if (length === undefined && typeof offset === 'string') { encoding = offset; offset = 0; length = this.length; }
      else { integer(offset, 'offset', 0, this.length); const remaining = this.length - offset; if (length === undefined) length = remaining; else if (typeof length === 'string') { encoding = length; length = remaining; } else length = Math.min(integer(length, 'length', 0, this.length), remaining); }
      encoding = encoding ? encodingOf(encoding) : 'utf8';
      if ((encoding === 'utf8' || encoding === 'latin1' || encoding === 'ascii') && short(string)) { length = Math.min(length, string.length); for (let i = 0; i < length; i++) this[offset + i] = string.charCodeAt(i); return length; }
      const own = plain(this), target = own ? this : this.subarray(offset, offset + length);
      if (encoding === 'utf8') return own ? codec.encodeInto(string, this, offset, offset + length)[1] : codec.encodeInto(string, target)[1];
      let data = encode(encoding === 'utf16le' ? string.slice(0, length >> 1) : string, encoding);
      if (data.length > length) data = data.subarray(0, length);
      target.set(data, own ? offset : 0);
      return data.length;
    }
    fill(value, offset, end, encoding) {
      if (typeof value === 'string') {
        if (offset === undefined || typeof offset === 'string') { encoding = offset; offset = 0; end = this.length; } else if (typeof end === 'string') { encoding = end; end = this.length; }
        encoding = normalize(encoding) ?? (() => { throw typeof encoding === 'string' ? error(TypeError, 'ERR_UNKNOWN_ENCODING', `Unknown encoding: ${encoding}`) : typeError('encoding', 'of type string', encoding); })();
        if (!value.length) value = 0;
        else if (value.length === 1 && (encoding === 'latin1' || ((encoding === 'utf8' || encoding === 'ascii') && value.charCodeAt(0) < 128))) value = value.charCodeAt(0);
      }
      if (offset === undefined) { offset = 0; end = this.length; }
      else { integer(offset, 'offset'); end = end === undefined ? this.length : integer(end, 'end', 0, this.length); if (offset >= end) return this; }
      if (typeof value === 'number') return super.fill(value, offset, end);
      if (typeof value !== 'string' && !ArrayBuffer.isView(value)) return super.fill(Number(value) & 255, offset, end);
      const pattern = typeof value === 'string' ? encode(value, encoding) : view(value);
      if (!pattern.length) throw error(TypeError, 'ERR_INVALID_ARG_VALUE', `The argument 'value' is invalid. Received ${inspect(value)}`);
      if (pattern.length === 1) return super.fill(pattern[0], offset, end);
      this.set(pattern.subarray(0, Math.min(pattern.length, end - offset)), offset);
      for (let size = pattern.length; size < end - offset; size *= 2) this.copyWithin(offset + size, offset, offset + Math.min(size, end - offset - size));
      return this;
    }
    toJSON() { return { type: 'Buffer', data: Array.from(this) }; }
    [inspect.custom]() { const max = inspectMax, more = this.length - max; return `<${this.constructor.name} ${this.subarray(0, max).toHex().replace(/(..)(?!$)/g, '$1 ')}${more > 0 ? ` ... ${more} more byte${more > 1 ? 's' : ''}` : ''}>`; }
  }
  function Buffer(value, encodingOrOffset, length) {
    if (typeof value !== 'number') return FastBuffer.from(value, encodingOrOffset, length);
    if (typeof encodingOrOffset === 'string') throw typeError('string', 'of type string', value);
    return FastBuffer.alloc(value);
  }
  Buffer.prototype = FastBuffer.prototype;
  FastBuffer.prototype.constructor = Buffer;
  Object.setPrototypeOf(Buffer, Uint8Array);
  for (const name of Object.getOwnPropertyNames(FastBuffer)) if (typeof FastBuffer[name] === 'function') Object.defineProperty(Buffer, name, { value: FastBuffer[name], enumerable: true, writable: true, configurable: true });

  // Access up to 32-bit integers directly: a DataView per call costs 5x more.
  const check = (buffer, offset, size) => { if (typeof offset !== 'number' || buffer[offset] === undefined || buffer[offset + size - 1] === undefined) at(buffer, offset, size); };
  Object.assign(Buffer.prototype, {
    // Functions, not methods, as in Node.js: `new buffer.indexOf()` throws the error of a bad `this`.
    indexOf: function indexOf(value, offset, end, encoding) { return search(this, value, offset, end, encoding, false); },
    lastIndexOf: function lastIndexOf(value, offset, end, encoding) { return search(this, value, offset, end, encoding, true); },
    includes: function includes(value, offset, end, encoding) { return search(this, value, offset, end, encoding, false) !== -1; },
    readUInt8(o = 0) { check(this, o, 1); return this[o]; },
    readInt8(o = 0) { check(this, o, 1); return this[o] << 24 >> 24; },
    readUInt16LE(o = 0) { check(this, o, 2); return this[o] | this[o + 1] << 8; },
    readUInt16BE(o = 0) { check(this, o, 2); return this[o] << 8 | this[o + 1]; },
    readInt16LE(o = 0) { check(this, o, 2); return (this[o] | this[o + 1] << 8) << 16 >> 16; },
    readInt16BE(o = 0) { check(this, o, 2); return (this[o] << 8 | this[o + 1]) << 16 >> 16; },
    readUInt32LE(o = 0) { check(this, o, 4); return (this[o] | this[o + 1] << 8 | this[o + 2] << 16) + this[o + 3] * 0x1000000; },
    readUInt32BE(o = 0) { check(this, o, 4); return this[o] * 0x1000000 + (this[o + 1] << 16 | this[o + 2] << 8 | this[o + 3]); },
    readInt32LE(o = 0) { check(this, o, 4); return this[o] | this[o + 1] << 8 | this[o + 2] << 16 | this[o + 3] << 24; },
    readInt32BE(o = 0) { check(this, o, 4); return this[o] << 24 | this[o + 1] << 16 | this[o + 2] << 8 | this[o + 3]; },
    writeUInt8(v, o = 0) { v = +v; limit(v, 0, 255, 1); check(this, o, 1); this[o] = v; return o + 1; },
    writeInt8(v, o = 0) { v = +v; limit(v, -128, 127, 1); check(this, o, 1); this[o] = v; return o + 1; },
    writeUInt16LE(v, o = 0) { v = +v; limit(v, 0, 65535, 2); check(this, o, 2); this[o] = v; this[o + 1] = v >>> 8; return o + 2; },
    writeUInt16BE(v, o = 0) { v = +v; limit(v, 0, 65535, 2); check(this, o, 2); this[o] = v >>> 8; this[o + 1] = v; return o + 2; },
    writeInt16LE(v, o = 0) { v = +v; limit(v, -32768, 32767, 2); check(this, o, 2); this[o] = v; this[o + 1] = v >>> 8; return o + 2; },
    writeInt16BE(v, o = 0) { v = +v; limit(v, -32768, 32767, 2); check(this, o, 2); this[o] = v >>> 8; this[o + 1] = v; return o + 2; },
    writeUInt32LE(v, o = 0) { v = +v; limit(v, 0, 4294967295, 4); check(this, o, 4); this[o] = v; this[o + 1] = v >>> 8; this[o + 2] = v >>> 16; this[o + 3] = v >>> 24; return o + 4; },
    writeUInt32BE(v, o = 0) { v = +v; limit(v, 0, 4294967295, 4); check(this, o, 4); this[o] = v >>> 24; this[o + 1] = v >>> 16; this[o + 2] = v >>> 8; this[o + 3] = v; return o + 4; },
    writeInt32LE(v, o = 0) { v = +v; limit(v, -2147483648, 2147483647, 4); check(this, o, 4); this[o] = v; this[o + 1] = v >>> 8; this[o + 2] = v >>> 16; this[o + 3] = v >>> 24; return o + 4; },
    writeInt32BE(v, o = 0) { v = +v; limit(v, -2147483648, 2147483647, 4); check(this, o, 4); this[o] = v >>> 24; this[o + 1] = v >>> 16; this[o + 2] = v >>> 8; this[o + 3] = v; return o + 4; },
  });
  const bigLimit = (value, min, max, size) => { if (typeof value !== 'bigint') throw new TypeError('Cannot mix BigInt and other types, use explicit conversions'); limit(value, min, max, size); };
  for (const [suffix, array, size, min, max] of [['Float', f32, 4], ['Double', f64, 8], ['BigInt64', i64, 8, -(2n ** 63n), 2n ** 63n - 1n], ['BigUInt64', u64, 8, 0n, 2n ** 64n - 1n]]) {
    Buffer.prototype['read' + suffix + 'LE'] = function(offset = 0) { at(this, offset, size); for (let i = 0; i < size; i++) scratch[i] = this[offset + i]; return array[0]; };
    Buffer.prototype['read' + suffix + 'BE'] = function(offset = 0) { at(this, offset, size); for (let i = 0; i < size; i++) scratch[size - 1 - i] = this[offset + i]; return array[0]; };
    Buffer.prototype['write' + suffix + 'LE'] = function(value, offset = 0) { if (min !== undefined) bigLimit(value, min, max, size); at(this, offset, size); array[0] = value; if (offset + size > this.length) throw new TypeError('Underlying ArrayBuffer has been detached from the view or out-of-bounds'); for (let i = 0; i < size; i++) this[offset + i] = scratch[i]; return offset + size; };
    Buffer.prototype['write' + suffix + 'BE'] = function(value, offset = 0) { if (min !== undefined) bigLimit(value, min, max, size); at(this, offset, size); array[0] = value; if (offset + size > this.length) throw new TypeError('Underlying ArrayBuffer has been detached from the view or out-of-bounds'); for (let i = 0; i < size; i++) this[offset + i] = scratch[size - 1 - i]; return offset + size; };
  }
  for (const endian of ['LE', 'BE']) {
    const index = (offset, length, i) => offset + (endian === 'LE' ? i : length - 1 - i);
    Buffer.prototype['readUInt' + endian] = function(offset, length) { if (offset === undefined) throw typeError('offset', 'of type number', offset); width(length); at(this, offset, length); let value = 0; for (let i = length - 1; i >= 0; i--) value = value * 256 + this[index(offset, length, i)]; return value; };
    Buffer.prototype['readInt' + endian] = function(offset, length) { const value = Buffer.prototype['readUInt' + endian].call(this, offset, length); return value >= 2 ** (length * 8 - 1) ? value - 2 ** (length * 8) : value; };
    for (const signed of [false, true]) Buffer.prototype[(signed ? 'writeInt' : 'writeUInt') + endian] = function(value, offset, length) { const bits = width(length) * 8; value = +value; limit(value, signed ? -(2 ** (bits - 1)) : 0, signed ? 2 ** (bits - 1) - 1 : 2 ** bits - 1, length); at(this, offset, length); if (value < 0) value += 2 ** bits; for (let i = 0; i < length; i++) { this[index(offset, length, i)] = value % 256; value = Math.floor(value / 256); } return offset + length; };
  }
  for (const name of Object.getOwnPropertyNames(Buffer.prototype)) if (name.includes('UInt')) Buffer.prototype[name.replace('UInt', 'Uint')] = Buffer.prototype[name];
  // Swap whole 32-bit words of aligned buffers: 6x faster than a byte loop.
  for (const size of [2, 4, 8]) Buffer.prototype['swap' + size * 8] = function() {
    if (this.length % size) throw Object.assign(new RangeError(`Buffer size must be a multiple of ${size * 8}-bits`), { code: 'ERR_INVALID_BUFFER_SIZE' });
    let i = 0;
    if (this.length >= 128 && !(this.byteOffset & 3)) {
      const words = new Uint32Array(this.buffer, this.byteOffset, this.length >> 2), n = size === 8 ? words.length & ~1 : words.length;
      if (size === 2) for (let w = 0; w < n; w++) { const x = words[w]; words[w] = (x & 0xff00ff00) >>> 8 | (x & 0x00ff00ff) << 8; }
      else if (size === 4) for (let w = 0; w < n; w++) { const x = words[w]; words[w] = x >>> 24 | (x >>> 8) & 0xff00 | (x & 0xff00) << 8 | x << 24; }
      else for (let w = 0; w < n; w += 2) { const x = words[w], y = words[w + 1]; words[w] = y >>> 24 | (y >>> 8) & 0xff00 | (y & 0xff00) << 8 | y << 24; words[w + 1] = x >>> 24 | (x >>> 8) & 0xff00 | (x & 0xff00) << 8 | x << 24; }
      i = n * 4;
    }
    for (; i < this.length; i += size) for (let a = i, b = i + size - 1; a < b; a++, b--) { const t = this[a]; this[a] = this[b]; this[b] = t; }
    return this;
  };
  Buffer.poolSize = 8192;
  // The encoding methods that Node.js has on the prototype.
  for (const [name, kind] of [['ascii', 'ascii'], ['base64', 'base64'], ['base64url', 'base64url'], ['hex', 'hex'], ['latin1', 'latin1'], ['ucs2', 'utf16le'], ['utf8', 'utf8']]) {
    Buffer.prototype[name + 'Slice'] = function(start, end) {
      start = start === undefined ? 0 : Math.trunc(start) || 0; end = end === undefined ? this.length : Math.trunc(end) || 0;
      if (start < 0 || end > this.length) throw error(RangeError, 'ERR_OUT_OF_RANGE', 'Index out of range');
      return end <= start ? '' : Buffer.prototype.toString.call(this, kind, start, end);
    };
    Buffer.prototype[name + 'Write'] = function(string, offset, length) {
      if (typeof string !== 'string') throw error(TypeError, 'ERR_INVALID_ARG_TYPE', 'argument must be a string');
      offset = offset === undefined ? 0 : +offset; length = length === undefined ? this.byteLength - offset : +length;
      if (!(offset >= 0 && offset <= this.byteLength)) throw error(RangeError, 'ERR_BUFFER_OUT_OF_BOUNDS', '"offset" is outside of buffer bounds');
      if (!(length >= 0 && length <= this.byteLength - offset)) throw error(RangeError, 'ERR_BUFFER_OUT_OF_BOUNDS', '"length" is outside of buffer bounds');
      return Buffer.prototype.write.call(this, string, offset, length, kind);
    };
  }
  Buffer.prototype.inspect = Buffer.prototype[inspect.custom];
  Buffer.prototype.toLocaleString = Buffer.prototype.toString;
  for (const [name, key] of [['parent', 'buffer'], ['offset', 'byteOffset']]) Object.defineProperty(Buffer.prototype, name, { enumerable: true, get() { return this instanceof Buffer ? this[key] : undefined; } });
  globalThis.Buffer = Buffer;
  // A detached buffer counts as empty, as in Node.js.
  const validBytes = (value, ascii) => {
    if (!ArrayBuffer.isView(value) && !types.isAnyArrayBuffer(value)) throw typeError('input', 'an instance of ArrayBuffer, Buffer, or TypedArray', value);
    return !value.byteLength || codec.valid(ArrayBuffer.isView(value) ? value : new Uint8Array(value), ascii);
  };
  const transcodeError = code => Object.assign(new Error(`Unable to transcode Buffer [${code}]`), { code, errno: code === 'U_ILLEGAL_ARGUMENT_ERROR' ? 1 : 10 });
  let inspectMax = 50;
  const buffer = { Buffer, Blob, File, atob, btoa, kMaxLength, kStringMaxLength, constants: { MAX_LENGTH: kMaxLength, MAX_STRING_LENGTH: kStringMaxLength },
    get INSPECT_MAX_BYTES() { return inspectMax; },
    set INSPECT_MAX_BYTES(value) { if (typeof value !== 'number') throw typeError('INSPECT_MAX_BYTES', 'of type number', value); if (!(value >= 0)) throw rangeError('INSPECT_MAX_BYTES', '>= 0', value); inspectMax = value; },
    isUtf8: value => validBytes(value, false),
    isAscii: value => validBytes(value, true),
    isLatin1: input => { if (typeof input !== 'string') throw typeError('input', 'of type string', input); return !/[^\0-\xff]/.test(input); },
    transcode(source, from, to) {
      if (!isU8(source)) throw typeError('source', bufferTypes, source);
      if (!source.length) return new FastBuffer(0);
      [from, to] = [normalize(from) ?? from, normalize(to) ?? to];
      if (![from, to].every(name => ['ascii', 'latin1', 'utf16le', 'utf8'].includes(name))) throw transcodeError('U_ILLEGAL_ARGUMENT_ERROR');
      let text;
      if (from === 'utf8') { try { text = new TextDecoder('utf-8', { fatal: to === 'utf16le', ignoreBOM: true }).decode(source); } catch { throw transcodeError('U_INVALID_CHAR_FOUND'); } }
      else text = from === 'ascii' ? codec.decode(source, 1).replace(/[\x80-\xff]/g, '�') : decode(source, from);
      if (to === 'utf8' && from === 'utf16le' && /[\ud800-\udbff](?![\udc00-\udfff])|(?<![\ud800-\udbff])[\udc00-\udfff]/.test(text)) throw transcodeError('U_INVALID_CHAR_FOUND');
      if (to === 'ascii' || to === 'latin1') text = text.replace(to === 'ascii' ? /[\ud800-\udbff][\udc00-\udfff]|[^\x00-\x7f]/g : /[\ud800-\udbff][\udc00-\udfff]|[^\x00-\xff]/g, '?');
      return Buffer.from(text, to);
    } };

  const pending = new Map(), watchers = new Map();
  const sync = (op, ...args) => call('node.' + op, ...args);
  const asyncCall = (op, ...args) => new Promise((resolve, reject) => { const id = sync('async', op, args); pending.set(id, { resolve, reject }); });
  const constants = sync('constants');
  Object.setPrototypeOf(constants.fs, null);
  let system;
  const details = fresh => fresh || !system ? system = sync('os.info') : system;

  const makePath = windows => {
    const sep = windows ? '\\' : '/', isSep = windows ? c => c === 47 || c === 92 : c => c === 47;
    const check = (value, name) => { if (typeof value !== 'string') throw typeError(name, 'of type string', value); };
    const drive = p => (p.charCodeAt(0) | 32) >= 97 && (p.charCodeAt(0) | 32) <= 122 && p.charCodeAt(1) === 58;
    const collapse = (path, above) => {
      let res = '', segment = 0, slash = -1, dots = 0, code = 0;
      for (let i = 0; i <= path.length; ++i) {
        if (i < path.length) code = path.charCodeAt(i);
        else if (isSep(code)) break;
        else code = 47;
        if (isSep(code)) {
          if (slash === i - 1 || dots === 1) {}
          else if (dots === 2) {
            if (res.length < 2 || segment !== 2 || !res.endsWith('..')) {
              if (res.length > 2) { const index = res.lastIndexOf(sep); res = index < 0 ? '' : res.slice(0, index); segment = index < 0 ? 0 : res.length - 1 - res.lastIndexOf(sep); slash = i; dots = 0; continue; }
              if (res.length) { res = ''; segment = 0; slash = i; dots = 0; continue; }
            }
            if (above) { res += res.length ? sep + '..' : '..'; segment = 2; }
          } else { res += (res.length ? sep : '') + path.slice(slash + 1, i); segment = i - slash - 1; }
          slash = i; dots = 0;
        } else if (code === 46 && dots !== -1) ++dots;
        else dots = -1;
      }
      return res;
    };
    const unc = p => {
      let j = 2;
      while (j < p.length && !isSep(p.charCodeAt(j))) j++;
      if (j >= p.length || j === 2) return;
      const first = p.slice(2, j);
      while (j < p.length && isSep(p.charCodeAt(j))) j++;
      if (j >= p.length) return;
      const start = j;
      while (j < p.length && !isSep(p.charCodeAt(j))) j++;
      return [first, start, j];
    };
    const reserved = (p, colon) => /^(?:CON|PRN|AUX|NUL|COM[1-9\xb9\xb2\xb3]|LPT[1-9\xb9\xb2\xb3])$/.test(p.slice(0, colon).toUpperCase());
    const head = (p, normal) => {
      if (isSep(p.charCodeAt(0))) {
        if (!windows || p.length < 2 || !isSep(p.charCodeAt(1))) return ['', 1, true];
        const [first, start, j] = unc(p) ?? [];
        if (first === undefined) return ['', 0, true];
        if (first !== '.' && first !== '?') return [`\\\\${first}\\${p.slice(start, j)}`, j, true];
        const device = p.slice(4, p.indexOf(':') + 1);
        return normal && reserved(device, device.length - 1) ? ['\\\\?\\' + device, 4 + device.length, true] : ['\\\\' + first, 4, true];
      }
      if (windows && drive(p)) return p.length > 2 && isSep(p.charCodeAt(2)) ? [p.slice(0, 2), 3, true] : [p.slice(0, 2), 2, false];
      const colon = windows && normal ? p.indexOf(':') : -1;
      return colon > 0 && reserved(p, colon) ? [p.slice(0, colon + 1), colon + 1, false] : ['', 0, false];
    };
    const rootLength = p => { if (isSep(p.charCodeAt(0))) { const u = windows && p.length > 1 && isSep(p.charCodeAt(1)) && unc(p); return u ? Math.min(u[2] + 1, p.length) : 1; } return windows && drive(p) ? (p.length > 2 && isSep(p.charCodeAt(2)) ? 3 : 2) : 0; };
    const scan = (p, start, part) => {
      let dot = -1, end = -1, matched = true, state = 0;
      for (let i = p.length - 1; i >= start; --i) {
        const code = p.charCodeAt(i);
        if (isSep(code)) { if (!matched) { part = i + 1; break; } continue; }
        if (end === -1) { matched = false; end = i + 1; }
        if (code === 46) { if (dot === -1) dot = i; else if (state !== 1) state = 1; } else if (dot !== -1) state = -1;
      }
      return [part, end, dot, dot === -1 || end === -1 || state === 0 || (state === 1 && dot === end - 1 && dot === part + 1)];
    };
    const path = {
      sep, delimiter: windows ? ';' : ':',
      normalize(p) {
        check(p, 'path');
        if (!windows) {
          if (!p.length) return '.';
          const absolute = p.charCodeAt(0) === 47, trailing = p.charCodeAt(p.length - 1) === 47;
          p = collapse(p, !absolute);
          if (!p.length) return absolute ? '/' : trailing ? './' : '.';
          return (absolute ? '/' : '') + p + (trailing ? '/' : '');
        }
        const len = p.length;
        if (len < 2) return len ? (p === '/' ? '\\' : p) : '.';
        const [device, rootEnd, absolute] = head(p, true);
        let rest = rootEnd < len ? collapse(p.slice(rootEnd), !absolute) : '';
        if (!rest.length && !absolute) rest = '.';
        if (rest.length && isSep(p.charCodeAt(len - 1))) rest += '\\';
        if (!absolute && !device && p.includes(':')) {
          if (rest.length >= 2 && drive(rest)) return '.\\' + rest;
          for (let index = p.indexOf(':'); index !== -1; index = p.indexOf(':', index + 1)) if (index === len - 1 || isSep(p.charCodeAt(index + 1))) return '.\\' + rest;
        }
        return (reserved(p, p.indexOf(':')) ? '.\\' : '') + device + (absolute ? '\\' : '') + rest;
      },
      isAbsolute(p) { check(p, 'path'); return p.length > 0 && (isSep(p.charCodeAt(0)) || (windows && p.length > 2 && drive(p) && isSep(p.charCodeAt(2)))); },
      join(...parts) {
        let joined, first;
        for (const part of parts) { check(part, 'path'); if (part.length) { if (joined === undefined) joined = first = part; else joined += sep + part; } }
        if (joined === undefined) return '.';
        if (windows) {
          let replace = true, slashes = 0;
          if (isSep(first.charCodeAt(0))) { ++slashes; if (first.length > 1 && isSep(first.charCodeAt(1))) { ++slashes; if (first.length > 2) { if (isSep(first.charCodeAt(2))) ++slashes; else replace = false; } } }
          if (replace) { while (slashes < joined.length && isSep(joined.charCodeAt(slashes))) slashes++; if (slashes >= 2) joined = '\\' + joined.slice(slashes); }
          if (joined.split('\\').some(part => { const colon = part.indexOf(':'); return colon !== -1 && reserved(part, colon); })) return joined.replaceAll('/', '\\');
        }
        return path.normalize(joined);
      },
      resolve(...parts) {
        if (!windows) {
          let resolved = '', absolute = false;
          for (let i = parts.length - 1; i >= -1 && !absolute; i--) { const p = i >= 0 ? parts[i] : cwd(); check(p, `paths[${i}]`); if (!p.length) continue; resolved = `${p}/${resolved}`; absolute = p.charCodeAt(0) === 47; }
          resolved = collapse(resolved, !absolute);
          return absolute ? '/' + resolved : resolved || '.';
        }
        let resolvedDevice = '', resolvedTail = '', resolvedAbsolute = false;
        for (let i = parts.length - 1; i >= -1; i--) {
          let p;
          if (i >= 0) { p = parts[i]; check(p, `paths[${i}]`); if (!p.length) continue; }
          else if (!resolvedDevice) p = cwd();
          else { p = globalThis.process?.env[`=${resolvedDevice}`] || cwd(); if (p.slice(0, 2).toLowerCase() !== resolvedDevice.toLowerCase() && p.charCodeAt(2) === 92) p = resolvedDevice + '\\'; }
          const [device, rootEnd, absolute] = head(p);
          if (device) { if (!resolvedDevice) resolvedDevice = device; else if (device.toLowerCase() !== resolvedDevice.toLowerCase()) continue; }
          if (resolvedAbsolute) { if (resolvedDevice) break; }
          else { resolvedTail = `${p.slice(rootEnd)}\\${resolvedTail}`; resolvedAbsolute = absolute; if (absolute && resolvedDevice) break; }
        }
        resolvedTail = collapse(resolvedTail, !resolvedAbsolute);
        return resolvedAbsolute ? `${resolvedDevice}\\${resolvedTail}` : `${resolvedDevice}${resolvedTail}` || '.';
      },
      relative(from, to) {
        check(from, 'from'); check(to, 'to');
        if (from === to) return '';
        const fromOrig = path.resolve(from), toOrig = path.resolve(to);
        if (fromOrig === toOrig) return '';
        from = windows ? fromOrig.toLowerCase() : fromOrig; to = windows ? toOrig.toLowerCase() : toOrig;
        if (from === to) return '';
        // As in Node.js, compare whole parts when lower case changes the length, as 'İ' does.
        if (from.length !== fromOrig.length || to.length !== toOrig.length) {
          const a = fromOrig.split('\\'), b = toOrig.split('\\');
          if (!a.at(-1)) a.pop();
          if (!b.at(-1)) b.pop();
          const length = Math.min(a.length, b.length);
          let i = 0;
          while (i < length && a[i].toLowerCase() === b[i].toLowerCase()) i++;
          if (!i) return toOrig;
          if (i === length) return b.length > length ? b.slice(i).join('\\') : a.length > length ? '..\\'.repeat(a.length - 1 - i) + '..' : '';
          return '..\\'.repeat(a.length - i) + b.slice(i).join('\\');
        }
        let fromStart = 0, fromEnd = from.length, toStart = 0, toEnd = to.length;
        if (windows) { while (fromStart < fromEnd && from.charCodeAt(fromStart) === 92) fromStart++; while (fromEnd - 1 > fromStart && from.charCodeAt(fromEnd - 1) === 92) fromEnd--; while (toStart < toEnd && to.charCodeAt(toStart) === 92) toStart++; while (toEnd - 1 > toStart && to.charCodeAt(toEnd - 1) === 92) toEnd--; }
        else { fromStart = toStart = 1; }
        const fromLen = fromEnd - fromStart, toLen = toEnd - toStart, length = Math.min(fromLen, toLen), code = sep.charCodeAt(0);
        let last = -1, i = 0;
        for (; i < length; i++) { const c = from.charCodeAt(fromStart + i); if (c !== to.charCodeAt(toStart + i)) break; if (c === code) last = i; }
        if (i !== length) { if (windows && last === -1) return toOrig; }
        else {
          if (toLen > length) { if (to.charCodeAt(toStart + i) === code) return toOrig.slice(toStart + i + 1); if (i === (windows ? 2 : 0)) return toOrig.slice(toStart + i); }
          if (fromLen > length) { if (from.charCodeAt(fromStart + i) === code) last = i; else if (i === (windows ? 2 : 0)) last = windows ? 3 : 0; }
          if (windows && last === -1) last = 0;
        }
        let out = '';
        for (i = fromStart + last + 1; i <= fromEnd; ++i) if (i === fromEnd || from.charCodeAt(i) === code) out += out.length ? sep + '..' : '..';
        toStart += last;
        if (!windows) return out + toOrig.slice(toStart);
        if (out.length) return out + toOrig.slice(toStart, toEnd);
        if (to.charCodeAt(toStart) === 92) ++toStart;
        return toOrig.slice(toStart, toEnd);
      },
      // Unlike `fs.glob()`, the match is case-sensitive on all platforms, as in Node.js.
      matchesGlob(p, pattern) {
        check(p, 'path'); check(pattern, 'pattern');
        const parts = text => text.split(windows ? /[\\/]+/ : /\/+/).filter(Boolean);
        return expand(pattern).some(text => globbed(parts(text).map(part => { const match = segment(part, false); return typeof match === 'string' && match !== '**' ? new RegExp(`^${match.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}$`) : match; }), parts(p)));
      },
      toNamespacedPath(p) {
        if (!windows || typeof p !== 'string' || !p.length) return p;
        const resolved = path.resolve(p);
        if (resolved.length <= 2) return p;
        if (resolved.charCodeAt(0) === 92) { if (resolved.charCodeAt(1) === 92 && resolved.charCodeAt(2) !== 63 && resolved.charCodeAt(2) !== 46) return '\\\\?\\UNC\\' + resolved.slice(2); }
        else if (drive(resolved) && resolved.charCodeAt(2) === 92) return '\\\\?\\' + resolved;
        return resolved;
      },
      dirname(p) {
        check(p, 'path');
        if (!p.length) return '.';
        const root = rootLength(p);
        let end = -1, matched = true;
        for (let i = p.length - 1; i >= (windows ? root : 1); --i) { if (isSep(p.charCodeAt(i))) { if (!matched) { end = i; break; } } else matched = false; }
        return end === -1 ? (root ? p.slice(0, root) : '.') : !windows && root && end === 1 ? '//' : p.slice(0, end);
      },
      basename(p, suffix) {
        if (suffix !== undefined) check(suffix, 'suffix');
        check(p, 'path');
        let start = windows && drive(p) ? 2 : 0, end = -1, matched = true;
        if (suffix !== undefined && suffix.length > 0 && suffix.length <= p.length) {
          if (suffix === p) return '';
          let ext = suffix.length - 1, first = -1;
          for (let i = p.length - 1; i >= start; --i) {
            const code = p.charCodeAt(i);
            if (isSep(code)) { if (!matched) { start = i + 1; break; } }
            else { if (first === -1) { matched = false; first = i + 1; } if (ext >= 0) { if (code === suffix.charCodeAt(ext)) { if (--ext === -1) end = i; } else { ext = -1; end = first; } } }
          }
          return p.slice(start, start === end ? first : end === -1 ? p.length : end);
        }
        for (let i = p.length - 1; i >= start; --i) { if (isSep(p.charCodeAt(i))) { if (!matched) { start = i + 1; break; } } else if (end === -1) { matched = false; end = i + 1; } }
        return end === -1 ? '' : p.slice(start, end);
      },
      extname(p) { check(p, 'path'); const start = windows && drive(p) ? 2 : 0, [, end, dot, none] = scan(p, start, start); return none ? '' : p.slice(dot, end); },
      format(object) {
        if (object === null || typeof object !== 'object') throw typeError('pathObject', 'of type object', object);
        const dir = object.dir || object.root, base = object.base || `${object.name || ''}${object.ext ? (object.ext[0] === '.' ? '' : '.') + object.ext : ''}`;
        return !dir ? base : dir === object.root ? dir + base : dir + sep + base;
      },
      parse(p) {
        check(p, 'path');
        const result = { root: '', dir: '', base: '', ext: '', name: '' };
        if (!p.length) return result;
        const root = rootLength(p), [part, end, dot, none] = scan(p, root, windows ? root : 0), from = part || root;
        result.root = p.slice(0, root);
        if (end !== -1) { result.base = p.slice(from, end); if (none) result.name = result.base; else { result.name = p.slice(from, dot); result.ext = p.slice(dot, end); } }
        result.dir = part > 0 && part !== root ? p.slice(0, part - 1) : result.root;
        return result;
      },
    };
    return path;
  };
  // As in Node.js, path.resolve() reads process.cwd(), which an app can replace.
  const cwd = () => globalThis.process?.cwd() ?? call('cwd');
  const posix = makePath(false), win32 = makePath(true);
  const path = windows ? win32 : posix;
  posix.posix = win32.posix = posix;
  posix.win32 = win32.win32 = win32;

  const pathArg = (value, name = 'path') => { if (typeof value !== 'string' && !(value instanceof Uint8Array) && !(value instanceof URL)) throw typeError(name, 'of type string or an instance of Buffer or URL', value); const text = value instanceof URL ? url.fileURLToPath(value) : ArrayBuffer.isView(value) ? Buffer.from(value.buffer, value.byteOffset, value.byteLength).toString() : String(value); if (text.includes('\0')) throw Object.assign(new TypeError(`The argument '${name}' must be a string, Uint8Array, or URL without null bytes. Received ${inspect(text)}`), { code: 'ERR_INVALID_ARG_VALUE' }); return text; };
  const aborted = signal => { if (signal?.aborted) throw Object.assign(new Error('The operation was aborted', { cause: signal.reason }), { name: 'AbortError', code: 'ABORT_ERR' }); };
  const options = value => {
    value = typeof value === 'string' ? { encoding: value } : value ?? {};
    if (value.encoding != null && value.encoding !== 'buffer' && !normalize(value.encoding)) throw Object.assign(new TypeError(`The argument 'encoding' is invalid encoding. Received ${inspect(value.encoding)}`), { code: 'ERR_INVALID_ARG_VALUE' });
    return value;
  };
  const kind = Symbol('type'), S = constants.fs;
  const typed = proto => Object.assign(proto, { isFile() { return this[kind]() === S.S_IFREG; }, isDirectory() { return this[kind]() === S.S_IFDIR; }, isSymbolicLink() { return this[kind]() === S.S_IFLNK; }, isBlockDevice() { return this[kind]() === S.S_IFBLK; }, isCharacterDevice() { return this[kind]() === S.S_IFCHR; }, isFIFO() { return this[kind]() === S.S_IFIFO; }, isSocket() { return this[kind]() === S.S_IFSOCK; } });
  class Stats {
    // Use named writes to preserve one Stats shape. Computed writes in a loop cost 2x more.
    constructor(v) { this.dev = v[0]; this.ino = v[1]; this.mode = v[2]; this.nlink = v[3]; this.uid = v[4]; this.gid = v[5]; this.rdev = v[6]; this.size = v[7]; this.blksize = v[8]; this.blocks = v[9]; this.atimeMs = v[10]; this.mtimeMs = v[11]; this.ctimeMs = v[12]; this.birthtimeMs = v[13] ?? v[12]; }
    [kind]() { return this.mode & S.S_IFMT; }
  }
  for (const name of ['atime', 'mtime', 'ctime', 'birthtime']) Object.defineProperty(Stats.prototype, name, { configurable: true, get() { return this[name] = new Date(this[name + 'Ms']); }, set(value) { Object.defineProperty(this, name, { value, writable: true, enumerable: true, configurable: true }); } });
  class BigIntStats extends Stats {
    constructor(value) {
      super(value);
      for (const name of ['atime', 'mtime', 'ctime', 'birthtime']) { const ms = this[name + 'Ms']; this[name] = new Date(ms); this[name + 'Ms'] = BigInt(Math.floor(ms)); this[name + 'Ns'] = BigInt(Math.floor(ms)) * 1000000n; }
      for (const name of ['dev', 'ino', 'mode', 'nlink', 'uid', 'gid', 'rdev', 'size', 'blksize', 'blocks']) this[name] = BigInt(this[name]);
    }
    [kind]() { return Number(this.mode) & S.S_IFMT; }
  }
  class Dirent {
    #type;
    constructor(name, type, parentPath) { this.name = name; this.parentPath = parentPath; this.#type = type; }
    [kind]() { return this.#type; }
  }
  typed(Stats.prototype); typed(Dirent.prototype);
  class StatFs { constructor(values, big) { ['type', 'bsize', 'frsize', 'blocks', 'bfree', 'bavail', 'files', 'ffree'].forEach((key, i) => { this[key] = big ? BigInt(values[i]) : values[i]; }); } }
  const messages = Object.fromEntries('E2BIG:argument list too long|EACCES:permission denied|EADDRINUSE:address already in use|EADDRNOTAVAIL:address not available|EAGAIN:resource temporarily unavailable|EBADF:bad file descriptor|EBUSY:resource busy or locked|ECONNABORTED:software caused connection abort|ECONNREFUSED:connection refused|ECONNRESET:connection reset by peer|EEXIST:file already exists|EFBIG:file too large|EHOSTUNREACH:host is unreachable|EINTR:interrupted system call|EINVAL:invalid argument|EIO:i/o error|EISDIR:illegal operation on a directory|ELOOP:too many symbolic links encountered|EMFILE:too many open files|EMLINK:too many links|ENAMETOOLONG:name too long|ENETUNREACH:network is unreachable|ENFILE:file table overflow|ENOENT:no such file or directory|ENOMEM:not enough memory|ENOSPC:no space left on device|ENOSYS:function not implemented|ENOTCONN:socket is not connected|ENOTDIR:not a directory|ENOTEMPTY:directory not empty|ENOTSUP:operation not supported on socket|EPERM:operation not permitted|EPIPE:broken pipe|EROFS:read-only file system|ESRCH:no such process|ETIMEDOUT:connection timed out|ETXTBSY:text file is busy|EXDEV:cross-device link not permitted'.split('|').map(entry => entry.split(':')));
  const descriptions = Object.fromEntries('ENOENT EACCES EEXIST ENOTDIR EISDIR ENOTEMPTY EPERM EBUSY EXDEV EINVAL EROFS ENOSPC EMFILE ELOOP ENAMETOOLONG EBADF EIO'.split(' ').map(code => [code, messages[code]]));
  const syscalls = { readFile: 'open', writeFile: 'open', appendFile: 'open', readdir: 'scandir', copyFile: 'copyfile', truncate: 'open', utimes: 'utime', lutimes: 'lutime', futimes: 'futime' };
  const failure = (error, name, args) => {
    if (name === 'rm' && error.code === 'EISDIR') return Object.assign(new Error(`Path is a directory: rm returned EISDIR (is a directory) ${args[0]}`), { name: 'SystemError', code: 'ERR_FS_EISDIR', errno: 21, syscall: 'rm', path: args[0], info: { code: 'EISDIR', message: 'is a directory', path: args[0], syscall: 'rm', errno: 21 } });
    if (!descriptions[error.code]) return error;
    const read = name === 'readFile' && (typeof args[0] === 'number' || error.code === 'EISDIR');
    const syscall = name === 'rm' && (error.code === 'ENOENT' || error.code === 'ENOTDIR') || name === 'rmdir' && args[1].recursive && error.code === 'ENOENT' ? 'lstat' : read ? 'read' : typeof args[0] === 'number' && name.endsWith('File') ? 'write' : syscalls[name] ?? name.toLowerCase(), file = !read && typeof args[0] === 'string' ? args[0] : undefined, dest = ['rename', 'copyFile', 'symlink', 'link'].includes(name) ? args[1] : undefined;
    error.message = `${error.code}: ${descriptions[error.code]}, ${syscall}${file === undefined ? '' : ` '${file}'`}${dest === undefined ? '' : ` -> '${dest}'`}`;
    return Object.assign(error, { errno: constants.errno[error.code] ? -constants.errno[error.code] : undefined, syscall }, file === undefined ? {} : { path: file }, dest === undefined ? {} : { dest });
  };
  const files = { constants: S, promises: { constants: S }, Stats, Dirent, openAsBlob: async (file, o = {}) => new Blob([await files.promises.readFile(file)], { type: o.type ?? '' }) };
  // Check ranges before I/O, or failed operations can still move the file position.
  const span = (size, offset, length, write) => {
    if (!write) integer(offset, 'offset', 0, Number.MAX_SAFE_INTEGER);
    else if (offset > size) throw rangeError('offset', `<= ${size}`, offset);
    if (length < 0 || offset + length > size) throw rangeError('length', length < 0 ? '>= 0' : `<= ${size - offset}`, length);
  };
  const chunk = (buffer, offset, length, position) => { if (typeof buffer === 'string') return [new Uint8Array(Buffer.from(buffer, length)), offset ?? null]; if (!ArrayBuffer.isView(buffer)) throw typeError('buffer', 'of type string or an instance of Buffer, TypedArray, or DataView', buffer); const bytes = view(buffer); if (offset !== null && typeof offset === 'object') ({ offset, length, position } = offset); offset = typeof offset === 'number' ? offset : 0; length = typeof length === 'number' ? length : bytes.length - offset; span(bytes.length, offset, length, true); return [offset || length !== bytes.length ? bytes.subarray(offset, offset + length) : bytes, position ?? null]; };
  const vectors = buffers => { if (!Array.isArray(buffers) || !buffers.every(buffer => ArrayBuffer.isView(buffer))) throw typeError('buffers', 'an instance of ArrayBufferView[]', buffers); return buffers.map(buffer => view(buffer)); };
  const scatter = (list, data) => { let at = 0; for (const buffer of list) { buffer.set(data.subarray(at, at + buffer.length)); at += buffer.length; } return data.length; };
  const offsetOrNull = position => typeof position === 'number' ? position : null;
  // As in Node.js, a negative number of seconds means now.
  const seconds = (value, name = 'time') => {
    if (typeof value === 'string' && +value == value) return +value;
    if (Number.isFinite(value)) return value < 0 ? Date.now() / 1000 : value;
    if (value instanceof Date) return value.getTime() / 1000;
    throw typeError(name, 'an instance of Date or an Time in seconds', value);
  };
  const encodeName = (text, encoding) => encoding === 'buffer' ? Buffer.from(text) : encoding && normalize(encoding) !== 'utf8' ? Buffer.from(text).toString(encoding) : text;
  const finish = (name, result, args) => {
    if (name === 'readFile') { const encoding = options(args[1]).encoding; return typeof result === 'string' ? result : encoding && encoding !== 'buffer' ? bytes(result).toString(encoding) : bytes(result); }
    if (name === 'stat' || name === 'lstat' || name === 'fstat') return args[1]?.bigint ? new BigIntStats(result) : new Stats(result);
    if (name === 'statfs') return new StatFs(result, args[1]?.bigint);
    if (name === 'readdir') {
      const opts = options(args[1]), types = result[1];
      return (result[0] ? result[0].split('\0') : []).map((name, i) => {
        const type = types.charCodeAt(i);
        if (!opts.withFileTypes) return encodeName(name, opts.encoding);
        const index = Math.max(name.lastIndexOf('/'), windows ? name.lastIndexOf('\\') : -1), base = name.slice(index + 1);
        return new Dirent(encodeName(base, opts.encoding), type, index < 0 ? args[0] : path.join(args[0], name.slice(0, index)));
      });
    }
    if ((name === 'realpath' || name === 'readlink' || name === 'mkdtemp') && typeof result === 'string') return encodeName(result, options(args[1]).encoding);
    return result ?? undefined;
  };
  const handles = new FinalizationRegistry(fd => { try { sync('close', fd); } catch {} });
  // `fs.promises` also writes the chunks of a stream or another iterable.
  const chunked = data => typeof data !== 'string' && !ArrayBuffer.isView(data) && (typeof data?.[Symbol.asyncIterator] === 'function' || typeof data?.[Symbol.iterator] === 'function');
  class FileHandle {
    #fd;
    constructor(fd) { this.#fd = fd; handles.register(this, fd, this); }
    get fd() { return this.#fd; }
    // The errors of Node.js: EBADF after close(), and the syscall and errno of the failed call.
    #call(op, ...args) {
      const fd = this.#fd;
      if (fd < 0) return Promise.reject(Object.assign(new Error('file closed'), { code: 'EBADF', syscall: op }));
      return asyncCall(op, fd, ...args).catch(error => { throw failure(error, op, [fd]); });
    }
    async close() { const fd = this.#fd; if (fd < 0) return; this.#fd = -1; handles.unregister(this); await asyncCall('close', fd); }
    async read(buffer, offset, length, position) {
      if (!ArrayBuffer.isView(buffer)) { offset = buffer ?? {}; ({ buffer = Buffer.alloc(16384) } = offset); }
      const params = offset !== null && typeof offset === 'object';
      if (!params) length ??= buffer?.byteLength - (offset ?? 0);
      [offset, length, position] = readArgs(buffer, offset, length, position, params);
      if (!length) return { bytesRead: 0, buffer };
      const data = await this.#call('read', length, position); view(buffer).set(data, offset); return { bytesRead: data.length, buffer };
    }
    async write(buffer, ...args) { return { bytesWritten: await this.#call('write', ...chunk(buffer, ...args)), buffer }; }
    async readv(buffers, position) { const list = vectors(buffers); return { bytesRead: scatter(list, bytes(await this.#call('read', list.reduce((n, b) => n + b.length, 0), offsetOrNull(position)))), buffers }; }
    async writev(buffers, position) { return { bytesWritten: await this.#call('write', Buffer.concat(vectors(buffers)), offsetOrNull(position)), buffers }; }
    async readFile(o) { const { encoding, signal } = options(o); aborted(signal); const b = bytes(await this.#call('readFile', {})); aborted(signal); return encoding && encoding !== 'buffer' ? b.toString(encoding) : b; }
    async writeFile(data, o) { if (chunked(data)) { for await (const part of data) await this.writeFile(part, o); aborted(options(o).signal); return; } const { encoding, signal } = options(o), bytes = view(data, encoding); let at = 0; do { aborted(signal); at += await this.#call('write', bytes.subarray(at, at + 1048576), null); } while (at < bytes.length); }
    async appendFile(data, o) { await this.writeFile(data, o); }
    async stat(options) { const result = await this.#call('fstat'); return options?.bigint ? new BigIntStats(result) : new Stats(result); }
    async sync() { await this.#call('fsync'); }
    async datasync() { await this.#call('fdatasync'); }
    async truncate(size = 0) { await this.#call('ftruncate', size); }
    async chmod(mode) { await this.#call('fchmod', prepare('fchmod', [0, mode])[1]); }
    async chown(uid, gid) { await this.#call('fchown', uid, gid); }
    async utimes(atime, mtime) { await this.#call('futimes', seconds(atime, 'atime'), seconds(mtime, 'mtime')); }
    createReadStream(o) { return files.createReadStream(null, { ...o, fd: this }); }
    createWriteStream(o) { return files.createWriteStream(null, { ...o, fd: this }); }
    readLines(o) { return process.getBuiltinModule('readline').createInterface({ input: this.createReadStream(o), crlfDelay: Infinity }); }
    readableWebStream({ autoClose = false } = {}) { return new ReadableStream({ pull: async controller => { const chunk = bytes(await this.#call('read', 65536, null)); if (chunk.length) controller.enqueue(chunk); else { controller.close(); if (autoClose) await this.close(); } }, cancel: () => autoClose ? this.close() : undefined }); }
    [Symbol.asyncDispose]() { return this.close(); }
  }
  const flags = new Set(['r', 'rs', 'sr', 'r+', 'rs+', 'sr+', 'w', 'wx', 'xw', 'w+', 'wx+', 'xw+', 'a', 'ax', 'xa', 'as', 'sa', 'a+', 'ax+', 'xa+', 'as+', 'sa+']);
  const flag = value => { if (value == null || Number.isInteger(value) || flags.has(value)) return value; throw Object.assign(new TypeError(`The argument 'flags' is invalid. Received ${inspect(value)}`), { code: 'ERR_INVALID_ARG_VALUE' }); };
  const pathNames = { rename: ['oldPath', 'newPath'], copyFile: ['src', 'dest'], symlink: ['target', 'path'], link: ['existingPath', 'newPath'] };
  const fdArg = value => integer(value, 'fd', 0, 2147483647);
  const prepare = (name, args) => {
    args = [...args];
    if (name === 'open') { args[1] = flag(args[1]); if (typeof args[2] === 'string') args[2] = parseInt(args[2], 8); }
    const names = pathNames[name];
    if (name === 'close' || name[0] === 'f') args[0] = fdArg(args[0]);
    if (typeof args[0] !== 'number') args[0] = pathArg(args[0], names?.[0]);
    if (names) args[1] = pathArg(args[1], names[1]);
    if (['readFile', 'readdir', 'rm', 'rmdir'].includes(name)) args[1] = options(args[1]);
    if (name === 'writeFile' || name === 'appendFile') { args[2] = options(args[2]); flag(args[2].flag); if (typeof args[1] !== 'string' && !ArrayBuffer.isView(args[1])) throw Object.assign(new TypeError('The "data" argument must be of type string or an instance of Buffer, TypedArray, or DataView.' + ' Received ' + received(args[1])), { code: 'ERR_INVALID_ARG_TYPE' }); args[1] = typeof args[1] === 'string' ? encode(args[1], encodingOf(args[2].encoding)) : view(args[1]); }
    if (name === 'utimes' || name === 'lutimes' || name === 'futimes') { args[1] = seconds(args[1], 'atime'); args[2] = seconds(args[2], 'mtime'); }
    if (name === 'truncate' || name === 'ftruncate') args[1] ??= 0;
    if (name === 'chown' || name === 'fchown' || name === 'lchown') { integer(args[1], 'uid', -1, 0xFFFFFFFF); integer(args[2], 'gid', -1, 0xFFFFFFFF); }
    if (name === 'chmod' || name === 'fchmod') { if (typeof args[1] !== 'string') integer(args[1], 'mode', 0, 0xFFFFFFFF); else if (/^[0-7]+$/.test(args[1])) args[1] = parseInt(args[1], 8); else throw Object.assign(new TypeError(`The argument 'mode' must be a 32-bit unsigned integer or an octal string. Received ${inspect(args[1])}`), { code: 'ERR_INVALID_ARG_VALUE' }); }
    if (name === 'mkdir') { args[1] = typeof args[1] === 'object' && args[1] ? { ...args[1] } : { mode: args[1] ?? 0o777 }; if (typeof args[1].mode === 'string') args[1].mode = parseInt(args[1].mode, 8); }
    if ((name === 'writeFile' || name === 'appendFile') && typeof args[2].mode === 'string') args[2] = { ...args[2], mode: parseInt(args[2].mode, 8) };
    return args;
  };
  for (const name of ['readFile', 'writeFile', 'appendFile', 'mkdir', 'readdir', 'stat', 'lstat', 'fstat', 'statfs', 'rename', 'copyFile', 'realpath', 'readlink', 'symlink', 'link', 'chmod', 'chown', 'lchown', 'utimes', 'lutimes', 'truncate', 'access', 'unlink', 'rm', 'rmdir', 'mkdtemp', 'open', 'close', 'fsync', 'fdatasync', 'ftruncate', 'fchmod', 'fchown', 'futimes']) {
    files[name + 'Sync'] = (...args) => {
      args = prepare(name, args);
      let result;
      try { result = sync(name, ...args); }
      catch (error) { if ((name === 'stat' || name === 'lstat') && args[1]?.throwIfNoEntry === false && error.code === 'ENOENT') return undefined; throw failure(error, name, args); }
      return finish(name, result, args);
    };
    const task = async (...args) => {
      args = prepare(name, args);
      const signal = name.endsWith('File') ? args[name === 'readFile' ? 1 : 2]?.signal : undefined;
      aborted(signal);
      // A text result would come as JSON, so the bytes come and are decoded here.
      try { const result = finish(name, await asyncCall(name, ...name === 'readFile' ? [args[0], { ...args[1], encoding: undefined }] : args), args); aborted(signal); return result; } catch (error) { throw failure(error, name, args); }
    };
    if (name === 'open') files.promises.open = async (...args) => new FileHandle(await task(...args));
    else if (name.endsWith('File') && name !== 'copyFile') files.promises[name] = async (file, ...args) => {
      if (file instanceof FileHandle) return file[name](...args);
      if (name === 'readFile' || !chunked(args[0])) return task(file, ...args);
      const o = options(args[1]);
      aborted(o.signal);
      const handle = await files.promises.open(file, o.flag ?? (name === 'writeFile' ? 'w' : 'a'), o.mode);
      try { await handle.writeFile(args[0], o); } finally { await handle.close(); }
    };
    else if (name[0] !== 'f' && name !== 'close') files.promises[name] = task;
    files[name] = (...args) => { const callback = name === 'close' && args.length < 2 ? () => {} : typeof args.at(-1) === 'function' ? args.pop() : undefined; prepare(name, args); if (typeof callback !== 'function') throw typeError('cb', 'of type function', callback); task(...args).then(result => result === undefined ? process.nextTick(callback, null) : process.nextTick(callback, null, result), error => process.nextTick(callback, error)); };
  }
  files.mkdtempDisposableSync = (prefix, options) => {
    const made = files.mkdtempSync(prefix, options), full = path.resolve(String(made)), remove = () => files.rmSync(full, { recursive: true, force: true });
    return { path: made, remove, [Symbol.dispose]: remove };
  };
  files.promises.mkdtempDisposable = async (prefix, options) => {
    const made = await files.promises.mkdtemp(prefix, options), full = path.resolve(String(made)), remove = () => files.promises.rm(full, { recursive: true, force: true });
    return { path: made, remove, [Symbol.asyncDispose]: remove };
  };
  // As mkstemp(3): a new file of mode 0o600, named by the prefix and six random characters.
  const tempFile = (prefix, o, open) => {
    pathArg(prefix, 'prefix');
    const encoding = prefix instanceof Uint8Array ? 'buffer' : options(o).encoding, base = String(prefix instanceof URL ? url.fileURLToPath(prefix) : prefix);
    const chars = 'abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789', name = () => { let text = base; for (let i = 0; i < 6; i++) text += chars[Math.random() * 62 | 0]; return text; };
    const fail = error => { throw Object.assign(error, { message: error.message.replace(/, \w+ '.*'$/, `, mkstemp '${base}XXXXXX'`), syscall: 'mkstemp', path: base + 'XXXXXX' }); };
    return open(name, file => encodeName(file, encoding), fail);
  };
  files.mkstempSync = (prefix, o) => tempFile(prefix, o, (name, encode, fail) => { for (;;) { const file = name(); try { return { path: encode(file), fd: files.openSync(file, 'wx', 0o600) }; } catch (error) { if (error.code !== 'EEXIST') fail(error); } } });
  files.promises.mkstemp = (prefix, o) => tempFile(prefix, o, async (name, encode, fail) => { for (;;) { const file = name(); try { return { __proto__: null, path: encode(file), handle: await files.promises.open(file, 'wx', 0o600) }; } catch (error) { if (error.code !== 'EEXIST') fail(error); } } });
  files.mkstemp = (prefix, o, callback) => { if (typeof o === 'function') [o, callback] = [undefined, o]; if (typeof callback !== 'function') throw typeError('cb', 'of type function', callback); let result; try { result = files.mkstempSync(prefix, o); } catch (error) { return void process.nextTick(callback, error); } process.nextTick(callback, null, result); };
  // As in Node.js, only macOS has lchmod(): O_SYMLINK opens the link itself. Other platforms keep the names.
  files.lchmodSync = files.lchmod = undefined;
  files.promises.lchmod = async () => { throw Object.assign(new Error('The lchmod() method is not implemented'), { code: 'ERR_METHOD_NOT_IMPLEMENTED' }); };
  if (info.platform === 'darwin') {
    files.lchmodSync = (file, mode) => { const fd = files.openSync(file, S.O_WRONLY | S.O_SYMLINK); try { files.fchmodSync(fd, mode); } finally { files.closeSync(fd); } };
    files.lchmod = (file, mode, callback) => { if (typeof callback !== 'function') throw typeError('cb', 'of type function', callback); try { files.lchmodSync(file, mode); } catch (error) { return void process.nextTick(callback, error); } process.nextTick(callback, null); };
    files.promises.lchmod = async (file, mode) => { const handle = await files.promises.open(file, S.O_WRONLY | S.O_SYMLINK); try { await handle.chmod(mode); } finally { await handle.close(); } };
  }
  files.openAsBlobSync = (file, o = {}) => new Blob([files.readFileSync(file)], { type: o.type ?? '' });
  files._toUnixTimestamp = seconds;
  files.realpathSync.native = files.realpathSync; files.realpath.native = files.realpath;
  files.existsSync = value => { try { return sync('exists', pathArg(value)); } catch { return false; } };
  // The checks of fs.read() and fs.readSync(), as in Node.js. With `params`, the options object comes in place of `offset`.
  const readArgs = (buffer, offset, length, position, params) => {
    if (params) {
      if (offset !== undefined && (typeof offset !== 'object' || Array.isArray(offset))) throw typeError('options', 'of type object', offset);
      ({ offset = 0, length = buffer?.byteLength - offset, position = null } = offset ?? {});
    }
    if (!ArrayBuffer.isView(buffer)) throw typeError('buffer', 'an instance of Buffer, TypedArray, or DataView', buffer);
    offset = offset == null ? 0 : integer(offset, 'offset', 0, Number.MAX_SAFE_INTEGER);
    length |= 0;
    if (typeof position === 'number') integer(position, 'position', -1, Number.MAX_SAFE_INTEGER);
    else if (typeof position === 'bigint') { const max = 2n ** 63n - 1n - BigInt(length); if (!(position >= -1n && position <= max)) throw rangeError('position', `>= -1 && <= ${max}`, position); }
    else if (position != null) throw typeError('position', 'of type number or bigint', position);
    if (length && !buffer.byteLength) throw Object.assign(new TypeError(`The argument 'buffer' is empty and cannot be written. Received ${inspect(buffer)}`), { code: 'ERR_INVALID_ARG_VALUE' });
    if (length) span(buffer.byteLength, offset, length);
    // Warning: a bigint position past 2^53 becomes 2^53; such a read is past the end of any real file.
    return [offset, length, position == null || position == -1 ? null : position > Number.MAX_SAFE_INTEGER ? Number.MAX_SAFE_INTEGER : Number(position)];
  };
  files.readSync = function(fd, buffer, offset, length, position) {
    [offset, length, position] = readArgs(buffer, offset, length, position, arguments.length <= 3 || typeof offset === 'object');
    if (!length) return 0;
    if (buffer instanceof DataView) { let data; try { data = sync('read', fd, length, position); } catch (error) { throw failure(error, 'read', [fd]); } view(buffer).set(data, offset); return data.length; }
    try { return call('node.readInto', fd, buffer, offset, length, position); } catch (error) { throw failure(error, 'read', [fd]); }
  };
  files.writeSync = (fd, ...args) => { try { return sync('write', fd, ...chunk(...args)); } catch (error) { throw failure(error, 'write', [fd]); } };
  files.read = function(fd, buffer, offset, length, position, callback) {
    let params = false;
    if (arguments.length <= 4) {
      callback = arguments[arguments.length - 1]; params = true;
      if (arguments.length === 2) { buffer = Buffer.alloc(16384); offset = undefined; }
      else if (arguments.length === 3) { if (!ArrayBuffer.isView(buffer)) { offset = buffer; ({ buffer = Buffer.alloc(16384) } = buffer ?? {}); } else offset = undefined; }
    }
    [offset, length, position] = readArgs(buffer, offset, length, position, params);
    if (typeof callback !== 'function') throw typeError('cb', 'of type function', callback);
    if (!length) return process.nextTick(callback, null, 0, buffer);
    asyncCall('read', fd, length, position).then(data => { view(buffer).set(data, offset); process.nextTick(callback, null, data.length, buffer); }, error => process.nextTick(callback, failure(error, 'read', [fd])));
  };
  files.write = (fd, buffer, ...args) => { const callback = args.pop(); asyncCall('write', fd, ...chunk(buffer, ...args)).then(written => process.nextTick(callback, null, written, buffer), error => process.nextTick(callback, failure(error, 'write', [fd]))); };
  // As in Node.js, the promise forms give the callback values as one object.
  files.read[Symbol.for('nodejs.util.promisify.custom')] = (...args) => new Promise((resolve, reject) => files.read(...args, (error, bytesRead, buffer) => error ? reject(error) : resolve({ bytesRead, buffer })));
  files.write[Symbol.for('nodejs.util.promisify.custom')] = (...args) => new Promise((resolve, reject) => files.write(...args, (error, bytesWritten, buffer) => error ? reject(error) : resolve({ bytesWritten, buffer })));
  files.readvSync = (fd, buffers, position) => { const list = vectors(buffers); try { return scatter(list, bytes(sync('read', fd, list.reduce((n, b) => n + b.length, 0), offsetOrNull(position)))); } catch (error) { throw failure(error, 'read', [fd]); } };
  files.writevSync = (fd, buffers, position) => { const data = Buffer.concat(vectors(buffers)); try { return sync('write', fd, data, offsetOrNull(position)); } catch (error) { throw failure(error, 'write', [fd]); } };
  files.readv = (fd, buffers, position, callback) => { if (typeof position === 'function') [position, callback] = [null, position]; const list = vectors(buffers); asyncCall('read', fd, list.reduce((n, b) => n + b.length, 0), offsetOrNull(position)).then(data => process.nextTick(callback, null, scatter(list, bytes(data)), buffers), error => process.nextTick(callback, failure(error, 'read', [fd]))); };
  files.writev = (fd, buffers, position, callback) => { if (typeof position === 'function') [position, callback] = [null, position]; asyncCall('write', fd, Buffer.concat(vectors(buffers)), offsetOrNull(position)).then(written => process.nextTick(callback, null, written, buffers), error => process.nextTick(callback, failure(error, 'write', [fd]))); };
  files.readv[Symbol.for('nodejs.util.promisify.custom')] = (...args) => new Promise((resolve, reject) => files.readv(...args, (error, bytesRead, buffers) => error ? reject(error) : resolve({ bytesRead, buffers })));
  files.writev[Symbol.for('nodejs.util.promisify.custom')] = (...args) => new Promise((resolve, reject) => files.writev(...args, (error, bytesWritten, buffer) => error ? reject(error) : resolve({ bytesWritten, buffer })));
  class Glob {
    #pattern;
    #test;
    constructor(pattern) {
      if (typeof pattern !== 'string') throw typeError('pattern', 'of type string', pattern);
      this.#pattern = pattern;
      const magic = pattern.search(/[\\*?[{!]|[@+]\(/);
      if (magic < 0) { this.#test = text => text === pattern; return; }
      if (pattern[magic] !== '*') return;
      const prefix = pattern.slice(0, magic);
      const recursive = (!prefix || prefix.endsWith('/')) && pattern.startsWith('**/', magic);
      const name = pattern.slice(magic + (recursive ? 3 : 0));
      if (name === '**' && (!prefix || prefix.endsWith('/'))) this.#test = text => text.startsWith(prefix);
      else if (recursive && !prefix && !/[\\*?[{!]|[@+]\(/.test(name)) {
        const tail = '/' + name;
        this.#test = text => text === name || text.endsWith(tail);
      } else if (/^\*[^\\/*?[{(]*$/.test(name)) {
        const tail = name.slice(1);
        if (recursive && !tail) this.#test = text => !!text && !text.endsWith('/') && text.startsWith(prefix);
        else if (recursive && !prefix) this.#test = text => text.endsWith(tail);
        else this.#test = text => text.length >= prefix.length + tail.length && text.startsWith(prefix) && text.endsWith(tail) && (recursive || !text.includes('/', prefix.length));
      } else if (!prefix && /^\*\.\{[\w-]+(?:,[\w-]+)+\}$/.test(name)) {
        const tails = name.slice(3, -1).split(',').map(ext => '.' + ext);
        this.#test = text => {
          for (let i = 0; i < tails.length; i++) if (text.endsWith(tails[i])) return recursive || !text.includes('/');
          return false;
        };
      }
    }
    match(text) {
      if (typeof text !== 'string') throw typeError('path', 'of type string', text);
      if (windows) text = text.replaceAll('\\', '/');
      return this.#test ? this.#test(text) : sync('glob.match', this.#pattern, text);
    }
    #scan(root, async) {
      if (typeof root === 'string') root = { cwd: root };
      else if (root != null && typeof root !== 'object') throw typeError('options', 'an object', root);
      const { cwd, dot, absolute, followSymlinks, throwErrorOnBrokenSymlink, onlyFiles } = root ?? {};
      if (cwd != null && typeof cwd !== 'string') throw typeError('options.cwd', 'of type string', cwd);
      if (this.#pattern.includes('\0') || cwd?.includes('\0')) throw error(TypeError, 'ERR_INVALID_ARG_VALUE', 'The pattern and cwd must not contain null bytes');
      const pattern = windows ? this.#pattern.replaceAll('\\', '/') : this.#pattern;
      const base = path.parse(pattern).root;
      const options = { dot: !!dot, absolute: !!base || !!absolute, followSymlinks: !!followSymlinks, throwErrorOnBrokenSymlink: !!throwErrorOnBrokenSymlink, onlyFiles: !!(onlyFiles ?? true) };
      return (async ? asyncCall : sync)('glob.scan', base ? pattern.slice(base.length) || '.' : pattern, path.resolve(base || cwd || ''), options, async);
    }
    scanSync(root) {
      const names = this.#scan(root, false);
      return (names ? names.split('\0') : []).values();
    }
    scan(root) {
      const pending = this.#scan(root, true);
      return (async function* () {
        const names = codec.decode(await pending, 0);
        if (names) for (const name of names.split('\0')) yield name;
      })();
    }
  }
  const fold = windows || info.platform === 'darwin', split = text => text.split(windows ? /[\\/]+/ : /\/+/).filter(Boolean);
  const expand = text => { const brace = /\{([^{}]*,[^{}]*)\}/.exec(text); return brace ? brace[1].split(',').flatMap(part => expand(text.slice(0, brace.index) + part + text.slice(brace.index + brace[0].length))) : [text]; };
  const segment = (text, ci = fold) => {
    if (text === '**' || !/[*?[]/.test(text)) return text;
    let source = '';
    for (let i = 0; i < text.length; i++) {
      const c = text[i], end = c === '[' ? text.indexOf(']', i + 2) : -1;
      if (c === '*') source += '.*';
      else if (c === '?') source += '.';
      else if (end > 0) { source += '[' + (text[i + 1] === '!' ? '^' + text.slice(i + 2, end) : text.slice(i + 1, end)) + ']'; i = end; }
      else source += c.replace(/[.+^$|{}()[\]\\]/, '\\$&');
    }
    return new RegExp(`^${text[0] === '.' ? '' : '(?!\\.)'}${source}$`, ci ? 'i' : '');
  };
  const named = (part, name) => typeof part === 'string' ? (fold ? part.toLowerCase() === name.toLowerCase() : part === name) : part.test(name);
  const globbed = (parts, names, i = 0, j = 0) => i === parts.length ? j === names.length : parts[i] === '**' ? globbed(parts, names, i + 1, j) || (j < names.length && names[j][0] !== '.' && globbed(parts, names, i, j + 1)) : j < names.length && named(parts[i], names[j]) && globbed(parts, names, i + 1, j + 1);
  const glob = function* (patterns, o = {}) {
    const cwd = o.cwd === undefined ? call('cwd') : pathArg(o.cwd), results = new Map(), excludes = Array.isArray(o.exclude) && o.exclude.flatMap(expand).map(text => split(text).map(segment));
    const excluded = (rel, entry) => excludes ? excludes.some(parts => globbed(parts, split(rel))) : !!o.exclude?.(o.withFileTypes ? entry : rel);
    const walk = function* (dir, rel, parts, index) {
      if (index === parts.length) return void results.set(rel, new Dirent(path.basename(dir), S.S_IFDIR, path.dirname(dir)));
      const part = parts[index];
      if (part === '**') {
        yield* walk(dir, rel, parts, index + 1);
        for (const entry of yield ['readdir', dir]) {
          const next = path.join(rel, entry.name);
          if (entry.name[0] === '.' || excluded(next, entry)) continue;
          if (entry.isDirectory()) yield* walk(path.join(dir, entry.name), next, parts, index);
          else if (index === parts.length - 1) results.set(next, entry);
        }
        return;
      }
      const list = typeof part === 'string' ? [yield ['lstat', path.join(dir, part)]].filter(Boolean).map(stats => new Dirent(part, stats.mode & S.S_IFMT, dir)) : (yield ['readdir', dir]).filter(entry => part.test(entry.name));
      for (const entry of list) {
        const next = path.join(rel, entry.name);
        if (excluded(next, entry)) continue;
        if (index === parts.length - 1) results.set(next, entry);
        else if (entry.isDirectory() || entry.isSymbolicLink()) yield* walk(path.join(dir, entry.name), next, parts, index + 1);
      }
    };
    for (const pattern of new Set([patterns].flat().flatMap(expand))) {
      const root = path.isAbsolute(pattern) ? path.parse(pattern).root : '';
      yield* walk(root || cwd, root || '.', split(pattern.slice(root.length)).map(text => segment(text)), 0);
    }
    return o.withFileTypes ? [...results.values()] : [...results.keys()];
  };
  files.globSync = (pattern, o) => {
    const steps = glob(pattern, o);
    let step = steps.next();
    while (!step.done) { const [op, file] = step.value; let result; try { result = op === 'readdir' ? files.readdirSync(file, { withFileTypes: true }) : files.lstatSync(file, { throwIfNoEntry: false }); } catch { result = op === 'readdir' ? [] : undefined; } step = steps.next(result); }
    return step.value;
  };
  files.promises.glob = async function* (pattern, o) {
    const steps = glob(pattern, o);
    let step = steps.next();
    while (!step.done) { const [op, file] = step.value; let result; try { result = op === 'readdir' ? await files.promises.readdir(file, { withFileTypes: true }) : await files.promises.lstat(file); } catch { result = op === 'readdir' ? [] : undefined; } step = steps.next(result); }
    yield* step.value;
  };
  files.glob = (pattern, o, callback) => { if (typeof o === 'function') [o, callback] = [{}, o]; Array.fromAsync(files.promises.glob(pattern, o)).then(list => process.nextTick(callback, null, list), error => process.nextTick(callback, error)); };
  class Dir {
    #path; #entries;
    constructor(path, entries) { this.#path = path; this.#entries = entries; }
    get path() { return this.#path; }
    readSync() { if (!this.#entries) throw error(Error, 'ERR_DIR_CLOSED', 'Directory handle was closed'); return this.#entries.shift() ?? null; }
    read(callback) { if (!callback) { try { return Promise.resolve(this.readSync()); } catch (error) { return Promise.reject(error); } } const entry = this.readSync(); queueMicrotask(() => callback(null, entry)); }
    closeSync() { if (!this.#entries) throw error(Error, 'ERR_DIR_CLOSED', 'Directory handle was closed'); this.#entries = null; }
    close(callback) { let failed = null; try { this.closeSync(); } catch (error) { if (!callback) return Promise.reject(error); failed = error; } if (callback) queueMicrotask(() => callback(failed)); else return Promise.resolve(); }
    async *entries() { try { for (let entry; (entry = this.readSync());) yield entry; } finally { if (this.#entries) this.closeSync(); } }
    [Symbol.asyncIterator]() { return this.entries(); }
    [Symbol.dispose]() { if (this.#entries) this.closeSync(); }
    [Symbol.asyncDispose]() { return this.#entries ? this.close() : Promise.resolve(); }
  }
  files.Dir = Dir;
  files.opendirSync = (value, o) => new Dir(pathArg(value), files.readdirSync(value, { ...options(o), withFileTypes: true }));
  files.promises.opendir = async (value, o) => new Dir(pathArg(value), await files.promises.readdir(value, { ...options(o), withFileTypes: true }));
  files.opendir = (value, o, callback) => { if (typeof o === 'function') { callback = o; o = {}; } files.promises.opendir(value, o).then(dir => process.nextTick(callback, null, dir), error => process.nextTick(callback, error)); };
  // The errors of Node.js for cp(): a SystemError with the code of the case, and the OS code in `info`.
  const cpPrefixes = { ERR_FS_CP_DIR_TO_NON_DIR: 'Cannot overwrite non-directory with directory', ERR_FS_CP_EEXIST: 'Target already exists', ERR_FS_CP_EINVAL: 'Invalid src or dest', ERR_FS_CP_FIFO_PIPE: 'Cannot copy a FIFO pipe', ERR_FS_CP_NON_DIR_TO_DIR: 'Cannot overwrite directory with non-directory', ERR_FS_CP_SOCKET: 'Cannot copy a socket file', ERR_FS_CP_SYMLINK_TO_SUBDIRECTORY: 'Cannot overwrite symlink in subdirectory of self', ERR_FS_CP_UNKNOWN: 'Cannot copy an unknown file type', ERR_FS_EISDIR: 'Path is a directory' };
  const cpError = (code, inner, message, at) => { const errno = constants.errno[inner]; return Object.assign(new Error(`${cpPrefixes[code]}: cp returned ${inner} (${message}) ${at}`), { name: 'SystemError', code, errno, syscall: 'cp', path: at, info: { code: inner, message, path: at, syscall: 'cp', errno } }); };
  const inside = (parent, child) => { const a = path.resolve(parent).split(path.sep).filter(Boolean), b = path.resolve(child).split(path.sep).filter(Boolean); return a.every((part, i) => b[i] === part); };
  const cpOptions = o => {
    if (o === undefined) o = {};
    if (o === null || typeof o !== 'object') throw typeError('options', 'of type object', o);
    o = { dereference: false, errorOnExist: false, force: true, preserveTimestamps: false, recursive: false, verbatimSymlinks: false, mode: 0, ...o };
    for (const key of ['dereference', 'errorOnExist', 'force', 'preserveTimestamps', 'recursive', 'verbatimSymlinks']) if (typeof o[key] !== 'boolean') throw typeError(`options.${key}`, 'of type boolean', o[key]);
    if (o.dereference && o.verbatimSymlinks) throw error(TypeError, 'ERR_INCOMPATIBLE_OPTION_PAIR', 'Option "dereference" cannot be used in combination with option "verbatimSymlinks"');
    integer(o.mode, 'options.mode', 0, Number.MAX_SAFE_INTEGER);
    if (o.filter !== undefined && typeof o.filter !== 'function') throw typeError('options.filter', 'of type function', o.filter);
    return o;
  };
  // Yields the file operations, so cpSync() and cp() share it. `peek` gives null for a missing file, `link` for a file that is not a link.
  const copy = function* (from, to, o, nested) {
    // As in Node.js, the filter runs before any check, so a filtered entry can't fail.
    if (o.filter && !(yield ['filter', from, to])) return;
    const source = yield [o.dereference ? 'stat' : 'lstat', from], target = yield ['peek', to, o.dereference];
    if (target) {
      if (target.ino && target.dev && target.ino === source.ino && target.dev === source.dev) throw cpError('ERR_FS_CP_EINVAL', 'EINVAL', 'src and dest cannot be the same', to);
      // As in Node.js, only the top entry checks the file types; a nested copy fails on the file operation.
      if (!nested && source.isDirectory() && !target.isDirectory()) throw cpError('ERR_FS_CP_DIR_TO_NON_DIR', 'EISDIR', `cannot overwrite non-directory ${to} with directory ${from}`, to);
      if (!nested && !source.isDirectory() && target.isDirectory()) throw cpError('ERR_FS_CP_NON_DIR_TO_DIR', 'ENOTDIR', `cannot overwrite directory ${to} with non-directory ${from}`, to);
    }
    if (source.isDirectory() && inside(from, to)) throw cpError('ERR_FS_CP_EINVAL', 'EINVAL', `cannot copy ${from} to a subdirectory of self ${to}`, to);
    if (!nested) {
      const top = path.resolve(path.dirname(from));
      for (let parent = path.resolve(path.dirname(to)); parent !== top && parent !== path.parse(parent).root; parent = path.dirname(parent)) {
        const stats = yield ['peek', parent, true];
        if (!stats) break;
        if (stats.ino === source.ino && stats.dev === source.dev) throw cpError('ERR_FS_CP_EINVAL', 'EINVAL', `cannot copy ${from} to a subdirectory of self ${to}`, to);
      }
    }
    if (!nested && !(yield ['peek', path.dirname(to), true])) yield ['mkdir', path.dirname(to), { recursive: true }];
    if (source.isDirectory()) {
      if (!o.recursive) throw cpError('ERR_FS_EISDIR', 'EISDIR', `${from} is a directory (not copied)`, from);
      if (!target) yield ['mkdir', to];
      else if (o.errorOnExist && !o.force) throw cpError('ERR_FS_CP_EEXIST', 'EEXIST', `${to} already exists`, to);
      for (const name of yield ['readdir', from]) yield* copy(path.join(from, name), path.join(to, name), o, true);
      if (!target) yield ['chmod', to, source.mode & 0o7777];
      if (o.preserveTimestamps) yield ['utimes', to, source.atime, source.mtime];
    } else if (source.isFile() || source.isCharacterDevice() || source.isBlockDevice()) {
      if (target && !o.force) { if (o.errorOnExist) throw cpError('ERR_FS_CP_EEXIST', 'EEXIST', `${to} already exists`, to); return; }
      if (target) yield target.isDirectory() ? ['rm', to, { recursive: true }] : ['unlink', to];
      yield ['copyFile', from, to, o.mode];
      if (o.preserveTimestamps) yield ['utimes', to, source.atime, source.mtime];
    } else if (source.isSymbolicLink()) {
      let link = yield ['readlink', from];
      if (!o.verbatimSymlinks && !path.isAbsolute(link)) link = path.resolve(path.dirname(from), link);
      const current = target && (yield ['link', to]);
      if (!current) { yield ['symlink', link, to]; return; }
      const resolved = path.isAbsolute(current) ? current : path.resolve(path.dirname(to), current);
      const directory = (yield ['stat', from]).isDirectory();
      if (directory && inside(link, resolved)) throw cpError('ERR_FS_CP_EINVAL', 'EINVAL', `cannot copy ${link} to a subdirectory of self ${resolved}`, to);
      if (directory && inside(resolved, link)) throw cpError('ERR_FS_CP_SYMLINK_TO_SUBDIRECTORY', 'EINVAL', `cannot overwrite ${resolved} with ${link}`, to);
      yield ['unlink', to];
      yield ['symlink', link, to];
    } else if (source.isSocket()) throw cpError('ERR_FS_CP_SOCKET', 'EINVAL', `cannot copy a socket file: ${to}`, to);
    else if (source.isFIFO()) throw cpError('ERR_FS_CP_FIFO_PIPE', 'EINVAL', `cannot copy a FIFO pipe: ${to}`, to);
    else throw cpError('ERR_FS_CP_UNKNOWN', 'EINVAL', `cannot copy an unknown file type: ${to}`, to);
  };
  const notLink = error => { if (error.code === 'EINVAL' || error.code === 'UNKNOWN') return null; throw error; };
  files.cpSync = (from, to, o) => {
    o = cpOptions(o);
    const steps = copy(pathArg(from, 'src'), pathArg(to, 'dest'), o);
    for (let step = steps.next(); !step.done;) {
      const [op, ...args] = step.value;
      let result;
      if (op === 'filter') { result = o.filter(...args); if (typeof result?.then === 'function') throw error(TypeError, 'ERR_INVALID_RETURN_VALUE', 'Expected a boolean from the "filter" function, but got an instance of Promise.'); }
      else if (op === 'peek') result = files[args[1] ? 'statSync' : 'lstatSync'](args[0], { throwIfNoEntry: false }) ?? null;
      else if (op === 'link') { try { result = files.readlinkSync(args[0]); } catch (failed) { result = notLink(failed); } }
      else result = files[op + 'Sync'](...args);
      step = steps.next(result);
    }
  };
  files.promises.cp = async (from, to, o) => {
    o = cpOptions(o);
    const steps = copy(pathArg(from, 'src'), pathArg(to, 'dest'), o);
    for (let step = steps.next(); !step.done;) {
      const [op, ...args] = step.value;
      step = steps.next(op === 'filter' ? await o.filter(...args) : op === 'peek' ? await files.promises[args[1] ? 'stat' : 'lstat'](args[0]).catch(failed => { if (failed.code === 'ENOENT') return null; throw failed; }) : op === 'link' ? await files.promises.readlink(args[0]).catch(notLink) : await files.promises[op](...args));
    }
  };
  files.cp = (from, to, o, callback) => { if (typeof o === 'function') { callback = o; o = undefined; } if (typeof callback !== 'function') throw typeError('cb', 'of type function', callback); cpOptions(o); files.promises.cp(from, to, o).then(() => process.nextTick(callback, null), error => process.nextTick(callback, error)); };
  // The OS watches change once per task, after all its fs.watch() and close() calls.
  let committing = false;
  const watchIgnores = new WeakMap();
  const commit = () => { if (!committing) { committing = true; queueMicrotask(() => { committing = false; sync('watch.commit'); }); } };
  files.watch = (value, o = {}, listener) => {
    if (typeof o === 'function') { listener = o; o = {}; }
    o = options(o);
    const list = Array.isArray(o.ignore), ignore = o.ignore == null ? null : (list ? o.ignore : [o.ignore]).map((item, i) => {
      const name = list ? `options.ignore[${i}]` : 'options.ignore';
      if (typeof item === 'string') { if (!item) throw Object.assign(new TypeError(`The property '${name}' must be a non-empty string. Received ''`), { code: 'ERR_INVALID_ARG_VALUE' }); return file => path.matchesGlob(file, item); }
      if (item instanceof RegExp) return file => { item.lastIndex = 0; return item.test(file); };
      if (typeof item === 'function') return item;
      throw typeError(name, 'of type string or an instance of RegExp or Function', item);
    });
    const id = sync('watch', pathArg(value), { ...o, ignore: undefined }), watcher = new EventEmitter();
    if (ignore) watchIgnores.set(watcher, ignore); commit(); watcher.close = () => { if (!watchers.delete(id)) return; sync('unwatch', id); commit(); watcher.emit('close'); }; watcher.ref = () => { watcher._ref = true; return watcher; }; watcher.unref = () => { watcher._ref = false; return watcher; }; watcher._ref = o.persistent !== false; watchers.set(id, watcher); if (listener) watcher.on('change', listener); if (o.signal?.aborted) process.nextTick(watcher.close); else if (o.signal) { o.signal.addEventListener('abort', watcher.close, { once: true }); watcher.once('close', () => o.signal.removeEventListener('abort', watcher.close)); } return watcher; };
  files.promises.watch = async function* (value, o = {}) { const watcher = files.watch(value, { ...options(o), signal: undefined }); try { for await (const [eventType, filename] of EventEmitter.on(watcher, 'change', { signal: options(o).signal })) yield { eventType, filename }; } finally { watcher.close(); } };
  const polls = new Map();
  files.watchFile = (value, o, listener) => {
    if (typeof o === 'function') { listener = o; o = {}; }
    const file = pathArg(value);
    // Keep polling when a parent is inaccessible or is not a directory.
    const current = () => {
      let stats;
      try { stats = files.statSync(file, { throwIfNoEntry: false }); } catch {}
      return stats ?? new Stats(new Array(14).fill(0));
    };
    let entry = polls.get(file);
    if (!entry) {
      entry = Object.assign(new EventEmitter(), { previous: current(), ref() { this.timer.ref(); return this; }, unref() { this.timer.unref(); return this; } });
      entry.timer = setInterval(() => { const next = current(), previous = entry.previous; entry.previous = next; if (['mtimeMs', 'ctimeMs', 'size', 'ino', 'mode', 'nlink'].some(name => next[name] !== previous[name])) entry.emit('change', next, previous); }, o?.interval ?? 5007);
      if (o?.persistent === false) entry.timer.unref();
      polls.set(file, entry);
    }
    entry.on('change', listener);
    return entry;
  };
  files.unwatchFile = (value, listener) => { const file = pathArg(value), entry = polls.get(file); if (!entry) return; if (listener) entry.off('change', listener); else entry.removeAllListeners('change'); if (!entry.listenerCount('change')) { clearInterval(entry.timer); polls.delete(file); } };
  const poll = () => { if (!pending.size && !watchers.size && !signaled) return; each(sync('poll'), event => { if (event.signal) { if (event.signal === 'SIGWINCH') for (const stream of resizing) stream.emit('resize'); signalTarget?.emit(event.signal, event.signal, event.number); } else if (event.watch) { const watcher = watchers.get(event.id); if (!watcher) return; if (event.error) watcher.emit('error', new Error(event.error)); else for (const p of event.paths) if (!watchIgnores.get(watcher)?.some(test => test(p))) watcher.emit('change', event.event, p); } else { const item = pending.get(event.id); pending.delete(event.id); if (item) { if (event.error) item.reject(Object.assign(new Error(event.error), { code: event.code ?? undefined })); else item.resolve(event.value); } } }); };
  poll.pending = () => { if (pending.size) return true; for (const watcher of watchers.values()) if (watcher._ref) return true; return false; };

  const os = {
    EOL: windows ? '\r\n' : '\n', devNull: windows ? '\\\\.\\nul' : '/dev/null',
    platform: () => info.platform, arch: () => info.arch, machine: () => details().machine, release: () => details().release, version: () => details().version,
    type: () => ({ darwin: 'Darwin', win32: 'Windows_NT', linux: 'Linux' })[info.platform],
    homedir: () => info.homedir, tmpdir: () => {
      // As in Node.js, read the environment at each call and drop one trailing separator.
      const env = globalThis.process?.env;
      if (!env) return String(info.tmpdir).replace(/(.)[\\/]+$/, '$1');
      if (windows) { const path = env.TEMP || env.TMP || `${env.SystemRoot || env.windir}\\temp`; return path.length > 1 && path.endsWith('\\') && path.at(-2) !== ':' ? path.slice(0, -1) : path; }
      const path = env.TMPDIR || env.TMP || env.TEMP || '/tmp';
      return path.length > 1 && path.endsWith('/') ? path.slice(0, -1) : path;
    },
    hostname: () => info.hostname, endianness: () => 'LE',
    availableParallelism: () => info.parallelism,
    cpus: () => { const live = sync('os.cpus'); return Array.from({ length: live.length || info.parallelism }, (_, index) => { const [user = 0, nice = 0, sys = 0, idle = 0, irq = 0, speed = 0] = live[index] ?? []; return { model: details().model, speed: speed || details().speed, times: { user, nice, sys, idle, irq } }; }); },
    totalmem: () => details().totalmem, freemem: () => sync('os.freemem'), uptime: () => sync('os.uptime'), loadavg: () => sync('os.loadavg'),
    networkInterfaces: () => sync('os.interfaces'),
    userInfo: () => ({ ...details().user }),
    getPriority: (pid = 0) => priority('uv_os_getpriority', pid),
    setPriority(pid, value) { if (value === undefined) [pid, value] = [0, pid]; if (!Number.isInteger(value) || value < -20 || value > 19) throw Object.assign(new RangeError(`The value of "priority" is out of range. It must be >= -20 && <= 19. Received ${inspect(value)}`), { code: 'ERR_OUT_OF_RANGE' }); priority('uv_os_setpriority', pid, value); },
    constants: { UV_UDP_REUSEADDR: 4, dlopen: constants.dlopen, signals: constants.signals, errno: constants.errno, priority: { PRIORITY_LOW: 19, PRIORITY_BELOW_NORMAL: 10, PRIORITY_NORMAL: 0, PRIORITY_ABOVE_NORMAL: -7, PRIORITY_HIGH: -14, PRIORITY_HIGHEST: -20 } },
  };
  const priority = (syscall, pid, value) => {
    if (typeof pid !== 'number') throw Object.assign(new TypeError('The "pid" argument must be of type number.' + ' Received ' + received(pid)), { code: 'ERR_INVALID_ARG_TYPE' });
    try { return sync('os.priority', pid, value ?? null); } catch (error) {
      const info = { errno: -(constants.errno[error.code] ?? 0), code: error.code, message: { ESRCH: 'no such process', EACCES: 'permission denied', EPERM: 'operation not permitted' }[error.code] ?? error.message, syscall };
      throw Object.assign(new Error(`A system error occurred: ${syscall} returned ${info.code} (${info.message})`), { name: 'SystemError', code: 'ERR_SYSTEM_ERROR', errno: info.errno, syscall, info });
    }
  };

  const promisify = fn => {
    if (typeof fn !== 'function') throw Object.assign(new TypeError('The "original" argument must be of type function'), { code: 'ERR_INVALID_ARG_TYPE' });
    if (fn[promisify.custom]) return fn[promisify.custom];
    const promised = function(...args) { return new Promise((resolve, reject) => fn.call(this, ...args, (error, ...values) => error ? reject(error) : resolve(values[0]))); };
    // As in Node.js, the result has the prototype and the own properties of the original, like its name.
    Object.setPrototypeOf(promised, Object.getPrototypeOf(fn));
    Object.defineProperty(promised, promisify.custom, { value: promised });
    return Object.defineProperties(promised, Object.getOwnPropertyDescriptors(fn));
  };
  promisify.custom = Symbol.for('nodejs.util.promisify.custom');
  const tag = value => Object.prototype.toString.call(value).slice(8, -1);
  const brand = (method, value) => { if (value === null || typeof value !== 'object') return false; try { method.call(value); return true; } catch { return false; } };
  const getter = (proto, name) => Object.getOwnPropertyDescriptor(proto, name).get, byteLength = getter(ArrayBuffer.prototype, 'byteLength'), sharedLength = typeof SharedArrayBuffer !== 'undefined' ? getter(SharedArrayBuffer.prototype, 'byteLength') : () => { throw 0; };
  const dataLength = getter(DataView.prototype, 'byteLength'), source = getter(RegExp.prototype, 'source'), mapSize = getter(Map.prototype, 'size'), setSize = getter(Set.prototype, 'size');
  const types = {
    isAnyArrayBuffer: v => brand(byteLength, v) || brand(sharedLength, v), isArrayBuffer: v => brand(byteLength, v), isSharedArrayBuffer: v => brand(sharedLength, v),
    isArrayBufferView: v => ArrayBuffer.isView(v), isTypedArray: v => ArrayBuffer.isView(v) && !(v instanceof DataView), isDataView: v => brand(dataLength, v),
    isDate: v => brand(Date.prototype.getTime, v), isRegExp: v => v !== RegExp.prototype && brand(source, v), isMap: v => brand(mapSize, v), isSet: v => brand(setSize, v), isWeakMap: v => brand(WeakMap.prototype.has, v), isWeakSet: v => brand(WeakSet.prototype.has, v),
    isPromise: v => v instanceof Promise, isNativeError: v => Error.isError(v), isCryptoKey: v => typeof CryptoKey !== 'undefined' && v instanceof CryptoKey, isExternal: () => false,
    isAsyncFunction: v => typeof v === 'function' && tag(v).startsWith('Async'), isGeneratorFunction: v => typeof v === 'function' && tag(v).endsWith('GeneratorFunction'), isGeneratorObject: v => tag(v) === 'Generator' || tag(v) === 'AsyncGenerator',
    isMapIterator: v => tag(v) === 'Map Iterator', isSetIterator: v => tag(v) === 'Set Iterator', isModuleNamespaceObject: v => tag(v) === 'Module', isArgumentsObject: v => tag(v) === 'Arguments',
    isBoxedPrimitive: v => ['Number', 'String', 'Boolean', 'BigInt', 'Symbol'].some(name => types[`is${name}Object`](v)),
  };
  for (const name of ['Number', 'String', 'Boolean', 'BigInt', 'Symbol']) types[`is${name}Object`] = v => brand(globalThis[name].prototype.valueOf, v);
  for (const name of ['Uint8Array', 'Uint8ClampedArray', 'Uint16Array', 'Uint32Array', 'Int8Array', 'Int16Array', 'Int32Array', 'Float16Array', 'Float32Array', 'Float64Array', 'BigInt64Array', 'BigUint64Array']) types['is' + name] = v => ArrayBuffer.isView(v) && tag(v) === name;
  const colors = inspect.colors;
  const invalid = (name, value) => Object.assign(new TypeError(`The argument '${name}' is invalid. Received ${inspect(value)}`), { code: 'ERR_INVALID_ARG_VALUE' });
  const parseArgs = ({ args = info.argv.slice(info.isPackaged ? 1 : 2), options = {}, strict = true, allowPositionals = !strict, allowNegative = false, tokens: withTokens = false } = {}) => {
    const values = { __proto__: null }, positionals = [], tokens = [];
    const short = Object.fromEntries(Object.entries(options).filter(([, o]) => o.short).map(([name, o]) => [o.short, name]));
    const fail = (code, message) => { throw Object.assign(new TypeError(message), { code }); };
    const store = (name, rawName, index, value, inline, negative) => {
      const option = options[name];
      if (strict && !option) fail('ERR_PARSE_ARGS_UNKNOWN_OPTION', `Unknown option '${rawName}'`);
      if (strict && option?.type === 'string' && value === undefined) fail('ERR_PARSE_ARGS_INVALID_OPTION_VALUE', `Option '${rawName} <value>' argument missing`);
      if (strict && option?.type === 'boolean' && inline) fail('ERR_PARSE_ARGS_INVALID_OPTION_VALUE', `Option '${rawName}' does not take an argument`);
      if (strict && option?.type === 'string' && !inline && value.length > 1 && value[0] === '-') fail('ERR_PARSE_ARGS_INVALID_OPTION_VALUE', `Option '${rawName}' argument is ambiguous.\nDid you forget to specify the option argument for '${rawName}'?\nTo specify an option argument starting with a dash use '--${name}=-XYZ'${rawName[1] === '-' ? '' : ` or '${rawName}-XYZ'`}.`);
      tokens.push({ kind: 'option', name, rawName, index, value, inlineValue: value === undefined ? undefined : inline });
      const result = option?.type === 'boolean' || negative ? !negative : value ?? true;
      if (option?.multiple) (values[name] ??= []).push(result); else values[name] = result;
    };
    for (let i = 0; i < args.length; i++) {
      const arg = args[i];
      if (arg === '--') { tokens.push({ kind: 'option-terminator', index: i }); for (const rest of args.slice(i + 1)) { if (!allowPositionals) fail('ERR_PARSE_ARGS_UNEXPECTED_POSITIONAL', `Unexpected argument '${rest}'. This command does not take positional arguments`); positionals.push(rest); tokens.push({ kind: 'positional', index: ++i, value: rest }); } break; }
      if (arg.startsWith('--')) {
        const eq = arg.indexOf('=', 3), name = eq > 0 ? arg.slice(2, eq) : arg.slice(2);
        if (eq > 0) store(name, '--' + name, i, arg.slice(eq + 1), true);
        else if (allowNegative && name.startsWith('no-') && (!strict || options[name.slice(3)]?.type === 'boolean')) store(name.slice(3), arg, i, undefined, false, true);
        else if (options[name]?.type === 'string') store(name, arg, i, i + 1 < args.length ? args[++i] : undefined, false);
        else store(name, arg, i, undefined, false);
      } else if (arg.startsWith('-') && arg !== '-') {
        for (let j = 1; j < arg.length; j++) {
          const letter = arg[j], name = short[letter] ?? letter;
          if (options[name]?.type !== 'string') { store(name, '-' + letter, i, undefined, false); continue; }
          if (j + 1 < arg.length) store(name, '-' + letter, i, arg.slice(j + 1), true);
          else store(name, '-' + letter, i, i + 1 < args.length ? args[++i] : undefined, false);
          break;
        }
      } else {
        if (!allowPositionals) fail('ERR_PARSE_ARGS_UNEXPECTED_POSITIONAL', `Unexpected argument '${arg}'. This command does not take positional arguments`);
        positionals.push(arg); tokens.push({ kind: 'positional', index: i, value: arg });
      }
    }
    for (const [name, option] of Object.entries(options)) if (option.default !== undefined && values[name] === undefined) values[name] = option.default;
    return withTokens ? { values, positionals, tokens } : { values, positionals };
  };
  const systemError = errno => {
    if (typeof errno !== 'number') throw typeError('err', 'of type number', errno);
    if (errno >= 0 || !Number.isSafeInteger(errno)) throw rangeError('err', 'a negative integer', errno);
    const name = Object.keys(constants.errno).find(key => constants.errno[key] === -errno);
    return messages[name] ? [name, messages[name]] : [`Unknown system error ${errno}`, `Unknown system error ${errno}`];
  };
  const token = /[^!#$%&'*+\-.^_`|~A-Za-z0-9]/, quoted = /[^\t\u0020-~\u0080-\u00FF]/, lower = text => text.replace(/[A-Z]+/g, c => c.toLowerCase());
  const mimeError = (production, text, index) => error(TypeError, 'ERR_INVALID_MIME_SYNTAX', `The MIME syntax for a ${production} in "${text}" is invalid${index !== -1 ? ` at ${index}` : ''}`);
  const mimeToken = (value, production) => { value = `${value}`; const index = value.search(token); if (!value || index !== -1) throw mimeError(production, value, index); return lower(value); };
  let parseParams;
  class MIMEParams {
    #data = new Map();
    static {
      parseParams = (params, text) => {
        const end = text.search(/[\r\n\t ]*$/), data = params.#data;
        for (let position = 0; position < end;) {
          position += text.slice(position).search(/[^\r\n\t ]|$/);
          const after = text.slice(position).search(/[;=]|$/) + position, name = lower(text.slice(position, after));
          position = after;
          if (position < end && text[position++] === ';') continue;
          if (position >= end) break;
          let value;
          if (text[position] === '"') {
            const match = /^(?:([\\]$)|[\\][\s\S]|[^"])*(?:(")|$)/u.exec(text.slice(++position));
            position += match[0].length;
            value = (match[1] || match[2] ? match[0].slice(0, -1) : match[0]).replace(/\\([\s\S])/g, '$1') + (match[1] ? '\\' : '');
          } else {
            const valueEnd = text.indexOf(';', position), raw = valueEnd === -1 ? text.slice(position) : text.slice(position, valueEnd);
            position += raw.length;
            value = raw.slice(0, raw.search(/[\r\n\t ]*$/));
            if (!value) continue;
          }
          if (name && name.search(token) === -1 && value.search(quoted) === -1 && !data.has(name)) data.set(name, value);
          position++;
        }
      };
    }
    delete(name) { this.#data.delete(name); }
    get(name) { return this.#data.get(name) ?? null; }
    has(name) { return this.#data.has(name); }
    set(name, value) { name = `${name}`; value = `${value}`; const index = name.search(token); if (!name || index !== -1) throw mimeError('parameter name', name, index); const bad = value.search(quoted); if (bad !== -1) throw mimeError('parameter value', value, bad); this.#data.set(name, value); }
    entries() { return this.#data.entries(); }
    keys() { return this.#data.keys(); }
    values() { return this.#data.values(); }
    toString() { let out = ''; for (const [name, value] of this.#data) out += `${out ? ';' : ''}${name}=${!value ? '""' : value.search(token) === -1 ? value : `"${value.replace(/["\\]/g, '\\$&')}"`}`; return out; }
    toJSON() { return this.toString(); }
    [Symbol.iterator]() { return this.#data.entries(); }
  }
  class MIMEType {
    #type; #subtype; #params = new MIMEParams();
    constructor(text) {
      text = `${text}`;
      let position = text.search(/[^\r\n\t ]|$/);
      const typeEnd = text.indexOf('/', position), type = typeEnd === -1 ? text.slice(position) : text.slice(position, typeEnd), typeIndex = type.search(token);
      if (!type || typeIndex !== -1 || typeEnd === -1) throw mimeError('type', text, typeIndex);
      position = typeEnd + 1;
      const subtypeEnd = text.indexOf(';', position), raw = subtypeEnd === -1 ? text.slice(position) : text.slice(position, subtypeEnd), subtype = raw.slice(0, raw.search(/[\r\n\t ]*$/)), subtypeIndex = subtype.search(token);
      if (!subtype || subtypeIndex !== -1) throw mimeError('subtype', text, subtypeIndex);
      this.#type = lower(type); this.#subtype = lower(subtype);
      parseParams(this.#params, text.slice(position + raw.length + (subtypeEnd !== -1)));
    }
    get type() { return this.#type; }
    set type(value) { this.#type = mimeToken(value, 'type'); }
    get subtype() { return this.#subtype; }
    set subtype(value) { this.#subtype = mimeToken(value, 'subtype'); }
    get essence() { return `${this.#type}/${this.#subtype}`; }
    get params() { return this.#params; }
    toString() { const params = this.#params.toString(); return this.essence + (params ? ';' + params : ''); }
    toJSON() { return this.toString(); }
  }
  // `expected` is a part of `actual`: its keys, its Set and Map entries, and its array items in order.
  const partialEqual = (actual, expected, memo = new Map()) => {
    if (Object.is(actual, expected)) return true;
    if (typeof actual !== 'object' || typeof expected !== 'object' || actual === null || expected === null) return false;
    const kind = types.isSet(expected) ? 'Set' : types.isMap(expected) ? 'Map' : Array.isArray(expected) || (ArrayBuffer.isView(expected) && !types.isDataView(expected)) ? 'list' : 'object';
    if (Object.prototype.toString.call(actual) !== Object.prototype.toString.call(expected) || Array.isArray(actual) !== Array.isArray(expected)) return false;
    if (types.isDate(expected) || types.isRegExp(expected) || types.isBoxedPrimitive(expected) || Error.isError(expected)) { if (!deepEqual(actual, expected, true)) return false; }
    if (memo.get(expected) === actual) return true;
    memo.set(expected, actual);
    if (kind === 'Set') { for (const value of expected) if (!actual.has(value) && (typeof value !== 'object' || value === null || ![...actual].some(other => partialEqual(other, value, memo)))) return false; }
    else if (kind === 'Map') { for (const [key, value] of expected) if (!actual.has(key) || !partialEqual(actual.get(key), value, memo)) return false; }
    else if (kind === 'list') {
      let at = 0;
      for (let i = 0; i < actual.length && at < expected.length; i++) if (partialEqual(actual[i], expected[at], memo)) at++;
      return at === expected.length;
    }
    for (const key of Reflect.ownKeys(expected)) if (Object.prototype.propertyIsEnumerable.call(expected, key) && (!Object.prototype.propertyIsEnumerable.call(actual, key) || !partialEqual(actual[key], expected[key], memo))) return false;
    return true;
  };
  const debugs = {};
  const util = {
    promisify, inspect, format, types, TextEncoder, TextDecoder, parseArgs,
    formatWithOptions: (options, ...args) => { if (options === null || typeof options !== 'object') throw typeError('inspectOptions', 'of type object', options); return formatWithOptions(options, ...args); },
    callbackify(fn) {
      if (typeof fn !== 'function') throw typeError('original', 'of type function', fn);
      const callbackified = function(...args) {
        const callback = args.pop();
        if (typeof callback !== 'function') throw typeError('last argument', 'of type function', callback);
        const done = (...result) => globalThis.process.nextTick(() => Reflect.apply(callback, this, result));
        Reflect.apply(fn, this, args).then(value => done(null, value), reason => done(reason || Object.assign(new Error('Promise was rejected with falsy value'), { code: 'ERR_FALSY_VALUE_REJECTION', reason })));
      };
      const descriptors = Object.getOwnPropertyDescriptors(fn);
      if (typeof descriptors.length?.value === 'number') descriptors.length.value++;
      if (typeof descriptors.name?.value === 'string') descriptors.name.value += 'Callbackified';
      Object.defineProperties(callbackified, descriptors);
      return callbackified;
    },
    inherits: (constructor, parent) => {
      if (constructor == null) throw typeError('ctor', 'of type function', constructor);
      if (parent == null) throw typeError('superCtor', 'of type function', parent);
      if (parent.prototype === undefined) throw typeError('superCtor.prototype', 'of type object', parent.prototype);
      Object.defineProperty(constructor, 'super_', { value: parent, writable: true, configurable: true }); Object.setPrototypeOf(constructor.prototype, parent.prototype); },
    isDeepStrictEqual: (a, b, skipPrototype) => deepEqual(a, b, skipPrototype ? 'skip' : true),
    isPartialDeepStrictEqual: (actual, expected) => partialEqual(actual, expected),
    // The rules of Node.js: drop each \r, `export` prefixes, `#` comments, and quoted values that can span lines. Double quotes expand `\n`.
    parseEnv(content) {
      if (typeof content !== 'string') throw Object.assign(new TypeError(`The "content" argument must be of type string. Received ${inspect(content)}`), { code: 'ERR_INVALID_ARG_TYPE' });
      const text = content.replaceAll('\r', ''), out = { __proto__: null };
      for (let at = 0; at < text.length;) {
        let end = text.indexOf('\n', at); if (end < 0) end = text.length;
        const equal = text.indexOf('=', at);
        let key = equal < 0 || equal > end ? '' : text.slice(at, equal).trim();
        if (key.startsWith('export ')) key = key.slice(7).trim();
        if (!key || key[0] === '#') { at = end + 1; continue; }
        let start = equal + 1;
        while (text[start] === ' ' || text[start] === '\t') start++;
        const quote = text[start], close = quote === '"' || quote === "'" || quote === '`' ? text.indexOf(quote, start + 1) : -1;
        if (close > 0) { const value = text.slice(start + 1, close); out[key] = quote === '"' ? value.replaceAll('\\n', '\n') : value; end = text.indexOf('\n', close); if (end < 0) end = text.length; }
        else { const value = text.slice(start, end), hash = value.indexOf('#'); out[key] = (hash < 0 ? value : value.slice(0, hash)).trim(); }
        at = end + 1;
      }
      const sorted = { __proto__: null };
      for (const key of Object.keys(out).sort()) sorted[key] = out[key];
      return sorted;
    },
    deprecate: (fn, message, code) => {
      if (typeof fn !== 'function') throw typeError('fn', 'of type function', fn);
      if (code !== undefined && typeof code !== 'string') throw typeError('code', 'of type string', code);
      let warned = false; return function(...args) { if (!warned) { warned = true; globalThis.process?.emitWarning(message, 'DeprecationWarning', code); } return new.target ? Reflect.construct(fn, args, new.target) : fn.apply(this, args); }; },
    debuglog: (section, callback) => {
      const enabled = debugs[section] ??= new RegExp(`^(?:${(globalThis.process?.env.NODE_DEBUG ?? '').replace(/[|\\{}()[\]^$+?.]/g, '\\$&').replace(/\*/g, '.*').replace(/,/g, '|')})$`, 'i').test(section) && !!globalThis.process?.env.NODE_DEBUG;
      const log = (...args) => { if (enabled) console.error(`${section.toUpperCase()} ${info.pid}: ${format(...args)}`); };
      callback?.(log);
      return Object.defineProperty(log, 'enabled', { get: () => enabled });
    },
    stripVTControlCharacters: text => { if (typeof text !== 'string') throw typeError('str', 'of type string', text); return text.replace(/\u001B\][\s\S]*?(?:\u0007|\u001B\\|\u009C)|[\u001B\u009B][[\]()#;?]*(?:\d{1,4}(?:[;:]\d{0,4})*)?[\dA-PR-TZcf-nq-uy=><~]/g, ''); },
    styleText(format, text, { validateStream = true, stream = globalThis.process?.stdout } = {}) {
      if (typeof text !== 'string') throw typeError('text', 'of type string', text);
      let skip = false;
      if (validateStream) {
        if (stream !== undefined && !(stream instanceof ReadableStream || stream instanceof WritableStream || typeof stream?.on === 'function' && (typeof stream.write === 'function' || typeof stream.pipe === 'function'))) throw typeError('stream', 'an instance of ReadableStream, WritableStream, or Stream', stream);
        const env = globalThis.process?.env ?? {};
        skip = !(env.FORCE_COLOR ? env.FORCE_COLOR !== '0' : stream?.isTTY && !('NO_COLOR' in env) && !('NODE_DISABLE_COLORS' in env) && env.TERM !== 'dumb');
      }
      // An inner close code in the text opens the outer style again, as in Node.js. Bold and dim share code 22, so it stays.
      const reopen = (text, close, open, keep) => {
        let out = '', last = 0;
        for (let at = text.indexOf(close); at !== -1; at = text.indexOf(close, at + close.length)) if (at + close.length < text.length) { out += text.slice(last, at) + (keep ? close + open : open); last = at + close.length; }
        return out + text.slice(last);
      };
      let left = '', right = '';
      for (const name of Array.isArray(format) ? format : [format]) {
        if (name === 'none') continue;
        let codes = typeof name === 'string' && colors[name];
        if (typeof name === 'string' && name[0] === '#') {
          if (!/^#(?:[\da-f]{3}){1,2}$/i.test(name)) throw error(TypeError, 'ERR_INVALID_ARG_VALUE', `The argument 'format' must be a valid hex color (#RGB or #RRGGBB). Received ${inspect(name)}`);
          const hex = name.length === 4 ? name.slice(1).replace(/./g, c => c + c) : name.slice(1);
          codes = [`38;2;${parseInt(hex.slice(0, 2), 16)};${parseInt(hex.slice(2, 4), 16)};${parseInt(hex.slice(4), 16)}`, 39];
        } else if (!codes) throw error(TypeError, 'ERR_INVALID_ARG_VALUE', `The argument 'format' must be one of: ${Object.getOwnPropertyNames(colors).map(key => `'${key}'`).join(', ')}. Received ${inspect(name)}`);
        if (skip) continue;
        const open = `\u001b[${codes[0]}m`, close = `\u001b[${codes[1]}m`;
        left += open; right = close + right;
        text = reopen(text, close, open, codes[1] === 22);
      }
      return skip ? text : left + text + right;
    },
    aborted: (signal, _resource) => new Promise(resolve => signal.aborted ? resolve() : signal.addEventListener('abort', () => resolve(), { once: true })),
    getCallSites: function getCallSites(frames = 10) {
      // As in Node.js, Error.prepareStackTrace does not run.
      const prepare = Error.prepareStackTrace, sites = {};
      Error.prepareStackTrace = undefined;
      try { Error.captureStackTrace(sites, getCallSites); } finally { Error.prepareStackTrace = prepare; }
      return sites.stack.split('\n').slice(1, 1 + (typeof frames === 'number' ? frames : 10)).map(line => {
        const [, name = '', place = line.slice(7)] = /^ {4}at (?:async )?(?:new )?(.*?) \((.*)\)$/.exec(line) ?? [];
        const [, file, row = 0, column = 0] = /^(.*?)(?::(\d+):(\d+))?$/.exec(place);
        return { functionName: name, scriptId: '0', scriptName: file, lineNumber: +row, columnNumber: +column, column: +column };
      });
    },
    convertProcessSignalToExitCode(signal) {
      const signals = constants.signals;
      if (typeof signal !== 'string' || !Object.hasOwn(signals, signal)) throw error(TypeError, 'ERR_INVALID_ARG_VALUE', `The argument 'signalCode' must be one of: ${Object.keys(signals).map(name => `'${name}'`).join(', ')}. Received ${inspect(signal)}`);
      return 128 + signals[signal];
    },
    _exceptionWithHostPort: function exceptionWithHostPort(errno, syscall, address, port, additional) {
      const target = port > 0 ? `${address}:${port}` : address ? `${address}` : '';
      const failure = Object.assign(new Error(`${syscall} ${systemError(errno)[0]}${target ? ' ' + target : ''}${additional ? ` - Local (${additional})` : ''}`), { errno, code: systemError(errno)[0], syscall, address });
      if (port > 0) failure.port = port;
      Error.captureStackTrace?.(failure, exceptionWithHostPort);
      return failure;
    },
    getSystemErrorName: errno => systemError(errno)[0],
    getSystemErrorMessage: errno => systemError(errno)[1],
    getSystemErrorMap: () => new Map(Object.entries(constants.errno).filter(([name]) => messages[name]).map(([name, errno]) => [-errno, [name, messages[name]]])),
    toUSVString: value => `${value}`.toWellFormed(),
    transferableAbortSignal: signal => { if (!(signal instanceof AbortSignal)) throw typeError('signal', 'an instance of AbortSignal', signal); return signal; },
    transferableAbortController: () => new AbortController(),
    MIMEType, MIMEParams,
  };
  util.debug = util.debuglog;

  const domain = (value, unicode) => {
    value = `${value}`;
    if (!value) return '';
    const a = new URL('ws://x'), b = new URL('ws://y');
    a.hostname = b.hostname = value;
    if (a.hostname !== b.hostname) return '';
    return !unicode ? a.hostname : a.hostname.split('.').map(label => {
      if (!label.startsWith('xn--')) return label;
      try {
        const input = label.slice(4), basic = input.lastIndexOf('-'), output = basic > 0 ? [...input.slice(0, basic)].map(c => c.charCodeAt(0)) : [];
        let n = 128, i = 0, bias = 72;
        for (let at = basic > 0 ? basic + 1 : 0; at < input.length;) {
          const old = i;
          for (let w = 1, k = 36; ; k += 36) {
            const c = input.charCodeAt(at++), digit = c >= 48 && c < 58 ? c - 22 : c >= 65 && c < 91 ? c - 65 : c >= 97 && c < 123 ? c - 97 : 36;
            if (digit === 36 || at > input.length) throw 0;
            i += digit * w;
            const t = k <= bias ? 1 : k >= bias + 26 ? 26 : k - bias;
            if (digit < t) break;
            w *= 36 - t;
          }
          const length = output.length + 1;
          let delta = old === 0 ? Math.floor((i - old) / 700) : (i - old) >> 1, k = 0;
          for (delta += Math.floor(delta / length); delta > 455; k += 36) delta = Math.floor(delta / 35);
          bias = Math.floor(k + 36 * delta / (delta + 38));
          n += Math.floor(i / length); i %= length;
          output.splice(i++, 0, n);
        }
        return String.fromCodePoint(...output);
      } catch { return label; }
    }).join('.');
  };
  const url = {
    URL, URLSearchParams,
    fileURLToPath(value, options) {
      if (typeof value !== 'string' && !(value instanceof URL)) throw typeError('path', 'of type string or an instance of URL', value);
      const url = typeof value === 'string' ? new URL(value) : value, win = options?.windows ?? windows;
      if (url.protocol === 'app:') { const name = decodeURIComponent(url.pathname); return (!info.isPackaged && call('web.assetPath', name.slice(1))) || path.join(info.appPath, name); }
      if (url.protocol !== 'file:') throw error(TypeError, 'ERR_INVALID_URL_SCHEME', 'The URL must be of scheme file');
      if (/%2f/i.test(url.pathname) || (win && /%5c/i.test(url.pathname))) throw Object.assign(error(TypeError, 'ERR_INVALID_FILE_URL_PATH', `File URL path must not include encoded ${win ? '\\ or /' : '/'} characters`), { input: url });
      if (!win) { if (url.hostname && url.hostname !== 'localhost') throw error(TypeError, 'ERR_INVALID_FILE_URL_HOST', `File URL host must be "localhost" or empty on ${info.platform}`); return decodeURIComponent(url.pathname); }
      const pathname = decodeURIComponent(url.pathname.replaceAll('/', '\\'));
      if (url.hostname) return `\\\\${domain(url.hostname, true)}${pathname}`;
      if (!/^\\[A-Za-z]:/.test(pathname)) throw Object.assign(error(TypeError, 'ERR_INVALID_FILE_URL_PATH', 'File URL path must be absolute'), { input: url });
      return pathname.slice(1);
    },
    pathToFileURL(value, options) {
      if (typeof value !== 'string') throw typeError('path', 'of type string', value);
      const win = options?.windows ?? windows, escape = text => text.replace(/[\x00-\x20"#%<>?[\\\]^`{|}~\x7f]/g, c => '%' + c.charCodeAt(0).toString(16).toUpperCase().padStart(2, '0'));
      if (win && value.startsWith('\\\\?\\')) value = value.startsWith('\\\\?\\UNC\\') ? '\\\\' + value.slice(8) : value.slice(4);
      if (win && value.startsWith('\\\\')) {
        const end = value.indexOf('\\', 2);
        if (end < 3) throw error(TypeError, 'ERR_INVALID_ARG_VALUE', `The argument 'path' ${end < 0 ? 'Missing UNC resource path' : 'Empty UNC servername'}. Received ${inspect(value)}`);
        return new URL(`file://${new URL('file://' + value.slice(2, end)).host}${escape(value.slice(end).replaceAll('\\', '/'))}`);
      }
      let resolved = (win ? win32 : posix).resolve(value);
      if ((value.endsWith('/') || (win && value.endsWith('\\'))) && !resolved.endsWith(win ? '\\' : '/')) resolved += '/';
      return new URL('file://' + escape(win ? '/' + resolved.replaceAll('\\', '/') : resolved));
    },
    format(value, options) {
      if (typeof value === 'string') return value;
      if (value === null || typeof value !== 'object') throw typeError('urlObject', 'one of type object or string', value);
      if (value instanceof URL) {
        if (options !== undefined && (options === null || typeof options !== 'object')) throw typeError('options', 'of type object', options);
        const flag = (name, fallback) => options?.[name] == null ? fallback : !!options[name], url = new URL(value.href);
        if (!flag('auth', true)) { url.username = ''; url.password = ''; }
        if (!flag('fragment', true)) url.hash = '';
        if (!flag('search', true)) url.search = '';
        if (!flag('unicode', false) || !url.hostname) return url.href;
        const start = url.href.indexOf(url.hostname, url.protocol.length);
        return url.href.slice(0, start) + domain(url.hostname, true) + url.href.slice(start + url.hostname.length);
      }
      const auth = value.auth ? encodeURIComponent(value.auth).replace(/%3A/gi, ':') + '@' : '', query = value.query !== null && typeof value.query === 'object' ? querystring.stringify(value.query) : '';
      let protocol = value.protocol || '', pathname = (value.pathname || '').replace(/[#?]/g, c => c === '#' ? '%23' : '%3F'), hash = value.hash || '', search = (value.search || (query && '?' + query) || '').replaceAll('#', '%23'), host = '';
      if (protocol && !protocol.endsWith(':')) protocol += ':';
      if (value.host) host = auth + value.host;
      else if (value.hostname) host = auth + (value.hostname.includes(':') && !/^\[.*\]$/.test(value.hostname) ? `[${value.hostname}]` : value.hostname) + (value.port ? ':' + value.port : '');
      if (value.slashes || /^(?:https?|ftp|gopher|file|wss?):$/.test(protocol)) {
        if (value.slashes || host) { if (pathname && pathname[0] !== '/') pathname = '/' + pathname; host = '//' + host; }
        else if (protocol.startsWith('file')) host = '//';
      }
      return protocol + host + pathname + (search && search[0] !== '?' ? '?' : '') + search + (hash && hash[0] !== '#' ? '#' : '') + hash;
    },
    domainToASCII: value => domain(value, false),
    domainToUnicode: value => domain(value, true),
    urlToHttpOptions(u) {
      if (u === null || (typeof u !== 'object' && typeof u !== 'function')) throw typeError('url', 'of type object', u);
      const { hostname, pathname, search, port, username, password } = u;
      return { __proto__: null, ...u, protocol: u.protocol, hostname: hostname?.[0] === '[' ? hostname.slice(1, -1) : hostname, hash: u.hash, search, pathname, path: `${pathname || ''}${search || ''}`, href: u.href, ...port !== '' ? { port: Number(port) } : {}, ...username || password ? { auth: `${decodeURIComponent(username)}:${decodeURIComponent(password)}` } : {} };
    },
  };

  // A function, as in Node.js, so `StringDecoder.call(object)` makes a decoder of the object.
  const decoding = Symbol('decoder');
  function StringDecoder(encoding) {
    this.encoding = normalize(encoding);
    if (!this.encoding) throw error(TypeError, 'ERR_UNKNOWN_ENCODING', `Unknown encoding: ${encoding}`);
    this[decoding] = { need: 0, have: 0, char: Buffer.alloc(4) };
  }
  Object.defineProperties(StringDecoder.prototype, Object.getOwnPropertyDescriptors({
    get lastChar() { return this[decoding].char; },
    get lastNeed() { return this[decoding].need; },
    get lastTotal() { return this[decoding].have + this[decoding].need; },
    write(data) {
      if (typeof data === 'string') return data;
      if (!ArrayBuffer.isView(data)) throw typeError('buf', 'an instance of Buffer, TypedArray, or DataView', data);
      if (!this?.[decoding]) throw error(TypeError, 'ERR_INVALID_THIS', 'Value of "this" must be of type StringDecoder');
      const state = this[decoding], encoding = this.encoding, char = state.char, n = data.byteLength;
      if (!plain(data)) data = new Uint8Array(data.buffer, data.byteOffset, n);
      if (encoding === 'ascii' || encoding === 'hex' || encoding === 'latin1') return decode(data, encoding);
      let prefix = '', at = 0;
      if (state.need) {
        if (encoding === 'utf8') for (let i = 0; i < n && i < state.need; i++) if ((data[i] & 0xC0) !== 0x80) { state.need = 0; for (let j = 0; j < i; j++) char[state.have + j] = data[j]; state.have += i; at = i; break; }
        const found = Math.min(n - at, state.need);
        for (let j = 0; j < found; j++) char[state.have + j] = data[at + j]; at += found; state.need -= found; state.have += found;
        if (!state.need) { prefix = decode(char, encoding, 0, state.have); state.have = 0; }
      }
      if (at === n) return prefix;
      if (encoding === 'utf8') {
        if (data[n - 1] & 0x80) for (let i = n - 1; ; --i) {
          state.have++;
          if ((data[i] & 0xC0) === 0x80) { if (state.have >= 4 || i === at) { state.have = 0; break; } continue; }
          const need = (data[i] & 0xE0) === 0xC0 ? 2 : (data[i] & 0xF0) === 0xE0 ? 3 : (data[i] & 0xF8) === 0xF0 ? 4 : 0;
          state.need = need && state.have < need ? need - state.have : 0;
          if (!state.need) state.have = 0;
          break;
        }
      } else if (encoding === 'utf16le') { if ((n - at) % 2) state.have = state.need = 1; else if ((data[n - 1] & 0xFC) === 0xD8) state.have = state.need = 2; }
      else if ((state.have = (n - at) % 3)) state.need = 3 - state.have;
      for (let j = 0; j < state.have; j++) char[j] = data[n - state.have + j];
      return prefix + (n - state.have > at ? decode(data, encoding, at, n - state.have) : '');
    },
    text(data, offset) { const state = this[decoding]; state.need = state.have = 0; return this.write(data.subarray(offset)); },
    end(data) {
      const state = this[decoding];
      let text = data === undefined ? '' : this.write(data);
      if (state.have && this.encoding === 'utf16le' && state.have % 2) { state.need--; state.have--; }
      if (state.have) { text += decode(state.char, this.encoding, 0, state.have); state.need = state.have = 0; }
      return text;
    }
  }));
  class AssertionError extends Error {
    constructor({ message, actual, expected, operator } = {}) { super(message ?? `${inspect(actual)} ${operator} ${inspect(expected)}`); Object.assign(this, { name: 'AssertionError', code: 'ERR_ASSERTION', actual, expected, operator, generatedMessage: message === undefined }); }
  }
  const fail = (actual, expected, message, operator, generated, flag = true) => { if (message instanceof Error) throw message; const failure = new AssertionError({ message: message ?? generated, actual, expected, operator }); failure.generatedMessage = message === undefined && flag; throw failure; };
  const differ = (title, actual, expected) => `${title}\n\n${inspect(actual)}\n\nshould ${title.includes('not') ? 'not ' : ''}equal\n\n${inspect(expected)}\n`;
  const matches = (error, expected, message, operator) => {
    if (expected === undefined) return;
    if (typeof expected === 'function') {
      if (expected.prototype !== undefined && error instanceof expected) return;
      if (expected === Error || Error.isPrototypeOf(expected)) fail(error, expected, message, operator, `The error is expected to be an instance of "${expected.name}". Received "${error?.constructor?.name}"`);
      if (expected.call({}, error) !== true) fail(error, expected, message, operator, 'The validation function is expected to return "true". Received false');
      return;
    }
    if (expected instanceof RegExp) { if (!expected.test(String(error))) fail(error, expected, message, operator, `The input did not match the regular expression ${expected}. Input:\n\n${inspect(String(error))}\n`); return; }
    // As in Node.js, an Error compares its name and message too, and each key must be in the error.
    const keys = Object.keys(expected), object = error !== null && (typeof error === 'object' || typeof error === 'function');
    if (expected instanceof Error) keys.push('name', 'message');
    else if (!keys.length) throw Object.assign(new TypeError(`The argument 'error' may not be an empty object. Received ${inspect(expected)}`), { code: 'ERR_INVALID_ARG_VALUE' });
    for (const name of keys) { const want = expected[name], got = error?.[name]; if (want instanceof RegExp && typeof got === 'string' ? !want.test(got) : !object || !(name in error) || !deepEqual(got, want, true)) fail(error, expected, message, operator, differ(`Expected values to be strictly deep-equal (property ${name}):`, got, want)); }
  };
  // As in Node.js, rejects() and doesNotReject() take a promise, or a function that returns one.
  const promised = input => {
    const value = typeof input === 'function' ? input() : input;
    if (value instanceof Promise || (value !== null && typeof value === 'object' && typeof value.then === 'function' && typeof value.catch === 'function')) return value;
    throw typeof input === 'function' ? error(TypeError, 'ERR_INVALID_RETURN_VALUE', `Expected instance of Promise to be returned from the "promiseFn" function but got ${received(value)}.`) : typeError('promiseFn', 'of type function or an instance of Promise', input);
  };
  // As in Node.js, an error that does not match `expected` goes to the caller.
  const unwanted = (error, expected, message, operator, kind) => {
    if (typeof expected === 'string') { message = expected; expected = undefined; }
    if (typeof expected === 'function' && !(expected.prototype !== undefined && error instanceof expected) && (expected === Error || Error.isPrototypeOf(expected) || expected.call({}, error) !== true)) throw error;
    fail(error, expected, `Got unwanted ${kind}${message ? `: ${message}` : '.'}\nActual message: "${error?.message}"`, operator);
  };
  const assert = (value, message) => assert.ok(value, message);
  Object.assign(assert, {
    AssertionError,
    ok(...args) { if (!args[0]) fail(args[0], true, args[1], '==', args.length ? `The expression evaluated to a falsy value:\n\n  assert.ok(${inspect(args[0])})\n` : 'No value argument passed to `assert.ok()`'); },
    fail(message) { fail(undefined, undefined, message, 'fail', 'Failed'); },
    equal(actual, expected, message) { if (!(actual == expected || (actual !== actual && expected !== expected))) fail(actual, expected, message, '==', `${inspect(actual)} == ${inspect(expected)}`); },
    notEqual(actual, expected, message) { if (actual == expected || (actual !== actual && expected !== expected)) fail(actual, expected, message, '!=', `${inspect(actual)} != ${inspect(expected)}`); },
    strictEqual(actual, expected, message) { if (!Object.is(actual, expected)) fail(actual, expected, message, 'strictEqual', `Expected values to be strictly equal:\n\n${inspect(actual)} !== ${inspect(expected)}\n`); },
    notStrictEqual(actual, expected, message) { if (Object.is(actual, expected)) fail(actual, expected, message, 'notStrictEqual', `Expected "actual" to be strictly unequal to: ${inspect(expected)}`); },
    deepEqual(actual, expected, message) { if (!deepEqual(actual, expected, false)) fail(actual, expected, message, 'deepEqual', differ('Expected values to be loosely deep-equal:', actual, expected)); },
    notDeepEqual(actual, expected, message) { if (deepEqual(actual, expected, false)) fail(actual, expected, message, 'notDeepEqual', differ('Expected "actual" not to be loosely deep-equal to:', actual, expected)); },
    deepStrictEqual(actual, expected, message) { if (!deepEqual(actual, expected, true)) fail(actual, expected, message, 'deepStrictEqual', differ('Expected values to be strictly deep-equal:', actual, expected)); },
    notDeepStrictEqual(actual, expected, message) { if (deepEqual(actual, expected, true)) fail(actual, expected, message, 'notDeepStrictEqual', differ('Expected "actual" not to be strictly deep-equal to:', actual, expected)); },
    partialDeepStrictEqual(actual, expected, message) { if (!partialEqual(actual, expected)) fail(actual, expected, message, 'partialDeepStrictEqual', differ('Expected values to be partially and strictly deep-equal:', actual, expected)); },
    match(value, regexp, message) { if (typeof value !== 'string' || !regexp.test(value)) fail(value, regexp, message, 'match', `The input did not match the regular expression ${regexp}. Input:\n\n${inspect(value)}\n`); },
    doesNotMatch(value, regexp, message) { if (typeof value !== 'string' || regexp.test(value)) fail(value, regexp, message, 'doesNotMatch', `The input was expected to not match the regular expression ${regexp}. Input:\n\n${inspect(value)}\n`); },
    throws(fn, expected, message) { if (typeof fn !== 'function') throw typeError('fn', 'of type function', fn); if (typeof expected === 'string') { message = expected; expected = undefined; } try { fn(); } catch (error) { matches(error, expected, message, 'throws'); return; } fail(undefined, expected, message, 'throws', `Missing expected exception${expected?.name ? ` (${expected.name})` : ''}.`, false); },
    async rejects(input, expected, message) { if (typeof expected === 'string') { message = expected; expected = undefined; } const promise = promised(input); try { await promise; } catch (error) { matches(error, expected, message, 'rejects'); return; } fail(undefined, expected, message, 'rejects', `Missing expected rejection${expected?.name ? ` (${expected.name})` : ''}.`, false); },
    doesNotThrow(fn, expected, message) { if (typeof fn !== 'function') throw typeError('fn', 'of type function', fn); try { fn(); } catch (error) { unwanted(error, expected, message, 'doesNotThrow', 'exception'); } },
    async doesNotReject(input, expected, message) { const promise = promised(input); try { await promise; } catch (error) { unwanted(error, expected, message, 'doesNotReject', 'rejection'); } },
    ifError(value) { if (value !== null && value !== undefined) throw value instanceof Error ? value : new AssertionError({ message: `ifError got unwanted exception: ${inspect(value)}`, actual: value, expected: null, operator: 'ifError' }); },
  });
  const strict = (value, message) => assert.ok(value, message);
  Object.assign(strict, assert, { equal: assert.strictEqual, notEqual: assert.notStrictEqual, deepEqual: assert.deepStrictEqual, notDeepEqual: assert.notDeepStrictEqual });
  assert.strict = strict.strict = strict;

  const querystring = {
    escape(value) {
      if (typeof value !== 'string') value = typeof value === 'object' ? String(value) : value + '';
      try { return encodeURIComponent(value); } catch {}
      // As in Node.js, a lone surrogate pairs with the next code unit, and only one at the end throws.
      let out = '';
      for (let i = 0; i < value.length; i++) {
        const c = value.charCodeAt(i);
        if (c < 0xd800 || c >= 0xe000) { out += encodeURIComponent(value[i]); continue; }
        if (++i >= value.length) throw error(URIError, 'ERR_INVALID_URI', 'URI malformed');
        out += encodeURIComponent(String.fromCodePoint(0x10000 + (((c & 0x3ff) << 10) | (value.charCodeAt(i) & 0x3ff))));
      }
      return out;
    },
    unescape: (value, spaces) => { try { return decodeURIComponent(value); } catch { return querystring.unescapeBuffer(value, spaces).toString(); } },
    unescapeBuffer(text, spaces) {
      const out = new Uint8Array(text.length), hex = c => c >= 48 && c <= 57 ? c - 48 : (c | 32) >= 97 && (c | 32) <= 102 ? (c | 32) - 87 : -1;
      let at = 0;
      for (let index = 0; index < text.length; index++) {
        let c = text.charCodeAt(index);
        if (c === 43 && spaces) c = 32;
        else if (c === 37 && index < text.length - 2) { const high = hex(text.charCodeAt(index + 1)), low = hex(text.charCodeAt(index + 2)); if (high >= 0 && low >= 0) { c = high * 16 + low; index += 2; } }
        out[at++] = c;
      }
      return Object.setPrototypeOf(at === out.length ? out : out.slice(0, at), Buffer.prototype);
    },
    stringify(value, separator, equals, options) {
      if (value === null || typeof value !== 'object') return '';
      separator ||= '&'; equals ||= '=';
      const escape = typeof options?.encodeURIComponent === 'function' ? options.encodeURIComponent : querystring.escape;
      const text = item => typeof item === 'string' || typeof item === 'bigint' || typeof item === 'boolean' || (typeof item === 'number' && Number.isFinite(item)) ? escape(String(item)) : '';
      return Object.keys(value).map(name => { const item = value[name], prefix = escape(name) + equals; return Array.isArray(item) ? item.map(entry => prefix + text(entry)).join(separator) : prefix + text(item); }).filter(Boolean).join(separator);
    },
    parse(text, separator, equals, options) {
      const result = { __proto__: null };
      if (typeof text !== 'string' || !text) return result;
      separator = separator ? String(separator) : '&'; equals = equals ? String(equals) : '=';
      const maxKeys = typeof options?.maxKeys === 'number' ? options.maxKeys : 1000, decode = typeof options?.decodeURIComponent === 'function' ? options.decodeURIComponent : querystring.unescape;
      // As in Node.js, the default decoder runs only on text with an escape.
      const unescape = value => { if (decode === defaultUnescape && !/%[\da-f]{2}/i.test(value)) return value; try { return decode(value); } catch { return querystring.unescape(value, true); } };
      let parts = text.split(separator);
      if (maxKeys > 0) parts = parts.slice(0, maxKeys);
      for (const part of parts) {
        if (!part) continue;
        const index = part.indexOf(equals), name = unescape((index >= 0 ? part.slice(0, index) : part).replace(/\+/g, ' ')), value = index >= 0 ? unescape(part.slice(index + equals.length).replace(/\+/g, ' ')) : '';
        if (!(name in result)) result[name] = value; else if (Array.isArray(result[name])) result[name].push(value); else result[name] = [result[name], value];
      }
      return result;
    },
  };
  const defaultUnescape = querystring.unescape;
  querystring.decode = querystring.parse; querystring.encode = querystring.stringify;

  let dnsMade;
  const dnsModule = () => dnsMade ??= (() => {
    let resultOrder = 'verbatim';
    const family = value => ({ IPv4: 4, IPv6: 6 })[value] ?? Number(value ?? 0);
    const resolve = async (hostname, o) => {
      let list;
      try { list = await asyncCall('lookup', String(hostname), family(o.family)); } catch (error) { throw Object.assign(error, { message: `getaddrinfo ENOTFOUND ${hostname}`, code: 'ENOTFOUND', errno: undefined, syscall: 'getaddrinfo', hostname }); }
      const order = o.order ?? (o.verbatim === false ? 'ipv4first' : resultOrder);
      return order === 'verbatim' ? list : list.sort((a, b) => order === 'ipv4first' ? a.family - b.family : b.family - a.family);
    };
    const rrtypes = { A: 1, AAAA: 28, ANY: 255, CAA: 257, CNAME: 5, MX: 15, NAPTR: 35, NS: 2, PTR: 12, SOA: 6, SRV: 33, TLSA: 52, TXT: 16 };
    const fields = { A: ['address', 'ttl'], AAAA: ['address', 'ttl'], CNAME: ['value'], NS: ['value'], PTR: ['value'], MX: ['exchange', 'priority'], TXT: ['entries'], SRV: ['name', 'port', 'priority', 'weight'], SOA: ['nsname', 'hostmaster', 'serial', 'refresh', 'retry', 'expire', 'minttl'], NAPTR: ['flags', 'service', 'regexp', 'replacement', 'order', 'preference'], TLSA: ['certUsage', 'selector', 'match', 'data'] };
    const shape = (type, records, o) => {
      const list = records.map(([kind, ...values]) => {
        const record = kind === 'CAA' ? { critical: values[0], [values[1]]: values[2] } : Object.fromEntries(fields[kind].map((key, i) => [key, values[i]]));
        if (kind === 'TLSA') record.data = record.data.buffer.slice(record.data.byteOffset, record.data.byteOffset + record.data.byteLength);
        return type === 'ANY' ? Object.assign(record, { type: kind }) : record;
      });
      if (type === 'A' || type === 'AAAA') return o?.ttl ? list : list.map(record => record.address);
      if (type === 'CNAME' || type === 'NS' || type === 'PTR' || type === 'TXT') return list.map(record => record.value ?? record.entries);
      return type === 'SOA' ? list[0] : list;
    };
    const systemServers = () => { try { return [...files.readFileSync('/etc/resolv.conf', 'utf8').matchAll(/^\s*nameserver\s+([^\s%]+)/gm)].map(match => match[1]); } catch { return []; } };
    const PromiseResolver = class Resolver {
      #servers = null; #seconds; #tries; #generation = 0;
      constructor(o = {}) { this.#seconds = o.timeout > 0 ? Math.ceil(o.timeout / 1000) : null; this.#tries = o.tries ?? null; }
      getServers() { return this.#servers ? [...this.#servers] : systemServers(); }
      setServers(list) {
        if (!Array.isArray(list)) throw typeError('servers', 'an instance of Array', list);
        this.#servers = list.map(server => {
          const text = String(server), [, ip, port] = /^\[(.+)\](?::(\d+))?$/.exec(text) ?? /^([^:]+)(?::(\d+))?$/.exec(text) ?? [, text], kind = call('web.tcp.ip', ip);
          if (!kind) throw error(TypeError, 'ERR_INVALID_IP_ADDRESS', `Invalid IP address: ${text}`);
          if (kind === 6) throw error(Error, 'ERR_FEATURE_UNAVAILABLE_ON_PLATFORM', 'IPv6 DNS servers are not supported');
          return port && port !== '53' ? `${ip}:${port}` : ip;
        });
      }
      cancel() { this.#generation++; }
      #query(hostname, type, reverse) {
        if (typeof hostname !== 'string') throw typeError(reverse ? 'ip' : 'name', 'of type string', hostname);
        const syscall = reverse ? 'getHostByAddr' : 'query' + type[0] + type.slice(1).toLowerCase(), generation = this.#generation;
        const fail = code => Object.assign(new Error(`${syscall} ${code} ${hostname}`), { errno: undefined, code, syscall, hostname });
        return asyncCall('resolve', hostname, rrtypes[type], this.#servers?.map(server => server.includes(':') ? server : server + ':53') ?? null, this.#seconds, this.#tries, !!reverse)
          .then(list => { if (generation !== this.#generation) throw fail('ECANCELLED'); return list; }, failure => { throw fail(generation !== this.#generation ? 'ECANCELLED' : /^E[A-Z]+$/.test(failure.message) ? failure.message : 'EBADRESP'); });
      }
      resolve(hostname, rrtype = 'A') { if (!Object.hasOwn(rrtypes, rrtype)) throw error(TypeError, 'ERR_INVALID_ARG_VALUE', `The argument 'rrtype' is invalid. Received '${rrtype}'`); return this.#query(hostname, rrtype).then(list => shape(rrtype, list)); }
      async reverse(ip) { return shape('PTR', await this.#query(ip, 'PTR', true)); }
      static { for (const type of Object.keys(rrtypes)) this.prototype['resolve' + (type === 'A' ? '4' : type === 'AAAA' ? '6' : type[0] + type.slice(1).toLowerCase())] = async function(hostname, o) { return shape(type, await this.#query(hostname, type), o); }; }
    };
    class Resolver extends PromiseResolver {}
    const methods = ['resolve', 'reverse', ...Object.keys(rrtypes).map(type => 'resolve' + (type === 'A' ? '4' : type === 'AAAA' ? '6' : type[0] + type.slice(1).toLowerCase()))];
    for (const method of methods) Resolver.prototype[method] = function(...args) { const callback = args.pop(); if (typeof callback !== 'function') throw typeError('callback', 'of type function', callback); PromiseResolver.prototype[method].apply(this, args).then(value => process.nextTick(callback, null, value), error => process.nextTick(callback, error)); };
    const lookupService = (address, port) => {
      if (!call('web.tcp.ip', String(address))) throw error(TypeError, 'ERR_INVALID_ARG_VALUE', `The argument 'address' is invalid. Received '${address}'`);
      if (!Number.isInteger(port) || port < 0 || port > 65535) throw error(RangeError, 'ERR_SOCKET_BAD_PORT', `Port should be >= 0 and < 65536. Received ${received(port)}.`);
      return asyncCall('lookupService', address, port).then(([hostname, service]) => ({ hostname, service }), () => { throw Object.assign(new Error(`getnameinfo ENOTFOUND ${address}`), { code: 'ENOTFOUND', syscall: 'getnameinfo' }); });
    };
    const resolver = new Resolver(), order = {
      getDefaultResultOrder: () => resultOrder,
      setDefaultResultOrder(value) { if (!['ipv4first', 'ipv6first', 'verbatim'].includes(value)) throw error(TypeError, 'ERR_INVALID_ARG_VALUE', `The argument 'order' must be one of: 'verbatim', 'ipv4first', 'ipv6first'. Received '${value}'`); resultOrder = value; },
      getServers: () => resolver.getServers(), setServers: list => resolver.setServers(list),
      ...Object.fromEntries('NODATA FORMERR SERVFAIL NOTFOUND NOTIMP REFUSED BADQUERY BADNAME BADFAMILY BADRESP CONNREFUSED TIMEOUT EOF FILE NOMEM DESTRUCTION BADSTR BADFLAGS NONAME BADHINTS NOTINITIALIZED LOADIPHLPAPI ADDRGETNETWORKPARAMS CANCELLED'.split(' ').map(code => [code, 'E' + code])),
    };
    const dns = {
      ...order, Resolver, ADDRCONFIG: 1024, V4MAPPED: 2048, ALL: 256,
      ...Object.fromEntries(methods.map(method => [method, Resolver.prototype[method].bind(resolver)])),
      lookupService(address, port, callback) { lookupService(address, port).then(result => process.nextTick(callback, null, result.hostname, result.service), error => process.nextTick(callback, error)); },
      lookup(hostname, o, callback) { if (typeof o === 'function') { callback = o; o = {}; } o = typeof o === 'object' && o !== null ? o : { family: o }; resolve(hostname, o).then(list => o.all ? process.nextTick(callback, null, list) : process.nextTick(callback, null, list[0].address, list[0].family), error => process.nextTick(callback, error)); },
      promises: { ...order, Resolver: PromiseResolver, ...Object.fromEntries(methods.map(method => [method, PromiseResolver.prototype[method].bind(resolver)])), lookupService, lookup: async (hostname, o = {}) => { o = typeof o === 'object' && o !== null ? o : { family: o }; const list = await resolve(hostname, o); return o.all ? list : list[0]; } },
    };
    dns.lookup[promisify.custom] = dns.promises.lookup; dns.lookupService[promisify.custom] = lookupService;
    return dns;
  })();

  const colorDepth = (env = globalThis.process.env) => {
    if (env.FORCE_COLOR !== undefined) return ['', '1', 'true'].includes(env.FORCE_COLOR) ? 4 : env.FORCE_COLOR === '2' ? 8 : env.FORCE_COLOR === '3' ? 24 : 1;
    if (env.NODE_DISABLE_COLORS !== undefined || env.NO_COLOR !== undefined || env.TERM === 'dumb') return 1;
    if (windows || env.TMUX) return 24;
    if (env.CI) return ['APPVEYOR', 'BUILDKITE', 'CIRCLECI', 'DRONE', 'GITHUB_ACTIONS', 'GITLAB_CI', 'TRAVIS'].some(name => name in env) || env.CI_NAME === 'codeship' ? 8 : 1;
    if (env.TERM_PROGRAM === 'iTerm.app') return !env.TERM_PROGRAM_VERSION || /^[0-2]\./.test(env.TERM_PROGRAM_VERSION) ? 8 : 24;
    if (env.TERM_PROGRAM === 'HyperTerm' || env.TERM_PROGRAM === 'MacTerm') return 24;
    if (env.TERM_PROGRAM === 'Apple_Terminal') return 8;
    if (env.COLORTERM === 'truecolor' || env.COLORTERM === '24bit' || /truecolor|^(?:mosh|rxvt-unicode-24bit|terminator|xterm-kitty)$/i.test(env.TERM)) return 24;
    if (/^xterm-256/.test(env.TERM)) return 8;
    return env.COLORTERM || /ansi|color|linux|direct|^con\d*x\d|^rxvt|^screen|^xterm|^vt[12][02]0|^(?:eterm|cons25|console|cygwin|dtterm|gnome|hurd|jfbterm|konsole|kterm|mlterm|putty|st)$/i.test(env.TERM ?? '') ? 4 : 1;
  };
  let ttyStreams, ttyModules;
  const ttyStream = name => (ttyStreams ??= (() => {
    const { Socket, stdin } = ttyModules(), unsupported = message => error(Error, 'ERR_TTY_INIT_FAILED', `TTY initialization failed: ${message}`);
    const check = (fd, ok) => { if (!ok || !tty.isatty(fd)) throw unsupported('uv_tty_init returned EINVAL (invalid argument)'); };
    const callable = Class => new Proxy(Class, { apply: (target, _, args) => new target(...args) });
    // As in Node.js, they are sockets without an address. Only descriptor 0 reads, and only 1 and 2 write.
    class ReadStream extends Socket {
      constructor(fd, options) {
        check(fd, fd === 0);
        super({ readableHighWaterMark: 0, ...options });
        Object.assign(this, { isRaw: false, isTTY: true });
        stdin(this);
      }
      get pending() { return false; }
      setRawMode(flag) { flag = !!flag; sync('tty.raw', flag); this.isRaw = flag; return this; }
    }
    class WriteStream extends Socket {
      constructor(fd) {
        check(fd, fd === 1 || fd === 2);
        super({ readableHighWaterMark: 0 });
        Object.assign(this, { fd, _type: 'tty' });
        this._read = () => {};
        this._write = (data, _encoding, done) => { call('process.write', fd, data); done(); };
        resizable(this);
      }
      get pending() { return false; }
    }
    Object.assign(WriteStream.prototype, {
      isTTY: true,
      getColorDepth: colorDepth,
      hasColors(count, env) { if (env === undefined && (count === undefined || (typeof count === 'object' && count !== null))) { env = count; count = 16; } else integer(count, 'count', 2); return count <= 2 ** colorDepth(env); },
      getWindowSize() { return sync('tty.size', this.fd) ?? [80, 24]; },
      clearLine(direction, callback) { return this.write(codes.clearLine(direction), callback); },
      clearScreenDown(callback) { return this.write('\x1b[0J', callback); },
      cursorTo(x, y, callback) { if (typeof y === 'function') { callback = y; y = undefined; } return this.write(codes.cursorTo(x, y), callback); },
      moveCursor(dx, dy, callback) { return this.write(codes.moveCursor(dx, dy), callback); },
    });
    for (const [index, name] of ['columns', 'rows'].entries()) Object.defineProperty(WriteStream.prototype, name, { configurable: true, enumerable: true, get() { return this.getWindowSize()[index]; } });
    return { ReadStream: callable(ReadStream), WriteStream: callable(WriteStream) };
  })())[name];
  const codes = {
    clearLine: direction => direction < 0 ? '\x1b[1K' : direction > 0 ? '\x1b[0K' : '\x1b[2K',
    cursorTo: (x, y) => typeof y === 'number' ? `\x1b[${y + 1};${x + 1}H` : `\x1b[${x + 1}G`,
    moveCursor: (dx, dy) => (dx < 0 ? `\x1b[${-dx}D` : dx > 0 ? `\x1b[${dx}C` : '') + (dy < 0 ? `\x1b[${-dy}A` : dy > 0 ? `\x1b[${dy}B` : ''),
  };
  const tty = { isatty: fd => Number.isInteger(fd) && sync('isatty', fd), get ReadStream() { return ttyStream('ReadStream'); }, get WriteStream() { return ttyStream('WriteStream'); } };
  const resizing = new Set(), resizable = stream => stream.on('newListener', name => { if (name !== 'resize' || resizing.has(stream)) return; if (!resizing.size) { sync('signal.watch', 'SIGWINCH', true); signaled = true; } resizing.add(stream); });
  // The signals with a listener on `process` go to the listeners, and the others keep their default action.
  let signaled = false, signalTarget = null;
  const signals = process => { signalTarget = process.on('newListener', name => { if (Object.hasOwn(constants.signals, name) && !process.listenerCount(name)) { sync('signal.watch', name, true); signaled = true; } }).on('removeListener', name => { if (Object.hasOwn(constants.signals, name) && name !== 'SIGWINCH' && !process.listenerCount(name)) sync('signal.watch', name, false); }); };
  // bootstrap.js gives the `net.Socket` class and the reader of stdin.
  const terminal = modules => { ttyModules = modules; };
  return { Buffer, buffer, fs: files, Glob, path, os, util, url, string_decoder: { StringDecoder }, assert, querystring, get dns() { return dnsModule(); }, tty, details, sync, asyncCall, bytes, codes, poll, terminal, signals, typeError, rangeError };
};
