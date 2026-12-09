import assert from "node:assert/strict";
import test from "node:test";
import {assemble,guest,halt,translate} from "./native-oracle.mjs";
import {native,pipes} from "./native-pipes.mjs";
import {run} from "../src/index.mjs";

const good='mov $37,%edi; '+halt, bad='bad: mov $99,%edi; '+halt;
const vector=(fd,p,count)=>`movabs $${fd},%rdi; ${p}; movabs $${count},%rdx; mov $20,%eax; syscall`;
const at=s=>`lea ${s}(%rip),%rsi`, check=(s,n)=>`${s}; cmp $${n},%rax; jne bad`;
const simple=(body,data='')=>assemble(guest(body+'; '+good+'; '+bad,data));
const chars='.section .rodata\na:.ascii "ax"\nb:.ascii "by"\n.data\n';
const zeros='.bss\n.balign 16\nzeroes:.space 16384\n';
const fd1=1, nil='xor %esi,%esi';

test("writev gathers small pieces into one offer on the actual output description, not the guest fd",async()=>{
  const f=simple(`mov $2,%edi; mov $40,%esi; mov $33,%eax; syscall;
    ${check(vector(fd1,at('vec'),2),3)}; ${check(vector(40,at('vec2'),4),4)}`,
    chars+'vec:.quad a,2,b+1,1\nvec2:.quad a+1,1,0x10000,0,b,2,a,1');
  const {calls}=await pipes(f);assert.deepEqual(calls.map(([fd,b])=>[fd,b.toString()]),[[1,'axy'],[2,'xbya']]);
});

test("descriptor lookup, 32-bit vlen, IOV_MAX, signed size, user address and header faults precede output",async()=>{
  const f=simple([
    [9,nil,0,-9],[0,nil,0,-9],[1,nil,0,0],[1,nil,0x100000000,0],[9,nil,1025,-9],
    [1,nil,1025,-22],[1,at('zeroes'),1024,0],[1,nil,1,-14],
    [1,at('empty'),1,0],[1,at('badZero'),1,-14],[1,at('badLater'),2,-14],
    [1,at('badSigned'),2,-22],[1,at('mixed'),2,-22],
    [0x100000001,at('one'),0x100000001,1],
  ].map(([fd,p,n,rc])=>check(vector(fd,p,n),rc)).join('; '),
    chars+'empty:.quad 0x123450,0\nbadZero:.quad 0x8000000000000000,0\nbadLater:.quad a,2,0x8000000000000000,0\n'+
    'badSigned:.quad a,2,a,0x8000000000000000\nmixed:.quad 0x8000000000000000,0,a,0x8000000000000000\none:.quad a,1\n'+zeros);
  const {calls}=await pipes(f);assert.deepEqual(calls.map(([fd,b])=>[fd,b.toString()]),[[1,'a']]);
});

test("only completed private-pipe chunks survive an unreadable data vector",async()=>{
  for(const [valid,badLength,wanted] of [[3,3,-14],[4096,3,4096],[5000,8,4096],[8192,1,8192]]) {
    const f=simple(check(vector(1,at('vec'),2),wanted),'.data\nvec:.quad buf,'+valid+',0x10000,'+badLength+'\nbuf:.fill '+valid+',1,0x6b');
    const {out,calls}=await pipes(f);assert.deepEqual(out[0],Buffer.alloc(Math.max(0,wanted),0x6b));
    assert.deepEqual(calls.map(([,b])=>b.length),Array(Math.max(0,wanted)/4096).fill(4096));
  }
});

test("short, zero, negative or exceptional transport never retries the current vector",async()=>{
  for(const [answers,rc,lens] of [[[3],3,[4096]],[[0],0,[4096]],[[-32],-32,[4096]],[[4096,-32],4096,[4096,901]],[[4096,1],4097,[4096,901]]]) {
    const f=simple(check(vector(1,at('v'),2),rc),'.data\nv:.quad a,3000,b,1997\na:.fill 3000,1,0x61\nb:.fill 1997,1,0x62');
    const seen=[];assert.equal(await run(translate(f.elf),(fd,data)=>{assert.equal(fd,1);seen.push(data.length);return answers[seen.length-1];}),37);
    assert.deepEqual(seen,lens);
  }
  const f=simple(check(vector(1,at('v'),1),1),chars+'v:.quad a,1');
  let n=0;await assert.rejects(run(translate(f.elf),()=>{++n;throw Error('transport stopped');}),/transport stopped/);assert.equal(n,1);
  await assert.rejects(run(translate(f.elf),()=>2),RangeError); // cannot report more than offered
});

const seam=`PHDRS { code PT_LOAD FLAGS(5); left PT_LOAD FLAGS(6); right PT_LOAD FLAGS(4); guard PT_LOAD FLAGS(0); }
SECTIONS { . = 0x400000; .text : { *(.text) } :code
 . = 0x410000; .left : { *(.left) } :left . = 0x411000; .right : { *(.right) } :right
 . = 0x412000; .guard : { *(.guard) } :guard }`;
test("input record and data may cross adjacent readable mappings, but neither crosses an unreadable guard",async t=>{
  const parts=`.section .left,"aw"
    payload:.ascii "pq"; vectors:.quad span,12,span,4; huge:.quad 0x411000,0x4000000000000000,0,0
    .fill 4070-(.-payload),1,0x53; str:.ascii "1234567890"
    spans:.quad str,12
    .section .right,"a"
    span:.ascii "abcdefgh"; .quad 0x1234; .fill 4080-(.-span),1,0x52; neg:.quad str,0x8000000000000000
    .section .guard,"a"; .space 4096`;
  // Spans starts at offset 4080. In the second vector the upper page supplies
  // "abcdefgh" as an invalid base; the second, negative-len fixture ends in the guard.
  const body=[
    check(vector(1,at('vectors'),2),16),
    check(vector(1,at('spans+8'),1),-14),
    check(vector(1,at('neg'),2),-22),
    check(vector(1,at('neg+8'),2),-14),
    check(vector(1,at('huge'),1),4096), // one-record import caps before the range check
  ].join('; ');
  const f=assemble(guest(body+'; '+good+'; '+bad,parts),seam);
  const {out,calls}=await pipes(f);assert.deepEqual(calls.map(([,b])=>b.length),[16,4096]);
  assert.equal(out[0].subarray(0,16).toString(),'abcdefgh\x34\x12\x00\x00abcd');

  // Multi-iovec range checking differs: Linux 6.8 Azure writes the first page;
  // Linux 7.2 rejects the original range. Keep each result coupled to its full
  // byte stream. Sods specifically rejects it before calling the transport.
  const multi=assemble(guest(vector(1,at('huge'),2)+
    '; cmp $-14,%rax; je refused; cmp $4096,%rax; jne bad; mov $38,%edi; '+halt+
    '; refused: '+good+'; '+bad,parts),seam);
  const n=native(multi);assert.ok([37,38].includes(n.status),'native multi-iovec result: '+n.status);
  assert.equal(n.stderr.length,0);
  assert.deepEqual(n.stdout,n.status===37?Buffer.alloc(0):out[0].subarray(16));
  t.diagnostic('native oversized multi-iovec: '+(n.status===37?'EFAULT, no bytes':'4096 bytes'));
  assert.equal(await run(translate(multi.elf),()=>assert.fail('unexpected multi-iovec transfer')),37);

  // The record's base word is in one mapping and its count in the next.
  // The record describes the last two bytes of left plus two bytes of right.
  const f2=assemble(guest(check(vector(1,at('record'),1),4)+'; '+good+'; '+bad,`
    .section .left,"aw"; .space 4088; record:.quad record+6
    .section .right,"a"; .quad 4; .section .guard,"a"; .space 4096`),seam);
  const result=await pipes(f2);assert.deepEqual([...result.out[0]],[0,0,4,0]);assert.equal(result.calls.length,1);
});

test("a callback cannot make later iovecs get reread; two per-process staging areas do not alias",async()=>{
  const marker='SODS/unique/vector-begin';
  const f=simple(check(vector(1,at('v'),3),4098),`.data
    v:.quad x,4096,y,1,z,1
    x:.ascii "${marker}"; .fill 4096-${marker.length},1,0x58; y:.ascii "Y"; z:.ascii "Z"`);
  const bytes=translate(f.elf), m=await bytes.module(), calls=[];
  // Deliberately mutate the *original* third header after the first piece.
  // This diagnostic fixture owns both the raw instance and its callback.
  const instance=cb=>new WebAssembly.Instance(m,{io:{write:cb}}).exports;
  const start=e=>{const at=e.strings(2);new DataView(e.memory.buffer).setUint32(e.lengths.value,1,true);
    new Uint8Array(e.memory.buffer,at,2).set([65,0]);return e.run(1,0,2,0n,0n);};
  let overlap=false,original;
  const nested=instance((fd,p,n)=>{if(n===2)new Uint8Array(nested.memory.buffer,p,n).fill(0x4e);return n;});
  const outer=instance((fd,p,n)=>{
    assert.equal(fd,1);const data=new Uint8Array(outer.memory.buffer,p,n);
    if(n===4096){
      assert.equal(p,original);assert.equal(Buffer.from(data.subarray(0,marker.length)).toString(),marker);
      new DataView(outer.memory.buffer).setBigUint64(original-16,0x10000n,true);
    }
    if(n===2){assert.equal(start(nested),37);overlap=true;}
    calls.push(Buffer.from(data));return n;});
  const initial=Buffer.from(outer.memory.buffer);original=initial.indexOf(marker);
  assert.ok(original>=16);assert.equal(initial.lastIndexOf(marker),original);
  assert.equal(start(outer),37);assert.equal(overlap,true);
  assert.deepEqual(calls.map(v=>v.length),[4096,2]);assert.equal(calls[1].toString(),'YZ');
});

test("both public output paths reject invalid transport results before Wasm can coerce them",async()=>{
  const one=at('a')+'; mov $1,%edi; mov $1,%edx; mov $1,%eax; syscall';
  for(const call of [one,vector(1,at('v'),1)]) {
    const img=translate(simple(check(call,1),chars+'v:.quad a,1').elf);
    for(const invalid of [4294967297,4294967295,-2147483649,1.9,NaN,Promise.resolve(1),undefined,2]) {
      let calls=0; await assert.rejects(run(img,()=>{calls++;return invalid;}),RangeError);
      assert.equal(calls,1);
    }
    assert.equal(await run(img,()=>1),37);
    const error=Error('host failed');await assert.rejects(run(img,()=>{throw error;}),e=>e===error);
    // Signed-i32 errors survive exactly, without a second callback.
    const negative=translate(simple(check(call,-2147483648),chars+'v:.quad a,1').elf);
    assert.equal(await run(negative,()=>-2147483648),37);
  }
});
