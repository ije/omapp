// The glue of a realm between the engine and Rust. `host(id, ...values)` suspends the script and runs a native function.
// A `Box` gives Rust a handle of a value that the engine would copy, like an array or a buffer, or carries an exception.
(() => {
  const host = globalThis.__ljsHost, context = globalThis.__ljsAsyncContext, proxy = globalThis.__ljsIsProxy, stack = globalThis.__ljsStack, clone = globalThis.__ljsClone, decode = globalThis.__ljsDecode, encode = globalThis.__ljsEncode, watchRef = globalThis.__ljsWatchRef;
  // omapp has its own forms of the web APIs of the engine.
  for (const name of ['__ljsHost', '__ljsAsyncContext', '__ljsIsProxy', '__ljsStack', '__ljsClone', '__ljsDecode', '__ljsEncode', '__ljsWatchRef', 'print', 'setTimeout', 'setInterval', 'clearTimeout', 'clearInterval', 'queueMicrotask', 'structuredClone', 'DOMException', 'console', 'performance']) delete globalThis[name];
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
  // The stack of V8, with `Error.captureStackTrace`, `stackTraceLimit` and `prepareStackTrace`. The engine gives frames of
  // [function, file, line, column, flags]: 1 is a constructor, 4 the top level, 8 eval code and 16 the place of a syntax
  // error, which V8 leaves out.
  const text = ([name, file, line, column, flags]) => {
    const place = line ? `${file}:${line}:${column}` : file;
    return name || flags & 1 ? `${flags & 1 ? 'new ' : ''}${name || '<anonymous>'} (${place})` : place;
  };
  const site = frame => {
    const [name, file, line, column, flags] = frame, none = () => undefined, nil = () => null, no = () => false, script = () => file === '<anonymous>' ? undefined : file;
    return { getThis: none, getTypeName: nil, getFunction: none, getFunctionName: () => name || null, getMethodName: nil, getFileName: script, getScriptNameOrSourceURL: script, getLineNumber: () => line || null, getColumnNumber: () => column || null, getEvalOrigin: none, isToplevel: () => !!(flags & 4), isEval: () => !!(flags & 8), isNative: no, isConstructor: () => !!(flags & 1), isAsync: no, isPromiseAll: no, getPromiseIndex: nil, toString: () => text(frame) };
  };
  const limit = () => { const { stackTraceLimit } = Error; return typeof stackTraceLimit === 'number' ? stackTraceLimit : 0; };
  const stackOf = (error, frames) => {
    frames = frames.filter(frame => !(frame[4] & 16) && frame[1] !== 'omapp:prelude').slice(0, limit());
    const { prepareStackTrace: prepare } = Error;
    if (typeof prepare === 'function') return prepare(error, frames.map(site));
    let head;
    try { head = apply(Error.prototype.toString, error, []); } catch { head = 'Error'; }
    return [head, ...frames.map(frame => `    at ${text(frame)}`)].join('\n');
  };
  stack(null);
  stack(stackOf);
  define(Error, 'stackTraceLimit', { value: 10, writable: true, enumerable: true, configurable: true });
  const { captureStackTrace } = { captureStackTrace(target, above) {
    define(target, 'stack', { value: stackOf(target, stack(undefined, limit() + 8, typeof above === 'function' ? above : captureStackTrace)), writable: true, configurable: true });
  } };
  define(Error, 'captureStackTrace', { writable: true, configurable: true, value: captureStackTrace });
  const box = value => typeof value === 'object' && value !== null ? new Box(value) : value;
  const caught = error => { host(0, new Box(error)); };
  const result = value => typeof value === 'object' && value !== null ? open(value) : value;
  const add = (list, value) => { list[list.length] = value; }, spread = values => apply(host, undefined, values);
  // Rust opens the handles in an array before it returns it, so only the result itself can be a handle. The engine reads
  // `arguments` in place, without an object, only in a function of simple statements like this one.
  const native = id => function() {
    const count = arguments.length;
    let value;
    if (count === 1) value = host(id, arguments[0]);
    else if (count === 0) value = host(id);
    else if (count === 4) value = host(id, arguments[0], arguments[1], arguments[2], arguments[3]);
    else if (count === 3) value = host(id, arguments[0], arguments[1], arguments[2]);
    else if (count === 2) value = host(id, arguments[0], arguments[1]);
    else if (count === 5) value = host(id, arguments[0], arguments[1], arguments[2], arguments[3], arguments[4]);
    else {
      const values = [id];
      for (let i = 0; i < count; i++) add(values, arguments[i]);
      value = spread(values);
    }
    value = result(value);
    return value;
  };
  const opened = values => { for (let i = 0; i < values.length; i++) values[i] = deep(values[i]); return values; };
  return [
    // Calls with a copied result, and with a handle of the result.
    (fn, self, ...args) => { try { return apply(open(fn), open(self), opened(args)); } catch (error) { caught(error); } },
    (fn, self, ...args) => { try { return box(apply(open(fn), open(self), opened(args))); } catch (error) { caught(error); } },
    // Native functions, with copied arguments, and with `this`, `new.target` and handles of the arguments.
    (id, name) => define(native(id), 'name', { value: name, configurable: true }),
    (id, name) => define(function(...args) { for (let i = 0; i < args.length; i++) args[i] = box(args[i]); return result(host(id, ...args)); }, 'name', { value: name, configurable: true }),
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
        for (const key of Object.keys(value)) {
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
    // The file, line and column of an error for its `error` event. As in Chrome, a value without a place takes the one of
    // the caller of `above`.
    (error, above) => (stack(error, 1) ?? (above ? stack(undefined, 1, above) : undefined))?.[0]?.slice(1) ?? [],
    clone,
    decode,
    encode,
    watchRef,
    value => new Box(deep(value)),
  ];
})()
