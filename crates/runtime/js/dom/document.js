class Document extends Node {
  constructor(id, tag) {
    super(tag ? id : create('#document'), '#document');
    // As in the DOM standard, `new Document()` makes an XML document. `_xml` is the content type of an XML document.
    if (!tag) {
      this._xml = 'application/xml';
      xmlDocuments++;
      xmlGone.register(this);
    }
  }
  get textContent() {
    return null;
  }
  set textContent(_) {}
  _target(element) {
    call('dom.target', element?._id ?? null);
  }
  // As in browsers, a fragment shows its target: each `hidden=until-found` box around it gets `beforematch` and loses `hidden`, and closed details open.
  _reveal(element) {
    for (let node = element; node; node = node.parentElement) {
      if (node.getAttribute('hidden')?.toLowerCase() === 'until-found') {
        node.dispatchEvent(new Event('beforematch', { bubbles: true }));
        node.removeAttribute('hidden');
      } else if (
        node.localName === 'details' &&
        !node.open &&
        node !== element &&
        !node.querySelector(':scope > summary')?.contains(element)
      )
        node.open = true;
    }
  }
  createElement(tag, options) {
    tag = String(tag);
    if (!elementName.test(tag))
      throw new DOMException(`'${tag}' is not a valid element name`, 'InvalidCharacterError');
    if (this._xml)
      return this._element(create(tag), this._xml === 'application/xhtml+xml' ? XHTML : null, tag, false);
    tag = asciiLower(tag);
    const is = typeof options === 'string' || options?.is == null ? null : String(options.is),
      Type = is === null ? definitions.get(tag) : definitionOf({ tag, is });
    if (Type) {
      constructing = { tag };
      try {
        return new Type();
      } catch (error) {
        // As in the standard, a failed constructor gives an unknown element, or the plain built-in with `is`.
        constructing = null;
        report(error);
        const node = is === null ? new HTMLUnknownElement(create(tag), tag) : wrap(create(tag));
        if (is !== null) node._m.is = isValues = is;
        node._failed = true;
        return this === document ? node : owned(this, node);
      } finally {
        constructing = null;
      }
    }
    const node = this === document ? wrap(create(tag)) : owned(this, wrap(create(tag)));
    if (scriptsEnabled && tag === 'script') node._m.dynamicScript = true;
    if (is !== null) node._m.is = isValues = is;
    return node;
  }
  createAttribute(name) {
    name = badAttr(String(name));
    return owned(this, new Attr(null, this._xml ? name : asciiLower(name), ''));
  }
  createAttributeNS(namespace, name) {
    return owned(this, new Attr(null, String(name), '', qualify(namespace, name, false)[0]));
  }
  // Without `qualified`, a colon belongs to the local name, as in createElement().
  _element(id, namespace, tag, qualified = true) {
    const colon = qualified ? tag.indexOf(':') : -1,
      local = tag.slice(colon + 1),
      Type =
        namespace === XHTML
          ? (htmlTypes.get(local) ?? (local.includes('-') ? HTMLElement : HTMLUnknownElement))
          : namespace === SVG
            ? (svgTypes.get(local) ?? SVGElement)
            : Element,
      node = new Type(id, tag);
    node.namespaceURI = namespace || null;
    node._nodeName = node.tagName = namespace === XHTML && !this._xml ? asciiUpper(tag) : tag;
    if (colon > 0) {
      node.prefix = tag.slice(0, colon);
      node.localName = tag.slice(colon + 1);
    }
    return owned(this, node);
  }
  createElementNS(namespace, tag, options) {
    tag = String(tag);
    const [space, prefix] = qualify(namespace, tag, true);
    if (space === XHTML && !this._xml && prefix === null && asciiLower(tag) === tag)
      return real(this).createElement(tag, options);
    return this._element(create(tag), space, tag);
  }
  createTextNode(text) {
    return owned(this, wrap(create('#text', String(text))));
  }
  createComment(text) {
    return owned(this, wrap(create('#comment', String(text))));
  }
  createCDATASection(data) {
    if (!this._xml) throw new DOMException('HTML documents have no CDATA sections', 'NotSupportedError');
    return owned(this, new CDATASection(create('#text', String(data))));
  }
  createProcessingInstruction(target, data) {
    target = String(target);
    data = String(data);
    if (!xmlNameProduction.test(target) || data.includes('?>'))
      throw new DOMException(`'${target}' is not a valid processing instruction`, 'InvalidCharacterError');
    return owned(this, new ProcessingInstruction(create('#comment', String(data)), String(target)));
  }
  createDocumentFragment() {
    return owned(this, wrap(create('#fragment')));
  }
  createRange() {
    const range = new Range();
    if (this !== document) {
      place(range, true, this, 0);
      place(range, false, this, 0);
    }
    return range;
  }
  get implementation() {
    return (this._implementation ??= new DOMImplementation(this, implementationKey));
  }
  createEvent(type) {
    const Type = {
      event: Event,
      events: Event,
      htmlevents: Event,
      svgevents: Event,
      customevent: CustomEvent,
      uievent: UIEvent,
      uievents: UIEvent,
      focusevent: FocusEvent,
      mouseevent: MouseEvent,
      mouseevents: MouseEvent,
      keyboardevent: KeyboardEvent,
      compositionevent: CompositionEvent,
      textevent: TextEvent,
      devicemotionevent: DeviceMotionEvent,
      deviceorientationevent: DeviceOrientationEvent,
      dragevent: DragEvent,
      messageevent: MessageEvent,
      storageevent: StorageEvent,
      hashchangeevent: HashChangeEvent,
      beforeunloadevent: BeforeUnloadEvent
    }[String(type).toLowerCase()];
    if (!Type) throw new DOMException('Unsupported event interface', 'NotSupportedError');
    const event = new Type(Type === TextEvent ? keyFields : '');
    eventState(event).uninitialized = true;
    return event;
  }
  importNode(node, deep = false) {
    const copy = node.cloneNode(deep);
    copy._owner = this === document ? undefined : this;
    return copy;
  }
  adoptNode(node) {
    if (node instanceof Attr) {
      node.ownerElement?.removeAttributeNode(node);
      node._owner = this;
      return node;
    }
    if (node.nodeType === 9) throw new DOMException('A document cannot be adopted', 'NotSupportedError');
    if (node instanceof ShadowRoot) throw new DOMException('A shadow root cannot be adopted', 'HierarchyRequestError');
    node.remove();
    node._owner = this === document && !node._template ? undefined : this;
    return node;
  }
  getElementById(id) {
    id = String(id);
    const found = idsWithin(this._m, id);
    return found.length < 2 ? of(found[0]) : find(this._m, rec => rec.attrs?.get('id') === id);
  }
  getElementsByName(name) {
    name = String(name);
    return live(
      this,
      'name ' + name,
      NodeList,
      () => all(this._m, rec => rec.attrs.get('name') === name && of(rec).namespaceURI === XHTML),
      { root: this._m, tags: ['*'], attrs: ['name'] },
      null
    );
  }
  get body() {
    const html = this._m.kids.find(rec => rec.tag[0] !== '#');
    if (html?.tag === 'html' && of(html).namespaceURI === XHTML)
      for (const rec of html.kids)
        if ((rec.tag === 'body' || rec.tag === 'frameset') && of(rec).namespaceURI === XHTML) return of(rec);
    return null;
  }
  set body(value) {
    if (!(value instanceof HTMLElement)) throw new TypeError('The value is not an HTML element');
    if (value.localName !== 'body' && value.localName !== 'frameset')
      throw new DOMException('The value is not a body or frameset element', 'HierarchyRequestError');
    const self = real(this), body = self.body;
    if (value === body) return;
    if (body) body.parentNode.replaceChild(value, body);
    else if (self.documentElement) self.documentElement.appendChild(value);
    else throw new DOMException('The document has no root element', 'HierarchyRequestError');
  }
  get head() {
    const html = this._m.kids.find(rec => rec.tag[0] !== '#');
    return html?.tag === 'html' ? of(html.kids.find(rec => rec.tag === 'head')) : null;
  }
  get documentElement() {
    return of(this._m.kids.find(rec => rec.tag[0] !== '#'));
  }
  get activeElement() {
    return within(active, this) ?? real(this).body ?? real(this).documentElement;
  }
  get defaultView() {
    return this === document ? globalThis : null;
  }
  get baseURI() {
    const href = this === document ? location.href : (this._url ?? 'about:blank');
    if (!rare.base) return href;
    if (this._baseAt !== version || this._baseFrom !== href) {
      const base = find(this._m, rec => rec.tag === 'base' && rec.attrs.has('href'));
      this._baseAt = version;
      this._baseFrom = href;
      try {
        this._base = base ? new URL(base.getAttribute('href'), href).href : href;
      } catch {
        this._base = href;
      }
    }
    return this._base;
  }
  get URL() {
    return this === document ? location.href : (this._url ?? 'about:blank');
  }
  get documentURI() {
    return real(this).URL;
  }
  get location() {
    return this === document ? location : null;
  }
  set location(value) {
    if (this === document) location.href = value;
  }
  get characterSet() {
    return 'UTF-8';
  }
  get charset() {
    return 'UTF-8';
  }
  get inputEncoding() {
    return 'UTF-8';
  }
  get referrer() {
    return '';
  }
  get domain() {
    return this === document ? location.hostname : '';
  }
  get lastModified() {
    const d = new Date(),
      p = n => String(n).padStart(2, '0');
    return `${p(d.getMonth() + 1)}/${p(d.getDate())}/${d.getFullYear()} ${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
  }
  get designMode() {
    return 'off';
  }
  set designMode(_) {}
  // Cookies with an expiry date stay in the storage of the app, like the persistent cookies of a browser profile.
  // Other cookies live in memory, and all cookies live in memory where the app has no storage.
  get cookie() {
    if (this !== document) return '';
    let all = cookies;
    try {
      all = new Map(call('web.storage.local.cookies'));
      for (const [name, value] of cookies) all.set(name, value);
    } catch {}
    return [...all].map(([name, value]) => (name ? name + '=' + value : value)).join('; ');
  }
  set cookie(value) {
    const [pair, ...attrs] = String(value).split(';'),
      at = pair.indexOf('='),
      name = at < 0 ? '' : pair.slice(0, at).trim(),
      text = (at < 0 ? pair : pair.slice(at + 1)).trim();
    let expires, age;
    for (const attr of attrs) {
      const [key, value = ''] = attr.split('=').map(part => part.trim());
      if (/^max-age$/i.test(key) && /^-?\d+$/.test(value)) age = Number(value);
      else if (/^expires$/i.test(key) && !Number.isNaN(Date.parse(value))) expires = Date.parse(value);
    }
    if (age !== undefined) expires = Date.now() + age * 1000;
    // As in Chrome, a cookie with no name and value, or with control characters, is ignored.
    if (this !== document || (!name && !text) || /[\0-\x08\x0a-\x1f\x7f]/.test(pair)) return;
    cookies.delete(name);
    try {
      call('web.storage.local.cookie', name, expires > Date.now() ? text : null, expires);
      if (expires !== undefined) return;
    } catch {}
    if (!(expires <= Date.now())) cookies.set(name, text);
  }
  get contentType() {
    return this._xml ?? 'text/html';
  }
  get scrollingElement() {
    return real(this).documentElement;
  }
  get readyState() {
    return this === document ? readyState : 'complete';
  }
  get currentScript() {
    return this === document ? currentScript : null;
  }
  // Layout has no quirks mode, so all documents are in standards mode.
  get compatMode() {
    return 'CSS1Compat';
  }
  get doctype() {
    return of(this._m.kids.find(rec => rec.tag === '#doctype'));
  }
  get visibilityState() {
    return windowHidden ? 'hidden' : 'visible';
  }
  get hidden() {
    return windowHidden;
  }
  get title() {
    const root = this._m.kids.find(rec => rec.tag[0] !== '#');
    // As the standard says, an SVG document takes the text of the first `<title>` child of its root.
    const title =
      root?.tag === 'svg' && of(root).namespaceURI === SVG
        ? of(root.kids.find(rec => rec.tag === 'title' && of(rec).namespaceURI === SVG))
        : rare.title && find(this._m, rec => rec.tag === 'title' && of(rec).namespaceURI === XHTML);
    return (title?.textContent ?? '').replace(/[\t\n\f\r ]+/g, ' ').replace(/^ | $/g, '');
  }
  set title(value) {
    const self = real(this),
      root = self.documentElement;
    let title;
    if (root?.localName === 'svg' && root.namespaceURI === SVG) {
      title = [...root.children].find(node => node.localName === 'title' && node.namespaceURI === SVG);
      if (!title) root.prepend((title = self.createElementNS(SVG, 'title')));
    } else if (root?.namespaceURI === XHTML) {
      title = rare.title ? find(this._m, rec => rec.tag === 'title' && of(rec).namespaceURI === XHTML) : null;
      if (!title) {
        // Without a title and a head, nothing changes.
        const head = self.head;
        if (!head) return;
        head.append((title = self.createElement('title')));
      }
    } else return;
    title.textContent = String(value);
  }
  getSelection() {
    return selection;
  }
  hasFocus() {
    return windowFocused;
  }
  createTreeWalker(root, whatToShow, filter) {
    return new TreeWalker(root, whatToShow, filter);
  }
  createNodeIterator(root, whatToShow, filter) {
    return new NodeIterator(root, whatToShow, filter);
  }
  caretRangeFromPoint(x, y) {
    const node = wrap(call('dom.hitTest', x, y, true, true));
    if (!node) return null;
    const range = real(this).createRange();
    range.setStart(node, node.nodeType === 3 ? textCall('dom.textIndex', node._id, x, y) : 0);
    range.collapse(true);
    return range;
  }
  caretPositionFromPoint(x, y) {
    const range = real(this).caretRangeFromPoint(x, y);
    return range ? { offsetNode: range.startContainer, offset: range.startOffset } : null;
  }
  elementFromPoint(x, y) {
    const node = hitAt(x, y);
    return node && retarget(node, this);
  }
  elementsFromPoint(x, y) {
    laidOut();
    const list = [...new Set(call('dom.hitTest', x, y).map(id => retarget(wrap(id), this)))],
      root = docView.documentElement;
    if (root && !list.includes(root) && x >= 0 && y >= 0 && x < innerWidth && y < innerHeight)
      list.push(root);
    return list;
  }
  get fullscreenElement() {
    return within(fullscreens.at(-1), this);
  }
  get fullscreenEnabled() {
    return true;
  }
  get fullscreen() {
    return !!real(this).fullscreenElement;
  }
  exitFullscreen() {
    return fullscreens.length
      ? exitFullscreen(false)
      : Promise.reject(new TypeError('The document is not in fullscreen'));
  }
  get webkitFullscreenElement() {
    return real(this).fullscreenElement;
  }
  get webkitCurrentFullScreenElement() {
    return real(this).fullscreenElement;
  }
  get webkitFullscreenEnabled() {
    return true;
  }
  get webkitIsFullScreen() {
    return real(this).fullscreen;
  }
  webkitExitFullscreen() {
    return real(this).exitFullscreen();
  }
  webkitCancelFullScreen() {
    return real(this).exitFullscreen();
  }
}
// The Name production of XML 1.0.
const nameStart =
    ':A-Z_a-z\\xC0-\\xD6\\xD8-\\xF6\\xF8-\\u02FF\\u0370-\\u037D\\u037F-\\u1FFF\\u200C\\u200D\\u2070-\\u218F\\u2C00-\\u2FEF\\u3001-\\uD7FF\\uF900-\\uFDCF\\uFDF0-\\uFFFD\\u{10000}-\\u{EFFFF}',
  xmlNameProduction = new RegExp(
    `^[${nameStart}][${nameStart}\\-.0-9\\xB7\\u0300-\\u036F\\u203F\\u2040]*$`,
    'u'
  );
const implementationKey = Symbol();
class DOMImplementation {
  constructor(doc, key) {
    if (key !== implementationKey) throw new TypeError('Illegal constructor');
    this._doc = doc;
  }
  createDocumentType(name, publicId, systemId) {
    if (arguments.length < 3) throw new TypeError('createDocumentType() needs 3 arguments');
    name = String(name);
    if (/[\0\t\n\f\r >]/.test(name)) throw new DOMException('Invalid doctype name', 'InvalidCharacterError');
    publicId = String(publicId);
    systemId = String(systemId);
    return owned(
      this._doc,
      wrap(create('#doctype', publicId || systemId ? [name, publicId, systemId].join('\0') : name))
    );
  }
  createHTMLDocument(title) {
    const doc = new DOMParser().parseFromString('<!doctype html><html><head></head><body></body></html>', 'text/html');
    doc._url = undefined;
    if (title !== undefined) {
      const element = doc.createElement('title');
      element.append(doc.createTextNode(String(title)));
      doc.head.append(element);
    }
    return doc;
  }
  createDocument(namespace, name, doctype = null) {
    if (arguments.length < 2) throw new TypeError('createDocument() needs 2 arguments');
    if (doctype !== null && !(doctype instanceof DocumentType)) throw new TypeError('Expected a DocumentType');
    name = name === null ? '' : String(name);
    const doc = new XMLDocument(
      namespace === XHTML ? 'application/xhtml+xml' : namespace === SVG ? 'image/svg+xml' : 'application/xml'
    );
    const element = name ? doc.createElementNS(namespace, name) : null;
    if (doctype) doc.append(doctype);
    if (element) doc.append(element);
    return doc;
  }
  hasFeature() {
    return true;
  }
}
class XMLDocument extends Document {
  constructor(type = 'application/xml') {
    super();
    this._xml = type;
  }
  get body() {
    return this.documentElement?.namespaceURI === XHTML ? super.body : null;
  }
}
// As in the HTML standard, template contents belong to an inert document of the template's document, which has no
// window and is its own inert document.
const inertDocument = doc => {
  if (!doc._inert) {
    const inert = doc._xml ? new XMLDocument(doc._xml) : new Document(create('#document'), '#document');
    doc._inert = inert._inert = inert;
  }
  return doc._inert;
};
// Live XML documents. A wrapper keeps its root wrapper or `_owner` alive, so its document still counts.
let xmlDocuments = 0;
const xmlGone = new FinalizationRegistry(() => xmlDocuments--);
const inXML = node => {
  if (!xmlDocuments) return false;
  let rec = node._m;
  while (rec.up) rec = rec.up;
  if (rec === records[0]) return false;
  const root = of(rec);
  return !!(root.nodeType === 9 ? root : root._owner)?._xml;
};
DocumentFragment.prototype.getElementById = Document.prototype.getElementById;
const cookies = new Map();
for (const [name, selector, tags, attrs] of [
  ['forms', 'form', ['form']],
  ['images', 'img', ['img']],
  ['links', 'a[href], area[href]', ['a', 'area'], ['href']],
  ['scripts', 'script', ['script']],
  ['anchors', 'a[name]', ['a'], ['name']],
  ['embeds', 'embed', ['embed']]
])
  Object.defineProperty(Document.prototype, name, {
    configurable: true,
    get() {
      // Only HTML elements, so an SVG `<a>` or a foreign `<img>` is not in them.
      return live(
        this,
        name,
        HTMLCollection,
        () => [...real(this).querySelectorAll(selector)].filter(node => node.namespaceURI === XHTML),
        { root: this._m, tags, attrs }
      );
    }
  });
Object.defineProperties(Document.prototype, {
  plugins: {
    configurable: true,
    get() {
      return this.embeds;
    }
  },
  applets: {
    configurable: true,
    get() {
      return (this._applets ??= listOf(HTMLCollection, []));
    }
  }
});
class ParentNode {
  get children() {
    return (this._elements ??=
      liveList(this, 1) ?? listOf(HTMLCollection, this._m.kids.filter(rec => rec.tag[0] !== '#').map(of)));
  }
  get childElementCount() {
    let count = 0;
    for (const kid of this._m.kids) if (kid.tag[0] !== '#') count++;
    return count;
  }
  get firstElementChild() {
    return of(this._m.kids.find(rec => rec.tag[0] !== '#'));
  }
  get lastElementChild() {
    return of(this._m.kids.findLast(rec => rec.tag[0] !== '#'));
  }
  append(...children) {
    insertNodes(this, convert(children), null);
  }
  prepend(...children) {
    const nodes = convert(children),
      before = viable(this.firstChild, nodes);
    insertNodes(this, nodes, before);
  }
  replaceChildren(...children) {
    const nodes = convert(children);
    // As in the standard, an invalid node throws before the children go.
    if (this.nodeType !== 9) for (const node of nodes) checkInsert(this, node, null, false);
    // As in the standard, the nodes first leave their old parents, which observers see.
    if (observers.size && !quiet)
      for (const node of nodes)
        if (node.nodeType !== 11 && node.parentNode && (nodes.length > 1 || node.parentNode !== this))
          node.remove();
    replaceAll(this, removed => {
      release(this);
      detach(this._m);
      op(1, this._id, '');
      removed();
      quiet++;
      try {
        for (const node of nodes) this.insertBefore(node, null);
      } finally {
        quiet--;
      }
    });
  }
  moveBefore(node, child) {
    if (!(node instanceof Node) || arguments.length < 2 || (child != null && !(child instanceof Node)))
      throw new TypeError('moveBefore() takes a node and a child node or null');
    if (
      node.nodeType === 9 ||
      node.nodeType === 11 ||
      real(node).getRootNode({ composed: true }) !== real(this).getRootNode({ composed: true })
    )
      throw new DOMException('Cannot move the node here', 'HierarchyRequestError');
    reactionDepth++;
    moving = true;
    try {
      this.insertBefore(node, child);
    } finally {
      moving = false;
      leave();
    }
  }
  querySelector(selector) {
    selector = String(selector);
    const found = idSelector.test(selector) && idsWithin(this._m, selector.slice(1));
    return found?.length < 2 ? of(found[0]) : wrap(selectors('dom.queryWithin', this._id, selector, true));
  }
  querySelectorAll(selector) {
    selector = String(selector);
    const found = idSelector.test(selector) && idsWithin(this._m, selector.slice(1));
    return listOf(
      NodeList,
      found?.length < 2 ? found.map(of) : selectors('dom.queryWithin', this._id, selector).map(wrap)
    );
  }
  getElementsByTagName(name) {
    name = String(name);
    const lower = inXML(this) ? name : asciiLower(name);
    // A name with upper case letters matches HTML elements in lower case and other elements as it is.
    return live(
      this,
      'tag ' + name,
      HTMLCollection,
      () =>
        all(
          this._m,
          lower === name
            ? rec => name === '*' || rec.tag === name
            : rec =>
                rec.tag === lower
                  ? of(rec).namespaceURI === XHTML
                  : rec.tag === name && of(rec).namespaceURI !== XHTML
        ),
      { root: this._m, tags: new Set([lower, name]), drops: true }
    );
  }
  getElementsByTagNameNS(namespace, name) {
    namespace ||= null;
    name = String(name);
    return live(
      this,
      `ns ${namespace} ${name}`,
      HTMLCollection,
      () =>
        all(this._m, rec => name === '*' || rec.tag.endsWith(name)).filter(
          node =>
            (name === '*' || node.localName === name) &&
            (namespace === '*' || node.namespaceURI === namespace)
        ),
      { root: this._m, tags: ['*'], drops: true }
    );
  }
  getElementsByClassName(names) {
    names = String(names)
      .split(/[\t\n\f\r ]+/)
      .filter(Boolean);
    const has = rec => {
      const value = rec.attrs.get('class');
      if (!value) return false;
      if (names.length === 1 && value === names[0]) return true;
      for (const name of names) if (!value.includes(name)) return false;
      const own = value.split(/[\t\n\f\r ]+/);
      return names.every(name => own.includes(name));
    };
    return live(
      this,
      'class ' + names.join(' '),
      HTMLCollection,
      () => (names.length ? all(this._m, has) : []),
      { root: this._m, classes: names, drops: true }
    );
  }
}
const { constructor: _, ...parentNode } = Object.getOwnPropertyDescriptors(ParentNode.prototype);
for (const Type of [Element, Document, DocumentFragment]) Object.defineProperties(Type.prototype, parentNode);
