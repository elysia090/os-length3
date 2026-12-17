import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { assemble, compare, guest, halt, startWitness, translate } from "./native-oracle.mjs";
import { observeGlobals } from "./observe-globals.mjs";

const exit37 = "mov $37,%edi; " + halt, dirty = 0x2bf77fef6749876an;
const suffix = {8:"b",16:"w",32:"l",64:"q"};
function shiftOracle(op, bits, raw, x, baseline) {
  const count = raw % (bits === 64 ? 64 : 32);
  if (!count) return [x, baseline, 0x8d5n];
  const c = BigInt(count), sign = 1n << BigInt(bits - 1);
  const y = BigInt.asUintN(bits, op === "shl" ? x << c : op === "shr" ? x >> c : BigInt.asIntN(bits,x) >> c);
  const parity = (Number(y & 255n).toString(2).split("1").length - 1) % 2 === 0;
  let known = 0xc4n, f = (parity ? 4n : 0n) | (y === 0n ? 64n : 0n) | (y & sign ? 128n : 0n);
  if (op === "sar" || count < bits) {
    known |= 1n;
    const last = op === "shl" ? bits - count : Math.min(count,bits) - 1;
    f |= (x >> BigInt(last)) & 1n;
  }
  if (count === 1) {
    known |= 0x800n;
    if ((op === "shl" && ((x ^ y) & sign)) || (op === "shr" && (x & sign))) f |= 0x800n;
  }
  return [y, f, known];
}

for (const countSource of ["constant","cl"]) for (const op of ["shl","shr","sar"])
  test(op+" "+countSource+": register results and architecturally defined flags at every width",async()=>{
  const lanes = [[8,"%ah","%rax",8],[8,"%spl","%rsp",0],[16,"%r9w","%r9",0],
                [32,"%r10d","%r10",0],[64,"%rbx","%rbx",0]];
  const lines = ["mov %rsp,%r15"], expected = [];
  for (const [bits, reg, phys, offset] of lanes) {
    const wordMask=(1n<<BigInt(bits))-1n, place=wordMask<<BigInt(offset), sign=1n<<BigInt(bits-1);
    for(const [i,raw] of [0,1,2,bits-1,bits,bits+1,32,63,64,255].entries()) {
      for (const x of [1n|(sign>>1n), sign|(wordMask>>2n)]) {
        const negative=Boolean(x&sign);
        const baseline=negative ? 0x95n : 0x894n;
        const [y,flags,known]=shiftOracle(op,bits,raw,x,baseline);
        const start=(dirty&~place)|(x<<BigInt(offset));
        const end=bits===32 ? y : (start&~place)|(y<<BigInt(offset));
        const variable=countSource==="cl", arg=variable?"%cl,":i===1?"":"$"+raw+",";
        const at=16*expected.length; expected.push([end,flags]);
        lines.push(`movabs $0x${start.toString(16)},${phys}
          ${negative?"mov $0,%r13d; cmp $1,%r13d":"mov $0x7fffffff,%r13d; add $1,%r13d"}
          ${variable?`mov $${0xa500|raw},%ecx`:""}
          ${op}${suffix[bits]} ${arg}${reg}; mov ${phys},out+${at}(%rip); mov %r15,%rsp
          mov $1,%edi; mov $0,%edx; mov $1,%eax; syscall
          mov %r11,%r10; and $${known},%r10d; mov %r10,out+${at+8}(%rip)`);
      }
    }
  }
  const size=16*expected.length;
  lines.push(`mov $1,%edi; lea out(%rip),%rsi; mov $${size},%edx; mov $1,%eax; syscall; ${exit37}`);
  const a=await compare(assemble(guest(lines.join("\n"),`.bss\nout: .skip ${size}`)));
  assert.equal(a.status,37); const bytes=Buffer.concat(a.output[0]);
  for(const [n,row] of expected.entries())
    assert.deepEqual([bytes.readBigUInt64LE(16*n),bytes.readBigUInt64LE(16*n+8)],row,op+" case "+n);
});

test("shift RMW checks a whole operand once and changes no neighboring bytes",async()=>{
  const rows=[], lines=[];
  for (const op of ["shl","shr","sar"]) for (const bits of [8,16,32,64]) {
    const at=24*rows.length, mask=(1n<<BigInt(bits))-1n, x=dirty&mask;
    const [result]=shiftOracle(op,bits,3,x,0n);
    rows.push((dirty&~mask)|result);
    // Use a RIP-relative immediate and a dynamic SIB, then a zero count.
    const dst=rows.length%2 ? `cells+${at+8}(%rip)` : "-1(%r13,%r12,2)";
    lines.push(`lea cells+${at+5}(%rip),%r13; mov $2,%r12d
      ${op}${suffix[bits]} $3,${dst}; ${op}${suffix[bits]} $0,${dst}`);
  }
  lines.push(`mov $1,%edi; lea cells(%rip),%rsi; mov $${rows.length*24},%edx; mov $1,%eax; syscall; ${exit37}`);
  const a=await compare(assemble(guest(lines.join("\n"),`.data\ncells:\n.rept ${rows.length}\n.quad 0xffff,0x${dirty.toString(16)},0xeeee\n.endr`)));
  const output=Buffer.concat(a.output[0]);
  for(const [i,value] of rows.entries())
    assert.deepEqual([0,8,16].map(k=>output.readBigUInt64LE(i*24+k)),[0xffffn,value,0xeeeen]);
});

for (const variable of [false,true]) test((variable?"CL":"immediate")+": a faulting memory shift changes neither flags nor bytes, including count zero",async()=>{
  for(const [op,raw,flags,va,size] of [["shl",64,4,0x403ff8,8],["shr",0,6,0x403ffc,4],
                                      ["sar",1,6,0x403ffc,4],["shl",3,4,0x403ff8,8]]) {
    const ld=`ENTRY(_start) PHDRS { text PT_LOAD FLAGS(5); data PT_LOAD FLAGS(${flags}); }
      SECTIONS { . = 0x401000; .text : { *(.text) } :text . = ${va}; .data : { *(.data) } :data }`;
    const f=assemble(guest(`mov $0x7fffffff,%r8d; add $1,%r8d; lea cell(%rip),%r9
      mov $${0xf500|raw},%ecx; ${op}q ${variable?"%cl":"$"+raw},(%r9); mov $37,%r13d; ud2`,`.data\ncell: .fill ${size},1,0xa5`),ld);
    const n=spawnSync(f.file,[],{timeout:1000}); assert.ifError(n.error); assert.equal(n.signal,"SIGSEGV");
    const {instance:{exports:e}}=await WebAssembly.instantiate(
      observeGlobals(translate(f.elf).bytes,[["flags",16],["after",13]]),{io:{write(){assert.fail("unexpected I/O");}}});
    assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
    assert.equal(e.flags.value & 0x8d5n,0x894n); assert.equal(e.after.value,0n);
    assert.deepEqual(Buffer.from(e.memory.buffer,va-0x401000,size),Buffer.alloc(size,0xa5));
  }
});

test("a zero constant shift leaves a full-width JMP definition valid; rotates remain unsupported",async()=>{
  assert.equal((await compare(assemble(guest(`lea done(%rip),%r8; shrq $0,%r8; jmp *%r8; ud2; done: ${exit37}`)))).status,37);
  for(const op of ["rolq %cl,%r8","rolq $1,%r8","rcrq $1,%r8"]) {
    const f=assemble(guest(`mov $7,%r8d; mov $1,%ecx; ${op}; ${exit37}`));
    const host=spawnSync(f.file,[],{timeout:1000}); assert.ifError(host.error); assert.equal(host.status,37);
    const {instance:{exports:e}}=await WebAssembly.instantiate(translate(f.elf).bytes,
      {io:{write(){assert.fail("unexpected I/O");}}});
    assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
  }
});

test("register JMP distinguishes dword zero-extension and the exact changed byte",async()=>{
  const layout=`ENTRY(_start) PHDRS { code PT_LOAD FLAGS(5); }
    SECTIONS { . = 0x401000; .text : { *(.text) } :code
      . = 0x403100; .first : { *(.first) } :code . = 0x406200; .other : { *(.other) } :code }`;
  const targets=`.section .first,"ax"; first: ${exit37}
    .section .other,"ax"; other: mov $73,%edi; ${halt}`;
  for(const [address,op,expected] of [
    ["first+0x100000000","shrl $32,%eax",37], // old RAX unmapped; its low dword is a legal target
    ["first","shlb $1,%ch",37],["first","shlb $32,%ah",37],
    ["first","mov $1,%ecx; shlb %cl,%ch",37],
    ["first","mov $1,%ecx; shlb %cl,%ah",73],
    ["first","shlb $1,%ah",73],               // 0x403100 -> 0x406200, not the old target
  ]) {
    const f=assemble(guest(`movabs $${address},%rax; ${op}; jmp *%rax`,targets),layout);
    if (expected===37) assert.equal((await compare(f)).status,37);
    else {
      const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.status,73);
      const {instance:{exports:e}}=await WebAssembly.instantiate(translate(f.elf).bytes,
        {io:{write(){assert.fail("unexpected I/O");}}});
      assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError); // arithmetic destination is unproved
    }
  }
});

test("the original CL is used even when the destination writes RCX, ECX, CX, CH or CL",async()=>{
  const lanes=[[8,"%cl",0],[8,"%ch",8],[16,"%cx",0],[32,"%ecx",0],[64,"%rcx",0]];
  const lines=[],values=[];
  for (const [bits,lane,offset] of lanes) for(const op of ["shl","shr","sar"]) for(const k of [0,1,8,65,255]) {
    const x=(dirty & ~255n)|BigInt(k), mask=(1n<<BigInt(bits))-1n, place=mask<<BigInt(offset);
    const [result]=shiftOracle(op,bits,k,(x>>BigInt(offset))&mask,0n);
    values.push(bits===32?result:(x&~place)|(result<<BigInt(offset)));
    lines.push(`movabs $0x${x.toString(16)},%rcx; ${op}${suffix[bits]} %cl,${lane}; mov %rcx,out+${8*(values.length-1)}(%rip)`);
  }
  const n=8*values.length;
  lines.push(`mov $1,%edi; lea out(%rip),%rsi; mov $${n},%edx; mov $1,%eax; syscall; ${exit37}`);
  const r=await compare(assemble(guest(lines.join("\n"),`.bss\nout: .skip ${n}`)));
  assert.equal(r.status,37);const data=Buffer.concat(r.output[0]);
  assert.deepEqual(values.map((_,i)=>data.readBigUInt64LE(8*i)),values);
});

test("one FS/SIB CL-count shift uses its pre-write count, exact address and operand width",async()=>{
  const f=assemble(guest(`mov $158,%eax; mov $0x1002,%edi; lea words(%rip),%rsi; syscall
    mov $2,%ecx; mov $1,%r10d; shlw %cl,%fs:1(%rcx,%r10,2)
    mov $64,%ecx; sarw %cl,%fs:5; mov $1,%edi; lea words(%rip),%rsi; mov $12,%edx
    mov $1,%eax; syscall; ${exit37}`,'.data\nwords: .byte 0x91,0x92,0x93,0x94,0x95,0x81,0x40,0x98,0x99,0x9a,0x9b,0x9c'));
  const a=await compare(f);assert.equal(a.status,37);
  assert.deepEqual([...Buffer.concat(a.output[0])],[0x91,0x92,0x93,0x94,0x95,0x04,0x02,0x98,0x99,0x9a,0x9b,0x9c]);
});

test("a CL-count read/modify/write requires declared read as well as write even for zero",async()=>{
  const ld='ENTRY(_start) PHDRS { t PT_LOAD FLAGS(5); d PT_LOAD FLAGS(2); } SECTIONS { . = 0x401000; .text : { *(.text) } :t . = 0x403000; .data : { *(.data) } :d }';
  for (const k of [0,1]) {
    const f=assemble(guest(`lea word(%rip),%r9; mov $${k},%ecx; shlq %cl,(%r9); ${exit37}`,'.data\nword: .quad 0x123456789abc'),ld);
    const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.status,37); // This x86 host reads PF_W.
    const e=(await WebAssembly.instantiate(translate(f.elf).bytes,{io:{write(){assert.fail();}}})).instance.exports;
    assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
    assert.equal(new DataView(e.memory.buffer).getBigUint64(0x2000,true),0x123456789abcn);
  }
});

test("masked-zero variable counts preserve every incoming arithmetic flag and DF",async()=>{
  const seeds=[["mov $0,%ebx; cmp $1,%ebx",0x95n],["mov $0x7fffffff,%ebx; add $1,%ebx",0x894n],
    ["cmp %ebx,%ebx",0x44n]],expected=[],body=[];
  for(const [op,count,word] of [["shll",32,"%edx"],["shrq",64,"%rdx"],["sarw",224,"%dx"]]){
    for(const [init,flags] of seeds)for(const df of [0,1]){
      const at=8*expected.length;expected.push(word==="%edx"?dirty&0xffffffffn:dirty,flags|(df?0x400n:0n));
      body.push(`movabs $0x${dirty.toString(16)},%rdx; mov $${count},%ecx; ${init}; ${df?"std":"cld"}
        ${op} %cl,${word}; mov %rdx,out+${at}(%rip); mov $1,%eax; mov $1,%edi; mov $0,%edx; syscall
        mov %r11,%rbx; and $0xcd5,%ebx; mov %rbx,out+${at+8}(%rip); cld`);
    }
  }
  const len=8*expected.length;
  const f=assemble(guest(body.join("\n")+`\nmov $1,%eax; mov $1,%edi; lea out(%rip),%rsi; mov $${len},%edx; syscall; ${exit37}`,`.bss\nout: .zero ${len}`));
  const r=await compare(f),out=Buffer.concat(r.output[0]);assert.equal(r.status,37);
  assert.deepEqual(expected.map((_,i)=>out.readBigUInt64LE(8*i)),expected);
});

test("the same cold memory shift calls the real R|W address service exactly once at zero and nonzero count",async()=>{
  const f=assemble(guest(`lea word(%rip),%r9; mov $32,%ecx; call *target(%rip)
    mov $1,%ecx; call *target(%rip); movzwl (%r9),%ebx; cmp $0x86,%ebx; jne bad; ${exit37}
    bad: mov $91,%edi; ${halt}; ud2; cold: shlw %cl,(%r9); ret`,'.data\nword: .word 0x43\ntarget: .quad cold'),undefined,['-Tdata=0x500000']);
  const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.status,37);
  const image=translate(f.elf),api=(await WebAssembly.instantiate(image.bytes,{io:{write(){assert.fail();}}})).instance.exports;
  const calls=[],resume=image.connect({...api,address(va,len,perm){
    const offset=api.address(va,len,perm);
    if (va===0x500000n) calls.push([len,perm,new DataView(api.memory.buffer).getUint16(offset,true)]);
    return offset; // RET also reads its distinct, real 8-byte stack slot.
  }});
  let status=startWitness(api,1,0,1);assert.equal(status,-2);status=await resume();
  assert.equal(status,37);assert.deepEqual(calls,[[2n,6,0x43],[2n,6,0x43]]);
  assert.equal(image.work.compiled,1);assert.equal(image.work.links,1);
});
