const internal = globalThis.__omappInternal;
const host = globalThis.__omappDOM,
  scriptsEnabled = globalThis.__omappScripts,
  remoteScripts = globalThis.__omappRemoteScripts,
  eventState = globalThis.__omappEventState,
  droppedFiles = globalThis.__omappFiles,
  blobs = globalThis.__omappBlobs,
  drainMicrotasks = globalThis.__omappDrain,
  watchRef = globalThis.__omappWatchRef,
  microtask = queueMicrotask,
  json = JSON.parse;
delete globalThis.__omappDOM;
delete globalThis.__omappScripts;
delete globalThis.__omappRemoteScripts;
delete globalThis.__omappEventState;
delete globalThis.__omappFiles;
delete globalThis.__omappBlobs;
delete globalThis.__omappDrain;
delete globalThis.__omappWatchRef;
// Flush dom.batch before any other host call that reads or changes the page. Replace shared noAttrs and noKids.
// Never mutate them.
class Attrs {
  constructor(list = []) {
    this.list = list;
  }
  get size() {
    return this.list.length / 2;
  }
  get(name) {
    const list = this.list;
    for (let i = 0; i < list.length; i += 2) if (list[i] === name) return list[i + 1];
  }
  has(name) {
    const list = this.list;
    for (let i = 0; i < list.length; i += 2) if (list[i] === name) return true;
    return false;
  }
  set(name, value) {
    const list = this.list;
    for (let i = 0; i < list.length; i += 2)
      if (list[i] === name) {
        list[i + 1] = value;
        return this;
      }
    list.push(name, value);
    return this;
  }
  delete(name) {
    const list = this.list;
    for (let i = 0; i < list.length; i += 2)
      if (list[i] === name) {
        list.splice(i, 2);
        return true;
      }
    return false;
  }
  keys() {
    return this.list.filter((_, i) => !(i & 1));
  }
  *[Symbol.iterator]() {
    const list = this.list;
    for (let i = 0; i < list.length; i += 2) yield [list[i], list[i + 1]];
  }
}
const noAttrs = new Attrs(),
  noKids = Object.freeze([]);
class Record {
  constructor(id, tag, text) {
    this.id = id;
    this.tag = tag;
    this.text = text;
    this.attrs = tag[0] === '#' ? null : noAttrs;
    this.up = null;
    this.kids = tag === '#text' || tag === '#comment' ? noKids : [];
    this.i = 0;
    this.shadow = null;
    this.host = null;
    this.ref = null;
    this.watched = false;
    this.transient = null;
  }
}
// Calls `each` with the ID, parent, tag, text and attributes of each node of `dom.html` or `dom.tree`. The `tree`
// function of nodes.rs describes the format.
const decodeTree = ([text, bytes], each) => {
  const codes = new Int32Array(bytes.buffer, bytes.byteOffset, bytes.length / 4),
    names = [];
  let at = 0,
    i = 1;
  while (i <= codes[0]) names.push(text.slice(at, (at += codes[i++])));
  while (i < codes.length) {
    const size = codes[i + 3],
      data = size < 0 ? null : size ? text.slice(at, (at += size)) : '',
      head = i,
      end = i + 5 + 2 * codes[i + 4];
    let attrs = noAttrs;
    i += 5;
    if (i < end) {
      const list = [];
      for (; i < end; i += 2) list.push(names[codes[i]], text.slice(at, (at += codes[i + 1])));
      attrs = new Attrs(list);
    }
    each(codes[head], codes[head + 1], names[codes[head + 2]], data, attrs);
  }
};
const records = [],
  texts = [];
let detached = false;
let scheduled = false,
  changed = false,
  pool = [],
  reserve = 32,
  codes = new Int32Array(1024),
  size = 0;
// The parsed page has no layout yet, so the first geometry read must lay it out.
// The layout count when the page last changed, or a script scrolled, since a layout. A layout after it, like the
// one of a frame, has the change.
let stale = true,
  staleAt,
  scrolled = false,
  scrolledAt,
  // The layout count when this task last read the scroll offsets. Only script scrolls move them during a task.
  scrollsRead = -1,
  laid = false,
  version = 0,
  shape = 0,
  // Attribute changes, for caches that depend on attributes and the tree, like radio groups.
  attrsChanged = 0;
const rare = { base: 0, title: 0 };
let retrying = false;
let highlightShape = -1,
  highlightsQueued = false,
  looseRanges = 0;
const flush = () => {
  if (looseRanges && highlightShape !== shape) queueHighlights();
  if (!size) return;
  let errors;
  try {
    errors = host('dom.batch', texts.join(''), codes, size);
  } catch (error) {
    if (/Host is busy/.test(error?.message)) {
      if (!retrying) {
        retrying = true;
        setTimeout(() => {
          retrying = false;
          flush();
        });
      }
      return;
    }
    errors = [error?.message];
  }
  size = 0;
  texts.length = 0;
  if (!errors) return;
  for (const error of errors) console.error('DOM: ' + error);
  // Reload after failed batches: Rust can skip invalid writes. Preserve record identities because wrappers
  // reference them.
  const lists = [],
    seen = new Set();
  for (const rec of records)
    if (rec && !rec.up)
      try {
        lists.push(host('dom.tree', rec.id));
      } catch {}
  if (!lists.length) return;
  version++;
  for (const rec of records) if (rec?.kids.length) rec.kids = [];
  shape++;
  slotEpoch++;
  ids.clear();
  for (const list of lists) {
    let first = true;
    decodeTree(list, (id, parent, tag, text, attrs) => {
      const up = first ? null : records[parent];
      first = false;
      let rec = records[id];
      if (rec?.tag !== tag) {
        rec = records[id] = new Record(id, tag, text);
        if (tag.includes('-')) customTags.add(tag);
      } else rec.text = text;
      if (rec.attrs) {
        rec.attrs = attrs;
        const value = rec.attrs.get('id');
        if (value) idAdd(value, rec);
      }
      if (up) {
        rec.up = up;
        rec.i = up.kids.push(rec) - 1;
        seen.add(rec);
      }
    });
  }
  for (const rec of records)
    if (rec) {
      if (rec.up && !seen.has(rec)) rec.up = null;
      relist(rec);
    }
  for (const key of docNames.keys()) if (!nameSkipped(key)) Reflect.deleteProperty(namedDoc, key);
  docNames.clear();
  namedIn.clear();
  namedOut = 0;
  namedLoaded(records.filter(rec => rec && namedTags.has(rec.tag)));
  openDetails.clear();
  for (const rec of records) if (rec?.tag === 'details') noteDetails(rec);
  wakeAll();
};
const drain = () => {
  scheduled = false;
  flush();
};
// Replace trailing lone high surrogates with U+FFFD before concatenation, or adjacent strings can pair them
// and change UTF-16 lengths.
const alone = value => {
  const last = value.charCodeAt(value.length - 1);
  return last >= 0xd800 && last < 0xdc00 ? value.slice(0, -1) + '\u{fffd}' : value;
};
// A change of a shadow tree that can add or remove a slot drops the slot map of its root.
let slotEpoch = 0;
const dropSlots = rec => {
  while (rec.up) rec = rec.up;
  const root = rec.host && rec.ref?.deref();
  if (root) root._slots = null;
};
const op = (code, a, b = 0, c = 0) => {
  if (size === codes.length) {
    const grown = new Int32Array(size * 2);
    grown.set(codes);
    codes = grown;
  }
  changed = stale = true;
  staleAt = geometry[2];
  version++;
  // 2 inserts and 12 moves a node, 3 removes one.
  if (code === 2 || code === 3 || code === 12) {
    const kid = records[b];
    shape++;
    if (shadows && (kid.tag === 'slot' || kid.kids.length)) {
      dropSlots(records[a]);
      if (code !== 3 && kid.up) dropSlots(kid.up);
    }
    if (readers) {
      if (code !== 3 && kid.up) noteTree(kid, kid.up);
      noteTree(kid, records[a], code === 3);
    }
    if (
      ((namedIn.size && kid.up) || (namedOut && code !== 3)) &&
      (kid.kids.length || (kid.attrs !== noAttrs && namedTags.has(kid.tag)))
    )
      namedMove(kid, records[a], code === 3);
  } else if (code === 4 || code === 5) attrsChanged++;
  // Observers see every write. Rust only needs the last of consecutive text or style writes to one node.
  if (
    size &&
    codes[size - 4] === code &&
    codes[size - 3] === a &&
    (code === 1 || (code === 4 && b === 'style' && texts[texts.length - 2] === 'style'))
  ) {
    const value = code === 1 ? b : c;
    texts[texts.length - 1] = alone(value);
    codes[size - (code === 1 ? 2 : 1)] = value.length;
    return;
  }
  codes[size] = code;
  codes[size + 1] = a;
  codes[size + 2] = typeof b === 'string' ? (texts.push(alone(b)), b.length) : b;
  codes[size + 3] = typeof c === 'string' ? (texts.push(alone(c)), c.length) : c;
  size += 4;
  if (!scheduled) {
    scheduled = true;
    microtask(drain);
  } else if (size > 1 << 18) flush();
};
let pickFiles,
  openSelect;
const touch = () => {
  stale = true;
  staleAt = geometry[2];
  version++;
};
const before = (name, value) => {
  flush();
  if (name === 'dom.html') {
    changed = true;
    shape++;
  }
  if (
    name === 'dom.html' ||
    name === 'dom.focus' ||
    name === 'dom.target' ||
    name === 'dom.font' ||
    name === 'dom.animation' ||
    name === 'dom.imageDensity' ||
    name === 'dom.sheet' ||
    name === 'dom.adopt' ||
    (name === 'dom.constructed' && value) ||
    name === 'dom.popoverSource'
  )
    touch();
};
const after = name => {
  if (name === 'dom.scroll') {
    scrolled = true;
    scrollsRead = -1;
    scrolledAt = geometry[2];
    version++;
  } else if (name === 'dom.hover' || name === 'dom.active') {
    // A state that no style reads changes no geometry.
    touch();
  }
};
const add = (list, value) => {
    list[list.length] = value;
  },
  spread = args => host(...args);
// The arguments are the operation and its values. LightJS makes no arguments object for a function of this form, see
// `native` in prelude.js.
const call = function () {
  const count = arguments.length;
  let value;
  before(arguments[0], arguments[1]);
  if (count === 4) value = host(arguments[0], arguments[1], arguments[2], arguments[3]);
  else if (count === 3) value = host(arguments[0], arguments[1], arguments[2]);
  else if (count === 2) value = host(arguments[0], arguments[1]);
  else if (count === 1) value = host(arguments[0]);
  else {
    const args = [];
    for (let i = 0; i < count; i++) add(args, arguments[i]);
    value = spread(args);
  }
  if (value) after(arguments[0]);
  return value;
};
// Asks a permission handler of main. Without one this returns `true`, else a promise.
const permissionAnswers = new Map();
let lastPermission = 0;
const permitted = (kind, permission, details = {}) =>
  !call('dom.permission', ++lastPermission, kind, permission, details) ||
  new Promise(resolve => permissionAnswers.set(lastPermission, resolve));
internal.__omappPermitted = permitted;
internal.__omappPermission = (id, granted) => {
  permissionAnswers.get(id)?.(granted);
  permissionAnswers.delete(id);
};
