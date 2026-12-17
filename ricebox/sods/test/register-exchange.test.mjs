import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { assemble, compare, guest, halt, startWitness, translate } from "./native-oracle.mjs";
import { observeGlobals } from "./observe-globals.mjs";

const exit37 = "mov $37,%edi; " + halt;
test("XCHG swaps the two original lanes, preserves flags and has distinct dword self/NOP encodings",async()=>{
  const regs=["rax","rbx","rcx","r8","r9","rsp"];
  const old=regs.map((_,i)=>0x1023456789abcd01n + 0x122222222222223n*BigInt(i));
  // code, width, first GPR, second GPR and lane offsets; width zero denotes NOP.
  const cases=[
    ["90",0],["66 90",0],["48 90",0],["40 90",0],
    ["87 c0",32,0,0],["45 87 c9",32,4,4],["48 87 c0",64,0,0],
    ["93",32,0,1],["48 93",64,0,1],["66 93",16,0,1],
    ["41 90",32,0,3],["49 91",64,0,4],
    ["87 c3",32,0,1],["66 87 d9",16,1,2],["4d 87 c8",64,3,4],
    ["86 e0",8,0,0,8,0],["86 e3",8,0,1,8,0],["86 fc",8,1,0,8,8],
    ["40 86 e3",8,5,1],["45 86 c1",8,3,4],["86 e4",8,0,0,8,8],
  ];
  const lines=["mov %rsp,%r15"],expected=[];
  for (const [i,[code,width,a,b,sa=0,sb=0]] of cases.entries()) {
    const want=old.slice(), base=i*8*(regs.length+1);
    if (width) {
      const mask=(1n<<BigInt(width))-1n, left=old[a]>>BigInt(sa)&mask, right=old[b]>>BigInt(sb)&mask;
      const put=(r,shift,v)=>{want[r]=width===32 ? v : (want[r]&~(mask<<BigInt(shift)))|(v<<BigInt(shift));};
      put(a,sa,right); put(b,sb,left);
    }
    const f=i%2 ? 0x495n : 0x894n; want.push(f);expected.push(want);
    lines.push(i%2 ? "mov $0,%r13d; cmp $1,%r13d; std" : "mov $0x7fffffff,%r13d; add $1,%r13d; cld");
    regs.forEach((r,j)=>lines.push(`movabs $0x${old[j].toString(16)},%${r}`));
    lines.push(".byte "+code.split(" ").map(h=>"0x"+h).join(","));
    regs.forEach((r,j)=>lines.push(`mov %${r},state+${base+8*j}(%rip)`));
    lines.push(`mov %r15,%rsp; mov $1,%edi; mov $0,%edx; mov $1,%eax; syscall
      and $0xcd5,%r11d; mov %r11,state+${base+8*regs.length}(%rip)`);
  }
  const size=cases.length*(regs.length+1)*8;
  lines.push(`cld; mov $1,%edi; lea state(%rip),%rsi; mov $${size},%edx; mov $1,%eax; syscall; ${exit37}`);
  const a=await compare(assemble(guest(lines.join("\n"),`.bss\nstate: .skip ${size}`)));assert.equal(a.status,37);
  const bytes=Buffer.concat(a.output[0]);
  for(const [i,row] of expected.entries()) assert.deepEqual(
    row.map((_,j)=>bytes.readBigUInt64LE(8*(i*row.length+j))),row,cases[i][0]);
});

test("register JMP follows the exchanged full-width value, never the pre-swap value",async()=>{
  for (const [prep,swap,dst,want] of [
    ["lea left(%rip),%r8; lea right(%rip),%r9","xchg %r8,%r9","%r8",73],
    ["lea left(%rip),%rax; lea right(%rip),%r8","xchg %eax,%r8d","%r8",37],
    ["lea left(%rip),%r8","xchg %ah,%al","%r8",37],
    ["lea left(%rip),%rax",".byte 0x87,0xc0","%rax",37],
  ]) {
    const f=assemble(guest(`${prep}; ${swap}; jmp *${dst}; ud2
      left: mov $37,%edi; ${halt}; ud2
      right: mov $73,%edi; ${halt}`)); assert.equal((await compare(f)).status,want);
  }
});

test("the implicitly atomic memory form is out of profile, not two ordinary moves",async()=>{
  const layout=`ENTRY(_start) PHDRS { code PT_LOAD FLAGS(5); data PT_LOAD FLAGS(6); }
    SECTIONS { . = 0x401000; .text : { *(.text) } :code . = 0x403000; .data : { *(.data) } :data }`;
  for(const lock of ["","lock "]) {
    const f=assemble(guest(`mov $73,%r8d; ${lock}xchgq %r8,word(%rip); mov %r8d,%edi; ${halt}`,
      ".data\n.quad 0xabcdef\nword: .quad 37,0x2468"),layout);
    const native=spawnSync(f.file,[],{timeout:1000});assert.ifError(native.error);assert.equal(native.status,37);
    const {instance:{exports:e}}=await WebAssembly.instantiate(
      observeGlobals(translate(f.elf).bytes,[["r8",8]]),{io:{write(){assert.fail("unexpected I/O");}}});
    const cells=new DataView(e.memory.buffer,0x2000,24), expected=[0xabcdefn,37n,0x2468n];
    const words=()=>[0,8,16].map(offset=>cells.getBigUint64(offset,true));
    assert.deepEqual(words(),expected);
    assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
    assert.equal(e.r8.value,73n);assert.deepEqual(words(),expected);
  }
});

test("JMP observes dword upper-half clearing and does not resurrect an exchanged AH/AL pointer",async()=>{
  const layout=`ENTRY(_start) PHDRS { code PT_LOAD FLAGS(5); }
    SECTIONS { . = 0x400100; .text : { *(.text) } :code
      . = 0x401731; .first : { *(.first) } :code . = 0x403117; .other : { *(.other) } :code }`;
  const paths=`.section .first,"ax"; first: ${exit37}
    .section .other,"ax"; other: mov $73,%edi; ${halt}`;
  for (const body of [
    "movabs $first+0x100000000,%rax; .byte 0x87,0xc0; jmp *%rax",
    "movabs $first+0x100000000,%rax; lea other(%rip),%r8; xchg %eax,%r8d; jmp *%r8",
  ]) assert.equal((await compare(assemble(guest(body,paths),layout))).status,37);
  const f=assemble(guest("lea first(%rip),%rax; xchg %al,%ah; jmp *%rax",paths),layout);
  const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.status,73);
  const {instance:{exports:e}}=await WebAssembly.instantiate(translate(f.elf).bytes,{io:{write(){assert.fail("unexpected I/O");}}});
  assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError); // unknown partial alias, never first/37
});
