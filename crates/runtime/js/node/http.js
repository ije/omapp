globalThis.__omappHTTP = (stream, EventEmitter, net, installHTTPS, { typeError, rangeError }) => {
  const STATUS_CODES={100:'Continue',101:'Switching Protocols',102:'Processing',103:'Early Hints',200:'OK',201:'Created',202:'Accepted',203:'Non-Authoritative Information',204:'No Content',205:'Reset Content',206:'Partial Content',207:'Multi-Status',208:'Already Reported',226:'IM Used',300:'Multiple Choices',301:'Moved Permanently',302:'Found',303:'See Other',304:'Not Modified',305:'Use Proxy',307:'Temporary Redirect',308:'Permanent Redirect',400:'Bad Request',401:'Unauthorized',402:'Payment Required',403:'Forbidden',404:'Not Found',405:'Method Not Allowed',406:'Not Acceptable',407:'Proxy Authentication Required',408:'Request Timeout',409:'Conflict',410:'Gone',411:'Length Required',412:'Precondition Failed',413:'Payload Too Large',414:'URI Too Long',415:'Unsupported Media Type',416:'Range Not Satisfiable',417:'Expectation Failed',418:"I'm a Teapot",421:'Misdirected Request',422:'Unprocessable Entity',423:'Locked',424:'Failed Dependency',425:'Too Early',426:'Upgrade Required',428:'Precondition Required',429:'Too Many Requests',431:'Request Header Fields Too Large',451:'Unavailable For Legal Reasons',500:'Internal Server Error',501:'Not Implemented',502:'Bad Gateway',503:'Service Unavailable',504:'Gateway Timeout',505:'HTTP Version Not Supported',506:'Variant Also Negotiates',507:'Insufficient Storage',508:'Loop Detected',509:'Bandwidth Limit Exceeded',510:'Not Extended',511:'Network Authentication Required'};
  const METHODS=['ACL','BIND','CHECKOUT','CONNECT','COPY','DELETE','GET','HEAD','LINK','LOCK','M-SEARCH','MERGE','MKACTIVITY','MKCALENDAR','MKCOL','MOVE','NOTIFY','OPTIONS','PATCH','POST','PROPFIND','PROPPATCH','PURGE','PUT','QUERY','REBIND','REPORT','SEARCH','SOURCE','SUBSCRIBE','TRACE','UNBIND','UNLINK','UNLOCK','UNSUBSCRIBE'];
  const fail=(Type,code,message)=>Object.assign(new Type(message),{code});
  const validateHeaderName=(name,label='Header name')=>{if(typeof name!=='string'||!/^[\^_`a-zA-Z\-0-9!#$%&'*+.|~]+$/.test(name))throw fail(TypeError,'ERR_INVALID_HTTP_TOKEN',`${label} must be a valid HTTP token ["${name}"]`);};
  const invalidValue=/[^\t\x20-\x7e\x80-\xff]/;
  const validateHeaderValue=(name,value)=>{if(value===undefined)throw fail(TypeError,'ERR_HTTP_INVALID_HEADER_VALUE',`Invalid value "${value}" for header "${name}"`);if(invalidValue.test(value))throw fail(TypeError,'ERR_INVALID_CHAR',`Invalid character in header content ["${name}"]`);};
  const single=new Set(['age','authorization','content-length','content-type','etag','expires','from','host','if-modified-since','if-unmodified-since','last-modified','location','max-forwards','proxy-authorization','referer','retry-after','server','user-agent']);
  const headersOf=(raw,join)=>{const headers={};for(let i=0;i<raw.length;i+=2){const name=raw[i].toLowerCase(),value=raw[i+1];if(name==='set-cookie')(headers[name]??=[]).push(value);else if(!Object.hasOwn(headers,name))headers[name]=value;else if(join||!single.has(name))headers[name]+=(name==='cookie'?'; ':', ')+value;}return headers;};
  const kHeaders=Symbol('kOutHeaders'),maxHeaderSize=16384,token=/^[\^_`a-zA-Z\-0-9!#$%&'*+.|~]+$/,chunkedTE=/(?:^|\W)chunked(?:$|\W)/i;
  const parseError=(code,reason)=>fail(Error,code,'Parse Error: '+reason);
  // llhttp knows the RTSP methods too, and reports the offset of the first byte that no method can have.
  const parserMethods=[...METHODS,'DESCRIBE','ANNOUNCE','SETUP','PLAY','PAUSE','TEARDOWN','GET_PARAMETER','SET_PARAMETER','REDIRECT','RECORD','FLUSH','PRI'];
  const methodError=(text,partial)=>{
    const word=text.split(' ',1)[0];let size=0;
    while(size<word.length&&parserMethods.some(method=>method.startsWith(word.slice(0,size+1))))size++;
    if(size===word.length&&(partial&&!text.includes(' ')||METHODS.includes(word)))return null;
    return Object.assign(parseError('HPE_INVALID_METHOD','Invalid method encountered'),{bytesParsed:size});
  };
  const chunkExtensions=16384,chunkOverflow=()=>parseError('HPE_CHUNK_EXTENSIONS_OVERFLOW','Chunk extensions overflow');
  const headerOverflow=bytesParsed=>Object.assign(parseError('HPE_HEADER_OVERFLOW','Header overflow'),{bytesParsed});
  const headerOptions=(target,{maxHeaderSize:size,uniqueHeaders})=>{
    if(size!==undefined){
      if(typeof size!=='number')throw fail(TypeError,'ERR_INVALID_ARG_TYPE','The "maxHeaderSize" argument must be of type number.');
      if(!Number.isSafeInteger(size)||size<0)throw fail(RangeError,'ERR_OUT_OF_RANGE','The value of "maxHeaderSize" is out of range.');
    }
    target.maxHeaderSize=size;
    if(Array.isArray(uniqueHeaders))target._unique=new Set(uniqueHeaders.map(name=>name.toLowerCase()));
  };
  const distinct=raw=>{
    const headers={__proto__:null};
    for(let i=0;i<raw.length;i+=2)(headers[raw[i].toLowerCase()]??=[]).push(raw[i+1]);
    return headers;
  };
  const headerLines=(name,value,key,unique)=>{
    if(!Array.isArray(value))return `${name}: ${value}\r\n`;
    if(key==='cookie'||unique?.has(key))return `${name}: ${value.join('; ')}\r\n`;
    let lines='';
    for(const part of value)lines+=`${name}: ${part}\r\n`;
    return lines;
  };
  // Content-Length and Transfer-Encoding checks of llhttp, for requests and responses.
  const framing=(raw,{'transfer-encoding':te,'content-length':length})=>{
    // As llhttp, a Transfer-Encoding field after one that ends with chunked is an error of the head.
    let lengths=0,chunkedField=false,repeated=false;
    for(let i=0;i<raw.length;i+=2){const size=raw[i].length;if(size===14&&raw[i].toLowerCase()==='content-length')lengths++;else if(size===17&&raw[i].toLowerCase()==='transfer-encoding'){repeated||=chunkedField;chunkedField=/(?:^|,)[ \t]*chunked[ \t]*$/i.test(raw[i+1]);}}
    if(repeated)return [parseError('HPE_INVALID_TRANSFER_ENCODING','Invalid `Transfer-Encoding` header value'),false];
    const chunked=te!==undefined&&te.split(',').pop().trim().toLowerCase()==='chunked';
    return [lengths>1?parseError('HPE_UNEXPECTED_CONTENT_LENGTH','Duplicate Content-Length'):te!==undefined&&lengths?chunked?parseError('HPE_INVALID_TRANSFER_ENCODING',"Transfer-Encoding can't be present with Content-Length"):parseError('HPE_INVALID_CONTENT_LENGTH',"Content-Length can't be present with Transfer-Encoding"):length!==undefined&&!/^\d+$/.test(length)?parseError('HPE_INVALID_CONTENT_LENGTH','Invalid character in Content-Length'):+length>Number.MAX_SAFE_INTEGER?parseError('HPE_INVALID_CONTENT_LENGTH','Content-Length overflow'):null,chunked];
  };
  // The HTTP/1.x parser of ClientRequest (responses) and Connection (requests). `_start` reads the first line and `_onHead` the end of the head.
  function parse(data){
    if(this._buffer){data=Buffer.concat([this._buffer,data]);this._buffer=null;}
    const limit=(this._server??this).maxHeaderSize||maxHeaderSize;
    let at=0;
    while(at<data.length&&this._state!=='done'){
      const state=this._state;
      if(state==='body'||state==='data'){const size=Math.min(this._left,data.length-at);this._left-=size;if(!this._incoming.push(data.subarray(at,at+size)))this.socket.pause();at+=size;if(!this._left){if(state==='body')this._complete();else this._state='crlf';}continue;}
      const end=data.indexOf(10,at),limited=state==='status'||state==='header';
      // Trailers have a separate wire size limit, including separators and line breaks.
      if(state==='trailers'){
        const size=this._size+(end<0?data.length:end+1)-at;
        if(size>limit)return this._fail(headerOverflow(end<0?data.length:end-1));
        if(end>=0)this._size=size;
      }
      // Count the URL or status text, field names and values, as llhttp does. Bound unfinished lines too.
      if(limited&&end<0&&data.length-at+this._size>=limit){
        const part=data.toString('latin1',at).replace(/\r$/,'');
        const length=state==='status'?(this._server?part.split(' ',2)[1]?.length??0:Math.max(0,part.length-13)):part.replace(/:[ \t]*/,'').length;
        if(this._size+length>=limit||part.length>limit+1024)return this._fail(headerOverflow(data.length));
      }
      if(end<0){
        if(state==='status'&&!this._server&&!'HTTP/'.startsWith(data.toString('latin1',at,at+5)))return this._fail(parseError('HPE_INVALID_CONSTANT','Expected HTTP/, RTSP/ or ICE/'));
        if(state==='status'&&this._server){const error=methodError(data.toString('latin1',at,at+16).replace(/\r$/,''),true);if(error)return this._fail(error);}
        // Chunk extensions have a limit of 16 KB, as in Node.js.
        if(state==='size'&&data.length-at>1024){const ext=data.indexOf(59,at);if(ext<0||ext-at>16)return this._fail(parseError('HPE_INVALID_CHUNK_SIZE','Invalid character in chunk size'));if(data.length-ext>chunkExtensions)return this._fail(chunkOverflow());}
        else if(!limited&&state!=='trailers'&&data.length-at>1024)return this._fail(parseError('HPE_INVALID_CHUNK_SIZE','Invalid character in chunk size'));
        this._buffer=data.subarray(at);return;
      }
      if(end===at||data[end-1]!==13)return this._fail(parseError('HPE_CR_EXPECTED',state==='status'?'Missing expected CR after response line':'Missing expected CR after header value'));
      const line=data.toString('latin1',at,end-1);at=end+1;
      if(state==='status'){
        const error=this._start(line);if(error)return this._fail(error);
        if(line)this._size=(this._message.url??this._message.message).length;
      }
      else if(state==='header'||state==='trailers'){
        if(!line){if(state==='trailers'){this._incoming.trailers=headersOf(this._incoming.rawTrailers);this._complete();}else{const max=((this._server??this).maxHeadersCount||2000)*2;if(this._message.raw.length>max){if(this._server)return this._fail(headerOverflow(at));this._message.raw.length=max;}if(this._onHead(data.subarray(at)))return;}continue;}
        // The insecure parser joins folded lines (obs-fold) to the value before them.
        const lenient=(this._server?._options??this).insecureHTTPParser===true,list=state==='trailers'?this._incoming.rawTrailers:this._message.raw;
        if(line[0]===' '||line[0]==='\t'){if(!lenient||!list.length)return this._fail(parseError('HPE_INVALID_HEADER_TOKEN','Unexpected whitespace after header value'));list[list.length-1]+=' '+line.trim();continue;}
        const colon=line.indexOf(':'),name=line.slice(0,colon),value=line.slice(colon+1).replace(/^[ \t]+|[ \t]+$/g,'');
        if(colon<1||!token.test(name))return this._fail(parseError('HPE_INVALID_HEADER_TOKEN','Invalid header token'));
        if(limited)this._size+=name.length+value.length;
        if((lenient?/[\0\n\r]/:/[\0-\x08\n-\x1f\x7f]/).test(value))return this._fail(value.includes('\r')?parseError('HPE_LF_EXPECTED','Missing expected LF after header value'):parseError('HPE_INVALID_HEADER_TOKEN','Invalid header value char'));
        list.push(name,value);
      }
      else if(state==='size'){if(line.length-line.indexOf(';')>chunkExtensions&&line.includes(';'))return this._fail(chunkOverflow());if(!/^[\da-f]{1,15}(?:;.*)?$/i.test(line))return this._fail(parseError('HPE_INVALID_CHUNK_SIZE','Invalid character in chunk size'));const size=parseInt(line,16);if(size){this._left=size;this._state='data';}else{this._state='trailers';this._size=0;}}
      else{if(line)return this._fail(parseError('HPE_STRICT','Expected LF after chunk data'));this._state='size';}
      if(limited&&this._size>=limit)return this._fail(headerOverflow(end-1));
    }
    if(at<data.length)this._buffer=data.subarray(at);
  }
  class IncomingMessage extends stream.Readable {
    constructor(socket){super({highWaterMark:socket?.readableHighWaterMark});Object.assign(this,{socket,httpVersionMajor:1,httpVersionMinor:1,httpVersion:'1.1',complete:false,aborted:false,headers:{},rawHeaders:[],trailers:{},rawTrailers:[],upgrade:false,url:'',method:null,statusCode:null,statusMessage:null,_body:null,_reader:null,_consuming:false,_dumped:false});}
    get connection(){return this.socket;}set connection(socket){this.socket=socket;}
    get headers(){return this._headers;}set headers(value){this._headers=value;}
    get trailers(){return this._trailers;}set trailers(value){this._trailers=value;}
    // Aborts when the message is destroyed before its end, or when its socket closes before the response finishes.
    get signal(){
      if(!this._controller){
        const controller=this._controller=new AbortController(),socket=this.socket;
        if(this.destroyed&&(!this.readableEnded||!this.complete)||socket?.destroyed&&!this._detached)controller.abort();
        else if(socket&&!this._detached)socket.once('close',this._onClose=()=>this._abortSignal());
      }
      return this._controller.signal;
    }
    _detachSignal(){this._detached=true;if(this._onClose)this.socket?.removeListener('close',this._onClose);this._onClose=null;}
    _abortSignal(){this._detachSignal();this._controller?.abort();}
    setTimeout(ms,callback){if(callback)this.on('timeout',callback);this.socket?.setTimeout(ms);return this;}
    get client(){return this.socket;}
    get headersDistinct(){return distinct(this.rawHeaders);}
    get trailersDistinct(){return distinct(this.rawTrailers);}
    read(size){if(size!==0)this._consuming=true;return super.read(size);}
    _dump(){if(!this._dumped){this._dumped=true;this.removeAllListeners('data');this.resume();}}
    _read(){if(this._resume)return this._resume();if(!this._body){this.complete=true;this.push(null);return;}this._reader??=this._body.getReader();this._reader.read().then(({value,done})=>{if(done){this.complete=true;this.push(null);}else this.push(value);},error=>this.destroy(error?.message==='Request ended'?undefined:error));}
    // As in Node.js, the error reaches only `error` listeners that exist on the next tick.
    _destroy(error,callback){this._reader?.cancel(error).catch(()=>{});if(!this.readableEnded||!this.complete){this.aborted=true;this.emit('aborted');this._abortSignal();}this._abort?.(error);if(error==null&&!this.aborted)callback();else process.nextTick(()=>callback(this.listenerCount('error')?error:undefined));}
  }
  class OutgoingMessage extends stream.Writable {
    constructor(options){super({decodeStrings:false,...options});Object.assign(this,{[kHeaders]:null,sendDate:false,socket:null,shouldKeepAlive:true,useChunkedEncodingByDefault:true,chunkedEncoding:false,_hasBody:true,_header:'',_last:false});}
    get connection(){return this.socket;}set connection(socket){this.socket=socket;}
    // As in Node.js, destroy(error) sets `errored` but emits no 'error'.
    _destroy(error,done){this.socket?.destroy(error);done();}
    get errored(){return this._writableState.errored??undefined;}
    get socket(){return this._socket;}
    // As in Node.js, the message buffers up to the high water mark of its socket.
    set socket(socket){this._socket=socket;if(socket?.writableHighWaterMark)this._writableState.highWaterMark=socket.writableHighWaterMark;}
    get outputSize(){return this.writableLength;}
    get headersSent(){return !!this._header;}
    get finished(){return this.writableEnded;}
    // As in Node.js, it stays true after end() and close.
    get writable(){return this._writable!==false;}set writable(value){this._writable=value;}
    setHeaders(headers){
      if(!(headers instanceof Headers||headers instanceof Map))throw fail(TypeError,'ERR_INVALID_ARG_TYPE','The "headers" argument must be an instance of Headers or Map');
      const cookies=headers instanceof Headers?headers.getSetCookie():[];
      for(const[name,value]of headers)if(!cookies.length||name.toLowerCase()!=='set-cookie')this.setHeader(name,value);
      if(cookies.length)this.setHeader('set-cookie',cookies);
      return this;
    }
    addTrailers(headers){
      this._trailer='';
      for(const[name,value]of Array.isArray(headers)?headers:Object.entries(headers)){
        validateHeaderName(name,'Trailer name');validateHeaderValue(name,value);
        this._trailer+=headerLines(name,value,name.toLowerCase(),this._unique);
      }
    }
    setHeader(name,value){if(this._header)throw fail(Error,'ERR_HTTP_HEADERS_SENT','Cannot set headers after they are sent to the client');validateHeaderName(name);validateHeaderValue(name,value);(this[kHeaders]??={__proto__:null})[name.toLowerCase()]=[name,value];return this;}
    appendHeader(name,value){const previous=this[kHeaders]?.[String(name).toLowerCase()];return previous?this.setHeader(previous[0],[...[previous[1]].flat(),...[value].flat()]):this.setHeader(name,value);}
    getHeader(name){if(typeof name!=='string')throw typeError('name','of type string',name);return this[kHeaders]?.[name.toLowerCase()]?.[1];}
    getHeaders(){const headers={__proto__:null};for(const key in this[kHeaders])headers[key]=this[kHeaders][key][1];return headers;}
    getHeaderNames(){return Object.keys(this[kHeaders]??{});}
    getRawHeaderNames(){return Object.values(this[kHeaders]??{}).map(([name])=>name);}
    hasHeader(name){if(typeof name!=='string')throw typeError('name','of type string',name);return !!this[kHeaders]?.[name.toLowerCase()];}
    removeHeader(name){if(typeof name!=='string')throw typeError('name','of type string',name);if(this._header)throw fail(Error,'ERR_HTTP_HEADERS_SENT','Cannot remove headers after they are sent to the client');const key=name.toLowerCase();(this._removed??={})[key]=true;if(this[kHeaders])delete this[kHeaders][key];}
    // Headers as an object, a flat list of names and values, or a list of pairs.
    _add(headers){
      if(!Array.isArray(headers)){if(headers)for(const name of Object.keys(headers))this.setHeader(name,headers[name]);return;}
      if(Array.isArray(headers[0]))headers=headers.flat();else if(headers.length%2)throw fail(TypeError,'ERR_INVALID_ARG_VALUE',`The argument 'headers' is invalid. Received ${headers}`);
      for(let i=0;i<headers.length;i+=2)this.removeHeader(headers[i]);
      for(let i=0;i<headers.length;i+=2)this.appendHeader(headers[i],headers[i+1]);
    }
    setTimeout(ms,callback){if(callback)this.on('timeout',callback);if(this.socket)this.socket.setTimeout(ms);else this.once('socket',socket=>socket.setTimeout(ms));return this;}
    _webHeaders(){const headers=new Headers();for(const key in this[kHeaders]){const[name,value]=this[kHeaders][key];for(const part of Array.isArray(value)?value:[value])headers.append(name,String(part));}return headers;}
    // The head as in Node.js: the headers as set, then Date, Connection, Keep-Alive and the framing headers it chose.
    _head(){
      if(this._header)return this._header;
      let head=this._first();
      // A request with a list of headers sends them in its order.
      if(this._raw)for(let i=0;i<this._raw.length;i+=2)head+=headerLines(this._raw[i],this._raw[i+1],this._raw[i].toLowerCase(),this._unique);
      else for(const key in this[kHeaders]){const[name,value]=this[kHeaders][key];head+=headerLines(name,value,key,this._unique);}
      const has=key=>!!this[kHeaders]?.[key],connection=this.getHeader('connection'),te=this.getHeader('transfer-encoding'),removed=this._removed??{};
      if(this.sendDate&&!removed.date&&!has('date'))head+=`Date: ${new Date().toUTCString()}\r\n`;
      if(te!==undefined)this.chunkedEncoding=chunkedTE.test(te);
      // A 204 or 304 response gets no zero chunk, and the connection closes.
      if(this.chunkedEncoding&&(this.statusCode===204||this.statusCode===304)){this.chunkedEncoding=false;this.shouldKeepAlive=false;}
      if(this._defaults===false){}
      else if(connection!==undefined){if(/close/i.test(connection)){this._last=true;this.shouldKeepAlive=false;}else this.shouldKeepAlive=true;}
      else if(removed.connection)this._last=!this.shouldKeepAlive;
      else if(this.shouldKeepAlive&&(has('content-length')||this.useChunkedEncodingByDefault||this.agent)){if(this.maxRequestsOnConnectionReached)head+='Connection: close\r\n';else{head+='Connection: keep-alive\r\n';if(this._keepAlive&&!has('keep-alive'))head+=`Keep-Alive: timeout=${Math.floor(this._keepAlive/1000)}${this._maxRequests?`, max=${this._maxRequests}`:''}\r\n`;}}
      else{this._last=true;head+='Connection: close\r\n';}
      if(te===undefined&&!has('content-length')&&this._hasBody&&this._defaults!==false){
        if(!this.useChunkedEncodingByDefault)this._last=true;
        else if(!has('trailer')&&!removed['content-length']&&this._length!==undefined)head+=`Content-Length: ${this._length}\r\n`;
        else if(!removed['transfer-encoding']){head+='Transfer-Encoding: chunked\r\n';this.chunkedEncoding=true;}
        else this._last=true;
      }
      if(!this.chunkedEncoding&&has('trailer'))throw fail(Error,'ERR_HTTP_TRAILER_INVALID','Trailers are invalid with this transfer encoding');
      return this._header=head+'\r\n';
    }
    flushHeaders(){if(!this._header)this._implicitHeader();if(this.socket)this._send();}
    // Writes raw bytes, after the head if it has not gone out yet.
    // As in Node.js, writes to a destroyed socket are dropped: its close event ends the message.
    _send(data='',encoding='latin1',callback){if(this.socket.destroyed)return false;const head=this._sent?'':this._header;this._sent=true;return head||data.length?this.socket.write(head+data,encoding,callback):true;}
    write(chunk,encoding,callback){
      if(typeof encoding==='function'){callback=encoding;encoding=undefined;}
      // A write in the same turn as end() also emits an error. Later writes only fail the callback.
      if(this.writableEnded){const error=fail(Error,'ERR_STREAM_WRITE_AFTER_END','write after end');const live=this._ending&&!this._late&&!this.destroyed;process.nextTick(()=>{callback?.(error);if(live)this.emit('error',error);});return false;}
      if(!this._header&&!this.destroyed)this._implicitHeader();
      this._count(chunk,encoding,false);
      // As in Node.js, the writes of one tick leave as one chunk, with the head, in one socket write.
      if(this.socket&&!this._writableState.corked&&!this.destroyed){this.cork();process.nextTick(()=>this.uncork());}
      return super.write(chunk,encoding,callback);
    }
    end(chunk,encoding,callback){
      if(typeof chunk==='function'){callback=chunk;chunk=null;}else if(typeof encoding==='function'){callback=encoding;encoding=null;}
      if(this.writableEnded){if(chunk)this.write(chunk,encoding,callback);else if(callback)if(this.writableFinished)process.nextTick(callback,fail(Error,'ERR_STREAM_ALREADY_FINISHED','Cannot call end after a stream was finished'));else this.once('finish',()=>callback(null));return this;}
      if(!this._header){this._length=chunk==null?0:typeof chunk==='string'?Buffer.byteLength(chunk,encoding||'utf8'):chunk.byteLength;this._implicitHeader();}
      this._count(chunk,encoding,true);this._ending=true;if(this.req)process.nextTick(()=>{this._late=true;});
      super.end(chunk,encoding,callback);return this;
    }
    // The checks of `strictContentLength` and `rejectNonStandardBodyWrites`.
    _count(chunk,encoding,end){
      if(!this.strictContentLength&&(this._hasBody||!this._rejectBody))return;
      const size=chunk==null?0:typeof chunk==='string'?Buffer.byteLength(chunk,encoding||'utf8'):chunk.byteLength;
      if(!this._hasBody){if(size)throw fail(Error,'ERR_HTTP_BODY_NOT_ALLOWED','Adding content for this request method or response status is not allowed.');return;}
      if(!this.hasHeader('content-length'))return;
      const total=(this._bytes??0)+size,expected=+this.getHeader('content-length');
      if(total>expected||end&&total!==expected)throw fail(Error,'ERR_HTTP_CONTENT_LENGTH_MISMATCH',`Response body's content-length of ${total} byte(s) does not match the content-length of ${expected} byte(s) set in header`);
      this._bytes=total;
    }
    _write(chunk,encoding,done){
      const socket=this.socket;
      if(!socket){this._waiting=()=>this._write(chunk,encoding,done);return;}
      if(socket.destroyed)return;
      if(!this._hasBody)chunk='';
      const size=typeof chunk==='string'?Buffer.byteLength(chunk,encoding):chunk.length,chunked=this.chunkedEncoding&&size>0;let head=this._sent?'':this._header,ready=true;this._sent=true;
      if(chunked)head+=size.toString(16)+'\r\n';
      // The last chunk of end() goes out with the end of the body, as in Node.js.
      const tail=chunked?this._ending&&this.writableLength===chunk.length?(this._tailed=true,`\r\n0\r\n${this._trailer??''}\r\n`):'\r\n':'';
      // A write callback can close the socket, and 'finish' waits for the last chunk. Run them only after the bytes have gone out.
      const sent=size&&(this._writableState.writecb||this._tailed)?done:undefined;
      socket.cork();
      if(typeof chunk==='string'&&(encoding==='latin1'||encoding==='utf8'&&!/[^\0-\x7f]/.test(head)))ready=socket.write(head+chunk+tail,encoding,sent);
      else{
        if(head)ready=socket.write(head,'latin1');
        if(chunk.length)ready=socket.write(chunk,encoding,tail?undefined:sent);
        if(tail)ready=socket.write(tail,'latin1',sent);
      }
      socket.uncork();
      if(sent)return;
      if(ready)done();else socket.once('drain',done);
    }
    _writev(chunks,done){
      const socket=this.socket;
      if(!socket){this._waiting=()=>this._writev(chunks,done);return;}
      if(socket.destroyed)return;
      const parts=this._hasBody?chunks.map(({chunk,encoding})=>typeof chunk==='string'?Buffer.from(chunk,encoding):chunk):[];
      let size=0;for(const part of parts)size+=part.length;
      const chunked=this.chunkedEncoding&&size>0;let head=this._sent?'':this._header;this._sent=true;
      if(chunked)head+=size.toString(16)+'\r\n';
      const tail=chunked?this._ending?(this._tailed=true,`\r\n0\r\n${this._trailer??''}\r\n`):'\r\n':'';
      const sent=size&&(!this._writableState.allNoop||this._tailed)?done:undefined;
      const ready=socket.write(Buffer.concat([Buffer.from(head,'latin1'),...parts,Buffer.from(tail,'latin1')]),undefined,sent);
      if(sent)return;
      if(ready)done();else socket.once('drain',done);
    }
    _final(done){
      if(!this.socket){this._waiting=()=>this._final(done);return;}
      if(this.socket.destroyed)return;
      const tail=this._hasBody&&this.chunkedEncoding&&!this._tailed?`0\r\n${this._trailer??''}\r\n`:'';
      // Wait for the socket before reporting finish. A peer can close while the last write is pending.
      if(tail||!this._sent||!this._header){
        const head=this._sent?'':this._header;this._sent=true;
        this.socket.write(head+tail,'latin1',done);
      }else done();
    }
  }
  const linkValue=/^(?:<[^>\r\n]*>)(?:\s*;\s*[^;"\s]+(?:=(")?[^;"\s]*\1)?)*$/;
  class ServerResponse extends OutgoingMessage {
    constructor(req,options){super(options);Object.assign(this,{req,statusCode:200,statusMessage:undefined,sendDate:true,_hasBody:req?.method!=='HEAD'});}
    writeHead(statusCode,statusMessage,headers){
      if(this._header)throw fail(Error,'ERR_HTTP_HEADERS_SENT','Cannot write headers after they are sent to the client');
      const code=statusCode|0;if(code<100||code>999)throw fail(RangeError,'ERR_HTTP_INVALID_STATUS_CODE',`Invalid status code: ${typeof statusCode==='object'&&statusCode?JSON.stringify(statusCode):statusCode}`);
      if(typeof statusMessage==='string')this.statusMessage=statusMessage;else{this.statusMessage||=STATUS_CODES[code]||'unknown';headers??=statusMessage;}
      if(/[^\t\x20-\x7e\x80-\xff]/.test(this.statusMessage))throw fail(TypeError,'ERR_INVALID_CHAR','Invalid character in statusMessage');
      this.statusCode=code;this._add(headers);
      if(code===204||code===304||code<200)this._hasBody=false;
      // A client that waits for 100 Continue may send the body anyway.
      if(this._expectContinue&&!this._sent100)this.shouldKeepAlive=false;
      this._head();return this;
    }
    _first(){return `HTTP/1.1 ${this.statusCode} ${this.statusMessage}\r\n`;}
    _implicitHeader(){this.writeHead(this.statusCode);}
    // A 1xx response before the final one. Headers are an object, a flat list of names and values, or a list of pairs.
    writeInformation(statusCode,headers,callback){
      if(this._header)throw fail(Error,'ERR_HTTP_HEADERS_SENT','Cannot write headers after they are sent to the client');
      if(typeof statusCode!=='number')throw typeError('statusCode','of type number',statusCode);
      if(!Number.isInteger(statusCode))throw rangeError('statusCode','an integer',statusCode);
      if(statusCode<100||statusCode>199)throw rangeError('statusCode','>= 100 && <= 199',statusCode);
      if(statusCode===101)throw fail(RangeError,'ERR_HTTP_INVALID_STATUS_CODE','Invalid status code: 101');
      let head=`HTTP/1.1 ${statusCode} ${STATUS_CODES[statusCode]||'unknown'}\r\n`;
      const line=(name,value)=>{validateHeaderName(name);validateHeaderValue(name,value);head+=`${name}: ${value}\r\n`;};
      if(Array.isArray(headers)){
        if(Array.isArray(headers[0]))for(const[name,value]of headers)line(name,value);
        else{if(headers.length%2)throw fail(TypeError,'ERR_INVALID_ARG_VALUE',`The argument 'headers' is invalid. Received ${headers}`);for(let i=0;i<headers.length;i+=2)line(headers[i],headers[i+1]);}
      }
      else if(headers!=null){if(typeof headers!=='object')throw typeError('headers','of type object',headers);for(const key of Object.keys(headers))line(key,headers[key]);}
      return this.socket.write(head+'\r\n','latin1',callback);
    }
    writeContinue(callback){this.writeInformation(100,null,callback);this._sent100=true;}
    writeProcessing(callback){this.writeInformation(102,null,callback);}
    writeEarlyHints(hints,callback){
      if(typeof hints!=='object'||hints===null)throw typeError('hints','of type object',hints);
      if(hints.link==null)return;
      const links=[hints.link].flat();if(!links.every(link=>typeof link==='string'&&linkValue.test(link)))throw fail(TypeError,'ERR_INVALID_ARG_VALUE',`The argument 'hints' must be an array or string of format "</styles.css>; rel=preload; as=style". Received ${hints.link}`);
      if(!links.length)return;
      const headers={__proto__:null,Link:links.join(', ')};for(const key of Object.keys(hints))if(key!=='link')headers[key]=hints[key];
      this.writeInformation(103,headers,callback);
    }
    assignSocket(socket){if(socket._httpMessage)throw fail(Error,'ERR_HTTP_SOCKET_ASSIGNED','Socket already assigned');socket._httpMessage=this;this.socket=socket;this.emit('socket',socket);const waiting=this._waiting;this._waiting=null;waiting?.();}
    detachSocket(socket){if(socket._httpMessage===this)socket._httpMessage=null;this.socket=null;}
    _destroy(error,done){if(!this.writableFinished||error)this.socket?.destroy(error);done();}
  }
  Object.assign(ServerResponse.prototype,{statusCode:200,statusMessage:undefined});
  // The socket of an upgrade whose request has a body. Its data starts after the body.
  class UpgradeStream extends stream.Duplex {
    constructor(socket,req){
      super({allowHalfOpen:socket.allowHalfOpen});this._socket=socket;this._req=req;
      socket.on('error',error=>this.destroy(error));socket.on('close',()=>this.destroy());this.on('close',()=>socket.destroy());
      socket.on('end',()=>{this.push(null);if(!this.readableLength)this.resume();});
    }
    requestBodyCompleted(head){
      this._req=null;
      if(head?.length&&!this.push(head))this._socket.pause();
      this._socket.on('data',data=>{if(!this.push(data))this._socket.pause();});
    }
    _read(){this._req?.resume();this._socket.resume();}
    _final(callback){this._socket.end(callback);}
    _write(chunk,encoding,callback){this._socket.write(chunk,encoding,callback);}
    _destroy(error,callback){this._socket.destroy(error);callback(error);}
  }
  // The state of one connection of a server: the request it parses and the response that it waits for.
  const socketEncoding=()=>{throw fail(Error,'ERR_HTTP_SOCKET_ENCODING','Changing the socket encoding is not allowed per RFC7230 Section 3.');};
  class Connection {
    constructor(server,socket){
      Object.assign(this,{_server:server,socket,_state:'status',_size:0,_buffer:null,_left:0,_incoming:null,_res:null,_queue:[],_since:Date.now(),_kept:false,_requests:0});
      server._add(this);
      socket.setEncoding=socketEncoding;
      this._listeners={
        data:data=>{this._since||=Date.now();this._data=data;if(this._error)this.destroy(parseError(this._error.code,this._error.message.slice(13)));else this._parse(data);this._data=null;if(this._upgrade&&this._state==='done')this._upgraded();
          // A pipelined request that starts in the same chunk gets its own timeouts.
          else if(!this._since&&this._state!=='done'&&(this._state!=='status'||this._buffer))this._since=Date.now();},
        end:()=>{if(!this._error&&(this._state!=='status'||this._buffer))return this.destroy(parseError('HPE_INVALID_EOF_STATE','Invalid EOF state'));if(socket.writable)socket.end();},
        error:error=>this.destroy(error),
        close:()=>{server._remove(this);this._state='done';const req=this._incoming;if(req&&(!req.complete||this._res))req.destroy(fail(Error,'ECONNRESET','aborted'));for(const res of [this._res,...this._queue])if(res&&!res.writableFinished)res.destroy();},
        timeout:()=>{const req=this._incoming,res=this._res,read=req&&!req.complete&&req.emit('timeout',socket),wrote=res?.emit('timeout',socket);if(!server.emit('timeout',socket)&&!read&&!wrote)socket.destroy();},
      };
      for(const name in this._listeners)socket.on(name,this._listeners[name]);
      if(server.timeout)socket.setTimeout?.(server.timeout);
    }
    _start(line){
      if(!line)return;
      const[,method,url,minor]=/^(\S+) (\S+) HTTP\/1\.([01])$/.exec(line)??[];
      if(!METHODS.includes(method))return methodError(line)??parseError('HPE_INVALID_VERSION','Invalid HTTP version');
      if(!url)return parseError('HPE_INVALID_VERSION','Invalid HTTP version');
      this._message={minor:+minor,method,url,raw:[]};this._state='header';
    }
    _onHead(rest){
      const{minor,method,url,raw}=this._message,server=this._server,socket=this.socket,headers=headersOf(raw,server._options.joinDuplicateHeaders);
      const req=this._incoming=Object.assign(new server._IncomingMessage(socket),{httpVersionMinor:minor,httpVersion:'1.'+minor,method,url,headers,rawHeaders:raw});
      this._state='status';this._size=0;
      const[error,chunked]=framing(raw,headers);
      if(error){this.destroy(error);return true;}
      socket.ref?.();if(this._kept){this._kept=false;socket.setTimeout(server.timeout);}
      if(method==='CONNECT'||headers.upgrade!==undefined&&/(?:^|\W)upgrade(?:$|\W)/i.test(headers.connection)&&server.shouldUpgradeCallback(req)){
        const event=method==='CONNECT'?'connect':'upgrade';req.upgrade=true;
        // A request with a body gets a stream that gives the bytes after the body, once the body is read.
        if(chunked||+(headers['content-length']??0)>0){
          if(!server.listenerCount(event)){socket.destroy();return true;}
          this._upgrade=new UpgradeStream(socket,req);
          req._resume=()=>socket.resume();req._abort=()=>{if(!req.complete)socket.destroy();};
          if(chunked)this._state='size';else{this._left=+headers['content-length'];this._state='body';}
          socket.readableFlowing=null;server.emit(event,req,this._upgrade,Buffer.alloc(0));
          return false;
        }
        for(const name in this._listeners)socket.removeListener(name,this._listeners[name]);
        server._remove(this);this._state='done';socket.readableFlowing=null;socket.parser=null;req.complete=true;req.push(null);
        if(server.listenerCount(event))server.emit(event,req,socket,rest);else socket.destroy();
        return true;
      }
      const res=new server._ServerResponse(req);
      res._unique=server._unique;
      res.shouldKeepAlive=minor?!/(?:^|\W)close(?:$|\W)/i.test(headers.connection??''):/keep-alive/i.test(headers.connection??'');
      if(!minor)res.useChunkedEncodingByDefault=chunkedTE.test(headers.te??'');
      res._keepAlive=server.keepAliveTimeout;res._maxRequests=server.maxRequestsPerSocket;res._rejectBody=server._options.rejectNonStandardBodyWrites;
      if(server.maxRequestsPerSocket>0)res.maxRequestsOnConnectionReached=server.maxRequestsPerSocket<=++this._requests;
      // Responses to pipelined requests wait for a socket, in order.
      if(this._res)this._queue.push(res);else{this._res=res;res.assignSocket(socket);}
      req._resume=()=>socket.resume();req._abort=()=>{if(!req.complete)req.socket?.destroy();};
      res.once('finish',()=>{
        req._detachSignal();if(!req._consuming)req._dump();
        res.detachSocket(socket);this._res=this._queue.shift()??null;
        if(res._last||server._closing&&!server.listening&&!this._res){
          // More data can arrive before the socket finishes closing.
          socket.removeListener('data',this._listeners.data);
          socket.removeListener('end',this._listeners.end);
          return socket.end(()=>socket.destroy());
        }
        if(this._res)return this._res.assignSocket(socket);
        // An idle connection does not keep the process alive, like the free sockets of an Agent.
        socket.unref?.();if(server.keepAliveTimeout&&socket.setTimeout){socket.setTimeout(server.keepAliveTimeout+server.keepAliveTimeoutBuffer);this._kept=true;}
      });
      if(chunked)this._state='size';else{this._left=+(headers['content-length']??0);this._state='body';}
      // As in Node.js, optimizeEmptyRequests gives a request without body headers as ended and dumped.
      if(server._options.optimizeEmptyRequests&&headers['content-length']===undefined&&headers['transfer-encoding']===undefined){req._dumped=req.complete=true;Object.assign(req._readableState,{ended:true,endEmitted:true,destroyed:true,closed:true,closeEmitted:true});}
      if(server.maxRequestsPerSocket>0&&this._requests>server.maxRequestsPerSocket){server.emit('dropRequest',req,socket);res.writeHead(503);res.end();}
      else if(minor&&server.requireHostHeader&&headers.host===undefined){res.writeHead(400,['Connection','close']);res.end();}
      else if(headers.expect!==undefined&&minor){
        if(/^100-continue$/i.test(headers.expect)){res._expectContinue=true;if(server.listenerCount('checkContinue'))server.emit('checkContinue',req,res);else{res.writeContinue();server.emit('request',req,res);}}
        else if(server.listenerCount('checkExpectation'))server.emit('checkExpectation',req,res);else{res.writeHead(417);res.end();}
      }
      else server.emit('request',req,res);
      // As in llhttp, this error comes after the head, so the request is emitted first.
      if(headers['transfer-encoding']!==undefined&&!chunked){this.destroy(parseError('HPE_INVALID_TRANSFER_ENCODING','Request has invalid `Transfer-Encoding`'));return true;}
      if(this._state==='body'&&!this._left)this._complete();
      return false;
    }
    _complete(){const req=this._incoming;this._since=this._size=0;req.complete=true;if(!req._dumped||!req._readableState.ended)req.push(null);if(this._state!=='done')this._state=this._upgrade?'done':'status';}
    _upgraded(){
      const socket=this.socket,rest=this._buffer;this._buffer=null;
      for(const name in this._listeners)socket.removeListener(name,this._listeners[name]);
      this._server._remove(this);this._upgrade.requestBodyCompleted(rest);this._upgrade=null;
    }
    // A client error: a parse error, a timeout or an error of the socket.
    destroy(error){
      const socket=this.socket;this._since=0;this._state='done';
      if(error.code?.startsWith('HPE_')){this._error=error;if(this._data)error.rawPacket=this._data;}
      socket.removeListener('error',this._listeners.error);if(!socket.listenerCount('error'))socket.on('error',()=>{});
      if(this._server.emit('clientError',error,socket))return;
      if(socket.writable&&!this._res?._sent)socket.end(`HTTP/1.1 ${error.code==='HPE_HEADER_OVERFLOW'?'431 Request Header Fields Too Large':error.code==='HPE_CHUNK_EXTENSIONS_OVERFLOW'?'413 Payload Too Large':error.code==='ERR_HTTP_REQUEST_TIMEOUT'?'408 Request Timeout':'400 Bad Request'}\r\nConnection: close\r\n\r\n`,()=>socket.destroy(error));
      else socket.destroy(error);
    }
  }
  Connection.prototype._parse=parse;
  Connection.prototype._fail=Connection.prototype.destroy;
  // HTTP servers and HTTPS servers, which are TLS servers.
  const serverOf=Base=>class Server extends Base {
    constructor(options,listener){
      if(typeof options==='function'){listener=options;options={};}
      options??={};
      if(typeof options!=='object'||Array.isArray(options))throw typeError('options','of type object',options);
      const requestTimeout=options.requestTimeout??300000,headersTimeout=options.headersTimeout??Math.min(60000,requestTimeout);
      if(requestTimeout>0&&headersTimeout>requestTimeout)throw fail(RangeError,'ERR_OUT_OF_RANGE',`The value of "headersTimeout" is out of range. It must be <= requestTimeout. Received ${headersTimeout}`);
      if(options.optimizeEmptyRequests!==undefined&&typeof options.optimizeEmptyRequests!=='boolean')throw typeError('options.optimizeEmptyRequests','of type boolean',options.optimizeEmptyRequests);
      if(options.shouldUpgradeCallback!==undefined&&typeof options.shouldUpgradeCallback!=='function')throw typeError('options.shouldUpgradeCallback','of type function',options.shouldUpgradeCallback);
      super({allowHalfOpen:true,...options});
      headerOptions(this,options);
      Object.assign(this,{timeout:0,keepAliveTimeout:options.keepAliveTimeout??5000,keepAliveTimeoutBuffer:options.keepAliveTimeoutBuffer??1000,headersTimeout,requestTimeout,connectionsCheckingInterval:options.connectionsCheckingInterval??30000,maxHeadersCount:null,maxRequestsPerSocket:0,requireHostHeader:options.requireHostHeader??true,_active:new Set(),_IncomingMessage:options.IncomingMessage||IncomingMessage,shouldUpgradeCallback:options.shouldUpgradeCallback??function(){return this.listenerCount('upgrade')>0;},_ServerResponse:options.ServerResponse||ServerResponse});
      this.on(this._tls?'secureConnection':'connection',socket=>new Connection(this,socket));
      if(listener)this.on('request',listener);
    }
    // The check of the request timeouts runs only while the server has connections.
    _add(connection){if(!this._check)this._check=setInterval(()=>{const now=Date.now();for(const connection of this._active)if(connection._since&&(this.headersTimeout&&(connection._state==='status'||connection._state==='header')&&now-connection._since>this.headersTimeout||this.requestTimeout&&now-connection._since>this.requestTimeout))connection.destroy(fail(Error,'ERR_HTTP_REQUEST_TIMEOUT','Request timeout'));},this.connectionsCheckingInterval).unref();this._active.add(connection);}
    _remove(connection){if(this._active.delete(connection)&&!this._active.size){clearInterval(this._check);this._check=null;}}
    // As in Node.js, a rejected async request handler answers 500 when it can.
    [EventEmitter.captureRejectionSymbol](error,event,...args){
      if(event!=='request')return super[EventEmitter.captureRejectionSymbol]?super[EventEmitter.captureRejectionSymbol](error,event,...args):this.emit('error',error);
      const res=args[1];
      if(res.headersSent||res.writableEnded)return res.destroy();
      for(const name of res.getHeaderNames())res.removeHeader(name);
      res.statusCode=500;res.end(STATUS_CODES[500]);
    }
    close(callback){clearInterval(this._check);this._check=null;this._closing=true;super.close(callback);this.closeIdleConnections();return this;}
    closeAllConnections(){for(const connection of this._active)connection.socket.destroy();}
    // A finished response can still be in the socket, so that socket ends after its writes.
    closeIdleConnections(){for(const{_state,_buffer,_res,socket}of this._active)if(_state==='status'&&!_buffer&&!_res)if(socket.writableLength)socket.end(()=>socket.destroy());else socket.destroy();}
    setTimeout(ms,callback){this.timeout=ms;if(callback)this.on('timeout',callback);return this;}
  };
  const Server=serverOf(net.api.Server),SecureServer=serverOf(net.tls.Server);
  const noBody=new Set(['GET','HEAD','DELETE','OPTIONS','TRACE','CONNECT']);
  const remove=(lists,name,item)=>{const at=lists[name]?.indexOf(item)??-1;if(at>=0){lists[name].splice(at,1);if(!lists[name].length)delete lists[name];}};
  const duration=(ms,name)=>{if(typeof ms!=='number')throw typeError(name,'of type number',ms);if(ms<0||!Number.isFinite(ms))throw rangeError(name,'a non-negative finite number',ms);return ms;};
  // Socket listeners shared by all requests, as in Node.js: tests compare them.
  const freeSocketError=function(){this.destroy();this.emit('agentRemove');};
  const emitRequestTimeout=function(){this._httpMessage?.emit('timeout');};
  const responseOnTimeout=function(){this._httpMessage?.res?.emit('timeout');};
  const setRequestSocket=(agent,req,socket)=>{req.onSocket(socket);if(req.timeout!==undefined&&req.timeout!==(agent.options.timeout||0))socket.setTimeout(req.timeout);};
  // The TLS server name: the host of the Host header, and none for an IP address.
  const serverName=(options,req)=>{
    if(options.servername||options.servername==='')return;
    let name=options.host;const header=req._raw?undefined:req.getHeader('host');
    if(header){if(typeof header!=='string')throw typeError('options.headers.host','of type string',header);const end=header.indexOf(']');name=header[0]!=='['?header.split(':',1)[0]:end<0?header:header.slice(1,end);}
    options.servername=net.api.isIP(name)?'':name;
  };
  class Agent extends EventEmitter {
    constructor(options){
      super();
      // As in Node.js, the first 'keylog' listener makes the sockets forward their 'keylog' events.
      const keylog=name=>{
        if(name!=='keylog')return;
        this.removeListener('newListener',keylog);const agent=this;
        this._onKeylog=function(line){agent.emit('keylog',line,this);};
        for(const set of [this.freeSockets,this.sockets])for(const key in set)for(const socket of set[key])socket.on('keylog',this._onKeylog);
      };
      this.on('newListener',keylog);
      const o=this.options={__proto__:null,...options},buffer=o.agentKeepAliveTimeoutBuffer;
      if(o.noDelay===undefined)o.noDelay=true;
      o.path=null;
      Object.assign(this,{defaultPort:o.defaultPort||80,protocol:o.protocol||'http:',requests:{__proto__:null},sockets:{__proto__:null},freeSockets:{__proto__:null},keepAliveMsecs:o.keepAliveMsecs||1000,keepAlive:o.keepAlive||false,maxSockets:o.maxSockets||Agent.defaultMaxSockets,maxFreeSockets:o.maxFreeSockets||256,scheduling:o.scheduling||'lifo',maxTotalSockets:o.maxTotalSockets??Infinity,totalSocketCount:0,agentKeepAliveTimeoutBuffer:typeof buffer==='number'&&buffer>=0&&Number.isFinite(buffer)?buffer:1000});
      if(this.scheduling!=='fifo'&&this.scheduling!=='lifo')throw fail(TypeError,'ERR_INVALID_ARG_VALUE',`The argument 'scheduling' must be one of: 'fifo', 'lifo'. Received '${this.scheduling}'`);
      if(o.maxTotalSockets!==undefined){if(typeof o.maxTotalSockets!=='number')throw typeError('maxTotalSockets','of type number',o.maxTotalSockets);if(!(o.maxTotalSockets>=1))throw rangeError('maxTotalSockets','>= 1',o.maxTotalSockets);}
      this.on('free',(socket,options)=>{
        const name=this.getName(options);
        if(!socket.writable)return socket.destroy();
        const requests=this.requests[name];
        if(requests?.length){if(socket.readableLength)return socket.destroy();const req=requests.shift();if(!requests.length)delete this.requests[name];return setRequestSocket(this,req,socket);}
        const req=socket._httpMessage;
        if(!req||!req.shouldKeepAlive||!this.keepAlive)return socket.destroy();
        const free=this.freeSockets[name]??[],count=free.length+(this.sockets[name]?.length??0);
        if(this.totalSocketCount>this.maxTotalSockets||count>this.maxSockets||free.length>=this.maxFreeSockets||!this.keepSocketAlive(socket))return socket.destroy();
        this.freeSockets[name]=free;socket._httpMessage=null;this.removeSocket(socket,options);
        socket.once('error',freeSocketError);
        // Data on an idle socket would be read as the response of its next request.
        if(socket.readableLength)return socket.destroy();
        socket._idleGuard=true;free.push(socket);
      });
    }
    createConnection(options,callback){return net.api.createConnection(options,callback);}
    getName(options={}){let name=`${options.host||'localhost'}:${options.port||''}:${options.localAddress||''}`;if(options.family===4||options.family===6)name+=':'+options.family;if(options.socketPath)name+=':'+options.socketPath;return name;}
    addRequest(req,options,port,localAddress){
      if(typeof options==='string')options={host:options,port,localAddress};
      options={__proto__:null,...options,...this.options};
      if(options.socketPath)options.path=options.socketPath;
      if(options.family==='IPv4')options.family=4;
      if(options.family==='IPv6')options.family=6;
      serverName(options,req);
      const name=this.getName(options),free=this.freeSockets[name];let socket;
      this.sockets[name]||=[];
      if(free){
        while(free.length&&free[0].destroyed)free.shift();
        socket=this.scheduling==='fifo'?free.shift():free.pop();
        // A socket that has data or that the peer has ended cannot take a request.
        while(socket&&(socket.readableLength||socket._readableState.ended||!socket.writable)){socket.destroy();socket=this.scheduling==='fifo'?free.shift():free.pop();}
        if(!free.length)delete this.freeSockets[name];
      }
      if(socket){if(options.highWaterMark!=null)socket._writableState.highWaterMark=options.highWaterMark;this.reuseSocket(socket,req);setRequestSocket(this,req,socket);this.sockets[name].push(socket);}
      else if((free?.length??0)+this.sockets[name].length<this.maxSockets&&this.totalSocketCount<this.maxTotalSockets)this.createSocket(req,options,(error,socket)=>error?req.onSocket(socket,error):setRequestSocket(this,req,socket));
      else{req._agentOptions=options;(this.requests[name]||=[]).push(req);}
    }
    createSocket(req,options,callback){
      options={__proto__:null,...options,...this.options};
      if(options.socketPath)options.path=options.socketPath;else delete options.path;
      serverName(options,req);
      const timeout=req.timeout||this.options.timeout||undefined;if(timeout)options.timeout=timeout;
      const name=options._agentKey=this.getName(options);options.encoding=null;
      if(this.keepAlive){options.keepAlive=true;options.keepAliveInitialDelay=this.keepAliveMsecs;}
      let created=false;
      const done=(error,socket)=>{
        if(created)return;created=true;if(error)return callback(error);
        (this.sockets[name]||=[]).push(socket);this.totalSocketCount++;
        const onFree=()=>this.emit('free',socket,options),onClose=()=>{this.totalSocketCount--;this.removeSocket(socket,options);};
        const onTimeout=()=>{for(const key in this.freeSockets)if(this.freeSockets[key].includes(socket))return socket.destroy();};
        const onRemove=()=>{onClose();socket.removeListener('close',onClose);socket.removeListener('free',onFree);socket.removeListener('timeout',onTimeout);socket.removeListener('agentRemove',onRemove);};
        socket.on('free',onFree);socket.on('close',onClose);socket.on('timeout',onTimeout);socket.on('agentRemove',onRemove);
        if(this._onKeylog)socket.on('keylog',this._onKeylog);
        callback(null,socket);
      };
      const socket=this.createConnection(options,done);if(socket)done(null,socket);
    }
    removeSocket(socket,options){
      const name=this.getName(options);remove(this.sockets,name,socket);if(!socket.writable)remove(this.freeSockets,name,socket);
      let req;
      if(this.requests[name]?.length)req=this.requests[name][0];
      else for(const key in this.requests){if(this.sockets[key]?.length)break;req=this.requests[key][0];options=req._agentOptions;break;}
      if(req&&options){req._agentOptions=undefined;this.createSocket(req,options,(error,socket)=>error?req.onSocket(null,error):socket.emit('free'));}
    }
    // A Keep-Alive timeout hint of the server, less agentKeepAliveTimeoutBuffer, can shorten the idle timeout.
    keepSocketAlive(socket){
      socket.setKeepAlive(true,this.keepAliveMsecs);socket.unref();
      let timeout=this.options.timeout||0,keep=true;
      const hint=/^timeout=(\d+)/.exec(socket._httpMessage?.res?.headers['keep-alive']??'')?.[1];
      if(hint){const ms=Math.max(0,hint*1000-this.agentKeepAliveTimeoutBuffer);if(!ms)keep=false;else if(ms<timeout)timeout=ms;}
      if(socket.timeout!==timeout)socket.setTimeout(timeout);
      return keep;
    }
    reuseSocket(socket,req){socket.removeListener('error',freeSocketError);socket._idleGuard=false;req.reusedSocket=true;socket.ref();}
    destroy(){for(const lists of [this.freeSockets,this.sockets])for(const name in lists)for(const socket of [...lists[name]])socket.destroy();}
  }
  Agent.defaultMaxSockets=Infinity;
  const abortError=signal=>Object.assign(new Error('The operation was aborted',{cause:signal.reason}),{name:'AbortError',code:'ABORT_ERR'});
  const invalidPath=/[^!-ÿ]/;
  class ClientRequest extends OutgoingMessage {
    constructor(input,options,callback){
      super({autoDestroy:false});
      if(typeof options==='function'){callback=options;options={};}
      const fromURL=typeof input==='string'||input instanceof URL;
      if(fromURL){const url=new URL(input);options={__proto__:null,...input instanceof URL&&input,protocol:url.protocol,hostname:url.hostname.replace(/^\[|\]$/g,''),port:url.port,path:url.pathname+url.search,...(url.username||url.password?{auth:`${decodeURIComponent(url.username)}:${decodeURIComponent(url.password)}`}:{}),...options};}else options={__proto__:null,...input,...options};
      const defaultAgent=options._defaultAgent??api.globalAgent;
      headerOptions(this,options);
      let agent=options.agent;
      if(agent===false)agent=new defaultAgent.constructor();
      else if(agent==null){if(typeof options.createConnection!=='function')agent=defaultAgent;}
      else if(typeof agent.addRequest!=='function')throw typeError('options.agent','one of Agent-like Object, undefined, or false',agent);
      const protocol=options.protocol||defaultAgent.protocol,expected=agent?.protocol??defaultAgent.protocol;
      if(options.path&&invalidPath.test(String(options.path)))throw fail(TypeError,'ERR_UNESCAPED_CHARACTERS','Request path contains unescaped characters');
      if(protocol!==expected)throw fail(TypeError,'ERR_INVALID_PROTOCOL',`Protocol "${protocol}" not supported. Expected "${expected}"`);
      for(const key of ['hostname','host'])if(options[key]!=null&&typeof options[key]!=='string')throw typeError('options.'+key,'of type string or one of undefined or null',options[key]);
      const defaultPort=options.defaultPort||agent?.defaultPort,port=options.port=options.port||defaultPort||80,host=options.host=options.hostname||options.host||'localhost';
      if(options.timeout!==undefined)this.timeout=duration(options.timeout,'timeout');
      if(options.method!=null&&typeof options.method!=='string')throw typeError('options.method','of type string',options.method);
      for(const key of ['insecureHTTPParser','joinDuplicateHeaders'])if(options[key]!==undefined&&typeof options[key]!=='boolean')throw typeError('options.'+key,'of type boolean',options[key]);
      const method=(options.method||'GET').toUpperCase();validateHeaderName(options.method||'GET','Method');
      let path=options.path||'/';
      if(method==='CONNECT'&&fromURL&&path[0]==='/')path=path.slice(1)||'/';
      Object.assign(this,{agent,method,_path:path,host,protocol,reusedSocket:false,maxHeadersCount:null,aborted:false,res:null,timeoutCb:null,upgradeOrConnect:false,parser:null,_ended:false,insecureHTTPParser:options.insecureHTTPParser,_join:options.joinDuplicateHeaders,_state:'status',_size:0,_buffer:null,_waiting:null});
      this.shouldKeepAlive=!!agent&&(agent.keepAlive||Number.isFinite(agent.maxSockets));this.useChunkedEncodingByDefault=!noBody.has(method);
      const signal=options.signal;
      if(signal){const abort=()=>this.destroy(abortError(signal));if(signal.aborted)abort();else{signal.addEventListener('abort',abort,{once:true});this.once('close',()=>signal.removeEventListener('abort',abort));}}
      const headers=options.headers;
      this._add(headers);this._defaults=options.setDefaultHeaders;
      if(Array.isArray(headers))this._raw=Array.isArray(headers[0])?headers.flat():headers;
      else if(!this.hasHeader('host')&&(options.setHost??options.setDefaultHeaders!==false)){const name=options.socketPath?'localhost':/:.*:/.test(host)&&host[0]!=='['?`[${host}]`:host;this.setHeader('Host',method==='CONNECT'&&options.path?path:+port!==+defaultPort?`${name}:${port}`:name);}
      if(options.auth&&!this.hasHeader('authorization'))this.setHeader('Authorization','Basic '+Buffer.from(options.auth).toString('base64'));
      if(this.hasHeader('expect'))this._head();
      if(callback)this.once('response',callback);
      // Listeners of the socket while it serves this request. `error` is set before the socket is ready.
      const req=this;this._listeners={data:data=>{
        this._data=data;this._parse(data);this._data=null;
        // Bytes after a complete response must start another one, as llhttp reads them.
        if(this._state==='done'&&this._buffer&&this.res?.complete&&!this.res.upgrade&&!'HTTP/'.startsWith(this._buffer.toString('latin1',0,9).replace(/^[\r\n]+/,'').slice(0,5))){this._buffer=null;this._fail(parseError('HPE_INVALID_CONSTANT','Expected HTTP/, RTSP/ or ICE/'));}
      },close:()=>this._closed(),error(error){this._hadError=req._hadError=true;req._error??=error;req.emit('error',error);this.removeListener('data',req._listeners.data);this.destroy();}};
      const connect={__proto__:null,...options,path:options.socketPath};delete connect.signal;
      if(agent)agent.addRequest(this,connect);
      else{let created=false;const done=(error,socket)=>{if(!created){created=true;this.onSocket(socket,error);}};const socket=options.createConnection(connect,done);if(socket)done(null,socket);}
    }
    get path(){return this._path;}
    set path(value){const path=String(value);if(invalidPath.test(path))throw fail(TypeError,'ERR_UNESCAPED_CHARACTERS','Request path contains unescaped characters');this._path=path;}
    onSocket(socket,error){
      this._assigned=true;
      if(socket&&!error){socket._httpMessage=this;socket.on('error',this._listeners.error);}
      process.nextTick(()=>{
        if(this.destroyed||error){
          if(socket)if(!error&&this.agent&&!socket.destroyed){socket.removeListener('error',this._listeners.error);socket.emit('free');}else socket.destroy();
          if(error&&!this.destroyed)this.destroy(error);
          // A request destroyed before it had a socket fails when it gets one.
          else if(this._hangUp){this._hangUp=false;this.emit('error',fail(Error,'ECONNRESET','socket hang up'));}
          return;
        }
        this.socket=socket;
        // The socket can close before its request gets it.
        if(socket.destroyed&&socket._readableState.closeEmitted)return this._closed();
        for(const name of ['data','close'])socket.on(name,this._listeners[name]);
        if(this.timeout!==undefined||this.agent?.options?.timeout)this._listenTimeout();
        socket.resume();this.emit('socket',socket);
        // A waiting write sends the head with its first chunk, as in Node.js.
        if(this._header&&!this._waiting)this._send();
        const waiting=this._waiting;this._waiting=null;waiting?.();
      });
    }
    _listenTimeout(){if(this.timeoutCb)return;this.timeoutCb=emitRequestTimeout;if(this.socket)this.socket.once('timeout',emitRequestTimeout);else this.on('socket',socket=>socket.once('timeout',emitRequestTimeout));}
    // As in Node.js, a socket that a request leaves has no parser.
    _detach(){const socket=this.socket;socket.parser=null;for(const name in this._listeners)socket.removeListener(name,this._listeners[name]);if(this.timeoutCb)socket.removeListener('timeout',emitRequestTimeout);this._released=true;}
    _start(line){
      const match=/^HTTP\/(1\.[01]|0\.9) (\d{3})(?: (.*))?$/.exec(line);
      if(!match)return !line.startsWith('HTTP/')?parseError('HPE_INVALID_CONSTANT','Expected HTTP/, RTSP/ or ICE/'):/^HTTP\/1\.[01] /.test(line)?parseError('HPE_INVALID_STATUS','Invalid status code'):parseError('HPE_INVALID_VERSION',/^HTTP\/\d\./.test(line)?'Invalid HTTP version':'Expected dot');
      this._message={major:+match[1][0],minor:+match[1][2],status:+match[2],message:match[3]??'',raw:[]};this._state='header';
    }
    _onHead(rest){
      const{major,minor,status,message,raw}=this._message,socket=this.socket,res=new IncomingMessage(socket);
      Object.assign(res,{httpVersionMajor:major,httpVersionMinor:minor,httpVersion:major+'.'+minor,statusCode:status,statusMessage:message,headers:headersOf(raw,this._join),rawHeaders:raw,req:this});
      this._state='status';this._size=0;
      if(status>=100&&status<200&&status!==101){if(status===100)this.emit('continue');this.emit('information',{statusCode:status,statusMessage:message,httpVersion:res.httpVersion,httpVersionMajor:major,httpVersionMinor:minor,headers:res.headers,rawHeaders:raw});return false;}
      this.res=this._incoming=res;
      // Any response to CONNECT ends HTTP on the socket, as in Node.js.
      if(status===101||this.method==='CONNECT'){
        this._state='done';this._detach();res.upgrade=true;
        const event=this.method==='CONNECT'?'connect':'upgrade';
        if(this.listenerCount(event)){this.upgradeOrConnect=true;socket.emit('agentRemove');socket._httpMessage=null;socket.readableFlowing=null;this.emit(event,res,socket,rest);}else socket.destroy();
        this.destroy();return true;
      }
      const{connection='','transfer-encoding':te,'content-length':length}=res.headers,[error,chunked]=framing(raw,res.headers);
      if(error){this.res=null;error.bytesParsed=this._data.length-rest.length;this._fail(error);return true;}
      this.shouldKeepAlive&&=!/close/i.test(connection)&&(major===1&&minor===1||/keep-alive/i.test(connection));
      if(this.method==='HEAD'||status===204||status===304)this._left=0;
      else if(chunked)this._state='size';
      else if(length!==undefined&&te===undefined)this._left=+length;
      else{this._left=Infinity;this.shouldKeepAlive=false;}
      if(this._state==='status')this._state='body';
      res._resume=()=>socket.resume();res._abort=error=>{if(!res.complete)socket.destroy(error);};
      res.once('end',()=>this._responseEnd());
      this.once('finish',()=>{if(this.shouldKeepAlive&&this._ended&&!this.destroyed)this._free();});
      socket.on('timeout',this._listeners.timeout=responseOnTimeout);
      if(this.aborted||!this.emit('response',res))res._dump();
      if(this._state==='body'&&!this._left)this._complete();
      return false;
    }
    _complete(){this._state='done';this.socket.removeListener('data',this._listeners.data);this.socket.pause();this.res.complete=true;this.res.push(null);}
    // Bytes after the response stay in the paused socket, so it is not reused.
    _responseEnd(){
      const socket=this.socket;
      this.res._detachSignal();
      if(this.timeoutCb)socket.removeListener('timeout',emitRequestTimeout);socket.removeListener('timeout',responseOnTimeout);
      this._ended=true;
      if(this._buffer||socket.readableLength||socket.destroyed){this._detach();socket.destroy();this.destroy();}
      // As in Node.js, a socket that is not kept alive ends. A net socket closes when its end is written (destroySoon), other streams only end.
      else if(!this.shouldKeepAlive){this._detach();socket.on('error',()=>{});socket.resume();socket.end();if(socket instanceof net.api.Socket)if(socket.writableFinished)socket.destroy();else socket.once('finish',()=>socket.destroy());this.destroy();}
      else if(this.writableFinished&&!this.res.aborted)this._free();
    }
    // The socket goes back to the agent on the next tick, after the `end` listeners of the user.
    _free(){
      const socket=this.socket;
      if(this.timeoutCb){socket.setTimeout(0);this.timeoutCb=null;}
      this._detach();
      process.nextTick(()=>{const state=this._writableState;if(!state.closed){state.closed=state.closeEmitted=true;this.emit('close');}socket.emit('free');});
      this.destroyed=true;if(this.res)this.res.socket=null;
    }
    _closed(){
      const res=this.res;
      if(res&&this._left===Infinity&&this._state!=='done')this._complete();
      else if(res&&!res.complete)res.destroy(Object.assign(new Error('aborted',this._error?{cause:this._error}:undefined),{code:'ECONNRESET'}));
      this.destroy();
    }
    // A parse error, as Node.js reports it: on the request, with the bytes of the chunk.
    _fail(error){
      const socket=this.socket;this._state='done';error.rawPacket??=this._data;error.reason??=error.message.slice(13);
      socket.removeListener('data',this._listeners.data);socket.destroy();this._hadError=true;this.emit('error',error);
    }
    _first(){return `${this.method} ${this.path} HTTP/1.1\r\n`;}
    _implicitHeader(){this._head();}
    // As in Node.js, a request with a full response and a sent body keeps its socket.
    _destroy(error,done){
      this.res?._dump();
      if(this.writableFinished&&this.res?.complete)return done(null);
      if(!error&&!this.res&&!this._hadError)if(this.socket||this._assigned&&!this.aborted)error=fail(Error,'ECONNRESET','socket hang up');else if(!this.aborted&&!this._assigned)this._hangUp=true;
      if(error)this._error??=error;
      done(error);if(!this._released)this.socket?.destroy();
    }
    abort(){if(this.aborted)return;this.aborted=true;process.nextTick(()=>this.emit('abort'));this.destroy();}
    setTimeout(ms,callback){
      if(this._ended)return this;
      this._listenTimeout();ms=duration(ms,'msecs');
      if(callback)this.once('timeout',callback);
      const set=socket=>{if(socket.connecting)socket.once('connect',()=>socket.setTimeout(ms));else socket.setTimeout(ms);};
      if(this.socket)set(this.socket);else this.once('socket',set);
      return this;
    }
    clearTimeout(callback){if(callback)this.removeListener('timeout',callback);return this.setTimeout(0);}
    setNoDelay(value){if(this.socket)this.socket.setNoDelay(value);else this.once('socket',socket=>socket.setNoDelay(value));}
    setSocketKeepAlive(value,delay){if(this.socket)this.socket.setKeepAlive(value,delay);else this.once('socket',socket=>socket.setKeepAlive(value,delay));}
  }
  ClientRequest.prototype._parse=parse;
  // Electron's net.request: fetch follows redirects and decodes the body, like Chromium.
  class FetchRequest extends OutgoingMessage {
    constructor(url,{method='GET',headers,redirect}){super({autoDestroy:false});Object.assign(this,{method:method.toUpperCase(),aborted:false,res:null,_url:url,_redirect:redirect,_chunks:[],_abort:new AbortController()});if(headers)for(const name of Object.keys(headers))this.setHeader(name,headers[name]);}
    _implicitHeader(){}
    _write(chunk,encoding,done){this._chunks.push(Buffer.from(chunk,encoding));done();}
    _writev(chunks,done){for(const{chunk,encoding}of chunks)this._chunks.push(Buffer.from(chunk,encoding));done();}
    _final(done){
      this._header=true;
      const body=this._chunks.length&&this.method!=='GET'&&this.method!=='HEAD'?Buffer.concat(this._chunks):undefined;
      (this._fetch??fetch)(this._url,{method:this.method,headers:this._webHeaders(),body,signal:this._abort.signal,redirect:this._redirect}).then(response=>{
        if(this.destroyed)return response.body?.cancel();
        const raw=[...response.headers].flat(),res=Object.assign(new IncomingMessage(null),{headers:headersOf(raw),rawHeaders:raw,statusCode:response.status,statusMessage:response.statusText||STATUS_CODES[response.status]||'',req:this,_body:response.body});
        this.res=res;res.once('end',()=>queueMicrotask(()=>this.destroy()));res.once('error',error=>this.destroy(error));
        if(!this.emit('response',res))res.resume();
      },error=>{
        if(this.destroyed)return;
        const cause=error?.cause,url=new URL(this._url);
        this.destroy(cause?.code?net.failure({...cause,address:url.hostname.replace(/^\[|\]$/g,''),hostname:url.hostname,port:+url.port||(url.protocol==='https:'?443:80)}):error);
      });
      done();
    }
    _destroy(error,done){this._abort.abort();done(error);}
    abort(){if(this.aborted)return;this.aborted=true;queueMicrotask(()=>this.emit('abort'));this.destroy();}
  }
  const request=(input,options,callback)=>new ClientRequest(input,options,callback);
  const get=(...args)=>{const req=request(...args);req.end();return req;};
  class WebSocket extends EventEmitter {
    constructor(url,protocols,options){
      super();
      if(protocols&&typeof protocols==='object'&&!Array.isArray(protocols)){options=protocols;protocols=undefined;}
      const list=[].concat(protocols??[]);
      this._socket=url instanceof globalThis.WebSocket?url:new globalThis.WebSocket(url,options?.headers?{protocols:list,headers:options.headers}:list);this._socket.binaryType='arraybuffer';for(const type of ['open','error','close','message'])this._socket.addEventListener(type,event=>{if(type==='message')this.emit(type,Buffer.from(event.data),typeof event.data!=='string');else if(type==='close')this.emit(type,event.code,Buffer.from(event.reason));else this.emit(type,event);});}
    get readyState(){return this._socket.readyState;}get bufferedAmount(){return this._socket.bufferedAmount;}get protocol(){return this._socket.protocol;}
    send(data,options,callback){if(typeof options==='function')callback=options;try{this._socket.send(data);callback?.();}catch(error){if(callback)callback(error);else throw error;}}
    close(code,reason){this._socket.close(code,reason);}terminate(){this._socket.close();}
    addEventListener(...args){return this._socket.addEventListener(...args);}removeEventListener(...args){return this._socket.removeEventListener(...args);}
  }
  Object.assign(WebSocket,{CONNECTING:0,OPEN:1,CLOSING:2,CLOSED:3});Object.assign(WebSocket.prototype,{CONNECTING:0,OPEN:1,CLOSING:2,CLOSED:3});
  class WebSocketServer extends EventEmitter {
    constructor(options={},callback){super();this.clients=new Set();if(options.server)options.server.on('upgrade',(req,socket,head)=>this.handleUpgrade(req,socket,head,ws=>this.emit('connection',ws,req)));if(callback)this.on('connection',callback);}
    handleUpgrade(request,socket,_head,callback){const protocols=new Set((request.headers['sec-websocket-protocol']??'').split(',').map(v=>v.trim()).filter(Boolean));const ws=new WebSocket(net.websocket(socket,request.headers['sec-websocket-key'],protocols.values().next().value??''));this.clients.add(ws);ws.once('close',()=>this.clients.delete(ws));callback(ws,request);}
    close(callback){for(const ws of this.clients)ws.close();queueMicrotask(()=>{this.emit('close');callback?.();});}
  }
  const bytesOf=(value,name)=>{if(!ArrayBuffer.isView(value))throw typeError(name,'an instance of Buffer, TypedArray, or DataView',value);return value.byteLength?new Uint8Array(value.buffer,value.byteOffset,value.byteLength):new Uint8Array(0);};
  // The masking of WebSocket frames (RFC 6455, section 5.3). Source and output can overlap.
  const websocketMask=(source,key,output,offset,length)=>{
    const from=bytesOf(source,'source'),mask=bytesOf(key,'mask');
    if(mask.length!==4)throw fail(TypeError,'ERR_INVALID_ARG_VALUE',"The argument 'mask' must be 4 bytes long.");
    const to=bytesOf(output,'output');
    for(const[value,name,max]of [[offset,'offset',to.length],[length,'length',from.length]]){if(typeof value!=='number')throw typeError(name,'of type number',value);if(!Number.isInteger(value))throw rangeError(name,'an integer',value);if(value<0||value>max)throw rangeError(name,`>= 0 && <= ${max}`,value);}
    if(length>to.length-offset)throw rangeError('length',`<= ${to.length-offset}`,length);
    const k=[...mask],[a,b,c,d]=k,data=from.buffer===to.buffer?from.slice(0,length):from;
    let i=0;
    for(;i+4<=length;i+=4){to[offset+i]=data[i]^a;to[offset+i+1]=data[i+1]^b;to[offset+i+2]=data[i+2]^c;to[offset+i+3]=data[i+3]^d;}
    for(;i<length;i++)to[offset+i]=data[i]^k[i&3];
  };
  class SecureAgent extends Agent {
    constructor(options){super(options);Object.assign(this,{defaultPort:443,protocol:'https:'});}
    createConnection(options,callback){return net.tls.connect(options,callback);}
    getName(options={}){let name=super.getName(options);for(const key of ['ca','cert','key','rejectUnauthorized','servername'])name+=':'+(options[key]??'');return name;}
  }
  const api={Agent:net.callable(Agent),globalAgent:new Agent({keepAlive:true,scheduling:'lifo',timeout:5000}),ClientRequest,IncomingMessage,OutgoingMessage,Server:net.callable(Server),ServerResponse,createServer:(...args)=>new Server(...args),request,get,validateHeaderName,validateHeaderValue,maxHeaderSize,STATUS_CODES,METHODS,
    isValidHeaderName:name=>typeof name==='string'&&token.test(name),
    isValidHeaderValue(value,options){
      let lenient=false;
      if(options!==undefined){
        if(options===null||typeof options!=='object'||Array.isArray(options))throw typeError('options','of type object',options);
        const mode=options.httpValidation;
        if(mode==='relaxed')lenient=true;else if(mode!==undefined&&mode!=='strict')throw fail(TypeError,'ERR_INVALID_ARG_VALUE',`The property 'options.httpValidation' must be one of: 'strict', 'relaxed'. Received ${typeof mode==='string'?`'${mode}'`:mode}`);
      }
      return value!==undefined&&typeof value!=='symbol'&&!(lenient?/[\0\n\r]|[^\0-\xff]/:invalidValue).test(value);
    },
    setMaxIdleHTTPParsers(max){if(typeof max!=='number')throw typeError('max','of type number',max);if(!Number.isInteger(max))throw rangeError('max','an integer',max);if(max<1||max>Number.MAX_SAFE_INTEGER)throw rangeError('max',`>= 1 && <= ${Number.MAX_SAFE_INTEGER}`,max);},
    websocketMask,websocketUnmask:(buffer,key)=>websocketMask(buffer,key,buffer,0,buffer?.byteLength),
    get WebSocket(){return globalThis.WebSocket;},get CloseEvent(){return globalThis.CloseEvent;},get MessageEvent(){return globalThis.MessageEvent;}};
  const secure={Agent:net.callable(SecureAgent),globalAgent:new SecureAgent({keepAlive:true,scheduling:'lifo',timeout:5000}),Server:net.callable(SecureServer),createServer:(...args)=>new SecureServer(...args)};
  Object.assign(secure,installHTTPS(request,secure));
  return {https:secure,http:api,FetchRequest,ws:Object.assign(WebSocket,{WebSocket,WebSocketServer,Server:WebSocketServer})};
};
