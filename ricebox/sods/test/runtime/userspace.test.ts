import type {UserStop} from '../../userspace.d.mts';
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {Worker} from 'node:worker_threads';
import {once} from 'node:events';
import {openUserspace,startUserspace} from '../../src/sdk/userspace.ts';
import {readCompiler,assemble} from './support.ts';

const compiler = await readCompiler();
test('external OS receives one-shot syscalls with checked copy-in/out using the same CPU', async () => {
  const stdin=Buffer.from('outside\n');
  const fixture=await assemble(`sub $16,%rsp
mov $0,%eax
mov $0,%edi
mov %rsp,%rsi
mov $8,%edx
syscall
cmp $8,%rax
jne bad
mov $1,%eax
mov $1,%edi
mov %rsp,%rsi
mov $8,%edx
syscall
mov $1,%eax
mov $2,%edi
lea error(%rip),%rsi
mov $3,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall
bad: mov $60,%eax
mov $99,%edi
syscall
.section .rodata
error: .byte 0,255,10`,false,true,stdin);
  assert.equal(fixture.native.status,37);
  const compiled=await WebAssembly.compile(compiler);
  assert.equal(WebAssembly.Module.customSections(compiled,'sods.engine').length,1);
  const byBytes=(await openUserspace(compiler))(fixture.bytes);
  const byModule=(await openUserspace(compiled))(fixture.bytes);
  assert.deepEqual(byBytes.bytes,byModule.bytes);
  for(const image of [byBytes,byModule]) {
    const streams: [Buffer[], Buffer[]]=[[],[]], sequence: bigint[]=[];
    let stop=await startUserspace(image,{argv:[new Uint8Array([0x67,0xff])],env:[],randomBytes:new Uint8Array(16)});
    while(stop.kind!=='exit') {
      if(stop.kind==='need-code') {stop=await stop.resume();continue;}
      sequence.push(stop.number);
      const old=stop;
      const [fd,pointer,length]=stop.args;
      stop.memory.check();
      if(stop.number===0n) {
        assert.equal(fd,0n);assert.equal(length,8n);
        assert.equal(stop.memory.prefix(pointer,8,'write'),8);
        stop.memory.copyOut(pointer,stdin);
        assert.deepEqual(Buffer.from(stop.memory.copyIn(pointer,8)),stdin);
        stop=stop.resume(8n);
      } else if(stop.number===1n) {
        streams[Number(fd)-1].push(Buffer.from(stop.memory.copyIn(pointer,Number(length))));
        stop=stop.resume(length);
      } else {assert.equal(stop.number,60n);stop=stop.exit(Number(fd));}
      assert.throws(()=>old.memory.check(),/resumed/);
    }
    assert.equal(stop.status,37);
    assert.deepEqual(sequence,[0n,1n,1n,60n]);
    assert.deepEqual(Buffer.concat(streams[0]),fixture.native.stdout);
    assert.deepEqual(Buffer.concat(streams[1]),fixture.native.stderr);
  }
  const worker=new Worker(new URL('./userspace-worker.ts',import.meta.url),{workerData:{compiler:compiled,elf:fixture.bytes}});
  const exit=once(worker,'exit');
  const result: unknown=(await once(worker,'message'))[0];
  assert.equal((await exit)[0],0);
  assert(result !== null && typeof result === 'object' && 'first' in result && 'image' in result);
  assert.equal(result.first,0n);
  assert(result.image instanceof Uint8Array);
  assert.deepEqual(new Uint8Array(result.image),byBytes.bytes);
});


test('userspace work totals account separately for interleaved process owners', async () => {
  const fixture=await assemble(`mov $39,%eax
syscall
mov $39,%eax
syscall
mov $60,%eax
mov $37,%edi
syscall`);
  const image=(await openUserspace(compiler))(fixture.bytes);
  const options={argv:['guest'],env:[],randomBytes:new Uint8Array(16)};
  function finish(stop: UserStop) {
    while(stop.kind!=='exit') {
      assert.equal(stop.kind,'syscall');
      stop=stop.number===60n?stop.exit(37):stop.resume(123n);
    }
    assert.equal(stop.status,37);
  }
  finish(await startUserspace(image,options));
  const single={...image.work};
  assert.ok(single.decoded>0);
  let first=await startUserspace(image,options);
  let second=await startUserspace(image,options);
  assert.equal(first.kind,'syscall');assert.equal(second.kind,'syscall');
  assert.equal(first.number,39n);assert.equal(second.number,39n);
  const paused={...image.work};
  first.memory.check();second.memory.check();
  assert.deepEqual(image.work,paused);
  first=first.resume(123n);second=second.resume(123n);
  finish(first);finish(second);
  // All decoding was learned by the first owner; the two interleaved fresh
  // owners must not charge it again. This program requests no generated units.
  assert.deepEqual(image.work,single);
  assert.equal(image.work.decoded,single.decoded);
});
