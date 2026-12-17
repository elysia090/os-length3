import assert from "node:assert/strict";
import test from "node:test";
import {spawnSync} from "node:child_process";
import {assemble,compare,guest,halt,translate} from "./native-oracle.mjs";
import {run} from "../src/index.mjs";
const exit="mov $37,%edi; "+halt, dst=0xa162ec5880195aa9n,src=0x2e478f013b086017n;
const suf={16:"w",32:"l",64:"q"};
function ref(left,bits,imm,d,s,oldFlags){
  const n=imm&(bits===64?63:31), sign=1n<<BigInt(bits-1);
  const word=x=>BigInt.asUintN(bits,x), a=word(d),b=word(s),k=BigInt(n),w=BigInt(bits);
  const inReg=r=>bits===16?(d&~0xffffn)|r:r, mask=n?0x4c5n|(n===1?0x800n:0n):0xcd5n;
  if(!n)return [inReg(a),oldFlags&mask,mask];
  const value=left?word(((a<<w)|b)<<k>>w):word(((b<<w)|a)>>k);
  const cf=(a>>(left?w-k:k-1n))&1n, parity=(Number(value&255n).toString(2).match(/1/g)||[]).length%2===0;
  const flags=(oldFlags&0x400n)|cf|(parity?4n:0n)|(value===0n?64n:0n)|(value&sign?128n:0n)|((a^value)&sign?0x800n:0n);
  return [inReg(value),flags&mask,mask];
}
for(const op of ["shld","shrd"])test(op+" register immediates: full registers and every defined flag agree with Linux and a concatenated-bit model",async()=>{
  const code=[],expected=[];
  for(const bits of [16,32,64])for(const count of [0,1,2,15,16,31,32,33,63,64,65,255]){
    if((count&(bits===64?63:31))>bits)continue;
    // Rotate for equal operands, and exercise REX.R / REX.B independently.
    const alias=count===15||count===65, r=count%2?"r12":"rbx",s=alias?r:(r==="r12"?"rbx":"r12");
    const subreg=x=>x==="r12"?"%r12"+({16:"w",32:"d",64:""}[bits]):({16:"%bx",32:"%ebx",64:"%rbx"}[bits]);
    const data=count%3?dst:0x8812345600000000n, other=alias?data:src;
    const initial=count%2?0x697n:0x246n,[result,flags,mask]=ref(op==="shld",bits,count,data,other,initial),off=expected.length*24;
    expected.push([result,alias?result:other,flags]);
    code.push(`movabs $0x${other.toString(16)},%${s}; movabs $0x${data.toString(16)},%${r}
      mov $0,%eax; cmp $${count%2?1:0},%eax; ${count%2?"std":"cld"}
      ${op}${suf[bits]} $${count},${subreg(s)},${subreg(r)}
      mov %${r},rows+${off}(%rip); mov %${s},rows+${off+8}(%rip)
      mov $39,%eax; syscall; and $${mask},%r11; mov %r11,rows+${off+16}(%rip)`);
  }
  const n=expected.length*24,f=assemble(guest(code.join("\n")+`\ncld; mov $1,%edi; lea rows(%rip),%rsi; mov $${n},%edx; mov $1,%eax; syscall; ${exit}`,'.data\nrows:.zero '+n));
  const out=await compare(f);assert.equal(out.status,37);const bytes=Buffer.concat(out.output[0]);
  assert.equal(bytes.length,n);expected.forEach((row,i)=>assert.deepEqual(row.map((_,j)=>bytes.readBigUInt64LE(24*i+j*8)),row));
});
test("only defined immediate register forms are admitted; an unselected memory, CL or out-of-domain count does not fault",async()=>{
  for(const op of ['shldw $17,%bx,%r12w','shrdw $31,%bx,%r12w','shldq %cl,%rbx,%r12','shrdq $1,%rbx,(%rsi)'])for(const skip of [false,true]){
    const f=assemble(guest(`lea dat(%rip),%rsi; mov $1,%ecx; ${skip?"jmp after;":""} ${op}; after: ${exit}`,'.data\ndat:.quad 0'));
    const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.status,37);
    if(skip)assert.equal(await run(translate(f.elf),()=>assert.fail()),37);else await assert.rejects(run(translate(f.elf),()=>assert.fail()),WebAssembly.RuntimeError);
  }
});
