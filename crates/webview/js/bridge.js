send => {
  Object.defineProperty(window, 'omapp', { value: Object.freeze({ postMessage: data => {
    // A UTF-16 unit is at most 3 bytes of UTF-8, so only a long text needs the count of its bytes.
    const text = JSON.stringify(data) ?? '';
    if (text.length > (4 << 20) / 3 && new TextEncoder().encode(text).length > 4 << 20) throw new RangeError('The message exceeds 4 MiB');
    send({ kind: 'message', data });
  } }) });
  if (window === window.top) addEventListener('DOMContentLoaded', () => send({ kind: 'dom-ready' }), { once: true });
  for (const level of ['log', 'info', 'warn', 'error', 'debug']) {
    const original = console[level];
    console[level] = (...args) => {
      original.apply(console, args);
      send({ kind: 'console', level, args: args.map(value => { try { return typeof value === 'string' ? value : JSON.stringify(value); } catch { return String(value); } }) });
    };
  }
  addEventListener('error', event => send({ kind: 'error', message: event.message, source: event.filename, line: event.lineno }));
  addEventListener('unhandledrejection', event => send({ kind: 'error', message: String(event.reason) }));
}
