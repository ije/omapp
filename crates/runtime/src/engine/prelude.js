// The glue of a realm between the engine and Rust. `host(id, ...values)` suspends the script and runs a native function.
// A `Box` gives Rust a handle of a value that the engine would copy, like an array or a buffer, or carries an exception.
(() => {
  const host = globalThis.__ljsHost, context = globalThis.__ljsAsyncContext, proxy = globalThis.__ljsIsProxy;
  for (const name of ['__ljsHost', '__ljsAsyncContext', '__ljsIsProxy']) delete globalThis[name];
  const apply = Reflect.apply, stringify = JSON.stringify, parse = JSON.parse, define = Object.defineProperty, create = Object.create, Bytes = Uint8Array, Text = String, isView = ArrayBuffer.isView, isArray = Array.isArray, collect = Array.from;
  class Box {
    #value; #thrown;
    constructor(value, thrown) { this.#value = value; this.#thrown = thrown; }
    static open(value) {
      if (typeof value !== 'object' || value === null || !(#value in value)) return value;
      if (value.#thrown) throw value.#value;
      return value.#value;
    }
    static read(box) { return box.#value; }
  }
  const { open, read } = Box;
  const box = value => typeof value === 'object' && value !== null ? new Box(value) : value;
  const caught = error => { host(0, new Box(error)); };
  const opened = values => { for (let i = 0; i < values.length; i++) values[i] = open(values[i]); return values; };
  const kind = value => typeof value === 'function' ? 8 : typeof value === 'symbol' ? 6 : typeof value === 'bigint' ? 7 : 5;
  return [
    // Calls with a copied result, and with a handle of the result.
    (fn, self, ...args) => { try { return apply(open(fn), open(self), opened(args)); } catch (error) { caught(error); } },
    (fn, self, ...args) => { try { return box(apply(open(fn), open(self), opened(args))); } catch (error) { caught(error); } },
    // Native functions, with copied arguments, and with `this`, `new.target` and handles of the arguments.
    (id, name) => define(function(...args) { return open(host(id, ...args)); }, 'name', { value: name, configurable: true }),
    (id, name) => define(function(...args) { for (let i = 0; i < args.length; i++) args[i] = box(args[i]); return open(host(id, ...args)); }, 'name', { value: name, configurable: true }),
    // A script, which Rust gives as the result of this call.
    () => { try { return host(1); } catch (error) { caught(error); } },
    () => { try { return box(host(1)); } catch (error) { caught(error); } },
    value => new Box(open(value)),
    value => kind(read(value)),
    kind,
    value => read(value),
    (object, key) => { try { return box(open(object)[key]); } catch (error) { caught(error); } },
    (object, key, value) => { try { open(object)[key] = open(value); } catch (error) { caught(error); } },
    value => { try { return Text(open(value)); } catch { return 'Unknown error'; } },
    value => { try { return stringify(open(value)); } catch (error) { caught(error); } },
    (message, code) => { const error = new Error(message); if (code !== undefined) error.code = code; return new Box(error); },
    value => new Box(open(value), true),
    () => new Box(create(null)),
    buffer => new Box(new Bytes(buffer)),
    // The buffers of a payload go to the places of their `$omappBytes` markers. Views of one buffer share it.
    (text, buffers) => {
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
    value => context(value),
    value => proxy(value),
    value => { value = open(value); return isArray(value) || isView(value) || value instanceof ArrayBuffer || value instanceof SharedArrayBuffer ? value : undefined; },
    value => +open(value),
  ];
})()
