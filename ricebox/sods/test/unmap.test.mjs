import assert from 'node:assert/strict';
import test from 'node:test';
import {assemble,compare,guest,halt,startWitness,translate} from './native-oracle.mjs';

const P=4096;
const map=pages=>`xor %edi,%edi; mov $${pages*P},%esi; mov $3,%edx; mov $34,%r10d; mov $-1,%r8; xor %r9d,%r9d; mov $9,%eax; syscall`;
const unmap=(off,len)=>`lea ${off}(%r12),%rdi; movabs $${len},%rsi; mov $11,%eax; syscall`;
const ck=n=>`cmp $${n},%rax; jne fail`;
const at=(off,ret)=>`mov $1,%edi;lea ${off}(%r12),%rsi;mov $1,%edx;mov $1,%eax;syscall;${ck(ret)}`;
const f=body=>assemble(guest(`cmp %eax,%eax;jne unselected;${body};mov $37,%edi;${halt};fail:mov $91,%edi;${halt};unselected:call *%rax`));
test('munmap implies real page denial, retains both neighbors, accepts double release, and never touches the host',async()=>{
  const elf=f(`${map(133)}; mov %rax,%r12;
    movb $65,${62*P}(%r12);movb $66,${65*P}(%r12);movb $67,${126*P}(%r12);movb $68,${130*P}(%r12);
    ${unmap(63*P,4097)};${ck(0)};${unmap(63*P,1)};${ck(0)};
    ${unmap(127*P,3*P)};${ck(0)};${unmap(127*P+1,4)};${ck(-22)};${unmap(0,0)};${ck(-22)};
    ${at(62*P,1)};${at(63*P,-14)};${at(64*P,-14)};${at(65*P,1)};
    ${at(126*P,1)};${at(127*P,-14)};${at(129*P,-14)};${at(130*P,1)}`);
  const normal=await compare(elf); assert.equal(normal.status,37);assert.equal(Buffer.concat(normal.output[0]).toString(),'ABCD');
  const e=(await WebAssembly.instantiate(translate(elf.elf).bytes,{io:{write:(_f,_p,n)=>n}})).instance.exports;
  assert.equal(startWitness(e,1,0,1),37);const A=e.g12.value;
  for(const [first,n,allowed] of [[0,63*P,true],[0,63*P+1,false],[65*P,62*P,true],[65*P,62*P+1,false],[130*P,3*P,true],[63*P,1,false],[129*P+4095,2,false]]){
    assert.equal(e.address(A+BigInt(first),BigInt(n),6)!==-1,allowed);
  }
});
test('tail shrink hiding an earlier hole re-exposes only fresh zero pages, within the same Wasm capacity',async()=>{
  const elf=f(`${map(5)};mov %rax,%r12;movb $97,(%r12);movb $98,${2*P}(%r12);movb $99,${4*P}(%r12);
    ${unmap(2*P,1)};${ck(0)};${unmap(P,4*P)};${ck(0)};${map(4)};mov %rax,%r13;
    movzbl ${P}(%r13),%ebx;test %ebx,%ebx;jne fail;movzbl ${3*P}(%r13),%ebx;test %ebx,%ebx;jne fail;
    ${at(0,1)};movb $90,${P}(%r13);mov %r13,%r12;${at(P,1)}`);
  const normal=await compare(elf);assert.equal(normal.status,37);assert.equal(Buffer.concat(normal.output[0]).toString(),'aZ');
});
test('REP retires exactly the live prefix abutting an interior anonymous hole in both directions',async()=>{
  for(const back of [false,true]){
    const begin=back?65*P+3:63*P-4,delta=back?-4:4;
    const elf=f(`${map(68)};mov %rax,%r12;${unmap(63*P,2*P)};${ck(0)};lea ${begin}(%r12),%rdi;
      mov $90,%eax;mov $12,%ecx;${back?'std':'cld'};rep stosb`);
    // Explicitly export existing raw registers without changing any code.
    const {observeGlobals}=await import('./observe-globals.mjs');
    const raw=observeGlobals(translate(elf.elf).bytes,[['cursor',7],['count',1]]);
    const b=(await WebAssembly.instantiate(raw,{io:{write(){assert.fail()}}})).instance.exports;
    assert.throws(()=>startWitness(b,1,0,1),WebAssembly.RuntimeError);
    const A=b.g12.value;assert.equal(b.count.value,8n);assert.equal(b.cursor.value,A+BigInt(begin+delta));
    const phys=b.address(A+BigInt(back?65*P:63*P-4),4n,4);
    assert.deepEqual([...new Uint8Array(b.memory.buffer,phys,4)],[90,90,90,90]);
  }
});
