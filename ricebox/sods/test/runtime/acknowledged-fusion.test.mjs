import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {test} from 'node:test';
import {createRequire} from 'node:module';
import {join} from 'node:path';
import {pathToFileURL} from 'node:url';
import {attach} from '../../src/engine.mjs';
import {assemble,module as stock} from './support.mjs';

const compilerBytes=await readFile(process.env.SODS_DUAL_WASM);
const installed=process.env.SODS_DUAL_INSTALL &&
  createRequire(join(process.env.SODS_DUAL_INSTALL,'package.json'));
const locate=name=>pathToFileURL(installed.resolve(name));
if(installed){
  assert.deepEqual(await readFile(installed.resolve('sods/compiler-acknowledged.wasm')),compilerBytes);
}
const {createOutputInbox,startAcknowledgedOutput}=await import(installed ?
  locate('sods/acknowledged-output') : '../../src/acknowledged-output.mjs');
const {open}=await import(installed ? locate('sods') : '../../src/index.mjs');
const dual=await WebAssembly.compile(compilerBytes);
const fixture=await assemble(`
xor %ebx,%ebx
xor %r13d,%r13d
xor %r12d,%r12d
lea B(%rip),%r10
jmp *%r10
A: inc %ebx
jmp B
emit: mov $1,%eax
mov $1,%edi
lea text(%rip),%rsi
mov $4,%edx
xor %r12d,%r12d
write_call: syscall
B: test %r12d,%r12d
jnz emit
C: add $16,%ebx
jmp next
next:
inc %r13d
cmp $1,%r13d
je warm_c
cmp $2,%r13d
je warm_a
cmp $3,%r13d
je with_wait
cmp $6,%r13d
je with_wait
cmp $7,%r13d
jl without_wait
mov $37,%edi
mov $60,%eax
syscall
warm_c: lea C(%rip),%r10
jmp *%r10
warm_a: lea A(%rip),%r10
jmp *%r10
with_wait: mov $1,%r12d
jmp A
without_wait: xor %r12d,%r12d
jmp A
.section .rodata
text: .ascii "ack\\n"`);
const pc=name=>fixture.symbols.get(name);
assert.equal(fixture.native.status,37);
assert.deepEqual(fixture.native.stdout,Buffer.from('ack\nack\n'));
const configuration={argv:['guest'],env:[],randomBytes:new Uint8Array(16)};

function readSnapshot(e) {
  const length=e.sods_fusion_snapshot()>>>0;
  const bytes=new DataView(e.memory.buffer,e.sods_input_pointer()>>>0,length);
  return Array.from({length:length/8},(_,i)=>bytes.getBigUint64(i*8,true));
}

function install(e) {
  const paths=[['A','B','C'],['A','B'],['B','C']];
  const input=[BigInt(paths.length)];
  for(const path of paths)input.push(BigInt(path.length),...path.map(pc));
  const view=new DataView(e.memory.buffer,e.sods_input(input.length*8)>>>0,input.length*8);
  input.forEach((word,i)=>view.setBigUint64(i*8,word,true));
  assert.equal(e.sods_fusion_install(),1);
}
const totals=([,,,crossings,,abc,,ab,,bc])=>({crossings,abc,ab,bc});
const expected=(crossings,abc,ab,bc)=>({crossings:BigInt(crossings),abc:BigInt(abc),ab:BigInt(ab),bc:BigInt(bc)});
function requireBindings(e) {
  for(const v of ['A','B','C'])assert.equal(e.sods_entry_generation(pc(v)),1n);
}

test('unchanged acknowledged wrapper and real committed inbox separate identical edge marginals from ABC',async()=>{
  const inbox=createOutputInbox(), translate=await open(compilerBytes);
  const image=translate(fixture.bytes);
  await image.module();
  const NativeInstance=WebAssembly.Instance;
  let e,owner;
  // Observe the acknowledged wrapper's true resident exports, never replace
  // the guest, inbox, syscall result, or WebAssembly function table.
  WebAssembly.Instance=function(...arguments_){
    const ins=new NativeInstance(...arguments_);
    if(ins.exports.sods_ack_enable&&ins.exports.sods_fusion_install)e=ins.exports;
    return ins;
  };
  try{ owner=await startAcknowledgedOutput(image,inbox.connect(),configuration); }
  finally{ WebAssembly.Instance=NativeInstance; }
  assert.ok(e);
  async function at(name,phase) {
    for(let i=0;i<160;i++){
      if(e.sods_pc()===pc(name)&&e.sods_register(13)===BigInt(phase))return;
      const step=owner.step(1);
      if(step.kind==='need-code')await step.resume();
      else assert.equal(step.kind,'budget');
    }
    assert.fail('expected bound entry');
  }
  async function acknowledge(write,chars) {
    assert.equal(write.kind,'write');
    assert.equal(write.pc,pc('write_call'));
    const snapshot=readSnapshot(e);
    const before=owner.status();
    assert.deepEqual(owner.step(8192),write,'blocked run cannot advance either stream');
    const receipt=await owner.issue(write.handle).submit();
    assert.equal(receipt.kind,'committed');
    assert.equal(inbox.read().length,chars);
    assert.equal(owner.status().pc,before.pc);
    assert.equal(owner.status().retired,before.retired);
    assert.deepEqual(readSnapshot(e),snapshot);
    assert.equal(receipt.acknowledge(),true);
    assert.equal(owner.publish(write.handle),true);
    assert.equal(owner.publish(write.handle),false);
    assert.equal(owner.status().pc,pc('B'));
    assert.equal(owner.status().rax,4n);
    assert.equal(owner.status().retired,before.retired+1n);
    assert.deepEqual(readSnapshot(e),snapshot,'receipt is not a fragment crossing');
  }
  try {
    await at('A',3);
    requireBindings(e);
    install(e);
    const write=owner.step(8192);
    assert.deepEqual(totals(readSnapshot(e)),expected(1,0,1,0));
    await acknowledge(write,4);
    assert.equal(owner.step(4).kind,'budget');
    assert.equal(owner.status().pc,pc('next'));
    assert.deepEqual(totals(readSnapshot(e)),expected(2,0,1,1));
    requireBindings(e);
    await at('A',4);
    assert.equal(owner.step(6).kind,'budget');
    assert.equal(owner.status().pc,pc('next'));
    assert.deepEqual(totals(readSnapshot(e)),expected(4,1,2,2));
    // The packaged Image normally enables its catalog. Observation coexists,
    // but the previously restricted splice must never skip a catalog check.
    assert.equal(e.sods_fusion_arm(0),0);
    for(let i=0;i<60;i++){
      const result=owner.step(8192);
      if(result.kind==='exit'){
        assert.equal(result.status,fixture.native.status);
        assert.deepEqual(Buffer.from(inbox.read()),fixture.native.stdout);
        return;
      }
      if(result.kind==='write')await acknowledge(result,8);
      else if(result.kind==='need-code')await result.resume();
      else assert.equal(result.kind,'budget');
    }
    assert.fail('expected normal ELF exit');
  } finally { owner.close(); inbox.close(); }
});

function ordinary(module,write) {
  let e;
  e=new WebAssembly.Instance(module,{io:{write(fd,p,n){
    return write(fd,new Uint8Array(e.memory.buffer,p,n).slice());
  }}}).exports;
  const cpu=attach(e);
  cpu.load(fixture.bytes);
  cpu.compileEntries();
  return {e,cpu};
}
const state=({cpu})=>[cpu.context(),cpu.executionUnits(),cpu.work().retired];

test('one catalog-off ordinary owner can acknowledge real output and then run the actual fused export',async()=>{
  const inbox=createOutputInbox(), {port,realm}=inbox.connect();
  const a=ordinary(dual,()=>assert.fail('no synchronous output in opted owner'));
  const bytes=[];
  const b=ordinary(stock,(_,chunk)=>{bytes.push(Buffer.from(chunk));return chunk.length;});
  const owner=a.e.sods_owner();
  const talk=(kind,argument,transfer=[])=>new Promise(resolve=>{
    port.onmessage=({data})=>resolve(data);
    port.postMessage({protocol:'sods-output-inbox/1',kind,...argument},transfer);
  });
  async function paired(budget) {
    const prev=[a,b].map(({cpu})=>cpu.work().tier1Entries);
    const x=a.cpu.run(budget,true),y=b.cpu.run(budget,true);
    assert.deepEqual(x,y);
    assert.deepEqual(state(a),state(b));
    if(x.code===6){
      assert.deepEqual(a.cpu.pendingModule(),b.cpu.pendingModule());
      assert.equal(await a.cpu.compilePending(),true);
      assert.equal(await b.cpu.compilePending(),true);
    }
    return [x,[a,b].map(({cpu},i)=>cpu.work().tier1Entries-prev[i])];
  }
  async function at(name,phase){
    for(let count=0;count<160;count++){
      if(a.e.sods_pc()===pc(name)&&a.e.sods_register(13)===BigInt(phase))return;
      assert.ok([0,6].includes((await paired(1))[0].code));
    }
    assert.fail('expected bound phase');
  }
  async function throughReceipt(calls,acceptedTotal) {
    const [units,beforeCalls]=[a.cpu.executionUnits(),a.cpu.work().tier1Entries];
    const stop=a.cpu.run(100,true);
    assert.equal(stop.code,10);
    assert.equal(stop.pc,pc('write_call'));
    assert.equal(a.cpu.work().tier1Entries-beforeCalls,calls);
    const before=b.cpu.work().tier1Entries;
    const prefix=b.cpu.run(Number(a.cpu.executionUnits()-units),true);
    assert.equal(prefix.pc,stop.pc);
    assert.equal(b.cpu.work().tier1Entries-before,2n);
    assert.equal(prefix.code,0);
    assert.deepEqual(state(a),state(b));
    const capture=readSnapshot(a.e);
    const ticket=a.e.sods_ack_word(owner,1);
    assert.equal(a.e.sods_ack_issue(owner,ticket),1);
    const descriptor=a.e.sods_ack_wire(owner,ticket);
    const wire=new Uint8Array(a.e.memory.buffer,Number(descriptor&0xffffffffn),Number(descriptor>>32n)).slice();
    const receipt=await talk('submit',{wire},[wire.buffer]);
    assert.equal(receipt.kind,'committed');
    assert.equal(inbox.read().length,acceptedTotal);
    assert.deepEqual(state(a),state(b));
    const p=a.e.sods_input(receipt.receipt.length)>>>0;
    new Uint8Array(a.e.memory.buffer,p,receipt.receipt.length).set(receipt.receipt);
    assert.equal(a.e.sods_ack_accept(owner,ticket),1);
    assert.equal(a.e.sods_ack_publish(owner,ticket),1);
    assert.equal(a.e.sods_ack_publish(owner,ticket),0);
    assert.deepEqual(readSnapshot(a.e),capture);
    assert.equal(b.cpu.run(1,true).pc,pc('B'));
    assert.deepEqual(state(a),state(b));
    assert.deepEqual(Buffer.from(inbox.read()),Buffer.concat(bytes));
  }
  try {
    assert.equal((await talk('open',{owner,realm})).kind,'ready');
    assert.equal(a.e.sods_ack_enable(owner,...realm),1);
    await at('A',3);
    requireBindings(a.e);
    install(a.e);
    await throughReceipt(2n,4);
    assert.deepEqual(totals(readSnapshot(a.e)),expected(1,0,1,0));
    assert.deepEqual((await paired(4))[1],[2n,2n]);
    assert.deepEqual(totals(readSnapshot(a.e)),expected(2,0,1,1));
    await at('A',4);
    assert.deepEqual((await paired(6))[1],[3n,3n]);
    assert.deepEqual(totals(readSnapshot(a.e)),expected(4,1,2,2));
    assert.equal(a.e.sods_fusion_arm(0),1);
    // Let both ordinary dispatchers approach the future A on the same retired
    // prefix. The proposal is held, not generated from this separate point.
    await at('A',5);
    const before=state(a), pre=a.cpu.resources();
    assert.equal(a.cpu.run(6,true).code,6);
    assert.deepEqual(state(a),before);
    assert.equal(await a.cpu.compilePending(),true);
    const published=a.cpu.resources();
    assert.equal(published.compilations,pre.compilations+1);
    assert.equal(a.e.sods_entry_generation(pc('A')),2n);
    assert.equal(a.e.sods_entry_generation(pc('B')),1n);
    assert.equal(a.e.sods_entry_generation(pc('C')),1n);
    assert.deepEqual((await paired(6))[1],[1n,3n]);
    await at('A',6);
    await throughReceipt(1n,8);
    assert.deepEqual((await paired(4))[1],[2n,2n]);
    const [out]=await paired(8192);
    assert.equal(out.code,1);
    assert.equal(out.exit,37);
    assert.deepEqual(a.cpu.resources(),published);
    assert.deepEqual(Buffer.from(inbox.read()),fixture.native.stdout);
  } finally { port.close(); inbox.close(); }
});
