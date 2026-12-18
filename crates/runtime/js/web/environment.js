'use strict';
globalThis.__omappBrowserEnvironment = (call, each, eventState, page) => {
  const internal = globalThis.__omappInternal;
  const codec = globalThis.__omappStorageClone;
  delete globalThis.__omappStorageClone;
  const fail = (name, message = name) => new DOMException(message, name);
  const native = (op, ...args) => {
    try { return call('web.storage.' + op, ...args); }
    catch (error) { throw fail(error.message.includes('UNIQUE constraint') ? 'ConstraintError' : error.message.startsWith('QuotaExceededError') ? 'QuotaExceededError' : 'UnknownError', error.message); }
  };
  // Reads are cached until a write of the process or the next turn of the event loop, when other processes can write.
  const storageKinds = new WeakMap();
  const caches = { local: { values: new Map(), keys: null }, session: { values: new Map(), keys: null } };
  let writes, seen = -1;
  const count = () => (writes ??= new Uint32Array(call('web.storage.writes')))[0];
  const forget = () => { for (const cache of [caches.local, caches.session]) { cache.values.clear(); cache.keys = null; } };
  const cached = kind => { if (count() !== seen) { seen = count(); forget(); } return caches[kind]; };
  const write = (kind, op, key, ...args) => {
    const before = count();
    native(kind + '.' + op, ...args);
    const cache = caches[kind];
    if (seen !== before || count() !== before + 1) forget();
    else if (op === 'clear') { cache.values.clear(); cache.keys = []; }
    else { cache.values.set(key, op === 'set' ? args[1] : null); cache.keys = null; }
    seen = count();
  };
  const keysOf = storage => { const kind = storageKinds.get(storage), cache = cached(kind); return cache.keys ??= native(kind + '.keys'); };
  class Storage {
    constructor(kind) { storageKinds.set(this, kind); }
    get length() { return keysOf(this).length; }
    key(index) { return keysOf(this)[Number(index) >>> 0] ?? null; }
    getItem(key) {
      const kind = storageKinds.get(this), values = cached(kind).values;
      key = String(key);
      let value = values.get(key);
      if (value === undefined) values.set(key, value = native(kind + '.get', key));
      return value;
    }
    setItem(key, value) { key = String(key); write(storageKinds.get(this), 'set', key, key, String(value), current.href); }
    removeItem(key) { key = String(key); write(storageKinds.get(this), 'remove', key, key, current.href); }
    clear() { write(storageKinds.get(this), 'clear', null, current.href); }
  }
  for (const [name, kind] of [['localStorage', 'local'], ['sessionStorage', 'session']]) globalThis[name] = new Proxy(new Storage(kind), {
    get(target, key) { if (typeof key === 'symbol' || key in target) { const value = Reflect.get(target, key, target); return typeof value === 'function' ? value.bind(target) : value; } return target.getItem(key) ?? undefined; },
    set(target, key, value) { target.setItem(key, value); return true; },
    deleteProperty(target, key) { target.removeItem(key); return true; },
    has(target, key) { return key in target || typeof key === 'string' && target.getItem(key) !== null; },
    ownKeys(target) { return [...keysOf(target)]; },
    getOwnPropertyDescriptor(target, key) { const value = target.getItem(key); return value === null ? undefined : { value, enumerable: true, configurable: true, writable: true }; },
  });
  // Entries keep serialized state so each getState() gets a new copy, including after a document load.
  const { stringify, parse } = JSON;
  const serialize = value => stringify(codec.encode(value));
  const read = text => text == null ? undefined : codec.decode(parse(text));
  const records = new WeakMap(), pending = new Map();
  let current, entries, position, activation, transition = null, ongoing = null, group, classicState;
  const here = () => records.get(entries[position]);
  const sameOrigin = url => url.protocol === current.protocol && url.host === current.host &&
    url.username === current.username && url.password === current.password && (url.protocol !== 'file:' || url.pathname === current.pathname);
  const resolve = value => {
    try { return new URL(String(value), globalThis.document?.baseURI ?? current); }
    catch { throw fail('SyntaxError', 'Invalid navigation URL'); }
  };
  const fire = (target, event) => {
    eventState(event).trust = true;
    return target.dispatchEvent(event);
  };
  const checkType = (value, values) => {
    if (!values.includes(value)) throw new TypeError('Invalid navigation option: ' + value);
    return value;
  };
  const types = ['push', 'replace', 'reload', 'traverse'];
  const behavior = (value = 'auto') => checkType(value, ['auto', 'push', 'replace']);
  const result = () => {
    const committed = Promise.withResolvers(), finished = Promise.withResolvers();
    committed.promise.catch(() => {});
    finished.promise.catch(() => {});
    return { committed, finished, promises: { committed: committed.promise, finished: finished.promise } };
  };
  const reject = (pair, error) => {
    pair.committed.reject(error);
    pair.finished.reject(error);
    return pair.promises;
  };
  class NavigationHistoryEntry extends EventTarget {
    constructor(token, record) {
      super();
      if (token !== records) throw new TypeError('Illegal constructor');
      records.set(this, record);
    }
    get key() { return records.get(this).key ??= crypto.randomUUID(); }
    get id() { return records.get(this).id ??= crypto.randomUUID(); }
    get url() { return records.get(this).url; }
    get index() { return records.get(this).index; }
    get sameDocument() { return records.get(this).group === group; }
    getState() { return read(records.get(this).state); }
  }
  class NavigationDestination {
    constructor(token, record) {
      if (token !== records) throw new TypeError('Illegal constructor');
      records.set(this, record);
    }
    get key() { return records.get(this).key; }
    get id() { return records.get(this).id; }
    get index() { return records.get(this).index; }
    get url() { return records.get(this).url; }
    get sameDocument() { return records.get(this).sameDocument; }
    getState() { return read(records.get(this).state); }
  }
  class NavigationTransition {
    constructor(token, data) {
      if (token !== records) throw new TypeError('Illegal constructor');
      records.set(this, data);
    }
    get navigationType() { return records.get(this).type; }
    get from() { return records.get(this).from; }
    get to() { return records.get(this).to; }
    get committed() { return records.get(this).pair.promises.committed; }
    get finished() { return records.get(this).pair.promises.finished; }
  }
  class NavigationActivation {
    constructor(token, data) {
      if (token !== records) throw new TypeError('Illegal constructor');
      records.set(this, data);
    }
    get navigationType() { return records.get(this).type; }
    get entry() { return records.get(this).entry; }
    get from() { return records.get(this).from; }
  }
  class NavigationCurrentEntryChangeEvent extends Event {
    constructor(type, init) {
      super(type, init);
      if (!(init?.from instanceof NavigationHistoryEntry)) throw new TypeError('Expected a history entry');
      records.set(this, { from: init.from, type: init.navigationType == null ? null : checkType(init.navigationType, types) });
    }
    get navigationType() { return records.get(this).type; }
    get from() { return records.get(this).from; }
  }
  const checkEvent = event => {
    if (!event.isTrusted) throw fail('SecurityError');
    if (event.defaultPrevented || ongoing?.event !== event) throw fail('InvalidStateError');
    return ongoing;
  };
  class NavigationPrecommitController {
    constructor(token, event) {
      if (token !== records) throw new TypeError('Illegal constructor');
      records.set(this, event);
    }
    redirect(url, options = {}) {
      if (!arguments.length) throw new TypeError('Expected a URL');
      const event = records.get(this), nav = checkEvent(event);
      if (nav.phase !== 'precommit' || !['push', 'replace'].includes(event.navigationType)) throw fail('InvalidStateError');
      const target = resolve(url), mode = behavior(options?.history);
      if (!sameOrigin(target)) throw fail('SecurityError');
      const { state, info } = options ?? {};
      if (state !== undefined) nav.dest.state = serialize(state);
      if (mode !== 'auto') nav.type = mode;
      if (info !== undefined) nav.info = info;
      nav.dest.url = target.href;
    }
    addHandler(handler) {
      if (typeof handler !== 'function') throw new TypeError('Expected a handler');
      const nav = checkEvent(records.get(this));
      if (nav.phase !== 'precommit') throw fail('InvalidStateError');
      nav.handlers.push(handler);
    }
  }
  class NavigateEvent extends Event {
    constructor(type, init) {
      super(type, init);
      if (!(init?.destination instanceof NavigationDestination) || !(init.signal instanceof AbortSignal))
        throw new TypeError('A destination and signal are required');
      if (init.formData != null && !(init.formData instanceof FormData) || init.sourceElement != null && !(init.sourceElement instanceof Element))
        throw new TypeError('Invalid navigation source');
      records.set(this, {
        type: checkType(init.navigationType ?? 'push', types), destination: init.destination, signal: init.signal,
        canIntercept: !!init.canIntercept, userInitiated: !!init.userInitiated, hashChange: !!init.hashChange,
        formData: init.formData ?? null, downloadRequest: init.downloadRequest == null ? null : String(init.downloadRequest),
        sourceElement: init.sourceElement ?? null, info: init.info, hasUAVisualTransition: !!init.hasUAVisualTransition,
      });
    }
    get navigationType() { return records.get(this).type; }
    intercept(options = {}) {
      const nav = checkEvent(this);
      if (!this.canIntercept) throw fail('SecurityError');
      if (nav.phase !== 'dispatch') throw fail('InvalidStateError');
      const { handler, precommitHandler, scroll, focusReset } = options ?? {};
      if (handler !== undefined && typeof handler !== 'function' || precommitHandler !== undefined && typeof precommitHandler !== 'function')
        throw new TypeError('Expected a navigation handler');
      if (precommitHandler && !this.cancelable) throw fail('InvalidStateError');
      const modes = ['after-transition', 'manual'];
      if (scroll !== undefined) checkType(scroll, modes);
      if (focusReset !== undefined) checkType(focusReset, modes);
      nav.intercepted = true;
      if (scroll) nav.scroll = scroll;
      if (focusReset) nav.focusReset = focusReset;
      if (precommitHandler) nav.before.push(precommitHandler);
      if (handler) nav.handlers.push(handler);
    }
    scroll() {
      const nav = checkEvent(this);
      if (!nav.intercepted || nav.phase !== 'committed') throw fail('InvalidStateError');
      scrollPage(nav);
    }
  }
  for (const name of ['destination', 'signal', 'canIntercept', 'userInitiated', 'hashChange', 'formData', 'downloadRequest', 'sourceElement', 'info', 'hasUAVisualTransition'])
    Object.defineProperty(NavigateEvent.prototype, name, { enumerable: true, configurable: true, get() { return records.get(this)[name]; } });

  const saveScroll = () => {
    const record = here();
    record.x = globalThis.scrollX ?? 0;
    record.y = globalThis.scrollY ?? 0;
  };
  const scrollPage = nav => {
    nav.phase = 'scrolled';
    if (!globalThis.document) return;
    const record = here();
    if (nav.type === 'traverse' || nav.type === 'reload' && !nav.intercepted) {
      if (record.restore !== 'manual' && record.x != null) scrollTo(record.x, record.y);
      return;
    }
    let id = current.hash.slice(1);
    try { id = decodeURIComponent(id); } catch {}
    const element = id && (document.getElementById(id) || [...document.getElementsByName(id)].find(node => node.localName === 'a'));
    if (element) document._reveal?.(element);
    document._target?.(element || null);
    if (element) element.scrollIntoView();
    else if (!id || id.toLowerCase() === 'top' || nav.intercepted) scrollTo(0, 0);
  };
  const entryChanged = (from, navigationType) => {
    if (navigationType) {
      try { call('dom.inPage', current.href, position, entries.length); } catch {}
    }
    fire(navigation, new NavigationCurrentEntryChangeEvent('currententrychange', { from, navigationType }));
  };
  const finish = (nav, failed = false, error) => {
    if (ongoing !== nav) return;
    if (nav.intercepted && (nav.phase === 'committed' || nav.phase === 'scrolled')) {
      if (nav.focusReset !== 'manual' && !nav.focusChanged) internal.__omappResetFocus?.();
      if (ongoing !== nav) return;
      if (!failed && nav.phase === 'committed' && nav.scroll !== 'manual') scrollPage(nav);
      if (ongoing !== nav) return;
    }
    ongoing = null;
    nav.phase = 'finished';
    if (failed) {
      nav.controller.abort(error);
      fire(navigation, new ErrorEvent('navigateerror', { error, message: error?.message ?? String(error) }));
      if (nav.result) reject(nav.result, error);
      if (nav.transition) reject(nav.transition, error);
    } else {
      fire(navigation, new Event('navigatesuccess'));
      nav.result?.finished.resolve(nav.committed);
      nav.transition?.finished.resolve();
    }
    if (transition === nav.activeTransition) transition = null;
  };
  const abort = () => { if (ongoing) finish(ongoing, true, fail('AbortError')); };
  internal.__omappStopNavigation = abort;
  internal.__omappNavigationFocus = () => { if (ongoing) ongoing.focusChanged = true; };
  const run = (handlers, ...args) => Promise.all(handlers.map(async handler => handler(...args)));
  const commit = nav => {
    if (nav !== ongoing) return;
    const { type, dest, from } = nav, oldURL = current.href, previous = here();
    let disposed = [];
    saveScroll();
    if (type === 'traverse') {
      if (dest.entry.index < 0) return abort();
      position = dest.entry.index;
    } else if (type === 'reload') {
      previous.state = dest.state;
    } else {
      if (type === 'push') position++;
      const record = { url: dest.url, index: position, state: dest.state, classic: nav.classic, group, page: previous.page, restore: previous.restore };
      if (type === 'replace') record.key = from.key;
      disposed = entries.splice(position, type === 'push' ? Infinity : 1, new NavigationHistoryEntry(records, record));
      for (const entry of disposed) records.get(entry).index = -1;
    }
    current = new URL(here().url);
    classicState = here().classic == null ? null : read(here().classic);
    nav.phase = 'committed';
    nav.committed = entries[position];
    nav.result?.committed.resolve(nav.committed);
    nav.transition?.committed.resolve();
    entryChanged(from, type);
    const handled = run(nav.handlers);
    for (const entry of disposed) fire(entry, new Event('dispose'));
    if (nav !== ongoing) { handled.catch(() => {}); return; }
    const newURL = current.href, fragment = oldURL.split('#')[0] === newURL.split('#')[0] && newURL !== oldURL;
    if (type === 'traverse' && globalThis.document) {
      let id = current.hash.slice(1);
      try { id = decodeURIComponent(id); } catch {}
      document._target?.(id ? document.getElementById(id) : null);
    }
    if (!nav.intercepted && (nav.fragment || type === 'traverse')) scrollPage(nav);
    if (type === 'traverse' || nav.fragment && (!nav.intercepted || !nav.result)) {
      const pop = new (globalThis.PopStateEvent ?? Event)('popstate', { state: classicState });
      if (type === 'traverse') setTimeout(() => fire(globalThis, pop), 0);
      else fire(globalThis, pop);
    }
    if (fragment && !nav.intercepted && (type === 'traverse' || nav.fragment))
      setTimeout(() => fire(globalThis, new (globalThis.HashChangeEvent ?? Event)('hashchange', { oldURL, newURL })), 0);
    handled.then(() => finish(nav), error => finish(nav, true, error));
  };
  const start = (type, url, options = {}) => {
    const { pair, entry, source, classic, info } = options, reload = type === 'reload', traverse = type === 'traverse';
    const fragment = !traverse && !reload && classic == null && !source?.form && source?.download == null &&
      url.includes('#') && url.split('#')[0] === current.href.split('#')[0];
    const sameDocument = traverse ? entry.sameDocument : fragment || classic != null;
    const state = traverse ? records.get(entry).state : reload && options.state == null ? here().state : options.state;
    const dest = { entry, url, sameDocument, state, key: entry?.key ?? '', id: entry?.id ?? '', index: entry?.index ?? -1 };
    while (ongoing) abort();
    const controller = new AbortController(), from = entries[position];
    const event = new NavigateEvent('navigate', {
      navigationType: type, destination: new NavigationDestination(records, dest), info, signal: controller.signal,
      cancelable: !traverse || sameDocument, canIntercept: sameOrigin(new URL(url)) && (!traverse || sameDocument),
      userInitiated: source?.user, sourceElement: source?.element, formData: source?.data, downloadRequest: source?.download,
      hashChange: sameDocument && classic == null && current.href !== url && url.split('#')[0] === current.href.split('#')[0],
    });
    const nav = ongoing = Object.assign(records.get(event), {
      from, event, controller, dest, fragment, classic, result: pair, before: [], handlers: [], phase: 'dispatch',
    });
    const allowed = fire(navigation, event);
    if (nav !== ongoing) return;
    if (!allowed) return abort();
    if (nav.intercepted) {
      nav.transition = result();
      transition = nav.activeTransition = new NavigationTransition(records, { type, from, to: event.destination, pair: nav.transition });
      if (nav.before.length) {
        nav.phase = 'precommit';
        run(nav.before, new NavigationPrecommitController(records, event)).then(() => commit(nav), error => finish(nav, true, error));
        return;
      }
    } else if (!sameDocument) {
      if (source?.download != null) {
        ongoing = null;
        return true;
      }
      nav.phase = 'loading';
      nav.token = crypto.randomUUID();
      const resource = traverse ? records.get(entry).page : reload ? here().page : url;
      try {
        if (call('dom.navigate', resource, type === 'replace', reload, nav.token) === false) abort();
      } catch (error) { finish(nav, true, error); }
      return;
    }
    commit(nav);
  };
  internal.__omappDownload = (element, user) => start('push', element.href, { source: { element, user, download: element.download } });
  const navigate = (target, replace = false, reload = false) => {
    const source = internal.__omappNavigateSource;
    internal.__omappNavigateSource = null;
    const url = resolve(target).href;
    start(reload ? 'reload' : replace || url === current.href && !source?.form ? 'replace' : 'push', url, { source });
  };
  const traverse = (entry, options, api = false) => {
    if (!entry) return api ? reject(result(), fail('InvalidStateError')) : undefined;
    if (entry === entries[position]) return api ? { committed: Promise.resolve(entry), finished: Promise.resolve(entry) } : undefined;
    if (pending.has(entry)) return api ? pending.get(entry).promises : undefined;
    const pair = result(), info = options?.info;
    pending.set(entry, pair);
    setTimeout(() => {
      pending.delete(entry);
      if (entry.index < 0) reject(pair, fail('InvalidStateError'));
      else start('traverse', entry.url, { entry, pair, info });
    }, 0);
    return api ? pair.promises : undefined;
  };
  // URL origins of non-special schemes are opaque, but code uses `location.origin` as a base URL, as with a privileged Electron scheme.
  const originOf = url => url.protocol === 'app:' ? 'app://app' : url.protocol === 'file:' ? 'file://' : url.origin;
  class Location {
    assign(url) { navigate(url); }
    replace(url) { navigate(url, true); }
    reload() { navigate(current.href, true, true); }
    toString() { return current.href; }
    valueOf() { return this.toString(); }
  }
  for (const name of ['href', 'origin', 'protocol', 'host', 'hostname', 'port', 'pathname', 'search', 'hash']) {
    Object.defineProperty(Location.prototype, name, {
      enumerable: true,
      get: () => name === 'origin' ? originOf(current) : current[name],
      set: name === 'origin' ? undefined : value => {
        if (name === 'href') return navigate(value);
        if (name === 'hash') {
          const href = new URL(current.href.split('#')[0] + '#' + String(value).replace(/^#/, '')).href;
          if (href !== current.href) navigate(href);
          return;
        }
        const url = new URL(current);
        url[name] = value;
        navigate(url);
      },
    });
  }
  class History {
    get length() { return entries.length; }
    get state() { return classicState; }
    get scrollRestoration() { return here().restore ?? 'auto'; }
    set scrollRestoration(value) { if (value === 'auto' || value === 'manual') here().restore = value; }
    pushState(state, _, url) { this.#set(state, url, 'push'); }
    replaceState(state, _, url) { this.#set(state, url, 'replace'); }
    #set(state, url, type) {
      const target = url == null || url === '' ? current : resolve(url);
      if (!sameOrigin(target)) throw fail('SecurityError');
      start(type, target.href, { classic: serialize(state) });
    }
    go(delta = 0) {
      delta = Math.trunc(Number(delta) || 0);
      if (!delta) navigate(current.href, true, true);
      else traverse(entries[position + delta]);
    }
    back() { this.go(-1); }
    forward() { this.go(1); }
  }
  class Navigation extends EventTarget {
    constructor(token) { super(); if (token !== records) throw new TypeError('Illegal constructor'); }
    get canGoBack() { return position > 0; }
    get canGoForward() { return position < entries.length - 1; }
    get currentEntry() { return entries[position]; }
    get transition() { return transition; }
    get activation() { return activation; }
    entries() { return entries.slice(); }
    navigate(url, options = {}) {
      if (!arguments.length) throw new TypeError('Expected a URL');
      const mode = behavior(options?.history), pair = result();
      try {
        const target = resolve(url);
        if (target.protocol === 'javascript:') throw fail('NotSupportedError');
        const type = mode === 'auto' ? (target.href === current.href ? 'replace' : 'push') : mode;
        start(type, target.href, { pair, info: options?.info, state: serialize(options?.state) });
      } catch (error) { reject(pair, error); }
      return pair.promises;
    }
    reload(options = {}) {
      const pair = result();
      try {
        const state = options?.state;
        start('reload', current.href, { pair, info: options?.info, state: state === undefined ? here().state : serialize(state) });
      } catch (error) { reject(pair, error); }
      return pair.promises;
    }
    back(options = {}) { return traverse(entries[position - 1], options, true); }
    forward(options = {}) { return traverse(entries[position + 1], options, true); }
    traverseTo(key, options = {}) {
      if (!arguments.length) throw new TypeError('Expected an entry key');
      key = String(key);
      return traverse(entries.find(entry => records.get(entry).key === key), options, true);
    }
    updateCurrentEntry(options) {
      const state = options?.state;
      if (state === undefined) throw new TypeError('Expected state');
      here().state = serialize(state);
      entryChanged(entries[position], null);
    }
  }
  internal.__omappHandlers(Navigation.prototype, ['navigate', 'navigatesuccess', 'navigateerror', 'currententrychange']);
  internal.__omappHandlers(NavigationHistoryEntry.prototype, ['dispose']);
  const navigation = new Navigation(records);
  const interfaces = { Navigation, NavigationHistoryEntry, NavigationDestination, NavigationTransition, NavigationActivation,
    NavigateEvent, NavigationCurrentEntryChangeEvent, NavigationPrecommitController };
  for (const [name, Type] of Object.entries(interfaces))
    Object.defineProperty(Type.prototype, Symbol.toStringTag, { configurable: true, value: name });
  Object.assign(globalThis, { Location, History, location: new Location(), history: new History() });
  if (page) {
    const { location, history } = globalThis;
    Object.assign(globalThis, interfaces);
    Object.defineProperties(globalThis, {
      navigation: { configurable: true, enumerable: true, get: () => navigation },
      history: { configurable: true, enumerable: true, get: () => history },
      location: { enumerable: true, get: () => location, set: value => { location.href = value; } },
    });
  }

  // A new page uses a new JS context. Only the same origin receives the old entries.
  internal.__omappNavigationFailed = token => { if (token && ongoing?.token === token) abort(); };
  internal.__omappNavigationSnapshot = (url, token, reload) => {
    if (token && ongoing?.token !== token) return 'false';
    if (!sameOrigin(new URL(url))) return 'null';
    saveScroll();
    let type = url === current.href ? 'replace' : 'push';
    if (token) type = ongoing.type;
    else if (reload && (url === current.href || url === here().page)) type = 'reload';
    const index = type === 'traverse' ? ongoing.dest.entry.index : position + (type === 'push' ? 1 : 0);
    const list = entries.map(entry => records.get(entry));
    const previous = list[position];
    if (type === 'push') list.length = index;
    if (type === 'push' || type === 'replace') {
      list[index] = { url, page: url, index, group: list.reduce((max, item) => Math.max(max, item.group), 0) + 1, state: token ? ongoing.dest.state : undefined };
      if (type === 'replace') list[index].key = entries[position].key;
    } else if (type === 'reload' && token) list[index].state = ongoing.dest.state;
    return stringify({ list, index, type, from: position, replaced: type === 'replace' ? previous : undefined });
  };
  internal.__omappSetLocation = (url, snapshot) => {
    position = snapshot?.index ?? 0;
    const list = snapshot?.list ?? [{ url, page: url, index: 0, group: 0 }];
    entries = list.map(record => new NavigationHistoryEntry(records, record));
    current = new URL(here().url);
    group = here().group;
    classicState = here().classic == null ? null : read(here().classic);
    const from = snapshot?.replaced ? new NavigationHistoryEntry(records, { ...snapshot.replaced, index: -1 }) : entries[snapshot?.from] ?? null;
    activation = new NavigationActivation(records, { entry: entries[position], from, type: snapshot?.type ?? 'push' });
    if (snapshot) return { type: snapshot.type, index: position, length: entries.length, delta: position - snapshot.from, url: current.href, page: here().page };
  };
  internal.__omappSetLocation('app://app/');
  internal.__omappRestoreScroll = () => {
    if (entries[position] !== activation.entry || !['traverse', 'reload'].includes(activation.navigationType)) return false;
    scrollPage({ type: activation.navigationType });
    return true;
  };
  // A wake from a writer brings the events. A page registers when it has a `storage` listener on `window`.
  return woken => {
    forget();
    if (woken) each(native('local.events'), ([key, oldValue, newValue, url]) => dispatchEvent(Object.assign(new (globalThis.StorageEvent ?? Event)('storage'), { key, oldValue, newValue, url, storageArea: localStorage })));
  };
};
