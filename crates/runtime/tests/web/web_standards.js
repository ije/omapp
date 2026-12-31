globalThis.testResult = 'pending';
globalThis.testStep = 'base64';
(async () => {
  const assert = (value, message) => { if (!value) throw Error(message); };
  const rejects = async (fn, name) => { try { await fn(); } catch (error) { assert(!name || error.name === name, `Expected ${name}, got ${error}`); return; } throw Error('Expected rejection'); };
  // As in Node.js, the main process has no global event target, `scheduler` or task signals.
  const main = globalThis.process?.type === 'browser', sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
  const collect = async stream => new Uint8Array(await new Response(stream).arrayBuffer());
  // As in Node.js, the main process has no `self`.
  assert(globalThis.process?.type === 'browser' ? !('self' in globalThis) : self === globalThis, 'global identity');
  if ('userAgentData' in navigator) {
    const major = /^Mozilla\/5\.0 \([^)]+\) AppleWebKit\/537\.36 \(KHTML, like Gecko\) omapp\/[\d.]+ Chrome\/(\d+)\.0\.0\.0 Safari\/537\.36$/.exec(navigator.userAgent)?.[1];
    const data = navigator.userAgentData, high = await data.getHighEntropyValues(['architecture', 'uaFullVersion', 'nope']);
    assert(major && navigator.appVersion === navigator.userAgent.slice(8) && data instanceof NavigatorUAData && data.mobile === false && ['macOS', 'Windows', 'Linux'].includes(data.platform), 'page user agent ' + navigator.userAgent);
    assert(crossOriginIsolated === false, 'crossOriginIsolated');
    testStep = 'permissions';
    assert((await navigator.permissions.query({ name: 'clipboard-write' })).state === 'granted' && (await navigator.permissions.query({ name: 'geolocation' })).state === 'denied', 'permission states');
    await rejects(() => navigator.permissions.query({ name: 'nope' }), 'TypeError');
    testStep = 'locks';
    const order = [];
    let release;
    const first = navigator.locks.request('a', lock => { order.push('1' + lock.mode); return new Promise(resolve => { release = resolve; }); });
    const second = navigator.locks.request('a', { mode: 'shared' }, () => { order.push('2'); return 'two'; });
    assert(await navigator.locks.request('a', { ifAvailable: true }, lock => lock) === null, 'ifAvailable without the lock');
    const controller = new AbortController(), aborted = navigator.locks.request('a', { signal: controller.signal }, () => order.push('aborted'));
    controller.abort();
    await rejects(() => aborted, 'AbortError');
    await sleep(1);
    const state = await navigator.locks.query();
    assert(state.held.length === 1 && state.held[0].name === 'a' && state.pending.length === 1 && state.pending[0].mode === 'shared', 'lock query');
    release('one');
    assert(await first === 'one' && await second === 'two' && order.join() === '1exclusive,2', 'lock order ' + order);
    let stolen;
    const victim = navigator.locks.request('b', () => new Promise(resolve => { stolen = resolve; }));
    await sleep(1);
    assert(await navigator.locks.request('b', { steal: true }, lock => lock.name) === 'b', 'steal');
    await rejects(() => victim, 'AbortError');
    stolen();
    await rejects(() => navigator.locks.request('-x', () => {}), 'NotSupportedError');
    assert((await navigator.locks.query()).held.length === 0, 'locks released');
    assert(data.brands.some(item => item.brand === 'Chromium' && item.version === major) && high.uaFullVersion === major + '.0.0.0' && ['arm', 'x86'].includes(high.architecture) && !('nope' in high), 'user agent data');
  } else assert(navigator.userAgent.startsWith('omapp/'), 'main user agent');
  assert(btoa('\0\xffhello') === 'AP9oZWxsbw==' && atob(' AP9o\tZWxsbw\n== ') === '\0\xffhello', 'Base64 binary strings');
  assert(atob('YR') === 'a' && atob('YQ') === 'a' && atob('') === '', 'forgiving Base64 decoding');
  for (const text of ['A', '=YQ', 'YQ=', 'YQ===', 'YW-J', '💧']) await rejects(() => atob(text), 'InvalidCharacterError');
  await rejects(() => btoa('水'), 'InvalidCharacterError');
  testStep = 'file reader';
  const readText = (blob, label) => new Promise(resolve => { const reader = new FileReader(); reader.onloadend = () => resolve(reader.result); reader.readAsText(blob, label); });
  if (globalThis.FileReader) assert(await readText(new Blob(['h\xe9']), 'no-such-label') === 'h\xe9' && await readText(new Blob([new Uint8Array([0xe9])], { type: 'text/plain;charset=latin1' }), 'nope') === '\xe9', 'FileReader text labels');
  testStep = 'timers';
  const started = performance.now(), epoch = performance.timeOrigin;
  await sleep(3);
  assert(performance.now() >= started + 1 && Math.abs(epoch + performance.now() - Date.now()) < 1000, 'monotonic performance clock');
  const markDetail = { a: 1 }, mark = performance.mark('detail', { detail: markDetail }); markDetail.a = 2;
  assert(mark.detail.a === 1 && performance.mark('plain', null).detail === null && performance.measure('measured', { start: 0, detail: markDetail }).detail !== markDetail, 'performance detail copies');
  const observed = await new Promise(resolve => { const observer = new PerformanceObserver(list => { observer.disconnect(); resolve(list.getEntries().map(entry => entry.entryType).join()); }); observer.observe({ entryTypes: ['mark'] }); observer.observe({ entryTypes: ['measure'] }); performance.mark('ignored'); performance.measure('seen'); });
  assert(observed === 'measure', 'observe() with entryTypes replaces the types');
  if (!main) {
    const aborted = new AbortController(), wait = scheduler.wait(10000, { signal: aborted.signal });
    aborted.abort('canceled'); await rejects(() => wait);
    await rejects(() => scheduler.wait(0, { signal: AbortSignal.abort() }), 'AbortError');
  }
  let intervalCalls = 0, timerArgs;
  const canceled = setTimeout(() => { intervalCalls = 100; }, 1); clearTimeout(canceled);
  setTimeout((a, b) => { timerArgs = a + b; }, 0, 2, 3);
  await new Promise(resolve => { const interval = setInterval(() => { if (++intervalCalls === 2) { clearInterval(interval); resolve(); } }, 1); });
  await sleep(5); assert(intervalCalls === 2 && timerArgs === 5, 'timer arguments and cancellation');
  testStep = 'scheduler';
  if (main) assert(!('scheduler' in globalThis) && !('TaskController' in globalThis), 'no scheduler in main');
  else {
    // A late turn of the event loop can queue the delayed task before the others run, so only its delay is sure.
    const order = [], posted = performance.now();
    let delayed = 0;
    await Promise.all([
      scheduler.postTask(() => order.push('background'), { priority: 'background' }),
      scheduler.postTask(() => order.push('visible')),
      scheduler.postTask(() => order.push('blocking'), { priority: 'user-blocking' }),
      scheduler.postTask(() => { delayed = performance.now() - posted; }, { priority: 'user-blocking', delay: 5 }),
    ]);
    assert(order.join() === 'blocking,visible,background' && delayed >= 4, `postTask priorities ${order} ${delayed}`);
    assert(await scheduler.postTask(() => 7) === 7, 'postTask result');
    await rejects(() => scheduler.postTask(() => { throw new RangeError('x'); }), 'RangeError');
    await rejects(() => scheduler.postTask(() => {}, { signal: AbortSignal.abort() }), 'AbortError');
    let thrown = false; try { scheduler.postTask(() => {}, { priority: 'urgent' }); } catch (error) { thrown = error instanceof TypeError; }
    assert(thrown, 'invalid priority');
    const controller = new TaskController({ priority: 'background' }), changes = [];
    assert(controller instanceof AbortController && controller.signal instanceof TaskSignal && controller.signal instanceof AbortSignal && controller.signal.priority === 'background', 'TaskController');
    controller.signal.onprioritychange = event => changes.push(event.previousPriority + '>' + controller.signal.priority + ':' + (event instanceof TaskPriorityChangeEvent));
    const follower = TaskSignal.any([], { priority: controller.signal });
    order.length = 0;
    const moved = scheduler.postTask(() => order.push('moved'), { signal: controller.signal });
    const fixed = scheduler.postTask(() => order.push('fixed'), { signal: controller.signal, priority: 'background' });
    const visible = scheduler.postTask(() => order.push('visible'));
    controller.setPriority('user-blocking');
    await Promise.all([moved, fixed, visible]);
    assert(order.join() === 'moved,visible,fixed' && changes.join() === 'background>user-blocking:true' && follower.priority === 'user-blocking', 'priority change ' + order + ' ' + changes);
    const aborting = scheduler.postTask(() => order.push('aborted'), { signal: controller.signal });
    controller.abort();
    await rejects(() => aborting, 'AbortError');
    order.length = 0;
    await Promise.all([
      scheduler.postTask(async () => { order.push('a1'); await scheduler.yield(); order.push('a2'); await scheduler.yield(); order.push('a3'); }, { priority: 'background' }),
      scheduler.postTask(() => order.push('b'), { priority: 'background' }),
      scheduler.postTask(() => order.push('c'), { priority: 'background' }),
    ]);
    assert(order.join() === 'a1,a2,a3,b,c', 'yield continuations ' + order);
    order.length = 0;
    await Promise.all([scheduler.yield().then(() => order.push('yield')), scheduler.postTask(() => order.push('task'))]);
    assert(order.join() === 'yield,task', 'yield before tasks ' + order);
  }
  testStep = 'events';
  const target = new EventTarget(), signal = new AbortController(), seen = [];
  target.addEventListener('x', event => { seen.push('once'); assert(event.target === target && event.currentTarget === target && event.eventPhase === Event.AT_TARGET && event.composedPath()[0] === target, 'event state'); }, { once: true });
  target.addEventListener('x', () => seen.push('signal'), { signal: signal.signal });
  const passive = event => event.preventDefault(); target.addEventListener('x', passive, { passive: true });
  const event = new Event('x', { cancelable: true });
  assert(target.dispatchEvent(event) && !event.defaultPrevented, 'passive listener');
  signal.abort(); target.removeEventListener('x', passive);
  target.addEventListener('x', { handleEvent(event) { seen.push('object'); event.preventDefault(); } });
  assert(!target.dispatchEvent(event) && event.currentTarget === null && event.composedPath().length === 0, 'redispatch and cancellation');
  assert(seen.join() === 'once,signal,object', 'once and abortable event listeners');
  const ordered = new AbortController(), calls = [];
  ordered.signal.onabort = () => calls.push('handler');
  ordered.signal.addEventListener('abort', () => calls.push('listener'));
  ordered.signal.onabort = () => calls.push('second');
  ordered.abort();
  assert(calls.join() === 'second,listener', 'event handler properties keep their listener place');
  const source = new AbortController(), other = new AbortController(), any = AbortSignal.any([source.signal, other.signal]), nested = AbortSignal.any([any]);
  const request = new Request('https://example.com/', { signal: nested });
  let dependents = 0; nested.addEventListener('abort', () => dependents++); request.signal.addEventListener('abort', () => dependents++);
  assert(!any.aborted && !request.signal.aborted, 'dependent signals wait for a source');
  other.abort('stop');
  assert(any.aborted && nested.reason === 'stop' && request.signal.reason === 'stop' && dependents === 2, 'dependent signals follow their sources');
  if (main) assert(!('addEventListener' in globalThis) && !('dispatchEvent' in globalThis), 'no global event target in main');
  else {
  let globals = 0; const globalListener = () => globals++;
  addEventListener('custom', globalListener); dispatchEvent(new CustomEvent('custom', { detail: 42 })); removeEventListener('custom', globalListener); dispatchEvent(new Event('custom'));
  assert(globals === 1, 'global event target');
  if (typeof __omappDispatch !== 'undefined') { let resized = false; addEventListener('resize', () => { resized = true; }, { once: true }); __omappDispatch('window:resize', {}); assert(resized, 'window resize event'); }
  }
  testStep = 'Intl';
  assert(new Intl.NumberFormat('en-US').format(1234.5) === '1,234.5', 'native number formatting');
  assert(new Intl.NumberFormat('de-DE').format(1234.5) === '1.234,5', 'number formatting in other languages');
  assert(new Intl.DateTimeFormat('ja-JP', { timeZone: 'UTC', month: 'long' }).format(0) === '1月', 'date formatting in other languages');
  assert(new Intl.DateTimeFormat('en-US', { timeZone: 'UTC', year: 'numeric' }).format(new Date('2020-01-01')) === '2020', 'native date formatting');
  testStep = 'compression';
  const data = new TextEncoder().encode('hello 水 '.repeat(20000));
  for (const format of ['gzip', 'deflate', 'deflate-raw']) {
    const compressed = await collect(new Blob([data]).stream().pipeThrough(new CompressionStream(format)));
    assert(compressed.byteLength < data.byteLength / 10, 'compression ratio');
    const split = new ReadableStream({ start(controller) { for (let i = 0; i < compressed.length; i += 7) controller.enqueue(compressed.subarray(i, i + 7)); controller.close(); } });
    const restored = await collect(split.pipeThrough(new DecompressionStream(format)));
    assert(restored.length === data.length && restored.every((value, i) => value === data[i]), 'split ' + format + ' round trip');
    await rejects(() => collect(new Blob([compressed.subarray(0, compressed.length - 1)]).stream().pipeThrough(new DecompressionStream(format))), 'TypeError');
    await rejects(() => collect(new Blob([compressed, new Uint8Array([0])]).stream().pipeThrough(new DecompressionStream(format))), 'TypeError');
    const empty = await collect(new Blob([]).stream().pipeThrough(new CompressionStream(format)).pipeThrough(new DecompressionStream(format)));
    assert(empty.length === 0, 'empty ' + format + ' stream');
  }
  const zeros = new Uint8Array(3 << 20);
  const packed = await collect(new Blob([zeros]).stream().pipeThrough(new CompressionStream('gzip')));
  const inflated = await collect(new Blob([packed]).stream().pipeThrough(new DecompressionStream('gzip')));
  assert(inflated.length === zeros.length && inflated.every(value => value === 0), 'large inflated output');
  await rejects(() => collect(new Blob([packed, packed]).stream().pipeThrough(new DecompressionStream('gzip'))), 'TypeError');
  const known = Uint8Array.from(atob('H4sIAAAAAAAAA8tIzcnJBwCGphA2BQAAAA=='), c => c.charCodeAt(0));
  assert(new TextDecoder().decode(await collect(new Blob([known]).stream().pipeThrough(new DecompressionStream('gzip')))) === 'hello', 'external gzip vector');
  known[known.length - 8] ^= 1;
  await rejects(() => collect(new Blob([known]).stream().pipeThrough(new DecompressionStream('gzip'))), 'TypeError');
  await rejects(() => new CompressionStream('brotli'), 'TypeError');
  await rejects(() => collect(new ReadableStream({ start(c) { c.enqueue('text'); c.close(); } }).pipeThrough(new CompressionStream('gzip'))), 'TypeError');
  testStep = 'storage';
  const root = await navigator.storage.getDirectory();
  assert((await navigator.storage.estimate()).usage === 0, 'storage context isolation');
  await rejects(() => root.getFileHandle('context-marker'), 'NotFoundError');
  const directory = await root.getDirectoryHandle('docs', { create: true }), handle = await directory.getFileHandle('a.txt', { create: true });
  assert(await handle.isSameEntry(await directory.getFileHandle('a.txt')), 'file identity');
  assert((await root.resolve(handle)).join('/') === 'docs/a.txt' && await directory.resolve(root) === null, 'directory resolve');
  await rejects(() => root.getFileHandle('../escape', { create: true }), 'TypeError');
  await rejects(() => directory.getDirectoryHandle('a.txt'), 'TypeMismatchError');
  const before = await handle.getFile(), writable = await handle.createWritable({ mode: 'exclusive' });
  await rejects(() => handle.createWritable(), 'NoModificationAllowedError');
  await writable.write('hello'); await writable.seek(1); await writable.write('A'); await writable.truncate(7); await writable.close();
  // As in Chrome, writes without `await` queue, and the stream is not locked after each call.
  const queued = await (await directory.getFileHandle('queued.txt', { create: true })).createWritable();
  queued.write('ab'); queued.write('cd'); assert(!queued.locked, 'write releases its lock'); await queued.close();
  assert(await (await (await directory.getFileHandle('queued.txt')).getFile()).text() === 'abcd', 'queued writes');
  await directory.removeEntry('queued.txt');
  const snapshot = await handle.getFile();
  assert(await before.text() === '' && await snapshot.text() === 'hAllo\0\0', 'atomic write and file snapshot');
  const rolledBack = await handle.createWritable(); await rolledBack.write('discard'); await rolledBack.abort();
  assert(await (await handle.getFile()).text() === 'hAllo\0\0', 'aborted write rollback');
  const bad = await handle.createWritable({ mode: 'exclusive' }), badWriter = bad.getWriter();
  await rejects(() => badWriter.write({ type: 'invalid' }), 'TypeError'); badWriter.releaseLock();
  for (const [command, name] of [[{ type: 'write', data: null }, 'TypeError'], [{ type: 'write' }, 'SyntaxError'], [{ type: 'seek', position: null }, 'SyntaxError'], [{ type: 'truncate' }, 'SyntaxError']]) await rejects(async () => (await handle.createWritable()).write(command), name);
  const nullPosition = await handle.createWritable({ keepExistingData: true }); await nullPosition.seek(2); await nullPosition.write({ type: 'write', data: 'L', position: null }); await nullPosition.close();
  assert(await (await handle.getFile()).text() === 'hALlo\0\0', 'write commands with null fields');
  const pipe = await handle.createWritable(); await new Blob(['streamed']).stream().pipeTo(pipe);
  assert(await (await handle.getFile()).text() === 'streamed', 'file writable stream and failed-write lock cleanup');
  const sync = await handle.createSyncAccessHandle();
  assert(sync.mode === 'readwrite' && sync.getSize() === 8, 'sync file access');
  await rejects(() => handle.createWritable(), 'NoModificationAllowedError');
  await rejects(() => root.removeEntry('docs', { recursive: true }), 'NoModificationAllowedError');
  sync.write(new Uint8Array([65, 66]), { at: 2 }); sync.write(new Uint8Array([67]).buffer); sync.flush();
  const read = new Uint8Array(3); assert(sync.read(read, { at: 2 }) === 3 && read.join() === '65,66,67', 'sync offsets and cursor');
  sync.truncate(4); assert(sync.getSize() === 4, 'sync truncate'); sync.close(); sync.close();
  await rejects(() => sync.getSize(), 'InvalidStateError');
  const readOnly = await handle.createSyncAccessHandle({ mode: 'read-only' }); await rejects(() => readOnly.write(new Uint8Array(1)), 'NoModificationAllowedError'); readOnly.close();
  assert(await snapshot.text() === 'hAllo\0\0', 'snapshot survives future edits');
  const entries = []; for await (const [name, entry] of directory) entries.push(name + ':' + entry.kind);
  assert(entries.join() === 'a.txt:file' && (await navigator.storage.estimate()).usage === 4, 'directory iteration and storage usage');
  await rejects(() => root.removeEntry('docs'), 'InvalidModificationError');
  await root.removeEntry('docs', { recursive: true }); await rejects(() => handle.getFile(), 'NotFoundError');
  await root.getFileHandle('context-marker', { create: true });
  testStep = 'promise rejection events';
  if (!main) {
    const unhandled = [], handled = [];
    const onUnhandled = event => { event.preventDefault(); unhandled.push(event); };
    const onHandled = event => handled.push(event);
    addEventListener('unhandledrejection', onUnhandled); addEventListener('rejectionhandled', onHandled);
    const reason = Error('late handler'), late = Promise.reject(reason);
    const asyncRejected = (async () => { throw 'async failure'; })();
    const awaited = Promise.reject('awaited later'), awaitedNow = Promise.reject('awaited now');
    Promise.reject('already caught').catch(() => {});
    (async () => { try { await awaitedNow; } catch {} })();
    await sleep(15);
    assert(unhandled.some(event => event.promise === late && event.reason === reason) && unhandled.some(event => event.promise === asyncRejected) && unhandled.some(event => event.promise === awaited), 'native unhandled rejection callback');
    assert(!unhandled.some(event => event.reason === 'already caught' || event.reason === 'awaited now'), 'handled rejection is not reported');
    late.catch(() => {}); asyncRejected.catch(() => {});
    (async () => { try { await awaited; } catch {} })();
    await sleep(15);
    assert(handled.some(event => event.promise === late && event.reason === reason), 'late rejection handler event');
    assert(handled.some(event => event.promise === awaited && event.reason === 'awaited later'), 'late await fires rejectionhandled');
    assert(handled.length === 3, 'one rejectionhandled event for each late handler');
    removeEventListener('unhandledrejection', onUnhandled); removeEventListener('rejectionhandled', onHandled);
  }
  testResult = 'ok';
})().catch(error => { testResult = testStep + ': ' + error + '\n' + error.stack; });
