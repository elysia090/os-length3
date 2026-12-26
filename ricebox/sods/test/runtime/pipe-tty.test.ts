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

test("FIONREAD needs an input provider on stdin: a pending count is not invented",async()=>{
  for(const [fd,sel] of [[0,1],[0,0],[49,1]]) {
    const f=assemble(guest(`mov $${sel},%r12d; test %r12d,%r12d; je done; mov $${fd},%edi; mov $0x541b,%esi; lea area(%rip),%rdx
      mov $16,%eax; syscall; cmp $${fd===49?-9:0},%rax; jne bad; done: ${good}; bad: mov $99,%edi; ${halt}`,'.data\narea:.long 0x12345678'));
    assert.equal(native(f).status,37);const i=translate(f.elf);
    if(sel&&fd===0)await assert.rejects(run(i,()=>assert.fail()),WebAssembly.RuntimeError);
    else assert.equal(await run(i,()=>assert.fail()),37);
  }
});

const checked=(steps: readonly (readonly [number,string,string,string,string,number])[])=>steps.map(([n,a,b,c,d,want])=>
  `mov ${a},%rdi; mov ${b},%rsi; ${c}; ${d}; mov $${n},%eax; syscall; cmp $${want},%rax; jne bad`).join("\n");
const area="lea area(%rip),%rdx",none="nop",fault="mov $0x10000000,%edx";
const cell=(n: number)=>`cmpl $${n},area(%rip); jne bad`;
test("a command of another driver is ENOTTY, and pipes answer the commands every descriptor has",async()=>{
  const io=(fd: number,cmd: number,p: string,want: number)=>checked([[16,"$"+fd,"$"+cmd,p,none,want]]);
  const control=(fd: number,cmd: number,p: string,want: number)=>checked([[72,"$"+fd,"$"+cmd,p,none,want]]);
  const body=[
    ...[0x80005413,0x5401,0x5402,0x540e,0x5414,0x5429,0x8901,0x4b33].flatMap(cmd=>[0,1,2].map(fd=>io(fd,cmd,fault,-25))),
    io(19,0x5401,fault,-9),io(19,0x541b,fault,-9),
    // Nothing is left in the pipe before the first write.
    io(1,0x541b,area,0),cell(0),io(1,0x541b,fault,-14),
    // F_GETFL, F_SETFL and FIONBIO share one status with every duplicate.
    checked([[33,"$1","$30",none,none,30]]),control(1,3,none,1),
    control(1,4,"mov $0x800,%edx",0),control(30,3,none,0x801),control(2,3,none,1),
    // The access mode and creation flags in the argument are ignored.
    control(30,4,"mov $0x4c2,%edx",0),control(1,3,none,0x401),
    io(1,0x5421,"lea one(%rip),%rdx",0),control(30,3,none,0xc01),
    io(30,0x5421,"lea zero(%rip),%rdx",0),control(1,3,none,0x401),io(1,0x5421,fault,-14),
    control(1,4,"xor %edx,%edx",0),control(1,3,none,1),control(19,4,none,-9),
    // FIOCLEX and FIONCLEX act on one descriptor only.
    io(1,0x5451,fault,0),control(1,1,none,1),control(30,1,none,0),io(1,0x5450,fault,0),control(1,1,none,0),
    control(1,1032,none,65536),control(19,1032,none,-9),
  ].join("\n");
  const f=assemble(guest(`${body}\n${good}; bad: mov $99,%edi; ${halt}`,".data\narea:.long 0x12345678,0\none:.long 1\nzero:.long 0"));
  assert.equal(native(f).status,37);assert.equal(await run(translate(f.elf),()=>assert.fail()),37);
});

test("commands whose effect is not provided still stop",async()=>{
  for(const step of [`mov $16,%eax; mov $0x5452,%esi`,`mov $16,%eax; mov $0x5760,%esi`,
    `mov $72,%eax; mov $4,%esi; mov $0x2000,%edx`,`mov $72,%eax; mov $4,%esi; mov $0x4000,%edx`,`mov $72,%eax; mov $1031,%esi`]){
    const f=assemble(guest(`mov $1,%edi; ${step}; syscall; ${good}`));
    await assert.rejects(run(translate(f.elf),()=>assert.fail()),WebAssembly.RuntimeError);
  }
});

test("a socket is refused as by a kernel without protocol families; bad arguments match Linux",async t=>{
  const socket=(family: number,type: number,want: number)=>checked([[41,"$"+family,"$"+type,"xor %edx,%edx",none,want]]);
  const wrong=(familyError: number)=>[socket(1,0x100001,-22),socket(1,11,-22),
    socket(46,1,familyError),socket(-1,1,familyError),socket(99,15,familyError)].join("\n");
  const f=(body: string)=>assemble(guest(`${body}\n${good}; bad: mov $99,%edi; ${halt}`));
  const same=f(wrong(-97));
  const status=native(same).status;
  if(status===99) {
    // A host filter can reject unknown families with EPERM before the
    // kernel checks the type. Both AF_UNIX errors must still be EINVAL.
    assert.equal(native(f(wrong(-1))).status,37);
    t.diagnostic("host denies unknown socket families with EPERM");
  } else assert.equal(status,37);
  assert.equal(await run(translate(same.elf),()=>assert.fail()),37);
  const absent=f([1,2,10,16].map(family=>socket(family,0x80801,-97)).join("\n"));
  assert.equal(await run(translate(absent.elf),()=>assert.fail()),37);
});
