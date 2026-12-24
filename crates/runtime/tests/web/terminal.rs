use omapp_runtime::{
  dom::Document, host::Host, host::context::JsContext, jsc::JavaScriptCore, jsc::Role, render::Page,
};
use std::{cell::RefCell, rc::Rc};

/// A preload script that makes sessions for its page, and the page.
struct Contexts {
  preload: JsContext,
  page: JsContext,
}

fn contexts(features: &str) -> Contexts {
  let host = Rc::new(RefCell::new(Host::default()));
  {
    let mut host = host.borrow_mut();
    let features =
      omapp_runtime::bundle::Package::parse(Some(&format!(r#"{{"features":{features}}}"#)))
        .unwrap()
        .features;
    host.update_app(|app| app.features = features);
    host.store.borrow_mut().pages.insert(
      1,
      Page {
        doc: Document::parse("<html><body><terminal id=parsed></terminal></body></html>"),
        dirty: false,
        ..Default::default()
      },
    );
  }
  let api = JavaScriptCore::load().unwrap();
  let preload = JsContext::new(api.clone(), host.clone(), Role::Preload(1)).unwrap();
  preload
        .eval(
            "globalThis.made = []; globalThis.seen = [];
             __omapp.contextBridge.exposeInMainWorld('create', options => {
                 const session = new __omapp.terminal.Session(options);
                 for (const type of ['data', 'exit', 'close']) session.addEventListener(type, event => seen.push([type, event.data ?? event.exitCode ?? null]));
                 made.push(session);
                 return session;
             });
             __omapp.contextBridge.exposeInMainWorld('same', (session, index) => session === made[index]);",
            "terminal-test",
        )
        .unwrap();
  let page = JsContext::new(api, host, Role::Renderer(1)).unwrap();
  Contexts { preload, page }
}

impl Contexts {
  fn tick(&self) {
    self.preload.tick().unwrap();
    self.page.tick().unwrap();
  }

  fn wait(&self, ready: &str) {
    for _ in 0..5000 {
      self.tick();
      if self.page.eval(ready, "terminal-test").unwrap() == "true" {
        return;
      }
      std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!("The terminal did not finish: {ready}");
  }
}

const SETUP: &str = "globalThis.el = document.getElementById('parsed'); globalThis.events = [];
    globalThis.listen = session => { for (const type of ['data', 'titlechange', 'cwdchange', 'bell', 'exit', 'statuschange', 'resize', 'close'])
        session.addEventListener(type, event => events.push([type, event.data ?? event.exitCode ?? null])); return session; };";

#[test]
fn pages_show_the_sessions_of_their_preload_script() {
  omapp_runtime::host::context::expose_hooks();
  let contexts = contexts(r#"["terminal"]"#);
  let value = |code: &str| contexts.page.eval(code, "terminal-test").unwrap();
  let preload = |code: &str| contexts.preload.eval(code, "terminal-test").unwrap();
  value(SETUP);
  assert_eq!(
    value("[el instanceof HTMLTerminalElement, el.session, el.tabIndex].join()"),
    "true,,0"
  );
  value("globalThis.term = listen(create({ manual: true })); el.session = term");
  assert_eq!(
    value(
      "[el.session === term, same(term, 0), term.closed, term.cols, term.rows, term.pid, term.process].join()"
    ),
    "true,true,false,80,24,,"
  );
  // Only a preload script makes sessions and starts programs.
  for code in ["new term.constructor()", "term.spawn()"] {
    let error = contexts
      .page
      .eval(code, "terminal-test")
      .unwrap_err()
      .to_string();
    assert!(error.contains("is unavailable in this context"), "{error}");
  }
  let error = contexts
    .page
    .eval("el.session = {}", "terminal-test")
    .unwrap_err()
    .to_string();
  assert!(error.contains("Expected a terminal session"), "{error}");
  value(
        "term.output('hello \\x1b[1mworld\\x1b[0m\\r\\n\\x1b]2;my title\\x07\\x1b]7;file:///tmp/a%20b\\x07\\x07');
         term.output(new TextEncoder().encode('bytes'));",
    );
  assert_eq!(value("term.text"), "hello world\nbytes");
  assert_eq!(preload("made[0].text"), "hello world\nbytes");
  assert_eq!(
    value("JSON.stringify(term.cursor)"),
    r#"{"x":5,"y":1,"visible":true,"style":"block"}"#
  );
  // Without a program, the events come before the call returns.
  assert_eq!(
    value("JSON.stringify([events.splice(0), term.title, term.cwd])"),
    r#"[[["titlechange",null],["cwdchange",null],["bell",null]],"my title","/tmp/a b"]"#
  );
  assert_eq!(preload("made[0].title"), "my title");
  // Without a program, the scripts get the input, with the answers of the terminal.
  value("term.input('ls\\r'); term.paste('a\\nb'); term.output('\\x1b[6n')");
  contexts.tick();
  let input = r#"[["data","ls\r"],["data","a\rb"],["data","\u001b[2;6R"]]"#;
  assert_eq!(value("JSON.stringify(events.splice(0))"), input);
  assert_eq!(preload("JSON.stringify(seen.splice(0))"), input);
  value("term.selectAll()");
  assert_eq!(value("term.selectedText"), "hello world\nbytes");
  value("term.clearSelection(); term.reset()");
  assert_eq!(
    value("term.selectedText + term.text + term.alternateScreen"),
    "false"
  );
  // The program status protocol (OSC 7501).
  value(
        "term.output('\\x1b]7501;state=blocked:kind=permission:app=terraform:progress=40:msg=QXBwbHk/\\x1b\\\\');
         term.output('\\x1b]7501;state=working:id=plan:title=UGxhbg==\\x07')",
    );
  contexts.tick();
  assert_eq!(
    value("JSON.stringify([events.splice(0), term.programStatus])"),
    concat!(
      r#"[[["statuschange",null],["statuschange",null]],[{"id":"","state":"blocked","kind":"permission","progress":40,"app":"terraform","title":"","message":"Apply?"},"#,
      r#"{"id":"plan","state":"working","kind":null,"progress":null,"app":"terraform","title":"Plan","message":""}]]"#
    )
  );
  // An input method composes text at the cursor, and the result goes to the program.
  value(
        "el.focus(); for (const type of ['compositionstart', 'compositionupdate', 'compositionend']) el.addEventListener(type, event => events.push([type, event.data]));
         __omappInput('ni', undefined, undefined, true, [2, 2]); globalThis.editing = JSON.stringify(__omappEditing());
         __omappInput('你', undefined, undefined, false); __omappInput('x', undefined, undefined, false)",
    );
  contexts.tick();
  assert_eq!(
    value("JSON.stringify([events.splice(0), JSON.parse(editing).text, __omappEditing().text])"),
    r#"[[["compositionstart",""],["compositionupdate","ni"],["compositionend","你"],["data","你"],["data","x"]],"ni",""]"#
  );
  // The clipboard commands of the page copy the selection and paste to the program.
  value("term.output('copy me'); term.selectAll()");
  assert_eq!(value("__omappClipboard('copy')['text/plain']"), "copy me");
  value("__omappClipboard('paste', { 'text/plain': 'pasted' })");
  contexts.tick();
  assert_eq!(
    value("JSON.stringify(events.splice(0))"),
    r#"[["data","pasted"]]"#
  );
  // A session shows in one element, and it stays open without one.
  value(
    "globalThis.other = document.createElement('terminal'); document.body.append(other); other.session = create({ manual: true }); other.session.output('second')",
  );
  assert_eq!(
    value("[other.session.text, term.text].join()"),
    "second,copy me"
  );
  value("globalThis.second = other.session; other.session = term");
  assert_eq!(
    value("[el.session, other.session === term, second.closed].join()"),
    ",true,false"
  );
  value("other.session = null; el.session = term");
  assert_eq!(
    value("[other.session, term.text, __omappEditing() !== null].join()"),
    ",copy me,true"
  );
  // The preload script reaches the element through its `document`.
  preload(
    "document.getElementById('parsed').session = made[1]; globalThis.read = document.getElementById('parsed').session === made[1]",
  );
  assert_eq!(
    value("[el.session === second, term.closed].join()") + &preload("read"),
    "true,falsetrue"
  );
  // A session stays in its window.
  let error = contexts
    .preload
    .eval(
      "__omapp.ipcRenderer.send('session', made[0])",
      "terminal-test",
    )
    .unwrap_err()
    .to_string();
  assert!(error.contains("could not be cloned"), "{error}");
  // An element that moves in the document, or leaves it, keeps its session until `close()`.
  contexts.tick();
  value("listen(second); document.body.prepend(el)");
  contexts.tick();
  assert_eq!(value("[second.closed, events.length].join()"), "false,0");
  preload("seen.length = 0");
  value("el.remove()");
  contexts.tick();
  value("document.body.append(el)");
  contexts.tick();
  assert_eq!(
    value("JSON.stringify([second.closed, el.session === second, events.length])"),
    "[false,true,0]"
  );
  value("el.remove(); second.close()");
  contexts.tick();
  assert_eq!(
    value("JSON.stringify([second.closed, el.session, events.splice(0)])"),
    r#"[true,null,[["close",null]]]"#
  );
  assert_eq!(
    preload("JSON.stringify([made[1].closed, seen.splice(0)])"),
    r#"[true,[["close",null]]]"#
  );
  let error = contexts
    .page
    .eval("second.text", "terminal-test")
    .unwrap_err()
    .to_string();
  assert!(error.contains("The terminal session is closed"), "{error}");
  // `close()` ends a session in both contexts.
  value("other.session = term");
  preload("made[0].close()");
  contexts.tick();
  assert_eq!(
    value(
      "JSON.stringify([term.closed, other.session, events.splice(0), create({ manual: true }).closed])"
    ),
    r#"[true,null,[["close",null]],false]"#
  );
  assert_eq!(
    preload("JSON.stringify(seen.splice(0))"),
    r#"[["close",null]]"#
  );
}

#[test]
fn sessions_run_programs() {
  let contexts = contexts(r#"["terminal"]"#);
  let value = |code: &str| contexts.page.eval(code, "terminal-test").unwrap();
  let preload = |code: &str| contexts.preload.eval(code, "terminal-test").unwrap();
  value(SETUP);
  // The program starts with the session.
  let pid = value(if cfg!(windows) {
    "globalThis.root = 'C:\\\\'; globalThis.term = listen(create({ command: ['cmd.exe', '/d', '/v:on', '/c', 'echo in !CD!& set /p line=& echo got !line! !NAME!& exit 3'], cwd: root, env: { NAME: 'env' } })); term.pid"
  } else {
    "globalThis.root = '/'; globalThis.term = listen(create({ command: ['/bin/sh', '-c', 'printf \"in %s\" \"$PWD\"; read line; echo \"got $line $NAME\"; exit 3'], cwd: root, env: { NAME: 'env', PATH: '/usr/bin:/bin' } })); term.pid"
  });
  assert!(pid.parse::<u32>().unwrap() > 0, "{pid}");
  contexts.wait("term.text.includes('in ' + root)");
  assert_eq!(value("term.process.pid"), pid);
  assert_eq!(value("term.cwd === root"), "true");
  value("term.input('hi\\r')");
  contexts.wait("events.some(event => event[0] === 'exit') && term.text.includes('got hi env')");
  assert_eq!(
    value("JSON.stringify([events.filter(event => event[0] === 'exit'), term.pid, term.process])"),
    r#"[[["exit",3]],null,null]"#
  );
  // The preload script can get its events one task after the page.
  contexts.tick();
  assert_eq!(
    preload("JSON.stringify(seen.filter(event => event[0] === 'exit'))"),
    r#"[["exit",3]]"#
  );
  // A command line runs in the shell of the user, and a signal ends it.
  value("events.length = 0; term.reset()");
  preload(if cfg!(windows) {
    r#"made[0].spawn('echo "started" & pause')"#
  } else {
    "made[0].spawn('printf started; sleep 30')"
  });
  contexts.wait("term.text.includes('started')");
  value("term.kill('SIGTERM')");
  contexts.wait("events.some(event => event[0] === 'exit')");
  let error = contexts
    .page
    .eval("create({ command: ['/no/such/program'] })", "terminal-test")
    .unwrap_err()
    .to_string();
  assert!(error.contains("Cannot start the program"), "{error}");
}

#[test]
fn sessions_need_the_terminal_feature() {
  let contexts = contexts("[]");
  let error = contexts
    .page
    .eval("create()", "terminal-test")
    .unwrap_err()
    .to_string();
  assert!(
    error.contains(
      r#"The terminal feature is disabled. Add "terminal" to "features" in package.json"#
    ),
    "{error}"
  );
  contexts.tick();
}

#[test]
fn sessions_find_text_jump_to_prompts_and_report_links() {
  omapp_runtime::host::context::expose_hooks();
  let contexts = contexts(r#"["terminal"]"#);
  let value = |code: &str| contexts.page.eval(code, "terminal-test").unwrap();
  value(SETUP);
  value(
    "globalThis.term = create({ manual: true, scrollback: 0 }); el.session = term;
     term.output('\\x1b]133;A\\x07$ \\x1b]133;B\\x07grep Foo\\r\\n\\x1b]133;C\\x07foo bar\\r\\n日本 foo\\r\\n\\x1b]133;A\\x07$ ')",
  );
  let found = |code: &str| value(&format!("JSON.stringify({code}) + '|' + term.selectedText"));
  assert_eq!(
    found("term.find('foo')"),
    r#"{"start":{"x":7,"y":0},"end":{"x":9,"y":0},"index":0,"count":3}|Foo"#
  );
  assert_eq!(
    found("term.find('foo', { caseSensitive: true })"),
    r#"{"start":{"x":0,"y":1},"end":{"x":2,"y":1},"index":0,"count":2}|foo"#
  );
  assert_eq!(
    found("term.find('foo', { caseSensitive: true })"),
    r#"{"start":{"x":5,"y":2},"end":{"x":7,"y":2},"index":1,"count":2}|foo"#
  );
  assert_eq!(
    found("term.find('foo', { caseSensitive: true, backwards: true })"),
    r#"{"start":{"x":0,"y":1},"end":{"x":2,"y":1},"index":0,"count":2}|foo"#
  );
  assert_eq!(
    found("term.find('本 f.o', { regex: true })"),
    r#"{"start":{"x":2,"y":2},"end":{"x":7,"y":2},"index":0,"count":1}|本 foo"#
  );
  assert_eq!(
    found(
      "term.findAll('foo', { caseSensitive: true }).map(match => [match.start.x, match.end.y])"
    ),
    "[[0,1],[5,2]]|本 foo"
  );
  assert_eq!(found("term.find('f.o')"), "null|");
  // A search after new output sees it.
  assert_eq!(value("term.output('foo'); term.find('foo').count"), "4");
  assert_eq!(value("term.prompts.join()"), "0,3");
  // The scrollback holds no rows, so the screen keeps all rows.
  value("term.output('\\r\\n'.repeat(30))");
  assert_eq!(value("term.prompts.join()"), "");
  // A click on a link gives its URL, and the app opens it if it wants.
  value(
    "term.reset(); term.output('\\x1b]8;;https://a.test/\\x1b\\\\link\\x1b]8;;\\x1b\\\\');
     term.addEventListener('link', event => events.push(['link', event.url]));
     __omappDispatch('pointerdown', [el._id], { pointerId: 1, clientX: 12, clientY: 4, buttons: 1 });
     __omappDispatch('pointerup', [el._id], { pointerId: 1, clientX: 12, clientY: 4, buttons: 0 })",
  );
  contexts.tick();
  assert_eq!(
    value("JSON.stringify(events.splice(0))"),
    r#"[["link","https://a.test/"]]"#
  );
}

#[test]
fn session_getters_see_each_change_of_the_session() {
  omapp_runtime::host::context::expose_hooks();
  let contexts = contexts(r#"["terminal"]"#);
  let value = |code: &str| contexts.page.eval(code, "terminal-test").unwrap();
  value(SETUP);
  value("globalThis.term = create({ manual: true }); el.session = term");
  // Reads in one task share one state, and a change in the task still shows.
  assert_eq!(
    value(
      "const x = term.cursor.x; term.output('ab\\x1b]2;new title\\x07'); [x, term.cursor.x, term.cols, term.title].join()"
    ),
    "0,2,80,new title"
  );
  contexts.tick();
  assert_eq!(value("term.title"), "new title");
  value("term.programStatus.push(1)");
  assert_eq!(value("term.programStatus.length"), "0");
}

#[test]
fn manual_sessions_give_events_before_a_call_returns() {
  let contexts = contexts(r#"["terminal"]"#);
  let value = |code: &str| contexts.page.eval(code, "terminal-test").unwrap();
  let preload = |code: &str| contexts.preload.eval(code, "terminal-test").unwrap();
  value(SETUP);
  value(
    "globalThis.term = create({ manual: true, deviceAttributes: [1, 2], scrollbackLines: 1000 }); term.resize(20, 4);
     globalThis.log = []; globalThis.take = () => JSON.stringify(log.splice(0));
     for (const type of ['data', 'titlechange', 'bell', 'copy', 'resize', 'scroll', 'screenchange', 'selectionchange'])
       term.addEventListener(type, event => log.push(event.data === undefined ? type : [event.data, event.reply]))",
  );
  assert_eq!(
    value("term.output('\\x1b[c\\x1b[6n\\x07'); term.input('x'); take()"),
    r#"[["\u001b[?1;2c",true],["\u001b[1;1R",true],"bell",["x",false]]"#
  );
  // The other context gets them in its next task, in the same order.
  assert_eq!(preload("seen.length"), "0");
  contexts.tick();
  assert_eq!(
    preload("JSON.stringify(seen.splice(0))"),
    r#"[["data","\u001b[?1;2c"],["data","\u001b[1;1R"],["data","x"]]"#
  );
  // Events that a listener causes come after the events of the call.
  assert_eq!(
    value(
      "term.addEventListener('bell', () => { term.input('nested'); log.push('end'); }, { once: true });
       term.output('\\x07\\x1b[6n'); take()"
    ),
    r#"[["\u001b[1;1R",true],"bell","end",["nested",false]]"#
  );
  // Old output has no effects.
  assert_eq!(
    value(
      "term.output('\\x1b[c\\x07\\x1b]52;c;aGk=\\x07\\x1b]2;a\\x07\\x1b]2;b\\x07', { replay: true }); take() + term.title"
    ),
    r#"["titlechange"]b"#
  );
  assert_eq!(
    value(
      "term.output('1\\r\\n2\\r\\n3\\r\\n4\\r\\n5'); term.scrollToTop(); term.selectAll(); term.clearSelection(); term.output('\\x1b[?1049h'); take()"
    ),
    r#"["scroll","scroll","selectionchange","selectionchange","screenchange"]"#
  );
  // An option can change later.
  assert_eq!(
    value(
      "term.deviceAttributes = [62, 4]; term.output('\\x1b[c'); term.deviceAttributes = null; term.output('\\x1b[c');
       JSON.stringify([log.splice(0), term.deviceAttributes, term.scrollbackLines, term.scrollOnInput, term.wordSeparators])"
    ),
    r#"[[["\u001b[?62;4c",true],["\u001b[?62;22c",true]],null,1000,true,null]"#
  );
  for code in [
    "term.scrollbackLines = -1",
    "term.deviceAttributes = ['a']",
    "term.resize(0, 5)",
  ] {
    assert!(contexts.page.eval(code, "terminal-test").is_err(), "{code}");
  }
  // The colors come from the style of the element, also before a frame.
  assert_eq!(
    value(
      "el.style.color = '#010203'; el.session = term; term.output('\\x1b]10;?\\x07'); el.session = null; take()"
    ),
    r#"[["\u001b]10;rgb:0101/0202/0303\u0007",true]]"#
  );
}

#[test]
fn sessions_give_their_rows_modes_and_state() {
  omapp_runtime::host::context::expose_hooks();
  let contexts = contexts(r#"["terminal"]"#);
  let value = |code: &str| contexts.page.eval(code, "terminal-test").unwrap();
  let json = |code: &str| value(&format!("JSON.stringify({code})"));
  value(SETUP);
  value(
    "globalThis.term = create({ manual: true }); term.resize(6, 3);
     term.output('abcdefgh\\r\\n日x\\r\\n\\x1b[1;38;2;1;2;3mB\\x1b[0m\\r\\n\\x1b]8;;https://a.test/\\x07link')",
  );
  assert_eq!(
    value("[term.cols, term.rows, term.totalRows, term.scrollRow].join()"),
    "6,3,5,2"
  );
  assert_eq!(
    json("term.readRows(0, 3)"),
    concat!(
      r#"[{"text":"abcdef","length":6,"wrapped":false,"columns":null},{"text":"gh","length":2,"wrapped":true,"columns":null},"#,
      r#"{"text":"日x","length":3,"wrapped":false,"columns":[0,2]}]"#
    )
  );
  assert_eq!(
    json("term.readRows(-2, -1, { styles: true })[0].styles"),
    concat!(
      r#"[{"start":0,"end":1,"bold":true,"italic":false,"dim":false,"blink":false,"inverse":false,"invisible":false,"#,
      r#""strikethrough":false,"overline":false,"underline":"none","foreground":66051,"background":null,"underlineColor":null}]"#
    )
  );
  assert_eq!(
    json("[term.linkAt(2, 4), term.linkAt(0, 0), term.linkAt(-1, 0)]"),
    r#"[{"url":"https://a.test/","start":{"x":0,"y":4},"end":{"x":3,"y":4}},null,null]"#
  );
  // The modes of the program.
  assert_eq!(
    json("term.modes"),
    concat!(
      r#"{"applicationCursor":false,"applicationKeypad":false,"bracketedPaste":false,"focusReporting":false,"insert":false,"origin":false,"#,
      r#""wraparound":true,"reverseWraparound":false,"synchronizedOutput":false,"alternateScroll":true,"colorSchemeReporting":false,"#,
      r#""mouseTracking":"none","mouseEncoding":"default","cursorVisible":true,"kittyKeyboard":0}"#
    )
  );
  assert_eq!(
    json(
      "(term.output('\\x1b[?1h\\x1b=\\x1b[?2004h\\x1b[?1004h\\x1b[?1002h\\x1b[?1006h\\x1b[?2026h\\x1b[?25l\\x1b[>5u'), Object.entries(term.modes).filter(([, on]) => on).join(' '))"
    ),
    r#""applicationCursor,true applicationKeypad,true bracketedPaste,true focusReporting,true wraparound,true synchronizedOutput,true alternateScroll,true mouseTracking,drag mouseEncoding,sgr kittyKeyboard,5""#
  );
  // A row that the app follows, and a mark.
  value(
    "globalThis.row = term.track(2); globalThis.mark = term.decorate([{ start: { x: 0, y: 0 }, end: { x: 1, y: 0 }, background: 'red', underline: true }])",
  );
  assert_eq!(json("[row.row, term.track(99)]"), "[2,null]");
  value(
    "mark.update([{ start: { x: 0, y: 1 }, end: { x: 1, y: 1 }, color: '#123456' }]); mark.dispose(); row.dispose()",
  );
  assert_eq!(json("row.row"), "null");
  assert!(
    contexts
      .page
      .eval(
        "term.decorate([{ start: { x: 0, y: 0 }, end: { x: 1, y: 0 }, color: 'no' }])",
        "terminal-test"
      )
      .is_err()
  );
  // The state goes to a new session, also with the normal screen behind the alternate one.
  value(
    "term.output('\\x1b[?2026l\\x1b[?1049hTUI'); globalThis.copy = create({ manual: true }); copy.resize(6, 3); copy.output(term.serialize(), { replay: true });
     globalThis.state = session => JSON.stringify([session.readRows(0, Infinity, { styles: true }), session.readRows(0, Infinity, { screen: 'normal' }), session.modes, session.cursor, session.alternateScreen])",
  );
  assert_eq!(value("state(copy)"), value("state(term)"));
  assert_eq!(
    json("copy.readRows(0, 1, { screen: 'normal' })[0].text"),
    r#""abcdef""#
  );
  // The wheel goes to a program that tracks the mouse, in whole rows.
  assert_eq!(
    json(
      "(events.length = 0, term.addEventListener('data', event => events.push(event.data)), term.wheel(0.5), term.wheel(-2.5, { clientX: 9, clientY: 1 }), events)"
    ),
    r#"["\u001b[<64;2;1M\u001b[<64;2;1M"]"#
  );
}
