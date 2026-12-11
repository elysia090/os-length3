// Focus the public mapped ABI at two boundary conditions ordinary ELF intake
// does not select (a zero guest PC and a deliberately shortened RX extent).
// The production compiler and Wasm table do every decode/link/dispatch.
import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {openMapped} from '../userspace.mjs';
const wasm=readFileSync(process.env.SODS_WASM);
function grant(base,array,hint) {
  const bytes=Uint8Array.from(array);
  return {base,size:bytes.length,reuseHint:hint,window(epoch,pc,max){
    if(this.refuse)throw new Error('source unavailable');
    return bytes.slice(Number(pc-base),Number(pc-base)+max);
  }};
}
function owner(grants) {
  const space={generation:{},memory:new WebAssembly.Memory({initial:3}),
    find(pc,epoch){if(epoch!==space.generation)throw Error('changed view');return grants.find(g=>pc>=g.base&&pc<g.base+BigInt(g.size));},
    permits(p,n,mode){return mode==='write'&&p>=0x1f000n&&p+n<=0x20000n;},beginRead(){return false;},beginWrite(){return false;}};
  return space;
}
const exit=n=>[0xb8,60,0,0,0,0xbf,n,0,0,0,0x0f,0x05];
async function final(cpu,space,entry){
  let state=cpu(space,{entry,stack:0x20000n,budget:32}),pcs=[];
  for(let n=0;n<10&&state.kind==='need-code';n++){pcs.push(state.pc);state=await state.resume();}
  assert.equal(state.kind,'syscall');assert.equal(state.number,60n);
  const status=Number(state.args[0]);assert.equal(state.exit(status).status,status);return {status,pcs};
}
test('a source-bearing PC zero and another PC in the same physical bucket remain distinct',async()=>{
  const first=grant(0n,[0xe9,0xfc,0xff,0,0]), next=grant(0x10001n,exit(37));
  assert.deepEqual(await final(await openMapped(wasm),owner([first,next]),0n),{status:37,pcs:[0n,0x10001n]});
});
test('a short grant does not inherit a longer instruction or poison its extension at a colliding hint',async()=>{
  const cpu=await openMapped(wasm),h={},at=0x1000n,short=grant(at,[0xb8],h),complete=grant(at,exit(37),h);
  await assert.rejects(final(cpu,owner([short]),at),WebAssembly.RuntimeError);
  assert.equal((await final(cpu,owner([complete]),at)).status,37);
  await assert.rejects(final(cpu,owner([short]),at),WebAssembly.RuntimeError);
  const s=cpu.cacheStats();assert.equal(s.compilations,3);assert.equal(s.conflicts,2);
});
test('a current source must authorize bytes even when the same hint and PC are warm',async()=>{
  const cpu=await openMapped(wasm),h={},base=0x1000n,a=grant(base,exit(41),h),b=grant(base,exit(41),h);
  assert.equal((await final(cpu,owner([a]),base)).status,41);
  b.refuse=true;await assert.rejects(final(cpu,owner([b]),base),/source unavailable/);
  assert.equal(cpu.cacheStats().instances,1);
});
test('a consumed link cannot install after withdrawal; a cache budget is not an execution right',async()=>{
  const cpu=await openMapped(wasm,{cacheBytes:0}),base=0x1000n,g=grant(base,exit(37)),space=owner([g]);
  const ticket=cpu(space,{entry:base,stack:0x20000n});const work=ticket.resume();space.generation={};
  await assert.rejects(work,/mapped code changed/);await assert.rejects(ticket.resume(),/already consumed/);
  const s=cpu.cacheStats();assert.deepEqual([s.compilations,s.entries,s.instances,s.links],[1,0,0,0]);
  assert.equal((await final(cpu,space,base)).status,37);
});
test('a short read from a chunked grant is not proof of the old executable extent',async()=>{
  const pc=0x1000n,hint={},reads=[];
  function chunked(a){
    const g=grant(pc,a,hint),window=g.window;
    g.window=function(epoch,at,max){
      // Return whole machine words when the request permits; one byte otherwise.
      const room=Math.min(this.size-Number(at-pc),max),n=room<4?1:room-room%4;
      reads.push({max,n});return window.call(this,epoch,at,n);
    };return g;
  }
  const short=chunked([0xb8]),whole=chunked(exit(37)),warm=await openMapped(wasm);
  const cold=await final(await openMapped(wasm),owner([whole]),pc);
  await assert.rejects(final(warm,owner([short]),pc),WebAssembly.RuntimeError);
  const requested=reads.at(-1).max,begin=reads.length;
  assert.deepEqual(await final(warm,owner([whole]),pc),cold);
  assert.deepEqual(reads.slice(begin),[{max:requested,n:12}]); // no second read for cold emission
  const complete=chunked(exit(37)),next=reads.length;
  assert.deepEqual(await final(warm,owner([complete]),pc),cold);
  assert.deepEqual(reads.slice(next),[{max:12,n:12}]); // successful block needs only its proof
  assert.equal(warm.cacheStats().compilations,2);
});
