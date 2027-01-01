#[path = "../../src/web/tls.rs"]
mod tls;

use omapp_runtime::{engine::LightJs, engine::Role, host::context::JsContext};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
use std::{
  io::{Read, Write},
  rc::Rc,
  sync::Arc,
  time::{Duration, Instant},
};

const CERT: &str = "-----BEGIN CERTIFICATE-----
MIIBSzCB86ADAgECAgkAt3LHU8pBrg8wCgYIKoZIzj0EAwIwFDESMBAGA1UEAwwJ
bG9jYWxob3N0MCAXDTI2MTExMjAxNTMwMVoYDzIxMjYxMDE5MDE1MzAxWjAUMRIw
EAYDVQQDDAlsb2NhbGhvc3QwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAARHjFq9
L2MZn4xtgTaB+160UtIH4gKp8idS7RN5N+EP8LznfQF0GTNfAsOyhKBTLyXyYiDW
f+zC8/P966mJZyhzoywwKjAaBgNVHREEEzARgglsb2NhbGhvc3SHBH8AAAEwDAYD
VR0TAQH/BAIwADAKBggqhkjOPQQDAgNHADBEAiAI8BawuUPY/rEEK9zX3oSQSAiQ
QlpIVn/oGHEvmwa3hQIgLXeAX9Pt1fOuGZoK57u8FdcVm3yAos05HmZjkGJl850=
-----END CERTIFICATE-----
";
const KEY: &str = "-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgYk6xRZ2i3aoL4c52
LHs+pMZ09Md+jxkRs1P9lOrFSJyhRANCAARHjFq9L2MZn4xtgTaB+160UtIH4gKp
8idS7RN5N+EP8LznfQF0GTNfAsOyhKBTLyXyYiDWf+zC8/P966mJZyhz
-----END PRIVATE KEY-----
";
// A second self-signed certificate, trusted through NODE_EXTRA_CA_CERTS.
// An X.509 v1 certificate for the key KEY.
const V1_CERT: &str = "-----BEGIN CERTIFICATE-----
MIIBCjCBsQIJAL85nFgkaXuBMAkGByqGSM49BAEwDTELMAkGA1UEAwwCdjEwIBcN
MjYxMjIwMDIwNzI3WhgPMjEyNjExMjYwMjA3MjdaMA0xCzAJBgNVBAMMAnYxMFkw
EwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAER4xavS9jGZ+MbYE2gftetFLSB+ICqfIn
Uu0TeTfhD/C8530BdBkzXwLDsoSgUy8l8mIg1n/swvPz/eupiWcoczAJBgcqhkjO
PQQBA0kAMEYCIQDyLo8iMH4nuHkrusWtl7d1sEGRXL5Yw3t1lN7g2DqrKQIhAOf1
wHRgxuO9pYvPwHp8iIPNWP47Vl2RjKN/QRcWdJZ/
-----END CERTIFICATE-----
";
const EXTRA_CERT: &str = "-----BEGIN CERTIFICATE-----
MIIBRDCB66ADAgECAgkA5j4DMucB+SkwCgYIKoZIzj0EAwIwEDEOMAwGA1UEAwwF
ZXh0cmEwIBcNMjYxMTI4MDQyODA0WhgPMjEyNjExMDQwNDI4MDRaMBAxDjAMBgNV
BAMMBWV4dHJhMFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEikdXD1jMO12Twztj
fBmofqZnROtoYncgcPoSW4gVLRaTDLVcSWnReZ5Db71cPWOSxyH6U7EEAJa2U/Vx
FuCeBqMsMCowGgYDVR0RBBMwEYIJbG9jYWxob3N0hwR/AAABMAwGA1UdEwEB/wQC
MAAwCgYIKoZIzj0EAwIDSAAwRQIgbInA0AJLRw+xyJcbHwCNxwY99Oy4vNyH3ukw
op//1LcCIQCHAOIPbb3cC0PE4m2hlfey1ZMoRNrzX5J0E6CpgKdtOw==
-----END CERTIFICATE-----
";
const EXTRA_KEY: &str = "-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgbhnI3wgp0oXMxNAg
SDhGYT/1RxQH+1BUAiNfLxrZ/SChRANCAASKR1cPWMw7XZPDO2N8Gah+pmdE62hi
dyBw+hJbiBUtFpMMtVxJadF5nkNvvVw9Y5LHIfpTsQQAlrZT9XEW4J4G
-----END PRIVATE KEY-----
";

fn run(source: &str) {
  run_as(Role::Main, source);
}

fn run_as(role: Role, source: &str) {
  static EXTRA: std::sync::Once = std::sync::Once::new();
  EXTRA.call_once(|| {
    let path = std::env::temp_dir().join(format!("omapp-http-test-{}.pem", std::process::id()));
    std::fs::write(&path, EXTRA_CERT).unwrap();
    unsafe { std::env::set_var("NODE_EXTRA_CA_CERTS", path) };
  });
  let engine = JsContext::new(LightJs::load().unwrap(), Rc::default(), role).unwrap();
  engine.eval(&format!("globalThis.result='pending';(async()=>{{{source}}})().then(()=>result='ok',e=>result=String(e)+'\\n'+e.stack);"), "http").unwrap();
  let deadline = Instant::now() + Duration::from_secs(60);
  loop {
    engine.tick().unwrap();
    let result = engine.eval("result", "test").unwrap();
    if result != "pending" {
      assert_eq!(result, "ok");
      break;
    }
    assert!(Instant::now() < deadline, "Test timed out");
    std::thread::sleep(Duration::from_millis(1));
  }
}

// An HTTPS server that answers each request with `ok` and closes. With `client`, it asks for a client certificate signed by it.
fn tls_server(cert: &str, key: &str, client: Option<&str>) -> u16 {
  let builder = tls::server();
  let builder = match client {
    Some(root) => {
      let mut roots = rustls::RootCertStore::empty();
      roots
        .add(CertificateDer::from_pem_slice(root.as_bytes()).unwrap())
        .unwrap();
      builder.with_client_cert_verifier(
        rustls::server::WebPkiClientVerifier::builder_with_provider(
          Arc::new(roots),
          tls::PROVIDER.clone(),
        )
        .build()
        .unwrap(),
      )
    }
    None => builder.with_no_client_auth(),
  };
  let config = Arc::new(
    builder
      .with_single_cert(
        vec![CertificateDer::from_pem_slice(cert.as_bytes()).unwrap()],
        PrivateKeyDer::from_pem_slice(key.as_bytes()).unwrap(),
      )
      .unwrap(),
  );
  let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
  let port = listener.local_addr().unwrap().port();
  std::thread::spawn(move || {
    for stream in listener.incoming().flatten() {
      let config = config.clone();
      std::thread::spawn(move || {
        let mut tls =
          rustls::StreamOwned::new(rustls::ServerConnection::new(config).unwrap(), stream);
        let (mut head, mut buffer) = (Vec::new(), [0; 4096]);
        while !head.ends_with(b"\r\n\r\n") {
          match tls.read(&mut buffer) {
            Ok(size @ 1..) => head.extend_from_slice(&buffer[..size]),
            _ => return,
          }
        }
        let head = String::from_utf8_lossy(&head);
        if let Some((_, key)) = head
          .lines()
          .filter_map(|line| line.split_once(':'))
          .find(|(name, _)| name.eq_ignore_ascii_case("Sec-WebSocket-Key"))
        {
          let accept =
            tokio_tungstenite::tungstenite::handshake::derive_accept_key(key.trim().as_bytes());
          let _ = write!(
            tls,
            "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
          );
        } else {
          let _ =
            tls.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
        }
        tls.conn.send_close_notify();
        let _ = tls.flush();
      });
    }
  });
  port
}

#[test]
fn requests_bind_the_source_and_select_the_address_family() {
  run(
    r#"
      const { assert, http } = __omapp, net = __omapp.module.createRequire()('net');
      const host = '127.0.0.1';
      const server = http.createServer((req, res) => res.end(String(req.socket.remotePort)));
      await new Promise(resolve => server.listen(0, host, resolve));
      const port = server.address().port;
      const get = options => new Promise((resolve, reject) => {
        http.get({ host: 'localhost', port, agent: false, ...options }, res => {
          const socket = res.socket;
          let body = '';
          res.on('data', chunk => body += chunk);
          res.on('end', () => resolve([socket.remoteFamily, socket.localAddress, socket.localPort, +body]));
        }).on('error', reject);
      });
      const [family, address, source, peer] = await get({ family: 4, localAddress: host });
      assert.deepStrictEqual([family, address, source], ['IPv4', host, peer]);
      assert.throws(() => net.connect({ port, localAddress: 'bad' }), { code: 'ERR_INVALID_IP_ADDRESS' });
      assert.throws(() => net.connect({ port, localPort: '1' }), { code: 'ERR_INVALID_ARG_TYPE' });
      const busy = await get({ host, localPort: port, localAddress: host }).catch(error => error);
      assert.deepStrictEqual([busy.syscall, busy.address, busy.port], ['bind', host, port]);
      const wrong = await get({ family: 'IPv6' }).catch(error => error);
      assert.ok(['ENOTFOUND', 'ECONNREFUSED', 'ENETUNREACH', 'EADDRNOTAVAIL'].includes(wrong.code));
      await get({ path: '/resource', createConnection: options => {
        assert.strictEqual(options.path, undefined);
        return net.connect(options);
      }, agent: undefined });
      server.close();
    "#,
  );
}

#[test]
fn http_limits_headers_and_keeps_repeated_fields() {
  run(
    r#"
      const { assert, http } = __omapp;
      const host = '127.0.0.1', uniqueHeaders = ['X-Joined'];
      assert.throws(() => http.createServer({ maxHeaderSize: -1 }), { code: 'ERR_OUT_OF_RANGE' });
      assert.throws(() => http.request({ maxHeaderSize: '1' }), { code: 'ERR_INVALID_ARG_TYPE' });
      let received;
      const server = http.createServer({ uniqueHeaders, maxHeaderSize: 256 }, (req, res) => {
        received = req.headersDistinct;
        res.setHeader('x-joined', ['a', 'b']);
        res.appendHeader('X-Other', '1');
        res.appendHeader('x-other', '2');
        res.write('ok');
        res.addTrailers({ 'X-Trailer': ['3', '4'] });
        res.end();
      });
      await new Promise(resolve => server.listen(0, host, resolve));
      const port = server.address().port;
      const get = options => new Promise((resolve, reject) => {
        http.get({ host, port, agent: false, uniqueHeaders, ...options }, res => {
          res.on('end', () => resolve(res));
          res.resume();
        }).on('error', reject);
      });
      const res = await get({ headers: { 'x-joined': ['a', 'b'], Cookie: ['a=1', 'b=2'] } });
      assert.deepStrictEqual(received['x-joined'], ['a; b']);
      assert.deepStrictEqual(received.cookie, ['a=1; b=2']);
      assert.deepStrictEqual(res.headersDistinct['x-joined'], ['a; b']);
      assert.deepStrictEqual(res.headersDistinct['x-other'], ['1', '2']);
      assert.deepStrictEqual(res.trailersDistinct['x-trailer'], ['3', '4']);
      assert.strictEqual((await get({ maxHeaderSize: 8 }).catch(error => error)).code, 'HPE_HEADER_OVERFLOW');
      assert.strictEqual((await get({ headers: { 'X-Large': 'x'.repeat(256) } })).statusCode, 431);
      server.close();
    "#,
  );
}

#[test]
fn http_write_callbacks_wait_for_the_socket() {
  run(
    r#"
      const { assert, http } = __omapp;
      const res = new http.ServerResponse({ method: 'GET' });
      const writes = [], sent = [];
      res.assignSocket({
        cork() {}, uncork() {},
        write(chunk, encoding, callback) { writes.push([String(chunk), callback]); return true; }
      });
      res.write('one', () => sent.push(1));
      res.write(Buffer.from('two'), () => sent.push(2));
      await new Promise(resolve => setImmediate(resolve));
      assert.deepStrictEqual(sent, []);
      // Both writes of the tick leave as one chunk, and their callbacks wait for that socket write.
      assert.strictEqual(writes.length, 1);
      const [data, written] = writes.pop();
      assert.ok(data.endsWith('6\r\nonetwo\r\n'));
      written();
      await new Promise(resolve => setImmediate(resolve));
      assert.deepStrictEqual(sent, [1, 2]);
    "#,
  );
}

#[test]
fn requests_send_and_read_raw_messages() {
  run(
    r#"
        const {assert,http,zlib}=__omapp,net=__omapp.module.createRequire()('net');
        const requests=[];let connections=0;
        const reply=(head,socket)=>socket.write(head.startsWith('CONNECT ')?'HTTP/1.1 200 Connection Established\r\n\r\ntunnel':head.includes(' /upgrade ')?'HTTP/1.1 101 Switching Protocols\r\nUpgrade: x\r\nConnection: Upgrade\r\n\r\nhello':head.includes(' /chunked ')?'HTTP/1.1 103 Early Hints\r\nLink: </a>\r\n\r\nHTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nTrailer: X-Sum\r\n\r\n3\r\nabc\r\n2;x=1\r\nde\r\n0\r\nX-Sum: 5\r\n\r\n':'HTTP/1.1 200 OK\r\nContent-Length: 2\r\nX-Case: Yes\r\n\r\nok');
        const raw=net.createServer(socket=>{connections++;let data='';socket.setEncoding('latin1');socket.on('data',chunk=>{data+=chunk;for(;;){
            const end=data.indexOf('\r\n\r\n');if(end<0)return;
            const head=data.slice(0,end+4),length=/content-length: (\d+)/i.exec(head)?.[1],stop=length!==undefined?end+4+ +length:/chunked/i.test(head)?data.indexOf('0\r\n\r\n',end)+5:end+4;
            if(stop<end+4||stop>data.length)return;requests.push(data.slice(0,stop));data=data.slice(stop);reply(head,socket);
        }});});
        await new Promise(resolve=>raw.listen(0,'127.0.0.1',resolve));
        const port=raw.address().port;
        const send=(options,write=req=>req.end())=>new Promise((resolve,reject)=>{const req=http.request({host:'127.0.0.1',port,...options},res=>{const chunks=[];res.on('data',chunk=>chunks.push(chunk));res.on('end',()=>resolve({req,res,body:Buffer.concat(chunks).toString()}));});req.on('error',reject);write(req);});
        let {req,res,body}=await send({path:'/a',headers:{'X-Custom-Case':'1',Host:'example.test'}});
        assert.strictEqual(requests[0],'GET /a HTTP/1.1\r\nX-Custom-Case: 1\r\nHost: example.test\r\nConnection: keep-alive\r\n\r\n');
        assert.deepStrictEqual([res.statusCode,res.rawHeaders,res.headers,body,req.reusedSocket],[200,['Content-Length','2','X-Case','Yes'],{'content-length':'2','x-case':'Yes'},'ok',false]);
        await new Promise(resolve=>setTimeout(resolve,5));
        const information=[];
        ({req,res,body}=await send({method:'POST',path:'/chunked'},req=>{req.on('information',info=>information.push(info.statusCode,info.headers.link));req.end('hi');}));
        assert.strictEqual(requests[1],`POST /chunked HTTP/1.1\r\nHost: 127.0.0.1:${port}\r\nConnection: keep-alive\r\nContent-Length: 2\r\n\r\nhi`);
        assert.deepStrictEqual([body,res.trailers,res.rawTrailers,information,req.reusedSocket,connections],['abcde',{'x-sum':'5'},['X-Sum','5'],[103,'</a>'],true,1]);
        await new Promise(resolve=>setTimeout(resolve,5));
        await send({method:'PUT',path:'/p'},req=>{req.write('a');req.write('bc');req.end();});
        assert.strictEqual(requests[2],`PUT /p HTTP/1.1\r\nHost: 127.0.0.1:${port}\r\nConnection: keep-alive\r\nTransfer-Encoding: chunked\r\n\r\n1\r\na\r\n2\r\nbc\r\n0\r\n\r\n`);
        await send({path:'/close',agent:false});
        assert.strictEqual(requests[3],`GET /close HTTP/1.1\r\nHost: 127.0.0.1:${port}\r\nConnection: close\r\n\r\n`);assert.strictEqual(connections,2);
        const switched=event=>new Promise((resolve,reject)=>{const req=http.request({host:'127.0.0.1',port,agent:false,...(event==='connect'?{method:'CONNECT',path:'a.test:443'}:{path:'/upgrade',headers:{Connection:'Upgrade',Upgrade:'x'}})});req.on(event,(res,socket,head)=>{socket.destroy();resolve([res.statusCode,String(head)]);});req.on('error',reject);req.end();});
        assert.deepStrictEqual([await switched('upgrade'),await switched('connect')],[[101,'hello'],[200,'tunnel']]);
        raw.close();for(const socket of Object.values(http.globalAgent.freeSockets).flat())socket.destroy();
        const server=http.createServer((req,res)=>{
            if(req.url==='/moved'){res.writeHead(302,{Location:'/a'});return res.end();}
            if(req.url==='/gzip'){res.setHeader('Content-Encoding','gzip');return res.end(zlib.gzipSync('hello'));}
            res.writeHead(200,{'Content-Type':'text/event-stream'});let n=0;const timer=setInterval(()=>{res.write(`data: ${n}\n\n`);if(++n===5){clearInterval(timer);res.end();}},30);
        });
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
        const base={host:'127.0.0.1',port:server.address().port};
        ({res,body}=await send({...base,path:'/moved'}));assert.deepStrictEqual([res.statusCode,res.headers.location,body],[302,'/a','']);
        const gzip=await new Promise(resolve=>http.get({...base,path:'/gzip'},res=>{const chunks=[];res.on('data',chunk=>chunks.push(chunk));res.on('end',()=>resolve([res.headers['content-encoding'],zlib.gunzipSync(Buffer.concat(chunks)).toString()]));}));
        assert.deepStrictEqual(gzip,['gzip','hello']);
        const events=await new Promise(resolve=>http.get({...base,path:'/events'},res=>{const events=[];res.setEncoding('utf8');res.on('data',chunk=>events.push(chunk));res.on('end',()=>resolve(events));}));
        assert.ok(events.length>=3,'events arrive while the server writes');assert.strictEqual(events.join(''),'data: 0\n\ndata: 1\n\ndata: 2\n\ndata: 3\n\ndata: 4\n\n');
        assert.throws(()=>http.request('https://127.0.0.1/'),{code:'ERR_INVALID_PROTOCOL',message:'Protocol "https:" not supported. Expected "http:"'});
        server.close();
    "#,
  );
}

#[test]
fn request_bodies_stream_with_backpressure() {
  run(
    r#"
        const {assert,http}=__omapp,total=32<<20,chunk=Buffer.alloc(64<<10,1);let sent=0,sentBeforeRead=-1;
        const server=http.createServer((req,res)=>setTimeout(()=>{sentBeforeRead=sent;let size=0;req.on('data',chunk=>size+=chunk.length);req.on('end',()=>res.end(String(size)));},300));
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
        const received=await new Promise((resolve,reject)=>{
            const req=http.request({host:'127.0.0.1',port:server.address().port,method:'POST'},res=>{let body='';res.on('data',chunk=>body+=chunk);res.on('end',()=>resolve(+body));});req.on('error',reject);
            const write=()=>{while(sent<total){sent+=chunk.length;if(!req.write(chunk))return req.once('drain',write);}req.end();};write();
        });
        assert.strictEqual(received,total);assert.ok(sentBeforeRead>=0&&sentBeforeRead<total/2,`the client wrote ${sentBeforeRead} bytes before the server read`);
        server.close();
    "#,
  );
}

#[test]
fn request_timeouts_reset_on_data() {
  run(
    r#"
        const {assert,http}=__omapp;
        const server=http.createServer((req,res)=>{if(req.url!=='/slow')return;let n=0;res.write('x');const timer=setInterval(()=>{res.write('x');if(++n===15){clearInterval(timer);res.end();}},30);});
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
        const port=server.address().port;let timeouts=0;
        const body=await new Promise((resolve,reject)=>{const req=http.get({host:'127.0.0.1',port,path:'/slow',timeout:300},res=>{let body='';res.on('data',chunk=>body+=chunk);res.on('end',()=>resolve(body));});req.on('timeout',()=>timeouts++);req.on('error',reject);});
        assert.deepStrictEqual([body.length,timeouts],[16,0]);
        const events=[],error=await new Promise(resolve=>{const req=http.get({host:'127.0.0.1',port,path:'/stall'});req.setTimeout(100,()=>{events.push('timeout');req.destroy();});req.on('error',resolve);req.on('close',()=>events.push('close'));});
        await new Promise(resolve=>setTimeout(resolve,5));
        assert.deepStrictEqual([error.code,error.message,events],['ECONNRESET','socket hang up',['timeout','close']]);
        server.close(()=>{});server.closeAllConnections();
    "#,
  );
}

#[test]
fn https_requests_check_certificates() {
  let plain = tls_server(CERT, KEY, None);
  let extra = tls_server(EXTRA_CERT, EXTRA_KEY, None);
  let mutual = tls_server(CERT, KEY, Some(CERT));
  run(
    &(format!("const plain={plain},extra={extra},mutual={mutual},ca=`{CERT}`,key=`{KEY}`;")
      + r#"
        const {assert,https}=__omapp;
        const get=(port,options={})=>new Promise((resolve,reject)=>https.get({host:'127.0.0.1',port,...options},res=>{let body='';res.on('data',chunk=>body+=chunk);res.on('end',()=>resolve(body));}).on('error',reject));
        assert.strictEqual(await get(plain,{ca}),'ok');
        await assert.rejects(get(plain),{code:'DEPTH_ZERO_SELF_SIGNED_CERT',message:'self-signed certificate'});
        assert.strictEqual(await get(plain,{rejectUnauthorized:false}),'ok');
        assert.strictEqual(await get(plain,{agent:new https.Agent({ca})}),'ok');
        assert.strictEqual(await get(extra),'ok','NODE_EXTRA_CA_CERTS adds a root');
        await assert.rejects(get(extra,{ca}),{code:'DEPTH_ZERO_SELF_SIGNED_CERT'});
        assert.strictEqual(await get(mutual,{ca,cert:ca,key}),'ok');
        await assert.rejects(get(mutual,{ca}));
        assert.throws(()=>https.request('http://127.0.0.1/'),{code:'ERR_INVALID_PROTOCOL',message:'Protocol "http:" not supported. Expected "https:"'});
    "#),
  );
}

#[test]
fn unreferenced_servers_and_idle_sockets_do_not_keep_scripts_alive() {
  run(
    r#"
        const {assert,http}=__omapp,server=http.createServer((req,res)=>res.end('ok'));
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
        await new Promise(resolve=>http.get(`http://127.0.0.1:${server.address().port}/`,res=>{res.resume();res.on('end',resolve);}));
        await new Promise(resolve=>setTimeout(resolve,5));
        assert.strictEqual(Object.values(http.globalAgent.freeSockets).flat().length,1);
        server.unref();const idle=__omappAlive();server.ref();const busy=__omappAlive();
        assert.deepStrictEqual([idle,busy],[false,true]);
        server.close();
    "#,
  );
}

#[test]
fn servers_check_request_timeouts_only_while_they_have_connections() {
  run(
    r#"
        const {assert,http}=__omapp,server=http.createServer((req,res)=>res.end('ok'));
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
        const before=!!server._check;let during;server.on('request',()=>during=!!server._check);
        await new Promise(resolve=>http.get({port:server.address().port,host:'127.0.0.1',agent:false},res=>{res.resume();res.on('end',resolve);}));
        await new Promise(resolve=>setTimeout(resolve,20));
        assert.deepStrictEqual([before,during,!!server._check],[false,true,false]);
        server.close();
    "#,
  );
}

#[test]
fn expect_continue_and_flushed_heads_go_out_when_the_socket_connects() {
  run(
    r#"
        const {assert,http}=__omapp,net=__omapp.module.createRequire()('net'),heads=[];
        const server=net.createServer(socket=>{let data='';socket.on('data',chunk=>{data+=chunk.toString('latin1');
            if(data.includes('\r\n\r\n')&&!socket.head){socket.head=true;heads.push(data.slice(0,data.indexOf('\r\n\r\n')));if(/expect: 100-continue/i.test(data))socket.write('HTTP/1.1 100 Continue\r\n\r\n');}
            if(data.endsWith('0\r\n\r\n'))socket.end('HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok');});});
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
        const port=server.address().port,events=[];
        const body=await new Promise((resolve,reject)=>{const req=http.request({host:'127.0.0.1',port,method:'POST',agent:false,headers:{Expect:'100-continue'}},res=>{let body='';res.on('data',chunk=>body+=chunk);res.on('end',()=>resolve(body));});
            req.on('continue',()=>{events.push('continue');req.end('data');});req.on('error',reject);});
        assert.deepStrictEqual([body,events,heads[0].includes('Expect: 100-continue')],['ok',['continue'],true]);
        const req=http.request({host:'127.0.0.1',port,method:'PUT',agent:false});req.on('error',()=>{});req.flushHeaders();
        assert.throws(()=>req.setHeader('X-Late','1'),{code:'ERR_HTTP_HEADERS_SENT'});
        while(heads.length<2)await new Promise(resolve=>setTimeout(resolve,5));
        assert.ok(heads[1].startsWith('PUT / HTTP/1.1\r\n'));req.destroy();server.close();
    "#,
  );
}

#[test]
fn agents_emit_free_and_remove_sockets_like_node() {
  run(
    r#"
        const {assert,http}=__omapp,server=http.createServer((req,res)=>res.end('ok'));
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
        const agent=new http.Agent({keepAlive:true}),seen=[];
        agent.on('free',(socket,options)=>seen.push(['free',options.host,socket._httpMessage!==null]));
        await new Promise(resolve=>http.get({host:'127.0.0.1',port:server.address().port,agent},res=>{const socket=res.socket;socket.once('free',()=>seen.push(['socket',socket._httpMessage!==null]));res.resume();res.on('end',resolve);}));
        while(!Object.keys(agent.freeSockets).length)await new Promise(resolve=>setTimeout(resolve,5));
        assert.deepStrictEqual(seen,[['free','127.0.0.1',false],['socket',false]]);
        const [name]=Object.keys(agent.freeSockets),socket=agent.freeSockets[name][0];
        // As in Node.js, removeSocket() keeps a writable free socket in the pool.
        agent.removeSocket(socket,{host:'127.0.0.1',port:server.address().port});
        assert.strictEqual(agent.freeSockets[name].length,1);socket.destroy();
        while(agent.freeSockets[name])await new Promise(resolve=>setTimeout(resolve,5));
        server.close();
    "#,
  );
}

#[test]
fn gunzip_takes_a_numeric_flush_option() {
  run(
    r#"
        const {assert,zlib}=__omapp,gunzip=zlib.createGunzip({flush:zlib.constants.Z_SYNC_FLUSH,finishFlush:zlib.constants.Z_SYNC_FLUSH});let text='';
        gunzip.on('data',chunk=>text+=chunk);await new Promise((resolve,reject)=>{gunzip.on('end',resolve);gunzip.on('error',reject);gunzip.end(zlib.gzipSync('hello'));});
        assert.strictEqual(text,'hello');
    "#,
  );
}

#[test]
fn fetch_errors_have_node_codes_in_node_contexts() {
  run(
    r#"
        const {assert,net}=__omapp,server=__omapp.http.createServer();
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));const port=server.address().port;await new Promise(resolve=>server.close(resolve));
        const error=await new Promise(resolve=>{const request=net.request(`http://127.0.0.1:${port}/`);request.on('error',resolve);request.end();});
        assert.deepStrictEqual([error.code,error.syscall,error.message],['ECONNREFUSED','connect',`connect ECONNREFUSED 127.0.0.1:${port}`]);
        const failed=await fetch(`http://127.0.0.1:${port}/`).catch(error=>error);
        assert.ok(failed instanceof TypeError);assert.deepStrictEqual([failed.cause.code,failed.cause.syscall],['ECONNREFUSED','connect']);
    "#,
  );
}

#[test]
fn responses_parse_like_llhttp_at_every_split() {
  run(
    r#"
        const {assert,http,events:{EventEmitter}}=__omapp;
        class Fake extends EventEmitter{constructor(){super();this.writable=true;this.destroyed=false;this.readableLength=0;}write(){return true;}cork(){}uncork(){}setTimeout(){return this;}resume(){}pause(){}ref(){}unref(){}setNoDelay(){}setKeepAlive(){}destroy(){if(!this.destroyed){this.destroyed=true;queueMicrotask(()=>this.emit('close'));}return this;}end(){return this.destroy();}}
        const parse=chunks=>new Promise(done=>{
            const socket=new Fake(),req=http.request({host:'x',createConnection:()=>socket},res=>{let body='';res.on('error',()=>{});res.on('data',chunk=>body+=chunk.toString('latin1'));res.on('end',()=>done(JSON.stringify([res.statusCode,res.headers,body,res.trailers])));});
            req.on('error',error=>done(error.code));req.end();
            setTimeout(()=>{for(const chunk of chunks)socket.emit('data',Buffer.from(chunk,'latin1'));},0);
        });
        const ok='HTTP/1.1 200 OK\r\n',cases=[
            [ok+'X-A: a\r\n b\r\nContent-Length: 2\r\n\r\nok','HPE_INVALID_HEADER_TOKEN'],
            [ok+'X-A : v\r\nContent-Length: 2\r\n\r\nok','HPE_INVALID_HEADER_TOKEN'],
            [ok+'X A: v\r\nContent-Length: 2\r\n\r\nok','HPE_INVALID_HEADER_TOKEN'],
            [ok+': v\r\nContent-Length: 2\r\n\r\nok','HPE_INVALID_HEADER_TOKEN'],
            [ok+'X-C: a\x00b\r\nContent-Length: 2\r\n\r\nok','HPE_INVALID_HEADER_TOKEN'],
            ['HTTP/1.1 200 OK\nContent-Length: 2\n\nok','HPE_CR_EXPECTED'],
            [ok+'Content-Length: 3\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nok\r\n0\r\n\r\n','HPE_INVALID_TRANSFER_ENCODING'],
            [ok+'Transfer-Encoding: notchunked\r\nContent-Length: 2\r\n\r\nok','HPE_INVALID_CONTENT_LENGTH'],
            [ok+'Content-Length: 2\r\nContent-Length: 2\r\n\r\nok','HPE_UNEXPECTED_CONTENT_LENGTH'],
            [ok+'Content-Length: +2\r\n\r\nok','HPE_INVALID_CONTENT_LENGTH'],
            [ok+'Content-Length: 99999999999999999999\r\n\r\nok','HPE_INVALID_CONTENT_LENGTH'],
            ['ok no status','HPE_INVALID_CONSTANT'],
            ['HTTP/2 200\r\n\r\n','HPE_INVALID_VERSION'],
            [ok+'Transfer-Encoding: chunked\r\n\r\n2x\r\nok\r\n0\r\n\r\n','HPE_INVALID_CHUNK_SIZE'],
            [ok+'Transfer-Encoding: chunked\r\n\r\n1 ; a=b\r\n!\r\n0\r\n\r\n','HPE_INVALID_CHUNK_SIZE'],
            [ok+'Transfer-Encoding: chunked\r\n\r\n2\r\nokXX0\r\n\r\n','HPE_STRICT'],
            [ok+'X-Big: '+'a'.repeat(20000)+'\r\nContent-Length: 2\r\n\r\nok','HPE_HEADER_OVERFLOW'],
            [ok+'Transfer-Encoding: chunked\r\n\r\n0\r\n'+'X-T: '.padEnd(40,'v')+'\r\n'+Array(2500).fill('X-T: v\r\n').join('')+'\r\n','HPE_HEADER_OVERFLOW'],
            ['HTTP/1.1 099 Weird\r\nContent-Length: 2\r\n\r\nok','[99,{"content-length":"2"},"ok",{}]'],
            [ok+'Transfer-Encoding: gzip, chunked\r\n\r\n2\r\nok\r\n0\r\n\r\n','[200,{"transfer-encoding":"gzip, chunked"},"ok",{}]'],
            [ok+'X-NB: a\xa0 \r\nSet-Cookie: a=1\r\nSet-Cookie: b=2\r\nContent-Type: text/plain\r\nContent-Type: text/html\r\nLocation: /a\r\nLocation: /b\r\nX-Y: 1\r\nX-Y: 2\r\nCookie: c=1\r\nCookie: d=2\r\nContent-Length: 2\r\n\r\nok',
             '[200,{"x-nb":"a ","set-cookie":["a=1","b=2"],"content-type":"text/plain","location":"/a","x-y":"1, 2","cookie":"c=1; d=2","content-length":"2"},"ok",{}]'],
            ['HTTP/1.1 103 Early Hints\r\nLink: </a>\r\n\r\n'+ok+'Transfer-Encoding: chunked\r\n\r\n3;e=1\r\nabc\r\n0a\r\n0123456789\r\n0\r\nX-T: t\r\n\r\n','[200,{"transfer-encoding":"chunked"},"abc0123456789",{"x-t":"t"}]'],
        ];
        for(const [text,expected] of cases){
            assert.strictEqual(await parse([text]),expected,JSON.stringify(text.slice(0,60)));
            const step=text.length>400?997:1;
            for(let cut=1;cut<text.length;cut+=step){const got=await parse([text.slice(0,cut),text.slice(cut)]);if(got!==expected)assert.fail(`${JSON.stringify(text.slice(0,60))} cut at ${cut}: ${got}`);}
        }
    "#,
  );
}

#[test]
fn sockets_with_bytes_after_the_response_are_not_reused() {
  run(
    r#"
        const {assert,http}=__omapp,net=__omapp.module.createRequire()('net');let connections=0;
        const server=net.createServer(socket=>{connections++;let n=0;socket.on('data',chunk=>{if(!String(chunk).includes('\r\n\r\n'))return;socket.write(n++?'HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\ngood':'HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nokEXTRA');});});
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
        const agent=new http.Agent({keepAlive:true}),get=()=>new Promise(resolve=>http.get({host:'127.0.0.1',port:server.address().port,agent},res=>{let body='';res.on('data',chunk=>body+=chunk);res.on('end',()=>resolve(body));}));
        assert.strictEqual(await get(),'ok');await new Promise(resolve=>setTimeout(resolve,20));
        assert.deepStrictEqual([await get(),connections],['ok',2]);agent.destroy();server.close();
    "#,
  );
}

#[test]
fn tls_servers_choose_contexts_by_name_and_clients_resume_sessions() {
  run(
    &(format!("const cert=`{CERT}`,key=`{KEY}`,extraCert=`{EXTRA_CERT}`,extraKey=`{EXTRA_KEY}`;")
      + r#"
        const {assert,tls}=__omapp,net=__omapp.module.createRequire()('net');
        const der=pem=>Buffer.from(pem.replace(/-----[^-]+-----|\s/g,''),'base64');
        const listen=server=>new Promise(resolve=>server.listen(0,'127.0.0.1',()=>resolve(server.address().port)));
        const get=(port,options)=>new Promise((resolve,reject)=>{const socket=tls.connect({port,host:'127.0.0.1',rejectUnauthorized:false,...options},()=>{let text='';const raw=socket.getPeerCertificate().raw;socket.on('data',data=>text+=data).on('end',()=>resolve({socket,text,raw}));}).on('error',reject);});
        const server=tls.createServer({key,cert},socket=>socket.end(String(socket.servername)));
        server.addContext('*.test',{key:extraKey,cert:extraCert});
        const port=await listen(server);
        const named=await get(port,{servername:'extra.test'}),plain=await get(port,{servername:'localhost'}),odd=await get(port,{servername:'not a name'});
        assert.deepStrictEqual([named.text,named.raw.equals(der(extraCert)),named.socket._secure.chain.length],['extra.test',true,1]);
        assert.deepStrictEqual([plain.text,plain.raw.equals(der(cert)),odd.text],['localhost',true,'false']);
        const certs=await new Promise(resolve=>{const socket=tls.connect({port,host:'127.0.0.1',servername:'localhost',ca:cert},()=>{const peer=socket.getPeerCertificate(true);resolve([socket.authorized,peer.subject.CN,peer.issuerCertificate===peer,peer.nistCurve,peer.bits,socket.getPeerX509Certificate().subject,socket.getCertificate(),socket.getX509Certificate()]);socket.destroy();});});
        assert.deepStrictEqual(certs,[true,'localhost',true,'P-256',256,'CN=localhost',{},undefined]);
        let session;
        const first=await new Promise(resolve=>{const socket=tls.connect({port,host:'127.0.0.1',rejectUnauthorized:false});socket.on('session',value=>session=value).resume().on('close',()=>resolve(socket));});
        const second=await get(port,{session});
        assert.deepStrictEqual([first.isSessionReused(),second.socket.isSessionReused()],[false,true]);
        server.close();
        const errors=[],picky=tls.createServer({key,cert,SNICallback:(name,callback)=>callback(new Error('no '+name))});
        picky.on('tlsClientError',error=>errors.push(error.message));
        await assert.rejects(get(await listen(picky),{servername:'x.test'}));
        assert.deepStrictEqual(errors,['no x.test']);
        picky.close();
        const held=net.createServer(socket=>socket.pause());
        const canceled=await new Promise(async resolve=>{const socket=net.connect(await listen(held),'127.0.0.1',()=>{socket.write(Buffer.alloc(64<<20),resolve);setTimeout(()=>socket.destroy(),50);});});
        assert.strictEqual(canceled?.code,'ECANCELED');
        held.close();
    "#),
  );
}

#[test]
fn tls_calls_check_server_identity_and_net_honors_lookup() {
  let port = tls_server(CERT, KEY, None);
  run(
    &(format!("const port={port},ca=`{CERT}`;")
      + r#"
        const {assert,https,crypto}=__omapp,net=__omapp.module.createRequire()('net');
        const get=options=>new Promise((resolve,reject)=>https.get({host:'127.0.0.1',port,ca,agent:false,...options},res=>{res.resume();res.on('end',()=>resolve('ok'));}).on('error',reject));
        let seen;
        assert.strictEqual(await get({checkServerIdentity:(host,cert)=>{seen=[host,cert.fingerprint256===crypto.createHash('sha256').update(cert.raw).digest('hex').toUpperCase().match(/../g).join(':')];}}),'ok');
        assert.deepStrictEqual(seen,['127.0.0.1',true]);
        await assert.rejects(get({checkServerIdentity:()=>Object.assign(new Error('pinned'),{code:'ERR_PIN'})}),{code:'ERR_PIN'});
        const looked=[],socket=net.connect({host:'example.test',port,lookup:(host,options,callback)=>{looked.push(host);callback(null,'127.0.0.1',4);}});
        await new Promise((resolve,reject)=>{socket.on('connect',resolve);socket.on('error',reject);});
        assert.deepStrictEqual([looked,socket.remoteAddress],[['example.test'],'127.0.0.1']);socket.destroy();
    "#),
  );
}

#[test]
fn destroyed_sockets_settle_writes_in_flight_queued_and_end() {
  run(
    r#"
      const { assert } = __omapp, net = __omapp.module.createRequire()('net');
      const settle = (socket, write) => new Promise(resolve => socket.write(...write, error => resolve(error?.code ?? null)));
      const server = net.createServer(socket => socket.pause());
      await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
      const socket = net.connect(server.address().port, '127.0.0.1');
      await new Promise(resolve => socket.on('connect', resolve));
      const results = [settle(socket, [Buffer.alloc(64 << 20)]), settle(socket, ['queued']), new Promise(resolve => socket.end(error => resolve(error?.code ?? null)))];
      await new Promise(resolve => setTimeout(resolve, 50));
      socket.destroy();
      // As in Node.js, libuv cancels the write in flight, and the stream gives that error to the queued ones.
      assert.deepStrictEqual(await Promise.all(results), ['ECANCELED', 'ECANCELED', 'ECANCELED']);
      const connecting = net.connect(server.address().port, '127.0.0.1');
      const waiting = [settle(connecting, ['first']), settle(connecting, ['second'])];
      connecting.destroy();
      assert.deepStrictEqual(await Promise.all(waiting), ['ERR_SOCKET_CLOSED_BEFORE_CONNECTION', 'ERR_SOCKET_CLOSED_BEFORE_CONNECTION']);
      server.close();
    "#,
  );
}

#[test]
fn undici_bodies_read_once() {
  run(
    r#"
      const { assert, http, undici } = __omapp;
      const server = http.createServer((req, res) => res.end('{"a":1}'));
      await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
      const { body } = await undici.request(`http://127.0.0.1:${server.address().port}/`);
      const first = body.json(), second = body.text();
      assert.deepStrictEqual(await first, { a: 1 });
      await assert.rejects(second, { name: 'TypeError', message: 'unusable' });
      await assert.rejects(body.arrayBuffer(), TypeError);
      server.close();
    "#,
  );
}

#[test]
fn large_downloads_take_buffered_bytes_in_one_event() {
  run(
    r#"
        const {assert,http}=__omapp,size=8<<20,server=http.createServer((req,res)=>res.end(Buffer.alloc(size,1)));
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
        const [bytes,events]=await new Promise(resolve=>http.get({host:'127.0.0.1',port:server.address().port,agent:false},res=>{let bytes=0,events=0;res.socket.on('data',chunk=>{bytes+=chunk.length;events++;});res.resume();res.on('end',()=>resolve([bytes,events]));}));
        assert.ok(bytes>size/2&&events<size/16384,`${events} events`);server.close();
    "#,
  );
}

#[test]
fn process_has_the_node_to_string_tag() {
  run("__omapp.assert.strictEqual(Object.prototype.toString.call(process),'[object process]');");
}

#[test]
fn url_search_params_subclasses_can_override_keys_and_entries() {
  run(
    r#"
        const {assert}=__omapp;
        class Params extends URLSearchParams{keys(){return [...new Set(super.keys())].values();}*entries(){for(const name of this.keys())yield [name,this.get(name)];}}
        assert.deepStrictEqual([...new Params([['a','1'],['a','2'],['b','3']]).entries()],[['a','1'],['b','3']]);
    "#,
  );
}

// A TLS server that counts the application bytes it gets and never answers.
fn recording_tls_server() -> (u16, Arc<std::sync::atomic::AtomicUsize>) {
  let config = Arc::new(
    tls::server()
      .with_no_client_auth()
      .with_single_cert(
        vec![CertificateDer::from_pem_slice(CERT.as_bytes()).unwrap()],
        PrivateKeyDer::from_pem_slice(KEY.as_bytes()).unwrap(),
      )
      .unwrap(),
  );
  let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
  let port = listener.local_addr().unwrap().port();
  let received = Arc::new(std::sync::atomic::AtomicUsize::new(0));
  let counter = received.clone();
  std::thread::spawn(move || {
    for stream in listener.incoming().flatten() {
      let (config, counter) = (config.clone(), counter.clone());
      std::thread::spawn(move || {
        let mut tls =
          rustls::StreamOwned::new(rustls::ServerConnection::new(config).unwrap(), stream);
        let mut buffer = [0; 4096];
        while let Ok(size @ 1..) = tls.read(&mut buffer) {
          counter.fetch_add(size, std::sync::atomic::Ordering::Relaxed);
        }
      });
    }
  });
  (port, received)
}

#[test]
fn tls_sockets_send_nothing_before_check_server_identity_passes() {
  let (pinned, received) = recording_tls_server();
  run(
    &(format!("const pinned={pinned},ca=`{CERT}`;")
      + r#"
        const {assert,https}=__omapp,tls=__omapp.module.createRequire()('tls'),pin=()=>Object.assign(new Error('pin'),{code:'ERR_PIN'});
        const error=await new Promise(resolve=>{const req=https.request({host:'127.0.0.1',port:pinned,ca,agent:false,method:'POST',headers:{Authorization:'Bearer secret'},checkServerIdentity:pin});req.on('error',resolve);req.end('body');});
        const socket=tls.connect({host:'127.0.0.1',port:pinned,ca,checkServerIdentity:pin});socket.write('secret');
        const failed=await new Promise(resolve=>socket.on('error',resolve));
        assert.deepStrictEqual([error.code,failed.code],['ERR_PIN','ERR_PIN']);
        await new Promise(resolve=>setTimeout(resolve,100));
    "#),
  );
  assert_eq!(received.load(std::sync::atomic::Ordering::Relaxed), 0);
}

#[test]
fn a_custom_check_server_identity_replaces_the_host_name_check() {
  let plain = tls_server(CERT, KEY, None);
  run(
    &(format!("const plain={plain},ca=`{CERT}`;")
      + r#"
        const {assert,https}=__omapp;
        const get=options=>new Promise((resolve,reject)=>https.get({host:'127.0.0.1',port:plain,ca,agent:false,servername:'other.test',...options},res=>{res.resume();res.on('end',()=>resolve('ok'));}).on('error',reject));
        await assert.rejects(get({}),{code:'ERR_TLS_CERT_ALTNAME_INVALID'});
        assert.strictEqual(await get({checkServerIdentity:()=>undefined}),'ok');
    "#),
  );
}

#[test]
fn brotli_bodies_decode() {
  run(
    r#"
        const {assert,http,zlib}=__omapp,text=JSON.stringify({a:'x'.repeat(1000)}),br=Buffer.from('G+8D+I3UYs0Z7tQiYXh7S6evJKktEDj0hRE=','base64');
        assert.strictEqual(zlib.brotliDecompressSync(br).toString(),text);
        const server=http.createServer((req,res)=>{res.setHeader('Content-Encoding','br');res.end(br);});
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
        const body=await new Promise((resolve,reject)=>http.get({host:'127.0.0.1',port:server.address().port},res=>{let body='';res.pipe(zlib.createBrotliDecompress()).on('data',chunk=>body+=chunk).on('end',()=>resolve(body)).on('error',reject);}));
        assert.strictEqual(body,text);
        await assert.rejects(new Promise((resolve,reject)=>zlib.brotliDecompress(Buffer.from('nope'),(error,data)=>error?reject(error):resolve(data))),{code:'Z_DATA_ERROR'});
        server.close();
    "#,
  );
}

#[test]
fn synchronous_lookup_errors_reach_the_request() {
  run(
    r#"
        const {assert,http}=__omapp;
        for(const agent of [false,undefined]){
            const events=[];
            await new Promise(resolve=>{const req=http.get({host:'my.test',port:80,agent,lookup:(host,options,callback)=>callback(Object.assign(new Error('getaddrinfo ENOTFOUND my.test'),{code:'ENOTFOUND'}))});req.on('error',error=>events.push(error.code));req.on('close',()=>{events.push('close');resolve();});});
            assert.deepStrictEqual(events,['ENOTFOUND','close']);
        }
    "#,
  );
}

#[test]
fn paused_responses_stop_reading() {
  run(
    r#"
        const {assert,http}=__omapp,net=__omapp.module.createRequire()('net'),chunk=Buffer.alloc(1<<20,1);
        const server=net.createServer(socket=>socket.once('data',()=>{socket.write('HTTP/1.1 200 OK\r\nContent-Length: '+(64<<20)+'\r\n\r\n');let n=0;const write=()=>{while(n++<64)if(!socket.write(chunk))return socket.once('drain',write);};write();socket.on('error',()=>{});}));
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
        const res=await new Promise(resolve=>http.get({host:'127.0.0.1',port:server.address().port,agent:false},res=>{res.pause();resolve(res);}));
        await new Promise(resolve=>setTimeout(resolve,500));
        assert.ok(res.socket.bytesRead<1<<20,`read ${res.socket.bytesRead} bytes ahead`);
        res.destroy();server.close();
    "#,
  );
}

#[test]
fn proxy_agents_can_rebuild_the_head() {
  run(
    r#"
        const {assert,http}=__omapp,req=http.request({host:'127.0.0.1',port:1,agent:false});req.on('error',()=>{});
        req._header=null;req.path='http://example.test/a';req._implicitHeader();
        assert.ok(req._header.startsWith('GET http://example.test/a HTTP/1.1\r\n'));req.destroy();
    "#,
  );
}

#[test]
fn web_tls_roots_follow_the_context_role() {
  let extra = tls_server(EXTRA_CERT, EXTRA_KEY, None);
  let setup = format!("const extra={extra};")
    + r#"
    const connected=()=>new Promise(resolve=>{const ws=new WebSocket('wss://127.0.0.1:'+extra);ws.onopen=()=>{resolve(true);ws.close()};ws.onerror=()=>resolve(false)});
  "#;
  let source = setup.clone()
    + r#"
        const {assert,https}=__omapp;
        assert.strictEqual(await new Promise((resolve,reject)=>https.get({host:'127.0.0.1',port:extra,agent:false},res=>{res.resume();res.on('end',()=>resolve('ok'));}).on('error',reject)),'ok');
        const failed=await fetch(`https://127.0.0.1:${extra}/`).then(()=>'trusted',error=>error.cause.message);
        assert.match(failed,/UnknownIssuer/);
        assert.strictEqual(await connected(),false);
    "#;
  run_as(Role::Preload(1), &source);
  run(
    &(setup
      + r#"
        const {assert}=__omapp;assert.strictEqual(await connected(),true);assert.strictEqual((await fetch(`https://127.0.0.1:${extra}/`)).status,200);
    "#),
  );
}

#[test]
fn brotli_streams_give_output_in_chunk_size_pieces() {
  run(
    r#"
        const {assert,zlib}=__omapp,br=Buffer.from('W5JfgV9gB2ysXbhKk8+CgEdXARh7AQ==','base64'),sizes=[];
        const stream=zlib.createBrotliDecompress({chunkSize:1024});let text='';
        stream.on('data',chunk=>{sizes.push(chunk.length);text+=chunk;});
        await new Promise((resolve,reject)=>{stream.on('end',resolve);stream.on('error',reject);stream.end(br);});
        assert.strictEqual(text,'abc'.repeat(30000)+'end');
        assert.ok(sizes.slice(0,-1).every(size=>size===1024)&&sizes.at(-1)<=1024,String(sizes.slice(0,3)));
    "#,
  );
}

#[test]
fn zstd_decodes_in_zlib_and_fetch_as_in_node() {
  run(
    r#"
        const {assert,http,zlib}=__omapp,C=zlib.constants;
        const hello=Buffer.from('28b52ffd20176500003068656c6c6f200100994b11','hex'),world=Buffer.from('28b52ffd2405290000776f726c64ef51ee66','hex');
        const large=Buffer.from('28b52ffd00505400001061610100fbff39c00202001061020010610200106102001061020010610200106103001061','hex');
        assert.deepStrictEqual([C.ZSTD_e_end,C.ZSTD_d_windowLogMax,C.ZSTD_error_checksum_wrong,C.ZSTD_DECOMPRESS],[2,100,22,11]);
        assert.strictEqual(zlib.zstdDecompressSync(Buffer.concat([hello,world])).toString(),'hello hello hello helloworld');
        const bad=Buffer.from(world);bad[bad.length-1]^=1;
        assert.throws(()=>zlib.zstdDecompressSync(bad),{code:'ZSTD_error_checksum_wrong',errno:22,message:"Restored data doesn't match checksum"});
        assert.throws(()=>zlib.zstdDecompressSync(hello.subarray(0,-3)),{code:'Z_BUF_ERROR',message:'unexpected end of file'});
        assert.throws(()=>zlib.zstdDecompressSync(large,{params:{[C.ZSTD_d_windowLogMax]:19}}),{code:'ZSTD_error_frameParameter_windowTooLarge',errno:16});
        assert.strictEqual(zlib.zstdDecompressSync(large,{params:{[C.ZSTD_d_windowLogMax]:20}}).length,1<<20);
        assert.throws(()=>zlib.zstdDecompressSync(hello,{params:{101:20}}),{code:'ERR_ZSTD_INVALID_PARAM',message:'101 is not a valid zstd parameter'});
        assert.throws(()=>zlib.zstdDecompressSync(hello,{params:{100:5}}),{code:'ERR_ZLIB_INITIALIZATION_FAILED'});
        assert.throws(()=>zlib.zstdDecompressSync(large,{maxOutputLength:5}),{code:'ERR_BUFFER_TOO_LARGE'});
        assert.throws(()=>zlib.zstdDecompressSync(Buffer.concat([hello,Buffer.from('junk')]),{rejectGarbageAfterEnd:true}),{code:'ERR_TRAILING_JUNK_AFTER_STREAM_END'});
        assert.strictEqual(zlib.zstdDecompressSync(Buffer.concat([hello,Buffer.from('junk')])).toString(),'hello hello hello hello');
        assert.throws(()=>zlib.zstdDecompressSync(Buffer.from('hello world')),{code:'ZSTD_error_prefix_unknown',errno:10});
        assert.strictEqual(zlib.zstdDecompressSync(zlib.zstdCompressSync('x')).toString(),'x');
        assert.strictEqual(zlib.zstdDecompressSync(await new Promise((resolve,reject)=>zlib.zstdCompress('x',(error,data)=>error?reject(error):resolve(data)))).toString(),'x');
        assert.strictEqual((await new Promise((resolve,reject)=>zlib.zstdDecompress(hello,(error,data)=>error?reject(error):resolve(data)))).toString(),'hello hello hello hello');
        const stream=zlib.createZstdDecompress({chunkSize:4096}),sizes=[];
        stream.on('data',chunk=>sizes.push(chunk.length));
        await new Promise((resolve,reject)=>{stream.on('end',resolve).on('error',reject);for(const byte of large)stream.write(Buffer.from([byte]));stream.end();});
        assert.ok(sizes.length===256&&sizes.every(size=>size===4096),String(sizes.length));
        const cut=await new Promise(resolve=>{const stream=zlib.createZstdDecompress();stream.on('error',resolve).resume();stream.end(hello.subarray(0,-3));});
        assert.strictEqual(cut.code,'Z_BUF_ERROR');
        let encoding;
        const server=http.createServer((req,res)=>{encoding=req.headers['accept-encoding'];res.setHeader('Content-Encoding','zstd');res.end(Buffer.concat([hello,world]));});
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
        const response=await fetch(`http://127.0.0.1:${server.address().port}/`);
        assert.deepStrictEqual([await response.text(),response.headers.get('content-encoding'),encoding],['hello hello hello helloworld',null,'gzip, zstd']);
        server.close();
    "#,
  );
}

#[test]
fn fetch_drops_data_after_the_gzip_stream() {
  run(
    r#"
        const {assert,http,zlib}=__omapp;
        const server=http.createServer((req,res)=>{res.setHeader('Content-Encoding','gzip');res.end(Buffer.concat([zlib.gzipSync('hello'),zlib.gzipSync('world'),Buffer.from('junk')]));});
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
        const response=await fetch(`http://127.0.0.1:${server.address().port}/`);
        assert.strictEqual(await response.text(),'hello');
        server.close();
    "#,
  );
}

#[test]
fn stream_options_that_are_not_functions_keep_the_defaults() {
  run(
    r#"
        const {assert,stream}=__omapp;
        for(const [Type,name] of [[stream.Readable,'read'],[stream.Readable,'destroy'],[stream.Writable,'write'],[stream.Writable,'writev'],[stream.Writable,'final'],[stream.Transform,'transform'],[stream.Transform,'flush']])
            assert.strictEqual(new Type({[name]:2})['_'+name],Type.prototype['_'+name],name);
    "#,
  );
}

#[test]
fn ws_clients_send_their_headers() {
  run(
    r#"
        const {assert,http,ws}=__omapp,server=http.createServer(),wss=new ws.WebSocketServer({server});let seen;
        wss.on('connection',(socket,req)=>{seen=req.headers['x-token'];socket.on('message',data=>socket.send(data));});
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
        const client=new ws.WebSocket(`ws://127.0.0.1:${server.address().port}/`,{headers:{'X-Token':'secret'}});
        await new Promise((resolve,reject)=>{client.on('open',()=>client.send('hi'));client.on('message',resolve);client.on('error',reject);});
        assert.strictEqual(seen,'secret');client.close();wss.close();server.close();
    "#,
  );
}

#[test]
fn https_requests_run_in_node_https_frames() {
  let plain = tls_server(CERT, KEY, None);
  run(
    &(format!("const plain={plain},ca=`{CERT}`;")
      + r#"
        const {assert,http,https}=__omapp;
        // agent-base reads its protocol from the stack, like this agent.
        const secure=()=>new Error().stack.split('\n').some(line=>line.includes('node:https:'));
        class Sniffing extends https.Agent{get protocol(){return secure()?'https:':'http:';}set protocol(_){} get defaultPort(){return secure()?443:80;}set defaultPort(_){}}
        assert.strictEqual(await new Promise((resolve,reject)=>https.get({host:'127.0.0.1',port:plain,ca,agent:new Sniffing()},res=>{res.resume();res.on('end',()=>resolve(res.statusCode));}).on('error',reject)),200);
        let seen;class Probe extends http.Agent{addRequest(req){seen=secure();req.on('error',()=>{});req.destroy();}}
        http.get({host:'127.0.0.1',port:plain,agent:new Probe()});assert.strictEqual(seen,false);
    "#),
  );
}

#[test]
fn a_listener_that_throws_keeps_the_other_events_of_its_poll() {
  run(
    r#"
        const {assert}=__omapp,net=__omapp.module.createRequire()('net'),order=[];
        const server=net.createServer(socket=>{const i=order.length/2+1;order.push('connection');process.nextTick(()=>order.push('tick'));socket.destroy();throw new Error('listener '+i);});
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
        const clients=[1,2,3].map(()=>net.connect(server.address().port,'127.0.0.1').on('error',()=>{}));
        const end=Date.now()+2000;
        while(order.length<6&&Date.now()<end)await new Promise(resolve=>setTimeout(resolve,5));
        for(const client of clients)client.destroy();
        server.close();
        assert.strictEqual(order.join(),'connection,tick,connection,tick,connection,tick');
    "#,
  );
}

#[test]
fn server_responses_have_the_node_response_api() {
  run(
    r#"
        const {assert,http}=__omapp,seen=[];
        const server=http.createServer((req,res)=>{
          seen.push(res.finished);
          res.setHeaders(new Headers([['x-a','1'],['set-cookie','a=1'],['set-cookie','b=2']]));
          res.setHeaders(new Map([['x-b','2']]));
          assert.throws(()=>res.setHeaders({}),{code:'ERR_INVALID_ARG_TYPE'});
          res.addTrailers({'x-trailer':'1'});
          assert.throws(()=>res.addTrailers({'bad name':'1'}),{code:'ERR_INVALID_HTTP_TOKEN'});
          res.writeEarlyHints({link:'</a.css>; rel=preload'},()=>seen.push('hints'));
          res.writeContinue(()=>{seen.push('continue');res.end('ok');seen.push(res.finished);});
        });
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
        const response=await fetch(`http://127.0.0.1:${server.address().port}/`);
        assert.deepStrictEqual([await response.text(),response.headers.get('x-a'),response.headers.get('x-b'),response.headers.getSetCookie()],['ok','1','2',['a=1','b=2']]);
        assert.deepStrictEqual(seen,[false,'hints','continue',true]);
        server.close();
    "#,
  );
}

#[test]
fn a_closing_connection_ignores_the_next_request() {
  run(
    r#"
      const {assert,http,stream}=__omapp,seen=[];
      const request=Buffer.from('GET / HTTP/1.1\r\n\r\n');
      const socket=new stream.Duplex({
        read(){},
        write(chunk,encoding,done){seen.push(chunk.toString().split('\r\n')[0]);done();},
        final(done){setImmediate(()=>{socket.push(request);setImmediate(done);});}
      });
      const server=http.createServer(()=>assert.fail('Missing Host'));
      server.on('clientError',error=>seen.push(error.code));
      server.emit('connection',socket);
      const closed=new Promise(resolve=>socket.once('close',resolve));
      socket.push(request);
      await closed;
      assert.deepStrictEqual(seen,['HTTP/1.1 400 Bad Request']);
    "#,
  );
}

#[test]
fn response_finish_waits_for_the_last_socket_write() {
  run(
    r#"
      const {assert,http,stream}=__omapp;
      let sent;
      const socket=new stream.Writable({write(chunk,encoding,done){sent=done;}});
      const res=new http.ServerResponse({method:'GET'});
      res.assignSocket(socket);
      const finish=new Promise(resolve=>res.once('finish',resolve));
      res.end();
      await new Promise(resolve=>setImmediate(resolve));
      assert.strictEqual(res.writableFinished,false);
      sent();
      await finish;
      assert.strictEqual(res.writableFinished,true);
    "#,
  );
}

#[test]
fn streamed_responses_with_content_length_end_with_no_error() {
  run(
    r#"
        const {assert,http}=__omapp,errors=[];
        globalThis.console={...console,error:(...args)=>errors.push(args.join(' '))};
        const server=http.createServer((req,res)=>{res.setHeader('content-length','6');res.write('abc');setTimeout(()=>res.end('def'),5);});
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
        for(let i=0;i<3;i++)assert.strictEqual(await(await fetch(`http://127.0.0.1:${server.address().port}/`)).text(),'abcdef');
        await new Promise(resolve=>setTimeout(resolve,50));
        server.close();
        assert.deepStrictEqual(errors,[]);
    "#,
  );
}

#[test]
fn vm_runs_code_in_contexts_like_node() {
  run(
    r#"
        const {assert}=__omapp,vm=__omapp.module.createRequire()('vm');
        const sandbox={x:2,list:[]};vm.createContext(sandbox);
        const r=[vm.runInContext('var y=x*21; list.push(typeof require); z=1; y',sandbox),sandbox.y,sandbox.z,sandbox.list.join(),vm.isContext(sandbox),vm.isContext({})];
        r.push(vm.runInNewContext('a+b',{a:1,b:2}),vm.runInThisContext('typeof require'),new vm.Script('x+1').runInContext(sandbox),new vm.Script('this.q=5;q',{filename:'s.js'}).runInNewContext({}));
        r.push(vm.compileFunction('return a+b+c',['a','b'],{contextExtensions:[{c:10}]})(1,2),vm.compileFunction('return x',[],{parsingContext:sandbox})());
        let e;try{vm.runInContext('throw new TypeError("t")',sandbox)}catch(error){e=[error instanceof TypeError,error.name,error.message]}r.push(e.join('/'));
        try{vm.runInContext('1',{})}catch(error){r.push(error.code)}
        try{vm.isContext(1)}catch(error){r.push(error.code)}
        assert.strictEqual(r.join('|'),'42|42|1|undefined|true|false|3|undefined|3|5|13|2|false/TypeError/t|ERR_INVALID_ARG_TYPE|ERR_INVALID_ARG_TYPE');
    "#,
  );
}

#[test]
fn brotli_compresses_on_macos_and_zlib_has_node_constants() {
  run(
    r#"
        const {assert,zlib}=__omapp,text='hello brotli '.repeat(2000);
        assert.deepStrictEqual([zlib.Z_NO_FLUSH,zlib.Z_BEST_COMPRESSION,zlib.Z_MAX_CHUNK,Object.keys(zlib).includes('Z_OK'),zlib.codes.Z_DATA_ERROR,zlib.codes[-3]],[0,9,Infinity,false,-3,'Z_DATA_ERROR']);
        if(process.platform!=='darwin'){assert.throws(()=>zlib.brotliCompressSync(text),{code:'ERR_FEATURE_UNAVAILABLE_ON_PLATFORM'});return;}
        const packed=zlib.brotliCompressSync(text,{params:{[zlib.constants.BROTLI_PARAM_QUALITY]:5}});
        assert.ok(packed.length<200&&zlib.brotliDecompressSync(packed).toString()===text,String(packed.length));
        const chunks=[],stream=zlib.createBrotliCompress();
        stream.on('data',chunk=>chunks.push(chunk));
        await new Promise((resolve,reject)=>{stream.on('end',resolve).on('error',reject);stream.write(text.slice(0,9000));stream.end(text.slice(9000));});
        assert.strictEqual(zlib.brotliDecompressSync(Buffer.concat(chunks)).toString(),text);
        assert.strictEqual(zlib.brotliDecompressSync(await new Promise((resolve,reject)=>zlib.brotliCompress(text,(error,data)=>error?reject(error):resolve(data)))).toString(),text);
    "#,
  );
}

#[test]
fn tls_and_https_servers_take_pem_keys() {
  run(
    &(format!(
      "const cert=`{CERT}`,key=Buffer.from(`{KEY}`),extraCert=`{EXTRA_CERT}`,extraKey=`{EXTRA_KEY}`,v1=`{V1_CERT}`;"
    ) + r#"
        const {assert,https,tls}=__omapp,seen=[],client=[];
        const server=tls.createServer({key,cert,ALPNProtocols:['echo']},socket=>{seen.push(socket.encrypted,socket.alpnProtocol,socket.getProtocol());socket.on('data',data=>socket.end('echo:'+data));});
        server.on('tlsClientError',error=>seen.push('client error'));
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
        const port=server.address().port;
        const reply=await new Promise((resolve,reject)=>{const socket=tls.connect({port,host:'127.0.0.1',ca:cert,ALPNProtocols:['echo']},()=>{client.push(socket.authorized,socket.alpnProtocol);socket.write('hi');});let text='';socket.on('data',data=>text+=data).on('end',()=>resolve(text)).on('error',reject);});
        assert.strictEqual(reply,'echo:hi');
        await new Promise(resolve=>{const socket=tls.connect({port,host:'127.0.0.1'});socket.on('error',()=>resolve());});
        await new Promise(resolve=>setTimeout(resolve,50));
        assert.deepStrictEqual([seen,client],[[true,'echo','TLSv1.3','client error'],[true,'echo']]);
        const wire={};tls.convertALPNProtocols(['echo'],wire);
        const info=await new Promise((resolve,reject)=>{const socket=tls.connect({port,host:'127.0.0.1',ca:cert,ALPNProtocols:wire.ALPNProtocols},()=>{const peer=socket.getPeerCertificate();resolve([socket.alpnProtocol,socket.getEphemeralKeyInfo().type,socket.isSessionReused(),tls.checkServerIdentity('localhost',peer),tls.checkServerIdentity('evil.test',peer)?.code]);socket.destroy();}).on('error',reject);});
        assert.deepStrictEqual(info,['echo','ECDH',false,undefined,'ERR_TLS_CERT_ALTNAME_INVALID']);
        server.setSecureContext({key:extraKey,cert:extraCert});
        tls.setDefaultCACertificates([extraCert]);
        assert.strictEqual(await new Promise((resolve,reject)=>{const socket=tls.connect({port,host:'127.0.0.1'},()=>{resolve(socket.authorized);socket.destroy();}).on('error',reject);}),true);
        assert.deepStrictEqual([tls.getCACertificates('extra').length,tls.getCACertificates().length,Array.isArray(tls.rootCertificates)],[1,1,true]);
        server.close();
        const old=tls.Server({key,cert:v1},socket=>socket.end('v1'));
        await new Promise(resolve=>old.listen(0,'127.0.0.1',resolve));
        assert.deepStrictEqual(await new Promise((resolve,reject)=>{const socket=tls.connect({port:old.address().port,host:'127.0.0.1',rejectUnauthorized:false},()=>socket.on('data',data=>resolve([socket.authorized,`${data}`]))).on('error',reject);}),[false,'v1']);
        await assert.rejects(new Promise((resolve,reject)=>tls.connect({port:old.address().port,host:'127.0.0.1',ca:v1},resolve).on('error',reject)));
        const raw=new (__omapp.module.createRequire()('net').Socket)(),late=tls.connect({socket:raw,rejectUnauthorized:false});
        raw.connect(old.address().port,'127.0.0.1');
        assert.strictEqual(`${await new Promise((resolve,reject)=>late.on('data',resolve).on('error',reject))}`,'v1');
        old.close();
        assert.throws(()=>tls.createServer({key:extraKey,cert:v1}),/key values mismatch/);
        const web=https.createServer({key,cert},(req,res)=>res.end(`${req.socket.encrypted} ${req.url}`));
        await new Promise(resolve=>web.listen(0,'127.0.0.1',resolve));
        const body=await new Promise((resolve,reject)=>https.get({host:'127.0.0.1',port:web.address().port,path:'/a?b',ca:cert},res=>{let text='';res.on('data',chunk=>text+=chunk).on('end',()=>resolve(text));}).on('error',reject));
        assert.strictEqual(body,'true /a?b');
        web.close();
        assert.throws(()=>tls.createServer({pfx:'x'}),{code:'ERR_FEATURE_UNAVAILABLE_ON_PLATFORM'});
        assert.throws(()=>tls.createSecureContext({key:extraKey,cert}),/key values mismatch/);
        assert.throws(()=>tls.createServer({ciphers:1}),{code:'ERR_INVALID_ARG_TYPE'});
        assert.throws(()=>tls.createSecureContext({minVersion:'x'}),{code:'ERR_TLS_INVALID_PROTOCOL_VERSION'});
        assert.throws(()=>tls.connect({port:1,servername:'127.0.0.1'}),{code:'ERR_INVALID_ARG_VALUE'});
        assert.throws(()=>tls.convertALPNProtocols(Buffer.from([2,0x61]),{}),{code:'ERR_INVALID_ARG_VALUE'});
        assert.throws(()=>{'use strict';tls.rootCertificates[0]=0;},TypeError);
    "#),
  );
}

#[test]
fn worker_threads_have_the_globals_of_node_workers() {
  run(
    r#"
        const {assert}=__omapp,{Worker}=__omapp.worker_threads;
        const probe="const r={};for(const k of ['postMessage','close','self','onmessage','localStorage','sessionStorage'])r[k]=typeof globalThis[k];sessionStorage.setItem('a','1');r.session=sessionStorage.getItem('a');require('worker_threads').parentPort.postMessage(r);";
        const worker=new Worker(probe,{eval:true});
        const seen=await new Promise((resolve,reject)=>worker.once('message',resolve).once('error',reject));
        assert.deepStrictEqual(seen,{postMessage:'undefined',close:'undefined',self:'undefined',onmessage:'undefined',localStorage:'object',sessionStorage:'object',session:'1'});
        await worker.terminate();
        const threads=__omapp.worker_threads,{perf_hooks}=__omapp;
        threads.setEnvironmentData('k',{a:1});threads.setEnvironmentData('gone',1);threads.setEnvironmentData('gone',undefined);
        const limited=new Worker("const t=require('worker_threads');t.parentPort.postMessage([t.resourceLimits,t.getEnvironmentData('k'),t.getEnvironmentData('gone')])",{eval:true,resourceLimits:{maxOldGenerationSizeMb:64}});
        const limits={maxYoungGenerationSizeMb:-1,maxOldGenerationSizeMb:64,codeRangeSizeMb:-1,stackSizeMb:4};
        assert.deepStrictEqual(limited.resourceLimits,limits);
        assert.deepStrictEqual(await new Promise(resolve=>limited.once('message',resolve)),[limits,{a:1},undefined]);
        await new Promise(resolve=>{limited.once('exit',resolve);limited.terminate();});
        assert.deepStrictEqual([limited.resourceLimits,threads.resourceLimits,threads.getEnvironmentData('k')],[{},{},{a:1}]);
        assert.deepStrictEqual(Object.keys(perf_hooks.eventLoopUtilization()),['idle','active','utilization']);
        assert.strictEqual(typeof perf_hooks.timerify,'function');
    "#,
  );
}

#[test]
fn servers_upgrade_requests_with_a_body_and_reject_smuggled_framing() {
  run(
    r#"
        const {assert,http}=__omapp,net=__omapp.module.createRequire()('net');
        const server=http.createServer({shouldUpgradeCallback:req=>req.headers.upgrade==='test'},(req,res)=>{req.resume();res.end('plain');});
        server.on('upgrade',(req,socket,head)=>{let body='';req.on('data',chunk=>body+=chunk);req.on('end',()=>socket.on('data',data=>socket.end(`${body}|${head}${data}`)));});
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
        const send=text=>new Promise(resolve=>{const socket=net.connect(server.address().port,'127.0.0.1',()=>socket.end(text));let data='';socket.on('data',chunk=>data+=chunk);socket.on('close',()=>resolve(data));});
        const upgraded=await send('POST / HTTP/1.1\r\nHost: a\r\nConnection: upgrade\r\nUpgrade: test\r\nContent-Length: 4\r\n\r\nbodyafter');
        assert.strictEqual(upgraded,'body|after');
        const other=await send('GET / HTTP/1.1\r\nHost: a\r\nConnection: upgrade, close\r\nUpgrade: other\r\n\r\n');
        assert.ok(other.endsWith('plain'));
        const smuggled=await send('POST / HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\nTransfer-Encoding: x\r\n\r\n1\r\nA\r\n0\r\n\r\n');
        assert.strictEqual(smuggled,'HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n');
        const errors=[];server.on('clientError',(error,socket)=>{errors.push([error.code,error.bytesParsed]);socket.destroy();});
        await send('GEX / HTTP/1.1\r\n\r\n');
        assert.deepStrictEqual(errors,[['HPE_INVALID_METHOD',2]]);
        server.close();
    "#,
  );
}

#[test]
fn keep_alive_agents_time_out_requests_and_drop_free_sockets_that_get_data() {
  run(
    r#"
        const {assert,http}=__omapp,net=__omapp.module.createRequire()('net');let count=0,sockets=[];
        const server=net.createServer(socket=>{sockets.push(socket);socket.on('data',()=>{if(++count===1)socket.write('HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok');});});
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
        const agent=new http.Agent({keepAlive:true}),port=server.address().port;
        await new Promise(resolve=>http.get({host:'127.0.0.1',port,agent},res=>{res.resume();res.on('end',resolve);}));
        while(!Object.keys(agent.freeSockets).length)await new Promise(resolve=>setTimeout(resolve,5));
        const [free]=Object.values(agent.freeSockets)[0];
        sockets[0].write('junk');
        await new Promise(resolve=>free.on('close',resolve));
        assert.deepStrictEqual(Object.keys(agent.freeSockets),[]);
        const error=await new Promise(resolve=>{const req=http.get({host:'127.0.0.1',port,agent,timeout:20});req.on('timeout',()=>req.destroy());req.on('error',resolve);});
        assert.strictEqual(error.code,'ECONNRESET');
        agent.destroy();for(const socket of sockets)socket.destroy();server.close();
    "#,
  );
}

#[test]
fn http_exports_validate_headers_and_mask_websocket_frames() {
  run(
    r#"
        const {assert,http}=__omapp;
        assert.deepStrictEqual([http.isValidHeaderName('x-a'),http.isValidHeaderName('a b'),http.isValidHeaderValue('a\tb'),http.isValidHeaderValue('a\nb')],[true,false,true,false]);
        const data=Buffer.from('hello'),mask=Buffer.from([1,2,3,4]),out=Buffer.alloc(5);
        http.websocketMask(data,mask,out,0,5);http.websocketUnmask(out,mask);
        assert.strictEqual(out.toString(),'hello');
        const res=new http.ServerResponse({method:'GET',headers:{}});
        assert.throws(()=>res.getHeader(1),{code:'ERR_INVALID_ARG_TYPE'});
        const message=new http.OutgoingMessage(),error=new Error('x');let errors=0;message.on('error',()=>errors++);
        message.destroy(error);await new Promise(resolve=>message.on('close',resolve));
        assert.deepStrictEqual([message.errored,errors],[error,0]);
        const event=new http.CloseEvent('close',{code:1000});
        assert.deepStrictEqual([event.code,Object.hasOwn(event,'code'),typeof Object.getOwnPropertyDescriptor(http.WebSocket.prototype,'readyState').get],[1000,false,'function']);
        assert.strictEqual(new http.MessageEvent('message',{data:1}).data,1);
    "#,
  );
}

#[test]
fn writes_of_one_tick_leave_as_one_chunk() {
  run(
    r#"
        const {assert,http}=__omapp,net=__omapp.module.createRequire()('net');
        const server=http.createServer((req,res)=>{res.writeHead(200,{'Content-Type':'text/plain'});res.write('a');res.write(Buffer.from('b'));res.end('c');});
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
        const text=await new Promise(resolve=>{const socket=net.connect(server.address().port,'127.0.0.1',()=>socket.write('GET / HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n'));let data='';socket.on('data',chunk=>data+=chunk);socket.on('close',()=>resolve(data));});
        assert.ok(text.endsWith('\r\n\r\n3\r\nabc\r\n0\r\n\r\n'),text);
        server.close();
    "#,
  );
}

#[test]
fn byob_readers_see_the_end_of_a_fetched_body() {
  run(
    r#"
      const { assert, http } = __omapp;
      const server = http.createServer((req, res) => res.end('abc'));
      await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
      const { body } = await fetch(`http://127.0.0.1:${server.address().port}/`), reader = body.getReader({ mode: 'byob' });
      let text = '', result;
      while (!(result = await reader.read(new Uint8Array(8))).done) text += new TextDecoder().decode(result.value);
      assert.deepStrictEqual([text, result.value.length], ['abc', 0]);
      server.close();
    "#,
  );
}

#[test]
fn closed_servers_and_watchers_drop_their_abort_listeners() {
  run(
    r#"
      const { assert, fs, os, events } = __omapp, net = __omapp.module.createRequire()('net'), { signal } = new AbortController();
      const server = net.createServer(), listeners = () => events.getEventListeners(signal, 'abort').length;
      await new Promise(resolve => server.listen({ port: 0, host: '127.0.0.1', signal }, resolve));
      assert.strictEqual(listeners(), 1);
      await new Promise(resolve => server.close(resolve));
      assert.strictEqual(listeners(), 0);
      const watcher = fs.watch(os.tmpdir(), { signal });
      assert.strictEqual(listeners(), 1);
      watcher.close();
      assert.strictEqual(listeners(), 0);
    "#,
  );
}

#[test]
fn tls_servers_end_handshakes_that_take_too_long() {
  run(
    &(format!("const cert=`{CERT}`,key=`{KEY}`;")
      + r#"
        const { assert, tls } = __omapp, net = __omapp.module.createRequire()('net');
        for (const sni of [false, true]) {
          let seen;
          const server = tls.createServer({
            key, cert, handshakeTimeout: sni ? 500 : 50,
            SNICallback(name, callback) { seen = name; }
          });
          const failed = new Promise(resolve => server.once('tlsClientError', (error, socket) =>
            resolve([error.code, error.message, socket.destroyed])));
          await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
          const port = server.address().port;
          const client = sni
            ? tls.connect({ host: '127.0.0.1', port, servername: 'example.test', rejectUnauthorized: false })
            : net.connect(port, '127.0.0.1');
          const closed = new Promise(resolve => client.once('close', resolve).on('error', () => {}).resume());
          const late = new Promise(resolve => setTimeout(resolve, 5000, 'no timeout'));
          assert.deepStrictEqual(await Promise.race([failed, late]), ['ERR_TLS_HANDSHAKE_TIMEOUT', 'TLS handshake timeout', true]);
          assert.strictEqual(seen, sni ? 'example.test' : undefined);
          assert.notStrictEqual(await Promise.race([closed, late]), 'no timeout');
          server.close();
        }
    "#),
  );
}

#[test]
fn undici_dispatchers_call_back_with_replies_and_errors() {
  run(
    r#"
      const { assert, http, undici } = __omapp;
      const server = http.createServer((req, res) => res.end('ok'));
      await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
      const client = new undici.Client(`http://127.0.0.1:${server.address().port}`);
      const request = () => new Promise(resolve => assert.strictEqual(client.request({ path: '/' }, (error, reply) => resolve([error, reply])), undefined));
      const [none, reply] = await request();
      assert.deepStrictEqual([none, reply.statusCode, await reply.body.text()], [null, 200, 'ok']);
      server.closeAllConnections(); await new Promise(resolve => server.close(resolve));
      const [error, missing] = await request();
      assert.ok(error instanceof Error && missing === undefined);
      await client.close();
      assert.strictEqual((await request())[0].code, 'UND_ERR_DESTROYED');
    "#,
  );
}
