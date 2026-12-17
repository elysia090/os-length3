import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import test from "node:test";
import { startWitness,assemble, compare, guest, halt, translate} from "./native-oracle.mjs";
import {observeGlobals} from "./observe-globals.mjs";

const exit37="mov $37,%edi; "+halt;
const out=(label,n)=>`mov $1,%edi; lea ${label}(%rip),%rsi; mov $${n},%edx; mov $1,%eax; syscall`;
const dirty=0x1234567887654321n, source=0xfedcba987654c39an;
const imm=n=>"0x"+n.toString(16);
const native=f=>{const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);return n;};

test("8/16-bit MOV preserves other register bits; plain and REX byte names do not alias",async()=>{
  const cases=[
    ["movb $0x81,%ah","rax",8,8,0x81n],["movb %bh,%ah","rax",8,8,0xc3n],
    ["movb %bl,%al","rax",8,0,0x9an],["movb %ah,%bh","rbx",8,8,0xc3n],
    ["movb %bl,%spl","rsp",8,0,0x9an],["movb $0xa4,%r14b","r14",8,0,0xa4n],
    ["movw %bx,%r14w","r14",16,0,0xc39an],["movw $0xb8f1,%bp","rbp",16,0,0xb8f1n],
    [".byte 0xc6,0xc4,0xdf","rax",8,8,0xdfn], // C6 /0 AH, in contrast to REX SPL
    [".byte 0x40,0xc6,0xc4,0xeb","rsp",8,0,0xebn],
    [".byte 0x66,0x41,0xc7,0xc6,0x26,0x91","r14",16,0,0x9126n],
    [".byte 0x66,0x48,0xc7,0xc0,0xfe,0xff,0xff,0xff","rax",64,0,(1n<<64n)-2n],
    ["movl %ebx,%eax","rax",32,0,source&0xffffffffn],
  ];
  const code=["mov %rsp,%r15"],expected=[];
  for(const [i,[op,dst,width,shift,value]] of cases.entries()) {
    const mask=((1n<<BigInt(width))-1n)<<BigInt(shift);
    const src=dst==="rbx"?"rax":"rbx";
    expected.push(width>=32?value:(dirty&~mask)|(value<<BigInt(shift)));
    code.push(`mov $0x7fffffff,%r13d; add $1,%r13d
      movabs $${imm(source)},%${src}; movabs $${imm(dirty)},%${dst}; ${op}
      mov %${dst},result+${i*16}(%rip); mov %r15,%rsp
      mov $1,%edi; mov $0,%edx; mov $1,%eax; syscall
      and $0x8d5,%r11d; mov %r11,result+${i*16+8}(%rip)`);
  }
  code.push(out("result",cases.length*16),exit37);
  const a=await compare(assemble(guest(code.join("\n"),`.bss\nresult: .skip ${cases.length*16}`)));
  const bytes=Buffer.concat(a.output[0]);assert.equal(a.status,37);
  for(const [i,want] of expected.entries())
    assert.deepEqual([bytes.readBigUInt64LE(i*16),bytes.readBigUInt64LE(i*16+8)],[want,0x894n],cases[i][0]);
});

test("RIP+immediate uses the end of the full instruction, and FS/SIB byte/word transfers keep neighbors",async()=>{
  const f=assemble(guest(`lea result(%rip),%rsi; mov $158,%eax; mov $0x1002,%edi; syscall
    movb $0x81,result+2(%rip); movw $0xcafe,result+4(%rip)
    movabs $${imm(dirty)},%rax; movb %ah,result+6(%rip); movb result+2(%rip),%ah
    mov $2,%r12d; movabs $-1,%r13; movw %ax,%fs:4(%r13,%r12,2)
    mov $0,%r14d; movw %fs:4(%r13,%r12,2),%r14w; mov %rax,result+16(%rip); mov %r14,result+24(%rip)
    ${out("result",32)}; ${exit37}`, ".data\nresult: .fill 32,1,0x51"));
  const a=await compare(f), bytes=Buffer.concat(a.output[0]), expected=Buffer.alloc(32,0x51);
  expected[2]=0x81;expected.writeUInt16LE(0xcafe,4);expected[6]=0x43;expected.writeUInt16LE(0x8121,7);
  expected.writeBigUInt64LE((dirty&~0xff00n)|0x8100n,16);expected.writeBigUInt64LE(0x8121n,24);
  assert.deepEqual(bytes,expected);
});

test("a narrow MOV requires exactly its source/destination width, and a plain store needs only write access",async()=>{
  for(const [op,width,flags,left,store] of [
    ["movb (%r9),%ah",1,4,1,false], ["movw (%r9),%ax",2,4,2,false],
    ["movw (%r9),%ax",2,4,1,false], ["movb (%r9),%ah",1,0,1,false],
    ["movb %ah,(%r9)",1,2,1,true], ["movw %ax,(%r9)",2,6,1,true],
    ["movb $0xba,(%r9)",1,4,1,true], ["movw $0xcafe,(%r9)",2,6,2,true],
  ]) {
    const va=0x404000-left,ok=left>=width&&(flags&(store?2:4))!==0;
    const l=`ENTRY(_start) PHDRS { c PT_LOAD FLAGS(5); d PT_LOAD FLAGS(${flags}); }
      SECTIONS { . = 0x401000; .text : { *(.text) } :c . = ${va}; .data : { *(.data) } :d }`;
    // AH and (%r9) cannot coexist in one real encoding. Use RBX for that case.
    const insn=op.includes("%ah")?op.replace("%r9","%rbx"):op, addr=op.includes("%ah")?"rbx":"r9";
    const f=assemble(guest(`movabs $${imm(dirty)},%rax; lea cell(%rip),%${addr}
      ${insn}; mov $37,%r13d; ud2`,`.data\ncell: .fill ${left},1,0x51`),l);
    assert.equal(native(f).signal,ok?"SIGILL":"SIGSEGV",insn);
    const {instance:{exports:e}}=await WebAssembly.instantiate(
      observeGlobals(translate(f.elf).bytes,[["rax",0],["after",13]]),{io:{write(){assert.fail();}}});
    assert.throws(()=>startWitness(e, 1,0,1),WebAssembly.RuntimeError);
    assert.equal(e.after.value,ok?37n:0n);
    let val=dirty;const mem=Buffer.alloc(left,0x51);
    if(ok&&!store) val=width===1?(dirty&~0xff00n)|0x5100n:(dirty&~0xffffn)|0x5151n;
    if(ok&&store) {if(width===1)mem[0]=0x43;else mem.writeUInt16LE(0xcafe);}
    assert.equal(e.rax.value,val,insn);
    assert.deepEqual(Buffer.from(e.memory.buffer,va-0x401000,left),mem,insn);
  }
});

test("partial MOV does not justify a full 64-bit register-JMP target",async()=>{
  for(const [op,reg,keep] of [["movb %al,%al","rax",false],["movw %r8w,%r8w","r8",false],
                              ["movb $0x7e,%ah","r8",true],["movw $0x300,%ax","r8",true]]) {
    const f=assemble(guest(`lea target(%rip),%${reg}; ${op}; jmp *%${reg}; target: ${exit37}`));
    assert.equal(native(f).status,37);
    if(keep)assert.equal((await compare(f)).status,37);
    else {
      const {instance:{exports:e}}=await WebAssembly.instantiate(translate(f.elf).bytes,{io:{write(){assert.fail();}}});
      assert.throws(()=>startWitness(e, 1,0,1),WebAssembly.RuntimeError);
    }
  }
});
