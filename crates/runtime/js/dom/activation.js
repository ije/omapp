const labelable = rec =>
  /^(button|meter|output|progress|select|textarea)$/.test(rec.tag) ||
  (rec.tag === 'input' && rec.attrs.get('type')?.toLowerCase() !== 'hidden');
const labelControl = label => {
  const id = label.getAttribute('for'),
    control = id === null ? find(label._m, labelable) : id && real(label.getRootNode()).getElementById?.(id);
  return control && labelable(control._m) ? control : null;
};
const disabled = (node, top) => {
  if (!/^(button|input|select|textarea|optgroup|option|fieldset)$/.test(node.localName) && !node._face)
    return false;
  for (
    let rec = node._m, child = null;
    rec && rec.tag[0] !== '#';
    child = rec, rec = rec === top ? null : rec.up
  )
    if (
      rec.attrs.has('disabled') &&
      (rec === node._m ||
        (rec.tag === 'fieldset' && rec.kids.find(kid => kid.tag === 'legend') !== child) ||
        (rec.tag === 'optgroup' && node.localName === 'option'))
    )
      return true;
  return false;
};
internal.__omappAccessibilityAction = (id, [action, value, end]) => {
  const node = of(records[id]);
  const aria = (rec, key) => (rec.attrs.get(key) ?? rec.aria?.get(key))?.toLowerCase();
  const blocked = () => {
    if (!node?.isConnected || disabled(node)) return true;
    for (let rec = node._m; rec; rec = rec.up ?? rec.host)
      if (rec.attrs && (rec.attrs.has('inert') || aria(rec, 'aria-disabled') === 'true' ||
          aria(rec, 'aria-hidden') === 'true')) return true;
    return false;
  };
  if (blocked()) return;
  node.focus?.();
  if (action === 'focus' || blocked()) return;
  if (action === 'press' || action === 'expand' || action === 'collapse') {
    if (action === 'press' || aria(node._m, 'aria-expanded') === String(action === 'collapse')) node.click?.();
    return;
  }
  if (active !== node || node.type === 'password' || (!editable(node) && !node.isContentEditable)) return;
  const state = editing();
  if (action === 'select') {
    // AppKit uses DOM offsets. AccessKit addresses characters within a run.
    const offset = pos => {
      if (!Array.isArray(pos)) return Math.min(pos, state.text.length);
      let [at, column] = pos;
      while (column-- > 0 && at < state.text.length && state.text[at] !== '\n')
        at += state.text.codePointAt(at) > 0xffff ? 2 : 1;
      return at;
    };
    const a = offset(value), b = offset(end);
    if (editable(node)) node.setSelectionRange(Math.min(a, b), Math.max(a, b), a > b ? 'backward' : 'forward', true);
    else selection.setBaseAndExtent(...textPoint(node, a), ...textPoint(node, b));
  } else if (!node.readOnly && aria(node._m, 'aria-readonly') !== 'true') {
    if (action === 'set') internal.__omappInput(value, 0, state.text.length, false, null, 'insertReplacementText');
    if (action === 'replace') internal.__omappInput(value);
  }
};
const activation = node => {
  const tag = node.localName;
  return (
    tag === 'button' ||
    tag === 'label' ||
    (tag === 'input' && /^(checkbox|radio|submit|reset|image|button|file)$/.test(node.type)) ||
    ((tag === 'a' || tag === 'area') && node._m.attrs.has('href')) ||
    (tag === 'summary' &&
      node._m.up?.tag === 'details' &&
      node._m.up.kids.find(kid => kid.tag === 'summary') === node._m)
  );
};
// Keep the scope of `root.querySelectorAll('input[name=...]')`: no template contents, no shadow trees.
// Groups stay the same until the tree or an attribute changes, so each member maps to its group till then.
let groups = new WeakMap(),
  groupsShape = -1,
  groupsAttrs = -1;
const group = radio => {
  const name = radio.name,
    form = radio.form,
    root = real(radio).getRootNode();
  if (!name || root === radio) return [radio];
  if (groupsShape !== shape || groupsAttrs !== attrsChanged) {
    groups = new WeakMap();
    groupsShape = shape;
    groupsAttrs = attrsChanged;
  }
  const known = groups.get(radio);
  if (known) return known;
  const result = [],
    stack = [];
  for (let i = root._m.kids.length; i--;) stack.push(root._m.kids[i]);
  while (stack.length) {
    const rec = stack.pop();
    if (rec.tag === 'input' && rec.attrs.get('name') === name) {
      const other = of(rec);
      if (other.type === 'radio' && other.form === form) result.push(other);
    }
    if (rec.tag !== 'template') for (let i = rec.kids.length; i--;) stack.push(rec.kids[i]);
  }
  for (const other of result) groups.set(other, result);
  return result;
};
// Like Chrome, a box that the user can scroll takes the focus from scripts and the keyboard, not from a press.
const overflows = id =>
  marks[id] & 2 && 4 + id * 8 < limit && (geometry[10 + id * 8] > 0 || geometry[11 + id * 8] > 0);
const scroller = node => {
  const id = node._id,
    tag = node._m.tag;
  if (!overflows(id) || tag === 'html' || tag === 'body') return false;
  const style = getComputedStyle(node);
  return (
    (geometry[10 + id * 8] > 0 && /auto|scroll/.test(style.overflowX)) ||
    (geometry[11 + id * 8] > 0 && /auto|scroll/.test(style.overflowY))
  );
};
const focusable = (node, press) => {
  if (node?.nodeType !== 1 || !node.isConnected || disabled(node)) return false;
  const rec = node._m,
    tag = rec.tag;
  const explicit =
    /^\s*[+-]?\d/.test(rec.attrs.get('tabindex') ?? '') ||
    /^(select|textarea|button|iframe|dialog|terminal)$/.test(tag) ||
    (tag === 'input' && node.type !== 'hidden') ||
    node.isContentEditable ||
    ((tag === 'a' || tag === 'area') && rec.attrs.has('href')) ||
    (tag === 'summary' && activation(node));
  if (!explicit && press) return false;
  // Focus can change style again before scrolling. Only scroll boxes and layout-dependent styles need boxes here.
  if (explicit && !observing && pending()) {
    const allowed = call('dom.focusable', node._id);
    if (allowed !== null) return allowed;
  }
  laidOut();
  if (marks[node._id] & 64) return false;
  const skipped = call('dom.skipped', node._id, false);
  if (skipped === 2 || skipped < 0 || (marks[node._id] & 16 && skipped !== 1)) return false;
  return explicit || scroller(node);
};
// The element that a host with `delegatesFocus` gives the focus to: an `autofocus` one first, then the first in tree
// order. A nested host that delegates focus gives its own.
const focusDelegate = host => {
  for (const selector of ['[autofocus]', '*'])
    for (const node of host._shadow.querySelectorAll(selector)) {
      const found = node._shadow?.delegatesFocus ? focusDelegate(node) : focusable(node) ? node : null;
      if (found) return found;
    }
  return null;
};
// `:user-valid` and `:user-invalid` match with bit 256, which a change by the user and a submit of the form set.
const interacted = node => formState(node, node._bits | 256);
const edited = node => {
  node._scripted = false;
  if (!node._edited) {
    node._edited = true;
    node._before = node.value;
  }
};
const commit = node => {
  if (node._edited) {
    node._edited = false;
    interacted(node);
    if (node.value !== node._before) dispatch(node, trusted(new Event('change', { bubbles: true })));
  }
};
const selectors = (name, id, selector, first) => {
  try {
    return call(name, id, String(selector), first);
  } catch (error) {
    if (/^SyntaxError/.test(error?.message))
      throw new DOMException(error.message.replace(/^SyntaxError: /, ''), 'SyntaxError');
    throw error;
  }
};
const toggles = new Map();
// The open `<details>` with a `name`, in all trees. With less than two, an insert closes none.
const openDetails = new Set();
const noteDetails = rec =>
  rec.attrs.get('name') && rec.attrs.has('open') && (rec.ref?.deref()?.namespaceURI ?? XHTML) === XHTML
    ? openDetails.add(rec)
    : openDetails.delete(rec);
// As in browsers, one `<details>` of a name group is open: open `element` closes the others with its name in its
// tree, or, with `self`, a newly open or inserted `element` closes when another one is open. `skip` has the
// elements that the parser has not inserted yet.
const exclusive = (element, self, skip) => {
  const rec = element._m,
    name = rec.attrs.get('name');
  if (!name || !rec.attrs.has('open') || element.namespaceURI !== XHTML) return;
  const open = all(
    real(element).getRootNode()._m,
    other =>
      other.tag === 'details' &&
      other !== rec &&
      other.attrs.has('open') &&
      other.attrs.get('name') === name &&
      !skip?.has(other)
  );
  if (self) open.length && element.removeAttribute('open');
  else for (const other of open) other.removeAttribute('open');
};
const validated =
  /^(required|pattern|min|max|step|maxlength|minlength|type|multiple|size|value|name|selected|form)$/;
const attributeChanged = (element, name, oldValue, value) => {
  if ((name === 'name' || name === 'id') && namedTags.has(element._m.tag)) namedAttr(element, name, oldValue);
  if (name === 'class') {
    if (readers && classReaders.size) noteClasses(element._m, oldValue, value);
    return;
  }
  if (readers && readAttrs.test(name)) {
    if (name === 'id' || name === 'name') nameShape++;
    wake(attrReaders.get(name === 'id' && element._m.tag === 'form' ? 'form id' : name), element._m);
  }
  if (faces && name === 'id' && element._m.tag === 'form')
    for (const other of all(real(element).getRootNode()._m, rec => {
      const form = rec.attrs.get('form');
      return !!form && (form === oldValue || form === value) && rec.tag.includes('-');
    }))
      if (other._face) faceChanged(other);
  // As in Chrome, a type that gains the selection API starts with the caret at the start.
  if (name === 'type' && element.localName === 'input' && element._files && element.type !== 'file')
    element._files = null;
  if (name === 'type' && element.localName === 'input' && selectable(element)) {
    const old = (oldValue ?? '').toLowerCase();
    if (!/^(text|search|tel|url|password)$/.test(inputTypes.has(old) ? old : 'text')) {
      element._start = element._end = 0;
      element._direction = 'none';
      if (active === element) call('dom.selection', element._id, 0, 0);
    }
  }
  if (shadows && name === 'slot') {
    signal(element.parentNode, element, oldValue ?? '');
    signal(element.parentNode, element);
  } else if (shadows && name === 'name' && element.localName === 'slot') {
    const root = real(element).getRootNode();
    if (root instanceof ShadowRoot) root._slots = null;
    if (root instanceof ShadowRoot && (slotted(root.host, oldValue ?? '') || slotted(root.host, value ?? '')))
      queueSlot(element);
  } else if (name === 'popover' && element._popover && popoverState(oldValue) !== popoverState(value))
    hidePopover(element, true, true);
  else if (name === 'open' && element.localName === 'dialog' && value === null) closeDialog(element);
  else if (
    name === 'checked' &&
    element.localName === 'input' &&
    !element._dirty &&
    (oldValue === null) !== (value === null)
  )
    setChecked(element, value !== null);
  else if (name === 'disabled') {
    if (faces)
      if (element._face) faceChanged(element);
      else if (element.localName === 'fieldset') reactions(element._m, 'formDisabledCallback');
  } else if (name === 'name' && element.localName === 'details') {
    noteDetails(element._m);
    exclusive(element, true);
  } else if (validated.test(name)) {
    if (name === 'form' && element._face) faceChanged(element);
    revalidate(element.localName === 'option' ? element.select : element);
    if ((name === 'name' || name === 'form') && element.localName === 'input' && element.type === 'radio') {
      const forms = new Set();
      const selector = 'input[name=' + quote(name === 'name' ? (oldValue ?? '') : element.name) + ']';
      for (const other of real(element.getRootNode()).querySelectorAll?.(selector) ?? [])
        if (other !== element && other.type === 'radio' && !forms.has(other.form)) {
          forms.add(other.form);
          revalidate(other);
        }
    }
  } else if (name === 'open' && element.localName === 'details' && (oldValue === null) !== (value === null)) {
    noteDetails(element._m);
    if (openDetails.size > 1 && value !== null) exclusive(element, false);
    const pending = toggles.get(element),
      newState = value === null ? 'closed' : 'open';
    if (pending) pending.newState = newState;
    else {
      toggles.set(element, { oldState: value === null ? 'open' : 'closed', newState });
      setTimeout(() => {
        const state = toggles.get(element);
        toggles.delete(element);
        dispatch(element, new ToggleEvent('toggle', state));
      }, 0);
    }
  }
};
const fireClick = (target, init = {}, native = false) => {
  const event = new PointerEvent('click', {
    bubbles: true,
    cancelable: true,
    composed: true,
    view: window,
    pointerId: native ? 1 : -1,
    pointerType: native ? 'mouse' : '',
    ...init
  });
  eventState(event).trusted = native;
  return activateClick(target, event, init, native);
};
// Every `click` MouseEvent runs this, also from `dispatchEvent`, and Base UI's switches and checkboxes rely on that.
const activateClick = (target, event, init = {}, native = false) => {
  // As in the standard, only a click that bubbles activates an ancestor of its target.
  const activator = event.bubbles
      ? path(target).find(node => node.nodeType === 1 && activation(node))
      : target.nodeType === 1 && activation(target)
        ? target
        : undefined,
    kind = activator?.localName === 'input' ? activator.type : '';
  // As in browsers, a script click still checks a disabled checkbox or radio.
  if (activator && disabled(activator) && (native || (kind !== 'checkbox' && kind !== 'radio')))
    return dispatch(target, event);
  const checked = node => node._checked ?? node.hasAttribute('checked');
  const previous =
      kind === 'checkbox'
        ? checked(activator)
        : kind === 'radio'
          ? (group(activator).find(checked) ?? null)
          : undefined,
    indeterminate = activator?.indeterminate;
  if (kind === 'checkbox') {
    setChecked(activator, !previous);
    activator.indeterminate = false;
  } else if (kind === 'radio') setChecked(activator, true);
  if (kind === 'checkbox' || kind === 'radio') activator._dirty = true;
  const allowed = dispatch(target, event);
  if (kind === 'checkbox' || kind === 'radio') {
    if (!allowed) {
      if (kind === 'checkbox') {
        setChecked(activator, previous);
        activator.indeterminate = indeterminate;
      } else {
        if (previous) setChecked(previous, true);
        // A radio that a listener made another type is no longer in the group of `previous`.
        if (previous !== activator) setChecked(activator, false);
      }
    } else if ((kind === 'checkbox' || previous !== activator) && activator.isConnected) {
      dispatch(activator, new Event('input', { bubbles: true, composed: true }));
      if (native) interacted(activator);
      dispatch(activator, new Event('change', { bubbles: true }));
    }
  } else if (allowed && native && target.localName === 'details' && !target._m.kids.some(kid => kid.tag === 'summary')) {
    // The default summary is the first line of the box, above its first child.
    const first = target.open && target.firstElementChild;
    if (!first || event.clientY < first.getBoundingClientRect().top - parseFloat(getComputedStyle(first).marginTop))
      target.open = !target.open;
  } else if (allowed && activator && !disabled(activator)) {
    const tag = activator.localName,
      type = tag === 'button' ? activator.type : kind;
    if (tag === 'label') {
      const control = labelControl(activator),
        list = path(target);
      let inner = false;
      for (let i = 0; list[i] !== activator && !inner; i++) {
        const node = list[i],
          name = node.localName;
        inner =
          /^(button|details|embed|iframe|label|select|textarea)$/.test(name) ||
          (name === 'input' && node.type !== 'hidden') ||
          ((name === 'audio' || name === 'video') && node.hasAttribute('controls')) ||
          (name === 'img' && node.hasAttribute('usemap'));
      }
      if (control && !inner && !control.contains(target) && !disabled(control)) {
        if (focusable(control)) {
          if (native && control !== active) {
            mouseFocus = true;
            hadKey = false;
          }
          control.focus();
        }
        fireClick(control, init, native);
      }
    } else if (tag === 'summary') activator.parentElement.open = !activator.parentElement.open;
    else if ((type === 'submit' || type === 'image') && activator.form)
      submitForm(activator.form, activator, false, event.isTrusted);
    else if (type === 'file') pickFiles(activator);
    else if (tag === 'button' || tag === 'input') {
      if (type === 'reset' && activator.form) activator.form.reset();
      invoke(activator, target);
    }
    // As in Chrome, a modifier click opens the link in a new window. On macOS Ctrl makes it a context menu click.
    else if (
      (tag === 'a' || tag === 'area') &&
      (event.metaKey ||
        event.shiftKey ||
        (event.ctrlKey && !navigator.platform.includes('Mac')) ||
        !/^(_self|_top|_parent)?$/i.test(activator.getAttribute('target') ?? ''))
    ) {
      const tab = event.metaKey || event.ctrlKey,
        name = activator.getAttribute('target') ?? '';
      openWindow(
        activator.href,
        /^_(self|top|parent)$/i.test(name) ? '' : name,
        '',
        tab
          ? event.shiftKey
            ? 'foreground-tab'
            : 'background-tab'
          : event.shiftKey
            ? 'new-window'
            : 'foreground-tab'
      );
    } else if ((tag === 'a' || tag === 'area') && activator.hasAttribute('download')) {
      if (!internal.__omappDownload(activator, event.isTrusted)) return allowed;
      // As in Chrome, the bytes of a blob URL are taken at the click, so the page can revoke it at once.
      const href = activator.href,
        blob = href.startsWith('blob:') ? blobs.objectURL(href) : null;
      if (/^(https?|data):/i.test(href) || blob)
        call(
          'dom.download',
          href,
          activator.getAttribute('download'),
          blob?.type ?? '',
          blob ? blobs.bytes(blob) : null
        );
    } else if ((tag === 'a' || tag === 'area') && activator.protocol !== 'javascript:') {
      internal.__omappNavigateSource = { element: activator, user: event.isTrusted };
      try { location.assign(activator.href); } finally { internal.__omappNavigateSource = null; }
    }
  }
  return allowed;
};
