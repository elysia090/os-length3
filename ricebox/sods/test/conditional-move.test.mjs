import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { assemble, compare, guest, halt, startWitness, translate } from "./native-oracle.mjs";
import { observeGlobals } from "./observe-globals.mjs";

const exit37="mov $37,%edi; "+halt;
const names=["o","no","b","ae","e","ne","be","a","s","ns","p","np","l","ge","le","g"];
const lhs=0xd3c12a4b789abcden, rhs=0xfd7700558fe01234n;

// Model CMP independently from condition encodings and from the emitter.
function cmp(a,b) {
  const r=(a-b)>>>0, c=a<b, z=r===0, s=!!(r>>>31), o=!!(((a^b)&(a^r))>>>31);
  const p=(r&255).toString(2).split("1").length%2===1, af=!!((a^b^r)&16);
  return {pairs:[o,c,z,c||z,s,p,s!==o,z||s!==o],
    flags:BigInt(+c+4*p+16*af+64*z+128*s+2048*o)};
}
for(const [bits,dst,src] of [[16,"%r12w","%r9w"],[32,"%r12d","%r9d"],[64,"%r12","%r9"]])
  test(`all 16 CMOV conditions select at ${bits} bits without changing flags`,async()=>{
    const rows=[], lines=[], mask=(1n<<BigInt(bits))-1n;
    const seen=names.map(()=>new Set());
    for(const [a,b] of [[0,0],[0,1],[1,0],[8,2],[0x80000000,1],[0x7fffffff,0xffffffff]])
      for(const [i,name] of names.entries()) {
        const {pairs,flags}=cmp(a,b), take=pairs[i>>1]!==!!(i&1), df=rows.length%2;
        seen[i].add(take);
        const at=rows.length*24;
        rows.push([((take?rhs:lhs)&mask)|(bits===16?lhs&~mask:0n),flags+(df?1024n:0n),rhs]);
        lines.push(`mov $${a},%r13d; mov $${b},%r14d; cmp %r14d,%r13d; ${df?"std":"cld"}
          movabs $0x${lhs.toString(16)},%r12; movabs $0x${rhs.toString(16)},%r9
          cmov${name} ${src},${dst}; mov %r12,answers+${at}(%rip); mov %r9,answers+${at+16}(%rip)
          mov $1,%edi; mov $0,%edx; mov $1,%eax; syscall; and $0xcd5,%r11d; mov %r11,answers+${at+8}(%rip)`);
      }
    assert.ok(seen.every(s=>s.size===2));
    const size=rows.length*24;
    lines.push(`cld; mov $1,%edi; lea answers(%rip),%rsi; mov $${size},%edx; mov $1,%eax; syscall; ${exit37}`);
    const result=await compare(assemble(guest(lines.join("\n"),`.bss\nanswers: .skip ${size}`)));
    assert.equal(result.status,37);
    const out=Buffer.concat(result.output[0]);
    for(const [i,[value,flags,source]] of rows.entries()) assert.deepEqual(
      [out.readBigUInt64LE(i*24),out.readBigUInt64LE(i*24+8),out.readBigUInt64LE(i*24+16)],[value,flags,source],"case "+i);
  });

const layout=(pos,perm)=>`ENTRY(_start) PHDRS { text PT_LOAD FLAGS(5); data PT_LOAD FLAGS(${perm}); }
  SECTIONS { . = 0x401000; .text : { *(.text) } :text . = ${pos}; .data : { *(.data) } :data }`;
test("read a memory source even on false, before committing a dword clear or other destination write",async()=>{
  for(const [bytes,dst] of [[2,"%r12w"],[4,"%r12d"],[8,"%r12"]]) for(const equal of [false,true]) {
    for(const complete of [false,true]) {
      const va=0x404000-bytes+(complete?0:1), size=0x404000-va;
      const f=assemble(guest(`lea cell-3(%rip),%r8; mov $2,%r9d; movabs $0x${lhs.toString(16)},%r12
        mov $1,%r13d; cmp $${equal?1:0},%r13d; std; cmove -1(%r8,%r9,2),${dst}
        mov %r12,%r14; cld; ${exit37}`,`.data\ncell: .fill ${size},1,0xaa`),layout(va,4));
      const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);
      const {instance:{exports:e}}=await WebAssembly.instantiate(
        observeGlobals(translate(f.elf).bytes,[["dst",12],["after",14],["flags",16]]),{io:{write(){assert.fail("unexpected I/O");}}});
      if(complete) {
        assert.equal(n.status,37);assert.equal(startWitness(e,1,0,1),37);
        const mask=(1n<<BigInt(bytes*8))-1n;
        const want=((equal?0xaaaaaaaaaaaaaaaan:lhs)&mask)|(bytes===2?lhs&~mask:0n);
        assert.equal(BigInt.asUintN(64,e.after.value),want);
      } else {
        assert.equal(n.signal,"SIGSEGV");assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
        assert.deepEqual([BigInt.asUintN(64,e.dst.value),e.after.value,e.flags.value&0xcd5n],
          [lhs,0n,equal?0x444n:0x400n]);
      }
    }
  }
});

test("an unrelated destination preserves a fixed indirect edge; a runtime-selected destination never reuses the old target",async()=>{
  for(const target of ["%r10","%r12"]) {
    const f=assemble(guest(`lea first(%rip),%r10; lea second(%rip),%r11; cmp %eax,%eax
      cmove %r11,${target}; jmp *%r10; first: ${exit37}; ud2; second: mov $73,%edi; ${halt}`));
    if(target==="%r12") assert.equal((await compare(f)).status,37);
    else {
      const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.status,73);
      const {instance:{exports:e}}=await WebAssembly.instantiate(translate(f.elf).bytes,{io:{write(){assert.fail("unexpected I/O");}}});
      assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
    }
  }
});

test("a dword self-CMOV clears a dirty upper half even on false; its low-address jump remains provable",async()=>{
  const ld=`ENTRY(_start) PHDRS { text PT_LOAD FLAGS(5); }
    SECTIONS { . = 0x401000; .text : { *(.text) } :text . = 0x401800; .target : { *(.target) } :text }`;
  for(const eq of [false,true]) {
    const f=assemble(guest(`movabs $0x100401800,%r10; mov $1,%eax; cmp $${eq?1:0},%eax
      cmove %r10d,%r10d; jmp *%r10`,`.section .target,"ax"; ${exit37}`),ld);
    assert.equal((await compare(f)).status,37);
  }
});

test("source FS/SIB may use the old destination and a read-only mapping",async()=>{
  const f=assemble(guest(`lea cell(%rip),%rsi; mov $158,%eax; mov $0x1002,%edi; syscall
    mov $1,%r9d; mov $2,%r12d; cmp %eax,%eax; cmove %fs:-6(%r12,%r9,4),%r12
    mov %r12,%rdi; ${halt}`,'.data\ncell: .quad 37'),layout(0x403ff8,4));
  assert.equal((await compare(f)).status,37);
});

test("LOCK CMOV reg or memory faults only on the reached edge, before its destination or the following marker",async()=>{
  for(const memory of [false,true]) for(const take of [false,true]) for(const valid of take?[false,true]:[false]) {
    const src=memory?"(%r8)":"%ecx";
    const f=assemble(guest(`lea cell(%rip),%r8; mov $109,%ecx; mov $61,%ebx; mov $${Number(take)},%eax
      test %eax,%eax; je done; .byte ${valid?"0x90":"0xf0"}; cmovne ${src},%ebx; mov $91,%r14d
      done: mov %ebx,%edi; ${halt}`,'.data\ncell: .long 111'));
    const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);
    const {instance:{exports:e}}=await WebAssembly.instantiate(
      observeGlobals(translate(f.elf).bytes,[["dst",3],["after",14]]),{io:{write(){assert.fail("unexpected I/O");}}});
    if(take&&!valid) {
      assert.equal(n.signal,"SIGILL");assert.throws(()=>startWitness(e,1,0,1),WebAssembly.RuntimeError);
      assert.deepEqual([e.dst.value,e.after.value],[61n,0n]);
    } else {
      const want=take?(memory?111:109):61;
      assert.equal(n.status,want);assert.equal(startWitness(e,1,0,1),want);
      assert.equal(e.after.value,take?91n:0n);
    }
  }
});
