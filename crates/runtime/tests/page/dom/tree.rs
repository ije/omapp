use super::*;

#[test]
fn svg_presentation_attributes_links_and_attribute_nodes() {
  let (_, engine) = css_page(
    "<html><head><style>.c{fill:blue}</style></head><body><svg><g style='fill:red;stroke:blue'><path id=a fill=none /><path id=b stroke-width=5 /><path id=c class=c fill=green /></g><g fill=green><path id=d /></g></svg><p id=p fill=red></p></body></html>",
  );
  engine.eval(r#"
        const style = (id, name) => getComputedStyle(document.getElementById(id)).getPropertyValue(name);
        const got = [style('a', 'fill'), style('b', 'stroke-width'), style('c', 'fill'), style('d', 'fill'), style('p', 'fill')].join('|');
        if (got !== 'none|5px|rgb(0, 0, 255)|rgb(0, 128, 0)|rgb(0, 0, 0)') throw Error('presentation ' + got);
        const link = document.createElement('link');
        link.rel = 'stylesheet'; link.href = '/x.css';
        if (link.rel !== 'stylesheet' || link.getAttribute('rel') !== 'stylesheet') throw Error('rel');
        globalThis.failed = 0; link.onerror = () => failed++;
        document.head.append(link);
        const attr = link.getAttributeNode('rel');
        if (attr.value !== 'stylesheet' || link.removeAttributeNode(attr) !== attr || link.hasAttribute('rel') || attr.ownerElement !== null) throw Error('attribute node');
        let thrown = false; try { link.removeAttributeNode(attr); } catch (error) { thrown = error.name === 'NotFoundError'; }
        if (!thrown || document.currentScript !== null) throw Error('attribute node removed twice');
    "#, "test").unwrap();
  for _ in 0..10 {
    engine.tick().unwrap();
  }
  assert_eq!(engine.eval("failed", "test").unwrap(), "1");
}

#[test]
fn named_node_maps_are_live_and_preserve_attribute_identity() {
  let (_, engine) = css_page("<body><div id='a'></div></body>");
  engine.eval(r#"
    const el = document.querySelector('div'), map = el.attributes;
    const check = (ok, message) => { if (!ok) throw Error(message); };
    check(map === el.attributes && !Array.isArray(map) && map instanceof NamedNodeMap, 'identity');
    el.setAttribute('item', 'present');
    check(map.item(1) === map.getNamedItem('ITEM') && map.item(2) === null, 'method collision');
    const name = document.createAttributeNS('urn:test', 'p:Name');
    name.value = 'one';
    check(map.setNamedItemNS(name) === null && map.getNamedItemNS('urn:test', 'Name') === name, 'namespace');
    name.value = 'two';
    check(el.getAttributeNS('urn:test', 'Name') === 'two' && map.length === 3, 'case');
    check(Object.keys(map).join() === '0,1,2' && Object.getOwnPropertyNames(map).join() === '0,1,2,id,item', 'keys');
    check(map.ID === map.id && !('ID' in map) && map['p:Name'] === name, 'case of named lookups');
    const original = map.id, replacement = document.createAttribute('id');
    replacement.value = 'b';
    check(map.setNamedItem(replacement) === original && original.ownerElement === null && original.value === 'a', 'replacement');
    check(map.id === replacement && document.getElementById('b') === el && map[0] === replacement, 'id map');
    el.removeAttribute('id');
    check(!('id' in map) && map[1] === name && [...map].length === 2, 'order');
    check(map.removeNamedItemNS('urn:test', 'Name') === name && !name.ownerElement, 'remove');
    let error;
    try { map.removeNamedItem('missing'); } catch (e) { error = e.name; }
    check(error === 'NotFoundError', 'missing');
    const other = new Document(), target = other.createElement('target');
    target.attributes.setNamedItem(name);
    target.removeAttributeNode(name);
    check(name.ownerDocument === other && name.value === 'two', 'detached owner');
  "#, "test").unwrap();
}

#[test]
fn core_dom_interfaces_follow_the_standard() {
  let (_, engine) = css_page(
    "<html><body><div id='a' z='1' b='2' class='x y'>t<!--c-->u</div><template id='t'><p>hi</p></template></body></html>",
  );
  engine.eval(r#"
      const fails = [];
      const check = (name, fn) => { try { if (!fn()) fails.push(name); } catch (e) { fails.push(name + ': ' + e.message); } };
      const a = document.getElementById('a');
      check('text instanceof Text', () => a.firstChild instanceof Text && !(a instanceof Text));
      check('comment instanceof Comment', () => a.childNodes[1] instanceof Comment && !(a.firstChild instanceof Comment));
      check('CharacterData', () => a.firstChild instanceof CharacterData);
      check('new Text', () => new Text('hi').data === 'hi');
      check('new Comment', () => new Comment('hi').data === 'hi');
      check('new DocumentFragment', () => new DocumentFragment().nodeType === 11);
      check('EventTarget', () => a instanceof EventTarget);
      check('element.length', () => a.length === undefined);
      check('NodeList', () => a.childNodes instanceof NodeList && document.querySelectorAll('div') instanceof NodeList);
      check('HTMLCollection', () => a.children instanceof HTMLCollection);
      check('qsa item', () => document.querySelectorAll('div').item(0) === a);
      check('document.children', () => document.children.length === 1 && document.firstElementChild === document.documentElement);
      check('fragment.firstElementChild', () => { const f = document.createDocumentFragment(); f.append(document.createElement('i')); return f.firstElementChild?.localName === 'i' && f.childElementCount === 1; });
      check('attr order', () => a.getAttributeNames?.().join() === 'id,z,b,class');
      check('attributes order', () => [...a.attributes].map(x => x.name).join() === 'id,z,b,class');
      check('hasAttributes', () => a.hasAttributes());
      check('attributes named', () => a.attributes.id?.value === 'a' && a.attributes.getNamedItem('z').ownerElement === a);
      check('classList.length', () => a.classList.length === 2 && a.classList.item(1) === 'y' && a.classList.value === 'x y' && String(a.classList) === 'x y');
      check('classList.forEach', () => { let n = 0; a.classList.forEach(() => n++); return n === 2; });
      check('classList identity', () => a.classList === a.classList);
      check('DOMTokenList', () => a.classList instanceof DOMTokenList);
      check('classList index', () => a.classList[0] === 'x' && a.classList[1] === 'y' && a.classList[2] === undefined && 1 in a.classList && !(2 in a.classList));
      check('textContent skips comments', () => a.textContent === 'tu');
      check('template content', () => { const t = document.getElementById('t'); return t.content instanceof DocumentFragment && t.content.firstChild?.localName === 'p' && t.childNodes.length === 0; });
      check('template innerHTML', () => { const t = document.createElement('template'); t.innerHTML = '<b>x</b>'; return t.content.firstChild.localName === 'b' && t.innerHTML === '<b>x</b>' && t.cloneNode(true).content.firstChild?.localName === 'b'; });
      check('HTMLTemplateElement', () => document.getElementById('t') instanceof HTMLTemplateElement);
      check('HTMLDivElement', () => a instanceof HTMLDivElement && document.createElement('button') instanceof HTMLButtonElement);
      check('setAttribute lowercase', () => { const d = document.createElement('div'); d.setAttribute('dataFoo', '1'); return d.getAttribute('datafoo') === '1' && d.hasAttribute('DATAFOO'); });
      check('insertAdjacentElement', () => { const d = document.createElement('div'), s = document.createElement('span'); d.insertAdjacentElement('afterbegin', s); d.insertAdjacentText('beforeend', 'x'); return d.firstChild === s && d.lastChild.data === 'x'; });
      check('fragment textContent', () => { const f = document.createDocumentFragment(); f.textContent = 'x'; return f.textContent === 'x'; });
      check('dataset in', () => 'foo' in Object.assign(document.createElement('div'), {}).dataset === false && (() => { const d = document.createElement('div'); d.dataset.fooBar = '1'; return 'fooBar' in d.dataset; })());
      check('style.cssFloat', () => { const d = document.createElement('div'); d.style.cssFloat = 'left'; return d.style.getPropertyValue('float') === 'left'; });
      check('style data url', () => { const d = document.createElement('div'); d.style.backgroundImage = 'url(data:image/png;base64,AA)'; d.style.color = 'red'; d.style.removeProperty('background-image'); return d.style.cssText.trim() === 'color:red' || d.style.cssText.trim() === 'color: red;'; });
      check('Node consts', () => Node.ATTRIBUTE_NODE === 2 && Node.DOCUMENT_TYPE_NODE === 10 && Node.CDATA_SECTION_NODE === 4);
      check('NodeFilter consts', () => NodeFilter.SHOW_DOCUMENT_FRAGMENT === 1024 && NodeFilter.SHOW_ATTRIBUTE === 2);
      check('treewalker methods', () => { const w = document.createTreeWalker(a, NodeFilter.SHOW_ALL); return w.firstChild() === a.firstChild && w.nextSibling() === a.childNodes[1] && w.previousSibling() === a.firstChild && w.parentNode() === a && w.lastChild() === a.lastChild && w.previousNode() === a.childNodes[1] && w.previousNode() === a.firstChild && w.previousNode() === a && w.previousNode() === null; });
      check('nodeiterator', () => { const it = document.createNodeIterator(a, NodeFilter.SHOW_TEXT); return it.nextNode() === a.firstChild && it.nextNode() === a.lastChild && it.nextNode() === null && it.previousNode() === a.lastChild; });
      check('XMLSerializer', () => new XMLSerializer().serializeToString(a).startsWith('<div'));
      check('document.URL', () => typeof document.URL === 'string' && document.location === location && document.characterSet === 'UTF-8' && document.contentType === 'text/html');
      check('scrollingElement', () => document.scrollingElement === document.documentElement);
      check('createEvent CustomEvent', () => document.createEvent('CustomEvent') instanceof CustomEvent);
      check('input type default', () => document.createElement('input').type === 'text');
      check('Attr', () => typeof Attr === 'function' && typeof NamedNodeMap === 'function');
      check('window capture first', () => { const order = []; const d = document.createElement('div'); document.body.append(d); const w = () => order.push('window'), b = () => order.push('body'); addEventListener('x', w, true); document.body.addEventListener('x', b, true); d.dispatchEvent(new Event('x', { bubbles: true })); removeEventListener('x', w, true); d.remove(); return order.join() === 'window,body'; });
      check('passive', () => { const d = document.createElement('div'); d.addEventListener('x', e => e.preventDefault(), { passive: true }); return d.dispatchEvent(new Event('x', { cancelable: true })) === true; });
      check('getElementsByName', () => typeof document.getElementsByName === 'function');
      check('parsed comments', () => { const d = document.createElement('div'); d.innerHTML = '<p>a<!--x-->b<?lit$1$></p><!DOCTYPE html>'; return d.innerHTML === '<p>a<!--x-->b<!--?lit$1$--></p>' && d.firstChild.childNodes[1] instanceof Comment && d.firstChild.textContent === 'ab'; });
      check('getElementById quotes', () => { const ids = ['a"b', "a'b", 'a(b)', 'a\\b', 'a b']; const d = document.createElement('div'); document.body.append(d); for (const id of ids) { const e = document.createElement('i'); e.id = id; d.append(e); } const ok = ids.every(id => document.getElementById(id)?.id === id); d.remove(); return ok; });
      check('getElementsByClassName punctuation', () => { const d = document.createElement('div'); d.innerHTML = '<i class="md:flex w-1/2 x"></i><i class="x"></i>'; return d.getElementsByClassName('md:flex w-1/2').length === 1 && d.getElementsByClassName('x').length === 2 && d.getElementsByClassName(' ').length === 0; });
      check('shadow retarget', () => { const host = document.createElement('div'); document.body.append(host); const root = host.attachShadow({ mode: 'open' }); root.innerHTML = '<b>x</b>'; const seen = []; const fn = e => seen.push(e.target === host, e.composedPath()[0] === root.firstChild); document.addEventListener('ping', fn); root.addEventListener('ping', e => seen.push(e.target === root.firstChild)); root.firstChild.dispatchEvent(new Event('ping', { bubbles: true, composed: true })); document.removeEventListener('ping', fn); host.remove(); return seen.join() === 'true,true,true'; });
      check('window currentTarget', () => { let ok = false; const fn = e => { ok = e.currentTarget === window && e.eventPhase === 3; }; addEventListener('pong', fn); document.body.dispatchEvent(new Event('pong', { bubbles: true })); removeEventListener('pong', fn); return ok; });
      check('redispatch throws', () => { const d = document.createElement('div'), e = new Event('x'); let threw = false; d.addEventListener('x', () => { try { d.dispatchEvent(e); } catch { threw = true; } }); d.dispatchEvent(e); return threw; });
      check('lit-like template', () => { const t = document.createElement('template'); t.innerHTML = '<div a$lit$="x" class="c"><?lit$1$></div>'; const f = document.importNode(t.content, true), w = document.createTreeWalker(f, 133); w.currentNode = f; const seen = []; let n; while ((n = w.nextNode())) seen.push(n.nodeType === 1 ? n.getAttributeNames().join('+') : n.nodeType + ':' + n.data); return seen.join() === 'a$lit$+class,8:?lit$1$'; });
      check('custom element via innerHTML', () => { class XProbe extends HTMLElement { connectedCallback() { this.dataset.on = '1'; } } customElements.define('x-probe', XProbe); const d = document.createElement('div'); document.body.append(d); d.innerHTML = '<x-probe></x-probe>'; const ok = d.firstChild instanceof XProbe && d.firstChild.dataset.on === '1'; d.remove(); return ok; });
      check('template inert', () => document.querySelectorAll('p').length === 0 && document.getElementById('t').content.querySelectorAll('p').length === 1);
      check('svg serialize', () => { const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg'); svg.setAttribute('viewBox', '0 0 1 1'); return new XMLSerializer().serializeToString(svg) === '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"/>'; });
      check('style quotes', () => { const d = document.createElement('div'); d.style.cssText = 'content: "a;b"; color: red'; return d.style.length === 2 && d.style.content === '"a;b"' && d.style.color === 'red'; });
      check('isConnected', () => a.isConnected && !document.createElement('div').isConnected);
      check('ownerDocument', () => document.createElement('div').ownerDocument === document);
      check('outerHTML', () => { const d = document.createElement('div'); d.innerHTML = '<span a="1" b="2">x</span>'; return d.innerHTML === '<span a="1" b="2">x</span>'; });
      check('splitText', () => { const d = document.createElement('div'); d.append('hello'); const t = d.firstChild.splitText(2); return d.childNodes.length === 2 && t.data === 'llo'; });
      check('wholeText', () => { const d = document.createElement('div'); d.append('a', 'b'); return d.firstChild.wholeText === 'ab'; });
      check('implementation', () => typeof document.implementation.createHTMLDocument === 'function' && document.implementation.hasFeature());
      if (fails.length) throw Error(fails.join('\n'));
    "#, "test").unwrap();
}

#[test]
fn dom_matrix_math_keeps_nan_infinity_negative_zero_and_2d() {
  let (.., result) = offscreen_page(
    r#"
        const bits = m => (m._m ?? m).map(v => Object.is(v, -0) ? '-0' : String(v)).join();
        const mul = (a, m) => a.map((_, i) => a[i & 3] * m[i & 12] + a[4 + (i & 3)] * m[(i & 12) + 1] + a[8 + (i & 3)] * m[(i & 12) + 2] + a[12 + (i & 3)] * m[(i & 12) + 3]);
        const a = [1, -0, 0, 0, Infinity, 2, 0, 0, 0, 0, 1, 0, NaN, 3, 0, 1], b = [-0, 1, 0, 0, 2, Infinity, 0, 0, 0, 0, 1, 0, 0, -1, 0, 1];
        same(bits(new DOMMatrix(a).multiply(new DOMMatrix(b))), bits(mul(a, b)), 'multiply');
        same(bits(new DOMMatrix(a).multiply({ a: -0, b: 1, c: 2, d: Infinity, e: 0, f: -1 })), bits(mul(a, b)), 'multiply dictionary');
        same(bits(new DOMMatrix(a).translate(Infinity, -0, 0)), bits(mul(a, [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, Infinity, -0, 0, 1])), 'translate');
        same(bits(new DOMMatrix(a).scale(-0, NaN, 1, 1, 2)), bits(mul(mul(mul(a, [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 1, 2, 0, 1]), [-0, 0, 0, 0, 0, NaN, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]), [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, -1, -2, -0, 1])), 'scale');
        const m = new DOMMatrix(a); m.multiplySelf(m); same(bits(m), bits(mul(a, a)), 'self');
        same([new DOMMatrix().translate(1, 2, -0).is2D, new DOMMatrix().translate(1, 2, '0').is2D, String(new DOMMatrix().translate('3', '4')), new DOMMatrix().scale(2, 3, 1).is2D, new DOMMatrix().scale(2, 3, '1').is2D, new DOMMatrix().scale(2, 3, 2).is2D],
          [true, false, 'matrix(1, 0, 0, 1, 3, 4)', true, false, false], 'is2D');
        same([new DOMMatrix().rotate(30).is2D, new DOMMatrix().rotateAxisAngle(1, 0, 0, 90).is2D, new DOMMatrix().skewX(10).is2D, new DOMMatrix([1, 0, 0, 1, 0, 0]).multiply({ m33: 2 }).is2D, new DOMMatrix([1, 0, 0, 1, 0, 0]).multiply({ m13: -0, is2D: true }).is2D, new DOMMatrix().translate(0, 0, 1).multiply(new DOMMatrix()).is2D],
          [true, false, true, false, true, false], 'is2D products');
        const round = m => String(m).replace(/-?\d+\.\d+(e-?\d+)?/g, v => +(+v).toFixed(6));
        same(round(new DOMMatrix('translate(10px, 20px) rotate(90deg) scale(2)')), round(new DOMMatrix().translate(10, 20).rotate(90).scale(2)), 'transform list');
        same([String(new DOMMatrix('translateX(1in)')), new DOMMatrix('translateZ(5px)').is2D, new DOMMatrix('none').isIdentity, new DOMMatrix('rotate(0.25turn) skew(0)').is2D], ['matrix(1, 0, 0, 1, 96, 0)', false, true, true], 'transform units');
        for (const bad of ['translate(1em)', 'translate(10%)', 'rotate(', 'banana(1)', 'color: red']) {
          let name = ''; try { new DOMMatrix(bad); } catch (error) { name = error.name; } same(name, 'SyntaxError', bad);
        }
        const set = new DOMMatrix([2, 0, 0, 2, 0, 0]); same(String(set.setMatrixValue('translate(3px, 4px)')), 'matrix(1, 0, 0, 1, 3, 4)', 'setMatrixValue');
        same(round(new DOMMatrix().rotateFromVector(1, 1)), round(new DOMMatrix().rotate(45)), 'rotateFromVector');
        same([String(new DOMMatrix().rotateFromVector(0, 0)), String(new DOMMatrixReadOnly().scaleNonUniform(2, 3)), new DOMMatrixReadOnly().scaleNonUniform(2).d], ['matrix(1, 0, 0, 1, 0, 0)', 'matrix(2, 0, 0, 3, 0, 0)', 1], 'scaleNonUniform');
        const quad = DOMQuad.fromRect({ x: 1, y: 2, width: 3, height: 4 }), bounds = quad.getBounds();
        same([quad.p3.x, quad.p3.y, quad.p1 instanceof DOMPoint, quad.p1 === quad.p1, bounds instanceof DOMRect, bounds.x, bounds.y, bounds.width, bounds.height], [4, 6, true, true, true, 1, 2, 3, 4], 'DOMQuad');
        const turned = new DOMQuad(...[quad.p1, quad.p2, quad.p3, quad.p4].map(p => p.matrixTransform(new DOMMatrix('rotate(90deg)'))));
        same([Math.round(turned.getBounds().x), Math.round(turned.getBounds().width), DOMQuad.fromQuad(quad).p4.y, JSON.stringify(quad.toJSON().p2)], [-6, 4, 6, '{"x":4,"y":2,"z":0,"w":1}'], 'DOMQuad transform');
    "#,
  );
  assert_eq!(result, "ok");
}

#[test]
fn dom_matrices_invert_rotate_and_serialize_like_chrome() {
  let (.., result) = offscreen_page(
    r#"
        const error = fn => { try { return String(fn()); } catch (e) { return e.name; } };
        same([String(new DOMMatrix([2, 0, 0, 4, 10, 20]).inverse()), String(new DOMMatrix([2, 0, 0, 0, 0, 3, 0, 0, 0, 0, 4, 0, 1, 2, 3, 1]).inverse()), String(new DOMMatrix([1, 2, 3, 4, 5, 6]).multiply(new DOMMatrix([1, 2, 3, 4, 5, 6]).inverse()))],
          ['matrix(0.5, 0, 0, 0.25, -5, -5)', 'matrix3d(0.5, 0, 0, 0, 0, 0.3333333333333333, 0, 0, 0, 0, 0.25, 0, -0.5, -0.6666666666666666, -0.75, 1)', 'matrix(1, 0, 0, 1, 0, 0)'], 'inverse');
        same([90, 180, -90, 270, 45].map(a => String(new DOMMatrix().rotate(a))), ['matrix(0, 1, -1, 0, 0, 0)', 'matrix(-1, 0, 0, -1, 0, 0)', 'matrix(0, -1, 1, 0, 0, 0)', 'matrix(0, -1, 1, 0, 0, 0)', 'matrix(0.7071067811865476, 0.7071067811865476, -0.7071067811865476, 0.7071067811865476, 0, 0)'], 'exact rotations');
        same([String(new DOMMatrix('translate(10px, 5px) rotate(90deg)')), String(new DOMMatrix().rotateFromVector(0, 1)), new DOMMatrix().rotateAxisAngle(1, 0, 0, 0).is2D, new DOMMatrix().rotate(0, 0, 30).is2D],
          ['matrix(0, 1, -1, 0, 10, 5)', 'matrix(0, 1, -1, 0, 0, 0)', false, true], 'rotations');
        same([error(() => new DOMMatrix([NaN, 0, 0, 1, 0, 0])), error(() => new DOMMatrix('matrix(1px, 0, 0, 1, 0, 0)')), error(() => new DOMMatrix('matrix()')), error(() => DOMMatrix.fromMatrix({ a: 1, m11: 2 })), error(() => DOMMatrix.fromMatrix({ is2D: true, m33: 2 })), String(DOMMatrix.fromMatrix({ a: 0, m11: -0 }))],
          ['InvalidStateError', 'SyntaxError', 'SyntaxError', 'TypeError', 'TypeError', 'matrix(0, 0, 0, 1, 0, 0)'], 'errors');
    "#,
  );
  assert_eq!(result, "ok");
}

#[test]
fn sibling_walks_follow_mutations() {
  let (_, engine) = css_page("<body><ul></ul><ol><li>a</li><li>b</li></ol></body>");
  engine.eval(r#"
        const list = document.querySelector('ul'), other = document.querySelector('ol');
        for (let i = 0; i < 6; i++) { const li = document.createElement('li'); li.id = 'i' + i; li.append('x'); list.append(li); }
        const seen = [];
        for (let n = list.firstChild; n; n = n.nextSibling) {
            seen.push(n.id + (n.firstChild.nextSibling ? '!' : '') + other.firstChild.nextSibling.textContent);
            if (n.id === 'i1') list.removeChild(n.previousSibling);
            if (n.id === 'i3') list.insertBefore(document.createElement('b'), n);
            if (n.id === 'i4') list.append(n.previousSibling);
        }
        const back = [];
        for (let n = list.lastChild; n; n = n.previousSibling) back.push(n.id || n.localName);
        if (seen.join() !== 'i0b,i1b,i2b,i3b,i4b,i5b,i3b' || back.join() !== 'i3,b,i5,i4,b,i2,i1') throw Error(seen + ' ' + back);
    "#, "test").unwrap();
}

#[test]
fn ranges_and_iterators_follow_moved_merged_and_removed_nodes() {
  checked_page(
    "<html><body><p id=p></p><div id=d><b>x</b><u>m</u><i>yz</i>w</div><div id=s><b>x</b><i>y</i></div><div id=r><a></a><b></b><i></i></div></body></html>",
    r#"
        const $ = id => document.getElementById(id), p = $('p'), d = $('d'), s = $('s'), r = $('r');
        const a = document.createTextNode('abc'), b = document.createTextNode('def'); p.append(a, b);
        const inner = document.createRange(), between = document.createRange(), wide = document.createRange();
        inner.setStart(b, 1); inner.setEnd(b, 2); between.setStart(p, 1); wide.setStart(a, 1); wide.setEnd(p, 2);
        getSelection().collapse(b, 2);
        p.normalize();
        check('normalize', () => p.childNodes.length === 1 && inner.startContainer === a && inner.startOffset === 4 && inner.endOffset === 5 && between.startContainer === a && between.startOffset === 3 && wide.endContainer === p && wide.endOffset === 1 && getSelection().anchorNode === a && getSelection().anchorOffset === 5);
        const [bold, under, italic] = d.children, watcher = document.createRange(), range = document.createRange();
        watcher.setStart(under.firstChild, 1); range.setStart(bold.firstChild, 0); range.setEnd(italic.firstChild, 1);
        const fragment = range.extractContents();
        check('extract moves', () => fragment.children[1] === under && fragment.textContent === 'xmy' && d.innerHTML === '<b></b><i>z</i>w' && range.collapsed && range.startContainer === d && range.startOffset === 1 && watcher.startContainer === d && watcher.startOffset === 1);
        const kept = s.firstChild, around = document.createRange(), span = document.createElement('span');
        span.textContent = 'old'; around.selectNodeContents(s); around.surroundContents(span);
        check('surround moves', () => s.firstChild === span && span.firstChild === kept && span.textContent === 'xy' && around.startContainer === s && around.startOffset === 0 && around.endOffset === 1);
        check('surround partial', () => { const part = document.createRange(); part.setStart(kept.firstChild, 0); part.setEnd(span.lastChild.firstChild, 1); try { part.surroundContents(document.createElement('q')); } catch (e) { return e.name === 'InvalidStateError'; } });
        check('insertNode extends', () => { const host = document.createElement('div'); host.textContent = 'ab'; const at = document.createRange(); at.setStart(host.firstChild, 1); at.collapse(true); at.insertNode(document.createElement('em')); return host.innerHTML === 'a<em></em>b' && at.startContainer === host.firstChild && at.startOffset === 1 && at.endContainer === host && at.endOffset === 2; });
        const it = document.createNodeIterator(r, NodeFilter.SHOW_ELEMENT);
        it.nextNode(); it.nextNode();
        r.firstChild.remove();
        check('iterator after', () => it.referenceNode === r && !it.pointerBeforeReferenceNode && it.nextNode()?.localName === 'b');
        it.nextNode(); it.previousNode();
        r.children[0].remove();
        check('iterator before', () => it.referenceNode.localName === 'i' && it.pointerBeforeReferenceNode && it.nextNode()?.localName === 'i');
        r.textContent = '';
        check('iterator clear', () => it.referenceNode === r && !it.pointerBeforeReferenceNode && it.nextNode() === null);
        check('selection ranges that scripts hold stay live', () => { const host = document.createElement('div'); host.innerHTML = '<i>ab</i><u>cd</u>'; document.body.append(host); const s = getSelection(), [i, u] = host.children; s.setBaseAndExtent(i.firstChild, 1, u.firstChild, 1); const held = s.getRangeAt(0); s.setBaseAndExtent(u.firstChild, 0, i.firstChild, 2); const later = s.getRangeAt(0); s.setBaseAndExtent(i.firstChild, 0, i.firstChild, 1); s.removeAllRanges(); host.prepend(document.createElement('p')); i.remove(); const ok = held !== later && held.startContainer === host && held.startOffset === 1 && held.endContainer === u.firstChild && held.endOffset === 1 && later.startContainer === host && later.startOffset === 1 && later.endContainer === u.firstChild && later.endOffset === 0; host.remove(); return ok; });
        check('fragments shift live ranges', () => { const host = document.createElement('div'), t = document.createElement('template'); host.innerHTML = '<i></i><u></u>'; document.body.append(host); t.innerHTML = '<b></b><s>x</s>'; getSelection().collapse(host, 2); const range = document.createRange(); range.setStart(host, 1); range.setEnd(host, 2); const frag = t.content.cloneNode(true), other = t.content.cloneNode(true), inner = document.createRange(); inner.setStart(other, 1); inner.setEnd(other.lastChild.firstChild, 1); host.insertBefore(frag, host.lastChild); host.append(other); const ok = host.innerHTML === '<i></i><b></b><s>x</s><u></u><b></b><s>x</s>' && range.startOffset === 1 && range.endOffset === 4 && getSelection().anchorOffset === 4 && inner.startContainer === other && inner.startOffset === 0 && inner.endContainer === other && inner.endOffset === 0; host.remove(); return ok; });
        "#,
  );
}

#[test]
fn serialization_escapes_raw_text_svg_and_custom_names() {
  checked_page(
    "<body><div id=d></div></body>",
    r#"
        const d = document.getElementById('d');
        d.innerHTML = '<p title="a&quot;<>&nbsp;">x&amp;&nbsp;"<br></p><style>a<b</style><svg><style>a&lt;b</style><foreignObject><style>c<d</style></foreignObject></svg><!--c--><span></span>';
        check('escapes', () => d.innerHTML === '<p title="a&quot;&lt;&gt;&nbsp;">x&amp;&nbsp;"<br></p><style>a<b</style><svg><style>a&lt;b</style><foreignObject><style>c<d</style></foreignObject></svg><!--c--><span></span>');
        check('svg root', () => d.querySelector('svg style').innerHTML === 'a&lt;b' && d.querySelector('svg style').outerHTML === '<style>a&lt;b</style>');
        const lone = document.createElement('i'); lone.textContent = 'a\ud800b'; d.append(lone);
        check('lone surrogate', () => lone.outerHTML === '<i>a\ud800b</i>' && d.innerHTML.endsWith('<i>a\ud800b</i>'));
        const t = document.createElement('template'); t.innerHTML = '<b>t</b>'; d.append(t);
        check('template', () => d.innerHTML.endsWith('<template><b>t</b></template>'));
        d.append(document.createElement('button', { is: 'x-button' }));
        check('is', () => d.lastChild.outerHTML === '<button is="x-button"></button>' && d.querySelector('p').outerHTML.startsWith('<p title='));
        "#,
  );
}

#[test]
fn parser_raw_text_tables_and_document_structure() {
  checked_page(
    "<!doctype html><title>x &amp; y</title><style>a>b{}</style><p>one<p>two<table><tr><td>cell</table>a &lt; b &notin; &#x80;",
    r#"
        check('implied structure', () => document.head && document.body && document.documentElement && document.head.firstChild.localName === 'title' && document.title === 'x & y');
        const style = document.querySelector('style');
        check('style text child', () => style.firstChild?.nodeType === 3 && style.firstChild.data === 'a>b{}' && style.childNodes.length === 1);
        check('raw text serialization', () => style.outerHTML === '<style>a>b{}</style>');
        check('implied p end', () => document.querySelectorAll('p').length === 2 && document.querySelectorAll('p')[1].textContent === 'two');
        check('implied tbody', () => document.querySelector('table > tbody > tr > td')?.textContent === 'cell');
        check('entities', () => document.body.lastChild.data === 'a < b ∉ €');
        const tbody = document.querySelector('tbody'); tbody.innerHTML = '<tr><td>1</td></tr>';
        check('tbody fragment context', () => tbody.firstChild.localName === 'tr');
        const tr = document.querySelector('tr'); tr.insertAdjacentHTML('afterend', '<tr><td>2</td></tr>');
        check('insertAdjacentHTML context', () => tbody.children.length === 2 && tbody.lastChild.localName === 'tr');
        const parsed = new DOMParser().parseFromString('<title>t</title><p>x', 'text/html');
        check('SVG titles are not the document title', () => new DOMParser().parseFromString('<body><svg><title>icon</title></svg>', 'text/html').title === '');
        check('DOMParser', () => parsed.head.firstChild.localName === 'title' && parsed.body.firstChild.localName === 'p' && parsed.title === 't');
        const drawing = new DOMParser().parseFromString('<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"><clipPath id="c"/><circle r="1"/></svg>', 'image/svg+xml');
        check('DOMParser SVG', () => drawing.documentElement.localName === 'svg' && drawing.documentElement.namespaceURI === 'http://www.w3.org/2000/svg' && drawing.querySelector('clipPath').nextSibling.getAttribute('r') === '1' && drawing.documentElement.getAttribute('viewBox') === '0 0 2 2');
        check('navigator', () => navigator.vendor === '' && navigator.appName === 'Netscape' && navigator.webdriver === false && navigator.appVersion === navigator.userAgent.slice(8));
        const plain = document.createElement('div'), circle = document.createElementNS('http://www.w3.org/2000/svg', 'circle');
        check('properties of their classes', () => ['name', 'type', 'placeholder', 'disabled', 'readOnly', 'multiple', 'required', 'noValidate', 'formNoValidate'].every(name => !(name in plain)) && 'inert' in plain && 'hidden' in plain && !('title' in circle) && !('hidden' in circle) && 'autofocus' in circle && 'slot' in circle);
        const input = document.createElement('input'); input.placeholder = 'p'; input.disabled = input.required = input.readOnly = true;
        check('reflected control properties', () => input.getAttribute('placeholder') === 'p' && input.hasAttribute('disabled') && input.hasAttribute('readonly') && input.required && document.createElement('select').multiple === false && document.createElement('ol').type === '' && 'noValidate' in document.createElement('form') && 'name' in document.createElement('img'));
        const svg = document.createElement('div'); svg.innerHTML = '<svg viewbox="0 0 1 1"><lineargradient id="g"/><foreignObject><p>x</p></foreignObject></svg>';
        check('svg case', () => svg.querySelector('linearGradient')?.id === 'g' && svg.firstChild.getAttribute('viewBox') === '0 0 1 1' && svg.querySelector('foreignObject p') !== null);
        "#,
  );
}

#[test]
fn created_svg_keeps_qualified_name_case() {
  let (host, _) = checked_page(
    "<html><body><svg id='s'></svg></body></html>",
    r#"
        const NS = 'http://www.w3.org/2000/svg', s = document.getElementById('s');
        const g = document.createElementNS(NS, 'linearGradient'); g.id = 'grad'; s.append(g);
        s.append(document.createElementNS(NS, 'feGaussianBlur'));
        check('tag names', () => g.tagName === 'linearGradient' && g.localName === 'linearGradient' && g instanceof SVGElement);
        check('serialization', () => s.innerHTML === '<linearGradient id="grad"></linearGradient><feGaussianBlur></feGaussianBlur>');
        "#,
  );
  let host = host.borrow().store.clone();
  let host = host.borrow();
  let tags: Vec<_> = host.pages[&1]
    .doc
    .nodes
    .iter()
    .map(|node| node.tag.as_str())
    .collect();
  assert!(tags.contains(&"linearGradient") && tags.contains(&"feGaussianBlur"));
}

#[test]
fn every_dom_interface_has_its_string_tag() {
  checked_page(
    "<html><body><div id='d'>t</div></body></html>",
    r#"
        const tag = value => Object.prototype.toString.call(value);
        const d = document.getElementById('d');
        check('element', () => tag(d) === '[object HTMLDivElement]');
        check('text', () => tag(d.firstChild) === '[object Text]');
        check('document', () => tag(document) === '[object Document]');
        check('window', () => tag(window) === '[object Window]');
        check('collections', () => tag(d.childNodes) === '[object NodeList]' && tag(document.body.children) === '[object HTMLCollection]');
        check('others', () => tag(document.createRange()) === '[object Range]' && tag(document.createDocumentFragment()) === '[object DocumentFragment]' && tag(new MouseEvent('x')) === '[object MouseEvent]' && tag(document.createElementNS('http://www.w3.org/2000/svg', 'svg')) === '[object SVGSVGElement]');
        "#,
  );
}

#[test]
fn custom_element_reactions_and_slot_changes() {
  let (_, engine) = checked_page(
    "<html><body><div id='box'></div><div id='host'><span>a</span></div></body></html>",
    r#"
        globalThis.log = [];
        customElements.define('x-item', class extends HTMLElement { connectedCallback() { log.push('in:' + this.id); } disconnectedCallback() { log.push('out:' + this.id); } });
        customElements.define('x-mover', class extends HTMLElement { connectedCallback() { log.push('in:' + this.id); } connectedMoveCallback() { log.push('move:' + this.id); } });
        const box = document.getElementById('box');
        box.innerHTML = '<x-item id="a"></x-item>';
        box.innerHTML = '';
        check('innerHTML disconnects', () => log.join() === 'in:a,out:a');
        log.length = 0; box.innerHTML = '<x-item id="b"></x-item>'; box.textContent = 'x';
        check('textContent disconnects', () => log.join() === 'in:b,out:b');
        log.length = 0; box.innerHTML = '<x-item id="c"></x-item>'; box.replaceChildren();
        check('replaceChildren disconnects', () => log.join() === 'in:c,out:c');
        log.length = 0; box.innerHTML = '<x-item id="d"></x-item><p></p>'; box.lastChild.append(box.firstChild);
        check('move disconnects then connects', () => log.join() === 'in:d,out:d,in:d');
        log.length = 0; const mover = document.createElement('x-mover'); mover.id = 'm'; box.append(mover); box.moveBefore(mover, box.firstChild);
        check('moveBefore', () => log.join() === 'in:m,move:m' && box.firstChild === mover);
        const host = document.getElementById('host'), root = host.attachShadow({ mode: 'open' });
        root.innerHTML = '<slot id="main"></slot><slot name="side" id="side"></slot>';
        globalThis.slots = [];
        for (const slot of root.querySelectorAll('slot')) slot.addEventListener('slotchange', () => slots.push(slot.id));
        host.append(document.createElement('i'), document.createElement('i'));
        const side = document.createElement('b'); side.slot = 'side'; host.append(side);
        check('slotchange is async', () => slots.length === 0);
        "#,
  );
  engine.tick().unwrap();
  assert_eq!(engine.eval("slots.join()", "test").unwrap(), "main,side");
  engine
    .eval(
      "slots.length = 0; document.querySelector('#host b').slot = ''",
      "test",
    )
    .unwrap();
  engine.tick().unwrap();
  assert_eq!(
    engine.eval("slots.sort().join()", "test").unwrap(),
    "main,side"
  );
}

#[test]
fn child_lists_stay_true_after_page_writes() {
  checked_page(
    "<body><div id=p><a></a>t<b></b><i></i></div></body>",
    r#"
        const p = document.getElementById('p'), [a, b, i] = p.children, t = p.childNodes[1];
        p.children.splice(0, 1); a.remove();
        check('a removal after the page spliced children', () => p.children.length === 2 && p.children[0] === b && p.children[1] === i);
        p.childNodes.splice(0, 1); b.remove();
        check('a removal after the page spliced childNodes', () => p.childNodes.length === 2 && p.childNodes[0] === t && p.childNodes[1] === i);
        p.children.reverse(); p.childNodes.reverse(); p.append(b);
        check('the lists keep their nodes after the page reversed them', () => p.children.length === 2 && p.children.includes(i) && p.children.includes(b) && p.childNodes.length === 3 && p.childNodes.includes(t));
        p.children.splice(0, 2); p.insertBefore(a, i);
        check('an insert after the page spliced children', () => p.children.length === 3 && p.children[0] === a && p.children[1] === i && p.children[2] === b);
        p.childNodes.length = 0; p.insertBefore(b, a);
        check('an insert after the page cleared childNodes', () => [t, b, a, i].every((node, at) => p.childNodes[at] === node) && p.childNodes.length === 4);
        const q = document.createElement('div'); q.innerHTML = '<a></a><b></b>'; q.childNodes.reverse(); q.children.length = 0;
        check('the runtime reads the tree, not the arrays of the page', () => new XMLSerializer().serializeToString(q) === '<div xmlns="http://www.w3.org/1999/xhtml"><a></a><b></b></div>');
        "#,
  );
}

#[test]
fn child_lists_inline_shorthands_and_serialization_stay_current() {
  checked_page(
    "<html><body><div id='box'></div></body></html>",
    r#"
        const p = document.getElementById('box');
        for (let i = 0; i < 4; i++) p.append(document.createElement('span'), 't');
        const kids = p.children, nodes = p.childNodes;
        kids[0].className = 'x'; p.setAttribute('data-x', '1');
        check('lists survive attribute writes', () => kids === p.children && nodes === p.childNodes);
        for (const kid of p.children) kid.remove();
        check('lists are live', () => kids.length === 2 && nodes.length === 6 && kids === p.children && nodes === p.childNodes && kids[1] === nodes[4]);
        const q = document.createElement('div'); q.innerHTML = '<i></i>'; q.childNodes; p.append(q.firstChild);
        check('moves renew both lists', () => q.childNodes.length === 0 && p.lastChild.localName === 'i');
        p.innerHTML = '<a></a><b></b>'; check('innerHTML renews lists', () => p.children.length === 2 && p.firstChild.localName === 'a');
        p.textContent = 'x'; check('textContent renews lists', () => p.childNodes.length === 1 && p.children.length === 0);
        const d = document.createElement('div'), css = () => d.getAttribute('style');
        d.style.background = 'red';
        check('background reads back', () => d.style.background === 'red' && css() === 'background: red;' && d.style.backgroundColor === 'red');
        d.style.background = ''; check('an empty shorthand removes its longhands', () => !d.hasAttribute('style') || css() === '');
        d.style.font = 'bold 12px / 1.5 serif'; check('font reads back', () => d.style.font === 'bold 12px / 1.5 serif' && d.style.removeProperty('font') === 'bold 12px / 1.5 serif' && d.style.length === 0);
        d.style.border = 'solid'; check('border omits default parts', () => d.style.border === 'solid'); d.removeAttribute('style'); d.style.columnRule = 'medium solid'; check('column rule omits default parts', () => d.style.columnRule === 'solid' && d.style.columnRuleWidth === 'medium' && d.style.columnRuleStyle === 'solid'); const ruled = document.body.appendChild(document.createElement('div')); ruled.style.columnRule = 'thick none'; check('a column rule without style keeps its width', () => getComputedStyle(ruled).columnRuleWidth === '5px'); ruled.remove();
        d.removeAttribute('style'); d.style.marginBlock = '1px';
        check('logical shorthands read back without folding physical sides', () => d.style.marginBlock === '1px' && css() === 'margin-block: 1px;');
        d.removeAttribute('style'); d.style.borderInline = '1px solid red'; d.style.inlineSize = '5px';
        check('logical border and alias', () => d.style.borderInline === '1px solid red' && d.style.inlineSize === '5px' && css() === 'border-inline: 1px solid red; inline-size: 5px;');
        d.removeAttribute('style'); d.style.background = 'url(a.png) no-repeat 1px 2px / 3px, blue';
        check('background layers', () => d.style.background === 'url("a.png") 1px 2px / 3px no-repeat, blue');
        const svg = document.createElement('div'); svg.innerHTML = '<svg><style>a&lt;b</style></svg><style>a<b</style>';
        check('only HTML raw text stays raw', () => svg.innerHTML === '<svg><style>a&lt;b</style></svg><style>a<b</style>');
        const deep = document.createElement('div'); deep.innerHTML = '<div>'.repeat(20000);
        check('deep trees serialize and clone', () => deep.innerHTML.length === 220000 && deep.cloneNode(true).innerHTML.length === 220000);
        const source = document.createElement('div'); source.innerHTML = '<p id="c1" class="a">x<b>y</b><!--n--></p><style>.c1{color:red}</style><svg><g><rect/></g></svg><input value="v"><details open>d</details>';
        source.querySelector('input').value = 'typed'; source.querySelector('g').setAttribute('k', '1');
        const copy = source.cloneNode(true), holder = document.createDocumentFragment(); holder.append(copy);
        check('deep clones copy plain nodes, keep namespaces and wrapped controls', () => copy.innerHTML === source.innerHTML && holder.getElementById('c1')?.parentNode === copy && copy.querySelector('rect') instanceof SVGElement && copy.querySelector('input').value === 'typed' && copy.querySelector('details').open && copy.querySelector('style').textContent === '.c1{color:red}' && copy.matches('div') && copy.querySelector('p.a > b') === copy.querySelector('b'));
        const styled = document.createElement('div'); styled.style.cssText = 'margin: 1px; color: red'; styled.style.opacity = '0.5'; styled.style.color = 'blue'; styled.style.marginTop = '2px'; styled.style.opacity = '1';
        check('inline style writes keep the text of a full rebuild', () => styled.getAttribute('style').startsWith('margin: 2px 1px 1px;') && styled.getAttribute('style').endsWith(' opacity: 1;') && styled.style.cssText === styled.getAttribute('style'));
        const x = document.createElement('a'), y = document.createElement('a'); x.setAttribute('p', '1'); x.setAttribute('q', '2'); y.setAttribute('q', '2'); y.setAttribute('p', '1');
        check('isEqualNode ignores attribute order', () => x.isEqualNode(y) && !x.isEqualNode(document.createElement('a')));
        const [m, n] = [document.createElement('i'), document.createElement('i')], mn = m.compareDocumentPosition(n), nm = n.compareDocumentPosition(m);
        check('disconnected nodes have opposite positions', () => (mn & 33) === 33 && (nm & 33) === 33 && (mn & 6) + (nm & 6) === 6);
        const t = document.createElement('p'); t.append('a', '', 'b', document.createElement('i'), ''); const r = new Range(); r.setStart(t.childNodes[2], 1); r.setEnd(t, 3); t.normalize();
        check('normalize keeps ranges in the merged text', () => t.childNodes.length === 2 && r.startContainer === t.firstChild && r.startOffset === 2 && r.endContainer === t && r.endOffset === 1);
        check('a document takes one element', () => { try { document.appendChild(document.createElement('div')); return false; } catch (e) { return e.name === 'HierarchyRequestError' && document.children.length === 1; } });
        const html = document.documentElement, other = document.createElement('html'); document.replaceChild(other, html); other.replaceWith(html);
        check('the document element can be replaced', () => document.documentElement === html && document.children.length === 1);
        check('insertAdjacentElement takes elements', () => { try { x.insertAdjacentElement('beforeend', 'text'); return false; } catch (e) { return e instanceof TypeError && !x.hasChildNodes(); } });
        x.insertAdjacentText('beforeend', 'text'); check('insertAdjacentText', () => x.textContent === 'text');
        const node = x.getAttributeNode('p'); x.setAttribute('p', '3');
        check('attribute nodes are kept and live', () => node === x.getAttributeNode('p') && node === x.attributes.p && node.value === '3');
        "#,
  );
}

#[test]
fn mutation_records_and_live_ranges_follow_the_dom_standard() {
  let (_, engine) = checked_page(
    "<html><body><div id='p'><i id='a'>a</i><b id='b'>b</b><span id='t'>hello</span></div></body></html>",
    r#"
        const p = document.getElementById('p'), a = document.getElementById('a'), b = document.getElementById('b');
        check('observe needs a kind', () => { try { new MutationObserver(() => {}).observe(p, {}); return false; } catch (e) { return e instanceof TypeError; } });
        {
            const both = new MutationObserver(() => {}), other = new MutationObserver(() => {}), own = new MutationObserver(() => {}), sized = new ResizeObserver(() => {});
            both.observe(document.body, { attributes: true, subtree: true }); both.observe(p, { attributes: true, subtree: true, attributeOldValue: true, attributeFilter: ['title'] });
            other.observe(b, { attributes: true, childList: true, subtree: true }); own.observe(document.body, { attributes: true, childList: true }); sized.observe(a);
            a.setAttribute('title', 'x'); a.setAttribute('title', 'y'); a.setAttribute('lang', 'en'); a.textContent = 'a';
            const records = both.takeRecords();
            check('an observer of two ancestors gets one record for each change', () => records.map(record => record.attributeName + ':' + record.oldValue).join() === 'title:null,title:x,lang:null' && records.every(record => record.target === a));
            check('observers of other nodes and of a parent without subtree get nothing', () => !other.takeRecords().length && !own.takeRecords().length);
            a.removeAttribute('title'); a.removeAttribute('lang'); both.disconnect(); other.disconnect(); own.disconnect(); sized.disconnect();
        }
        const observer = new MutationObserver(() => {});
        observer.observe(p, { childList: true });
        p.insertBefore(b, a);
        const moved = observer.takeRecords();
        check('mutation records have their class', () => moved[0] instanceof MutationRecord && Object.getPrototypeOf(moved[0]) === MutationRecord.prototype && (() => { try { new MutationRecord(); } catch (e) { return e instanceof TypeError; } })());
        const svgOf = tag => document.createElementNS('http://www.w3.org/2000/svg', tag), drawn = document.createElement('div');
        drawn.innerHTML = '<svg><g><path/><circle/><text>t</text><linearGradient/><foo/></g></svg>';
        check('SVG element classes', () => svgOf('rect') instanceof SVGRectElement && svgOf('rect') instanceof SVGGeometryElement && svgOf('g') instanceof SVGGElement && svgOf('g') instanceof SVGGraphicsElement && !(svgOf('linearGradient') instanceof SVGGraphicsElement) && svgOf('linearGradient') instanceof SVGGradientElement && drawn.querySelector('path') instanceof SVGPathElement && drawn.querySelector('circle') instanceof SVGCircleElement && drawn.querySelector('text') instanceof SVGTextElement && drawn.querySelector('g') instanceof SVGGElement && drawn.firstChild instanceof SVGGraphicsElement && Object.getPrototypeOf(drawn.querySelector('foo')) === SVGElement.prototype && !('getBBox' in svgOf('stop')));
        check('unknown HTML tags', () => document.createElement('foo') instanceof HTMLUnknownElement && !(document.createElement('section') instanceof HTMLUnknownElement) && !(document.createElement('x-foo') instanceof HTMLUnknownElement) && document.createElement('map') instanceof HTMLMapElement && document.createElementNS('http://www.w3.org/1999/xhtml', 'bar') instanceof HTMLUnknownElement);
        check('move gives removal then insertion', () => moved.length === 2 && moved[0].removedNodes[0] === b && moved[0].previousSibling === a && moved[1].addedNodes[0] === b && moved[1].previousSibling === null && moved[1].nextSibling === a);
        const fragment = document.createDocumentFragment(); fragment.append(document.createElement('u'), document.createElement('s'));
        p.append(fragment);
        const inserted = observer.takeRecords();
        check('fragment insert is one record', () => inserted.length === 1 && inserted[0].addedNodes.length === 2);
        p.append(document.createElement('q'), 'text', document.createElement('em'));
        const appended = observer.takeRecords();
        check('append of several nodes is one record', () => appended.length === 1 && appended[0].addedNodes.length === 3 && appended[0].nextSibling === null);
        const first = p.firstChild, next = first.nextSibling;
        first.replaceWith(document.createElement('dd'), document.createElement('dt'));
        const replaced = observer.takeRecords();
        check('replaceWith is one record', () => replaced.length === 1 && replaced[0].addedNodes.length === 2 && replaced[0].removedNodes[0] === first && replaced[0].previousSibling === null && replaced[0].nextSibling === next);
        const head = p.firstChild;
        p.lastChild.before(head, document.createElement('kbd'));
        const moved2 = observer.takeRecords();
        check('before moves out, then inserts as one record', () => moved2.length === 2 && moved2[0].removedNodes[0] === head && moved2[1].addedNodes.length === 2 && moved2[1].addedNodes[0] === head);
        observer.disconnect();
        const text = document.getElementById('t').firstChild, range = document.createRange();
        range.setStart(text, 4); range.setEnd(text, 5);
        text.data = 'hi';
        check('data change clamps', () => range.startOffset === 0 && range.endOffset === 0 && range.startContainer === text);
        text.data = 'hello'; range.setStart(text, 1); range.setEnd(text, 4);
        text.insertData(0, 'xx');
        check('insertData shifts', () => range.startOffset === 3 && range.endOffset === 6);
        const tail = text.splitText(4);
        check('splitText moves the end', () => range.startContainer === text && range.startOffset === 3 && range.endContainer === tail && range.endOffset === 2);
        const parentRange = document.createRange(); parentRange.setStart(p, 2); parentRange.setEnd(p, 3);
        p.insertBefore(document.createElement('hr'), p.firstChild);
        check('insert shifts parent offsets', () => parentRange.startOffset === 3 && parentRange.endOffset === 4);
        p.firstChild.remove();
        check('remove shifts back', () => parentRange.startOffset === 2 && parentRange.endOffset === 3);
        const inner = document.createRange(); inner.selectNodeContents(a); a.remove();
        check('removed container moves to the parent', () => inner.startContainer === p && inner.endContainer === p);
        const lines = document.createElement('p'), linesObserver = new MutationObserver(() => {});
        lines.textContent = 'old';
        linesObserver.observe(lines, { childList: true });
        lines.innerText = 'a\nb';
        const lineRecords = linesObserver.takeRecords();
        check('innerText is one record', () => lineRecords.length === 1 && lineRecords[0].removedNodes.length === 1 && lineRecords[0].addedNodes.length === 3);
        const merged = document.createElement('p'), mergedObserver = new MutationObserver(() => {}), atEmpty = document.createRange();
        merged.append('ab', 'c', '');
        atEmpty.setStart(merged, 2);
        mergedObserver.observe(merged, { characterData: true, subtree: true });
        merged.normalize();
        check('normalize only removes an empty text, like Chrome', () => merged.firstChild.data === 'abc' && mergedObserver.takeRecords().length === 1 && atEmpty.startContainer === merged && atEmpty.startOffset === 1);
        "#,
  );
  engine.tick().unwrap();
}

#[test]
fn document_types_follow_the_parser_and_the_document() {
  checked_page(
    "<!DOCTYPE html><html><body><p>x</p></body></html>",
    r#"
        const doctype = document.doctype;
        check('parsed', () => doctype instanceof DocumentType && doctype.nodeType === 10 && doctype.name === 'html' && doctype.publicId === '' && doctype.systemId === '' && doctype.nodeName === 'html' && doctype.textContent === null && document.firstChild === doctype && document.childNodes.length === 2);
        check('standards mode', () => document.compatMode === 'CSS1Compat');
        check('serialized', () => new XMLSerializer().serializeToString(document).startsWith('<!DOCTYPE html><html xmlns="http://www.w3.org/1999/xhtml">'));
        check('string tag', () => Object.prototype.toString.call(doctype) === '[object DocumentType]');
        check('created', () => { const made = document.implementation.createDocumentType('svg:svg', '-//W3C//DTD SVG 1.1//EN', 'x.dtd'); return made.name === 'svg:svg' && made.publicId === '-//W3C//DTD SVG 1.1//EN' && made.systemId === 'x.dtd' && made.parentNode === null; });
        check('invalid name', () => { try { document.implementation.createDocumentType('a b', '', ''); return false; } catch (e) { return e.name === 'InvalidCharacterError'; } });
        check('only documents hold doctypes', () => { try { document.body.append(document.implementation.createDocumentType('html', '', '')); return false; } catch (e) { return e.name === 'HierarchyRequestError'; } });
        check('moves', () => { doctype.remove(); const gone = document.doctype === null; document.insertBefore(doctype, document.documentElement); return gone && document.doctype === doctype && document.firstChild === doctype; });
        const parse = source => new DOMParser().parseFromString(source, 'text/html');
        check('no quirks mode', () => parse('<p>x').compatMode === 'CSS1Compat' && parse('<!DOCTYPE HTML PUBLIC "-//W3C//DTD HTML 4.01 Transitional//EN"><p>').compatMode === 'CSS1Compat' && parse('<!doctype html><p>').doctype.name === 'html');
        check('text skips doctypes', () => document.body.textContent === 'x');
        "#,
  );
}

#[test]
fn custom_element_reactions_wait_for_the_call_and_report_errors() {
  let (_, engine) = checked_page(
    "<html><body><div id='box'></div><x-bad id='bad'></x-bad></body></html>",
    r#"
        globalThis.log = []; globalThis.errors = [];
        addEventListener('error', event => { errors.push(event.error.message); event.preventDefault(); });
        customElements.define('x-throw', class extends HTMLElement { connectedCallback() { log.push('in:' + this.id); throw new Error('boom ' + this.id); } });
        const box = document.getElementById('box'), a = document.createElement('x-throw'), b = document.createElement('x-throw');
        a.id = 'a'; b.id = 'b';
        box.append(a, b);
        check('a throwing callback does not stop the insertion', () => b.parentNode === box && log.join() === 'in:a,in:b');
        check('callback errors are reported', () => errors.join() === 'boom a,boom b');
        globalThis.defined = false;
        customElements.whenDefined('x-bad').then(() => defined = true);
        customElements.define('x-bad', class extends HTMLElement { constructor() { super(); throw new Error('constructor'); } connectedCallback() { log.push('bad'); } });
        check('a throwing upgrade is reported and fails for good', () => errors.at(-1) === 'constructor' && !log.includes('bad'));
        const bad = document.getElementById('bad'); box.append(bad);
        check('a failed element does not upgrade again', () => errors.length === 3 && !log.includes('bad'));
        const observer = new MutationObserver(() => {}); observer.observe(box, { childList: true, attributes: true, subtree: true });
        customElements.define('x-writer', class extends HTMLElement { static observedAttributes = ['data-on']; connectedCallback() { log.push('connected'); this.setAttribute('data-on', '1'); } attributeChangedCallback(name, old, value) { log.push(name + '=' + value); } });
        log.length = 0; box.append(document.createElement('x-writer'));
        check('records keep the browser order', () => observer.takeRecords().map(record => record.type).join() === 'childList,attributes');
        check('callbacks run in queue order', () => log.join() === 'connected,data-on=1');
        log.length = 0; box.innerHTML = '<x-writer data-on="2"></x-writer>';
        check('parsed elements upgrade with their attributes', () => log.join() === 'data-on=2,connected,data-on=1');
        const clone = box.firstChild.cloneNode();
        check('clones upgrade after their attributes are copied', () => clone instanceof customElements.get('x-writer') && clone.getAttribute('data-on') === '1');
        "#,
  );
  engine.tick().unwrap();
  assert_eq!(engine.eval("String(defined)", "test").unwrap(), "true");
}

#[test]
fn custom_element_registry_defines_customized_built_ins_like_chrome() {
  checked_page(
    "<html><body><button is='fancy-b' id='p'>x</button><div is='fancy-b' id='q'></div></body></html>",
    r#"
        const log = [];
        class F extends HTMLButtonElement { constructor() { super(); log.push('ctor ' + this.localName); } connectedCallback() { log.push('connected ' + this.id); } }
        check('registry class', () => typeof CustomElementRegistry === 'function' && customElements instanceof CustomElementRegistry && Object.prototype.toString.call(customElements) === '[object CustomElementRegistry]');
        check('registry is not constructible', () => { try { new CustomElementRegistry(); } catch (e) { return e instanceof TypeError; } });
        const waiting = customElements.whenDefined('fancy-b');
        check('whenDefined gives one promise', () => waiting === customElements.whenDefined('fancy-b'));
        check('whenDefined rejects an invalid name', () => customElements.whenDefined('nope').catch(() => {}) instanceof Promise);
        customElements.define('fancy-b', F, { extends: 'button' });
        check('parsed built-ins upgrade', () => document.getElementById('p') instanceof F && !(document.getElementById('q') instanceof F) && log.join() === 'ctor button,connected p');
        const made = document.createElement('button', { is: 'fancy-b' });
        check('createElement with is', () => made instanceof F && made.getAttribute('is') === null && made.outerHTML === '<button is="fancy-b"></button>');
        const built = new F();
        check('constructor makes the extended element', () => built.localName === 'button' && built.outerHTML === '<button is="fancy-b"></button>');
        check('clones keep the is value', () => made.cloneNode() instanceof F);
        check('get and getName', () => customElements.get('fancy-b') === F && customElements.getName(F) === 'fancy-b');
        check('the name is not an autonomous element', () => !(document.createElement('fancy-b') instanceof F));
        check('extends needs a built-in element', () => ['x-z', 'bogus'].every(local => { try { customElements.define('x-' + local, class extends HTMLElement {}, { extends: local }); } catch (e) { return e.name === 'NotSupportedError'; } }));
        const later = document.createElement('button', { is: 'later-b' }); document.body.append(later);
        class L extends HTMLButtonElement {}
        customElements.define('later-b', L, { extends: 'button' });
        check('define upgrades elements made before it', () => later instanceof L);
        const t = document.createElement('template'); t.innerHTML = '<button is="fancy-b">z</button>';
        const kid = t.content.firstChild; customElements.upgrade(kid);
        check('upgrade', () => kid instanceof F);
        "#,
  );
}

#[test]
fn svg_geometry_methods_measure_shapes_like_chrome() {
  checked_page(
    r#"<html><body><svg width=200 height=200>
      <path id=p d="M10 10 L110 10 Q 150 50 110 90 C 80 120 40 120 10 90 Z" pathLength="10"/>
      <rect id=r x=10 y=20 width=30 height=40 rx=5 /><circle id=c cx=50 cy=50 r=20 /><ellipse id=e cx=50 cy=50 rx=30 ry=10 />
      <line id=l x1=0 y1=0 x2=30 y2=40 /><polyline id=pl points="0,0 10,0 10,10" /><polygon id=pg points="0,0 10,0 10,10" />
      <path id=arc d="M0 0 A 10 10 0 0 1 20 0" /><path id=empty d="" />
      <path id=s d="M10 10 h50 v50 h-50 z" stroke-width="10" />
    </svg></body></html>"#,
    r#"
        const $ = id => document.getElementById(id), near = (a, b, tolerance) => Math.abs(a - b) <= tolerance;
        const at = (id, fraction) => { const el = $(id), point = el.getPointAtLength(el.getTotalLength() * fraction); return [point.x, point.y]; };
        const lengths = { p: 384.408, r: 130.615, c: 124.854, e: 133.376, l: 50, pl: 20, pg: 34.142, arc: 31.42 };
        for (const [id, length] of Object.entries(lengths)) check('length of ' + id + ': ' + $(id).getTotalLength(), () => near($(id).getTotalLength(), length, length * 0.007));
        const points = { p: [109.73, 90.268], r: [35, 60], c: [30, 50], e: [20, 50], l: [15, 20], pl: [10, 0], pg: [10, 7.071], arc: [10, -10] };
        for (const [id, [x, y]] of Object.entries(points)) check('middle of ' + id + ': ' + at(id, 0.5), () => near(at(id, 0.5)[0], x, 1) && near(at(id, 0.5)[1], y, 1));
        check('starts', () => at('r', 0).join() === '15,20' && at('c', 0).join() === '70,50' && at('p', 1).join() === '10,10');
        check('lengths outside the path', () => $('l').getPointAtLength(-5).x === 0 && $('l').getPointAtLength(1000).x === 30 && $('l').getPointAtLength(1) instanceof DOMPoint);
        check('an empty path', () => { try { $('empty').getPointAtLength(1); } catch (error) { return error.name === 'InvalidStateError' && $('empty').getTotalLength() === 0; } });
        const s = $('s');
        check('fill', () => [[35, 35], [10, 10], [9, 9], [60, 60], [61, 35]].map(([x, y]) => s.isPointInFill(new DOMPoint(x, y))).join() === 'true,true,false,true,false');
        check('stroke', () => [[35, 35], [10, 10], [6, 35], [4, 35], [64, 35], [66, 35]].map(([x, y]) => s.isPointInStroke({ x, y })).join() === 'false,true,true,false,true,false');
        check('only geometry elements', () => !('getTotalLength' in document.createElementNS('http://www.w3.org/2000/svg', 'g')));
        const make = tag => document.createElementNS('http://www.w3.org/2000/svg', tag);
        check('length properties only where Chrome has them', () => !('x' in make('g')) && !('width' in make('circle')) && 'r' in make('circle') && 'width' in make('feBlend') && !('x' in make('feFuncA')) && 'x2' in make('linearGradient') && 'fr' in make('radialGradient'));
        check('lengths', () => $('r').width.baseVal.value === 30 && $('c').r.animVal.value === 20 && ($('l').x2.baseVal.value = 7, $('l').getAttribute('x2') === '7'));
        check('text position lists', () => { const text = make('text'); text.setAttribute('x', '1 2,3'); return text.x.baseVal.numberOfItems === 3 && text.x.baseVal.getItem(2).value === 3 && make('text').y.baseVal.length === 0; });
        "#,
  );
}

#[test]
fn svg_fragments_parse_in_their_context() {
  checked_page(
    "<html><body><svg id='s'><g id='g'></g></svg></body></html>",
    r#"
        const NS = 'http://www.w3.org/2000/svg', g = document.getElementById('g');
        g.insertAdjacentHTML('beforeend', '<rect width="5" height="5"/><circle r="2"/><linearGradient id=lg></linearGradient><div>html</div>');
        check('self-closing tags close', () => g.children.length === 4 && g.children[0].localName === 'rect' && !g.children[0].firstChild && g.children[1].localName === 'circle');
        check('SVG tag names keep their case', () => g.children[2].localName === 'linearGradient' && g.querySelector('linearGradient')?.id === 'lg');
        check('fragment children are SVG elements', () => g.children[0] instanceof SVGElement && g.children[0].namespaceURI === NS && typeof g.children[0].getBBox === 'function');
        check('breakout tags stay HTML', () => g.children[3] instanceof HTMLElement && !(g.children[3] instanceof SVGElement));
        const detached = document.createElementNS(NS, 'g'); detached.innerHTML = '<rect viewbox="0 0 1 1"/><circle/>';
        check('innerHTML of a detached SVG element', () => detached.children.length === 2 && detached.firstChild instanceof SVGElement && detached.firstChild.getAttribute('viewBox') === '0 0 1 1');
        const range = document.createRange(); range.selectNodeContents(g);
        const fragment = range.createContextualFragment('<path d="M0 0"/><text>t</text>');
        check('contextual fragments in SVG', () => fragment.childNodes.length === 2 && fragment.firstChild instanceof SVGElement && fragment.lastChild.textContent === 't');
        const object = document.createElementNS(NS, 'foreignObject'); object.innerHTML = '<p>x</p>';
        check('HTML integration points parse HTML', () => object.firstChild instanceof HTMLElement && object.firstChild.localName === 'p');
        "#,
  );
}

#[test]
fn range_contents_walk_only_the_boundary_paths() {
  checked_page(
    "<html><body><div id='root'><p id='one'>abc<b>def</b></p><p id='two'>ghi</p><p id='three'><i>jkl</i>mno</p></div></body></html>",
    r#"
        const root = document.getElementById('root'), one = document.getElementById('one'), three = document.getElementById('three');
        const range = document.createRange(); range.setStart(one.firstChild, 1); range.setEnd(three.lastChild, 2);
        check('cloneContents', () => { const div = document.createElement('div'); div.append(range.cloneContents()); return div.innerHTML === '<p id="one">bc<b>def</b></p><p id="two">ghi</p><p id="three"><i>jkl</i>mn</p>'; });
        check('toString', () => range.toString() === 'bcdefghijklmn');
        check('toString off the tree', () => { const d = document.createElement('div'); d.innerHTML = 'a<!--c--><b>b<i>c</i></b>de'; const r = document.createRange(); r.setStart(d, 0); r.setEnd(d.lastChild, 1); const empty = document.createRange(); empty.setStart(d, 1); empty.setEnd(d, 2); return r.toString() === 'abcd' && empty.toString() === ''; });
        range.deleteContents();
        check('deleteContents', () => root.innerHTML === '<p id="one">a</p><p id="three">o</p>' && range.collapsed && range.startContainer === root && range.startOffset === 1);
        const list = document.createElement('ul'); for (let i = 0; i < 3000; i++) list.append(document.createElement('li')); document.body.append(list);
        const many = document.createRange(); many.setStart(list, 1000); many.setEnd(list, 2000);
        check('cloneContents of siblings', () => many.cloneContents().childNodes.length === 1000);
        many.deleteContents();
        check('deleteContents of siblings', () => list.childNodes.length === 2000 && many.startOffset === 1000 && many.collapsed);
        const garbage = []; for (let i = 0; i < 100; i++) { const r = document.createRange(); r.setStart(list.firstChild, 0); garbage.push(r); }
        const far = document.createRange(); far.setStart(list, 5); far.setEnd(list, 6);
        list.firstChild.remove();
        check('ranges inside a removed node move to its parent', () => garbage.every(r => r.startContainer === list && r.startOffset === 0) && far.startOffset === 4 && far.endOffset === 5);
        const copy = far.cloneRange(); list.prepend(document.createElement('li'));
        check('clones are live too', () => copy.startOffset === 5 && copy.endOffset === 6);
        "#,
  );
}

#[test]
fn busy_hosts_keep_page_writes() {
  let (host, engine) = checked_page("<html><body></body></html>", "");
  {
    let _busy = host.borrow_mut();
    engine
      .eval("document.body.setAttribute('data-kept', '1')", "test")
      .unwrap();
  }
  engine.tick().unwrap();
  let host = host.borrow().store.clone();
  let host = host.borrow();
  let doc = &host.pages[&1].doc;
  let body = doc
    .nodes
    .iter()
    .position(|node| node.tag == "body")
    .unwrap();
  assert_eq!(
    doc.nodes[body].attrs.get("data-kept").map(String::as_str),
    Some("1")
  );
}

#[test]
fn reflected_attributes_like_chrome() {
  checked_page(
    "<html><body><a id='a'>x</a><img id='img'><div id='d' spellcheck='false'><p id='p'>t</p></div><textarea id='t'></textarea><progress id='pr'></progress></body></html>",
    r#"
        const $ = id => document.getElementById(id), el = tag => document.createElement(tag), d = el('div');
        check('draggable', () => !$('a').draggable && $('img').draggable && (d.draggable = true, d.getAttribute('draggable') === 'true') && (d.draggable = false, d.getAttribute('draggable') === 'false'));
        check('spellcheck inherits', () => el('div').spellcheck && !$('p').spellcheck && ($('p').spellcheck = true, $('p').getAttribute('spellcheck') === 'true'));
        check('translate', () => el('div').translate && (d.translate = false, d.getAttribute('translate') === 'no'));
        d.accessKey = 'k'; d.enterKeyHint = 'go'; d.inputMode = 'numeric'; d.nonce = 'n';
        check('strings', () => d.getAttribute('accesskey') === 'k' && d.getAttribute('enterkeyhint') === 'go' && d.inputMode === 'numeric' && d.nonce === 'n' && !d.hasAttribute('nonce') && el('div').accessKey === '');
        check('keywords', () => (d.setAttribute('enterkeyhint', 'BOGUS'), d.enterKeyHint === '') && (d.setAttribute('inputmode', 'Numeric'), d.inputMode === 'numeric') && (d.dir = 'RTL', d.dir === 'rtl') && (d.dir = 'x', d.dir === '') && document.dir === '');
        check('hidden', () => (d.hidden = 'until-found', d.hidden === 'until-found') && (d.hidden = true, d.getAttribute('hidden') === '') && (d.hidden = 0, !d.hasAttribute('hidden')));
        check('tabIndex', () => [el('a'), el('area'), el('object'), el('video'), el('select')].every(node => node.tabIndex === 0) && el('summary').tabIndex === -1 && el('div').tabIndex === -1);
        check('contentEditable', () => d.contentEditable === 'inherit' && (d.setAttribute('contenteditable', ''), d.contentEditable === 'true' && d.isContentEditable) && (d.setAttribute('contenteditable', 'BOGUS'), d.contentEditable === 'inherit' && !d.isContentEditable) && (d.contentEditable = 'inherit', !d.hasAttribute('contenteditable')));
        check('contentEditable rejects values', () => { try { d.contentEditable = 'nope'; } catch (e) { return e.name === 'SyntaxError'; } });
        check('numbers', () => el('input').maxLength === -1 && el('input').size === 20 && $('t').rows === 2 && $('t').cols === 20 && el('td').colSpan === 1 && el('ol').start === 1 && $('pr').max === 1 && $('pr').position === -1 && (() => { try { el('input').maxLength = -2; } catch (e) { return e.name === 'IndexSizeError'; } })());
        // Chrome's values for the legacy table attributes.
        const td = el('td'), col = el('col'), table = el('table');
        check('table spans', () => (td.setAttribute('colspan', '2000'), td.colSpan === 1000) && (td.setAttribute('rowspan', '70000'), td.rowSpan === 65534) && (td.setAttribute('rowspan', '-1'), td.rowSpan === 1) && (col.setAttribute('span', '0'), col.span === 1) && (td.colSpan = 0, td.getAttribute('colspan') === '0') && (col.span = 0, col.getAttribute('span') === '0') && (td.rowSpan = -1, td.getAttribute('rowspan') === '1'));
        check('table strings', () => td.ch === '' && col.chOff === '' && (td.ch = '.', td.getAttribute('char') === '.') && (td.bgColor = null, td.getAttribute('bgcolor') === '') && (table.cellSpacing = null, table.getAttribute('cellspacing') === '') && (table.cellPadding = undefined, table.getAttribute('cellpadding') === 'undefined'));
        check('anchor parts', () => el('a').protocol === ':' && el('a').origin === '' && $('a').text === 'x');
        check('img', () => (i => (i.alt = 'a', i.loading = 'lazy', i.getAttribute('alt') === 'a' && i.loading === 'lazy' && el('img').loading === 'auto' && el('img').decoding === 'auto' && el('img').crossOrigin === null))(el('img')));
        const host = el('div'); host.innerHTML = '<b>x</b>'; document.body.append(host);
        check('newer methods', () => host.webkitMatchesSelector('div') && host.getHTML() === '<b>x</b>' && (host.setHTMLUnsafe('<i>y</i>'), host.innerHTML === '<i>y</i>') && typeof host.checkVisibility() === 'boolean' && (host.part.add('p'), host.getAttribute('part') === 'p'));
        const outer = el('div'), inner = el('p'), open = outer.attachShadow({ mode: 'open', serializable: true, delegatesFocus: true }), closed = inner.attachShadow({ mode: 'closed' });
        open.innerHTML = '<i>s</i>'; closed.innerHTML = '<u>c</u>'; outer.append(inner); inner.append('t');
        check('getHTML options', () => outer.getHTML() === '<p>t</p>' && outer.getHTML({ serializableShadowRoots: true }) === '<template shadowrootmode="open" shadowrootdelegatesfocus="" shadowrootserializable=""><i>s</i></template><p>t</p>' && outer.getHTML({ shadowRoots: [closed] }) === '<p><template shadowrootmode="closed"><u>c</u></template>t</p>' && open.getHTML({ shadowRoots: [] }) === '<i>s</i>');
        check('outerText', () => (host.firstChild.outerText = 'plain', host.innerHTML === 'plain'));
    "#,
  );
}

#[test]
fn reflected_attributes_follow_html_rules() {
  checked_page(
    "<html><body></body></html>",
    r#"
        const el = tag => document.createElement(tag), throws = (fn, name) => { try { fn(); } catch (e) { return e.name === name; } };
        const reads = (node, name, attr, values) => values.every(([value, expected]) => (node.setAttribute(attr, value), Object.is(node[name], expected)));
        const writes = (node, name, attr, values) => values.every(([value, expected]) => (node[name] = value, node.getAttribute(attr) === expected));
        check('long', () => reads(el('pre'), 'width', 'width', [['-0', 0], [' \t7x', 7], ['\v7', 0], ['\u00a07', 0], ['2147483648', 0], ['-2147483648', -2147483648], ['+3', 3]]) && writes(el('li'), 'value', 'value', [[{ valueOf: () => 3 }, '3'], [2 ** 32 + 5, '5'], [-7, '-7'], ['x', '0']]));
        check('limited long', () => reads(el('input'), 'maxLength', 'maxlength', [['-1', -1], ['-0', 0], ['5', 5]]) && throws(() => el('textarea').minLength = -1, 'IndexSizeError'));
        check('unsigned long', () => reads(el('img'), 'hspace', 'hspace', [['-1', 0], ['2147483648', 0], ['9', 9]]) && writes(el('select'), 'size', 'size', [[-1, '0'], [2147483647, '2147483647'], ['-0', '0']]) && el('marquee').scrollDelay === 85);
        check('limited unsigned long', () => throws(() => el('input').size = 0, 'IndexSizeError') && writes(el('input'), 'size', 'size', [[2 ** 31, '20']]) && writes(el('textarea'), 'rows', 'rows', [[0, '2'], [4, '4']]) && reads(el('textarea'), 'cols', 'cols', [['0', 20], ['3', 3]]));
        check('clamped', () => reads(el('td'), 'colSpan', 'colspan', [['0', 1], ['2000', 1000], ['x', 1]]) && reads(el('th'), 'rowSpan', 'rowspan', [['0', 0], ['99999999999', 65534]]));
        check('double', () => reads(el('progress'), 'max', 'max', [['1e2', 100], ['1.e1', 10], ['-1', 1], ['1.8e308', 1], ['.5', 0.5]]) && (p => (p.max = 3, p.max = -1, p.max === 3))(el('progress')) && throws(() => el('progress').value = NaN, 'TypeError'));
        check('enum', () => reads(el('track'), 'kind', 'kind', [['bogus', 'metadata'], ['CAPTIONS', 'captions']]) && el('track').kind === 'subtitles' && reads(el('link'), 'as', 'as', [['tracK', 'track'], ['trac\u212a', '']]) && reads(el('th'), 'scope', 'scope', [['Row', 'row'], ['x', '']]) && el('form').method === 'get' && el('button').formMethod === '' && reads(el('input'), 'formEnctype', 'formenctype', [['x', 'application/x-www-form-urlencoded']]));
        check('nullable enum', () => (i => (i.crossOrigin = '', i.crossOrigin === 'anonymous' && (i.crossOrigin = undefined, !i.hasAttribute('crossorigin') && i.crossOrigin === null)))(el('img')));
        check('url', () => (o => (o.codeBase = 'x', o.codeBase === new URL('x', document.baseURI).href))(el('object')) && el('object').codeBase === '' && el('form').action === document.URL && (f => (f.action = '', f.action === document.URL))(el('form')));
        check('null as empty', () => (b => (b.bgColor = null, b.getAttribute('bgcolor') === '' && (b.aLink = null, b.getAttribute('alink') === '')))(el('body')) && (document.fgColor = 'red', document.body.getAttribute('text') === 'red' && document.fgColor === 'red'));
        check('names', () => (m => (m.httpEquiv = 'x', m.getAttribute('http-equiv') === 'x'))(el('meta')) && (i => (i.defaultChecked = true, i.hasAttribute('checked') && el('input').dirName === ''))(el('input')) && el('frame').noResize === false);
        check('tabIndex', () => reads(el('div'), 'tabIndex', 'tabindex', [['-0', 0], ['2147483648', -1], ['\v1', -1]]));
        const d = el('div'); d.getAttribute = d.setAttribute = () => { throw new Error('called'); };
        check('own methods', () => (d.title = 'x', d.title === 'x'));
        check('body setter', () => (doc => (f => (doc.body = f, doc.body === f && !doc.querySelector('body') && throws(() => doc.body = doc.createElement('div'), 'HierarchyRequestError')))(doc.createElement('frameset')))(document.implementation.createHTMLDocument('')));
    "#,
  );
}

#[test]
fn dom_api_edges_like_chrome() {
  let (_, engine) = checked_page(
    "<html><body><div id='h'></div><p id='p'>abc</p></body></html>",
    r#"
        const $ = id => document.getElementById(id), el = tag => document.createElement(tag);
        check('token list keys are its indexes', () => (d => (d.className = 'a b', Object.keys(d.classList).join() === '0,1' && JSON.stringify(d.classList) === '{"0":"a","1":"b"}'))(el('div')));
        check('replaceChildren keeps the children when a node is invalid', () => (d => { d.append('k'); try { d.replaceChildren(document.body); } catch (e) { return e.name === 'HierarchyRequestError' && d.childNodes.length === 1; } })($('h').appendChild(el('div'))));
        check('classList.supports throws', () => { try { el('div').classList.supports('x'); } catch (e) { return e instanceof TypeError; } });
        check('UIEvent view', () => new UIEvent('x').view === null && new MouseEvent('m', { view: window }).view === window);
        const st = el('div'); st.style.color = 'red'; st.style.width = '1px'; st.style.color = 'blue';
        check('style keeps order', () => st.style.cssText === 'color: blue; width: 1px;');
        const dup = el('div'); dup.style.cssText = 'color:red;width:1px;color:blue'; dup.style.color = 'green';
        check('style drops earlier duplicates', () => dup.style.cssText === 'width: 1px; color: green;');
        const views = []; const field = el('input'); document.body.append(field); for (const type of ['focus', 'focusin', 'blur', 'focusout']) field.addEventListener(type, e => views.push(e.view === window)); field.focus(); field.blur();
        check('focus events have a view', () => views.join() === 'true,true,true,true');
        check('DOMException codes', () => new DOMException('', 'InUseAttributeError').code === 10 && new DOMException('', 'HierarchyRequestError').code === 3);
        let records = 0; new MutationObserver(r => records += r.length).observe(st, { attributes: true }); st.style.color = 'blue';
        globalThis.__records = () => records;
        const r = document.createRange(), t = $('p').firstChild; r.setStart(t, 1); r.setEnd(t, 3); const c = r.cloneRange(); c.collapse(true);
        check('Range constants', () => Range.START_TO_END === 1 && r.compareBoundaryPoints(Range.START_TO_END, c) === 1 && r.compareBoundaryPoints(Range.END_TO_START, c) === 0);
        check('Range rejects doctype', () => { try { r.setStart(document.doctype ?? document.implementation.createDocumentType('html', '', ''), 0); } catch (e) { return e.name === 'InvalidNodeTypeError' && e.code === 24; } });
        const box = el('input'); box.type = 'checkbox'; const num = el('input'); num.type = 'number';
        check('no selection on checkbox', () => box.selectionStart === null && num.selectionStart === null && (() => { try { box.setSelectionRange(0, 1); } catch (e) { return e.name === 'InvalidStateError'; } })());
        check('date sanitizing', () => (d => (d.type = 'date', d.value = '2020-13-01', d.value === '' && (d.value = '2020-02-03', d.value === '2020-02-03')))(el('input')));
        check('tabIndex setter', () => (d => (d.tabIndex = '5x', d.getAttribute('tabindex') === '0'))(el('div')));
        check('enumerated', () => el('img').referrerPolicy === '' && el('img').fetchPriority === 'auto' && el('video').preload === 'metadata' && el('track').kind === 'subtitles' && el('button').formMethod === '' && (a => (a.referrerPolicy = 'BOGUS', a.referrerPolicy === ''))(el('a')) && (l => (l.as = 'Script', l.as === 'script'))(el('link')));
        check('text setters', () => (s => (s.text = 'x()', s.outerHTML === '<script>x()</script>'))(el('script')) && el('img').currentSrc === '');
        check('svg className', () => (s => (s.setAttribute('class', 'a'), typeof s.className === 'object' && s.className.baseVal === 'a' && s.className === s.className))(document.createElementNS('http://www.w3.org/2000/svg', 'svg')));
        const shadow = $('h').attachShadow({ mode: 'open' }); shadow.innerHTML = '<button>b</button>'; shadow.firstChild.focus();
        check('host matches :focus', () => $('h').matches(':focus') && $('h').matches(':focus-within') && !$('p').matches(':focus'));
        shadow.firstChild.blur();
        check('host loses :focus', () => !$('h').matches(':focus'));
        const order = []; globalThis.__order = order;
        requestAnimationFrame(() => { order.push('raf1'); Promise.resolve().then(() => order.push('micro')); });
        requestAnimationFrame(() => order.push('raf2'));
    "#,
  );
  engine.eval("__omappAnimationFrame()", "test").unwrap();
  assert_eq!(
    engine
      .eval("__order.join() + ' ' + __records()", "test")
      .unwrap(),
    "raf1,micro,raf2 0"
  );
}

#[test]
fn documents_like_chrome() {
  checked_page(
    "<!doctype html><html><body><form name='f1' id='f1'></form><img name='im'><a href='#x'>x</a><a name='n'>y</a><div id='dsd'><template shadowrootmode='open'><slot></slot></template><b>b</b></div></body></html>",
    r#"
        check('collections', () => document.forms.length === 1 && document.forms.f1.id === 'f1' && document.images.length === 1 && document.links.length === 1 && document.anchors.length === 1 && document.scripts.length === 0);
        check('fields', () => document.charset === 'UTF-8' && document.inputEncoding === 'UTF-8' && document.designMode === 'off' && document.referrer === '' && typeof document.lastModified === 'string' && document.contentType === 'text/html');
        document.cookie = 'a=1'; document.cookie = 'b=2; path=/'; document.cookie = 'a=; max-age=0';
        check('cookies', () => document.cookie === 'b=2');
        const made = document.implementation.createHTMLDocument('X'), p = made.createElement('p');
        check('created documents', () => made.doctype.name === 'html' && made.compatMode === 'CSS1Compat' && made.URL === 'about:blank' && made.defaultView === null && p.ownerDocument === made && made.createTextNode('t').ownerDocument === made);
        document.adoptNode(p);
        check('adopted nodes', () => p.ownerDocument === document && document.importNode(made.createElement('q')).ownerDocument === document);
        check('declarative shadow roots', () => { const host = document.getElementById('dsd'); return host.shadowRoot?.mode === 'open' && host.querySelector('template') === null && host.shadowRoot.querySelector('slot').assignedNodes()[0].localName === 'b'; });
        check('shadow hosts', () => { try { document.createElement('input').attachShadow({ mode: 'open' }); } catch (e) { return e.name === 'NotSupportedError' && document.createElement('x-y').attachShadow({ mode: 'open', delegatesFocus: true }).delegatesFocus; } });
        check('custom element names', () => { try { customElements.define('nodash', class extends HTMLElement {}); } catch (e) { return e.name === 'SyntaxError'; } });
        check('namespaces', () => document.body.lookupNamespaceURI(null) === 'http://www.w3.org/1999/xhtml' && document.body.isDefaultNamespace('http://www.w3.org/1999/xhtml') && document.getElementsByTagNameNS('*', 'a').length === 2);
        check('dataset names', () => { try { document.body.dataset['a-b'] = 1; } catch (e) { return e.name === 'SyntaxError'; } });
        const range = document.createRange(); range.selectNodeContents(document.body);
        check('ranges in other trees', () => { try { range.comparePoint(document.createElement('x'), 0); } catch (e) { return e.name === 'WrongDocumentError' && !range.isPointInRange(document.createElement('x'), 0); } });
        check('storage has', () => (localStorage.setItem('k', 'v'), 'k' in localStorage && !('nope' in localStorage)));
        check('attribute case follows the node document', () => { const xml = new DOMParser().parseFromString('<r/>', 'application/xml'), e = xml.createElementNS('http://www.w3.org/1999/xhtml', 'div'), inner = xml.createElementNS('http://www.w3.org/1999/xhtml', 'i'), html = document.createElement('div'); e.setAttribute('aB', 1); xml.documentElement.append(inner); inner.setAttribute('eF', 1); html.setAttribute('gH', 1); document.body.append(e); e.setAttribute('cD', 1); const names = [...e.attributes].map(a => a.name).join(); e.remove(); return names === 'aB,cd' && inner.getAttributeNames().join() === 'eF' && html.getAttributeNames().join() === 'gh'; });
    "#,
  );
}

#[test]
fn link_activation_and_details_toggles_like_chrome() {
  let (_, engine) = checked_page(
    "<html><body><a id='same' href='#frag'>a</a><a id='blocked' href='#other'>b</a><a id='web' href='https://example.com/'>c</a><details id='d'><summary>s</summary>x</details></body></html>",
    r#"
        const $ = id => document.getElementById(id);
        $('blocked').addEventListener('click', event => event.preventDefault());
        $('same').click();
        check('same-document links navigate', () => location.hash === '#frag');
        $('blocked').click(); $('web').click();
        check('canceled and web links stay', () => location.hash === '#frag');
        globalThis.toggles = [];
        $('d').addEventListener('toggle', event => toggles.push(event.oldState + '>' + event.newState));
        $('d').open = true; $('d').open = false;
    "#,
  );
  let started = std::time::Instant::now();
  while engine.eval("toggles.length", "test").unwrap() == "0"
    && started.elapsed() < std::time::Duration::from_secs(5)
  {
    engine.tick().unwrap();
  }
  assert_eq!(
    engine.eval("toggles.join()", "test").unwrap(),
    "closed>closed"
  );
}

#[test]
fn element_internals_like_chrome() {
  checked_page(
    "<html><body><form id='f'><input name='n' value='1'><object></object></form></body></html>",
    r#"
        class XField extends HTMLElement { static formAssociated = true; constructor() { super(); this.internals = this.attachInternals(); } }
        customElements.define('x-field', XField);
        const f = document.getElementById('f'), x = document.createElement('x-field'), i = x.internals, error = fn => { try { fn(); } catch (e) { return e.name; } };
        x.setAttribute('name', 'xf'); f.prepend(x); i.setFormValue('val');
        check('form participation', () => i.form === f && f.elements[0] === x && [...new FormData(f)].map(pair => pair.join('=')).join('&') === 'xf=val&n=1');
        check('one per custom element', () => error(() => x.attachInternals()) === 'NotSupportedError' && error(() => document.createElement('div').attachInternals()) === 'NotSupportedError');
        i.setValidity({ valueMissing: true }, 'need');
        let submitted = false; f.addEventListener('submit', event => { submitted = true; event.preventDefault(); });
        f.requestSubmit();
        check('validity', () => !i.validity.valid && i.validity.valueMissing && i.validationMessage === 'need' && !f.checkValidity() && !submitted);
        i.setValidity({});
        f.requestSubmit();
        check('valid again', () => i.validity.valid && i.validationMessage === '' && f.checkValidity() && submitted);
    "#,
  );
}

#[test]
fn table_parts_without_a_table_keep_their_displays_like_chrome() {
  checked_page(
    "<html><body><div id='p'><div class='c'>a</div> <div class='c'>b</div></div>\
         <div id='q' style='display:inline-block'><div class='r'><div class='c'>c</div><div class='c'>d</div></div></div>\
         <style>.c{display:table-cell}.r{display:table-row}</style></body></html>",
    r#"
        const p = document.getElementById('p'), q = document.getElementById('q');
        const display = node => getComputedStyle(node).display;
        const style = node => [display(node), getComputedStyle(node).justifyContent, getComputedStyle(node).rowGap].join();
        check('hosts keep their own styles', () => style(p) === 'block,normal,normal' && style(q) === 'inline-block,normal,normal');
        check('parts keep their displays', () => [display(p.firstChild), display(q.firstChild), display(q.firstChild.firstChild)].join() === 'table-cell,table-row,table-cell');
        check('cells of an anonymous table in text', () => p.innerText === 'a\tb' && q.innerText === 'c\td');
        p.children[1].style.display = 'block';
        check('a block among cells', () => display(p) === 'block' && display(p.firstChild) === 'table-cell' && display(p.children[1]) === 'block');
        p.children[1].style.display = '';
        p.append('text');
        check('text among cells', () => display(p) === 'block' && display(p.firstChild) === 'table-cell');
        p.lastChild.remove();
        q.firstChild.className = '';
        check('a row turns block', () => display(q) === 'inline-block' && display(q.firstChild) === 'block' && display(q.firstChild.firstChild) === 'table-cell');
        q.firstChild.className = 'r';
        check('the row comes back', () => display(q.firstChild) === 'table-row' && q.innerText === 'c\td');
        "#,
  );
}

#[test]
fn same_text_writes_large_fragments_and_id_queries() {
  let (host, engine) = css_page("<body><p id=label>a</p><div id=empty></div></body>");
  let dirty = |source: &str| {
    engine.tick().unwrap();
    host
      .borrow()
      .store
      .borrow_mut()
      .pages
      .get_mut(&1)
      .unwrap()
      .dirty = false;
    engine.eval(source, "test").unwrap();
    engine.tick().unwrap();
    host.borrow().store.borrow().pages[&1].dirty
  };
  assert!(!dirty(
    "const label = document.getElementById('label'), text = label.firstChild; label.textContent = 'a'; text.data = 'a'; text.replaceData(0, 1, 'a'); document.getElementById('empty').textContent = ''; document.getElementById('empty').replaceChildren(); if (label.firstChild !== text) throw Error('kept text')"
  ));
  assert!(dirty("label.textContent = 'b'"));
  assert!(dirty("label.firstChild.data = 'c'"));
  let result = engine.eval(r#"
        const fails = [], check = (name, fn) => { try { if (!fn()) fails.push(name); } catch (error) { fails.push(name + ': ' + error); } };
        check('observed same text', () => { const observer = new MutationObserver(() => {}); observer.observe(label, { childList: true, characterData: true, subtree: true }); const old = label.firstChild; old.data = 'c'; label.textContent = 'c'; const records = observer.takeRecords(); observer.disconnect(); return records.map(r => r.type).join() === 'characterData,childList' && records[1].removedNodes[0] === old && label.firstChild !== old && label.textContent === 'c'; });
        const n = 5000;
        const list = document.createElement('ul'); document.body.append(list);
        let fragment = document.createDocumentFragment(); for (let i = 0; i < n; i++) { const li = document.createElement('li'); li.id = 'i' + i; fragment.append(li); }
        list.append(fragment);
        check('wrapped fragment', () => !fragment.firstChild && list.childNodes.length === n && list.children[0].id === 'i0' && list.lastChild.id === 'i' + (n - 1) && list.children[777].previousSibling.id === 'i776');
        const template = document.createElement('template'); template.innerHTML = '<li>x</li>'.repeat(n);
        const marker = list.children[1]; list.insertBefore(template.content, marker);
        check('parsed fragment', () => list.childNodes.length === 2 * n && list.children[1].textContent === 'x' && list.children[n].textContent === 'x' && list.children[n + 1] === marker && marker.previousSibling.textContent === 'x');
        while (list.firstChild) list.removeChild(list.firstChild);
        check('mixed fragment', () => { const parsed = document.createElement('template'); parsed.innerHTML = '<b>1</b><b id=m>2</b><link><b>4</b>'; const content = parsed.content, kept = content.getElementById('m'), into = document.createElement('p'); into.innerHTML = '<i>0</i><i>5</i>'; into.insertBefore(content, into.lastChild); return into.innerHTML === '<i>0</i><b>1</b><b id="m">2</b><link><b>4</b><i>5</i>' && kept.parentNode === into && kept.nextSibling.nextSibling.textContent === '4' && into.lastChild.previousSibling.textContent === '4' && !content.firstChild; });
        check('removed', () => !list.firstChild && !list.childNodes.length);
        check('document fragment', () => { const parsed = document.createElement('template'); parsed.innerHTML = '<a></a>'; const two = parsed.content; try { document.appendChild(two); } catch (error) { return error.name === 'HierarchyRequestError' && two.childNodes.length === 1; } });
        document.body.insertAdjacentHTML('beforeend', '<section id=scope><b id=dup></b><i id=dup></i></section><b id=dup></b><template><b id=inner></b></template>');
        const scope = document.getElementById('scope');
        check('id query', () => document.querySelector('#scope') === scope && scope.querySelector('#scope') === null && scope.querySelector('#dup') === scope.firstChild && scope.querySelectorAll('#dup').length === 2 && document.querySelectorAll('#dup').length === 3 && document.querySelector('#dup') === scope.firstChild && document.querySelector('#inner') === null && document.querySelector('#missing') === null && document.querySelectorAll('#missing').length === 0);
        check('id query order', () => { const late = document.createElement('i'); late.id = 'order'; const early = document.createElement('i'); early.id = 'order'; scope.append(late); scope.prepend(early); return scope.querySelector('#order') === early && scope.querySelectorAll('#order')[0] === early; });
        check('id query shadow', () => { const shadow = scope.attachShadow({ mode: 'open' }); shadow.innerHTML = '<p id=deep></p>'; return document.querySelector('#deep') === null && shadow.querySelector('#deep') === shadow.firstChild; });
        check('bad id selector', () => { try { document.querySelector('#1a'); } catch (error) { return error.name === 'SyntaxError'; } });
        fails.join('\n') || 'ok'
    "#, "test").unwrap();
  assert_eq!(result, "ok");
}

#[test]
fn live_collections_form_controls_and_custom_states() {
  checked_page(
    "<html><body><form id=f><input name=user id=u><input name=r type=radio value=1><input name=r type=radio value=2 checked><select name=s required><option value=''>a</select><x-f name=x></x-f></form><input form=f name=out><div id=d><p class='a b'></p>text</div></body></html>",
    r#"
        const $ = id => document.getElementById(id), [f, d, u] = [$('f'), $('d'), $('u')], make = tag => document.createElement(tag);
        const tags = d.getElementsByTagName('i'), classes = d.getElementsByClassName('a'), kids = d.children, nodes = d.childNodes;
        d.append(make('i')); d.insertBefore(make('b'), d.firstChild);
        check('insert', () => tags.length === 1 && tags === d.getElementsByTagName('i') && [...kids].map(kid => kid.localName).join() === 'b,p,i' && nodes[2].data === 'text');
        d.lastChild.className = 'a'; check('class', () => classes.length === 2 && classes[1] === tags[0]);
        d.replaceChildren('x', make('u')); check('replace', () => !tags.length && !classes.length && kids.length === 1 && nodes.length === 2);
        d.innerHTML = '<i></i><i></i>y'; check('html', () => tags.length === 2 && kids[1] === tags[1] && nodes[2].data === 'y' && Array.from(tags).length === 2 && '1' in tags && !('2' in tags));
        const fragment = document.createDocumentFragment(), held = fragment.childNodes; fragment.append(make('s'), 'z'); d.append(fragment);
        check('fragment', () => !held.length && kids[2].localName === 's' && nodes.length === 5);
        const elements = f.elements;
        check('elements', () => elements === f.elements && elements.user === u && elements.u === u && elements.r.value === '2' && elements.out.form === f && f.length === elements.length);
        const late = make('input'); late.name = 'title'; f.append(late);
        check('late', () => elements.title === late && Object.hasOwn(elements, 'title') && !Object.hasOwn(elements, 'nope')); late.remove(); check('gone', () => elements.title === undefined);
        const named = make('form'); named.name = 'find'; named.id = 'ff'; document.body.append(named);
        check('form names', () => document.forms.namedItem('ff') === named && document.forms.find === named && document.forms.namedItem('find') === named); named.remove();
        check('radio list', () => { const radios = elements.r; radios.value = '1'; return radios.value === '1' && radios.length === 2; });
        const items = d.getElementsByTagName('i'), marked = d.getElementsByClassName('m');
        check('loops', () => { for (let i = 0; i < items.length; i++) { items[i].id = 'i' + i; items[i].classList.add('m'); items[i].append(make('b')); } return items.length === 2 && marked.length === 2; });
        check('nested', () => { const box = make('div'); box.append(make('i')); const deep = box.getElementsByTagName('i'); d.append(box); const before = items.length; box.firstChild.remove(); return before === 3 && items.length === 2 && !deep.length; });
        check('required select', () => f.matches(':invalid') && elements.s.matches(':invalid'));
        elements.s.innerHTML = '<option>b'; check('new options', () => !f.matches(':invalid'));
        elements.s.firstChild.firstChild.data = ''; check('option text', () => elements.s.matches(':invalid'));
        elements.s.append(new Option('c', 'c')); elements.s.value = 'c';
        const log = [];
        customElements.define('x-f', class extends HTMLElement {
            static formAssociated = true;
            constructor() { super(); this.i = this.attachInternals(); }
            formAssociatedCallback(form) { log.push(form ? 'in' : 'out'); }
            formDisabledCallback(off) { log.push(off); }
            formResetCallback() { log.push('reset'); }
        });
        const x = f.querySelector('x-f');
        x.i.setValidity({ customError: true }, 'm'); check('custom invalid', () => f.matches(':invalid') && x.matches(':invalid') && elements.x === x);
        x.i.setValidity({}); x.i.states.add('on'); check('states', () => x.matches(':state(on)') && !f.matches(':invalid'));
        x.setAttribute('disabled', ''); check('disabled', () => x.matches(':disabled'));
        f.reset(); x.remove(); check('callbacks', () => log.join() === 'in,true,reset,out');
        f.addEventListener('submit', event => event.preventDefault()); u.required = true; check('user', () => !u.matches(':user-invalid'));
        f.requestSubmit(); check('submitted', () => u.matches(':user-invalid')); f.reset(); check('reset', () => !u.matches(':user-invalid'));
        "#,
  );
}

#[test]
fn document_named_access_like_chrome() {
  checked_page(
    "<html><body><form name=f></form><img name=pic id=picid><img id=bare><embed name=e><object id=o></object><iframe name=fr></iframe><div name=d></div><a name=a></a><img name=title><form name=two></form><form name=two></form><img name=nodeType><template><form name=t></form></template><div id=box></div></body></html>",
    r#"
        const $ = id => document.getElementById(id), box = $('box'), make = (tag, name) => { const element = document.createElement(tag); element.setAttribute('name', name); return element; };
        const q = selector => document.querySelector(selector);
        check('tags', () => document.f === q('form') && document.pic === q('img') && document.picid === q('img') && document.e === q('embed') && document.o === q('object') && document.fr === q('iframe'));
        check('not exposed', () => document.bare === undefined && !('d' in document) && !('a' in document) && !('t' in document));
        check('builtins hidden', () => document.title === q('img[name=title]') && typeof document.body === 'object');
        check('internal fields', () => document.nodeType === 9);
        const two = document.two;
        check('collection', () => two instanceof HTMLCollection && two.length === 2 && two === document.two && two[0] === document.forms[1]);
        box.append(document.forms[2]); check('tree order', () => two[1] === box.firstChild);
        box.firstChild.remove(); check('one left', () => document.two === document.forms[1] && two.length === 1);
        check('own', () => Object.hasOwn(document, 'f') && Object.keys(document).includes('pic') && Object.getOwnPropertyNames(document).indexOf('picid') < Object.getOwnPropertyNames(document).indexOf('pic'));
        document.late = 1; const late = make('form', 'late'); box.append(late);
        check('expando', () => document.late === late); late.remove(); check('removed', () => !('late' in document) && document.late === undefined);
        const img = q('img[name=pic]'); img.removeAttribute('name'); check('img id needs a name', () => document.pic === undefined && document.picid === undefined);
        img.name = 'pic2'; check('renamed', () => document.pic2 === img && document.picid === img);
        box.innerHTML = '<p><object name=deep></object></p>'; check('html', () => document.deep === box.querySelector('object'));
        box.textContent = ''; check('text', () => document.deep === undefined);
        const shadow = box.attachShadow({ mode: 'open' }), inner = make('form', 'inner'); shadow.append(inner); check('shadow', () => document.inner === undefined);
        const fragment = document.createDocumentFragment(); fragment.append(make('img', 'frag')); check('fragment', () => document.frag === undefined);
        document.body.append(fragment, q('form').cloneNode()); check('inserted', () => document.frag instanceof HTMLImageElement && document.f instanceof HTMLCollection);
        check('delete', () => delete document.e && document.e === undefined);
        document.fr = 5; check('write', () => document.fr === 5);
        "#,
  );
}

#[test]
fn window_named_access_like_chrome() {
  checked_page(
    "<html><body><div id=foo></div><div id=toString></div><img name=pic><form name=fm></form><embed name=em><object name=ob></object><a name=an></a><div name=dn></div><p id=two></p><p id=two></p><div id=z></div><div id=v></div><div id=asg></div><template><div id=inside></div></template><div id=box></div></body></html>",
    r#"
        const q = selector => document.querySelector(selector), global = (0, eval);
        check('id', () => window.foo === q('#foo') && global('foo') === q('#foo') && 'foo' in window && !window.hasOwnProperty('foo') && Object.getOwnPropertyDescriptor(window, 'foo') === undefined);
        check('lowest', () => window.toString === Object.prototype.toString && typeof hasOwnProperty === 'function' && typeof missingGlobal === 'undefined' && !('missingGlobal' in window));
        check('names', () => pic === q('img') && fm === q('form') && em === q('embed') && ob === q('object') && !('an' in window) && !('dn' in window) && !('inside' in window));
        const two = window.two;
        check('collection', () => two instanceof HTMLCollection && two.length === 2 && two[0] === q('#two'));
        box.append(Object.assign(document.createElement('p'), { id: 'two' })); check('live', () => two.length === 3);
        check('descriptor', () => { let at = window; while (at && !Object.getOwnPropertyDescriptor(at, 'foo')) at = Object.getPrototypeOf(at); const d = at && Object.getOwnPropertyDescriptor(at, 'foo'); return d.value === q('#foo') && d.writable && !d.enumerable && d.configurable; });
        window.z = 5; check('own wins', () => z === 5 && delete window.z && z === q('#z'));
        global('var v;'); check('var', () => v === undefined && window.hasOwnProperty('v'));
        global('asg = 1'); check('assign', () => asg === 1 && window.hasOwnProperty('asg'));
        q('#foo').id = 'renamed'; check('id change', () => !('foo' in window) && renamed === q('#renamed'));
        const kept = q('#renamed'); kept.remove(); check('removed', () => window.renamed === undefined);
        const fragment = document.createDocumentFragment(); fragment.append(kept); check('fragment', () => window.renamed === undefined);
        box.append(fragment); check('back', () => window.renamed === kept);
        check('prototype', () => Object.getPrototypeOf(window) !== Object.prototype && !Reflect.setPrototypeOf(window, {}) && window instanceof Object);
        "#,
  );
}

#[test]
fn document_names_follow_the_tree_after_a_failed_batch() {
  let (host, engine) = checked_page(
    "<html><body><form id=f name=x></form><form id=g></form><form name=z></form><div id=d></div></body></html>",
    "check('start', () => document.x.id === 'f' && document.z instanceof HTMLFormElement && document.y === undefined)",
  );
  {
    let store = host.borrow().store.clone();
    let mut store = store.borrow_mut();
    let doc = &mut store.pages.get_mut(&1).unwrap().doc;
    let find = |id: &str| {
      doc
        .nodes
        .iter()
        .position(|node| node.attrs.get("id").map(String::as_str) == Some(id))
        .unwrap()
    };
    let (f, g) = (find("f"), find("g"));
    let body = doc.nodes[f].parent.unwrap();
    let node = doc.nodes.get_mut(body).unwrap();
    node.children.retain(|&kid| kid != f);
    doc.nodes.get_mut(f).unwrap().parent = None;
    doc.nodes.get_mut(g).unwrap().attrs.set("name", "y");
  }
  // Rust has no `f` in the body now, so the insert fails and the page reloads its tree.
  engine
    .eval("globalThis.f = document.getElementById('f'); document.body.insertBefore(document.createElement('p'), f); document.body.offsetWidth", "test")
    .unwrap();
  assert_eq!(
    engine
      .eval(
        "const g = document.getElementById('g'), names = () => [document.x === f, document.y === g, document.z instanceof HTMLFormElement].join(); const after = names(); document.body.append(f); after + ' ' + names()",
        "test"
      )
      .unwrap(),
    "false,true,true true,true,true"
  );
}

#[test]
fn runtime_paths_ignore_document_names() {
  checked_page(
    "<html><head><style>#box{width:300px;height:50px}</style></head><body><div id=box contenteditable>one two</div><form id=f><label for=in id=lab>L</label><input id=in autofocus></form><input id=out form=f><select id=sel></select><table id=t></table><dialog id=dlg><button autofocus>x</button></dialog><button id=opener commandfor=dlg command=show-modal></button><img name=body><img name=head><img name=documentElement><img name=createElement><img name=createElementNS><img name=createTextNode><img name=createComment><img name=createDocumentFragment><img name=createRange><img name=createTreeWalker><img name=querySelector><img name=querySelectorAll><img name=getElementById><img name=title><img name=parentNode><img name=getRootNode><img name=host><img name=contains><img name=scrollingElement><img name=baseURI><img name=URL><img name=implementation><img name=activeElement><img name=fullscreenElement><img name=caretRangeFromPoint><img name=defaultView><img name=ownerDocument><img name=addEventListener><img name=dispatchEvent><img name=execCommand><img name=getSelection><img name=elementFromPoint><img name=fonts></body></html>",
    r#"
        const D = Document.prototype, own = (key, at = D) => Object.getOwnPropertyDescriptor(at, key) ?? own(key, Object.getPrototypeOf(at));
        const read = key => own(key).get.call(document), q = s => D.querySelector.call(document, s), $ = id => q('#' + id);
        const names = 'NAMELIST'.split(' ');
        check('page sees names', () => names.every(name => document[name] === q('img[name=' + name + ']')));
        const box = $('box');
        box.innerHTML = '<p>a<b>b</b></p>'; check('innerHTML', () => box.firstChild.localName === 'p');
        box.innerText = 'x\ny'; check('innerText', () => box.innerHTML === 'x<br>y');
        box.insertAdjacentText('beforeend', 'z'); box.append('w'); box.lastChild.splitText(0); check('text', () => box.textContent === 'xyzw');
        check('clone', () => box.cloneNode(true).innerHTML === box.innerHTML && q('form').cloneNode(true).elements.length === 1);
        check('labels', () => $('in').labels[0] === $('lab') && $('lab').control === $('in') && $('out').form === $('f'));
        $('sel').length = 2; check('options', () => $('sel').options.length === 2);
        $('t').insertRow().insertCell(); check('table', () => $('t').rows.length === 1 && $('t').tBodies.length === 1);
        let seen = 0; const listen = own('addEventListener').value; listen.call(document, 'ping', event => { seen = event.composedPath().length; });
        own('dispatchEvent').value.call($('in'), new Event('ping', { bubbles: true })); check('events', () => seen === 6);
        $('in').click(); $('in').focus(); check('focus', () => read('activeElement') === $('in') && $('in').matches(':focus'));
        $('opener').click(); check('dialog', () => $('dlg').open && $('dlg').matches(':modal') && read('activeElement') === $('dlg').firstChild);
        $('dlg').close(); check('dialog closed', () => !$('dlg').open);
        getSelection().selectAllChildren(box); check('selection', () => getSelection().toString() === box.innerText);
        box.focus(); own('execCommand').value.call(document, 'insertText', false, 'typed'); own('execCommand').value.call(document, 'insertParagraph');
        check('editing', () => box.textContent.startsWith('typed'));
        const range = new Range(); range.selectNodeContents(box); check('range', () => range.cloneContents().textContent === box.textContent && range.extractContents().childNodes.length > 0);
        box.textContent = 'text';
        check('style and layout', () => getComputedStyle(box).width === '300px' && box.getBoundingClientRect() instanceof DOMRect && own('elementFromPoint').value.call(document, 5, 5) !== null);
        box.scrollIntoView(); scrollTo(0, 0); check('scroll', () => read('scrollingElement').scrollTop === 0);
        check('title', () => { own('title').set.call(document, 'T'); return read('title') === 'T' && q('title').textContent === 'T'; });
        check('still named', () => names.every(name => document[name] === q('img[name=' + name + ']')));
        "#
      .replace("NAMELIST", "body head documentElement createElement createElementNS createTextNode createComment createDocumentFragment createRange createTreeWalker querySelector querySelectorAll getElementById title parentNode getRootNode host contains scrollingElement baseURI URL implementation activeElement fullscreenElement caretRangeFromPoint defaultView ownerDocument addEventListener dispatchEvent execCommand getSelection elementFromPoint fonts")
      .as_str(),
  );
}

#[test]
fn xml_documents_attribute_nodes_and_highlights() {
  checked_page(
    "<html><body><div id=d a=1>some text</div></body></html>",
    r#"
        const parse = (source, type = 'text/xml') => new DOMParser().parseFromString(source, type), write = node => new XMLSerializer().serializeToString(node), d = document.getElementById('d');
        const source = '<?xml version="1.0"?><!DOCTYPE N><?p q?><N xmlns:x="u" A="&lt;"><x:I x:k="1"/>a&amp;b<![CDATA[<c>]]><b_d/></N>';
        const doc = parse(source), root = doc.documentElement, item = root.firstChild;
        check('names', () => doc instanceof XMLDocument && root.tagName === 'N' && item.prefix === 'x' && item.localName === 'I' && item.namespaceURI === 'u' && item.getAttributeNS('u', 'k') === '1' && root.getAttribute('A') === '<');
        check('nodes', () => [...root.childNodes].map(node => node.nodeType).join() === '1,3,4,1' && doc.childNodes[1].nodeType === 7);
        check('write', () => write(doc) === source && write(parse('<a xmlns="u"><b xmlns=""/></a>')) === '<a xmlns="u"><b xmlns=""/></a>');
        for (const bad of ['', 'x', '<!DOCTYPE a><!DOCTYPE a><a/>', '<a xmlns:p="u" xmlns:q="u" p:b="1" q:b="2"/>', '<a xmlns:p=""/>', '<a:b:c/>', '<constructor:a/>', '<a>&constructor;</a>', '<a>\u0001</a>', '<a>'.repeat(6000), '<!DOCTYPE a [<!ENTITY e "' + 'x'.repeat(1000) + '">]><a>' + '&e;'.repeat(11000) + '</a>', '<a>', '<a></b>', '<a b=c/>', '<a b="1" b="2"/>', '<a>&nope;</a>', '<x:a/>', '<a/><b/>']) check('bad ' + bad, () => parse(bad).querySelector('parsererror'));
        check('svg', () => parse('<svg xmlns="http://www.w3.org/2000/svg"><linearGradient/></svg>', 'image/svg+xml').documentElement.firstChild instanceof SVGElement);
        check('xhtml', () => parse('<html xmlns="http://www.w3.org/1999/xhtml"><body><p/></body></html>', 'application/xhtml+xml').body.firstChild instanceof HTMLParagraphElement);
        check('namespaces', () => { const node = document.createElementNS('u', 'a'); node.setAttributeNS('v', 'q:z', '1'); return node.getAttributeNS('v', 'z') === '1' && node.getAttributeNode('q:z').namespaceURI === 'v' && write(node) === '<a xmlns="u" xmlns:q="v" q:z="1"/>' && item.lookupPrefix('u') === 'x' && doc.cloneNode(true).documentElement.tagName === 'N'; });
        const attr = d.getAttributeNode('a');
        check('attr', () => attr instanceof Node && attr.ownerElement === d && attr.parentNode === null && !attr.childNodes.length && attr.textContent === '1' && attr.getRootNode() === attr);
        check('attr child', () => { try { d.append(attr); } catch (error) { return error.name === 'HierarchyRequestError'; } });
        check('attr gone', () => { d.setAttribute('b', '2'); const gone = d.getAttributeNode('b'); d.removeAttribute('b'); return gone.ownerElement === null && gone.value === '2' && d.getAttributeNode('b') === null; });
        const range = new Range(); range.setStart(d.firstChild, 0); range.setEnd(d.firstChild, 4);
        const highlight = new Highlight(range); CSS.highlights.set('x', highlight);
        check('highlight', () => highlight.size === 1 && highlight.add(range) === highlight && CSS.highlights.get('x') === highlight);
        document.head.innerHTML = '<style>:root{--c:red}::highlight(x){color:var(--c)}div::highlight(x){background-color:blue}@media print{div::highlight(x){color:green}}</style>';
        check('style', () => { const style = getComputedStyle(d, '::highlight(x)'); return style.color === 'rgb(255, 0, 0)' && style.backgroundColor === 'rgb(0, 0, 255)'; });
        check('supports', () => CSS.supports('selector(::highlight(a))') && !CSS.supports('selector(::highlight())') && CSS.supports('at-rule(@scope)') && !CSS.supports('at-rule(@nope)'));
        "#,
  );
}

#[test]
fn form_states_restyle_with_the_order_of_the_tree() {
  checked_page(
    "<html><head><style>:default{left:1px}form:invalid{left:2px}:indeterminate{left:3px}</style></head><body><form id=f><button id=a type=button></button><input id=b type=submit></form><button id=x form=f></button><form id=p></form><form id=q></form><input id=o required form=w><form id=g><input type=radio name=r id=r1><input type=radio name=r id=r2></form><input type=radio name=r id=r3 form=g></body></html>",
    r#"
        const $ = id => document.getElementById(id), [f, a, b, x, p, q, g, r1, r2, r3] = ['f', 'a', 'b', 'x', 'p', 'q', 'g', 'r1', 'r2', 'r3'].map($);
        const all = [f, a, b, x, p, q, g, r1, r2, r3], is = (node, value) => getComputedStyle(node).left === value;
        const right = () => all.every(node => !node.isConnected || is(node, node.matches(':default') ? '1px' : node.matches('form:invalid') ? '2px' : node.matches(':indeterminate') ? '3px' : 'auto'));
        const step = (name, change, expected) => check(name, () => { change(); return right() && expected(); });
        step('start', () => {}, () => is(b, '1px') && is(x, 'auto') && is(r3, '3px'));
        step('before', () => f.before(x), () => is(x, '1px') && is(b, 'auto'));
        step('after', () => f.after(x), () => is(b, '1px') && is(x, 'auto'));
        step('into', () => { const box = document.createElement('div'); f.before(box); box.append(x); }, () => is(x, '1px'));
        step('removed', () => x.parentNode.remove(), () => is(b, '1px'));
        step('type', () => { a.type = 'submit'; }, () => is(a, '1px') && is(b, 'auto'));
        step('same id', () => { p.id = q.id = 'w'; }, () => is(p, '2px') && is(q, 'auto'));
        step('swap', () => q.after(p), () => is(q, '2px') && is(p, 'auto'));
        step('swap back', () => p.after(q), () => is(p, '2px') && is(q, 'auto'));
        step('other id', () => { p.id = 'v'; }, () => is(q, '2px') && is(p, 'auto'));
        step('first gone', () => { p.id = 'w'; p.remove(); }, () => is(q, '2px'));
        step('checked', () => { r3.checked = true; }, () => is(r1, 'auto') && is(r2, 'auto'));
        step('out of group', () => r3.removeAttribute('form'), () => is(r1, '3px') && is(r3, 'auto'));
        step('in group', () => r3.setAttribute('form', 'g'), () => is(r1, 'auto'));
        step('new form id', () => { g.id = 'h'; }, () => is(r1, '3px'));
        step('wrapped', () => { const inner = document.createElement('div'); g.append(inner); inner.append(r3); r3.removeAttribute('form'); }, () => is(r1, 'auto'));
        step('moved out', () => document.body.append(r3.parentNode), () => is(r1, '3px'));
        step('left', () => { r1.checked = true; r1.remove(); }, () => is(r2, '3px'));
        step('back', () => g.append(r1), () => is(r2, 'auto'));
        const box = document.createElement('div'); document.body.append(box);
        step('template', () => { r1.checked = false; p.id = q.id = g.id = 't'; box.innerHTML = '<template><input form=t required><form id=t></form><input type=radio name=r checked form=t></template>'; q.id = 'other'; g.id = 'h'; g.before(p); r2.name = r1.name = 'r'; }, () => is(p, 'auto') && is(r2, '3px'));
        step('shared id', () => { box.innerHTML = '<template><form id=u></form></template>'; p.id = 'u'; box.append(Object.assign(document.createElement('input'), { required: true })); box.lastChild.setAttribute('form', 'u'); }, () => is(p, '2px'));
        step('read', () => box.firstChild.content, () => is(p, '2px'));
        step('into template', () => box.firstChild.append(box.lastChild), () => is(p, 'auto'));
        "#,
  );
}

#[test]
fn window_has_its_secure_context_name_and_no_op_methods() {
  checked_page(
    "<body></body>",
    r#"
      check('secure', () => isSecureContext === true && window.isSecureContext && typeof crypto.randomUUID() === 'string' && typeof crypto.subtle.digest === 'function');
      check('origin', () => origin === location.origin);
      check('name', () => { name = 5; return name === '5' && window.name === '5'; });
      check('closed and opener', () => closed === false && opener === null);
      check('no-op methods', () => ['focus', 'blur', 'print', 'stop', 'close'].every(key => typeof window[key] === 'function' && window[key].name === key) && focus() === undefined && blur() === undefined && print() === undefined && stop() === undefined);
    "#,
  );
}

#[test]
fn details_with_a_name_make_an_exclusive_group() {
  checked_page(
    "<body><details name=g id=a open></details><details name=g id=b open></details><details name=g id=c></details><details id=d open></details></body>",
    r#"
      const $ = id => document.getElementById(id), opened = () => [...document.querySelectorAll('details')].filter(d => d.open).map(d => d.id).join();
      check('parse keeps the first open', () => opened() === 'a,d');
      $('c').open = true;
      check('open closes the others', () => opened() === 'c,d');
      const e = document.createElement('details'); e.name = 'g'; e.open = true; e.id = 'e';
      document.body.append(e);
      check('insert closes the new one', () => opened() === 'c,d' && !e.open);
      const wrap = document.createElement('div'); wrap.innerHTML = '<details name=g id=f open></details>';
      document.body.append(wrap);
      check('insert of a subtree', () => opened() === 'c,d');
      $('d').name = 'g';
      check('name change closes the element', () => opened() === 'c');
      const host = document.createElement('div'); document.body.append(host);
      host.attachShadow({ mode: 'open' }).innerHTML = '<details name=g open></details>';
      check('other trees are other groups', () => host.shadowRoot.firstChild.open && $('c').open);
      $('a').open = true; $('a').name = '';
      $('c').open = true;
      check('an empty name is no group', () => opened() === 'a,c');
      const copy = wrap.cloneNode(true); copy.firstChild.open = true; copy.firstChild.id = 'g'; document.body.append(copy);
      check('insert of a clone', () => opened() === 'a,c' && !copy.firstChild.open);
      const moved = document.createElement('div'); moved.innerHTML = '<p><details name=g id=i open></details></p>'; $('a').remove(); document.body.append(moved);
      check('insert of a moved subtree', () => opened() === 'c' && !moved.querySelector('details').open);
    "#,
  );
}

#[test]
fn names_namespaces_and_xml_documents_follow_the_standard() {
  let (_, engine) = hidden_page("<html><body><svg><use xlink:href='#a'/></svg></body></html>");
  engine.eval(r#"
      const fails = [];
      const check = (name, fn) => { try { if (!fn()) fails.push(name); } catch (e) { fails.push(name + ': ' + e.message); } };
      const throws = (name, error, fn) => { try { fn(); fails.push(name); } catch (e) { if (e.name !== error) fails.push(name + ': ' + e.name); } };
      const xml = new Document();
      check('new Document is XML', () => xml.contentType === 'application/xml' && xml.createCDATASection('x').nodeType === 4);
      throws('no CDATA in HTML', 'NotSupportedError', () => document.createCDATASection('x'));
      check('valid names', () => document.createElement('aéb').localName === 'aéb' && document.createElementNS('urn:x', '=:x').prefix === '=');
      throws('invalid name', 'InvalidCharacterError', () => document.createElement('5x'));
      throws('xmlns namespace', 'NamespaceError', () => document.createElementNS('urn:x', 'xmlns:x'));
      check('doctype names', () => document.implementation.createDocumentType('a:b:c', '', '').name === 'a:b:c');
      throws('PI target', 'InvalidCharacterError', () => document.createProcessingInstruction('0x', ''));
      const el = document.createElement('div');
      el.setAttributeNS('urn:x', 'p:Name', '1');
      check('namespaced attribute', () => el.getAttributeNS('urn:x', 'Name') === '1' && el.getAttribute('p:name') === null && el.getAttributeNodeNS('urn:x', 'Name').prefix === 'p' && el.attributes[0].namespaceURI === 'urn:x');
      check('null namespace keeps the colon', () => { el.setAttribute('a:b', '2'); const a = el.getAttributeNode('a:b'); return a.prefix === null && a.localName === 'a:b' && el.getAttributeNS(null, 'a:b') === '2'; });
      el.removeAttributeNS('urn:x', 'Name');
      check('removeAttributeNS', () => !el.hasAttribute('p:Name'));
      const xhtml = document.createElementNS('http://www.w3.org/1999/xhtml', 'A');
      check('createElementNS keeps the case', () => xhtml.localName === 'A' && xhtml.tagName === 'A');
      document.body.append(xhtml, document.createElementNS('http://www.w3.org/2000/svg', 'Abc'));
      check('getElementsByTagName in HTML', () => document.getElementsByTagName('Abc').length === 1 && document.getElementsByTagName('abc').length === 0 && document.getElementsByTagName('A').length === 0);
      check('parsed xlink', () => document.querySelector('use').getAttributeNodeNS('http://www.w3.org/1999/xlink', 'href').prefix === 'xlink');
      check('clone keeps the document', () => xml.createElement('x').cloneNode().ownerDocument === xml);
      check('toggle with force writes nothing', () => { const d = document.createElement('div'); d.className = 'a  b'; d.classList.toggle('a', true); return d.className === 'a  b'; });
      throws('two document elements', 'HierarchyRequestError', () => document.insertBefore(document.createElement('x'), null));
      throws('doctype after the element', 'HierarchyRequestError', () => document.appendChild(document.implementation.createDocumentType('html', '', '')));
      throws('uninitialized event', 'InvalidStateError', () => document.dispatchEvent(document.createEvent('Event')));
      if (fails.length) throw Error(fails.join('\n'));
    "#, "test").unwrap();
}

#[test]
fn dataset_is_a_dom_string_map_like_chrome() {
  checked_page(
    "<html><body><div id=d data-foo-bar=1 data--x=2></div></body></html>",
    r#"
        const d = document.getElementById('d'), set = d.dataset;
        check('type', () => set instanceof DOMStringMap && 'toString' in set && set.fooBar === '1' && !('foo-bar' in set) && set['foo-bar'] === undefined);
        check('keys', () => Object.keys(set).join() === 'fooBar,X' && Object.getOwnPropertyDescriptor(set, 'X').writable);
        delete set['-x'];
        check('delete only takes listed names', () => d.hasAttribute('data--x'));
        set.newName = 3; d.setAttributeNS('urn:x', 'data-ns', 4);
        check('set and namespaces', () => d.getAttribute('data-new-name') === '3' && !('ns' in set));
        check('other namespaces', () => document.createElementNS('urn:x', 'x').dataset === undefined && document.createElementNS('http://www.w3.org/2000/svg', 'g').dataset instanceof DOMStringMap);
        "#,
  );
}

#[test]
fn replace_child_with_itself_removes_and_inserts_it_like_chrome() {
  checked_page(
    "<html><body><div id=d><p>a</p><p>b</p></div></body></html>",
    r#"
        const d = document.getElementById('d'), p = d.firstChild, range = new Range(), records = [];
        range.setStart(d, 1);
        const observer = new MutationObserver(list => records.push(...list));
        observer.observe(d, { childList: true });
        check('returns the node', () => d.replaceChild(p, p) === p && d.firstChild === p);
        check('range', () => range.startContainer === d && range.startOffset === 0);
        check('records', () => observer.takeRecords().map(r => r.addedNodes.length + ':' + r.removedNodes.length).join() === '0:1,1:0');
        "#,
  );
}

#[test]
fn dom_core_edges_like_chrome() {
  checked_page(
    "<html><body><section id=s></section><section id=t><button id=b>x</button></section></body></html>",
    r#"
        check('text with two arguments', () => new Text('a', 'b').data === 'a' && new Comment('c', 'd').data === 'c');
        check('implementation', () => document.implementation instanceof DOMImplementation && document.implementation === document.implementation);
        let error = '';
        try { new DOMImplementation(); } catch (e) { error = e.name; }
        check('no constructor', () => error === 'TypeError');
        const xml = document.implementation.createDocument(null, null);
        check('createDocument without a root', () => xml.childNodes.length === 0 && document.implementation.createDocument(null, undefined).documentElement.localName === 'undefined');
        const html = document.implementation.createHTMLDocument('');
        check('empty title', () => html.title === '' && html.querySelector('title').childNodes.length === 1 && html.URL === 'about:blank' && html.baseURI === 'about:blank');
        check('parsed documents have the page URL', () => new DOMParser().parseFromString('', 'text/html').URL === location.href);
        error = '';
        try { xml.append(xml.createElement('x'), xml.createElement('y')); } catch (e) { error = e.name; }
        check('nodes check before they insert', () => error === 'HierarchyRequestError' && xml.childNodes.length === 0);
        const a = document.createElement('x'), b = document.createElement('x');
        a.setAttributeNS('urn:a', 'p:n', '1');
        b.setAttributeNS('urn:a', 'q:n', '1');
        check('attribute prefixes do not count', () => a.isEqualNode(b));
        check('processing instruction targets count', () => !xml.createProcessingInstruction('a', 'x').isEqualNode(xml.createProcessingInstruction('b', 'x')));
        check('prefixed HTML clone', () => document.createElementNS('http://www.w3.org/1999/xhtml', 'p:div').cloneNode().tagName === 'P:DIV');
        check('NodeFilter constants', () => NodeFilter.SHOW_ENTITY_REFERENCE === 16 && NodeFilter.SHOW_NOTATION === 2048);
        check('item converts its index', () => document.body.children.item('x') === document.body.children[0]);
        const attr = document.createAttribute('a'), range = new Range();
        range.selectNodeContents(attr);
        check('attribute range', () => range.commonAncestorContainer === attr && range.toString() === '');
        check('selector escapes', () => { const s = document.createElement('span'); s.id = 'eof\ufffd'; const t = document.createElement('span'); t.id = 'spaces'; document.body.append(s, t); return document.querySelector('#eof\\') === s && document.querySelector('#spac\\65\r\ns') === t; });
        const doc = new DOMParser().parseFromString('<plist><dict><key>a</key></dict></plist>', 'application/xml');
        check(':root in XML', () => doc.querySelector(':root > dict') !== null);
        const shadow = document.getElementById('s').attachShadow({ mode: 'open' });
        shadow.innerHTML = '<article></article>';
        check(':host in a shadow root', () => shadow.querySelector(':host > article') === shadow.firstChild);
        check('DOMException codes', () => DOMException.QUOTA_EXCEEDED_ERR === 22 && new DOMException('', 'HierarchyRequestError').HIERARCHY_REQUEST_ERR === 3);
        check('createElement keeps the colon in XML', () => { const e = xml.createElement('a:b'); return e.localName === 'a:b' && e.prefix === null; });
        error = '';
        try { document.body.matches(); } catch (e) { error = e.name; }
        check('matches() needs a selector', () => error === 'TypeError');
        const p = document.createElement('p'), text = p.appendChild(document.createTextNode('abc')), into = new Range();
        into.setStart(text, 1);
        error = '';
        try { into.insertNode(p); } catch (e) { error = e.name; }
        check('insertNode checks before it splits', () => error === 'HierarchyRequestError' && p.childNodes.length === 1);
        const cdata = xml.createCDATASection('xyz'), root = xml.appendChild(xml.createElement('r'));
        root.append(cdata);
        const part = xml.createRange();
        part.setStart(cdata, 1);
        part.setEnd(cdata, 2);
        check('cloneContents keeps CDATA', () => { const f = part.cloneContents(); return f.firstChild.nodeType === 4 && f.ownerDocument === xml; });
        const button = document.getElementById('b');
        button.focus();
        document.getElementById('s').moveBefore(button, null);
        check('move keeps :focus-within current', () => [...document.querySelectorAll(':focus-within')].map(e => e.id || e.localName).join() === 'html,body,s,b');
        const tree = document.createElement('div'), mid = tree.appendChild(document.createElement('div')), leaf = mid.appendChild(document.createElement('div'));
        const observer = new MutationObserver(() => {});
        observer.observe(tree, { childList: true, subtree: true });
        observer.observe(mid, { attributes: true, subtree: true });
        leaf.remove();
        observer.observe(mid, { attributes: true, subtree: true });
        leaf.append('x');
        leaf.setAttribute('data-x', '');
        check('observe() drops only the transient observers of its target', () => observer.takeRecords().map(r => r.type).join() === 'childList,childList');
        const template = document.createElement('template'), content = template.content, inner = content.appendChild(document.createElement('template'));
        check('template contents have an inert document', () => content.ownerDocument !== document && content.ownerDocument.defaultView === null && inner.content.ownerDocument === content.ownerDocument && content.cloneNode(true).ownerDocument === content.ownerDocument);
        check('adopted template contents', () => document.adoptNode(content) === content && content.ownerDocument === document);
        check('shadow roots belong to the document of the host', () => xml.createElementNS('http://www.w3.org/1999/xhtml', 'div').attachShadow({ mode: 'open' }).ownerDocument === xml);
        "#,
  );
}

#[test]
fn parsed_nodes_keep_their_text_and_attributes() {
  let (_, engine) = css_page("<body title='Ä😀'><p>é</p><style>p{color:red}</style></body>");
  engine.eval(r#"
    const same = (got, want) => { if (got !== want) throw Error(JSON.stringify(got) + ' is not ' + JSON.stringify(want)); };
    same(document.body.title + document.querySelector('p').textContent + document.querySelector('style').textContent, 'Ä😀ép{color:red}');
    const box = document.createElement('div');
    box.innerHTML = '<a href="ü" title="">日本<b data-x="😀1" data-y="2">😀</b>tail</a><!--ö--><i></i><script>"ß"<\/script><a title="z" href="ü">end</a>';
    const nodes = [], walk = node => { for (const kid of node.childNodes) { nodes.push([kid.nodeName, kid.nodeValue ?? '', ...[...kid.attributes ?? []].map(({ name, value }) => name + '=' + value)].join()); walk(kid); } };
    walk(box);
    same(nodes.join('|'), 'A,,href=ü,title=|#text,日本|B,,data-x=😀1,data-y=2|#text,😀|#text,tail|#comment,ö|I,|SCRIPT,|#text,"ß"|A,,title=z,href=ü|#text,end');
    box.innerHTML = '';
    same(box.childNodes.length, 0);
    box.innerHTML = 'only';
    same(box.firstChild.data, 'only');
  "#, "test").unwrap();
}

#[test]
fn a_failed_constructor_gives_an_unknown_element() {
  checked_page(
    "<html><body><div id='box'></div></body></html>",
    r#"
        const errors = [], log = [];
        addEventListener('error', event => { errors.push(event.error.message); event.preventDefault(); });
        customElements.define('x-fail', class extends HTMLElement { constructor() { super(); throw new Error('one'); } connectedCallback() { log.push('connected'); } });
        customElements.define('x-button', class extends HTMLButtonElement { constructor() { super(); throw new Error('two'); } }, { extends: 'button' });
        const made = document.createElement('x-fail');
        check('the error is reported', () => errors.join() === 'one');
        check('the element is unknown', () => Object.getPrototypeOf(made) === HTMLUnknownElement.prototype && made.localName === 'x-fail' && made.tagName === 'X-FAIL');
        document.getElementById('box').append(made);
        check('it does not upgrade later', () => made.isConnected && errors.length === 1 && !log.length);
        const button = document.createElement('button', { is: 'x-button' });
        check('a built-in keeps its type', () => errors.join() === 'one,two' && Object.getPrototypeOf(button) === HTMLButtonElement.prototype);
        check('other elements still work', () => document.createElement('p') instanceof HTMLParagraphElement);
        "#,
  );
}

#[test]
fn an_option_from_html_keeps_the_shown_option() {
  checked_page(
    "<html><body><select id='a'><option>A</option></select><select id='b'><optgroup><option>B</option></optgroup></select></body></html>",
    r#"
        const [a, b] = ['a', 'b'].map(id => document.getElementById(id));
        a.insertAdjacentHTML('afterbegin', '<option>Choose</option>');
        check('select ' + a.value, () => a.value === 'A' && a.selectedIndex === 1);
        b.firstChild.insertAdjacentHTML('afterbegin', '<option>Choose</option>');
        check('optgroup ' + b.value, () => b.value === 'B' && b.selectedIndex === 1);
        "#,
  );
}

#[test]
fn writes_of_one_batch_give_the_last_value_and_every_record() {
  let (host, engine) = checked_page(
    "<html><body><div id='box'></div></body></html>",
    r#"
        const box = document.getElementById('box'), text = document.createTextNode(''), observer = new MutationObserver(() => {});
        observer.observe(box, { attributes: true, characterData: true, subtree: true });
        box.append(text);
        for (let i = 0; i < 50; i++) box.style.setProperty('--v' + i, i);
        const copy = box.cloneNode(true); copy.id = 'copy';
        box.style.setProperty('--v0', 'last'); box.style.color = 'red'; box.style.color = '';
        for (const part of ['a', '\u{1f600}', 'b']) text.appendData(part);
        const twin = text.cloneNode(); twin.id = 'twin'; text.data = 'c'; text.appendData('d');
        document.body.append(copy, twin);
        check('each write makes a record', () => observer.takeRecords().length === 58);
        check('the copy keeps the older style', () => getComputedStyle(copy).getPropertyValue('--v0') === '0' && getComputedStyle(copy).getPropertyValue('--v49') === '49');
        check('the element has the last style', () => getComputedStyle(box).getPropertyValue('--v0') === 'last' && box.getAttribute('style').startsWith('--v0: last; --v1: 1; ') && box.getAttribute('style').endsWith('--v49: 49;'));
        "#,
  );
  engine.tick().unwrap();
  let store = host.borrow().store.clone();
  let store = store.borrow();
  let nodes = &store.pages[&1].doc.nodes;
  let texts: Vec<&str> = nodes
    .iter()
    .filter(|node| node.tag == "#text" && !node.text.is_empty())
    .map(|node| node.text.as_str())
    .collect();
  assert_eq!(texts, ["cd", "a\u{1f600}b"]);
}
