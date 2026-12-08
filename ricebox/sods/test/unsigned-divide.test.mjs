import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import test from "node:test";
import {assemble,compare,guest,halt,startWitness,translate} from "./native-oracle.mjs";
import {observeGlobals} from "./observe-globals.mjs";
import {run} from "../src/index.mjs";

const W=BigInt.asUintN, hx=x=>"0x"+W(64,x).toString(16),ok="mov $37,%edi; "+halt;
const put=n=>`mov $1,%edi; lea result(%rip),%rsi; mov $${n},%edx; mov $1,%eax; syscall`;
const widths={8:["b","%r8b"],16:["w","%r8w"],32:["l","%r8d"],64:["q","%r8"]};
const words=b=>Array.from({length:b.length/8},(_,i)=>b.readBigUInt64LE(i*8));
const native=f=>{const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);return n;};
const raw=async(f,globals=[]) => (await WebAssembly.instantiate(observeGlobals(translate(f.elf).bytes,globals),
  {io:{write(){assert.fail("unexpected output");}}})).instance.exports;
const dreg=0x7123456789abcdefn,hreg=0x536412789035acdbn;
const merge=(x,old,bits,clear=false)=>clear?W(bits,x):(old&~((1n<<BigInt(bits))-1n))|W(bits,x);

for(const bits of [8,16,32,64])test(`unsigned DIV at ${bits} bits agrees on both outputs, preserves the other lanes and DF`,async()=>{
  const hiBit=1n<<BigInt(bits-1),max=hiBit*2n-1n,[suffix,src]=widths[bits];
  const triples=[[0n,0n,1n],[0n,max,1n],[0n,max,max],[1n,0n,2n],[1n,max,2n],[2n,1n,3n],
    [max-1n,max,max],[hiBit-1n,max,hiBit],[1n,2n,max],[hiBit-2n,0n,hiBit+7n]];
  if(bits===64)triples.push(
    [0xfffffffen,0x123456789abcdefn,0xffffffffn],[0x100000000n,0xffffffffffffffffn,0x100000001n],
    [0x4000000000000000n,max,0x8000000000000000n],[0xfffffffffffffffen,max,max],
    // These three also need the second estimate correction on the high digit, low digit, and both.
    [0x407104a9310eb2ebn,0xdf2526828074f58fn,0x420406ca7e473a55n],
    [0x5a53bf0ab5b8d87n,0x79a8220ad374197an,0x22989aa03d833508n],
    [0x9035a9734f9b2983n,0xf48e06eafc84ca56n,0x9c36926ce3ab8984n]);
  const expected=[],code=[];
  for(const [i,[hi,lo,d]] of triples.entries()){
    const N=hi<<BigInt(bits)|lo,q=N/d,r=N%d,df=i%2;
    const ax=bits===8?merge(hi<<8n|lo,dreg,16):merge(lo,dreg,bits);
    const dx=bits===8?hreg:merge(hi,hreg,bits),source=merge(d,0xe3d4675678ab7589n,bits);
    expected.push(bits===8?merge(r<<8n|q,ax,16):merge(q,ax,bits,bits===32),
      bits===8?dx:merge(r,dx,bits,bits===32),source,df?1024n:0n);
    code.push(`movabs $${hx(ax)},%rax; movabs $${hx(dx)},%rdx; movabs $${hx(source)},%r8
      ${df?"std":"cld"}; div${suffix} ${src}; mov %rax,result+${32*i}(%rip); mov %rdx,result+${32*i+8}(%rip)
      mov %r8,result+${32*i+16}(%rip); ${put(0)}; and $1024,%r11d; mov %r11,result+${32*i+24}(%rip)`);
  }
  const n=32*triples.length,f=assemble(guest(code.join("\n")+"\ncld; "+put(n)+"; "+ok,`.data\nresult: .zero ${n}`));
  const out=await compare(f);assert.equal(out.status,37);assert.deepEqual(words(Buffer.concat(out.output[0])),expected);
});

const layout=(va,flags)=>`ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); d PT_LOAD FLAGS(${flags}); }
  SECTIONS { . = 0x401000; .text : { *(.text) } :t . = ${va}; .data : { *(.data) } :d }`;
test("zero, a quotient that overflows, and an unreadable divisor do not write results or retire",async()=>{
  for(const bits of [8,16,32,64])for(const kind of ["zero","overflow","unreadable","partial"]) {
    const [s]=widths[bits],bytes=bits/8;if(kind==="partial"&&bits===8)continue;
    const hi=kind==="zero"?0n:37n,lo=51n;
    const ax=bits===8?merge(hi<<8n|lo,dreg,16):merge(lo,dreg,bits),dx=bits===8?hreg:merge(hi,hreg,bits);
    const size=bytes-(kind==="partial"?1:0),va=0x404000-size;
    const data=".data\ncell: .byte "+(kind==="zero"?0:37)+(size>1?"\n.zero "+(size-1):"");
    const f=assemble(guest(`lea cell(%rip),%r8; movabs $${hx(ax)},%rax; movabs $${hx(dx)},%rdx; cmp %r8,%r8; std
      div${s} (%r8); mov $73,%r14d; cld; ${ok}`,data),layout(va,kind==="unreadable"?0:4));
    assert.equal(native(f).signal,kind==="zero"||kind==="overflow"?"SIGFPE":"SIGSEGV");
    const e=await raw(f,[["a",0],["d",2],["after",14],["flags",16]]);
    assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
    assert.deepEqual([W(64,e.a.value),W(64,e.d.value),e.after.value,e.flags.value&0xcd5n],[ax,dx,0n,0x444n]);
  }
});

test("aliased AL/AH, high-byte source without REX, and FS addressing use old source values",async()=>{
  const f=assemble(guest(`mov $0x0155,%eax; divb %al; mov %rax,result(%rip)
    mov $0x0300,%ebx; mov $0x0100,%eax; divb %bh; mov %rax,result+8(%rip)
    lea divisor(%rip),%rsi; mov $158,%eax; mov $0x1002,%edi; syscall
    mov $17,%eax; mov $0,%edx; divq %fs:-17(%rax); mov %rax,result+16(%rip); mov %rdx,result+24(%rip)
    ${put(32)}; ${ok}`,'.data\ndivisor: .quad 3\nresult: .zero 32'));
  const r=await compare(f);assert.deepEqual(words(Buffer.concat(r.output[0])),[0x104n,0x155n,5n,2n]);
  for(const suffix of ["b %ah","w %dx","l %edx","q %rdx"]) {
    const g=assemble(guest(`mov $0x101,%eax; mov $1,%edx; div${suffix}; ${ok}`));
    assert.equal(native(g).signal,"SIGFPE");const e=await raw(g);
    assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
  }
});

test("a cold 64-bit quotient uses the same process and no extra host service",async()=>{
  const f=assemble(guest(`mov $0,%r14d; call *indirect(%rip); add $2,%r14d; call *indirect(%rip)
    ${put(32)}; ${ok}; ud2; secondary: movabs $0xf48e06eafc84ca56,%rax; movabs $0x9035a9734f9b2983,%rdx
    add %r14,%rax; movabs $0x9c36926ce3ab8984,%r8; divq %r8
    mov %rax,result(,%r14,8); mov %rdx,result+8(,%r14,8); ret`,'.data\nindirect: .quad secondary\nresult: .zero 32'));
  const n=native(f);assert.equal(n.status,37);
  const image=translate(f.elf),out=[];assert.equal(await run(image,(_fd,bytes)=>{out.push(Buffer.from(bytes));return bytes.length;}),37);
  assert.deepEqual(Buffer.concat(out),n.stdout);
  const N=0x9035a9734f9b2983f48e06eafc84ca56n,d=0x9c36926ce3ab8984n;
  assert.deepEqual(words(n.stdout),[N/d,N%d,(N+2n)/d,(N+2n)%d]);
  assert.equal(image.work.compiled,1);assert.equal(image.work.links,1);
});

test("unsupported signed or LOCK division is not silently replaced by unsigned DIV",async()=>{
  for(const instruction of ["idivq %r8",".byte 0xf0; divq %r8"])for(const take of [false,true]){
    const f=assemble(guest(`mov $7,%eax; mov $0,%edx; mov $3,%r8d; mov $${Number(take)},%ebx; test %ebx,%ebx
      je done; ${instruction}; mov $71,%r14d; done: ${ok}`)),n=native(f),e=await raw(f,[["after",14]]);
    if(!take){assert.equal(n.status,37);assert.equal(startWitness(e,1,0,1),37);}
    else{if(instruction.startsWith("idiv"))assert.equal(n.status,37);else assert.equal(n.signal,"SIGILL");
      assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);assert.equal(e.after.value,0n);}
  }
});

test("a known target is preserved for an input or byte-DIV's RDX, but never for a changed quotient/remainder",async()=>{
  const ld=`ENTRY(_start) PHDRS { near PT_LOAD FLAGS(5); far PT_LOAD FLAGS(5); } SECTIONS { . = 0x400100; .text : { *(.text) } :near
    . = 0x401100; .normal : { *(.normal) } :near . = 0x802200; .twice : { *(.twice) } :far }`;
  const paths=`.section .normal,"ax"; normal: mov $73,%edi; ${halt}
    .section .twice,"ax"; twice: ${ok}`;
  const cases=[
    ["lea twice(%rip),%rax; mov $0,%edx; mov $2,%r8d; divq %r8; jmp *%rax",true,73],
    ["lea twice(%rip),%rdx; lea normal(%rip),%rax; movabs $0x100000000,%r8; divq %r8; jmp *%rdx",true,73],
    ["lea twice(%rip),%rdx; mov $6,%eax; mov $2,%r8d; divb %r8b; jmp *%rdx",false,37],
    ["lea twice(%rip),%rcx; mov $6,%eax; mov $0,%edx; divq %rcx; jmp *%rcx",false,37],
  ];
  for(const [body,changed,status] of cases){
    const f=assemble(guest(body,paths),ld),e=await raw(f);assert.equal(native(f).status,status);
    if(changed)assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
    else assert.equal(startWitness(e,1,0,1),status);
  }
});

test("a divisor aliasing the full accumulator is captured before quotient and remainder commit",async()=>{
  const f=assemble(guest(`mov $17,%eax; mov $1,%edx; divq %rax; mov %rax,result(%rip); mov %rdx,result+8(%rip)
    ${put(16)}; ${ok}`,'.data\nresult: .zero 16'));
  const r=await compare(f),n=(1n<<64n)+17n;
  assert.deepEqual(words(Buffer.concat(r.output[0])),[n/17n,n%17n]);
});

test("bare REX selects SPL instead of AH as a byte divisor without leaving the real stack",async()=>{
  const ax=0x729facbe40000144n;
  for (const rex of [false,true]) {
    const f=assemble(guest(`mov %rsp,%r15; lea -512(%rsp),%rsp; and $-256,%rsp; add $211,%rsp
      mov %rsp,%r14; movabs $${hx(ax)},%rax; .byte ${rex?"0x40,":""}0xf6,0xf4
      mov $73,%r13d; mov %rax,result(%rip); mov %r15,%rsp; ${put(8)}; ${ok}`,'.data\nresult: .quad 0'));
    if(rex) {
      const r=await compare(f);assert.equal(r.status,37);
      assert.deepEqual(words(Buffer.concat(r.output[0])),[merge(0x7101n,ax,16)]);
    } else {
      assert.equal(native(f).signal,"SIGFPE");
      const e=await raw(f,[["ax",0],["sp",4],["before",14],["after",13]]);
      assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
      assert.equal(W(64,e.ax.value),ax);assert.equal(e.sp.value,e.before.value);
      assert.equal(e.sp.value&255n,211n);assert.equal(e.after.value,0n);
    }
  }
});
