import assert from "node:assert/strict";
import test from "node:test";
import {createHash} from "node:crypto";
import {spawnSync} from "node:child_process";
import {assemble, compare, guest, halt, agrees, translate} from "./native-oracle.mjs";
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
test("a double shift by CL and into memory agrees with the CPU",async()=>{
  const make=(op,skip)=>assemble(guest(`lea dat(%rip),%rsi; mov $1,%ecx; ${skip?"jmp after;":""} ${op}; after: ${exit}`,'.data\ndat:.quad 0'));
  for(const op of ['shldq %cl,%rbx,%r12','shrdq $1,%rbx,(%rsi)'])for(const skip of [false,true])assert.equal(await agrees(make(op,skip)),37);
});
/** What a program writes here and on this CPU. */
async function written(source){
  const f=assemble(source),native=spawnSync(f.file,{timeout:5000}),chunks=[];
  assert.ifError(native.error);assert.equal(native.status,37);
  assert.equal(await run(translate(f.elf).bytes,(fd,bytes)=>{chunks.push(Buffer.from(bytes));return bytes.length}),37);
  const ours=Buffer.concat(chunks);assert.equal(ours.length,native.stdout.length);
  return [ours,native.stdout];
}
const digest=bytes=>createHash("sha256").update(bytes).digest("hex");
// Vendors differ in what the manual leaves undefined. Sods answers as Intel
// does: the digests are of the bytes that an Intel Xeon wrote.
test("a double shift past a word leaves what Intel leaves",async()=>{
  const code=[];
  for(const op of ['shld','shrd'])for(let n=17;n<32;n++)for(const [a,b] of [[0x8001,0x1234],[0,0xffff],[0x4000,0]])
    code.push(`mov $${a},%r12d; mov $${b},%ebx; mov $${n},%ecx; ${op}w ${n&1?'%cl':'$'+n},%bx,%r12w
      pushf; pop %rax; and $0xc5,%eax; mov %r12w,(%r14); mov %al,2(%r14); add $3,%r14`);
  const [ours]=await written(guest(`lea rows(%rip),%r14; ${code.join('\n')}
    mov $1,%edi; lea rows(%rip),%rsi; mov $${3*code.length},%edx; mov $1,%eax; syscall; ${exit}`,'.data\nrows:.zero '+3*code.length));
  assert.equal(digest(ours),"3116a653e8d0edcc05c8a5110f27c98548f5f03e15782f4b5956feb7e19077d8");
});
test("a shift by any count leaves the status the CPU leaves, and Intel's where that is undefined",async()=>{
  const at={b:'b',w:'w',l:'d',q:''},bits={b:8,w:16,l:32,q:64},code=[],defined=[];
  for(const op of ['shl','shr','sar'])for(const w of 'bwlq')for(const n of [0,1,2,5,7,8,9,12,16,17,31,...(w==='q'?[32,63]:[])])
    for(const v of ['0x8000000080008081','0x4000000040004041','0x7fffffff0001ff80','0'])for(const count of ['$'+n,'%cl']){
      code.push(`movabs $${v},%r12; mov $${n},%ecx; mov $0x7f,%eax; ${n&2?'add':'cmp'} $${n&1?1:0x7f},%al
        ${op}${w} ${count},%r12${at[w]}; pushf; pop %rax; and $0x8d5,%eax; mov %ax,(%r14); add $2,%r14`);
      // Undefined: AF after a shift, OF past a count of one, CF from the width on.
      defined.push(n===0?0x8d5:0xc4|(n===1?0x800:0)|(op==='sar'||n<bits[w]?1:0));
    }
  const [ours,cpu]=await written(guest(`lea rows(%rip),%r14; ${code.join('\n')}
    mov $1,%edi; lea rows(%rip),%rsi; mov $${2*code.length},%edx; mov $1,%eax; syscall; ${exit}`,'.data\nrows:.zero '+2*code.length));
  const kept=bytes=>defined.map((mask,i)=>bytes.readUInt16LE(2*i)&mask);
  assert.deepEqual(kept(ours),kept(cpu));
  assert.equal(digest(ours),"9194b5ab4730fab4f93a1ed784c2dc9ecd474a257dda844f1ebd63c340838db1");
});
