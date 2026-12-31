'use strict';
globalThis.__omappWeb = (call, codec, node, each) => {
  const internal = globalThis.__omappInternal;
  const disturbed = globalThis.__omappStreamDisturbed, webStreams = globalThis.__omappWebStreams;
  delete globalThis.__omappStreamDisturbed;
  delete globalThis.__omappWebStreams;
  // For node:stream. The internal object can be the global object.
  internal.__omappWebStreams = webStreams;
  const bytes = value => {
    if (value instanceof ArrayBuffer) return new Uint8Array(value);
    if (ArrayBuffer.isView(value)) return new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
    if (typeof SharedArrayBuffer !== 'undefined' && value instanceof SharedArrayBuffer) return new Uint8Array(value);
    throw new TypeError('Expected an ArrayBuffer or a view');
  };
  // A BufferSource, as in Chrome: an ArrayBuffer of any realm, or a view on one, and no SharedArrayBuffer.
  const bufferLength = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, 'byteLength').get;
  const plainBuffer = value => { try { bufferLength.call(value); return true; } catch { return false; } };
  const bufferSource = value => {
    if (ArrayBuffer.isView(value) && plainBuffer(value.buffer)) return new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
    if (plainBuffer(value)) return new Uint8Array(value);
    throw new TypeError('Expected an ArrayBuffer or a view');
  };
  // Ends a byte stream. As in the standard, a waiting BYOB read ends only when its request gets an answer.
  const endBytes = controller => { controller.close(); controller.byobRequest?.respond(0); };
  const decodeBytes = value => typeof value === 'string' ? Uint8Array.fromBase64(value) : value instanceof Uint8Array ? value : new Uint8Array(value);
  globalThis.__omappBytes = { decode: decodeBytes, memory: body => memoryBodies.get(body) };
  const codes = { IndexSizeError: 1, InUseAttributeError: 10, HierarchyRequestError: 3, WrongDocumentError: 4, InvalidCharacterError: 5, NotFoundError: 8, TypeMismatchError: 17, NoModificationAllowedError: 7, InvalidModificationError: 13, AbortError: 20, QuotaExceededError: 22, NotSupportedError: 9, InvalidStateError: 11, SyntaxError: 12, TimeoutError: 23, DataCloneError: 25, InvalidNodeTypeError: 24, URLMismatchError: 21, SecurityError: 18, NetworkError: 19, InvalidAccessError: 15, NamespaceError: 14 };
  // As in Chrome, an instance is an Error object, so Error.isError() is true, with only its stack as own property.
  // The prototype inherits from Error.prototype, and the members are getters.
  const exceptions = new WeakMap(), exception = self => { const state = exceptions.get(self); if (!state) throw new TypeError('Illegal invocation'); return state; };
  class DOMException {
    constructor(message = undefined, name = undefined) {
      const self = Reflect.construct(Error, [], new.target), options = node && name !== null && typeof name === 'object' ? name : null;
      // Node.js takes `{ name, cause }` in place of the name.
      if (options) name = options.name;
      exceptions.set(self, { message: message === undefined ? '' : `${message}`, name: name === undefined ? 'Error' : `${name}` });
      Error.captureStackTrace(self, new.target);
      if (options && 'cause' in options) Object.defineProperty(self, 'cause', { value: options.cause, writable: true, configurable: true });
      return self;
    }
    get name() { return exception(this).name; }
    get message() { return exception(this).message; }
    get code() { return codes[exception(this).name] ?? 0; }
  }
  Object.setPrototypeOf(DOMException.prototype, Error.prototype);
  // The legacy code constants, which pages compare with `code`.
  'INDEX_SIZE DOMSTRING_SIZE HIERARCHY_REQUEST WRONG_DOCUMENT INVALID_CHARACTER NO_DATA_ALLOWED NO_MODIFICATION_ALLOWED NOT_FOUND NOT_SUPPORTED INUSE_ATTRIBUTE INVALID_STATE SYNTAX INVALID_MODIFICATION NAMESPACE INVALID_ACCESS VALIDATION TYPE_MISMATCH SECURITY NETWORK ABORT URL_MISMATCH QUOTA_EXCEEDED TIMEOUT INVALID_NODE_TYPE DATA_CLONE'
    .split(' ').forEach((name, i) => {
      for (const target of [DOMException, DOMException.prototype]) Object.defineProperty(target, name + '_ERR', { value: i + 1, enumerable: true });
    });
  // `parents` gives the next target of a path for targets that are not nodes, like an IndexedDB request.
  const eventStates = new WeakMap(), eventTargets = new WeakMap(), parents = new WeakMap();
  // A listener with this option runs after stopImmediatePropagation(), as Node.js `kResistStopPropagation`.
  const resist = Symbol('kResistStopPropagation'), trusted = event => { eventStates.get(event).trust = true; return event; };
  const dictionary = (options, type) => {
    if (options == null) return {};
    if (typeof options !== 'object' && typeof options !== 'function') throw new TypeError(`Failed to construct '${type}': The provided value is not of type '${type}Init'.`);
    return options;
  };
  class Event {
    constructor(type, options = undefined) {
      if (!arguments.length) throw new TypeError("Failed to construct 'Event': 1 argument required, but only 0 present.");
      options = dictionary(options, 'Event');
      eventStates.set(this, { type: `${type}`, bubbles: !!options.bubbles, cancelable: !!options.cancelable, composed: !!options.composed,
        defaultPrevented: false, target: null, currentTarget: null, eventPhase: 0, timeStamp: globalThis.performance?.now() ?? 0, dispatching: false, stopped: false, immediate: false, passive: false });
    }
    preventDefault() { const state = eventStates.get(this); if (state.cancelable && !state.passive) state.defaultPrevented = true; }
    stopPropagation() { eventStates.get(this).stopped = true; }
    stopImmediatePropagation() { const state = eventStates.get(this); state.stopped = state.immediate = true; }
    composedPath() { const state = eventStates.get(this), path = state.path ?? [state.target]; return !state.dispatching ? [] : state.hidden ? path.filter(node => !state.hidden(node, state.currentTarget)) : [...path]; }
    get type() { return eventStates.get(this).type; }
    get target() { return eventStates.get(this).target; }
    get currentTarget() { return eventStates.get(this).currentTarget; }
    get eventPhase() { return eventStates.get(this).eventPhase; }
    get bubbles() { return eventStates.get(this).bubbles; }
    get cancelable() { return eventStates.get(this).cancelable; }
    get defaultPrevented() { return eventStates.get(this).defaultPrevented; }
    get composed() { return eventStates.get(this).composed; }
    get timeStamp() { return eventStates.get(this).timeStamp; }
    get cancelBubble() { return eventStates.get(this).stopped; }
    set cancelBubble(value) { if (value) this.stopPropagation(); }
    get srcElement() { return eventStates.get(this).target; }
    get returnValue() { return !this.defaultPrevented; }
    set returnValue(value) { if (!value) this.preventDefault(); }
    get isTrusted() { return !!eventStates.get(this).trusted; }
    initEvent(type, bubbles = false, cancelable = false) {
      if (!arguments.length) throw new TypeError("Failed to execute 'initEvent' on 'Event': 1 argument required, but only 0 present.");
      const state = eventStates.get(this); if (state.dispatching) return;
      Object.assign(state, { type: `${type}`, bubbles: !!bubbles, cancelable: !!cancelable, defaultPrevented: false, target: null, stopped: false, immediate: false, uninitialized: false });
    }
  }
  for (const [name, value] of Object.entries({ NONE: 0, CAPTURING_PHASE: 1, AT_TARGET: 2, BUBBLING_PHASE: 3 })) {
    Object.defineProperty(Event, name, { value, enumerable: true }); Object.defineProperty(Event.prototype, name, { value, enumerable: true });
  }
  class CustomEvent extends Event {
    #detail;
    constructor(type, options = undefined) {
      if (!arguments.length) throw new TypeError("Failed to construct 'CustomEvent': 1 argument required, but only 0 present.");
      options = dictionary(options, 'CustomEvent'); super(type, options); this.#detail = options.detail ?? null;
    }
    get detail() { return this.#detail; }
    initCustomEvent(type, bubbles = false, cancelable = false, detail = null) {
      if (!arguments.length) throw new TypeError("Failed to execute 'initCustomEvent' on 'CustomEvent': 1 argument required, but only 0 present.");
      if (!eventStates.get(this).dispatching) { this.initEvent(type, bubbles, cancelable); this.#detail = detail; }
    }
  }
  class ErrorEvent extends Event {
    #message; #filename; #lineno; #colno; #error;
    constructor(type, options = undefined) {
      if (!arguments.length) throw new TypeError("Failed to construct 'ErrorEvent': 1 argument required, but only 0 present.");
      options = dictionary(options, 'ErrorEvent'); super(type, options);
      // The members are read in the order of their names, as WebIDL says.
      this.#colno = options.colno >>> 0; this.#error = options.error ?? null; this.#filename = `${options.filename ?? ''}`; this.#lineno = options.lineno >>> 0; this.#message = `${options.message ?? ''}`;
    }
    get message() { return this.#message; }
    get filename() { return this.#filename; }
    get lineno() { return this.#lineno; }
    get colno() { return this.#colno; }
    get error() { return this.#error; }
  }
  class EventTarget {
    constructor() { eventTargets.set(this, new Map()); }
    addEventListener(type, callback, options = {}) {
      if (arguments.length < 2) throw node ? Object.assign(new TypeError('The "type" and "listener" arguments must be specified'), { code: 'ERR_MISSING_ARGS' }) : new TypeError(`Failed to execute 'addEventListener' on 'EventTarget': 2 arguments required, but only ${arguments.length} present.`);
      if (callback != null && typeof callback !== 'function' && typeof callback !== 'object') throw new TypeError('Invalid event listener');
      type = `${type}`; options ??= {};
      const dictionary = typeof options === 'object', capture = dictionary ? !!options.capture : !!options, once = dictionary && !!options.once, passive = dictionary && !!options.passive;
      const signal = dictionary ? options.signal : undefined;
      if (signal !== undefined && !(signal instanceof AbortSignal)) throw new TypeError('Invalid abort signal');
      if (callback == null || signal?.aborted) return;
      const target = eventTargets.get(this), list = target.get(type) ?? [];
      if (list.some(item => item.callback === callback && item.capture === capture)) return;
      const item = { callback, capture, once, passive, signal, resist: dictionary && !!options[resist] };
      if (signal) { item.abort = () => this.removeEventListener(type, callback, capture); signal.addEventListener('abort', item.abort, { once: true }); }
      list.push(item); target.set(type, list);
    }
    removeEventListener(type, callback, options = {}) {
      if (arguments.length < 2) throw node ? Object.assign(new TypeError('The "type" and "listener" arguments must be specified'), { code: 'ERR_MISSING_ARGS' }) : new TypeError(`Failed to execute 'removeEventListener' on 'EventTarget': 2 arguments required, but only ${arguments.length} present.`);
      const capture = typeof options === 'object' && options !== null ? !!options.capture : !!options;
      const target = eventTargets.get(this), list = target.get(type = `${type}`) ?? [];
      for (const item of list) if (item.callback === callback && item.capture === capture) item.signal?.removeEventListener('abort', item.abort);
      target.set(type, list.filter(item => item.callback !== callback || item.capture !== capture));
    }
    dispatchEvent(event) {
      if (!(event instanceof Event)) throw new TypeError('Expected an Event');
      const state = eventStates.get(event);
      if (state.dispatching || state.uninitialized) throw new DOMException('Event is already in dispatch or not initialized', 'InvalidStateError');
      Object.assign(state, { target: this, currentTarget: this, eventPhase: 2, dispatching: true, trusted: !!state.trust, trust: false, path: null, hidden: null, threw: false });
      // Removal replaces the list and adding appends to it, so the first `length` items are the snapshot.
      const invoke = (node, phase) => {
        const target = eventTargets.get(node), list = target.get(event.type) ?? [];
        state.currentTarget = node; state.eventPhase = phase;
        for (let i = 0, length = list.length; i < length; i++) {
          const item = list[i], current = target.get(event.type) ?? [];
          if (state.immediate && !item.resist || current !== list && !current.includes(item) || phase === 1 && !item.capture || phase === 3 && item.capture) continue;
          if (item.once) node.removeEventListener(event.type, item.callback, item.capture);
          state.passive = item.passive;
          try { if (typeof item.callback === 'function') item.callback.call(node, event); else item.callback.handleEvent(event); }
          catch (error) { state.threw = true; (globalThis.reportError ?? console.error)(error); }
          state.passive = false;
          state.checkpoint?.();
        }
      };
      let path = null;
      for (let node = parents.get(this); node; node = parents.get(node)) (path ??= [this]).push(node);
      // As in browsers, a window has `event` during a dispatch.
      const swap = internal.__omappWindowEvent, outer = swap?.(event);
      if (event.relatedTarget?.nodeType) event.relatedTarget = internal.__omappRetarget(event.relatedTarget);
      try {
        if (path) { state.path = path; for (let i = path.length - 1; i > 0 && !state.stopped; i--) invoke(path[i], 1); }
        if (!state.stopped) invoke(this, 2);
        if (path && state.bubbles) for (let i = 1; i < path.length && !state.stopped; i++) invoke(path[i], 3);
      } finally { swap?.(outer); Object.assign(state, { currentTarget: null, eventPhase: 0, dispatching: false, stopped: false, immediate: false, passive: false }); }
      return !event.defaultPrevented;
    }
  }
  // As in Chrome, members of the prototype are enumerable.
  for (const Type of [DOMException, Event, CustomEvent, ErrorEvent, EventTarget]) for (const key of Object.getOwnPropertyNames(Type.prototype)) if (key !== 'constructor') Object.defineProperty(Type.prototype, key, { enumerable: true });
  Object.defineProperty(DOMException.prototype, Symbol.toStringTag, { value: 'DOMException', configurable: true });
  eventTargets.set(globalThis, new Map());
  for (const name of ['addEventListener', 'removeEventListener', 'dispatchEvent']) globalThis[name] = EventTarget.prototype[name].bind(globalThis);
  // An event handler property adds its listener when it is first set, so it runs in the order of all listeners.
  // Like Chrome, a bare `onerror` in a script reads the handler of the window, so `this` can be undefined.
  const handlers = new WeakMap();
  const defineHandlers = (target, names) => {
    const listeners = target === globalThis ? null : [target.addEventListener, target.removeEventListener];
    // An accessor of an object literal gets the name of Chrome, like `get onclick`.
    for (const name of names) { const key = 'on' + name.toLowerCase(); Object.defineProperty(target, key, Object.getOwnPropertyDescriptor({
      get [key]() { return handlers.get(this ?? globalThis)?.[name]?.value ?? null; },
      set [key](value) {
        const target = this ?? globalThis;
        let own = handlers.get(target);
        if (!own) handlers.set(target, (own = { __proto__: null }));
        value = typeof value === 'function' || (value !== null && typeof value === 'object') ? value : null;
        const entry = own[name];
        if (entry && value) { entry.value = value; return; }
        const [add, remove] = listeners ?? internal.__omappGlobalListeners;
        if (entry) { remove.call(target, name, entry.listener); delete own[name]; }
        if (!value) return;
        const created = own[name] = { value, listener(event) {
          const fn = created.value;
          if (typeof fn !== 'function') return;
          if (name === 'error' && this === globalThis && event instanceof ErrorEvent) { if (fn.call(this, event.message, event.filename, event.lineno, event.colno, event.error) === true) event.preventDefault(); }
          else if (fn.call(this, event) === false) event.preventDefault();
        } };
        add.call(target, name, created.listener);
      },
    }, key)); }
  };
  internal.__omappGlobalListeners = [globalThis.addEventListener, globalThis.removeEventListener];
  internal.__omappHandlers = defineHandlers; internal.__omappTrusted = trusted;
  internal.__omappAbortListener = { resist, event: signal => { const event = new Event('abort'); Object.assign(eventStates.get(event), { target: signal, currentTarget: signal, eventPhase: 2, trusted: true }); return event; } };
  defineHandlers(globalThis, ['error', 'unhandledrejection', 'rejectionhandled']);
  // A dependent signal (`AbortSignal.any()`, `Request`) follows its sources weakly, so a long-lived source does not
  // keep it. Its sources hold it strongly only while it has `abort` listeners, as the standard says.
  const signals = new WeakMap();
  const abort = (signal, reason) => {
    const state = signals.get(signal);
    if (state.aborted) return;
    state.aborted = true; state.reason = reason === undefined ? new DOMException(node ? 'This operation was aborted' : 'signal is aborted without reason', 'AbortError') : reason;
    const dependents = [];
    for (const ref of state.dependents ?? []) {
      const dependent = ref.deref(), own = dependent && signals.get(dependent);
      if (!own || own.aborted) continue;
      // Other sources hold the dependent while it has listeners, and it can't change after this.
      for (const source of own.sources ?? []) if (source !== signal) signals.get(source)?.held?.delete(dependent);
      own.aborted = true; own.reason = state.reason; own.sources = null; dependents.push(dependent);
    }
    state.dependents = state.held = null;
    signal.dispatchEvent(trusted(new Event('abort')));
    for (const dependent of dependents) dependent.dispatchEvent(trusted(new Event('abort')));
  };
  const hold = signal => {
    const state = signals.get(signal);
    if (!state.sources) return;
    const held = !!eventTargets.get(signal).get('abort')?.length;
    for (const source of state.sources) { const own = signals.get(source); if (held) (own.held ??= new Set()).add(signal); else own.held?.delete(signal); }
  };
  // The listeners of a dependent signal tell its sources when the `abort` list changes.
  class AbortListeners extends Map {
    constructor(signal) { super(); this.signal = signal; }
    set(type, list) { super.set(type, list); if (type === 'abort') hold(this.signal); return this; }
  }
  const dependent = (inputs, signal = new AbortSignal(signals)) => {
    const state = signals.get(signal);
    for (const input of inputs) if (input.aborted) { state.aborted = true; state.reason = input.reason; return signal; }
    const ref = new WeakRef(signal);
    if (inputs.length) eventTargets.set(signal, new AbortListeners(signal));
    state.sources = new Set();
    for (const input of inputs) for (const source of signals.get(input).sources ?? [input]) {
      if (state.sources.has(source)) continue;
      state.sources.add(source);
      const own = signals.get(source), list = own.dependents ??= new Set();
      list.add(ref);
      if (list.size > (own.limit ??= 64)) { for (const item of list) if (!item.deref()) list.delete(item); own.limit = Math.max(64, list.size * 2); }
    }
    return signal;
  };
  class AbortSignal extends EventTarget {
    constructor(token = undefined) { super(); if (token !== signals) throw new TypeError('Illegal constructor'); signals.set(this, { aborted: false, reason: undefined }); }
    get aborted() { return signals.get(this).aborted; }
    get reason() { return signals.get(this).reason; }
    throwIfAborted() { const state = signals.get(this); if (state.aborted) throw state.reason; }
    static abort(reason = undefined) { const signal = new AbortSignal(signals); abort(signal, reason); return signal; }
    static timeout(delay) {
      delay = Number(delay);
      // Pages convert as `[EnforceRange] unsigned long long` of WebIDL, so a fraction is cut. Node.js wants an integer.
      if (!node && Number.isFinite(delay)) delay = Math.trunc(delay);
      if (!Number.isSafeInteger(delay) || delay < 0) throw new (node ? RangeError : TypeError)('Invalid timeout');
      const signal = new AbortSignal(signals);
      setTimeout(() => abort(signal, new DOMException(node ? 'The operation was aborted due to timeout' : 'signal timed out', 'TimeoutError')), delay).unref?.();
      return signal;
    }
    static any(inputs) {
      const list = [...inputs];
      for (const input of list) if (!(input instanceof AbortSignal)) throw new TypeError('Expected AbortSignal');
      return dependent(list);
    }
  }
  defineHandlers(AbortSignal.prototype, ['abort']);
  // `TaskController` gives its `TaskSignal` to the `AbortController` that it extends.
  let taskSignal = null;
  const taskSignals = new WeakMap(), priorities = ['user-blocking', 'user-visible', 'background'];
  const taskPriority = value => { value = String(value); if (!priorities.includes(value)) throw new TypeError(`'${value}' is not a valid task priority`); return value; };
  const prioritize = (signal, priority) => {
    const state = taskSignals.get(signal);
    if (state.changing) throw new DOMException('The priority of the signal is changing', 'NotAllowedError');
    if (state.priority === priority) return;
    const previousPriority = state.priority;
    state.changing = true; state.priority = priority;
    try { signal.dispatchEvent(new TaskPriorityChangeEvent('prioritychange', { previousPriority })); } finally { state.changing = false; }
  };
  class TaskSignal extends AbortSignal {
    constructor(token) { super(token); taskSignals.set(this, { priority: 'user-visible', changing: false }); }
    get priority() { return taskSignals.get(this).priority; }
    static any(inputs, { priority = 'user-visible' } = {}) {
      const list = [...inputs];
      for (const input of list) if (!(input instanceof AbortSignal)) throw new TypeError('Expected AbortSignal');
      const source = priority instanceof TaskSignal ? priority : null, signal = dependent(list, new TaskSignal(signals)), ref = new WeakRef(signal);
      taskSignals.get(signal).priority = source ? source.priority : taskPriority(priority);
      source?.addEventListener('prioritychange', function follow() { const target = ref.deref(); if (target) prioritize(target, source.priority); else source.removeEventListener('prioritychange', follow); });
      return signal;
    }
  }
  defineHandlers(TaskSignal.prototype, ['prioritychange']);
  class TaskPriorityChangeEvent extends Event {
    #previous;
    constructor(type, init) { if (init?.previousPriority === undefined) throw new TypeError('previousPriority is required'); super(type, init); this.#previous = taskPriority(init.previousPriority); }
    get previousPriority() { return this.#previous; }
  }
  class AbortController {
    #signal = taskSignal ?? new AbortSignal(signals);
    get signal() { return this.#signal; }
    abort(reason = undefined) { abort(this.#signal, reason); }
  }
  class TaskController extends AbortController {
    constructor({ priority = 'user-visible' } = {}) {
      priority = taskPriority(priority);
      taskSignal = new TaskSignal(signals);
      try { super(); } finally { taskSignal = null; }
      taskSignals.get(this.signal).priority = priority;
    }
    setPriority(priority) { prioritize(this.signal, taskPriority(priority)); }
  }
  class TextEncoder {
    get encoding() { return 'utf-8'; }
    encode(input = '') { return codec.encode(`${input}`, 0); }
    encodeInto(input, output) {
      if (!(output instanceof Uint8Array)) throw new TypeError("Failed to execute 'encodeInto' on 'TextEncoder': parameter 2 is not of type 'Uint8Array'.");
      const text = `${input}`, length = codec.encodeText(text, output);
      if (length !== undefined) return { read: text.length, written: length };
      const [read, written] = codec.encodeInto(text, output);
      return { read, written };
    }
  }
  const encoder = new TextEncoder();
  // The fast paths for UTF and single-byte encodings. encoding_rs handles other labels.
  const decoderLabels = { '866': 'ibm866', cp866: 'ibm866', csibm866: 'ibm866', ibm866: 'ibm866', csisolatin2: 'iso-8859-2', 'iso-8859-2': 'iso-8859-2', 'iso-ir-101': 'iso-8859-2', 'iso8859-2': 'iso-8859-2', iso88592: 'iso-8859-2', 'iso_8859-2': 'iso-8859-2', 'iso_8859-2:1987': 'iso-8859-2', l2: 'iso-8859-2', latin2: 'iso-8859-2', csisolatin3: 'iso-8859-3', 'iso-8859-3': 'iso-8859-3', 'iso-ir-109': 'iso-8859-3', 'iso8859-3': 'iso-8859-3', iso88593: 'iso-8859-3', 'iso_8859-3': 'iso-8859-3', 'iso_8859-3:1988': 'iso-8859-3', l3: 'iso-8859-3', latin3: 'iso-8859-3', csisolatin4: 'iso-8859-4', 'iso-8859-4': 'iso-8859-4', 'iso-ir-110': 'iso-8859-4', 'iso8859-4': 'iso-8859-4', iso88594: 'iso-8859-4', 'iso_8859-4': 'iso-8859-4', 'iso_8859-4:1988': 'iso-8859-4', l4: 'iso-8859-4', latin4: 'iso-8859-4', csisolatincyrillic: 'iso-8859-5', cyrillic: 'iso-8859-5', 'iso-8859-5': 'iso-8859-5', 'iso-ir-144': 'iso-8859-5', 'iso8859-5': 'iso-8859-5', iso88595: 'iso-8859-5', 'iso_8859-5': 'iso-8859-5', 'iso_8859-5:1988': 'iso-8859-5', arabic: 'iso-8859-6', 'asmo-708': 'iso-8859-6', csiso88596e: 'iso-8859-6', csiso88596i: 'iso-8859-6', csisolatinarabic: 'iso-8859-6', 'ecma-114': 'iso-8859-6', 'iso-8859-6': 'iso-8859-6', 'iso-8859-6-e': 'iso-8859-6', 'iso-8859-6-i': 'iso-8859-6', 'iso-ir-127': 'iso-8859-6', 'iso8859-6': 'iso-8859-6', iso88596: 'iso-8859-6', 'iso_8859-6': 'iso-8859-6', 'iso_8859-6:1987': 'iso-8859-6', csisolatingreek: 'iso-8859-7', 'ecma-118': 'iso-8859-7', elot_928: 'iso-8859-7', greek: 'iso-8859-7', greek8: 'iso-8859-7', 'iso-8859-7': 'iso-8859-7', 'iso-ir-126': 'iso-8859-7', 'iso8859-7': 'iso-8859-7', iso88597: 'iso-8859-7', 'iso_8859-7': 'iso-8859-7', 'iso_8859-7:1987': 'iso-8859-7', sun_eu_greek: 'iso-8859-7', csiso88598e: 'iso-8859-8', csisolatinhebrew: 'iso-8859-8', hebrew: 'iso-8859-8', 'iso-8859-8': 'iso-8859-8', 'iso-8859-8-e': 'iso-8859-8', 'iso-ir-138': 'iso-8859-8', 'iso8859-8': 'iso-8859-8', iso88598: 'iso-8859-8', 'iso_8859-8': 'iso-8859-8', 'iso_8859-8:1988': 'iso-8859-8', visual: 'iso-8859-8', csiso88598i: 'iso-8859-8-i', 'iso-8859-8-i': 'iso-8859-8-i', logical: 'iso-8859-8-i', csisolatin6: 'iso-8859-10', 'iso-8859-10': 'iso-8859-10', 'iso-ir-157': 'iso-8859-10', 'iso8859-10': 'iso-8859-10', iso885910: 'iso-8859-10', l6: 'iso-8859-10', latin6: 'iso-8859-10', 'iso-8859-13': 'iso-8859-13', 'iso8859-13': 'iso-8859-13', iso885913: 'iso-8859-13', 'iso-8859-14': 'iso-8859-14', 'iso8859-14': 'iso-8859-14', iso885914: 'iso-8859-14', csisolatin9: 'iso-8859-15', 'iso-8859-15': 'iso-8859-15', 'iso8859-15': 'iso-8859-15', iso885915: 'iso-8859-15', 'iso_8859-15': 'iso-8859-15', l9: 'iso-8859-15', 'iso-8859-16': 'iso-8859-16', cskoi8r: 'koi8-r', koi: 'koi8-r', koi8: 'koi8-r', 'koi8-r': 'koi8-r', koi8_r: 'koi8-r', 'koi8-ru': 'koi8-u', 'koi8-u': 'koi8-u', csmacintosh: 'macintosh', mac: 'macintosh', macintosh: 'macintosh', 'x-mac-roman': 'macintosh', 'dos-874': 'windows-874', 'iso-8859-11': 'windows-874', 'iso8859-11': 'windows-874', iso885911: 'windows-874', 'tis-620': 'windows-874', 'windows-874': 'windows-874', cp1250: 'windows-1250', 'windows-1250': 'windows-1250', 'x-cp1250': 'windows-1250', cp1251: 'windows-1251', 'windows-1251': 'windows-1251', 'x-cp1251': 'windows-1251', cp1253: 'windows-1253', 'windows-1253': 'windows-1253', 'x-cp1253': 'windows-1253', cp1254: 'windows-1254', csisolatin5: 'windows-1254', 'iso-8859-9': 'windows-1254', 'iso-ir-148': 'windows-1254', 'iso8859-9': 'windows-1254', iso88599: 'windows-1254', 'iso_8859-9': 'windows-1254', 'iso_8859-9:1989': 'windows-1254', l5: 'windows-1254', latin5: 'windows-1254', 'windows-1254': 'windows-1254', 'x-cp1254': 'windows-1254', cp1255: 'windows-1255', 'windows-1255': 'windows-1255', 'x-cp1255': 'windows-1255', cp1256: 'windows-1256', 'windows-1256': 'windows-1256', 'x-cp1256': 'windows-1256', cp1257: 'windows-1257', 'windows-1257': 'windows-1257', 'x-cp1257': 'windows-1257', cp1258: 'windows-1258', 'windows-1258': 'windows-1258', 'x-cp1258': 'windows-1258', 'x-mac-cyrillic': 'x-mac-cyrillic', 'x-mac-ukrainian': 'x-mac-cyrillic', 'unicode-1-1-utf-8': 'utf-8', unicode11utf8: 'utf-8', unicode20utf8: 'utf-8', 'utf-8': 'utf-8', utf8: 'utf-8', 'x-unicode20utf8': 'utf-8', csunicode: 'utf-16le', 'iso-10646-ucs-2': 'utf-16le', 'ucs-2': 'utf-16le', unicode: 'utf-16le', unicodefeff: 'utf-16le', 'utf-16': 'utf-16le', 'utf-16le': 'utf-16le', unicodefffe: 'utf-16be', 'utf-16be': 'utf-16be', 'ansi_x3.4-1968': 'windows-1252', ascii: 'windows-1252', cp1252: 'windows-1252', cp819: 'windows-1252', csisolatin1: 'windows-1252', ibm819: 'windows-1252', 'iso-8859-1': 'windows-1252', 'iso-ir-100': 'windows-1252', 'iso8859-1': 'windows-1252', iso88591: 'windows-1252', 'iso_8859-1': 'windows-1252', 'iso_8859-1:1987': 'windows-1252', l1: 'windows-1252', latin1: 'windows-1252', 'us-ascii': 'windows-1252', 'windows-1252': 'windows-1252', 'x-cp1252': 'windows-1252', 'x-user-defined': 'x-user-defined' };
  const decoderKinds = { 'utf-8': 0, 'utf-16le': 4, 'utf-16be': 5, 'windows-1252': 6, 'ibm866': 8, 'iso-8859-2': 9, 'iso-8859-3': 10, 'iso-8859-4': 11, 'iso-8859-5': 12, 'iso-8859-6': 13, 'iso-8859-7': 14, 'iso-8859-8': 15, 'iso-8859-8-i': 15, 'iso-8859-10': 16, 'iso-8859-13': 17, 'iso-8859-14': 18, 'iso-8859-15': 19, 'iso-8859-16': 20, 'koi8-r': 21, 'koi8-u': 22, 'macintosh': 23, 'windows-874': 24, 'windows-1250': 25, 'windows-1251': 26, 'windows-1253': 27, 'windows-1254': 28, 'windows-1255': 29, 'windows-1256': 30, 'windows-1257': 31, 'windows-1258': 32, 'x-mac-cyrillic': 33 };
  const optionsOf = value => { if (value != null && typeof value !== 'object' && typeof value !== 'function') fail('ERR_INVALID_ARG_TYPE', 'The "options" argument must be of type object'); return value; };
  const xUserDefined = (data, stream) => {
    let text = '';
    const view = bytes(data);
    for (let i = 0; i < view.length; i += 8192) text += String.fromCharCode(...Array.from(view.subarray(i, i + 8192), byte => byte < 0x80 ? byte : 0xf700 + byte));
    return stream ? [text, 0] : text;
  };
  let decoderId = 0;
  const decoderCleanup = new FinalizationRegistry(id => codec.multibyte(id));
  class TextDecoder {
    #id = 0;
    #pending = null; #started = false; #fatal; #ignoreBOM; #encoding;
    constructor(label = 'utf-8', options = undefined) {
      label = `${label}`.replace(/^[\t\n\f\r ]+|[\t\n\f\r ]+$/g, '').replace(/[A-Z]+/g, upper => upper.toLowerCase());
      this.#encoding = Object.hasOwn(decoderLabels, label) ? decoderLabels[label] : codec.multibyte(0, label);
      if (!this.#encoding) throw new RangeError(`The encoding label provided ('${label}') is invalid.`);
      options = optionsOf(options); this.#fatal = !!options?.fatal; this.#ignoreBOM = !!options?.ignoreBOM;
    }
    get encoding() { return this.#encoding; }
    get fatal() { return this.#fatal; }
    get ignoreBOM() { return this.#ignoreBOM; }
    decode(input = new Uint8Array(), options = undefined) {
      if (options === undefined && !this.#started && !this.#pending && this.#encoding === 'utf-8') {
        const text = codec.decodeText(input, this.#fatal);
        if (text !== undefined) return !this.#ignoreBOM && text.charCodeAt(0) === 0xFEFF ? text.slice(1) : text;
      }
      let data = input;
      if (this.#pending) { const head = bytes(input), combined = new Uint8Array(this.#pending.length + head.length); combined.set(this.#pending); combined.set(head, this.#pending.length); data = combined; }
      else if (typeof SharedArrayBuffer !== 'undefined' && data instanceof SharedArrayBuffer) data = new Uint8Array(data).slice();
      else if (!ArrayBuffer.isView(data) && !(data instanceof ArrayBuffer)) throw new TypeError('Expected an ArrayBuffer or a view');
      const stream = !!optionsOf(options)?.stream;
      if (this.#encoding !== 'x-user-defined' && !Object.hasOwn(decoderKinds, this.#encoding)) {
        if (!this.#id) decoderCleanup.register(this, this.#id = ++decoderId);
        try { return codec.multibyte(this.#id, this.#encoding, data, this.#fatal, stream); }
        catch (error) { throw new TypeError(error.message); }
      }
      // A part of a stream that ends with an ASCII byte cuts no character.
      let kept = 0, text = this.#encoding === 'utf-8' && !(stream && bytes(data).at(-1) >= 0x80) ? codec.decodeText(data, this.#fatal) : undefined;
      if (text === undefined) try {
        text = this.#encoding === 'x-user-defined' ? xUserDefined(data, stream) : codec.decode(data, decoderKinds[this.#encoding], this.#fatal, stream);
        if (stream) { kept = text[1]; text = text[0]; }
      } catch (error) { this.#pending = null; this.#started = false; throw new TypeError(error.message); }
      this.#pending = kept ? bytes(data).slice(-kept) : null;
      if (text && !this.#started) { this.#started = true; if (!this.#ignoreBOM && text.charCodeAt(0) === 0xFEFF) text = text.slice(1); }
      if (!stream) this.#started = false;
      return text;
    }
  }
  class TextEncoderStream {
    #readable; #writable;
    constructor() {
      const encoder = new TextEncoder(); let pending = '';
      const stream = new TransformStream({
        transform(value, controller) {
          let text = pending + `${value}`; pending = '';
          const last = text.charCodeAt(text.length - 1);
          if (last >= 0xD800 && last <= 0xDBFF) { pending = text.slice(-1); text = text.slice(0, -1); }
          if (text) controller.enqueue(encoder.encode(text));
        },
        flush(controller) { if (pending) controller.enqueue(encoder.encode(pending)); },
      });
      this.#readable = stream.readable; this.#writable = stream.writable;
    }
    get encoding() { return 'utf-8'; }
    get readable() { return this.#readable; }
    get writable() { return this.#writable; }
  }
  class TextDecoderStream {
    #decoder; #readable; #writable;
    constructor(label = undefined, options = undefined) {
      const decoder = this.#decoder = new TextDecoder(label, options);
      const stream = new TransformStream({
        transform(value, controller) {
          if (!ArrayBuffer.isView(value) && !(value instanceof ArrayBuffer) && !(typeof SharedArrayBuffer !== 'undefined' && value instanceof SharedArrayBuffer)) throw new TypeError('Expected an ArrayBuffer or a view');
          const text = decoder.decode(value, { stream: true }); if (text) controller.enqueue(text);
        },
        flush(controller) { const text = decoder.decode(); if (text) controller.enqueue(text); },
      });
      this.#readable = stream.readable; this.#writable = stream.writable;
    }
    get encoding() { return this.#decoder.encoding; }
    get fatal() { return this.#decoder.fatal; }
    get ignoreBOM() { return this.#decoder.ignoreBOM; }
    get readable() { return this.#readable; }
    get writable() { return this.#writable; }
  }
  for (const Type of [TextEncoder, TextDecoder, TextEncoderStream, TextDecoderStream]) for (const key of Object.getOwnPropertyNames(Type.prototype)) if (key !== 'constructor') Object.defineProperty(Type.prototype, key, { enumerable: true });
  const params = new WeakMap(), urls = new WeakMap(), iterators = new WeakMap(), custom = Symbol.for('nodejs.util.inspect.custom');
  const usv = value => { if (typeof value === 'symbol') throw new TypeError('Cannot convert a Symbol value to a string'); return `${value}`.toWellFormed(); };
  const fail = (code, message) => { throw Object.assign(new TypeError(message), node ? { code } : {}); };
  const own = self => params.get(self) ?? fail('ERR_INVALID_THIS', 'Value of "this" must be of type URLSearchParams');
  const need = (self, count, length) => { const state = own(self); if (length < count) fail('ERR_MISSING_ARGS', count > 1 ? 'The "name" and "value" arguments must be specified' : 'The "name" argument must be specified'); return state; };
  const iterate = (self, kind) => { own(self); const iterator = Object.create(ParamsIterator); iterators.set(iterator, { target: self, kind, index: 0 }); return iterator; };
  const pick = (kind, pair) => kind === 'keys' ? pair[0] : kind === 'values' ? pair[1] : [pair[0], pair[1]];
  const listing = (output, options, end) => output.reduce((sum, text) => sum + text.replace(/\x1b\[[\d;]*m/g, '').length + 2, -2) > options.breakLength ? `\n  ${output.join(',\n  ')}${end}` : ` ${output.join(', ')}${end}`;
  const ParamsIterator = Object.setPrototypeOf({
    next() {
      const state = iterators.get(this) ?? fail('ERR_INVALID_THIS', 'Value of "this" must be of type URLSearchParamsIterator'), list = params.get(state.target).list;
      return state.index < list.length ? { value: pick(state.kind, list[state.index++]), done: false } : { value: undefined, done: true };
    },
    [custom](depth, options, inspect) {
      const state = iterators.get(this) ?? fail('ERR_INVALID_THIS', 'Value of "this" must be of type URLSearchParamsIterator'), inner = { ...options, depth: depth === null ? null : depth - 1 };
      return `URLSearchParams Iterator {${listing(params.get(state.target).list.slice(state.index).map(pair => inspect(pick(state.kind, pair), inner)), options, ' ')}}`;
    },
  }, Object.getPrototypeOf(Object.getPrototypeOf([].keys())));
  Object.defineProperty(ParamsIterator, Symbol.toStringTag, { value: 'URLSearchParams Iterator', configurable: true });
  const unplus = text => { if (text.includes('+')) text = text.replaceAll('+', ' '); return text.includes('%') ? decodeURIComponent(text) : text; };
  const query = text => {
    const list = [];
    try {
      // `at` is the next `=` at or after `start`, or the text length, so each `=` is searched once.
      for (let start = 0, at = -1; start <= text.length;) {
        let end = text.indexOf('&', start); if (end < 0) end = text.length;
        if (end > start) {
          if (at < start) { at = text.indexOf('=', start); if (at < 0) at = text.length; }
          const split = at < end; list.push([unplus(text.slice(start, split ? at : end)), split ? unplus(text.slice(at + 1, end)) : '']);
        }
        start = end + 1;
      }
    } catch { return call('web.params.parse', text); }
    return list;
  };
  const marks = /[!'()~]/g, markCodes = { '!': '%21', "'": '%27', '(': '%28', ')': '%29', '~': '%7E' };
  const form = text => { let out = encodeURIComponent(text); if (out.includes('%20')) out = out.replaceAll('%20', '+'); marks.lastIndex = 0; return marks.test(out) ? out.replace(marks, c => markCodes[c]) : out; };
  class URLSearchParams {
    constructor(input = undefined) {
      const list = [];
      if ((typeof input === 'object' && input !== null) || typeof input === 'function') {
        const method = input[Symbol.iterator];
        if (method != null) {
          if (typeof method !== 'function') fail('ERR_ARG_NOT_ITERABLE', 'Query pairs must be iterable');
          for (const pair of input) {
            if (((typeof pair !== 'object' || pair === null) && typeof pair !== 'function') || typeof pair[Symbol.iterator] !== 'function') fail('ERR_INVALID_TUPLE', 'Each query pair must be an iterable [name, value] tuple');
            const values = Array.from(pair);
            if (values.length !== 2) fail('ERR_INVALID_TUPLE', 'Each query pair must be an iterable [name, value] tuple');
            list.push([usv(values[0]), usv(values[1])]);
          }
        } else {
          const seen = new Map();
          for (const key of Reflect.ownKeys(input)) {
            if (!Object.prototype.propertyIsEnumerable.call(input, key)) continue;
            const name = usv(key), value = usv(input[key]), at = seen.get(name);
            if (at === undefined) { seen.set(name, list.length); list.push([name, value]); } else list[at][1] = value;
          }
        }
        params.set(this, { list });
      } else params.set(this, { list: input === undefined ? list : query(usv(input).replace(/^\?/, '')) });
    }
    get size() { return own(this).list.length; }
    append(name, value) { const state = need(this, 2, arguments.length); state.list.push([usv(name), usv(value)]); state.update?.(); }
    delete(name, value = undefined) { const state = need(this, 1, arguments.length); name = usv(name); if (value !== undefined) value = usv(value); state.list = state.list.filter(pair => pair[0] !== name || (value !== undefined && pair[1] !== value)); state.update?.(); }
    get(name) { const state = need(this, 1, arguments.length); name = usv(name); return state.list.find(pair => pair[0] === name)?.[1] ?? null; }
    getAll(name) { const state = need(this, 1, arguments.length); name = usv(name); return state.list.filter(pair => pair[0] === name).map(pair => pair[1]); }
    has(name, value = undefined) { const state = need(this, 1, arguments.length); name = usv(name); if (value !== undefined) value = usv(value); return state.list.some(pair => pair[0] === name && (value === undefined || pair[1] === value)); }
    set(name, value) {
      const state = need(this, 2, arguments.length); name = usv(name); value = usv(value); const index = state.list.findIndex(pair => pair[0] === name);
      if (index < 0) state.list.push([name, value]);
      else { state.list[index][1] = value; state.list = state.list.filter((pair, i) => pair[0] !== name || i === index); }
      state.update?.();
    }
    sort() { const state = own(this); state.list.sort((a, b) => a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0); state.update?.(); }
    entries() { return iterate(this, 'entries'); }
    keys() { return iterate(this, 'keys'); }
    values() { return iterate(this, 'values'); }
    forEach(fn, thisArg = undefined) {
      own(this);
      if (typeof fn !== 'function') fail('ERR_INVALID_ARG_TYPE', 'The "callback" argument must be of type function');
      for (let i = 0; i < params.get(this).list.length; i++) { const [key, value] = params.get(this).list[i]; fn.call(thisArg, value, key, this); }
    }
    toString() { return own(this).list.map(([name, value]) => `${form(name)}=${form(value)}`).join('&'); }
    [custom](depth, options, inspect) {
      const list = own(this).list, inner = { ...options, depth: depth === null ? null : depth - 1 };
      if (typeof depth === 'number' && depth < 0) return options.stylize('[Object]', 'special');
      return `${this.constructor.name} {${list.length ? listing(list.map(([key, value]) => `${inspect(key, inner)} => ${inspect(value, inner)}`), options, ' }') : '}'}`;
    }
  }
  const parseURL = (...args) => { try { return codec.url(...args.map(value => typeof value === 'string' ? usv(value) : value)); } catch (error) { throw Object.assign(new TypeError(error.message), node ? { code: 'ERR_INVALID_URL', input: args[2] === 'href' ? args[3] : args[0], ...args[1] == null ? {} : { base: args[1] } } : {}); } };
  const parts = {
    href: at => at[0],
    protocol: at => at[0].slice(0, at[1] + 1),
    username: at => at[0].slice(at[2], at[3]),
    password: at => at[0].slice(at[4], at[5]),
    host: at => at[0].slice(at[6], at[8]),
    hostname: at => at[0].slice(at[6], at[7]),
    port: at => at[0].slice(at[7] + 1, at[8]),
    pathname: at => at[0].slice(at[8], at[9]),
    search: at => at[10] - at[9] > 1 ? at[0].slice(at[9], at[10]) : '',
    hash: at => at[0].length - at[10] > 1 ? at[0].slice(at[10]) : '',
  };
  const special = new Set(['http:', 'https:', 'ws:', 'wss:', 'ftp:']);
  const urlState = (self, receiver) => { const state = urls.get(self); if (!state) throw new TypeError(receiver ? 'Receiver must be an instance of class URL' : 'Cannot read private member #context from an object whose class did not declare it'); return state; };
  const urlArg = length => { if (!length) fail('ERR_MISSING_ARGS', 'The "url" argument must be specified'); };
  class URL {
    constructor(input, base = undefined) { urlArg(arguments.length); urls.set(this, { data: parseURL(usv(input), base === undefined ? null : usv(base)), searchParams: null }); }
    get origin() {
      const at = urlState(this).data, protocol = parts.protocol(at);
      if (special.has(protocol)) return `${protocol}//${parts.host(at)}`;
      // Chrome gives `file://` for file URLs, where the standard and Node.js give `null`.
      if (protocol === 'file:' && !node) return 'file://';
      if (protocol !== 'blob:') return call('web.standard', protocol.slice(0, -1)) ? `${protocol}//${parts.host(at)}` : 'null';
      try { const inner = new URL(parts.pathname(at)), scheme = inner.protocol; return scheme === 'http:' || scheme === 'https:' || scheme === 'file:' ? inner.origin : 'null'; } catch { return 'null'; }
    }
    get searchParams() {
      const state = urlState(this);
      if (!state.searchParams) {
        state.searchParams = new URLSearchParams(parts.search(state.data));
        params.get(state.searchParams).update = () => { state.data = parseURL(state.data[0], null, 'search', state.searchParams.toString()); };
      }
      return state.searchParams;
    }
    toString() { return urlState(this, true).data[0]; }
    toJSON() { return urlState(this, true).data[0]; }
    [custom](depth, options, inspect) {
      if (typeof depth === 'number' && depth < 0) return this;
      const fields = {};
      for (const key of ['href', 'origin', 'protocol', 'username', 'password', 'host', 'hostname', 'port', 'pathname', 'search', 'searchParams', 'hash']) fields[key] = this[key];
      return `${this.constructor.name} ${inspect(fields, options)}`;
    }
    static canParse(input, base = undefined) { urlArg(arguments.length); try { parseURL(usv(input), base === undefined ? null : usv(base)); return true; } catch { return false; } }
    static parse(input, base = undefined) { urlArg(arguments.length); try { return new URL(input, base); } catch { return null; } }
  }
  for (const key of ['href', 'protocol', 'username', 'password', 'host', 'hostname', 'port', 'pathname', 'search', 'hash']) Object.defineProperty(URL.prototype, key, {
    enumerable: true, configurable: true,
    ...Object.getOwnPropertyDescriptor({
      get [key]() { return parts[key](urlState(this, key === 'href' || key === 'search').data); },
      set [key](value) { const state = urlState(this); state.data = parseURL(state.data[0], null, key, usv(value)); if ((key === 'search' || key === 'href') && state.searchParams) params.get(state.searchParams).list = query(parts.search(state.data).slice(1)); },
    }, key),
  });
  for (const [type, tag] of [[URL, 'URL'], [URLSearchParams, 'URLSearchParams']]) {
    for (const key of Object.getOwnPropertyNames(type.prototype)) if (key !== 'constructor') Object.defineProperty(type.prototype, key, { enumerable: true });
    Object.defineProperty(type.prototype, Symbol.toStringTag, { value: tag, configurable: true });
  }
  for (const key of ['canParse', 'parse']) Object.defineProperty(URL, key, { enumerable: true });
  Object.defineProperty(URLSearchParams.prototype, Symbol.iterator, { value: URLSearchParams.prototype.entries, writable: true, configurable: true });
  // Crypto work that runs on the blocking pool. Its results come with a wake.
  const jobs = new Map();
  const later = (op, ...args) => new Promise((resolve, reject) => { jobs.set(call('web.crypto.async', op, ...args), { resolve, reject }); });
  // The methods of Crypto.prototype, with the checks of Chrome.
  const crypto = globalThis.__omappCrypto(call, decodeBytes, later, {
    getRandomValues(array) {
      if (this !== crypto || !ArrayBuffer.isView(array)) throw new TypeError('Expected an integer typed array');
      if (array instanceof DataView || array instanceof Float32Array || array instanceof Float64Array || (typeof Float16Array !== 'undefined' && array instanceof Float16Array)) throw new DOMException('Expected an integer typed array', 'TypeMismatchError');
      if (array.byteLength > 65536) throw new DOMException('Random byte quota exceeded', 'QuotaExceededError');
      codec.random(array); return array;
    },
    randomUUID() { if (this !== crypto) throw new TypeError('Illegal invocation'); return codec.uuid(); },
    // A view of a buffer that the algorithm getters detached has no bytes.
    digest: (name, data) => codec.digest(name.replace('-', '').toLowerCase(), data.length ? data : new Uint8Array(0)).buffer,
  }, plainBuffer, bufferSource);
  delete globalThis.__omappCrypto;
  // Header guards: 0 none, 1 request, 2 request-no-cors, 3 response, 4 immutable. As in undici, Node.js code has no
  // forbidden header names.
  const headers = new WeakMap(), pairIterators = new WeakMap();
  const needs = (length, count) => { if (length < count) throw new TypeError(`${count} argument${count > 1 ? 's' : ''} required, but only ${length} present.`); };
  const forbiddenHeaders = new Set(['accept-charset', 'accept-encoding', 'access-control-request-headers', 'access-control-request-method', 'available-dictionary', 'connection', 'content-length', 'cookie', 'cookie2', 'date', 'dictionary-id', 'dnt', 'expect', 'host', 'keep-alive', 'origin', 'referer', 'set-cookie', 'te', 'trailer', 'transfer-encoding', 'upgrade', 'via']);
  const corsUnsafe = /[\0-\x08\n-\x1F"():<>?@[\\\]{}\x7F]/;
  const headerName = value => { value = String(value); if (!/^[!#$%&'*+.^_`|~0-9A-Za-z-]+$/.test(value)) throw new TypeError('Invalid header name'); return value.toLowerCase(); };
  const headerValue = value => {
    value = String(value);
    if (value.charCodeAt(0) <= 32 || value.charCodeAt(value.length - 1) <= 32) value = value.replace(/^[\t\n\r ]+|[\t\n\r ]+$/g, '');
    if (/[^\x01-\x09\x0B\x0C\x0E-\xFF]/.test(value)) throw new TypeError('Invalid header value');
    return value;
  };
  // Returns false when the guard drops the header.
  const headerAllowed = (state, name, value) => {
    const guard = state.guard;
    if (guard === 4) throw new TypeError('Headers are immutable');
    if (!guard || node) return true;
    if (guard === 3) return name !== 'set-cookie' && name !== 'set-cookie2';
    return !forbiddenHeaders.has(name) && !name.startsWith('proxy-') && !name.startsWith('sec-') &&
      !((name === 'x-http-method' || name === 'x-http-method-override' || name === 'x-method-override') && value.split(',').some(method => /^[\t ]*(connect|trace|track)[\t ]*$/i.test(method)));
  };
  const noCorsHeader = (name, value) => value.length <= 128 && (name === 'accept' ? !corsUnsafe.test(value) : name === 'accept-language' || name === 'content-language' ? /^[0-9A-Za-z *,.;=-]*$/.test(value) :
    name === 'content-type' && !corsUnsafe.test(value) && /^(application\/x-www-form-urlencoded|multipart\/form-data|text\/plain)$/i.test(value.split(';')[0].replace(/^[\t\n\r ]+|[\t\n\r ]+$/g, '')));
  const appendHeader = (state, name, value) => {
    if (!headerAllowed(state, name, value)) return;
    if (state.guard === 2 && !node) {
      let current = null;
      for (const pair of state.list) if (pair[0] === name) current = current === null ? pair[1] : current + ', ' + pair[1];
      if (!noCorsHeader(name, current === null ? value : current + ', ' + value)) return;
    }
    state.list.push([name, value]); state.sorted = null;
  };
  // Sort and combine, kept until the list changes.
  const sortedHeaders = state => {
    if (state.sorted) return state.sorted;
    const names = new Map();
    for (const [name, value] of state.list) { const values = names.get(name); if (values) values.push(value); else names.set(name, [value]); }
    const sorted = state.sorted = [];
    for (const name of [...names.keys()].sort()) {
      if (name === 'set-cookie') for (const value of names.get(name)) sorted.push([name, value]);
      else sorted.push([name, names.get(name).join(', ')]);
    }
    return sorted;
  };
  const fillHeaders = (state, init) => {
    if (init === null || typeof init !== 'object' && typeof init !== 'function') throw new TypeError('Invalid headers');
    const method = init[Symbol.iterator], list = [];
    if (method != null) {
      if (typeof method !== 'function') throw new TypeError('Invalid headers');
      for (const pair of { [Symbol.iterator]: () => method.call(init) }) {
        const values = Array.from(pair); if (values.length !== 2) throw new TypeError('Expected a header pair');
        list.push(values);
      }
    } else for (const key of Reflect.ownKeys(init)) {
      if (!Reflect.getOwnPropertyDescriptor(init, key)?.enumerable) continue;
      if (typeof key === 'symbol' || /[^\0-\xFF]/.test(key)) throw new TypeError('Invalid header name');
      const value = String(init[key]); if (/[^\0-\xFF]/.test(value)) throw new TypeError('Invalid header value');
      list.push([key, value]);
    }
    for (const [name, value] of list) appendHeader(state, headerName(name), headerValue(value));
  };
  // `source` is a header list to copy without the guard checks.
  const guardedHeaders = (guard, init, source) => {
    const result = new Headers(), state = headers.get(result);
    if (source) state.list = source.map(pair => pair.slice());
    state.guard = guard === 4 ? 3 : guard;
    if (init !== undefined) fillHeaders(state, init);
    state.guard = guard;
    return result;
  };
  // The iterators of Headers and FormData read the current list of their source at each step.
  const pairIterator = (tag, pairs) => {
    const prototype = Object.create(Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]())), {
      next: { configurable: true, enumerable: true, writable: true, value: function next() {
        const iterator = pairIterators.get(this); if (iterator?.prototype !== prototype) throw new TypeError('Illegal invocation');
        const list = pairs(iterator.source);
        if (iterator.index >= list.length) return { value: undefined, done: true };
        const pair = list[iterator.index++];
        return { value: iterator.kind === 0 ? pair[0] : iterator.kind === 1 ? pair[1] : [pair[0], pair[1]], done: false };
      } },
      [Symbol.toStringTag]: { configurable: true, value: tag },
    });
    return (source, kind) => {
      if (!source) throw new TypeError('Illegal invocation');
      const iterator = Object.create(prototype); pairIterators.set(iterator, { source, kind, index: 0, prototype }); return iterator;
    };
  };
  const headerIterator = pairIterator('Headers Iterator', sortedHeaders);
  class Headers {
    constructor(init = undefined) { const state = { list: [], sorted: null, guard: 0 }; headers.set(this, state); if (init !== undefined) fillHeaders(state, init); }
    append(name, value) { needs(arguments.length, 2); appendHeader(headers.get(this), headerName(name), headerValue(value)); }
    set(name, value) {
      needs(arguments.length, 2); name = headerName(name); value = headerValue(value);
      const state = headers.get(this), list = state.list;
      if (!headerAllowed(state, name, value) || state.guard === 2 && !node && !noCorsHeader(name, value)) return;
      const at = list.findIndex(pair => pair[0] === name);
      if (at < 0) list.push([name, value]);
      else { list[at] = [name, value]; for (let i = list.length - 1; i > at; i--) if (list[i][0] === name) list.splice(i, 1); }
      state.sorted = null;
    }
    delete(name) {
      needs(arguments.length, 1); name = headerName(name);
      const state = headers.get(this);
      if (!headerAllowed(state, name, '') || state.guard === 2 && !node && !['accept', 'accept-language', 'content-language', 'content-type', 'range'].includes(name)) return;
      if (state.list.some(pair => pair[0] === name)) { state.list = state.list.filter(pair => pair[0] !== name); state.sorted = null; }
    }
    get(name) {
      needs(arguments.length, 1); name = headerName(name);
      let value = null;
      for (const pair of headers.get(this).list) if (pair[0] === name) value = value === null ? pair[1] : value + ', ' + pair[1];
      return value;
    }
    has(name) { needs(arguments.length, 1); name = headerName(name); return headers.get(this).list.some(pair => pair[0] === name); }
    getSetCookie() { const values = []; for (const pair of headers.get(this).list) if (pair[0] === 'set-cookie') values.push(pair[1]); return values; }
    keys() { return headerIterator(headers.get(this), 0); }
    values() { return headerIterator(headers.get(this), 1); }
    entries() { return headerIterator(headers.get(this), 2); }
    forEach(fn, thisArg = undefined) {
      const state = headers.get(this);
      if (typeof fn !== 'function') throw new TypeError('Expected a function');
      for (let i = 0; i < sortedHeaders(state).length; i++) { const pair = sortedHeaders(state)[i]; fn.call(thisArg, pair[1], pair[0], this); }
    }
  }
  Object.defineProperty(Headers.prototype, Symbol.iterator, { configurable: true, writable: true, value: Headers.prototype.entries });
  const blobs = new WeakMap(), objectURLs = new Map();
  URL.createObjectURL = function createObjectURL(value) { if (!(value instanceof Blob)) fail('ERR_INVALID_ARG_TYPE', 'The "obj" argument must be an instance of Blob'); const url = 'blob:' + (globalThis.location?.origin ?? 'null') + '/' + crypto.randomUUID(); objectURLs.set(url, value); return url; };
  URL.revokeObjectURL = function revokeObjectURL(url) { urlArg(arguments.length); objectURLs.delete(usv(url)); };
  // `adopt` gives a new Blob bytes that nothing else holds, without a copy.
  let adopted = null;
  const adopt = (data, type) => { adopted = data; return new Blob([], { type }); };
  // A picked file is `{ length, read(start, end) }` until the page reads it, so its bytes stay on disk.
  const bytesOf = blob => { const data = blobs.get(blob); return data instanceof Uint8Array ? data : data.read(0, data.length); };
  // `[Clamp] long long` of WebIDL rounds half to even.
  const clamp = value => { const number = Number(value) || 0, rounded = Math.round(number); return Math.abs(number % 1) === 0.5 && rounded % 2 ? rounded - 1 : rounded; };
  const blobOptions = options => {
    if (options != null && typeof options !== 'object' && typeof options !== 'function') throw new TypeError('Invalid options');
    const endings = options?.endings === undefined ? 'transparent' : String(options.endings);
    if (endings !== 'transparent' && endings !== 'native') throw new TypeError(`'${endings}' is not a valid endings value`);
    return endings;
  };
  class Blob {
    #type;
    constructor(parts = undefined, options = undefined) {
      let output = adopted;
      adopted = null;
      if (!output) {
        let method;
        if (parts !== undefined && (parts === null || typeof parts !== 'object' && typeof parts !== 'function' || typeof (method = parts[Symbol.iterator]) !== 'function')) throw new TypeError('Blob parts must be a sequence');
        const list = parts === undefined ? [] : Array.from(method === Array.prototype.values && Array.isArray(parts) ? parts : { [Symbol.iterator]: () => method.call(parts) }, part => part instanceof Blob || ArrayBuffer.isView(part) || part instanceof ArrayBuffer ? part : usv(part));
        const native = blobOptions(options) === 'native' && (globalThis.navigator?.platform?.startsWith('Win') ? '\r\n' : '\n');
        // Runs of strings encode once. Each part is made well formed first, so a pair split over two parts stays two U+FFFD.
        const chunks = [], borrowed = new Set(); let text = '', owned = 0, lazy = false;
        for (const part of list) {
          if (typeof part === 'string') { text += native ? part.replace(/\r\n|\r|\n/g, native) : part; continue; }
          if (text) { chunks.push(encoder.encode(text)); text = ''; owned++; }
          // A detached buffer gives no bytes. A picked file stays on disk.
          if (part instanceof Blob) { const data = blobs.get(part); chunks.push(data); owned++; lazy ||= !(data instanceof Uint8Array); }
          else if (!(part.buffer ?? part).detached) { const view = bytes(part); chunks.push(view); borrowed.add(view); }
        }
        if (text) { chunks.push(encoder.encode(text)); owned++; }
        // Encoded text and Blob bytes never change, so one such chunk is kept as it is.
        if (chunks.length === 1 && owned === 1) output = chunks[0];
        else if (lazy) {
          // A part with a file reads only the range that is asked for. Buffers of the caller are copied now.
          const parts = chunks.map(chunk => borrowed.has(chunk) ? chunk.slice() : chunk);
          output = { length: parts.reduce((size, part) => size + part.length, 0), read(start, end) {
            const result = new Uint8Array(Math.max(end - start, 0));
            for (let i = 0, at = 0; i < parts.length && at < end; at += parts[i++].length) {
              const part = parts[i], from = Math.max(start, at), to = Math.min(end, at + part.length);
              if (from < to) result.set(part instanceof Uint8Array ? part.subarray(from - at, to - at) : part.read(from - at, to - at), from - start);
            }
            return result;
          } };
        } else {
          output = new Uint8Array(chunks.reduce((size, chunk) => size + chunk.length, 0));
          let offset = 0; for (const chunk of chunks) { output.set(chunk, offset); offset += chunk.length; }
        }
      } else blobOptions(options);
      blobs.set(this, output);
      const type = options?.type === undefined ? '' : String(options.type);
      this.#type = /[^\x20-\x7E]/.test(type) ? '' : type.toLowerCase();
    }
    get size() { return blobs.get(this).length; }
    get type() { return this.#type; }
    async arrayBuffer() { return bytesOf(this).slice().buffer; }
    async bytes() { return bytesOf(this).slice(); }
    async text() { return new TextDecoder().decode(bytesOf(this)); }
    slice(start = undefined, end = undefined, type = undefined) {
      const data = blobs.get(this), size = data.length;
      start = start === undefined ? 0 : clamp(start); end = end === undefined ? size : clamp(end);
      const from = start < 0 ? Math.max(size + start, 0) : Math.min(start, size), to = end < 0 ? Math.max(size + end, 0) : Math.min(end, size);
      type = type === undefined ? '' : String(type);
      if (data instanceof Uint8Array) return adopt(data.slice(from, Math.max(from, to)), type);
      return adopt({ length: Math.max(to - from, 0), read: (a, b) => data.read(from + a, from + b) }, type);
    }
    stream() {
      const data = blobs.get(this); let offset = 0;
      return new ReadableStream({ type: 'bytes', pull(controller) { if (offset < data.length) { const next = Math.min(offset + 65536, data.length); controller.enqueue(data instanceof Uint8Array ? data.slice(offset, next) : data.read(offset, next)); offset = next; } if (offset === data.length) endBytes(controller); } });
    }
    textStream() { return this.stream().pipeThrough(new TextDecoderStream()); }
  }
  class File extends Blob {
    #name; #modified;
    constructor(parts, name, options = undefined) {
      if (arguments.length < 2) throw new TypeError(`Failed to construct 'File': 2 arguments required, but only ${arguments.length} present.`);
      super(parts, options); this.#name = usv(name);
      const time = options?.lastModified === undefined ? Date.now() : Number(options.lastModified);
      // Node.js keeps the number. Chrome converts it to a `long long`, which wraps.
      this.#modified = node ? time || 0 : Number.isSafeInteger(time) ? time : Number.isFinite(time) ? Number(BigInt.asIntN(64, BigInt(Math.trunc(time)))) : 0;
    }
    get name() { return this.#name; }
    get lastModified() { return this.#modified; }
  }
  // Node.js has no `lastModifiedDate` and `webkitRelativePath`.
  if (!node) Object.defineProperties(File.prototype, Object.getOwnPropertyDescriptors({ get lastModifiedDate() { return new Date(this.lastModified); }, get webkitRelativePath() { return ''; } }));
  for (const Type of [Blob, File]) {
    for (const key of Object.getOwnPropertyNames(Type.prototype)) if (key !== 'constructor') Object.defineProperty(Type.prototype, key, { enumerable: true });
    Object.defineProperty(Type.prototype, Symbol.toStringTag, { configurable: true, value: Type.name });
  }
  const forms = new WeakMap();
  // With a third argument, the value must be a Blob.
  const formValue = (value, filename, named) => {
    if (named && !(value instanceof Blob)) throw new TypeError('Filename requires a Blob');
    if (!(value instanceof Blob)) return usv(value);
    return value instanceof File && filename === undefined ? value : new File([value], filename ?? 'blob', { type: value.type, lastModified: value.lastModified });
  };
  const formIterator = pairIterator('FormData Iterator', list => list);
  // The entry list of a FormData changes in place, so its iterators see each change.
  class FormData {
    constructor(form = undefined, submitter = null) {
      forms.set(this, []);
      if (form === undefined) return;
      if (typeof HTMLFormElement !== 'function' || !(form instanceof HTMLFormElement)) throw new TypeError('Expected a form element');
      if (submitter != null) {
        if (!(submitter instanceof HTMLButtonElement && submitter.type === 'submit' || submitter instanceof HTMLInputElement && (submitter.type === 'submit' || submitter.type === 'image'))) throw new TypeError('The submitter is not a submit button');
        if (submitter.form !== form) throw new DOMException('The submitter is not owned by this form', 'NotFoundError');
      }
      form._entries(submitter, this);
    }
    append(name, value, filename = undefined) { needs(arguments.length, 2); forms.get(this).push([usv(name), formValue(value, filename, arguments.length > 2)]); }
    set(name, value, filename = undefined) {
      needs(arguments.length, 2); name = usv(name); value = formValue(value, filename, arguments.length > 2);
      const list = forms.get(this), first = list.findIndex(pair => pair[0] === name);
      if (first < 0) list.push([name, value]);
      else { list[first] = [name, value]; for (let i = list.length - 1; i > first; i--) if (list[i][0] === name) list.splice(i, 1); }
    }
    delete(name) { needs(arguments.length, 1); name = usv(name); const list = forms.get(this); for (let i = list.length - 1; i >= 0; i--) if (list[i][0] === name) list.splice(i, 1); }
    get(name) { needs(arguments.length, 1); name = usv(name); return forms.get(this).find(pair => pair[0] === name)?.[1] ?? null; }
    getAll(name) { needs(arguments.length, 1); name = usv(name); return forms.get(this).filter(pair => pair[0] === name).map(pair => pair[1]); }
    has(name) { needs(arguments.length, 1); name = usv(name); return forms.get(this).some(pair => pair[0] === name); }
    keys() { return formIterator(forms.get(this), 0); }
    values() { return formIterator(forms.get(this), 1); }
    entries() { return formIterator(forms.get(this), 2); }
    forEach(fn, thisArg = undefined) {
      const list = forms.get(this);
      if (typeof fn !== 'function') throw new TypeError('Expected a function');
      for (let i = 0; i < list.length; i++) fn.call(thisArg, list[i][1], list[i][0], this);
    }
  }
  Object.defineProperty(FormData.prototype, Symbol.iterator, { configurable: true, writable: true, value: FormData.prototype.entries });
  // `bodyLengths` has the size of a body that streams a picked file. `bodySignals` has the signal of a fetched body.
  const memoryBodies = new WeakMap(), bodyLengths = new WeakMap(), bodySignals = new WeakMap(), bodies = new WeakMap(), responses = new WeakMap(), requests = new WeakMap();
  const extractBody = (input, headers) => {
    if (input == null) return null;
    if (input instanceof ReadableStream) { if (input.locked || disturbed(input)) throw new TypeError('Body is already used'); return input; }
    let blob, type = '';
    if (input instanceof Blob) { blob = input; type = input.type; }
    else if (input instanceof FormData) {
      const boundary = '----apps-' + crypto.randomUUID(), parts = [];
      const escape = value => value.replace(/\r?\n|\r/g, '\r\n').replace(/[\r\n"]/g, c => ({ '\r': '%0D', '\n': '%0A', '"': '%22' })[c]);
      for (const [name, value] of input) {
        parts.push(`--${boundary}\r\nContent-Disposition: form-data; name="${escape(name)}"`);
        if (value instanceof File) parts.push(`; filename="${escape(value.name)}"\r\nContent-Type: ${value.type || 'application/octet-stream'}\r\n\r\n`, value, '\r\n');
        else parts.push('\r\n\r\n', value.replace(/\r?\n|\r/g, '\r\n'), '\r\n');
      }
      parts.push(`--${boundary}--\r\n`); blob = new Blob(parts); type = 'multipart/form-data; boundary=' + boundary;
    } else if (ArrayBuffer.isView(input) || input instanceof ArrayBuffer) blob = new Blob([input]);
    else { blob = new Blob([String(input)]); type = input instanceof URLSearchParams ? 'application/x-www-form-urlencoded;charset=UTF-8' : 'text/plain;charset=UTF-8'; }
    if (type && !headers.has('content-type')) headers.set('content-type', type);
    // The source and the strategy have no prototype, so a change to Object.prototype does not change the stream.
    const data = blobs.get(blob); let offset = 0;
    const stream = new ReadableStream({ __proto__: null, type: 'bytes', pull(controller) {
      if (offset < data.length) { const next = Math.min(offset + 65536, data.length); controller.enqueue(data instanceof Uint8Array ? data.slice(offset, next) : data.read(offset, next)); offset = next; }
      if (offset === data.length) endBytes(controller);
    } }, { __proto__: null });
    if (data instanceof Uint8Array) memoryBodies.set(stream, data); else bodyLengths.set(stream, data.length);
    return stream;
  };
  // Without `copy` the result can be the bytes of a Blob, which must not change.
  const consume = async (object, signal, copy = true) => {
    const body = object.body;
    if (!body) return new Uint8Array();
    if (body.locked || disturbed(body)) throw new TypeError('Body is already used');
    const data = memoryBodies.get(body);
    // A body in memory ends like a full read: closed and disturbed, without its chunks, and locked until a later microtask.
    if (data && !signal?.aborted) {
      const reader = body.getReader();
      try { reader.cancel().catch(() => {}); await null; return copy ? data.slice() : data; } finally { reader.releaseLock(); }
    }
    const reader = body.getReader(), chunks = []; let size = 0;
    const onAbort = () => reader.cancel(signal.reason).catch(() => {});
    signal?.addEventListener('abort', onAbort, { once: true });
    try {
      while (true) {
        signal?.throwIfAborted();
        const { value, done } = await reader.read();
        signal?.throwIfAborted();
        if (done) break;
        if (!(value instanceof Uint8Array)) { await reader.cancel(new TypeError('Body chunks must be Uint8Array')); throw new TypeError('Body chunks must be Uint8Array'); }
        chunks.push(value); size += value.byteLength;
      }
      const result = new Uint8Array(size); let offset = 0;
      for (const chunk of chunks) { result.set(chunk, offset); offset += chunk.byteLength; }
      return result;
    } finally { signal?.removeEventListener('abort', onAbort); reader.releaseLock(); }
  };
  const cloneBody = object => {
    const body = object.body;
    if (body && (body.locked || disturbed(body))) throw new TypeError('Body is already used');
    if (!body) return null;
    const branches = body.tee();
    for (const map of [memoryBodies, bodyLengths]) if (map.has(body)) { map.set(branches[0], map.get(body)); map.set(branches[1], map.get(body)); }
    bodies.set(object, branches[0]); return branches[1];
  };
  // Request and Response each get their own body members, which check the receiver as in Chrome.
  const bodyMembers = states => {
    const own = self => { if (!states.has(self)) throw new TypeError('Illegal invocation'); return self; };
    // After an abort, the body of a fetched response fails at once, as in Chrome.
    const use = self => { const signal = bodySignals.get(bodies.get(own(self))); if (signal?.aborted) throw signal.reason; return self; };
    return Object.getOwnPropertyDescriptors({
      get body() { return bodies.get(own(this)); },
      get bodyUsed() { const body = bodies.get(own(this)); return !!body && disturbed(body); },
      async arrayBuffer() { return (await consume(use(this))).buffer; },
      async blob() { return adopt(await consume(use(this)), this.headers.get('content-type') ?? ''); },
      async bytes() { return consume(use(this)); },
      async formData() { return readForm(use(this)); },
      async json() { return JSON.parse(new TextDecoder().decode(await consume(use(this), undefined, false))); },
      async text() { return new TextDecoder().decode(await consume(use(this), undefined, false)); },
      textStream() {
        const body = bodies.get(use(this));
        if (body && (body.locked || disturbed(body))) throw new TypeError('Body is already used');
        return body ? body.pipeThrough(new TextDecoderStream()) : new ReadableStream({ start(controller) { controller.close(); } });
      },
    });
  };
  const readForm = async object => {
    const type = object.headers.get('content-type') ?? '', result = new FormData();
    if (/^\s*application\/x-www-form-urlencoded\s*(?:;|$)/i.test(type)) { for (const [name, value] of new URLSearchParams(new TextDecoder('utf-8', { ignoreBOM: true }).decode(await consume(object, undefined, false)))) result.append(name, value); return result; }
    const boundary = /^\s*multipart\/form-data\s*;(?:.*;)?\s*boundary=(?:"([^"]+)"|([^\s;]+))/i.exec(type);
    if (!boundary) { await consume(object, undefined, false); throw new TypeError('The body is not form data'); }
    const data = await consume(object, undefined, false), decoder = new TextDecoder('utf-8', { ignoreBOM: true }), invalid = () => new TypeError('Invalid multipart/form-data body');
    const delimiter = new TextEncoder().encode('\r\n--' + (boundary[1] ?? boundary[2])), crlf = new Uint8Array([13, 10, 13, 10]);
    const find = (pattern, from) => {
      for (let at = data.indexOf(pattern[0], from); at >= 0 && at <= data.length - pattern.length; at = data.indexOf(pattern[0], at + 1)) {
        let i = 1; while (i < pattern.length && data[at + i] === pattern[i]) i++;
        if (i === pattern.length) return at;
      }
      return -1;
    };
    // As in Chrome, a preamble before the first delimiter is skipped.
    const first = find(delimiter.subarray(2), 0) === 0 ? 0 : find(delimiter, 0) + 2;
    if (first < 2 && first !== 0) throw invalid();
    const unescape = value => value.replace(/%(0A|0D|22)/gi, code => String.fromCharCode(parseInt(code.slice(1), 16)));
    for (let at = first + delimiter.length - 2; ;) {
      // A delimiter can have transport padding. The close delimiter ends the body or a line.
      const close = data[at] === 45 && data[at + 1] === 45;
      if (close) at += 2;
      while (data[at] === 32 || data[at] === 9) at++;
      if (close && at === data.length) return result;
      if (data[at] !== 13 || data[at + 1] !== 10) throw invalid();
      if (close) return result;
      const head = find(crlf, at), end = head < 0 ? -1 : find(delimiter, head + 2);
      if (end < 0) throw invalid();
      const headers = decoder.decode(data.subarray(at + 2, head)), disposition = /^content-disposition:\s*form-data\s*(;.*)$/im.exec(headers)?.[1] ?? '';
      // A parameter can be quoted or not.
      const named = /;\s*name=(?:"([^"]*)"|([^;\s"]*))/i.exec(disposition), filed = /;\s*filename=(?:"([^"]*)"|([^;\s"]*))/i.exec(disposition);
      const name = named?.[1] ?? named?.[2], filename = filed?.[1] ?? filed?.[2], body = data.subarray(head + 4, Math.max(head + 4, end));
      if (name === undefined) throw invalid();
      if (filename === undefined) result.append(unescape(name), decoder.decode(body));
      else result.append(unescape(name), new File([body], unescape(filename), { type: /^content-type:\s*(.*?)\s*$/im.exec(headers)?.[1] ?? 'text/plain' }));
      at = end + delimiter.length;
    }
  };
  // A preload `document` is a proxy that asks the page, so a preload resolves against its location.
  const apiBase = () => (node ? undefined : globalThis.document?.baseURI) ?? globalThis.location?.href;
  const requestEnums = { cache: ['default', 'no-store', 'reload', 'no-cache', 'force-cache', 'only-if-cached'], credentials: ['omit', 'same-origin', 'include'], duplex: ['half'], mode: ['same-origin', 'no-cors', 'cors', 'navigate'],
    priority: ['high', 'low', 'auto'], targetAddressSpace: ['local', 'private', 'loopback', 'public', 'unknown'], redirect: ['follow', 'error', 'manual'], referrerPolicy: ['', 'no-referrer', 'no-referrer-when-downgrade', 'same-origin', 'origin', 'strict-origin', 'origin-when-cross-origin', 'strict-origin-when-cross-origin', 'unsafe-url'] };
  const requestEnum = (name, value, fallback) => {
    if (value === undefined) return fallback;
    value = String(value); if (!requestEnums[name].includes(value)) throw new TypeError(`'${value}' is not a valid ${name}`); return value;
  };
  // A dictionary argument of WebIDL is undefined, null or an object.
  const initOf = value => { if (value != null && typeof value !== 'object' && typeof value !== 'function') throw new TypeError('The provided value is not a dictionary'); return value ?? {}; };
  class Request {
    constructor(input, init = undefined) {
      needs(arguments.length, 1);
      const source = input instanceof Request ? requests.get(input) : null;
      let url = source?.url;
      if (!source) { const parsed = new URL(String(input), apiBase()); if (parsed.username || parsed.password) throw new TypeError('Request URLs cannot contain credentials'); url = parsed.href; }
      // Members are read once, in the order of the standard.
      const { body, cache, credentials, duplex, headers: headerInit, integrity, keepalive, method: methodInit, mode: modeInit, priority, redirect, referrer: referrerInit, referrerPolicy, signal: signalInit, targetAddressSpace, window } = initOf(init);
      const filled = [body, cache, credentials, duplex, headerInit, integrity, keepalive, methodInit, modeInit, priority, redirect, referrerInit, referrerPolicy, signalInit, targetAddressSpace, window].some(value => value !== undefined);
      if (window != null) throw new TypeError('RequestInit window must be null');
      let referrer = filled ? 'about:client' : source?.referrer ?? 'about:client';
      if (referrerInit !== undefined) {
        const value = String(referrerInit), parsed = value && new URL(value, apiBase());
        referrer = !value ? '' : parsed.href === 'about:client' || parsed.origin === 'null' || parsed.origin !== globalThis.location?.origin ? 'about:client' : parsed.href;
      }
      const mode = requestEnum('mode', modeInit, source?.mode ?? 'cors');
      if (mode === 'navigate') throw new TypeError('Request mode cannot be navigate');
      const state = { url, method: source?.method ?? 'GET', headers: null, destination: '', referrer, referrerPolicy: requestEnum('referrerPolicy', referrerPolicy, filled ? '' : source?.referrerPolicy ?? ''), mode,
        credentials: requestEnum('credentials', credentials, source?.credentials ?? 'same-origin'), cache: requestEnum('cache', cache, source?.cache ?? 'default'), redirect: requestEnum('redirect', redirect, source?.redirect ?? 'follow'),
        integrity: integrity === undefined ? source?.integrity ?? '' : String(integrity), keepalive: keepalive === undefined ? source?.keepalive ?? false : !!keepalive, isReloadNavigation: false, isHistoryNavigation: false, signal: null, duplex: 'half',
        targetAddressSpace: requestEnum('targetAddressSpace', targetAddressSpace, 'unknown').replace('private', 'local') };
      if (state.cache === 'only-if-cached' && mode !== 'same-origin') throw new TypeError('only-if-cached requires same-origin mode');
      if (methodInit !== undefined) {
        const method = String(methodInit), upper = method.toUpperCase();
        if (!/^[!#$%&'*+.^_`|~0-9A-Za-z-]+$/.test(method) || upper === 'CONNECT' || upper === 'TRACE' || upper === 'TRACK') throw new TypeError('Invalid request method');
        state.method = ['DELETE', 'GET', 'HEAD', 'OPTIONS', 'POST', 'PUT'].includes(upper) ? upper : method;
      }
      const signal = signalInit === undefined ? source?.signal : signalInit;
      if (signal != null && !(signal instanceof AbortSignal)) throw new TypeError('Invalid abort signal');
      requestEnum('priority', priority); requestEnum('duplex', duplex);
      state.signal = dependent(signal ? [signal] : []);
      if (mode === 'no-cors' && !['GET', 'HEAD', 'POST'].includes(state.method)) throw new TypeError('no-cors requests require GET, HEAD or POST');
      const list = source && headers.get(source.headers).list;
      state.headers = guardedHeaders(mode === 'no-cors' ? 2 : 1, !filled ? undefined : headerInit instanceof Headers ? headers.get(headerInit).list : headerInit ?? list ?? undefined, filled ? null : list);
      const inputBody = source ? input.body : null;
      if ((body != null || inputBody) && (state.method === 'GET' || state.method === 'HEAD')) throw new TypeError('GET and HEAD requests cannot have a body');
      const stream = body instanceof ReadableStream || body == null && inputBody && !memoryBodies.has(inputBody) && !bodyLengths.has(inputBody);
      if (stream && body != null && keepalive) throw new TypeError('keepalive requests cannot have a stream body');
      if (stream && body != null && duplex === undefined) throw new TypeError('A stream body requires duplex: half');
      if (stream && mode !== 'same-origin' && mode !== 'cors') throw new TypeError('A stream body requires same-origin or cors mode');
      let finalBody = null;
      if (body != null) finalBody = extractBody(body, state.headers);
      else if (inputBody) {
        if (inputBody.locked || disturbed(inputBody)) throw new TypeError('Body is already used');
        finalBody = inputBody.pipeThrough(new TransformStream());
        for (const map of [memoryBodies, bodyLengths]) if (map.has(inputBody)) map.set(finalBody, map.get(inputBody));
      }
      requests.set(this, state);
      bodies.set(this, finalBody);
    }
    clone() {
      const body = cloneBody(this), state = requests.get(this), own = headers.get(state.headers), result = Object.create(Request.prototype);
      requests.set(result, { ...state, headers: guardedHeaders(own.guard, undefined, own.list), signal: dependent([state.signal]) });
      bodies.set(result, body); return result;
    }
  }
  class Response {
    constructor(body = null, init = undefined) {
      init = initOf(init);
      // `unsigned short` of WebIDL wraps the number.
      let status = init.status === undefined ? 200 : Math.trunc(Number(init.status)) % 65536 || 0; if (status < 0) status += 65536;
      const statusText = init.statusText === undefined ? '' : String(init.statusText);
      if (status < 200 || status > 599) throw new RangeError('Invalid response status');
      if (/[^\t\x20-\x7E\x80-\xFF]/.test(statusText)) throw new TypeError('Invalid status text');
      if (body !== null && [204, 205, 304].includes(status)) throw new TypeError('This status cannot have a body');
      const list = guardedHeaders(3, init.headers);
      bodies.set(this, extractBody(body, list));
      responses.set(this, { status, statusText, headers: list, url: '', redirected: false, type: 'default' });
    }
    get ok() { const status = responses.get(this).status; return status >= 200 && status <= 299; }
    clone() {
      const body = cloneBody(this), result = new Response(), own = headers.get(this.headers);
      bodies.set(result, body); responses.set(result, { ...responses.get(this), headers: guardedHeaders(own.guard, undefined, own.list) });
      return result;
    }
    static error() { const result = new Response(); Object.assign(responses.get(result), { status: 0, type: 'error' }); headers.get(result.headers).guard = 4; return result; }
    static redirect(url, status = 302) {
      needs(arguments.length, 1);
      if (![301, 302, 303, 307, 308].includes(Number(status))) throw new RangeError('Invalid redirect status');
      const result = new Response(null, { status, headers: { location: new URL(url, apiBase()).href } }); headers.get(result.headers).guard = 4; return result;
    }
    static json(data, init = undefined) {
      needs(arguments.length, 1);
      const text = JSON.stringify(data); if (text === undefined) throw new TypeError('Value is not JSON serializable');
      init = initOf(init);
      const headers = new Headers(init.headers); if (!headers.has('content-type')) headers.set('content-type', 'application/json');
      return new Response(text, { ...init, headers });
    }
  }
  for (const [Type, states, keys] of [[Request, requests, ['method', 'url', 'headers', 'destination', 'referrer', 'referrerPolicy', 'mode', 'credentials', 'cache', 'redirect', 'integrity', 'keepalive', 'isReloadNavigation', 'isHistoryNavigation', 'signal', 'duplex', 'targetAddressSpace']],
    [Response, responses, ['type', 'url', 'redirected', 'status', 'statusText', 'headers']]]) {
    for (const key of keys) Object.defineProperty(Type.prototype, key, { get: Object.getOwnPropertyDescriptor({ get [key]() { return states.get(this)[key]; } }, key).get, enumerable: true, configurable: true });
    Object.defineProperties(Type.prototype, bodyMembers(states));
  }
  // As in WebIDL, the members of these interfaces are enumerable.
  for (const Type of [AbortSignal, AbortController, TaskSignal, TaskController, Headers, FormData, Request, Response]) for (const target of [Type, Type.prototype]) {
    for (const key of Object.getOwnPropertyNames(target)) if (!['constructor', 'length', 'name', 'prototype'].includes(key)) Object.defineProperty(target, key, { enumerable: true });
  }
  // As in Chrome, a source is a window or a port, and `ports` is a frozen array.
  const noPorts = Object.freeze([]);
  class MessageEvent extends Event {
    #data; #origin; #lastEventId; #source; #ports;
    constructor(type, options = undefined) {
      if (!arguments.length) throw new TypeError("Failed to construct 'MessageEvent': 1 argument required, but only 0 present.");
      super(type, options);
      this.#init(options ?? {});
    }
    #init({ data = null, origin = '', lastEventId = '', source = null, ports = noPorts }) {
      if (source !== null && typeof source?.postMessage !== 'function') throw new TypeError("The provided value is not of type '(MessagePort or ServiceWorker or Window)'.");
      if (ports !== noPorts) {
        if (typeof ports !== 'object' || typeof ports?.[Symbol.iterator] !== 'function') throw new TypeError('The ports cannot be converted to a sequence.');
        ports = Array.isArray(ports) && !ports.length ? noPorts : Object.freeze(Array.from(ports));
        for (const port of ports) if (!(port instanceof globalThis.MessagePort)) throw new TypeError("The ports must be of type 'MessagePort'.");
      }
      this.#data = data; this.#origin = `${origin}`; this.#lastEventId = `${lastEventId}`; this.#source = source; this.#ports = ports;
    }
    get data() { return this.#data; }
    get origin() { return this.#origin; }
    get lastEventId() { return this.#lastEventId; }
    get source() { return this.#source; }
    get ports() { return this.#ports; }
    get userActivation() { return null; }
    initMessageEvent(type, bubbles = false, cancelable = false, data = null, origin = '', lastEventId = '', source = null, ports = noPorts) {
      if (!arguments.length) throw new TypeError("Failed to execute 'initMessageEvent' on 'MessageEvent': 1 argument required, but only 0 present.");
      if (eventStates.get(this).dispatching) return;
      this.initEvent(type, bubbles, cancelable); this.#init({ data, origin, lastEventId, source, ports });
    }
    // The trusted event of a message of the runtime, which can be undefined.
    static { internal.__omappMessage = (type, init) => { const event = new MessageEvent(type, init); event.#data = init.data; return trusted(event); }; }
  }
  for (const key of Object.getOwnPropertyNames(MessageEvent.prototype)) if (key !== 'constructor') Object.defineProperty(MessageEvent.prototype, key, { enumerable: true });
  class CloseEvent extends Event {
    #code; #reason; #clean;
    constructor(type, options = undefined) {
      if (!arguments.length) throw new TypeError("Failed to construct 'CloseEvent': 1 argument required, but only 0 present.");
      super(type, options);
      this.#code = Number(options?.code ?? 0) & 0xffff; this.#reason = usv(options?.reason ?? ''); this.#clean = !!options?.wasClean;
    }
    get code() { return this.#code; }
    get reason() { return this.#reason; }
    get wasClean() { return this.#clean; }
  }
  const sockets = new Map(), acceptSocket = Symbol();
  let socketEvent;
  // Fetch errors of addresses that the private-network rule blocks.
  const blocked = new WeakSet();
  class WebSocket extends EventTarget {
    #id; #url = ''; #origin = ''; #state = 0; #buffered = 0; #protocol = ''; #binaryType = 'blob';
    constructor(url, protocols = []) {
      super();
      if (url === acceptSocket) this.#id = protocols;
      else {
        if (!arguments.length) throw new TypeError("Failed to construct 'WebSocket': 1 argument required, but only 0 present.");
        let address;
        try { address = new URL(url, globalThis.location?.href); } catch { throw new DOMException(`The URL '${url}' is invalid.`, 'SyntaxError'); }
        if (address.protocol === 'http:') address.protocol = 'ws:';
        if (address.protocol === 'https:') address.protocol = 'wss:';
        if (!['ws:', 'wss:'].includes(address.protocol) || address.href.includes('#')) throw new DOMException('Invalid WebSocket URL', 'SyntaxError');
        // As in Node, outside pages the second argument can be `{ protocols, headers }`.
        let headers = null;
        const list = value => typeof value === 'object' && value !== null && Symbol.iterator in value;
        if (node && typeof protocols === 'object' && protocols !== null && !list(protocols)) ({ protocols = [], headers = null } = protocols);
        protocols = list(protocols) ? Array.from(protocols, String) : [String(protocols)];
        if (new Set(protocols).size !== protocols.length || protocols.some(p => !/^[!#$%&'*+.^_`|~0-9A-Za-z-]+$/.test(p))) throw new DOMException('Invalid WebSocket protocols', 'SyntaxError');
        this.#url = address.href; this.#origin = address.origin;
        this.#id = call('web.socket.connect', this.#url, protocols, headers && Object.fromEntries(new Headers(headers)));
      }
      sockets.set(this.#id, this);
    }
    get url() { return this.#url; }
    get readyState() { return this.#state; }
    get bufferedAmount() { return this.#buffered; }
    get extensions() { return ''; }
    get protocol() { return this.#protocol; }
    get binaryType() { return this.#binaryType; }
    set binaryType(value) { if (value === 'blob' || value === 'arraybuffer') this.#binaryType = value; }
    send(data) {
      if (!arguments.length) throw new TypeError("Failed to execute 'send' on 'WebSocket': 1 argument required, but only 0 present.");
      if (this.#state === 0) throw new DOMException('WebSocket is connecting', 'InvalidStateError');
      const binary = data instanceof Blob || data instanceof ArrayBuffer || ArrayBuffer.isView(data);
      if (!binary) data = usv(data);
      // As in Chrome, data for a closing or closed socket only counts as buffered.
      if (this.#state !== 1) this.#buffered += binary ? data.size ?? data.byteLength : new TextEncoder().encode(data).length;
      else this.#buffered += call('web.socket.send', this.#id, data instanceof Blob ? bytesOf(data) : binary ? bytes(data) : data, binary);
    }
    close(code = undefined, reason = undefined) {
      // Chrome clamps the code. Without a code, the close frame is empty.
      if (code !== undefined || reason !== undefined) {
        code = Math.trunc(Math.min(Math.max(Number(code) || 0, 0), 65535));
        if (code !== 1000 && !(code >= 3000 && code <= 4999)) throw new DOMException('Invalid close code', 'InvalidAccessError');
      }
      reason = reason === undefined ? '' : usv(reason);
      if (new TextEncoder().encode(reason).length > 123) throw new DOMException('Close reason is too long', 'SyntaxError');
      if (this.#state >= 2) return;
      if (this.#state === 0) {
        // As the standard says, this fails the connection: CLOSING now, then `error` and `close` in a task.
        call('web.socket.abort', this.#id); sockets.delete(this.#id); this.#state = 2;
        setTimeout(() => { this.#state = 3; this.dispatchEvent(trusted(new Event('error'))); this.dispatchEvent(trusted(new CloseEvent('close', { code: 1006 }))); }, 0);
      } else { call('web.socket.close', this.#id, code ?? null, reason); this.#state = 2; }
    }
    static {
      socketEvent = (socket, event) => {
        if (event.kind === 'open') { socket.#state = 1; socket.#protocol = event.protocol; socket.dispatchEvent(trusted(new Event('open'))); }
        else if (event.kind === 'written') socket.#buffered = Math.max(0, socket.#buffered - event.bytes);
        else if (event.kind === 'message') {
          if (socket.#state === 1) socket.dispatchEvent(trusted(new MessageEvent('message', { origin: socket.#origin, data: event.text ?? (socket.#binaryType === 'arraybuffer' ? decodeBytes(event.bytes).buffer : adopt(decodeBytes(event.bytes), '')) })));
        } else {
          socket.#state = 3; sockets.delete(event.id);
          if (event.kind === 'error') socket.dispatchEvent(trusted(new Event('error')));
          socket.dispatchEvent(trusted(new CloseEvent('close', { code: event.code ?? 1006, reason: event.reason ?? '', wasClean: event.clean })));
        }
      };
    }
  }
  for (const [name, value] of Object.entries({ CONNECTING: 0, OPEN: 1, CLOSING: 2, CLOSED: 3 })) {
    Object.defineProperty(WebSocket, name, { value, enumerable: true }); Object.defineProperty(WebSocket.prototype, name, { value, enumerable: true });
  }
  for (const Type of [WebSocket, CloseEvent]) for (const key of Object.getOwnPropertyNames(Type.prototype)) if (key !== 'constructor') Object.defineProperty(Type.prototype, key, { enumerable: true });
  internal.__omappAcceptSocket = id => new WebSocket(acceptSocket, id);
  // A stream that ends or breaks connects again after `retry` ms. A wrong response, a blocked address or `close()`
  // ends the source.
  class EventSource extends EventTarget {
    #controller = null; #timer = 0; #retry = 3000; #last = ''; #origin; #url; #credentials; #state = 0;
    constructor(url, options) {
      super();
      let address; try { address = new URL(url, globalThis.location?.href); } catch { throw new DOMException('Invalid EventSource URL', 'SyntaxError'); }
      this.#url = address.href; this.#origin = address.origin; this.#credentials = !!options?.withCredentials;
      this.#connect();
    }
    get url() { return this.#url; }
    get withCredentials() { return this.#credentials; }
    get readyState() { return this.#state; }
    close() { this.#state = 2; clearTimeout(this.#timer); this.#controller?.abort(); this.#controller = null; }
    #end(again) {
      this.#controller = null; this.#state = again ? 0 : 2;
      this.dispatchEvent(new Event('error'));
      if (again && this.#state === 0) this.#timer = setTimeout(() => this.#connect(), this.#retry);
    }
    async #connect() {
      const controller = this.#controller = new AbortController(), live = () => controller === this.#controller;
      try {
        const response = await fetch(this.#url, { headers: this.#last ? { accept: 'text/event-stream', 'last-event-id': this.#last } : { accept: 'text/event-stream' }, cache: 'no-store', credentials: this.#credentials ? 'include' : 'same-origin', signal: controller.signal, [initiator]: 'eventsource' });
        if (!live()) return;
        if (response.status !== 200 || !/^text\/event-stream\s*(;|$)/i.test(response.headers.get('content-type') ?? '')) { response.body?.cancel().catch(() => {}); return this.#end(false); }
        this.#state = 1; this.dispatchEvent(new Event('open'));
        const reader = response.body.pipeThrough(new TextDecoderStream()).getReader(), breaks = /\r\n?|\n/g, parts = [];
        // `skip` is true after a CR at the end of a chunk: an LF at the start of the next chunk ends no line.
        let data = '', type = '', id = this.#last, skip = false;
        const line = text => {
          if (!text) {
            this.#last = id;
            if (data) this.dispatchEvent(new MessageEvent(type || 'message', { data: data.slice(0, -1), origin: this.#origin, lastEventId: id }));
            data = type = '';
            return;
          }
          const colon = text.indexOf(':'), field = colon < 0 ? text : text.slice(0, colon);
          let value = colon < 0 ? '' : text.slice(colon + 1); if (value[0] === ' ') value = value.slice(1);
          if (field === 'data') data += value + '\n';
          else if (field === 'event') type = value;
          else if (field === 'id') { if (!value.includes('\0')) id = value; }
          else if (field === 'retry' && /^\d+$/.test(value)) this.#retry = +value;
        };
        while (live()) {
          const { value, done } = await reader.read();
          if (done || !live()) break;
          let at = skip && value[0] === '\n' ? 1 : 0;
          skip = false;
          while (live()) {
            breaks.lastIndex = at;
            const found = breaks.exec(value);
            if (!found) { if (at < value.length) parts.push(value.slice(at)); break; }
            parts.push(value.slice(at, found.index)); at = breaks.lastIndex;
            skip = found[0] === '\r' && at === value.length;
            line(parts.join('')); parts.length = 0;
          }
        }
        if (!live()) { reader.cancel().catch(() => {}); return; }
        this.#end(true);
      } catch (error) { if (live()) this.#end(!blocked.has(error)); }
    }
  }
  for (const [name, value] of Object.entries({ CONNECTING: 0, OPEN: 1, CLOSED: 2 })) {
    Object.defineProperty(EventSource, name, { value }); Object.defineProperty(EventSource.prototype, name, { value });
  }
  const pending = new Map(), queued = [], reads = new Map();
  let localRead = 0;
  const waiting = () => { for (const state of pending.values()) if (state.waiting) return true; return false; };
  const cleanup = (id, state) => {
    call('web.fetch.cancel', id); state.signal.removeEventListener('abort', state.onAbort);
    if (state.uploadReader) { const reader = state.uploadReader; state.uploadReader = null; reader.cancel(state.signal.reason).catch(() => {}).finally(() => reader.releaseLock()); }
    if (pending.delete(id)) queued.shift()?.();
  };
  // `initiator` names the API of a request for the devtools `network` tool.
  const uploadProgress = Symbol(), initiator = Symbol();
  const appTypes = { __proto__: null, wasm: 'application/wasm', json: 'application/json', js: 'text/javascript', mjs: 'text/javascript', css: 'text/css', html: 'text/html', htm: 'text/html', txt: 'text/plain', xml: 'text/xml', svg: 'image/svg+xml', png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', gif: 'image/gif', webp: 'image/webp', avif: 'image/avif', ico: 'image/x-icon', woff2: 'font/woff2', woff: 'font/woff', ttf: 'font/ttf', otf: 'font/otf', mp3: 'audio/mpeg', wav: 'audio/wav', ogg: 'audio/ogg', mp4: 'video/mp4', webm: 'video/webm', glb: 'model/gltf-binary', pdf: 'application/pdf' };
  if (globalThis.__omappBytes) globalThis.__omappBytes.types = appTypes;
  const timed = ({ url, start, ...fields }) => internal.__omappTiming('resource', url, start, { ...fields, responseEnd: performance.now() });
  const fetch = (input, init = undefined) => new Promise((resolve, reject) => {
    let request;
    try {
      request = new Request(input, init); request.signal.throwIfAborted();
      // The href is ASCII, with its scheme in lowercase.
      const href = request.url, protocol = href.slice(0, href.indexOf(':') + 1), hash = href.indexOf('#'), url = hash < 0 ? href : href.slice(0, hash);
      // A local response comes in a microtask, so an abort right after fetch() rejects it, and an abort later fails its body.
      const local = (body, list, statusText = 'OK', status = 200) => {
        const response = new Response(body, { status, headers: list }), signal = request.signal;
        Object.assign(responses.get(response), { url, type: 'basic', statusText }); headers.get(response.headers).guard = 4;
        if (response.body && signals.get(signal).sources?.size) bodySignals.set(response.body, signal);
        queueMicrotask(() => { if (signal.aborted) reject(signal.reason); else resolve(response); });
      };
      if (protocol === 'app:') {
        if (!['GET', 'HEAD'].includes(request.method)) throw new TypeError('Bundled assets require GET');
        const query = url.indexOf('?'), path = query < 0 ? url : url.slice(0, query), dot = path.lastIndexOf('.');
        const type = (dot > path.lastIndexOf('/') && appTypes[path.slice(dot + 1).toLowerCase()]) || 'application/octet-stream';
        const data = call('web.asset', url), finish = bytes => {
          if (!bytes) { reject(new TypeError('Failed to fetch')); return; }
          local(request.method === 'HEAD' ? null : decodeBytes(bytes), { 'content-type': type }, '');
        };
        const pool = typeof data === 'number';
        if (!pool && !reads.size) { finish(data); return; }
        // Fetches of app files resolve in the order they started.
        const signal = request.signal, read = { done: bytes => { signal.removeEventListener('abort', onAbort); finish(bytes); }, bytes: data, ready: !pool };
        const onAbort = () => { read.done = null; if (pool) call('web.asset.cancel', data); reject(signal.reason); };
        signal.addEventListener('abort', onAbort, { once: true });
        reads.set(pool ? data : --localRead, read);
        return;
      }
      if (protocol === 'data:') {
        const source = url.slice(5), comma = source.indexOf(',');
        if (comma < 0) throw new TypeError('Invalid data URL');
        let type = source.slice(0, comma), raw = source.slice(comma + 1), data;
        const base64 = /;base64$/i.test(type);
        if (!raw.includes('%')) { if (!base64) data = codec.encode(raw, 1); }
        else {
          const hex = code => code >= 48 && code <= 57 || (code | 32) >= 97 && (code | 32) <= 102;
          data = new Uint8Array(raw.length); let size = 0;
          for (let i = 0; i < raw.length; i++) {
            const code = raw.charCodeAt(i);
            if (code === 37 && hex(raw.charCodeAt(i + 1)) && hex(raw.charCodeAt(i + 2))) { data[size++] = parseInt(raw.slice(i + 1, i + 3), 16); i += 2; } else data[size++] = code;
          }
          data = data.subarray(0, size); raw = null;
        }
        if (base64) { type = type.slice(0, -7); data = Uint8Array.fromBase64(raw ?? codec.decode(data, 1)); }
        if (!type) type = 'text/plain;charset=US-ASCII'; else if (type.startsWith(';')) type = 'text/plain' + type;
        // As in Chrome, any method reads the data, and HEAD gives an empty body.
        local(request.method === 'HEAD' ? new Uint8Array() : data, { 'content-type': type }); return;
      }
      if (protocol === 'blob:') {
        let blob = objectURLs.get(url), status = 200; if (!blob || request.method !== 'GET') throw new TypeError('Invalid Blob URL request');
        // As in Chrome, a type that is not a MIME type gives an empty Content-Type.
        const list = { 'content-type': /^[!#$%&'*+.^_`|~0-9a-z-]+\/[!#$%&'*+.^_`|~0-9a-z-]+[\t ]*(?:;|$)/.test(blob.type) ? blob.type : '' }, range = request.headers.get('range');
        if (range !== null) {
          // A single range, as the standard parses it.
          const size = blob.size, match = /^bytes[\t ]*=[\t ]*(\d*)[\t ]*-[\t ]*(\d*)$/.exec(range);
          let start = match?.[1] ? Number(match[1]) : null, end = match?.[2] ? Number(match[2]) : null;
          if (start === null ? !end : start >= size || end !== null && start > end) throw new TypeError('Invalid range');
          if (start === null) { start = Math.max(size - end, 0); end = size - 1; } else if (end === null || end >= size) end = size - 1;
          blob = blob.slice(start, end + 1, blob.type); status = 206; list['content-range'] = `bytes ${start}-${end}/${size}`;
        }
        list['content-length'] = String(blob.size);
        local(blob, list, 'OK', status); return;
      }
    }
    catch (error) { reject(error); return; }
    const signal = request.signal;
    let id;
    const state = { signal, resolve, reject, waiting: true, request, controller: null, pullDone: null, sent: init?.[uploadProgress], timing: { initiatorType: init?.[initiator] === 'xhr' ? 'xmlhttprequest' : 'fetch', start: performance.now(), decodedBodySize: 0 } };
    state.onAbort = () => {
      reject(signal.reason); state.controller?.deref()?.error(signal.reason); state.pullDone?.();
      if (id !== undefined) cleanup(id, state);
    };
    signal.addEventListener('abort', state.onAbort, { once: true });
    const start = data => {
      let connecting = 0; for (const other of pending.values()) if (!other.controller) connecting++;
      if (connecting >= 64 || pending.size >= 256) { queued.push(() => start(data)); return; }
      try {
        signal.throwIfAborted();
        id = call('web.fetch.start', { url: request.url, method: request.method, headers: [...request.headers], redirect: request.redirect, body: data, stream: !!state.uploadReader, length: bodyLengths.get(request.body), progress: !!state.sent, kind: init?.[initiator] });
        pending.set(id, state);
      } catch (error) { if (state.uploadReader) { const reader = state.uploadReader; reader.cancel(error).catch(() => {}).finally(() => reader.releaseLock()); } signal.removeEventListener('abort', state.onAbort); reject(signal.aborted ? signal.reason : new TypeError(error.message)); queued.shift()?.(); }
    };
    if (request.body && !memoryBodies.has(request.body)) { state.uploadReader = request.body.getReader(); start(new Uint8Array()); }
    else if (request.body) consume(request, signal, false).then(start, error => { signal.removeEventListener('abort', state.onAbort); reject(error); });
    else start(new Uint8Array());
  });
  // The loads of elements. Unlike `fetch()`, they reach the handlers of `protocol.handle()` without `supportFetchAPI`.
  if (!node) internal.__omappLoad = (url, kind) => fetch(url, { [initiator]: kind });
  let beaconBytes = 0;
  globalThis.navigator ??= {};
  for (const [name, get] of Object.entries({ language: () => new Intl.DateTimeFormat().resolvedOptions().locale, languages: () => [navigator.language], onLine: () => true, cookieEnabled: () => true, maxTouchPoints: () => 0, vendor: () => '', appName: () => 'Netscape', appCodeName: () => 'Mozilla', appVersion: () => navigator.userAgent.replace(/^Mozilla\//, ''), product: () => 'Gecko', webdriver: () => false, pdfViewerEnabled: () => false, hardwareConcurrency: () => call('web.cpus') })) if (!(name in navigator)) Object.defineProperty(navigator, name, { get, configurable: true, enumerable: true });
  navigator.sendBeacon = (url, data = null) => {
    const request = new Request(url, { method: 'POST', body: data, credentials: 'include' });
    if (!['http:', 'https:'].includes(new URL(request.url).protocol)) throw new TypeError('Beacon requires HTTP or HTTPS');
    const body = memoryBodies.get(request.body);
    if (request.body && !body) throw new TypeError('Beacon does not accept stream bodies');
    const length = body?.byteLength ?? 0;
    if (beaconBytes + length > 65536) return false;
    beaconBytes += length;
    fetch(request).then(response => response.body?.cancel()).catch(() => {}).finally(() => { beaconBytes -= length; });
    return true;
  };
  const poll = () => {
    if (sockets.size) each(call('web.socket.poll'), event => { const socket = sockets.get(event.id); if (socket) socketEvent(socket, event); });
    for (const [id, state] of pending) if (state.controller && !state.controller.deref()) cleanup(id, state);
    if (jobs.size) for (const { id, value, error } of call('web.crypto.poll')) {
      const job = jobs.get(id); jobs.delete(id);
      if (error === undefined) job?.resolve(value); else job?.reject(new Error(error));
    }
    if (reads.size) {
      for (const { id, bytes } of call('web.asset.poll')) { const read = reads.get(id); if (read) { read.bytes = bytes; read.ready = true; } }
      for (const [id, read] of reads) { if (!read.ready) break; reads.delete(id); read.done?.(read.bytes); }
    }
    if (waiting()) for (const event of call('web.fetch.poll')) {
      const state = pending.get(event.id); if (!state) continue;
      state.waiting = false;
      if (event.kind === 'upload') {
        state.waiting = true;
        const reader = state.uploadReader;
        if (!reader) continue;
        reader.read().then(({ value, done }) => {
          if (!pending.has(event.id) || state.uploadReader !== reader) return;
          if (!done && !(value instanceof Uint8Array)) throw new TypeError('Body chunks must be Uint8Array');
          call('web.fetch.upload', event.id, done ? null : value);
          if (done) { reader.releaseLock(); state.uploadReader = null; }
        }).catch(error => { state.reject(error); cleanup(event.id, state); });
      } else if (event.kind === 'sent') {
        state.waiting = true;
        state.sent?.(event.bytes);
      } else if (event.kind === 'headers') {
        const manual = state.request.redirect === 'manual' && [301, 302, 303, 307, 308].includes(event.status);
        const empty = manual || state.request.method === 'HEAD' || [204, 205, 304].includes(event.status);
        const body = empty ? null : new ReadableStream({ type: 'bytes',
          start(controller) { state.controller = new WeakRef(controller); },
          pull() { state.waiting = true; call('web.fetch.pull', event.id); return new Promise(resolve => { state.pullDone = resolve; }); },
          cancel() { cleanup(event.id, state); state.pullDone?.(); },
        });
        const response = new Response(); bodies.set(response, body);
        if (body && signals.get(state.signal).sources?.size) bodySignals.set(body, state.signal);
        Object.assign(responses.get(response), { status: manual ? 0 : event.status, statusText: manual ? '' : event.statusText,
          headers: guardedHeaders(4, manual ? [] : event.headers), url: manual ? '' : event.url, redirected: event.redirected, type: manual ? 'opaqueredirect' : 'basic' });
        state.resolve(response);
        // The fetch no longer connects, so a queued fetch can start.
        if (!empty) queued.shift()?.();
        Object.assign(state.timing, { responseStart: performance.now(), responseStatus: event.status, url: event.url });
        if (empty) { timed(state.timing); cleanup(event.id, state); }
      } else if (event.kind === 'chunk') {
        if (event.bytes) { const bytes = decodeBytes(event.bytes); state.timing.decodedBodySize += bytes.length; state.controller.deref()?.enqueue(bytes); }
        state.pullDone?.(); state.pullDone = null;
      } else {
        if (event.kind === 'done') { timed(state.timing); const controller = state.controller?.deref(); if (controller) endBytes(controller); }
        // As in Chrome and Node.js, the message is the same for each network error, and the cause has the details.
        else { const error = new TypeError(node ? 'fetch failed' : 'Failed to fetch', { cause: Object.assign(new Error(event.message), event.code && { code: event.code, errno: event.errno, syscall: event.syscall }) }); if (event.blocked) blocked.add(error); state.reject(error); state.controller?.deref()?.error(error); }
        state.pullDone?.(); cleanup(event.id, state);
      }
    }
    return poll.pending();
  };
  poll.pending = () => sockets.size > 0 || reads.size > 0 || jobs.size > 0 || waiting();
  poll.eventState = event => eventStates.get(event);
  poll.parents = parents;
  poll.blobs = { lazyFile: (data, name, options) => { adopted = data; return new File([], name, options); }, objectURL: url => objectURLs.get(url), bytes: bytesOf };
  poll.listeners = (target, type) => (eventTargets.get(target)?.get(String(type)) ?? []).map(item => item.callback);
  class ProgressEvent extends Event {
    constructor(type, init = {}) { super(type, init); this.lengthComputable = !!init.lengthComputable; this.loaded = Number(init.loaded) || 0; this.total = Number(init.total) || 0; }
  }
  const fireXhr = (target, type, init = {}) => { const event = type === 'readystatechange' ? new Event(type) : new ProgressEvent(type, init); target.dispatchEvent(event); };
  class XMLHttpRequestEventTarget extends EventTarget {}
  class XMLHttpRequestUpload extends XMLHttpRequestEventTarget {}
  class XMLHttpRequest extends XMLHttpRequestEventTarget {
    static UNSENT = 0; static OPENED = 1; static HEADERS_RECEIVED = 2; static LOADING = 3; static DONE = 4;
    UNSENT = 0; OPENED = 1; HEADERS_RECEIVED = 2; LOADING = 3; DONE = 4;
    upload = new XMLHttpRequestUpload(); readyState = 0; status = 0; statusText = ''; responseURL = ''; responseType = ''; timeout = 0; withCredentials = false;
    #method; #url; #headers; #mime = null; #request = null;
    #state(value) { this.readyState = value; fireXhr(this, 'readystatechange'); }
    #drop() { const request = this.#request; clearTimeout(request?.timer); this.#request = null; this.status = 0; this.statusText = ''; this.responseURL = ''; return request; }
    #fail(type) {
      const { uploading } = this.#drop();
      this.#state(4);
      if (uploading) { fireXhr(this.upload, type); fireXhr(this.upload, 'loadend'); }
      fireXhr(this, type); fireXhr(this, 'loadend');
    }
    open(method, url, async = true) {
      if (async === false) throw new DOMException('Synchronous requests are not supported', 'InvalidAccessError');
      let address; try { address = new URL(url, apiBase()).href; } catch { throw new DOMException('Invalid URL', 'SyntaxError'); }
      this.#request?.controller?.abort(); this.#drop();
      this.#method = String(method).toUpperCase(); this.#url = address; this.#headers = guardedHeaders(1);
      this.#state(1);
    }
    setRequestHeader(name, value) {
      if (this.readyState !== 1 || this.#request) throw new DOMException('The request is not open', 'InvalidStateError');
      try { this.#headers.append(name, value); } catch (error) { throw new DOMException(error.message, 'SyntaxError'); }
    }
    overrideMimeType(mime) { this.#mime = String(mime); }
    getResponseHeader(name) { return this.#request?.response?.headers.get(name) ?? null; }
    getAllResponseHeaders() { const response = this.#request?.response; return response ? [...response.headers].map(([name, value]) => `${name}: ${value}\r\n`).join('') : ''; }
    send(body = null) {
      if (this.readyState !== 1 || this.#request) throw new DOMException('The request is not open', 'InvalidStateError');
      const bodied = body !== null && !['GET', 'HEAD'].includes(this.#method);
      const total = !bodied ? 0 : body.size ?? body.byteLength ?? (typeof body === 'string' ? new TextEncoder().encode(body).length : 0);
      const controller = new AbortController(), request = this.#request = { controller, timer: undefined, response: null, chunks: [], size: 0, uploading: bodied };
      fireXhr(this, 'loadstart');
      if (bodied) fireXhr(this.upload, 'loadstart', { lengthComputable: true, loaded: 0, total });
      let timedOut = false, reported = -Infinity;
      if (this.timeout > 0) request.timer = setTimeout(() => { timedOut = true; controller.abort(); }, this.timeout);
      // As in Chrome, upload progress fires at most every 50 ms.
      const sent = loaded => {
        const now = performance.now();
        if (request !== this.#request || !request.uploading || now - reported < 50) return;
        reported = now; fireXhr(this.upload, 'progress', { lengthComputable: true, loaded, total });
      };
      (async () => {
        const response = await fetch(this.#url, { method: this.#method, headers: this.#headers, body: bodied ? body : undefined, signal: controller.signal, credentials: this.withCredentials ? 'include' : 'same-origin', [uploadProgress]: bodied ? sent : undefined, [initiator]: 'xhr' });
        if (request !== this.#request) return;
        if (bodied) { request.uploading = false; for (const type of ['progress', 'load', 'loadend']) fireXhr(this.upload, type, { lengthComputable: true, loaded: total, total }); }
        request.response = response; this.status = response.status; this.statusText = response.statusText; this.responseURL = response.url;
        this.#state(2);
        const length = Number(response.headers.get('content-length')) || 0, reader = response.body?.getReader();
        while (reader) {
          const { value, done } = await reader.read();
          if (request !== this.#request) { reader.cancel().catch(() => {}); return; }
          if (done) break;
          request.chunks.push(value); request.size += value.length;
          this.#state(3);
          fireXhr(this, 'progress', { lengthComputable: length > 0, loaded: request.size, total: length });
        }
        if (request !== this.#request) return;
        clearTimeout(request.timer); request.controller = null;
        this.#state(4);
        fireXhr(this, 'load', { lengthComputable: length > 0, loaded: request.size, total: length });
        fireXhr(this, 'loadend', { lengthComputable: length > 0, loaded: request.size, total: length });
      })().catch(() => { if (request === this.#request) this.#fail(timedOut ? 'timeout' : 'error'); });
    }
    abort() {
      const controller = this.#request?.controller;
      if (controller) { this.#fail('abort'); controller.abort(); }
      // As the standard says, only a done request goes back to UNSENT, so an open request without `send()` stays open.
      if (this.readyState === 4) { this.#drop(); this.readyState = 0; }
    }
    // The bytes, the text and the response value are made once and kept, so progress handlers that read them stay linear.
    get #bytes() {
      const request = this.#request;
      if (!request) return new Uint8Array();
      if (request.bytes?.length !== request.size) {
        const bytes = request.bytes = new Uint8Array(request.size); let at = 0;
        for (const chunk of request.chunks) { bytes.set(chunk, at); at += chunk.length; }
      }
      return request.bytes;
    }
    get #text() {
      const request = this.#request;
      if (!request) return '';
      request.decoder ??= new TextDecoder(); request.text ??= ''; request.decoded ??= 0;
      while (request.decoded < request.chunks.length) request.text += request.decoder.decode(request.chunks[request.decoded++], { stream: true });
      if (this.readyState === 4 && !request.flushed) { request.flushed = true; request.text += request.decoder.decode(); }
      return request.text;
    }
    get responseText() { if (this.responseType !== '' && this.responseType !== 'text') throw new DOMException('The response is not text', 'InvalidStateError'); return this.readyState < 3 ? '' : this.#text; }
    get responseXML() {
      const request = this.#request;
      if (this.responseType !== 'document' || this.readyState !== 4 || !globalThis.DOMParser || !request?.size) return null;
      return request.document ??= new DOMParser().parseFromString(this.#text, 'text/html');
    }
    get response() {
      const request = this.#request, response = request?.response, type = this.responseType;
      if (type === '' || type === 'text') return this.responseText;
      if (this.readyState !== 4 || !response) return null;
      if (request.valueType === type) return request.value;
      let value = null;
      if (type === 'json') { try { value = JSON.parse(this.#text); } catch {} }
      // The value owns the bytes, so the cache lets them go.
      else if (type === 'arraybuffer') { value = this.#bytes.buffer; request.bytes = null; }
      else if (type === 'blob') { value = adopt(this.#bytes, this.#mime ?? response.headers.get('content-type') ?? ''); request.bytes = null; }
      else value = this.responseXML;
      request.valueType = type; request.value = value;
      return value;
    }
  }
  class FileReader extends EventTarget {
    static EMPTY = 0; static LOADING = 1; static DONE = 2;
    EMPTY = 0; LOADING = 1; DONE = 2;
    readyState = 0; result = null; error = null;
    #run = 0;
    #fire(type, loaded, total) { this.dispatchEvent(new ProgressEvent(type, { lengthComputable: true, loaded, total })); }
    #read(blob, convert) {
      if (!(blob instanceof Blob)) throw new TypeError('Expected a Blob');
      if (this.readyState === 1) throw new DOMException('The reader is already busy', 'InvalidStateError');
      this.readyState = 1; this.result = this.error = null;
      // Each event fires in its own task, so the promise jobs of a listener run before the next event, as in browsers.
      const run = ++this.#run, size = blob.size, task = fn => setTimeout(() => { if (run === this.#run) fn(); }, 0);
      task(() => {
        this.#fire('loadstart', 0, size);
        blob.arrayBuffer().then(buffer => task(() => {
          if (size) this.#fire('progress', size, size);
          task(() => {
            this.result = convert(buffer); this.readyState = 2;
            this.#fire('load', size, size);
            task(() => { if (this.readyState !== 1) this.#fire('loadend', size, size); });
          });
        }), error => task(() => {
          this.error = error; this.readyState = 2;
          this.#fire('error', 0, size);
          task(() => { if (this.readyState !== 1) this.#fire('loadend', 0, size); });
        }));
      });
    }
    readAsArrayBuffer(blob) { this.#read(blob, buffer => buffer); }
    readAsBinaryString(blob) { this.#read(blob, buffer => codec.decode(buffer, 1)); }
    // A BOM picks the encoding. Else an unknown label falls back to the charset of the blob type, then to UTF-8.
    readAsText(blob, encoding) {
      this.#read(blob, buffer => {
        const head = new Uint8Array(buffer, 0, Math.min(3, buffer.byteLength));
        const bom = head[0] === 0xEF && head[1] === 0xBB && head[2] === 0xBF ? 'utf-8' : head[0] === 0xFE && head[1] === 0xFF ? 'utf-16be' : head[0] === 0xFF && head[1] === 0xFE ? 'utf-16le' : undefined;
        for (const label of [bom, encoding, /;\s*charset="?([^";\s]+)/i.exec(blob.type)?.[1], 'utf-8']) if (label !== undefined) try { return new TextDecoder(label).decode(buffer); } catch {}
      });
    }
    readAsDataURL(blob) { this.#read(blob, buffer => `data:${blob.type || 'application/octet-stream'};base64,${new Uint8Array(buffer).toBase64()}`); }
    abort() {
      if (this.readyState !== 1) { this.result = null; return; }
      this.#run++; this.readyState = 2; this.result = null;
      this.#fire('abort', 0, 0); if (this.readyState !== 1) this.#fire('loadend', 0, 0);
    }
  }
  const progress = ['loadstart', 'progress', 'abort', 'error', 'load', 'timeout', 'loadend'];
  for (const [Type, names] of [[WebSocket, ['open', 'message', 'error', 'close']], [EventSource, ['open', 'message', 'error']], [XMLHttpRequestEventTarget, progress], [XMLHttpRequest, ['readystatechange']], [FileReader, progress]]) defineHandlers(Type.prototype, names);
  // As in Chrome, interfaces are not enumerable on the global object, and operations and attributes are. An interface
  // has its name as its tag.
  for (const [name, value] of Object.entries({ FileReader, ProgressEvent, XMLHttpRequest, XMLHttpRequestEventTarget, XMLHttpRequestUpload, DOMException, Event, CustomEvent, ErrorEvent, EventTarget, AbortSignal, AbortController, TaskSignal, TaskController, TaskPriorityChangeEvent, TextEncoder, TextDecoder, TextEncoderStream,
    TextDecoderStream, URL, URLSearchParams, Headers, Request, Response, Blob, File, FormData, fetch, WebSocket, MessageEvent, CloseEvent })) {
    Object.defineProperty(globalThis, name, { value, writable: true, configurable: true, enumerable: name[0] > 'Z' });
    if (name[0] < 'a' && !Object.hasOwn(value.prototype, Symbol.toStringTag)) Object.defineProperty(value.prototype, Symbol.toStringTag, { value: name, configurable: true });
  }
  // Like Node.js and Electron, the main process has no global `EventSource`, only the one of `undici`.
  if (!node) globalThis.EventSource = EventSource;
  poll.EventSource = EventSource;
  return poll;
};
