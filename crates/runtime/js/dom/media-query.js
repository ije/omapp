const mediaQueries = new Set(),
  // Like Chrome, a list with `change` listeners stays alive, so `matchMedia(q).onchange = f` keeps working.
  heardQueries = new Set();
const captureOf = options => !!(typeof options === 'object' && options !== null ? options.capture : options);
let mediaViewport = '',
  mediaQueriesLimit = 256;
class MediaQueryListEvent extends Event {
  constructor(type, options = {}) {
    super(type, options);
    this.media = String(options.media ?? '');
    this.matches = !!options.matches;
  }
}
class MediaQueryList extends EventTarget {
  constructor(media) {
    super();
    this._media = String(media);
    this._matches = this.matches;
    mediaQueries.add(new WeakRef(this));
    if (mediaQueries.size <= mediaQueriesLimit) return;
    for (const ref of mediaQueries) if (!ref.deref()) mediaQueries.delete(ref);
    mediaQueriesLimit = Math.max(256, mediaQueries.size * 2);
  }
  get media() {
    return this._media;
  }
  get matches() {
    return host('dom.mediaMatches', this.media);
  }
  addEventListener(type, callback, options) {
    super.addEventListener(type, callback, options);
    if (String(type) !== 'change' || callback == null || options?.signal?.aborted) return;
    const heard = (this._heard ??= new Map());
    heard.set(callback, (heard.get(callback) ?? 0) | (captureOf(options) ? 2 : 1));
    heardQueries.add(this);
  }
  removeEventListener(type, callback, options) {
    super.removeEventListener(type, callback, options);
    const heard = this._heard;
    if (String(type) !== 'change' || !heard?.has(callback)) return;
    const bits = heard.get(callback) & (captureOf(options) ? 1 : 2);
    if (bits) heard.set(callback, bits);
    else heard.delete(callback);
    if (!heard.size) heardQueries.delete(this);
  }
  addListener(callback) {
    this.addEventListener('change', callback);
  }
  removeListener(callback) {
    this.removeEventListener('change', callback);
  }
}
Object.assign(globalThis, {
  MediaQueryList,
  MediaQueryListEvent,
  matchMedia: query => new MediaQueryList(query)
});
internal.__omappHandlers(MediaQueryList.prototype, ['change']);
