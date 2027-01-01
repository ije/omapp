use omapp_runtime::{engine::LightJs, engine::Role, host::Host, host::context::JsContext};
use std::{
  cell::RefCell,
  rc::Rc,
  time::{Duration, Instant},
};

fn run(source: &str) {
  let engine = JsContext::new(
    LightJs::load().unwrap(),
    Rc::new(RefCell::new(Host::default())),
    Role::Preload(1),
  )
  .unwrap();
  engine.eval(&format!("globalThis.testResult = 'pending'; (async () => {{ {source} }})().then(() => testResult = 'ok', error => testResult = error.stack || String(error));"), "child-test").unwrap();
  let deadline = Instant::now() + Duration::from_secs(60);
  loop {
    engine.tick().unwrap();
    let result = engine.eval("testResult", "child-result").unwrap();
    if result != "pending" {
      assert_eq!(result, "ok");
      break;
    }
    assert!(Instant::now() < deadline, "Child process test timed out");
    std::thread::sleep(Duration::from_millis(1));
  }
}

#[test]
fn modules_on_disk_load_with_hooks() {
  let dir = tempfile::tempdir().unwrap();
  for (name, source) in [
    (
      "a.mjs",
      r#"#!/usr/bin/env node
import fs, { readFileSync as read } from 'fs'; import esm, { b } from "esm"; import cjs, { q } from 'cjs'
import data from './data.json' with { type: 'json' }; import { typed } from './typed'
export * as "the data" from './b.mjs'
const text = `${/['"`]import {/.test("x") ? 1 : `import('y')`}`, ratio = 4 / 2 / 1
export default [typeof read, fs.readFileSync === read, esm, b, cjs.r, q, data.z, typed, text, ratio, import.meta.filename.endsWith('a.mjs'), import.meta.resolve('esm').endsWith('i.js')]
export const later = name => import(name)
const table = { import(x) { return x } }, called = table.import(3)
export { called }"#,
    ),
    ("b.mjs", "export const s = 's'; await 0"),
    ("data.json", r#"{"z":9}"#),
    ("typed.ts", "export const typed: number = 7"),
    ("bad.tsx", ""),
    (
      "node_modules/esm/package.json",
      r##"{"type":"module","imports":{"#two":"./two.js"},"exports":{".":{"require":"./no.js","import":"./i.js"},"./s/*":"./s/*.js"}}"##,
    ),
    (
      "node_modules/esm/i.js",
      "import { two } from '#two'; export default 1; export const b = two",
    ),
    ("node_modules/esm/two.js", "export const two = 2"),
    ("node_modules/cjs/package.json", r#"{"main":"m"}"#),
    (
      "node_modules/cjs/m.js",
      "exports.q = 5; exports.r = require('./n').z",
    ),
    ("node_modules/cjs/n.json", r#"{"z":8}"#),
  ] {
    let file = dir.path().join(name);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, source).unwrap();
  }
  run(&format!(
    r#"const {{assert,fs,module:nodeModule,url:{{pathToFileURL,fileURLToPath}}}}=__omapp,base=pathToFileURL({base}).href+'/',seen=[];
        const hooks=nodeModule.registerHooks({{
          resolve(specifier,context,next){{
            seen.push(specifier);
            try{{return next(specifier,context);}}catch(error){{if(error.code!=='ERR_MODULE_NOT_FOUND'||specifier!=='./typed')throw error;return {{url:new URL(specifier+'.ts',context.parentURL).href,shortCircuit:true}};}}
          }},
          load:(url,context,next)=>url.endsWith('.ts')?{{format:'module',source:fs.readFileSync(fileURLToPath(url),'utf8').replace(': number',''),shortCircuit:true}}:next(url,context),
        }});
        const a=await import(base+'a.mjs');
        assert.deepStrictEqual(a.default,['function',true,1,2,8,5,9,7,"import('y')",2,true,true]);
        assert.strictEqual(a.called,3);assert.strictEqual(a['the data'].s,'s');
        assert.strictEqual((await a.later('./b.mjs')).s,'s');
        assert.ok(['fs','esm','cjs','./data.json','./typed','#two','./n','./b.mjs'].every(name=>seen.includes(name)),seen.join());
        for(const [name,code] of [['./none.mjs','ERR_MODULE_NOT_FOUND'],['./node_modules','ERR_UNSUPPORTED_DIR_IMPORT'],['nopkg','ERR_MODULE_NOT_FOUND'],['esm/zz','ERR_PACKAGE_PATH_NOT_EXPORTED'],['./bad.tsx','ERR_UNKNOWN_FILE_EXTENSION']])
          await assert.rejects(a.later(name),{{code}});
        hooks.deregister();const count=seen.length;
        const require=nodeModule.createRequire(base+'a.mjs');
        assert.strictEqual(require('cjs'),(await a.later('cjs')).default);assert.strictEqual(seen.length,count);
        assert.throws(()=>require('./b.mjs'),{{code:'ERR_REQUIRE_ESM'}});assert.throws(()=>require('./none'),{{code:'MODULE_NOT_FOUND'}});"#,
    base = serde_json::json!(dir.path().canonicalize().unwrap()),
  ));
}

#[cfg(unix)]
#[test]
fn sockets_are_child_stdio() {
  let dir = tempfile::tempdir().unwrap();
  run(&format!(
    r#"const {{assert,child_process:{{spawn}},events:{{once}}}}=__omapp,net=__omapp.module.createRequire()('net'),path={path},accepted=[];
        const server=net.createServer({{allowHalfOpen:true}},socket=>accepted.push(socket)).listen(path);await once(server,'listening');
        const open=async()=>{{const socket=net.connect({{path,allowHalfOpen:true}});await once(socket,'connect');while(!accepted.length)await new Promise(resolve=>setTimeout(resolve,1));return [socket,accepted.pop()];}};
        const [input,far]=await open(),[extra,report]=await open();
        const child=spawn('/bin/sh',['-c','read a; echo "got $a" >&3; exit 4'],{{stdio:[input,'pipe','inherit',extra]}});
        input.destroy();extra.destroy();let text='';report.on('data',data=>text+=data);
        far.write('line\n');const ended=once(report,'end');
        assert.deepStrictEqual(await once(child,'exit'),[4,null]);await ended;assert.strictEqual(text,'got line\n');
        assert.throws(()=>spawn('/bin/sh',[],{{stdio:[input]}}),{{code:'ERR_INVALID_ARG_VALUE'}});
        far.destroy();report.destroy();server.close();"#,
    path = serde_json::json!(dir.path().join("s")),
  ));
}

#[test]
fn events_once_resolves_rejects_and_cleans_up() {
  run(
    r#"
        const { EventEmitter, once } = __omapp.events;
        const assert = (condition, message) => { if (!condition) throw Error(message); };
        const emitter = new EventEmitter();
        let calls = 0;
        function listener(value) { assert(this === emitter, 'Listener this'); calls += value; }
        emitter.on('data', listener).on('data', listener).off('data', listener);
        assert(emitter.emit('data', 2) && calls === 2, 'Remove one duplicate');
        emitter.once('single', listener).off('single', listener);
        assert(!emitter.emit('single', 5), 'Remove once by original listener');
        emitter.once('recursive', () => { calls++; emitter.emit('recursive'); });
        emitter.emit('recursive');
        assert(calls === 3, 'Once reentrancy');
        const pending = once(emitter, 'close');
        emitter.emit('close', 7, null);
        const args = await pending;
        assert(args[0] === 7 && args[1] === null, 'Once arguments');
        assert(emitter.listenerCount('close') === 0 && emitter.listenerCount('error') === 0, 'Once cleanup');
        const failure = once(emitter, 'close');
        const error = Error('failure');
        emitter.emit('error', error);
        try { await failure; throw Error('Missing rejection'); } catch (caught) { assert(caught === error, 'Error identity'); }
        assert(emitter.listenerCount('close') === 0, 'Failure cleanup');
        const errorEvent = once(emitter, 'error');
        emitter.emit('error', error);
        assert((await errorEvent)[0] === error, 'Waiting for error');
        const controller = new AbortController();
        const aborted = once(emitter, 'close', { signal: controller.signal });
        controller.abort('cancelled');
        try { await aborted; throw Error('Missing abort'); } catch (caught) { assert(caught.name === 'AbortError', 'Abort error'); }
        assert(emitter.listenerCount('close') === 0 && emitter.listenerCount('error') === 0, 'Abort cleanup');
        const target = new EventTarget();
        const event = new Event('ready');
        const ready = once(target, 'ready');
        target.dispatchEvent(event);
        assert((await ready)[0] === event, 'EventTarget support');
    "#,
  );
}

#[test]
fn diagnostics_channels_without_subscribers_are_freed() {
  let engine = JsContext::new(
    LightJs::load().unwrap(),
    Rc::new(RefCell::new(Host::default())),
    Role::Preload(1),
  )
  .unwrap();
  engine.eval("globalThis.dc = __omapp.module.createRequire()('diagnostics_channel'); globalThis.seen = []; dc.subscribe('kept', message => seen.push(message)); globalThis.refs = Array.from({ length: 1000 }, (_, i) => new WeakRef(dc.channel('gone' + i))); 0", "channels").unwrap();
  engine.collect_garbage();
  engine.tick().unwrap();
  assert_eq!(
    engine
      .eval("dc.channel('kept').publish(1); [refs.filter(ref => ref.deref()).length < 100, dc.hasSubscribers('kept'), seen.join()].join()", "check")
      .unwrap(),
    "true,true,1"
  );
}

#[cfg(unix)]
#[test]
fn child_process_output_stdin_errors_and_signals() {
  run(
    r#"
        const { spawn } = __omapp.child_process;
        const { once } = __omapp.events;
        const assert = (condition, message) => { if (!condition) throw Error(message); };
        const child = spawn('/bin/sh', ['-c', 'printf "output\\n"; printf "error\\n" >&2; exit 7']);
        let out = '', err = '';
        const order = [];
        child.on('spawn', () => order.push('spawn'));
        child.stdout.on('data', data => { assert(data instanceof Uint8Array, 'Byte chunk'); out += `${data}`; });
        child.stderr.on('data', data => { err += data.toString(); });
        child.stdout.on('end', () => order.push('stdout:end'));
        child.stderr.on('end', () => order.push('stderr:end'));
        child.on('exit', (code, signal) => { assert(code === 7 && signal === null, 'Exit arguments'); order.push('exit'); });
        child.on('close', () => order.push('close'));
        const [code, signal] = await once(child, 'close');
        assert(code === 7 && signal === null && child.exitCode === 7, 'Close arguments');
        assert(out === 'output\n' && err === 'error\n', 'Decoded output');
        assert(order[0] === 'spawn' && order.at(-1) === 'close' && order.includes('stdout:end') && order.includes('stderr:end'), 'Close follows stream ends');
        assert(!child.kill(), 'Cannot kill closed child');
        const cat = spawn('/bin/cat');
        let echoed = '';
        cat.stdout.on('data', data => { echoed += data; });
        cat.stdin.write('hello 🌊');
        cat.stdin.end(new Uint8Array([99, 33, 99]).subarray(1, 2));
        assert((await once(cat, 'close'))[0] === 0 && echoed === 'hello 🌊!', 'Async stdin');
        const all = Buffer.from(Array.from({ length: 256 }, (_, i) => i)), binary = spawn('/bin/cat'), chunks = [];
        binary.stdout.on('data', data => chunks.push(data));
        binary.stdin.end(all);
        await once(binary, 'close');
        assert(Buffer.concat(chunks).equals(all) && __omapp.child_process.spawnSync('/bin/cat', [], { input: all }).stdout.equals(all), 'Binary stdio');
        const late = spawn('/bin/sh', ['-c', '(sleep 0.02; printf x) & exit 0']), lateOrder = [];
        late.stdout.on('data', () => {});
        late.stdout.on('end', () => lateOrder.push('end'));
        late.on('close', () => lateOrder.push('close'));
        await once(late, 'close');
        assert(lateOrder.join() === 'end,close', 'Close follows a late stream end');
        const missing = spawn('/omapp-does-not-exist');
        const failureOrder = [];
        missing.on('error', () => failureOrder.push('error'));
        missing.on('close', () => failureOrder.push('close'));
        try { await once(missing, 'close'); throw Error('Missing spawn rejection'); }
        catch (error) { assert(error.code === 'ENOENT' && error.path === '/omapp-does-not-exist', 'Spawn error details'); }
        assert(failureOrder.join(',') === 'error,close', 'Failure event order');
        const sleeper = spawn('/bin/sleep', ['30']);
        await once(sleeper, 'spawn');
        assert(sleeper.kill(0) && sleeper.signalCode === null, 'Signal 0 checks that the child lives');
        assert(sleeper.kill() && sleeper.killed, 'Kill');
        const killed = await once(sleeper, 'close');
        assert(killed[0] === null && killed[1] === 'SIGTERM', 'Signal exit');
        const environment = spawn('/bin/sh', ['-c', 'printf "%s:%s" "$OMAPP_CHILD_TEST" "$PWD"'], { env: { OMAPP_CHILD_TEST: 'value' }, cwd: '/usr', stdio: ['ignore', 'pipe', 'ignore'] });
        let value = '';
        environment.stdout.on('data', data => { value += data; });
        assert(environment.stdin === null && environment.stderr === null, 'Stdio options');
        await once(environment, 'close');
        assert(value === 'value:/usr', 'Environment and cwd');
    "#,
  );
}

#[cfg(unix)]
#[test]
fn file_flags_and_copies_never_lose_data() {
  run(
    r#"
        const { fs, path, os } = __omapp;
        const assert = (condition, message) => { if (!condition) throw Error(message); };
        const code = action => { try { action(); } catch (error) { return error.code; } };
        const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'omapp-flags-')), file = path.join(dir, 'data'), text = () => fs.readFileSync(file, 'utf8');
        fs.writeFileSync(file, 'hello world');
        fs.writeFileSync(file, 'HE', { flag: 'r+' });
        assert(text() === 'HEllo world', 'r+ overwrites without truncating: ' + text());
        assert(code(() => fs.writeFileSync(file, 'x', { flag: 'r' })) === 'EBADF' && text() === 'HEllo world', 'r never writes');
        assert(code(() => fs.writeFileSync(path.join(dir, 'missing'), 'x', { flag: 'r+' })) === 'ENOENT', 'r+ needs a file');
        fs.appendFileSync(file, '!', { flag: 'as' });
        const fd = fs.openSync(file, 'rs+');
        fs.writeSync(fd, 'h', 0);
        fs.closeSync(fd);
        assert(text() === 'hEllo world!', 'as and rs+: ' + text());
        assert(code(() => fs.openSync(file, 'rw')) === 'ERR_INVALID_ARG_VALUE', 'invalid flags');
        fs.copyFileSync(file, file);
        fs.linkSync(file, path.join(dir, 'link'));
        fs.copyFileSync(path.join(dir, 'link'), file);
        await fs.promises.copyFile(file, file);
        assert(text() === 'hEllo world!', 'copying a file onto itself emptied it');
        assert(code(() => fs.copyFileSync(file, file, fs.constants.COPYFILE_EXCL)) === 'EEXIST', 'COPYFILE_EXCL');
        assert(code(() => fs.cpSync(file, file)) === 'ERR_FS_CP_EINVAL', 'cp onto itself');
        fs.mkdirSync(path.join(dir, 'tree'));
        fs.writeFileSync(path.join(dir, 'tree', 'leaf'), 'leaf');
        let failure;
        await fs.promises.cp(path.join(dir, 'tree'), path.join(dir, 'tree', 'inner'), { recursive: true }).catch(error => { failure = error; });
        assert(failure?.code === 'ERR_FS_CP_EINVAL' && !fs.existsSync(path.join(dir, 'tree', 'inner')), 'cp into itself');
        assert(text() === 'hEllo world!', 'cp changed the source');
        fs.rmSync(dir, { recursive: true });
    "#,
  );
}

#[test]
fn gcm_tags_must_be_complete() {
  run(
    r#"
        const { crypto } = __omapp;
        const assert = (condition, message) => { if (!condition) throw Error(message); };
        const code = action => { try { action(); } catch (error) { return error.code; } };
        const key = crypto.randomBytes(32), iv = crypto.randomBytes(12), cipher = crypto.createCipheriv('aes-256-gcm', key, iv);
        const sealed = Buffer.concat([cipher.update('attack at dawn'), cipher.final()]), tag = cipher.getAuthTag();
        const decipher = () => crypto.createDecipheriv('aes-256-gcm', key, iv);
        const copy = Buffer.from(tag), opened = decipher().setAuthTag(copy);
        copy.fill(0);
        assert(Buffer.concat([opened.update(sealed), opened.final()]).toString() === 'attack at dawn', 'GCM round trip with a copied tag');
        assert(code(() => decipher().setAuthTag(tag.subarray(0, 12))) === 'ERR_CRYPTO_INVALID_AUTH_TAG', 'short tag');
        const truncated = decipher();
        truncated.update(sealed.subarray(0, -4));
        assert(code(() => truncated.setAuthTag(Buffer.concat([sealed.subarray(-4), tag])).final()) === 'ERR_CRYPTO_INVALID_AUTH_TAG', 'a long tag authenticated a truncated message');
        assert(code(() => crypto.createDecipheriv('aes-256-gcm', key, iv, { authTagLength: 8 })) === 'ERR_CRYPTO_INVALID_AUTH_TAG', 'short authTagLength');
        const short = crypto.createCipheriv('aes-256-gcm', key, iv, { authTagLength: 12 });
        short.update('x'); short.final();
        assert(short.getAuthTag().length === 12, 'cipher authTagLength');
    "#,
  );
}

#[test]
fn crypto_rejects_what_node_rejects() {
  run(
    r#"
        const { crypto } = __omapp;
        const assert = (condition, message) => { if (!condition) throw Error(message); };
        const code = action => { try { action(); } catch (error) { return error.code; } };
        const data = Buffer.from('data'), ec = crypto.generateKeyPairSync('ec', { namedCurve: 'P-256' });
        const sig = crypto.sign('sha256', data, ec.privateKey);
        assert(crypto.verify('sha256', data, ec.publicKey, sig), 'DER signature');
        assert(!crypto.verify('sha256', data, ec.publicKey, Buffer.concat([sig, Buffer.of(0)])), 'DER signature with trailing data');
        assert(code(() => crypto.sign('shake256', data, ec.privateKey)) === 'ERR_OSSL_INVALID_DIGEST', 'ECDSA with SHAKE');
        assert(code(() => crypto.sign('sha256', data, { key: ec.privateKey, context: Buffer.alloc(1) })) === 'ERR_CRYPTO_OPERATION_FAILED', 'context');
        assert(code(() => crypto.createCipheriv('aes-128-gcm', Buffer.alloc(16), Buffer.alloc(129))) === 'ERR_CRYPTO_INVALID_IV', 'long GCM IV');
        assert(code(() => crypto.createDiffieHellman(Buffer.from([23]), 5).generateKeys()) === 'ERR_CRYPTO_OPERATION_FAILED', 'small DH prime');
        const rsa = crypto.generateKeyPairSync('rsa', { modulusLength: 1024 }), { sharedKey, ciphertext } = crypto.encapsulate(rsa.publicKey);
        assert(crypto.decapsulate(rsa.privateKey, ciphertext).equals(sharedKey) && ciphertext.length === 128, 'RSA KEM');
        assert(code(() => crypto.decapsulate(rsa.privateKey, Buffer.alloc(128))) === 'ERR_CRYPTO_OPERATION_FAILED', 'RSA KEM with zero');
        const secret = crypto.createSecretKey(Buffer.alloc(16, 1)), copy = structuredClone({ secret, key: ec.privateKey });
        assert(copy.secret.equals(secret) && copy.key.equals(ec.privateKey) && copy.key !== ec.privateKey, 'KeyObject clone');
        const aes = secret.toCryptoKey('AES-GCM', false, ['encrypt']);
        assert(aes instanceof CryptoKey && aes.algorithm.length === 128 && crypto.KeyObject.from(ec.publicKey.toCryptoKey({ name: 'ECDSA', namedCurve: 'P-256' }, true, ['verify'])).equals(ec.publicKey), 'toCryptoKey');
    "#,
  );
}

#[test]
fn piped_sources_wait_for_every_destination() {
  run(
    r#"
        const { Readable, Writable } = __omapp.stream;
        const assert = (condition, message) => { if (!condition) throw Error(message); };
        let produced = 0, release = null;
        const writes = { fast: 0, slow: 0 };
        const source = new Readable({ highWaterMark: 1, read() { this.push(produced < 20 ? Buffer.from([produced++]) : null); } });
        const fast = new Writable({ highWaterMark: 1, write(chunk, encoding, callback) { writes.fast++; setTimeout(callback, 1); } });
        const slow = new Writable({ highWaterMark: 1, write(chunk, encoding, callback) { writes.slow++; release = callback; } });
        source.pipe(fast);
        source.pipe(slow);
        await new Promise(resolve => setTimeout(resolve, 50));
        assert(produced <= 4 && writes.fast <= 3, `A fast destination resumed the source while a slow one waited: ${produced} ${writes.fast}`);
        for (let i = 0; i < 200 && writes.slow < 20; i++) { const next = release; release = null; next?.(); await new Promise(resolve => setTimeout(resolve, 2)); }
        assert(writes.slow === 20 && writes.fast === 20, `Every chunk reached both destinations: ${writes.slow} ${writes.fast}`);
    "#,
  );
}

#[cfg(unix)]
#[test]
fn child_process_streams_large_output_without_blocking_timers() {
  run(
    r#"
        const { spawn } = __omapp.child_process;
        const child = spawn('/bin/sh', ['-c', 'head -c 262144 /dev/zero; head -c 131072 /dev/zero >&2; sleep 0.05']);
        let out = 0, err = 0, ticks = 0;
        const timer = setInterval(() => ticks++, 1);
        child.stdout.on('data', data => out += data.length);
        child.stderr.on('data', data => err += data.length);
        const [code] = await __omapp.events.once(child, 'close');
        clearInterval(timer);
        if (code !== 0 || out !== 262144 || err !== 131072 || ticks === 0) throw Error('Output lost or runtime blocked');
    "#,
  );
}

#[cfg(unix)]
#[test]
fn child_process_context_cleanup_reaps_running_children() {
  let engine = JsContext::new(
    LightJs::load().unwrap(),
    Rc::new(RefCell::new(Host::default())),
    Role::Main,
  )
  .unwrap();
  let pid: libc::pid_t = engine
    .eval(
      "__omapp.child_process.spawn('/bin/sleep', ['30'], { stdio: 'ignore' }).pid",
      "child-cleanup",
    )
    .unwrap()
    .parse()
    .unwrap();
  drop(engine);
  assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
  assert_eq!(
    std::io::Error::last_os_error().raw_os_error(),
    Some(libc::ESRCH)
  );
}

#[cfg(unix)]
#[test]
fn files_transfer_bytes_and_text() {
  run(
    r#"
        const assert = (condition, message) => { if (!condition) throw Error(message); };
        const fs = __omapp.fs, all = Buffer.from(Array.from({ length: 256 }, (_, i) => i));
        const dir = fs.mkdtempSync('/tmp/omapp-files-'), file = dir + '/data';
        fs.writeFileSync(file, all);
        assert(fs.readFileSync(file).equals(all) && fs.readFileSync(file, 'hex') === all.toString('hex'), 'Binary file');
        await fs.promises.writeFile(file, new DataView(all.buffer, 1, 3));
        assert((await fs.promises.readFile(file)).join() === '1,2,3', 'DataView file');
        fs.writeFileSync(file, '﻿hé');
        assert(fs.readFileSync(file, 'utf8') === '﻿hé' && fs.readFileSync(file).toString() === '﻿hé', 'UTF-8 keeps BOM');
        const fd = fs.openSync(file, 'w+'), out = Buffer.alloc(9);
        assert(fs.writeSync(fd, 'héllo') === 6 && fs.writeSync(fd, all, 253, 3, 6) === 3, 'Descriptor writes');
        assert(fs.readSync(fd, out, 0, 9, 0) === 9 && out.subarray(0, 6).toString() === 'héllo' && out.subarray(6).join() === '253,254,255', 'Descriptor reads');
        fs.closeSync(fd);
        assert((await Promise.all(Array.from({ length: 300 }, () => fs.promises.stat(file)))).length === 300, 'Many async operations');
        try { await fs.promises.rmdir(dir); throw Error('Removed a full directory'); } catch (error) { assert(error.code === 'ENOTEMPTY', 'Error code ' + error.code); }
        fs.rmSync(dir, { recursive: true });
        const terminal = __omapp.pty.spawn('/bin/sh', ['-c', 'printf "🌊é🌊é"; printf "\\377"']);
        let text = ''; terminal.onData(data => text += data);
        await new Promise(resolve => terminal.onExit(resolve));
        for (let i = 0; i < 200 && !text.endsWith('�'); i++) await new Promise(resolve => setTimeout(resolve, 5));
        assert(text.includes('🌊é🌊é') && text.endsWith('�'), 'Terminal text');
    "#,
  );
}

#[cfg(unix)]
#[test]
fn native_events_wake_the_event_loop() {
  use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
  };
  let wakes = Arc::new(AtomicUsize::new(0));
  let counter = wakes.clone();
  omapp_runtime::engine::Waker::install(move || {
    counter.fetch_add(1, Ordering::SeqCst);
  });
  let engine = JsContext::new(
    LightJs::load().unwrap(),
    Rc::new(RefCell::new(Host::default())),
    Role::Main,
  )
  .unwrap();
  for start in [
    "__omapp.child_process.spawn('/bin/sh',['-c','sleep 0.05'],{stdio:'ignore'}).on('exit',()=>done=true)",
    "globalThis.out='';__omapp.child_process.spawn('/bin/sh',['-c','sleep 0.05; printf hi']).stdout.on('data',data=>done=(out+=data)==='hi')",
    "__omapp.fs.promises.stat('/').then(()=>done=true)",
    "__omapp.zlib.gzip('wake',()=>done=true)",
    "globalThis.out='';__omapp.pty.spawn('/bin/sh',['-c','sleep 0.05; printf hi']).onData(data=>done=(out+=data).includes('hi'))",
    "__omapp.pty.spawn('/bin/sh',['-c','sleep 0.05']).onExit(()=>done=true)",
  ] {
    engine
      .eval(&format!("globalThis.done=false;{start}"), "wake")
      .unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
      let seen = wakes.load(Ordering::SeqCst);
      engine.tick().unwrap();
      if engine.eval("done", "wake").unwrap() == "true" {
        break;
      }
      while wakes.load(Ordering::SeqCst) == seen {
        assert!(Instant::now() < deadline, "No wake for: {start}");
        std::thread::sleep(Duration::from_millis(1));
      }
    }
  }
}

#[cfg(unix)]
#[test]
fn closing_terminals_does_not_block_on_kill() {
  let engine = JsContext::new(
    LightJs::load().unwrap(),
    Rc::new(RefCell::new(Host::default())),
    Role::Main,
  )
  .unwrap();
  let pid: libc::pid_t = engine
    .eval(
      "__omapp.pty.spawn('/bin/sh',['-c','trap \"\" HUP; exec sleep 30']).pid",
      "pty-close",
    )
    .unwrap()
    .parse()
    .unwrap();
  std::thread::sleep(Duration::from_millis(50));
  let start = Instant::now();
  drop(engine);
  assert!(
    start.elapsed() < Duration::from_millis(150),
    "Closing a terminal blocked for {:?}",
    start.elapsed()
  );
  let deadline = Instant::now() + Duration::from_secs(60);
  while unsafe { libc::kill(pid, 0) } == 0 {
    assert!(Instant::now() < deadline, "Terminal child was not killed");
    std::thread::sleep(Duration::from_millis(10));
  }
}

#[cfg(unix)]
#[test]
fn terminals_start_in_the_current_directory_with_the_current_environment() {
  // The test must not change the directory of the process: other tests run in it at the same time. Cargo
  // runs tests in the crate folder, which is not the home folder that a terminal used to start in.
  run(
    r#"
        process.env.OMAPP_PTY_TEST = 'set later';
        const terminal = __omapp.pty.spawn('/bin/sh', ['-c', 'pwd; echo "[$OMAPP_PTY_TEST]"']);
        let output = '';
        await new Promise(resolve => terminal.onData(data => { output += data; if (output.includes(']')) resolve(); }));
        if (!output.includes(process.cwd() + '\r\n[set later]')) throw Error('Terminal started with ' + JSON.stringify(output));
    "#,
  );
}

#[test]
fn v8_serialization_matches_node() {
  run(
    r#"
        const { v8, assert } = __omapp;
        const shared = { a: 1 }, error = new TypeError('bad', { cause: 7 }); error.stack = 'S';
        const value = { text: 'é', wide: '✓', list: [1, , -2, 1.5], map: new Map([[shared, new Set([1n, -(2n ** 70n)])]]), shared, date: new Date(5), re: /a/gi, buffer: Buffer.from('hi'), floats: new Float32Array([1]), raw: new Uint8Array([1, 2]).buffer, none: undefined, nil: null, error, neg: -0, boxed: [Object('s'), Object(1), Object(true), Object(2n)] };
        // The bytes of Node.js 24.
        const bytes = Buffer.from('/w9vIgR0ZXh0IgHpIgR3aWRlYwITJyIEbGlzdGEESQBJAkkESQNJBk4AAAAAAAD4P0ADBCIDbWFwO28iAWFJAnsBJ1oQAQAAAAAAAABaIQAAAAAAAAAAQAAAAAAAAAAsAjoCIgZzaGFyZWReAyIEZGF0ZUQAAAAAAAAUQCICcmVSIgFhAyIGYnVmZmVyXAoCaGkiBmZsb2F0c1wHBAAAgD8iA3Jhd0ICAQIiBG5vbmVfIgNuaWwwIgVlcnJvcnJUbSIDYmFkcyIBU2NJDi4iA25lZ04AAAAAAAAAgCIFYm94ZWRBBHMiAXNuAAAAAAAA8D95ehACAAAAAAAAACQABHsP', 'base64');
        assert.strictEqual(v8.serialize(value).toString('base64'), bytes.toString('base64'));
        const copy = v8.deserialize(bytes);
        assert.deepStrictEqual(copy, value);
        assert.ok([...copy.map.keys()][0] === copy.shared && !(1 in copy.list) && copy.error instanceof TypeError && copy.error.stack === 'S' && Object.is(copy.neg, -0) && Buffer.isBuffer(copy.buffer));
        const sparse = []; sparse[9] = 1; sparse.x = 2;
        assert.strictEqual(v8.serialize(sparse).toString('base64'), '/w9hCkkSSQIiAXhJBEACCg==');
        assert.deepStrictEqual(v8.deserialize(v8.serialize(sparse)), sparse);
        const loop = {}; loop.self = loop; const looped = v8.deserialize(v8.serialize(loop)); assert.ok(looped.self === looped);
        assert.throws(() => v8.serialize({ fn() {} }), { name: 'DataCloneError' });
        assert.throws(() => v8.deserialize(bytes.subarray(0, 40)), /Unable to deserialize/);
    "#,
  );
}

#[cfg(unix)]
#[test]
fn terminals_follow_node_pty() {
  run(
    r#"
        const { pty, assert } = __omapp, exited = terminal => new Promise(resolve => terminal.onExit(resolve));
        const until = async test => { while (!test()) await new Promise(resolve => setTimeout(resolve, 5)); };
        const shell = pty.spawn('/bin/sh', [], { name: 'xterm-test', cols: 90, rows: 20, env: { PATH: process.env.PATH, PS1: '$ ', SKIP: undefined } });
        let text = ''; const reader = shell.onData(data => text += data);
        assert.match(shell.ptsName, /^\/dev\//); assert.ok(shell.fd > 2);
        shell.write('echo "<$TERM $PWD>"\n'); await until(() => text.includes(`<xterm-test ${process.cwd()}>`));
        assert.strictEqual(shell.getForegroundProcessGroup(), shell.pid);
        assert.match(shell.process, /sh$/);
        shell.write(Buffer.from('sleep 30\n')); await until(() => /sleep$/.test(shell.process));
        assert.notStrictEqual(shell.getForegroundProcessGroup(), shell.pid);
        shell.write('\x03'); await until(() => /sh$/.test(shell.process));
        shell.resize(70, 30, { width: 700, height: 600 }); assert.strictEqual(shell.cols, 70);
        text = ''; shell.write('stty size\n'); await until(() => text.includes('30 70'));
        assert.throws(() => shell.resize(0, 5), /positive cols and rows/);
        shell.pause(); text = ''; shell.write('echo pau""sed\n'); await new Promise(resolve => setTimeout(resolve, 100)); assert.strictEqual(text, '');
        shell.resume(); await until(() => text.includes('paused'));
        reader.dispose(); const order = []; shell.on('close', () => order.push('close')); shell.on('exit', () => order.push('exit'));
        shell.write('exit 3\n'); assert.deepStrictEqual(await exited(shell), { exitCode: 3, signal: 0 });
        assert.deepStrictEqual([shell.fd, shell.getForegroundProcessGroup(), shell.process, order.join()], [-1, null, '/bin/sh', 'close,exit']);
        shell.write('late'); shell.resize(10, 10); shell.kill(); assert.strictEqual(shell.cols, 70);

        const killed = pty.spawn('/bin/sh', ['-c', 'exec sleep 30']); killed.kill('SIGTERM');
        assert.deepStrictEqual(await exited(killed), { exitCode: 0, signal: 15 });
        const destroyed = pty.spawn('/bin/sh', ['-c', 'while :; do echo x; done']); destroyed.pause(); destroyed.destroy();
        assert.strictEqual((await exited(destroyed)).signal, 1);
        const raw = pty.spawn('/bin/sh', ['-c', 'printf "\\377\\001"'], { encoding: null }), chunks = []; raw.onData(data => chunks.push(data)); await exited(raw);
        assert.ok(Buffer.concat(chunks).equals(Buffer.from([255, 1])));
        const flow = pty.spawn('/bin/cat', [], { handleFlowControl: true }); let echoed = ''; flow.onData(data => echoed += data);
        flow.write('\x13'); flow.write('held\n'); await new Promise(resolve => setTimeout(resolve, 100)); assert.strictEqual(echoed, '');
        flow.write('\x11'); await until(() => echoed.includes('held')); flow.kill('SIGKILL'); await exited(flow);
    "#,
  );
}

#[cfg(unix)]
#[test]
fn child_output_applies_backpressure() {
  run(
    r#"
        const { spawn, spawnSync } = __omapp.child_process;
        const child = spawn('/bin/sh', ['-c', 'head -c 4194304 /dev/zero']);
        await new Promise(resolve => setTimeout(resolve, 200));
        const buffered = child.stdout.readableLength;
        let total = 0;
        child.stdout.on('data', data => total += data.length);
        await __omapp.events.once(child, 'close');
        if (buffered > 524288 || total !== 4194304) throw Error(`Buffered ${buffered} bytes, received ${total}`);
        const result = spawnSync('/bin/sh', ['-c', 'head -c 2097152 /dev/zero'], { maxBuffer: Infinity });
        if (result.error || result.stdout.length !== 2097152) throw Error('maxBuffer: Infinity');
    "#,
  );
}

#[cfg(unix)]
#[test]
fn child_close_waits_for_paused_output() {
  run(
    r#"
        const child = __omapp.child_process.spawn('/bin/sh', ['-c', 'head -c 1048576 /dev/zero']);
        let total = 0, atClose = -1;
        child.on('close', () => atClose = total);
        for await (const chunk of child.stdout) { total += chunk.length; await new Promise(resolve => setTimeout(resolve, 5)); }
        if (atClose === -1) await __omapp.events.once(child, 'close');
        if (atClose !== 1048576) throw Error(`Closed after ${atClose} of ${total} bytes`);
    "#,
  );
}

#[cfg(unix)]
#[test]
fn destroyed_child_output_closes_the_pipe() {
  run(
    r#"
        const { spawn } = __omapp.child_process;
        const child = spawn('yes'), closed = __omapp.events.once(child, 'close');
        for await (const chunk of child.stdout) break;
        const [code, signal] = await closed;
        if (code !== null || signal !== 'SIGPIPE' || !child.stdout.destroyed) throw Error(`Closed with ${code} ${signal}`);
        const paused = spawn('/bin/sh', ['-c', 'exec head -c 1048576 /dev/zero']);
        await new Promise(resolve => setTimeout(resolve, 100));
        paused.stdout.destroy();
        const [status, killed] = await __omapp.events.once(paused, 'close');
        if (status !== null || killed !== 'SIGPIPE') throw Error(`Paused output closed with ${status} ${killed}`);
    "#,
  );
}

#[test]
fn synchronous_children_honor_stdio_modes() {
  run(
    r#"for(const stdio of ['ignore','inherit',['ignore','ignore','ignore']]){const result=__omapp.child_process.spawnSync(...process.platform==='win32'?['cmd.exe',['/c','exit 0']]:['/bin/sh',['-c','exit 0']],{stdio});if(result.status!==0||result.stdout!==null||result.stderr!==null)throw Error('sync stdio')}"#,
  );
}

#[cfg(unix)]
#[test]
fn extra_pipes_and_failed_spawns_keep_node_behavior() {
  run(
    r#"
        const { spawn, spawnSync } = __omapp.child_process;
        const result = spawnSync('/bin/sh', ['-c', 'echo out; echo err >&2; echo extra >&3'], { stdio: ['pipe', 'pipe', 'pipe', 'pipe'] });
        if (String(result.stdout) !== 'out\n' || String(result.stderr) !== 'err\n') throw Error(`Extra pipe output leaked: ${result.stdout} ${result.stderr}`);
        const missing = spawn('/omapp-missing-command', [], { detached: true });
        const failed = __omapp.events.once(missing, 'error');
        if (missing.unref() !== missing || missing.ref() !== missing) throw Error('ref and unref return the child');
        const [error] = await failed;
        if (error.code !== 'ENOENT') throw Error(`Spawn failed with ${error.code}`);
    "#,
  );
}

#[cfg(unix)]
#[test]
fn child_process_options_stdio_and_sync_errors() {
  run(
    r#"
        const { spawn, spawnSync, execFile } = __omapp.child_process, { Writable } = __omapp.stream, { once } = __omapp.events;
        const assert = (condition, message) => { if (!condition) throw Error(message); };
        const missing = spawnSync('omapp-missing-command', ['a']);
        assert(missing.status === null && missing.pid === 0 && missing.output === null && missing.error.code === 'ENOENT' && missing.error.syscall === 'spawnSync omapp-missing-command' && missing.error.message === 'spawnSync omapp-missing-command ENOENT' && missing.error.path === 'omapp-missing-command', 'spawnSync ENOENT');
        const slow = spawnSync('/bin/sleep', ['5'], { timeout: 30 });
        assert(slow.status === null && slow.signal === 'SIGTERM' && slow.error.code === 'ETIMEDOUT' && slow.error.errno < 0, 'spawnSync timeout uses SIGTERM');
        assert(spawnSync('/bin/sleep', ['5'], { timeout: 30, killSignal: 'SIGKILL' }).signal === 'SIGKILL', 'spawnSync killSignal');
        assert(spawnSync('/bin/sh', ['-c', 'printf "$0"'], { argv0: 'custom0', encoding: 'utf8', maxBuffer: 100, buffer: true, foo: 1 }).stdout === 'custom0', 'argv0 and unknown options');
        for (const [stdio, kinds] of [[[0, 'pipe', 2], 'null,R,null'], [['ignore', 'pipe', process.stderr], 'null,R,null'], ['overlapped', 'W,R,R'], [[null, undefined, 'pipe'], 'W,R,R'], [['pipe', process.stdout, 'ignore'], 'W,null,null']]) {
            const child = spawn('/bin/sh', ['-c', 'true'], { stdio, maxBuffer: 1, buffer: true });
            assert(child.stdio.map(item => item === null ? 'null' : item instanceof Writable ? 'W' : 'R').join() === kinds, 'stdio ' + JSON.stringify(stdio));
            await once(child, 'close');
        }
        const ipc = spawn('/bin/sh', ['-c', 'printf \'{"a":[1]}\\n{"cmd":"NODE_X"}\\n\' >&$NODE_CHANNEL_FD; read line <&$NODE_CHANNEL_FD; printf "[%s,\\"%s\\"]\\n" "$line" "$NODE_CHANNEL_SERIALIZATION_MODE" >&$NODE_CHANNEL_FD'], { stdio: ['pipe', 'pipe', 'pipe', 'ipc'] }), got = [];
        ipc.on('message', message => got.push(message)).send({ b: 'π' });
        await once(ipc, 'close');
        const started = Date.now(), held = spawn('/bin/sh', ['-c', 'sleep 2 & exit 0'], { stdio: ['ignore', 'ignore', 'ignore', 'ipc'] });
        await once(held, 'exit');
        assert(Date.now() - started < 1500 && held.connected, 'Exit does not wait for a held channel');
        held.disconnect();
        assert(JSON.stringify(got) === '[{"a":[1]},[{"b":"π"},"json"]]', 'IPC in spawn ' + JSON.stringify(got));
        const cat = spawn('/bin/cat'), order = [];
        let echoed = '';
        cat.stdout.on('data', data => { echoed += data; });
        cat.stdout.on('close', () => order.push('stdout-close'));
        cat.stdin.on('finish', () => order.push('finish'));
        cat.stdin.on('close', () => order.push('stdin-close'));
        assert(cat.stdin instanceof Writable, 'stdin is Writable');
        cat.stdin.write('a', () => order.push('write'));
        cat.stdin.end('b', () => order.push('end'));
        await once(cat, 'close');
        assert(echoed === 'ab' && order[0] === 'write' && order.includes('end') && order.includes('finish') && order.filter(item => item === 'stdout-close').length === 1 && order.at(-1) === 'stdout-close', 'stdin callbacks and one stdout close: ' + order);
        const failed = spawn('omapp-missing-command', ['x']);
        const error = await once(failed, 'close').then(() => null, error => error);
        assert(error.message === 'spawn omapp-missing-command ENOENT' && error.syscall === 'spawn omapp-missing-command', 'spawn error message');
        const sleeper = spawn('/bin/sleep', ['5']);
        sleeper.kill(9);
        assert((await once(sleeper, 'exit'))[1] === 'SIGKILL', 'numeric signal');
        const [limit, output] = await new Promise(resolve => execFile('/bin/sh', ['-c', 'printf 12345678'], { maxBuffer: 2 }, (error, stdout) => resolve([error, stdout])));
        assert(limit.code === 'ERR_CHILD_PROCESS_STDIO_MAXBUFFER' && limit.message === 'stdout maxBuffer length exceeded' && output === '12', 'maxBuffer truncates');
    "#,
  );
}

#[test]
fn preloads_cannot_change_the_process_cwd() {
  run(
    r#"
        try { process.chdir('/'); } catch (error) { if (error.code === 'ERR_WORKER_UNSUPPORTED_OPERATION') return; throw error; }
        throw Error('chdir worked in a preload');
    "#,
  );
}

#[cfg(unix)]
#[test]
fn detached_children_get_signals_alone_and_are_reaped() {
  run(
    r#"
        const { spawn } = __omapp.child_process, { once } = __omapp.events;
        const child = spawn('/bin/sh', ['-c', 'sleep 30 & echo $!; wait'], { detached: true, stdio: ['ignore', 'pipe', 'ignore'] });
        const [line] = await once(child.stdout, 'data');
        const grandchild = Number(String(line).trim());
        child.kill();
        await once(child, 'exit');
        let alive = true;
        try { process.kill(grandchild, 0); } catch { alive = false; }
        process.kill(grandchild, 'SIGKILL');
        if (!alive) throw Error('kill() signaled the whole process group');
    "#,
  );
  let engine = JsContext::new(
    LightJs::load().unwrap(),
    Rc::new(RefCell::new(Host::default())),
    Role::Main,
  )
  .unwrap();
  let pid: libc::pid_t = engine
        .eval(
            "const child = __omapp.child_process.spawn('/bin/sleep', ['0.05'], { stdio: 'ignore', detached: true }); child.unref(); child.pid",
            "detached-reap",
        )
        .unwrap()
        .parse()
        .unwrap();
  drop(engine);
  let deadline = Instant::now() + Duration::from_secs(60);
  while unsafe { libc::kill(pid, 0) } == 0 {
    assert!(Instant::now() < deadline, "Detached child stayed a zombie");
    std::thread::sleep(Duration::from_millis(5));
  }
}

#[cfg(unix)]
#[test]
fn descriptors_and_streams_reach_any_stdio_index() {
  run(
    r#"
        const { spawn, spawnSync } = __omapp.child_process, { once } = __omapp.events, fs = __omapp.fs;
        const dir = fs.mkdtempSync(__omapp.os.tmpdir() + '/omapp-stdio-'), file = dir + '/out.txt', fd = fs.openSync(file, 'w');
        const result = spawnSync('/bin/sh', ['-c', 'echo three >&3; echo one'], { stdio: ['ignore', fd, 'inherit', fd] });
        if (result.status !== 0 || fs.readFileSync(file, 'utf8') !== 'three\none\n') throw Error('fd at 1 and 3: ' + fs.readFileSync(file, 'utf8'));
        const stream = fs.createWriteStream(dir + '/stream.txt');
        await once(stream, 'open');
        const child = spawn('/bin/sh', ['-c', 'echo four >&4'], { stdio: ['ignore', 'ignore', 'ignore', 'ignore', stream] });
        await once(child, 'close');
        if (fs.readFileSync(dir + '/stream.txt', 'utf8') !== 'four\n' || child.stdio.length !== 5 || child.stdio[4] !== null) throw Error('stream at 4');
        const [error] = await once(spawn('/bin/true', [], { stdio: ['ignore', 'ignore', 'ignore', 999] }), 'error');
        if (error.code !== 'EBADF') throw Error('bad descriptor: ' + error.code);
        fs.closeSync(fd); stream.destroy(); fs.rmSync(dir, { recursive: true });
    "#,
  );
}

#[cfg(unix)]
#[test]
fn inherit_above_2_gives_the_same_descriptor() {
  let path = std::env::temp_dir().join(format!("omapp-inherit-{}.txt", std::process::id()));
  let name = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
  let fd = unsafe {
    libc::open(
      name.as_ptr(),
      libc::O_WRONLY | libc::O_CREAT | libc::O_TRUNC,
      0o600,
    )
  };
  assert!(fd > 2);
  run(&format!(
    "const stdio = Array({fd}).fill('ignore').concat('inherit'), child = __omapp.child_process.spawn('/bin/sh', ['-c', 'echo inherited >/dev/fd/{fd}'], {{ stdio }}); await __omapp.events.once(child, 'close');"
  ));
  unsafe { libc::close(fd) };
  assert_eq!(std::fs::read_to_string(&path).unwrap(), "inherited\n");
  std::fs::remove_file(path).unwrap();
}

#[cfg(unix)]
#[test]
fn detached_children_lead_a_new_session() {
  let engine = JsContext::new(
    LightJs::load().unwrap(),
    Rc::new(RefCell::new(Host::default())),
    Role::Main,
  )
  .unwrap();
  let pid: libc::pid_t = engine
    .eval(
      "globalThis.detached = __omapp.child_process.spawn('/bin/sleep', ['5'], { stdio: 'ignore', detached: true }); detached.pid",
      "session",
    )
    .unwrap()
    .parse()
    .unwrap();
  let deadline = Instant::now() + Duration::from_secs(10);
  while unsafe { libc::getsid(pid) } != pid {
    assert!(
      Instant::now() < deadline,
      "The detached child is not a session leader"
    );
    std::thread::sleep(Duration::from_millis(5));
  }
  engine.eval("detached.kill('SIGKILL')", "kill").unwrap();
}

// A failure kills the process by SIGPIPE, so the test runs in a child.
#[cfg(unix)]
#[test]
fn removed_signal_listener_keeps_sigpipe_ignored() {
  if std::env::var_os("OMAPP_SIGPIPE_TEST").is_none() {
    let status = std::process::Command::new(std::env::current_exe().unwrap())
      .args([
        "--exact",
        std::thread::current().name().unwrap(),
        "--test-threads=1",
      ])
      .env("OMAPP_SIGPIPE_TEST", "1")
      .stdout(std::process::Stdio::null())
      .status()
      .unwrap();
    assert!(status.success(), "Child test ended with {status}");
    return;
  }
  extern "C" fn handler(_: libc::c_int, _: *mut libc::siginfo_t, _: *mut libc::c_void) {}
  let read = || unsafe {
    let mut action: libc::sigaction = std::mem::zeroed();
    libc::sigaction(libc::SIGUSR2, std::ptr::null(), &mut action);
    (action.sa_sigaction, action.sa_flags)
  };
  let before = unsafe {
    let mut action: libc::sigaction = std::mem::zeroed();
    action.sa_sigaction = handler as *const () as libc::sighandler_t;
    action.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
    libc::sigaction(libc::SIGUSR2, &action, std::ptr::null_mut());
    read()
  };
  let engine = JsContext::new(
    LightJs::load().unwrap(),
    Rc::new(RefCell::new(Host::default())),
    Role::Main,
  )
  .unwrap();
  engine
    .eval(
      r#"globalThis.testResult = 'pending'; (async () => {
        const { once } = __omapp.events;
        const listener = () => {};
        process.on('SIGPIPE', listener).off('SIGPIPE', listener);
        process.on('SIGUSR2', listener).off('SIGUSR2', listener);
        const child = __omapp.child_process.spawn('/bin/sh', ['-c', 'exec 0<&-; sleep 1']);
        await new Promise(resolve => setTimeout(resolve, 200));
        child.stdin.write('x'.repeat(65536));
        const [error] = await once(child.stdin, 'error');
        if (error.code !== 'EPIPE') throw error;
    })().then(() => testResult = 'ok', error => testResult = error.stack || String(error));"#,
      "sigpipe",
    )
    .unwrap();
  let deadline = Instant::now() + Duration::from_secs(60);
  loop {
    engine.tick().unwrap();
    let result = engine.eval("testResult", "sigpipe-result").unwrap();
    if result != "pending" {
      assert_eq!(result, "ok");
      break;
    }
    assert!(Instant::now() < deadline, "SIGPIPE test timed out");
    std::thread::sleep(Duration::from_millis(1));
  }
  assert_eq!(read(), before, "SIGUSR2 handler and flags");
}

#[cfg(windows)]
#[test]
fn windows_children_get_output_input_exit_codes_and_cmd_quoting() {
  run(
    r#"
        const { spawn, spawnSync, exec, execSync } = __omapp.child_process, { once } = __omapp.events;
        const assert = (condition, message) => { if (!condition) throw Error(message); };
        const child = spawn('cmd.exe', ['/d', '/s', '/c', '"echo output& echo error>&2& exit 7"'], { windowsVerbatimArguments: true });
        let out = '', err = '';
        child.stdout.on('data', data => { out += data; });
        child.stderr.on('data', data => { err += data; });
        const [code, signal] = await once(child, 'close');
        assert(code === 7 && signal === null && out === 'output\r\n' && err === 'error\r\n', 'Output and exit code: ' + JSON.stringify([code, out, err]));
        const echo = spawn('findstr', ['^']);
        let echoed = '';
        echo.stdout.on('data', data => { echoed += data; });
        echo.stdin.end('hello');
        assert((await once(echo, 'close'))[0] === 0 && echoed === 'hello\r\n', 'Stdin: ' + JSON.stringify(echoed));
        const text = await new Promise((resolve, reject) => exec('echo "a b" & echo %OS%', (error, stdout) => error ? reject(error) : resolve(stdout)));
        assert(text === '"a b" \r\nWindows_NT\r\n', 'exec quoting: ' + JSON.stringify(text));
        assert(String(execSync('echo "C:\\Program Files"')) === '"C:\\Program Files"\r\n', 'execSync quoting');
        const shell = spawnSync('echo', ['"x y"'], { shell: true, encoding: 'utf8' });
        assert(shell.stdout === '"x y"\r\n', 'shell: true quoting: ' + JSON.stringify(shell.stdout));
        const failed = await new Promise(resolve => exec('exit 3', error => resolve(error)));
        assert(failed?.code === 3, 'exec exit code');
        assert(/cmd\.exe/i.test(spawnSync('where', ['cmd'], { encoding: 'utf8', windowsHide: true }).stdout), 'where finds cmd');
        const missing = spawn('omapp-missing-command');
        const error = await once(missing, 'close').then(() => null, error => error);
        assert(error?.code === 'ENOENT', 'Spawn error');
        const sleeper = spawn('ping', ['-n', '30', '127.0.0.1'], { stdio: 'ignore' });
        await once(sleeper, 'spawn');
        assert(sleeper.kill() && sleeper.killed, 'Kill');
        const killed = await once(sleeper, 'close');
        assert(killed[0] === null && killed[1] === 'SIGTERM', 'Kill signal: ' + killed);
    "#,
  );
}

#[cfg(windows)]
#[test]
fn windows_file_handles_reach_stdio_and_process_kill_checks_processes() {
  run(
    r#"
        const { spawn, spawnSync } = __omapp.child_process, { once } = __omapp.events, fs = __omapp.fs, path = __omapp.path;
        const assert = (condition, message) => { if (!condition) throw Error(message); };
        const dir = fs.mkdtempSync(path.join(__omapp.os.tmpdir(), 'omapp-stdio-')), file = path.join(dir, 'out.txt'), fd = fs.openSync(file, 'w');
        const result = spawnSync('cmd.exe', ['/d', '/c', 'echo one'], { stdio: ['ignore', fd, 'inherit'] });
        fs.closeSync(fd);
        assert(result.status === 0 && fs.readFileSync(file, 'utf8') === 'one\r\n', 'fd at 1: ' + fs.readFileSync(file, 'utf8'));
        fs.rmSync(dir, { recursive: true });
        const child = spawn('ping', ['-n', '30', '127.0.0.1'], { detached: true, stdio: 'ignore' });
        await once(child, 'spawn');
        assert(process.kill(child.pid, 0) === true, 'Signal 0 finds the child');
        process.kill(child.pid, 'SIGKILL');
        await once(child, 'exit');
        let code;
        try { process.kill(child.pid, 0); } catch (error) { code = error.code; }
        assert(code === 'ESRCH', 'Signal 0 after the exit: ' + code);
    "#,
  );
}

#[cfg(windows)]
#[test]
fn net_servers_and_clients_use_named_pipes() {
  run(
    r#"
        const net = __omapp.module.createRequire()('net'), { once } = __omapp.events, path = '\\\\.\\pipe\\omapp-test-' + Date.now();
        const server = net.createServer(socket => socket.pipe(socket));
        await new Promise((resolve, reject) => { server.on('error', reject); server.listen(path, resolve); });
        const [inUse] = await once(net.createServer().listen(path), 'error');
        if (inUse.code !== 'EADDRINUSE') throw Error('A second server: ' + inUse.code);
        for (const text of ['one', 'two']) {
          const client = net.connect(path);
          client.setEncoding('utf8');
          await once(client, 'connect');
          client.write(text);
          const [value] = await once(client, 'data');
          client.destroy();
          if (value !== text) throw Error('Echo: ' + value);
        }
        await new Promise(resolve => server.close(resolve));
        const [missing] = await once(net.connect(path), 'error');
        if (missing.code !== 'ENOENT') throw Error('A closed pipe: ' + missing.code);
    "#,
  );
}

#[cfg(windows)]
#[test]
fn windows_detached_children_outlive_their_context() {
  use windows::Win32::{Foundation::*, System::Threading::*};
  let engine = JsContext::new(
    LightJs::load().unwrap(),
    Rc::new(RefCell::new(Host::default())),
    Role::Main,
  )
  .unwrap();
  let pids: Vec<u32> = engine
    .eval(
      "[{ detached: true }, {}].map(options => { const child = __omapp.child_process.spawn('ping', ['-n', '30', '127.0.0.1'], { ...options, stdio: 'ignore' }); child.unref(); return child.pid; }).join()",
      "detached",
    )
    .unwrap()
    .split(',')
    .map(|pid| pid.parse().unwrap())
    .collect();
  drop(engine);
  let running = |pid: u32| unsafe {
    let Ok(process) = OpenProcess(
      PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
      false,
      pid,
    ) else {
      return false;
    };
    let mut status = 0;
    GetExitCodeProcess(process, &mut status).unwrap();
    let running = status == STILL_ACTIVE.0 as u32;
    let _ = TerminateProcess(process, 1);
    let _ = CloseHandle(process);
    running
  };
  assert!(
    running(pids[0]),
    "The detached child ended with its context"
  );
  assert!(!running(pids[1]), "The attached child outlived its context");
}

#[cfg(windows)]
#[test]
fn windows_files_links_errors_and_os_values_match_node() {
  run(
    r#"
        const fs = __omapp.fs, path = __omapp.path, os = __omapp.os;
        const assert = (condition, message) => { if (!condition) throw Error(message); };
        const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'omapp-fs-')), file = path.join(dir, 'f');
        fs.writeFileSync(file, 'x');
        fs.chmodSync(file, 0o444);
        assert((fs.statSync(file).mode & 0o777) === 0o444, 'chmod sets read-only');
        let code;
        try { fs.accessSync(file, fs.constants.W_OK); } catch (error) { code = error.code; }
        assert(code === 'EPERM', 'W_OK on a read-only file: ' + code);
        fs.chmodSync(file, '666');
        fs.accessSync(file, fs.constants.W_OK);
        const stats = fs.statSync(file);
        assert(stats.dev > 0 && stats.ino > 0 && stats.nlink === 1, 'stat IDs');
        fs.linkSync(file, path.join(dir, 'h'));
        const fd = fs.openSync(file, 'r');
        assert(fs.statSync(file).nlink === 2 && fs.lstatSync(path.join(dir, 'h')).ino === stats.ino && fs.fstatSync(fd).ino === stats.ino, 'Hard links');
        fs.closeSync(fd);
        fs.mkdirSync(path.join(dir, 'd'));
        fs.writeFileSync(path.join(dir, 'd', 'inner'), 'y');
        fs.symlinkSync('d', path.join(dir, 'j'), 'junction');
        assert(fs.readlinkSync(path.join(dir, 'j')) === path.join(dir, 'd'), 'Junction target: ' + fs.readlinkSync(path.join(dir, 'j')));
        assert(fs.lstatSync(path.join(dir, 'j')).isSymbolicLink() && fs.readFileSync(path.join(dir, 'j', 'inner'), 'utf8') === 'y', 'Junction');
        try { fs.symlinkSync('d', path.join(dir, 's')); assert(fs.statSync(path.join(dir, 's')).isDirectory(), 'A link to a folder'); }
        catch (error) { assert(error.code === 'EPERM', 'symlink without the privilege: ' + error.code); }
        code = undefined;
        try { fs.rmdirSync(path.join(dir, 'd')); } catch (error) { code = error.code; }
        assert(code === 'ENOTEMPTY', 'rmdir of a full folder: ' + code);
        const space = fs.statfsSync(dir);
        assert(space.bsize > 0 && space.blocks > 0 && space.bavail <= space.blocks, 'statfs');
        fs.rmSync(dir, { recursive: true });
        assert(/^Windows /.test(os.version()) && process.ppid > 0, 'os.version and ppid: ' + os.version());
        assert(Object.values(os.networkInterfaces()).flat().some(entry => entry.internal && entry.address === '127.0.0.1' && entry.cidr === '127.0.0.1/8'), 'Loopback interface');
        os.setPriority(10);
        assert(os.getPriority() === 10 && os.getPriority(process.pid) === 10, 'Priority');
        os.setPriority(0);
        const usage = process.resourceUsage();
        assert(usage.maxRSS > 0 && usage.majorPageFault > 0, 'resourceUsage');
    "#,
  );
}

#[cfg(unix)]
#[test]
fn synchronous_timeout_sends_a_numeric_kill_signal() {
  run(
    r#"
        const start = Date.now();
        const result = __omapp.child_process.spawnSync('/bin/sh', ['-c', 'trap "" TERM; sleep 5'], { timeout: 100, killSignal: 9 });
        if (result.signal !== 'SIGKILL' || Date.now() - start > 3000) throw Error(`Ended by ${result.signal} after ${Date.now() - start} ms`);
    "#,
  );
}

#[test]
fn crypto_exports_its_classes_cipher_info_and_sha512_256() {
  run(
    r#"
        const crypto = __omapp.crypto, { assert } = __omapp;
        assert.ok(crypto.createHash('sha256') instanceof crypto.Hash && crypto.createHmac('sha256', 'k') instanceof crypto.Hmac);
        assert.ok(crypto.createCipheriv('aes-128-cbc', Buffer.alloc(16), Buffer.alloc(16)) instanceof crypto.Cipheriv && crypto.createDecipheriv('aes-128-cbc', Buffer.alloc(16), Buffer.alloc(16)) instanceof crypto.Decipheriv);
        assert.strictEqual(new crypto.Hash('sha256', {}).update('a').digest('hex'), crypto.createHash('sha256').update('a').digest('hex'));
        assert.strictEqual(crypto.createHash('SHA512-256').update('abc').digest('hex'), '53048e2681941ef99b2e29b76b4c7dabe4c2d0c634fc6d46e0e2f13107e7af23');
        assert.strictEqual(crypto.createHmac('sha512-256', 'k'.repeat(200)).update('abc').digest('hex'), '596de2281574bd096389c38b3fa876b5e7ab7529fb4d30f84a14a3052fa362f9');
        assert.strictEqual(crypto.pbkdf2Sync('p', 's', 2, 40, 'sha512-256').toString('hex'), 'e00539fd760940064d6c0253214338a2232fc778b4e7d875d0014bff48edf19cdbd3b13985a46805');
        assert.ok(crypto.getHashes().includes('sha512-256'));
        assert.deepStrictEqual([crypto.getCipherInfo('aes-256-gcm'), crypto.getCipherInfo('aes192'), crypto.getCipherInfo(904), crypto.getCipherInfo('chacha20-poly1305'), crypto.getCipherInfo('nope'), crypto.getCipherInfo('aes-256-cbc', { keyLength: 16 })], [
          { mode: 'gcm', name: 'id-aes256-gcm', nid: 901, keyLength: 32, blockSize: 1, ivLength: 12 }, { mode: 'cbc', name: 'aes-192-cbc', nid: 423, keyLength: 24, blockSize: 16, ivLength: 16 },
          { mode: 'ctr', name: 'aes-128-ctr', nid: 904, keyLength: 16, blockSize: 1, ivLength: 16 }, { mode: 'stream', name: 'chacha20-poly1305', nid: 1018, keyLength: 32, ivLength: 12 }, undefined, undefined]);
        assert.throws(() => crypto.getCipherInfo({}), { code: 'ERR_INVALID_ARG_TYPE' });
    "#,
  );
}

#[cfg(unix)]
#[test]
fn exec_file_ends_while_a_grandchild_holds_the_output() {
  run(
    r#"
        const { assert, child_process } = __omapp;
        // The grandchild keeps the pipes open until the reader closes them, or for 20 seconds.
        const command = '(i=0; while [ "$i" -lt 20 ]; do sleep 1; echo . || exit; i=$((i+1)); done) & echo 1234567890; wait';
        const exec = (options, started) => new Promise(resolve => {
          const at = performance.now();
          const child = child_process.execFile('/bin/sh', ['-c', command], options, error => {
            resolve([error, performance.now() - at]);
          });
          started?.(child);
        });
        const [timeout, first] = await exec({ timeout: 300 });
        assert.deepStrictEqual([timeout.killed, timeout.signal, timeout.code], [true, 'SIGTERM', null]);
        assert.ok(first < 10000, `timeout: ${first}`);
        const [size, second] = await exec({ maxBuffer: 9 });
        assert.strictEqual(size.code, 'ERR_CHILD_PROCESS_STDIO_MAXBUFFER');
        assert.ok(second < 10000, `maxBuffer: ${second}`);
        const controller = new AbortController();
        const [aborted, third] = await exec({ signal: controller.signal }, child => child.stdout.once('data', () => setTimeout(() => controller.abort(), 0)));
        assert.deepStrictEqual([aborted.name, aborted.code], ['AbortError', 'ABORT_ERR']);
        assert.ok(third < 10000, `abort: ${third}`);
        const [missing] = await new Promise(resolve => child_process.execFile('/missing/program', (...args) => resolve(args)));
        assert.strictEqual(missing.code, 'ENOENT');
    "#,
  );
}
