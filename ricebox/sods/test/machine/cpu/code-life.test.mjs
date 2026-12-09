import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import test from 'node:test';
import {openMachine} from '../../../src/machine/cpu/index.mjs';
import {compiler,fixture,args,data} from './fixture.mjs';
import {lifeCases,words} from './code-life-cases.mjs';

const create=await openMachine(compiler),f=fixture('code-life'),unit={maxUnits:1};
const diff=(a,b,k)=>b[k]-a[k];
const expected=new Map(lifeCases);
function result(m,r,want){
  assert.equal(r.status,'halt'); assert.deepEqual(words(data(m),want.length),want);
}
async function run(name){
  const m=create(args(f,f.syms[name])),r=await m.run({maxUnits:32768});
  result(m,r,expected.get(name)); return m;
}
test('warm exits do not decode, link, walk or evict code for unrelated guest writes or INVLPG',async()=>{
  for(const name of ['warm_plain','warm_data','warm_neighbour','warm_nohit','warm_noncanonical']){
    const m=create(args(f,f.syms[name])); let begin,end,r;
    for(let i=0;i<1024;i++){
      r=await m.run(unit);
      if(r.status==='halt')break;
      assert.equal(r.status,'budget');
      if(r.ip===f.syms.hot){
        if(m.readGpr(1)===44n)begin=m.work();
        if(m.readGpr(1)===8n)end=m.work();
      }
    }
    result(m,r,[]);assert.equal(m.readGpr(3),144n);assert.ok(begin&&end);
    for(const k of ['emitted','decoded','linked','walks','writeDrops','mapDrops','slotEvictions'])
      assert.equal(diff(begin,end,k),0n,name+' '+k);
    assert.equal(diff(begin,end,'writeChecks'),name==='warm_neighbour'?36n:0n);
    assert.equal(diff(begin,end,'mapRequests'),name==='warm_nohit'?36n:0n);
    assert.equal(diff(begin,end,'tlbDrops'),0n);
  }
});
test('physical aliases invalidate both overlapping starts, not their neighbour; include the second page',async()=>{
  for(const name of ['alias_write','rep_alias_write']){const a=(await run(name)).work();assert.equal(a.writeDrops,2n);assert.equal(a.writeChecks,3n);}
  const b=(await run('split_write')).work();assert.equal(b.writeDrops,1n);assert.equal(b.writeChecks,2n);
});
test('the current writer commits once, then executes its rewritten, serialized next page by fallthrough',async()=>{
  assert.equal(f.syms.fallthrough%4096n,0n);assert.equal(f.syms.fallthrough-f.syms.write_and_fall,7n);
  const m=await run('self_fallthrough');assert.equal(m.physical8(f.syms.number_after_cut+1n),73);
  assert.ok(m.work().writeDrops>=3n);
});
test('hardware-maintained A/D writes to an instruction byte invalidate the actual translated branch',async()=>{
  const m=await run('ad_writes');assert.equal(m.physical8(f.syms.ad_pte),0x73);
  assert.equal(m.work().writeDrops,2n);
});
test('old virtual leaf dependencies survive TLB replacement and keep a separate same-physical alias correct',async()=>{
  const hit=(await run('remap_resident')).work(),miss=(await run('remap_after_tlb_eviction')).work();
  assert.equal(hit.mapDrops,1n);assert.equal(miss.mapDrops,1n);
  assert.equal(hit.tlbDrops,1n);assert.equal(miss.tlbDrops,0n);
});
test('subpage invalidation relates to the resolved 4K/2M/1G leaf, even after its TLB entry was replaced',async()=>{
  for(const [name,oldDrops,tlb,other] of [
    ['leaf_4k',0n,0n,null],['huge_2m',4n,2n,null],['huge_2m_evict',4n,1n,0x4412000n],
    ['huge_1g',2n,1n,null],['huge_1g_evict',2n,0n,0x840012000n],
  ]){
    const m=create(args(f,f.syms[name])); let r,visits=0,before=null;
    for(let steps=0;steps<512;steps++){
      r=await m.run(unit);
      if(before){
        const now=m.work();for(const k of ['decoded','emitted','linked','walks'])assert.equal(diff(before,now,k),0n,name+' other leaf '+k);
        before=null;
      }
      if(r.status==='halt')break;
      assert.equal(r.status,'budget');
      if(other!==null&&r.ip===other&&++visits===2)before=m.work();
    }
    result(m,r,expected.get(name));assert.equal(visits,other===null?0:2);
    const w=m.work();assert.equal(w.mapDrops,oldDrops,name);assert.equal(w.tlbDrops,tlb,name);
  }
});
test('real reachable targets survive repeated unit-slot and both reverse-index victim rotations',async()=>{
  assert.ok((await run('rotate_slots')).work().slotEvictions>256n);
  const p=fixture('watch-pressure');
  for(const selector of [0,1]){
    const m=create(args(p,selector));result(m,await m.run({maxUnits:32768}),[2560,17]);
    const w=m.work();assert.ok(w.watchEvictions>256n);assert.equal(w.slotEvictions,0n);
    assert.equal(w.writeDrops,0n);assert.equal(w.writeChecks,selector?4n:0n);
  }
});

// This raw linker witnesses the actual compile→install boundary, not a
// separate guest implementation. openMachine does not expose physical writes.
async function raw(bytes,ram,bootArgument=0){
  const e=(await WebAssembly.instantiate(bytes)).instance.exports;
  assert.equal(e.initPhysical(ram.length/4096,39),1);
  new Uint8Array(e.memory.buffer,e.seedRange(0n,ram.length),ram.length).set(ram);
  assert.equal(e.cpuContext(),0n);assert.equal(e.boot32(0x10000n,Number(bootArgument)),1);assert.equal(e.cpuContext(),1n);
  const t=e.__indirect_function_table,b=t.grow(e.unitCapacity());assert.equal(e.bindUnitTable(b),1);
  async function build(){
    const n=e.compileUnit();assert.ok(n);
    return (await WebAssembly.instantiate(new Uint8Array(e.memory.buffer,e.unitAddress(),n),{cpu:e})).instance.exports.execute;
  }
  function publish(fn){const id=e.installUnit();if(id)t.set(b+id-1,fn);return id;}
  async function step(){
    if(e.dispatchUnits(1))return;
    assert.equal(e.cpuStatus(),0);assert.ok(publish(await build()));assert.equal(e.dispatchUnits(1),1);
  }
  return {e,build,publish,step};
}
test('a changed candidate cannot publish; a same-page write outside its bytes does not cancel it',async()=>{
  const seed=Buffer.alloc(0x20000);seed.set([0xb8,37,0,0,0,0xf4],0x10000);
  for(const overlaps of [false,true]){
    const {e,build,publish,step}=await raw(compiler,seed),fn=await build();
    assert.equal(e.putPhysical8(overlaps?0x10001n:0x1003fn,73),1);assert.equal(!!publish(fn),!overlaps);
    await step();assert.equal(e.cpuStatus(),1);assert.equal(e.readGpr(0),overlaps?73n:37n);
    assert.equal(e.codeWriteDrops(),overlaps?1n:0n);
    assert.equal(e.unitsEmitted(),overlaps?2n:1n);
  }
});
test('a real walker A or D update during compilation prevents that pending branch from publishing',async()=>{
  for(const dirty of [false,true]){
    const {e,step,build,publish}=await raw(compiler,f.ram,f.syms.ad_writes);
    for(let i=0;e.readRip()!==f.syms.ad_branch&&i<64;i++)await step();
    assert.equal(e.readRip(),f.syms.ad_branch);assert.equal(e.getPhysical8(f.syms.ad_pte),0x13);
    if(dirty)assert.equal(e.readLinear8(0x420000n),0);
    const pending=await build(),before=e.codeWriteDrops();
    if(dirty)assert.equal(e.writeOperand(0x420000n,1,0,1,0n),0);else assert.equal(e.readLinear8(0x420000n),0);
    assert.equal(e.getPhysical8(f.syms.ad_pte),dirty?0x73:0x33);
    assert.equal(publish(pending),0);assert.equal(e.codeWriteDrops()-before,1n);
    await step();assert.equal(e.readRip(),dirty?f.syms.ad_dirty:f.syms.ad_accessed);
  }
});
test('a real CR3 selection cannot resurrect a stale PC when its 64-bit context tag wraps',async()=>{
  const p=fixture('epoch-roll'),normal=create(args(p));
  result(normal,await normal.run(),[37,73]); // shipping module and ordinary hardware use no test hook
  assert.ok(!WebAssembly.Module.exports(await WebAssembly.compile(compiler)).some(x=>x.name==='placeAtLastEpoch'));
  const {e,step}=await raw(readFileSync(process.env.MACHINE_CPU_EPOCH_WITNESS),p.ram);let resets=0;
  for(let i=0;!e.cpuStatus()&&i<128;i++){
    const force=[p.syms.select_first,p.syms.select_second].includes(e.readRip());
    if(force){e.placeAtLastEpoch();assert.equal(BigInt.asUintN(64,e.cpuContext()),(1n<<64n)-1n);resets++;}
    await step();if(force)assert.equal(e.cpuContext(),1n);
  }
  assert.equal(resets,2);assert.equal(e.cpuStatus(),1);
  assert.equal(e.getPhysical8(0x18000n),37);assert.equal(e.getPhysical8(0x18004n),73);
});
