// A `<terminal>` element shows the terminal of its session, which a preload script creates.
const terminalMods = event =>
  (event.shiftKey ? 1 : 0) | (event.ctrlKey ? 2 : 0) | (event.altKey ? 4 : 0) | (event.metaKey ? 8 : 0);
const terminalMouse = (session, kind, button, data) =>
  terminalCall(
    'mouse',
    session,
    kind,
    button,
    terminalMods(data),
    data.clientX,
    data.clientY,
    !!(data.buttons & 1)
  );
let terminalDrag = null,
  terminalHover = null;
class HTMLTerminalElement extends HTMLElement {
  _preedit = '';
  get session() {
    return terminalOf(this) ? terminalSessions.get(this) : null;
  }
  set session(value) {
    value ??= null;
    const id = value && terminalSession?.(value);
    if (id === undefined) throw new TypeError('Expected a terminal session');
    call('terminal.attach', this._id, id);
    terminalViews.delete(terminalSessions.get(this));
    terminalSessions.delete(this);
    if (!value) return;
    // A session shows in one element.
    terminalSessions.delete(terminalViews.get(value));
    terminalViews.set(value, this);
    terminalSessions.set(this, value);
  }
}
internal.__omappTerminalLayout = session => terminalOf(terminalViews.get(session)) && layout();
globalThis.HTMLTerminalElement = HTMLTerminalElement;
htmlTypes.set('terminal', HTMLTerminalElement);
internal.__omappMediaChanged = () => {
  if (!mediaQueries.size) return;
  const viewport = host('dom.viewport').slice(0, 4).join(':');
  if (viewport === mediaViewport) return;
  mediaViewport = viewport;
  for (const reference of mediaQueries) {
    const query = reference.deref();
    if (!query) {
      mediaQueries.delete(reference);
      continue;
    }
    const matches = query.matches;
    if (matches === query._matches) continue;
    query._matches = matches;
    query.dispatchEvent(new MediaQueryListEvent('change', { media: query.media, matches }));
  }
};
