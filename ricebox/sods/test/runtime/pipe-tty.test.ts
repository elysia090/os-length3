import assert from "node:assert/strict";
import test from "node:test";
import {assemble,guest,halt,translate} from "./native-oracle.ts";
import {native,pipes} from "./native-pipes.ts";
import {run} from "../../src/sdk/index.ts";

const good="mov $37,%edi; "+halt;
const emit="mov $1,%edi; lea log(%rip),%rsi; mov $1,%eax; syscall";
test("TIOCGWINSZ sees the stream after fd lookup; neither a bad pointer nor closed/duplicated fd invents a tty",async()=>{
  let log=0;const body: string[]=[],want: bigint[]=[];
  const check=(fd: number|string,cmd: number|string,ptr: string,code: number)=>{
    body.push(`movabs $${fd},%rdi; movabs $${cmd},%rsi; ${ptr}; movabs $0x100000010,%rax; syscall; mov %rax,log+${log}(%rip)`);
    log+=8;want.push(BigInt(code));
  };
  for(const cmd of [0x5413,0x540f]) for(const [fd,p] of [[0,"xor %edx,%edx"],[1,"lea area+1(%rip),%rdx"],[2,"movabs $0x1000000000000000,%rdx"]] as const)check(fd,cmd,p,-25);
  check("0x100000001","0x100005413","lea area(%rip),%rdx",-25);check(19,0x5413,"xor %edx,%edx",-9);
  body.push("mov $2,%edi; mov $25,%esi; mov $33,%eax; syscall");check(25,0x5413,"lea area(%rip),%rdx",-25);
  body.push("mov $25,%edi; mov $3,%eax; syscall");check(25,0x5413,"lea area(%rip),%rdx",-9);
  body.push(`mov $${log+10},%edx; ${emit}; ${good}`);
  const f=assemble(guest(body.join("\n"),'.data\nlog:.space '+log+'\narea:.fill 10,1,0xa5'));
  const {out,calls}=await pipes(f);assert.equal(calls.length,1);assert.deepEqual(out[1],Buffer.alloc(0));
  assert.deepEqual(want.map((_,i)=>out[0].readBigInt64LE(8*i)),want);assert.deepEqual(out[0].subarray(log),Buffer.alloc(10,0xa5));
});

test("other valid pipe commands are not faked: FIONREAD is a separate unsupported operation",async()=>{
  for(const [fd,sel] of [[0,1],[0,0],[49,1]]) {
    const f=assemble(guest(`mov $${sel},%r12d; test %r12d,%r12d; je done; mov $${fd},%edi; mov $0x541b,%esi; lea area(%rip),%rdx
      mov $16,%eax; syscall; cmp $${fd===49?-9:0},%rax; jne bad; done: ${good}; bad: mov $99,%edi; ${halt}`,'.data\narea:.long 0x12345678'));
    assert.equal(native(f).status,37);const i=translate(f.elf);
    if(sel&&fd===0)await assert.rejects(run(i,()=>assert.fail()),WebAssembly.RuntimeError);
    else assert.equal(await run(i,()=>assert.fail()),37);
  }
});

test("a valid pipe command with the same low 16 bits is not the supported query",async()=>{
  const f=assemble(guest(`mov $1,%edi; mov $0x80005413,%esi; xor %edx,%edx; mov $16,%eax; syscall; ${good}`));
  await assert.rejects(run(translate(f.elf),()=>assert.fail()),WebAssembly.RuntimeError);
});
