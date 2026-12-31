'use strict';
// Keep module code outside the loader scope. Strict mode blocks access through caller.
const devtools = this.__omappDevtools ?? globalThis.__omappCompile !== undefined;
const compile = this.__omappCompile ?? ((source) => (0, eval)(source));
const chunk = this.__omappChunk ?? globalThis.__omappChunk, internal = this.__omappInternal ?? globalThis;
const definitions = new Map(), modules = new Map(), starredBy = new Map(), chunks = new Map(), loaded = new Set(), bind = Object.defineProperties, slots = [];
const namespaceOf = module => {
  if (module.namespace) return module.namespace;
  const namespace = Object.defineProperty(Object.create(null), Symbol.toStringTag, { value: 'Module' }), table = module.definition.slots, descriptors = Object.create(null);
  for (const name in table) {
    const slot = table[name];
    descriptors[name] = { enumerable: true, get: typeof slot !== 'number' ? () => namespaceOf(modules.get(slot[0]))[slot[1]] : slot < 0 ? () => slots[~slot]() : () => slots[slot] };
  }
  return module.namespace = Object.preventExtensions(bind(namespace, descriptors));
};
const define = definition => {
  if (definitions.has(definition.id)) throw Error('Duplicate module: ' + definition.id);
  definitions.set(definition.id, definition);
  definition.deps ??= [];
  definition.stars ??= [];
  if (definition.source !== undefined) { definition.factory = compile(`(${definition.source})`, ''); delete definition.source; }
  if (definition.code === undefined) return;
  // A sourceMappingURL cannot contain a quote, and encodeURIComponent keeps `'`.
  const map = devtools && definition.map;
  const debug = map ? `\n//# sourceURL=${definition.url}\n//# sourceMappingURL=${typeof map === 'string' ? map : 'data:application/json;charset=utf-8,' + encodeURIComponent(JSON.stringify(map)).replaceAll("'", '%27')}\n` : '';
  // Pages compile only while their own script runs, so development modules compile here, before any of them runs.
  let source;
  if (definition.commonjs) source = `(function(exports,require,module,__filename,__dirname,$omappRequire,$omappImport){\n${definition.code}\n})${debug}`;
  else {
    const exports = definition.exports.map(item => `[${JSON.stringify(item.name)}]:{enumerable:true,get:()=>(${item.value})}`).join(',');
    const params = definition.linked === false ? '' : ',$omappImport,$omappRequire' + definition.deps.map(id => ',$omappN' + id).join('');
    const body = `(${definition.async === 2 ? 'async ' : ''}function*($omappOut,$omappBind${params}){'use strict';$omappBind($omappOut,{${exports}});yield;\n${definition.code}\n})`;
    source = definition.linked === false ? `(function($omappScope){with($omappScope){return${body}}})${debug}` : body + debug;
  }
  try { definition.factory = compile(source, definition.url ?? ''); } catch (error) { throw error instanceof SyntaxError ? new SyntaxError((definition.url ?? 'module ' + definition.id) + ': ' + error.message) : error; }
  delete definition.code; delete definition.map; delete definition.exports;
};
const refreshStars = id => {
  const pending = [id];
  while (pending.length) {
    const target = modules.get(pending.pop());
    for (const parent of starredBy.get(target.definition.id) ?? []) {
      let changed = false;
      for (const name of Object.keys(namespaceOf(target))) {
        if (name !== 'default' && name !== 'module.exports' && !Object.hasOwn(parent.namespace, name)) {
          Object.defineProperty(parent.namespace, name, { enumerable: true, get: () => namespaceOf(target)[name] });
          changed = true;
        }
      }
      if (changed) pending.push(parent.definition.id);
    }
  }
};
const run = iterator => new Promise((resolve, reject) => {
  const step = (method, value) => {
    let result;
    try { result = iterator[method](value); } catch (error) { return reject(error); }
    if (result.done) resolve();
    else Promise.resolve(result.value).then(value => step('next', value), error => step('throw', error));
  };
  step('next');
});
// `import defer`: the namespace runs its module on the first read of an export.
const deferred = new Map(), exported = key => typeof key === 'string' && key !== 'then', refuse = () => false;
const evaluated = id => {
  if (load(id) instanceof Promise && modules.get(id).state !== 2) throw new TypeError('A deferred module is read before its asynchronous dependencies ran: ' + id);
  return namespaceOf(modules.get(id));
};
// A module with top-level await can't run on a read, so it runs before the module that defers it.
const loadAsync = (ids, visiting, seen = new Set()) => ids.flatMap(id => {
  if (id === null || seen.has(id)) return [];
  seen.add(id);
  if (!modules.has(id)) setup(id);
  const { definition } = modules.get(id);
  return definition.async ? [load(id, visiting)] : loadAsync([...definition.deps, ...definition.defers ?? []], visiting, seen);
});
const $omappImport = (id, defer) => Promise.resolve().then(() => defer ? Promise.all(loadAsync([id])) : load(id)).then(() => defer ? $omappImport.defer(id) : namespaceOf(modules.get(id)));
// Development CSS modules add their sheet with this. `omapp dev` can swap its text.
$omappImport.style = internal.__omappStyle;
$omappImport.defer = id => deferred.get(id) ?? deferred.set(id, new Proxy(Object.create(null), {
  get: (_, key) => exported(key) ? evaluated(id)[key] : key === Symbol.toStringTag ? 'Deferred Module' : undefined,
  has: (_, key) => exported(key) ? key in evaluated(id) : key === Symbol.toStringTag,
  ownKeys: () => Reflect.ownKeys(evaluated(id)),
  getOwnPropertyDescriptor: (_, key) => exported(key) && key in evaluated(id) ? { value: evaluated(id)[key], writable: true, enumerable: true, configurable: true } : undefined,
  set: refuse, defineProperty: refuse, deleteProperty: refuse,
})).get(id);
const direct = target => {
  if (load(target) instanceof Promise) throw Error('Cannot require an asynchronous module');
  const commonjs = modules.get(target).commonjs;
  if (commonjs) return commonjs.exports;
  const result = namespaceOf(modules.get(target));
  if (Object.hasOwn(result, 'module.exports')) return result['module.exports'];
  if (!Object.hasOwn(result, 'default')) return result;
  const names = Object.keys(result);
  if (names.length === 1) return result.default;
  // Like Node, require() of a module with a default export adds __esModule, so transpiled interop picks `default`.
  return modules.get(target).required ??= Object.preventExtensions(Object.defineProperties(Object.create(null), Object.fromEntries([['__esModule', { value: true, enumerable: true }], ...names.map(name => [name, { enumerable: true, get: () => result[name] }])])));
};
// The `module` API of Node.js contexts. Its `Module._load` gets the specifiers of bundled `require()` calls.
const hook = internal.__omappRequireHook, cache = internal.__omappModuleCache ?? Object.create(null);
const $omappRequire = (target, request) => hook && request !== undefined ? hook(loader, target, request) : direct(target);
const missing = name => Object.assign(new Error(`Cannot find module '${name}'`), { code: 'MODULE_NOT_FOUND' });
const absolute = file => file === undefined || /^(?:[\\/]|[A-Za-z]:)/.test(file) ? file : globalThis.__omapp?.app ? __omapp.path.join(__omapp.app.getAppPath(), file) : '/' + file;
let files, filesKey;
// The bundled CommonJS module of a file, and the `require.resolve()` results that the build found in it.
// The map changes only when chunks add definitions or the app path becomes known.
const find = file => {
  const key = definitions.size * 2 + !!globalThis.__omapp?.app;
  if (key !== filesKey) { filesKey = key; files = new Map(); for (const [id, definition] of definitions) if (definition.file !== undefined) files.set(absolute(definition.file), id); }
  return files.get(file);
};
const loader = hook && {
  direct, find,
  file: id => { const definition = definitionOf(id); return absolute(definition?.file) ?? definition?.url ?? 'omapp:module:' + id; },
  resolved: (file, id) => { const target = definitions.get(find(file))?.resolved?.[id]; return target === undefined ? undefined : absolute(target); },
};
// A context can have more than one bundle, like the package preload and the window preload.
if (hook) internal.__omappLoaders.push(loader);
const requireFrom = (definition, module) => Object.assign(id => {
  if (typeof id !== 'string') throw Object.assign(new TypeError(`The "id" argument must be of type string. Received ${typeof id}`), { code: 'ERR_INVALID_ARG_TYPE' });
  if (!hook) throw missing(id);
  return hook(loader, undefined, id, module);
}, {
  resolve: id => { if (hook) return internal.__omappResolve(id, module); const file = definition.resolved?.[id]; if (file === undefined) throw missing(id); return absolute(file); },
  cache, main: undefined,
});
const definitionOf = id => {
  const name = chunks.get(id);
  if (name !== undefined && !loaded.has(name)) {
    loaded.add(name);
    chunk(name)(define);
  }
  return definitions.get(id);
};
const setup = root => {
  const fresh = [], pending = [root];
  while (pending.length) {
    const id = pending.pop();
    if (modules.has(id)) continue;
    const definition = definitionOf(id);
    if (!definition) throw Error('Missing module: ' + id);
    const commonjs = definition.commonjs ? { exports: {} } : null;
    const module = { namespace: null, commonjs, definition, state: 0, dynamicStars: !!commonjs || !!definition.preload };
    const exported = () => module.commonjs.exports;
    const defaultExport = () => definition.interop && exported()?.__esModule ? exported().default : exported();
    // The keys of `exports` can change at any time, so this is a proxy. The bundler reads single exports without it.
    module.namespace = commonjs ? new Proxy(Object.create(null), {
      get: (_, name) => name === 'default' ? defaultExport() : name === 'module.exports' ? exported() : exported()?.[name],
      has: (_, name) => name === 'default' || name === 'module.exports' || Object.hasOwn(Object(exported()), name),
      ownKeys: () => [...new Set(['default', 'module.exports', ...Object.keys(Object(exported()))])],
      getOwnPropertyDescriptor: (_, name) => name === 'default' || name === 'module.exports' || Object.hasOwn(Object(exported()), name) ? { enumerable: true, configurable: true } : undefined,
    }) : definition.flat ? null : Object.defineProperty(Object.create(null), Symbol.toStringTag, { value: 'Module' });
    modules.set(id, module);
    fresh.push(module);
    if (!commonjs) for (const dep of definition.deps) if (dep !== null) pending.push(dep);
  }
  for (const module of fresh) {
    const { definition, namespace } = module, factory = definition.factory;
    if (module.commonjs || definition.preload || definition.flat) continue;
    if (definition.linked === false) {
      const scope = Object.create(null);
      scope.$omappImport = $omappImport;
      scope.$omappRequire = $omappRequire;
      for (const item of definition.imports) {
        const target = modules.get(item.id);
        if (item.local) Object.defineProperty(scope, item.local, { get: () => item.name === '*' ? namespaceOf(target) : namespaceOf(target)[item.name] });
      }
      module.iterator = factory(scope)(namespace, bind);
    } else module.iterator = factory(namespace, bind, $omappImport, $omappRequire, ...definition.deps.map(id => id === null ? undefined : namespaceOf(modules.get(id))), ...definition.deps.map(id => modules.get(id)));
    module.iterator.next();
    for (const id of definition.stars) {
      if (!starredBy.has(id)) starredBy.set(id, []);
      starredBy.get(id).push(module);
    }
  }
  for (let changed = true; changed;) {
    changed = false;
    for (const module of fresh) if (!module.dynamicStars && module.definition.stars.some(id => modules.get(id).dynamicStars)) changed = module.dynamicStars = true;
  }
  for (const module of fresh) for (const id of module.definition.stars) refreshStars(id);
  for (const module of fresh) {
    for (const item of module.definition.imports ?? []) {
      const target = modules.get(item.id);
      if (item.local && item.name !== '*' && !target.dynamicStars && !Object.hasOwn(namespaceOf(target), item.name)) throw SyntaxError(`Missing export ${item.name} from ${modules.get(item.id).definition.url ?? 'module ' + item.id}, imported in ${module.definition.url ?? 'module ' + module.definition.id}`);
    }
    if (!module.dynamicStars && !module.definition.flat) Object.preventExtensions(module.namespace);
  }
};
// The CommonJS module whose require() runs now, the `parent` of the modules that it loads.
let requirer;
const load = (id, ancestors = new Set()) => {
  if (!modules.has(id)) setup(id);
  const module = modules.get(id);
  if (module.state === 3) throw module.error;
  if (module.state === 2 && module.commonjs?.filename !== undefined && cache[module.commonjs.filename] !== module.commonjs) module.state = 0;
  if (module.state) return ancestors.has(id) ? undefined : module.promise;
  module.state = 1;
  if (module.definition.preload) {
    const publish = api => { for (const name of Object.keys(api)) Object.defineProperty(module.namespace, name, { enumerable: true, value: api[name] }); Object.preventExtensions(module.namespace); module.state = 2; refreshStars(id); };
    const result = internal.__omappImportPreload();
    if (result instanceof Promise) module.promise = result.then(publish);
    else publish(result);
    return module.promise;
  }
  if (module.commonjs) {
    const { definition } = module, filename = absolute(definition.file);
    const dirname = filename && (globalThis.__omapp?.path.dirname(filename) ?? (filename.replace(/[\\/][^\\/]*$/, '') || '/'));
    const commonjs = module.commonjs = Object.assign(Object.create(internal.__omappModulePrototype ?? Object.prototype), { id: filename, path: dirname, exports: {}, filename, loaded: false, children: [], paths: [] });
    const require = requireFrom(definition, commonjs);
    if (!hook) commonjs.require = require;
    if (filename !== undefined) cache[filename] = commonjs;
    if (requirer) commonjs.parent = requirer;
    const required = (target, request) => { const outer = requirer; requirer = commonjs; try { return hook ? hook(loader, target, request, commonjs) : direct(target); } finally { requirer = outer; } };
    try { definition.factory.call(commonjs.exports, commonjs.exports, require, commonjs, filename, dirname, required, $omappImport); }
    catch (error) { module.state = 0; if (cache[filename] === commonjs) delete cache[filename]; throw error; }
    commonjs.loaded = true;
    module.state = 2;
    refreshStars(id);
    return;
  }
  ancestors.add(id);
  const pending = [];
  const execute = () => {
    for (const item of module.definition.imports ?? []) {
      if (item.local && item.name !== '*' && !modules.get(item.id).commonjs && !Object.hasOwn(namespaceOf(modules.get(item.id)), item.name)) throw SyntaxError(`Missing export ${item.name} from ${modules.get(item.id).definition.url ?? 'module ' + item.id}, imported in ${module.definition.url ?? 'module ' + module.definition.id}`);
    }
    if (module.definition.flat) {
      const { factory, args } = module.definition;
      module.definition.factory = null;
      if (args) factory(slots, $omappImport, $omappRequire, ...args.map(id => id === null ? undefined : id < 0 ? modules.get(~id).commonjs.exports : namespaceOf(modules.get(id))));
      else factory(slots, $omappImport, $omappRequire);
      module.state = 2;
      return;
    }
    const result = module.definition.async === 1 ? run(module.iterator) : module.iterator.next();
    if (module.definition.async) return result.then(() => { module.state = 2; });
    module.state = 2;
  };
  const failed = error => { module.state = 3; module.error = error; throw error; };
  let result;
  try {
    for (const dependency of module.definition.deps) {
      if (dependency === null) continue;
      const loading = load(dependency, ancestors);
      if (loading instanceof Promise && modules.get(dependency).state !== 2) pending.push(loading);
    }
    if (module.definition.defers) for (const loading of loadAsync(module.definition.defers, ancestors)) if (loading instanceof Promise) pending.push(loading);
    result = pending.length ? Promise.all(pending).then(execute) : execute();
  } catch (error) { failed(error); } finally { ancestors.delete(id); }
  if (result instanceof Promise) module.promise = result.catch(failed);
  return module.promise;
};
const dispatch = (body, execute) => {
  const [entries = [0], chunked = {}] = body(define) ?? [];
  for (const name in chunked) for (const id of chunked[name]) chunks.set(id, name);
  if (entries === null) return ids => dispatch(() => [ids], true);
  if (!execute) {
    for (const id of chunks.keys()) definitionOf(id);
    for (const id of definitions.keys()) if (!modules.has(id)) setup(id);
    return;
  }
  const entry = id => {
    const start = () => { if (id === entries[0]) internal.__omappStart?.(namespaceOf(modules.get(id)).default); };
    const result = load(id);
    if (result instanceof Promise) internal.__omappTrackModule(result.then(start));
    else start();
  };
  // Run one entry per __omappNext call. Microtasks between scripts must still see the classic script as
  // document.currentScript.
  if (this !== globalThis) {
    const pending = entries.slice();
    // Like browsers, an error in one script goes to the window `error` event, and the next script still runs.
    this.__omappNext = () => { internal.__omappScript?.(null); if (!pending.length) return false; try { entry(pending.shift()); } catch (error) { if (!globalThis.reportError) throw error; reportError(error); } return true; };
    return;
  }
  let failed = false, failure;
  for (const id of entries) {
    try { entry(id); } catch (error) { if (!failed) [failed, failure] = [true, error]; }
  }
  if (failed && !internal.__omappUncaught?.(failure)) throw failure;
};
return dispatch;
