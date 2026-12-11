// Normal execution and architecturally single-stepped execution are two real
// measurements. Never substitute a stepped result for the ordinary result.
import test from 'node:test';
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {openMachine} from '../../../src/machine/cpu/index.mjs';
import {compiler,fixture,args,observe} from './fixture.mjs';
import {runHardware} from './hardware.mjs';
import {area,scalarCopy} from './retirement-cases.mjs';

test('MOVSD on the same bytes: normal Linux and KVM, per-element KVM trace, and the explicit non-fast virtual machine',async t=>{
  const make=await openMachine(compiler),f=fixture('retirement'),a=f.syms.alias_matrix;
  let groups=0,ordinary=0,samples=0;
  // Number of VA pages between the addresses: 0 is the same VA, 1 a
  // physically independent destination, 4 and 8 map the original physical page.
  for(const [gap,offset,back,n,passes] of [
    [0,7,0,2,1],[0,7,0,147,1],[0,-7,1,147,1],[1,7,0,17,1],
    [4,7,0,1,1],[4,7,0,2,1],[4,7,0,17,1],[8,7,0,147,1],[4,-7,1,147,1],
    [4,-7,0,17,1],[4,7,1,17,1],[8,19,0,2,1],[4,7,0,147,2]
  ]){
    const src=back?1600:128,dst=src+offset,stride=back?-4:4,si=0x23000+src,di=0x23000+gap*4096+dst;
    const destinationPage=gap===1?0x24000:0x23000;
    [si,di,n,back,passes].forEach((v,i)=>f.ram.writeUInt32LE(v,0x19000+4*i));
    const input=f.ram.subarray(0x28000,0x2a000),model=Buffer.from(input);
    scalarCopy(model,src,dst+(gap===1?4096:0),n,4,stride);
    const expected=model.subarray(gap===1?4096:0,gap===1?8192:4096);
    const label=[gap,offset,back,n,passes].join('/');
    const m=make(args(f,a)),vr=await m.run();assert.equal(vr.status,'halt',label);
    assert.deepEqual(area(m,destinationPage,4096),expected,label);
    const normal=runHardware(f,a,'halt',destinationPage,4096);
    const native=execFileSync(process.env.NATIVE_STRING,[gap,src,dst,n,back,passes].map(String),
                              {input,timeout:2000,killSignal:'SIGKILL'});
    assert.deepEqual(normal.bytes,native,'ordinary KVM and ordinary local hardware: '+label);
    assert.deepEqual(normal.regs,observe(m,vr),label);
    if(gap<=1 || offset*stride<=0 || Math.abs(offset)>=4*n)assert.deepEqual(normal.bytes,expected,label);
    if(!normal.bytes.equals(expected))groups++;
    ordinary++;
    if(passes!==1)continue;
    const stepped=runHardware(f,a,'element-step',destinationPage,4096);
    assert.deepEqual(stepped.bytes,expected,label);assert.deepEqual(stepped.regs,normal.regs,label);
    assert.equal(stepped.steps.length,n+1,label);
    for(let i=0;i<=n;i++)assert.deepEqual(stepped.steps[i],
      [i===n?f.syms.alias_after:f.syms.alias_instruction,BigInt(n-i),BigInt(si+i*stride),BigInt(di+i*stride)],label);
    samples+=stepped.steps.length;
  }
  t.diagnostic('ordinary native/KVM page matches: '+ordinary+'; differed from elemental order: '+groups+
    '; actual individually checked REP boundary tuples: '+samples);
});
