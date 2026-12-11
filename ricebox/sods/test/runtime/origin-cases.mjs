import {open,run} from '../../src/index.mjs';
import {imageState} from '../../src/image.mjs';
const opts={argv:['guest'],env:[],randomBytes:new Uint8Array(16)};
const toJSON=x=>JSON.stringify(x,(_,v)=>typeof v==='bigint'?String(v)+'n':v);
const check=(t,m)=>{if(!t)throw Error(m);};
export async function verifyOrigin(compiler,elf){
 const tr=await open(compiler),a=tr(elf);
 // Two ordinary programs of the same size: only the file's emitted message differs.
 const marker=new TextEncoder().encode('READY\n'), changed=new Uint8Array(elf);
 let replacements=0;
 for(let i=0;i+marker.length<=changed.length;i++)
   if(marker.every((v,j)=>changed[i+j]===v)){changed.set(new TextEncoder().encode('OTHER\n'),i);replacements++;}
 check(replacements===1,'fixture message');
 const b=tr(changed), a2=tr(elf);
 const fileA=new Uint8Array(9000), fileB=fileA.slice();fileB[fileB.length-1]=1;
 const declared=bytes=>({files:[{path:'/origin',bytes}]});
 const n1=tr(elf,declared(fileA)),n2=tr(elf,declared(fileB));
 const all=[a,b,a2,n1,n2];
 const states=()=>all.map(im=>({...im.work,...imageState(im).learning.stats()}));
 async function create(im,bytes){
  let e;const rows=[];
  const io={io:{write(fd,p,n){rows.push([fd,Array.from(new Uint8Array(e.memory.buffer,p>>>0,n>>>0))]);return n;}}};
  e=bytes?(await WebAssembly.instantiate(im.bytes,io)).instance.exports:new WebAssembly.Instance(await im.module(),io).exports;
  return {e,rows};
 }
 const seen=[];
 async function pair(wrong,right,label,bytes,message,late=false) {
  const {e,rows}=await create(right,bytes), before=toJSON(states()),slots=e.__indirect_function_table.length;
  let err,reads=[];
  // Observe the genuine Wasm reader; no answer or returned byte is substituted.
  const supplied={...e,sods_root_read(at){reads.push(at);return e.sods_root_read(at);}};
  try {wrong.connect(supplied);}catch(exc){err=exc;}
  check(err instanceof TypeError && String(err).includes('origin'),'wrong generated root must be rejected before connecting: '+label);
  check(e.__indirect_function_table.length===slots && toJSON(states())===before && e.sods_work(10)===0n,
        'failed match changed owner work, shared state or table');
  if(late)check(reads.length>=3 && reads[2]===8192,'mismatching tail was not checked');
  const accepted=[];const resume=right.connect({...e,sods_root_read(at){accepted.push(at);return e.sods_root_read(at);}}),args=new TextEncoder().encode('guest\0'),ptr=e.strings(args.length)>>>0;
  new Uint8Array(e.memory.buffer,ptr,args.length).set(args);new DataView(e.memory.buffer).setUint32(e.lengths.value>>>0,args.length-1,true);
  let code=e.run(1,0,args.length,0n,0n),binds=0;while(code===-2){check(++binds<=4,'resume bound');code=await resume();}
  check(code===37&&rows.length===1&&rows[0][0]===1&&new TextDecoder().decode(Uint8Array.from(rows[0][1]))===message,'correct owner output');
  const proofBytes=accepted.reduce((count,at)=>count+Math.min(4096,e.sods_root_size.value-at),0);
  check(proofBytes===e.sods_root_size.value,'valid raw root did not supply its complete original frame');
  seen.push({label,binds,bytes,reads,acceptedChunks:accepted.length,acceptedBytes:proofBytes});
 }
 await pair(a,b,'equal-size program A/B',false,'OTHER\n');await pair(b,a,'equal-size program B/A',true,'READY\n');
 await pair(n1,n2,'same program, file differs beyond 8 KiB',false,'READY\n',true);
 await pair(n2,n1,'reverse file difference',true,'READY\n',true);
 const {e}=await create(a,true);a2.connect(e);e.sods_discard();
 const stale=await create(a,false), length=stale.e.__indirect_function_table.length;
 stale.e.sods_discard();let denied=false;try{a.connect(stale.e);}catch(error){denied=error instanceof TypeError && String(error).includes('origin');}
 check(denied&&stale.e.__indirect_function_table.length===length,'retired owner accepted');
 const hi=[], factory=WebAssembly.Instance,known=await a.module();let verified=0,created=0;
 WebAssembly.Instance=function(module,imports){
  const instance=new factory(module,imports);
  if(module!==known)return instance;created++;
  const e=instance.exports;return {exports:{...e,sods_root_read(...args){verified++;return e.sods_root_read(...args);}}};
 };
 try{check(await run(a,(_,x)=>{hi.push(Array.from(x));return x.length;},opts)===37&&hi.length>0,'public wrapper');}
 finally{WebAssembly.Instance=factory;}
 check(created===1&&verified===0,'known high-level root must not scan its frame');
 return {seen,canonicalTwins:true,retiredRefused:true,publicExit:37,knownRootInstances:created,highLevelOriginReads:verified};
}
