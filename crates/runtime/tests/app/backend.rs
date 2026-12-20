use omapp_runtime::{
  dom::Document,
  host::Host,
  host::context::JsContext,
  jsc::{JavaScriptCore, Role},
  render::Page,
};
use std::{
  cell::RefCell,
  rc::Rc,
  time::{Duration, Instant},
};

fn run(source: &str) {
  run_as(Role::Main, source);
}

// The main process has no `indexedDB`, as in Node.js, so its tests run in a page or a preload context.
fn run_as(role: Role, source: &str) {
  run_together(&[(role, source)]);
}

// Runs the test again in a child process with its own data folder, and tells if this is that child.
fn in_own_process() -> bool {
  if std::env::var_os("OMAPP_BACKEND_TEST_CHILD").is_some() {
    return true;
  }
  let root = tempfile::tempdir().unwrap();
  let output = std::process::Command::new(std::env::current_exe().unwrap())
    .args([
      "--exact",
      std::thread::current().name().unwrap(),
      "--nocapture",
    ])
    .env("OMAPP_BACKEND_TEST_CHILD", "1")
    .env("OMAPP_DATA_DIR", root.path())
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "{}\n{}",
    String::from_utf8_lossy(&output.stdout),
    String::from_utf8_lossy(&output.stderr)
  );
  false
}

// Runs each source in its own context, all on this thread, until each one ends.
fn run_together(sources: &[(Role, &str)]) {
  let engines: Vec<_> = sources
    .iter()
    .map(|&(role, source)| {
      let host = Rc::new(RefCell::new(Host::default()));
      if let Role::Renderer(id) = role {
        omapp_runtime::host::context::expose_hooks();
        host.borrow().store.borrow_mut().pages.insert(
          id,
          Page {
            doc: Document::parse(""),
            ..Default::default()
          },
        );
      }
      let engine = JsContext::new(JavaScriptCore::load().unwrap(), host, role).unwrap();
      engine.eval(&format!("globalThis.result='pending'; (async()=>{{{source}}})().then(()=>result='ok',error=>result=String(error)+'\\n'+String(error.stack??''));"), "backend-tests").unwrap();
      engine
    })
    .collect();
  let deadline = Instant::now() + Duration::from_secs(60);
  let mut done = vec![false; engines.len()];
  while done.contains(&false) {
    for (engine, done) in engines.iter().zip(&mut done) {
      if *done {
        continue;
      }
      engine.tick().unwrap();
      let result = engine.eval("result", "backend-result").unwrap();
      if result != "pending" {
        assert_eq!(result, "ok");
        *done = true;
      }
      assert!(
        Instant::now() < deadline,
        "Backend test timed out: {}",
        engine.eval("globalThis.phase", "phase").unwrap()
      );
    }
    std::thread::sleep(Duration::from_millis(1));
  }
}

#[test]
fn websocket_upgrade_protocols_binary_and_streaming_http() {
  run(
    r#"
        const assert=(v,m)=>{if(!v)throw Error(m)};
        let produced=false;
        const server=__omapp.serve({hostname:'127.0.0.1',port:0,
            fetch(request,server){
                if(new URL(request.url).pathname==='/ws'){server.upgrade(request,{protocol:'chat'});return;}
                if(new URL(request.url).pathname==='/echo')return new Response(request.body);
                return new Response(new ReadableStream({start(c){c.enqueue(new TextEncoder().encode('first'));setTimeout(()=>{produced=true;c.enqueue(new TextEncoder().encode('second'));c.close()},200)}}));
            },websocket:{message(socket,data){socket.send(data)}}});
        const response=await fetch('http://127.0.0.1:'+server.port);
        const reader=response.body.getReader();
        const first=await reader.read();
        assert(new TextDecoder().decode(first.value)==='first'&&!produced,'Response is streamed before completion');
        assert(new TextDecoder().decode((await reader.read()).value)==='second','Second streamed chunk');
        assert((await reader.read()).done,'Stream ends');
        let uploaded=false;
        const echo=await fetch('http://127.0.0.1:'+server.port+'/echo',{method:'POST',body:new ReadableStream({start(c){c.enqueue(new TextEncoder().encode('upload-first'));setTimeout(()=>{uploaded=true;c.enqueue(new TextEncoder().encode('upload-second'));c.close()},200)}}),duplex:'half'});
        const echoReader=echo.body.getReader();
        assert(new TextDecoder().decode((await echoReader.read()).value)==='upload-first'&&!uploaded,'Request body streams before upload completes');
        assert(new TextDecoder().decode((await echoReader.read()).value)==='upload-second','Second request chunk');
        assert((await echoReader.read()).done,'Request echo stream ends');
        const socket=new WebSocket('ws://127.0.0.1:'+server.port+'/ws','chat');socket.binaryType='arraybuffer';
        await new Promise((resolve,reject)=>{socket.onopen=resolve;socket.onerror=()=>reject(Error('Socket failed'))});
        assert(socket.protocol==='chat','Negotiated protocol');
        let received=new Promise(resolve=>socket.onmessage=event=>resolve(event.data));socket.send('hello');
        assert(await received==='hello','Text roundtrip');
        received=new Promise(resolve=>socket.onmessage=event=>resolve(event.data));socket.send(new Uint8Array([0,255,3]));
        assert(new Uint8Array(await received).join(',')==='0,255,3','Binary roundtrip');
        const large=new Uint8Array(300000).map((_,i)=>i*7);received=new Promise(resolve=>socket.onmessage=event=>resolve(event.data));socket.send(large);
        assert(new Uint8Array(await received).every((v,i)=>v===large[i]),'Large binary roundtrip');
        const burst=[];received=new Promise(resolve=>socket.onmessage=event=>{burst.push(event.data);if(burst.length===300)resolve()});for(let i=0;i<300;i++)socket.send('m'+i);
        await received;assert(burst.every((v,i)=>v==='m'+i),'Burst sends are queued in order');
        const closed=new Promise(resolve=>socket.onclose=resolve);socket.close(3001,'complete');
        const close=await closed;assert(close.code===3001&&close.wasClean,'Close handshake');server.stop();
    "#,
  );
}

#[test]
fn node_http_response_backpressure() {
  run(
    r#"
        let writes=0,full=0;
        const server=__omapp.http.createServer((request,response)=>{const chunk=new Uint8Array(65536);const pump=()=>{while(writes<400){writes++;if(!response.write(chunk)){full++;response.once('drain',pump);return;}}response.end();};pump();}).listen(0,'127.0.0.1');
        await new Promise(resolve=>server.once('listening',resolve));
        const reader=(await fetch('http://127.0.0.1:'+server.address().port+'/')).body.getReader();let size=(await reader.read()).value.length;
        await new Promise(resolve=>setTimeout(resolve,100));const buffered=writes;
        for(;;){const {value,done}=await reader.read();if(done)break;size+=value.length;}server.close();
        if(!(full>0&&buffered<400&&size===400*65536))throw Error(`Unbounded response buffering: ${buffered} ${full} ${size}`);
    "#,
  );
}

#[test]
fn signing_jwk_hmac_and_authenticated_encryption() {
  run(
    r#"
        const assert=(v,m)=>{if(!v)throw Error(m)}, bytes=new TextEncoder().encode('t3code');
        const pair=await crypto.subtle.generateKey({name:'ECDSA',namedCurve:'P-256'},true,['sign','verify']);
        const jwk=await crypto.subtle.exportKey('jwk',pair.privateKey);
        const secret=await crypto.subtle.importKey('jwk',jwk,{name:'ECDSA',namedCurve:'P-256'},false,['sign']);
        const signature=await crypto.subtle.sign({name:'ECDSA',hash:'SHA-256'},secret,bytes);
        assert(await crypto.subtle.verify({name:'ECDSA',hash:'SHA-256'},pair.publicKey,signature,bytes),'ECDSA verification');
        assert(!await crypto.subtle.verify({name:'ECDSA',hash:'SHA-256'},pair.publicKey,signature,new Uint8Array([1])),'Tampered message');
        let denied=false;try{await crypto.subtle.exportKey('jwk',secret)}catch{denied=true}assert(denied,'Nonextractable private key');
        const key=await crypto.subtle.importKey('raw',new Uint8Array(32).fill(7),'AES-GCM',false,['encrypt','decrypt']);
        const algorithm={name:'AES-GCM',iv:new Uint8Array(12),additionalData:bytes};
        const sealed=await crypto.subtle.encrypt(algorithm,key,bytes);
        assert(new TextDecoder().decode(await crypto.subtle.decrypt(algorithm,key,sealed))==='t3code','AES-GCM roundtrip');
        new Uint8Array(sealed)[0]^=1;denied=false;try{await crypto.subtle.decrypt(algorithm,key,sealed)}catch{denied=true}assert(denied,'Authenticated ciphertext');
        const hmac=await crypto.subtle.importKey('raw',bytes,{name:'HMAC',hash:'SHA-256'},false,['sign','verify']);
        const mac=await crypto.subtle.sign('HMAC',hmac,bytes);assert(await crypto.subtle.verify('HMAC',hmac,mac,bytes),'HMAC verification');
        assert(__omapp.crypto.createHash('sha256').update('abc').digest('hex')==='ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad','Node hash');
    "#,
  );
}

#[test]
fn workers_clone_sqlite_authorization_and_termination() {
  run(
    r#"
        const assert=(v,m)=>{if(!v)throw Error(m)};
        globalThis.phase="start";const {Worker}=__omapp.worker_threads;
        const worker=new Worker(`const {parentPort,workerData}=require('node:worker_threads');const {DatabaseSync,constants}=require('node:sqlite');const db=new DatabaseSync(':memory:');db.exec('CREATE TABLE test(n INTEGER);INSERT INTO test VALUES (7)');db.setAuthorizer(action=>action===constants.SQLITE_DELETE?constants.SQLITE_DENY:constants.SQLITE_OK);parentPort.on('message',data=>{let denied=false;try{db.exec('DELETE FROM test')}catch{denied=true}parentPort.postMessage({n:db.prepare('SELECT * FROM test').get().n,columns:db.prepare('SELECT n FROM test').columns(),denied,data,workerData});});`,{eval:true,workerData:new Map([['key',4n]])});
        const message=new Promise((resolve,reject)=>{worker.on('message',resolve);worker.on('error',reject)});
        const cycle={bytes:new Uint8Array([1,2,3])};cycle.self=cycle;worker.postMessage(cycle);
        const reply=await message;phase="reply";
        assert(reply.n===7&&reply.denied,'Worker SQLite authorizer');
        assert(reply.columns[0].name==='n'&&reply.columns[0].table==='test','Column metadata');
        assert(reply.data.self===reply.data&&reply.data.bytes[2]===3&&reply.workerData.get('key')===4n,'Structured clone');
        await worker.terminate();phase="first-terminated";
        const echo=new Worker(`const {parentPort}=require('node:worker_threads');parentPort.on('message',data=>parentPort.postMessage(data))`,{eval:true}),replies=[];
        const all=new Promise(resolve=>echo.on('message',data=>{replies.push(data);if(replies.length===300)resolve()}));
        const buffer=new Uint8Array(256).map((_,i)=>i).buffer;for(let i=0;i<300;i++)echo.postMessage({i,buffer});
        await all;assert(replies.every((v,i)=>v.i===i&&new Uint8Array(v.buffer).every((b,j)=>b===j)),'Worker message bursts and buffers');await echo.terminate();phase="echo-terminated";
        const source=URL.createObjectURL(new Blob([`onmessage=event=>{postMessage(event.data+1);close()}`],{type:'text/javascript'}));
        const browser=new globalThis.Worker(source), echoed=new Promise((resolve,reject)=>{browser.onmessage=event=>resolve(event.data);browser.onerror=event=>reject(event.error)});browser.postMessage(4);
        assert(await echoed===5,'Blob worker execution');URL.revokeObjectURL(source);await browser.terminate();
        const finished=new Worker(`require('node:worker_threads').parentPort.postMessage('complete')`,{eval:true});
        assert(await new Promise((resolve,reject)=>{finished.on('exit',resolve);finished.on('error',reject)})===0,'Native worker exits when idle');await finished.terminate();
        const loop=new Worker('while(true){}',{eval:true});loop.on('error',()=>{});await new Promise(resolve=>setTimeout(resolve,30));phase='terminating-loop';await loop.terminate();phase='done';
    "#,
  );
}

#[test]
fn sqlite_online_backup() {
  run(
    r#"
        const assert=(v,m)=>{if(!v)throw Error(m)},sqlite=__omapp.sqlite,fs=__omapp.fs;
        const folder=fs.mkdtempSync(__omapp.os.tmpdir()+'/omapp-backup-'),path=folder+'/copy.sqlite',db=new sqlite.DatabaseSync(':memory:');
        try{
            db.exec('CREATE TABLE records(value TEXT);INSERT INTO records VALUES (\'saved\')');let progress=0;
            await sqlite.backup(db,path,{rate:1,progress:()=>progress++});
            const copy=new sqlite.DatabaseSync(path);assert(copy.prepare('SELECT value FROM records').get().value==='saved','Backup contains committed data');copy.close();assert(progress>0,'Backup progress');
        }finally{db.close();fs.rmSync(folder,{recursive:true,force:true})}
    "#,
  );
}

#[test]
fn tcp_half_close_and_peer_addresses() {
  run(
    r#"
        const assert=(v,m)=>{if(!v)throw Error(m)},net=__omapp.module.createRequire()('net');
        assert(net.isIP('::1')===6&&net.isIP('127.0.0.1')===4&&net.isIP('invalid')===0,'IP parsing');
        const server=net.createServer({allowHalfOpen:true},socket=>{
            let data='';socket.setEncoding('utf8');socket.on('data',chunk=>data+=chunk);
            socket.on('end',()=>socket.end(data.toUpperCase()));
        });
        await new Promise((resolve,reject)=>{server.on('error',reject);server.listen(0,'127.0.0.1',resolve)});
        const client=net.connect({host:'127.0.0.1',port:server.address().port});
        let value='';client.setEncoding('utf8');client.on('data',chunk=>value+=chunk);
        const closed=new Promise((resolve,reject)=>{client.on('error',reject);client.on('close',resolve)});
        await new Promise(resolve=>client.on('connect',resolve));
        assert(client.remoteAddress==='127.0.0.1'&&client.remotePort===server.address().port,'TCP peer address');
        client.setNoDelay();client.end('hello');await closed;assert(value==='HELLO','TCP half-close roundtrip');
        await new Promise(resolve=>server.close(resolve));
        if(process.platform==='win32')return;
        const path=__omapp.os.tmpdir()+'/omapp-tcp-'+Date.now()+'.sock',ipc=net.createServer(socket=>socket.pipe(socket));
        await new Promise((resolve,reject)=>{ipc.on('error',reject);ipc.listen(path,resolve)});
        const local=net.connect(path),payload=new Uint8Array(200000).map((_,i)=>i*13);let echoed=[];local.on('data',chunk=>echoed.push(chunk));
        await new Promise((resolve,reject)=>{local.on('error',reject);local.on('connect',resolve)});local.setNoDelay(true);local.setKeepAlive(true,1000);local.write(payload);
        for(let i=0;i<500&&echoed.reduce((n,c)=>n+c.length,0)<payload.length;i++)await new Promise(resolve=>setTimeout(resolve,2));
        const joined=__omapp.buffer.Buffer.concat(echoed);assert(joined.length===payload.length&&joined.every((v,i)=>v===payload[i]),'Unix socket options and binary echo');
        local.destroy();await new Promise(resolve=>ipc.close(resolve));assert(!__omapp.fs.existsSync(path),'Closing removes the socket file');
    "#,
  );
}

#[test]
fn durable_browser_storage_crypto_keys_and_transactions() {
  if !in_own_process() {
    return;
  }
  run_as(
    Role::Renderer(1),
    r#"
        const assert=(v,m)=>{if(!v)throw Error(m)};
        const req=request=>new Promise((resolve,reject)=>{request.onsuccess=()=>resolve(request.result);request.onerror=()=>reject(request.error)});
        const done=tx=>new Promise((resolve,reject)=>{tx.oncomplete=resolve;tx.onabort=()=>reject(tx.error)});
        localStorage.setItem('language','en');localStorage.property='value';
        assert(localStorage.length===2&&Object.keys(localStorage).includes('property'),'Storage properties');
        sessionStorage.setItem('tab','saved');
        document.cookie='keep=1; max-age=3600';document.cookie='session=1';document.cookie='gone=1; expires=Thu, 01 Jan 1970 00:00:00 GMT';
        assert(document.cookie==='keep=1; session=1','Cookies');
        const opening=indexedDB.open('t3',1);opening.onupgradeneeded=()=>opening.result.createObjectStore('keys');
        const db=await req(opening), pair=await crypto.subtle.generateKey({name:'ECDSA',namedCurve:'P-256'},false,['sign','verify']);
        let tx=db.transaction('keys','readwrite'), completed=done(tx);tx.objectStore('keys').put(pair,'pair');tx.objectStore('keys').put({n:1},'env:a');tx.objectStore('keys').put({n:2},'env:b');await completed;
        tx=db.transaction('keys','readwrite');completed=new Promise(resolve=>tx.onabort=resolve);tx.objectStore('keys').put('should rollback','abort').onsuccess=()=>tx.abort();await completed;
        tx=db.transaction('keys','readwrite');completed=done(tx);const cursor=tx.objectStore('keys').openCursor(IDBKeyRange.bound('env:','env:\uffff'));cursor.onsuccess=()=>{if(cursor.result){cursor.result.delete();cursor.result.continue()}};await completed;
        tx=db.transaction('keys');assert(await req(tx.objectStore('keys').count())===1,'Cursor deletes and transaction rollback');
        const ordered=indexedDB.open('order',1);ordered.onupgradeneeded=()=>ordered.result.createObjectStore('items');const odb=await req(ordered);
        tx=odb.transaction('items','readwrite');completed=done(tx);
        for(const key of [[1],new Uint8Array([2]),'b','a','',new Date(5),10,-Infinity,2,Infinity,-0.5,'é','😀',[1,'x'],[]])tx.objectStore('items').put(key instanceof Uint8Array?'buf':String(key),key);await completed;
        const label=k=>k instanceof ArrayBuffer?'buf'+new Uint8Array(k):k instanceof Date?'date'+(+k):Array.isArray(k)?'arr'+JSON.stringify(k):String(k);
        const walk=(source,step)=>new Promise((resolve,reject)=>{const out=[];source.onsuccess=()=>{const cursor=source.result;if(!cursor)return resolve(out);out.push(label(cursor.key));const next=step(cursor,out);if(next===false)resolve(out);else cursor.continue(next);};source.onerror=()=>reject(source.error);});
        tx=odb.transaction('items');const items=tx.objectStore('items');
        assert((await req(items.getAllKeys())).map(label).join()==='-Infinity,-0.5,2,10,Infinity,date5,,a,b,é,😀,buf2,arr[],arr[1],arr[1,"x"]','IndexedDB key order');
        assert(await req(items.count())===15&&await req(items.count(IDBKeyRange.bound(2,10)))===2&&await req(items.count(-0.5))===1,'Counts in SQL');
        assert((await req(items.getAll(IDBKeyRange.lowerBound('a',true),2))).join()==='b,é'&&(await req(items.getAllKeys(null,3))).map(label).join()==='-Infinity,-0.5,2','Ranges and limits');
        assert(label(await req(items.getKey(IDBKeyRange.lowerBound(new Date(0)))))==='date5'&&await req(items.get(IDBKeyRange.bound('a','b',true,false)))==='b'&&await req(items.get('zzz'))===undefined,'First key in a range');
        assert((await walk(items.openKeyCursor(IDBKeyRange.bound('','￿'),'prev'),()=>{})).join()==='😀,é,b,a,','Reverse key cursor');
        assert((await walk(items.openCursor(IDBKeyRange.lowerBound(0)),(cursor,seen)=>seen.length===1?Infinity:seen.length<3?undefined:false)).join()==='2,Infinity,date5','Cursor continue to a key');
        tx=odb.transaction('items','readwrite');completed=done(tx);tx.objectStore('items').delete(IDBKeyRange.bound('a','é'));const left=req(tx.objectStore('items').count());await completed;
        assert(await left===12,'Range delete');
        const later=indexedDB.open('order',2);await new Promise(resolve=>later.onblocked=resolve);
        assert(__omappDelay()===-1,'A blocked upgrade waits without polling');odb.close();assert((await req(later)).version===2,'Upgrade after close');later.result.close();
        db.close();
        __omappSetLocation('https://app.test/start');history.pushState({n:1},'', '/next?q=1');assert(location.pathname==='/next'&&history.state.n===1,'History push');
        const popped=new Promise(resolve=>addEventListener('popstate',resolve,{once:true}));history.back();await popped;assert(location.pathname==='/start','History back');
        const changed=new Promise(resolve=>addEventListener('hashchange',resolve,{once:true}));location.hash='chat';await changed;assert(location.hash==='#chat','Hash change');
        assert(globalThis.__omappStorageClone===undefined&&globalThis.__omappCryptoCodec===undefined&&globalThis.__omappBytes===undefined&&globalThis.__omappRetries===undefined,'Private key codecs hidden');
    "#,
  );
  run_as(
    Role::Renderer(1),
    r#"
        const assert=(v,m)=>{if(!v)throw Error(m)};
        const req=request=>new Promise((resolve,reject)=>{request.onsuccess=()=>resolve(request.result);request.onerror=()=>reject(request.error)});
        assert(localStorage.getItem('language')==='en'&&sessionStorage.getItem('tab')==='saved','Storage survives context recreation');
        assert(document.cookie==='keep=1','Cookies with an expiry survive context recreation, session cookies do not');
        document.cookie='keep=; max-age=0';assert(document.cookie==='','Cookie removal');
        const db=await req(indexedDB.open('t3',1)), pair=await req(db.transaction('keys').objectStore('keys').get('pair'));
        assert(pair.privateKey instanceof CryptoKey&&!pair.privateKey.extractable,'Nonextractable CryptoKey persistence');
        const bytes=new TextEncoder().encode('persisted proof'), algorithm={name:'ECDSA',hash:'SHA-256'},signature=await crypto.subtle.sign(algorithm,pair.privateKey,bytes);
        assert(await crypto.subtle.verify(algorithm,pair.publicKey,signature,bytes),'Persisted key signs');
        let denied=false;try{await crypto.subtle.exportKey('jwk',pair.privateKey)}catch{denied=true}assert(denied,'Persisted private key still nonextractable');db.close();
    "#,
  );
}

#[test]
fn event_source_parses_streams_and_reconnects() {
  run(
    r#"
        const assert=(v,m)=>{if(!v)throw Error(m)};
        // Like Node.js and Electron, main has no global EventSource: it comes from undici.
        assert(globalThis.EventSource===undefined,'No global EventSource in main');
        const {EventSource}=__omapp.undici;
        const wait=ms=>new Promise(resolve=>setTimeout(resolve,ms)), encode=text=>new TextEncoder().encode(text);
        const seen=[];let connections=0;
        const stream=parts=>new Response(new ReadableStream({async start(c){for(const part of parts){if(typeof part==='number')await wait(part);else if(part!=='open')c.enqueue(encode(part));}if(parts.at(-1)!=='open')c.close();}}),{headers:{'content-type':'text/event-stream; charset=utf-8'}});
        const server=__omapp.serve({hostname:'127.0.0.1',port:0,fetch(request){
          const path=new URL(request.url).pathname;
          if(path==='/wrong'){connections++;return new Response('data: x\n\n',{headers:{'content-type':'text/plain'}});}
          if(path==='/cr')return stream(['data: one\rdata: two\r\r']);
          if(path==='/now')return stream(['data: now\r\r','open']);
          if(path==='/long')return stream(['data: ',...Array.from({length:300},()=>'x'.repeat(100)),'\n\n']);
          seen.push([request.headers.get('accept'),request.headers.get('last-event-id')].join());
          if(seen.length===1)return stream(['﻿retry: 50\n\n:comment\nid: 1\ndata: a\ndata: b\n\nevent: custom\ndata: c\r',20,'\n\r\n','data: lost']);
          return stream(['data: d\rid\r\r','data:  two\nid: x\0y\n\n','open']);
        }});
        const source=new EventSource('http://127.0.0.1:'+server.port+'/events'),events=[];
        assert(source.readyState===EventSource.CONNECTING&&source.onmessage===null&&source.url.endsWith('/events'),'Starts connecting');
        source.onopen=()=>events.push('open');source.onerror=()=>events.push('error'+source.readyState);
        source.onmessage=event=>{events.push([event.type,event.data,event.lastEventId,event.origin==='http://127.0.0.1:'+server.port].join());if(event.data===' two')source.close();};
        source.addEventListener('custom',event=>events.push([event.type,event.data,event.lastEventId].join()));
        for(let i=0;i<200&&source.readyState!==2;i++)await wait(10);
        await wait(150);
        assert(events.join('|')==='open|message,a\nb,1,true|custom,c,1|error0|open|message,d,,true|message, two,,true','Events: '+JSON.stringify(events));
        assert(seen.join('|')==='text/event-stream,|text/event-stream,1','Requests: '+JSON.stringify(seen));
        const wrong=new EventSource('http://127.0.0.1:'+server.port+'/wrong');
        await new Promise(resolve=>wrong.onerror=resolve);await wait(100);
        assert(wrong.readyState===2&&connections===1,'A wrong type ends the source');
        const ended=[],cr=new EventSource('http://127.0.0.1:'+server.port+'/cr');cr.onmessage=event=>ended.push(event.data);
        await new Promise(resolve=>cr.onerror=resolve);cr.close();
        assert(ended.join()==='one\ntwo','A CR at the end of the stream ends the event: '+JSON.stringify(ended));
        const now=new EventSource('http://127.0.0.1:'+server.port+'/now');
        assert(await new Promise(resolve=>now.onmessage=event=>resolve(event.data))==='now','A CR at the end of a chunk ends the event at once');now.close();
        const long=new EventSource('http://127.0.0.1:'+server.port+'/long');
        assert((await new Promise(resolve=>long.onmessage=event=>resolve(event.data))).length===30000,'A line over many chunks');long.close();
        now.readyState=5;assert(now.readyState===2&&Object.getOwnPropertyDescriptor(EventSource.prototype,'readyState').get,'readyState is read-only');
        let failed=new SyntaxError();try{new EventSource('http://[bad')}catch(error){failed=error}
        assert(failed instanceof DOMException&&failed.name==='SyntaxError','Invalid URL');
        server.stop();
    "#,
  );
}

#[test]
fn workers_never_block_on_post_and_own_no_process_state() {
  run(
    r#"
        const assert=(v,m)=>{if(!v)throw Error(m)};
        const {Worker}=__omapp.worker_threads,fs=__omapp.fs;
        const shared=new Int32Array(new SharedArrayBuffer(4));
        const flood=new Worker(`const {parentPort,workerData}=require('node:worker_threads');for(let i=0;i<500;i++)parentPort.postMessage(i);Atomics.store(workerData,0,1);Atomics.notify(workerData,0)`,{eval:true,workerData:shared});
        assert(Atomics.wait(shared,0,0,5000)==='ok','Worker blocked on unread messages');
        await flood.terminate();
        const dir=fs.mkdtempSync(__omapp.os.tmpdir()+'/omapp-fds-');fs.writeFileSync(dir+'/a','a');fs.writeFileSync(dir+'/b','b');
        const fd=fs.openSync(dir+'/a','r');
        const probe=new Worker(`const {parentPort,workerData}=require('node:worker_threads');const fs=require('node:fs');const own=fs.openSync(workerData.dir+'/b','r');let code;try{fs.readSync(workerData.fd,Buffer.alloc(1))}catch(error){code=error.code}let chdir;try{process.chdir('/')}catch(error){chdir=error.code}parentPort.postMessage({own,code,chdir})`,{eval:true,workerData:{fd,dir}});
        const reply=await new Promise((resolve,reject)=>{probe.on('message',resolve);probe.on('error',reject)});
        assert(reply.own!==fd&&reply.code==='EBADF','Foreign fd: '+JSON.stringify(reply));
        assert(reply.chdir==='ERR_WORKER_UNSUPPORTED_OPERATION','Worker chdir: '+reply.chdir);
        await probe.terminate();fs.closeSync(fd);fs.rmSync(dir,{recursive:true});
        process.chdir(process.cwd());
    "#,
  );
}

#[test]
fn node_worker_stdio_and_execve_errors() {
  run(
    r#"
        const assert=(v,m)=>{if(!v)throw Error(m)};
        const {Worker}=__omapp.worker_threads;
        const plain=new Worker('0',{eval:true});
        assert(plain.stdin===null&&plain.stdout.constructor.name==='ReadableWorkerStdio','Default stdio');
        await new Promise(resolve=>plain.on('exit',resolve));
        const worker=new Worker(`console.log('log');console.error('error');let input='';process.stdin.setEncoding('utf8').on('data',d=>input+=d).on('end',()=>process.stdout.write('got '+input))`,{eval:true,stdout:true,stderr:true,stdin:true});
        const read=stream=>new Promise(resolve=>{let text='';stream.setEncoding('utf8').on('data',d=>text+=d).on('end',()=>resolve(text))});
        const out=read(worker.stdout),err=read(worker.stderr);
        worker.stdin.write('a');worker.stdin.end('b');
        const code=await new Promise(resolve=>worker.on('exit',resolve));
        assert(code===0&&await out==='log\ngot ab'&&await err==='error\n','Worker stdio: '+JSON.stringify([code,await out,await err]));
        if(process.platform!=='win32'){
          let failed;try{process.execve('/nonexistent/omapp-execve',['x'])}catch(error){failed=error}
          assert(failed?.code==='ENOENT'&&failed.syscall==='execve'&&failed.path==='/nonexistent/omapp-execve','execve error: '+failed);
          try{process.execve('/bin/echo',['echo',1])}catch(error){failed=error}
          assert(failed.code==='ERR_INVALID_ARG_VALUE','execve args: '+failed.code);
          const probe=new Worker(`try{process.execve('/bin/echo')}catch(error){require('node:worker_threads').parentPort.postMessage(error.code)}`,{eval:true});
          assert(await new Promise(resolve=>probe.on('message',resolve))==='ERR_WORKER_UNSUPPORTED_OPERATION','execve in a worker');
        }
    "#,
  );
}

#[test]
fn page_workers_get_the_user_agent_of_their_window() {
  // The user agent is shared by all contexts with the same window ID.
  if !in_own_process() {
    return;
  }
  run_together(&[
    (
      Role::Main,
      "__omappEvent('ready'); const win = new __omapp.BrowserWindow(); win.webContents.setUserAgent('Window/' + win.id);",
    ),
    (
      Role::Renderer(1),
      r#"
        const source = "navigator.userAgentData.getHighEntropyValues(['platformVersion']).then(v => postMessage([navigator.userAgent, v.platformVersion]))";
        const worker = new Worker('data:text/javascript,' + encodeURIComponent(source));
        const [agent, version] = await new Promise((resolve, reject) => { worker.onmessage = event => resolve(event.data); worker.onerror = event => reject(event.error ?? event.message); });
        worker.terminate();
        if (navigator.userAgent !== 'Window/1' || agent !== 'Window/1' || !/^\d+\.\d+\.\d+$/.test(version)) throw Error([navigator.userAgent, agent, version].join());
      "#,
    ),
  ]);
}

// `clone-v1.json` holds IndexedDB values written by the clone codec of `main` at c61b06d. The second format is the
// JSON text of the clone codec with buffers as base64, as `main` wrote it up to the binary values. Both formats were
// stored in the first tables, with hex text keys, which the runtime moves to its tables when it opens the file.
#[test]
fn indexeddb_migrates_the_tables_and_values_of_old_formats() {
  if !in_own_process() {
    return;
  }
  run_as(
    Role::Preload(1),
    &format!(
      r#"
        const records={},fs=__omapp.fs;
        const assert=(v,m)=>{{if(!v)throw Error(m)}};
        const second={{bytes2:'{{"value":{{"r":0}},"nodes":[["view","Uint8Array",{{"r":1}},1,2],["buffer","AQID"]]}}',
          blob2:'{{"value":{{"r":0}},"nodes":[["blob","text/plain",{{"r":1}},null,null,null],["view","Uint8Array",{{"r":2}},0,3],["buffer","aGV5"]]}}',
          plain2:'{{"p":{{"a":[1,"x"],"b":null}}}}'}};
        const req=request=>new Promise((resolve,reject)=>{{request.onsuccess=()=>resolve(request.result);request.onerror=()=>reject(request.error)}});
        localStorage.setItem('folder','made');
        const folder=fs.readdirSync(process.env.OMAPP_DATA_DIR)[0],sql=new __omapp.sqlite.DatabaseSync(process.env.OMAPP_DATA_DIR+'/'+folder+'/browser.sqlite');
        sql.exec('CREATE TABLE databases (name TEXT PRIMARY KEY, version INTEGER NOT NULL);CREATE TABLE stores (db TEXT, name TEXT, options TEXT NOT NULL, PRIMARY KEY(db,name));CREATE TABLE entries (db TEXT, store TEXT, key TEXT, value TEXT NOT NULL, PRIMARY KEY(db,store,key));');
        sql.prepare('INSERT INTO databases VALUES(?,?)').run('old',1);
        sql.prepare('INSERT INTO stores VALUES(?,?,?)').run('old','values','{{"keyPath":null,"autoIncrement":false}}');
        const hex=name=>'30'+[...name].map(c=>(c.charCodeAt(0)+1).toString(16).padStart(2,'0')).join('')+'00';
        for(const [name,text] of [...Object.entries(records),...Object.entries(second)])sql.prepare('INSERT INTO entries VALUES(?,?,?,?)').run('old','values',hex(name),text);
        sql.close();
        const db=await req(indexedDB.open('old')),tx=db.transaction('values');
        assert(db.version===1&&(await req(tx.objectStore('values').getAllKeys())).length===Object.keys(records).length+3,'Records move to the new tables');
        const v={{}};for(const name of [...Object.keys(records),...Object.keys(second)])v[name]=await req(tx.objectStore('values').get(name));
        const views=v.views.map(view=>view.constructor.name+':'+view.byteOffset+':'+view.length).join();
        const got=[v.date.getTime(),v.blob.constructor.name,v.blob.type,await v.blob.text(),v.file.name,v.file.lastModified,await v.file.text(),
          v.error instanceof RangeError,v.error.message,v.error.cause.why,v.error.stack,v.map.get(1).a,v.set.has('s')&&v.set.has(3n),views,v.views[0][0],
          v.dataview.getUint8(0),v.buffer.constructor.name+':'+[...v.buffer]+':'+v.buffer.byteOffset,v.bigint,v.cycle.self===v.cycle,v.arraybuffer.byteLength,
          new Uint8Array(v.arraybuffer)[15],v.regexp.source+v.regexp.flags,Object.is(v.numbers[0],-0),Number.isNaN(v.numbers[1]),v.numbers[2],3 in v.numbers].join('|');
        const want='5|Blob|text/plain|hi|a.txt|7|yo|true|r|1|RangeError: r\n    at old|2|true|Int8Array:8:8,Uint8Array:8:8,Uint8ClampedArray:8:8,Int16Array:8:4,Uint16Array:8:4,Int32Array:8:2,Uint32Array:8:2,Float32Array:8:2,Float64Array:8:1,BigInt64Array:8:1,BigUint64Array:8:1|9|5|Uint8Array:3,4,5:2|10|true|16|16|xgi|true|true|Infinity|true';
        if(got!==want)throw Error(got);
        assert([...v.bytes2].join()+':'+v.bytes2.byteOffset+':'+v.bytes2.buffer.byteLength==='2,3:1:3'&&v.blob2.type==='text/plain'&&await v.blob2.text()==='hey','Second format buffers');
        assert(v.plain2.a.join()==='1,x'&&v.plain2.b===null,'Second format plain value');
        const writing=db.transaction('values','readwrite');writing.objectStore('values').put({{bytes:new Uint8Array([1,2,3]),blob:new Blob(['hey'])}},'binary');
        await new Promise(resolve=>writing.oncomplete=resolve);db.close();
        const check=new __omapp.sqlite.DatabaseSync(process.env.OMAPP_DATA_DIR+'/'+folder+'/browser.sqlite'),row=check.prepare('SELECT value,length(bytes) AS size FROM idb_records WHERE bytes IS NOT NULL').all();
        check.close();
        assert(row.length===1&&row[0].size===14&&!row[0].value.includes('AQID')&&!row[0].value.includes('aGV5'),'Buffers and blobs are stored as bytes: '+JSON.stringify(row));
    "#,
      std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/app/clone-v1.json"
      ))
      .unwrap()
    ),
  );
}

const IDB_HELPERS: &str = r#"
  const assert=(v,m)=>{if(!v)throw Error(m)};
  const req=request=>new Promise((resolve,reject)=>{request.onsuccess=()=>resolve(request.result);request.onerror=()=>reject(request.error)});
  const done=tx=>new Promise((resolve,reject)=>{tx.oncomplete=resolve;tx.onabort=()=>reject(tx.error)});
  const open=(name,version,upgrade)=>{const request=indexedDB.open(name,version);if(upgrade)request.onupgradeneeded=event=>upgrade(request.result,request.transaction,event);return req(request)};
  const name=error=>{try{error()}catch(caught){return caught.name}return 'none'};
  const walk=(request,step=cursor=>cursor.continue())=>new Promise((resolve,reject)=>{const out=[];request.onsuccess=()=>{const cursor=request.result;if(!cursor)return resolve(out);out.push(cursor.key+':'+cursor.primaryKey);if(step(cursor,out)===false)resolve(out)};request.onerror=()=>reject(request.error)});
  const wait=ms=>new Promise(resolve=>setTimeout(resolve,ms));
"#;

#[test]
fn indexeddb_keys_indexes_cursors_and_transactions() {
  if !in_own_process() {
    return;
  }
  run_as(
    Role::Renderer(1),
    &(IDB_HELPERS.to_owned()
      + r#"
        const log=[];
        const db=await open('lib',1,(db,tx,event)=>{
          log.push('upgrade'+event.oldVersion+'>'+event.newVersion+':'+(event instanceof IDBVersionChangeEvent)+tx.mode);
          const people=db.createObjectStore('people',{keyPath:'id',autoIncrement:true});
          people.createIndex('name','name');people.createIndex('email','email',{unique:true});
          people.createIndex('tags','tags',{multiEntry:true});people.createIndex('pair',['last','first']);
          db.createObjectStore('plain');db.createObjectStore('nested',{keyPath:'a.b'});db.createObjectStore('auto',{autoIncrement:true});
          db.createObjectStore('size',{keyPath:'text.length'});
          log.push(name(()=>db.createObjectStore('bad',{keyPath:'a b'})),name(()=>db.createObjectStore('plain')),name(()=>db.createObjectStore('x',{keyPath:'',autoIncrement:true})));
          log.push(name(()=>people.createIndex('multi',['a','b'],{multiEntry:true})),people.indexNames.length,[...db.objectStoreNames].join());
        });
        assert(log.join()==='upgrade0>1:truversionchange,SyntaxError,ConstraintError,InvalidAccessError,InvalidAccessError,4,auto,nested,people,plain,size'.replace('tru','true'),'Upgrade: '+log);
        assert(db.objectStoreNames.contains('people')&&db.objectStoreNames.item(9)===null&&db.objectStoreNames instanceof DOMStringList,'DOMStringList');
        log.length=0;
        let tx=db.transaction(['people','auto','nested','size'],'readwrite'),completed=done(tx);
        const people=tx.objectStore('people'),ids=[];
        assert(people===tx.objectStore('people')&&people.index('name')===people.index('name')&&people.keyPath==='id'&&people.autoIncrement,'Same handles');
        for(const person of [{name:'Ann',email:'a@x',tags:['x','y','x'],last:'Lee',first:'Ann'},{name:'Bob',email:'b@x',tags:['y'],last:'Kim',first:'Bob'},{id:10,name:'Cid',email:'c@x',tags:[],last:'Lee',first:'Cid'},{name:'Dee',email:'d@x',last:'Ash',first:'Dee'}])people.add(person).onsuccess=event=>ids.push(event.target.result);
        const duplicate=people.add({name:'Eve',email:'a@x'});duplicate.onerror=event=>{event.preventDefault();log.push(duplicate.error.name)};
        tx.objectStore('auto').add('one');tx.objectStore('auto').add('two',5);tx.objectStore('auto').add('three');
        tx.objectStore('nested').put({a:{b:[1,2]},v:1});tx.objectStore('size').put({text:'four'});
        log.push(name(()=>people.put({id:{}})),name(()=>people.put({name:'x'},1)),name(()=>tx.objectStore('nested').put({a:1})),name(()=>people.put({f(){}})));
        await completed;
        assert(ids.join()==='1,2,10,11','Generated keys: '+ids);
        assert(log.join()==='DataError,DataError,DataError,DataCloneError,ConstraintError','Write errors: '+log);
        tx=db.transaction(['people','auto','nested','size']);
        const store=tx.objectStore('people');
        assert((await req(store.index('name').getAllKeys())).join()==='1,2,10,11','Index order');
        assert((await req(store.index('tags').getAllKeys('y'))).join()==='1,2'&&await req(store.index('tags').count())===3,'multiEntry index');
        assert((await req(store.index('pair').getAll(IDBKeyRange.bound(['Lee',''],['Lee','￿'])))).map(p=>p.name).join()==='Ann,Cid','Compound index range');
        assert((await req(store.index('email').get('b@x'))).name==='Bob'&&await req(store.index('email').getKey('c@x'))===10,'Index get and getKey');
        assert((await req(tx.objectStore('auto').getAllKeys())).join()==='1,5,6','Key generator after an explicit key');
        assert((await req(tx.objectStore('nested').get([1,2]))).v===1&&(await req(tx.objectStore('size').get(4))).text==='four','Dotted and length key paths');
        const records=await req(store.index('name').getAllRecords({query:IDBKeyRange.lowerBound('B'),count:2,direction:'prev'}));
        assert(records.map(record=>record.key+':'+record.primaryKey+':'+record.value.email).join()==='Dee:11:d@x,Cid:10:c@x'&&records[0] instanceof IDBRecord,'getAllRecords');
        assert((await req(store.getAll({count:1,direction:'prev'})))[0].name==='Dee'&&(await req(store.getAll(null,2))).length===2,'getAll options and count');
        assert((await walk(store.index('tags').openKeyCursor(null,'nextunique'))).join()==='x:1,y:1','nextunique');
        assert((await walk(store.index('tags').openKeyCursor(null,'prevunique'))).join()==='y:1,x:1','prevunique');
        assert((await walk(store.index('tags').openCursor(null,'prev'))).join()==='y:2,y:1,x:1','prev index cursor');
        assert((await walk(store.openCursor(),cursor=>cursor.advance(2))).join()==='1:1,10:10','advance');
        assert((await walk(store.openCursor(null,'prev'),(cursor,seen)=>seen.length===1?cursor.continue(2):cursor.continue())).join()==='11:11,2:2,1:1','continue to a key backwards');
        assert((await walk(store.index('name').openCursor(),(cursor,seen)=>seen.length===1?cursor.continuePrimaryKey('Cid',10):cursor.continue())).join()==='Ann:1,Cid:10,Dee:11','continuePrimaryKey');
        const valued=store.openCursor(),keyed=store.openKeyCursor();
        await req(valued);await req(keyed);
        assert(valued.result instanceof IDBCursorWithValue&&valued.result.value.name==='Ann'&&!(keyed.result instanceof IDBCursorWithValue)&&!('value' in keyed.result),'IDBCursorWithValue');
        assert(name(()=>valued.result.continue(1))==='DataError'&&name(()=>keyed.result.update({}))==='ReadOnlyError'&&name(()=>valued.result.advance(0))==='TypeError'&&name(()=>valued.result.advance(0.5))==='TypeError','Cursor errors');
        assert((await walk(store.openCursor(),cursor=>cursor.advance(1.9))).join()==='1:1,2:2,10:10,11:11','advance() takes the integer part');
        const changed=new IDBVersionChangeEvent('versionchange',{oldVersion:'1',newVersion:'2'});
        assert(changed.oldVersion===1&&changed.newVersion===2&&new IDBVersionChangeEvent('x',null).newVersion===null,'IDBVersionChangeEvent init');
        await done(tx);
        tx=db.transaction('people','readwrite');completed=done(tx);
        const editing=tx.objectStore('people').index('name').openCursor();
        editing.onsuccess=()=>{const cursor=editing.result;if(!cursor)return;
          if(cursor.value.name==='Bob'){log.push(name(()=>cursor.update({...cursor.value,id:99})));cursor.update({...cursor.value,email:'bob@x'});}
          if(cursor.value.name==='Dee')cursor.delete();cursor.continue()};
        await completed;
        tx=db.transaction('people');
        assert(await req(tx.objectStore('people').index('email').getKey('bob@x'))===2&&await req(tx.objectStore('people').index('email').get('b@x'))===undefined&&await req(tx.objectStore('people').count())===3,'Cursor update and delete keep indexes');
        assert(log.at(-1)==='DataError','Cursor update with another key');
        log.length=0;
        tx=db.transaction('people','readwrite');
        db.onerror=event=>log.push('db:'+event.target.constructor.name+':'+event.eventPhase);tx.onerror=event=>log.push('tx:'+event.target.error.name);
        db.onabort=event=>log.push('dbabort:'+(event.target===tx));tx.onabort=()=>log.push('abort:'+tx.error.name);
        tx.objectStore('people').put({id:1,name:'Changed',email:'z'});
        const bad=tx.objectStore('people').add({id:2,name:'Twice',email:'y'});bad.onerror=()=>log.push('request:'+bad.error.name);
        const after=tx.objectStore('people').get(1);after.onerror=event=>log.push('pending:'+after.error.name);
        // As in Chrome, microtasks run after each listener, so the wait is on the last target of the event.
        await new Promise(resolve=>db.addEventListener('abort',resolve));
        assert(log.join()==='request:ConstraintError,tx:ConstraintError,db:IDBRequest:3,pending:AbortError,tx:AbortError,db:IDBRequest:3,abort:ConstraintError,dbabort:true','Error events: '+log);
        db.onerror=db.onabort=null;
        assert((await req(db.transaction('people').objectStore('people').get(1))).name==='Ann','Abort rolls back');
        tx=db.transaction('plain','readwrite');completed=done(tx);
        const plain=tx.objectStore('plain');
        await req(plain.put(1,'a'));await req(plain.put(2,'b'));
        tx.commit();assert(name(()=>plain.put(3,'c'))==='TransactionInactiveError'&&name(()=>tx.commit())==='InvalidStateError','commit()');
        await completed;
        tx=db.transaction('plain');await wait(0);
        assert(name(()=>tx.objectStore('plain').get('a'))==='TransactionInactiveError','Inactive after its task');
        assert(db.transaction('plain','readwrite',{durability:'strict'}).durability==='strict'&&name(()=>db.transaction('plain','readwrite',{durability:'fast'}))==='TypeError','durability');
        assert(name(()=>db.transaction('plain','versionchange'))==='TypeError'&&name(()=>db.transaction([]))==='InvalidAccessError'&&name(()=>db.transaction('none'))==='NotFoundError','transaction() errors');
        const order=[],first=db.transaction('plain'),second=db.transaction('plain'),writer=db.transaction('plain','readwrite'),last=db.transaction('plain');
        let tries=0;const keep=()=>first.objectStore('plain').get('a').onsuccess=()=>{if(!order.includes('r2')&&tries++<200)keep();else order.push('r1')};keep();second.objectStore('plain').get('a').onsuccess=()=>order.push('r2');
        writer.objectStore('plain').put(3,'a').onsuccess=()=>order.push('w');last.objectStore('plain').get('a').onsuccess=event=>order.push('r3:'+event.target.result);
        first.oncomplete=()=>order.push('r1done');second.oncomplete=()=>order.push('r2done');writer.oncomplete=()=>order.push('wdone');
        await done(last);
        assert(order.indexOf('r2')<order.indexOf('r1done')&&order.indexOf('w')>order.indexOf('r1done')&&order.indexOf('w')>order.indexOf('r2done')&&order.at(-1)==='r3:3','Readers run together and a writer waits: '+order);
        assert(indexedDB.cmp([1],[1,0])===-1&&indexedDB.cmp('a',1)===1&&indexedDB.cmp(new Date(1),Infinity)===1&&indexedDB.cmp(new Uint8Array([1]),'z')===1&&indexedDB.cmp([],new Uint8Array())===1&&indexedDB.cmp(-0,0)===0,'cmp order');
        assert(name(()=>indexedDB.cmp({},1))==='DataError'&&name(()=>indexedDB.cmp(NaN,1))==='DataError'&&name(()=>indexedDB.cmp([1,{}],1))==='DataError'&&name(()=>indexedDB.cmp(new Date(NaN),1))==='DataError','Invalid keys');
        const range=IDBKeyRange.bound(1,5,true);
        assert(range.lower===1&&range.lowerOpen&&!range.upperOpen&&!range.includes(1)&&range.includes(5)&&IDBKeyRange.only('a').includes('a')&&IDBKeyRange.upperBound(3).lower===undefined,'IDBKeyRange');
        assert(name(()=>IDBKeyRange.bound(2,1))==='DataError'&&name(()=>new IDBKeyRange())==='TypeError','IDBKeyRange errors');
        tx=db.transaction('plain','readwrite');completed=done(tx);
        const value={bytes:new Uint8Array([1,2,3]).subarray(1),blob:new Blob(['hello'],{type:'text/x'}),floats:new Float64Array([1.5]),date:new Date(7),map:new Map([[1,{a:2}]])};
        tx.objectStore('plain').put(value,'binary');value.bytes[0]=9;
        await completed;
        const stored=await req(db.transaction('plain').objectStore('plain').get('binary'));
        assert([...stored.bytes].join()==='2,3'&&stored.bytes.byteOffset===1&&stored.blob.type==='text/x'&&await stored.blob.text()==='hello'&&stored.floats[0]===1.5&&stored.date.getTime()===7&&stored.map.get(1).a===2,'Binary values');
        const listed=await indexedDB.databases();
        assert(listed.some(item=>item.name==='lib'&&item.version===1),'databases(): '+JSON.stringify(listed));
        log.length=0;
        const other=await open('lib');
        db.onversionchange=event=>{log.push('change:'+event.oldVersion+'>'+event.newVersion);db.close()};
        other.onversionchange=event=>log.push('other:'+event.newVersion);
        const upgrade=indexedDB.open('lib',2);upgrade.onblocked=event=>{log.push('blocked:'+event.oldVersion+'>'+event.newVersion);other.close()};
        upgrade.onupgradeneeded=event=>{log.push('upgrade');const store=upgrade.transaction.objectStore('people');store.createIndex('first','first',{unique:true});store.deleteIndex('pair');store.name='persons'};
        const second2=await req(upgrade);
        assert(log.join()==='change:1>2,other:2,blocked:1>2,upgrade'&&second2.version===2,'versionchange and blocked: '+log);
        tx=second2.transaction('persons');
        assert((await req(tx.objectStore('persons').index('first').getAllKeys())).join()==='1,2,10'&&[...tx.objectStore('persons').indexNames].join()==='email,first,name,tags','Index made on old records');
        const failing=indexedDB.open('lib',3);failing.onupgradeneeded=()=>failing.transaction.objectStore('persons').createIndex('last','last',{unique:true});
        second2.onversionchange=()=>second2.close();
        assert(await req(failing).catch(error=>error.name)==='AbortError','Unique index on equal keys aborts the upgrade');
        const reopened=await open('lib');
        assert(reopened.version===2&&!reopened.objectStoreNames.contains('people')&&[...reopened.transaction('persons').objectStore('persons').indexNames].join()==='email,first,name,tags','Aborted upgrade rolls back');
        reopened.onversionchange=()=>reopened.close();
        const deleting=indexedDB.deleteDatabase('lib'),deleted=await new Promise(resolve=>deleting.onsuccess=resolve);
        assert(deleted.oldVersion===2&&deleted.newVersion===null&&!(await indexedDB.databases()).some(item=>item.name==='lib'),'deleteDatabase');
        const fresh=await open('lib');assert(fresh.version===1&&fresh.objectStoreNames.length===0,'Deleted database is new');fresh.close();
        const lone=await open('lone',1,db=>{for(const name of ['\ud800','\ufffd','\uf8ff{','"\udc00"'])db.createObjectStore(name).createIndex('\udc00'+name,'x')});
        const loneNames=[...lone.objectStoreNames];lone.close();const lone2=await open('lone');
        assert(loneNames.length===4&&[...lone2.objectStoreNames].join()===loneNames.join()&&[...lone2.transaction('\ud800').objectStore('\ud800').indexNames].join()==='\udc00\ud800','Lone surrogate names');lone2.close();
        assert(name(()=>indexedDB.open('lib',0))==='TypeError'&&name(()=>indexedDB.open('lib',0.9))==='TypeError'&&await req(indexedDB.open('lib',1.5)).then(db=>{db.close();return db.version})===1,'Versions');
    "#),
  );
}

#[test]
fn indexeddb_connections_and_transactions_of_two_contexts() {
  if !in_own_process() {
    return;
  }
  let first = IDB_HELPERS.to_owned()
    + r#"
        const db=await open('shared',1,db=>{db.createObjectStore('a');db.createObjectStore('b')});
        const changed=new Promise(resolve=>db.onversionchange=event=>resolve(event.oldVersion+'>'+event.newVersion));
        let tx=db.transaction('a','readwrite'),count=0;const start=Date.now();
        const put=()=>{const request=tx.objectStore('a').put(count++,'k');request.onsuccess=()=>{if(Date.now()-start<150)put()}};
        put();localStorage.setItem('ready','1');
        await done(tx);localStorage.setItem('written',String(Date.now()));
        assert(await changed==='1>2','versionchange from another context');
        await wait(50);db.close();
    "#;
  let second = IDB_HELPERS.to_owned()
    + r#"
        while(!localStorage.getItem('ready'))await wait(2);
        const db=await open('shared');
        const reader=db.transaction('b');await req(reader.objectStore('b').count());
        assert(!localStorage.getItem('written'),'A reader of another store does not wait for the writer');
        const tx=db.transaction('a','readwrite');tx.objectStore('a').put('second','k');await done(tx);
        assert(localStorage.getItem('written'),'A writer waits for the writer of the other context');
        db.close();
        const upgrade=indexedDB.open('shared',2);let blocked=false;upgrade.onblocked=()=>blocked=true;
        const upgraded=await req(upgrade);
        assert(blocked&&upgraded.version===2,'Blocked until the other context closes');
        assert(await req(upgraded.transaction('a').objectStore('a').get('k'))==='second','Data of both contexts');
        upgraded.close();
    "#;
  run_together(&[(Role::Renderer(1), &first), (Role::Renderer(2), &second)]);
}

// A context asks for a commit and the process ends at once. The exit waits for the commit, so the next run has it.
#[test]
fn indexeddb_commits_finish_before_the_process_ends() {
  let write = IDB_HELPERS.to_owned()
    + r#"
        const db=await open('exit',1,db=>db.createObjectStore('a'));
        const tx=db.transaction('a','readwrite',{durability:'strict'}),store=tx.objectStore('a'),value='x'.repeat(4096);
        for(let i=0;i<1999;i++)store.put(value,i);
        const last=store.put(value,1999);tx.commit();
        await req(last);
    "#;
  let read = IDB_HELPERS.to_owned()
    + r#"
        const db=await open('exit',1);
        assert(await req(db.transaction('a').objectStore('a').count())===2000,'The commit before the exit is kept');
    "#;
  match std::env::var("OMAPP_EXIT_TEST").as_deref() {
    Ok("write") => {
      run_as(Role::Preload(1), &write);
      omapp_runtime::desktop::exit(0);
    }
    Ok("read") => return run_as(Role::Preload(1), &read),
    _ => {}
  }
  let root = tempfile::tempdir().unwrap();
  for phase in ["write", "read"] {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
      .args([
        "--exact",
        std::thread::current().name().unwrap(),
        "--nocapture",
      ])
      .env("OMAPP_EXIT_TEST", phase)
      .env("OMAPP_DATA_DIR", root.path())
      .output()
      .unwrap();
    assert!(
      output.status.success(),
      "{phase}\n{}\n{}",
      String::from_utf8_lossy(&output.stdout),
      String::from_utf8_lossy(&output.stderr)
    );
  }
}

// The commit runs off the page thread. Its `complete`, the readers after it and a delete wait for it.
#[test]
fn indexeddb_commits_off_the_page_thread() {
  if !in_own_process() {
    return;
  }
  run_as(
    Role::Renderer(1),
    &(IDB_HELPERS.to_owned()
      + r#"
        const db=await open('async',1,db=>db.createObjectStore('a'));
        for(const durability of ['default','strict']){
          const tx=db.transaction('a','readwrite',{durability});tx.objectStore('a').put(durability,'k');
          const reader=db.transaction('a');const read=req(reader.objectStore('a').get('k'));
          await done(tx);
          assert(await read===durability,'A later reader of the scope waits for the commit');
        }
        db.close();
        await req(indexedDB.deleteDatabase('async'));
        assert((await indexedDB.databases()).every(info=>info.name!=='async'),'Delete commits');
    "#),
  );
}

// Contexts cache Web Storage reads, but see the writes of other contexts at once and those of other processes in the
// next task. Another SQLite connection stands for another process.
#[test]
fn storage_reads_see_writes_of_other_contexts_and_processes() {
  if !in_own_process() {
    return;
  }
  let first = IDB_HELPERS.to_owned()
    + r#"
        assert(localStorage.getItem('k')===null&&sessionStorage.getItem('s')===null&&localStorage.length===0,'Empty');
        localStorage.setItem('ready','1');
        while(localStorage.getItem('k')===null)await wait(1);
        assert(localStorage.getItem('k')==='2'&&localStorage.length===2&&Object.keys(localStorage).join()==='ready,k','Writes of another context');
        localStorage.setItem('k','3');localStorage.removeItem('ready');
        assert(localStorage.k==='3'&&!('ready' in localStorage)&&localStorage.key(0)==='k','Own writes');
        const folder=__omapp.fs.readdirSync(process.env.OMAPP_DATA_DIR)[0];
        const other=new __omapp.sqlite.DatabaseSync(process.env.OMAPP_DATA_DIR+'/'+folder+'/local.sqlite');
        other.exec("UPDATE local SET value='4' WHERE key='k'");other.close();
        await wait(1);
        assert(localStorage.getItem('k')==='4'&&localStorage.length===1,'Writes of another process: '+localStorage.getItem('k'));
        localStorage.clear();
        assert(localStorage.length===0&&localStorage.getItem('k')===null,'Clear');
    "#;
  let second = IDB_HELPERS.to_owned()
    + r#"
        while(!localStorage.getItem('ready'))await wait(1);
        localStorage.setItem('k','2');
    "#;
  run_together(&[(Role::Preload(1), &first), (Role::Preload(2), &second)]);
}

// Another SQLite connection stands for another process that writes the file. The page waits for it and gets no error.
#[test]
fn indexeddb_waits_for_a_writer_of_another_process() {
  if !in_own_process() {
    return;
  }
  run_as(
    Role::Preload(1),
    &(IDB_HELPERS.to_owned()
      + r#"
        (await open('locked',1,db=>db.createObjectStore('a'))).close();
        const folder=__omapp.fs.readdirSync(process.env.OMAPP_DATA_DIR)[0];
        const other=new __omapp.sqlite.DatabaseSync(process.env.OMAPP_DATA_DIR+'/'+folder+'/browser.sqlite');
        const hold=()=>{other.exec('BEGIN IMMEDIATE');setTimeout(()=>other.exec('ROLLBACK'),50)};
        hold();
        const db=await open('locked',2,db=>db.createObjectStore('b'));
        assert(db.objectStoreNames.length===2,'The upgrade waits');
        hold();
        const tx=db.transaction('a','readwrite');tx.objectStore('a').put(1,'k');await done(tx);
        assert(await req(db.transaction('a').objectStore('a').get('k'))===1,'The write waits');
        db.close();
        hold();
        await req(indexedDB.deleteDatabase('locked'));
        assert((await indexedDB.databases()).every(info=>info.name!=='locked'),'The delete waits');
        other.close();
    "#),
  );
}

#[test]
fn indexeddb_works_with_dexie_idb_and_localforage() {
  if !in_own_process() {
    return;
  }
  // Dexie 4.4.7, idb 8.0.4 and localforage 1.10.0, as npm gives them.
  let source = format!(
    "{}\n{}\n{}\n{}\n{}",
    include_str!("indexeddb/dexie.min.js"),
    include_str!("indexeddb/idb.js"),
    include_str!("indexeddb/localforage.min.js"),
    IDB_HELPERS,
    r#"
        const db=new Dexie('friends');
        db.version(1).stores({friends:'++id,name,age,[name+age],*tags',notes:'&key,owner'});
        await db.friends.bulkPut([{name:'Ann',age:30,tags:['a','b']},{name:'Bob',age:25,tags:['b']},{name:'Cid',age:41,tags:[]}]);
        assert((await db.friends.where('age').between(26,50).toArray()).map(f=>f.name).join()==='Ann,Cid','Dexie between');
        assert((await db.friends.where('[name+age]').equals(['Bob',25]).first()).id===2,'Dexie compound index');
        assert(await db.friends.where('tags').equals('b').count()===2,'Dexie multiEntry');
        await db.transaction('rw',db.friends,db.notes,async()=>{await db.friends.add({name:'Dee',age:5});await db.notes.put({key:'k',owner:1})});
        const seen=[],subscription=Dexie.liveQuery(()=>db.friends.count()).subscribe(value=>seen.push(value));
        await wait(50);await db.friends.add({name:'Eve',age:1});await wait(50);subscription.unsubscribe();
        assert(seen.join()==='4,5','Dexie liveQuery: '+seen);
        db.close();
        const next=new Dexie('friends');
        next.version(1).stores({friends:'++id,name,age,[name+age],*tags',notes:'&key,owner'});
        next.version(2).stores({friends:'++id,name,age,[name+age],*tags,adult'}).upgrade(tx=>tx.table('friends').toCollection().modify(friend=>{friend.adult=friend.age>=18?1:0}));
        assert((await next.friends.where('adult').equals(1).toArray()).length===3,'Dexie upgrade');
        next.close();
        const kv=await idb.openDB('kv',1,{upgrade(db){db.createObjectStore('items',{keyPath:'id'}).createIndex('by-name','name')}});
        await kv.put('items',{id:1,name:'c'});
        const tx=kv.transaction('items','readwrite');await Promise.all([tx.store.put({id:2,name:'b'}),tx.store.put({id:3,name:'a'}),tx.done]);
        assert((await kv.getAllFromIndex('items','by-name')).map(item=>item.id).join()==='3,2,1','idb index');
        const ids=[];let cursor=await kv.transaction('items').store.openCursor();while(cursor){ids.push(cursor.key);cursor=await cursor.continue()}
        assert(ids.join()==='1,2,3'&&(await kv.get('items',2)).name==='b','idb cursor');
        kv.close();
        localforage.config({driver:localforage.INDEXEDDB,name:'forage'});await localforage.ready();
        assert(localforage.driver()===localforage.INDEXEDDB,'localforage driver: '+localforage.driver());
        await localforage.setItem('a',{x:1});await localforage.setItem('b',new Blob(['hi'],{type:'text/plain'}));
        assert((await localforage.getItem('a')).x===1&&await (await localforage.getItem('b')).text()==='hi'&&(await localforage.keys()).join()==='a,b'&&await localforage.length()===2,'localforage values');
        const visited=[];await localforage.iterate((value,key)=>{visited.push(key)});await localforage.removeItem('a');
        assert(visited.join()==='a,b'&&await localforage.getItem('a')===null,'localforage iterate and remove');
        await localforage.clear();assert(await localforage.length()===0,'localforage clear');
    "#
  );
  run_as(Role::Renderer(1), &source);
}

#[test]
fn indexeddb_upgrade_from_a_worker_closes_the_page_connection() {
  if !in_own_process() {
    return;
  }
  run_as(
    Role::Renderer(1),
    &(IDB_HELPERS.to_owned()
      + r#"
    const db=await open('w',1,db=>db.createObjectStore('s'));
    const changed=new Promise(resolve=>db.onversionchange=event=>{db.close();resolve(event.newVersion)});
    const source=`const r=indexedDB.open('w',2);r.onupgradeneeded=()=>r.result.createObjectStore('t');r.onsuccess=()=>{const tx=r.result.transaction('s','readwrite');tx.objectStore('s').put('from worker','k');tx.oncomplete=()=>postMessage('ok:'+r.result.version)};r.onerror=()=>postMessage('error:'+r.error)`;
    const worker=new Worker('data:text/javascript,'+encodeURIComponent(source));
    const message=await new Promise((resolve,reject)=>{worker.onmessage=event=>resolve(event.data);worker.onerror=event=>reject(event.error??event.message)});
    assert(message==='ok:2'&&await changed===2,'Worker: '+message);
    const again=await open('w');assert(await req(again.transaction('s').objectStore('s').get('k'))==='from worker','Worker data');
  "#),
  );
}
