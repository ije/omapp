globalThis.__omappNodeCompat = (EventEmitter, stream, EventSource, { get, set, track }) => {
  // The async context is a Map from storage to store, never changed once set. The engine keeps it for promise
  // reactions and await, and bootstrap.js for timers, immediates and ticks.
  const within = (context, fn, self, args) => { const saved = get(); set(context); try { return Reflect.apply(fn, self, args); } finally { set(saved); } };
  const without = (storage) => { const context = new Map(get()); context.delete(storage); return context; };
  class AsyncLocalStorage {
    constructor() { track(); }
    static bind(fn) { return AsyncResource.bind(fn); }
    static snapshot() { const context = get(); return (fn, ...args) => within(context, fn, undefined, args); }
    disable() { if (get()?.has(this)) set(without(this)); }
    enterWith(store) { set(new Map(get()).set(this, store)); }
    exit(fn, ...args) { return within(without(this), fn, undefined, args); }
    getStore() { return get()?.get(this); }
    run(store, fn, ...args) { return within(new Map(get()).set(this, store), fn, undefined, args); }
  }
  let nextAsyncId = 1;
  class AsyncResource {
    #context = get(); #id = ++nextAsyncId;
    constructor(type) { if (typeof type !== 'string') throw Object.assign(new TypeError('The "type" argument must be of type string.'), { code: 'ERR_INVALID_ARG_TYPE' }); this.type = type; }
    static bind(fn, type, thisArg) { return new AsyncResource(type ?? (fn.name || 'bound-anonymous-fn')).bind(fn, thisArg); }
    bind(fn, thisArg) { const resource = this; return function (...args) { return resource.runInAsyncScope(fn, thisArg ?? this, ...args); }; }
    runInAsyncScope(fn, thisArg, ...args) { return within(this.#context, fn, thisArg, args); }
    emitDestroy() { return this; }
    asyncId() { return this.#id; }
    triggerAsyncId() { return 0; }
  }
  class EventEmitterAsyncResource extends EventEmitter {
    #resource;
    constructor(options = {}) { super(options); this.#resource = Object.assign(new AsyncResource(options.name ?? new.target.name), { eventEmitter: this }); }
    emit(...args) { return this.#resource.runInAsyncScope(super.emit, this, ...args); }
    emitDestroy() { this.#resource.emitDestroy(); }
    get asyncResource() { return this.#resource; }
    get asyncId() { return this.#resource.asyncId(); }
    get triggerAsyncId() { return this.#resource.triggerAsyncId(); }
  }
  const async_hooks = { AsyncLocalStorage, AsyncResource, createHook: () => ({ enable() { return this; }, disable() { return this; } }), executionAsyncId: () => 0, triggerAsyncId: () => 0, executionAsyncResource: () => ({}) };

  // As in Node.js, a channel with no subscribers is held weakly, so channels of many names don't stay.
  const channels = new Map(), active = new Set(), registry = new FinalizationRegistry(name => { if (!channels.get(name)?.deref()) channels.delete(name); });
  class Channel {
    #subscribers = [];
    constructor(name) { this.name = name; }
    get hasSubscribers() { return this.#subscribers.length > 0; }
    subscribe(fn) { this.#subscribers = [...this.#subscribers, fn]; active.add(this); }
    unsubscribe(fn) { const list = this.#subscribers, index = list.indexOf(fn); if (index < 0) return false; this.#subscribers = list.toSpliced(index, 1); if (!this.#subscribers.length) active.delete(this); return true; }
    publish(message) { for (const fn of this.#subscribers) try { fn(message, this.name); } catch (error) { queueMicrotask(() => { throw error; }); } }
    bindStore() {} unbindStore() { return false; }
    runStores(data, fn, thisArg, ...args) { this.publish(data); return Reflect.apply(fn, thisArg, args); }
  }
  const channel = name => { let item = channels.get(name)?.deref(); if (!item) { channels.set(name, new WeakRef(item = new Channel(name))); registry.register(item, name); } return item; };
  const events = ['start', 'end', 'asyncStart', 'asyncEnd', 'error'];
  class TracingChannel {
    constructor(name) { for (const event of events) this[event] = typeof name === 'string' ? channel(`tracing:${name}:${event}`) : name[event]; }
    get hasSubscribers() { return events.some(event => this[event].hasSubscribers); }
    subscribe(handlers) { for (const event of events) if (handlers[event]) this[event].subscribe(handlers[event]); }
    unsubscribe(handlers) { let done = true; for (const event of events) if (handlers[event] && !this[event].unsubscribe(handlers[event])) done = false; return done; }
    traceSync(fn, context = {}, thisArg, ...args) {
      this.start.publish(context);
      try { return context.result = Reflect.apply(fn, thisArg, args); }
      catch (error) { context.error = error; this.error.publish(context); throw error; }
      finally { this.end.publish(context); }
    }
    tracePromise(fn, context = {}, thisArg, ...args) {
      const settle = () => { this.asyncStart.publish(context); this.asyncEnd.publish(context); };
      return Promise.resolve(this.traceSync(fn, context, thisArg, ...args)).then(result => { context.result = result; settle(); return result; }, error => { context.error = error; this.error.publish(context); settle(); throw error; });
    }
    traceCallback(fn, position = -1, context = {}, thisArg, ...args) {
      const callback = args.at(position), tracer = this;
      args[position < 0 ? args.length + position : position] = function (error, result) {
        if (error) { context.error = error; tracer.error.publish(context); } else context.result = result;
        tracer.asyncStart.publish(context);
        try { return Reflect.apply(callback, this, arguments); } finally { tracer.asyncEnd.publish(context); }
      };
      return this.traceSync(fn, context, thisArg, ...args);
    }
  }
  const diagnostics_channel = { Channel, channel, hasSubscribers: name => channel(name).hasSubscribers, subscribe: (name, fn) => channel(name).subscribe(fn), unsubscribe: (name, fn) => channel(name).unsubscribe(fn), tracingChannel: name => new TracingChannel(name) };

  const absent = name => Object.assign(new Error(`Cannot get SEA asset ${name}: this is not a single executable application`), { code: 'ERR_NOT_IN_SINGLE_EXECUTABLE_APPLICATION' });
  const sea = { isSea: () => false, getAssetKeys: () => [], getAsset(name) { throw absent(name); }, getAssetAsBlob(name) { throw absent(name); }, getRawAsset(name) { throw absent(name); } };

  const body = response => {
    const { Readable } = stream(), output = response.body ? Readable.fromWeb(response.body) : Readable.from([]);
    // As in undici, a body reads once.
    let used = false;
    const read = () => new Promise((resolve, reject) => {
      if (used || stream().isDisturbed(output)) return reject(output.errored ?? new TypeError('unusable'));
      used = true;
      const chunks = []; output.on('data', chunk => chunks.push(chunk)).once('end', () => resolve(Buffer.concat(chunks))).once('error', reject);
    });
    return Object.assign(output, {
      text: async () => (await read()).toString(), json: async () => JSON.parse((await read()).toString()), bytes: async () => new Uint8Array(await read()),
      arrayBuffer: async () => { const bytes = await read(); return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength); },
      blob: async () => new Blob([await read()], { type: response.headers.get('content-type') ?? '' }),
      dump: async () => { output.destroy(); },
    });
  };
  class Dispatcher extends EventEmitter {
    #closed = false;
    get closed() { return this.#closed; }
    get destroyed() { return this.#closed; }
    async request(options, callback) {
      if (this.#closed) throw Object.assign(new Error('The client is destroyed'), { code: 'UND_ERR_DESTROYED' });
      const { origin, path = '/', method = 'GET', headers, signal, opaque, query } = options;
      const url = new URL(path, origin);
      for (const [name, value] of Object.entries(query ?? {})) url.searchParams.append(name, value);
      const list = new Headers();
      if (Array.isArray(headers)) for (let index = 0; index < headers.length; index += 2) list.append(headers[index], headers[index + 1]);
      else for (const [name, value] of Object.entries(headers ?? {})) if (value !== undefined) for (const item of Array.isArray(value) ? value : [value]) list.append(name, item);
      const init = { method, headers: list, signal, redirect: 'manual' };
      if (options.body != null && method !== 'GET' && method !== 'HEAD') {
        const source = options.body;
        init.body = typeof source.pipe === 'function' || typeof source[Symbol.asyncIterator] === 'function' ? stream().Readable.toWeb(stream().Readable.from(source)) : source;
        if (init.body instanceof ReadableStream) init.duplex = 'half';
      }
      const response = await fetch(url, init), result = {};
      for (const [name, value] of response.headers) result[name] = name === 'set-cookie' ? response.headers.getSetCookie() : value;
      const reply = { statusCode: response.status, statusText: response.statusText, headers: result, trailers: {}, opaque, context: {}, body: body(response) };
      if (callback) { callback(null, reply); return; }
      return reply;
    }
    dispatch() { throw Object.assign(new Error('undici dispatch() is not supported'), { code: 'UND_ERR_NOT_SUPPORTED' }); }
    close(callback) { this.#closed = true; if (callback) queueMicrotask(callback); else return Promise.resolve(); }
    destroy(error, callback) { this.#closed = true; if (typeof (callback ?? error) === 'function') queueMicrotask(callback ?? error); else return Promise.resolve(); }
  }
  class Agent extends Dispatcher {}
  class Client extends Dispatcher { #origin; constructor(origin) { super(); this.#origin = origin; } request(options, callback) { return super.request({ origin: this.#origin, ...options }, callback); } }
  class Pool extends Client {}
  let global = new Agent();
  const undici = {
    Dispatcher, Agent, Client, Pool, Headers, Request, Response, FormData, WebSocket: globalThis.WebSocket, EventSource, fetch: (...args) => fetch(...args), getGlobalDispatcher: () => global, setGlobalDispatcher: value => { global = value; },
    request: (url, options = {}) => { const target = new URL(url); return (options.dispatcher ?? global).request({ ...options, origin: target.origin, path: options.path ?? target.pathname + target.search }); },
  };
  const v8 = {
    getHeapStatistics() { const rss = process.memoryUsage.rss(); return { total_heap_size: rss, total_heap_size_executable: 0, total_physical_size: rss, total_available_size: 0, used_heap_size: rss, heap_size_limit: 0, malloced_memory: 0, peak_malloced_memory: 0, does_zap_garbage: 0, number_of_native_contexts: 1, number_of_detached_contexts: 0, total_global_handles_size: 0, used_global_handles_size: 0, external_memory: 0 }; },
    getHeapSnapshot() { throw Object.assign(new Error('Heap snapshots are not supported'), { code: 'ERR_FEATURE_UNAVAILABLE_ON_PLATFORM' }); },
    writeHeapSnapshot() { throw Object.assign(new Error('Heap snapshots are not supported'), { code: 'ERR_FEATURE_UNAVAILABLE_ON_PLATFORM' }); },
    setFlagsFromString() {},
    // There is no code cache, so any fixed tag works.
    cachedDataVersionTag: () => 0x6f6d6170,
    isStringOneByteRepresentation(text) { if (typeof text !== 'string') throw Object.assign(new TypeError(`The "content" argument must be of type string. Received type ${typeof text} (${String(text)})`), { code: 'ERR_INVALID_ARG_TYPE' }); return !/[^\x00-\xff]/.test(text); },
    // As in Node.js without NODE_V8_COVERAGE, they do nothing.
    takeCoverage() {}, stopCoverage() {},
    serialize: value => Buffer.from(JSON.stringify(value)),
    deserialize: bytes => JSON.parse(Buffer.from(bytes).toString()),
  };
  // These modules exist so that imports build. Their calls that need a feature of Node.js that omapp lacks throw.
  const unsupported = (name, code = 'ERR_FEATURE_UNAVAILABLE_ON_PLATFORM', message = `${name}() is not supported`) => function() { throw Object.assign(new Error(message), { code }); };
  const constants = {};
  for (const pair of 'NGHTTP2_ERR_FRAME_SIZE_ERROR:-522 NGHTTP2_SESSION_SERVER:0 NGHTTP2_SESSION_CLIENT:1 NGHTTP2_STREAM_STATE_IDLE:1 NGHTTP2_STREAM_STATE_OPEN:2 NGHTTP2_STREAM_STATE_RESERVED_LOCAL:3 NGHTTP2_STREAM_STATE_RESERVED_REMOTE:4 NGHTTP2_STREAM_STATE_HALF_CLOSED_LOCAL:5 NGHTTP2_STREAM_STATE_HALF_CLOSED_REMOTE:6 NGHTTP2_STREAM_STATE_CLOSED:7 NGHTTP2_FLAG_NONE:0 NGHTTP2_FLAG_END_STREAM:1 NGHTTP2_FLAG_END_HEADERS:4 NGHTTP2_FLAG_ACK:1 NGHTTP2_FLAG_PADDED:8 NGHTTP2_FLAG_PRIORITY:32 DEFAULT_SETTINGS_HEADER_TABLE_SIZE:4096 DEFAULT_SETTINGS_ENABLE_PUSH:1 DEFAULT_SETTINGS_MAX_CONCURRENT_STREAMS:4294967295 DEFAULT_SETTINGS_INITIAL_WINDOW_SIZE:65535 DEFAULT_SETTINGS_MAX_FRAME_SIZE:16384 DEFAULT_SETTINGS_MAX_HEADER_LIST_SIZE:65535 DEFAULT_SETTINGS_ENABLE_CONNECT_PROTOCOL:0 MAX_MAX_FRAME_SIZE:16777215 MIN_MAX_FRAME_SIZE:16384 MAX_INITIAL_WINDOW_SIZE:2147483647 NGHTTP2_SETTINGS_HEADER_TABLE_SIZE:1 NGHTTP2_SETTINGS_ENABLE_PUSH:2 NGHTTP2_SETTINGS_MAX_CONCURRENT_STREAMS:3 NGHTTP2_SETTINGS_INITIAL_WINDOW_SIZE:4 NGHTTP2_SETTINGS_MAX_FRAME_SIZE:5 NGHTTP2_SETTINGS_MAX_HEADER_LIST_SIZE:6 NGHTTP2_SETTINGS_ENABLE_CONNECT_PROTOCOL:8 PADDING_STRATEGY_NONE:0 PADDING_STRATEGY_ALIGNED:1 PADDING_STRATEGY_MAX:2 PADDING_STRATEGY_CALLBACK:1 NGHTTP2_NO_ERROR:0 NGHTTP2_PROTOCOL_ERROR:1 NGHTTP2_INTERNAL_ERROR:2 NGHTTP2_FLOW_CONTROL_ERROR:3 NGHTTP2_SETTINGS_TIMEOUT:4 NGHTTP2_STREAM_CLOSED:5 NGHTTP2_FRAME_SIZE_ERROR:6 NGHTTP2_REFUSED_STREAM:7 NGHTTP2_CANCEL:8 NGHTTP2_COMPRESSION_ERROR:9 NGHTTP2_CONNECT_ERROR:10 NGHTTP2_ENHANCE_YOUR_CALM:11 NGHTTP2_INADEQUATE_SECURITY:12 NGHTTP2_HTTP_1_1_REQUIRED:13 NGHTTP2_DEFAULT_WEIGHT:16'.split(' ')) { const at = pair.indexOf(':'); constants[pair.slice(0, at)] = +pair.slice(at + 1); }
  for (const name of 'STATUS METHOD AUTHORITY SCHEME PATH PROTOCOL'.split(' ')) constants['HTTP2_HEADER_' + name] = ':' + name.toLowerCase();
  for (const name of 'ACCEPT_ENCODING ACCEPT_LANGUAGE ACCEPT_RANGES ACCEPT ACCESS_CONTROL_ALLOW_CREDENTIALS ACCESS_CONTROL_ALLOW_HEADERS ACCESS_CONTROL_ALLOW_METHODS ACCESS_CONTROL_ALLOW_ORIGIN ACCESS_CONTROL_EXPOSE_HEADERS ACCESS_CONTROL_REQUEST_HEADERS ACCESS_CONTROL_REQUEST_METHOD AGE AUTHORIZATION CACHE_CONTROL CONNECTION CONTENT_DISPOSITION CONTENT_ENCODING CONTENT_LENGTH CONTENT_TYPE COOKIE DATE ETAG FORWARDED HOST IF_MODIFIED_SINCE IF_NONE_MATCH IF_RANGE LAST_MODIFIED LINK LOCATION RANGE REFERER SERVER SET_COOKIE STRICT_TRANSPORT_SECURITY TRANSFER_ENCODING TE UPGRADE_INSECURE_REQUESTS UPGRADE USER_AGENT VARY X_CONTENT_TYPE_OPTIONS X_FRAME_OPTIONS KEEP_ALIVE PROXY_CONNECTION X_XSS_PROTECTION ALT_SVC CONTENT_SECURITY_POLICY EARLY_DATA EXPECT_CT ORIGIN PURPOSE TIMING_ALLOW_ORIGIN X_FORWARDED_FOR PRIORITY ACCEPT_CHARSET ACCESS_CONTROL_MAX_AGE ALLOW CONTENT_LANGUAGE CONTENT_LOCATION CONTENT_MD5 CONTENT_RANGE DNT EXPECT EXPIRES FROM IF_MATCH IF_UNMODIFIED_SINCE MAX_FORWARDS PREFER PROXY_AUTHENTICATE PROXY_AUTHORIZATION REFRESH RETRY_AFTER TRAILER TK VIA WARNING WWW_AUTHENTICATE HTTP2_SETTINGS'.split(' ')) constants['HTTP2_HEADER_' + name] = name.toLowerCase().replaceAll('_', '-');
  for (const name of 'ACL BASELINE_CONTROL BIND CHECKIN CHECKOUT CONNECT COPY DELETE GET HEAD LABEL LINK LOCK MERGE MKACTIVITY MKCALENDAR MKCOL MKREDIRECTREF MKWORKSPACE MOVE OPTIONS ORDERPATCH PATCH POST PRI PROPFIND PROPPATCH PUT REBIND REPORT SEARCH TRACE UNBIND UNCHECKOUT UNLINK UNLOCK UPDATE UPDATEREDIRECTREF VERSION_CONTROL'.split(' ')) constants['HTTP2_METHOD_' + name] = name.replaceAll('_', '-');
  for (const pair of 'CONTINUE:100 SWITCHING_PROTOCOLS:101 PROCESSING:102 EARLY_HINTS:103 OK:200 CREATED:201 ACCEPTED:202 NON_AUTHORITATIVE_INFORMATION:203 NO_CONTENT:204 RESET_CONTENT:205 PARTIAL_CONTENT:206 MULTI_STATUS:207 ALREADY_REPORTED:208 IM_USED:226 MULTIPLE_CHOICES:300 MOVED_PERMANENTLY:301 FOUND:302 SEE_OTHER:303 NOT_MODIFIED:304 USE_PROXY:305 TEMPORARY_REDIRECT:307 PERMANENT_REDIRECT:308 BAD_REQUEST:400 UNAUTHORIZED:401 PAYMENT_REQUIRED:402 FORBIDDEN:403 NOT_FOUND:404 METHOD_NOT_ALLOWED:405 NOT_ACCEPTABLE:406 PROXY_AUTHENTICATION_REQUIRED:407 REQUEST_TIMEOUT:408 CONFLICT:409 GONE:410 LENGTH_REQUIRED:411 PRECONDITION_FAILED:412 PAYLOAD_TOO_LARGE:413 URI_TOO_LONG:414 UNSUPPORTED_MEDIA_TYPE:415 RANGE_NOT_SATISFIABLE:416 EXPECTATION_FAILED:417 TEAPOT:418 MISDIRECTED_REQUEST:421 UNPROCESSABLE_ENTITY:422 LOCKED:423 FAILED_DEPENDENCY:424 TOO_EARLY:425 UPGRADE_REQUIRED:426 PRECONDITION_REQUIRED:428 TOO_MANY_REQUESTS:429 REQUEST_HEADER_FIELDS_TOO_LARGE:431 UNAVAILABLE_FOR_LEGAL_REASONS:451 INTERNAL_SERVER_ERROR:500 NOT_IMPLEMENTED:501 BAD_GATEWAY:502 SERVICE_UNAVAILABLE:503 GATEWAY_TIMEOUT:504 HTTP_VERSION_NOT_SUPPORTED:505 VARIANT_ALSO_NEGOTIATES:506 INSUFFICIENT_STORAGE:507 LOOP_DETECTED:508 BANDWIDTH_LIMIT_EXCEEDED:509 NOT_EXTENDED:510 NETWORK_AUTHENTICATION_REQUIRED:511'.split(' ')) { const at = pair.indexOf(':'); constants['HTTP_STATUS_' + pair.slice(0, at)] = +pair.slice(at + 1); }
  const http2 = {
    connect: unsupported('http2.connect'), constants, createServer: unsupported('http2.createServer'), createSecureServer: unsupported('http2.createSecureServer'),
    getDefaultSettings: () => ({ __proto__: null, headerTableSize: 4096, enablePush: true, initialWindowSize: 65535, maxFrameSize: 16384, maxConcurrentStreams: 4294967295, maxHeaderSize: 65535, maxHeaderListSize: 65535, enableConnectProtocol: false }),
    getPackedSettings: unsupported('http2.getPackedSettings'), getUnpackedSettings: unsupported('http2.getUnpackedSettings'), performServerHandshake: unsupported('http2.performServerHandshake'),
    sensitiveHeaders: Symbol('sensitiveHeaders'), Http2ServerRequest: class Http2ServerRequest extends EventEmitter {}, Http2ServerResponse: class Http2ServerResponse extends EventEmitter {},
  };
  const dgram = { createSocket: unsupported('dgram.createSocket'), Socket: class Socket extends EventEmitter { constructor() { super(); unsupported('dgram.Socket')(); } } };
  const notAvailable = unsupported('', 'ERR_INSPECTOR_NOT_AVAILABLE', 'Inspector is not available');
  const inspector = { open: notAvailable, close() {}, url: () => undefined, waitForDebugger: unsupported('', 'ERR_INSPECTOR_NOT_ACTIVE', 'Inspector is not active'), console,
    Session: class Session extends EventEmitter { connect() { notAvailable(); } connectToMainThread() { notAvailable(); } post() { notAvailable(); } disconnect() {} } };
  // This process is always the primary. It can't fork workers.
  const cluster = Object.assign(new EventEmitter(), { isWorker: false, isPrimary: true, workers: {}, settings: {}, SCHED_NONE: 1, SCHED_RR: 2, schedulingPolicy: 2,
    setupPrimary(settings) { Object.assign(this.settings, settings); }, fork: unsupported('cluster.fork'), disconnect(callback) { if (callback) queueMicrotask(callback); } });
  return { async_hooks, cluster, dgram, diagnostics_channel, http2, inspector, sea, undici, v8, EventEmitterAsyncResource };
};
