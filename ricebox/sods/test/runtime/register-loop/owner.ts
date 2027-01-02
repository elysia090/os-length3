// Run the installed region through the same ELF owner and continue from both
// interior guest PCs. A resumed DEC or JNZ must not re-enter the head early.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {assemble,instantiate,module,report16} from '../support.ts';
import {instructions} from './shape.ts';
import {step} from './counted-reference.ts';

test('hot counted ELF runs through the owner and resumes at all three real instruction boundaries',async()=>{
  const f=await assemble(`mov $-1,%rax
mov $6000,%ecx
head: add $1,%rax
decr: dec %rcx
jnz head
done: ${report16}`);
  assert.equal(f.native.status,37);
  const chunks: Buffer[]=[],e=instantiate(module,(_fd,b)=>{chunks.push(Buffer.from(b));return b.length;});
  e.load(f.bytes);
  const head=f.symbols.get('head'), decrement=f.symbols.get('decr'), end=f.symbols.get('done');
  assert(head !== undefined && decrement !== undefined && end !== undefined);
  const first=decrement-head;
  assert.equal(e.run(2).pc,head);
  const initial=e.context(),s={x:initial.gpr[0],n:initial.gpr[1],f:initial.rflags,pc:head,last:0n,used:0};
  const advance=(n: number)=>{for(let i=0;i<n;i++)step(s,head,first,1n,false);};
  const compare=()=>{
    const gpr=[...initial.gpr];gpr[0]=s.x;gpr[1]=s.n;
    assert.deepEqual(e.context(),{...initial,gpr,pc:s.pc,rflags:s.f});
    assert.equal(e.work().retired,BigInt(s.used+2));
  };
  const hot=e.run(10000);assert.equal(hot.code,6);assert.equal(hot.pc,head);
  advance(Number(e.work().retired)-2);compare();
  const generated=e.pendingModule();
  assert.equal(instructions(generated).operations.filter(i=>i.op===0x6e).length,1);
  assert.equal(await e.compilePending(),true);assert.equal(e.work().compiledRetired,0n);
  // Irregular slices stop after the ADD, after the DEC, at the backedge and
  // in later laps. Include zero at the new PC, without refilling earlier fuel.
  for(const grant of [0,1,0,1,0,1,5,1,250,2,617,1,4099,1,2]) {
    assert.equal(e.run(grant).code,0);advance(grant);compare();
  }
  const remainder=18000-s.used;assert.ok(remainder>0);
  assert.equal(e.run(remainder).code,0);advance(remainder);compare();assert.equal(s.pc,end);
  assert.ok(e.work().compiledRetired>10000n);
  assert.equal(e.run(100).exit,37);assert.deepEqual(Buffer.concat(chunks),f.native.stdout);
});

