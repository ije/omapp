// A `<webview>` element shows web contents of main through an `<iframe>` in its closed shadow root, as in Electron.
// The elements with web contents, by the key that main knows them by.
const webviews = new Map(),
  webviewCalls = new Map();
let nextWebview = 0,
  nextWebviewCall = 0;
const webviewAttached = view => {
  if (!view._contents)
    throw new Error(
      'The WebView must be attached to the DOM and the dom-ready event emitted before this method can be called.'
    );
};
class HTMLWebViewElement extends HTMLElement {
  static observedAttributes = ['src', 'useragent'];
  _key = 0;
  // The id of the web contents.
  _contents = 0;
  _page = { url: '', title: '', loading: false, back: false, forward: false };
  // The `src` that a navigation set, which starts no load.
  _shownURL = null;
  connectedCallback() {
    if (!this._shadow) {
      const root = this.attachShadow({ mode: 'closed' });
      root.innerHTML =
        '<style>:host{display:flex}</style><iframe style="flex:1 1 auto;width:100%;border:0"></iframe>';
      this._frame = root.lastChild;
    }
    call('dom.webview', this._frame._id, 0);
    this._attach();
  }
  disconnectedCallback() {
    if (!this._key) return;
    webviews.delete(this._key);
    call('dom.webviewSend', this._key, 'detach', []);
    call('dom.webview', this._frame._id, 0);
    for (const [id, request] of webviewCalls)
      if (request.key === this._key) {
        webviewCalls.delete(id);
        request.reject(new Error('The web contents of the <webview> are destroyed'));
      }
    this._key = this._contents = 0;
  }
  attributeChangedCallback(name, before, value) {
    if (name === 'useragent') {
      if (this._contents) this.setUserAgent(value ?? '');
    } else if (value && value === this._shownURL) this._shownURL = null;
    else if (value && this._contents) this.loadURL(this.src).catch(() => {});
    else if (value && this.isConnected && !this._key) this._attach();
  }
  _attach() {
    if (!this.getAttribute('src')) return;
    this._key = ++nextWebview;
    webviews.set(this._key, this);
    const params = { src: this.src };
    for (const name of webviewTexts) params[name.toLowerCase()] = this.getAttribute(name) ?? '';
    for (const name of webviewFlags) params[name] = this.hasAttribute(name);
    call('dom.webviewSend', this._key, 'attach', [params]);
  }
  _request(method, args) {
    webviewAttached(this);
    return new Promise((resolve, reject) => {
      const id = ++nextWebviewCall;
      webviewCalls.set(id, { key: this._key, resolve, reject });
      call('dom.webviewSend', this._key, method, args, id);
    });
  }
  get src() {
    const value = this.getAttribute('src');
    return value ? (URL.parse(value, document.baseURI)?.href ?? value) : '';
  }
  set src(value) {
    this.setAttribute('src', value);
  }
  getWebContentsId() {
    webviewAttached(this);
    return this._contents;
  }
  getURL() {
    webviewAttached(this);
    return this._page.url;
  }
  getTitle() {
    webviewAttached(this);
    return this._page.title;
  }
  isLoading() {
    webviewAttached(this);
    return this._page.loading;
  }
  isLoadingMainFrame() {
    return this.isLoading();
  }
  canGoBack() {
    webviewAttached(this);
    return this._page.back;
  }
  canGoForward() {
    webviewAttached(this);
    return this._page.forward;
  }
  loadURL(url) {
    const loaded = this._request('loadURL', [String(url)]);
    this._page.loading = true;
    return loaded;
  }
  async capturePage(rect) {
    const image = await this._request('capturePage', rect ? [rect] : []);
    return Object.freeze({
      isEmpty: () => !image.width,
      getSize: () => ({ width: image.width, height: image.height }),
      getAspectRatio: () => (image.height ? image.width / image.height : 1),
      toDataURL: () => 'data:image/png;base64,' + image.png,
      toPNG: () => Uint8Array.fromBase64(image.png)
    });
  }
  focus() {
    if (this._contents) call('dom.webviewSend', this._key, 'focus', []);
  }
  blur() {
    if (this._contents) call('dom.webviewSend', this._key, 'blur', []);
  }
}
const webviewTexts = ['partition', 'preload', 'useragent', 'webpreferences', 'httpreferrer'],
  webviewFlags = ['allowpopups', 'nodeintegration', 'plugins', 'disablewebsecurity'];
for (const name of [...webviewTexts, ...webviewFlags])
  Object.defineProperty(HTMLWebViewElement.prototype, name, {
    get() {
      return webviewFlags.includes(name) ? this.hasAttribute(name) : (this.getAttribute(name) ?? '');
    },
    set(value) {
      if (webviewFlags.includes(name)) this.toggleAttribute(name, !!value);
      else this.setAttribute(name, value);
    },
    enumerable: true,
    configurable: true
  });
const webviewMethod = (names, run) => {
  for (const name of names.split(' '))
    Object.defineProperty(HTMLWebViewElement.prototype, name, {
      value: {
        [name](...args) {
          webviewAttached(this);
          return run(this, name, args);
        }
      }[name],
      writable: true,
      configurable: true
    });
};
// These have no answer, so the page goes on.
webviewMethod(
  'reload reloadIgnoringCache stop goBack goForward setZoomLevel setZoomFactor stopFindInPage setUserAgent setAudioMuted openDevTools closeDevTools undo redo cut copy paste pasteAndMatchStyle delete selectAll unselect replace scrollToTop scrollToBottom centerSelection downloadURL',
  (view, name, args) => void call('dom.webviewSend', view._key, name, args)
);
webviewMethod('findInPage getZoomLevel getZoomFactor getUserAgent isAudioMuted isCurrentlyAudible isDevToolsOpened isCrashed', (view, name, args) => {
  const { value, error } = call('dom.webviewAsk', view._key, name, args);
  if (error !== undefined) throw new Error(error);
  return value;
});
webviewMethod('executeJavaScript insertCSS removeInsertedCSS insertText send', (view, name, args) =>
  view._request(name, args)
);
// Main turns this on for a window with `webviewTag`, before the scripts of the page.
internal.__omappWebviews = () => {
  globalThis.HTMLWebViewElement = HTMLWebViewElement;
  htmlTypes.set('webview', HTMLWebViewElement);
  definitions.set('webview', HTMLWebViewElement);
  defined.set(HTMLWebViewElement, {
    name: 'webview',
    local: 'webview',
    observed: new Set(HTMLWebViewElement.observedAttributes)
  });
  reactionDepth++;
  try {
    reactions(document._m, 'connectedCallback', 'webview');
  } finally {
    leave();
  }
};
internal.__omappWebviewEvent = (key, { type, fields, page, contents, reply, value, error }) => {
  if (reply !== undefined) {
    const request = webviewCalls.get(reply);
    webviewCalls.delete(reply);
    if (error !== undefined) request?.reject(Object.assign(new Error(error.message), error));
    else request?.resolve(value);
    return;
  }
  const view = webviews.get(key);
  if (!view) return;
  if (contents) {
    view._contents = contents;
    call('dom.webview', view._frame._id, contents);
  }
  view._page = page;
  if (type === 'load-commit' && fields.isMainFrame && view.getAttribute('src') !== fields.url) {
    view._shownURL = fields.url;
    view.setAttribute('src', fields.url);
  }
  if (type === 'destroyed') {
    webviews.delete(key);
    view._key = view._contents = 0;
    call('dom.webview', view._frame._id, 0);
  }
  dispatch(view, Object.assign(new Event(type), fields));
};
