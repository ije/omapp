'use strict';
globalThis.__omappCrypto = (call, decodeBytes, later, base, plainBuffer, bufferSource) => {
  const internal = globalThis.__omappInternal;
  const keys = new WeakMap();
  // The first `.buffer` read of a new array makes JSC allocate an ArrayBuffer, so plain byte arrays go to native calls as they are.
  // Kept values stay plain views: they are read with array methods. Empty ones may be detached.
  const bytes = (value, kept) => !kept && value instanceof Uint8Array && value.length && Object.getPrototypeOf(value) === Uint8Array.prototype && plainBuffer(value.buffer) ? value : bufferSource(value);
  // The algorithm getters may detach the buffer of the data: then it has no bytes.
  const live = view => view.length ? view : new Uint8Array(0);
  const encode = value => value.toBase64({ alphabet: 'base64url', omitPadding: true });
  const decode = value => Uint8Array.fromBase64(value.replaceAll('-', '+').replaceAll('_', '/'));
  const names = ['HMAC', 'AES-GCM', 'AES-CBC', 'AES-CTR', 'AES-KW', 'ECDSA', 'ECDH', 'Ed25519', 'X25519', 'RSASSA-PKCS1-v1_5', 'RSA-PSS', 'RSA-OAEP', 'PBKDF2', 'HKDF', 'SHA-1', 'SHA-256', 'SHA-384', 'SHA-512', 'ChaCha20-Poly1305'];
  const fail = (message, type = 'NotSupportedError') => { throw new DOMException(message, type); };
  const typeError = message => { throw new TypeError(message); };
  const sizes = { 'SHA-1': 20, 'SHA-256': 32, 'SHA-384': 48, 'SHA-512': 64 };
  const curves = { 'P-256': ['2a8648ce3d030107', 32], 'P-384': ['2b81040022', 48], 'P-521': ['2b81040023', 66] };
  const oids = { ECDSA: '2a8648ce3d0201', ECDH: '2a8648ce3d0201', Ed25519: '2b6570', X25519: '2b656e', 'RSASSA-PKCS1-v1_5': '2a864886f70d010101', 'RSA-PSS': '2a864886f70d010101', 'RSA-OAEP': '2a864886f70d010101' };
  const secretUsages = kind => kind === 'HMAC' ? ['sign', 'verify'] : kind === 'PBKDF2' || kind === 'HKDF' ? ['deriveBits', 'deriveKey'] : kind === 'AES-KW' ? ['wrapKey', 'unwrapKey'] : ['encrypt', 'decrypt', 'wrapKey', 'unwrapKey'];
  // The usages of a private and a public key of each algorithm.
  const pairUsages = kind => kind === 'ECDH' || kind === 'X25519' ? [['deriveBits', 'deriveKey'], []] : kind === 'RSA-OAEP' ? [['decrypt', 'unwrapKey'], ['encrypt', 'wrapKey']] : [['sign'], ['verify']];
  const jwkAlg = (kind, hash) => kind === 'RSA-OAEP' ? 'RSA-OAEP' + (hash === 'SHA-1' ? '' : hash.slice(3)) : (kind === 'RSA-PSS' ? 'PS' : 'RS') + hash.slice(4);
  const der = (input, at = 0, whole) => {
    let length = input[at + 1], start = at + 2;
    if (length > 127) { const count = length & 127; length = 0; for (let i = 0; i < count; i++) length = length * 256 + input[start++]; }
    if (!(start + length <= input.length) || (whole && (input[at] !== 0x30 || start + length !== input.length))) fail('Invalid DER key', 'DataError');
    return [input[at], input.subarray(start, start + length), start + length];
  };
  const items = input => { const list = []; for (let at = 0; at < input.length;) { const [tag, value, next] = der(input, at); list.push([tag, value]); at = next; } return list; };
  const tlv = (tag, ...parts) => {
    const n = parts.reduce((sum, part) => sum + part.length, 0), head = [tag, ...(n < 128 ? [n] : n < 256 ? [129, n] : [130, n >> 8, n & 255])], result = new Uint8Array(head.length + n);
    result.set(head); let at = head.length; for (const part of parts) { result.set(part, at); at += part.length; } return result;
  };
  const trim = value => { let i = 0; while (i < value.length - 1 && !value[i]) i++; return value.subarray(i); };
  const int = value => { value = trim(value); return tlv(2, ...(value[0] > 127 ? [Uint8Array.of(0)] : []), value); };
  const oid = hex => tlv(6, Uint8Array.fromHex(hex));
  const aes = kind => kind === 'AES-GCM' || kind === 'AES-CBC' || kind === 'AES-CTR' || kind === 'AES-KW';
  const CHACHA = 'ChaCha20-Poly1305', AES = ['AES-CTR', 'AES-CBC', 'AES-GCM', 'AES-KW'], RSA = ['RSASSA-PKCS1-v1_5', 'RSA-PSS', 'RSA-OAEP'], EC = ['ECDSA', 'ECDH'];
  // The members of the parameters of each operation and algorithm, as in the WebIDL dictionaries. `!` marks a required one.
  const table = (...rows) => Object.fromEntries(rows.flatMap(([list, members]) => list.map(kind => [kind, members ? members.split(' ') : []])));
  const ops = {
    digest: table([Object.keys(sizes)]),
    generateKey: table([RSA, 'modulusLength! publicExponent! hash!'], [EC, 'namedCurve!'], [['Ed25519', 'X25519', CHACHA]], [['HMAC'], 'hash! length'], [AES, 'length!']),
    importKey: table([RSA, 'hash!'], [EC, 'namedCurve!'], [['Ed25519', 'X25519', CHACHA, 'PBKDF2', 'HKDF', ...AES]], [['HMAC'], 'hash! length']),
    sign: table([['RSASSA-PKCS1-v1_5', 'Ed25519', 'HMAC']], [['RSA-PSS'], 'saltLength!'], [['ECDSA'], 'hash!']),
    encrypt: table([['RSA-OAEP'], 'label'], [['AES-CTR'], 'counter! length!'], [['AES-CBC'], 'iv!'], [['AES-GCM', CHACHA], 'additionalData iv! tagLength']),
    deriveBits: table([['ECDH', 'X25519'], 'public!'], [['HKDF'], 'hash! info! salt!'], [['PBKDF2'], 'hash! iterations! salt!']),
    'get key length': table([AES, 'length!'], [['HMAC'], 'hash! length'], [['HKDF', 'PBKDF2', CHACHA]]),
    wrapKey: table([['AES-KW']]),
  };
  ops.verify = ops.sign; ops.decrypt = ops.encrypt; ops.unwrapKey = ops.wrapKey;
  const range = (value, max) => { value = Math.trunc(+value); return value >= 0 && value <= max ? value : typeError('The value is out of range'); };
  const convert = {
    hash: value => normalize('digest', value),
    publicExponent: value => value instanceof Uint8Array ? value.slice() : typeError('Expected a Uint8Array'),
    namedCurve: String,
    public: value => keys.has(value) ? value : typeError('Expected a CryptoKey'),
    tagLength: value => range(value, 255),
    length: (value, kind, op) => range(value, kind === 'HMAC' ? 2 ** 32 - 1 : op === 'encrypt' || op === 'decrypt' ? 255 : 65535),
    modulusLength: value => range(value, 2 ** 32 - 1), saltLength: value => range(value, 2 ** 32 - 1), iterations: value => range(value, 2 ** 32 - 1),
  };
  // An algorithm name matches in ASCII case.
  const canonical = algorithm => {
    let value = typeof algorithm === 'object' && algorithm !== null ? algorithm.name : String(algorithm);
    if (value === undefined) typeError('The algorithm needs a name');
    value = String(value).replace(/[a-z]+/g, part => part.toUpperCase());
    return names.find(known => known.toUpperCase() === value);
  };
  const normalize = (op, algorithm) => {
    const kind = canonical(algorithm), members = ops[op][kind], result = { name: kind };
    if (!members) fail(`Unrecognized algorithm name for ${op}`);
    for (const member of members) {
      const key = member.replace('!', ''), value = typeof algorithm === 'object' ? algorithm[key] : undefined;
      if (value !== undefined) result[key] = (convert[key] ?? (value => bufferSource(value).slice()))(value, kind, op);
      else if (key !== member) typeError(`The ${kind} algorithm needs ${key}`);
    }
    return result;
  };
  const usageNames = ['encrypt', 'decrypt', 'sign', 'verify', 'deriveKey', 'deriveBits', 'wrapKey', 'unwrapKey', 'encapsulateKey', 'encapsulateBits', 'decapsulateKey', 'decapsulateBits'];
  const strings = value => typeof value === 'object' && value !== null ? [...value].map(String) : typeError('Expected a sequence');
  const usageList = value => {
    const list = strings(value);
    return list.some(usage => !usageNames.includes(usage)) ? typeError('Invalid key usage') : [...new Set(list)];
  };
  const keyFormat = value => ['raw', 'spki', 'pkcs8', 'jwk', 'raw-public', 'raw-private', 'raw-seed', 'raw-secret'].includes(value = String(value)) ? value : typeError('Invalid key format');
  const keyOf = value => keys.get(value) ?? typeError('Expected a CryptoKey');
  // The checks of parameters that need no key, for the operations and SubtleCrypto.supports().
  const check = (op, alg, length) => {
    const kind = alg.name;
    if (op === 'generateKey') {
      if (alg.namedCurve !== undefined && !curves[alg.namedCurve]) fail('Unsupported named curve');
      if (alg.publicExponent && (!(alg.modulusLength >= 1024) || alg.modulusLength % 8 || !['03', '010001'].includes(trim(alg.publicExponent).toHex().padStart(2, '0')))) fail('Unsupported RSA key parameters', 'OperationError');
      if ((aes(kind) && ![128, 192, 256].includes(alg.length)) || alg.length === 0) fail('Invalid key length', 'OperationError');
    } else if (op === 'importKey') {
      if (alg.namedCurve !== undefined && !curves[alg.namedCurve]) fail('Unsupported named curve');
      if (alg.length === 0) fail('Invalid key length', 'DataError');
    } else if (op === 'encrypt' || op === 'decrypt') {
      const tag = alg.tagLength ?? 128;
      if (kind === 'AES-CBC' && alg.iv.length !== 16) fail('The IV must be 16 bytes', 'OperationError');
      if (kind === 'AES-CTR' && (alg.counter.length !== 16 || !(alg.length >= 1 && alg.length <= 128))) fail('Invalid counter', 'OperationError');
      if (kind === 'AES-GCM' && (![32, 64, 96, 104, 112, 120, 128].includes(tag) || !alg.iv.length)) fail('Invalid AES-GCM parameters', 'OperationError');
      if (kind === CHACHA && (tag !== 128 || alg.iv.length !== 12)) fail('Invalid ChaCha20-Poly1305 parameters', 'OperationError');
    } else if (op === 'deriveBits') {
      let max = 255 * 8 * sizes[alg.hash?.name];
      if (alg.public) {
        const peer = keys.get(alg.public);
        if (peer.type !== 'public' || peer.algorithm.name !== kind) fail('The public key does not match', 'InvalidAccessError');
        max = 8 * (curves[peer.algorithm.namedCurve]?.[1] ?? 32);
      } else if (length === null || length % 8 || (kind === 'PBKDF2' && !alg.iterations)) fail('Invalid derivation parameters', 'OperationError');
      if (length > max) fail('The length is too long', 'OperationError');
    }
  };
  // The length of a key that deriveKey() makes.
  const keyLength = alg => {
    const kind = alg.name;
    if (aes(kind) && ![128, 192, 256].includes(alg.length)) fail('Invalid key length', 'OperationError');
    return kind === 'HMAC' ? alg.length || 8 * (sizes[alg.hash.name] > 32 ? 128 : 64) : kind === CHACHA ? 256 : alg.length ?? null;
  };
  class CryptoKey {
    #algorithm; #usages;
    constructor(...[token, data]) {
      if (token !== keys) throw new TypeError('Illegal constructor');
      keys.set(this, data);
    }
    get type() { return keys.get(this).type; }
    get extractable() { return keys.get(this).extractable; }
    get algorithm() { return this.#algorithm ??= structuredClone(keys.get(this).algorithm); }
    get usages() { return this.#usages ??= [...keys.get(this).usages]; }
  }
  for (const key of ['type', 'extractable', 'algorithm', 'usages']) Object.defineProperty(CryptoKey.prototype, key, { enumerable: true });
  Object.defineProperty(CryptoKey.prototype, Symbol.toStringTag, { value: 'CryptoKey', configurable: true });
  // Usages are in the order of the standard, as in Chrome and Node.js.
  const create = data => { data.usages = usageNames.filter(usage => data.usages.includes(usage)); return new CryptoKey(keys, data); };
  const access = (data, kind, operation) => {
    if (data.algorithm.name !== kind || !data.usages.includes(operation)) fail('Key does not permit this operation', 'InvalidAccessError');
    return data;
  };
  const derive = async (alg, data, length) => {
    const kind = data.algorithm.name;
    check('deriveBits', alg, length);
    if (kind === 'ECDH' || kind === 'X25519') {
      const peer = keys.get(alg.public);
      if (peer.algorithm.namedCurve !== data.algorithm.namedCurve) fail('The public key does not match', 'InvalidAccessError');
      let bits;
      try { bits = decodeBytes(call('web.crypto.ecdh', data.algorithm.namedCurve ?? kind, data.private, peer.public)); }
      catch (error) { fail(error.message, 'OperationError'); }
      if (length === null) return bits.buffer;
      const result = bits.slice(0, Math.ceil(length / 8));
      if (length % 8) result[result.length - 1] &= 0xff << (8 - length % 8);
      return result.buffer;
    }
    if (!length) return new ArrayBuffer(0);
    const pbkdf2 = kind === 'PBKDF2', digest = alg.hash.name.replace('-', '').toLowerCase();
    try { return decodeBytes(await later(pbkdf2 ? 'pbkdf2' : 'hkdf', ...(pbkdf2 ? [data.private, alg.salt, alg.iterations, length / 8, digest] : [digest, data.private, alg.salt, alg.info, length / 8]))).buffer; }
    catch (error) { fail(error.message, 'OperationError'); }
  };
  // Has no await, so Node's KeyObject.toCryptoKey() can use it.
  const importKey = (format, input, algorithm, extractable, usages) => {
    format = keyFormat(format);
    const jwk = format === 'jwk';
    if (jwk) {
      if ((input !== null && typeof input !== 'object') || ArrayBuffer.isView(input) || plainBuffer(input)) typeError('Expected a JsonWebKey');
      const source = input; input = {};
      for (const key of ['alg', 'crv', 'd', 'dp', 'dq', 'e', 'ext', 'k', 'key_ops', 'kty', 'n', 'oth', 'p', 'q', 'qi', 'use', 'x', 'y']) {
        const value = source?.[key];
        if (value !== undefined) input[key] = key === 'ext' ? !!value : key === 'key_ops' ? strings(value) : key === 'oth' ? value : String(value);
      }
    } else input = bufferSource(input);
    extractable = !!extractable; usages = usageList(usages);
    const alg = normalize('importKey', algorithm), kind = alg.name, kdf = kind === 'PBKDF2' || kind === 'HKDF';
    check('importKey', alg);
    // The key data is copied after the algorithm getters ran.
    if (!jwk) input = input.slice();
    let data, allowed;
    try {
      if (!oids[kind]) {
        allowed = secretUsages(kind);
        if (!(format === 'raw-secret' || (format === 'raw' && kind !== CHACHA) || (jwk && !kdf))) fail('Unsupported key format');
        if (usages.some(u => !allowed.includes(u))) fail('Invalid key usages', 'SyntaxError');
        if (kdf && extractable) fail('Derivation keys are not extractable', 'SyntaxError');
        if (jwk && (input.kty !== 'oct' || input.k === undefined)) fail('Invalid JWK', 'DataError');
        const secret = jwk ? decode(input.k) : input, bits = secret.length * 8, length = alg.length ?? bits;
        if ((!kdf && !bits) || (aes(kind) && ![128, 192, 256].includes(bits)) || (kind === CHACHA && bits !== 256) || length > bits || length <= bits - 8) fail('Invalid key length', 'DataError');
        if (jwk && input.alg !== undefined && input.alg !== (kind === 'HMAC' ? 'HS' + alg.hash.name.slice(4) : kind === CHACHA ? 'C20P' : 'A' + bits + (kind === 'AES-KW' ? 'KW' : kind.slice(4)))) fail('Invalid JWK algorithm', 'DataError');
        data = { type: 'secret', private: secret, algorithm: kind === 'HMAC' ? { name: kind, hash: alg.hash, length } : aes(kind) ? { name: kind, length } : { name: kind } };
      } else {
        const rsa = kind.startsWith('RSA'), curve = alg.namedCurve, size = curves[curve]?.[1], hash = alg.hash?.name, raw = format === 'raw-public' || format === 'raw';
        if ((rsa && raw) || format === 'raw-secret' || format === 'raw-private' || format === 'raw-seed') fail('Unsupported key format');
        const type = format === 'pkcs8' || (jwk && input.d !== undefined) ? 'private' : 'public';
        allowed = pairUsages(kind)[type === 'private' ? 0 : 1];
        if (usages.some(u => !allowed.includes(u))) fail('Invalid key usages', 'SyntaxError');
        if (raw) data = { type, public: input };
        else if (jwk) {
          const field = key => decode(input[key]);
          if (input.kty !== (rsa ? 'RSA' : curve ? 'EC' : 'OKP') || (!rsa && input.crv !== (curve ?? kind)) || (input.alg !== undefined && (rsa ? input.alg !== jwkAlg(kind, hash) : kind === 'ECDSA' ? input.alg !== 'ES' + (size === 66 ? 512 : size * 8) : kind === 'Ed25519' && input.alg !== kind && input.alg !== 'EdDSA'))) fail('Invalid JWK', 'DataError');
          data = rsa ? { type, public: tlv(0x30, int(field('n')), int(field('e'))), private: type === 'private' ? tlv(0x30, int(Uint8Array.of(0)), ...['n', 'e', 'd', 'p', 'q', 'dp', 'dq', 'qi'].map(key => int(field(key)))) : undefined }
            : { type, public: curve ? Uint8Array.of(4, ...field('x'), ...field('y')) : field('x'), private: type === 'private' ? field('d') : undefined };
          // The public key of a private JWK must be the one of its private key.
          if (!rsa && data.private && decodeBytes(call('web.crypto.generate', curve ?? kind.toLowerCase(), data.private).public).toHex() !== data.public.toHex()) fail('The JWK public key does not match its private key', 'DataError');
        } else {
          const list = items(der(input, 0, true)[1]), [[, id], parameter] = items(list[format === 'spki' ? 0 : 1][1]), key = list[format === 'spki' ? 1 : 2][1];
          if (id.toHex() !== oids[kind] || (curve && parameter?.[1].toHex() !== curves[curve][0])) fail('Key does not match the algorithm', 'DataError');
          if (format === 'spki') data = { type: 'public', public: key.slice(1) };
          else if (rsa) { const [, n, e] = items(der(key)[1]); data = { type: 'private', private: key.slice(), public: tlv(0x30, int(n[1]), int(e[1])) }; }
          else if (curve) {
            const fields = items(der(key)[1]), point = fields.find(([tag]) => tag === 0xa1), secret = fields[1][1].slice();
            data = { type: 'private', private: secret, public: point ? der(point[1])[1].slice(1) : decodeBytes(call('web.crypto.generate', curve, secret).public) };
          } else { const seed = der(key)[1].slice(); data = { type: 'private', private: seed, public: decodeBytes(call('web.crypto.generate', kind.toLowerCase(), seed).public) }; }
        }
        if (curve && (data.public[0] === 2 || data.public[0] === 3)) data.public = decodeBytes(call('web.crypto.point', curve, data.public));
        const length = data.private?.length;
        if (curve ? data.public.length !== 1 + 2 * size || data.public[0] !== 4 || (length !== undefined && length !== size) : !rsa && (data.public.length !== 32 || (length !== undefined && length !== 32))) fail('Invalid key length', 'DataError');
        const [n, e] = rsa ? items(der(data.public)[1]).map(([, value]) => trim(value)) : [];
        data.algorithm = rsa ? { name: kind, hash: alg.hash, modulusLength: (n.length - 1) * 8 + 32 - Math.clz32(n[0]), publicExponent: e.slice() } : curve ? { name: kind, namedCurve: curve } : { name: kind };
      }
    } catch (error) { if (error instanceof DOMException) throw error; fail('Invalid key data', 'DataError'); }
    if (!usages.length && data.type !== 'public') fail('Invalid key usages', 'SyntaxError');
    const use = aes(kind) || kind === CHACHA || kind === 'RSA-OAEP' || kind === 'ECDH' || kind === 'X25519' ? 'enc' : 'sig';
    if (jwk && ((input.ext === false && extractable) || (usages.length && input.use !== undefined && input.use !== use) || (input.key_ops && (new Set(input.key_ops).size !== input.key_ops.length || usages.some(u => !input.key_ops.includes(u)))))) fail('JWK usage mismatch', 'DataError');
    return create({ ...data, extractable, usages });
  };
  const exportKey = (format, data) => {
    const { name: kind, namedCurve, hash } = data.algorithm, rsa = kind.startsWith('RSA'), secret = data.type === 'private';
    if (kind === 'PBKDF2' || kind === 'HKDF') fail('The key cannot be exported');
    if (!data.extractable) fail('Key is not extractable', 'InvalidAccessError');
    if (format === 'raw-secret' || format === 'raw-public' || format === 'raw') {
      if (data.type === 'secret' ? format === 'raw-public' || (format === 'raw' && kind === CHACHA) : rsa || format === 'raw-secret') fail('Unsupported key export format');
      return data.type === 'secret' || !secret ? (data.public ?? data.private).slice().buffer : fail('Raw export needs a public or secret key', 'InvalidAccessError');
    }
    if (format === 'spki' || format === 'pkcs8') {
      if (data.type === 'secret') fail('Unsupported key export format');
      if (secret !== (format === 'pkcs8')) fail('Key type does not match the format', 'InvalidAccessError');
      const id = tlv(0x30, oid(oids[kind]), ...(rsa ? [Uint8Array.of(5, 0)] : namedCurve ? [oid(curves[namedCurve][0])] : []));
      return (secret ? tlv(0x30, int(Uint8Array.of(0)), id, tlv(4, rsa ? data.private : namedCurve ? tlv(0x30, int(Uint8Array.of(1)), tlv(4, data.private), tlv(0xa1, tlv(3, Uint8Array.of(0), data.public))) : tlv(4, data.private))) : tlv(0x30, id, tlv(3, Uint8Array.of(0), data.public))).buffer;
    }
    if (format !== 'jwk') fail('Unsupported key export format');
    let result;
    const common = { key_ops: [...data.usages], ext: true }, d = secret ? { d: encode(data.private) } : {};
    if (rsa) { const fields = items(der(secret ? data.private : data.public)[1]).slice(+secret); result = { ...common, kty: 'RSA', alg: jwkAlg(kind, hash.name), ...Object.fromEntries(fields.map(([, value], i) => [['n', 'e', 'd', 'p', 'q', 'dp', 'dq', 'qi'][i], encode(trim(value))])) }; }
    else if (namedCurve) { const size = curves[namedCurve][1]; result = { ...common, kty: 'EC', crv: namedCurve, x: encode(data.public.subarray(1, 1 + size)), y: encode(data.public.subarray(1 + size)), ...d }; }
    else if (kind === 'Ed25519' || kind === 'X25519') result = { ...common, kty: 'OKP', crv: kind, ...(kind === 'Ed25519' ? { alg: kind } : {}), x: encode(data.public), ...d };
    else result = { ...common, kty: 'oct', k: encode(data.private), alg: kind === 'HMAC' ? 'HS' + hash.name.slice(4) : kind === CHACHA ? 'C20P' : 'A' + data.algorithm.length + (kind === 'AES-KW' ? 'KW' : kind.slice(4)) };
    // Members are in the order of their names, as in Chrome.
    return Object.fromEntries(Object.entries(result).sort(([a], [b]) => a < b ? -1 : 1));
  };
  const crypt = async (operation, alg, data, input) => {
    const kind = data.algorithm.name, tag = alg.tagLength ?? 128;
    check(operation, alg);
    input = live(input);
    const args = kind === 'RSA-OAEP' ? ['oaep', operation === 'decrypt', operation === 'decrypt' ? data.private : data.public, input, data.algorithm.hash.name, alg.label ?? []]
      : kind === 'AES-GCM' || kind === CHACHA ? [operation, data.private, alg.iv, alg.additionalData ?? [], input, null, kind === CHACHA ? 'chacha20-poly1305' : null, tag / 8]
        : kind === 'AES-KW' ? ['aes', 'kw', data.private, [], input, operation === 'decrypt']
          : ['aes', kind.slice(4).toLowerCase(), data.private, kind === 'AES-CBC' ? alg.iv : alg.counter, input, operation === 'decrypt', kind === 'AES-CBC' || 0, alg.length];
    // More blocks than counter values would use one keystream block twice.
    if (kind === 'AES-CTR' && Math.ceil(input.length / 16) > 2 ** alg.length) fail('The input is too long for the counter length', 'OperationError');
    try { return decodeBytes(await later(...args)).buffer; }
    catch (error) { fail(error.message, 'OperationError'); }
  };
  let subtle;
  // The arguments as WebIDL checks them.
  const enter = (self, count, need) => {
    if (self !== subtle) typeError('Illegal invocation');
    if (count < need) typeError(`${need} arguments required, but only ${count} present`);
  };
  class SubtleCrypto {
    constructor() { throw new TypeError('Illegal constructor'); }
    static supports(operation, algorithm, lengthOrAdditionalAlgorithm = null) {
      if (arguments.length < 2) typeError(`2 arguments required, but only ${arguments.length} present`);
      let op = String(operation), length = lengthOrAdditionalAlgorithm;
      try {
        if (op === 'getPublicKey') return !!oids[canonical(algorithm)];
        if (op === 'deriveKey') { normalize('importKey', length); length = keyLength(normalize('get key length', length)); op = 'deriveBits'; }
        else if (op === 'deriveBits' && length !== null) length = range(length, 2 ** 32 - 1);
        if (!['encrypt', 'decrypt', 'sign', 'verify', 'digest', 'generateKey', 'deriveBits', 'importKey', 'wrapKey', 'unwrapKey'].includes(op)) return false;
        let alg;
        if (op === 'wrapKey' || op === 'unwrapKey') try { alg = normalize(op, algorithm); } catch { op = op === 'wrapKey' ? 'encrypt' : 'decrypt'; }
        check(op, alg ?? normalize(op, algorithm), length);
        return true;
      } catch { return false; }
    }
  }
  const methods = {
    async digest(algorithm, data) {
      enter(this, arguments.length, 2);
      data = bytes(data);
      return base.digest(normalize('digest', algorithm).name, data);
    },
    async generateKey(algorithm, extractable, keyUsages) {
      enter(this, arguments.length, 3);
      extractable = !!extractable; const usages = usageList(keyUsages), alg = normalize('generateKey', algorithm), kind = alg.name;
      if (oids[kind]) {
        const rsa = kind.startsWith('RSA'), [privateUsages, publicUsages] = pairUsages(kind);
        if (usages.some(u => !privateUsages.includes(u) && !publicUsages.includes(u))) fail('Invalid key usages', 'SyntaxError');
        check('generateKey', alg);
        if (!usages.some(u => privateUsages.includes(u))) fail('Invalid key usages', 'SyntaxError');
        let pair;
        if (rsa) {
          let parts;
          try { parts = (await later('generate', 'rsa', alg.modulusLength, alg.publicExponent)).map(decodeBytes); }
          catch (error) { fail(error.message, 'OperationError'); }
          const der = tlv(0x30, int(Uint8Array.of(0)), ...parts.map(int));
          pair = { private: der, public: tlv(0x30, int(parts[0]), int(parts[1])) };
        } else {
          const material = call('web.crypto.generate', alg.namedCurve ?? kind.toLowerCase());
          pair = { private: decodeBytes(material.private), public: decodeBytes(material.public) };
        }
        const [n, e] = rsa ? items(der(pair.public)[1]).map(([, value]) => trim(value)) : [], algorithmOf = rsa ? { name: kind, hash: alg.hash, modulusLength: (n.length - 1) * 8 + 32 - Math.clz32(n[0]), publicExponent: e.slice() } : alg.namedCurve ? { name: kind, namedCurve: alg.namedCurve } : { name: kind };
        return { privateKey: create({ type: 'private', private: pair.private, public: pair.public, algorithm: algorithmOf, extractable, usages: usages.filter(u => privateUsages.includes(u)) }), publicKey: create({ type: 'public', public: pair.public, algorithm: structuredClone(algorithmOf), extractable: true, usages: usages.filter(u => publicUsages.includes(u)) }) };
      }
      if (kind !== 'HMAC' && kind !== CHACHA && !aes(kind)) fail('Unsupported key algorithm');
      if (usages.some(u => !secretUsages(kind).includes(u))) fail('Invalid key usages', 'SyntaxError');
      check('generateKey', alg);
      const length = keyLength(alg), secret = instance.getRandomValues(new Uint8Array(Math.ceil(length / 8)));
      return importKey('raw-secret', secret, kind === 'HMAC' ? { ...alg, length } : alg, extractable, usages);
    },
    async importKey(format, keyData, algorithm, extractable, keyUsages) {
      enter(this, arguments.length, 5);
      return importKey(format, keyData, algorithm, extractable, keyUsages);
    },
    async exportKey(format, key) {
      enter(this, arguments.length, 2);
      return exportKey(keyFormat(format), keyOf(key));
    },
    async sign(algorithm, key, data) {
      enter(this, arguments.length, 3);
      return sign('sign', algorithm, keyOf(key), new Uint8Array(0), bytes(data));
    },
    async verify(algorithm, key, signature, data) {
      enter(this, arguments.length, 4);
      return sign('verify', algorithm, keyOf(key), bytes(signature), bytes(data));
    },
    async encrypt(algorithm, key, data) {
      enter(this, arguments.length, 3);
      const target = keyOf(key); data = bytes(data); const alg = normalize('encrypt', algorithm);
      return crypt('encrypt', alg, access(target, alg.name, 'encrypt'), data);
    },
    async decrypt(algorithm, key, data) {
      enter(this, arguments.length, 3);
      const target = keyOf(key); data = bytes(data); const alg = normalize('decrypt', algorithm);
      return crypt('decrypt', alg, access(target, alg.name, 'decrypt'), data);
    },
    async deriveBits(algorithm, baseKey, length = null) {
      enter(this, arguments.length, 2);
      const data = keyOf(baseKey); length = length === null ? null : range(length, 2 ** 32 - 1); const alg = normalize('deriveBits', algorithm);
      return derive(alg, access(data, alg.name, 'deriveBits'), length);
    },
    async deriveKey(algorithm, baseKey, derivedKeyType, extractable, keyUsages) {
      enter(this, arguments.length, 5);
      const data = keyOf(baseKey), usages = usageList(keyUsages), alg = normalize('deriveBits', algorithm), type = normalize('importKey', derivedKeyType), length = normalize('get key length', derivedKeyType);
      access(data, alg.name, 'deriveKey');
      return importKey('raw-secret', await derive(alg, data, keyLength(length)), type, extractable, usages);
    },
    async wrapKey(format, key, wrappingKey, wrapAlgorithm) {
      enter(this, arguments.length, 4);
      format = keyFormat(format); const data = keyOf(key), wrapping = keyOf(wrappingKey);
      let alg;
      try { alg = normalize('wrapKey', wrapAlgorithm); } catch (error) { if (error?.name !== 'NotSupportedError') throw error; alg = normalize('encrypt', wrapAlgorithm); }
      access(wrapping, alg.name, 'wrapKey');
      const exported = exportKey(format, data);
      return crypt('encrypt', alg, wrapping, format === 'jwk' ? new TextEncoder().encode(JSON.stringify(exported)) : new Uint8Array(exported));
    },
    async unwrapKey(format, wrappedKey, unwrappingKey, unwrapAlgorithm, unwrappedKeyAlgorithm, extractable, keyUsages) {
      enter(this, arguments.length, 7);
      format = keyFormat(format); const wrapped = bytes(wrappedKey), unwrapping = keyOf(unwrappingKey), usages = usageList(keyUsages);
      let alg;
      try { alg = normalize('unwrapKey', unwrapAlgorithm); } catch (error) { if (error?.name !== 'NotSupportedError') throw error; alg = normalize('decrypt', unwrapAlgorithm); }
      const type = normalize('importKey', unwrappedKeyAlgorithm);
      access(unwrapping, alg.name, 'unwrapKey');
      let input = await crypt('decrypt', alg, unwrapping, wrapped);
      if (format === 'jwk') try { input = JSON.parse(new TextDecoder().decode(input)); } catch { fail('The unwrapped key is not a JWK', 'DataError'); }
      return importKey(format, input, type, extractable, usages);
    },
    async getPublicKey(key, keyUsages) {
      enter(this, arguments.length, 2);
      const data = keyOf(key), usages = usageList(keyUsages), kind = data.algorithm.name;
      if (!oids[kind]) fail('The key has no public key');
      if (data.type !== 'private') fail('Expected a private key', 'InvalidAccessError');
      if (usages.some(u => !pairUsages(kind)[1].includes(u))) fail('Invalid key usages', 'SyntaxError');
      return create({ type: 'public', public: data.public, algorithm: structuredClone(data.algorithm), extractable: true, usages });
    },
  };
  const sign = async (operation, algorithm, data, signature, input) => {
    const alg = normalize(operation, algorithm), { name: kind, namedCurve, hash } = access(data, alg.name, operation).algorithm;
    const args = [{ Ed25519: 'ed25519', 'RSASSA-PKCS1-v1_5': 'rsa', 'RSA-PSS': 'rsa-pss' }[kind] ?? kind, data.private ?? [], data.public ?? [], live(input), live(signature), kind === 'ECDSA' ? alg.hash.name : hash?.name, kind === 'RSA-PSS' ? alg.saltLength : namedCurve];
    try { const result = await later(operation, ...args); return operation === 'sign' ? decodeBytes(result).buffer : result; }
    catch (error) { fail(error.message, 'OperationError'); }
  };
  Object.defineProperties(SubtleCrypto.prototype, Object.getOwnPropertyDescriptors(methods));
  Object.defineProperty(SubtleCrypto, 'supports', { enumerable: true });
  subtle = Object.create(SubtleCrypto.prototype);
  internal.__omappNodeCrypto = {
    webcrypto: null,
    randomUUID: () => instance.randomUUID(),
    randomBytes(size, callback) {
      const result = globalThis.Buffer ? Buffer.alloc(size) : new Uint8Array(size);
      for (let offset = 0; offset < size; offset += 65536) instance.getRandomValues(result.subarray(offset, offset + 65536));
      if (callback) { queueMicrotask(() => callback(null, result)); return; } return result;
    },
  };
  // Not enumerable: `node:crypto` copies the other fields.
  Object.defineProperties(internal.__omappNodeCrypto, { keyData: { value: key => keys.get(key) }, importKey: { value: importKey } });
  let instance;
  class Crypto { constructor() { throw new TypeError('Illegal constructor'); } }
  Object.defineProperties(Crypto.prototype, Object.getOwnPropertyDescriptors({
    getRandomValues: base.getRandomValues, randomUUID: base.randomUUID,
    get subtle() { if (this !== instance) typeError('Illegal invocation'); return subtle; },
  }));
  for (const [type, tag] of [[Crypto, 'Crypto'], [SubtleCrypto, 'SubtleCrypto']]) Object.defineProperty(type.prototype, Symbol.toStringTag, { value: tag, configurable: true });
  for (const type of [CryptoKey, SubtleCrypto, Crypto]) Object.defineProperty(globalThis, type.name, { value: type, writable: true, configurable: true });
  // The codec output goes through JSON, so byte fields and an RSA publicExponent travel as strings.
  globalThis.__omappCryptoCodec = { encode: key => { const data = {...keys.get(key)}; for(const field of ['private','public'])if(data[field])data[field]=encode(data[field]);if(data.algorithm.publicExponent)data.algorithm={...data.algorithm,publicExponent:encode(data.algorithm.publicExponent)};return data; }, decode: value => { const data={...value};for(const field of ['private','public'])if(data[field])data[field]=typeof data[field]==='string'?decode(data[field]):new Uint8Array(data[field]);if(data.algorithm.publicExponent)data.algorithm={...data.algorithm,publicExponent:decode(data.algorithm.publicExponent)};return create(data); } };
  instance = Object.create(Crypto.prototype);
  Object.defineProperty(globalThis, 'crypto', { get: Object.getOwnPropertyDescriptor({ get crypto() { return instance; } }, 'crypto').get, enumerable: true, configurable: true });
  internal.__omappNodeCrypto.webcrypto = instance;
  return instance;
};
