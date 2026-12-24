globalThis.__omappElectron = (call, EventEmitter, ready, later) => {
  class NativeImage {
    #png; #width; #height; #template = false; #bitmap = null;
    constructor(png, width, height) { this.#png = png; this.#width = width; this.#height = height; }
    isEmpty() { return !this.#width || !this.#height; }
    getSize() { return { width: this.#width, height: this.#height }; }
    getAspectRatio() { return this.#height ? this.#width / this.#height : 1; }
    getScaleFactors() { return [1]; }
    toPNG() { return Buffer.from(this.#png); }
    toJPEG(quality = 90) { return this.isEmpty() ? Buffer.alloc(0) : bytes(image({ op: 'jpeg', quality }, this.#png)); }
    // The image keeps its pixels after the first read, as they don't change.
    toBitmap() { return this.isEmpty() ? Buffer.alloc(0) : Buffer.from(this.#bitmap ??= bytes(image({ op: 'bitmap' }, this.#png))); }
    getBitmap() { if (!warnedBitmap) { warnedBitmap = true; process.emitWarning('getBitmap() is deprecated, use toBitmap() instead.', 'DeprecationWarning'); } return this.toBitmap(); }
    toDataURL() { return 'data:image/png;base64,' + this.toPNG().toString('base64'); }
    resize({ width, height } = {}) {
      if (this.isEmpty() || (width === undefined && height === undefined)) return this;
      const ratio = this.#width / this.#height;
      width ??= height * ratio; height ??= width / ratio;
      return result(image({ op: 'resize', width: Math.round(width), height: Math.round(height) }, this.#png));
    }
    crop({ x, y, width, height }) { return this.isEmpty() ? this : result(image({ op: 'crop', x: Math.round(x), y: Math.round(y), width: Math.round(width), height: Math.round(height) }, this.#png)); }
    setTemplateImage(value) { this.#template = !!value; }
    isTemplateImage() { return this.#template; }
    addRepresentation() {}
    get isMacTemplateImage() { return this.#template; }
    set isMacTemplateImage(value) { this.#template = !!value; }
    getNativeHandle() { throw new Error('nativeImage.getNativeHandle() is not supported'); }
  }
  let warnedBitmap = false;
  const image = (options, data = new Uint8Array()) => call('native.image', options, data);
  const bytes = value => Buffer.from(value.data.buffer, value.data.byteOffset, value.data.byteLength);
  const empty = () => new NativeImage(Buffer.alloc(0), 0, 0);
  const result = value => new NativeImage(bytes(value), value.width, value.height);
  const decode = data => { try { return result(image({ op: 'decode' }, data)); } catch { return empty(); } };
  const nativeImage = {
    createEmpty: empty,
    createFromBuffer: buffer => buffer?.length ? decode(buffer) : empty(),
    createFromPath(path) {
      try { const image = decode(__omapp.fs.readFileSync(String(path))); image.setTemplateImage(/Template(@\dx)?\.\w+$/.test(path)); return image; } catch { return empty(); }
    },
    createFromDataURL(url) { const match = /^data:[^,]*?(;base64)?,(.*)$/s.exec(String(url)); return match ? decode(match[1] ? Buffer.from(match[2], 'base64') : Buffer.from(decodeURIComponent(match[2]))) : empty(); },
    createFromBitmap: (buffer, { width, height }) => result(image({ op: 'fromBitmap', width, height }, buffer)),
    createFromNamedImage: () => empty(),
    createMenuSymbol: () => empty(),
    // A thumbnail of an image file. Other files have no Quick Look preview here.
    async createThumbnailFromPath(path, { width, height }) {
      const image = nativeImage.createFromPath(path), size = image.getSize();
      if (image.isEmpty()) throw new Error('Unable to retrieve thumbnail preview image for the given path');
      const scale = Math.min(width / size.width, height / size.height, 1);
      return image.resize({ width: Math.max(1, Math.round(size.width * scale)), height: Math.max(1, Math.round(size.height * scale)) });
    },
  };

  const handlers = new Map(), standard = [];
  const key = scheme => String(scheme).toLowerCase();
  // The callback forms that Electron deprecated for `handle()`. They answer the same requests. `free` takes any response.
  const answer = async (kind, request, result) => {
    if (result == null || result.error != null) throw new Error(`net::ERR_${{ [-3]: 'ABORTED', [-6]: 'FILE_NOT_FOUND', [-10]: 'ACCESS_DENIED' }[result?.error] ?? 'FAILED'}`);
    const plain = typeof result !== 'object' || result instanceof Uint8Array || typeof result.pipe === 'function';
    const options = plain ? { [kind === 'file' ? 'path' : kind === 'http' ? 'url' : 'data']: result } : result, headers = new Headers();
    for (const [name, value] of Object.entries(options.headers ?? {})) for (const item of [].concat(value)) headers.append(name, String(item));
    if (options.url !== undefined) return fetch(options.url, { method: options.method ?? request.method, headers: request.headers, ...(options.referrer && { referrer: options.referrer }), body: options.uploadData?.data ?? (/^(GET|HEAD)$/.test(request.method) ? undefined : await request.arrayBuffer()) });
    let body = options.data;
    if (options.path !== undefined) body = await __omapp.fs.promises.readFile(String(options.path));
    else if (typeof body?.pipe === 'function') { const source = body; body = new ReadableStream({ async start(controller) { try { for await (const chunk of source) controller.enqueue(typeof chunk === 'string' ? Buffer.from(chunk) : chunk); controller.close(); } catch (error) { controller.error(error); } } }); }
    else if (options.mimeType && !headers.has('content-type')) headers.set('content-type', `${options.mimeType}${options.charset ? `; charset=${options.charset}` : ''}`);
    return new Response(body ?? null, { status: options.statusCode ?? 200, headers });
  };
  const legacy = (kind, scheme, handler) => {
    try {
      protocol.handle(scheme, async request => {
        const body = /^(GET|HEAD)$/.test(request.method) ? null : Buffer.from(await request.clone().arrayBuffer());
        const details = { url: request.url, method: request.method, referrer: request.referrer === 'about:client' ? '' : request.referrer, headers: Object.fromEntries(request.headers), ...(body && { uploadData: [{ type: 'rawData', bytes: body }] }) };
        return answer(kind, request, await new Promise(resolve => handler(details, resolve)));
      });
      return true;
    } catch { return false; }
  };
  const drop = scheme => { call('protocol', 'unhandle', key(scheme)); return handlers.delete(key(scheme)); };
  const builtin = scheme => /^(https?|wss?|file|data|blob|about)$/.test(key(scheme));
  const legacyProtocol = { isProtocolRegistered: scheme => handlers.has(key(scheme)) && !builtin(scheme), isProtocolIntercepted: scheme => handlers.has(key(scheme)) && builtin(scheme), unregisterProtocol: drop, uninterceptProtocol: drop };
  for (const kind of ['', 'File', 'Buffer', 'String', 'Http', 'Stream']) legacyProtocol[`register${kind}Protocol`] = legacyProtocol[`intercept${kind}Protocol`] = (scheme, handler) => legacy(kind.toLowerCase() || 'free', scheme, handler);
  const protocol = {
    registerSchemesAsPrivileged(schemes) { if (ready()) throw new Error('protocol.registerSchemesAsPrivileged should be called before app is ready'); for (const { scheme, privileges } of schemes) { if (typeof scheme !== 'string') throw new TypeError('Expected a scheme'); if (privileges?.standard) standard.push(scheme); } call('protocol', 'privileges', schemes); },
    getStandardSchemes: () => [...standard],
    handle(scheme, handler) { if (typeof handler !== 'function') throw new TypeError('Expected a handler'); scheme = key(scheme); if (handlers.has(scheme)) throw new Error(`Failed to register protocol: ${scheme}`); handlers.set(scheme, handler); call('protocol', 'handle', scheme); },
    unhandle(scheme) { if (!drop(scheme)) throw new Error(`Failed to unregister protocol: ${scheme}`); },
    isProtocolHandled: scheme => handlers.has(key(scheme)),
    ...legacyProtocol,
  };
  const handled = input => { const url = typeof input === 'string' ? input : input?.url ?? String(input), scheme = /^([a-z][a-z\d+.-]*):/i.exec(url)?.[1]?.toLowerCase(); return scheme ? handlers.get(scheme) : undefined; };

  // Answers the page requests that `web/net/scheme.rs` posts. `pull` goes on after the page took the chunks so far.
  const serving = new Map();
  const serve = async (id, { url, method, headers, body, cancel, pull }) => {
    const open = serving.get(id);
    if (pull) return open?.pull?.();
    if (cancel) { serving.delete(id); open?.abort.abort(); open?.reader?.cancel().catch(() => {}); return open?.pull?.(); }
    const state = { abort: new AbortController(), reader: null, pull: null };
    serving.set(id, state);
    try {
      const handler = handled(url);
      if (!handler) throw new Error('net::ERR_UNKNOWN_URL_SCHEME');
      const response = await handler(new Request(url, { method, headers, body: body ? call('protocol', 'body', id) : undefined, signal: state.abort.signal }));
      if (response === null || typeof response !== 'object') throw new TypeError(`The handler of ${url} gave no Response`);
      if (response.type === 'error') throw new Error('net::ERR_FAILED');
      if (!serving.has(id)) { response.body?.cancel().catch(() => {}); return; }
      call('protocol', 'head', id, response.status, [...response.headers]);
      if (response.body) for (const reader = state.reader = response.body.getReader();;) {
        const { value, done } = await reader.read();
        if (done || !serving.has(id)) break;
        if (value.byteLength && !call('protocol', 'chunk', id, value)) await new Promise(resolve => state.pull = resolve);
      }
      call('protocol', 'end', id);
    } catch (error) {
      if (!serving.has(id)) return;
      // The page gets only network errors, not the messages of main.
      const known = /^net::ERR_/.test(error?.message);
      if (!known) console.error('omapp: protocol.handle():', error);
      call('protocol', 'fail', id, known ? error.message : 'net::ERR_UNEXPECTED');
    } finally { serving.delete(id); }
  };

  const autoUpdater = Object.assign(new EventEmitter(), {
    getFeedURL: () => '', setFeedURL() {}, quitAndInstall() {},
    checkForUpdates() { queueMicrotask(() => autoUpdater.emit('error', new Error('Could not get code signature for running application'))); },
  });

  const desktopCapturer = {
    async getSources({ types, thumbnailSize = { width: 150, height: 150 }, fetchWindowIcons = false }) {
      if (!Array.isArray(types) || !types.length || types.some(type => type !== 'screen' && type !== 'window'))
        throw new TypeError('Expected screen or window source types');
      if (process.platform !== 'darwin') return [];
      const sources = await later('desktop.sources', {
        screen: types.includes('screen'), window: types.includes('window'),
        width: thumbnailSize.width, height: thumbnailSize.height, icons: !!fetchWindowIcons
      });
      if (sources.error) throw new Error(sources.error);
      return Promise.all(sources.map(async ({ id, name, display_id, png, path }) => ({
        id, name, display_id,
        thumbnail: png ? decode(Buffer.from(png, 'base64')) : empty(),
        appIcon: path ? await fileIcon(path).catch(() => null) : null,
      })));
    },
    isDisplayMediaSystemPickerAvailable: () => false
  };
  // Crash reports are not collected.
  const crashReporter = Object.freeze({ start() {}, getLastCrashReport: () => null, getUploadedReports: () => [], getUploadToServer: () => false, setUploadToServer() {}, addExtraParameter() {}, removeExtraParameter() {}, getParameters: () => ({}) });
  class ClipboardItem {
    #items;
    constructor(items) { this.#items = new Map(Object.entries(items)); }
    get types() { return [...this.#items.keys()]; }
    async getType(type) { const item = await this.#items.get(type); if (item === undefined) throw new DOMException('The type was not found', 'NotFoundError'); return item instanceof Blob ? item : new Blob([item], { type }); }
  }
  const fileIcon = async path => {
    try {
      path = String(path);
      if (__platformAvailable('app.getFileIcon')) return result(image({ op: 'fileIcon', path }));
    } catch {}
    return empty();
  };
  // Macs no longer have a Touch Bar, so these keep their options and show nothing.
  class TouchBar extends EventEmitter {
    #escape;
    constructor({ items = [], escapeItem = null } = {}) { super(); this.items = [...items]; this.#escape = escapeItem; }
    get escapeItem() { return this.#escape; }
    set escapeItem(item) { this.#escape = item ?? null; }
  }
  for (const name of ['Button', 'ColorPicker', 'Group', 'Label', 'Popover', 'Slider', 'Spacer', 'SegmentedControl', 'Scrubber', 'OtherItemsProxy']) {
    const item = class extends EventEmitter { constructor(options = {}) { super(); Object.assign(this, options); } };
    Object.defineProperty(item, 'name', { value: 'TouchBar' + name });
    TouchBar[item.name] = item;
  }
  class ShareMenu {
    constructor(sharingItem) { this.sharingItem = sharingItem; }
    popup() {}
    closePopup() {}
  }
  const pushNotifications = Object.assign(new EventEmitter(), { registerForAPNSNotifications: () => Promise.reject(new Error('pushNotifications needs a signed app with the push entitlement, which omapp does not support')), unregisterForAPNSNotifications() {} });
  // No App Store purchases: payments are not possible and no products exist.
  const inAppPurchase = Object.assign(new EventEmitter(), { canMakePayments: () => false, getReceiptURL: () => '', purchaseProduct: async () => false, getProducts: async () => [], restoreCompletedTransactions() {}, finishAllTransactions() {}, finishTransactionByDate() {} });
  // Service workers don't run in BrowserWindow pages, so there are no instances.
  class ServiceWorkerMain {
    get ipc() { return null; }
    get scope() { return ''; }
    get scriptURL() { return ''; }
    get versionId() { return -1; }
    isDestroyed() { return true; }
    send() {}
    startTask() { return { end() {} }; }
  }
  const unsupportedTexture = () => { throw new Error('sharedTexture is not supported'); };
  const sharedTexture = Object.freeze({ importSharedTexture: unsupportedTexture, sendSharedTexture: async () => unsupportedTexture(), subtle: Object.freeze({ importSharedTexture: unsupportedTexture, sendSharedTexture: async () => unsupportedTexture() }) });
  return { nativeImage, protocol, handled, serve, autoUpdater, desktopCapturer, crashReporter, ClipboardItem, fileIcon, TouchBar, ShareMenu, pushNotifications, inAppPurchase, ServiceWorkerMain, sharedTexture };
};
