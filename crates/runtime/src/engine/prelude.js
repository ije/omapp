// The glue of a realm between the engine and Rust. `host(id, ...values)` suspends the script and runs a native function.
// A `Box` gives Rust a handle of a value that the engine would copy, like an array or a buffer, or carries an exception.
(() => {
  const host = globalThis.__ljsHost, context = globalThis.__ljsAsyncContext, proxy = globalThis.__ljsIsProxy;
  // omapp has its own forms of the web APIs of the engine.
  for (const name of ['__ljsHost', '__ljsAsyncContext', '__ljsIsProxy', 'print', 'setTimeout', 'setInterval', 'clearTimeout', 'clearInterval', 'queueMicrotask', 'structuredClone', 'DOMException', 'console', 'performance']) delete globalThis[name];
  // Errors of the callbacks go to `reportError()`. The engine would only give their text to Rust.
  const Registry = globalThis.FinalizationRegistry, callbacks = new Proxy(Registry, { construct: (target, [callback], type) => Reflect.construct(target, [typeof callback !== 'function' ? callback : value => {
    try { callback(value); } catch (error) { if (!globalThis.reportError) throw error; globalThis.reportError(error); }
  }], type) });
  Object.defineProperty(globalThis, 'FinalizationRegistry', { value: callbacks, writable: true, configurable: true });
  Registry.prototype.constructor = callbacks;
  const apply = Reflect.apply, stringify = JSON.stringify, parse = JSON.parse, define = Object.defineProperty, create = Object.create, Bytes = Uint8Array, Text = String, isView = ArrayBuffer.isView, isArray = Array.isArray, collect = Array.from;
  class Box {
    #value; #thrown;
    constructor(value, thrown) { this.#value = value; this.#thrown = thrown; }
    static open(value) {
      if (typeof value !== 'object' || value === null) return value;
      if (!(#value in value)) return value;
      if (value.#thrown) throw value.#value;
      return value.#value;
    }
  }
  const { open } = Box;
  // An array that Rust made can hold handles. The arrays of scripts can have getters, so only `open` is for them.
  const deep = value => {
    if (!isArray(value)) return open(value);
    for (let i = 0; i < value.length; i++) { const item = value[i], opened = deep(item); if (opened !== item) value[i] = opened; }
    return value;
  };
  // The stack of V8: the message, `Error.captureStackTrace`, `stackTraceLimit` and `prepareStackTrace`. The engine has
  // only the names of functions, with no places.
  const { get: frames, set } = Object.getOwnPropertyDescriptor(Error.prototype, 'stack'), lines = error => apply(frames, error, []).split('\n').slice(1);
  const site = line => {
    const name = line.slice(7), known = name[0] !== '<', none = () => undefined, nil = () => null, no = () => false;
    return { getThis: none, getTypeName: nil, getFunction: none, getFunctionName: () => known ? name : null, getMethodName: nil, getFileName: none, getScriptNameOrSourceURL: none, getLineNumber: nil, getColumnNumber: nil, getEvalOrigin: none, isToplevel: () => !known, isEval: no, isNative: no, isConstructor: no, isAsync: no, isPromiseAll: no, getPromiseIndex: nil, toString: () => name };
  };
  const stackOf = (error, lines) => {
    const { stackTraceLimit: limit, prepareStackTrace: prepare } = Error;
    if (typeof limit === 'number') lines = lines.slice(0, limit);
    if (typeof prepare === 'function') return prepare(error, lines.map(site));
    let head;
    try { head = apply(Error.prototype.toString, error, []); } catch { head = 'Error'; }
    return [head, ...lines].join('\n');
  };
  const stacks = new WeakMap(), isError = Error.isError;
  define(Error.prototype, 'stack', { configurable: true, set, get: { get stack() {
    if (!isError(this)) return undefined;
    // `prepareStackTrace` can read the stack of the same error.
    if (!stacks.has(this)) { const all = lines(this); stacks.set(this, undefined); stacks.set(this, stackOf(this, all)); }
    return stacks.get(this);
  } }.__lookupGetter__('stack') });
  define(Error, 'stackTraceLimit', { value: 10, writable: true, enumerable: true, configurable: true });
  define(Error, 'captureStackTrace', { writable: true, configurable: true, value: { captureStackTrace(target, above) {
    let all = lines(new Error()).slice(1);
    const at = typeof above === 'function' ? all.findIndex(line => line.slice(7) === (above.name || '<anonymous>')) : -1;
    if (at >= 0) all = all.slice(at + 1);
    define(target, 'stack', { value: stackOf(target, all), writable: true, configurable: true });
  } }.captureStackTrace });
  const box = value => typeof value === 'object' && value !== null ? new Box(value) : value;
  const caught = error => { host(0, new Box(error)); };
  const opened = values => { for (let i = 0; i < values.length; i++) values[i] = deep(values[i]); return values; };
  return [
    // Calls with a copied result, and with a handle of the result.
    (fn, self, ...args) => { try { return apply(open(fn), open(self), opened(args)); } catch (error) { caught(error); } },
    (fn, self, ...args) => { try { return box(apply(open(fn), open(self), opened(args))); } catch (error) { caught(error); } },
    // Native functions, with copied arguments, and with `this`, `new.target` and handles of the arguments.
    (id, name) => define(function(...args) { return deep(host(id, ...args)); }, 'name', { value: name, configurable: true }),
    (id, name) => define(function(...args) { for (let i = 0; i < args.length; i++) args[i] = box(args[i]); return deep(host(id, ...args)); }, 'name', { value: name, configurable: true }),
    // A script, which Rust gives as the result of this call.
    () => { try { return host(1); } catch (error) { caught(error); } },
    () => { try { return box(host(1)); } catch (error) { caught(error); } },
    value => new Box(open(value)),
    value => { value = open(value); return typeof value === 'function' ? 8 : typeof value === 'symbol' ? 6 : typeof value === 'bigint' ? 7 : 5; },
    (object, key) => { try { return box(open(object)[key]); } catch (error) { caught(error); } },
    (object, key, value) => { try { open(object)[key] = deep(value); } catch (error) { caught(error); } },
    value => { try { return Text(open(value)); } catch { return 'Unknown error'; } },
    value => { try { return stringify(open(value)); } catch (error) { caught(error); } },
    (message, code) => { const error = new Error(message); if (code !== undefined) error.code = code; return new Box(error); },
    value => new Box(open(value), true),
    () => new Box(create(null)),
    value => { value = open(value); return new Box(value instanceof ArrayBuffer || value instanceof SharedArrayBuffer ? new Bytes(value) : value); },
    // The buffers of a payload go to the places of their `$omappBytes` markers. Views of one buffer share it.
    (text, buffers) => {
      deep(buffers);
      const view = index => { const value = buffers[index]; return value instanceof ArrayBuffer || value instanceof SharedArrayBuffer ? new Bytes(value) : isView(value) ? new Bytes(value.buffer, value.byteOffset, value.byteLength) : value; };
      const fill = value => {
        for (const key in value) {
          const item = value[key];
          if (typeof item !== 'object' || item === null) continue;
          if (item.$omappBytes !== undefined) value[key] = view(item.$omappBytes);
          else fill(item);
        }
        return value;
      };
      return new Box(fill({ value: parse(text) }).value);
    },
    (...value) => context(...value),
    value => proxy(value),
    value => { value = open(value); return isArray(value) || isView(value) || value instanceof ArrayBuffer || value instanceof SharedArrayBuffer ? value : undefined; },
    value => +open(value),
  ];
})()
