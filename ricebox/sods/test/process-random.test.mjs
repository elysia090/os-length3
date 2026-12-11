import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { assemble, guest, halt, translate } from "./native-oracle.mjs";
import { run } from "../src/index.mjs";

// Search auxv rather than assuming an order. The original ELF itself reads
// all 16 bytes, changes one byte of its stack, then reads the region again.
// Streams stay in this process. Never print entropy in test diagnostics.
const f=assemble(guest(`mov (%rsp),%r8; lea 16(%rsp,%r8,8),%r8
env: mov (%r8),%rax; add $8,%r8; test %rax,%rax; jne env
    xor %r9d,%r9d
next: mov (%r8),%rcx; mov 8(%r8),%rsi; add $16,%r8
    test %rcx,%rcx; je done; cmp $25,%rcx; jne next
    inc %r9d; cmp %rsp,%rsi; jb bad
    mov $1,%eax; mov $1,%edi; mov $16,%edx; syscall; cmp $16,%rax; jne bad
    movb $0x5a,(%rsi); mov $1,%eax; mov $2,%edi; mov $16,%edx; syscall
    cmp $16,%rax; jne bad; jmp next
done: cmp $1,%r9d; jne bad; mov $37,%edi; ${halt}
bad: mov $99,%edi; ${halt}`));

async function capture(module, options) {
  const streams=[[],[]];
  const status=await run(module,(fd,b)=>{streams[fd-1].push(Buffer.from(b));return b.length;},options);
  assert.equal(status,37);
  return streams.map(s=>Buffer.concat(s));
}
function shape([before,after]) {
  assert.equal(before.length,16); assert.equal(after.length,16);
  assert.ok(after[0]===0x5a); assert.ok(before.subarray(1).equals(after.subarray(1)));
}
test("Linux and the ordinary Wasm launch provide one readable, per-exec 16-byte AT_RANDOM",async()=>{
  const [a,b]=[0,1].map(()=>spawnSync(f.file,[],{timeout:1000}));
  for(const n of [a,b]){assert.ifError(n.error);assert.equal(n.status,37);shape([n.stdout,n.stderr]);}
  assert.ok(!a.stdout.equals(b.stdout)); // independence smoke; not a cryptographic proof
  const t=translate(f.elf); const module=await WebAssembly.compile(t.bytes);
  const first=await capture(module); const second=await capture(module,{argv:["X".repeat(65535)],env:[]});
  shape(first); shape(second); assert.ok(!first[0].equals(second[0]));
  assert.ok(Buffer.from(translate(f.elf).bytes).equals(t.bytes)); // entropy cannot change emitted bytes
});
test("explicit replay is a 16-byte snapshot; guest mutation and a subsequent launch cannot change it",async()=>{
  const module=await WebAssembly.compile(translate(f.elf).bytes);
  const backing=Uint8Array.from({length:18},(_,i)=>(i*17+31)&255);
  const input=backing.subarray(1,17), original=Buffer.from(input);
  const pending=capture(module,{randomBytes:input});
  input.fill(0xfd);
  const first=await pending; shape(first); assert.ok(first[0].equals(original));
  assert.ok(input.every(b=>b===0xfd)); // no Wasm write reached the caller's bytes
  const zero=await capture(module,{randomBytes:new Uint8Array(16)});shape(zero);
  assert.ok(zero[0].every(b=>b===0)); // an explicit zero test vector is valid, never an implicit fallback
});
test("production obtains exactly one real Web Crypto draw per launch and fails closed without it",async()=>{
  const descriptor=Object.getOwnPropertyDescriptor(globalThis,"crypto");
  const real=globalThis.crypto; assert.equal(typeof real.getRandomValues,"function");
  let calls=0, writes=0;
  const set=value=>Object.defineProperty(globalThis,"crypto",{configurable:true,value});
  try {
    set({getRandomValues(dst){++calls;assert.equal(dst.length,16);return real.getRandomValues(dst);}});
    const module=await WebAssembly.compile(translate(f.elf).bytes);
    assert.equal(calls,0);
    shape(await capture(module));shape(await capture(module));assert.equal(calls,2);
    shape(await capture(module,{randomBytes:new Uint8Array(16)}));assert.equal(calls,2);
    for(const wrong of [null,"0123456789abcdef",new Uint8Array(15),new Uint8Array(17)])
      await assert.rejects(run(module,()=>++writes,{randomBytes:wrong}),TypeError);
    assert.equal(calls,2);
    set(undefined);
    const instantiate=WebAssembly.instantiate;
    let instances=0;
    try {
      WebAssembly.instantiate=(...args)=>{++instances;return instantiate(...args);};
      await assert.rejects(run(module,()=>++writes),/secure process entropy unavailable/);
      assert.equal(instances,0);
    } finally {WebAssembly.instantiate=instantiate;}
    assert.equal(writes,0);
    const e=new WebAssembly.Instance(module,{io:{write(){assert.fail("no I/O");}}}).exports;
    assert.throws(()=>e.run(1,0,1),TypeError); // raw launch must supply both i64 words
  } finally {Object.defineProperty(globalThis,"crypto",descriptor);}
});
