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
