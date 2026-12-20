const comparePoints = (a, start, b, end) => {
  if (a === b) return Math.sign(start - end);
  const ra = a._m,
    rb = b._m;
  for (let child = rb; child.up; child = child.up) if (child.up === ra) return start <= index(child) ? -1 : 1;
  for (let child = ra; child.up; child = child.up) if (child.up === rb) return index(child) < end ? -1 : 1;
  return a.compareDocumentPosition(b) & 4 ? -1 : 1;
};
// [id, start, end] of each node in the range, without wrappers.
const rangeNodes = (range, elements) =>
  call(
    'dom.rangeNodes',
    range.startContainer._id,
    range.startOffset,
    range.endContainer._id,
    range.endOffset,
    elements
  );
const textPoint = (root, offset) => {
  const [id, index] = call('dom.textPoint', root._id, offset);
  return [wrap(id), index];
};
const textOffset = (root, node, offset) => call('dom.textOffset', root._id, node?._id, offset);
const characterData = node => node instanceof CharacterData;
// The checks of a boundary point in the DOM standard. Returns the offset.
const checkPoint = (node, offset) => {
  if (!(node instanceof Node)) throw new TypeError('Expected a Node');
  if (node.nodeType === 10) throw new DOMException('Invalid node type', 'InvalidNodeTypeError');
  offset = Number(offset) >>> 0;
  if (offset > (characterData(node) ? node.length : node._m.kids.length))
    throw new DOMException('Invalid range offset', 'IndexSizeError');
  return offset;
};
const parentOf = node => {
  const parent = node.parentNode;
  if (!parent) throw new DOMException('The node has no parent', 'InvalidNodeTypeError');
  return parent;
};
class Range {
  constructor() {
    this._ref = new WeakRef(this);
    this._sc = this._ec = document;
    this._so = this._eo = 0;
  }
  get startContainer() {
    return this._sc;
  }
  get startOffset() {
    return this._so;
  }
  get endContainer() {
    return this._ec;
  }
  get endOffset() {
    return this._eo;
  }
  get collapsed() {
    return this._sc === this._ec && this._so === this._eo;
  }
  get commonAncestorContainer() {
    if (this._sc === this._ec) return this._sc;
    const ends = new Set();
    for (let rec = this._ec._m; rec; rec = rec.up) ends.add(rec);
    for (let rec = this._sc._m; rec; rec = rec.up) if (ends.has(rec)) return of(rec);
    return document;
  }
  setStart(node, offset) {
    offset = checkPoint(node, offset);
    if (
      real(node).getRootNode() !== real(this._ec).getRootNode() ||
      comparePoints(node, offset, this._ec, this._eo) > 0
    )
      place(this, false, node, offset);
    place(this, true, node, offset);
    if (selection?.ranges[0] === this) selection._setRange(this, selection.direction, true);
  }
  setEnd(node, offset) {
    offset = checkPoint(node, offset);
    if (
      real(node).getRootNode() !== real(this._sc).getRootNode() ||
      comparePoints(node, offset, this._sc, this._so) < 0
    )
      place(this, true, node, offset);
    place(this, false, node, offset);
    if (selection?.ranges[0] === this) selection._setRange(this, selection.direction, true);
  }
  setStartBefore(node) {
    this.setStart(parentOf(node), index(node._m));
  }
  setStartAfter(node) {
    this.setStart(parentOf(node), index(node._m) + 1);
  }
  setEndBefore(node) {
    this.setEnd(parentOf(node), index(node._m));
  }
  setEndAfter(node) {
    this.setEnd(parentOf(node), index(node._m) + 1);
  }
  selectNode(node) {
    const parent = parentOf(node),
      at = index(node._m);
    place(this, true, parent, at);
    place(this, false, parent, at + 1);
    if (selection?.ranges[0] === this) selection._setRange(this, selection.direction, true);
  }
  selectNodeContents(node) {
    if (node.nodeType === 10) throw new DOMException('Invalid node type', 'InvalidNodeTypeError');
    place(this, true, node, 0);
    place(this, false, node, characterData(node) ? node.length : node._m.kids.length);
    if (selection?.ranges[0] === this) selection._setRange(this, selection.direction, true);
  }
  collapse(start = false) {
    if (start) this.setEnd(this._sc, this._so);
    else this.setStart(this._ec, this._eo);
  }
  cloneRange() {
    const range = new Range();
    place(range, true, this._sc, this._so);
    place(range, false, this._ec, this._eo);
    return range;
  }
  toString() {
    if (this.collapsed) return '';
    if (this._sc === this._ec && this._sc.nodeType === 3) return this._sc.data.slice(this._so, this._eo);
    return rangeNodes(this)
      .map(([id, start, end]) => own(records[id]).slice(start, end))
      .join('');
  }
  cloneContents() {
    const fragment = real(this._sc.ownerDocument ?? this._sc).createDocumentFragment();
    if (this.collapsed) return fragment;
    const sc = this._sc._m,
      ec = this._ec._m,
      so = this._so,
      eo = this._eo,
      starts = new Map(),
      ends = new Map();
    for (let rec = sc; rec.up; rec = rec.up) starts.set(rec.up, rec);
    for (let rec = ec; rec.up; rec = rec.up) ends.set(rec.up, rec);
    const copy = (rec, parent) => {
      if (rec.tag === '#text' || rec.tag === '#comment') {
        // A clone keeps the type of CDATA sections and processing instructions, and the document.
        const clone = of(rec).cloneNode(false);
        clone.data = own(rec).slice(rec === sc ? so : 0, rec === ec ? eo : undefined);
        parent.append(clone);
        return;
      }
      const first = rec === sc ? null : starts.get(rec),
        last = rec === ec ? null : ends.get(rec),
        kids = rec.kids;
      const partial = kid => {
        if (kid.tag === '#text' || kid.tag === '#comment') copy(kid, parent);
        else {
          const clone = of(kid).cloneNode(false);
          copy(kid, clone);
          parent.append(clone);
        }
      };
      if (first) partial(first);
      for (
        let i = rec === sc ? so : first ? index(first) + 1 : 0,
          end = rec === ec ? eo : last ? index(last) : kids.length;
        i < end;
        i++
      )
        parent.append(of(kids[i]).cloneNode(true));
      if (last && last !== first) partial(last);
    };
    copy(this.commonAncestorContainer._m, fragment);
    return fragment;
  }
  deleteContents() {
    if (this.collapsed) return;
    const start = this._sc,
      end = this._ec,
      so = this._so,
      eo = this._eo;
    if (start === end && characterData(start)) {
      start.deleteData(so, eo - so);
      return;
    }
    const common = this.commonAncestorContainer._m,
      removed = [],
      tail = [];
    let from = so,
      to = eo,
      reference = null;
    if (start._m !== common) {
      let rec = start._m;
      for (let i = so; i < rec.kids.length; i++) removed.push(rec.kids[i]);
      for (; rec.up !== common; rec = rec.up)
        for (let i = index(rec) + 1; i < rec.up.kids.length; i++) removed.push(rec.up.kids[i]);
      reference = rec;
      from = index(rec) + 1;
    }
    if (end._m !== common) {
      let rec = end._m;
      tail.push(rec.kids.slice(0, eo));
      for (; rec.up !== common; rec = rec.up) tail.push(rec.up.kids.slice(0, index(rec)));
      to = index(rec);
    }
    for (let i = from; i < to; i++) removed.push(common.kids[i]);
    for (let i = tail.length; i--;) removed.push(...tail[i]);
    reactionDepth++;
    try {
      if (characterData(start)) start.deleteData(so, start.length - so);
      for (const rec of removed) of(rec).remove();
      if (characterData(end)) end.deleteData(0, eo);
    } finally {
      leave();
    }
    if (reference) this.setStart(of(common), index(reference) + 1);
    else this.setStart(start, so);
    this.collapse(true);
  }
  extractContents() {
    const fragment = real(this._sc.ownerDocument ?? this._sc).createDocumentFragment();
    if (this.collapsed) return fragment;
    const sc = this._sc,
      so = this._so,
      ec = this._ec,
      eo = this._eo;
    if (sc === ec && characterData(sc)) {
      const clone = sc.cloneNode(false);
      clone.data = sc.data.slice(so, eo);
      fragment.appendChild(clone);
      sc.deleteData(so, eo - so);
      return fragment;
    }
    const common = this.commonAncestorContainer,
      kids = common._m.kids;
    let first = sc === common ? null : sc,
      last = ec === common ? null : ec;
    while (first && first.parentNode !== common) first = first.parentNode;
    while (last && last.parentNode !== common) last = last.parentNode;
    const contained = kids.slice(first ? index(first._m) + 1 : so, last ? index(last._m) : eo).map(of);
    if (contained.some(node => node.nodeType === 10))
      throw new DOMException('Cannot extract a doctype', 'HierarchyRequestError');
    const [node, offset] = first ? [common, index(first._m) + 1] : [sc, so];
    const part = (child, start) => {
      const clone = child.cloneNode(false);
      fragment.appendChild(clone);
      if (characterData(child)) {
        const from = start ? so : 0,
          to = start ? child.length : eo;
        clone.data = child.data.slice(from, to);
        child.deleteData(from, to - from);
        return;
      }
      const range = new Range();
      if (start) {
        range.setStart(sc, so);
        range.setEnd(child, child._m.kids.length);
      } else {
        range.setStart(child, 0);
        range.setEnd(ec, eo);
      }
      clone.appendChild(range.extractContents());
    };
    reactionDepth++;
    try {
      if (first) part(first, true);
      for (const child of contained) fragment.appendChild(child);
      if (last) part(last, false);
    } finally {
      leave();
    }
    this.setStart(node, offset);
    this.collapse(true);
    return fragment;
  }
  insertNode(node) {
    if (!(node instanceof Node)) throw new TypeError('Expected a Node');
    const start = this._sc,
      type = start.nodeType,
      text = type === 3 || type === 4;
    if (type === 7 || type === 8 || (text && !start.parentNode) || start === node)
      throw new DOMException('Cannot insert the node here', 'HierarchyRequestError');
    const parent = text ? start.parentNode : start;
    let reference = text ? start : of(start._m.kids[this._so]);
    // As in the standard, the checks run before the text splits.
    checkInsert(parent, node, reference?._m ?? null, false);
    if (text) reference = start.splitText(this._so);
    if (reference === node) reference = node.nextSibling;
    node.parentNode?.removeChild(node);
    const offset =
      (reference ? index(reference._m) : parent._m.kids.length) +
      (node.nodeType === 11 ? node._m.kids.length : 1);
    parent.insertBefore(node, reference);
    if (this.collapsed) this.setEnd(parent, offset);
  }
  surroundContents(node) {
    const common = this.commonAncestorContainer;
    for (const end of [this._sc, this._ec])
      for (let up = end; up !== common; up = up.parentNode)
        if (up.nodeType !== 3 && up.nodeType !== 4)
          throw new DOMException('The range partially selects a non-Text node', 'InvalidStateError');
    if (node.nodeType === 9 || node.nodeType === 10 || node.nodeType === 11)
      throw new DOMException('Invalid new parent', 'InvalidNodeTypeError');
    const contents = this.extractContents();
    if (node._m.kids.length) node.replaceChildren();
    this.insertNode(node);
    node.appendChild(contents);
    this.selectNode(node);
  }
  createContextualFragment(html) {
    const node = this.startContainer.nodeType === 1 ? this.startContainer : this.startContainer.parentElement;
    return parseFragment(
      html,
      node && !(node.localName === 'html' && node.namespaceURI === XHTML) ? node : null
    );
  }
  getBoundingClientRect() {
    const rects = this.getClientRects();
    if (!rects.length) return new DOMRect();
    let left = Infinity,
      top = Infinity,
      right = -Infinity,
      bottom = -Infinity;
    for (const rect of rects)
      if (rect.width && rect.height) {
        left = Math.min(left, rect.left);
        top = Math.min(top, rect.top);
        right = Math.max(right, rect.right);
        bottom = Math.max(bottom, rect.bottom);
      }
    return left === Infinity ? rects[0] : new DOMRect(left, top, right - left, bottom - top);
  }
  getClientRects() {
    layout();
    const rects = rangeNodes(this, true).flatMap(([id, start, end]) =>
      records[id].tag[0] !== '#'
        ? [...wrap(id).getClientRects()]
        : textCall('dom.textRect', id, start, end).map(rect => new DOMRect(...rect))
    );
    return listOf(DOMRectList, rects);
  }
  compareBoundaryPoints(how, range) {
    how = Number(how) & 0xffff;
    if (how > 3) throw new DOMException('Invalid comparison', 'NotSupportedError');
    if (real(this._sc).getRootNode() !== real(range.startContainer).getRootNode())
      throw new DOMException('The ranges are in other trees', 'WrongDocumentError');
    return how === 0
      ? comparePoints(this.startContainer, this.startOffset, range.startContainer, range.startOffset)
      : how === 1
        ? comparePoints(this.endContainer, this.endOffset, range.startContainer, range.startOffset)
        : how === 2
          ? comparePoints(this.endContainer, this.endOffset, range.endContainer, range.endOffset)
          : comparePoints(this.startContainer, this.startOffset, range.endContainer, range.endOffset);
  }
  isPointInRange(node, offset) {
    if (real(node).getRootNode() !== real(this._sc).getRootNode()) return false;
    offset = checkPoint(node, offset);
    return (
      comparePoints(node, offset, this.startContainer, this.startOffset) >= 0 &&
      comparePoints(node, offset, this.endContainer, this.endOffset) <= 0
    );
  }
  comparePoint(node, offset) {
    if (real(node).getRootNode() !== real(this._sc).getRootNode())
      throw new DOMException('The node is in another tree', 'WrongDocumentError');
    offset = checkPoint(node, offset);
    return comparePoints(node, offset, this.startContainer, this.startOffset) < 0
      ? -1
      : comparePoints(node, offset, this.endContainer, this.endOffset) > 0
        ? 1
        : 0;
  }
  intersectsNode(node) {
    if (real(node).getRootNode() !== real(this._sc).getRootNode()) return false;
    if (!node.parentNode) return true;
    const parent = node.parentNode,
      at = index(node._m);
    return (
      comparePoints(parent, at + 1, this._sc, this._so) > 0 &&
      comparePoints(parent, at, this._ec, this._eo) < 0
    );
  }
  detach() {}
}
for (const [name, value] of Object.entries({
  START_TO_START: 0,
  START_TO_END: 1,
  END_TO_END: 2,
  END_TO_START: 3
})) {
  Range[name] = value;
  Range.prototype[name] = value;
}
class StaticRange {
  constructor({ startContainer, startOffset, endContainer, endOffset }) {
    if (startOffset === undefined || endOffset === undefined) throw new TypeError('Expected the offsets');
    for (const node of [startContainer, endContainer]) {
      if (!(node instanceof Node)) throw new TypeError('Expected a Node');
      if (node.nodeType === 2 || node.nodeType === 10)
        throw new DOMException('Invalid range node', 'InvalidNodeTypeError');
    }
    for (const [key, value] of Object.entries({
      startContainer,
      startOffset: Number(startOffset) >>> 0,
      endContainer,
      endOffset: Number(endOffset) >>> 0
    }))
      Object.defineProperty(this, key, { value, enumerable: true });
  }
  get collapsed() {
    return this.startContainer === this.endContainer && this.startOffset === this.endOffset;
  }
}
const rtlBlock = node => {
  while (node && (node.nodeType !== 1 || /^(inline|contents)$/.test(getComputedStyle(node).display)))
    node = node.parentNode;
  return !!node && getComputedStyle(node).direction === 'rtl';
};
