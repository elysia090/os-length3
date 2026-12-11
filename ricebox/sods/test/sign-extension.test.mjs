import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { assemble, compare, guest, halt, startWitness, translate } from "./native-oracle.mjs";
import { observeGlobals } from "./observe-globals.mjs";
const exit37="mov $37,%edi; "+halt, dirty=0x559ba48c91da5f32n;
test("MOVSX: sign at source width, write at destination width, preserve flags and neighboring bits",async()=>{
  // instruction, source lane/physical GPR/bit offset, destination lane/GPR, widths
  const forms=[
    ["movsbw","%ah","%rax",8,"%ax","%rax",8,16],
    ["movsbw","%spl","%rsp",0,"%r9w","%r9",8,16],
    ["movsbl","%ch","%rcx",8,"%edx","%rdx",8,32],
    ["movsbl","%al","%rax",0,"%eax","%rax",8,32],
    ["movsbq","%r8b","%r8",0,"%r8","%r8",8,64],
    ["movswl","%ax","%rax",0,"%eax","%rax",16,32],
    ["movswq","%r9w","%r9",0,"%r12","%r12",16,64],
  ];
  const rows=[], lines=["mov %rsp,%r15"];
  for(const [op,src,srcFull,offset,dst,dstFull,from,to] of forms) {
    const mask=(1n<<BigInt(from))-1n, top=1n<<BigInt(from-1);
    for(const x of [0n,top-1n,top,mask]) {
      const old=(dirty&~(mask<<BigInt(offset)))|(x<<BigInt(offset));
      const before=srcFull===dstFull ? old : dirty;
      const extended=BigInt.asUintN(to,BigInt.asIntN(from,x));
      const target=to===16 ? (before&~65535n)|extended : extended;
      const sourceAfter=srcFull===dstFull ? target : old;
      const df=rows.length%2, at=24*rows.length;
      rows.push([target,sourceAfter,df?0x495n:0x894n]);
      lines.push(df?"mov $0,%r13d; cmp $1,%r13d; std":"mov $0x7fffffff,%r13d; add $1,%r13d; cld",
        `movabs $0x${dirty.toString(16)},${dstFull}; movabs $0x${old.toString(16)},${srcFull}
         ${op} ${src},${dst}; mov ${dstFull},state+${at}(%rip); mov ${srcFull},state+${at+8}(%rip); mov %r15,%rsp
         mov $0,%edx; mov $1,%edi; mov $1,%eax; syscall; and $0xcd5,%r11d; mov %r11,state+${at+16}(%rip)`);
    }
  }
  const size=24*rows.length;
  lines.push(`cld; mov $1,%edi; lea state(%rip),%rsi; mov $${size},%edx; mov $1,%eax; syscall; ${exit37}`);
  const result=await compare(assemble(guest(lines.join("\n"),`.bss\nstate: .skip ${size}`)));assert.equal(result.status,37);
  const bytes=Buffer.concat(result.output[0]);
  for(const [i,row] of rows.entries())assert.deepEqual(row.map((_,j)=>bytes.readBigUInt64LE(24*i+8*j)),row);
});

const memory=(at,flags=4)=>`ENTRY(_start) PHDRS { text PT_LOAD FLAGS(5); data PT_LOAD FLAGS(${flags}); }
    SECTIONS { . = 0x401000; .text : { *(.text) } :text . = ${at}; .data : { *(.data) } :data }`;
test("only the source byte or word is required, including RIP-relative and FS/SIB addresses",async()=>{
  for(const [op,bytes,va,address,want] of [
    ["movsbq",".byte 0x80",0x403fff,"cell(%rip)",-128],
    ["movswq",".short 0x8001",0x403ffe,"-3(%r8,%r9,4)",-32767],
    ["movsbl",".byte 0xff",0x403fff,"%fs:0(%r9) ",0xffffffff],
  ]) {
    const setup=address.startsWith("%fs") ?
      "lea cell(%rip),%rsi; mov $158,%eax; mov $0x1002,%edi; syscall; mov $0,%r9d":
      "lea cell-1(%rip),%r8; mov $1,%r9d";
    const dst=op.endsWith("l")?"%r12d":"%r12";
    const f=assemble(guest(`${setup}; ${op} ${address},${dst}; movabs $${want},%r10
      cmp %r10,%r12; jne bad; ${exit37}; ud2; bad: mov $99,%edi; ${halt}`,`.data\ncell: ${bytes}`),memory(va));
    assert.equal((await compare(f)).status,37);
  }
});

test("a word with only one readable byte faults before any destination or flag change",async()=>{
  for(const [bytes,flags,va] of [[".byte 0x91",4,0x403fff],[".short 0x9155",0,0x403ffe]]) {
    const f=assemble(guest(`mov $0x7fffffff,%r8d; add $1,%r8d; movabs $0x${dirty.toString(16)},%r9
      lea cell(%rip),%r10; movswq (%r10),%r9; mov $37,%r12d; ud2`,`.data\ncell: ${bytes}`),memory(va,flags));
    const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.signal,"SIGSEGV");
    const {instance:{exports:e}}=await WebAssembly.instantiate(
      observeGlobals(translate(f.elf).bytes,[["dst",9],["after",12],["flags",16]]),{io:{write(){assert.fail("unexpected I/O");}}});
    assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
    assert.deepEqual([e.dst.value,e.after.value,e.flags.value&0x8d5n],[dirty,0n,0x894n]);
  }
});

test("the static JMP proof is invalidated by a partial MOVSX destination, not an unrelated destination",async()=>{
  const ld=`ENTRY(_start) PHDRS { text PT_LOAD FLAGS(5); }
    SECTIONS { . = 0x401000; .text : { *(.text) } :text
      . = 0x402000; .first : { *(.first) } :text . = 0x40ff80; .other : { *(.other) } :text }`;
  const paths=`.section .first,"ax"; first: ${exit37}; .section .other,"ax"; mov $73,%edi; ${halt}`;
  for(const dst of ["%cx","%ax"]) {
    const f=assemble(guest(`lea first(%rip),%rax; mov $128,%edx; movsbw %dl,${dst}; jmp *%rax`,paths),ld);
    if(dst==="%cx") assert.equal((await compare(f)).status,37);
    else {
      const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.status,73);
      const {instance:{exports:e}}=await WebAssembly.instantiate(translate(f.elf).bytes,{io:{write(){assert.fail("unexpected I/O");}}});
      assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
    }
  }
});

test("the same-width 66 0F BF form is outside this extension profile only if executed",async()=>{
  for(const take of [false,true]) {
    const f=assemble(guest(`mov $81,%ebx; mov $67,%eax; mov $${Number(take)},%edi
      test %edi,%edi; je done; .byte 0x66,0x0f,0xbf,0xc3; done: mov %eax,%edi; ${halt}`));
    const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.status,take?81:67);
    const {instance:{exports:e}}=await WebAssembly.instantiate(translate(f.elf).bytes,{io:{write(){assert.fail("unexpected I/O");}}});
    if(take) assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
    else assert.equal(startWitness(e,1,0,1),67);
  }
});
