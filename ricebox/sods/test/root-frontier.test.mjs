// Independent native ELFs with a deliberately larger *possible* graph. Only
// the chosen successor should cause a new translation in the public image.
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {test} from 'node:test';
import {assemble,guest,halt,translate,startWitness} from './native-oracle.mjs';
import {run} from '../src/index.mjs';
const B=4096;
const nope=()=>assert.fail('unexpected I/O'), args=n=>({argv:Array(n).fill('frontier'),env:[]});
function native(f,n=1){const r=spawnSync(f.file,args(n).argv.slice(1),{argv0:'frontier',env:{},timeout:2000,killSignal:'SIGKILL'});assert.ifError(r.error);assert.equal(r.signal,null);return r.status;}
const fresh=im=>[im.work.units,im.work.decoded,im.work.emitted,im.work.compiled];
const nops=n=>'.rept '+n+'\nnop\n.endr\n';
async function raw(im) {
  const {instance}=await WebAssembly.instantiate(im.bytes,{io:{write:nope}}),e=instance.exports;
  new DataView(e.memory.buffer).setUint32(e.lengths.value,1,true);
  const a=e.strings(2);new Uint8Array(e.memory.buffer,a,2).set([120,0]);return e;
}
test('an unchosen 40000-instruction arm fits: bounded root work and no runtime translation',async()=>{
  const f=assemble(guest('mov (%rsp),%eax; cmp $1,%eax; jne never; mov $37,%edi; '+halt+
    '; ud2\nnever:\n'+nops(40000)+'mov $73,%edi; '+halt));
  assert.equal(native(f),37);const im=translate(f.elf);
  assert.equal(im.decoded,B);assert.equal(im.emitted,B);assert.equal(im.frontier,1);
  assert.deepEqual(fresh(im),[0,0,0,0]);
  assert.equal(await run(im,nope,args(1)),37);assert.equal(await run(im.bytes,nope,args(1)),37);
  assert.deepEqual(im.work,{requests:0,units:0,decoded:0,emitted:0,compiled:0,links:0});
});
test('a known root CALL first returns into the frontier, popping exactly once even without a binding',async()=>{
  // Exactly five decoded sites before the prefix: save RSP, xor, untaken
  // Jcc, and the already-known callee's inc/ret. Its caller ends the root.
  const f=assemble(guest('mov %rsp,%r12; xor %eax,%eax; jne target\n'+nops(B-6)+
    'call target\nresume: cmp %rsp,%r12; jne bad; cmp $1,%r8d; jne bad; mov $37,%edi; '+halt+
    '; ud2\nbad: mov $99,%edi; '+halt+'; ud2\ntarget: inc %r8d; ret'));
  assert.equal(native(f),37);const im=translate(f.elf);assert.equal(im.decoded,B);assert.equal(im.frontier,1);
  const e=await raw(im);assert.equal(startWitness(e,1,0,2),-2);assert.equal(e.g4.value,e.g12.value);
  assert.equal(e.g8.value,1n);
  const slot=e.address(e.g4.value-8n,8n,4);assert.notEqual(slot,-1);
  assert.equal(new DataView(e.memory.buffer).getBigUint64(slot,true),e.requestedPC.value);
  assert.equal(await run(im,nope,args(1)),37);const counters=fresh(im);assert.ok(counters[0]>0);
  const links=im.work.links;assert.equal(await run(im,nope,args(1)),37);assert.deepEqual(fresh(im),counters);
  assert.equal(im.work.links,2*links); /* independent process needs new bindings, not new code */
});
test('a cold CALL changes process-local return rights, not the permission of another process',async()=>{
  // A/B's shared numeric PC is outside the root. Native x86 allows the forged
  // RET, but admission here requires the process to own that cold CALL site.
  const f=assemble(guest('mov (%rsp),%eax; cmp $2,%eax; je real; lea after(%rip),%rax; push %rax; ret\nreal:\n'+
    nops(B+9)+'call callee\nafter: mov $37,%edi; '+halt+'; ud2\ncallee: ret'));
  assert.equal(native(f,1),37);assert.equal(native(f,2),37);
  for(const mode of ['AB','BA','together']){
    const im=translate(f.elf),a=()=>run(im,nope,args(2)),b=()=>assert.rejects(run(im,nope,args(1)),WebAssembly.RuntimeError);
    if(mode==='AB'){assert.equal(await a(),37);await b();}
    if(mode==='BA'){await b();assert.equal(await a(),37);}
    if(mode==='together'){const [x]=await Promise.all([a(),b()]);assert.equal(x,37);}
    const prev=fresh(im);assert.equal(await a(),37);assert.deepEqual(fresh(im),prev);
  }
});
test('a frontier can rejoin the old root; hot back-and-forth uses no additional compiler work',async()=>{
  const f=assemble(guest('mov $4,%r13d; xor %r8d,%r8d; jmp main\nloop: inc %r8d; dec %r13d; jne main; mov %r8d,%edi; add $33,%edi; '+halt+
    '; ud2\nmain: test %r13d,%r13d; je loop\n'+nops(B+2)+'jmp loop'));
  assert.equal(native(f),37);const im=translate(f.elf);
  assert.equal(await run(im,nope,args(1)),37);
  assert.ok(im.work.units>0&&im.work.decoded<40);assert.equal(im.work.requests,im.work.units);
  assert.equal(im.work.links,im.work.units);assert.equal(im.work.compiled,im.work.units);
});
test('a long cold straight line cuts at the same bound and retires both boundary instructions once',async()=>{
  const f=assemble(guest('lea late(%rip),%rax; call *%rax; mov %r13d,%edi; '+halt+
    '; ud2\nlate: mov $35,%r13d\n'+nops(B-2)+'inc %r13d; inc %r13d; ret'));
  assert.equal(native(f),37);const im=translate(f.elf);assert.equal(im.frontier,0);
  assert.equal(await run(im,nope,args(1)),37);assert.deepEqual(fresh(im),[2,B+2,B+2,2]);
  const prev=fresh(im);assert.equal(await run(im,nope,args(1)),37);assert.deepEqual(fresh(im),prev);
});
test('the two valid arms at the last root Jcc stay separate, and only the chosen arm is compiled',async t=>{
  const compile=t.mock.method(WebAssembly,'compile'), instantiate=t.mock.method(WebAssembly,'instantiate');
  const f=assemble(guest('mov (%rsp),%ecx; cmp $1,%ecx\n'+nops(B-3)+'jne other\nmov $37,%edi; '+halt+
    '; ud2\nother: mov $73,%edi; '+halt));
  const im=translate(f.elf);assert.equal(im.decoded,B);assert.equal(im.frontier,2);
  for(const [n,want,units] of [[1,37,1],[1,37,1],[2,73,2],[1,37,2]]){
    assert.equal(native(f,n),want);assert.equal(await run(im,nope,args(n)),want);
    assert.equal(im.work.units,units);assert.equal(im.work.compiled,units);
  }
  // image.work.compiled counts cold units only. Observe the real engine so
  // recompiling the root at every launch cannot hide under identical counters.
  const wire=Buffer.from(im.bytes), roots=instantiate.mock.calls.filter(c=>'io' in c.arguments[1]);
  assert.equal(compile.mock.calls.filter(c=>wire.equals(Buffer.from(c.arguments[0]))).length,1);
  assert.equal(roots.length,4);assert.ok(roots.every(c=>c.arguments[0]===roots[0].arguments[0]));
  const machines=await Promise.all(roots.map(c=>c.result));
  assert.equal(new Set(machines.map(x=>x.exports.memory)).size,4);
});
test('a register JMP pending at the last root start resolves its definition once, without decoding the landing',async()=>{
  const f=assemble(guest('lea actual(%rip),%rax\n'+nops(B-2)+'jmp *%rax; ud2\nactual: mov $37,%edi; '+halt));
  const im=translate(f.elf);assert.equal(im.frontier,1);assert.equal(im.decoded,B);
  assert.equal(im.targetSteps,B-1);assert.equal(im.work.decoded,0);
  assert.equal(native(f),37);assert.equal(await run(im,nope,args(1)),37);
  assert.equal(im.work.units,1);assert.equal(im.work.decoded,4); /* trailing UD2 ends that cold unit */
});
test('exactly B closed starts need no frontier, binding table, or cold compilation',async()=>{
  // A finite native execution; the final UD2 closes static discovery without
  // relying on any padding the linker might append to the executable segment.
  const f=assemble(guest(nops(B-4)+'mov $37,%edi; '+halt+'; ud2'));
  assert.equal(native(f),37);const im=translate(f.elf);
  assert.deepEqual([im.decoded,im.emitted,im.frontier],[B,B,0]);
  const e=await raw(im);assert.equal('bindings' in e,false);
  assert.equal(await run(im,nope,args(1)),37);
  assert.deepEqual(im.work,{requests:0,units:0,decoded:0,emitted:0,compiled:0,links:0});
});
