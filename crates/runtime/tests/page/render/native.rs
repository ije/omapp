use super::*;

#[test]
#[ignore = "requires the macOS window server"]
fn devtools_executes_async_code_in_main_page_and_preload() {
  run_hidden(
    r#"
        await load('page.html');
        const main = await MCP('execute', { code: 'return __omapp.BrowserWindow.getAllWindows()[0].id' });
        if (main !== String(win.id)) fail('main: ' + main);
        const page = { window: win.id };
        const code = `const value = await new Promise(resolve => setTimeout(() => resolve(42), 10));
          document.body.dataset.value = value;
          return { value, preload: typeof preloadOnly }; // end`;
        const result = JSON.parse(await MCP('execute', { ...page, code }));
        if (result.value !== 42 || result.preload !== 'undefined') fail('page: ' + JSON.stringify(result));
        if (await run("document.body.dataset.value + ':' + typeof value") !== '42:undefined') fail('page state');
        const preload = await MCP('execute', { ...page, preload: true, code: 'return await preloadOnly()' });
        if (preload !== 'ready') fail('preload: ' + preload);
        const error = await MCP('execute', { ...page, code: 'await Promise.reject(new Error("failed"))' }, true);
        if (!error.includes('Error: failed')) fail('rejection: ' + error);
        await MCP('execute', { ...page, code: 'const =' }, true);
        "#,
    &[(
      "page.html",
      "<body><script type='preload'>globalThis.preloadOnly = async () => 'ready';</script></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn devtools_tools_wait_navigate_list_rules_and_keep_console_cursors() {
  run_hidden(
    r#"
        await load('page.html');
        const check = async (step, name, body, test) => { const text = await MCP(name, body); if (!test(text)) fail(step + ': ' + text); return text; };
        await run("setTimeout(() => document.body.append(Object.assign(document.createElement('p'), { id: 'late' })), 100)");
        await check('wait for a later element', 'wait', { window: win.id, selector: '#late' }, text => text === 'Done');
        const text = await MCP('wait', { window: win.id, selector: '#never', timeout: 200 }, true);
        if (!text.includes('still false')) fail('wait timeout: ' + text);
        await check('wait for an async condition', 'wait', { window: win.id, expression: 'new Promise(ok => setTimeout(() => ok(1), 30)) // soon' }, text => text === 'Done');
        const once = await MCP('wait', { window: win.id, expression: 'false', once: true, timeout: 100 }, true);
        if (!once.includes('still false')) fail('wait has no hidden argument: ' + once);
        const dom = JSON.parse(await check('rules', 'dom', { window: win.id, selector: '#box', rules: true }, () => true));
        const rules = dom.rules.map(rule => rule.selector + (rule.at ? ' ' + rule.at : '') + (rule.checked === false ? ' unchecked' : '')).join('|');
        if (rules !== '#box|.a @media (min-width: 1px)|.a|#box @supports (display: grid)|#box @container (min-width: 99999px) unchecked|#box|style attribute') fail('rules: ' + rules);
        await run("const sheet = new CSSStyleSheet(); sheet.replaceSync('.a{order:1}'); document.adoptedStyleSheets = [sheet]; void 0");
        const adopted = JSON.parse(await check('adopted rules', 'dom', { window: win.id, selector: '#box', rules: true }, () => true));
        if (!adopted.rules.some(rule => rule.style.includes('order: 1'))) fail('adopted rules: ' + JSON.stringify(adopted.rules));
        const inner = JSON.parse(await check('shadow', 'dom', { window: win.id, selector: '#host >>> #inner', rules: true }, () => true));
        if (inner.html !== '<b id="inner">in</b>' || inner.rules.map(rule => rule.selector).join() !== 'b') fail('shadow: ' + JSON.stringify(inner));
        await check('shadow root', 'dom', { window: win.id, selector: '#host' }, text => JSON.parse(text).shadow.includes('<b id="inner">in</b>'));
        await check('wait in a shadow root', 'wait', { window: win.id, selector: '#host >>> b' }, text => text === 'Done');
        await check('wait for a frame', 'wait', { window: win.id, until: 'frame' }, text => text === 'Done');
        await run("globalThis.spin = setInterval(() => document.body.style.background = `rgb(${Date.now() % 256}, 0, 0)`, 10)");
        const busyText = await MCP('wait', { window: win.id, until: 'idle', timeout: 500 }, true);
        if (!busyText.includes('still false')) fail('idle while it animates: ' + busyText);
        await run("clearInterval(spin); document.body.style.background = ''");
        await check('wait for idle', 'wait', { window: win.id, until: 'idle' }, text => text === 'Done');
        // CI runners turn on reduced motion in the system.
        const motion = await run("matchMedia('(prefers-reduced-motion: reduce)').matches");
        await check('emulate', 'emulate', { window: win.id, width: 320, height: 200, reduced_motion: 'reduce', color_scheme: 'dark' }, text => text === 'Window ' + win.id + ' viewport: 320x200 Media features set for all windows.');
        await check('emulated media', 'wait', { window: win.id, expression: "matchMedia('(prefers-reduced-motion: reduce)').matches && matchMedia('(prefers-color-scheme: dark)').matches && getComputedStyle(document.body).color === 'rgb(0, 0, 255)'" }, text => text === 'Done');
        await check('system media', 'emulate', { reduced_motion: 'system', color_scheme: 'system' }, () => true);
        await check('system motion', 'wait', { window: win.id, expression: "matchMedia('(prefers-reduced-motion: reduce)').matches === " + motion }, text => text === 'Done');
        await run("console.log('first')");
        const first = await check('console', 'console', {}, text => /^\d+ \[log\] .*first$/m.test(text));
        const number = parseInt(first.trim().split('\n').at(-1));
        await run("console.log('second')");
        await check('console since', 'console', { since: number }, text => !text.includes('first') && text.includes('second'));
        await check('console since keeps the shared cursor', 'console', {}, text => !text.includes('first') && text.includes('second'));
        await check('console read', 'console', {}, text => text === 'No console messages.');
        await run("document.body.dataset.old = '1'");
        const listeners = "String(__omapp.BrowserWindow.fromId(" + win.id + ").webContents.listenerCount('did-fail-load'))";
        const before = await check('listeners', 'evaluate', { expression: listeners }, () => true);
        await check('reload', 'navigate', { window: win.id }, text => text.endsWith('page.html'));
        await check('reload again', 'navigate', { window: win.id }, text => text.endsWith('page.html'));
        await check('reload leaves no listeners', 'evaluate', { expression: listeners }, text => text === before);
        const error = await MCP('navigate', { window: 999 }, true);
        if (error !== 'Uncaught No window 999') fail('navigate error: ' + error);
        await check('reloaded', 'evaluate', { window: win.id, expression: 'document.body.dataset.old ?? "fresh"' }, text => text === 'fresh');
        await check('navigate', 'navigate', { window: win.id, url: 'app:///other.html' }, text => text.endsWith('other.html'));
        await check('navigated', 'evaluate', { window: win.id, expression: 'document.title' }, text => text === 'other');
        "#,
    &[
      (
        "page.html",
        "<style>@media (prefers-reduced-motion: reduce){body{color:blue}} #box{color:red} @media (min-width: 1px){.a{color:blue}} @media (max-width: 1px){.a{color:green}} .a{& span{color:gray}} @supports (display: grid){#box{order:3}} @supports (display: nonsense){#box{order:4}} @container (min-width: 99999px){#box{order:5}} #box{order:6}</style><body><div id='box' class='a' style='margin:1px'></div><div id='host'></div><script>document.getElementById('host').attachShadow({ mode: 'open' }).innerHTML = '<style>b{color:red}</style><b id=\"inner\">in</b>'</script></body>",
      ),
      (
        "other.html",
        "<head><title>other</title></head><body>other</body>",
      ),
    ],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn devtools_debugger_logs_at_logpoints_and_shows_watches() {
  run_hidden(
    r#"
        await load('page.html');
        const tool = (name, body) => MCP(name, { window: win.id, ...body });
        const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
        let text = await tool('debugger', { action: 'break', url: 'omapp:page', line: 4, log: "'doubled', doubled" });
        if (!text.startsWith('Breakpoint')) fail('logpoint: ' + text);
        if (await run('work(5)') !== 11) fail('the logpoint paused');
        for (let n = 0; n < 20 && !(text = await tool('console', {})).includes('doubled 10'); n++) await wait(50);
        if (!text.includes('doubled 10')) fail('logpoint message: ' + text);
        await tool('debugger', { action: 'clear' });
        await tool('debugger', { action: 'break', url: 'omapp:page', line: 4 });
        text = await tool('debugger', { action: 'watch', expression: 'doubled * 10' });
        if (text !== 'Watching 1 expression(s).') fail('watch: ' + text);
        const result = run('work(3)');
        for (let n = 0; n < 40 && !(text = await tool('debugger', { action: 'state' })).startsWith('Paused'); n++) await wait(50);
        if (!text.includes('\nWatch:\n  doubled * 10 = 60')) fail('state: ' + text);
        if (await MCP('evaluate', { frame: 0, expression: 'doubled' }) !== '6') fail('paused frame');
        const paused = await MCP('execute', { window: win.id, code: 'globalThis.wrongFrame = 1' }, true);
        if (!paused.includes('paused')) fail('execute while paused: ' + paused);
        for (const frame of [-1, 'bad', 999]) {
          await MCP('evaluate', { frame, expression: 'globalThis.wrongFrame = 1' }, true);
          await MCP('debugger', { action: 'state', frame }, true);
        }
        const step = await MCP('debugger', { action: 'step_over' });
        if (!step.startsWith('Paused') || await MCP('evaluate', { frame: 0, expression: 'answer' }) !== '7') fail('step: ' + step);
        await tool('debugger', { action: 'unwatch' });
        if ((await tool('debugger', { action: 'state' })).includes('Watch:')) fail('unwatch');
        await tool('debugger', { action: 'clear' });
        await tool('debugger', { action: 'resume' });
        await MCP('evaluate', { window: win.id, frame: 0, expression: 'globalThis.wrongFrame = 1' }, true);
        if (await run('!!globalThis.wrongFrame')) fail('ran in the wrong frame');
        if (await result !== 7) fail('result: ' + await result);
        "#,
    &[(
      "page.html",
      "<body><script>\nglobalThis.work = n => {\n  const doubled = n * 2;\n  const answer = doubled + 1;\n  return answer;\n};\n</script></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn devtools_paint_tracks_visible_content_until_input_and_resets_on_navigation() {
  run_hidden(
    r#"
        const paint = async () => JSON.parse(await MCP('paint', { window: win.id }));
        await load('page.html');
        const first = JSON.parse(await MCP('paint'));
        if (first.window !== win.id || !(first.startup >= first.fcp && first.fcp > 0) || first.fcp !== first.lcp ||
            first.type !== 'text' || !(first.size > 0) || first.final) fail('first ' + JSON.stringify(first));
        await draw();
        const entries = await run("performance.getEntriesByType('paint').map(p => [p.name, p.startTime])");
        if (entries.map(p => p[0]).join() !== 'first-paint,first-contentful-paint' ||
            entries[0][1] !== entries[1][1]) fail('paint entries ' + JSON.stringify(entries));
        await run("document.querySelector('img').style.display = 'block'");
        await appears(paint, p => p.type === 'image', 'image');
        const image = await paint();
        if (image.fcp !== first.fcp || !(image.lcp > first.lcp) || image.size !== 120 * 60) fail('image ' + JSON.stringify(image));
        await run("document.querySelector('img').remove()");
        await draw();
        if ((await paint()).lcp !== image.lcp) fail('lost the largest paint');
        await MCP('input', { window: win.id, action: 'click', x: 30, y: 15 });
        await run("document.body.innerHTML = '<h1 style=\"font-size:72px\">Larger</h1>'");
        await draw();
        const last = await paint();
        if (!last.final || last.lcp !== image.lcp || last.size !== image.size) fail('input ' + JSON.stringify(last));
        await load('empty.html');
        const empty = await paint();
        if (empty.startup !== first.startup || empty.final || empty.fcp !== null ||
            empty.lcp !== null || empty.size !== 0) fail('reset ' + JSON.stringify(empty));
        await run("document.body.innerHTML += '<div style=\"position:absolute;top:300px\">Outside</div>'");
        await draw();
        const outside = await paint();
        // Chrome can count text below the viewport for FCP. Here the renderer culls it before paint.
        if (outside.fcp !== null || outside.lcp !== null) fail('outside ' + JSON.stringify(outside));
        await run("document.body.append('Visible')");
        await draw();
        const next = await paint();
        if (!(next.fcp > 0) || next.fcp !== next.lcp || next.type !== 'text') fail('later ' + JSON.stringify(next));
        "#,
    &[
      (
        "page.html",
        r#"<body>Hi<div style="height:60px;overflow:hidden"><img style="display:none" src="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='120' height='100'%3E%3Crect width='120' height='100' fill='teal'/%3E%3C/svg%3E"></div><div style="position:absolute;top:500px;font-size:80px">Outside</div></body>"#,
      ),
      (
        "empty.html",
        "<body style='background:linear-gradient(teal,white)'><div style='opacity:0'>Hidden</div></body>",
      ),
    ],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn devtools_profile_reports_stages_and_counts_and_memory_reports_native_parts() {
  run_hidden(
    r#"
        await load('page.html');
        await MCP('profile', { action: 'start' });
        await run('for (let n = 0; n < 20; n++) { document.body.innerHTML = "<p>" + "x ".repeat(n) + "</p><div><b>a</b></div>"; document.body.offsetHeight; } 1');
        const report = await MCP('profile', { action: 'stop' });
        for (const part of ['layouts for scripts outside of frames', 'Stages, avg/max ms: Script', ' Restyle ', ' Layout ', 'Counts, sum/avg/max:', ' Restyled ', ' Creates ', 'Node maps of window ', 'nodes ']) {
          if (!report.includes(part)) fail('profile has no ' + part + ': ' + report);
        }
        const memory = JSON.parse(await MCP('memory', {}));
        const window = memory.windows[win.id];
        if (!(window.slots >= window.attached) || !window.maps['layout nodes'] || !(window.native['box tree'].bytes > 0)) fail('memory: ' + JSON.stringify(memory));
        if (!(memory.nativeTotal['text cache'] >= 0) || !memory.main || !(memory.main.heapUsed > 0)) fail('memory total: ' + JSON.stringify(memory));
        "#,
    &[("page.html", "<body></body>")],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn devtools_overlays_give_the_damage_and_the_built_boxes_of_the_last_frame() {
  run_hidden(
    r#"
        await load('page.html');
        const frame = async () => JSON.parse(await MCP('windows', {})).find(item => item.id === win.id).state.overlay;
        if (await frame()) fail('a frame without overlays');
        await MCP('emulate', { window: win.id, overlay: true });
        await draw();
        await run("document.getElementById('b').innerHTML = '<i>x</i>'; 1");
        await draw();
        const { damage, built } = await frame();
        // Only the new text draws again, inside the box at 20, 40 to 80, 120 device pixels.
        const near = ([x, y, w, h]) => x < 80 && y < 120 && x + w > 20 && y + h > 40 && w < 80 && h < 100;
        if (!damage.length || !damage.every(near)) fail('damage: ' + JSON.stringify(damage));
        if (!built.some(([x, y]) => x === 10 && y === 20)) fail('built: ' + JSON.stringify(built));
        await MCP('emulate', { window: win.id, overlay: false });
        if (await frame()) fail('a frame after the overlays');
        "#,
    &[(
      "page.html",
      "<body style='margin:0'><div id='b' style='position:absolute;left:10px;top:20px;width:30px;height:40px;background:blue'></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn devtools_compare_reads_chrome_over_its_protocol_and_explains_failures() {
  run_hidden(
    r#"
        await load('page.html');
        const require = __omapp.module.createRequire(), fs = require('fs'), dir = fs.mkdtempSync(require('os').tmpdir() + '/omapp-fake-chrome-');
        // A Chrome that answers the DevTools protocol over a WebSocket with fixed rects and a 1x1 PNG.
        const chrome = () => {
          const server = require('http').createServer(), png = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==';
          const results = {
            'Browser.getVersion': { product: 'FakeChrome/1' }, 'Target.createTarget': { targetId: 't' }, 'Target.attachToTarget': { sessionId: 's' },
            'Runtime.evaluate': { result: { value: JSON.stringify({ viewport: [400, 300, 2], rects: { '#a': [8, 8, 100, 40], '#a>b:0': [8, 8, 30, 20] }, checked: [], clip: [8, 8, 100, 40] }) } },
            'Page.captureScreenshot': { data: png },
          };
          server.on('upgrade', (request, socket) => {
            const accept = require('crypto').createHash('sha1').update(request.headers['sec-websocket-key'] + '258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest('base64');
            socket.write('HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ' + accept + '\r\n\r\n');
            const send = message => {
              const data = Buffer.from(JSON.stringify(message)), head = Buffer.alloc(data.length < 126 ? 2 : 4);
              head[0] = 0x81;
              if (data.length < 126) head[1] = data.length; else { head[1] = 126; head.writeUInt16BE(data.length, 2); }
              socket.write(Buffer.concat([head, data]));
            };
            let buffer = Buffer.alloc(0);
            socket.on('data', chunk => {
              for (buffer = Buffer.concat([buffer, chunk]); buffer.length >= 2;) {
                let length = buffer[1] & 127, at = 2;
                if (length === 126) [length, at] = [buffer.readUInt16BE(2), 4];
                if (buffer.length < at + 4 + length) return;
                const mask = buffer.subarray(at, at + 4), data = buffer.subarray(at + 4, at + 4 + length).map((byte, n) => byte ^ mask[n % 4]), op = buffer[0] & 15;
                buffer = buffer.subarray(at + 4 + length);
                if (op === 8) return socket.end();
                if (op !== 1) continue;
                const { id, method, sessionId } = JSON.parse(Buffer.from(data).toString());
                send({ id, result: results[method] ?? {} });
                if (method === 'Page.navigate') send({ method: 'Page.loadEventFired', sessionId, params: {} });
              }
            });
          });
          server.listen(0, '127.0.0.1', () => console.error('DevTools listening on ws://127.0.0.1:' + server.address().port + '/devtools/browser/fake'));
        };
        const script = (name, body) => { const path = dir + '/' + name; fs.writeFileSync(path, '#!/usr/bin/env node\n(' + body + ')()\n'); fs.chmodSync(path, 0o755); return path; };
        const fake = script('chrome', chrome), mute = script('mute', () => setInterval(() => {}, 1000)), shot = dir + '/chrome.png';

        const text = await MCP('compare', { window: win.id, selector: '#a', chrome: fake, save: shot });
        const lines = ['FakeChrome/1: 1 of 2 boxes differ by more than 1 px. The screenshots have other sizes: omapp [200,80], Chrome [1,1].', '#a>b:0  Chrome [8,8,30,20]  omapp [8,8,20,20]', 'Wrote the Chrome screenshot to ' + shot, ''];
        if (text !== lines.join('\n')) fail('compare: ' + JSON.stringify(text));
        if (fs.statSync(shot).size < 50) fail('the saved screenshot');
        const missing = await MCP('compare', { window: win.id, chrome: dir + '/none' }, true);
        if (!missing.startsWith('No Chrome at ' + dir + '/none. Install it with: npx')) fail('no Chrome: ' + missing);
        const silent = await MCP('compare', { window: win.id, chrome: mute, timeout: 1000 }, true);
        if (!silent.includes('The start of Chrome took more than 1 s')) fail('a Chrome that does not start: ' + silent);
        fs.rmSync(dir, { recursive: true, force: true });
        "#,
    &[(
      "page.html",
      "<style>#a { width: 100px; height: 40px; background: teal } #a b { display: block; width: 20px; height: 20px; background: gold }</style><div id=a><b></b></div>",
    )],
  );
}

// The real Chrome: set OMAPP_TEST_CHROME to the path of chrome-headless-shell 156.0.8078.80, as the nightly
// workflow does. Without it the test says so and checks nothing; the test above checks the tool with a fake Chrome.
#[test]
#[ignore = "requires the macOS window server and OMAPP_TEST_CHROME"]
fn devtools_compare_finds_no_differences_from_chrome_on_a_simple_page() {
  let Some(chrome) = std::env::var_os("OMAPP_TEST_CHROME") else {
    eprintln!(
      "devtools_compare_finds_no_differences_from_chrome_on_a_simple_page: OMAPP_TEST_CHROME is not set, so Chrome is not checked"
    );
    return;
  };
  let main = r#"
        allow(50000);
        await load('page.html');
        const same = await MCP('compare', { window: win.id, selector: '#a', chrome: CHROME, timeout: 20000 });
        if (!same.includes(': 0 of 2 boxes differ') || !same.includes(' 0% of the pixels')) fail('compare: ' + same);
        // The page now scrolls. The scrollbar must not take any of the body's width.
        await run("document.querySelector('#a b').style.width = '50px'; document.body.style.height = '200vh'; 1");
        const other = await MCP('compare', { window: win.id, chrome: CHROME, timeout: 20000 });
        if (!other.includes(': 0 of 3 boxes differ')) fail('compare after a change: ' + other);
        "#
  .replace("CHROME", &serde_json::json!(chrome.to_string_lossy()).to_string());
  run_hidden(
    &main,
    &[(
      "page.html",
      "<style>#a { width: 100px; height: 40px; background: teal } #a b { display: block; width: 20px; height: 20px; background: gold }</style><div id=a><b></b></div><script>document.title = 'x'</script>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn devtools_profile_lets_the_gc_free_removed_nodes_that_sampled_functions_held() {
  run_hidden(
    r#"
        await load('page.html');
        await MCP('profile', { action: 'start' });
        await run('(() => { const list = document.createElement("div"); list.innerHTML = "<p>x</p>".repeat(3000); document.body.append(list); globalThis.spin = () => { let n = 0; for (let i = 0; i < 1000; i++) n += list.childElementCount; return n }; for (const end = Date.now() + 200; Date.now() < end;) spin(); list.remove(); globalThis.spin = null; return 1 })()');
        for (const end = Date.now() + 1500; Date.now() < end;) await run('1');
        await MCP('memory', { gc: true });
        await run('1');
        const used = JSON.parse(await MCP('memory', {})).windows[win.id];
        await MCP('profile', { action: 'stop' });
        if (used.slots - used.free > 3000) fail('nodes kept: ' + JSON.stringify(used));
        "#,
    &[("page.html", "<body></body>")],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn removed_elements_release_their_css_animations() {
  run_hidden(
    r#"
        await load('page.html');
        await run(`(() => { globalThis.refs = []; globalThis.canceled = 0;
          for (let i = 0; i < 100; i++) { const a = document.createElement('div'); a.className = 'a'; document.body.append(a); refs.push(new WeakRef(a)); }
          document.body.getBoundingClientRect();
          for (const ref of refs) { const a = ref.deref(); a.getAnimations()[0].finished.catch(() => canceled++); a.remove(); }
          return 1; })()`);
        let kept = 100;
        for (let i = 0; i < 30 && kept > 10; i++) {
          await new Promise(resolve => setTimeout(resolve, 100));
          await MCP('memory', { gc: true });
          kept = await run('refs.filter(ref => ref.deref()).length');
        }
        // The GC scans the stack conservatively, so a few can stay.
        if (kept > 10) fail('removed elements with CSS animations stay in memory: ' + kept);
        const canceled = await run('canceled');
        if (canceled !== 100) fail('the CSS animations of removed elements end: ' + canceled);
        "#,
    &[(
      "page.html",
      "<style>@keyframes k { from { opacity: 0 } to { opacity: 1 } } .a { animation: k 1s infinite }</style><body></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn devtools_profile_writes_call_trees() {
  let folder = std::env::temp_dir().join(format!("omapp-cpuprofile-{}", std::process::id()));
  let _ = std::fs::remove_dir_all(&folder);
  run_hidden(
    &format!(
      r#"
        await load('page.html');
        await MCP('profile', {{ action: 'start' }});
        await run('(function spin() {{ const end = Date.now() + 600; while (Date.now() < end); }})()');
        const report = await MCP('profile', {{ action: 'stop', cpuprofile: {folder:?} }});
        if (!report.includes('Wrote the call tree of ')) fail('profile: ' + report);
        "#
    ),
    &[("page.html", "<body></body>")],
  );
  let trees: Vec<serde_json::Value> = std::fs::read_dir(&folder)
    .unwrap()
    .map(|entry| serde_json::from_slice(&std::fs::read(entry.unwrap().path()).unwrap()).unwrap())
    .collect();
  let _ = std::fs::remove_dir_all(&folder);
  let page = trees
    .iter()
    .find(|tree| {
      tree["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|node| node["callFrame"]["functionName"] == "spin")
    })
    .expect("a call tree with the function spin");
  let (nodes, samples) = (
    page["nodes"].as_array().unwrap(),
    page["samples"].as_array().unwrap(),
  );
  assert_eq!(samples.len(), page["timeDeltas"].as_array().unwrap().len());
  // A busy Mac can take more than 30 ms per sample.
  assert!(samples.len() > 10, "{}", samples.len());
  // The time between the first and last samples is in microseconds.
  let time: i64 = page["timeDeltas"]
    .as_array()
    .unwrap()
    .iter()
    .map(|delta| delta.as_i64().unwrap())
    .sum();
  assert!((500_000..1_000_000).contains(&time), "{time}");
  assert!(
    samples
      .iter()
      .all(|id| nodes.iter().any(|node| node["id"] == *id))
  );
  assert!(
    nodes
      .iter()
      .all(|node| node["callFrame"]["scriptId"].is_string())
  );
  assert_eq!(
    nodes
      .iter()
      .map(|node| node["hitCount"].as_u64().unwrap())
      .sum::<u64>(),
    samples.len() as u64
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn devtools_network_lists_the_requests_of_pages() {
  run_hidden(
    r#"
        const server = __omapp.http.createServer((request, response) => { response.setHeader('content-type', 'text/plain'); response.end('hello ' + request.method); });
        await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
        const url = 'http://127.0.0.1:' + server.address().port + '/data';
        await load('page.html');
        await run(`fetch('${url}', { method: 'POST', body: 'abc' }).then(r => r.text()).then(() => new Promise(done => { const x = new XMLHttpRequest(); x.open('GET', '${url}'); x.onload = () => done(1); x.send(); }))`);
        const list = JSON.parse(await MCP('network', { window: win.id, body: 5 }));
        const shown = list.map(item => [item.kind, item.method, item.status, item.type, item.sent, item.size, item.body, item.duration >= 0, item.window].join()).join('|');
        if (shown !== `fetch,POST,200,text/plain,3,10,hello,true,${win.id}|xhr,GET,200,text/plain,0,9,hello,true,${win.id}`) fail('network: ' + shown);
        if (JSON.parse(await MCP('network', { window: win.id, since: list[1].id, clear: true })).length) fail('since');
        if (JSON.parse(await MCP('network', { window: win.id })).length) fail('clear');
        server.close();
        "#,
    &[("page.html", "<body></body>")],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn devtools_ipc_lists_the_messages_of_a_window() {
  run_hidden(
    r#"
        const got = new Promise(resolve => __omapp.ipcMain.once('hello', (event, text) => resolve(text)));
        await load('page.html');
        await run("ping('abc'), 1");
        if (await got !== 'abc') fail('ipc message');
        const list = JSON.parse(await MCP('ipc', { window: win.id }));
        const shown = list.map(item => [item.from, item.to, item.kind, item.kind === 'event' ? item.channel : '', item.size > 0].join()).join('|');
        if (!shown.includes(`renderer:${win.id},preload:${win.id},call,,true|preload:${win.id},main,event,hello,true`)) fail('ipc: ' + shown);
        if (JSON.parse(await MCP('ipc', { window: win.id + 1 })).length) fail('other window');
        "#,
    &[(
      "page.html",
      "<body><script type='preload'>__omapp.contextBridge.exposeInMainWorld('ping', text => __omapp.ipcRenderer.send('hello', text));</script></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn devtools_storage_reads_and_writes_the_areas_of_a_page() {
  run_hidden(
    r#"
        await load('page.html');
        await run(`localStorage.clear(); localStorage.setItem('a', '1'); sessionStorage.setItem('s', 'x'); document.cookie = 'c=3';
          new Promise(done => { const open = indexedDB.open('devtools-test', 2); open.onupgradeneeded = () => { const store = open.result.createObjectStore('items'); store.put(1, 'one'); store.put(2, 'two'); }; open.onsuccess = () => { open.result.close(); done(1); }; })`);
        const text = await MCP('storage', { window: win.id, area: 'local', set: { b: 2 }, remove: ['a'] });
        const value = JSON.parse(text);
        const db = value && value.indexedDB.find(db => db.name === 'devtools-test');
        if (!db || JSON.stringify(value.localStorage) !== '{"b":"2"}' || value.sessionStorage.s !== 'x' || value.cookies !== 'c=3' || db.version !== 2 || JSON.stringify(db.stores) !== '{"items":2}') fail('storage: ' + text);
        if (await run("localStorage.getItem('b')") !== '2') fail('write');
        const cleared = await MCP('storage', { area: 'cookie', clear: true });
        if (JSON.parse(cleared).cookies !== '') fail('cookies: ' + cleared);
        await run("indexedDB.deleteDatabase('devtools-test'), 1");
        "#,
    &[("page.html", "<body></body>")],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn devtools_stubs_dialogs_and_dumps_text() {
  run_hidden(
    r#"
        await load('page.html');
        const queued = await MCP('dialog', { answers: [{ paths: ['/tmp/a.txt'] }, { response: 1 }] });
        if (JSON.parse(queued).queued !== 2) fail('queue: ' + queued);
        const { dialog } = __omapp;
        const open = await dialog.showOpenDialog(win, { title: 'Pick' });
        const box = dialog.showMessageBoxSync({ message: 'Sure?', buttons: ['Yes', 'No'] });
        const confirmed = await run("confirm('Really?')");
        if (open.filePaths.join() !== '/tmp/a.txt' || open.canceled || box !== 1 || confirmed !== false) fail('answers: ' + JSON.stringify([open, box, confirmed]));
        const shown = await MCP('dialog', { off: true });
        const names = JSON.parse(shown).shown.map(item => item.dialog + ' ' + (item.title ?? item.message)).join('|');
        if (names !== 'showOpenDialog Pick|showMessageBoxSync Sure?|confirm Really?') fail('shown: ' + shown);
        if (dialog.showOpenDialog === undefined || dialog[Symbol.for('omapp.devtools.dialog')]) fail('off');
        const text = await MCP('text', { window: win.id });
        if (!/^\[8,\d+\] Hello world\n\[50,100\] Below$/.test(text)) fail('text: ' + text);
        "#,
    &[(
      "page.html",
      "<body><p>Hello <b>world</b></p><div style='display:none'>hidden</div><p style='visibility:hidden'>ghost</p><div style='position:absolute;top:100px;left:50px'>Below</div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn pen_input_has_its_type_pressure_and_tilt() {
  run_hidden(
    r#"
        await load('page.html');
        await MCP('input', { window: win.id, action: 'click', x: 20, y: 20, pressure: 0.25, tilt_x: 30, tilt_y: -15 });
        await MCP('input', { window: win.id, action: 'click', x: 20, y: 20 });
        const seen = await run('new Promise(resolve => setTimeout(() => resolve(seen.join("|")), 300))');
        if (seen !== 'pointerdown pen 0.25 30 -15|pointerup pen 0.25 30 -15|pointerdown mouse 0.5 0 0|pointerup mouse 0 0 0') fail('pen: ' + seen);
        "#,
    &[(
      "page.html",
      "<body style='height:100vh'><script>globalThis.seen = []; for (const name of ['pointerdown', 'pointerup']) addEventListener(name, event => seen.push([name, event.pointerType, event.pressure, event.tiltX, event.tiltY].join(' ')));</script></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn pinches_are_wheels_with_ctrl_that_scroll_nothing() {
  run_hidden(
    r#"
        await load('page.html');
        await MCP('input', { window: win.id, action: 'pinch', x: 20, y: 20, scale: 1.1 });
        const seen = await run('new Promise(resolve => setTimeout(() => resolve(seen.join("|") + " " + scrollY), 300))');
        if (seen !== 'true -9.53 0 0 120 0') fail('pinch: ' + seen);
        await MCP('input', { window: win.id, action: 'scroll', x: 20, y: 20, delta_y: 40 });
        // Like Chrome on macOS, 40 px are a notch, which is 120.
        const scrolled = await run('new Promise(resolve => setTimeout(() => resolve(seen[1]), 300))');
        if (scrolled !== 'false 40.00 0 0 -120') fail('scroll: ' + scrolled);
        "#,
    &[(
      "page.html",
      "<body style='height:300vh'><script>globalThis.seen = []; addEventListener('wheel', event => seen.push([event.ctrlKey, event.deltaY.toFixed(2), event.deltaX, event.deltaMode, event.wheelDeltaY].join(' ')));</script></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn drops_from_other_apps_carry_text_and_html() {
  run_hidden(
    r#"
        await load('page.html');
        await MCP('input', { window: win.id, action: 'drop', x: 20, y: 20, data: { 'text/plain': 'hi', 'text/html': '<b>hi</b>' } });
        const seen = await run('new Promise(resolve => setTimeout(() => resolve(seen.join("|")), 300))');
        if (seen !== 'dragenter:text/plain,text/html:|dragover:text/plain,text/html:|dragover:text/plain,text/html:|drop:text/plain,text/html:hi <b>hi</b>') fail('drop: ' + seen);
        "#,
    &[(
      "page.html",
      "<body style='height:100vh'><script>globalThis.seen = []; for (const name of ['dragenter', 'dragover', 'drop']) addEventListener(name, event => { event.preventDefault(); seen.push(name + ':' + event.dataTransfer.types.join() + ':' + event.dataTransfer.getData('text/plain') + (name === 'drop' ? ' ' + event.dataTransfer.getData('text/html') : '')); });</script></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn pages_reach_no_devtools() {
  run_hidden(
    r#"
        await load('page.html');
        // A page in a browser always names its origin when it posts. Tool clients don't.
        // A page can post without an origin too, but it doesn't know the token.
        const post = (headers, url = BARE + '/test-token') => fetch(url + '/mcp', { method: 'POST', headers, body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'ping' }) }).then(response => response.status);
        const statuses = [await post({}), await post({ Origin: 'http://localhost:3000' }), await post({ Origin: 'null' }), await post({}, BARE), await post({}, BARE + '/wrong-token'), await post({}, BARE + '/test-tokenx')].join();
        if (statuses !== '200,403,403,403,403,403') fail('devtools answered ' + statuses);
        "#,
    &[("page.html", "<body style='margin:0'><p>page</p></body>")],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn iframes_keep_their_document_under_display_none_like_chrome() {
  run_hidden(
    r#"
        let loads = 0;
        const server = __omapp.http.createServer((request, response) => { loads++; response.setHeader('content-type', 'text/html'); response.setHeader('cache-control', 'no-store'); response.end('<body>frame</body>'); });
        await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
        await load('page.html');
        const wait = async test => { for (let n = 0; n < 100 && !test(); n++) await new Promise(resolve => setTimeout(resolve, 30)); };
        await run(`document.getElementById('tab').innerHTML = '<iframe src="http://127.0.0.1:${server.address().port}/frame"></iframe>'; 1`);
        await draw();
        await wait(() => loads === 1);
        for (const display of ['none', 'block', 'none', 'block']) {
          await run(`document.getElementById('tab').style.display = '${display}'; 1`);
          await draw();
        }
        await new Promise(resolve => setTimeout(resolve, 500));
        if (loads !== 1) fail('loads after a tab switch: ' + loads);
        server.close();
        "#,
    &[("page.html", "<body><div id='tab'></div></body>")],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn captures_draw_iframe_views_at_their_place() {
  run_hidden(
    r#"
        await load('page.html');
        const bgr = bitmap => [...bitmap].slice(0, 3).reverse().join();
        const pixel = async (x, y) => bgr((await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap());
        await appears(() => pixel(50, 50), value => value === '255,0,0', 'the iframe in a capture');
        if (await pixel(250, 50) !== '255,255,255') fail('the page beside the iframe: ' + await pixel(250, 50));
        const shot = __omapp.nativeImage.createFromBuffer(await MCP('screenshot', { window: win.id }));
        const bitmap = shot.toBitmap(), at = (50 * shot.getSize().width + 50) * 4;
        if (bgr(bitmap.subarray(at, at + 4)) !== '255,0,0') fail('the iframe in a screenshot: ' + bgr(bitmap.subarray(at, at + 4)));
        "#,
    &[(
      "page.html",
      "<body style='margin:0'><iframe style='border:0;width:200px;height:100px' srcdoc=\"<body style='margin:0;background:red'>\"></iframe></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn frames_with_iframes_do_not_wait_for_a_busy_main_script() {
  let text = run_hidden(
    r#"
        await load('page.html');
        // The timer runs after the frame that hides the iframe and loads another source.
        await run(`document.querySelector('iframe').style.opacity = '0';
            document.querySelector('iframe').src = 'data:text/html,<p>b</p>';
            requestAnimationFrame(() => setTimeout(() => console.log('FRAME DRAWN')))`);
        const shot = draw();
        const end = Date.now() + 500 * timeScale;
        while (Date.now() < end) {}
        console.log('MAIN FREE');
        await shot;
        "#,
    &[(
      "page.html",
      "<body style='margin:0'><iframe src='data:text/html,<p>a</p>'></iframe></body>",
    )],
  );
  assert!(text.contains("FRAME DRAWN\nMAIN FREE\n"), "{text}");
}

#[test]
#[ignore = "requires the macOS window server"]
fn closed_selects_draw_only_their_selected_option() {
  run_hidden(
    r#"
        await load('page.html');
        const boxes = await run("[...document.querySelectorAll('select')].map(s => { const r = s.getBoundingClientRect(); return [r.top, r.height].join(); }).join(' ')");
        if (new Set(boxes.split(' ')).size !== 1 || !boxes.endsWith(',19')) fail('select boxes: ' + boxes);
        "#,
    &[(
      "page.html",
      "<body style='margin:0'><select><option>A<option selected>B</select>\n<select>\n  <option>A</option>\n  <option selected>B</option>\n</select>\n\
             <select>\n text <optgroup label=G>\n<option>A</option>\n</optgroup>\n<hr>\n<option selected>B</option>\n</select></body>",
    )],
  );
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires the macOS window server"]
fn native_accessibility_tracks_the_page_and_performs_actions() {
  run_hidden(
    r#"
      const { ffi } = __omapp;
      const path = '/usr/lib/libobjc.A.dylib', lib = new ffi.DynamicLibrary(path);
      const send = (args, result) => new ffi.DynamicLibrary(path).getFunction('objc_msgSend', { arguments: ['ptr', 'ptr', ...args], return: result });
      const [object, count, at, yes] = [send([], 'ptr'), send([], 'u64'), send(['u64'], 'ptr'), send([], 'u8')];
      const sel = lib.getFunction('sel_registerName', { arguments: ['string'], return: 'ptr' });
      const get = (target, ...names) => names.reduce((value, name) => object(value, sel(name)), target);
      const string = (target, name) => ffi.toString(get(target, name, 'UTF8String'));
      const children = target => {
        const array = get(target, 'accessibilityChildren');
        return Array.from({ length: Number(count(array, sel('count'))) }, (_, k) => at(array, sel('objectAtIndex:'), k));
      };
      const view = win.getNativeWindowHandle().readBigUInt64LE();
      const items = () => children(view).flatMap(children);
      win.accessibleTitle = 'Reader';
      app.accessibilitySupportEnabled = true;
      await load('page.html');
      await appears(() => items().length, n => n >= 4, 'accessible elements');
      if (string(get(view, 'window'), 'accessibilityTitle') !== 'Reader' || win.title === 'Reader') fail('accessible title');
      const find = name => items().find(item => string(item, 'accessibilityLabel') === name);
      const check = find('Save'), button = find('Send'), field = find('Secret');
      if (!check || !button || !field || find('Hidden') || find('Invisible')) fail(items().map(item => string(item, 'accessibilityLabel')));
      if (string(check, 'accessibilityRole') !== 'AXCheckBox' || yes(get(check, 'accessibilityValue'), sel('boolValue'))) fail('checkbox');
      if (get(field, 'accessibilityValue')) fail('password value');
      const edit = find('Editor'), tabs = find('Pages'), tab = children(tabs)[0];
      if (string(tabs, 'accessibilityRole') !== 'AXTabGroup' || !yes(tab, sel('isAccessibilitySelected'))) fail('tab group');
      await run("document.querySelector('[role~=tablist]').focus()");
      await appears(() => yes(tab, sel('isAccessibilityFocused')), Boolean, 'active descendant');
      if (string(edit, 'accessibilityHelp') !== 'Name help' || !yes(edit, sel('isAccessibilityRequired'))) fail('field properties');
      if (!yes(button, sel('isAccessibilityExpanded')) || Number(count(get(button, 'accessibilityValue'), sel('integerValue'))) !== 2) fail('toggle');
      if (Number(count(edit, sel('accessibilityNumberOfCharacters'))) !== 4) fail('UTF-16 length');
      const setRange = send(['u64', 'u64'], 'void'), set = send(['ptr'], 'void');
      setRange(edit, sel('setAccessibilitySelectedTextRange:'), 1n, 2n);
      await appears(() => string(edit, 'accessibilitySelectedText'), text => text === '😀', 'selected text');
      set(edit, sel('setAccessibilitySelectedText:'), get(button, 'accessibilityLabel'));
      await appears(() => string(edit, 'accessibilityValue'), text => text === 'ASendB', 'replace text');
      set(edit, sel('setAccessibilityValue:'), get(check, 'accessibilityLabel'));
      await appears(() => run("document.querySelector('textarea').value"), text => text === 'Save', 'set value');
      await run("document.querySelector('textarea').setSelectionRange(0, 2)");
      await appears(() => string(edit, 'accessibilitySelectedText'), text => text === 'Sa', 'page selection');
      await run(`customElements.define('x-toggle', class extends HTMLElement {
        constructor() {
          super();
          this.api = this.attachInternals();
          this.api.role = 'switch';
          this.api.ariaLabel = 'Night';
          this.api.ariaChecked = true;
        }
      });
      const box = document.createElement('x-toggle');
      box.textContent = 'Switch';
      document.body.append(box)`);
      await appears(() => find('Night'), Boolean, 'custom element');
      const toggle = find('Night');
      if (string(toggle, 'accessibilitySubrole') !== 'AXSwitch' || !yes(get(toggle, 'accessibilityValue'), sel('boolValue'))) fail('switch defaults');
      await run("document.querySelector('x-toggle').ariaLabel = 'Mode'");
      await appears(() => find('Mode'), Boolean, 'attribute overrides default');
      await run("document.querySelector('x-toggle').api.ariaChecked = false");
      await appears(() => yes(get(toggle, 'accessibilityValue'), sel('boolValue')), on => !on, 'updated default');
      if (!yes(check, sel('accessibilityPerformPress'))) fail('press');
      await appears(() => run("document.querySelector('#save').checked"), Boolean, 'checkbox changed');
      await appears(() => yes(get(find('Save'), 'accessibilityValue'), sel('boolValue')), Boolean, 'accessible value');
      if (find('Save') !== check) fail('checkbox lost identity');
      if (!yes(check, sel('isAccessibilityFocused'))) fail('focus');
      await run("document.querySelector('#save').indeterminate = true");
      await appears(() => Number(count(get(find('Save'), 'accessibilityValue'), sel('unsignedIntegerValue'))), n => n === 2, 'mixed checkbox');
      await run("document.querySelector('button').disabled = true");
      await appears(() => yes(find('Send'), sel('isAccessibilityEnabled')), on => !on, 'disabled state');
      if (yes(find('Send'), sel('accessibilityPerformPress'))) fail('disabled press');
      await run("document.querySelector('#save').remove()");
      await appears(() => find('Save'), item => !item, 'removed control');
      app.setAccessibilitySupportEnabled(false);
      await appears(() => items().length, n => n === 0, 'disabled accessibility');
    "#,
    &[("page.html", "<body><h1>Form</h1><span id='action' hidden>Send</span><button aria-labelledby='action' aria-pressed='mixed' aria-expanded='true'>Go</button>
      <label for='save'>Save<span hidden>Hidden</span></label><input type='checkbox' id='save'>
      <input type='password' aria-label='Secret' value='private'>
      <span id='help' hidden>Name help</span><textarea aria-label='Editor' aria-describedby='help' required>A😀B</textarea>
      <div role='unknown tablist' tabindex='0' aria-label='Pages' aria-activedescendant='one'><button id='one' role='tab' aria-selected='true'>One</button></div>
      <div aria-hidden='true'><button>Hidden</button></div><button style='display:none'>Invisible</button></body>")],
  );
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires the macOS window server"]
fn native_accessibility_follows_user_scrolls() {
  run_hidden(
    r#"
      const { ffi } = __omapp;
      const path = '/usr/lib/libobjc.A.dylib', lib = new ffi.DynamicLibrary(path);
      const send = (args, result) => new ffi.DynamicLibrary(path).getFunction('objc_msgSend', { arguments: ['ptr', 'ptr', ...args], return: result });
      const [object, count, at, call, text] = [send([], 'ptr'), send([], 'u64'), send(['u64'], 'ptr'), send(['ptr'], 'ptr'), send(['string'], 'ptr')];
      const sel = lib.getFunction('sel_registerName', { arguments: ['string'], return: 'ptr' });
      const named = lib.getFunction('objc_getClass', { arguments: ['string'], return: 'ptr' });
      const get = (target, ...names) => names.reduce((value, name) => object(value, sel(name)), target);
      const string = (target, name) => ffi.toString(get(target, name, 'UTF8String'));
      const children = target => {
        const array = get(target, 'accessibilityChildren');
        return Array.from({ length: Number(count(array, sel('count'))) }, (_, k) => at(array, sel('objectAtIndex:'), k));
      };
      const view = win.getNativeWindowHandle().readBigUInt64LE();
      const top = () => {
        const item = children(view).flatMap(children).find(item => get(item, 'accessibilityLabel') && string(item, 'accessibilityLabel') === 'Deep');
        const key = text(named('NSString'), sel('stringWithUTF8String:'), 'accessibilityFrame');
        return item && Number(string(call(item, sel('valueForKey:'), key), 'description').match(/[-\d.]+/g)[1]);
      };
      app.accessibilitySupportEnabled = true;
      await load('page.html');
      const before = await appears(top, Number.isFinite, 'accessible button');
      const sent = await MCP('input', { window: win.id, action: 'scroll', x: 50, y: 50, delta_x: 0, delta_y: 100 });
      if (!sent.startsWith('Sent')) fail('input: ' + sent);
      await new Promise(resolve => setTimeout(resolve, 500));
      if (await run(`document.getElementById('s').scrollTop`) !== 100) fail('scroll');
      await draw();
      await new Promise(resolve => setTimeout(resolve, 500));
      if (Math.abs(top() - before - 100) >= 1) fail('scrolled bounds ' + before + ' ' + top());
    "#,
    &[(
      "page.html",
      "<body><div id='s' style='height:200px;overflow:auto'><div style='height:1000px;padding-top:150px'><button>Deep</button></div></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn native_overlays_stack_in_one_order() {
  let text = run_hidden(
    r#"
        const { WebContentsView, ffi } = __omapp;
        const path = '/usr/lib/libobjc.A.dylib', lib = new ffi.DynamicLibrary(path);
        const send = (args, result) => new ffi.DynamicLibrary(path).getFunction('objc_msgSend', { arguments: ['ptr', 'ptr', ...args], return: result });
        const [object, count, at, yes] = [send([], 'ptr'), send([], 'u64'), send(['u64'], 'ptr'), send([], 'u8')];
        const sel = lib.getFunction('sel_registerName', { arguments: ['string'], return: 'ptr' });
        const named = lib.getFunction('objc_getClass', { arguments: ['string'], return: 'ptr' });
        const className = lib.getFunction('object_getClassName', { arguments: ['ptr'], return: 'ptr' });
        const kind = target => ffi.toString(className(target)).replace('NSKVONotifying_', '');
        const get = (target, ...names) => names.reduce((value, name) => object(value, sel(name)), target);
        const list = array => Array.from({ length: Number(count(array, sel('count'))) }, (_, k) => at(array, sel('objectAtIndex:'), k));
        const web = new WebContentsView();
        win.contentView.addChildView(web);
        web.setBounds({ x: 200, y: 150, width: 100, height: 100 });
        await win.loadFile('app:///glass.html');
        await win.webContents.capturePage().catch(() => {});
        const window = list(get(named('NSApplication'), 'sharedApplication', 'windows')).find(target => kind(target) === 'OmappWindow');
        const view = list(get(window, 'contentView', 'subviews')).find(target => kind(target) === 'OmappView');
        const glass = named('NSGlassEffectView') !== 0n;
        let views = [], layers = [];
        for (let tries = 0; tries < 100; tries++) {
            views = list(get(view, 'subviews'));
            layers = list(get(view, 'layer', 'sublayers'));
            if (views.some(target => kind(target) === 'NSGlassEffectView') === glass && layers.length === views.length) break;
            await new Promise(resolve => setTimeout(resolve, 50));
        }
        console.log('ORDER ' + views.map(kind).join(' '));
        if (!views.every((target, k) => get(target, 'layer') === layers[k])) fail('the frame layer has sublayers of its own: ' + layers.map(kind));
        const overlay = views.find(target => kind(target) === 'OmappOverlayView');
        if (!overlay || !yes(get(overlay, 'layer'), sel('isGeometryFlipped'))) fail('the overlay layer must be flipped');
        if (glass) console.log('GLASS');
        "#,
    &[(
      "glass.html",
      "<body style='margin:0;background:white'>\
             <div class=bg-glass style='position:absolute;left:20px;top:20px;width:120px;height:60px;border-radius:30px'></div></body>",
    )],
  );
  let order: Vec<_> = text
    .lines()
    .find_map(|line| line.strip_prefix("ORDER "))
    .unwrap_or_else(|| panic!("{text}"))
    .split(' ')
    .collect();
  let expected: &[&str] = if text.contains("GLASS") {
    &["NSGlassEffectView", "OmappOverlayView", "OmappViewport"]
  } else {
    &["OmappOverlayView", "OmappViewport"]
  };
  assert_eq!(
    order, expected,
    "glass, then promoted layers and the caret, then web views"
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn main_filters_synthetic_keys_before_the_page() {
  run_hidden(
    r#"
        await load('keys.html');
        const seen = [];
        win.webContents.on('before-input-event', (event, input) => {
            seen.push(input.type + ' ' + input.code + ' ' + input.shift);
            if (input.code === 'x') event.preventDefault();
        });
        await new Promise(resolve => setTimeout(resolve, 50));
        const sent = await MCP('input', { window: win.id, action: 'key', key: 'x shift-y' });
        if (!sent.startsWith('Sent')) fail('input: ' + sent);
        const page = await run('keys.join()');
        if (seen.join() !== 'keyDown x false,keyUp x false,keyDown y true,keyUp y true') fail('main saw ' + seen.join());
        if (page !== 'keydown Y,keyup Y') fail('page saw ' + page);
        "#,
    &[(
      "keys.html",
      "<body><script>globalThis.keys = [];\
             for (const type of ['keydown', 'keyup']) addEventListener(type, event => keys.push(type + ' ' + event.key));\
             </script></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn native_content_keeps_the_boxes_around_it() {
  let text = run_hidden(
    &format!(
      r#"{STEPS}
            await load('native.html');
            await run("f.focus(); c.getContext('2d').fillRect(0, 0, 40, 20)");
            await draw();
            await step('canvas', () => run("c.getContext('2d').fillStyle = 'rgb(0, 255, 0)'; c.getContext('2d').fillRect(0, 0, 40, 20)"));
            console.log('CANVAS ' + await inside('c'));
            const plain = await inside('f');
            await step('selection', () => run('f.setSelectionRange(0, 5)'));
            console.log('SELECTION ' + plain + ' ' + await inside('f'));
            const idle = await inside('b');
            const [x, y] = JSON.parse(await run("(r => JSON.stringify([r.x + 5, r.y + 5]))(document.getElementById('b').getBoundingClientRect())"));
            await step('hover', () => MCP('input', {{ window: win.id, action: 'move', x, y }}));
            console.log('HOVER ' + idle + ' ' + await inside('b'));
            await step('value', () => run("f.value = 'W'.repeat(40)"));
            console.log('SCROLL ' + await run('f.scrollWidth'));
            await run('f.setSelectionRange(40, 40)');
            await draw();
            await step('typing', async () => {{
                await MCP('input', {{ window: win.id, action: 'type', text: 'xy' }});
                for (let tries = 0; tries < 100 && await run('f.value.length') < 42; tries++) await wait(10);
            }});
            console.log('TYPED ' + await run('f.value.slice(-3)'));
            await step('size', () => run('c.width = 60'));
            console.log('WIDTH ' + await run('c.getBoundingClientRect().width'));
            await step('cell', () => run("document.getElementById('g').value = 'abc'"));
            const short = await run("document.getElementById('a').getBoundingClientRect().height");
            await step('content', () => run("document.getElementById('a').value = 'a\\nb\\nc\\nd'"));
            console.log('GROWN ' + short + ' ' + await run("document.getElementById('a').getBoundingClientRect().height"));
            "#
    ),
    &[(
      "native.html",
      "<body id=body style='margin:0'><div id=outer><div id=inner>\
             <canvas id=c width=40 height=20 style='display:block'></canvas>\
             <input id=f value='     ' style='display:block;margin:10px 0 0;padding:0;border:0;width:200px;height:24px;font:20px/24px sans-serif;outline:none'>\
             <button id=b style='display:block;margin-top:10px;width:60px;height:30px'>Go</button>\
             <div id=grid style='display:grid;grid-template-columns:100px 100px'><input id=g><i>x</i></div>\
             <textarea id=a rows=1 style='field-sizing:content;font:10px/10px sans-serif'>a</textarea>\
             </div></div><p id=other>x</p>\
             <script>globalThis.c = document.getElementById('c'); globalThis.f = document.getElementById('f')</script></body>",
    )],
  );
  let line = |name: &str| {
    text
      .lines()
      .find_map(|line| line.strip_prefix(name))
      .unwrap_or_else(|| panic!("{text}"))
      .trim()
      .to_owned()
  };
  for step in ["canvas", "selection"] {
    assert_eq!(built(&text, step), [""; 0], "{step} builds no box: {text}");
  }
  assert_eq!(line("CANVAS"), "0,255,0", "the new drawing shows: {text}");
  let selection: Vec<_> = line("SELECTION").split(' ').map(str::to_owned).collect();
  assert_ne!(selection[0], selection[1], "the selection shows");
  let hover: Vec<_> = line("HOVER").split(' ').map(str::to_owned).collect();
  assert_ne!(hover[0], hover[1], "the hovered button looks hovered");
  let hovered = built(&text, "hover");
  assert!(
    hovered.contains(&"b") && !hovered.contains(&"other"),
    "{hovered:?}"
  );
  for step in ["value", "typing"] {
    let built = built(&text, step);
    assert!(
      !built.is_empty() && built.iter().all(|id| *id == "f"),
      "a new value builds only the field: {step} {built:?}"
    );
  }
  assert!(line("SCROLL").parse::<f32>().unwrap() > 300., "{text}");
  assert_eq!(line("TYPED"), "Wxy");
  assert!(built(&text, "size").contains(&"c"), "{text}");
  assert_eq!(
    built(&text, "cell"),
    ["g"],
    "a field in a grid patches in place"
  );
  let content = built(&text, "content");
  assert!(
    content.contains(&"a") && content.contains(&"inner"),
    "a field sized by its content lays out again: {content:?}"
  );
  let grown: Vec<f32> = line("GROWN")
    .split(' ')
    .map(|height| height.parse().unwrap())
    .collect();
  assert!(grown[1] > grown[0] + 20., "{grown:?}");
  assert_eq!(line("WIDTH"), "60");
}

#[test]
#[ignore = "requires the macOS window server"]
fn keys_focus_and_fragments_scroll_like_chrome() {
  run_hidden(
    &format!(
      r#"{INPUT}
        // The height of the title bar changes with the macOS version, and a page step with the view.
        win.setContentSize(400, 268);
        await load('scroll.html');
        await expect('autofocus', "document.activeElement.id", 'auto');
        await input({{ action: 'click', x: 200, y: 120 }});
        await input({{ action: 'key', key: 'space' }});
        await frames(700);
        await expect('space', "String(scrollY)", '248');
        await input({{ action: 'key', key: 'down' }});
        await frames(400);
        await expect('arrow', "[scrollY, log.splice(0).at(-1)].join()", '288,scrollend');
        await run("$('far').focus()");
        await frames(100);
        await expect('focus centers', "String((r => Math.round(r.top + r.height / 2))($('far').getBoundingClientRect()))", '134');
        await run("$('far').focus(); scrollTo(0, 0); $('near').focus()");
        await frames(100);
        await expect('visible focus', "String(scrollY)", '0');
        await input({{ action: 'click', x: 10, y: 160 }});
        await frames(100);
        await expect('fragment link', "[location.hash, scrollY].join()", '#far,2000');
        await input({{ action: 'click', x: 300, y: 50, modifiers: 'shift-cmd' }});
        await expect('modifiers', "mods", 'true,true,false');
        "#
    ),
    &[(
      "scroll.html",
      "<body style='margin:0;height:4000px'><input id=auto autofocus style='position:absolute;top:20px'><a id=link href='#far' style='position:absolute;top:150px;font:20px Helvetica'>far</a>\
             <button id=near style='position:absolute;top:100px'>near</button><button id=far style='position:absolute;top:2000px;height:20px'>far</button>\
             <script>globalThis.$ = id => document.getElementById(id); globalThis.log = []; addEventListener('scrollend', () => log.push('scrollend')); addEventListener('click', e => globalThis.mods = [e.shiftKey, e.metaKey, e.altKey].join());</script></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn selection_modify_moves_by_words_sentences_and_layout_lines_like_chrome() {
  run_hidden(
    &format!(
      r#"{INPUT}
        await load('modify.html');
        for (const [name, value] of [
            ['word', 'pa#0:5,pa#0:11,pa#0:12,pa#0:17,pa#0:20,pa#0:22'],
            ['sentence', 'pa#0:29,pa#0:51,pa#0:29,pa#0:13,pa#0:13 > pa#0:29'],
            ['inline', 'pb#0:3,pb#0:4,b#0:1,b#0:2,b#0:3,b#0:4,i#0:1,i#0:2,i#0:3'],
            ['inline words', 'pb#4:1,pb#2:1,b#0:4,pb#0:4,pb#0:0,pa#0:51,pa#0:50'],
            ['lines', 'pc#0:12,pc#0:22,pc#0:32,pe#0:6,pc#0:32,pc#0:22'],
            ['line edges', 'pc#0:19,pc#0:19,pc#0:10,pc#0:10,pc#0:19'],
            ['line extend', 'pc#0:7 > pc#0:17,pc#0:7 > pc#0:27,pc#0:7 > pc#0:17,pc#0:7,pc#0:7 > i#0:2'],
            ['editable blocks', 'div#0:9,div#0:10,div#0:0,div#0:1,div#0:2'],
            ['editable lines', 'div#0:2,div:0,div#0:2,div#0:6,div:0,div#0:2'],
            ['editable edges', 'div#2:5,div#0:0,div#2:5,div#0:0,div#0:6'],
            ['editable wraps', 'pf#2:5,pf#2:15,pf#2:18,pf#2:5,pf#2:5 > pf#2:14'],
            ['spaces', 'pe#0:3,pe#0:4,pe#0:5,pe#0:6,pe#0:7,pe#0:10'],
            ['right to left', 'pg#0:3,pg#0:2,pg#0:3'],
            ['right to left rects', '1,true'],
            ['auto directions', 'ltr,rtl,rtl,ltr,rtl,ltr'],
        ]) await expect(name, `results[${{JSON.stringify(name)}}]`, value);
        "#
    ),
    &[(
      "modify.html",
      "<style>body { margin: 8px; font: 14px/1.3 Helvetica; } p, div { margin: 0 0 4px; } .w { width: 116px; font: 16px/20px Menlo; }</style>\
             <p id=pa>Hello world. This is a test! Another sentence here.</p><p id=pb>one <b>two <i>three</i></b> four<span>five</span> six</p>\
             <div id=pc class=w>aaaa bbbb cccc dddd eeee ffff gggg</div>\
             <div id=pd contenteditable><div>first line</div><div>second <b>bold</b> line</div><div><br></div><div>fourth</div></div>\
             <p id=pe>  lots   of   spaces  </p><p id=pg dir=rtl>abc אבג</p><input id=pi dir=auto><p id=pj dir=auto>12</p><p id=ph class=w dir=rtl>some text that wraps</p><div id=pf class=w contenteditable>xx <b>yy zz</b> ww vvvv uuuu tttt</div>\
             <script>globalThis.results = {}; const s = getSelection(), $ = id => document.getElementById(id);\
             const at = (node, offset) => (node.nodeType === 3 ? (node.parentNode.id || node.parentNode.localName) + '#' + [...node.parentNode.childNodes].indexOf(node) : node.id || node.localName) + ':' + offset;\
             const t = (el, ...path) => path.reduce((node, i) => node.childNodes[i], el);\
             const run = (name, node, offset, calls, focus) => { focus?.focus(); s.collapse(node, offset); results[name] = calls.map(call => { s.modify(...call.split(' ')); return at(s.anchorNode, s.anchorOffset) + (s.isCollapsed ? '' : ' > ' + at(s.focusNode, s.focusOffset)); }).join(); };\
             const many = (call, count) => Array(count).fill(call);\
             requestAnimationFrame(() => {\
             run('word', t($('pa'), 0), 0, many('move forward word', 6));\
             run('sentence', t($('pa'), 0), 15, ['move forward sentence', 'move forward sentence', 'move backward sentence', 'move backward sentence', 'extend forward sentence']);\
             run('inline', t($('pb'), 0), 2, many('move forward character', 9));\
             run('inline words', t($('pb'), 4), 4, many('move backward word', 7));\
             run('lines', t($('pc'), 0), 2, ['move forward line', 'move forward line', 'move forward line', 'move forward line', 'move backward line', 'move backward line']);\
             run('line edges', t($('pc'), 0), 12, ['move forward lineboundary', 'move forward lineboundary', 'move backward lineboundary', 'move backward lineboundary', 'move right lineboundary']);\
             run('line extend', t($('pc'), 0), 7, ['extend forward line', 'extend forward line', 'extend backward line', 'extend backward line', 'extend backward line']);\
             run('editable blocks', t($('pd'), 0, 0), 8, many('move forward character', 5), $('pd'));\
             run('editable lines', t($('pd'), 0, 0), 3, ['move forward line', 'move forward line', 'move forward line', 'move forward line', 'move backward line', 'move backward line'], $('pd'));\
             run('editable edges', t($('pd'), 1, 1, 0), 2, ['move forward lineboundary', 'move backward lineboundary', 'move forward paragraphboundary', 'move backward documentboundary', 'move forward documentboundary'], $('pd'));\
             run('editable wraps', t($('pf'), 0), 1, ['move forward line', 'move forward line', 'move forward line', 'move backward line', 'extend forward lineboundary'], $('pf'));\
             run('spaces', t($('pe'), 0), 0, many('move forward character', 6));\
             run('right to left', t($('pg'), 0), 2, ['move left character', 'move right character', 'move left character']);\
             const auto = [], see = el => auto.push(getComputedStyle(el).direction), field = $('pi');\
             field.value = '12'; see(field); field.value = '12ש'; see(field); field.setRangeText('3', 0, 1); see(field);\
             field.focus(); field.select(); document.execCommand('insertText', false, 'a'); see(field);\
             $('pj').firstChild.data = '12ש'; see($('pj')); $('pj').firstChild.data = '12a'; see($('pj'));\
             results['auto directions'] = auto.join();\
             const r = document.createRange(), row = (r.selectNodeContents($('ph')), r.getClientRects());\
             results['right to left rects'] = [+(row.length > 1), row[0].width > 60].join(); });</script>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn hover_and_capture_follow_the_pointer_like_chrome() {
  run_hidden(
    &format!(
      r#"{INPUT}
        await load('hover.html');
        await input({{ action: 'move', x: 50, y: 15 }});
        await expect('hover', "document.querySelector('#list :hover').id", 'i0');
        await input({{ action: 'scroll', x: 50, y: 15, delta_x: 0, delta_y: 60 }});
        await frames(300);
        await expect('hover after scroll', "[$('list').scrollTop, document.querySelector('#list :hover').id].join()", '60,i2');
        await input({{ action: 'press', x: 50, y: 250 }});
        await input({{ action: 'pressed_move', x: 300, y: 250 }});
        await input({{ action: 'release', x: 300, y: 250 }});
        await expect('capture', "log.join()", 'pointerdown,gotpointercapture,pointermove,pointerup,lostpointercapture,click');
        await expect('caret at the nearest edge', "String((r => document.caretRangeFromPoint(r.left + r.width * 0.6, r.top + r.height / 2).startOffset)($('w').getBoundingClientRect()))", '2');
        "#
    ),
    &[(
      "hover.html",
      "<body style='margin:0;font:40px Helvetica'><div id=list style='height:100px;overflow:auto'></div><div id=cap style='width:100px;height:40px'></div><span id=w>WMW</span>\
             <style>#list div{height:30px}</style><script>globalThis.$ = id => document.getElementById(id); globalThis.log = [];\
             for (let i = 0; i < 20; i++) $('list').append(Object.assign(document.createElement('div'), { id: 'i' + i }));\
             $('cap').style.position = 'absolute'; $('cap').style.top = '230px';\
             $('cap').addEventListener('pointerdown', e => $('cap').setPointerCapture(e.pointerId));\
             for (const type of ['pointerdown', 'gotpointercapture', 'pointermove', 'pointerup', 'lostpointercapture', 'click']) $('cap').addEventListener(type, e => { if (log.at(-1) !== type) log.push(type); });</script></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn pointer_capture_moves_the_hover_like_chrome() {
  run_hidden(
    &format!(
      r#"{INPUT}
        await load('a.html');
        await input({{ action: 'press', x: 50, y: 20 }});
        await input({{ action: 'pressed_move', x: 50, y: 80 }});
        await frames(200);
        await expect('capture pending', "[hovered(), log.splice(0).join()].join()", 'b,pointerover:a,mouseover:a,pointerover:b,mouseover:b,pointermove:b');
        await input({{ action: 'pressed_move', x: 50, y: 85 }});
        await expect('capture target hovered', "[hovered(), log.join()].join()", 'a,pointerover:a,gotpointercapture:a,mouseover:a,pointermove:a');
        "#
    ),
    &[(
      "a.html",
      "<body style='margin:0'><div id=a style='height:60px'>a</div><div id=b style='height:60px'>b</div>\
             <script>globalThis.$ = id => document.getElementById(id); globalThis.log = [];\
             globalThis.hovered = () => [...document.querySelectorAll('body > :hover')].map(e => e.id).join();\
             $('a').addEventListener('pointerdown', () => addEventListener('pointermove', e => $('a').setPointerCapture(e.pointerId), { once: true }));\
             for (const type of ['pointerover', 'gotpointercapture', 'mouseover', 'pointermove']) for (const id of ['a', 'b']) $(id).addEventListener(type, e => log.push(type + ':' + id));</script></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn hover_follows_a_transition_under_the_pointer_like_chrome() {
  run_hidden(
    &format!(
      r#"{INPUT}
        await load('a.html');
        await input({{ action: 'move', x: 300, y: 20 }});
        await expect('hover', "hovered()", 'm');
        await run("$('m').classList.add('away')");
        await frames(700);
        await expect('hover after a transition', "hovered()", 'a');
        "#
    ),
    &[(
      "a.html",
      "<body style='margin:0'><div id=a style='height:60px'>a</div><div id=m></div>\
             <style>#m{position:absolute;top:0;left:250px;width:100px;height:40px;transition:left 300ms}#m.away{left:500px}</style>\
             <script>globalThis.$ = id => document.getElementById(id);\
             globalThis.hovered = () => [...document.querySelectorAll('body > :hover')].map(e => e.id).join();</script></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn caret_past_a_line_end_takes_editable_text_of_that_line_like_chrome() {
  run_hidden(
    r#"
        await load('a.html');
        const got = await run("(r => { const p = document.caretPositionFromPoint(r.left + 190, r.top + 36); return p.offsetNode.textContent + ':' + p.offset; })(document.getElementById('ed').getBoundingClientRect())");
        if (got !== ' x:2') fail('caret after a line end: ' + got);
        const at = (id, x, y) => run(`(r => { const p = document.caretPositionFromPoint(r.left + ${x}, r.top + ${y}); return (p.offsetNode.parentNode.id || p.offsetNode.id) + ':' + p.offset; })(document.getElementById('${id}').getBoundingClientRect())`);
        const gap = await at('g', 10, 30);
        if (gap !== 'g2:0') fail('caret in the margin between blocks: ' + gap);
        const hang = await at('w', 59, 10);
        if (hang !== 'w:4') fail('caret after a wrapped line: ' + hang);
        "#,
    &[(
      "a.html",
      "<body style='margin:0;font:14px/24px Helvetica'><div id=ed contenteditable style='width:200px;height:80px'>Compare <span contenteditable=false>The Long Fog</span> with <span contenteditable=false>Thaw</span> x</div>\
             <div id=g><p id=g1 style='margin:0 0 30px'>one</p><p id=g2 style='margin:0'>two</p></div><div id=w style='width:60px'>aaaa bbbb</div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn scrollers_take_script_and_tab_focus_like_chrome() {
  run_hidden_with_hooks(
    r#"
        await load('a.html');
        const focus = await run("[$('s').focus(), $('n').focus(), document.activeElement.id].join()");
        if (focus !== ',,s') fail('scroller focus: ' + focus);
        const tabs = await run("$('z').focus(), [1, 2, 3, 4].map(() => (__omappDispatch('keydown', [], { key: 'Tab', code: 'Tab' }), document.activeElement.id)).join()");
        if (tabs !== 's,i,y,z') fail('scroller Tab stops: ' + tabs);
        "#,
    &[(
      "a.html",
      "<body style='margin:0'><button id=z>z</button><div id=s style='overflow:auto;height:40px;width:100px'><div style='height:100px'>s</div></div>\
             <div id=n style='overflow:hidden;height:40px'><div style='height:100px'>n</div></div>\
             <div id=w style='overflow:auto;height:40px'><button id=i>i</button><div style='height:100px'></div></div><button id=y>y</button>\
             <script>globalThis.$ = id => document.getElementById(id);</script></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn terminals_draw_their_grid_and_take_input() {
  run_hidden(
    r#"
        await load('term.html');
        const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
        const input = body => MCP('input', { window: win.id, ...body });
        // Counts the pixels of a row of cells by color: [red, green, blue, dark].
        const colors = async row => {
            const bytes = (await win.webContents.capturePage({ x: 10, y: 10 + row * 20, width: 200, height: 20 })).toBitmap();
            const count = [0, 0, 0, 0];
            for (let i = 0; i < bytes.length; i += 4) {
                const [b, g, r] = [bytes[i], bytes[i + 1], bytes[i + 2]];
                if (r > 200 && g < 60 && b < 60) count[0]++;
                else if (g > 200 && r < 60 && b < 60) count[1]++;
                else if (b > 200 && r < 60 && g < 60) count[2]++;
                else if (r < 60 && g < 60 && b < 60) count[3]++;
            }
            return count;
        };
        const size = await run('[t.cols, t.rows].join()');
        if (size !== '20,5') fail('size ' + size);
        await run(String.raw`t.output('\x1b[41m    \x1b[0m\r\n\x1b[31mXXXX\x1b[0m plain\r\n\x1b[7m  \x1b[0m\r\n')`);
        const [fill, text, inverse] = [await colors(0), await colors(1), await colors(2)];
        const cell = fill[0] / 4;
        if (cell < 100 || fill[1] || fill[3]) fail('red cells: ' + fill);
        if (text[0] < 40 || text[0] > cell * 2 || text[3] < 40) fail('red and plain text: ' + text);
        if (Math.abs(inverse[3] - cell * 2) > cell / 4) fail('inverse cells: ' + inverse + ' cell ' + cell);
        // Without a session, the element is an empty box.
        await run('el.session = null');
        const empty = await colors(0);
        if (empty[0] || empty[3]) fail('element without a session: ' + empty);
        await run('void (el.session = t)');
        if ((await colors(0))[0] !== fill[0]) fail('session again: ' + await colors(0));
        // The theme follows the palette properties and the colors of the element.
        const computed = await run("[getComputedStyle(el).getPropertyValue('-terminal-red'), getComputedStyle(el).getPropertyValue('-terminal-blue'), CSS.supports('-terminal-red', 'red'), CSS.supports('-terminal-red', '1px')].join()");
        if (computed !== 'rgb(255, 0, 0),auto,true,false') fail('computed ' + computed);
        await run("el.style.setProperty('-terminal-red', '#00ff00'); el.style.color = '#0000ff'");
        const themed = [await colors(0), await colors(1), await colors(2)];
        if (themed[0][1] !== fill[0] || themed[0][0]) fail('themed cells: ' + themed[0]);
        if (themed[1][1] < 40 || themed[1][2] < 40 || themed[1][0] || themed[1][3]) fail('themed text: ' + themed[1]);
        if (Math.abs(themed[2][2] - cell * 2) > cell / 4) fail('themed inverse cells: ' + themed[2]);
        // A session with a program gets the size of its element.
        for (let i = 0; i < 100 && !(await run('p.text')).includes('in /'); i++) await wait(20);
        const program = await run("[p.text, p.pid > 0, p.cols, p.rows].join()");
        if (program !== 'in /,true,20,2') fail('program ' + program);
        // The grid follows the box of the element.
        // The first frame gave the terminal its size.
        if (await run('events.splice(0).join()') !== 'resize') fail('first size');
        await run("el.style.width = '30ch'; el.style.height = '6lh'");
        await draw();
        await wait(50);
        const resized = await run('[t.cols, t.rows, events.join()].join()');
        if (resized !== '30,6,resize') fail('resized ' + resized);
        // A click moves the focus to the terminal, and keys go to the program.
        await run("events.length = 0; t.addEventListener('data', event => events.push(JSON.stringify(event.data)))");
        await input({ action: 'click', x: 150, y: 40 });
        await wait(50);
        if (await run('document.activeElement === el') !== true) fail('focus');
        await input({ action: 'key', key: 'x shift-y enter up ctrl-c tab' });
        await input({ action: 'type', text: 'é' });
        await wait(50);
        const typed = await run('events.join()');
        if (typed !== String.raw`"x","Y","\r","\u001b[A","\u0003","\t","é"`) fail('typed ' + typed);
        // A drag selects text, and the wheel scrolls the scrollback.
        await input({ action: 'drag', x: 11, y: 40, to_x: 49, to_y: 40 });
        await wait(50);
        const selected = await run('t.selectedText');
        if (selected !== 'XXXX') fail('selected ' + JSON.stringify(selected));
        // A drag that starts outside, as on a splitter, keeps the selection.
        await input({ action: 'drag', x: 700, y: 500, to_x: 30, to_y: 60 });
        await wait(50);
        if ((await run('t.selectedText')) !== 'XXXX') fail('a drag from outside selected ' + JSON.stringify(await run('t.selectedText')));
        const marked = await colors(1);
        await run('t.clearSelection()');
        const cleared = await colors(1);
        if (marked[1] <= cleared[1]) fail('selection colors: ' + marked + ' then ' + cleared);
        await run(String.raw`t.output('\r\n1\r\n2\r\n3\r\n4\r\n5\r\n\x1b[42m \x1b[0m')`);
        const bottom = await colors(5);
        await input({ action: 'scroll', x: 50, y: 40, delta_x: 0, delta_y: -60 });
        await wait(50);
        const scrolled = await colors(5);
        if (!bottom[1] || scrolled[1]) fail('scrolled: ' + bottom + ' then ' + scrolled);
        // The bar of the scrollback shows after a scroll, and its knob scrolls the rows.
        const knob = async () => {
            const image = await win.webContents.capturePage({ x: 300, y: 0, width: 20, height: 140 });
            const bytes = image.toBitmap(), { width, height } = image.getSize();
            let [first, last] = [-1, -1];
            for (let y = 0; y < height; y++) for (let x = 0; x < width; x++) {
                const i = (y * width + x) * 4;
                if (bytes[i] > 90 && bytes[i] < 170 && Math.abs(bytes[i] - bytes[i + 1]) < 8 && Math.abs(bytes[i] - bytes[i + 2]) < 8) { if (first < 0) first = y; last = y; }
            }
            return [first, last].map(y => y * 140 / height);
        };
        const [start, end] = await knob();
        if (start < 0 || end - start < 20 || end > 120) fail('bar after a scroll: ' + [start, end]);
        await input({ action: 'drag', x: 305, y: (start + end) / 2, to_x: 305, to_y: 139 });
        await wait(50);
        const dragged = [await colors(5), await knob()];
        if (!dragged[0][1] || dragged[1][1] < 130) fail('dragged knob: ' + dragged.join(' / '));
        await input({ action: 'scroll', x: 50, y: 40, delta_x: 0, delta_y: -60 });
        await wait(50);
        await run('t.scrollToBottom()');
        if (!(await colors(5))[1]) fail('scrolled back');
        // Images of the Kitty graphics protocol: RGBA pixels, and a PNG file.
        await run(String.raw`{
            t.reset();
            const canvas = document.createElement('canvas');
            canvas.width = canvas.height = 2;
            const context = canvas.getContext('2d');
            context.fillStyle = '#00ff00';
            context.fillRect(0, 0, 2, 2);
            t.output('\x1b_Ga=T,f=32,s=1,v=1,c=4,r=1;AAD//w==\x1b\\\r\n\x1b_Ga=T,f=100,c=2,r=1;' + canvas.toDataURL().split(',')[1] + '\x1b\\');
        }`);
        const [pixels, png] = [await colors(0), await colors(1)];
        if (Math.abs(pixels[2] - cell * 4) > cell / 4 || pixels[1]) fail('image of pixels: ' + pixels + ' cell ' + cell);
        if (Math.abs(png[1] - cell * 2) > cell / 4) fail('PNG image: ' + png + ' cell ' + cell);
        await run(String.raw`t.output('\x1b_Ga=d\x1b\\')`);
        if ((await colors(0))[2] > cell / 4) fail('deleted image');
        // A reloaded page draws its new sessions with their own theme, not with the drawings of the old ones.
        await run("el.removeAttribute('style')");
        await draw();
        await load('term.html');
        await run(String.raw`t.output('\x1b[41m    \x1b[0m')`);
        const reloaded = await colors(0);
        if (Math.abs(reloaded[0] - fill[0]) > cell / 4 || reloaded[1]) fail('reloaded page: ' + reloaded);
        "#,
    &[
      (
        "term.html",
        "<style>:root{-terminal-red:#ff0000;-terminal-green:#00ff00}body{margin:0;background:white}\
                 terminal{display:block;font:16px/20px Menlo;width:20ch;height:5lh;padding:10px;color:#000}\
                 terminal::selection{background:#00ff00}</style>\
                 <terminal id=t></terminal><terminal id=p style='height:2lh'></terminal>\
                 <script type=preload>__omapp.contextBridge.exposeInMainWorld('create', options => new __omapp.terminal.Session(options));</script>\
                 <script>globalThis.el = document.getElementById('t'); globalThis.t = create({ manual: true }); el.session = t;\
                 globalThis.events = []; t.addEventListener('resize', () => events.push('resize'));\
                 globalThis.p = create({ command: ['/bin/sh', '-c', 'printf \"in $PWD\"; sleep 9'], cwd: '/' });\
                 document.getElementById('p').session = p;</script>",
      ),
      ("package.json", r#"{"features":["terminal"]}"#),
    ],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn terminals_show_sixel_inline_images_and_files() {
  run_hidden(
    r#"
        await load('term.html');
        // Counts the pixels of a row of cells by color: [red, green, blue].
        const colors = async row => {
            const bytes = (await win.webContents.capturePage({ x: 0, y: row * 20, width: 200, height: 20 })).toBitmap();
            const count = [0, 0, 0];
            for (let i = 0; i < bytes.length; i += 4) {
                const [b, g, r] = [bytes[i], bytes[i + 1], bytes[i + 2]];
                if (r > 200 && g < 60 && b < 60) count[0]++;
                else if (g > 200 && r < 60 && b < 60) count[1]++;
                else if (b > 200 && r < 60 && g < 60) count[2]++;
            }
            return count;
        };
        const near = (name, got, want) => { if (Math.abs(got - want) > want / 8 + 4) fail(name + ': ' + got + ' not ' + want); };
        await draw();
        await run(String.raw`t.output('\x1b[41m \x1b[0m')`);
        const cell = (await colors(0))[0];
        // A Sixel image of 2 by 2 cells in the size that the terminal reports.
        const [height, width] = (await run(String.raw`{ let size; const read = ({ data }) => { size = data; }; t.addEventListener('data', read); t.output('\x1b[16t'); t.removeEventListener('data', read); size; }`)).match(/\d+/g).slice(1).map(Number);
        const bands = Math.ceil(height * 2 / 6);
        await run(String.raw`t.output('\x1b[2J\x1b[2;3H\x1bP0;1q"1;1;${width * 2};${height * 2}#1;2;0;100;0' + '!${width * 2}~-'.repeat(${bands - 1}) + '\x1b\\')`);
        if (await run('[t.cursor.x, t.cursor.y].join()') !== '2,2') fail('cursor after Sixel ' + await run('JSON.stringify(t.cursor)'));
        const sixel = [await colors(0), await colors(1), await colors(2), await colors(3)];
        if (sixel[0][1] || sixel[3][1]) fail('Sixel in other rows: ' + sixel.join(' / '));
        near('Sixel', sixel[1][1], cell * 2);
        // It scrolls with the text.
        await run(String.raw`t.output('\x1b[5;1H\n')`);
        near('scrolled Sixel', (await colors(0))[1], cell * 2);
        // PNG images of iTerm2 by cells, and a large one that decodes later.
        await run(String.raw`{
            t.output('\x1b[2J\x1b[H');
            globalThis.png = (width, height) => {
                const canvas = document.createElement('canvas');
                [canvas.width, canvas.height] = [width, height];
                const context = canvas.getContext('2d');
                context.fillStyle = '#0000ff';
                context.fillRect(0, 0, width, height);
                return canvas.toDataURL().split(',')[1];
            };
            t.output('\x1b]1337;File=inline=1;width=4;height=1;preserveAspectRatio=0:' + png(8, 8) + '\x07x\r\n');
            t.output('\x1b]1337;File=inline=1;width=100%;height=1;preserveAspectRatio=0:' + png(1200, 900) + '\x07');
        }`);
        near('inline image', (await colors(0))[2], cell * 4);
        if (await run('t.readRows(-5)[0].text') !== '    x') fail('text after an image ' + await run('JSON.stringify(t.readRows(-5))'));
        for (let i = 0; i < 100 && !(await colors(1))[2]; i++) await new Promise(resolve => setTimeout(resolve, 10));
        near('large inline image', (await colors(1))[2], cell * 20);
        // Without inline images the element shows none.
        await run("t.inlineImages = false");
        if ((await colors(0))[2] || (await colors(1))[2]) fail('images without the option');
        await run(String.raw`t.inlineImages = true; t.output('\x1b[2J\x1b[H')`);
        // Kitty graphics from a file: the app gives the bytes at once, later or not at all.
        const kitty = String.raw`(id, path) => '\x1b_Ga=T,t=f,f=32,s=1,v=1,c=2,r=1,O=4,S=4,i=' + id + ';' + btoa(path) + '\x1b\\'`;
        const result = JSON.parse(await run(String.raw`(async () => {
            const kitty = ${kitty}, log = [], replies = [], red = new Uint8Array([255, 0, 0, 255]);
            const read = ({ data }) => replies.push(data.slice(3, -2));
            t.addEventListener('data', read);
            t.output(kitty(1, '/none'));
            t.readImageFile = ({ path, medium, offset, length, signal }) => {
                log.push([path, medium, offset, length, signal.aborted].join());
                return path === '/now' ? red : path === '/later' ? Promise.resolve(red) : path === '/native' ? true : null;
            };
            t.output(kitty(2, '/now') + 'a');
            const now = t.text.trim();
            t.output(kitty(3, '/later') + 'b');
            const waits = t.text.trim();
            t.output('c');
            await new Promise(resolve => setTimeout(resolve, 20));
            t.output(kitty(4, '/no') + 'd');
            return JSON.stringify({ log, replies, now, waits, end: t.text.trim() });
        })()`));
        const want = { log: ['/now,file,4,4,false', '/later,file,4,4,false', '/no,file,4,4,false'], replies: ['i=1;EINVAL: unsupported medium', 'i=2;OK', 'i=3;OK', 'i=4;EINVAL: unsupported medium'], now: 'a', waits: 'a', end: 'a  bcd' };
        if (JSON.stringify(result) !== JSON.stringify(want)) fail('files ' + JSON.stringify(result));
        near('images from files', (await colors(0))[0], cell * 4);
        // Only a preload script lets the terminal read a file. Its session starts with a reader.
        const native = JSON.parse(await run(String.raw`(async () => {
            const kitty = ${kitty}, replies = [];
            p.addEventListener('data', ({ data }) => replies.push(data.slice(3, -2)));
            p.output(kitty(5, FILE));
            for (let i = 0; i < 100 && !replies.length; i++) await new Promise(resolve => setTimeout(resolve, 10));
            p.output(kitty(6, '/other'));
            for (let i = 0; i < 100 && replies.length < 2; i++) await new Promise(resolve => setTimeout(resolve, 10));
            return JSON.stringify(replies);
        })()`));
        __omapp.module.createRequire()('node:fs').unlinkSync(await run('FILE'));
        if (native.join() !== 'i=5;OK,i=6;EINVAL: unsupported medium') fail('native files ' + native);
        "#,
    &[
      (
        "term.html",
        "<style>:root{-terminal-red:#ff0000}body{margin:0;background:white}\
                 terminal{display:block;font:16px/20px Menlo;width:20ch;height:5lh;color:#000}</style>\
                 <terminal id=t></terminal>\
                 <script type=preload>const require = __omapp.module.createRequire(), { writeFileSync } = require('node:fs'), file = require('node:path').join(require('node:os').tmpdir(), 'omapp-kitty-' + process.pid);\
                 writeFileSync(file, new Uint8Array(8));\
                 __omapp.contextBridge.exposeInMainWorld('FILE', file);\
                 __omapp.contextBridge.exposeInMainWorld('create', read => new __omapp.terminal.Session({ manual: true, readImageFile: read ? ({ path }) => path === file : undefined }));</script>\
                 <script>globalThis.t = create(false); globalThis.p = create(true); document.getElementById('t').session = t;</script>",
      ),
      ("package.json", r#"{"features":["terminal"]}"#),
    ],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn terminals_keep_a_size_and_follow_their_css() {
  run_hidden(
    r#"
        await load('term.html');
        // Counts the pixels of a row of cells by color: [red, green, blue, dark].
        const colors = async row => {
            const bytes = (await win.webContents.capturePage({ x: 0, y: row * 20, width: 200, height: 20 })).toBitmap();
            const count = [0, 0, 0, 0];
            for (let i = 0; i < bytes.length; i += 4) {
                const [b, g, r] = [bytes[i], bytes[i + 1], bytes[i + 2]];
                if (r > 200 && g < 60 && b < 60) count[0]++;
                else if (g > 200 && r < 60 && b < 60) count[1]++;
                else if (b > 200 && r < 60 && g < 60) count[2]++;
                else if (r < 60 && g < 60 && b < 60) count[3]++;
            }
            return count;
        };
        const check = (name, got, want) => { if (got !== want) fail(name + ': ' + got); };
        // The first task of the page reads the room before any frame, and a held size needs no frame.
        check('before a frame', await run('first'), '20,5,20,80,24,20,5,30,3');
        await draw();
        check('held', await run('[t.cols, t.rows, t.availableCols].join()'), '30,3,20');
        await run('t.resize()');
        check('fits again', await run('[t.cols, t.rows].join()'), '20,5');
        // A new layout counts before its frame, and an element without a box keeps its last room.
        check('new layout', await run("el.style.width = '10ch'; const wide = t.availableCols; el.style.display = 'none'; [wide, t.availableCols, (t.resize(12, 4), t.cols)].join()"), '10,10,12');
        await run("el.style.cssText = 'letter-spacing: 5px'");
        await draw();
        check('letter spacing', await run('t.availableCols'), 13);
        await run("el.removeAttribute('style'); t.resize()");
        await draw();
        await run(String.raw`t.output('\x1b[?25lab\x1b[1;31mXXXX\x1b[0m\r\n\x1b[38;2;250;250;250mXXXX\x1b[0m\r\n')`);
        const [bold, faint] = [await colors(0), await colors(1)];
        if (bold[0] < 40 || bold[1] || faint[3]) fail('plain look: ' + bold + ' / ' + faint);
        await run("el.style.cssText = '-terminal-bold-bright: true; -terminal-minimum-contrast: 15'");
        const [bright, dark] = [await colors(0), await colors(1)];
        if (bright[0] || dark[3] < 40) fail('bright bold and contrast: ' + bright + ' / ' + dark);
        await run("el.style.cssText = '-terminal-bold-weight: normal'");
        const light = await colors(0);
        if (light[0] < 40 || light[0] >= bold[0]) fail('bold weight: ' + light + ' / ' + bold);
        // A mark follows its text without a change of the cells.
        await run("globalThis.mark = t.decorate([{ start: { x: 0, y: 2 }, end: { x: 3, y: 2 }, background: '#0000ff' }]); void 0");
        const cell = (await colors(2))[2] / 4;
        if (cell < 100) fail('mark: ' + await colors(2));
        await run('mark.dispose()');
        if ((await colors(2))[2]) fail('no mark: ' + await colors(2));
        // An opaque selection leaves half of the background that a cell has.
        await run("el.insertAdjacentHTML('beforebegin', '<style>terminal::selection{background:#0000ff}</style>'); t.output('\\x1b[H\\x1b[2J\\x1b[48;2;255;0;0mXXXX\\x1b[0m'); t.selectAll()");
        await draw();
        const fills = (await win.webContents.capturePage({ x: 0, y: 1, width: 30, height: 1 })).toBitmap();
        if (!(fills[0] > 100 && fills[0] < 156 && fills[2] > 100 && fills[2] < 156)) fail('selection on a background: ' + Array.from(fills.slice(0, 4)) + ' ' + JSON.stringify(await run('t.selectedText')));
        await run("t.clearSelection(); t.output('\\x1b[H\\x1b[2J\\r\\n\\r\\n')");
        await draw();
        // The cursor without the focus, by its style.
        await run("t.output('\\x1b[?25h'); el.style.caretColor = '#0000ff'");
        const cursor = [];
        for (const style of ['none', 'bar', 'underline', 'auto', 'block']) {
            await run(`el.style.setProperty('-terminal-cursor-inactive-style', '${style}')`);
            cursor.push((await colors(2))[2]);
        }
        if (cursor[0] || cursor.some((count, index) => index && count <= 0) || Math.abs(cursor[4] - cell) > cell / 4 || cursor[3] >= cell / 1.5) fail('cursors: ' + cursor + ' cell ' + cell);
        check('computed', await run("[getComputedStyle(el).getPropertyValue('-terminal-cursor-inactive-style'), CSS.supports('-terminal-cursor-style', 'bar'), CSS.supports('-terminal-cursor-style', 'red'), CSS.supports('-terminal-bold-weight', '500')].join()"), 'block,true,false,true');
        "#,
    &[
      (
        "term.html",
        "<style>:root{-terminal-red:#ff0000;-terminal-bright-red:#00ff00}body{margin:0;background:white}\
                 terminal{display:block;font:16px/20px Menlo;width:20ch;height:5lh;color:#000}</style>\
                 <terminal id=t></terminal>\
                 <script type=preload>__omapp.contextBridge.exposeInMainWorld('create', options => new __omapp.terminal.Session(options));</script>\
                 <script>globalThis.el = document.getElementById('t'); globalThis.t = create({ manual: true }); el.session = t;\
                 globalThis.first = [t.availableCols, t.availableRows, t.cellSize.height, t.cols, t.rows, (t.resize(), t.cols), t.rows, (t.resize(30, 3), t.cols), t.rows].join();</script>",
      ),
      ("package.json", r#"{"features":["terminal"]}"#),
    ],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn bounds_keep_their_width_after_a_zoom_change() {
  run_hidden(
    r#"
        await load('zoom.html');
        const width = () => run("document.getElementById('t').getBoundingClientRect().width");
        for (const zoom of [1, 1.25, 1]) {
            win.webContents.setZoomFactor(zoom);
            await draw();
            await run("{ const t = document.getElementById('t'); for (let i = 0; i < 200; i++) { t.style.width = `min(50%, ${300 + i}px)`; t.getBoundingClientRect(); } } void 0");
            const got = await width();
            if (Math.abs(got - 250) > 0.5) fail('width at zoom ' + zoom + ': ' + got);
        }
        "#,
    &[(
      "zoom.html",
      "<body style='margin:0'><div style='width:600px;display:flex'><i style='width:100px;flex:none'></i>\
             <div style='flex:1'><div id=t style='height:4px;width:min(50%,10px)'></div></div></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn pretty_rows_rects_and_carets_of_case_mappings_like_chrome() {
  run_hidden(
        &r#"
        await load('page.html');
        // Chrome's values. Pretty moves `buff` down, but not with `break-spaces`, `::first-line` or a tab. Text far
        // below the window keeps its indent and justified spaces. A click in the `SS` of `ß` goes to its nearer side.
        const got = await run(`JS`);
        const want = '1,0,0,0 ; 30,1,26 0,21,40 13,41,35 106,41,38 ; 0,1,26 76,21,8 0,41,35 93,41,38 ; 4,4,5,5,5,6 ; 140';
        if (got !== want) fail(got);
        "#
        .replace("JS", r#"(()=>{const top=id=>{const p=document.getElementById(id);return p.querySelector('b').getBoundingClientRect().top-p.getBoundingClientRect().top>5?1:0};const word=(id,w)=>{const p=document.getElementById(id),t=p.firstChild,i=t.data.indexOf(w),r=document.createRange();r.setStart(t,i);r.setEnd(t,i+w.length);const o=p.getBoundingClientRect();return [...r.getClientRects()].map(q=>[q.x-o.x,q.y-o.y,q.width].map(Math.round).join(',')).join('|')};const s=document.getElementById('s').getBoundingClientRect(),t=document.getElementById('s').firstChild;const caret=x=>{const r=document.caretRangeFromPoint(s.left+x,s.top+s.height/2);return r.startOffset};const w=s.width;return [['a','b','c','d'].map(top).join(),['The','jumps','small','otters'].map(w=>word('g',w)).join(' '),['The','a','small','otters'].map(w=>word('h',w)).join(' '),[0.70,0.76,0.80,0.84,0.88,0.95].map(f=>caret(w*f)).join(),Math.round(w)].join(' ; ')})()"#),
        &[("page.html", "<body style='margin:0;font:13.5px Helvetica'><style>p{margin:0 0 4px;width:210px;text-wrap:pretty}b{font-weight:400}.f::first-line{color:red}i{font-style:normal}</style>\
             <p id=a>Can you grab 20 kg of <b>buff</b> stoneware?</p>\
             <p id=b style='white-space:break-spaces'>Can you grab 20 kg of <b>buff</b> stoneware?</p>\
             <p id=c class=f>Can you grab 20 kg of <b>buff</b> stoneware?</p>\
             <p id=d style='white-space:pre-wrap'>Can\tyou grab 20 kg of <b>buff</b> stoneware?</p>\
             <p id=e style='font-size:30px;width:auto;text-transform:uppercase'><i id=s>straße</i></p>\
             <div style='height:3000px'></div>\
             <p id=g style='font:15px/20px Helvetica;width:200px;text-indent:30px;text-wrap:wrap'>The quick brown fox jumps over the lazy dog while a small band of otters</p>\
             <p id=h style='font:15px/20px Helvetica;width:200px;text-align:justify;text-wrap:wrap'>The quick brown fox jumps over the lazy dog while a small band of otters</p>\
             </body>")],
    );
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires the macOS window server"]
fn webview_elements_load_events_methods_and_layout_like_electron() {
  run_hidden(
    r#"
        const server = __omapp.http.createServer((request, response) => {
          if (request.url === '/old') { response.writeHead(302, { location: '/b' }); return response.end(); }
          response.setHeader('content-type', 'text/html');
          response.end(`<title>${request.url}</title><body style="margin:0;background:red">find find<script>console.warn('hi', 1)</script>`);
        });
        await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
        const base = `http://127.0.0.1:${server.address().port}`;
        const host = new BrowserWindow({ width: 400, height: 300, useContentSize: true, show: false, focusable: false, webPreferences: { webviewTag: true } });
        const page = code => host.webContents.executeJavaScript(code);
        const frame = () => host.webContents.capturePage({ x: 0, y: 0, width: 1, height: 1 });
        const seen = [], created = [];
        app.on('web-contents-created', (_, contents) => created.push(contents));
        host.webContents.on('will-attach-webview', (event, preferences, params) => {
          seen.push([params.src, preferences.partition, params.allowpopups, preferences.nodeIntegration].join());
          if (params.src === 'about:blank#no') event.preventDefault();
        });
        host.webContents.on('did-attach-webview', (_, contents) => seen.push([contents.getType(), contents.hostWebContents === host.webContents, __omapp.webContents.fromId(contents.id) === contents, created.at(-1) === contents, BrowserWindow.fromWebContents(contents) === host].join()));
        await host.loadFile('app:///page.html');
        await frame();
        // The guest loads under `display: none` too.
        await page(`globalThis.view = document.createElement('webview');
          globalThis.log = [];
          for (const name of ['did-attach', 'did-start-navigation', 'did-start-loading', 'did-redirect-navigation', 'load-commit', 'did-navigate', 'dom-ready', 'did-finish-load', 'did-stop-loading', 'did-fail-load', 'page-title-updated', 'console-message', 'found-in-page', 'destroyed'])
            view.addEventListener(name, event => log.push([name, event.url ?? event.title ?? event.message ?? event.result?.matches ?? event.errorCode, event]));
          view.setAttribute('partition', 'guest'); view.src = '${base}/a';
          let error = ''; try { view.getURL(); } catch (e) { error = e.message; }
          if (!error.startsWith('The WebView must be attached')) throw Error('no error before the attach: ' + error);
          document.getElementById('box').append(view); 1`);
        const until = async (code, what) => { for (const end = Date.now() + 6000; !await page(code); await frame()) if (Date.now() > end) fail(what + ': ' + await page('JSON.stringify(log.map(item => item.slice(0, 2)))')); };
        await until(`log.some(([name]) => name === 'did-stop-loading')`, 'load');
        const names = (await page(`log.map(item => item[0]).filter((name, i, all) => all.indexOf(name) === i).join()`));
        for (const name of ['did-attach', 'did-start-navigation', 'did-start-loading', 'load-commit', 'did-navigate', 'dom-ready', 'did-finish-load', 'did-stop-loading', 'console-message']) if (!names.split(',').includes(name)) fail(name + ' is missing in ' + names);
        if (!names.startsWith('did-attach,did-start-navigation,did-start-loading,')) fail('order: ' + names);
        const guest = created.at(-1), id = await page('view.getWebContentsId()');
        if (id !== guest.id) fail('id ' + id);
        const state = await page(`JSON.stringify([view.getURL(), view.getTitle(), view.isLoading(), view.canGoBack(), view.getZoomLevel(), view.constructor.name, view.shadowRoot, view.childNodes.length])`);
        if (state !== JSON.stringify([base + '/a', '/a', false, false, 0, 'HTMLWebViewElement', null, 0])) fail('state ' + state);
        await page(`view.loadURL('${base}/old')`);
        await until(`view.getURL() === '${base}/b' && view.canGoBack()`, 'redirect');
        if (!await page(`log.some(([name]) => name === 'did-redirect-navigation') && view.getAttribute('src') === '${base}/b'`)) fail('no redirect event');
        const loads = await page(`log.filter(([name]) => name === 'did-attach').length + ',' + view.findInPage('find')`);
        if (!/^1,\d+$/.test(loads)) fail('findInPage ' + loads);
        await until(`log.some(([name, count]) => name === 'found-in-page' && count === 2)`, 'found-in-page');
        view: {
          const result = await page(`view.executeJavaScript('innerWidth + document.body.textContent.length * 0')`);
          if (typeof result !== 'number') fail('executeJavaScript ' + result);
          const error = await page(`view.executeJavaScript('nothing.here').then(() => '', error => error.message)`);
          if (!error) fail('no error');
          const failed = await page(`view.loadURL('http://127.0.0.1:1/').then(() => '', error => 'failed')`);
          if (failed !== 'failed') fail('a failed load: ' + await page('view.getURL() + JSON.stringify(log.map(item => item.slice(0, 2)))'));
          await until(`log.some(([name]) => name === 'did-fail-load')`, 'did-fail-load');
        }
        await page(`view.loadURL('${base}/a')`);
        // Shown, clipped by its scroller, and below what the page draws later.
        const bgr = bitmap => [...bitmap].slice(0, 3).reverse().join();
        const pixel = async (x, y) => bgr((await host.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap());
        const shows = async (x, y, color, what) => { for (const end = Date.now() + 6000; ;) { const value = await pixel(x, y); if (value === color) return; if (Date.now() > end) fail(what + ': ' + value); } };
        await page(`document.getElementById('box').style.display = 'block'; 1`);
        await shows(50, 50, '255,0,0', 'the guest');
        await shows(20, 15, '0,0,255', 'the menu above the guest');
        await shows(50, 150, '255,255,255', 'below the box');
        await page(`document.getElementById('box').scrollTop = 100; 1`);
        await shows(50, 80, '255,255,255', 'the scrolled box');
        await page(`document.getElementById('box').scrollTop = 0; document.getElementById('box').style.transform = 'translateX(100px)'; 1`);
        await shows(50, 50, '255,255,255', 'left of the moved box');
        await shows(250, 50, '255,0,0', 'the moved box');
        const shot = await page(`view.capturePage().then(image => { const { width } = image.getSize(); return [image.isEmpty(), width >= 200, image.toDataURL().slice(0, 22)].join(); })`);
        if (shot !== 'false,true,data:image/png;base64,') fail('capturePage ' + shot);
        // A guest that main prevents, and one that main closes.
        await page(`globalThis.other = document.createElement('webview'); other.src = 'about:blank#no'; document.body.append(other); 1`);
        await until(`log.push(0) > 3`, 'time');
        await new Promise(resolve => setTimeout(resolve, 100));
        if (await page(`(() => { try { return other.getWebContentsId(); } catch { return 'none'; } })()`) !== 'none') fail('a prevented guest');
        await page('view.remove(); 1');
        await new Promise(resolve => setTimeout(resolve, 100));
        if (!guest.isDestroyed()) fail('a removed element keeps its guest');
        await page('document.body.append(view); 1');
        await new Promise(resolve => setTimeout(resolve, 100));
        const again = created.at(-1);
        if (again === guest || again.isDestroyed()) fail('no new guest');
        host.webContents.reload();
        await new Promise(resolve => setTimeout(resolve, 500));
        if (!again.isDestroyed()) fail('a reload keeps the guest');
        if (seen.slice(0, 3).join('|') !== `${base}/a,guest,false,false|webview,true,true,true,true|about:blank#no,,false,false`) fail(seen.join('|'));
        host.destroy(); server.close();
        "#,
    &[(
      "page.html",
      "<body style='margin:0'><div id='box' style='display:none;width:200px;height:100px;overflow:auto'><style>webview{height:160px;margin-bottom:100px}</style></div><div style='position:absolute;left:10px;top:10px;width:30px;height:10px;background:blue'></div></body>",
    )],
  );
}

#[test]
#[ignore = "requires a window server"]
fn permission_handlers_decide_for_pages() {
  run_hidden(
    r#"
        const { session } = __omapp, asked = [];
        await load('page.html');
        const states = `Promise.all(['clipboard-read', 'storage-access', 'camera'].map(name => navigator.permissions.query({ name }).then(status => status.state))).then(String)`;
        if (await run(states) !== 'granted,granted,denied') fail('without handlers: ' + await run(states));
        session.defaultSession.setPermissionCheckHandler((contents, permission, origin, details) => { asked.push(['check', contents === win.webContents, permission, origin === details.securityOrigin].join()); return permission !== 'clipboard-read'; });
        if (await run(states) !== 'denied,granted,denied') fail('check: ' + await run(states));
        if (asked.join('|') !== 'check,true,clipboard-read,true|check,true,storage-access,true') fail('checks: ' + asked.join('|'));
        asked.length = 0;
        let granted = false;
        session.defaultSession.setPermissionRequestHandler((contents, permission, callback, details) => {
          asked.push([permission, details.isMainFrame, details.mediaTypes?.join()].join());
          setTimeout(() => { callback(granted); callback(true); }, 5);
        });
        const tries = `(async () => {
          const names = [], attempt = async promise => names.push(await promise.then(() => 'ok', error => error.name));
          await attempt(navigator.clipboard.readText());
          await attempt(navigator.mediaDevices.getUserMedia({ audio: true }));
          await attempt(document.body.requestFullscreen());
          return names.join();
        })()`;
        if (await run(tries) !== 'NotAllowedError,NotAllowedError,TypeError') fail('denied: ' + await run(tries));
        if (asked.join('|') !== 'clipboard-read,true,|media,true,audio|fullscreen,true,') fail('requests: ' + asked.join('|'));
        granted = true;
        if (await run(`navigator.mediaDevices.getUserMedia({ audio: { deviceId: { exact: 'none' } } }).catch(error => error.name)`) !== 'OverconstrainedError') fail('allowed');
        let error = '';
        try { session.defaultSession.setPermissionRequestHandler(1); } catch (thrown) { error = thrown.name; }
        if (error !== 'TypeError') fail('a handler that is not a function: ' + error);
        session.defaultSession.setPermissionRequestHandler(null);
        session.defaultSession.setPermissionCheckHandler(null);
        if (await run(states) !== 'granted,granted,denied') fail('removed handlers');
        "#,
    &[("page.html", "<body>permissions</body>")],
  );
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires the macOS window server"]
fn webview_preloads_get_async_results_of_the_page() {
  run_hidden(
    r#"
        const guest = new __omapp.WebContentsView({ webPreferences: { preload: 'app:///script-9.js' } });
        win.contentView.addChildView(guest);
        const result = new Promise(resolve => guest.webContents.ipc.on('result', (_, ...values) => resolve(values.join('|'))));
        await guest.webContents.loadURL('data:text/html,<p>guest</p>');
        const seen = await Promise.race([result, new Promise(resolve => setTimeout(() => resolve('nothing'), 5000))]);
        if (seen !== '5|no|7') fail('results: ' + seen);
        guest.webContents.close();
        "#,
    &[(
      "script-9.js",
      "/*omapp:preload*/const { ipcRenderer, contextBridge } = __omapp; const run = func => contextBridge.executeInMainWorld({ func }); (async () => { ipcRenderer.send('result', await run(async () => 5), await run(async () => { throw Error('no'); }).catch(error => error.message), run(() => 7)); })().catch(error => ipcRenderer.send('result', String(error)));",
    )],
  );
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires the macOS window server"]
fn webview_preloads_reach_their_element_main_and_page() {
  run_hidden(
    r#"
        // The policy of the page blocks inline scripts, and `eval()` in a strict page, but not the preload.
        const server = __omapp.http.createServer((request, response) => {
          response.setHeader('content-type', 'text/html');
          response.setHeader('content-security-policy', "script-src 'nonce-a'" + (request.url === '/strict' ? '' : " 'unsafe-eval'"));
          response.end(`<p>guest</p><script>globalThis.blocked = 1</script><script nonce="a">(async () => {
            while (!globalThis.ran) await new Promise(resolve => setTimeout(resolve, 5));
            const frozen = Object.isFrozen(api); let error = ''; try { api.fail(); } catch (e) { error = e.message; }
            document.title = [typeof blocked, ran, api.add(1, 2), await api.later(4), api.list.length, error, frozen, await api.invoke(5), typeof __omapp, document.querySelectorAll('html > script').length].join();
          })()</script>`);
        });
        await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
        const host = new BrowserWindow({ width: 400, height: 300, show: false, focusable: false, webPreferences: { webviewTag: true } });
        const page = code => host.webContents.executeJavaScript(code), mains = [];
        host.webContents.on('will-attach-webview', (event, preferences, params) => {
          delete params.preload;
          preferences.preload = 'app:///script-9.js';
          preferences.additionalArguments = ['--extra'];
        });
        host.webContents.on('did-attach-webview', (_, guest) => {
          guest.on('ipc-message', (_, channel, ...args) => mains.push(channel + args));
          guest.on('ipc-message-host', (_, channel) => mains.push('host ' + channel));
          guest.on('preload-error', (_, path, error) => fail('preload: ' + error));
        });
        __omapp.ipcMain.on('main', (event, value) => { mains.push(['main', value, event.sender.getType()].join()); event.sender.send('ask', 1); });
        __omapp.ipcMain.handle('twice', (event, value) => value * 2);
        await host.loadFile('app:///page.html');
        const seen = await page(`new Promise(resolve => {
          const view = document.querySelector('webview'), seen = [];
          view.src = 'http://127.0.0.1:${server.address().port}/';
          view.addEventListener('ipc-message', event => {
            seen.push([event.channel, ...event.args].join());
            if (event.channel === 'answer' && event.args[0] === 2) view.send('ask', 7);
            if (event.channel === 'answer' && event.args[0] === 8) resolve(seen.join('|'));
          });
        })`);
        if (seen !== 'hello,--extra,true|answer,2|answer,8') fail('element: ' + seen);
        const guest = __omapp.webContents.getAllWebContents().find(contents => contents.getType() === 'webview');
        for (const url of ['', 'strict']) {
          if (url) await guest.loadURL(guest.getURL() + url);
          for (const end = Date.now() + 5000; !guest.getTitle().includes(',') && Date.now() < end;) await new Promise(resolve => setTimeout(resolve, 20));
          if (guest.getTitle() !== 'undefined,3,3,8,2,no,true,10,undefined,0') fail('bridge: ' + guest.getTitle());
          await guest.executeJavaScript('document.title = ""');
        }
        if (mains.filter(item => /three/.test(item)).join() !== 'three3,threelater') fail('results: ' + mains.join('|'));
        if (mains.slice(0, 6).join('|') !== 'three3|main1|main,1,webview|host hello|host answer|host answer') fail('main: ' + mains.join('|'));
        // A window without the option has no such element.
        await load('page.html');
        if (await run(`typeof HTMLWebViewElement + document.querySelector('webview').constructor.name`) !== 'undefinedHTMLUnknownElement') fail('a <webview> without webviewTag');
        host.destroy(); server.close();
        "#,
    &[
      (
        "page.html",
        "<body><webview preload='file:///evil.js'></webview></body>",
      ),
      (
        "script-9.js",
        "/*omapp:preload*/const { ipcRenderer, contextBridge } = __omapp; const three = contextBridge.executeInMainWorld({ func: (a, add) => { globalThis.ran = add(a, 2); return ran; }, args: [1, (a, b) => a + b] }); contextBridge.exposeInMainWorld('api', { add: (a, b) => a + b, later: async a => a * 2, list: [1, 2], fail() { throw Error('no'); }, invoke: value => ipcRenderer.invoke('twice', value) }); ipcRenderer.send('three', three ?? 'later'); ipcRenderer.on('ask', (event, value) => ipcRenderer.sendToHost('answer', value + 1)); ipcRenderer.send('main', 1); ipcRenderer.sendToHost('hello', process.argv.at(-1), process.isMainFrame);",
      ),
    ],
  );
}

#[test]
#[cfg(target_os = "macos")]
#[ignore = "requires the macOS window server"]
fn pages_paint_above_their_iframes_like_chrome() {
  run_hidden(
    r#"
        await load('page.html');
        const pixel = async (x, y) => [...(await win.webContents.capturePage({ x, y, width: 1, height: 1 })).toBitmap()].slice(0, 3).reverse().join();
        await appears(() => pixel(50, 80), value => value === '255,0,0', 'the iframe');
        for (const [x, y, color, what] of [
          [20, 20, '0,0,255', 'a box above'], [60, 20, '127,0,128', 'a translucent box above'], [1, 1, '255,255,255', 'a round corner'],
          [150, 50, '0,128,0', 'the border'], [250, 50, '255,128,128', 'an iframe with opacity'], [250, 150, '255,255,255', 'an iframe under a later box'],
        ]) {
          const seen = await pixel(x, y);
          if (seen.split(',').some((value, i) => Math.abs(value - color.split(',')[i]) > 2)) fail(what + ': ' + seen);
        }
        "#,
    &[(
      "page.html",
      "<style>body{margin:0;background:#fff}iframe,div{position:absolute;box-sizing:border-box}</style>\
       <iframe style='width:160px;height:100px;border:0;border-right:20px solid green;border-radius:20px' srcdoc=\"<body style='background:red'>\"></iframe>\
       <iframe style='left:200px;width:100px;height:100px;border:0;opacity:.5' srcdoc=\"<body style='background:red'>\"></iframe>\
       <iframe style='left:200px;top:100px;width:100px;height:100px;border:0' srcdoc=\"<body style='background:red'>\"></iframe>\
       <div style='left:200px;top:100px;width:100px;height:100px;background:#fff'></div>\
       <div style='left:10px;top:10px;width:30px;height:30px;background:blue'></div>\
       <div style='left:50px;top:10px;width:30px;height:30px;background:rgb(0 0 255/.5)'></div>",
    )],
  );
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires the macOS window server"]
fn hidden_windows_get_animation_frames_for_automation() {
  run_hidden(
    r#"
        // The devtools read DRAW_HIDDEN.
        await MCP('windows');
        await load('page.html');
        const frames = await run("new Promise(resolve => { let count = 0; const next = () => ++count === 10 ? resolve(count) : requestAnimationFrame(next); next(); setTimeout(() => resolve(count), 4000) })");
        if (frames !== 10) fail('frames: ' + frames);
        "#,
    &[("page.html", "<!doctype html><body>text</body>")],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn headless_windows_stay_hidden_and_act_shown() {
  run_hidden(
    r#"
        // HEADLESS starts the runtime with --headless.
        app.removeAllListeners('browser-window-focus');
        const shown = new BrowserWindow({ width: 200, height: 100 });
        const events = [];
        for (const name of ['show', 'hide', 'focus', 'blur']) shown.on(name, () => events.push(name));
        await shown.loadFile('app:///page.html');
        const page = await shown.webContents.executeJavaScript("new Promise(resolve => { let count = 0; const next = () => ++count === 10 ? resolve([document.visibilityState, document.hasFocus(), count].join()) : requestAnimationFrame(next); next(); setTimeout(() => resolve('frames: ' + count), 4000) })");
        if (page !== 'visible,true,10') fail('page: ' + page);
        if (!shown.isVisible() || !shown.isFocused() || win.isVisible()) fail('main sees ' + [shown.isVisible(), shown.isFocused(), win.isVisible()]);
        const real = JSON.parse(await MCP('windows')).find(item => item.id === shown.id).state;
        if (real.visible || real.focused) fail('the window shows');
        const hidden = new Promise(resolve => shown.once('blur', resolve));
        shown.hide();
        await hidden;
        if (shown.isVisible() || events.join() !== 'focus,hide,blur') fail('events: ' + events);
        shown.destroy();
        "#,
    &[("page.html", "<!doctype html><body>text</body>")],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn a_no_drag_box_under_tabs_keeps_their_presses() {
  run_hidden(
    r#"
        await load('page.html');
        for (const x of [20, 150, 250]) await MCP('input', { window: win.id, action: 'click', x, y: 15 });
        const seen = await run('new Promise(resolve => setTimeout(() => resolve(seen.join()), 300))');
        // Like Chrome, the empty box takes the place of the tab out of the drag area.
        if (seen !== 'tab,button') fail('presses: ' + seen);
        "#,
    &[(
      "page.html",
      "<style>body{margin:0}#bar{-webkit-app-region:drag;position:relative;height:30px;display:flex}#bar>*{width:100px}\
             #hole{app-region:no-drag;pointer-events:none;position:absolute;inset:0 auto 0 0}#tab,#rest{app-region:initial}#button{app-region:no-drag;order:3}</style>\
             <div id=bar><div id=hole></div><div id=tab>tab</div><div id=rest>rest</div><div id=button>button</div></div>\
             <script>globalThis.seen = []; addEventListener('mousedown', event => seen.push(event.target.id));</script>",
    )],
  );
}

#[test]
#[ignore = "requires the macOS window server"]
fn idle_terminals_draw_again_when_only_the_look_changes() {
  run_hidden(
    r#"
        await load('term.html');
        const dark = async () => {
            const bytes = (await win.webContents.capturePage({ x: 0, y: 0, width: 200, height: 20 })).toBitmap();
            let count = 0;
            for (let i = 0; i < bytes.length; i += 4) if (bytes[i] < 100 && bytes[i + 1] < 100 && bytes[i + 2] < 100) count++;
            return count;
        };
        await run("void t.output('XXXXXXXX')");
        const pale = await dark();
        if (pale) fail('pale text: ' + pale);
        // The colors of the theme stay, but the text gets more contrast.
        await run("el.style.setProperty('-terminal-minimum-contrast', '10')");
        const legible = await dark();
        if (legible < 100) fail('text with contrast: ' + legible);
        await run("el.style.removeProperty('-terminal-minimum-contrast')");
        if (await dark()) fail('text without contrast');
        "#,
    &[
      (
        "term.html",
        "<style>body{margin:0;background:white}terminal{display:block;font:16px/20px Menlo;width:20ch;height:5lh;color:#ccc;background:white}</style>\
                 <terminal id=t></terminal>\
                 <script type=preload>__omapp.contextBridge.exposeInMainWorld('create', options => new __omapp.terminal.Session(options));</script>\
                 <script>globalThis.el = document.getElementById('t'); globalThis.t = create({ manual: true }); el.session = t;</script>",
      ),
      ("package.json", r#"{"features":["terminal"]}"#),
    ],
  );
}
