globalThis.__omappSQLite = native => {
  const token = {};
  const databases = new WeakMap(), authorizers = new Map();
  let authorizing = false;
  // SQLite state is borrowed while the authorizer runs, so native calls must not re-enter it.
  // The error that a user-defined function threw. It replaces the SQLite error of the call.
  let thrown;
  const call = (...args) => {
    if (authorizing) throw new Error('SQLite cannot be used inside an authorizer or a user-defined function');
    thrown = undefined;
    try { return native(...args); } catch (error) {
      if (thrown !== undefined) { const original = thrown; thrown = undefined; throw original; }
      const [message, errcode, errstr] = String(error?.message).split('\x01');
      if (errstr !== undefined) Object.assign(error, { message, code: 'ERR_SQLITE_ERROR', errcode: Number(errcode), errstr });
      throw error;
    }
  };
  const fail = (Type, code, message) => Object.assign(new Type(message), { code });
  const open = database => { if (!database.isOpen) throw fail(Error, 'ERR_INVALID_STATE', 'database is not open'); };
  globalThis.__omappSqliteAuthorize = (id, action, args) => {
    const callback = authorizers.get(id);
    if (!callback) return 0;
    authorizing = true;
    try { return callback(action, ...args); } finally { authorizing = false; }
  };
  // Functions of `function()` and `aggregate()` by id. sqlite.rs gives the arguments of a function, or an object
  // with the op, the key of the group and the arguments for an aggregate. Integers come as text and blobs as base64,
  // and the result goes back as JSON.
  const functions = new Map();
  let nextFunction = 0;
  const decode = (value, bigints) => value === null || typeof value !== 'object' ? value : 'integer' in value ? integer(value.integer, bigints) : 'base64' in value ? Uint8Array.fromBase64(value.base64) : Number(value.real);
  globalThis.__omappSqliteFunction = (id, call) => {
    const entry = functions.get(id);
    authorizing = true;
    try {
      const args = (Array.isArray(call) ? call : call.args ?? []).map(value => decode(value, entry.bigints));
      let result;
      if (Array.isArray(call)) result = entry.fn(...args);
      else {
        const { groups } = entry, acc = groups.has(call.key) ? groups.get(call.key) : typeof entry.start === 'function' ? entry.start() : entry.start;
        if (call.op === 'step' || call.op === 'inverse') { groups.set(call.key, entry[call.op](acc, ...args)); return 'null'; }
        if (call.op === 'final') groups.delete(call.key);
        result = entry.result ? entry.result(acc) : acc;
      }
      if (result === undefined || result === null || typeof result === 'string') return JSON.stringify(result ?? null);
      if (typeof result === 'number') return JSON.stringify(Number.isFinite(result) ? result : { real: String(result) });
      if (typeof result === 'bigint') return JSON.stringify(result >= -9223372036854775808n && result <= 9223372036854775807n ? { integer: String(result) } : { error: 'BigInt value is too large for SQLite' });
      if (ArrayBuffer.isView(result)) return JSON.stringify({ base64: new Uint8Array(result.buffer, result.byteOffset, result.byteLength).toBase64() });
      return JSON.stringify({ error: result instanceof Promise ? 'Asynchronous user-defined functions are not supported' : 'Returned JavaScript value cannot be converted to a SQLite value' });
    } catch (error) {
      thrown = error;
      return JSON.stringify({ error: String(error?.message ?? error) });
    } finally { authorizing = false; }
  };
  const resources = new FinalizationRegistry(({ op, id, cursor }) => {
    if (cursor && !cursor.active) return;
    if (cursor) cursor.active = false;
    authorizers.delete(id);
    try { call(op, id); } catch {}
  });
  const text = (name, value) => { if (typeof value !== 'string') throw fail(TypeError, 'ERR_INVALID_ARG_TYPE', `The "${name}" argument must be a string.`); return value; };
  const boolean = (name, value) => {
    if (typeof value !== 'boolean') throw new TypeError(name + ' must be a boolean');
    return value;
  };
  const encode = (value, index) => {
    if (value == null) return [0, null];
    if (typeof value === 'boolean') return [1, value ? '1' : '0'];
    if (typeof value === 'bigint') {
      if (value < -9223372036854775808n || value > 9223372036854775807n) throw fail(TypeError, 'ERR_INVALID_ARG_VALUE', 'BigInt value is too large to bind.');
      return [1, String(value)];
    }
    if (typeof value === 'number') return [2, Number.isFinite(value) ? value : String(value)];
    if (typeof value === 'string') return [3, value];
    if (ArrayBuffer.isView(value) || value instanceof ArrayBuffer) return [4, value];
    if (typeof SharedArrayBuffer !== 'undefined' && value instanceof SharedArrayBuffer) return [4, new Uint8Array(value)];
    throw fail(TypeError, 'ERR_INVALID_ARG_TYPE', `Provided value cannot be bound to SQLite parameter ${index}.`);
  };
  const integer = (value, bigints) => {
    if (bigints) return BigInt(value);
    const number = Number(value);
    if (!Number.isSafeInteger(number)) throw fail(RangeError, 'ERR_OUT_OF_RANGE', `Value is too large to be represented as a JavaScript number: ${value}`);
    return number;
  };
  class DatabaseSync {
    #id;
    #path;
    #options;
    // Statements keep the connection they were made on, so a reopen doesn't revive them.
    // The connection holds the database, so a live statement keeps it from being released.
    #connection;
    #functions = [];
    constructor(path, options = {}) {
      if (path instanceof URL && path.protocol === 'file:') path = decodeURIComponent(path.pathname);
      else if (ArrayBuffer.isView(path)) path = new TextDecoder().decode(path);
      if (typeof path !== 'string' || path.includes('\0')) throw fail(TypeError, 'ERR_INVALID_ARG_TYPE', 'The "path" argument must be a string, Uint8Array, or URL without null bytes.');
      if (!options || typeof options !== 'object' || Array.isArray(options)) throw new TypeError('Expected database options');
      this.#path = path;
      this.#options = {};
      for (const name of ['open', 'readOnly', 'enableForeignKeyConstraints', 'enableDoubleQuotedStringLiterals', 'allowExtension', 'defensive', 'readBigInts', 'returnArrays', 'allowBareNamedParameters', 'allowUnknownNamedParameters']) {
        if (options[name] !== undefined) this.#options[name] = boolean(name, options[name]);
      }
      if (options.allowExtension) throw new Error('SQLite extensions are not supported');
      if (options.limits !== undefined) throw new Error('Custom SQLite limits are not supported');
      if (options.timeout !== undefined && (!Number.isInteger(options.timeout) || options.timeout < 0 || options.timeout > 2147483647)) throw new RangeError('Invalid SQLite timeout');
      this.#options.timeout = options.timeout ?? 0;
      if (options.open !== false) this.open();
    }
    get isOpen() { return this.#id !== undefined; }
    get isTransaction() { return this.isOpen && call('sqlite.isTransaction', this.#id); }
    open() {
      if (this.isOpen) throw fail(Error, 'ERR_INVALID_STATE', 'database is already open');
      this.#id = call('sqlite.open', this.#path, this.#options);
      databases.set(this, this.#id);
      this.#connection = { open: true, database: this };
      resources.register(this, { op: 'sqlite.releaseDatabase', id: this.#id }, this);
    }
    close() {
      open(this);
      call('sqlite.close', this.#id);
      authorizers.delete(this.#id); databases.delete(this);
      for (const id of this.#functions.splice(0)) functions.delete(id);
      this.#id = undefined; this.#connection.open = false;
      resources.unregister(this);
    }
    exec(sql) {
      open(this);
      if (typeof sql !== 'string') throw fail(TypeError, 'ERR_INVALID_ARG_TYPE', 'The "sql" argument must be a string.');
      call('sqlite.exec', this.#id, sql);
    }
    prepare(sql) {
      open(this);
      if (typeof sql !== 'string') throw fail(TypeError, 'ERR_INVALID_ARG_TYPE', 'The "sql" argument must be a string.');
      return new StatementSync(token, this.#connection, call('sqlite.prepare', this.#id, sql), this.#options);
    }
    location(dbName = 'main') { open(this); return call('sqlite.location', this.#id, text('dbName', dbName)); }
    enableDefensive(active) { open(this); call('sqlite.defensive', this.#id, null, boolean('active', active)); }
    serialize(dbName = 'main') { open(this); return call('sqlite.serialize', this.#id, text('dbName', dbName)); }
    deserialize(buffer, options = {}) {
      open(this);
      if (!ArrayBuffer.isView(buffer)) throw fail(TypeError, 'ERR_INVALID_ARG_TYPE', 'The "buffer" argument must be an ArrayBufferView.');
      call('sqlite.deserialize', this.#id, text('options.dbName', options.dbName ?? 'main'), buffer);
    }
    #define(name, options, entry, count, kind) {
      text('name', name);
      for (const key of ['useBigIntArguments', 'varargs', 'deterministic', 'directOnly']) if (options[key] !== undefined && typeof options[key] !== 'boolean') throw fail(TypeError, 'ERR_INVALID_ARG_TYPE', `The "options.${key}" argument must be a boolean.`);
      const id = ++nextFunction;
      functions.set(id, { ...entry, bigints: !!options.useBigIntArguments });
      try { call('sqlite.function', this.#id, name, id, options.varargs ? -1 : Math.max(count, 0), !!options.deterministic, !!options.directOnly, kind); }
      catch (error) { functions.delete(id); throw error; }
      this.#functions.push(id);
    }
    function(name, options, fn) {
      open(this);
      if (typeof options === 'function') [options, fn] = [{}, options];
      if (typeof fn !== 'function') throw fail(TypeError, 'ERR_INVALID_ARG_TYPE', 'The "function" argument must be a function.');
      if (options === null || typeof options !== 'object') throw fail(TypeError, 'ERR_INVALID_ARG_TYPE', 'The "options" argument must be an object.');
      this.#define(name, options, { fn }, fn.length, 0);
    }
    aggregate(name, options) {
      open(this);
      if (options === null || typeof options !== 'object') throw fail(TypeError, 'ERR_INVALID_ARG_TYPE', 'The "options" argument must be an object.');
      const { start, step, result, inverse } = options;
      if (start === undefined || start !== null && typeof start === 'object') throw fail(TypeError, 'ERR_INVALID_ARG_TYPE', 'The "options.start" argument must be a function or a primitive value.');
      for (const [key, value] of [['step', step], ['result', result], ['inverse', inverse]]) if ((key === 'step' || value !== undefined) && typeof value !== 'function') throw fail(TypeError, 'ERR_INVALID_ARG_TYPE', `The "options.${key}" argument must be a function.`);
      this.#define(name, options, { start, step, result, inverse, groups: new Map() }, Math.max(step.length, inverse?.length ?? 0) - 1, inverse ? 2 : 1);
    }
    createTagStore(capacity = 1000) {
      open(this);
      if (!Number.isInteger(capacity) || capacity < 0) throw fail(TypeError, 'ERR_INVALID_ARG_TYPE', 'The "capacity" argument must be a non-negative integer.');
      return new SQLTagStore(token, this, capacity);
    }
    setAuthorizer(callback) {
      open(this);
      if (callback !== null && typeof callback !== 'function') throw new TypeError('Authorizer must be a function or null');
      call('sqlite.authorizer', this.#id, callback !== null);
      if (callback === null) authorizers.delete(this.#id); else authorizers.set(this.#id, callback);
    }
  }
  class StatementSync {
    #id;
    #connection;
    #names = new Map();
    #bareNames = new Map();
    #anonymous = [];
    #ambiguous;
    #source;
    #cursor;
    #bigints;
    #arrays;
    #bare;
    #unknown;
    constructor(key, connection, statement, options) {
      if (key !== token) throw new TypeError('Use database.prepare() to create a statement');
      this.#id = statement.id;
      this.#connection = connection;
      for (let index = 0; index < statement.parameters.length; index++) {
        const name = statement.parameters[index];
        if (name === null || name.startsWith('?')) this.#anonymous.push(index + 1);
        if (name === null) continue;
        this.#names.set(name, index + 1);
        const bare = name.slice(1);
        if (this.#bareNames.has(bare)) this.#ambiguous = bare;
        this.#bareNames.set(bare, index + 1);
      }
      this.#source = statement.sourceSQL;
      this.#bigints = options.readBigInts ?? false;
      this.#arrays = options.returnArrays ?? false;
      this.#bare = options.allowBareNamedParameters ?? true;
      this.#unknown = options.allowUnknownNamedParameters ?? false;
      resources.register(this, { op: 'sqlite.releaseStatement', id: this.#id }, this);
    }
    #live() { if (this.#id === undefined || !this.#connection.open) throw fail(Error, 'ERR_INVALID_STATE', 'statement has been finalized'); return this.#id; }
    #bind(args) {
      this.#live();
      if (this.#cursor?.active) {
        this.#cursor.active = false;
        this.#cursor.invalidated = true;
        call('sqlite.reset', this.#id);
      }
      const bindings = [];
      const first = args[0];
      if (first !== null && typeof first === 'object' && !ArrayBuffer.isView(first) && !(first instanceof ArrayBuffer) && !(typeof SharedArrayBuffer !== 'undefined' && first instanceof SharedArrayBuffer)) {
        if (Array.isArray(first)) throw new TypeError('Named parameters must be an object');
        if (this.#bare && this.#ambiguous !== undefined) throw new Error('Ambiguous named parameter: ' + this.#ambiguous);
        for (const name of Object.keys(args.shift())) {
          const index = this.#names.get(name) ?? (this.#bare ? this.#bareNames.get(name) : undefined);
          if (index === undefined) {
            if (this.#unknown) continue;
            throw fail(Error, 'ERR_INVALID_STATE', `Unknown named parameter '${name}'`);
          }
          bindings.push(index, ...encode(first[name], index));
        }
      }
      if (args.length > this.#anonymous.length) throw Object.assign(fail(Error, 'ERR_SQLITE_ERROR', 'column index out of range'), { errcode: 25, errstr: 'column index out of range' });
      for (let index = 0; index < args.length; index++) {
        bindings.push(this.#anonymous[index], ...encode(args[index], this.#anonymous[index]));
      }
      return bindings;
    }
    #rows(mode, bindings = null) {
      const result = call('sqlite.rows', this.#id, mode, this.#bigints, bindings !== null, ...(bindings ?? []));
      return result.rows.map(values => {
        const row = this.#arrays ? [] : Object.create(null);
        for (let index = 0; index < values.length; index++) {
          let value = values[index];
          if (value && typeof value === 'object') {
            if ('integer' in value) value = integer(value.integer, this.#bigints);
            else if ('blob' in value) value = value.blob;
            else value = value.real === 'inf' ? Infinity : value.real === '-inf' ? -Infinity : Number(value.real);
          }
          row[this.#arrays ? index : result.columns[index]] = value;
        }
        return row;
      });
    }
    all(...args) { return this.#rows('all', this.#bind(args)); }
    get(...args) { return this.#rows('get', this.#bind(args))[0]; }
    run(...args) {
      const [changes, lastInsertRowid] = call('sqlite.run', this.#id, ...this.#bind(args));
      return { changes: integer(changes, this.#bigints), lastInsertRowid: integer(lastInsertRowid, this.#bigints) };
    }
    iterate(...args) {
      let bindings = this.#bind(args);
      const cursor = this.#cursor = { active: true };
      const finish = () => {
        if (cursor.active) {
          cursor.active = false;
          call('sqlite.reset', this.#id);
        }
      };
      const iterator = {
        next: () => {
          if (cursor.invalidated) throw new Error('Iterator was invalidated');
          if (!cursor.active) return { done: true, value: undefined };
          try {
            const rows = this.#rows('next', bindings);
            bindings = null;
            if (rows.length) return { done: false, value: rows[0] };
            cursor.active = false;
            return { done: true, value: undefined };
          } catch (error) {
            try { finish(); } catch {}
            throw error;
          }
        },
        return: () => { finish(); return { done: true, value: undefined }; },
        [Symbol.iterator]() { return this; },
      };
      resources.register(iterator, { op: 'sqlite.reset', id: this.#id, cursor });
      return iterator;
    }
    get sourceSQL() { return this.#source; }
    columns() { return call('sqlite.columns', this.#id); }
    get expandedSQL() { return call('sqlite.expandedSQL', this.#id); }
    stat(counter) {
      if (typeof counter !== 'string') throw fail(TypeError, 'ERR_INVALID_ARG_TYPE', 'The "counter" argument must be a string.');
      if (!Object.hasOwn(counters, counter)) throw fail(TypeError, 'ERR_INVALID_ARG_VALUE', 'The "counter" argument is not a valid statistic name.');
      return call('sqlite.stat', this.#live(), counters[counter]);
    }
    resetStats() { call('sqlite.stat', this.#live(), null); }
    setReadBigInts(enabled) { this.#bigints = boolean('readBigInts', enabled); }
    setReturnArrays(enabled) { this.#arrays = boolean('returnArrays', enabled); }
    setAllowBareNamedParameters(enabled) { this.#bare = boolean('allowBareNamedParameters', enabled); }
    setAllowUnknownNamedParameters(enabled) { this.#unknown = boolean('allowUnknownNamedParameters', enabled); }
    close() {
      if (this.#cursor) this.#cursor.active = false;
      if (this.#id === undefined) return;
      call('sqlite.releaseStatement', this.#id);
      this.#id = undefined;
      resources.unregister(this);
    }
  }
  // The counters of sqlite3_stmt_status().
  const counters = { __proto__: null, fullscanStep: 1, sort: 2, autoindex: 3, vmStep: 4, reprepare: 5, run: 6, filterMiss: 7, filterHit: 8, memused: 99 };
  // Keeps the statements of tagged templates, and drops the least recently used one when it is full.
  class SQLTagStore {
    #db; #capacity; #cache = new Map();
    constructor(key, db, capacity) { if (key !== token) throw new TypeError('Illegal constructor'); this.#db = db; this.#capacity = capacity; }
    #statement(strings) {
      const sql = strings.join('?');
      let statement = this.#cache.get(sql);
      if (statement) this.#cache.delete(sql);
      else {
        statement = this.#db.prepare(sql);
        if (this.#cache.size >= this.#capacity) this.#cache.delete(this.#cache.keys().next().value);
      }
      if (this.#capacity) this.#cache.set(sql, statement);
      return statement;
    }
    get(strings, ...values) { return this.#statement(strings).get(...values); }
    all(strings, ...values) { return this.#statement(strings).all(...values); }
    iterate(strings, ...values) { return this.#statement(strings).iterate(...values); }
    run(strings, ...values) { return this.#statement(strings).run(...values); }
    clear() { this.#cache.clear(); }
    get size() { return this.#cache.size; }
    get capacity() { return this.#capacity; }
    get db() { return this.#db; }
  }
  if (Symbol.dispose) {
    DatabaseSync.prototype[Symbol.dispose] = function () { if (this.isOpen) this.close(); };
    StatementSync.prototype[Symbol.dispose] = StatementSync.prototype.close;
  }
  const constants = { SQLITE_OK: 0, SQLITE_DENY: 1, SQLITE_IGNORE: 2 };
  'CREATE_INDEX CREATE_TABLE CREATE_TEMP_INDEX CREATE_TEMP_TABLE CREATE_TEMP_TRIGGER CREATE_TEMP_VIEW CREATE_TRIGGER CREATE_VIEW DELETE DROP_INDEX DROP_TABLE DROP_TEMP_INDEX DROP_TEMP_TABLE DROP_TEMP_TRIGGER DROP_TEMP_VIEW DROP_TRIGGER DROP_VIEW INSERT PRAGMA READ SELECT TRANSACTION UPDATE ATTACH DETACH ALTER_TABLE REINDEX ANALYZE CREATE_VTABLE DROP_VTABLE FUNCTION SAVEPOINT RECURSIVE'.split(' ').forEach((name, index) => { constants['SQLITE_' + name] = index + 1; });
  const backup = async (database, path, options = {}) => {
    const source = databases.get(database);
    if (source === undefined) throw new TypeError('Expected an open database');
    const pages = options.rate ?? 100;
    if (!Number.isInteger(pages) || pages <= 0) throw new RangeError('Backup rate must be positive');
    const id = call('sqlite.backup.start', source, String(path), options.source ?? 'main', options.target ?? 'main');
    let deadline = performance.now() + 30000, remaining;
    try {
      while (true) {
        const state = call('sqlite.backup.step', id, pages);
        options.progress?.({ totalPages: state.totalPages, remainingPages: state.remainingPages });
        if (state.done) return state.totalPages;
        // Only a backup that a lock stops for 30 seconds fails.
        if (state.remainingPages !== remaining) { remaining = state.remainingPages; deadline = performance.now() + 30000; }
        else if (performance.now() > deadline) throw new Error('SQLite backup timed out');
        await new Promise(resolve => setTimeout(resolve, 4));
      }
    } finally { call('sqlite.backup.finish', id); }
  };
  return Object.freeze({ DatabaseSync, StatementSync, Database: DatabaseSync, Statement: StatementSync, backup, constants: Object.freeze(constants) });
};
