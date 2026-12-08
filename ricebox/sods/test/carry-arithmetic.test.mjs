import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import test from "node:test";
import {assemble,compare,guest,halt,startWitness,translate} from "./native-oracle.mjs";
import {observeGlobals} from "./observe-globals.mjs";

const W=BigInt.asUintN,S=BigInt.asIntN,h=x=>"0x"+W(64,x).toString(16),ok="mov $37,%edi; "+halt;
const register={8:["b","%r9b","%r10b"],16:["w","%r9w","%r10w"],32:["l","%r9d","%r10d"],64:["q","%r9","%r10"]};
const publish=n=>`mov $1,%edi; lea out(%rip),%rsi; mov $${n},%edx; mov $1,%eax; syscall`;
const words=b=>Array.from({length:b.length/8},(_,i)=>b.readBigUInt64LE(i*8));
const cin=k=>`mov $0,%edi; cmp $${k},%edi`;
const native=f=>{const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);return n;};

function oracle(w,a,b,k,sub) {
  const sign=1n<<BigInt(w-1),m=2n*sign,dir=sub?-1n:1n;
  a=W(w,a);b=W(w,b);const u=a+dir*(b+k),signed=S(w,a)+dir*(S(w,b)+k),r=W(w,u);
  const carry=u<0n||u>=m,nibble=(a&15n)+dir*((b&15n)+k);
  const parity=(r&255n).toString(2).split("1").length%2===1;
  const flag=BigInt(carry)|(BigInt(parity)<<2n)|(BigInt(nibble<0n||nibble>=16n)<<4n)|
    (BigInt(!r)<<6n)|(BigInt((r&sign)!==0n)<<7n)|(BigInt(signed < -sign||signed>=sign)<<11n);
  return [r,flag];
}
for(const w of [8,16,32,64])test(`ADC/SBB ${w} use full signed/unsigned arithmetic and incoming carry for all six defined flags`,async()=>{
  const H=1n<<BigInt(w-1),M=2n*H-1n,[s,src,dst]=register[w],code=[],expected=[];
  for(const sub of [false,true])for(const k of [0n,1n])for(const [a,b] of [
    [0n,0n],[M,M],[0n,M],[M,0n],[H-1n,0n],[H,0n],[H-1n,H-1n],[H,H],[H-1n,H],[H,H-1n],
    [15n,0n],[16n,0n],[1n,1n],[0x7en,0x81n],[17n,30n]]) {
    const dflag=code.length%2?0x400n:0n;
    const ra=W(64,(0x98981fe234560000n&~M)|a), rb=W(64,(0x787898ea12340000n&~M)|b);
    const [r,flag]=oracle(w,a,b,k,sub), at=24*code.length;
    code.push(`movabs $${h(ra)},%r10; movabs $${h(rb)},%r9; ${cin(k)}; ${dflag?"std":"cld"}
      ${sub?"sbb":"adc"}${s} ${src},${dst}; mov %r10,out+${at}(%rip); mov %r9,out+${at+8}(%rip)
      ${publish(0)}; and $0xcd5,%r11d; mov %r11,out+${at+16}(%rip)`);
    expected.push(w<32?(ra&~M)|r:r,rb,flag|dflag);
  }
  const count=expected.length*8,f=assemble(guest(code.join("\n")+"\ncld; "+publish(count)+"; "+ok,`.data\nout: .zero ${count}`));
  const r=await compare(f);assert.equal(r.status,37);assert.deepEqual(words(Buffer.concat(r.output[0])),expected);
});

test("full-width and sign-extended immediates, byte aliases, memory source/destination, and two-word carry chain",async()=>{
  const f=assemble(guest(`movabs $0x8222111111111100,%rax; ${cin(1)}
    .byte 0x14,0xff; mov %rax,out(%rip); .byte 0x1c,0xff; mov %rax,out+8(%rip)
    movabs $0x3333444455551234,%rax; ${cin(1)}; .byte 0x66,0x15,0xff,0xff; mov %rax,out+16(%rip)
    .byte 0x66,0x1d,0xff,0xff; mov %rax,out+24(%rip)
    movabs $0x77778888999900fe,%rax; movabs $0x2468,%rbx; ${cin(1)}; adcb %bl,%ah; sbbb %ah,%bl
    mov %rax,out+32(%rip); mov %rbx,out+40(%rip)
    movabs $0x8888aaaacccc1234,%r9; ${cin(1)}; adcw $-1,%r9w; sbbw $0xabcd,%r9w; mov %r9,out+48(%rip)
    mov $-1,%r9; mov $9,%r10d; ${cin(0)}; adcq $1,%r9; adcq $0,%r10; mov %r9,out+56(%rip); mov %r10,out+64(%rip)
    ${cin(0)}; sbbq $1,%r9; sbbq $0,%r10; mov %r9,out+72(%rip); mov %r10,out+80(%rip)
    lea x(%rip),%rsi; mov $158,%eax; mov $0x1002,%edi; syscall; mov $4,%r12d; ${cin(1)}
    adcl $-1,%fs:-8(,%r12,2); mov $0,%edx; sbbl x(%rip),%edx; mov %rdx,out+88(%rip)
    adcb $1,x+1(%rip); movzbl x+1(%rip),%ecx; mov %rcx,out+96(%rip); ${publish(104)}; ${ok}`,
    ".data\nx: .long 0x100ff\nout: .zero 104"));
  const r=await compare(f);assert.equal(r.status,37);
  const obs=words(Buffer.concat(r.output[0]));assert.deepEqual(obs.slice(7,11),[0n,10n,(1n<<64n)-1n,9n]);
  assert.equal(obs[4],0x77778888999969fen);assert.equal(obs[5],0x24ffn);
});

const layout=(va,permission)=>`ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); d PT_LOAD FLAGS(${permission}); }
 SECTIONS { . = 0x401000; .text : { *(.text) } :t . = ${va}; .data : { *(.data) } :d }`;
test("carry RMW validates the whole original address and both permissions before changing data or any flag",async()=>{
  for(const [perm,size,op,nativeOK] of [[4,8,"adcq %r9,(%r12)",false],[2,8,"sbbq %r9,(%r12)",true],
    [6,7,"adcq %r9,(%r12)",false],[0,8,"sbbq (%r12),%r9",false]]) {
    const va=0x404000-size;
    const f=assemble(guest(`mov $0,%edi; cmp $1,%edi; movabs $0x123456789abcdef0,%r9; lea x(%rip),%r12
      ${op}; mov $1,%r14d; ${ok}`,`.data\nx: .fill ${size},1,0x69`),layout(va,perm));
    const n=native(f);if(nativeOK)assert.equal(n.status,37);else assert.equal(n.signal,"SIGSEGV");
    const {instance:{exports:e}}=await WebAssembly.instantiate(observeGlobals(translate(f.elf).bytes,[["r9",9],["flags",16],["after",14]]),
      {io:{write(){assert.fail();}}});assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
    assert.deepEqual([e.r9.value,e.flags.value&0x8d5n,e.after.value],[0x123456789abcdef0n,0x95n,0n]);
    assert.deepEqual(Buffer.from(e.memory.buffer,va-0x401000,size),Buffer.alloc(size,0x69));
  }
});

test("valid LOCKed memory carry operations remain outside this private non-atomic ALU profile",async()=>{
  for(const skip of [false,true]) {
    const f=assemble(guest(`${cin(1)}; mov $${skip?0:1},%edx; test %edx,%edx; je done; lock adcq $1,x(%rip)
      done: mov $37,%r14d; ${ok}`,'.data\nx: .quad 42'),layout(0x403000,6));
    assert.equal(native(f).status,37);const {instance:{exports:e}}=await WebAssembly.instantiate(
      observeGlobals(translate(f.elf).bytes,[["after",14]]),{io:{write(){assert.fail();}}});
    if(skip)assert.equal(startWitness(e,1,0,1),37);
    else {assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);assert.equal(e.after.value,0n);}
    assert.equal(new DataView(e.memory.buffer).getBigUint64(0x2000,true),42n);
  }
});

test("a carry-written AH invalidates a known jump; other byte lanes, a source or a memory destination do not",async()=>{
  const ld=`ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); d PT_LOAD FLAGS(6); }
    SECTIONS { . = 0x400100; .text : { *(.text) } :t . = 0x401100; .left : { *(.left) } :t
      . = 0x401200; .right : { *(.right) } :t . = 0x403000; .data : { *(.data) } :d }`;
  const landings=`.section .left,"ax"; left: ${ok}
    .section .right,"ax"; right: mov $73,%edi; ${halt}
    .data; cell: .byte 0`;
  for(const op of ["adc","sbb"])for(const k of [0,1]) {
    const start=op==="adc"?"left":"right",initial=op==="adc"?37:73;
    for(const [body,clobber] of [[`${op}b $0,%ah`,true],[`${op}b $0,%ch`,false],
      [`${op}b %ah,cell(%rip)`,false],[`${op}b %al,%bh`,false]]) {
      const f=assemble(guest(`lea ${start}(%rip),%rax; ${cin(k)}; ${body}; jmp *%rax`,landings),ld);
      assert.equal(native(f).status,clobber&&k?110-initial:initial);
      const {instance:{exports:e}}=await WebAssembly.instantiate(translate(f.elf).bytes,{io:{write(){assert.fail();}}});
      if(clobber)assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
      else assert.equal(startWitness(e,1,0,1),initial);
    }
  }
});

test("both immediate encodings of SBBW −1 compare unsigned 16-bit operands for borrow",async()=>{
  for(const tail of ["0x83,0xd9,0xff","0x81,0xd9,0xff,0xff"]){
    const f=assemble(guest(`mov $0xffff,%r9d; ${cin(0)}; .byte 0x66,0x41,${tail}
      mov %r9,out(%rip); ${publish(0)}; and $0x8d5,%r11d; mov %r11,out+8(%rip); ${publish(16)}; ${ok}`,'.data\nout: .zero 16'));
    const r=await compare(f);assert.deepEqual(words(Buffer.concat(r.output[0])),[0n,0x44n]); // PF/ZF, no CF
  }
});
