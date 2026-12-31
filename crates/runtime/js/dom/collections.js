class List extends Array {
  static get [Symbol.species]() {
    return Array;
  }
  item(index) {
    return this[index >>> 0] ?? null;
  }
  toString() {
    return Object.prototype.toString.call(this);
  }
}
class NodeList extends List {}
// Lists give these to the runtime's own code, as a property of the page can hide a method.
const raw = Symbol(),
  lookup = Symbol(),
  owner = Symbol();
class HTMLCollection extends List {
  namedItem(name) {
    if (name === '') return null;
    for (const element of this[raw] ?? this)
      if (
        element._m.attrs.get('id') === name ||
        (element.namespaceURI === XHTML && element._m.attrs.get('name') === name)
      )
        return element;
    return null;
  }
}
// Other live lists are proxies that look for their nodes again after a change of what they read: elements with some
// tags or classes below a root, and some attributes. Only lists that are up to date wait for changes, by what they
// read and by their root, or under null without one.
let readers = 0,
  readersLimit = 1024,
  nameShape = 0;
const tagReaders = new Map(),
  classReaders = new Map(),
  attrReaders = new Map(),
  readAttrs = /^(id|name|type|form|for|href)$/;
// Lists of elements by tag or class only lose `gone`, an element that leaves the tree.
const wakeSet = (roots, root, gone) => {
  const set = roots.get(root);
  if (!set) return;
  readers -= set.size;
  for (const ref of set) {
    const reader = ref.deref();
    if (reader && gone && reader.reads.drops && !reader.stale) {
      reader.drop(gone);
      continue;
    }
    if (reader) reader.stale = true;
    set.delete(ref);
  }
  if (set.size) readers += set.size;
  else roots.delete(root);
};
const wake = (roots, at, gone) => {
  if (!roots?.size) return;
  wakeSet(roots, null, gone);
  for (let rec = at; rec && roots.size; rec = rec.up) wakeSet(roots, rec, gone);
};
const wakeAll = () => {
  for (const map of [tagReaders, classReaders])
    for (const roots of map.values()) for (const root of [...roots.keys()]) wakeSet(roots, root);
};
const noteClasses = (rec, old, value) => {
  const before = old ? old.split(/[\t\n\f\r ]+/) : [],
    after = value ? value.split(/[\t\n\f\r ]+/) : [];
  for (const name of before)
    if (classReaders.has(name) && !after.includes(name)) wake(classReaders.get(name), rec);
  for (const name of after)
    if (classReaders.has(name) && !before.includes(name)) wake(classReaders.get(name), rec);
};
const noteNode = (rec, parent, leaves) => {
  const gone = leaves ? rec : null;
  if (!parent || rec.tag[0] === '#') return;
  wake(tagReaders.get(rec.tag), parent, gone);
  wake(tagReaders.get('*'), parent, gone);
  if (rec.tag.includes('-')) wake(tagReaders.get('-'), parent);
  if (classReaders.size) {
    const value = rec.attrs.get('class');
    if (value) for (const name of value.split(/[\t\n\f\r ]+/)) wake(classReaders.get(name), parent, gone);
  }
};
// A node that joins or leaves `parent`. A big subtree counts as a change of everything.
const noteTree = (kid, parent, leaves = false) => {
  if (!kid.kids.length) return noteNode(kid, parent, leaves);
  const stack = [kid];
  for (let count = 0; stack.length; count++) {
    if (count === 64) return wakeAll();
    const rec = stack.pop();
    noteNode(rec, parent, leaves);
    for (const kid of rec.kids) stack.push(kid);
  }
};
const reserved = new Map();
class Live {
  constructor(read, reads, named) {
    this.read = read;
    this.reads = reads;
    this.version = 0;
    this.ref = this.list = null;
    this.named = named;
    this.stale = true;
    this.names = null;
    this.namesAt = 0;
  }
  drop(rec) {
    const list = this.list,
      last = list.length - 1;
    if (last < 0) return;
    const at =
      list[0]._m === rec ? 0 : list[last]._m === rec ? last : list.findIndex(node => node._m === rec);
    if (at >= 0) {
      if (at === last) list.length = last;
      else cut(list, at);
      this.names = null;
    }
  }
  sync(list) {
    if (this.reads ? this.stale : this.version !== version || this.stale) {
      if (!this.reads) this.version = version;
      this.stale = false;
      this.names = null;
      this.list = list;
      if (this.reads) waitFor(this, this.reads);
      const found = this.read();
      list.length = found.length;
      for (let i = 0; i < found.length; i++) if (list[i] !== found[i]) list[i] = found[i];
    }
    return list;
  }
  // The elements by `id` and `name`. Like the properties of the browser's lists, they hide nothing but array methods.
  byName(list, key, hidden = false) {
    const code = typeof key === 'string' && this.named ? key.charCodeAt(0) : 48;
    if (code >= 48 && code <= 57) return undefined;
    if (!hidden) {
      let own = reserved.get(Object.getPrototypeOf(list));
      if (!own) {
        own = new Set(Object.getOwnPropertyNames(Object.prototype).concat('length'));
        for (
          let type = Object.getPrototypeOf(list);
          type !== Array.prototype;
          type = Object.getPrototypeOf(type)
        )
          for (const name of Object.getOwnPropertyNames(type)) own.add(name);
        reserved.set(Object.getPrototypeOf(list), own);
      }
      if (own.has(key)) return undefined;
    }
    if (!this.names || this.namesAt !== nameShape) {
      this.names = new Map();
      this.namesAt = nameShape;
      for (const node of list)
        for (const name of new Set([
          node._m.attrs.get('id'),
          node.namespaceURI === XHTML ? node._m.attrs.get('name') : ''
        ]))
          if (name) {
            const found = this.names.get(name);
            if (found) found.push(node);
            else this.names.set(name, [node]);
          }
    }
    const found = this.names.get(key);
    return found && (found.length > 1 ? this.named(key, found) : found[0]);
  }
  get(list, key) {
    if (!this.reads || this.stale) this.sync(list);
    if (typeof key === 'string') {
      const code = key.charCodeAt(0);
      if ((code >= 48 && code <= 57) || key === 'length') return list[key];
      return this.byName(list, key) ?? list[key];
    }
    if (key === raw) return list;
    if (key === lookup) return name => this.byName(list, name, true);
    return list[key];
  }
  has(list, key) {
    this.sync(list);
    return key in list || this.byName(list, key) !== undefined;
  }
  set(list, key, value) {
    list[key] = value;
    return true;
  }
  ownKeys(list) {
    this.byName(this.sync(list), 'x');
    return [
      ...new Set(
        Reflect.ownKeys(list)
          .filter(key => key !== owner)
          .concat(this.names ? [...this.names.keys()].filter(key => this.byName(list, key)) : [])
      )
    ];
  }
  getOwnPropertyDescriptor(list, key) {
    this.sync(list);
    const own = Reflect.getOwnPropertyDescriptor(list, key);
    if (own) return own;
    const value = this.byName(list, key);
    return value && { value, configurable: true, enumerable: false, writable: false };
  }
}
const collections = new WeakMap(),
  first = (_, found) => found[0];
// Collected lists must not keep their roots, which can be whole documents.
const pruneReaders = () => {
  readers = 0;
  for (const map of [tagReaders, classReaders, attrReaders])
    for (const [key, roots] of map) {
      for (const [root, set] of roots) {
        for (const ref of set) if (!ref.deref()) set.delete(ref);
        readers += set.size;
        if (!set.size) roots.delete(root);
      }
      if (!roots.size) map.delete(key);
    }
  readersLimit = Math.max(1024, readers * 2);
};
const waitFor = (reader, { root = null, tags = [], classes = [], attrs = [] }) => {
  const ref = (reader.ref ??= new WeakRef(reader));
  for (const [map, keys] of [
    [tagReaders, tags],
    [classReaders, classes],
    [attrReaders, attrs]
  ])
    for (const key of keys) {
      let roots = map.get(key);
      if (!roots) map.set(key, (roots = new Map()));
      let set = roots.get(root);
      if (!set) roots.set(root, (set = new Set()));
      readers -= set.size;
      set.add(ref);
      readers += set.size;
    }
  if (readers > readersLimit) pruneReaders();
};
// The live list `key` of a node, the same one while the page holds it. It reads everything without `reads`.
const live = (node, key, Type, read, reads, named = first, handler = Live) => {
  let lists = collections.get(node);
  if (!lists) collections.set(node, (lists = new Map()));
  let list = lists.get(key)?.deref();
  if (!list) {
    if (lists.size >= (lists.limit ?? 32)) {
      for (const [key, ref] of lists) if (!ref.deref()) lists.delete(key);
      lists.limit = Math.max(32, lists.size * 2);
    }
    const items = listOf(Type, []),
      reader = new handler(read, reads, named);
    items[owner] = node;
    list = new Proxy(items, reader);
    lists.set(key, new WeakRef(list));
  }
  return list;
};
const all = (root, test) => {
  const found = [];
  find(root, rec => {
    if (rec.tag[0] !== '#' && test(rec)) found.push(of(rec));
    return false;
  });
  return found;
};
// Named access on `document`, as in Chrome: forms, embeds and iframes by name, objects by name and id, and images by
// name, and by id when they have a name. Each name of such an element in the document tree is an own accessor of
// `document`, so other reads of `document` stay plain reads. `namedIn` holds these elements in the document tree,
// and `namedOut` counts the others, so a tree change looks for them only when it can move one.
// WARNING: a name must not hide an internal field of the document, so names of its first own properties and names that
// start with `_` are skipped.
let namedOut = 0,
  namedDoc = null,
  namedSkip = null,
  namedPending = null,
  docView = null;
// WARNING: page names hide the members of `document`. The runtime reads the document through `docView`, or
// `real(node)` when the node can be the document.
const real = node => (node === namedDoc ? docView : node);
const namedTags = new Set(['form', 'img', 'embed', 'object', 'iframe']),
  namedIn = new Set(),
  docNames = new Map();
const namedKeys = (tag, name, id) => {
  name ||= '';
  id = tag === 'object' || (tag === 'img' && name) ? id || '' : '';
  return id && id !== name ? (name ? [id, name] : [id]) : name ? [name] : [];
};
const recNames = rec =>
  rec.attrs !== noAttrs && (rec.ref?.deref()?.namespaceURI ?? XHTML) === XHTML
    ? namedKeys(rec.tag, rec.attrs.get('name'), rec.attrs.get('id'))
    : [];
const inDocument = rec => {
  while (rec.up) if ((rec = rec.up).tag === 'template') return false;
  return rec === records[0];
};
// A document without a window, as from `DOMParser`, is not the page.
const inPage = rec => {
  while (rec.up ?? rec.host) rec = rec.up ?? rec.host;
  return rec === records[0];
};
const treeOrder = list => {
  const paths = new Map();
  for (const rec of list) {
    const path = [];
    for (let up = rec; up.up; up = up.up) path.push(index(up));
    paths.set(rec, path.reverse());
  }
  return list
    .slice()
    .sort((a, b) => {
      const x = paths.get(a),
        y = paths.get(b);
      for (let i = 0; ; i++) if (x[i] !== y[i]) return (x[i] ?? -1) - (y[i] ?? -1);
    })
    .map(of);
};
const namedRead = key => {
  const at = docNames.get(key);
  return Array.isArray(at) ? treeOrder(at) : at ? [of(at)] : [];
};
const nameSkipped = key => (key[0] === '_' && key !== '__proto__') || namedSkip.has(key);
const nameShow = (rec, key) => {
  const at = docNames.get(key);
  if (Array.isArray(at)) at.includes(rec) || at.push(rec);
  else if (at) at !== rec && docNames.set(key, [at, rec]);
  else {
    docNames.set(key, rec);
    if (!nameSkipped(key))
      Reflect.defineProperty(namedDoc, key, {
        configurable: true,
        enumerable: true,
        get() {
          const at = docNames.get(key);
          if (Array.isArray(at)) return live(namedDoc, '\0named ' + key, HTMLCollection, () => namedRead(key));
          return at && (at.tag === 'iframe' ? (of(at).contentWindow ?? of(at)) : of(at));
        },
        set(value) {
          Object.defineProperty(namedDoc, key, { value, writable: true, enumerable: true, configurable: true });
        }
      });
  }
};
const nameHide = (rec, key) => {
  const at = docNames.get(key);
  if (at === rec) {
    docNames.delete(key);
    if (!nameSkipped(key)) Reflect.deleteProperty(namedDoc, key);
  } else if (Array.isArray(at) && at.includes(rec)) {
    at.splice(at.indexOf(rec), 1);
    if (at.length === 1) docNames.set(key, at[0]);
  }
};
// Elements that the parser made, in tree order.
const namedLoaded = list => {
  if (!namedDoc) return void (namedPending = (namedPending ?? []).concat(list));
  for (const rec of list) {
    const keys = recNames(rec);
    if (!keys.length) continue;
    if (!inDocument(rec)) namedOut++;
    else {
      namedIn.add(rec);
      for (const key of keys) nameShow(rec, key);
    }
  }
};
// `kid` moves under `parent`, or leaves its parent.
const namedMove = (kid, parent, leaves) => {
  if (kid.tag[0] === '#') return;
  let inside = null;
  if (namedIn.size && kid.up) {
    if (namedIn.size < 16) {
      for (const rec of namedIn)
        for (let up = rec; up; up = up.up)
          if (up === kid) {
            (inside ??= []).push(rec);
            break;
          }
    } else if (inDocument(kid)) {
      const under = rec => void (namedIn.has(rec) && (inside ??= []).push(rec));
      under(kid);
      find(kid, under);
    }
  }
  if (!inside && (!namedOut || (kid.up && inDocument(kid)))) return;
  const now = !leaves && parent.tag !== 'template' && inDocument(parent);
  if (inside) {
    if (!now)
      for (const rec of inside) {
        for (const key of recNames(rec)) nameHide(rec, key);
        namedIn.delete(rec);
        namedOut++;
      }
    return;
  }
  if (!now) return;
  const show = rec => {
    const keys = namedTags.has(rec.tag) ? recNames(rec) : [];
    if (!keys.length) return;
    namedIn.add(rec);
    namedOut--;
    for (const key of keys) nameShow(rec, key);
  };
  show(kid);
  find(kid, show);
};
const namedAttr = (element, name, oldValue) => {
  const rec = element._m,
    attrs = rec.attrs;
  if (element.namespaceURI !== XHTML) return;
  const after = namedKeys(rec.tag, attrs.get('name'), attrs.get('id')),
    before = namedKeys(
      rec.tag,
      name === 'name' ? oldValue : attrs.get('name'),
      name === 'id' ? oldValue : attrs.get('id')
    );
  if (!before.length && !after.length) return;
  if (!(before.length ? namedIn.has(rec) : inDocument(rec))) {
    if (!before.length) namedOut++;
    else if (!after.length) namedOut--;
    return;
  }
  for (const key of before) if (!after.includes(key)) nameHide(rec, key);
  for (const key of after) if (!before.includes(key)) nameShow(rec, key);
  if (after.length) namedIn.add(rec);
  else namedIn.delete(rec);
};
class NamedNodeMap {
  constructor() {
    throw new TypeError('Illegal constructor');
  }
  get [Symbol.toStringTag]() {
    return 'NamedNodeMap';
  }
  get length() {
    return this[owner]._m.attrs.size;
  }
  item(index) {
    const element = this[owner], name = element._m.attrs.list[2 * (index >>> 0)];
    return name === undefined ? null : attrNode(element, name);
  }
  [Symbol.iterator]() {
    return Array.prototype.values.call(this);
  }
  getNamedItem(name) {
    return this[owner].getAttributeNode(name);
  }
  getNamedItemNS(namespace, local) {
    return this[owner].getAttributeNodeNS(namespace, local);
  }
  setNamedItem(attr) {
    return this[owner].setAttributeNode(attr);
  }
  setNamedItemNS(attr) {
    return this[owner].setAttributeNodeNS(attr);
  }
  removeNamedItem(name) {
    const element = this[owner];
    return element.removeAttributeNode(element.getAttributeNode(name));
  }
  removeNamedItemNS(namespace, local) {
    const element = this[owner];
    return element.removeAttributeNode(element.getAttributeNodeNS(namespace, local));
  }
}
const mapAttr = (map, key, read = false) => {
  if (typeof key !== 'string' || key in map) return;
  const index = tokenIndex(key);
  if (index >= 0) return NamedNodeMap.prototype.item.call(map, index) ?? undefined;
  const element = map[owner];
  if (element._m.attrs.has(key) && (read || attrName(element, key) === key)) return attrNode(element, key);
  if (read) return element.getAttributeNode(key) ?? undefined;
};
const attributeMap = {
  get(map, key, receiver) {
    return mapAttr(map, key, true) ?? Reflect.get(map, key, receiver);
  },
  set(map, key, value, receiver) {
    return tokenIndex(key) >= 0 || !!mapAttr(map, key) || Reflect.set(map, key, value, receiver);
  },
  has(map, key) {
    return key in map || !!mapAttr(map, key);
  },
  ownKeys(map) {
    const element = map[owner], names = element._m.attrs.keys();
    return [...new Set([
      ...names.map((_, i) => String(i)),
      ...Reflect.ownKeys(map).filter(key => key !== owner),
      ...names.filter(key => attrName(element, key) === key)
    ])];
  },
  getOwnPropertyDescriptor(map, key) {
    const value = mapAttr(map, key);
    return value
      ? { value, configurable: true, enumerable: tokenIndex(key) >= 0, writable: false }
      : Reflect.getOwnPropertyDescriptor(map, key);
  },
  defineProperty(map, key, desc) {
    return tokenIndex(key) < 0 && !mapAttr(map, key) && Reflect.defineProperty(map, key, desc);
  },
  deleteProperty(map, key) {
    return !mapAttr(map, key) && Reflect.deleteProperty(map, key);
  },
  preventExtensions() {
    return false;
  }
};
class DOMRectList extends List {}
const badAttr = name => {
  if (!name || /[\0\t\n\f\r />=]/.test(name))
    throw new DOMException(`'${name}' is not a valid attribute name`, 'InvalidCharacterError');
  return name;
};
const attrNode = (element, name) => {
  const nodes = (element._attrs ??= new Map());
  let attr = nodes.get(name);
  if (attr?.ownerElement !== element)
    nodes.set(name, (attr = new Attr(element, name, element._m.attrs.get(name))));
  return attr;
};
const token = value => {
  value = String(value);
  if (!value) throw new DOMException('Token is empty', 'SyntaxError');
  if (/[\t\n\f\r ]/.test(value)) throw new DOMException('Token contains whitespace', 'InvalidCharacterError');
  return value;
};
const tokens = list => {
  const value = list.value;
  if (value !== list._source) {
    list._source = value;
    list._tokens = [...new Set(value.split(/[\t\n\f\r ]+/).filter(Boolean))];
  }
  return list._tokens;
};
// Keep the parsed tokens of an own write, so the next read does not split the value again.
const setTokens = (list, next) => {
  const value = next.join(' ');
  list.value = value;
  list._source = value;
  list._tokens = next;
};
const tokenIndex = key => {
  if (typeof key !== 'string') return -1;
  const i = +key;
  return i >>> 0 === i && String(i) === key ? i : -1;
};
const indexed = {
  get(list, key, receiver) {
    const i = tokenIndex(key);
    return i < 0 ? Reflect.get(list, key, receiver) : tokens(list)[i];
  },
  has(list, key) {
    const i = tokenIndex(key);
    return i < 0 ? Reflect.has(list, key) : i < tokens(list).length;
  },
  // As in browsers, the own keys are the indexes, and the fields of the list stay hidden.
  ownKeys(list) {
    return tokens(list)
      .map((_, i) => String(i))
      .concat(Reflect.ownKeys(list).filter(key => typeof key !== 'string' || key[0] !== '_'));
  },
  getOwnPropertyDescriptor(list, key) {
    const i = tokenIndex(key);
    if (i < 0) return typeof key === 'string' && key[0] === '_' ? undefined : Reflect.getOwnPropertyDescriptor(list, key);
    const value = tokens(list)[i];
    return value === undefined ? undefined : { value, writable: false, enumerable: true, configurable: true };
  }
};
// Resolve the list once per method to avoid repeated proxy traps.
const rawLists = new WeakMap(),
  rawList = list => rawLists.get(list) ?? list;
class DOMTokenList {
  constructor(element, name) {
    this._element = element;
    this._name = name;
    this._source = null;
    this._tokens = null;
    const proxy = new Proxy(this, indexed);
    rawLists.set(proxy, this);
    return proxy;
  }
  get value() {
    const list = rawList(this);
    return list._element.getAttribute(list._name) ?? '';
  }
  set value(value) {
    const list = rawList(this);
    list._element.setAttribute(list._name, value);
  }
  get length() {
    return tokens(rawList(this)).length;
  }
  item(index) {
    return tokens(rawList(this))[index >>> 0] ?? null;
  }
  contains(value) {
    return tokens(rawList(this)).includes(String(value));
  }
  add(...values) {
    const list = rawList(this),
      next = tokens(list).slice();
    for (const value of values.map(token)) if (!next.includes(value)) next.push(value);
    if (next.length || list._element.hasAttribute(list._name)) setTokens(list, next);
  }
  remove(...values) {
    const list = rawList(this);
    values = values.map(token);
    const next = tokens(list).filter(value => !values.includes(value));
    if (next.length || list._element.hasAttribute(list._name)) setTokens(list, next);
  }
  toggle(value, force) {
    const list = rawList(this);
    value = token(value);
    const now = tokens(list),
      has = now.includes(value),
      add = force === undefined ? !has : !!force;
    // As in the DOM standard, a toggle that changes no token does not write the attribute.
    if (add !== has) setTokens(list, add ? [...now, value] : now.filter(item => item !== value));
    return add;
  }
  replace(old, value) {
    const list = rawList(this);
    old = String(old);
    value = String(value);
    if (!old || !value) throw new DOMException('Token is empty', 'SyntaxError');
    old = token(old);
    value = token(value);
    const next = tokens(list).slice(),
      index = next.indexOf(old);
    if (index < 0) return false;
    next[index] = value;
    setTokens(list, [...new Set(next)]);
    return true;
  }
  supports() {
    if (rawList(this)._name !== 'rel') throw new TypeError('DOMTokenList has no supported tokens');
    return true;
  }
  forEach(fn, thisArg) {
    tokens(rawList(this)).forEach((value, index) => fn.call(thisArg, value, index, this));
  }
  keys() {
    return tokens(rawList(this)).keys();
  }
  values() {
    return tokens(rawList(this)).values();
  }
  entries() {
    return tokens(rawList(this)).entries();
  }
  [Symbol.iterator]() {
    return this.values();
  }
  toString() {
    return rawList(this).value;
  }
}
