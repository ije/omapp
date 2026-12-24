// Runs in a private WKContentWorld. Only this view's main frame can use the host channel.
(() => {
  const listeners = new Map();
  const send = (host, channel, args) => {
    if (typeof channel !== 'string') throw new TypeError('Expected an IPC channel');
    webkit.messageHandlers.omappGuest.postMessage({ host, channel, args });
  };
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
  };
  ipcRenderer.addListener = ipcRenderer.on;
  ipcRenderer.removeListener = ipcRenderer.off;
  globalThis.__omapp = { ipcRenderer };
  globalThis.__omappDeliver = (channel, args) => {
    const event = { sender: ipcRenderer, ports: [] };
    for (const fn of listeners.get(channel)?.slice() ?? []) fn.call(ipcRenderer, event, ...args);
  };
})();
