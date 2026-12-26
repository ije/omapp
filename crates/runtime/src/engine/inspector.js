// The values that the devtools hold by id, and their form in the protocol of the Web Inspector. `reply` answers a
// request once its promise settles.
reply => {
  const held = new Map(), { apply, getOwnPropertyDescriptor: describe, getPrototypeOf } = Reflect, { stringify } = JSON, { keys } = Object, { isArray } = Array, source = Function.prototype.toString;
  let last = 0;
  const classOf = value => {
    try { for (let at = value; at; at = getPrototypeOf(at)) { const name = describe(at, 'constructor')?.value?.name; if (name) return name; } } catch {}
    return 'Object';
  };
  const textOf = value => {
    try {
      if (typeof value === 'function') return apply(source, value, []);
      if (typeof value !== 'object' || value instanceof Error || value instanceof Date || value instanceof RegExp) return String(value);
      if (isArray(value) || ArrayBuffer.isView(value)) return `${classOf(value)}(${value.length ?? value.byteLength})`;
      if (value instanceof Map || value instanceof Set) return `${classOf(value)}(${value.size})`;
    } catch {}
    return classOf(value);
  };
  const plain = value => value === undefined ? { type: 'undefined' }
    : value === null ? { type: 'object', subtype: 'null', value }
    : typeof value === 'bigint' ? { type: 'bigint', description: value + 'n' }
    : typeof value === 'number' && !Number.isFinite(value) ? { type: 'number', description: String(value) }
    : typeof value === 'object' || typeof value === 'function' || typeof value === 'symbol' ? undefined : { type: typeof value, value };
  const previewOf = value => {
    if (typeof value !== 'object' || value instanceof Error || value instanceof Date || value instanceof RegExp || value instanceof Map || value instanceof Set) return;
    try {
      const names = keys(value), most = isArray(value) || ArrayBuffer.isView(value) ? 100 : 5;
      return { overflow: names.length > most, properties: names.slice(0, most).map(name => {
        const property = describe(value, name);
        if (!property || !('value' in property)) return { name, type: 'accessor', value: '(...)' };
        const item = property.value, text = typeof item === 'function' ? 'function' : textOf(item);
        return { name, type: typeof item, value: text.length > 100 ? text.slice(0, 100) + '…' : text };
      }) };
    } catch {}
  };
  const remote = (value, group, preview) => {
    const simple = plain(value);
    if (simple) return simple;
    held.set(String(++last), { value, group });
    return { type: typeof value, subtype: isArray(value) ? 'array' : undefined, className: classOf(value), description: textOf(value), objectId: String(last), preview: preview ? previewOf(value) : undefined };
  };
  const answer = (value, wasThrown, group, preview, byValue) => stringify({ result: byValue && !wasThrown ? { type: typeof value, value } : remote(value, group, preview), wasThrown });
  return {
    answer,
    release(group) { for (const [id, item] of held) if (item.group === group) held.delete(id); },
    call(request, id, fn) {
      const done = (value, wasThrown) => reply(request, stringify({ result: { type: typeof value, value: wasThrown ? textOf(value) : value }, wasThrown }));
      const { value } = held.get(id);
      try { Promise.resolve(apply(fn, value, [])).then(value => done(value, false), error => done(error, true)); } catch (error) { done(error, true); }
    },
    // Code in a frame finds this function as `$omappInspect`. It gets the code as a function, or the names of a
    // scope, each with a function that reads it.
    arm(group, preview) {
      globalThis.$omappInspect = code => {
        delete globalThis.$omappInspect;
        if (typeof code === 'function') { try { return answer(code(), false, group, preview); } catch (error) { return answer(error, true, group, preview); } }
        return stringify({ properties: code.flatMap(([name, read]) => { try { return [{ name, value: remote(read(), group, preview) }]; } catch { return []; } }) });
      };
    },
    disarm() { delete globalThis.$omappInspect; },
  };
}
