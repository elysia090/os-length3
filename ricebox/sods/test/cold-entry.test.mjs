import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { assemble, guest, halt, translate } from "./native-oracle.mjs";
import { run } from "../src/index.mjs";
const out = (fd,bytes) => { assert.equal(fd,1);return bytes.length; };
const noIO = ()=>assert.fail("unexpected I/O");

test("cold CALL returns through the same CPU, and an image owns its bytes",async()=>{
  const f=assemble(guest(`mov %rsp,%r12; mov $7,%r13d; mov $9,%ebx; lea work(%rip),%r8
    loop: call *%r8; dec %ebx; jne loop; cmp %rsp,%r12; jne bad
    mov answer(%rip),%edi; add %r13d,%edi; ${halt}
    bad: mov $99,%edi; ${halt}; ud2
    work: add $2,%r13d; addl $3,answer(%rip); ret`,'.data\nanswer: .long 1'));
  const native=spawnSync(f.file,[],{timeout:1000}); assert.ifError(native.error);assert.equal(native.status,53);
  const image=translate(f.elf);
  const raw=image.bytes;
  // The owned image cannot be changed by its original input or raw output.
  f.elf.fill(0); raw.fill(0);
  assert.equal(await run(image,noIO),53);
  assert.equal(await run(image,noIO),53); // fresh RAM and registers
});

test("concurrent processes of one image keep their own XMM registers",async()=>{
  const f=assemble(guest(`mov 8(%rsp),%rax; movzbl (%rax),%eax; movq %rax,%xmm1
    mov ptrs(%rip),%r13; mov ptrs+8(%rip),%r14; mov ptrs+16(%rip),%r15; lea out(%rip),%r12
    call *%r13; call *%r14; call *%r15; call *%r13; call *%r14; call *%r15
    mov $1,%eax; mov $1,%edi; lea out(%rip),%rsi; mov $48,%edx; syscall
    mov $37,%edi; ${halt}; ud2
    first:  movq %xmm14,(%r12); movaps %xmm1,%xmm14; add $8,%r12; ret
    second: movq %xmm15,(%r12); movaps %xmm1,%xmm15; add $8,%r12; ret
    integer: inc %eax; mov %rax,(%r12); add $8,%r12; ret`,
    '.data\nptrs: .quad first,second,integer\nout: .zero 48'));
  const image=translate(f.elf);
  const launch=async tag=>{
    const native=spawnSync(f.file,[],{argv0:tag,timeout:1000});
    assert.ifError(native.error);assert.equal(native.status,37);
    const output=[];
    const status=await run(image,(fd,b)=>{assert.equal(fd,1);output.push(Buffer.from(b));return b.length;},{argv:[tag]});
    assert.equal(status,native.status);assert.deepEqual(Buffer.concat(output),native.stdout);
    const n=BigInt(tag.charCodeAt(0));
    assert.deepEqual([0,8,16,24,32,40].map(i=>native.stdout.readBigUInt64LE(i)),[0n,0n,n+1n,n,n,n+2n]);
  };
  await Promise.all([launch("A"),launch("z")]); await launch("3");
});

test("cold branches, nested CALL/RET, and dynamic XMM lanes share process state only",async()=>{
  const f=assemble(guest(`mov 8(%rsp),%r8; movzbl (%r8),%r15d; lea body(%rip),%rbp; call *%rbp
    mov %r15d,%edi; ${halt}; ud2
    body: movq %r15,%xmm13; call twice; cmp $9,%r15d; je bad; jmp finish
    twice: movq %xmm13,%r15; add $12,%r15d; ret
    bad: mov $97,%r15d; ret
    finish: add $19,%r15d; ret`));
  const inputs=["A","q"], codes=inputs.map(v=>{
    const n=spawnSync(f.file,[],{argv0:v,timeout:1000});assert.ifError(n.error);return n.status;
  });
  assert.deepEqual(codes,[96,144]);
  const image=translate(f.elf);
  assert.deepEqual(await Promise.all(inputs.map(v=>run(image,noIO,{argv:[v]}))),codes);
  assert.equal(await run(image,noIO,{argv:["A"]}),96);
});

test("a newly selected real guest entry may write and exit, while a selected illegal opcode still traps",async()=>{
  const good=assemble(guest(`lea loc(%rip),%r8; call *%r8; ud2
    loc: mov $1,%eax; mov $1,%edi; lea message(%rip),%rsi; mov $1,%edx; syscall
    mov $37,%edi; ${halt}`,'.section .rodata\nmessage: .byte 81'));
  const result=spawnSync(good.file,[],{timeout:1000});assert.ifError(result.error); assert.equal(result.status,37);
  const chunks=[]; assert.equal(await run(translate(good.elf),(fd,b)=>{chunks.push(Buffer.from(b));return out(fd,b)}),37);
  assert.deepEqual(Buffer.concat(chunks),result.stdout);
  const bad=translate(assemble(guest('lea loc(%rip),%r8; call *%r8; ud2; loc: ud2')).elf);
  await assert.rejects(run(bad,noIO),WebAssembly.RuntimeError);
});

test("the same numerical indirect PC in two images never shares code",async()=>{
  const s=status=>guest(`lea work(%rip),%rbp; call *%rbp; ${halt}; ud2
    work: mov $${status},%edi; ret`);
  const a=assemble(s(37)), b=assemble(s(73)), ia=translate(a.elf), ib=translate(b.elf);
  for (const [f,code] of [[a,37],[b,73]]) {
    const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.status,code);
  }
  assert.deepEqual(await Promise.all([run(ia,noIO),run(ib,noIO)]),[37,73]);
});

test("one immutable PIE with two accepted biases has two independent code sessions",async()=>{
  const f=assemble(guest(`lea loc(%rip),%rbp; call *%rbp; ${halt}; ud2
    loc: mov $37,%edi; ret`),undefined,["-pie","--no-dynamic-linker"]);
  const a=translate(f.elf,{loadBias:0x20000000n}), b=translate(f.elf,{loadBias:0x100000000n});
  assert.deepEqual(await Promise.all([run(a,noIO),run(b,noIO)]),[37,37]);
});

test("a concurrently mutable ELF buffer cannot form an immutable image",()=>{
  if (typeof SharedArrayBuffer === "undefined") return;
  assert.throws(()=>translate(new Uint8Array(new SharedArrayBuffer(64))),TypeError);
});

for (const initialHead of [false,true]) test(
  `a RET may reach a CALL continuation that ${initialHead ? "a branch also reaches" : "only that CALL reaches"}`, async()=>{
  // The never-selected edge changes only the initial graph, not x86 execution.
  const extraEdge=initialHead ? "cmp %rsp,%rsp; jne continuation;" : "";
  const f=assemble(guest(`${extraEdge} mov 8(%rsp),%r9; movzbl (%r9),%eax; cmp $65,%eax; jne other
    lea caller(%rip),%r8; jmp ready
    other: lea other_path(%rip),%r8
    ready: call *%r8; ${halt}; ud2
    caller: call leaf
    continuation: mov $37,%edi; ret
    leaf: ret
    other_path: lea continuation(%rip),%r9; push %r9; ret`));
  for (const tag of ["A","B"]) {
    const n=spawnSync(f.file,[],{argv0:tag,timeout:1000});assert.ifError(n.error);assert.equal(n.status,37);
  }
  for (const order of ["AB","BA","parallel"]) {
    const image=translate(f.elf);
    const launch=async tag=>assert.equal(await run(image,noIO,{argv:[tag]}),37);
    if(order==="parallel") await Promise.all(["A","B"].map(launch));
    else for(const tag of order) await launch(tag);
  }
});
