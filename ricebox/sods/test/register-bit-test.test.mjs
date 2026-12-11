import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import test from "node:test";
import {assemble,compare,guest,halt,translate} from "./native-oracle.mjs";
import {run} from "../src/index.mjs";

const end="mov $37,%edi; "+halt, as64=x=>BigInt.asUintN(64,BigInt(x)),imm=x=>"$0x"+as64(x).toString(16);
const put=(p,n)=>`mov $1,%eax; mov $1,%edi; lea ${p}(%rip),%rsi; mov $${n},%edx; syscall`;
const spell=[[16,"w","r8w","r9w"],[32,"l","r8d","r9d"],[64,"q","r8","r9"]];

test("BT tests the original modulo-width bit, affects CF but not ZF/DF or either full register",async()=>{
  const cases=[],code=[];
  for(const [width,suffix,src,baseReg] of spell)for(const mode of ["reg","imm","alias"])for(const [z,df] of [[0,0],[1,1]]){
    const mask=BigInt(width-1),inputs=mode==="imm"?[0,width-1,width,width+1,127,255]:[0,width-1,width,width+1,-1,0x10000002,0x1000000000000011n];
    for(const entry of inputs){
      const index=as64(entry),base=mode==="alias"?index:0x9300000180010002n;
      const id=cases.length,label="rows+"+(32*id),bit=Number((base>>(index&mask))&1n);
      const arg=mode==="reg"?"%"+src:mode==="imm"?"$"+Number(index):"%"+baseReg;
      code.push(`movabs ${imm(index)},%r8; movabs ${imm(base)},%r9; mov $0,%r12d; cmp $${z?0:1},%r12d; ${df?"std":"cld"}
        bt${suffix} ${arg},%${baseReg}; mov $0,%r14d; jnc clear${id}; mov $1,%r14d; clear${id}:
        mov %r8,${label}(%rip); mov %r9,${label}+8(%rip); mov %r14,${label}+16(%rip)
        ${put("rows",0)}; mov %r11,%r10; and $0x441,%r10d; mov %r10,${label}+24(%rip); cld`);
      cases.push([index,base,BigInt(bit),BigInt(bit+64*z+1024*df)]);
    }
  }
  const f=assemble(guest(code.join("\n")+"\n"+put("rows",32*cases.length)+"; "+end,".data\nrows:.space "+(32*cases.length)));
  const a=await compare(f);assert.equal(a.status,37);const out=Buffer.concat(a.output[0]);assert.equal(out.length,32*cases.length);
  for(const [i,row] of cases.entries())assert.deepEqual([0,8,16,24].map(j=>out.readBigUInt64LE(32*i+j)),row);
});

test("REX.R and REX.B independently select source and bit base; REX.W wins over 66",async()=>{
  // Base RDX and R10 differ at bit 63; indexes RAX and R8 differ modulo each width.
  const seq=[["0x4c,0x0f,0xa3,0xc2",1],["0x49,0x0f,0xa3,0xc2",1],["0x66,0x4c,0x0f,0xa3,0xc2",1],
    ["0x49,0x0f,0xba,0xe2,0x20",1], // qword immediate bit 32 is set; bit 0 is clear
    ["0x4d,0x0f,0xba,0xe2,0x01",1]]; // REX.R does not extend a group opcode's /4
  for(const [bytes,bit] of seq){
    const f=assemble(guest(`mov $1,%eax; mov $63,%r8d; movabs $0x8000000000000000,%rdx; movabs $0x100000002,%r10
      .byte ${bytes}; jc yes; mov $70,%edi; ${halt}; yes: mov $71,%edi; ${halt}`));
    assert.equal((await compare(f)).status,70+bit);
  }
});

test("read-only BT preserves a known register jump target; a cold BT supplies CF directly to its caller",async()=>{
  const f=assemble(guest(`lea here(%rip),%rax; btl %eax,%eax; jmp *%rax
    here: mov $2,%r14d; mov $1,%r12d; again: call *entry(%rip); jnc bad; dec %r14d; jne again
    ${end}; bad: mov $99,%edi; ${halt}; cold: btq $64,%r12; ret`,'.data\nentry:.quad cold'));
  const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.status,37);
  const image=translate(f.elf);assert.equal(await run(image,()=>assert.fail("no I/O")),37);
  assert.equal(image.work.requests,1);assert.equal(image.work.compiled,1);assert.equal(image.work.links,1);
});

test("memory BT and modifying bit-string peers are not executed as a read-only register BT",async()=>{
  for(const op of ["btl %eax,word(%rip)","btq $3,word(%rip)","btsl %eax,%ebx","btrl $1,%ebx","btcq $1,%rbx",".byte 0xf0,0x0f,0xa3,0xc3"]){
    for(const selected of [0,1]){
      const f=assemble(guest(`xor %eax,%eax; mov $3,%ebx; mov $${selected},%edx; test %edx,%edx; je done; ${op}; done: ${end}`,'.data\nword:.quad 5'));
      const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);
      if(selected&&op.startsWith(".byte"))assert.equal(n.signal,"SIGILL");else assert.equal(n.status,37);
      if(selected)await assert.rejects(run(translate(f.elf).bytes,()=>assert.fail()),WebAssembly.RuntimeError);
      else assert.equal(await run(translate(f.elf).bytes,()=>assert.fail()),37);
    }
  }
});
