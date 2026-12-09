import test from 'node:test';import assert from 'node:assert/strict';
import {mkdtempSync,writeFileSync,rmSync} from 'node:fs';import {tmpdir} from 'node:os';import {join} from 'node:path';
import {execFileSync} from 'node:child_process';
import {openMachine} from '../../../src/machine/cpu/index.mjs';
import {compiler,fixture,entry,args,observe,checkTransition,data} from './fixture.mjs';
const machine=await openMachine(compiler);
function run(f,arg=0){
  const dir=mkdtempSync(join(tmpdir(),'sods-hw-core-'));
  try{const path=join(dir,'ram');writeFileSync(path,f.ram);
    const s=execFileSync(process.env.KVM_CORE,[path,entry.toString(16),arg.toString(16)],{encoding:'utf8',timeout:2000,killSignal:'SIGKILL'}).trim().split('\n');
    const r=s[0].split(' ').map(x=>BigInt('0x'+x));assert.equal(r.length,30);
    return {regs:r,data:Buffer.from(s[1],'hex')};
  }finally{rmSync(dir,{recursive:true,force:true});}
}
test('genuine protected entry to IA-32e: same RAM bytes, all 30 CPU observations and physical guest output',async()=>{
  const f=fixture('transition'),h=run(f),m=await machine(args(f)),r=await m.run();
  checkTransition(m,r);assert.deepEqual(observe(m,r),h.regs);assert.deepEqual(data(m),h.data);
});
test('CPUID advertises only virtual contract, exercised subset matches processor; no demand to spoof its physical vendor',async()=>{
  const f=fixture('registers'),h=run(f),m=await machine(args(f));assert.equal((await m.run()).status,'halt');
  const x=data(m);assert.notEqual(h.data.toString('ascii',4,16),x.toString('ascii',4,16));
  assert.equal(h.data.readUInt32LE(16)&96,x.readUInt32LE(16));
  assert.equal(h.data.readUInt32LE(24)&0x24100800,x.readUInt32LE(24));
  assert.ok((h.data.readUInt32LE(28)>>8&255)>=48);assert.equal(h.data.readUInt32LE(32),x.readUInt32LE(32));
});
test('faulting privileged input independently enters the real #GP/#UD handlers at their actual fault PCs',async()=>{
  const f=fixture('faults');
  for(const [name,v] of [['bad_msr',13],['bad_cr0',13],['bad_lme',13],['und',6],['overlength',13],['max_length',0],['known_msr',0],['legal_efer',0]]){
    const arg=f.syms[name],h=run(f,arg),m=await machine(args(f,arg)),r=await m.run();
    if(v){
      assert.equal(r.vector,v,name);assert.equal(h.regs[0],BigInt(v),name);assert.equal(r.error,h.data.readUInt32LE(0));
      assert.equal(r.ip,BigInt(h.data.readUInt32LE(4)),name);
    }else{assert.equal(r.status,'halt',name);assert.deepEqual(observe(m,r),h.regs,name);}
  }
});
test('same short loops on real CPU independently check warm data and the normal changed-code control',async()=>{
  const f=fixture('reuse');
  for(const target of [f.syms.stable,f.syms.changed]){
    const h=run(f,target),m=machine(args(f,target)),r=await m.run();
    assert.equal(r.status,'halt');assert.deepEqual(observe(m,r),h.regs);assert.deepEqual(data(m),h.data);
  }
});
test('actual CPU crosses CPL0/CPL3 twice, enforces its flags mask, and swaps GS using the same guest-owned fast-call program',async()=>{
  const f=fixture('fast-call'),h=run(f),m=machine(args(f)),r=await m.run();
  assert.equal(r.status,'halt');assert.deepEqual(data(m),h.data);assert.deepEqual(observe(m,r),h.regs);
});
test('real protected-mode PAE and legacy MMU: independent loaded-PDPTE snapshot, WP, NXE, CR3 rollback and actual fault PCs',async()=>{
  const f=fixture('paging');
  for(const [name,vec] of [['pae_latched',0],['pae_nx_enabled',0],['pae_nx_reserved',14],
                             ['pae_rejected',13],['legacy',0],['strict_wp',14]]){
    const h=run(f,f.syms[name]),m=machine(args(f,f.syms[name])),r=await m.run();
    if(!vec){assert.equal(r.status,'halt',name);assert.deepEqual(data(m),h.data,name);assert.deepEqual(observe(m,r),h.regs,name);}
    else{
      assert.equal(r.status,'fault',name);assert.equal(r.vector,vec);assert.equal(h.regs[0],BigInt(vec));
      assert.equal(r.error,h.data.readUInt32LE(0),name);assert.equal(r.ip,BigInt(h.data.readUInt32LE(4)),name);
      assert.equal(m.control(2),BigInt(h.data.readUInt32LE(8)),name);assert.equal(m.control(3),BigInt(h.data.readUInt32LE(12)),name);
    }
  }
});
test('actual user-mode faults leave their exact RIP/CS/RSP in hardware-constructed exception frames on the guest-owned ring-0 stack',async()=>{
  const f=fixture('ring-rights');
  for(const name of Object.keys(f.syms).filter(k=>k.startsWith('user_'))){
    const a=f.syms[name],h=run(f,a),m=machine(args(f,a)),r=await m.run();
    assert.equal(r.status,'fault',name);assert.equal(BigInt(r.vector),h.regs[0],name);
    assert.equal(r.error,h.data.readUInt32LE(0),name);assert.equal(r.ip,h.data.readBigUInt64LE(8),name);
    assert.equal(m.segment(1,0),BigInt(h.data.readUInt32LE(16)),name);assert.equal(m.readGpr(4),h.data.readBigUInt64LE(24),name);
  }
});
test('actual x86 branch and flag matrix includes both signed and unsigned overflow and compares every output word',async()=>{
  const f=fixture('branches');
  for(const name of ['signed_max','zero','min_minus_one','borrow','equal_16']){
    const a=f.syms[name],h=run(f,a),m=machine(args(f,a)),r=await m.run();
    assert.equal(r.status,'halt',name);assert.deepEqual(data(m),h.data,name);assert.deepEqual(observe(m,r),h.regs,name);
  }
});
test('independent CPU agrees on guest ID-flag detection/restoration and upper-byte-register selection',async()=>{
  const f=fixture('id-flags'),h=run(f),m=machine(args(f)),r=await m.run();
  assert.deepEqual(data(m),h.data);assert.deepEqual(observe(m,r),h.regs);
});
test('an actual kernel null-SS load with RPL0 succeeds; RPL3 takes #GP on that MOV, not the later HLT',async()=>{
  const f=fixture('ring-rights');
  for(const name of ['kernel_zero','kernel_nullss']){
    const a=f.syms[name],h=run(f,a),m=machine(args(f,a)),r=await m.run();
    if(name==='kernel_zero'){assert.equal(r.status,'halt');assert.deepEqual(observe(m,r),h.regs);}
    else{assert.equal(BigInt(r.vector),h.regs[0]);assert.equal(r.ip,h.data.readBigUInt64LE(8));}
  }
});
test('the real high and low branch destinations return distinct values and instruction PCs in protected mode',async()=>{
  const f=fixture('branch-width');
  for(const name of ['taken_jump','taken_jz','untaken_jnz','normal_jump','normal_jz']){
    const a=f.syms[name],h=run(f,a),m=machine(args(f,a)),r=await m.run();
    assert.deepEqual(observe(m,r),h.regs,name);
  }
});
