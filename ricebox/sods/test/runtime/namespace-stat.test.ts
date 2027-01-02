import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import test from 'node:test';
import {assemble,guest,halt,translate} from './native-oracle.ts';
import {run} from '../../src/sdk/index.ts';
import type {ProgramImage} from '../../src/sdk/index.ts';
const zero='mov $37,%edi; '+halt, bad='bad: mov $88,%edi; '+halt;
const text=(name: string,dest: string)=>`lea ${name}(%rip),%rdi; lea ${dest}(%rip),%rsi; mov $4,%eax; syscall; test %rax,%rax; jne bad;`;
const printf=(name: string,n: number)=>`mov $1,%eax;mov $1,%edi;lea ${name}(%rip),%rsi;mov $${n},%edx;syscall;`;
function native(f: ReturnType<typeof assemble>){const x=spawnSync(f.file,[],{cwd:'/',timeout:1200});assert.ifError(x.error);return x;}
async function wasm(im: ProgramImage): Promise<[number,Buffer]>{const parts: Buffer[]=[];const status=await run(im,(fd,v)=>{assert.equal(fd,1);parts.push(Buffer.from(v));return v.length;});return [status,Buffer.concat(parts)];}
test('real cwd, root, parent traversal and terminal identify the same types and alias relationships as Linux',async()=>{
  const labels=['.','/','/dev//../.','////../../','/dev/tty','/dev/./tty'];
  const f=assemble(guest(labels.map((_,i)=>text('p'+i,'out+'+(144*i))).join('\n')+
    printf('out',144*labels.length)+zero+'\n'+bad,'.data\n'+labels.map((s,i)=>'p'+i+':.asciz "'+s+'"').join('\n')+'\nout:.fill '+(144*labels.length)+',1,0xa5'));
  const n=native(f);assert.equal(n.status,37);const [s,guestBytes]=await wasm(translate(f.elf));assert.equal(s,37);
  for(const data of [n.stdout,guestBytes]){
    const rows=labels.map((_,i)=>data.subarray(i*144,(i+1)*144));
    for(const i of [0,1,2,3]){assert.deepEqual(rows[i].subarray(0,40),rows[0].subarray(0,40));assert.equal(rows[i].readUInt32LE(24)&0xf000,0x4000);}
    assert.deepEqual(rows[4].subarray(0,48),rows[5].subarray(0,48));assert.equal(rows[4].readUInt32LE(24)&0xf000,0x2000);assert.equal(rows[4].readBigUInt64LE(40),0x500n);
  }
  assert.equal(guestBytes.readBigUInt64LE(16),3n);assert.equal(guestBytes.readUInt32LE(24)&0o777,0o755);assert.equal(guestBytes.readBigUInt64LE(88),0n);
});
test('a granted immutable node supplies its own type, owner and size, not host filesystem data',async()=>{
  const f=assemble(guest(text('p','out')+printf('out',144)+zero+'\n'+bad,'.data\np:.asciz "etc/../etc//file"\nout:.fill 144,1,0xa5'));
  const bytes=Uint8Array.of(0x4a,0,0xdf);const files=[{path:'/etc',mode:0o700,uid:65534},{path:'/etc/file',bytes,uid:123,gid:456,mode:0o450}];
  const a=translate(f.elf,{files}),b=translate(f.elf,{files:[files[0],{...files[1],bytes:new Uint8Array(5),uid:444}]});
  const [[sa,da],[sb,db]]=await Promise.all([wasm(a),wasm(b)]);assert.deepEqual([sa,sb],[37,37]);
  for(const [d,uid,size] of [[da,123,3],[db,444,5]] as const){assert.equal(d.readUInt32LE(24),0o100450);assert.equal(d.readUInt32LE(28),uid);assert.equal(d.readUInt32LE(32),456);assert.equal(d.readBigUInt64LE(48),BigInt(size));assert.deepEqual(d.subarray(72),Buffer.alloc(72));}
  await assert.rejects(wasm(translate(f.elf)),WebAssembly.RuntimeError);
  for(const bad of [[files[1]],[files[0],files[0]],[{path:'/.'}],[{path:'/etc/',bytes}],[{path:'/too',bytes:new Uint8Array((1<<25)+1)}]])assert.throws(()=>translate(f.elf,{files:bad}),RangeError);
});
test('unknown and proven missing are distinct; registered metadata needs no content copy',async()=>{
  const setup=(g: boolean)=>[{path:'/tree',complete:g},{path:'/tree/tool',size:1668824,mode:0o755}];
  const f=assemble(guest(`lea missing(%rip),%rdi; xor %esi,%esi; mov $4,%eax;syscall; cmp $-2,%rax; jne bad;
    ${text('real','out')}${printf('out',144)}${zero}\n${bad}`,'.data\nmissing:.asciz "/tree/to/more"\nreal:.asciz "tree/tool"\nout:.fill 144,1,0x77'));
  assert.equal(native(f).status,88); // The actual Linux root has no such granted tool.
  await assert.rejects(wasm(translate(f.elf,{files:setup(false)})),WebAssembly.RuntimeError);
  const [status,row]=await wasm(translate(f.elf,{files:setup(true)}));assert.equal(status,37);assert.equal(row.readBigUInt64LE(48),1668824n);assert.equal(row.readUInt32LE(24),0o100755);
});
test('faccessat2 uses the same guest path and read-only mode; arbitrary dirfd works only for absolute paths',async()=>{
  const rows=[['p','-100',1,512,0],['p','700',1,0,0],['rel','1',1,512,-20],['rel','700',1,512,-9],
    ['p','-100',8,0,-22],['p','-100',0,1,-22],['file','-100',0,512,0],['file','-100',1,512,-13],['file','-100',2,512,-30],
    ['hidden','-100',0,0,-13],['noslash','-100',0,0,0]] as const;
  let code='';rows.forEach(([name,fd,mode,flags],i)=>code+=`lea ${name}(%rip),%rsi; mov $${fd},%edi;mov $${mode},%edx;mov $${flags},%r10d;mov $439,%eax;syscall;mov %rax,log+${8*i}(%rip);\n`);
  const f=assemble(guest(code+printf('log',rows.length*8)+zero,'.data\np:.asciz "/"\nrel:.asciz "."\nfile:.asciz "/tree/tool"\nhidden:.asciz "/locked/."\nnoslash:.asciz "/locked/"\nlog:.zero '+rows.length*8));
  const ns=[{path:'/tree'},{path:'/tree/tool',bytes:new Uint8Array(0),mode:0o642,uid:65534},{path:'/locked',mode:0}];
  const [status,buf]=await wasm(translate(f.elf,{files:ns}));assert.equal(status,37);
  rows.forEach((r,i)=>assert.equal(buf.readBigInt64LE(i*8),BigInt(r[4])));
  const n=native(f);assert.equal(n.status,37);for(let i=0;i<6;i++) assert.equal(n.stdout.readBigInt64LE(i*8),BigInt(rows[i][4]));
});
test('255-byte directory components, earlier resolution errors and whole-path limits agree with native Linux',async()=>{
  const {mkdtempSync,mkdirSync,writeFileSync,rmSync}=await import('node:fs');
  const {tmpdir}=await import('node:os'),{join}=await import('node:path');
  const cwd=mkdtempSync(join(tmpdir(),'sods-component-'));
  const rows: [string,number][]=[
    ...[254,255,256,257].map((n): [string,number]=>['sealed/'+'x'.repeat(n),n<=255?-2:-36]),
    ['sealed/not-there/'+'x'.repeat(256),-2],['sealed/'+'x'.repeat(256)+'/not-there',-36],
    ['sealed/file/'+'x'.repeat(256),-20],['sealed/'+'x'.repeat(4096),-36],
  ];
  const input=rows.map(([v],i)=>'p'+i+':.asciz "'+v+'"').join('\n')+'\nlog:.zero '+8*rows.length;
  const calls=rows.map((_,i)=>`lea p${i}(%rip),%rdi;lea st(%rip),%rsi;mov $4,%eax;syscall;mov %rax,log+${8*i}(%rip);`).join('\n');
  try{
    mkdirSync(join(cwd,'sealed'));writeFileSync(join(cwd,'sealed/file'),'z');
    const f=assemble(guest(calls+printf('log',8*rows.length)+zero,'.data\n'+input+'\nst:.zero 144'));
    const n=spawnSync(f.file,[],{cwd,env:{},timeout:2000});assert.ifError(n.error);assert.equal(n.status,37);
    const [status,got]=await wasm(translate(f.elf,{files:[{path:'/sealed',complete:true},{path:'/sealed/file',bytes:Uint8Array.of(122)}]}));
    assert.equal(status,37);assert.deepEqual(got,n.stdout);
    rows.forEach(([,want],i)=>assert.equal(got.readBigInt64LE(8*i),BigInt(want)));
  }finally{rmSync(cwd,{recursive:true,force:true});}
});
