'use strict';
globalThis.__omappPlatform = (call, node, codec, soon, page) => {
  const codecBytes = globalThis.__omappBytes;
  globalThis.self = globalThis;
  const native = globalThis.__omappNow;
  delete globalThis.__omappNow;
  // Pages and workers keep the time in steps of 5 microseconds, so the base is a step too.
  const clock = call('web.platform.time'), base = node ? native() - clock.now : Math.round((native() - clock.now) * 200) / 200;
  const timeline = [], observers = new Map(), illegal = Symbol(), types = node ? ['function', 'mark', 'measure', 'resource'] : page ? ['mark', 'measure', 'navigation', 'paint', 'resource'] : ['mark', 'measure', 'resource'];
  // A first parameter with a default value gives the `length` 0 of Chrome to constructors that take a token.
  let setDuration;
  class PerformanceEntry {
    #name; #type; #start; #duration;
    constructor(token = undefined, name, type, start, duration) { if (token !== illegal) throw new TypeError('Illegal constructor'); this.#name = String(name); this.#type = type; this.#start = start; this.#duration = duration; }
    get name() { return this.#name; }
    get entryType() { return this.#type; }
    get startTime() { return this.#start; }
    get duration() { return this.#duration; }
    // Node.js adds the detail of marks, measures and function entries.
    toJSON() { return { name: this.name, entryType: this.entryType, startTime: this.startTime, duration: this.duration, ...node && 'detail' in this && { detail: this.detail } }; }
    static { setDuration = (entry, duration) => { entry.#duration = duration; }; }
  }
  // Network times that the runtime does not know are the fetch start, as for a resource that no connection served.
  class PerformanceResourceTiming extends PerformanceEntry {
    constructor(token, name, type, start, fields) {
      if (token !== illegal) throw new TypeError('Illegal constructor');
      super(illegal, name, type, start, fields.responseEnd - start);
      Object.assign(this, { initiatorType: 'other', nextHopProtocol: '', deliveryType: '', renderBlockingStatus: 'non-blocking', workerStart: 0, redirectStart: 0, redirectEnd: 0, fetchStart: start, domainLookupStart: start, domainLookupEnd: start, connectStart: start, secureConnectionStart: 0, connectEnd: start, requestStart: start, responseStart: start, transferSize: 0, encodedBodySize: 0, decodedBodySize: 0, responseStatus: 0, serverTiming: [] }, fields);
    }
    toJSON() { return { ...super.toJSON(), ...this }; }
  }
  class PerformanceNavigationTiming extends PerformanceResourceTiming {}
  class PerformancePaintTiming extends PerformanceEntry {
    constructor(token, name, start) { super(token, name, 'paint', start, 0); }
  }
  // As in Chrome, a page cannot use the names of the legacy `performance.timing` for marks.
  const reserved = new Set(page ? ['navigationStart', 'unloadEventStart', 'unloadEventEnd', 'redirectStart', 'redirectEnd', 'fetchStart', 'domainLookupStart', 'domainLookupEnd', 'connectStart', 'connectEnd', 'secureConnectionStart', 'requestStart', 'responseStart', 'responseEnd', 'domLoading', 'domInteractive', 'domContentLoadedEventStart', 'domContentLoadedEventEnd', 'domComplete', 'loadEventStart', 'loadEventEnd'] : []);
  class PerformanceMark extends PerformanceEntry {
    #detail;
    constructor(name, options = undefined) {
      if (!arguments.length) throw new TypeError("Failed to construct 'PerformanceMark': 1 argument required, but only 0 present.");
      name = String(name);
      if (reserved.has(name)) throw new DOMException(`'${name}' is part of the PerformanceTiming interface, and cannot be used as a mark name.`, 'SyntaxError');
      if (options != null && typeof options !== 'object') throw new TypeError("Failed to construct 'PerformanceMark': The provided value is not of type 'PerformanceMarkOptions'.");
      let { detail = null, startTime } = options ?? {};
      startTime = startTime === undefined ? performance.now() : Number(startTime);
      if (!Number.isFinite(startTime)) throw new TypeError(`The provided double value is non-finite.`);
      if (startTime < 0) throw new TypeError(`'${startTime}' is a negative value.`);
      super(illegal, name, 'mark', startTime, 0); this.#detail = detail === null ? null : structuredClone(detail);
    }
    get detail() { return this.#detail; }
  }
  class PerformanceMeasure extends PerformanceEntry {
    #detail;
    constructor(token = undefined, name, start, duration, detail) { super(token, name, 'measure', start, duration); this.#detail = detail; }
    get detail() { return this.#detail; }
  }
  // As in Chrome, lists are in the order of start times. The lists of a Node.js observer are in the order of the entries.
  const sorted = list => list.sort((a, b) => a.startTime - b.startTime), listed = node ? list => list : sorted;
  const select = (list, name, type) => list.filter(entry => (name === undefined || entry.name === String(name)) && (type === undefined || entry.entryType === type));
  class PerformanceObserverEntryList {
    #entries;
    constructor(token = undefined, entries) { if (token !== illegal) throw new TypeError('Illegal constructor'); this.#entries = entries; }
    getEntries() { return listed([...this.#entries]); }
    getEntriesByName(name, type = undefined) { if (!arguments.length) throw new TypeError("Failed to execute 'getEntriesByName' on 'PerformanceObserverEntryList': 1 argument required, but only 0 present."); return listed(select(this.#entries, name, type)); }
    getEntriesByType(type) { if (!arguments.length) throw new TypeError("Failed to execute 'getEntriesByType' on 'PerformanceObserverEntryList': 1 argument required, but only 0 present."); return listed(select(this.#entries, undefined, type)); }
  }
  // As in Chrome, the list of supported types is one frozen array.
  const supported = Object.freeze([...types]);
  class PerformanceObserver {
    #callback; #types = new Set(); #queue = []; #timer = null; #mode = null;
    static get supportedEntryTypes() { return supported; }
    constructor(callback) { if (typeof callback !== 'function') throw Object.assign(new TypeError('The "callback" argument must be of type function'), { code: 'ERR_INVALID_ARG_TYPE' }); this.#callback = callback; }
    observe(options = {}) {
      let { buffered = false, entryTypes, type } = options;
      if (entryTypes === undefined && type === undefined) throw new TypeError("Failed to execute 'observe' on 'PerformanceObserver': An observe() call must include either entryTypes or type arguments.");
      if (entryTypes !== undefined && type !== undefined) throw new TypeError("Failed to execute 'observe' on 'PerformanceObserver': An observe() call must not include both entryTypes and type arguments.");
      if (entryTypes !== undefined) {
        if (typeof entryTypes?.[Symbol.iterator] !== 'function' || typeof entryTypes !== 'object' && typeof entryTypes !== 'function') throw new TypeError("Failed to execute 'observe' on 'PerformanceObserver': The provided value cannot be converted to a sequence.");
        entryTypes = Array.from(entryTypes, String);
      }
      // As the standard says, an observer stays with the form of its first observe() call.
      const mode = entryTypes ? 'multiple' : 'single';
      if (this.#mode && this.#mode !== mode) throw new DOMException("Failed to execute 'observe' on 'PerformanceObserver': An observer cannot mix observe() calls with type and with entryTypes.", 'InvalidModificationError');
      if (entryTypes) this.#types.clear();
      for (const name of entryTypes ?? [String(type)]) if (types.includes(name)) this.#types.add(name);
      if (!this.#types.size) return;
      this.#mode = mode;
      observers.set(this, entry => { if (!this.#types.has(entry.entryType)) return; this.#queue.push(entry); this.#timer ??= setTimeout(() => { this.#timer = null; const list = this.takeRecords(); if (list.length) this.#callback(new PerformanceObserverEntryList(illegal, list), this); }, 0); });
      if (buffered && type) for (const entry of select(timeline, undefined, String(type))) observers.get(this)(entry);
    }
    disconnect() { observers.delete(this); this.#types.clear(); this.#queue = []; }
    takeRecords() { const list = this.#queue; this.#queue = []; return list; }
  }
  // As in Chrome, the timeline keeps 250 resource entries, but observers get all.
  let resources = 0, resourceLimit = 250;
  const record = entry => {
    if (entry.entryType !== 'resource' || resources++ < resourceLimit) timeline.push(entry);
    else if (resources === resourceLimit + 1) performance.dispatchEvent(new Event('resourcetimingbufferfull'));
    for (const notify of observers.values()) notify(entry);
    return entry;
  };
  globalThis.__omappInternal.__omappTiming = (type, name, start, fields) => record(type === 'paint' ? new PerformancePaintTiming(illegal, name, start) : new (type === 'navigation' ? PerformanceNavigationTiming : PerformanceResourceTiming)(illegal, name, type, start, fields));
  let timing;
  const at = value => {
    if (typeof value === 'number') { if (value < 0) throw new TypeError(`'${value}' is a negative time.`); return value; }
    // As in Chrome, a name of `performance.timing` gives its time.
    if (reserved.has(value)) {
      const time = timing[value];
      if (!time) throw new DOMException(`'${value}' is empty: either the event hasn't happened yet, or it would provide cross-origin timing information.`, 'InvalidAccessError');
      return time - timing.navigationStart;
    }
    const mark = timeline.findLast(entry => entry.entryType === 'mark' && entry.name === value);
    if (!mark) throw new DOMException(`The "${value}" performance mark has not been set`, 'SyntaxError');
    return mark.startTime;
  };
  const clear = (type, name) => { for (let i = timeline.length - 1; i >= 0; i--) if (timeline[i].entryType === type && (name === undefined || timeline[i].name === String(name))) timeline.splice(i, 1); };
  class PerformanceNodeEntry extends PerformanceEntry {
    #detail;
    constructor(name, start, duration, detail) { super(illegal, name, 'function', start, duration); this.#detail = detail; }
    get detail() { return this.#detail; }
  }
  const timerify = (fn, { histogram } = {}) => {
    if (typeof fn !== 'function') throw Object.assign(new TypeError(`The "fn" argument must be of type function. Received ${fn === null ? 'null' : `type ${typeof fn} (${String(fn)})`}`), { code: 'ERR_INVALID_ARG_TYPE' });
    const done = (start, args) => {
      const duration = performance.now() - start, entry = new PerformanceNodeEntry(fn.name, start, duration, args);
      histogram?.record(Math.max(1, Math.round(duration * 1e6)));
      for (const notify of observers.values()) notify(entry);
    };
    const timed = function(...args) {
      const start = performance.now(), result = new.target ? Reflect.construct(fn, args) : fn.apply(this, args);
      if (typeof result?.finally !== 'function') { done(start, args); return result; }
      return result.finally(() => done(start, args));
    };
    return Object.defineProperties(timed, { name: { value: `timerified ${fn.name}` }, length: { value: fn.length } });
  };
  const eventLoopUtilization = (first, second) => {
    let idle, active;
    if (second) { idle = first.idle - second.idle; active = first.active - second.active; }
    else {
      const time = call('node.loop');
      if (!time) return { idle: 0, active: 0, utilization: 0 };
      idle = time[0] - (first?.idle ?? 0); active = time[1] - time[0] - (first?.active ?? 0);
    }
    return { idle, active, utilization: active / (idle + active) };
  };
  class Performance extends EventTarget {
    constructor(token = undefined) { if (token !== illegal) throw new TypeError('Illegal constructor'); super(); }
    get timeOrigin() { return clock.origin; }
    // Pages and workers get times in steps of 5 µs, the finest step that the standard allows. Node.js has no steps.
    now() { return (node ? native() : native(1)) - base; }
    toJSON() { return { timeOrigin: this.timeOrigin }; }
    mark(name, options = undefined) {
      if (!arguments.length) throw node ? Object.assign(new TypeError('The "name" argument must be specified'), { code: 'ERR_MISSING_ARGS' }) : new TypeError("Failed to execute 'mark' on 'Performance': 1 argument required, but only 0 present.");
      return record(new PerformanceMark(name, options));
    }
    measure(name, start = undefined, end = undefined) {
      if (!arguments.length) throw node ? Object.assign(new TypeError('The "name" argument must be specified'), { code: 'ERR_MISSING_ARGS' }) : new TypeError("Failed to execute 'measure' on 'Performance': 1 argument required, but only 0 present.");
      let duration, detail = null;
      // Marks given as arguments are names, but Node.js also takes times. Members of the options can be times.
      const markOf = value => node && typeof value === 'number' ? value : String(value);
      if (end !== undefined) end = markOf(end);
      // As in WebIDL, null is empty options.
      if (start === null) start = undefined;
      else if (typeof start !== 'object') { if (start !== undefined) start = markOf(start); }
      else {
        let to; ({ detail = null, duration, end: to, start } = start);
        // As the standard says, options with times need a start or an end, and not all three, and no end mark.
        // Node.js takes any options.
        if (!node && (start !== undefined || to !== undefined || duration !== undefined || detail !== null)) {
          if (end !== undefined) throw new TypeError("Failed to execute 'measure' on 'Performance': If a non-empty PerformanceMeasureOptions object was passed, |end_mark| must not be passed.");
          if (start === undefined && to === undefined) throw new TypeError("Failed to execute 'measure' on 'Performance': If a non-empty PerformanceMeasureOptions object was passed, at least one of its 'start' or 'end' properties must be present.");
          if (start !== undefined && to !== undefined && duration !== undefined) throw new TypeError("Failed to execute 'measure' on 'Performance': If a non-empty PerformanceMeasureOptions object was passed, it must not have all of its 'start', 'duration', and 'end' properties defined");
        }
        end = to ?? end;
      }
      const to = end !== undefined ? at(end) : start !== undefined && duration !== undefined ? at(start) + Number(duration) : this.now();
      const from = start !== undefined ? at(start) : duration !== undefined ? to - Number(duration) : 0;
      return record(new PerformanceMeasure(illegal, String(name), from, to - from, detail === null ? null : structuredClone(detail)));
    }
    clearMarks(name = undefined) { clear('mark', name); }
    clearMeasures(name = undefined) { clear('measure', name); }
    clearResourceTimings() { clear('resource'); resources = 0; }
    setResourceTimingBufferSize(size) { if (!arguments.length) throw new TypeError("Failed to execute 'setResourceTimingBufferSize' on 'Performance': 1 argument required, but only 0 present."); resourceLimit = size >>> 0; }
    getEntries() { return sorted([...timeline]); }
    getEntriesByName(name, type = undefined) { if (!arguments.length) throw new TypeError("Failed to execute 'getEntriesByName' on 'Performance': 1 argument required, but only 0 present."); return sorted(select(timeline, name, type)); }
    getEntriesByType(type) { if (!arguments.length) throw new TypeError("Failed to execute 'getEntriesByType' on 'Performance': 1 argument required, but only 0 present."); return sorted(select(timeline, undefined, type)); }
  }
  globalThis.__omappInternal.__omappHandlers(Performance.prototype, ['resourcetimingbufferfull']);
  // Pages have the legacy `performance.timing` and `performance.navigation`, which read the navigation entry. Times
  // before the response are known from the start, and later ones are 0 until they happen.
  let legacy;
  if (page) {
    const entry = () => timeline.find(entry => entry.entryType === 'navigation'), early = new Set(['navigationStart', 'fetchStart', 'domainLookupStart', 'domainLookupEnd', 'connectStart', 'connectEnd', 'requestStart', 'responseStart', 'responseEnd', 'domLoading']);
    class PerformanceTiming {
      constructor(token = undefined) { if (token !== illegal) throw new TypeError('Illegal constructor'); }
      toJSON() { return Object.fromEntries([...reserved].map(name => [name, this[name]])); }
    }
    for (const name of reserved) Object.defineProperty(PerformanceTiming.prototype, name, Object.getOwnPropertyDescriptor({ get [name]() {
      const time = entry()?.[name === 'domLoading' ? 'responseEnd' : name] ?? 0;
      return time > 0 || early.has(name) ? Math.floor(clock.origin + time) : 0;
    } }, name));
    class PerformanceNavigation {
      constructor(token = undefined) { if (token !== illegal) throw new TypeError('Illegal constructor'); }
      get type() { return Math.max(0, ['navigate', 'reload', 'back_forward'].indexOf(entry()?.type)); }
      get redirectCount() { return 0; }
      toJSON() { return { type: this.type, redirectCount: this.redirectCount }; }
    }
    for (const [name, value] of Object.entries({ TYPE_NAVIGATE: 0, TYPE_RELOAD: 1, TYPE_BACK_FORWARD: 2, TYPE_RESERVED: 255 })) for (const target of [PerformanceNavigation, PerformanceNavigation.prototype]) Object.defineProperty(target, name, { value, enumerable: true });
    timing = new PerformanceTiming(illegal);
    const navigation = new PerformanceNavigation(illegal);
    Object.defineProperties(Performance.prototype, Object.getOwnPropertyDescriptors({ get timing() { return timing; }, get navigation() { return navigation; }, toJSON() { return { timeOrigin: this.timeOrigin, timing, navigation }; } }));
    for (const Type of [PerformanceTiming, PerformanceNavigation]) for (const key of Object.getOwnPropertyNames(Type.prototype)) if (key !== 'constructor') Object.defineProperty(Type.prototype, key, { enumerable: true });
    legacy = { PerformanceTiming, PerformanceNavigation };
  }
  // As in Chrome and Node.js, members of the prototype are enumerable.
  for (const Type of [Performance, PerformanceEntry, PerformanceMark, PerformanceMeasure, PerformanceObserver, PerformanceObserverEntryList]) for (const key of Object.getOwnPropertyNames(Type.prototype)) if (key !== 'constructor') Object.defineProperty(Type.prototype, key, { enumerable: true });
  Object.defineProperty(PerformanceObserver, 'supportedEntryTypes', { enumerable: true });
  const performance = new Performance(illegal);
  if (node) Object.assign(performance, { timerify, eventLoopUtilization });
  globalThis.__omappInternal.__omappTimingEnd = setDuration;
  // As in Chrome and Node.js, `performance` is a replaceable accessor of the global object.
  Object.defineProperty(globalThis, 'performance', { enumerable: true, configurable: true, ...Object.getOwnPropertyDescriptor({ get performance() { return performance; }, set performance(value) { Object.defineProperty(globalThis, 'performance', { value, writable: true, enumerable: true, configurable: true }); } }, 'performance') });
  for (const [name, value] of Object.entries({ Performance, PerformanceEntry, PerformanceMark, PerformanceMeasure, PerformanceObserver, PerformanceObserverEntryList, PerformanceResourceTiming, ...(page ? { PerformanceNavigationTiming, PerformancePaintTiming, ...legacy } : {}) })) {
    Object.defineProperty(globalThis, name, { value, writable: true, configurable: true });
    Object.defineProperty(value.prototype, Symbol.toStringTag, { value: name, configurable: true });
  }
  // `postTask()` and `yield()` run one task per turn of the event loop, the highest priority first. The
  // continuations of `yield()` go before the tasks of their priority, as in Chrome.
  const { AbortSignal, TaskSignal } = globalThis, later = globalThis.setTimeout, cancel = globalThis.clearTimeout;
  const ranks = ['user-blocking', 'user-visible', 'background'], queues = [[], [], [], [], [], []];
  const rankOf = value => { const rank = ranks.indexOf(String(value)); if (rank < 0) throw new TypeError(`'${value}' is not a valid task priority`); return rank; };
  let posted = false, order = 0, current = null;
  const next = () => {
    const queue = queues.find(queue => queue.length);
    if (!queue) return void (posted = false);
    const task = queue.shift();
    task.queued = false;
    if (queues.some(queue => queue.length)) soon(next); else posted = false;
    task.run();
  };
  const enqueue = task => { task.queued = true; queues[task.queue].push(task); if (!posted) { posted = true; soon(next); } };
  const post = (callback, rank, signal, delay, continuation) => new Promise((resolve, reject) => {
    if (signal?.aborted) return reject(signal.reason);
    const follows = rank === null && signal instanceof TaskSignal, extra = continuation ? 0 : 1;
    const task = { order: ++order, queue: 2 * (rank ?? (follows ? rankOf(signal.priority) : 1)) + extra, queued: false, rank, signal, timer: 0 };
    const unqueue = () => { if (task.queued) { const queue = queues[task.queue]; queue.splice(queue.indexOf(task), 1); task.queued = false; } };
    const move = () => {
      const queued = task.queued;
      unqueue();
      task.queue = 2 * rankOf(signal.priority) + extra;
      if (!queued) return;
      const queue = queues[task.queue], at = queue.findIndex(other => other.order > task.order);
      task.queued = true;
      if (at < 0) queue.push(task); else queue.splice(at, 0, task);
    };
    const done = () => { unqueue(); cancel(task.timer); signal?.removeEventListener('abort', abort); if (follows) signal.removeEventListener('prioritychange', move); };
    const abort = () => { done(); reject(signal.reason); };
    task.run = () => {
      done();
      current = task;
      Promise.resolve().then(() => { if (current === task) current = null; });
      try { resolve(callback()); } catch (error) { reject(error); }
    };
    signal?.addEventListener('abort', abort);
    if (follows) signal.addEventListener('prioritychange', move);
    if (delay > 0) task.timer = later(() => enqueue(task), delay); else enqueue(task);
  });
  globalThis.scheduler = Object.freeze({
    wait(delay, options = {}) {
      return new Promise((resolve, reject) => {
        const signal = options.signal;
        if (signal !== undefined && !(signal instanceof AbortSignal)) throw new TypeError('Invalid abort signal');
        signal?.throwIfAborted();
        const aborted = () => { cancel(timer); reject(signal.reason); };
        const timer = later(() => { signal?.removeEventListener('abort', aborted); resolve(); }, delay);
        signal?.addEventListener('abort', aborted, { once: true });
      });
    },
    postTask(callback, { priority, signal, delay = 0 } = {}) {
      if (typeof callback !== 'function') throw new TypeError('The callback must be a function');
      if (signal !== undefined && !(signal instanceof AbortSignal)) throw new TypeError('Invalid abort signal');
      return post(callback, priority === undefined ? null : rankOf(priority), signal, Number(delay) || 0, false);
    },
    // Like Chrome, a continuation keeps the priority and signal of the task that calls `yield()`.
    yield: () => post(() => {}, current ? current.rank : null, current?.signal, 0, true),
  });
  // Methods, so that they are not constructors.
  Object.assign(globalThis, {
    atob(value) {
      if (!arguments.length) throw new TypeError('Base64 data is required');
      value = `${value}`;
      try { return codec.decode(Uint8Array.fromBase64(value), 1); } catch { throw new DOMException('Invalid Base64 data', 'InvalidCharacterError'); }
    },
    btoa(value) {
      if (!arguments.length) throw new TypeError('Binary data is required');
      // One native call is faster for short text. The SIMD encoder of the engine wins above about 8000 characters.
      const text = `${value}`, base64 = text.length < 8192 ? codec.btoa(text) : /[^\x00-\xff]/.test(text) ? undefined : codec.encode(text, 1).toBase64();
      if (base64 === undefined) throw new DOMException('Expected a binary string', 'InvalidCharacterError');
      return base64;
    },
  });
  const Shared = globalThis.SharedArrayBuffer, codecs = new FinalizationRegistry(id => { try { call('web.platform.compression.close', id); } catch {} });
  const transform = (format, decompress) => {
    format = String(format);
    if (!['gzip', 'deflate', 'deflate-raw', ...decompress ? ['brotli'] : []].includes(format)) throw new TypeError('Invalid compression format');
    const state = { id: call('web.platform.compression.new', format, decompress) };
    codecs.register(state, state.id, state);
    const close = () => { if (state.id !== null) { call('web.platform.compression.close', state.id); state.id = null; codecs.unregister(state); } };
    const write = (data, controller, finish) => {
      // The first `.buffer` read of a new array makes JSC allocate an ArrayBuffer. Empty ones may be detached.
      const input = data instanceof ArrayBuffer ? new Uint8Array(data) : ArrayBuffer.isView(data) ? (data instanceof Uint8Array && data.length && Object.getPrototypeOf(data) === Uint8Array.prototype ? data : new Uint8Array(data.buffer, data.byteOffset, data.byteLength)) : null;
      if (!input || Shared && input.buffer instanceof Shared) { close(); throw new TypeError('Expected an ArrayBuffer or view'); }
      let offset = 0;
      try {
        // A call stops at 1 MB of output, so a small input that inflates much comes in parts.
        while (true) {
          const result = call('web.platform.compression.write', state.id, offset ? input.subarray(offset) : input, finish);
          offset += result.read;
          const output = codecBytes.decode(result.bytes);
          if (output.length) controller.enqueue(output);
          if (result.done) { if (offset < input.length) throw new Error('Trailing compressed data'); break; }
          if (offset < input.length || output.length === 1 << 20 || finish) continue;
          break;
        }
      } catch (error) { close(); throw new TypeError(error.message); }
    };
    return new TransformStream({
      transform(data, controller) { write(data, controller, false); },
      flush(controller) { try { write(new Uint8Array(), controller, true); } finally { close(); } },
      cancel: close,
    });
  };
  class CompressionStream {
    #stream;
    constructor(format) { this.#stream = transform(format, false); }
    get readable() { return this.#stream.readable; }
    get writable() { return this.#stream.writable; }
  }
  class DecompressionStream {
    #stream;
    constructor(format) { this.#stream = transform(format, true); }
    get readable() { return this.#stream.readable; }
    get writable() { return this.#stream.writable; }
  }
  class PromiseRejectionEvent extends Event {
    #promise; #reason;
    constructor(type, options) {
      const promise = options?.promise;
      if (promise === undefined) throw new TypeError(`Failed to construct 'PromiseRejectionEvent': ${arguments.length < 2 ? '2 arguments required, but only ' + arguments.length + ' present' : "Required member is undefined"}.`);
      super(type, options); this.#promise = promise; this.#reason = options.reason;
    }
    get promise() { return this.#promise; }
    get reason() { return this.#reason; }
  }
  for (const key of ['promise', 'reason']) Object.defineProperty(PromiseRejectionEvent.prototype, key, { enumerable: true });
  // The main process has no global dispatchEvent(), as in Node.js, and a page replaces it with the one of its window.
  const trusted = globalThis.__omappInternal.__omappTrusted, fire = node ? globalThis.dispatchEvent : event => dispatchEvent(event);
  // The engine calls this when a rejection has no handler after the microtasks.
  globalThis.__omappRejection = (promise, reason) => {
    const record = { handled: false, reported: false };
    // `await` and `then()` read the constructor first, so the first read shows a late handler.
    if (Object.isExtensible(promise) && !Object.hasOwn(promise, 'constructor')) Object.defineProperty(promise, 'constructor', {
      get() {
        delete promise.constructor;
        record.handled = true;
        if (record.reported) setTimeout(() => fire(trusted(new PromiseRejectionEvent('rejectionhandled', { promise, reason }))), 0);
        return promise.constructor;
      },
      set(value) { Object.defineProperty(promise, 'constructor', { value, writable: true, enumerable: true, configurable: true }); },
      configurable: true,
    });
    setTimeout(() => {
      if (record.handled) return;
      const event = trusted(new PromiseRejectionEvent('unhandledrejection', { promise, reason, cancelable: true }));
      if (fire(event)) console.error('Unhandled promise rejection:', String(reason));
      // As the standard says, a handler that a listener adds gives no `rejectionhandled` event.
      record.reported = !record.handled;
    }, 0);
  };
  for (const Type of [CompressionStream, DecompressionStream]) {
    for (const key of ['readable', 'writable']) Object.defineProperty(Type.prototype, key, { enumerable: true });
    Object.defineProperty(Type.prototype, Symbol.toStringTag, { value: Type.name, configurable: true });
    Object.defineProperty(globalThis, Type.name, { value: Type, writable: true, configurable: true });
  }
  Object.defineProperty(globalThis, 'PromiseRejectionEvent', { value: PromiseRejectionEvent, writable: true, configurable: true });
  Object.defineProperty(PromiseRejectionEvent.prototype, Symbol.toStringTag, { value: 'PromiseRejectionEvent', configurable: true });
  globalThis.navigator ??= {};
  Object.defineProperty(navigator, 'userAgent', { value: page ? call('web.userAgent') : 'omapp/' + clock.version, enumerable: true });
  if (page) {
    const major = String(clock.chrome), platform = clock.platform.startsWith('Mac') ? 'macOS' : clock.platform.startsWith('Win') ? 'Windows' : 'Linux';
    const brands = Object.freeze([Object.freeze({ brand: 'Not:A-Brand', version: '8' }), Object.freeze({ brand: 'Chromium', version: major })]);
    const high = { architecture: clock.arch, bitness: '64', formFactors: ['Desktop'], fullVersionList: brands.map(({ brand, version }) => ({ brand, version: version + '.0.0.0' })), model: '', platformVersion: undefined, uaFullVersion: major + '.0.0.0', wow64: false };
    class NavigatorUAData {
      constructor(key) { if (key !== illegal) throw new TypeError('Illegal constructor'); }
      get brands() { return brands; }
      get mobile() { return false; }
      get platform() { return platform; }
      getHighEntropyValues(hints) {
        const result = { brands, mobile: false, platform };
        high.platformVersion ??= call('web.platform.version');
        for (const hint of hints) if (Object.hasOwn(high, hint)) result[hint] = structuredClone(high[hint]);
        return Promise.resolve(result);
      }
      toJSON() { return { brands, mobile: false, platform }; }
    }
    const data = new NavigatorUAData(illegal);
    Object.defineProperty(navigator, 'userAgentData', { value: data, enumerable: true });
    globalThis.NavigatorUAData = NavigatorUAData;
    Object.defineProperty(globalThis, 'crossOriginIsolated', { value: false, enumerable: true, configurable: true });
    // The page has the clipboard without a prompt, the microphone as the system says, and no API for the other names.
    const granted = new Set(['clipboard-read', 'clipboard-write', 'storage-access']);
    const known = new Set([...granted, 'accelerometer', 'ambient-light-sensor', 'background-fetch', 'background-sync', 'bluetooth', 'camera', 'captured-surface-control', 'display-capture', 'geolocation', 'gyroscope', 'idle-detection', 'keyboard-lock', 'local-fonts', 'magnetometer', 'microphone', 'midi', 'nfc', 'notifications', 'payment-handler', 'periodic-background-sync', 'persistent-storage', 'pointer-lock', 'push', 'screen-wake-lock', 'speaker-selection', 'system-wake-lock', 'window-management']);
    // Only a page has the microphone.
    const internal = globalThis.__omappInternal, microphone = () => { try { return call('media.input.access'); } catch { return 'denied'; } };
    class PermissionStatus extends EventTarget {
      #name; #state; onchange = null;
      constructor(key, name, allowed = true) { if (key !== illegal) throw new TypeError('Illegal constructor'); super(); this.#name = name; this.#state = !allowed ? 'denied' : granted.has(name) ? 'granted' : name === 'microphone' ? microphone() : 'denied'; }
      get name() { return this.#name; }
      get state() { return this.#state; }
    }
    class Permissions {
      constructor(key) { if (key !== illegal) throw new TypeError('Illegal constructor'); }
      query(descriptor) {
        const name = descriptor?.name;
        if (!known.has(name)) return Promise.reject(new TypeError(`The provided value '${name}' is not a valid enum value of type PermissionName.`));
        const status = new PermissionStatus(illegal, name), ask = internal.__omappPermitted;
        return status.state === 'denied' || !ask ? Promise.resolve(status) : Promise.resolve(ask('check', name === 'microphone' ? 'media' : name === 'clipboard-write' ? 'clipboard-sanitized-write' : name, name === 'microphone' ? { mediaType: 'audio' } : {})).then(allowed => allowed ? status : new PermissionStatus(illegal, name, false));
      }
    }
    // Locks of this page. Other pages and workers have their own.
    const locks = new Map();
    let clientId;
    const blocked = (state, mode) => state.held.length > 0 && (mode === 'exclusive' || state.held.some(request => request.mode === 'exclusive'));
    const grant = (state, request) => {
      request.signal?.removeEventListener('abort', request.abort);
      state.held.push(request);
      const done = Promise.resolve(new Lock(illegal, request.name, request.mode)).then(request.callback);
      const release = () => {
        const at = state.held.indexOf(request);
        if (at >= 0) { state.held.splice(at, 1); next(state); }
      };
      done.then(release, release);
      done.then(request.resolve, request.reject);
    };
    const next = state => {
      while (state.pending.length && !blocked(state, state.pending[0].mode)) grant(state, state.pending.shift());
      if (!state.held.length && !state.pending.length) locks.delete(state.name);
    };
    class Lock {
      #name; #mode;
      constructor(key, name, mode) { if (key !== illegal) throw new TypeError('Illegal constructor'); this.#name = name; this.#mode = mode; }
      get name() { return this.#name; }
      get mode() { return this.#mode; }
    }
    class LockManager {
      constructor(key) { if (key !== illegal) throw new TypeError('Illegal constructor'); }
      request(name, options, callback) {
        if (typeof options === 'function') [options, callback] = [{}, options];
        return new Promise((resolve, reject) => {
          name = String(name);
          const { mode = 'exclusive', ifAvailable = false, steal = false, signal } = options ?? {};
          if (typeof callback !== 'function') throw new TypeError('The callback is not a function');
          if (mode !== 'exclusive' && mode !== 'shared') throw new TypeError(`The provided value '${mode}' is not a valid enum value of type LockMode.`);
          if (name.startsWith('-')) throw new DOMException('Names starting with "-" are reserved', 'NotSupportedError');
          if (steal && (ifAvailable || mode !== 'exclusive')) throw new DOMException('steal needs an exclusive lock without ifAvailable', 'NotSupportedError');
          if (signal && (steal || ifAvailable)) throw new DOMException('signal cannot be used with steal or ifAvailable', 'NotSupportedError');
          signal?.throwIfAborted();
          let state = locks.get(name);
          if (!state) locks.set(name, (state = { name, held: [], pending: [] }));
          const request = { name, mode, callback, signal, resolve, reject, abort: null };
          if (steal) {
            for (const held of state.held.splice(0)) held.reject(new DOMException('The lock was stolen', 'AbortError'));
            grant(state, request);
          } else if (ifAvailable && (state.pending.length || blocked(state, mode))) {
            resolve(Promise.resolve(null).then(callback));
            next(state);
          } else {
            if (signal) signal.addEventListener('abort', (request.abort = () => {
              const at = state.pending.indexOf(request);
              if (at < 0) return;
              state.pending.splice(at, 1); reject(signal.reason); next(state);
            }), { once: true });
            state.pending.push(request);
            next(state);
          }
        });
      }
      query() {
        const held = [], pending = [];
        clientId ??= crypto.randomUUID();
        for (const state of locks.values()) {
          for (const { name, mode } of state.held) held.push({ name, mode, clientId });
          for (const { name, mode } of state.pending) pending.push({ name, mode, clientId });
        }
        return Promise.resolve({ held, pending });
      }
    }
    for (const [name, value] of [['permissions', new Permissions(illegal)], ['locks', new LockManager(illegal)]]) Object.defineProperty(navigator, name, { value, enumerable: true, configurable: true });
    Object.assign(globalThis, { PermissionStatus, Permissions, Lock, LockManager });
  }
  Object.defineProperty(navigator, 'platform', { value: clock.platform, enumerable: true });
};
