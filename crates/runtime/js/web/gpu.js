'use strict';
(() => {
  const internal = globalThis.__omappInternal;
  // `json` skips the search for bytes in the arguments. Only `binary` values hold bytes, and `wire` notes them.
  const [call, json] = globalThis.__omappGPU, stringify = JSON.stringify.bind(JSON);
  delete globalThis.__omappGPU;
  const objects = new WeakMap(), rawBytes = Symbol();
  const garbage = new FinalizationRegistry(({ device, id }) => { try { call('gpu.release', device, [id]); } catch {} });
  const adapters = new FinalizationRegistry(id => { try { call('gpu.releaseAdapter', id); } catch {} });
  const devices = new FinalizationRegistry(([id, token]) => { lost.delete(token); try { call('gpu.destroyDevice', id, null); } catch {} });
  // `lost` has the device.lost tokens. The GPU sets `ready` when it has results, so a tick polls only then.
  const waiting = new Map(), lost = new Map();
  let ready;
  const settle = (device, token) => new Promise((resolve, reject) => waiting.set(token, { device, resolve, reject }));
  internal.__omappGPUPoll = () => {
    if ((!waiting.size && !lost.size) || !(ready ??= new Int32Array(call('gpu.ready')))[0]) return;
    for (const [token, value] of call('gpu.poll')) {
      const entry = waiting.get(token);
      if (entry) { waiting.delete(token); entry.resolve(value); continue; }
      const device = lost.get(token);
      if (!device) continue;
      lost.delete(token);
      const target = device.ref.deref();
      if (target) target._lost = true;
      device.resolve(new GPUDeviceLostInfo('unknown', value));
    }
  };
  let raw = false;
  const wire = (value, refs) => {
    if (value === null || typeof value !== 'object') return value;
    if (objects.has(value)) { refs?.push(value); return objects.get(value); }
    if (value[rawBytes]) { raw = true; return value[rawBytes]; }
    if (Array.isArray(value) || ArrayBuffer.isView(value)) { const out = new Array(value.length >>> 0); for (let i = 0; i < value.length; i++) out[i] = wire(value[i], refs); return out; }
    const out = {};
    for (const key of Object.keys(value)) { const item = wire(value[key], refs); if (key === '__proto__') Object.defineProperty(out, key, { value: item, enumerable: true, writable: true, configurable: true }); else out[key] = item; }
    return out;
  };
  const bytes = (data, offset = 0, size) => {
    const view = ArrayBuffer.isView(data);
    const unit = view ? (data.BYTES_PER_ELEMENT ?? 1) : 1;
    const length = data.byteLength;
    offset *= unit;
    size = size === undefined ? length - offset : size * unit;
    if (!Number.isSafeInteger(offset) || !Number.isSafeInteger(size) || offset < 0 || size < 0 || offset + size > length) throw new RangeError('Invalid GPU data range');
    return new Uint8Array(view ? data.buffer : data, (view ? data.byteOffset : 0) + offset, size);
  };
  const binary = data => ({ [rawBytes]: data });
  class GPUValidationError extends Error {}
  class GPUOutOfMemoryError extends Error {}
  class GPUUncapturedErrorEvent extends Event {
    constructor(type, init) { super(type, init); this.error = init.error; }
  }
  class GPUObject {
    constructor(device, id, label = '') {
      this.label = label;
      this._device = device;
      objects.set(this, id);
      garbage.register(this, { device: objects.get(device), id }, this);
    }
  }
  const destroy = (object, op) => {
    if (object._destroyed) return;
    if (!object._device._destroyed) object._device._call(op, object);
    object._destroyed = true;
    garbage.unregister(object);
  };
  class GPUBuffer extends GPUObject {
    constructor(device, id, desc) {
      super(device, id, desc.label);
      this.size = desc.size;
      this.usage = desc.usage;
      this.mapState = desc.mappedAtCreation ? 'mapped' : 'unmapped';
      this._mode = desc.mappedAtCreation ? 2 : 0;
      this._offset = 0;
      this._data = desc.mappedAtCreation ? new ArrayBuffer(desc.size) : null;
      this._ranges = [];
    }
    async mapAsync(mode, offset = 0, size = this.size - offset) {
      if (this.mapState !== 'unmapped' || ![1, 2].includes(mode)) throw new Error('Buffer cannot be mapped');
      if (offset % 8 || size % 4 || offset < 0 || size < 0 || offset + size > this.size) throw new RangeError('Invalid mapped range');
      this.mapState = 'pending';
      try { this._token = this._device._call('mapBuffer', [this, mode, offset, size]); } catch (error) { this.mapState = 'unmapped'; throw error; }
      if (this._token == null) { this.mapState = 'unmapped'; throw new DOMException('Buffer mapping failed', 'OperationError'); }
      const data = await settle(this._device, this._token);
      if (!data) { this.mapState = 'unmapped'; throw new Error('Buffer mapping failed'); }
      this._data = mode === 2 ? (this._written?.buffer.slice(offset, offset + size) ?? new ArrayBuffer(size)) : data.buffer;
      this._offset = offset; this._mode = mode; this.mapState = 'mapped';
    }
    getMappedRange(offset = 0, size = this.size - offset) {
      if (this.mapState !== 'mapped') throw new Error('Buffer is not mapped');
      if (offset % 8 || size % 4 || offset < this._offset || size < 0 || offset + size > this._offset + this._data.byteLength) throw new RangeError('Invalid mapped range');
      if (this._ranges.some(([start, data]) => offset < start + data.byteLength && start < offset + size)) throw new Error('Mapped ranges overlap');
      const data = this._data.slice(offset - this._offset, offset - this._offset + size);
      this._ranges.push([offset, data]);
      return data;
    }
    unmap() {
      if (this.mapState === 'unmapped') return;
      // As in Chrome, the objects of a destroyed device still take unmap() and destroy().
      if (!this._device._destroyed) this._device._call('unmapBuffer', [this, this._mode === 2 ? this._ranges.map(([offset, data]) => [offset, binary(bytes(data))]) : []]);
      if (this.mapState === 'pending') { waiting.get(this._token)?.reject(new DOMException('Buffer mapping was aborted', 'AbortError')); waiting.delete(this._token); }
      for (const [offset, data] of this._ranges) {
        // The native side can't read a buffer that maps for writing, so the next map takes its content from here.
        if (!this._device._destroyed && this._mode === 2 && this.usage & 2) (this._written ??= new Uint8Array(this.size)).set(new Uint8Array(data), offset);
        data.transfer?.(0);
      }
      this._ranges = []; this._data = null; this.mapState = 'unmapped';
    }
    destroy() {
      if (this._destroyed) return;
      this.unmap(); this._written = null;
      destroy(this, 'destroyBuffer');
    }
  }
  class GPUTexture extends GPUObject {
    constructor(device, id, desc) {
      super(device, id, desc.label);
      const size = desc.size;
      this.width = Array.isArray(size) ? size[0] : size.width;
      this.height = (Array.isArray(size) ? size[1] : size.height) ?? 1;
      this.depthOrArrayLayers = (Array.isArray(size) ? size[2] : size.depthOrArrayLayers) ?? 1;
      this.mipLevelCount = desc.mipLevelCount ?? 1;
      this.sampleCount = desc.sampleCount ?? 1;
      this.dimension = desc.dimension ?? '2d'; this.format = desc.format; this.usage = desc.usage;
    }
    createView(desc = {}) { return new GPUTextureView(this._device, this._device._call('createView', [this, desc]), desc.label); }
    destroy() { destroy(this, 'destroyTexture'); }
  }
  class GPUTextureView extends GPUObject {}
  class GPUSampler extends GPUObject {}
  class GPUBindGroupLayout extends GPUObject {}
  class GPUBindGroup extends GPUObject {}
  class GPUPipelineLayout extends GPUObject {}
  class GPUShaderModule extends GPUObject {
    async getCompilationInfo() { return this._device._call('getCompilationInfo', this) ?? { messages: [] }; }
  }
  class GPURenderPipeline extends GPUObject {
    getBindGroupLayout(index) { return new GPUBindGroupLayout(this._device, this._device._call('getBindGroupLayout', [this, index])); }
  }
  class GPUComputePipeline extends GPURenderPipeline {}
  // Commands go to native code as u32 words. Pass descriptors and copies are JSON values in `side`, and the word
  // stream names them by index. The opcodes match `submit` in crates/webgpu/src/lib.rs.
  const bits = new Float32Array(1), word = new Uint32Array(bits.buffer), float = value => (bits[0] = value, word[0]);
  const NONE = 0xffffffff, HIGH = 2 ** 32;
  // A new stream starts as large as the largest one so far, so a frame doesn't grow it again.
  let capacity = 256;
  class GPUCommands {
    constructor(device, desc = {}, stream) {
      this._device = device; this.label = desc.label ?? ''; this._refs = []; this._ended = false;
      this._stream = stream ?? { words: new Uint32Array(capacity), length: 0, side: [] };
    }
    // Writes the first `count` of the seven words.
    _put(count, op, a, b, c, d, e, f) {
      if (this._ended || this._pass) throw new Error('GPU encoder is not open');
      const stream = this._stream;
      if (stream.length + 7 > stream.words.length) { const words = new Uint32Array(capacity = stream.words.length * 2); words.set(stream.words); stream.words = words; }
      const w = stream.words, i = stream.length;
      w[i] = op; w[i + 1] = a; w[i + 2] = b; w[i + 3] = c; w[i + 4] = d; w[i + 5] = e; w[i + 6] = f;
      stream.length = i + count;
    }
    _id(object) {
      const id = objects.get(object);
      // The stream has 32 bits for an ID.
      if (id === undefined || id > NONE) throw new TypeError('Expected a GPU object');
      this._refs.push(object);
      return id ?? 0;
    }
    _side(op, value) { this._put(2, op, this._stream.side.push(wire(value, this._refs)) - 1); }
    _text(op, text) {
      text = String(text);
      this._put(2, op, text.length);
      for (let i = 0; i < text.length; i += 7) this._put(Math.min(7, text.length - i), text.charCodeAt(i), text.charCodeAt(i + 1), text.charCodeAt(i + 2), text.charCodeAt(i + 3), text.charCodeAt(i + 4), text.charCodeAt(i + 5), text.charCodeAt(i + 6));
    }
    pushDebugGroup(label) { this._text(24, label); }
    popDebugGroup() { this._put(1, 25); }
    insertDebugMarker(label) { this._text(26, label); }
  }
  class GPUBindingCommands extends GPUCommands {
    setPipeline(pipeline) { this._put(2, 10, this._id(pipeline)); }
    setBindGroup(index, group, offsets = [], start = 0, length = offsets.length - start) {
      if (start < 0 || length < 0 || start + length > offsets.length) throw new RangeError('Invalid dynamic offsets');
      this._put(4, 11, index, group === null ? 0 : this._id(group), length);
      for (let i = start; i < start + length; i += 7) this._put(Math.min(7, start + length - i), offsets[i], offsets[i + 1], offsets[i + 2], offsets[i + 3], offsets[i + 4], offsets[i + 5], offsets[i + 6]);
    }
  }
  class GPURenderCommands extends GPUBindingCommands {
    // The whole buffer takes 3 words, and a range 7, with the 0x100 bit in the opcode.
    _range(op, a, b, offset, size) {
      if (!offset && size === undefined) this._put(3, op, a, b);
      else this._put(7, op | 0x100, a, b, offset, offset / HIGH, size ?? NONE, size === undefined ? NONE : size / HIGH);
    }
    setVertexBuffer(slot, buffer, offset = 0, size) { this._range(12, this._id(buffer), slot, offset, size); }
    setIndexBuffer(buffer, format, offset = 0, size) {
      if (format !== 'uint16' && format !== 'uint32') throw new TypeError('Invalid index format');
      this._range(13, this._id(buffer), format === 'uint32', offset, size);
    }
    draw(vertexCount, instanceCount = 1, firstVertex = 0, firstInstance = 0) { this._put(5, 14, vertexCount, instanceCount, firstVertex, firstInstance); }
    drawIndexed(indexCount, instanceCount = 1, firstIndex = 0, baseVertex = 0, firstInstance = 0) { this._put(6, 15, indexCount, instanceCount, firstIndex, baseVertex, firstInstance); }
    drawIndirect(buffer, offset) { this._put(4, 16, this._id(buffer), offset, offset / HIGH); }
    drawIndexedIndirect(buffer, offset) { this._put(4, 17, this._id(buffer), offset, offset / HIGH); }
  }
  class GPURenderPassEncoder extends GPURenderCommands {
    end() { if (this._ended) throw new Error('GPU pass has ended'); this._put(1, 0); this._ended = true; this._parent._pass = null; }
    executeBundles(bundles) {
      for (const bundle of bundles) {
        if (bundle._device !== this._device) throw new Error('Render bundle belongs to another device');
        if (this._ended) throw new Error('GPU encoder is not open');
        this._refs.push(bundle);
        const stream = this._stream, length = stream.length + bundle._words.length;
        if (length > stream.words.length) { const words = new Uint32Array(capacity = Math.max(length, stream.words.length * 2)); words.set(stream.words); stream.words = words; }
        stream.words.set(bundle._words, stream.length); stream.length = length;
      }
    }
    setViewport(x, y, width, height, minDepth, maxDepth) { this._put(7, 18, float(x), float(y), float(width), float(height), float(minDepth), float(maxDepth)); }
    setScissorRect(x, y, width, height) { this._put(5, 19, x, y, width, height); }
    setStencilReference(reference) { this._put(2, 20, reference); }
    beginOcclusionQuery(index) { this._put(2, 27, index); }
    endOcclusionQuery() { this._put(1, 28); }
    setBlendConstant(color) { const c = Array.isArray(color) ? color : [color.r, color.g, color.b, color.a]; this._put(5, 21, float(c[0]), float(c[1]), float(c[2]), float(c[3])); }
  }
  class GPUComputePassEncoder extends GPUBindingCommands {
    dispatchWorkgroups(x, y = 1, z = 1) { this._put(4, 22, x, y, z); }
    dispatchWorkgroupsIndirect(buffer, offset) { this._put(4, 23, this._id(buffer), offset, offset / HIGH); }
  }
  GPUComputePassEncoder.prototype.end = GPURenderPassEncoder.prototype.end;
  class GPURenderBundleEncoder extends GPURenderCommands {
    finish(desc = {}) {
      if (this._ended) throw new Error('Render bundle encoder has ended');
      this._ended = true;
      return { label: desc.label ?? '', _device: this._device, _words: this._stream.words.slice(0, this._stream.length), _refs: this._refs };
    }
  }
  class GPUCommandEncoder extends GPUCommands {
    beginRenderPass(desc) { return this._begin(1, GPURenderPassEncoder, desc); }
    beginComputePass(desc = {}) { return this._begin(2, GPUComputePassEncoder, desc); }
    _begin(op, Pass, desc) {
      this._side(op, desc);
      const pass = new Pass(this._device, desc, this._stream); pass._parent = this; pass._refs = this._refs; this._pass = pass;
      return pass;
    }
    finish(desc = {}) {
      if (this._ended || this._pass) throw new Error('GPU encoder is not open');
      this._ended = true;
      return { label: desc.label ?? '', _device: this._device, _stream: this._stream, _refs: this._refs, _submitted: false };
    }
  }
  for (const name of ['copyBufferToBuffer', 'copyTextureToTexture', 'copyTextureToBuffer', 'copyBufferToTexture', 'clearBuffer', 'resolveQuerySet']) GPUCommandEncoder.prototype[name] = function (...args) { this._side(3, [name, ...args]); };
  class GPUQueue {
    constructor(device) { this._device = device; this.label = ''; }
    submit(buffers) {
      const seen = new Set();
      for (const b of buffers) {
        if (b._device !== this._device || b._submitted || seen.has(b)) throw new Error('Invalid or already submitted command buffer');
        seen.add(b);
      }
      this._device._call('submit', buffers.map(({ _stream: { words, length, side } }) => [side, new Uint8Array(words.buffer, 0, length * 4)]), true);
      for (const b of buffers) { b._submitted = true; b._refs = []; }
    }
    writeBuffer(buffer, offset, data, dataOffset = 0, size) {
      const value = bytes(data, dataOffset, size);
      if (offset % 4 || value.length % 4) throw new RangeError('Buffer writes must be aligned to 4 bytes');
      this._device._call('writeBuffer', [buffer, offset, binary(value)]);
    }
    writeTexture(destination, data, dataLayout, size) { this._device._call('writeTexture', [destination, binary(bytes(data)), dataLayout, size]); }
    async onSubmittedWorkDone() { await settle(this._device, this._device._call('workDone', null)); }
    copyExternalImageToTexture({ source, origin = [], flipY = false }, { colorSpace, premultipliedAlpha = false, ...destination }, copySize) {
      const format = destination.texture.format, width = copySize.width ?? copySize[0], height = copySize.height ?? copySize[1] ?? 1, row = width * 4;
      if (!/^(rgba|bgra)8unorm(-srgb)?$/.test(format)) throw new TypeError('copyExternalImageToTexture needs an 8-bit RGBA or BGRA texture');
      if (source instanceof ImageData) { const canvas = new OffscreenCanvas(source.width, source.height), context = canvas.getContext('2d'); context.putImageData(source, 0, 0); source = canvas; }
      source._context?._flush?.();
      if (source._id === undefined) throw new DOMException('The source is closed or was transferred', 'InvalidStateError');
      const pixels = call('dom.canvasPixels', source._id, origin.x ?? origin[0] ?? 0, origin.y ?? origin[1] ?? 0, width, height, premultipliedAlpha);
      if (flipY) { const line = new Uint8Array(row); for (let top = 0, bottom = height - 1; top < bottom; top++, bottom--) { const a = top * row, b = bottom * row; line.set(pixels.subarray(a, a + row)); pixels.copyWithin(a, b, b + row); pixels.set(line, b); } }
      if (format.startsWith('bgra')) for (let i = 0; i < pixels.length; i += 4) { const red = pixels[i]; pixels[i] = pixels[i + 2]; pixels[i + 2] = red; }
      this.writeTexture(destination, pixels, { bytesPerRow: row, rowsPerImage: height }, [width, height]);
    }
    // Draws a drawable element of a canvas, or a part of it, as large as `size`.
    drawElementImageToTexture({ source, sourceX = 0, sourceY = 0, sourceWidth, sourceHeight }, { size, ...destination }) {
      const image = internal.__omappElementImage(source), [width, height, pixelWidth, pixelHeight] = image._size;
      const canvas = new OffscreenCanvas(size?.width ?? size?.[0] ?? pixelWidth, size?.height ?? size?.[1] ?? pixelHeight);
      canvas.getContext('2d').drawElementImage(image, sourceX, sourceY, sourceWidth ?? width, sourceHeight ?? height, 0, 0, canvas.width, canvas.height);
      this.copyExternalImageToTexture({ source: canvas }, destination, [canvas.width, canvas.height]);
      if (image !== source) image.close();
    }
  }
  class GPUDevice extends EventTarget {
    constructor(info, adapterInfo) {
      super();
      objects.set(this, info.id); this.label = ''; this.features = new Set(info.features); this.limits = Object.freeze(info.limits); this.adapterInfo = adapterInfo;
      devices.register(this, [info.id, info.lost], this);
      this.queue = new GPUQueue(this); this._scopes = []; this.onuncapturederror = null;
      this.lost = new Promise(resolve => { this._resolveLost = resolve; });
      // A closure here would hold the device, and the device would never be collected.
      this._lostToken = info.lost;
      lost.set(info.lost, { ref: new WeakRef(this), resolve: this._resolveLost });
    }
    _call(op, params, wired) {
      if (this._destroyed) throw new Error('GPU device is destroyed');
      // A getter in `params` can make another GPU call, which uses `raw` too.
      const outer = raw; raw = false;
      const value = wired ? params : wire(params), bytes = wired || raw; raw = outer;
      const result = !bytes && value !== null && typeof value === 'object' ? json('gpu.' + op, stringify([objects.get(this), value])) : call('gpu.' + op, objects.get(this), value);
      if (result?.gpuError) {
        // As in browsers, a lost device reports no errors.
        if (this._lost) return result.value;
        const error = new (result.kind === 'out-of-memory' ? GPUOutOfMemoryError : GPUValidationError)(result.gpuError);
        const scope = this._scopes.findLast(s => s.filter === result.kind);
        if (scope) { scope.error ??= error; return result.value; }
        const event = new GPUUncapturedErrorEvent('uncapturederror', { error, cancelable: true });
        this.onuncapturederror?.call(this, event);
        if (this.dispatchEvent(event)) console.warn('WebGPU: ' + error.message);
        return result.value;
      }
      return result;
    }
    createBuffer(desc) { return new GPUBuffer(this, this._call('createBuffer', desc), desc); }
    createTexture(desc) { return new GPUTexture(this, this._call('createTexture', desc), desc); }
    createCommandEncoder(desc = {}) { return new GPUCommandEncoder(this, desc); }
    createRenderBundleEncoder(desc) { return new GPURenderBundleEncoder(this, desc); }
    async createRenderPipelineAsync(desc) { return this.createRenderPipeline(desc); }
    async createComputePipelineAsync(desc) { return this.createComputePipeline(desc); }
    pushErrorScope(filter) { if (!['validation', 'out-of-memory', 'internal'].includes(filter)) throw new TypeError('Invalid GPU error filter'); this._scopes.push({ filter, error: null }); }
    async popErrorScope() { if (!this._scopes.length) throw new Error('No GPU error scope'); return this._scopes.pop().error; }
    destroy() {
      if (this._destroyed) return;
      this._call('destroyDevice', null); devices.unregister(this); lost.delete(this._lostToken); this._destroyed = true;
      for (const [token, entry] of waiting) if (entry.device === this) { waiting.delete(token); entry.reject(new Error('GPU device is destroyed')); }
      this._resolveLost(new GPUDeviceLostInfo('destroyed', 'Device was destroyed.'));
    }
    createQuerySet(desc) {
      if (desc.type === 'timestamp' && !this.features.has('timestamp-query')) throw new TypeError('The timestamp-query feature is not enabled');
      if (desc.type !== 'occlusion' && desc.type !== 'timestamp') throw new TypeError('Invalid query type');
      return new GPUQuerySet(this, this._call('createQuerySet', desc), desc);
    }
    // The frame is a copy in an RGBA texture, which shaders read as texture_external.
    importExternalTexture({ source, label }) {
      if (!(source instanceof HTMLVideoElement)) throw new TypeError('The source must be a video');
      const width = source.videoWidth, height = source.videoHeight;
      if (!width || !height) throw new DOMException('The video has no frame', 'OperationError');
      const canvas = new OffscreenCanvas(width, height);
      canvas.getContext('2d').drawImage(source, 0, 0);
      const texture = this.createTexture({ size: [width, height], format: 'rgba8unorm', usage: 6 });
      this.queue.copyExternalImageToTexture({ source: canvas }, { texture }, [width, height]);
      const external = new GPUExternalTexture(this, this._call('createExternalTexture', texture), label);
      external._texture = texture;
      return external;
    }
  }
  class GPUDeviceLostInfo {
    constructor(reason, message) { this.reason = reason; this.message = message; }
  }
  class GPUExternalTexture extends GPUObject {}
  class GPUQuerySet extends GPUObject {
    constructor(device, id, desc) { super(device, id, desc.label); this.type = desc.type; this.count = desc.count; }
    destroy() { destroy(this, 'destroyQuerySet'); }
  }
  for (const [name, Type] of Object.entries({ Sampler: GPUSampler, BindGroupLayout: GPUBindGroupLayout, BindGroup: GPUBindGroup, PipelineLayout: GPUPipelineLayout, ShaderModule: GPUShaderModule, RenderPipeline: GPURenderPipeline, ComputePipeline: GPUComputePipeline })) {
    GPUDevice.prototype['create' + name] = function (desc = {}) { return new Type(this, this._call('create' + name, desc), desc.label); };
  }
  class GPUAdapter {
    constructor(info) { this._id = info.id; adapters.register(this, info.id, this); this.features = new Set(info.features); this.limits = Object.freeze(info.limits); this.info = Object.freeze(info.info); this.isFallbackAdapter = info.info.isFallbackAdapter; }
    async requestDevice(desc = {}) { return new GPUDevice(call('gpu.device', this._id, desc), this.info); }
    async requestAdapterInfo() { return this.info; }
  }
  class GPUCanvasContext {
    constructor(canvas, node) { this.canvas = canvas; this._node = node; this._configuration = null; this._texture = null; this._drawn = false; }
    configure(config) {
      if (!(config.device instanceof GPUDevice)) throw new TypeError('Expected a GPUDevice');
      if (!['bgra8unorm', 'rgba8unorm', 'rgba16float'].includes(config.format)) throw new TypeError('Canvas format must be bgra8unorm, rgba8unorm or rgba16float');
      const { alphaMode = 'opaque', colorSpace = 'srgb', toneMapping: { mode = 'standard' } = {} } = config;
      if (!['opaque', 'premultiplied'].includes(alphaMode)) throw new TypeError('Invalid canvas alphaMode');
      if (!['srgb', 'display-p3'].includes(colorSpace)) throw new TypeError('Invalid canvas colorSpace');
      if (!['standard', 'extended'].includes(mode)) throw new TypeError('Invalid canvas toneMapping');
      this.unconfigure(); this._configuration = { ...config, usage: config.usage ?? 16, viewFormats: [...config.viewFormats ?? []], alphaMode, colorSpace, toneMapping: { mode } };
    }
    unconfigure() { if (this._texture) garbage.unregister(this._texture); call('gpu.resetCanvas', this._node); this._texture = null; this._configuration = null; }
    getConfiguration() { const config = this._configuration; return config ? { ...config, viewFormats: [...config.viewFormats], toneMapping: { ...config.toneMapping } } : null; }
    getCurrentTexture() {
      const config = this._configuration;
      if (!config) throw new Error('GPU canvas context is not configured');
      const width = this.canvas.width, height = this.canvas.height;
      if (!this._texture || this._texture._destroyed || this._texture.width !== width || this._texture.height !== height) {
        if (this._texture) garbage.unregister(this._texture);
        const id = config.device._call('canvasTexture', { canvas: this._node, width, height, format: config.format, usage: config.usage, viewFormats: config.viewFormats, alphaMode: config.alphaMode });
        this._texture = new GPUTexture(config.device, id, { size: [width, height], format: config.format, usage: config.usage });
      }
      this._drawn = true; this.canvas._pump?.();
      return this._texture;
    }
    // Reads like `drawImage()` wait here for the frame that is on its way to the CPU, and throw after 100 ms.
    _flush() { if (this._drawn) { this._drawn = false; call('dom.canvasCommit', this._node, true); } }
    _resize() { if (this._texture) garbage.unregister(this._texture); this._texture = null; call('gpu.resetCanvas', this._node); }
  }
  globalThis.navigator ??= {};
  Object.assign(globalThis.navigator, { gpu: {
    async requestAdapter(options = {}) { const info = call('gpu.adapter', options); return info ? new GPUAdapter(info) : null; },
    getPreferredCanvasFormat() { return 'bgra8unorm'; },
    wgslLanguageFeatures: new Set(),
  } });
  Object.assign(globalThis, { GPUAdapter, GPUDevice, GPUQueue, GPUBuffer, GPUTexture, GPUTextureView, GPUSampler, GPUShaderModule, GPUBindGroup, GPUBindGroupLayout, GPUPipelineLayout, GPURenderPipeline, GPUComputePipeline, GPUCommandEncoder, GPURenderPassEncoder, GPUComputePassEncoder, GPURenderBundleEncoder, GPUCanvasContext, GPUValidationError, GPUOutOfMemoryError, GPUUncapturedErrorEvent, GPUQuerySet, GPUExternalTexture, GPUDeviceLostInfo,
    GPUBufferUsage: Object.freeze({ MAP_READ: 1, MAP_WRITE: 2, COPY_SRC: 4, COPY_DST: 8, INDEX: 16, VERTEX: 32, UNIFORM: 64, STORAGE: 128, INDIRECT: 256, QUERY_RESOLVE: 512 }),
    GPUTextureUsage: Object.freeze({ COPY_SRC: 1, COPY_DST: 2, TEXTURE_BINDING: 4, STORAGE_BINDING: 8, RENDER_ATTACHMENT: 16 }),
    GPUShaderStage: Object.freeze({ VERTEX: 1, FRAGMENT: 2, COMPUTE: 4 }),
    GPUMapMode: Object.freeze({ READ: 1, WRITE: 2 }), GPUColorWrite: Object.freeze({ RED: 1, GREEN: 2, BLUE: 4, ALPHA: 8, ALL: 15 }),
  });
})();
