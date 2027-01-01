// The end of the bridge in the page.
(() => {
  const { apply } = Reflect, evaluate = eval;
  const { document, CustomEvent, Error, Promise } = globalThis, { defineProperty } = Object, { then } = Promise.prototype;
  const { addEventListener, removeEventListener } = document;
  const detail = Object.getOwnPropertyDescriptor(CustomEvent.prototype, 'detail').get;
  const [there, here] = __omappNames, { call, functions } = __omappEnd(here, there);
  delete globalThis.__omappNames;
  delete globalThis.__omappEnd;
  let last = 0;
  functions.alive = () => true;
  functions.expose = (name, value) => {
    if (name in globalThis) throw new Error('Cannot bind an API on top of an existing property on the window object');
    defineProperty(globalThis, name, { value, enumerable: true });
  };
  functions.run = (source, args) => {
    let action;
    try { action = evaluate(source); } catch (error) {
      if (!(error instanceof EvalError)) throw error;
      // The name works once, so a page that sees it can't use it.
      const blocked = `${here}-${++last}`, run = event => { apply(removeEventListener, document, [blocked, run]); apply(detail, event, [])(...args); };
      apply(addEventListener, document, [blocked, run]);
      return { blocked };
    }
    const value = action(...args);
    return value instanceof Promise ? apply(then, value, [value => ({ value })]) : { value };
  };
  try { call('ready', []); } catch {}
})();
