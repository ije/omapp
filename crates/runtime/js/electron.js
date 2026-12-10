globalThis.__omappElectron = (call, EventEmitter, ready) => {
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
    getBitmap() { return this.toBitmap(); }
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
  const image = (options, data = new Uint8Array()) => call('native.image', options, data);
  const bytes = value => Buffer.from(value.data.buffer, value.data.byteOffset, value.data.byteLength);
  const empty = () => new NativeImage(Buffer.alloc(0), 0, 0);
  const result = value => new NativeImage(bytes(value), value.width, value.height);
  const decode = data => { try { return result(image({ op: 'decode' }, data)); } catch { return empty(); } };
  const nativeImage = Object.freeze({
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
  });

  const handlers = new Map(), intercepts = new Map(), standard = [];
  // The callback handlers of the deprecated `register*Protocol()` and `intercept*Protocol()`, as `handle()` handlers.
  const adapt = (kind, handler) => request => new Promise((resolve, reject) => {
    const callback = async result => {
      try {
        if (typeof result === 'number' || result?.error !== undefined) throw new Error(`Failed to load ${request.url}: ${result?.error ?? result}`);
        const options = result !== null && typeof result === 'object' && !ArrayBuffer.isView(result) && typeof result.pipe !== 'function' ? result : { [kind === 'file' ? 'path' : kind === 'http' ? 'url' : 'data']: result };
        if (kind === 'http' || kind === 'any' && options.url) return resolve(await fetch(options.url, { method: options.method ?? request.method }));
        let data = kind === 'file' || kind === 'any' && options.path ? __omapp.fs.readFileSync(String(options.path)) : options.data;
        if (typeof data?.pipe === 'function') { const chunks = []; for await (const chunk of data) chunks.push(Buffer.from(chunk)); data = Buffer.concat(chunks); }
        const headers = new Headers(options.headers ?? {});
        if (options.mimeType && !headers.has('content-type')) headers.set('content-type', options.mimeType + (options.charset ? `; charset=${options.charset}` : ''));
        resolve(new Response(data ?? null, { status: options.statusCode ?? 200, headers }));
      } catch (error) { reject(error); }
    };
    handler({ url: request.url, method: request.method, referrer: request.referrer, headers: Object.fromEntries(request.headers) }, callback);
  });
  const key = scheme => String(scheme).toLowerCase();
  const register = (map, kind) => (scheme, handler) => { if (typeof handler !== 'function') throw new TypeError('Expected a handler'); if (map.has(key(scheme))) return false; map.set(key(scheme), adapt(kind, handler)); return true; };
  const protocol = Object.freeze({
    registerSchemesAsPrivileged(schemes) { if (ready()) throw new Error('protocol.registerSchemesAsPrivileged should be called before app is ready'); for (const { scheme, privileges } of schemes) { if (typeof scheme !== 'string') throw new TypeError('Expected a scheme'); if (privileges?.standard) standard.push(scheme); } },
    getStandardSchemes: () => [...standard],
    handle(scheme, handler) { if (typeof handler !== 'function') throw new TypeError('Expected a handler'); scheme = key(scheme); if (handlers.has(scheme)) throw new Error(`Failed to register protocol: ${scheme}`); handlers.set(scheme, handler); },
    unhandle(scheme) { if (!handlers.delete(key(scheme))) throw new Error(`Failed to unregister protocol: ${scheme}`); },
    isProtocolHandled: scheme => handlers.has(key(scheme)),
    ...Object.fromEntries(['String', 'Buffer', 'File', 'Http', 'Stream', ''].flatMap(name => [
      [`register${name}Protocol`, register(handlers, name.toLowerCase() || 'any')],
      [`intercept${name}Protocol`, register(intercepts, name.toLowerCase() || 'any')],
    ])),
    unregisterProtocol: scheme => handlers.delete(key(scheme)),
    isProtocolRegistered: scheme => handlers.has(key(scheme)),
    uninterceptProtocol: scheme => intercepts.delete(key(scheme)),
    isProtocolIntercepted: scheme => intercepts.has(key(scheme)),
  });
  const handled = input => { const url = typeof input === 'string' ? input : input?.url ?? String(input), scheme = /^([a-z][a-z\d+.-]*):/i.exec(url)?.[1]?.toLowerCase(); return scheme ? intercepts.get(scheme) ?? handlers.get(scheme) : undefined; };

  const autoUpdater = Object.assign(new EventEmitter(), {
    getFeedURL: () => '', setFeedURL() {}, quitAndInstall() {},
    checkForUpdates() { queueMicrotask(() => autoUpdater.emit('error', new Error('Could not get code signature for running application'))); },
  });

  const desktopCapturer = Object.freeze({ getSources: async () => [], isDisplayMediaSystemPickerAvailable: () => false });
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
  return { nativeImage, protocol, handled, autoUpdater, desktopCapturer, crashReporter, ClipboardItem, fileIcon, TouchBar, ShareMenu, pushNotifications, inAppPurchase, ServiceWorkerMain, sharedTexture };
};
