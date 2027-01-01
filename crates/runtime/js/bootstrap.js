'use strict';
(() => {
  const internal = globalThis.__omappInternal;
  const native = globalThis.__omappNative, clock = globalThis.__omappNow, codec = globalThis.__omappEncoding, apply = Reflect.apply;
  const [role, nodeRole] = globalThis.__omappRole, disabled = new Set(globalThis.__omappDisabled);
  delete globalThis.__omappNative;
  delete globalThis.__omappEncoding;
  delete globalThis.__omappRole;
  delete globalThis.__omappDisabled;
  const feature = name => {
    const fail = () => { throw new Error(`The ${name} feature is disabled. Add "${name}" to "features" in package.json`); };
    const stub = new Proxy(function() {}, { get: (_, key) => typeof key === 'symbol' || key === 'then' ? undefined : stub, apply: fail, construct: fail });
    return stub;
  };
  const stringify = JSON.stringify.bind(JSON), parse = JSON.parse.bind(JSON);
  const pack = value => {
    const buffers = [];
    const json = stringify(value, function(key, value) {
      const original = this[key];
      if (original instanceof ArrayBuffer || ArrayBuffer.isView(original)) {
        const index = buffers.length;
        buffers.push(original instanceof ArrayBuffer ? new Uint8Array(original) : new Uint8Array(original.buffer, original.byteOffset, original.byteLength));
        return { $omappBytes: index };
      }
      return value;
    });
    return { json, buffers };
  };
  const nested = (value, depth) => {
    if (value === null || typeof value !== 'object') return false;
    if (depth > 32 || value instanceof ArrayBuffer || ArrayBuffer.isView(value)) return true;
    // Avoid for-in on arrays: it allocates string keys for every index.
    if (Array.isArray(value)) { for (let i = 0; i < value.length; i++) if (nested(value[i], depth + 1)) return true; return false; }
    for (const key in value) if (nested(value[key], depth + 1)) return true;
    return false;
  };
  // A replacer makes JSON.stringify slow. Pack only arguments with bytes.
  const send = ([op, ...args]) => {
    for (let i = 0; i < args.length; i++) {
      const arg = args[i];
      if (arg === null || typeof arg !== 'object' || arg instanceof ArrayBuffer || ArrayBuffer.isView(arg) && !(arg instanceof DataView)) continue;
      if (!nested(args, 0)) return native(0, op, stringify(args));
      const request = pack(args);
      return native(0, op, request.json, request.buffers);
    }
    return native(op, ...args);
  };
  const flat = (a, b, c) => (typeof a !== 'object' || a === null) && (typeof b !== 'object' || b === null) && (typeof c !== 'object' || c === null);
  const add = (list, value) => { list[list.length] = value; };
  // The arguments are the operation and its values. LightJS makes no arguments object for a function of this form, see
  // `native` in prelude.js.
  const call = function() {
    const count = arguments.length;
    let value;
    if (count === 4 && flat(arguments[1], arguments[2], arguments[3])) value = native(arguments[0], arguments[1], arguments[2], arguments[3]);
    else if (count === 1) value = native(arguments[0]);
    else if (count === 3 && flat(arguments[1], arguments[2])) value = native(arguments[0], arguments[1], arguments[2]);
    else if (count === 2 && flat(arguments[1])) value = native(arguments[0], arguments[1]);
    else {
      const args = [];
      for (let i = 0; i < count; i++) add(args, arguments[i]);
      value = send(args);
    }
    return value;
  };
  Object.defineProperty(internal, '__omappBridgeDeliver', { value: (...message) => { internal.__omappBridgeReceive(...message); internal.__omappBridgeDrain(); internal.__omappSettle(); } });
  const inspector = globalThis.__omappInspect, { inspect, formatWithOptions } = inspector;
  delete globalThis.__omappInspect;
  const cell = value => typeof value === 'string' ? inspect(value) : inspect(value, { depth: 0, breakLength: Infinity });
  // `output` gets the level and the text of each line, and `clear` clears the screen. A console has its own groups,
  // counts and timers.
  const makeConsole = (output, clear) => {
    let group = '';
    const write = (level, text) => { output(level, group ? text.replace(/^/gm, group) : text); };
    const print = level => (...args) => write(level, formatWithOptions({}, ...args));
    const counts = new Map(), clocks = new Map();
    const elapsed = label => { const ms = performance.now() - clocks.get(label); return `${label}: ${ms >= 1000 ? (ms / 1000).toFixed(3) + 's' : ms.toFixed(3) + 'ms'}`; };
    const missing = (label, method) => { if (clocks.has(label)) return false; write('warn', `No such label '${label}' for console.${method}()`); return true; };
    const methods = {
      log: print('log'), info: print('info'), warn: print('warn'), error: print('error'), debug: print('debug'),
      trace: (...args) => {
        const stack = String(new Error().stack ?? '').split('\n');
        write('error', `Trace${args.length ? ': ' + formatWithOptions({}, ...args) : ''}\n${stack.slice(2).join('\n')}`);
      },
      dir: (value, options) => write('log', inspect(value, options)), dirxml: print('log'),
      assert: (condition, ...data) => { if (condition) return; if (typeof data[0] === 'string') data[0] = 'Assertion failed: ' + data[0]; else data.unshift('Assertion failed'); write('error', formatWithOptions({}, ...data)); },
      // As in Node.js, labels are strings, so `1` and '1' are one label.
      count: (label = 'default') => { label = `${label}`; const count = (counts.get(label) ?? 0) + 1; counts.set(label, count); write('info', `${label}: ${count}`); },
      countReset: (label = 'default') => { counts.delete(`${label}`); },
      time: (label = 'default') => { label = `${label}`; if (clocks.has(label)) write('warn', `Label '${label}' already exists for console.time()`); else clocks.set(label, performance.now()); },
      timeLog: (label = 'default', ...data) => { label = `${label}`; if (!missing(label, 'timeLog')) write('info', elapsed(label) + (data.length ? ' ' + formatWithOptions({}, ...data) : '')); },
      timeEnd: (label = 'default') => { label = `${label}`; if (!missing(label, 'timeEnd')) { write('info', elapsed(label)); clocks.delete(label); } },
      group: (...label) => { if (label.length) print('log')(...label); group += '  '; },
      groupCollapsed: (...label) => { if (label.length) print('log')(...label); group += '  '; },
      groupEnd: () => { group = group.slice(2); },
      clear,
      table(data, columns) {
        if (data === null || typeof data !== 'object') return print('log')(data);
        const keys = [], rows = [], map = data instanceof Map;
        let values = false, index = '(index)';
        // As in Node.js, a Map or a Set is a list of its entries, and values stay whole.
        if (map || data instanceof Set) {
          index = '(iteration index)'; values = true;
          if (map) keys.push('Key');
          for (const entry of data) rows.push(map ? { [index]: String(rows.length), Key: cell(entry[0]), Values: cell(entry[1]) } : { [index]: String(rows.length), Values: cell(entry) });
        } else for (const [name, value] of Object.entries(data)) {
          const row = { [index]: name };
          if (value !== null && typeof value === 'object') for (const key of columns ?? Object.keys(value)) { if (!keys.includes(key)) keys.push(key); if (key in value) row[key] = cell(value[key]); }
          else { row.Values = cell(value); values = true; }
          rows.push(row);
        }
        const header = [index, ...keys, ...(values ? ['Values'] : [])];
        const widths = header.map(name => Math.max(name.length, ...rows.map(row => (row[name] ?? '').length)) + 2);
        const line = (left, middle, right) => left + widths.map(width => '─'.repeat(width)).join(middle) + right;
        const cells = list => '│' + list.map((text, i) => ' ' + text.padEnd(widths[i] - 1)).join('│') + '│';
        write('log', [line('┌', '┬', '┐'), cells(header), line('├', '┼', '┤'), ...rows.map(row => cells(header.map(name => row[name] ?? ''))), line('└', '┴', '┘')].join('\n'));
      },
    };
    // As in Chrome and Node.js, methods have their names, and their lengths are 0.
    for (const [name, fn] of Object.entries(methods)) Object.defineProperties(fn, { name: { value: name }, length: { value: 0 } });
    return methods;
  };
  // As in Node.js, a Console writes `warn`, `error`, `trace` and failed asserts to `stderr`, and the rest to `stdout`.
  // Its methods are on the prototype, and each instance has them bound, so they can be passed around.
  const consoleState = Symbol('console'), consoleNames = ['log', 'info', 'debug', 'warn', 'error', 'dir', 'time', 'timeEnd', 'timeLog', 'trace', 'assert', 'clear', 'count', 'countReset', 'group', 'groupEnd', 'table', 'dirxml', 'groupCollapsed'];
  // As in Node.js, clear() clears a terminal only.
  const clearTerminal = stream => () => { if (stream.isTTY && globalThis.process?.env.TERM !== 'dumb') stream.write('\x1b[1;1H\x1b[0J'); };
  class Console {
    constructor(stdout, stderr) {
      if (typeof stdout?.write !== 'function') ({ stdout, stderr } = stdout ?? {});
      if (typeof stdout?.write !== 'function') throw Object.assign(new TypeError('The "stdout" argument must be a writable stream'), { code: 'ERR_CONSOLE_WRITABLE_STREAM' });
      stderr ??= stdout;
      Object.defineProperty(this, consoleState, { value: makeConsole((level, text) => (level === 'warn' || level === 'error' ? stderr : stdout).write(text + '\n'), clearTerminal(stdout)) });
      for (const name of consoleNames) this[name] = this[name].bind(this);
    }
  }
  for (const name of consoleNames) Object.defineProperty(Console.prototype, name, { configurable: true, writable: true, value: { [name](...args) { return this[consoleState][name](...args); } }[name] });
  // Chrome and Node.js have these for the inspector. Without one they do nothing.
  const profiler = { profile() {}, profileEnd() {}, timeStamp() {} }, logLine = (level, text) => workerLog ? workerLog(level, text) : call('log', text, level);
  let workerLog = null;
  const clearConsole = role === 'main' ? () => { if (globalThis.process) clearTerminal(process.stdout)(); } : () => {};
  // As in Node.js and Chrome, apps and loggers can replace the methods.
  // As in Chrome and Node.js, the console has an empty object as prototype and the tag `console`. Only Node.js has
  // `Console`. A context console has no `context()` and `createTask()`, as in Chrome.
  const contextConsole = Object.defineProperty(Object.assign(Object.create({}), makeConsole(logLine, clearConsole), profiler, {
    context(name) { return Object.assign(makeConsole(logLine, clearConsole), profiler); },
    createTask(name) { if (typeof name !== 'string' || !name) throw new Error('First argument must be a non-empty string.'); return { run: fn => fn() }; },
  }, nodeRole ? { Console } : {}), Symbol.toStringTag, { value: 'console', configurable: true });
  Object.defineProperty(globalThis, 'console', { value: contextConsole, writable: true, configurable: true });
  // Keep timer deadlines immutable and monotonic. Refresh and intervals create new objects. Only the object
  // in timers is live. A fired Timeout keeps its data in spent, so refresh() starts it again, as in Node.
  // AsyncLocalStorage turns this on. Then timers, immediates and ticks run in the async context they were made in, as
  // the engine runs promise reactions and await.
  let tracked = false;
  const currentContext = () => tracked ? codec.asyncContext() : undefined;
  const inContext = (context, fn, self, args) => {
    if (!tracked) return apply(fn, self, args);
    const saved = codec.asyncContext();
    codec.setAsyncContext(context);
    try { return apply(fn, self, args); } finally { codec.setAsyncContext(saved); }
  };
  const timers = new Map(), heap = [], spent = new WeakMap();
  let timerID = 0, refs = 0, nesting = 0, limit = 0;
  const before = (a, b) => a.at < b.at || (a.at === b.at && a.id < b.id);
  const pop = () => {
    const top = heap[0], last = heap.pop();
    if (heap.length) {
      let i = 0;
      for (let child = 1; child < heap.length; child = 2 * i + 1) {
        if (child + 1 < heap.length && before(heap[child + 1], heap[child])) child++;
        if (!before(heap[child], last)) break;
        heap[i] = heap[child]; i = child;
      }
      heap[i] = last;
    }
    return top;
  };
  const compact = () => { if (heap.length > 64 && heap.length > 2 * timers.size) { heap.length = 0; for (const timer of [...timers.values()].sort((a, b) => a.at - b.at || a.id - b.id)) heap.push(timer); } };
  const schedule = timer => {
    timers.set(timer.id, timer);
    let i = heap.push(timer) - 1;
    while (i > 0) { const parent = (i - 1) >> 1; if (!before(timer, heap[parent])) break; heap[i] = heap[parent]; i = parent; }
    heap[i] = timer;
    compact();
  };
  const earliest = () => { while (heap.length && timers.get(heap[0].id) !== heap[0]) pop(); return heap.length ? heap[0].at : Infinity; };
  const remove = id => { const timer = timers.get(id); if (!timer) return; timers.delete(id); if (timer.ref) refs--; compact(); };
  // As in Node.js, a Timeout has the public `_onTimeout`, `_timerArgs`, `_idleTimeout`, `_repeat` and `_destroyed`
  // fields, and the loop reads them when the timer fires.
  class Timeout {
    #id;
    constructor(id, fn, delay, args, interval) { this.#id = id; Object.assign(this, { _idleTimeout: delay, _idleStart: clock(), _onTimeout: fn, _timerArgs: args.length ? args : undefined, _repeat: interval ? delay : null, _destroyed: false }); }
    ref() { if (!(#id in this)) return this; const timer = timers.get(this.#id) ?? spent.get(this); if (timer && !timer.ref) { timer.ref = true; if (timers.has(this.#id)) refs++; } return this; }
    unref() { if (!(#id in this)) return this; const timer = timers.get(this.#id) ?? spent.get(this); if (timer?.ref) { timer.ref = false; if (timers.has(this.#id)) refs--; } return this; }
    hasRef() { return (timers.get(this.#id) ?? spent.get(this))?.ref ?? false; }
    refresh() {
      let timer = timers.get(this.#id);
      if (!timer && (timer = spent.get(this))) { spent.delete(this); if (timer.ref) refs++; this._destroyed = false; }
      if (timer) { this._idleStart = clock(); schedule({ ...timer, at: this._idleStart + timer.delay }); }
      return this;
    }
    close() { clearTimeout(this); return this; }
    [Symbol.toPrimitive]() { return this.#id; }
    [Symbol.dispose]() { clearTimeout(this); }
  }
  // Node.js warns once for a NaN or negative delay, and each time for one that is too long.
  const delayWarned = new Set();
  const warnDelay = (delay, name, text) => { if (name === 'TimeoutOverflowWarning' || !delayWarned.has(name)) { delayWarned.add(name); process.emitWarning(`${delay} ${text}\nTimeout duration was set to 1.`, name); } };
  const start = (fn, delay, args, interval) => {
    if (nodeRole) callable(fn, 'callback');
    // As in Chrome, a handler that is not a function is code. It throws an EvalError without jsExecute.
    else if (typeof fn !== 'function') { const code = String(fn); fn = () => (0, eval)(code); }
    const id = ++timerID;
    delay = Number(delay);
    if (nodeRole && !(delay >= 1 && delay <= 2147483647)) {
      if (delay > 2147483647) warnDelay(delay, 'TimeoutOverflowWarning', 'does not fit into a 32-bit signed integer.');
      else if (delay < 0) warnDelay(delay, 'TimeoutNegativeWarning', 'is a negative number.');
      else if (Number.isNaN(delay)) warnDelay(delay, 'TimeoutNaNWarning', 'is not a number.');
      delay = 1;
    }
    delay = delay >= 0 && delay <= 2147483647 ? delay : delay > 0 ? 1 : 0;
    if (!nodeRole && nesting > 5 && delay < 4) delay = 4;
    refs++;
    const handle = nodeRole ? new Timeout(id, fn, delay, args, interval) : undefined;
    // Node.js truncates the delay, so timers of 1 and 1.8 ms fire in the order they were made.
    const after = nodeRole ? Math.trunc(delay) : delay;
    schedule({ id, fn, args, delay: after, at: clock() + after, ref: true, level: nesting + 1, interval: interval ? Math.max(1, after) : 0, handle, context: currentContext() });
    return handle ?? id;
  };
  const clear = id => { if (id instanceof Timeout) { spent.delete(id); if (!id._destroyed) Object.assign(id, { _onTimeout: null, _idleTimeout: -1, _destroyed: true }); } remove(+id); };
  // Methods of an object literal get the names of Chrome and Node.js, and are no constructors.
  Object.assign(globalThis, {
    setTimeout(handler, delay = 0, ...args) { if (!arguments.length && !nodeRole) throw new TypeError("Failed to execute 'setTimeout' on 'Window': 1 argument required, but only 0 present."); return start(handler, delay, args, false); },
    clearTimeout(id = undefined) { clear(id); },
    setInterval(handler, delay = 0, ...args) { if (!arguments.length && !nodeRole) throw new TypeError("Failed to execute 'setInterval' on 'Window': 1 argument required, but only 0 present."); return start(handler, delay, args, true); },
    clearInterval(id = undefined) { clear(id); },
  });
  if (nodeRole) for (const [fn, length] of [[setTimeout, 2], [clearTimeout, 1], [setInterval, 2], [clearInterval, 1]]) Object.defineProperty(fn, 'length', { value: length });
  const task = fn => { refs++; schedule({ id: ++timerID, fn, args: [], delay: 0, at: clock(), ref: true, level: 0, interval: 0 }); };
  const resolved = Promise.resolve();
  globalThis.queueMicrotask = { queueMicrotask(callback) {
    if (typeof callback !== 'function') throw new TypeError('The "callback" argument must be of type function');
    resolved.then(() => { try { callback(); } catch (error) { try { fail(error); } catch (error) { moduleErrors.push(error); } } });
  } }.queueMicrotask;
  // `held` counts the immediates that keep the loop alive. Only a headless script or a Node.js worker ends, so only
  // they stop at the start of a loop turn with nothing alive, as libuv does, and skip unref()ed immediates.
  const ticks = [], immediates = new Map();
  let held = 0, ending = false;
  class Immediate {
    #ref = true;
    constructor(fn, args) { Object.assign(this, { _onImmediate: fn, _argv: args.length ? args : undefined, _destroyed: false }); }
    ref() { if (#ref in this && !this.#ref) { this.#ref = true; if (!this._destroyed) held++; } return this; }
    unref() { if (#ref in this && this.#ref) { this.#ref = false; if (!this._destroyed) held--; } return this; }
    hasRef() { return #ref in this && this.#ref; }
    [Symbol.dispose]() { clearImmediate(this); }
  }
  // True after a wake that brought storage events or channel messages.
  let phase = 0, now = 0, checks = [], checked = 0, woken = false;
  // An error that `fail` throws on must not be reported again by an outer catch.
  let rethrown;
  const fail = error => { if (!uncaught(error)) { if (role === 'main') throw rethrown = error; console.error(error); } };
  const runTicks = () => {
    for (let i = 0; i < ticks.length; i++) { const [fn, args, context] = ticks[i]; try { inContext(context, fn, undefined, args); } catch (error) { ticks.splice(0, i + 1); i = -1; fail(error); } }
    ticks.length = 0;
  };
  // As Node.js does after each callback: ticks, then microtasks, until both are empty.
  const settle = internal.__omappSettle = () => { do { runTicks(); codec.drain(); } while (ticks.length); };
  // Each I/O event is a callback of its own: a listener that throws must not lose the other events.
  // `context` gives the async context of the resource of an event, as in Node. `each.context()` is the one to keep
  // when a resource is made.
  const each = (events, handle, context) => { for (let i = 0; i < events.length; i++) { try { if (tracked && context) inContext(context(events[i]), handle, undefined, [events[i]]); else handle(events[i]); } catch (error) { fail(error); } settle(); } };
  each.context = currentContext;
  const pollWeb = globalThis.__omappWeb(call, codec, nodeRole, each);
  delete globalThis.__omappWeb;
  const download = globalThis.fetch;
  // A module worker tells the modules that did not load from the errors of its module.
  const importFailures = internal.__omappImportFailures = new WeakSet();
  // The loader of the modules on disk, which Node.js contexts have with the jsExecute feature.
  let diskModules;
  const moduleLoader = globalThis.__omappModuleLoader = (url, resolve, reject) => {
    const failed = error => { if (Object(error) === error) importFailures.add(error); reject(error); };
    if (diskModules && /^(?:file|node):/.test(url)) { try { resolve(diskModules().toModule(url)); } catch (error) { failed(error); } return; }
    try { call('web.import', url); } catch (error) { return failed(new TypeError(error.message)); }
    download(url).then(response => response.ok ? response.text() : Promise.reject(new TypeError(`Cannot import ${url}: HTTP ${response.status}`))).then(resolve, failed);
  };
  globalThis.__omappPlatform(call, nodeRole, codec, fn => { held++; immediates.set({}, [fn, []]); }, role !== 'main');
  delete globalThis.__omappPlatform;
  let modulesPending = 0;
  const moduleErrors = [];
  internal.__omappTrackModule = promise => {
    modulesPending++;
    promise.then(() => { modulesPending--; }, error => { modulesPending--; moduleErrors.push(error); });
  };
  let children, servers, node, pty, browsers, net, nativeShell, uncaught = () => false;
  const workers = globalThis.__omappWorkers(call, nodeRole, task, fail, each, pollWeb.blobs, value => native('web.buffer.take', value), !disabled.has('jsExecute'), pollWeb.eventState, codec.errorPlace, codec.clonePlain);
  // As in Node.js, the console of a worker writes to its process.stdout and process.stderr, which go to the parent.
  if (workers.node) workerLog = (level, text) => globalThis.process[level === 'warn' || level === 'error' ? 'stderr' : 'stdout'].write(text + '\n');
  delete globalThis.__omappWorkers;
  const indexedDBPoll = globalThis.__omappIndexedDB(call, task, pollWeb.eventState, pollWeb.parents);
  delete globalThis.__omappIndexedDB;
  const storagePoll = globalThis.__omappBrowserEnvironment(call, each, pollWeb.eventState, !nodeRole && workers.api.isMainThread);
  delete globalThis.__omappBrowserEnvironment;
  // A terminal session is a terminal with its program. A preload script creates it, and a `<terminal>` element of
  // the page shows it. The page and the preload script each have their own object for a session, and the
  // bridge sends a session as its ID.
  const sessions = new Map();
  let adopted = 0, sessionId, terminalFile;
  const terminalBytes = data => typeof data === 'string' ? data : new Uint8Array(ArrayBuffer.isView(data) ? data.buffer.slice(data.byteOffset, data.byteOffset + data.byteLength) : data);
  const terminalProgram = (command, options) => [command === null || command === undefined ? null : Array.isArray(command) ? command.map(String) : String(command), { cwd: options?.cwd === undefined ? undefined : String(options.cwd), env: options?.env && Object.fromEntries(Object.entries(options.env).map(([key, value]) => [key, value ?? null])), scrollback: options?.scrollback === undefined ? undefined : Number(options.scrollback), files: typeof options?.readImageFile === 'function', options: Object.fromEntries(['scrollbackLines', 'scrollOnInput', 'deviceAttributes', 'wordSeparators', 'inlineImages'].filter(name => options?.[name] !== undefined).map(name => [name, options[name]])) }];
  // The events that the page gets now. Events that a listener causes come after them.
  let terminalQueue = null;
  const terminalDeliver = events => {
    if (!events?.length) return;
    if (terminalQueue) return void terminalQueue.push(...events);
    terminalQueue = events;
    for (let i = 0; i < events.length; i++) try { terminalEvent(events[i]); } catch (error) { fail(error); }
    terminalQueue = null;
  };
  // Runs an operation that can cause events, and gives them to the listeners before it returns.
  const terminalCall = (op, id, ...args) => {
    const result = call(`terminal.${op}`, id, ...args);
    if (op === 'write') return terminalDeliver(result);
    terminalDeliver(call('terminal.events', id));
    return result;
  };
  const terminalStyle = ([start, end, flags, foreground, background, underlineColor]) => {
    const color = value => value ? value & 0xffffff : null;
    return { start, end, bold: !!(flags & 1), italic: !!(flags & 2), dim: !!(flags & 4), blink: !!(flags & 8), inverse: !!(flags & 16), invisible: !!(flags & 32), strikethrough: !!(flags & 64), overline: !!(flags & 128), underline: ['none', 'single', 'double', 'curly', 'dotted', 'dashed'][flags >> 8 & 7], foreground: color(foreground), background: color(background), underlineColor: color(underlineColor) };
  };
  class Session extends EventTarget {
    #id;
    // The start of the last match of `find`, and its search.
    #found = null;
    // The rows of the last `find`, which the next one takes when the text did not change.
    #rows = null;
    // The last `info` without the process, and the version of the session that it is of.
    #state = null;
    #version = -1;
    #compose = null;
    #reader = null;
    // 0 for a closed session.
    static { sessionId = value => typeof value === 'object' && value !== null && #id in value ? sessions.get(value.#id) === value ? value.#id : 0 : undefined; terminalFile = (session, ...file) => session.#file(...file); }
    // The native side rejects a new session in a page. Only `adopt` makes the object of a session that exists.
    constructor(options = {}) { super(); this.#id = adopted || call('terminal.create', !!options?.manual, ...terminalProgram(options?.command, options)); if (!adopted && typeof options?.readImageFile === 'function') this.#reader = options.readImageFile; adopted = 0; sessions.set(this.#id, this); }
    #info(process = false) {
      if (process) return call('terminal.info', this.#id, true);
      const version = call('terminal.version', this.#id);
      if (version !== this.#version) this.#state = call('terminal.info', this.#id, false), this.#version = version;
      return this.#state;
    }
    #control(op, value = 0) { terminalCall('control', this.#id, op, value); }
    // The element can have a new layout that no frame drew yet.
    #measure() { internal.__omappTerminalLayout?.(this); return call('terminal.measure', this.#id); }
    #option(name, ...value) { return call('terminal.option', this.#id, name, ...value); }
    get closed() { return !sessionId(this); }
    get cols() { return this.#info().cols; }
    get rows() { return this.#info().rows; }
    get availableCols() { return this.#measure()[0][0]; }
    get availableRows() { return this.#measure()[0][1]; }
    get cellSize() { const [width, height] = this.#measure()[1]; return { width, height }; }
    setGridLimit(cols = 0, rows = 0) { terminalCall('limit', this.#id, cols, rows); }
    resize(cols, rows) {
      if (cols === undefined && rows === undefined) internal.__omappTerminalLayout?.(this);
      else if (!(cols >= 1 && rows >= 1)) throw new RangeError('Expected a count of columns and rows');
      terminalCall('resize', this.#id, cols ?? 0, rows ?? 0);
    }
    get scrollRow() { return this.#info().offset; }
    get totalRows() { return this.#info().total; }
    get modes() {
      const { modes: [bits, kittyKeyboard], cursor } = this.#info(), on = bit => !!(bits >> bit & 1);
      return {
        applicationCursor: on(0), applicationKeypad: on(1), bracketedPaste: on(2), focusReporting: on(3), insert: on(4), origin: on(5), wraparound: on(6), reverseWraparound: on(7), synchronizedOutput: on(8), alternateScroll: on(9), colorSchemeReporting: on(10),
        mouseTracking: on(14) ? 'any' : on(13) ? 'drag' : on(12) ? 'vt200' : on(11) ? 'x10' : 'none',
        mouseEncoding: on(18) ? 'sgr-pixels' : on(17) ? 'sgr' : on(16) ? 'urxvt' : on(15) ? 'utf8' : 'default',
        cursorVisible: cursor[2], kittyKeyboard,
      };
    }
    get deviceAttributes() { return this.#option('deviceAttributes'); }
    set deviceAttributes(value) { this.#option('deviceAttributes', value); }
    get scrollbackLines() { return this.#option('scrollbackLines'); }
    set scrollbackLines(value) { this.#option('scrollbackLines', value); }
    get scrollOnInput() { return this.#option('scrollOnInput'); }
    set scrollOnInput(value) { this.#option('scrollOnInput', !!value); }
    get wordSeparators() { return this.#option('wordSeparators'); }
    set wordSeparators(value) { this.#option('wordSeparators', value); }
    get inlineImages() { return this.#option('inlineImages'); }
    set inlineImages(value) { this.#option('inlineImages', !!value); terminalDeliver(call('terminal.events', this.#id)); }
    get readImageFile() { return this.#reader; }
    set readImageFile(value) {
      if (value !== null && value !== undefined && typeof value !== 'function') throw new TypeError('readImageFile must be a function or null');
      this.#reader = value ?? null;
      terminalCall('files', this.#id, !!value);
    }
    // The program names an image file, and its output waits for the answer of the app: 5 s at most.
    #file(id, medium, path, offset, length) {
      const abort = new AbortController(), stop = () => answer(null);
      const answer = value => {
        clearTimeout(timer);
        this.removeEventListener('close', stop);
        if (done) return;
        done = true;
        if (value === null) abort.abort();
        if (this.closed) return;
        try { terminalCall('file', this.#id, id, value === true ? true : value === null || value === undefined || value === false ? null : terminalBytes(value)); }
        catch (error) { terminalCall('file', this.#id, id, null); fail(error); }
      };
      let done = false;
      const timer = setTimeout(stop, 5000);
      this.addEventListener('close', stop);
      try {
        const value = this.#reader?.({ medium, path, offset, length: length || undefined, signal: abort.signal });
        if (typeof value?.then === 'function') value.then(answer, stop);
        else answer(value);
      } catch { stop(); }
    }
    readRows(start = 0, end = Infinity, { styles = false, screen = 'active' } = {}) {
      const row = value => Math.max(-0x7fffffff, Math.min(0x7fffffff, Math.trunc(value) || 0));
      const json = call('terminal.read', this.#id, screen === 'normal', row(start), row(end), !!styles);
      if (json === null) throw new Error('The normal screen is unavailable');
      return JSON.parse(json).map(([text, length, wrapped, columns, runs]) => ({ text, length, wrapped: !!wrapped, columns: columns || null, ...runs && { styles: runs.map(terminalStyle) } }));
    }
    serialize({ scrollback = 0x7fffffff } = {}) {
      const text = call('terminal.serialize', this.#id, Math.max(0, Math.min(0x7fffffff, scrollback)));
      if (text === null) throw new Error('The terminal is unavailable');
      return text;
    }
    linkAt(x, row) {
      const link = x >= 0 && row >= 0 && call('terminal.link', this.#id, x, row);
      return link ? { url: link[0], start: { x: link[1], y: link[2] }, end: { x: link[3], y: link[4] } } : null;
    }
    track(row) {
      const id = row >= 0 ? call('terminal.track', this.#id, row) : 0, session = this;
      const read = end => { const at = session.closed ? -1 : call('terminal.tracked', session.#id, id, end); return at < 0 ? null : at; };
      return id ? { get row() { return read(false); }, dispose() { read(true); } } : null;
    }
    decorate(ranges) {
      const mark = (set, ranges) => call('terminal.mark', this.#id, set, Array.from(ranges, ({ start, end, color, background, underline }) => [start.x, start.y, end.x, end.y, color ?? 0, background ?? 0, underline ?? 0]));
      const set = mark(0, ranges);
      return { update: ranges => { mark(set, ranges); }, dispose: () => { if (!this.closed) mark(set, []); } };
    }
    wheel(rows, { clientX = 0, clientY = 0, shiftKey, ctrlKey, altKey, metaKey } = {}) { terminalCall('wheel', this.#id, rows, !!shiftKey | !!ctrlKey << 1 | !!altKey << 2 | !!metaKey << 3, clientX, clientY); }
    get cursor() { const [x, y, visible, style] = this.#info().cursor; return { x, y, visible, style: ['block', 'bar', 'block', 'underline'][style] }; }
    get compositionCell() { return this.#compose; }
    set compositionCell(value) { this.#compose = value ? { x: value.x, y: value.y } : null; call('terminal.compose', this.#id, value?.x ?? null, value?.y ?? null); }
    get pid() { return this.#info().pid; }
    get process() { return this.#info(true).process; }
    get cwd() { return this.#info(true).cwd; }
    get title() { return this.#info().title; }
    get programStatus() { return structuredClone(this.#info().status); }
    get alternateScreen() { return this.#info().alternate; }
    get atBottom() { return this.#info().bottom; }
    get selection() {
      const cells = this.#info().selection;
      return cells ? { start: { x: cells[0], y: cells[1] }, end: { x: cells[2], y: cells[3] } } : null;
    }
    get text() { return call('terminal.text', this.#id, false) ?? ''; }
    get selectedText() { return call('terminal.text', this.#id, true) ?? ''; }
    spawn(command = null, options = {}) { return call('terminal.spawn', this.#id, ...terminalProgram(command, options)); }
    kill(signal = 'SIGHUP') { this.#control(7, String(signal)); }
    input(data) { terminalCall('write', this.#id, 0, terminalBytes(data)); }
    paste(text) { terminalCall('write', this.#id, 1, String(text)); }
    output(data, options) { terminalCall('write', this.#id, options?.replay ? 3 : 2, terminalBytes(data)); }
    reset() { this.#control(6); }
    selectAll() { this.#control(4); }
    clearSelection() { this.#control(5); }
    scrollToTop() { this.#control(1); }
    scrollToBottom() { this.#control(2); }
    scrollLines(count) { this.#control(3, Math.trunc(count) || 0); }
    scrollToRow(row) { this.#control(8, Math.max(0, Math.trunc(row) || 0)); }
    scrollToPrompt(count = -1) { this.#control(10, Math.trunc(count) || 0); }
    get prompts() { return JSON.parse(call('terminal.rows', this.#id, false)).prompts; }
    // All matches of a text, from the top of the scrollback.
    findAll(text, { caseSensitive = false, regex = false } = {}) {
      const matches = [];
      if (!(text = String(text))) return matches;
      const pattern = new RegExp(regex ? text : text.replace(/[\\^$.*+?()[\]{}|/]/g, '\\$&'), caseSensitive ? 'g' : 'gi');
      if (this.#rows?.revision !== this.#info().revision) this.#rows = JSON.parse(call('terminal.rows', this.#id, true));
      const { cols, lines } = this.#rows;
      for (const [row, line, cells] of lines) for (const match of line.matchAll(pattern)) {
        if (!match[0]) continue;
        const at = index => { const cell = cells ? cells[index] : index; return { x: cell % cols, y: row + Math.floor(cell / cols) }; };
        matches.push({ start: at(match.index), end: at(match.index + match[0].length - 1) });
      }
      return matches;
    }
    // Selects the next match after the last one, or the one before it with `backwards`, and scrolls to it.
    find(text, { caseSensitive = false, regex = false, backwards = false } = {}) {
      text = String(text);
      const search = `${+!!caseSensitive}${+!!regex}${text}`, last = this.#found;
      this.#found = null;
      const matches = this.findAll(text, { caseSensitive, regex });
      if (!matches.length) { this.#control(5); return null; }
      // A new search can match at the start of the last match, and the same search goes past it.
      const order = match => match.start.y - last.y || match.start.x - last.x, same = last?.search === search;
      let index = !last ? (backwards ? matches.length - 1 : 0) : backwards ? matches.findLastIndex(match => order(match) < 0 || (!same && order(match) === 0)) : matches.findIndex(match => order(match) > 0 || (!same && order(match) === 0));
      if (index < 0) index = backwards ? matches.length - 1 : 0;
      const { start, end } = matches[index];
      terminalCall('select', this.#id, start.x, start.y, end.x, end.y);
      this.#found = { ...start, search };
      return { start, end, index, count: matches.length };
    }
    close() { if (!sessionId(this)) return; sessions.delete(this.#id); call('terminal.close', this.#id); this.dispatchEvent(new Event('close')); }
  }
  const adopt = id => sessions.get(id) ?? (call('terminal.open', id) ? (adopted = id, new Session()) : null);
  const terminalEvents = { title: 'titlechange', cwd: 'cwdchange', status: 'statuschange' };
  const terminalEvent = ([id, kind, ...values]) => {
    const session = sessions.get(id);
    if (!session) return;
    if (kind === 'close') sessions.delete(id);
    if (kind === 'file') return terminalFile(session, ...values);
    session.dispatchEvent(Object.assign(new Event(terminalEvents[kind] ?? kind), kind === 'exit' ? { exitCode: values[0], signal: values[1] } : kind === 'data' ? { data: values[0], reply: values[1] === true } : kind === 'copy' ? { text: values[0] } : kind === 'link' ? { url: values[0], shiftKey: !!(values[1] & 1), ctrlKey: !!(values[1] & 2), altKey: !!(values[1] & 4), metaKey: !!(values[1] & 8) } : kind === 'error' ? { message: values[0] } : null));
  };
  const terminalPoll = () => {
    if (!sessions.size) return;
    each(terminalQueue = call('terminal.poll'), terminalEvent);
    terminalQueue = null;
  };
  const hooks = { __proto__: null, session: sessionId, adopt, codec: workers.codec, native, context: currentContext, inContext }, bridge = globalThis.__omappBridge(call, role, globalThis.__omappEvents?.EventEmitter, hooks);
  delete globalThis.__omappBridge;
  internal.__omappSyncBridge();
  internal.__omappPending = () => modulesPending > 0 || moduleErrors.length > 0 || (children?.pending() ?? false) || (node?.poll.pending() ?? false) || (pty?.poll.pending() ?? false) || bridge.poll.pending() || workers.pending() || (net?.pending() ?? false);
  const step = () => {
    if (moduleErrors.length) throw moduleErrors.shift();
    if (ticks.length) { runTicks(); return -2; }
    if (phase === 0) {
      if (ending && !internal.__omappAlive()) return -1;
      phase = 1; now = clock(); limit = timerID;
    }
    // Defer new timers to the next phase so recursive 0 ms timers cannot starve the loop.
    if (phase === 1 && earliest() <= now && heap[0].id <= limit) {
      const timer = pop(), handle = timer.handle;
      nesting = timer.level;
      if (handle) {
        // Node.js reads the fields of the Timeout: code may change them, also in the callback.
        if (typeof handle._onTimeout !== 'function') { remove(timer.id); handle._destroyed = true; return -2; }
        try { inContext(timer.context, handle._onTimeout, handle, handle._timerArgs ?? []); } catch (error) { fail(error); } finally { nesting = 0; }
        if (timers.get(timer.id) === timer) {
          // As in Node.js, the next run counts from the start of the timer phase, so a slow callback adds no drift.
          if (handle._repeat && handle._idleTimeout !== -1 && typeof handle._onTimeout === 'function') { const delay = Math.max(1, Math.trunc(handle._idleTimeout = handle._repeat)); handle._idleStart = now; schedule({ ...timer, delay, interval: delay, level: timer.level + 1, at: now + delay }); }
          else { remove(timer.id); spent.set(handle, timer); handle._destroyed = true; }
        }
        runTicks();
        return -2;
      }
      if (timer.interval) { const interval = timer.level > 5 && timer.interval < 4 ? 4 : timer.interval; schedule({ ...timer, interval, level: timer.level + 1, at: clock() + interval }); }
      else remove(timer.id);
      // Like Chrome, a page callback gets the window as `this`.
      try { inContext(timer.context, timer.fn, globalThis, timer.args); } catch (error) { fail(error); } finally { nesting = 0; }
      runTicks();
      return -2;
    }
    if (phase === 1) {
      phase = 2;
      try {
        internal.__omappDomSweep?.();
        internal.__omappDecoded?.();
        internal.__omappGPUPoll?.();
        internal.__omappMediaPoll?.();
        terminalPoll();
        bridge.poll();
        pollWeb();
        children?.poll();
        servers?.poll();
        node?.poll();
        pty?.poll();
        browsers?.poll();
        workers.poll(woken);
        storagePoll(woken);
        indexedDBPoll(woken);
        woken = false;
        net?.poll();
        nativeShell?.poll?.();
      } catch (error) { if (error === rethrown) throw error; fail(error); }
      runTicks();
      checks = [...immediates.keys()]; checked = 0;
      return -2;
    }
    while (checked < checks.length) {
      const immediate = checks[checked++], entry = immediates.get(immediate);
      if (!entry) continue;
      immediates.delete(immediate);
      const [fn, args, context] = entry;
      if (!(immediate instanceof Immediate)) held--;
      else { if (immediate.hasRef()) held--; immediate._destroyed = true; }
      try { inContext(context, fn, immediate, args); } catch (error) { fail(error); }
      runTicks();
      return -2;
    }
    phase = 0;
    const delay = internal.__omappDelay(true);
    if (!delay || !internal.__omappIdle) return delay;
    // Run one idle task, then poll for new work before offering more time.
    if (internal.__omappIdle(delay)) return -2;
    return internal.__omappIdle ? 0 : internal.__omappDelay(true);
  };
  // Yield -2 after about 1 ms, so Rust can see a waiting frame or input. Check time every 8 tasks to limit clock overhead.
  // `afterTask` runs once after the microtasks of the current task, like the IndexedDB cleanup of the standard.
  let afterTask = null;
  internal.__omappAfterTask = fn => { afterTask = fn; };
  internal.__omappTick = events => {
    if (events) woken = true;
    const start = clock();
    for (let tasks = 1; ; tasks++) {
      const delay = step();
      if (delay === -2) { codec.drain(); if (afterTask !== null) { const fn = afterTask; afterTask = null; fn(); } }
      if (delay !== -2 || (tasks % 8 === 0 && clock() - start > 1)) return delay;
    }
  };
  internal.__omappDelay = (skipIdle = false) => {
    if ((!skipIdle && internal.__omappIdle) || ticks.length || immediates.size || bridge.poll.queued()) return 0;
    const at = earliest(), delay = at === Infinity ? -1 : Math.max(0, at - clock());
    return moduleErrors.length ? (delay < 0 ? 4 : Math.min(4, delay)) : delay;
  };
  internal.__omappAlive = () => {
    return refs > 0 || ticks.length > 0 || held > 0 || pollWeb.pending() || !!servers?.pending() || internal.__omappPending();
  };
  // The engine's own ShadowRealm has no module loader, so a realm is a bare global of this VM.
  if (disabled.has('jsExecute')) delete globalThis.ShadowRealm;
  else {
    const text = error => { try { return String(error?.message ?? error); } catch { return 'Unknown error'; } };
    const realms = new WeakMap();
    globalThis.ShadowRealm = class ShadowRealm {
      constructor() {
        const run = call('web.realm', moduleLoader);
        // The realm makes its own functions and errors, so no object of this global gets into it.
        const make = run('(call => (...args) => { const [ok, value] = call(args); if (ok) return value; throw new TypeError(value); })');
        const primitive = value => { if (typeof value === 'object' && value !== null) throw new TypeError('Only primitives and functions can cross a ShadowRealm'); return typeof value !== 'function'; };
        const out = value => primitive(value) ? value : (...args) => { args = args.map(into); let result; try { result = value(...args); } catch (error) { throw new TypeError(text(error)); } return out(result); };
        const into = value => primitive(value) ? value : make(args => { try { return [true, into(value(...Array.from(args, out)))]; } catch (error) { return [false, text(error)]; } });
        realms.set(this, { run, out });
      }
      evaluate(source) {
        const realm = realms.get(this);
        if (!realm || typeof source !== 'string') throw new TypeError('ShadowRealm.prototype.evaluate needs a realm and a string');
        let value;
        try { value = realm.run(source); } catch (error) { throw new (error?.name === 'SyntaxError' ? SyntaxError : TypeError)(text(error)); }
        return realm.out(value);
      }
      async importValue(specifier, name) {
        const realm = realms.get(this);
        if (!realm || typeof name !== 'string') throw new TypeError('ShadowRealm.prototype.importValue needs a realm and an export name');
        let module;
        try { module = await realm.run('specifier => import(specifier)')(String(specifier)); } catch (error) { throw new TypeError(text(error)); }
        if (!(name in module)) throw new TypeError(`The module has no export '${name}'`);
        return realm.out(module[name]);
      }
    };
  }
  // There is no stdin, so these show a message box of the app. Workers and headless scripts don't get them.
  // Without a message box they warn one time and return the value of a dismissed dialog.
  let dialogWarned = false;
  const dialogFailed = error => {
    if (!dialogWarned) console.warn(`alert(), confirm() and prompt() cannot show a message box: ${error?.message ?? error}`);
    dialogWarned = true;
  };
  const dialogs = ask => {
    if (!workers.api.isMainThread) return;
    const show = (kind, message, value) => { try { return ask(kind, message, value); } catch (error) { dialogFailed(error); return null; } };
    // As in Chrome, `alert()` shows an empty text but `alert(undefined)` shows "undefined", the other undefined
    // arguments are empty texts, and a Symbol throws.
    Object.assign(globalThis, {
      alert(message = undefined) { show('alert', arguments.length ? `${message}` : '', ''); },
      confirm(message = '') { return show('confirm', `${message}`, '') === true; },
      prompt(message = '', value = '') { return show('prompt', `${message}`, `${value}`); },
    });
  };
  const askMain = (...args) => call('dom.open', 'dialog', ...args);
  // A worker has no window. Its own `name` and `close()` stay. Workers of `node:worker_threads` have
  // no `self`, and they keep the web storage of the main process, as in Node.js.
  internal.__omappWorkerScope = node => {
    for (const name of ['document', 'window', 'screen', 'screenX', 'screenY', 'screenLeft', 'screenTop', 'outerWidth', 'outerHeight', 'opener', 'closed', 'focus', 'blur', 'print', 'stop', ...node ? [] : ['localStorage', 'sessionStorage']]) delete globalThis[name];
    if (!node) { globalThis.self = globalThis; internal.__omappWorkerGlobal?.(); }
  };
  // The DOM script is large and few workers use it, so a page worker loads it when it reads one of these names.
  const pageWorker = parts => {
    const names = ['CanvasGradient', 'CanvasPattern', 'DOMMatrix', 'DOMMatrixReadOnly', 'DOMPoint', 'DOMPointReadOnly', 'DOMQuad', 'DOMRect', 'DOMRectReadOnly', 'ElementImage', 'FileList', 'FontFace', 'ImageBitmap', 'ImageBitmapRenderingContext', 'ImageData', 'OffscreenCanvas', 'OffscreenCanvasRenderingContext2D', 'Path2D', 'TextMetrics', 'cancelAnimationFrame', 'createImageBitmap', 'requestAnimationFrame'];
    const define = (name, value) => Object.defineProperty(globalThis, name, { value, writable: true, enumerable: /^[a-z]/.test(name), configurable: true });
    const load = () => {
      // The script gets a copy of the global object, so the worker sees no other names of it.
      const scope = {}, getters = new Set(), { __omappGlobalListeners } = internal;
      for (const [name, property] of Object.entries(Object.getOwnPropertyDescriptors(globalThis))) {
        if (waiting.has(property.get)) getters.add(name);
        else Object.defineProperty(scope, name, 'value' in property ? { value: property.value, writable: true, enumerable: property.enumerable, configurable: true } : { ...property, configurable: true });
      }
      internal.__omappDomWaits = false;
      internal.__omappChunk('omapp:dom')(Object.assign(scope, parts, { __omappInternal: internal }));
      // The worker keeps its own listeners.
      internal.__omappGlobalListeners = __omappGlobalListeners;
      delete internal.__omappGlobalEvent;
      for (const name of getters) define(name, scope[name]);
      return scope;
    };
    let loaded;
    const waiting = new Set();
    internal.__omappDomWaits = true;
    for (const name of names) {
      const { get, set } = Object.getOwnPropertyDescriptor({ get [name]() { return (loaded ??= load())[name]; }, set [name](value) { define(name, value); } }, name);
      waiting.add(get);
      Object.defineProperty(globalThis, name, { get, set, enumerable: /^[a-z]/.test(name), configurable: true });
    }
    internal.__omappReporter(dispatchEvent);
    internal.__omappHandlers(globalThis, ['error', 'languagechange', 'offline', 'online', 'rejectionhandled', 'unhandledrejection']);
    Object.defineProperties(globalThis, {
      isSecureContext: { value: true, enumerable: true, configurable: true },
      origin: { get: () => location.origin, set: value => define('origin', value), enumerable: true, configurable: true },
    });
    for (const [name, { value }] of Object.entries(Object.getOwnPropertyDescriptors(globalThis))) if (/^[A-Z]/.test(name) && typeof value === 'function' && value.name === name && value.prototype && !Object.hasOwn(value.prototype, Symbol.toStringTag)) Object.defineProperty(value.prototype, Symbol.toStringTag, { value: name, configurable: true });
  };
  if (!nodeRole) {
    // As in browsers, a page can't block its thread. Its workers can.
    if (workers.api.isMainThread) Atomics.wait = () => { throw new TypeError('Atomics.wait cannot be called from the current thread.'); };
    dialogs(askMain);
    const parts = {
      __omappDOM: call, __omappScripts: !disabled.has('jsExecute'), __omappRemoteScripts: !disabled.has('httpImport'), __omappEventState: pollWeb.eventState, __omappFiles: workers.codec.files,
      __omappBlobs: pollWeb.blobs, __omappDrain: codec.drain, __omappWatchRef: codec.watchRef, __omappMedia: !disabled.has('media'), __omappTerminal: { session: sessionId, call: terminalCall },
    };
    // `send` dispatches an event to the global object. An exception in an `error` listener must not report itself again.
    internal.__omappReporter = send => {
      let reporting = false;
      const report = internal.__omappReport = (error, above) => {
        if (reporting) return console.error(error);
        reporting = true;
        let message;
        try { message = 'Uncaught ' + error; } catch { message = 'Uncaught exception'; }
        try {
          const [filename, lineno, colno] = codec.errorPlace(error, above), event = new ErrorEvent('error', { cancelable: true, error, message, filename, lineno, colno });
          send(internal.__omappTrusted(event));
          // In a page worker, an error that the worker does not handle goes on to its `Worker` object.
          if (!event.defaultPrevented) { console.error(error); workers.report?.(event); }
        } finally { reporting = false; }
      };
      const scope = workers.api.isMainThread ? 'Window' : 'WorkerGlobalScope';
      globalThis.reportError = { reportError(error) {
        if (!arguments.length) throw new TypeError(`Failed to execute 'reportError' on '${scope}': 1 argument required, but only 0 present.`);
        report(error, globalThis.reportError);
      } }.reportError;
      uncaught = error => (report(error), true);
      return report;
    };
    if (workers.api.isMainThread) Object.assign(globalThis, parts);
    else pageWorker(parts);
    const executed = (id, data) => call('dom.executed', id, stringify(data));
    Object.defineProperty(internal, '__omappExecuted', { value: (id, value, failed) => (failed ? Promise.reject(value) : Promise.resolve(value)).then(value => executed(id, { value: workers.codec.encode(value) })).catch(error => executed(id, { error: String(error?.message ?? error) })) });
    if (!disabled.has('webgpu')) globalThis.__omappGPU = [call, (op, json) => native(0, op, json)];
    else { globalThis.navigator.gpu = feature('webgpu'); globalThis.GPUCanvasContext = feature('webgpu'); }
    return;
  }
  const info = call('info');
  if (info.rustMain) delete hooks.frame;
  info.env.NODE_ENV = info.production ? 'production' : 'development';
  ending = workers.api.isMainThread ? info.node : !!workers.node;
  // As in Node.js, the main process and its Node.js workers have no page globals.
  if (role === 'main' && workers.api.isMainThread || workers.node) for (const name of ['self', 'location', 'history', 'navigation', 'indexedDB', 'Location', 'History', 'Navigation', 'NavigationHistoryEntry', 'IDBFactory', 'IDBDatabase', 'IDBTransaction', 'IDBRequest', 'IDBOpenDBRequest', 'IDBObjectStore', 'IDBIndex', 'IDBCursor', 'IDBCursorWithValue', 'IDBKeyRange', 'IDBRecord', 'IDBVersionChangeEvent', 'DOMStringList']) delete globalThis[name];
  if (info.rustMain && typeof role === 'object' && 'preload' in role) {
    bridge.ipcRenderer.invoke = (channel, ...args) => new Promise(resolve => resolve(bridge.rpc('main', 'rust', channel, [stringify(args)])));
    bridge.ipcRenderer.send = (channel, ...args) => { bridge.rpc('main', 'event', channel, [stringify(args)]); };
    bridge.ipcRenderer.sendSync = (channel, ...args) => bridge.rpc('main', 'sync', channel, [stringify(args)]);
    bridge.ipcRenderer.postMessage = () => { throw new Error('A Rust main takes no ipcRenderer.postMessage()'); };
  }
  globalThis.global = globalThis;
  const callable = (fn, name) => { if (typeof fn !== 'function') throw Object.assign(new TypeError(`The "${name}" argument must be of type function. Received ${fn === null ? 'null' : typeof fn}`), { code: 'ERR_INVALID_ARG_TYPE' }); };
  globalThis.setImmediate = (fn, ...args) => { callable(fn, 'callback'); const immediate = new Immediate(fn, args); immediates.set(immediate, [fn, args, currentContext()]); held++; return immediate; };
  globalThis.clearImmediate = immediate => { if (!immediates.delete(immediate) || !(immediate instanceof Immediate)) return; if (immediate.hasRef()) held--; immediate._destroyed = true; };
  const once = make => { let made; return () => made ??= make(); };
  const { __omappFFI: installFFI, __omappFFINative: ffiNative, __omappSQLite: installSQLite, __omappNodeTest: installTest, __omappNodeStreams: installStreams, __omappChildProcess: installChildren, __omappNodeIO: installIO, __omappNet: installNet, __omappHTTP: installHTTP, __omappHTTPS: installHTTPS, __omappPty: installPty, __omappNodeCompat: installCompat, __omappNodeLoader: installLoader, __omappIsProxy: isProxy } = globalThis;
  for (const name of ['__omappFFI', '__omappFFINative', '__omappSQLite', '__omappNodeTest', '__omappNodeStreams', '__omappChildProcess', '__omappNodeIO', '__omappNet', '__omappHTTP', '__omappHTTPS', '__omappPty', '__omappNodeCompat', '__omappNodeLoader', '__omappIsProxy']) delete globalThis[name];
  const ffi = once(() => installFFI(ffiNative, codec)), sqlite = once(() => installSQLite(call));
  const events = globalThis.__omappEvents;
  delete globalThis.__omappEvents;
  globalThis.__omappEventTargets(pollWeb.listeners);
  delete globalThis.__omappEventTargets;
  servers = globalThis.__omappServe(call, each);
  delete globalThis.__omappServe;
  node = globalThis.__omappNode(call, events.EventEmitter, inspector, info, codec, each);
  delete globalThis.__omappNode;
  node.terminal(() => ({ Socket: netModule().api.Socket, stdin: childProcess().stdin }));
  const stream = once(() => installStreams(events.EventEmitter, node.Buffer, node.string_decoder.StringDecoder, (fn, ...args) => process.nextTick(fn, ...args), inspect, internal.__omappWebStreams));
  const childProcess = once(() => children = installChildren(call, events.EventEmitter, stream(), fail, node.bytes, each, () => compat().wire));
  let ioMade;
  const io = once(() => ioMade = installIO({ call, sync: node.sync, asyncCall: node.asyncCall, output: node.bytes, codes: node.codes, Buffer: node.Buffer, buffer: node.buffer, typeError: node.typeError, rangeError: node.rangeError, stream: stream(), EventEmitter: events.EventEmitter, StringDecoder: node.string_decoder.StringDecoder, webcrypto: internal.__omappNodeCrypto.webcrypto, cryptoKey: internal.__omappNodeCrypto.keyData, importKey: internal.__omappNodeCrypto.importKey, inspect, codec }));
  // Do not initialize crypto through io() just for this check. No KeyObject can exist before crypto loads.
  node.util.types.isKeyObject = value => ioMade !== undefined && ioMade.isKeyObject(value);
  internal.__omappKeyObjects = { is: node.util.types.isKeyObject, encode: value => ioMade.keyWire.encode(value), decode: value => io().keyWire.decode(value), equal: (a, b) => ioMade?.keyWire.equal(a, b) };
  node.util.types.isProxy = value => value !== globalThis && isProxy(value);
  const bytes = globalThis.__omappBytes;
  delete globalThis.__omappBytes;
  const netModule = once(() => net = installNet(call, events.EventEmitter, stream(), node.Buffer, bytes, each, io));
  const http = once(() => installHTTP(stream(), events.EventEmitter, netModule(), installHTTPS, node));
  const clientRequest = once(() => class ClientRequest extends http().FetchRequest {
    constructor(options) {
      options = typeof options === 'string' ? { url: options } : { ...options };
      if (!['follow', 'error'].includes(options.redirect ??= 'follow')) throw new TypeError(`Unsupported redirect mode: ${options.redirect}`);
      super(options.url ?? `${options.protocol ?? 'http:'}//${options.host ?? (options.hostname ?? 'localhost') + (options.port ? ':' + options.port : '')}${options.path ?? '/'}`, options);
      this.chunkedEncoding = false;
      // As in Electron, the handlers of `protocol.handle()` answer unless the request bypasses them.
      const { cache = 'default', origin, referrerPolicy } = options, bypassCustomProtocolHandlers = !!options.bypassCustomProtocolHandlers;
      this._fetch = (url, init) => {
        const headers = new Headers(init.headers), referrer = headers.get('referer');
        if (origin !== undefined && !['GET', 'HEAD'].includes(init.method) && !headers.has('origin')) headers.set('origin', new URL(origin).origin);
        // As in Chromium, a `Referer` header that the policy would change blocks the request.
        if (referrer && URL.canParse(referrer)) {
          const from = new URL(referrer), to = new URL(url);
          from.hash = from.username = from.password = '';
          const full = from.href, short = from.origin + '/', same = from.origin === to.origin, down = from.protocol === 'https:' && to.protocol !== 'https:';
          const allowed = { 'no-referrer': '', 'no-referrer-when-downgrade': down ? '' : full, 'same-origin': same ? full : '', origin: short, 'strict-origin': down ? '' : short,
            'origin-when-cross-origin': same ? full : short, 'unsafe-url': full }[referrerPolicy] ?? (same ? full : down ? '' : short);
          if (allowed !== full) return Promise.reject(new Error('net::ERR_BLOCKED_BY_CLIENT'));
          headers.set('referer', full);
        }
        return electronNet.fetch(url, { ...init, headers, cache, bypassCustomProtocolHandlers });
      };
    }
    followRedirect() {}
    getUploadProgress() { const total = this._chunks.reduce((size, chunk) => size + chunk.length, 0); return { active: this.headersSent && !this.res, started: this.headersSent, current: this.res ? total : 0, total }; }
  });
  const isOnline = () => !__platformAvailable('net.isOnline') || Object.values(node.os.networkInterfaces()).flat().some(item => !item.internal && !/^(169\.254\.|fe80:)/i.test(item.address));
  const electron = globalThis.__omappElectron(call, events.EventEmitter, () => ready, (op, args) => nativeShell.later(op, args));
  delete globalThis.__omappElectron;
  const electronNet = Object.freeze({
    async fetch(input, init) {
      const handler = !init?.bypassCustomProtocolHandlers && electron.handled(input);
      if (handler) return handler(new Request(input, init));
      if (!/^file:/i.test(input?.url ?? input)) return fetch(input, init);
      // As in Electron, a file is a response with its MIME type. Its body streams, and a range gives only its bytes.
      const request = new Request(input, init), file = node.url.fileURLToPath(request.url.replace(/[?#].*/s, ''));
      const failed = error => { throw new Error(`net::ERR_${{ ENOENT: 'FILE_NOT_FOUND', EACCES: 'ACCESS_DENIED', EPERM: 'ACCESS_DENIED' }[error.code] ?? 'FAILED'}`, { cause: error }); };
      const stat = await fs.promises.stat(file).catch(failed), range = /^bytes=(\d*)-(\d*)$/.exec(request.headers.get('range') ?? '');
      if (!stat.isFile()) throw new Error('net::ERR_FILE_NOT_FOUND');
      const headers = { 'content-type': bytes.types[path.extname(file).slice(1).toLowerCase()] ?? 'application/octet-stream', 'accept-ranges': 'bytes' };
      let at = 0, end = stat.size;
      if (range && (range[1] || range[2])) {
        at = range[1] ? Number(range[1]) : Math.max(0, end - range[2]);
        if (range[1] && range[2]) end = Math.min(end, Number(range[2]) + 1);
        if (at >= end) return new Response(null, { status: 416, headers: { 'content-range': `bytes */${stat.size}` } });
        headers['content-range'] = `bytes ${at}-${end - 1}/${stat.size}`;
      }
      headers['content-length'] = String(end - at);
      const options = { status: headers['content-range'] ? 206 : 200, headers };
      if (request.method === 'HEAD' || at === end) return new Response(null, options);
      const handle = await fs.promises.open(file).catch(failed);
      return new Response(new ReadableStream({
        async pull(controller) {
          try {
            const { bytesRead, buffer } = await handle.read(new Uint8Array(Math.min(end - at, 1 << 18)), 0, undefined, at);
            if (!bytesRead) throw new Error('net::ERR_FAILED');
            at += bytesRead;
            controller.enqueue(buffer.subarray(0, bytesRead));
            if (at < end) return;
            controller.close();
          } catch (error) { controller.error(error); }
          await handle.close();
        },
        cancel: () => handle.close(),
      }, { highWaterMark: 0 }), options);
    },
    request: options => new (clientRequest())(options), isOnline, WebSocket: globalThis.WebSocket,
    resolveHost: (host, { queryType } = {}) => node.dns.promises.lookup(String(host), { all: true, family: queryType === 'A' ? 4 : queryType === 'AAAA' ? 6 : 0 }).then(items => ({ endpoints: items.map(({ address, family }) => ({ address, family: 'ipv' + family })) }), () => { throw new Error('net::ERR_NAME_NOT_RESOLVED'); }), get online() { return isOnline(); } });
  const ptyModule = once(() => pty = installPty(call, each, events.EventEmitter));
  // Like Node.js, main has `fetch` but no `XMLHttpRequest`, and libraries look for it to detect a browser.
  for (const name of ['FileReader', 'ProgressEvent', 'XMLHttpRequest', 'XMLHttpRequestEventTarget', 'XMLHttpRequestUpload']) delete globalThis[name];
  browsers = globalThis.__omappBrowser(call, events.EventEmitter, () => ready, contents => app.emit('web-contents-created', event(), contents), electron.nativeImage, () => hooks.ipc(), each, session => app.emit('session-created', session));
  delete globalThis.__omappBrowser;
  nativeShell = globalThis.__omappNativeShell(call, events.EventEmitter, role !== 'main', electron.nativeImage, each);
  delete globalThis.__omappNativeShell;
  // omapp has no OpenSSL. It reports the one of this Node.js release, so packages and Node.js tests know that `crypto` works.
  const nodeVersion = '24.0.0', electronVersion = '40.0.0', opensslVersion = '3.0.16';
  let exiting = false, compileCacheDir;
  const finish = code => {
    if (code !== undefined) process.exitCode = code;
    if (!exiting) {
      exiting = true;
      process.emit('exit', Number(process.exitCode ?? 0) | 0);
      children?.flush();
      if (compileCacheDir) call('node.flushCompileCache');
    }
    return Number(process.exitCode ?? 0) | 0;
  };
  const quitApp = code => call('quit', finish(code));
  const exit = code => { process.reallyExit(finish(code)); };
  const store = (target, name, value) => { target[name] = String(value); if (name === 'UV_THREADPOOL_SIZE' && nodeRole) call('node.pool', target[name]); return true; };
  const env = new Proxy(info.env, {
    set: store,
    defineProperty: (target, name, descriptor) => {
      if (descriptor.configurable !== true || descriptor.writable !== true || descriptor.enumerable !== true || !('value' in descriptor)) throw Object.assign(new TypeError("'process.env' only accepts a configurable, writable, and enumerable data descriptor"), { code: 'ERR_INVALID_OBJECT_DEFINE_PROPERTY' });
      return store(target, name, descriptor.value);
    },
  });
  const memoryUsage = () => { const heap = codec.memory(); return { rss: memoryUsage.rss(), heapTotal: heap.heapCapacity, heapUsed: heap.heapSize, external: heap.extraMemorySize, arrayBuffers: 0 }; };
  memoryUsage.rss = () => call('node.process.memory');
  let capture = null;
  const captureCallbacks = [];
  const process = globalThis.process = Object.assign(new events.EventEmitter(), {
    platform: info.platform, arch: info.arch, pid: info.pid, title: info.appName, type: info.node ? undefined : role === 'main' ? 'browser' : 'renderer',
    ...typeof role === 'object' && 'preload' in role && { contextIsolated: true, isMainFrame: true, sandboxed: false },
    version: 'v' + nodeVersion, versions: Object.freeze({ node: nodeVersion, electron: electronVersion, omapp: info.version, openssl: opensslVersion, sqlite: info.sqlite, napi: '10', modules: '137' }), release: Object.freeze({ name: 'node' }),
    argv: [info.execPath ?? info.argv[0], ...info.argv.slice(1)], argv0: info.argv[0], execArgv: [], env, execPath: info.execPath, resourcesPath: info.appPath, exitCode: undefined,
    cwd: () => call('cwd'),
    dlopen(module, filename) {
      if (typeof filename !== 'string') throw Object.assign(new TypeError(`The "filename" argument must be of type string. Received ${typeof filename}`), { code: 'ERR_INVALID_ARG_TYPE' });
      module.exports = globalThis.__omappLoadAddon(filename);
    },
    chdir: path => {
      if (role !== 'main' || !workers.api.isMainThread) throw Object.assign(new TypeError(`process.chdir() is not supported in ${role === 'main' ? 'workers' : 'preload scripts'}`), { code: 'ERR_WORKER_UNSUPPORTED_OPERATION' });
      call('chdir', path);
    },
    nextTick: (fn, ...args) => { callable(fn, 'callback'); ticks.push([fn, args, currentContext()]); },
    exit,
    // Wait for the watchdog to stop the worker. Code after exit() must not run.
    reallyExit: code => { call('process.exit', Number(code) | 0); for (;;); },
    kill: (pid, signal = 'SIGTERM') => { call('process.kill', pid, signal); return true; },
    hrtime: previous => { const now = performance.now() * 1e6, value = [Math.floor(now / 1e9), Math.floor(now % 1e9)]; if (previous) { value[0] -= previous[0]; value[1] -= previous[1]; if (value[1] < 0) { value[0]--; value[1] += 1e9; } } return value; },
    uptime: () => performance.now() / 1000,
    memoryUsage,
    cpuUsage: previous => { const usage = call('node.process.cpu'); return previous ? { user: usage.user - previous.user, system: usage.system - previous.system } : usage; },
    umask: mask => call('node.umask', mask === undefined ? null : typeof mask === 'string' ? parseInt(mask, 8) : mask),
    emitWarning(warning, options, code) {
      const type = typeof options === 'object' && options !== null ? options.type ?? 'Warning' : options ?? 'Warning';
      if (typeof options === 'object' && options !== null) code = options.code;
      if (typeof warning === 'string') warning = Object.assign(new Error(warning), { name: type }, code ? { code } : {});
      if (warning.name === 'DeprecationWarning' && process.noDeprecation) return;
      queueMicrotask(() => { process.emit('warning', warning); if (!process.noProcessWarnings) console.error(`(node:${info.pid}) ${warning.code ? `[${warning.code}] ` : ''}${warning.name}: ${warning.message}`); });
    },
  });
  Object.defineProperty(process, Symbol.toStringTag, { value: 'process', configurable: true });
  Object.assign(process, {
    resourceUsage: () => call('node.process.resourceUsage'),
    abort() { call('node.process.abort'); },
    constrainedMemory: () => 0,
    availableMemory: () => node.os.freemem(),
    getActiveResourcesInfo: () => [],
    features: Object.freeze({ inspector: false, debug: false, uv: true, ipv6: true, tls_alpn: true, tls_sni: true, tls_ocsp: true, tls: true, cached_builtins: true, require_module: true, typescript: false }),
    config: Object.freeze({ target_defaults: Object.freeze({}), variables: Object.freeze({ node_use_openssl: true, node_shared_openssl: false, openssl_is_fips: false, openssl_version: 0x3000010F }) }),
    allowedNodeEnvironmentFlags: new Set(),
    debugPort: 9229,
    report: Object.freeze({ compact: false, directory: '', filename: '', getReport: () => ({}), reportOnFatalError: false, reportOnSignal: false, reportOnUncaughtException: false, signal: 'SIGUSR2', writeReport: () => '' }),
    sourceMapsEnabled: false,
    setSourceMapsEnabled() {},
    hasUncaughtExceptionCaptureCallback: () => capture !== null,
    setUncaughtExceptionCaptureCallback(fn) {
      if (fn !== null && typeof fn !== 'function') throw node.typeError('fn', 'of type function or null', fn);
      if (fn !== null && capture !== null) throw Object.assign(new Error('`process.setupUncaughtExceptionCapture()` was called while a capture callback was already active'), { code: 'ERR_UNCAUGHT_EXCEPTION_CAPTURE_ALREADY_SET' });
      capture = fn;
    },
    addUncaughtExceptionCaptureCallback(fn) { if (typeof fn !== 'function') throw node.typeError('fn', 'of type function', fn); captureCallbacks.push(fn); },
    threadCpuUsage: previous => { const usage = call('node.process.threadCpu'); return previous ? { user: usage.user - previous.user, system: usage.system - previous.system } : usage; },
    ref: item => { if (item?.[Symbol.for('nodejs.ref')]) item[Symbol.for('nodejs.ref')](); else item?.ref?.(); },
    unref: item => { if (item?.[Symbol.for('nodejs.unref')]) item[Symbol.for('nodejs.unref')](); else item?.unref?.(); },
    openStdin: () => process.stdin.resume(),
    domain: null,
    // As in Node.js, a callback runs at `exit` or `beforeExit` while its object lives.
    finalization: (() => {
      const tokens = new WeakMap(), entries = new Map(), registry = new FinalizationRegistry(token => entries.delete(token));
      let hooked = false;
      const run = event => () => { for (const [token, [ref, callback, on]] of entries) { const object = ref.deref(); if (on === event && object) { entries.delete(token); callback(object, event); } } };
      const add = event => (object, callback) => {
        if (object === null || typeof object !== 'object' && typeof object !== 'function') throw node.typeError('obj', 'of type object', object);
        if (typeof callback !== 'function') throw node.typeError('callback', 'of type function', callback);
        if (!hooked) { hooked = true; process.on('exit', run('exit')); process.on('beforeExit', run('beforeExit')); }
        const token = {};
        tokens.set(object, token); entries.set(token, [new WeakRef(object), callback, event]); registry.register(object, token, token);
      };
      return { register: add('exit'), registerBeforeExit: add('beforeExit'), unregister(object) { const token = tokens.get(object); if (token) { entries.delete(token); registry.unregister(token); } } };
    })(),
    // As in Node.js, values that are already set stay.
    loadEnvFile(path = '.env') { for (const [key, value] of Object.entries(node.util.parseEnv(node.fs.readFileSync(path, 'utf8')))) if (!Object.hasOwn(env, key)) env[key] = value; },
  });
  process.hrtime.bigint = () => BigInt(Math.floor(performance.now() * 1e6));
  if (role === 'main' && workers.api.isMainThread) node.signals(process);
  Object.defineProperty(process, 'ppid', { get: () => node.details().ppid ?? 0, enumerable: true });
  if (role === 'main' && env.NODE_CHANNEL_FD) {
    const fd = +env.NODE_CHANNEL_FD, port = env.OMAPP_PARENT_PORT, advanced = env.NODE_CHANNEL_SERIALIZATION_MODE === 'advanced';
    for (const name of ['NODE_CHANNEL_FD', 'NODE_CHANNEL_SERIALIZATION_MODE', 'OMAPP_PARENT_PORT']) delete env[name];
    childProcess().connect(fd, port, advanced);
  }
  if (info.platform !== 'win32') Object.assign(process, { getuid: () => node.details().ids[0], geteuid: () => node.details().ids[1], getgid: () => node.details().ids[2], getegid: () => node.details().ids[3], getgroups: () => call('node.process.groups') });
  // As in Node.js, only the main thread can change the ids.
  if (info.platform !== 'win32' && workers.api.isMainThread) {
    const setId = (kind, ...values) => {
      const result = call('node.process.setid', kind, ...values);
      if (result) throw Object.assign(new Error(`${kind.endsWith('uid') || kind === 'initgroups' && result.unknown === values[0] ? 'User' : 'Group'} identifier does not exist: ${result.unknown}`), { code: 'ERR_UNKNOWN_CREDENTIAL' });
      node.details(true);
    };
    const id = (value, name) => { if (typeof value !== 'number' && typeof value !== 'string') throw node.typeError(name, 'one of type number or string', value); return value; };
    for (const kind of ['setuid', 'seteuid', 'setgid', 'setegid']) process[kind] = value => setId(kind, id(value, 'id'));
    process.initgroups = (user, extraGroup) => setId('initgroups', id(user, 'user'), id(extraGroup, 'extraGroup'));
    process.setgroups = groups => {
      if (!Array.isArray(groups)) throw node.typeError('groups', 'an instance of Array', groups);
      setId('setgroups', groups.map((group, index) => id(group, `groups[${index}]`)));
    };
  }
  // As in Node.js, process.execve() is experimental. It replaces the process and comes back only with an error.
  let execveWarned = false;
  process.execve = (file, args = [], env) => {
    if (!execveWarned) { execveWarned = true; process.emitWarning('process.execve is an experimental feature and might change at any time', 'ExperimentalWarning'); }
    if (role !== 'main' || !workers.api.isMainThread) throw Object.assign(new TypeError(`Calling process.execve is not supported in ${role === 'main' ? 'workers' : 'preload scripts'}`), { code: 'ERR_WORKER_UNSUPPORTED_OPERATION' });
    if (info.platform === 'win32') throw Object.assign(new TypeError('The feature process.execve is unavailable on the current platform, which is being used to run Node.js'), { code: 'ERR_FEATURE_UNAVAILABLE_ON_PLATFORM' });
    if (typeof file !== 'string') throw node.typeError('execPath', 'of type string', file);
    if (!Array.isArray(args)) throw node.typeError('args', 'an instance of Array', args);
    const invalid = (name, value, reason) => Object.assign(new TypeError(`The argument '${name}' ${reason}. Received ${inspect(value)}`), { code: 'ERR_INVALID_ARG_VALUE' });
    args.forEach((arg, index) => { if (typeof arg !== 'string' || arg.includes('\0')) throw invalid(`args[${index}]`, arg, 'must be a string without null bytes'); });
    if (env !== undefined && (env === null || typeof env !== 'object' || Array.isArray(env))) throw node.typeError('env', 'of type object', env);
    const pairs = Object.entries(env ?? process.env).map(([key, value]) => {
      if (typeof value !== 'string' || key.includes('\0') || value.includes('\0')) throw invalid('env', env, 'must be an object with string keys and values without null bytes');
      return `${key}=${value}`;
    });
    const { errno, message } = call('node.process.execve', file, args, pairs), code = Object.keys(node.os.constants.errno).find(name => node.os.constants.errno[name] === errno) ?? 'UNKNOWN';
    throw Object.assign(new Error(`${code}, ${message} '${file}'`), { errno, code, path: file, syscall: 'execve' });
  };
  // As in Electron, the main process of an app logs an uncaught exception and goes on. A packaged app on macOS
  // also shows it in a message box.
  const desktop = role === 'main' && !info.node && workers.api.isMainThread, headless = role === 'main' && info.node && workers.api.isMainThread;
  uncaught = (error, origin = 'uncaughtException') => {
    process.emit('uncaughtExceptionMonitor', error, origin);
    if (capture ? (capture(error), true) : captureCallbacks.some(fn => fn(error) === true)) return true;
    if (process.listenerCount('uncaughtException')) process.emit('uncaughtException', error, origin);
    // As in Node.js, a headless script ends with code 1 and the `exit` event.
    else if (headless) { console.error(error); exit(1); }
    else if (!desktop) return false;
    else {
      console.error('Uncaught Exception:', error);
      if (info.isPackaged && __platformAvailable('dialog.showErrorBox')) try { nativeShell.dialog.showErrorBox('A JavaScript error occurred in the main process', `Uncaught Exception:\n${error}\n${error?.stack ?? ''}`); } catch {}
    }
    return true;
  };
  hooks.report = error => { if (!uncaught(error)) console.error(error); };
  // As in Node.js, an error of the main module of a script goes to `uncaughtException`.
  if (headless) internal.__omappUncaught = uncaught;
  // The main process keeps `reportError()` as a hidden name for the errors of FinalizationRegistry callbacks. There it
  // goes to `uncaughtException`, as an error of an EventTarget listener.
  globalThis.reportError = role === 'main' ? hooks.report : { reportError(error) {
    if (!arguments.length) throw new TypeError("Failed to execute 'reportError' on 'Window': 1 argument required, but only 0 present.");
    let message; try { message = 'Uncaught ' + error; } catch { message = 'Uncaught exception'; }
    const [filename, lineno, colno] = codec.errorPlace(error, reportError), event = new ErrorEvent('error', { cancelable: true, error, message, filename, lineno, colno });
    pollWeb.eventState(event).trust = true;
    dispatchEvent(event);
    if (!event.defaultPrevented) hooks.report(error);
  } }.reportError;
  addEventListener('unhandledrejection', event => {
    const { reason } = event;
    if (process.listenerCount('unhandledRejection')) process.emit('unhandledRejection', reason, event.promise);
    else if (headless) uncaught(reason instanceof Error ? reason : Object.assign(new Error(`This error originated either by throwing inside of an async function without a catch block, or by rejecting a promise which was not handled with .catch(). The promise rejected with the reason "${inspect(reason)}".`), { code: 'ERR_UNHANDLED_REJECTION' }), 'unhandledRejection');
    else return;
    event.preventDefault();
  });
  addEventListener('rejectionhandled', event => process.emit('rejectionHandled', event.promise));
  const output = fd => {
    if (workers.node) { const { WritableWorkerStdio } = workers.stdio.types(); return new WritableWorkerStdio(bytes => bytes && workers.stdio.write(fd, bytes)); }
    const tty = node.tty.isatty(fd), writable = tty ? new node.tty.WriteStream(fd) : new (stream().Writable)({ write(data, _encoding, done) { call('process.write', fd, data); done(); } });
    // Writes stay synchronous so they keep their order with console output.
    writable.write = (data, encoding, callback) => { if (typeof encoding === 'function') { callback = encoding; encoding = undefined; } call('process.write', fd, typeof data === 'string' && !encoding ? data : Buffer.from(data, encoding)); if (callback) queueMicrotask(callback); return true; };
    if (!tty) Object.defineProperties(writable, { fd: { value: fd, enumerable: true }, isTTY: { value: undefined, enumerable: true } });
    // As in Node.js, pipes do not end stdout and stderr, and their file descriptors never close.
    return Object.assign(writable, { _isStdio: true, destroySoon: writable.destroy, _destroy(error, callback) { callback(error); this._undestroy(); if (!this._writableState.emitClose) process.nextTick(() => this.emit('close')); } });
  };
  // The stdin of a worker gets what the parent writes to `worker.stdin`, and ends at once without that option.
  const workerInput = () => {
    const { stdio } = workers, input = new (stdio.types().ReadableWorkerStdio)();
    // As in Node.js, a stdin that someone reads keeps the worker alive until it ends.
    input._read = () => { stdio.reading = true; };
    input.on('end', () => { stdio.reading = false; });
    stdio.reader = bytes => input.push(bytes && Buffer.from(bytes));
    for (const bytes of stdio.queue.splice(0)) stdio.reader(bytes);
    if (!stdio.stdin) input.push(null);
    return input;
  };
  const outputs = [];
  for (const [fd, name] of [[1, 'stdout'], [2, 'stderr']]) Object.defineProperty(process, name, { enumerable: true, configurable: true, get: () => outputs[fd] ??= output(fd), set: value => { outputs[fd] = value; } });
  const fs = node.fs;
  let stdin;
  Object.defineProperty(process, 'stdin', { enumerable: true, configurable: true, get() { return stdin ??= workers.node ? workerInput() : node.tty.isatty(0) ? new node.tty.ReadStream(0) : Object.assign(childProcess().stdin(), { isTTY: undefined, setRawMode() { return this; } }); } });
  const fileStream = (self, file, o, flags) => {
    const handle = typeof o.fd === 'object' && o.fd !== null ? o.fd : null;
    if (o.windowsHandle !== undefined) throw Object.assign(o.fd !== undefined ? new TypeError('Option "windowsHandle" cannot be used in combination with option "fd"') : new TypeError('The feature windowsHandle is unavailable on the current platform, which is being used to run Node.js'), { code: o.fd !== undefined ? 'ERR_INCOMPATIBLE_OPTION_PAIR' : 'ERR_FEATURE_UNAVAILABLE_ON_PLATFORM' });
    if (handle === null && o.fd != null) { if (typeof o.fd !== 'number') throw node.typeError('fd', 'of type number', o.fd); }
    else if (handle === null && typeof file !== 'string' && !(file instanceof URL) && !ArrayBuffer.isView(file)) throw node.typeError('path', 'of type string or an instance of Buffer or URL', file);
    if (o.start !== undefined && o.end !== undefined && o.start > o.end) throw Object.assign(new RangeError(`The value of "start" is out of range. It must be <= "end" (here: ${o.end}). Received ${o.start}`), { code: 'ERR_OUT_OF_RANGE' });
    Object.assign(self, { path: file instanceof URL ? node.url.fileURLToPath(file) : file ?? undefined, fd: handle ? handle.fd : o.fd ?? null, flags: o.flags ?? flags, mode: o.mode ?? 0o666, start: o.start, autoClose: o.autoClose !== false, pos: o.start });
    self.opening = self.fd !== null ? Promise.resolve(self.fd) : new Promise((resolve, reject) => fs.open(self.path, self.flags, self.mode, (error, fd) => error ? reject(error) : resolve(fd)));
    if (self.fd === null) self.opening.then(fd => { self.fd = fd; self.emit('open', fd); self.emit('ready'); }, error => self.destroy(error));
    self._destroy = (error, done) => self.opening.then(fd => self.autoClose && new Promise(resolve => { self.fd = null; if (handle) handle.close().then(resolve, resolve); else fs.close(fd, resolve); }), () => {}).then(() => done(error));
  };
  const fileStreams = once(() => {
    class ReadStream extends stream().Readable {
      get pending() { return this.fd === null; }
      constructor(file, o) {
        o = typeof o === 'string' ? { encoding: o } : o ?? {};
        super({ highWaterMark: o.highWaterMark ?? 65536, encoding: o.encoding, emitClose: o.emitClose, signal: o.signal });
        this.bytesRead = 0; this.end = o.end ?? Infinity;
        fileStream(this, file, { ...o, start: o.start ?? (o.end === undefined ? undefined : 0) }, 'r');
      }
      _read(size) {
        this.opening.then(fd => {
          const length = Math.min(size, this.end - (this.pos ?? 0) + 1);
          if (length <= 0) return this.push(null);
          fs.read(fd, Buffer.allocUnsafe(length), 0, length, this.pos ?? null, (error, bytesRead, buffer) => {
            if (this.destroyed) return;
            if (error) return this.destroy(error);
            if (this.pos !== undefined) this.pos += bytesRead;
            this.bytesRead += bytesRead;
            this.push(bytesRead ? buffer.subarray(0, bytesRead) : null);
          });
        }, () => {});
      }
      close(callback) { if (callback) { if (this.closed) queueMicrotask(callback); else this.once('close', callback); } this.destroy(); }
    }
    class WriteStream extends stream().Writable {
      get pending() { return this.fd === null; }
      constructor(file, o) {
        o = typeof o === 'string' ? { encoding: o } : o ?? {};
        super({ highWaterMark: o.highWaterMark, defaultEncoding: o.encoding, emitClose: o.emitClose, signal: o.signal });
        this.bytesWritten = 0; this.flush = !!o.flush;
        fileStream(this, file, o, 'w');
      }
      _write(data, _encoding, done) {
        this.opening.then(fd => {
          const step = at => fs.write(fd, data, at, data.length - at, this.pos ?? null, (error, written) => {
            if (error) return done(error);
            this.bytesWritten += written;
            if (this.pos !== undefined) this.pos += written;
            if (at + written < data.length) step(at + written); else done();
          });
          step(0);
        }, done);
      }
      _writev(chunks, done) { this._write(Buffer.concat(chunks.map(entry => entry.chunk)), null, done); }
      _final(done) { this.opening.then(fd => this.flush ? fs.fsync(fd, done) : done(), done); }
      close(callback) { if (callback) { if (this.closed) queueMicrotask(callback); else this.once('close', callback); } if (this.writable) this.end(); else this.destroy(); }
      destroySoon() { this.end(); }
    }
    for (const Type of [ReadStream, WriteStream]) Object.defineProperty(Type.prototype, 'autoClose', { get() { return this._autoClose; }, set(value) { this._autoClose = value; } });
    return { ReadStream, WriteStream };
  });
  // `FileReadStream` and `FileWriteStream` are the old names, as in Node.js.
  for (const [name, key] of [['ReadStream', 'ReadStream'], ['WriteStream', 'WriteStream'], ['FileReadStream', 'ReadStream'], ['FileWriteStream', 'WriteStream']]) Object.defineProperty(fs, name, { get: () => fileStreams()[key], enumerable: true, configurable: true });
  Object.assign(fs, { createReadStream: (file, o) => new (fileStreams().ReadStream)(file, o), createWriteStream: (file, o) => new (fileStreams().WriteStream)(file, o) });
  const { path, os } = node;
  let ready = false, nextWindow = 0, resolveReady;
  const readyPromise = new Promise(resolve => { resolveReady = resolve; });
  const windows = new Map(), captures = new Map(), states = new WeakMap(), pages = new WeakMap();
  let nextCapture = 0, nextLoad = 0, nextCSS = 0;
  const destroyed = () => Error('Object has been destroyed');
  const state = win => { if (win.isDestroyed()) throw destroyed(); return states.get(win); };
  const loadError = (code, description, url) => Object.assign(new Error(`${description} (${code}) loading '${url}'`), { code: description, errno: code, url });
  const pending = (win, op, ...args) => new Promise((resolve, reject) => { const id = ++nextCapture; captures.set(id, { resolve, reject, win, op }); call('window', op, win, id, ...args); });
  class WebContents extends browsers.Contents {
    // The renderer owns the entries from start to end in the window's history.
    constructor(win) { super(); Object.defineProperty(this, 'id', { value: browsers.reserve(), enumerable: true }); pages.set(this, { win, url: '', title: '', load: null, html: null, zoom: [1, 0], history: [], index: -1, start: 0, end: 0, traverse: null }); }
    #page() { const page = pages.get(this); if (!windows.has(page.win)) throw destroyed(); return page; }
    _load(op, target, url, reload = false) {
      const page = this.#page(), request = ++nextLoad;
      if (reload) call('window', op, page.win, target, request, null, true);
      else call('window', op, page.win, target, request);
      page.load?.reject(loadError(-3, 'ERR_ABORTED', page.load.url));
      if (op === 'load') page.html = target;
      const promise = new Promise((resolve, reject) => { page.load = { request, url, resolve, reject }; });
      this._event('start', { request, url });
      return promise;
    }
    // As in Electron: did-start-loading and did-start-navigation, did-navigate when the page commits, then
    // dom-ready, did-frame-finish-load, did-finish-load and did-stop-loading after its scripts ran.
    _event(name, data) {
      const page = pages.get(this), load = page.load?.request === data?.request ? page.load : null;
      if (name === 'title') { page.title = data; if (page.history[page.index]) page.history[page.index].title = data; return this.emit('page-title-updated', event(), data, true); }
      if (name === 'in-page') {
        const { url } = data, at = page.start + data.index;
        page.url = url;
        if (at >= 0 && at <= page.history.length) {
          page.history.splice(page.start + data.length);
          page.history[at] = { url, title: page.history[at]?.title ?? page.history[page.index]?.title ?? '' };
          page.index = at;
          page.end = page.history.length - 1;
        }
        this.emit('did-start-loading');
        this.emit('did-start-navigation', Object.assign(event(), { url, isSameDocument: true, isMainFrame: true, frame: this.mainFrame }), url, true, true, info.pid, this.id);
        this.emit('did-navigate-in-page', event(), url, true, info.pid, this.id);
        return this.emit('did-stop-loading');
      }
      // A load that a later load replaced has failed with ERR_ABORTED already.
      if (typeof data.request === 'number' && !load) return;
      if (page.started !== (data.request ?? data.url)) {
        if (page.started == null) this.emit('did-start-loading');
        page.started = data.request ?? data.url;
        this.emit('did-start-navigation', Object.assign(event(), { url: data.url, isSameDocument: false, isMainFrame: true, frame: this.mainFrame }), data.url, false, true, info.pid, this.id);
      }
      if (name === 'start') return;
      if (name === 'committed') {
        // The elements of the last page are gone.
        browsers.closeGuests(this);
        const nav = data.navigation;
        page.resource = nav?.page ?? data.url;
        // A `data:` URL loads as an HTML string, which the page sees as a reload of `app://app/`. It keeps its URL, and
        // another one is a new entry, as in Electron.
        const inline = data.url === 'app://app/' && /^data:/i.test(load?.url);
        if (inline) data = { ...data, url: load.url };
        page.url = data.url;
        if (page.traverse !== null) page.index = page.traverse;
        else if (nav?.type === 'traverse') page.index += nav.delta;
        else if (nav && !inline ? nav.type === 'push' : page.history[page.index]?.url !== data.url) page.history.splice(++page.index, Infinity, null);
        page.history[page.index] = { url: data.url, title: '' };
        page.start = page.index - (nav?.index ?? 0);
        page.end = page.start + (nav?.length ?? 1) - 1;
        page.traverse = null;
        return this.emit('did-navigate', event(), data.url, 200, 'OK');
      }
      page.started = null;
      if (load) page.load = null;
      if (name === 'failed') {
        page.traverse = null;
        this.emit('did-fail-load', event(), data.code, data.description, data.url, true, info.pid, this.id);
        this.emit('did-stop-loading');
        return load?.reject(loadError(data.code, data.description, data.url));
      }
      this.emit('dom-ready', event());
      this.#frame?.emit('dom-ready');
      this.emit('did-frame-finish-load', event(), true, info.pid, this.id);
      this.emit('did-finish-load', event());
      load?.resolve();
      queueMicrotask(() => {
        this.emit('did-stop-loading');
        const win = windows.get(page.win), state = win && states.get(win);
        if (state && !state.shown) { state.shown = true; win.emit('ready-to-show'); }
      });
    }
    loadFile(file, options = {}) {
      let target = String(file);
      const local = /^(app|file):/.test(target);
      const url = local ? new URL(target) : node.url.pathToFileURL(path.resolve(info.appPath, target));
      if (options.query || options.search !== undefined || options.hash !== undefined) {
        if (options.query) url.search = new URLSearchParams(options.query).toString();
        if (options.search !== undefined) url.search = options.search;
        if (options.hash !== undefined) url.hash = options.hash;
        target = url.href;
      }
      return this._load('loadFile', target, url.href);
    }
    loadURL(url, options) {
      url = String(url);
      // As in Electron, the user agent stays for the later loads too.
      if (options?.userAgent != null) this.setUserAgent(options.userAgent);
      if (/^(app|file):/i.test(url)) return this.loadFile(url);
      const data = /^data:text\/html(;[^,]*)?,(.*)$/is.exec(url);
      if (data) return this._load('load', /;base64/i.test(data[1] ?? '') ? node.Buffer.from(data[2], 'base64').toString() : decodeURIComponent(data[2]), url);
      const handler = electron.handled(url);
      if (handler) {
        const headers = new Headers(), body = options?.postData && node.Buffer.concat(options.postData.map(item => item.type === 'file' ? fs.readFileSync(item.filePath).subarray(item.offset ?? 0, item.length > 0 ? (item.offset ?? 0) + item.length : undefined) : node.Buffer.from(item.bytes)));
        for (const line of String(options?.extraHeaders ?? '').split('\n')) { const at = line.indexOf(':'); if (at > 0) headers.append(line.slice(0, at).trim(), line.slice(at + 1).trim()); }
        return Promise.resolve(handler(new Request(url, { method: body ? 'POST' : 'GET', headers, body }))).then(response => response.text()).then(html => this._load('load', html, url));
      }
      const failure = loadError(-301, 'ERR_DISALLOWED_URL_SCHEME', url);
      this.emit('did-fail-load', event(), failure.errno, failure.code, url, true, info.pid, this.id);
      return Promise.reject(failure);
    }
    #input = false; #navigate = false;
    _listen() {
      if (this.isDestroyed()) return this;
      const input = this.listenerCount('before-input-event') > 0 || !pages.get(this).ignoreMenu && nativeShell.menuKeys?.(), navigate = this.listenerCount('will-navigate') > 0, { win } = pages.get(this);
      if (input !== this.#input) { this.#input = input; call('window', 'input', win, input); }
      if (navigate !== this.#navigate) { this.#navigate = navigate; call('window', 'willNavigate', win, navigate); }
      return this;
    }
    static { for (const method of ['on', 'addListener', 'prependListener', 'removeListener', 'off', 'removeAllListeners']) this.prototype[method] = function(...args) { events.EventEmitter.prototype[method].apply(this, args); return this._listen(); }; }
    setIgnoreMenuShortcuts(ignore) { pages.get(this).ignoreMenu = !!ignore; this._listen(); }
    getType() { return 'window'; }
    get session() { return browsers.session.defaultSession; }
    #frame; #history; #debugger;
    get mainFrame() {
      if (this.#frame) return this.#frame;
      const contents = this, frame = this.#frame = new events.EventEmitter();
      return Object.defineProperties(frame, Object.getOwnPropertyDescriptors({ get url() { return contents.getURL(); }, get name() { return ''; }, get top() { return frame; }, get parent() { return null; }, frames: [], framesInSubtree: [], get origin() { try { return new URL(contents.getURL()).origin; } catch { return ''; } }, processId: info.pid, osProcessId: info.pid, routingId: contents.id, frameTreeNodeId: 1, frameToken: globalThis.crypto.randomUUID().replaceAll('-', '').toUpperCase(), visibilityState: 'visible', detached: false, ipc: contents.ipc,
        executeJavaScript: code => contents.executeJavaScript(code), send: (channel, ...args) => contents.send(channel, ...args), postMessage: (channel, message, transfer) => contents.postMessage(channel, message, transfer), isDestroyed: () => contents.isDestroyed(), reload: () => { contents.reload(); return true; }, collectJavaScriptCallStack: async () => '',
        printToPDF: () => Promise.reject(new Error('webFrameMain.printToPDF() is not supported')), copyVideoFrameAt() {}, saveVideoFrameAs() {} }));
    }
    get focusedFrame() { return this.mainFrame; }
    #go(target) {
      const page = this.#page(), entry = page.history[target];
      if (!entry || target === page.index) return;
      if (target >= page.start && target <= page.end) { this.executeJavaScript(`history.go(${target - page.index})`).catch(() => {}); return; }
      page.traverse = target;
      (entry.url === 'app://app/' ? this._load('load', page.html, entry.url) : this.loadURL(entry.url)).catch(() => {});
    }
    get navigationHistory() {
      const contents = this, page = () => pages.get(contents), go = target => contents.#go(target);
      return this.#history ??= {
        canGoBack: () => page().index > 0,
        canGoForward: () => page().index < page().history.length - 1,
        canGoToOffset: offset => !!page().history[page().index + offset],
        goBack: () => go(page().index - 1),
        goForward: () => go(page().index + 1),
        goToOffset: offset => go(page().index + offset),
        goToIndex: index => go(index),
        clear() { const data = page(); data.history = data.history.slice(data.index, data.index + 1); data.start -= data.index; data.end = 0; data.index = data.history.length - 1; },
        getActiveIndex: () => page().index,
        length: () => page().history.length,
        getEntryAtIndex: index => page().history[index] ? { ...page().history[index] } : null,
        getAllEntries: () => page().history.map(entry => ({ ...entry })),
        removeEntryAtIndex(index) {
          const data = page();
          if (index === data.index || !data.history[index]) return false;
          data.history.splice(index, 1);
          if (index < data.index) { data.index--; data.start--; }
          if (index <= data.end) data.end--;
          return true;
        },
        restore({ entries, index = entries.length - 1 }) {
          if (!Number.isInteger(index) || !entries?.[index]) return Promise.reject(new Error('Invalid index. Index must be a positive integer and within the bounds of the entries length.'));
          const data = page();
          if (data.history.length) return Promise.reject(new Error('Cannot restore history on webContents that have previously loaded a page.'));
          data.history = entries.map(({ url, title = '' }) => ({ url: String(url), title: String(title) }));
          data.index = data.traverse = index;
          return contents.loadURL(data.history[index].url);
        },
      };
    }
    get opener() { const id = states.get(windows.get(pages.get(this).win))?.opener; return windows.get(id)?.webContents.mainFrame ?? null; }
    getOwnerBrowserWindow() { return BrowserWindow.fromWebContents(this); }
    getLastWebPreferences() { return { ...states.get(windows.get(this.#page().win)).preferences }; }
    close() { BrowserWindow.fromWebContents(this)?.close(); }
    // Electron keeps this undocumented method, and apps still call it.
    destroy() { BrowserWindow.fromWebContents(this)?.destroy(); }
    get hostWebContents() { return null; }
    get devToolsWebContents() { return null; }
    get debugger() { return this.#debugger ??= Object.assign(new events.EventEmitter(), { attach() { throw new Error('Chrome DevTools Protocol is not supported'); }, detach() {}, isAttached: () => false, sendCommand: () => Promise.reject(new Error('Chrome DevTools Protocol is not supported')) }); }
    isFocused() {
      if (this.isDestroyed()) return false;
      const win = windows.get(pages.get(this).win);
      return states.get(win).focused && !browsers.focused(win);
    }
    getUserAgent() { return call('web.userAgent', this.#page().win); }
    setUserAgent(agent) { call('web.userAgent', this.#page().win, String(agent)); }
    stop() {}
    // There is no spell checker, so no word is misspelled.
    replaceMisspelling() {}
    getProcessMemoryInfo() { return Promise.resolve({ residentSet: process.memoryUsage.rss() >> 10, private: 0, shared: 0 }); }
    reload() {
      const { url, resource, html } = this.#page();
      if (resource === 'app://app/') this._load('load', html, url, true).catch(() => {});
      else if (resource) this._load('loadFile', resource, url, true).catch(() => {});
    }
    send(channel, ...args) { bridge.send(this.#page().win, channel, ...args); }
    postMessage(channel, message, transfer = []) { bridge.post(this.#page().win, channel, message, transfer); }
    executeJavaScript(code) { return pending(this.#page().win, 'execute', String(code)); }
    downloadURL(url) { const { win } = this.#page(); saveDownload(this, windows.get(win), String(url), '', '', null); }
    sendInputEvent({ type, x, y, button, clickCount, keyCode, modifiers = [], deltaX, deltaY, isAutoRepeat }) { call('window', 'sendInput', this.#page().win, { type: String(type), x, y, button, clickCount, keyCode: keyCode === undefined ? undefined : String(keyCode), modifiers: [...modifiers].map(name => String(name).toLowerCase()), deltaX, deltaY, isAutoRepeat }); }
    _findStyle(css) { const { win } = this.#page(); call('window', 'removeInsertedCSS', win, 'omapp-find'); call('window', 'insertCSS', win, 'omapp-find', css, true); }
    _insertCSS(css, { cssOrigin = 'author' } = {}) { const key = `omapp-css-${++nextCSS}`; call('window', 'insertCSS', this.#page().win, key, String(css), cssOrigin === 'user'); return key; }
    _removeInsertedCSS(key) { call('window', 'removeInsertedCSS', this.#page().win, String(key)); }
    async insertCSS(css, options) { return this._insertCSS(css, options); }
    async removeInsertedCSS(key) { this._removeInsertedCSS(key); }
    setWindowOpenHandler(handler) { if (handler !== null && typeof handler !== 'function') throw new TypeError('Expected a window open handler'); this.#page().open = handler; }
    #edit(command, text = null) { call('window', 'edit', this.#page().win, command, text); }
    undo() { this.#edit('undo'); } redo() { this.#edit('redo'); } cut() { this.#edit('cut'); } copy() { this.#edit('copy'); } paste() { this.#edit('paste'); } pasteAndMatchStyle() { this.#edit('pasteAndMatchStyle'); }
    delete() { this.#edit('delete'); } selectAll() { this.#edit('selectAll'); } unselect() { this.#edit('unselect'); } replace(text) { this.#edit('replace', String(text)); }
    insertText(text) { this.#edit('insertText', String(text)); return Promise.resolve(); }
    capturePage(rect) { return pending(this.#page().win, 'capture', rect ?? null); }
    #zoom(factor, level) { const page = this.#page(); page.zoom = [factor, level]; call('window', 'zoom', page.win, Math.min(Math.max(factor, 0.25), 5), level); }
    setZoomFactor(factor) { if (typeof factor !== 'number' || !(factor > 0)) throw new Error("'zoomFactor' must be a double greater than 0.0"); this.#zoom(factor, Math.log(factor) / Math.log(1.2)); }
    getZoomFactor() { return pages.get(this).zoom[0]; }
    setZoomLevel(level) { if (typeof level !== 'number' || !Number.isFinite(level)) throw new TypeError('Expected a number for zoomLevel'); this.#zoom(1.2 ** level, level); }
    getZoomLevel() { return pages.get(this).zoom[1]; }
    focus() {
      const win = BrowserWindow.fromId(this.#page().win);
      win.focus();
      browsers.focused(win)?.blur();
    }
    getURL() { return pages.get(this).url; }
    getTitle() { return pages.get(this).title; }
    isLoading() { return pages.get(this).load !== null; }
    isDestroyed() { return !windows.has(pages.get(this).win); }
    getOSProcessId() { return info.pid; }
    getProcessId() { return info.pid; }
  }
  const downloads = new WeakMap();
  class DownloadItem extends events.EventEmitter {
    setSavePath(path) { downloads.get(this).path = String(path); }
    getSavePath() { return downloads.get(this).path; }
    setSaveDialogOptions(options) { downloads.get(this).dialog = { ...options }; }
    getSaveDialogOptions() { return { ...downloads.get(this).dialog }; }
    getURL() { return downloads.get(this).url; }
    getURLChain() { return [this.getURL()]; }
    getMimeType() { return downloads.get(this).type; }
    getFilename() { return downloads.get(this).name; }
    getTotalBytes() { return downloads.get(this).total; }
    getReceivedBytes() { return downloads.get(this).received; }
    getPercentComplete() { const { total, received } = downloads.get(this); return total ? Math.round(received / total * 100) : 0; }
    getCurrentBytesPerSecond() { return 0; }
    getState() { return downloads.get(this).state; }
    isDone() { return this.getState() !== 'progressing'; }
    getStartTime() { return downloads.get(this).start; }
    getEndTime() { return downloads.get(this).end; }
    hasUserGesture() { return true; }
    getContentDisposition() { return ''; }
    getETag() { return ''; }
    getLastModifiedTime() { return ''; }
    getInitiatorOrigin() { return ''; }
    get savePath() { return this.getSavePath(); }
    set savePath(path) { this.setSavePath(path); }
    pause() {}
    resume() {}
    isPaused() { return false; }
    canResume() { return false; }
    cancel() { const data = downloads.get(this); if (data.state === 'progressing') { data.cancelled = true; data.abort?.(); } }
  }
  // As in Electron, `will-download` can set the save path. Else a save dialog asks for it.
  const saveDownload = async (contents, win, url, name, type, file, session = contents.session) => {
    let fallback = '';
    try { fallback = decodeURIComponent(new URL(url).pathname.split('/').at(-1)); } catch {}
    const data = { url, name: name || (/^https?:|^file:/i.test(url) && fallback) || 'download', type, total: file ? fs.statSync(file).size : 0, received: 0, state: 'progressing', path: '', dialog: {}, start: Date.now() / 1000, end: 0 };
    const item = new DownloadItem(), started = event();
    downloads.set(item, data);
    const finish = state => { data.state = state; data.end = Date.now() / 1000; if (file) fs.rm(file, { force: true }, () => {}); item.emit('done', event(), state); };
    try { session.emit('will-download', started, item, contents); } catch (error) { hooks.report(error); }
    if (started.defaultPrevented) return finish('cancelled');
    try {
      if (!data.path) {
        const { canceled, filePath } = await nativeShell.dialog.showSaveDialog(win, { defaultPath: path.join(app.getPath('downloads'), data.name), ...data.dialog });
        if (canceled || !filePath) return finish('cancelled');
        data.path = filePath;
      }
      const inline = /^data:([^,]*?)(;base64)?,(.*)$/s.exec(url);
      if (data.cancelled) return finish('cancelled');
      if (file || /^file:/i.test(url)) await fs.promises.copyFile(file ?? node.url.fileURLToPath(url), data.path);
      else if (inline) { data.type ||= inline[1].split(';')[0]; await fs.promises.writeFile(data.path, inline[2] ? node.Buffer.from(inline[3], 'base64') : node.Buffer.from(decodeURIComponent(inline[3]))); }
      else {
        if (!/^https?:/i.test(url)) throw new Error('Unsupported download URL');
        const controller = new AbortController();
        data.abort = () => controller.abort();
        const response = await fetch(url, { signal: controller.signal });
        if (!response.ok) throw new Error(`HTTP ${response.status}`);
        data.total = Number(response.headers.get('content-length') ?? 0);
        data.type ||= response.headers.get('content-type') ?? '';
        const handle = await fs.promises.open(data.path, 'w');
        try { for await (const chunk of response.body) { await handle.write(chunk); data.received += chunk.length; item.emit('updated', event(), 'progressing'); } }
        finally { await handle.close(); }
      }
      data.received = data.total ||= fs.statSync(data.path).size;
      finish('completed');
    } catch { finish(data.cancelled ? 'cancelled' : 'interrupted'); }
  };
  browsers.hooks.ipcMain = bridge.ipcMain;
  browsers.hooks.download = (session, url, contents = null) => saveDownload(contents, undefined, url, '', '', null, session);
  const webContents = {
    getAllWebContents: () => [...[...windows.values()].flatMap(win => win.webContents ?? []), ...browsers.all()],
    fromId: id => webContents.getAllWebContents().find(contents => contents.id === id),
    fromFrame: frame => webContents.getAllWebContents().find(contents => contents.mainFrame === frame),
    fromDevToolsTargetId: id => webContents.fromId(Number(id)),
    getFocusedWebContents() {
      const win = BaseWindow.getFocusedWindow();
      return browsers.focused(win) ?? win?.webContents ?? null;
    },
  };
  const closed = win => {
    const closing = quitting;
    windows.delete(win.id);
    if (accessibilityClients.has(win.id)) accessibilityClient(win.id, false);
    for (const child of win.contentView.children) win.contentView.removeChildView(child);
    const page = pages.get(win.webContents);
    page?.load?.reject(loadError(-3, 'ERR_ABORTED', page.load.url));
    if (page) page.load = null;
    if (win.webContents) browsers.closeGuests(win.webContents);
    for (const [id, request] of captures) if (request.win === win.id) { captures.delete(id); request.reject(destroyed()); }
    try { internal.__omappBridgeClosed('preload:' + win.id); } catch (error) { hooks.report(error); }
    for (const [target, name] of [[win.webContents, 'destroyed'], [win, 'closed'], [app, 'window-close']]) try { target?.emit(name); } catch (error) { hooks.report(error); }
    if (windows.size) return;
    if (closing) willQuit();
    else if (quitting) return;
    else if (app.listenerCount('window-all-closed') || app.listenerCount('window-close')) app.emit('window-all-closed');
    else quit();
  };
  hooks.contents = id => windows.get(id)?.webContents ?? null;
  // Results go to the page as data for a fixed page function, never as code.
  const deliver = (win, name, ...args) => { if (!win.isDestroyed()) call('window', 'deliver', win.id, name, args); };
  // As in Chrome, the box of a page names its origin above the message.
  const says = (win, message) => {
    if (!win) return { message };
    const url = URL.parse(pages.get(win.webContents)?.url ?? '');
    return { message: `${/^https?:$/.test(url?.protocol) ? url.host : 'This page'} says`, detail: message };
  };
  const modal = (kind, message, value, win) => {
    // The devtools `dialog` tool can stub dialogs.
    const stub = globalThis.__omapp?.dialog?.[Symbol.for('omapp.devtools.dialog')], answer = stub?.(kind, { message });
    const result = answer ? { response: answer.canceled ? 1 : answer.response ?? 0, input: answer.text ?? value } : call('native.dialog.message', { ...says(win, message), ...(kind !== 'alert' && { buttons: ['OK', 'Cancel'], cancelId: 1 }), ...(kind === 'prompt' && { input: value }), ...nativeShell.parent(win) });
    return kind === 'alert' ? null : kind === 'confirm' ? result.response === 0 : result.response === 0 ? result.input : null;
  };
  if (!info.node) dialogs(role === 'main' ? modal : askMain);
  // Only a window with `webviewTag` has the element.
  const webview = (win, args) => states.get(win).preferences.webviewTag === true ? browsers.guestCall(win.webContents, args, (...event) => deliver(win, 'webview', ...event)) : undefined;
  internal.__omappWindowOpen = (id, args) => {
    const opener = windows.get(id), [kind, url, frameName, features, disposition] = args;
    if (!opener) return 'null';
    if (kind === 'webview') return JSON.stringify(webview(opener, url) ?? null);
    // As in Chrome, with `disableDialogs` the dialogs return at once as dismissed.
    if (kind === 'dialog' && states.get(opener)?.preferences.disableDialogs) return 'null';
    if (kind === 'dialog') try { return JSON.stringify(modal(url, frameName, features, opener)); } catch (error) { dialogFailed(error); return 'null'; }
    // `close` of id 0 is `window.close()` of the page itself. It waits for a task, so the page gets its answer first.
    if (kind === 'close' && url === 0) { setTimeout(() => opener.isDestroyed() || opener.close()); return 'true'; }
    if (kind !== 'open') { const child = windows.get(url), own = states.get(child)?.opener === id; if (own && kind === 'close') child.close(); return JSON.stringify(!own); }
    const page = pages.get(opener.webContents), details = { url, frameName, features, disposition, referrer: { url: page.url, policy: 'strict-origin-when-cross-origin' }, postBody: undefined };
    try {
      const result = page.open ? page.open(details) : { action: 'allow' };
      if (result?.action !== 'allow' || !/^(app:\/\/\/|file:)/i.test(url)) return 'null';
      const options = {};
      for (const [, key, value] of features.matchAll(/(\w+)\s*=\s*([\d.]+)/g)) { const name = { width: 'width', height: 'height', left: 'x', top: 'y' }[key.toLowerCase()]; if (name) options[name] = Number(value); }
      Object.assign(options, result.overrideBrowserWindowOptions);
      const win = new BrowserWindow(options);
      states.get(win).opener = id;
      call('window', 'loadFile', win.id, url, 'page');
      opener.webContents.emit('did-create-window', win, { ...details, options });
      return String(win.id);
    } catch (error) { hooks.report(error); return 'null'; }
  };
  const pickFiles = async (win, { id, multiple, directory, accept }) => {
    let files = null;
    try {
      const images = ['png', 'jpg', 'jpeg', 'gif', 'webp', 'svg', 'heic', 'bmp', 'tiff'];
      const extensions = accept.split(',').map(item => item.trim().toLowerCase()).flatMap(item => item === 'image/*' ? images : item.startsWith('.') ? [item.slice(1)] : [null]);
      const { canceled, filePaths } = await globalThis.__omapp.dialog.showOpenDialog(win, {
        properties: [directory ? 'openDirectory' : 'openFile', ...(multiple ? ['multiSelections'] : [])],
        ...(accept && !extensions.includes(null) ? { filters: [{ name: 'Files', extensions }] } : {}),
      });
      if (!canceled) files = filePaths;
    } catch (error) { hooks.report(error); }
    deliver(win, 'filesPicked', id, files);
  };
  const num = (value, name) => { if (typeof value !== 'number' || !Number.isFinite(value)) throw new TypeError(`Expected a number for ${name}`); return value; };
  const int = (value, name) => Math.round(num(value, name));
  const materials = { 'appearance-based': 0, titlebar: 3, selection: 4, menu: 5, popover: 6, sidebar: 7, header: 10, sheet: 11, window: 12, hud: 13, 'fullscreen-ui': 15, tooltip: 17, content: 18, 'under-window': 21, 'under-page': 22 };
  const material = type => { if (!type) return null; if (!Object.hasOwn(materials, type)) throw new TypeError(`Invalid vibrancy type: ${type}`); return materials[type]; };
  const effectStates = ['followWindow', 'active', 'inactive'];
  const warned = new Set();
  let titleBar;
  const windowOptions = new Set(['width', 'height', 'minWidth', 'minHeight', 'maxWidth', 'maxHeight', 'x', 'y', 'useContentSize', 'center', 'resizable', 'movable', 'minimizable', 'maximizable', 'closable', 'alwaysOnTop', 'fullscreen', 'show', 'frame', 'transparent', 'hasShadow', 'focusable', 'modal', 'skipTaskbar', 'title', 'opacity', 'parent', 'vibrancy', 'visualEffectState', 'titleBarStyle', 'backgroundColor', 'trafficLightPosition']);
  const quietOptions = new Set(['webPreferences', 'icon', 'autoHideMenuBar', 'disableAutoHideCursor', 'titleBarOverlay', 'enableLargerThanScreen', 'tabbingIdentifier', 'acceptFirstMouse', 'thickFrame', 'paintWhenInitiallyHidden', 'roundedCorners', 'fullscreenable', 'kiosk', 'hiddenInMissionControl']);
  const unappliedPreferences = { javascript: true, images: true, textAreasAreResizable: true, offscreen: false, navigateOnDragDrop: false, safeDialogs: false, enablePreferredSizeMode: false, imageAnimationPolicy: 'animate', defaultFontFamily: null, defaultFontSize: null, defaultMonospaceFontSize: null, minimumFontSize: null, enableBlinkFeatures: null, disableBlinkFeatures: null };
  const unsupportedViews = () => Error('BrowserView is not supported. Use WebContentsView');
  const levels = { floating: 3, 'torn-off-menu': 3, 'modal-panel': 8, 'main-menu': 24, status: 25, 'pop-up-menu': 101, 'screen-saver': 1000 };
  // A parent destroys or keeps its children natively, so they leave it before it closes.
  // As in Electron, the child windows close with their parent, with `closed` and no `close`.
  const closeChildren = win => { for (const child of win.getChildWindows()) child.destroy(); };
  // Electron reads 4 and 8 digit hex colors as ARGB, CSS reads them as RGBA.
  const argb = color => /^#([\da-f]{4}|[\da-f]{8})$/i.test(color) ? '#' + color.slice(color.length === 5 ? 2 : 3) + color.slice(1, color.length === 5 ? 2 : 3) : color;
  const resize = (win, next, content, method) => {
    const windowState = state(win), { bounds, content: inner } = windowState, base = content ? inner : bounds, target = { ...base };
    for (const key of ['x', 'y', 'width', 'height']) if (next?.[key] !== undefined) target[key] = int(next[key], key);
    const moved = target.x !== base.x || target.y !== base.y;
    const [dx, dy, dw, dh] = [inner.x - bounds.x, inner.y - bounds.y, bounds.width - inner.width, bounds.height - inner.height];
    if (content) Object.assign(target, { x: target.x - dx, y: target.y - dy, width: target.width + dw, height: target.height + dh });
    target.width = Math.min(Math.max(target.width, windowState.min[0], 1), windowState.max[0] || 16384);
    target.height = Math.min(Math.max(target.height, windowState.min[1], 1), windowState.max[1] || 16384);
    call('window', 'bounds', win.id, target.x, target.y, target.width, target.height, ++windowState.sized, moved);
    windowState.bounds = target;
    if (win.isNormal()) windowState.normal = { ...target };
    windowState.content = { x: target.x + dx, y: target.y + dy, width: target.width - dw, height: target.height - dh };
  };
  // A window with no page: its content is the views of its `contentView`. A `BrowserWindow` adds a page under them.
  class BaseWindow extends events.EventEmitter {
    #frames = false; #id;
    get id() { return this.#id; }
    get contentView() { return states.get(this).view; }
    set contentView(view) { this.setContentView(view); }
    constructor(options = {}) {
      super();
      if (!ready) throw Error('Call app.whenReady() before creating a window');
      const page = this instanceof BrowserWindow;
      const { fullscreenable, kiosk, hiddenInMissionControl, tabbingIdentifier, icon } = options;
      options = { ...options, title: String(options.title ?? name) };
      const { preload, ...preferences } = page && options.webPreferences || {};
      // Preloads always have the Node.js APIs, so `sandbox: false` changes nothing.
      const warn = (key, text) => { if (!info.production && !warned.has(key)) { warned.add(key); console.warn(text); } };
      for (const key in preferences) if (key !== 'sandbox' && !(key === 'webviewTag' && info.platform === 'darwin') && Object.hasOwn(browsers.safe, key) && preferences[key] !== undefined && preferences[key] !== browsers.safe[key]) warn(key, `omapp: webPreferences.${key}: ${preferences[key]} is ignored. Pages always run with ${key}: ${browsers.safe[key]}`);
      // These change pages in Chromium, so a value other than Electron's default logs a warning.
      for (const key in unappliedPreferences) if (preferences[key] !== undefined && preferences[key] !== unappliedPreferences[key]) warn(key, `omapp: webPreferences.${key} is not supported and is ignored`);
      for (const key of ['partition', 'session']) if (preferences[key] != null) warn(key, `omapp: webPreferences.${key} is ignored. BrowserWindow pages use the default session`);
      for (const key in options) if (!windowOptions.has(key)) { if (!quietOptions.has(key)) warn('option:' + key, `omapp: BrowserWindow option ${key} is not supported and is ignored`); delete options[key]; }
      if (preferences.additionalArguments?.length) options['arguments'] = Array.from(preferences.additionalArguments, String);
      if (preferences.webviewTag === true) options.webviewTag = true;
      if (/^app:\/\/\/script-\d+\.js$/.test(preload)) options.preload = preload.slice('app:///'.length);
      else if (preload != null) warn('preload', `omapp: webPreferences.preload ${preload} does not run, because the build can't read its path. Use a form like path.join(__dirname, 'preload.ts')`);
      if (typeof options.backgroundColor === 'string') options.backgroundColor = argb(options.backgroundColor);
      if (options.parent != null && !(options.parent instanceof BaseWindow)) throw new TypeError('Expected a BaseWindow for parent');
      if (options.parent) { state(options.parent); options.parent = options.parent.id; } else delete options.parent;
      if (typeof options.opacity === 'number') options.opacity = Math.min(Math.max(options.opacity, 0), 1);
      if (options.vibrancy !== undefined) options.vibrancy = material(options.vibrancy) ?? undefined;
      const effect = effectStates.indexOf(options.visualEffectState ?? 'followWindow');
      if (effect < 0) throw new TypeError(`Invalid visualEffectState: ${options.visualEffectState}`);
      options.visualEffectState = effect;
      this.#id = ++nextWindow;
      call('window', 'create', this.id, options);
      if (page) Object.defineProperty(this, 'webContents', { value: new WebContents(this.id), enumerable: true });
      // The native window reports its bounds later, so the first content bounds come from the title bar height.
      const { x = 0, y = 0, width = 800, height = 600 } = options, inner = options.useContentSize === true;
      const bar = info.platform === 'darwin' && options.frame !== false && (options.titleBarStyle ?? 'default') === 'default' ? titleBar ??= call('native.window.titleBar') : 0;
      const bounds = { x, y, width, height: inner ? height + bar : height };
      states.set(this, { bounds, content: { x, y: y + bar, width, height: bounds.height - bar }, normal: { ...bounds }, minimized: false, maximized: false, fullscreen: false, visible: options.show !== false, focused: false,
        title: options.title, min: [options.minWidth ?? 0, options.minHeight ?? 0], max: [options.maxWidth ?? 0, options.maxHeight ?? 0], alwaysOnTop: options.alwaysOnTop === true,
        resizable: options.resizable !== false, movable: options.movable !== false, minimizable: options.minimizable !== false, maximizable: options.maximizable !== false, closable: options.closable !== false, native: null, closing: false,
        opacity: options.opacity ?? 1, sized: 0, shadow: options.hasShadow !== false, focusable: options.focusable !== false, contentProtection: false, workspaces: false, attention: -1,
        parent: options.parent ?? 0, modal: !!options.parent && options.modal === true, background: options.backgroundColor, transparent: options.transparent === true, effect,
        preferences: { ...browsers.safe, javascript: true, ...preferences }, enabled: true, fullScreenable: true, missionControl: false, windowsMenu: false, kiosk: false, simple: false, tabbing: tabbingIdentifier, view: browsers.contentView(this, options) });
      windows.set(this.id, this);
      if (icon != null) this.setIcon(icon);
      if (fullscreenable === false) this.setFullScreenable(false);
      if (icon != null && info.platform === 'win32') this.setIcon(icon);
      if (hiddenInMissionControl) this.setHiddenInMissionControl(true);
      if (kiosk) this.setKiosk(true);
      if (!page) return;
      if (preferences.accessibleTitle != null) this.accessibleTitle = preferences.accessibleTitle;
      if (typeof preferences.zoomFactor === 'number' && preferences.zoomFactor > 0) this.webContents.setZoomFactor(preferences.zoomFactor);
      if (accessibility) call('window', 'accessibility', this.id, true);
      this.webContents._listen();
      app.emit('web-contents-created', event(), this.webContents);
      app.emit('browser-window-created', event(), this);
    }
    #listen() { const on = this.listenerCount('will-resize') + this.listenerCount('will-move') > 0; if (on !== this.#frames && !this.isDestroyed()) { this.#frames = on; call('window', 'willChange', this.id, on); } return this; }
    static { for (const method of ['on', 'addListener', 'prependListener', 'removeListener', 'off', 'removeAllListeners']) this.prototype[method] = function(...args) { events.EventEmitter.prototype[method].apply(this, args); return this.#listen(); }; }
    setWindowButtonPosition(position) { const windowState = state(this); windowState.buttonPosition = position ?? null; call('window', 'buttonPosition', this.id, position ? int(position.x, 'x') : null, position ? int(position.y, 'y') : null); }
    getWindowButtonPosition() { return state(this).buttonPosition ?? null; }
    setAutoHideCursor() { state(this); }
    setTitleBarOverlay() { state(this); }
    setOverlayIcon() { state(this); }
    setIcon(image) { state(this); if (__platformName === 'win32') call('window', 'icon', this.id, typeof image === 'string' ? image : image?.isEmpty?.() === false ? image.toDataURL() : ''); else if (__platformAvailable('BrowserWindow.setIcon')) call('native.window.icon', { window: this.id, image: typeof image === 'string' ? image : image?.isEmpty?.() === false ? image.toDataURL() : '' }); }
    setAutoHideMenuBar() { state(this); }
    isMenuBarAutoHide() { state(this); return false; }
    setMenuBarVisibility() { state(this); }
    isMenuBarVisible() { state(this); return info.platform === 'darwin'; }
    setDocumentEdited(edited) { this.#flag('edited', edited); }
    isDocumentEdited() { return !!state(this).edited; }
    setRepresentedFilename(file) { state(this).represented = String(file); }
    getRepresentedFilename() { return state(this).represented ?? ''; }
    setSheetOffset() { state(this); }
    invalidateShadow() { state(this); }
    getNativeWindowHandle() { state(this); const handle = node.Buffer.alloc(8); handle.writeBigUInt64LE(BigInt(call('native.window.handle', this.id))); return handle; }
    moveTop() { state(this); if (this.isVisible()) this.showInactive(); }
    moveAbove() { state(this); }
    close() {
      if (state(this).closing) return;
      const close = event();
      notify(this, 'close', close);
      if (close.defaultPrevented) { quitting = false; return; }
      if (this.isDestroyed()) return;
      states.get(this).closing = true;
      closeChildren(this);
      call('window', 'close', this.id);
    }
    destroy() { if (this.isDestroyed()) return; closeChildren(this); call('window', 'close', this.id); closed(this); }
    setWindowButtonVisibility(visible) { state(this); call('window', 'buttons', this.id, !!visible); }
    isDestroyed() { return !windows.has(this.id); }
    getTitle() { return state(this).title; }
    setTitle(title) { const windowState = state(this); windowState.title = String(title); call('window', 'title', this.id, windowState.title); }
    setBackgroundColor(color) { const windowState = state(this), background = argb(String(color)); call('window', 'background', this.id, background); windowState.background = background; }
    getBounds() { return { ...state(this).bounds }; }
    setBounds(bounds) { resize(this, bounds, false, 'setBounds'); }
    getContentBounds() { return { ...state(this).content }; }
    setContentBounds(bounds) { resize(this, bounds, true, 'setContentBounds'); }
    getSize() { const { width, height } = state(this).bounds; return [width, height]; }
    setSize(width, height) { resize(this, { width, height }, false); }
    getContentSize() { const { width, height } = state(this).content; return [width, height]; }
    setContentSize(width, height) { resize(this, { width, height }, true); }
    getPosition() { const { x, y } = state(this).bounds; return [x, y]; }
    setPosition(x, y) { resize(this, { x, y }, false, 'setPosition'); }
    center() { state(this); call('window', 'center', this.id); }
    getMinimumSize() { return [...state(this).min]; }
    setMinimumSize(width, height) { const windowState = state(this), min = [int(width, 'width'), int(height, 'height')]; call('window', 'limits', this.id, ...min, ...windowState.max); windowState.min = min; }
    getMaximumSize() { return [...state(this).max]; }
    setMaximumSize(width, height) { const windowState = state(this), max = [int(width, 'width'), int(height, 'height')]; call('window', 'limits', this.id, ...windowState.min, ...max); windowState.max = max; }
    #flag(key, value) { const windowState = state(this); call('window', key, this.id, !!value); windowState[key] = !!value; }
    isResizable() { return state(this).resizable; }
    setResizable(resizable) { this.#flag('resizable', resizable); }
    isMovable() { return state(this).movable; }
    setMovable(movable) { this.#flag('movable', movable); }
    isMinimizable() { return state(this).minimizable; }
    setMinimizable(minimizable) { this.#flag('minimizable', minimizable); }
    isMaximizable() { return state(this).maximizable; }
    setMaximizable(maximizable) { this.#flag('maximizable', maximizable); }
    isClosable() { return state(this).closable; }
    setClosable(closable) { this.#flag('closable', closable); }
    isAlwaysOnTop() { return state(this).alwaysOnTop; }
    setAlwaysOnTop(flag, level = 'floating', relativeLevel = 0) {
      const windowState = state(this), value = flag ? Math.min(Math.max((Object.hasOwn(levels, level) ? levels[level] : 0) + int(relativeLevel, 'relativeLevel'), -2147483643), 2147483630) : 0;
      call('window', 'alwaysOnTop', this.id, value);
      if (windowState.alwaysOnTop !== (windowState.alwaysOnTop = value !== 0)) this.emit('always-on-top-changed', event(), value !== 0);
    }
    minimize() { state(this).minimized = true; call('window', 'minimize', this.id); }
    isMinimized() { return state(this).minimized; }
    maximize() { state(this).maximized = true; call('window', 'maximize', this.id); }
    unmaximize() { state(this).maximized = false; call('window', 'unmaximize', this.id); }
    isMaximized() { return state(this).maximized; }
    restore() { state(this).minimized = false; call('window', 'restore', this.id); }
    isNormal() { const windowState = state(this); return !windowState.minimized && !windowState.maximized && !windowState.fullscreen; }
    getNormalBounds() { const windowState = state(this); return { ...(this.isNormal() ? windowState.bounds : windowState.normal) }; }
    setFullScreen(flag) { state(this).fullscreen = !!flag; call('window', 'fullscreen', this.id, !!flag); }
    isFullScreen() { return state(this).fullscreen; }
    #focus() { state(this); for (const win of windows.values()) states.get(win).focused = win === this; states.get(this).visible = true; }
    show() { this.#focus(); call('window', 'show', this.id); }
    showInactive() { state(this).visible = true; call('window', 'showInactive', this.id); }
    hide() { Object.assign(state(this), { visible: false, focused: false }); call('window', 'hide', this.id); }
    isVisible() { return state(this).visible; }
    focus() { this.#focus(); call('window', 'focus', this.id); }
    blur() { state(this).focused = false; call('window', 'blur', this.id); }
    isFocused() { return state(this).focused; }
    setOpacity(opacity) { const windowState = state(this), value = Math.min(Math.max(num(opacity, 'opacity'), 0), 1); call('window', 'opacity', this.id, value); windowState.opacity = value; }
    getOpacity() { return state(this).opacity; }
    setHasShadow(hasShadow) { this.#flag('shadow', hasShadow); }
    hasShadow() { return state(this).shadow; }
    setIgnoreMouseEvents(ignore, { forward = false } = {}) { state(this); call('window', 'ignoreMouse', this.id, !!ignore, !!forward); }
    setVisibleOnAllWorkspaces(visible, { visibleOnFullScreen = false, skipTransformProcessType = false } = {}) {
      const windowState = state(this);
      if (__platformAvailable('app.setActivationPolicy') && !skipTransformProcessType) call('native.app.activationPolicy', visibleOnFullScreen ? 'accessory' : 'regular');
      call('window', 'workspaces', this.id, !!visible, !!visibleOnFullScreen);
      windowState.workspaces = !!visible;
    }
    isVisibleOnAllWorkspaces() { return state(this).workspaces; }
    setContentProtection(enable) { this.#flag('contentProtection', enable); }
    isContentProtected() { return state(this).contentProtection; }
    setFocusable(focusable) { this.#flag('focusable', focusable); }
    isFocusable() { return state(this).focusable; }
    setAspectRatio(aspectRatio, extraSize = {}) { state(this); call('window', 'aspectRatio', this.id, Math.max(num(aspectRatio, 'aspectRatio'), 0), int(extraSize.width ?? 0, 'width'), int(extraSize.height ?? 0, 'height')); }
    setProgressBar(progress, { mode } = {}) {
      state(this);
      const value = num(progress, 'progress');
      if (info.platform !== 'win32') return call('native.app.progress', value);
      call('window', 'progress', this.id, mode === 'none' ? -1 : mode === 'indeterminate' ? 2 : value);
    }
    flashFrame(flag) {
      const windowState = state(this);
      if (info.platform === 'win32') call('window', 'flash', this.id, !!flag);
      else if (flag) windowState.attention = call('native.app.attention', 'critical');
      else if (windowState.attention >= 0) { call('native.app.cancelAttention', windowState.attention); windowState.attention = -1; }
    }
    setSkipTaskbar(skip) { this.#flag('skipTaskbar', skip); }
    setMenu(menu) { state(this); if (menu !== null && !(menu instanceof nativeShell.Menu)) throw new TypeError('Invalid Menu'); }
    removeMenu() { state(this); }
    setVibrancy(type) {
      const windowState = state(this), value = material(type);
      call('window', 'vibrancy', this.id, value, windowState.effect);
      call('window', 'background', this.id, windowState.background ?? (value === null && !windowState.transparent ? '#fff' : '#0000'));
    }
    setParentWindow(parent) {
      const windowState = state(this);
      if (windowState.modal) throw Error('Can not be called for modal window');
      if (parent !== null && !(parent instanceof BaseWindow)) throw new TypeError('Expected a BaseWindow or null');
      for (let win = parent; win; win = win.getParentWindow()) if (win === this) throw Error('A window cannot be its own ancestor');
      call('window', 'parent', this.id, parent?.id ?? null);
      windowState.parent = parent?.id ?? 0;
    }
    getParentWindow() { return windows.get(state(this).parent) ?? null; }
    getChildWindows() { state(this); return [...windows.values()].filter(win => states.get(win).parent === this.id); }
    isModal() { return state(this).modal; }
    setKiosk(flag) { state(this).kiosk = !!flag; this.setFullScreen(flag); }
    isKiosk() { return state(this).kiosk; }
    // The simple form has no own Space in Electron. Here it is the native full screen.
    setSimpleFullScreen(flag) { state(this).simple = !!flag; this.setFullScreen(flag); }
    isSimpleFullScreen() { return state(this).simple; }
    setEnabled(enable) { this.#flag('enabled', enable); }
    isEnabled() { return state(this).enabled; }
    setFullScreenable(fullscreenable) { this.#flag('fullScreenable', fullscreenable); }
    isFullScreenable() { return state(this).fullScreenable; }
    setHiddenInMissionControl(hidden) { this.#flag('missionControl', hidden); }
    isHiddenInMissionControl() { return state(this).missionControl; }
    getBackgroundColor() { const windowState = state(this); return windowState.background === undefined ? windowState.transparent ? '#000000' : '#FFFFFF' : call('web.color', windowState.background) ?? '#FFFFFF'; }
    getContentView() { return this.contentView; }
    setContentView(view) { const windowState = state(this); if (view === windowState.view) return; browsers.replaceContentView(this, windowState.view, view); windowState.view = view; }
    getMediaSourceId() { state(this); return `window:${this.id}:0`; }
    isTabletMode() { state(this); return false; }
    setThumbarButtons() { state(this); return false; }
    setBackgroundMaterial() { state(this); }
    setShape() { state(this); }
    setTouchBar() { state(this); }
    previewFile() { state(this); }
    closeFilePreview() { state(this); }
    addTabbedWindow() { state(this); }
    selectNextTab() { state(this); }
    selectPreviousTab() { state(this); }
    showAllTabs() { state(this); }
    mergeAllWindows() { state(this); }
    moveTabToNewWindow() { state(this); }
    toggleTabBar() { state(this); }
    get tabbingIdentifier() { return state(this).tabbing; }
    get accessibleTitle() { const windowState = state(this); return windowState.accessibleTitle ?? windowState.title; }
    set accessibleTitle(title) {
      const current = state(this);
      current.accessibleTitle = String(title);
      call('window', 'accessibleTitle', this.id, current.accessibleTitle);
    }
    get excludedFromShownWindowsMenu() { return state(this).windowsMenu; }
    set excludedFromShownWindowsMenu(excluded) { this.#flag('windowsMenu', excluded); }
    static {
      const properties = { title: 'Title', resizable: 'Resizable', movable: 'Movable', minimizable: 'Minimizable', maximizable: 'Maximizable', closable: 'Closable', fullScreen: 'FullScreen', fullScreenable: 'FullScreenable', focusable: 'Focusable', visibleOnAllWorkspaces: 'VisibleOnAllWorkspaces', kiosk: 'Kiosk', documentEdited: 'DocumentEdited', simpleFullScreen: 'SimpleFullScreen', representedFilename: 'RepresentedFilename', shadow: ['hasShadow', 'setHasShadow'], menuBarVisible: ['isMenuBarVisible', 'setMenuBarVisibility'], autoHideMenuBar: ['isMenuBarAutoHide', 'setAutoHideMenuBar'] };
      for (const [name, value] of Object.entries(properties)) {
        const [get, set] = Array.isArray(value) ? value : [`${typeof this.prototype['is' + value] === 'function' ? 'is' : 'get'}${value}`, 'set' + value];
        Object.defineProperty(this.prototype, name, { get() { return this[get](); }, set(next) { this[set](next); }, configurable: true });
      }
    }
    static clearPersistedState() {}
    static getAllWindows() { return [...windows.values()]; }
    static fromId(id) { return windows.get(id) ?? null; }
    static getFocusedWindow() { for (const win of windows.values()) if (states.get(win).focused) return win; return null; }
  }
  class BrowserWindow extends BaseWindow {
    load(html) { return this.webContents._load('load', String(html), 'app://app/'); }
    loadFile(file, options) { return this.webContents.loadFile(file, options); }
    loadURL(url, options) { return this.webContents.loadURL(url, options); }
    reload() { this.webContents.reload(); }
    capturePage(rect) { return this.webContents.capturePage(rect); }
    getBrowserView() { state(this); return null; }
    getBrowserViews() { state(this); return []; }
    setBrowserView(view) { state(this); if (view != null) throw unsupportedViews(); }
    addBrowserView() { throw unsupportedViews(); }
    removeBrowserView() { throw unsupportedViews(); }
    setTopBrowserView() { throw unsupportedViews(); }
    getURL() { return this.webContents.getURL(); }
    send(channel, ...args) { this.webContents.send(channel, ...args); }
    openDevTools(options) { this.webContents.openDevTools(options); }
    closeDevTools() { this.webContents.closeDevTools(); }
    toggleDevTools() { this.webContents.toggleDevTools(); }
    isDevToolsOpened() { return this.webContents.isDevToolsOpened(); }
    isDevToolsFocused() { return this.webContents.isDevToolsFocused(); }
    get devToolsWebContents() { return this.webContents.devToolsWebContents; }
    inspectElement(x, y) { this.webContents.inspectElement(x, y); }
    inspectServiceWorker() { this.webContents.inspectServiceWorker(); }
    inspectSharedWorker() { this.webContents.inspectSharedWorker(); }
    setBackgroundThrottling(allowed) { this.webContents.setBackgroundThrottling(allowed); }
    getBackgroundThrottling() { return this.webContents.getBackgroundThrottling(); }
    focusOnWebView() { this.webContents.focus(); }
    blurWebView() { state(this); }
    showDefinitionForSelection() { state(this); }
    static fromBrowserView() { return null; }
    static getAllWindows() { return super.getAllWindows().filter(win => win instanceof BrowserWindow); }
    static fromId(id) { const win = super.fromId(id); return win instanceof BrowserWindow ? win : null; }
    static fromWebContents(webContents) { for (const win of windows.values()) if (win.webContents === webContents || webContents?.hostWebContents && win.webContents === webContents.hostWebContents) return win; return null; }
    static getFocusedWindow() { const win = super.getFocusedWindow(); return win instanceof BrowserWindow ? win : null; }
  }
  __platformWindowOverrides();
  const app = new events.EventEmitter();
  const accessibilityModes = ['nativeAPIs', 'webContents', 'inlineTextBoxes', 'extendedProperties', 'screenReader', 'html', 'labelImages', 'pdfPrinting'];
  const accessibilityClients = new Set();
  let accessibility = false, features = [], automatic = false;
  const setFeatures = (modes, auto = false) => {
    if (!Array.isArray(modes) || modes.some(mode => !accessibilityModes.includes(mode))) throw new TypeError('Invalid accessibility features');
    automatic = auto;
    features = accessibilityModes.filter(mode => modes.includes(mode));
    const enabled = features.includes('nativeAPIs') && features.includes('webContents');
    if (enabled === accessibility) return;
    accessibility = enabled;
    for (const win of windows.values()) if (win.webContents) call('window', 'accessibility', win.id, enabled);
    if (ready) app.emit('accessibility-support-changed', event(), enabled);
  };
  const accessibilityClient = (id, on) => {
    if (on) {
      accessibilityClients.add(id);
      if (!accessibility) setFeatures(accessibilityModes.slice(0, 5), true);
    } else if (accessibilityClients.delete(id) && !accessibilityClients.size && automatic) setFeatures([], true);
  };
  const event = () => ({ defaultPrevented: false, preventDefault() { this.defaultPrevented = true; } });
  const switches = new Map(info.argv.slice(1).flatMap(arg => { const match = /^--([^=]+)(?:=(.*))?$/s.exec(arg); return match ? [[match[1], match[2] ?? '']] : []; }));
  let quitting = false, name = info.appName, locale;
  const locales = () => locale ??= __platformAvailable('app.getLocale') ? call('native.app.locale', null) : info.locale;
  // As in Electron, an error of a listener does not stop the quit or the close.
  const notify = (target, name, ...args) => { try { target.emit(name, ...args); } catch (error) { hooks.report(error); } };
  const willQuit = () => {
    const will = event();
    notify(app, 'will-quit', will);
    if (will.defaultPrevented) { quitting = false; return; }
    notify(app, 'quit', event(), Number(process.exitCode ?? 0) | 0);
    quitApp();
  };
  const quit = () => {
    if (quitting) return;
    const before = event();
    notify(app, 'before-quit', before);
    if (before.defaultPrevented) return;
    quitting = true;
    // The last window that closes calls willQuit().
    if (!windows.size) return willQuit();
    for (const win of windows.values()) win.close();
  };
  Object.assign(app, {
    whenReady: () => readyPromise, isReady: () => ready, quit,
    exit: (code = 0) => quitApp(code),
    relaunch: ({ args = info.argv.slice(1), execPath = info.execPath } = {}) => call('app.relaunch', [String(execPath), ...args.map(String)]),
    focus: ({ steal = false } = {}) => call('focus', !!steal),
    getAppPath: () => info.appPath,
    getPath: name => call('app.path', name),
    setPath: (name, path) => { call('app.setPath', name, path); if (name === 'userData') fs.mkdirSync(path, { recursive: true }); },
    getVersion: () => info.appVersion,
    getName: () => name,
    setName: value => { name = String(value); },
    getLocale: () => locales().languages[0] ?? locales().system,
    getSystemLocale: () => locales().system,
    getPreferredSystemLanguages: () => [...locales().languages],
    getLocaleCountryCode: () => locales().system.split('-').slice(1).find(part => /^[A-Z]{2}$/.test(part)) ?? '',
    commandLine: Object.freeze({
      appendSwitch: (key, value = '') => { switches.set(String(key), String(value)); },
      appendArgument: () => {},
      hasSwitch: key => switches.has(key),
      getSwitchValue: key => switches.get(key) ?? '',
      removeSwitch: key => { switches.delete(key); },
    }),
    disableHardwareAcceleration: () => {},
    isHardwareAccelerationEnabled: () => true,
    getFileIcon: electron.fileIcon,
    setAppUserModelId: id => { if (info.platform === 'win32') call('native.app.userModelId', String(id)); },
    setDesktopName() {},
    getAppMetrics: () => [{ pid: info.pid, type: 'Browser', creationTime: 0, cpu: { percentCPUUsage: 0, cumulativeCPUUsage: 0, idleWakeupsPerSecond: 0 }, memory: { workingSetSize: process.memoryUsage.rss() >> 10, peakWorkingSetSize: 0 } }],
    isPackaged: info.isPackaged, platform: info.platform,
    setAppPath: path => { info.appPath = String(path); },
    setVersion: version => { info.appVersion = String(version); },
    setAppLogsPath: path => { if (path != null) app.setPath('logs', path); fs.mkdirSync(app.getPath('logs'), { recursive: true }); },
    // omapp draws with Metal, Direct3D or Vulkan, and has no WebGL.
    getGPUFeatureStatus: () => ({ '2d_canvas': 'enabled', gpu_compositing: 'enabled', rasterization: 'enabled', multiple_raster_threads: 'enabled_on', video_decode: 'enabled', webgl: 'unavailable_off', webgl2: 'unavailable_off' }),
    async getGPUInfo(type) {
      if (type !== 'basic' && type !== 'complete') throw new Error("Invalid info type. Use 'basic' or 'complete'");
      if (!__platformAvailable('app.getGPUInfo')) return { auxAttributes: {}, gpuDevice: [] };
      const { device, model } = call('native.app.gpu'), [, name = model, major = '', minor = ''] = /^(\D+)(\d+),(\d+)$/.exec(model) ?? [];
      return { auxAttributes: {}, gpuDevice: [{ active: true, vendorId: /^Apple/.test(device) ? 0x106b : 0, deviceId: 0, deviceString: device }], machineModelName: name, machineModelVersion: major && `${major}.${minor}` };
    },
    getApplicationNameForProtocol: url => __platformAvailable('app.getApplicationNameForProtocol') ? call('native.app.protocolApp', String(url))?.name ?? '' : '',
    async getApplicationInfoForProtocol(url) {
      const found = __platformAvailable('app.getApplicationInfoForProtocol') ? call('native.app.protocolApp', String(url)) : null;
      if (!found) throw new Error('Unable to retrieve installation path to app');
      return { ...found, icon: await electron.fileIcon(found.path) };
    },
    resolveProxy: async url => call('web.proxy', String(url)),
    setProxy: async config => { call('web.proxy', null, { ...config }); },
    enableSandbox: () => { if (ready) throw new Error('app.enableSandbox() can only be called before app is ready'); },
    isAccessibilitySupportEnabled: () => accessibility,
    getAccessibilitySupportFeatures: () => features.slice(),
    setAccessibilitySupportEnabled: enabled => setFeatures(enabled ? accessibilityModes.slice(0, 4) : []),
    setAccessibilitySupportFeatures: modes => setFeatures(modes),
    // These do nothing: they tune Chromium.
    configureHostResolver() {}, disableDomainBlockingFor3DAPIs() {}, setClientCertRequestPasswordHandler() {}, configureWebAuthn() {}, startAppShimServer() {}, stopAppShimServer() {},
  });
  // An x64 build on Windows on Arm runs under emulation.
  Object.defineProperty(app, 'runningUnderARM64Translation', { get: () => info.platform === 'win32' && call('native.app.translated', null), enumerable: true });
  Object.defineProperty(app, 'accessibilitySupportEnabled', { get: app.isAccessibilitySupportEnabled, set: app.setAccessibilitySupportEnabled, enumerable: true });
  Object.defineProperty(app, 'name', { get: () => name, set: app.setName, enumerable: true });
  Object.defineProperty(app, 'hasWindows', { get: () => windows.size > 0, enumerable: true });
  nativeShell.bindApp?.(app, info.appName, () => BaseWindow.getFocusedWindow(), () => { for (const win of windows.values()) win.webContents?._listen(); });
  if (role === 'main' && workers.api.isMainThread) internal.__omappStart = options => {
    if (!options || typeof options !== 'object') return;
    const handlers = [['ready', 'ready'], ['activate', 'activate'], ['windowClose', 'window-close']];
    for (const name of [...handlers.map(([name]) => name), 'fetch']) {
      if (options[name] !== undefined && typeof options[name] !== 'function') throw new TypeError(`Expected a function for ${name}`);
    }
    if (options.fetch !== undefined) servers.serve(options);
    let onReady;
    for (const [name, event] of handlers) {
      const handler = options[name];
      if (handler === undefined) continue;
      const listener = () => {
        const result = handler.call(options, app);
        if (result && typeof result.then === 'function') internal.__omappTrackModule(Promise.resolve(result));
      };
      if (name === 'ready') {
        if (ready) onReady = listener;
        else app.once(event, listener);
      } else app.on(event, listener);
    }
    onReady?.();
  };
  // As in Electron, `before-input-event` comes first and can stop the menu accelerators.
  internal.__omappBeforeInput = (id, input) => {
    const prevented = event(), win = windows.get(id);
    try { win?.webContents.emit('before-input-event', prevented, input); } catch (error) { hooks.report(error); }
    if (prevented.defaultPrevented || !win || win.isDestroyed() || pages.get(win.webContents).ignoreMenu) return prevented.defaultPrevented;
    try { return nativeShell.accelerate?.(input, win) ?? false; } catch (error) { hooks.report(error); return true; }
  };
  internal.__omappWillChange = (id, [kind, x, y, width, height]) => {
    const prevented = event(), move = kind === 'move';
    try { windows.get(id)?.emit(move ? 'will-move' : 'will-resize', prevented, { x, y, width, height }, ...move ? [] : [{ edge: kind }]); } catch (error) { hooks.report(error); }
    return prevented.defaultPrevented;
  };
  const dispatch = (name, id, data) => {
    const win = windows.get(id);
    if (name === 'will-finish-launching') app.emit(name);
    else if (name === 'accessibilityClient' && (id === 0 || win)) accessibilityClient(id, data);
    else if (name === 'ready') { ready = true; resolveReady(); app.emit('ready', event(), {}); }
    else if (name === 'closed') { if (win) closed(win); }
    else if (name === 'protocol') electron.serve(id, data);
    else if (name === 'webRequest') browsers.webRequest(id, data, window => windows.get(window)?.webContents);
    else if (name === 'resize') win?.contentView.setBounds({ x: 0, y: 0, ...data });
    else if (name === 'state') {
      const windowState = win && states.get(win);
      if (!windowState) return;
      const old = windowState.native ?? { ...data, focused: false }, [x, y, width, height] = data.frame, [left, top, innerWidth, innerHeight] = data.content;
      windowState.native = data;
      // A state from before the last setBounds() keeps the bounds of that call.
      if (!(data.sized < windowState.sized)) Object.assign(windowState, { bounds: { x, y, width, height }, content: { x: left, y: top, width: innerWidth, height: innerHeight } });
      Object.assign(windowState, { minimized: data.minimized, maximized: data.maximized, fullscreen: data.fullscreen, visible: data.visible, focused: data.focused });
      const resized = old.frame[2] !== width || old.frame[3] !== height;
      // Record normal bounds only on moves or completed live resizes. Zoom and fullscreen transitions report
      // intermediate frames.
      if (win.isNormal() && !data.resizing && (old.resizing || !resized)) windowState.normal = { x, y, width, height };
      win.contentView.setBounds({ x: 0, y: 0, width: innerWidth, height: innerHeight });
      for (const [key, on, off] of [['minimized', 'minimize', 'restore'], ['maximized', 'maximize', 'unmaximize'], ['fullscreen', 'enter-full-screen', 'leave-full-screen'], ['visible', 'show', 'hide']])
        if (old[key] !== data[key]) win.emit(data[key] ? on : off);
      if (resized) win.emit('resize');
      if (!data.resizing && (resized || old.resizing)) win.emit('resized');
      if (old.frame[0] !== x || old.frame[1] !== y) { win.emit('move'); win.emit('moved'); }
      if (old.focused !== data.focused) { const kind = data.focused ? 'focus' : 'blur'; win.emit(kind); app.emit('browser-window-' + kind, event(), win); }
    }
    else if (name === 'close') win?.close();
    else if (name === 'html-full-screen') win?.emit(data ? 'enter-html-full-screen' : 'leave-html-full-screen');
    else if (name === 'title') {
      if (!win) return;
      const updated = event();
      win.webContents._event('title', data);
      win.emit('page-title-updated', updated, data, true);
      if (!updated.defaultPrevented) { states.get(win).title = data; call('window', 'title', id, data); }
    }
    else if (name === 'loaded' || name === 'failed' || name === 'committed' || name === 'in-page') win?.webContents._event(name, data);
    else if (name === 'navigate') {
      if (!win) return;
      if (data.reload) return call('window', 'load', id, pages.get(win.webContents).html, 'page', data.token);
      const { url } = data, frame = win.webContents.mainFrame, details = Object.assign(event(), { url, isSameDocument: false, isMainFrame: true, frame, initiator: frame });
      try { win.webContents.emit('will-navigate', details, url, false, true, info.pid, win.webContents.id); } catch (error) { hooks.report(error); }
      if (win.isDestroyed()) return;
      if (!details.defaultPrevented && data.allowed) call('window', 'loadFile', id, url, 'page', data.token);
      else {
        if (data.token) call('window', 'cancelNavigation', id, data.token);
        if (!details.defaultPrevented) console.warn(`omapp: a page can't go to ${url}. Call shell.openExternal() in a will-navigate listener`);
      }
    }
    else if (name === 'context-menu') win?.webContents.emit('context-menu', event(), { ...data, frame: win.webContents.mainFrame });
    else if (name === 'download') { if (win) saveDownload(win.webContents, win, data.url, data.name, data.type, data.file); else if (data.file) fs.rm(data.file, { force: true }, () => {}); }
    else if (name === 'input-event') win?.webContents.emit('input-event', event(), data);
    else if (name === 'webview') { if (win) webview(win, data); }
    else if (name === 'permission') {
      if (!win) return;
      const [id, kind, permission, details] = data, url = win.webContents.getURL(), origin = URL.parse(url)?.origin;
      browsers.askPermission(kind, win.webContents, permission, { ...details, requestingUrl: url, isMainFrame: true, securityOrigin: origin && origin !== 'null' ? origin + '/' : url }, granted => deliver(win, 'permission', id, granted));
    }
    else if (name === 'file-picker') { if (win) pickFiles(win, data); }
    else if (name === 'select-popup') {
      if (!win) return;
      let picked = -1;
      const zoom = win.webContents.getZoomFactor();
      globalThis.__omapp.Menu.buildFromTemplate(data.items.map((item, index) => item ? { label: item[0], type: 'checkbox', checked: index === data.selected, enabled: !item[1], click() { picked = index; } } : { type: 'separator' }))
        .popup({ x: data.x * zoom, y: data.y * zoom, minWidth: data.width * zoom, positioningItem: data.selected, callback: () => deliver(win, 'selectPicked', data.id, picked) });
    }
    else if (name === 'menu-closed') nativeShell.menuClosed?.(data);
    else if (name === 'activate') app.emit('activate', event(), !!data);
    else if (name === 'open-url' || name === 'open-file') app.emit(name, event(), data);
    else if (name === 'before-quit') quit();
    else if (name === 'executed') {
      // A page can forge executed messages. Settle only its own window's pending executeJavaScript call.
      const request = captures.get(data.request);
      if (request?.win !== id || request.op !== 'execute') return;
      captures.delete(data.request);
      const result = parse(data.data);
      if (result.error !== undefined) request.reject(new Error(result.error)); else request.resolve(workers.codec.decode(result.value, () => []));
    }
    else if (name === 'captured') {
      const request = captures.get(data.id);
      captures.delete(data.id);
      if (data.error) return request?.reject(new Error(data.error));
      const bytes = Uint8Array.fromBase64(data.png);
      request?.resolve(electron.nativeImage.createFromBuffer(bytes));
    }
  };
  // As in Electron, an error of a listener goes to `uncaughtException` and the app goes on.
  internal.__omappEvent = (name, id, data) => { try { dispatch(name, id, data); } catch (error) { hooks.report(error); } settle(); };
  const abortError = signal => Object.assign(new Error('The operation was aborted', { cause: signal.reason }), { name: 'AbortError', code: 'ABORT_ERR' });
  const later = (schedule, cancel, value, { signal, ref = true } = {}) => new Promise((resolve, reject) => {
    if (signal?.aborted) return reject(abortError(signal));
    const abort = () => { cancel(handle); reject(abortError(signal)); };
    const handle = schedule(() => { signal?.removeEventListener('abort', abort); resolve(value); });
    if (!ref) handle.unref();
    signal?.addEventListener('abort', abort, { once: true });
  });
  const illegal = Symbol();
  class Scheduler {
    #brand;
    constructor(key) { if (key !== illegal) throw Object.assign(new TypeError('Illegal constructor'), { code: 'ERR_ILLEGAL_CONSTRUCTOR' }); }
    static #check(value) { if (!(#brand in Object(value))) throw Object.assign(new TypeError('Value of "this" must be of type Scheduler'), { code: 'ERR_INVALID_THIS' }); }
    yield() { Scheduler.#check(this); return timerModule.promises.setImmediate(); }
    wait(delay, options) { Scheduler.#check(this); return timerModule.promises.setTimeout(delay, undefined, options); }
  }
  const timerModule = { setTimeout, clearTimeout, setInterval, clearInterval, setImmediate, clearImmediate, promises: {
    setTimeout: (delay, value, options) => later(fn => setTimeout(fn, delay), clearTimeout, value, options),
    setImmediate: (value, options) => later(setImmediate, clearImmediate, value, options),
    async *setInterval(delay = 1, value, { signal, ref = true } = {}) {
      if (signal?.aborted) throw abortError(signal);
      let ticks = 0, wake = null;
      const abort = () => wake?.(), id = setInterval(() => { ticks++; wake?.(); }, delay);
      if (!ref) id.unref();
      signal?.addEventListener('abort', abort, { once: true });
      try { for (;;) { if (!ticks) await new Promise(resolve => { wake = resolve; }); wake = null; if (signal?.aborted) throw abortError(signal); ticks--; yield value; } }
      finally { clearInterval(id); signal?.removeEventListener('abort', abort); }
    },
    scheduler: new Scheduler(illegal),
  } };
  setTimeout[node.util.promisify.custom] = timerModule.promises.setTimeout;
  setImmediate[node.util.promisify.custom] = timerModule.promises.setImmediate;
  const outOfRange = (name, value) => Object.assign(new RangeError(`The value of "${name}" is out of range. It must be >= 1 && <= 9007199254740991. Received ${value}`), { code: 'ERR_OUT_OF_RANGE' });
  class RecordableHistogram {
    #counts = new Map(); #count = 0; #min = 9223372036854776000; #max = 0; #sum = 0; #squares = 0; #last;
    get count() { return this.#count; }
    get min() { return this.#min; }
    get max() { return this.#max; }
    get mean() { return this.#count ? this.#sum / this.#count : NaN; }
    get stddev() { return this.#count ? Math.sqrt(Math.max(0, this.#squares / this.#count - (this.#sum / this.#count) ** 2)) : NaN; }
    get exceeds() { return 0; }
    get countBigInt() { return BigInt(this.#count); }
    get minBigInt() { return BigInt(this.#min); }
    get maxBigInt() { return BigInt(this.#max); }
    get exceedsBigInt() { return 0n; }
    percentile(percentile) {
      if (!(percentile > 0 && percentile <= 100)) throw Object.assign(new RangeError(`The value of "percentile" is out of range. It must be > 0 && <= 100. Received ${percentile}`), { code: 'ERR_OUT_OF_RANGE' });
      let seen = 0;
      for (const value of [...this.#counts.keys()].sort((a, b) => a - b)) if ((seen += this.#counts.get(value)) >= percentile / 100 * this.#count) return Math.max(this.#min, Math.min(value, this.#max));
      return 0;
    }
    percentileBigInt(percentile) { return BigInt(this.percentile(percentile)); }
    get percentiles() {
      if (!this.#count) return new Map([[100, 0]]);
      const map = new Map([[0, this.#min]]);
      for (let i = 1; i < 64; i++) { const percentile = 100 - 100 / 2 ** i, value = this.percentile(percentile); map.set(percentile, value); if (value >= this.#max) break; }
      return map.set(100, this.#max);
    }
    get percentilesBigInt() { return new Map([...this.percentiles].map(([percentile, value]) => [percentile, BigInt(value)])); }
    record(value) {
      if (typeof value !== 'number' && typeof value !== 'bigint') throw Object.assign(new TypeError(`The "val" argument must be of type number or bigint. Received ${value === null ? 'null' : typeof value}`), { code: 'ERR_INVALID_ARG_TYPE' });
      value = Number(value);
      if (!Number.isSafeInteger(value) || value < 1) throw outOfRange('val', value);
      const step = value < 2048 ? 1 : 2 ** (Math.floor(Math.log2(value)) - 10), key = Math.round(value / step) * step;
      this.#counts.set(key, (this.#counts.get(key) ?? 0) + 1);
      this.#count++; this.#sum += value; this.#squares += value * value;
      if (value < this.#min) this.#min = value;
      if (value > this.#max) this.#max = value;
    }
    recordDelta() { const now = process.hrtime.bigint(); if (this.#last !== undefined) this.record(Number(now - this.#last) || 1); this.#last = now; }
    add(other) {
      for (const [value, count] of other.#counts) this.#counts.set(value, (this.#counts.get(value) ?? 0) + count);
      this.#count += other.#count; this.#sum += other.#sum; this.#squares += other.#squares; this.#min = Math.min(this.#min, other.#min); this.#max = Math.max(this.#max, other.#max);
    }
    reset() { this.#counts.clear(); this.#count = this.#sum = this.#squares = this.#max = 0; this.#min = 9223372036854776000; this.#last = undefined; }
  }
  const monitorEventLoopDelay = ({ resolution = 10 } = {}) => {
    if (!Number.isSafeInteger(resolution) || resolution < 1) throw outOfRange('options.resolution', resolution);
    const histogram = new RecordableHistogram();
    let timer = null, last = 0;
    return Object.assign(histogram, {
      enable() { if (timer) return false; last = performance.now(); timer = setInterval(() => { const now = performance.now(); histogram.record(Math.max(1, Math.round((now - last - resolution) * 1e6))); last = now; }, resolution); return true; },
      disable() { if (!timer) return false; clearInterval(timer); timer = null; return true; },
    });
  };
  const perf_hooks = { performance, PerformanceEntry, PerformanceMark, PerformanceMeasure, PerformanceObserver, PerformanceObserverEntryList, createHistogram: () => new RecordableHistogram(), monitorEventLoopDelay, eventLoopUtilization: performance.eventLoopUtilization, timerify: performance.timerify,
    constants: { NODE_PERFORMANCE_GC_MAJOR: 4, NODE_PERFORMANCE_GC_MINOR: 1, NODE_PERFORMANCE_GC_MINOR_MARK_SWEEP: 2, NODE_PERFORMANCE_GC_INCREMENTAL: 8, NODE_PERFORMANCE_GC_WEAKCB: 16, NODE_PERFORMANCE_GC_FLAGS_NO: 0, NODE_PERFORMANCE_GC_FLAGS_CONSTRUCT_RETAINED: 2, NODE_PERFORMANCE_GC_FLAGS_FORCED: 4, NODE_PERFORMANCE_GC_FLAGS_SYNCHRONOUS_PHANTOM_PROCESSING: 8, NODE_PERFORMANCE_GC_FLAGS_ALL_AVAILABLE_GARBAGE: 16, NODE_PERFORMANCE_GC_FLAGS_ALL_EXTERNAL_MEMORY: 32, NODE_PERFORMANCE_GC_FLAGS_SCHEDULE_IDLE: 64 } };
  // A context is a bare global of this VM, as for ShadowRealm. Its globals and the properties of the sandbox are copied both ways around each run.
  const vm = once(() => {
    const contexts = new WeakMap(), named = options => typeof options === 'string' ? options : options?.filename;
    const source = (code, options) => { const filename = named(options); return filename ? `${code}\n//# sourceURL=${filename}` : String(code); };
    const objectArg = (name, value) => { if (typeof value !== 'object' || value === null) throw invalid(name, 'object', value); };
    const createContext = (sandbox = {}) => {
      objectArg('contextObject', sandbox);
      if (contexts.has(sandbox)) return sandbox;
      if (disabled.has('jsExecute')) throw Object.assign(new Error('vm contexts need the jsExecute feature. Add "jsExecute" to "features" in package.json'), { code: 'ERR_FEATURE_UNAVAILABLE_ON_PLATFORM' });
      const run = call('web.realm', moduleLoader), global = run('globalThis');
      contexts.set(sandbox, { run, global, own: new Set(Object.getOwnPropertyNames(global)) });
      return sandbox;
    };
    const enter = (context, work) => {
      const realm = contexts.get(context);
      if (!realm) throw invalid('contextifiedObject', 'vm.Context', context);
      for (const key of Object.keys(context)) realm.global[key] = context[key];
      try { return work(realm); } finally { for (const key of Object.getOwnPropertyNames(realm.global)) if (!realm.own.has(key) || Object.hasOwn(context, key)) context[key] = realm.global[key]; }
    };
    const runInContext = (code, context, options) => enter(context, realm => realm.run(source(code, options)));
    const runInThisContext = (code, options) => (0, eval)(source(code, options));
    const runInNewContext = (code, sandbox, options) => runInContext(code, createContext(sandbox), options);
    class Script {
      #code;
      constructor(code, options) { this.#code = source(code, options); this.cachedDataRejected = false; }
      runInThisContext() { return (0, eval)(this.#code); }
      runInContext(context) { return enter(context, realm => realm.run(this.#code)); }
      runInNewContext(sandbox) { return this.runInContext(createContext(sandbox)); }
      createCachedData() { return node.Buffer.alloc(0); }
    }
    const compileFunction = (code, params = [], { parsingContext, contextExtensions = [], filename } = {}) => {
      const text = `(function(){${contextExtensions.map((_, i) => `with(arguments[${i}])`).join('')}return function(${params.join(',')}) {\n${code}\n}})`;
      const make = compiled => compiled.apply(undefined, contextExtensions);
      return parsingContext ? enter(parsingContext, realm => make(realm.run(source(text, filename)))) : make((0, eval)(source(text, filename)));
    };
    const isContext = value => { objectArg('object', value); return contexts.has(value); };
    return { Script, createScript: (code, options) => new Script(code, options), createContext, isContext, runInContext, runInNewContext, runInThisContext, compileFunction, constants: { USE_MAIN_CONTEXT_DEFAULT_LOADER: Symbol('USE_MAIN_CONTEXT_DEFAULT_LOADER'), DONT_CONTEXTIFY: Symbol('DONT_CONTEXTIFY') } };
  });
  const compat = once(() => installCompat(events.EventEmitter, stream, pollWeb.EventSource, { get: codec.asyncContext, set: codec.setAsyncContext, track: () => { tracked = true; } }));
  const crypto = once(() => Object.defineProperties({ ...internal.__omappNodeCrypto }, Object.getOwnPropertyDescriptors(io().crypto)));
  const lazy = (target, key, get) => Object.defineProperty(target, key, { get, enumerable: true, configurable: true });
  // The keys keep their order, which `builtinModules` lists.
  const modules = {};
  for (const key of ['async_hooks', 'cluster', 'dgram', 'diagnostics_channel', 'http2', 'inspector', 'sea', 'tls', 'undici', 'v8']) lazy(modules, key, () => key === 'tls' ? netModule().tls : compat()[key]);
  lazy(events, 'EventEmitterAsyncResource', () => compat().EventEmitterAsyncResource);
  // `node:console` has `Console` also in pages, where the global console has not.
  Object.assign(modules, { console: nodeRole ? console : Object.assign(Object.create(console), { Console }), fs, path, os, process, events });
  lazy(modules, 'stream', stream);
  Object.assign(modules, { util: node.util, url: node.url, buffer: node.buffer, string_decoder: node.string_decoder, assert: node.assert, querystring: node.querystring });
  lazy(modules, 'dns', () => node.dns);
  modules.tty = node.tty;
  for (const [key, get] of [['zlib', () => io().zlib], ['readline', () => io().readline], ['crypto', crypto], ['child_process', () => childProcess().api], ['net', () => netModule().api], ['http', () => http().http], ['https', () => http().https]]) lazy(modules, key, get);
  Object.assign(modules, { worker_threads: workers.api, perf_hooks, timers: timerModule });
  lazy(modules, 'vm', vm);
  lazy(modules, 'sqlite', sqlite);
  lazy(modules, 'test', once(() => installTest({ assert: node.assert, process, inspect })));
  lazy(modules, 'ffi', ffi);
  lazy(modules, 'constants', once(() => Object.assign({}, os.constants.dlopen, os.constants.errno, os.constants.priority, os.constants.signals, fs.constants, crypto().constants)));
  const builtins = Object.defineProperties({}, Object.getOwnPropertyDescriptors(modules));
  Object.assign(builtins, { module: null, 'fs/promises': fs.promises });
  lazy(builtins, 'stream/promises', () => stream().promises);
  lazy(builtins, 'stream/consumers', () => stream().consumers);
  Object.assign(builtins, { 'stream/web': { ReadableStream, WritableStream, TransformStream, ByteLengthQueuingStrategy, CountQueuingStrategy, TextEncoderStream, TextDecoderStream, CompressionStream, DecompressionStream, ReadableStreamDefaultReader, ReadableStreamBYOBReader, ReadableStreamBYOBRequest, ReadableStreamDefaultController, ReadableByteStreamController, WritableStreamDefaultWriter, WritableStreamDefaultController, TransformStreamDefaultController }, 'timers/promises': timerModule.promises, 'util/types': node.util.types, 'path/posix': path.posix, 'path/win32': path.win32, 'assert/strict': node.assert.strict });
  lazy(builtins, 'readline/promises', () => io().readline.promises);
  lazy(builtins, 'dns/promises', () => node.dns.promises);
  lazy(builtins, 'inspector/promises', () => compat().inspectorPromises);
  const prefixed = new Set(['sqlite', 'ffi', 'sea', 'test']), isBuiltin = name => { name = String(name); const key = name.replace(/^node:/, ''); return Object.hasOwn(builtins, key) && (key !== name || !prefixed.has(key)); };
  const missingModule = name => Object.assign(new Error(`Cannot find module '${name}'`), { code: 'MODULE_NOT_FOUND' });
  const builtin = name => { const key = String(name).replace(/^node:/, ''); return key === 'electron' || key === 'omapp' ? globalThis.__omapp : key === 'node-pty' ? ptyModule().api : key === 'ws' ? http().ws : isBuiltin(name) ? builtins[key] : undefined; };
  const packaged = name => isBuiltin(name) || /^(node-pty|ws|undici|electron|omapp)(\/|$)/.test(name);
  const invalid = (name, type, value) => Object.assign(new TypeError(`The "${name}" argument must be of type ${type}. Received ${value === null ? 'null' : typeof value}`), { code: 'ERR_INVALID_ARG_TYPE' });
  // A bundled `require()` waits here while hooks run, so that the original `Module._load` loads the module of the build.
  let waiting = null;
  const loaders = internal.__omappLoaders = [], moduleCache = internal.__omappModuleCache = Object.create(null);
  class Module {
    constructor(id = '', parent) { Object.assign(this, { id, path: node.path.dirname(id), exports: {}, filename: null, loaded: false, children: [], paths: [] }); if (parent !== undefined) this.parent = parent; parent?.children?.push(this); }
    require(id) {
      if (typeof id !== 'string') throw invalid('id', 'string', id);
      if (id === '') throw Object.assign(new TypeError("The argument 'id' must be a non-empty string. Received ''"), { code: 'ERR_INVALID_ARG_VALUE' });
      return Module._load(id, this, false);
    }
    load(filename) { this.filename = filename; this.paths = Module._nodeModulePaths(node.path.dirname(filename)); const extension = node.path.extname(filename); (Module._extensions[Object.hasOwn(Module._extensions, extension) ? extension : '.js'])(this, filename); this.loaded = true; }
    _compile(content, filename) {
      content = String(content).replace(/^#!.*/, '');
      const require = makeRequire(this), dirname = node.path.dirname(filename);
      const wrapper = (0, eval)(`(function (exports, require, module, __filename, __dirname) { ${content}\n})\n//# sourceURL=${filename}`);
      return wrapper.call(this.exports, this.exports, require, this, filename, dirname);
    }
  }
  const makeRequire = module => Object.assign(id => module.require(id), { resolve: (request, options) => Module._resolveFilename(request, module, false, options), cache: moduleCache, main: process.mainModule, extensions: Module._extensions });
  Object.assign(Module, {
    _load(request, parent) {
      const filename = Module._resolveFilename(request, parent);
      const wait = waiting;
      if (wait?.request === request && wait.filename === filename) { waiting = null; return wait.loader.direct(wait.target); }
      if (packaged(filename)) { const value = builtin(filename); if (value !== undefined) return value; }
      for (const loader of loaders) { const id = loader.find(filename); if (id !== undefined) return loader.direct(id); }
      if (moduleCache[filename]) return moduleCache[filename].exports;
      if (diskModules && node.path.isAbsolute(filename)) return diskModules().requireFile(filename, parent);
      throw missingModule(request);
    },
    _resolveFilename(request, parent) {
      if (typeof request !== 'string') throw invalid('request', 'string', request);
      if (packaged(request)) return request;
      if (waiting?.request === request) return waiting.filename;
      if (parent?.filename) for (const loader of loaders) { const file = loader.resolved(parent.filename, request); if (file !== undefined) return file; }
      if (diskModules) return diskModules().resolveRequire(request, parent);
      throw missingModule(request);
    },
    _nodeModulePaths(from) {
      const paths = [];
      for (let folder = node.path.resolve(from); ; folder = node.path.dirname(folder)) {
        if (node.path.basename(folder) !== 'node_modules') paths.push(node.path.join(folder, 'node_modules'));
        if (node.path.dirname(folder) === folder) return paths;
      }
    },
    wrap(script) { return Module.wrapper[0] + script + Module.wrapper[1]; },
    createRequire(filename) {
      if (filename instanceof URL || /^file:/.test(filename)) filename = node.url.fileURLToPath(filename);
      return makeRequire(Object.assign(new Module(filename ?? ''), { filename: filename ?? null, loaded: true }));
    },
    // A built app has no source files to find, so this reads the folders on disk.
    findPackageJSON(specifier, base) {
      if (specifier instanceof URL) specifier = specifier.href;
      if (typeof specifier !== 'string') throw invalid('specifier', 'string or an instance of URL', specifier);
      const from = base === undefined ? undefined : base instanceof URL || /^file:/.test(base) ? node.url.fileURLToPath(base) : String(base);
      if (/^(?:file:|\.{0,2}\/|[A-Za-z]:[\\/])/.test(specifier) || node.path.isAbsolute(specifier)) {
        let folder = node.path.dirname(/^file:/.test(specifier) ? node.url.fileURLToPath(specifier) : node.path.resolve(from === undefined ? '' : node.path.dirname(from), specifier));
        for (; ; folder = node.path.dirname(folder)) { const file = node.path.join(folder, 'package.json'); if (node.fs.existsSync(file)) return file; if (node.path.dirname(folder) === folder) return undefined; }
      }
      if (from === undefined) throw Object.assign(new TypeError('The "base" argument must be given for a bare specifier'), { code: 'ERR_INVALID_ARG_TYPE' });
      const name = specifier.split('/').slice(0, specifier.startsWith('@') ? 2 : 1).join('/');
      for (const folder of Module._nodeModulePaths(node.path.dirname(from))) { const file = node.path.join(folder, name, 'package.json'); if (node.fs.existsSync(file)) return file; }
      return undefined;
    },
    // Customization hooks change how Node.js reads source files, and the modules of a bundle have none.
    register() {},
    runMain(file = process.argv[1]) { if (!diskModules) throw missingModule(file); diskModules().runMain(file); },
    registerHooks: hooks => diskModules ? diskModules().registerHooks(hooks) : { deregister() {} },
    syncBuiltinESMExports() {},
    constants: Object.freeze({ __proto__: null, compileCacheStatus: Object.freeze({ __proto__: null, FAILED: 0, ENABLED: 1, ALREADY_ENABLED: 2, DISABLED: 3 }) }),
    enableCompileCache(options) {
      if (compileCacheDir) return { status: 2, directory: compileCacheDir };
      if (env.NODE_DISABLE_COMPILE_CACHE === '1') return { status: 3, message: 'Disabled by NODE_DISABLE_COMPILE_CACHE' };
      const { directory = env.NODE_COMPILE_CACHE || path.join(os.tmpdir(), 'node-compile-cache'), readOnly = env.NODE_COMPILE_CACHE_READONLY === '1' } = options && typeof options === 'object' ? options : { directory: options };
      if (typeof directory !== 'string') throw invalid('directory', 'string', directory);
      const result = call('node.enableCompileCache', directory, !!readOnly);
      compileCacheDir = result.directory;
      return result;
    },
    flushCompileCache() { if (compileCacheDir) call('node.flushCompileCache'); },
    getCompileCacheDir: () => compileCacheDir,
    getSourceMapsSupport: () => ({ __proto__: null, enabled: false, nodeModules: false, generatedCode: false }),
    setSourceMapsSupport(enabled) { if (typeof enabled !== 'boolean') throw node.typeError('enabled', 'of type boolean', enabled); },
    findSourceMap() {},
    Module, builtinModules: Object.keys(builtins).map(name => prefixed.has(name) ? 'node:' + name : name), isBuiltin, _cache: moduleCache, _pathCache: Object.create(null),
    wrapper: ['(function (exports, require, module, __filename, __dirname) { ', '\n});'], globalPaths: [],
    _extensions: Object.assign(Object.create(null), {
      '.js': (module, filename) => module._compile(node.fs.readFileSync(filename, 'utf8'), filename),
      '.json': (module, filename) => { module.exports = JSON.parse(node.fs.readFileSync(filename, 'utf8').replace(/^\uFEFF/, '')); },
      '.node': (module, filename) => process.dlopen(module, node.path.toNamespacedPath(filename)),
    }),
  });
  const moduleParents = new WeakMap();
  Object.defineProperties(Module.prototype, {
    isPreloading: { get: () => false },
    parent: { get() { return moduleParents.get(this); }, set(value) { moduleParents.set(this, value); } },
  });
  const nativeRequire = Module.prototype.require, nativeLoad = Module._load, nativeResolve = Module._resolveFilename;
  internal.__omappModulePrototype = Module.prototype;
  internal.__omappResolve = (request, parent) => Module._resolveFilename(request, parent, false);
  // Without hooks a bundled require() loads its module at once. With them it goes through `Module`, as in Node.js.
  internal.__omappRequireHook = (loader, target, request, parent) => {
    if (Module.prototype.require === nativeRequire && Module._load === nativeLoad && Module._resolveFilename === nativeResolve) {
      if (target !== undefined) return loader.direct(target);
      if (packaged(request)) { const value = builtin(request); if (value !== undefined) return value; }
    }
    const saved = waiting;
    waiting = target === undefined ? null : { loader, target, request, filename: packaged(request) ? request : loader.file(target) };
    try { return parent ? parent.require(request) : Module._load(request, null, false); } finally { waiting = saved; }
  };
  builtins.module = Module;
  if (nodeRole && !disabled.has('jsExecute')) diskModules = once(() => installLoader({ Module, fs, path, url: node.url, isBuiltin, builtin, bundled: file => loaders.some(loader => loader.find(file) !== undefined) }));
  if (nodeRole && env.NODE_COMPILE_CACHE) Module.enableCompileCache();
  const webFrame = Object.freeze({
    getZoomFactor: () => hooks.frame ? call('bridge.zoom', false) : 1,
    getZoomLevel: () => hooks.frame ? call('bridge.zoom', true) : 0,
    setZoomFactor: factor => hooks.frame?.('setZoomFactor', factor),
    setZoomLevel: level => hooks.frame?.('setZoomLevel', level),
    setVisualZoomLevelLimits() {},
    insertCSS: (css, options) => hooks.frame?.('_insertCSS', String(css), options) ?? '',
    removeInsertedCSS: key => hooks.frame?.('_removeInsertedCSS', String(key))
  });
  process.getBuiltinModule = name => isBuiltin(name) ? builtins[String(name).replace(/^node:/, '')] : undefined;
  // After all scripts, the main context and the workers of `node:worker_threads` get the global names of Node.js v26,
  // enumerable only where Node.js has them enumerable. Internals stay as hidden names.
  if (nodeRole) internal.__omappNodeGlobals = () => {
    for (const name of ['addEventListener', 'removeEventListener', 'dispatchEvent', 'onerror', 'onunhandledrejection', 'onrejectionhandled', 'scheduler', 'TaskController', 'TaskSignal', 'TaskPriorityChangeEvent', 'PromiseRejectionEvent', 'NavigateEvent', 'NavigationCurrentEntryChangeEvent', 'NavigationDestination', 'FileSystemHandle', 'FileSystemFileHandle', 'FileSystemDirectoryHandle', 'FileSystemWritableFileStream', 'FileSystemSyncAccessHandle']) delete globalThis[name];
    const shown = new Set(['global', 'clearImmediate', 'setImmediate', 'clearInterval', 'clearTimeout', 'setInterval', 'setTimeout', 'queueMicrotask', 'structuredClone', 'atob', 'btoa', 'performance', 'fetch', 'crypto', 'navigator', 'sessionStorage']);
    for (const name of Object.getOwnPropertyNames(globalThis)) if (Object.getOwnPropertyDescriptor(globalThis, name).enumerable !== shown.has(name)) Object.defineProperty(globalThis, name, { enumerable: shown.has(name) });
  };
  if (info.node) internal.__omappFinish = () => { process.emit('beforeExit', Number(process.exitCode ?? 0) | 0); return internal.__omappAlive() ? -1 : finish(); };
  // Pages have one frame, so the frames are the main frames.
  const frameOf = matches => webContents.getAllWebContents().map(contents => contents.mainFrame).find(matches);
  const webFrameMain = Object.freeze({
    fromId: (processId, routingId) => frameOf(frame => frame.processId === processId && frame.routingId === routingId),
    fromFrameToken: (processId, token) => frameOf(frame => frame.processId === processId && frame.frameToken === token) ?? null,
  });
  const main = role === 'main' ? { app, BaseWindow, BrowserWindow, View: browsers.View, WebContentsView: browsers.WebContentsView, session: browsers.session, webContents, webFrameMain, protocol: electron.protocol, autoUpdater: electron.autoUpdater, desktopCapturer: electron.desktopCapturer, crashReporter: electron.crashReporter,
    TouchBar: electron.TouchBar, ShareMenu: electron.ShareMenu, pushNotifications: electron.pushNotifications, inAppPurchase: electron.inAppPurchase, ServiceWorkerMain: electron.ServiceWorkerMain, sharedTexture: electron.sharedTexture,
    // It shows no image.
    ImageView: class ImageView extends browsers.View { setImage() {} } } : {};
  const omapp = Object.defineProperties({ ...main, nativeImage: electron.nativeImage, ClipboardItem: electron.ClipboardItem, webFrame, ...nativeShell, ...bridge, ipcMain: role === 'main' ? bridge.ipcMain : undefined, ipcRenderer: role === 'main' ? undefined : bridge.ipcRenderer, terminal: typeof role === 'object' && 'preload' in role ? Object.freeze({ Session }) : undefined, serve: servers.serve, Glob: node.Glob }, Object.getOwnPropertyDescriptors(modules));
  for (const name of ['bindApp', 'poll', 'rpc', 'send', 'post', 'accelerate', 'menuKeys', 'menuClosed', ...role === 'main' ? [] : ['MessageChannelMain', 'MessagePortMain']]) delete omapp[name];
  Object.defineProperty(omapp, 'net', { value: electronNet, enumerable: true, writable: true, configurable: true });
  omapp.module = builtins.module;
  lazy(omapp, 'pty', () => ptyModule().api);
  lazy(omapp, 'ws', () => http().ws);
  if (role === 'main') lazy(omapp, 'utilityProcess', () => childProcess().utilityProcess);
  // An import of these fails at build time, but `require('electron')` reaches them only here.
  if (role === 'main') for (const name of ['BrowserView', 'contentTracing', 'netLog']) Object.defineProperty(omapp, name, { get() { throw new Error(`electron.${name} is not supported`); } });
  // An interface has its name as its tag, as in browsers. A clone finds platform objects by the tag.
  const TypedArray = Object.getPrototypeOf(Uint8Array), untagged = new Set([Object, Function, Array, Number, Boolean, String, Date, RegExp, Error]);
  for (const name of Object.getOwnPropertyNames(globalThis)) {
    const Type = Object.getOwnPropertyDescriptor(globalThis, name).value, proto = typeof Type === 'function' && Type.name === name && Type.prototype;
    if (proto && !untagged.has(Type) && !(proto instanceof Error) && !(proto instanceof TypedArray) && typeof proto[Symbol.toStringTag] !== 'string') Object.defineProperty(proto, Symbol.toStringTag, { value: name, configurable: true });
  }
  globalThis.__omapp = Object.freeze(omapp);
})();
