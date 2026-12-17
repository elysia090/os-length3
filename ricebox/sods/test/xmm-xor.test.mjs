import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import test from "node:test";
import {assemble,compare,guest,halt,startWitness,translate} from "./native-oracle.mjs";
import {observeGlobals} from "./observe-globals.mjs";
import {run} from "../src/index.mjs";

const mnemonics=["pxor","xorps","xorpd"];
const lanes=[0xefcdab9078563412n,0x001422436586a7c8n,0xffeeaa7755990033n,0xd3c9bc80a0907654n];
const data=`.data\n.p2align 4\nwords: .quad ${lanes.map(x=>"0x"+x.toString(16)).join(",")}\nout: .zero 96`;
const publish=n=>`mov $1,%edi; lea out(%rip),%rsi; mov $${n},%edx; mov $1,%eax; syscall`;
const ok="mov $37,%edi; "+halt;
const words=b=>Array.from({length:b.length/8},(_,i)=>b.readBigUInt64LE(i*8));
const native=f=>{const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);return n;};

test("register XORPS/XORPD/PXOR use both original lanes, preserves its distinct source, other XMM, GPR and flags",async()=>{
  for(const mn of mnemonics)for(const [src,dst,flag,flagBits] of [
    [15,8,"mov $0x7fffffff,%ebx; add $1,%ebx",0x894n],
    [8,15,"mov $0,%ebx; sub $1,%ebx",0x95n],
    [3,12,"mov $0x7fffffff,%ebx; add $1,%ebx",0x894n],
    [12,3,"mov $0,%ebx; sub $1,%ebx",0x95n]]) {
    const f=assemble(guest(`movups words(%rip),%xmm${src}; movups words+16(%rip),%xmm${dst}
      movups %xmm${dst},%xmm7; movabs $0x87bca750fefa9312,%r12; ${flag}
      ${mn} %xmm${src},%xmm${dst}; movups %xmm${dst},out(%rip); movups %xmm${src},out+16(%rip)
      movups %xmm7,out+32(%rip); mov %r12,out+48(%rip); ${publish(0)}
      and $0x8d5,%r11d; mov %r11,out+56(%rip); ${publish(64)}; ${ok}`,data));
    const r=await compare(f);assert.equal(r.status,37);
    assert.deepEqual(words(Buffer.concat(r.output[0])),[lanes[0]^lanes[2],lanes[1]^lanes[3],
      lanes[0],lanes[1],lanes[2],lanes[3],0x87bca750fefa9312n,flagBits]);
  }
});

test("self XOR clears both dirty lanes and never invalidates a known register jump",async()=>{
  for(const mn of mnemonics)for(const reg of [0,15]) {
    const f=assemble(guest(`movups words(%rip),%xmm${reg}; lea landing(%rip),%r12;
      ${mn} %xmm${reg},%xmm${reg}; jmp *%r12; landing: movups %xmm${reg},out(%rip); ${publish(16)}; ${ok}`,data));
    const r=await compare(f);assert.equal(r.status,37);assert.deepEqual(Buffer.concat(r.output[0]),Buffer.alloc(16));
  }
});

test("a cold fragment reads the same process XMM registers and returns both changed lanes",async()=>{
  for(const mn of mnemonics) {
    const f=assemble(guest(`movups words(%rip),%xmm8; movups words+16(%rip),%xmm15
      lea site(%rip),%rbp; call *%rbp; movups %xmm15,out(%rip); movups %xmm8,out+16(%rip)
      ${publish(32)}; ${ok}; ud2; site: ${mn} %xmm8,%xmm15; ret`,data));
    const n=native(f), image=translate(f.elf), out=[];
    assert.equal(n.status,37);assert.equal(await run(image,(fd,b)=>{assert.equal(fd,1);out.push(Buffer.from(b));return b.length;}),37);
    assert.deepEqual(Buffer.concat(out),n.stdout);assert.deepEqual(words(n.stdout),[lanes[2]^lanes[0],lanes[3]^lanes[1],...lanes.slice(0,2)]);
    assert.equal(image.work.compiled,1);
  }
});

test("aligned memory XOR and unprefixed MMX PXOR stay outside the register profile",async()=>{
  for(const opcode of ["pxor words(%rip),%xmm0","xorps words(%rip),%xmm0","xorpd words(%rip),%xmm0","pxor %mm1,%mm2",".byte 0xf0,0x66,0x0f,0xef,0xc0"]) {
    const locked=opcode[0]===".";
    for(const skip of [false,true]) {
      const f=assemble(guest(`mov $${skip?0:1},%edi; test %edi,%edi; je done; ${opcode}
        done: mov $37,%r14d; ${ok}`,data)), n=native(f);
      if(locked&&!skip)assert.equal(n.signal,"SIGILL");else assert.equal(n.status,37);
      const {instance:{exports:e}}=await WebAssembly.instantiate(observeGlobals(translate(f.elf).bytes,[["after",14]]),{io:{write(){assert.fail();}}});
      if(skip)assert.equal(startWitness(e,1,0,1),37);
      else {assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);assert.equal(e.after.value,0n);}
    }
  }
});

test("floating spellings operate on signaling-NaN payloads, signed zeros and infinities as uninterpreted bits",async()=>{
  const bits=[0x7ff0000000000021n,0x800000007f800001n,0xfff0000000000000n,0x8000000000000000n];
  for(const mn of ["xorps","xorpd"]){
    const f=assemble(guest(`movups src(%rip),%xmm13; movups src+16(%rip),%xmm2
      ${mn} %xmm13,%xmm2; movups %xmm2,out(%rip); movups %xmm13,out+16(%rip); ${publish(32)}; ${ok}`,
      ".data\n.p2align 4\nsrc:.quad "+bits.map(x=>"0x"+x.toString(16)).join(",")+"\nout:.space 32"));
    const a=await compare(f);assert.deepEqual(words(Buffer.concat(a.output[0])),[bits[0]^bits[2],bits[1]^bits[3],bits[0],bits[1]]);
  }
});

test("the old equality and direction flags survive a nonself XORPD",async()=>{
  const f=assemble(guest(`movups words(%rip),%xmm12; movups words+16(%rip),%xmm3
    cmp %eax,%eax; std; xorpd %xmm3,%xmm12; jne lost
    ${publish(0)}; mov %r11,%r13; cld; and $0xcd5,%r13d; mov %r13,out(%rip)
    ${publish(8)}; ${ok}; lost: cld; mov $99,%edi; ${halt}`,data));
  const a=await compare(f);assert.equal(a.status,37);assert.deepEqual(words(Buffer.concat(a.output[0])),[0x444n]);
});
