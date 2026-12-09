// Observe actual run() boundaries; never manufacture a retired PC, byte or
// ticket. This is a concrete refinement check for a projection, not a proof
// of Wasm/C, x86 or the compiler. KVM is a separately selected real oracle.
import assert from 'node:assert/strict';
import {compiler,fixture} from './fixture.mjs';
import {openMachine} from '../../../src/machine/cpu/index.mjs';

export async function measured(){
 const f=fixture('proof-bridge'),make=await openMachine(compiler);
 const m=make({profile:'ram-uart-pc-v1',frames:256,physicalBits:39,ram:f.ram,entry:f.syms._start});
 const events=[],work=[],bytes=[],holds=[],valueVisits=[];
 let current=f.syms._start;
 async function toBoundary(){
   for(let i=0;i<128;i++){
     const from=current,w=m.work(),r=await m.run({maxUnits:1});current=r.ip;
     if(from===f.syms.value_site){
       const after=m.work();
       valueVisits.push([Number(after.emitted-w.emitted),Number(after.linked-w.linked)]);
     }
     if(r.status!=='budget')return r;
   }
   throw Error('guest did not reach the next serial or halt boundary');
 }
 for(let i=0;i<2;i++){
   const stop=await toBoundary(),t=stop.request;
   assert.equal(stop.status,'device');assert.equal(t.kind,'uart-tx');assert.equal(stop.ip,f.syms.after_out);
   assert.equal(m.readGpr(7),BigInt(i+1));assert.equal(m.physical8(0x18000n),49);
   assert.equal(m.physical8(f.syms.disjoint),49);assert.equal(m.physical8(f.syms.value_site+1n),t.byte);
   bytes.push(t.byte);events.push('offer:'+t.id+':'+t.byte);work.push(m.work());
   const again=await m.run();assert.equal(again.ip,stop.ip);assert.equal(again.units,0);assert.deepEqual(again.request,t);
   assert.equal(m.devices.reply({...t,id:t.id+1n},true),false);
   if(i===1){const rx=m.devices.receiveCredit();assert.equal(m.devices.reply(rx,0xa7),true);}
   assert.equal(m.devices.reply(t,true),true);events.push('complete:'+t.id+':'+t.byte);assert.equal(m.devices.reply(t,true),false);
   holds.push(again.units);
 }
 const last=await toBoundary();assert.equal(last.status,'halt');assert.equal(m.readGpr(3),0xa7n);
 // Follow the same measured x86 PC, not an aggregate cache hit on some other code.
 assert.deepEqual(valueVisits,[[1,1],[0,0],[1,1]]);
 assert.equal(work[0].writeDrops,0n);assert.ok(work[1].writeDrops>work[0].writeDrops);
 return {f,wire:Buffer.from(bytes),events:events.join(','),ip:last.ip,bx:m.readGpr(3),holds,valueVisits,drops:work[1].writeDrops};
}

// This is a final-state/prefix projection, not observation of the processor's
// internal string iterations. The independent hardware test reads a real #PF frame.
export async function measuredPrefix(){
 const f=fixture('retirement'),make=await openMachine(compiler),left0=9;
 const m=make({frames:256,physicalBits:39,entry:f.syms._start,ram:f.ram,bootArgument:Number(f.syms.repeat_store)});
 const r=await m.run();assert.equal(r.status,'fault');assert.equal(r.vector,14);assert.equal(r.error,2);
 const at=0x21ff1,after=0x22000,remaining=Number(m.readGpr(1)),done=left0-remaining;
 assert.equal(m.control(2),BigInt(after));assert.equal(m.readGpr(7),BigInt(at+4*done));
 const observed=Buffer.from(Array.from({length:20},(_,i)=>m.physical8(BigInt(at+i))));
 const expected=Buffer.from(f.ram.subarray(at,at+20));
 for(let i=0;i<3;i++)expected.writeUInt32LE(0x44332211,4*i);
 assert.deepEqual(observed,expected);
 return {f,ip:r.ip,remaining,observed,projection:['rep',done,remaining,r.ip===f.syms.repeat_store_op?'same':'advanced',r.status].join(':')};
}
