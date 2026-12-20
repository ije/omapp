class DOMRectReadOnly {
  constructor(x = 0, y = 0, width = 0, height = 0) {
    this.x = x;
    this.y = y;
    this.width = width;
    this.height = height;
  }
  get left() {
    return Math.min(this.x, this.x + this.width);
  }
  get right() {
    return Math.max(this.x, this.x + this.width);
  }
  get top() {
    return Math.min(this.y, this.y + this.height);
  }
  get bottom() {
    return Math.max(this.y, this.y + this.height);
  }
  toJSON() {
    return {
      x: this.x,
      y: this.y,
      width: this.width,
      height: this.height,
      top: this.top,
      right: this.right,
      bottom: this.bottom,
      left: this.left
    };
  }
  static fromRect(r = {}) {
    return new this(r.x, r.y, r.width, r.height);
  }
}
class DOMRect extends DOMRectReadOnly {}
class UIEvent extends Event {
  constructor(type, options) {
    options ??= {};
    super(type, options);
    if (options.view != null && options.view !== globalThis) throw new TypeError('The view is not a Window');
    this.view = options.view ?? null;
    this.detail = options.detail ?? 0;
  }
  get which() {
    return 0;
  }
  initUIEvent(type, bubbles, cancelable, view = null, detail = 0) {
    if (eventState(this).dispatching) return;
    this.initEvent(type, bubbles, cancelable);
    Object.assign(this, { view, detail });
  }
}
const mouseFields = {
  screenX: 0,
  screenY: 0,
  clientX: 0,
  clientY: 0,
  ctrlKey: false,
  shiftKey: false,
  altKey: false,
  metaKey: false,
  button: 0,
  buttons: 0,
  relatedTarget: null,
  movementX: 0,
  movementY: 0
};
const layerOffset = (event, axis) => {
  for (let node = event.target; node?.nodeType === 1; node = node.parentElement)
    if (getComputedStyle(node).position !== 'static')
      return Math.floor(
        (axis ? event.clientY : event.clientX) - node.getBoundingClientRect()[axis ? 'top' : 'left']
      );
  return axis ? event.pageY : event.pageX;
};
class MouseEvent extends UIEvent {
  constructor(type, options) {
    options ??= {};
    super(type, options);
    for (const key in mouseFields) {
      const value = options[key],
        base = mouseFields[key];
      this[key] =
        value === undefined ? base : typeof base === 'number' ? +value : typeof base === 'boolean' ? !!value : value;
    }
    // Like Chrome, mouse events have whole coordinates, and their offsets are rounded from the exact point. Pointer events keep fractions.
    if (
      (!(this instanceof PointerEvent) || /^(click|auxclick|contextmenu)$/.test(type)) &&
      (this.clientX % 1 || this.clientY % 1 || this.screenX % 1 || this.screenY % 1)
    ) {
      Object.assign(eventState(this), { x: this.clientX, y: this.clientY });
      for (const key of ['clientX', 'clientY', 'screenX', 'screenY']) this[key] = Math.floor(this[key]);
    }
  }
  get x() {
    return this.clientX;
  }
  get y() {
    return this.clientY;
  }
  get pageX() {
    return this.clientX + pageScroll(4);
  }
  get pageY() {
    return this.clientY + pageScroll(5);
  }
  get offsetX() {
    const target = this.target,
      x = eventState(this).x ?? this.clientX,
      offset = target?.getBoundingClientRect
        ? x - target.getBoundingClientRect().left - target.clientLeft * zoomOf(target)
        : x;
    return this instanceof PointerEvent && !/^(click|auxclick|contextmenu)$/.test(this.type)
      ? offset
      : Math.round(offset);
  }
  get offsetY() {
    const target = this.target,
      y = eventState(this).y ?? this.clientY,
      offset = target?.getBoundingClientRect
        ? y - target.getBoundingClientRect().top - target.clientTop * zoomOf(target)
        : y;
    return this instanceof PointerEvent && !/^(click|auxclick|contextmenu)$/.test(this.type)
      ? offset
      : Math.round(offset);
  }
  get which() {
    return eventState(this).which ?? this.button + 1;
  }
  // Like Chrome, relative to the nearest positioned box, or to the page.
  get layerX() {
    return layerOffset(this, 0);
  }
  get layerY() {
    return layerOffset(this, 1);
  }
  initMouseEvent(
    type,
    bubbles,
    cancelable,
    view,
    detail,
    screenX,
    screenY,
    clientX,
    clientY,
    ctrlKey,
    altKey,
    shiftKey,
    metaKey,
    button,
    relatedTarget
  ) {
    if (eventState(this).dispatching) return;
    this.initEvent(type, bubbles, cancelable);
    Object.assign(this, {
      view,
      detail,
      screenX,
      screenY,
      clientX,
      clientY,
      ctrlKey,
      altKey,
      shiftKey,
      metaKey,
      button,
      relatedTarget
    });
  }
  getModifierState(key) {
    return !!this[{ Control: 'ctrlKey', Meta: 'metaKey', Alt: 'altKey', Shift: 'shiftKey' }[key]];
  }
}
class WheelEvent extends MouseEvent {
  constructor(type, options) {
    options ??= {};
    super(type, options);
    this.deltaX = +(options.deltaX ?? 0);
    this.deltaY = +(options.deltaY ?? 0);
    this.deltaZ = +(options.deltaZ ?? 0);
    this.deltaMode = options.deltaMode >>> 0;
    if (options.wheelDeltaX || options.wheelDeltaY) Object.assign(eventState(this), { wheelX: options.wheelDeltaX | 0, wheelY: options.wheelDeltaY | 0 });
  }
  // The legacy deltas of Chrome, with the other sign.
  get wheelDeltaX() {
    return eventState(this).wheelX || -this.deltaX | 0;
  }
  get wheelDeltaY() {
    return eventState(this).wheelY || -this.deltaY | 0;
  }
  get wheelDelta() {
    return this.wheelDeltaY || this.wheelDeltaX;
  }
}
for (const [name, value] of Object.entries({ DOM_DELTA_PIXEL: 0, DOM_DELTA_LINE: 1, DOM_DELTA_PAGE: 2 })) {
  WheelEvent[name] = value;
  WheelEvent.prototype[name] = value;
}
class ToggleEvent extends Event {
  constructor(type, options) {
    options ??= {};
    super(type, options);
    this.oldState = options.oldState ?? '';
    this.newState = options.newState ?? '';
    this.source = options.source ?? null;
  }
}
class ContentVisibilityAutoStateChangeEvent extends Event {
  constructor(type, options) {
    options ??= {};
    super(type, options);
    this.skipped = !!options.skipped;
  }
}
class SubmitEvent extends Event {
  constructor(type, options) {
    options ??= {};
    super(type, options);
    this.submitter = options.submitter ?? null;
  }
}
class TransitionEvent extends Event {
  constructor(type, options) {
    options ??= {};
    super(type, options);
    this.propertyName = String(options.propertyName ?? '');
    this.elapsedTime = Number(options.elapsedTime ?? 0);
    this.pseudoElement = String(options.pseudoElement ?? '');
  }
}
class AnimationEvent extends Event {
  constructor(type, options) {
    options ??= {};
    super(type, options);
    this.animationName = String(options.animationName ?? '');
    this.elapsedTime = Number(options.elapsedTime ?? 0);
    this.pseudoElement = String(options.pseudoElement ?? '');
  }
}
class HashChangeEvent extends Event {
  constructor(type, options) {
    options ??= {};
    super(type, options);
    this.oldURL = String(options.oldURL ?? '');
    this.newURL = String(options.newURL ?? '');
  }
}
class PopStateEvent extends Event {
  constructor(type, options) {
    options ??= {};
    super(type, options);
    this.state = options.state ?? null;
    this.hasUAVisualTransition = !!options.hasUAVisualTransition;
  }
}
const snapTargets = new WeakMap();
class SnapEvent extends Event {
  constructor(token, type, init) {
    if (token !== snapTargets) throw new TypeError("Failed to construct 'SnapEvent': Illegal constructor");
    super(type, init);
  }
  get snapTargetBlock() {
    return snapTargets.get(this)[0];
  }
  get snapTargetInline() {
    return snapTargets.get(this)[1];
  }
}
class PageTransitionEvent extends Event {
  constructor(type, options) {
    options ??= {};
    super(type, options);
    this.persisted = !!options.persisted;
  }
}
class StorageEvent extends Event {
  constructor(type, options) {
    options ??= {};
    super(type, options);
    this.key = options.key ?? null;
    this.oldValue = options.oldValue ?? null;
    this.newValue = options.newValue ?? null;
    this.url = String(options.url ?? '');
    this.storageArea = options.storageArea ?? null;
  }
}
class FormDataEvent extends Event {
  constructor(type, options) {
    options ??= {};
    if (!(options?.formData instanceof FormData)) throw new TypeError('formData is required');
    super(type, options);
    this.formData = options.formData;
  }
}
class BeforeUnloadEvent extends Event {
  returnValue = '';
}
const keyFields = {
  key: '',
  code: '',
  location: 0,
  keyCode: 0,
  charCode: 0,
  ctrlKey: false,
  metaKey: false,
  altKey: false,
  shiftKey: false,
  repeat: false,
  isComposing: false
};
class KeyboardEvent extends UIEvent {
  constructor(type, options) {
    options ??= {};
    super(type, options);
    // As for any init dictionary, only its own members count, converted to their types.
    for (const key in keyFields) {
      const value = options[key],
        base = keyFields[key];
      this[key] =
        value === undefined ? base : typeof base === 'string' ? String(value) : typeof base === 'number' ? value >>> 0 : !!value;
    }
    if (options.which !== undefined) eventState(this).which = options.which;
  }
  get which() {
    return eventState(this).which ?? this.keyCode;
  }
  initKeyboardEvent(type, bubbles, cancelable, view = null, key = '', location = 0, ctrlKey, altKey, shiftKey, metaKey) {
    if (eventState(this).dispatching) return;
    this.initEvent(type, bubbles, cancelable);
    Object.assign(this, { view, key, location, ctrlKey: !!ctrlKey, altKey: !!altKey, shiftKey: !!shiftKey, metaKey: !!metaKey });
  }
  getModifierState(key) {
    return !!this[{ Control: 'ctrlKey', Meta: 'metaKey', Alt: 'altKey', Shift: 'shiftKey' }[key]];
  }
}
for (const [name, value] of Object.entries({
  DOM_KEY_LOCATION_STANDARD: 0,
  DOM_KEY_LOCATION_LEFT: 1,
  DOM_KEY_LOCATION_RIGHT: 2,
  DOM_KEY_LOCATION_NUMPAD: 3
})) {
  KeyboardEvent[name] = value;
  KeyboardEvent.prototype[name] = value;
}
class PointerEvent extends MouseEvent {
  constructor(type, options) {
    options ??= {};
    super(type, options);
    // As in Chrome, the tilt gives the angles when only the tilt is set, and the angles give the tilt.
    let { tiltX, tiltY, altitudeAngle, azimuthAngle } = options;
    const rad = Math.PI / 180;
    if (altitudeAngle === undefined && azimuthAngle === undefined && (tiltX || tiltY)) {
      const x = (tiltX ?? 0) * rad,
        y = (tiltY ?? 0) * rad;
      if (!y) [azimuthAngle, altitudeAngle] = [x < 0 ? Math.PI : 0, Math.PI / 2 - Math.abs(x)];
      else if (!x) [azimuthAngle, altitudeAngle] = [y < 0 ? Math.PI * 1.5 : Math.PI / 2, Math.PI / 2 - Math.abs(y)];
      else {
        const [tx, ty] = [Math.tan(x), Math.tan(y)];
        azimuthAngle = (Math.atan2(ty, tx) + Math.PI * 2) % (Math.PI * 2);
        altitudeAngle = Math.atan(1 / Math.hypot(tx, ty));
      }
    } else if (tiltX === undefined && tiltY === undefined && (altitudeAngle !== undefined || azimuthAngle !== undefined)) {
      const a = altitudeAngle ?? Math.PI / 2,
        z = azimuthAngle ?? 0,
        r = Math.cos(a) / Math.max(Math.sin(a), 1e-9);
      tiltX = Math.round(Math.atan(Math.cos(z) * r) / rad) || 0;
      tiltY = Math.round(Math.atan(Math.sin(z) * r) / rad) || 0;
    }
    Object.assign(this, {
      pointerId: options.pointerId ?? 0,
      width: options.width ?? 1,
      height: options.height ?? 1,
      pressure: options.pressure ?? (this.buttons ? 0.5 : 0),
      tangentialPressure: options.tangentialPressure ?? 0,
      tiltX: tiltX ?? 0,
      tiltY: tiltY ?? 0,
      twist: options.twist ?? 0,
      altitudeAngle: altitudeAngle ?? Math.PI / 2,
      azimuthAngle: azimuthAngle ?? 0,
      pointerType: options.pointerType ?? '',
      isPrimary: options.isPrimary ?? false,
      persistentDeviceId: options.persistentDeviceId ?? 0
    });
  }
  getCoalescedEvents() {
    return [];
  }
  getPredictedEvents() {
    return [];
  }
}
class FocusEvent extends UIEvent {
  constructor(type, options) {
    options ??= {};
    super(type, options);
    this.relatedTarget = options.relatedTarget ?? null;
  }
}
class InputEvent extends UIEvent {
  constructor(type, options) {
    options ??= {};
    super(type, options);
    this.data = options.data ?? null;
    this.inputType = options.inputType ?? '';
    this.isComposing = !!options.isComposing;
    this.dataTransfer = options.dataTransfer ?? null;
    this._targetRanges = Array.from(options.targetRanges ?? []);
  }
  getTargetRanges() {
    return this._targetRanges.slice();
  }
}
const droppedDirectories = new WeakSet();
let setFiles, addFile;
class FileList {
  #files = [];
  static {
    const define = (list, value, i) =>
      Object.defineProperty(list, i, { value, enumerable: true, configurable: true });
    setFiles = (list, files) => {
      const old = list.#files;
      for (let i = files.length; i < old.length; i++) delete list[i];
      list.#files = files;
      files.forEach((value, i) => old[i] !== value && define(list, value, i));
      return list;
    };
    addFile = (list, file) => define(list, file, list.#files.push(file) - 1);
  }
  constructor(key) {
    if (key !== setFiles) throw new TypeError("Failed to construct 'FileList': Illegal constructor");
  }
  static _revive(files) {
    return setFiles(new FileList(setFiles), files);
  }
  get length() {
    return this.#files.length;
  }
  item(index) {
    return this.#files[index >>> 0] ?? null;
  }
}
Object.defineProperty(FileList.prototype, Symbol.iterator, {
  configurable: true,
  writable: true,
  value: Array.prototype.values
});
// The format of a data item, as the HTML standard converts it.
const dataFormat = type => {
  type = String(type).toLowerCase();
  return type === 'text' ? 'text/plain' : type === 'url' ? 'text/uri-list' : type;
};
const fileList = (files = []) => setFiles(new FileList(setFiles), files);
class DataTransfer {
  get files() {
    return this._files;
  }
  constructor() {
    this.dropEffect = 'none';
    this.effectAllowed = 'all';
    this._data = new Map();
    this._files = fileList();
    this.items = [];
    this.items.add = (value, type) => {
      if (this._mode) return null;
      if (value instanceof File) {
        addFile(this._files, value);
        const directory = droppedDirectories.has(value),
          item = {
            kind: 'file',
            type: value.type,
            getAsFile: () => value,
            getAsString: () => {},
            webkitGetAsEntry: () => ({
              isFile: !directory,
              isDirectory: directory,
              name: value.name,
              fullPath: '/' + value.name
            })
          };
        this.items.push(item);
        return item;
      }
      this.setData(type, String(value));
      return this.items.at(-1);
    };
    this.items.remove = index => {
      if (this._mode) return;
      const item = this.items[index];
      if (item?.kind === 'file') {
        const files = [...this._files];
        files.splice(files.indexOf(item.getAsFile()), 1);
        setFiles(this._files, files);
      } else if (item) this._data.delete(item.type);
      this.items.splice(index, 1);
    };
    this.items.clear = () => {
      if (this._mode) return;
      this.items.length = 0;
      setFiles(this._files, []);
      this._data.clear();
    };
  }
  get types() {
    return [...this._data.keys(), ...(this.items.some(item => item.kind === 'file') ? ['Files'] : [])];
  }
  // `_mode` of the data store of a drag: 'p' (protected) shows only the types, 'r' (read-only) the data too.
  getData(type) {
    return this._mode === 'p' ? '' : (this._data.get(dataFormat(type)) ?? '');
  }
  setData(type, data) {
    if (this._mode) return;
    type = dataFormat(type);
    this._data.set(type, String(data));
    const item = {
      kind: 'string',
      type,
      getAsFile: () => null,
      getAsString: callback => queueMicrotask(() => callback(this.getData(type)))
    };
    const index = this.items.findIndex(item => item.type === type && item.kind === 'string');
    if (index < 0) this.items.push(item);
    else this.items[index] = item;
  }
  clearData(type) {
    if (this._mode) return;
    if (type === undefined) {
      this._data.clear();
      this.items.splice(0, this.items.length, ...this.items.filter(item => item.kind === 'file'));
    } else {
      type = dataFormat(type);
      this._data.delete(type);
      const index = this.items.findIndex(item => item.type === type && item.kind === 'string');
      if (index >= 0) this.items.splice(index, 1);
    }
  }
}
class ClipboardEvent extends Event {
  constructor(type, options) {
    options ??= {};
    super(type, options);
    this.clipboardData = options.clipboardData ?? null;
  }
}
class DragEvent extends MouseEvent {
  constructor(type, options) {
    options ??= {};
    super(type, options);
    this.dataTransfer = options.dataTransfer ?? null;
  }
}
class Touch {
  constructor(init) {
    if (init?.identifier === undefined || init.target == null) throw new TypeError("Failed to construct 'Touch': identifier and target are required");
    const { clientX = 0, clientY = 0 } = init;
    Object.assign(this, { identifier: init.identifier | 0, target: init.target, screenX: init.screenX ?? 0, screenY: init.screenY ?? 0, clientX, clientY, pageX: init.pageX ?? clientX + scrollX, pageY: init.pageY ?? clientY + scrollY, radiusX: init.radiusX ?? 0, radiusY: init.radiusY ?? 0, rotationAngle: init.rotationAngle ?? 0, force: init.force ?? 0 });
  }
}
class TouchList extends List {}
class TouchEvent extends UIEvent {
  constructor(type, options) {
    options ??= {};
    super(type, options);
    for (const key of ['touches', 'targetTouches', 'changedTouches']) this[key] = listOf(TouchList, Array.from(options[key] ?? []));
    for (const key of ['altKey', 'metaKey', 'ctrlKey', 'shiftKey']) this[key] = !!options[key];
  }
}
// Pages get these, as in Chrome on a desktop, but no device sends them.
class DeviceMotionEvent extends Event {
  constructor(type, options) {
    options ??= {};
    super(type, options);
    const vector = (value, keys) => (value ? Object.fromEntries(keys.map(key => [key, value[key] ?? null])) : null);
    this.acceleration = vector(options.acceleration, ['x', 'y', 'z']);
    this.accelerationIncludingGravity = vector(options.accelerationIncludingGravity, ['x', 'y', 'z']);
    this.rotationRate = vector(options.rotationRate, ['alpha', 'beta', 'gamma']);
    this.interval = options.interval ?? 0;
  }
}
class DeviceOrientationEvent extends Event {
  constructor(type, options) {
    options ??= {};
    super(type, options);
    this.alpha = options.alpha ?? null;
    this.beta = options.beta ?? null;
    this.gamma = options.gamma ?? null;
    this.absolute = !!options.absolute;
  }
}
// As in Chrome, only `document.createEvent('TextEvent')` makes one.
class TextEvent extends UIEvent {
  constructor(token) {
    if (token !== keyFields) throw new TypeError("Failed to construct 'TextEvent': Illegal constructor");
    super('');
    this.data = '';
  }
  initTextEvent(type, bubbles, cancelable, view = null, data = '') {
    if (eventState(this).dispatching) return;
    this.initUIEvent(type, bubbles, cancelable, view);
    this.data = String(data);
  }
}
class CompositionEvent extends UIEvent {
  constructor(type, options) {
    options ??= {};
    super(type, options);
    this.data = options.data ?? '';
  }
}
