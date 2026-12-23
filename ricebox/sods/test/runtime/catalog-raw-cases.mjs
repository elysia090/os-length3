import {open,run} from '../../src/index.mjs';
import {instantiate} from '../../src/engine.mjs';
import {imageState} from '../../src/image.mjs';
const ok=(v,label)=>{if(!v)throw Error(label);};
const same=(a,b,label)=>ok(JSON.stringify(a,(_,v)=>typeof v==='bigint'?`${v}n`:v)===JSON.stringify(b,(_,v)=>typeof v==='bigint'?`${v}n`:v),label);
const opts={argv:['guest'],env:[],randomBytes:new Uint8Array(16)};
const names=['decoded','emittedInstructions','regionBuilds','regionBindings','compiledRetired'];
const work=e=>Object.fromEntries(names.map((k,i)=>[k,BigInt.asUintN(64,e.sods_work([2,24,20,22,9][i]))]));
function argumentsFor(e){const b=new TextEncoder().encode('guest\0');const p=e.strings(b.length)>>>0;new Uint8Array(e.memory.buffer,p,b.length).set(b);new DataView(e.memory.buffer).setUint32(e.lengths.value>>>0,b.length-1,true);return [1,0,b.length,0n,0n];}
function snapshot(engine){return {...engine.context(),retired:engine.work().retired};}
export async function verifyCatalogRaw(compiler,fixtures,cancelTurn=async()=>{}){
 const translate=await open(compiler), results=[];
 let actual=0;
 const original=WebAssembly.compile;
 WebAssembly.compile=function(b){actual++;return original.call(WebAssembly,b);};
 try{
  // Every raw caller owns its instance. Only the adapter's exact metadata hook
  // is synchronous; actual code generation is still a genuine public -2.
  async function raw(image,expected,{checkHook=false,collectOnly=false}={}){
   const chunks=[], phases=[];
   const e=new WebAssembly.Instance(await image.module(),{io:{write(fd,p,n){chunks.push([fd,[...new Uint8Array(e.memory.buffer,p>>>0,n>>>0)]]);return n;}}}).exports;
   ok(e.sods_program_connect(0,0)===0,'invalid/aliased slot rejected');
   let resume;
   if(collectOnly)ok(e.sods_learning_enable(0)===1,'collect without consume');
   else resume=image.connect({...e,sods_program_check(owner,ticket,pc,phase,left){
    phases.push({owner,ticket,pc,phase,left,units:e.sods_work(10)});
    if(left!==0)ok(e.sods_work(10)+BigInt(left>>>0)===0xffff_ffffn,'raw metadata preserves residual execution fuel');
    ok(e.sods_program_check(owner+1n,ticket,pc,phase,left)===0,'other owner is not current');
    ok(e.sods_program_check(owner,ticket,pc,phase,left+1)===0,'residual fuel exact');
    if(checkHook){ok(e.sods_run(0)===7,'execution reentry rejected');ok(e.sods_start()===0,'start reentry rejected');ok(e.sods_program_resume()===-1,'raw resume reentry rejected');ok(e.sods_mapped_new(0n,0n,0,0,0,0,0)===0,'owner replacement reentry rejected');ok(e.sods_mapped_enter(owner)===0,'context reentry rejected');ok(e.sods_bind(ticket,0)===0,'binding reentry rejected');}
    return e.sods_program_check(owner,ticket,pc,phase,left);
   }});
   let status=e.run(...argumentsFor(e)), first=status, turns=0;
   while(status===-2&&resume){ok(++turns<20,'bounded actual bind requests');status=await resume();}
   ok(status===37,`raw status ${status}`);same(chunks,expected,'raw real output');
   if(resume){let rejected=false;try{await resume();}catch{rejected=true;}ok(rejected,'terminal resume rejected');}
   return {e,first,turns,phases,work:work(e)};
  }
  const direct=translate(fixtures.direct);
  const d=await raw(direct,[[1,[79,75,10]]],{checkHook:true});ok(d.first===37&&d.turns===0,'synchronous raw37');ok(d.phases.some(p=>p.phase===1)&&d.phases.at(-1).phase===3,'internal Catalog then terminal');
  results.push({case:'sync37',phases:d.phases.map(p=>p.phase),retired:d.e.sods_work(0)});
  for(const sequence of [['raw','raw'],['high','raw'],['raw','high']]){
   const image=translate(fixtures.cold), binds=[], priorInstance=WebAssembly.Instance;
   WebAssembly.Instance=function(m,i){if(i?.engine)binds.push({m,memory:i.engine.memory});return new priorInstance(m,i);};
   try{
    let before,compiles,firstRaw;
    for(let i=0;i<2;i++){
     if(i===1){before={...image.work};compiles=actual;}
     if(sequence[i]==='raw'){
      const r=await raw(image,[[1,[82,69,65,68,89,10]]],{checkHook:true});ok(r.first===-2&&r.turns===1,'true cold -2 one bind');
      ok(r.work.regionBindings===1n&&r.work.compiledRetired===4n,'actual bound code retires four');
      if(i===1)for(const k of ['decoded','emittedInstructions','regionBuilds'])ok(r.work[k]===0n,`warm raw ${k}`);
      firstRaw??=r;
     }else{const out=[];ok(await run(image,(fd,b)=>{out.push([fd,[...b]]);return b.length;},opts)===37,'high37');same(out,[[1,[82,69,65,68,89,10]]],'high output');}
     if(i===1){ok(actual===compiles,'warm actual compile0');for(const k of ['decoded','emitted','units','compiled'])ok(image.work[k]===before[k],`warm image ${k}`);ok(image.work.links===before.links+1,'new owner bind1');}
    }
    ok(binds.length===2&&binds[0].m===binds[1].m&&binds[0].memory!==binds[1].memory,'same code independent live RAM');
    results.push({case:sequence.join('->'),work:image.work,binds:binds.length,phases:firstRaw.phases.length});
   }finally{WebAssembly.Instance=priorInstance;}
  }
  // Observation without a consumer must not introduce a metadata suspension.
  const observerImage=translate(fixtures.direct), observer=await raw(observerImage,[[1,[79,75,10]]],{collectOnly:true});
  ok(observer.first===37&&observer.e.sods_catalog_request(0)===0n,'observer run never NeedCatalog');ok(observer.e.sods_catalog_export()>0,'observer captures actual entries');
  results.push({case:'collect-only',retired:observer.e.sods_work(0)});
  // Zero fuel and each ordinary finite prefix use the real CPU in both arms.
  const image=translate(fixtures.cold);await run(image,(_,b)=>b.length,opts);
  const cache=imageState(image).learning;
  for(let budget=0;budget<=16;budget++){
   const e=instantiate(await image.module(),(_,b)=>b.length,{},cache),ref=instantiate(await image.module(),(_,b)=>b.length);
   e.start(opts);e.compileEntries();ref.start(opts);
   let left=budget,stop,steps=0;const before=e.work();
   do{
    const at=e.work().units;stop=e.run(left);left-=Number(e.work().units-at);
    if(stop.code===11)e.serviceCatalog();else if(stop.code===6)ok(await e.compilePending(),'finite bind');else break;
    ok(++steps<50,'bounded metadata chain');
   }while(left>=0);
   const rs=ref.run(budget);ok(stop.code===rs.code,'same finite reason');same(snapshot(e),snapshot(ref),'same finite real state');
   if(!budget){ok(steps===0&&e.work().fetched===0n&&e.work().decoded===0n,'B0 no metadata or CPU work');same(e.work(),before,'B0 no counters');}
   e.discard();ref.discard();
  }
  results.push({case:'finite-prefixes',count:17});
  // An actual compiler completion can arrive after disposal; it may populate
  // immutable same-Image content but may never bind into the retired process.
  const cancelled=translate(fixtures.cold);let e;
  e=new WebAssembly.Instance(await cancelled.module(),{io:{write(){throw Error('cancelled owner output');}}}).exports;
  const resume=cancelled.connect(e);ok(e.run(...argumentsFor(e))===-2,'cancel at actual cold');
  let release,seen;const entered=new Promise(r=>seen=r);
  WebAssembly.compile=function(b){actual++;const promise=original.call(WebAssembly,b);return promise.then(m=>new Promise(r=>{release=()=>r(m);seen();}));};
  const pending=resume();await entered;await cancelTurn();e.sods_discard();release();let refused=false;try{await pending;}catch{refused=true;}ok(refused,'late completion refused');ok(e.sods_loop_request()===0n,'retired owner no pending publication');
  WebAssembly.compile=function(b){actual++;return original.call(WebAssembly,b);};
  const restored=await raw(cancelled,[[1,[82,69,65,68,89,10]]]);ok(restored.work.regionBindings===1n,'fresh owner binds normally after prior disposal');
  results.push({case:'discard-late-completion',fresh:37});
  return results;
 }finally{WebAssembly.compile=original;}
}
