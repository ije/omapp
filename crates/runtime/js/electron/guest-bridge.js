// One end of the bridge between the world of the preload and the page of a web view. They share only the DOM, so a call
// is an event with a secret name and a cloned `detail`. Each end keeps the functions that it needs before the scripts
// of the page run, so page code can't change or see the bridge.
globalThis.__omappEnd = (mine, other) => {
  const { apply, getOwnPropertyDescriptor, ownKeys, getPrototypeOf } = Reflect;
  const { Promise, Error, Object, Array, CustomEvent, JSON } = globalThis;
  const { isArray } = Array, { freeze, defineProperty, prototype } = Object, { then } = Promise.prototype;
  const { addEventListener, removeEventListener, dispatchEvent } = document;
  const detail = getOwnPropertyDescriptor(CustomEvent.prototype, 'detail').get;
  const functions = { __proto__: null }, waiting = { __proto__: null };
  let last = 0;
  const encode = value => {
    if (typeof value === 'function') { functions[++last] = value; return { [other]: last }; }
    if (value === null || typeof value !== 'object') return value;
    if (!isArray(value) && getPrototypeOf(value) !== prototype) return value;
    const copy = isArray(value) ? [] : {};
    for (const key of ownKeys(value)) if (typeof key === 'string' && !(key === 'length' && isArray(value))) copy[key] = encode(value[key]);
    return copy;
  };
  // As in Electron, an object from the other world is frozen.
  const decode = value => {
    if (value === null || typeof value !== 'object' || !isArray(value) && getPrototypeOf(value) !== prototype) return value;
    const id = value[mine];
    if (id !== undefined) return (...args) => call(id, args);
    for (const key of ownKeys(value)) if (key !== 'length') value[key] = decode(value[key]);
    return freeze(value);
  };
  const post = message => { apply(dispatchEvent, document, [new CustomEvent(other, { detail: message })]); };
  const settle = (id, promise) => { apply(then, promise, [value => post({ id, value: encode(value) }), error => post({ id, error: `${error?.message ?? error}` })]); };
  const call = (target, args) => {
    const id = ++last, request = waiting[id] = {};
    post({ call: target, id, args: encode(args) });
    const { answer } = request;
    if (answer?.later) return new Promise((resolve, reject) => { request.resolve = resolve; request.reject = reject; });
    delete waiting[id];
    if (!answer) throw new Error('The page is gone');
    if (answer.error !== undefined) throw new Error(answer.error);
    return decode(answer.value);
  };
  apply(addEventListener, document, [mine, event => {
    const message = apply(detail, event, []), { id } = message;
    if (message.call !== undefined) {
      let result;
      try {
        result = apply(functions[message.call], undefined, decode(message.args));
        if (result instanceof Promise) { post({ id, later: true }); settle(id, result); return; }
        result = { id, value: encode(result) };
      } catch (error) { result = { id, error: `${error?.message ?? error}` }; }
      return post(result);
    }
    const request = waiting[id];
    if (!request) return;
    if (!request.resolve) { request.answer = message; return; }
    delete waiting[id];
    if (message.error !== undefined) request.reject(new Error(message.error)); else request.resolve(decode(message.value));
  }]);
  return { call, functions };
};
