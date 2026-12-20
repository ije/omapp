const definitions = new Map(),
  defined = new WeakMap(),
  definitionsWaiting = new Map();
let constructing = null,
  builtins = 0;
// Customized built-in elements are under `\0` and their name, and match the local name and `is` value of a record.
const definitionOf = rec => {
  const Type = definitions.get(rec.tag);
  if (Type || !builtins) return Type;
  const is = rec.is ?? rec.attrs.get('is'),
    builtin = is && definitions.get('\0' + is);
  return builtin && defined.get(builtin).local === rec.tag ? builtin : undefined;
};
const wrapped = [],
  names = new Map(),
  types = { __proto__: null, '#document': 9, '#text': 3, '#comment': 8, '#fragment': 11, '#doctype': 10 },
  events = new WeakMap(),
  registered = [],
  observers = new Set();
// The target that `setPointerCapture()` asked for, and the one that got `gotpointercapture`.
let pointerCapture = null,
  gotCapture = null;
let readyState = 'loading',
  currentScript = null,
  active = null,
  navStart = null,
  // The box of the last press, where key scrolls start when no element has focus.
  scrollStart = null,
  hovered = null,
  selection = null,
  composition = null,
  mutationQueued = false,
  selectionDrag = null,
  quiet = 0,
  shadows = 0,
  moving = false,
  // The count of `wheel` listeners. The window sends wheel events to the page only while it has some.
  wheeling = 0,
  iterating = false,
  native = 0,
  hoverVersion = 0,
  // `window.event`, which a page can replace with its own value.
  currentEvent;
const selectionPending = new Set();
const topLayer = [],
  dialogs = [],
  autos = [],
  hints = [],
  fullscreens = [],
  watchers = [];
const selectionChanged = (target = document) => {
  if (selectionPending.has(target)) return;
  selectionPending.add(target);
  setTimeout(() => {
    selectionPending.delete(target);
    dispatch(target, new Event('selectionchange', { bubbles: target !== document }));
  }, 0);
};
const XHTML = 'http://www.w3.org/1999/xhtml',
  SVG = 'http://www.w3.org/2000/svg';
const listOf = (Type, items) => Object.setPrototypeOf(items, Type.prototype);
const quote = value => '"' + String(value).replace(/["\\]/g, '\\$&') + '"';
// The first slot of each name in a shadow tree. A change of its tree or of a slot name makes the map again.
const slotNamed = (root, name) => {
  let slots = root._slots;
  if (root._slotsAt !== slotEpoch || !slots) {
    slots = root._slots = new Map();
    root._slotsAt = slotEpoch;
    find(root._m, rec => {
      if (rec.tag === 'slot') {
        const key = rec.attrs.get('name') ?? '';
        if (!slots.has(key)) slots.set(key, rec);
      }
      return false;
    });
  }
  return of(slots.get(name));
};
const assignedSlot = (node, parent = node.parentNode) => {
  if (!parent?._shadow) return null;
  const rec = node._m;
  return rec.tag[0] !== '#' || rec.tag === '#text'
    ? slotNamed(parent._shadow, rec.attrs?.get('slot') ?? '')
    : null;
};
const path = node => {
  const result = [];
  while (node) {
    result.push(node);
    const parent = real(node).parentNode;
    node = assignedSlot(node, parent) ?? parent ?? (node instanceof ShadowRoot ? node.host : null);
  }
  return result;
};
// Use WeakRefs for observer targets and global sets so forgotten observers cannot retain removed trees.
// `watched` on a record says that its node has observers, so a walk up the tree reads no other node.
const watch = (observer, target, value, set) => {
  observer.targets.set(target._m.ref, value);
  (target._observers ??= new Set()).add(observer);
  target._m.watched = true;
  set.add((observer._ref ??= new WeakRef(observer)));
};
const unwatchNode = (observer, target) => {
  const set = target?._observers;
  if (set?.delete(observer) && !set.size) target._m.watched = false;
};
const unwatch = (observer, target, set) => {
  observer.targets.delete(target._m.ref);
  unwatchNode(observer, target);
  if (!observer.targets.size) set.delete(observer._ref);
};
const unwatchAll = (observer, set) => {
  for (const ref of observer.targets.keys()) unwatchNode(observer, ref.deref());
  observer.targets.clear();
  set.delete(observer._ref);
};
// Asks only the observers of the target and of its ancestors, so observers of other trees cost a change nothing.
// `found` holds each observer that takes the record, followed by whether it takes the old value.
// As in the standard, a removed node keeps the subtree observers of its old ancestors until the next delivery. A
// transient list holds the observer, its options and the record of the target that it observes.
const transients = [];
const change = record => {
  if (!observers.size || quiet) return;
  const type = record.type,
    attributes = type === 'attributes',
    own = record.target._m,
    removed = record.removedNodes?.length ? record.removedNodes : null;
  let found = null;
  const take = (observer, options, rec, source = rec) => {
    if (removed && options?.subtree)
      for (const node of removed) {
        const list = node._m.transient;
        if (!list) transients.push(node._m);
        let i = 0;
        while (list && i < list.length && (list[i] !== observer || list[i + 2] !== source)) i += 3;
        if (!list || i === list.length) (node._m.transient ??= []).push(observer, options, source);
      }
    if (
      !options?.[type] ||
      (rec !== own && !options.subtree) ||
      (attributes &&
        options.attributeFilter &&
        (record.attributeNamespace != null || !options.attributeFilter.includes(record.attributeName)))
    )
      return;
    const old = !!(attributes
        ? options.attributeOldValue
        : type === 'characterData' && options.characterDataOldValue),
      at = found ? found.indexOf(observer) : -1;
    if (at < 0) (found ??= []).push(observer, old);
    else if (old) found[at + 1] = true;
  };
  for (let rec = own; rec; rec = rec.up) {
    const set = rec.watched && rec.ref.deref()?._observers,
      list = rec.transient;
    if (set) for (const observer of set) take(observer, observer.targets.get(rec.ref), rec);
    if (list) for (let i = 0; i < list.length; i += 3) take(list[i], list[i + 1], rec, list[i + 2]);
  }
  if (found)
    for (let i = 0; i < found.length; i += 2)
      found[i].records.push(
        new MutationRecord(entryToken, record, found[i + 1] ? (record.oldValue ?? null) : null)
      );
  if ((!found && !transients.length) || mutationQueued) return;
  mutationQueued = true;
  queueMicrotask(() => {
    mutationQueued = false;
    for (const rec of transients) rec.transient = null;
    transients.length = 0;
    // Observers run in the order of their creation.
    const ready = [];
    for (const ref of observers) {
      const observer = ref.deref();
      if (!observer) observers.delete(ref);
      else if (observer.records.length) ready.push(observer);
    }
    ready.sort((a, b) => a._order - b._order);
    for (const observer of ready) {
      const records = observer.takeRecords();
      if (records.length)
        try {
          observer.callback(records, observer);
        } catch (error) {
          report(error);
        }
    }
  });
};
let reporting = false;
// An exception in an `error` listener must not report itself again.
const report = (error, place = undefined) => {
  if (reporting) return console.error(error);
  reporting = true;
  let message;
  try {
    message = 'Uncaught ' + error;
  } catch {
    message = 'Uncaught exception';
  }
  try {
    const event = new ErrorEvent('error', {
      cancelable: true,
      error,
      message,
      filename: error?.sourceURL ?? place?.[1],
      lineno: error?.line ?? +(place?.[2] ?? 0),
      colno: error?.column ?? +(place?.[3] ?? 0)
    });
    dispatch(globalThis, trusted(event));
    if (!event.defaultPrevented) {
      console.error(error);
      escalate?.(event);
    }
  } finally {
    reporting = false;
  }
};
globalThis.reportError = {
  reportError(error) {
    if (!arguments.length) throw new TypeError("Failed to execute 'reportError' on 'Window': 1 argument required, but only 0 present.");
    // As in Chrome, a value without a place takes the place of the caller.
    report(error, error?.sourceURL === undefined ? /@(.*):(\d+):(\d+)$/.exec(new Error().stack.split('\n')[1]) : undefined);
  }
}.reportError;
// In a page worker, an error that the worker does not handle goes on to its `Worker` object.
const escalate = globalThis.__omappReport?.(report);
delete globalThis.__omappReport;
// Before the first frame, the page has no boxes until a layout runs.
const laidOut = () => {
  layout();
  if (!geometry[2] && flagged !== version) {
    flagged = version;
    call('dom.layout', false, true);
    layout();
  }
};
const hitAt = (x, y) => {
  laidOut();
  return wrap(call('dom.hitTest', x, y, true));
};
const rootOf = (root, node) => {
  for (let up = real(node).getRootNode?.(); up; up = up instanceof ShadowRoot ? up.host.getRootNode() : null)
    if (up === root) return true;
  return false;
};
const hidden = (node, from) => {
  const root = real(node).getRootNode?.();
  return (
    root instanceof ShadowRoot && !rootOf(root, from) && (root.mode === 'closed' || hidden(root.host, from))
  );
};
const within = (node, root) => {
  for (let up; node && (up = real(node).getRootNode()) !== root; )
    node = up instanceof ShadowRoot ? up.host : null;
  return node ?? null;
};
const retarget = (node, against) => {
  for (
    let root = real(node).getRootNode?.();
    root instanceof ShadowRoot && !rootOf(root, against);
    root = real(node).getRootNode()
  )
    node = root.host;
  return node;
};
// A target that is not a node sees a node of a shadow tree as its outermost host.
internal.__omappRetarget = node => {
  for (let root = real(node).getRootNode(); root instanceof ShadowRoot; root = real(node).getRootNode()) node = root.host;
  return node;
};
const inShadow = node => real(node).getRootNode() instanceof ShadowRoot;
const legacyTypes = {
  __proto__: null,
  animationend: 'webkitAnimationEnd',
  animationiteration: 'webkitAnimationIteration',
  animationstart: 'webkitAnimationStart',
  transitionend: 'webkitTransitionEnd',
  wheel: 'mousewheel'
};
const dispatch = (target, event, ancestors = path(target)) => {
  const state = eventState(event);
  if (state.dispatching) throw new DOMException('Event is already in dispatch', 'InvalidStateError');
  state.trusted ??= true;
  const shadow = shadows > 0 && ancestors.some(node => node instanceof ShadowRoot);
  if (shadow && !event.composed) {
    const root = real(target).getRootNode();
    if (root instanceof ShadowRoot) ancestors.length = ancestors.indexOf(root) + 1;
  }
  // As in the standard, `load` events of the document tree don't reach the window.
  if (ancestors.at(-1) === document && event.type !== 'load') ancestors.push(window);
  let seen = target;
  const targets = shadow
    ? ancestors.map(node => {
        const value = seen;
        if (node instanceof ShadowRoot && real(seen).getRootNode() === node) seen = node.host;
        return value;
      })
    : null;
  // As the standard says, listeners in shadow trees don't see the event in `window.event`.
  const inTree = shadow ? ancestors.map(node => real(node).getRootNode?.() instanceof ShadowRoot) : null;
  const related = shadows && event.relatedTarget instanceof Node ? event.relatedTarget : null,
    relatedTargets = related && ancestors.map(node => retarget(related, node));
  if (related) {
    if (relatedTargets[0] === target && target !== related) {
      if (inShadow(related)) event.relatedTarget = null;
      return !event.defaultPrevented;
    }
    const end = ancestors.findIndex(
      (node, index) => index && (targets?.[index] ?? target) === node && relatedTargets[index] === node
    );
    if (end > 0) ancestors.length = end;
  }
  // As the standard says, the targets are reset after the dispatch when the last target or related target of the path
  // is in a shadow tree.
  const last = ancestors.length - 1,
    clear = (shadow && inShadow(targets[last])) || (related && inShadow(relatedTargets[last]));
  Object.assign(state, { target, path: ancestors, dispatching: true, hidden: shadow ? hidden : null });
  const invoke = (index, capture) => {
    const node = ancestors[index],
      listeners = events.get(node);
    let type = event.type,
      list = listeners?.get(type);
    // As the standard says, a trusted event that no listener of a node takes goes to its `webkit` alias there.
    if (!list?.length) {
      const legacy = state.trusted && legacyTypes[type];
      if (!legacy || !(list = listeners?.get(legacy))?.length) return;
      state.type = type = legacy;
    }
    state.currentTarget = node;
    state.target = targets?.[index] ?? target;
    state.eventPhase = state.target === node ? 2 : capture ? 1 : 3;
    if (shadow) currentEvent = inTree[index] ? undefined : event;
    if (related) event.relatedTarget = relatedTargets[index];
    // Removal replaces the list and adding appends to it, so the first `length` items are the snapshot.
    for (let i = 0, length = list.length; i < length && !state.immediate; i++) {
      const item = list[i],
        current = listeners.get(type);
      if (item.capture !== capture || (current !== list && !current.includes(item))) continue;
      if (item.once) node.removeEventListener(type, item.fn, item.capture);
      state.passive = item.passive;
      try {
        if (typeof item.fn === 'function') item.fn.call(node, event);
        else item.fn.handleEvent(event);
      } catch (error) {
        report(error);
      }
      state.passive = false;
    }
    if (type !== original) state.type = original;
  };
  const original = event.type,
    outer = currentEvent;
  currentEvent = event;
  try {
    for (let index = ancestors.length; index-- && !state.stopped;) invoke(index, true);
    for (let index = 0; index < ancestors.length && !state.stopped; index++)
      if (event.bubbles || (targets?.[index] ?? target) === ancestors[index]) invoke(index, false);
  } finally {
    currentEvent = outer;
    Object.assign(state, {
      // Else the target stays as the last listener saw it: the outermost host for an event from a shadow tree.
      target: clear ? null : (targets?.[last] ?? target),
      currentTarget: null,
      eventPhase: 0,
      dispatching: false,
      stopped: false,
      immediate: false,
      passive: false
    });
    // The related target stays as the last invoked target saw it.
    if (clear) {
      if (event.relatedTarget !== undefined) event.relatedTarget = null;
    } else if (related) {
      let at = last;
      if (!event.bubbles) while (at && (targets?.[at] ?? target) !== ancestors[at]) at--;
      event.relatedTarget = relatedTargets[at];
    }
  }
  return !event.defaultPrevented;
};
const trusted = event => {
  eventState(event).trusted = true;
  if (event.view === null) event.view = window;
  return event;
};
