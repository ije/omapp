const filterNode = (walker, node) => {
  if (!(walker._show & (1 << (node.nodeType - 1)))) return 3;
  const filter = walker._filter;
  if (filter == null) return 1;
  if (walker._active) throw new DOMException('The filter is running', 'InvalidStateError');
  walker._active = true;
  try {
    return +(typeof filter === 'function' ? filter.call(undefined, node) : filter.acceptNode(node));
  } finally {
    walker._active = false;
  }
};
// The fields of TreeWalker and NodeIterator, which the standard makes read only.
const traversal = (walker, root, whatToShow, filter) => {
  if (!(root instanceof Node)) throw new TypeError('Expected a Node');
  walker._root = root;
  walker._show = whatToShow >>> 0;
  walker._filter = filter;
  walker._active = false;
};
class TreeWalker {
  constructor(root, whatToShow = 0xffffffff, filter = null) {
    traversal(this, root, whatToShow, filter);
    this._current = root;
  }
  get root() {
    return this._root;
  }
  get whatToShow() {
    return this._show;
  }
  get filter() {
    return this._filter;
  }
  get currentNode() {
    return this._current;
  }
  set currentNode(node) {
    if (!(node instanceof Node)) throw new TypeError('Expected a Node');
    this._current = node;
  }
  parentNode() {
    for (let node = this.currentNode; node && node !== this.root;) {
      node = node.parentNode;
      if (node && filterNode(this, node) === 1) return (this.currentNode = node);
    }
    return null;
  }
  firstChild() {
    return this._children(true);
  }
  lastChild() {
    return this._children(false);
  }
  nextSibling() {
    return this._siblings(true);
  }
  previousSibling() {
    return this._siblings(false);
  }
  _children(first) {
    let node = first ? this.currentNode.firstChild : this.currentNode.lastChild;
    while (node) {
      const result = filterNode(this, node);
      if (result === 1) return (this.currentNode = node);
      const child = result === 3 && (first ? node.firstChild : node.lastChild);
      if (child) {
        node = child;
        continue;
      }
      for (;;) {
        const sibling = first ? node.nextSibling : node.previousSibling;
        if (sibling) {
          node = sibling;
          break;
        }
        node = node.parentNode;
        if (!node || node === this.root || node === this.currentNode) return null;
      }
    }
    return null;
  }
  _siblings(next) {
    let node = this.currentNode;
    if (node === this.root) return null;
    for (;;) {
      let sibling = next ? node.nextSibling : node.previousSibling;
      while (sibling) {
        node = sibling;
        const result = filterNode(this, node);
        if (result === 1) return (this.currentNode = node);
        sibling = next ? node.firstChild : node.lastChild;
        if (result === 2 || !sibling) sibling = next ? node.nextSibling : node.previousSibling;
      }
      node = node.parentNode;
      if (!node || node === this.root || filterNode(this, node) === 1) return null;
    }
  }
  previousNode() {
    for (let node = this.currentNode; node !== this.root;) {
      for (let sibling = node.previousSibling; sibling; sibling = node.previousSibling) {
        node = sibling;
        let result = filterNode(this, node);
        for (let child; result !== 2 && (child = node.lastChild);) {
          node = child;
          result = filterNode(this, node);
        }
        if (result === 1) return (this.currentNode = node);
      }
      if (node === this.root || !node.parentNode) return null;
      node = node.parentNode;
      if (filterNode(this, node) === 1) return (this.currentNode = node);
    }
    return null;
  }
  nextNode() {
    for (let node = this.currentNode, result = 1; ;) {
      for (let child; result !== 2 && (child = node.firstChild);) {
        node = child;
        result = filterNode(this, node);
        if (result === 1) return (this.currentNode = node);
      }
      let sibling = null;
      for (let up = node; up && up !== this.root && !(sibling = up.nextSibling); up = up.parentNode);
      if (!sibling) return null;
      node = sibling;
      result = filterNode(this, node);
      if (result === 1) return (this.currentNode = node);
    }
  }
}
// Pre-removal steps for `node`, or with `clear` for all its children.
const iteratorsRemove = (node, clear = false) => {
  for (const ref of iterators) {
    const it = ref.deref();
    if (!it) {
      iterators.delete(ref);
      continue;
    }
    const reference = it._ref;
    if (
      !it.root.contains(node) ||
      (!clear && node === it.root) ||
      !node.contains(reference) ||
      (clear && reference === node)
    )
      continue;
    if (it._before) {
      let next = null;
      for (let up = node; up && up !== it.root && !(next = up.nextSibling); up = up.parentNode);
      if (next) {
        it._ref = next;
        continue;
      }
      it._before = false;
    }
    let previous = clear ? null : node.previousSibling;
    if (previous) {
      while (previous.lastChild) previous = previous.lastChild;
      it._ref = previous;
    } else it._ref = clear ? node : node.parentNode;
  }
};
class NodeIterator {
  constructor(root, whatToShow = 0xffffffff, filter = null) {
    traversal(this, root, whatToShow, filter);
    this._ref = root;
    this._before = true;
    iterators.add(new WeakRef(this));
  }
  get root() {
    return this._root;
  }
  get whatToShow() {
    return this._show;
  }
  get filter() {
    return this._filter;
  }
  get referenceNode() {
    return this._ref;
  }
  get pointerBeforeReferenceNode() {
    return this._before;
  }
  nextNode() {
    return this._traverse(true);
  }
  previousNode() {
    return this._traverse(false);
  }
  detach() {}
  _traverse(next) {
    let node = this._ref,
      before = this._before;
    for (;;) {
      if (next === before) before = !before;
      else if (next) {
        let following = node.firstChild;
        for (let up = node; !following && up && up !== this.root; up = up.parentNode)
          following = up.nextSibling;
        if (!following) return null;
        node = following;
      } else {
        if (node === this.root) return null;
        let previous = node.previousSibling;
        if (previous) {
          for (let child; (child = previous.lastChild);) previous = child;
          node = previous;
        } else node = node.parentNode;
      }
      if (filterNode(this, node) === 1) break;
    }
    this._ref = node;
    this._before = before;
    return node;
  }
}
