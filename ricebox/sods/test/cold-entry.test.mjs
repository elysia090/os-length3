import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { assemble, guest, halt, translate } from "./native-oracle.mjs";
import { run } from "../src/index.mjs";
const out = (fd,bytes) => { assert.equal(fd,1);return bytes.length; };
const noIO = ()=>assert.fail("unexpected I/O");

test("cold CALL returns through the same CPU, then repeated calls stay in Wasm",async()=>{
  const f=assemble(guest(`mov %rsp,%r12; mov $7,%r13d; mov $9,%ebx; lea work(%rip),%r8
    loop: call *%r8; dec %ebx; jne loop; cmp %rsp,%r12; jne bad
    mov answer(%rip),%edi; add %r13d,%edi; ${halt}
    bad: mov $99,%edi; ${halt}; ud2
    work: add $2,%r13d; addl $3,answer(%rip); ret`,'.data\nanswer: .long 1'));
  const native=spawnSync(f.file,[],{timeout:1000}); assert.ifError(native.error);assert.equal(native.status,53);
  const image=translate(f.elf);
  assert.deepEqual(image.work,{requests:0,units:0,decoded:0,emitted:0,compiled:0,links:0});
  const raw=image.bytes, ordinary=await WebAssembly.compile(raw);
  // The owned image cannot be changed by its original input or raw output.
  f.elf.fill(0); raw.fill(0);
  await assert.rejects(run(ordinary,noIO),e=>e instanceof RangeError && typeof e.guestPC==="bigint");
  assert.equal(await run(image,noIO),53);
  assert.deepEqual(image.work,{requests:1,units:1,decoded:3,emitted:3,compiled:1,links:1});
  assert.equal(await run(image,noIO),53); // fresh RAM and registers; same compiled code
  assert.deepEqual(image.work,{requests:2,units:1,decoded:3,emitted:3,compiled:1,links:2});
});

test("cold fragments discover their lane imports once and bind them to each fresh process",async t=>{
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
  const imports=t.mock.method(WebAssembly.Module,"imports"), instances=t.mock.method(WebAssembly,"instantiate");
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

  const links=instances.mock.calls.map(c=>c.arguments).filter(([,i])=>i.lanes);
  const modules=new Set(links.map(([m])=>m)), processes=new Map(links.map(([,i])=>[i.cpu,i.lanes]));
  assert.equal(modules.size,3);assert.equal(processes.size,3);assert.equal(image.work.compiled,3);assert.equal(image.work.links,9);
  assert.equal(new Set([...processes.keys()].map(cpu=>cpu.bindings)).size,3);
  assert.equal(new Set(processes.values()).size,3);
  for(const [cpu,lanes] of processes) {
    assert.equal(lanes.x2,cpu.x2);assert.equal(lanes.x3,cpu.x3); // root XMM1
    assert.equal(cpu.x28,undefined);assert.equal(cpu.x30,undefined); // cold-only XMM14/15
  }
  for(const name of ["x2","x3","x28","x29","x30","x31"])
    assert.equal(new Set([...processes.values()].map(lanes=>lanes[name])).size,3);
  let withoutLanes=0;
  for(const m of modules) {
    assert.equal(links.filter(([module])=>module===m).length,3);
    const scans=imports.mock.calls.filter(c=>c.arguments[0]===m);
    assert.equal(scans.length,1,"one import inspection even for an empty lane plan");
    if(!scans[0].result.some(i=>i.module==="lanes")) ++withoutLanes;
  }
  assert.equal(withoutLanes,1);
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
  // Owner-specific links are observable, but the same code may satisfy more
  // than one request and need not be emitted once per request.
  assert.equal(image.work.requests,4);
  assert.equal(image.work.links,4);
  assert.ok(image.work.units>0 && image.work.units<=image.work.requests);
  const work=image.work;
  assert.equal(await run(image,noIO,{argv:["A"]}),96);
  assert.equal(image.work.decoded,work.decoded);assert.equal(image.work.emitted,work.emitted);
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
  assert.equal(bad.work.units,1);
});

test("the same numerical indirect PC in two images never shares code",async()=>{
  const s=status=>guest(`lea work(%rip),%rbp; call *%rbp; ${halt}; ud2
    work: mov $${status},%edi; ret`);
  const a=assemble(s(37)), b=assemble(s(73)), ia=translate(a.elf), ib=translate(b.elf);
  let pa,pb;
  const needPC=(f,set)=>assert.rejects(run(f.bytes,noIO),e=>{set(e.guestPC);return e instanceof RangeError;});
  await needPC(ia,x=>pa=x);await needPC(ib,x=>pb=x);assert.equal(pa,pb);
  for (const [f,code] of [[a,37],[b,73]]) {
    const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.status,code);
  }
  assert.deepEqual(await Promise.all([run(ia,noIO),run(ib,noIO)]),[37,73]);
  for(const image of [ia,ib]) assert.deepEqual(image.work,
    {requests:1,units:1,decoded:2,emitted:2,compiled:1,links:1});
});

test("one immutable PIE with two accepted biases has two independent code sessions",async()=>{
  const f=assemble(guest(`lea loc(%rip),%rbp; call *%rbp; ${halt}; ud2
    loc: mov $37,%edi; ret`),undefined,["-pie","--no-dynamic-linker"]);
  const a=translate(f.elf,{loadBias:0x20000000n}), b=translate(f.elf,{loadBias:0x100000000n});
  const where=async image=>{
    let pc; await assert.rejects(run(image.bytes,noIO),e=>{pc=e.guestPC;return e instanceof RangeError;});return pc;
  };
  assert.equal((await where(b))-(await where(a)),0xe0000000n);
  assert.deepEqual(await Promise.all([run(a,noIO),run(b,noIO)]),[37,37]);
  assert.equal(a.work.compiled,1);assert.equal(b.work.compiled,1);
});

test("entering a previously decoded straight-line interior only emits the new suffix",async()=>{
  const f=assemble(guest(`lea middle(%rip),%rbp; call *%rbp; mov %r9d,%edi; ${halt}
    middle: mov $37,%r9d; ret`));
  const image=translate(f.elf);
  assert.equal(await run(image,noIO),37);
  assert.deepEqual(image.work,{requests:1,units:1,decoded:0,emitted:2,compiled:1,links:1});
});

test("a concurrently mutable ELF buffer cannot form an immutable image",()=>{
  if (typeof SharedArrayBuffer === "undefined") return;
  assert.throws(()=>translate(new Uint8Array(new SharedArrayBuffer(64))),TypeError);
});

for (const initialHead of [false,true]) test(
  `a cold CALL authenticates its ${initialHead ? "existing root head" : "new continuation"} in its own process only`, async()=>{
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
  const attempt=(image,tag)=>run(image,noIO,{argv:[tag]});
  for (const tag of ["A","B"]) {
    const n=spawnSync(f.file,[],{argv0:tag,timeout:1000});assert.ifError(n.error);assert.equal(n.status,37);
  }
  for (const order of ["AB","BA","parallel"]) {
    const image=translate(f.elf);
    const call=()=>attempt(image,"A").then(status=>assert.equal(status,37));
    const outsideProfile=()=>assert.rejects(attempt(image,"B"),WebAssembly.RuntimeError);
    if(order==="parallel") await Promise.all([call(),outsideProfile()]);
    else for(const tag of order) await (tag==="A"?call():outsideProfile());
    await call(); await outsideProfile();
  }
});
