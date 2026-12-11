import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {test} from 'node:test';
import {attach} from '../../src/engine.mjs';
import {assemble, module as baseline, report16} from './support.mjs';

const profiled = await WebAssembly.compile(await readFile(process.env.SODS_PROFILE_WASM));
const distributed = await WebAssembly.compile(await readFile(process.env.SODS_DEFAULT_WASM));

const plain = await assemble(`
xor %ebx,%ebx
xor %r13d,%r13d
xor %r12d,%r12d
lea B(%rip),%r10
jmp *%r10
A: add $1,%ebx
jmp B
X: add $2,%ebx
jmp B
B: test %r12d,%r12d
jnz D
C: add $16,%ebx
jmp next
D: add $32,%ebx
jmp next
next:
inc %r13d
cmp $1,%r13d
je warm_d
cmp $2,%r13d
je warm_c
cmp $3,%r13d
je warm_a
cmp $4,%r13d
je warm_x
cmp $5,%r13d
je bad_a
cmp $6,%r13d
je bad_x
cmp $10,%r13d
jl good_a
mov %rbx,%rax
${report16}
warm_d: lea D(%rip),%r10
jmp *%r10
warm_c: lea C(%rip),%r10
jmp *%r10
warm_a: lea A(%rip),%r10
jmp *%r10
warm_x: lea X(%rip),%r10
jmp *%r10
bad_a: mov $1,%r12d
jmp A
bad_x: xor %r12d,%r12d
jmp X
good_a: xor %r12d,%r12d
jmp A
`);
assert.equal(plain.native.status,37);
assert.equal(plain.native.signal,null);

function side(module, fixture) {
  const writes=[];
  let owner;
  owner=new WebAssembly.Instance(module,{io:{write(fd,p,n){
    writes.push([fd,Buffer.from(new Uint8Array(owner.exports.memory.buffer,p,n))]);
    return n;
  }}});
  const e=owner.exports, r=attach(e);
  r.load(fixture.bytes);
  r.compileEntries();
  return {e,r,writes};
}

function state(s, stop) {
  return {stop,context:s.r.context(),work:s.r.work(),resources:s.r.resources(),writes:s.writes};
}

async function step(pair,budget) {
  const [a,b]=pair, x=a.r.run(budget), y=b.r.run(budget);
  assert.deepEqual(state(a,x),state(b,y));
  if(x.code===6) {
    assert.deepEqual(a.r.pendingModule(),b.r.pendingModule(), 'generated guest Wasm byte-identical');
    assert.equal(await a.r.compilePending(),true);
    assert.equal(await b.r.compilePending(),true);
  }
  return x;
}

function snapshot({e}) {
  const length=e.sods_fusion_snapshot()>>>0;
  if(!length)return undefined;
  assert.equal(length%8,0);
  const v=new DataView(e.memory.buffer,e.sods_input_pointer()>>>0,length);
  return Array.from({length:length/8},(_,i)=>v.getBigUint64(i*8,true));
}

function install({e},fixture,paths) {
  const words=[BigInt(paths.length)];
  for(const path of paths)words.push(BigInt(path.length),...path.map(i=>fixture.symbols.get(i)));
  const p=e.sods_input(words.length*8)>>>0;
  const v=new DataView(e.memory.buffer,p,words.length*8);
  words.forEach((n,i)=>v.setBigUint64(i*8,n,true));
  return e.sods_fusion_install();
}

async function at(pair,fixture,pc,phase) {
  const dst=fixture.symbols.get(pc);
  for(let i=0;i<1200;i++){
    const v=pair[0].r.context();
    if(v.pc===dst && (phase===undefined||v.gpr[13]===BigInt(phase)))return;
    const stop=await step(pair,1);
    assert.ok([0,6].includes(stop.code),`stopped before ${pc}, phase ${phase}: ${stop.code}/${stop.pc.toString(16)}`);
  }
  assert.fail(`did not reach ${pc} phase ${phase}`);
}

async function done(pair,fixture) {
  for(let i=0;i<100;i++){
    const stop=await step(pair,8192);
    if(stop.code===1){
      assert.equal(stop.exit,fixture.native.status);
      assert.deepEqual(Buffer.concat(pair[0].writes.filter(([fd])=>fd===1).map(([,b])=>b)),fixture.native.stdout);
      return;
    }
    assert.ok([0,6].includes(stop.code));
  }
  assert.fail('did not finish');
}

async function prepared() {
  const pair=[side(profiled,plain),side(baseline,plain)];
  await at(pair,plain,'A',5);
  for(const s of pair){
    assert.equal(s.r.work().regionBindings,5n);
    for(const name of 'ABCDX')assert.equal(s.r.entry(plain.symbols.get(name)).generation,1n);
  }
  assert.equal(snapshot(pair[0]),undefined);
  return pair;
}

test('default Wasm API and imports are unchanged; observer has no guest callback',()=>{
  assert.deepEqual(WebAssembly.Module.imports(profiled),WebAssembly.Module.imports(baseline));
  assert.deepEqual(WebAssembly.Module.imports(distributed),WebAssembly.Module.imports(baseline));
  assert.deepEqual(WebAssembly.Module.exports(distributed),WebAssembly.Module.exports(baseline));
  const extra=new Set(['sods_fusion_install','sods_fusion_snapshot']);
  const exports=WebAssembly.Module.exports(profiled);
  assert.equal(exports.filter(x=>extra.has(x.name)).length,2);
  assert.deepEqual(exports.filter(x=>!extra.has(x.name)).sort((a,b)=>a.name.localeCompare(b.name)),
                   WebAssembly.Module.exports(baseline).sort((a,b)=>a.name.localeCompare(b.name)));
});
test('live ABD/XBC cannot manufacture ABC; positive actual ABC is counted separately from saving a partial prefix',async()=>{
  const p=await prepared(),a=p[0];
  assert.equal(install(a,plain,[['A','X']]),0, 'observed plan cannot lead to X');
  assert.equal(snapshot(a),undefined);
  const candidates=[['A','B','C'],['A','B','D'],['B','C'],['X','B']];
  assert.equal(install(a,plain,candidates),1);
  assert.deepEqual(snapshot(a),[1n,0n,0n,0n,0n,0n,0n,0n,0n,0n,0n,0n,0n]);
  let stop=await step(p,6);
  assert.equal(stop.pc,plain.symbols.get('next'));
  assert.deepEqual(snapshot(a).slice(2),[2n,2n,1n, 0n,1n, 1n,0n, 0n,0n, 0n,0n]);
  await at(p,plain,'X',6);
  stop=await step(p,6);
  assert.equal(stop.pc,plain.symbols.get('next'));
  assert.deepEqual(snapshot(a).slice(2),[4n,4n,2n, 0n,1n, 1n,0n, 1n,0n, 1n,1n]);
  await at(p,plain,'A',7);
  stop=await step(p,6);
  assert.equal(stop.pc,plain.symbols.get('next'));
  assert.deepEqual(snapshot(a).slice(2),[6n,6n,4n, 1n,3n, 1n,0n, 2n,0n, 1n,1n]);
  await done(p,plain);
});

test('precise zero budget, prefixes on each side of a real binding boundary, and a normal task Stop',async()=>{
  for(let budget=0;budget<=8;budget++){
    const p=await prepared(),a=p[0];
    assert.equal(install(a,plain,[['A','B','D']]),1);
    const before=snapshot(a), prefix=await step(p,budget);
    assert.equal(prefix.code,0);
    const observed=budget<=2 ? 0n : budget<=4 ? 1n : 2n;
    assert.deepEqual(snapshot(a).slice(2,5),[observed,observed,observed]);
    assert.equal(snapshot(a)[5],budget>=5?1n:0n);
    if(budget===0)assert.deepEqual(snapshot(a),before);
    if(budget===2){
      assert.equal(prefix.pc,plain.symbols.get('B'));
      await step(p,1);
      assert.equal(snapshot(a)[3],0n,'new grant cannot retroactively credit A to B');
    }
    await done(p,plain);
  }

  const p=await prepared(),a=p[0];
  assert.equal(install(a,plain,[['A','B','D']]),1);
  // Yield to another real Node task before resuming; no fake engine input.
  await step(p,2);
  await new Promise(resolve=>setImmediate(resolve));
  await step(p,2);
  assert.equal(snapshot(a)[3],0n);
  await done(p,plain);
});

test('policy replacement preserves the watermark; a second owner and real discard do not share it',async()=>{
  const p=await prepared(),q=await prepared();
  const a=p[0], other=q[0];
  assert.equal(a.e.sods_owner(),other.e.sods_owner());
  assert.notEqual(a.e.memory,other.e.memory);
  assert.equal(install(a,plain,[['A','B','D']]),1);
  assert.equal(install(other,plain,[['A','B','D']]),1);
  await step(p,3);
  assert.deepEqual(snapshot(a),[1n,1n,1n,1n,1n,0n,1n]);
  assert.deepEqual(snapshot(other),[1n,0n,0n,0n,0n,0n,0n]);
  assert.equal(install(a,plain,[['A','C']]),0);
  assert.equal(snapshot(a)[0],1n,'failed plan leaves current policy untouched');
  assert.equal(install(a,plain,[['B','D']]),1);
  assert.deepEqual(snapshot(a),[2n,1n,1n,1n,1n,0n,0n]);
  await step(p,2); // B was only partly retired. Its next PC is not a new B entry.
  assert.deepEqual(snapshot(a),[2n,2n,1n,1n,1n,0n,0n]);
  await done(p,plain);
  a.r.discard();
  assert.equal(snapshot(a),undefined);
  assert.deepEqual(snapshot(other),[1n,0n,0n,0n,0n,0n,0n]);
  await done(q,plain);
});

test('a real memory-declining generated entry yields the same precise fault, not a paid crossing',async()=>{
  const fixture=await assemble(`
lea data(%rip),%r8
xor %r13d,%r13d
lea sink(%rip),%r10
jmp *%r10
source: inc %ebx
jmp sink
sink: mov (%r8),%ebx
jmp finish
finish:
inc %r13d
cmp $1,%r13d
jz good
xor %r8d,%r8d
jmp source
good: lea source(%rip),%r10
jmp *%r10
.section .rodata
data: .long 41`);
  assert.equal(fixture.native.signal,'SIGSEGV');
  const p=[side(profiled,fixture),side(baseline,fixture)],a=p[0];
  await at(p,fixture,'source',2);
  const {sods_entry_generation:generation}=a.e;
  assert.equal(generation(fixture.symbols.get('source')),1n);
  assert.equal(generation(fixture.symbols.get('sink')),1n);
  assert.equal(install(a,fixture,[['source','sink']]),0,'guarded destination not certifiable');
  assert.equal(install(a,fixture,[]),1);
  const before=a.r.work();
  const stop=await step(p,7);
  assert.equal(stop.code,2);
  assert.equal(stop.pc,fixture.symbols.get('sink'));
  assert.equal(stop.fault,0n);
  assert.equal(a.r.work().retired-before.retired,2n);
  assert.equal(a.r.work().tier1Entries-before.tier1Entries,1n);
  assert.deepEqual(snapshot(a),[1n,1n,1n,0n,0n]);
});

test('an ordinary counted register loop still runs its real optimized Wasm without inferred internal edges',async()=>{
  const fixture=await assemble(`
mov $12000,%ecx
xor %eax,%eax
stc
again: inc %eax
dec %ecx
jnz again
mov %eax,%ebx
${report16}`);
  assert.equal(fixture.native.status,37);
  const p=[side(profiled,fixture),side(baseline,fixture)],a=p[0];
  const hot=await step(p,17000);
  assert.equal(hot.code,6);
  assert.equal(a.r.entry(fixture.symbols.get('again')).generation,1n);
  assert.equal(install(a,fixture,[['again','again']]),0);
  assert.equal(install(a,fixture,[]),1);
  await step(p,0);
  await step(p,8189);
  assert.ok(a.r.work().tier1Retired>=8189n);
  await done(p,fixture);
  assert.deepEqual(snapshot(a).slice(2),[0n,0n,0n]);
});
