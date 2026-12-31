use super::*;

#[test]
fn scroll_events_coalesce_and_synchronize_native_and_script_scrolling() {
  let (host, engine) = css_page(
    "<html><body><main><div id='left' style='overflow:auto'></div><div id='right' style='overflow:auto'></div></main></body></html>",
  );
  engine.eval(r#"
        const left = document.getElementById('left'), right = document.getElementById('right');
        const received = [];
        document.querySelector('main').addEventListener('scroll', () => received.push('bubble'));
        document.querySelector('main').addEventListener('scroll', e => received.push(['capture',e.target.id]), true);
        left.addEventListener('scroll', e => {
            if (e.bubbles || e.cancelable || e.composed || e.target !== left) throw Error('Wrong scroll event');
            received.push(['left',left.scrollLeft,left.scrollTop]);
            right.scrollTo({left:left.scrollLeft,top:left.scrollTop});
        });
        right.addEventListener('scroll', () => received.push(['right',right.scrollLeft,right.scrollTop]));
        left.scrollTo(10,5); left.scrollTo(30,15);
        if(received.length) throw Error('Synchronous scroll event');
        __omappLayout();
        if(JSON.stringify(received)!=='[["capture","left"],["left",30,15]]') throw Error(JSON.stringify(received));
        __omappLayout();
        if(JSON.stringify(received.slice(2))!=='[["capture","right"],["right",30,15]]') throw Error(JSON.stringify(received));
        received.length=0;
        left.scrollTo(30,15); __omappLayout(); __omappLayout();
        if(received.length) throw Error('Unchanged scroll dispatched an event');
    "#, "test").unwrap();
  let id: usize = engine.eval("left._id", "test").unwrap().parse().unwrap();
  host.borrow().store.borrow().pages[&1].state.geometry.scroll[&id]
    .set_offset(renderer::point(renderer::px(-60.), renderer::px(-25.)));
  engine.eval(r#"
        __omappLayout(); __omappLayout();
        if(JSON.stringify(received)!=='[["capture","left"],["left",60,25],["capture","right"],["right",60,25]]') throw Error(JSON.stringify(received));
        received.length=0;
        const root=document.body.attachShadow({mode:'open'}), inner=document.createElement('div');
        inner.style.overflow='auto';
        root.append(inner);
        document.addEventListener('scroll',()=>received.push('outside'),true);
        root.addEventListener('scroll',()=>received.push('shadow'),true);
        inner.scrollLeft=8; __omappLayout();
        if(JSON.stringify(received)!=='["shadow"]') throw Error('Scroll escaped shadow root');
    "#, "test").unwrap();
}

#[test]
fn event_time_stamps_use_the_clock_of_performance_now() {
  let (_host, engine) = css_page("<html><body></body></html>");
  engine
    .eval(
      r#"
        for (let i = 0; i < 20; i++) {
          const before = performance.now(), event = new Event('x'), after = performance.now();
          if (!(event.timeStamp >= before && event.timeStamp <= after)) throw Error(`${before} ${event.timeStamp} ${after}`);
        }
    "#,
      "test",
    )
    .unwrap();
}

#[test]
fn event_methods_and_character_data_check_their_arguments_like_webidl() {
  let (.., result) = offscreen_page(
    r#"
        const read = [], options = { get capture() { read.push('capture'); return 2.3; }, get passive() { read.push('passive'); return false; } };
        new EventTarget().addEventListener('x', null, options);
        document.addEventListener('x', null, options);
        same(read, ['capture', 'passive', 'capture', 'passive'], 'options are read for a null listener');
        await rejected(() => new EventTarget().addEventListener('x', null, { signal: null }), 'TypeError');
        let phase = 0;
        document.body.addEventListener('x', e => phase = e.eventPhase, 2.3);
        document.documentElement.dispatchEvent(new Event('x'));
        document.body.dispatchEvent(new Event('x'));
        same(phase, 2, 'a number option is the capture flag');
        await rejected(() => new Event('x').initEvent(), 'TypeError');
        await rejected(() => new CustomEvent('x').initCustomEvent(), 'TypeError');
        await rejected(() => new UIEvent('x', { view: {} }), 'TypeError');
        const custom = new CustomEvent('x', { detail: 1 });
        document.body.addEventListener('y', () => {}, { once: true });
        custom.initCustomEvent('y', false, false, 1);
        document.body.addEventListener('y', e => { e.initCustomEvent('z', false, false, 2); e.initUIEvent?.('z'); }, { once: true });
        document.body.dispatchEvent(custom);
        same([custom.type, custom.detail], ['y', 1], 'init methods do nothing in a dispatch');
        same([Node.ENTITY_REFERENCE_NODE, Node.ENTITY_NODE, document.NOTATION_NODE], [5, 6, 12], 'old node type constants');
        const text = document.createTextNode('a');
        text.data = undefined;
        same(text.data, 'undefined', 'data takes undefined as a string');
        text.data = null;
        same(text.data, '', 'data takes null as empty');
        for (const call of [() => text.appendData(), () => text.substringData(0), () => text.insertData(0), () => text.deleteData(0), () => text.replaceData(0, 0)])
          await rejected(call, 'TypeError');
        same(['event' in globalThis, Object.hasOwn(globalThis, 'event'), globalThis.event], [true, true, undefined], 'window.event');
        const host = document.createElement('div'), root = host.attachShadow({ mode: 'open' }), inner = document.createElement('p'), seen = [];
        root.append(inner); document.body.append(host);
        inner.addEventListener('x', () => seen.push(globalThis.event));
        host.addEventListener('x', e => seen.push(globalThis.event === e));
        inner.dispatchEvent(new Event('x', { bubbles: true, composed: true }));
        same(seen, [null, true], 'window.event is undefined in shadow trees');
        "#,
  );
  assert_eq!(result, "ok");
}

// The texts come from Chrome 156 (Electron 45) in English.
#[test]
fn validation_messages_are_the_texts_of_chrome() {
  checked_page(
    "<html><body><form id=f></form></body></html>",
    r#"
        document.getElementById('f').innerHTML = `<input id=rtext required><input id=rcheck type=checkbox required><input id=rradio type=radio name=g required>
          <select id=rselect required><option value="">-</option></select><input id=rfile type=file required><input id=rfiles type=file multiple required>
          <input id=email1 type=email value="a"><input id=email2 type=email value="a@"><input id=email3 type=email value="@b"><input id=email4 type=email value="a@b@c">
          <input id=email5 type=email value="a@-b"><input id=email6 type=email value="a b@c"><input id=emailm type=email multiple value="a@b,c"><input id=emaile type=email multiple value="a@b,">
          <input id=dots type=email value="a@b..c"><input id=url type=url value="x"><input id=pattern pattern="[0-9]+" value="ab">
          <input id=min type=number min=5.5 value=3><input id=max type=number max=5 value=7><input id=step type=number step=2 value=3>
          <input id=step2 type=number step=0.5 min=0.2 value=1><input id=steponly type=number step=10 min=5 max=11 value=7>
          <input id=tmin type=time min="10:00" value="09:00"><input id=mmin type=month min="2020-02" value="2020-01"><input id=wstep type=week step=2 min="2020-W01" value="2020-W02">
          <input id=dmax type=date max="2020-01-02" value="2020-01-03"><input id=short minlength=5 value=abc>`;
        const $ = id => document.getElementById(id);
        $('short')._edited = true;
        const expected = {
          rtext: 'Please fill out this field.', rcheck: 'Please check this box if you want to proceed.', rradio: 'Please select one of these options.',
          rselect: 'Please select an item in the list.', rfile: 'Please select a file.', rfiles: 'Please select one or more files.',
          email1: "Please include an '@' in the email address. 'a' is missing an '@'.", email2: "Please enter a part following '@'. 'a@' is incomplete.",
          email3: "Please enter a part followed by '@'. '@b' is incomplete.", email4: "A part following '@' should not contain the symbol '@'.",
          email5: 'Please enter an email address.', email6: "A part followed by '@' should not contain the symbol ' '.",
          emailm: "Please include an '@' in the email address. 'c' is missing an '@'.", emaile: 'Please enter a non-empty email address.',
          dots: "'.' is used at a wrong position in 'b..c'.", url: 'Please enter a URL.', pattern: 'Please match the requested format.',
          min: 'Value must be greater than or equal to 5.5.', max: 'Value must be less than or equal to 5.', step: '',
          step2: 'Please enter a valid value. The two nearest valid values are 0.7 and 1.2.', steponly: 'Please enter a valid value. The nearest valid value is 5.',
          tmin: 'Value must be 10:00 or later.', mmin: 'Value must be February 2020 or later.',
          wstep: 'Please enter a valid value. The two nearest valid values are Week 01, 2020 and Week 03, 2020.',
          short: 'Please lengthen this text to 5 characters or more (you are currently using 3 characters).',
        };
        for (const [id, text] of Object.entries(expected)) check(id + ': ' + $(id).validationMessage, () => $(id).validationMessage === text);
        check('date', () => /^Value must be \d\d\/\d\d\/2020 or earlier\.$/.test($('dmax').validationMessage));
        "#,
  );
}

#[test]
fn geometry_values_clone_like_chrome() {
  checked_page(
    "<html><body></body></html>",
    r#"
        const m = structuredClone(new DOMMatrix([1, 2, 3, 4, 5, 6])), m3 = structuredClone(new DOMMatrixReadOnly([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 5, 6, 7, 1]));
        check('matrix', () => m instanceof DOMMatrix && m.is2D && m.f === 6 && m3.constructor === DOMMatrixReadOnly && !m3.is2D && m3.m43 === 7);
        const p = structuredClone(new DOMPoint(1, 2, NaN, 4)), r = structuredClone(new DOMRect(1, 2, 3, 4));
        check('point and rect', () => p instanceof DOMPoint && p.x === 1 && Number.isNaN(p.z) && p.w === 4 && r instanceof DOMRect && r.right === 4);
        const q = structuredClone(new DOMQuad(new DOMPoint(1, 2), new DOMPoint(3, 4)));
        check('quad', () => q instanceof DOMQuad && q.p1.x === 1 && q.p2.y === 4 && q.p1 instanceof DOMPoint);
        const fixed = structuredClone(new DOMRectReadOnly(1, 2, 3, 4));
        check('read-only rect', () => fixed.constructor === DOMRectReadOnly && fixed.right === 4 && r instanceof DOMRectReadOnly);
        const data = new DataTransfer();
        data.items.add(new File(['x'], 'a.txt'));
        const files = structuredClone(data.files);
        check('file list', () => files instanceof FileList && files !== data.files && files.length === 1 && files.item(0).name === 'a.txt');
        check('platform objects', () => [document.querySelectorAll('p'), document.body.children, new Headers(), location].every(value => { try { structuredClone(value); } catch (error) { return error.name === 'DataCloneError'; } }));
        "#,
  );
}

#[test]
fn rp_is_hidden_like_chrome() {
  checked_page(
    "<html><body><ruby>x<rp id=rp>(</rp><rt>y</rt></ruby><rp id=out>)</rp></body></html>",
    "check('rp', () => ['rp', 'out'].every(id => getComputedStyle(document.getElementById(id)).display === 'none'))",
  );
}

#[test]
fn trusted_animation_events_reach_webkit_listeners_of_nodes_without_unprefixed_ones() {
  let (_host, engine) = css_page("<html><body><main><div id='d'></div></main></body></html>");
  engine
    .eval(
      r#"
        const div = document.getElementById('d'), main = div.parentNode, seen = [];
        div.addEventListener('webkitAnimationEnd', e => seen.push('div ' + e.type));
        main.addEventListener('webkitAnimationEnd', () => seen.push('main prefixed'));
        main.addEventListener('animationend', e => seen.push('main ' + e.type));
        div.onwebkittransitionend = e => seen.push('handler ' + e.type);
        if (div.ontransitionend !== null || typeof div.onwebkittransitionend !== 'function') throw Error('Handlers are aliases');
        __omappDispatch('animationend', [div._id, main._id, document.body._id], { animationName: 'a' });
        __omappDispatch('transitionend', [div._id, main._id, document.body._id], { propertyName: 'width' });
        div.dispatchEvent(new AnimationEvent('animationend', { bubbles: true }));
        if (seen.join() !== 'div webkitAnimationEnd,main animationend,handler webkitTransitionEnd,main animationend')
          throw Error(seen.join());
    "#,
      "test",
    )
    .unwrap();
}

#[test]
fn mutations_preserve_tree_and_event_order() {
  let (host, engine) = css_page("<html><body><main id='root'><p>old</p></main></body></html>");
  engine.eval(r#"
        const root = document.getElementById('root');
        const old = root.firstChild;
        root.textContent = '';
        if (old.parentNode !== null) throw Error('Removed child still has a parent');
        const button = document.createElement('button');
        button.id = 'counter';
        const text = document.createTextNode('one');
        button.appendChild(text);
        root.appendChild(button);
        const label = document.createElement('p');
        label.textContent = 'label';
        root.insertBefore(label, button);
        root.insertBefore(button, label);
        root.insertBefore(button, button);
        if (root.firstChild !== button || button.nextSibling !== label || root.lastChild !== label) throw Error('Wrong order');
        if (document.getElementById('counter') !== button || button.ownerDocument !== document) throw Error('Wrong identity');
        if (!root.contains(text) || button.nodeType !== 1 || text.nodeType !== 3) throw Error('Wrong node metadata');
        let rejected = 0;
        try { button.appendChild(root); } catch { rejected++; }
        try { text.appendChild(label); } catch { rejected++; }
        try { root.removeChild(text); } catch { rejected++; }
        try { root.insertBefore(text, old); } catch { rejected++; }
        if (rejected !== 4) throw Error('Invalid mutation accepted');
        button.setAttribute('title', 'count');
        button.setAttribute('onclick', 'throw Error("Inline handler ran")');
        button.removeAttribute('title');
        if (button.getAttribute('title') !== null) throw Error('Attribute not removed');
        const calls = [];
        root.addEventListener('click', () => calls.push('capture'), true);
        button.addEventListener('click', () => { calls.push('target'); text.nodeValue = 'two'; });
        root.addEventListener('click', () => calls.push('bubble'));
        const removed = () => { throw Error('Removed listener called'); };
        root.addEventListener('click', removed);
        root.removeEventListener('click', removed);
        const ids = [];
        for (let node = button; node; node = node.parentNode) ids.push(node._id);
        __omappDispatch('click', ids);
        if (calls.join(',') !== 'capture,target,bubble' || button.textContent !== 'two') throw Error('Wrong event result');
        root.removeChild(button);
        if (button.parentNode !== null || document.getElementById('counter') !== null) throw Error('Node not detached');
        root.appendChild(button);
        if (root.lastChild !== button) throw Error('Cannot reattach node');
        const parent = document.createElement('section');
        parent.setAttribute('style', 'color: #123456; font-size: 24px');
        button.setAttribute('style', 'color: inherit; font-size: inherit');
        parent.appendChild(button);
        root.appendChild(parent);
    "#, "test").unwrap();
  assert!(host.borrow().store.borrow().pages[&1].dirty);
  let host = host.borrow().store.clone();
  let host = host.borrow();
  let doc = &host.pages[&1].doc;
  let styles = omapp_runtime::style::styles(doc, 800., 600.);
  let button = doc
    .nodes
    .iter()
    .position(|node| node.tag == "button")
    .unwrap();
  assert_eq!(styles[button]["color"], "#123456");
  assert_eq!(styles[button]["font-size"], "24px");
}

#[test]
fn editing_fragments_observers_and_layout() {
  let (host, engine) = css_page("<html><body><main id='root'></main></body></html>");
  engine.eval(r#"
        const root = document.getElementById('root');
        const fragment = document.createDocumentFragment();
        const input = document.createElement('textarea');
        input.id = 'editor';
        input.dataset.state = 'ready';
        input.classList.add('editor', 'large');
        fragment.append(input, document.createTextNode('tail'));
        root.append(fragment);
        if (fragment.childNodes.length || root.children.length !== 1 || root.lastChild.data !== 'tail') throw Error('Fragment insertion');
        if (root.querySelector('[data-state="ready"]') !== input || !input.matches('.editor.large')) throw Error('Attribute query');
        input.style.cssText = 'width:100px;color:red';
        input.style.width = '200px';
        input.style.removeProperty('color');
        if (input.style.width !== '200px' || input.style.color !== '') throw Error('Style mutation');
        let mutationCount = 0;
        const observer = new MutationObserver(records => mutationCount += records.length);
        observer.observe(root, { subtree: true, attributes: true, childList: true, characterDataOldValue: true });
        input.title = 'edit';
        root.lastChild.data = 'new';
        const records = observer.takeRecords();
        if (records.length !== 2 || records[0].attributeName !== 'title' || records[1].oldValue !== 'tail') throw Error('Mutation records');
        input.value = 'A😀B';
        input.focus();
        input.setSelectionRange(1, 3);
        if (document.activeElement !== input || __omappEditing().start !== 1) throw Error('Focus selection');
        const inputEvents = [];
        input.addEventListener('beforeinput', event => inputEvents.push(event.type));
        input.addEventListener('input', event => inputEvents.push(event.type));
        __omappInput('中', 1, 3, true, [1,1]);
        if (input.value !== 'A中B' || __omappEditing().marked[1] !== 2) throw Error('Composition update');
        __omappInput('文', 1, 2);
        if (input.value !== 'A文B' || __omappEditing().marked !== null || inputEvents.join() !== 'beforeinput,input,beforeinput,input') throw Error('Composition commit');
        input.addEventListener('beforeinput', event => event.preventDefault(), { once: true });
        __omappInput('x',0,1);
        if (input.value !== 'A文B') throw Error('Cancelled edit applied');
        let stopped = 0;
        const button = document.createElement('button'); root.append(button);
        button.addEventListener('click', event => { stopped++; event.stopImmediatePropagation(); }, { once: true });
        button.addEventListener('click', () => stopped += 10);
        button.click(); button.click();
        if (stopped !== 11) throw Error('Event listener semantics');
        root.insertAdjacentHTML('beforeend', '<p class="message">hello <b>world</b></p>');
        const message = root.querySelector('p');
        if (message.textContent !== 'hello world' || message.querySelector('b').textContent !== 'world') throw Error('HTML tree');
        const clone = message.cloneNode(true);
        if (clone.outerHTML !== message.outerHTML || clone === message) throw Error('Deep clone');
        const range = document.createRange(); range.selectNodeContents(message.firstChild); range.setStart(message.firstChild,1); range.setEnd(message.firstChild,4);
        if (range.toString() !== 'ell') throw Error('Range text');
        range.deleteContents();
        if (message.firstChild.data !== 'ho ') throw Error('Range deletion');
        globalThis.observed = [];
        const resize = new ResizeObserver(entries => observed.push(entries[0] instanceof ResizeObserverEntry && entries[0].borderBoxSize[0] instanceof ResizeObserverSize ? entries[0].contentRect.width : 'plain', entries[0].borderBoxSize[0].inlineSize)); resize.observe(input);
        globalThis.editorId = input._id;
    "#, "test").unwrap();
  let id: usize = engine.eval("editorId", "test").unwrap().parse().unwrap();
  host
    .borrow()
    .store
    .borrow_mut()
    .state(1)
    .geometry
    .mirror
    .insert(id, [20., 30., 200., 80.]);
  engine.eval("__omappObserve(true); __omappObserve(true); if (observed.join() !== '194,200' || input.getBoundingClientRect().x !== 20 || input.clientHeight !== 78 || input.offsetHeight !== 80 || input.clientLeft !== 1) throw Error('Layout observation ' + observed.join());", "test").unwrap();
}

#[test]
fn input_method_queries_read_only_their_range() {
  checked_page(
    "<html><body><div id=e contenteditable>ab<b>cd<!--x-->ef</b><p>gh</p></div><input id=i value=hello></body></html>",
    r#"
        const e = document.getElementById('e'), i = document.getElementById('i');
        e.focus(); getSelection().collapse(e.querySelector('b').lastChild, 1);
        const whole = __omappEditing(), part = __omappEditing(3, 7), empty = __omappEditing(5, 5), ends = [__omappEditing(0, 2).text, __omappEditing(6, 20).text];
        check('editing host', () => whole.text === 'abcdefgh' && part.text === 'defg' && part.length === 8 && empty.text === '' && empty.length === 8 && part.start === 5 && part.end === 5 && ends.join() === 'ab,gh');
        i.focus(); i.setSelectionRange(1, 3);
        check('field', () => { const state = __omappEditing(1, 3); return state.text === 'el' && state.length === 5 && state.start === 1 && state.end === 3; });
        "#,
  );
}

#[test]
fn inner_html_of_a_form_drops_nested_forms() {
  let (_, engine) = css_page("<form id=f><div id=d></div></form>");
  engine
    .eval(
      r#"
      const d=document.getElementById('d');d.innerHTML='<form id=n><input name=a></form>b';
      if(d.innerHTML!=='<input name="a">b')throw Error(d.innerHTML);
      const out=document.createElement('div');out.innerHTML='<form id=n><input></form>';
      if(out.querySelectorAll('form').length!==1)throw Error(out.innerHTML);
    "#,
      "test",
    )
    .unwrap();
}

#[test]
fn assigned_slots_follow_slot_changes() {
  checked_page(
    "<body><x-host><b slot=a>b</b>t</x-host></body>",
    r#"
        const host = document.querySelector('x-host'), b = host.firstChild, t = host.lastChild, root = host.attachShadow({ mode: 'open' });
        root.innerHTML = '<div><slot name=a id=one></slot></div><slot id=all></slot>';
        const one = root.getElementById('one'), all = root.getElementById('all'), seen = [];
        b.addEventListener('ping', event => seen.push(event.composedPath().indexOf(one)));
        b.dispatchEvent(new Event('ping', { composed: true }));
        check('a named slot', () => b.assignedSlot === one && t.assignedSlot === all && seen[0] === 1);
        const two = document.createElement('slot'); two.name = 'a'; root.prepend(two);
        check('an earlier slot of the same name takes the node', () => b.assignedSlot === two);
        two.name = 'c';
        check('a renamed slot loses the node', () => b.assignedSlot === one);
        one.removeAttribute('name');
        check('a slot without a name is the default slot', () => b.assignedSlot === null && t.assignedSlot === one);
        b.slot = 'c';
        check('a new slot attribute', () => b.assignedSlot === two);
        two.remove(); b.dispatchEvent(new Event('ping', { composed: true }));
        check('a removed slot', () => b.assignedSlot === null && seen[1] === -1);
        const box = document.createElement('p'); box.innerHTML = '<span><slot name=c id=three></slot></span>'; root.prepend(box);
        check('a subtree with a slot', () => b.assignedSlot === root.getElementById('three'));
        box.firstChild.innerHTML = '<slot name=c id=four></slot>';
        check('innerHTML in a shadow tree', () => b.assignedSlot === root.getElementById('four'));
        const other = document.createElement('x-other'), shadow = other.attachShadow({ mode: 'open' }), moved = document.createElement('b');
        moved.slot = 'c'; other.append(moved); document.body.append(other); shadow.append(box);
        check('a slot that moves to another shadow tree', () => b.assignedSlot === null && moved.assignedSlot === shadow.getElementById('four'));
        box.firstChild.textContent = '';
        check('a slot that textContent removes', () => moved.assignedSlot === null);
        const empty = document.createElement('i'); shadow.append(empty); moved.assignedSlot; empty.innerHTML = '<slot name=c></slot>';
        check('innerHTML of an empty node in a shadow tree', () => moved.assignedSlot === empty.firstChild);
        "#,
  );
}

#[test]
fn shadow_slots_render_light_dom_and_receive_pointer_events() {
  let (host, engine) = css_page(
    "<html><head><style>button { color:#123456; }</style></head><body><test-slots><button id='edit'>Edit</button><span slot='missing'>hidden</span><em>text</em></test-slots></body></html>",
  );
  engine.eval(r#"
        const host = document.querySelector('test-slots');
        const root = host.attachShadow({mode:'open'});
        root.innerHTML = '<style>:host {background-color:white;color:#445566;--tone:#987654} slot {color:var(--tone)} button {color:red}</style><header><slot name="actions"><button id="fallback">Fallback</button></slot></header><slot name="actions" id="duplicate">duplicate</slot><slot></slot>';
        const edit = document.getElementById('edit');
        const slot = root.querySelector('slot');
        edit.slot = 'actions';
        if (edit.getAttribute('slot') !== 'actions' || edit.assignedSlot !== slot) throw Error('Slot reflection or assignment');
        if (!(slot instanceof HTMLSlotElement) || slot.assignedElements()[0] !== edit || slot.assignedNodes().length !== 1) throw Error('Assigned nodes');
        if (root.getElementById('duplicate').assignedNodes().length) throw Error('Duplicate slot received nodes');
        if (root.querySelector('slot:not([name])').assignedNodes()[0].textContent !== 'text') throw Error('Default slot');
        if (edit.parentNode !== host || edit.getRootNode() !== document || root.querySelector('#edit')) throw Error('Slot changed the DOM tree');
        if (getComputedStyle(edit).color !== 'rgb(18, 52, 86)' || getComputedStyle(slot).display !== 'contents') throw Error('Slot styles');
        if (getComputedStyle(host).backgroundColor !== 'rgb(255, 255, 255)' || getComputedStyle(host).color !== 'rgb(68, 85, 102)') throw Error('Host styles');
        if (getComputedStyle(host.querySelector('em')).color !== 'rgb(152, 118, 84)') throw Error('Slotted inheritance');
        host.style.color = 'orange';
        if (getComputedStyle(host).color !== 'rgb(255, 165, 0)' || getComputedStyle(root.querySelector('header')).color !== 'rgb(255, 165, 0)') throw Error('Outer host cascade');
        root.querySelector('style').textContent += ':host {color:purple!important}';
        if (getComputedStyle(host).color !== 'rgb(128, 0, 128)') throw Error('Important host cascade');
        const events = [];
        edit.addEventListener('click', () => events.push('edit'));
        slot.addEventListener('click', () => events.push('slot'));
        host.addEventListener('click', () => events.push('host'));
        edit.click();
        if (events.join() !== 'edit,slot,host') throw Error('Slotted event path');
        globalThis.ids = [host._id, edit._id, root.getElementById('fallback')._id, host.querySelector('span')._id];
    "#, "test").unwrap();
  let ids: Vec<usize> =
    serde_json::from_str(&engine.eval("JSON.stringify(ids)", "test").unwrap()).unwrap();
  for id in ids {
    host
      .borrow()
      .store
      .borrow_mut()
      .state(1)
      .geometry
      .mirror
      .insert(id, [0., 0., 100., 40.]);
  }
  engine.eval(r#"
        if (document.elementFromPoint(10,10) !== edit) throw Error('Slotted button is not hit-testable');
        edit.slot = 'missing';
        if (slot.assignedNodes().length || slot.assignedNodes({flatten:true})[0].id !== 'fallback') throw Error('Fallback assignment');
        if (root.elementFromPoint(10,10)?.id !== 'fallback' || document.elementFromPoint(10,10) !== host) throw Error('Fallback is not hit-testable');
        edit.slot = 'actions';
        if (document.elementFromPoint(10,10) !== edit) throw Error('Slot reassignment did not redraw');
        const closed = document.createElement('test-closed');
        document.body.append(closed);
        closed.attachShadow({mode:'closed'}).innerHTML = '<slot></slot>';
        closed.append(edit);
        if (edit.assignedSlot !== null) throw Error('Closed shadow slot leaked');
    "#, "test").unwrap();
}

#[test]
fn native_events_focus_the_editing_host_and_cross_shadow_roots() {
  let (_, engine) = css_page("<html><body><test-editor></test-editor></body></html>");
  engine.eval(r#"
        const host = document.querySelector('test-editor');
        const root = host.attachShadow({mode:'open'});
        root.innerHTML = '<div contenteditable="true"><span><b>text</b></span></div>';
        const editor = root.firstChild, text = editor.firstChild.firstChild.firstChild;
        const selection = getSelection();
        if (selection.getComposedRanges().length) throw Error('Empty composed selection');
        selection.collapse(text, 2);
        const range = selection.getComposedRanges({shadowRoots:[root]})[0];
        if (!(range instanceof StaticRange) || range.startContainer !== text || range.startOffset !== 2 || !range.collapsed) throw Error('Composed selection lost its caret');
        const hidden = selection.getComposedRanges()[0];
        if (hidden.startContainer !== document.body || hidden.startOffset !== 0 || hidden.endOffset !== 1) throw Error('Unlisted shadow root was exposed');
        selection.collapse(text, 3);
        if (range.startOffset !== 2) throw Error('Static range followed selection');
        const events = [];
        for (const type of ['pointerdown','pointerup','keydown','click']) document.addEventListener(type, event => {
            if (!event.composed || event.composedPath()[0].getRootNode() !== root) throw Error('Native event path');
            events.push(type);
        });
        __omappDispatch('pointerdown', [text._id], {pointerId:1,pointerType:'mouse',clientX:0,clientY:0});
        if (__omappEditing()?.id !== editor._id) throw Error('Click focused an inline child');
        __omappDispatch('pointerup', [text._id], {pointerId:1,pointerType:'mouse'});
        __omappDispatch('keydown', [], {key:'ArrowRight'});
        if (events.join() !== 'pointerdown,pointerup,click,keydown') throw Error('Native event stopped at shadow root');
    "#, "test").unwrap();
}

#[test]
fn aria_properties_reflect_and_select_focuses_fields() {
  let (_, engine) = css_page(
    "<html><body><button id='toggle'></button><input id='field' value='text'></body></html>",
  );
  engine.eval(r#"
        const toggle = document.getElementById('toggle'), field = document.getElementById('field');
        if (toggle.ariaExpanded !== null || toggle.role !== null) throw Error('Missing attributes reflect as null');
        toggle.ariaExpanded = 'false'; toggle.ariaPressed = String(true); toggle.ariaLabel = 'Toggle'; toggle.role = 'switch';
        if (toggle.getAttribute('aria-expanded') !== 'false' || toggle.getAttribute('aria-pressed') !== 'true' || toggle.getAttribute('aria-label') !== 'Toggle' || toggle.getAttribute('role') !== 'switch') throw Error('ARIA properties set attributes');
        if (!toggle.matches('[aria-expanded=false][aria-pressed=true]')) throw Error('Selectors see reflected attributes');
        toggle.ariaPressed = null;
        if (toggle.hasAttribute('aria-pressed') || toggle.ariaPressed !== null) throw Error('null removes the attribute');
        toggle.focus(); field.select();
        if (document.activeElement !== field || field.selectionStart !== 0 || field.selectionEnd !== 4) throw Error('select() focuses the field');
        customElements.define('x-box', class extends HTMLElement {
          constructor() {
            super();
            this.api = this.attachInternals();
            this.api.role = 'switch';
            this.api.ariaChecked = true;
          }
        });
        const box = document.createElement('x-box');
        document.body.append(box);
        if (box.role !== null || box.api.ariaChecked !== 'true' || box.hasAttribute('aria-checked')) throw Error('ARIA defaults');
        box.ariaChecked = 'false';
        if (box.api.role !== 'switch' || box.api.ariaChecked !== 'true') throw Error('independent defaults');
        box.api.ariaChecked = null;
        if (box.api.ariaChecked !== null || box.ariaChecked !== 'false') throw Error('clear ARIA default');
    "#, "test").unwrap();
}

#[test]
fn accessibility_actions_use_the_page_editor() {
  let (_host, page) = css_page(
    "<body><input value='A😀B'><textarea></textarea><div role='textbox' contenteditable='true'>a<b>bc</b>d</div>
    <input type='password' value='secret'><fieldset disabled><input></fieldset>
    <div aria-disabled='true'><button>Go</button></div></body>",
  );
  page.eval(r#"
    const [input, area, editor, secret, locked, button] = document.querySelectorAll('input,textarea,[role],button');
    const send = (node, ...args) => __omappAccessibilityAction(node._id, args);
    const log = [];
    input.onbeforeinput = e => {
      log.push([e.type, e.inputType, e.isTrusted]);
      if (e.data === 'cancel') e.preventDefault();
    };
    input.oninput = e => log.push([e.type, e.inputType, e.isTrusted]);
    send(input, 'select', [0, 2], [0, 1]);
    if (input.selectionStart !== 1 || input.selectionEnd !== 3 || input.selectionDirection !== 'backward')
      throw Error('backward selection');
    send(input, 'replace', '界');
    send(input, 'set', 'cancel');
    if (input.value !== 'A界B' || input.selectionStart !== 2 || log.join('|') !==
      'beforeinput,insertText,true|input,insertText,true|beforeinput,insertReplacementText,true') throw Error(log);
    input.readOnly = true;
    send(input, 'select', 0, 2);
    send(input, 'replace', 'bad');
    if (input.selectionEnd !== 2 || input.value !== 'A界B') throw Error('readonly');
    send(area, 'set', 'x\n😀z');
    send(area, 'select', [2, 0], [2, 1]);
    send(area, 'replace', 'b');
    if (area.value !== 'x\nbz') throw Error(area.value);
    send(editor, 'select', 1, 3);
    if (getSelection().toString() !== 'bc') throw Error('editor selection');
    send(editor, 'replace', 'X');
    if (editor.textContent !== 'aXd') throw Error(editor.innerHTML);
    editor.ariaReadOnly = 'true';
    send(editor, 'set', 'bad');
    send(secret, 'set', 'bad');
    send(locked, 'set', 'bad');
    button.onclick = () => log.push('press');
    send(button, 'press');
    if (editor.textContent !== 'aXd' || secret.value !== 'secret' || locked.value || log.length !== 3)
      throw Error('edited protected content');
  "#, "test").unwrap();
}

#[test]
fn pointer_hover_tracks_boundary_events_and_interaction_states() {
  let (host, engine) = css_page(
    "<html><head><style>#outer:hover{color:red} #inner:hover{color:blue} #outer:focus-within{background-color:green} #inner:active{font-weight:700} #inner:focus{border-top:3px solid}</style></head><body><div id='outer'><div id='inner' tabindex='0'></div></div><div id='other'></div><test-card></test-card></body></html>",
  );
  engine.eval(r#"
        const [outer, inner, other, card] = ['#outer', '#inner', '#other', 'test-card'].map(s => document.querySelector(s));
        card.attachShadow({mode:'open'}).innerHTML = '<style>:host(:hover){color:purple}</style><span id="part"></span>';
        const log = [];
        for (const kind of ['pointer', 'mouse']) for (const type of ['over', 'out', 'enter', 'leave']) document.addEventListener(kind + type, event => {
            if (event.target.id) log.push(kind + type + ':' + event.target.id + (event.relatedTarget?.id ? '>' + event.relatedTarget.id : ''));
        }, true);
        globalThis.ids = [outer._id, inner._id, other._id, card._id, card.shadowRoot.querySelector('#part')._id];
        globalThis.check = (expected, label) => { const actual = log.splice(0).join(); if (actual !== expected) throw Error(label + ': ' + actual); };
    "#, "test").unwrap();
  let ids: Vec<usize> =
    serde_json::from_str(&engine.eval("JSON.stringify(ids)", "test").unwrap()).unwrap();
  for (id, bounds) in ids.into_iter().zip([
    [0., 0., 100., 100.],
    [0., 0., 50., 50.],
    [0., 100., 100., 100.],
    [0., 200., 100., 100.],
    [0., 200., 50., 50.],
  ]) {
    host
      .borrow()
      .store
      .borrow_mut()
      .state(1)
      .geometry
      .mirror
      .insert(id, bounds);
  }
  engine.eval(r#"
        const move = (x, y) => __omappDispatch('pointermove', [], {pointerId:1, pointerType:'mouse', clientX:x, clientY:y});
        move(10, 10);
        check('pointerover:inner,pointerenter:outer,pointerenter:inner,mouseover:inner,mouseenter:outer,mouseenter:inner', 'enter');
        if (getComputedStyle(outer).color !== 'rgb(255, 0, 0)' || getComputedStyle(inner).color !== 'rgb(0, 0, 255)') throw Error('Hover styles');
        move(12, 12);
        check('', 'same target');
        move(80, 80);
        check('pointerout:inner>outer,pointerleave:inner>outer,pointerover:outer>inner,mouseout:inner>outer,mouseleave:inner>outer,mouseover:outer>inner', 'leave child');
        if (getComputedStyle(inner).color !== 'rgb(255, 0, 0)') throw Error('Inner hover was not cleared');
        move(10, 150);
        check('pointerout:outer>other,pointerleave:outer>other,pointerover:other>outer,pointerenter:other>outer,mouseout:outer>other,mouseleave:outer>other,mouseover:other>outer,mouseenter:other>outer', 'sibling');
        if (getComputedStyle(outer).color === 'rgb(255, 0, 0)') throw Error('Outer hover was not cleared');
        move(10, 210);
        if (getComputedStyle(card).color !== 'rgb(128, 0, 128)') throw Error('Shadow host is not hovered');
        move(400, 400);
        if (getComputedStyle(card).color === 'rgb(128, 0, 128)') throw Error('Shadow host hover was not cleared');
        log.length = 0;
        __omappDispatch('pointerdown', [inner._id], {pointerId:1, pointerType:'mouse', clientX:10, clientY:10, button:0});
        if (getComputedStyle(inner).fontWeight !== '700' || getComputedStyle(outer).backgroundColor !== 'rgb(0, 128, 0)' || getComputedStyle(inner).borderTopWidth !== '3px') throw Error('Active or focus styles');
        if (inner.attributes.length !== 2 || inner.outerHTML.includes('omapp') || inner.hasAttribute('data-omapp-focus')) throw Error('Interaction state leaked into attributes');
        __omappDispatch('pointerup', [], {pointerId:1, pointerType:'mouse', clientX:600, clientY:10});
        if (getComputedStyle(inner).fontWeight === '700') throw Error('Active was not cleared');
        inner.blur();
        if (getComputedStyle(outer).backgroundColor === 'rgb(0, 128, 0)') throw Error('Focus within was not cleared');
        move(10, 10);
        log.length = 0;
        __omappDispatch('pointerexit', [], {pointerId:1, pointerType:'mouse', clientX:10, clientY:10});
        check('pointerout:inner,pointerleave:inner,pointerleave:outer,mouseout:inner,mouseleave:inner,mouseleave:outer', 'exit');
        if (getComputedStyle(outer).color === 'rgb(255, 0, 0)' || document.querySelector(':hover')) throw Error('Exit kept hover');
        if (document.querySelector('#outer:scope') || outer.querySelector(':scope > div') !== inner || !outer.matches(':scope')) throw Error('Scope');
    "#, "test").unwrap();
}

// The expected logs come from Chrome 156 (Electron 45) with a real drag through the DevTools protocol, with the same
// page. Chrome fires `drag` at most every 50 ms or so, while omapp fires it on each move.
#[test]
fn draggable_elements_links_and_images_drag_inside_the_page_like_chrome() {
  let (host, engine) = css_page(
    "<html><body><div id=src draggable=true></div><div id=accept></div><div id=reject></div>\
     <a id=link href='https://example.com/'>link text</a><img id=img src='data:image/png;base64,iVBORw0KGgo='>\
     <div id=parent draggable=true><span id=child draggable=false></span></div><p id=text>select me</p></body></html>",
  );
  let ids: Vec<usize> = serde_json::from_str(
    &engine
      .eval(
        r#"
        const $ = id => document.getElementById(id), log = [];
        const types = ['pointerdown', 'pointermove', 'pointerup', 'pointercancel', 'pointerover', 'pointerout', 'pointerenter', 'pointerleave',
          'mousedown', 'mousemove', 'mouseup', 'mouseover', 'mouseout', 'mouseenter', 'mouseleave', 'click', 'keydown',
          'dragstart', 'drag', 'dragenter', 'dragleave', 'dragover', 'drop', 'dragend'];
        for (const type of types) document.addEventListener(type, e => {
          let s = type + ':' + (e.target.id || e.target.nodeName);
          if (e.dataTransfer) s += ':' + [...e.dataTransfer.types].join('+') + ':' + e.dataTransfer.effectAllowed + ':' + e.dataTransfer.dropEffect;
          if (type === 'drop') s += ':' + e.dataTransfer.getData('text/plain');
          log.push(s);
        }, true);
        for (const type of ['dragenter', 'dragover', 'drop']) $('accept').addEventListener(type, e => e.preventDefault());
        $('src').addEventListener('dragstart', e => e.dataTransfer.setData('text/plain', 'moved'));
        $('parent').addEventListener('dragstart', e => e.dataTransfer.setData('text/plain', 'parent'));
        globalThis.take = () => { const out = []; for (const s of log.splice(0)) if (out.at(-1) !== s) out.push(s); return out.join(' '); };
        JSON.stringify(['src', 'accept', 'reject', 'link', 'img', 'parent', 'child', 'text'].map(id => $(id)._id))
        "#,
        "test",
      )
      .unwrap(),
  )
  .unwrap();
  let bounds = [
    [0., 0., 100., 40.],
    [0., 50., 100., 40.],
    [0., 100., 100., 40.],
    [0., 150., 100., 20.],
    [0., 180., 40., 40.],
    [200., 0., 100., 40.],
    [200., 0., 50., 40.],
    [200., 100., 100., 20.],
  ];
  for (id, bounds) in ids.into_iter().zip(bounds) {
    let store = host.borrow().store.clone();
    store
      .borrow_mut()
      .state(1)
      .geometry
      .mirror
      .insert(id, bounds);
  }
  let result = engine
    .eval(
      r#"
      const send = (type, x, y, buttons) => __omappDispatch(type, [], {pointerId:1, pointerType:'mouse', clientX:x, clientY:y, button:0, buttons});
      const run = ([x, y], moves, end = 'drop') => {
        send('pointermove', 450, 380, 0); take();
        send('pointermove', x, y, 0); take();
        const out = [];
        send('pointerdown', x, y, 1); out.push('press ' + take());
        send('pointermove', x + 3, y, 1); out.push('3px ' + take());
        send('pointermove', x + 4, y, 1); out.push('4px ' + take());
        for (const [mx, my] of moves) { send('pointermove', mx, my, 1); out.push('move ' + take()); }
        const [ex, ey] = moves.at(-1);
        if (end === 'escape') { __omappDispatch('keydown', [], { key: 'Escape', code: 'Escape' }); out.push('escape ' + take()); }
        send('pointerup', ex, ey, 0); out.push('release ' + take());
        send('pointermove', ex + 1, ey, 0); out.push('after ' + take());
        return out.join(' | ');
      };
      const A = [60, 70], R = [60, 120];
      const start = (source, under, types = '') => `press pointerdown:${under} mousedown:${under} | 3px pointermove:${under} mousemove:${under} | 4px pointermove:${under} mousemove:${under} dragstart:${source}:${types}:uninitialized:none pointercancel:${under} pointerout:${under} pointerleave:${under}${under === source ? '' : ' pointerleave:' + source} pointerleave:BODY pointerleave:HTML pointerleave:#document`;
      const after = (source, target, under = source) => `after pointerover:${target} pointerenter:#document pointerenter:HTML pointerenter:BODY pointerenter:${target} mouseout:${under} mouseleave:${under}${under === source ? '' : ' mouseleave:' + source} mouseover:${target} mouseenter:${target} pointermove:${target} mousemove:${target}`;
      const d = (type, target, types, effect) => `${type}:${target}:${types}:${type === 'drag' || type === 'dragend' ? 'uninitialized' : 'all'}:${effect}`;
      const expected = {
        accept: [start('src', 'src'), `move ${d('drag', 'src', 'text/plain', 'none')} ${d('dragenter', 'src', 'text/plain', 'copy')}`,
          `move ${d('drag', 'src', 'text/plain', 'none')} ${d('dragover', 'src', 'text/plain', 'copy')}`,
          `move ${d('drag', 'src', 'text/plain', 'none')} ${d('dragenter', 'accept', 'text/plain', 'copy')} ${d('dragleave', 'src', 'text/plain', 'none')}`,
          `move ${d('drag', 'src', 'text/plain', 'none')} ${d('dragover', 'accept', 'text/plain', 'copy')}`,
          `release ${d('drag', 'src', 'text/plain', 'none')} ${d('dragover', 'accept', 'text/plain', 'copy')} ${d('drop', 'accept', 'text/plain', 'copy')}:moved ${d('dragend', 'src', 'text/plain', 'copy')}`,
          after('src', 'accept')],
        reject: [start('src', 'src'), `move ${d('drag', 'src', 'text/plain', 'none')} ${d('dragenter', 'src', 'text/plain', 'copy')}`,
          `move ${d('drag', 'src', 'text/plain', 'none')} ${d('dragenter', 'reject', 'text/plain', 'copy')} ${d('dragleave', 'src', 'text/plain', 'none')}`,
          `release ${d('drag', 'src', 'text/plain', 'none')} ${d('dragover', 'reject', 'text/plain', 'copy')} ${d('dragleave', 'reject', 'text/plain', 'none')} ${d('dragend', 'src', 'text/plain', 'none')}`,
          after('src', 'reject')],
        escape: [start('src', 'src'), `move ${d('drag', 'src', 'text/plain', 'none')} ${d('dragenter', 'src', 'text/plain', 'copy')}`,
          `move ${d('drag', 'src', 'text/plain', 'none')} ${d('dragenter', 'accept', 'text/plain', 'copy')} ${d('dragleave', 'src', 'text/plain', 'none')}`,
          `escape ${d('dragend', 'src', 'text/plain', 'none')}`, 'release ', after('src', 'accept')],
        reenter: [start('src', 'src'), `move ${d('drag', 'src', 'text/plain', 'none')} ${d('dragenter', 'src', 'text/plain', 'copy')}`,
          `move ${d('drag', 'src', 'text/plain', 'none')} ${d('dragenter', 'accept', 'text/plain', 'copy')} ${d('dragleave', 'src', 'text/plain', 'none')}`,
          `move ${d('drag', 'src', 'text/plain', 'none')} ${d('dragenter', 'HTML', 'text/plain', 'copy')} ${d('dragleave', 'accept', 'text/plain', 'none')}`,
          `move ${d('drag', 'src', 'text/plain', 'none')} ${d('dragenter', 'accept', 'text/plain', 'copy')} ${d('dragleave', 'HTML', 'text/plain', 'none')}`,
          `release ${d('drag', 'src', 'text/plain', 'none')} ${d('dragover', 'accept', 'text/plain', 'copy')} ${d('drop', 'accept', 'text/plain', 'copy')}:moved ${d('dragend', 'src', 'text/plain', 'copy')}`,
          after('src', 'accept')],
        child: [start('parent', 'child'), `move ${d('drag', 'parent', 'text/plain', 'none')} ${d('dragenter', 'child', 'text/plain', 'copy')}`,
          `move ${d('drag', 'parent', 'text/plain', 'none')} ${d('dragenter', 'accept', 'text/plain', 'copy')} ${d('dragleave', 'child', 'text/plain', 'none')}`,
          `release ${d('drag', 'parent', 'text/plain', 'none')} ${d('dragover', 'accept', 'text/plain', 'copy')} ${d('drop', 'accept', 'text/plain', 'copy')}:parent ${d('dragend', 'parent', 'text/plain', 'copy')}`,
          after('parent', 'accept', 'child')],
        link: [start('link', 'link', 'text/uri-list+text/plain+text/html'), `move ${d('drag', 'link', 'text/uri-list+text/plain+text/html', 'none')} ${d('dragenter', 'link', 'text/uri-list+text/plain+text/html', 'copy')}`,
          `move ${d('drag', 'link', 'text/uri-list+text/plain+text/html', 'none')} ${d('dragenter', 'accept', 'text/uri-list+text/plain+text/html', 'copy')} ${d('dragleave', 'link', 'text/uri-list+text/plain+text/html', 'none')}`,
          `release ${d('drag', 'link', 'text/uri-list+text/plain+text/html', 'none')} ${d('dragover', 'accept', 'text/uri-list+text/plain+text/html', 'copy')} ${d('drop', 'accept', 'text/uri-list+text/plain+text/html', 'copy')}:https://example.com/ ${d('dragend', 'link', 'text/uri-list+text/plain+text/html', 'copy')}`,
          after('link', 'accept')],
        img: [start('img', 'img', 'text/uri-list+text/html'), `move ${d('drag', 'img', 'text/uri-list+text/html', 'none')} ${d('dragenter', 'img', 'text/uri-list+text/html', 'copy')}`,
          `move ${d('drag', 'img', 'text/uri-list+text/html', 'none')} ${d('dragenter', 'accept', 'text/uri-list+text/html', 'copy')} ${d('dragleave', 'img', 'text/uri-list+text/html', 'none')}`,
          `release ${d('drag', 'img', 'text/uri-list+text/html', 'none')} ${d('dragover', 'accept', 'text/uri-list+text/html', 'copy')} ${d('drop', 'accept', 'text/uri-list+text/html', 'copy')}: ${d('dragend', 'img', 'text/uri-list+text/html', 'copy')}`,
          after('img', 'accept')],
        text: ['press pointerdown:text mousedown:text', '3px pointermove:text mousemove:text', '4px pointermove:text mousemove:text', 'move pointermove:text mousemove:text',
          'move pointerout:text pointerleave:text pointerover:accept pointerenter:accept mouseout:text mouseleave:text mouseover:accept mouseenter:accept pointermove:accept mousemove:accept',
          'release pointerup:accept mouseup:accept click:BODY', 'after pointermove:accept mousemove:accept'],
      };
      const actual = {
        accept: run([30, 20], [[40, 30], [40, 30], A, [61, 70]]),
        reject: run([30, 20], [[40, 30], R]),
        escape: run([30, 20], [[40, 30], A], 'escape'),
        reenter: run([30, 20], [[40, 30], A, [450, 380], A]),
        child: run([210, 20], [[220, 30], A]),
        link: run([30, 160], [[40, 165], A]),
        img: run([20, 200], [[30, 205], A]),
        text: run([260, 110], [[270, 112], A]),
      };
      Object.entries(expected).map(([name, parts]) => actual[name] === parts.join(' | ') ? '' : name + ':\n' + actual[name] + '\n' + parts.join(' | ')).join('')
      "#,
      "test",
    )
    .unwrap();
  assert_eq!(result, "");
}

#[test]
fn pen_pointers_have_their_own_id_capture_and_angles() {
  let (_host, engine) = css_page("<html><body><div id='pad'></div></body></html>");
  engine.eval(r#"
        const pad = document.querySelector('#pad'), log = [];
        for (const type of ['pointerdown', 'gotpointercapture', 'lostpointercapture', 'pointerup', 'click']) pad.addEventListener(type, event => log.push(type + ':' + event.pointerId + ':' + event.pointerType));
        pad.addEventListener('pointerdown', event => { pad.setPointerCapture(event.pointerId); log.push('has:' + pad.hasPointerCapture(2) + pad.hasPointerCapture(1)); });
        let missing = '';
        try { pad.setPointerCapture(3); } catch (error) { missing = error.name; }
        const pen = {pointerType:'pen', clientX:1, clientY:1, button:0, pressure:0.5, tiltX:20, tiltY:30};
        __omappDispatch('pointerdown', [pad._id], {...pen, buttons:1});
        __omappDispatch('pointerup', [pad._id], pen);
        const angles = [new PointerEvent('x', {tiltX:20, tiltY:30}), new PointerEvent('x', {altitudeAngle:1, azimuthAngle:4})].map(e => [e.altitudeAngle.toFixed(4), e.azimuthAngle.toFixed(4), e.tiltX, e.tiltY].join());
        const actual = [missing, ...log, ...angles].join('|');
        if (actual !== 'NotFoundError|pointerdown:2:pen|has:truefalse|gotpointercapture:2:pen|pointerup:2:pen|lostpointercapture:2:pen|click:2:pen|0.9719,1.0083,20,30|1.0000,4.0000,-23,-26') throw Error(actual);
    "#, "test").unwrap();
}

#[test]
fn uncaught_page_errors_fire_error_events() {
  let (_, engine) = checked_page(
    "<html><body></body></html>",
    r#"
        globalThis.seen = [];
        addEventListener('error', e => { seen.push(e.constructor.name + ':' + e.message + ':' + (e.lineno > 0) + ':' + (e.error?.message === e.message.slice(16)));});
        addEventListener('unhandledrejection', e => { seen.push('rejection:' + e.reason.message); e.preventDefault(); });
        window.onerror = (message, source, line, column, error) => { seen.push('onerror:' + [typeof message, typeof source, typeof line, typeof column, error.message]); return error.message !== 'timer'; };
        setTimeout(() => { throw Error('timer'); });
        queueMicrotask(() => { throw Error('micro'); });
        requestAnimationFrame(() => { throw Error('frame'); }); __omappAnimationFrame();
        Promise.reject(Error('promise'));
        const event = new ErrorEvent('error', { message: 'm', lineno: 3, error: 1 });
        check('ErrorEvent fields', () => event.message === 'm' && event.filename === '' && event.lineno === 3 && event.colno === 0 && event.error === 1);
        let canceled; document.body.onerror = e => { canceled = e; return true; }; document.body.dispatchEvent(new ErrorEvent('error'));
        check('element onerror gets the event', () => canceled instanceof ErrorEvent);
        "#,
  );
  for _ in 0..5 {
    engine.tick().unwrap();
  }
  assert_eq!(
    engine.eval("seen.join('\\n')", "test").unwrap(),
    "ErrorEvent:Uncaught Error: frame:true:true\nonerror:string,string,number,number,frame\nErrorEvent:Uncaught Error: micro:true:true\nonerror:string,string,number,number,micro\nErrorEvent:Uncaught Error: timer:true:true\nonerror:string,string,number,number,timer\nrejection:promise"
  );
}

#[test]
fn inner_text_selections_and_table_displays_follow_rendering() {
  checked_page(
    "<html><body><div id='n'>\n  <div>\n    <p>one   two</p>\n    <p>three</p>\n  </div>\n  <div> four <b>five</b></div>\n</div>\
         <div id='br'><div>a<br></div><div>b<br><br></div>c<br></div>\
         <div id='pre'><pre>  a  b\n  c </pre><span style='white-space:pre-wrap'> x  y </span><span style='white-space:pre-line'> p  q\n r </span>z</div>\
         <table id='t'><thead><tr><th>h1</th><th>h2</th></tr></thead><tbody><tr><td>a</td><td>b</td></tr><tr><td>c</td><td></td></tr></tbody></table>\
         <div id='tt'>x<table><tr><td>a <div>b</div></td><td>c</td></tr></table>y</div>\
         <div id='l'><ul><li>one</li><li>two <ol><li>three</li></ol></li></ul>after</div>\
         <div id='pt'><p>para</p>text<h1>head</h1>tail</div>\
         <div id='h'>a<span style='display:none'>b</span><span style='visibility:hidden'>c<span style='visibility:visible'>d</span></span>f</div>\
         <div id='f' style='display:flex'><span>a</span> <span>b</span></div>\
         <div id='s'><p>one   two</p>\n<div>three <b>four</b> five</div>\n<table><tr><td>a</td><td>b</td></tr></table></div>\
         <table id='g' style='display:grid'><tbody style='display:contents'><tr style='display:contents'><td style='display:block'>g</td></tr></tbody></table></body></html>",
    r#"
        const text = id => document.getElementById(id).innerText;
        check('blocks and white space', () => text('n') === 'one two\n\nthree\n\nfour five');
        check('br at block ends', () => text('br') === 'a\n\nb\n\n\nc\n');
        check('white-space', () => text('pre') === '  a  b\n  c \n x  y  p q\nr z');
        check('table', () => text('t') === 'h1\th2\na\tb\nc\t');
        check('blocks in cells', () => text('tt') === 'x\na\nb\n\tc\ny');
        check('lists', () => text('l') === 'one\ntwo\nthree\nafter');
        check('paragraph then text', () => text('pt') === 'para\n\ntext\nhead\ntail');
        check('hidden', () => text('h') === 'adf');
        check('flex items', () => text('f') === 'a\nb');
        const detached = document.createElement('div'); detached.innerHTML = '<p>a  b</p><p>c</p>';
        check('detached', () => detached.innerText === 'a  bc');
        const s = document.getElementById('s'), range = document.createRange(), selection = getSelection();
        range.setStart(s.querySelector('p').firstChild, 4); range.setEnd(s.querySelector('b').nextSibling, 3);
        selection.removeAllRanges(); selection.addRange(range);
        check('selection inside text nodes', () => selection.toString() === 'two\n\nthree four fi');
        check('range stays raw', () => range.toString() === '  two\nthree four fi');
        range.selectNodeContents(s);
        check('whole selection', () => selection.toString() === 'one two\n\nthree four five\na\tb');
        const display = selector => getComputedStyle(document.querySelector(selector)).display;
        check('built-in table displays', () => [display('#t'), display('#t tbody'), display('#t tr'), display('#t td')].join() === 'table,table-row-group,table-row,table-cell');
        check('author table displays', () => [display('#g'), display('#g tbody'), display('#g tr'), display('#g td')].join() === 'grid,contents,contents,block');
        check('author displays in text', () => text('g') === 'g');
        const css = document.createElement('div'); css.id = 'css';
        css.innerHTML = "<div style='display:table'><div style='display:table-row'><div style='display:table-cell'>a</div><div style='display:table-cell'>b</div></div></div><table style='display:block'><tr><td>c</td></tr></table><div style='display:table-row'>d</div>";
        document.body.append(css);
        check('css table displays', () => [display('#css > div'), display('#css > div > div'), display('#css > div > div > div'), display('#css > table'), display('#css > table td'), display('#css > div:last-child')].join() === 'table,table-row,table-cell,block,table-cell,table-row');
        check('css tables in text', () => text('css') === 'a\tb\nc\nd');
        const host = document.createElement('div'); host.innerHTML = '<span>light</span>'; document.body.append(host);
        const root = host.attachShadow({ mode: 'open' }); root.innerHTML = '<template><slot></slot></template><slot id=slot></slot>';
        check('slots skip templates', () => root.querySelector('#slot').assignedNodes().length === 1 && host.firstChild.assignedSlot === root.querySelector('#slot') && host.innerText === 'light');
        "#,
  );
}

#[test]
fn event_handler_properties_are_listeners_in_order() {
  checked_page(
    "<html><body><div id='d' onclick='throw Error(1)'></div><svg id='s'></svg></body></html>",
    r#"
        const d = document.getElementById('d');
        check('feature detection', () => 'oninput' in document && 'onclick' in d && 'onmousedown' in window && 'onclick' in document.getElementById('s') && !('onclick' in new Text('')));
        check('default null', () => d.onclick === null && document.oninput === null && window.onload === null);
        const order = [];
        d.addEventListener('click', () => order.push(1));
        d.onclick = () => order.push(2);
        d.addEventListener('click', () => order.push(3));
        d.onclick = () => order.push(4);
        d.dispatchEvent(new Event('click'));
        check('handler keeps its first place', () => order.join() === '1,4,3');
        d.onclick = null; order.length = 0; d.dispatchEvent(new Event('click'));
        check('null removes the handler', () => order.join() === '1,3' && d.onclick === null);
        d.onclick = () => false;
        const event = new Event('click', { cancelable: true });
        check('false return cancels', () => !d.dispatchEvent(event) && event.defaultPrevented);
        let windowCalls = 0; window.onresize = () => windowCalls++;
        __omappDispatch('window:resize', []);
        check('window handler', () => windowCalls === 1);
        check('preact style names', () => 'onclick' in d && !('onClick' in d));
        "#,
  );
}

#[test]
fn select_options_follow_selection_and_keyboard() {
  let (host, _) = checked_page(
    "<html><body><form id='f'><select id='s' name='fruit'><option value='a'>Apple</option><option>  Banana  split </option><optgroup label='g'><option value='c' disabled>Cherry</option><option value='d'>Date</option></optgroup></select><select id='m' multiple><option selected>x</option><option selected>y</option></select></form></body></html>",
    r#"
        const s = document.getElementById('s'), m = document.getElementById('m');
        check('classes', () => s instanceof HTMLSelectElement && s.options[0] instanceof HTMLOptionElement && s.querySelector('optgroup') instanceof HTMLOptGroupElement && Object.prototype.toString.call(s) === '[object HTMLSelectElement]');
        check('default first option', () => s.selectedIndex === 0 && s.value === 'a' && s.type === 'select-one' && s.length === 4 && s.options.length === 4);
        check('option fields', () => s.options[1].value === 'Banana split' && s.options[1].text === 'Banana split' && s.options[3].index === 3 && s.options[2].disabled && s.options[0].form === document.getElementById('f') && s.options[0].label === 'Apple');
        check(':checked default', () => document.querySelector('#s :checked') === s.options[0]);
        s.value = 'd';
        check('value setter', () => s.selectedIndex === 3 && s.options[3].selected && !s.options[0].selected && document.querySelector('#s :checked') === s.options[3]);
        s.selectedIndex = -1;
        check('selectedIndex -1', () => s.value === '' && s.selectedOptions.length === 0);
        s.options[1].selected = true;
        check('option.selected', () => s.value === 'Banana split' && s.selectedOptions[0] === s.options[1]);
        check('multiple', () => m.type === 'select-multiple' && m.selectedOptions.length === 2 && m.options.selectedIndex === 0);
        const extra = document.createElement('option'); extra.value = 'e'; extra.text = 'Egg';
        s.add(extra, 0);
        check('add before index', () => s.options[0] === extra && s.length === 5);
        s.remove(0);
        check('remove index', () => s.length === 4 && !extra.parentNode);
        check('Option constructor', () => { const o = new Option('Fig', 'f', true, true); return o.value === 'f' && o.text === 'Fig' && o.defaultSelected && o.selected; });
        s.value = 'a'; s.focus();
        const events = [];
        s.addEventListener('input', e => events.push('input:' + e.isTrusted + ':' + s.value));
        s.addEventListener('change', e => events.push('change:' + e.isTrusted + ':' + s.value));
        __omappDispatch('keydown', [], { key: 'ArrowDown' });
        __omappDispatch('keydown', [], { key: 'ArrowDown' });
        check('keyboard skips disabled options', () => events.join() === 'input:true:Banana split,change:true:Banana split,input:true:d,change:true:d');
        globalThis.selectId = s.options[3]._id;
        "#,
  );
  let host = host.borrow().store.clone();
  let host = host.borrow();
  let doc = &host.pages[&1].doc;
  let option = doc
    .nodes
    .iter()
    .position(|node| {
      node.tag == "option" && node.attrs.get("value").map(String::as_str) == Some("d")
    })
    .unwrap();
  assert!(omapp_runtime::dom::matches(
    doc,
    option,
    "select option:checked"
  ));
}

#[test]
fn removed_press_targets_are_released() {
  let (_, engine) = css_page("<body><div id=box><p>x</p></div></body>");
  engine.eval(r#"(() => {
        const box = document.getElementById('box'), at = { clientX: 1, clientY: 1, button: 0, buttons: 1 };
        __omappDispatch('pointerdown', [box.firstChild._id], at);
        __omappDispatch('pointerup', [box.firstChild._id], { ...at, buttons: 0 });
        __omappDispatch('pointermove', [document.body._id], { ...at, buttons: 0 });
        globalThis.gone = new WeakRef(box.firstChild);
        box.remove();
    })()"#, "test").unwrap();
  // Tasks of the press can hold the target for a while, so wait for them.
  let released = (0..150).any(|_| {
    std::thread::sleep(std::time::Duration::from_millis(20));
    engine.tick().unwrap();
    engine.collect_garbage();
    engine.call("__omappDomSweep", &["true"]).unwrap();
    engine.eval("gone.deref() === undefined", "test").unwrap() == "true"
  });
  assert!(released);
}

#[test]
fn native_presses_follow_the_browser_event_sequence() {
  checked_page(
    "<html><body><div id='a' tabindex='0'>a</div><input id='i'><div id='b'>b</div></body></html>",
    r#"
        const a = document.getElementById('a'), i = document.getElementById('i'), b = document.getElementById('b');
        const log = [];
        for (const type of ['pointerdown','mousedown','pointerup','mouseup','click','auxclick','contextmenu','dblclick','wheel']) a.addEventListener(type, e => log.push(type + ':' + e.button + ':' + e.buttons + ':' + e.detail + ':' + e.isTrusted + (e instanceof MouseEvent ? '' : '!')));
        const press = (target, button, detail = 1) => { __omappDispatch('pointerdown', [target._id], { clientX: 5, clientY: 6, button, buttons: 1 << [0, 2, 1][button], detail }); __omappDispatch('pointerup', [target._id], { clientX: 7, clientY: 9, button, buttons: 0 }); };
        press(a, 0);
        check('primary sequence', () => log.join() === 'pointerdown:0:1:0:true,mousedown:0:1:1:true,pointerup:0:0:0:true,mouseup:0:0:1:true,click:0:0:1:true');
        check('primary press focuses', () => document.activeElement === a);
        log.length = 0; press(a, 2);
        check('secondary sequence', () => log.join() === 'pointerdown:2:2:0:true,mousedown:2:2:1:true,contextmenu:2:2:0:true,pointerup:2:0:0:true,mouseup:2:0:1:true,auxclick:2:0:1:true');
        log.length = 0; press(a, 1);
        check('middle sequence', () => log.join().endsWith('mouseup:1:0:1:true,auxclick:1:0:1:true') && !log.join().includes('click:1:0:1:true,') && !log.join().includes('contextmenu'));
        log.length = 0; press(a, 0, 2);
        check('dblclick', () => log.at(-1) === 'dblclick:0:0:2:true');
        let fields;
        a.addEventListener('mousemove', e => fields = [e.pageX, e.offsetX, e.movementX, e.x, e.screenX, e instanceof MouseEvent]);
        __omappDispatch('pointermove', [a._id], { clientX: 10, clientY: 10, buttons: 0 });
        __omappDispatch('pointermove', [a._id], { clientX: 14, clientY: 10, buttons: 0 });
        check('mouse fields', () => fields.join() === '14,14,4,14,14,true');
        let cancel = false; a.addEventListener('wheel', e => { e.preventDefault(); cancel = e.defaultPrevented; });
        check('wheel', () => __omappDispatch('wheel', [a._id], { clientX: 1, clientY: 1, deltaY: 30 }) === false && cancel && log.at(-1).startsWith('wheel:') && log.at(-1).endsWith('!') === false);
        let passive = null; document.addEventListener('wheel', e => { e.preventDefault(); passive = e.defaultPrevented; });
        __omappDispatch('wheel', [b._id], { clientX: 1, clientY: 1, deltaY: 30 });
        check('document wheel listeners are passive', () => passive === false);
        i.focus();
        b.addEventListener('mousedown', e => e.preventDefault(), { once: true });
        press(b, 0);
        check('canceled mousedown keeps focus', () => document.activeElement === i);
        press(b, 0);
        check('press on plain content blurs', () => document.activeElement === document.body);
        check('script events are untrusted', () => !new MouseEvent('click').isTrusted);
        let late = null; const e = new Event('ping'); a.addEventListener('ping', ev => late = ev.currentTarget); a.dispatchEvent(e);
        check('currentTarget cleared after dispatch', () => late === a && e.currentTarget === null && e.target === a && e.eventPhase === 0);
        const host = document.createElement('div'); document.body.append(host); const inner = host.attachShadow({ mode: 'open' }).appendChild(document.createElement('span'));
        const shadowEvent = new Event('x', { bubbles: true, composed: true }); inner.dispatchEvent(shadowEvent);
        check('a composed event from a shadow tree keeps the host as its target', () => shadowEvent.target === host);
        const local = new Event('y'); inner.dispatchEvent(local);
        check('shadow target cleared after dispatch', () => local.target === null);
        "#,
  );
}

#[test]
fn checkbox_and_radio_activation_runs_before_listeners() {
  checked_page(
    "<html><body><input id='c' type='checkbox'><input id='r1' type='radio' name='g' checked><input id='r2' type='radio' name='g'><label id='l'>Label <input id='lc' type='checkbox'></label><label for='t' id='lt'>Text</label><input id='t'></body></html>",
    r#"
        const c = document.getElementById('c'), r1 = document.getElementById('r1'), r2 = document.getElementById('r2');
        const seen = [];
        c.addEventListener('click', () => seen.push('click:' + c.checked));
        c.addEventListener('input', e => seen.push('input:' + c.checked + ':' + e.bubbles));
        c.addEventListener('change', () => seen.push('change:' + c.checked));
        c.click();
        check('checked before listeners, then input and change', () => seen.join() === 'click:true,input:true:true,change:true' && c.checked);
        seen.length = 0;
        c.addEventListener('click', e => e.preventDefault(), { once: true });
        c.click();
        check('canceled click restores', () => seen.join() === 'click:false' && c.checked);
        check('checked does not write the attribute', () => !c.hasAttribute('checked') && !c.defaultChecked);
        r2.click();
        check('radio group', () => r2.checked && !r1.checked && r1.defaultChecked);
        r1.addEventListener('click', e => e.preventDefault(), { once: true });
        r1.click();
        check('canceled radio restores the group', () => r2.checked && !r1.checked);
        document.getElementById('l').click();
        check('label clicks its control', () => document.getElementById('lc').checked);
        document.getElementById('lt').click();
        check('label focuses a text control', () => document.activeElement === document.getElementById('t'));
        let tracked = null, writes = 0;
        const descriptor = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'checked');
        Object.defineProperty(c, 'checked', { configurable: true, get() { return descriptor.get.call(this); }, set(value) { writes++; descriptor.set.call(this, value); } });
        c.addEventListener('click', () => tracked = c.checked, { once: true });
        c.click();
        check('user toggles skip page setters, like React tracks', () => writes === 0 && tracked === false);
        const inner = document.createElement('span'), link = document.createElement('a');
        document.getElementById('l').append(inner);
        link.href = '#moved';
        link.append(document.createElement('b'));
        document.body.append(link);
        inner.dispatchEvent(new MouseEvent('click'));
        link.firstChild.dispatchEvent(new MouseEvent('click'));
        check('a click that does not bubble activates no ancestor', () => document.getElementById('lc').checked && location.hash === '');
        "#,
  );
}

#[test]
fn range_inputs_sanitize_slide_and_step() {
  let (host, engine) = checked_page(
    "<html><body><input id='r' type='range'></body></html>",
    r#"
        const r = document.getElementById('r'), values = [];
        check('default is the middle', () => r.value === '50' && r.valueAsNumber === 50);
        r.max = '1';
        values.push(r.getAttribute('max'), r.value);
        r.step = 'any'; values.push(r.value);
        r.value = 7; values.push(r.value);
        r.min = '-1'; r.step = '0.3'; r.value = '0.95'; values.push(r.value);
        r.value = 'abc'; values.push(r.value);
        check('min, max and step reflect and sanitize ' + values, () => values.join() === '1,1,0.5,1,0.8,-0.1');
        r.step = 'any'; r.min = '1'; r.max = '1e30';
        const any = ['1.6494845360824741', '3.999999999999999', '1.2e2', '0.0000001234', '1152921504606846976', '12345678901234567.5', ' 5', '-0'].map(v => (r.value = v, r.value));
        check('step any keeps 15 digits like Chrome ' + any, () => any.join() === '1.64948453608247,4,1.2e+2,1,1.15292150460684697e+18,1.23456789012346e+16,5e+29,1');
        "#,
  );
  let id: usize = engine
    .eval("document.getElementById('r')._id", "test")
    .unwrap()
    .parse()
    .unwrap();
  host
    .borrow()
    .store
    .borrow_mut()
    .state(1)
    .geometry
    .mirror
    .insert(id, [0., 0., 116., 16.]);
  engine.eval(r#"
        const r = document.getElementById('r'), seen = [];
        r.removeAttribute('min'); r.removeAttribute('max'); r.removeAttribute('step'); r.value = '50';
        r.addEventListener('input', () => seen.push('input:' + r.value));
        r.addEventListener('change', () => seen.push('change:' + r.value));
        __omappLayout();
        __omappDispatch('pointerdown', [r._id], { clientX: 38, clientY: 8, button: 0, buttons: 1 });
        __omappDispatch('pointermove', [r._id], { clientX: 83, clientY: 8, buttons: 1 });
        __omappDispatch('pointerup', [r._id], { clientX: 83, clientY: 8, button: 0, buttons: 0 });
        if (seen.join() !== 'input:30,input:75,change:75' || document.activeElement !== r) throw Error('Drag ' + seen);
        seen.length = 0;
        for (const key of ['ArrowRight', 'PageDown', 'Home', 'Home', 'End']) __omappDispatch('keydown', [], { key });
        if (seen.join() !== 'input:76,change:76,input:66,change:66,input:0,change:0,input:100,change:100') throw Error('Keys ' + seen);
    "#, "test").unwrap();
}

#[test]
fn file_lists_and_input_type_changes_like_chrome() {
  checked_page(
    "<html><body><form id=fm><input id=f name=f type=file></form><input id=t value=12345></body></html>",
    r#"
        const f = document.getElementById('f'), t = document.getElementById('t'), dt = new DataTransfer();
        dt.items.add(new File(['abc'], 'a.txt')); dt.items.add(new File(['d'], 'b.txt'));
        const list = dt.files;
        check('FileList', () => list instanceof FileList && list === dt.files && !Array.isArray(list) && String(list) === '[object FileList]' && list.length === 2 && list.item(1).name === 'b.txt' && list.item(2) === null && [...list].length === 2);
        let illegal; try { new FileList(); } catch (e) { illegal = e.name; }
        check('no FileList constructor', () => illegal === 'TypeError');
        check('empty files', () => f.files instanceof FileList && f.files.length === 0 && f.files === f.files);
        f.files = list;
        check('files setter', () => f.files === list && f.value === 'C:\\fakepath\\a.txt');
        dt.items.add(new File([''], 'c.txt'));
        check('live list', () => f.files.length === 3);
        let typed; try { f.files = []; } catch (e) { typed = e.name; }
        f.files = null;
        check('setter types', () => typed === 'TypeError' && f.files === list);
        const clone = f.cloneNode();
        check('a clone has a new list of the files', () => clone.files !== list && clone.files.length === 3 && clone.value === 'C:\\fakepath\\a.txt');
        document.getElementById('fm').reset();
        check('reset empties the list', () => list.length === 0 && f.value === '' && !new FormData(document.getElementById('fm')).get('f').name);
        f.files = clone.files; f.type = 'text';
        check('a text type has no files and no fake path', () => f.files === null && f.value === '');
        f.type = 'file';
        check('files go with the file type', () => f.files.length === 0);
        f.files = clone.files; f.value = '';
        check('clearing the value empties the list', () => clone.files.length === 0 && f.value === '');
        t.setSelectionRange(1, 3, 'backward'); t.type = 'password';
        check('selection stays between text types', () => t.selectionStart === 1 && t.selectionEnd === 3);
        t.type = 'number'; t.type = 'text';
        check('a type that gains the selection API starts at 0', () => t.selectionStart === 0 && t.selectionEnd === 0 && t.selectionDirection === 'none');
        "#,
  );
}

#[test]
fn focus_editing_fonts_and_xml_follow_the_standard() {
  checked_page(
    "<html><body><button id=b1>1</button><x-host id=h><button id=light>light</button></x-host><button id=b3>3</button><textarea id=t></textarea><svg viewBox='0 0 10 10'><text>a&nbsp;b</text><foreignObject><div>x<br>y</div></foreignObject></svg></body></html>",
    r#"
        const $ = id => document.getElementById(id), root = $('h').attachShadow({ mode: 'open' }), order = [];
        root.innerHTML = '<button id=inner>inner</button><slot></slot>';
        $('b1').focus();
        for (let i = 0; i < 4; i++) { __omappDispatch('keydown', [], { key: 'Tab', code: 'Tab' }); order.push(root.activeElement?.id ?? document.activeElement.id); }
        check('tab enters slots', () => order.join() === 'inner,light,b3,t');
        const t = $('t'), key = (name, options = {}) => __omappDispatch('keydown', [], { key: name, code: name, ...options }), edits = [];
        t.focus();
        for (const value of ['ab👨‍👩‍👧', 'xé', 'a🇫🇷🇩🇪', '🇫🇷'.repeat(40), 'q🏳️‍🌈']) { t.value = value; t.setSelectionRange(value.length, value.length); key('Backspace'); edits.push(t.value); }
        t.value = '🇫🇷🇩🇪x'; t.setSelectionRange(0, 0); key('Delete'); edits.push(t.value);
        const mac = navigator.platform.includes('Mac');
        t.value = 'foo  bar  '; t.setSelectionRange(10, 10); key('Backspace', { altKey: mac, ctrlKey: !mac }); edits.push(t.value);
        t.value = '  foo bar'; t.setSelectionRange(0, 0); key('Delete', { altKey: mac, ctrlKey: !mac }); edits.push(t.value);
        check('graphemes and words', () => JSON.stringify(edits) === JSON.stringify(['ab', 'x', 'a🇫🇷', '🇫🇷'.repeat(39), 'q', '🇩🇪x', 'foo  ', ' bar']));
        const data = new FontFace('X', new Uint8Array([0, 1, 2, 3]).buffer), url = new FontFace('Y', 'url(y.woff2)');
        check('font data loads', () => data.status === 'error' && url.status === 'unloaded');
        const xml = new XMLSerializer();
        check('xml', () => xml.serializeToString(document.querySelector('svg')) === '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><text>a b</text><foreignObject><div xmlns="http://www.w3.org/1999/xhtml">x<br />y</div></foreignObject></svg>' && xml.serializeToString(document.createTextNode('a <&>')) === 'a &lt;&amp;&gt;');
        check('xml attributes', () => { const div = document.createElement('div'); div.setAttribute('title', '"\n'); return xml.serializeToString(div) === '<div xmlns="http://www.w3.org/1999/xhtml" title="&quot;&#10;"></div>'; });
        "#,
  );
}

#[test]
fn focus_follows_focusability_removal_and_shadow_roots() {
  checked_page(
    "<html><body><div id='plain'>x</div><a id='link' href='#x'>l</a><a id='nolink'>n</a><button id='b'>b</button><div id='tab' tabindex='2'></div><div id='host'></div><input id='first' tabindex='1'></body></html>",
    r#"
        const $ = id => document.getElementById(id);
        $('plain').focus();
        check('non-focusable ignored', () => document.activeElement === document.body);
        check('link tabIndex', () => $('link').tabIndex === 0 && $('nolink').tabIndex === 0 && $('plain').tabIndex === -1 && $('b').tabIndex === 0);
        $('link').focus();
        check('link focus', () => document.activeElement === $('link'));
        const detached = document.createElement('button'); detached.focus();
        check('detached ignored', () => document.activeElement === $('link'));
        const events = [];
        $('b').focus();
        $('b').addEventListener('blur', () => events.push('blur'));
        $('b').addEventListener('focusout', () => events.push('focusout'));
        $('b').remove();
        check('removal blurs to body', () => document.activeElement === document.body && events.join() === 'blur,focusout');
        let key = false; document.addEventListener('keydown', () => key = true);
        __omappDispatch('keydown', [], { key: 'x' });
        check('document keydown after removal', () => key);
        const root = $('host').attachShadow({ mode: 'open' }); root.innerHTML = '<input id="inner">';
        root.firstChild.focus();
        check('activeElement retargets to the host', () => document.activeElement === $('host') && root.activeElement === root.firstChild);
        $('host').remove();
        check('removing a host blurs', () => document.activeElement === document.body);
        document.insertBefore(document.createComment('first'), document.documentElement);
        const order = [], top = document.childNodes, kinds = [...top].map(node => node.nodeType).join();
        for (let n = 0; n < 4; n++) { __omappDispatch('keydown', [], { key: 'Tab' }); order.push(document.activeElement.id); }
        check('tab order', () => order.join() === 'first,tab,link,first');
        check('tab keeps node lists in order', () => kinds === '8,1' && [...top].map(node => node.nodeType).join() === kinds);
        const link = document.head.appendChild(document.createElement('link')); link.rel = 'stylesheet';
        link.getBoundingClientRect();
        check('a link without a stylesheet has no sheet', () => link.sheet === null);
        __omappDispatch('keydown', [], { key: 'Tab', shiftKey: true });
        check('shift tab', () => document.activeElement.id === 'link');
        "#,
  );
}

#[test]
fn form_values_steps_and_checks_like_chrome() {
  let (_, engine) = checked_page(
    "<body><form id=f><select name=s><option value='' disabled selected>Pick</option><option>a</option></select><input name=t list=dl><div id=dl></div><datalist id=real><div><input id=barred required></div></datalist></form></body>",
    r#"
        const $ = id => document.getElementById(id), input = (type, attrs = {}) => { const node = Object.assign(document.createElement('input'), { type }); for (const [name, value] of Object.entries(attrs)) node.setAttribute(name, value); return node; };
        check('disabled options are not sent', () => [...new FormData($('f')).keys()].join() === 't');
        check('only a datalist is a list', () => $('f').t.list === null && ($('f').t.setAttribute('list', 'real'), $('f').t.list === $('real')));
        check('a datalist ancestor bars validation', () => !$('barred').willValidate && $('barred').checkValidity());
        const m = input('month'); m.value = '1969-12';
        check('months before 1970', () => m.valueAsNumber === -1 && m.valueAsDate.toISOString() === '1969-12-01T00:00:00.000Z' && (m.stepDown(), m.value === '1969-11') && (m.valueAsNumber = -0.5, m.value === '1969-12') && (m.valueAsNumber = 1.5, m.value === '1970-03'));
        const w = input('week'), week = time => ((w.valueAsNumber = time), w.value);
        check('the week of any time', () => [week(Date.UTC(2024, 0, 3, 12)), week(Date.UTC(2021, 0, 1)), week(Date.UTC(2024, 0, 1) - 1)].join() === '2024-W01,2020-W53,2023-W52');
        const l = input('datetime-local'), local = value => ((l.value = value), l.value);
        check('normalized local times', () => [local('2024-01-01T10:00:00'), local('2024-01-01T10:00:00.120'), local('2024-01-01 10:00:05.5')].join() === '2024-01-01T10:00,2024-01-01T10:00:00.12,2024-01-01T10:00:05.5');
        const n = input('number', { min: 0, max: 10, step: 4 }), step = (value, method, count = 1) => { n.value = value; n[method](count); return n.value; };
        check('steps like chrome', () => [step('100', 'stepUp'), step('-3', 'stepDown'), step('13', 'stepUp'), step('9', 'stepUp', 3), step('5', 'stepUp', 0), step('', 'stepDown')].join() === '100,0,8,9,5,0');
        check('crossed limits do not step', () => (n.setAttribute('min', '11'), step('5', 'stepUp') === '5'));
        check('decimal steps', () => { const d = input('number', { step: '0.1' }); d.value = '0.3'; d.stepUp(); return d.value === '0.4'; });
        check('values like chrome', () => (input('email', { multiple: '', value: ' a@b.c , d@e.f ' }).value === 'a@b.c,d@e.f') && input('number', { value: '1e400' }).value === '');
        check('a file input takes only an empty value', () => { try { input('file').value = 'x'; } catch (e) { return e.name === 'InvalidStateError'; } });
        check('requestSubmit checks the type first', () => { try { $('f').requestSubmit(document.createElement('div')); } catch (e) { return e instanceof TypeError; } });
        check('selectedIndex is a long', () => { const s = $('f').s; s.selectedIndex = 1.7; return s.selectedIndex === 1; });
        check('add() needs a reference in the select', () => { try { $('f').s.add(new Option('x'), $('dl')); } catch (e) { return e.name === 'NotFoundError' && $('f').s.length === 2; } });
        const text = input('text', { value: 'hello' }); document.body.append(text);
        text.setSelectionRange(1, 3, 'backward'); text.selectionStart = 2;
        check('selectionStart keeps the direction', () => text.selectionDirection === 'backward' && text.selectionEnd === 3 && (text.selectionEnd = 4, text.selectionDirection === 'backward'));
        check('selectionStart is unsigned', () => (text.selectionStart = -1, text.selectionStart === 5 && text.selectionEnd === 5));
        const picker = document.createElement('select'); picker.innerHTML = '<option>a<option>b<option id=last>c'; document.body.append(picker);
        picker.querySelector('#last').setAttribute('selected', ''); picker.focus(); __omappDispatch('keydown', [], { key: 'ArrowDown' });
        check('keys start at the selected option', () => picker.value === 'c');
        const limit = input('text', { maxlength: '-1' }); document.body.append(limit); limit.focus(); __omappInput('abc');
        check('an invalid maxlength is no limit', () => !limit.validity.tooLong);
        globalThis.selects = 0; text.setSelectionRange(0, 0); setTimeout(() => { text.addEventListener('select', () => selects++); text.setRangeText('XY', 1, 3); });
        "#,
  );
  for _ in 0..10 {
    engine.tick().unwrap();
  }
  assert_eq!(engine.eval("selects", "test").unwrap(), "0");
}

#[test]
fn enter_activates_input_buttons_like_chrome() {
  checked_page(
    "<body><form id=f><input id=t><input type=button id=b><input type=submit id=s1><input type=submit id=s2><input type=reset id=r></form><input type=button id=lone></body>",
    r#"
        const $ = id => document.getElementById(id), log = [];
        document.addEventListener('click', e => log.push('click:' + e.target.id), true);
        document.addEventListener('submit', e => { log.push('submit:' + e.submitter?.id); e.preventDefault(); }, true);
        const enter = id => { $(id).focus(); __omappDispatch('keydown', [], { key: 'Enter', code: 'Enter', keyCode: 13 }); __omappDispatch('keyup', [], { key: 'Enter', code: 'Enter', keyCode: 13 }); return log.splice(0).join(); };
        check('button', () => enter('b') === 'click:b');
        check('second submit button', () => enter('s2') === 'click:s2,submit:s2');
        check('reset button', () => enter('r') === 'click:r');
        check('button outside a form', () => enter('lone') === 'click:lone');
        check('text field submits with the default button', () => enter('t') === 'click:s1,submit:s1');
        "#,
  );
}

#[test]
fn text_fields_limit_typing_to_maxlength_and_one_line() {
  checked_page(
    "<body><input id=a maxlength=3><input id=b><textarea id=c maxlength=4></textarea></body>",
    r#"
        const $ = id => document.getElementById(id), log = [];
        document.addEventListener('input', e => log.push(e.target.id + ':' + e.data));
        $('a').focus(); __omappInput('ab'); __omappInput('cd'); __omappInput('e');
        check('maxlength cuts typing: ' + log, () => $('a').value === 'abc' && log.splice(0).join() === 'a:ab,a:c');
        $('a').select(); __omappInput('wxyz');
        check('a selection makes room', () => $('a').value === 'wxy');
        $('b').focus(); __omappInput('x\r\ny\nz');
        check('line breaks become spaces in an input', () => $('b').value === 'x y z' && log.at(-1) === 'b:x y z');
        $('c').focus(); __omappInput('ab\ncdef');
        check('a textarea keeps line breaks within maxlength', () => $('c').value === 'ab\nc');
        $('c').setSelectionRange(1, 1);
        check('a copy without a selection writes nothing', () => __omappEdit('copy') === 'null' && __omappEdit('cut') === 'null' && $('c').value === 'ab\nc');
        "#,
  );
}

#[test]
fn style_values_cannot_add_declarations() {
  checked_page(
    "<body><div id=d></div></body>",
    r#"
        const style = document.getElementById('d').style, set = (name, value) => { style.cssText = ''; style.setProperty(name, value); return style.cssText; };
        check('a semicolon', () => (style.color = 'red; background: blue', style.cssText === '') && set('color', 'red;background:blue') === '');
        check('a priority in the value', () => set('margin', '1px !important') === '' && set('--x', 'a !important') === '');
        check('custom properties', () => set('--x', 'a; color: red') === '' && set('--x', 'a)') === '' && set('--x', 'f(a;b)') === '--x: f(a;b);' && set('--x', '"a;b"') === '--x: "a;b";' && set('--x', 'a /* ; */ b') === '--x: a /* ; */ b;');
        check('nested semicolons', () => set('background-image', 'url("data:image/png;base64,AAAA")') !== '' && set('content', '";"') === 'content: ";";');
        "#,
  );
}

#[test]
fn text_controls_commit_change_on_blur_and_enter_and_forms_submit() {
  checked_page(
    "<html><body><form id='f'><input id='i' name='q' value='start' required pattern='[a-z]+'><textarea id='t' name='t'>hello</textarea><input type='email' id='e' name='e'><button id='go'>Go</button><button id='clear' type='reset'>Reset</button></form><input id='other'></body></html>",
    r#"
        const $ = id => document.getElementById(id), i = $('i'), t = $('t'), f = $('f');
        check('textarea class', () => t instanceof HTMLTextAreaElement && !(t instanceof HTMLInputElement) && !(i instanceof HTMLTextAreaElement) && t.type === 'textarea');
        i.value = 'abc';
        check('value is not the attribute', () => i.getAttribute('value') === 'start' && i.defaultValue === 'start' && i.value === 'abc');
        check('textarea default value', () => t.value === 'hello' && t.defaultValue === 'hello');
        const changes = [];
        i.addEventListener('change', e => changes.push('i:' + i.value + ':' + e.isTrusted));
        t.addEventListener('change', () => changes.push('t:' + t.value));
        i.focus(); __omappInput('x');
        check('no change while editing', () => changes.length === 0);
        $('other').focus();
        check('change on blur', () => changes.join() === 'i:abcx:true');
        $('other').focus(); t.focus(); t.setSelectionRange(5, 5); __omappInput('!'); t.blur();
        check('textarea change on blur ' + changes, () => changes.at(-1) === 't:hello!');
        const submits = [];
        f.addEventListener('submit', e => { submits.push(e.submitter?.id ?? null); e.preventDefault(); });
        i.focus(); i.value = 'abcy'; i._edited = true;
        __omappDispatch('keydown', [], { key: 'Enter' });
        check('enter commits and submits with the default button', () => changes.at(-1) === 'i:abcy:true' && submits.join() === 'go');
        check('validity', () => i.validity.valid && i.willValidate && i.checkValidity());
        i.value = 'ABC';
        check('pattern', () => i.validity.patternMismatch && !i.checkValidity() && i.validationMessage !== '');
        i.value = '';
        check('required', () => i.validity.valueMissing && !f.checkValidity());
        $('e').value = 'nope';
        check('email', () => $('e').validity.typeMismatch);
        i.setCustomValidity('custom');
        check('custom validity', () => i.validity.customError && i.validationMessage === 'custom');
        i.setCustomValidity(''); i.value = 'ok'; $('e').value = 'a@b.co';
        let invalid = 0; i.addEventListener('invalid', () => invalid++);
        submits.length = 0; f.requestSubmit();
        check('requestSubmit fires submit', () => submits.join() === '' && submits.length === 1);
        i.value = ''; submits.length = 0; f.requestSubmit();
        check('invalid forms do not submit', () => submits.length === 0 && invalid === 1);
        i.value = 'ok'; submits.length = 0; $('go').click();
        check('button submits', () => submits.join() === 'go');
        submits.length = 0; f.submit();
        check('submit() skips the event', () => submits.length === 0);
        $('clear').click();
        check('reset button restores defaults', () => i.value === 'start' && t.value === 'hello' && $('e').value === '');
        check('form data', () => { i.value = 'q1'; const data = new FormData(f); return data.get('q') === 'q1' && data.get('t') === 'hello' && !data.has('go'); });
        "#,
  );
}

#[test]
fn load_events_and_ready_state_follow_the_page_lifecycle() {
  let (_, engine) = checked_page(
    "<html><body></body></html>",
    r#"
        globalThis.lifecycle = [document.readyState];
        document.addEventListener('readystatechange', () => lifecycle.push(document.readyState));
        document.addEventListener('DOMContentLoaded', e => lifecycle.push('DOMContentLoaded:' + e.isTrusted));
        window.onload = () => lifecycle.push('load');
        __omappLoaded();
        check('interactive first', () => lifecycle.join() === 'loading,interactive,DOMContentLoaded:true');
        "#,
  );
  for _ in 0..20 {
    engine.tick().unwrap();
  }
  assert_eq!(
    engine.eval("lifecycle.join()", "test").unwrap(),
    "loading,interactive,DOMContentLoaded:true,complete,load"
  );
  assert_eq!(
    engine
      .eval("const [entry] = performance.getEntriesByType('navigation'); [entry.entryType, entry.type, entry.domContentLoadedEventEnd >= entry.domInteractive, entry.loadEventEnd >= entry.loadEventStart, entry.duration === entry.loadEventEnd].join()", "test")
      .unwrap(),
    "navigation,navigate,true,true,true"
  );
}

#[test]
fn events_trust_errors_listener_signals_and_shadow_paths() {
  checked_page(
    "<html><body><form id='f'><input id='cb' type='checkbox'></form></body></html>",
    r#"
        const log = [], cb = document.getElementById('cb'), f = document.getElementById('f');
        for (const type of ['click', 'input', 'change', 'submit', 'reset', 'invalid']) f.addEventListener(type, e => log.push(type + ':' + e.isTrusted), true);
        cb.click(); f.requestSubmit(); f.reset(); cb.required = true; cb.checkValidity();
        check('engine events are trusted and script clicks are not', () => log.join() === 'click:false,input:true,change:true,submit:true,reset:true,invalid:true');
        let trusted; cb.addEventListener('change', e => { if (e.isTrusted) { trusted = e; } });
        cb.click(); log.length = 0; cb.dispatchEvent(trusted);
        check('dispatchEvent makes events untrusted', () => log.join() === 'change:false' && !trusted.isTrusted);
        cb.indeterminate = true; cb.addEventListener('click', e => e.preventDefault(), { once: true }); cb.click();
        check('a canceled click restores indeterminate', () => cb.indeterminate);
        const errors = [];
        addEventListener('error', e => { errors.push(e.error.message); e.preventDefault(); if (e.error.message === 'first') throw Error('nested'); });
        cb.addEventListener('boom', () => { throw Error('first'); }); cb.dispatchEvent(new Event('boom'));
        reportError(Error('second'));
        check('listener errors reach window error listeners once', () => errors.join() === 'first,second');
        const ctrl = new AbortController(); let hits = 0; const fn = () => hits++;
        cb.addEventListener('w', fn, { signal: ctrl.signal }); cb.removeEventListener('w', fn); cb.addEventListener('w', fn); ctrl.abort(); cb.dispatchEvent(new Event('w'));
        check('abort removes only its own listener', () => hits === 1);
        const host = document.createElement('div'), open = document.createElement('div'); document.body.append(host, open);
        const inner = document.createElement('span'); host.attachShadow({ mode: 'closed' }).append(inner);
        let path; document.addEventListener('y', e => { path = e.composedPath(); });
        inner.dispatchEvent(new Event('y', { bubbles: true, composed: true }));
        check('composedPath hides closed trees', () => path[0] === host && path.length === 5);
        const root = open.attachShadow({ mode: 'open' }), a = document.createElement('i'), b = document.createElement('b'); root.append(a, b);
        let seen = 'none', inside; root.addEventListener('mouseover', e => { inside = e.relatedTarget; }); document.addEventListener('mouseover', e => { seen = e.relatedTarget; });
        const over = new MouseEvent('mouseover', { bubbles: true, composed: true, relatedTarget: b }); a.dispatchEvent(over);
        check('relatedTarget in the same tree stops at the shadow root', () => inside === b && seen === 'none' && over.relatedTarget === null);
        b.dispatchEvent(new MouseEvent('mouseover', { bubbles: true, composed: true, relatedTarget: cb }));
        check('relatedTarget outside the tree passes', () => seen === cb);
        const d = document.createElement('div'); d.setAttribute('hidden', 'until-found');
        const mo = new MutationObserver(() => {}); mo.observe(d, { attributes: true });
        check('toggleAttribute keeps a present attribute', () => d.toggleAttribute('hidden', true) && d.getAttribute('hidden') === 'until-found' && mo.takeRecords().length === 0);
        "#,
  );
}

#[test]
fn form_controls_keep_radio_groups_values_and_clones() {
  checked_page(
    "<html><body><form id='f'><input type=radio name=r value=1 checked><input type=radio name=r value=2 checked><select id=s name=s><option>a</option><option>b</option></select></form></body></html>",
    r#"
        const f = document.getElementById('f'), [r1, r2] = f.querySelectorAll('[type=radio]');
        check('the last parsed checked radio wins', () => !r1.checked && r2.checked && !r1.matches(':checked') && [...new FormData(f)].map(e => e.join('=')).join('&') === 'r=2&s=a');
        r1.checked = true; r2.removeAttribute('checked'); r2.setAttribute('checked', '');
        check('the checked attribute checks a clean radio', () => r2.checked && !r1.checked);
        r1.checked = true; f.reset(); check('reset restores the group', () => r2.checked && !r1.checked);
        const c = document.createElement('input'); c.type = 'checkbox'; c.checked = false; c.defaultChecked = true;
        check('the checked attribute leaves a dirty checkbox', () => !c.checked);
        const i = document.createElement('input'); i.value = 'a\nb'; check('text values drop newlines', () => i.value === 'ab' && i.selectionStart === 2 && i.selectionEnd === 2);
        i.type = 'number'; i.value = 'abc'; check('number values sanitize', () => i.value === '');
        i.type = 'email'; i.value = ' a@b.c '; check('email values trim', () => i.value === 'a@b.c');
        i.type = 'text'; i.value = 'typed'; const t = document.createElement('textarea'); t.value = 'note';
        c.checked = true; const o = document.createElement('option'); o.selected = true;
        check('clones keep form state', () => i.cloneNode().value === 'typed' && t.cloneNode().value === 'note' && c.cloneNode().checked && o.cloneNode().selected);
        const s = document.getElementById('s'); s.value = 'zzz';
        check('an unknown value selects nothing', () => s.selectedIndex === -1);
        s.append(new Option('c')); check('new options select the first again', () => s.selectedIndex === 0);
        "#,
  );
}

#[test]
fn text_field_selection_follows_chrome_on_value_writes_and_tab_focus() {
  checked_page(
    "<html><body><button id=s>s</button><input id=a value=hello><textarea id=t>abc def</textarea><input id=n type=number value=12><div contenteditable id=ce>x</div><input id=d value=xyz></body></html>",
    r#"
        const $ = id => document.getElementById(id), sel = el => [el.selectionStart, el.selectionEnd].join();
        const a = $('a'), t = $('t');
        check('a fresh field has its caret at the start', () => sel(a) === '0,0' && sel(t) === '0,0');
        a.value = a.value; t.value = t.value;
        check('the same value keeps the caret', () => sel(a) === '0,0' && sel(t) === '0,0');
        $('d').defaultValue = 'longer'; check('a new default value keeps the caret', () => $('d').value === 'longer' && sel($('d')) === '0,0');
        a.value = 'other'; check('a new value puts the caret at the end', () => sel(a) === '5,5');
        a.setSelectionRange(1, 2); t.setSelectionRange(1, 2); $('s').focus(); a.focus();
        check('script focus keeps the selection', () => sel(a) === '1,2');
        $('s').focus();
        const seen = []; a.addEventListener('focus', () => seen.push(sel(a)));
        __omappDispatch('keydown', [], { key: 'Tab' });
        check('tab into an input selects all', () => document.activeElement === a && sel(a) === '0,5' && seen.join() === '0,5');
        __omappDispatch('keydown', [], { key: 'Tab' });
        check('tab into a textarea keeps its selection', () => document.activeElement === t && sel(t) === '1,2');
        __omappDispatch('keydown', [], { key: 'Tab' });
        check('tab into a number input selects all', () => document.activeElement === $('n') && $('n')._start === 0 && $('n')._end === 2);
        __omappDispatch('keydown', [], { key: 'Tab', shiftKey: true }); __omappDispatch('keydown', [], { key: 'Tab', shiftKey: true });
        check('shift tab back selects all again', () => document.activeElement === a && sel(a) === '0,5');
        const form = document.createElement('form'); form.innerHTML = '<input value=start>'; document.body.append(form);
        const reset = form.firstChild; reset.value = 'typed text'; reset.setSelectionRange(1, 2); form.reset();
        check('reset puts the caret at the end', () => reset.value === 'start' && sel(reset) === '5,5');
        form.innerHTML = '<input value=abc><input value=abc><textarea>abc</textarea><input>';
        const [same, dirty, area, fresh] = form.children; dirty.value = 'abc';
        for (const field of [same, dirty, area]) field.setSelectionRange(1, 2);
        fresh.defaultValue = 'abc'; form.reset();
        check('reset keeps the selection when the value stays', () => [same, dirty, area].every(field => sel(field) === '1,2') && fresh.value === 'abc' && sel(fresh) === '0,0');
        "#,
  );
}

#[test]
fn contenteditable_typing_edits_text_nodes_and_splits_paragraphs() {
  checked_page(
    "<html><body><div id='e' contenteditable='true'>ab</div></body></html>",
    r#"
        const e = document.getElementById('e'), text = e.firstChild;
        e.focus(); getSelection().collapse(text, 2);
        const types = [];
        e.addEventListener('beforeinput', ev => types.push('before:' + ev.inputType));
        e.addEventListener('input', ev => types.push(ev.inputType));
        __omappInput('c');
        check('typing extends the text node', () => e.firstChild === text && text.data === 'abc' && e.childNodes.length === 1 && getSelection().focusNode === text && getSelection().focusOffset === 3);
        __omappDispatch('keydown', [], { key: 'Enter' });
        check('enter adds a div line', () => e.innerHTML === 'abc<div><br></div>' && types.includes('insertParagraph'));
        __omappInput('d');
        check('typing fills the new line', () => e.innerHTML === 'abc<div>d</div>');
        getSelection().collapse(text, 1);
        __omappDispatch('keydown', [], { key: 'Enter' });
        check('enter splits text ' + e.innerHTML, () => e.innerHTML === 'a<div>bc</div><div>d</div>');
        "#,
  );
}

#[test]
fn focus_visible_follows_the_input_modality() {
  let (_, engine) = css_page(
    "<html><head><style>:focus-visible{color:red}</style></head><body><button id=b>b</button><input id=i><button id=c>c</button></body></html>",
  );
  engine.eval(r#"
        const b = document.getElementById('b'), i = document.getElementById('i'), c = document.getElementById('c');
        const down = node => __omappDispatch('pointerdown', [node._id], { pointerId: 1, pointerType: 'mouse', clientX: 1, clientY: 1, button: 0 });
        const up = node => __omappDispatch('pointerup', [node._id], { pointerId: 1, pointerType: 'mouse', clientX: 1, clientY: 1, button: 0 });
        b.focus();
        if (!b.matches(':focus-visible') || getComputedStyle(b).color !== 'rgb(255, 0, 0)') throw Error('Script focus before any input');
        down(c); up(c);
        if (document.activeElement !== c || c.matches(':focus-visible') || !c.matches(':focus') || getComputedStyle(c).color === 'rgb(255, 0, 0)') throw Error('Mouse focus on a button');
        b.focus();
        if (b.matches(':focus-visible')) throw Error('Script focus after a click');
        down(i); up(i);
        if (!i.matches(':focus-visible')) throw Error('Text inputs always show focus');
        down(c); up(c);
        __omappDispatch('keydown', [], { key: 'a', code: 'KeyA' });
        if (!c.matches(':focus-visible')) throw Error('A key shows the focus');
        b.focus();
        if (!b.matches(':focus-visible') || c.matches(':focus-visible')) throw Error('Script focus after a key');
    "#, "test").unwrap();
}

#[test]
fn script_focus_in_a_press_keeps_the_last_focus_modality() {
  let (_, engine) = css_page(
    "<html><body><div id=d tabindex=-1>d</div><button id=c>c</button><p id=p>p</p><input id=r type=range></body></html>",
  );
  engine.eval(r#"
        const $ = id => document.getElementById(id);
        const press = node => { __omappDispatch('pointerdown', [node._id], { pointerId: 1, pointerType: 'mouse', clientX: 1, clientY: 1, button: 0 }); __omappDispatch('pointerup', [node._id], { pointerId: 1, pointerType: 'mouse', clientX: 1, clientY: 1, button: 0 }); };
        $('d').addEventListener('pointerdown', () => $('d').focus());
        $('p').addEventListener('pointerdown', event => { event.preventDefault(); $('r').focus(); });
        press($('d'));
        if (document.activeElement !== $('d') || !$('d').matches(':focus-visible')) throw Error('Focus in a press before any mouse focus');
        press($('c'));
        press($('d'));
        if (document.activeElement !== $('d') || $('d').matches(':focus-visible')) throw Error('Focus in a press after a mouse focus');
        __omappDispatch('keydown', [], { key: 'a', code: 'KeyA' });
        press($('p'));
        if (document.activeElement !== $('r') || !$('r').matches(':focus-visible')) throw Error('Focus in a press after a key');
    "#, "test").unwrap();
}

#[test]
fn presses_and_labels_set_the_focus_modality_like_chrome() {
  let (_, engine) = css_page(
    "<html><body><button id=a>a</button><button id=b>b</button><p id=p>p</p><p id=x>x</p><label id=l>label <input id=c type=checkbox></label></body></html>",
  );
  engine.eval(r#"
        const $ = id => document.getElementById(id), shown = id => document.activeElement === $(id) && $(id).matches(':focus-visible');
        const send = (name, node) => __omappDispatch(name, [node._id], { pointerId: 1, pointerType: 'mouse', clientX: 1, clientY: 1, button: 0 });
        const click = node => { send('pointerdown', node); send('pointerup', node); __omappDispatch('click', [node._id], { clientX: 1, clientY: 1, button: 0, detail: 1 }); };
        const key = key => __omappDispatch('keydown', [], { key, code: key });
        $('x').addEventListener('pointerdown', event => event.preventDefault());
        click($('a')); key('ArrowDown'); click($('l'));
        if (document.activeElement !== $('c') || $('c').matches(':focus-visible')) throw Error('A label click after a key');
        click($('a')); key('x'); click($('p')); $('b').focus();
        if ($('b').matches(':focus-visible')) throw Error('Script focus after a press on text');
        click($('a')); key('x'); click($('x')); $('b').focus();
        if (!shown('b')) throw Error('Script focus after a canceled press keeps the key');
        $('a').focus(); key('Tab'); click($('b'));
        if (!shown('b')) throw Error('A press on the element of a Tab keeps its ring');
        $('a').focus(); $('a').blur(); click($('x')); key('Tab');
        if (document.activeElement !== $('c')) throw Error('Tab after a canceled press starts after it');
        click($('a')); key('a'); click($('a'));
        if (!shown('a')) throw Error('A press on the focused element keeps the key');
        $('b').focus();
        if (!shown('b')) throw Error('Script focus after a press on the focused element');
        $('l').focus();
        if (document.activeElement !== $('c')) throw Error('A label gives the focus to its control');
    "#, "test").unwrap();
}

#[test]
fn shift_arrows_do_not_scroll_like_chrome() {
  let (_, engine) = css_page("<html><body><p>p</p></body></html>");
  engine.eval(r#"
        const calls = [];
        document.scrollingElement.scrollBy = options => calls.push(Object.keys(options)[0]);
        for (const [key, shiftKey] of [['ArrowRight', true], ['ArrowDown', true], ['PageDown', true], ['ArrowRight', false], [' ', true]]) __omappDispatch('keydown', [], { key, code: key, shiftKey });
        if (calls.join() !== 'left,top') throw Error('scrolls: ' + calls.join());
    "#, "test").unwrap();
}

#[test]
fn tab_goes_on_from_the_last_press_or_removed_focus() {
  let (_, engine) = css_page(
    "<html><body><button id=a>a</button><div><button id=b>b</button><button id=c>c</button></div><p id=p>p</p><button id=d>d</button><div id=e><button id=f>f</button></div><button id=g>g</button><div id=host></div><p id=q>q</p><button id=h>h</button></body></html>",
  );
  engine.eval(r#"
        const $ = id => document.getElementById(id);
        const tab = (shiftKey = false) => { __omappDispatch('keydown', [], { key: 'Tab', code: 'Tab', shiftKey }); return document.activeElement.id; };
        const press = node => { __omappDispatch('pointerdown', [node._id], { pointerId: 1, pointerType: 'mouse', clientX: 1, clientY: 1, button: 0 }); __omappDispatch('pointerup', [node._id], { pointerId: 1, pointerType: 'mouse', clientX: 1, clientY: 1, button: 0 }); };
        $('b').focus(); $('b').remove();
        if (tab() !== 'c') throw Error('Tab after removing the focused element');
        $('c').focus(); $('c').remove();
        if (tab(true) !== 'a') throw Error('Shift+Tab after removing the last child');
        press($('p'));
        if (document.activeElement !== document.body || tab() !== 'd') throw Error('Tab after a press');
        press($('p'));
        if (tab(true) !== 'a') throw Error('Shift+Tab after a press');
        $('f').focus(); $('e').textContent = '';
        if (tab() !== 'g') throw Error('Tab after emptying the parent of the focused element');
        const root = $('host').attachShadow({ mode: 'open' }); root.innerHTML = '<button id=s1>s1</button><span id=st>t</span><button id=s2>s2</button>';
        const deep = () => root.activeElement?.id ?? document.activeElement.id;
        press($('q'));
        if (tab() !== 'h') throw Error('Tab after a press past a shadow tree');
        press($('q'));
        if ((tab(true), deep()) !== 's2') throw Error('Shift+Tab after a press past a shadow tree');
        press(root.getElementById('st'));
        if ((tab(), deep()) !== 's2') throw Error('Tab after a press in a shadow tree');
        press(root.getElementById('st'));
        if ((tab(true), deep()) !== 's1') throw Error('Shift+Tab after a press in a shadow tree');
        press($('q')); $('q').remove();
        if (tab() !== 'h') throw Error('Tab after removing the pressed element');
        $('g').focus(); $('g').blur();
        if ((tab(), deep()) !== 's1') throw Error('Tab after a blur');
    "#, "test").unwrap();
}

#[test]
fn indexes_follow_ids_labels_forms_and_bases() {
  checked_page(
    "<html><head><title> a  b </title></head><body><form id='f'><input id='in' name='r' type='radio'><label for='in'>one</label></form><label>two <input id='nested'></label><input form='f' id='out' name='r' type='radio'><template><i id='hidden'></i></template><a id='link' href='x/y'>l</a></body></html>",
    r#"
        const input = document.getElementById('in'), out = document.getElementById('out'), form = document.getElementById('f');
        check('ids', () => input?.localName === 'input' && document.getElementById('hidden') === null && document.getElementById('none') === null);
        const twin = document.createElement('b'); twin.id = 'in';
        check('detached ids are not found', () => document.getElementById('in') === input);
        document.body.prepend(twin);
        check('the first element in tree order wins', () => document.getElementById('in') === twin);
        twin.remove(); input.id = 'renamed';
        check('id changes update the index', () => document.getElementById('in') === null && document.getElementById('renamed') === input);
        input.id = 'in';
        check('labels', () => input.labels.length === 1 && input.labels[0].textContent === 'one' && document.getElementById('nested').labels[0].textContent.startsWith('two'));
        check('form elements include controls outside the form', () => form.elements.length === 2 && form.elements[1] === out && form.elements.r instanceof RadioNodeList && form.elements.r[0] === input && form.elements.r[1] === out);
        out.checked = true; input.checked = true;
        check('radio groups follow the form owner', () => !out.checked);
        check('closest', () => input.closest('form') === form && input.closest(':scope') === input && input.closest('p') === null && out.closest('body') === document.body);
        check('closest throws on bad selectors', () => { try { input.closest('[['); return false; } catch (e) { return e.name === 'SyntaxError'; } });
        check('title', () => document.title === 'a b');
        const before = document.getElementById('link').href;
        const base = document.createElement('base'); base.href = 'https://example.com/dir/'; document.head.append(base);
        check('base changes resolve again', () => document.baseURI === 'https://example.com/dir/' && document.getElementById('link').href === 'https://example.com/dir/x/y');
        base.remove();
        check('removed bases stop applying', () => document.getElementById('link').href === before);
        const div = document.createElement('div');
        div.classList.remove('x'); div.classList.toggle('y', false); div.classList.add();
        check('empty token sets add no class attribute', () => !div.hasAttribute('class'));
        div.className = 'x'; div.classList.remove('x');
        check('an existing class attribute stays', () => div.getAttribute('class') === '');
        "#,
  );
}

#[cfg(target_os = "macos")]
#[test]
fn select_popup_picks_options() {
  let (_, engine) = css_page(
    "<select id='s'><option>One<optgroup label='G'><option disabled>Two<option>Three</optgroup><hr><option hidden>Four<option>Five</select>",
  );
  engine.eval(r#"
        const s = document.getElementById('s'), seen = [];
        for (const type of ['input', 'change']) s.addEventListener(type, () => seen.push(type + ':' + s.value));
        const press = () => __omappDispatch('pointerdown', [s.selectedOptions[0]._id, s._id], {pointerId:1, pointerType:'mouse', clientX:1, clientY:1, button:0, buttons:1});
        try { s.showPicker(); throw Error('showPicker() ran without a gesture'); } catch (error) { if (error.name !== 'NotAllowedError') throw error; }
        press();
        if (document.activeElement !== s || !s.matches(':active')) throw Error('The press did not reach the select');
        __omappSelectPicked(1, 3);
        if (s.value !== 'Three' || seen.join() !== 'input:Three,change:Three' || s.matches(':active')) throw Error('Picked ' + s.value + ' ' + seen + ' ' + s.matches(':active'));
        press(); __omappSelectPicked(2, -1); press(); __omappSelectPicked(3, 4); press(); __omappSelectPicked(4, 3);
        if (seen.length !== 2) throw Error('A closed menu changed the select: ' + seen);
        press(); __omappSelectPicked(5, 5);
        if (s.value !== 'Five' || s.selectedIndex !== 4) throw Error('Hidden options shift the menu: ' + s.value);
        s.multiple = true; press(); __omappSelectPicked(6, 0);
        if (s.value !== 'Five') throw Error('A list box opened a menu');
    "#, "test").unwrap();
}

#[cfg(target_os = "macos")]
#[test]
fn datalist_suggestions_use_the_select_popup() {
  let (_, engine) = css_page(
    "<input id='i' list='l'><datalist id='l'><option value='Apple'><option value='Grape' label='Fruit'><option value='Kiwi' disabled><option value='Banana'><option label='Pear'></datalist>",
  );
  engine.eval(r#"
        const i = document.getElementById('i'), seen = [];
        for (const type of ['input', 'change']) i.addEventListener(type, event => seen.push(type + ':' + i.value + ':' + (event.inputType ?? '')));
        i.focus(); i.value = 'AP';
        __omappDispatch('keydown', [], { key: 'ArrowDown' });
        __omappSelectPicked(1, 1);
        if (i.value !== 'Grape' || seen.join() !== 'input:Grape:insertReplacementText,change:Grape:') throw Error('Picked ' + i.value + ' ' + seen);
        i.blur();
        if (seen.length !== 2) throw Error('The blur fired a second change: ' + seen);
        i.focus(); i.value = 'zz'; __omappDispatch('keydown', [], { key: 'ArrowDown' }); __omappSelectPicked(2, 0);
        if (i.value !== 'zz') throw Error('A list with no match opened');
        i.value = 'fru'; __omappDispatch('pointerdown', [i._id], {pointerId:1, pointerType:'mouse', clientX:1, clientY:1, button:0, buttons:1}); __omappSelectPicked(3, 0);
        if (i.value !== 'Grape') throw Error('Labels do not match: ' + i.value);
    "#, "test").unwrap();
}

#[test]
fn tab_order_includes_custom_elements_with_their_own_tab_index() {
  let (_, engine) = css_page(
    "<html><body><button id='a'></button><x-pad id='pad' contenteditable='true'></x-pad><button id='b'></button></body></html>",
  );
  engine.eval(r#"
        customElements.define('x-pad', class extends HTMLElement { get tabIndex() { return 0; } });
        const order = [];
        for (let n = 0; n < 3; n++) { __omappDispatch('keydown', [], { key: 'Tab' }); order.push(document.activeElement.id); }
        if (order.join() !== 'a,pad,b') throw Error(order.join());
    "#, "test").unwrap();
}

#[test]
fn events_like_chrome() {
  checked_page(
    "<html><body><form id='f'><input name='q' value='1'></form><span id='s'></span></body></html>",
    r#"
        const s = document.getElementById('s'), f = document.getElementById('f');
        let seen;
        s.addEventListener('q', e => { seen = [e.srcElement, window.event === e]; });
        s.dispatchEvent(new Event('q'));
        check('srcElement and window.event', () => seen[0] === s && seen[1] && window.event === undefined);
        check('constructors', () => [['TransitionEvent', 'propertyName'], ['AnimationEvent', 'animationName'], ['HashChangeEvent', 'newURL'], ['PopStateEvent', 'state'], ['PageTransitionEvent', 'persisted'], ['StorageEvent', 'key']].every(([name, key]) => new globalThis[name]('x')[key] !== undefined) && new TransitionEvent('t', { propertyName: 'opacity', elapsedTime: 1.5 }).elapsedTime === 1.5 && new StorageEvent('s').newValue === null);
        check('keyboard fields', () => (e => e.location === 1 && e.which === 0 && e.charCode === 13 && KeyboardEvent.DOM_KEY_LOCATION_LEFT === 1)(new KeyboardEvent('keypress', { key: 'Enter', location: 1, charCode: 13 })) && new KeyboardEvent('keydown', { keyCode: 65 }).which === 65 && new UIEvent('x').which === 0);
        check('init dictionaries take only their members, converted', () => (e => e.key === '5' && e.keyCode === 13 && e.ctrlKey === true && e.foo === undefined && e.type === 'keydown')(new KeyboardEvent('keydown', { type: 'x', target: s, foo: 1, key: 5, keyCode: '13', ctrlKey: 1 })) && (e => e.button === 1 && e.clientX === 5 && e.deltaY === 2 && e.shiftKey === true)(new WheelEvent('wheel', { button: '1', clientX: '5', deltaY: '2', shiftKey: 1 })));
        check('data transfer formats are lower case', () => (d => (d.setData('Text/HTML', 'x'), d.setData('URL', 'u'), d.getData('text/html') === 'x' && d.getData('text/uri-list') === 'u' && d.types.join() === 'text/html,text/uri-list'))(new DataTransfer()));
        check('createEvent', () => ['MessageEvent', 'StorageEvent', 'HashChangeEvent', 'CompositionEvent', 'DragEvent'].every(name => document.createEvent(name).constructor.name === name));
        check('initMouseEvent', () => (e => (e.initMouseEvent('click', true, true, window, 1, 2, 3, 4, 5, true, false, false, false, 0, null), e.clientX === 4 && e.ctrlKey && e.bubbles))(document.createEvent('MouseEvents')));
        check('toString', () => String(new Event('x')) === '[object Event]' && Object.prototype.toString.call(new File([], 'a')) === '[object File]');
        const data = [];
        f.addEventListener('formdata', e => data.push(e.constructor.name, e.bubbles, e.cancelable, e.formData.get('q')));
        new FormData(f);
        check('formdata event', () => data.join() === 'FormDataEvent,true,false,1');
        check('abort reason', () => new AbortController().signal.reason === undefined && (c => (c.abort(), c.signal.reason.message === 'signal is aborted without reason'))(new AbortController()));
        check('window.postMessage', () => typeof postMessage === 'function' && typeof requestIdleCallback === 'function');
    "#,
  );
}

#[test]
fn form_controls_like_chrome() {
  checked_page(
    "<html><body><form id='f'><input type='radio' name='r' value='x'><input type='radio' name='r' value='y' checked><input name='a'><input name='a'></form><input id='lv' type='hidden'></body></html>",
    r#"
        const f = document.getElementById('f'), input = type => Object.assign(document.createElement('input'), { type });
        check('radio node lists', () => f.elements.r instanceof RadioNodeList && f.elements.r.value === 'y' && f.elements.a.length === 2 && (f.elements.r.value = 'x', f.elements.r[0].checked));
        check('named access', () => f.r instanceof RadioNodeList && f.r.length === 2 && f[0] === f.elements[0] && f[3] === f.elements.a[1] && f[4] === undefined && f.missing === undefined && f instanceof HTMLFormElement && f instanceof HTMLElement);
        check('named access keeps real properties', () => { const x = document.createElement('form'); x.innerHTML = '<input name=action><input name=length><input id=submit><input name=item>'; return typeof x.action === 'string' && x.length === 4 && typeof x.submit === 'function' && x.item === x.elements[3] && (x.extra = 1, x.extra === 1); });
        check('form fields', () => f.autocomplete === 'on' && f.encoding === 'application/x-www-form-urlencoded' && f.acceptCharset === '');
        const n = input('number'); n.value = '5'; n.step = '3'; n.stepUp(); const up = n.value; n.stepDown(2);
        check('number steps', () => up === '6' && n.value === '0' && (n.valueAsNumber = 2.5, n.value === '2.5') && (n.value = '', Number.isNaN(n.valueAsNumber)));
        check('any step', () => { n.step = 'any'; try { n.stepUp(); } catch (e) { return e.name === 'InvalidStateError'; } });
        const d = input('date'); d.value = '2024-02-29';
        check('dates', () => d.valueAsNumber === 1709164800000 && d.valueAsDate.toISOString() === '2024-02-29T00:00:00.000Z' && (d.valueAsDate = new Date(Date.UTC(2020, 0, 5)), d.stepUp(3), d.value === '2020-01-08'));
        const t = input('time'), m = input('month'), w = input('week'), l = input('datetime-local'); t.value = '13:45'; m.value = '2024-03'; w.value = '2024-W01'; l.value = '2024-01-02T03:04';
        check('times', () => t.valueAsNumber === 49500000 && m.valueAsNumber === 650 && w.valueAsDate.toISOString() === '2024-01-01T00:00:00.000Z' && l.valueAsNumber === 1704164640000 && l.valueAsDate === null && (w.stepUp(), w.value === '2024-W02'));
        const s = document.createElement('select'); s.add(new Option('a', 'A')); s.add(new Option('b', 'B'), 0);
        check('select keeps its option', () => s.selectedIndex === 1 && s.value === 'A');
        s.options.length = 0;
        check('options length clears', () => s.length === 0 && (s.options[0] = new Option('z'), s.length === 1 && s.options[0].text === 'z'));
        check('option selectedness', () => !new Option('t', 'v', true, false).selected);
        check('hidden inputs have no labels', () => document.getElementById('lv').labels === null);
        const meter = document.createElement('meter');
        check('meter defaults', () => [meter.value, meter.min, meter.max, meter.low, meter.high, meter.optimum].join() === '0,0,1,0,1,0.5');
        meter.setAttribute('min', '10'); meter.setAttribute('max', '5'); meter.setAttribute('value', '20'); meter.setAttribute('low', '1'); meter.setAttribute('high', 'x'); meter.setAttribute('optimum', '3');
        check('meter clamps', () => [meter.value, meter.min, meter.max, meter.low, meter.high, meter.optimum].join() === '10,10,10,10,10,10');
        meter.min = 0; meter.max = 10; meter.low = 6; meter.high = 4;
        check('meter high is at least low', () => meter.high === 6 && meter.getAttribute('high') === '4' && meter.value === 10);
        check('meter non-finite throws', () => { try { meter.low = NaN; } catch (error) { return error instanceof TypeError; } });
        const area = document.createElement('div'); document.body.append(area);
        area.innerHTML = '<label for=m>m</label><meter id=m></meter><label>p<progress id=p></progress></label><output id=o for="a b"></output><datalist id=dl><option value=1><optgroup><option value=2></optgroup></datalist><button id=b formaction="x.html" formtarget=_blank formmethod=PUT formenctype=bad>b</button><input id=i>';
        const $ = id => document.getElementById(id);
        check('meter and progress labels', () => $('m').labels.length === 1 && $('m').labels[0].textContent === 'm' && $('p').labels[0].localName === 'label');
        check('output htmlFor', () => $('o').htmlFor instanceof DOMTokenList && $('o').htmlFor.length === 2 && ($('o').htmlFor = 'c', $('o').getAttribute('for') === 'c' && $('o').htmlFor.value === 'c'));
        check('datalist options', () => $('dl').options instanceof HTMLCollection && $('dl').options.length === 2 && ($('dl').append(new Option('3')), $('dl').options.length === 3));
        check('form overrides', () => $('b').formAction === new URL('x.html', document.baseURI).href && $('b').formTarget === '_blank' && $('b').formMethod === 'get' && $('b').formEnctype === 'application/x-www-form-urlencoded');
        check('missing form overrides', () => $('i').formAction === document.URL && $('i').formTarget === '' && $('i').formMethod === '' && $('i').formEnctype === '' && !$('i').formNoValidate);
    "#,
  );
}

#[test]
fn rendered_text_and_removed_focus_like_chrome() {
  checked_page(
    "<html><body><div id='t'><span style='text-transform:uppercase'>up</span> <span style='text-transform:lowercase'>LOW</span><textarea>ta</textarea><canvas>fallback</canvas></div><div id='box'><input id='i'></div></body></html>",
    r#"
        const $ = id => document.getElementById(id), seen = [];
        check('innerText', () => $('t').innerText === 'UP low');
        const p = document.createElement('p'); p.innerHTML = '<b>a</b><b>b</b>'; document.body.append(p);
        p.firstChild.outerText = 'x\ny';
        check('outerText lines', () => p.innerHTML === 'x<br>y<b>b</b>');
        for (const target of [document, $('box')]) for (const type of ['blur', 'focusout']) target.addEventListener(type, event => seen.push(type + ':' + (target === document ? 'document' : 'box') + ':' + event.target.id), true);
        $('i').focus(); $('box').removeChild($('i'));
        check('removed focus blurs through the old ancestors', () => seen.join() === 'blur:document:i,blur:box:i,focusout:document:i,focusout:box:i' && document.activeElement === document.body);
        const again = document.createElement('input'); again.id = 'j'; $('box').append(again); again.focus(); seen.length = 0; $('box').textContent = '';
        check('cleared parents blur too', () => seen.join() === 'blur:document:j,blur:box:j,focusout:document:j,focusout:box:j');
    "#,
  );
}

#[test]
fn native_mouse_and_key_events_carry_chrome_fields() {
  checked_page(
    "<body><div id=a></div><input id=t><label id=l for=c>l</label><input type=checkbox id=c></body>",
    r#"
        const [a, t, l, c] = ['a', 't', 'l', 'c'].map(id => document.getElementById(id)), log = [];
        for (const type of ['pointerover', 'mouseover', 'pointermove', 'mousemove', 'pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click'])
            a.addEventListener(type, e => log.push([type, e.button, e.which, e.detail, e.clientX, e.offsetX].join(' ')));
        const at = { clientX: 10.5, clientY: 10.25 };
        __omappDispatch('pointermove', [a._id], at);
        __omappDispatch('pointerdown', [a._id], { ...at, button: 0, buttons: 1, detail: 1 });
        __omappDispatch('pointerup', [a._id], { ...at, button: 0, buttons: 0 });
        check('mouse fields: ' + log.join(), () => log.join() === 'pointerover -1 0 0 10.5 10.5,mouseover 0 0 0 10 11,pointermove -1 0 0 10.5 10.5,mousemove 0 0 0 10 11,pointerdown 0 1 0 10.5 10.5,mousedown 0 1 1 10 11,pointerup 0 1 0 10.5 10.5,mouseup 0 1 1 10 11,click 0 1 1 10 11');
        log.length = 0;
        c.addEventListener('click', e => log.push('click ' + e.detail));
        __omappDispatch('pointerdown', [l._id], { ...at, button: 0, buttons: 1, detail: 1 });
        __omappDispatch('pointerup', [l._id], { ...at, button: 0, buttons: 0 });
        check('label click keeps its detail: ' + log.join(), () => log.join() === 'click 1' && c.checked);
        log.length = 0;
        for (const type of ['keydown', 'keypress', 'keyup']) t.addEventListener(type, e => log.push([type, e.key, e.keyCode, e.charCode, e.which, e.location].join(' ')));
        t.addEventListener('keypress', e => { if (e.key === 'x') e.preventDefault(); });
        t.focus();
        const typed = __omappDispatch('keydown', [], { key: 'a', code: 'KeyA', keyCode: 65 });
        const blocked = __omappDispatch('keydown', [], { key: 'x', code: 'KeyX', keyCode: 88 });
        __omappDispatch('keydown', [], { key: 'ArrowLeft', code: 'ArrowLeft', keyCode: 37 });
        __omappDispatch('modifiers', [], { shiftKey: true });
        check('which in the init', () => new KeyboardEvent('keydown', { keyCode: 13, which: 13 }).which === 13);
        check('key fields: ' + log.join(), () => typed && !blocked && log.join() === 'keydown a 65 0 65 0,keypress a 97 97 97 0,keydown x 88 0 88 0,keypress x 120 120 120 0,keydown ArrowLeft 37 0 37 0,keydown Shift 16 0 16 1');
        "#,
  );
}

#[test]
fn focus_tab_order_and_radio_keys_follow_chrome() {
  checked_page(
    "<body><input id=i1><div id=e contenteditable>ed</div><button id=h style='visibility:hidden'>h</button><a id=a0>a</a><dialog id=d open>d</dialog><input id=i2>\
         <input type=radio name=g id=r1><input type=radio name=g id=r2 disabled><input type=radio name=g id=r3></body>",
    r#"
        const $ = id => document.getElementById(id), log = [];
        for (const type of ['focus', 'blur', 'focusout', 'change']) document.addEventListener(type, e => log.push(type + ':' + e.target.id + ':' + (document.activeElement.id || document.activeElement.localName)), true);
        $('i1').focus();
        $('i1')._edited = true;
        const tab = shift => __omappDispatch('keydown', [], { key: 'Tab', keyCode: 9, shiftKey: shift });
        tab();
        check('blur sees no focused element: ' + log.join(), () => log.join() === 'focus:i1:i1,change:i1:body,blur:i1:body,focusout:i1:body,focus:e:e');
        tab();
        check('hidden boxes and dialogs are skipped: ' + document.activeElement.id, () => document.activeElement.id === 'i2');
        check('anchors have tab index 0', () => $('a0').tabIndex === 0 && $('e').tabIndex === -1);
        $('e').addEventListener('blur', () => $('r1').focus(), { once: true });
        $('e').focus(); $('i1').focus();
        check('a blur listener moves the focus: ' + document.activeElement.id, () => document.activeElement.id === 'r1');
        const clicks = [];
        for (const type of ['click', 'change']) document.addEventListener(type, e => clicks.push(type + ':' + e.target.id));
        __omappDispatch('keydown', [], { key: 'ArrowDown', keyCode: 40 });
        __omappDispatch('keydown', [], { key: 'ArrowDown', keyCode: 40 });
        __omappDispatch('keyup', [], { key: ' ', keyCode: 32 });
        check('arrows move in the group: ' + clicks.join(), () => clicks.join() === 'click:r3,change:r3,click:r1,change:r1' && $('r1').checked && document.activeElement.id === 'r1');
        "#,
  );
}

#[test]
fn editing_keys_fire_input_events_like_chrome() {
  checked_page(
    "<body><input id=i value=ab><div id=e contenteditable>one <b id=b>two</b> three</div><label id=l for=i>l</label></body>",
    r#"
        const $ = id => document.getElementById(id), log = [];
        for (const type of ['beforeinput', 'input']) document.addEventListener(type, e => log.push(type + ':' + e.inputType));
        $('i').focus(); $('i').setSelectionRange(0, 0);
        __omappDispatch('keydown', [], { key: 'Backspace', keyCode: 8 });
        __omappDispatch('keydown', [], { key: 'Enter', keyCode: 13 });
        check('nothing to delete, and Enter in a field: ' + log.join(), () => log.join() === 'beforeinput:deleteContentBackward,beforeinput:insertLineBreak' && $('i').value === 'ab');
        $('e').focus();
        check('an editing host gets a caret at its start', () => getSelection().anchorNode === $('e').firstChild && getSelection().anchorOffset === 0);
        getSelection().collapse($('b').firstChild, 3);
        __omappDispatch('keydown', [], { key: 'Enter', keyCode: 13 });
        check('a split drops empty copies and ids: ' + $('e').innerHTML, () => $('e').innerHTML === 'one <b id="b">two</b><div> three</div>');
        check('a label shares its hover', () => (__omappDispatch('pointermove', [$('l')._id], { clientX: 1, clientY: 1 }), $('i').matches(':hover')));
        const event = new MouseEvent('x', { clientX: 10.7, screenY: 3.5 });
        check('mouse events keep whole coordinates', () => event.clientX === 10 && event.screenY === 3 && new PointerEvent('x', { clientX: 10.7 }).clientX === 10.7);
        "#,
  );
}

#[test]
fn data_and_blob_requests_fire_each_event_once_with_their_url() {
  let (.., result) = offscreen_page(
    r#"
        const blob = URL.createObjectURL(new Blob(['b']));
        for (const [url, text, final] of [['data:,abc#x', 'abc', 'data:,abc'], [blob + '#f', 'b', blob]]) {
          const response = await fetch(url);
          same([response.url, response.type, await response.text()], [final, 'basic', text], 'fetch ' + url);
          const xhr = new XMLHttpRequest(), events = [];
          for (const type of ['load', 'loadend', 'readystatechange']) xhr.addEventListener(type, () => events.push(type));
          xhr.onload = () => events.push('onload');
          await new Promise(resolve => { xhr.onloadend = resolve; xhr.open('GET', url); xhr.send(); });
          same([xhr.responseURL, xhr.responseText, events.filter(type => type !== 'readystatechange')], [final, text, ['load', 'onload', 'loadend']], 'xhr ' + url);
        }
        "#,
  );
  assert_eq!(result, "ok");
}

#[test]
fn an_xhr_aborted_mid_body_has_no_response_text() {
  let (.., result) = offscreen_page(
    r#"
        const xhr = new XMLHttpRequest(), seen = [];
        xhr.onprogress = () => xhr.abort();
        await new Promise(resolve => {
          xhr.onabort = () => seen.push([xhr.readyState, xhr.responseText, xhr.response]);
          xhr.onloadend = resolve;
          xhr.open('GET', 'data:,abc'); xhr.send();
        });
        same([seen, xhr.readyState, xhr.status], [[[4, '', '']], 0, 0], 'abort');
        xhr.onprogress = null;
        await new Promise(resolve => { xhr.onloadend = resolve; xhr.open('GET', 'data:,abc'); xhr.send(); });
        same([xhr.readyState, xhr.status, xhr.responseText, xhr.getResponseHeader('content-type')], [4, 200, 'abc', 'text/plain;charset=US-ASCII'], 'reuse');
        xhr.abort();
        same([xhr.readyState, xhr.status, xhr.responseText, xhr.getResponseHeader('content-type')], [0, 0, '', null], 'abort when done');
        "#,
  );
  assert_eq!(result, "ok");
}

#[test]
fn native_input_reaches_pages_with_hidden_hooks() {
  let (_host, page) = hidden_page("<body><button id=b>go</button><input id=i></body>");
  page
    .eval("globalThis.b = document.getElementById('b'); globalThis.i = document.getElementById('i'); globalThis.log = []; for (const type of ['pointerdown', 'mousedown', 'focus', 'pointerup', 'mouseup', 'click']) b.addEventListener(type, event => log.push(type + ':' + event.isTrusted)); i.addEventListener('input', event => log.push('input:' + event.isTrusted + ':' + i.value));", "test")
    .unwrap();
  let ids = page
    .eval(
      "JSON.stringify([b._id, document.body._id, document.documentElement._id, document._id])",
      "test",
    )
    .unwrap();
  for (name, buttons) in [("\"pointerdown\"", 1), ("\"pointerup\"", 0)] {
    let data = format!(
      r#"{{"pointerId":1,"pointerType":"mouse","clientX":0,"clientY":0,"buttons":{buttons}}}"#
    );
    page.call("__omappDispatch", &[name, &ids, &data]).unwrap();
  }
  page.eval("i.focus()", "test").unwrap();
  page.call("__omappInput", &["\"ab\""]).unwrap();
  assert_eq!(
    page
      .eval("[Object.getOwnPropertyNames(globalThis).filter(name => name.startsWith('__omapp')).length, ...log].join()", "test")
      .unwrap(),
    "0,pointerdown:true,mousedown:true,focus:true,pointerup:true,mouseup:true,click:true,input:true:ab"
  );
}

#[test]
fn listeners_handlers_load_paths_and_transient_mutation_observers() {
  let (_host, engine) =
    css_page("<html><body><main id='root'><p id='child'></p></main></body></html>");
  engine
    .eval(
      r#"
        const root = document.getElementById('root'), child = document.getElementById('child');
        let thrown = null;
        try { root.addEventListener('x', 'text'); } catch (error) { thrown = error.name; }
        if (thrown !== 'TypeError') throw Error('A string listener was accepted');
        const reached = [];
        addEventListener('load', () => reached.push('window'), true);
        addEventListener('click', () => reached.push('click'), true);
        child.dispatchEvent(new Event('load'));
        child.dispatchEvent(new Event('click'));
        if (reached.join() !== 'click') throw Error('A load event reached the window: ' + reached);
        globalThis.delivered = [];
        const first = new MutationObserver(records => delivered.push('first:' + records.map(record => record.type)));
        const second = new MutationObserver(records => delivered.push('second:' + records.map(record => record.type)));
        second.observe(root, { subtree: true, attributes: true, childList: true });
        first.observe(root, { subtree: true, attributes: true });
        child.remove();
        child.title = 'removed';
        child.append(document.createElement('b'));
        globalThis.child = child;
      "#,
      "test",
    )
    .unwrap();
  engine
    .eval(
      r#"
        if (delivered.join(' ') !== 'first:attributes second:childList,attributes,childList') throw Error('Transient records: ' + delivered.join(' '));
        delivered.length = 0;
        child.title = 'later';
      "#,
      "test",
    )
    .unwrap();
  engine
    .eval(
      "if (delivered.length) throw Error('A transient observer outlived its delivery');",
      "test",
    )
    .unwrap();
}

#[test]
fn child_removal_keeps_live_lists_true_from_both_ends() {
  let (_host, engine) = css_page("<html><body><main id='root'></main></body></html>");
  engine
    .eval(
      r#"
        const root = document.getElementById('root'), nodes = root.childNodes, elements = root.children;
        for (let i = 0; i < 300; i++) root.append(i % 3 ? document.createElement('i') : document.createTextNode('t'));
        const check = () => {
          if (nodes.length !== root.childNodes.length || elements.length !== [...nodes].filter(node => node.nodeType === 1).length) throw Error('Live list length');
          for (let i = 0; i < nodes.length; i++) if (nodes[i] !== (i ? nodes[i - 1].nextSibling : root.firstChild)) throw Error('Live list order');
        };
        for (let i = 0; i < 100; i++) root.removeChild(root.firstChild);
        check();
        for (let i = 0; i < 100; i++) root.lastChild.remove();
        check();
        while (root.firstChild) root.firstChild.remove();
        if (nodes.length || elements.length) throw Error('Lists not empty');
      "#,
      "test",
    )
    .unwrap();
}

#[test]
fn inline_style_writes_check_each_value_shape() {
  let (_host, engine) = css_page("<html><body><main id='root'></main></body></html>");
  engine
    .eval(
      r#"
        const style = document.getElementById('root').style;
        // The parser of the style attribute checks each value on its own, as the oracle of the fast path.
        const parsed = (name, value) => { const probe = document.createElement('i'); probe.setAttribute('style', name + ':' + value); return probe.style.getPropertyValue(name); };
        const checks = [
          ['width', ['10px', '20px', '-5px', '30.5px', '0', '7']],
          ['column-count', ['2', '0', '3', '1.5', '-2']],
          ['z-index', ['2', '1.5', '-3', '0']],
          ['font-weight', ['500', '1001', '1000', '700', '0.5', '1.5']],
          ['transition-timing-function', ['cubic-bezier(0.5, 0, 0.5, 1)', 'cubic-bezier(1.5, 0, 0.5, 1)', 'cubic-bezier(0.25, 2, 0.5, 1)', 'steps(1, jump-none)', 'steps(2, jump-none)']],
          ['transform', ['translate(1px, 2px)', 'translate(1500px, 2.5px)', 'translate(1px, nope)', 'rotate(-0.5turn)']],
          ['opacity', ['0.5', '1', '0.25', '-1']],
          ['background-color', ['#123456', '#12345', '#1234567', 'rgb(1 2 3)']]
        ];
        for (const [name, values] of checks) {
          let expected = '';
          style.removeProperty(name);
          for (const value of values) {
            expected = parsed(name, value) || expected;
            style.setProperty(name, value);
            if (style.getPropertyValue(name) !== expected) throw Error(`${name}: ${value} gave ${style.getPropertyValue(name)}, not ${expected}`);
          }
        }
        style.setProperty('margin-left', '4px', 'important');
        style.setProperty('margin-left', '6px', 'important');
        if (style.getPropertyValue('margin-left') !== '6px' || style.getPropertyPriority('margin-left') !== 'important') throw Error('Important write');
      "#,
      "test",
    )
    .unwrap();
}

#[test]
fn hosts_that_delegate_focus_give_it_to_their_first_focusable_element() {
  checked_page(
    "<body><div id=host></div><div id=auto></div><div id=outer></div><div id=empty></div></body>",
    r#"
        const $ = id => document.getElementById(id);
        const host = $('host'), root = host.attachShadow({ mode: 'open', delegatesFocus: true });
        root.innerHTML = '<span>label</span><input id=first><input id=second>';
        host.focus();
        check('focus goes to the first focusable element', () => document.activeElement === host && root.activeElement === root.getElementById('first'));
        root.getElementById('second').focus(); host.focus();
        check('a focus inside the host stays', () => root.activeElement === root.getElementById('second'));
        document.body.focus(); host.blur(); root.activeElement?.blur();
        __omappDispatch('pointerdown', [root.querySelector('span').firstChild._id], { pointerId: 1, pointerType: 'mouse', clientX: 0, clientY: 0, button: 0, buttons: 1 });
        __omappDispatch('pointerup', [], { pointerId: 1, pointerType: 'mouse', clientX: 0, clientY: 0, button: 0, buttons: 0 });
        check('a press on a part that takes no focus focuses the delegate', () => root.activeElement === root.getElementById('first'));
        const auto = $('auto').attachShadow({ mode: 'open', delegatesFocus: true });
        auto.innerHTML = '<input id=a><input id=b autofocus>';
        $('auto').focus();
        check('an autofocus element comes first', () => auto.activeElement === auto.getElementById('b'));
        const outer = $('outer').attachShadow({ mode: 'open', delegatesFocus: true });
        outer.innerHTML = '<p>text</p><x-inner></x-inner>';
        const inner = outer.querySelector('x-inner').attachShadow({ mode: 'open', delegatesFocus: true });
        inner.innerHTML = '<button>go</button>';
        $('outer').focus();
        check('a nested host gives its own delegate', () => inner.activeElement === inner.querySelector('button'));
        $('empty').attachShadow({ mode: 'open', delegatesFocus: true }).innerHTML = '<span>x</span>';
        $('empty').focus();
        check('a host with nothing to focus keeps the focus', () => inner.activeElement === inner.querySelector('button'));
    "#,
  );
}

#[test]
fn forms_submit_to_their_action_like_chrome() {
  let (.., result) = offscreen_page(
    r#"
        document.body.innerHTML = '<form id=f action="next.html?keep=1#h"><input name=a value="x y"><input name=r required><button id=b name=btn value=v formaction="other.html">go</button></form>';
        const f = document.getElementById('f'), b = document.getElementById('b'), log = [], went = [];
        location.assign = url => went.push(url.split('/').pop());
        f.addEventListener('submit', e => log.push('submit:' + e.submitter?.id));
        f.addEventListener('formdata', e => log.push('formdata:' + [...e.formData].join('|')));
        f.addEventListener('invalid', e => log.push('invalid:' + e.target.name), true);
        f.submit();
        f.requestSubmit(b);
        log.push('focus:' + document.activeElement.name);
        f.r.value = 'z';
        f.requestSubmit(b);
        same(log, ['formdata:a,x y|r,', 'invalid:r', 'focus:r', 'submit:b', 'formdata:a,x y|r,z|btn,v'], 'events');
        same(went, [], 'navigation waits for a task');
        await new Promise(resolve => setTimeout(resolve, 10));
        same(went, ['other.html?a=x+y&r=z&btn=v'], 'the last submission navigates');
        f.method = 'post'; f.addEventListener('submit', e => e.preventDefault(), { once: true });
        f.requestSubmit();
        f.submit();
        await new Promise(resolve => setTimeout(resolve, 10));
        same(went.at(-1), 'next.html?keep=1#h', 'post keeps the action URL');
        "#,
  );
  assert_eq!(result, "ok");
}

#[test]
fn message_ports_go_to_workers_and_back() {
  let (.., result) = offscreen_page(
    r#"
        const doubler = worker(`onmessage = e => { const port = e.ports[0]; same = e.data.port === port; port.onmessage = m => port.postMessage(m.data * 2); port.postMessage('ready ' + same); }`);
        const { port1, port2 } = new MessageChannel();
        port1.postMessage(5);
        doubler.postMessage({ port: port2 }, [port2]);
        const got = [];
        await new Promise(resolve => port1.onmessage = e => { got.push(e.data); if (got.length === 2) resolve(); });
        same(got, ['ready true', 10], 'a port in the data and the ports goes to the worker with its waiting messages');
        await rejected(() => doubler.postMessage(null, [port2]), 'DataCloneError');
        const maker = worker(`const { port1, port2 } = new MessageChannel(); port1.onmessage = e => port1.postMessage('echo ' + e.data); postMessage('hi', [port2]);`);
        const back = (await new Promise(resolve => maker.onmessage = resolve)).ports[0];
        back.postMessage('x');
        same(await new Promise(resolve => back.onmessage = e => resolve(e.data)), 'echo x', 'a port from a worker');
        const bouncer = worker(`onmessage = e => postMessage(null, e.ports)`), pair = new MessageChannel();
        bouncer.postMessage(null, [pair.port2]);
        const returned = (await new Promise(resolve => bouncer.onmessage = resolve)).ports[0];
        pair.port1.postMessage(7);
        same(await new Promise(resolve => returned.onmessage = e => resolve(e.data)), 7, 'a port that came back');
        returned.postMessage(8);
        same(await new Promise(resolve => pair.port1.onmessage = e => resolve(e.data)), 8, 'the other way');
        const local = new MessageChannel(), moved = structuredClone({ p: local.port2 }, { transfer: [local.port2] }).p;
        local.port1.postMessage(1);
        same(await new Promise(resolve => moved.onmessage = e => resolve(e.data)), 1, 'structuredClone transfers a port');
        await rejected(() => structuredClone(local.port1), 'DataCloneError');
        const stream = new ReadableStream({ start(c) { c.enqueue('x'); c.close(); } }), copy = structuredClone(stream, { transfer: [stream] });
        same([stream.locked, (await copy.getReader().read()).value], [true, 'x'], 'structuredClone transfers a stream');
        const importer = worker(`const url = URL.createObjectURL(new Blob(['self.lib = 40'])); importScripts(url, 'data:text/javascript,self.lib++', 'data:text/javascript,lib++'); postMessage(lib);`);
        same(await reply(importer), 42, 'importScripts');
        "#,
  );
  assert_eq!(result, "ok");
}

#[test]
fn the_navigation_api_fires_navigate_and_lets_pages_intercept_it() {
  let (.., result) = offscreen_page(
    r#"
        const log = [], sources = [], path = url => { const { pathname, hash } = new URL(url); return pathname + hash; };
        navigation.addEventListener('navigate', e => {
          sources.push([e.sourceElement?.localName ?? null, e.userInitiated]);
          log.push([e.navigationType, path(e.destination.url), e.canIntercept, e.destination.sameDocument, e.hashChange].join(' '));
          if (e.destination.url.includes('route')) e.intercept({ handler: async () => { log.push('handler ' + location.pathname); await new Promise(resolve => setTimeout(resolve, 5)); } });
          if (e.destination.url.includes('cancel')) e.preventDefault();
        });
        navigation.addEventListener('navigatesuccess', () => log.push('success'));
        navigation.addEventListener('navigateerror', e => log.push('error ' + e.error.name));
        navigation.addEventListener('currententrychange', e => log.push('change ' + e.navigationType));
        location.assign('#frag');
        const link = document.createElement('a'); link.href = '/route?x=1'; document.body.append(link); link.click();
        same(location.pathname, '/route', 'an intercepted link stays in the page');
        same(sources, [[null, false], ['a', false]], 'a link is the source of its navigation, and a script click is not from the user');
        await navigation.transition.finished;
        history.pushState({ s: 1 }, '', '/pushed'); history.pushState({}, '', '/cancel');
        same(location.pathname, '/pushed', 'a canceled push');
        const result = navigation.navigate('/route/2', { state: { k: 1 }, info: 'i' });
        await result.committed; same(navigation.currentEntry.getState(), { k: 1 }, 'state'); same(history.state, null, 'history state'); await result.finished;
        await rejected(() => navigation.navigate('/cancel2').finished, 'AbortError');
        await navigation.back().finished; same(location.pathname, '/pushed', 'traverse');
        same(log, ['push /#frag true true true', 'change push', 'error AbortError', 'push /route true false false', 'change push', 'handler /route', 'success',
          'push /pushed true true false', 'change push', 'error AbortError', 'push /cancel true true false', 'error AbortError',
          'push /route/2 true false false', 'change push', 'handler /route/2', 'success', 'push /cancel2 true false false', 'error AbortError',
          'traverse /pushed true true false', 'change traverse', 'success'], 'events');
        await rejected(() => navigator.mediaDevices.getUserMedia({ video: true }), 'NotFoundError');
        await rejected(() => navigator.mediaDevices.getDisplayMedia(), 'NotSupportedError');
        same([navigator.mediaDevices instanceof MediaDevices, navigator.mediaDevices instanceof EventTarget, 'ondevicechange' in navigator.mediaDevices], [true, true, true], 'media devices');
        "#,
  );
  assert_eq!(result, "ok");
}

#[test]
fn navigation_entries_keep_identity_and_dispose_like_chrome() {
  let (.., result) = offscreen_page(
    r#"
        const n = navigation, first = n.currentEntry, log = [];
        same([n.activation instanceof NavigationActivation, n.activation.entry === first, n.activation.from, n.activation.navigationType],
          [true, true, null, 'push'], 'initial activation');
        same([first.key !== first.id, n.entries()[0] === first, first.getState() === undefined], [true, true, true], 'entry identity');
        n.oncurrententrychange = e => log.push([e.navigationType, e.from.index, e.from === n.currentEntry]);
        const state = { date: new Date(12), set: new Set([2]) };
        n.updateCurrentEntry({ state });
        state.set.clear(); first.getState().date.setTime(0);
        same([first.getState().date.getTime(), ...first.getState().set], [12, 2], 'fresh structured state');
        first.ondispose = e => log.push(['dispose', first.index, e.isTrusted]);
        n.onnavigate = e => {
          if (!e.isTrusted || !(e.destination instanceof NavigationDestination)) throw Error('event');
          e.intercept();
        };
        const second = await n.navigate('/second', { history: 'replace', state: 2 }).finished;
        same([second.key === first.key, second.id !== first.id, first.index, second.index], [true, true, -1, 0], 'replace');
        const third = await n.navigate('/third').finished;
        third.ondispose = () => log.push(['pruned', third.index]);
        const back = n.back(), also = n.traverseTo(second.key);
        same(back.finished === also.finished, true, 'one traversal per key');
        same(await back.finished === second, true, 'traverse');
        same(await n.traverseTo(second.key).finished === second, true, 'traverse to current');
        await n.navigate('/fourth').finished;
        same([n.canGoBack, n.canGoForward, n.entries().length], [true, false, 2], 'forward history dropped');
        same(log, [[null,0,true],['replace',-1,false],['dispose',-1,true],['push',0,false],['traverse',1,false],['push',0,false],['pruned',-1]], 'entry events');
        await rejected(() => n.traverseTo(third.key).finished, 'InvalidStateError');
        await rejected(() => n.forward().committed, 'InvalidStateError');
        await rejected(() => n.navigate('http://:').finished, 'SyntaxError');
        await rejected(() => n.navigate('javascript:void(0)').committed, 'NotSupportedError');
        await rejected(() => n.navigate('/bad', { state: () => {} }).finished, 'DataCloneError');
        await rejected(() => n.navigate('/bad', { history: 'bad' }), 'TypeError');
        await rejected(() => n.updateCurrentEntry({}), 'TypeError');
        "#,
  );
  assert_eq!(result, "ok");
}

#[test]
fn navigation_precommit_redirects_and_failures_like_chrome() {
  let (.., result) = offscreen_page(
    r#"
        const n = navigation, first = n.currentEntry, log = [], gate = Promise.withResolvers();
        let event, control;
        n.onnavigate = e => {
          event = e;
          if (e.info === 'cancel') return e.preventDefault();
          e.intercept({
            async precommitHandler(c) {
              if (e.info === 'stop') throw new RangeError('before');
              if (e.info !== 'redirect') return;
              control = c;
              await gate.promise;
              c.redirect('/final', { history: 'replace', state: { page: 2 }, info: 'done' });
              c.addHandler(() => log.push('added'));
            },
            handler() {
              if (e.info === 'throw') throw new TypeError('after');
              if (e.info === 'wait') return new Promise(() => {});
              log.push(e.info, location.pathname);
            }
          });
        };
        n.onnavigateerror = e => log.push(e.error.name);
        n.onnavigatesuccess = () => log.push('success');
        const r = n.navigate('/start', { info: 'redirect', state: 1 }), t = n.transition;
        same([t instanceof NavigationTransition, t.to === event.destination, t.from === first, t.to.getState(), n.currentEntry === first],
          [true, true, true, 1, true], 'pending transition');
        gate.resolve();
        const item = await r.committed;
        same([item === n.currentEntry, event.info, event.navigationType, t.to.getState(), item.key === first.key], [true,'done','replace',{page:2},true], 'redirect');
        same([await t.committed === undefined, await t.finished === undefined, await r.finished === item, n.transition], [true,true,true,null], 'transition promises');
        await rejected(() => event.intercept(), 'InvalidStateError');
        await rejected(() => control.redirect('/late'), 'InvalidStateError');
        await rejected(() => new NavigateEvent('navigate', event).intercept(), 'SecurityError');
        same(await n.reload({ info: 'reload' }).finished === item && item.getState().page, 2, 'reload keeps state');
        const failed = n.navigate('/stop', { info: 'stop' });
        await rejected(() => failed.committed, 'RangeError');
        await rejected(() => failed.finished, 'RangeError');
        same(location.pathname, '/final', 'precommit failure');
        const thrown = n.navigate('/throw', { info: 'throw' });
        await thrown.committed;
        await rejected(() => thrown.finished, 'TypeError');
        same([event.signal.aborted, location.pathname], [true, '/throw'], 'handler failure');
        const waiting = n.navigate('/wait', { info: 'wait' }), signal = event.signal;
        await waiting.committed;
        const canceled = n.navigate('/cancel', { info: 'cancel' });
        await rejected(() => waiting.finished, 'AbortError');
        await rejected(() => canceled.committed, 'AbortError');
        same([signal.aborted, n.transition, location.pathname], [true,null,'/wait'], 'superseded');
        same(log, ['done','/final','added','success','reload','/final','success','RangeError','TypeError','AbortError','AbortError'], 'completion order');
        "#,
  );
  assert_eq!(result, "ok");
}

#[test]
fn navigation_location_events_and_interception_guards() {
  let (.., result) = offscreen_page(
    r#"
        const log = [], n = navigation, pause = () => new Promise(r => setTimeout(r, 10));
        n.onnavigate = e => {
          log.push([e.navigationType, e.hashChange, e.canIntercept]);
          if (!e.canIntercept) {
            try { e.intercept(); } catch (error) { log.push(error.name); }
            e.preventDefault();
          }
          if (e.info === 'redirect') e.intercept({ precommitHandler(c) { c.redirect('https://example.org/'); } });
        };
        n.onnavigatesuccess = () => log.push('success');
        onpopstate = e => log.push(['pop', e.state]);
        onhashchange = e => log.push(['hash', new URL(e.newURL).hash]);
        window.location = '#one'; await pause();
        document.location = '#two'; await pause();
        await n.back().finished; log.push('back'); await pause();
        same(log, [
          ['push',true,true],['pop',null],'success',['hash','#one'],
          ['push',true,true],['pop',null],'success',['hash','#two'],
          ['traverse',true,true],'success','back',['pop',null],['hash','#one']
        ], 'fragment and traversal events');
        log.length = 0;
        await rejected(() => n.navigate('https://example.org/').committed, 'AbortError');
        await rejected(() => n.navigate('/local', {info:'redirect'}).finished, 'SecurityError');
        same(log, [['push',false,false], 'SecurityError', ['push',false,true]], 'interception checks');
        same(location.hash, '#one', 'no commit');
        "#,
  );
  assert_eq!(result, "ok");
}

#[test]
fn navigation_forms_and_downloads() {
  let (.., result) = offscreen_page(
    r#"
        document.body.innerHTML = '<form action="/submit" method="post"><input name=q value=hello><button>send</button></form><a download="a.txt" href="/file">file</a>';
        const form = document.forms[0], button = form.querySelector('button'), log = [];
        const pause = () => new Promise(r => setTimeout(r, 10));
        navigation.onnavigate = e => {
          if (e.sourceElement) log.push([e.sourceElement.localName, e.formData?.get('q'), e.downloadRequest, e.destination.sameDocument]);
          if (e.downloadRequest != null) return e.preventDefault();
          e.intercept();
        };
        form.requestSubmit(button); await pause();
        form.method = 'get'; form.requestSubmit(); await pause();
        same(location.search, '?q=hello', 'get query');
        document.querySelector('a').click();
        same(log, [['button','hello',null,false],['form',null,null,false],['a',null,'a.txt',false]], 'navigation sources');
        "#,
  );
  assert_eq!(result, "ok");
}

#[test]
fn the_fragment_of_a_loaded_page_reveals_its_target() {
  checked_page(
    "<html><body><div id=outer hidden=until-found><div id=inner hidden=until-found><p id=t>found</p></div></div></body></html>",
    r#"
        const log = [];
        document.addEventListener('beforematch', e => log.push(e.target.id + ':' + e.target.getAttribute('hidden')));
        history.replaceState(null, '', '#t');
        __omappLoaded();
        check('beforematch from the inside out ' + log, () => log.join() === 'inner:until-found,outer:until-found');
        check('revealed', () => !document.getElementById('outer').hasAttribute('hidden') && !document.getElementById('inner').hasAttribute('hidden'));
        check(':target', () => document.querySelector(':target')?.id === 't');
        "#,
  );
}

#[test]
fn idle_callbacks_get_the_time_until_the_next_frame() {
  let (.., result) = offscreen_page(
    r#"
        const idle = options => new Promise(resolve => requestIdleCallback(deadline => resolve([deadline.didTimeout, deadline.timeRemaining()]), options));
        const [late, quiet] = await idle();
        same(late, false, 'not late');
        if (!(quiet > 40 && quiet <= 50)) throw Error('an idle page gets 50 ms: ' + quiet);
        let animating = true; const spin = () => { if (animating) requestAnimationFrame(spin); }; requestAnimationFrame(spin);
        await new Promise(resolve => requestAnimationFrame(resolve));
        const [, busy] = await idle();
        animating = false;
        if (!(busy <= 17)) throw Error('an animating page gets the time to the next frame: ' + busy);
        const order = []; const first = requestIdleCallback(() => order.push(1)); requestIdleCallback(() => order.push(2)); cancelIdleCallback(first);
        await idle(); same(order, [2], 'cancel');
        "#,
  );
  assert_eq!(result, "ok");
}

#[test]
fn observers_focus_clones_and_arguments_follow_the_standard() {
  let (_host, engine) = css_page(
    "<html><body><form id='f'><input id='i'></form><div id='other'><p id='p'></p></div><section id='list'></section></body></html>",
  );
  engine
    .eval(
      r#"
        const f = document.getElementById('f'), i = document.getElementById('i'), p = document.getElementById('p');
        // A removed node keeps the subtree observers of its old ancestors until the delivery.
        const watcher = new MutationObserver(() => {});
        watcher.observe(document.getElementById('other'), { attributes: true, subtree: true });
        p.remove();
        p.setAttribute('x', '1');
        document.getElementById('list').append(document.createElement('b'));
        let taken = watcher.takeRecords();
        if (taken.length !== 1 || taken[0].target !== p || taken[0].attributeName !== 'x') throw Error('Transient ' + taken.length);
        // Observers see the changes of a blur listener that runs while an element is replaced.
        const formObserver = new MutationObserver(() => {});
        formObserver.observe(f, { attributes: true, childList: true });
        i.addEventListener('blur', () => f.setAttribute('data-touched', ''));
        i.focus();
        if (document.activeElement !== i) throw Error('Focus');
        i.replaceWith(document.createElement('input'));
        taken = formObserver.takeRecords().map(r => r.type + ':' + (r.attributeName ?? ''));
        if (!taken.includes('attributes:data-touched') || !taken.includes('childList:')) throw Error('Blur change ' + taken.join());
        // As in Chrome, a move loses the focus, and moveBefore() keeps it.
        const input = document.createElement('input');
        document.body.append(input);
        input.focus();
        let blurred = 0;
        input.addEventListener('blur', () => blurred++);
        document.body.append(input);
        if (document.activeElement !== document.body || blurred !== 1) throw Error('Move keeps the focus');
        input.focus();
        document.body.moveBefore(input, null);
        if (document.activeElement !== input || blurred !== 1) throw Error('moveBefore loses the focus');
        // A clonable shadow root is copied, also by a shallow clone.
        const host = document.createElement('div'), wrapper = document.createElement('section');
        host.attachShadow({ mode: 'open', clonable: true }).innerHTML = '<span>s</span>';
        wrapper.append(host);
        const copy = wrapper.cloneNode(true).firstChild, plain = document.createElement('div');
        plain.attachShadow({ mode: 'open' });
        if (copy.shadowRoot?.innerHTML !== '<span>s</span>' || !copy.shadowRoot.clonable || plain.cloneNode().shadowRoot) throw Error('Clone shadow');
        if (host.cloneNode(false).shadowRoot?.firstChild?.localName !== 'span') throw Error('Shallow clone shadow');
        // Namespaces count in isEqualNode().
        if (document.createElementNS('http://www.w3.org/2000/svg', 'a').isEqualNode(document.createElement('a'))) throw Error('isEqualNode namespace');
        if (!document.createElement('a').isEqualNode(document.createElement('a'))) throw Error('isEqualNode');
        // Arguments are checked as WebIDL says.
        let error = null;
        try { document.body.insertBefore(document.createElement('i')); } catch (e) { error = e; }
        if (!(error instanceof TypeError)) throw Error('insertBefore with one argument');
        error = null;
        try { document.body.setAttribute('x'); } catch (e) { error = e; }
        if (!(error instanceof TypeError)) throw Error('setAttribute with one argument');
        if (Node.prototype.insertBefore.length !== 2 || Node.prototype.removeChild.length !== 1 || Node.prototype.cloneNode.length !== 0 || Element.prototype.setAttribute.length !== 2) throw Error('Lengths');
        // DataTransfer items and clearData() keep the data store in step.
        const data = new DataTransfer();
        data.setData('text', 'a');
        data.setData('text/html', '<b>');
        data.items.remove(data.items.findIndex(item => item.type === 'text/html'));
        if (data.getData('text/html') || data.types.join() !== 'text/plain') throw Error('items.remove');
        data.clearData('text');
        if (data.getData('text/plain') || data.types.length) throw Error('clearData');
        // Native scroll events are trusted.
        const box = document.createElement('div');
        box.style.overflow = 'auto';
        document.body.append(box);
        let trustedScroll;
        box.addEventListener('scroll', e => trustedScroll = e.isTrusted);
        box.scrollTo(5, 5);
        __omappLayout();
        if (trustedScroll !== true) throw Error('Scroll event is not trusted ' + trustedScroll);
    "#,
      "test",
    )
    .unwrap();
}

#[test]
fn dispatch_resets_targets_and_follows_window_event_and_activation_rules() {
  let (.., result) = offscreen_page(
    r#"
        const host = document.createElement('div'), shadow = host.attachShadow({ mode: 'closed' }), slot = shadow.appendChild(document.createElement('slot'));
        let event = new FocusEvent('x', { relatedTarget: new XMLHttpRequest() });
        slot.dispatchEvent(event);
        same([event.target, event.relatedTarget], [null, null], 'targets reset after a dispatch in a shadow tree');
        event = new FocusEvent('x', { relatedTarget: slot });
        new XMLHttpRequest().dispatchEvent(event);
        same(event.relatedTarget === host, true, 'a related target is retargeted for other targets');
        event = new FocusEvent('x', { relatedTarget: shadow, cancelable: true });
        event.preventDefault();
        same([host.dispatchEvent(event), event.relatedTarget], [false, null], 'early return');
        const inner = shadow.appendChild(document.createElement('p'));
        event = new FocusEvent('x', { relatedTarget: inner });
        document.body.addEventListener('x', () => document.body.append(inner), { once: true });
        document.body.dispatchEvent(event);
        same(event.relatedTarget === host, true, 'related target as seen at the last target');
        inner.remove();
        // A click that does not bubble activates only its target.
        const box = document.body.appendChild(document.createElement('input'));
        box.type = 'checkbox';
        box.appendChild(new Text('x')).dispatchEvent(new MouseEvent('click'));
        same(box.checked, false, 'no activation of a parent');
        const one = document.body.appendChild(document.createElement('input')), two = document.body.appendChild(document.createElement('input'));
        one.type = two.type = 'radio';
        one.name = two.name = 'group';
        two.checked = true;
        one.onclick = e => { one.type = 'date'; e.preventDefault(); };
        one.dispatchEvent(new MouseEvent('click', { cancelable: true }));
        same([one.checked, two.checked], [false, true], 'a canceled click of a radio that changed its type');
        // `window.event` is replaceable, and `performance` is an EventTarget.
        let seen;
        performance.addEventListener('x', e => seen = globalThis.event === e);
        performance.dispatchEvent(new Event('x'));
        same([seen, globalThis.event], [true, undefined], 'window.event for another target');
        globalThis.event = 'mine';
        document.body.addEventListener('y', () => seen = globalThis.event, { once: true });
        document.body.dispatchEvent(new Event('y'));
        same([seen, globalThis.event], ['mine', 'mine'], 'a replaced window.event');
        same([window instanceof Window, window.constructor === Window], [true, true], 'Window');
        same(new KeyboardEvent('keydown', { key: 'a', isTrusted: true, which: 3 }).which, 3, 'keyboard init with other members');
        const text = document.createEvent('TextEvent');
        text.initTextEvent('textInput', true, true, window, 'a');
        same([text instanceof UIEvent, text.data], [true, 'a'], 'TextEvent');
        same(typeof new Blob(['a']).textStream().getReader, 'function', 'Blob.textStream()');
        const wheel = new WheelEvent('wheel', { deltaY: 100 });
        same([wheel.wheelDeltaY, wheel.wheelDelta, new WheelEvent('wheel', { wheelDeltaY: 120 }).wheelDelta], [-100, -100, 120], 'legacy wheel deltas');
        const legacy = [];
        document.body.addEventListener('mousewheel', e => legacy.push(e.type), { once: true });
        document.body.dispatchEvent(new WheelEvent('wheel', { bubbles: true }));
        __omappDispatch('wheel', [document.body._id], { clientX: 1, clientY: 1, deltaY: 30 });
        same(legacy, ['mousewheel'], 'only a trusted wheel event reaches mousewheel listeners');
        const touch = new Touch({ identifier: 1, target: document.body, clientX: 5 }), touches = new TouchEvent('touchstart', { touches: [touch] }).touches;
        same([touches.item(0) === touch, String(touches), touch.pageX, 'ontouchstart' in window], [true, '[object TouchList]', 5, false], 'Touch and TouchEvent without touch handlers');
        same([new DeviceOrientationEvent('x', { alpha: 3 }).beta, new DeviceMotionEvent('x').acceleration, document.createEvent('DeviceMotionEvent').interval], [null, null, 0], 'device events');
        const caps = ['OFF', 'on', 'Words', 'bogus', ''].map(value => { const el = document.createElement('div'); el.setAttribute('autocapitalize', value); return el.autocapitalize; });
        same([...caps, document.createElement('div').autocapitalize, new PointerEvent('pointerdown').persistentDeviceId], ['none', 'sentences', 'words', 'sentences', '', '', 0], 'autocapitalize and persistentDeviceId');
        const outer = document.body.appendChild(document.createElement('div'));
        outer.dir = 'rtl';
        const middle = outer.attachShadow({ mode: 'open' }).appendChild(document.createElement('div')), deep = middle.attachShadow({ mode: 'open' }).appendChild(document.createElement('span'));
        same([deep.matches(':dir(rtl)'), middle.matches(':dir(rtl)'), deep.closest(':dir(ltr)')], [true, true, null], ':dir() in scripts crosses nested shadow roots');
        outer.remove();
        same([webkitURL === URL, Object.keys(window).includes('webkitURL'), URL.length, URLSearchParams.length, URLSearchParams.prototype.delete.length], [true, false, 1, 0, 1], 'URL lengths and webkitURL');
        "#,
  );
  assert_eq!(result, "ok");
}

#[test]
fn document_accessors_follow_the_html_standard() {
  let (.., result) = offscreen_page(
    r#"
        const list = document.body.appendChild(document.createElement('div'));
        list.innerHTML = '<table>  <tr><td>a</td>  <td>b</td></tr>  </table><div style="visibility:hidden"><p><span style="visibility:visible">c</span></p>\n<div style="visibility:visible">d</div></div>';
        same(list.innerText, 'a\tb\nc\nd', 'innerText skips table spaces and the line breaks of hidden boxes');
        list.remove();
        document.cookie = '';
        document.cookie = 'a=b';
        document.cookie = 'c=\0';
        same(document.cookie, 'a=b', 'empty cookies and control characters are ignored');
        document.cookie = 'a=; expires=Thu, 01 Jan 1970 00:00:00 GMT';
        document.body.innerHTML = '<form id=f1></form><form id=f2></form><p name=n></p><svg><a href=x name=n></a></svg><img>';
        document.body.append(document.createElementNS('http://www.w3.org/2000/svg', 'img'));
        same([document.forms.item('f2').id, document.forms.item(-1)], ['f1', null], 'item() takes a number');
        same([document.getElementsByName('n').length, document.links.length, document.images.length], [1, 0, 1], 'only HTML elements');
        same([document.plugins === document.embeds, document.applets.length], [true, 0], 'plugins and applets');
        const svg = document.implementation.createDocument('http://www.w3.org/2000/svg', 'svg');
        svg.title = 'a';
        same([svg.title, svg.documentElement.firstChild.namespaceURI], ['a', 'http://www.w3.org/2000/svg'], 'SVG title');
        const xml = document.implementation.createDocument(null, 'foo');
        xml.title = 'a';
        same(xml.title, '', 'no title in other XML documents');
        const html = document.implementation.createHTMLDocument('');
        html.head.remove();
        html.querySelector('title')?.remove();
        html.title = 'a';
        same(html.title, '', 'no head, no title');
        document.body.innerHTML = '<div><details><summary>a</summary>b</details></div><input dir=auto type=checkbox value="\u05D0">';
        same(document.body.firstChild.innerText, 'a', 'closed details');
        same(document.querySelector('input').matches(':dir(ltr)'), true, 'a checkbox is left-to-right');
        document.body.textContent = '';
        "#,
  );
  assert_eq!(result, "ok");
}

#[test]
fn a_press_after_a_lost_release_is_a_new_press() {
  checked_page(
    "<body><button id=a>a</button><button id=b>b</button></body>",
    r#"
        const [a, b] = document.querySelectorAll('button'), log = [];
        for (const type of ['pointerdown', 'lostpointercapture', 'click']) document.addEventListener(type, e => log.push(type + ':' + e.target.id));
        a.addEventListener('pointerdown', e => a.setPointerCapture(e.pointerId));
        const send = (type, node, button, buttons) => __omappDispatch(type, [node._id], { clientX: 5, clientY: 5, button, buttons });
        // A native menu or an open select list takes the release of this press.
        send('pointerdown', a, 2, 2); send('pointermove', a, 0, 0);
        send('pointerdown', b, 0, 1); send('pointerup', b, 0, 0);
        check('the next press clicks: ' + log, () => log.join() === 'pointerdown:a,lostpointercapture:a,pointerdown:b,click:b');
        log.length = 0;
        send('pointerdown', b, 0, 1); send('pointerdown', b, 2, 3); send('pointerup', b, 2, 1); send('pointerup', b, 0, 0);
        check('a second button is part of the press: ' + log, () => log.join() === 'pointerdown:b,click:b');
        "#,
  );
}

#[test]
fn space_clicks_only_the_control_that_took_the_keydown() {
  checked_page(
    "<body><button id=a>a</button><button id=b>b</button><input type=checkbox id=c></body>",
    r#"
        const [a, b] = document.querySelectorAll('button'), c = document.getElementById('c'), log = [];
        document.addEventListener('click', e => log.push(e.target.id));
        const key = type => __omappDispatch(type, [], { key: ' ', code: 'Space', keyCode: 32 });
        a.focus(); key('keydown'); key('keyup');
        check('a press clicks: ' + log, () => log.splice(0).join() === 'a');
        a.addEventListener('keydown', e => e.preventDefault(), { once: true });
        key('keydown'); key('keyup');
        check('a canceled keydown does not click: ' + log, () => log.splice(0).join() === '');
        a.addEventListener('keydown', () => b.focus(), { once: true });
        key('keydown'); key('keyup');
        check('a moved focus does not click: ' + log, () => document.activeElement === b && log.splice(0).join() === '');
        c.focus(); key('keydown'); key('keyup');
        check('a checkbox toggles once', () => c.checked && log.join() === 'c');
        "#,
  );
}

#[test]
fn a_page_drag_ends_the_pointer_capture() {
  checked_page(
    "<body><div id=a draggable=true>a</div><button id=b>b</button></body>",
    r#"
        const a = document.getElementById('a'), b = document.getElementById('b'), log = [];
        for (const type of ['pointercancel', 'lostpointercapture', 'pointerdown', 'click']) document.addEventListener(type, e => log.push(type + ':' + e.target.id));
        a.addEventListener('pointerdown', e => a.setPointerCapture(e.pointerId));
        const send = (type, node, x, buttons) => __omappDispatch(type, [node._id], { clientX: x, clientY: 5, button: 0, buttons });
        send('pointerdown', a, 5, 1); send('pointermove', a, 6, 1); send('pointermove', a, 30, 1); send('pointermove', a, 40, 1); send('pointerup', a, 40, 0);
        send('pointerdown', b, 40, 1); send('pointerup', b, 40, 0);
        check('the next click goes to its target: ' + log, () => log.join() === 'pointerdown:a,pointercancel:a,lostpointercapture:a,pointerdown:b,click:b');
        "#,
  );
}

#[test]
fn tab_stops_once_at_a_radio_group() {
  checked_page(
    "<body><input id=s><input type=radio name=g id=g1><input type=radio name=g id=g2 checked><input type=radio name=g id=g3>\
         <input type=radio name=h id=h1><input type=radio name=h id=h2><input type=radio id=n1><input type=radio id=n2><input id=e></body>",
    r#"
        const $ = id => document.getElementById(id);
        const walk = (from, shiftKey, count) => { $(from).focus(); const out = []; for (let i = 0; i < count; i++) { __omappDispatch('keydown', [], { key: 'Tab', shiftKey }); out.push(document.activeElement.id); } return out.join(); };
        const next = walk('s', false, 5), back = walk('e', true, 5);
        check('forward: ' + next, () => next === 'g2,h1,n1,n2,e');
        check('backward: ' + back, () => back === 'n2,n1,h2,g2,s');
        "#,
  );
}

#[test]
fn number_inputs_hide_text_that_is_no_number_like_chrome() {
  checked_page(
    "<body><form><input id=n type=number required></form></body>",
    r#"
        const n = document.getElementById('n'), log = [];
        n.addEventListener('input', e => log.push(e.data + '=' + n.value));
        n.focus(); __omappInput('a'); __omappInput('1'); __omappInput('e');
        check('typing: ' + log, () => log.join() === '1=1,e=');
        check('bad input', () => n.validity.badInput && !n.checkValidity() && Number.isNaN(n.valueAsNumber));
        __omappInput('2');
        check('the typed text stays: ' + n.value, () => n.value === '1e2' && n.valueAsNumber === 100 && n.checkValidity());
        __omappInput('x-');
        check('letters go: ' + JSON.stringify(__omappEditing().text), () => __omappEditing().text === '1e2-' && n.value === '');
        n.value = ''; check('a script set clears the text', () => __omappEditing().text === '' && !n.validity.badInput && n.validity.valueMissing);
        "#,
  );
}

#[test]
fn composed_text_and_script_values_follow_maxlength_like_chrome() {
  checked_page(
    "<body><form id=f><input id=a maxlength=3 minlength=2></form></body>",
    r#"
        const a = document.getElementById('a'), log = [];
        a.addEventListener('compositionend', () => log.push('end:' + a.value));
        a.focus(); __omappInput('x'); __omappInput('ni hao', null, null, true);
        check('the composition can be longer', () => a.value === 'xni hao');
        __omappInput('你好吗');
        check('its commit is cut: ' + a.value, () => a.value === 'x你好' && a.checkValidity() && log.join() === 'end:x你好');
        __omappInput('zz', null, null, true); __omappInput('再');
        check('a full field takes nothing: ' + a.value, () => a.value === 'x你好' && log.length === 2 && __omappEditing().marked === null);
        "#,
  );
}

#[test]
fn length_checks_only_see_the_edits_of_the_user() {
  checked_page(
    "<body><form><input id=a maxlength=5 minlength=3></form></body>",
    r#"
        const a = document.getElementById('a');
        a.focus(); __omappInput('ab'); a.blur();
        check('the user typed too little', () => a.validity.tooShort);
        a.value = 'x'; check('a script can', () => a.checkValidity());
        a.value = 'too long'; check('a script can write more', () => a.checkValidity());
        "#,
  );
}

#[test]
fn arrow_down_leaves_an_empty_first_line_of_a_textarea() {
  checked_page(
    "<body><textarea id=t></textarea></body>",
    r#"
        const t = document.getElementById('t'), at = [], key = key => { __omappDispatch('keydown', [], { key }); at.push(t.selectionStart); };
        t.value = '\nabc\n\ud83d\ude00'; t.focus(); t.setSelectionRange(0, 0);
        key('ArrowDown'); t.setSelectionRange(2, 2); key('ArrowDown'); key('ArrowUp'); key('ArrowUp');
        check('places: ' + at, () => at[0] === 1 && (at[1] === 5 || at[1] === 7) && at[3] === 0);
        "#,
  );
}
