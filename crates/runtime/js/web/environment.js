'use strict';
globalThis.__omappBrowserEnvironment = (call, each) => {
  const internal = globalThis.__omappInternal;
  const clone = globalThis.__omappStorageClone.clone;
  delete globalThis.__omappStorageClone;
  const fail = (name, message = name) => new DOMException(message, name);
  const native = (op, ...args) => {
    try { return call('web.storage.' + op, ...args); }
    catch (error) { throw fail(error.message.includes('UNIQUE constraint') ? 'ConstraintError' : error.message.startsWith('QuotaExceededError') ? 'QuotaExceededError' : 'UnknownError', error.message); }
  };
  const storageKinds = new WeakMap();
  class Storage {
    constructor(kind) { storageKinds.set(this, kind); }
    get length() { return native(storageKinds.get(this) + '.length'); }
    key(index) { return native(storageKinds.get(this) + '.key', Number(index) >>> 0); }
    getItem(key) { return native(storageKinds.get(this) + '.get', String(key)); }
    setItem(key, value) { native(storageKinds.get(this) + '.set', String(key), String(value), current.href); }
    removeItem(key) { native(storageKinds.get(this) + '.remove', String(key), current.href); }
    clear() { native(storageKinds.get(this) + '.clear', current.href); }
  }
  for (const [name, kind] of [['localStorage', 'local'], ['sessionStorage', 'session']]) globalThis[name] = new Proxy(new Storage(kind), {
    get(target, key) { if (typeof key === 'symbol' || key in target) { const value = Reflect.get(target, key, target); return typeof value === 'function' ? value.bind(target) : value; } return target.getItem(key) ?? undefined; },
    set(target, key, value) { target.setItem(key, value); return true; },
    deleteProperty(target, key) { target.removeItem(key); return true; },
    has(target, key) { return key in target || typeof key === 'string' && target.getItem(key) !== null; },
    ownKeys(target) { return native(storageKinds.get(target) + '.keys'); },
    getOwnPropertyDescriptor(target, key) { const value = target.getItem(key); return value === null ? undefined : { value, enumerable: true, configurable: true, writable: true }; },
  });
  let current = new URL('omapp://app/'), entries = [{ url: current.href, state: null }], position = 0;
  const fragment = href => href.includes('#') ? href.slice(href.indexOf('#')) : null;
  const changed = oldURL => { if (fragment(oldURL) !== fragment(current.href)) setTimeout(() => dispatchEvent(Object.assign(new (globalThis.HashChangeEvent ?? Event)('hashchange'), { oldURL, newURL: current.href })), 0); };
  // The Navigation API: each navigation fires `navigate` first, and a page that intercepts it stays and runs its handlers.
  let ongoing = null;
  const sameOrigin = url => url.protocol === current.protocol && url.host === current.host;
  const settle = (nav, error) => {
    if (ongoing === nav) ongoing = null;
    if (error) { nav.controller.abort(error); navigation.dispatchEvent(new ErrorEvent('navigateerror', { error, message: error.message })); nav.reject(error); }
    else { navigation.dispatchEvent(new Event('navigatesuccess')); nav.finish(); }
  };
  // Gives the navigation, or null when a listener canceled it.
  const begin = (type, url, { state, info, sameDocument = false, entry = null } = {}) => {
    if (ongoing) settle(ongoing, new DOMException('The navigation was aborted', 'AbortError'));
    const controller = new AbortController(), handlers = [], canIntercept = sameOrigin(url) && (type !== 'traverse' || sameDocument);
    let commit, fail, finish, reject;
    const nav = { controller, handlers, state, type, from: navigation.currentEntry, intercepted: false, committed: new Promise((ok, no) => { commit = ok; fail = no; }), finished: new Promise((ok, no) => { finish = ok; reject = no; }) };
    nav.committed.catch(() => {}); nav.finished.catch(() => {});
    Object.assign(nav, { commit: () => commit(navigation.currentEntry), finish: () => finish(navigation.currentEntry), reject: error => { fail(error); reject(error); } });
    const source = internal.__omappNavigateSource;
    internal.__omappNavigateSource = null;
    const event = new NavigateEvent('navigate', { cancelable: true, navigationType: type, canIntercept, userInitiated: !!source?.user, sourceElement: source?.element ?? null, hashChange: sameDocument && !!url.hash && url.href.split('#')[0] === current.href.split('#')[0] && url.href !== current.href, signal: controller.signal, info, destination: new NavigationDestination(url.href, entry, sameDocument, state) });
    event.intercept = (options = {}) => {
      if (!canIntercept) throw new DOMException('The navigation cannot be intercepted', 'SecurityError');
      nav.intercepted = true;
      if (typeof options.handler === 'function') handlers.push(options.handler);
    };
    ongoing = nav;
    if (!navigation.dispatchEvent(event)) { settle(nav, new DOMException('The navigation was canceled', 'AbortError')); return null; }
    return nav;
  };
  // After the URL and the entry changed: an intercepted navigation runs its handlers, others succeed at once.
  const committed = nav => {
    nav.commit();
    if (ongoing !== nav) return;
    navigation._transition = nav.intercepted ? nav : null;
    Promise.all(nav.handlers.map(handler => handler())).then(() => { if (ongoing === nav) { navigation._transition = null; settle(nav); } }, error => { if (ongoing === nav) { navigation._transition = null; settle(nav, error); } });
  };
  const move = (target, replace, state = null, nav) => {
    const from = navigation.currentEntry;
    current = target;
    const entry = { url: current.href, state, nav: nav?.state };
    if (replace) entries[position] = entry; else { entries.splice(++position); entries.push(entry); }
    entryChanged(replace ? 'replace' : 'push', from);
  };
  const navigate = (url, replace = false, reload = false, options) => {
    const target = new URL(String(url), current), oldURL = current.href;
    // As in browsers, only a URL with a fragment navigates within the page, and the same URL loads the page again.
    const fragment = !reload && target.href.includes('#') && target.href.split('#')[0] === current.href.split('#')[0];
    const nav = begin(reload ? 'reload' : replace ? 'replace' : 'push', target, { ...options, sameDocument: fragment });
    if (!nav) return;
    if (fragment) {
      move(target, replace, null, nav);
      // As in browsers, the page scrolls to the element of the fragment, or to the top for an empty fragment or `#top`.
      const id = decodeURIComponent(current.hash.slice(1)), element = id && globalThis.document?.getElementById(id);
      if (element) globalThis.document?._reveal?.(element);
      globalThis.document?._target?.(element);
      if (element) element.scrollIntoView(); else if (globalThis.document && (!id || id.toLowerCase() === 'top')) scrollTo(0, 0);
      dispatchEvent(Object.assign(new (globalThis.PopStateEvent ?? Event)('popstate'), { state: null })); changed(oldURL);
    } else if (nav.intercepted) { if (reload) { if (nav.state !== undefined) entries[position].nav = nav.state; } else move(target, replace, null, nav); }
    else { call('dom.navigate', target.href, replace, reload); return nav; }
    committed(nav);
    return nav;
  };
  // URL origins of non-special schemes are opaque, but code uses `location.origin` as a base URL, as with a privileged Electron scheme.
  const originOf = url => url.protocol === 'omapp:' ? 'omapp://app' : url.protocol === 'file:' ? 'file://' : url.origin;
  class Location {
    assign(url) { navigate(url); }
    replace(url) { navigate(url, true); }
    reload() { navigate(current.href, true, true); }
    toString() { return current.href; }
    valueOf() { return this.toString(); }
  }
  for (const name of ['href', 'origin', 'protocol', 'host', 'hostname', 'port', 'pathname', 'search', 'hash']) Object.defineProperty(Location.prototype, name, { enumerable: true, get: () => name === 'origin' ? originOf(current) : current[name], ...(name === 'origin' ? {} : { set: value => { if (name === 'href') return navigate(value); if (name === 'hash') { const href = new URL(current.href.split('#')[0] + '#' + String(value).replace(/^#/, '')).href; if (fragment(href) !== fragment(current.href)) navigate(href); return; } const url = new URL(current); url[name] = value; navigate(url); } }) });
  class History {
    get length() { return entries.length; }
    get state() { return clone(entries[position].state); }
    scrollRestoration = 'auto';
    pushState(state, _, url) { this._set(state, url, false); }
    replaceState(state, _, url) { this._set(state, url, true); }
    _set(state, url, replace) {
      const target = url === undefined || url === null ? new URL(current) : new URL(String(url), current);
      if (target.origin !== current.origin || target.protocol !== current.protocol || target.host !== current.host) throw fail('SecurityError');
      state = clone(state);
      const nav = begin(replace ? 'replace' : 'push', target, { sameDocument: true });
      if (!nav) return;
      move(target, replace, state);
      committed(nav);
    }
    go(delta = 0) { delta = Math.trunc(Number(delta) || 0); if (!delta) { navigate(current.href, true, true); return; } traverse(position + delta); }
    back() { this.go(-1); }
    forward() { this.go(1); }
  }
  const traverse = (next, nav) => {
    if (next < 0 || next >= entries.length) return null;
    setTimeout(() => {
      nav ??= begin('traverse', new URL(entries[next].url), { sameDocument: true, entry: new NavigationHistoryEntry(next, entries[next]) });
      if (!nav) return;
      const oldURL = current.href, from = navigation.currentEntry;
      position = next; current = new URL(entries[position].url);
      const id = decodeURIComponent(current.hash.slice(1)); globalThis.document?._target?.(id && document._view.getElementById(id));
      dispatchEvent(Object.assign(new (globalThis.PopStateEvent ?? Event)('popstate'), { state: history.state })); changed(oldURL); entryChanged('traverse', from);
      committed(nav);
    }, 0);
    return true;
  };
  class NavigationHistoryEntry extends EventTarget {
    #index; #entry;
    constructor(index, entry) { super(); this.#index = index; this.#entry = entry; entry.key ??= crypto.randomUUID(); }
    get key() { return this.#entry.key; }
    get id() { return this.#entry.key; }
    get url() { return this.#entry.url; }
    get index() { return this.#index; }
    get sameDocument() { return true; }
    getState() { return clone(this.#entry.nav); }
  }
  class NavigationDestination {
    #url; #entry; #same; #state;
    constructor(url, entry, same, state) { this.#url = url; this.#entry = entry; this.#same = same; this.#state = state; }
    get url() { return this.#url; }
    get key() { return this.#entry?.key ?? ''; }
    get id() { return this.#entry?.id ?? ''; }
    get index() { return this.#entry?.index ?? -1; }
    get sameDocument() { return this.#same; }
    getState() { return this.#entry ? this.#entry.getState() : clone(this.#state); }
  }
  class NavigateEvent extends Event {
    constructor(type, init) { super(type, init); for (const name of ['navigationType', 'destination', 'canIntercept', 'userInitiated', 'hashChange', 'signal', 'info']) this[name] = init[name]; Object.assign(this, { formData: null, downloadRequest: null, sourceElement: init.sourceElement ?? null, hasUAVisualTransition: false }); }
    scroll() {}
  }
  class NavigationCurrentEntryChangeEvent extends Event {
    constructor(type, init) { super(type, init); this.navigationType = init.navigationType ?? null; this.from = init.from; }
  }
  class Navigation extends EventTarget {
    get canGoBack() { return position > 0; }
    get canGoForward() { return position < entries.length - 1; }
    get currentEntry() { return new NavigationHistoryEntry(position, entries[position]); }
    get transition() { const nav = this._transition; return nav ? { navigationType: nav.type, from: nav.from, finished: nav.finished } : null; }
    entries() { return entries.map((entry, index) => new NavigationHistoryEntry(index, entry)); }
    #result(nav) { if (nav) return { committed: nav.committed, finished: nav.finished }; const error = Promise.reject(new DOMException('The navigation was aborted', 'AbortError')); error.catch(() => {}); return { committed: error, finished: error }; }
    navigate(url, options = {}) { return this.#result(navigate(url, options.history === 'replace', false, { state: options.state === undefined ? undefined : clone(options.state), info: options.info })); }
    reload(options = {}) { return this.#result(navigate(current.href, true, true, { state: options.state === undefined ? undefined : clone(options.state), info: options.info })); }
    back(options = {}) { return this.traverseTo(entries[position - 1]?.key ?? '', options); }
    forward(options = {}) { return this.traverseTo(entries[position + 1]?.key ?? '', options); }
    traverseTo(key, options = {}) {
      const index = entries.findIndex(entry => (entry.key ??= crypto.randomUUID()) === key);
      if (index < 0) { const error = Promise.reject(new DOMException('The entry is not in the history', 'InvalidStateError')); error.catch(() => {}); return { committed: error, finished: error }; }
      const nav = begin('traverse', new URL(entries[index].url), { sameDocument: true, info: options.info, entry: new NavigationHistoryEntry(index, entries[index]) });
      if (nav) traverse(index, nav);
      return this.#result(nav);
    }
    updateCurrentEntry({ state }) { entries[position].nav = clone(state); navigation.dispatchEvent(new NavigationCurrentEntryChangeEvent('currententrychange', { navigationType: null, from: navigation.currentEntry })); }
  }
  internal.__omappHandlers(Navigation.prototype, ['navigate', 'navigatesuccess', 'navigateerror', 'currententrychange']);
  internal.__omappHandlers(NavigationHistoryEntry.prototype, ['dispose']);
  const navigation = new Navigation();
  function entryChanged(navigationType = null, from = navigation.currentEntry) { try { call('dom.inPage', current.href, position, entries.length); } catch {} navigation.dispatchEvent(new NavigationCurrentEntryChangeEvent('currententrychange', { navigationType, from })); }
  Object.assign(globalThis, { Location, History, Navigation, NavigationHistoryEntry, NavigationDestination, NavigateEvent, NavigationCurrentEntryChangeEvent, location: new Location(), history: new History(), navigation });
  internal.__omappSetLocation = url => { current = new URL(String(url)); entries = [{ url: current.href, state: null }]; position = 0; };
  // A wake from a writer brings the events. A page registers when it has a `storage` listener on `window`.
  return woken => {
    if (woken) each(native('local.events'), ([key, oldValue, newValue, url]) => dispatchEvent(Object.assign(new (globalThis.StorageEvent ?? Event)('storage'), { key, oldValue, newValue, url, storageArea: localStorage })));
  };
};
