import type {MappedSpace} from '../../src/mapped.d.mts';
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {Worker} from 'node:worker_threads';
import {once} from 'node:events';
import {openMapped} from '../../src/sdk/userspace.ts';
import {readCompiler,assemble} from './support.ts';
import {mappedSpace,complete} from './mapped-support.ts';
const compiler=await readCompiler();
const callable=`mov target(%rip),%r11
call *%r11
mov $60,%eax
mov $37,%edi
syscall
handler:
mov $1,%eax
mov $1,%edi
lea message(%rip),%rsi
mov $16,%edx
syscall
mov $1,%eax
mov $2,%edi
lea error(%rip),%rsi
mov $3,%edx
syscall
ret
.data
target:.quad handler
message:.ascii "normal-map-12345!"
error:.byte 0,255,10`;
test('mapped data uses exactly the scalar and syscall ranges, including Worker compiler transport',async()=>{
  const fixture=await assemble(callable),module=await WebAssembly.compile(compiler);assert.equal(fixture.native.status,37);
  for(const source of [compiler,module]) {
    const cpu=await openMapped(source),{space,entry,stack,traffic}=mappedSpace(fixture.bytes);
    const result=await complete(cpu(space,{entry,stack}));assert.equal(result.status,37);
    for(let i=0;i<2;i++)assert.deepEqual(Buffer.concat(result.streams[i]),i===0?fixture.native.stdout:fixture.native.stderr);
    assert.deepEqual(traffic.read.map(([,n])=>Number(n)),[8,16,3,8]);
    assert.deepEqual(traffic.write.map(([,n])=>Number(n)),[8]);
    assert.equal(cpu.cacheStats().compilations,0);
  }
  const worker=new Worker(new URL('./mapped-worker.ts',import.meta.url),{workerData:{compiler:module,elf:fixture.bytes}});
  const exited=once(worker,'exit'),result: unknown=(await once(worker,'message'))[0];assert.equal((await exited)[0],0);
  assert(result !== null && typeof result === 'object' && 'status' in result && 'stdout' in result && 'stderr' in result);
  assert(result.stdout instanceof Uint8Array && result.stderr instanceof Uint8Array);
  assert.equal(result.status,37);assert.deepEqual(Buffer.from(result.stdout),fixture.native.stdout);assert.deepEqual(Buffer.from(result.stderr),fixture.native.stderr);
});
test('mapped finite stops expose copies and consume context transitions once',async()=>{
  const fixture=await assemble(`mov $7,%r8d
inc %r8d
mov $39,%eax
syscall
mov %r8,%rdi
mov $60,%eax
syscall`,false,false),cpu=await openMapped(compiler);
  const {space,entry,stack}=mappedSpace(fixture.bytes);
  let stop=cpu(space,{entry,stack,budget:1});assert.equal(stop.kind,'timeslice');
  const first=stop,context=stop.context();assert.equal(context.gpr[8],7n);assert.equal(context.gpr[4],stack);
  const changed={...context,gpr:[...context.gpr]};changed.gpr[8]=36n;
  stop=stop.enter(changed);assert.equal(stop.kind,'timeslice');assert.throws(()=>first.context(),/consumed/);assert.equal(stop.context().gpr[8],37n);
  changed.gpr[8]=0n;assert.equal(stop.context().gpr[8],37n);
  while(stop.kind==='timeslice')stop=stop.resume();
  assert.equal(stop.kind,'syscall');assert.equal(stop.number,39n);
  const old=stop,snapshot=stop.context(123n);assert.equal(snapshot.gpr[0],123n);assert.equal(snapshot.gpr[8],37n);
  stop=stop.enter(snapshot);assert.throws(()=>old.memory.check(),/resumed/);
  const result=await complete(stop);assert.equal(result.status,37);
});
test('mapped data views refresh after an ordinary owner memory grow',async()=>{
  const fixture=await assemble(`sub $8,%rsp
xor %eax,%eax
xor %edi,%edi
mov %rsp,%rsi
mov $8,%edx
syscall
mov $1,%eax
mov $1,%edi
mov %rsp,%rsi
mov $8,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall`,false,false),cpu=await openMapped(compiler);
  const {space,entry,stack}=mappedSpace(fixture.bytes);
  const stop=cpu(space,{entry,stack});assert.equal(stop.kind,'syscall');assert.equal(stop.number,0n);
  const before=space.memory.buffer;space.memory.grow(1);space.generation={};assert.notEqual(before,space.memory.buffer);
  const bytes=Uint8Array.of(1,2,3,4,0,255,7,8);stop.memory.copyOut(stop.args[1],bytes);
  const result=await complete(stop.resume(8n));assert.equal(result.status,37);assert.deepEqual(Buffer.concat(result.streams[0]),Buffer.from(bytes));
});
test('mapped hot code rechecks its own grants after an unrelated generation change',async()=>{
  const fixture=await assemble(`mov $20000,%ecx
xor %r8d,%r8d
loop:inc %r8d
dec %ecx
jnz loop
mov $37,%edi
mov $60,%eax
syscall`),cpu=await openMapped(compiler),{space,entry,stack,traffic}=mappedSpace(fixture.bytes);
  let stop=cpu(space,{entry,stack,budget:8192});
  while(stop.kind!=='need-code'){assert.equal(stop.kind,'timeslice');stop=stop.resume();}
  stop=await stop.resume();assert.equal(stop.kind,'timeslice');
  const before=traffic.fetch,builds=cpu.cacheStats().compilations;space.generation={};
  stop=stop.resume();assert.equal(stop.kind,'timeslice');
  assert.equal(traffic.fetch,before);assert.equal(cpu.cacheStats().compilations,builds);assert.ok(cpu.cacheStats().rechecks>0);
  const result=await complete(stop);assert.equal(result.status,fixture.native.status);
});
test('mapped legal virtual data can be materialized by beginRead after full-width preflight',async()=>{
  const fixture=await assemble(`addq $1,cell(%rip)
mov $1,%eax
mov $1,%edi
lea cell(%rip),%rsi
mov $8,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall
.data
cell:.quad 41`);
  const prepared=mappedSpace(fixture.bytes),initial=prepared.space.memory;
  const memory=new WebAssembly.Memory({initial:1});
  const reads: [bigint,bigint][]=[],writes: [bigint,bigint][]=[],probes: Parameters<MappedSpace["permits"]>[]=[];
  const materialize=(at: bigint,n: bigint)=> {
    const end=Number(at+n),need=Math.ceil(end/65536),have=memory.buffer.byteLength/65536;
    if(need>have)memory.grow(need-have);
    if(reads.length===0 && writes.length===0) {
      const value=fixture.symbols.get('cell');
      new Uint8Array(memory.buffer,Number(value),8).set(new Uint8Array(initial.buffer,Number(value),8));
    }
  };
  const space: MappedSpace={...prepared.space,memory,
    permits(at,n,mode){probes.push([at,n,mode]);return prepared.space.permits(at,n,mode);},
    beginRead(at,n){assert.ok(prepared.space.permits(at,n,'read'));materialize(at,n);reads.push([at,n]);return true;},
    beginWrite(at,n){assert.ok(prepared.space.permits(at,n,'write'));materialize(at,n);writes.push([at,n]);return true;}};
  const cpu=await openMapped(compiler);
  const result=await complete(cpu(space,{entry:prepared.entry,stack:prepared.stack}));
  assert.equal(result.status,37);assert.deepEqual(Buffer.concat(result.streams[0]),fixture.native.stdout);
  assert.ok(probes.some(([,n,mode])=>n===8n&&mode==='read'));
  assert.ok(probes.some(([,n,mode])=>n===8n&&mode==='write'));
  assert.deepEqual(reads.map(([,n])=>n),[8n,8n]);assert.deepEqual(writes.map(([,n])=>n),[8n]);
});
