import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import test from "node:test";
import {assemble,compare,guest,halt,startWitness,translate} from "./native-oracle.mjs";
import {observeGlobals} from "./observe-globals.mjs";

const ok="mov $37,%edi; "+halt,va=0x403000,physical=0x2000;
const layout=f=>`ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); d PT_LOAD FLAGS(${f}); }
  SECTIONS { . = 0x401000; .text : { *(.text) } :t . = ${va}; .data : { *(.data) } :d }`;
const native=f=>{const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);return n;};
const hex=n=>"0x"+BigInt.asUintN(64,n).toString(16);
const write=n=>`mov $1,%eax; mov $1,%edi; lea out(%rip),%rsi; mov $${n},%edx; syscall`;
const truncate=(bits,x)=>BigInt.asUintN(bits,x);
const left=0x3141592689abcdefn,source=0x55789234ff0401c2n;
const begin=0x15149bcfd15e4a73n,end=0xfa1184045debb37cn;

for (const [bits,suf,src] of [[8,"b","%r8b"],[16,"w","%r8w"],[32,"l","%r8d"],[64,"q","%r8"]])
  test(`private LOCK accepts only register/immediate-to-memory or unary RMW; ${bits}-bit flags and guards agree with Linux`,async()=>{
    const body=[],want=[],ops=["or","and","xor","add","sub","adc","sbb","inc","dec","neg","not"];
    for(const op of ops)for(const carry of [0,1]){
      const mask=(1n<<BigInt(bits))-1n,unary=["inc","dec","neg","not"].includes(op);
      const lhs=truncate(bits,left),rhs=carry?3n:truncate(bits,source),v=op==="or"?lhs|rhs:op==="and"?lhs&rhs:op==="xor"?lhs^rhs:
        op==="add"?lhs+rhs:op==="sub"?lhs-rhs:op==="adc"?lhs+rhs+BigInt(carry):op==="sbb"?lhs-rhs-BigInt(carry):
        op==="inc"?lhs+1n:op==="dec"?lhs-1n:op==="neg"?-lhs:~lhs;
      const pos=40*want.length,flagmask=["or","and","xor"].includes(op)?0xcc5:0xcd5;
      want.push([begin,(left&~mask)|truncate(bits,v),end,source]);
      body.push(`movabs $${hex(left)},%r10; mov %r10,word(%rip); movabs $${hex(source)},%r8
        lea word-8(%rip),%r12; mov $1,%ecx; ${carry?"mov $0,%r10d; cmp $1,%r10d; std":"cmp %r10d,%r10d; cld"}
        lock ${op}${suf} ${unary?"":(carry?"$3":src)+","}(%r12,%rcx,8)
        mov before(%rip),%r10; mov %r10,out+${pos}(%rip); mov word(%rip),%r10; mov %r10,out+${pos+8}(%rip)
        mov after(%rip),%r10; mov %r10,out+${pos+16}(%rip); mov %r8,out+${pos+24}(%rip)
        ${write(0)}; and $${flagmask},%r11d; mov %r11,out+${pos+32}(%rip); cld`);
    }
    const n=40*want.length;
    const f=assemble(guest(body.join("\n")+"\n"+write(n)+"; "+ok,`.data\n.p2align 4\nbefore: .quad ${hex(begin)}\nword: .quad 0\nafter: .quad ${hex(end)}\nout: .zero ${n}`));
    const r=await compare(f);assert.equal(r.status,37);const out=Buffer.concat(r.output[0]);assert.equal(out.length,n);
    for(const [i,expect] of want.entries())assert.deepEqual([0,8,16,24].map(k=>out.readBigUInt64LE(40*i+k)),expect);
    // compare() above also compares each masked RFLAGS word with native Linux.
  });

test("LOCK register/read-only-operator/source-only/shift is illegal; legal, unimplemented XADD remains distinct",async()=>{
  for(const [op,signal] of [[".byte 0xf0; addq %rax,%rdx","SIGILL"],[".byte 0xf0; addq (%r8),%rdx","SIGILL"],
    [".byte 0xf0; cmpq $1,(%r8)","SIGILL"],[".byte 0xf0; testq $1,(%r8)","SIGILL"],
    [".byte 0xf0; shlq (%r8)","SIGILL"],["lock xaddq %rdx,(%r8)",null]]){
    for(const selected of [0,1]){
      const f=assemble(guest(`lea word(%rip),%r8; mov $19,%edx; mov $${selected},%eax; test %eax,%eax; je done
        ${op}; mov $73,%r14d; done: ${ok}`,'.data\nword: .quad 29'),layout(6)),n=native(f);
      const e=(await WebAssembly.instantiate(observeGlobals(translate(f.elf).bytes,[["d",2],["after",14]]),
        {io:{write(){assert.fail();}}})).instance.exports;
      if(!selected){assert.equal(n.status,37);assert.equal(startWitness(e,1,0,1),37);}
      else{if(signal)assert.equal(n.signal,signal);else assert.equal(n.status,37);assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);}
      assert.equal(e.after.value,0n);assert.equal(e.d.value,19n);assert.equal(new DataView(e.memory.buffer).getBigUint64(physical,true),29n);
    }
  }
});

test("even no-op LOCK OR requires R|W; a faulting LOCK NOT cannot alter prefix bytes",async()=>{
  for(const [flags,size,operation] of [[4,8,"orq %rdx,"],[2,8,"orq %rdx,"],[6,7,"orq %rdx,"],[6,7,"notq "]]) {
    // Keep the locked host operand inside one cache line; Linux page padding and PF_W are distinct from declared access.
    const f=assemble(guest(`lea word(%rip),%rax; mov $0,%ecx; mov $0,%edx; std; mov $0x7fffffff,%r8d; add $1,%r8d
      lock ${operation}(%rax,%rcx,8); mov $73,%r14d; cld; ${ok}`,`.data\nword: .fill ${size},1,0x5a`),layout(flags));
    const n=native(f);if(flags===4)assert.equal(n.signal,"SIGSEGV");else assert.equal(n.status,37);
    const e=(await WebAssembly.instantiate(observeGlobals(translate(f.elf).bytes,[["fl",16],["after",14]]),{io:{write(){assert.fail();}}})).instance.exports;
    assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
    assert.equal(e.fl.value&0xcd5n,0xc94n);assert.equal(e.after.value,0n);
    assert.deepEqual(Buffer.from(e.memory.buffer,physical,size),Buffer.alloc(size,0x5a));
  }
});

test("one LOCK and one operand-size prefix may appear in either order; duplicate LOCK is outside the profile",async()=>{
  const before=0x8877665544331101n;
  for(const [prefix,admitted] of [["0xf0,0x66",true],["0x66,0xf0",true],["0xf0,0xf0,0x66",false]])for(const selected of [0,1]) {
    const f=assemble(guest(`lea word(%rip),%rbx; mov $${selected},%eax; test %eax,%eax; je done
      .byte ${prefix},0x83,0x0b,4; done: mov $1,%eax; mov $1,%edi; lea word(%rip),%rsi; mov $8,%edx; syscall; ${ok}`,
      `.data\nword: .quad ${hex(before)}`),layout(6));
    const n=native(f),expected=selected?before|4n:before;
    // Repeated same-group prefixes are outside the portable contract; this Intel CPU executes them.
    if(!n.signal){assert.equal(n.status,37);assert.equal(n.stdout.readBigUInt64LE(),expected);}
    else{assert.equal(n.signal,"SIGILL");assert.equal(Boolean(selected)&&!admitted,true);}
    const chunks=[];const e=(await WebAssembly.instantiate(translate(f.elf).bytes,{io:{write(_fd,p,len){
      chunks.push(Buffer.from(new Uint8Array(e.memory.buffer,p,len)));return len;}}})).instance.exports;
    if(admitted||!selected){assert.equal(startWitness(e,1,0,1),37); assert.equal(Buffer.concat(chunks).readBigUInt64LE(),expected);}
    else{assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);assert.equal(chunks.length,0);
      assert.equal(new DataView(e.memory.buffer).getBigUint64(physical,true),before);}
  }
});
