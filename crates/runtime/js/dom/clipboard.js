// Pasted HTML loses what can run or load other documents, as in Chrome: scripts, frames, event handler attributes and
// javascript: URLs.
const pasteFragment = html => {
  const template = docView.createElement('template');
  template.innerHTML = html;
  const fragment = template.content;
  const dropped = 'script,style,link,meta,base,title,iframe,frame,frameset,object,embed,noscript,template';
  for (const node of [...fragment.querySelectorAll(dropped)]) node.remove();
  for (const element of fragment.querySelectorAll('*'))
    for (const { name, value } of [...element.attributes])
      if (
        /^on/i.test(name) ||
        (/^(href|src|action|formaction|xlink:href)$/i.test(name) && /^\s*javascript:/i.test(value))
      )
        element.removeAttribute(name);
  const walker = docView.createTreeWalker(fragment, NodeFilter.SHOW_COMMENT),
    comments = [];
  while (walker.nextNode()) comments.push(walker.currentNode);
  for (const comment of comments) comment.remove();
  return fragment;
};
// Items are an object of types and text, with the bytes of `image/png` in base64. A copy or cut returns the items to
// write, or null.
internal.__omappClipboard = (type, items = {}, plain = false) => {
  const target = active ?? docView.body,
    data = new DataTransfer();
  if (type !== 'paste' && target.localName === 'input' && target.type === 'password') return null;
  if (type === 'paste')
    for (const kind in items)
      if (kind === 'image/png')
        data.items.add(new File([Uint8Array.fromBase64(items[kind])], 'image.png', { type: kind }));
      else data.setData(kind, items[kind]);
  data._plain = plain;
  if (
    dispatch(
      target,
      trusted(
        new ClipboardEvent(type, { bubbles: true, cancelable: true, composed: true, clipboardData: data })
      )
    )
  ) {
    // Editable content copies its selection, so its whole text is not read.
    const state =
        active?.isContentEditable && !editable(active)
          ? internal.__omappEditing(0, 0)
          : internal.__omappEditing(),
      text = data.getData('text/plain');
    if (terminalOf(target)) {
      if (type === 'paste') terminalCall('write', terminalOf(target), 1, text);
      else data.setData('text/plain', call('terminal.text', terminalOf(target), true) ?? '');
    } else if (type === 'paste') {
      if (state) internal.__omappInput(text, undefined, undefined, false, null, 'insertFromPaste', data);
    } else if (state && !active.isContentEditable) {
      // Like Chrome, a field without a selection leaves the clipboard as it is.
      if (state.start !== state.end)
        data.setData('text/plain', state.text.slice(Math.min(state.start, state.end), Math.max(state.start, state.end)));
    } else if (selection.rangeCount && !selection.isCollapsed) {
      // Like Chrome, a copy of the page holds the text and the HTML of the selection.
      const box = docView.createElement('div');
      box.append(selection.ranges[0].cloneContents());
      data.setData('text/plain', selection.toString());
      data.setData('text/html', box.innerHTML);
    }
    if (type === 'cut' && state && state.start !== state.end)
      internal.__omappInput('', undefined, undefined, false, null, 'deleteByCut');
  }
  if (type === 'paste') return null;
  const result = {};
  for (const kind of data.types) if (kind !== 'Files') result[kind] = data.getData(kind);
  return data.types.length ? result : null;
};
const fileType = name =>
  ({
    'png': 'image/png',
    'jpg': 'image/jpeg',
    'jpeg': 'image/jpeg',
    'webp': 'image/webp',
    'gif': 'image/gif',
    'svg': 'image/svg+xml',
    'txt': 'text/plain',
    'md': 'text/markdown',
    'json': 'application/json',
    'pdf': 'application/pdf',
    'html': 'text/html',
    'htm': 'text/html',
    'css': 'text/css',
    'js': 'text/javascript',
    'csv': 'text/csv',
    'xml': 'text/xml',
    'zip': 'application/zip',
    'mp3': 'audio/mpeg',
    'wav': 'audio/wav',
    'mp4': 'video/mp4',
    'webm': 'video/webm'
  })[name.split('.').at(-1).toLowerCase()] ?? 'application/octet-stream';
const picks = new Map();
let nextPick = 0;
pickFiles = input => {
  if (!native) return;
  const id = ++nextPick;
  picks.set(id, input);
  call('dom.filePicker', {
    id,
    multiple: input.multiple,
    directory: input.hasAttribute('webkitdirectory'),
    accept: input.getAttribute('accept') ?? ''
  });
};
internal.__omappFilesPicked = (id, files) => {
  const input = picks.get(id);
  picks.delete(id);
  if (!input) return;
  if (!files) {
    dispatch(input, new Event('cancel', { bubbles: true }));
    return;
  }
  input._files = fileList(
    files.map(({ name, file, size, lastModified }) => {
      const picked = blobs.lazyFile(
        { length: size, read: (start, end) => call('dom.readFile', file, start, end) },
        name,
        { lastModified, type: fileType(name) }
      );
      droppedFiles.set(picked, file);
      return picked;
    })
  );
  showFiles(input);
  dispatch(input, new Event('input', { bubbles: true, composed: true }));
  dispatch(input, new Event('change', { bubbles: true }));
};
const pickOption = (select, option) => {
  if (option._current) return;
  for (const other of options(select)) other._selected = other === option;
  select._none = null;
  selectedness(select);
  revalidate(select);
  dispatch(select, trusted(new Event('input', { bubbles: true, composed: true })));
  interacted(select);
  dispatch(select, trusted(new Event('change', { bubbles: true })));
};
// A text field with a <datalist> shows the options that contain its value in the same list.
openSelect = select => {
  const field = select.localName === 'input';
  if (!native || disabled(select) || (field ? select.readOnly || !/^(text|search|url|tel|email|number)$/.test(select.type) : select.multiple || select.size > 1)) return;
  const id = ++nextPick,
    list = [],
    items = [],
    rect = select.getBoundingClientRect();
  let selected = -1;
  if (field) {
    const text = select.value.toLowerCase();
    for (const option of select.list?.options ?? []) {
      const { value, label } = option;
      if (!value || disabled(option) || !(value.toLowerCase().includes(text) || label.toLowerCase().includes(text))) continue;
      list[items.length] = option;
      items.push([label && label !== value ? value + '  ' + label : value, 0]);
    }
    if (!items.length) return;
  } else {
  const add = (option, group) => {
    if (option.hidden) return;
    if (option._current) selected = items.length;
    list[items.length] = option;
    items.push([(group ? '  ' : '') + option.label, +disabled(option)]);
  };
    selectedness(select);
    for (const kid of select._m.kids.map(of)) {
      if (kid.localName === 'option') add(kid);
      else if (kid.localName === 'hr') items.push(null);
      else if (kid.localName === 'optgroup' && !kid.hidden) {
        items.push([kid.label, 1]);
        for (const option of kid._m.kids.map(of)) if (option.localName === 'option') add(option, true);
      }
    }
  }
  picks.set(id, [select, list]);
  const scheme = getComputedStyle(select).colorScheme;
  call('dom.selectPopup', {
    id,
    x: rect.x,
    y: rect.y,
    width: rect.width,
    height: rect.height,
    selected,
    items,
    dark:
      scheme.includes('dark') &&
      (!scheme.includes('light') || matchMedia('(prefers-color-scheme: dark)').matches)
  });
};
// The menu takes the pointerup of the press that opened it.
internal.__omappSelectPicked = (id, index) => {
  const [select, list] = picks.get(id) ?? [];
  picks.delete(id);
  if (press && select?.contains(press.target)) {
    press = null;
    call('dom.active', []);
  }
  if (!list?.[index] || !select.isConnected) return;
  if (select.localName !== 'input') return pickOption(select, list[index]);
  // As in Chrome, a pick fires input and change at once, so a blur fires no second change.
  assign(select, list[index].value);
  if (select._edited) select._before = select.value;
  dispatch(select, trusted(new InputEvent('input', { bubbles: true, composed: true, inputType: 'insertReplacementText' })));
  interacted(select);
  dispatch(select, trusted(new Event('change', { bubbles: true })));
};
class ClipboardItem {
  constructor(items) {
    this._items = { ...items };
    this.types = Object.keys(this._items);
    this.presentationStyle = 'unspecified';
  }
  async getType(type) {
    if (!(type in this._items)) throw new DOMException('The type was not found', 'NotFoundError');
    const value = await this._items[type];
    return value instanceof Blob ? value : new Blob([value], { type });
  }
  // Types with the `web ` prefix are custom types of pages, as in Chrome.
  static supports(type) {
    return (
      ['text/plain', 'text/html', 'text/uri-list', 'image/png'].includes(type) || /^web [^/\s]+\/[^/\s]+$/.test(type)
    );
  }
}
// The clipboard of the system, while a page script runs from the app's event loop.
const systemClipboard = async (...items) => {
  const allowed = permitted('request', items.length ? 'clipboard-sanitized-write' : 'clipboard-read');
  if (allowed !== true && !(await allowed))
    throw new DOMException(`${items.length ? 'Write' : 'Read'} permission denied.`, 'NotAllowedError');
  const result = call('dom.clipboard', ...items);
  if (result === false) throw new DOMException('The clipboard needs user input', 'NotAllowedError');
  return result;
};
class Clipboard extends EventTarget {
  async writeText(text) {
    await systemClipboard({ 'text/plain': String(text) });
  }
  async readText() {
    return (await systemClipboard())['text/plain'] ?? '';
  }
  async write(items) {
    const item = items[0],
      result = {};
    if (!item?.types.length || !item.types.every(type => ClipboardItem.supports(type)))
      throw new DOMException('The type is not supported', 'NotAllowedError');
    for (const type of item.types) {
      const blob = await item.getType(type);
      result[type.replace(/^web /, '')] =
        type === 'image/png' ? new Uint8Array(await blob.arrayBuffer()).toBase64() : await blob.text();
    }
    await systemClipboard(result);
  }
  async read() {
    const items = {};
    for (const [type, value] of Object.entries(await systemClipboard())) {
      const name = ClipboardItem.supports(type) ? type : 'web ' + type;
      items[name] = new Blob([type === 'image/png' ? Uint8Array.fromBase64(value) : value], { type: name });
    }
    return [new ClipboardItem(items)];
  }
}
Object.defineProperty(navigator, 'clipboard', {
  value: new Clipboard(),
  configurable: true,
  enumerable: true
});
globalThis.ClipboardItem = ClipboardItem;
globalThis.Clipboard = Clipboard;
let dragTarget = null,
  dragData = null,
  dragAccepted = false;
const dragEvent = (type, target, x, y, relatedTarget = null, dataTransfer = dragData) => {
  const event = trusted(
    new DragEvent(type, {
      bubbles: true,
      cancelable: type !== 'dragleave' && type !== 'dragend',
      composed: true,
      clientX: x,
      clientY: y,
      relatedTarget,
      dataTransfer
    })
  );
  dispatch(target, event);
  return event;
};
// As in browsers, a drag shows its types and only the drop gives the data.
internal.__omappDrag = (kind, x, y, names, types = []) => {
  if (kind === 'leave') {
    if (dragTarget) dragEvent('dragleave', dragTarget, x, y);
    dragTarget = dragData = null;
    return;
  }
  if (kind === 'enter') {
    dragData = new DataTransfer();
    for (const name of names)
      dragData.items.push({
        kind: 'file',
        type: fileType(name),
        getAsFile: () => null,
        getAsString: () => {},
        webkitGetAsEntry: () => null
      });
    for (const type of types) {
      if (type !== 'image/png') dragData._data.set(type, '');
      dragData.items.push({
        kind: type === 'image/png' ? 'file' : 'string',
        type,
        getAsFile: () => null,
        getAsString: () => {}
      });
    }
    dragTarget = null;
  }
  if (!dragData) return;
  const target = hitAt(x, y) ?? docView.body;
  if (target !== dragTarget) {
    const previous = dragTarget;
    dragEvent('dragenter', target, x, y, previous);
    if (previous) dragEvent('dragleave', previous, x, y, target);
    dragTarget = target;
  }
  dragAccepted = dragEvent('dragover', dragTarget, x, y).defaultPrevented;
};
// A drag of a draggable element, a link or an image inside the page. As in Chrome, it starts when the pointer moves
// 4 device pixels with the button down, and the page then gets drag events in place of pointer and mouse events.
let pageDrag = null;
const draggableOf = target => {
  for (const node of path(target)) if (node.nodeType === 1 && node.draggable === true) return node;
  return null;
};
// The drop effect that a drag target gets before its listeners run, from the effects that the source allows.
const dropEffectOf = allowed =>
  allowed === 'none' ? 'none' : /^link/.test(allowed) ? 'link' : allowed === 'move' ? 'move' : 'copy';
const startPageDrag = (target, init) => {
  const { source, x, y } = pageDrag,
    store = new DataTransfer(),
    url = source.localName === 'a' ? source.href : source.localName === 'img' ? source.currentSrc || source.src : '';
  store.effectAllowed = 'uninitialized';
  if (url) {
    store.setData('text/uri-list', url);
    if (source.localName === 'a') store.setData('text/plain', url);
    store.setData('text/html', source.outerHTML);
  }
  if (dragEvent('dragstart', source, x, y, null, store).defaultPrevented) {
    pageDrag = null;
    return;
  }
  Object.assign(pageDrag, { store, allowed: store.effectAllowed });
  // As in Chrome, the pointer stream ends with `pointercancel` and the pointer leaves, so no `click` follows.
  dispatch(target, trusted(new PointerEvent('pointercancel', { ...init, bubbles: true, composed: true })));
  press = pointerCapture = null;
  settleCapture(init);
  call('dom.active', []);
  hover(null, init, null, true);
};
// The source sees the effects it allows, and targets see `all` in place of `uninitialized`.
const dragSide = (target, effect) => {
  const { store, allowed } = pageDrag;
  store.effectAllowed = target && allowed === 'uninitialized' ? 'all' : allowed;
  store.dropEffect = effect;
  return store;
};
// As in Chrome, a move gives `drag` at the source, then `dragenter` and `dragleave` when the target changes, or else
// `dragover`. The target that canceled the last one takes the drop.
const dragMoved = (x, y) => {
  const { source, allowed } = pageDrag;
  if (dragEvent('drag', source, x, y, null, dragSide(false, 'none')).defaultPrevented) return false;
  const over = hitAt(x, y) ?? docView.body,
    effect = dropEffectOf(allowed === 'uninitialized' ? 'all' : allowed);
  if (over === dragTarget)
    dragAccepted = dragEvent('dragover', over, x, y, null, dragSide(true, effect)).defaultPrevented;
  else {
    const previous = dragTarget;
    dragAccepted = dragEvent('dragenter', over, x, y, previous, dragSide(true, effect)).defaultPrevented;
    if (previous) dragEvent('dragleave', previous, x, y, over, dragSide(true, 'none'));
    dragTarget = over;
  }
  dragAccepted &&= pageDrag.store.dropEffect !== 'none';
  return true;
};
const pageDragged = (name, data) => {
  const x = data.clientX,
    y = data.clientY;
  // After an Escape, the pointer and mouse events wait for the release.
  if (pageDrag.ended) {
    if (name === 'pointerup') pageDrag = null;
    return true;
  }
  if (name === 'pointerdown') return true;
  pageDrag.store._mode = 'p';
  if (name === 'pointermove' && data.buttons) {
    if (!dragMoved(x, y)) endPageDrag(x, y, true);
    return true;
  }
  if (name !== 'pointerup' && data.buttons) return true;
  endPageDrag(x, y, !dragMoved(x, y));
  pageDrag = null;
  return true;
};
// As in Chrome, a drop gives a last move, then `drop` or `dragleave`, then `dragend`. Escape gives only `dragend`.
const endPageDrag = (x, y, canceled, escape) => {
  const { source, store } = pageDrag,
    target = dragTarget,
    accepted = dragAccepted && !canceled;
  dragTarget = null;
  dragAccepted = false;
  let effect = 'none';
  if (accepted) {
    effect = store.dropEffect;
    store._mode = 'r';
    if (!dragEvent('drop', target, x, y, null, dragSide(true, effect)).defaultPrevented) effect = 'none';
    store._mode = 'p';
  } else if (target && !escape) dragEvent('dragleave', target, x, y, null, dragSide(true, 'none'));
  dragEvent('dragend', source, x, y, null, dragSide(false, effect));
  pageDrag.ended = true;
};
internal.__omappDrop = (files, x, y, items = {}) => {
  const target = hitAt(x, y) ?? docView.body,
    previous = dragTarget,
    accepted = dragAccepted;
  dragTarget = dragData = null;
  dragAccepted = false;
  if (!accepted) {
    if (previous) dragEvent('dragleave', previous, x, y, null, new DataTransfer());
    return;
  }
  const data = new DataTransfer();
  for (const value of files) {
    const file = blobs.lazyFile(
      { length: value.size, read: (start, end) => call('dom.readFile', value.file, start, end) },
      value.name,
      { lastModified: value.lastModified, type: value.directory ? '' : fileType(value.name) }
    );
    droppedFiles.set(file, value.file);
    if (value.directory) droppedDirectories.add(file);
    data.items.add(file);
  }
  for (const kind in items)
    if (kind === 'image/png')
      data.items.add(new File([Uint8Array.fromBase64(items[kind])], 'image.png', { type: kind }));
    else data.setData(kind, items[kind]);
  dragEvent('drop', target, x, y, null, data);
};
