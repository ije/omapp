// Audio input. `getUserMedia()` opens a device in the runtime. A recorder or a Web Audio node taps its track, and
// reads the samples at its own sample rate when it needs them, so an open device alone does not wake the page.
const inputs = new Map(),
  streamKey = Symbol();
class OverconstrainedError extends DOMException {
  constructor(constraint, message = '') {
    super(message, 'OverconstrainedError');
    this.constraint = constraint;
  }
}
class MediaStreamTrack extends EventTarget {
  kind = 'audio';
  id = crypto.randomUUID();
  enabled = true;
  muted = false;
  readyState = 'live';
  contentHint = '';
  _taps = new Set();
  constructor(key, source, constraints) {
    if (key !== streamKey) throw new TypeError('Illegal constructor');
    super();
    this._source = source;
    this._constraints = constraints;
    source.tracks.add(this);
  }
  get label() {
    return this._source.label;
  }
  get _rate() {
    const rate = this._constraints.sampleRate;
    return Math.round(+(rate?.exact ?? rate?.ideal ?? rate)) || this._source.rate;
  }
  // A reader of the samples at `rate`. `read()` gives the interleaved samples since the last read, and `ended` runs
  // when the track ends.
  _tap(rate, ended) {
    if (this.readyState === 'ended') return { read: () => new Float32Array(), close() {} };
    const source = this._source,
      id = call('media.input.tap', source.id, rate);
    const tap = {
      ended,
      read: () => {
        if (!this._taps.has(tap)) return new Float32Array();
        const bytes = call('media.input.read', source.id, id),
          samples = new Float32Array(bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength));
        return this.enabled ? samples : samples.fill(0);
      },
      close: () => {
        if (this._taps.delete(tap)) call('media.input.untap', source.id, id);
      }
    };
    this._taps.add(tap);
    return tap;
  }
  _end(fire) {
    if (this.readyState === 'ended') return;
    for (const tap of [...this._taps]) tap.ended?.();
    for (const tap of [...this._taps]) tap.close();
    this.readyState = 'ended';
    const source = this._source;
    if (source.tracks.delete(this) && !source.tracks.size && inputs.delete(source.id))
      call('media.input.close', source.id);
    if (fire) this.dispatchEvent(new Event('ended'));
  }
  stop() {
    this._end(false);
  }
  clone() {
    const track = new MediaStreamTrack(streamKey, this._source, this._constraints);
    track.enabled = this.enabled;
    if (this.readyState === 'ended') track._end(false);
    return track;
  }
  getSettings() {
    const source = this._source;
    return {
      deviceId: source.device,
      groupId: '',
      sampleRate: this._rate,
      channelCount: source.channels,
      echoCancellation: false,
      noiseSuppression: false,
      autoGainControl: false
    };
  }
  getCapabilities() {
    const source = this._source;
    return {
      deviceId: source.device,
      groupId: '',
      sampleRate: { min: 3000, max: 768000 },
      channelCount: { min: 1, max: source.channels },
      echoCancellation: [false],
      noiseSuppression: [false],
      autoGainControl: [false]
    };
  }
  getConstraints() {
    return this._constraints;
  }
  applyConstraints(constraints = {}) {
    this._constraints = constraints;
    return Promise.resolve();
  }
}
class MediaStream extends EventTarget {
  id = crypto.randomUUID();
  constructor(from) {
    super();
    this._tracks = new Set(from instanceof MediaStream ? from._tracks : from);
  }
  get active() {
    return this.getTracks().some(track => track.readyState === 'live');
  }
  getTracks() {
    return [...this._tracks];
  }
  getAudioTracks() {
    return [...this._tracks];
  }
  getVideoTracks() {
    return [];
  }
  getTrackById(id) {
    return this.getTracks().find(track => track.id === id) ?? null;
  }
  addTrack(track) {
    this._tracks.add(track);
  }
  removeTrack(track) {
    this._tracks.delete(track);
  }
  clone() {
    return new MediaStream(this.getTracks().map(track => track.clone()));
  }
}
class MediaDeviceInfo {
  constructor(key, deviceId, label) {
    if (key !== streamKey) throw new TypeError('Illegal constructor');
    Object.assign(this, { deviceId, kind: 'audioinput', label, groupId: '' });
  }
  toJSON() {
    return { ...this };
  }
}
class MediaDevices extends EventTarget {
  constructor(key) {
    if (key !== streamKey) throw new TypeError('Illegal constructor');
    super();
  }
  async enumerateDevices() {
    // As in Chrome, a page without the permission gets no labels.
    const named = await permitted('check', 'media', { mediaType: 'audio' });
    return new Promise(resolve => {
      const id = call('media.input.devices');
      inputs.set(id, (kind, list) => {
        inputs.delete(id);
        resolve(list.map(([device, label]) => new MediaDeviceInfo(streamKey, named ? device : '', named ? label : '')));
      });
    });
  }
  getSupportedConstraints() {
    return { deviceId: true, channelCount: true, sampleRate: true };
  }
  // There is no camera, so a request for video fails as on a computer without one.
  async getUserMedia(constraints) {
    const audio = constraints?.audio,
      video = constraints?.video;
    if (!audio && !video) throw new TypeError('At least one of audio and video must be requested');
    if (video) throw new DOMException('Requested device not found', 'NotFoundError');
    if (!(await permitted('request', 'media', { mediaTypes: ['audio'] })))
      throw new DOMException('Permission denied', 'NotAllowedError');
    const wanted = audio === true ? {} : audio,
      device = wanted.deviceId,
      channels = wanted.channelCount;
    return new Promise((resolve, reject) => {
      const id = call(
          'media.input.open',
          [device?.exact ?? device?.ideal ?? device].flat()[0] ?? null,
          device?.exact !== undefined,
          (channels?.exact ?? channels?.ideal ?? channels) >= 2
        ),
        source = { id, tracks: new Set() };
      inputs.set(id, (kind, ...values) => {
        if (kind === 'open') {
          [source.label, source.device, source.rate, source.channels] = values;
          return resolve(new MediaStream([new MediaStreamTrack(streamKey, source, wanted)]));
        }
        if (kind === 'ended') return [...source.tracks].forEach(track => track._end(true));
        inputs.delete(id);
        call('media.input.close', id);
        reject(
          values[0] === 'OverconstrainedError'
            ? new OverconstrainedError(values[1])
            : new DOMException(values[1], values[0])
        );
      });
    });
  }
  getDisplayMedia() {
    return Promise.reject(new DOMException('Screen capture is not supported', 'NotSupportedError'));
  }
}
// Records the first audio track as a WAV file of 16-bit PCM samples. There is no encoder for other types.
class MediaRecorder extends EventTarget {
  state = 'inactive';
  static isTypeSupported(type) {
    return /^(audio\/(wav|wave|x-wav)(;\s*codecs="?1"?)?)?$/i.test(String(type).trim());
  }
  constructor(stream, options) {
    super();
    if (!(stream instanceof MediaStream))
      throw new TypeError("Failed to construct 'MediaRecorder': parameter 1 is not of type 'MediaStream'.");
    if (!MediaRecorder.isTypeSupported(options?.mimeType ?? ''))
      throw new DOMException('The type is not supported', 'NotSupportedError');
    this.stream = stream;
    this.mimeType = options?.mimeType || 'audio/wav';
    this.audioBitsPerSecond = 0;
  }
  start(timeslice) {
    if (this.state !== 'inactive') throw new DOMException('The recorder has started', 'InvalidStateError');
    const track = this.stream.getTracks().find(track => track.readyState === 'live');
    if (!track) throw new DOMException('The stream has no live track', 'NotSupportedError');
    this._format = [track._rate, track._source.channels];
    this.audioBitsPerSecond = this._format[0] * this._format[1] * 16;
    this.state = 'recording';
    this._parts = [];
    this._first = true;
    this._tap = track._tap(this._format[0], () => this.stop());
    // Without a time slice, the samples still leave the runtime each second.
    this._timer = setInterval(
      () => {
        this._read();
        if (timeslice !== undefined) this._send();
      },
      Math.max(1, +timeslice || 1000)
    );
    setTimeout(() => this.dispatchEvent(new Event('start')));
  }
  _read() {
    const samples = this._tap.read(),
      pcm = new Int16Array(samples.length);
    if (this.state !== 'recording' || !pcm.length) return;
    for (let i = 0; i < pcm.length; i++) pcm[i] = Math.max(-32768, Math.min(32767, samples[i] * 32768));
    this._parts.push(pcm);
  }
  // Fires `dataavailable` with what was recorded since the last one, in a task.
  _send(last) {
    const parts = this._parts;
    if (this._first) {
      // The sizes of a file that comes in parts are not known, so its header has the largest ones.
      const [rate, channels] = this._format,
        bytes = last ? parts.reduce((sum, part) => sum + part.byteLength, 0) : 0xffffffff - 36,
        view = new DataView(new ArrayBuffer(44));
      [0x52494646, 0, 0x57415645, 0x666d7420].forEach((word, i) => view.setUint32(i * 4, word));
      view.setUint32(4, 36 + bytes, true);
      view.setUint32(16, 16, true);
      view.setUint16(20, 1, true);
      view.setUint16(22, channels, true);
      view.setUint32(24, rate, true);
      view.setUint32(28, rate * channels * 2, true);
      view.setUint16(32, channels * 2, true);
      view.setUint16(34, 16, true);
      view.setUint32(36, 0x64617461);
      view.setUint32(40, bytes, true);
      parts.unshift(view);
    }
    const data = new Blob(parts, { type: this.mimeType });
    this._parts = [];
    this._first = false;
    setTimeout(() => {
      this.dispatchEvent(Object.assign(new Event('dataavailable'), { data, timecode: performance.now() }));
      if (last) this.dispatchEvent(new Event('stop'));
    });
  }
  stop() {
    if (this.state === 'inactive') return;
    this._read();
    this._tap.close();
    clearInterval(this._timer);
    this.state = 'inactive';
    this._send(true);
  }
  requestData() {
    if (this.state === 'inactive') throw new DOMException('The recorder is not active', 'InvalidStateError');
    this._read();
    this._send();
  }
  _set(state, name) {
    if (this.state === 'inactive') throw new DOMException('The recorder is not active', 'InvalidStateError');
    if (this.state === state) return;
    this._read();
    this.state = state;
    setTimeout(() => this.dispatchEvent(new Event(name)));
  }
  pause() {
    this._set('paused', 'pause');
  }
  resume() {
    this._set('recording', 'resume');
  }
}
internal.__omappHandlers(MediaStreamTrack.prototype, ['ended', 'mute', 'unmute']);
internal.__omappHandlers(MediaStream.prototype, ['addtrack', 'removetrack']);
internal.__omappHandlers(MediaDevices.prototype, ['devicechange']);
internal.__omappHandlers(MediaRecorder.prototype, ['start', 'stop', 'dataavailable', 'pause', 'resume', 'error']);
Object.defineProperty(navigator, 'mediaDevices', {
  value: new MediaDevices(streamKey),
  enumerable: true,
  configurable: true
});
