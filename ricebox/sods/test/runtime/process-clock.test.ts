import assert from "node:assert/strict";
import {wasmNumber} from './startup-observation.ts';
import test from "node:test";
import {assemble,guest,halt,translate} from "./native-oracle.ts";
import {native} from "./native-pipes.ts";
import {run} from "../../src/sdk/index.ts";
import type {ProgramImage} from "../../src/sdk/index.ts";

const end="mov $37,%edi; "+halt;
const put=(p: string,n: number)=>`mov $1,%eax; mov $1,%edi; lea ${p}(%rip),%rsi; mov $${n},%edx; syscall`;
const clock=(p: string,id="0")=>`movabs $${id},%rdi; lea ${p}(%rip),%rsi; mov $228,%eax; syscall`;
function records(n: number,cold=false) {
  const calls=Array.from({length:n},(_,i)=>cold
    ? `lea record+${i*24}(%rip),%rsi; call *fn(%rip); mov %rax,record+${i*24+16}(%rip)`
    : `${clock("record+"+(i*24),"0x100000000")}; mov %rax,record+${i*24+16}(%rip)`).join("\n");
  // The indirect calls follow a loop that translates what they reach.
  const heat=cold?'mov $4000,%ebx; heat: lea 2f(%rip),%r14; jmp *body(%rip); 2: dec %ebx; jnz heat':'';
  return assemble(guest(`${heat}; ${calls}; ${put("record",24*n)}; ${end}
    warmed: lea 1(%rbx),%edx; jmp *%r14
    later: movabs $0x100000000,%rdi; mov $228,%eax; syscall; ret`,
    '.data\nrecord:.fill '+24*n+',1,0xa5\nfn:.quad later\nbody:.quad warmed'));
}
async function execute(image: ProgramImage,clockSource?: ()=>number){
  const chunks: Buffer[]=[];const status=await run(image,(fd,bytes)=>{assert.equal(fd,1);chunks.push(Buffer.from(bytes));return bytes.length;},
    clockSource===undefined?{}:{realtimeMilliseconds:clockSource});
  assert.equal(status,37);return Buffer.concat(chunks);
}
function words(buf: Buffer,pos: number): [bigint,bigint,bigint]{return [buf.readBigInt64LE(pos),buf.readBigInt64LE(pos+8),buf.readBigInt64LE(pos+16)];}
function parts(ms: number): [bigint,bigint,bigint]{const t=BigInt(ms),rem=((t%1000n)+1000n)%1000n;return [(t-rem)/1000n,rem*1000000n,0n];}
test("an actual realtime sample at each request: Linux and the ordinary public run both report current UTC",async()=>{
  const f=records(2),im=translate(f.elf),lo=Date.now();const linux=native(f);assert.equal(linux.status,37);
  const web=await execute(im),hi=Date.now();
  for(const [buf,isMs] of [[linux.stdout,false],[web,true]] as const)for(const i of [0,24]){
    const [sec,ns,rc]=words(buf,i);assert.equal(rc,0n);assert.ok(ns>=0n&&ns<1000000000n);
    if(isMs)assert.equal(ns%1000000n,0n);const read=Number(sec*1000n+ns/1000000n);
    assert.ok(read>=Math.min(lo,hi)-1000&&read<=Math.max(lo,hi)+1000,"UTC outside surrounding wall readings");
  }
});
test("independent per-request samples normalize both sides of the epoch, without caching or a monotonic clamp",async()=>{
  const samples=[0,-1,999,-1000,-1001,1000,Number.MAX_SAFE_INTEGER,-Number.MAX_SAFE_INTEGER];const image=translate(records(samples.length).elf);
  let n=0;const out=await execute(image,()=>samples[n++]);assert.equal(n,samples.length);
  samples.forEach((ms,i)=>assert.deepEqual(words(out,i*24),parts(ms)));
});
test("two process-local providers and root/cold revisits use the same compiled image, never a retained old sample",async()=>{
  const image=translate(records(3,true).elf);const before=image.bytes;let a=0,b=0;
  const [x,y]=await Promise.all([execute(image,()=>1000+ ++a),execute(image,()=>2000+ ++b)]);
  assert.equal(a,3);assert.equal(b,3);for(let i=0;i<3;i++){assert.deepEqual(words(x,i*24),parts(1001+i));assert.deepEqual(words(y,i*24),parts(2001+i));}
  const built=image.work.compiled;assert.ok(built>0,'both processes ran translated code');await execute(image,()=>-2001);
  assert.equal(image.work.compiled,built);assert.deepEqual(image.bytes,before);
});

const edges='ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); d PT_LOAD FLAGS(6); r PT_LOAD FLAGS(4); } SECTIONS { . = 0x100401000; .text : { *(.text) } :t . = 0x100410000; .data : { *(.data) } :d . = 0x100412000; .end : { *(.end) } :r }';
function seam(n: number,writableNext=false){return assemble(guest(`${clock("boundary-"+n)}; mov %rax,rc(%rip)
    ${put("rc",8)}; ${put("boundary-16",16)}; ${put("boundary",16)}; ${end}`,
    '.data\nrc:.quad -213\n.fill 8184,1,0xa5\n.section .end,"a"\nboundary:.fill 4096,1,0x79'),writableNext?edges.replace('r PT_LOAD FLAGS(4)','r PT_LOAD FLAGS(6)'):edges);}
test("16-byte timespec crosses writable or read-only pages exactly; fault exposes only the permitted prefix",async()=>{
  const ms=-1234567890123,expected=Buffer.alloc(16);const [s,ns]=parts(ms);expected.writeBigInt64LE(s);expected.writeBigInt64LE(ns,8);
  for(const n of [0,1,4,7,8,9,12,15,16]){
    const f=seam(n),im=translate(f.elf);let calls=0;const got=await execute(im,()=>{++calls;return ms;});
    const kernel=native(f);assert.equal(kernel.status,37);assert.equal(calls,1);
    for(const bytes of [got,kernel.stdout]){
      assert.equal(bytes.readBigInt64LE(),n===16?0n:-14n);
      assert.deepEqual(bytes.subarray(8,24-n),Buffer.alloc(16-n,0xa5));assert.deepEqual(bytes.subarray(24),Buffer.alloc(16,0x79));
    }
    assert.deepEqual(got.subarray(24-n,24),expected.subarray(0,n));
    if(n>=8)assert.ok(kernel.stdout.readBigInt64LE(24-n)>0n);
  }
});
test("two adjacent writable mappings receive both halves of the same sampled record",async()=>{
  const n=7,ms=-1001,f=seam(n,true);const out=await execute(translate(f.elf),()=>ms);
  const expected=Buffer.alloc(16);const [sec,ns]=parts(ms);expected.writeBigInt64LE(sec);expected.writeBigInt64LE(ns,8);
  const raw=native(f);assert.equal(raw.status,37);
  for(const data of [out,raw.stdout]){
    assert.equal(data.readBigInt64LE(),0n);assert.deepEqual(data.subarray(8,24-n),Buffer.alloc(16-n,0xa5));
    assert.deepEqual(data.subarray(24-n+16),Buffer.alloc(n,0x79));
  }
  assert.deepEqual(out.subarray(24-n,24-n+16),expected);
});
test("ordinary launches acquire no timestamp before the first request and resample the physical source at the second",async()=>{
  const im=translate(records(2).elf),snapshot=Date.now;let calls=0;
  try{Date.now=()=>[1001,-1001][calls++];const out=await execute(im);assert.equal(calls,2);
    assert.deepEqual(words(out,0),parts(1001));assert.deepEqual(words(out,24),parts(-1001));
  }finally{Date.now=snapshot;}
});
test("unsupported IDs and invalid physical clocks cannot fabricate a time; write transport is never a clock fallback",async()=>{
  const supported=translate(records(1).elf);
  for(const value of [0.125,NaN,Infinity,Number.MAX_SAFE_INTEGER+1,Promise.resolve(0),0n]){
    // JS callers can cross the typed clock boundary with the wrong result.
    await assert.rejects(()=>Reflect.apply(run,undefined,[supported,()=>assert.fail(),{realtimeMilliseconds:()=>value}]),TypeError);
  }
  const fault=new Error("clock offline");await assert.rejects(run(supported,()=>assert.fail(),{realtimeMilliseconds:()=>{throw fault;}}),e=>e===fault);
  const raw=(await WebAssembly.instantiate(supported.bytes,{io:{write(){assert.fail();}}})).instance.exports;
  assert.throws(()=>wasmNumber(raw,'run',1,0,1,0n,0n),WebAssembly.RuntimeError);
  // CPU time is real on Linux but not available here. Never substitute another clock.
  const alt=assemble(guest(`${clock("record","2")}; ${end}`,'.data\nrecord:.zero 16'));assert.equal(native(alt).status,37);
  let calls=0;await assert.rejects(run(translate(alt.elf),()=>assert.fail(),{realtimeMilliseconds:()=>++calls}),WebAssembly.RuntimeError);
  assert.equal(calls,0);
});
test("the monotonic clocks have their own source, and unknown IDs fail as on Linux",async()=>{
  const ids=["1","4","6","7","10","12","16","99"];
  const f=assemble(guest(`${ids.map((id,i)=>`${clock("record+"+24*i,id)}; mov %rax,record+${24*i+16}(%rip)`).join("\n")}; ${put("record",24*ids.length)}; ${end}`,
    '.data\nrecord:.zero '+24*ids.length));
  let calls=0;const before=performance.now(),out=await execute(translate(f.elf),()=>++calls),raw=native(f).stdout;
  assert.equal(calls,0,'a realtime source does not set the monotonic clock');
  for(let i=0;i<ids.length;i++){
    const [seconds,ns,result]=words(out,24*i),ms=Number(seconds)*1000+Number(ns)/1e6;
    assert.equal(result,words(raw,24*i)[2],"clock "+ids[i]);
    if(result===0n)assert.ok(ms>=Math.floor(before)&&ms<=performance.now());
  }
});
