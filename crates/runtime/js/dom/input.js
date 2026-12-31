const nativeKeys = {
  backspace: 'Backspace',
  delete: 'Delete',
  enter: 'Enter',
  escape: 'Escape',
  tab: 'Tab',
  left: 'ArrowLeft',
  right: 'ArrowRight',
  up: 'ArrowUp',
  down: 'ArrowDown',
  home: 'Home',
  end: 'End',
  pageup: 'PageUp',
  pagedown: 'PageDown',
  insert: 'Insert',
  menu: 'ContextMenu',
  back: 'BrowserBack',
  forward: 'BrowserForward',
  pause: 'Pause',
  numlock: 'NumLock',
  scrolllock: 'ScrollLock',
  printscreen: 'PrintScreen',
  clear: 'Clear',
  help: 'Help',
  audiovolumemute: 'AudioVolumeMute',
  audiovolumedown: 'AudioVolumeDown',
  audiovolumeup: 'AudioVolumeUp',
  mediatracknext: 'MediaTrackNext',
  mediatrackprevious: 'MediaTrackPrevious',
  mediastop: 'MediaStop',
  mediaplaypause: 'MediaPlayPause',
  browserrefresh: 'BrowserRefresh',
  browserstop: 'BrowserStop',
  browsersearch: 'BrowserSearch',
  browserfavorites: 'BrowserFavorites',
  browserhome: 'BrowserHome',
  launchmail: 'LaunchMail',
  launchmediaplayer: 'LaunchMediaPlayer',
  launchapplication1: 'LaunchApplication1',
  launchapplication2: 'LaunchApplication2',
  standby: 'Standby',
  kanamode: 'KanaMode',
  kanjimode: 'KanjiMode',
  convert: 'Convert',
  nonconvert: 'NonConvert',
  zoomtoggle: 'ZoomToggle',
  play: 'Play',
  space: ' ',
  shift: 'Shift',
  control: 'Control',
  ctrl: 'Control',
  alt: 'Alt',
  command: 'Meta',
  super: 'Meta'
};
const keyCodes = {
  Backspace: 8,
  Tab: 9,
  Enter: 13,
  Shift: 16,
  Control: 17,
  Alt: 18,
  Escape: 27,
  ' ': 32,
  PageUp: 33,
  PageDown: 34,
  End: 35,
  Home: 36,
  ArrowLeft: 37,
  ArrowUp: 38,
  ArrowRight: 39,
  ArrowDown: 40,
  Insert: 45,
  Delete: 46,
  Meta: 91,
  Process: 229,
  CapsLock: 20,
  NumLock: 144,
  ScrollLock: 145,
  Pause: 19,
  PrintScreen: 44,
  ContextMenu: 93,
  Semicolon: 186,
  Equal: 187,
  Comma: 188,
  Minus: 189,
  Period: 190,
  Slash: 191,
  Backquote: 192,
  BracketLeft: 219,
  Backslash: 220,
  BracketRight: 221,
  Quote: 222,
  IntlBackslash: 226,
  NumpadMultiply: 106,
  NumpadAdd: 107,
  NumpadSubtract: 109,
  NumpadDecimal: 110,
  NumpadDivide: 111,
  NumpadEnter: 13
};
// The code of a key of the US layout, when the platform does not tell the physical key.
const usCodes = {
  ' ': 'Space',
  space: 'Space',
  '-': 'Minus',
  '=': 'Equal',
  '[': 'BracketLeft',
  ']': 'BracketRight',
  '\\': 'Backslash',
  ';': 'Semicolon',
  "'": 'Quote',
  ',': 'Comma',
  '.': 'Period',
  '/': 'Slash',
  '`': 'Backquote',
  _: 'Minus',
  '+': 'Equal',
  '{': 'BracketLeft',
  '}': 'BracketRight',
  '|': 'Backslash',
  ':': 'Semicolon',
  '"': 'Quote',
  '<': 'Comma',
  '>': 'Period',
  '?': 'Slash',
  '~': 'Backquote'
};
let modifiers = {},
  graphemes,
  words,
  sentences;
const space = /\s/;
const textBoundary = (text, offset, forward, word = false) => {
  if (forward ? offset >= text.length : offset <= 0) return offset;
  if (word) {
    let at = offset;
    if (forward) {
      while (at < text.length && space.test(text[at])) at++;
      while (at < text.length && !space.test(text[at])) at++;
    } else {
      while (at > 0 && space.test(text[at - 1])) at--;
      while (at > 0 && !space.test(text[at - 1])) at--;
    }
    return at;
  }
  graphemes ??= new Intl.Segmenter(undefined, { granularity: 'grapheme' });
  const segment = graphemes.segment(text).containing(forward ? offset : offset - 1);
  return forward ? segment.index + segment.segment.length : segment.index;
};
const selectionExtent = (text, offset, granularity) => {
  if (granularity === 3) {
    const end = text.indexOf('\n', offset);
    return [offset ? text.lastIndexOf('\n', offset - 1) + 1 : 0, end < 0 ? text.length : end + 1];
  }
  words ??= new Intl.Segmenter(undefined, { granularity: 'word' });
  const word = words.segment(text).containing(Math.max(0, Math.min(offset, text.length - 1)));
  return word ? [word.index, word.index + word.segment.length] : [offset, offset];
};
const selectionRange = (node, offset, granularity, mode, boundary) => {
  const range = docView.createRange();
  if (mode === 'all') range.selectNodeContents(wrap(boundary));
  else if (mode === 'none') range.selectNode(wrap(boundary));
  else if (granularity > 1) {
    let block = node.nodeType === 3 ? node.parentElement : node;
    while (
      block.parentElement &&
      (
        getComputedStyle(block).display ||
        (/^(span|a|b|strong|em|i|code|small)$/.test(block.localName) ? 'inline' : 'block')
      ).startsWith('inline')
    )
      block = block.parentElement;
    const [start, end] = selectionExtent(block.textContent, textOffset(block, node, offset), granularity);
    range.setStart(...textPoint(block, start));
    range.setEnd(...textPoint(block, end));
  } else {
    range.setStart(node, offset);
    range.collapse(true);
  }
  return range;
};
// As in Chrome, a label shares its hover and press with its control.
const labeled = list => {
  const label = list.find(node => node.localName === 'label'),
    control = label && labelControl(label);
  return control && !list.includes(control) ? [...list, control] : list;
};
// `between` runs after the pointer events, before the mouse events. As in Chrome, a drag ends the pointer hover but
// keeps the mouse one, so `pointerOnly` with no target only fires the pointer boundary events.
let pointerOut = false;
const hover = (target, data, between, pointerOnly = false) => {
  const pointerFrom = pointerOut ? null : hovered;
  if (target === hovered && pointerFrom === target) return;
  const mouseFrom = hovered,
    to = target ? path(target) : [];
  pointerOut = pointerOnly;
  if (!pointerOnly) {
    hovered = target;
    call(
      'dom.hover',
      labeled(to).map(node => node._id)
    );
  }
  for (const [kind, Type] of [
    ['pointer', PointerEvent],
    ['mouse', MouseEvent]
  ]) {
    const previous = kind === 'pointer' ? pointerFrom : mouseFrom,
      from = previous ? path(previous) : [];
    if (previous === target || (pointerOnly && kind === 'mouse')) {
      if (kind === 'pointer') between?.();
      continue;
    }
    const fire = (node, type, ancestors, relatedTarget, bubbles) => {
      const event = trusted(
        new Type(kind + type, {
          ...data,
          button: kind === 'pointer' ? -1 : 0,
          detail: 0,
          bubbles,
          cancelable: bubbles,
          composed: bubbles,
          relatedTarget
        })
      );
      eventState(event).which = 0;
      return dispatch(node, event, ancestors);
    };
    if (previous) fire(previous, 'out', from.slice(), target, true);
    from.forEach((node, index) => {
      if (node.nodeType !== 11 && !to.includes(node)) fire(node, 'leave', from.slice(index), target, false);
    });
    if (target) fire(target, 'over', to.slice(), previous, true);
    for (let index = to.length; index--;)
      if (to[index].nodeType !== 11 && !from.includes(to[index]))
        fire(to[index], 'enter', to.slice(index), previous, false);
    if (kind === 'pointer') between?.();
  }
};
const primary = navigator.platform.includes('Linux');
let primaryText = '';
// Space only clicks the element that handled its keydown.
let spaced = null;
let press = null,
  last = null,
  sliding = null,
  // The box that a drag of its `resize` grip sizes: [box, x, y, border box width, height, the sizes of its edges, axes].
  resizing = null,
  hoverCheck = null;
// As in Chrome, capture changes take effect before the next pointer event, and after `pointerup` ends the capture.
const settleCapture = data => {
  const pending = pointerCapture,
    current = gotCapture;
  if (pending === current) return;
  if (current) {
    gotCapture = null;
    dispatch(
      current,
      trusted(new PointerEvent('lostpointercapture', mouseInit(data, { cancelable: false })))
    );
  }
  if (pending) {
    gotCapture = pending;
    dispatch(pending, trusted(new PointerEvent('gotpointercapture', mouseInit(data, { cancelable: false }))));
  }
};
// As in Chrome, the hovered element follows DOM, layout and scroll changes under a still pointer, at most every 100 ms.
// A layout without DOM changes, like a transition, checks again until the layouts stop. During a press, a DOM change
// lets a pending pointer capture take effect.
let hoverLayout = 0;
const checkHover = () => {
  hoverCheck = null;
  if (!last || !hovered || (press && !pointerCapture) || pageDrag?.store) return;
  const data = { clientX: last[0], clientY: last[1], buttons: press ? 1 : 0, pointerType: press?.type },
    capture = pointerCapture,
    hit = capture ?? hitAt(last[0], last[1]);
  native++;
  try {
    if (!capture) settleCapture(data);
    hover(hit?.nodeType === 3 ? hit.parentElement : hit, mouseInit(data), () => settleCapture(data));
    settleCapture(data);
  } finally {
    native--;
  }
  hoverVersion = version;
  hoverLayout = moves[0];
};
// Like Chrome, the grip of a box with `resize` is the square in the corner of its padding box.
const grip = (target, x, y) => {
  for (let node = target.nodeType === 1 ? target : target.parentElement; node; node = node.parentElement) {
    const style = getComputedStyle(node),
      kind = style.resize;
    if (kind === 'none' || (style.overflowX === 'visible' && style.overflowY === 'visible')) continue;
    const box = node.getBoundingClientRect(),
      right = box.right - parseFloat(style.borderRightWidth),
      bottom = box.bottom - parseFloat(style.borderBottomWidth);
    if (x < right - 15 || x >= right || y < bottom - 15 || y >= bottom) return null;
    const edges = (...names) =>
      style.boxSizing === 'border-box' ? 0 : names.reduce((sum, name) => sum + parseFloat(style[name]), 0);
    return [
      node,
      x,
      y,
      box.width,
      box.height,
      [
        edges('borderLeftWidth', 'borderRightWidth', 'paddingLeft', 'paddingRight'),
        edges('borderTopWidth', 'borderBottomWidth', 'paddingTop', 'paddingBottom')
      ],
      [kind !== 'vertical' && kind !== 'block', kind !== 'horizontal' && kind !== 'inline']
    ];
  }
  return null;
};
const slide = (node, x) => {
  const rect = node.getBoundingClientRect(),
    thumb = Math.min(rect.height, 16),
    [min, max] = rangeBounds(node);
  setRange(
    node,
    min + Math.min(1, Math.max(0, (x - rect.left - thumb / 2) / (rect.width - thumb || 1))) * (max - min)
  );
};
const mouseInit = (data, extra) => ({
  bubbles: true,
  cancelable: true,
  composed: true,
  view: window,
  clientX: data.clientX,
  clientY: data.clientY,
  screenX: data.screenX ?? data.clientX,
  screenY: data.screenY ?? data.clientY,
  ctrlKey: !!data.ctrlKey,
  metaKey: !!data.metaKey,
  altKey: !!data.altKey,
  shiftKey: !!data.shiftKey,
  button: data.button ?? 0,
  buttons: data.buttons ?? 0,
  detail: data.detail ?? 0,
  movementX: last ? data.clientX - last[0] : 0,
  movementY: last ? data.clientY - last[1] : 0,
  pointerId: data.pointerType === 'pen' ? 2 : 1,
  pointerType: data.pointerType ?? 'mouse',
  pressure: data.pressure,
  tiltX: data.tiltX,
  tiltY: data.tiltY,
  isPrimary: true,
  ...extra
});
// Queue the end event after finished-promise reactions, as browsers do.
internal.__omappDispatch = (name, ids, data = {}) => {
  if (
    transition?._phase === 'animate' &&
    /^(pointer|mouse|click|dblclick|auxclick|contextmenu|wheel|drag|drop)/.test(name)
  )
    ids = ids?.map(() => docView.documentElement._id);
  else if (transitionNodes.size && ids?.some(id => transitionNodes.has(id))) {
    if (transitionNodes.has(ids[0]) && /^(animation|transition)/.test(name))
      data = { ...data, pseudoElement: transitionNodes.get(ids[0]) };
    ids = ids.map(id => (transitionNodes.has(id) ? docView.documentElement._id : id));
  }
  const run = () => {
    native++;
    try {
      return nativeEvent(name, ids, data);
    } finally {
      native--;
    }
  };
  if (/^(animation|transition)(end|cancel)$/.test(name) && cssEvent(name, ids[0], data)) {
    microtask(run);
    return true;
  }
  return run();
};
// Each kind of event has its own functions, so that the engine compiles only what runs often.
const exitPointer = (name, ids, data) => {
  hover(null, data);
  last = null;
  return true;
};
const leaveFullscreen = () => {
  if (fullscreens.length) exitFullscreen(true, true);
  return true;
};
const showWindow = (name, ids, data) => {
  if (windowHidden === data.hidden) return true;
  windowHidden = data.hidden;
  // A hidden page draws no frames, so the update callback would wait for them.
  if (windowHidden && transition)
    skipTransition(transition, new DOMException('Transition was skipped because the page is hidden', 'InvalidStateError'));
  if (!data.quiet) dispatch(document, trusted(new Event('visibilitychange', { bubbles: true })));
  return true;
};
const focusWindow = (name, ids, data) => {
  const focused = name === 'window:focus',
    target = active;
  if (windowFocused === focused) return true;
  windowFocused = focused;
  if (!focused) finishComposition();
  else syncTyping(true);
  if (target)
    call(
      'dom.focus',
      path(target).map(node => node._id),
      ring,
      !focused
    );
  if (data.quiet) return true;
  if (target && !focused) {
    commit(target);
    dispatch(target, trusted(new FocusEvent('blur', { view: window, composed: true })));
    if (active === target)
      dispatch(
        target,
        trusted(new FocusEvent('focusout', { view: window, bubbles: true, composed: true }))
      );
  }
  dispatch(globalThis, new Event(name.slice(7)));
  if (target && focused && active === target) {
    dispatch(target, trusted(new FocusEvent('focus', { view: window, composed: true })));
    if (active === target)
      dispatch(target, trusted(new FocusEvent('focusin', { view: window, bubbles: true, composed: true })));
  }
  return true;
};
const motionEvent = (name, ids, data) => {
  const target = wrap(ids[0]);
  return (
    !!target &&
    dispatch(
      target,
      trusted(
        new (name[0] === 'a' ? AnimationEvent : TransitionEvent)(name, {
          bubbles: true,
          composed: true,
          cancelable: name[0] === 't',
          ...data
        })
      )
    )
  );
};
const changeModifiers = (name, ids, data) => {
  const previous = modifiers;
  modifiers = data;
  for (const [field, key] of Object.entries({
    shiftKey: 'Shift',
    ctrlKey: 'Control',
    altKey: 'Alt',
    metaKey: 'Meta'
  })) {
    if (!!previous[field] !== !!data[field])
      keyEvent(data[field] ? 'keydown' : 'keyup', [], {
        ...data,
        key,
        code: key + 'Left',
        location: 1,
        keyCode: keyCodes[key]
      });
  }
  return true;
};
// The fields of an event with a native key.
const typedKey = data => {
  const raw = data.nativeKey,
    upper = raw.toUpperCase(),
    named = nativeKeys[raw] ?? (/^f\d{1,2}$/.test(raw) ? upper : null);
  const code =
    data.code ||
    (/^[a-z]$/i.test(raw)
      ? 'Key' + upper
      : /^\d$/.test(raw)
        ? 'Digit' + raw
        : (usCodes[raw] ?? named ?? ''));
  // Like Chrome, a key that the input method took has key code 229, and its key is `Process` except on macOS.
  const { ime, ...rest } = data,
    key =
      ime && !navigator.platform.includes('Mac')
        ? 'Process'
        : (named ?? data.keyChar ?? (data.shiftKey ? upper : raw)),
    numpad = /^Numpad(\d)$/.exec(code);
  // Letters take the key code of the layout, other keys the one of their physical key.
  return {
    ...rest,
    key,
    code,
    location: code.startsWith('Numpad') ? 3 : /^(Shift|Control|Alt|Meta)Right$/.test(code) ? 2 : 0,
    keyCode: ime
      ? 229
      : (keyCodes[key] ??
        (numpad
          ? 96 + Number(numpad[1])
          : /^[a-z]$/i.test(raw)
            ? upper.charCodeAt(0)
            : /^Digit\d$/.test(code)
              ? code.charCodeAt(5)
              : /^F\d+$/.test(code)
                ? 111 + Number(code.slice(1))
                : (keyCodes[code] ?? (/^\d$/.test(raw) ? raw.charCodeAt(0) : 0))))
  };
};
const keyPress = (target, event) => {
  const { key, code, location, repeat, shiftKey, altKey } = event,
    char = key === 'Enter' ? 13 : key.codePointAt(0);
  return dispatch(
    target,
    trusted(
      new KeyboardEvent('keypress', {
        bubbles: true,
        cancelable: true,
        composed: true,
        key,
        code,
        location,
        repeat,
        shiftKey,
        altKey,
        keyCode: char,
        charCode: char
      })
    )
  );
};
// Returns true when the terminal takes the key.
const terminalKey = (name, target, session, event, data) => {
  const mac = navigator.platform.includes('Mac'),
    lower = event.key.toLowerCase(),
    down = name === 'keydown';
  // Copy and paste are Cmd+C and Cmd+V on macOS, and Ctrl+Shift+C and Ctrl+Shift+V elsewhere, because Ctrl+C is for the program.
  if (!mac && down && event.ctrlKey && event.shiftKey && (lower === 'c' || lower === 'v')) {
    if (lower === 'v') internal.__omappClipboard('paste', call('dom.clipboard') || {});
    else {
      const items = internal.__omappClipboard('copy');
      if (items) call('dom.clipboard', items);
    }
    return true;
  }
  if (mac && down && event.metaKey && !event.ctrlKey && !event.altKey && lower === 'a') {
    terminalCall('control', session, 4, 0);
    return true;
  }
  if (
    !(mac && event.metaKey) &&
    terminalCall(
      'key',
      session,
      down ? (event.repeat ? 2 : 1) : 0,
      data.nativeKey,
      data.keyChar ?? '',
      terminalMods(event) | (target.hasAttribute('option-as-alt') ? 16 : 0)
    )
  )
    return true;
  return false;
};
const keyUp = (target, tag, type, event, plain, armed) => {
  if (
    event.key === ' ' &&
    armed === target &&
    plain &&
    (tag === 'button' ||
      /^(button|submit|reset|image|checkbox)$/.test(type) ||
      (type === 'radio' && !target.checked) ||
      tag === 'summary') &&
    !disabled(target)
  )
    fireClick(target, { detail: 0 }, true);
  return true;
};
// At a soft wrap, use the box of the next character to find the caret's line.
const lineBox = (node, text, at) =>
  (at < text.length &&
    text[at] !== '\n' &&
    textCall('dom.textRect', node._id, at, at + (text.codePointAt(at) > 0xffff ? 2 : 1))[0]) ||
  textCall('dom.textRect', node._id, at, at)[0];
const moveCaret = (state, target, event, mac, start, end) => {
  const word = mac ? event.altKey : event.ctrlKey,
    documentEdge = mac ? event.metaKey : event.ctrlKey;
  const horizontal = ['ArrowLeft', 'ArrowRight'].includes(event.key),
    pos = state.end;
  // Like Chrome, left and right follow the direction of the block.
  const right =
    ['ArrowRight', 'ArrowDown', 'End'].includes(event.key) !==
    (horizontal && rtlBlock(editable(target) ? target : selection.focusNode));
  const unit =
    (documentEdge && !horizontal) || (mac && ['Home', 'End'].includes(event.key))
      ? 'documentboundary'
      : ['Home', 'End'].includes(event.key) || (mac && event.metaKey && horizontal)
        ? 'lineboundary'
        : horizontal
          ? word
            ? 'word'
            : 'character'
          : 'line';
  if (!editable(target)) {
    selection.modify(event.shiftKey ? 'extend' : 'move', right ? 'forward' : 'backward', unit);
    return;
  }
  let next = pos, box, goal;
  if (target.localName === 'textarea' && (unit === 'line' || unit === 'lineboundary')) {
    laidOut();
    box = lineBox(target, state.text, pos);
  }
  if (box) {
    const middle = rect => rect[1] + rect[3] / 2;
    if (unit === 'lineboundary') {
      const edges = [-1e6, 1e6].map(x => textCall('dom.textIndex', target._id, x, middle(box)));
      next = Math[right ? 'max' : 'min'](...edges);
      // A wrapped line ends after its last spaces.
      if (right) while (/[ \t]/.test(state.text[next] ?? '')) next++;
    } else {
      // Up and Down keep the original column when they cross a short line.
      goal = target._goal ?? box[0];
      let y = middle(box);
      for (let i = 0; i < 64; i++) {
        y += right ? box[3] : -box[3];
        next = textCall('dom.textIndex', target._id, goal, y);
        let to = lineBox(target, state.text, next);
        // At a wrap, stay on the line closest to y.
        if (to && next && state.text[next - 1] !== '\n') {
          const before = textBoundary(state.text, next, false),
            last = lineBox(target, state.text, before);
          if (last && Math.abs(middle(last) - y) < Math.abs(middle(to) - y)) [next, to] = [before, last];
        }
        if (!to || next === (right ? state.text.length : 0) || Math.abs(to[1] - box[1]) > box[3] / 2) break;
      }
    }
  } else if (unit === 'documentboundary') next = right ? state.text.length : 0;
  else if (unit === 'lineboundary')
    next = right
      ? state.text.indexOf('\n', pos) < 0
        ? state.text.length
        : state.text.indexOf('\n', pos)
      : pos === 0
        ? 0
        : state.text.lastIndexOf('\n', pos - 1) + 1;
  else if (!event.shiftKey && start !== end && horizontal && !word) next = right ? end : start;
  else if (horizontal) next = textBoundary(state.text, pos, right, word);
  else {
    const lineStart = pos ? state.text.lastIndexOf('\n', pos - 1) + 1 : 0,
      column = pos - lineStart;
    const lineEnd = state.text.indexOf('\n', pos);
    if (right) {
      const nextEnd = state.text.indexOf('\n', lineEnd + 1);
      next =
        lineEnd < 0
          ? state.text.length
          : Math.min(lineEnd + 1 + column, nextEnd < 0 ? state.text.length : nextEnd);
    } else {
      const previousStart = state.text.lastIndexOf('\n', lineStart - 2) + 1;
      next = lineStart === 0 ? 0 : Math.min(previousStart + column, lineStart - 1);
    }
    if (/^[\ud800-\udbff][\udc00-\udfff]/.test(state.text.slice(next - 1, next + 1))) next--;
  }
  const anchor = event.shiftKey ? state.start : next;
  target.setSelectionRange(
    Math.min(anchor, next),
    Math.max(anchor, next),
    next < anchor ? 'backward' : next > anchor || !mac ? 'forward' : 'none',
    true
  );
  if (goal !== undefined) target._goal = goal;
};
// Returns true when the edited field takes the key.
const editKey = (state, target, tag, event, plain, mac, primary, lower) => {
  const start = Math.min(state.start, state.end),
    end = Math.max(state.start, state.end);
  if (primary && !event.altKey && (lower === 'z' || (!mac && !event.shiftKey && lower === 'y'))) {
    edit(event.shiftKey || lower === 'y' ? 'redo' : 'undo');
    return true;
  }
  const backward =
    event.key === 'Backspace' ||
    (mac && event.ctrlKey && !event.metaKey && !event.altKey && event.key === 'h');
  const forward =
    event.key === 'Delete' ||
    (mac && event.ctrlKey && !event.metaKey && !event.altKey && event.key === 'd');
  if (backward || forward) {
    const word = mac
      ? event.altKey && !event.metaKey && !event.ctrlKey
      : event.ctrlKey && !event.altKey && !event.metaKey;
    const line = mac && event.metaKey && !event.ctrlKey && !event.altKey;
    if (word || line || (!event.altKey && !event.metaKey && (!event.ctrlKey || mac))) {
      remove(state, forward, line ? 'lineboundary' : word ? 'word' : 'character');
      return true;
    }
  }
  if (event.key === 'Enter' && plain && (tag === 'textarea' || target.isContentEditable)) {
    internal.__omappInput(
      '\n',
      state.rich ? null : start,
      state.rich ? null : end,
      false,
      null,
      tag === 'textarea' || event.shiftKey ? 'insertLineBreak' : 'insertParagraph'
    );
    return true;
  }
  if (['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'Home', 'End'].includes(event.key)) {
    moveCaret(state, target, event, mac, start, end);
    return true;
  }
  return false;
};
const enterInInput = target => {
  if (editable(target))
    dispatch(
      target,
      trusted(
        new InputEvent('beforeinput', {
          bubbles: true,
          cancelable: true,
          composed: true,
          inputType: 'insertLineBreak',
          data: null
        })
      )
    );
  commit(target);
  const form = target.form;
  if (form && active === target) {
    const submit = controlsOf(form).find(control =>
      control.localName === 'button' ? control.type === 'submit' : /^(submit|image)$/.test(control.type)
    );
    if (submit) {
      if (!disabled(submit)) fireClick(submit, { detail: 0 }, true);
    } else if (
      [...form.elements].filter(control => editable(control) && control.localName === 'input').length ===
      1
    )
      submitForm(form, null);
  }
};
const closeWatcher = () => {
  const top = watchers.findLast(watcher => watcher._popover || watcher.closedBy !== 'none');
  if (!top) return false;
  if (top._popover) hidePopover(top, true, true);
  else if (dispatch(top, trusted(new Event('cancel', { cancelable: true })))) top.close();
  return true;
};
const selectKey = (target, event) => {
  const list = selectedness(target, true).filter(option => !disabled(option)),
    index = list.findIndex(option => option._current);
  const next =
    event.key.length === 1
      ? (list.find(
          (option, i) => i > index && option.text.toLowerCase().startsWith(event.key.toLowerCase())
        ) ?? list.find(option => option.text.toLowerCase().startsWith(event.key.toLowerCase())))
      : list[
          event.key === 'Home' || event.key === 'PageUp'
            ? 0
            : event.key === 'End' || event.key === 'PageDown'
              ? list.length - 1
              : Math.max(0, Math.min(list.length - 1, index + (event.key === 'ArrowDown' ? 1 : -1)))
        ];
  if (next) pickOption(target, next);
};
const rangeKey = (target, event) => {
  const [min, max, step] = rangeBounds(target),
    unit = step || (max - min) / 100,
    key = event.key,
    before = target.value;
  setRange(
    target,
    key === 'Home'
      ? min
      : key === 'End'
        ? max
        : Number(before) +
          (/Up|Right/.test(key) ? 1 : -1) *
            (key.startsWith('Page') ? Math.max(unit, (max - min) / 10) : unit)
  );
  if (target.value !== before) {
    interacted(target);
    dispatch(target, trusted(new Event('change', { bubbles: true })));
  }
};
const radioKey = (target, event) => {
  const list = group(target).filter(radio => radio === target || focusable(radio)),
    back =
      /Up|Left/.test(event.key) !==
      (/Left|Right/.test(event.key) && getComputedStyle(target).direction === 'rtl');
  const next = list[(list.indexOf(target) + (back ? -1 : 1) + list.length) % list.length];
  if (next !== target) {
    next.focus();
    fireClick(next, { detail: 0 }, true);
  }
};
const scrollByKey = (event, sign) => {
  // Like Chrome: the focused box, or else the box of the last press, or the nearest ancestor that can scroll that way. Then the page.
  const x = /Left|Right/.test(event.key),
    root = docView.scrollingElement;
  let box = active ?? scrollStart;
  for (; box && box !== root && box.nodeType === 1; box = box.parentElement) {
    const style = getComputedStyle(box),
      at = x ? box.scrollLeft : box.scrollTop,
      range = x ? box.scrollWidth - box.clientWidth : box.scrollHeight - box.clientHeight;
    // A box that scrolls from its end has offsets from -range to 0.
    const flex = style.display.endsWith('flex'),
      low = (
        x
          ? (style.direction === 'rtl') !== (flex && style.flexDirection === 'row-reverse')
          : flex && style.flexDirection === 'column-reverse'
      )
        ? -range
        : 0;
    if (
      /auto|scroll/.test(x ? style.overflowX : style.overflowY) &&
      (sign > 0 ? at < low + range : at > low)
    )
      break;
  }
  if (!box?.isConnected || box.nodeType !== 1 || box === docView.body) box = root;
  const size = x ? box.clientWidth : box.clientHeight,
    step = /Arrow/.test(event.key)
      ? 40
      : /Home|End/.test(event.key)
        ? x
          ? box.scrollWidth
          : box.scrollHeight
        : Math.max(size * 0.875, size - 20);
  box.scrollBy({ [x ? 'left' : 'top']: sign * step, behavior: 'smooth' });
};
const moveFocus = event => {
  // Wrap only records whose tabIndex can be 0 or more: wrappers live until their nodes leave the page.
  // Without a focused element, Tab starts at the last press or the place of the removed focused element: the
  // count of candidates before that place in the composed tree.
  const [at, before] = active ? [] : (navStart ?? []),
    end = {};
  laidOut();
  const found = [],
    stack = [records[0]],
    scrollers = new Set();
  let boundary = -1;
  while (stack.length) {
    const rec = stack.pop(),
      tag = rec.tag;
    if (rec === end) {
      boundary = found.length;
      continue;
    }
    if (rec === before?._m) boundary = found.length;
    if (
      tag[0] !== '#' &&
      (rec.attrs.has('tabindex') ||
        rec.attrs.has('contenteditable') ||
        tag.includes('-') ||
        /^(input|textarea|button|select|iframe|summary|terminal)$/.test(tag) ||
        ((tag === 'a' || tag === 'area') && rec.attrs.has('href')))
    ) {
      const node = of(rec);
      if (
        (/^\s*[+-]?\d/.test(rec.attrs.get('tabindex') ?? '') ? node.tabIndex >= 0 : tag !== 'dialog') &&
        focusable(node) &&
        !(node.isContentEditable && node.parentElement?.isContentEditable) &&
        // Tab enters a radio group at the checked radio and leaves it on the next press.
        (tag !== 'input' ||
          node.type !== 'radio' ||
          node === active ||
          (radios => !radios.includes(active) && (node.checked || !radios.some(radio => radio.checked)))(group(node)))
      )
        found.push(node);
    } else if (tag[0] !== '#' && overflows(rec.id)) {
      const node = of(rec);
      if (focusable(node)) {
        scrollers.add(node);
        found.push(node);
      }
    }
    const assigned =
        tag === 'slot' && of(rec) instanceof HTMLSlotElement
          ? call('dom.assignedNodes', rec.id, false)
          : null,
      kids = assigned?.length ? assigned.map(id => records[id]) : (rec.shadow ?? rec).kids;
    if (rec === at?._m) {
      if (before === undefined) boundary = found.length;
      else if (before === null) stack.push(end);
    }
    for (let index = kids.length; index--;) stack.push(kids[index]);
  }
  // Like Chrome, a scroller is a Tab stop only when nothing in it is one.
  const sorted = found
      .map((node, order) => [node.tabIndex > 0 ? node.tabIndex : Infinity, order, node])
      .filter(entry => !scrollers.has(entry[2]) || !entry[2].contains(found[entry[1] + 1] ?? null))
      .sort((a, b) => a[0] - b[0] || a[1] - b[1]),
    list = sorted.map(entry => entry[2]),
    index = list.indexOf(active);
  let next =
    index < 0
      ? event.shiftKey
        ? list.length - 1
        : 0
      : (index + (event.shiftKey ? -1 : 1) + list.length) % list.length;
  if (index < 0 && boundary >= 0) {
    const from = event.shiftKey
      ? sorted.findLastIndex(entry => entry[1] < boundary)
      : sorted.findIndex(entry => entry[1] >= boundary);
    if (from >= 0) next = from;
  }
  // Like Chrome, keyboard focus selects all the text of an input. A textarea keeps its selection.
  const node = list[next],
    all = node instanceof HTMLInputElement && editable(node) && node !== active;
  if (all) node.setSelectionRange(0, shownText(node).length, 'none', true);
  if (node && node !== active) mouseFocus = false;
  node?.focus();
};
const keyEvent = (name, ids, data) => {
  // As in Chrome, the page gets no keys during a drag, and Escape cancels it.
  if (pageDrag?.store) {
    if (name === 'keydown' && (nativeKeys[data.nativeKey] ?? data.key) === 'Escape' && !pageDrag.ended) endPageDrag(...(last ?? [0, 0]), true, true);
    return true;
  }
  if (name === 'keydown' && !hadKey && !data.metaKey && !data.ctrlKey && !data.altKey) {
    hadKey = true;
    if (active && !ring)
      call(
        'dom.focus',
        path(active).map(node => node._id),
        (ring = true),
        !windowFocused
      );
  }
  const target = active ?? docView.body;
  if (!target) return false;
  if (data.nativeKey !== undefined) data = typedKey(data);
  if (name === 'keydown' && data.key === 'Escape' && fullscreens.length) {
    exitFullscreen(true);
    return false;
  }
  const event = trusted(
    new KeyboardEvent(name, {
      bubbles: true,
      cancelable: true,
      composed: true,
      isComposing: composition !== null,
      ...data
    })
  );
  const armed = spaced;
  if (event.key === ' ') spaced = null;
  if (!dispatch(target, event)) return false;
  if (event.isComposing || event.keyCode === 229) return true;
  if (event.key === ' ' && name === 'keydown' && active === target) spaced = target;
  // Like Chrome, keys that type a character, and Enter, fire `keypress`. Canceling it stops the text.
  if (
    name === 'keydown' &&
    !event.metaKey &&
    !event.ctrlKey &&
    (event.key === 'Enter' || [...event.key].length === 1)
  ) {
    if (!keyPress(target, event)) return false;
  }
  const plain = !event.metaKey && !event.ctrlKey && !event.altKey,
    tag = target.localName,
    type = tag === 'input' ? target.type : '';
  const session = data.nativeKey !== undefined && terminalOf(target);
  if (session) {
    if (terminalKey(name, target, session, event, data)) return false;
    if (name === 'keyup') return true;
  }
  if (name === 'keyup') return keyUp(target, tag, type, event, plain, armed);
  const state = editingState(),
    mac = navigator.platform.includes('Mac'),
    primary = mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey,
    lower = event.key.toLowerCase();
  if (tag === 'input' && plain && event.key === 'ArrowDown' && target.list) {
    openSelect(target);
    return false;
  }
  if (primary && !event.altKey && lower === 'a') {
    edit('selectAll');
    return false;
  }
  if (state && editKey(state, target, tag, event, plain, mac, primary, lower)) return false;
  if (event.key === 'Enter' && plain && tag === 'input' && !/^(button|submit|reset|image)$/.test(type)) {
    enterInInput(target);
    return false;
  }
  if (
    event.key === 'Enter' &&
    plain &&
    (tag === 'button' ||
      /^(button|submit|reset|image)$/.test(type) ||
      ((tag === 'a' || tag === 'area') && target.hasAttribute('href')) ||
      tag === 'summary') &&
    !disabled(target)
  ) {
    fireClick(target, { detail: 0 }, true);
    return false;
  }
  if (event.key === 'Escape' && closeWatcher()) return false;
  if (tag === 'select' && plain && event.key === ' ') {
    openSelect(target);
    return false;
  }
  if (
    (tag === 'select' &&
      plain &&
      !disabled(target) &&
      /^(ArrowUp|ArrowDown|Home|End|PageUp|PageDown)$/.test(event.key)) ||
    (tag === 'select' && plain && event.key.length === 1 && event.key !== ' ')
  ) {
    selectKey(target, event);
    return false;
  }
  if (
    tag === 'input' &&
    type === 'range' &&
    plain &&
    !disabled(target) &&
    /^(Arrow(Up|Down|Left|Right)|Home|End|Page(Up|Down))$/.test(event.key)
  ) {
    rangeKey(target, event);
    return false;
  }
  if (type === 'radio' && plain && /^Arrow(Up|Down|Left|Right)$/.test(event.key)) {
    radioKey(target, event);
    return false;
  }
  const sign =
    plain &&
    (!event.shiftKey || event.key === ' ') &&
    !editable(target) &&
    !target.isContentEditable &&
    tag !== 'select' &&
    !(event.key === ' ' && activation(target))
      ? {
          ' ': event.shiftKey ? -1 : 1,
          PageDown: 1,
          PageUp: -1,
          ArrowDown: 1,
          ArrowUp: -1,
          ArrowRight: 1,
          ArrowLeft: -1,
          Home: -1,
          End: 1
        }[event.key]
      : 0;
  if (sign) {
    scrollByKey(event, sign);
    return false;
  }
  if (event.key === 'Tab' && !event.metaKey && !event.ctrlKey && !event.altKey) {
    moveFocus(event);
    return false;
  }
  return true;
};
const isLocated = data => Number.isFinite(data.clientX) && Number.isFinite(data.clientY);
const elementOf = (ids, data) => {
  const hit = pointerCapture ?? wrap(ids[0]) ?? (isLocated(data) ? hitAt(data.clientX, data.clientY) : null);
  return hit?.nodeType === 3 ? hit.parentElement : hit;
};
// Data without a position gets the last one.
const located = data =>
  isLocated(data)
    ? data
    : {
        ...data,
        clientX: Number.isFinite(data.clientX) ? data.clientX : (last?.[0] ?? 0),
        clientY: Number.isFinite(data.clientY) ? data.clientY : (last?.[1] ?? 0)
      };
const clickEvent = (name, ids, data) => {
  const element = elementOf(ids, data);
  data = located(data);
  if (element) {
    fireClick(element, mouseInit(data), true);
    if (data.detail === 2) dispatch(element, trusted(new MouseEvent('dblclick', mouseInit(data))));
  }
  return !!element;
};
const wheelEvent = (name, ids, data) => {
  const element = elementOf(ids, data);
  data = located(data);
  const target = element ?? docView.body,
    result =
      !target ||
      dispatch(
        target,
        trusted(
          new WheelEvent(
            'wheel',
            mouseInit(data, {
              deltaX: data.deltaX ?? 0,
              deltaY: data.deltaY ?? 0,
              deltaMode: data.deltaMode ?? 0,
              wheelDeltaX: data.wheelDeltaX,
              wheelDeltaY: data.wheelDeltaY
            })
          )
        )
      );
  last = [data.clientX, data.clientY];
  return result;
};
const terminalPointer = (name, element, data) => {
  // A terminal gets the pointer while a button is down, also outside its box, and every move above it.
  if (terminalDrag && name !== 'pointerdown') {
    if (terminalOf(terminalDrag))
      terminalMouse(
        terminalOf(terminalDrag),
        name === 'pointerup' ? 1 : 2,
        name === 'pointerup' ? ([1, 3, 2][data.button ?? 0] ?? 0) : 0,
        data
      );
    if (name === 'pointerup' && !data.buttons) terminalDrag = null;
  } else if (name === 'pointermove') {
    // A button that went down elsewhere, as on a splitter, selects nothing here.
    const move = (terminalHover || terminalOf(element)) && { ...data, buttons: 0 };
    // The terminal that the pointer leaves takes away the underline of its link.
    if (terminalHover !== element && terminalOf(terminalHover)) terminalMouse(terminalOf(terminalHover), 2, 0, move);
    terminalHover = terminalOf(element) ? element : null;
    if (terminalHover) terminalMouse(terminalOf(element), 2, 0, move);
  }
};
const lightDismiss = (target, first, data) => {
  if (autos.length || hints.length) {
    const clicked = nearestPopover(target, [...autos, ...hints]),
      invoker =
        path(target)
          .map(node => node.nodeType === 1 && invoked(node))
          .find(popover => popover?._popover && popover._popover !== 'manual') ?? null;
    const ancestor = position(clicked) > position(invoker) ? clicked : invoker;
    if (first) pressedPopover = ancestor;
    else {
      const same = ancestor === pressedPopover;
      pressedPopover = null;
      if (same) hideUntil(ancestor ?? document);
    }
  }
  if (dialogs.length) {
    let clicked = path(target).find(node => node.localName === 'dialog' && dialogs.includes(node)) ?? null;
    if (clicked === target && clicked._modal) {
      const box = clicked.getBoundingClientRect();
      if (
        data.clientX < box.left ||
        data.clientY < box.top ||
        data.clientX >= box.right ||
        data.clientY >= box.bottom
      )
        clicked = null;
    }
    if (first) pressedDialog = clicked;
    else {
      const same = clicked === pressedDialog,
        top = dialogs.at(-1);
      pressedDialog = null;
      if (same && top && top !== clicked && top.closedBy === 'any') top.requestClose();
    }
  }
};
const startEditDrag = (focus, offset, data) => {
  const anchor = data.shiftKey ? (internal.__omappEditing()?.start ?? offset) : offset;
  const granularity = data.shiftKey ? 1 : Math.min(3, data.detail ?? 1);
  const [start, end] =
    granularity > 1 ? selectionExtent(shownText(focus), offset, granularity) : [anchor, offset];
  focus.setSelectionRange(
    Math.min(start, end),
    Math.max(start, end),
    end < start ? 'backward' : navigator.platform.includes('Mac') ? 'none' : 'forward',
    true
  );
  selectionDrag = {
    host: focus,
    offset: start,
    endOffset: end,
    granularity,
    x: data.clientX,
    y: data.clientY
  };
};
const startTextDrag = (target, focus, data) => {
  const host = focus?.isContentEditable ? focus : real(target).getRootNode();
  const point = docView.caretRangeFromPoint(data.clientX, data.clientY);
  if (point && host.contains(point.startContainer)) {
    const [mode, boundary] = call('dom.userSelect', point.startContainer._id);
    if (
      mode !== 'none' &&
      dispatch(
        point.startContainer,
        trusted(new Event('selectstart', { bubbles: true, cancelable: true }))
      )
    ) {
      const granularity = data.shiftKey ? 1 : Math.min(3, data.detail ?? 1);
      const range = selectionRange(point.startContainer, point.startOffset, granularity, mode, boundary);
      if (data.shiftKey && host.contains(selection.anchorNode))
        selection.extend(range.endContainer, range.endOffset);
      else
        selection.setBaseAndExtent(
          range.startContainer,
          range.startOffset,
          range.endContainer,
          range.endOffset
        );
      selectionDrag = {
        host,
        node: selection.anchorNode,
        offset: selection.anchorOffset,
        endNode: selection.focusNode,
        endOffset: selection.focusOffset,
        granularity,
        x: data.clientX,
        y: data.clientY
      };
    }
  }
};
const pressOn = (target, button, blocked, data) => {
  if (button === 0) selectionDrag = null;
  const source = button === 0 && draggableOf(target);
  if (source) pageDrag = { source, x: data.clientX, y: data.clientY };
  const focus = path(target).find(
    node =>
      node._shadow?.delegatesFocus ||
      (focusable(node, true) && !(node.isContentEditable && node.parentElement?.isContentEditable))
  );
  const offset =
    editable(focus) && button === 0 ? textCall('dom.textIndex', focus._id, data.clientX, data.clientY) : 0;
  // Like Chrome, a press that moves the focus forgets the last key, and one that focuses an element makes it a mouse focus.
  if (focus ? focus !== active : button === 0 && active) {
    hadKey = false;
    if (focus) mouseFocus = true;
  }
  if (focus) focus.focus({ preventScroll: true });
  else if (button === 0) active?.blur();
  scrollStart = target.nodeType === 1 ? target : target.parentElement;
  if (button === 0 && (focus?.localName === 'select' || focus?.list)) openSelect(focus);
  resizing = button === 0 ? grip(target, data.clientX, data.clientY) : null;
  if (resizing) {
    // The grip takes the drag, so no text gets selected.
  } else if (terminalOf(focus)) {
    terminalDrag = focus;
    terminalMouse(terminalOf(focus), 0, [1, 3, 2][button] ?? 0, data);
  } else if (button === 0 && focus?.localName === 'input' && focus.type === 'range') {
    sliding = [focus, focus.value];
    slide(focus, data.clientX);
  } else if (button === 0 && editable(focus)) {
    startEditDrag(focus, offset, data);
  } else if (button === 0 && !blocked && !pageDrag && call('dom.userSelect', target._id)[0] !== 'none') {
    startTextDrag(target, focus, data);
  }
};
const resizeBox = (data, ended) => {
  // Like Chrome, the border box is at least 16px on each axis.
  const [node, x, y, width, height, edges, axes] = resizing;
  if (axes[0]) node.style.width = Math.max(Math.max(width + data.clientX - x, 16) - edges[0], 0) + 'px';
  if (axes[1]) node.style.height = Math.max(Math.max(height + data.clientY - y, 16) - edges[1], 0) + 'px';
  if (ended) resizing = null;
};
const slideRange = (data, ended) => {
  slide(sliding[0], data.clientX);
  if (ended) {
    if (sliding[0].value !== sliding[1]) {
      interacted(sliding[0]);
      dispatch(sliding[0], trusted(new Event('change', { bubbles: true })));
    }
    sliding = null;
  }
};
const openContextMenu = (target, data) => {
  const element = target.nodeType === 1 ? target : target.parentElement,
    link = element?.closest?.('a[href]'),
    media = element?.closest?.('img,video,audio,canvas'),
    field = element?.closest?.('input,textarea,[contenteditable=""],[contenteditable="true"]'),
    selection = getSelection?.(),
    selected = String(selection ?? ''),
    rect = selected && selection.rangeCount ? selection.getRangeAt(0).getBoundingClientRect() : null,
    control = element?.closest?.('input,textarea,select,button'),
    kind = media?.localName,
    playing = kind === 'video' || kind === 'audio';
  host('dom.contextMenu', {
    x: data.clientX,
    y: data.clientY,
    linkURL: link?.href ?? '',
    linkText: link?.textContent ?? '',
    pageURL: location.href,
    frameURL: location.href,
    srcURL: media?.currentSrc ?? media?.src ?? '',
    mediaType: kind === 'img' ? 'image' : (kind ?? 'none'),
    hasImageContents: kind === 'img',
    isEditable: !!field,
    selectionText: selected,
    titleText: element?.title ?? '',
    altText: media?.alt ?? '',
    suggestedFilename: link?.download ?? '',
    misspelledWord: '',
    dictionarySuggestions: [],
    selectionRect: rect ? { x: Math.round(rect.x), y: Math.round(rect.y), width: Math.round(rect.width), height: Math.round(rect.height) } : { x: 0, y: 0, width: 0, height: 0 },
    frameCharset: (target.ownerDocument ?? target).characterSet,
    referrerPolicy: 'default',
    // The names of Chromium's form control types.
    formControlType: !control ? 'none'
      : control.localName === 'input' ? 'input-' + (control.type === 'tel' ? 'telephone' : control.type)
      : control.localName === 'textarea' ? 'text-area'
      : control.localName === 'select' ? (control.multiple ? 'select-multiple' : 'select-one')
      : control.type === 'submit' ? 'submit-button' : control.type === 'reset' ? 'reset-button' : 'button-button',
    spellcheckEnabled: false,
    menuSourceType: 'mouse',
    mediaFlags: {
      inError: playing && !!media.error,
      isPaused: playing && media.paused,
      isMuted: playing && media.muted,
      canSave: (playing || kind === 'img') && !!(media.currentSrc || media.src),
      hasAudio: kind === 'audio',
      isLooping: playing && media.loop,
      isControlsVisible: playing && media.controls,
      canToggleControls: kind === 'video',
      canPrint: false,
      canRotate: false,
      canShowPictureInPicture: false,
      isShowingPictureInPicture: false,
      canLoop: playing
    },
    editFlags: {
      canUndo: !!field,
      canRedo: !!field,
      canCut: !!field && !!selected,
      canCopy: !!selected,
      canPaste: !!field,
      canDelete: !!field && !!selected,
      canSelectAll: true,
      canEditRichly: false
    }
  });
};
const dragSelection = data => {
  const { host, node, offset, endNode, endOffset, granularity } = selectionDrag;
  selectionDrag.x = data.clientX;
  selectionDrag.y = data.clientY;
  if (editable(host)) {
    let end = textCall('dom.textIndex', host._id, data.clientX, data.clientY),
      start = offset;
    if (granularity > 1) {
      const extent = selectionExtent(shownText(host), end, granularity);
      [start, end] = end < offset ? [endOffset, extent[0]] : [offset, Math.max(endOffset, extent[1])];
    }
    host.setSelectionRange(
      Math.min(start, end),
      Math.max(start, end),
      end < start ? 'backward' : navigator.platform.includes('Mac') ? 'none' : 'forward',
      true
    );
  } else {
    const point = docView.caretRangeFromPoint(data.clientX, data.clientY);
    if (point && host.contains(point.startContainer)) {
      const [mode, boundary] = call('dom.userSelect', point.startContainer._id);
      const range = selectionRange(point.startContainer, point.startOffset, granularity, mode, boundary);
      const backward = comparePoints(point.startContainer, point.startOffset, node, offset) < 0;
      const side = backward === (mode === 'none') ? 'end' : 'start';
      selection.setBaseAndExtent(
        backward ? endNode : node,
        backward ? endOffset : offset,
        range[side + 'Container'],
        range[side + 'Offset']
      );
    }
  }
};
const releaseOn = (target, button, blocked, init, data) => {
  const down = path(press.target),
    common = path(target).find(node => node.nodeType === 1 && down.includes(node)),
    detail = press.detail;
  if (!blocked && common?.isConnected) {
    if (button === 0) {
      fireClick(common, { ...init, detail }, true);
      if (detail === 2) dispatch(common, trusted(new MouseEvent('dblclick', { ...init, detail })));
    } else if (
      dispatch(common, trusted(new PointerEvent('auxclick', { ...init, detail }))) &&
      button === 1
    ) {
      const link = path(common).find(
        node => /^(a|area)$/.test(node.localName) && node.hasAttribute('href')
      );
      if (link) openWindow(link.href, '', '', 'background-tab');
      // On Linux a middle click pastes the primary selection at the caret of the pressed field.
      else if (primary && internal.__omappEditing()) {
        const text = call('dom.primary', null);
        if (text) internal.__omappInput(text, undefined, undefined, false, null, 'insertFromPaste');
      }
    }
  }
  // On Linux the selected text is the primary selection. A password stays out of it.
  if (primary && button === 0) {
    const state = internal.__omappEditing(),
      field = state && !active?.isContentEditable,
      text = field
        ? active.type === 'password'
          ? ''
          : state.text.slice(Math.min(state.start, state.end), Math.max(state.start, state.end))
        : String(getSelection());
    if (text && text !== primaryText) call('dom.primary', (primaryText = text));
  }
};
const pointerEvent = (name, ids, data) => {
  // A native menu or an open select list can take the release of a press.
  if (
    name === 'pointerdown' &&
    press &&
    !pageDrag?.store &&
    data.buttons === [1, 4, 2, 8, 16][data.button ?? 0]
  )
    press = pointerCapture = sliding = null;
  const element = elementOf(ids, data);
  data = located(data);
  if (pageDrag?.store) return pageDragged(name, data);
  if (name === 'pointerdown') finishComposition();
  // Like Chrome, a new capture target gets the pointer boundary events, then `gotpointercapture`, then the mouse ones.
  if (!pointerCapture) settleCapture(data);
  hover(element, mouseInit(data), () => settleCapture(data));
  hoverVersion = version;
  hoverLayout = moves[0];
  settleCapture(data);
  if (terminalDrag || name === 'pointermove') terminalPointer(name, element, data);
  const target = element ?? sliding?.[0] ?? (selectionDrag ? selectionDrag.host : null),
    button = data.button ?? 0,
    init = mouseInit(data, name === 'pointermove' ? { button: -1, detail: 0 } : { detail: 0 });
  last = [data.clientX, data.clientY];
  if (name === 'pointerdown' && target)
    call(
      'dom.active',
      labeled(path(target)).map(node => node._id)
    );
  if (name === 'pointerup' && !data.buttons) call('dom.active', []);
  if (!target) return false;
  const first = name === 'pointerdown' && (!press || press.button === button),
    ended = name === 'pointerup' && !data.buttons;
  if (first) {
    press = { target, button, detail: data.detail ?? 1, mouse: true, id: init.pointerId, type: init.pointerType };
  }
  if (first || ended) lightDismiss(target, first, data);
  const result = dispatch(
    target,
    trusted(new PointerEvent(first ? 'pointerdown' : ended ? 'pointerup' : 'pointermove', init))
  );
  if (first && !result) press.mouse = false;
  const blocked = path(target).some(
    node => node.nodeType === 1 && /^(button|input|select|textarea)$/.test(node.localName) && disabled(node)
  );
  const moved = name === 'pointermove',
    down = trusted(
      new MouseEvent(name === 'pointerdown' ? 'mousedown' : name === 'pointerup' ? 'mouseup' : 'mousemove', {
        ...init,
        button: moved ? 0 : button,
        detail: moved ? 0 : (press?.detail ?? data.detail ?? 1)
      })
    );
  if (moved) eventState(down).which = 0;
  // Disabled controls get no mouse events, but a press on them still moves the focus.
  const mouse = (press?.mouse ?? true) && (blocked || dispatch(target, down));
  if (
    pageDrag &&
    moved &&
    data.buttons & 1 &&
    Math.max(Math.abs(data.clientX - pageDrag.x), Math.abs(data.clientY - pageDrag.y)) * devicePixelRatio >= 4
  )
    startPageDrag(target, init);
  if (ended || name === 'pointerdown') pageDrag = null;
  // Like Chrome, every press sets the place where Tab starts.
  if (name === 'pointerdown') navStart = [target.nodeType === 1 ? target : target.parentElement];
  if (name === 'pointerdown' && mouse) pressOn(target, button, blocked, data);
  if (resizing && name !== 'pointerdown') resizeBox(data, ended);
  if (sliding && name !== 'pointerdown') slideRange(data, ended);
  if (
    name === 'pointerdown' &&
    !blocked &&
    (button === 2 || (button === 0 && data.ctrlKey && navigator.platform.includes('Mac'))) &&
    dispatch(target, trusted(new PointerEvent('contextmenu', { ...init, button: 2 })))
  )
    openContextMenu(target, data);
  if (
    ((name === 'pointermove' && result) || ended) &&
    selectionDrag &&
    (selectionDrag.x !== data.clientX || selectionDrag.y !== data.clientY)
  )
    dragSelection(data);
  // As in Chrome, the capture ends before `click`.
  if (ended) {
    pointerCapture = null;
    settleCapture(data);
  }
  if (name === 'pointerup' && press?.button === button) releaseOn(target, button, blocked, init, data);
  if (ended) {
    selectionDrag = null;
    press = null;
  }
  // The press changes its own state, so only later changes check the hover.
  if (name === 'pointerdown') hoverVersion = version;
  return result;
};
const nativeEvents = new Map([
  ['pointerexit', exitPointer],
  ['fullscreen:exit', leaveFullscreen],
  ['window:visibility', showWindow],
  ['window:focus', focusWindow],
  ['window:blur', focusWindow],
  ['modifiers', changeModifiers],
  ['keydown', keyEvent],
  ['keyup', keyEvent],
  ['click', clickEvent],
  ['wheel', wheelEvent],
  ['pointermove', pointerEvent],
  ['pointerdown', pointerEvent],
  ['pointerup', pointerEvent],
  ...['animation', 'transition'].flatMap(kind =>
    ['start', 'end', 'run', 'cancel', 'iteration'].map(phase => [kind + phase, motionEvent])
  )
]);
const nativeEvent = (name, ids, data) => {
  const handler = nativeEvents.get(name);
  if (handler) return handler(name, ids, data);
  return name.startsWith('window:') && dispatch(globalThis, new Event(name.slice(7)));
};
