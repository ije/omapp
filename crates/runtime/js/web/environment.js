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
  const navigate = (url, replace = false, reload = false) => {
    const target = new URL(String(url), current), oldURL = current.href;
    // As in browsers, only a URL with a fragment navigates within the page, and the same URL loads the page again.
    if (!reload && target.href.includes('#') && target.href.split('#')[0] === current.href.split('#')[0]) {
      current = target; if (replace) entries[position] = { url: current.href, state: null }; else { entries.splice(++position); entries.push({ url: current.href, state: null }); }
      // As in browsers, the page scrolls to the element of the fragment, or to the top for an empty fragment or `#top`.
      const id = decodeURIComponent(current.hash.slice(1)), element = id && globalThis.document?.getElementById(id);
      if (element) globalThis.document?._reveal?.(element);
      globalThis.document?._target?.(element);
      if (element) element.scrollIntoView(); else if (globalThis.document && (!id || id.toLowerCase() === 'top')) scrollTo(0, 0);
      dispatchEvent(Object.assign(new (globalThis.PopStateEvent ?? Event)('popstate'), { state: null })); changed(oldURL); entryChanged();
    } else call('dom.navigate', target.href, replace, reload);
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
    _set(state, url, replace) { const target = url === undefined || url === null ? new URL(current) : new URL(String(url), current); if (target.origin !== current.origin || target.protocol !== current.protocol || target.host !== current.host) throw fail('SecurityError'); const entry = { url: target.href, state: clone(state) }; current = target; if (replace) entries[position] = entry; else { entries.splice(++position); entries.push(entry); } entryChanged(); }
    go(delta = 0) { delta = Math.trunc(Number(delta) || 0); if (!delta) { navigate(current.href, true, true); return; } const next = position + delta; if (next < 0 || next >= entries.length) return; setTimeout(() => { const oldURL = current.href; position = next; current = new URL(entries[position].url); const id = decodeURIComponent(current.hash.slice(1)); globalThis.document?._target?.(id && document.getElementById(id)); dispatchEvent(Object.assign(new (globalThis.PopStateEvent ?? Event)('popstate'), { state: this.state })); changed(oldURL); entryChanged(); }, 0); }
    back() { this.go(-1); }
    forward() { this.go(1); }
  }
  class NavigationHistoryEntry extends EventTarget {
    #index; #entry;
    constructor(index, entry) { super(); this.#index = index; this.#entry = entry; entry.key ??= crypto.randomUUID(); }
    get key() { return this.#entry.key; }
    get id() { return this.#entry.key; }
    get url() { return this.#entry.url; }
    get index() { return this.#index; }
    get sameDocument() { return true; }
    getState() { return clone(this.#entry.state); }
  }
  class Navigation extends EventTarget {
    get canGoBack() { return position > 0; }
    get canGoForward() { return position < entries.length - 1; }
    get currentEntry() { return new NavigationHistoryEntry(position, entries[position]); }
    get transition() { return null; }
    entries() { return entries.map((entry, index) => new NavigationHistoryEntry(index, entry)); }
    #result() { const done = Promise.resolve(this.currentEntry); return { committed: done, finished: done }; }
    navigate(url, options = {}) { navigate(url, options.history === 'replace'); return this.#result(); }
    reload() { navigate(current.href, true, true); return this.#result(); }
    back() { history.back(); return this.#result(); }
    forward() { history.forward(); return this.#result(); }
    traverseTo(key) { const index = entries.findIndex(entry => entry.key === key); if (index >= 0) history.go(index - position); return this.#result(); }
    updateCurrentEntry({ state }) { entries[position].state = clone(state); navigation.dispatchEvent(new Event('currententrychange')); }
  }
  internal.__omappHandlers(Navigation.prototype, ['navigate', 'navigatesuccess', 'navigateerror', 'currententrychange']);
  internal.__omappHandlers(NavigationHistoryEntry.prototype, ['dispose']);
  const navigation = new Navigation();
  function entryChanged() { try { call('dom.inPage', current.href); } catch {} navigation.dispatchEvent(new Event('currententrychange')); }
  Object.assign(globalThis, { Location, History, Navigation, NavigationHistoryEntry, location: new Location(), history: new History(), navigation });
  internal.__omappSetLocation = url => { current = new URL(String(url)); entries = [{ url: current.href, state: null }]; position = 0; };
  // A wake from a writer brings the events. A page registers when it has a `storage` listener on `window`.
  return woken => {
    if (woken) each(native('local.events'), ([key, oldValue, newValue, url]) => dispatchEvent(Object.assign(new (globalThis.StorageEvent ?? Event)('storage'), { key, oldValue, newValue, url, storageArea: localStorage })));
  };
};
