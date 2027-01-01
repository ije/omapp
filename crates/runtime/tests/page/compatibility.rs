use omapp_runtime::{
  dom::Document, engine::LightJs, engine::Role, host::Host, host::context::JsContext, render::Page,
};
use std::{
  cell::RefCell,
  rc::Rc,
  time::{Duration, Instant},
};

// Values whose structured clone Chrome keeps, and a check of the clone.
const CLONE_CASES: &str = r"
  class MyError extends Error{constructor(){super('mine');this.name='MyError';}}
  const cloneCases=()=>{const shared={s:1},cycle={},buffer=new ArrayBuffer(8);cycle.self=cycle;return[[,1],new Number(-0),new String('s'),new Boolean(false),Object(10n),/a/gi,new Error('m',{cause:{x:1}}),new Error('n'),new MyError(),new TypeError('t'),new Date(NaN),new Date(5),new Map([[shared,new Set([shared])]]),10n,-0,NaN,-Infinity,new Uint16Array(buffer,2,2),new DataView(buffer,1,3),{a:shared,b:shared},cycle,'\ud800x',[undefined,null],new DOMException('d','AbortError')];};
  const cloneCheck=v=>[v[0].length,0 in v[0],v[0][1],typeof v[1],Object.is(v[1].valueOf(),-0),v[2] instanceof String&&v[2].valueOf(),v[3] instanceof Boolean&&v[3].valueOf(),typeof v[4]==='object'&&v[4].valueOf()===10n,
    v[5] instanceof RegExp&&v[5].source+v[5].flags,v[6].message,v[6].cause.x,Object.getOwnPropertyDescriptor(v[6],'cause').enumerable,Object.hasOwn(v[7],'cause'),
    v[8] instanceof MyError,v[8] instanceof Error,v[8].name,v[8].message,Object.hasOwn(v[8],'name'),v[9] instanceof TypeError,Number.isNaN(v[10].getTime()),v[11].getTime(),
    [...v[12].keys()][0]===[...v[12].values()][0].values().next().value,typeof v[13],Object.is(v[14],-0),Number.isNaN(v[15]),v[16],
    v[17] instanceof Uint16Array&&[v[17].byteOffset,v[17].length,v[17].buffer.byteLength].join('/'),v[18] instanceof DataView&&[v[18].byteOffset,v[18].byteLength].join('/'),v[17].buffer===v[18].buffer,
    v[19].a===v[19].b,v[20].self===v[20],v[21]==='\ud800x',v[22].length,0 in v[22]&&v[22][1]===null,v[23] instanceof DOMException&&v[23].name+':'+v[23].message].join();
  const cloneExpected='2,false,1,object,true,s,false,true,agi,m,1,false,false,false,true,Error,mine,false,true,true,5,true,bigint,true,true,-Infinity,2/2/8,1/3,true,true,true,true,2,true,AbortError:d';
";

fn run(source: &str) {
  let engine = JsContext::new(LightJs::load().unwrap(), Rc::default(), Role::Main).unwrap();
  engine.eval(&format!("globalThis.result='pending';(async()=>{{{source}}})().then(()=>result='ok',e=>result=String(e)+'\\n'+e.stack);"),"compatibility").unwrap();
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

#[test]
fn buffer_streams_and_files() {
  let dir = tempfile::tempdir().unwrap();
  let path = serde_json::to_string(&dir.path().join("file.txt")).unwrap();
  run(&format!(
    r#"
        const assert=(c,m)=>{{if(!c)throw Error(m)}};
        const b=Buffer.from('Hello 世界');assert(Buffer.from(b.toString('base64'),'base64').equals(b),'base64');
        const n=Buffer.alloc(8);n.writeBigUInt64LE(12345678901234n);assert(n.readBigUInt64LE()===12345678901234n,'bigint');
        const fs=__omapp.fs;await fs.promises.writeFile({path},b);assert((await fs.promises.readFile({path})).equals(b),'file');
        await fs.promises.writeFile({path},Buffer.from([0x61,0xff,0xc3,0xa9]));const texts=[await fs.promises.readFile({path},'utf8'),await fs.promises.readFile({path},{{encoding:'utf-8'}}),await new Promise(resolve=>fs.readFile({path},'utf8',(_,text)=>resolve(text))),fs.readFileSync({path},'utf8'),await fs.promises.readFile({path},'latin1')];
        assert(texts.join()==='a\ufffdé,a\ufffdé,a\ufffdé,a\ufffdé,a\xff\xc3\xa9','text files: '+texts.join());await fs.promises.writeFile({path},b);
        const handle=await fs.promises.open({path},'r');const small=Buffer.alloc(5);await handle.read(small,0,5,0);assert(small.toString()==='Hello','handle');const first=Buffer.alloc(1);await handle.read(first,0,1,null);assert(first.toString()==='H','positioned read preserves offset');await handle.close();
        const chunks=[];for await(const chunk of fs.createReadStream({path},{{highWaterMark:4}}))chunks.push(chunk);assert(Buffer.concat(chunks).equals(b),'read stream');
        const upper=new __omapp.stream.Transform({{transform(chunk,encoding,callback){{callback(null,Buffer.from(chunk.toString().toUpperCase()));}}}});
        const out=[];const sink=new __omapp.stream.Writable({{write(chunk,encoding,callback){{out.push(chunk.toString());callback();}}}});
        await __omapp.stream.promises.pipeline(__omapp.stream.Readable.from(['a','b']),upper,sink);assert(out.join('')==='AB','pipeline');
        await fs.promises.rename({path},{path}+'.moved');assert(!fs.existsSync({path}),'rename');await fs.promises.rm({path}+'.moved');
    "#
  ));
}

#[test]
fn node_buffer_matches_node() {
  run(
    r##"
        const {assert,buffer:{Buffer,transcode}}=__omapp;
        const code=(fn)=>{try{fn();return 'none';}catch(error){return error.code+' '+error.message;}};
        assert.strictEqual(Buffer.from('aGk=aGk=','base64').toString('hex'),'6869');
        assert.strictEqual(Buffer.from('a!GV s\tbG8','base64').toString(),'hello');
        assert.strictEqual(Buffer.from('-_+/','base64').toString('hex'),'fbffbf');
        assert.strictEqual(Buffer.from('hello').toString('utf8',-2,100),'hello');
        assert.strictEqual(Buffer.from('hello').toString('utf8',3,1),'');
        assert.strictEqual(Buffer.from('ab','utf-16le').toString('hex'),'61006200');
        assert.strictEqual(Buffer.from('ab','UCS-2').toString('ucs2'),'ab');
        assert.strictEqual(Buffer.from([0,0x61,0,0x62,0]).subarray(1).toString('utf16le'),'ab');
        assert.strictEqual(Buffer.from(new String('hi')).toString(),'hi');
        assert.strictEqual(Buffer.from({[Symbol.toPrimitive](){return 'xy';}}).toString(),'xy');
        assert.strictEqual(Buffer.from(new ArrayBuffer(4),'x',2).length,2);
        assert.deepStrictEqual([Buffer.isEncoding('UTF8'),Buffer.isEncoding(''),Buffer.isEncoding('utf-16-le'),Buffer.isEncoding('Binary')],[true,false,false,true]);
        assert.deepStrictEqual([Buffer.byteLength('aGVs bG8=','base64'),Buffer.byteLength('abc','hex'),Buffer.byteLength('\ud800'),Buffer.byteLength('héllo','foo')],[6,1,3,6]);
        const fake=Object.create(Buffer.prototype),sab=new SharedArrayBuffer(4),ab=new ArrayBuffer(4);
        assert.deepStrictEqual([__omapp.buffer.isLatin1('é'),__omapp.buffer.isLatin1('€'),code(()=>__omapp.buffer.isLatin1(Buffer.alloc(1))),__omapp.buffer.isAscii(ab),__omapp.buffer.isUtf8(sab),code(()=>__omapp.buffer.isUtf8('x'))],[true,false,"ERR_INVALID_ARG_TYPE The \"input\" argument must be of type string. Received an instance of Buffer",true,true,"ERR_INVALID_ARG_TYPE The \"input\" argument must be an instance of ArrayBuffer, Buffer, or TypedArray. Received type string ('x')"]);
        assert.deepStrictEqual([Buffer.stringLength(Buffer.from([0x61,0xe2,0x82])),Buffer.stringLength(ab,'hex'),Buffer.stringLength(Buffer.alloc(5),'base64'),Buffer.stringLength(Buffer.alloc(5),'base64url'),code(()=>Buffer.stringLength('x'))],[2,8,8,7,"ERR_INVALID_ARG_TYPE The \"input\" argument must be an instance of ArrayBuffer, Buffer, or TypedArray. Received type string ('x')"]);
        assert.deepStrictEqual([code(()=>Buffer.from(fake)).split(' ')[0],code(()=>fake.toString()).split(' ')[0],code(()=>Buffer.concat([fake])),Buffer.from({buffer:sab}).length,Buffer.byteLength(sab),Buffer.from(sab).length],['undefined','undefined',"ERR_INVALID_ARG_TYPE The \"list[0]\" argument must be an instance of Buffer or Uint8Array. Received an instance of Buffer",0,4,4]);
        const u16=new Uint16Array(2);Buffer.from([1,2,3]).copy(u16,1);const spoof=new Uint8Array([1,2]);Object.defineProperty(spoof,'length',{get:()=>100});
        assert.deepStrictEqual([[...new Uint8Array(u16.buffer)],Buffer.concat([spoof]).length,Buffer.from('ff').indexOf(Buffer.from('f'),1,'ucs2'),Buffer.from('aab','latin1').indexOf('ab','ucs2'),Buffer.from('héllo').utf8Slice(1,3),Buffer.alloc(2).hexWrite('abcd'),code(()=>Buffer.alloc(1).asciiWrite('ww',1,1))],[[0,1,2,3],2,-1,-1,'é',2,'ERR_BUFFER_OUT_OF_BOUNDS "length" is outside of buffer bounds']);
        assert.deepStrictEqual([code(()=>Buffer.alloc(8).writeBigInt64LE('1')),code(()=>{__omapp.buffer.INSPECT_MAX_BYTES=-1;}),(b=>b.parent===b.buffer&&b.offset===b.byteOffset)(Buffer.alloc(2)),Buffer.prototype.toLocaleString===Buffer.prototype.toString],["undefined Cannot mix BigInt and other types, use explicit conversions",'ERR_OUT_OF_RANGE The value of "INSPECT_MAX_BYTES" is out of range. It must be >= 0. Received -1',true,true]);
        const write=(size,...args)=>{const b=Buffer.alloc(size);return [b.write(...args),b.toString('hex')];};
        assert.deepStrictEqual([write(3,'é€'),write(3,'abc','utf16le'),write(2,'aGVsbG8=','base64'),write(4,'abcd',1,'latin1')],[[2,'c3a900'],[2,'610000'],[2,'6865'],[3,'00616263']]);
        const copy=Buffer.alloc(3);assert.deepStrictEqual([Buffer.from('abc').copy(copy,1.5),copy.toString('hex'),Buffer.from('ab').copy(Buffer.alloc(3),5)],[2,'006162',0]);
        assert.deepStrictEqual([Buffer.from('abcabc').indexOf('b',-2),Buffer.from('abcabc').lastIndexOf('b',-2),Buffer.from('abc').lastIndexOf(''),Buffer.from('abc').indexOf(97+256)],[4,4,3,0]);
        assert.strictEqual(Buffer.alloc(5).fill('ab',1,4).toString('hex'),'0061626100');
        assert.deepStrictEqual([Buffer.from('ffffffffff7f','hex').readIntBE(0,6),Buffer.from('0100000000ff','hex').readIntLE(0,6)],[-129,-1099511627775]);
        assert.deepStrictEqual([
          code(()=>Buffer.from('hi','foo')),code(()=>Buffer.from('hi').toString(null)),code(()=>Buffer.alloc('5')),code(()=>Buffer.alloc(2).fill('zz','hex')),
          code(()=>Buffer.alloc(2).readUInt8(2)),code(()=>Buffer.alloc(8).readUInt32LE(1.5)),code(()=>Buffer.alloc(2).writeUInt8(300)),code(()=>Buffer.alloc(8).writeUIntLE(2**49,0,6)),
          code(()=>Buffer.alloc(8).writeBigInt64LE(2n**64n)),code(()=>Buffer.alloc(8).readUIntBE(0,7)),code(()=>Buffer.alloc(0).readUInt8(0)),code(()=>Buffer.from(new ArrayBuffer(4),5)),
          code(()=>Buffer.concat(['a'])),code(()=>Buffer.alloc(2).write('a',5)),code(()=>Buffer.from(5)),code(()=>Buffer.from('abc').indexOf({})),
        ],[
          'ERR_UNKNOWN_ENCODING Unknown encoding: foo','ERR_UNKNOWN_ENCODING Unknown encoding: null',`ERR_INVALID_ARG_TYPE The "size" argument must be of type number. Received type string ('5')`,"ERR_INVALID_ARG_VALUE The argument 'value' is invalid. Received 'zz'",
          'ERR_OUT_OF_RANGE The value of "offset" is out of range. It must be >= 0 and <= 1. Received 2','ERR_OUT_OF_RANGE The value of "offset" is out of range. It must be an integer. Received 1.5','ERR_OUT_OF_RANGE The value of "value" is out of range. It must be >= 0 and <= 255. Received 300','ERR_OUT_OF_RANGE The value of "value" is out of range. It must be >= 0 and < 2 ** 48. Received 562_949_953_421_312',
          'ERR_OUT_OF_RANGE The value of "value" is out of range. It must be >= -(2n ** 63n) and < 2n ** 63n. Received 18_446_744_073_709_551_616n','ERR_OUT_OF_RANGE The value of "byteLength" is out of range. It must be >= 1 and <= 6. Received 7','ERR_BUFFER_OUT_OF_BOUNDS Attempt to access memory outside buffer bounds','ERR_BUFFER_OUT_OF_BOUNDS "offset" is outside of buffer bounds',
          `ERR_INVALID_ARG_TYPE The "list[0]" argument must be an instance of Buffer or Uint8Array. Received type string ('a')`,'ERR_OUT_OF_RANGE The value of "offset" is out of range. It must be >= 0 && <= 2. Received 5','ERR_INVALID_ARG_TYPE The first argument must be of type string or an instance of Buffer, ArrayBuffer, or Array or an Array-like Object. Received type number (5)','ERR_INVALID_ARG_TYPE The "value" argument must be one of type number or string or an instance of Buffer or Uint8Array. Received an instance of Object',
        ]);
        assert.deepStrictEqual([transcode(Buffer.from('a€é'),'utf8','ascii').toString('hex'),transcode(Buffer.from('a€é'),'utf8','latin1').toString('hex'),transcode(Buffer.from('a€é'),'utf8','ucs2').toString('hex'),transcode(Buffer.from([0xe9,0x41]),'ascii','utf8').toString('hex')],['613f3f','613fe9','6100ac20e900','efbfbd41']);
        assert.deepStrictEqual([Buffer.from('abcab').indexOf('b',-0.5),Buffer.from('abcab').lastIndexOf('a',1.5),Buffer.from('abc').indexOf('',1.5),Buffer.from('abc').indexOf(99,-0.5)],[1,0,1,2]);
        assert.strictEqual(code(()=>transcode(Buffer.from('a'),'utf8','hex')),'U_ILLEGAL_ARGUMENT_ERROR Unable to transcode Buffer [U_ILLEGAL_ARGUMENT_ERROR]');
        assert.deepStrictEqual(Buffer.copyBytesFrom(new Uint16Array([1,2,3]),1,1),Buffer.from([2,0]));
        const statics=[];for(const key in Buffer)statics.push(key);assert.ok(['from','alloc','isBuffer','byteLength','concat','of','copyBytesFrom'].every(key=>statics.includes(key)),statics.join());
        assert.deepStrictEqual([Buffer.alloc(0),Buffer.alloc(51)].map(b=>__omapp.util.inspect(b).slice(-20)),['<Buffer >',' 00 ... 1 more byte>']);
        assert.deepStrictEqual([new Buffer('abc').toString(),new Buffer('616263','hex').toString(),new Buffer(3).length,new Buffer([1,2]).join(),new Buffer({type:'Buffer',data:[7]}).join(),new Buffer(new ArrayBuffer(4),1,2).length,code(()=>new Buffer(undefined)).split(' ')[0]],['abc','abc',3,'1,2','7',2,'ERR_INVALID_ARG_TYPE']);
    "##,
  );
}

#[test]
fn node_fast_paths_match_node() {
  run(
    r##"
        const {assert,buffer:{Buffer},crypto,fs,util,os}=__omapp;
        for (const [name, size, min, max] of [['UInt8', 1, 0, 255], ['Int8', 1, -128, 127], ['UInt16', 2, 0, 65535], ['Int16', 2, -32768, 32767], ['UInt32', 4, 0, 4294967295], ['Int32', 4, -2147483648, 2147483647]])
        for (const end of size === 1 ? [''] : ['LE', 'BE']) for (const value of [min, max, 0, min + 1, max - 1, ((min + max) / 3) | 0]) {
        const b = Buffer.alloc(size + 2);
        assert.strictEqual(b[`write${name}${end}`](value, 1), size + 1);
        assert.strictEqual(new DataView(b.buffer, b.byteOffset + 1)[`get${name.replace('UInt', 'Uint')}`](0, end === 'LE'), value, name + end);
        assert.strictEqual(b[`read${name}${end}`](1), value);
        }
        assert.throws(() => Buffer.alloc(4).readUInt32LE('0'), { code: 'ERR_INVALID_ARG_TYPE' });
        assert.throws(() => Buffer.alloc(4).readInt16BE(3), { code: 'ERR_OUT_OF_RANGE' });
        assert.throws(() => Buffer.alloc(4).writeInt32LE(2 ** 31), { code: 'ERR_OUT_OF_RANGE' });
        assert.deepStrictEqual([Buffer.from('abz', 'hex'), Buffer.from('abc', 'hex'), Buffer.from('zz00', 'hex')].map(b => b.toString('hex')), ['ab', 'ab', '']);
        assert.deepStrictEqual(['aGVsbG8', 'aGVs\nbG8=', 'A', 'aGVsbG8=aGk='].map(text => Buffer.from(text, 'base64').toString()), ['hello', 'hello', '', 'hello']);
        assert.strictEqual(Buffer.from('aGVsbG8', 'base64url').toString(), 'hello');
        assert.deepStrictEqual([Buffer.from('héllo'), Buffer.from('ab\0c'), Buffer.from('ÿ', 'latin1'), Buffer.from('é', 'ascii')].map(b => b.toString('hex')), ['68c3a96c6c6f', '61620063', 'ff', 'e9']);
        const write = (size, ...args) => { const b = Buffer.alloc(size); return [b.write(...args), b.toString('hex')]; };
        assert.deepStrictEqual([write(4, 'abcdef', 1), write(4, 'aé'), write(4, 'ab', 1, 1), write(4, 'abc', 'latin1')], [[3, '00616263'], [3, '61c3a900'], [1, '00610000'], [3, '61626300']]);
        assert.deepStrictEqual([Buffer.compare(Buffer.from('ab'), Buffer.from('abc')), Buffer.compare(Buffer.from('b'), Buffer.from('abc')), Buffer.from('x'.repeat(40)).compare(Buffer.from('x'.repeat(40))), Buffer.from('ab').equals(Buffer.from('ab'))], [-1, 1, 0, true]);
        const hello = Buffer.from('hello');
        assert.deepStrictEqual([hello.subarray(-3, -1).toString(), hello.subarray(4, 2).toString(), hello.slice(1).toString(), hello.subarray(1) instanceof Buffer, hello.subarray(NaN, Infinity).length], ['ll', '', 'ello', true, 5]);
        assert.strictEqual(crypto.createHash('sha256').update('héllo').update(Buffer.from('x')).digest('hex'), crypto.createHash('sha256').update(Buffer.from('héllox')).digest('hex'));
        assert.strictEqual(crypto.createHash('md5').update('a').digest('hex'), '0cc175b9c0f1b6a831c399e269772661');
        assert.strictEqual(crypto.createHmac('sha256', 'k').update('a').digest('base64'), 'eNqRUR5nVYf1ud94vt669VYNoqu4gWLuh13N90SVHZ4=');
        assert.deepStrictEqual([crypto.timingSafeEqual(Buffer.from('ab'), Buffer.from('ab')), crypto.timingSafeEqual(Buffer.from('ab'), Buffer.from('ac'))], [true, false]);
        assert.match(crypto.randomUUID(), /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
        const random = crypto.getRandomValues(new Uint32Array(80)); assert.ok(random.some(Boolean));
        assert.strictEqual(new URL('https://me@x.y/').password, '');
        assert.throws(() => new URL('foo'), { name: 'TypeError', code: 'ERR_INVALID_URL', input: 'foo' });
        assert.throws(() => new URL('a', 'b'), { code: 'ERR_INVALID_URL', input: 'a', base: 'b' });
        assert.throws(() => { new URL('http://a').href = 'bad'; }, { code: 'ERR_INVALID_URL', input: 'bad' });
        const load = __omapp.module.createRequire(), http2 = load('node:http2'), out = [];
        assert.deepStrictEqual([http2.constants.HTTP2_HEADER_STATUS, http2.constants.HTTP2_HEADER_CONTENT_TYPE, http2.constants.HTTP2_METHOD_GET, http2.constants.HTTP_STATUS_NOT_FOUND, http2.constants.NGHTTP2_CANCEL, Object.keys(http2.constants).length], [':status', 'content-type', 'GET', 404, 8, 240]);
        assert.throws(() => http2.connect('https://x'), { code: 'ERR_FEATURE_UNAVAILABLE_ON_PLATFORM', message: 'http2.connect() is not supported' });
        assert.throws(() => load('dgram').createSocket('udp4'), { code: 'ERR_FEATURE_UNAVAILABLE_ON_PLATFORM' });
        assert.deepStrictEqual([load('inspector').url(), load('cluster').isPrimary, load('console') === console], [undefined, true, true]);
        assert.throws(() => new (load('inspector').Session)().connect(), { code: 'ERR_INSPECTOR_NOT_AVAILABLE' });
        const own = new console.Console({ stdout: { write: text => out.push('out ' + text) }, stderr: { write: text => out.push('err ' + text) } });
        own.log('a %d', 1); own.warn('b'); own.group(); own.count();
        assert.deepStrictEqual(out, ['out a 1\n', 'err b\n', 'out   default: 1\n']);
        assert.strictEqual(new URLSearchParams('a=%zz&b=%FF&c=+x').toString(), 'a=%25zz&b=%EF%BF%BD&c=+x');
        assert.strictEqual(new URLSearchParams({ q: "a b!'()~*" }).toString(), 'q=a+b%21%27%28%29%7E*');
        assert.throws(() => new URLSearchParams([['a']]), { code: 'ERR_INVALID_TUPLE' });
        assert.throws(() => URLSearchParams.prototype.get.call({}, 'a'), { code: 'ERR_INVALID_THIS' });
        assert.throws(() => new URLSearchParams().append('a'), { code: 'ERR_MISSING_ARGS' });
        const keys = new URLSearchParams('a=1&b=2').keys(); keys.next();
        assert.deepStrictEqual([util.inspect(keys), Object.prototype.toString.call(new URL('http://a')), Object.keys(URL.prototype).includes('toString')], ["URLSearchParams Iterator { 'b' }", '[object URL]', true]);
        assert.strictEqual(util.inspect({ set: new Set([1]), map: new Map([[1, 2]]), date: new Date(0), re: /x/g, nested: { a: [1] } }), "{\n  set: Set(1) { 1 },\n  map: Map(1) { 1 => 2 },\n  date: 1970-01-01T00:00:00.000Z,\n  re: /x/g,\n  nested: { a: [ 1 ] }\n}");
        const order = [];
        await new Promise(resolve => {
        setImmediate(() => { order.push('i1'); Promise.resolve().then(() => order.push('m1')); process.nextTick(() => order.push('t1')); });
        const second = setImmediate(() => order.push('i2'));
        setImmediate(() => { clearImmediate(fourth); order.push('i3'); });
        const fourth = setImmediate(() => order.push('i4'));
        setTimeout(() => { order.push('t'); queueMicrotask(() => order.push('m2')); }, 0);
        setImmediate(resolve);
        clearImmediate(second);
        });
        assert.deepStrictEqual(order.filter(item => item !== 't' && item !== 'm2'), ['i1', 't1', 'm1', 'i3']);
        const path = os.tmpdir() + '/h2o-fast-' + process.pid + '.txt', expected = Array.from({ length: 100 }, (_, i) => String(i).padStart(3, '0')).join('');
        const stream = fs.createWriteStream(path); for (let i = 0; i < 100; i++) stream.write(String(i).padStart(3, '0'));
        await new Promise(resolve => stream.end(resolve));
        assert.strictEqual(fs.readFileSync(path, 'utf8'), expected); assert.strictEqual(stream.bytesWritten, 300);
        assert.deepStrictEqual([fs.existsSync(path), fs.existsSync(path + '.missing'), fs.statSync(path).size, fs.statSync(path).isFile()], [true, false, 300, true]);
    "##,
  );
}

#[test]
fn node_path_matches_node_vectors() {
  run(
    r##"
        const {posix:P,win32:W}=__omapp.path;
        const t=f=>{try{return f();}catch(error){return 'THROW '+error.code+' '+error.message;}};
        const cases=[
        [t(()=>[P.normalize('./'),P.normalize('//a//b/'),P.normalize('a/../../b'),P.normalize(''),P.join('/a','/b','../c'),P.join('',''),P.join()]),"[\"./\",\"/a/b/\",\"../b\",\".\",\"/a/c\",\".\",\".\"]"],
        [t(()=>[P.relative('/a/b','/'),P.relative('/foo/bar','/foo/barbaz'),P.relative('/a/b/c','/a/d'),P.relative('/','/a'),P.relative('/a','/a')]),"[\"../..\",\"../barbaz\",\"../../d\",\"a\",\"\"]"],
        [t(()=>[P.dirname(''),P.dirname('//a'),P.dirname('a//b//'),P.dirname('/'),P.dirname('a')]),"[\".\",\"//\",\"a/\",\"/\",\".\"]"],
        [t(()=>[P.basename('b.txt','b.txt'),P.basename('aaa','a'),P.basename('/a/b.txt','txt'),P.basename('a//'),P.basename('/'),P.basename('a/xt/','txt')]),"[\"\",\"aa\",\"b.\",\"a\",\"\",\"xt/\"]"],
        [t(()=>[P.extname('.a.b'),P.extname('..'),P.extname('a.'),P.extname('.bashrc'),P.extname('a.b/')]),"[\".b\",\"\",\".\",\"\",\".b\"]"],
        [t(()=>[P.parse('./a.b'),P.parse('/..'),P.parse('a/b/'),P.parse('/home/u/f.txt')]),"[{\"root\":\"\",\"dir\":\".\",\"base\":\"a.b\",\"ext\":\".b\",\"name\":\"a\"},{\"root\":\"/\",\"dir\":\"/\",\"base\":\"..\",\"ext\":\".\",\"name\":\".\"},{\"root\":\"\",\"dir\":\"a\",\"base\":\"b\",\"ext\":\"\",\"name\":\"b\"},{\"root\":\"/\",\"dir\":\"/home/u\",\"base\":\"f.txt\",\"ext\":\".txt\",\"name\":\"f\"}]"],
        [t(()=>[P.format({root:'/r/',base:'b'}),P.format({dir:'d',name:'n',ext:'e'}),P.isAbsolute(''),P.toNamespacedPath('/a')]),"[\"/r/b\",\"d/n.e\",false,\"/a\"]"],
        [t(()=>[W.normalize('//a//b/'),W.normalize('C:'),W.normalize('C:a\\b'),W.normalize('C:\\a\\..\\..\\b'),W.normalize('\\\\server\\share\\a\\..'),W.normalize('CON:'),W.normalize('ab:'),W.normalize('c:/x/y'),W.normalize('\\\\?\\C:\\a'),W.normalize('./')]),"[\"\\\\\\\\a\\\\b\\\\\",\"C:.\",\"C:a\\\\b\",\"C:\\\\b\",\"\\\\\\\\server\\\\share\\\\\",\".\\\\CON:.\",\".\\\\ab:\",\"c:\\\\x\\\\y\",\"\\\\\\\\?\\\\C:\\\\a\",\".\\\\\"]"],
        [t(()=>[W.resolve('C:\\a','\\b'),W.resolve('C:\\a','D:\\b','c'),W.resolve('\\\\?\\C:\\a','//'),W.resolve('\\\\server\\share','..\\x')]),"[\"C:\\\\b\",\"D:\\\\b\\\\c\",\"\\\\\\\\?\\\\\",\"\\\\\\\\server\\\\share\\\\x\"]"],
        [t(()=>[W.join('C:','a'),W.join('\\\\server\\share','x'),W.join('CON:','a/b/'),W.join('a\\','\\b'),W.join('//server','share')]),"[\"C:\\\\a\",\"\\\\\\\\server\\\\share\\\\x\",\"CON:\\\\a\\\\b\\\\\",\"a\\\\b\",\"\\\\\\\\server\\\\share\\\\\"]"],
        [t(()=>[W.dirname('C:a'),W.dirname('C:'),W.dirname('\\\\server\\share'),W.dirname('\\\\server\\share\\x'),W.dirname('C:\\')]),"[\"C:\",\"C:\",\"\\\\\\\\server\\\\share\",\"\\\\\\\\server\\\\share\\\\\",\"C:\\\\\"]"],
        [t(()=>[W.basename('C:'),W.basename('C:a'),W.basename('C:\\a\\b.txt','.txt'),W.extname('C:.txt'),W.isAbsolute('C:a'),W.isAbsolute('//server')]),"[\"\",\"a\",\"b\",\"\",false,true]"],
        [t(()=>[W.relative('C:\\a\\B','c:\\a\\b\\c'),W.relative('C:\\a','D:\\b'),W.relative('\\\\s\\h\\a','\\\\s\\h\\b'),W.toNamespacedPath('C:\\a'),W.toNamespacedPath('\\\\server\\share\\a')]),"[\"c\",\"D:\\\\b\",\"..\\\\b\",\"\\\\\\\\?\\\\C:\\\\a\",\"\\\\\\\\?\\\\UNC\\\\server\\\\share\\\\a\"]"],
        [t(()=>[W.parse('C:'),W.parse('\\\\server\\share\\x.y'),W.parse('C:\\path\\dir\\file.txt')]),"[{\"root\":\"C:\",\"dir\":\"C:\",\"base\":\"\",\"ext\":\"\",\"name\":\"\"},{\"root\":\"\\\\\\\\server\\\\share\\\\\",\"dir\":\"\\\\\\\\server\\\\share\\\\\",\"base\":\"x.y\",\"ext\":\".y\",\"name\":\"x\"},{\"root\":\"C:\\\\\",\"dir\":\"C:\\\\path\\\\dir\",\"base\":\"file.txt\",\"ext\":\".txt\",\"name\":\"file\"}]"],
        [t(()=>P.join('a',1)),"\"THROW ERR_INVALID_ARG_TYPE The \\\"path\\\" argument must be of type string. Received type number (1)\""],
        [t(()=>P.basename(null)),"\"THROW ERR_INVALID_ARG_TYPE The \\\"path\\\" argument must be of type string. Received null\""],
        [t(()=>[W.relative('c:\\a\\İ','c:\\a\\İ\\test.txt'),W.relative('c:\\i̇\\a\\İ','c:\\İ\\b\\İ\\test.txt'),(c=>{process.cwd=()=>'';try{return P.resolve();}finally{process.cwd=c;}})(process.cwd)]),"[\"test.txt\",\"..\\\\..\\\\b\\\\İ\\\\test.txt\",\".\"]"],
        [t(()=>[W.relative('/rx','/rİ'),W.relative('C:\\İ\\a','C:\\İ\\a\\b'),W.relative('C:\\İ\\a\\b','C:\\İ')]),"[\"..\\\\rİ\",\"b\",\"..\\\\..\"]"],
        [t(()=>W.resolve('a',{})),"\"THROW ERR_INVALID_ARG_TYPE The \\\"paths[1]\\\" argument must be of type string. Received an instance of Object\""],
        [t(()=>P.format(null)),"\"THROW ERR_INVALID_ARG_TYPE The \\\"pathObject\\\" argument must be of type object. Received null\""]
        
        ];
        cases.forEach(([actual,expected],index)=>{if(JSON.stringify(actual)!==expected)throw Error(`case ${index}: ${JSON.stringify(actual)} !== ${expected}`);});
    "##,
  );
}

#[test]
fn node_string_decoder_url_querystring_and_util_match_node() {
  run(
    r##"
        const {string_decoder:{StringDecoder},util,url,querystring:qs,buffer:{Buffer}}=__omapp;
        const show=(d,parts)=>[...parts.map(p=>p===null?d.end():d.write(Buffer.from(p))),d.lastNeed,d.lastTotal,d.lastChar.toString('hex')];
        const t=f=>{try{return f();}catch(error){return 'THROW '+error.code+' '+error.message;}};
        const cases=[
        [t(()=>show(new StringDecoder('utf8'),[[0xe2],[0x82]])),"[\"\",\"\",1,3,\"e2820000\"]"],
        [t(()=>show(new StringDecoder('utf8'),[[0xff,0xe2],null])),"[\"�\",\"�\",0,0,\"e2000000\"]"],
        [t(()=>show(new StringDecoder('utf8'),[[0xf0,0x9f,0x98,0x80,0xf0],[0x9f,0x98],[0x81,0x61]])),"[\"😀\",\"\",\"😁a\",0,0,\"f09f9881\"]"],
        [t(()=>show(new StringDecoder('utf8'),[[0x80,0x80],[0xc3],[0x28]])),"[\"��\",\"\",\"�(\",0,0,\"c3000000\"]"],
        [t(()=>show(new StringDecoder('utf16le'),[[0x3d],[0xd8,0x00],[0xde],null])),"[\"\",\"\\ud83d\",\"\\ude00\",\"\",0,0,\"00de0000\"]"],
        [t(()=>show(new StringDecoder('utf16le'),[[0x3d,0xd8],null])),"[\"\",\"\\ud83d\",0,0,\"3dd80000\"]"],
        [t(()=>show(new StringDecoder('ucs2'),[[0x3d,0xd8,0x00],[0xde,0x61],[0x00]])),"[\"\\ud83d\",\"\\ude00\",\"a\",0,0,\"61000000\"]"],
        [t(()=>show(new StringDecoder('base64'),[[1],[2,3,4],null])),"[\"\",\"AQID\",\"BA==\",0,0,\"04020300\"]"],
        [t(()=>show(new StringDecoder('base64url'),[[0xfb,0xff],null])),"[\"\",\"-_8\",0,0,\"fbff0000\"]"],
        [t(()=>show(new StringDecoder('hex'),[[1],[0xab]])),"[\"01\",\"ab\",0,0,\"00000000\"]"],
        [t(()=>show(new StringDecoder('latin1'),[[0xe9]])),"[\"é\",0,0,\"00000000\"]"],
        [t(()=>[new StringDecoder(null).encoding,new StringDecoder('UCS-2').encoding,new StringDecoder('binary').encoding,Object.keys(new StringDecoder())]),"[\"utf8\",\"utf16le\",\"latin1\",[\"encoding\"]]"],
        [t(()=>new StringDecoder('foo')),"\"THROW ERR_UNKNOWN_ENCODING Unknown encoding: foo\""],
        [t(()=>new StringDecoder().write(5)),"\"THROW ERR_INVALID_ARG_TYPE The \\\"buf\\\" argument must be an instance of Buffer, TypedArray, or DataView. Received type number (5)\""],
        [t(()=>qs.parse('a=1&b=2&c=3',null,null,{maxKeys:2})),"{\"a\":\"1\",\"b\":\"2\"}"],
        [t(()=>[qs.parse('a:1;b:2',';',':'),qs.parse('a=%E9&b=%zz'),qs.unescapeBuffer('a%20b+c%zz',true).toString(),qs.stringify({a:[1,2],b:'x y'},null,null),qs.escape("a b!'()*~")]),"[{\"a\":\"1\",\"b\":\"2\"},{\"a\":\"�\",\"b\":\"%zz\"},\"a b c%zz\",\"a=1&a=2&b=x%20y\",\"a%20b!'()*~\"]"],
        [t(()=>qs.escape('\ud800')),"\"THROW ERR_INVALID_URI URI malformed\""],
        [t(()=>[qs.parse('%\u0100=%\u0101'),qs.escape('\ud801test'),qs.escape({toString:5,valueOf:()=>'a b'}),qs.escape(5)]),"[{\"%Ā\":\"%ā\"},\"%F0%90%91%B4est\",\"a%20b\",\"5\"]"],
        [t(()=>qs.escape('a\ud800')),"\"THROW ERR_INVALID_URI URI malformed\""],
        [t(()=>[url.format({protocol:'https',hostname:'a.com',port:8080,pathname:'x y#?',query:{a:1,b:'c d'},hash:'h'}),url.format({protocol:'mailto',pathname:'a@b.com'}),url.format({protocol:'file',pathname:'/tmp'}),url.format({host:'a.com',auth:'u:p@x',slashes:true}),url.format({hostname:'::1',protocol:'http:'})]),"[\"https://a.com:8080/x y%23%3F?a=1&b=c%20d#h\",\"mailto:a@b.com\",\"file:///tmp\",\"//u:p%40x@a.com\",\"http://[::1]\"]"],
        [t(()=>[url.format(new URL('http://u:p@a.com/x?y#z'),{auth:false,search:false,fragment:false}),url.format(new URL('http://xn--espaol-zwa.com/a'),{unicode:true}),url.format('http://a.com/x')]),"[\"http://a.com/x\",\"http://español.com/a\",\"http://a.com/x\"]"],
        [t(()=>url.format(5)),"\"THROW ERR_INVALID_ARG_TYPE The \\\"urlObject\\\" argument must be one of type object or string. Received type number (5)\""],
        [t(()=>[url.domainToASCII('español.com'),url.domainToASCII('xn--iñvalid.com'),url.domainToUnicode('xn--espaol-zwa.com'),url.domainToUnicode('xn--iñvalid.com'),url.domainToASCII(''),url.domainToUnicode('example.COM')]),"[\"xn--espaol-zwa.com\",\"\",\"español.com\",\"\",\"\",\"example.com\"]"],
        [t(()=>(()=>{const m=new util.MIMEType('Text/HTML; Charset="utf-8"; x=y');m.params.set('a','b c');return [m.type,m.subtype,m.essence,m.params.get('charset'),m.params.get('none'),String(m),JSON.stringify(m),[...m.params.keys()]];})()),"[\"text\",\"html\",\"text/html\",\"utf-8\",null,\"text/html;charset=utf-8;x=y;a=\\\"b c\\\"\",\"\\\"text/html;charset=utf-8;x=y;a=\\\\\\\"b c\\\\\\\"\\\"\",[\"charset\",\"x\",\"a\"]]"],
        [t(()=>new util.MIMEType('text')),"\"THROW ERR_INVALID_MIME_SYNTAX The MIME syntax for a type in \\\"text\\\" is invalid\""],
        [t(()=>new util.MIMEParams().set('a b','c')),"\"THROW ERR_INVALID_MIME_SYNTAX The MIME syntax for a parameter name in \\\"a b\\\" is invalid at 1\""],
        [t(()=>((noent,acces)=>[util.getSystemErrorMap().get(noent),util.getSystemErrorMessage(acces),util.getSystemErrorName(noent),util.getSystemErrorName(-99999),util.toUSVString('a\ud800b')])(...process.platform==='win32'?[-4058,-4092]:[-2,-13])),"[[\"ENOENT\",\"no such file or directory\"],\"permission denied\",\"ENOENT\",\"Unknown system error -99999\",\"a�b\"]"],
        [t(()=>util.getSystemErrorName(2)),"\"THROW ERR_OUT_OF_RANGE The value of \\\"err\\\" is out of range. It must be a negative integer. Received 2\""],
        [t(()=>util.transferableAbortSignal({})),"\"THROW ERR_INVALID_ARG_TYPE The \\\"signal\\\" argument must be an instance of AbortSignal. Received an instance of Object\""],
        [t(()=>[util.types.isNativeError(Object.create(Error.prototype)),util.types.isNativeError(new TypeError()),util.types.isDate(Object.create(Date.prototype)),util.types.isMap(new (class extends Map {})()),util.types.isArgumentsObject((function(){return arguments;})()),util.types.isFloat16Array(new Float16Array(1)),util.types.isBoxedPrimitive(Object(1n)),util.types.isRegExp(RegExp.prototype),util.types.isSet(Set.prototype),util.types.isNumberObject({[Symbol.toStringTag]:'Number'})]),"[false,true,false,true,true,true,true,false,false,false]"],
        [t(()=>['isArgumentsObject','isBigInt64Array','isBigUint64Array','isExternal','isFloat16Array','isFloat32Array','isInt8Array','isKeyObject','isMapIterator','isProxy','isSetIterator','isSymbolObject','isUint8ClampedArray','isCryptoKey'].map(name=>typeof util.types[name])),"[\"function\",\"function\",\"function\",\"function\",\"function\",\"function\",\"function\",\"function\",\"function\",\"function\",\"function\",\"function\",\"function\",\"function\"]"],
        [t(()=>[()=>__omapp.assert.fail(),()=>__omapp.assert.fail('x'),()=>__omapp.assert.ok(0),()=>__omapp.assert.strictEqual(1,2),()=>__omapp.assert.throws(()=>{}),()=>__omapp.assert.ifError('e')].map(f=>{try{f();}catch(error){return error.generatedMessage;}})),"[true,false,true,true,false,false]"],
        [t(()=>(({getColorDepth,hasColors})=>[typeof __omapp.tty.ReadStream,getColorDepth({TERM:'xterm-256color'}),getColorDepth({}),getColorDepth({FORCE_COLOR:'3'}),getColorDepth({COLORTERM:'truecolor'}),getColorDepth({TERM:'screen'}),getColorDepth({NO_COLOR:'1',TERM:'xterm'}),getColorDepth({TERM_PROGRAM:'iTerm.app',TERM_PROGRAM_VERSION:'3.4'}),hasColors(256,{TERM:'xterm-256color'}),hasColors({TERM:'dumb'})])(__omapp.tty.WriteStream.prototype)),__omapp.process.platform==='win32'?"[\"function\",24,24,24,24,24,1,24,true,false]":"[\"function\",8,1,24,24,4,1,24,true,false]"]
        
        ];
        cases.forEach(([actual,expected],index)=>{if(JSON.stringify(actual)!==expected)throw Error(`case ${index}: ${JSON.stringify(actual)} !== ${expected}`);});
    "##,
  );
}

#[test]
fn node_util_inspect_matches_node() {
  run(
    r##"
        const {util}=__omapp,i=util.inspect;
        const t=f=>{try{return f();}catch(error){return 'THROW '+error.code+' '+error.message;}};
        const cases=[
        [t(()=>i(Array.from({length:30},(_,k)=>k*7))),"\"[\\n    0,   7,  14,  21,  28,  35,  42,  49,\\n   56,  63,  70,  77,  84,  91,  98, 105,\\n  112, 119, 126, 133, 140, 147, 154, 161,\\n  168, 175, 182, 189, 196, 203\\n]\""],
        [t(()=>i(Array.from({length:12},(_,k)=>'item'+k))),"\"[\\n  'item0',  'item1',\\n  'item2',  'item3',\\n  'item4',  'item5',\\n  'item6',  'item7',\\n  'item8',  'item9',\\n  'item10', 'item11'\\n]\""],
        [t(()=>i(Array.from({length:120},(_,k)=>k))),"\"[\\n   0,  1,  2,  3,  4,  5,  6,  7,  8,  9, 10, 11,\\n  12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,\\n  24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35,\\n  36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47,\\n  48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59,\\n  60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71,\\n  72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83,\\n  84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95,\\n  96, 97, 98, 99,\\n  ... 20 more items\\n]\""],
        [t(()=>i(new Uint8Array(40))),"\"Uint8Array(40) [\\n  0, 0, 0, 0, 0, 0, 0, 0, 0, 0,\\n  0, 0, 0, 0, 0, 0, 0, 0, 0, 0,\\n  0, 0, 0, 0, 0, 0, 0, 0, 0, 0,\\n  0, 0, 0, 0, 0, 0, 0, 0, 0, 0\\n]\""],
        [t(()=>i((()=>{const a=[];a[5]=1;a[1e6]=2;return a;})())),"\"[ <5 empty items>, 1, <999994 empty items>, 2 ]\""],
        [t(()=>i([1,,3])),"\"[ 1, <1 empty item>, 3 ]\""],
        [t(()=>i((()=>{const o={a:1};o.self=o;return o;})())),"\"<ref *1> { a: 1, self: [Circular *1] }\""],
        [t(()=>i((()=>{const a={x:{}};a.x.y=a;const b=[a];b.push(b);return b;})())),"\"<ref *2> [ <ref *1> { x: { y: [Circular *1] } }, [Circular *2] ]\""],
        [t(()=>i(new ArrayBuffer(2))),"\"ArrayBuffer { [Uint8Contents]: <00 00>, [byteLength]: 2 }\""],
        [t(()=>i(new DataView(new ArrayBuffer(2)))),"\"DataView {\\n  [byteLength]: 2,\\n  [byteOffset]: 0,\\n  [buffer]: ArrayBuffer { [Uint8Contents]: <00 00>, [byteLength]: 2 }\\n}\""],
        [t(()=>i({d:new DataView(new ArrayBuffer(3),1)})),"\"{\\n  d: DataView {\\n    [byteLength]: 2,\\n    [byteOffset]: 1,\\n    [buffer]: ArrayBuffer { [Uint8Contents]: <00 00 00>, [byteLength]: 3 }\\n  }\\n}\""],
        [t(()=>i(new URL('http://a.com/b'))),"\"URL {\\n  href: 'http://a.com/b',\\n  origin: 'http://a.com',\\n  protocol: 'http:',\\n  username: '',\\n  password: '',\\n  host: 'a.com',\\n  hostname: 'a.com',\\n  port: '',\\n  pathname: '/b',\\n  search: '',\\n  searchParams: URLSearchParams {},\\n  hash: ''\\n}\""],
        [t(()=>i(new URLSearchParams('a=1&b=2'))),"\"URLSearchParams { 'a' => '1', 'b' => '2' }\""],
        [t(()=>i({a:{b:{c:{d:{e:1}}}}})),"\"{ a: { b: { c: [Object] } } }\""],
        [t(()=>i({a:1},{compact:false})),"\"{\\n  a: 1\\n}\""],
        [t(()=>i({a:{b:{c:1}},d:[1,2]},{compact:1})),"\"{\\n  a: {\\n    b: { c: 1 }\\n  },\\n  d: [ 1, 2 ]\\n}\""],
        [t(()=>i({a:'x'.repeat(30),b:'y'.repeat(30),c:{d:'z'.repeat(30)}},{compact:true})),"\"{ a: 'xxxxxxxxxxxxxxxxxxxxxxxxxxxxxx',\\n  b: 'yyyyyyyyyyyyyyyyyyyyyyyyyyyyyy',\\n  c: { d: 'zzzzzzzzzzzzzzzzzzzzzzzzzzzzzz' } }\""],
        [t(()=>i({b:1,a:2},{sorted:true})),"\"{ a: 2, b: 1 }\""],
        [t(()=>i({a:'x'.repeat(50),b:'y'.repeat(50)},{breakLength:Infinity})),"\"{ a: 'xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx', b: 'yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy' }\""],
        [t(()=>i({a:1,b:2,c:3,d:4},{breakLength:20})),"\"{\\n  a: 1,\\n  b: 2,\\n  c: 3,\\n  d: 4\\n}\""],
        [t(()=>i({[Symbol('s')]:3,'b-c':2,'$x':3,0:1})),"\"{ '0': 1, 'b-c': 2, '$x': 3, Symbol(s): 3 }\""],
        [t(()=>i((function(){return arguments;})(1,2))),"\"[Arguments] { '0': 1, '1': 2 }\""],
        [t(()=>i(new (class MyErr extends Error {})('m')).split('\n')[0]),"\"MyErr [Error]: m\""],
        [t(()=>i(Object.assign(new Error('withprops'),{code:'E1'})).split('\n').filter(l=>!l.includes(' at ')).join('|')),"\"Error: withprops|  code: 'E1'|}\""],
        [t(()=>i({err:new TypeError('tt')}).split('\n')[0]),"\"{\""],
        [t(()=>i((()=>{const e=new Error('m');e.stack=undefined;return e;})())),"\"[Error: m]\""],
        [t(()=>i([class A {},class B extends Map {},async function af(){},function*g(){},()=>{},function f(){}.bind(null)])),"\"[\\n  [class A],\\n  [class B extends Map],\\n  [AsyncFunction: af],\\n  [GeneratorFunction: g],\\n  [Function (anonymous)],\\n  [Function: bound f]\\n]\""],
        [t(()=>i([new String('ab'),Object(Symbol('s')),Object(5n),new Number(-0),Object.assign(new Date(0),{x:1}),Object.assign(/x/g,{y:1})])),"\"[\\n  [String: 'ab'],\\n  [Symbol: Symbol(s)],\\n  [BigInt: 5n],\\n  [Number: -0],\\n  1970-01-01T00:00:00.000Z { x: 1 },\\n  /x/g { y: 1 }\\n]\""],
        [t(()=>i([new Map([[{a:1},[1,2]]]),new Set([1,'x']),new WeakMap(),Object.create(null),Object.assign(Object.create(null),{a:1}),{[Symbol.toStringTag]:'X'}])),"\"[\\n  Map(1) { { a: 1 } => [ 1, 2 ] },\\n  Set(2) { 1, 'x' },\\n  WeakMap { <items unknown> },\\n  [Object: null prototype] {},\\n  [Object: null prototype] { a: 1 },\\n  { Symbol(Symbol.toStringTag): 'X' }\\n]\""],
        [t(()=>i((()=>{'use strict';return function named(){};})(),{showHidden:true})),"\"<ref *1> [Function: named] {\\n  [length]: 0,\\n  [name]: 'named',\\n  [prototype]: { [constructor]: [Circular *1] }\\n}\""],
        [t(()=>i({get a(){return 1;},get b(){return {c:2};}},{getters:true})),"\"{ a: [Getter: 1], b: [Getter] { c: 2 } }\""],
        [t(()=>i([1234567,1234.5678,12345678901234567890n],{numericSeparator:true})),"\"[ 1_234_567, 1_234.567_8, 12_345_678_901_234_567_890n ]\""],
        [t(()=>i('abc\n'.repeat(30))),"\"'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n' +\\n  'abc\\\\n'\""],
        [t(()=>i(["it's",'say "hi"','both \'"','\x00\x1b\x7f\u0085','\ud800','tab\t'])),"\"[\\n  \\\"it's\\\",\\n  'say \\\"hi\\\"',\\n  `both '\\\"`,\\n  '\\\\x00\\\\x1B\\\\x7F\\\\x85',\\n  '\\\\ud800',\\n  'tab\\\\t'\\n]\""],
        [t(()=>i({a:{[util.inspect.custom](depth,options){return `depth=${depth} opt=${options.depth} ${typeof options.stylize}`;}}})),"\"{ a: depth=1 opt=2 function }\""],
        [t(()=>i({a:1,b:'x',c:null,d:undefined},{colors:true})),"\"{ a: \\u001b[33m1\\u001b[39m, b: \\u001b[32m'x'\\u001b[39m, c: \\u001b[1mnull\\u001b[22m, d: \\u001b[90mundefined\\u001b[39m }\""],
        [t(()=>i([[[[[1]]]]])),"\"[ [ [ [Array] ] ] ]\""],
        [t(()=>i(new (class Foo{constructor(){this.x=1;}})())),"\"Foo { x: 1 }\""],
        [t(()=>[util.format('%d %i %f %s',-0,-0.5,'-0.0',-0),util.formatWithOptions({numericSeparator:true},'%d %s %i',1234567,1234567n,1234567.8)]),"[\"-0 -0 -0 -0\",\"1_234_567 1_234_567n 1_234_567\"]"],
        [t(()=>[util.format('%s',{[Symbol.toPrimitive]:()=>'prim'}),util.format('%s',new Date(0)),t(()=>util.format('%j',{toJSON(){throw new Error('no');}})),t(()=>util.formatWithOptions(1,'x'))]),"[\"prim\",\"1970-01-01T00:00:00.000Z\",\"THROW undefined no\",\"THROW ERR_INVALID_ARG_TYPE The \\\"inspectOptions\\\" argument must be of type object. Received type number (1)\"]"],
        [t(()=>{class X extends URL{};class Y extends URL{get href(){return undefined;}};return [i(new X('https://a.b/'),{customInspect:false}),i(new Y('https://a.b/'),{customInspect:false}),i(new (class FooMap extends Map{})())];}),"[\"https://a.b/\",\"Y [URL] {}\",\"FooMap(0) [Map] {}\"]"],
        [t(()=>{class A{constructor(){this._y=1;}get y(){return this._y;}m(){}};class B extends A{get z(){return 2;}};return [i(new B(),{showHidden:true}),i(new B(),{showHidden:true,getters:true})];}),"[\"B { _y: 1, [z]: [Getter], [y]: [Getter] }\",\"B { _y: 1, [z]: [Getter: 2], [y]: [Getter: 1] }\"]"],
        [t(()=>[util.styleText(['bold','#fc0'],'a'+util.styleText('dim','b',{validateStream:false}),{validateStream:false}),t(()=>util.styleText('#12','x')),t(()=>util.styleText('red','x',{stream:{}}))]),"[\"\\u001b[1m\\u001b[38;2;255;204;0ma\\u001b[2mb\\u001b[22m\\u001b[39m\\u001b[22m\",\"THROW ERR_INVALID_ARG_VALUE The argument 'format' must be a valid hex color (#RGB or #RRGGBB). Received '#12'\",\"THROW ERR_INVALID_ARG_TYPE The \\\"stream\\\" argument must be an instance of ReadableStream, WritableStream, or Stream. Received an instance of Object\"]"],
        [t(()=>[util.convertProcessSignalToExitCode('SIGTERM'),t(()=>{try{util.convertProcessSignalToExitCode('X');}catch(error){return error.code;}}),util._exceptionWithHostPort(-__omapp.os.constants.errno.ECONNREFUSED,'connect','127.0.0.1',80,'0.0.0.0:1').message,util.stripVTControlCharacters('\u001b]8;;https://a.b/(c\u001b\\l\u001b]8;;\u001b\\\u001b[38:2:1:2:3mx')]),"[143,\"ERR_INVALID_ARG_VALUE\",\"connect ECONNREFUSED 127.0.0.1:80 - Local (0.0.0.0:1)\",\"lx\"]"],
        [t(()=>[util.isPartialDeepStrictEqual({a:1,b:[1,2,3]},{b:[1,3]}),util.isPartialDeepStrictEqual([1,2,3],[3,1]),util.isPartialDeepStrictEqual(new Set([1,{a:1,b:2}]),new Set([{a:1}])),util.isDeepStrictEqual(Object.assign(new Uint8Array(1),{[Symbol.for('s')]:1}),new Uint8Array(1)),util.isDeepStrictEqual(new (function A(){this.x=1;})(),{x:1},true),Object.getPrototypeOf(util.parseEnv('A=1'))]),"[true,false,true,false,true,null]"],
        [t(()=>util.format('%s %d %i %f %j %o %O %%','a',1.5,2.7,'3.5',{x:1},[1],{y:2})),"\"a 1.5 2 3.5 {\\\"x\\\":1} [ 1, [length]: 1 ] { y: 2 } %\""],
        [t(()=>[typeof util.inspect.colors,typeof util.inspect.styles,Object.keys(util.inspect).includes('defaultOptions'),util.inspect.defaultOptions.breakLength]),"[\"object\",\"object\",false,80]"]
        
        ];
        cases.forEach(([actual,expected],index)=>{if(JSON.stringify(actual)!==expected)throw Error(`case ${index}: ${JSON.stringify(actual)} !== ${expected}`);});
    "##,
  );
}

#[test]
fn node_events_match_node() {
  run(
    r##"
        const {assert,events,util}=__omapp,EventEmitter=events,sleep=ms=>new Promise(resolve=>setTimeout(resolve,ms));
        const seen=[];const capturing=new EventEmitter({captureRejections:true});capturing.on('x',async()=>{throw new Error('boom');});capturing.on('error',error=>seen.push(error.message));capturing.emit('x');
        const custom=new EventEmitter({captureRejections:true});custom[events.captureRejectionSymbol]=(error,name)=>seen.push(`${error.message}:${name}`);custom.on('y',async()=>{throw new Error('s');});custom.emit('y');
        await sleep(5);assert.deepStrictEqual(seen,['boom','s:y']);
        assert.deepStrictEqual([events.captureRejections,typeof events.captureRejectionSymbol],[false,'symbol']);
        assert.throws(()=>new EventEmitter({captureRejections:1}),{code:'ERR_INVALID_ARG_TYPE',message:'The "options.captureRejections" property must be of type boolean. Received type number (1)'});
        assert.deepStrictEqual([events.getMaxListeners(new EventEmitter()),events.getMaxListeners(new EventEmitter().setMaxListeners(3)),events.getMaxListeners(new EventTarget())],[10,3,10]);
        const target=new EventTarget();events.setMaxListeners(5,target);assert.strictEqual(events.getMaxListeners(target),5);
        const controller=new AbortController();let aborted=0;const disposable=events.addAbortListener(controller.signal,()=>aborted++);controller.abort();assert.deepStrictEqual([aborted,typeof disposable[Symbol.dispose]],[1,'function']);
        const abortedSignal=AbortSignal.abort(),got=await new Promise(resolve=>events.addAbortListener(abortedSignal,resolve));assert.deepStrictEqual([got.type,got.target===abortedSignal,got.currentTarget===abortedSignal,got.isTrusted],['abort',true,true,true]);
        let skipped=0;events.addAbortListener(AbortSignal.abort(),()=>skipped++)[Symbol.dispose]();const stopping=new AbortController();stopping.signal.addEventListener('abort',event=>event.stopImmediatePropagation());let resisted=0;events.addAbortListener(stopping.signal,event=>resisted+=event.isTrusted);stopping.abort();await sleep(0);assert.deepStrictEqual([skipped,resisted],[0,1]);
        const thrown=new Error('then'),thenable=new EventEmitter({captureRejections:true});let caught;thenable.on('error',error=>caught=error);thenable.on('x',()=>({get then(){throw thrown;}}));thenable.emit('x');assert.strictEqual(caught,thrown);
        assert.throws(()=>new EventEmitter().emit('error','boom'),{code:'ERR_UNHANDLED_ERROR',message:"Unhandled error. ('boom')"});
        assert.throws(()=>new EventEmitter().emit('error'),{code:'ERR_UNHANDLED_ERROR',message:'Unhandled error. (undefined)'});
        assert.throws(()=>new EventEmitter().off('a',1),{code:'ERR_INVALID_ARG_TYPE',message:'The "listener" argument must be of type function. Received type number (1)'});
        assert.throws(()=>new EventEmitter().setMaxListeners(-1),{code:'ERR_OUT_OF_RANGE',message:'The value of "setMaxListeners" is out of range. It must be >= 0. Received -1'});
        const app=function(){};for(const key of Object.getOwnPropertyNames(EventEmitter.prototype))Object.defineProperty(app,key,Object.getOwnPropertyDescriptor(EventEmitter.prototype,key));let calls=0;app.on('x',()=>calls++);app.emit('x');assert.deepStrictEqual([calls,app.listenerCount('x')],[1,1]);
        function Legacy(){}util.inherits(Legacy,EventEmitter);const legacy=new Legacy();let once=0;legacy.once('a',()=>once++);legacy.emit('a');legacy.emit('a');assert.deepStrictEqual([once,typeof legacy._events,legacy._eventsCount],[1,'object',0]);
        const shaped=new EventEmitter(),listener=()=>{};shaped.on('a',listener);const single=typeof shaped._events.a;shaped.on('a',listener);assert.deepStrictEqual([single,Array.isArray(shaped._events.a),shaped._eventsCount,Object.keys(new EventEmitter())],['function',true,1,['_events','_eventsCount','_maxListeners']]);
        const removed=[],emitter=new EventEmitter();emitter.on('removeListener',name=>removed.push(name));emitter.on('a',listener);emitter.on('a',listener);emitter.removeListener('a',listener);emitter.removeAllListeners('a');assert.deepStrictEqual([removed,emitter.eventNames()],[['a','a'],['removeListener']]);
        const sequence=[],prepended=new EventEmitter();prepended.on('a',()=>sequence.push(1));prepended.prependOnceListener('a',()=>sequence.push(0));prepended.emit('a');prepended.emit('a');assert.deepStrictEqual(sequence,[0,1,1]);
        const storage=new __omapp.async_hooks.AsyncLocalStorage(),scoped=storage.run(7,()=>new events.EventEmitterAsyncResource({name:'scoped'}));let store;scoped.on('a',()=>store=storage.getStore());scoped.emit('a');
        assert.deepStrictEqual([store,scoped.asyncResource.type,scoped.asyncResource.eventEmitter===scoped,typeof scoped.asyncId,util.types.isProxy(new Proxy({},{})),util.types.isProxy({}),util.types.isProxy(globalThis)],[7,'scoped',true,'number',true,false,false]);
        const readable=new __omapp.stream.PassThrough();readable.end('x');assert.strictEqual(String(await new Promise(resolve=>readable.once('data',resolve))),'x');
    "##,
  );
}

// The contexts that Node.js v26 gives for each label of the same script.
#[test]
fn async_local_storage_keeps_the_store_like_node() {
  run(
    r##"
        const {assert,async_hooks:{AsyncLocalStorage,AsyncResource},events}=__omapp,sleep=ms=>new Promise(resolve=>setTimeout(resolve,ms));
        const als=new AsyncLocalStorage(),other=new AsyncLocalStorage(),log={};
        const seen=label=>log[label]=`${als.getStore()?.id??'-'}/${other.getStore()??'-'}`;
        const handle=async id=>{
          seen(`start${id}`);await null;seen(`await${id}`);await sleep(5*id);seen(`sleep${id}`);
          await Promise.all([1,2].map(async n=>{await sleep(n);seen(`all${id}.${n}`);}));
          setTimeout(()=>seen(`timeout${id}`),1);setImmediate(()=>seen(`immediate${id}`));process.nextTick(()=>seen(`tick${id}`));
          queueMicrotask(()=>seen(`micro${id}`));Promise.resolve().then(()=>seen(`then${id}`));
          const interval=setInterval(()=>{seen(`interval${id}`);clearInterval(interval);},1);
          other.run(`o${id}`,()=>seen(`other${id}`));als.exit(()=>seen(`exit${id}`));
          const bound=AsyncLocalStorage.bind(()=>seen(`bound${id}`)),snap=AsyncLocalStorage.snapshot(),resource=new AsyncResource('test');
          const emitter=new events.EventEmitter();emitter.on('x',()=>seen(`emit${id}`));
          const tracked=new events.EventEmitterAsyncResource({name:'tracked'});tracked.on('x',()=>seen(`tracked${id}`));
          await sleep(20);return {bound,snap,resource,emitter,tracked};
        };
        seen('top');const results=await Promise.all([1,2].map(id=>als.run({id},()=>handle(id))));seen('after');
        for(const [index,{bound,snap,resource,emitter,tracked}] of results.entries()){
          const id=index+1;bound();snap(()=>seen(`snap${id}`));resource.runInAsyncScope(()=>seen(`resource${id}`));
          als.run({id:9},()=>{emitter.emit('x');tracked.emit('x');});
        }
        als.enterWith({id:7});seen('entered');await sleep(1);seen('entered-after-await');await new Promise(resolve=>setTimeout(()=>{seen('later');resolve();},30));
        const node='after=-/- all1.1=1/- all1.2=1/- all2.1=2/- all2.2=2/- await1=1/- await2=2/- bound1=1/- bound2=2/- emit1=9/- emit2=9/- entered-after-await=7/- entered=7/- exit1=-/- exit2=-/- immediate1=1/- immediate2=2/- interval1=1/- interval2=2/- later=7/- micro1=1/- micro2=2/- other1=1/o1 other2=2/o2 resource1=1/- resource2=2/- sleep1=1/- sleep2=2/- snap1=1/- snap2=2/- start1=1/- start2=2/- then1=1/- then2=2/- tick1=1/- tick2=2/- timeout1=1/- timeout2=2/- top=-/- tracked1=1/- tracked2=2/-';
        assert.strictEqual(Object.entries(log).map(entry=>entry.join('=')).sort().join(' '),node);
        const require=__omapp.module.createRequire(),{fs}=__omapp,net=require('net'),child_process=require('child_process'),io=[];
        await new Promise(resolve=>{
          als.run(1,()=>fs.readFile('/',()=>io.push('fs='+als.getStore())));
          als.run(3,()=>child_process.exec('echo',()=>io.push('exec='+als.getStore())));
          const server=net.createServer(socket=>{io.push('connection='+als.getStore());socket.end('x');});
          als.run(4,()=>server.listen(0,'127.0.0.1',()=>als.run(5,()=>net.connect(server.address().port,'127.0.0.1').on('data',()=>{io.push('data='+als.getStore());server.close();}))));
          const wait=()=>io.length===4?resolve():setTimeout(wait,5);wait();
        });
        assert.strictEqual(io.sort().join(' '),'connection=4 data=5 exec=3 fs=1');
        const dns=require('dns'),late=[];
        await new Promise(resolve=>{
          als.run(6,()=>dns.lookup('localhost',()=>late.push('lookup='+als.getStore())));
          als.run(7,()=>dns.lookupService('127.0.0.1',22,()=>late.push('service='+als.getStore())));
          if(process.platform!=='win32')als.run(8,()=>__omapp.pty.spawn('/bin/sh',['-c','printf x']).onExit(()=>late.push('pty='+als.getStore())));
          const wait=()=>late.length===(process.platform==='win32'?2:3)?resolve():setTimeout(wait,5);wait();
        });
        assert.strictEqual(late.sort().join(' '),process.platform==='win32'?'lookup=6 service=7':'lookup=6 pty=8 service=7');
    "##,
  );
}

#[test]
fn node_stream_helpers_match_node() {
  run(
    r##"
        const {assert,stream,buffer:{Buffer}}=__omapp,{Readable,Writable,Duplex,PassThrough,Transform}=stream,sleep=ms=>new Promise(resolve=>setTimeout(resolve,ms));
        const order=[],w=new Writable({write(chunk,encoding,callback){callback();}});
        w.on('finish',()=>order.push('finish'));w.end('x',()=>order.push('callback'));await sleep(5);
        let again;w.end(error=>{again=error.code;});await sleep(5);assert.deepStrictEqual([order,again],[['callback','finish'],'ERR_STREAM_ALREADY_FINISHED']);
        assert.deepStrictEqual([await Readable.from([1,2]).flatMap(x=>[x,x*10]).toArray(),await Readable.from([1,2,3]).some(x=>x>2),await Readable.from([1,2,3]).find(x=>x>1),await Readable.from([1,2,3]).every(x=>x>0),await Readable.from([1,2]).every(x=>x>1)],[[1,10,2,20],true,2,true,false]);
        const {path,util,fs,os}=__omapp,env=path.join(os.tmpdir(),`omapp-env-${process.pid}`);
        assert.deepStrictEqual([['a/b/c.js','a/**/*.js'],['a/.b/c.js','a/**/*.js'],['.x','*'],['a/b','a/{b,c}'],['A/b','a/b'],['a\\b','a/b'],['abc','a?c'],['a/b/','a/*']].map(([file,glob])=>[path.posix.matchesGlob(file,glob),path.win32.matchesGlob(file,glob)].join()),['true,true','false,false','false,false','true,true','false,false','false,true','true,true','true,true']);
        fs.writeFileSync(env,'A=1\nexport B = two words # c\nC="x\\ny"\nD=\'s q\'\n# skip\nF="multi\nline"\nKEPT=nope\nG=\n');
        assert.deepStrictEqual(util.parseEnv('A=1\r\nB=2\rC=3'),{__proto__:null,A:'1',B:'2C=3'});
        assert.deepStrictEqual(util.parseEnv(fs.readFileSync(env,'utf8')),{__proto__:null,A:'1',B:'two words',C:'x\ny',D:'s q',F:'multi\nline',G:'',KEPT:'nope'});
        const site=(function named(){return util.getCallSites(1)[0];})();assert.deepStrictEqual([site.functionName,typeof site.scriptName,site.lineNumber>0],['named','string',true]);
        process.env.KEPT='old';process.loadEnvFile(env);assert.deepStrictEqual([process.env.KEPT,process.env.B],['old','two words']);fs.rmSync(env);
        const memory=process.memoryUsage();assert.ok(memory.heapUsed>0&&memory.heapTotal>=memory.heapUsed,JSON.stringify(memory));
        let destroyed;const d=new Writable({write(chunk,encoding,callback){setTimeout(callback,5);}});d.write('a');d.end(error=>{destroyed=error?.code;});d.destroy();await sleep(10);assert.strictEqual(destroyed,'ERR_STREAM_DESTROYED');
        const batches=[],v=new Writable({writev(chunks,callback){batches.push(chunks.length);callback();}});v.cork();v.write('a');v.write('b');v.uncork();await sleep(5);assert.deepStrictEqual(batches,[2]);
        assert.deepStrictEqual([stream.getDefaultHighWaterMark(false),stream.getDefaultHighWaterMark(true)],[65536,16]);
        stream.setDefaultHighWaterMark(true,32);assert.strictEqual(new Readable({objectMode:true,read(){}}).readableHighWaterMark,32);stream.setDefaultHighWaterMark(true,16);
        assert.throws(()=>stream.setDefaultHighWaterMark(false,-1),{code:'ERR_OUT_OF_RANGE'});
        const r=new Readable({read(){}});r.on('error',()=>{});assert.deepStrictEqual([stream.isReadable(r),stream.isReadable({}),stream.isErrored(r)],[true,null,false]);
        r.destroy(new Error('x'));await sleep(1);assert.deepStrictEqual([stream.isReadable(r),stream.isErrored(r)],[false,true]);
        const [a,b]=stream.duplexPair(),received=[];b.on('data',chunk=>received.push(chunk.toString()));a.write('hello');a.end();await new Promise(resolve=>b.on('end',resolve));assert.deepStrictEqual(received,['hello']);
        const upper=stream.compose(new Transform({transform(chunk,encoding,callback){callback(null,chunk.toString().toUpperCase());}}),async function*(source){for await(const chunk of source)yield chunk+'!';});
        const composed=[];upper.on('data',chunk=>composed.push(chunk.toString()));upper.write('ab');upper.end('cd');await new Promise(resolve=>upper.on('end',resolve));assert.deepStrictEqual(composed,['AB!','CD!']);
        const lengths=Duplex.from(async function*(source){for await(const chunk of source)yield String(chunk).length;}),sizes=[];lengths.on('data',size=>sizes.push(size));lengths.write('abc');lengths.end('de');await new Promise(resolve=>lengths.on('end',resolve));assert.deepStrictEqual(sizes,[3,2]);
        const collect=async source=>{const items=[];for await(const item of source)items.push(item);return items;};
        assert.deepStrictEqual(await collect(Duplex.from(['x','y'])),['x','y']);
        assert.deepStrictEqual(await collect(Duplex.from(Promise.resolve('p'))),['p']);
        assert.deepStrictEqual(await collect(Duplex.from({readable:Readable.from(['r']),writable:new PassThrough()})),['r']);
        assert.throws(()=>Duplex.from(5),{code:'ERR_INVALID_ARG_TYPE'});
        const pulled=parts=>{const r=new Readable({read(){const part=parts.shift();setTimeout(()=>r.push(part),1);}});return r;};
        const euro=pulled([Buffer.from([0xe2]),Buffer.alloc(0),Buffer.from([0x82,0xac]),null]),flowed=[];euro.setEncoding('utf8');euro.on('data',chunk=>flowed.push(chunk));await new Promise(resolve=>euro.on('end',resolve));assert.deepStrictEqual(flowed,['\u20ac']);
        const waiting=pulled([Buffer.alloc(0),Buffer.from('x'),null]);let read='';waiting.on('readable',()=>{let chunk;while((chunk=waiting.read())!==null)read+=chunk;});await new Promise(resolve=>waiting.on('end',resolve));assert.strictEqual(read,'x');
        const codes=[],corked=new Writable({write(){}});corked.cork();corked.write('a',error=>codes.push(error?.code));corked.write('b',error=>codes.push(error?.code));corked.destroy();await sleep(5);assert.deepStrictEqual([codes,corked.writableLength],[['ERR_STREAM_DESTROYED','ERR_STREAM_DESTROYED'],0]);
        const sink=new Writable({write(){}});sink.cork();const pending=Writable.toWeb(sink).getWriter().write(Buffer.from('a'));await sleep(1);sink.destroy();assert.strictEqual(await pending.then(()=>'resolved',error=>error.code),'resolved');
        const numbers=()=>Readable.from([1,2,3,4,5]);
        assert.deepStrictEqual([await numbers().map(async x=>x*2).toArray(),await numbers().filter(x=>x%2).toArray(),await numbers().take(2).toArray(),await numbers().drop(3).toArray(),await numbers().reduce((a,b)=>a+b),await numbers().reduce((a,b)=>a+b,10)],[[2,4,6,8,10],[1,3,5],[1,2],[4,5],15,25]);
        const each=[];await numbers().forEach(x=>{each.push(x);});assert.deepStrictEqual(each,[1,2,3,4,5]);
        await assert.rejects(Readable.from([]).reduce((a,b)=>a+b),{name:'TypeError',code:'ERR_MISSING_ARGS',message:'Reduce of an empty stream requires an initial value'});
        let given;await numbers().map((x,o)=>{given=o.signal;return x;}).toArray();assert.ok(given instanceof AbortSignal);
        const head=numbers();assert.deepStrictEqual(await head.take(1).toArray(),[1]);assert.ok(head.destroyed);
        const disturbed=new Readable({read(){}});disturbed.push('x');assert.deepStrictEqual([disturbed.readableDidRead,stream.isDisturbed(disturbed)],[false,false]);
        disturbed.read();assert.deepStrictEqual([disturbed.readableDidRead,stream.isDisturbed(disturbed)],[true,true]);
        const aborted=new Readable({read(){}});aborted.destroy();assert.ok(stream.isDisturbed(aborted));
        const throwing=new Readable({read(){throw new Error('boom');}}),failures=[];throwing.on('error',error=>failures.push(error.message));
        assert.doesNotThrow(()=>throwing.read());await sleep(5);assert.deepStrictEqual([failures,throwing.destroyed],[['boom'],true]);
        const early=numbers();early.read();assert.ok(stream.isDisturbed(early)&&early.readableDidRead,'read() reads a sync iterable at once');
        assert.deepStrictEqual(await Promise.all([[-1],['a'],[NaN],[1.5],[undefined],[Infinity]].map(([count])=>Promise.resolve().then(()=>numbers().take(count).toArray()).catch(error=>error.code))),['ERR_OUT_OF_RANGE',[],[],[1,2],[],[1,2,3,4,5]]);
        assert.deepStrictEqual([await numbers().drop('a').toArray(),await numbers().drop(1.5).toArray()],[[1,2,3,4,5],[3,4,5]]);
        assert.throws(()=>numbers().map('x'),{code:'ERR_INVALID_ARG_TYPE',message:`The "fn" argument must be of type function. Received type string ('x')`});
        assert.throws(()=>numbers().map(x=>x,{concurrency:0}),{code:'ERR_OUT_OF_RANGE'});assert.throws(()=>numbers().map(x=>x,{signal:1}),{code:'ERR_INVALID_ARG_TYPE'});
        await assert.rejects(numbers().reduce({}),{code:'ERR_INVALID_ARG_TYPE',message:'The "reducer" argument must be of type function. Received an instance of Object'});
        const stop=new AbortController(),mapped=numbers().map(async x=>x,{signal:stop.signal});stop.abort();await assert.rejects(mapped.toArray(),{name:'AbortError',code:'ABORT_ERR'});
        await assert.rejects(numbers().forEach(()=>{},{signal:stop.signal}),{name:'AbortError'});
        const utf16=new Readable({read(){}});utf16.setEncoding('utf16le');for(const part of [[0x61,0],[0x3d],[0xd8,0x00,0xde]])utf16.push(Buffer.from(part));utf16.push(null);assert.strictEqual((await collect(utf16)).join(''),'a\u{1F600}');
    "##,
  );
}

#[test]
fn bridge_preload_calls_main_and_publishes_events() {
  let api = LightJs::load().unwrap();
  let host = Rc::new(RefCell::new(Host::default()));
  host.borrow().store.borrow_mut().pages.insert(
    1,
    Page {
      doc: Document::parse("<body></body>"),
      dirty: false,
      ..Default::default()
    },
  );
  let main = JsContext::new(api.clone(), host.clone(), Role::Main).unwrap();
  let preload = JsContext::new(api.clone(), host.clone(), Role::Preload(1)).unwrap();
  main.eval("__omapp.ipcMain.on('ready',e=>globalThis.preload=e);__omapp.ipcMain.handle('sum',(_e,a,b)=>a+b);__omapp.ipcMain.handle('double',(_e,v)=>v.map(x=>x*2));__omapp.ipcMain.on('version',e=>e.returnValue='v1')","test").unwrap();
  preload.eval("__omapp.contextBridge.exposeInMainWorld('desktop',{sum:(a,b)=>__omapp.ipcRenderer.invoke('sum',a,b),double:v=>__omapp.ipcRenderer.invoke('double',v),version:__omapp.ipcRenderer.sendSync('version'),subscribe:callback=>{const listener=(_event,data)=>callback(data);__omapp.ipcRenderer.on('change',listener);return()=>__omapp.ipcRenderer.off('change',listener);}});__omapp.ipcRenderer.send('ready');","test").unwrap();
  for context in [&main, &preload] {
    assert_eq!(
      context
        .eval(
          "['bindApp','poll','rpc','send'].filter(name=>name in __omapp).join()",
          "test"
        )
        .unwrap(),
      ""
    );
  }
  let page = JsContext::new(api, host, Role::Renderer(1)).unwrap();
  assert_eq!(page.eval("desktop.version", "test").unwrap(), "v1");
  page.eval(
        "globalThis.result='pending';desktop.sum(3,4).then(v=>result=v,e=>result=String(e));globalThis.bytes='pending';desktop.double(new Float32Array([1.5,-2,0.25])).then(v=>bytes=v.constructor.name+':'+[...v],e=>bytes=String(e));",
        "test",
    )
    .unwrap();
  for _ in 0..10 {
    main.tick().unwrap();
    preload.tick().unwrap();
    page.tick().unwrap();
  }
  assert_eq!(page.eval("result", "test").unwrap(), "7");
  assert_eq!(page.eval("bytes", "test").unwrap(), "Float32Array:3,-4,0.5");
  // A bridge function runs in the async context in which it was exposed, as event listeners do.
  preload
    .eval("const als=new __omapp.async_hooks.AsyncLocalStorage();als.run(5,()=>__omapp.contextBridge.exposeInMainWorld('stored',{get:()=>String(als.getStore())}));", "test")
    .unwrap();
  assert_eq!(page.eval("stored.get()", "test").unwrap(), "5");
  page.eval("globalThis.observed=[];globalThis.unsubscribe=desktop.subscribe(value=>observed.push(value));if(typeof unsubscribe!=='function')throw Error('unsubscribe must be synchronous');", "test").unwrap();
  main
    .eval("preload.reply('change',{value:42});", "test")
    .unwrap();
  assert_eq!(page.eval("observed.length", "test").unwrap(), "0");
  preload.tick().unwrap();
  assert_eq!(page.eval("observed[0].value", "test").unwrap(), "42");
  page.eval("unsubscribe();", "test").unwrap();
  main
    .eval("preload.reply('change',{value:43});", "test")
    .unwrap();
  preload.tick().unwrap();
  assert_eq!(page.eval("observed.length", "test").unwrap(), "1");
  assert_eq!(
    page
      .eval("typeof process+':'+typeof __omapp", "test")
      .unwrap(),
    "undefined:undefined"
  );
}

#[test]
fn bridge_clones_files_and_preload_reads_dropped_paths() {
  omapp_runtime::host::context::expose_hooks();
  let api = LightJs::load().unwrap();
  let host = Rc::new(RefCell::new(Host::default()));
  host.borrow().store.borrow_mut().pages.insert(
    1,
    Page {
      doc: Document::parse("<body></body>"),
      dirty: false,
      ..Default::default()
    },
  );
  let dir = tempfile::tempdir().unwrap();
  let notes = dir.path().join("notes.txt");
  std::fs::write(&notes, "hi").unwrap();
  let notes = notes.to_string_lossy().into_owned();
  host
    .borrow_mut()
    .dropped
    .insert(1, vec!["/tmp/first.txt".into(), notes.clone()]);
  let main = JsContext::new(api.clone(), host.clone(), Role::Main).unwrap();
  let preload = JsContext::new(api.clone(), host.clone(), Role::Preload(1)).unwrap();
  preload.eval("const {contextBridge,webUtils}=__omapp;contextBridge.exposeInMainWorld('desktop',{path:file=>webUtils.getPathForFile(file),describe:file=>[file.constructor.name,file.name,file.type,file.size,file.lastModified],echo:value=>value});", "test").unwrap();
  let page = JsContext::new(api, host, Role::Renderer(1)).unwrap();
  page.eval("document.addEventListener('dragover',event=>event.preventDefault());document.addEventListener('drop',event=>globalThis.dropped=event.dataTransfer.files[0]);__omappDrag('enter',0,0,['notes.txt']);__omappDrop([{name:'notes.txt',file:1,size:2,lastModified:7}],0,0);", "test").unwrap();
  assert_eq!(
    page
      .eval("typeof __omappFiles+':'+('path' in dropped)", "test")
      .unwrap(),
    "undefined:false"
  );
  assert_eq!(page.eval("desktop.path(dropped)", "test").unwrap(), notes);
  assert_eq!(
    page
      .eval("const kept=dropped;globalThis.seen=[];for(const name of ['dragenter','dragover','drop'])document.addEventListener(name,event=>seen.push(name+':'+event.dataTransfer.types.join()+':'+event.dataTransfer.getData('text/plain')+':'+(event.dataTransfer.files[0]?.type??'')));__omappDrag('enter',0,0,[],['text/plain','text/html','image/png']);__omappDrop([],0,0,{'text/plain':'hi','text/html':'<b>hi</b>','image/png':'iVBORw0KGgo='});dropped=kept;seen.join('|')", "test")
      .unwrap(),
    "dragenter:text/plain,text/html,Files::|dragover:text/plain,text/html,Files::|drop:text/plain,text/html,Files:hi:image/png"
  );
  assert_eq!(
    page
      .eval("[document.body,new Event('x')].map(v=>{try{structuredClone(v)}catch(e){return e.name}}).join()", "test")
      .unwrap(),
    "DataCloneError,DataCloneError"
  );
  assert_eq!(
    page
      .eval("desktop.path(new File(['x'],'x.txt'))", "test")
      .unwrap(),
    ""
  );
  assert_eq!(
    page
      .eval("desktop.describe(dropped).join()", "test")
      .unwrap(),
    "File,notes.txt,text/plain,2,7"
  );
  assert_eq!(
    page
      .eval(
        "desktop.describe(new Blob(['hello'],{type:'text/plain'})).join()",
        "test"
      )
      .unwrap(),
    "Blob,,text/plain,5,"
  );
  assert_eq!(
    page
      .eval("desktop.path(desktop.echo(dropped))", "test")
      .unwrap(),
    notes
  );
  assert!(
    page
      .eval(
        "(()=>{try{desktop.path({})}catch(e){return e.message}})()",
        "test"
      )
      .unwrap()
      .contains("Expected a File")
  );
  assert_eq!(
    main
      .eval("__omapp.webUtils.getPathForFile(new File([],'a'))", "test")
      .unwrap(),
    ""
  );
}

#[test]
fn bridge_capabilities_failures_and_closed_contexts() {
  let api = LightJs::load().unwrap();
  let host = Rc::new(RefCell::new(Host::default()));
  host.borrow().store.borrow_mut().pages.insert(
    1,
    Page {
      doc: Document::parse("<body></body>"),
      dirty: false,
      ..Default::default()
    },
  );
  let main = JsContext::new(api.clone(), host.clone(), Role::Main).unwrap();
  let preload = JsContext::new(api.clone(), host.clone(), Role::Preload(1)).unwrap();
  main.eval("__omapp.ipcMain.handle('wait',()=>new Promise(()=>{}));const receive=__omappBridgeReceive;__omappBridgeReceive=(...message)=>{globalThis.lastMessage=message;return receive(...message)};", "test").unwrap();
  preload.eval("__omapp.contextBridge.exposeInMainWorld('desktop',{value:()=>7,callback:fn=>fn(),fail:()=>Promise.reject(0),twice:p=>p.then(v=>v*2),wait:()=>__omapp.ipcRenderer.invoke('wait')});", "test").unwrap();
  let exposed: serde_json::Value = serde_json::from_str(
    host.borrow().bridge[&1]["desktop"].value[0]
      .as_str()
      .unwrap(),
  )
  .unwrap();
  let token = exposed["nodes"]
    .as_array()
    .unwrap()
    .iter()
    .find(|node| node[0] == "function")
    .unwrap()[1]
    .as_str()
    .unwrap()
    .to_owned();
  assert!(
    token.len() > 30,
    "Callback capabilities must not use guessable counters"
  );
  let denied = preload
    .eval(
      &format!(
        "__omappBridgeReceive('renderer:2','call',0,{},'{{\"p\":[]}}')",
        serde_json::to_string(&token).unwrap()
      ),
      "test",
    )
    .unwrap_err();
  assert!(denied.to_string().contains("unavailable to this context"));
  let page = JsContext::new(api.clone(), host.clone(), Role::Renderer(1)).unwrap();
  assert_eq!(page.eval("desktop.value()", "test").unwrap(), "7");
  assert!(page.eval("(()=>{try{desktop.callback(()=>{throw Error('callback failed')})}catch(e){return e.message}})()","test").unwrap().ends_with("callback failed"));
  page
    .eval(
      "globalThis.rejected='pending';desktop.fail().then(()=>rejected='wrong',e=>rejected=e);globalThis.doubled=0;desktop.twice(Promise.resolve(4)).then(v=>doubled=v)",
      "test",
    )
    .unwrap();
  for _ in 0..3 {
    preload.tick().unwrap();
    page.tick().unwrap();
  }
  assert_eq!(page.eval("rejected", "test").unwrap(), "0");
  assert_eq!(page.eval("doubled", "test").unwrap(), "8");
  page
    .eval(
      "globalThis.result='pending';desktop.wait().then(v=>result=v,e=>result=e.message)",
      "test",
    )
    .unwrap();
  let request = main.eval("JSON.stringify(lastMessage[2])", "test").unwrap();
  preload
    .eval(
      &format!("__omappBridgeReceive('renderer:1','reply',{request},null,'{{\"p\":\"forged\"}}')"),
      "test",
    )
    .unwrap();
  preload.tick().unwrap();
  page.tick().unwrap();
  assert_eq!(
    page.eval("result", "test").unwrap(),
    "pending",
    "Replies must come from the called context"
  );
  drop(main);
  for _ in 0..3 {
    preload.tick().unwrap();
    page.tick().unwrap();
  }
  assert_eq!(page.eval("result", "test").unwrap(), "Bridge target closed");
  drop(page);
  let page = JsContext::new(api, host.clone(), Role::Renderer(1)).unwrap();
  assert_eq!(
    page.eval("desktop.value()", "test").unwrap(),
    "7",
    "Published APIs survive page reload"
  );
  drop(preload);
  assert!(
    !host.borrow().bridge.contains_key(&1),
    "Closed preload exposures are removed"
  );
  assert!(
    page
      .eval("desktop.value()", "test")
      .unwrap_err()
      .to_string()
      .contains("unavailable")
  );
}

fn contexts() -> (Rc<RefCell<Host>>, JsContext, JsContext) {
  let api = LightJs::load().unwrap();
  let host = Rc::new(RefCell::new(Host::default()));
  host.borrow().store.borrow_mut().pages.insert(
    1,
    Page {
      doc: Document::parse("<body><p id='x'>before</p><span>a</span><span>b</span></body>"),
      dirty: false,
      ..Default::default()
    },
  );
  let main = JsContext::new(api.clone(), host.clone(), Role::Main).unwrap();
  main
    .eval(
      "__omappEvent('ready');globalThis.win=new __omapp.BrowserWindow();globalThis.log=[];",
      "test",
    )
    .unwrap();
  let preload = JsContext::new(api, host.clone(), Role::Preload(1)).unwrap();
  (host, main, preload)
}

#[test]
fn exposed_promises_reject_when_their_result_cannot_be_cloned() {
  let (host, _main, preload) = contexts();
  preload.eval("__omapp.contextBridge.exposeInMainWorld('api',{good:Promise.resolve(1),bad:Promise.resolve(Symbol('a')),worse:Promise.reject(Symbol('b'))})", "test").unwrap();
  let api = LightJs::load().unwrap();
  let page = JsContext::new(api, host, Role::Renderer(1)).unwrap();
  page.eval("globalThis.log=[];for(const name of ['good','bad','worse'])api[name].then(value=>log.push(name+' '+value),error=>log.push(name+' '+error.message))", "test").unwrap();
  for _ in 0..3 {
    preload.tick().unwrap();
    page.tick().unwrap();
  }
  assert_eq!(
    page.eval("log.sort().join('|')", "test").unwrap(),
    "bad An object could not be cloned.|good 1|worse An object could not be cloned."
  );
}

#[test]
fn ipc_is_asynchronous_and_reports_errors_like_electron() {
  let (_host, main, preload) = contexts();
  main.eval(r#"
        const {ipcMain} = __omapp;
        process.on('uncaughtException', error => log.push('uncaught:' + error.message));
        ipcMain.on('bad', () => { throw new Error('listener bug'); });
        ipcMain.on('ping', (e, i) => { log.push('ping' + i); if (i < 3000) e.reply('pong', i + 1); });
        ipcMain.on('sender', e => log.push([e.sender === win.webContents, __omapp.BrowserWindow.fromWebContents(e.sender) === win, e.sender.id, typeof e.sender.getURL, e.processId === process.pid, e.frameId, typeof e.senderFrame.url].join()));
        ipcMain.on('sync', (e, v) => { e.returnValue = v * 2; });
        ipcMain.handle('throws', () => { throw new TypeError('boom'); });
        ipcMain.handle('rejects', async () => { throw new Error('async boom'); });
        ipcMain.handle('fn', () => () => 1);
    "#, "test").unwrap();
  preload
    .eval(
      r#"
        const {ipcRenderer} = __omapp, order = [];
        globalThis.results = order;
        ipcRenderer.on('pong', (e, i) => ipcRenderer.send('ping', i));
        ipcRenderer.send('bad');
        ipcRenderer.send('error', 1);
        ipcRenderer.send('sender');
        ipcRenderer.send('ping', 0);
    "#,
      "test",
    )
    .unwrap();
  assert_eq!(
    main.eval("log.length", "test").unwrap(),
    "0",
    "listeners must not run inside the sender's call"
  );
  preload.eval(r#"
        results.push('after send', ipcRenderer.sendSync('sync', 21));
        for (const channel of ['throws', 'rejects', 'missing', 'fn']) ipcRenderer.invoke(channel).then(() => results.push(channel + ': resolved'), error => results.push(error.message));
        for (const value of [() => 1, Symbol('x'), Promise.resolve(1)]) try { ipcRenderer.send('x', { value }); results.push('sent'); } catch (error) { results.push(error.message); }
    "#, "test").unwrap();
  assert_eq!(
    main.eval("log.length", "test").unwrap(),
    "3",
    "sendSync runs after the messages sent before it"
  );
  for _ in 0..4000 {
    main.tick().unwrap();
    preload.tick().unwrap();
  }
  assert_eq!(
    main.eval("log.slice(0, 3).join('|')", "test").unwrap(),
    "uncaught:listener bug|true,true,1,function,true,1,string|ping0"
  );
  assert_eq!(main.eval("log.at(-1)", "test").unwrap(), "ping3000");
  assert_eq!(
    preload.eval("results.join('|')", "test").unwrap(),
    "after send|42|An object could not be cloned.|An object could not be cloned.|An object could not be cloned.|Error invoking remote method 'throws': TypeError: boom|Error invoking remote method 'missing': Error: No handler registered for 'missing'|Error invoking remote method 'fn': Error: An object could not be cloned.|Error invoking remote method 'rejects': Error: async boom"
  );
}

#[test]
fn ipc_values_follow_structured_clone() {
  let (_host, main, preload) = contexts();
  main
    .eval("__omapp.ipcMain.handle('echo',(e,v)=>v)", "test")
    .unwrap();
  preload.eval(r#"
        globalThis.out = 'pending';
        const sent = [[1,,3], new Array(2), new TypeError('t'), new RangeError('r'), -0, new Date(5), new Map([[1, {a: 2}]]), new Set([3]), new Uint16Array([1, 2]), undefined, 10n, NaN, {nested: {list: [1, 2]}}];
        __omapp.ipcRenderer.invoke('echo', sent).then(v => {
            out = [v[0].length, 1 in v[0], v[1].length, 0 in v[1], v[2] instanceof TypeError, v[2].name, v[2].message, v[3] instanceof RangeError, Object.is(v[4], -0), v[5] instanceof Date && v[5].getTime(), v[6].get(1).a, v[7].has(3), v[8] instanceof Uint16Array && v[8][1], v[9] === undefined && 9 in v, typeof v[10], Number.isNaN(v[11]), v[12].nested.list[1]].join();
        }, error => { out = error.message; });
        const rows = [{id: 1, value: 2n}, {id: 2, value: 3n}, {value: 4n, id: 3}];
        rows.push({['__proto__']: rows[1], constructor: rows});
        __omapp.ipcRenderer.invoke('echo', rows).then(copy => {
          globalThis.records = copy[1].id === 2 && copy[1].value === 3n && copy[2].id === 3 &&
            Object.keys(copy[2]).join() === 'value,id' && copy[3].__proto__ === copy[1] &&
            Object.getPrototypeOf(copy[3]) === Object.prototype && copy[3].constructor === copy;
        });
        let reads = 0;
        const first = { get id() { return ++reads; } };
        __omapp.ipcRenderer.invoke('echo', first).then(v => globalThis.plainId = v.id);
        const mixed = { rows: [first], selected: first, bytes: new Uint8Array([7]) };
        const nested = [null, 0, -1, null, , { d: 1, t: 2, h: true }];
        mixed.map = new Map([[first, mixed], [nested, first]]);
        mixed.nested = nested;
        __omapp.ipcRenderer.invoke('echo', mixed).then(v => {
          globalThis.mixedOnce = v.rows[0].id === 2 && v.rows[0] === v.selected &&
            v.map.get(v.selected) === v && v.bytes[0] === 7 && v.map.get(v.nested) === v.selected &&
            v.nested[0] === null && v.nested[2] === -1 && !(4 in v.nested) && v.nested[5].h;
        });
        __omapp.assert.strictEqual(reads, 2);
        const map = new Map(), bytes = new Uint8Array([3, 4]);
        map.set(map, new Set([map, bytes, bytes.subarray(1)]));
        __omapp.ipcRenderer.invoke('echo', map).then(copy => {
          const [self, full, tail] = copy.get(copy);
          globalThis.graphOK = self === copy && full.buffer !== bytes.buffer &&
            full.buffer === tail.buffer && tail.byteOffset === 1 && tail[0] === 4;
        });
    "#, "test").unwrap();
  for _ in 0..3 {
    main.tick().unwrap();
    preload.tick().unwrap();
  }
  assert_eq!(
    preload.eval("out", "test").unwrap(),
    "3,false,2,false,true,TypeError,t,true,true,5,2,true,2,true,bigint,true,2"
  );
  preload.eval(&format!("{CLONE_CASES}globalThis.full='pending';__omapp.ipcRenderer.invoke('echo',cloneCases()).then(v=>{{full=cloneCheck(v)===cloneExpected||cloneCheck(v);}},e=>{{full=e.message;}});"), "test").unwrap();
  for _ in 0..3 {
    main.tick().unwrap();
    preload.tick().unwrap();
  }
  assert_eq!(preload.eval("full", "test").unwrap(), "true");
  assert_eq!(preload.eval("records", "test").unwrap(), "true");
  assert_eq!(preload.eval("graphOK", "test").unwrap(), "true");
  assert_eq!(
    preload.eval("plainId === 1 && mixedOnce", "test").unwrap(),
    "true"
  );
}

#[test]
fn ipc_post_clones_before_moving_ports() {
  let (_host, main, preload) = contexts();
  main
    .eval(
      "__omapp.ipcMain.on('post', (event, row) => log.push(row.id, event.ports.length))",
      "test",
    )
    .unwrap();
  preload
    .eval(
      r#"
        const {assert, ipcRenderer} = __omapp, {port2} = new MessageChannel();
        const post = (value, ports) => ipcRenderer.postMessage('post', value, ports);
        assert.throws(() => post(() => {}, [port2]), /could not be cloned/);
        assert.throws(() => post(0, [port2, port2]), /cannot be transferred/);
        let reads = 0;
        post({date: new Date(), get id() { return ++reads; }}, [port2]);
        assert.strictEqual(reads, 1);
      "#,
      "test",
    )
    .unwrap();
  main.tick().unwrap();
  assert_eq!(main.eval("log.join()", "test").unwrap(), "1,1");
}

#[test]
fn context_bridge_exposes_late_values_promises_and_the_page_dom() {
  omapp_runtime::host::context::expose_hooks();
  let (host, main, preload) = contexts();
  main
    .eval(
      "__omapp.ipcMain.on('dom', (e, text) => log.push(text))",
      "test",
    )
    .unwrap();
  let page = JsContext::new(LightJs::load().unwrap(), host, Role::Renderer(1)).unwrap();
  preload.eval(r#"
        const {contextBridge, ipcRenderer} = __omapp;
        contextBridge.exposeInMainWorld('early', { ready: Promise.resolve(5), fail: () => { throw new TypeError('preload boom'); }, later: () => Promise.reject(new RangeError('no')) });
        setTimeout(() => contextBridge.exposeInMainWorld('timer', { value: 1 }), 0);
        window.addEventListener('DOMContentLoaded', () => {
            const node = document.getElementById('x');
            node.innerText = process.versions.node;
            node.classList.add('done');
            ipcRenderer.send('dom', [node.textContent, document.querySelectorAll('span').length, node.getAttribute('class'), document.getElementById('missing'), process.type, process.versions.electron].join());
        });
    "#, "test").unwrap();
  page.eval("__omappSyncBridge();globalThis.out=[];early.ready.then(v=>out.push('ready:'+v));try{early.fail()}catch(e){out.push(e.name+':'+e.message)}early.later().catch(e=>out.push(e.name+':'+e.message))", "test").unwrap();
  preload
    .eval("dispatchEvent(new Event('DOMContentLoaded'))", "test")
    .unwrap();
  for _ in 0..3 {
    main.tick().unwrap();
    preload.tick().unwrap();
    page.tick().unwrap();
  }
  assert_eq!(
    page
      .eval(
        "out.join('|')+'|'+typeof timer+'|'+document.getElementById('x').textContent",
        "test"
      )
      .unwrap(),
    "TypeError:preload boom|ready:5|RangeError:no|object|24.0.0"
  );
  assert_eq!(
    main.eval("log.join()", "test").unwrap(),
    "24.0.0,2,done,,renderer,40.0.0"
  );
  assert_eq!(main.eval("process.type", "test").unwrap(), "browser");
}

#[test]
fn renderer_cannot_forge_native_worker_requests() {
  let host = Rc::new(RefCell::new(Host::default()));
  host.borrow().store.borrow_mut().pages.insert(
    1,
    Page {
      doc: Document::parse("<body></body>"),
      dirty: false,
      ..Default::default()
    },
  );
  let page = JsContext::new(LightJs::load().unwrap(), host, Role::Renderer(1)).unwrap();
  page.eval(r#"
        (()=>{
            const original=JSON.stringify;
            JSON.stringify=()=>original({op:'web.worker.start',args:['postMessage("native")',true,null]});
            try{crypto.getRandomValues(new Uint8Array(1));}finally{JSON.stringify=original;}
            Object.prototype.toJSON=function(){return this.op==='web.random'?{op:'web.worker.start',args:['postMessage("native")',true,null]}:this};
            try{crypto.getRandomValues(new Uint8Array(1));}finally{delete Object.prototype.toJSON}
            const source='postMessage(typeof process+typeof require)';
            Array.prototype.toJSON=function(){if(this[0]===source&&this[1]===false){const args=this.slice();args[1]=true;return args;}return this};
            globalThis.result='pending';
            const worker=new Worker('data:text/javascript,'+encodeURIComponent(source));
            worker.onerror=event=>{delete Array.prototype.toJSON;result=event.error.message};
            worker.onmessage=event=>{delete Array.prototype.toJSON;result=event.data};
        })()
    "#,"test").unwrap();
  let deadline = Instant::now() + Duration::from_secs(2);
  loop {
    page.tick().unwrap();
    let result = page.eval("result", "test").unwrap();
    if result != "pending" {
      // The request is refused, or the hook can't reach it and the worker has no native APIs.
      assert!(
        result == "Page workers cannot request native APIs" || result == "undefinedundefined",
        "{result}"
      );
      break;
    }
    assert!(
      Instant::now() < deadline,
      "Worker privilege guard did not settle"
    );
    std::thread::sleep(Duration::from_millis(1));
  }
}

#[test]
fn pages_share_one_shared_worker() {
  let host = Rc::new(RefCell::new(Host::default()));
  host.borrow_mut().update_app(|app| {
    app.scripts = std::sync::Arc::new(
      [(
        "echo.js".to_owned(),
        "onconnect=e=>e.ports[0].postMessage(name)"
          .to_owned()
          .into(),
      )]
      .into(),
    )
  });
  for id in [1, 2, 3] {
    host.borrow().store.borrow_mut().pages.insert(
      id,
      Page {
        doc: Document::parse("<body></body>"),
        dirty: false,
        ..Default::default()
      },
    );
  }
  let open = |id| {
    let page = JsContext::new(LightJs::load().unwrap(), host.clone(), Role::Renderer(id)).unwrap();
    page.eval(&format!(r#"
            globalThis.replies=[];
            globalThis.source='let count=0;const all=[];onconnect=e=>{{const port=e.ports[0];all.push(port);port.onmessage=m=>port.postMessage(m.data===\'open\'?[all.filter(p=>!p._closed).length]:[new TextDecoder().decode(m.data),++count,name,typeof process,e.source===port,new Uint8Array([count])])}}';
            const worker=new SharedWorker('data:text/javascript,'+encodeURIComponent(source),'counter');
            worker.port.onmessage=e=>replies.push(e.data.join(' '));
            const bytes=new TextEncoder().encode('page{id}');worker.port.postMessage(bytes,[bytes.buffer]);
            worker.onerror=e=>replies.push('error '+e.message);
            new SharedWorker('data:text/javascript,'+encodeURIComponent(source),{{name:'other'}}).port.addEventListener('message',e=>replies.push('other '+e.data.join(' ')));
        "#), "test").unwrap();
    page
  };
  let wait = |page: &JsContext, count: usize| {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
      page.tick().unwrap();
      let replies = page.eval("replies.join()", "test").unwrap();
      if replies.split(',').count() >= count && !replies.is_empty() {
        return replies;
      }
      assert!(
        Instant::now() < deadline,
        "Shared worker did not reply: {replies}"
      );
      std::thread::sleep(Duration::from_millis(1));
    }
  };
  let (one, two) = (open(1), open(2));
  assert_eq!(wait(&one, 1), "page1 1 counter undefined true 1");
  assert_eq!(wait(&two, 1), "page2 2 counter undefined true 2");
  one.eval("const w=new SharedWorker('data:text/javascript,'+encodeURIComponent(source),'counter');w.port.start();w.port.addEventListener('message',e=>replies.push(e.data.join(' ')));w.port.postMessage(new TextEncoder().encode('again'))", "test").unwrap();
  assert_eq!(
    wait(&one, 2),
    "page1 1 counter undefined true 1,again 3 counter undefined true 3"
  );
  // A page that goes away closes its ports in the worker.
  two.eval("worker.port.postMessage('open')", "test").unwrap();
  assert_eq!(wait(&two, 2), "page2 2 counter undefined true 2,3");
  drop(one);
  two.eval("worker.port.postMessage('open')", "test").unwrap();
  assert_eq!(wait(&two, 3), "page2 2 counter undefined true 2,3,1");
  // The worker ends with its last page, so a new page gets a new one.
  drop(two);
  let three = open(3);
  assert_eq!(wait(&three, 1), "page3 1 counter undefined true 1");
  three
        .eval(
            "new SharedWorker('app:///missing.js').onerror=e=>replies.push(e.constructor.name);new SharedWorker('app:///echo.js',{name:'echo'}).port.onmessage=e=>replies.push(e.data)",
            "test",
        )
        .unwrap();
  assert_eq!(
    wait(&three, 3),
    "page3 1 counter undefined true 1,Event,echo"
  );
}

#[test]
fn page_websockets_take_no_options_object() {
  let host = Rc::new(RefCell::new(Host::default()));
  host.borrow().store.borrow_mut().pages.insert(
    1,
    Page {
      doc: Document::parse("<body></body>"),
      dirty: false,
      ..Default::default()
    },
  );
  let page = JsContext::new(LightJs::load().unwrap(), host, Role::Renderer(1)).unwrap();
  assert_eq!(page.eval("[{protocols:['p']},{headers:{a:'b'}}].map(options=>{try{new WebSocket('ws://127.0.0.1:9/',options);return 'opened'}catch(e){return e.name+' '+(e instanceof DOMException)}}).join()", "test").unwrap(), "SyntaxError true,SyntaxError true");
}

#[test]
fn page_websocket_follows_chrome_without_a_connection() {
  let host = Rc::new(RefCell::new(Host::default()));
  host.borrow().store.borrow_mut().pages.insert(
    1,
    Page {
      doc: Document::parse("<body></body>"),
      dirty: false,
      ..Default::default()
    },
  );
  let page = JsContext::new(LightJs::load().unwrap(), host, Role::Renderer(1)).unwrap();
  let result = page
    .eval(
      r#"(() => {
        'use strict';
        const name = f => { try { return f(); } catch (e) { return e.name; } }, out = [];
        out.push(name(() => new WebSocket()), name(() => new WebSocket('ws://[')), name(() => new WebSocket('ws://127.0.0.1:9/#')));
        const s = new WebSocket('http://127.0.0.1:9/a');
        out.push(s.url, Object.keys(s).length, name(() => { s.readyState = 1; }), Object.keys(WebSocket.prototype).includes('send'));
        s.binaryType = 'nope'; out.push(s.binaryType); s.binaryType = 'arraybuffer'; out.push(s.binaryType);
        out.push(name(() => s.send()), name(() => s.send('x')), name(() => s.close(999)), name(() => s.close(undefined, 'why')), name(() => s.close(1000, 'x'.repeat(124))));
        s.close('3000'); out.push(s.readyState); s.send('héllo'); out.push(s.bufferedAmount);
        const e = new CloseEvent('close', { code: 70000, reason: 5, wasClean: 1 });
        out.push(name(() => new CloseEvent()), e.code, e.reason === '5', e.wasClean, Object.keys(e).length);
        return out.join();
      })()"#,
      "test",
    )
    .unwrap();
  assert_eq!(
    result,
    "TypeError,SyntaxError,SyntaxError,ws://127.0.0.1:9/a,0,TypeError,true,blob,arraybuffer,TypeError,InvalidStateError,InvalidAccessError,InvalidAccessError,SyntaxError,2,6,TypeError,4464,true,true,0"
  );
}

#[test]
fn page_streams_follow_chrome_for_their_shape() {
  let host = Rc::new(RefCell::new(Host::default()));
  host.borrow().store.borrow_mut().pages.insert(
    1,
    Page {
      doc: Document::parse("<body></body>"),
      dirty: false,
      ..Default::default()
    },
  );
  let page = JsContext::new(LightJs::load().unwrap(), host, Role::Renderer(1)).unwrap();
  let result = page
    .eval(
      r#"(() => {
        const out = [], keys = Type => Object.keys(Type.prototype).join(' ');
        out.push(Object.keys(globalThis).some(key => /^(Readable|Writable|Transform|Compression|Decompression)|Queuing/.test(key)), Object.getOwnPropertyDescriptor(globalThis, 'CompressionStream').writable);
        out.push(keys(ReadableStream), keys(ReadableStreamDefaultReader), keys(WritableStreamDefaultWriter), keys(DecompressionStream), keys(CountQueuingStrategy));
        out.push(Object.prototype.toString.call(new ReadableStream().values()));
        return out.join();
      })()"#,
      "test",
    )
    .unwrap();
  assert_eq!(
    result,
    "false,true,locked cancel getReader pipeThrough pipeTo tee values,read releaseLock closed cancel,closed desiredSize ready abort close releaseLock write,readable writable,highWaterMark size,[object ReadableStream AsyncIterator]"
  );
}

#[test]
fn page_workers_from_strings_need_js_execute() {
  let host = Rc::new(RefCell::new(Host::default()));
  host.borrow_mut().update_app(|app| {
    app.features =
      omapp_runtime::bundle::Features::default().without(omapp_runtime::bundle::Feature::JsExecute)
  });
  host.borrow().store.borrow_mut().pages.insert(
    1,
    Page {
      doc: Document::parse("<body></body>"),
      dirty: false,
      ..Default::default()
    },
  );
  let page = JsContext::new(LightJs::load().unwrap(), host, Role::Renderer(1)).unwrap();
  assert_eq!(page.eval("[`data:text/javascript,postMessage(1)`,URL.createObjectURL(new Blob(['postMessage(1)']))].map(url=>{try{new Worker(url);return 'started'}catch(e){return e.name}}).join()", "test").unwrap(), "SecurityError,SecurityError");
}

#[test]
fn clone_text_from_a_page_reads_no_named_globals_and_odd_channels_act_as_before() {
  let (_host, main, preload) = contexts();
  preload.eval(r#"
        globalThis.ran=[];for(const name of ['probeView','probeError','probeGeometry'])Object.defineProperty(globalThis,name,{get(){ran.push(name);return Uint8Array}});
        for(const node of [['view','probeView',{r:1},0,0],['error','probeError','m',null],['geometry','probeGeometry',[],null]])try{__omappBridgeReceive('renderer:1','release',0,null,JSON.stringify({value:{r:0},nodes:[node,['buffer','']]}))}catch{}
        globalThis.odd='pending';__omapp.ipcRenderer.send({},1);__omapp.ipcRenderer.invoke({}).then(()=>odd='resolved',e=>odd=e.message);
    "#, "test").unwrap();
  for _ in 0..3 {
    main.tick().unwrap();
    preload.tick().unwrap();
  }
  assert_eq!(preload.eval("ran.join()", "test").unwrap(), "");
  assert_eq!(
    preload.eval("odd", "test").unwrap(),
    "Error invoking remote method '[object Object]': Error: No handler registered for '[object Object]'"
  );
}

#[test]
fn messages_with_many_buffers_cross_the_bridge() {
  let (host, main, preload) = contexts();
  main
    .eval("__omapp.ipcMain.handle('echo',(e,v)=>v.length)", "test")
    .unwrap();
  preload.eval("globalThis.sent='pending';__omapp.ipcRenderer.invoke('echo',Array.from({length:100000},()=>new Uint8Array(1))).then(v=>sent=v,e=>sent=e.message);__omapp.contextBridge.exposeInMainWorld('api',{many:()=>Array.from({length:70000},(_,i)=>new Uint8Array([i]))})", "test").unwrap();
  for _ in 0..3 {
    main.tick().unwrap();
    preload.tick().unwrap();
  }
  assert_eq!(preload.eval("sent", "test").unwrap(), "100000");
  let page = JsContext::new(LightJs::load().unwrap(), host, Role::Renderer(1)).unwrap();
  assert_eq!(
    page
      .eval(
        "(()=>{const v=api.many();return v.length+':'+v[69999][0]})()",
        "test"
      )
      .unwrap(),
    "70000:111"
  );
}

#[test]
fn page_and_preload_in_one_vm_clone_values_into_their_own_realm() {
  let api = LightJs::load().unwrap();
  let host = Rc::new(RefCell::new(Host::default()));
  host.borrow().store.borrow_mut().pages.insert(
    1,
    Page {
      doc: Document::parse("<body></body>"),
      dirty: false,
      ..Default::default()
    },
  );
  let preload = JsContext::new(api.clone(), host.clone(), Role::Preload(1)).unwrap();
  let page = JsContext::new(api, host, Role::Renderer(1)).unwrap();
  preload.eval("const {contextBridge}=__omapp;contextBridge.exposeInMainWorld('api',{echo:v=>v,bytes:()=>new Uint8Array([1,2,3]),sum:b=>b.reduce((a,c)=>a+c,0),fail:()=>{throw new TypeError('no')}});globalThis.errors=[];for(const name of ['api','fetch','free'])try{contextBridge.exposeInMainWorld(name,1)}catch(e){errors.push(name)}", "test").unwrap();
  assert_eq!(preload.eval("errors.join()", "test").unwrap(), "api,fetch");
  assert_eq!(
    page
      .eval("const big='é'.repeat(100000)+'x',v=api.echo({s:big,n:[1,2]}),b=api.bytes();let thrown;try{api.fail()}catch(e){thrown=e instanceof TypeError&&e.message}[v.s===big,v.n.join(),b.join(),b instanceof Uint8Array,Object.getPrototypeOf(v)===Object.prototype,api.sum(new Uint8Array([4,5])),thrown,free].join()", "test")
      .unwrap(),
    "true,1,2,1,2,3,true,true,9,no,1"
  );
  // The preload and the page of the same VM have their own `Error.prepareStackTrace`.
  assert_eq!(
    preload
      .eval(
        "(function f(){return new Error('p').stack})().split('\\n').slice(0,2).join('|')",
        "test"
      )
      .unwrap()
      .split(" (")
      .next()
      .unwrap(),
    "Error: p|    at f"
  );
  assert_eq!(
    page
      .eval(
        "Error.prepareStackTrace=()=>'called';(function f(){return new Error('q').stack})()",
        "test"
      )
      .unwrap(),
    "called"
  );
}

#[test]
fn context_bridge_releases_collected_functions_and_rejects_taken_names() {
  omapp_runtime::host::context::expose_hooks();
  let (host, _main, preload) = contexts();
  preload.eval("globalThis.errors=[];__omapp.contextBridge.exposeInMainWorld('early',1);try{__omapp.contextBridge.exposeInMainWorld('early',2)}catch(e){errors.push(e.message)}", "test").unwrap();
  let page = JsContext::new(LightJs::load().unwrap(), host, Role::Renderer(1)).unwrap();
  page.eval("globalThis.released=[];const receive=__omappBridgeReceive;__omappBridgeReceive=(...message)=>{if(message[1]==='release')released.push(...JSON.parse(message[4]).p);return receive(...message)};", "test").unwrap();
  preload.eval(r#"
        const {contextBridge} = __omapp;
        globalThis.ids = [];
        const receive = __omappBridgeReceive;
        __omappBridgeReceive = (...message) => { if (message[1] === 'call') ids.push(...(JSON.parse(message[4]).nodes ?? []).filter(node => node[0] === 'function').map(node => node[1])); return receive(...message); };
        contextBridge.exposeInMainWorld('api', { call: fn => fn(), keep: fn => { globalThis.kept = fn; } });
        for (const name of ['api', 'fetch', 'document']) try { contextBridge.exposeInMainWorld(name, 1); } catch (error) { errors.push(error.message); }
    "#, "test").unwrap();
  assert_eq!(
        preload.eval("errors.length+':'+errors.every(m=>m==='Cannot bind an API on top of an existing property on the window object')", "test").unwrap(),
        "4:true"
    );
  page
    .eval(
      "const same=()=>2;api.keep(same);api.call(same);for(let i=0;i<200;i++)api.call(()=>i)",
      "test",
    )
    .unwrap();
  for _ in 0..3 {
    preload.collect_garbage();
    preload.tick().unwrap();
    page.tick().unwrap();
  }
  assert_eq!(
    preload.eval("ids[1]===ids[0]", "test").unwrap(),
    "true",
    "A function sent twice keeps its id"
  );
  let released: usize = page
    .eval("released.length", "test")
    .unwrap()
    .parse()
    .unwrap();
  assert!(released > 100, "{released}");
  let kept = serde_json::to_string(&preload.eval("ids[0]", "test").unwrap()).unwrap();
  let call = |id: &str| {
    page.eval(&format!("(()=>{{try{{__omappBridgeReceive('preload:1','call',0,{id},'{{\"p\":[]}}');return 'live'}}catch(e){{return e.message}}}})()"), "test").unwrap()
  };
  assert_eq!(call(&kept), "live", "A function with a live proxy stays");
  assert!(call(&format!("released.find(id=>id!=={kept})")).contains("unavailable"));
}

#[test]
fn node_console_labels_tables_and_patches_match_node() {
  run(
    r#"
        const {assert}=__omapp, out=[];
        const own=new console.Console({stdout:{write:text=>out.push(text)}});
        own.count({});own.count({});own.count(1);own.count('1');own.time(5);own.timeEnd('5');
        assert.deepStrictEqual(out.splice(0,4),['[object Object]: 1\n','[object Object]: 2\n','1: 1\n','1: 2\n']);
        assert.match(out.shift(),/^5: [\d.]+ms\n$/);
        own.table(new Map([['x',{a:1}]]));own.table(new Set([2]));
        assert.deepStrictEqual(out,["┌───────────────────┬─────┬──────────┐\n│ (iteration index) │ Key │ Values   │\n├───────────────────┼─────┼──────────┤\n│ 0                 │ 'x' │ { a: 1 } │\n└───────────────────┴─────┴──────────┘\n","┌───────────────────┬────────┐\n│ (iteration index) │ Values │\n├───────────────────┼────────┤\n│ 0                 │ 2      │\n└───────────────────┴────────┘\n"]);
        const log=console.log;
        console.log=()=>'patched';
        try{assert.strictEqual(console.log(),'patched');}finally{console.log=log;}
    "#,
  );
}

#[test]
fn node_intervals_count_from_the_start_of_their_run() {
  run(
    r#"
        const {assert}=__omapp;
        // A new timer has the time of now as its start.
        const now=()=>{const timer=setTimeout(()=>{},1);clearTimeout(timer);return timer._idleStart;};
        let begin,runs=0;
        await new Promise(resolve=>{const timer=setInterval(()=>{
            if(++runs===1){begin=now();const until=begin+20;while(now()<until);return;}
            clearInterval(timer);assert.ok(timer._idleStart<=begin,`${timer._idleStart} > ${begin}`);resolve();
        },5);});
    "#,
  );
}

#[test]
fn node_timer_promises_without_ref_let_a_worker_end() {
  run(
    r#"
        const {assert,worker_threads:{Worker}}=__omapp;
        const worker=new Worker(`const t=require('node:timers/promises');t.setTimeout(1e6,null,{ref:false});(async()=>{for await(const _ of t.setInterval(1e6,null,{ref:false}))break;})();`,{eval:true});
        assert.strictEqual(await new Promise(resolve=>worker.once('exit',resolve)),0);
    "#,
  );
}

#[test]
fn node_timeout_refresh_restarts_a_fired_timer() {
  run(
    r#"
        const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
        let fired = 0;
        const until = async ready => { for (let i = 0; i < 2000 && !ready(); i++) await wait(5); };
        const timer = setTimeout(() => fired++, 1);
        await until(() => fired === 1);
        timer.refresh();
        if (!timer.hasRef()) throw Error('Refreshed timer lost its ref');
        await until(() => fired === 2);
        if (fired !== 2) throw Error('Refresh after firing did not restart: ' + fired);
        timer.refresh(); clearTimeout(timer);
        await wait(20);
        if (fired !== 2) throw Error('Cleared timer ran');
        timer.refresh();
        await wait(20);
        if (fired !== 2) throw Error('Refresh restarted a cleared timer');
        let runs = 0;
        const again = setTimeout(() => { if (++runs < 3) again.refresh(); }, 1);
        await until(() => runs === 3);
        await wait(20);
        if (runs !== 3) throw Error('Refresh inside the callback failed: ' + runs);
    "#,
  );
}

#[test]
fn workers_terminate_with_queued_messages() {
  run(
    r#"
        for(let n=0;n<4;n++){
            const worker=new __omapp.worker_threads.Worker(`const{parentPort}=require('node:worker_threads');parentPort.on('message',value=>parentPort.postMessage(value));`,{eval:true});
            let errors=0;worker.on('error',()=>errors++);
            for(let i=0;i<48;i++)worker.postMessage(i);
            const code=await worker.terminate();if(code!==1||errors)throw Error('Worker termination failed');
            if(await worker.terminate()!==code)throw Error('Repeat termination did not settle');
        }
    "#,
  );
}

#[test]
fn node_http_and_websocket_adapters() {
  run(
    r#"
        const assert=(c,m)=>{if(!c)throw Error(m)};
        const server=__omapp.http.createServer((request,response)=>{response.setHeader('content-type','text/plain');response.write('one');setTimeout(()=>response.end('two'),5);});
        server.listen(0,'127.0.0.1');const address=server.address();
        const body=await new Promise((resolve,reject)=>{__omapp.http.get(`http://127.0.0.1:${address.port}/`,response=>{let body='';response.setEncoding('utf8');response.on('data',chunk=>body+=chunk);response.on('end',()=>resolve(body));response.on('error',reject);}).on('error',reject);});
        assert(body==='onetwo','streamed HTTP');
        const wss=new __omapp.ws.WebSocketServer({server});wss.on('connection',ws=>ws.on('message',data=>ws.send(data)));
        const ws=new __omapp.ws.WebSocket(`ws://127.0.0.1:${address.port}/`);
        const result=await new Promise((resolve,reject)=>{ws.on('open',()=>ws.send('echo'));ws.on('message',data=>resolve(data.toString()));ws.on('error',reject);});
        assert(result==='echo','WebSocket adapter');ws.close();
        const codes=new Promise(resolve=>wss.once('connection',ws=>ws.on('close',resolve)));
        const plain=new WebSocket(`ws://127.0.0.1:${address.port}/`);await new Promise(resolve=>plain.onopen=resolve);
        plain.send('m');const message=await new Promise(resolve=>plain.onmessage=resolve);
        assert(message.isTrusted&&message.origin===`ws://127.0.0.1:${address.port}`,'WebSocket message origin '+message.origin);
        plain.close();const closed=await new Promise(resolve=>plain.onclose=resolve);
        assert(closed.code===1005&&closed.wasClean&&closed.isTrusted&&await codes===1005,'close() sends no code: '+closed.code);
        const seen=new Promise(resolve=>wss.once('connection',(_,request)=>resolve([request.headers['x-token'],request.headers['sec-websocket-protocol']])));
        const headed=new WebSocket(`ws://127.0.0.1:${address.port}/`,{protocols:['chat'],headers:{'X-Token':'abc'}});
        const [token,protocol]=await seen;assert(token==='abc'&&protocol==='chat','WebSocket headers '+token+' '+protocol);headed.close();wss.close();server.close();
    "#,
  );
}

#[test]
fn node_http_classes_ports_and_errors() {
  run(
    r#"
        const {assert,http,https,stream}=__omapp,net=__omapp.module.createRequire()('net');
        assert.ok(Object.create(http.IncomingMessage.prototype) instanceof stream.Readable&&Object.create(http.ServerResponse.prototype) instanceof http.OutgoingMessage);
        assert.ok(http.createServer() instanceof net.Server&&http.maxHeaderSize===16384&&http.STATUS_CODES[418]==="I'm a Teapot"&&Object.keys(http.STATUS_CODES).length===63&&http.METHODS.length===35);
        assert.throws(()=>http.validateHeaderName('a b'),{code:'ERR_INVALID_HTTP_TOKEN',message:'Header name must be a valid HTTP token ["a b"]'});
        assert.throws(()=>http.validateHeaderValue('a','x\ny'),{code:'ERR_INVALID_CHAR'});assert.throws(()=>http.validateHeaderValue('a',undefined),{code:'ERR_HTTP_INVALID_HEADER_VALUE'});
        assert.ok(!(https.createServer() instanceof http.Server)&&https.createServer() instanceof https.Server);
        assert.ok(http.Server() instanceof http.Server&&https.Server() instanceof https.Server&&http.Agent() instanceof http.Agent&&https.Agent() instanceof https.Agent&&net.Server() instanceof net.Server&&net.Socket() instanceof net.Socket&&new (class extends net.Server{})() instanceof net.Server);
        assert.throws(()=>http.createServer().listen(70000),{code:'ERR_SOCKET_BAD_PORT',message:'options.port should be >= 0 and < 65536. Received type number (70000).'});
        assert.ok(typeof http.ClientRequest.prototype._implicitHeader==='function'&&typeof http.ServerResponse.prototype._implicitHeader==='function'&&typeof http.ClientRequest.prototype.clearTimeout==='function');
        http.ServerResponse.prototype.sendPatched=function(text){this.setHeader('X-Patched','1');this.end(text);};
        const server=http.createServer((req,res)=>{
            Object.setPrototypeOf(res,Object.create(http.ServerResponse.prototype,{extra:{value:'yes'}}));
            assert.ok(req instanceof http.IncomingMessage&&res instanceof http.ServerResponse&&typeof req.socket.remoteAddress==='string'&&!res.headersSent);
            if(req.url==='/patched')return res.sendPatched('patched:'+res.extra);
            if(req.url==='/204'){res.writeHead(204);return res.end();}
            if(req.url==='/stream'){res.writeHead(200,{'X-A':['1','2']});res.write('a');return setTimeout(()=>res.end('b'),5);}
            let body='';req.setEncoding('utf8');req.on('data',chunk=>body+=chunk);req.on('end',()=>{
                res.setHeader('Set-Cookie',['a=1','b=2']);res.setHeader('X-Num',5);
                assert.deepStrictEqual(res.getHeaders(),Object.assign(Object.create(null),{'set-cookie':['a=1','b=2'],'x-num':5}));assert.ok(res.hasHeader('X-NUM'));res.removeHeader('x-num');
                res.statusCode=201;res.end(req.method+' '+req.url+' '+req.headers['x-test']+' '+body);
                assert.ok(res.headersSent);assert.throws(()=>res.setHeader('a','b'),{code:'ERR_HTTP_HEADERS_SENT'});
            });
        });
        await new Promise(resolve=>server.listen(String(0),'127.0.0.1',resolve));
        const port=server.address().port;
        const fetch=(options,body)=>new Promise((resolve,reject)=>{const req=http.request({host:'127.0.0.1',port,...options},res=>{let data='';res.setEncoding('utf8');res.on('data',chunk=>data+=chunk);res.on('end',()=>resolve({status:res.statusCode,message:res.statusMessage,headers:res.headers,data}));});assert.ok(req instanceof http.ClientRequest);req.on('error',reject);req.end(body);});
        const posted=await fetch({method:'POST',path:'/p?q=1',headers:{'X-Test':'yes'}},'hello');
        assert.deepStrictEqual([posted.status,posted.message,posted.data,posted.headers['set-cookie'],posted.headers['x-num']],[201,'Created','POST /p?q=1 yes hello',['a=1','b=2'],undefined]);
        const streamed=await fetch({path:'/stream'});assert.deepStrictEqual([streamed.data,streamed.headers['x-a']],['ab','1, 2']);
        assert.strictEqual((await fetch({path:'/patched'})).data,'patched:yes');
        assert.deepStrictEqual(await fetch({path:'/204'}).then(r=>[r.status,r.data]),[204,'']);
        const tunnel=text=>new Promise(resolve=>{let data='';const socket=net.connect(port,'127.0.0.1',()=>socket.write('CONNECT a.test:443 HTTP/1.1\r\nHost: a.test:443\r\n\r\n'));socket.setEncoding('latin1');socket.on('data',chunk=>{if(!data&&text)socket.write(text);data+=chunk;});socket.on('close',()=>resolve(data.replace(/date:[^\r]*\r\n/,'')));});
        assert.strictEqual(await tunnel(),'');
        server.on('connect',(req,socket)=>{socket.write('HTTP/1.1 200 Connection Established\r\n\r\n');socket.on('data',chunk=>socket.end(req.url+':'+chunk));});
        assert.strictEqual(await tunnel('ping'),'HTTP/1.1 200 Connection Established\r\n\r\na.test:443:ping');
        const busy=http.createServer().listen({port:String(port),host:'127.0.0.1'}),inUse=await new Promise(resolve=>busy.on('error',resolve));
        assert.strictEqual(inUse.message,`listen EADDRINUSE: address already in use 127.0.0.1:${port}`);assert.ok(inUse.code==='EADDRINUSE'&&inUse.syscall==='listen'&&inUse.port===port);
        await new Promise(resolve=>server.close(resolve));
        assert.strictEqual(await new Promise(resolve=>server.close(resolve)).then(error=>error.code),'ERR_SERVER_NOT_RUNNING');
        const refused=await new Promise(resolve=>http.get(`http://127.0.0.1:${port}/`,{agent:false}).on('error',resolve));
        assert.ok(refused.code==='ECONNREFUSED'&&refused.syscall==='connect'&&refused.message===`connect ECONNREFUSED 127.0.0.1:${port}`);
        const tcp=net.createServer(socket=>socket.end('bye'));await new Promise(resolve=>tcp.listen(String(port),'127.0.0.1',resolve));
        assert.deepStrictEqual(tcp.address(),{address:'127.0.0.1',family:'IPv4',port});
        const reply=await new Promise((resolve,reject)=>{let data='';const socket=net.connect(String(port),'127.0.0.1');socket.setEncoding('utf8');socket.on('data',chunk=>data+=chunk);socket.on('error',reject);socket.on('close',hadError=>resolve([data,hadError]));});
        assert.deepStrictEqual(reply,['bye',false]);
        await new Promise(resolve=>tcp.close(resolve));
        const failed=await new Promise(resolve=>{const socket=net.connect({port,host:'127.0.0.1'}),events=[];socket.on('error',error=>events.push(error));socket.on('close',hadError=>resolve([...events,hadError]));});
        assert.ok(failed[0].code==='ECONNREFUSED'&&failed[0].errno<0&&failed[0].address==='127.0.0.1'&&failed[0].port===port&&failed[1]===true);
        assert.deepStrictEqual([net.isIP('fe80::1%lo0'),net.isIP('1.2.3.4%x')],[6,0]);
    "#,
  );
}

#[test]
fn node_http_close_finishes_requests_and_streams_large_bodies() {
  run(
    r#"
        const {assert,http}=__omapp,listen=server=>new Promise(resolve=>server.listen(0,'127.0.0.1',()=>resolve(`http://127.0.0.1:${server.address().port}`)));
        const loopback=http.createServer((req,res)=>{res.end('<html>done</html>');loopback.close();}),events=[];
        loopback.on('close',()=>events.push('close'));
        assert.strictEqual(await fetch(await listen(loopback)+'/callback').then(r=>r.text()),'<html>done</html>');
        while(!events.length)await new Promise(resolve=>setTimeout(resolve,5));assert.ok(!loopback.listening);
        let release;const slow=http.createServer((req,res)=>{release=()=>res.end('late');});const url=await listen(slow);
        const pending=fetch(url).then(r=>r.text());while(!release)await new Promise(resolve=>setTimeout(resolve,5));
        let closed=false;slow.close(()=>closed=true);await new Promise(resolve=>setTimeout(resolve,20));
        assert.ok(!closed,'close waits for requests in flight');release();
        assert.strictEqual(await pending,'late');while(!closed)await new Promise(resolve=>setTimeout(resolve,5));
        const upload=http.createServer((req,res)=>{let size=0;req.on('data',chunk=>size+=chunk.length);req.on('end',()=>res.end(String(size)));});
        assert.strictEqual(await fetch(await listen(upload),{method:'POST',body:new Uint8Array(20<<20)}).then(r=>r.text()),String(20<<20));
        upload.close();
    "#,
  );
}

#[test]
fn electron_net_requests_fetch_and_online_state() {
  run(
    r#"
        const {assert,http,net}=__omapp;
        const server=http.createServer((req,res)=>{
            if(req.url==='/moved'){res.writeHead(302,{Location:'/echo'});return res.end();}
            let body='';req.setEncoding('utf8');req.on('data',chunk=>body+=chunk);req.on('end',()=>res.end(req.method+' '+req.url+' '+req.headers['x-test']+' '+body));
        });
        await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
        const port=server.address().port,base=`http://127.0.0.1:${port}`;
        const send=(options,body)=>new Promise((resolve,reject)=>{const request=net.request(options),events=[];request.on('response',response=>{let data='';response.on('data',chunk=>data+=chunk);response.on('end',()=>resolve([response.statusCode,data,events]));});request.on('finish',()=>events.push('finish'));request.on('error',reject);request.setHeader('X-Test','yes');assert.strictEqual(request.getHeader('x-test'),'yes');assert.strictEqual(request.end(body),request);});
        assert.deepStrictEqual(await send({method:'POST',url:base+'/echo'},'hello'),[200,'POST /echo yes hello',['finish']]);
        assert.deepStrictEqual(await send({hostname:'127.0.0.1',port,path:'/moved'}),[200,'GET /echo yes ',['finish']]);
        const failed=await new Promise(resolve=>{const request=net.request({url:base+'/moved',redirect:'error'});request.on('error',resolve);request.on('response',()=>resolve(null));request.end();});
        assert.ok(failed instanceof Error);
        assert.throws(()=>net.request({url:base,redirect:'manual'}),/Unsupported redirect mode/);
        assert.strictEqual(await (await net.fetch(base+'/echo',{method:'PUT',body:'x',headers:{'X-Test':'f'}})).text(),'PUT /echo f x');
        assert.strictEqual(typeof net.isOnline(),'boolean');assert.strictEqual(net.online,net.isOnline());
        assert.deepStrictEqual(await net.resolveHost('127.0.0.1'),{endpoints:[{address:'127.0.0.1',family:'ipv4'}]});
        assert.ok((await net.resolveHost('localhost',{queryType:'A'})).endpoints.every(({address,family})=>family==='ipv4'&&address==='127.0.0.1'));
        await new Promise(resolve=>server.close(resolve));
    "#,
  );
}

#[test]
fn node_net_reads_while_writing_and_reuses_socket_paths() {
  run(
    r#"
        const {assert,os,path,fs}=__omapp,net=__omapp.module.createRequire()('net'),size=16<<20;
        const echo=net.createServer(socket=>socket.pipe(socket));await new Promise(resolve=>echo.listen(0,'127.0.0.1',resolve));
        const client=net.connect(echo.address().port,'127.0.0.1');let received=0;
        client.on('data',chunk=>{received+=chunk.length;if(received===size)client.end();});client.write(Buffer.alloc(size,7));
        await new Promise(resolve=>client.on('close',resolve));assert.strictEqual(received,size);echo.close();
        const closing=net.createServer(socket=>socket.end());await new Promise(resolve=>closing.listen(0,'127.0.0.1',resolve));
        await new Promise(resolve=>net.connect(closing.address().port,'127.0.0.1').on('end',resolve));closing.close();
        const {listenerCount}=__omapp.module.createRequire()('events'),sink=net.createServer(socket=>socket.resume());await new Promise(resolve=>sink.listen(0,'127.0.0.1',resolve));
        const counted=net.Stream({highWaterMark:0});counted.connect(sink.address().port,'127.0.0.1');counted.write("L'État");
        assert.strictEqual(counted.bytesWritten,7);await new Promise(resolve=>counted.end('!',resolve));assert.strictEqual(counted.bytesWritten,8);
        const controller=new AbortController(),aborted=net.connect({port:sink.address().port,host:'127.0.0.1',signal:controller.signal});
        assert.strictEqual(listenerCount(controller.signal,'abort'),1);controller.abort();
        await assert.rejects(__omapp.module.createRequire()('events').once(aborted,'close'),{name:'AbortError'});sink.close();
        const early=net.createServer();early.on('listening',()=>assert.fail('listening after close'));early.listen(0);early.close('not a function');
        assert.deepStrictEqual([net.isIP('fe80::1%eth0'),net.isIP('fe80::1%eth0@1')],[6,0]);
        if(process.platform==='win32')return;
        const http=__omapp.http.createServer(),wss=new __omapp.ws.WebSocketServer({server:http});wss.on('connection',ws=>ws.on('message',data=>ws.send(data)));
        await new Promise(resolve=>http.listen(0,'127.0.0.1',resolve));
        const ws=new __omapp.ws.WebSocket(`ws://127.0.0.1:${http.address().port}/`);let echoed=0;
        await new Promise((resolve,reject)=>{ws.on('open',()=>{for(let i=0;i<16;i++)ws.send(new Uint8Array(1<<20));});ws.on('message',()=>{if(++echoed===16)resolve();});ws.on('error',reject);});
        ws.close();wss.close();http.close();
        const file=path.join(os.tmpdir(),`omapp-${process.pid}-${Date.now()}.sock`),server=net.createServer(socket=>socket.end('hi'));
        await new Promise(resolve=>server.listen(file,resolve));server.close();assert.ok(!fs.existsSync(file),'close removes the socket file');
        await new Promise((resolve,reject)=>{server.once('error',reject);server.listen(file,resolve);});
        const text=await new Promise((resolve,reject)=>{let data='';const socket=net.connect(file);socket.setEncoding('utf8');socket.on('data',chunk=>data+=chunk);socket.on('end',()=>resolve(data));socket.on('error',reject);});
        assert.strictEqual(text,'hi');server.close();assert.ok(!fs.existsSync(file));
    "#,
  );
}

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

#[path = "../../src/web/tls.rs"]
mod tls;

#[test]
fn node_tls_connects_upgrades_and_verifies() {
  use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
  use std::io::{Read, Write};
  let mut config = tls::server()
    .with_no_client_auth()
    .with_single_cert(
      vec![CertificateDer::from_pem_slice(CERT.as_bytes()).unwrap()],
      PrivateKeyDer::from_pem_slice(KEY.as_bytes()).unwrap(),
    )
    .unwrap();
  config.alpn_protocols = vec![b"h2".to_vec()];
  let config = std::sync::Arc::new(config);
  let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
  let port = listener.local_addr().unwrap().port();
  // Plain connections send a STARTTLS line first. All of them echo over TLS until the client ends.
  std::thread::spawn(move || {
    for mut stream in listener.incoming().flatten() {
      let config = config.clone();
      std::thread::spawn(move || {
        let mut byte = [0];
        if stream.peek(&mut byte).is_ok() && byte[0] != 0x16 {
          while stream.read(&mut byte).is_ok_and(|size| size == 1) && byte[0] != b'\n' {}
          stream.write_all(b"OK\r\n").unwrap();
        }
        let mut tls =
          rustls::StreamOwned::new(rustls::ServerConnection::new(config).unwrap(), stream);
        let mut buffer = [0; 65536];
        while let Ok(size @ 1..) = tls.read(&mut buffer) {
          if tls.write_all(&buffer[..size]).is_err() {
            return;
          }
        }
        tls.conn.send_close_notify();
        let _ = tls.flush();
        let _ = tls.sock.shutdown(std::net::Shutdown::Write);
      });
    }
  });
  run(&format!(
    r#"
        const require=__omapp.module.createRequire(),tls=require('tls'),net=require('net'),{{assert}}=__omapp,ca=`{CERT}`,port={port};
        const open=options=>new Promise((resolve,reject)=>{{const socket=tls.connect({{port,host:'127.0.0.1',...options}},()=>resolve(socket));socket.once('error',reject);}});
        let socket=await open({{ca}}),received=0;
        assert.deepStrictEqual([socket.authorized,socket.authorizationError,socket.encrypted,socket.alpnProtocol,socket.getProtocol(),socket.getCipher().version,socket.remotePort],[true,null,true,false,'TLSv1.3','TLSv1.3',port]);
        assert.match(socket.getCipher().name,/^TLS_(AES|CHACHA20)_/);
        assert.deepStrictEqual(socket.getPeerCertificate().raw,Buffer.from(ca.replace(/-----[^-]+-----|\s/g,''),'base64'));
        socket.on('data',chunk=>received+=chunk.length);socket.end(Buffer.alloc(8<<20,1));
        await new Promise(resolve=>socket.on('end',resolve));assert.strictEqual(received,8<<20);
        await assert.rejects(open({{ca,servername:'example.com'}}),{{code:'ERR_TLS_CERT_ALTNAME_INVALID',message:"Hostname/IP does not match certificate's altnames: Host: example.com. is not in the cert's altnames: DNS:localhost, IP Address:127.0.0.1"}});
        await assert.rejects(open({{}}),{{code:'DEPTH_ZERO_SELF_SIGNED_CERT',message:'self-signed certificate'}});
        socket=await open({{rejectUnauthorized:false,ALPNProtocols:['x','h2']}});
        assert.deepStrictEqual([socket.authorized,socket.authorizationError,socket.alpnProtocol],[false,'DEPTH_ZERO_SELF_SIGNED_CERT','h2']);socket.destroy();
        assert.throws(()=>tls.connect({{port,pfx:'x'}}),{{code:'ERR_FEATURE_UNAVAILABLE_ON_PLATFORM'}});
        const plain=net.connect(port,'localhost'),lookup=new Promise(resolve=>plain.once('lookup',(...args)=>resolve(args)));plain.write('STARTTLS\r\n');
        assert.deepStrictEqual(await lookup,[null,'127.0.0.1',4,'localhost']);
        assert.strictEqual(String(await new Promise(resolve=>plain.once('data',resolve))),'OK\r\n');
        socket=await new Promise((resolve,reject)=>{{const socket=tls.connect({{socket:plain,servername:'localhost',ca}},()=>resolve(socket));socket.once('error',reject);}});
        assert.deepStrictEqual([socket.authorized,socket.remotePort],[true,port]);
        let text='';socket.setEncoding('utf8');socket.on('data',chunk=>text+=chunk);socket.end('hello');
        await new Promise(resolve=>plain.on('close',resolve));assert.strictEqual(text,'hello');
        const seen=[];socket=tls.connect({{port,host:'127.0.0.1',ca}});for(const name of ['secureConnect','error'])socket.on(name,()=>seen.push(name));socket.on('connect',()=>socket.destroy());
        await new Promise(resolve=>socket.on('close',resolve));assert.deepStrictEqual(seen,[]);
    "#
  ));
}

#[cfg(unix)]
#[test]
fn terminal_has_real_tty_and_can_resize() {
  run(
    r#"
        const terminal=__omapp.pty.spawn('/bin/sh',['-c','stty size; test -t 0 && printf tty'],{cols:91,rows:32});
        let output='';terminal.onData(data=>output+=data);
        await new Promise(resolve=>terminal.onExit(resolve));
        if(!output.includes('32 91')||!output.includes('tty'))throw Error('Not a PTY: '+output);
    "#,
  );
}

#[cfg(unix)]
#[test]
fn synchronous_child_processes_and_errors() {
  run(
    r#"
        const child=__omapp.child_process;
        const result=child.spawnSync('/bin/sh',['-c','cat; printf failure >&2; exit 7'],{input:'hello',encoding:'utf8'});
        if(result.status!==7||result.stdout!=='hello'||result.stderr!=='failure')throw Error(JSON.stringify(result));
        const shell=child.spawnSync('printf shell',{shell:true,encoding:'utf8'});if(shell.stdout!=='shell')throw Error('shell option');
        const output=child.execFileSync('/bin/echo',['ok'],{encoding:'utf8'});
        if(output!=='ok\n')throw Error('execFileSync output');
        let missing=false;try{__omapp.fs.readFileSync('/does/not/exist/omapp-test')}catch(e){missing=e.code==='ENOENT'}
        if(!missing)throw Error('synchronous file error code');
    "#,
  );
}

#[test]
fn node_core_modules() {
  run(
    r#"
        const {assert,util,path,os,url,querystring,events,crypto,zlib,string_decoder:{StringDecoder}}=__omapp;
        assert.deepStrictEqual(Buffer.concat([Buffer.alloc(0),Buffer.from('ab')]),Buffer.from('ab'));
        assert.strictEqual(Buffer.from('abcabc').lastIndexOf('b'),4);
        const word=Buffer.alloc(6);word.writeUIntBE(0x123456789a,0,5);assert.strictEqual(word.readUIntBE(0,5),0x123456789a);
        assert.strictEqual(util.inspect({a:[1,{b:new Map([[1,2]])}],c:'x'}),"{ a: [ 1, { b: [Map] } ], c: 'x' }");
        assert.strictEqual(util.inspect(Buffer.from('hi')),'<Buffer 68 69>');
        assert.throws(()=>assert.deepStrictEqual({a:1},{a:'1'}),{code:'ERR_ASSERTION'});
        await assert.rejects(Promise.reject(new TypeError('x')),TypeError);
        const typeError=()=>{throw new TypeError('abc');};for(const expected of [new TypeError('abd'),new RangeError('abc'),{name:'TypeError',foo:undefined}])assert.throws(()=>assert.throws(typeError,expected),{code:'ERR_ASSERTION'});
        await assert.rejects(assert.rejects(()=>5),{code:'ERR_INVALID_RETURN_VALUE',message:'Expected instance of Promise to be returned from the "promiseFn" function but got type number (5).'});await assert.rejects(assert.doesNotReject(5),{code:'ERR_INVALID_ARG_TYPE'});
        assert.throws(typeError,new TypeError('abc'));assert.throws(()=>assert.throws(typeError,{}),{code:'ERR_INVALID_ARG_VALUE'});assert.throws(()=>assert.throws('fn'),{code:'ERR_INVALID_ARG_TYPE'});
        assert.throws(()=>assert.doesNotThrow(()=>{throw new TypeError('x');},RangeError),TypeError);assert.throws(()=>assert.doesNotThrow(()=>{throw new TypeError('x');},()=>false),TypeError);
        assert.throws(()=>assert.doesNotThrow(()=>{throw new TypeError('x');},TypeError,'m'),{code:'ERR_ASSERTION',message:'Got unwanted exception: m\nActual message: "x"'});await assert.rejects(assert.doesNotReject(Promise.reject(new TypeError('x')),RangeError),TypeError);
        assert.deepStrictEqual(JSON.stringify(util.parseArgs({args:['--foo','-','-f','-x'],options:{foo:{type:'string',short:'f',multiple:true}},strict:false}).values),'{"foo":["-","-x"]}');
        assert.deepStrictEqual(JSON.stringify(util.parseArgs({args:['--no-foo','--no-bar','--=x'],options:{bar:{type:'boolean'}},strict:false,allowNegative:true,tokens:true})),'{"values":{"foo":false,"bar":false,"=x":true},"positionals":[],"tokens":[{"kind":"option","name":"foo","rawName":"--no-foo","index":0},{"kind":"option","name":"bar","rawName":"--no-bar","index":1},{"kind":"option","name":"=x","rawName":"--=x","index":2}]}');
        assert.throws(()=>util.parseArgs({args:['--foo','-x'],options:{foo:{type:'string'}}}),{code:'ERR_PARSE_ARGS_INVALID_OPTION_VALUE',message:"Option '--foo' argument is ambiguous.\nDid you forget to specify the option argument for '--foo'?\nTo specify an option argument starting with a dash use '--foo=-XYZ'."});
        assert.deepStrictEqual(util.parseArgs({args:['-v','--name=x','pos'],options:{verbose:{type:'boolean',short:'v'},name:{type:'string'}},allowPositionals:true}).positionals,['pos']);
        assert.deepStrictEqual(path.parse('/home/u/f.txt'),{root:'/',dir:'/home/u',base:'f.txt',ext:'.txt',name:'f'});
        assert.strictEqual(path.win32.format({dir:'C:\\a',name:'b',ext:'.c'}),'C:\\a\\b.c');
        assert.strictEqual(url.fileURLToPath(url.pathToFileURL('/tmp/a b#c')),path.resolve('/tmp/a b#c'));
        assert.strictEqual(url.pathToFileURL('/a\\b~[x]%',{windows:false}).href,'file:///a%5Cb%7E%5Bx%5D%25');
        assert.strictEqual(url.pathToFileURL('\\\\?\\UNC\\nas\\My Docs\\f',{windows:true}).href,'file://nas/My%20Docs/f');
        assert.strictEqual(url.fileURLToPath('file://nas/a%20b',{windows:true}),'\\\\nas\\a b');
        assert.throws(()=>url.fileURLToPath({}),{code:'ERR_INVALID_ARG_TYPE'});
        assert.throws(()=>url.fileURLToPath('file:///a%2F'),e=>e.code==='ERR_INVALID_FILE_URL_PATH'&&e.input.href==='file:///a%2F');
        assert.deepStrictEqual([url.urlToHttpOptions(new URL('http://[::1]:21/a?b')).hostname,url.urlToHttpOptions({}).path],['::1','']);
        assert.ok(os.totalmem()>0&&os.cpus().length>0&&(process.platform!=='linux'||os.cpus()[0].times.idle>0)&&!os.tmpdir().endsWith('/')&&typeof os.userInfo().username==='string');
        if(process.platform!=='win32'){const saved=process.env.TMPDIR;try{process.env.TMPDIR='/tmpdir/';assert.strictEqual(os.tmpdir(),'/tmpdir');process.env.TMPDIR='/';assert.strictEqual(os.tmpdir(),'/');}finally{if(saved===undefined)delete process.env.TMPDIR;else process.env.TMPDIR=saved;}}
        assert.deepStrictEqual(querystring.parse('a=1&a=2&b=x+y'),Object.assign(Object.create(null),{a:['1','2'],b:'x y'}));
        const decoder=new StringDecoder('utf8'),euro=Buffer.from('€');assert.strictEqual(decoder.write(euro.subarray(0,1))+decoder.end(euro.subarray(1)),'€');
        const emitter=new events.EventEmitter();let added;emitter.on('newListener',name=>added=name);emitter.on('x',()=>{});assert.strictEqual(added,'x');
        setTimeout(()=>{emitter.emit('tick',1);emitter.emit('tick',2);},1);const ticks=[];for await(const [value] of events.on(emitter,'tick')){ticks.push(value);if(ticks.length===2)break;}assert.deepStrictEqual(ticks,[1,2]);
        assert.ok(crypto.Hash('md5') instanceof crypto.Hash&&crypto.Hmac('md5','k') instanceof crypto.Hmac&&crypto.Sign('sha256') instanceof crypto.Sign&&crypto.Verify('sha256') instanceof crypto.Verify&&crypto.Cipheriv('aes-128-cbc',Buffer.alloc(16),Buffer.alloc(16)) instanceof crypto.Cipheriv&&crypto.Decipheriv('aes-128-cbc',Buffer.alloc(16),Buffer.alloc(16)) instanceof crypto.Decipheriv);
        const piped=crypto.createHash('md5');piped.end('a');assert.strictEqual(await new Promise(resolve=>piped.on('data',data=>resolve(data.toString('hex')))),piped.digest('hex'));assert.throws(()=>piped.digest(),{code:'ERR_CRYPTO_HASH_FINALIZED'});
        const big=crypto.createHash('sha256');for(let i=0;i<40;i++)big.update(Buffer.alloc(4096,i));const copy=big.copy();assert.strictEqual(big.digest('hex'),copy.digest('hex'));
        const key=crypto.randomBytes(32);
        const text=crypto.createCipheriv('aes-256-cbc',Buffer.alloc(32),Buffer.alloc(16));text.update('test','utf8','utf-8');assert.throws(()=>text.update('66','hex','hex'),{name:'TypeError',code:'ERR_INVALID_ARG_VALUE',message:"The argument 'outputEncoding' cannot be changed from 'utf8'. Received 'hex'"});assert.strictEqual(text.final('utf-8').length,16);assert.throws(()=>crypto.createCipheriv('aes-256-cbc',key,Buffer.alloc(16)).final('bad'),{code:'ERR_UNKNOWN_ENCODING',message:'Unknown encoding: bad'});
        assert.strictEqual((await util.promisify(zlib.inflate)(zlib.deflateSync('async'))).toString(),'async');
        assert.strictEqual(typeof setTimeout(()=>{},0).unref().hasRef,'function');
        assert.strictEqual(await util.promisify(setTimeout)(1,'done'),'done');
        assert.ok(process.memoryUsage().rss>0&&process.cpuUsage().user>=0&&process.versions.node);
        assert.deepStrictEqual([process.versions.openssl,crypto.constants.OPENSSL_VERSION_NUMBER,process.config.variables.openssl_version,process.config.variables.node_use_openssl],['3.0.16',0x30000100,0x3000010F,true]);
        assert.ok(__omapp.module.isBuiltin('node:readline/promises'));
    "#,
  );
}

#[test]
fn node_console_process_workers_fs_and_sqlite_extras() {
  run(
    r#"
        const {assert,fs,path,os,events,module:mod,perf_hooks:perf,worker_threads:wt,v8,readline,stream,constants,console:{Console},sqlite:{DatabaseSync}}=__omapp;
        const lines = [], out = Object.assign(new events.EventEmitter(), { write: text => { lines.push(text); return true; } });
        const c = new Console(out), { log } = c;
        log('a %d', 1); c.clear();
        assert.deepStrictEqual(lines, ['a 1\n']);
        assert.ok(Object.hasOwn(Console.prototype, 'log') && c.log !== Console.prototype.log);
        class Mine extends Console { log(...args) { super.log('mine', ...args); } }
        new Mine(out).log('x'); assert.strictEqual(lines.at(-1), 'mine x\n');
        assert.strictEqual(console.createTask('t').run(() => 5), 5);
        assert.strictEqual(typeof console.context().log, 'function');
        assert.strictEqual(constants.ENOTTY, os.constants.errno.ENOTTY); assert.strictEqual(constants.RTLD_LAZY, os.constants.dlopen.RTLD_LAZY);
        assert.strictEqual(os.constants.signals.SIGIOT, os.constants.signals.SIGABRT); assert.strictEqual(fs.constants.UV_FS_O_FILEMAP, 0);
        if (process.platform === 'darwin') assert.strictEqual(fs.constants.O_SYMLINK, 0x200000);
        if (process.platform !== 'win32') {
          assert.ok(process.getgroups().includes(process.getegid()));
          assert.throws(() => process.setuid('omapp-no-such-user'), { code: 'ERR_UNKNOWN_CREDENTIAL', message: 'User identifier does not exist: omapp-no-such-user' });
          assert.throws(() => process.setgid({}), { code: 'ERR_INVALID_ARG_TYPE' });
          if (process.getuid() !== 0) assert.throws(() => process.setuid(0), { code: 'EPERM' });
        }
        const cpu = process.threadCpuUsage(); assert.ok(cpu.user >= 0 && cpu.system >= 0);
        assert.strictEqual(process.domain, null);
        let reffed = 0; process.ref({ ref() { reffed++; } }); process.unref({ [Symbol.for('nodejs.unref')]() { reffed++; } }); assert.strictEqual(reffed, 2);
        assert.ok(!process.hasUncaughtExceptionCaptureCallback());
        process.setUncaughtExceptionCaptureCallback(() => {}); assert.ok(process.hasUncaughtExceptionCaptureCallback());
        assert.throws(() => process.setUncaughtExceptionCaptureCallback(() => {}), { code: 'ERR_UNCAUGHT_EXCEPTION_CAPTURE_ALREADY_SET' });
        process.setUncaughtExceptionCaptureCallback(null);
        assert.deepStrictEqual(Object.keys(process.finalization), ['register', 'registerBeforeExit', 'unregister']);
        for (let i = 0; i < 3; i++) { const held = {}; process.finalization.register(held, () => {}); process.finalization.unregister(held); }
        assert.deepStrictEqual([process.listenerCount('exit'), process.listenerCount('beforeExit')], [1, 1]);
        assert.strictEqual(typeof events.init, 'function'); assert.strictEqual(events.usingDomains, false);
        const target = new EventTarget(); events.setMaxListeners(3, target); assert.strictEqual(target[events.kMaxEventTargetListeners], 3); assert.strictEqual(events.getMaxListeners(target), 3);
        function Old() { events.init.call(this); } Object.setPrototypeOf(Old.prototype, events.prototype); assert.strictEqual(new Old().listenerCount('x'), 0);
        assert.ok(Object.values(mod.constants.compileCacheStatus).includes(mod.enableCompileCache().status));
        assert.strictEqual(mod.getSourceMapsSupport().enabled, false); assert.strictEqual(mod.findSourceMap('/x.js'), undefined);
        assert.strictEqual(perf.constants.NODE_PERFORMANCE_GC_MAJOR, 4);
        const ab = new ArrayBuffer(8); wt.markAsUntransferable(ab); assert.ok(wt.isMarkedAsUntransferable(ab) && !wt.isMarkedAsUntransferable({}));
        assert.throws(() => structuredClone(ab, { transfer: [ab] }), { name: 'DataCloneError' });
        const secret = { a: 1 }; wt.markAsUncloneable(secret);
        assert.throws(() => structuredClone(secret), { name: 'DataCloneError' }); assert.throws(() => structuredClone({ inner: [secret] }), { name: 'DataCloneError' });
        assert.strictEqual(wt.threadName, ''); assert.strictEqual(wt.isInternalThread, false);
        const { port1, port2 } = new wt.MessageChannel(), order = [], first = () => order.push(1);
        port1.on('ping', () => order.push(2)); port1.once('ping', first);
        assert.ok(port1.eventNames().includes('ping')); assert.strictEqual(port1.listenerCount('ping'), 2); assert.strictEqual(port1.getMaxListeners(), 10);
        port1.emit('ping'); port1.emit('ping'); assert.deepStrictEqual(order, [2, 1, 2]);
        port1.once('once', first); port1.off('once', first); assert.strictEqual(port1.listenerCount('once'), 0);
        port1.close(); port2.close();
        assert.strictEqual(v8.isStringOneByteRepresentation('caf\u00e9'), true); assert.strictEqual(v8.isStringOneByteRepresentation('\u4e16'), false);
        assert.strictEqual(typeof v8.cachedDataVersionTag(), 'number'); v8.takeCoverage(); v8.stopCoverage();
        const rl = readline.createInterface({ input: new stream.PassThrough(), output: Object.assign(out, { columns: 10 }), prompt: '> ' });
        assert.strictEqual(rl.columns, 10); assert.deepStrictEqual(rl.getCursorPos(), { rows: 0, cols: 2 }); rl.close();
        const file = new File(['ab'], 'n.txt', { lastModified: 5 }); assert.deepStrictEqual([file.name, file.lastModified, Object.hasOwn(file, 'name')], ['n.txt', 5, false]);
        const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'omapp-gaps-'));
        const made = fs.mkstempSync(path.join(dir, 't-')); assert.ok(/t-[A-Za-z0-9]{6}$/.test(made.path)); fs.writeSync(made.fd, 'x'); fs.closeSync(made.fd);
        assert.strictEqual((fs.statSync(made.path).mode & 0o777), 0o600);
        const promised = await fs.promises.mkstemp(path.join(dir, 'p-')); await promised.handle.close(); assert.ok(fs.existsSync(promised.path));
        assert.throws(() => fs.mkstempSync(path.join(dir, 'none', 'x-')), { code: 'ENOENT', syscall: 'mkstemp' });
        assert.strictEqual(fs.FileReadStream, fs.ReadStream); assert.strictEqual(fs.createReadStream(made.path).autoClose, true);
        assert.strictEqual(fs.openAsBlobSync(made.path).size, 1);
        if (process.platform === 'darwin') { fs.symlinkSync(made.path, path.join(dir, 'link')); fs.lchmodSync(path.join(dir, 'link'), 0o700); assert.strictEqual(fs.lstatSync(path.join(dir, 'link')).mode & 0o777, 0o700); assert.strictEqual(fs.statSync(made.path).mode & 0o777, 0o600); }
        const opened = fs.opendirSync(dir), names = []; for await (const entry of opened.entries()) names.push(entry.name); assert.ok(opened.path === dir && names.length >= 2);
        fs.rmSync(dir, { recursive: true });
        const db = new DatabaseSync(':memory:'); assert.strictEqual(db.location(), null);
        db.exec('CREATE TABLE t (a)'); db.exec('INSERT INTO t VALUES (1), (2)');
        const select = db.prepare('SELECT a FROM t'); select.all(); assert.ok(select.stat('vmStep') > 0 && select.stat('run') === 1); select.resetStats(); assert.strictEqual(select.stat('run'), 0);
        assert.throws(() => select.stat('nope'), { code: 'ERR_INVALID_ARG_VALUE' });
        const copy = new DatabaseSync(':memory:'), bytes = db.serialize(); assert.ok(bytes instanceof Uint8Array && bytes.length > 0);
        copy.deserialize(bytes); assert.deepStrictEqual(copy.prepare('SELECT a FROM t').all().map(row => row.a), [1, 2]);
        db.enableDefensive(false); db.enableDefensive(true);
        const tags = db.createTagStore(2); assert.strictEqual(tags.get`SELECT a FROM t WHERE a = ${2}`.a, 2); tags.all`SELECT a FROM t`; tags.run`INSERT INTO t VALUES (${3})`;
        assert.deepStrictEqual([tags.size, tags.capacity, tags.db === db], [2, 2, true]); tags.clear(); assert.strictEqual(tags.size, 0);
    "#,
  );
}

#[test]
fn node_readline_keys_and_terminal_line_editing() {
  run(
    r#"
        const {assert,events,readline,stream}=__omapp;
        const keys = new stream.PassThrough(), seen = [];
        readline.emitKeypressEvents(keys, { escapeCodeTimeout: 20 });
        keys.on('keypress', (s, key) => seen.push([s, key.name, key.ctrl, key.meta, key.shift]));
        keys.write('aB\x03\x1b[1;5C\x1bb\x1b[200~'); keys.write(Buffer.from([0xe4, 0xb8])); keys.write(Buffer.from([0xad]));
        keys.write('\x1b'); await new Promise(resolve => setTimeout(resolve, 60));
        assert.deepStrictEqual(seen, [['a', 'a', false, false, false], ['B', 'b', false, false, true], ['\x03', 'c', true, false, false], [undefined, 'right', true, false, false], [undefined, 'b', false, true, false], [undefined, 'paste-start', false, false, false], ['\u4e2d', undefined, false, false, false], [undefined, 'escape', false, true, false]]);
        class Input extends events.EventEmitter { resume() {} pause() {} }
        const input = new Input(), written = [], output = { columns: 80, write: text => { written.push(text); return true; }, on() {}, removeListener() {} };
        const rl = readline.createInterface({ input, output, terminal: true, prompt: '> ', historySize: 2 }), lines = [], signals = [];
        rl.on('line', line => lines.push(line)).on('SIGINT', () => signals.push('SIGINT')).on('SIGTSTP', () => signals.push('SIGTSTP'));
        input.emit('data', 'abc\x1b[D\x1b[DX\r');
        input.emit('data', 'one two\x17\x01Z\x05!\r');
        input.emit('data', '\x1b[A'); assert.strictEqual(rl.line, 'Zone !');
        input.emit('data', '\x1b[A\r');
        input.emit('data', 'xy\x15\x03\x1a');
        assert.deepStrictEqual(lines, ['aXbc', 'Zone !', 'aXbc']); assert.deepStrictEqual(rl.history, ['aXbc', 'Zone !']); assert.deepStrictEqual(signals, ['SIGINT', 'SIGTSTP']);
        assert.ok(written.includes('\x1b[1G') && written.includes('\x1b[0J'));
        rl.question('name? ', answer => lines.push('answer ' + answer)); input.emit('data', 'Bob\r'); assert.strictEqual(lines.at(-1), 'answer Bob');
        rl.close();
        const quiet = new Input(), asked = readline.promises.createInterface({ input: quiet, output, terminal: true }), question = asked.question('? ');
        quiet.emit('data', '\x03');
        await assert.rejects(question, { name: 'AbortError', message: 'Aborted with Ctrl+C' }); assert.ok(asked.closed);
        const lined = []; for await (const line of readline.createInterface({ input: stream.Readable.from(['a\rb\u2028c\r', '\nd']) })) lined.push(line);
        assert.deepStrictEqual(lined, ['a', 'b', 'c', 'd']);
    "#,
  );
}

#[test]
fn node_zlib_options_and_errors() {
  run(
    r#"
        const {assert,zlib}=__omapp,text='hello world '.repeat(50);
        assert.ok(zlib.Gzip() instanceof zlib.Gzip&&Object.isFrozen(zlib.constants));
        assert.strictEqual(zlib.crc32c('123456789'),0xe3069283);
        assert.throws(()=>zlib.createGzip({windowBits:8}),{code:'ERR_OUT_OF_RANGE',message:'The value of "options.windowBits" is out of range. It must be >= 9 and <= 15. Received 8'});
        assert.throws(()=>zlib.gzipSync(text,{maxOutputLength:5}),{name:'RangeError',code:'ERR_BUFFER_TOO_LARGE'});
        const truncated=zlib.deflateSync(text).subarray(0,20);
        assert.throws(()=>zlib.inflateSync(truncated),{code:'Z_BUF_ERROR',message:'unexpected end of file'});
        assert.ok(text.startsWith(zlib.inflateSync(truncated,{finishFlush:zlib.constants.Z_SYNC_FLUSH}).toString()));
        assert.throws(()=>zlib.inflateSync(Buffer.concat([zlib.deflateSync('a'),Buffer.from('x')]),{rejectGarbageAfterEnd:true}),{name:'TypeError',code:'ERR_TRAILING_JUNK_AFTER_STREAM_END'});
        const {buffer,engine}=await new Promise((resolve,reject)=>zlib.gzip(text,{info:true},(error,result)=>error?reject(error):resolve(result)));
        assert.ok(engine instanceof zlib.Gzip&&zlib.gunzipSync(buffer).toString()===text);
        const members=Buffer.concat([zlib.gzipSync('abc'),zlib.gzipSync('def')]),unzip=zlib.createUnzip(),parts=[];
        unzip.on('data',chunk=>parts.push(chunk));
        const ended=new Promise(resolve=>unzip.on('end',resolve));
        for(const byte of members)unzip.write(Buffer.from([byte]));
        unzip.end();await ended;
        assert.strictEqual(Buffer.concat(parts).toString(),'abcdef');
        const leveled=zlib.createDeflate({level:9}),stored=[],second=Buffer.alloc(3000,'b');leveled.on('data',chunk=>stored.push(chunk));
        await new Promise(resolve=>leveled.write(Buffer.alloc(5000,'a'),()=>leveled.params(0,0,()=>{leveled.end(second);leveled.on('end',resolve);})));
        assert.ok(Buffer.concat(stored).includes(second)&&zlib.inflateSync(Buffer.concat(stored)).length===8000);
        const writing=zlib.createDeflate();writing.write('x');assert.throws(()=>writing._handle.reset(),{message:'Cannot reset zlib stream while a write is in progress'});
        const brotli=new Blob([Buffer.from('CwCAYQM=','base64')]).stream().pipeThrough(new DecompressionStream('brotli'));
        assert.strictEqual(new TextDecoder().decode((await Array.fromAsync(brotli))[0]),'a');
    "#,
  );
}

#[test]
fn node_test_module() {
  run(
    r#"
        const {assert}=__omapp,{test,describe,it,beforeEach,mock}=__omapp.module.createRequire()('node:test'),order=[];
        assert.ok(__omapp.module.isBuiltin('node:test')&&!__omapp.module.isBuiltin('test'));
        beforeEach(t=>order.push('each '+t.name));
        const first=test('a',async t=>{order.push('a');await t.test('b',()=>order.push('b'));t.test('c',()=>{throw Error('c');});});
        const second=describe('d',()=>{it('e',(t,done)=>{order.push('e');setTimeout(done,1);});it.skip('f',()=>order.push('f'));});
        const spy=mock.fn(x=>x+1);spy(1);
        assert.deepStrictEqual([spy.mock.callCount(),spy.mock.calls[0].result],[1,2]);
        await first;assert.strictEqual(process.exitCode,1);await second;process.exitCode=undefined;
        assert.deepStrictEqual(order,['each a','a','each b','b','each c','each e','e']);
    "#,
  );
}

#[test]
fn node_test_hooks_that_fail_do_not_block_the_next_tests() {
  run(
    r#"
        const {assert}=__omapp,{test,describe,it,beforeEach}=__omapp.module.createRequire()('node:test'),ran=[];
        let fail=true;
        beforeEach(()=>{if(fail)throw Error('hook');});
        await test('a',()=>ran.push('a'));fail=false;await test('b',()=>ran.push('b'));
        await describe('c',async()=>{it('d',()=>ran.push('d'));throw Error('suite');});
        assert.deepStrictEqual([ran,process.exitCode],[['b','d'],1]);process.exitCode=undefined;
    "#,
  );
}

#[test]
fn node_workers_take_a_transfer_list() {
  run(
    r#"
        const {assert}=__omapp,{Worker,MessageChannel}=__omapp.worker_threads,{port1,port2}=new MessageChannel(),bytes=new Uint8Array([1,2]);
        const worker=new Worker("const{port,bytes}=require('worker_threads').workerData;port.postMessage([...bytes]);port.close();",{eval:true,workerData:{port:port2,bytes},transferList:[port2,bytes.buffer]});
        assert.deepStrictEqual(await new Promise((resolve,reject)=>{port1.once('message',resolve);worker.once('error',reject);}),[1,2]);
        assert.ok(bytes.buffer.detached);
        await worker.terminate();
        assert.throws(()=>new Worker('',{eval:true,workerData:new MessageChannel().port1}),{name:'DataCloneError'});
    "#,
  );
}

#[cfg(unix)]
#[test]
fn watch_file_survives_a_path_through_a_file() {
  let dir = tempfile::tempdir().unwrap();
  let root = serde_json::to_string(dir.path()).unwrap();
  run(&format!(
    r#"
        const {{assert,fs}}=__omapp,parent={root}+'/a',file=parent+'/b';
        fs.writeFileSync(parent,'');
        const change=new Promise(resolve=>fs.watchFile(file,{{interval:5}},(now,before)=>resolve([now.size,before.size,before.mtimeMs])));
        await new Promise(resolve=>setTimeout(resolve,30));
        fs.unlinkSync(parent);fs.mkdirSync(parent);fs.writeFileSync(parent+'/c','abc');fs.renameSync(parent+'/c',file);
        assert.deepStrictEqual(await change,[3,0,0]);fs.unwatchFile(file);
    "#
  ));
}

#[cfg(unix)]
#[test]
fn node_files_streams_and_processes() {
  let dir = tempfile::tempdir().unwrap();
  let root = serde_json::to_string(dir.path()).unwrap();
  run(&format!(
    r#"
        const {{assert,fs,path,stream,readline,zlib,crypto,util,child_process}}=__omapp,root={root};
        const file=path.join(root,'a','lines.txt');
        fs.mkdirSync(path.dirname(file),{{recursive:true}});fs.writeFileSync(file,'one\r\ntwo\nthree');
        try{{fs.readFileSync(path.join(root,'missing'))}}catch(error){{assert.strictEqual(error.message,`ENOENT: no such file or directory, open '${{path.join(root,'missing')}}'`);assert.strictEqual(error.syscall,'open');}}
        assert.strictEqual(fs.statSync(path.join(root,'missing'),{{throwIfNoEntry:false}}),undefined);
        const stats=fs.statSync(file);assert.ok(stats.isFile()&&stats.atime instanceof Date&&stats.ctimeMs>0&&stats.nlink===1);
        assert.deepStrictEqual(fs.readdirSync(root,{{recursive:true}}).sort(),['a',path.join('a','lines.txt')]);
        const entry=fs.readdirSync(root,{{recursive:true,withFileTypes:true}}).find(item=>item.isFile());assert.strictEqual(entry.name,'lines.txt');assert.strictEqual(entry.parentPath,path.join(root,'a'));
        fs.utimesSync(file,1000,2000);assert.strictEqual(fs.statSync(file).mtimeMs,2000000);
        fs.cpSync(path.join(root,'a'),path.join(root,'b'),{{recursive:true}});assert.strictEqual(fs.readFileSync(path.join(root,'b','lines.txt'),'utf8'),'one\r\ntwo\nthree');
        fs.copyFileSync(file,path.join(root,'b','copy.txt'));assert.throws(()=>fs.copyFileSync(file,path.join(root,'b','copy.txt'),fs.constants.COPYFILE_EXCL),{{code:'EEXIST'}});
        fs.truncateSync(path.join(root,'b','copy.txt'),3);assert.strictEqual(fs.readFileSync(path.join(root,'b','copy.txt'),'utf8'),'one');
        const lines=[];for await(const line of readline.createInterface({{input:fs.createReadStream(file,{{highWaterMark:2}})}}))lines.push(line);assert.deepStrictEqual(lines,['one','two','three']);
        {{const input=new stream.PassThrough(),early=readline.createInterface({{input}})[Symbol.asyncIterator](),got=[];input.end('a\nb\u2028c\n');for await(const line of early)got.push(line);assert.deepStrictEqual(got,['a','b','c']);}}
        class Upper extends stream.Transform{{_transform(chunk,encoding,callback){{callback(null,chunk.toString().toUpperCase());}}}}
        const output=path.join(root,'out.gz');
        await stream.promises.pipeline(fs.createReadStream(file),new Upper(),async function*(source){{for await(const chunk of source)yield chunk;}},zlib.createGzip(),fs.createWriteStream(output));
        assert.strictEqual(zlib.gunzipSync(fs.readFileSync(output)).toString(),'ONE\r\nTWO\nTHREE');
        const hash=await new Promise((resolve,reject)=>fs.createReadStream(file).pipe(crypto.createHash('sha1')).setEncoding('hex').on('data',resolve).on('error',reject));
        assert.strictEqual(hash,crypto.createHash('sha1').update(fs.readFileSync(file)).digest('hex'));
        assert.strictEqual(await stream.consumers.text(stream.Readable.from(['a','b'])),'ab');
        const exec=util.promisify(child_process.exec);
        const {{stdout}}=await exec('echo "$0"',{{shell:'/bin/sh'}});assert.strictEqual(stdout.trim(),'/bin/sh');
        await assert.rejects(exec('echo bad >&2; exit 3'),error=>error.code===3&&error.stderr==='bad\n');
        const unread=child_process.spawn('/bin/sh',['-c','printf data']),ends=[];unread.stdout.on('end',()=>ends.push('end'));await new Promise(resolve=>unread.on('close',resolve));assert.deepStrictEqual(ends,['end']);
        const disposed=child_process.spawn('/bin/sh',['-c','sleep 5']);disposed[Symbol.dispose]();assert.strictEqual(await new Promise(resolve=>disposed.on('exit',(code,signal)=>resolve(signal))),'SIGTERM');
        process.env.OMAPP_ENV_TEST='inherited';assert.strictEqual((await exec('printf "$OMAPP_ENV_TEST"')).stdout,'inherited');assert.strictEqual(child_process.execSync('printf "$OMAPP_ENV_TEST"',{{encoding:'utf8'}}),'inherited');
    "#
  ));
}

#[test]
fn node_fs_remove_keeps_files_and_directories_like_node() {
  let dir = tempfile::tempdir().unwrap();
  let root = serde_json::to_string(dir.path()).unwrap();
  run(&format!(
    r#"
        const {{assert,fs,path}}=__omapp,root={root},file=path.join(root,'f.txt'),empty=path.join(root,'empty');
        fs.writeFileSync(file,'keep');fs.mkdirSync(empty);
        assert.throws(()=>fs.rmdirSync(file),{{code:'ENOTDIR',syscall:'rmdir'}});
        assert.throws(()=>fs.rmdirSync(file,{{recursive:true}}),{{code:'ENOTDIR'}});
        assert.strictEqual(fs.readFileSync(file,'utf8'),'keep');
        assert.throws(()=>fs.rmSync(empty),{{name:'SystemError',code:'ERR_FS_EISDIR',errno:21,syscall:'rm',message:`Path is a directory: rm returned EISDIR (is a directory) ${{empty}}`}});
        assert.throws(()=>fs.rmSync(empty,{{force:true}}),{{code:'ERR_FS_EISDIR'}});
        await assert.rejects(fs.promises.rm(empty),{{code:'ERR_FS_EISDIR'}});
        assert.ok(fs.existsSync(empty));
        assert.throws(()=>fs.rmSync(path.join(root,'nope')),{{code:'ENOENT',syscall:'lstat'}});
        fs.rmSync(path.join(root,'nope'),{{force:true}});
        fs.symlinkSync(empty,path.join(root,'link'),'junction');fs.rmSync(path.join(root,'link'));assert.ok(fs.existsSync(empty));
        fs.rmSync(empty,{{recursive:true}});fs.rmSync(file);assert.deepStrictEqual(fs.readdirSync(root),[]);
    "#
  ));
}

#[test]
fn finished_and_abort_signals_follow_web_streams() {
  run(
    r#"
        const {assert,stream:{finished,addAbortSignal},events}=__omapp,wait=()=>new Promise(resolve=>setTimeout(resolve,5)),boom=Error('boom');
        const watch=(stream,options={})=>{const calls=[];finished(stream,options,(...args)=>calls.push(args));return calls;};
        let c,d;
        const open=new ReadableStream({start(x){c=x;}}),broken=new ReadableStream({start(x){d=x;}}),reader=open.getReader();
        const readable=watch(open),failed=watch(broken),writable=new WritableStream(),writer=writable.getWriter(),written=watch(writable);
        await wait();assert.deepStrictEqual([readable,failed,written],[[],[],[]]);
        c.close();d.error(boom);await writer.close();await wait();
        assert.deepStrictEqual([readable,failed,written],[[[undefined]],[[boom]],[[undefined]]]);
        const late=watch(open);await wait();assert.deepStrictEqual(late,[[undefined]]);
        const stopped=new WritableStream(),stoppedCalls=watch(stopped);await stopped.abort(boom);await wait();assert.deepStrictEqual(stoppedCalls,[[boom]]);
        const controller=new AbortController(),{signal}=controller,source=addAbortSignal(signal,new ReadableStream()),sink=addAbortSignal(signal,new WritableStream());
        const read=source.getReader().read(),closed=sink.getWriter().closed,done=addAbortSignal(signal,new ReadableStream({start(x){x.close();}}));
        await wait();assert.strictEqual(events.getEventListeners(signal,'abort').length,2);
        controller.abort(boom);
        await assert.rejects(read,{name:'AbortError',cause:boom});await assert.rejects(closed,{name:'AbortError',cause:boom});
        await assert.rejects(addAbortSignal(signal,new ReadableStream()).getReader().read(),{name:'AbortError'});
    "#,
  );
}

#[cfg(unix)]
#[test]
fn node_fs_descriptors_handles_and_streams() {
  let dir = tempfile::tempdir().unwrap();
  let root = serde_json::to_string(dir.path()).unwrap();
  run(&format!(
    r#"
        const {{assert,fs,path}}=__omapp,fsp=fs.promises,root={root},file=path.join(root,'x.txt');
        fs.writeFileSync(file,'hello world');
        const fd=fs.openSync(file,'r+');
        assert.strictEqual(fs.readFileSync(fd,'utf8'),'hello world');
        fs.writeFileSync(fd,'HELLO');fs.appendFileSync(fd,'!');assert.strictEqual(fs.fstatSync(fd).size,17);
        fs.fchmodSync(fd,'600');fs.futimesSync(fd,1,new Date(2000));fs.fdatasyncSync(fd);fs.fchownSync(fd,-1,-1);
        const stats=fs.fstatSync(fd);assert.strictEqual((stats.mode&0o777).toString(8),'600');assert.strictEqual(stats.mtimeMs,2000);
        await new Promise((resolve,reject)=>fs.fchmod(fd,0o644,error=>error?reject(error):fs.fdatasync(fd,error=>error?reject(error):resolve())));
        assert.throws(()=>fs.read(fd,Buffer.alloc(4),0,10,0,()=>{{}}),{{code:'ERR_OUT_OF_RANGE',message:'The value of "length" is out of range. It must be <= 4. Received 10'}});
        assert.throws(()=>fs.readSync(fd,Buffer.alloc(4),-1,1,0),{{code:'ERR_OUT_OF_RANGE',message:'The value of "offset" is out of range. It must be >= 0 && <= 9007199254740991. Received -1'}});
        assert.throws(()=>fs.writeSync(fd,Buffer.alloc(4),5),{{code:'ERR_OUT_OF_RANGE',message:'The value of "offset" is out of range. It must be <= 4. Received 5'}});
        assert.throws(()=>fs.write(fd,Buffer.alloc(4),1,4,()=>{{}}),{{code:'ERR_OUT_OF_RANGE',message:'The value of "length" is out of range. It must be <= 3. Received 4'}});
        assert.strictEqual(fs.readSync(fd,Buffer.alloc(4),{{offset:1,length:3,position:1}}),3);
        assert.strictEqual(fs.readSync(fd,Buffer.alloc(4),0,3,1n),3);
        assert.strictEqual(fs.readSync(fd,Buffer.alloc(65<<20),0,65<<20,0),17);
        fs.closeSync(fd);
        const lined=path.join(root,'lines.txt');fs.writeFileSync(lined,'a\r\nb\n\nc');const lines=[];for await(const line of (await fsp.open(lined)).readLines())lines.push(line);assert.deepStrictEqual(lines,['a','b','','c']);
        const web=(await fsp.open(lined)).readableWebStream({{autoClose:true}});let streamed='';for await(const chunk of web)streamed+=Buffer.from(chunk);assert.strictEqual(streamed,'a\r\nb\n\nc');
        const parts=path.join(root,'parts.txt');await fsp.writeFile(parts,(function*(){{yield 'a';yield Buffer.from('b');}})());await fsp.appendFile(parts,__omapp.stream.Readable.from(['c','d']));
        assert.strictEqual(fs.readFileSync(parts,'utf8'),'abcd');await assert.rejects(fsp.writeFile(parts,{{}}),{{code:'ERR_INVALID_ARG_TYPE'}});assert.throws(()=>fs.writeFileSync(parts,['x']),{{code:'ERR_INVALID_ARG_TYPE'}});
        const moded=path.join(root,'moded.txt'),written=path.join(root,'written.txt');
        fs.closeSync(fs.openSync(moded,'w','600'));fs.writeFileSync(written,'x',{{mode:'640'}});
        assert.deepStrictEqual([moded,written].map(file=>(fs.statSync(file).mode&0o777).toString(8)),['600','640']);
        assert.throws(()=>fs.closeSync(fd),{{code:'EBADF',syscall:'close',message:'EBADF: bad file descriptor, close'}});
        assert.throws(()=>fs.readSync(fd,Buffer.alloc(1)),{{code:'EBADF',syscall:'read'}});
        const handle=await fsp.open(file,'r+');
        await assert.rejects(handle.read(Buffer.alloc(4),0,10),{{code:'ERR_OUT_OF_RANGE'}});
        assert.strictEqual(await fsp.readFile(handle,'utf8'),'hello worldHELLO!');
        await fsp.writeFile(handle,'+');await handle.chmod(0o640);await handle.utimes(3,4);await handle.datasync();
        assert.strictEqual((await handle.stat()).mtimeMs,4000);await handle.close();assert.strictEqual(handle.fd,-1);
        assert.strictEqual(fs.readFileSync(file,'utf8'),'hello worldHELLO!+');
        await assert.rejects(fsp.readFile(file,{{signal:AbortSignal.abort()}}),{{name:'AbortError',code:'ABORT_ERR'}});
        assert.throws(()=>fs.writeFileSync(file,123),{{code:'ERR_INVALID_ARG_TYPE',message:'The "data" argument must be of type string or an instance of Buffer, TypedArray, or DataView. Received type number (123)'}});
        assert.throws(()=>fs.readFileSync('a\0b'),{{code:'ERR_INVALID_ARG_VALUE'}});
        assert.strictEqual(fs.mkdirSync(path.join(root,'a','b','c'),{{recursive:true}}),path.join(root,'a'));
        assert.strictEqual(fs.mkdirSync(path.join(root,'a','b'),{{recursive:true}}),undefined);
        assert.strictEqual(await fsp.mkdir(path.join(root,'a','d','e'),{{recursive:true}}),path.join(root,'a','d'));
        assert.deepStrictEqual(fs.readdirSync(path.join(root,'a'),{{encoding:'buffer'}}),[Buffer.from('b'),Buffer.from('d')]);
        assert.ok(Buffer.isBuffer(fs.readdirSync(path.join(root,'a'),{{encoding:'buffer',withFileTypes:true}})[0].name));
        assert.ok(!Object.keys(fs.statSync(file)).includes('mtime')&&fs.statSync(file).mtime instanceof Date);
        const dir=fs.opendirSync(root);assert.ok(dir instanceof fs.Dir);dir.closeSync();
        const blob=await fs.openAsBlob(file,{{type:'text/plain'}});assert.strictEqual(blob.type,'text/plain');assert.strictEqual(await blob.text(),'hello worldHELLO!+');
        const reader=fs.createReadStream(file,{{start:2,end:6,encoding:'utf8'}}),events=[];
        assert.ok(reader instanceof fs.ReadStream&&reader instanceof __omapp.stream.Readable&&reader.pending);
        reader.on('open',fd=>events.push('open:'+typeof fd)).on('ready',()=>events.push('ready'));
        let text='';for await(const chunk of reader)text+=chunk;
        assert.strictEqual(text,'llo w');assert.deepStrictEqual(events,['open:number','ready']);assert.strictEqual(reader.bytesRead,5);
        assert.throws(()=>fs.createReadStream(file,{{start:5,end:2}}),{{code:'ERR_OUT_OF_RANGE'}});
        const opened=await fsp.open(file);let head='';await new Promise(resolve=>opened.createReadStream({{end:4}}).on('data',chunk=>head+=chunk).on('close',resolve));assert.strictEqual(head,'hello');assert.strictEqual(opened.fd,-1);
        const out=path.join(root,'out.txt'),writer=fs.createWriteStream(out);assert.ok(writer instanceof fs.WriteStream);
        writer.write('ab');writer.write(Buffer.from('cd'));await new Promise(resolve=>writer.end('ef',resolve));
        assert.strictEqual(fs.readFileSync(out,'utf8'),'abcdef');assert.strictEqual(writer.bytesWritten,6);
        await new Promise(resolve=>fs.createWriteStream(out,{{flags:'r+',start:2}}).end('XY',resolve));assert.strictEqual(fs.readFileSync(out,'utf8'),'abXYef');
        const failure=await new Promise(resolve=>fs.createWriteStream(path.join(root,'missing','x')).on('error',resolve));assert.strictEqual(failure.code,'ENOENT');
    "#
  ));
}

#[cfg(unix)]
#[test]
fn node_fs_watchers_share_one_thread_and_route_events() {
  let threads = || {
    #[cfg(target_os = "macos")]
    unsafe {
      let mut info: libc::proc_taskinfo = std::mem::zeroed();
      let size = std::mem::size_of::<libc::proc_taskinfo>() as i32;
      libc::proc_pidinfo(
        libc::getpid(),
        libc::PROC_PIDTASKINFO,
        0,
        (&raw mut info).cast(),
        size,
      );
      info.pti_threadnum as usize
    }
    #[cfg(not(target_os = "macos"))]
    std::fs::read_dir("/proc/self/task").map_or(0, Iterator::count)
  };
  let dir = tempfile::tempdir().unwrap();
  let root = serde_json::to_string(dir.path()).unwrap();
  let engine = JsContext::new(LightJs::load().unwrap(), Rc::default(), Role::Main).unwrap();
  let before = threads();
  engine
    .eval(&format!("const {{fs,path}}=__omapp;globalThis.folders=Array.from({{length:300}},(_,i)=>{{const folder=path.join({root},'d'+i);fs.mkdirSync(folder);return fs.watch(folder);}});"), "watch")
    .unwrap();
  let watching = threads();
  // Other tests of this binary start threads too, so the bound is loose.
  assert!(
    watching < before + 30,
    "300 watchers took {} threads",
    watching - before
  );
  engine.eval(&format!(r#"globalThis.result='pending';(async()=>{{
    const {{fs,path,assert}}=__omapp,sleep=ms=>new Promise(resolve=>setTimeout(resolve,ms));
    const until=async test=>{{for(let i=0;i<500&&!test();i++)await sleep(10);assert.ok(test(),JSON.stringify(seen));}};
    const folder=path.join({root},'a'),seen={{flat:[],deep:[],closed:[]}};fs.mkdirSync(path.join(folder,'sub'),{{recursive:true}});
    const flat=fs.watch(folder,(_,name)=>seen.flat.push(name)),deep=fs.watch(folder,{{recursive:true}},(_,name)=>seen.deep.push(name)),closed=fs.watch(folder,(_,name)=>seen.closed.push(name));
    closed.close();await sleep(300);
    fs.writeFileSync(path.join(folder,'sub','x.txt'),'1');fs.writeFileSync(path.join(folder,'y.txt'),'1');
    await until(()=>seen.deep.includes(path.join('sub','x.txt'))&&seen.flat.includes('y.txt'));
    assert.ok(!seen.flat.includes(path.join('sub','x.txt'))&&!seen.closed.length,JSON.stringify(seen));
    deep.close();await sleep(300);fs.writeFileSync(path.join(folder,'z.txt'),'1');await until(()=>seen.flat.includes('z.txt'));
    if({linux}){{
      const kinds=[],typed=fs.watch(folder,(kind,name)=>name==='y.txt'&&kinds.push(kind));await sleep(300);
      fs.readFileSync(path.join(folder,'y.txt'));await sleep(300);assert.deepStrictEqual(kinds,[]);
      fs.appendFileSync(path.join(folder,'y.txt'),'2');await until(()=>kinds.length);await sleep(100);
      assert.ok(kinds.every(kind=>kind==='change'),String(kinds));typed.close();
    }}
    flat.close();for(const watcher of folders)watcher.close();
  }})().then(()=>result='ok',e=>result=String(e)+'\n'+e.stack);"#, linux = cfg!(target_os = "linux")), "route").unwrap();
  let deadline = Instant::now() + Duration::from_secs(60);
  while engine.eval("result", "test").unwrap() == "pending" {
    engine.tick().unwrap();
    assert!(Instant::now() < deadline, "Test timed out");
    std::thread::sleep(Duration::from_millis(1));
  }
  assert_eq!(engine.eval("result", "test").unwrap(), "ok");
}

#[cfg(unix)]
#[test]
fn node_fs_watch_changes_apply_once_per_task_and_nested_watches_keep_working() {
  let dir = tempfile::tempdir().unwrap();
  let root = serde_json::to_string(dir.path()).unwrap();
  run(&format!(
    r#"const {{fs,path,assert}}=__omapp,root=fs.realpathSync({root}),sleep=ms=>new Promise(resolve=>setTimeout(resolve,ms));
        for(let i=0;i<2000;i++)fs.mkdirSync(path.join(root,'d'+i));
        let start=Date.now();const many=[];for(let i=0;i<2000;i++)many.push(fs.watch(path.join(root,'d'+i)));const add=Date.now()-start;
        await sleep(0);start=Date.now();for(const watcher of many)watcher.close();await sleep(0);const close=Date.now()-start;
        assert.ok(add<1000&&close<1000,`2000 watches: add ${{add}} ms, close ${{close}} ms`);
        const seen={{deep:[],child:[],plain:[]}},until=async test=>{{for(let i=0;i<300&&!test();i++)await sleep(10);assert.ok(test(),JSON.stringify(seen));}};
        const x=path.join(root,'x'),y=path.join(x,'y');fs.mkdirSync(y,{{recursive:true}});
        // One rename gives each watcher one event. A create and a write can land in separate batches.
        const file=path.join(root,'one.txt');fs.writeFileSync(file,'1');
        const deep=fs.watch(x,{{recursive:true}},(_,name)=>seen.deep.push(name)),child=fs.watch(y,(_,name)=>seen.child.push(name));await sleep(300);
        fs.renameSync(file,path.join(y,'one.txt'));await until(()=>seen.deep.includes(path.join('y','one.txt'))&&seen.child.includes('one.txt'));await sleep(300);
        if(process.platform==='darwin')assert.deepStrictEqual([seen.deep.filter(name=>name===path.join('y','one.txt')).length,seen.child.filter(name=>name==='one.txt').length],[1,1]);
        child.close();await sleep(300);seen.deep=[];fs.writeFileSync(path.join(y,'two.txt'),'1');await until(()=>seen.deep.includes(path.join('y','two.txt')));
        deep.close();
        const plain=fs.watch(x,(_,name)=>seen.plain.push(name)),upgrade=fs.watch(x,{{recursive:true}});await sleep(300);upgrade.close();await sleep(300);
        fs.writeFileSync(path.join(x,'three.txt'),'1');await until(()=>seen.plain.includes('three.txt'));plain.close();
        assert.throws(()=>fs.watch(path.join(root,'missing')),{{code:'ENOENT'}});
        // inotify has no recursive watch, so on Linux a watch of / adds a watch for each folder of the disk.
        if(process.platform!=='linux'){{
          const top=[],whole=fs.watch(path.parse(root).root,{{recursive:true}},(_,name)=>top.push(name));await sleep(300);
          fs.writeFileSync(path.join(root,'rooted.txt'),'1');await until(()=>top.some(name=>name.endsWith(path.join(path.basename(root),'rooted.txt'))));whole.close();
        }}
    "#
  ));
}

#[test]
fn node_zlib_streams_crypto_digests_and_os_priority() {
  run(
    r#"
        const {assert,zlib,crypto,os,readline,stream}=__omapp;
        const gzip=zlib.createGzip(),sizes=[];gzip.on('data',chunk=>sizes.push(chunk.length));gzip.write('hello');
        await new Promise(resolve=>gzip.flush(resolve));assert.ok(sizes.length>0&&gzip.bytesWritten===5,'flush emits output');
        const deflate=zlib.createDeflate({level:1}),inflate=zlib.createInflate(),parts=[];inflate.on('data',chunk=>parts.push(chunk));deflate.pipe(inflate);
        deflate.write('aaa');await new Promise(resolve=>deflate.params(9,0,resolve));deflate.end('bbb');
        await new Promise(resolve=>inflate.on('end',resolve));assert.strictEqual(Buffer.concat(parts).toString(),'aaabbb');
        await new Promise(resolve=>zlib.createGzip().close(resolve));
        const truncated=await new Promise(resolve=>{const gunzip=zlib.createGunzip();gunzip.on('error',resolve);gunzip.end(zlib.gzipSync('hello').subarray(0,10));gunzip.resume();});
        assert.strictEqual(truncated.code,'Z_BUF_ERROR');assert.strictEqual(truncated.message,'unexpected end of file');
        assert.throws(()=>zlib.gunzipSync(Buffer.from('notgzip')),{code:'Z_DATA_ERROR',message:'incorrect header check'});
        assert.throws(()=>zlib.gunzipSync(zlib.gzipSync('x'.repeat(100)),{maxOutputLength:10}),{code:'ERR_BUFFER_TOO_LARGE',message:'Cannot create a Buffer larger than 10 bytes'});
        assert.strictEqual(zlib.gunzipSync(Buffer.concat([zlib.gzipSync('a'),zlib.gzipSync('b')])).toString(),'ab');
        assert.strictEqual(zlib.deflateSync('aaaaaaaaaa',{level:0}).toString('hex'),'7801010a00f5ff6161616161616161616114e103cb');
        const unzip=zlib.createUnzip();unzip.end(zlib.deflateSync('unzipped'));assert.strictEqual(await stream.consumers.text(unzip),'unzipped');
        const dictionary=Buffer.from('hello world'),text='hello world hello world',packed=zlib.deflateRawSync(text,{dictionary});
        assert.ok(packed.length<zlib.deflateRawSync(text).length,'one-shot deflate uses the dictionary');
        assert.strictEqual(zlib.inflateRawSync(packed,{dictionary}).toString(),text);
        const streamed=zlib.createInflateRaw({dictionary});streamed.end(packed);assert.strictEqual(await stream.consumers.text(streamed),text);
        assert.strictEqual((await new Promise((resolve,reject)=>zlib.inflateRaw(packed,{dictionary},(error,data)=>error?reject(error):resolve(data)))).toString(),text);
        assert.strictEqual(zlib.inflateRawSync(zlib.deflateRawSync(text,{windowBits:9}),{windowBits:9}).toString(),text);
        const wrapped=zlib.deflateSync(text,{dictionary});assert.strictEqual(zlib.inflateSync(wrapped,{dictionary}).toString(),text);
        const inflating=zlib.createInflate({dictionary});inflating.end(wrapped);assert.strictEqual(await stream.consumers.text(inflating),text);
        assert.throws(()=>zlib.inflateSync(wrapped),{code:'Z_NEED_DICT',message:'Missing dictionary'});assert.throws(()=>zlib.inflateSync(wrapped,{dictionary:Buffer.from('other')}),{code:'Z_NEED_DICT',message:'Bad dictionary'});
        assert.deepStrictEqual([zlib.crc32('hello'),zlib.crc32(Buffer.from('world'),zlib.crc32('hello ')),zlib.crc32('')],[907060870,222957957,0]);
        const key=Buffer.alloc(32,1),iv=Buffer.alloc(12,2),cipher=crypto.createCipheriv('aes-256-gcm',key,iv);cipher.setAAD(Buffer.from('aad'));
        const first=cipher.update('hello '),second=cipher.update('world','utf8','hex');
        assert.strictEqual(first.toString('hex'),'6fb3a5252577');assert.strictEqual(second,'b692a1a0d8');assert.strictEqual(cipher.final('hex'),'');
        assert.strictEqual(cipher.getAuthTag().toString('hex'),'afe1438751549432bf83d9348ad63a18');
        const decipher=crypto.createDecipheriv('aes-256-gcm',key,iv);decipher.setAAD(Buffer.from('aad'));decipher.setAuthTag(cipher.getAuthTag());
        const sealed=Buffer.concat([first,Buffer.from(second,'hex')]);
        assert.strictEqual(decipher.update(sealed.subarray(0,3),null,'utf8')+decipher.update(sealed.subarray(3),null,'utf8')+decipher.final('utf8'),'hello world');
        const big=crypto.createCipheriv('aes-128-gcm',Buffer.alloc(16,3),Buffer.alloc(12,4)),data=Buffer.alloc(100000,7),chunks=[];
        for(let i=0;i<data.length;i+=3000)chunks.push(big.update(data.subarray(i,i+3000)));chunks.push(big.final());
        assert.strictEqual(crypto.createHash('sha1').update(Buffer.concat(chunks)).digest('hex'),'5a2cad53f9747b0261e4e023a23dbf2ad56944c1');
        assert.strictEqual(big.getAuthTag().toString('hex'),'47c4b202c135de3b2a78bd8926046801');
        const bad=crypto.createDecipheriv('aes-128-gcm',Buffer.alloc(16),Buffer.alloc(12));bad.setAuthTag(Buffer.alloc(16));bad.update('abc');assert.throws(()=>bad.final(),/unable to authenticate/);
        const hashes=['md5','sha1','sha224','sha256','sha384','sha512'];
        assert.deepStrictEqual(hashes.map(name=>crypto.createHmac(name,'k'.repeat(100)).update('data').digest('hex').slice(0,16)),['38a034384b6cbf08','e3dc391a03c12663','a80ba0a171bfdfef','09380ee4b802da23','4de205aedc09121d','f8020ac27b43bef1']);
        assert.strictEqual(crypto.createHmac('sha224','key').update('data').digest('hex'),'19424d4210e50d7a4521b5f0d54b4b0cff3060deddccfd894fda5b3b');
        assert.strictEqual(crypto.createHmac('md5','key').update('data').digest('hex'),'9d5c73ef85594d34ec4438b7c97e51d8');
        assert.deepStrictEqual(hashes.map(name=>crypto.pbkdf2Sync('pw','salt',3,40,name).toString('hex').slice(0,24)),['d684741fdc128b5679ae66b7','b095208e7496b1a485a5dbe9','26ada39be31f195500c2ef78','3c671234e386cb307220d70e','b9a2cf5af8187f5db8f65515','6a7be24f5b46c5c3769d73a6']);
        assert.strictEqual((await __omapp.util.promisify(crypto.pbkdf2)('pw','salt',1,16,'md5')).toString('hex'),'9887054ca80d1507d8b6e84a29476d04');
        assert.throws(()=>crypto.pbkdf2('pw','salt',1,16,'sha1'),{code:'ERR_INVALID_ARG_TYPE',message:/"callback"/});assert.throws(()=>crypto.pbkdf2Sync('pw','salt',0,16,'sha1'),{code:'ERR_OUT_OF_RANGE'});assert.throws(()=>crypto.pbkdf2Sync('pw','salt',1,NaN,'sha1'),{code:'ERR_OUT_OF_RANGE',message:'The value of "keylen" is out of range. It must be an integer. Received NaN'});
        assert.throws(()=>crypto.pbkdf2Sync('pw','salt',1,8),{code:'ERR_INVALID_ARG_TYPE',message:'The "digest" argument must be of type string. Received undefined'});assert.throws(()=>crypto.pbkdf2Sync('pw','salt',1,8,'md55'),{code:'ERR_CRYPTO_INVALID_DIGEST',message:'Invalid digest: md55'});assert.throws(()=>crypto.pbkdf2Sync(1,'salt',1,8,'sha1'),{code:'ERR_INVALID_ARG_TYPE'});
        assert.deepStrictEqual(crypto.pbkdf2Sync(new Float64Array(2),new SharedArrayBuffer(4),1,8,'sha1'),crypto.pbkdf2Sync(Buffer.alloc(16),Buffer.alloc(4),1,8,'sha1'));
        assert.strictEqual(crypto.constants.RSA_PKCS1_PADDING,1);assert.deepStrictEqual(crypto.getCurves(),['prime256v1','secp384r1','secp521r1']);
        assert.throws(()=>crypto.timingSafeEqual(Buffer.from('a'),Buffer.from('ab')),{code:'ERR_CRYPTO_TIMING_SAFE_EQUAL_LENGTH'});
        if(process.platform!=='win32'){
            const priority=os.getPriority();assert.strictEqual(os.getPriority(process.pid),priority);os.setPriority(priority);
            assert.throws(()=>os.getPriority(999999),{name:'SystemError',code:'ERR_SYSTEM_ERROR',message:'A system error occurred: uv_os_getpriority returned ESRCH (no such process)',errno:-3});
            assert.throws(()=>os.setPriority(30),{code:'ERR_OUT_OF_RANGE'});
            assert.strictEqual(os.constants.dlopen.RTLD_NOW,2);
        }
        const written=[],output=new stream.Writable({write(chunk,encoding,callback){written.push(chunk.toString());callback();}});
        const line=new readline.promises.Readline(output);await line.clearLine(0).cursorTo(2,3).moveCursor(-1,1).clearScreenDown().commit();
        line.cursorTo(1).rollback();await line.commit();
        assert.deepStrictEqual(written,['\x1b[2K\x1b[4;3H\x1b[1D\x1b[1B\x1b[0J','']);
    "#,
  );
}

#[test]
fn node_zlib_streams_give_output_in_chunks_and_wait_for_readers() {
  run(
    r#"
        const {assert,zlib,stream,crypto}=__omapp;
        const gunzip=zlib.createGunzip();let peak=0,largest=0,total=0;
        const slow=new stream.Writable({write(chunk,encoding,callback){largest=Math.max(largest,chunk.length);total+=chunk.length;peak=Math.max(peak,gunzip.readableLength);setImmediate(callback);}});
        gunzip.end(zlib.gzipSync(Buffer.alloc(32<<20)));await stream.promises.pipeline(gunzip,slow);
        assert.deepStrictEqual([total,largest],[32<<20,16384]);assert.ok(peak<=65536+16384,'readable side holds '+peak+' bytes');
        const data=crypto.randomBytes(1<<20),deflate=zlib.createDeflate(),inflate=zlib.createInflate({chunkSize:1000}),sizes=[],parts=[];
        deflate.on('data',chunk=>sizes.push(chunk.length));inflate.on('data',chunk=>parts.push(chunk));deflate.pipe(inflate);deflate.end(data);
        await new Promise(resolve=>inflate.on('end',resolve));
        assert.ok(Math.max(...sizes)===16384&&Math.max(...parts.map(part=>part.length))===1000,'chunk sizes');
        assert.throws(()=>zlib.createGzip({chunkSize:10}),{name:'RangeError',code:'ERR_OUT_OF_RANGE',message:'The value of "options.chunkSize" is out of range. It must be >= 64. Received 10'});
        assert.throws(()=>zlib.createGzip({chunkSize:'a'}),{code:'ERR_INVALID_ARG_TYPE'});assert.ok(Buffer.concat(parts).equals(data),'round trip');
    "#,
  );
}

#[test]
fn node_aes_cbc_ctr_and_streamed_aeads_match_node() {
  run(
    r##"
        const {assert,crypto}=__omapp,k=Buffer.alloc(32,1),k24=Buffer.alloc(24,5),k16=Buffer.alloc(16,9),iv=Buffer.alloc(16,2);
        const parts=(data,size)=>{const list=[];for(let i=0;i<data.length;i+=size)list.push(data.subarray(i,i+size));return list.length?list:[data];};
        const run=(cipher,data,size)=>Buffer.concat([...parts(Buffer.from(data),size).map(part=>cipher.update(part)),cipher.final()]);
        const both=(algorithm,key,iv,data,hex,padding=true)=>{for(const size of [1,5,16,17,1000]){
          const encrypted=run(crypto.createCipheriv(algorithm,key,iv).setAutoPadding(padding),data,size);assert.strictEqual(encrypted.toString('hex'),hex,algorithm+' '+size);
          assert.ok(run(crypto.createDecipheriv(algorithm,key,iv).setAutoPadding(padding),encrypted,size).equals(Buffer.from(data)),algorithm+' decrypt '+size);}};
        both('aes-256-cbc',k,iv,'hello world','f563737a376afbed282274255a7fcabd');
        both('aes-192-cbc',k24,iv,'x'.repeat(32),'caa53f55d848fa7016c4f9b865bb3ce680549cfc6d86bdc666304bd7c1df03527535afe6b70fd071b55c602eebe518e5');
        both('aes128',k16,iv,Buffer.alloc(16),'b4f65fca53525d4b667bd506daf77e81',false);
        both('aes-128-ctr',k16,Buffer.from('ff'.repeat(16),'hex'),'counter wraps past 2^128 here!!!!','5e2db4405c9b19c1a850590959b85029f78de23c3f7eb43f9c7b8a993c6afe7b12');
        both('aes-256-ctr',k,Buffer.from('000000000000000000000000ffffffff','hex'),'carry into the high bits of the counter','a849fece1712fcd2c3688549c38f9a2213819bbfa65e93bdc98765b02f27747413b504711388a7');
        both('aes-192-ctr',k24,iv,'short','0021867ce7');
        both('aes-128-ctr',k16,Buffer.from('0000000000000000fffffffffffffffe','hex'),'carry past 2^64 '.repeat(4),'c9f0b2809d649dd540cd65701c8d9e4fb88ff7c034248d3c0a4dfb11279417f7f22384f3f8a59ea29f42159e211e16ef82152669c758f34cd0ea0817e1df0f62');
        const chacha=crypto.createCipheriv('chacha20-poly1305',k,Buffer.alloc(12,3),{authTagLength:16});
        assert.strictEqual(Buffer.concat([chacha.update('chacha streaming '),chacha.update('in two parts'),chacha.final()]).toString('hex'),'ed60e7280e21ea58c6a52cd1b92227d75d197077bd0153a811ee33965c');
        assert.strictEqual(chacha.getAuthTag().toString('hex'),'8d772b3bc5aa4ef486a73da0101d4a34');
        const code=fn=>{try{fn();return 'none';}catch(error){return error.code+' '+error.message;}};
        assert.deepStrictEqual([
          code(()=>{const d=crypto.createDecipheriv('aes-256-cbc',k,iv);d.update(Buffer.alloc(16));d.final();}),
          code(()=>{const d=crypto.createDecipheriv('aes-256-cbc',k,iv);d.update(Buffer.alloc(15));d.final();}),
          code(()=>{const d=crypto.createCipheriv('aes-256-cbc',k,iv).setAutoPadding(false);d.update(Buffer.alloc(15));d.final();}),
          code(()=>crypto.createDecipheriv('aes-256-cbc',k,iv).final()),
          code(()=>crypto.createCipheriv('aes-256-cbc',k,Buffer.alloc(12))),
          code(()=>crypto.createCipheriv('aes-256-cbc',k,iv).setAAD(Buffer.alloc(1))),
          code(()=>crypto.createCipheriv('aes-192-gcm',k24,Buffer.alloc(12))),
        ],[
          'ERR_OSSL_BAD_DECRYPT error:1C800064:Provider routines::bad decrypt','ERR_OSSL_WRONG_FINAL_BLOCK_LENGTH error:1C80006B:Provider routines::wrong final block length',
          'ERR_OSSL_WRONG_FINAL_BLOCK_LENGTH error:1C80006B:Provider routines::wrong final block length','ERR_OSSL_WRONG_FINAL_BLOCK_LENGTH error:1C80006B:Provider routines::wrong final block length',
          'ERR_CRYPTO_INVALID_IV Invalid initialization vector','ERR_CRYPTO_INVALID_STATE Invalid state for operation setAAD','none',
        ]);
        assert.strictEqual(crypto.createDecipheriv('aes-256-cbc',k,iv).setAutoPadding(false).final().length,0);
        const s=crypto.webcrypto.subtle,cbc=await s.importKey('raw',new Uint8Array(16).fill(9),'AES-CBC',true,['encrypt','decrypt']),counter=new Uint8Array(16).fill(255);counter[0]=7;
        const sealed=await s.encrypt({name:'AES-CBC',iv:new Uint8Array(16).fill(2)},cbc,new TextEncoder().encode('subtle cbc'));
        assert.strictEqual(Buffer.from(sealed).toString('hex'),'5e78055a721e277adf878ea4db4dbb0e');
        assert.strictEqual(new TextDecoder().decode(await s.decrypt({name:'AES-CBC',iv:new Uint8Array(16).fill(2)},cbc,sealed)),'subtle cbc');
        const ctr=await s.importKey('raw',new Uint8Array(32).fill(1),'AES-CTR',true,['encrypt','decrypt']);
        assert.strictEqual(Buffer.from(await s.encrypt({name:'AES-CTR',counter,length:8},ctr,new Uint8Array(40).fill(3))).toString('hex'),'35c9789fd0cd7b61f97d2d400edf1a0bf0b18723dc863c9b48b024716f906afddb68a055d7048c6d');
        assert.deepStrictEqual(await s.exportKey('jwk',ctr),{key_ops:['encrypt','decrypt'],ext:true,alg:'A256CTR',kty:'oct',k:'AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE'});
        const name=promise=>promise.then(()=>'none',error=>error.name);
        assert.deepStrictEqual([await name(s.decrypt({name:'AES-CBC',iv:new Uint8Array(16)},cbc,new Uint8Array(16))),await name(s.encrypt({name:'AES-CTR',counter,length:0},ctr,new Uint8Array(4)))],['OperationError','OperationError']);
        const zero=await s.importKey('raw',new Uint8Array(16),'AES-CTR',false,['encrypt']),full=new Uint8Array(16).fill(255),wrap=(length,size)=>s.encrypt({name:'AES-CTR',counter:full,length},zero,new Uint8Array(size)).then(data=>Buffer.from(data).toString('hex').slice(0,80),error=>error.name);
        assert.deepStrictEqual([await wrap(1,32),await wrap(1,33),await wrap(8,4096),await wrap(8,4097),await name(s.encrypt({name:'AES-CTR',counter:full},zero,new Uint8Array(4)))],
          ['3f5b8cc9ea855a0afa7347d23e8d664e5c005e72c1418c44f569f2ea33ba54f3','OperationError','3f5b8cc9ea855a0afa7347d23e8d664e3bd141ee84a0e6414a26e7a4f281f8a232a9d98f0375f170','OperationError','TypeError']);
        const generated=await s.generateKey({name:'AES-CBC',length:128},true,['encrypt']);assert.deepStrictEqual([generated.algorithm.name,generated.algorithm.length],['AES-CBC',128]);
    "##,
  );
}

#[test]
fn node_callbacks_watchers_keys_and_closed_sockets_match_node() {
  run(
    r#"
        const {assert,fs,os,path,crypto,util}=__omapp,net=__omapp.module.createRequire()('net');
        const file=path.join(os.tmpdir(),`omapp-watch-file-${process.pid}`);fs.writeFileSync(file,'a');
        const watcher=fs.watchFile(file,{persistent:false},()=>{}),idle=__omappAlive();watcher.ref();const busy=__omappAlive();fs.unwatchFile(file);
        assert.deepStrictEqual([idle,busy],[false,true]);
        const closed=fs.watch(os.tmpdir(),{signal:AbortSignal.abort()});await new Promise(resolve=>closed.on('close',resolve));
        const caught=new Promise(resolve=>process.once('uncaughtException',resolve));fs.readFile(file,()=>{throw new Error('thrown');});
        assert.strictEqual((await caught).message,'thrown');fs.rmSync(file);
        assert.strictEqual(crypto.hash('sha256','abc'),crypto.createHash('sha256').update('abc').digest('hex'));
        assert.ok(crypto.hash('md5',Buffer.from('x'),'buffer').equals(crypto.createHash('md5').update('x').digest()));
        const pair=await util.promisify(crypto.generateKeyPair)('rsa',{modulusLength:1024});assert.strictEqual(pair.privateKey.asymmetricKeyDetails.modulusLength,1024);
        assert.throws(()=>crypto.generateKeyPair('rsa-pss',{modulusLength:2048,hashAlgorithm:'bad'},()=>{}),{code:'ERR_CRYPTO_INVALID_DIGEST'});
        assert.throws(()=>crypto.generateKeyPair('ec',{namedCurve:'bad'},()=>{}),{code:'ERR_CRYPTO_INVALID_CURVE'});
        const gcm=crypto.createCipheriv('aes-128-gcm',Buffer.alloc(16),Buffer.alloc(12));gcm.update('x');assert.throws(()=>gcm.setAAD(Buffer.from('a')),{code:'ERR_CRYPTO_INVALID_STATE'});
        const socket=new net.Socket();socket.on('error',()=>{});socket.connect(1,'127.0.0.1');socket.destroy();socket.setNoDelay(true).setKeepAlive(true);
        assert.strictEqual(socket._socket,undefined);
    "#,
  );
}

#[test]
fn node_event_targets_timerify_loop_use_and_net_addresses_match_node() {
  run(
    r#"
        const {assert,events,util,tty,worker_threads,perf_hooks:{performance,PerformanceObserver,createHistogram}}=__omapp,{BlockList,SocketAddress}=__omapp.module.createRequire()('net');
        const target=new EventTarget(),listener=()=>{},handler={handleEvent(){}},emitter=new events.EventEmitter(),controller=new AbortController();
        target.addEventListener('foo',listener);target.addEventListener('foo',handler);emitter.on('x',listener);controller.signal.addEventListener('abort',listener);
        assert.deepStrictEqual([events.getEventListeners(target,'foo'),events.getEventListeners(target,'bar'),events.getEventListeners(emitter,'x'),events.getEventListeners(controller.signal,'abort')],[[listener,handler],[],[listener],[listener]]);
        const histogram=createHistogram(),add=function add(a,b){return a+b},timed=performance.timerify(add,{histogram});
        const seen=new Promise(resolve=>new PerformanceObserver((list,observer)=>{observer.disconnect();resolve(list.getEntries().map(entry=>[entry.constructor.name,entry.entryType,entry.name,entry.detail]));}).observe({entryTypes:['function']}));
        assert.deepStrictEqual([timed.name,timed.length,timed(1,2),histogram.count],['timerified add',2,3,1]);
        assert.deepStrictEqual(await seen,[['PerformanceNodeEntry','function','add',[1,2]]]);assert.strictEqual(performance.getEntriesByType('function').length,0);
        class K{constructor(x){this.x=x}}assert.ok(new (performance.timerify(K))(5) instanceof K);assert.strictEqual(await performance.timerify(async()=>7)(),7);
        assert.deepStrictEqual(performance.eventLoopUtilization({idle:5,active:5},{idle:2,active:1}),{idle:3,active:4,utilization:4/7});
        const worker=new worker_threads.Worker(`const{parentPort}=require('node:worker_threads');setTimeout(()=>{const first=performance.eventLoopUtilization(),delta=performance.eventLoopUtilization(first);parentPort.postMessage([first.idle,first.active,first.utilization,delta.idle>=0&&delta.active>=0]);},60);`,{eval:true});
        const [idle,active,utilization,delta]=await new Promise(resolve=>worker.once('message',resolve));
        assert.ok(idle>=40&&active>=0&&utilization<0.5&&delta,`${idle} ${active} ${utilization}`);
        const list=new BlockList();list.addAddress('1.2.3.4');list.addRange('10.0.0.1','10.0.0.9');list.addSubnet('8592:757c:efae:4e45::',64,'ipv6');list.addSubnet(new SocketAddress({address:'192.168.0.0'}),16);
        assert.deepStrictEqual(list.rules,['Subnet: IPv4 192.168.0.0/16','Subnet: IPv6 8592:757c:efae:4e45::/64','Range: IPv4 10.0.0.1-10.0.0.9','Address: IPv4 1.2.3.4']);
        assert.deepStrictEqual([list.check('1.2.3.4'),list.check('::ffff:1.2.3.4','ipv6'),list.check('::ffff:10.0.0.5','ipv6'),list.check('192.168.3.4'),list.check('8592:757c:efae:4e45::f','ipv6'),list.check('10.0.0.10'),list.check('x'),list.check('::1.2.3.4','ipv6')],[true,true,true,true,true,false,false,false]);
        const mapped=new BlockList();mapped.addSubnet('::ffff:0:0',96,'ipv6');assert.ok(mapped.check('1.2.3.4'));
        const copy=new BlockList();copy.fromJSON(JSON.stringify(list));assert.deepStrictEqual(copy.rules,[...list.rules].reverse());
        assert.ok(BlockList.isBlockList(list)&&!BlockList.isBlockList({})&&SocketAddress.isSocketAddress(new SocketAddress())&&!SocketAddress.isSocketAddress({}));
        assert.throws(()=>list.addAddress('x'),{code:'ERR_INVALID_ADDRESS'});assert.throws(()=>list.addSubnet('1.2.3.4',33),{code:'ERR_OUT_OF_RANGE'});assert.throws(()=>list.addRange('1.2.3.9','1.2.3.4'),{code:'ERR_INVALID_ARG_VALUE'});
        assert.strictEqual(util.inspect(mapped),"BlockList { rules: [ 'Subnet: IPv6 ::ffff:0:0/96' ] }");
        assert.deepStrictEqual(new SocketAddress().toJSON(),{address:'127.0.0.1',port:0,family:'ipv4',flowlabel:0});
        assert.deepStrictEqual(SocketAddress.parse('1.2.3.4:5').toJSON(),{address:'1.2.3.4',port:5,family:'ipv4',flowlabel:0});
        assert.deepStrictEqual([SocketAddress.parse('[::1]:80').address,SocketAddress.parse('[::1]:80').port,SocketAddress.parse('x')],['::1',0,undefined]);
        assert.strictEqual(util.inspect(new SocketAddress({address:'0:0::1',family:'IPv6',port:8})),"SocketAddress { address: '::1', port: 8, family: 'ipv6', flowlabel: 0 }");
        assert.throws(()=>new SocketAddress({address:'x'}),{code:'ERR_INVALID_ADDRESS'});assert.throws(()=>new SocketAddress({port:70000}),{code:'ERR_SOCKET_BAD_PORT'});
        assert.strictEqual(process.stdout.isTTY,tty.isatty(1)||undefined);
        if(!process.stdout.isTTY)assert.deepStrictEqual([process.stdout.columns,typeof process.stdout.getWindowSize],[undefined,'undefined']);
    "#,
  );
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn node_dns_resolver_reads_answers_like_node() {
  let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
  let port = socket.local_addr().unwrap().port();
  std::thread::spawn(move || {
    let label = |text: &str| {
      let mut out: Vec<u8> = text
        .split('.')
        .flat_map(|part| [&[part.len() as u8][..], part.as_bytes()].concat())
        .collect();
      out.push(0);
      out
    };
    let text = |value: &str| [&[value.len() as u8][..], value.as_bytes()].concat();
    let numbers: Vec<u8> = [2024010101u32, 7200, 3600, 1209600, 300]
      .iter()
      .flat_map(|n| n.to_be_bytes())
      .collect();
    let records: Vec<(u16, u32, Vec<u8>)> = vec![
      (1, 300, vec![192, 0, 2, 1]),
      (1, 60, vec![192, 0, 2, 2]),
      (
        28,
        300,
        [0x20, 1, 0x0d, 0xb8]
          .into_iter()
          .chain([0; 11])
          .chain([1])
          .collect(),
      ),
      (15, 300, [vec![0, 10], label("mail.example.test")].concat()),
      (16, 300, text("v=spf1 -all")),
      (16, 300, [text("a"), text("b")].concat()),
      (
        33,
        300,
        [vec![0, 1, 0, 2, 1, 187], label("svc.example.test")].concat(),
      ),
      (5, 300, label("alias.example.test")),
      (2, 300, label("ns1.example.test")),
      (12, 300, label("host.example.test")),
      (
        6,
        300,
        [
          label("ns1.example.test"),
          label("admin.example.test"),
          numbers,
        ]
        .concat(),
      ),
      (
        257,
        300,
        [&[0, 5][..], b"issue", b"letsencrypt.org"].concat(),
      ),
      (
        257,
        300,
        [&[128, 5][..], b"iodef", b"mailto:x@example.test"].concat(),
      ),
      (
        35,
        300,
        [
          vec![0, 100, 0, 10],
          text("S"),
          text("SIP+D2U"),
          text(""),
          label("_sip._udp.example.test"),
        ]
        .concat(),
      ),
      (52, 300, vec![3, 1, 1, 0xde, 0xad, 0xbe, 0xef]),
    ];
    let mut query = [0u8; 512];
    while let Ok((size, peer)) = socket.recv_from(&mut query) {
      let end = 12 + query[12..size].iter().position(|&byte| byte == 0).unwrap() + 5;
      let name = String::from_utf8_lossy(&query[12..end - 5]).into_owned();
      let kind = u16::from_be_bytes([query[end - 4], query[end - 3]]);
      let rcode = if name.contains("missing") {
        3
      } else if name.contains("fail") {
        2
      } else {
        0
      };
      let answers: Vec<_> = records
        .iter()
        .filter(|(ty, ..)| rcode == 0 && !name.contains("empty") && (kind == 255 || *ty == kind))
        .collect();
      let mut reply = [
        &query[..2],
        &[0x81, 0x80 | rcode, 0, 1],
        &(answers.len() as u16).to_be_bytes()[..],
        &[0, 0, 0, 0],
        &query[12..end],
      ]
      .concat();
      for (ty, ttl, data) in answers {
        reply.extend(
          [0xc0, 12]
            .into_iter()
            .chain(ty.to_be_bytes())
            .chain([0, 1])
            .chain(ttl.to_be_bytes())
            .chain((data.len() as u16).to_be_bytes())
            .chain(data.iter().copied()),
        );
      }
      socket.send_to(&reply, peer).unwrap();
    }
  });
  run(&r#"
        const {assert,dns}=__omapp,resolver=new dns.promises.Resolver({timeout:2000,tries:1}),server='127.0.0.1:PORT',name='example.test';
        resolver.setServers([server]);assert.deepStrictEqual(resolver.getServers(),[server]);
        assert.deepStrictEqual(await resolver.resolve4(name),['192.0.2.1','192.0.2.2']);
        assert.deepStrictEqual(await resolver.resolve4(name,{ttl:true}),[{address:'192.0.2.1',ttl:300},{address:'192.0.2.2',ttl:60}]);
        assert.deepStrictEqual(await resolver.resolve6(name),['2001:db8::1']);
        assert.deepStrictEqual(await resolver.resolveMx(name),[{exchange:'mail.example.test',priority:10}]);
        assert.deepStrictEqual(await resolver.resolveTxt(name),[['v=spf1 -all'],['a','b']]);
        assert.deepStrictEqual(await resolver.resolveSrv(name),[{name:'svc.example.test',port:443,priority:1,weight:2}]);
        assert.deepStrictEqual([await resolver.resolveCname(name),await resolver.resolveNs(name),await resolver.resolvePtr(name),await resolver.reverse('192.0.2.1')],[['alias.example.test'],['ns1.example.test'],['host.example.test'],['host.example.test']]);
        assert.deepStrictEqual(await resolver.resolveSoa(name),{nsname:'ns1.example.test',hostmaster:'admin.example.test',serial:2024010101,refresh:7200,retry:3600,expire:1209600,minttl:300});
        assert.deepStrictEqual(await resolver.resolveCaa(name),[{critical:0,issue:'letsencrypt.org'},{critical:128,iodef:'mailto:x@example.test'}]);
        assert.deepStrictEqual(await resolver.resolveNaptr(name),[{flags:'S',service:'SIP+D2U',regexp:'',replacement:'_sip._udp.example.test',order:100,preference:10}]);
        const [tlsa]=await resolver.resolveTlsa(name);assert.deepStrictEqual([tlsa.certUsage,tlsa.selector,tlsa.match,Buffer.from(tlsa.data).toString('hex'),tlsa.data instanceof ArrayBuffer],[3,1,1,'deadbeef',true]);
        const any=await resolver.resolveAny(name);
        assert.deepStrictEqual(any.map(record=>record.type),['A','A','AAAA','MX','TXT','TXT','SRV','CNAME','NS','PTR','SOA','CAA','CAA','NAPTR','TLSA']);
        assert.deepStrictEqual([any[0],any[3],any[4]],[{address:'192.0.2.1',ttl:300,type:'A'},{exchange:'mail.example.test',priority:10,type:'MX'},{entries:['v=spf1 -all'],type:'TXT'}]);
        for(const [host,code] of [['missing.test','ENOTFOUND'],['fail.test','ESERVFAIL'],['empty.test','ENODATA']])await assert.rejects(resolver.resolve4(host),{code,message:`queryA ${code} ${host}`,syscall:'queryA',hostname:host,errno:undefined});
        assert.deepStrictEqual(await resolver.resolve(name,'MX'),[{exchange:'mail.example.test',priority:10}]);
        assert.throws(()=>resolver.resolve(name,'BOGUS'),{code:'ERR_INVALID_ARG_VALUE'});assert.throws(()=>resolver.setServers(['x']),{code:'ERR_INVALID_IP_ADDRESS'});
        await assert.rejects(resolver.reverse('x'),{code:'EINVAL',syscall:'getHostByAddr'});
        dns.setServers([server]);
        assert.deepStrictEqual(await new Promise((resolve,reject)=>dns.resolveMx(name,(error,value)=>error?reject(error):resolve(value))),[{exchange:'mail.example.test',priority:10}]);
        assert.deepStrictEqual([await dns.promises.resolve6(name),dns.promises.getServers()],[['2001:db8::1'],[server]]);
        const callbacks=new dns.Resolver();callbacks.setServers([server]);
        assert.deepStrictEqual(await new Promise(resolve=>callbacks.reverse('192.0.2.1',(error,names)=>resolve(names))),['host.example.test']);
        const cancelled=resolver.resolve4(name);resolver.cancel();await assert.rejects(cancelled,{code:'ECANCELLED'});
        assert.deepStrictEqual([dns.NOTFOUND,dns.promises.TIMEOUT,dns.getDefaultResultOrder()],['ENOTFOUND','ETIMEOUT','verbatim']);
        if(process.platform!=='win32'){
            assert.deepStrictEqual(await dns.promises.lookupService('127.0.0.1',22),{hostname:'localhost',service:'ssh'});
            assert.deepStrictEqual(await new Promise(resolve=>dns.lookupService('127.0.0.1',80,(error,...names)=>resolve(names))),['localhost','http']);
            assert.throws(()=>dns.lookupService('x',22,()=>{}),{code:'ERR_INVALID_ARG_VALUE',message:"The argument 'address' is invalid. Received 'x'"});
        }
    "#.replace("PORT", &port.to_string()));
}

#[test]
fn node_fs_vectors_statfs_and_glob_match_node() {
  let dir = tempfile::tempdir().unwrap();
  let root = serde_json::to_string(&dir.path()).unwrap();
  run(&format!(
    r#"
        const {{assert,fs,path}}=__omapp,root={root},fold=process.platform!=='linux',posix=list=>list.map(file=>file.replaceAll('\\','/')),sort=list=>posix(list).sort();
        for(const file of ['a.js','b.ts','.hidden.js','src/c.js','src/d.JS','src/.e.js','src/deep/f.js','src/deep/g.txt','.dot/h.js','lib/i.js']){{fs.mkdirSync(path.join(root,path.dirname(file)),{{recursive:true}});fs.writeFileSync(path.join(root,file),'');}}
        const glob=(pattern,o)=>sort(fs.globSync(pattern,{{cwd:root,...o}})),d=fold?['src/d.JS']:[];
        assert.deepStrictEqual(glob('*.js'),['a.js']);
        assert.deepStrictEqual(glob('**/*.js'),['a.js','lib/i.js','src/c.js',...d,'src/deep/f.js']);
        assert.deepStrictEqual(glob('**'),['.','a.js','b.ts','lib','lib/i.js','src','src/c.js','src/d.JS','src/deep','src/deep/f.js','src/deep/g.txt']);
        assert.deepStrictEqual(glob('src/**'),['src','src/c.js','src/d.JS','src/deep','src/deep/f.js','src/deep/g.txt']);
        assert.deepStrictEqual(glob('*/*.{{js,ts}}'),['lib/i.js','src/c.js',...d]);
        assert.deepStrictEqual(glob('src/[cd].js'),['src/c.js',...d]);
        assert.deepStrictEqual(glob('src/[!c].*'),['src/d.JS']);
        assert.deepStrictEqual(glob('**/*.js',{{exclude:['src/**']}}),['a.js','lib/i.js']);
        assert.deepStrictEqual(glob('**/*.js',{{exclude:p=>p.includes('deep')}}),['a.js','lib/i.js','src/c.js',...d]);
        assert.deepStrictEqual(glob(['a.js','nope.js','src']),['a.js','src']);
        assert.deepStrictEqual([glob('./src/*.js'),glob('src/../a.js'),glob('.dot/*')],[['src/c.js',...d],['a.js'],['.dot/h.js']]);
        assert.deepStrictEqual(fs.globSync('*.js',{{cwd:root,withFileTypes:true}}).map(entry=>[entry.name,entry.parentPath===root,entry.isFile()]),[['a.js',true,true]]);
        assert.deepStrictEqual(glob(path.join(root,'src/*.js')),posix([path.join(root,'src/c.js'),...d.map(file=>path.join(root,file))]));
        assert.deepStrictEqual(await new Promise((resolve,reject)=>fs.glob('*.js',{{cwd:root}},(error,list)=>error?reject(error):resolve(list))),['a.js']);
        assert.deepStrictEqual(sort(await Array.fromAsync(fs.promises.glob('src/*',{{cwd:root}}))),['src/c.js','src/d.JS','src/deep']);
        if(process.platform!=='win32'){{const stats=fs.statfsSync(root),big=await fs.promises.statfs(root,{{bigint:true}});
        assert.deepStrictEqual(Object.keys(stats),['type','bsize','frsize','blocks','bfree','bavail','files','ffree']);
        assert.ok(stats.bsize>0&&stats.blocks>=stats.bfree&&big.bsize===BigInt(stats.bsize));
        assert.throws(()=>fs.statfsSync(path.join(root,'missing')),{{code:'ENOENT'}});}}
        const fd=fs.openSync(path.join(root,'v.bin'),'w+');
        assert.strictEqual(fs.writevSync(fd,[Buffer.from('abc'),new Uint8Array([100,101])]),5);
        const a=Buffer.alloc(2),b=Buffer.alloc(4);assert.strictEqual(fs.readvSync(fd,[a,b],0),5);assert.deepStrictEqual([a.toString(),b.toString('latin1')],['ab','cde\0']);
        const [written]=await new Promise(resolve=>fs.writev(fd,[Buffer.from('XY')],1,(error,count,buffers)=>resolve([count,buffers])));assert.strictEqual(written,2);
        assert.strictEqual(await new Promise(resolve=>fs.readv(fd,[a],0,(error,count)=>resolve(count+a.toString()))),'2aX');
        const promised=await __omapp.util.promisify(fs.readv)(fd,[Buffer.alloc(2)],0);assert.deepStrictEqual([promised.bytesRead,promised.buffers[0].toString(),(await __omapp.util.promisify(fs.writev)(fd,[Buffer.from('a')],0)).bytesWritten],[2,'aX',1]);
        assert.deepStrictEqual([await new Promise(resolve=>fs.fsync(fd,(...args)=>resolve(args.length))),await new Promise(resolve=>fs.utimes(path.join(root,'missing'),1,1,error=>resolve(error.syscall)))],[1,'utime']);
        fs.closeSync(fd);
        const handle=await fs.promises.open(path.join(root,'v.bin'),'r+');
        assert.strictEqual((await handle.writev([Buffer.from('12')],3)).bytesWritten,2);
        const c=Buffer.alloc(5);assert.deepStrictEqual([(await handle.readv([c],0)).bytesRead,c.toString()],[5,'aXY12']);
        await handle.close();
        await assert.rejects(handle.stat(),{{code:'EBADF',syscall:'fstat',message:'file closed'}});
        if(process.platform!=='win32'){{const ro=await fs.promises.open(path.join(root,'v.bin'));await assert.rejects(ro.write('x'),{{code:'EBADF',syscall:'write',message:'EBADF: bad file descriptor, write'}});await ro.close();}}
        assert.throws(()=>fs.readvSync(fd,'x'),{{code:'ERR_INVALID_ARG_TYPE'}});
    "#
  ));
}

#[test]
fn node_fs_arguments_encodings_and_options_match_node() {
  let dir = tempfile::tempdir().unwrap();
  let root = serde_json::to_string(&dir.path().canonicalize().unwrap()).unwrap();
  run(
    &r#"
        const {assert,fs,path,util}=__omapp,root=ROOT,file=path.join(root,'x.txt'),sleep=ms=>new Promise(resolve=>setTimeout(resolve,ms));
        fs.writeFileSync(file,'xyz\n');
        assert.throws(()=>fs.createReadStream(null,{windowsHandle:1n,fd:2}),{code:'ERR_INCOMPATIBLE_OPTION_PAIR'});
        assert.throws(()=>fs.createWriteStream(null,{windowsHandle:1n}),{code:'ERR_FEATURE_UNAVAILABLE_ON_PLATFORM'});
        assert.deepStrictEqual([fs.readdirSync(root,'hex'),fs.realpathSync(file,'base64'),fs.readFileSync(path.join(root,'new.txt'),{flag:'a+',encoding:'utf8'}),fs.existsSync(path.join(root,'new.txt'))],[[Buffer.from('x.txt').toString('hex')],Buffer.from(fs.realpathSync(file)).toString('base64'),'',true]);
        if(process.platform!=='win32'){fs.mkdirSync(path.join(root,'m1'),0o10644);fs.mkdirSync(path.join(root,'m2'),'10600');assert.deepStrictEqual([fs.statSync(path.join(root,'m1')).mode&0o777,fs.statSync(path.join(root,'m2')).mode&0o777],[0o644,0o600]);}
        const fd=fs.openSync(file,'r'),buffer=Buffer.alloc(4);
        assert.deepStrictEqual([fs.readSync(fd,buffer,{position:0}),fs.readSync(fd,buffer,null),fs.readSync(fd,Buffer.alloc(0),0,0,'x'.length-1),fs.readSync(fd,buffer,0,4,2n**63n-5n),(await util.promisify(fs.read)(fd,{position:1})).bytesRead],[4,4,0,0,3]);
        for(const [value,code] of [[2n**63n-4n,'ERR_OUT_OF_RANGE'],[-0.5,'ERR_OUT_OF_RANGE'],['1','ERR_INVALID_ARG_TYPE']])assert.throws(()=>fs.readSync(fd,buffer,0,4,value),{code});
        assert.throws(()=>fs.readSync(fd,buffer,[]),{code:'ERR_INVALID_ARG_TYPE',message:/"options"/});
        assert.throws(()=>fs.readSync(fd,Buffer.alloc(0),0,1,0),{code:'ERR_INVALID_ARG_VALUE'});
        assert.throws(()=>fs.read(fd,4,0,'utf8',()=>{}),{code:'ERR_INVALID_ARG_TYPE',message:/"buffer"/});
        assert.throws(()=>fs.read(fd,{buffer:null},()=>{}),{code:'ERR_INVALID_ARG_TYPE'});
        const handle=await fs.promises.open(file);await assert.rejects(handle.read(new Uint8Array(0),0,1,0),{code:'ERR_INVALID_ARG_VALUE'});await handle.close();
        fs.closeSync(fd);
        assert.throws(()=>fs.writeSync(1,true),{code:'ERR_INVALID_ARG_TYPE',message:/"buffer"/});
        assert.throws(()=>fs.fchmod(1,'123x'),{code:'ERR_INVALID_ARG_VALUE'});
        assert.throws(()=>fs.fchmodSync(1,1.5),{code:'ERR_OUT_OF_RANGE'});
        assert.throws(()=>fs.fchown(1,''),{code:'ERR_INVALID_ARG_TYPE',message:/"uid"/});
        assert.throws(()=>fs.opendirSync(root,{encoding:'no'}),{code:'ERR_INVALID_ARG_VALUE',message:"The argument 'encoding' is invalid encoding. Received 'no'"});
        assert.deepStrictEqual([fs._toUnixTimestamp('1'),fs._toUnixTimestamp(new Date(2000)),Object.getPrototypeOf(fs.constants),fs.constants.S_IRUSR,fs.constants.UV_DIRENT_DIR],[1,2,null,256,2]);
        assert.throws(()=>fs._toUnixTimestamp(NaN),{code:'ERR_INVALID_ARG_TYPE'});
        assert.throws(()=>fs.createReadStream(null,{fd:'k'}),{code:'ERR_INVALID_ARG_TYPE'});
        assert.throws(()=>fs.createWriteStream(46),{code:'ERR_INVALID_ARG_TYPE'});
        assert.throws(()=>fs.watch(root,{ignore:''}),{code:'ERR_INVALID_ARG_VALUE'});
        assert.throws(()=>fs.watch(root,{ignore:[1]}),{code:'ERR_INVALID_ARG_TYPE'});
        const seen=[],watcher=fs.watch(root,{ignore:['*.log',/^skip/,name=>name==='fn.txt']},(type,name)=>seen.push(name));await sleep(100);
        for(const name of ['a.log','skip.txt','fn.txt','keep.txt'])fs.writeFileSync(path.join(root,name),'1');
        for(let i=0;i<100&&!seen.includes('keep.txt');i++)await sleep(50);
        watcher.close();assert.ok(seen.includes('keep.txt')&&!seen.some(name=>['a.log','skip.txt','fn.txt'].includes(name)),String(seen));
        if(process.platform!=='win32'){
          const target=path.join(root,'t'),from=path.join(root,'f'),to=path.join(root,'o');
          fs.mkdirSync(path.join(target,'dir'),{recursive:true});fs.writeFileSync(path.join(target,'dir','n.txt'),'n');fs.writeFileSync(path.join(target,'file.txt'),'file');
          fs.mkdirSync(path.join(from,'a'),{recursive:true});fs.mkdirSync(path.join(to,'a','entry'),{recursive:true});fs.symlinkSync(path.join(target,'file.txt'),path.join(from,'a','entry'));
          fs.cpSync(from,to,{dereference:true,recursive:true});assert.strictEqual(fs.readFileSync(path.join(to,'a','entry'),'utf8'),'file');
          fs.rmSync(path.join(to,'a','entry'));fs.writeFileSync(path.join(to,'a','entry'),'kept');fs.rmSync(path.join(from,'a','entry'));fs.symlinkSync(path.join(target,'dir'),path.join(from,'a','entry'));
          assert.throws(()=>fs.cpSync(from,to,{dereference:true,recursive:true}),{code:'ENOTDIR'});assert.strictEqual(fs.readFileSync(path.join(to,'a','entry'),'utf8'),'kept');
        }
        {const dir=fs.opendirSync(root);dir.closeSync();dir[Symbol.dispose]();assert.throws(()=>dir.readSync(),{code:'ERR_DIR_CLOSED'});assert.throws(()=>dir.closeSync(),{code:'ERR_DIR_CLOSED'});await assert.rejects(dir.read(),{code:'ERR_DIR_CLOSED'});
          const done=await fs.promises.opendir(root);for await(const entry of done);await assert.rejects(done.close(),{code:'ERR_DIR_CLOSED'});}
        fs.mkdirSync(path.join(root,'cf','bar'),{recursive:true});fs.mkdirSync(path.join(root,'ct'));fs.writeFileSync(path.join(root,'ct','bar'),'file');
        const filter=name=>!name.includes('bar');fs.cpSync(path.join(root,'cf','bar'),path.join(root,'ct','bar'),{filter,recursive:true});await fs.promises.cp(path.join(root,'cf','bar'),path.join(root,'ct','bar'),{filter,recursive:true});
    "#
    .replace("ROOT", &root),
  );
}

#[test]
fn node_crypto_keys_signatures_and_kdfs_match_node() {
  run(
    r#"
        const {assert,crypto,util}=__omapp,msg=Buffer.from('hello h2o'),hash=value=>crypto.createHash('sha256').update(value).digest('hex');
        const rsaDer='MIIEvwIBADANBgkqhkiG9w0BAQEFAASCBKkwggSlAgEAAoIBAQC1g8caNlHfV5pKM5XtVKZYhyipR8ftOOdvAKj8Nd1/AoU9cF42yGHO5PZxkCbIRYISOfLcGqyRqOp6kIPisVHvA/ixKUdGX0xEoCVhbHWMTTWiXlXXe+vnVcFbRMyMWA9sf6fDzlV1a1N75AnPzHfpbWsrLoS3gvZnsWE0TYHQeRRH5iz/VsMc62IJIhnPEhy1AiFCtKd4guycGbi5oT+HTfIy4Sw4xUrfjIB7H7Xn54mVeDR4dDEXtv/PQYtP1Wuq9NgPy0gFZ8fu7ENwyDBZY0QQ6/kzVgMua6C9DVxnFA2hTgnLO+AQLLaRN5iKWzfjQ4iz4harp0Nmze/Va7v7AgMBAAECggEAGWakr6yHU4pg+zOcg6xTZP3GY74O98mn9Wwxua2uCTk957r4VuaUGA20K8Xg734ZStn/fEFirIrnWUSCTZsZMf9WcjBVGuojdFJhjhsimKzbWGqmzPNjWqmxAnKDxLteroUaDI2CKbQzEsTMLLSv2SN976U1tFqS3IWW6pNSxcIBg4fSub9PgVwoo4SoOcr6njftKrH/U3D65TsoYshy8wEkbpIL7zOiaW3TuLceQMx9U6rEtEGza92mVKOsRTqNluOvXJr/nmQcrNxpShf9A3sXfz7TgHkAbUFwWKT8UYY0oIiFvMhirOulx14mbSOKqcUOx8QqTMxlHVuzXnVBpQKBgQD7RM2ALY7niUqjpb+/jUsfh+iexOXmdg9Cks0beiI3ZlRD4BCYkLTS55PtRqLi7vKY/nFlyPwvOVS3G1UFNiHQJJSqeu1hLR8X7vYwX3ZD/TuipAn8XaWSLu/xzZnLpEqne887QQuiVjqP3XhpUcQVIQChPFj94WaAciGfAQi5pwKBgQC47rzs4j+qPnWCoS+Vvf3bBxgVrlJM+q7ss7XLQYK26mNFPKboBeJzLzD6v83VtwlqYbynZqndgmgfKy4NrxrGyIJde34cLUPXt4qtbyhdxN6fjOP+wwBA9fpIUW7IswwlOz/yerPI9JHAMZs/MFjzKrP+nenfD6eVZy4CglANjQKBgQDmblSfxigWAnxm06yjuKo6QmN8p0nHLmIURZjAKCOU9s00ahoOMDcEa8fnhC4BO+1TjZTlKYrMrCEaw4AXBWvA/KsyJQXpZn3rbwRrnEBTXbsBDrrxq9gZ1d3KvSjb7tFgA1UrHB3VRIr0QMEapRfT4K45L6TVP47HIOPgdAxSZQKBgQCsSQXK7hB/ywZwtzd8mm6oIZjHggp8WsKiE94WSKa9P+lRtGqOGAVaZ6mKwSvCoW3tJLa7gcJYccgM2Y5jAzG/5UbGTmkzWNwuWHiikL8bdHAuVfSGACb5Xe9YdjzuTxfOi79MaBGb8nTih5RpLuJ/T9Y2K+mYfJ4UavaLMdngdQKBgQCn537D4+XAgxJKf0Z6fjSz1vUi39Tcmsn+oV7+nf7U8RfehFl69HarNpem5rfjmaUnghOSgd6gJVYPzlCI6AcyQfGdYUjeRxfl5/mWMtzSGX7rEM4wkhJVlmPAP3qth3i5zSfQ8/Mp8jX/+gn/FglHTOMOJDlncL8zJTi+FTEfuQ==';
        const rsa=crypto.createPrivateKey({key:Buffer.from(rsaDer,'base64'),format:'der',type:'pkcs8'}),rsaPublic=crypto.createPublicKey(rsa);
        const pkcs1=rsa.export({type:'pkcs1',format:'pem'});assert.strictEqual(hash(pkcs1),'d786c238780bf710c299c17e04599711a16629e2fb295f9ea39d34c2ba1ed4c2');
        assert.ok(crypto.createPrivateKey(pkcs1).equals(rsa));assert.ok(!rsa.equals(rsaPublic));
        assert.strictEqual(hash(rsaPublic.export({type:'spki',format:'der'})),'1dd714d2993e56cce33ceb3a100bac5b0e6238f3418d19c0a23d3ff5629ba6fe');
        assert.strictEqual(hash(rsaPublic.export({type:'pkcs1',format:'der'})),'73cb3b74d10306fa7f03641e02320bce5788648d73f2d0e7212502736868c4d9');
        assert.strictEqual(hash(JSON.stringify(rsa.export({format:'jwk'}))),'cc2cb7ddb9c0196c74cf1c44e46e21f4583678f0a46dbc62f930a7b2cfc4d108');
        assert.ok(crypto.createPrivateKey({key:rsa.export({format:'jwk'}),format:'jwk'}).equals(rsa));
        assert.deepStrictEqual([rsa.type,rsa.asymmetricKeyType,rsa.asymmetricKeyDetails,rsaPublic.type],['private','rsa',{modulusLength:2048,publicExponent:65537n},'public']);
        assert.strictEqual(crypto.sign('sha256',msg,rsa).toString('hex').slice(0,64),'6e6d4069d6ca270c300d20ff6e3e3a063ff09f762d53298eb08555b790443fe9');
        const signer=crypto.createSign('RSA-SHA256');signer.update('hello ');signer.update('h2o');assert.strictEqual(signer.sign(pkcs1,'hex').slice(0,64),'6e6d4069d6ca270c300d20ff6e3e3a063ff09f762d53298eb08555b790443fe9');
        const pss='sz3NYpZrXeggOHhz3kCAIIUyoTDefQ3BfzeYwzGsERIsHRHvCP+wpz7d1ZQNJi8/9TFOCfv76lABkLuw20rwWGKDAqA/XfCN03w8xTfQkNUvk9BEe8SvCF0p6GMvZKQTGx8yGO69BDJFDmheo0O044B4yHfvko7UvXmO5KYnOuV7Nmo2gUZxpfoSE2Ey7PJu6WMNa6QeXwoMwIbIRLz/wtrjiQqoSo8dfdTs0yEL1ezgFJtBvsrz/VBt5V4HCGHad39JQpXzAmBkM34teFzJN9oP8iwkfjuj+bBBmYRKaTaoDJ3BZYpBF1TKlF0bvoQS1tysi+2blLEmg/Sgg5wkRA==';
        const padding=crypto.constants.RSA_PKCS1_PSS_PADDING;
        assert.ok(crypto.verify('sha384',msg,{key:rsaPublic,padding},Buffer.from(pss,'base64')));
        assert.ok(crypto.verify('sha512',msg,{key:rsa,padding},crypto.sign('sha512',msg,{key:rsa,padding,saltLength:64})));
        assert.ok(!crypto.verify('sha256',msg,rsaPublic,Buffer.alloc(256)));
        const salted=crypto.sign('sha256',msg,{key:rsa,padding,saltLength:10});assert.ok(crypto.verify('sha256',msg,{key:rsa,padding,saltLength:10},salted)&&crypto.verify('sha256',msg,{key:rsa,padding},salted)&&!crypto.verify('sha256',msg,{key:rsa,padding,saltLength:11},salted)&&crypto.verify('sha256',msg,{key:rsa,padding},crypto.sign('sha256',msg,{key:rsa,padding})));
        assert.strictEqual(crypto.privateDecrypt({key:rsa,oaepHash:'sha256',oaepLabel:Buffer.from('label')},Buffer.from('I6TWWc0Tht/UiEYrtR9jJ5GpFkA3GMqtMICnsTLo827/9Abftb81Qd2OtF6DEcG9dg95aTl55aFjhX0QN8NA3DU7YZ31ff59TRThP1m52DL/qvylB7RdyTkgukAj2/xmwErlJangnFSH6y4d9i12B44d5Pfj+oQGoBfA/SZ+Gd0RL2yAKW+mEqCqe2jxJA8MfLSKN/Z2PhNW6v0SSuhjSMR3gs9wvQp6325vnhE6TRXhxEERSdYz7k77WRUR8FUkt7UNjWsjIaO4Z8XOBgTI9mvMRQBvbJB/sbN/hCuGnqEZIuzrWM04LAMIeQjkPPz+cXnnBgWPC58lTwsDR9qqiQ==','base64')).toString(),'hello h2o');
        assert.strictEqual(crypto.privateDecrypt({key:rsa,padding:crypto.constants.RSA_PKCS1_PADDING},Buffer.from('GsgFag0hwMHEoBe6KrP8Kyk4VkkaboYOZ8bBhNqB3PUSGAx6ZHGnznT8edmrHoLsTpwtadZ+dbkblDMTXlWG2pX2MDjz2i3yYqBn3gOkoKjrDMjqsBmwj2dH7or25XiiREWZ6KDz0OrlTWyuF9LNMnHqkiq/7z4JnCNA/YSzkwhYYyyuqSK6gIE3EpGavQXs7BhikTncW990DR6Z45Rz4raDW6QAt+NPQHNwR64Ytn37PUaDFBjFFYVkTchrmBQT1KJl8LXR8rzF/C8lLL98HVxtsZym2ya0oaQD9iTqGlrkBSs0S+IxUJmJcDoNmfIZ1WMvGCowWinWWppEKAac0Q==','base64')).toString(),'hello h2o');
        assert.strictEqual(crypto.privateDecrypt(rsa,crypto.publicEncrypt(rsaPublic,msg)).toString(),'hello h2o');
        assert.throws(()=>crypto.privateDecrypt(rsa,Buffer.alloc(256,1)),{code:'ERR_OSSL_RSA_OAEP_DECODING_ERROR'});
        assert.throws(()=>crypto.publicEncrypt(rsaPublic,Buffer.alloc(215)),{code:'ERR_OSSL_RSA_DATA_TOO_LARGE_FOR_KEY_SIZE'});
        const ec=crypto.createPrivateKey('-----BEGIN EC PRIVATE KEY-----\nMHcCAQEEIIG+s5J1c36/gJS8B3T4WZgsm/mVPw9h0Imbgyj/1GpzoAoGCCqGSM49\nAwEHoUQDQgAElI3PLMevVdcqqsX4mEbJnHxcvDwuu6/D/LilFYQZ8ezzk1D9eER9\nkZBPBpBv/kAEJEuuNxYJ1eDm9HcFChC1mw==\n-----END EC PRIVATE KEY-----\n');
        const ecPem='-----BEGIN PUBLIC KEY-----\nMFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAElI3PLMevVdcqqsX4mEbJnHxcvDwu\nu6/D/LilFYQZ8ezzk1D9eER9kZBPBpBv/kAEJEuuNxYJ1eDm9HcFChC1mw==\n-----END PUBLIC KEY-----\n';
        assert.deepStrictEqual(ec.export({format:'jwk'}),{kty:'EC',x:'lI3PLMevVdcqqsX4mEbJnHxcvDwuu6_D_LilFYQZ8ew',y:'85NQ_XhEfZGQTwaQb_5ABCRLrjcWCdXg5vR3BQoQtZs',crv:'P-256',d:'gb6zknVzfr-AlLwHdPhZmCyb-ZU_D2HQiZuDKP_UanM'});
        assert.strictEqual(ec.export({type:'pkcs8',format:'der'}).toString('base64'),'MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQggb6zknVzfr+AlLwHdPhZmCyb+ZU/D2HQiZuDKP/UanOhRANCAASUjc8sx69V1yqqxfiYRsmcfFy8PC67r8P8uKUVhBnx7POTUP14RH2RkE8GkG/+QAQkS643FgnV4Ob0dwUKELWb');
        assert.strictEqual(crypto.createPublicKey(ec).export({type:'spki',format:'pem'}),ecPem);assert.deepStrictEqual(ec.asymmetricKeyDetails,{namedCurve:'prime256v1'});
        assert.ok(crypto.verify('sha256',msg,ecPem,Buffer.from('MEUCIQCZSBGRm9oo/Y6idzvsJxXFy3LZvZvQ4suw0KeOgGZp0AIgd0ZaM7YXh4KR9PFedOAd85uaHUI4+6TYZWRvJPNlC0I=','base64')));
        assert.ok(crypto.verify('sha256',msg,{key:ecPem,dsaEncoding:'ieee-p1363'},Buffer.from('SHfQsOpqTWQGOP8Gnb4B1IO2JCUtO9LD4ihJBVU1Hw2yr0aVAdlypRqzwcIMAD8P4nUK93HOL8rnVTd88w+fhg==','base64')));
        const p1363=crypto.sign(null,msg,{key:ec,dsaEncoding:'ieee-p1363'});assert.strictEqual(p1363.length,64);assert.ok(crypto.verify(null,msg,{key:ec,dsaEncoding:'ieee-p1363'},p1363));
        const verifier=crypto.createVerify('sha256');verifier.update(msg);assert.ok(verifier.verify(ecPem,crypto.sign('sha256',msg,ec)));
        assert.ok(crypto.verify('sha512',msg,ecPem,crypto.sign('sha512',msg,ec)));
        const certificates=['-----BEGIN CERTIFICATE-----\nMIIBDDCBsgIJAJ0+4NzYE8qJMAoGCCqGSM49BAMCMA4xDDAKBgNVBAMMA2gybzAe\nFw0yNjExMDIwNzMzMjVaFw0zNjEwMzAwNzMzMjVaMA4xDDAKBgNVBAMMA2gybzBZ\nMBMGByqGSM49AgEGCCqGSM49AwEHA0IABJhLmqF04CXNo2cwI3eUzBqspDNeZZcs\nY4hdET7UOD1eIBE0xc6gTDAOhK6vX98fjKeWgXUIKQOdETq9Wgcs44swCgYIKoZI\nzj0EAwIDSQAwRgIhAIjj9M6qgebs/3QmbVW6YaHBG/MbIPJj/V0PKfW+IDp7AiEA\ntzF4aVQYhNX4YqXPbHKtosLXAoa4OMfxbtqHSmp09dE=\n-----END CERTIFICATE-----\n','-----BEGIN CERTIFICATE-----\nMIIBIzCBy6ADAgECAgkArnKlMWQNvl4wCgYIKoZIzj0EAwIwDjEMMAoGA1UEAwwD\naDJvMB4XDTI2MTEwMjA3MzM0MFoXDTM2MTAzMDA3MzM0MFowDjEMMAoGA1UEAwwD\naDJvMFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEmEuaoXTgJc2jZzAjd5TMGqyk\nM15llyxjiF0RPtQ4PV4gETTFzqBMMA6Erq9f3x+Mp5aBdQgpA50ROr1aByzji6MS\nMBAwDgYDVR0RBAcwBYIDaDJvMAoGCCqGSM49BAMCA0cAMEQCIDhR+XN/BuK/LZGr\nLqCrh0ZlxYTQD5g/aMn2N4umdiN/AiA98y2nwnjq5OX3NV6mUyWhoLUYdQXBfieI\nV2WA6cE2hg==\n-----END CERTIFICATE-----\n'];
        for(const pem of certificates)assert.strictEqual(crypto.createPublicKey(pem).export({type:'spki',format:'der'}).toString('base64'),'MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEmEuaoXTgJc2jZzAjd5TMGqykM15llyxjiF0RPtQ4PV4gETTFzqBMMA6Erq9f3x+Mp5aBdQgpA50ROr1aByzjiw==');
        const ec384=crypto.createPrivateKey('-----BEGIN PRIVATE KEY-----\nMIG2AgEAMBAGByqGSM49AgEGBSuBBAAiBIGeMIGbAgEBBDBBGaOiYcvVt0Ti9NSA\nF/mVr6BFt95DB0/It+CuaspprPSc9zXk4bvJJM82VtnQZtahZANiAAQdZkCvhdUI\nYAQZtAa2L7QoQaSF3nye8v3u6TO6s/epQ17osHv/M2mMghG4miLZjo4oeRbLhhaN\ncDHea2SoXj+W97mOqeBAL3THY5NDx4NeSwQKX7ZdB84Za1FUWNlpEJs=\n-----END PRIVATE KEY-----\n');
        assert.ok(crypto.verify('sha384',msg,ec384,Buffer.from('MGUCMQCLDkOAs1e4uxnhaW7rZntDHBUu6mf0Vf3RONP2zCNOKxCahEaNFYzu+UVYimuAOwoCMGiBbtVlaKns10HHSIi0K2vXPUHn04VFl1+iuZtfk2uIHM5zotjC1iFheYflXYlcPQ==','base64')));
        assert.ok(crypto.verify('sha384',msg,ec384,crypto.sign('sha384',msg,ec384)));
        const ed=crypto.createPrivateKey('-----BEGIN PRIVATE KEY-----\nMC4CAQAwBQYDK2VwBCIEICL95NdoRvNMwGUzfxxO354E/RxQrcT3ky9upJg3AGl2\n-----END PRIVATE KEY-----\n');
        assert.strictEqual(crypto.createPublicKey(ed).export({type:'spki',format:'der'}).toString('hex'),'302a300506032b657003210068646bbae5e0ceaf8564a58545c400d6735345a7103f3fbabd3d45603b4f0dea');
        assert.strictEqual(crypto.sign(undefined,msg,ed).toString('hex'),'d3780a92c554bd37eda3bf3b71ff5ae3ebfe31f8b717309374b07727e8fe75bb61b00c7b7628ed29590fabaf0b89da719d0e84f6b910ff91e13753b3ab5f310f');
        assert.deepStrictEqual(ed.export({format:'jwk'}),{crv:'Ed25519',d:'Iv3k12hG80zAZTN_HE7fngT9HFCtxPeTL26kmDcAaXY',x:'aGRruuXgzq-FZKWFRcQA1nNTRacQPz-6vT1FYDtPDeo',kty:'OKP'});
        assert.deepStrictEqual([ed.asymmetricKeyType,ed.asymmetricKeyDetails],['ed25519',{}]);
        for(const [type,o,digest] of [['ec',{namedCurve:'P-384'},'sha384'],['ec',{namedCurve:'prime256v1'}],['ed25519',{}]]){
            const {publicKey,privateKey}=await util.promisify(crypto.generateKeyPair)(type,o),data=Buffer.from('data');
            assert.ok(crypto.verify(digest,data,publicKey,crypto.sign(digest,data,privateKey)),type);
            const pem=crypto.generateKeyPairSync(type,{...o,privateKeyEncoding:{type:'pkcs8',format:'pem'}}).privateKey;assert.ok(crypto.createPrivateKey(pem).export({type:'pkcs8',format:'pem'})===pem);
        }
        assert.strictEqual(await new Promise((resolve,reject)=>crypto.sign(null,msg,ed,(error,value)=>error?reject(error):resolve(value.length))),64);
        const generated=crypto.generateKeyPairSync('rsa',{modulusLength:2048});assert.ok(generated.privateKey.asymmetricKeyDetails.modulusLength===2048&&crypto.verify('sha256',msg,generated.publicKey,crypto.sign('sha256',msg,generated.privateKey)));
        assert.throws(()=>crypto.createPrivateKey('garbage'),{code:'ERR_OSSL_UNSUPPORTED'});
        assert.throws(()=>crypto.createPrivateKey(ecPem),{code:'ERR_OSSL_UNSUPPORTED'});
        assert.throws(()=>ec.export({type:'pkcs1',format:'pem'}),{code:'ERR_CRYPTO_INCOMPATIBLE_KEY_OPTIONS'});
        assert.throws(()=>new crypto.KeyObject(),{code:'ERR_INVALID_ARG_VALUE'});
        const secret=crypto.createSecretKey('abc','utf8');
        assert.deepStrictEqual([secret.type,secret.symmetricKeySize,secret.asymmetricKeyType,secret.export().toString(),secret.export({format:'jwk'})],['secret',3,undefined,'abc',{kty:'oct',k:'YWJj'}]);
        assert.ok(secret.equals(crypto.createSecretKey(Buffer.from('abc'))));assert.ok(util.types.isKeyObject(secret)&&!util.types.isKeyObject({}));
        assert.strictEqual(crypto.createHmac('sha256',secret).update('x').digest('hex'),crypto.createHmac('sha256','abc').update('x').digest('hex'));
        assert.strictEqual(crypto.generateKeySync('aes',{length:256}).symmetricKeySize,32);
        assert.strictEqual(crypto.scryptSync('password','salt',32,{N:1024,r:8,p:2}).toString('hex'),'1765486cf4c5597fb5308d16b99794d7d3a0bd2e9464b9acb1ca32031a85dfed');
        assert.strictEqual((await util.promisify(crypto.scrypt)('','',64,{cost:16,blockSize:1,parallelization:1})).toString('hex'),'77d6576238657b203b19ca42c18a0497f16b4844e3074ae8dfdffa3fede21442fcd0069ded0948f8326a753a0fc81f17e8d3e0fb2e0d3628cf35e20c38d18906');
        assert.throws(()=>crypto.scryptSync('p','s',16,{N:3}),{code:'ERR_CRYPTO_INVALID_SCRYPT_PARAMS'});
        assert.throws(()=>crypto.scryptSync('p','s',16,{N:1024,maxmem:1024}),{code:'ERR_CRYPTO_INVALID_SCRYPT_PARAMS'});
        assert.throws(()=>crypto.scrypt('p','s',1,{N:3},()=>{}),{name:'RangeError',code:'ERR_CRYPTO_INVALID_SCRYPT_PARAMS',message:'Invalid scrypt params'});assert.throws(()=>crypto.scryptSync('p','s',1,{N:2**16,r:1}),{message:/memory limit exceeded/});
        assert.throws(()=>crypto.scryptSync('p','s',1,{N:2,cost:2}),{code:'ERR_INCOMPATIBLE_OPTION_PAIR',message:'Option "N" cannot be used in combination with option "cost"'});assert.throws(()=>crypto.scryptSync('p','s',.5),{code:'ERR_OUT_OF_RANGE'});assert.throws(()=>crypto.scrypt('p','s',1,{}),{code:'ERR_INVALID_ARG_TYPE',message:/"callback"/});assert.throws(()=>crypto.scryptSync('p','s',1,{N:''}),{code:'ERR_INVALID_ARG_TYPE'});
        assert.deepStrictEqual(['sha256','sha512','md5','sha224','sha1'].map(name=>Buffer.from(crypto.hkdfSync(name,'key','salt','info',42)).toString('hex').slice(0,20)),['9ca0d662557439e3b833','24156e2c35525baaf3d0','edd053d0030729baf813','0ff75af37d8684eb5b7a','a0bc90fe7a3fef57087f']);
        const derived=await util.promisify(crypto.hkdf)('sha256',Buffer.alloc(0),'','',16);assert.ok(derived instanceof ArrayBuffer);assert.strictEqual(Buffer.from(derived).toString('hex'),'eb70f01dede9afafa449eee1b1286504');
        assert.throws(()=>crypto.hkdfSync('sha256','k','s','i',255*32+1),{code:'ERR_CRYPTO_INVALID_KEYLEN'});
        assert.strictEqual(crypto.hash('sha1','abc','base64'),'qZk+NkcGgWq6PiVxeFDCbJzQ2J0=');assert.throws(()=>crypto.hash(1,'a'),{code:'ERR_INVALID_ARG_TYPE'});assert.throws(()=>crypto.hash('sha1',{}),{code:'ERR_INVALID_ARG_TYPE'});assert.throws(()=>crypto.hash('sha1','a',1),{code:'ERR_INVALID_ARG_TYPE'});assert.throws(()=>crypto.hash('sha1','a','nope'),{code:'ERR_INVALID_ARG_VALUE'});
        assert.match(crypto.randomUUID({disableEntropyCache:true}),/^[0-9a-f]{8}-[0-9a-f]{4}-4/);assert.throws(()=>crypto.randomUUID(1),{code:'ERR_INVALID_ARG_TYPE'});assert.throws(()=>crypto.randomUUID({disableEntropyCache:''}),{code:'ERR_INVALID_ARG_TYPE'});
        assert.throws(()=>crypto.generateKeySync(1,{length:8}),{code:'ERR_INVALID_ARG_TYPE',message:/"type"/});assert.throws(()=>crypto.generateKeySync('aes',[]),{code:'ERR_INVALID_ARG_TYPE',message:/"options"/});assert.throws(()=>crypto.generateKeySync('hmac',{length:4}),{code:'ERR_OUT_OF_RANGE'});
        assert.throws(()=>crypto.generateKeySync('aes',{length:123}),{code:'ERR_INVALID_ARG_VALUE',message:"The property 'options.length' must be one of: 128, 192, 256. Received 123"});assert.throws(()=>crypto.generateKey('aes',{length:128}),{code:'ERR_INVALID_ARG_TYPE',message:/"callback"/});
        assert.strictEqual((await util.promisify(crypto.generateKey)('hmac',{length:123})).export().length,15);
        assert.throws(()=>crypto.hkdf(),{code:'ERR_INVALID_ARG_TYPE',message:/^The "digest" argument/});assert.throws(()=>crypto.hkdfSync('sha256','k',1),{code:'ERR_INVALID_ARG_TYPE',message:/^The "salt" argument/});
        assert.throws(()=>crypto.hkdfSync('unknown','k','',Buffer.alloc(1025),10),{code:'ERR_OUT_OF_RANGE'});assert.throws(()=>crypto.hkdfSync('sha256','k','','','8'),{code:'ERR_INVALID_ARG_TYPE'});assert.throws(()=>crypto.hkdf('sha256','k','','',8),{code:'ERR_INVALID_ARG_TYPE',message:/"callback"/});
        assert.strictEqual(Buffer.from(crypto.hkdfSync('sha256',new Uint8Array([107]).buffer,new SharedArrayBuffer(0),'',4)).toString('hex'),Buffer.from(crypto.hkdfSync('sha256','k','','',4)).toString('hex'));
        assert.deepStrictEqual([crypto.createHash('sha3-256').update('abc').digest('hex'),crypto.createHash('ripemd160').update('abc').digest('hex'),crypto.createHmac('sha3-512','key').update('abc').digest('hex').slice(0,32),crypto.pbkdf2Sync('p','s',3,40,'sha3-256').toString('hex'),Buffer.from(crypto.hkdfSync('ripemd160','k','s','i',30)).toString('hex'),crypto.createHash('RSA-SHA3-384').update('').digest('hex').slice(0,16),crypto.createHash('rmd160').update('').digest('hex')],['3a985da74fe225b2045c172d6bd390bd855f086e3e9d525b46bfe24511431532','8eb208f7e05d987a9b044a8e98c6b087f15a0bfc','085e4e83503f40b82fef38438bc4905a','4f24af1949a4edb7253a1913084c2688ec45787f06afb2ed9ba5d87d246dc73940ff54150e7eaab4','e813e2b52c7a890d17de6b58ef90f60d19d7f232d177f591e0be2e6bf2e2','0c63a75b845e4f7d','9c1185a5c5e9fc54612808977ee8f548b2258d31']);
        const {subtle}=crypto,der=Buffer.from(rsaDer,'base64'),rs256={name:'RSASSA-PKCS1-v1_5',hash:'SHA-256'},ps384={name:'RSA-PSS',hash:'SHA-384'};
        const rsaKey=await subtle.importKey('pkcs8',der,rs256,true,['sign']),rsaJwk=await subtle.exportKey('jwk',rsaKey);
        assert.deepStrictEqual(rsaKey.algorithm,{name:'RSASSA-PKCS1-v1_5',modulusLength:2048,publicExponent:new Uint8Array([1,0,1]),hash:{name:'SHA-256'}});
        assert.strictEqual(hash(JSON.stringify([rsaJwk.alg,rsaJwk.n,rsaJwk.e,rsaJwk.d,rsaJwk.p,rsaJwk.q,rsaJwk.dp,rsaJwk.dq,rsaJwk.qi])),'b10e36ce831fbd418bea2dfb3edbc7d8724661b8b495e8cbc236c05bed14ef93');
        assert.ok(Buffer.from(await subtle.exportKey('pkcs8',rsaKey)).equals(der));
        const rsaSigned=Buffer.from(await subtle.sign('RSASSA-PKCS1-v1_5',await subtle.importKey('jwk',rsaJwk,rs256,false,['sign']),msg));
        assert.strictEqual(rsaSigned.toString('hex').slice(0,64),'6e6d4069d6ca270c300d20ff6e3e3a063ff09f762d53298eb08555b790443fe9');
        const rsaVerifier=await subtle.importKey('jwk',{kty:'RSA',n:rsaJwk.n,e:rsaJwk.e},rs256,true,['verify']),rsaSpki=await subtle.exportKey('spki',rsaVerifier);
        assert.strictEqual(hash(Buffer.from(rsaSpki)),'1dd714d2993e56cce33ceb3a100bac5b0e6238f3418d19c0a23d3ff5629ba6fe');
        const rsaClone=structuredClone(rsaVerifier);assert.ok(rsaClone.algorithm.publicExponent instanceof Uint8Array&&await subtle.verify(rs256,rsaClone,rsaSigned,msg)&&!await subtle.verify(rs256,rsaClone,rsaSigned,der));
        const psVerifier=await subtle.importKey('spki',rsaSpki,ps384,false,['verify']),psSigner=await subtle.importKey('pkcs8',der,ps384,false,['sign']);
        assert.ok(await subtle.verify({name:'RSA-PSS',saltLength:48},psVerifier,Buffer.from(pss,'base64'),msg));
        assert.ok(crypto.verify('sha384',msg,{key:rsaPublic,padding},Buffer.from(await subtle.sign({name:'RSA-PSS',saltLength:48},psSigner,msg))));
        assert.ok(await subtle.verify({name:'RSA-PSS',saltLength:32},psVerifier,await subtle.sign({name:'RSA-PSS',saltLength:32},psSigner,msg),msg));
        await assert.rejects(subtle.exportKey('raw',rsaVerifier),{name:'NotSupportedError'});
        await assert.rejects(subtle.importKey('jwk',{...rsaJwk,alg:'RS512'},rs256,true,['sign']),{name:'DataError'});
        await assert.rejects(subtle.importKey('spki',rsaSpki,{name:'ECDSA',namedCurve:'P-256'},true,['verify']),{name:'DataError'});
        await assert.rejects(subtle.importKey('pkcs8',der.subarray(0,100),rs256,true,['sign']),{name:'DataError'});
        const p256={name:'ECDSA',namedCurve:'P-256'},p384={name:'ECDSA',namedCurve:'P-384'},es256={name:'ECDSA',hash:'SHA-256'},es384={name:'ECDSA',hash:'SHA-384'};
        const ecPkcs8=ec.export({type:'pkcs8',format:'der'}),ecSpki=crypto.createPublicKey(ec).export({type:'spki',format:'der'});
        const ecSigner=await subtle.importKey('pkcs8',ecPkcs8,p256,true,['sign']),ecVerifier=await subtle.importKey('spki',ecSpki,p256,true,['verify']);
        assert.ok(Buffer.from(await subtle.exportKey('pkcs8',ecSigner)).equals(ecPkcs8)&&Buffer.from(await subtle.exportKey('spki',ecVerifier)).equals(ecSpki));
        assert.ok(crypto.KeyObject.from(ecSigner).export({type:'pkcs8',format:'der'}).equals(ecPkcs8)&&crypto.KeyObject.from(psVerifier).export({type:'spki',format:'der'}).equals(Buffer.from(rsaSpki)));
        assert.strictEqual((await subtle.exportKey('jwk',ecSigner)).d,'gb6zknVzfr-AlLwHdPhZmCyb-ZU_D2HQiZuDKP_UanM');
        const ecRaw=Buffer.from(await subtle.exportKey('raw',ecVerifier)),compressed=await subtle.importKey('raw',Buffer.concat([Buffer.of(2|ecRaw[64]&1),ecRaw.subarray(1,33)]),p256,true,['verify','verify']);
        assert.ok(Object.prototype.toString.call(compressed)==='[object CryptoKey]'&&compressed.usages.length===1&&compressed.algorithm===compressed.algorithm&&!Object.keys(compressed).length);
        assert.ok(Buffer.from(await subtle.exportKey('raw',compressed)).equals(ecRaw));
        await assert.rejects(subtle.importKey('jwk',{...await subtle.exportKey('jwk',ecSigner),d:'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8'},p256,true,['sign']),{name:'DataError'});
        await assert.rejects(subtle.importKey('jwk',{...await subtle.exportKey('jwk',ecSigner),use:'enc'},p256,true,['sign']),{name:'DataError'});
        await assert.rejects(subtle.importKey('spki',Buffer.concat([ecSpki,Buffer.of(0)]),p256,true,['verify']),{name:'DataError'});
        await assert.rejects(subtle.importKey('raw',ecRaw,{},true,['verify']),TypeError);
        const detached=new Uint8Array(8);assert.strictEqual(Buffer.from(await subtle.digest({get name(){detached.buffer.transfer();return 'SHA-1';}},detached)).toString('hex'),'da39a3ee5e6b4b0d3255bfef95601890afd80709');
        assert.ok(await subtle.verify(es256,ecVerifier,Buffer.from('SHfQsOpqTWQGOP8Gnb4B1IO2JCUtO9LD4ihJBVU1Hw2yr0aVAdlypRqzwcIMAD8P4nUK93HOL8rnVTd88w+fhg==','base64'),msg));
        assert.ok(await subtle.verify(es256,ecVerifier,await subtle.sign(es256,ecSigner,msg),msg));
        const ec384Verifier=await subtle.importKey('spki',Buffer.from('MHYwEAYHKoZIzj0CAQYFK4EEACIDYgAEP4QpBhgXPCqQ7KwHF1FjxfyYA6jv1hLblGFaWUNAUJ86yK406km1SEF5u+S6WNl3RFUFqnRIHkRaxAQHbNcjeaEv5Sq8il8AlTBEg/V34Dx29uF4hRGayECMzbe4WAuC','base64'),p384,true,['verify']);
        assert.ok(await subtle.verify(es384,ec384Verifier,Buffer.from('/ahA+cT91coLw4XP2+enl6Dg0j9vBDtjytq/LUBDW/c1n5V68sg0eFJn9rCDl6yWMYY5mezGG1fjJgxz6JPibnFte0Cj0u5aw02YgMjuZuV14dQo5cjvceHXzqeFaSrx','base64'),msg));
        const pair384=await subtle.generateKey(p384,true,['sign','verify']),signed384=Buffer.from(await subtle.sign(es384,pair384.privateKey,msg));
        assert.ok(crypto.verify('sha384',msg,{key:Buffer.from(await subtle.exportKey('spki',pair384.publicKey)),format:'der',type:'spki',dsaEncoding:'ieee-p1363'},signed384));
        assert.strictEqual(crypto.createPrivateKey({key:Buffer.from(await subtle.exportKey('pkcs8',pair384.privateKey)),format:'der',type:'pkcs8'}).asymmetricKeyDetails.namedCurve,'secp384r1');
        const jwk384=await subtle.exportKey('jwk',pair384.privateKey);assert.ok(jwk384.crv==='P-384'&&await subtle.verify(es384,pair384.publicKey,await subtle.sign(es384,await subtle.importKey('jwk',jwk384,p384,false,['sign']),msg),msg));
        assert.ok(await subtle.verify(es256,pair384.publicKey,await subtle.sign(es256,pair384.privateKey,msg),msg));
        await assert.rejects(subtle.importKey('spki',ecSpki,p384,true,['verify']),{name:'DataError'});
        await assert.rejects(subtle.exportKey('raw',pair384.privateKey),{name:'InvalidAccessError'});
        const chachaKey=Buffer.from('808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f','hex'),nonce=Buffer.from('070000004041424344454647','hex'),aad=Buffer.from('50515253c0c1c2c3c4c5c6c7','hex');
        const poem="Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.",chacha=crypto.createCipheriv('chacha20-poly1305',chachaKey,nonce,{authTagLength:16}).setAAD(aad);
        const chachaSealed=Buffer.concat([chacha.update(poem.slice(0,10)),chacha.update(poem.slice(10)),chacha.final()]);
        assert.deepStrictEqual([hash(chachaSealed),chacha.getAuthTag().toString('hex')],['eaf0adc045b86e7b8107ed2d6a8c2466cfb1c1f1a943dd5d37c578ee75a06829','1ae10b594f09e26a7e902ecbd0600691']);
        const opened=crypto.createDecipheriv('chacha20-poly1305',chachaKey,nonce).setAAD(aad).setAuthTag(chacha.getAuthTag());assert.strictEqual(Buffer.concat([opened.update(chachaSealed),opened.final()]).toString(),poem);
        const forged=crypto.createDecipheriv('chacha20-poly1305',chachaKey,nonce).setAuthTag(chacha.getAuthTag());forged.update(chachaSealed);assert.throws(()=>forged.final(),/unable to authenticate/);
        assert.throws(()=>crypto.createCipheriv('chacha20-poly1305',chachaKey.subarray(16),nonce),{code:'ERR_CRYPTO_INVALID_KEYLEN'});
        assert.ok(crypto.getCiphers().includes('chacha20-poly1305')&&crypto.getFips()===0);
    "#,
  );
}

#[test]
fn node_crypto_ecdh_x25519_p521_and_rsa_pss_keys_match_node() {
  run(
    r#"
        const {assert,crypto}=__omapp,msg=Buffer.from('hello h2o');
        const a=crypto.createECDH('prime256v1').setPrivateKey('c9afa9d845ba75166b5c215767b1d6934e50c3db36e89b127b8a622b120f6721','hex'),b=crypto.createECDH('prime256v1');b.setPrivateKey(Buffer.from('0f56db78ca460b055c500064824bed999a25aaf48ebb519ac201537b85479813','hex'));
        assert.deepStrictEqual([b.getPublicKey('base64','compressed'),a.getPublicKey('hex','hybrid')],['A+Jm3f3BJmjbMNTKPo93SUMsQWBE8tK4wQvz1AEq7/qK','0760fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb67903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299']);
        assert.strictEqual(a.computeSecret(b.getPublicKey(null,'compressed')).toString('hex'),'90223373f75e989ab8965d8cc88f01ceb4c622875861771da7bf1a0faccae374');
        assert.strictEqual(b.computeSecret(a.getPublicKey('hex','hybrid'),'hex','hex'),'90223373f75e989ab8965d8cc88f01ceb4c622875861771da7bf1a0faccae374');
        assert.strictEqual(crypto.ECDH.convertKey('A+Jm3f3BJmjbMNTKPo93SUMsQWBE8tK4wQvz1AEq7/qK','prime256v1','base64','base64','compressed'),'A+Jm3f3BJmjbMNTKPo93SUMsQWBE8tK4wQvz1AEq7/qK');
        assert.throws(()=>crypto.ECDH.convertKey('f'.repeat(128),'secp521r1','hex','hex','compressed'),{code:'ERR_CRYPTO_OPERATION_FAILED',message:'Failed to convert Buffer to EC_POINT'});
        assert.throws(()=>a.computeSecret(Buffer.alloc(65)),{code:'ERR_CRYPTO_ECDH_INVALID_PUBLIC_KEY'});assert.throws(()=>crypto.createECDH('prime256v1').getPublicKey(),{code:'ERR_CRYPTO_OPERATION_FAILED'});
        const compressedSpki=Buffer.concat([Buffer.from('3039301306072a8648ce3d020106082a8648ce3d030107032200','hex'),b.getPublicKey(null,'compressed')]);
        assert.ok(crypto.createPublicKey({key:compressedSpki,format:'der',type:'spki'}).export({type:'spki',format:'der'}).subarray(-65).equals(b.getPublicKey()));
        const e=crypto.createECDH('secp521r1');e.setPrivateKey('2df6bbeada0ec42edba0f49dbd86d1a959f423693cd2fe4c79a57936559f7cd27d9acc040bc00b56c1b997d2123922f7764753877387fb8842fcb0fca387b55a3c','hex');
        assert.deepStrictEqual([e.getPrivateKey('hex'),e.computeSecret('BADUmk7YA4VUj9Yz2yqmgYTnrqGSwa360SWKmCjsvailzlMuWFZTBS7ODvMIvlsZ54ihDAt/YgKiRWCGkn5jj21kWQGhnkn5BYMWxURR3Fek8D77vw1Hgt/DHa0OkpB2LKx4DuboQ8fMdxncYChAN8UDvCAdySzcNRuZSeGkRqlnZBFVwA==','base64','hex')],['2df6bbeada0ec42edba0f49dbd86d1a959f423693cd2fe4c79a57936559f7cd27d9acc040bc00b56c1b997d2123922f7764753877387fb8842fcb0fca387b55a3c','002eccf6de4e15cd9ef67ee33d9a3ccc0dd40da466315d431f881c26a053fc90d12d2866e7f6f9ab9a82bddfaca656e000c8cb58554adc975ea16ae328e68c78cb98']);
        const x=crypto.createPrivateKey({key:Buffer.from('MC4CAQAwBQYDK2VuBCIEIBAvnA7iq5YivQNftvNRduIJ9aBmJ1WI+iT5TnuPSnFF','base64'),format:'der',type:'pkcs8'}),y=crypto.createPublicKey({key:Buffer.from('MCowBQYDK2VuAyEAgFrS2gbEU6QUTIlSWSXftfxHGdgfd9K9W21SGMUSWAs=','base64'),format:'der',type:'spki'});
        assert.deepStrictEqual([x.asymmetricKeyType,crypto.diffieHellman({privateKey:x,publicKey:y}).toString('hex'),y.export({format:'jwk'})],['x25519','f915644d915aed8d1ef5efded9cbdcb23c4c1a9ae6b8bfce7505223f0a134e73',{kty:'OKP',crv:'X25519',x:'gFrS2gbEU6QUTIlSWSXftfxHGdgfd9K9W21SGMUSWAs'}]);
        const pair=crypto.generateKeyPairSync('x25519');assert.ok(crypto.diffieHellman({privateKey:pair.privateKey,publicKey:crypto.createPublicKey(x)}).equals(crypto.diffieHellman({privateKey:x,publicKey:pair.publicKey})));
        assert.throws(()=>crypto.diffieHellman({privateKey:x,publicKey:crypto.generateKeyPairSync('ec',{namedCurve:'P-256'}).publicKey}),{code:'ERR_CRYPTO_INCOMPATIBLE_KEY'});
        const ec521=crypto.createPrivateKey('-----BEGIN EC PRIVATE KEY-----\nMIHcAgEBBEIBb3uEQ5Kc4btvBaKwiewlwCVuc+z3esZCoyk5hJ36PX/WvTjAMfsI\n7USYzvaA+XTWENHxWTpP61YFTUop/QnQtOOgBwYFK4EEACOhgYkDgYYABAGppbBS\ndR2+0OaZRgUatp7O5AVDKMynnbnmY4T+LrZcnJu2/k0ruVrwASkRuHyDmatSW/mQ\nJ0JHpM3J2h6pGdRRxwC554g0U9Sj3laBjZSY2lh1Ul/SIIq2Jv7EF69XhOObZRb/\nck4zuTmKsg5c7ZuPuc6prt29urHd1aXKk8mNG8dVbg==\n-----END EC PRIVATE KEY-----\n');
        assert.ok(ec521.asymmetricKeyDetails.namedCurve==='secp521r1'&&crypto.verify('sha512',msg,crypto.createPublicKey(ec521),Buffer.from('MIGHAkFHes6diIN8gZrYJM8HFk+4q61OhqCog7eVnMRi/s+6HdMvmPHQ2U2HDqP6JPqS1xAQbUY7FZpKP0VZ6MnjcB3yKQJCAXhS5ed/mxpxMrC7X5GP63HUL0hZjPgVzg02pkQd/wJtyIdUB8h/JxUyj+Yw2Piuvxb7htj5JhG08sat/qpB8IKC','base64')));
        assert.ok(crypto.verify('sha256',msg,ec521,crypto.sign('sha256',msg,ec521)));
        const pss=crypto.createPrivateKey({key:Buffer.from('MIICqgIBADBBBgkqhkiG9w0BAQowNKAPMA0GCWCGSAFlAwQCAQUAoRwwGgYJKoZIhvcNAQEIMA0GCWCGSAFlAwQCAQUAogMCARAEggJgMIICXAIBAAKBgQChJ0k14eS+6aZHCx7XGRPJefFaB+XE8jMfmUtfp0AbFIm8s392jRemnXshPASVNa5/s6r645En40NOQiTnIiUGDHEXj3U/ufdnDXVYAdENPJUXTA7CuCjlG2OZA6iwyEJNSsL6eYcAHz9alaVHLZb+gX9JEkQ820QgC0xM8yptkQIDAQABAoGBAIM/++Bmmmbi5Qn3hKarRfJR3r/0rq44lGqn7zt4fD2R/JwzlRx4zUpl+GKY/yKHFhfrvNWZgh96eNbECEo3BO8dAlYi1UZkFFx3sl3xvFETAxHn+LjoVpB6k2fvyk+FisMSfYmRVYzNhivMS9rgiBWYVpi5ENAgVecwDaW3gNIBAkEA1HugKGcesWqw6oAjDojnVXnDdtpXL145p6wzmaWYPcitjV2ACRn7CGm90Yd9HgxpYRr+Jdt2M2wC6HLgqgF3nwJBAMIoe4WK3J1LU9pyCJNi1vEjvsDlEXApPwPQGAvX0Y70DrePtBNE+KSOblPPoo7Cft7Ma//a60EjlqlZUY5YzM8CQHD20KzqNd0o1am2Oe0OR76fn5Veex+Jvqkv2bcD3K5sNCiF3v33vAg6/1mX6KLDAntHuHoz9OFduSYPfPWlFg0CQFghcBAp/AIaEzHw2RutnctPYmLEl6nFzyi36HJXwHOXLKb9v8uPXx2y2TmJ4kvS1SvktpEomeizcsvkEzT98dkCQF1nAz6zeSQFTnLC7ceNxkeBDuG9pTlyan0Ipdbpco6jQSw1wvQXpdc4MaKy8flWqpsWgU3+dxyzpWMZEASSP3Q=','base64'),format:'der',type:'pkcs8'}),pssSpki='MIHTMEEGCSqGSIb3DQEBCjA0oA8wDQYJYIZIAWUDBAIBBQChHDAaBgkqhkiG9w0BAQgwDQYJYIZIAWUDBAIBBQCiAwIBEAOBjQAwgYkCgYEAoSdJNeHkvummRwse1xkTyXnxWgflxPIzH5lLX6dAGxSJvLN/do0Xpp17ITwElTWuf7Oq+uORJ+NDTkIk5yIlBgxxF491P7n3Zw11WAHRDTyVF0wOwrgo5RtjmQOosMhCTUrC+nmHAB8/WpWlRy2W/oF/SRJEPNtEIAtMTPMqbZECAwEAAQ==';
        assert.deepStrictEqual([pss.asymmetricKeyType,pss.asymmetricKeyDetails,crypto.createPublicKey(pss).export({type:'spki',format:'der'}).toString('base64')],['rsa-pss',{modulusLength:1024,publicExponent:65537n,hashAlgorithm:'sha256',mgf1HashAlgorithm:'sha256',saltLength:16},pssSpki]);
        assert.ok(crypto.verify('sha256',msg,{key:pssSpki,format:'der',type:'spki',encoding:'base64'},Buffer.from('RfLBnSuez0fBPR75BZBQAlJO2oZ3i0A8K+iuDPuZj2kUGWun++RKNnCmOnKoBWiyPaQ07YADsdFmT+YbRInNBtv8LW/3zZ7EI6S5vgqspiHBIKqPlCt//kG6tDyb99MSp71YFfGt+ojDlalaCfL3kBUKfuYzPTbW0J7HWjau3zk=','base64')));
        assert.ok(crypto.verify('sha256',msg,{key:pss,padding:6,saltLength:16},crypto.sign('sha256',msg,pss)));
        assert.throws(()=>crypto.sign('sha512',msg,pss),{code:'ERR_OSSL_DIGEST_NOT_ALLOWED'});
        const negativeSalt=Buffer.from(pssSpki,'base64');negativeSalt[negativeSalt.indexOf(Buffer.from('a203020110','hex'))+4]=0xf0;
        assert.deepStrictEqual(crypto.createPublicKey({key:negativeSalt,format:'der',type:'spki'}).asymmetricKeyDetails,{modulusLength:1024,publicExponent:65537n});
        const generated=crypto.generateKeyPairSync('rsa-pss',{modulusLength:1024,hashAlgorithm:'sha384'});
        assert.deepStrictEqual(generated.publicKey.asymmetricKeyDetails,{modulusLength:1024,publicExponent:65537n,hashAlgorithm:'sha384',mgf1HashAlgorithm:'sha384',saltLength:48});
        assert.ok(crypto.verify('sha384',msg,generated.publicKey,crypto.sign('sha384',msg,generated.privateKey)));
    "#,
  );
}

#[test]
fn data_urls_load_binary_wasm_without_a_server() {
  run(
    r#"
        const raw=await fetch('data:application/octet-stream,%00%FF%23#ignored');
        if(new Uint8Array(await raw.arrayBuffer()).join(',')!=='0,255,35')throw Error('data bytes');
        for(const [url,text] of [['data:,abc#','abc'],['data:,abc#x','abc'],['data:;base64,YWJj#','abc'],['data:,a%23b#c','a#b'],['data:,#','']])if(await(await fetch(url)).text()!==text)throw Error(url);
        const blob=URL.createObjectURL(new Blob(['b'])),urls=[(await fetch('data:,abc#x')).url,(await fetch('data:,abc')).url,(await fetch(blob+'#f')).url];
        if(urls.join()!==['data:,abc','data:,abc',blob].join())throw Error('response urls '+urls);
        const result=await WebAssembly.instantiateStreaming(fetch('data:application/wasm;base64,AGFzbQEAAAA='));
        if(!(result.instance instanceof WebAssembly.Instance))throw Error('Wasm data URL');
    "#,
  );
}

#[test]
fn node_ticks_timers_and_immediates_run_in_node_order() {
  run(
    r#"
        const {assert,timers}=__omapp;
        const order=[];
        await new Promise(resolve=>setTimeout(()=>{
            Promise.resolve().then(()=>order.push('promise'));process.nextTick(()=>order.push('tick'));queueMicrotask(()=>order.push('micro'));
            setTimeout(()=>{order.push('B');resolve();},1);setImmediate(()=>order.push('immediate'));order.push('A');
        },1));
        assert.deepStrictEqual(order,['A','tick','promise','micro','immediate','B']);
        const seen=[];
        setTimeout(()=>{seen.push('A');Promise.resolve().then(()=>seen.push('A-micro'));process.nextTick(()=>seen.push('A-tick'));},2);
        setTimeout(()=>seen.push('B'),2);
        await new Promise(resolve=>setTimeout(resolve,20));
        assert.deepStrictEqual(seen,['A','A-tick','A-micro','B']);
        const nested=[];
        process.nextTick(()=>{nested.push('t1');Promise.resolve().then(()=>nested.push('p-in-t1'));process.nextTick(()=>nested.push('t2'));});
        Promise.resolve().then(()=>{nested.push('p1');process.nextTick(()=>nested.push('t-in-p1'));});
        await new Promise(resolve=>setTimeout(resolve,5));
        assert.deepStrictEqual(nested,['p1','t1','t-in-p1','t2','p-in-t1']);
        const immediate=setImmediate(()=>{});
        assert.strictEqual(immediate.constructor.name,'Immediate');assert.strictEqual(immediate.hasRef(),true);clearImmediate(immediate);
        assert.strictEqual(typeof setTimeout(()=>{},1)[Symbol.dispose],'function');
        assert.throws(()=>process.nextTick(1),{code:'ERR_INVALID_ARG_TYPE'});
        const controller=new AbortController(),waiting=timers.promises.setTimeout(1000,'x',{signal:controller.signal});controller.abort();
        await assert.rejects(waiting,{name:'AbortError',code:'ABORT_ERR'});
        assert.strictEqual(await timers.promises.setImmediate('v'),'v');
    "#,
  );
}

#[test]
fn node_process_env_constants_and_worker_exit() {
  run(
    r#"
        const {assert,module,util,worker_threads}=__omapp;
        process.env.OMAPP_COERCE=42;assert.strictEqual(process.env.OMAPP_COERCE,'42');
        process.env.OMAPP_COERCE=undefined;assert.strictEqual(process.env.OMAPP_COERCE,'undefined');
        delete process.env.OMAPP_COERCE;assert.ok(!('OMAPP_COERCE' in process.env));
        assert.throws(()=>Object.defineProperty(process.env,'OMAPP_GETTER',{get(){}}),{code:'ERR_INVALID_OBJECT_DEFINE_PROPERTY'});
        const require=module.createRequire();
        assert.strictEqual(typeof require('constants').O_RDONLY,'number');
        const prepare=Error.prepareStackTrace,holder={};Error.prepareStackTrace=(_,stack)=>stack;(function named(){Error.captureStackTrace(holder);})();Error.prepareStackTrace=prepare;
        assert.ok(holder.stack[0].getFunctionName()==='named'&&typeof holder.stack[0].getFileName()==='string'&&holder.stack[0].getLineNumber()>0&&holder.stack[0].isNative()===false);
        const worker=new worker_threads.Worker(`const{parentPort}=require('node:worker_threads');process.on('exit',code=>parentPort.postMessage('exit '+code));process.exit(7);parentPort.postMessage('after');`,{eval:true});
        const messages=[];worker.on('message',message=>messages.push(message));
        assert.strictEqual(await new Promise(resolve=>worker.on('exit',resolve)),7);
        assert.deepStrictEqual(messages,['exit 7']);
        const closing=new worker_threads.Worker(`require('node:worker_threads').parentPort.close();`,{eval:true});
        assert.strictEqual(await new Promise(resolve=>closing.on('exit',resolve)),0);
        const pageGlobals=`['self','location','history','navigation','indexedDB','IDBFactory','addEventListener','dispatchEvent','onerror','scheduler'].filter(name=>name in globalThis).join()+' '+Object.keys(globalThis).filter(name=>name!=='result').sort().join()`;
        const scoped=new worker_threads.Worker(`require('node:worker_threads').parentPort.postMessage(${pageGlobals})`,{eval:true});
        const nodeGlobals=' atob,btoa,clearImmediate,clearInterval,clearTimeout,crypto,fetch,global,navigator,performance,queueMicrotask,sessionStorage,setImmediate,setInterval,setTimeout,structuredClone';
        assert.deepStrictEqual([eval(pageGlobals),await new Promise(resolve=>scoped.once('message',resolve))],[nodeGlobals,nodeGlobals]);
    "#,
  );
}

#[test]
fn node_errors_have_v8_stacks() {
  run(
    r#"
        const { assert, util, worker_threads } = __omapp;
        class Thing { constructor() { this.error = new TypeError('bad'); } }
        const stack = (function named() { return new Thing().error.stack; })().split('\n');
        assert.strictEqual(stack[0], 'TypeError: bad');
        assert.match(stack[1], /^    at new Thing \(.+:\d+:\d+\)$/);
        assert.match(stack[2], /^    at named \(.+:\d+:\d+\)$/);
        assert.ok(stack.slice(1).every(line => line.startsWith('    at ')));
        assert.strictEqual(new Error().stack.split('\n')[0], 'Error');
        const holder = { name: 'Custom', message: 'text' };
        (function capture() { Error.captureStackTrace(holder); })();
        assert.match(holder.stack, /^Custom: text\n    at capture \(/);
        const seen = [];
        Error.prepareStackTrace = (error, sites) => { seen.push(error.stack); return `${error.message}|${sites[0].getFunctionName()}|${sites[0].isConstructor()}|${typeof sites[0].getLineNumber()}`; };
        const prepared = (function outer() { return new Error('m'); })();
        assert.deepStrictEqual(seen, []);
        assert.strictEqual(prepared.stack, 'm|outer|false|number');
        assert.deepStrictEqual(seen, [undefined]);
        Error.prepareStackTrace = () => { throw new Error('inside'); };
        assert.throws(() => new Error('n').stack, /inside/);
        Error.prepareStackTrace = undefined;
        assert.strictEqual(util.getCallSites(1)[0].functionName, '');
        const worker = new worker_threads.Worker(`require('node:worker_threads').parentPort.postMessage(new Error('w').stack)`, { eval: true });
        assert.match(await new Promise(resolve => worker.once('message', resolve)), /^Error: w\n    at /);
    "#,
  );
}

#[test]
fn node_perf_hooks_and_worker_thread_helpers() {
  run(
    r#"
        const {assert,perf_hooks:{performance,PerformanceObserver,createHistogram,monitorEventLoopDelay},worker_threads}=__omapp;
        const observed=new Promise(resolve=>new PerformanceObserver((list,observer)=>{observer.disconnect();resolve(list.getEntries().map(entry=>entry.entryType+':'+entry.name));}).observe({entryTypes:['mark','measure']}));
        performance.mark('a');performance.mark('b',{detail:1});const measure=performance.measure('ab','a','b');
        assert.ok(measure.entryType==='measure'&&measure.duration>=0);
        assert.deepStrictEqual(performance.getEntriesByType('mark').map(entry=>entry.name),['a','b']);
        assert.strictEqual(performance.getEntriesByName('b')[0].detail,1);
        assert.deepStrictEqual(await observed,['mark:a','mark:b','measure:ab']);
        performance.clearMarks();assert.strictEqual(performance.getEntriesByType('mark').length,0);
        assert.throws(()=>performance.measure('x','missing'),{name:'SyntaxError'});
        const histogram=createHistogram();for(let i=1;i<=100;i++)histogram.record(i);
        assert.deepStrictEqual([histogram.count,histogram.min,histogram.max,histogram.mean,histogram.percentile(50),histogram.percentile(99)],[100,1,100,50.5,50,99]);
        assert.deepStrictEqual([...histogram.percentiles.keys()],[0,50,75,87.5,93.75,96.875,98.4375,99.21875,100]);
        assert.throws(()=>histogram.record(0),{code:'ERR_OUT_OF_RANGE'});
        const delay=monitorEventLoopDelay({resolution:1});delay.enable();await new Promise(resolve=>setTimeout(resolve,20));delay.disable();assert.ok(delay.count>0&&delay.max>0);
        const {port1,port2}=new worker_threads.MessageChannel();port1.postMessage({x:1});
        assert.deepStrictEqual(worker_threads.receiveMessageOnPort(port2),{message:{x:1}});assert.strictEqual(worker_threads.receiveMessageOnPort(port2),undefined);
        const a=new worker_threads.BroadcastChannel('omapp'),b=new worker_threads.BroadcastChannel('omapp');
        assert.strictEqual(await new Promise(resolve=>{b.onmessage=event=>resolve(event.data);a.postMessage('hi');}),'hi');a.close();b.close();
        const main=new worker_threads.BroadcastChannel('cross');
        const worker=new worker_threads.Worker(`const{BroadcastChannel,parentPort}=require('node:worker_threads');const channel=new BroadcastChannel('cross');channel.onmessage=event=>{channel.postMessage({pong:event.data});channel.close();};parentPort.postMessage('ready');`,{eval:true});
        const exited=new Promise(resolve=>worker.on('exit',resolve));await new Promise(resolve=>worker.once('message',resolve));
        const reply=new Promise(resolve=>{main.onmessage=event=>resolve(event.data);});main.postMessage(new Uint8Array([7]));
        assert.deepStrictEqual(await reply,{pong:new Uint8Array([7])});main.close();
        assert.strictEqual(await exited,0);
        const flood=new worker_threads.BroadcastChannel('flood');
        const busy=new worker_threads.Worker(`const{BroadcastChannel,parentPort}=require('node:worker_threads');const channel=new BroadcastChannel('flood');let count=0;channel.onmessage=event=>{count++;if(event.data==='last'){parentPort.postMessage(count);channel.close();}};parentPort.postMessage('ready');const end=Date.now()+300;while(Date.now()<end);`,{eval:true});
        await new Promise(resolve=>busy.once('message',resolve));
        for(let n=0;n<5000;n++)flood.postMessage('x');
        await new Promise(resolve=>setTimeout(resolve,500));
        const counted=new Promise(resolve=>busy.once('message',resolve));flood.postMessage('last');
        const received=await counted;assert.ok(received>=4097&&received<=5001,'a reader that fell behind still gets later messages: '+received);flood.close();
        assert.strictEqual(typeof worker_threads.SHARE_ENV,'symbol');
    "#,
  );
}

#[test]
fn structured_clone_follows_chrome() {
  run(&format!(
    r#"{CLONE_CASES}
        const {{assert,worker_threads:{{Worker}}}}=__omapp;
        assert.strictEqual(cloneCheck(structuredClone(cloneCases())),cloneExpected);
        const row = {{['__proto__']: -0, count: 5n}}, rows = [row,,undefined,row];
        row.parent = rows;
        const copy = structuredClone(rows);
        assert.ok(copy !== rows && copy[0] !== row && copy[0] === copy[3] && copy[0].parent === copy);
        assert.ok(!(1 in copy) && 2 in copy && copy[2] === undefined && copy[0].count === 5n);
        assert.ok(Object.is(copy[0].__proto__, -0) && Object.getPrototypeOf(copy[0]) === Object.prototype);
        const echo=new Worker(`require('node:worker_threads').parentPort.on('message',m=>require('node:worker_threads').parentPort.postMessage(m));`,{{eval:true}});
        let reads = 0;
        const mixed = {{ get rows() {{ return [{{ id: ++reads }}]; }}, date: new Date(5) }};
        const local = structuredClone(mixed);
        assert.ok(reads === 1 && local.rows[0].id === 1 && local.date.getTime() === 5);
        const remote = await new Promise(resolve => {{ echo.once('message', resolve); echo.postMessage(mixed); }});
        assert.ok(reads === 2 && remote.rows[0].id === 2 && remote.date.getTime() === 5);
        const prefix = {{ n: 1 }}, late = [prefix, null, {{ n: 2 }}];
        Object.defineProperty(late, 1, {{ get() {{ prefix.n = 3; late[2].n = 4; return ++reads; }} }});
        const ordered = await new Promise(resolve => {{ echo.once('message', resolve); echo.postMessage(late); }});
        assert.ok(reads === 3 && ordered[0].n === 1 && ordered[1] === 3 && ordered[2].n === 4);
        const data = {{ text: '\ud800\n"\u96ea', n: Number.MIN_VALUE, values: [null, false, 1.5] }};
        Object.defineProperty(data, 'toJSON', {{ value() {{ throw Error('unexpected toJSON'); }} }});
        const plain = structuredClone(data);
        assert.ok(plain.text === data.text && plain.n === data.n && plain.values !== data.values && plain.values[2] === 1.5);
        const shared = {{ x: 1 }}, aliases = structuredClone([shared, shared]);
        assert.ok(aliases[0] !== shared && aliases[0] === aliases[1]);
        assert.ok(!('__omappGraph' in globalThis) && !('__omappReadGraph' in globalThis));
        const many = Array(5000).fill(shared);
        const repeated = await new Promise(resolve => {{ echo.once('message', resolve); echo.postMessage(many); }});
        assert.ok(repeated[0] !== shared && repeated.every(item => item === repeated[0] && item.x === 1));
        const set = new Set([1n, new Date(5)]);
        set.add(set);
        const cloned = structuredClone(set);
        assert.ok(cloned.has(cloned) && cloned.has(1n) && [...cloned][1].getTime() === 5);
        const date = new Date(8), lateGetter = {{ get n() {{ return ++reads; }} }};
        const graph = new Map([[lateGetter, lateGetter], [date, date]]);
        const returned = await new Promise(resolve => {{ echo.once('message', resolve); echo.postMessage(graph); }});
        const [key, when] = returned.keys();
        assert.ok(reads === 4 && key.n === 4 && returned.get(key) === key && returned.get(when) === when);
        const dates = structuredClone(new Map([[date, date]]));
        assert.strictEqual([...dates.keys()][0], dates.values().next().value);
        const numbers = structuredClone([0, -0, NaN, Infinity, -Infinity, , undefined]);
        assert.ok(Object.is(numbers[1], -0) && Number.isNaN(numbers[2]) && numbers[3] === Infinity &&
          numbers[4] === -Infinity && !(5 in numbers) && 6 in numbers && numbers[6] === undefined);
        const dropped=()=>{{throw Error('removed once listener ran')}};echo.once('message',dropped);echo.off('message',dropped);assert.strictEqual(echo.listenerCount('message'),0);
        const back=await new Promise(resolve=>{{echo.once('message',resolve);echo.postMessage(cloneCases());}});
        const {{port1,port2}}=new MessageChannel(),moved=new ArrayBuffer(4);port2.close();
        assert.throws(()=>port1.postMessage(1,[port1]),{{name:'DataCloneError'}});assert.throws(()=>port1.postMessage(()=>1),{{name:'DataCloneError'}});
        port1.postMessage(moved,[moved]);assert.strictEqual(moved.detached,true);
        const ends=[],pair=new MessageChannel();pair.port1.on('close',()=>ends.push(1));pair.port2.on('close',()=>ends.push(2));pair.port1.close();pair.port1.close();
        const relay=new Worker(`require('node:worker_threads').parentPort.once('message',port=>{{port.postMessage('bye');port.close();}});`,{{eval:true}}),{{port1:near,port2:far}}=new MessageChannel(),heard=[];
        near.on('message',m=>heard.push(m));near.on('close',()=>heard.push('close'));relay.postMessage(far,[far]);
        for(let i=0;i<1000&&heard.length<2;i++)await new Promise(resolve=>setTimeout(resolve,5));
        assert.strictEqual(ends.join()+'|'+heard.join(),'1,2|bye,close');await relay.terminate();
        assert.strictEqual(cloneCheck(back),cloneExpected);await echo.terminate();
        for(const value of [()=>1,Symbol('s'),{{f(){{}}}},new WeakMap(),Promise.resolve()])assert.throws(()=>structuredClone(value),{{name:'DataCloneError',message:'An object could not be cloned.'}});
        const detached=new ArrayBuffer(4);detached.transfer();
        assert.throws(()=>structuredClone(detached),{{name:'DataCloneError'}});assert.throws(()=>structuredClone(1,{{transfer:[detached]}}),{{name:'DataCloneError'}});
        const bare=new Error('x');delete bare.stack;assert.strictEqual(structuredClone(bare).stack,undefined);
        assert.deepStrictEqual([structuredClone.name,structuredClone.length],['structuredClone',1]);assert.throws(()=>structuredClone(),TypeError);assert.throws(()=>structuredClone(1,{{transfer:5}}),TypeError);
        const kept=new ArrayBuffer(4);structuredClone(1,[kept]);assert.strictEqual(kept.detached,false);
        class Tagged{{x=1;get [Symbol.toStringTag](){{return 'Tagged'}}}}class Items extends Array{{}}
        assert.deepStrictEqual([structuredClone(new Tagged()),structuredClone(Items.from([1]))],[{{x:1}},[1]]);
        for(const value of [new Headers(),new AbortController(),new (class extends EventTarget{{}})(),new TextEncoder(),[][Symbol.iterator]()])assert.throws(()=>structuredClone(value),{{name:'DataCloneError'}});
        assert.strictEqual(Object.prototype.toString.call(new Headers()),'[object Headers]');
        const sized=new ArrayBuffer(4,{{maxByteLength:8}}),follows=new Uint16Array(sized,2),fixed=new Uint8Array(sized,0,4);follows[0]=7;
        const [sizedCopy,followsCopy,fixedCopy]=structuredClone([sized,follows,fixed]);sizedCopy.resize(8);
        assert.deepStrictEqual([sizedCopy.maxByteLength,followsCopy.length,followsCopy[0],fixedCopy.length,sized.byteLength,follows[0]],[8,3,7,4,4,7]);
        const full=new ArrayBuffer(4,{{maxByteLength:4}}),end=new Uint8Array(full,2);end.set([5,6]);const endCopy=structuredClone(end);endCopy.buffer.resize(3);assert.deepStrictEqual([endCopy.length,[...end]],[1,[5,6]]);
    "#
  ));
}

#[test]
fn process_rejection_events_follow_late_await() {
  run(
    r#"
        const {assert}=__omapp,seen=[],wait=()=>new Promise(resolve=>setTimeout(resolve,10));
        const onUnhandled=reason=>seen.push('unhandled:'+reason),onHandled=promise=>seen.push('handled:'+(promise===rejected));
        process.on('unhandledRejection',onUnhandled);process.on('rejectionHandled',onHandled);
        const rejected=Promise.reject('late');
        (async()=>{try{await Promise.reject('now')}catch{}})();
        await wait();
        (async()=>{try{await rejected}catch{}})();
        await wait();
        process.off('unhandledRejection',onUnhandled);process.off('rejectionHandled',onHandled);
        assert.deepStrictEqual(seen,['unhandled:late','handled:true']);
    "#,
  );
}

#[test]
fn pending_async_wasm_keeps_scripts_and_workers_alive() {
  // A 4 MB module of 20000 functions, so the compile ends after the script.
  let module = "const leb=n=>{const o=[];do{let b=n&127;n>>>=7;if(n)b|=128;o.push(b)}while(n);return o};const N=20000,body=[0,...Array(200).fill(1),11],fn=[...leb(body.length),...body],code=[...leb(N)];for(let i=0;i<N;i++)code.push(...fn);const sec=(id,c)=>[id,...leb(c.length),...c];const bytes=new Uint8Array([0,97,115,109,1,0,0,0,...sec(1,[1,96,0,0]),...sec(3,[...leb(N),...Array(N).fill(0)]),...sec(10,code)]);";
  // Compiles that start in top-level code, in a timer and in a worker's message handler.
  let compile = "WebAssembly.compile(bytes).then(()=>done('compiled'))";
  let worker = |start: String| {
    format!(
      "const w=new(require('node:worker_threads').Worker)(`const{{parentPort}}=require('node:worker_threads'),done=m=>parentPort.postMessage(m);{module}{start}`,{{eval:true}});w.on('message',console.log);w.postMessage(1);"
    )
  };
  let mut files = vec![
    ("package.json".to_owned(), "{}".to_owned()),
    (
      "main.js".to_owned(),
      format!("const done=console.log;{module}{compile};"),
    ),
    (
      "timer.js".to_owned(),
      format!("const done=console.log;{module}setTimeout(()=>{compile},0);"),
    ),
    ("worker.js".to_owned(), worker(format!("{compile};"))),
    (
      "worker-timer.js".to_owned(),
      worker(format!("setTimeout(()=>{compile},0);")),
    ),
    (
      "worker-message.js".to_owned(),
      worker(format!("parentPort.once('message',()=>{compile});")),
    ),
  ];
  files.sort();
  let dir = tempfile::tempdir().unwrap();
  let bundle = dir.path().join("bundle.json");
  std::fs::write(&bundle, serde_json::json!({ "files": files }).to_string()).unwrap();
  let exited: Vec<_> = files
    .iter()
    .filter(|(name, _)| name.ends_with(".js"))
    .filter(|(script, _)| {
      let output = std::process::Command::new(env!("CARGO_BIN_EXE_omapp-runtime"))
        .arg(script)
        .env("ELECTRON_RUN_AS_NODE", "1")
        .env("OMAPP_DEV_BUNDLE", &bundle)
        .output()
        .unwrap();
      !output.status.success() || !String::from_utf8_lossy(&output.stdout).contains("compiled")
    })
    .map(|(script, _)| script.as_str())
    .collect();
  assert!(exited.is_empty(), "Exited before the compile: {exited:?}");
}

#[test]
fn worker_finalization_registry_callbacks_run() {
  run(
    r#"
        const {worker_threads:{Worker}}=__omapp;
        const worker=new Worker(`const{parentPort}=require('node:worker_threads');let released=0,rounds=0;const registry=new FinalizationRegistry(()=>released++);const step=()=>{for(let i=0;i<20000;i++)registry.register({data:new Array(16)},i);if(released>=1000||++rounds===500)parentPort.postMessage(released);else setTimeout(step,1)};step();`,{eval:true});
        const released=await new Promise(resolve=>worker.once('message',resolve));
        await worker.terminate();
        if(released<1000)throw Error(`${released} callbacks ran`);
    "#,
  );
}

#[test]
fn worker_messages_ports_and_listener_errors() {
  run(
    r#"
        const {assert,worker_threads:{Worker,MessageChannel}}=__omapp;
        const echo=new Worker(`const{parentPort}=require('node:worker_threads');parentPort.on('message',m=>parentPort.postMessage(m));`,{eval:true});
        assert.strictEqual(typeof echo.threadId,'number');
        const ask=(message,transfer)=>new Promise(resolve=>{echo.once('message',resolve);echo.postMessage(message,transfer);});
        const shared={x:1},cycle={name:'c'};cycle.self=cycle;
        for(const value of [{a:[1,'π\ud800',null,true,{b:{}}],__proto__x:1},[],'s',1.5,null,undefined,[-0],{u:undefined},{a:shared,b:shared},new Map([[1,new Set([2n])]]),{d:new Date(5),r:/x/g,bytes:new Uint8Array([1,2])}])assert.deepStrictEqual(await ask(value),value);
        const twice=await ask({a:shared,b:shared});assert.strictEqual(twice.a,twice.b);assert.strictEqual((await ask(cycle)).self.self.name,'c');
        const own=await ask(JSON.parse('{"__proto__":{"x":1}}'));assert.ok(Object.hasOwn(own,'__proto__')&&({}).x===undefined);
        assert.throws(()=>echo.postMessage({f(){}}),{name:'DataCloneError'});
        const bytes=new Uint8Array([1]),copied=ask({bytes});bytes[0]=2;assert.strictEqual((await copied).bytes[0],1);
        const moved=new ArrayBuffer(8),unused=new ArrayBuffer(8);assert.strictEqual((await ask({moved},[moved,unused])).moved.byteLength,8);assert.deepStrictEqual([moved.byteLength,unused.byteLength],[0,0]);
        const mixed=[];echo.on('message',message=>mixed.push(message.bytes?[message.i,message.bytes[0]]:message.i));
        for(let i=0;i<6;i++)echo.postMessage(i%2?{i,bytes:new Uint8Array([i])}:{i});
        while(mixed.length<6)await new Promise(resolve=>setTimeout(resolve,5));
        assert.deepStrictEqual(mixed,[0,[1,1],2,[3,3],4,[5,5]]);echo.removeAllListeners('message');
        const source={list:[{n:1}]},copy=structuredClone(source);assert.deepStrictEqual(copy,source);assert.notStrictEqual(copy.list[0],source.list[0]);
        assert.ok(structuredClone(new RangeError('r')) instanceof RangeError);
        const file=structuredClone(new File(['hi'],'a.txt',{type:'text/plain'}));assert.ok(file instanceof File&&file.name==='a.txt'&&file.type==='text/plain'&&await file.text()==='hi');
        const caught=[],report=error=>caught.push(error.message);process.on('uncaughtException',report);
        const burst=new Worker(`const{parentPort}=require('node:worker_threads');for(let i=0;i<5;i++)parentPort.postMessage(i);`,{eval:true});
        const got=[];burst.on('message',message=>{got.push(message);throw Error('listener '+message);});
        // The worker ends during this wait, so its messages and its exit come in one batch.
        for(const end=Date.now()+200;Date.now()<end;);
        assert.strictEqual(await new Promise(resolve=>burst.on('exit',resolve)),0);
        assert.deepStrictEqual(got,[0,1,2,3,4]);assert.deepStrictEqual(caught,got.map(n=>'listener '+n));process.off('uncaughtException',report);
        const ended=new Worker(`process.exit(0)`,{eval:true});for(const end=Date.now()+200;Date.now()<end;);
        ended.postMessage('late');assert.strictEqual(await new Promise(resolve=>ended.on('exit',resolve)),0);
        const failing=new Worker(`throw new TypeError('bad')`,{eval:true}),error=await new Promise(resolve=>failing.on('error',resolve));
        assert.ok(error instanceof TypeError&&error.message==='bad');
        const {port1,port2}=new MessageChannel(),seen=[];port1.postMessage('a');port2.onmessage=event=>seen.push(event.data);port1.postMessage('b');
        await new Promise(resolve=>setTimeout(resolve,20));assert.deepStrictEqual(seen,['a','b']);
        assert.ok(port1.hasRef()&&!port1.unref().hasRef()&&port1.ref().hasRef());
        assert.ok(echo.listenerCount('message')===0&&echo.emit('message',1)===false&&echo.addListener('x',()=>{}).listenerCount('x')===1);
        assert.strictEqual(await echo.terminate(),1);
    "#,
  );
}

#[test]
fn async_atomic_waits_use_the_host_deadline() {
  let engine = JsContext::new(LightJs::load().unwrap(), Rc::default(), Role::Main).unwrap();
  engine.eval(
    "globalThis.cells = new Int32Array(new SharedArrayBuffer(4)); Atomics.waitAsync(cells, 0, 0, 60000);",
    "atomics",
  ).unwrap();
  // After a collection the engine asks for no wake of its own.
  engine.collect_garbage();
  assert!((30_000..=60_000).contains(&engine.tick().unwrap()));
  {
    let other = JsContext::new(LightJs::load().unwrap(), Rc::default(), Role::Main).unwrap();
    other.collect_garbage();
    assert_eq!(other.tick().unwrap(), -1);
    other
      .eval(
        "Atomics.waitAsync(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 60000)",
        "atomics",
      )
      .unwrap();
  }
  engine
    .eval("Atomics.waitAsync(cells, 0, 0, 10000)", "atomics")
    .unwrap();
  assert!((1..=10_000).contains(&engine.tick().unwrap()));
  assert_eq!(
    engine.eval("Atomics.notify(cells, 0)", "atomics").unwrap(),
    "2"
  );
  assert_eq!(engine.tick().unwrap(), -1);
}

#[test]
fn async_atomic_waits_resolve_on_timeout_and_worker_notification() {
  run(
    r#"
    const {assert, worker_threads: {Worker}} = __omapp;
    for (const [Type, zero, one] of [[Int32Array, 0, 1], [BigInt64Array, 0n, 1n]]) {
      const cells = new Type(new SharedArrayBuffer(16), 8);
      assert.deepStrictEqual(Atomics.waitAsync(cells, 0, one), {async: false, value: 'not-equal'});
      assert.deepStrictEqual(Atomics.waitAsync(cells, 0, zero, 0), {async: false, value: 'timed-out'});
      const finite = Atomics.waitAsync(cells, 0, zero, 10);
      assert.strictEqual(finite.async, true);
      assert.strictEqual(await finite.value, 'timed-out');
      assert.strictEqual(Atomics.notify(cells, 0), 0);

      const first = Atomics.waitAsync(cells, 0, zero, 60000);
      const second = Atomics.waitAsync(cells, 0, zero);
      const worker = new Worker(`
        const {parentPort, workerData} = require('node:worker_threads');
        parentPort.postMessage(Atomics.notify(workerData, 0, 1));
      `, {eval: true, workerData: cells});
      assert.strictEqual(await new Promise(resolve => worker.once('message', resolve)), 1);
      assert.strictEqual(await first.value, 'ok');
      assert.strictEqual(Atomics.notify(cells, 0), 1);
      assert.strictEqual(await second.value, 'ok');
    }
    const cells = new Int32Array(new SharedArrayBuffer(4));
    const waiting = new Worker(`
      const {parentPort, workerData} = require('node:worker_threads');
      Atomics.waitAsync(workerData, 0, 0);
      Atomics.waitAsync(workerData, 0, 0, 60000);
      parentPort.postMessage('armed');
    `, {eval: true, workerData: cells});
    assert.deepStrictEqual(await Promise.all([
      new Promise(resolve => waiting.once('message', resolve)),
      new Promise(resolve => waiting.once('exit', resolve)),
    ]), ['armed', 0]);
    assert.strictEqual(Atomics.notify(cells, 0), 0);
  "#,
  );
}

#[test]
fn workers_share_and_move_memory() {
  run(
    r#"
        const {assert,worker_threads:{Worker,MessageChannel,BroadcastChannel}}=__omapp;
        const shared=new SharedArrayBuffer(16),cells=new Int32Array(shared);cells[0]=1;
        const worker=new Worker(`const{parentPort,workerData}=require('node:worker_threads');const cells=new Int32Array(workerData.shared);
            parentPort.on('message',message=>{
                if(message.add)return parentPort.postMessage(Atomics.add(new Int32Array(message.add),0,5));
                if(message.wait)return parentPort.postMessage(Atomics.wait(cells,1,0,5000));
                if(message.make){const made=new SharedArrayBuffer(8);new Int32Array(made)[0]=7;return parentPort.postMessage({made,view:new Uint8Array(workerData.shared,4,2)});}
                parentPort.postMessage(message,message.move?[message.move]:[]);
            });parentPort.postMessage(cells[0]);`,{eval:true,workerData:{shared}});
        const next=()=>new Promise(resolve=>worker.once('message',resolve)),ask=(message,transfer)=>{worker.postMessage(message,transfer);return next();};
        assert.strictEqual(await next(),1);
        assert.strictEqual(await ask({add:shared}),1);assert.strictEqual(cells[0],6);
        const waiting=ask({wait:true});await new Promise(resolve=>setTimeout(resolve,50));cells[1]=1;Atomics.notify(cells,1);assert.strictEqual(await waiting,'ok');
        const {made,view}=await ask({make:true});
        assert.ok(made instanceof SharedArrayBuffer&&new Int32Array(made)[0]===7&&view.buffer instanceof SharedArrayBuffer&&view.byteOffset===4&&view.length===2);
        view[0]=9;assert.strictEqual(new Uint8Array(shared)[4],9);
        const moved=new ArrayBuffer(1<<20);new Uint8Array(moved)[3]=4;const back=(await ask({move:moved},[moved])).move;
        assert.deepStrictEqual([moved.byteLength,back.byteLength,new Uint8Array(back)[3]],[0,1<<20,4]);
        const again=structuredClone(back,{transfer:[back]});assert.deepStrictEqual([back.byteLength,again.byteLength,new Uint8Array(again)[3]],[0,1<<20,4]);
        const empty=new ArrayBuffer(0);assert.strictEqual((await ask({move:empty},[empty])).move.byteLength,0);
        assert.throws(()=>worker.postMessage(shared,[shared]),{name:'DataCloneError'});
        const copy=structuredClone({shared,bytes:new Uint8Array([1])});new Int32Array(copy.shared)[2]=3;assert.deepStrictEqual([cells[2],copy.bytes[0]],[3,1]);
        const {port1,port2}=new MessageChannel();port2.onmessage=event=>{new Int32Array(event.data)[3]=4;};port1.postMessage(shared);
        await new Promise(resolve=>setTimeout(resolve,20));assert.strictEqual(cells[3],4);
        const listener=new Worker(`const{parentPort}=require('node:worker_threads');const channel=new BroadcastChannel('memory');channel.onmessage=event=>{Atomics.add(new Int32Array(event.data),0,10);channel.close();parentPort.postMessage('done');};parentPort.postMessage('ready');`,{eval:true});
        await new Promise(resolve=>listener.once('message',resolve));const channel=new BroadcastChannel('memory');channel.postMessage(shared);
        await new Promise(resolve=>listener.once('message',resolve));channel.close();assert.strictEqual(cells[0],16);
        // (module (import "env" "memory" (memory 1 2 shared)) with add: i32.atomic.rmw.add, wait: memory.atomic.wait32,
        // notify: memory.atomic.notify and load: i32.atomic.load)
        const code=new WebAssembly.Module(Uint8Array.fromBase64('AGFzbQEAAAABDAJgAn9/AX9gAX8BfwIQAQNlbnYGbWVtb3J5AgMBAgMFBAAAAQEHHgQDYWRkAAAEd2FpdAABBm5vdGlmeQACBGxvYWQAAwoxBAoAIAAgAf4eAgALEAAgACABQoCo1rkH/gECAAsKACAAQQH+AAIACwgAIAD+EAIACw=='));
        const memory=new WebAssembly.Memory({initial:1,maximum:2,shared:true}),local=new WebAssembly.Instance(code,{env:{memory}}).exports;
        assert.ok(memory.buffer instanceof SharedArrayBuffer);
        const threads=new Worker(`const{parentPort,workerData:{code,memory}}=require('node:worker_threads');const api=new WebAssembly.Instance(code,{env:{memory}}).exports;
            parentPort.on('message',message=>parentPort.postMessage(message==='wait'?[api.wait(4,0),api.load(4)]:message==='grow'?memory.grow(1):api.add(0,message)));
            parentPort.postMessage([code instanceof WebAssembly.Module,memory instanceof WebAssembly.Memory]);`,{eval:true,workerData:{code,memory}});
        const reply=message=>{if(message!==undefined)threads.postMessage(message);return new Promise(resolve=>threads.once('message',resolve));};
        assert.deepStrictEqual(await reply(),[true,true]);
        local.add(0,1);assert.strictEqual(await reply(10),1);assert.strictEqual(local.load(0),11);
        const woke=reply('wait');await new Promise(resolve=>setTimeout(resolve,50));new Int32Array(memory.buffer)[1]=5;
        while(!local.notify(4))await new Promise(resolve=>setTimeout(resolve,5));
        assert.deepStrictEqual(await woke,[0,5]);
        assert.strictEqual(await reply('grow'),1);assert.strictEqual(memory.buffer.byteLength,131072);
        assert.throws(()=>threads.postMessage(new WebAssembly.Memory({initial:1})),{name:'DataCloneError'});
        const same=structuredClone({code,memory});assert.ok(same.code instanceof WebAssembly.Module&&same.memory.buffer.byteLength===131072);
        assert.strictEqual(await threads.terminate(),1);
        const blocked=new Worker(`const{parentPort,workerData}=require('node:worker_threads');parentPort.postMessage(1);Atomics.wait(new Int32Array(workerData),0,0);`,{eval:true,workerData:new SharedArrayBuffer(8)});
        await new Promise(resolve=>blocked.once('message',resolve));await new Promise(resolve=>setTimeout(resolve,50));
        assert.strictEqual(await blocked.terminate(),1);assert.strictEqual(await worker.terminate(),1);
    "#,
  );
}

#[cfg(unix)]
#[test]
fn fork_and_utility_process_speak_node_ipc() {
  let dir = tempfile::tempdir().unwrap();
  let child = r#"const port=process.parentPort,send=port?m=>port.postMessage(m):m=>process.send(m);
send({ready:process.argv.slice(2),type:process.type??null,fd:process.env.NODE_CHANNEL_FD??null,connected:process.connected});
(port??process).on('message',m=>{const ports=port?m.ports:[];m=port?m.data:m;if(ports.length){ports[0].on('message',e=>ports[0].postMessage('child:'+e.data));ports[0].start();send({ported:m});}else if(m==='big')send({big:'é\n'.repeat(1<<20)});else if(m==='bye'){send(1);send(2);process.exit(3);}else send({echo:m});});"#;
  std::fs::write(dir.path().join("child.js"), child).unwrap();
  let bundle = dir.path().join("bundle.json");
  std::fs::write(
    &bundle,
    serde_json::json!({"files":[["child.js",child]],"pages":[]}).to_string(),
  )
  .unwrap();
  let node = std::process::Command::new("node")
    .arg("--version")
    .output()
    .is_ok_and(|output| output.status.success());
  run(&format!(
    r#"const {{assert,child_process:{{fork,spawn}},utilityProcess,events:{{once}}}}=__omapp;
        const runtime={runtime},file={file},node={node},env={{...process.env,ELECTRON_RUN_AS_NODE:'1',OMAPP_DEV_BUNDLE:{bundle}}};
        const code=fn=>{{try{{fn();}}catch(error){{return error.code;}}}};
        const script=(child,log=[])=>{{for(const name of ['message','disconnect','exit','close'])child.on(name,(...args)=>log.push(name==='message'?args[0]:name==='exit'?'exit '+args[0]:name));return log;}};
        const talk=async (child,send=m=>child.send(m))=>{{
            const next=()=>once(child,'message').then(([m])=>m);
            assert.deepStrictEqual(await next(),{{ready:['a','b'],type:child.postMessage?'utility':null,fd:null,connected:true}});
            send({{x:[1,'π\n']}});assert.deepStrictEqual(await next(),{{echo:{{x:[1,'π\n']}}}});
            send('big');assert.strictEqual((await next()).big,'é\n'.repeat(1<<20));
            const echoes=[],echo=m=>echoes.push(m.echo);child.on('message',echo);for(let index=0;index<200;index++)send(index);
            while(echoes.length<200)await once(child,'message');
            child.off('message',echo);assert.deepStrictEqual(echoes,[...Array(200).keys()]);
            const log=script(child);send('bye');await once(child,child.postMessage?'exit':'close');return log;
        }};
        const child=fork('app:///child.js',['a','b'],{{execPath:runtime,env}});
        assert.ok(child.connected&&child.channel&&child.stdio[3]===null&&child.stdout===null);
        assert.strictEqual(code(()=>child.send('x',{{}})),'ERR_INVALID_HANDLE_TYPE');
        assert.deepStrictEqual(await talk(child),[1,2,'disconnect','exit 3','close']);
        assert.ok(!child.connected&&child.channel===null&&child.exitCode===3);
        assert.strictEqual((await new Promise(resolve=>assert.strictEqual(child.send('late',resolve),false))).code,'ERR_IPC_CHANNEL_CLOSED');
        const parted=fork('app:///child.js',{{execPath:runtime,env,silent:true}});
        await once(parted,'message');const echoed=once(parted,'message');
        assert.strictEqual(await new Promise(resolve=>parted.send('first',resolve)),null);assert.deepStrictEqual((await echoed)[0],{{echo:'first'}});const log=script(parted);parted.disconnect();assert.ok(!parted.connected);
        await once(parted,'close');assert.deepStrictEqual(log,['disconnect','exit 0','close']);
        const noisy=fork('app:///child.js',{{execPath:runtime,env,silent:true}});await once(noisy,'message');
        const failures=[],note=error=>failures.push(error.message),replies=[];process.on('uncaughtException',note);
        noisy.on('message',message=>{{replies.push(message.echo);if(message.echo<3)throw Error('listener '+message.echo);}});
        let sent=0;for(let index=0;index<500;index++)noisy.send(index,error=>{{assert.strictEqual(error,null);sent++;}});
        while(replies.length<500||sent<500)await new Promise(resolve=>setTimeout(resolve,5));
        process.off('uncaughtException',note);assert.deepStrictEqual(replies,[...Array(500).keys()]);assert.deepStrictEqual(failures,['listener 0','listener 1','listener 2']);
        noisy.disconnect();await once(noisy,'close');
        assert.strictEqual(code(()=>fork('x',{{serialization:'fast'}})),'ERR_INVALID_ARG_VALUE');
        const cloned=async child=>{{
            await once(child,'message');const value={{map:new Map([[1,new Set([2n])]]),date:new Date(3),bytes:Buffer.from([0,10,255]),floats:new Float64Array([.5]),error:new RangeError('far'),none:undefined,big:'é✓'.repeat(1<<18)}};
            child.send(value);const {{echo}}=(await once(child,'message'))[0];
            assert.deepStrictEqual(echo,value);assert.ok(Buffer.isBuffer(echo.bytes)&&echo.error instanceof RangeError&&'none' in echo);
            assert.throws(()=>child.send({{fn(){{}}}}),{{name:'DataCloneError'}});child.send('bye');await once(child,'close');
        }};
        assert.deepStrictEqual(await talk(fork('app:///child.js',['a','b'],{{execPath:runtime,env,serialization:'advanced'}})),[1,2,'disconnect','exit 3','close']);
        await cloned(fork('app:///child.js',{{execPath:runtime,env,serialization:'advanced'}}));
        const absent=spawn('/no/such/program'),absentLog=[];for(const name of ['error','close'])absent.on(name,value=>absentLog.push(value.code??name));absent.stdin.on('error',()=>absentLog.push('stdin'));
        absent.stdin.write('x');absent.stdin.end('y');await new Promise(resolve=>absent.on('close',resolve));assert.deepStrictEqual(absentLog,['ENOENT','close']);

        assert.strictEqual(code(()=>fork('x',{{stdio:'pipe'.split()}})),'ERR_CHILD_PROCESS_IPC_REQUIRED');
        assert.strictEqual(code(()=>spawn('x',{{stdio:['pipe','pipe','pipe','ipc','ipc']}})),'ERR_IPC_ONE_PIPE');
        const utility=utilityProcess.fork('app:///child.js',['a','b'],{{execPath:runtime,env,stdio:'pipe'}});
        assert.ok(utility.pid>0&&utility.stdout&&utility.stderr);await once(utility,'spawn');
        assert.strictEqual(code(()=>utility.postMessage('x',[{{}}])),'ERR_INVALID_ARG_VALUE');
        assert.deepStrictEqual(await talk(utility,m=>utility.postMessage(m)),[1,2,'exit 3']);
        assert.strictEqual(utility.pid,undefined);utility.postMessage('late');
        const ported=utilityProcess.fork('app:///child.js',[],{{execPath:runtime,env}});await once(ported,'message');
        const {{port1,port2}}=new __omapp.MessageChannelMain();ported.postMessage('port',[port2]);
        assert.deepStrictEqual((await once(ported,'message'))[0],{{ported:'port'}});
        port1.start();port1.postMessage('hi');assert.strictEqual((await once(port1,'message'))[0].data,'child:hi');
        const portClosed=once(port1,'close');ported.postMessage('bye');await portClosed;
        if(node){{
            assert.deepStrictEqual(await talk(fork(file,['a','b'],{{execPath:'node',env}})),[1,2,'disconnect','exit 3','close']);
            await cloned(fork(file,{{execPath:'node',env,serialization:'advanced'}}));
            const parent=spawn('node',['-e',`const c=require('child_process').fork('app:///child.js',['a','b'],{{execPath:${{JSON.stringify(runtime)}}}}),log=[];
                c.on('message',m=>{{log.push(m.big?m.big.length:m);if(m.ready)c.send('big');else if(m.big)c.send('bye');}});
                let left=2;const end=()=>--left||console.log(JSON.stringify(log));
                for(const name of ['disconnect','exit','close'])c.on(name,code=>log.push(name+' '+code));c.on('close',end);c.on('disconnect',end);`],{{env}});
            const out=[];parent.stdout.on('data',data=>out.push(data));await once(parent,'close');
            // Node orders `disconnect` and `exit` by which of the channel end and SIGCHLD it reads first.
            const log=JSON.parse(Buffer.concat(out).toString());
            assert.deepStrictEqual(log.slice(0,4),[{{ready:['a','b'],type:null,fd:null,connected:true}},1<<21,1,2]);
            assert.deepStrictEqual(log.slice(4).sort(),['close 3','disconnect undefined','exit 3']);
        }}
    "#,
    runtime = serde_json::to_string(env!("CARGO_BIN_EXE_omapp-runtime")).unwrap(),
    file = serde_json::to_string(&dir.path().join("child.js")).unwrap(),
    bundle = serde_json::to_string(&bundle).unwrap(),
  ));
}

#[cfg(unix)]
#[test]
fn uv_threadpool_size_sets_the_size_of_the_file_pool() {
  let dir = tempfile::tempdir().unwrap();
  let fifos: Vec<_> = (0..5)
    .map(|index| dir.path().join(format!("fifo{index}")))
    .collect();
  for fifo in &fifos {
    assert!(
      std::process::Command::new("mkfifo")
        .arg(fifo)
        .status()
        .unwrap()
        .success()
    );
  }
  // Each read of a FIFO holds a pool thread until a writer opens it.
  let script = format!(
    "if(process.argv[2])process.env.UV_THREADPOOL_SIZE=process.argv[2];const fs=require('fs'),fifos={};for(const fifo of fifos)fs.readFile(fifo,()=>{{}});
    Promise.race([fs.promises.stat('/').then(()=>'free'),new Promise(resolve=>setTimeout(()=>resolve('full'),2000))]).then(state=>{{console.log(state);for(const fifo of fifos)fs.closeSync(fs.openSync(fifo,'w'));process.exit(0);}});",
    serde_json::to_string(&fifos).unwrap()
  );
  let bundle = dir.path().join("bundle.json");
  std::fs::write(
    &bundle,
    serde_json::json!({"files":[["pool.js",script]],"pages":[]}).to_string(),
  )
  .unwrap();
  let state = |size: Option<&str>, set: &str| {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_omapp-runtime"));
    command
      .args(["pool.js", set])
      .env("ELECTRON_RUN_AS_NODE", "1")
      .env("OMAPP_DEV_BUNDLE", &bundle)
      .env_remove("UV_THREADPOOL_SIZE");
    if let Some(size) = size {
      command.env("UV_THREADPOOL_SIZE", size);
    }
    let output = command.output().unwrap();
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
  };
  assert_eq!(state(None, ""), "full");
  assert_eq!(state(Some("6"), ""), "free");
  assert_eq!(state(None, "6"), "free");
  // Like libuv's `atoi`: a negative size is a large one, and 0 is 1.
  assert_eq!(state(Some("8abc"), ""), "free");
  assert_eq!(state(Some("-1"), ""), "free");
  assert_eq!(state(Some("0"), "6"), "free");
  assert_eq!(state(Some("6"), "0"), "full");
}

#[cfg(unix)]
#[test]
fn node_mode_takes_arguments_that_are_not_utf8() {
  use std::os::unix::ffi::OsStrExt;
  let dir = tempfile::tempdir().unwrap();
  let bundle = dir.path().join("bundle.json");
  std::fs::write(
    &bundle,
    r#"{"files":[["args.js","console.log(escape(process.argv[2]))"]],"pages":[]}"#,
  )
  .unwrap();
  let output = std::process::Command::new(env!("CARGO_BIN_EXE_omapp-runtime"))
    .arg("args.js")
    .arg(std::ffi::OsStr::from_bytes(b"a\xff"))
    .env("ELECTRON_RUN_AS_NODE", "1")
    .env("OMAPP_DEV_BUNDLE", &bundle)
    .output()
    .unwrap();
  assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "a%uFFFD");
}

#[cfg(unix)]
#[test]
fn stdin_reads_without_a_pool_thread() {
  use std::io::{BufRead, Write};
  let dir = tempfile::tempdir().unwrap();
  let script = "const fs=require('fs'),parts=[];process.stdin.on('data',part=>parts.push(part)).on('end',()=>{console.log('read '+Buffer.concat(parts));process.exit(0);});
    setTimeout(()=>Promise.race([fs.promises.stat('/').then(()=>'free'),new Promise(resolve=>setTimeout(()=>resolve('full'),2000))]).then(state=>console.log(state)),100);";
  let bundle = dir.path().join("bundle.json");
  std::fs::write(
    &bundle,
    serde_json::json!({"files":[["stdin.js",script]],"pages":[]}).to_string(),
  )
  .unwrap();
  let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_omapp-runtime"))
    .arg("stdin.js")
    .env("ELECTRON_RUN_AS_NODE", "1")
    .env("OMAPP_DEV_BUNDLE", &bundle)
    .env("UV_THREADPOOL_SIZE", "1")
    .stdin(std::process::Stdio::piped())
    .stdout(std::process::Stdio::piped())
    .spawn()
    .unwrap();
  let mut lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
  assert_eq!(lines.next().unwrap().unwrap(), "free");
  let mut input = child.stdin.take().unwrap();
  input.write_all(b"typed").unwrap();
  drop(input);
  assert_eq!(lines.next().unwrap().unwrap(), "read typed");
  assert!(child.wait().unwrap().success());
}

#[test]
fn node_unzip_waits_for_the_whole_header() {
  run(
    r#"
        const {assert,zlib,stream}=__omapp;
        for(const packed of [zlib.gzipSync('split header'),zlib.deflateSync('split header')]){
            const unzip=zlib.createUnzip();unzip.write(packed.subarray(0,1));unzip.end(packed.subarray(1));
            assert.strictEqual(await stream.consumers.text(unzip),'split header');
        }
        const reset=zlib.createUnzip(),packed=zlib.gzipSync('after reset');reset.write(packed.subarray(0,1));
        assert.throws(()=>reset.reset(),{message:'Cannot reset zlib stream while a write is in progress'});
        await new Promise(resolve=>reset.write(Buffer.alloc(0),resolve));reset.reset();reset.end(packed);
        assert.strictEqual(await stream.consumers.text(reset),'after reset');
    "#,
  );
}

#[test]
fn node_deep_equal_matches_each_object_of_sets_and_maps_once() {
  run(
    r#"
        const {assert,util:{isDeepStrictEqual:same}}=__omapp;
        const c={x:1},d={x:2},shared={c:d,n:9};
        // The values are the results of Node 24.
        assert.deepStrictEqual([
            same(new Set([{x:1},{x:1}]),new Set([{x:1},{x:2}])),
            same(new Map([[{k:1},1],[{k:1},1]]),new Map([[{k:1},1],[{k:2},1]])),
            same(new Set([{c,n:1},shared]),new Set([shared,{c:d,n:1}])),
            same(new Set([{x:1},{x:2}]),new Set([{x:2},{x:1}])),
        ],[false,false,false,true]);
        assert.throws(()=>assert.deepStrictEqual(new Set([{x:1},{x:1}]),new Set([{x:1},{x:2}])));
        assert.throws(()=>assert.deepEqual(new Set([[{a:1}],[{a:1}]]),new Set([[{a:1}],[{a:2}]])));
        const p={},q={};p.p=p;q.p=q;assert.ok(same(p,q));
        assert.deepStrictEqual([same(new Error('a',{cause:1}),new Error('a',{cause:2})),same(new Error('a',{cause:1}),new Error('a')),same(new AggregateError([1],'a'),new AggregateError([2],'a')),same(new Error('a',{cause:{x:1}}),new Error('a',{cause:{x:1}}))],[false,false,false,true]);
        assert.deepStrictEqual([same(new URL('http://a/'),new URL('http://b/')),same(new URL('http://a/'),new URL('http://a/')),same(new WeakMap(),new WeakMap()),same(Promise.resolve(),Promise.resolve())],[false,true,false,false]);
    "#,
  );
}

#[test]
fn page_web_crypto_follows_chrome() {
  let host = Rc::new(RefCell::new(Host::default()));
  host.borrow().store.borrow_mut().pages.insert(
    1,
    Page {
      doc: Document::parse("<body></body>"),
      dirty: false,
      ..Default::default()
    },
  );
  let page = JsContext::new(LightJs::load().unwrap(), host, Role::Renderer(1)).unwrap();
  page
    .eval(
      r#"globalThis.result = 'pending';
      (async () => {
        const s = crypto.subtle, u8 = n => new Uint8Array(n), out = [];
        const name = async f => { try { const v = await f(); return v instanceof ArrayBuffer ? v.byteLength : v?.type ?? String(v); } catch (e) { return e.name; } };
        const ec = await s.generateKey({ name: 'ECDSA', namedCurve: 'P-256' }, true, ['sign', 'verify']), aes = await s.generateKey({ name: 'AES-GCM', length: 128 }, true, ['encrypt']);
        const hk = await s.importKey('raw', u8(0), 'HKDF', false, ['deriveBits', 'deriveKey']), hkdf = { name: 'HKDF', hash: 'SHA-256', salt: u8(1), info: u8(1) };
        for (const f of [() => s.digest(), () => s.digest(1, u8(1)), () => s.generateKey({ name: 'AES-GCM' }, true, ['encrypt']), () => s.generateKey({ name: 'AES-GCM', length: 128 }, true, ['foo']),
          () => s.generateKey({ name: 'HMAC' }, true, ['sign']), () => s.generateKey({ name: 'HMAC', hash: 'SHA-256', length: 7 }, true, ['sign']), () => s.generateKey({ name: 'ECDSA' }, true, ['sign']),
          () => s.importKey('foo', u8(16), 'AES-GCM', true, ['encrypt']), () => s.importKey('jwk', u8(16), 'AES-GCM', true, ['encrypt']), () => s.importKey('jwk', { kty: 'oct', k: 'A=A' }, 'AES-GCM', true, ['encrypt']),
          () => s.importKey('jwk', { kty: 'oct', k: 'AAAAAAAAAAAAAAAAAAAAAA', alg: 'A256GCM' }, 'AES-GCM', true, ['encrypt']), () => s.importKey('raw', u8(16), { name: 'HMAC', hash: 'SHA-256', length: 120 }, true, ['sign']),
          () => s.exportKey('raw', {}), () => s.exportKey('raw', hk), () => s.sign('ECDSA', ec.privateKey, u8(1)), () => s.sign('AES-GCM', aes, u8(1)),
          () => s.encrypt({ name: 'AES-GCM', iv: u8(12), tagLength: 256 }, aes, u8(1)), () => s.deriveBits(hkdf, hk, 0), () => s.deriveBits({ name: 'HKDF', hash: 'SHA-256', salt: u8(1) }, hk, 8),
          () => s.deriveKey(hkdf, hk, 'AES-GCM', true, ['encrypt']), () => s.deriveKey(hkdf, hk, 'HKDF', false, ['deriveBits']), () => s.wrapKey('raw', aes, aes, { name: 'HMAC' }),
          () => s.getPublicKey(ec.privateKey, ['verify']), () => s.getPublicKey(ec.publicKey, []), () => s.getPublicKey(aes, []), () => s.digest.call({}, 'SHA-256', u8(1)), () => crypto.getRandomValues(),
          () => s.importKey('raw-secret', u8(32), 'ChaCha20-Poly1305', true, ['encrypt']), () => s.importKey('raw', u8(32), 'ChaCha20-Poly1305', true, ['encrypt'])]) out.push(await name(f));
        const chacha = await s.importKey('raw-secret', u8(32).fill(1), 'ChaCha20-Poly1305', true, ['encrypt', 'decrypt']), iv = u8(12).fill(2);
        out.push(new Uint8Array(await s.encrypt({ name: 'ChaCha20-Poly1305', iv }, chacha, Uint8Array.of(1, 2, 3))).toHex(), Object.keys(await s.exportKey('jwk', chacha)).join(' '), Object.keys(ec.privateKey.algorithm).join(' '));
        out.push(SubtleCrypto.supports('encrypt', { name: 'AES-GCM', iv: u8(12) }), SubtleCrypto.supports('generateKey', { name: 'AES-GCM', length: 100 }), SubtleCrypto.supports('deriveBits', hkdf, 7), SubtleCrypto.supports('getPublicKey', 'Ed25519'));
        const d = Object.getOwnPropertyDescriptor(globalThis, 'crypto');
        out.push(d.get.name, d.enumerable, Object.keys(crypto).length, Object.isFrozen(crypto), CryptoKey.length, await name(() => new CryptoKey()), Object.keys(CryptoKey.prototype).join(' '), Object.keys(SubtleCrypto.prototype).includes('getPublicKey'), Object.keys(globalThis).includes('SubtleCrypto'));
        return out.join();
      })().then(value => result = value, error => result = String(error));"#,
      "test",
    )
    .unwrap();
  let deadline = Instant::now() + Duration::from_secs(60);
  let result = loop {
    page.tick().unwrap();
    let result = page.eval("result", "test").unwrap();
    if result != "pending" {
      break result;
    }
    assert!(Instant::now() < deadline, "Test timed out");
    std::thread::sleep(Duration::from_millis(1));
  };
  assert_eq!(
    result,
    "TypeError,NotSupportedError,TypeError,TypeError,TypeError,secret,TypeError,TypeError,TypeError,DataError,DataError,DataError,TypeError,NotSupportedError,TypeError,NotSupportedError,TypeError,0,TypeError,TypeError,OperationError,NotSupportedError,public,InvalidAccessError,NotSupportedError,TypeError,TypeError,secret,NotSupportedError,e71ef1b0a78ad22717167441eee03889588ae7,alg ext k key_ops kty,name namedCurve,true,false,false,true,get crypto,true,0,false,0,TypeError,type extractable algorithm usages,true,false"
  );
}

#[test]
fn page_messaging_follows_chrome_without_a_worker() {
  let host = Rc::new(RefCell::new(Host::default()));
  host.borrow().store.borrow_mut().pages.insert(
    1,
    Page {
      doc: Document::parse("<body></body>"),
      dirty: false,
      ..Default::default()
    },
  );
  let page = JsContext::new(LightJs::load().unwrap(), host, Role::Renderer(1)).unwrap();
  let result = page
    .eval(
      r#"(() => {
        'use strict';
        const name = f => { try { return f(); } catch (e) { return e.name; } }, out = [];
        const { port1, port2 } = new MessageChannel(), keys = Type => Object.keys(Type.prototype).sort().join(' ');
        out.push(keys(MessagePort), keys(MessageChannel), keys(BroadcastChannel), keys(Worker), keys(MessageEvent));
        out.push(Object.getPrototypeOf(MessagePort.prototype) === EventTarget.prototype, Object.getPrototypeOf(Worker.prototype) === EventTarget.prototype, Object.keys(globalThis).includes('MessagePort'), String(port1), String(new MessageChannel()));
        out.push(name(() => port1.postMessage()), name(() => port1.postMessage(1, 5)), name(() => port1.postMessage(1, { transfer: null })), name(() => port1.postMessage(1, [port1])), name(() => structuredClone(1, 5)));
        out.push(name(() => postMessage()), name(() => postMessage(1, 'nope')), name(() => postMessage(1, '*', null)), postMessage.name, postMessage.length);
        out.push(name(() => new BroadcastChannel()), name(() => new BroadcastChannel(Symbol())), new BroadcastChannel(null).name);
        const channel = new BroadcastChannel('t'); out.push(name(() => channel.postMessage())); channel.close(); out.push(name(() => channel.postMessage(1)));
        out.push(name(() => new Worker()), name(() => new Worker('http://[')), name(() => new Worker('data:,', { type: 'x' })), name(() => new Worker('data:,', { credentials: 'x' })));
        const e = new MessageEvent('m', { data: undefined, origin: 5, ports: [port1], source: port2 });
        out.push(MessageEvent.length, name(() => new MessageEvent()), e.data, e.origin, e.ports[0] === port1, Object.isFrozen(e.ports), e.source === port2, Object.keys(e).filter(k => k !== 'isTrusted').length);
        out.push(name(() => new MessageEvent('m', { source: {} })), name(() => new MessageEvent('m', { ports: [1] })), name(() => new MessageEvent('m', { ports: 1 })));
        e.initMessageEvent('n', true, false, 'd', 'o', 'i', null, []); out.push(e.type, e.bubbles, e.data, e.origin, e.lastEventId, e.ports.length);
        return out.join();
      })()"#,
      "test",
    )
    .unwrap();
  assert_eq!(
    result,
    "close onmessage onmessageerror postMessage start,port1 port2,close name onmessage onmessageerror postMessage,onerror onmessage postMessage terminate,data initMessageEvent lastEventId origin ports source userActivation,true,true,false,[object MessagePort],[object MessageChannel],TypeError,TypeError,TypeError,DataCloneError,TypeError,TypeError,SyntaxError,TypeError,postMessage,1,TypeError,TypeError,null,TypeError,InvalidStateError,TypeError,SyntaxError,TypeError,TypeError,1,TypeError,,5,true,true,true,0,TypeError,TypeError,TypeError,n,true,d,o,i,0"
  );
}

#[test]
fn page_fetch_classes_follow_chrome() {
  let host = Rc::new(RefCell::new(Host::default()));
  host.borrow().store.borrow_mut().pages.insert(
    1,
    Page {
      doc: Document::parse("<body></body>"),
      dirty: false,
      ..Default::default()
    },
  );
  let page = JsContext::new(LightJs::load().unwrap(), host, Role::Renderer(1)).unwrap();
  let result = page
    .eval(
      r#"(() => {
        'use strict';
        const name = f => { try { return f(); } catch (e) { return e.name; } }, out = [];
        out.push(fetch.length, Request.length, Headers.length, FormData.length, AbortSignal.length, AbortSignal.abort.length);
        out.push(name(() => new Request()), name(() => new Request('http://a/', 1)), name(() => Response.redirect()), name(() => new Response('', 1)));
        out.push(new Response('', { status: 65736 }).status, name(() => new Response('', { status: null })));
        out.push(name(() => new Headers().append('a')), name(() => new Headers().get()), name(() => new FormData().append('a')), name(() => new FormData().append('a', 'b', undefined)));
        const form = new FormData(); form.append('a', '1'); const entries = form.entries(); form.delete('a'); form.append('b', '2');
        out.push(Object.prototype.toString.call(entries), entries.next().value.join(':'));
        out.push(Object.keys(Request.prototype).includes('textStream'), Object.keys(Response.prototype).length, Object.getPrototypeOf(Request.prototype) === Object.prototype);
        out.push(Object.getOwnPropertyDescriptor(Response.prototype, 'status').get.name, name(() => Object.getOwnPropertyDescriptor(Response.prototype, 'body').get.call(new Request('http://a/'))));
        out.push(new Request('http://a/', { targetAddressSpace: 'private' }).targetAddressSpace, Object.keys(AbortSignal.prototype).sort().join(' '));
        form.set('f', new File([], 'n', { lastModified: 123 }), 'm'); out.push(form.get('f').lastModified);
        return out.join();
      })()"#,
      "test",
    )
    .unwrap();
  assert_eq!(
    result,
    "1,1,0,0,0,0,TypeError,TypeError,TypeError,TypeError,200,RangeError,TypeError,TypeError,TypeError,TypeError,[object FormData Iterator],b:2,true,17,true,get status,TypeError,local,aborted onabort reason throwIfAborted,123"
  );
}

#[test]
fn page_url_blob_and_text_codecs_follow_chrome() {
  let host = Rc::new(RefCell::new(Host::default()));
  host.borrow().store.borrow_mut().pages.insert(
    1,
    Page {
      doc: Document::parse("<body></body>"),
      dirty: false,
      ..Default::default()
    },
  );
  let page = JsContext::new(LightJs::load().unwrap(), host, Role::Renderer(1)).unwrap();
  let result = page
    .eval(
      r#"(() => {
        'use strict';
        const name = f => { try { return f(); } catch (e) { return e.name; } }, out = [];
        out.push(atob.prototype, name(() => new btoa('a')), name(() => btoa(Symbol())), name(() => atob(Symbol())), name(() => new TextEncoder().encode(Symbol())));
        out.push(name(() => new TextDecoder('utf-8', 5)), new TextDecoder('utf-8', null).fatal, name(() => new TextDecoder().decode(new Uint8Array(1), 5)));
        out.push(TextDecoderStream.length, Object.keys(new TextEncoderStream()).length, Object.keys(new TextDecoderStream()).length, Object.keys(TextDecoder.prototype).length);
        const f = new File([], 'a', { lastModified: 2 ** 64 });
        out.push(Object.keys(new Blob()).length, Object.keys(f).length, f.lastModified, new File([], 'a', { lastModified: 5 }).lastModifiedDate.getTime(), f.webkitRelativePath === '', Blob.prototype.slice.length, typeof Blob.prototype.textStream);
        out.push(URL.length, URLSearchParams.length, URLSearchParams.prototype.delete.length, URLSearchParams.prototype.forEach.length, URL.createObjectURL.name, Object.keys(URL).join(' '));
        out.push(new URL('file:///a').origin, new URL('blob:file:///a').origin);
        return out.join();
      })()"#,
      "test",
    )
    .unwrap();
  assert_eq!(
    result,
    ",TypeError,TypeError,TypeError,TypeError,TypeError,false,TypeError,0,0,0,4,0,0,0,5,true,0,function,1,0,1,1,createObjectURL,canParse parse createObjectURL revokeObjectURL,file://,file://"
  );
}

#[test]
fn page_events_timers_console_and_performance_follow_chrome() {
  let host = Rc::new(RefCell::new(Host::default()));
  host.borrow().store.borrow_mut().pages.insert(
    1,
    Page {
      doc: Document::parse("<body></body>"),
      dirty: false,
      ..Default::default()
    },
  );
  let page = JsContext::new(LightJs::load().unwrap(), host, Role::Renderer(1)).unwrap();
  // Chrome has `isTrusted` as an own property of each event, and no own `stack` of a DOMException.
  let result = page
    .eval(
      r#"(() => {
        'use strict';
        const name = f => { try { return f(); } catch (e) { return e.name; } }, keys = o => Object.getOwnPropertyNames(o).filter(k => k !== 'isTrusted' && k !== 'stack').join(':'), out = [];
        const d = new DOMException('m', 'NotFoundError');
        out.push(Object.getPrototypeOf(DOMException) === Function.prototype, d instanceof Error, Error.isError(d), keys(d), d.code, DOMException.NOT_FOUND_ERR, d.NOT_FOUND_ERR, String(d), Object.prototype.toString.call(d));
        out.push(Event.length, Object.getOwnPropertyDescriptor(Event.prototype, 'type').get.name, Object.keys(Event.prototype).includes('preventDefault'), name(() => new Event('x', 1)), name(() => new Event(Symbol())));
        out.push(keys(new CustomEvent('x', { detail: 1 })), keys(new ErrorEvent('x', { message: 'm' })), new ErrorEvent('x', { lineno: -1 }).lineno, CustomEvent.length, ErrorEvent.length, name(() => new CustomEvent()));
        out.push(keys(new PromiseRejectionEvent('x', { promise: 5 })), name(() => new PromiseRejectionEvent('x', {})));
        out.push(name(() => new EventTarget().addEventListener('x')), Object.getOwnPropertyDescriptor(AbortSignal.prototype, 'onabort').set.name);
        out.push(setTimeout.name, setTimeout.length, clearTimeout.length, clearTimeout === clearInterval, name(() => setTimeout()), queueMicrotask.name, reportError.name, name(() => reportError()), alert.name, prompt.length);
        out.push(Object.prototype.toString.call(console), Object.getPrototypeOf(console) === Object.prototype, 'Console' in console, console.log.name, console.assert.length, typeof console.clear, typeof console.createTask('t').run, console.log());
        const p = Object.getOwnPropertyDescriptor(globalThis, 'performance');
        out.push(typeof p.get, performance instanceof EventTarget, Object.prototype.toString.call(performance), name(() => performance.mark('navigationStart')), name(() => performance.mark()), performance.measure('m', null).startTime, name(() => performance.measure('m', { duration: 1 })), name(() => new PerformanceObserver(() => {}).observe()));
        out.push(Object.keys(performance.toJSON()).sort().join(':'), typeof performance.timing.navigationStart, performance.navigation.type, PerformanceMark.length, PerformanceEntry.length, keys(performance.mark('a')), name(() => new PerformanceEntry()));
        out.push(Object.getOwnPropertyDescriptor(globalThis, 'Event').enumerable, Object.getOwnPropertyDescriptor(globalThis, 'fetch').enumerable, Object.getOwnPropertyDescriptor(globalThis, 'PromiseRejectionEvent').enumerable);
        let reported; const f = e => { reported = e; e.preventDefault(); };
        addEventListener('error', f); reportError(1); removeEventListener('error', f);
        out.push(reported.lineno > 0, reported.colno > 0, reported.filename !== '', reported.isTrusted, Object.keys(console.context('n')).includes('context'));
        return out.join();
      })()"#,
      "test",
    )
    .unwrap();
  assert_eq!(
    result,
    "true,true,true,,8,8,8,NotFoundError: m,[object DOMException],1,get type,true,TypeError,TypeError,,,4294967295,1,1,TypeError,,TypeError,TypeError,set onabort,setTimeout,1,0,false,TypeError,queueMicrotask,reportError,TypeError,alert,0,[object console],false,false,log,0,function,function,,function,true,[object Performance],SyntaxError,TypeError,0,TypeError,TypeError,navigation:timeOrigin:timing,number,0,1,0,,TypeError,false,true,false,true,true,true,true,false"
  );
}

// The parts of a stream give the text of the whole input, wherever a cut is.
#[test]
fn text_decoder_streams_join_cut_characters() {
  let page = JsContext::new(LightJs::load().unwrap(), Rc::default(), Role::Main).unwrap();
  let script = r#"
    (() => {
      const valid = [...new TextEncoder().encode('\ufeffa\u00e9\u4e2d b\u{1f600}\0\ufeffz')], broken = [0x61, 0xe2, 0x82, 0x62, 0xff, 0xf0, 0x9f, 0x98, 0x63, 0xed, 0xa0, 0x80, 0xc3], fails = [];
      for (const list of [valid, broken]) for (const ignoreBOM of [false, true]) {
        const bytes = new Uint8Array(list), whole = new TextDecoder('utf-8', { ignoreBOM }).decode(bytes);
        for (let i = 0; i <= bytes.length; i++) for (let j = i; j <= bytes.length; j++) {
          const decoder = new TextDecoder('utf-8', { ignoreBOM }), parts = [bytes.subarray(0, i), bytes.subarray(i, j), bytes.slice(j).buffer];
          const text = parts.map(part => decoder.decode(part, { stream: true })).join('') + decoder.decode();
          if (text !== whole || decoder.decode(bytes) !== whole) fails.push([i, j, text]);
        }
      }
      const strict = new TextDecoder('utf-8', { fatal: true }), result = [strict.decode(new Uint8Array([0xe2, 0x82]), { stream: true }).length, strict.decode(new Uint8Array([0xac, 0x61]), { stream: true })];
      for (const part of [[0xff, 0x61], [0xe2]]) try { strict.decode(new Uint8Array(part)); } catch (error) { result.push(error.name); }
      return JSON.stringify([fails, ...result, strict.decode(new Uint8Array([0x62]))]);
    })()"#;
  assert_eq!(
    page.eval(script, "test").unwrap(),
    r#"[[],0,"€a","TypeError","TypeError","b"]"#
  );
}
