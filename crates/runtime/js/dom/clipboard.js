internal.__omappClipboard = (type, text = '') => {
  const target = active ?? document.body,
    data = new DataTransfer();
  if (type !== 'paste' && target.localName === 'input' && target.type === 'password') return '';
  if (type === 'paste') data.setData('text/plain', text);
  if (
    dispatch(
      target,
      trusted(
        new ClipboardEvent(type, { bubbles: true, cancelable: true, composed: true, clipboardData: data })
      )
    )
  ) {
    const state = internal.__omappEditing();
    if (terminalOf(target)) {
      if (type === 'paste') call('terminal.write', terminalOf(target), 1, text);
      else data.setData('text/plain', call('terminal.text', terminalOf(target), true) ?? '');
    } else if (type === 'paste') {
      if (state) internal.__omappInput(text, undefined, undefined, false, null, 'insertFromPaste', data);
    } else {
      data.setData(
        'text/plain',
        state && !active.isContentEditable
          ? state.text.slice(Math.min(state.start, state.end), Math.max(state.start, state.end))
          : selection.toString()
      );
      if (type === 'cut' && state && state.start !== state.end)
        internal.__omappInput('', undefined, undefined, false, null, 'deleteByCut');
    }
  }
  return data.getData('text/plain');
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
openSelect = select => {
  if (!native || select.multiple || select.size > 1 || disabled(select)) return;
  const id = ++nextPick,
    list = [],
    items = [],
    rect = select.getBoundingClientRect();
  let selected = -1;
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
  if (list?.[index] && select.isConnected) pickOption(select, list[index]);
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
  static supports(type) {
    return type === 'text/plain' || type === 'image/png';
  }
}
const clipboardText = text => {
  const result = call('dom.clipboard', ...(text === undefined ? [] : [text]));
  if (result === null) throw new DOMException('The clipboard needs user input', 'NotAllowedError');
  return result;
};
// A PNG goes through the platform clipboard of the app, with the text of the item when it has one.
const clipboardImage = (png, text) => {
  try {
    return call('dom.clipboardImage', png ?? null, text ?? null);
  } catch (error) {
    throw new DOMException(error.message, 'NotAllowedError');
  }
};
class Clipboard extends EventTarget {
  async writeText(text) {
    clipboardText(String(text));
  }
  async readText() {
    return clipboardText();
  }
  async write(items) {
    const item = items[0],
      read = async type => (item.types.includes(type) ? new Uint8Array(await (await item.getType(type)).arrayBuffer()) : null);
    if (!item?.types.some(type => ClipboardItem.supports(type)))
      throw new DOMException('Only text and PNG images can be written to the clipboard', 'NotAllowedError');
    const [png, text] = await Promise.all([read('image/png'), read('text/plain')]);
    if (png) clipboardImage(png.toBase64(), text?.toBase64());
    else clipboardText(new TextDecoder().decode(text));
  }
  async read() {
    const png = clipboardImage(),
      text = clipboardText();
    const items = {};
    if (text || !png) items['text/plain'] = new Blob([text], { type: 'text/plain' });
    if (png) items['image/png'] = new Blob([Uint8Array.fromBase64(png)], { type: 'image/png' });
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
      cancelable: type !== 'dragleave',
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
internal.__omappDrag = (kind, x, y, names) => {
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
    dragTarget = null;
  }
  if (!dragData) return;
  const target = hitAt(x, y) ?? document.body;
  if (target !== dragTarget) {
    const previous = dragTarget;
    dragEvent('dragenter', target, x, y, previous);
    if (previous) dragEvent('dragleave', previous, x, y, target);
    dragTarget = target;
  }
  dragAccepted = dragEvent('dragover', dragTarget, x, y).defaultPrevented;
};
internal.__omappDrop = (files, x, y) => {
  const target = hitAt(x, y) ?? document.body,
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
  dragEvent('drop', target, x, y, null, data);
};
