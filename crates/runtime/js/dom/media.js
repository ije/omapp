const imageTypes = /^image\/(png|jpeg|gif|webp|avif|bmp|svg\+xml|x-icon|vnd\.microsoft\.icon)$/i;
// The source of an image and its density. As in Chrome, the smallest density that is at least the device pixel
// ratio wins, or else the largest.
const pickImage = image => {
  let set = image.getAttribute('srcset'),
    sizes = image.getAttribute('sizes'),
    fallback = image.getAttribute('src');
  if (image.parentNode?.localName === 'picture')
    for (const source of image.parentNode.children) {
      if (source === image) break;
      const media = source.getAttribute('media'),
        type = source.getAttribute('type');
      if (
        source.localName !== 'source' ||
        !source.getAttribute('srcset') ||
        (media && !matchMedia(media).matches) ||
        (type && !imageTypes.test(type.split(';')[0].trim()))
      )
        continue;
      set = source.getAttribute('srcset');
      sizes = source.getAttribute('sizes');
      fallback = null;
      break;
    }
  const candidates = [];
  let widths = false,
    size;
  for (let at = 0, text = set ?? ''; at < text.length;) {
    while (at < text.length && /[\s,]/.test(text[at])) at++;
    let end = at;
    while (end < text.length && !/\s/.test(text[end])) end++;
    if (end === at) break;
    let url = text.slice(at, end),
      descriptor = '';
    if (url.endsWith(',')) url = url.replace(/,+$/, '');
    else {
      const comma = text.indexOf(',', end);
      descriptor = text.slice(end, comma < 0 ? text.length : comma).trim();
      end = comma < 0 ? text.length : comma + 1;
    }
    at = end;
    // As in Chrome, a candidate has at most one density or width, and an `h` only beside a width.
    const parts = descriptor ? descriptor.toLowerCase().split(/\s+/) : [],
      kinds = parts.map(part =>
        /^\d+w$/.test(part)
          ? 'w'
          : /^\d+h$/.test(part)
            ? 'h'
            : /^(\d+\.?\d*|\.\d+)(e[+-]?\d+)?x$/.test(part)
              ? 'x'
              : ''
      );
    const value = parseFloat(parts.find((_, i) => kinds[i] !== 'h') ?? '1'),
      kind = kinds.filter(kind => kind !== 'h');
    if (kinds.includes('') || kind.length > 1 || (kinds.includes('h') && kind[0] !== 'w') || !(value > 0))
      continue;
    if (kind[0] === 'w') widths = true;
    candidates.push([
      url,
      kind[0] === 'w' ? value / (size ??= sizes === null ? innerWidth : host('dom.sizes', sizes)) : value
    ]);
  }
  if (fallback && !widths && !candidates.some(candidate => candidate[1] === 1))
    candidates.push([fallback, 1]);
  if (!candidates.length) return [fallback === null ? '' : resolved(fallback), 1];
  candidates.sort((a, b) => a[1] - b[1]);
  const ratio = devicePixelRatio,
    [url, density] = candidates.find(candidate => candidate[1] >= ratio) ?? candidates.at(-1);
  return [resolved(url), density];
};
class HTMLImageElement extends HTMLElement {
  // Like Chrome, the fractional size of an SVG rounds.
  _natural(axis) {
    const side = this._dimensions?.[axis] ?? 0;
    return Math[Number.isInteger(side) ? 'floor' : 'round'](side / this._density);
  }
  get naturalWidth() {
    return this._natural(0);
  }
  get naturalHeight() {
    return this._natural(1);
  }
  // Without a box, Chrome gives the integer at the start of the attribute, else the natural size.
  get width() {
    const value = int(this.getAttribute('width'));
    return value >= 0 ? value : this.naturalWidth;
  }
  set width(value) {
    this.setAttribute('width', (value >>>= 0) > 2147483647 ? 0 : value);
  }
  get height() {
    const value = int(this.getAttribute('height'));
    return value >= 0 ? value : this.naturalHeight;
  }
  set height(value) {
    this.setAttribute('height', (value >>>= 0) > 2147483647 ? 0 : value);
  }
  get complete() {
    return this._complete ?? !(this.src || this.srcset);
  }
  get currentSrc() {
    return this._source ?? '';
  }
  setAttribute(name, value) {
    super.setAttribute(name, value);
    if (name === 'src' || name === 'srcset' || name === 'sizes') this._loadImage();
  }
  removeAttribute(name) {
    super.removeAttribute(name);
    if (name === 'src' || name === 'srcset' || name === 'sizes') this._loadImage();
  }
  // As in Chrome, the image chooses its source in a microtask, so changes in one task start one load.
  _loadImage() {
    if (this._decodedSource && !(this._bits & 32)) {
      const [source, density] = pickImage(this);
      if (
        source === this._decodedSource &&
        density !== this._density &&
        call('dom.imageDensity', this._id, density)
      ) {
        this._density = density;
        this._densitySource = source;
      }
    }
    this._complete = false;
    if (this._bits & 32) flag(this, 32, false);
    if (this._queued) return;
    this._queued = true;
    (this._loading = Promise.resolve().then(() => {
      this._queued = false;
      return this._update();
    })).catch(() => {});
  }
  _update() {
    const cached = this._densitySource;
    this._densitySource = undefined;
    const [source, density] = pickImage(this),
      load = (this._load = {}),
      current = () => this._load === load && this._source === source;
    if (source === cached && density === this._density) {
      this._complete = true;
      dispatch(this, new Event('load'));
      return;
    }
    this._decodedSource = undefined;
    this._source = source;
    this._density = density;
    if (!source) {
      this._complete = true;
      return;
    }
    const loading = (async () => {
      const data = await resource(source, 'Image');
      if (!current()) return;
      const result = await decode(this, data, density, source);
      if (!current()) return;
      if (typeof result === 'string') throw new Error(result);
      this._decodedSource = source;
      this._dimensions = result;
      this._complete = true;
      dispatch(this, new Event('load'));
    })();
    loading.catch(() => {
      if (current()) {
        this._complete = true;
        flag(this, 32, true);
        dispatch(this, new Event('error'));
      }
    });
    return loading;
  }
  // As in Chrome, an image without a source or that fails rejects with an EncodingError.
  decode() {
    if (!this._loading && (this.src || this.srcset)) this._loadImage();
    const failed = () => {
      throw new DOMException('The source image cannot be decoded', 'EncodingError');
    };
    return (this._loading ?? Promise.resolve()).then(() => {
      if (!this._source || this._bits & 32) failed();
    }, failed);
  }
}
HTMLImageElement.prototype._density = 1;
// A plain base64 `data:` URL is decoded here, and other `data:` URLs go through fetch(), which decodes them as browsers do.
const resource = async (source, kind) => {
  if (source.startsWith('data:')) {
    const comma = source.indexOf(',');
    if (source.lastIndexOf(';base64', comma) === comma - 7 && source.indexOf('%', comma) < 0)
      return Uint8Array.fromBase64(source.slice(comma + 1));
  }
  if (/^(app|file):$/.test(new URL(source, globalThis.location?.href).protocol)) return source;
  const response = await internal.__omappLoad(source, 'image');
  if (!response.ok) throw new Error(`${kind} request failed: ${response.status}`);
  return new Uint8Array(await response.arrayBuffer());
};
// Elements with the same `source` share its decoded image.
const decode = (node, data, density = 1, source = '') =>
  new Promise(resolve =>
    decodes.set(
      call(typeof data === 'string' ? 'dom.imageURL' : 'dom.image', node._id, data, density, source),
      resolve
    )
  );
const decodes = new Map();
internal.__omappDecoded = () => {
  // The faces that download settle their `loaded` promises.
  if (documentFonts._loading) documentFonts._all();
  if (decodes.size)
    for (const [request, result] of host('dom.decoded')) {
      decodes.get(request)?.(result);
      decodes.delete(request);
    }
  if (placeholders)
    for (const [node, width, height] of call('dom.frames')) {
      const canvas = wrap(node);
      if (canvas.width !== width) canvas.setAttribute('width', width);
      if (canvas.height !== height) canvas.setAttribute('height', height);
    }
};
internal.__omappImages = (root = document) => {
  find(root._m, rec => {
    if (rec.tag === 'img' && (rec.attrs.has('src') || rec.attrs.has('srcset'))) {
      const image = of(rec);
      if (!image._loading) image._loadImage?.();
    } else if (rec.tag === 'video' || rec.tag === 'audio') {
      const media = of(rec);
      if (!media._network) media._select();
      if (rec.kids.some(kid => kid.tag === 'track')) media._syncTracks();
    } else if (rec.tag === 'link' && rec.attrs.has('href')) of(rec)._loadSheet(true);
    return false;
  });
};
// Retain playing media after page code drops it, as browsers do.
const players = new Map(),
  playing = new Set(),
  mediaFeature = globalThis.__omappMedia;
// Node ids can come back, so a collected element closes its player only when no live element has the id.
const released = new FinalizationRegistry(id => {
  if (!players.get(id)?.deref()) {
    players.delete(id);
    call('media.close', id);
  }
});
delete globalThis.__omappMedia;
const [PLAY, PAUSE, SEEK, VOLUME, MUTED, SPEED, LOOP, PITCH, START] = [0, 1, 2, 3, 4, 5, 6, 7, 8];
const control = (el, op, value = 0) => {
  if (el._open) call('media.control', el._id, op, +value);
};
// Without the media feature, the built-in player plays only PCM WAV in <audio>.
const mediaTypes = mediaFeature
    ? /^(video|audio)\/(mp4|webm|ogg|quicktime|x-matroska|mpeg|mp3|x-m4a|aac|flac|x-flac|wav|wave|x-wav)$/
    : /^audio\/(wav|wave|x-wav)$/,
  mediaCodecs = mediaFeature
    ? /^(avc[13]|hvc1|hev1|vp8|vp9|vp09|av01|mp4a|mp3|opus|vorbis|flac|alac|1)(\.|$)/
    : /^1$/;
internal.__omappMediaPoll = () => {
  if (!players.size && !inputs.size) return;
  for (const el of playing) if (el._connected && !el.isConnected) el.pause();
  for (const [id, kind, ...values] of call('media.poll')) {
    if (id === 'input') {
      inputs.get(kind)?.(...values);
      continue;
    }
    const el = players.get(id)?.deref();
    if (el?._open) el._event(kind, values);
    else players.delete(id);
  }
};
class TimeRanges {
  constructor(ranges = []) {
    this._ranges = ranges;
  }
  get length() {
    return this._ranges.length;
  }
  start(i) {
    return this._range(i)[0];
  }
  end(i) {
    return this._range(i)[1];
  }
  _range(i) {
    const range = this._ranges[i];
    if (!range) throw new DOMException('Index out of range', 'IndexSizeError');
    return range;
  }
}
class MediaError {
  constructor(code, message) {
    this.code = code;
    this.message = message;
  }
}
Object.assign(MediaError, {
  MEDIA_ERR_ABORTED: 1,
  MEDIA_ERR_NETWORK: 2,
  MEDIA_ERR_DECODE: 3,
  MEDIA_ERR_SRC_NOT_SUPPORTED: 4
});
class HTMLMediaElement extends HTMLElement {
  get paused() {
    return this._paused ?? true;
  }
  get ended() {
    return !!this._ended;
  }
  get seeking() {
    return !!this._seeking;
  }
  get readyState() {
    return this._ready ?? 0;
  }
  get networkState() {
    return this._network ?? 0;
  }
  get error() {
    return this._error ?? null;
  }
  get duration() {
    return this._duration ?? NaN;
  }
  get currentSrc() {
    return this._source ?? '';
  }
  get currentTime() {
    if (!this._open || !this._ready) return this._time ?? 0;
    const time = call('media.time', this._id);
    return this._duration < time ? this._duration : time;
  }
  set currentTime(value) {
    value = +value;
    if (!Number.isFinite(value)) throw new TypeError('The provided double value is non-finite.');
    this._seek(value);
  }
  fastSeek(time) {
    this.currentTime = time;
  }
  get volume() {
    return this._volume ?? 1;
  }
  set volume(value) {
    value = +value;
    if (!(value >= 0 && value <= 1))
      throw new DOMException('The volume must be between 0 and 1', 'IndexSizeError');
    if (value === this.volume) return;
    this._volume = value;
    control(this, VOLUME, value);
    this._fire('volumechange');
  }
  get muted() {
    return this._muted ?? this.hasAttribute('muted');
  }
  set muted(value) {
    value = !!value;
    if (value === this.muted) return;
    this._muted = value;
    control(this, MUTED, value);
    this._fire('volumechange');
  }
  get playbackRate() {
    return this._rate ?? 1;
  }
  set playbackRate(value) {
    value = +value;
    if (value !== 0 && !(value >= 0.0625 && value <= 16))
      throw new DOMException('The playback rate is not supported', 'NotSupportedError');
    if (value === this.playbackRate) return;
    const held = this.playbackRate === 0;
    this._rate = value;
    if (value) control(this, SPEED, value);
    // At rate 0 the player pauses, and the element does not.
    if (!this.paused && held !== (value === 0)) {
      control(this, value ? PLAY : PAUSE);
      if (this._tracks) this._march();
    }
    this._fire('ratechange');
  }
  get defaultPlaybackRate() {
    return this._defaultRate ?? 1;
  }
  set defaultPlaybackRate(value) {
    this._defaultRate = +value;
    this._fire('ratechange');
  }
  get preservesPitch() {
    return this._pitch ?? true;
  }
  set preservesPitch(value) {
    this._pitch = !!value;
    control(this, PITCH, this._pitch);
  }
  get buffered() {
    return new TimeRanges(this._ready && this._open ? call('media.ranges', this._id)[1] : []);
  }
  get seekable() {
    return new TimeRanges(this._ready && this._open ? [[0, call('media.ranges', this._id)[0]]] : []);
  }
  get played() {
    return new TimeRanges();
  }
  get srcObject() {
    return null;
  }
  set srcObject(value) {
    if (value !== null) throw new DOMException('Media streams are not supported', 'NotSupportedError');
  }
  canPlayType(type) {
    if (!this._enabled) return '';
    const [mime, ...params] = String(type)
        .toLowerCase()
        .split(';')
        .map(part => part.trim()),
      codecs = params
        .find(part => part.startsWith('codecs='))
        ?.slice(7)
        .replace(/"/g, '');
    return !mediaTypes.test(mime)
      ? ''
      : codecs === undefined
        ? 'maybe'
        : codecs.split(',').every(codec => mediaCodecs.test(codec.trim()))
          ? 'probably'
          : '';
  }
  get _enabled() {
    return mediaFeature || this.localName === 'audio';
  }
  setAttribute(name, value) {
    super.setAttribute(name, value);
    if (name === 'src') this._select();
    else if (name === 'poster') this._poster();
    else if (name === 'loop') control(this, LOOP, 1);
  }
  removeAttribute(name) {
    super.removeAttribute(name);
    if (name === 'loop') control(this, LOOP, 0);
  }
  insertBefore(child, before) {
    const node = super.insertBefore(child, before);
    if (child?.localName === 'track') this._syncTracks();
    else if (!this._network) this._select();
    return node;
  }
  get textTracks() {
    this._syncTracks();
    return this._tracks;
  }
  addTextTrack(kind, label = '', language = '') {
    if (!trackKinds.includes(kind))
      throw new TypeError(`The provided value '${kind}' is not a valid enum value of type TextTrackKind.`);
    const track = new TextTrack(trackToken, this, null, String(kind), String(label), String(language));
    track._mode = 'hidden';
    this._syncTracks();
    this._addTrack(track);
    return track;
  }
  _addTrack(track) {
    fill(this._tracks, [...this._tracks._items, track]);
    setTimeout(() => this._tracks.dispatchEvent(new TrackEvent('addtrack', { track })), 0);
  }
  // Keeps the tracks of the <track> children first, in order, and picks the default ones as Chrome does.
  _syncTracks() {
    this._tracks ??= new TextTrackList(trackToken);
    const elements = this.children,
      list = this._tracks._items,
      own = [];
    for (const element of elements) if (element.localName === 'track') own.push(element.track);
    const gone = list.filter(track => track._element && !own.includes(track));
    if (gone.length || own.some((track, i) => list[i] !== track)) {
      for (const track of gone) {
        track._media = null;
        setTimeout(() => this._tracks.dispatchEvent(new TrackEvent('removetrack', { track })), 0);
      }
      const added = own.filter(track => !list.includes(track));
      fill(this._tracks, [...own, ...list.filter(track => !track._element)]);
      for (const track of added) {
        track._media = this;
        setTimeout(() => this._tracks.dispatchEvent(new TrackEvent('addtrack', { track })), 0);
      }
      for (const track of added)
        if (track._mode === 'disabled' && track._element.default && !track._chosen) {
          track._chosen = true;
          const text = track.kind === 'subtitles' || track.kind === 'captions';
          if (!text || !this._tracks._items.some(other => other._mode === 'showing' && other !== track))
            track.mode = text ? 'showing' : 'hidden';
        }
      if (gone.length) this._march();
    }
  }
  // Updates the active cues of the tracks and the cue box of a video, and fires their events, as Chrome does when
  // the time moves. While the media plays, a timer runs it again at the next cue start or end.
  _march() {
    clearTimeout(this._cueTimer);
    const time = this.currentTime,
      events = [],
      shown = [];
    let next = Infinity;
    for (const track of this._tracks?._items ?? []) {
      const old = track._active ?? [],
        active = [];
      if (track._mode !== 'disabled')
        for (const cue of track._cues)
          if (cue.startTime <= time && time < cue.endTime) active.push(cue);
          else if (cue.startTime > time) next = Math.min(next, cue.startTime);
      for (const cue of active) next = Math.min(next, cue.endTime);
      const exited = old.filter(cue => !active.includes(cue)),
        entered = active.filter(cue => !old.includes(cue));
      if (track._mode === 'disabled') track._active = null;
      else if (exited.length || entered.length) {
        track._active = active;
        if (track._activeCues) fill(track._activeCues, active);
        for (const cue of exited) {
          events.push([cue, 'exit']);
          if (cue.pauseOnExit && !this.paused && !this.seeking && time >= cue.endTime) this.pause();
        }
        for (const cue of entered) events.push([cue, 'enter']);
        events.push([track, 'cuechange']);
        if (track._element) events.push([track._element, 'cuechange']);
      }
      if (track._mode === 'showing') for (const cue of active) shown.push(cueBox(cue));
    }
    if (events.length)
      setTimeout(() => {
        for (const [target, type] of events)
          target instanceof Node ? dispatch(target, new Event(type)) : target.dispatchEvent(new Event(type));
      }, 0);
    const text = shown.length ? JSON.stringify(shown) : '';
    if (this.localName === 'video' && text !== (this._cueText ?? '')) {
      this._cueText = text;
      op(7, this._id, text, text ? 0 : 1);
    }
    if (!this.paused && this.playbackRate && next < Infinity)
      this._cueTimer = setTimeout(() => this._march(), ((next - time) / this.playbackRate) * 1000);
  }
  load() {
    this._select(true);
  }
  play() {
    if (this._error?.code === 4)
      return Promise.reject(new DOMException(this._error.message, 'NotSupportedError'));
    if (!this._open && this._network !== 2) this._select(true);
    if (this._ended) this._seek(0);
    const promise = new Promise((resolve, reject) => (this._plays ??= []).push([resolve, reject]));
    if (this.paused) {
      this._paused = false;
      this._connected = this.isConnected;
      playing.add(this);
      if (this.playbackRate) control(this, PLAY);
      this._fire('play');
      this._fire(this._ready > 2 ? 'playing' : 'waiting');
      if (this._tracks) this._march();
    }
    if (this._ready > 2) this._settle();
    return promise;
  }
  pause() {
    if (this.paused) return;
    this._paused = true;
    playing.delete(this);
    control(this, PAUSE);
    clearTimeout(this._cueTimer);
    this._fire('timeupdate');
    this._fire('pause');
    this._settle(new DOMException('The play() request was interrupted by a call to pause()', 'AbortError'));
  }
  _fire(type) {
    setTimeout(() => dispatch(this, new Event(type)), 0);
  }
  _settle(error) {
    const plays = this._plays ?? [];
    this._plays = [];
    for (const [resolve, reject] of plays) error ? reject(error) : resolve();
  }
  _fail(code, message) {
    this._error = new MediaError(code, message);
    this._network = code === 4 ? 3 : 1;
    this._watch(false);
    playing.delete(this);
    this._fire('error');
    // As in Chrome, a failure while playing pauses.
    if (code !== 4 && !this.paused) {
      this._paused = true;
      this._fire('pause');
    }
    this._settle(new DOMException(message, 'NotSupportedError'));
  }
  // As in Chrome, a seek goes to the nearest time that can be seeked to.
  _seek(time) {
    if (!this._open || !this._ready) {
      this._time = time;
      return;
    }
    time = Math.max(0, Math.min(time, call('media.ranges', this._id)[0]));
    this._seeking = true;
    this._ended = false;
    this._ready = 1;
    control(this, SEEK, time);
    this._fire('seeking');
    if (!this.paused) this._fire('waiting');
  }
  // As in Chrome, the element has enough data again after a seek or a wait.
  _enough(old) {
    this._ready = 4;
    if (this._seeking) {
      this._seeking = false;
      this._fire('timeupdate');
      this._fire('seeked');
    }
    if (old < 3) {
      this._fire('canplay');
      if (!this.paused) this._fire('playing');
    }
    this._fire('canplaythrough');
    if (!this.paused) this._settle();
  }
  // Fires `progress`, `stalled` and `suspend` of a remote source as Chrome does: `progress` each 350 ms while bytes
  // come or the media reads them, `stalled` after 3 s without that, and `suspend` when the download stops.
  _watch(check = true) {
    const [loading, moved, stalled] = check && this._open ? call('media.network', this._id) : [false, false, false];
    if (moved) this._stalled = false;
    if (loading) {
      if (this._network !== 2) this._network = 2;
      else if (moved) this._fire('progress');
      else if (stalled && !this._stalled) {
        this._stalled = true;
        this._fire('stalled');
      }
      if (!this._watcher) {
        // The timer holds the element weakly, so a dropped element that still downloads can be collected.
        const ref = new WeakRef(this),
          watcher = (this._watcher = setInterval(() => {
            const el = ref.deref();
            if (el) el._watch();
            else clearInterval(watcher);
          }, 350));
      }
      return;
    }
    clearInterval(this._watcher);
    this._watcher = undefined;
    if (this._network === 2 && check) {
      this._network = 1;
      if (moved) this._fire('progress');
      this._fire('suspend');
    }
  }
  _poster() {
    const source = this.getAttribute('poster'),
      token = (this._posterToken = {});
    if (this.localName === 'video' && source && !(this._ready > 1))
      resource(resolved(source), 'Poster')
        .then(data => this._posterToken === token && decode(this, data))
        .catch(() => {});
  }
  _select(force = false) {
    const element =
      this.getAttribute('src') === null
        ? this._m.kids
            .map(of)
            .find(
              child =>
                child.localName === 'source' &&
                child.hasAttribute('src') &&
                (!child.type || this.canPlayType(child.type))
            )
        : this;
    if (!element && !this._network) return;
    this._close();
    const token = (this._token = {});
    if (this._network) this._fire('emptied');
    if (!this.paused) {
      this._paused = true;
      playing.delete(this);
      this._fire('pause');
    }
    this._settle(new DOMException('The play() request was interrupted by a new load request', 'AbortError'));
    Object.assign(this, {
      _ready: 0,
      _time: 0,
      _seeking: false,
      _ended: false,
      _error: null,
      _duration: NaN,
      _size: null,
      _source: element?.src ?? '',
      _network: element ? 2 : 0,
      _stalled: false
    });
    this._poster();
    if (!element) return;
    this._fire('loadstart');
    if (!this._enabled)
      return this._fail(4, 'The media feature is disabled. Add "media" to "features" in package.json');
    if (!this._source) return this._fail(4, 'The media has no source');
    if (this.preload === 'none' && !this.autoplay && !force) {
      this._network = 1;
      this._fire('suspend');
      return;
    }
    // Files of the web and of `protocol.handle()` schemes download while they play, with range requests. A `blob:` URL gives the bytes of its Blob, or the
    // file that the user picked.
    const blob = this._source.startsWith('blob:') && blobs.objectURL(this._source);
    this._stream = !/^(data|blob|app|file):/.test(this._source);
    (this._stream
      ? Promise.resolve(this._source)
      : blob
        ? Promise.resolve(droppedFiles.get(blob) ?? blobs.bytes(blob))
        : resource(this._source, 'Media'))
      .then(data => {
        if (this._token !== token) return;
        call('media.open', this._id, data, this.localName === 'video');
        if (!players.has(this._id)) released.register(this, this._id);
        this._open = true;
        players.set(this._id, new WeakRef(this));
        if (this._stream) this._watch();
        if (this.volume !== 1) control(this, VOLUME, this.volume);
        if (this.muted) control(this, MUTED, 1);
        if (this.playbackRate && this.playbackRate !== 1) control(this, SPEED, this.playbackRate);
        if (!this.preservesPitch) control(this, PITCH, 0);
        if (this.loop) control(this, LOOP, 1);
        if (this._due !== undefined) control(this, START, (this._due - performance.now()) / 1000);
        if (this.autoplay && this.paused) this.play().catch(() => {});
        else if (!this.paused && this.playbackRate) control(this, PLAY);
      })
      .catch(error => {
        if (this._token === token) this._fail(4, error.message);
      });
  }
  // Frees the native player and its thread. A later play() or load() opens it again.
  _close() {
    this._token = null;
    this._watch(false);
    if (this._open) {
      this._open = false;
      call('media.close', this._id);
    }
  }
  _event(kind, values) {
    if (kind === 'meta') {
      const [duration, width, height] = values;
      // A local source has all its bytes.
      if (!this._stream) {
        this._network = 1;
        this._fire('progress');
        this._fire('suspend');
      }
      this._duration = duration ?? Infinity;
      this._size = [width, height];
      this._ready = 1;
      this._fire('durationchange');
      if (width) this._fire('resize');
      this._fire('loadedmetadata');
      if (this._time) {
        const time = this._time;
        this._time = 0;
        this._seek(time);
      }
    } else if (kind === 'loaded' || kind === 'seeked' || kind === 'playing') {
      const old = this._ready;
      if (this._stream) this._watch();
      if (kind === 'loaded') {
        this._ready = 2;
        if (this._seeking) {
          this._seeking = false;
          this._fire('timeupdate');
          this._fire('seeked');
        }
        this._fire('loadeddata');
      }
      this._enough(old);
    } else if (kind === 'waiting') {
      this._ready = 2;
      this._fire('timeupdate');
      this._fire('waiting');
    } else if (kind === 'time') {
      this._fire('timeupdate');
      if (this._stream && !this._watcher) this._watch();
    }
    // The player reads the start before the end, so the loop has no gap. Chrome fires a seek at each loop.
    else if (kind === 'looped') {
      this._fire('seeking');
      this._fire('waiting');
      this._seeking = true;
      this._enough(1);
    } else if (kind === 'ended') {
      this._ended = true;
      this._paused = true;
      playing.delete(this);
      this._fire('timeupdate');
      this._fire('pause');
      this._fire('ended');
    } else if (kind === 'error') this._fail(values[0], values[1]);
    if (kind !== 'frame' && this._tracks) this._march();
    if (kind === 'frame' && values.length) {
      this._presented = (this._presented ?? 0) + 1;
      this._mediaTime = values[0];
      if (this._frameCallbacks?.size && !this._frameQueued) {
        this._frameQueued = true;
        requestAnimationFrame(now => {
          const callbacks = this._frameCallbacks,
            metadata = {
              presentationTime: now,
              expectedDisplayTime: now,
              width: this.videoWidth,
              height: this.videoHeight,
              mediaTime: this._mediaTime,
              presentedFrames: this._presented,
              processingDuration: 0
            };
          this._frameCallbacks = new Map();
          this._frameQueued = false;
          for (const callback of callbacks.values())
            try {
              callback(now, metadata);
            } catch (error) {
              report(error);
            }
        });
      }
    }
  }
}
let videoFrameId = 0;
for (const [key, value] of Object.entries({
  NETWORK_EMPTY: 0,
  NETWORK_IDLE: 1,
  NETWORK_LOADING: 2,
  NETWORK_NO_SOURCE: 3,
  HAVE_NOTHING: 0,
  HAVE_METADATA: 1,
  HAVE_CURRENT_DATA: 2,
  HAVE_FUTURE_DATA: 3,
  HAVE_ENOUGH_DATA: 4
}))
  HTMLMediaElement[key] = HTMLMediaElement.prototype[key] = value;
class HTMLVideoElement extends HTMLMediaElement {
  // Callbacks run in the animation frame after the next new frame of the video.
  requestVideoFrameCallback(callback) {
    if (typeof callback !== 'function') throw new TypeError('Expected a video frame callback');
    (this._frameCallbacks ??= new Map()).set(++videoFrameId, callback);
    return videoFrameId;
  }
  cancelVideoFrameCallback(id) {
    this._frameCallbacks?.delete(id);
  }
  get videoWidth() {
    return this._size?.[0] ?? 0;
  }
  get videoHeight() {
    return this._size?.[1] ?? 0;
  }
}
class HTMLAudioElement extends HTMLMediaElement {}
function Audio(src) {
  const audio = docView.createElement('audio');
  audio.preload = 'auto';
  if (src !== undefined) audio.src = src;
  return audio;
}
Audio.prototype = HTMLAudioElement.prototype;
// Text tracks and WebVTT.
const trackKinds = ['subtitles', 'captions', 'descriptions', 'chapters', 'metadata'],
  trackModes = ['disabled', 'hidden', 'showing'],
  trackToken = Symbol();
const fill = (list, items) => {
  for (let i = items.length; i < list._items.length; i++) delete list[i];
  for (let i = 0; i < items.length; i++) list[i] = items[i];
  list._items = items;
};
const entities = { amp: '&', lt: '<', gt: '>', nbsp: '\u00a0', lrm: '\u200e', rlm: '\u200f' };
// The text of a cue without its tags, like `<b>`, `<v Name>` and timestamps.
const cueText = text => text.replace(/<[^>]*>/g, '').replace(/&(amp|lt|gt|nbsp|lrm|rlm);/g, (_, name) => entities[name]);
// A cue as the video draws it: its runs of text with the flags 1 bold, 2 italic and 4 underline, the left and the width
// of its box in percent of the video width as WebVTT places them, its text alignment (0 left, 1 center, 2 right), and
// its line: a line number or null for auto, or a percent with its alignment (0 start, 1 center, 2 end).
const cueBox = cue => {
  const runs = [],
    flags = [0];
  for (const [, end, tag, text] of cue.text.matchAll(/<(\/?)([a-z]*)[^>]*>|([^<]+)/g))
    if (text !== undefined) runs.push([cueText(text), flags.at(-1)]);
    else if (!/^[biu]$/.test(tag)) continue;
    else if (!end) flags.push(flags.at(-1) | { b: 1, i: 2, u: 4 }[tag]);
    else if (flags.length > 1) flags.pop();
  const start = cue.align === 'start' || cue.align === 'left',
    end = cue.align === 'end' || cue.align === 'right',
    position = cue.position === 'auto' ? (start ? 0 : end ? 100 : 50) : cue.position,
    side = cue.positionAlign !== 'auto' ? cue.positionAlign : start ? 'line-left' : end ? 'line-right' : 'center',
    size = Math.min(
      cue.size,
      side === 'line-left' ? 100 - position : side === 'line-right' ? position : 2 * Math.min(position, 100 - position)
    );
  return [
    runs,
    side === 'line-left' ? position : side === 'line-right' ? position - size : position - size / 2,
    size,
    start ? 0 : end ? 2 : 1,
    cue.line === 'auto' ? (cue.snapToLines ? null : 100) : cue.line,
    cue.snapToLines,
    ['start', 'center', 'end'].indexOf(cue.lineAlign)
  ];
};
const vttTime = text => {
  const parts = text.split(':').map(Number);
  return parts.reduce((total, part) => total * 60 + part, 0);
};
const timing = /^((?:\d+:)?\d{2}:\d{2}\.\d{3})[ \t]+-->[ \t]+((?:\d+:)?\d{2}:\d{2}\.\d{3})(.*)$/;
// Cues of a WebVTT file. Regions and styles are ignored.
const parseVtt = text => {
  const blocks = text
    .replace(/^\ufeff/, '')
    .replace(/\r\n?/g, '\n')
    .split(/\n[ \t]*\n/);
  if (!/^WEBVTT([ \t\n]|$)/.test(blocks[0])) throw new Error('The file is not WebVTT');
  const cues = [];
  for (const block of blocks.slice(1)) {
    const lines = block.replace(/^\n+|\n+$/g, '').split('\n'),
      at = lines[0].includes('-->') ? 0 : 1,
      match = timing.exec(lines[at] ?? '');
    if (!match) continue;
    const cue = new VTTCue(vttTime(match[1]), vttTime(match[2]), lines.slice(at + 1).join('\n'));
    if (at) cue.id = lines[0];
    for (const setting of match[3].trim().split(/[ \t]+/)) {
      const [key, value = ''] = setting.split(':'),
        [first, second] = value.split(',');
      if (key === 'vertical' && (value === 'rl' || value === 'lr')) cue.vertical = value;
      else if (key === 'align' && /^(start|center|end|left|right)$/.test(value)) cue.align = value;
      else if (key === 'size' && /^\d+(\.\d+)?%$/.test(value)) cue.size = parseFloat(value);
      else if (key === 'position' && /^\d+(\.\d+)?%$/.test(first)) {
        cue.position = parseFloat(first);
        if (/^(line-left|center|line-right)$/.test(second)) cue.positionAlign = second;
      } else if (key === 'line' && /^-?\d+(\.\d+)?%?$/.test(first)) {
        cue.snapToLines = !first.endsWith('%');
        cue.line = parseFloat(first);
        if (/^(start|center|end)$/.test(second)) cue.lineAlign = second;
      } else if (key === 'region' && value) cue._region = value;
    }
    cues.push(cue);
  }
  return cues;
};
class TrackEvent extends Event {
  constructor(type, init = {}) {
    super(type, init);
    this.track = init.track ?? null;
  }
}
class TextTrackList extends EventTarget {
  constructor(token) {
    if (token !== trackToken) throw new TypeError('Illegal constructor');
    super();
    this._items = [];
  }
  get length() {
    return this._items.length;
  }
  getTrackById(id) {
    return this._items.find(track => track.id === String(id)) ?? null;
  }
  [Symbol.iterator]() {
    return this._items.values();
  }
}
class TextTrackCueList {
  constructor(token) {
    if (token !== trackToken) throw new TypeError('Illegal constructor');
    this._items = [];
  }
  get length() {
    return this._items.length;
  }
  getCueById(id) {
    return this._items.find(cue => cue.id === String(id)) ?? null;
  }
  [Symbol.iterator]() {
    return this._items.values();
  }
}
class TextTrack extends EventTarget {
  constructor(token, media, element, kind = '', label = '', language = '') {
    if (token !== trackToken) throw new TypeError('Illegal constructor');
    super();
    Object.assign(this, { _media: media, _element: element, _kind: kind, _label: label, _language: language });
    this._mode = 'disabled';
    this._cues = [];
  }
  get kind() {
    return this._element?.kind ?? this._kind;
  }
  get label() {
    return this._element?.label ?? this._label;
  }
  get language() {
    return this._element?.srclang ?? this._language;
  }
  get id() {
    return this._element?.id ?? '';
  }
  get inBandMetadataTrackDispatchType() {
    return '';
  }
  get mode() {
    return this._mode;
  }
  set mode(value) {
    if (!trackModes.includes(value) || value === this._mode) return;
    this._mode = value;
    this._chosen = true;
    const media = this._media;
    if (media && !media._changeQueued) {
      media._changeQueued = true;
      setTimeout(() => {
        media._changeQueued = false;
        media._tracks.dispatchEvent(new Event('change'));
      }, 0);
    }
    if (value !== 'disabled') this._element?._loadTrack();
    media?._march();
  }
  get cues() {
    if (this._mode === 'disabled') return null;
    if (!this._cueList) fill((this._cueList = new TextTrackCueList(trackToken)), this._cues);
    return this._cueList;
  }
  get activeCues() {
    if (this._mode === 'disabled') return null;
    if (!this._activeCues) fill((this._activeCues = new TextTrackCueList(trackToken)), this._active ?? []);
    return this._activeCues;
  }
  addCue(cue) {
    if (!(cue instanceof TextTrackCue)) throw new TypeError("Failed to execute 'addCue' on 'TextTrack'");
    cue.track?._remove(cue);
    cue._track = this;
    const cues = this._cues;
    let at = cues.length;
    while (at && (cues[at - 1].startTime > cue.startTime || (cues[at - 1].startTime === cue.startTime && cues[at - 1].endTime < cue.endTime))) at--;
    cues.splice(at, 0, cue);
    this._changed();
  }
  removeCue(cue) {
    if (cue?.track !== this || !this._cues.includes(cue))
      throw new DOMException('The specified cue is not listed in the TextTrack', 'NotFoundError');
    this._remove(cue);
  }
  _remove(cue) {
    this._cues.splice(this._cues.indexOf(cue), 1);
    cue._track = null;
    this._changed();
  }
  // A cue that changes its times moves to keep the list in order.
  _changed(sort) {
    if (sort) this._cues.sort((a, b) => a.startTime - b.startTime || b.endTime - a.endTime);
    if (this._cueList) fill(this._cueList, this._cues);
    if (this._mode !== 'disabled') this._media?._march();
  }
}
class TextTrackCue extends EventTarget {
  constructor(token, startTime, endTime) {
    if (token !== trackToken) throw new TypeError('Illegal constructor');
    super();
    this.id = '';
    this.pauseOnExit = false;
    this._track = null;
    this._start = +startTime;
    this._end = +endTime;
  }
  get track() {
    return this._track;
  }
  get startTime() {
    return this._start;
  }
  set startTime(value) {
    this._start = +value;
    this._track?._changed(true);
  }
  get endTime() {
    return this._end;
  }
  set endTime(value) {
    this._end = +value;
    this._track?._changed(true);
  }
}
class VTTCue extends TextTrackCue {
  constructor(startTime, endTime, text) {
    if (arguments.length < 3) throw new TypeError(`Failed to construct 'VTTCue': 3 arguments required, but only ${arguments.length} present.`);
    super(trackToken, startTime, endTime);
    Object.assign(this, { vertical: '', snapToLines: true, line: 'auto', lineAlign: 'start', position: 'auto', positionAlign: 'auto', size: 100, align: 'center' });
    this._text = String(text);
  }
  get text() {
    return this._text;
  }
  set text(value) {
    this._text = String(value);
    this._track?._changed();
  }
  get region() {
    return null;
  }
  // `<b>`, `<i>` and `<u>` give their elements, and other tags only their text.
  getCueAsHTML() {
    const fragment = docView.createDocumentFragment(),
      stack = [fragment];
    for (const [, end, tag, text] of this._text.matchAll(/<(\/?)([a-z]*)[^>]*>|([^<]+)/g)) {
      const top = stack.at(-1);
      if (text !== undefined) top.append(cueText(text));
      else if (!/^[biu]$/.test(tag)) continue;
      else if (!end) stack.push(top.appendChild(docView.createElement(tag)));
      else if (stack.length > 1) stack.pop();
    }
    return fragment;
  }
}
class HTMLTrackElement extends HTMLElement {
  get readyState() {
    return this._state ?? 0;
  }
  get track() {
    return (this._track ??= new TextTrack(trackToken, null, this));
  }
  setAttribute(name, value) {
    super.setAttribute(name, value);
    if (name === 'src' && this._state) {
      this._state = 0;
      if (this.track._mode !== 'disabled') this._loadTrack();
    }
  }
  _loadTrack() {
    if (this._state) return;
    this._state = 1;
    const source = this.src,
      track = this.track,
      media = this.parentNode;
    for (const cue of [...track._cues]) track._remove(cue);
    (/^(app|file):/.test(source)
      ? Promise.resolve().then(() => call('media.track', media?._id ?? this._id, source))
      : internal.__omappLoad(source, 'media').then(response => {
          if (!response.ok) throw new Error(`Track request failed: ${response.status}`);
          return response.text();
        })
    )
      .then(text => {
        if (this.src !== source) return;
        const cues = parseVtt(text).sort((a, b) => a.startTime - b.startTime || b.endTime - a.endTime);
        for (const cue of cues) cue._track = track;
        track._cues = cues;
        this._state = 2;
        setTimeout(() => dispatch(this, new Event('load')), 0);
        track._changed();
      })
      .catch(() => {
        if (this.src !== source) return;
        this._state = 3;
        dispatch(this, new Event('error'));
      });
  }
}
for (const [key, value] of Object.entries({ NONE: 0, LOADING: 1, LOADED: 2, ERROR: 3 }))
  HTMLTrackElement[key] = HTMLTrackElement.prototype[key] = value;
internal.__omappHandlers(TextTrackList.prototype, ['addtrack', 'removetrack', 'change']);
internal.__omappHandlers(TextTrack.prototype, ['cuechange']);
internal.__omappHandlers(TextTrackCue.prototype, ['enter', 'exit']);
