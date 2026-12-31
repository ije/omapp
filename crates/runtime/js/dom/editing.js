// An input method composes `text` over `start..end`. It began at `at`, where it replaced `removed`.
const marked = () => composition && [composition.start, composition.end];
// With a range, `text` is only that part of the text, and `length` is the length of all of it, so an input method
// query does not copy a large document. In an editing host, only the text nodes in the range are read.
internal.__omappEditing = (from, to) => {
  const rich = from != null && !terminalOf(active) && !editable(active) && !!active?.isContentEditable,
    state = editing(rich);
  if (!state || from == null) return state;
  if (!rich) {
    state.length = state.text.length;
    state.text = state.text.slice(from, to);
    return state;
  }
  let length = 0;
  const stack = [active._m];
  while (stack.length) {
    const rec = stack.pop();
    if (rec.tag === '#text') {
      const value = own(rec);
      if (length + value.length > from && length < to)
        state.text += value.slice(Math.max(from - length, 0), to - length);
      length += value.length;
    } else if (rec.tag !== '#comment') for (let i = rec.kids.length; i--;) stack.push(rec.kids[i]);
  }
  state.length = length;
  return state;
};
const editing = (rich = false) =>
  terminalOf(active)
    ? {
        id: active._id,
        text: active._preedit,
        start: active._preedit.length,
        end: active._preedit.length,
        marked: marked()
      }
    : editable(active)
      ? {
          id: active._id,
          text: shownText(active),
          start: active._direction === 'backward' ? (active._end ?? 0) : (active._start ?? 0),
          end: active._direction === 'backward' ? (active._start ?? 0) : (active._end ?? 0),
          marked: marked()
        }
      : active?.isContentEditable
        ? {
            id: active._id,
            text: rich ? '' : active.textContent,
            start: textOffset(active, selection.anchorNode, selection.anchorOffset),
            end: textOffset(active, selection.focusNode, selection.focusOffset),
            node: selection.focusNode?._id,
            offset: selection.focusOffset,
            marked: marked()
          }
        : null;
// The formatting that the next typed text gets, like Chrome's typing style: the inline elements around the
// last deleted text, which typing copies. A selection change clears it.
let typing = [];
const blockTag =
  /^(address|article|aside|blockquote|dd|details|dialog|div|dl|dt|fieldset|figcaption|figure|footer|form|h[1-6]|header|hr|li|main|nav|ol|p|pre|section|table|tbody|td|th|thead|tr|ul)$/;
// Warning: new nodes, even detached ones, make the next style read a full style pass, so the hot path of
// editing keeps references and HTML text instead of copies.
const formats = node => {
  const list = [];
  for (
    let up = node?.parentNode;
    up && up !== active && up.nodeType === 1 && !blockTag.test(up.localName);
    up = up.parentNode
  )
    list.unshift(up);
  return list;
};
const emptyInline = node =>
  node.nodeType === 1 &&
  !blockTag.test(node.localName) &&
  !/^(br|img|input|select|textarea|video|audio|canvas|iframe|svg|object|embed)$/.test(node.localName) &&
  !node.textContent &&
  !node.querySelector('br,img,input,select,textarea,video,audio,canvas,iframe,svg,object,embed');
// Whether nothing shows before (or after) the node on its line.
const lineEdge = (node, after) => {
  for (let at = node; at !== active && at; at = at.parentNode) {
    if (at.nodeType === 1 && blockTag.test(at.localName)) return true;
    for (
      let next = after ? at.nextSibling : at.previousSibling;
      next;
      next = after ? next.nextSibling : next.previousSibling
    ) {
      if (next.localName === 'br' || (next.nodeType === 1 && blockTag.test(next.localName))) return true;
      if (
        /[^ \t\n\r]/.test(next.textContent) ||
        (next.nodeType === 1 &&
          (/^(img|input|select|textarea|video|audio|canvas|iframe|svg|object|embed)$/.test(next.localName) ||
            next.querySelector('img,input,select,textarea,video,audio,canvas,iframe,svg,object,embed')))
      )
        return false;
    }
  }
  return true;
};
// Like Chrome, the run of spaces at an edit alternates no-break spaces and spaces, so that all of them show. A
// single space between other characters stays a space, and a run at the end of its text node ends with a
// no-break space. Spaces that did not show before the edit stay
// hidden: they go at the start of a line and stay as they are at its end. `typed` says that the edit wrote
// spaces of the run. Returns the new place of `at`.
const rebalance = (node, at, typed, deleted) => {
  let start = at,
    end = at;
  const data = node.data,
    white = c => c === ' ' || c === ' ';
  while (start > 0 && white(data[start - 1])) start--;
  while (end < data.length && white(data[end])) end++;
  if (start === end || /^(pre|pre-wrap|break-spaces)$/.test(getComputedStyle(node.parentNode).whiteSpace))
    return at;
  const hidden = !typed && !data.slice(start, end).includes(' ');
  const first = start === 0 && lineEdge(node, false),
    last = end === data.length && lineEdge(node, true);
  if (hidden && first && !(deleted && at === start)) {
    node.deleteData(0, end);
    return Math.max(0, at - end);
  }
  if (hidden && last && !(deleted && at === end)) return at;
  const edge = end === data.length;
  let run = '';
  for (let i = start; i < end; i++)
    run +=
      (end - start === 1 && start > 0 && !edge) || ((i - start) % 2 && !(edge && i === end - 1)) ? ' ' : ' ';
  if (run !== data.slice(start, end)) node.replaceData(start, end - start, run);
  return at;
};
// Undo for editable content inverts the DOM changes of each edit, which an observer records while the edit
// runs. So the nodes stay the same objects, and page changes elsewhere in the host don't matter.
const recorder = new MutationObserver(() => {});
let step = null;
// The observer runs only while an edit runs, so page changes between the updates of a composition stay out.
const begin = (host, range, typed, backward, continuing) => {
  if (step && !(continuing && step.host === host)) finish();
  if (!step) {
    const ends = [range.startContainer, range.startOffset, range.endContainer, range.endOffset];
    // Like Chrome, undo selects what the edit replaced.
    const sel =
      range.collapsed || selection.isCollapsed
        ? backward
          ? [ends[2], ends[3], ends[0], ends[1]]
          : ends
        : [selection.anchorNode, selection.anchorOffset, selection.focusNode, selection.focusOffset];
    step = { host, sel, typed, records: [] };
  }
  recorder.observe(host, {
    subtree: true,
    childList: true,
    characterData: true,
    characterDataOldValue: true,
    attributes: true,
    attributeOldValue: true
  });
};
const pause = () => {
  const records = recorder.takeRecords();
  recorder.disconnect();
  step?.records.push(...records);
};
// A text change keeps only the changed part: `[node, at, removed, inserted]`.
const diff = (node, before, after) => {
  let at = 0,
    end = 0;
  const most = Math.min(before.length, after.length);
  // Long texts compare in slices first, which is much faster than one character at a time.
  for (let step = 4096; step >= 1; step >>= 4) {
    while (at + step <= most && before.slice(at, at + step) === after.slice(at, at + step)) at += step;
    while (
      end + step <= most - at &&
      before.slice(before.length - end - step, before.length - end) ===
        after.slice(after.length - end - step, after.length - end)
    )
      end += step;
  }
  return {
    node,
    at,
    removed: before.slice(at, before.length - end),
    inserted: after.slice(at, after.length - end)
  };
};
const finish = () => {
  pause();
  if (!step) return;
  const { host, sel, typed, records } = step,
    ops = [];
  step = null;
  for (const record of records) {
    const last = ops.at(-1);
    if (record.type === 'characterData') {
      if (!(last?.text && last.node === record.target))
        ops.push({ text: true, node: record.target, old: record.oldValue });
    } else if (record.type === 'childList')
      ops.push({
        parent: record.target,
        added: [...record.addedNodes],
        removed: [...record.removedNodes],
        next: record.nextSibling
      });
    else ops.push({ element: record.target, name: record.attributeName, old: record.oldValue });
  }
  // Each text change runs to the next change of its node, or to its text now. Walking back, the maps hold the old
  // values of the next changes.
  const texts = new Map(),
    attrs = new Map();
  for (let i = ops.length; i--;) {
    const op = ops[i];
    if (op.text) {
      ops[i] = diff(op.node, op.old, texts.has(op.node) ? texts.get(op.node) : op.node.data);
      texts.set(op.node, op.old);
    } else if (op.element) {
      const own = attrs.get(op.element) ?? attrs.set(op.element, new Map()).get(op.element);
      op.value = own.has(op.name) ? own.get(op.name) : op.element.getAttribute(op.name);
      own.set(op.name, op.old);
    }
  }
  ops.splice(0, ops.length, ...ops.filter(op => !('at' in op) || op.removed || op.inserted));
  if (!ops.length) return;
  const history = histories.get(host) ?? histories.set(host, { undo: [], redo: [], size: 0 }).get(host),
    last = history.undo.at(-1),
    after = [selection.anchorNode, selection.anchorOffset, selection.focusNode, selection.focusOffset];
  for (const entry of history.redo) history.size -= entry.size;
  history.redo.length = 0;
  // Typing in a row adds to one undo step.
  if (
    typed &&
    last?.typed &&
    ops.length === 1 &&
    last.ops.length === 1 &&
    'at' in ops[0] &&
    last.ops[0].node === ops[0].node &&
    last.after.every((value, i) => value === sel[i])
  ) {
    const [one, two] = [last.ops[0], ops[0]],
      data = one.node.data,
      middle = data.slice(0, two.at) + two.removed + data.slice(two.at + two.inserted.length),
      merged = diff(
        one.node,
        middle.slice(0, one.at) + one.removed + middle.slice(one.at + one.inserted.length),
        data
      ),
      grown = merged.removed.length + merged.inserted.length - one.removed.length - one.inserted.length;
    last.ops[0] = merged;
    last.after = after;
    last.size += grown;
    history.size += grown;
  } else {
    // History is capped at 100 steps and about 8 MB of changed text.
    const size = ops.reduce(
      (sum, op) =>
        sum +
        (op.removed?.length ?? 0) +
        (op.inserted?.length ?? 0) +
        (op.parent
          ? [...op.added, ...op.removed].reduce((count, node) => count + node.textContent.length, 0)
          : 0),
      0
    );
    history.undo.push({ ops, sel, after, typed, size });
    history.size += size;
  }
  while (history.undo.length > 100 || (history.size > 8e6 && history.undo.length > 1))
    history.size -= history.undo.shift().size;
};
// Redoes (or undoes) one change, after checking that the page left its nodes as the step left them.
const apply = (op, forward) => {
  const check = value => {
    if (!value) throw new Error('The page changed the content');
  };
  if ('at' in op) {
    const [from, to] = forward ? [op.removed, op.inserted] : [op.inserted, op.removed];
    check(op.node.isConnected && op.node.data.substr(op.at, from.length) === from);
    op.node.replaceData(op.at, from.length, to);
  } else if (op.parent) {
    const [gone, back] = forward ? [op.removed, op.added] : [op.added, op.removed];
    check(
      gone.every(node => node.parentNode === op.parent) &&
        (!op.next || (op.next.parentNode === op.parent && !gone.includes(op.next)))
    );
    for (const node of gone) node.remove();
    for (const node of back) op.parent.insertBefore(node, op.next);
  } else {
    const value = forward ? op.value : op.old;
    if (value === null) op.element.removeAttribute(op.name);
    else op.element.setAttribute(op.name, value);
  }
};
// Undoes (or redoes) the changes of a step, or none of them: a failed check puts back the ones it made.
const replay = (ops, forward) => {
  const done = [];
  try {
    for (const op of forward ? ops : [...ops].reverse()) {
      apply(op, forward);
      done.push(op);
    }
  } catch (error) {
    for (const op of done.reverse()) apply(op, !forward);
    throw error;
  }
};

const paragraph = (host, range) => {
  let block = range.startContainer.nodeType === 3 ? range.startContainer.parentNode : range.startContainer;
  while (block !== host && !/^(div|p|li|h[1-6]|blockquote|pre)$/.test(block.localName))
    block = block.parentNode;
  const tail = docView.createRange();
  tail.setStart(range.startContainer, range.startOffset);
  if (range.startContainer.nodeType === 3 && range.startOffset === range.startContainer.length)
    tail.setStartAfter(range.startContainer);
  // The split copies the inline ancestors of the caret. Like Chrome, the copies drop their id. A new empty line
  // keeps them around its <br>, and otherwise empty copies go.
  const extract = () => {
    let depth = 0;
    for (
      let node = range.startContainer.nodeType === 1 ? range.startContainer : range.startContainer.parentNode;
      node !== block && node !== host;
      node = node.parentNode
    )
      depth++;
    const fragment = tail.extractContents(),
      clones = [];
    for (
      let node = fragment.firstChild;
      node?.nodeType === 1 && clones.length < depth;
      node = node.firstChild
    )
      clones.push(node);
    if (clones.length && !fragment.textContent && !fragment.querySelector('br,img'))
      clones.at(-1).replaceChildren(docView.createElement('br'));
    for (const node of clones.reverse()) {
      node.removeAttribute('id');
      if (!node.textContent && !node.querySelector('br,img')) node.remove();
    }
    return fragment;
  };
  if (block === host) {
    let top = range.startContainer;
    while (top.parentNode !== host) top = top.parentNode;
    let next = top === host ? null : top.nextSibling;
    while (next && !/^(div|p|li|h[1-6]|blockquote|pre|ul|ol|table)$/.test(next.localName))
      next = next.nextSibling;
    if (next) tail.setEndBefore(next);
    else tail.setEnd(host, host._m.kids.length);
    // Warning: the new line goes into the page before its content, so that undo records where the content went.
    const fragment = extract(),
      line = docView.createElement('div');
    host.insertBefore(line, next);
    line.append(fragment);
    if (!line.textContent && !line.querySelector('br')) line.replaceChildren(docView.createElement('br'));
    if (!host.textContent && !host.querySelector('br')) host.prepend(docView.createElement('br'));
    return line;
  }
  tail.setEndAfter(block.lastChild ?? block);
  const fragment = extract(),
    line = docView.createElement(/^(li|p)$/.test(block.localName) ? block.localName : 'div');
  block.after(line);
  line.append(fragment);
  if (!line.textContent && !line.querySelector('br')) line.replaceChildren(docView.createElement('br'));
  if (!block.textContent && !block.querySelector('br')) block.append(docView.createElement('br'));
  return line;
};
const insertText = (range, text) => {
  const node = range.startContainer,
    at = range.startOffset;
  if (node.nodeType === 3) {
    node.insertData(at, text);
    return [node, at];
  }
  const before = of(node._m.kids[at - 1]),
    after = of(node._m.kids[at]),
    created = docView.createTextNode(text);
  if (before?.nodeType === 3) {
    const length = before.length;
    before.appendData(text);
    return [before, length];
  }
  if (after?.nodeType === 3) {
    after.insertData(0, text);
    return [after, 0];
  }
  const placeholder = [after, before].find(
    br => br?.localName === 'br' && !br.nextSibling && !br.previousSibling
  );
  if (placeholder) node.replaceChild(created, placeholder);
  else node.insertBefore(created, after ?? null);
  return [created, 0];
};
const histories = new WeakMap();
// Like editable content, a field keeps at most 100 steps and about 8 MB of changed text.
const remember = (target, at, removed, inserted, typed) => {
  const history = histories.get(target) ?? histories.set(target, { undo: [], redo: [], size: 0 }).get(target),
    last = history.undo.at(-1);
  for (const entry of history.redo) history.size -= entry.removed.length + entry.inserted.length;
  history.redo.length = 0;
  history.size += removed.length + inserted.length;
  if (typed && last?.typed && last.at + last.inserted.length === at) last.inserted += inserted;
  else history.undo.push({ at, removed, inserted, typed });
  while (history.undo.length > 100 || (history.size > 8e6 && history.undo.length > 1)) {
    const entry = history.undo.shift();
    history.size -= entry.removed.length + entry.inserted.length;
  }
};
// Tells the window whether the focus takes text (1) or a password (2), so the input method is off for page shortcuts.
let textInputKind = -1;
const syncTyping = force => {
  const takes =
    active &&
    (terminalOf(active) ||
      active.isContentEditable ||
      (editable(active) && !active.readOnly && !disabled(active)));
  const now = !takes ? 0 : active.type === 'password' ? 2 : 1;
  if (force || now !== textInputKind) call('dom.textInput', (textInputKind = now));
};
// Call before active changes. End composition with its text intact and only a compositionend event.
const finishComposition = () => {
  if (composition === null) return;
  const target = active,
    { at, removed, text } = composition;
  composition = null;
  call('dom.endComposition');
  if (terminalOf(target)) {
    target._preedit = '';
    call('terminal.preedit', terminalOf(target), '');
    return;
  }
  finish();
  if (!text || !target?.isConnected) return;
  if (editable(target)) remember(target, at, removed, text, !removed);
  dispatch(
    target,
    trusted(new CompositionEvent('compositionend', { bubbles: true, composed: true, data: text }))
  );
};
internal.__omappFinishComposition = finishComposition;
