import assert from 'node:assert/strict';
import {test} from 'node:test';
import {openDirect} from '../../src/index.mjs';
import {assemble,module} from './support.mjs';
import {instructions} from './register-loop/shape.mjs';

function program(toCounter) {
  return `
    mov $1,%rax
    mov $2,%rbx
    mov $3,%rdx
    mov $4,%r8
    mov $100000,%ecx
  a:
    add %rbx,%rax
    jmp b
    .p2align 5
  b:
    add %rdx,%rbx
    jmp c
    .p2align 5
  c:
    add %r8,%rdx
    add %rax,%r8
    ${toCounter ? 'jmp counter; .p2align 5; counter:' : ''}
    dec %ecx
    jnz a
    pushfq
    push %rcx
    push %r8
    push %rdx
    push %rbx
    push %rax
    mov $48,%edx
    mov %rsp,%rsi
    mov $1,%edi
    mov $1,%eax
    syscall
    mov $37,%edi
    mov $60,%eax
    syscall`;
}

test('a closed DEC32 lap keeps direct jumps inside one compiled body', async t=>{
 const launch=await openDirect(module);
 const compile=WebAssembly.compile;
 let regions=[];
 t.mock.method(WebAssembly,'compile',function(source,...args){
   regions.push(Buffer.from(source));
   return Reflect.apply(compile,WebAssembly,[source,...args]);
 });
 const Instance=WebAssembly.Instance;
 let root;
 t.mock.method(WebAssembly,'Instance',function(source,imports){
   const instance=new Instance(source,imports);
   if(instance.exports.sods_run)root=instance.exports;
   return instance;
 });
 for(const toCounter of [false,true]) {
   const elf=await assemble(program(toCounter));
   assert.equal(elf.native.status,37);
   assert.equal(elf.native.stdout.length,48);
   const chunks=[];
   regions=[];
   const exit=await launch(elf.bytes,(fd,bytes)=>{
     assert.equal(fd,1);
     chunks.push(Buffer.from(bytes));
     return bytes.length;
   },{randomBytes:new Uint8Array(16)});
   assert.equal(exit,37);
   assert.deepEqual(chunks,[elf.native.stdout]);
   const n=toCounter?9:8;
   assert.equal(root.sods_work(0),BigInt(n*100000+19));
   assert.equal(root.sods_work(10),root.sods_work(0));
   assert.equal(regions.length,1);
   const body=instructions(regions[0]);
   assert.deepEqual(body.tables,[n],'exact partial-lap entries remain');
   assert.equal(body.operations.filter(op=>op.op===0x6e).length,1,'one trip quotient for the whole linked lap');
 }
});
