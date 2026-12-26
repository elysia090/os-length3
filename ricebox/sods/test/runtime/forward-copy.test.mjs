// An ordinary ELF containing the six original Bash instructions in order.
// Linux is the complete-run oracle; the resident CPU supplies exact prefixes.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {readFile} from 'node:fs/promises';
import {open,run} from '../../src/index.mjs';
import {assemble,instantiate,module} from './support.mjs';
const ordinary=`lea source-1(%rip),%rsi
lea target-1(%rip),%rax
header: add $1,%rsi
add $1,%rax
copy_load: movzbl (%rsi),%edx
copy_store: mov %dl,(%rax)
copy_test: test %dl,%dl
copy_branch: jne header
after: mov $1,%eax
mov $1,%edi
lea target(%rip),%rsi
mov $6202,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall
.section .data
.balign 4096
.fill 19,1,0x39
source: .fill 3000,1,0x85
.fill 3200,1,0x71
.byte 0,0xff
.balign 4096
.fill 137,1,0x13
target: .fill 6202,1,0xcd`;
const moduleImports=r=>WebAssembly.Module.imports(new WebAssembly.Module(r.pendingModule()));
const compatibleCopyImport={module:'engine',name:'stack',kind:'function'};
const output=()=>{const a=[];return [a,(fd,b)=>{a.push([fd,Buffer.from(b)]);return b.length;}];};
async function pair(elf) {
 const make=()=>{const[o,writer]=output(),e=instantiate(module,writer);e.load(elf.bytes);return[e,o];};
 const [a,ao]=make(),[b,bo]=make();
 const ha=a.run(12000),hb=b.run(12000);assert.deepEqual(ha,hb);assert.equal(ha.code,6);
 assert.deepEqual(moduleImports(a),[compatibleCopyImport]);
 assert.equal(ha.pc,elf.symbols.get('header'));assert.equal(await a.compilePending(),true);
 return{a,b,ao,bo,initial:a.work().retired};
}
function state(r,c){return[c,r.context(),r.executionUnits(),r.work().retired,Array.from({length:16},(_,i)=>r.register(i))];}
test('a proved forward byte copy preserves every short grant and both page boundaries',async()=>{
 const elf=await assemble(ordinary);assert.equal(elf.native.status,37);assert.equal(elf.native.stderr.length,0);
 const {a,b,ao,bo,initial}=await pair(elf);
 for(let delta=0;delta<36;delta++){
   // Separate single-instruction calls check the resumed non-entry phases.
   const aa=a.run(1),bb=b.run(1);assert.deepEqual(state(a,aa),state(b,bb));
 }
 const p=a.run(0),q=b.run(0);assert.deepEqual(state(a,p),state(b,q));
 const aa=a.run(100000),bb=b.run(100000);assert.deepEqual(state(a,aa),state(b,bb));
 assert.equal(aa.exit,37);assert.equal(a.work().compiledEntries>0n,true);assert.ok(a.work().compiledRetired>30000n);
 assert.deepEqual(ao,bo);assert.deepEqual(ao,[[1,elf.native.stdout]]);
 assert.deepEqual(ao[0][1].subarray(-3),Buffer.from([0x71,0,0xcd]));
 for(const n of [0,1,2,3,4,5,6,7,8,9,10,11,12,13,19,55,127,128,129,767,768,769,8191,8192,8193]){
  const {a:l,b:r}=await pair(elf);const x=l.run(n),y=r.run(n);assert.deepEqual(state(l,x),state(r,y));
  assert.equal(l.work().retired-initial,BigInt(n));
 }
});
// Fault here is normal application memory protection, not a guard refusal.
// The loaded byte must be visible on the first protected store, but neither a
// store after NUL nor an unpublished reader of the following page may run.
for(const mode of ['protect-destination','protect-source','nul-at-final-readable-byte']){
test(''+mode+' agrees with the resident CPU and native Linux',async()=>{
 const dst=mode==='protect-destination';
 const protectedData=`mov $9,%eax
xor %edi,%edi
mov $8192,%esi
mov $3,%edx
mov $34,%r10d
mov $-1,%r8
xor %r9d,%r9d
syscall
mov %rax,%r13
mov %rax,%rdi
mov $4096,%ecx
mov $0x81,%al
rep stosb
${mode==='nul-at-final-readable-byte'?'movb $0,4095(%r13)':''}
lea 4096(%r13),%rdi
mov $4096,%esi
mov $${dst?1:0},%edx
mov $10,%eax
syscall
lea ${dst?'input-1(%rip)':'-1(%r13)'},%rsi
lea ${dst?'-1(%r13)':'target-1(%rip)'},%rax
header: add $1,%rsi
add $1,%rax
copy_load: movzbl (%rsi),%edx
copy_store: mov %dl,(%rax)
test %dl,%dl
jne header
mov $60,%eax
mov $37,%edi
syscall
.data
.balign 4096
input: .fill 4100,1,0x9f
target: .fill 4100,1,0xcd`;
 const elf=await assemble(protectedData);const expected=mode==='nul-at-final-readable-byte'?1:2;
 assert.equal(elf.native.signal,expected===1?null:'SIGSEGV');if(expected===1)assert.equal(elf.native.status,37);
 const {a,b}=await pair(elf);
 const paidBefore=a.executionUnits(),retiredBefore=a.work().retired;
 const passed=a.run(100000),oracle=b.run(100000);
 assert.deepEqual(state(a,passed),state(b,oracle));assert.equal(passed.code,expected);
 const spent=a.executionUnits()-paidBefore,finished=a.work().retired-retiredBefore;
 assert.ok(a.work().compiledRetired>0n);
 assert.equal(spent,finished+BigInt(expected===2));
 if(expected===2){
   assert.equal(passed.pc,elf.symbols.get(dst?'copy_store':'copy_load'));
   assert.equal(a.register(2),dst?0x9fn:0x81n);assert.equal(passed.fault,a.register(dst?0:6));
   for (const adjustment of [-1,0,1]) {
     const {a:x,b:y}=await pair(elf);
     const grant=Number(spent)+adjustment, before=x.executionUnits(), prior=x.work().retired;
     const got=x.run(grant), want=y.run(grant);
     assert.deepEqual(state(x,got),state(y,want));
     assert.equal(got.code,adjustment<0?0:2);
     assert.equal(x.executionUnits()-before,adjustment<0?spent-1n:spent);
     assert.equal(x.work().retired-prior,finished);
     if(adjustment<0) {
       const failed=x.run(1), which=y.run(1);
       assert.deepEqual(state(x,failed),state(y,which));
       assert.equal(failed.code,2);
       assert.equal(x.executionUnits()-before,spent);
       assert.equal(x.work().retired-prior,finished);
     }
   }
 }
});
}
test('a different TEST width is not assigned the byte-loop implementation',async()=>{
 const input=await assemble(ordinary.replace('test %dl,%dl','test %edx,%edx'));
 const r=instantiate(module,(_,b)=>b.length);r.load(input.bytes);
 assert.equal(r.run(12000).code,6);assert.notDeepEqual(moduleImports(r),[compatibleCopyImport]);
 assert.equal(await r.compilePending(),true);
 for(let n=0;n<10;n++){const s=r.run(100000);if(s.code===6){await r.compilePending();continue;}assert.equal(s.code,1);assert.equal(s.exit,37);return;}
 assert.fail('no guest exit');
});

test('zero grant returns without dereferencing even the unused frame argument',async()=>{
 const input=await assemble(ordinary),e=instantiate(module,(_,b)=>b.length);e.load(input.bytes);
 assert.equal(e.run(12000).code,6);
 const compiled=new WebAssembly.Module(e.pendingModule());
 const core=new WebAssembly.Instance(module,{io:{write(){throw Error('unexpected output');}}});
 const region=new WebAssembly.Instance(compiled,{engine:{stack:core.exports.sods_region_stack}});
 assert.equal(region.exports.run(-1,0),0);
});
test('two fresh owners of one Image reuse code, but start with their own original destination bytes',async()=>{
 const elf=await assemble(ordinary),compiler=await readFile(process.env.SODS_WASM);
 const image=(await open(compiler))(elf.bytes);
 const saved=[];
 for(let i=0;i<2;i++){
  const [out,write]=output();
  assert.equal(await run(image,write,{argv:['guest'],env:[],randomBytes:new Uint8Array(16)}),37);
  assert.deepEqual(out,[[1,elf.native.stdout]]);
  saved.push({...image.work});
 }
 assert.ok(saved[0].compiled>0);assert.ok(saved[0].links>0);
 assert.equal(saved[1].compiled,saved[0].compiled);
 assert.ok(saved[1].links>saved[0].links);
});
test('a byte-copy entry cannot change the meaning of another compiled stack call',async()=>{
 const code=ordinary.replace('after: mov $1,%eax',`after: mov $20000,%ebx
lea word_transfer(%rip),%r11
jmp *%r11
word_transfer: lea target(%rip),%r12
pushq (%r12)
popq 3333(%r12)
dec %ebx
jnz word_transfer
mov $1,%eax`);
 const elf=await assemble(code),[out,writer]=output(),e=instantiate(module,writer);
 assert.equal(elf.native.status,37);
 e.load(elf.bytes);e.compileEntries();
 let copies=0,stacks=0;
 for(let turn=0;turn<10;turn++){
  const stop=e.run(100000);
  if(stop.code===6){
   const imports=moduleImports(e);
   if(imports.length===1&&imports[0].name==='stack')copies++;
   else if(imports.some(m=>m.name==='stack'))stacks++;
   assert.equal(await e.compilePending(),true);
   continue;
  }
  assert.equal(stop.exit,37);assert.equal(copies,1);assert.ok(stacks>0);
  assert.ok(e.work().compiledRetired>30000n);
  assert.deepEqual(out,[[1,elf.native.stdout]]);
  assert.deepEqual(out[0][1].subarray(3332,3342),Buffer.from([0x71,...Array(8).fill(0x85),0x71]));
  return;
 }
 assert.fail('byte copy and stack calls did not reach native output');
});
