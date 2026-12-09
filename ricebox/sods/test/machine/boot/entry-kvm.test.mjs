import test from 'node:test';import assert from 'node:assert/strict';
import {sample,input,make,runImage,real,state,read} from './input.mjs';
const words=s=>s.split(' ').map(x=>BigInt('0x'+x));
test('physical x86 CPU receives Linux 32-bit handoff, new long-mode tables, live exception frames, PIC IRQ1 and repair',async()=>{
 const k=sample(),p=input(k.image),o=real(p,1024,'irq',[k.syms.irq_window,k.syms.final_hlt]);
 const initial=await make(p);assert.deepEqual([k.syms._start,...state(initial)],words(o[0]));
 const {m,r,window,windowState,observed}=await runImage(k);assert.equal(r.status,'halt');
 assert.deepEqual([window.ip,...windowState],words(o[1]));assert.deepEqual([r.ip-1n,...state(m)],words(o[2]));
 assert.deepEqual(observed,Buffer.from(o[3],'hex'));
});
test('protected-mode #UD and selector #GP saved by real hardware agree bytewise with guest-owned trap frames',async()=>{
 const k=sample('entry32.S'),p=input(k.image),o=real(p,1024,'halt',[0]),m=await make(p),r=await m.run();
 assert.deepEqual([r.ip,...state(m)],words(o[1]));assert.deepEqual(read(m,0x60000,160),Buffer.from(o[2],'hex'));
});
test('real CPU takes a 64-bit gate out of compatibility mode and restores original nonflat SS:ESP with IRETQ',async()=>{
 const k=sample('entry-compat.S'),p=input(k.image),o=real(p,1024,'halt',[0]),m=await make(p),r=await m.run();
 assert.deepEqual([r.ip,...state(m)],words(o[1]));assert.deepEqual(read(m,0x60000,80),Buffer.from(o[2],'hex').subarray(0,80));
 const bad=sample('entry-compat.S',['BAD_CODE=1']),p2=input(bad.image),hw=real(p2,1024,'halt',[0]);
 const reject=await (await make(p2)).run();
 assert.equal(words(hw[1])[0],bad.syms.gp_halt+1n);assert.equal(words(hw[1])[4],83n);
 // Native hardware enters its secondary #GP handler; the bounded Sods profile
 // reports the failed entry instead. Compare its error to the actual #GP frame.
 assert.equal(reject.status,'exception-entry');assert.equal(reject.vector,13);
 assert.equal(BigInt(reject.error),Buffer.from(hw[2],'hex').readBigUInt64LE(72));
});
