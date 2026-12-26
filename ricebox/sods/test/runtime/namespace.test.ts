import assert from 'node:assert/strict';
import {wasmMemory,wasmNumber} from './startup-observation.ts';
import {test} from 'node:test';
import {mkdtemp,readFile,writeFile,rm} from 'node:fs/promises';
import {spawnSync} from 'node:child_process';
import {join} from 'node:path';
import {tmpdir} from 'node:os';
import {open,run} from '../../src/sdk/index.ts';
import {assemble} from './support.ts';
const compilerPath=process.env.SODS_WASM;
assert(compilerPath, "set SODS_WASM to the built compiler");
const compiler=await readFile(compilerPath);
const report=`mov $1,%eax
mov $1,%edi
lea result(%rip),%rsi
mov $32,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall`;
test('owned file data, offsets, flags and metadata size match independent native execution',async()=>{
  const f=await assemble(`lea name(%rip),%rdi
xor %esi,%esi
mov $2,%eax
syscall
mov %rax,%r12
mov %rax,%rdi
mov $3,%esi
mov $72,%eax
syscall
mov %rax,result(%rip)
mov %r12,%rdi
lea result+24(%rip),%rsi
mov $5,%edx
xor %eax,%eax
syscall
mov %rax,result+8(%rip)
mov %r12,%rdi
mov $3,%edx
xor %eax,%eax
syscall
mov %rax,result+16(%rip)
${report}
.data
name:.asciz "data.bin"
result:.zero 32`,false,false);
  const input=Uint8Array.of(0,255,65,10,127),dir=await mkdtemp(join(tmpdir(),'sods-files-'));
  try {
    await writeFile(join(dir,'program'),f.bytes,{mode:0o700});await writeFile(join(dir,'data.bin'),input);
    const native=spawnSync(join(dir,'program'),[],{cwd:dir,env:{},timeout:3000});
    assert.equal(native.status,37);assert.equal(native.stderr.length,0);
    assert.equal(native.stdout.readBigInt64LE(0),32768n);
    assert.equal(native.stdout.readBigInt64LE(8),5n);assert.equal(native.stdout.readBigInt64LE(16),0n);
    const image=(await open(compiler))(f.bytes,{files:[{path:'/data.bin',bytes:input}]});
    input.fill(99);
    for(const source of [image,image.bytes,await image.module(),image]) {
      const output: Buffer[]=[];
      assert.equal(await run(source,(fd,bytes)=>{assert.equal(fd,1);output.push(Buffer.from(bytes));return bytes.length;}),37);
      assert.deepEqual(Buffer.concat(output),native.stdout);
    }
    let owner: WebAssembly.Exports | undefined;
    const raw: Buffer[]=[];
    const {instance}=await WebAssembly.instantiate(image.bytes,{io:{write(fd: number,p: number,n: number){
      assert.equal(fd,1);
      assert(owner);
      raw.push(Buffer.from(new Uint8Array(wasmMemory(owner).buffer,p>>>0,n>>>0)));
      return n;
    }}});
    owner=instance.exports;
    const memory=wasmMemory(owner);
    const p=wasmNumber(owner,'strings',2)>>>0;
    new Uint8Array(memory.buffer,p,2).set([112,0]);
    const lengths=owner.lengths;
    assert(lengths instanceof WebAssembly.Global && typeof lengths.value==='number');
    new DataView(memory.buffer).setUint32(lengths.value,1,true);
    assert.equal(wasmNumber(owner,'run',1,0,2,0n,0n),37);
    assert.deepEqual(Buffer.concat(raw),native.stdout);
  } finally {await rm(dir,{recursive:true,force:true});}
});
test('namespace metadata, known absence and unknown content remain distinct',async()=>{
  const f=await assemble(`lea absent(%rip),%rdi
lea stat(%rip),%rsi
mov $4,%eax
syscall
mov %rax,result(%rip)
lea name(%rip),%rdi
lea stat(%rip),%rsi
mov $4,%eax
syscall
mov stat+24(%rip),%rax
mov %rax,result+8(%rip)
mov stat+32(%rip),%eax
mov %rax,result+16(%rip)
mov stat+48(%rip),%rax
mov %rax,result+24(%rip)
${report}
.data
name:.asciz "/tree/tool"
absent:.asciz "/tree/absent/child"
stat:.zero 144
result:.zero 32`,false,false);
  const translate=await open(compiler),files=[{path:'/tree',complete:true},{path:'/tree/tool',size:1668824,uid:123,gid:456,mode:0o450}];
  const out: Buffer[]=[];assert.equal(await run(translate(f.bytes,{files}),(_fd,b)=>{out.push(Buffer.from(b));return b.length;}),37);
  const data=Buffer.concat(out);assert.equal(data.readBigInt64LE(0),-2n);
  assert.equal(data.readUInt32LE(8),0o100450);assert.equal(data.readUInt32LE(12),123);
  assert.equal(data.readBigUInt64LE(16),456n);assert.equal(data.readBigUInt64LE(24),1668824n);
  await assert.rejects(run(translate(f.bytes,{files:[{...files[0],complete:false},files[1]]}),()=>0),WebAssembly.RuntimeError);
  const read=await assemble(`lea name(%rip),%rdi
xor %esi,%esi
mov $2,%eax
syscall
mov %rax,%rdi
lea buffer(%rip),%rsi
mov $1,%edx
xor %eax,%eax
syscall
mov $60,%eax
mov $37,%edi
syscall
.data
name:.asciz "/meta"
buffer:.byte 0`,false,false);
  await assert.rejects(run(translate(read.bytes,{files:[{path:'/meta',size:0,mode:0o444}]}),()=>0),WebAssembly.RuntimeError);
  for(const files of [[{path:'/no/parent',bytes:new Uint8Array()}],[{path:'/x'},{path:'/x'}],[{path:'/.'}],[{path:'/x/',bytes:new Uint8Array()}],[{path:'/x',bytes:new Uint8Array((1<<25)+1)}],[{path:'/x',size:4,bytes:new Uint8Array(3)}]])
    assert.throws(()=>translate(f.bytes,{files}),RangeError);
});


test('headless controlling-terminal opens match a native process without a session terminal',async()=>{
  const opens=[0,1,2,0x8802,0x10000].map((flags,i)=>`lea name(%rip),%rdi
mov $${flags},%esi
mov $2,%eax
syscall
mov %rax,result+${8+i*8}(%rip)`).join('\n');
  const f=await assemble(`lea name(%rip),%rdi
lea metadata(%rip),%rsi
mov $4,%eax
syscall
test %rax,%rax
jne bad
mov metadata+24(%rip),%eax
and $0xf000,%eax
cmp $0x2000,%eax
jne bad
mov metadata+40(%rip),%rax
mov %rax,result(%rip)
${opens}
mov $1,%eax
mov $1,%edi
lea result(%rip),%rsi
mov $48,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall
bad:mov $60,%eax
mov $99,%edi
syscall
.data
name:.asciz "/dev/tty"
metadata:.zero 144
result:.zero 48`,false,false);
  const dir=await mkdtemp(join(tmpdir(),'sods-headless-'));
  try {
    const executable=join(dir,'program');await writeFile(executable,f.bytes,{mode:0o700});
    const native=spawnSync('setsid',['--wait',executable],{env:{},timeout:3000});
    assert.ifError(native.error);assert.equal(native.signal,null);assert.equal(native.status,37);
    assert.equal(native.stderr.length,0);assert.equal(native.stdout.length,48);
    assert.equal(native.stdout.readBigUInt64LE(0),0x500n);
    for(let i=1;i<5;i++)assert.equal(native.stdout.readBigInt64LE(i*8),-6n);
    assert.equal(native.stdout.readBigInt64LE(40),-20n);
    const image=(await open(compiler))(f.bytes);
    for(const source of [image,image.bytes,await image.module()]) {
      const chunks: Buffer[]=[];
      assert.equal(await run(source,(fd,bytes)=>{assert.equal(fd,1);chunks.push(Buffer.from(bytes));return bytes.length;}),37);
      assert.deepEqual(Buffer.concat(chunks),native.stdout);
    }
  } finally {await rm(dir,{recursive:true,force:true});}
});
