globalThis.__omappNodeTest = ({ assert, process, inspect }) => {
  const tracker = () => {
    const mocks = [];
    const fn = (original = function () {}, implementation = original, options = {}) => {
      if (implementation && typeof implementation === 'object') [options, implementation] = [implementation, original];
      const calls = [], once = new Map();
      let impl = implementation, restore = () => {};
      const call = (self, args, target, run) => {
        const use = once.get(calls.length) ?? impl;
        once.delete(calls.length);
        if (options.times && calls.length + 1 >= options.times) impl = original;
        const record = { __proto__: null, arguments: args, error: undefined, result: undefined, stack: new Error(), target, this: self };
        calls.push(record);
        try { return record.result = run(use); } catch (error) { record.error = error; throw error; }
      };
      const mock = { calls, callCount: () => calls.length, mockImplementation(f) { impl = f; }, mockImplementationOnce(f, at = calls.length) { once.set(at, f); }, resetCalls() { calls.length = 0; }, restore: () => restore() };
      const mocked = new Proxy(original, {
        apply: (_, self, args) => call(self, args, undefined, use => Reflect.apply(use, self, args)),
        construct: (_, args, target) => call(undefined, args, target, use => Reflect.construct(use, args, target === mocked ? use : target)),
        get: (target, key, receiver) => key === 'mock' ? mock : Reflect.get(target, key, receiver)
      });
      mocks.push(mock);
      return [mocked, value => restore = value];
    };
    const method = (object, name, implementation, options = {}) => {
      if (implementation && typeof implementation === 'object') [options, implementation] = [implementation, undefined];
      let owner = object, descriptor;
      while (owner && !(descriptor = Object.getOwnPropertyDescriptor(owner, name))) owner = Object.getPrototypeOf(owner);
      if (!descriptor) throw Object.assign(new TypeError(`The argument 'methodName' must be a method. Received ${String(name)}`), { code: 'ERR_INVALID_ARG_VALUE' });
      const key = options.getter ? 'get' : options.setter ? 'set' : 'value', original = descriptor[key];
      const [mocked, onRestore] = fn(original, implementation ?? original, options), own = owner === object;
      Object.defineProperty(object, name, key === 'value' ? { configurable: true, enumerable: descriptor.enumerable, writable: true, value: mocked } : { ...descriptor, configurable: true, [key]: mocked });
      onRestore(() => own ? Object.defineProperty(object, name, descriptor) : delete object[name]);
      return mocked;
    };
    return {
      fn: (...args) => fn(...args)[0], method,
      getter: (object, name, implementation, options) => method(object, name, implementation, { ...options, getter: true }),
      setter: (object, name, implementation, options) => method(object, name, implementation, { ...options, setter: true }),
      restoreAll() { for (const mock of mocks) mock.restore(); },
      reset() { this.restoreAll(); mocks.length = 0; }
    };
  };

  const node = (parent, args, suite) => {
    const fn = args.find(arg => typeof arg === 'function'), options = args.find(arg => arg && typeof arg === 'object') ?? {};
    const name = typeof args[0] === 'string' ? args[0] : fn?.name || '<anonymous>';
    const test = { parent, name, fn, suite, skip: options.skip, todo: options.todo, depth: parent.depth + 1, hooks: { before: [], after: [], beforeEach: [], afterEach: [] }, failed: 0, count: 0 };
    test.queue = new Promise(resolve => test.open = resolve);
    return test;
  };
  const root = { depth: -1, hooks: { before: [], after: [], beforeEach: [], afterEach: [] }, count: 0, queue: Promise.resolve() };
  let current = null, pending = 0;
  process.once('exit', () => { if (pending) { process.exitCode = 1; console.log(`not ok - ${pending} tests did not finish`); } });
  const add = (parent, test) => { pending++; return parent.queue = parent.queue.then(() => run(test)); };
  const hook = (key, test, context) => test.hooks[key].reduce((chain, fn) => chain.then(() => fn(context)), Promise.resolve());
  const run = async test => {
    const { parent } = test, controller = new AbortController(), errors = [];
    let mock = null, skip = test.skip, todo = test.todo;
    const context = {
      name: test.name, signal: controller.signal, assert,
      get fullName() { const names = []; for (let at = test; at !== root; at = at.parent) names.unshift(at.name); return names.join(' > '); },
      get mock() { return mock ??= tracker(); },
      diagnostic: message => console.log(`${'  '.repeat(test.depth)}# ${message}`),
      skip: message => { skip = message ?? true; }, todo: message => { todo = message ?? true; },
      plan() {}, runOnly() {},
      test: (...args) => add(test, node(test, args)),
      before: fn => test.hooks.before.push(fn), after: fn => test.hooks.after.push(fn), beforeEach: fn => test.hooks.beforeEach.push(fn), afterEach: fn => test.hooks.afterEach.push(fn)
    };
    const ancestors = [];
    for (let at = parent; at; at = at.parent) ancestors.unshift(at);
    const guard = async step => { try { await step(); } catch (error) { errors.push(error); } };
    if (!skip) {
      if (!parent.started) { parent.started = true; await guard(() => hook('before', parent, context)); }
      if (!test.suite) for (const at of ancestors) await guard(() => hook('beforeEach', at, context));
      if (!errors.length) await guard(async () => {
        if (test.suite) { await test.body; test.open(); return; }
        test.open();
        if (!test.fn) return;
        const previous = current;
        current = test;
        try {
          if (test.fn.length < 2) await test.fn(context);
          else await new Promise((resolve, reject) => test.fn(context, error => error ? reject(error) : resolve()));
        } finally { current = previous; }
      });
      // After an error the body did not open the queue, and its subtests must still end.
      test.open();
      for (let queue; queue !== test.queue;) await (queue = test.queue);
      await guard(() => hook('after', test, context));
      if (!test.suite) for (const at of ancestors.reverse()) await guard(() => hook('afterEach', at, context));
    }
    controller.abort();
    mock?.reset();
    if (test.failed && !errors.length) errors.push(new Error(`${test.failed} subtest${test.failed > 1 ? 's' : ''} failed`));
    const indent = '  '.repeat(test.depth), failed = errors.length > 0;
    console.log(`${indent}${failed ? 'not ok' : 'ok'} ${++parent.count} - ${test.name}${skip ? ` # SKIP${skip === true ? '' : ' ' + skip}` : todo ? ` # TODO${todo === true ? '' : ' ' + todo}` : ''}`);
    for (const error of errors) console.log(inspect(error).replace(/^/gm, indent + '  '));
    if (failed && !todo) { parent.failed = (parent.failed ?? 0) + 1; process.exitCode = 1; }
    if (!--pending && parent === root) await guard(() => hook('after', root, context));
  };
  const make = (suite, preset) => (...args) => {
    const parent = current ?? root, test = node(parent, args, suite);
    Object.assign(test, preset);
    if (suite && !test.skip) {
      current = test;
      try { test.body = test.fn?.(); } finally { current = parent === root ? null : parent; }
    }
    return add(parent, test);
  };
  const variants = suite => Object.assign(make(suite), { skip: make(suite, { skip: true }), todo: make(suite, { todo: true }), only: make(suite) });
  const test = variants(false), describe = variants(true), on = key => fn => (current ?? root).hooks[key].push(fn);
  return Object.assign(test, { test, it: test, describe, suite: describe, before: on('before'), after: on('after'), beforeEach: on('beforeEach'), afterEach: on('afterEach'), mock: tracker(), assert });
};
