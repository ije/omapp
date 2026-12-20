'use strict';
// IndexedDB over the SQLite file of the app (src/web/storage/indexeddb.rs). Rust schedules the transactions of all contexts
// that share the file, and sends the open, upgrade, versionchange and start events of this context.
globalThis.__omappIndexedDB = (call, task, eventState, parents) => {
  const internal = globalThis.__omappInternal, codec = globalThis.__omappStorageClone, settle = internal.__omappSettle;
  const stringify = JSON.stringify.bind(JSON), parse = JSON.parse.bind(JSON);
  const fail = (name, message = name) => new DOMException(message, name);
  const failure = message => fail(/^(\w+Error): /.exec(message)?.[1] ?? 'UnknownError', message.replace(/^\w+Error: /, ''));
  const native = (op, ...args) => {
    try { return call('web.indexeddb.' + op, ...args); }
    catch (error) { throw failure(error.message); }
  };
  const token = Symbol('IndexedDB');
  const illegal = value => { if (value !== token) throw new TypeError('Illegal constructor'); };
  const need = (args, count) => { if (args.length < count) throw new TypeError(`${count} argument${count > 1 ? 's are' : ' is'} required`); };

  // Keys in a byte form that sorts as the standard orders keys: numbers, dates, strings, binary, arrays. A string
  // or binary key is a list of units ended by 0, so no key is the start of another key.
  let out = new Uint8Array(1024), size = 0;
  const f64 = new Float64Array(1), f64b = new Uint8Array(f64.buffer);
  const BOTTOM = new Uint8Array(0), TOP = new Uint8Array([0xff]);
  const room = count => { if (size + count > out.length) { const next = new Uint8Array(Math.max(out.length * 2, size + count)); next.set(out.subarray(0, size)); out = next; } };
  const unit = code => {
    if (code < 0x7f) out[size++] = code + 1;
    else if (code < 0x407f) { code += 0x8000 - 0x7f; out[size++] = code >> 8; out[size++] = code & 255; }
    else { code = code << 6 | 0xc00000; out[size++] = code >> 16 & 255; out[size++] = code >> 8 & 255; out[size++] = code & 255; }
  };
  const invalid = () => { throw fail('DataError', 'The value is not a valid key'); };
  const number = (tag, value) => {
    room(9); out[size++] = tag; f64[0] = value + 0;
    const negative = f64b[7] & 0x80;
    for (let i = 7; i >= 0; i--) out[size++] = negative ? ~f64b[i] & 255 : i === 7 ? f64b[i] ^ 0x80 : f64b[i];
  };
  const write = (key, seen) => {
    if (typeof key === 'number') { if (key !== key) invalid(); number(0x10, key); }
    else if (typeof key === 'string') { room(key.length * 3 + 2); out[size++] = 0x30; for (let i = 0; i < key.length; i++) unit(key.charCodeAt(i)); out[size++] = 0; }
    else if (key instanceof Date) { const time = key.getTime(); if (time !== time) invalid(); number(0x20, time); }
    else if (key instanceof ArrayBuffer || ArrayBuffer.isView(key)) {
      if ((key.buffer ?? key).detached) invalid();
      const bytes = key instanceof ArrayBuffer ? new Uint8Array(key) : new Uint8Array(key.buffer, key.byteOffset, key.byteLength);
      room(bytes.length * 2 + 2); out[size++] = 0x40; for (let i = 0; i < bytes.length; i++) unit(bytes[i]); out[size++] = 0;
    } else if (Array.isArray(key)) {
      if ((seen ??= new Set()).has(key)) invalid();
      seen.add(key); room(1); out[size++] = 0x50;
      for (let i = 0, length = key.length; i < length; i++) { if (!Object.hasOwn(key, i)) invalid(); write(key[i], seen); }
      room(1); out[size++] = 0;
    } else invalid();
  };
  const encodeKey = key => { size = 0; write(key, null); return out.slice(0, size); };
  // Undefined for a value that is not a valid key.
  const tryKey = key => { try { return encodeKey(key); } catch (error) { if (error?.name === 'DataError') return undefined; throw error; } };
  let at = 0;
  const read = bytes => {
    const tag = bytes[at++];
    if (tag === 0x10 || tag === 0x20) {
      const positive = bytes[at] & 0x80;
      for (let i = 7; i >= 0; i--) { const byte = bytes[at++]; f64b[i] = positive ? i === 7 ? byte ^ 0x80 : byte : ~byte & 255; }
      return tag === 0x10 ? f64[0] : new Date(f64[0]);
    }
    // `Array.from` defines the items, so setters on `Array.prototype` or `Object.prototype` don't run.
    if (tag === 0x50) { const list = Array.from(items(bytes)); at++; return list; }
    const units = [];
    for (let byte = bytes[at++]; byte !== 0; byte = bytes[at++]) units.push(byte < 0x80 ? byte - 1 : byte < 0xc0 ? (byte << 8 | bytes[at++]) - 0x8000 + 0x7f : (byte << 16 | bytes[at++] << 8 | bytes[at++]) >> 6 & 0xffff);
    if (tag === 0x40) return new Uint8Array(units).buffer;
    let text = '';
    for (let i = 0; i < units.length; i += 8192) text += String.fromCharCode.apply(null, units.slice(i, i + 8192));
    return text;
  };
  function* items(bytes) { while (bytes[at] !== 0) yield read(bytes); }
  const decodeKey = (bytes, from = 0) => { at = from; return read(bytes); };
  const compare = (a, b) => {
    for (let i = 0, length = Math.min(a.length, b.length); i < length; i++) if (a[i] !== b[i]) return a[i] < b[i] ? -1 : 1;
    return a.length === b.length ? 0 : a.length < b.length ? -1 : 1;
  };
  // The smallest byte string above a key, as no key is the start of another.
  const after = bytes => { const next = new Uint8Array(bytes.length + 1); next.set(bytes); return next; };

  const ranges = new WeakMap();
  const range = (lower, upper, lowerOpen, upperOpen) => {
    const value = Object.create(IDBKeyRange.prototype);
    ranges.set(value, { lower, upper, lowerOpen, upperOpen, lowerValue: lower && decodeKey(lower), upperValue: upper && decodeKey(upper) });
    return value;
  };
  class IDBKeyRange {
    constructor() { throw new TypeError('Illegal constructor'); }
    get lower() { return ranges.get(this).lowerValue ?? undefined; }
    get upper() { return ranges.get(this).upperValue ?? undefined; }
    get lowerOpen() { return ranges.get(this).lowerOpen; }
    get upperOpen() { return ranges.get(this).upperOpen; }
    includes(key) {
      need(arguments, 1);
      const own = ranges.get(this), bytes = encodeKey(key);
      if (own.lower) { const order = compare(bytes, own.lower); if (order < 0 || order === 0 && own.lowerOpen) return false; }
      if (own.upper) { const order = compare(bytes, own.upper); if (order > 0 || order === 0 && own.upperOpen) return false; }
      return true;
    }
    static only(value) { need(arguments, 1); const bytes = encodeKey(value); return range(bytes, bytes, false, false); }
    static lowerBound(lower, open = false) { need(arguments, 1); return range(encodeKey(lower), null, !!open, true); }
    static upperBound(upper, open = false) { need(arguments, 1); return range(null, encodeKey(upper), true, !!open); }
    static bound(lower, upper, lowerOpen = false, upperOpen = false) {
      need(arguments, 2);
      const low = encodeKey(lower), high = encodeKey(upper), order = compare(low, high);
      if (order > 0 || order === 0 && (lowerOpen || upperOpen)) throw fail('DataError', 'The lower key is greater than the upper key');
      return range(low, high, !!lowerOpen, !!upperOpen);
    }
  }
  // The half-open byte range [lower, upper) of a query. `required` rejects an empty query.
  const bounds = (query, required) => {
    if (query === undefined || query === null) { if (required) throw fail('DataError', 'No key or key range was given'); return [BOTTOM, TOP]; }
    const own = ranges.get(query);
    if (!own) { const bytes = encodeKey(query); return [bytes, after(bytes)]; }
    return [own.lower ? own.lowerOpen ? after(own.lower) : own.lower : BOTTOM, own.upper ? own.upperOpen ? own.upper : after(own.upper) : TOP];
  };

  // Key paths. A compiled path is null, a list of names, or a list of such lists for an array path.
  const identifier = /^[\p{ID_Start}$_][\p{ID_Continue}$‌‍]*$/u;
  const validPath = path => path === '' || path.split('.').every(name => identifier.test(name));
  const keyPathOf = value => {
    if (value === undefined || value === null) return null;
    if (Array.isArray(value)) { const list = Array.from(value, String); if (!list.length || !list.every(validPath)) throw fail('SyntaxError', 'The key path is not valid'); return list; }
    value = String(value);
    if (!validPath(value)) throw fail('SyntaxError', 'The key path is not valid');
    return value;
  };
  const compile = path => path === null ? null : Array.isArray(path) ? path.map(compile) : path === '' ? [] : path.split('.');
  const evaluate = (value, path) => {
    if (Array.isArray(path[0])) {
      const list = [];
      for (const part of path) { const item = evaluate(value, part); if (item === undefined) return undefined; list.push(item); }
      return list;
    }
    for (let i = 0; i < path.length; i++) {
      const name = path[i];
      if (name === 'length' && (typeof value === 'string' || Array.isArray(value))) value = value.length;
      else if (value instanceof Blob && (name === 'size' || name === 'type')) value = value[name];
      else if (globalThis.File && value instanceof File && (name === 'name' || name === 'lastModified')) value = value[name];
      else if (value === null || typeof value !== 'object' || !Object.hasOwn(value, name)) return undefined;
      else if ((value = value[name]) === undefined) return undefined;
    }
    return value;
  };
  const injectable = (value, path) => {
    for (let i = 0; i < path.length - 1; i++) {
      if (value === null || typeof value !== 'object') return false;
      if (!Object.hasOwn(value, path[i])) return true;
      value = value[path[i]];
    }
    return value !== null && typeof value === 'object';
  };
  const define = (object, name, value) => { Object.defineProperty(object, name, { value, writable: true, enumerable: true, configurable: true }); return value; };
  const inject = (value, path, key) => {
    for (let i = 0; i < path.length - 1; i++) value = Object.hasOwn(value, path[i]) ? value[path[i]] : define(value, path[i], {});
    define(value, path[path.length - 1], key);
  };
  // The bytes of a clone: each buffer with its 32-bit length.
  const join = buffers => {
    let total = 0;
    for (const buffer of buffers) { if (!(buffer instanceof ArrayBuffer)) throw fail('DataCloneError', 'This value cannot be stored'); total += 4 + buffer.byteLength; }
    const bytes = new Uint8Array(total), view = new DataView(bytes.buffer);
    for (let i = 0, offset = 0; i < buffers.length; offset += 4 + buffers[i++].byteLength) { view.setUint32(offset, buffers[i].byteLength, true); bytes.set(new Uint8Array(buffers[i]), offset + 4); }
    return bytes;
  };

  const lists = new WeakMap();
  class DOMStringList {
    constructor() { throw new TypeError('Illegal constructor'); }
    get length() { return lists.get(this).length; }
    item(index) { return lists.get(this)[index >>> 0] ?? null; }
    contains(value) { return lists.get(this).includes(String(value)); }
    [Symbol.iterator]() { return lists.get(this).values(); }
  }
  const stringList = names => {
    const list = Object.create(DOMStringList.prototype), items = [...names].sort();
    lists.set(list, items);
    for (let i = 0; i < items.length; i++) Object.defineProperty(list, i, { value: items[i], enumerable: true });
    return list;
  };

  class IDBVersionChangeEvent extends Event {
    #oldVersion; #newVersion;
    constructor(type, init) { super(type, init); init ??= {}; this.#oldVersion = Number(init.oldVersion ?? 0); this.#newVersion = init.newVersion == null ? null : Number(init.newVersion); }
    get oldVersion() { return this.#oldVersion; }
    get newVersion() { return this.#newVersion; }
  }
  // Dispatches with the transaction active. As in a browser, the microtasks run after each listener, and then the
  // transactions that the listener made become inactive. True when a listener threw and the transaction is still
  // active after the dispatch, so not after `commit()`.
  const fire = (target, event, transaction) => {
    if (transaction?._state === 'inactive') transaction._state = 'active';
    eventState(event).checkpoint = checkpoint;
    target.dispatchEvent(event);
    settle();
    if (transaction?._state !== 'active') return false;
    transaction._state = 'inactive';
    return eventState(event).threw;
  };
  const fireError = (request, error, transaction) => {
    request._fail(error);
    const event = new Event('error', { bubbles: true, cancelable: true }), threw = fire(request, event, transaction);
    if (transaction && transaction._state !== 'finished' && (threw || !event.defaultPrevented)) transaction._abort(threw ? fail('AbortError') : error);
  };

  class IDBRequest extends EventTarget {
    #result; #error = null; #state = 'pending';
    constructor(key, source, transaction) { illegal(key); super(); this._source = source; this._transaction = transaction; if (transaction) parents.set(this, transaction); }
    get result() { if (this.#state === 'pending') throw fail('InvalidStateError', 'The request has not finished'); return this.#result; }
    get error() { if (this.#state === 'pending') throw fail('InvalidStateError', 'The request has not finished'); return this.#error; }
    get source() { return this._source; }
    get transaction() { return this._transaction; }
    get readyState() { return this.#state; }
    _done(result) { this.#state = 'done'; this.#result = result; this.#error = null; }
    _fail(error) { this.#state = 'done'; this.#result = undefined; this.#error = error; }
    _pending() { this.#state = 'pending'; }
  }
  class IDBOpenDBRequest extends IDBRequest {}

  // Transactions made in the current task. They become inactive after its microtasks.
  const fresh = [];
  const deactivate = () => { for (const transaction of fresh.splice(0)) { if (transaction._state === 'active') transaction._state = 'inactive'; transaction._next(); } };
  const checkpoint = () => { settle(); if (fresh.length) deactivate(); };
  // `commits` holds what runs when the commit of a transaction ends on its thread.
  const transactions = new Map(), connections = new Map(), requests = new Map(), commits = new Map();
  class IDBTransaction extends EventTarget {
    constructor(key, db, names, mode, durability, id) {
      illegal(key); super();
      Object.assign(this, { _db: db, _names: names, _mode: mode, _durability: durability, _id: id, _error: null, _state: 'active', _started: false, _busy: false, _requests: [], _handles: new Map(), _wrote: 0, _list: null });
      parents.set(this, db); db._transactions.add(this); transactions.set(id, this);
    }
    get db() { return this._db; }
    get mode() { return this._mode; }
    get durability() { return this._durability; }
    get error() { return this._error; }
    get objectStoreNames() { return this._mode === 'versionchange' ? this._db.objectStoreNames : this._list ??= stringList(this._names); }
    objectStore(name) {
      if (this._state === 'finished' || this._state === 'flushing') throw fail('InvalidStateError', 'The transaction has finished');
      name = String(name);
      const info = (this._mode === 'versionchange' || this._names.includes(name)) && this._db._schema.get(name);
      if (!info) throw fail('NotFoundError', `No object store named ${name} is in the scope of the transaction`);
      let handle = this._handles.get(info);
      if (!handle) this._handles.set(info, handle = new IDBObjectStore(token, this, info));
      return handle;
    }
    abort() {
      if (this._state === 'committing' || this._state === 'flushing' || this._state === 'finished') throw fail('InvalidStateError', 'The transaction has finished');
      this._abort(null);
    }
    commit() {
      if (this._state !== 'active') throw fail('InvalidStateError', 'The transaction is not active');
      // The commit waits for the current dispatch, so `complete` comes after the events of the requests.
      this._state = 'committing'; task(() => this._next());
    }
    _request(source, op, request = new IDBRequest(token, source, this)) { this._requests.push([request, op]); this._next(); return request; }
    _start() { this._started = true; this._next(); }
    _next() {
      if (this._state === 'finished' || this._state === 'flushing' || !this._started || this._busy) return;
      if (this._requests.length) { this._busy = true; task(() => this._run()); }
      else if (this._state === 'inactive' || this._state === 'committing') this._commit();
    }
    // Runs requests for up to 4 ms, each with its event, and then yields to other tasks.
    _run() {
      this._busy = false;
      const start = performance.now();
      while (this._requests.length && this._state !== 'finished') {
        const [request, op] = this._requests.shift();
        let result, error;
        try { result = op(); } catch (caught) { error = caught instanceof DOMException ? caught : fail('UnknownError', String(caught?.message ?? caught)); }
        // Another process writes the file, so the request runs again a bit later.
        if (error?.name === 'BusyError') { this._requests.unshift([request, op]); this._busy = true; setTimeout(() => this._run(), 10); return; }
        if (!request) { if (error) this._abort(error); }
        else if (error) fireError(request, error, this);
        else { request._done(result); if (fire(request, new Event('success'), this)) this._abort(fail('AbortError')); }
        if (performance.now() - start > 4) break;
      }
      this._next();
    }
    // A write commit ends on another thread: the transaction is `flushing` until its `committed` event.
    _commit() {
      this._state = 'flushing';
      let done;
      try { done = native('commit', this._id); } catch (error) { this._abort(error); return; }
      if (done) this._complete();
      else commits.set(this._id, error => error ? this._abort(error) : this._complete());
    }
    _complete() {
      this._state = 'finished';
      transactions.delete(this._id); this._db._transactions.delete(this);
      const db = this._db, upgrade = this._mode === 'versionchange';
      if (upgrade) db._upgrade = null;
      fire(this, new Event('complete'), null);
      if (!upgrade) return;
      const request = db._request;
      db._request = null; request._transaction = null;
      if (db._closePending) fireError(request, fail('AbortError', 'The connection was closed during the upgrade'), null);
      else { request._done(db); fire(request, new Event('success'), null); }
    }
    _abort(error) {
      if (this._state === 'finished') return;
      try { native('abort', this._id); } catch {}
      this._state = 'finished'; this._error = error;
      transactions.delete(this._id);
      const db = this._db, upgrade = this._mode === 'versionchange';
      if (upgrade) {
        db._schema = new Map();
        for (const [info, name, indexes, names] of this._backup) {
          Object.assign(info, { name, indexes, deleted: false });
          for (const [index, indexName] of names) Object.assign(index, { name: indexName, deleted: false });
          db._schema.set(name, info);
        }
        for (const item of this._created) if (!this._backup.some(entry => entry[0] === item)) {
          item.deleted = true;
          if (item.indexes) { for (const index of item.indexes.values()) index.deleted = true; item.indexes = new Map(); }
        }
        db._version = this._oldVersion;
      }
      const pending = this._requests.splice(0);
      task(() => {
        if (upgrade) db._upgrade = null;
        for (const [request] of pending) if (request) { request._fail(fail('AbortError', 'The transaction was aborted')); fire(request, new Event('error', { bubbles: true, cancelable: true }), null); }
        fire(this, new Event('abort', { bubbles: true }), null);
        db._transactions.delete(this);
        if (!upgrade) return;
        const request = db._request;
        db._request = null; db.close(); request._transaction = null;
        fireError(request, fail('AbortError', 'The upgrade transaction was aborted'), null);
      });
    }
  }

  // Reads rows of a scan. Each row has its key bytes, the primary key bytes of an index row, and the value.
  const rows = (result, index, values) => {
    const [texts, pack] = result, list = [];
    if (!pack) return list;
    let offset = 0;
    const item = () => {
      const length = (pack[offset] | pack[offset + 1] << 8 | pack[offset + 2] << 16 | pack[offset + 3] << 24) >>> 0;
      offset += 4;
      if (length === 0xffffffff) return null;
      const bytes = pack.subarray(offset, offset + length);
      offset += length;
      return bytes;
    };
    while (offset < pack.length) {
      const key = item(), primary = index ? item() : key;
      list.push({ key, primary, text: values ? texts[list.length] : undefined, bytes: values ? item() : null });
    }
    return list;
  };
  const value = row => codec.decode(row.text, () => {
    const buffers = [], bytes = row.bytes;
    for (let offset = 0; offset < bytes.length;) {
      const length = (bytes[offset] | bytes[offset + 1] << 8 | bytes[offset + 2] << 16 | bytes[offset + 3] << 24) >>> 0;
      buffers.push(bytes.slice(offset + 4, offset + 4 + length)); offset += 4 + length;
    }
    return buffers;
  });
  const directions = ['next', 'nextunique', 'prev', 'prevunique'];
  const direction = value => { const code = directions.indexOf(String(value)); if (code < 0) throw new TypeError(`'${value}' is not a valid cursor direction`); return code; };
  const scan = (source, lower, upper, code, limit, offset, what) => native('scan', source._tx._id, source._index ? 1 : 0, source._target.id, lower, BOTTOM, upper, BOTTOM, code, limit, offset, what);
  const limit = count => {
    if (count === undefined) return 0;
    count = Number(count);
    if (!Number.isFinite(count) || count < 0 || count > 0xffffffff) throw new TypeError('The count is out of range');
    return Math.trunc(count);
  };
  // `getAll()` and its kin take a query and a count, or an options dictionary.
  const options = (query, count) => query !== null && typeof query === 'object' && !ranges.has(query) && !Array.isArray(query) && !(query instanceof Date) && !(query instanceof ArrayBuffer) && !ArrayBuffer.isView(query)
    ? [query.query, query.count, direction(query.direction ?? 'next')] : [query, count, 0];

  const records = new WeakMap();
  class IDBRecord {
    constructor() { throw new TypeError('Illegal constructor'); }
    get key() { return records.get(this).key; }
    get primaryKey() { return records.get(this).primaryKey; }
    get value() { return records.get(this).value; }
  }
  const makeRecord = (key, primaryKey, value) => { const record = Object.create(IDBRecord.prototype); records.set(record, { key, primaryKey, value }); return record; };

  // The read methods of stores and indexes.
  const reads = {
    get(query) { need(arguments, 1); this._check(); const [lower, upper] = bounds(query, true); return this._tx._request(this, () => { const row = rows(scan(this, lower, upper, 0, 1, 0, 2), this._index, true)[0]; return row && value(row); }); },
    getKey(query) { need(arguments, 1); this._check(); const [lower, upper] = bounds(query, true); return this._tx._request(this, () => { const row = rows(scan(this, lower, upper, 0, 1, 0, 1), this._index, false)[0]; return row && decodeKey(row.primary); }); },
    getAll(query, count) { return this._all(query, count, 2, row => value(row)); },
    getAllKeys(query, count) { return this._all(query, count, 1, row => decodeKey(row.primary)); },
    getAllRecords(options) { return this._all(options ?? {}, undefined, 2, row => makeRecord(decodeKey(row.key), this._index ? decodeKey(row.primary) : decodeKey(row.key), value(row))); },
    _all(query, count, what, map) {
      this._check();
      const [own, size, code] = options(query, count), [lower, upper] = bounds(own, false), most = limit(size);
      return this._tx._request(this, () => rows(scan(this, lower, upper, code, most, 0, what), this._index, what === 2).map(map));
    },
    count(query) { this._check(); const [lower, upper] = bounds(query, false); return this._tx._request(this, () => scan(this, lower, upper, 0, 0, 0, 0)); },
    openCursor(query, order = 'next') { return this._cursor(query, order, false); },
    openKeyCursor(query, order = 'next') { return this._cursor(query, order, true); },
    _cursor(query, order, keyOnly) {
      const code = direction(order);
      this._check();
      const [lower, upper] = bounds(query, false), request = new IDBRequest(token, this, this._tx);
      const cursor = new (keyOnly ? IDBCursor : IDBCursorWithValue)(token, this, request, code, lower, upper);
      return this._tx._request(this, () => cursor._iterate(1), request);
    },
  };

  class IDBObjectStore {
    constructor(key, transaction, info) { illegal(key); Object.assign(this, { _tx: transaction, _target: info, _info: info, _index: false, _handles: new Map(), _path: undefined }); }
    get name() { return this._info.name; }
    set name(name) {
      name = String(name);
      const tx = this._tx, info = this._info;
      if (tx._mode !== 'versionchange' || info.deleted) throw fail('InvalidStateError', 'Stores can be renamed only during an upgrade');
      if (tx._state !== 'active') throw fail('TransactionInactiveError', 'The transaction is not active');
      if (name === info.name) return;
      if (tx._db._schema.has(name)) throw fail('ConstraintError', `An object store named ${name} exists already`);
      native('renameStore', tx._id, info.id, wire(name));
      tx._db._schema.delete(info.name); info.name = name; tx._db._schema.set(name, info);
    }
    get keyPath() { const path = this._info.keyPath; return Array.isArray(path) ? this._path ??= [...path] : path; }
    get indexNames() { return stringList(this._info.indexes.keys()); }
    get transaction() { return this._tx; }
    get autoIncrement() { return this._info.autoIncrement; }
    _check(writes) {
      if (this._info.deleted) throw fail('InvalidStateError', 'The object store was deleted');
      if (this._tx._state !== 'active') throw fail('TransactionInactiveError', 'The transaction is not active');
      if (writes && this._tx._mode === 'readonly') throw fail('ReadOnlyError', 'The transaction is read-only');
    }
    // The index entries of a value: the index, whether it is unique, and the key, for each key.
    _entries(value) {
      const list = [];
      for (const index of this._info.indexes.values()) {
        const found = evaluate(value, index.path);
        if (found === undefined) continue;
        if (index.multiEntry && Array.isArray(found)) { for (const item of found) { const key = tryKey(item); if (key) list.push(index.id, index.unique ? 1 : 0, key); } }
        else { const key = tryKey(found); if (key) list.push(index.id, index.unique ? 1 : 0, key); }
      }
      return list;
    }
    // `expected` is the key of a cursor that updates its record.
    _write(value, key, overwrite, source = this, expected = null) {
      const info = this._info, path = info.path, auto = info.autoIncrement, tx = this._tx, state = tx._state;
      if (info.keyPath !== null && key !== undefined) throw fail('DataError', 'The object store uses in-line keys and a key was given');
      if (info.keyPath === null && !auto && key === undefined) throw fail('DataError', 'The object store uses out-of-line keys and has no key generator, and no key was given');
      let bytes = key === undefined ? null : encodeKey(key), text;
      const buffers = [];
      // As the standard says, the transaction is inactive while the getters of the value run.
      tx._state = 'inactive';
      try { text = stringify(codec.encode(value, buffers)); } finally { tx._state = state; }
      // Key paths read a copy, so they run no getters and see no expando properties.
      const copy = path !== null || info.indexes.size ? codec.decode(parse(text), () => buffers.map(buffer => new Uint8Array(buffer.slice(0)))) : null;
      if (path !== null) {
        const found = evaluate(copy, path);
        if (found !== undefined) bytes = encodeKey(found);
        else if (!auto || !injectable(copy, path)) throw fail('DataError', 'The key path gives no valid key');
        if (expected && compare(bytes, expected) !== 0) throw fail('DataError', 'The key of the value is not the key of the cursor');
      }
      const entries = bytes ? copy ? this._entries(copy) : [] : null, data = buffers.length ? join(buffers) : null;
      const flags = (overwrite ? 1 : 0) | (auto ? 2 : 0);
      return tx._request(source, () => {
        if (bytes) {
          native('put', tx._id, info.id, bytes, text, data, flags, ...entries);
          tx._wrote++;
          return decodeKey(bytes);
        }
        const generated = native('generate', tx._id, info.id);
        try {
          if (path !== null) {
            inject(copy, path, generated);
            const list = [];
            native('put', tx._id, info.id, encodeKey(generated), stringify(codec.encode(copy, list)), list.length ? join(list) : null, flags, ...this._entries(copy));
          } else native('put', tx._id, info.id, encodeKey(generated), text, data, flags, ...(copy ? this._entries(copy) : []));
        } catch (error) { native('generate', tx._id, info.id, generated); throw error; }
        tx._wrote++;
        return generated;
      });
    }
    put(value, key) { this._check(true); return this._write(value, key, true); }
    add(value, key) { this._check(true); return this._write(value, key, false); }
    delete(query) {
      need(arguments, 1);
      this._check(true);
      const [lower, upper] = bounds(query, true), tx = this._tx;
      return tx._request(this, () => { native('deleteRange', tx._id, this._info.id, lower, upper); tx._wrote++; });
    }
    clear() {
      this._check(true);
      const tx = this._tx;
      return tx._request(this, () => { native('clear', tx._id, this._info.id); tx._wrote++; });
    }
    index(name) {
      name = String(name);
      if (this._info.deleted || this._tx._state === 'finished' || this._tx._state === 'flushing') throw fail('InvalidStateError', 'The object store was deleted or the transaction has finished');
      const info = this._info.indexes.get(name);
      if (!info) throw fail('NotFoundError', `No index named ${name}`);
      let handle = this._handles.get(info);
      if (!handle) this._handles.set(info, handle = new IDBIndex(token, this, info));
      return handle;
    }
    createIndex(name, keyPath, options = {}) {
      name = String(name);
      const tx = this._tx, info = this._info;
      if (tx._mode !== 'versionchange' || info.deleted) throw fail('InvalidStateError', 'Indexes can be created only during an upgrade');
      if (tx._state !== 'active') throw fail('TransactionInactiveError', 'The transaction is not active');
      if (info.indexes.has(name)) throw fail('ConstraintError', `An index named ${name} exists already`);
      const path = keyPathOf(keyPath ?? String(keyPath)), unique = !!options?.unique, multiEntry = !!options?.multiEntry;
      if (multiEntry && Array.isArray(path)) throw fail('InvalidAccessError', 'A multiEntry index cannot have an array key path');
      const index = { id: native('createIndex', tx._id, info.id, wire(name), stringify(path), unique, multiEntry), name, keyPath: path, path: compile(path), unique, multiEntry, deleted: false };
      info.indexes.set(name, index); tx._created.push(index);
      // Index the records that exist. A unique index with two equal keys aborts the upgrade.
      tx._requests.push([null, () => {
        const scanned = rows(native('scan', tx._id, 0, info.id, BOTTOM, BOTTOM, TOP, BOTTOM, 0, 0, 0, 2), false, true);
        for (const row of scanned) {
          const found = evaluate(value(row), index.path);
          if (found === undefined) continue;
          for (const item of multiEntry && Array.isArray(found) ? found : [found]) {
            const key = tryKey(item);
            if (key) native('index', tx._id, info.id, index.id, unique ? 1 : 0, row.key, key);
          }
        }
      }]);
      tx._next();
      return this.index(name);
    }
    deleteIndex(name) {
      name = String(name);
      const tx = this._tx, info = this._info;
      if (tx._mode !== 'versionchange' || info.deleted) throw fail('InvalidStateError', 'Indexes can be deleted only during an upgrade');
      if (tx._state !== 'active') throw fail('TransactionInactiveError', 'The transaction is not active');
      const index = info.indexes.get(name);
      if (!index) throw fail('NotFoundError', `No index named ${name}`);
      native('deleteIndex', tx._id, index.id);
      info.indexes.delete(name); index.deleted = true;
    }
  }
  class IDBIndex {
    constructor(key, store, info) { illegal(key); Object.assign(this, { _store: store, _tx: store._tx, _target: info, _index: true, _path: undefined }); }
    get name() { return this._target.name; }
    set name(name) {
      name = String(name);
      const tx = this._tx, info = this._target, indexes = this._store._info.indexes;
      if (tx._mode !== 'versionchange' || info.deleted || this._store._info.deleted) throw fail('InvalidStateError', 'Indexes can be renamed only during an upgrade');
      if (tx._state !== 'active') throw fail('TransactionInactiveError', 'The transaction is not active');
      if (name === info.name) return;
      if (indexes.has(name)) throw fail('ConstraintError', `An index named ${name} exists already`);
      native('renameIndex', tx._id, info.id, wire(name));
      indexes.delete(info.name); info.name = name; indexes.set(name, info);
    }
    get objectStore() { return this._store; }
    get keyPath() { const path = this._target.keyPath; return Array.isArray(path) ? this._path ??= [...path] : path; }
    get multiEntry() { return this._target.multiEntry; }
    get unique() { return this._target.unique; }
    _check() {
      if (this._target.deleted || this._store._info.deleted) throw fail('InvalidStateError', 'The index was deleted');
      if (this._tx._state !== 'active') throw fail('TransactionInactiveError', 'The transaction is not active');
    }
  }
  for (const Type of [IDBObjectStore, IDBIndex]) for (const [name, method] of Object.entries(reads)) Object.defineProperty(Type.prototype, name, { value: method, writable: true, configurable: true });

  class IDBCursor {
    constructor(key, source, request, code, lower, upper) {
      illegal(key);
      const index = source._index;
      Object.assign(this, { _source: source, _request: request, _code: code, _tx: source._tx, _store: index ? source._store : source, _lower: lower, _lowerPrimary: BOTTOM, _upper: upper, _upperPrimary: BOTTOM,
        _key: undefined, _primaryKey: undefined, _value: undefined, _row: null, _got: false, _rows: [], _at: 0, _wrote: 0, _batch: 1 });
    }
    get source() { return this._source; }
    get direction() { return directions[this._code]; }
    get key() { return this._key; }
    get primaryKey() { return this._primaryKey; }
    get request() { return this._request; }
    // Moves `count` records on. Rows read ahead stay valid until the transaction writes.
    _iterate(count) {
      const tx = this._tx, index = this._source._index, keyOnly = !(this instanceof IDBCursorWithValue);
      if (this._wrote !== tx._wrote) { this._rows = []; this._at = 0; }
      const left = this._rows.length - this._at;
      let row;
      if (left >= count) row = this._rows[(this._at += count) - 1];
      else {
        if (left > 0) this._place(this._rows[this._rows.length - 1]);
        this._rows = rows(native('scan', tx._id, index ? 1 : 0, this._source._target.id, this._lower, this._lowerPrimary, this._upper, this._upperPrimary, this._code, this._batch, count - 1 - left, keyOnly ? 1 : 2), index, !keyOnly);
        this._at = 1; this._wrote = tx._wrote; this._batch = Math.min(this._batch * 2, 128);
        row = this._rows[0];
      }
      if (!row) { this._key = this._primaryKey = this._value = undefined; this._row = null; this._rows = []; this._at = 0; return null; }
      this._place(row);
      this._row = row; this._key = decodeKey(row.key); this._primaryKey = index ? decodeKey(row.primary) : this._key;
      if (!keyOnly) this._value = value(row);
      this._got = true;
      return this;
    }
    // Moves the window of the scan past a row.
    _place(row) {
      const each = this._source._index && this._code % 2 === 0;
      if (this._code < 2) { this._lower = each ? row.key : after(row.key); this._lowerPrimary = each ? after(row.primary) : BOTTOM; }
      else { this._upper = row.key; this._upperPrimary = each ? row.primary : BOTTOM; }
    }
    _ready() {
      if (this._tx._state !== 'active') throw fail('TransactionInactiveError', 'The transaction is not active');
      if (this._store._info.deleted || this._source._target.deleted) throw fail('InvalidStateError', 'The source of the cursor was deleted');
    }
    _go(count) { this._got = false; this._request._pending(); this._tx._request(this._source, () => this._iterate(count), this._request); }
    advance(count) {
      count = Math.trunc(Number(count));
      if (!(count > 0 && count <= 0xffffffff)) throw new TypeError('The count must be a positive integer');
      this._ready();
      if (!this._got) throw fail('InvalidStateError', 'The cursor is moving or has ended');
      this._go(count);
    }
    continue(key) {
      this._ready();
      if (!this._got) throw fail('InvalidStateError', 'The cursor is moving or has ended');
      if (key !== undefined) {
        const bytes = encodeKey(key), order = compare(bytes, this._row.key);
        if (this._code < 2 ? order <= 0 : order >= 0) throw fail('DataError', 'The key is not after the position of the cursor');
        this._rows = []; this._at = 0;
        if (this._code < 2) { this._lower = bytes; this._lowerPrimary = BOTTOM; }
        else { this._upper = after(bytes); this._upperPrimary = BOTTOM; }
      }
      this._go(1);
    }
    continuePrimaryKey(key, primaryKey) {
      this._ready();
      if (!this._source._index) throw fail('InvalidAccessError', 'The source of the cursor is not an index');
      if (this._code % 2) throw fail('InvalidAccessError', 'The cursor direction is unique');
      if (!this._got) throw fail('InvalidStateError', 'The cursor is moving or has ended');
      const bytes = encodeKey(key), primary = encodeKey(primaryKey), order = compare(bytes, this._row.key), primaryOrder = compare(primary, this._row.primary);
      if (this._code === 0 ? order < 0 || order === 0 && primaryOrder <= 0 : order > 0 || order === 0 && primaryOrder >= 0) throw fail('DataError', 'The key is not after the position of the cursor');
      this._rows = []; this._at = 0;
      if (this._code === 0) { this._lower = bytes; this._lowerPrimary = primary; }
      else { this._upper = bytes; this._upperPrimary = after(primary); }
      this._go(1);
    }
    update(value) {
      need(arguments, 1);
      const tx = this._tx, store = this._store;
      if (tx._state !== 'active') throw fail('TransactionInactiveError', 'The transaction is not active');
      if (tx._mode === 'readonly') throw fail('ReadOnlyError', 'The transaction is read-only');
      if (store._info.deleted || this._source._target.deleted) throw fail('InvalidStateError', 'The source of the cursor was deleted');
      if (!this._got || !(this instanceof IDBCursorWithValue)) throw fail('InvalidStateError', 'The cursor has no value');
      return store._info.keyPath === null ? store._write(value, this._primaryKey, true, this) : store._write(value, undefined, true, this, this._row.primary);
    }
    delete() {
      const tx = this._tx, store = this._store;
      if (tx._state !== 'active') throw fail('TransactionInactiveError', 'The transaction is not active');
      if (tx._mode === 'readonly') throw fail('ReadOnlyError', 'The transaction is read-only');
      if (store._info.deleted || this._source._target.deleted) throw fail('InvalidStateError', 'The source of the cursor was deleted');
      if (!this._got || !(this instanceof IDBCursorWithValue)) throw fail('InvalidStateError', 'The cursor has no value');
      const primary = this._row.primary;
      return tx._request(this, () => { native('deleteRange', tx._id, store._info.id, primary, after(primary)); tx._wrote++; });
    }
  }
  class IDBCursorWithValue extends IDBCursor {
    get value() { return this._value; }
  }

  // Rust strings can't hold lone surrogates, so a store or index name with one goes as a marked JSON string.
  const MARK = '\uF8FF', wire = name => name.isWellFormed() && name[0] !== MARK ? name : MARK + JSON.stringify(name);
  const unwire = name => name[0] === MARK ? JSON.parse(name.slice(1)) : name;
  const load = name => {
    const schema = new Map();
    for (let [id, storeName, keyPath, autoIncrement, indexes] of native('schema', name)) {
      storeName = unwire(storeName);
      const path = keyPath === null ? null : parse(keyPath), own = new Map();
      for (let [indexId, indexName, indexPath, unique, multiEntry] of indexes) { indexName = unwire(indexName); const value = parse(indexPath); own.set(indexName, { id: indexId, name: indexName, keyPath: value, path: compile(value), unique, multiEntry, deleted: false }); }
      schema.set(storeName, { id, name: storeName, keyPath: path, path: compile(path), autoIncrement, indexes: own, deleted: false });
    }
    return schema;
  };
  class IDBDatabase extends EventTarget {
    constructor(key, name, version, connection, schema) {
      illegal(key); super();
      Object.assign(this, { _name: name, _version: version, _connection: connection, _schema: schema, _transactions: new Set(), _closePending: false, _upgrade: null, _request: null });
      connections.set(connection, this);
    }
    get name() { return this._name; }
    get version() { return this._version; }
    get objectStoreNames() { return stringList(this._schema.keys()); }
    _upgrading() {
      const tx = this._upgrade;
      if (!tx) throw fail('InvalidStateError', 'Object stores can be changed only during an upgrade');
      if (tx._state !== 'active') throw fail('TransactionInactiveError', 'The transaction is not active');
      return tx;
    }
    createObjectStore(name, options = {}) {
      name = String(name);
      const tx = this._upgrading(), keyPath = keyPathOf(options?.keyPath), autoIncrement = !!options?.autoIncrement;
      if (this._schema.has(name)) throw fail('ConstraintError', `An object store named ${name} exists already`);
      if (autoIncrement && (keyPath === '' || Array.isArray(keyPath))) throw fail('InvalidAccessError', 'A key generator needs a key path that is not empty and not an array');
      const info = { id: native('createStore', tx._id, wire(name), keyPath === null ? null : stringify(keyPath), autoIncrement), name, keyPath, path: compile(keyPath), autoIncrement, indexes: new Map(), deleted: false };
      this._schema.set(name, info); tx._created.push(info);
      return tx.objectStore(name);
    }
    deleteObjectStore(name) {
      name = String(name);
      const tx = this._upgrading(), info = this._schema.get(name);
      if (!info) throw fail('NotFoundError', `No object store named ${name}`);
      native('deleteStore', tx._id, info.id);
      this._schema.delete(name); info.deleted = true;
      for (const index of info.indexes.values()) index.deleted = true;
      info.indexes = new Map();
    }
    transaction(storeNames, mode = 'readonly', options = {}) {
      mode = String(mode);
      if (mode !== 'readonly' && mode !== 'readwrite' && mode !== 'versionchange') throw new TypeError(`'${mode}' is not a valid transaction mode`);
      const durability = String(options?.durability ?? 'default');
      if (!['default', 'strict', 'relaxed'].includes(durability)) throw new TypeError(`'${durability}' is not a valid durability`);
      if (this._upgrade && this._upgrade._state !== 'finished') throw fail('InvalidStateError', 'An upgrade transaction is running');
      if (this._closePending) throw fail('InvalidStateError', 'The connection is closed');
      const names = [...new Set(typeof storeNames === 'string' ? [storeNames] : Array.from(storeNames, String))];
      for (const name of names) if (!this._schema.has(name)) throw fail('NotFoundError', `No object store named ${name}`);
      if (!names.length) throw fail('InvalidAccessError', 'The scope is empty');
      if (mode === 'versionchange') throw new TypeError(`'${mode}' is not a valid transaction mode`);
      const tx = new IDBTransaction(token, this, names, mode, durability, native('begin', this._connection, names.map(wire).join('\0'), mode, durability));
      if (fresh.push(tx) === 1) internal.__omappAfterTask(deactivate);
      return tx;
    }
    close() {
      if (this._closePending) return;
      this._closePending = true; connections.delete(this._connection);
      native('close', this._connection);
    }
  }
  const version = value => {
    value = Number(value);
    if (!Number.isFinite(value) || value < 1 || value > Number.MAX_SAFE_INTEGER) throw new TypeError('The version must be a positive integer');
    return Math.trunc(value);
  };
  const ask = (op, name, requested) => {
    const request = new IDBOpenDBRequest(token, null, null);
    request._name = name; requests.set(native(op, name, requested ?? null), request);
    return request;
  };
  class IDBFactory {
    open(name, requested) { return ask('open', String(name), requested === undefined ? undefined : version(requested)); }
    deleteDatabase(name) { return ask('delete', String(name)); }
    databases() { try { return Promise.resolve(native('databases')); } catch (error) { return Promise.reject(error); } }
    cmp(first, second) { need(arguments, 2); return compare(encodeKey(first), encodeKey(second)); }
  }

  const handle = event => {
    const kind = event[0];
    if (kind === 'committed') { const done = commits.get(event[1]); commits.delete(event[1]); done?.(event.length > 2 ? failure(event[2]) : null); return; }
    if (kind === 'start') { transactions.get(event[1])?._start(); return; }
    if (kind === 'versionchange') {
      const [, connection, oldVersion, newVersion, request] = event, db = connections.get(connection);
      if (db && !db._closePending) fire(db, new IDBVersionChangeEvent('versionchange', { oldVersion, newVersion }), null);
      native('fired', request, connection);
      return;
    }
    const request = requests.get(event[1]);
    if (kind === 'blocked') { if (request) fire(request, new IDBVersionChangeEvent('blocked', { oldVersion: event[2], newVersion: event[3] }), null); return; }
    requests.delete(event[1]);
    if (kind === 'error') { fireError(request, fail(event[2], event[3]), null); return; }
    if (kind === 'open') {
      let db;
      try { db = new IDBDatabase(token, request._name, event[3], event[2], load(request._name)); }
      catch (error) { native('close', event[2]); fireError(request, error, null); return; }
      request._done(db); fire(request, new Event('success'), null);
      return;
    }
    // Another process writes the file, so the delete or the upgrade starts again a bit later.
    const busy = error => error.name === 'BusyError' && (requests.set(event[1], request), setTimeout(() => handle(event), 10));
    if (kind === 'delete') {
      const [, , oldVersion, id] = event;
      let done;
      try { native('remove', id); done = native('commit', id); }
      catch (error) { if (busy(error)) return; try { native('abort', id); } catch {} fireError(request, error, null); return; }
      const finish = error => {
        if (error) fireError(request, error, null);
        else { request._done(undefined); fire(request, new IDBVersionChangeEvent('success', { oldVersion, newVersion: null }), null); }
      };
      if (done) finish(null); else commits.set(id, finish);
      return;
    }
    // An upgrade: the versionchange transaction has started.
    const [, , connection, oldVersion, newVersion, id] = event;
    const db = new IDBDatabase(token, request._name, newVersion, connection, new Map());
    const tx = new IDBTransaction(token, db, [], 'versionchange', 'default', id);
    Object.assign(tx, { _state: 'inactive', _started: true, _oldVersion: oldVersion, _created: [], _backup: [] });
    db._upgrade = tx; db._request = request;
    try { db._schema = load(request._name); native('version', id, newVersion); }
    catch (error) { if (!busy(error)) tx._abort(error); return; }
    tx._backup = [...db._schema.values()].map(info => [info, info.name, new Map(info.indexes), [...info.indexes.values()].map(index => [index, index.name])]);
    request._done(db); request._transaction = tx;
    if (fire(request, new IDBVersionChangeEvent('upgradeneeded', { oldVersion, newVersion }), tx)) tx._abort(fail('AbortError'));
    tx._next();
  };
  for (const [Type, names] of [[IDBRequest, ['success', 'error']], [IDBOpenDBRequest, ['blocked', 'upgradeneeded']], [IDBTransaction, ['abort', 'complete', 'error']], [IDBDatabase, ['abort', 'close', 'error', 'versionchange']]]) internal.__omappHandlers(Type.prototype, names);
  for (const Type of [IDBKeyRange, IDBRequest, IDBOpenDBRequest, IDBTransaction, IDBObjectStore, IDBIndex, IDBCursor, IDBCursorWithValue, IDBDatabase, IDBFactory, IDBRecord, DOMStringList, IDBVersionChangeEvent]) Object.defineProperty(Type.prototype, Symbol.toStringTag, { value: Type.name, configurable: true });
  Object.assign(globalThis, { DOMStringList, IDBFactory, IDBDatabase, IDBTransaction, IDBRequest, IDBOpenDBRequest, IDBObjectStore, IDBIndex, IDBCursor, IDBCursorWithValue, IDBKeyRange, IDBRecord, IDBVersionChangeEvent, indexedDB: new IDBFactory() });
  // Events come with a wake. Ask for them only while a request, a transaction or a connection waits for one.
  return woken => {
    if (woken && (requests.size || transactions.size || connections.size || commits.size)) for (const event of native('events')) handle(event);
  };
};
