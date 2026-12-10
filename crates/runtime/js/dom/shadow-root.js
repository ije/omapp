class ShadowRoot extends DocumentFragment {
  get innerHTML() {
    return serialize(this._m, true);
  }
  set innerHTML(value) {
    setHTML(this, value);
  }
  getHTML(options) {
    return serialize(this._m, true, shadowFilter(options));
  }
  setHTMLUnsafe(html) {
    this.innerHTML = html;
    attachDeclarative();
  }
  get activeElement() {
    return within(active, this);
  }
  get fullscreenElement() {
    return within(fullscreens.at(-1), this);
  }
  get styleSheets() {
    return styleSheetsOf(this);
  }
  elementFromPoint(x, y) {
    return Document.prototype.elementFromPoint.call(this, x, y);
  }
  elementsFromPoint(x, y) {
    return Document.prototype.elementsFromPoint.call(this, x, y);
  }
}
// `define` resolves `whenDefined` before the upgrades it queued run, so a throwing upgrade can't leave it pending.
// Tags with a `-` that any record had, so `define` skips the document walk when no element can upgrade.
const customTags = new Set();
const validName = name =>
  /^[a-z][a-z0-9._-]*-[a-z0-9._-]*$/.test(name) &&
  !/^(annotation-xml|color-profile|font-face(-src|-uri|-format|-name)?|missing-glyph)$/.test(name);
class CustomElementRegistry {
  constructor() {
    throw new TypeError('Illegal constructor');
  }
  define(name, Type, options) {
    reactionDepth++;
    try {
      name = String(name);
      if (typeof Type !== 'function') throw new TypeError('Expected a constructor');
      if (!validName(name))
        throw new DOMException(`'${name}' is not a valid custom element name`, 'SyntaxError');
      const local = options?.extends == null ? name : String(options.extends);
      if (
        this.get(name) ||
        defined.has(Type) ||
        (local !== name && (validName(local) || !htmlTypes.has(local)))
      )
        throw new DOMException('Invalid custom element definition', 'NotSupportedError');
      const observed = new Set(
        typeof Type.prototype.attributeChangedCallback === 'function'
          ? Array.from(Type.observedAttributes ?? [], String)
          : []
      );
      wake(tagReaders.get('-'), document._m);
      if (local === name) definitions.set(name, Type);
      else {
        definitions.set('\0' + name, Type);
        builtins++;
      }
      defined.set(Type, { name, local, observed });
      if (local !== name || customTags.has(name)) reactions(document._m, undefined, local);
      definitionsWaiting.get(name)?.[1](Type);
      definitionsWaiting.set(name, [Promise.resolve(Type)]);
    } finally {
      leave();
    }
  }
  get(name) {
    return definitions.get(name) ?? definitions.get('\0' + name);
  }
  getName(Type) {
    return defined.get(Type)?.name ?? null;
  }
  whenDefined(name) {
    name = String(name);
    if (!validName(name))
      return Promise.reject(new DOMException(`'${name}' is not a valid custom element name`, 'SyntaxError'));
    let entry = definitionsWaiting.get(name);
    if (!entry) {
      let resolve;
      entry = [new Promise(done => (resolve = done)), resolve];
      definitionsWaiting.set(name, entry);
    }
    return entry[0];
  }
  upgrade(root) {
    reactionDepth++;
    try {
      if (definitions.size) reactions(root._m);
    } finally {
      leave();
    }
  }
}
const customElements = Object.create(CustomElementRegistry.prototype);
