let observerOrder = 0;
const entryToken = Symbol();
class MutationRecord {
  constructor(token, record, oldValue) {
    if (token !== entryToken) throw new TypeError('Illegal constructor');
    this.type = record.type;
    this.target = record.target;
    this.addedNodes = record.addedNodes ?? [];
    this.removedNodes = record.removedNodes ?? [];
    this.previousSibling = record.previousSibling ?? null;
    this.nextSibling = record.nextSibling ?? null;
    this.attributeName = record.attributeName ?? null;
    this.attributeNamespace = record.attributeNamespace ?? null;
    this.oldValue = oldValue;
  }
}
class ResizeObserverSize {
  constructor(token, inlineSize, blockSize) {
    if (token !== entryToken) throw new TypeError('Illegal constructor');
    this.inlineSize = inlineSize;
    this.blockSize = blockSize;
  }
}
class ResizeObserverEntry {
  constructor(token, target, contentRect, borderBoxSize, contentBoxSize, devicePixelContentBoxSize) {
    if (token !== entryToken) throw new TypeError('Illegal constructor');
    this.target = target;
    this.contentRect = contentRect;
    this.borderBoxSize = borderBoxSize;
    this.contentBoxSize = contentBoxSize;
    this.devicePixelContentBoxSize = devicePixelContentBoxSize;
  }
}
class IntersectionObserverEntry {
  constructor(token, time, target, rootBounds, boundingClientRect, intersectionRect, isIntersecting, ratio) {
    if (token !== entryToken) throw new TypeError('Illegal constructor');
    this.time = time;
    this.target = target;
    this.rootBounds = rootBounds;
    this.boundingClientRect = boundingClientRect;
    this.intersectionRect = intersectionRect;
    this.isIntersecting = isIntersecting;
    this.intersectionRatio = ratio;
  }
}
const dropTransients = (observer, source) => {
  for (const rec of transients) {
    const list = rec.transient;
    for (let i = list.length - 3; i >= 0; i -= 3)
      if (list[i] === observer && (!source || list[i + 2] === source)) list.splice(i, 3);
  }
};
class MutationObserver {
  constructor(callback) {
    if (typeof callback !== 'function') throw new TypeError('Expected a callback');
    this.callback = callback;
    this._order = ++observerOrder;
    this.targets = new Map();
    this.records = [];
    this._ref = null;
  }
  observe(target, options = {}) {
    if (!(target instanceof Node)) throw new TypeError('Expected a Node');
    const attributes =
        options.attributes ??
        (options.attributeOldValue !== undefined || options.attributeFilter !== undefined),
      characterData = options.characterData ?? options.characterDataOldValue !== undefined;
    if (!options.childList && !attributes && !characterData)
      throw new TypeError('The options must set childList, attributes or characterData');
    if (
      (!attributes && (options.attributeOldValue || options.attributeFilter)) ||
      (!characterData && options.characterDataOldValue)
    )
      throw new TypeError('Old values and filters need their kind of record');
    // A new observe() of a target drops the transient observers that came from it.
    if (this.targets.has(target._m.ref)) dropTransients(this, target._m);
    watch(
      this,
      target,
      {
        ...options,
        attributes,
        characterData,
        attributeFilter:
          options.attributeFilter === undefined ? undefined : Array.from(options.attributeFilter, String)
      },
      observers
    );
    if (this.targets.size > (this._limit ?? 64)) {
      for (const key of this.targets.keys()) if (!key.deref()) this.targets.delete(key);
      this._limit = Math.max(64, this.targets.size * 2);
    }
  }
  disconnect() {
    unwatchAll(this, observers);
    dropTransients(this);
    this.records = [];
  }
  takeRecords() {
    return this.records.splice(0);
  }
}
const intersectionObservers = new Set();
class IntersectionObserver {
  constructor(callback, options = {}) {
    if (typeof callback !== 'function') throw new TypeError('Expected a callback');
    this.callback = callback;
    this.root = options.root ?? null;
    if (this.root !== null && !(this.root instanceof Element || this.root instanceof Document))
      throw new TypeError('Expected an Element or Document root');
    const margins = String(options.rootMargin ?? '0px')
      .trim()
      .split(/\s+/)
      .map(value => {
        const match = /^([-+]?(?:\d+\.?\d*|\.\d+)(?:e[-+]?\d+)?)(px|%)?$/i.exec(value);
        if (!match || (!match[2] && +match[1] !== 0))
          throw new DOMException('Invalid rootMargin', 'SyntaxError');
        return [+match[1], match[2] === '%'];
      });
    if (margins.length > 4) throw new DOMException('Invalid rootMargin', 'SyntaxError');
    const [top, right = top, bottom = top, left = right] = margins;
    this._margins = [top, right, bottom, left];
    this.rootMargin = this._margins.map(([v, p]) => v + (p ? '%' : 'px')).join(' ');
    this.thresholds = [
      ...new Set(Array.isArray(options.threshold) ? options.threshold : [options.threshold ?? 0])
    ].sort((a, b) => a - b);
    if (this.thresholds.some(v => v < 0 || v > 1)) throw new RangeError('Invalid intersection threshold');
    this.targets = new Map();
    this.records = [];
    this._ref = null;
  }
  observe(target) {
    if (this.targets.has(target._m.ref)) return;
    watch(this, target, null, intersectionObservers);
    host('dom.observe', true);
  }
  unobserve(target) {
    unwatch(this, target, intersectionObservers);
  }
  disconnect() {
    unwatchAll(this, intersectionObservers);
    this.records = [];
  }
  takeRecords() {
    return this.records.splice(0);
  }
}
const resizeObservers = new Set();
const atomicTags = /^(img|svg|canvas|video|audio|iframe|embed|object|input|select|textarea|button|math)$/;
class ResizeObserver {
  constructor(callback) {
    if (typeof callback !== 'function') throw new TypeError('Expected a callback');
    this.callback = callback;
    this.targets = new Map();
    this._ref = null;
  }
  observe(target, options) {
    const box = String(options?.box ?? 'content-box');
    if (this.targets.has(target._m.ref) && (this._boxes ??= new WeakMap()).get(target) === box) return;
    (this._boxes ??= new WeakMap()).set(target, box);
    watch(this, target, null, resizeObservers);
    resizeSeen = '';
    host('dom.observe', true);
  }
  unobserve(target) {
    unwatch(this, target, resizeObservers);
  }
  disconnect() {
    unwatchAll(this, resizeObservers);
  }
}
const breakout =
  /^(b|big|blockquote|body|br|center|code|dd|div|dl|dt|em|embed|h[1-6]|head|hr|i|img|li|listing|menu|meta|nobr|ol|p|pre|ruby|s|small|span|strong|strike|sub|sup|table|tt|u|ul|var)$/;
const wrap = id => {
  let rec = records[id],
    node = rec?.ref?.deref();
  if (node || !rec) return node ?? null;
  const chain = [];
  for (; rec && !(node = rec.ref?.deref()); rec = rec.up) chain.push(rec);
  for (let i = chain.length; i--;) {
    const { id, tag, attrs } = chain[i],
      above = node,
      svg =
        tag === 'svg' ||
        (above instanceof SVGElement
          ? !integration.test(above.localName)
          : !!above?._svg &&
            !breakout.test(tag) &&
            !(tag === 'font' && (attrs.has('color') || attrs.has('face') || attrs.has('size'))));
    const Type =
      tag === '#document'
        ? Document
        : tag === '#fragment'
          ? DocumentFragment
          : tag === '#text'
            ? Text
            : tag === '#comment'
              ? Comment
              : tag === '#doctype'
                ? DocumentType
                : svg
                  ? (svgTypes.get(tag) ?? SVGElement)
                  : (htmlTypes.get(tag) ?? (tag.includes('-') ? HTMLElement : HTMLUnknownElement));
    node = new Type(id, tag);
    // The HTML parser puts the xlink, xml and xmlns attributes of foreign elements in their namespaces.
    if (svg && attrs?.size)
      for (const key of attrs.keys()) {
        const space = foreignSpaces[key.slice(0, key.indexOf(':') + 1) || key];
        if (space) (node._spaces ??= new Map()).set(key, space);
      }
    if (above) hold(above, node);
  }
  return node;
};
const foreignSpaces = {
  __proto__: null,
  'xlink:': 'http://www.w3.org/1999/xlink',
  'xml:': 'http://www.w3.org/XML/1998/namespace',
  'xmlns:': 'http://www.w3.org/2000/xmlns/',
  xmlns: 'http://www.w3.org/2000/xmlns/'
};
let sweepAt = 0,
  cursor = 0,
  canary = new WeakRef({});
internal.__omappDomSweep = (force = false) => {
  scheduled = false;
  flush();
  if (force && !size && codes.length > 1024) codes = new Int32Array(1024);
  // Release removed, unwrapped trees next turn so row churn cannot fill the arena between sweeps.
  const collected = !canary.deref(),
    timed = force || collected || performance.now() >= sweepAt,
    dead = [];
  if (!timed && !detached) return;
  const loose = detached;
  detached = false;
  if (collected) canary = new WeakRef({});
  if (timed) {
    sweepAt = performance.now() + 250;
    // A collected observer that the page never disconnected must not keep DOM changes on the observed path.
    for (const ref of observers) if (!ref.deref()) observers.delete(ref);
    for (const [rec, set] of anchors) {
      for (const ref of set) if (!ref.deref()) set.delete(ref);
      if (!set.size) anchors.delete(rec);
    }
    // Like Chrome, a CSS animation ends when its element leaves the document, so the cache lets it go.
    for (const [serial, animation] of cssAnimations) {
      const node = cssData.get(animation).node;
      let rec = records[node];
      while (rec && rec !== records[0]) rec = rec.up ?? rec.host;
      if (rec || transitionNodes.has(node)) continue;
      cssSettle(animation, false);
      cssAnimations.delete(serial);
    }
  }
  if (force || collected) cursor = 0;
  for (let budget = force || collected ? wrapped.length : timed ? 4096 : 0; budget-- && wrapped.length;) {
    if (cursor >= wrapped.length) cursor = 0;
    const rec = wrapped[cursor];
    if (rec.ref?.deref()) {
      cursor++;
      continue;
    }
    dead.push(rec.id);
    rec.ref = null;
    wrapped[cursor] = wrapped[wrapped.length - 1];
    wrapped.pop();
  }
  if (!dead.length && !registered.length && !changed && !loose) return;
  changed = false;
  for (const id of call('dom.release', dead, registered.splice(0))[1]) {
    const rec = records[id];
    if (!rec) continue;
    records[id] = undefined;
    openDetails.delete(rec);
    if (namedOut && namedTags.has(rec.tag) && !namedIn.has(rec) && recNames(rec).length) namedOut--;
    const name = rec.attrs?.get('id');
    if (name) idDrop(name, rec);
  }
};
