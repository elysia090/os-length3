import type {MappedCodeRequest, MappedSpace, MappedStop} from '../../src/mapped.d.mts';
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
test('wherever a mapped program is cut, it does what it does natively',async()=>{
  const fixture=await assemble(callable),cpu=await openMapped(compiler);let cuts=0;
  for(const budget of [1,2,3,7]) {
    const {space,entry,stack}=mappedSpace(fixture.bytes),result=await complete(cpu(space,{entry,stack,budget}));
    assert.equal(result.status,fixture.native.status);cuts+=result.slices;
    assert.deepEqual(Buffer.concat(result.streams[0]),fixture.native.stdout);assert.deepEqual(Buffer.concat(result.streams[1]),fixture.native.stderr);
  }
  assert.ok(cuts>10);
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

async function codeRequest(stop: MappedStop): Promise<MappedCodeRequest> {
  for(let i=0;i<32 && stop.kind==='timeslice';++i)stop=stop.resume();
  assert.equal(stop.kind,'need-code');
  return stop;
}
const codeTurnFixture=`mov $44000,%ecx
lea one(%rip),%r10
xor %r8d,%r8d
again:add (%r10),%r8
dec %ecx
jnz again
mov %r8,answer(%rip)
mov $1,%eax
mov $1,%edi
lea answer(%rip),%rsi
mov $8,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall
.data
one:.quad 1
answer:.quad 0`;

test('native code completion performs no paid work, bind, write or output before the explicit grant',async()=>{
  const fixture=await assemble(codeTurnFixture),cpu=await openMapped(compiler);
  const {space,entry,stack,traffic}=mappedSpace(fixture.bytes);
  const req=await codeRequest(cpu(space,{entry,stack,budget:8192}));
  const answer=()=>new DataView(space.memory.buffer).getBigUint64(Number(fixture.symbols.get('answer')),true);
  const read=traffic.read.length, write=traffic.write.length, fetch=traffic.fetch;
  assert.equal(answer(),0n);
  const ready=await req.prepare();
  assert.deepEqual([ready.pc,ready.units],[req.pc,req.units]);
  assert.ok(req.units>0n);
  assert.deepEqual([traffic.read.length,traffic.write.length,traffic.fetch],[read,write,fetch]);
  assert.equal(answer(),0n);
  assert.equal(cpu.cacheStats().compilations,1);
  assert.equal(cpu.cacheStats().links,0);
  await assert.rejects(req.prepare(),/already consumed/);
  assert.throws(()=>req.discard(),/already consumed/);
  assert.throws(()=>ready.run(0),/positive u32/); // a refusal takes no turn
  assert.equal(cpu.cacheStats().links,0);
  const next=ready.run(250000);
  assert.equal(next.kind,'syscall');
  assert.equal(answer(),44000n); // even the guest store followed the grant
  assert.equal(cpu.cacheStats().links,1);
  assert.throws(()=>ready.run(1),/already consumed/);
  assert.throws(()=>ready.discard(),/already consumed/);
  const result=await complete(next);
  assert.equal(result.status,fixture.native.status);
  assert.deepEqual(Buffer.concat(result.streams[0]),fixture.native.stdout);
  assert.deepEqual(Buffer.concat(result.streams[1]),fixture.native.stderr);
});

test('a compiled reply whose execute generation changed before its grant never links or runs',async()=>{
  const fixture=await assemble(codeTurnFixture),cpu=await openMapped(compiler);
  const {space,entry,stack,traffic}=mappedSpace(fixture.bytes);
  const req=await codeRequest(cpu(space,{entry,stack}));
  const ready=await req.prepare();
  const reads=traffic.read.length,writes=traffic.write.length;
  space.generation={};
  assert.throws(()=>ready.run(1),/generation changed/);
  ready.discard(); // only confirmed physical retirement is idempotent
  assert.deepEqual([traffic.read.length,traffic.write.length],[reads,writes]);
  assert.equal(cpu.cacheStats().compilations,1);
  assert.equal(cpu.cacheStats().links,0);
});

test('loss of the scheduler owner before link refuses the grant even with the same execute generation',async()=>{
  const fixture=await assemble(codeTurnFixture),cpu=await openMapped(compiler);
  const {space,entry,stack,traffic}=mappedSpace(fixture.bytes);
  const ready=await (await codeRequest(cpu(space,{entry,stack}))).prepare();
  let checks=0;
  const gone=new Error('the scheduler withdrew this turn');
  const reads=traffic.read.length,writes=traffic.write.length;
  assert.throws(()=>ready.run(1,()=>{if(++checks===2)throw gone;}),cause=>cause===gone);
  assert.equal(checks,2); assert.equal(cpu.cacheStats().links,0);
  assert.deepEqual([traffic.read.length,traffic.write.length],[reads,writes]);
  ready.discard();
});

test('a refused second operand never materializes the first mapped access', async () => {
  const {instantiate} = await import('../../src/sdk/engine.ts');
  const module = await WebAssembly.compile(compiler);
  for (const [op, width, mode] of [
    ['addq $1,(%rsi)', 8n, 'write'],
    ['cmpxchgq %r8,(%rsi)', 8n, 'write'],
    ['btsq $1,(%rsi)', 8n, 'write'],
    ['call *(%rsi)', 8n, 'write'],
    ['pushw (%rsi)', 2n, 'write'],
    ['popq (%rsp)', 8n, 'write'],
    ['rep movsb', 1n, 'write'],
    ['repe cmpsb', 1n, 'read'],
  ] as const) {
    const f = await assemble(`lea cell(%rip),%rsi
lea dest(%rip),%rdi
mov $1,%ecx
sub $16,%rsp
attempt: ${op}
.data
cell: .quad 7
dest: .quad 0`, false, false);
    const {space,entry,stack,traffic} = mappedSpace(f.bytes);
    const cpu = instantiate(module, () => assert.fail('unexpected I/O'));
    const probes: Parameters<MappedSpace['permits']>[] = [];
    cpu.mapped({...space, permits(at,n,access) {
      probes.push([at,n,access]);
      return probes.length === 1 && space.permits(at,n,access);
    }}, entry, stack, () => {});
    try {
      assert.equal(cpu.run(4).code, 0, op);
      const before = cpu.context();
      const stop = cpu.run(1);
      assert.equal(stop.code, 2, op);
      assert.equal(stop.pc, f.symbols.get('attempt'));
      assert.deepEqual(cpu.context(), before, op);
      const sp = stack - 16n, cell = f.symbols.get('cell')!;
      const first = op.startsWith('pop') ? sp : cell;
      const second = op.startsWith('pop') ? sp + width
        : op.startsWith('call') || op.startsWith('push') ? sp - width
        : op.startsWith('rep') ? f.symbols.get('dest')! : cell;
      assert.deepEqual(probes, [[first,width,'read'],[second,width,mode]], op);
      assert.equal(stop.fault, second);
      assert.deepEqual([traffic.read,traffic.write], [[],[]], op);
      assert.deepEqual([cpu.work().units,cpu.work().retired], [5n,4n], op);
    } finally {
      cpu.discard();
    }
  }
});
