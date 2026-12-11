import test from 'node:test';
import assert from 'node:assert/strict';
import {openMachine} from '../../../src/machine/cpu/index.mjs';
import {compiler,fixture,args,observe,data} from './fixture.mjs';
import {runHardware} from './hardware.mjs';
import {faults,halts,shadows,area} from './retirement-cases.mjs';
const create=await openMachine(compiler),f=fixture('retirement'),w=fixture('windows');
test('identical RAM on real x86: scalar faults, RMW permissions, partial REP and late instruction fetch',async()=>{
  for(const [name] of faults){
    const a=f.syms[name],m=create(args(f,a)),r=await m.run(),h=runHardware(f,a,'halt',0x20000,0xa000);
    const frame=h.data;assert.equal(r.status,'fault',name);assert.equal(r.vector,frame.readUInt32LE(0),name);
    assert.equal(r.error,frame.readUInt32LE(4),name);assert.equal(r.ip,frame.readBigUInt64LE(8),name);
    // RF is set in a saved hardware fault frame and does not belong to the
    // preceding retired arithmetic. DF and every arithmetic flag are compared.
    assert.equal(m.readFlags()&0xcd5n,frame.readBigUInt64LE(16)&0xcd5n,name);
    for(const [i,reg] of [0,1,6,7].entries())assert.equal(m.readGpr(reg),frame.readBigUInt64LE(24+8*i),name);
    assert.equal(m.control(2),frame.readBigUInt64LE(56),name);assert.deepEqual(area(m),h.bytes,name);
  }
});
test('real scalar and string success: GPRs, physical pages, control state and defined flags',async()=>{
  for(const name of [...halts,'alu_widths']){
    const a=f.syms[name],m=create(args(f,a)),r=await m.run(),h=runHardware(f,a,'halt',0x20000,0xa000);
    assert.equal(r.status,h.status,name);assert.deepEqual(observe(m,r),h.regs,name);assert.deepEqual(area(m),h.bytes,name);
    if(name==='string_widths')assert.deepEqual(data(m),h.data,name);
    if(name==='alu_widths'){
      const d=data(m);
      for(const [i,mask] of [0x8d5n,0x8c5n,0x8c5n,0x8c5n,0x8d5n,0x8d5n].entries())
        assert.equal(d.readBigUInt64LE(8*i)&mask,h.data.readBigUInt64LE(8*i)&mask,'ALU flag word '+i);
    }
  }
});
test('a real source bus exit precedes a bad destination; swapping the operands faults before any bus access',async()=>{
  for(const name of ['bus_src_bad_dst','bad_src_bus_dst']){
    const a=f.syms[name],m=create(args(f,a)),r=await m.run(),h=runHardware(f,a,'bus',0x20000,0xa000);
    if(name==='bus_src_bad_dst'){assert.equal(h.status,'bus');assert.equal(r.status,'bus');assert.equal(r.ip,h.regs[16]);}
    else{assert.equal(h.status,'halt');assert.equal(r.vector,h.data.readUInt32LE(0));assert.equal(r.ip,h.data.readBigUInt64LE(8));}
    assert.deepEqual(area(m),h.bytes);
  }
});
test('real KVM interrupt windows across STI, MOV SS and POPF, then resume the same vCPU',async()=>{
  for(const [name] of [...shadows,['sti_cli']]){
    const a=w.syms[name],m=create(args(w,a)),r=await m.run({untilInterruptible:true});
    const h=runHardware(w,a,'resume',0x18000,8);assert.equal(r.status,h.status,name);assert.deepEqual(observe(m,r),h.regs,name);
    if(h.status==='interrupt-window'){
      const end=await m.run();assert.equal(end.status,'halt');assert.deepEqual(observe(m,end),h.observations[1].regs,name);
    }else assert.equal(h.observations.length,1,name);
  }
});
test('real interruptible REP: verify each observed whole-element prefix and final bytes, not an implementation-specific burst length',async t=>{
  const a=w.syms.sti_rep,m=create(args(w,a)),r=await m.run({untilInterruptible:true});
  const h=runHardware(w,a,'resume',0x20000,8192);
  for(const [status,ip,c,di,bytes] of [[r.status,r.ip,m.readGpr(1),m.readGpr(7),area(m,0x20000,8192)],
                                      [h.status,h.regs[16],h.regs[1],h.regs[7],h.bytes]]){
    assert.equal(status,'interrupt-window');const n=8192-Number(c);
    assert.ok(n>=1&&n<=8192);assert.equal(ip,n===8192?w.syms.after_rep:w.syms.window_rep);assert.equal(di,0x20000n+BigInt(n));
    const wanted=Buffer.from(w.ram.subarray(0x20000,0x22000));wanted.fill(0x66,0,n);assert.deepEqual(bytes,wanted);
  }
  t.diagnostic('elements at first window: physical '+(8192n-h.regs[1])+', virtual '+(8192n-m.readGpr(1)));
  const end=await m.run(),hw=h.observations[1];assert.equal(end.status,hw.status);
  assert.deepEqual(observe(m,end),hw.regs);assert.deepEqual(area(m,0x20000,8192),hw.bytes);assert.deepEqual(hw.bytes,Buffer.alloc(8192,0x66));
});
test('pending KVM window and faulting first REP source: original fault frame wins, nothing copied',async()=>{
  const a=f.syms.sti_fault,m=create(args(f,a)),r=await m.run({untilInterruptible:true}),h=runHardware(f,a,'window',0x20000,0xa000);
  assert.equal(h.status,'halt');assert.equal(r.status,'fault');assert.equal(r.vector,h.data.readUInt32LE(0));
  assert.equal(r.error,h.data.readUInt32LE(4));assert.equal(r.ip,h.data.readBigUInt64LE(8));assert.equal(m.readGpr(1),h.data.readBigUInt64LE(32));
  assert.deepEqual(area(m),h.bytes);
});
