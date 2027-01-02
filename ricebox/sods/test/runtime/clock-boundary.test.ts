import assert from 'node:assert/strict';
import {wasmMemory} from './startup-observation.ts';
import test from 'node:test';
import {readFileSync} from 'node:fs';
import {assemble,guest,halt,translate} from './native-oracle.ts';
import {native} from './native-pipes.ts';
import {run} from '../../src/sdk/index.ts';
import {attach} from '../../src/sdk/engine.ts';
import type {ProgramImage} from '../../src/sdk/index.ts';
import type {EngineExports} from '../../src/sdk/abi.ts';
import {meterCalls,parseMeterIdentity} from './loader-meter.ts';

const clock=(address: string,id='0')=>`movabs $${id},%rdi; lea ${address}(%rip),%rsi; mov $228,%eax; syscall`;
const put=(address: string,length: number)=>`mov $1,%eax; mov $1,%edi; lea ${address}(%rip),%rsi; mov $${length},%edx; syscall`;
const end='mov $37,%edi; '+halt;
const script='ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); d PT_LOAD FLAGS(6); } SECTIONS { . = 0x100401000; .text : { *(.text) } :t . = 0x100410000; .data : { *(.data) } :d }';
const timespec=(milliseconds: number)=>{const t=BigInt(milliseconds),r=(t%1000n+1000n)%1000n,b=Buffer.alloc(16);b.writeBigInt64LE((t-r)/1000n);b.writeBigInt64LE(r*1000000n,8);return b;};
async function output(image: ProgramImage,provider: ()=>number){const chunks: Buffer[]=[];assert.equal(await run(image,(fd,b)=>{assert.equal(fd,1);chunks.push(Buffer.from(b));return b.length;},{realtimeMilliseconds:provider}),37);return Buffer.concat(chunks);}

test('every byte prefix before an unmapped page is visible, and the single sample is never repeated',async()=>{
  const ms=-31536000000001,expected=timespec(ms);
  for(let n=0;n<=16;n++){
    const f=assemble(guest(`${clock('boundary-'+n)}; mov %rax,rc(%rip); ${put('rc',8)}; ${put('boundary-16',16)}; ${end}`,'.data\nrc:.quad 0\n.fill 8184,1,0xa5\nboundary:'),script);
    const linux=native(f);assert.equal(linux.status,37);assert.equal(linux.stdout.length,24);
    let calls=0;const out=await output(translate(f.elf),()=>{calls++;return ms;});assert.equal(calls,1);
    for(const bytes of [out,linux.stdout]){assert.equal(bytes.readBigInt64LE(),n===16?0n:-14n);assert.deepEqual(bytes.subarray(8,24-n),Buffer.alloc(16-n,0xa5));}
    assert.deepEqual(out.subarray(24-n),expected.subarray(0,n));
  }
});

test('clock IDs use signed low32 bits; a clock without a source is refused before sampling',async()=>{
  for(const id of ['0','5','0x100000000','0x8000000000000000','0xffffffff00000000']){
    const f=assemble(guest(`${clock('record',id)}; mov %rax,record+16(%rip); ${put('record',24)}; ${end}`,'.data\nrecord:.zero 24'));
    const n=native(f);assert.equal(n.status,37);assert.equal(n.stdout.readBigInt64LE(16),0n);
    let calls=0;const out=await output(translate(f.elf),()=>{calls++;return -1001;});assert.equal(calls,1);assert.deepEqual(out.subarray(0,16),timespec(-1001));assert.equal(out.readBigInt64LE(16),0n);
  }
  for(const id of ['2','3','8','9','11','0xffffffff','0x80000000','0x100000002']){
    const f=assemble(guest(`${clock('record',id)}; ${end}`,'.data\nrecord:.fill 16,1,0x5a'));
    let calls=0;await assert.rejects(run(translate(f.elf),()=>assert.fail(),{realtimeMilliseconds:()=>{calls++;return 123;}}),WebAssembly.RuntimeError);assert.equal(calls,0);
  }
});

test('private observation counts the actual fixed sixteen-byte operation and leaves all state unchanged',async()=>{
  const f=assemble(guest(`${clock('record')}; ${clock('record+16')}; ${put('record',32)}; ${end}`,'.data\nrecord:.fill 32,1,0xa5'));
  const meterPath=process.env.SODS_CLOCK_METER;
  assert(meterPath,'set SODS_CLOCK_METER to the built clock identity');
  const image=translate(f.elf),plain=image.bytes;
  const identity=parseMeterIdentity(readFileSync(meterPath,'utf8'));
  const measured=meterCalls(plain,identity),results=[];
  for(const bytes of [plain,measured]){
    const out: Buffer[]=[];
    const e=new WebAssembly.Instance(new WebAssembly.Module(bytes),{io:{write(fd: number,p: number,n: number){
      assert.equal(fd,1);out.push(Buffer.from(new Uint8Array(wasmMemory(e).buffer,p>>>0,n>>>0)));return n;
    }}}).exports as EngineExports;
    let samples=0;const engine=attach(e,{realtimeMilliseconds:()=>[-1001,1234][samples++]});
    engine.start({argv:['clock'],env:[],randomBytes:new Uint8Array(16)});
    const count=e.__test_function_calls;
    if(count!==undefined){assert(count instanceof WebAssembly.Global);assert.equal(count.value,0n);}
    assert.equal(engine.run(8192).exit,37);assert.equal(samples,2);
    if(count instanceof WebAssembly.Global)assert.equal(count.value,2n);
    const stdout=Buffer.concat(out);assert.deepEqual(stdout,Buffer.concat([timespec(-1001),timespec(1234)]));
    results.push({context:engine.context(),stdout,memory:Buffer.from(new Uint8Array(e.memory.buffer))});
  }
  assert.deepEqual(results[0],results[1]);
});
