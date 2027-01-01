// A collected target takes its `wheel` listeners with it.
const wheelRemoved = item => {
  if (item) wheelGone.unregister(item);
  if (!--wheeling) call('dom.wheel', false);
};
const wheelGone = new FinalizationRegistry(wheelRemoved);
// A signal can outlive the targets of its listeners, so it holds neither them nor the listeners. This function is
// outside `addEventListener()` because a closure there also holds the callback.
const abortListener = (name, map, own) => () => {
  const listeners = map.deref(),
    item = own.deref(),
    now = listeners?.get(name);
  if (!item || !now?.includes(item)) return;
  listeners.set(
    name,
    now.filter(other => other !== item)
  );
  if (name === 'wheel') wheelRemoved(item);
};
const abortGone = new FinalizationRegistry(([signal, abort]) => signal.deref()?.removeEventListener('abort', abort));
class Node {
  constructor(id, tag) {
    if (id === null) {
      this._m = new Record(null, tag, '');
      this._nodeType = 2;
      return;
    }
    const rec = (this._m = records[id]);
    this._id = id;
    this._nodes = this._elements = this._lists = this._held = null;
    this._parent = null;
    this._slot = 0;
    watchRef((rec.ref = new WeakRef(this)), id);
    registered.push(id);
    this._nodeType = types[tag] ?? 1;
    this._nodeName =
      names.get(tag) ??
      (tag[0] === '#' ? (tag === '#fragment' ? '#document-fragment' : tag) : asciiUpper(tag));
  }
  get nodeType() {
    return this._nodeType;
  }
  get nodeName() {
    return this._nodeName;
  }
  get ownerDocument() {
    if (this.nodeType === 9) return null;
    const root = real(this).getRootNode();
    return root.nodeType === 9
      ? root
      : (root._owner ?? (root._template ? inertDocument(root._template.ownerDocument) : document));
  }
  get parentNode() {
    return of(this._m.up);
  }
  get parentElement() {
    const up = this._m.up;
    return up && up.tag[0] !== '#' ? of(up) : null;
  }
  get assignedSlot() {
    const slot = assignedSlot(this);
    return slot?.getRootNode().mode === 'closed' ? null : slot;
  }
  get childNodes() {
    return (this._nodes ??= liveList(this, 0) ?? listOf(NodeList, this._m.kids.map(of)));
  }
  get firstChild() {
    return of(this._m.kids[0]);
  }
  get lastChild() {
    const kids = this._m.kids;
    return of(kids[kids.length - 1]);
  }
  get nextSibling() {
    const rec = this._m;
    if (!rec.up) return null;
    const next = rec.up.kids[index(rec) + 1];
    if (next) next.i = rec.i + 1;
    return of(next);
  }
  get previousSibling() {
    const rec = this._m;
    if (!rec.up) return null;
    const previous = rec.up.kids[index(rec) - 1];
    if (previous) previous.i = rec.i - 1;
    return of(previous);
  }
  get isConnected() {
    let rec = this._m;
    while (rec.up ?? rec.host) rec = rec.up ?? rec.host;
    return rec.tag === '#document';
  }
  get textContent() {
    return text(this._m);
  }
  set textContent(value) {
    value = String(value ?? '');
    if (this instanceof CharacterData) {
      this.data = value;
      return;
    }
    // Like Chrome, keep a text child with the same text. The standard replaces it, so observers still see that.
    const kids = this._m.kids;
    if (
      value
        ? kids.length === 1 && kids[0].tag === '#text' && own(kids[0]) === value && !watched(this)
        : !kids.length && !own(this._m)
    )
      return;
    replaceAll(this, () => {
      release(this);
      detach(this._m);
      op(1, this._id, '');
      if (value) {
        const text = records[create('#text', value)];
        op(2, this._id, text.id, -1);
        text.up = this._m;
        text.i = 0;
        this._m.kids.push(text);
        relist(this._m);
      }
    });
  }
  get nodeValue() {
    return this instanceof CharacterData ? this.textContent : null;
  }
  set nodeValue(value) {
    if (this instanceof CharacterData) this.textContent = value;
  }
  appendChild(child) {
    return this.insertBefore(child, null);
  }
  insertBefore(child, before) {
    if (!(child instanceof Node) || (before != null && !(before instanceof Node)) || arguments.length < 2)
      throw new TypeError('Expected a Node');
    before ??= null;
    checkInsert(this, child, before?._m ?? null, false);
    // Keep the option a select shows by default, so a new option inserted before it doesn't take its place.
    if (before && (this._m.tag === 'select' || (this._m.tag === 'optgroup' && this._m.up?.tag === 'select')))
      selectedness(this._m.tag === 'select' ? this : of(this._m.up));
    if (child.nodeType === 11) {
      const rec = this._m,
        frag = child._m,
        ref = before?._m ?? null;
      const kids = frag.kids,
        observed = watched(this, true) || watched(child, true);
      if (!kids.length) return child;
      // Take all children out at once, as the standard does, so each move doesn't shift the rest. Ranges and
      // iterators in the fragment need each removal.
      let drain = !frag.host;
      if (drain && anchors.size) inside(frag, () => (drain = false));
      if (drain && iterators.size)
        for (const ref of iterators) {
          let up = ref.deref()?.root._m;
          while (up?.up) up = up.up;
          if (up === frag) drain = false;
        }
      // Move unwrapped children as records to avoid retaining removed trees. Keep SVG wrapping: wrap infers
      // namespaces from parents.
      if (
        drain &&
        !observed &&
        !(this._nodes || this._elements || this._lists) &&
        !this._shadow &&
        !child._svg &&
        !this._svg &&
        !(this instanceof SVGElement) &&
        (this.nodeType === 1 || this.nodeType === 11 || this._id === 0) &&
        kids.some(kid => !kid.ref?.deref() && kid.tag !== 'link')
      ) {
        const connected = definitions.size > 0 && this.isConnected,
          root = shadows ? real(this).getRootNode() : null;
        frag.kids = [];
        for (const kid of kids) {
          kid.up = null;
          if (readers) noteTree(kid, frag);
        }
        relist(frag);
        // Insert each run before `ref` with one copy, not one splice per child.
        let run = [];
        const flush = () => {
          if (ref && run.length) {
            const at = index(ref),
              all = rec.kids;
            rec.kids = all.slice(0, at).concat(run, all.slice(at));
            run.forEach((kid, i) => {
              kid.i = at + i;
            });
            ref.i = at + run.length;
            if (anchors.size)
              each(rec, range =>
                shift(
                  range,
                  rec,
                  offset => offset > at,
                  this,
                  offset => offset + run.length
                )
              );
          }
          for (const kid of run) {
            if (connected) reactions(kid, 'connectedCallback');
            if (root) slotsIn(root, kid, true);
          }
          run = [];
        };
        for (const kid of kids) {
          if (kid.ref?.deref() || kid.tag === 'link' || kid.dynamicScript || kid.hasLoads) {
            flush();
            this.insertBefore(of(kid), before);
            continue;
          }
          op(2, this._id, kid.id, ref ? ref.id : -1);
          kid.up = rec;
          run.push(kid);
          if (!ref) kid.i = rec.kids.push(kid) - 1;
        }
        flush();
        if (requiredSelects) optionsChanged(rec);
        forgetRemoved();
        return child;
      }
      const nodes = kids.map(of);
      if (drain) {
        frag.kids = [];
        for (const kid of kids) {
          kid.up = null;
          if (readers) noteTree(kid, frag);
        }
        relist(frag);
      }
      quiet++;
      try {
        for (const node of nodes) this.insertBefore(node, before);
      } finally {
        quiet--;
      }
      if (observed) {
        change({ type: 'childList', target: child, removedNodes: listOf(NodeList, nodes) });
        change({
          type: 'childList',
          target: this,
          addedNodes: listOf(NodeList, nodes),
          previousSibling: nodes[0].previousSibling,
          nextSibling: before
        });
      }
      return child;
    }
    const rec = this._m,
      kid = child._m,
      ref = before?._m ?? null;
    const observed = watched(this, true),
      connected = definitions.size > 0 && child.isConnected,
      parented = !!kid.up;
    let removal = null,
      focused = false;
    if (parented && active)
      for (let up = active._m; up && !focused; up = up.up ?? up.host) focused = up === kid;
    if (kid.up && ((observers.size && !quiet) || shadows || anchors.size || iterators.size)) {
      const from = of(kid.up);
      if (watched(from, true))
        removal = {
          type: 'childList',
          target: from,
          removedNodes: listOf(NodeList, [child]),
          previousSibling: child.previousSibling,
          nextSibling: child.nextSibling
        };
      if (from._shadow) signal(from, child);
      rangesRemove(from, child, index(kid));
    }
    op(moving && parented ? 12 : 2, this._id, child._id, ref ? ref.id : -1);
    if (ref !== kid) {
      if (kid.up) {
        const from = kid.up.ref?.deref(),
          at = index(kid);
        cut(kid.up.kids, at);
        if (from && (from._nodes || from._elements || from._lists)) listRemove(from, kid, at);
      }
      kid.up = rec;
      if (ref) rec.kids.splice((kid.i = index(ref)), 0, kid);
      else kid.i = rec.kids.push(kid) - 1;
      if (this._nodes || this._elements || this._lists) listInsert(this, kid, kid.i);
    }
    hold(this, child);
    if (openDetails.size > 1 && (kid.tag === 'details' || kid.kids.length)) {
      if (openDetails.size < 16) {
        for (const other of openDetails)
          for (let up = other; up; up = up.up)
            if (up === kid) {
              exclusive(of(other), true);
              break;
            }
      } else {
        if (kid.tag === 'details') exclusive(child, true);
        find(kid, other => {
          if (other.tag === 'details') exclusive(of(other), true);
          return false;
        });
      }
    }
    if (rec.tag === 'select' || rec.tag === 'optgroup')
      revalidate(rec.tag === 'select' ? this : this.parentElement);
    else if (requiredSelects) optionsChanged(rec);
    if (ref && anchors.size) {
      const at = index(kid);
      each(rec, range =>
        shift(
          range,
          rec,
          offset => offset > at,
          this,
          offset => offset + 1
        )
      );
    }
    if (connected && moving && child.isConnected) reactions(kid, 'connectedMoveCallback');
    else {
      if (connected) reactions(kid, 'disconnectedCallback');
      if (definitions.size && child.isConnected) reactions(kid, 'connectedCallback');
    }
    if (shadows) {
      if (this._shadow) signal(this, child);
      slotsIn(real(this).getRootNode(), kid, true);
    }
    if (parented) forgetRemoved(undefined, undefined, focused && !moving);
    // A move keeps the focus, but its ancestors change.
    if (moving && focused && active) call('dom.focus', path(active).map(node => node._id), ring, !windowFocused);
    if (removal) change(removal);
    if (observed)
      change({
        type: 'childList',
        target: this,
        addedNodes: listOf(NodeList, [child]),
        previousSibling: child.previousSibling,
        nextSibling: child.nextSibling
      });
    if (this._m.tag === 'picture' && (kid.tag === 'img' || kid.tag === 'source'))
      for (const rec of this._m.kids) if (rec.tag === 'img') of(rec)._loadImage();
    // Links and scripts load when they join the document, also below `child` and in shadow trees.
    if (kid.tag === 'link' || kid.dynamicScript || kid.hasLoads) {
      markLoads(rec);
      const stack = child.isConnected ? [kid] : [];
      while (stack.length) {
        const item = stack.pop();
        if (item.dynamicScript) of(item)._loadScript();
        else if (item.tag === 'link' && item.attrs.has('href') && (item === kid || !moving)) {
          const link = of(item);
          if (/(^|\s)(preload|modulepreload)(\s|$)/i.test(item.attrs.get('rel') ?? ''))
            setTimeout(() => dispatch(link, new Event('error')));
          else link._loadSheet?.(true);
        }
        if (!item.hasLoads || item.tag === 'template') continue;
        if (item.shadow) stack.push(item.shadow);
        for (let i = item.kids.length; i--;) stack.push(item.kids[i]);
      }
    }
    return child;
  }
  removeChild(child) {
    if (!(child instanceof Node)) throw new TypeError('Expected a Node');
    if (child._m.up !== this._m) throw new DOMException('Node is not a child', 'NotFoundError');
    const observed = watched(this, true),
      connected = definitions.size > 0 && child.isConnected,
      kid = child._m,
      i = index(kid);
    const record = observed
      ? {
          type: 'childList',
          target: this,
          removedNodes: listOf(NodeList, [child]),
          previousSibling: child.previousSibling,
          nextSibling: child.nextSibling
        }
      : null;
    if (this._shadow) signal(this, child);
    rangesRemove(this, child, i);
    op(3, this._id, child._id);
    cut(this._m.kids, i);
    kid.up = null;
    if (this._nodes || this._elements || this._lists) listRemove(this, kid, i);
    unhold(child);
    child._parent = null;
    if (this._m.tag === 'select' || this._m.tag === 'optgroup')
      revalidate(this._m.tag === 'select' ? this : this.parentElement);
    else if (requiredSelects) optionsChanged(this._m);
    if (connected) reactions(kid, 'disconnectedCallback');
    forgetRemoved(this, this._m.kids[i] ?? null);
    if (this._m.tag === 'picture' && (kid.tag === 'img' || kid.tag === 'source'))
      for (const image of kid.tag === 'img' ? [child] : this._m.kids.filter(rec => rec.tag === 'img').map(of))
        image._loadImage();
    if (record) change(record);
    return child;
  }
  replaceChild(child, old) {
    if (!(child instanceof Node) || !(old instanceof Node)) throw new TypeError('Expected a Node');
    checkInsert(this, child, old._m, true);
    // As in Chrome, a node that replaces itself leaves and comes back, with a record for each step.
    if (child === old) {
      const next = old.nextSibling;
      this.removeChild(old);
      this.insertBefore(old, next);
      return old;
    }
    let next = old.nextSibling,
      previousSibling = old.previousSibling;
    if (next === child) next = child.nextSibling;
    if (previousSibling === child) previousSibling = child.previousSibling;
    const observed = watched(this, true);
    // As in the standard, observers see the node leave its old parent.
    if (observers.size && !quiet && child.nodeType !== 11 && child.parentNode) child.remove();
    const addedNodes = observed
      ? listOf(NodeList, child.nodeType === 11 ? child._m.kids.map(of) : [child])
      : null;
    quiet++;
    try {
      this.removeChild(old);
      this.insertBefore(child, next);
    } finally {
      quiet--;
    }
    if (observed)
      change({
        type: 'childList',
        target: this,
        addedNodes,
        removedNodes: listOf(NodeList, [old]),
        previousSibling,
        nextSibling: next
      });
    return old;
  }
  before(...children) {
    const parent = this.parentNode;
    if (!parent) return;
    const nodes = convert(children);
    let previous = this.previousSibling;
    while (previous && nodes.includes(previous)) previous = previous.previousSibling;
    const before = viable(previous ? previous.nextSibling : parent.firstChild, nodes);
    insertNodes(parent, nodes, before);
  }
  after(...children) {
    const parent = this.parentNode;
    if (!parent) return;
    const nodes = convert(children),
      before = viable(this.nextSibling, nodes);
    insertNodes(parent, nodes, before);
  }
  replaceWith(...children) {
    const parent = this.parentNode;
    if (!parent) return;
    const nodes = convert(children),
      before = viable(this.nextSibling, nodes);
    insertNodes(parent, nodes, before, this);
  }
  remove() {
    this.parentNode?.removeChild(this);
  }
  hasChildNodes() {
    return this._m.kids.length > 0;
  }
  contains(node) {
    for (let rec = node?._m; rec; rec = rec.up) if (rec === this._m) return true;
    return false;
  }
  getRootNode(options) {
    const composed = options?.composed;
    let rec = this._m;
    while (rec.up ?? (composed ? rec.host : null)) rec = rec.up ?? rec.host;
    return of(rec);
  }
  cloneNode(deep = false) {
    if (this.nodeType === 9) {
      const copy = !this._xml
        ? wrap(create('#document'))
        : this instanceof XMLDocument
          ? new XMLDocument(this._xml)
          : new Document();
      copy._declaration = this._declaration;
      copy._url = this._url;
      if (deep)
        for (const kid of this._m.kids.map(of))
          copy.append(
            kid.nodeType === 10
              ? docView.implementation.createDocumentType(kid.name, kid.publicId, kid.systemId)
              : kid.cloneNode(true)
          );
      return copy;
    }
    const cloned =
      this.nodeType === 4
        ? new CDATASection(create('#text', this.data))
        : this.nodeType === 7
          ? new ProcessingInstruction(create('#comment', this.data), this.target)
          : this.nodeType === 3
            ? docView.createTextNode(this.data)
            : this.nodeType === 8
              ? docView.createComment(this.data)
              : this.nodeType === 11
                ? docView.createDocumentFragment()
                : this.nodeType === 10
                  ? wrap(create('#doctype', own(this._m)))
                  : this.namespaceURI === XHTML && !this.prefix
                    ? wrap(create(this.localName))
                    : docView.createElementNS(this.namespaceURI, this._m.tag);
    if (this.nodeType === 1) {
      if (this._m.is) cloned._m.is = this._m.is;
      if (this._spaces) cloned._spaces = new Map(this._spaces);
      for (let i = 0, list = this._m.attrs.list; i < list.length; i += 2)
        cloned._setAttr(list[i], list[i + 1]);
      if (this._value !== undefined) setValue(cloned, this._value);
      if (this._files) {
        cloned._files = fileList([...this._files]);
        showFiles(cloned);
      }
      if (this._checked !== undefined) {
        setChecked(cloned, this._checked);
        cloned._dirty = this._dirty;
      }
      if (this._selected !== undefined) cloned._selected = this._selected;
      // As in the standard, a clonable shadow root is copied with its content, also without `deep`.
      const shadow = this._shadow;
      if (shadow?.clonable) {
        const root = cloned.attachShadow({
          mode: shadow.mode,
          delegatesFocus: shadow.delegatesFocus,
          slotAssignment: shadow.slotAssignment,
          clonable: true,
          serializable: shadow.serializable
        });
        for (const kid of shadow._m.kids) root.appendChild(of(kid).cloneNode(true));
      }
    }
    // Loop, not recursion: deep trees overflow the JavaScript stack. Fill each copy before it joins its parent.
    // Plain elements, texts and comments copy as records (op 10) and get wrappers only when read, so the namespace
    // that `wrap` infers must match. Other nodes clone through their wrappers. Templates clone their own content.
    // Entries: source record, its wrapper, copy record, copy wrapper, whether the copy is an SVG element.
    if (deep) {
      if (this._m.hasLoads) cloned._m.hasLoads = true;
      const nodes = [this._m, this, cloned._m, cloned, cloned instanceof SVGElement],
        starts = [],
        fast = !this._svg;
      for (let i = 0; i < nodes.length; i += 5) {
        starts.push(nodes.length);
        const rec = nodes[i],
          svg = nodes[i + 4];
        if (i && nodes[i + 1] instanceof HTMLTemplateElement) continue;
        for (const kid of rec.kids) {
          const tag = kid.tag,
            source = kid.ref?.deref(),
            inferred = tag === 'svg' || (svg && !integration.test(rec.tag));
          if (
            fast &&
            (((tag === '#text' || tag === '#comment') &&
              (!source || source.nodeType === 3 || source.nodeType === 8)) ||
              (tag[0] !== '#' &&
                !copied.test(tag) &&
                !definitions.has(tag) &&
                !(builtins && (kid.is || kid.attrs?.has('is'))) &&
                (!source ||
                  (source.namespaceURI === (inferred ? SVG : XHTML) && !source._spaces && !source._shadow?.clonable))))
          ) {
            const copy = records[create(tag, tag[0] === '#' ? own(kid) : '', kid.id)];
            if (kid.hasLoads) copy.hasLoads = true;
            if (kid.attrs?.size) {
              copy.attrs = new Attrs(kid.attrs.list.slice());
              const id = copy.attrs.get('id');
              if (id) idAdd(id, copy);
              if (namedTags.has(tag) && recNames(copy).length) namedOut++;
              if (tag === 'details') noteDetails(copy);
            }
            nodes.push(kid, null, copy, null, inferred);
          } else {
            const child = source ?? of(kid),
              clone = child.cloneNode(child instanceof HTMLTemplateElement);
            nodes.push(kid, child, clone._m, clone, clone instanceof SVGElement);
          }
        }
      }
      // A wrapped copy under a record copy links as a record too. Its parent wraps after the whole copy is linked,
      // so `wrap` infers the namespace from the right ancestors, and then holds it.
      const held = [];
      for (let i = nodes.length - 5; i >= 0; i -= 5) {
        const parent = nodes[i + 2],
          start = starts[i / 5],
          end = starts[i / 5 + 1] ?? nodes.length;
        if (start === end) continue;
        for (let j = start; j < end; j += 5) {
          const kid = nodes[j + 2];
          if (nodes[i + 3] && (nodes[j + 3] || parent.tag === 'select' || parent.tag === 'optgroup'))
            nodes[i + 3].appendChild(nodes[j + 3] ?? of(kid));
          else {
            kid.up = parent;
            kid.i = parent.kids.push(kid) - 1;
            op(2, parent.id, kid.id, -1);
            if (nodes[j + 3]) held.push(parent, nodes[j + 3]);
          }
        }
        relist(parent);
      }
      for (let i = 0; i < held.length; i += 2) hold(of(held[i]), held[i + 1]);
    }
    const Type = this.nodeType === 1 && definitionOf(cloned._m);
    if (Type) enqueue(cloned, Type);
    // A copy of template contents finds its inert document when it is read, as the contents do.
    if (this._template && !this._owner) cloned._template = this._template;
    else {
      const owner = this.ownerDocument;
      if (owner !== document) cloned._owner = owner;
    }
    return cloned;
  }
  isSameNode(other) {
    return this === other;
  }
  lookupNamespaceURI(prefix) {
    const type = this.nodeType,
      node =
        type === 9
          ? this.documentElement
          : type === 1
            ? this
            : type === 2
              ? this.ownerElement
              : type === 10 || type === 11
                ? null
                : this.parentElement;
    if (!node) return null;
    if (prefix === 'xml') return XML;
    if (prefix === 'xmlns') return XMLNS;
    for (let up = node; up; up = up.parentElement) {
      if ((up.prefix ?? null) === (prefix || null) && up.namespaceURI) return up.namespaceURI;
      const value = up._m.attrs.get(prefix ? 'xmlns:' + prefix : 'xmlns');
      if (value !== undefined) return value || null;
    }
    return null;
  }
  lookupPrefix(namespace) {
    if (!namespace) return null;
    for (
      let up = this.nodeType === 9 ? this.documentElement : this.nodeType === 1 ? this : this.parentElement;
      up;
      up = up.parentElement
    ) {
      if (up.namespaceURI === namespace && up.prefix) return up.prefix;
      for (const [key, value] of up._m.attrs)
        if (value === namespace && key.startsWith('xmlns:')) return key.slice(6);
    }
    return null;
  }
  isDefaultNamespace(namespace) {
    return this.lookupNamespaceURI(null) === (namespace || null);
  }
  isEqualNode(other) {
    if (!(other instanceof Node)) return false;
    for (const stack = [this._m, other._m]; stack.length;) {
      const b = stack.pop(),
        a = stack.pop();
      if (a.tag !== b.tag || a.kids.length !== b.kids.length) return false;
      if (!a.attrs) {
        // Processing instructions are comments with a wrapper that has their target.
        if (own(a) !== own(b) || (a.tag === '#comment' && a.ref?.deref()?.target !== b.ref?.deref()?.target))
          return false;
      } else {
        // As in the standard, elements compare their namespaces and prefixes, and attributes their namespaces and
        // local names, but not their prefixes.
        const x = of(a),
          y = of(b),
          key = (element, name) => {
            const space = element._spaces?.get(name);
            return space == null ? name : space + ' ' + name.slice(name.indexOf(':') + 1);
          };
        let values = null;
        if (x._spaces || y._spaces) {
          values = new Map();
          for (let i = 0, list = b.attrs.list; i < list.length; i += 2) values.set(key(y, list[i]), list[i + 1]);
        }
        if (
          x.namespaceURI !== y.namespaceURI ||
          x.prefix !== y.prefix ||
          a.attrs.size !== b.attrs.size ||
          a.attrs.list.some(
            (name, i) => !(i & 1) && (values ? values.get(key(x, name)) : b.attrs.get(name)) !== a.attrs.list[i + 1]
          )
        )
          return false;
      }
      for (let i = 0; i < a.kids.length; i++) stack.push(a.kids[i], b.kids[i]);
    }
    return true;
  }
  compareDocumentPosition(other) {
    if (this === other) return 0;
    const [a, b] = [this._m, other._m].map(rec => {
      const chain = [];
      for (; rec; rec = rec.up) chain.push(rec);
      return chain.reverse();
    });
    if (a[0] !== b[0]) return 1 | 32 | (a[0].id < b[0].id ? 4 : 2);
    let i = 0;
    while (a[i] && a[i] === b[i]) i++;
    if (i === a.length) return 4 | 16;
    if (i === b.length) return 2 | 8;
    return index(a[i]) < index(b[i]) ? 4 : 2;
  }
  normalize() {
    for (const child of this._m.kids.map(of)) {
      if (child.nodeType !== 3) {
        child.normalize();
        continue;
      }
      if (child.parentNode !== this) continue;
      if (!child.length) {
        child.remove();
        continue;
      }
      for (let next = child.nextSibling; next?.nodeType === 3; next = child.nextSibling) {
        const length = child.length,
          at = index(next._m);
        // Like Chrome, an empty text node only goes away: no data record, and no range moves into the text before.
        if (!next.length) {
          next.remove();
          continue;
        }
        child.appendData(next.data);
        if (anchors.size) {
          each(next._m, range => shift(range, next._m, always, child, o => o + length));
          each(this._m, range =>
            shift(
              range,
              this._m,
              o => o === at,
              child,
              () => length
            )
          );
        }
        next.remove();
      }
    }
  }
  addEventListener(name, fn, options = false) {
    if (fn != null && typeof fn !== 'function' && typeof fn !== 'object') throw new TypeError('Invalid event listener');
    const dictionary = typeof options === 'object' && options !== null,
      capture = dictionary ? !!options.capture : !!options,
      once = dictionary && !!options.once,
      passive = dictionary ? options.passive : undefined,
      abortSignal = dictionary ? options.signal : undefined;
    if (abortSignal !== undefined && !(abortSignal instanceof AbortSignal)) throw new TypeError('Invalid abort signal');
    if (fn == null || abortSignal?.aborted) return;
    name = String(name);
    let listeners = events.get(this);
    if (!listeners) events.set(this, (listeners = new Map()));
    const list = listeners.get(name) ?? [];
    if (list.some(item => item.fn === fn && item.capture === capture)) return;
    const scroll = name === 'wheel' || name === 'mousewheel' || name === 'touchstart' || name === 'touchmove';
    if (name === 'wheel' && !wheeling++) call('dom.wheel', true);
    if (name === 'animationiteration' && !iterating) {
      iterating = true;
      call('dom.iterations');
    }
    const item = {
      fn,
      capture,
      once,
      passive: !!(
        passive ??
        (scroll &&
          (this === globalThis ||
            this === document ||
            this === docView.documentElement ||
            this === docView.body))
      ),
      signal: abortSignal,
      abort: null
    };
    list.push(item);
    listeners.set(name, list);
    if (name === 'wheel') wheelGone.register(item, null, item);
    if (abortSignal) {
      item.abort = abortListener(name, new WeakRef(listeners), new WeakRef(item));
      abortSignal.addEventListener('abort', item.abort, { once: true });
      abortGone.register(item, [new WeakRef(abortSignal), item.abort]);
    }
  }
  removeEventListener(name, fn, options = false) {
    name = String(name);
    const capture = typeof options === 'object' && options !== null ? !!options.capture : !!options,
      listeners = events.get(this),
      list = listeners?.get(name),
      item = list?.find(item => item.fn === fn && item.capture === capture);
    if (!item) return;
    item.signal?.removeEventListener('abort', item.abort);
    listeners.set(
      name,
      list.filter(other => other !== item)
    );
    if (name === 'wheel') wheelRemoved(item);
  }
  dispatchEvent(event) {
    if (!(event instanceof Event)) throw new TypeError('Expected an Event');
    const state = eventState(event);
    if (state.uninitialized) throw new DOMException('The event is not initialized', 'InvalidStateError');
    if (!state.dispatching) state.trusted = false;
    return event.type === 'click' && event instanceof MouseEvent
      ? activateClick(this, event)
      : dispatch(this, event);
  }
}
Object.setPrototypeOf(Node.prototype, EventTarget.prototype);
Object.setPrototypeOf(Node, EventTarget);
for (const [name, value] of Object.entries({
  ELEMENT_NODE: 1,
  ATTRIBUTE_NODE: 2,
  TEXT_NODE: 3,
  CDATA_SECTION_NODE: 4,
  ENTITY_REFERENCE_NODE: 5,
  ENTITY_NODE: 6,
  PROCESSING_INSTRUCTION_NODE: 7,
  COMMENT_NODE: 8,
  DOCUMENT_NODE: 9,
  DOCUMENT_TYPE_NODE: 10,
  DOCUMENT_FRAGMENT_NODE: 11,
  NOTATION_NODE: 12,
  DOCUMENT_POSITION_DISCONNECTED: 1,
  DOCUMENT_POSITION_PRECEDING: 2,
  DOCUMENT_POSITION_FOLLOWING: 4,
  DOCUMENT_POSITION_CONTAINS: 8,
  DOCUMENT_POSITION_CONTAINED_BY: 16,
  DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC: 32
})) {
  Node[name] = value;
  Node.prototype[name] = value;
}
// The pre-insert validity and replace checks of the DOM standard, in their order. `ref` is the record of the
// reference child, or of the replaced child with `replace`.
const checkInsert = (parent, node, ref, replace) => {
  const type = parent.nodeType,
    kind = node.nodeType,
    rec = parent._m;
  if (type !== 1 && type !== 9 && type !== 11) throw new DOMException('Invalid parent', 'HierarchyRequestError');
  for (let up = rec; up; up = up.up ?? up.host)
    if (up === node._m) throw new DOMException('Cannot create a DOM cycle', 'HierarchyRequestError');
  if (ref && ref.up !== rec) throw new DOMException('Reference is not a child', 'NotFoundError');
  if (kind === 9 || kind === 2 || ((kind === 3 || kind === 4) && type === 9) || (kind === 10 && type !== 9))
    throw new DOMException('Invalid child', 'HierarchyRequestError');
  if (type !== 9 || kind === 3 || kind === 4 || kind === 7 || kind === 8) return;
  const kids = rec.kids,
    at = ref ? index(ref) : kids.length,
    element = kid => kid.tag[0] !== '#',
    elements = kids.some(kid => element(kid) && !(replace && kid === ref)),
    doctypeAfter = kids.some((kid, i) => kid.tag === '#doctype' && (replace ? i > at : i >= at));
  let bad;
  if (kind === 11) {
    const count = node._m.kids.filter(element).length;
    bad =
      count > 1 ||
      node._m.kids.some(kid => kid.tag === '#text') ||
      (count === 1 && (elements || doctypeAfter));
  } else if (kind === 1) bad = elements || doctypeAfter;
  else
    bad =
      kids.some(kid => kid.tag === '#doctype' && !(replace && kid === ref)) ||
      kids.some((kid, i) => element(kid) && i < at);
  if (bad) throw new DOMException('A document has one doctype and one element', 'HierarchyRequestError');
};
class Attr extends Node {
  constructor(ownerElement, name, value, namespace = ownerElement?._spaces?.get(name) ?? null) {
    super(null, '#attr');
    const colon = namespace === null ? -1 : name.indexOf(':');
    this.ownerElement = ownerElement;
    this.name = this._nodeName = name;
    this.namespaceURI = namespace;
    this.prefix = colon < 0 ? null : name.slice(0, colon);
    this.localName = name.slice(colon + 1);
    this.specified = true;
    this._value = value;
  }
  get value() {
    return this.ownerElement?._m.attrs.get(this.name) ?? this._value;
  }
  set value(value) {
    this._value = String(value);
    this.ownerElement?._setAttr(this.name, this._value);
  }
  get nodeValue() {
    return this.value;
  }
  set nodeValue(value) {
    this.value = value ?? '';
  }
  get textContent() {
    return this.value;
  }
  set textContent(value) {
    this.value = value ?? '';
  }
  get ownerDocument() {
    return this.ownerElement?.ownerDocument ?? this._owner ?? document;
  }
  getRootNode() {
    return this;
  }
  cloneNode() {
    return owned(this.ownerDocument, new Attr(null, this.name, this.value, this.namespaceURI));
  }
  isEqualNode(other) {
    return (
      other instanceof Attr &&
      other.namespaceURI === this.namespaceURI &&
      other.localName === this.localName &&
      other.value === this.value
    );
  }
}
class CharacterData extends Node {
  get data() {
    return own(this._m);
  }
  set data(value) {
    this.replaceData(0, this.length, value === null ? '' : String(value));
  }
  get length() {
    return this.data.length;
  }
  substringData(offset, count) {
    if (arguments.length < 2) throw new TypeError('substringData() needs an offset and a count');
    offset >>>= 0;
    const value = this.data;
    if (offset > value.length) throw new DOMException('Invalid offset', 'IndexSizeError');
    return value.slice(offset, offset + (count >>> 0));
  }
  appendData(data) {
    if (!arguments.length) throw new TypeError('appendData() needs data');
    this.replaceData(this.length, 0, data);
  }
  deleteData(offset, count) {
    if (arguments.length < 2) throw new TypeError('deleteData() needs an offset and a count');
    this.replaceData(offset, count, '');
  }
  insertData(offset, data) {
    if (arguments.length < 2) throw new TypeError('insertData() needs an offset and data');
    this.replaceData(offset, 0, data);
  }
  replaceData(offset, count, data) {
    if (arguments.length < 3) throw new TypeError('replaceData() needs an offset, a count and data');
    const rec = this._m,
      value = own(rec);
    offset >>>= 0;
    data = String(data);
    if (offset > value.length) throw new DOMException('Invalid offset', 'IndexSizeError');
    count = Math.min(count >>> 0, value.length - offset);
    const next = value.slice(0, offset) + data + value.slice(offset + count);
    if (next !== value) {
      rec.text = next;
      if (looseRanges) shape++;
      op(1, this._id, next);
      if (requiredSelects && this.nodeType === 3) optionsChanged(rec.up);
    }
    if (anchors.size)
      each(
        rec,
        range =>
          shift(
            range,
            rec,
            at => at > offset && at <= offset + count,
            this,
            () => offset
          ) |
          shift(
            range,
            rec,
            at => at > offset + count,
            this,
            at => at + data.length - count
          )
      );
    if (observers.size) change({ type: 'characterData', target: this, oldValue: value });
  }
}
class Text extends CharacterData {
  constructor(data = '', tag) {
    super(tag === '#text' && typeof data === 'number' ? data : create('#text', String(data)), '#text');
  }
  splitText(offset) {
    offset >>>= 0;
    const value = this.data;
    if (offset > value.length) throw new DOMException('Invalid offset', 'IndexSizeError');
    const other = docView.createTextNode(value.slice(offset)),
      parent = this.parentNode;
    if (parent) {
      parent.insertBefore(other, this.nextSibling);
      const at = index(this._m);
      if (anchors.size) {
        each(this._m, range =>
          shift(
            range,
            this._m,
            o => o > offset,
            other,
            o => o - offset
          )
        );
        each(parent._m, range =>
          shift(
            range,
            parent._m,
            o => o === at + 1,
            parent,
            o => o + 1
          )
        );
      }
    }
    this.replaceData(offset, value.length - offset, '');
    return other;
  }
  get wholeText() {
    let node = this,
      text = '';
    while (node.previousSibling?.nodeType === 3) node = node.previousSibling;
    for (; node?.nodeType === 3; node = node.nextSibling) text += node.data;
    return text;
  }
}
// XML documents hold these as text and comments with another wrapper, which the tree keeps.
class CDATASection extends Text {
  constructor(id) {
    super(id, '#text');
    this._nodeType = 4;
    this._nodeName = '#cdata-section';
  }
}
class Comment extends CharacterData {
  constructor(data = '', tag) {
    super(tag === '#comment' && typeof data === 'number' ? data : create('#comment', String(data)), '#comment');
  }
}
class ProcessingInstruction extends CharacterData {
  constructor(id, target) {
    super(id, '#comment');
    this._nodeType = 7;
    this._nodeName = this.target = target;
  }
}
class DocumentType extends Node {
  constructor(id, tag) {
    super(id, tag);
    this._nodeName = this.name;
  }
  get name() {
    return own(this._m).split('\0')[0];
  }
  get publicId() {
    return own(this._m).split('\0')[1] ?? '';
  }
  get systemId() {
    return own(this._m).split('\0')[2] ?? '';
  }
  get textContent() {
    return null;
  }
  set textContent(_) {}
  get nodeValue() {
    return null;
  }
  set nodeValue(_) {}
}
