'use strict';
globalThis.__omappBridge = (call,role,EventEmitter,hooks={}) => {
  const internal = globalThis.__omappInternal;
  const pending=new Map(),functions=new Map(),functionIds=new WeakMap(),handlers=new Map(),queue=[],refs=new Map(),refIds=new WeakMap(),facades=new Map(),emitter=EventEmitter?new EventEmitter():null;
  const random=crypto.randomUUID.bind(crypto),{serialize,decode:unwire,files}=hooks.codec,stringify=JSON.stringify.bind(JSON),parse=JSON.parse.bind(JSON),utf8=new TextDecoder('utf-8',{ignoreBOM:true});
  // A target is 'main', 'preload:<window>' or 'renderer:<window>'.
  const native=hooks.native,send=(target,kind,id=0,extra=null,[text,buffers]=[])=>native('bridge.dispatch',target,kind,id,extra==null?null:String(extra),text,buffers);
  const uncloneable=()=>{throw new Error('An object could not be cloned.');};
  const capability=(action,target,once)=>{const id=random();functions.set(id,{action,recipient:target,persistent:!once,once,count:1});return id;};
  // [the JSON text of a value, its buffers]. Only contextBridge values (`strict` false) can hold functions and promises.
  const encode=(value,target,strict=true,persistent=false)=>{
    const buffers=[],extend=value=>{
      // A page and its preload share strings, so a long one goes next to the JSON text.
      if(typeof value==='string')return role!=='main'&&target!=='main'&&value.isWellFormed()?['text',buffers.push(value)-1]:undefined;
      // A terminal session crosses between a preload script and its page as an ID. The other side has its own object for it.
      const session=hooks.session?.(value);
      if(session!==undefined){if(target==='main')uncloneable();return['terminal',session];}
      if(strict)return;
      if(typeof value==='function'){let ids=functionIds.get(value);if(!ids){ids=new Map();functionIds.set(value,ids);}let id=ids.get(target),entry=functions.get(id);if(!entry){id=random();functions.set(id,entry={action:value,recipient:target,persistent,count:0,context:hooks.context?.()});ids.set(target,id);}else if(persistent)entry.persistent=true;entry.count++;return['function',id];}
      if(value instanceof Promise)return['promise',capability(settle=>{value.then(v=>settle(true,v)).catch(e=>settle(false,e)).catch(e=>settle(false,e));},target,!persistent)];
    };
    let text;
    try{text=serialize(value,buffers,undefined,extend);}catch(error){if(error?.name==='DataCloneError')uncloneable();throw error;}
    for(const buffer of buffers)if(typeof buffer!=='string'&&!(buffer instanceof ArrayBuffer))uncloneable();
    return[text,buffers];
  };
  // Each encode of a function counts one proxy on the other side. The proxy sends a release when it is collected,
  // and the owner drops the function when no proxy is left.
  const releases=new Map(),flushReleases=()=>{for(const[target,ids]of releases)try{send(target,'release',0,null,[stringify({p:ids})]);}catch{}releases.clear();};
  const proxies=new FinalizationRegistry(([target,id])=>{if(!releases.size)queueMicrotask(flushReleases);if(releases.has(target))releases.get(target).push(id);else releases.set(target,[id]);});
  const decode=(text,buffers,target)=>text==null?undefined:unwire(parse(text),()=>buffers,node=>{
    if(node[0]==='text'){const text=buffers[node[1]];return typeof text==='string'?text:utf8.decode(text);}
    if(node[0]==='function'){const proxy=(...args)=>rpc(target,'call',node[1],encode(args,target,false));proxies.register(proxy,[target,node[1]]);return proxy;}
    if(node[0]==='promise')return new Promise((resolve,reject)=>rpc(target,'call',node[1],[stringify({value:{r:0},nodes:[['array',[{r:1}]],['function',capability((ok,v)=>ok?resolve(v):reject(v),target,true)]]})]));
    if(node[0]==='terminal')return hooks.adopt?.(node[1])??null;
    throw new DOMException('Invalid clone data','DataCloneError');
  });
  // A direct answer is ['value' or 'thrown', text, buffers], or ['pending'] for a later reply.
  const answer=(response,target)=>{if(!Array.isArray(response))return response;const[mode,text,buffers]=response,value=decode(text,buffers,target);if(mode==='thrown')throw value;return value;};
  // A reloaded context counts from 1 again, so the prefix keeps a late reply for the old context unmatched.
  let lastCall=0;const callPrefix=random()+':';
  const rpc=(target,kind,extra,value)=>{
    const id=callPrefix+ ++lastCall,{promise,resolve,reject}=Promise.withResolvers();
    pending.set(id,{resolve,reject,recipient:target});
    let response;
    try{response=send(target,kind,id,extra,value);}catch(error){pending.delete(id);throw error;}
    if(response?.[0]==='pending')return promise;
    pending.delete(id);
    return answer(response,target);
  };
  const event=source=>{
    if(role!=='main')return{sender:emitter,senderId:0,ports:[]};
    const id=+source.slice(source.indexOf(':')+1),sender=hooks.contents?.(id)??null,processId=globalThis.process?.pid??0;
    return{type:'frame',sender,senderFrame:sender?.mainFrame??{url:'',processId,routingId:1,send(){}},processId,frameId:sender?.mainFrame.routingId??1,ports:[],reply:(channel,...args)=>send(source,'event',0,channel,encode(args,source)),returnValue:undefined};
  };
  // As in Electron, a message goes to the `ipc` of its web contents first, then to `ipcMain`.
  // As in Electron, the web contents gets `ipc-message` or `ipc-message-sync` before them.
  const emit=(channel,event,sync,...args)=>{if(role==='main')event.sender?.emit(sync?'ipc-message-sync':'ipc-message',event,channel,...args);for(const target of[event.sender?._ipc,emitter])if(target?.listenerCount(channel)>0)target.emit(channel,event,...args);};
  const report=error=>(hooks.report??console.error)(error);
  // A port that went to another context keeps the ID of its link. A message on the link is ['port', ID, [data]],
  // and the link closes with no data.
  const links=new Map();
  class MessagePortMain extends(EventEmitter??Object){
    _peer=null;_link=null;_queue=[];_started=false;_closed=false;_ending=false;
    postMessage(message,transfer=[]){
      if(this._closed)return;
      if(this._link)return send(this._link[0],'port',0,this._link[1],packet(this._link[0],message,transfer));
      for(const port of transfer)if(!(port instanceof MessagePortMain)||port._closed||port===this)throw new TypeError('Expected an open MessagePortMain');
      if(this._peer&&!this._peer._closed)this._peer._receive(structuredClone(message),[...transfer]);
    }
    _receive(data,ports=[]){if(this._closed)return;this._queue.push([data,ports]);if(this._started)this._flush();}
    _flush(){setImmediate(()=>{while(this._started&&!this._closed&&this._queue.length){const[data,ports]=this._queue.shift();try{this.emit('message',{data,ports});}catch(error){report(error);}}if(this._ending&&!this._queue.length)this._end();});}
    start(){if(this._started)return;this._started=true;if(this._queue.length)this._flush();}
    close(){if(this._closed)return;if(this._link){links.delete(this._link[1]);try{send(this._link[0],'port',0,this._link[1]);}catch{}}else this._peer?._peerClosed();this._end();}
    // The messages that the other end sent before it closed still arrive, and then `close`.
    _peerClosed(){if(this._closed)return;this._peer=this._link=null;this._ending=true;if(!this._queue.length)this._end();}
    _end(){if(this._closed&&this._ended)return;this._closed=this._ended=true;this._queue.length=0;this.emit('close');}
  }
  class MessageChannelMain{constructor(){this.port1=new MessagePortMain();this.port2=new MessagePortMain();this.port1._peer=this.port2;this.port2._peer=this.port1;}}
  // A page port whose peer is in main. A message carries its data and the link IDs of the ports that it transfers.
  const remotePort=(target,id)=>({post:(data,options)=>send(target,'port',0,id,packet(target,data,Array.isArray(options)?options:options?.transfer??[])),close:()=>{links.delete(id);try{send(target,'port',0,id);}catch{}}});
  // Encode the message and check all ports before moving any of them.
  const packet=(target,message,transfer)=>{
    const ports=[...transfer],ids=ports.map(()=>random()),payload=encode([message,ids],target);
    if(!ports.length)return payload;
    const moving=new Set(ports);
    for(const port of ports){
      if(role==='main'?!(port instanceof MessagePortMain):!(port instanceof MessagePort))throw new TypeError(role==='main'?'Expected a MessagePortMain':'Expected a MessagePort');
      const peer=port._peer;
      if(port._closed||!peer||peer._closed||peer._link||peer._remote||moving.has(peer)||moving.size!==ports.length)throw new Error('The port cannot be transferred');
    }
    for(let i=0;i<ports.length;i++){
      const port=ports[i],peer=port._peer,id=ids[i];
      port._closed=true;port._peer=null;peer._peer=null;links.set(id,peer);
      if(role==='main')peer._link=[target,id];
      else peer._remote=remotePort(target,id);
    }
    return payload;
  };
  const receivePorts=(source,ids)=>ids.map(id=>{
    let port;
    if(role==='main'){port=new MessagePortMain();port._link=[source,id];}
    else{port=new MessagePort();port._remote=remotePort(source,id);}
    links.set(id,port);return port;
  });
  // Events, invoke handlers and replies of one peer keep their send order, as they do over one Electron IPC channel.
  const drain=()=>{for(const task of queue.splice(0)){try{task();}catch(error){report(error);}}};
  const enqueue=task=>{queue.push(task);};
  const settle=(sender,id,failed,value)=>{const request=pending.get(id);if(!request||request.recipient!==sender)return;pending.delete(id);try{if(failed)request.reject(value());else request.resolve(value());}catch(error){request.reject(error);}};
  const reply=(sender,id,[mode,...value])=>{try{send(sender,'reply',id,mode==='thrown'?'error':null,value);}catch{}};
  const invoke=(sender,id,channel,args)=>{
    const fail=(error,log=true)=>{if(log)console.error(`Error occurred in handler for '${channel}':`,error);return['thrown',...encode(new Error(`Error invoking remote method '${channel}': ${error}`),sender)];};
    const eventObject=event(sender),action=eventObject.sender?._ipc?._handlers.get(channel)??handlers.get(channel);
    if(!action)return fail(new Error(`No handler registered for '${channel}'`),false);
    let value;
    try{value=action(eventObject,...args());if(!value||typeof value.then!=='function')return['value',...encode(value,sender)];}catch(error){return fail(error);}
    Promise.resolve(value).then(value=>{let encoded;try{encoded=['value',...encode(value,sender)];}catch(error){return reply(sender,id,fail(error));}reply(sender,id,encoded);},error=>reply(sender,id,fail(error)));
    return['pending'];
  };
  let lastRef=0;
  const domListeners=new Map(),pageObject=ref=>ref===-1?globalThis:ref?refs.get(ref):globalThis.document;
  const input=value=>value!==null&&typeof value==='object'&&'$ref'in value?pageObject(value.$ref):value;
  const out=value=>{
    if(typeof value==='function')return{$method:1};
    if(Array.isArray(value))return value.map(out);
    if(value===null||typeof value!=='object'||Object.getPrototypeOf(value)===Object.prototype||hooks.session?.(value)!==undefined)return value;
    let ref=value===globalThis?-1:value===globalThis.document?0:refIds.get(value);
    if(ref===undefined){ref=++lastRef;refs.set(ref,value);refIds.set(value,ref);}
    return{$ref:ref};
  };
  internal.__omappBridgeReceive=(sender,kind,id,extra,text,buffers)=>{
    const value=()=>decode(text,buffers,sender);
    if(kind==='reply'){const done=()=>settle(sender,id,extra==='error',value);if(queue.length)enqueue(done);else done();return null;}
    if(kind==='event'){if(emitter)enqueue(()=>emit(extra,event(sender),false,...value()));return null;}
    if(kind==='post'){if(emitter)enqueue(()=>{const[message,ids]=value(),eventObject=event(sender);eventObject.ports=receivePorts(sender,ids);emit(extra,eventObject,false,message);});return null;}
    if(kind==='port'){enqueue(()=>{const port=links.get(extra);if(!port||(role==='main'?port._link[0]:'main')!==sender)return;if(text!=null){const[data,ids=[]]=value(),ports=receivePorts(sender,ids);if(role==='main')port._receive(data,ports);else port._post(data,ports);return;}links.delete(extra);if(role==='main')port._peerClosed();else{port._remote=null;port._peerClosed();}});return null;}
    if(kind==='sync'){drain();const eventObject=event(sender);try{emit(extra,eventObject,true,...value());}catch(error){report(error);}return['value',...encode(eventObject.returnValue,sender)];}
    if(kind==='frame'&&role==='main'){
      try{
        const page=event(sender).sender;
        if(!page||!['setZoomLevel','setZoomFactor','_insertCSS','_removeInsertedCSS'].includes(extra))
          throw new Error('Invalid frame operation');
        return ['value',...encode(page[extra](...value()),sender)];
      }catch(error){return ['thrown',...encode(error,sender)];}
    }
    if(kind==='expose'){if(extra!=null)return extra in globalThis;internal.__omappSyncBridge();return null;}
    if(kind==='release'){for(const id of value()){const entry=functions.get(id);if(entry?.recipient===sender&&!entry.persistent&&--entry.count<=0)functions.delete(id);}return null;}
    if(kind==='dom'){
      if(typeof role!=='object'||!('renderer'in role)||sender!=='preload:'+role.renderer)throw new Error('DOM access is only available to the preload');
      const [op,ref,key,data]=value();
      if(op==='listen'||op==='unlisten'){
        const object=pageObject(ref);
        const {listener,capture,once,passive}=data;
        const id=JSON.stringify([ref,key,listener,capture]);
        const previous=domListeners.get(id);
        if(op==='unlisten'){
          if(previous)object.removeEventListener(key,previous,capture);
          domListeners.delete(id);
        }else if(!previous){
          const handler=event=>{
            if(once)domListeners.delete(id);
            rpc(sender,'call',listener,encode([out(event)],sender));
          };
          object.addEventListener(key,handler,{capture,once,passive});
          domListeners.set(id,handler);
        }
        return ['value',...encode(undefined,sender)];
      }
      try{
        const object=pageObject(ref),result=()=>{
          if(op==='release'){for(const id of data){refIds.delete(refs.get(id));refs.delete(id);}return;}
          if(!object)throw new Error('Unknown DOM object');
          if(op==='get')return out(object[key]);
          if(op==='set'){object[key]=input(data);return;}
          if(op==='call')return out(object[key](...data.map(input)));
          if(op==='is')return object instanceof globalThis[key];
          if(op==='static')return out(globalThis[key][data]);
          if(op==='new')return out(new globalThis[key](...data.map(input)));
          // An event of the preload realm: the page gets its own event of the same interface.
          const {name,type,init}=data,Type=globalThis[name];
          return object.dispatchEvent(new(Type?.prototype instanceof Event?Type:Event)(type,init));
        };
        return['value',...encode(result(),sender)];
      }
      catch(error){return['thrown',...encode(error,sender)];}
    }
    if(kind==='call'){
      const capability=functions.get(extra);
      if(!capability||capability.recipient!==sender)throw new Error('Bridge callback is unavailable to this context');
      if(capability.once)functions.delete(extra);
      let result;
      try{result=hooks.inContext?hooks.inContext(capability.context,capability.action,undefined,value()):capability.action(...value());if(!(result instanceof Promise))return['value',...encode(result,sender,false)];}catch(error){return['thrown',...encode(error,sender,false)];}
      // A promise answers later with a reply to the call, as an invoke does, so the caller makes no call back for it.
      const done=(ok,value)=>{let message;try{message=[ok?'value':'thrown',...encode(value,sender,false)];}catch(error){message=['thrown',...encode(error,sender,false)];}reply(sender,id,message);};
      result.then(value=>done(true,value),error=>done(false,error));
      return['pending'];
    }
    if(kind!=='invoke'||role!=='main')throw new Error('Unknown bridge message');
    enqueue(()=>{const result=invoke(sender,id,extra,value);if(result[0]!=='pending')reply(sender,id,result);});
    return['pending'];
  };
  internal.__omappBridgeClosed=source=>{for(const[id,port]of links)if(port._link?.[0]===source){links.delete(id);port._peerClosed();}for(const[id,request]of pending)if(request.recipient===source){pending.delete(id);request.reject(new Error('Bridge target closed'));}for(const[id,capability]of functions)if(capability.recipient===source&&!capability.persistent)functions.delete(id);};
  // A preload that a new page replaces closes its ports, so their ends in main do not stay.
  internal.__omappBridgeEnd=()=>{for(const id of links.keys())try{send('main','port',0,id);}catch{}};
  let preloadExports,preloadReady;
  internal.__omappImportPreload=()=>preloadExports??(preloadExports=new Promise(resolve=>{preloadReady=resolve;}));
  // As in Electron, an exposed API is frozen deeply, but typed arrays stay writable.
  const freeze=(value,seen=new Set())=>{if(value===null||(typeof value!=='object'&&typeof value!=='function')||ArrayBuffer.isView(value)||seen.has(value))return value;seen.add(value);for(const key of Object.keys(value))freeze(value[key],seen);return Object.freeze(value);};
  internal.__omappSyncBridge=()=>{
    if(typeof role!=='object'||!('renderer'in role))return;
    const source='preload:'+role.renderer;
    for(const[name,[text,buffers]]of Object.entries(call('bridge.exposures'))){
      if(name==='__omappPreload'){if(!preloadExports||preloadReady){preloadExports=decode(text,buffers,source);preloadReady?.(preloadExports);preloadReady=undefined;}continue;}
      if(!Object.hasOwn(globalThis,name))Object.defineProperty(globalThis,name,{value:freeze(decode(text,buffers,source)),configurable:true});
    }
  };
  const preload=typeof role==='object'&&'preload'in role,page='renderer:'+role?.preload;
  if(preload)hooks.frame=(method,...args)=>answer(send('main','frame',0,method,encode(args,'main')),'main');
  if(preload)globalThis.__omappPublishPreload=value=>{native('bridge.preload',...encode(value,page,false,true));try{send(page,'expose');}catch{}};
  const contextBridge={exposeInMainWorld(name,value){
    if(!preload)throw new Error('contextBridge requires a preload context');
    name=String(name);let taken=false;
    try{taken=send(page,'expose',0,name);}catch{}
    if(taken)throw new Error('Cannot bind an API on top of an existing property on the window object');
    native('bridge.expose',name,...encode(value,page,false,true));try{send(page,'expose');}catch{}
  }};
  const ipcMain=emitter;
  const ipc=(target,handlers)=>Object.assign(target,{_handlers:handlers,handle(channel,fn){if(handlers.has(channel))throw new Error(`Attempted to register a second handler for '${channel}'`);handlers.set(channel,fn);},handleOnce(channel,fn){this.handle(channel,(...args)=>{handlers.delete(channel);return fn(...args);});},removeHandler:channel=>handlers.delete(channel)});
  if(role==='main'){ipc(ipcMain,handlers);hooks.ipc=()=>ipc(new EventEmitter(),new Map());}
  const ipcRenderer=emitter;
  if(preload){
    Object.assign(ipcRenderer,{postMessage:(channel,message,transfer=[])=>{send('main','post',0,channel,packet('main',message,transfer));},invoke:(channel,...args)=>{const result=new Promise(resolve=>resolve(rpc('main','invoke',channel,encode(args,'main'))));return queue.length?new Promise(resolve=>enqueue(()=>resolve(result))):result;},send:(channel,...args)=>send('main','event',0,channel,encode(args,'main')),sendSync:(channel,...args)=>answer(send('main','sync',0,channel,encode(args,'main')),'main')});
    // Page objects never enter the preload realm: the preload `document` is a proxy, and the page answers with clones and object handles.
    const remote=(...args)=>answer(send(page,'dom',0,null,encode(args,page)),page);
    const refOf=new WeakMap(),pack=value=>value===globalThis?{$ref:-1}:refOf.has(value)?{$ref:refOf.get(value)}:value;
    const read=value=>Array.isArray(value)?value.map(read):value&&typeof value==='object'&&'$ref'in value?facade(value.$ref):value;
    // A facade with listeners stays alive, so the page keeps its ref.
    const listeners=new WeakMap(),held=new Map();
    const listen=(ref,remove)=>(type,callback,options)=>{
      if(callback==null)return;
      const capture=typeof options==='boolean'?options:!!options?.capture;
      const key=JSON.stringify([ref,String(type),capture]);
      let entries=listeners.get(callback);
      if(!entries)listeners.set(callback,entries=new Map());
      const previous=entries.get(key);
      if(remove){
        if(previous){remote('unlisten',ref,String(type),{listener:previous,capture});entries.delete(key);functions.delete(previous);held.delete(previous);}
        return;
      }
      if(previous||options?.signal?.aborted)return;
      const once=!!options?.once;
      const listener=capability(event=>{
        if(once){entries.delete(key);held.delete(listener);}
        if(typeof callback==='function')callback.call(facade(ref),read(event));
        else callback.handleEvent(read(event));
      },page,once);
      entries.set(key,listener);
      held.set(listener,facade(ref));
      remote('listen',ref,String(type),{listener,capture,once,passive:options?.passive});
      options?.signal?.addEventListener('abort',()=>listen(ref,true)(type,callback,capture),{once:true});
    };
    const released=new Set(),flush=()=>{if(!released.size)return;const ids=[...released];released.clear();try{remote('release',0,null,ids);}catch{}};
    const handles=new FinalizationRegistry(ref=>{if(facades.get(ref)?.deref())return;facades.delete(ref);if(released.add(ref).size===1)queueMicrotask(flush);});
    const invokeOn=(ref,key)=>(...args)=>read(remote('call',ref,key,args.map(pack)));
    const dispatch=ref=>event=>{
      if(refOf.has(event))return remote('call',ref,'dispatchEvent',[pack(event)]);
      if(!(event instanceof Event))throw new TypeError("Failed to execute 'dispatchEvent' on 'EventTarget': parameter 1 is not of type 'Event'.");
      const init={bubbles:event.bubbles,cancelable:event.cancelable,composed:event.composed};
      for(let type=Object.getPrototypeOf(event);type!==Event.prototype;type=Object.getPrototypeOf(type))for(const[key,{get}]of Object.entries(Object.getOwnPropertyDescriptors(type)))if(get)init[key]=event[key];
      const allowed=remote('dispatch',ref,null,{name:event.constructor.name,type:event.type,init});
      if(!allowed)event.preventDefault();
      return allowed;
    };
    const facade=ref=>{
      if(ref===-1)return globalThis;
      let proxy=facades.get(ref)?.deref();
      if(!proxy){
        proxy=new Proxy({},{
          get:(_,key)=>{
            if(typeof key!=='string'||key==='then')return undefined;
            if(key==='addEventListener'||key==='removeEventListener')return listen(ref,key==='removeEventListener');
            if(key==='dispatchEvent')return dispatch(ref);
            const value=remote('get',ref,key);
            return value?.$method?invokeOn(ref,key):read(value);
          },
          set:(_,key,value)=>{if(typeof key!=='string')return false;remote('set',ref,key,pack(value));return true;},
        });
        refOf.set(proxy,ref);facades.set(ref,new WeakRef(proxy));handles.register(proxy,ref);released.delete(ref);
      }
      return proxy;
    };
    globalThis.window??=globalThis;
    // A preload runs only in the main frame.
    globalThis.top=globalThis.parent=globalThis.frames=globalThis;
    Object.defineProperty(globalThis,'document',{get:()=>facade(0),configurable:true});
    // As in Electron, the preload shares the window events and the DOM interfaces with the page. The errors of the preload realm stay in it.
    const own=type=>/^(error|unhandledrejection|rejectionhandled)$/.test(type);
    for(const name of['addEventListener','removeEventListener']){
      const local=globalThis[name].bind(globalThis),shared=listen(-1,name==='removeEventListener');
      globalThis[name]=(type,...rest)=>own(type)?local(type,...rest):shared(type,...rest);
    }
    const local=globalThis.dispatchEvent.bind(globalThis),shared=dispatch(-1);
    globalThis.dispatchEvent=event=>own(event?.type)?local(event):shared(event);
    for(const name of['getComputedStyle','getSelection','matchMedia','postMessage','scroll','scrollBy','scrollTo'])globalThis[name]=invokeOn(-1,name);
    for(const name of['devicePixelRatio','innerHeight','innerWidth','outerHeight','outerWidth','pageXOffset','pageYOffset','screenX','screenY','scrollX','scrollY','visualViewport'])Object.defineProperty(globalThis,name,{get:()=>read(remote('get',-1,name)),configurable:true});
    const html='Anchor Area Audio Body Button Canvas Details Dialog Div Embed FieldSet Form Head Heading HR Html IFrame Image Input Label Legend LI Link Media Meta OList Object OptGroup Option Output Paragraph Picture Pre Progress Quote Script Select Slot Source Span Style Table TableCell TableRow TableSection Template TextArea Title Track UList Video'.replace(/\w+/g,'HTML$&Element');
    for(const name of`Node Element Document DocumentFragment ShadowRoot CharacterData Text Comment Attr Range Selection SVGElement SVGSVGElement UIEvent MouseEvent PointerEvent WheelEvent KeyboardEvent InputEvent FocusEvent TouchEvent DragEvent ClipboardEvent CompositionEvent TransitionEvent AnimationEvent HTMLElement ${html}`.split(' ')){
      if(name in globalThis)continue;
      const set=value=>{Object.defineProperty(globalThis,name,{value,configurable:true,writable:true});return value;};
      Object.defineProperty(globalThis,name,{configurable:true,set,get:()=>set(new Proxy(function(){},{
        get:(_,key)=>key===Symbol.hasInstance?value=>refOf.has(value)&&remote('is',refOf.get(value),name):typeof key==='string'&&key!=='prototype'?read(remote('static',0,name,key)):undefined,
        construct:(_,args)=>read(remote('new',0,name,args.map(pack))),
      }))});
    }
  }
  const webUtils=Object.freeze({getPathForFile(file){if(!(file instanceof File))throw new TypeError('Expected a File');const index=files.get(file);return index===undefined?'':call('bridge.file',index);}});
  const poll=internal.__omappBridgeDrain=()=>{if(queue.length)drain();};poll.pending=()=>pending.size>0||queue.length>0;poll.queued=()=>queue.length>0;
  return{contextBridge,ipcMain,ipcRenderer,webUtils,rpc,send:(id,channel,...args)=>send('preload:'+id,'event',0,channel,encode(args,'preload:'+id)),post:(id,channel,message,transfer)=>{const target='preload:'+id;send(target,'post',0,channel,packet(target,message,transfer));},MessageChannelMain,MessagePortMain,poll};
};
