import test from 'node:test';import assert from 'node:assert/strict';
import {openMachine} from '../../../src/machine/cpu/index.mjs';
import {compiler,fixture,args,checkTransition,data} from './fixture.mjs';
const machine=await openMachine(compiler);
test('RAM program changes mode with its own GDTR, CRs, MSR and far jump; register and flag witnesses are not host initializers',async()=>{
  const f=fixture('transition'),a=await machine(args(f));const r=await a.run();checkTransition(a,r);
  assert.ok(a.work().emitted<a.work().decoded);assert.equal(a.work().decoded,45n);
});
test('runtime CPUID is a declared guest profile; guest ZF/CF conditional paths and ordinary memory stores execute',async()=>{
  const f=fixture('registers'),a=await machine(args(f));const r=await a.run();
  assert.equal(r.status,'halt');const x=data(a);
  assert.equal(x.readUInt32LE(0),1);assert.equal(x.toString('ascii',4,16),'SodsCoreWasm');
  assert.equal(x.readUInt32LE(16),96);assert.equal(x.readUInt32LE(20),0x80000008);
  assert.equal(x.readUInt32LE(24),0x24100800);assert.equal(x.readUInt32LE(28),(48<<8)|39);
  assert.equal(x.readUInt32LE(32),0x12345681);
});
test('privileged state failures stop on their x86 instruction without running the rest; valid preceding effects remain',async()=>{
  const f=fixture('faults');
  for(const [name,vec] of [['bad_msr',13],['bad_cr0',13],['bad_lme',13],['und',6],['overlength',13],['max_length',0],['known_msr',0],['legal_efer',0]]){
    const m=await machine(args(f,f.syms[name])),r=await m.run();
    assert.equal(r.status,vec?'fault':'halt',name);assert.equal(r.vector,vec,name);assert.equal(r.error,0,name);
    assert.equal(m.control(0),0x11n);assert.equal(m.control(4),0n);assert.equal(m.control(8),name==='bad_lme'?0x900n:0n);
  }
});
test('warm units reuse proved code, ordinary data stores do not evict it, and an actual code write cannot execute stale bytes',async()=>{
  const f=fixture('reuse'),m=machine(args(f,f.syms.stable));let last;
  while(m.readGpr(0)<6n){last=await m.run({maxUnits:1});assert.equal(last.status,'budget');}
  const before=m.work();
  const batch=await m.run({maxUnits:8});assert.equal(batch.status,'budget');assert.equal(batch.units,8);
  const after=m.work();assert.deepEqual([after.emitted,after.decoded,after.linked],[before.emitted,before.decoded,before.linked]);
  assert.equal(after.hits-before.hits,8n);assert.equal(after.dispatches-before.dispatches,1n);assert.equal(after.watchedWrites,0n);
  assert.equal((await m.run()).status,'halt');assert.equal(m.readGpr(0),36n);
  const privateOther=machine(args(f,f.syms.changed));assert.equal((await privateOther.run()).status,'halt');
  assert.equal(privateOther.readGpr(0),42n);assert.equal(privateOther.work().watchedWrites,1n);
  assert.equal(m.readGpr(0),36n);
});
test('a real guest provides user and kernel code, selectors, flags mask, GS bases, and its actual return path',async()=>{
  const f=fixture('fast-call'),m=machine(args(f)),r=await m.run();assert.equal(r.status,'halt');
  const x=data(m);assert.deepEqual([0,2,4,6].map(i=>x.readUInt16LE(i)),[0x3b,0x33,0x3b,0x18]);
  assert.equal(x.readBigUInt64LE(8),0x603n);assert.equal(x.readBigUInt64LE(16),0x9e3bf48720a1c65dn);
  assert.equal(x.readBigUInt64LE(24),f.syms.returned_user);assert.equal(x.readBigUInt64LE(32),0x603n);
  assert.equal(x.readBigUInt64LE(40),2n);assert.equal(x.readBigUInt64LE(48),x.readBigUInt64LE(16));
  assert.equal(x.readBigUInt64LE(56),0x7128aa63c5f3104bn);assert.equal(m.segment(1,0),24n);
  assert.equal(m.work().hits>0n,true);
});
test('32-bit paging modes use real RAM; legacy WP, PAE latched PDPT, NXE/reserved bits and atomic CR3 failure',async()=>{
  const f=fixture('paging');
  for(const [name,vector,error] of [['pae_latched',0,0],['pae_nx_enabled',0,0],['pae_nx_reserved',14,9],
                                     ['pae_rejected',13,0],['legacy',0,0],['strict_wp',14,3]]){
    const m=machine(args(f,f.syms[name])),r=await m.run();assert.equal(r.status,vector?'fault':'halt',name);
    assert.equal(r.vector,vector,name);assert.equal(r.error,error,name);
    const x=data(m);if(name==='pae_latched')assert.deepEqual([0,4,8].map(i=>x.readUInt32LE(i)),[0,0x21a04e15,0x5067a9c1]);
    if(name==='pae_nx_enabled')assert.equal(x.readUInt32LE(0),0x5067a9c1);
    if(name==='legacy')assert.equal(x.readUInt32LE(0),0x20a1c65d);
    if(name==='pae_rejected')assert.equal(m.control(3),0x5820n);
    if(name==='pae_nx_reserved')assert.equal(m.control(2),0x40003000n);
  }
});
test('CPL3 cannot use supervisor-only operations; invalid user jump retains its instruction PC; TR reflects the guest GDT',async()=>{
  const f=fixture('ring-rights');
  for(const name of Object.keys(f.syms).filter(k=>k.startsWith('user_'))){
    const m=machine(args(f,f.syms[name])),r=await m.run();assert.equal(r.status,'fault',name);
    assert.equal(r.vector,name==='user_ud2'?6:name.startsWith('user_ss')?12:13,name);assert.equal(r.error,0,name);
    assert.equal(m.segment(1,0),0x3bn);assert.equal(m.readGpr(4),name==='user_ss'?0x1000000000000000n:0x1e000n);
    assert.deepEqual([0,1,2,3].map(i=>m.task(i)),[64n,0x1b000n,0x67n,0x8bn]);
  }
});
test('each of the 16 specialized branch conditions reports its own bit, including signed overflow, borrow and parity',async()=>{
  const f=fixture('branches');
  for(const [name,o,c,z,s,p] of [['signed_max',1,0,0,1,1],['zero',0,1,1,0,1],['min_minus_one',1,0,0,0,1],
                                  ['borrow',0,1,0,1,0],['equal_16',0,0,1,0,1]]){
    const m=machine(args(f,f.syms[name])),r=await m.run();assert.equal(r.status,'halt',name);const x=data(m);
    const wanted=[o,c,z,c||z,s,p,s^o,(s^o)||z].flatMap(bit=>[bit,1-bit]);
    assert.deepEqual(wanted.map((_,i)=>x.readUInt32LE(4*i)),wanted,name);
  }
});
test('real software can toggle and restore RFLAGS.ID through the guest stack; AH selects the upper byte',async()=>{
  const f=fixture('id-flags'),m=machine(args(f)),r=await m.run();assert.equal(r.status,'halt');
  const x=data(m);assert.deepEqual([0,4,8,12].map(i=>x.readUInt32LE(i)),[2,0x200002,2,0x5c]);
});
test('unimplemented, an architectural invalid instruction, absent physical memory, and a skipped operation remain distinct',async()=>{
  const f=fixture('profile');
  for(const [name,status] of [['unsupported','unsupported'],['architectural','fault'],['skipped','halt'],['nonresident','bus']]){
    const m=machine(args(f,f.syms[name])),r=await m.run();assert.equal(r.status,status,name);
    assert.equal(r.vector,name==='architectural'?6:0);
    if(name==='unsupported'||name==='skipped')assert.equal(m.readGpr(0),1n);
  }
});
test('entry snapshots ordinary input once and refuses shared/detached bytes; private instances never share guest RAM',async()=>{
  const f=fixture('transition'),first=machine(args(f)),second=machine(args(f));
  f.ram.fill(0);assert.equal((await first.run()).status,'halt');assert.equal((await second.run()).status,'halt');
  assert.equal(first.readGpr(11),0x9e3bf48720a1c65dn);assert.equal(second.readGpr(11),first.readGpr(11));
  assert.throws(()=>machine({...args(f),ram:new Uint8Array(new SharedArrayBuffer(16))}),TypeError);
  const gone=new Uint8Array(16);structuredClone(gone.buffer,{transfer:[gone.buffer]});
  assert.throws(()=>machine({...args(f),ram:gone}),TypeError);
});
test('null SS in long-mode kernel accepts RPL0 only; rejected selector does not replace the old stack segment',async()=>{
  const f=fixture('ring-rights');
  for(const [name,ok] of [['kernel_zero',true],['kernel_nullss',false]]){
    const m=machine(args(f,f.syms[name])),r=await m.run();assert.equal(r.status,ok?'halt':'fault',name);
    assert.equal(r.vector,ok?0:13);assert.equal(r.error,0);assert.equal(m.segment(2,0),ok?0n:16n);
  }
});
test('protected short branches with a 16-bit operand size wrap only taken targets; the ordinary high arm also executes',async()=>{
  const f=fixture('branch-width');
  for(const [name,want] of [['taken_jump',93],['taken_jz',93],['untaken_jnz',11],['normal_jump',45],['normal_jz',45]]){
    const m=machine(args(f,f.syms[name])),r=await m.run();assert.equal(r.status,'halt');
    assert.equal(m.readGpr(3),BigInt(want),name);assert.equal(r.ip<0x10000n,want===93,name);
  }
});
