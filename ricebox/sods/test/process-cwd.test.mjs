import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import test from "node:test";
import {assemble,guest,halt,startWitness,translate} from "./native-oracle.mjs";
import {meterFunction,observeGlobals} from "./observe-globals.mjs";
import {run} from "../src/index.mjs";

const end="mov $37,%edi; "+halt;
const put=(p,n)=>`mov $1,%edi; mov $1,%eax; lea ${p}(%rip),%rsi; mov $${n},%edx; syscall`;
const atPermission=perm=>`ENTRY(_start) PHDRS { x PT_LOAD FLAGS(5); a PT_LOAD FLAGS(6); b PT_LOAD FLAGS(${perm}); }
  SECTIONS { . = 0x402000; .text : { *(.text) } :x . = 0x407000; .a : { *(.a) } :a .b : { *(.b) } :b }`;
const layout=atPermission(4);
const data='.section .a,"aw"\na:.fill 4096,1,0xa5\n.section .b,"a"\nb:.fill 4096,1,0xbb';
const root="/",last=0x408000n;
const sys=(buf,size)=>`movabs $0x${buf.toString(16)},%rdi; movabs $0x${size.toString(16)},%rsi; movabs $0x10000004f,%rax; syscall`;

test("raw getcwd against native cwd=/ checks size before the full pointer and retains exactly the written prefix",async()=>{
  for(const [dest,n,ret,prefix,perm=4] of [
    [last-2n,2n,2,2],[last-2n,1n,-34,0],[last-2n,0x100000000n,2,2],[last-2n,0xffffffffffffffffn,2,2],
    [0n,0n,-34,0],[0n,1n,-34,0],[0n,2n,-14,0],[last-1n,2n,-14,1],[last-1n,1n,-34,0],
    [last,2n,-14,0],[last+0x100000000n-2n,2n,-14,0],
    [last-1n,2n,2,2,6]
  ]){
    const f=assemble(guest(`${sys(dest,n)}; mov %rax,a(%rip); ${put("a",8)}; ${put("a+4092",4)}; ${put("b",4)}; ${end}`,data),atPermission(perm));
    const native=spawnSync(f.file,[],{cwd:root,timeout:1000});assert.ifError(native.error);assert.equal(native.signal,null);assert.equal(native.status,37);
    const output=[];assert.equal(await run(translate(f.elf).bytes,(fd,v)=>{assert.equal(fd,1);output.push(Buffer.from(v));return v.length;}),37);
    const gold=Buffer.alloc(16,0xa5);gold.writeBigInt64LE(BigInt(ret));gold.fill(0xbb,12);if(prefix){const at=12-Number(last-dest);gold[at]=47;if(prefix===2)gold[at+1]=0;}
    assert.deepEqual(native.stdout,gold);assert.deepEqual(Buffer.concat(output),gold);
  }
});

test("cwd is guest-owned: the host test directory and PWD environment do not choose it",async()=>{
  const f=assemble(guest('lea a(%rip),%rdi; mov $8,%esi; mov $79,%eax; syscall; mov %rax,%rdx; mov %rdi,%rsi; mov $1,%edi; mov $1,%eax; syscall; '+end,data),layout);
  const ordinary=spawnSync(f.file,[],{cwd:root,env:{PWD:"/not-the-cwd"},timeout:1000});
  assert.ifError(ordinary.error);assert.equal(ordinary.status,37);assert.deepEqual(ordinary.stdout,Buffer.from([47,0]));
  const image=translate(f.elf),expected=Buffer.from([47,0]);
  for(const pwd of ["/not-the-cwd","/another"]){
    const out=[];assert.equal(await run(image.bytes,(fd,v)=>{out.push(Buffer.from(v));return v.length;},{argv:["guest"],env:["PWD="+pwd]}),37);
    assert.deepEqual(Buffer.concat(out),expected);
  }
});

test("an admitted two-byte output is one real Wasm permission lookup; ERANGE touches nothing",async()=>{
  for(const [dst,size,count,res] of [[last-2n,2n,1n,2n],[0n,1n,0n,-34n],[last-1n,2n,3n,-14n]]){
    const f=assemble(guest(`${sys(dst,size)}; mov %rax,%r12; ${end}`,data),layout);
    const bin=meterFunction(translate(f.elf).bytes,[0x7e,0x7e,0x7f],[0x7f]);
    const e=(await WebAssembly.instantiate(observeGlobals(bin,[["count",13],["ret",12]]),{io:{write(){assert.fail();}}})).instance.exports;
    assert.equal(startWitness(e,1,0,1),37);assert.equal(e.ret.value,res);assert.equal(e.count.value,count);
  }
});

test("the fixed root does not silently simulate chdir or fchdir",async()=>{
  for(const nr of [80,81])for(const take of [0,1]){
    const f=assemble(guest(`mov $${take},%edx; test %edx,%edx; je done; lea path(%rip),%rdi; mov $${nr},%eax; syscall; done: ${end}`,'.data\npath:.asciz "/"'));
    if(take)await assert.rejects(run(translate(f.elf).bytes,()=>assert.fail()),WebAssembly.RuntimeError);
    else assert.equal(await run(translate(f.elf).bytes,()=>assert.fail()),37);
  }
});
