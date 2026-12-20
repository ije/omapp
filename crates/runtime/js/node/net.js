globalThis.__omappNet = (call, EventEmitter, streams, Buffer, { decode }, each) => {
  const sockets = new Map(), servers = new Map();
  const fail = (code, message, Type = TypeError) => Object.assign(new Type(message), { code });
  const port = (value, name = 'Port') => {
    const number = typeof value === 'string' && value.trim() ? Number(value) : value;
    if ((typeof value !== 'number' && typeof value !== 'string') || !Number.isInteger(number) || number < 0 || number > 65535) throw fail('ERR_SOCKET_BAD_PORT', `${name} should be >= 0 and < 65536. Received ${typeof value === 'string' ? `type string ('${value}')` : `type ${typeof value} (${String(value)})`}.`, RangeError);
    return number;
  };
  // Node.js lets these classes be called without `new`.
  const callable = Class => new Proxy(Class, { apply: (target, _, args) => new target(...args) });
  const pipe = value => typeof value === 'string' && !(Number(value) >= 0);
  const normalize = args => {
    const callback = typeof args.at(-1) === 'function' ? args.at(-1) : undefined, [first, second] = typeof args[0] === 'function' ? [] : args;
    const options = first !== null && typeof first === 'object' ? { ...first } : pipe(first) ? { path: first } : { port: first, ...(typeof second === 'string' ? { host: second } : {}) };
    return [options, callback];
  };
  const errno = code => { const value = globalThis.__omapp?.os.constants.errno[code]; return value === undefined ? undefined : -value; };
  const descriptions = { EADDRINUSE: 'address already in use', EADDRNOTAVAIL: 'address not available', EACCES: 'permission denied' };
  const failure = event => {
    if (event.alert) return Object.assign(new Error(`SSL alert number ${event.alert}`), { code: 'ERR_SSL_' + ({ 40: 'SSLV3_ALERT_HANDSHAKE_FAILURE', 42: 'SSLV3_ALERT_BAD_CERTIFICATE', 46: 'SSLV3_ALERT_CERTIFICATE_UNKNOWN', 48: 'TLSV1_ALERT_UNKNOWN_CA', 70: 'TLSV1_ALERT_PROTOCOL_VERSION', 80: 'TLSV1_ALERT_INTERNAL_ERROR', 112: 'TLSV1_UNRECOGNIZED_NAME', 116: 'TLSV13_ALERT_CERTIFICATE_REQUIRED', 120: 'TLSV1_ALERT_NO_APPLICATION_PROTOCOL' }[event.alert] ?? 'TLS_ALERT_' + event.alert) });
    if (event.message) return Object.assign(new Error(event.message), { code: event.code });
    const target = event.syscall === 'getaddrinfo' ? ` ${event.hostname}` : event.port !== undefined ? ` ${event.address}:${event.port}` : event.address !== undefined ? ` ${event.address}` : '';
    const message = event.syscall === 'listen' ? `listen ${event.code}: ${descriptions[event.code] ?? event.description}${target}` : `${event.syscall} ${event.code}${target}`;
    const error = Object.assign(new Error(message), { errno: event.errno ?? errno(event.code), code: event.code, syscall: event.syscall });
    for (const name of ['address', 'port', 'hostname']) if (event[name] !== undefined) error[name] = event[name];
    return error;
  };
  class Socket extends streams.Duplex {
    constructor(options = {}) {
      super({ ...options, allowHalfOpen: !!options.allowHalfOpen, emitClose: false, signal: undefined }); this._context = each.context(); if (options.signal) this._abortOn(options.signal); this.connecting = false; this.pending = true; this.bytesRead = 0; this._accepted = 0; this._referenced = true; this.allowHalfOpen = !!options.allowHalfOpen;
      // After the peer ends, the stream ends the writable side, and a later write fails with EPIPE as in Node.js.
      this.on('end', () => { if (!this.allowHalfOpen) this._fin = true; });
      this._read = () => { if (this._paused && !this.destroyed) { this._paused = false; call('web.tcp.pause', this._socket, false); } };
      this._write = (chunk, _encoding, callback) => {
        if (this._socket === undefined && !this.connecting) { callback(fail('ERR_SOCKET_CLOSED', 'Socket is closed', Error)); return; }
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
      if (options.fd !== undefined) { this._socket = call('web.tcp.open', options.fd); sockets.set(this._socket, this); this.pending = false; }
    }
    _abortOn(signal) {
      this._signal = signal;
      const abort = () => this.destroy(Object.assign(new Error('The operation was aborted', { cause: signal.reason }), { name: 'AbortError', code: 'ABORT_ERR' }));
      if (signal.aborted) queueMicrotask(abort); else { signal.addEventListener('abort', abort, { once: true }); this.once('close', () => signal.removeEventListener('abort', abort)); }
    }
    // As in Node.js, this counts the bytes that wait to be sent too.
    get bytesWritten() { return this._accepted; }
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
      if (this.destroyed) this._undestroy();
      const [options, listener] = normalize(args);
      if (options.path === undefined && options.port === undefined) throw fail('ERR_MISSING_ARGS', 'The "options" or "port" or "path" argument must be specified');
      if (options.path === undefined) {
        options.port = port(options.port, 'Port');
        if (options.localAddress && !call('web.tcp.ip', options.localAddress)) throw fail('ERR_INVALID_IP_ADDRESS', `Invalid IP address: ${options.localAddress}`);
        if (options.localPort != null) {
          if (typeof options.localPort !== 'number') throw fail('ERR_INVALID_ARG_TYPE', 'The "options.localPort" property must be of type number.');
          port(options.localPort, 'localPort');
        }
        if (options.family === 'IPv4') options.family = 4;
        if (options.family === 'IPv6') options.family = 6;
      }
      const ip = options.path === undefined && call('web.tcp.ip', options.host ??= 'localhost');
      const lookup = options.path === undefined && !ip;
      if (lookup && typeof options.lookup !== 'function' && options.family && options.family !== 4 && options.family !== 6)
        throw fail('ERR_INVALID_ARG_VALUE', "The property 'options.family' must be one of: 0, 4, 6.");
      if (listener) this.once('connect', listener);
      this.connecting = true; this.pending = true; this._lookup = lookup ? options.host : undefined;
      if (typeof options.lookup === 'function' && this._lookup) {
        this._lookup = undefined;
        options.lookup(options.host, { family: options.family ?? 0, hints: options.hints ?? 0, all: false }, (error, address, family) => {
          if (Array.isArray(address)) ({ address, family } = address[0] ?? {});
          this.emit('lookup', error, address, family, options.host);
          if (this.destroyed) return;
          if (error) this.destroy(error); else this._open({ ...options, host: address }, call('web.tcp.ip', address));
        });
      } else this._open(options, ip);
      if (options.timeout) this.setTimeout(options.timeout);
      if (options.signal && options.signal !== this._signal) this._abortOn(options.signal);
      return this;
    }
    _open(options, ip) {
      if (ip && options.blockList?.check(options.host, ip === 6 ? 'ipv6' : 'ipv4')) { process.nextTick(() => this.destroy(fail('ERR_IP_BLOCKED', `IP(${options.host}) is blocked by net.BlockList`, Error))); return; }
      const { host, port, path, localAddress, localPort } = options;
      this._socket = call('web.tcp.connect', path === undefined ? { host, port, family: ip || options.family, localAddress, localPort } : { path }); sockets.set(this._socket, this);
      this._opened?.();
      const pending = this._pending; this._pending = null; pending?.();
    }
    _destroy(error, callback) {
      // As in Node.js, a write in flight completes and a write that waits for the connection fails. Then the stream fails the queued writes and end().
      const written = this._batch ?? this._written, waiting = this.connecting || this._held;
      this._batch = this._written = this._pending = this._held = null;
      if (written) queueMicrotask(() => written(waiting ? fail('ERR_SOCKET_CLOSED_BEFORE_CONNECTION', 'Socket closed before the connection was established', Error) : null));
      if (this._socket !== undefined) { call('web.tcp.destroy', this._socket); sockets.delete(this._socket); this._socket = undefined; }
      clearTimeout(this._timer); this._timer = null; this.connecting = false; this.pending = false;
      this._server?._connections.delete(this);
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
    setNoDelay(value = true) { if (this._socket !== undefined) call('web.tcp.noDelay', this._socket, !!value); else if (!this.destroyed) this.once('connect', () => this.setNoDelay(value)); return this; }
    setKeepAlive(value = false, delay = 0) { if (this._socket !== undefined) call('web.tcp.keepAlive', this._socket, !!value, delay); else if (!this.destroyed) this.once('connect', () => this.setKeepAlive(value, delay)); return this; }
    setTimeout(delay, listener) {
      if (typeof delay !== 'number') throw fail('ERR_INVALID_ARG_TYPE', 'The "msecs" argument must be of type number.');
      if (!(delay >= 0 && delay < Infinity)) throw fail('ERR_OUT_OF_RANGE', `The value of "msecs" is out of range. It must be a non-negative finite number. Received ${delay}`, RangeError);
      if (listener !== undefined && typeof listener !== 'function') throw fail('ERR_INVALID_ARG_TYPE', 'The "callback" argument must be of type function.');
      this.timeout = delay; if (listener) this.once('timeout', listener); this._touch(); return this;
    }
    // Each read and write restarts the timer, so it is reused while the delay stays the same.
    _touch() {
      if (this._timer && this._timer._idleTimeout === this.timeout) this._timer.refresh();
      else { clearTimeout(this._timer); this._timer = this.timeout > 0 ? setTimeout(() => this.emit('timeout'), this.timeout).unref() : null; }
    }
    address() { return this.localAddress ? { address: this.localAddress, family: this.localAddress.includes(':') ? 'IPv6' : 'IPv4', port: this.localPort } : {}; }
    ref() { this._referenced = true; return this; }
    unref() { this._referenced = false; return this; }
    get _connecting() { return this.connecting; }
    get readyState() { return this.destroyed ? 'closed' : this.connecting ? 'opening' : this.readable && this.writable ? 'open' : this.readable ? 'readOnly' : this.writable ? 'writeOnly' : 'closed'; }
  }
  class Server extends EventEmitter {
    constructor(options, listener) { super(); if (typeof options === 'function') { listener = options; options = {}; } this._options = options ?? {}; this._referenced = true; this._connections = new Set(); this.listening = false; if (listener) this.on('connection', listener); }
    listen(...args) {
      if (this.listening) throw fail('ERR_SERVER_ALREADY_LISTEN', 'Listen method has been called more than once without closing.', Error);
      const [options, callback] = normalize(args);
      if (options.path === undefined) options.port = options.port == null ? 0 : port(options.port, 'options.port');
      if (callback) this.once('listening', callback);
      const result = call('web.tcp.listen', { ...options, tls: this._tls, pauseOnConnect: !!this._options.pauseOnConnect });
      if (result.error) { queueMicrotask(() => this.emit('error', failure(result.error))); return this; }
      this._server = result.id; this._address = result.address.path ?? result.address;
      servers.set(result.id, this); this._context = each.context(); this.listening = true; queueMicrotask(() => { if (this._server === result.id && this.listening) this.emit('listening'); });
      return this;
    }
    address() { return this.listening ? this._address : null; }
    close(callback) {
      if (typeof callback === 'function') this.once('close', this.listening ? callback : () => callback(fail('ERR_SERVER_NOT_RUNNING', 'Server is not running.', Error)));
      if (this.listening) { call('web.tcp.stop', this._server); servers.delete(this._server); this.listening = false; }
      this._closing = true; this._finishClose(); return this;
    }
    _finishClose() { if (this._closing && !this._connections.size) { this._closing = false; queueMicrotask(() => this.emit('close')); } }
    async [Symbol.asyncDispose]() { if (this.listening) await new Promise((resolve, reject) => this.close(error => error ? reject(error) : resolve())); }
    getConnections(callback) { queueMicrotask(() => callback(null, this._connections.size)); return this; }
    ref() { this._referenced = true; return this; }
    unref() { this._referenced = false; return this; }
  }
  const connect = (...args) => { const [options] = normalize(args); return new Socket(options).connect(...args); };
  const parseIP = (text, family) => {
    text = String(text);
    if (family === 'ipv4') { const parts = text.split('.'); return parts.length === 4 && parts.every(part => /^(?:0|[1-9]\d{0,2})$/.test(part) && part < 256) ? parts.reduce((n, part) => n << 8n | BigInt(part), 0xffffn) : undefined; }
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
    [Symbol.for('nodejs.util.inspect.custom')](depth, options, inspect) { return `SocketAddress ${inspect(this.toJSON(), options)}`; }
    static isSocketAddress(value) { return typeof value === 'object' && value !== null && #address in value; }
    static parse(input) {
      if (typeof input !== 'string') throw fail('ERR_INVALID_ARG_TYPE', `The "input" argument must be of type string. Received ${typeof input}`);
      try { const { hostname, port } = URL.parse(`http://${input}`); return hostname.startsWith('[') ? new SocketAddress({ address: hostname.slice(1, -1), port: port | 0, family: 'ipv6' }) : new SocketAddress({ address: hostname, port: port | 0 }); } catch {}
    }
  }
  class BlockList {
    #rules = [];
    #read(value, family = 'ipv4') {
      const text = SocketAddress.isSocketAddress(value) ? value.address : value, type = SocketAddress.isSocketAddress(value) ? value.family : familyOf(family), ip = parseIP(text, type);
      if (ip === undefined) throw fail('ERR_INVALID_ADDRESS', 'Invalid socket address', Error);
      return [ip, text, type === 'ipv4' ? 'IPv4' : 'IPv6'];
    }
    addAddress(address, family) { const [ip, text, type] = this.#read(address, family); this.#rules.unshift([`Address: ${type} ${text}`, ip, ip]); }
    addRange(start, end, family) {
      const [low, from, type] = this.#read(start, family), [high, to] = this.#read(end, family);
      if (high < low) throw fail('ERR_INVALID_ARG_VALUE', `The argument 'start' must come before end. Received '${from}'`);
      this.#rules.unshift([`Range: ${type} ${from}-${to}`, low, high]);
    }
    addSubnet(network, prefix, family) {
      const [ip, text, type] = this.#read(network, family), bits = type === 'IPv4' ? 32 : 128;
      if (!Number.isInteger(prefix) || prefix < 0 || prefix > bits) throw fail('ERR_OUT_OF_RANGE', `The value of "prefix" is out of range. It must be >= 0 && <= ${bits}. Received ${prefix}`, RangeError);
      const mask = (1n << BigInt(bits - prefix)) - 1n;
      this.#rules.unshift([`Subnet: ${type} ${text}/${prefix}`, ip & ~mask, ip | mask]);
    }
    check(address, family) { try { const [ip] = this.#read(address, family); return this.#rules.some(([, low, high]) => ip >= low && ip <= high); } catch { return false; } }
    get rules() { return this.#rules.map(([text]) => text); }
    toJSON() { return this.rules; }
    fromJSON(data) {
      for (const rule of typeof data === 'string' ? JSON.parse(data) : data) {
        const [, kind, type, value] = /^(Address|Range|Subnet): IPv([46]) (.+)$/.exec(rule) ?? [], family = 'ipv' + type;
        if (kind === 'Address') this.addAddress(value, family);
        else if (kind === 'Range') this.addRange(...value.split('-'), family);
        else if (kind === 'Subnet') this.addSubnet(value.slice(0, value.lastIndexOf('/')), +value.slice(value.lastIndexOf('/') + 1), family);
      }
    }
    [Symbol.for('nodejs.util.inspect.custom')](depth, options, inspect) { return `BlockList ${inspect({ rules: this.rules }, options)}`; }
    static isBlockList(value) { return typeof value === 'object' && value !== null && #rules in value; }
  }
  const unsupported = what => fail('ERR_FEATURE_UNAVAILABLE_ON_PLATFORM', `TLS ${what} are not supported`, Error);
  class TLSSocket extends Socket {
    constructor(socket, options = {}) {
      const settings = options.secureContext?.context ?? options;
      if (settings.pfx) throw unsupported('PFX certificates');
      if (options.isServer) {
        super(); Object.assign(this, { encrypted: true, authorized: false, authorizationError: null, alpnProtocol: false, _tlsServer: options.server ?? null, _check: null, _settings: {} });
      } else {
        super(options); this.encrypted = true; this.authorized = false; this.authorizationError = null; this.alpnProtocol = false; this.servername = options.servername || options.host || 'localhost';
        this._settings = { servername: this.servername, ca: settings.ca && [].concat(settings.ca).join('\n'), cert: settings.cert && [].concat(settings.cert).join('\n'), key: settings.key && [].concat(settings.key).join('\n'), alpn: [...options.ALPNProtocols ?? []].map(item => Buffer.from(item).toString('latin1')), reject: !!(options.rejectUnauthorized ?? globalThis.process?.env.NODE_TLS_REJECT_UNAUTHORIZED !== '0') };
        this._check = typeof options.checkServerIdentity === 'function' ? options.checkServerIdentity : null; this._settings.check = !!this._check;
      }
      // No application byte goes out before secureConnect is decided.
      const write = this._write, final = this._final;
      this._write = (chunk, encoding, callback) => { if (this._verified) write(chunk, encoding, callback); else { this._written = callback; this._held = () => write(chunk, encoding, callback); } };
      this._final = callback => { if (this._verified) final(callback); else this._held = () => final(callback); };
      if (!socket) return;
      if (socket._socket === undefined) throw fail('ERR_SOCKET_CLOSED', 'Socket is closed', Error);
      this._socket = socket._socket; socket._upgrade = this; this.once('close', () => socket.destroy());
      // The socket of a TLS server starts TLS by itself, before it reads.
      if (!options.isServer) call('web.tcp.tls', this._socket, this._settings);
    }
    connect(...args) { this._opened = () => call('web.tcp.tls', this._socket, this._settings); return super.connect(...args); }
    getProtocol() { return this._secure?.protocol ?? null; }
    getCipher() {
      const { cipher, protocol } = this._secure ?? {};
      if (!cipher) return;
      const standardName = 'TLS_' + (cipher >> 8 === 0x13 ? '' : `ECDHE_${[0xc02f, 0xc030, 0xcca8].includes(cipher) ? 'RSA' : 'ECDSA'}_WITH_`) + ([0x1301, 0xc02b, 0xc02f].includes(cipher) ? 'AES_128_GCM_SHA256' : [0x1302, 0xc02c, 0xc030].includes(cipher) ? 'AES_256_GCM_SHA384' : 'CHACHA20_POLY1305_SHA256');
      return { name: protocol === 'TLSv1.3' ? standardName : standardName.slice(4).replace('_WITH_', '_').replace(/AES_(\d+)/, 'AES$1').replace('POLY1305_SHA256', 'POLY1305').replaceAll('_', '-'), standardName, version: protocol };
    }
    getPeerCertificate() { const { raw, fingerprint, fingerprint256 } = this._secure ?? {}; return raw ? { raw, fingerprint, fingerprint256 } : {}; }
  }
  // A TLS server is a TCP server that wraps each connection. `SNICallback` and `requestCert` are not supported.
  class TLSServer extends Server {
    constructor(options, listener) {
      if (typeof options === 'function') { listener = options; options = {}; }
      options ??= {};
      if ((options.secureContext?.context ?? options).pfx) throw unsupported('PFX certificates');
      super(options);
      const settings = options.secureContext?.context ?? options, pem = value => value && [].concat(value).join('\n');
      this._tls = { cert: pem(settings.cert), key: pem(settings.key), alpn: [...options.ALPNProtocols ?? []].map(item => Buffer.from(item).toString('latin1')) };
      if (listener) this.on('secureConnection', listener);
      this.on('connection', socket => {
        const secure = new TLSSocket(socket, { ...options, isServer: true, server: this });
        secure.on('error', error => { if (!secure._verified) this.emit('tlsClientError', error, secure); });
      });
    }
  }
  const tls = {
    TLSSocket, Server: TLSServer,
    connect(...args) {
      const callback = typeof args.at(-1) === 'function' ? args.pop() : undefined, options = { ...args.slice(1).find(value => value !== null && typeof value === 'object'), ...normalize(args)[0] };
      const socket = new TLSSocket(options.socket, options);
      if (callback) socket.once('secureConnect', callback);
      if (!options.socket) socket.connect(options); else if (options.timeout) socket.setTimeout(options.timeout);
      return socket;
    },
    createServer: (options, listener) => new TLSServer(options, listener), createSecureContext: (options = {}) => ({ context: options }), rootCertificates: Object.freeze([]), getCACertificates: () => [], setDefaultCACertificates() {}, getCiphers: () => [], checkServerIdentity() {},
    DEFAULT_MIN_VERSION: 'TLSv1.2', DEFAULT_MAX_VERSION: 'TLSv1.3', DEFAULT_ECDH_CURVE: 'auto', CLIENT_RENEG_LIMIT: 3, CLIENT_RENEG_WINDOW: 600,
  };
  let autoSelect = false, autoSelectTimeout = 250;
  const api = { Socket: callable(Socket), Stream: callable(Socket), Server: callable(Server), BlockList, SocketAddress, createServer: (...args) => new Server(...args), connect, createConnection: connect,
    getDefaultAutoSelectFamily: () => autoSelect, setDefaultAutoSelectFamily: value => { autoSelect = !!value; },
    getDefaultAutoSelectFamilyAttemptTimeout: () => autoSelectTimeout, setDefaultAutoSelectFamilyAttemptTimeout: value => { autoSelectTimeout = Math.max(10, Number(value)); },
    isIP: value => call('web.tcp.ip', String(value)), isIPv4: value => call('web.tcp.ip', String(value)) === 4, isIPv6: value => call('web.tcp.ip', String(value)) === 6 };
  return { api, tls, callable, normalize, port, failure,
    // The connection goes to a WebSocket, which answers the upgrade request.
    websocket(socket, key, protocol) {
      const id = socket._socket;
      if (id === undefined) throw fail('ERR_SOCKET_CLOSED', 'Socket is closed', Error);
      sockets.delete(id); socket._socket = undefined; socket.destroy();
      return __omappAcceptSocket(call('web.tcp.websocket', id, key, protocol));
    },
    poll() {
      if (!sockets.size && !servers.size) return;
      each(call('web.tcp.poll'), event => {
        if (event.server !== undefined) {
          const server = servers.get(event.server); if (!server) return;
          if (server._options.blockList?.check(event.address.remoteAddress, event.address.remoteFamily === 'IPv6' ? 'ipv6' : 'ipv4')) return call('web.tcp.destroy', event.id);
          if (server._connections.size >= server.maxConnections) { call('web.tcp.destroy', event.id); server.emit('drop', { ...event.address }); return; }
          const socket = new Socket(server._options); Object.assign(socket, event.address); socket._socket = event.id; socket._server = server; socket.pending = false;
          sockets.set(event.id, socket); server._connections.add(socket); if (server._options.pauseOnConnect) { socket._paused = true; socket.pause(); } server.emit('connection', socket); return;
        }
        const socket = sockets.get(event.id); if (!socket) return;
        if (event.kind === 'connect') { if (socket._server) return; Object.assign(socket, event.address); socket.connecting = socket.pending = false; if (socket._lookup) socket.emit('lookup', null, socket.remoteAddress, socket.remoteFamily === 'IPv6' ? 6 : 4, socket._lookup); socket.emit('connect'); socket.emit('ready'); }
        else if (event.kind === 'data') { if (socket._idleGuard) { socket.destroy(); return; } const data = Buffer.from(decode(event.bytes).buffer); socket.bytesRead += data.length; socket._touch(); if (socket.push(data)) call('web.tcp.taken', event.id, event.size); else if (!socket._paused) { socket._paused = true; call('web.tcp.pause', event.id, true); } }
        else if (event.kind === 'written') { socket._touch(); const callback = socket._written; socket._written = null; callback?.(); }
        else if (event.kind === 'tls') { const next = socket._upgrade; if (next) { sockets.set(event.id, next); Object.assign(next, event.address, { connecting: false, pending: false, _paused: socket._paused }); socket._socket = undefined; socket._paused = false; } }
        else if (event.kind === 'secure') { socket.authorized = !event.error; socket.authorizationError = event.error ?? null; socket.alpnProtocol = event.alpn ?? false; socket._secure = { ...event, raw: Buffer.from(decode(event.bytes).buffer) };
          const mismatch = !event.error && socket._check?.(socket.servername, socket.getPeerCertificate());
          if (mismatch) { socket.authorized = false; socket.authorizationError = mismatch.code ?? mismatch.message; if (socket._settings.reject) { socket.destroy(mismatch); return; } }
          socket._verified = true; const held = socket._held; socket._held = null; held?.();
          if (socket._tlsServer) { socket.emit('secure'); socket._tlsServer.emit('secureConnection', socket); } else socket.emit('secureConnect'); }
        else if (event.kind === 'finish') { const callback = socket._finished; socket._finished = null; callback?.(); }
        else if (event.kind === 'end') {
          socket.push(null); socket.read(0);
          // As in Node.js, a socket at EOF keeps the process alive only while it writes: libuv stops reading it.
          socket._idle = true;
        }
        else if (event.kind === 'error') socket.destroy(failure(event));
        else if (event.kind === 'close') { if (socket._readableState.ended && !socket.readableEnded) { socket._idle = true; socket.once('end', () => socket.destroy()); } else socket.destroy(); }
      }, event => (event.server !== undefined ? servers.get(event.server) : sockets.get(event.id))?._context);
    },
    pending: () => {
      // As in Node.js, a write or a shutdown in flight keeps the process alive also on an unreferenced socket.
      for (const value of sockets.values()) if (value._written || value._finished || value._referenced && (!value._idle || value.writableLength)) return true; for (const value of servers.values()) if (value._referenced) return true; return false; },
  };
};
