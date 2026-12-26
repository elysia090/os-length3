import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {mkdtempSync,writeFileSync,rmSync} from 'node:fs';
import {join} from 'node:path';
import {tmpdir} from 'node:os';
import test from 'node:test';
import {assemble,guest,halt,translate} from './native-oracle.ts';
import {run} from '../../src/sdk/index.ts';
const end='mov $37,%edi; '+halt+'\nbad:mov $99,%edi; '+halt,ok=(n: number)=>'cmp $'+n+',%rax; jne bad;';
const lookup=(f: number)=>`lea path(%rip),%rdi;mov $${f},%esi;mov $2,%eax;syscall;`;
const read=(fd: number,where: number,n: number)=>`mov $${fd},%edi;lea out+${where}(%rip),%rsi;mov $${n},%edx;xor %eax,%eax;syscall;`;
const drop=(fd: number)=>`mov $${fd},%edi;mov $3,%eax;syscall;`,dup=(a: number,b: number)=>`mov $${a},%edi;mov $${b},%esi;mov $33,%eax;syscall;`;
const seek=(fd: number,offset: number,whence: number)=>`mov $${fd},%edi;mov $${offset},%rsi;mov $${whence},%edx;mov $8,%eax;syscall;`;
const fcntl=(fd: number,cmd: number,arg: number)=>`mov $${fd},%edi;mov $${cmd},%esi;mov $${arg},%edx;mov $72,%eax;syscall;`;
test('genuine regular bytes: independent opens, duplicated offsets, last close/reuse, and descriptor flags match a Linux file',async()=>{
  const f=assemble(guest(lookup(0x88000)+ok(3)+fcntl(3,1,0)+ok(1)+fcntl(3,3,0)+ok(32768)+
    read(3,0,2)+ok(2)+dup(3,38)+ok(38)+fcntl(38,1,0)+ok(0)+seek(38,-1,1)+ok(1)+read(3,2,3)+ok(3)+
    lookup(0)+ok(4)+read(4,5,4)+ok(4)+drop(3)+ok(0)+read(38,9,4)+ok(2)+
    read(38,11,8)+ok(0)+seek(4,2,2)+ok(8)+read(4,11,8)+ok(0)+seek(4,-9,1)+ok(-22)+seek(4,0,1)+ok(8)+
    dup(4,38)+ok(38)+seek(38,0,0)+ok(0)+read(4,11,2)+ok(2)+drop(4)+ok(0)+drop(38)+ok(0)+
    lookup(0)+ok(3)+read(3,13,1)+ok(1)+
    'mov $1,%eax;mov $1,%edi;lea out(%rip),%rsi;mov $14,%edx;syscall;'+end,'.data\npath:.asciz "note"\nout:.fill 14,1,0xa5'));
  const name=mkdtempSync(join(tmpdir(),'sods-grant-')),data=Buffer.from('abcDEF');
  try{writeFileSync(join(name,'note'),data);const native=spawnSync(f.file,[],{cwd:name,timeout:1500});assert.ifError(native.error);assert.equal(native.status,37);
    const image=translate(f.elf,{files:[{path:'/note',bytes:data}]});data.fill(0); // never a live host-file reference
    for(const p of await Promise.all([0,1].map(async()=>{const chunks: Buffer[]=[];assert.equal(await run(image,(_fd,b)=>{chunks.push(Buffer.from(b));return b.length;}),37);return Buffer.concat(chunks);}))){
      assert.deepEqual(p,native.stdout);assert.deepEqual(p,Buffer.from('abbcDabcDEFaba'));
    }
  }finally{rmSync(name,{recursive:true,force:true});}
});

const map=(fd: number,length: number,prot: number,flags: number,offset=0)=>
  `xor %edi,%edi;mov $${length},%esi;mov $${prot},%edx;mov $${flags},%r10d;mov $${fd},%r8d;mov $${offset},%r9d;mov $9,%eax;syscall;`;
const at=(offset: number,byte: number)=>`cmpb $${byte},${offset}(%rax); jne bad;`;
const ioctl=(fd: number,command: number,want: number)=>
  `mov $${fd},%edi;mov $${command},%esi;lea out(%rip),%rdx;mov $16,%eax;syscall;cmpl $${want},out(%rip);jne bad;`;
async function agree(body: string,data: Buffer){
  const f=assemble(guest(body+end,'.data\npath:.asciz "note"\nroot:.asciz "/"\n.balign 4\nout:.fill 16,1,0xa5'));
  const name=mkdtempSync(join(tmpdir(),'sods-grant-'));
  try{writeFileSync(join(name,'note'),data);const native=spawnSync(f.file,[],{cwd:name,timeout:1500,input:''});
    assert.ifError(native.error);assert.equal(native.status,37);
    assert.equal(await run(translate(f.elf,{files:[{path:'/note',bytes:data}]}),()=>assert.fail()),37);
  }finally{rmSync(name,{recursive:true,force:true});}
}
test('a private file mapping holds the file, then zeros; a write to it stays in memory',async()=>{
  const data=Buffer.alloc(4100,7);data[0]=65;data[4096]=66;data[4099]=67;
  await agree(lookup(0)+ok(3)+map(3,8192,3,2)+at(0,65)+at(4095,7)+at(4096,66)+at(4099,67)+at(4100,0)+at(8191,0)+
    'movb $1,(%rax); movb $2,4099(%rax);'+read(3,0,1)+ok(1)+'cmpb $65,out(%rip); jne bad;'+
    // Another offset, a mapping without write access, one that outlives its descriptor.
    map(3,1,1,2,4096)+at(0,66)+at(3,67)+at(4,0)+map(3,4096,5,0x8802)+'mov %rax,%r12;'+drop(3)+ok(0)+
    'mov %r12,%rax;'+at(0,65)+at(4095,7)+map(3,4096,1,2)+ok(-9),data);
});
test('a file mapping is checked in the order Linux uses',async()=>{
  const directory='lea root(%rip),%rdi;xor %esi,%esi;mov $2,%eax;syscall;';
  await agree(lookup(0)+ok(3)+directory+ok(4)+map(3,0,1,2)+ok(-22)+map(3,1,1,2,1)+ok(-22)+map(9,1,1,2,1)+ok(-22)+
    map(9,0,1,2)+ok(-9)+map(3,1,1,0)+ok(-22)+map(4,1,1,2)+ok(-19)+map(4,0,1,2)+ok(-22),Buffer.from('x'));
  // Pages past the end raise SIGBUS and a shared mapping limits mprotect.
  for(const body of [map(3,4097,1,2),map(3,1,1,1)]){
    const f=assemble(guest(lookup(0)+ok(3)+body+end,'.data\npath:.asciz "note"\nout:.long 0'));
    await assert.rejects(run(translate(f.elf,{files:[{path:'/note',bytes:Buffer.from('x')}]}),()=>assert.fail()),WebAssembly.RuntimeError);
  }
});
test('FIONREAD on a file is the distance to its end, and a file is neither a terminal nor a pipe',async()=>{
  await agree(lookup(0)+ok(3)+ioctl(3,0x541b,10)+ok(0)+seek(3,4,0)+ok(4)+ioctl(3,0x541b,6)+ok(0)+seek(3,14,0)+ok(14)+
    ioctl(3,0x541b,-4)+ok(0)+ioctl(3,0x5401,-4)+ok(-25)+fcntl(3,1032,0)+ok(-9)+
    fcntl(3,3,0)+ok(32768)+fcntl(3,4,0x800)+ok(0)+fcntl(3,3,0)+ok(0x8800)+
    'lea root(%rip),%rdi;xor %esi,%esi;mov $2,%eax;syscall;'+ok(4)+ioctl(4,0x541b,-4)+ok(-25),Buffer.from('0123456789'));
});
