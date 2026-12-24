const attrName = (element, name) =>
  element.namespaceURI === XHTML && !inXML(element) ? asciiLower(String(name)) : String(name);
// The qualified name of the attribute with this namespace and local name, or null.
const nsKey = (element, namespace, local) => {
  namespace ||= null;
  local = String(local);
  const attrs = element._m.attrs,
    spaces = element._spaces;
  if (!spaces) return namespace === null && attrs.has(local) ? local : null;
  for (const key of attrs.keys())
    if (
      (spaces.get(key) ?? null) === namespace &&
      (namespace === null ? key : key.slice(key.indexOf(':') + 1)) === local
    )
      return key;
  return null;
};
class DOMStringMap {}
// The data- attribute of a dataset name, as the HTML standard lists them: no namespace and no upper case.
const dataKey = (element, name) => {
  if (typeof name !== 'string' || /-[a-z]/.test(name)) return null;
  const key = 'data-' + name.replace(/[A-Z]/g, c => '-' + c.toLowerCase());
  return element._m.attrs.has(key) && !element._spaces?.get(key) ? key : null;
};
const datasetOwners = new WeakMap(),
  datasetSet = (element, name, value) => {
    if (/-[a-z]/.test(name)) throw new DOMException(`'${name}' is not a valid dataset name`, 'SyntaxError');
    element.setAttribute('data-' + name.replace(/[A-Z]/g, c => '-' + c.toLowerCase()), value);
    return true;
  },
  datasetHandler = {
    get: (target, name, receiver) => {
      const key = dataKey(datasetOwners.get(target), name);
      return key === null ? Reflect.get(target, name, receiver) : datasetOwners.get(target)._m.attrs.get(key);
    },
    set: (target, name, value, receiver) =>
      typeof name === 'string' ? datasetSet(datasetOwners.get(target), name, value) : Reflect.set(target, name, value, receiver),
    has: (target, name) => dataKey(datasetOwners.get(target), name) !== null || Reflect.has(target, name),
    deleteProperty: (target, name) => {
      const key = dataKey(datasetOwners.get(target), name);
      if (key === null) return Reflect.deleteProperty(target, name);
      datasetOwners.get(target).removeAttribute(key);
      return true;
    },
    defineProperty: (target, name, desc) =>
      typeof name !== 'string'
        ? Reflect.defineProperty(target, name, desc)
        : !('get' in desc || 'set' in desc) && datasetSet(datasetOwners.get(target), name, desc.value),
    ownKeys: target => {
      const element = datasetOwners.get(target);
      return [
        ...element
          .getAttributeNames()
          .filter(key => key.startsWith('data-') && !element._spaces?.get(key) && !/[A-Z]/.test(key))
          .map(key => key.slice(5).replace(/-([a-z])/g, (_, c) => c.toUpperCase())),
        ...Reflect.ownKeys(target)
      ];
    },
    getOwnPropertyDescriptor: (target, name) => {
      const key = dataKey(datasetOwners.get(target), name);
      return key === null
        ? Reflect.getOwnPropertyDescriptor(target, name)
        : { value: datasetOwners.get(target)._m.attrs.get(key), writable: true, enumerable: true, configurable: true };
    }
  };
class Element extends Node {
  constructor(id, tag) {
    const custom = id === undefined;
    if (custom) {
      if (constructing?.node) {
        const node = constructing.node;
        constructing = null;
        Object.setPrototypeOf(node, new.target.prototype);
        return node;
      }
      tag = constructing?.tag ?? defined.get(new.target)?.local;
      if (!tag) throw new TypeError('Illegal element constructor');
      id = create(tag);
      constructing = null;
    }
    super(id, tag);
    this.tagName = this.nodeName;
    this.localName = tag;
    this.namespaceURI = XHTML;
    if (custom) {
      const definition = defined.get(new.target);
      if (definition && definition.local !== definition.name) this._m.is = isValues = definition.name;
      flag(this, 64, true);
      if (new.target.formAssociated) {
        faces++;
        this._face = true;
        flag(this, 512, true);
      }
    }
  }
  get attributes() {
    if (!this._attributeMap) {
      const map = Object.create(NamedNodeMap.prototype);
      map[owner] = this;
      this._attributeMap = new Proxy(map, attributeMap);
    }
    return this._attributeMap;
  }
  getAttributeNames() {
    return [...this._m.attrs.keys()];
  }
  hasAttributes() {
    return this._m.attrs.size > 0;
  }
  get nextElementSibling() {
    let n = this.nextSibling;
    while (n && n.nodeType !== 1) n = n.nextSibling;
    return n;
  }
  get previousElementSibling() {
    let n = this.previousSibling;
    while (n && n.nodeType !== 1) n = n.previousSibling;
    return n;
  }
  get id() {
    return this.getAttribute('id') ?? '';
  }
  set id(value) {
    this.setAttribute('id', value);
  }
  get className() {
    return this.getAttribute('class') ?? '';
  }
  set className(value) {
    this.setAttribute('class', value);
  }
  get classList() {
    return (this._classList ??= new DOMTokenList(this, 'class'));
  }
  set classList(value) {
    this.classList.value = value;
  }
  get part() {
    return (this._part ??= new DOMTokenList(this, 'part'));
  }
  set part(value) {
    this.part.value = value;
  }
  get dataset() {
    if (this._dataset) return this._dataset;
    if (!/^http:\/\/www\.w3\.org\/(1999\/xhtml|2000\/svg|1998\/Math\/MathML)$/.test(this.namespaceURI)) return undefined;
    const target = Object.create(DOMStringMap.prototype);
    datasetOwners.set(target, this);
    return (this._dataset = new Proxy(target, datasetHandler));
  }
  getAttribute(name) {
    return this._m.attrs.get(attrName(this, name)) ?? null;
  }
  getAttributeNS(namespace, name) {
    const key = nsKey(this, namespace, name);
    return key === null ? null : this._m.attrs.get(key);
  }
  hasAttribute(name) {
    return this._m.attrs.has(attrName(this, name));
  }
  hasAttributeNS(namespace, name) {
    return nsKey(this, namespace, name) !== null;
  }
  setAttribute(name, value) {
    if (arguments.length < 2) throw new TypeError('setAttribute() needs a name and a value');
    name = attrName(this, name);
    if (!this._m.attrs.has(name)) badAttr(name);
    this._setAttr(name, value);
  }
  setAttributeNS(namespace, name, value) {
    const [space, , local] = qualify(namespace, name, false),
      key = nsKey(this, space, local) ?? String(name);
    if (space === null) this._spaces?.delete(key);
    else (this._spaces ??= new Map()).set(key, space);
    this._setAttr(key, value);
  }
  // Sets the attribute with this qualified name, which the caller checked.
  _setAttr(name, value) {
    value = String(value);
    const attrs = this._m.attrs,
      oldValue = attrs.get(name) ?? null;
    if (value !== oldValue) op(4, this._id, name, value);
    (attrs === noAttrs ? (this._m.attrs = new Attrs()) : attrs).set(name, value);
    if (name === 'id' && value !== oldValue) {
      if (oldValue !== null) idDrop(oldValue, this._m);
      idAdd(value, this._m);
    }
    if (observers.size) attrChange(this, name, oldValue);
    if (definitions.size) attributeReaction(this, name, oldValue, value);
    if (value !== oldValue) attributeChanged(this, name, oldValue, value);
  }
  removeAttribute(name) {
    this._removeAttr(attrName(this, name));
  }
  _removeAttr(name) {
    const attrs = this._m.attrs,
      oldValue = attrs.get(name) ?? null;
    if (oldValue === null) return;
    attrs.delete(name);
    op(5, this._id, name);
    const attr = this._attrs?.get(name);
    if (attr) {
      attr._value = oldValue;
      attr._owner = this.ownerDocument;
      attr.ownerElement = null;
      this._attrs.delete(name);
    }
    if (name === 'id') idDrop(oldValue, this._m);
    if (observers.size) attrChange(this, name, oldValue);
    this._spaces?.delete(name);
    if (definitions.size) attributeReaction(this, name, oldValue, null);
    attributeChanged(this, name, oldValue, null);
  }
  removeAttributeNS(namespace, name) {
    const key = nsKey(this, namespace, name);
    if (key !== null) this._removeAttr(key);
  }
  toggleAttribute(name, force) {
    const present = this.hasAttribute(name);
    if (!present) badAttr(attrName(this, name));
    const wanted = force === undefined ? !present : !!force;
    if (wanted !== present) {
      if (wanted) this.setAttribute(name, '');
      else this.removeAttribute(name);
    }
    return wanted;
  }
  getAttributeNode(name) {
    name = attrName(this, name);
    return this._m.attrs.has(name) ? attrNode(this, name) : null;
  }
  getAttributeNodeNS(namespace, name) {
    const key = nsKey(this, namespace, name);
    return key === null ? null : attrNode(this, key);
  }
  setAttributeNode(attr) {
    if (!(attr instanceof Attr)) throw new TypeError('Expected an Attr');
    if (attr.ownerElement === this) return attr;
    if (attr.ownerElement)
      throw new DOMException('The attribute is on another element', 'InUseAttributeError');
    const namespace = attr.namespaceURI,
      key = nsKey(this, namespace, attr.localName),
      old = key === null ? null : attrNode(this, key);
    if (old) {
      old._value = this._m.attrs.get(key);
      old._owner = this.ownerDocument;
      old.ownerElement = null;
      this._attrs.delete(key);
      if (key !== attr.name) this._removeAttr(key);
    }
    if (namespace === null) this._spaces?.delete(attr.name);
    else (this._spaces ??= new Map()).set(attr.name, namespace);
    const value = attr.value;
    attr.ownerElement = this;
    (this._attrs ??= new Map()).set(attr.name, attr);
    this._setAttr(attr.name, value);
    return old;
  }
  setAttributeNodeNS(attr) {
    return this.setAttributeNode(attr);
  }
  removeAttributeNode(attr) {
    if (!(attr instanceof Attr) || attr.ownerElement !== this || !this._m.attrs.has(attr.name))
      throw new DOMException('The attribute is not on this element', 'NotFoundError');
    this._removeAttr(attr.name);
    return attr;
  }
  get style() {
    if (this._style) return this._style;
    // The parsed list is shared, not copied, so declaration code must never change its entries.
    // A write that only replaces or adds one name in no shorthand, as `setProperty` does, changes one piece of the last text.
    let text = null,
      list = [],
      keys = null;
    const write = next => {
      let at = -1,
        same = !!keys && !!shorthandsOf && (next.length === list.length || next.length === list.length + 1);
      for (let i = 0; same && i < list.length; i++)
        if (next[i] !== list[i]) {
          same = at < 0 && next.length === list.length && next[i][0] === list[i][0];
          at = i;
        }
      if (same && next.length > list.length) at = list.length;
      if (same && at >= 0 && !shorthandsOf.has(next[at][0])) {
        const [name, value, priority] = next[at],
          piece = written(name, value) + ': ' + value + (priority ? ' !important' : '') + ';',
          j = at < list.length ? keys.indexOf(name) : -1;
        if (j >= 0) keys[j + 1] = piece;
        else keys.push(name, piece);
        text = '';
        for (let k = 1; k < keys.length; k += 2) text += (k > 1 ? ' ' : '') + keys[k];
      } else if (!same || at >= 0) text = declarationText(next, (keys = []));
      list = next;
      this.setAttribute('style', text);
    };
    return (this._style = declaration({
      read: () => {
        const now = this.getAttribute('style') ?? '';
        if (now !== text) {
          text = now;
          list = declare(now);
          keys = null;
        }
        return list;
      },
      write
    }));
  }
  set style(value) {
    this.style.cssText = value;
  }
  get innerHTML() {
    return inXML(this)
      ? this._m.kids
          .map(of)
          .map(kid => new XMLSerializer().serializeToString(kid))
          .join('')
      : serialize(this._m, true) || own(this._m);
  }
  set innerHTML(value) {
    setHTML(this, value);
  }
  get outerHTML() {
    return inXML(this) ? new XMLSerializer().serializeToString(this) : serialize(this._m);
  }
  set outerHTML(value) {
    const parent = this.parentNode;
    if (!parent) return;
    if (parent.nodeType === 9)
      throw new DOMException('Cannot replace the document element', 'NoModificationAllowedError');
    reactionDepth++;
    try {
      this.replaceWith(parseFragment(value, parent.nodeType === 1 ? parent : null));
    } finally {
      leave();
    }
  }
  get innerText() {
    return call('dom.skipped', this._id, false) > 0
      ? ''
      : slot(this) < 0
        ? this.textContent
        : (call('dom.innerText', this._id) ?? this.textContent);
  }
  set innerText(value) {
    const parts = (value === null ? '' : String(value)).split(/\r\n|\r|\n/);
    // As in the standard, one record has the removed and the added nodes.
    replaceAll(this, removed => {
      release(this);
      detach(this._m);
      op(1, this._id, '');
      removed();
      quiet++;
      try {
        parts.forEach((part, index) => {
          if (index) this.append(docView.createElement('br'));
          if (part) this.append(part);
        });
      } finally {
        quiet--;
      }
    });
  }
  matches(selector) {
    if (!arguments.length) throw new TypeError('matches() needs a selector');
    return selectors('dom.matches', this._id, selector);
  }
  closest(selector) {
    if (!arguments.length) throw new TypeError('closest() needs a selector');
    return wrap(selectors('dom.closest', this._id, selector));
  }
  checkVisibility(options = {}) {
    // Like Chrome, the contents that a `content-visibility: auto` box skips count as visible unless the options ask.
    const skipped = call('dom.skipped', this._id, false);
    if (skipped > 0 ? skipped === 2 || options?.contentVisibilityAuto : slot(this) < 0) return false;
    if (
      (options?.checkVisibilityCSS || options?.visibilityProperty) &&
      getComputedStyle(this).visibility !== 'visible'
    )
      return false;
    if (options?.checkOpacity || options?.opacityProperty)
      for (let node = this; node; node = node.parentElement)
        if (getComputedStyle(node).opacity === '0') return false;
    return true;
  }
  getBoundingClientRect() {
    const i = slot(this),
      m = geometry;
    return i < 0 ? new DOMRect() : new DOMRect(m[i], m[i + 1], m[i + 2], m[i + 3]);
  }
  getClientRects() {
    if (slot(this) < 0) return listOf(DOMRectList, []);
    const parts = moves[3] && call('dom.fragments', this._id);
    return listOf(
      DOMRectList,
      parts ? parts.map(part => new DOMRect(...part)) : [this.getBoundingClientRect()]
    );
  }
  get clientWidth() {
    return rootElement(this) ? Math.round(viewSize()[0]) : Math.round(client(this)[2] / zoomOf(this));
  }
  get clientHeight() {
    return rootElement(this) ? Math.round(viewSize()[1]) : Math.round(client(this)[3] / zoomOf(this));
  }
  get clientLeft() {
    return Math.round(client(this)[0] / zoomOf(this));
  }
  get clientTop() {
    return Math.round(client(this)[1] / zoomOf(this));
  }
  get scrollTop() {
    return unzoom(this, scrollOf(this, 5));
  }
  set scrollTop(value) {
    scrollTo(this, null, Number(value));
  }
  get scrollLeft() {
    return unzoom(this, scrollOf(this, 4));
  }
  set scrollLeft(value) {
    scrollTo(this, Number(value), null);
  }
  get scrollWidth() {
    return extent(this, 0);
  }
  get scrollHeight() {
    return extent(this, 1);
  }
  scrollTo(left, top) {
    let behavior = null;
    if (typeof left === 'object') ({ left, top, behavior = null } = left ?? {});
    scrollTo(this, left ?? null, top ?? null, behavior);
  }
  scroll(left, top) {
    this.scrollTo(left, top);
  }
  scrollBy(left, top) {
    let behavior = null;
    if (typeof left === 'object') ({ left, top, behavior = null } = left ?? {});
    scrollTo(
      this,
      this.scrollLeft + (Number(left) || 0),
      this.scrollTop + (Number(top) || 0),
      behavior,
      'by'
    );
  }
  scrollIntoView(options = {}) {
    if (!this.isConnected) return;
    if (typeof options === 'boolean') options = { block: options ? 'start' : 'end' };
    const target = this.getBoundingClientRect(),
      own = getComputedStyle(this),
      zoom = zoomOf(this),
      margin = side => (parseFloat(own['scrollMargin' + side]) || 0) * zoom;
    let left = target.left - margin('Left'),
      top = target.top - margin('Top');
    const width = target.width + margin('Left') + margin('Right'),
      height = target.height + margin('Top') + margin('Bottom');
    for (
      let child = this, p = this.assignedSlot ?? this.parentElement ?? real(this.getRootNode()).host;
      p;
      child = p, p = p.assignedSlot ?? p.parentElement ?? real(p.getRootNode()).host
    ) {
      if (
        p.localName === 'fieldset' &&
        child.localName === 'legend' &&
        [...p.children].find(kid => {
          const s = kid.localName === 'legend' && getComputedStyle(kid);
          return s && s.display !== 'none' && s.float === 'none' && !/^(absolute|fixed)$/.test(s.position);
        }) === child
      )
        continue;
      const root = p === docView.documentElement;
      // A zero-range box can stop a nearest-container search, but cannot move the target. The range of a box that
      // the layout did not place is not known.
      if (!root && options.container !== 'nearest' && marks?.[p._id] & 1 && !overflows(p._id)) continue;
      const style = getComputedStyle(p),
        z = zoomOf(p),
        bounds = root ? new DOMRect() : p.getBoundingClientRect(),
        [viewWidth, viewHeight] = root ? viewSize() : [],
        to = [null, null];
      let scrollable = false;
      const padding = (side, extent) => {
        const value = style['scrollPadding' + side];
        return value.endsWith('%') ? (parseFloat(value) / 100) * extent : (parseFloat(value) || 0) * z;
      };
      for (const [axis, align, start, size, edge, client, near, far] of [
        [
          'Y',
          options.block ?? 'start',
          top,
          height,
          root ? 0 : bounds.top + p.clientTop * z,
          root ? viewHeight : p.clientHeight * z,
          'Top',
          'Bottom'
        ],
        // `start` and `end` are logical, so in a right-to-left box `end` is its left side.
        [
          'X',
          style.direction === 'rtl'
            ? ({ start: 'end', end: 'start' }[options.inline] ?? options.inline ?? 'nearest')
            : (options.inline ?? 'nearest'),
          left,
          width,
          root ? 0 : bounds.left + p.clientLeft * z,
          root ? viewWidth : p.clientWidth * z,
          'Left',
          'Right'
        ]
      ]) {
        // The root always scrolls the page, as the viewport.
        if (!root && !['auto', 'scroll', 'hidden'].includes(style['overflow' + axis] || style.overflow))
          continue;
        scrollable = true;
        const inset = padding(near, client),
          extent = client - inset - padding(far, client);
        const before = start - edge - inset,
          after = start + size - edge - inset - extent;
        let delta = align === 'center' ? (before + after) / 2 : align === 'end' ? after : before;
        // `focus()` centers a box that is out of view and moves a box that is partly in view to the nearest edge, as Chrome does.
        if (align === 'if-needed' && (before + size <= 0 || after - size >= 0)) delta = (before + after) / 2;
        else if (align === 'nearest' || align === 'if-needed')
          delta =
            before < 0 && after > 0
              ? 0
              : before < 0
                ? size <= extent
                  ? before
                  : after
                : after > 0
                  ? size <= extent
                    ? after
                    : before
                  : 0;
        if (delta) to[axis === 'Y' ? 1 : 0] = (axis === 'Y' ? p.scrollTop : p.scrollLeft) * z + delta;
      }
      // Like Chrome, a box that does not move can still snap to another area, like one with the focus.
      if (scrollable) {
        const previous = [p.scrollLeft * z, p.scrollTop * z],
          next = call('dom.scroll', p._id, to[0], to[1], options.behavior ?? null, 'into');
        if (next) {
          left -= next[0] - previous[0];
          top -= next[1] - previous[1];
        }
      }
      if (scrollable && options.container === 'nearest') break;
    }
  }
  focus(options) {
    // A host that delegates focus keeps a focus inside it, else gives it to its first focusable element.
    if (this._shadow?.delegatesFocus) {
      for (let node = active; node; node = node.parentNode ?? node.host) if (node === this) return;
      return focusDelegate(this)?.focus(options);
    }
    // Like Chrome, a label that can't take the focus gives it to its control.
    if (this.localName === 'label' && !focusable(this)) return labelControl(this)?.focus(options);
    if (active === this || !focusable(this)) return;
    finishComposition();
    const previous = active;
    // As in Chrome, no element has focus during `blur` and `focusout`, and a listener that moves the focus wins.
    if (previous && windowFocused) {
      active = null;
      call('dom.focus', []);
      commit(previous);
      dispatch(previous, new FocusEvent('blur', { view: window, composed: true, relatedTarget: this }));
      dispatch(
        previous,
        new FocusEvent('focusout', { view: window, bubbles: true, composed: true, relatedTarget: this })
      );
      if (active || !this.isConnected) return syncTyping();
    }
    active = this;
    internal.__omappNavigationFocus();
    syncTyping();
    navStart = [this];
    call(
      'dom.focus',
      path(this).map(node => node._id),
      (ring = options?.focusVisible ?? showsRing(this)),
      !windowFocused
    );
    if (editable(this))
      call('dom.selection', this._id, this._start ?? 0, this._end ?? 0, false, this._direction === 'backward');
    if (!options?.preventScroll) this.scrollIntoView({ block: 'if-needed', inline: 'if-needed' });
    // Like Chrome, an editing host that gets focus without the selection in it gets a caret at its start.
    if (this.isContentEditable && !this.contains(selection.anchorNode))
      selection.collapse(docView.createTreeWalker(this, 4).nextNode() ?? this, 0);
    else if (this.isContentEditable && selection.isCollapsed) selection._send();
    // Defer focus events while the window lacks focus. On window focus, emit them for the current element.
    if (!windowFocused) return;
    if (active === this) {
      dispatch(this, new FocusEvent('focus', { view: window, composed: true, relatedTarget: previous }));
      dispatch(
        this,
        new FocusEvent('focusin', { view: window, bubbles: true, composed: true, relatedTarget: previous })
      );
    }
  }
  blur() {
    if (active !== this) return;
    internal.__omappNavigationFocus();
    finishComposition();
    active = null;
    syncTyping();
    call('dom.focus', []);
    if (!windowFocused) return;
    commit(this);
    dispatch(this, new FocusEvent('blur', { view: window, composed: true }));
    dispatch(this, new FocusEvent('focusout', { view: window, bubbles: true, composed: true }));
  }
  click() {
    if (disabled(this) || this._clicking) return;
    this._clicking = true;
    try {
      fireClick(this);
    } finally {
      this._clicking = false;
    }
  }
  get contentEditable() {
    const value = this.getAttribute('contenteditable')?.toLowerCase();
    return value === ''
      ? 'true'
      : value === 'true' || value === 'false' || value === 'plaintext-only'
        ? value
        : 'inherit';
  }
  set contentEditable(value) {
    value = String(value).toLowerCase();
    if (value === 'inherit') this.removeAttribute('contenteditable');
    else if (value === 'true' || value === 'false' || value === 'plaintext-only')
      this.setAttribute('contenteditable', value);
    else throw new DOMException(`'${value}' is not a valid contentEditable value`, 'SyntaxError');
  }
  get isContentEditable() {
    const value = this.contentEditable;
    return (
      value === 'true' ||
      value === 'plaintext-only' ||
      (value === 'inherit' && !!this.parentElement?.isContentEditable)
    );
  }
  get tabIndex() {
    const value = int(this.getAttribute('tabindex')),
      tag = this.localName;
    return !(value >= -2147483648 && value <= 2147483647)
      ? /^(input|textarea|button|select|iframe|object|video|audio|terminal)$/.test(tag) ||
        ((tag === 'a' || tag === 'area') && (this.namespaceURI === XHTML || this.hasAttribute('href'))) ||
        (tag === 'summary' && activation(this))
        ? 0
        : -1
      : value;
  }
  set tabIndex(value) {
    this.setAttribute('tabindex', Number(value) | 0);
  }
  attachShadow(options) {
    if (this._shadow) throw new DOMException('Shadow root already exists', 'NotSupportedError');
    if (!['open', 'closed'].includes(options.mode)) throw new TypeError('Invalid shadow mode');
    if (
      (this.namespaceURI !== XHTML ||
        !/^(article|aside|blockquote|body|div|footer|h[1-6]|header|main|nav|p|section|span|[a-z][a-z0-9._]*-[a-z0-9._-]*)$/.test(
          this.localName
        )) &&
      !(this instanceof HTMLWebViewElement)
    )
      throw new DOMException(`<${this.localName}> cannot have a shadow root`, 'NotSupportedError');
    const root = docView.createDocumentFragment();
    shadows++;
    Object.setPrototypeOf(root, ShadowRoot.prototype);
    root.host = this;
    root.mode = options.mode;
    root.delegatesFocus = !!options.delegatesFocus;
    root.slotAssignment = options.slotAssignment === 'manual' ? 'manual' : 'named';
    root.clonable = !!options.clonable;
    root.serializable = !!options.serializable;
    const owner = this.ownerDocument;
    if (owner !== document) root._owner = owner;
    this._shadow = root;
    root._m.host = this._m;
    this._m.shadow = root._m;
    op(6, this._id, root._id);
    return root;
  }
  get shadowRoot() {
    return this._shadow?.mode === 'open' ? this._shadow : null;
  }
  // Only the mouse, pointer 1, can be active. With no button down it captures nothing.
  // The mouse (id 1) is always active, and a pen (id 2) while it presses.
  setPointerCapture(id) {
    if (id !== 1 && id !== press?.id) throw new DOMException('Pointer is not active', 'NotFoundError');
    if (!this.isConnected) throw new DOMException('The element is not connected', 'InvalidStateError');
    if (press?.id === id) pointerCapture = this;
  }
  hasPointerCapture(id) {
    return id === press?.id && pointerCapture === this;
  }
  releasePointerCapture(id) {
    if (id === press?.id && pointerCapture === this) pointerCapture = null;
  }
  insertAdjacentElement(position, node) {
    if (!(node instanceof Element)) throw new TypeError('Expected an Element');
    return adjacent(this, position, node);
  }
  insertAdjacentText(position, text) {
    adjacent(this, position, docView.createTextNode(String(text)));
  }
  webkitMatchesSelector() {
    return this.matches(...arguments);
  }
  attachInternals() {
    if (this._internals || !definitions.has(this.localName) || this._m.is)
      throw new DOMException('Only custom elements can attach internals once', 'NotSupportedError');
    return (this._internals = new ElementInternals(this));
  }
  getHTML(options) {
    return inXML(this)
      ? this.innerHTML
      : serialize(this._m, true, shadowFilter(options)) + (this._m.kids.length ? '' : own(this._m));
  }
  setHTMLUnsafe(html) {
    this.innerHTML = html;
    attachDeclarative();
  }
  get outerText() {
    return this.innerText;
  }
  set outerText(value) {
    const parent = this.parentNode;
    if (!parent) throw new DOMException('The element has no parent', 'NoModificationAllowedError');
    const previous = this.previousSibling,
      next = this.nextSibling,
      parts = (value === null ? '' : String(value)).split(/\r\n|\r|\n/);
    // As the standard says, an empty value leaves an empty text node, and the text merges with the text around it.
    this.replaceWith(
      ...(parts.length === 1 && !parts[0]
        ? [docView.createTextNode('')]
        : parts.flatMap((part, index) => (index ? [docView.createElement('br'), part] : [part])).filter(part => part !== ''))
    );
    const merge = node => {
      const after = node?.nextSibling;
      if (node?.nodeType !== 3 || after?.nodeType !== 3) return;
      node.appendData(after.data);
      after.remove();
    };
    const last = next ? next.previousSibling : parent.lastChild;
    merge(last);
    if (previous?.parentNode === parent) merge(previous);
  }
  insertAdjacentHTML(position, source) {
    const outside = /^(beforebegin|afterend)$/i.test(position),
      context = outside ? this.parentNode : this;
    if (outside && (!context || context.nodeType === 9))
      throw new DOMException('The element has no parent', 'NoModificationAllowedError');
    adjacent(
      this,
      position,
      parseFragment(
        source,
        context.nodeType === 1 && !(context.localName === 'html' && context.namespaceURI === XHTML)
          ? context
          : null
      )
    );
  }
}
Element.prototype.prefix = null;
for (const [Type, names] of [
  [Node, ['insertBefore', 'removeChild', 'replaceChild', 'cloneNode']],
  [Element, ['setAttribute', 'removeAttribute', 'insertAdjacentHTML']]
])
  for (const name of names) {
    const fn = Type.prototype[name];
    Type.prototype[name] = {
      [name]() {
        reactionDepth++;
        try {
          return fn.apply(this, arguments);
        } finally {
          leave();
        }
      }
    }[name];
    Object.defineProperty(Type.prototype[name], 'length', { value: fn.length });
  }
const adjacent = (element, position, node) => {
  position = String(position).toLowerCase();
  if (position === 'beforebegin' || position === 'afterend') {
    if (!element.parentNode) return null;
    if (position === 'beforebegin') element.before(node);
    else element.after(node);
  } else if (position === 'afterbegin') element.prepend(node);
  else if (position === 'beforeend') element.append(node);
  else throw new DOMException('Invalid insertion position', 'SyntaxError');
  return node;
};
// The ChildNode methods are unscopable, as the DOM standard says.
for (const Type of [Element, CharacterData, DocumentType])
  Type.prototype[Symbol.unscopables] = {
    __proto__: null,
    after: true,
    before: true,
    remove: true,
    replaceWith: true,
    ...(Type === Element && { append: true, prepend: true, replaceChildren: true })
  };
for (const name of ['nextElementSibling', 'previousElementSibling'])
  Object.defineProperty(
    CharacterData.prototype,
    name,
    Object.getOwnPropertyDescriptor(Element.prototype, name)
  );
const attrChange = (element, name, oldValue) => {
  const namespace = element._spaces?.get(name) ?? null;
  change({
    type: 'attributes',
    target: element,
    attributeName: namespace === null ? name : name.slice(name.indexOf(':') + 1),
    attributeNamespace: namespace,
    oldValue
  });
};
const attributeReaction = (node, name, oldValue, value) => {
  const Type = definitionOf(node._m);
  if (Type && node instanceof Type && !node._failed && defined.get(Type).observed.has(name))
    enqueue(node, ['attributeChangedCallback', name, oldValue, value]);
};
class HTMLElement extends Element {
  get offsetWidth() {
    const i = slot(this);
    return i < 0 ? 0 : Math.round((marks[this._id] & 128 ? client(this)[8] : geometry[i + 2]) / zoomOf(this));
  }
  get offsetHeight() {
    const i = slot(this);
    return i < 0 ? 0 : Math.round((marks[this._id] & 128 ? client(this)[9] : geometry[i + 3]) / zoomOf(this));
  }
  get offsetParent() {
    if (this.localName === 'body' || rootElement(this) || slot(this) < 0) return null;
    call('dom.layout', false, true);
    layout();
    if (marks[this._id] & 32) return null;
    const positioned = marks[this._id] & 8;
    for (let node = this.parentElement; node; node = node.parentElement)
      if (
        marks[node._id] & 8 ||
        node.localName === 'body' ||
        (!positioned && /^(td|th|table)$/.test(node.localName))
      )
        return node;
    return null;
  }
  get offsetLeft() {
    return offset(this, 0);
  }
  get offsetTop() {
    return offset(this, 1);
  }
}
// As in the standard, only HTML elements have `innerText` and `outerText`.
for (const name of ['innerText', 'outerText']) {
  Object.defineProperty(HTMLElement.prototype, name, Object.getOwnPropertyDescriptor(Element.prototype, name));
  delete Element.prototype[name];
}
class SVGAnimatedString {
  constructor(element) {
    this._element = element;
  }
  get baseVal() {
    return this._element.getAttribute('class') ?? '';
  }
  set baseVal(value) {
    this._element.setAttribute('class', value);
  }
  get animVal() {
    return this.baseVal;
  }
}
class SVGElement extends Element {
  constructor(id, tag) {
    super(id, tag);
    this.namespaceURI = SVG;
    this._nodeName = this.tagName = tag;
  }
  get className() {
    return (this._className ??= new SVGAnimatedString(this));
  }
  get ownerSVGElement() {
    for (let node = this.parentElement; node; node = node.parentElement)
      if (node instanceof SVGSVGElement) return node;
    return null;
  }
  get viewportElement() {
    return this.ownerSVGElement;
  }
}
class SVGGraphicsElement extends SVGElement {
  getBBox() {
    layout();
    const [x, y, width, height] = call('dom.svgBox', this._id);
    return new DOMRect(x, y, width, height);
  }
}
// The shape of an element as path data, in its user space, starting where Chrome starts it.
const pathData = element => {
  const tag = element.localName,
    n = name => parseFloat(element.getAttribute(name)) || 0;
  if (tag === 'path') return element.getAttribute('d') ?? '';
  if (tag === 'line') return `M${n('x1')} ${n('y1')}L${n('x2')} ${n('y2')}`;
  if (tag === 'polyline' || tag === 'polygon') {
    const values = (element.getAttribute('points') ?? '').trim().split(/[\s,]+/).map(Number);
    let d = '';
    for (let i = 0; i + 1 < values.length && Number.isFinite(values[i] + values[i + 1]); i += 2)
      d += (i ? 'L' : 'M') + values[i] + ' ' + values[i + 1];
    return d && tag === 'polygon' ? d + 'Z' : d;
  }
  if (tag === 'circle' || tag === 'ellipse') {
    const [cx, cy, rx, ry] = [n('cx'), n('cy'), n(tag === 'circle' ? 'r' : 'rx'), n(tag === 'circle' ? 'r' : 'ry')];
    if (rx <= 0 || ry <= 0) return '';
    const arc = `A${rx} ${ry} 0 0 1 `;
    return `M${cx + rx} ${cy}${arc}${cx - rx} ${cy}${arc}${cx + rx} ${cy}Z`;
  }
  const [x, y, w, h] = [n('x'), n('y'), n('width'), n('height')];
  if (w <= 0 || h <= 0) return '';
  let rx = element.hasAttribute('rx') ? n('rx') : n('ry'),
    ry = element.hasAttribute('ry') ? n('ry') : rx;
  rx = Math.min(Math.max(rx, 0), w / 2);
  ry = Math.min(Math.max(ry, 0), h / 2);
  if (!rx || !ry) return `M${x} ${y}H${x + w}V${y + h}H${x}Z`;
  const arc = `A${rx} ${ry} 0 0 1 `;
  return (
    `M${x + rx} ${y}H${x + w - rx}${arc}${x + w} ${y + ry}V${y + h - ry}${arc}${x + w - rx} ${y + h}` +
    `H${x + rx}${arc}${x} ${y + h - ry}V${y + ry}${arc}${x + rx} ${y}Z`
  );
};
class SVGGeometryElement extends SVGGraphicsElement {
  getTotalLength() {
    return call('dom.svgPath', pathData(this), 'length');
  }
  getPointAtLength(length) {
    const at = call('dom.svgPath', pathData(this), 'point', Number(length));
    if (!at) throw new DOMException("The element's path is empty.", 'InvalidStateError');
    return new DOMPoint(at[0], at[1]);
  }
  isPointInFill(point) {
    return call('dom.svgPath', pathData(this), 'fill', +point?.x || 0, +point?.y || 0, getComputedStyle(this).fillRule === 'evenodd');
  }
  isPointInStroke(point) {
    const style = getComputedStyle(this);
    return call(
      'dom.svgPath',
      pathData(this),
      'stroke',
      +point?.x || 0,
      +point?.y || 0,
      parseFloat(style.strokeWidth) || 0,
      style.strokeLinecap,
      style.strokeLinejoin,
      parseFloat(style.strokeMiterlimit) || 4
    );
  }
}
class SVGTextContentElement extends SVGGraphicsElement {}
class SVGTextPositioningElement extends SVGTextContentElement {}
class SVGGradientElement extends SVGElement {}
class SVGAnimationElement extends SVGElement {}
class SVGSVGElement extends SVGGraphicsElement {
  get viewBox() {
    const box = viewBoxOf(this) ?? [0, 0, 0, 0];
    return { baseVal: new DOMRect(...box), animVal: new DOMRect(...box) };
  }
  createSVGPoint() {
    return new DOMPoint();
  }
  createSVGMatrix() {
    return new DOMMatrix();
  }
  createSVGRect() {
    return new DOMRect();
  }
}
const svgTransform = text => {
  const m = new DOMMatrix();
  for (const [, fn, args] of String(text ?? '').matchAll(/([a-zA-Z]+)\s*\(([^)]*)\)/g)) {
    const [a = 0, b, c = 0] = args
      .split(/[\s,]+/)
      .filter(Boolean)
      .map(Number);
    if (fn === 'matrix')
      m.multiplySelf(
        new DOMMatrix(
          args
            .split(/[\s,]+/)
            .filter(Boolean)
            .map(Number)
        )
      );
    else if (fn === 'translate') m.translateSelf(a, b ?? 0);
    else if (fn === 'scale') m.scaleSelf(a, b ?? a);
    else if (fn === 'rotate')
      m.translateSelf(b ?? 0, c)
        .rotateSelf(a)
        .translateSelf(-(b ?? 0), -c);
    else if (fn === 'skewX') m.skewXSelf(a);
    else if (fn === 'skewY') m.skewYSelf(a);
  }
  return m;
};
const viewBoxOf = svg => {
  const box = (svg.getAttribute('viewBox') ?? '')
    .trim()
    .split(/[\s,]+/)
    .map(Number);
  return box.length === 4 && box.every(Number.isFinite) && box[2] > 0 && box[3] > 0 ? box : null;
};
// The user space of an <svg>: its viewBox fit into its box by preserveAspectRatio.
const viewMatrix = svg => {
  const box = viewBoxOf(svg),
    m = new DOMMatrix();
  if (!box) return m;
  const { width, height } = svg.getBoundingClientRect(),
    [align = 'xMidYMid', slice] = (svg.getAttribute('preserveAspectRatio') ?? '').trim().split(/\s+/);
  let sx = width / box[2],
    sy = height / box[3];
  if (align !== 'none') sx = sy = slice === 'slice' ? Math.max(sx, sy) : Math.min(sx, sy);
  const place = (key, free) =>
    align.includes(key + 'Mid') ? free / 2 : align.includes(key + 'Max') ? free : 0;
  return m
    .translateSelf(
      place('x', width - box[2] * sx) - box[0] * sx,
      place('Y', height - box[3] * sy) - box[1] * sy
    )
    .scaleSelf(sx, sy);
};
// Elements of SVG get their class by tag, like in Chrome. Other tags of SVG are plain `SVGElement`.
const svgTypes = new Map([['svg', SVGSVGElement]]);
for (const [Base, names] of [
  [SVGGraphicsElement, 'G:g Defs:defs Use:use Image:image ForeignObject:foreignObject Switch:switch A:a'],
  [
    SVGGeometryElement,
    'Path:path Rect:rect Circle:circle Ellipse:ellipse Line:line Polyline:polyline Polygon:polygon'
  ],
  [SVGTextPositioningElement, 'Text:text TSpan:tspan'],
  [SVGTextContentElement, 'TextPath:textPath'],
  [SVGGradientElement, 'LinearGradient:linearGradient RadialGradient:radialGradient'],
  [
    SVGAnimationElement,
    'Animate:animate AnimateMotion:animateMotion AnimateTransform:animateTransform Set:set'
  ],
  [
    SVGElement,
    'Symbol:symbol Marker:marker ClipPath:clipPath Mask:mask Pattern:pattern Stop:stop Title:title Desc:desc ' +
      'Metadata:metadata Style:style Script:script Filter:filter View:view MPath:mpath FEBlend:feBlend ' +
      'FEColorMatrix:feColorMatrix FEComponentTransfer:feComponentTransfer FEComposite:feComposite ' +
      'FEConvolveMatrix:feConvolveMatrix FEDiffuseLighting:feDiffuseLighting FEDisplacementMap:feDisplacementMap ' +
      'FEDistantLight:feDistantLight FEDropShadow:feDropShadow FEFlood:feFlood FEFuncA:feFuncA FEFuncB:feFuncB ' +
      'FEFuncG:feFuncG FEFuncR:feFuncR FEGaussianBlur:feGaussianBlur FEImage:feImage FEMerge:feMerge ' +
      'FEMergeNode:feMergeNode FEMorphology:feMorphology FEOffset:feOffset FEPointLight:fePointLight ' +
      'FESpecularLighting:feSpecularLighting FESpotLight:feSpotLight FETile:feTile FETurbulence:feTurbulence'
  ]
])
  for (const entry of names.split(' ')) {
    const [name, tag] = entry.split(':'),
      key = 'SVG' + name + 'Element';
    svgTypes.set(tag, (globalThis[key] = { [key]: class extends Base {} }[key]));
  }
Object.assign(globalThis, {
  SVGGraphicsElement,
  SVGGeometryElement,
  SVGTextContentElement,
  SVGTextPositioningElement,
  SVGGradientElement,
  SVGAnimationElement
});
Object.assign(SVGGraphicsElement.prototype, {
  getCTM() {
    const svg = this instanceof SVGSVGElement ? this : this.ownerSVGElement;
    if (!svg) return null;
    let m = new DOMMatrix();
    for (let node = this; node && node !== svg; node = node.parentElement)
      m = svgTransform(node.getAttribute('transform')).multiply(m);
    return viewMatrix(svg).multiply(m);
  },
  getScreenCTM() {
    const m = this.getCTM(),
      svg = this instanceof SVGSVGElement ? this : this.ownerSVGElement;
    if (!m) return null;
    const { left, top } = svg.getBoundingClientRect();
    return new DOMMatrix([1, 0, 0, 1, left, top]).multiply(m);
  }
});
// The length attributes of the SVG elements that have them, as in Chrome. Text positions are lists of lengths.
{
  const length = (element, name, text) => ({
    get value() {
      return parseFloat(text) || 0;
    },
    set value(value) {
      element.setAttribute(name, String(value));
    },
    valueAsString: text,
    valueInSpecifiedUnits: parseFloat(text) || 0
  });
  const box = 'x y width height';
  for (const [names, tags] of [
    [box, 'rect image foreignObject use svg pattern mask filter'],
    ['rx ry', 'rect'],
    ['cx cy r', 'circle'],
    ['cx cy rx ry', 'ellipse'],
    ['cx cy r fx fy fr', 'radialGradient'],
    ['x1 y1 x2 y2', 'line linearGradient'],
    ['x y dx dy', 'text tspan']
  ])
    for (const tag of tags.split(' ')) {
      const list = tag === 'text' || tag === 'tspan';
      for (const name of names.split(' '))
        Object.defineProperty(svgTypes.get(tag).prototype, name, {
          configurable: true,
          get() {
            const read = () => {
              const text = this.getAttribute(name) ?? (list ? '' : '0');
              if (!list) return length(this, name, text);
              const items = text.trim() ? text.trim().split(/[\s,]+/).map(item => length(this, name, item)) : [];
              return Object.assign(items, { numberOfItems: items.length, getItem: index => items[index] });
            };
            return {
              get baseVal() {
                return read();
              },
              get animVal() {
                return read();
              }
            };
          }
        });
    }
  for (const [tag, Type] of svgTypes)
    if (tag.startsWith('fe') && !['feFuncA', 'feFuncB', 'feFuncG', 'feFuncR', 'feMergeNode', 'feDistantLight', 'fePointLight', 'feSpotLight'].includes(tag))
      for (const name of box.split(' '))
        Object.defineProperty(Type.prototype, name, Object.getOwnPropertyDescriptor(svgTypes.get('rect').prototype, name));
}
Object.defineProperty(Element.prototype, 'slot', {
  configurable: true,
  get() {
    return this.getAttribute('slot') ?? '';
  },
  set(value) {
    this.setAttribute('slot', value);
  }
});
const ariaProperties = [
  'role',
  'ariaAtomic',
  'ariaAutoComplete',
  'ariaBrailleLabel',
  'ariaBrailleRoleDescription',
  'ariaBusy',
  'ariaChecked',
  'ariaColCount',
  'ariaColIndex',
  'ariaColIndexText',
  'ariaColSpan',
  'ariaCurrent',
  'ariaDescription',
  'ariaDisabled',
  'ariaExpanded',
  'ariaHasPopup',
  'ariaHidden',
  'ariaInvalid',
  'ariaKeyShortcuts',
  'ariaLabel',
  'ariaLevel',
  'ariaLive',
  'ariaModal',
  'ariaMultiLine',
  'ariaMultiSelectable',
  'ariaOrientation',
  'ariaPlaceholder',
  'ariaPosInSet',
  'ariaPressed',
  'ariaReadOnly',
  'ariaRelevant',
  'ariaRequired',
  'ariaRoleDescription',
  'ariaRowCount',
  'ariaRowIndex',
  'ariaRowIndexText',
  'ariaRowSpan',
  'ariaSelected',
  'ariaSetSize',
  'ariaSort',
  'ariaValueMax',
  'ariaValueMin',
  'ariaValueNow',
  'ariaValueText'
];
for (const name of ariaProperties) {
  const attr = name.replace('aria', 'aria-').toLowerCase();
  Object.defineProperty(Element.prototype, name, {
    get() {
      return this.getAttribute(attr);
    },
    set(value) {
      if (value === null) this.removeAttribute(attr);
      else this.setAttribute(attr, value);
    }
  });
}
Object.defineProperty(SVGElement.prototype, 'autofocus', {
  configurable: true,
  get() {
    return this.hasAttribute('autofocus');
  },
  set(value) {
    this.toggleAttribute('autofocus', !!value);
  }
});
class HTMLSlotElement extends HTMLElement {
  assignedNodes(options = {}) {
    return call('dom.assignedNodes', this._id, !!options.flatten).map(wrap);
  }
  assignedElements(options = {}) {
    return this.assignedNodes(options).filter(node => node.nodeType === 1);
  }
}
