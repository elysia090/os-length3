import assert from 'node:assert/strict';
import {readFile,writeFile} from 'node:fs/promises';
import {test} from 'node:test';
import {attach} from '../../src/engine.mjs';
import {assemble, module as baseline, report16} from './support.mjs';

const compiler=await WebAssembly.compile(await readFile(process.env.SODS_FUSION_WASM));
const fixture=await assemble(`
xor %ebx,%ebx
xor %r13d,%r13d
xor %r12d,%r12d
lea data(%rip),%r8
lea B(%rip),%r10
jmp *%r10
A: add $1,%ebx
jmp B
X: add $2,%ebx
jmp B
B: test %r12d,%r12d
jnz D
C: lea data(%rip),%r8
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
cmp $9,%r13d
je bad_a
cmp $10,%r13d
je bad_x
cmp $11,%r13d
je before_long
cmp $12,%r13d
jl good_a
mov (%r8),%eax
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
before_long: xor %r12d,%r12d
length_gate:
mov $1023,%ecx
short1: nop
nop
dec %ecx
jnz short1
mov $1023,%ecx
short2: nop
nop
dec %ecx
jnz short2
nop
nop
jmp A
.section .data
data: .long 1421`);

const pc=name=>fixture.symbols.get(name);
assert.equal(fixture.native.status,37);
assert.equal(fixture.native.signal,null);
assert.equal(fixture.native.stdout.readBigUInt64LE(0),1421n);

function side(module) {
  const output=[];
  let e;
  e=new WebAssembly.Instance(module,{io:{write(fd,p,n){
    output.push([fd,Buffer.from(new Uint8Array(e.memory.buffer,p,n))]);
    return n;
  }}}).exports;
  const r=attach(e);
  r.load(fixture.bytes);
  r.compileEntries();
  return {e,r,output};
}

function comparable(s) {
  const {units,retired}=s.r.work();
  return {context:s.r.context(),units,retired,output:s.output};
}

function request(s) { return s.e.sods_loop_request(); }
function install(s,candidates) {
  const words=[BigInt(candidates.length)];
  for(const candidate of candidates)words.push(BigInt(candidate.length),...candidate.map(pc));
  const v=new DataView(s.e.memory.buffer,s.e.sods_input(words.length*8)>>>0,words.length*8);
  words.forEach((word,i)=>v.setBigUint64(i*8,word,true));
  assert.equal(s.e.sods_fusion_install(),1);
}
function count(s) {
  const n=s.e.sods_fusion_snapshot()>>>0;
  const view=new DataView(s.e.memory.buffer,s.e.sods_input_pointer()>>>0,n);
  return Array.from({length:n/8},(_,i)=>view.getBigUint64(i*8,true));
}
function entries(s) {return s.r.work().tier1Entries;}
function bind(s,name) {return s.r.entry(pc(name));}
async function step(pair,budget,cooperative=false) {
  const [a,b]=pair;
  const prior=pair.map(entries);
  const sa=a.r.run(budget,cooperative),sb=b.r.run(budget,cooperative);
  assert.deepEqual(sa,sb);
  assert.deepEqual(comparable(a),comparable(b));
  if(sa.code===6){
    assert.deepEqual(a.r.pendingModule(),b.r.pendingModule());
    assert.equal(await a.r.compilePending(),true);
    assert.equal(await b.r.compilePending(),true);
  }
  return {stop:sa,calls:pair.map((s,i)=>entries(s)-prior[i])};
}
async function atPhase(pair,name,phase) {
  for(let i=0;i<1200;i++){
    const state=pair[0].r.context();
    if(state.pc===pc(name)&&state.gpr[13]===BigInt(phase))return;
    const {stop}=await step(pair,1);
    assert.ok([0,6].includes(stop.code),`stopped before ${name} phase ${phase}`);
  }
  assert.fail(`unreached ${name} phase ${phase}`);
}
async function end(pair) {
  for(let i=0;i<64;i++){
    const {stop}=await step(pair,8192,true);
    if(stop.code===1){
      assert.equal(stop.exit,fixture.native.status);
      assert.deepEqual(Buffer.concat(pair[0].output.filter(([fd])=>fd===1).map(([,chunk])=>chunk)),fixture.native.stdout);
      return;
    }
    assert.ok([0,6].includes(stop.code));
  }
  assert.fail('native ELF scenario never finished');
}

const paths=[['A','B','C'],['A','B','D'],['B','C'],['X','B']];
async function observed(withCatalog=false){
  const pair=[side(compiler),side(baseline)],a=pair[0];
  if(withCatalog)assert.equal(a.e.sods_learning_enable(0),1);
  await atPhase(pair,'A',5);
  for(const side of pair){
    assert.equal(side.r.work().regionBindings,5n,'already ordinary generated bindings');
    for(const name of 'ABCDX')assert.equal(bind(side,name).generation,1n);
  }
  install(a,paths);
  assert.equal(a.e.sods_fusion_arm(0),0,'a candidate list alone does not authorize emission');
  assert.deepEqual((await step(pair,6)).calls,[3n,3n]);
  const [abc,credit,abd]=count(a).slice(5,8);
  assert.deepEqual([abc,credit,abd],[0n,1n,1n]);
  assert.equal(a.e.sods_fusion_arm(0),0,'a witnessed prefix alone cannot arm a splice');
  assert.equal(a.e.sods_fusion_arm(1),0,'a whole but unselected occurrence cannot arm a splice');
  await atPhase(pair,'X',6);
  assert.deepEqual((await step(pair,6)).calls,[3n,3n]);
  assert.equal(count(a)[9],1n);
  assert.equal(a.e.sods_fusion_arm(2),0,'an overlapping occurrence does not select a second candidate');
  await atPhase(pair,'A',7);
  assert.deepEqual((await step(pair,6)).calls,[3n,3n]);
  assert.equal(count(a)[5],1n);
  await atPhase(pair,'A',8);
  return pair;
}
function prepare(s) {
  assert.equal(s.e.sods_fusion_arm(0),1);
  const before=comparable(s), pre=s.r.resources();
  assert.equal(request(s),0n);
  assert.equal(s.r.run(0).code,0);
  assert.equal(request(s),0n,'zero grant cannot generate code');
  assert.equal(s.r.run(6).code,6,'a true reached root requests one optional splice');
  assert.deepEqual(comparable(s),before,'preparation retires no guest operation');
  assert.deepEqual(s.r.resources(),pre,'preparation is not a native compilation');
  const id=request(s), wasm=s.r.pendingModule();
  assert.notEqual(id,0n);
  const n=s.e.sods_learning_export(1)>>>0;
  const receipt=new DataView(s.e.memory.buffer,s.e.sods_input_pointer()>>>0,n);
  assert.equal(receipt.getBigUint64(9,true),pc('A'));
  assert.equal(receipt.getUint32(17,true),6,'the real generated plan has six original x86 operations');
  return {id,wasm,pre};
}
async function upgrade(pair,keep=false) {
  const a=pair[0], prior=['A','B','C','D','X'].map(name=>bind(a,name));
  const {pre,wasm}=prepare(a), native=WebAssembly.compile;
  let module, actual=0;
  WebAssembly.compile=async function(bytes,...rest){
    const exact=Buffer.from(bytes).equals(Buffer.from(wasm));
    if(exact)actual++;
    const compiled=await native.call(this,bytes,...rest);
    if(exact)module=compiled;
    return compiled;
  };
  try {
    assert.equal(await a.r.compilePending(),true);
  } finally {
    WebAssembly.compile=native;
  }
  assert.equal(actual,1,'only the real adapter initiated V8 compilation; auditing reuses its result');
  assert.deepEqual(WebAssembly.Module.imports(module),[{module:'engine',name:'memory',kind:'memory'}]);
  assert.deepEqual(WebAssembly.Module.exports(module),[{name:'run',kind:'function'}]);
  if(keep&&process.env.SODS_FUSION_WITNESS)await writeFile(process.env.SODS_FUSION_WITNESS,wasm);
  assert.equal(a.r.resources().compilations,pre.compilations+1);
  assert.equal(a.r.resources().loopSlots,pre.loopSlots);
  assert.equal(bind(a,'A').generation,prior[0].generation+1n);
  assert.notEqual(bind(a,'A').artifact,prior[0].artifact);
  for(const [i,name] of ['B','C','D','X'].entries())assert.deepEqual(bind(a,name),prior[i+1]);
  return a.r.resources();
}

test('actual splice compiles once, preserves other bound entrances, and removes the two runtime calls',async()=>{
  const p=await observed(),a=p[0];
  const published=await upgrade(p,true);
  let measured=await step(p,6);
  assert.deepEqual(measured.calls,[1n,3n]);
  assert.equal(measured.stop.pc,pc('next'));
  // Opposite JCC in the same bound combined code really exits to D.
  await atPhase(p,'A',9);
  measured=await step(p,6);
  assert.deepEqual(measured.calls,[2n,3n]);
  assert.equal(measured.stop.pc,pc('next'));
  // A different external entrance really uses already-bound B and C.
  await atPhase(p,'X',10);
  measured=await step(p,6);
  assert.deepEqual(measured.calls,[3n,3n]);
  await atPhase(p,'length_gate',11);
  assert.deepEqual((await step(p,8195)).calls,[1n,3n]);
  assert.deepEqual(a.r.resources(),published,'no repeated compilation, rebinding or table growth');
  assert.equal(a.e.sods_fusion_arm(0),0);
  await end(p);
});

test('every grant prefix and normal task resume preserve full state and native output',async()=>{
  const separate=[0n,1n,1n,2n,2n,3n,3n,3n,3n];
  for(let grant=0;grant<=8;grant++){
    const p=await observed();
    const published=await upgrade(p);
    const before=p[0].r.work();
    const {stop,calls}=await step(p,grant);
    assert.equal(stop.code,0);
    assert.deepEqual(calls,[BigInt(grant!==0),separate[grant]]);
    const after=p[0].r.work();
    assert.equal(after.retired-before.retired,BigInt(grant));
    if(grant===2)assert.equal(stop.pc,pc('B'));
    if(grant===4)assert.equal(stop.pc,pc('C'));
    if(grant===6)assert.equal(stop.pc,pc('next'));
    await new Promise(resolve=>setImmediate(resolve));
    await end(p);
    assert.deepEqual(p[0].r.resources(),published);
  }
});

test('a declined or unserviced optional upgrade keeps the original entries and never retries',async()=>{
  for(const decline of [true,false]){
    const p=await observed(),a=p[0], old=bind(a,'A');
    const {id,pre}=prepare(a);
    if(decline) {
      assert.equal(a.e.sods_fusion_decline(id+1n),0);
      assert.equal(request(a),id);
      assert.equal(a.e.sods_fusion_decline(id),1);
      assert.equal(a.e.sods_fusion_decline(id),0);
      assert.equal(await a.r.compilePending(),false);
    }
    assert.deepEqual((await step(p,6)).calls,[3n,3n]);
    assert.equal(request(a),0n);
    assert.deepEqual(bind(a,'A'),old);
    assert.deepEqual(a.r.resources(),pre);
    assert.equal(a.e.sods_fusion_arm(0),0);
    await end(p);
  }
});

test('real delayed compilation cannot publish after a policy install or after its owner is discarded',async()=>{
  for(const discard of [false,true]){
    const p=await observed(),a=p[0], old=bind(a,'A');
    const {id,wasm,pre}=prepare(a);
    const original=WebAssembly.compile;
    const entered=Promise.withResolvers(), release=Promise.withResolvers();
    let actual=0, pending;
    WebAssembly.compile=async function(bytes,...rest){
      if(!Buffer.from(bytes).equals(Buffer.from(wasm)))return original.call(this,bytes,...rest);
      actual++;
      const native=original.call(this,bytes,...rest);
      entered.resolve();
      await release.promise;
      return native;
    };
    try {
      pending=a.r.compilePending();
      await Promise.race([entered.promise,pending.then(()=>assert.fail('compile did not initiate'))]);
      assert.equal(request(a),id);
      if(discard){
        const independent=side(compiler);
        assert.equal(independent.e.sods_owner(),a.e.sods_owner());
        const context=independent.r.context();
        a.r.discard();
        release.resolve();
        assert.equal(await pending,false);
        assert.deepEqual(independent.r.context(),context);
      } else {
        install(a,[['A','B','D']]);
        assert.equal(request(a),0n);
        release.resolve();
        assert.equal(await pending,false);
        assert.deepEqual(bind(a,'A'),old);
        assert.equal(a.r.resources().loopSlots,pre.loopSlots);
        assert.deepEqual((await step(p,6)).calls,[3n,3n]);
      }
      assert.equal(actual,1);
    } finally {
      release.resolve();
      WebAssembly.compile=original;
      if(pending)await pending;
    }
    if(!discard)await end(p);
  }
});

test('observations with a catalog cannot arm this restricted runtime fast path',async()=>{
  const p=await observed(true), a=p[0];
  assert.equal(a.e.sods_fusion_arm(0),0);
  assert.equal(request(a),0n);
  assert.deepEqual((await step(p,6)).calls,[3n,3n]);
  await end(p);
});


test('scheduler-size grants stop before the same original instructions across a live splice',async()=>{
  // 8,189 resident operations ahead of A, without visiting many instruction
  // starts or crossing one branch site's promotion threshold.
  for(const [grant,entry,calls] of [[8191,'B',1n],[8192,undefined,2n],[8193,'C',2n],[8194,undefined,3n]]){
    const p=await observed(),a=p[0];
    const bound=await upgrade(p);
    await atPhase(p,'length_gate',11);
    const before=a.r.work();
    const event=await step(p,grant,true);
    assert.equal(event.stop.code,0);
    assert.deepEqual(event.calls,[1n,calls]);
    if(entry)assert.equal(event.stop.pc,pc(entry));
    assert.equal(a.r.work().retired-before.retired,BigInt(grant));
    await new Promise(resolve=>setImmediate(resolve));
    await end(p);
    assert.deepEqual(a.r.resources(),bound);
  }
});
