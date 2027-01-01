// Runs in a private WKContentWorld. Only this view's main frame can use the host channel.
(() => {
  const listeners = new Map();
  const send = (host, channel, args, id) => {
    if (typeof channel !== 'string') throw new TypeError('Expected an IPC channel');
    webkit.messageHandlers.omappGuest.postMessage({ host, channel, args, id });
  };
  const invokes = new Map();
  let nextInvoke = 0;
  const ipcRenderer = {
    on(channel, fn) {
      if (typeof fn !== 'function') throw new TypeError('Expected a listener');
      const list = listeners.get(channel) ?? [];
      list.push(fn);
      listeners.set(channel, list);
      return this;
    },
    once(channel, fn) {
      const once = (...args) => {
        this.off(channel, once);
        fn.apply(this, args);
      };
      once.listener = fn;
      return this.on(channel, once);
    },
    off(channel, fn) {
      const list = listeners.get(channel);
      const index = list?.findLastIndex(f => f === fn || f.listener === fn);
      if (index >= 0) list.splice(index, 1);
      if (!list?.length) listeners.delete(channel);
      return this;
    },
    send: (channel, ...args) => send(false, channel, args),
    sendToHost: (channel, ...args) => send(true, channel, args),
    invoke: (channel, ...args) => new Promise((resolve, reject) => {
      invokes.set(++nextInvoke, { resolve, reject });
      send(false, channel, args, nextInvoke);
    }),
  };
  ipcRenderer.addListener = ipcRenderer.on;
  ipcRenderer.removeListener = ipcRenderer.off;
  const [here, there] = __omappNames;
  const bridge = __omappEnd(here, there);
  // The scripts of the two worlds start in any order, but both before the page.
  globalThis.__omappStart = preload => {
    const start = () => { try { preload(); } catch (error) { send(false, '\0error', [`${error?.stack ? `${error}\n${error.stack}` : error}`]); } };
    delete globalThis.__omappStart;
    let alive = false;
    try { alive = bridge.call('alive', []); } catch {}
    if (alive) start(); else bridge.functions.ready = start;
  };
  const inPage = (source, args) => {
    const result = bridge.call('run', [source, args]);
    if (result instanceof Promise) return result.then(({ value }) => value);
    const { blocked, value } = result;
    if (blocked === undefined) return value;
    // The policy of the page stops `eval()`, so WebKit runs the code, a moment later and without a result.
    send(false, '\0run', [`document.dispatchEvent(new CustomEvent(${JSON.stringify(blocked)},{detail:${source}}))`]);
  };
  const contextBridge = {
    exposeInMainWorld: (name, value) => { bridge.call('expose', [String(name), value]); },
    executeInMainWorld: ({ func, args = [] }) => inPage(`(${func})`, args),
  };
  const sheets = new Map();
  let nextSheet = 0;
  const webFrame = {
    executeJavaScript: code => ipcRenderer.invoke('\0execute', String(code)),
    insertCSS(css) {
      const key = `omapp-css-${++nextSheet}`, sheet = new CSSStyleSheet();
      sheet.replaceSync(String(css));
      sheets.set(key, sheet);
      document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
      return key;
    },
    removeInsertedCSS(key) {
      document.adoptedStyleSheets = document.adoptedStyleSheets.filter(sheet => sheet !== sheets.get(key));
      sheets.delete(key);
    },
  };
  globalThis.__omapp = { ipcRenderer, contextBridge, webFrame };
  globalThis.process = {
    type: 'renderer',
    platform: 'darwin',
    argv: ['', ...(__omappArguments ?? [])],
    env: {},
    versions: { electron: '40.0.0' },
    isMainFrame: true,
    contextIsolated: true,
    sandboxed: true,
  };
  delete globalThis.__omappArguments;
  delete globalThis.__omappNames;
  delete globalThis.__omappEnd;
  globalThis.__omappDeliver = (channel, args) => {
    if (channel === '\0reply') {
      const [id, value, error] = args, request = invokes.get(id);
      invokes.delete(id);
      return error == null ? request?.resolve(value) : request?.reject(new Error(error));
    }
    const event = { sender: ipcRenderer, ports: [] };
    for (const fn of listeners.get(channel)?.slice() ?? []) fn.call(ipcRenderer, event, ...args);
  };
})();
