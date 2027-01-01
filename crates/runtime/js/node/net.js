globalThis.__omappNet = (call, EventEmitter, streams, Buffer, { decode }, each, io) => {
  const sockets = new Map(), servers = new Map();
  // As in Node.js, the text of an ERR_* error names its code.
  const named = { value() { return `${this.name} [${this.code}]: ${this.message}`; }, writable: true, configurable: true };
  const fail = (code, message, Type = TypeError) => { const error = Object.assign(new Type(message), { code }); if (code.startsWith('ERR_')) Object.defineProperty(error, 'toString', named); return error; };
  const received = value => value == null ? `Received ${value}` : typeof value === 'function' ? `Received function ${value.name}` : typeof value === 'object' ? `Received ${value.constructor?.name ? 'an instance of ' + value.constructor.name : 'object'}` : `Received type ${typeof value} (${typeof value === 'string' ? `'${value}'` : typeof value === 'bigint' ? value + 'n' : String(value)})`;
  const argType = (name, expected, value) => fail('ERR_INVALID_ARG_TYPE', `The "${name}" ${name.includes('.') ? 'property' : 'argument'} must be ${expected}. ${received(value)}`);
  const invalid = (name, value, reason = 'is invalid') => fail('ERR_INVALID_ARG_VALUE', `The ${name.includes('.') ? 'property' : 'argument'} '${name}' ${reason}. Received ${typeof value === 'string' ? `'${value}'` : value && typeof value === 'object' ? JSON.stringify(value) : String(value)}`);
  const port = (value, name = 'Port') => {
    const number = typeof value === 'string' && value.trim() ? Number(value) : value;
    if ((typeof value !== 'number' && typeof value !== 'string') || !Number.isInteger(number) || number < 0 || number > 65535) throw fail('ERR_SOCKET_BAD_PORT', `${name} should be >= 0 and < 65536. Received ${typeof value === 'string' ? `type string ('${value}')` : `type ${typeof value} (${String(value)})`}.`, RangeError);
    return number;
  };
  // Node.js lets these classes be called without `new`.
  const callable = Class => new Proxy(Class, { apply: (target, _, args) => new target(...args) });
  const pipe = value => typeof value === 'string' && !(Number(value) >= 0);
  // As `normalizeArgs` of Node.js: (options), (path) or (port[, host]), and a callback at the end.
  const normalize = args => {
    const callback = typeof args.at(-1) === 'function' ? args.at(-1) : undefined, [first, second] = args;
    const options = !args.length ? {} : first !== null && typeof first === 'object' ? { ...first } : pipe(first) ? { path: first } : { port: first, ...(typeof second === 'string' ? { host: second } : {}) };
    return [options, callback];
  };
  const errno = code => { const value = globalThis.__omapp?.os.constants.errno[code]; return value === undefined ? undefined : -value; };
  const descriptions = { EADDRINUSE: 'address already in use', EADDRNOTAVAIL: 'address not available', EACCES: 'permission denied', ENOTSUP: 'operation not supported on socket' };
  const failure = event => {
    if (event.alert) return Object.assign(new Error(`SSL alert number ${event.alert}`), { code: 'ERR_SSL_' + ({ 40: 'SSLV3_ALERT_HANDSHAKE_FAILURE', 42: 'SSLV3_ALERT_BAD_CERTIFICATE', 46: 'SSLV3_ALERT_CERTIFICATE_UNKNOWN', 48: 'TLSV1_ALERT_UNKNOWN_CA', 70: 'TLSV1_ALERT_PROTOCOL_VERSION', 80: 'TLSV1_ALERT_INTERNAL_ERROR', 112: 'TLSV1_UNRECOGNIZED_NAME', 116: 'TLSV13_ALERT_CERTIFICATE_REQUIRED', 120: 'TLSV1_ALERT_NO_APPLICATION_PROTOCOL' }[event.alert] ?? 'TLS_ALERT_' + event.alert) });
    if (event.message) return Object.assign(new Error(event.message), { code: event.code });
    // Each address that `autoSelectFamily` tried failed, as in Node.js.
    if (event.errors) { const errors = event.errors.map(failure); return Object.assign(new AggregateError(errors), { code: errors[0]?.code }); }
    const target = event.syscall === 'getaddrinfo' ? ` ${event.hostname}` : event.port !== undefined ? ` ${event.address}:${event.port}` : event.address !== undefined ? ` ${event.address}` : '';
    const message = event.syscall === 'listen' ? `listen ${event.code}: ${descriptions[event.code] ?? event.description}${target}` : `${event.syscall} ${event.code}${target}`;
    const error = Object.assign(new Error(message), { errno: event.errno ?? errno(event.code), code: event.code, syscall: event.syscall });
    for (const name of ['address', 'port', 'hostname']) if (event[name] !== undefined) error[name] = event[name];
    return error;
  };
  let autoSelect = true, autoSelectTimeout = 500;
  const attemptTimeout = (value, name) => {
    if (!Number.isInteger(value)) throw argType(name, 'of type number', value);
    if (value < 1 || value > 2147483647) throw fail('ERR_OUT_OF_RANGE', `The value of "${name}" is out of range. It must be >= 1 && <= 2147483647. Received ${value}`, RangeError);
    return Math.max(10, value);
  };
  // The native socket of a connection, as `socket._handle` of Node.js. Calls before the connection opens wait for it.
  class Handle {
    constructor(socket) { this._owner = socket; }
    _run(op, ...args) {
      const socket = this._owner;
      if (socket._handle !== this) return;
      if (socket._socket !== undefined) call(op, socket._socket, ...args); else if (socket.connecting) (socket._queued ??= []).push(() => this._run(op, ...args));
    }
    get fd() { return -1; }
    setNoDelay(enable) { this._run('web.tcp.noDelay', !!enable); return 0; }
    setKeepAlive(enable, delay, interval, count) { this._run('web.tcp.keepAlive', !!enable, delay, interval, count); return 0; }
    readStart() { this._run('web.tcp.pause', false); return 0; }
    readStop() { this._run('web.tcp.pause', true); return 0; }
    getsockname(out) { return Object.assign(out, this._owner.address()) && 0; }
    getpeername(out) { const socket = this._owner; return Object.assign(out, { address: socket.remoteAddress, family: socket.remoteFamily, port: socket.remotePort }) && 0; }
    close(callback) {
      const socket = this._owner;
      if (socket._socket !== undefined) { call('web.tcp.destroy', socket._socket); sockets.delete(socket._socket); socket._socket = undefined; }
      this._closed = true;
      if (typeof callback === 'function') process.nextTick(callback);
    }
  }
  class Socket extends streams.Duplex {
    constructor(options = {}) {
      if (typeof options === 'number') options = { fd: options };
      else options ??= {};
      if (options.objectMode) throw invalid('options.objectMode', options.objectMode, 'is not supported');
      if (options.readableObjectMode || options.writableObjectMode) throw invalid(`options.${options.readableObjectMode ? 'readableObjectMode' : 'writableObjectMode'}`, true, 'is not supported');
      if (options.fd !== undefined) {
        if (!Number.isInteger(options.fd)) throw argType('fd', 'of type number', options.fd);
        if (options.fd < 0 || options.fd > 2147483647) throw fail('ERR_OUT_OF_RANGE', `The value of "fd" is out of range. It must be >= 0 && <= 2147483647. Received ${options.fd}`, RangeError);
      }
      super({ ...options, allowHalfOpen: !!options.allowHalfOpen, emitClose: false, signal: undefined }); this._context = each.context(); if (options.signal) this._abortOn(options.signal); this.connecting = false; this._bytesRead = 0; this._accepted = 0; this._referenced = true; this.allowHalfOpen = !!options.allowHalfOpen;
      this._handle = options.handle ?? null; this._address = {}; this.server = this._server = null;
      if (options.onread !== null && typeof options.onread === 'object') {
        const { buffer, callback } = options.onread;
        if (typeof buffer !== 'function' && !ArrayBuffer.isView(buffer)) throw argType('options.onread.buffer', 'an instance of Buffer, TypedArray, or DataView or of type function', buffer);
        if (typeof callback !== 'function') throw argType('options.onread.callback', 'of type function', callback);
        this._onread = options.onread;
      }
      this._noDelay = !!options.noDelay; this._keepAlive = !!options.keepAlive; this._keepAliveDelay = Math.max(0, ~~(options.keepAliveInitialDelay / 1000));
      // After the peer ends, the stream ends the writable side, and a later write fails with EPIPE as in Node.js.
      this.on('end', () => { if (!this.allowHalfOpen) this._fin = true; });
      this._read = () => { if (this._paused && !this.destroyed) { this._paused = false; if (this._socket !== undefined) call('web.tcp.pause', this._socket, false); } };
      this._write = (chunk, _encoding, callback) => {
        if (!this._handle) { callback(fail('ERR_SOCKET_CLOSED', 'Socket is closed', Error)); return; }
        if (this._handle._closed) { callback(Object.assign(new Error('write EBADF'), { errno: errno('EBADF'), code: 'EBADF', syscall: 'write' })); return; }
        this._written = callback;
        if (this._socket === undefined) { this._pending = () => this._write(chunk, _encoding, callback); return; }
        try { call('web.tcp.write', this._socket, chunk); } catch (error) { this._written = null; callback(error); }
      };
      // A backlog goes in writes of about 64 KB, joined just before each write, so it is never copied whole.
      this._writev = (chunks, callback) => {
        let at = 0;
        const next = error => {
          this._batch = null;
          if (error || at === chunks.length || this.destroyed) { callback(error); return; }
          const group = [];
          let size = 0;
          while (at < chunks.length && (!group.length || size + chunks[at].chunk.length <= 65536)) { size += chunks[at].chunk.length; group.push(chunks[at++].chunk); }
          this._batch = next;
          this._write(group.length === 1 ? group[0] : Buffer.concat(group, size), null, next);
        };
        next();
      };
      this._final = callback => {
        if (this._socket === undefined && this.connecting) { this._pending = () => this._final(callback); return; }
        if (this._socket === undefined) return callback();
        this._closing = this._fin;
        this._finished = callback;
        call('web.tcp.end', this._socket);
      };
      if (options.fd !== undefined) { this._socket = call('web.tcp.open', options.fd); sockets.set(this._socket, this); this._handle = new Handle(this); }
    }
    _abortOn(signal) {
      this._signal = signal;
      const abort = () => this.destroy(Object.assign(new Error('The operation was aborted', { cause: signal.reason }), { name: 'AbortError', code: 'ABORT_ERR' }));
      if (signal.aborted) queueMicrotask(abort); else { signal.addEventListener('abort', abort, { once: true }); this.once('close', () => signal.removeEventListener('abort', abort)); }
    }
    // With `onread`, the data goes to the buffer of the caller, one piece per buffer, and not to 'data'.
    _feed() {
      const { buffer, callback } = this._onread, rest = this._rest;
      while (rest?.length && !this._stopped && this.readableFlowing !== false && !this.destroyed) {
        const target = typeof buffer === 'function' ? buffer() : buffer;
        if (rest[0] === null) { rest.shift(); this.push(null); this.read(0); return; }
        const size = Math.min(target.byteLength, rest[0].length);
        new Uint8Array(target.buffer, target.byteOffset, size).set(rest[0].subarray(0, size));
        if (size === rest[0].length) rest.shift(); else rest[0] = rest[0].subarray(size);
        if (callback.call(this, size, target) === false) this._stopped = true;
      }
      if (rest?.length && !this._paused && this._socket !== undefined) { this._paused = true; call('web.tcp.pause', this._socket, true); }
    }
    resume() {
      super.resume();
      if (this._onread) { this._stopped = false; process.nextTick(() => { this._feed(); if (!this._rest?.length) this._read(); }); }
      return this;
    }
    get pending() { return !this._handle || this.connecting; }
    get bytesRead() { return this._bytesRead; }
    // As in Node.js, this counts the bytes that wait to be sent too.
    get bytesWritten() { return this._accepted; }
    get bufferSize() { return this._handle ? this.writableLength : undefined; }
    get remoteAddress() { return this._address.remoteAddress; }
    get remoteFamily() { return this._address.remoteFamily; }
    get remotePort() { return this._address.remotePort; }
    get localAddress() { return this._address.localAddress; }
    get localFamily() { return this._address.localFamily; }
    get localPort() { return this._address.localPort; }
    write(chunk, encoding, callback) {
      if (this._fin && this.writableEnded) {
        const error = fail('EPIPE', 'This socket has been ended by the other party', Error);
        if (typeof (callback ?? encoding) === 'function') process.nextTick(callback ?? encoding, error);
        // After both sides end, the peer can see EOF before we receive the shutdown callback.
        if (!this._closing) this.destroy(error);
        return false;
      }
      if (!this.writableEnded && !this.destroyed) this._accepted += typeof chunk === 'string' ? Buffer.byteLength(chunk, typeof encoding === 'string' ? encoding : 'utf8') : chunk?.byteLength ?? 0;
      return super.write(chunk, encoding, callback);
    }
    end(chunk, encoding, callback) {
      if (chunk != null && typeof chunk !== 'function') this.write(chunk, typeof encoding === 'string' ? encoding : undefined);
      return super.end(typeof chunk === 'function' ? chunk : typeof encoding === 'function' ? encoding : callback);
    }
    connect(...args) {
      if (this._socket !== undefined) throw fail('ERR_SOCKET_CONNECTION', 'Socket is already connected', Error);
      const [options, listener] = Array.isArray(args[0]) ? args[0] : normalize(args);
      if (options.port === undefined && options.path == null) throw fail('ERR_MISSING_ARGS', 'The "options" or "port" or "path" argument must be specified');
      let lookup, family = options.family === 'IPv4' ? 4 : options.family === 'IPv6' ? 6 : options.family;
      if (options.path != null) { if (typeof options.path !== 'string') throw argType('options.path', 'of type string', options.path); }
      else {
        const host = options.host = options.host || 'localhost';
        if (typeof host !== 'string') throw argType('options.host', 'of type string', host);
        if (host.includes('\0')) throw invalid('options.host', host, 'must be a string without null bytes');
        if (options.localAddress && !call('web.tcp.ip', options.localAddress)) throw fail('ERR_INVALID_IP_ADDRESS', `Invalid IP address: ${options.localAddress}`);
        if (options.localPort) { if (typeof options.localPort !== 'number') throw argType('options.localPort', 'of type number', options.localPort); port(options.localPort, 'localPort'); }
        if (options.port !== undefined) { if (typeof options.port !== 'number' && typeof options.port !== 'string') throw argType('options.port', 'one of type number or string', options.port); options.port = port(options.port, 'Port'); }
        if (options.autoSelectFamily != null && typeof options.autoSelectFamily !== 'boolean') throw argType('options.autoSelectFamily', 'of type boolean', options.autoSelectFamily);
        const attempt = options.autoSelectFamilyAttemptTimeout != null ? attemptTimeout(options.autoSelectFamilyAttemptTimeout, 'options.autoSelectFamilyAttemptTimeout') : autoSelectTimeout;
        if (!call('web.tcp.ip', host)) {
          if (options.lookup != null && typeof options.lookup !== 'function') throw argType('options.lookup', 'of type function', options.lookup);
          const hints = options.hints || 0;
          if (typeof hints !== 'number' || hints & ~(1024 | 2048 | 256)) throw invalid('hints', hints);
          if (typeof options.lookup !== 'function' && family && family !== 4 && family !== 6) throw invalid('options.family', family, 'must be one of: 0, 4, 6');
          // As in Node.js, `autoSelectFamily` tries all addresses, but not with a set family or local address.
          if ((options.autoSelectFamily ?? autoSelect) && family !== 4 && family !== 6 && !options.localAddress) options.attempt = attempt;
          lookup = options.lookup ?? true;
        }
      }
      if (this.destroyed) { this._undestroy(); this._bytesRead = this._accepted = 0; this._fin = this._closing = false; this._address = {}; }
      if (listener) this.once('connect', listener);
      this.connecting = true; this._handle = new Handle(this); this._lookup = lookup === true ? options.host : undefined;
      if (typeof lookup === 'function') {
        lookup(options.host, { family: family ?? 0, hints: options.hints ?? 0, all: !!options.attempt }, (error, address, type) => {
          if (!this.connecting) return;
          // A lookup that ignores `all` still works, unlike in Node.js.
          const list = options.attempt && Array.isArray(address) ? address : [{ address, family: type }];
          for (const item of list) { this.emit('lookup', error ?? null, item?.address, item?.family, options.host); if (!this.connecting) return; }
          const valid = list.filter(item => typeof item?.address === 'string' && call('web.tcp.ip', item.address) && (item.family === 4 || item.family === 6));
          if (!error && !valid.length) error = typeof list[0]?.address !== 'string' || !call('web.tcp.ip', list[0].address) ? fail('ERR_INVALID_IP_ADDRESS', `Invalid IP address: ${list[0]?.address}`) : fail('ERR_INVALID_ADDRESS_FAMILY', `Invalid address family: ${list[0].family} ${options.host}:${options.port}`, RangeError);
          if (error?.code === 'ERR_INVALID_ADDRESS_FAMILY') Object.assign(error, { host: options.host, port: options.port });
          if (error) { process.nextTick(() => this.destroy(error)); return; }
          this._open({ ...options, addresses: valid.map(item => item.address) });
        });
      } else this._open(options);
      if (options.timeout) this.setTimeout(options.timeout);
      if (options.signal && options.signal !== this._signal) this._abortOn(options.signal);
      return this;
    }
    _open(options) {
      const blocked = options.blockList && (options.addresses ?? [options.host]).find(host => { const ip = call('web.tcp.ip', host); return ip && options.blockList.check(host, ip === 6 ? 'ipv6' : 'ipv4'); });
      if (blocked) { process.nextTick(() => this.destroy(fail('ERR_IP_BLOCKED', `IP(${blocked}) is blocked by net.BlockList`, Error))); return; }
      const { host, port, path, localAddress, localPort, addresses, attempt, family } = options;
      this._socket = call('web.tcp.connect', path === undefined ? { host, port, family: family === 'IPv4' ? 4 : family === 'IPv6' ? 6 : family, localAddress, localPort, addresses, attempt } : { path }); sockets.set(this._socket, this);
      this._opened?.();
      const pending = this._pending; this._pending = null; pending?.();
    }
    _destroy(error, callback) {
      // As in Node.js, a write in flight is canceled and a write that waits for the connection fails. Then the stream fails the queued writes and end().
      const written = this._batch ?? this._written, waiting = this.connecting || this._held;
      this._batch = this._written = this._pending = this._held = this._queued = null;
      // As in libuv, a write that the system did not take yet is canceled.
      if (written) queueMicrotask(() => written(waiting ? fail('ERR_SOCKET_CLOSED_BEFORE_CONNECTION', 'Socket closed before the connection was established', Error) : Object.assign(new Error('write ECANCELED'), { errno: errno('ECANCELED'), code: 'ECANCELED', syscall: 'write' })));
      if (this._socket !== undefined) { call('web.tcp.destroy', this._socket); sockets.delete(this._socket); this._socket = undefined; }
      clearTimeout(this._timer); this._timer = null; this.connecting = false; this._handle = null;
      this._server?._clients.delete(this);
      this._server?._finishClose();
      callback(error);
      process.nextTick(() => this.emit('close', !!error));
    }
    resetAndDestroy() {
      if (this.connecting) this.once('connect', () => this.resetAndDestroy());
      else if (this._socket === undefined) this.destroy(fail('ERR_SOCKET_CLOSED', 'Socket is closed', Error));
      else { call('web.tcp.reset', this._socket); sockets.delete(this._socket); this._socket = undefined; this.destroy(); }
      return this;
    }
    setNoDelay(enable) {
      enable = enable === undefined || !!enable;
      if (!this._handle) this._noDelay = enable;
      else if (this._handle.setNoDelay && enable !== this._noDelay) { this._noDelay = enable; this._handle.setNoDelay(enable); }
      return this;
    }
    setKeepAlive(enable, delay, interval, count) {
      if (enable !== null && typeof enable === 'object') ({ enable, initialDelay: delay, interval, count } = enable);
      enable = !!enable; const seconds = Math.max(0, ~~(delay / 1000));
      if (interval !== undefined) interval = Math.max(1, ~~(interval / 1000));
      if (!this._handle) { this._keepAlive = enable; this._keepAliveDelay = seconds; }
      else if (this._handle.setKeepAlive && (enable !== this._keepAlive || enable && (seconds !== this._keepAliveDelay || interval !== undefined || count !== undefined))) {
        this._keepAlive = enable; this._keepAliveDelay = seconds;
        if (interval === undefined && count === undefined) this._handle.setKeepAlive(enable, seconds); else this._handle.setKeepAlive(enable, seconds, interval, count);
      }
      return this;
    }
    setTypeOfService(tos) {
      if (typeof tos !== 'number' || Number.isNaN(tos)) throw argType('tos', 'of type number', tos);
      if (!Number.isInteger(tos) || tos < 0 || tos > 255) throw fail('ERR_OUT_OF_RANGE', `The value of "tos" is out of range. It must be >= 0 && <= 255. Received ${tos}`, RangeError);
      this._tos = tos; if (this._handle) this._handle._run?.('web.tcp.tos', tos);
      return this;
    }
    // The value that was set: the system default is 0.
    getTypeOfService() { return this._tos ?? 0; }
    setTimeout(delay, listener) {
      if (typeof delay !== 'number') throw fail('ERR_INVALID_ARG_TYPE', 'The "msecs" argument must be of type number.');
      if (!(delay >= 0 && delay < Infinity)) throw fail('ERR_OUT_OF_RANGE', `The value of "msecs" is out of range. It must be a non-negative finite number. Received ${delay}`, RangeError);
      if (listener !== undefined && typeof listener !== 'function') throw fail('ERR_INVALID_ARG_TYPE', 'The "callback" argument must be of type function.');
      this.timeout = delay; if (listener) this.once('timeout', listener); this._unrefTimer(); return this;
    }
    // Each read and write restarts the timer, so it is reused while the delay stays the same.
    _unrefTimer() {
      for (let socket = this; socket; socket = socket._parent) {
        if (socket._timer && socket._timer._idleTimeout === socket.timeout) socket._timer.refresh();
        else { clearTimeout(socket._timer); socket._timer = socket.timeout > 0 ? setTimeout(() => socket.emit('timeout'), socket.timeout).unref() : null; }
      }
    }
    address() { return this.localAddress ? { address: this.localAddress, family: this.localFamily, port: this.localPort } : {}; }
    destroySoon() { if (this.writable) this.end(); if (this.writableFinished) this.destroy(); else this.once('finish', () => this.destroy()); }
    ref() { this._referenced = true; return this; }
    unref() { this._referenced = false; return this; }
    get _connecting() { return this.connecting; }
    get readyState() { return this.connecting ? 'opening' : this.readable && this.writable ? 'open' : this.readable ? 'readOnly' : this.writable ? 'writeOnly' : 'closed'; }
  }
  class Server extends EventEmitter {
    constructor(options, listener) {
      super();
      if (typeof options === 'function') { listener = options; options = {}; }
      else if (options != null && typeof options !== 'object') throw argType('options', 'of type object', options);
      this._options = options ?? {}; this._referenced = true; this._clients = new Set(); this._handle = null;
      this.allowHalfOpen = !!this._options.allowHalfOpen; this.pauseOnConnect = !!this._options.pauseOnConnect; this.noDelay = !!this._options.noDelay; this.keepAlive = !!this._options.keepAlive; this.keepAliveInitialDelay = Math.max(0, ~~(this._options.keepAliveInitialDelay / 1000));
      if (listener) this.on('connection', listener);
    }
    get listening() { return this._server !== undefined; }
    // As `onconnection` of the handle of a Node.js server.
    _accept(handle) {
      const socket = handle._owner, peer = {}, list = this._options.blockList;
      handle.getpeername(peer);
      // Without the address of the peer, a block list rejects the connection.
      if (list && (peer.address === undefined || list.check(peer.address, peer.family === 'IPv6' ? 'ipv6' : 'ipv4'))) return handle.close();
      if (this._clients.size >= this.maxConnections) { handle.close(); this.emit('drop', { localAddress: socket.localAddress, localPort: socket.localPort, localFamily: socket.localFamily, remoteAddress: peer.address, remotePort: peer.port, remoteFamily: peer.family }); return; }
      if (this.noDelay) handle.setNoDelay(true);
      if (this.keepAlive) { socket._keepAlive = true; socket._keepAliveDelay = this.keepAliveInitialDelay; handle.setKeepAlive(true, this.keepAliveInitialDelay); }
      socket.server = socket._server = this; this._clients.add(socket);
      if (this.pauseOnConnect) { socket._paused = true; socket.pause(); }
      this.emit('connection', socket);
    }
    get _connections() { return this._clients.size; }
    listen(...args) {
      if (this.listening) throw fail('ERR_SERVER_ALREADY_LISTEN', 'Listen method has been called more than once without closing.', Error);
      let [options, callback] = normalize(args);
      if (options.signal !== undefined && !(options.signal instanceof AbortSignal)) throw argType('options.signal', 'an instance of AbortSignal', options.signal);
      const backlog = options.backlog || [args[1], args[2]].find(value => typeof value === 'number' && value >= 0);
      if (typeof options.fd === 'number' && options.fd >= 0) options = { fd: options.fd };
      else {
        if (!args.length || typeof args[0] === 'function' || ('port' in options && options.port === undefined) || options.port === null) options.port = 0;
        if (typeof options.port === 'number' || typeof options.port === 'string') options = { ...options, port: port(options.port, 'options.port'), path: undefined };
        else if (typeof options.path !== 'string' || !pipe(options.path)) throw 'port' in options || 'path' in options ? invalid('options', args[0]) : invalid('options', args[0], 'must have the property "port" or "path"');
      }
      if (callback) this.once('listening', callback);
      if (options.signal) { const signal = options.signal; if (signal.aborted) { process.nextTick(() => this.close()); return this; } const abort = () => this.close(); signal.addEventListener('abort', abort, { once: true }); this.once('close', () => signal.removeEventListener('abort', abort)); }
      const result = call('web.tcp.listen', { ...options, backlog, tls: this._tls, pauseOnConnect: this.pauseOnConnect });
      if (result.error) { queueMicrotask(() => this.emit('error', failure(result.error))); return this; }
      this._server = result.id; this._address = result.address.path ?? result.address; this._handle = { fd: -1, onconnection: (error, handle) => this._accept(handle) };
      this._connectionKey = result.address.path !== undefined ? `-1:${result.address.path}:-1` : `${result.address.family.slice(-1)}:${result.address.address}:${options.port ?? result.address.port}`;
      servers.set(result.id, this); this._context = each.context(); queueMicrotask(() => { if (this._server === result.id) this.emit('listening'); });
      return this;
    }
    address() { return this.listening ? this._address : null; }
    close(callback) {
      if (typeof callback === 'function') this.once('close', this.listening ? callback : () => callback(fail('ERR_SERVER_NOT_RUNNING', 'Server is not running.', Error)));
      if (this.listening) { call('web.tcp.stop', this._server); servers.delete(this._server); this._server = undefined; this._handle = null; }
      this._closing = true; this._finishClose(); return this;
    }
    _finishClose() { if (this._closing && !this._clients.size) { this._closing = false; queueMicrotask(() => this.emit('close')); } }
    async [Symbol.asyncDispose]() { if (this.listening) await new Promise((resolve, reject) => this.close(error => error ? reject(error) : resolve())); }
    [Symbol.for('nodejs.rejection')](error, event, socket) { if (event === 'connection') socket.destroy(error); else this.emit('error', error); }
    getConnections(callback) { queueMicrotask(() => callback(null, this._clients.size)); return this; }
    ref() { this._referenced = true; return this; }
    unref() { this._referenced = false; return this; }
  }
  const connect = (...args) => { const normalized = normalize(args); return new Socket(normalized[0]).connect(normalized); };
  const parseIP = (text, family) => {
    text = String(text);
    if (family === 'ipv4') { const parts = text.split('.'); return parts.length === 4 && parts.every(part => /^(?:0|[1-9]\d{0,2})$/.test(part) && part < 256) ? parts.reduce((n, part) => n << 8n | BigInt(part), 0xffffn) : undefined; }
    // As libuv, an IPv6 address can have a zone, which the check ignores.
    text = text.replace(/%.*$/s, '');
    if (!/^[\da-f:.]+$/i.test(text)) return;
    let host;
    try { host = new URL(`http://[${text}]`).hostname.slice(1, -1); } catch { return; }
    const [head, tail] = host.split('::'), left = head ? head.split(':') : [], right = tail ? tail.split(':') : [];
    return [...left, ...Array(8 - left.length - right.length).fill('0'), ...right].reduce((n, group) => n << 16n | BigInt('0x' + group), 0n);
  };
  const familyOf = value => { const family = String(value).toLowerCase(); if (family !== 'ipv4' && family !== 'ipv6') throw fail('ERR_INVALID_ARG_VALUE', `The property 'options.family' must be one of: 'ipv4', 'ipv6'. Received '${value}'`); return family; };
  class SocketAddress {
    #address; #port; #family; #flowlabel;
    constructor(options = {}) {
      const family = familyOf(options.family ?? 'ipv4'), address = options.address ?? (family === 'ipv4' ? '127.0.0.1' : '::'), flowlabel = options.flowlabel ?? 0;
      if (typeof address !== 'string' || parseIP(address, family) === undefined) throw fail('ERR_INVALID_ADDRESS', 'Invalid socket address', Error);
      if (!Number.isInteger(flowlabel) || flowlabel < 0 || flowlabel > 0xffffffff) throw fail('ERR_OUT_OF_RANGE', `The value of "options.flowlabel" is out of range. It must be >= 0 && <= 4294967295. Received ${flowlabel}`, RangeError);
      this.#address = family === 'ipv6' ? new URL(`http://[${address}]`).hostname.slice(1, -1) : address; this.#port = port(options.port ?? 0); this.#family = family; this.#flowlabel = flowlabel;
    }
    get address() { return this.#address; }
    get port() { return this.#port; }
    get family() { return this.#family; }
    get flowlabel() { return this.#flowlabel; }
    toJSON() { return { address: this.#address, port: this.#port, family: this.#family, flowlabel: this.#flowlabel }; }
    [Symbol.for('nodejs.util.inspect.custom')](depth, options, inspect) { return depth < 0 ? '[SocketAddress]' : `SocketAddress ${inspect(this.toJSON(), options)}`; }
    static isSocketAddress(value) { return typeof value === 'object' && value !== null && #address in value; }
    static parse(input) {
      if (typeof input !== 'string') throw fail('ERR_INVALID_ARG_TYPE', `The "input" argument must be of type string. Received ${typeof input}`);
      try { const { hostname, port } = URL.parse(`http://${input}`); return hostname.startsWith('[') ? new SocketAddress({ address: hostname.slice(1, -1), port: port | 0, family: 'ipv6' }) : new SocketAddress({ address: hostname, port: port | 0 }); } catch {}
    }
  }
  class BlockList {
    #rules = [];
    #read(value, family = 'ipv4', name = 'address') {
      const socket = SocketAddress.isSocketAddress(value);
      if (!socket && typeof value !== 'string') throw argType(name, 'of type string or an instance of SocketAddress', value);
      if (!socket && typeof family !== 'string') throw argType('family', 'of type string', family);
      const text = socket ? value.address : value, type = socket ? value.family : familyOf(family), ip = parseIP(text, type);
      if (ip === undefined) throw fail('ERR_INVALID_ADDRESS', 'Invalid socket address', Error);
      return [ip, text, type === 'ipv4' ? 'IPv4' : 'IPv6'];
    }
    #address(address, family) { const [ip, text, type] = this.#read(address, family); return [`Address: ${type} ${text}`, ip, ip]; }
    #range(start, end, family) {
      const [low, from, type] = this.#read(start, family, 'start'), [high, to] = this.#read(end, family, 'end');
      if (high < low) throw fail('ERR_INVALID_ARG_VALUE', `The argument 'start' must come before end. Received '${from}'`);
      return [`Range: ${type} ${from}-${to}`, low, high];
    }
    #subnet(network, prefix, family) {
      const [ip, text, type] = this.#read(network, family, 'net'), bits = type === 'IPv4' ? 32 : 128;
      if (typeof prefix !== 'number') throw argType('prefix', 'of type number', prefix);
      if (!Number.isInteger(prefix) || prefix < 0 || prefix > bits) throw fail('ERR_OUT_OF_RANGE', `The value of "prefix" is out of range. It must be >= 0 && <= ${bits}. Received ${prefix}`, RangeError);
      const mask = (1n << BigInt(bits - prefix)) - 1n;
      return [`Subnet: ${type} ${text}/${prefix}`, ip & ~mask, ip | mask];
    }
    #cidr(cidr) {
      if (typeof cidr !== 'string') throw argType('cidr', 'of type string', cidr);
      const [, ip, prefix] = /^(.+)\/(\d+)$/.exec(cidr) ?? [];
      if (!ip) throw invalid('cidr', cidr);
      return this.#subnet(ip, +prefix, ip.includes(':') ? 'ipv6' : 'ipv4');
    }
    #add(rule) { if (!this.#rules.some(([text]) => text === rule[0])) this.#rules.unshift(rule); }
    #remove([name]) { this.#rules = this.#rules.filter(([text]) => text !== name); }
    #all(list, name, read) { if (!Array.isArray(list)) throw argType(name, 'an instance of Array', list); for (const rule of list.map(read)) this.#add(rule); }
    addAddress(address, family) { this.#add(this.#address(address, family)); }
    addAddresses(addresses, family) { this.#all(addresses, 'addresses', address => this.#address(address, family)); }
    addRange(start, end, family) { this.#add(this.#range(start, end, family)); }
    addSubnet(network, prefix, family) { this.#add(this.#subnet(network, prefix, family)); }
    addCIDR(cidr) { this.#add(this.#cidr(cidr)); }
    addCIDRs(cidrs) { this.#all(cidrs, 'cidrs', cidr => this.#cidr(cidr)); }
    removeAddress(address, family) { this.#remove(this.#address(address, family)); }
    removeRange(start, end, family) { this.#remove(this.#range(start, end, family)); }
    removeSubnet(network, prefix, family) { this.#remove(this.#subnet(network, prefix, family)); }
    removeCIDR(cidr) { this.#remove(this.#cidr(cidr)); }
    clear() { this.#rules = []; }
    get size() { return this.#rules.length; }
    check(address, family = 'ipv4') {
      if (!SocketAddress.isSocketAddress(address) && (typeof address !== 'string' || typeof family !== 'string')) this.#read(address, family);
      try { const [ip] = this.#read(address, family); return this.#rules.some(([, low, high]) => ip >= low && ip <= high); } catch { return false; }
    }
    get rules() { return this.#rules.map(([text]) => text); }
    toJSON() { return this.rules; }
    fromJSON(data) {
      const rules = typeof data === 'string' ? JSON.parse(data) : data;
      if (!Array.isArray(rules) || rules.some(rule => typeof rule !== 'string')) throw argType('data', 'of type string or string[]', data);
      for (const rule of rules) {
        const [, kind, type, value] = /^(Address|Range|Subnet): IPv([46]) (.+)$/.exec(rule) ?? [], family = 'ipv' + type;
        if (kind === 'Address') this.addAddress(value, family);
        else if (kind === 'Range') this.addRange(...value.split('-'), family);
        else if (kind === 'Subnet') this.addSubnet(value.slice(0, value.lastIndexOf('/')), +value.slice(value.lastIndexOf('/') + 1), family);
      }
    }
    [Symbol.for('nodejs.util.inspect.custom')](depth, options, inspect) { return depth < 0 ? '[BlockList]' : `BlockList ${inspect({ rules: this.rules }, options)}`; }
    static isBlockList(value) { return typeof value === 'object' && value !== null && #rules in value; }
    static PRIVATE_RANGES = Object.freeze(['10.0.0.0/8', '172.16.0.0/12', '192.168.0.0/16', '127.0.0.0/8', '::1/128', '169.254.0.0/16', 'fe80::/10', 'fc00::/7']);
  }
  // ALPN names from a list, or from the wire format of `convertALPNProtocols()`: each name after its length.
  const alpn = value => {
    if (!ArrayBuffer.isView(value)) return [...value ?? []].map(item => Buffer.from(item).toString('latin1'));
    const bytes = Buffer.from(value.buffer, value.byteOffset, value.byteLength), list = [];
    for (let at = 0; at < bytes.length; at += bytes[at] + 1) list.push(bytes.toString('latin1', at + 1, at + 1 + bytes[at]));
    return list;
  };
  const pem = value => value && [].concat(value).map(item => typeof item === 'string' ? item : Buffer.from(item).toString()).join('\n');
  // The cipher suites and key exchange groups of rustls, in the names of OpenSSL.
  const ciphers = ['TLS_AES_256_GCM_SHA384', 'TLS_AES_128_GCM_SHA256', 'TLS_CHACHA20_POLY1305_SHA256', 'ECDHE-ECDSA-AES256-GCM-SHA384', 'ECDHE-ECDSA-AES128-GCM-SHA256', 'ECDHE-ECDSA-CHACHA20-POLY1305', 'ECDHE-RSA-AES256-GCM-SHA384', 'ECDHE-RSA-AES128-GCM-SHA256', 'ECDHE-RSA-CHACHA20-POLY1305'];
  const groups = { 23: ['prime256v1', 256], 24: ['secp384r1', 384], 29: ['X25519', 253] };
  let defaultCA = null, roots, extra;
  const unsupported = what => fail('ERR_FEATURE_UNAVAILABLE_ON_PLATFORM', `TLS ${what} are not supported`, Error);
  // The option checks of `createSecureContext()` and `createServer()` in Node.js. A server also checks that its key matches its certificate.
  const secure = (options, server) => {
    for (const name of ['ciphers', 'passphrase', ...server ? ['ecdhCurve'] : []]) if (options[name] != null && typeof options[name] !== 'string') throw argType(`options.${name}`, 'of type string', options[name]);
    for (const name of ['minVersion', 'maxVersion']) if (options[name] != null && !['TLSv1', 'TLSv1.1', 'TLSv1.2', 'TLSv1.3'].includes(options[name])) throw fail('ERR_TLS_INVALID_PROTOCOL_VERSION', `${options[name]} is not a valid TLS protocol version`);
    if (server) {
      for (const name of ['handshakeTimeout', 'sessionTimeout']) if (options[name] !== undefined && typeof options[name] !== 'number') throw argType(`options.${name}`, 'of type number', options[name]);
      if (options.ticketKeys !== undefined && !ArrayBuffer.isView(options.ticketKeys)) throw argType('options.ticketKeys', 'an instance of Buffer, TypedArray, or DataView', options.ticketKeys);
      if (options.ticketKeys?.byteLength !== undefined && options.ticketKeys.byteLength !== 48) throw invalid('options.ticketKeys', options.ticketKeys, 'must be exactly 48 bytes');
    }
    if (options.pfx) throw unsupported('PFX certificates');
    if (options.cert && options.key && typeof options.passphrase !== 'string') call('web.tcp.secure', null, { cert: pem(options.cert), key: pem(options.key) });
  };
  class TLSSocket extends Socket {
    constructor(socket, options = {}) {
      const settings = options.secureContext?.context ?? options;
      if (settings.pfx) throw unsupported('PFX certificates');
      if (options.isServer) {
        if (options.SNICallback != null && typeof options.SNICallback !== 'function') throw argType('options.SNICallback', 'of type function', options.SNICallback);
        super(); Object.assign(this, { encrypted: true, authorized: false, authorizationError: null, alpnProtocol: false, _tlsServer: options.server ?? null, _check: null, _settings: {} });
      } else {
        super(options); this.encrypted = true; this.authorized = false; this.authorizationError = null; this.alpnProtocol = false; this.servername = options.servername || options.host || 'localhost';
        this._settings = { servername: this.servername, ca: pem(settings.ca) ?? defaultCA, cert: pem(settings.cert), key: pem(settings.key), alpn: alpn(options.ALPNProtocols), reject: !!(options.rejectUnauthorized ?? globalThis.process?.env.NODE_TLS_REJECT_UNAUTHORIZED !== '0'), session: options.session && +/^omapp-session:(\d+):\d+$/.exec(Buffer.from(options.session).toString('latin1'))?.[1] || undefined };
        this._check = typeof options.checkServerIdentity === 'function' ? options.checkServerIdentity : null; this._settings.check = !!this._check;
      }
      // No application byte goes out before secureConnect is decided.
      const write = this._write, final = this._final;
      this._write = (chunk, encoding, callback) => { if (this._verified) write(chunk, encoding, callback); else { this._written = callback; this._held = () => write(chunk, encoding, callback); } };
      this._final = callback => { if (this._verified) final(callback); else this._held = () => final(callback); };
      if (!socket) return;
      const attach = () => {
        this._socket = socket._socket; this._handle = new Handle(this); this._address = socket._address; socket._upgrade = this; this.connecting = false;
        // The socket of a TLS server starts TLS by itself, before it reads.
        if (!options.isServer) call('web.tcp.tls', this._socket, this._settings);
      };
      this.once('close', () => socket.destroy());
      if (socket._socket !== undefined) attach();
      // As in Node.js, a `net.Socket` that is not connected yet gets TLS when it connects.
      else if (socket instanceof Socket && !socket.destroyed) { this.connecting = true; socket.once('connect', attach).once('error', error => this.destroy(error)); }
      else throw fail('ERR_SOCKET_CLOSED', 'Socket is closed', Error);
    }
    connect(...args) { this._opened = () => call('web.tcp.tls', this._socket, this._settings); return super.connect(...args); }
    getProtocol() { return this._secure?.protocol ?? null; }
    getCipher() {
      const { cipher, protocol } = this._secure ?? {};
      if (!cipher) return;
      const standardName = 'TLS_' + (cipher >> 8 === 0x13 ? '' : `ECDHE_${[0xc02f, 0xc030, 0xcca8].includes(cipher) ? 'RSA' : 'ECDSA'}_WITH_`) + ([0x1301, 0xc02b, 0xc02f].includes(cipher) ? 'AES_128_GCM_SHA256' : [0x1302, 0xc02c, 0xc030].includes(cipher) ? 'AES_256_GCM_SHA384' : 'CHACHA20_POLY1305_SHA256');
      return { name: protocol === 'TLSv1.3' ? standardName : standardName.slice(4).replace('_WITH_', '_').replace(/AES_(\d+)/, 'AES$1').replace('POLY1305_SHA256', 'POLY1305').replaceAll('_', '-'), standardName, version: protocol };
    }
    getPeerCertificate(detailed) {
      if (this.destroyed) return null;
      const chain = this._secure?.chain;
      if (!chain?.length) return {};
      const certs = chain.map(der => io().certificateDetails(der));
      if (!detailed) return certs[0];
      // As in Node.js, the chain goes on to a root of the trust store, and a root is its own issuer.
      const { X509Certificate } = io().crypto, x509 = new X509Certificate(chain.at(-1));
      if (!x509.checkIssued(x509)) {
        const text = [].concat(this._settings.ca ?? rootCertificates).join('\n');
        if (trust?.[0] !== text) trust = [text, text.match(/-----BEGIN CERTIFICATE-----[^-]+-----END CERTIFICATE-----/g)?.map(pem => new X509Certificate(pem)) ?? []];
        const root = trust[1].find(root => x509.checkIssued(root) && root.checkIssued(root));
        if (root) certs.push(root.toLegacyObject());
      }
      for (let i = 1; i < certs.length; i++) certs[i - 1].issuerCertificate = certs[i];
      const last = certs.at(-1);
      if (last.issuer && Object.entries(last.issuer).join() === Object.entries(last.subject).join()) last.issuerCertificate = last;
      return certs[0];
    }
    getCertificate() { if (this.destroyed) return null; const der = this._localCert(); return der ? io().certificateDetails(der) : {}; }
    getPeerX509Certificate() { const der = this._secure?.chain[0]; return der && new (io().crypto.X509Certificate)(der); }
    getX509Certificate() { const der = this._localCert(); return der && new (io().crypto.X509Certificate)(der); }
    _localCert() {
      if (!this._secure) return;
      const text = this._tlsServer ? this._localPem ?? this._tlsServer._tls.cert : this._settings.cert, base64 = text && /-----BEGIN CERTIFICATE-----([^-]+)-----END/.exec(text)?.[1];
      return base64 && Buffer.from(base64, 'base64');
    }
    // The session is a name for sessions that this process keeps.
    getSession() { return this._session; }
    isSessionReused() { return !!this._secure?.resumed; }
    getEphemeralKeyInfo() { const [name, size] = groups[this._secure?.group] ?? []; return this._tlsServer || !name ? {} : { type: 'ECDH', name, size }; }
    // rustls never renegotiates.
    disableRenegotiation() {}
    renegotiate(options, callback) {
      if (options === null || typeof options !== 'object') throw argType('options', 'of type object', options);
      if (callback !== undefined && typeof callback !== 'function') throw argType('callback', 'of type function', callback);
      if (!this.destroyed && callback) process.nextTick(callback, fail('ERR_TLS_RENEGOTIATE', 'Attempt to renegotiate TLS session failed', Error));
      return false;
    }
    setServername(name) {
      if (typeof name !== 'string') throw argType('name', 'of type string', name);
      if (this._tlsServer) throw fail('ERR_TLS_SNI_FROM_SERVER', 'Cannot issue SNI from a TLS server-side socket', Error);
      this.servername = this._settings.servername = name;
    }
  }
  // A TLS server is a TCP server that wraps each connection. `requestCert` is not supported.
  class TLSServer extends Server {
    constructor(options, listener) {
      if (typeof options === 'function') { listener = options; options = {}; }
      options ??= {};
      if (options === null || typeof options !== 'object') throw argType('options', 'of type object', options);
      const settings = options.secureContext?.context ?? options;
      secure(settings, true);
      if (options.SNICallback != null && typeof options.SNICallback !== 'function') throw argType('options.SNICallback', 'of type function', options.SNICallback);
      super(options);
      this._tls = { cert: pem(settings.cert), key: pem(settings.key), alpn: alpn(options.ALPNProtocols), sni: !!options.SNICallback, handshakeTimeout: options.handshakeTimeout };
      this._contexts = []; this._sni = options.SNICallback;
      if (listener) this.on('secureConnection', listener);
      this.on('connection', socket => {
        const secure = new TLSSocket(socket, { ...options, isServer: true, server: this });
        secure.on('error', error => { if (!secure._verified) this.emit('tlsClientError', error, secure); });
      });
    }
    // The next connections use the new certificate and key.
    setSecureContext(options) {
      if (options === null || typeof options !== 'object') throw argType('options', 'of type object', options);
      if (options.pfx) throw unsupported('PFX certificates');
      this._tls = { ...this._tls, cert: pem(options.cert), key: pem(options.key) };
      if (this.listening) call('web.tcp.secure', this._server, this._tls);
    }
    addContext(hostname, context) {
      if (!hostname) throw fail('ERR_TLS_REQUIRED_SERVER_NAME', '"servername" is required parameter for Server.addContext', Error);
      const pattern = new RegExp(`^${String(hostname).replace(/([.^$+?\-\\[\]{}])/g, '\\$1').replaceAll('*', '[^.]*')}$`, 'i');
      this._contexts.push([pattern, context instanceof SecureContext ? context : tls.createSecureContext(context)]);
      if (!this._tls.sni) { this._tls.sni = true; if (this.listening) call('web.tcp.secure', this._server, this._tls); }
    }
    // The server name of a client, before the handshake goes on. As in Node.js, the last matching context of `addContext()` wins.
    _hello(socket, name) {
      const done = (error, context) => {
        if (socket.destroyed) return;
        if (error) { socket.destroy(error); return; }
        const settings = context?.context ?? context;
        try { if (settings) socket._localPem = pem(settings.cert); call('web.tcp.hello', socket._socket, settings ? { cert: socket._localPem, key: pem(settings.key), alpn: this._tls.alpn, sni: true } : null); } catch (error) { socket.destroy(error); }
      };
      if (this._sni) this._sni(name, done); else done(null, this._contexts.findLast(([pattern]) => pattern.test(name))?.[1]);
    }
  }
  class SecureContext { constructor(options) { this.context = options; } }
  // The system roots load on first use, as the bundle reads each named export of `node:tls` when it loads.
  // The parsed certificates of the last trust list that getPeerCertificate(true) searched.
  let trust;
  const rootCertificates = new Proxy([], Object.fromEntries([...['set', 'defineProperty', 'deleteProperty'].map(trap => [trap, () => false]), ...['get', 'has', 'ownKeys', 'getOwnPropertyDescriptor'].map(trap => [trap, (_, ...args) => {
    roots ??= Object.freeze(call('web.tcp.roots', 'system'));
    const value = Reflect[trap](roots, ...args);
    // The empty array behind the proxy keeps a writable length, so no other descriptor can be fixed.
    return trap === 'getOwnPropertyDescriptor' && value ? args[0] === 'length' ? { ...value, writable: true } : { ...value, configurable: true } : value;
  }])]));
  const altnames = (hostname, cert) => {
    const names = String(cert.subjectaltname ?? '').split(', ').filter(Boolean), ip = call('web.tcp.ip', hostname);
    const match = pattern => { pattern = pattern.toLowerCase(); const host = hostname.toLowerCase(); return pattern === host || pattern.startsWith('*.') && host.endsWith(pattern.slice(1)) && !host.slice(0, -pattern.length + 1).includes('.'); };
    if (ip) return names.includes('IP Address:' + hostname) ? null : `IP: ${hostname} is not in the cert's list: ${names.filter(name => name.startsWith('IP Address:')).join(', ')}`;
    const dns = names.filter(name => name.startsWith('DNS:')).map(name => name.slice(4));
    if (dns.length ? dns.some(match) : cert.subject?.CN && match(cert.subject.CN)) return null;
    return dns.length || cert.subject?.CN ? `Host: ${hostname}. is not in the cert's altnames: ${names.join(', ') || 'DNS:' + cert.subject.CN}` : 'Cert does not contain a DNS name';
  };
  const tls = {
    TLSSocket, Server: callable(TLSServer),
    connect(...args) {
      const callback = typeof args.at(-1) === 'function' ? args.pop() : undefined, options = { ...args.slice(1).find(value => value !== null && typeof value === 'object'), ...normalize(args)[0] };
      if ('checkServerIdentity' in options && typeof options.checkServerIdentity !== 'function') throw argType('options.checkServerIdentity', 'of type function', options.checkServerIdentity);
      if (options.servername && call('web.tcp.ip', options.servername)) throw invalid('options.servername', options.servername, 'must not be an IP address, as RFC 6066 forbids it');
      secure(options.secureContext?.context ?? options);
      const socket = new TLSSocket(options.socket, options);
      if (callback) socket.once('secureConnect', callback);
      if (!options.socket) socket.connect(options); else if (options.timeout) socket.setTimeout(options.timeout);
      return socket;
    },
    createServer: (options, listener) => new TLSServer(options, listener), SecureContext, createSecureContext: (options = {}) => { secure(options); return new SecureContext(options); },
    get rootCertificates() { return rootCertificates; },
    getCACertificates(type = 'default') {
      if (typeof type !== 'string') throw argType('type', 'of type string', type);
      if (!['default', 'system', 'bundled', 'extra'].includes(type)) throw invalid('type', type);
      extra ??= call('web.tcp.roots', 'extra');
      return type === 'extra' ? [...extra] : type === 'default' && defaultCA !== null ? defaultCA.split(/(?<=-----END CERTIFICATE-----)\s*/).filter(Boolean) : [...rootCertificates, ...type === 'default' ? extra : []];
    },
    setDefaultCACertificates(certs) {
      if (!Array.isArray(certs)) throw argType('certs', 'an instance of Array', certs);
      for (const [index, cert] of certs.entries()) if (typeof cert !== 'string' && !ArrayBuffer.isView(cert)) throw argType(`certs[${index}]`, 'of type string or an instance of ArrayBufferView', cert);
      defaultCA = pem(certs);
    },
    getCiphers: () => ciphers.map(name => name.toLowerCase()).sort(), DEFAULT_CIPHERS: ciphers.join(':'), getCertificateCompressionAlgorithms: () => [],
    convertALPNProtocols(protocols, out) {
      if (Array.isArray(protocols)) out.ALPNProtocols = Buffer.concat(protocols.map((name, index) => {
        const bytes = Buffer.from(String(name));
        if (bytes.length > 255) throw fail('ERR_OUT_OF_RANGE', `The byte length of the protocol at index ${index} exceeds the maximum length. It must be <= 255. Received ${bytes.length}`, RangeError);
        if (!bytes.length) throw invalid(`protocols[${index}]`, name, 'must be a non-empty string');
        return Buffer.concat([Buffer.of(bytes.length), bytes]);
      }));
      else if (ArrayBuffer.isView(protocols)) {
        const bytes = Buffer.from(protocols.buffer.slice(protocols.byteOffset, protocols.byteOffset + protocols.byteLength));
        let at = 0;
        while (at < bytes.length && bytes[at] && at + bytes[at] < bytes.length) at += bytes[at] + 1;
        if (at !== bytes.length) throw invalid('protocols', protocols, 'must be in the wire format of ALPN');
        out.ALPNProtocols = bytes;
      }
    },
    checkServerIdentity(hostname, cert) {
      hostname = String(hostname).replace(/^\[|\]$/g, '');
      const reason = altnames(hostname, cert ?? {});
      if (reason) return Object.assign(fail('ERR_TLS_CERT_ALTNAME_INVALID', `Hostname/IP does not match certificate's altnames: ${reason}`, Error), { reason, host: hostname, cert });
    },
    DEFAULT_MIN_VERSION: 'TLSv1.2', DEFAULT_MAX_VERSION: 'TLSv1.3', DEFAULT_ECDH_CURVE: 'auto', CLIENT_RENEG_LIMIT: 3, CLIENT_RENEG_WINDOW: 600,
  };
  const api = { Socket: callable(Socket), Stream: callable(Socket), Server: callable(Server), BlockList, SocketAddress, createServer: (...args) => new Server(...args), connect, createConnection: connect,
    getDefaultAutoSelectFamily: () => autoSelect, setDefaultAutoSelectFamily: value => { if (typeof value !== 'boolean') throw argType('value', 'of type boolean', value); autoSelect = value; },
    getDefaultAutoSelectFamilyAttemptTimeout: () => autoSelectTimeout, setDefaultAutoSelectFamilyAttemptTimeout: value => { autoSelectTimeout = attemptTimeout(value, 'value'); },
    isIP: value => call('web.tcp.ip', String(value)), isIPv4: value => call('web.tcp.ip', String(value)) === 4, isIPv6: value => call('web.tcp.ip', String(value)) === 6 };
  return { api, tls, callable, normalize, port, failure,
    // The connection goes to a WebSocket, which answers the upgrade request.
    websocket(socket, key, protocol) {
      const id = socket._socket;
      if (id === undefined) throw fail('ERR_SOCKET_CLOSED', 'Socket is closed', Error);
      const ws = __omappAcceptSocket(call('web.tcp.websocket', id, key, protocol));
      sockets.delete(id);
      socket._socket = undefined;
      // HTTP upgrade handlers still track the connection through the original socket.
      ws.addEventListener('close', () => socket.destroy(), { once: true });
      socket.once('close', () => ws.close());
      socket.once('finish', () => ws.close());
      return ws;
    },
    poll() {
      if (!sockets.size && !servers.size) return;
      each(call('web.tcp.poll'), event => {
        if (event.server !== undefined) {
          const server = servers.get(event.server); if (!server) return;
          const socket = new Socket(server._options); socket._address = event.address; socket._socket = event.id; socket._handle = new Handle(socket); sockets.set(event.id, socket);
          server._handle.onconnection(0, socket._handle); return;
        }
        const socket = sockets.get(event.id); if (!socket) return;
        if (event.kind === 'connect') {
          if (socket._server) return;
          socket._address = event.address; socket.connecting = false; if (event.attempted) socket.autoSelectFamilyAttemptedAddresses = event.attempted;
          if (socket._lookup) socket.emit('lookup', null, socket.remoteAddress, socket.remoteFamily === 'IPv6' ? 6 : 4, socket._lookup);
          // As in Node.js, a socket paused before it connects does not read.
          if (socket.isPaused()) { socket._paused = true; call('web.tcp.pause', event.id, true); }
          const queued = socket._queued; socket._queued = null; for (const run of queued ?? []) run();
          if (socket._noDelay) socket._handle.setNoDelay?.(true);
          if (socket._keepAlive) socket._handle.setKeepAlive?.(true, socket._keepAliveDelay);
          if (socket._tos !== undefined) call('web.tcp.tos', event.id, socket._tos);
          socket.emit('connect'); socket.emit('ready');
        }
        else if (event.kind === 'data') { if (socket._idleGuard) { socket.destroy(); return; } const data = Buffer.from(decode(event.bytes).buffer); socket._bytesRead += data.length; socket._unrefTimer(); if (socket._onread) { (socket._rest ??= []).push(data); call('web.tcp.taken', event.id, event.size); socket._feed(); } else if (socket.push(data)) call('web.tcp.taken', event.id, event.size); else if (!socket._paused) { socket._paused = true; call('web.tcp.pause', event.id, true); } }
        else if (event.kind === 'written') { socket._unrefTimer(); const callback = socket._written; socket._written = null; callback?.(); }
        else if (event.kind === 'tls') { const next = socket._upgrade; if (next) { sockets.set(event.id, next); Object.assign(next, { _address: event.address, connecting: false, _paused: socket._paused }); next._handle ??= new Handle(next); socket._socket = undefined; socket._paused = false; } }
        else if (event.kind === 'hello') { socket.servername = event.servername; socket._tlsServer?._hello(socket, event.servername); }
        else if (event.kind === 'session') { socket._session = Buffer.from(`omapp-session:${event.session}:${socket._sessions = (socket._sessions ?? 0) + 1}`); socket.emit('session', socket._session); }
        else if (event.kind === 'secure') { socket.authorized = !event.error; socket.authorizationError = event.error ?? null; socket.alpnProtocol = event.alpn ?? false; let at = 0; const bytes = Buffer.from(decode(event.bytes).buffer), chain = event.sizes.map(size => bytes.subarray(at, at += size)); socket._secure = { ...event, raw: chain[0], chain };
          // A server does not ask for the certificate of the client, so the client is not authorized, as in Node.js.
          if (socket._tlsServer) Object.assign(socket, { servername: event.servername ?? false, authorized: false });
          // In TLS 1.3, the session comes later, and the one of the handshake does not resume.
          if (event.session) socket._session ??= Buffer.from(`omapp-session:${event.session}:0`);
          const mismatch = !event.error && socket._check?.(socket.servername, socket.getPeerCertificate());
          if (mismatch) { socket.authorized = false; socket.authorizationError = mismatch.code ?? mismatch.message; if (socket._settings.reject) { socket.destroy(mismatch); return; } }
          socket._verified = true; const held = socket._held; socket._held = null; held?.();
          if (socket._tlsServer) { socket.emit('secure'); socket._tlsServer.emit('secureConnection', socket); } else socket.emit('secureConnect'); }
        else if (event.kind === 'finish') { const callback = socket._finished; socket._finished = null; callback?.(); }
        else if (event.kind === 'end') {
          if (socket._onread) { (socket._rest ??= []).push(null); socket._feed(); return; }
          socket.push(null); socket.read(0);
          // As in Node.js, a socket at EOF keeps the process alive only while it writes: libuv stops reading it.
          socket._idle = true;
        }
        else if (event.kind === 'error') {
          const error = failure(event);
          if (event.attempted) socket.autoSelectFamilyAttemptedAddresses = event.attempted;
          if (socket._lookup && event.syscall === 'getaddrinfo') socket.emit('lookup', error, undefined, undefined, socket._lookup);
          socket.destroy(error);
        }
        else if (event.kind === 'close') { if (socket._readableState.ended && !socket.readableEnded) { socket._idle = true; socket.once('end', () => socket.destroy()); } else socket.destroy(); }
      }, event => (event.server !== undefined ? servers.get(event.server) : sockets.get(event.id))?._context);
    },
    pending: () => {
      // As in Node.js, a write or a shutdown in flight keeps the process alive also on an unreferenced socket.
      for (const value of sockets.values()) if (value._written || value._finished || value._referenced && (!value._idle && !value._paused || value.writableLength)) return true; for (const value of servers.values()) if (value._referenced) return true; return false; },
  };
};
