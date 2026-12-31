globalThis.__omappBrowser = (call, EventEmitter, isReady = () => true, created = () => {}, nativeImage, newIpc, each = (events, handle) => events.forEach(handle), sessionCreated = () => {}) => {
  const contents = new Map(), pending = new Map(), partitions = new Map(), layouts = new WeakMap(), owners = new WeakMap();
  const safe = { nodeIntegration: false, nodeIntegrationInWorker: false, nodeIntegrationInSubFrames: false, contextIsolation: true, sandbox: true, webSecurity: true, webviewTag: false, allowRunningInsecureContent: false, experimentalFeatures: false };
  const eventOf = (fields = {}) => ({ ...fields, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; } });
  const failure = text => { const match = /^(\w*Error): ([\s\S]*)$/.exec(text ?? ''); return match ? Object.assign(new Error(match[2]), { name: match[1] }) : new Error(text); };
  let nextRequest = 0;
  // Electron's warning for a deprecated name: once, and not with `process.noDeprecation`.
  const deprecate = (name, next) => { let warned = false; return () => { if (!warned && !process.noDeprecation) { warned = true; console.warn(`(electron) '${name}' is deprecated and will be removed. Please use '${next}' instead.`); } }; };
  // Runs in the page: omapp pages have their own reference to the document, and system web views only `document`.
  const finder = (text, active, matchCase) => {
    const ranges = [], needle = matchCase ? text : text.toLowerCase(), doc = document._view ?? document, walker = doc.createTreeWalker(doc.body ?? document, NodeFilter.SHOW_TEXT);
    for (let node; (node = walker.nextNode());) {
      if (!node.parentElement?.getClientRects().length) continue;
      const data = matchCase ? node.data : node.data.toLowerCase();
      for (let at = data.indexOf(needle); at >= 0; at = data.indexOf(needle, at + needle.length)) { const range = doc.createRange(); range.setStart(node, at); range.setEnd(node, at + needle.length); ranges.push(range); }
    }
    // An older system web view may have no highlights: it still counts the matches.
    const marks = typeof Highlight === 'function' && CSS.highlights, fresh = !!marks && !marks.has('omapp-find');
    if (marks) {
      marks.get('omapp-find')?.clear();
      marks.get('omapp-find-active')?.clear();
      marks.set('omapp-find', new Highlight(...ranges));
    }
    if (!ranges.length) { if (marks) marks.delete('omapp-find-active'); return { fresh, matches: 0, activeMatchOrdinal: 0, selectionArea: { x: 0, y: 0, width: 0, height: 0 } }; }
    const index = ((active - 1) % ranges.length + ranges.length) % ranges.length, range = ranges[index];
    if (marks) marks.set('omapp-find-active', Object.assign(new Highlight(range), { priority: 1 }));
    range.startContainer.parentElement.scrollIntoView({ block: 'nearest' });
    const { x, y, width, height } = range.getBoundingClientRect();
    return { fresh, matches: ranges.length, activeMatchOrdinal: index + 1, selectionArea: { x: Math.round(x), y: Math.round(y), width: Math.round(width), height: Math.round(height) } };
  };
  const stopFind = action => {
    const marks = typeof Highlight === 'function' && CSS.highlights, range = marks && marks.get('omapp-find-active')?.values().next().value;
    if (marks) { marks.delete('omapp-find'); marks.delete('omapp-find-active'); }
    if (action === 'clearSelection') return getSelection().removeAllRanges();
    if (!range) return;
    getSelection().removeAllRanges();
    getSelection().addRange(range);
    if (action === 'activateSelection') range.startContainer.parentElement?.closest('a[href],button,input,select,textarea,[tabindex]')?.focus();
  };
  let nextFind = 0;
  class Contents extends EventEmitter {
    get ipc() { return this._ipc ??= newIpc(); }
    isLoadingMainFrame() { return this.isLoading(); }
    reloadIgnoringCache() { this.reload(); }
    setUserAgent() {}
    setBackgroundThrottling() {}
    getBackgroundThrottling() { return false; }
    setIgnoreMenuShortcuts() {}
    setVisualZoomLevelLimits() { return Promise.resolve(); }
    setAudioMuted() {}
    isAudioMuted() { return false; }
    isCurrentlyAudible() { return false; }
    isDevToolsOpened() { return false; }
    openDevTools() {}
    closeDevTools() {}
    isCrashed() { return false; }
    startDrag({ file, files, icon }) {
      if (__platformName !== 'darwin') return;
      const window = this.getOwnerBrowserWindow() ?? layouts.get(owners.get(this))?.window;
      if (!window || window.isDestroyed()) return;
      call('native.window.dragFiles', {
        window: Number(window.getNativeWindowHandle().readBigUInt64LE()),
        files: files?.length ? files : [file],
        icon: typeof icon === 'string' ? icon : icon.toDataURL(),
      });
    }
    sendInputEvent() {}
    copyImageAt() {}
    executeJavaScriptInIsolatedWorld(_world, scripts) { return Promise.all(scripts.map(({ code }) => this.executeJavaScript(code))).then(results => results.at(-1)); }
    #kept = { zoomMode: 'default', caret: false, devToolsTitle: 'Developer Tools', policy: 'default', ports: { min: 0, max: 0 } };
    getZoomMode() { return this.#kept.zoomMode; }
    setZoomMode(mode) { this.#kept.zoomMode = String(mode); }
    isCaretBrowsingEnabled() { return this.#kept.caret; }
    setCaretBrowsingEnabled(enabled) { this.#kept.caret = !!enabled; }
    getDevToolsTitle() { return this.#kept.devToolsTitle; }
    setDevToolsTitle(title) { this.#kept.devToolsTitle = String(title); }
    getWebRTCIPHandlingPolicy() { return this.#kept.policy; }
    setWebRTCIPHandlingPolicy(policy) { this.#kept.policy = String(policy); }
    getWebRTCUDPPortRange() { return { ...this.#kept.ports }; }
    setWebRTCUDPPortRange({ min = 0, max = 0 } = {}) { this.#kept.ports = { min: Number(min), max: Number(max) }; }
    getFrameRate() { return 120; }
    setFrameRate() {}
    toggleDevTools() {}
    isDevToolsFocused() { return false; }
    isOffscreen() { return false; }
    isWaitingForResponse() { return false; }
    isBeingCaptured() { return false; }
    isPainting() { return false; }
    getAllSharedWorkers() { return []; }
    get opener() { return null; }
    getOwnerBrowserWindow() { return this.hostWebContents?.getOwnerBrowserWindow() ?? null; }
    getLastWebPreferences() { return { ...safe, javascript: true }; }
    getMediaSourceId() { return `web-contents-media-stream://${process.pid}:${this.id}`; }
    getOrCreateDevToolsTargetId() { return String(this.id); }
    sendToFrame(frameId, channel, ...args) { if ((Array.isArray(frameId) ? frameId[1] : frameId) === this.mainFrame.routingId) this.send(channel, ...args); }
    scrollToTop() { this.executeJavaScript('scrollTo(scrollX, 0)').catch(() => {}); }
    // Both the page of omapp and the system web views clamp the position.
    scrollToBottom() { this.executeJavaScript('scrollTo(scrollX, Number.MAX_SAFE_INTEGER)').catch(() => {}); }
    centerSelection() { this.executeJavaScript("getSelection().rangeCount && getSelection().getRangeAt(0).startContainer.parentElement?.scrollIntoView({ block: 'center' })").catch(() => {}); }
    print() { throw new Error('webContents.print() is not supported'); }
    printToPDF() { return Promise.reject(new Error('webContents.printToPDF() is not supported')); }
    savePage() { return Promise.reject(new Error('webContents.savePage() is not supported')); }
    takeHeapSnapshot() { return Promise.reject(new Error('webContents.takeHeapSnapshot() is not supported')); }
    beginFrameSubscription() { throw new Error('webContents.beginFrameSubscription() is not supported. Use capturePage()'); }
    getPrintersAsync() { return Promise.resolve([]); }
    // As in Chrome, all matches get a yellow highlight and the active match an orange one, and the selection doesn't change.
    findInPage(text, { forward = true, findNext = false, matchCase = false } = {}) {
      const id = nextFind++, last = this._found;
      text = String(text);
      if (!text) throw new Error('Expected a non-empty text');
      const active = findNext && last?.text === text ? last.active + (forward ? 1 : -1) : 1;
      const found = this._found = { text, active };
      this.executeJavaScript(`(${finder})(${JSON.stringify(text)},${active},${!!matchCase})`).then(({ fresh, ...result }) => {
        if (this._found === found) found.active = result.activeMatchOrdinal;
        if (fresh) this._findStyle('::highlight(omapp-find){background-color:#ff0}::highlight(omapp-find-active){background-color:#ff9632}');
        this.emit('found-in-page', eventOf(), { requestId: id, ...result, finalUpdate: true });
      }, () => {});
      return id;
    }
    stopFindInPage(action) {
      if (!['clearSelection', 'keepSelection', 'activateSelection'].includes(action)) throw new TypeError(`Invalid action: ${action}`);
      this._found = null;
      this.executeJavaScript(`(${stopFind})(${JSON.stringify(action)})`).catch(() => {});
    }
    // A sheet outside the DOM tree of the page.
    _findStyle(css) { this.executeJavaScript(`{const sheet=globalThis[Symbol.for('omapp.find')]??=new CSSStyleSheet();sheet.replaceSync(${JSON.stringify(css)});if(!document.adoptedStyleSheets.includes(sheet))document.adoptedStyleSheets=[...document.adoptedStyleSheets,sheet]}`).catch(() => {}); }
    // These do nothing: they are for offscreen pages, devtools, media and device emulation of Chromium.
    startPainting() {} stopPainting() {} invalidate() {} endFrameSubscription() {} enableDeviceEmulation() {} disableDeviceEmulation() {}
    setImageAnimationPolicy() {} adjustSelection() {} showDefinitionForSelection() {} copyVideoFrameAt() {} saveVideoFrameAs() {} forcefullyCrashRenderer() {}
    setDevToolsWebContents() {} addWorkSpace() {} removeWorkSpace() {} inspectElement() {} inspectServiceWorker() {} inspectSharedWorker() {} inspectSharedWorkerById() {}
    static {
      const properties = { audioMuted: ['isAudioMuted', 'setAudioMuted'], backgroundThrottling: ['getBackgroundThrottling', 'setBackgroundThrottling'], frameRate: ['getFrameRate', 'setFrameRate'], userAgent: ['getUserAgent', 'setUserAgent'], zoomMode: ['getZoomMode', 'setZoomMode'], caretBrowsingEnabled: ['isCaretBrowsingEnabled', 'setCaretBrowsingEnabled'], zoomFactor: ['getZoomFactor', 'setZoomFactor'], zoomLevel: ['getZoomLevel', 'setZoomLevel'] };
      for (const [name, [get, set]] of Object.entries(properties)) Object.defineProperty(this.prototype, name, { get() { return this[get](); }, set(value) { this[set](value); }, configurable: true });
      // The history methods that Electron deprecated for `navigationHistory`.
      for (const [name, next = name] of [['canGoBack'], ['canGoForward'], ['canGoToOffset'], ['goBack'], ['goForward'], ['goToIndex'], ['goToOffset'], ['clearHistory', 'clear']]) {
        const warn = deprecate(`webContents.${name}`, `webContents.navigationHistory.${next}`);
        this.prototype[name] = function(...args) { warn(); return this.navigationHistory[next](...args); };
      }
    }
  }
  class WebContents extends Contents {
    #preload;
    #inspectable;
    #state(key) {
      return __platformName === 'darwin' && !this.#destroyed && call('browser.state', this.id, key);
    }
    setAudioMuted(muted) {
      if (__platformName !== 'darwin') return super.setAudioMuted(muted);
      call('browser.command', this.id, 'mute', muted);
    }
    isAudioMuted() { return this.#state('muted'); }
    isCurrentlyAudible() { return this.#state('audible'); }
    reloadIgnoringCache() {
      if (__platformName !== 'darwin') return super.reloadIgnoringCache();
      call('browser.command', this.id, 'reloadOrigin', null);
    }
    openDevTools() {
      if (__platformName === 'darwin' && this.#inspectable) call('browser.command', this.id, 'inspector', true);
    }
    closeDevTools() {
      if (__platformName === 'darwin' && this.#inspectable) call('browser.command', this.id, 'inspector', false);
    }
    isDevToolsOpened() { return this.#inspectable && this.#state('inspector'); }
    toggleDevTools() { this.isDevToolsOpened() ? this.closeDevTools() : this.openDevTools(); }
    startRecording({ path, frameRate = 30 }) { return this._request('record', { path, frameRate }); }
    setRecordingOverlay(png) {
      if (png !== null && !(png instanceof Uint8Array)) throw new TypeError('Expected PNG bytes or null');
      call('browser.command', this.id, 'recordingOverlay', png?.toBase64() ?? null);
    }
    isBeingCaptured() { return this.#state('recording'); }
    stopRecording() { return this._request('finishRecording', {}); }
    #destroyed = false;
    #url = '';
    #title = '';
    #loading = false;
    #zoom = 1;
    #back = false;
    #forward = false;
    #open = null;
    #popups = 0;
    #blocksPopups;
    constructor(options = {}) {
      super();
      // As in Electron, the user agent of the session applies to its new web contents.
      const agent = options.userAgent || agents.get(options.partition || 'persist:default');
      this.hostWebContents = options.host ?? null;
      this.#blocksPopups = !!options.disablePopups;
      this.#preload = options.preload;
      this.#inspectable = options.devTools !== false;
      Object.defineProperty(this, 'id', { value: call('browser.create', { partition: options.partition || 'persist:default', javascript: options.javascript ?? true, navigation: true, preload: options.preload, pageScript: options.pageScript, arguments: options.additionalArguments, ...(options.show ? { show: true } : {}), ...(options.store ? { store: true } : {}), ...(agent ? { userAgent: agent } : {}) }) });
      this.#agent = agent;
      this.#partition = options.partition;
      contents.set(this.id, this);
    }
    loadURL(url) {
      if (this.#destroyed) return Promise.reject(new Error('Browser is destroyed'));
      this.#loading = true;
      // As in Electron, a new load rejects the unfinished one with ERR_ABORTED. The events of that one can still
      // come later, so they don't settle the new load: a backend that numbers its loads gives the events of this
      // one. Without numbers, the events before the next start are of the old load.
      const replaced = this.#abort;
      replaced?.();
      return new Promise((resolve, reject) => {
        let started = !replaced, load;
        const mine = () => this.#numbered ? this.#load === load : started;
        const start = () => { started = true; };
        const success = () => { if (mine()) { clean(); resolve(); } };
        const failure = (_event, _code, description) => { if (mine()) { clean(); reject(new Error(description)); } };
        const gone = () => { clean(); reject(new Error('WebContents was destroyed')); };
        const abort = () => { clean(); reject(Object.assign(new Error(`ERR_ABORTED (-3) loading '${url}'`), { code: 'ERR_ABORTED', errno: -3, url: String(url) })); };
        const clean = () => { this.off('did-start-loading', start); this.off('did-finish-load', success); this.off('did-fail-load', failure); this.off('destroyed', gone); if (this.#abort === abort) this.#abort = null; };
        this.#abort = abort;
        this.on('did-start-loading', start); this.on('did-finish-load', success); this.on('did-fail-load', failure); this.once('destroyed', gone);
        try { call('browser.command', this.id, 'loadURL', String(url)); load = ++this.#loads; }
        catch (error) { this.#loading = false; clean(); reject(error); }
      });
    }
    // The loads sent to the backend, the load number of the event in delivery, and whether the backend gives numbers.
    #abort = null; #loads = 0; #load; #numbered = false;
    loadFile(file, options = {}) {
      if (/^app:/.test(file)) return Promise.reject(new Error('Bundled pages load in BrowserWindow. Use loadURL() with a file URL in WebContentsView'));
      const url = __omapp.url.pathToFileURL(__omapp.path.resolve(__omapp.app.getAppPath(), file));
      if (options.query) url.search = new URLSearchParams(options.query).toString();
      if (options.search !== undefined) url.search = options.search;
      if (options.hash !== undefined) url.hash = options.hash;
      return this.loadURL(url.href);
    }
    #partition;
    setWindowOpenHandler(handler) { if (handler !== null && typeof handler !== 'function') throw new TypeError('Expected a window open handler'); this.#open = handler; }
    _request(operation, arguments_) {
      if (this.#destroyed) return Promise.reject(new Error('Browser is destroyed'));
      return new Promise((resolve, reject) => {
        const id = ++nextRequest;
        pending.set(id, { view: this.id, resolve, reject });
        try { call('browser.command', this.id, operation, { ...arguments_, id }); }
        catch (error) { pending.delete(id); reject(error); }
      });
    }
    executeJavaScript(script) { return this._request('evaluate', { script: String(script) }); }
    // Main downloads the file, without the cookies of the page.
    downloadURL(url) { hooks.download(this.session, String(url), this); }
    capturePage(rect) {
      return this._request('capture', rect ? { rect } : {}).then(image => nativeImage.createFromBuffer(Uint8Array.fromBase64(image.png)));
    }
    get session() { return session.fromPartition(this.#partition ?? 'persist:default'); }
    get mainFrame() {
      if (this.#frame) return this.#frame;
      const contents = this, frame = this.#frame = new EventEmitter();
      return Object.defineProperties(frame, Object.getOwnPropertyDescriptors({ get url() { return contents.getURL(); }, get origin() { try { return new URL(contents.getURL()).origin; } catch { return ''; } }, get top() { return frame; }, get ipc() { return contents.ipc; }, name: '', parent: null, frames: [], framesInSubtree: [], processId: 0, osProcessId: process.pid, routingId: this.id, frameTreeNodeId: this.id, frameToken: globalThis.crypto.randomUUID().replaceAll('-', '').toUpperCase(), visibilityState: 'visible', detached: false,
        executeJavaScript: code => contents.executeJavaScript(code), send() {}, postMessage() {}, isDestroyed: () => contents.isDestroyed(), reload: () => { contents.reload(); return true; }, collectJavaScriptCallStack: async () => '', printToPDF: () => Promise.reject(new Error('webFrameMain.printToPDF() is not supported')), copyVideoFrameAt() {}, saveVideoFrameAs() {} }));
    }
    #frame;
    get focusedFrame() { return this.mainFrame; }
    get navigationHistory() { const contents = this; return { canGoBack: () => contents.#back, canGoForward: () => contents.#forward, goBack() { call('browser.command', contents.id, 'back', null); }, goForward() { call('browser.command', contents.id, 'forward', null); }, canGoToOffset: () => false, goToOffset() {}, goToIndex() {}, clear() {}, getActiveIndex: () => 0, length: () => 1, getEntryAtIndex: () => ({ url: contents.getURL(), title: contents.getTitle() }), getAllEntries: () => [{ url: contents.getURL(), title: contents.getTitle() }], removeEntryAtIndex: () => false, restore: () => Promise.reject(new Error('navigationHistory.restore() is not supported in a WebContentsView')) }; }
    get debugger() { return this.#debugger ??= new Debugger(this); }
    #debugger;
    devToolsWebContents = null;
    getType() { return this.hostWebContents ? 'webview' : 'browserView'; }
    isFocused() { return this.#state('focused'); }
    getOSProcessId() { return process.pid; }
    getProcessId() { return process.pid; }
    getUserAgent() { return this.#agent || this.session.getUserAgent(); }
    setUserAgent(agent) {
      if (__platformName !== 'darwin') return super.setUserAgent(agent);
      this.#agent = String(agent);
      call('browser.command', this.id, 'userAgent', this.getUserAgent());
    }
    #agent;
    getZoomLevel() { return Math.log(this.#zoom) / Math.log(1.2); }
    setZoomLevel(level) { this.setZoomFactor(1.2 ** level); }
    insertCSS(css) { const key = `omapp-css-${++nextRequest}`; return this.executeJavaScript(`document.head.append(Object.assign(document.createElement('style'),{id:${JSON.stringify(key)},textContent:${JSON.stringify(String(css))}}))`).then(() => key); }
    removeInsertedCSS(key) { return this.executeJavaScript(`document.getElementById(${JSON.stringify(String(key))})?.remove()`).then(() => {}); }
    postMessage() {}
    insertText(text) { return this.executeJavaScript(`Document.prototype.execCommand.call(document,'insertText',false,${JSON.stringify(String(text))})`).then(() => {}); }
    send(channel, ...args) {
      if (typeof channel !== 'string') throw new TypeError('Expected an IPC channel');
      if (this.#preload) call('browser.command', this.id, 'send', { channel, args });
    }
    // These run in the page, with the same code on each system. Page scripts can't paste, so the clipboard commands use WKWebView.
    #exec(command) { this.executeJavaScript(`Document.prototype.execCommand.call(document,'${command}')`).catch(() => {}); }
    #clipboard(name, selector) { if (!__platformAvailable('WebContentsView.copy')) throw Error(`webContents.${name}` + __platformErrorSuffix); call('browser.command', this.id, 'edit', selector); }
    undo() { this.#exec('undo'); } redo() { this.#exec('redo'); } delete() { this.#exec('delete'); } selectAll() { this.#exec('selectAll'); }
    // As in Chrome, a text field keeps its focus and its caret moves to the end of the selection.
    unselect() { this.executeJavaScript("{const field=document.activeElement;if(typeof field?.selectionEnd==='number')field.setSelectionRange(field.selectionEnd,field.selectionEnd);else getSelection().removeAllRanges()}").catch(() => {}); }
    replace(text) { this.insertText(text); }
    // There is no spell checker, so no word is misspelled.
    replaceMisspelling() {}
    cut() { this.#clipboard('cut', 'cut:'); } copy() { this.#clipboard('copy', 'copy:'); } paste() { this.#clipboard('paste', 'paste:'); } pasteAndMatchStyle() { this.#clipboard('pasteAndMatchStyle', 'pasteAsPlainText:'); }
    getURL() { return this.#url; }
    getTitle() { return this.#title; }
    isLoading() { return this.#loading; }
    reload() { call('browser.command', this.id, 'reload', null); }
    stop() { call('browser.command', this.id, 'stop', null); }
    focus() { call('browser.command', this.id, 'focus', null); }
    blur() { if (__platformName === 'darwin') call('browser.command', this.id, 'blur', null); }
    getZoomFactor() { return this.#zoom; }
    setZoomFactor(value) {
      // As in Electron, any factor above 0 is kept, and the page shows it within the limits of the browser.
      if (typeof value !== 'number' || !(value > 0)) throw new Error("'zoomFactor' must be a double greater than 0.0");
      call('browser.command', this.id, 'zoom', Math.min(Math.max(value, 0.25), 5)); this.#zoom = value;
    }
    isDestroyed() { return this.#destroyed; }
    close() {
      if (this.#destroyed) return;
      this.#destroyed = true;
      call('browser.destroy', this.id);
      contents.delete(this.id);
      for (const [id, request] of pending) if (request.view === this.id) { pending.delete(id); request.reject(new Error('Browser is destroyed')); }
      this.emit('destroyed');
    }
    // Electron keeps this undocumented method, and apps still call it.
    destroy() { this.close(); }
    _event(event) {
      if (event.url !== undefined && /^did-/.test(event.type)) this.#url = event.url;
      if (event.title !== undefined) this.#title = event.title;
      if (event.canGoBack !== undefined) this.#back = event.canGoBack;
      if (event.canGoForward !== undefined) this.#forward = event.canGoForward;
      this.#load = event.load;
      if (event.load !== undefined) this.#numbered = true;
      if (event.type === 'did-start-loading') this.#loading = true;
      if (event.type === 'did-finish-load' || event.type === 'did-fail-load') this.#loading = false;
      if (event.type === 'closed') { this.close(); return; }
      if (event.type === 'will-navigate') {
        const navigation = eventOf({ url: event.url, isSameDocument: false, isMainFrame: true });
        try { this.emit('will-navigate', navigation, event.url, false, true, 0, this.id); }
        finally { call('browser.command', this.id, 'decide', { id: event.id, allow: !navigation.defaultPrevented && !this.#destroyed }); }
      }
      else if (event.type === 'permission') {
        const answer = allow => { if (!this.#destroyed) call('browser.command', this.id, 'decide', { id: event.id, allow }); };
        if (!permissions.has(this.session, 'request')) answer(null);
        else permissions.ask('request', this, 'media', { requestingUrl: event.url, isMainFrame: event.mainFrame, securityOrigin: event.origin, mediaTypes: event.media }, answer);
      }
      else if (event.type === 'window-open') {
        const details = { url: event.url ?? '', frameName: event.frameName ?? '', features: event.features ?? '', disposition: 'new-window', referrer: { url: this.#url, policy: 'strict-origin-when-cross-origin' } };
        // With no handler, a remote page must not open local files or unlimited windows.
        const result = this.#blocksPopups ? null : this.#open ? this.#open(details) : /^https?:/i.test(details.url) && this.#popups < 8 ? { action: 'allow' } : { action: 'deny' };
        if (result?.action === 'allow' && details.url) {
          const child = new WebContents({ partition: this.#partition, show: true });
          this.#popups++;
          child.once('destroyed', () => this.#popups--);
          created(child);
          child.loadURL(details.url).catch(() => {});
          this.emit('did-create-window', child, details);
        }
      }
      else if (event.type === 'did-fail-load') this.emit(event.type, eventOf(), event.code ?? -2, event.error ?? 'Navigation failed', event.url ?? this.#url, true, 0, this.id);
      else if (event.type === 'page-title-updated') this.emit(event.type, eventOf(), this.#title, true);
      else if (event.type === 'did-redirect-navigation') this.emit(event.type, eventOf({ url: this.#url, isMainFrame: true, isSameDocument: false }), this.#url, false, true, 0, this.id);
      else if (event.type === 'did-navigate') {
        if (this.hostWebContents) this.emit('load-commit', eventOf(), this.#url, true);
        this.emit(event.type, eventOf(), this.#url, -1, '');
      }
      else if (event.type === 'focus' || event.type === 'blur') this.emit(event.type, eventOf());
      else if (event.type === 'did-navigate-in-page') this.emit('did-navigate-in-page', eventOf({ url: this.#url, isMainFrame: true }), this.#url, true, 0, this.id);
      else if (event.type === 'did-start-loading') {
        this.emit('did-start-navigation', eventOf({ url: event.url ?? this.#url, isMainFrame: true, isSameDocument: false }), event.url ?? this.#url, false, true, 0, this.id);
        this.emit(event.type, eventOf());
      }
      else if (event.type === 'dom-ready') {
        this.emit(event.type, eventOf());
        this.#frame?.emit('dom-ready');
        this.executeJavaScript(`[...document.querySelectorAll('link[rel~="icon"]')].map(link => link.href)`).then(icons => { if (!this.#destroyed && icons?.length) this.emit('page-favicon-updated', eventOf(), icons); }, () => {});
      }
      else if (event.type === 'did-finish-load') this.emit(event.type, eventOf());
      else if (event.type === 'render-process-gone') this.emit(event.type, eventOf(), { reason: 'crashed', exitCode: 0 });
      else if (event.type === 'audio-state-changed') {
        this.emit(event.type, eventOf({ audible: event.audible }));
      }
      else if (event.type === 'preload-error') this.emit(event.type, eventOf(), this.#preload, new Error(event.error));
      else if (event.type === 'guest-ipc' && this.#preload) {
        const message = eventOf({ sender: this, senderFrame: this.mainFrame, frameId: this.id, processId: 0, reply: (channel, ...args) => this.send(channel, ...args) });
        const { host, channel, args, id } = event.data;
        if (channel === '\0error') {
          console.error(`Unable to load preload script: ${this.#preload}\n${args[0]}`);
          return this.emit('preload-error', message, this.#preload, new Error(args[0]));
        }
        if (channel === '\0run') return call('browser.command', this.id, 'run', args[0]);
        if (id !== undefined) {
          const handler = channel === '\0execute' ? (_event, code) => this.executeJavaScript(code) : this._ipc?._handlers.get(channel) ?? hooks.ipcMain?._handlers.get(channel);
          const answer = (value, error) => { if (!this.#destroyed) this.send('\0reply', id, value ?? null, error ?? null); };
          new Promise(resolve => {
            if (!handler) throw new Error(`No handler registered for '${channel}'`);
            resolve(handler(message, ...args));
          }).then(value => answer(value)).catch(error => answer(null, `Error invoking remote method '${channel}': ${error}`));
          return;
        }
        if (!host) this.ipc.emit(channel, message, ...args);
        // As in Electron, `sendToHost()` of a `<webview>` reaches only its element.
        if (host && this.hostWebContents) this.emit('ipc-message-host', message, channel, args);
        else this.emit('ipc-message', message, channel, ...args);
        if (!host && this.hostWebContents) hooks.ipcMain?.emit(channel, message, ...args);
      }
      else if (event.type === 'message' && (event.data?.kind === 'console' || event.data?.kind === 'error')) {
        const level = event.data.kind === 'error' ? 'error' : { log: 'info', info: 'info', warn: 'warning', error: 'error', debug: 'debug' }[event.data.level] ?? 'info';
        const message = event.data.kind === 'error' ? String(event.data.message ?? '') : (event.data.args ?? []).join(' '), line = event.data.line ?? 0, source = event.data.source ?? event.url ?? '';
        this.emit('console-message', eventOf({ level, message, lineNumber: line, sourceId: source }));
      }
      else if (event.type === 'message') {
        // macOS gives the trusted frame of the sender. Elsewhere the page controls it, so the frame is unknown.
        let origin = '';
        try { origin = new URL(event.url).origin; } catch {}
        const senderFrame = event.mainFrame === undefined ? null : event.mainFrame ? this.mainFrame : { url: event.url ?? '', origin, top: this.mainFrame, parent: null, frames: [], framesInSubtree: [], processId: 0, routingId: -1, detached: false, isDestroyed: () => this.isDestroyed() };
        this.emit('ipc-message', eventOf({ senderFrame, frameId: event.mainFrame ? this.id : -1, processId: 0 }), 'message', event.data?.data);
      }
      if (event.type === 'did-finish-load' || event.type === 'did-fail-load') this.emit('did-stop-loading');
    }
  }
  class Debugger extends EventEmitter {
    #contents; #attached = false;
    constructor(contents) { super(); this.#contents = contents; }
    attach() { if (this.#attached) throw new Error('Debugger is already attached to the target'); this.#attached = true; }
    detach() { if (!this.#attached) throw new Error('Debugger is not attached to the target'); this.#attached = false; this.emit('detach', eventOf(), 'target closed'); }
    isAttached() { return this.#attached; }
    async sendCommand(method, params = {}) {
      if (!this.#attached) throw new Error('Debugger is not attached to the target');
      const contents = this.#contents;
      switch (method) {
        case 'Page.enable': case 'Runtime.enable': case 'Network.enable': case 'Log.enable': case 'Runtime.releaseObjectGroup': case 'Emulation.setDefaultBackgroundColorOverride': case 'Emulation.setFocusEmulationEnabled': return {};
        case 'Emulation.setEmulatedMedia': {
          const scheme = params.features?.find(feature => feature.name === 'prefers-color-scheme')?.value ?? '';
          call('browser.command', contents.id, 'appearance', scheme);
          return {};
        }
        case 'Page.reload': contents.reload(); return {};
        case 'Page.captureScreenshot': return { data: (await contents.capturePage()).toDataURL().split(',')[1] };
        case 'Target.getTargetInfo': return { targetInfo: { targetId: String(contents.id), type: 'page', title: contents.getTitle(), url: contents.getURL(), attached: true, canAccessOpener: false } };
        case 'Runtime.evaluate':
          try {
            const value = await contents.executeJavaScript(String(params.expression));
            return { result: { type: value === null ? 'object' : typeof value, value } };
          } catch (error) { return { result: { type: 'undefined' }, exceptionDetails: { text: String(error?.message ?? error) } }; }
        default: throw new Error(`'${method}' wasn't found`);
      }
    }
  }
  const sync = (view, reorder = false) => {
    const state = layouts.get(view), parent = layouts.get(state.parent);
    const window = parent?.window ?? state.root;
    const x = (parent?.x ?? 0) + state.bounds.x, y = (parent?.y ?? 0) + state.bounds.y;
    const visible = state.visible && (parent?.shown ?? true);
    const webContents = view.webContents;
    if (webContents && owners.get(webContents) === view && !webContents.isDestroyed()) {
      if (window && (window !== state.window || reorder)) call('browser.attach', webContents.id, window.id);
      else if (!window && state.window) call('browser.detach', webContents.id);
      call('browser.bounds', webContents.id, [x, y, state.bounds.width, state.bounds.height], state.anchors ?? null);
      if (visible !== state.shown) call('browser.command', webContents.id, 'visible', visible);
    }
    Object.assign(state, { window, x, y, shown: visible });
    for (const child of state.children) sync(child, reorder);
  };
  class View extends EventEmitter {
    constructor() {
      super();
      if (!isReady()) throw Error('Call app.whenReady() before creating a view');
      layouts.set(this, { parent: null, root: null, window: null, children: [], bounds: { x: 0, y: 0, width: 0, height: 0 }, x: 0, y: 0, visible: true, shown: true });
    }
    get children() { return layouts.get(this).children.slice(); }
    addChildView(view, index) {
      const state = layouts.get(this), child = layouts.get(view);
      if (!child || child.root) throw new TypeError('Expected a child View');
      if (state.window?.isDestroyed()) throw Error('Window is closed');
      for (let parent = this; parent; parent = layouts.get(parent).parent) if (parent === view) throw Error('Cannot create a view cycle');
      if (index !== undefined && (!Number.isInteger(index) || index < 0)) throw new TypeError('Invalid child index');
      if (child.parent) {
        const siblings = layouts.get(child.parent).children;
        siblings.splice(siblings.indexOf(view), 1);
      }
      child.parent = this;
      state.children.splice(Math.min(index ?? state.children.length, state.children.length), 0, view);
      sync(this, true);
    }
    removeChildView(view) {
      const state = layouts.get(this), index = state.children.indexOf(view);
      if (index < 0) return;
      state.children.splice(index, 1);
      layouts.get(view).parent = null;
      sync(view);
    }
    setBounds(bounds, anchors) {
      const values = ['x', 'y', 'width', 'height'].map(key => bounds[key]);
      if (!values.every(Number.isInteger) || values[2] < 0 || values[3] < 0) throw new TypeError('Invalid view bounds');
      const state = layouts.get(this);
      let edges = null;
      if (anchors != null) {
        if (__platformName !== 'darwin' || !(this instanceof WebContentsView)) throw new TypeError('Anchors require a macOS WebContentsView');
        edges = ['left', 'top', 'right', 'bottom', 'maxWidth', 'maxHeight'].map(key => anchors[key] ?? null);
        if (edges.some((value, i) => value !== null && (!Number.isInteger(value) || i >= 4 && value < 0))) throw new TypeError('Invalid view anchors');
        for (const { upTo, fraction, min = 0, max = Number.MAX_SAFE_INTEGER, offset = 0 } of anchors.widthRules ?? []) {
          if (![upTo, fraction, min, max, offset].every(Number.isFinite) || upTo < 0 || fraction < 0 || fraction > 1 || min < 0 || max < min) {
            throw new TypeError('Invalid view width rule');
          }
          edges.push(upTo, fraction, min, max, offset);
        }
        if (edges.every(value => value === null)) edges = null;
      }
      if (values[0] === state.bounds.x && values[1] === state.bounds.y && values[2] === state.bounds.width && values[3] === state.bounds.height &&
          (edges ? edges.length === state.anchors?.length && edges.every((value, i) => state.anchors[i] === value) : !state.anchors)) return;
      state.anchors = edges;
      state.bounds = { x: values[0], y: values[1], width: values[2], height: values[3] };
      sync(this);
      this.emit('bounds-changed');
    }
    getBounds() {
      const state = layouts.get(this);
      if (state.anchors && state.window && owners.get(this.webContents) === this && !this.webContents.isDestroyed()) {
        const [x, y, width, height] = call('browser.readBounds', this.webContents.id);
        const parent = layouts.get(state.parent);
        return { x: x - parent.x, y: y - parent.y, width, height };
      }
      return { ...state.bounds };
    }
    setVisible(visible) {
      if (typeof visible !== 'boolean') throw new TypeError('Expected visibility boolean');
      const state = layouts.get(this);
      if (state.visible === visible) return;
      state.visible = visible;
      sync(this);
    }
    getVisible() { return layouts.get(this).visible; }
    // These do nothing: a view has no own layer to paint.
    setBackgroundColor() {} setBorderRadius() {} setBackgroundBlur() {} setLayout() {}
  }
  class WebContentsView extends View {
    #viewport = null;
    getViewportSize() { return this.#viewport && { ...this.#viewport }; }
    setViewportSize(size) {
      const viewport = size === null ? null : { width: size.width, height: size.height };
      if (viewport ? this.#viewport && viewport.width === this.#viewport.width && viewport.height === this.#viewport.height : !this.#viewport) return;
      call('browser.command', this.webContents.id, 'viewport', viewport);
      this.#viewport = viewport;
    }
    #excluded = [];
    getExcludedRects() { return this.#excluded.map(rect => ({ ...rect })); }
    setExcludedRects(rects) {
      const areas = rects.map(({ x, y, width, height, radius = 0 }) => ({ x, y, width, height, radius }));
      if (areas.length === this.#excluded.length && areas.every(({ x, y, width, height, radius }, i) => {
        const r = this.#excluded[i];
        return r.x === x && r.y === y && r.width === width && r.height === height && r.radius === radius;
      })) return;
      call('browser.command', this.webContents.id, 'exclude', areas);
      this.#excluded = areas;
    }
    constructor(options = {}) {
      super();
      const preferences = options.webPreferences ?? {};
      for (const [key, value] of Object.entries(preferences))
        if (value !== undefined && (['partition', 'preload', 'pageScript'].includes(key) ? typeof value !== 'string' : key === 'javascript' || key === 'devTools' ? typeof value !== 'boolean' : !Object.hasOwn(safe, key) || safe[key] !== value)) throw new Error(`Unsupported webPreferences option: ${key}`);
      const webContents = options.webContents ?? new WebContents(preferences);
      if (!(webContents instanceof WebContents) || webContents.isDestroyed()) throw new TypeError('Expected a live WebContents');
      if (owners.has(webContents)) {
        call('browser.detach', webContents.id);
        call('browser.command', webContents.id, 'visible', true);
      }
      Object.defineProperty(this, 'webContents', { value: webContents, enumerable: true });
      owners.set(webContents, this);
      sync(this);
      if (!options.webContents) created(webContents);
    }
  }
  // The web contents of the `<webview>` elements of each window, by the key of the element. An event reaches the
  // element with these names for its arguments, as in Electron.
  const guests = new WeakMap(), frameFields = ['isMainFrame', 'frameProcessId', 'frameRoutingId'];
  const guestEvents = {
    'load-commit': ['url', 'isMainFrame'], 'did-finish-load': [], 'did-fail-load': ['errorCode', 'errorDescription', 'validatedURL', ...frameFields], 'did-start-loading': [], 'did-stop-loading': [], 'dom-ready': [],
    'will-navigate': ['url'], 'did-start-navigation': ['url', 'isInPlace', ...frameFields], 'did-redirect-navigation': ['url', 'isInPlace', ...frameFields], 'did-navigate': ['url', 'httpResponseCode', 'httpStatusText'], 'did-navigate-in-page': ['url', ...frameFields],
    'page-title-updated': ['title', 'explicitSet'], 'page-favicon-updated': ['favicons'], 'found-in-page': ['result'], 'render-process-gone': ['details'], focus: [], blur: [], destroyed: [], 'ipc-message-host': ['channel', 'args'],
  };
  const guestMethods = new Set('loadURL capturePage reload reloadIgnoringCache stop setZoomLevel setZoomFactor getZoomLevel getZoomFactor findInPage stopFindInPage setUserAgent getUserAgent setAudioMuted isAudioMuted isCurrentlyAudible openDevTools closeDevTools isDevToolsOpened isCrashed undo redo cut copy paste pasteAndMatchStyle delete selectAll unselect replace scrollToTop scrollToBottom centerSelection downloadURL executeJavaScript insertCSS removeInsertedCSS insertText send focus blur'.split(' '));
  const attachGuest = (host, key, params, deliver) => {
    const flags = {};
    for (const part of params.webpreferences.split(',')) {
      const [name, value = 'true'] = part.split('=').map(text => text.trim());
      if (name) flags[name] = { true: true, yes: true, 1: true, false: false, no: false, 0: false }[value] ?? value;
    }
    const preferences = { ...safe, ...flags, nodeIntegration: params.nodeintegration, disablePopups: !params.allowpopups };
    if (params.partition) preferences.partition = params.partition;
    if (params.preload) preferences.preload = params.preload;
    if (params.disablewebsecurity) preferences.webSecurity = false;
    const event = eventOf();
    host.emit('will-attach-webview', event, preferences, params);
    if (event.defaultPrevented || host.isDestroyed()) return;
    const ignored = (name, text) => { if (!warned.has('webview:' + name)) { warned.add('webview:' + name); console.warn(`omapp: webPreferences.${name} of a <webview> ${text}`); } };
    for (const name in safe) if (preferences[name] !== undefined && preferences[name] !== safe[name]) ignored(name, `is ignored. Its pages always run with ${name}: ${safe[name]}`);
    let { preload } = preferences;
    if (preload != null && !/^app:\/\/\/script-\d+\.js$/.test(preload)) {
      ignored('preload', `${preload} does not run, because it is not in the bundle. Import it with a ?guest query`);
      preload = undefined;
    }
    const guest = new WebContents({ host, partition: preferences.partition || undefined, preload, javascript: preferences.javascript !== false, devTools: preferences.devTools !== false, disablePopups: preferences.disablePopups, userAgent: params.useragent, additionalArguments: preferences.additionalArguments?.map(String) });
    const tags = guests.get(host);
    tags.set(key, guest);
    const tell = (type, fields = {}, attached) => {
      if (tags.get(key) === guest && !host.isDestroyed()) deliver(key, { type, fields, ...(attached && { contents: guest.id }), page: { url: guest.getURL(), title: guest.getTitle(), loading: guest.isLoading(), back: guest.navigationHistory.canGoBack(), forward: guest.navigationHistory.canGoForward() } });
    };
    for (const [name, fields] of Object.entries(guestEvents)) guest.on(name, (event, ...args) => tell(name === 'ipc-message-host' ? 'ipc-message' : name, Object.fromEntries(fields.map((field, i) => [field, args[i]]))));
    guest.on('console-message', ({ level, message, lineNumber, sourceId }) => tell('console-message', { level: ['debug', 'info', 'warning', 'error'].indexOf(level), message, line: lineNumber, sourceId }));
    guest.once('destroyed', () => { if (tags.get(key) === guest) tags.delete(key); });
    created(guest);
    host.emit('did-attach-webview', eventOf(), guest);
    if (guest.isDestroyed()) return;
    tell('did-attach', {}, true);
    if (params.src) guest.loadURL(params.src).catch(() => {});
  };
  // Runs a call of an element. `reply` is the id of an answer that the page waits for, and without it the value returns.
  const guestCall = (host, [key, method, args, reply], deliver) => {
    if (!guests.has(host)) guests.set(host, new Map());
    const tags = guests.get(host), guest = tags.get(key);
    if (method === 'attach') return void (guest || attachGuest(host, key, args[0], deliver));
    if (method === 'detach') { tags.delete(key); return void guest?.close(); }
    const run = () => {
      if (!guest) throw new Error('The web contents of the <webview> are destroyed');
      if (method === 'goBack' || method === 'goForward') return guest.navigationHistory[method]();
      if (!guestMethods.has(method)) throw new Error(`Unknown <webview> method: ${method}`);
      return guest[method](...args);
    };
    const failed = error => ({ name: error?.name, message: String(error?.message ?? error), code: error?.code, errno: error?.errno, url: error?.url });
    if (reply === undefined) try { return { value: run() }; } catch (error) { return { error: failed(error).message }; }
    new Promise(resolve => resolve(run())).then(value => method === 'capturePage' ? { ...value.getSize(), png: value.toPNG().toBase64() } : value)
      .then(value => deliver(key, { reply, value: value ?? null }), error => deliver(key, { reply, error: failed(error) }));
  };
  const closeGuests = host => { const tags = guests.get(host); guests.delete(host); for (const guest of tags?.values() ?? []) { guest.close(); } };
  const poll = () => {
    if (!contents.size) return;
    each(call('browser.poll'), ({ view, event }) => {
      if (event.type === 'evaluation') {
        const request = pending.get(event.id);
        if (!request || request.view !== view) return;
        pending.delete(event.id);
        if (event.error) request.reject(failure(event.error)); else request.resolve(event.value);
      } else contents.get(view)?._event(event);
    });
  };
  const sessions = new Map(), agents = new Map(), warned = new Set(), requestListeners = new Map(), requestEvents = ['onBeforeRequest', 'onBeforeSendHeaders', 'onHeadersReceived'];
  // A handler that does nothing must not look like a safety check that works.
  const unapplied = (name, value) => { if (value != null && !warned.has(name)) { warned.add(name); console.warn(`omapp: session.${name}() has no effect`); } };
  // The permission handlers of each session. Without a handler, everything is granted, as in Electron.
  const permissions = {
    request: new WeakMap(), check: new WeakMap(),
    has: (session, kind) => permissions[kind].has(session),
    set(session, kind, handler) {
      if (handler != null && typeof handler !== 'function') throw new TypeError('Expected a handler function');
      if (handler) permissions[kind].set(session, handler); else permissions[kind].delete(session);
      if (session === sessions.get('persist:default')) call('app.permissions', permissions.has(session, 'request') || permissions.has(session, 'check'));
    },
    ask(kind, contents, permission, details, answer) {
      const handler = permissions[kind].get(contents.session);
      if (!handler) return answer(true);
      let asked = true;
      const reply = granted => { if (asked) { asked = false; answer(granted === true); } };
      // A handler that throws grants nothing.
      try { if (kind === 'check') reply(handler(contents, permission, details.securityOrigin, details)); else handler(contents, permission, reply, details); }
      catch (error) { reply(false); throw error; }
    },
  };
  class Session extends EventEmitter {
    #partition;
    constructor(partition) {
      super();
      this.#partition = partition;
      this.cookies = Object.assign(new EventEmitter(), {
        get: (filter = {}) => this.#data('cookies.get', { filter }, []),
        set: details => this.#contents()._request('cookies.set', { details }),
        remove: (url, name) => this.#data('cookies.remove', { filter: { url: String(url), name: String(name) } }),
        flushStore: () => __platformName === 'darwin' ? this.#data('cookies.flush', {}) : Promise.resolve(),
      });
      // Only the default session reaches the requests of BrowserWindow pages, and only these three events change them.
      const watch = name => (...args) => {
        const [filter, listener] = args.length > 1 ? args : [null, args[0]];
        if (listener != null && typeof listener !== 'function') throw new TypeError('Expected a listener function');
        if (partition !== 'persist:default' || !requestEvents.includes(name)) return unapplied(`webRequest.${name}`, listener);
        if (listener && !warned.has('webRequest')) { warned.add('webRequest'); console.warn('omapp: session.webRequest sees the requests of BrowserWindow pages, not of WebContentsView pages'); }
        call('webRequest', 'set', name, listener ? { urls: [...filter?.urls ?? []], excludeUrls: [...filter?.excludeUrls ?? []], types: filter?.types ? [...filter.types] : null } : null);
        if (listener) requestListeners.set(name, listener); else requestListeners.delete(name);
      };
      this.webRequest = Object.fromEntries(['onBeforeRequest', 'onBeforeSendHeaders', 'onSendHeaders', 'onHeadersReceived', 'onResponseStarted', 'onBeforeRedirect', 'onCompleted', 'onErrorOccurred'].map(name => [name, watch(name)]));
      this.serviceWorkers = new EventEmitter();
      this.protocol = globalThis.__omapp?.protocol;
    }
    // On macOS the data store works without a view, and only the network process of WebKit starts. Elsewhere a
    // hidden web view holds it, so a partition in memory, which has no data before its first view, starts none.
    #contents() { return this.#live() ?? partitions.set(this.#partition, new WebContents({ partition: this.#partition, store: true })).get(this.#partition); }
    #live() { if (partitions.has(this.#partition)) return partitions.get(this.#partition); for (const item of contents.values()) if (item.session === this) return item; }
    #data(operation, arguments_, empty = null) { return this.#live() || __platformAvailable('session.clearStorageData') || this.isPersistent() ? this.#contents()._request(operation, arguments_) : Promise.resolve(empty); }
    get storagePath() { return null; }
    get availableSpellCheckerLanguages() { return []; }
    clearStorageData({ storages } = {}) { return this.#data('clearStorage', { storages }); }
    clearCache() { return this.#data('clearStorage', { cache: true }); }
    clearAuthCache() { return Promise.resolve(); }
    clearHostResolverCache() { return Promise.resolve(); }
    flushStorageData() {}
    setPermissionRequestHandler(handler) { permissions.set(this, 'request', handler); }
    setPermissionCheckHandler(handler) { permissions.set(this, 'check', handler); }
    setDisplayMediaRequestHandler(handler) { unapplied('setDisplayMediaRequestHandler', handler); }
    setDevicePermissionHandler(handler) { unapplied('setDevicePermissionHandler', handler); }
    setCertificateVerifyProc(handler) { unapplied('setCertificateVerifyProc', handler); }
    setUserAgent(agent) { agents.set(this.#partition, String(agent)); if (this.#partition === 'persist:default') call('web.userAgent', null, String(agent)); }
    getUserAgent() { return agents.get(this.#partition) ?? call('web.userAgent'); }
    setDownloadPath(path) { unapplied('setDownloadPath', path); }
    setSpellCheckerEnabled() {}
    isSpellCheckerEnabled() { return false; }
    setSpellCheckerLanguages() {}
    getSpellCheckerLanguages() { return []; }
    setProxy(config) { unapplied('setProxy', config); return Promise.resolve(); }
    resolveProxy() { return Promise.resolve('DIRECT'); }
    closeAllConnections() { return Promise.resolve(); }
    fetch(input, init) { return globalThis.__omapp.net.fetch(input, init); }
    getStoragePath() { return null; }
    isPersistent() { return this.#partition.startsWith('persist:'); }
    get spellCheckerEnabled() { return this.isSpellCheckerEnabled(); }
    set spellCheckerEnabled(enabled) { this.setSpellCheckerEnabled(enabled); }
    addWordToSpellCheckerDictionary() { return false; }
    removeWordFromSpellCheckerDictionary() { return false; }
    listWordsInSpellCheckerDictionary() { return Promise.resolve([]); }
    setSpellCheckerDictionaryDownloadURL() {}
    clearData(options) { return this.clearStorageData(options); }
    clearCodeCaches() { return Promise.resolve(); }
    clearSharedDictionaryCache() { return Promise.resolve(); }
    clearSharedDictionaryCacheForIsolationKey() { return Promise.resolve(); }
    getSharedDictionaryInfo() { return Promise.resolve([]); }
    getSharedDictionaryUsageInfo() { return Promise.resolve([]); }
    getCacheSize() { return Promise.resolve(0); }
    forceReloadProxyConfig() { return Promise.resolve(); }
    resolveHost(host, options) { return globalThis.__omapp.net.resolveHost(host, options); }
    getBlobData() { return Promise.reject(new Error('session.getBlobData() is not supported')); }
    downloadURL(url) { hooks.download(this, String(url)); }
    setSSLConfig(config) { unapplied('setSSLConfig', config); }
    // These do nothing: they tune the network stack of Chromium, which the web views don't have.
    preconnect() {} enableNetworkEmulation() {} disableNetworkEmulation() {} allowNTLMCredentialsForDomains() {} setCodeCachePath() {} setBluetoothPairingHandler() {} setUSBProtectedClassesHandler() {} registerLocalAIHandler() {} createInterruptedDownload() {}
    // Extensions and session preload scripts would change what pages run, so they fail and are not silently dropped.
    get extensions() { return this.#extensions ??= Object.assign(new EventEmitter(), { loadExtension: () => Promise.reject(new Error('Extensions are not supported')), getExtension: () => null, getAllExtensions: () => [], removeExtension() {} }); }
    #extensions;
    getPreloadScripts() { return []; }
    registerPreloadScript() { throw unsupportedPreloads(); }
    unregisterPreloadScript() {}
    getPreloads() { warnPreloads[0](); return []; }
    setPreloads(preloads) { warnPreloads[1](); if (!Array.isArray(preloads)) throw new TypeError('Expected an array of preload paths'); if (preloads.length) throw unsupportedPreloads(); }
    get netLog() { return this.#netLog ??= { currentlyLogging: false, startLogging: () => Promise.reject(new Error('netLog is not supported')), stopLogging: () => Promise.resolve() }; }
    #netLog;
  }
  const unsupportedPreloads = () => new Error('Session preload scripts are not supported. Use webPreferences.preload or a <script type="preload">');
  const warnPreloads = [deprecate('session.getPreloads', 'session.getPreloadScripts'), deprecate('session.setPreloads', 'session.registerPreloadScript')];
  const hooks = { download() {} };
  const session = {
    fromPartition(partition) {
      if (typeof partition !== 'string') throw new TypeError('Expected partition name');
      partition ||= 'persist:default';
      if (!sessions.has(partition)) { sessions.set(partition, new Session(partition)); sessionCreated(sessions.get(partition)); }
      return sessions.get(partition);
    },
    get defaultSession() { return this.fromPartition('persist:default'); },
    fromPath() { throw new Error('session.fromPath() is not supported. Use session.fromPartition()'); },
  };
  // Linux webviews need GTK pumping from poll; other platforms wake the loop on events.
  // Each request waits for its answer, so a listener that throws or never calls back stops only its own request.
  const webRequest = (id, { event, details }, contents) => {
    const listener = requestListeners.get(event), page = contents(details.window), answer = response => call('webRequest', 'answer', id, response ?? {});
    if (!listener) return answer({});
    delete details.window;
    Object.assign(details, { webContentsId: page?.id, webContents: page ?? undefined, frame: page?.mainFrame ?? null });
    listener(details, answer);
  };
  return { Contents, View, WebContentsView, askPermission: permissions.ask, guestCall, closeGuests, session, safe, poll, hooks, webRequest, reserve: () => call('browser.reserve'), all: () => { const hidden = new Set(partitions.values()); return [...contents.values()].filter(item => !hidden.has(item)); },
    focused(window) {
      if (__platformName !== 'darwin' || !window) return;
      for (const page of contents.values()) {
        if (page.hostWebContents === window.webContents && page.isFocused()) return page;
        const state = layouts.get(owners.get(page));
        if (state?.window === window && state.shown && page.isFocused()) return page;
      }
    },
    contentView(window, options) {
      const view = new View(), state = layouts.get(view);
      state.root = state.window = window;
      state.bounds.width = options.width ?? 800;
      state.bounds.height = options.height ?? 600;
      return view;
    },
    replaceContentView(window, old, view) {
      const state = layouts.get(view), previous = layouts.get(old);
      if (!state || state.parent || state.root) throw new TypeError('Expected a View with no parent');
      previous.root = null;
      sync(old);
      state.root = window;
      state.bounds = { ...previous.bounds };
      sync(view, true);
    },
  };
};

globalThis.__omappNativeShell = (call, EventEmitter, preload = false, nativeImage, each = (events, handle) => events.forEach(handle)) => {
  const native = (op, args = null) => call('native.' + op, args);
  const shortcuts = new Map(), notifications = new Map(), trays = new Map();
  const eventOf = () => ({ defaultPrevented: false, preventDefault() { this.defaultPrevented = true; } });
  // Native code takes a path or the data URL of a nativeImage.
  const icon = image => image == null ? '' : typeof image.toDataURL !== 'function' ? String(image) : image.isEmpty() ? '' : image.toDataURL().replace(';base64', image.isTemplateImage() ? ';template;base64' : ';base64');
  let nextNativeID = 0, menuActive = false, menuReady = false, applicationMenu, observeTheme = false, observePower = false, observeApp = false, nativeApp, focused = () => null, menuKeysChanged = () => {};
  const bindApp = (app, identifier, focusedWindow = focused, keysChanged = menuKeysChanged) => {
    nativeApp = app;
    focused = focusedWindow;
    menuKeysChanged = keysChanged;
    let ownsInstance = false, badge = '', badgeCount = 0, secureInput = false, dockMenu = null;
    app.requestSingleInstanceLock = (additionalData = null) => {
      ownsInstance = !__platformAvailable('app.requestSingleInstanceLock') || native('app.singleInstance', { id: String(identifier), argv: process.argv, cwd: process.cwd(), dir: app.getPath('userData'), data: additionalData });
      observeApp ||= __platformAvailable('app.requestSingleInstanceLock'); return ownsInstance;
    };
    app.hasSingleInstanceLock = () => ownsInstance;
    app.releaseSingleInstanceLock = () => { if (__platformAvailable('app.releaseSingleInstanceLock')) native('app.releaseInstance'); ownsInstance = false; };
    // On Windows, only a built app registers itself, not the runtime of `omapp run`.
    const protocol = (available, action, scheme) => available && (__platformName !== 'win32' || app.isPackaged) && native('app.protocolClient', { action, scheme: String(scheme) });
    app.setAsDefaultProtocolClient = scheme => protocol(__platformAvailable('app.setAsDefaultProtocolClient'), 'set', scheme);
    app.isDefaultProtocolClient = scheme => protocol(__platformAvailable('app.isDefaultProtocolClient'), 'is', scheme);
    app.removeAsDefaultProtocolClient = scheme => protocol(__platformAvailable('app.removeAsDefaultProtocolClient'), 'remove', scheme);
    Object.defineProperty(app, 'userAgentFallback', { enumerable: true, configurable: true, get: () => call('web.userAgent'), set: agent => { call('web.userAgent', null, String(agent)); } });
    app.showAboutPanel = () => { if (__platformAvailable('app.showAboutPanel')) native('app.about'); };
    app.setAboutPanelOptions = options => { if (__platformAvailable('app.setAboutPanelOptions')) native('app.about', { ...options }); };
    app.getLoginItemSettings = () => __platformAvailable('app.getLoginItemSettings') ? native('app.loginItem') : { openAtLogin: false };
    app.setLoginItemSettings = settings => { if (__platformAvailable('app.setLoginItemSettings')) native('app.loginItem', !!settings?.openAtLogin); };
    Object.defineProperty(app, 'applicationMenu', { enumerable: true, get: () => Menu.getApplicationMenu(), set: menu => Menu.setApplicationMenu(menu) });
    if (__platformPresent('app.setBadgeCount')) {
      app.setBadgeCount = count => {
        if (count !== undefined && (!Number.isInteger(count) || count < 0)) throw new TypeError('Expected a nonnegative badge count');
        if (!__platformAvailable('app.setBadgeCount')) return false;
        native('app.badge', badge = String(count === undefined ? '•' : count || ''));
        badgeCount = count ?? 0;
        return true;
      };
      app.getBadgeCount = () => badgeCount;
      app.isEmojiPanelSupported = () => __platformAvailable('app.isEmojiPanelSupported');
      Object.defineProperty(app, 'badgeCount', { enumerable: true, get: app.getBadgeCount, set: app.setBadgeCount });
    }
    if (__platformAvailable('app.showEmojiPanel')) Object.assign(app, { isEmojiPanelSupported: () => true, showEmojiPanel: () => { native('app.emojiPanel'); } });
    if (__platformAvailable('app.addRecentDocument')) Object.assign(app, { addRecentDocument: path => { native('app.recentDocument', String(path)); }, clearRecentDocuments: () => { native('app.recentDocument'); } });
    // Jump lists and shortcut links need COM objects that omapp leaves out.
    if (__platformName === 'win32') Object.assign(app, { setUserTasks: () => false, setJumpList: () => 'error', getJumpListSettings: () => ({ minItems: 0, removedItems: [] }) });
    if (!__platformAvailable('app.dock')) return;
    const setBadge = text => { native('app.badge', badge = String(text)); };
    const bundle = () => /^(.*?\.app)\/Contents\/MacOS\//.exec(process.execPath ?? '')?.[1];
    Object.assign(app, {
      isInApplicationsFolder: () => [`/Applications/`, `${process.env.HOME}/Applications/`].some(folder => bundle()?.startsWith(folder) ?? false),
      // Moving the bundle can lose data of the app, so it is not done silently.
      moveToApplicationsFolder() { throw new Error('app.moveToApplicationsFolder() is not supported. Move the app with the installer'); },
      setSecureKeyboardEntryEnabled: enabled => { if (!!enabled !== secureInput) native('app.secureInput', secureInput = !!enabled); },
      isSecureKeyboardEntryEnabled: () => secureInput,
      getRecentDocuments: () => native('app.recentDocuments'),
      // Handoff needs an app with the right entitlements, so these do nothing.
      setUserActivity() {}, getCurrentActivityType: () => '', invalidateCurrentActivity() {}, resignCurrentActivity() {}, updateCurrentActivity() {},
      hide: () => native('app.hidden', true),
      show: () => native('app.hidden', false),
      isHidden: () => native('app.state').hidden,
      isActive: () => native('app.state').active,
      setActivationPolicy: policy => native('app.activationPolicy', policy),
      dock: Object.freeze({
        bounce: (type = 'informational') => native('app.attention', type),
        cancelBounce: id => native('app.cancelAttention', id),
        downloadFinished: path => native('app.downloadFinished', String(path)),
        setBadge, getBadge: () => badge,
        hide: () => { native('app.activationPolicy', 'accessory'); },
        show: async () => { native('app.activationPolicy', 'regular'); },
        isVisible: () => native('app.activationPolicy') === 'regular',
        setIcon: image => native('app.icon', icon(image)),
        setMenu: menu => { if (!(menu instanceof Menu)) throw new TypeError('Expected a Menu'); dockItems = new Map(); native('app.dockMenu', serialize(menu, dockItems)); dockMenu = menu; },
        getMenu: () => dockMenu,
      }),
    });
  };
  const pasteboard = { text: 'public.utf8-plain-text', html: 'public.html', rtf: 'public.rtf', image: 'public.png' };
  const formats = { 'public.utf8-plain-text': 'text/plain', 'public.html': 'text/html', 'public.rtf': 'text/rtf', 'public.png': 'image/png', 'public.tiff': 'image/png', 'public.file-url': 'text/uri-list' };
  const clip = __platformAvailable('clipboard.readText');
  const read = (operation, type) => Buffer.from(clip ? native(operation, type) : '', 'base64');
  const write = (operation, data) => {
    if (!clip) return;
    const items = {};
    for (const key in pasteboard) if (data?.[key] != null) items[pasteboard[key]] = (key === 'image' ? data.image.toPNG() : Buffer.from(String(data[key]))).toString('base64');
    native(operation, items);
  };
  const clipboard = {
    // `selection` is the primary selection of Linux: the last selected text, which a middle click pastes.
    readText: type => type === 'selection' && __platformAvailable('clipboard.selection') ? native('clipboard.primary') : clip ? native('clipboard.readText') : '',
    writeText: (text, type) => type === 'selection' && __platformAvailable('clipboard.selection') ? native('clipboard.primary', String(text)) : write('clipboard.write', { text }),
    readHTML: () => clip ? native('clipboard.readHTML') : '', writeHTML: html => write('clipboard.write', { html }),
    readRTF: () => read('clipboard.read', 'public.rtf').toString(), writeRTF: rtf => write('clipboard.write', { rtf }),
    readImage() { const png = read('clipboard.read', 'public.png'); return nativeImage.createFromBuffer(png.length ? png : read('clipboard.read', 'public.tiff')); },
    writeImage: image => write('clipboard.write', { image }),
    readBuffer: format => read('clipboard.read', String(format)),
    writeBuffer: (format, buffer) => { if (clip) native('clipboard.write', { [format]: Buffer.from(buffer).toString('base64') }); },
    // Linux lists every MIME type, as Electron does there.
    availableFormats: () => clip ? [...new Set(native('clipboard.formats').map(type => formats[type] ?? (process.platform === 'linux' && type.includes('/') && type)).filter(Boolean))] : [],
    has: format => clip && (native('clipboard.formats').includes(format) || clipboard.availableFormats().includes(format)),
    clear: () => { if (clip) native('clipboard.clear'); },
    write(data) {
      if (!Array.isArray(data)) return write('clipboard.write', data);
      return (async () => {
        if (data.length !== 1) throw new TypeError('Expected one ClipboardItem');
        const [item] = data, values = {};
        for (const type of item.types) {
          const key = Object.keys(pasteboard).find(key => formats[pasteboard[key]] === type);
          if (!key) throw new TypeError('Unsupported clipboard type: ' + type);
          const blob = await item.getType(type);
          if (key === 'image') {
            values.image = nativeImage.createFromBuffer(Buffer.from(await blob.arrayBuffer()));
            if (values.image.isEmpty()) throw new TypeError('Invalid clipboard image');
          } else values[key] = await blob.text();
        }
        write('clipboard.write', values);
      })();
    },
    read: format => read('clipboard.read', String(format)).toString(),
  };
  const shell = {
    async openExternal(url) { if (__platformAvailable('shell.openExternal') && !(process.platform === 'linux' ? await later('shell.openExternal', { url: String(url) }) : native('shell.openExternal', String(url)))) throw new Error('Could not open URL'); },
    async openPath(path) { return (process.platform === 'linux' ? await later('shell.openPath', { path: String(path) }) : native('shell.openPath', String(path))) ? '' : 'Could not open path'; },
    showItemInFolder: path => native('shell.showItemInFolder', String(path)),
    async trashItem(path) { native(__platformOperation('shell.trashItem'), String(path)); },
    beep() { if (__platformAvailable('shell.beep')) native('shell.beep'); },
    ...__platformName === 'win32' && { writeShortcutLink: () => false, readShortcutLink() { throw new Error('shell.readShortcutLink() is not supported'); } },
  };
  if (preload) return { clipboard, shell };
  // Linux gives the window to the portal, which keeps the dialog above it. On macOS a message box is a sheet of a visible window.
  const parent = win => {
    if (process.platform === 'linux' && win?.id) return { window: win.id };
    // A window without a native handle gets a free box.
    if (process.platform === 'darwin' && win?.isVisible?.()) try { return { window: Number(win.getNativeWindowHandle().readBigUInt64LE()) }; } catch {}
  };
  const options = args => args.length > 1 ? { ...args[1], ...parent(args[0]) } : args[0] ?? {};
  const replies = new Map();
  let nextReply = 0;
  const later = (op, value) => new Promise(resolve => {
    const id = ++nextReply;
    replies.set(id, resolve);
    try { native(op, { ...value, async: id }); } catch (error) { replies.delete(id); throw error; }
  });
  // As in Electron, the default cancel button is the first one named Cancel or No.
  const canceled = ({ cancelId, buttons = [] }) => cancelId ?? Math.max(0, buttons.findIndex(label => /^(cancel|no)$/i.test(label)));
  // Not frozen, as in Electron, where tests replace its functions.
  const dialog = {
    showOpenDialog: async (...args) => later(__platformOperation('dialog.showOpenDialog'), options(args)),
    showOpenDialogSync: (...args) => { const result = native(__platformOperation('dialog.showOpenDialogSync'), options(args)); return result.canceled ? undefined : result.filePaths; },
    showSaveDialog: async (...args) => later(__platformOperation('dialog.showSaveDialog'), options(args)),
    showSaveDialogSync: (...args) => { const result = native(__platformOperation('dialog.showSaveDialogSync'), options(args)); return result.canceled ? undefined : result.filePath; },
    showMessageBox: async (...args) => __platformAvailable('dialog.showMessageBox') ? later('dialog.message', options(args)) : { response: canceled(options(args)), checkboxChecked: !!options(args).checkboxChecked },
    showMessageBoxSync: (...args) => __platformAvailable('dialog.showMessageBoxSync') ? native('dialog.message', options(args)).response : canceled(options(args)),
    showCertificateTrustDialog: async () => { throw new Error('dialog.showCertificateTrustDialog() is not supported'); },
    showErrorBox: (title, content) => __platformAvailable('dialog.showErrorBox') ? native('dialog.message', { message: String(title), detail: String(content), type: 'error' }) : console.error(`${title}\n${content}`),
  };
  const nativeTheme = new EventEmitter();
  let themeSource = 'system';
  const theme = () => {
    if (__platformAvailable('nativeTheme.shouldUseDarkColors')) try { return native('theme.get'); } catch {}
    return { themeSource, shouldUseDarkColors: themeSource === 'dark', shouldUseHighContrastColors: false, shouldUseDarkColorsForSystemIntegratedUI: themeSource === 'dark', shouldUseInvertedColorScheme: false, inForcedColorsMode: false, prefersReducedTransparency: false, shouldDifferentiateWithoutColor: false };
  };
  for (const method of ['on', 'addListener', 'prependListener', 'prependOnceListener']) nativeTheme[method] = function (...args) { theme(); observeTheme = __platformAvailable('nativeTheme.themeSource'); return EventEmitter.prototype[method].apply(this, args); };
  for (const name of ['shouldUseDarkColors', 'shouldUseHighContrastColors', 'shouldUseDarkColorsForSystemIntegratedUI', 'shouldUseInvertedColorScheme', 'inForcedColorsMode', 'prefersReducedTransparency', 'shouldDifferentiateWithoutColor']) {
    Object.defineProperty(nativeTheme, name, { enumerable: true, get: () => theme()[name] });
  }
  Object.defineProperty(nativeTheme, 'themeSource', {
    enumerable: true, get: () => theme().themeSource, set: value => {
      if (!['system', 'light', 'dark'].includes(value)) throw new TypeError('Invalid theme source');
      if (__platformAvailable('nativeTheme.themeSource')) try { native('theme.set', value); return; } catch {}
      themeSource = value;
    },
  });
  const secureStorage = async (op, data = '') => {
    if (__platformName !== 'darwin') return native(op, data);
    const reply = await later('safeStorage.async', { op, data });
    if (reply.error) throw new Error(reply.error);
    return reply.value;
  };
  const encryptedText = bytes => {
    if (!ArrayBuffer.isView(bytes)) throw new TypeError('Expected encrypted bytes');
    return Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength).toString('base64');
  };
  const safeStorage = {
    isEncryptionAvailable: () => __platformAvailable('safeStorage.isEncryptionAvailable') && native('safeStorage.available'),
    isAsyncEncryptionAvailable: async () => __platformName === 'darwin' ? secureStorage('safeStorage.available') : safeStorage.isEncryptionAvailable(),
    encryptStringAsync: async value => Buffer.from(await secureStorage('safeStorage.encrypt', String(value)), 'base64'),
    decryptStringAsync: async bytes => ({ shouldReEncrypt: false, result: await secureStorage('safeStorage.decrypt', encryptedText(bytes)) }),
    setUsePlainTextEncryption() {},
    getSelectedStorageBackend: () => 'unknown',
    encryptString: value => Buffer.from(native('safeStorage.encrypt', String(value)), 'base64'),
    decryptString: bytes => native('safeStorage.decrypt', encryptedText(bytes)),
  };
  class Notification extends EventEmitter {
    #id;
    static isSupported() { return __platformAvailable('Notification.isSupported'); }
    // Only the shown notifications of this run.
    static getHistory() { return Promise.resolve([...notifications.values()]); }
    static remove(id) { for (const item of [id].flat()) notifications.get(item)?.close(); }
    static removeAll() { for (const item of [...notifications.values()]) item.close(); }
    static removeGroup(groupId) { for (const item of [...notifications.values()]) if (item.groupId === groupId) item.close(); }
    constructor(options = {}) { super(); this.options = { ...options }; this.#id = String(options.id ?? globalThis.crypto.randomUUID()); }
    get id() { return this.#id; }
    show() {
      try { native('notification.show', { ...this.options, id: this.#id }); notifications.set(this.#id, this); }
      catch (error) { setTimeout(() => this.emit('failed', eventOf(), error.message), 0); }
    }
    // A notification that the system closed is out of the list, so it closes and emits 'close' only once.
    close() { if (notifications.get(this.#id) === this) { native('notification.close', this.#id); notifications.delete(this.#id); this.emit('close', eventOf()); } }
    static {
      const defaults = { title: '', subtitle: '', body: '', silent: false, replyPlaceholder: '', sound: '', urgency: '', timeoutType: '', hasReply: false, actions: [], closeButtonText: '', toastXml: '', groupId: '', groupTitle: '' };
      for (const [name, value] of Object.entries(defaults)) Object.defineProperty(this.prototype, name, { get() { return this.options[name] ?? value; }, set(next) { this.options[name] = next; }, configurable: true });
    }
  }
  const roles = { undo: ['Undo', 'CommandOrControl+Z'], redo: ['Redo', 'Shift+CommandOrControl+Z'], cut: ['Cut', 'CommandOrControl+X'], copy: ['Copy', 'CommandOrControl+C'], paste: ['Paste', 'CommandOrControl+V'], pasteandmatchstyle: ['Paste and Match Style', 'Shift+Option+CommandOrControl+V'], delete: ['Delete'], selectall: ['Select All', 'CommandOrControl+A'],
    reload: ['Reload', 'CommandOrControl+R'], forcereload: ['Force Reload', 'Shift+CommandOrControl+R'], toggledevtools: ['Toggle Developer Tools', 'Alt+CommandOrControl+I'], resetzoom: ['Actual Size', 'CommandOrControl+0'], zoomin: ['Zoom In', 'CommandOrControl+Plus'], zoomout: ['Zoom Out', 'CommandOrControl+-'], togglespellchecker: ['Check Spelling While Typing'], togglefullscreen: ['Toggle Full Screen', 'Control+Command+F'],
    window: ['Window'], minimize: ['Minimize', 'CommandOrControl+M'], close: ['Close Window', 'CommandOrControl+W'], help: ['Help'], about: [name => 'About ' + name], services: ['Services'], hide: [name => 'Hide ' + name, 'Command+H'], hideothers: ['Hide Others', 'Command+Alt+H'], unhide: ['Show All'], quit: [name => 'Quit ' + name, 'Command+Q'],
    startspeaking: ['Start Speaking'], stopspeaking: ['Stop Speaking'], zoom: ['Zoom'], front: ['Bring All to Front'], appmenu: [name => name], filemenu: ['File'], editmenu: ['Edit'], viewmenu: ['View'], windowmenu: ['Window'], sharemenu: ['Share'], recentdocuments: ['Open Recent'], clearrecentdocuments: ['Clear Menu'],
    toggletabbar: ['Show Tab Bar'], selectnexttab: ['Select Next Tab'], selectprevioustab: ['Select Previous Tab'], showalltabs: ['Show All Tabs'], mergeallwindows: ['Merge All Windows'], movetabtonewwindow: ['Move Tab to New Window'], showsubstitutions: ['Show Substitutions'], togglesmartquotes: ['Smart Quotes'], togglesmartdashes: ['Smart Dashes'], toggletextreplacement: ['Text Replacement'] };
  // The keys of Electron on Windows and Linux.
  if (__platformName !== 'darwin') Object.assign(roles, { redo: ['Redo', __platformName === 'win32' ? 'Control+Y' : 'Shift+CommandOrControl+Z'], pasteandmatchstyle: ['Paste and Match Style', 'Shift+CommandOrControl+V'], toggledevtools: ['Toggle Developer Tools', 'Control+Shift+I'], togglefullscreen: ['Toggle Full Screen', 'F11'], hide: [roles.hide[0]], hideothers: ['Hide Others'], quit: __platformName === 'win32' ? ['Exit'] : ['Quit', 'CommandOrControl+Q'] });
  const separator = { type: 'separator' };
  const submenus = {
    appmenu: () => [{ role: 'about' }, separator, { role: 'services' }, separator, { role: 'hide' }, { role: 'hideOthers' }, { role: 'unhide' }, separator, { role: 'quit' }],
    filemenu: () => [{ role: 'close' }],
    editmenu: () => [{ role: 'undo' }, { role: 'redo' }, separator, { role: 'cut' }, { role: 'copy' }, { role: 'paste' }, { role: 'pasteAndMatchStyle' }, { role: 'delete' }, { role: 'selectAll' }, separator, { label: 'Speech', submenu: [{ role: 'startSpeaking' }, { role: 'stopSpeaking' }] }],
    viewmenu: () => [{ role: 'reload' }, { role: 'forceReload' }, separator, { role: 'resetZoom' }, { role: 'zoomIn' }, { role: 'zoomOut' }, separator, { role: 'togglefullscreen' }],
    windowmenu: () => [{ role: 'minimize' }, { role: 'zoom' }, separator, { role: 'front' }],
    recentdocuments: () => [{ role: 'clearRecentDocuments' }],
  };
  class MenuItem {
    constructor(options = {}) {
      const role = typeof options.role === 'string' ? options.role : undefined, key = role?.toLowerCase(), defaults = roles[key] ?? [], label = defaults[0];
      let submenu = options.submenu instanceof Menu ? options.submenu : Array.isArray(options.submenu) ? Menu.buildFromTemplate(options.submenu) : submenus[key] ? Menu.buildFromTemplate(submenus[key]()) : undefined;
      Object.assign(this, { commandId: ++nextCommand, userAccelerator: null, acceleratorWorksWhenHidden: options.acceleratorWorksWhenHidden ?? true, accessibilityLabel: options.accessibilityLabel ?? '', badge: options.badge, sharingItem: options.sharingItem, groupId: options.groupId, id: options.id, label: options.label ?? (typeof label === 'function' ? label(nativeApp?.getName() ?? '') : label ?? ''), sublabel: options.sublabel ?? '', toolTip: options.toolTip ?? '', role, type: options.type ?? (submenu ? 'submenu' : 'normal'), accelerator: options.accelerator ?? defaults[1], icon: options.icon, enabled: options.enabled ?? true, visible: options.visible ?? true, checked: options.checked ?? false, submenu, registerAccelerator: options.registerAccelerator ?? true, menu: null });
      const action = options.click;
      for (const key in options) if (!(key in this) && key !== 'click') this[key] = options[key];
      this.click = (event = {}, window = focused(), contents = window?.webContents) => {
        if (this.type === 'checkbox') this.checked = !this.checked;
        if (this.type === 'radio') {
          const items = this.menu?.items ?? [this];
          let start = items.indexOf(this), end = start;
          while (start > 0 && items[start - 1].type === 'radio') start--;
          while (end + 1 < items.length && items[end + 1].type === 'radio') end++;
          for (let i = start; i <= end; i++) items[i].checked = items[i] === this;
        }
        if (key === 'reload' || key === 'forcereload') return contents?.reload();
        if (key === 'resetzoom' || key === 'zoomin' || key === 'zoomout') { if (contents) contents.zoomLevel = key === 'resetzoom' ? 0 : contents.zoomLevel + (key === 'zoomin' ? 0.5 : -0.5); return; }
        // macOS runs the other roles natively. Elsewhere, as in Electron, they act on the focused window.
        if (__platformName !== 'darwin' && key) {
          if (editRoles[key]) return contents?.[editRoles[key]]();
          if (key === 'togglefullscreen') return window?.setFullScreen(!window.isFullScreen());
          if (key === 'minimize') return window?.minimize();
          if (key === 'close') return window?.close();
          if (key === 'quit') return nativeApp?.quit();
        }
        if (!key && typeof action === 'function') action(this, window, event);
      };
    }
    getDefaultRoleAccelerator() { return roles[this.role?.toLowerCase()]?.[1]; }
  }
  let nextCommand = 0;
  const serialize = (menu, items) => menu.items.map(item => {
    item.menu = menu;
    items.set(++nextNativeID, item);
    return { label: String(item.label), type: String(item.type), ...(item.role ? { role: item.role.toLowerCase() } : {}), ...(item.accelerator && item.registerAccelerator !== false ? { accelerator: String(item.accelerator), acceleratorWorksWhenHidden: !!item.acceleratorWorksWhenHidden } : {}), ...(item.toolTip ? { toolTip: String(item.toolTip) } : {}), ...(item.accessibilityLabel ? { accessibilityLabel: String(item.accessibilityLabel) } : {}), ...(item.sublabel ? { sublabel: String(item.sublabel) } : {}), ...(item.icon ? { icon: icon(item.icon) } : {}), enabled: !!item.enabled, visible: !!item.visible, checked: !!item.checked, click: nextNativeID, ...(item.submenu ? { submenu: serialize(item.submenu, items) } : {}) };
  });
  class Menu extends EventEmitter {
    constructor() { super(); this.items = []; }
    static buildFromTemplate(template) {
      if (!Array.isArray(template)) throw new TypeError('Expected menu template');
      const order = (count, edges) => { const sorted = [], seen = new Set(), visit = i => { if (seen.has(i)) return; seen.add(i); edges[i]?.forEach(visit); sorted.push(i); }; for (let i = 0; i < count; i++) visit(i); return sorted; };
      const isSeparator = item => item.type === 'separator' && !item.before && !item.after && !item.beforeGroupContaining && !item.afterGroupContaining;
      const separators = template.filter(isSeparator), find = (id, skip) => groups.findIndex(group => group !== skip && group.some(item => item.id === id));
      let groups = [[]];
      for (const item of template) if (!isSeparator(item)) groups.at(-1).push(item); else if (groups.at(-1).length) groups.push([]);
      if (!groups.at(-1).length) groups.pop();
      merge: for (let i = 0; i < groups.length; i++) for (const item of groups[i]) for (const id of [...item.before ?? [], ...item.after ?? []]) {
        const j = find(id, groups[i]);
        if (j !== -1) { groups[j].push(...groups[i]); groups.splice(i, 1); i = -1; continue merge; }
      }
      groups = groups.map(group => {
        const edges = [], index = new Map(group.map((item, i) => [item.id, i]));
        group.forEach((item, i) => {
          for (const id of item.before ?? []) if (index.has(id)) (edges[index.get(id)] ??= []).push(i);
          for (const id of item.after ?? []) if (index.has(id)) (edges[i] ??= []).push(index.get(id));
        });
        return order(group.length, edges).map(i => group[i]);
      });
      const edges = [];
      groups.forEach((group, i) => {
        for (const item of group) {
          for (const id of item.beforeGroupContaining ?? []) { const j = find(id, group); if (j !== -1) return (edges[j] ??= []).push(i); }
          for (const id of item.afterGroupContaining ?? []) { const j = find(id, group); if (j !== -1) return (edges[i] ??= []).push(j); }
        }
      });
      const menu = new Menu();
      order(groups.length, edges).forEach((g, n) => { for (const item of n ? [separators.shift() ?? separator, ...groups[g]] : groups[g]) menu.append(item instanceof MenuItem ? item : new MenuItem(item)); });
      return menu;
    }
    static setApplicationMenu(menu) {
      if (menu != null && !(menu instanceof Menu)) throw new TypeError('Expected a Menu');
      if (__platformAvailable('Menu.setApplicationMenu') && (menuReady || nativeApp?.isReady())) { applicationItems = new Map(); native('menu.set', menu ? serialize(menu, applicationItems) : null); menuReady = true; }
      applicationMenu = menu ?? null;
      menuActive = menuReady && [...applicationItems.values()].some(item => !item.submenu && item.type !== 'separator' && (!item.role || /^((force)?reload|resetzoom|zoomin|zoomout)$/i.test(item.role)));
      if (!__platformAvailable('Menu.setApplicationMenu')) menuKeysChanged();
    }
    static getApplicationMenu() { return applicationMenu ?? null; }
    append(item) { this.insert(this.items.length, item); }
    insert(position, item) { if (!(item instanceof MenuItem)) throw new TypeError('Expected a MenuItem'); item.menu = this; this.items.splice(position, 0, item); }
    getMenuItemById(id) { for (const item of this.items) { const found = item.id === id ? item : item.submenu?.getMenuItemById(id); if (found) return found; } return null; }
    popup(options = {}) {
      if (__platformSilent('Menu.popup')) return;
      const items = new Map(), template = serialize(this, items), request = ++nextNativeID;
      // Without a system menu, the window draws one list. A submenu shows as a title with its items below it.
      if (!__platformAvailable('Menu.popup')) {
        const win = options.window ?? focused(), rows = [];
        if (!win || win.isDestroyed()) return;
        const add = (list, indent) => list.forEach(item => {
          if (!item.visible) return;
          if (item.type === 'separator') return rows.push(null);
          const mark = item.type === 'checkbox' || item.type === 'radio' ? item.checked ? '✓ ' : '    ' : '';
          rows.push([indent + mark + item.label, item.enabled && !item.submenu, item.click, String(item.accelerator ?? '').replace(/\b(CommandOrControl|CmdOrCtrl|Control)\b/gi, 'Ctrl')]);
          if (item.submenu) add(item.submenu, indent + '    ');
        });
        add(template, '');
        this.emit('menu-will-show', eventOf());
        popups.set(request, { menu: this, items, callback: options.callback, win });
        call('window', 'menu', win.id, { items: rows, request, dark: !!nativeTheme.shouldUseDarkColors, ...(options.x === undefined ? {} : { x: Number(options.x), y: Number(options.y) }) });
        return;
      }
      this.emit('menu-will-show', eventOf());
      // The native handle of `options.window` places the menu in that window, not in the focused one.
      const win = options.window?.isDestroyed() === false ? Number(options.window.getNativeWindowHandle().readBigUInt64LE()) : undefined;
      native('menu.popup', { template, request, window: win, ...Object.fromEntries(['x', 'y', 'positioningItem', 'minWidth'].flatMap(key => options[key] === undefined ? [] : [[key, options[key]]])) });
      popups.set(request, { menu: this, items, callback: options.callback });
    }
    closePopup() {}
    getItemCount() { return this.items.length; }
    getIndexOfCommandId(commandId) { return this.items.findIndex(item => item.commandId === commandId); }
    static sendActionToFirstResponder(action) { if (__platformAvailable('Menu.sendActionToFirstResponder')) native('menu.action', String(action)); }
    static setHighlightColors() {}
  }
  let applicationItems = new Map(), dockItems = new Map();
  const popups = new Map();
  // Windows and Linux have no menu bar, so the accelerators of the application menu match the key input of windows.
  const keyNames = { return: 'enter', esc: 'escape', plus: '+', space: 'space', numadd: '+', numsub: '-', nummult: '*', numdiv: '/', numdec: '.' };
  const editRoles = { undo: 'undo', redo: 'redo', cut: 'cut', copy: 'copy', paste: 'paste', pasteandmatchstyle: 'pasteAndMatchStyle', delete: 'delete', selectall: 'selectAll' };
  const matches = (accelerator, input) => {
    const parts = String(accelerator).toLowerCase().split('+'), key = parts.pop() || (parts.pop(), '+'), held = { shift: false, control: false, alt: false, meta: false };
    for (const part of parts) {
      const name = { shift: 'shift', ctrl: 'control', control: 'control', alt: 'alt', option: 'alt', altgr: 'alt', cmd: 'meta', command: 'meta', super: 'meta', meta: 'meta', cmdorctrl: 'control', commandorcontrol: 'control' }[part];
      if (!name) return false;
      held[name] = true;
    }
    return (keyNames[key] ?? key) === String(input.code).toLowerCase() && Object.keys(held).every(name => held[name] === !!input[name]);
  };
  const menuKeys = menu => menu?.items.some(item => item.enabled && (item.submenu ? menuKeys(item.submenu) : item.accelerator && item.registerAccelerator !== false)) ?? false;
  // Runs a menu item where the system has no menu to run it: its role, or else its click.
  const activate = (item, window, event) => {
    const role = item.role?.toLowerCase(), contents = window?.webContents;
    if (editRoles[role]) contents?.[editRoles[role]]();
    else if (role === 'togglefullscreen') window?.setFullScreen(!window.isFullScreen());
    else if (role === 'reload') contents?.reload();
    else if (role === 'forcereload') contents?.reloadIgnoringCache();
    else if (role === 'resetzoom') contents?.setZoomLevel(0);
    else if (role === 'zoomin') contents?.setZoomLevel(contents.getZoomLevel() + 0.5);
    else if (role === 'zoomout') contents?.setZoomLevel(contents.getZoomLevel() - 0.5);
    else if (role === 'minimize') window?.minimize();
    else if (role === 'close') window?.close();
    else if (role === 'quit') nativeApp?.quit();
    else item.click(event, window, contents);
  };
  const accelerate = (input, window) => {
    if (__platformAvailable('Menu.setApplicationMenu') || input.type !== 'keyDown' || !applicationMenu) return false;
    const find = menu => {
      for (const item of menu.items) {
        if (!item.enabled) continue;
        const found = item.submenu ? find(item.submenu) : item.accelerator && item.registerAccelerator !== false && matches(item.accelerator, input) && item;
        if (found) return found;
      }
    };
    const item = find(applicationMenu);
    if (!item) return false;
    activate(item, window, { shiftKey: !!input.shift, ctrlKey: !!input.control, altKey: !!input.alt, metaKey: !!input.meta, triggeredByAccelerator: true });
    return true;
  };
  class Tray extends EventEmitter {
    #id;
    #call(op, options = {}) {
      if (this.isDestroyed()) throw Error('Tray is destroyed');
      // Without a tray host the instance lives but shows nothing.
      if (__platformSilent('Tray.constructor')) return;
      return native('tray.' + op, { id: this.#id, ...options });
    }
    constructor(image, guid) {
      super();
      if (!nativeApp?.isReady()) throw Error('Call app.whenReady() before creating a tray');
      this.#id = ++nextNativeID;
      if (!__platformSilent('Tray.constructor')) native('tray.create', { id: this.#id, image: icon(image), guid });
      trays.set(this.#id, { tray: this, menus: new Map() });
    }
    destroy() {
      if (this.isDestroyed()) return;
      this.#call('destroy');
      trays.delete(this.#id);
    }
    isDestroyed() { return !trays.has(this.#id); }
    setImage(image) { this.#call('image', { image: icon(image) }); }
    setPressedImage(image) { this.#call('pressedImage', { image: icon(image) }); }
    setToolTip(text) { this.#call('toolTip', { text }); }
    setTitle(text, options) { this.#call('title', { text, fontType: options?.fontType }); }
    getTitle() { return this.#call('getTitle'); }
    getGUID() { return this.#call('guid'); }
    setIgnoreDoubleClickEvents(ignore) { this.#call('ignoreDoubleClick', { ignore }); }
    getIgnoreDoubleClickEvents() { return this.#call('getIgnoreDoubleClick'); }
    getBounds() { return this.#call('bounds'); }
    #menu(op, menu, request) {
      if (menu != null && !(menu instanceof Menu)) throw new TypeError('Expected a Menu');
      const items = new Map();
      this.#call(op, { template: menu ? serialize(menu, items) : null, request });
      const menus = trays.get(this.#id).menus;
      if (menu) menus.set(request, items); else menus.delete(request);
    }
    setContextMenu(menu) { this.#menu('menu', menu, 0); }
    popUpContextMenu(menu) { this.#menu('popup', menu, ++nextNativeID); }
    closeContextMenu() { this.#call('close'); }
    displayBalloon(options = {}) {
      if (!__platformAvailable('Tray.displayBalloon')) return;
      const { title, content, iconType, largeIcon, noSound, respectQuietTime } = options;
      this.#call('balloon', { title: String(title ?? ''), content: String(content ?? ''), icon: icon(options.icon), ...(iconType == null ? {} : { iconType: String(iconType) }), ...Object.fromEntries(Object.entries({ largeIcon, noSound, respectQuietTime }).filter(([, value]) => value != null).map(([key, value]) => [key, !!value])) });
    }
    removeBalloon() { if (__platformAvailable('Tray.removeBalloon')) this.#call('balloon', {}); }
    focus() { if (__platformAvailable('Tray.focus')) this.#call('focus'); }
  }
  globalThis.__omappInitMenu = () => {
    if (menuReady) return;
    if (applicationMenu === undefined) {
      applicationMenu = Menu.buildFromTemplate([
        ...(__platformName === 'darwin' ? [{ role: 'appMenu' }] : []),
        { role: 'fileMenu' },
        { role: 'editMenu' },
        { label: 'View', submenu: [{ role: 'togglefullscreen' }] },
        { role: 'windowMenu' },
        { role: 'help', submenu: [{ role: 'about' }] },
      ]);
    }
    menuReady = true;
    Menu.setApplicationMenu(applicationMenu);
  };
  let shortcutsSuspended = false;
  const register = (accelerator, callback) => {
    if (typeof accelerator !== 'string' || typeof callback !== 'function') throw new TypeError('Expected accelerator and callback');
    // As in Chromium, a suspended listener takes no new shortcuts.
    if (shortcutsSuspended || shortcuts.has(accelerator) || !__platformAvailable('globalShortcut.register')) return false;
    const id = ++nextNativeID;
    if (!native('shortcut.register', { id, accelerator })) return false;
    shortcuts.set(accelerator, { id, callback }); return true;
  };
  const globalShortcut = {
    register: (accelerator, callback) => register(accelerator, callback),
    registerAll(accelerators, callback) { for (const accelerator of accelerators) register(accelerator, callback); },
    unregister(accelerator) { const item = shortcuts.get(accelerator); if (item) { if (!shortcutsSuspended) native('shortcut.unregister', item.id); shortcuts.delete(accelerator); } },
    unregisterAll() { for (const accelerator of [...shortcuts.keys()]) this.unregister(accelerator); },
    isRegistered: accelerator => shortcuts.has(accelerator),
    // While suspended, the keys go to other apps.
    setSuspended(suspended) {
      if (!!suspended === shortcutsSuspended) return;
      shortcutsSuspended = !!suspended;
      for (const [accelerator, { id }] of shortcuts) native(suspended ? 'shortcut.unregister' : 'shortcut.register', suspended ? id : { id, accelerator });
    },
    isSuspended: () => shortcutsSuspended,
  };
  const blockers = new Map();
  let nextBlocker = 0;
  const powerSaveBlocker = {
    start(type) {
      if (type !== 'prevent-app-suspension' && type !== 'prevent-display-sleep') throw new TypeError(`Invalid power save blocker type: ${type}`);
      blockers.set(nextBlocker, __platformAvailable('powerSaveBlocker.start') ? native('power.block', type === 'prevent-display-sleep') : null);
      return nextBlocker++;
    },
    stop: id => { if (!blockers.has(id)) return false; if (__platformAvailable('powerSaveBlocker.stop')) native('power.unblock', blockers.get(id)); return blockers.delete(id); },
    isStarted: id => blockers.has(id),
  };
  const defaults = { string: value => typeof value === 'string', boolean: value => typeof value === 'boolean', integer: Number.isInteger, float: Number.isFinite, double: Number.isFinite, url: value => typeof value === 'string', array: Array.isArray, dictionary: value => value !== null && typeof value === 'object' && !Array.isArray(value) };
  const defaultType = type => { if (!Object.hasOwn(defaults, type)) throw new TypeError(`Invalid type: ${type}`); return type; };
  const camel = name => name.replace(/-([a-z])/g, (_, letter) => letter.toUpperCase());
  const color = (operation, name, kind, selector) => { name = String(name); const value = /^[a-z]+(-[a-z]+)*$/.test(name) ? native(operation, selector(camel(name))) : null; if (value === null) throw new Error(`Unknown ${kind}: ${name}`); return value; };
  const systemPreferences = Object.assign(new EventEmitter(), {
    getAccentColor: () => (__platformName === 'win32' ? native('prefs.accent') : native(__platformOperation('systemPreferences.getAccentColor'), 'controlAccentColor')).slice(1),
    getColor: name => color(__platformOperation('systemPreferences.getColor'), name, 'color', name => name + 'Color'),
    getSystemColor: name => color(__platformOperation('systemPreferences.getSystemColor'), name, 'system color', name => 'system' + name[0].toUpperCase() + name.slice(1) + 'Color'),
    getEffectiveAppearance: () => native(__platformOperation('systemPreferences.getEffectiveAppearance')),
    getMediaAccessStatus: type => native('prefs.media', String(type)),
    askForMediaAccess: async type => later('prefs.askMedia', { type: String(type) }),
    isTrustedAccessibilityClient: prompt => !!native('prefs.trusted', !!prompt),
    getUserDefault: (key, type) => native('prefs.getDefault', { key: String(key), type: defaultType(type) }),
    setUserDefault(key, type, value) { if (!defaults[defaultType(type)](value)) throw new TypeError(`Unable to convert value to: ${type}`); native('prefs.setDefault', { key: String(key), type, value }); },
    removeUserDefault: key => native('prefs.removeDefault', String(key)),
    registerDefaults: values => native('prefs.registerDefaults', values),
    isSwipeTrackingFromScrollEventsEnabled: () => native('prefs.swipe'),
    getAnimationSettings: () => __platformAvailable('systemPreferences.getAnimationSettings') ? native('prefs.animation') : { shouldRenderRichAnimation: true, scrollAnimationsEnabledBySystem: true, prefersReducedMotion: false },
    canPromptTouchID: () => native('prefs.touchID'),
    promptTouchID: async reason => { const value = await later('prefs.promptTouchID', { reason: String(reason) }); if (value !== true) throw new Error(value); },
  });
  // The accent color changes come with the theme events.
  if (__platformAvailable('systemPreferences.getAccentColor')) for (const method of ['on', 'addListener', 'once', 'prependListener', 'prependOnceListener']) systemPreferences[method] = function (...args) { if (args[0] === 'accent-color-changed') { theme(); observeTheme = true; } return EventEmitter.prototype[method].apply(this, args); };
  Object.defineProperty(systemPreferences, 'effectiveAppearance', { enumerable: true, get: () => native(__platformOperation('systemPreferences.effectiveAppearance')) });
  let warnedTransparency = false;
  Object.defineProperty(systemPreferences, 'accessibilityDisplayShouldReduceTransparency', { enumerable: true, get: () => { if (!warnedTransparency) { warnedTransparency = true; process.emitWarning("'systemPreferences.accessibilityDisplayShouldReduceTransparency' is deprecated and will be removed. Please use 'nativeTheme.prefersReducedTransparency' instead.", 'DeprecationWarning'); } return nativeTheme.prefersReducedTransparency; } });
  const notices = new Map();
  for (const [kind, center, subscribe, post] of [['', 'distributed', __platformOperation('systemPreferences.subscribeNotification'), __platformOperation('systemPreferences.postNotification')], ['Local', 'local', __platformOperation('systemPreferences.subscribeLocalNotification'), __platformOperation('systemPreferences.postLocalNotification')], ['Workspace', 'workspace', __platformOperation('systemPreferences.subscribeWorkspaceNotification'), __platformOperation('systemPreferences.postWorkspaceNotification')]]) Object.assign(systemPreferences, {
    [`subscribe${kind}Notification`](event, callback) {
      if (typeof callback !== 'function') throw new TypeError('Expected a callback');
      const id = ++nextNativeID;
      native(subscribe, { id, center, name: event ?? null });
      notices.set(id, callback);
      return id;
    },
    [`unsubscribe${kind}Notification`](id) { if (notices.delete(id)) native('prefs.unsubscribe', id); },
    [`post${kind}Notification`](event, userInfo = {}, deliverImmediately = false) { native(post, { center, name: String(event), userInfo, deliverImmediately: !!deliverImmediately }); },
  });
  const powerMonitor = new EventEmitter();
  Object.assign(powerMonitor, {
    isOnBatteryPower: () => native('power.battery'),
    getSystemIdleTime: () => Math.floor(native(__platformOperation('powerMonitor.getSystemIdleTime'))),
    getSystemIdleState: threshold => {
      if (!Number.isInteger(threshold) || threshold <= 0) throw new TypeError('Expected positive idle threshold');
      return native(__platformOperation('powerMonitor.getSystemIdleState')) >= threshold ? 'idle' : 'active';
    },
    getCurrentThermalState: () => native('power.thermal'),
  });
  Object.defineProperty(powerMonitor, 'onBatteryPower', { enumerable: true, get: () => powerMonitor.isOnBatteryPower() });
  for (const method of ['on', 'addListener', 'prependListener']) powerMonitor[method] = function (...args) { if (__platformAvailable('powerMonitor.on')) { native('power.init'); observePower = true; } return EventEmitter.prototype[method].apply(this, args); };
  let displays = null;
  const screen = new EventEmitter();
  const distance = (display, x, y) => { const { x: left, y: top, width, height } = display.bounds; return Math.hypot(Math.max(left - x, 0, x - left - width), Math.max(top - y, 0, y - top - height)); };
  // Also the answer when the system tells no display.
  const one = [{ id: 1, label: '', bounds: { x: 0, y: 0, width: 1920, height: 1080 }, workArea: { x: 0, y: 0, width: 1920, height: 1080 }, size: { width: 1920, height: 1080 }, workAreaSize: { width: 1920, height: 1080 }, scaleFactor: 1, rotation: 0, internal: false, monochrome: false, touchSupport: 'unknown', accelerometerSupport: 'unknown', colorDepth: 24, depthPerComponent: 8, displayFrequency: 60, detected: true }];
  const all = () => { const found = __platformAvailable('screen.getAllDisplays') ? native('screen.displays') : one; return found.length ? found : one; };
  const nearest = (x, y) => all().reduce((best, display) => distance(display, x, y) < distance(best, x, y) ? display : best);
  Object.assign(screen, {
    getAllDisplays: all,
    getPrimaryDisplay: () => all()[0],
    getCursorScreenPoint: () => __platformAvailable('screen.getCursorScreenPoint') ? native('screen.cursor') : { x: 0, y: 0 },
    getDisplayNearestPoint: point => nearest(point.x, point.y),
    screenToDipPoint: point => ({ ...point }),
    dipToScreenPoint: point => ({ ...point }),
    screenToDipRect: (_window, rect) => ({ ...rect }),
    dipToScreenRect: (_window, rect) => ({ ...rect }),
    getDisplayMatching(rect) {
      const area = display => { const bounds = display.bounds; return Math.max(0, Math.min(bounds.x + bounds.width, rect.x + rect.width) - Math.max(bounds.x, rect.x)) * Math.max(0, Math.min(bounds.y + bounds.height, rect.y + rect.height) - Math.max(bounds.y, rect.y)); };
      const best = all().reduce((best, display) => area(display) > area(best) ? display : best);
      return area(best) > 0 ? best : nearest(rect.x + rect.width / 2, rect.y + rect.height / 2);
    },
  });
  for (const method of ['on', 'addListener', 'prependListener']) screen[method] = function (...args) { if (__platformAvailable('screen.on')) displays ??= native('screen.displays', { watch: true }); return EventEmitter.prototype[method].apply(this, args); };
  const poll = () => {
    if (!menuActive && !dockItems.size && !popups.size && !trays.size && !shortcuts.size && !notifications.size && !replies.size && !notices.size && !observeTheme && !observePower && !observeApp && !displays) return;
    each(native('poll'), event => {
      if (event.type === 'reply') { replies.get(event.id)?.(event.value); replies.delete(event.id); }
      else if (event.type === 'shortcut') { for (const item of shortcuts.values()) if (item.id === event.id) item.callback(); }
      else if (event.type === 'menu') {
        let item = applicationItems.get(event.id) ?? dockItems.get(event.id);
        if (!item) for (const popup of popups.values()) if ((item = popup.items.get(event.id))) break;
        if (!item) for (const { menus } of trays.values()) {
          for (const items of menus.values()) if ((item = items.get(event.id))) break;
          if (item) break;
        }
        item?.click({ shiftKey: !!event.shift, ctrlKey: !!event.control, altKey: !!event.alt, metaKey: !!event.meta, triggeredByAccelerator: !!event.accelerator });
      }
      else if (event.type === 'popup') {
        const popup = popups.get(event.id);
        popups.delete(event.id);
        popup?.menu.emit('menu-will-close', eventOf());
        popup?.callback?.();
      }
      else if (event.type === 'tray') {
        const state = trays.get(event.id);
        if (!state) return;
        if (event.request) state.menus.delete(event.request);
        else {
          const input = { ...eventOf(), shiftKey: !!event.shift, ctrlKey: !!event.control, altKey: !!event.alt, metaKey: !!event.meta };
          state.tray.emit(event.event, input, ...(event.bounds ? [event.bounds] : []), ...(event.position ? [event.position] : []), ...(event.data === undefined ? [] : [event.data]));
        }
      }
      else if (event.type === 'theme') nativeTheme.emit('updated');
      else if (event.type === 'accent') systemPreferences.emit('accent-color-changed', eventOf(), event.color);
      else if (event.type === 'notice') notices.get(event.id)?.(event.name, event.userInfo, event.object);
      else if (event.type === 'power') powerMonitor.emit(event.event, event.event === 'thermal-state-change' ? { state: native('power.thermal') } : undefined);
      else if (event.type === 'screen' && displays) {
        const next = native('screen.displays'), old = new Map(displays.map(display => [display.id, display]));
        displays = next;
        for (const display of next) {
          const before = old.get(display.id);
          old.delete(display.id);
          const changed = before ? ['bounds', 'workArea', 'scaleFactor', 'rotation'].filter(key => JSON.stringify(before[key]) !== JSON.stringify(display[key])) : [];
          if (!before) screen.emit('display-added', eventOf(), display);
          else if (changed.length) screen.emit('display-metrics-changed', eventOf(), display, changed);
        }
        for (const display of old.values()) screen.emit('display-removed', eventOf(), display);
      }
      else if (event.type === 'app' && nativeApp) {
        if (event.event === 'open-url') nativeApp.emit('open-url', eventOf(), event.url);
        else if (event.event === 'second-instance') nativeApp.emit('second-instance', eventOf(), event.args, event.cwd, event.data);
      }
      else if (event.type === 'notification') {
        const notification = notifications.get(event.id);
        if (event.event === 'failed' || event.event === 'close') notifications.delete(event.id);
        notification?.emit(event.event, eventOf(), ...(event.error ? [event.error] : []));
      }
    });
  };
  // The drawn menu of a window closed, with the click number of the picked item.
  const menuClosed = ({ request, click }) => {
    const popup = popups.get(request);
    popups.delete(request);
    const item = click == null ? null : popup?.items.get(click);
    if (item) activate(item, popup.win, { shiftKey: false, ctrlKey: false, altKey: false, metaKey: false, triggeredByAccelerator: false });
    popup?.menu.emit('menu-will-close', eventOf());
    popup?.callback?.();
  };
  const api = { clipboard, shell, dialog, parent, nativeTheme, safeStorage, Notification, Menu, MenuItem, Tray, globalShortcut, powerMonitor, screen, powerSaveBlocker, systemPreferences, bindApp, poll, accelerate, menuClosed, menuKeys: () => !__platformAvailable('Menu.setApplicationMenu') && menuKeys(applicationMenu) };
  return Object.defineProperty(api, 'later', { value: later });
};
