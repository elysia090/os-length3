import assert from "node:assert/strict";
import test from "node:test";
import {assemble,guest,halt,compare} from "./native-oracle.mjs";
const stop='cld; mov $37,%edi; '+halt;
const a=[0x81234102,0x211326f4,0xe422ff13,0x40e30444],b=[0x5145f667,0xf1121a5d,0x7eae507e,0x98766565];
const seeds='.balign 16\na:.long '+a.join(',')+'\nb:.long '+b.join(',');
const print=(n)=>`cld; lea out(%rip),%rsi; mov $${n},%edx;mov $1,%edi;mov $1,%eax;syscall;${stop}`;
for(const op of ['pshufd','shufps'])test(op+' has four independent constant selectors and retains the complete former destination for aliased shuffles',async()=>{
  let code='';const expected=[];
  for(let imm=0;imm<256;imm++){
    const same=(imm%3===1),src=same?'%xmm12':'%xmm3',source=same?a:b;
    code+=`movdqu a(%rip),%xmm12; movdqu b(%rip),%xmm3; ${op} $${imm},${src},%xmm12;movdqu %xmm12,out+${16*imm}(%rip);\n`;
    for(let i=0;i<4;i++)expected.push((op==='shufps'&&i<2?a:source)[imm>>(i*2)&3]);
  }
  const f=assemble(guest(code+print(4096),'.data\n'+seeds+'\nout:.space 4096'));
  const x=await compare(f);assert.equal(x.status,37);const bytes=Buffer.concat(x.output[0]);expected.forEach((v,i)=>assert.equal(bytes.readUInt32LE(i*4),v));
});
test('logical packed dword shifts do not carry between neighboring words; OR is bitwise and does not affect FLAGS',async()=>{
  let code='';const expected=[];
  for(const op of ['pslld','psrld'])for(const k of [0,1,8,16,24,31,32,33,255]){
    const n=expected.length;
    code+=`movdqu a(%rip),%xmm9; movdqu b(%rip),%xmm2; cmp %rbp,%rbp; std;
      ${op} $${k},%xmm9; por %xmm2,%xmm9;por %xmm9,%xmm9;movdqu %xmm9,out+${n*4}(%rip);mov $39,%eax;syscall;
      and $0xcc5,%r11;mov %r11d,out+${n*4+16}(%rip);\n`;
    expected.push(...a.map((v,i)=>((k>=32?0:op==='pslld'?v<<k:v>>>k)|b[i])>>>0),0x444);
  }
  const len=expected.length*4,f=assemble(guest(code+print(len),'.data\n'+seeds+'\nout:.zero '+len));const x=await compare(f);
  const bytes=Buffer.concat(x.output[0]);expected.forEach((v,i)=>assert.equal(bytes.readUInt32LE(i*4),v));
});
test('unpack each integer width from either half; distinct, reversed-REX or identical registers keep original source lanes',async()=>{
  const x=Uint8Array.from({length:16},(_,i)=>0x80+i*7),y=Uint8Array.from({length:16},(_,i)=>0x60-i*5),expect=[];
  let asm='';
  for(const [w,name] of [[1,'bw'],[2,'wd'],[4,'dq'],[8,'qdq']])for(const hi of [0,1])for(const [dst,src] of [[12,3],[3,12],[12,12]]){
    const offset=expect.length,end=8*(hi+1);
    asm+=`movdqu a(%rip),%xmm${dst};${src===dst?'':`movdqu b(%rip),%xmm${src};`}
      cmp %eax,%eax;std;punpck${hi?'h':'l'}${name} %xmm${src},%xmm${dst};movdqu %xmm${dst},out+${offset}(%rip);
      mov $39,%eax;syscall;and $0xcc5,%r11;mov %r11d,out+${offset+16}(%rip);\n`;
    for(let pos=hi*8;pos<end;pos+=w)expect.push(...x.slice(pos,pos+w),...(src===dst?x:y).slice(pos,pos+w));expect.push(0x44,4,0,0);
  }
  const f=assemble(guest(asm+print(expect.length),'.data\na:.byte '+x.join(',')+'\nb:.byte '+y.join(',')+'\nout:.space '+expect.length));
  const got=await compare(f);assert.equal(got.status,37);assert.deepEqual(Buffer.concat(got.output[0]),Buffer.from(expect));
});
test('all GPR-neutral vector families preserve a proven jump; MOVD/Q to that GPR invalidates it',async()=>{
  const {spawnSync}=await import('node:child_process');
  const {translate}=await import('./native-oracle.mjs'),{run}=await import('../src/index.mjs');
  const noIO=()=>assert.fail('unexpected transport');
  const ops=['pxor %xmm1,%xmm0','movdqa %xmm0,%xmm1','por %xmm1,%xmm0',
    'pshufd $27,%xmm0,%xmm1','psrld $8,%xmm1','punpckhwd %xmm0,%xmm1','movq %xmm0,slot(%rip)','movq %xmm0,%r13'];
  for(const op of ops){
    const f=assemble(guest('lea done(%rip),%r12; '+op+'; jmp *%r12; ud2; done:'+stop,'.data\nslot:.quad 0'));
    const n=spawnSync(f.file,{timeout:1500});assert.ifError(n.error);assert.equal(n.status,37);
    const image=translate(f.elf);
    assert.equal(await run(image.bytes,noIO),37,op);assert.equal(await run(image,noIO),37,op);
    assert.equal(image.work.requests,0,op);assert.equal(image.work.compiled,0,op);
  }
  const f=assemble(guest('lea other(%rip),%rax;movq %rax,%xmm3;lea wrong(%rip),%r12;movq %xmm3,%r12;jmp *%r12;wrong:mov $99,%edi;'+halt+';other:'+stop));
  const n=spawnSync(f.file,{timeout:1500});assert.ifError(n.error);assert.equal(n.status,37);
  const image=translate(f.elf); // result of vector-to-GPR move is not a proven register target
  for(const input of [image.bytes,image])await assert.rejects(()=>run(input,noIO),WebAssembly.RuntimeError);
  assert.equal(image.work.requests,0);
});
