import assert from 'node:assert/strict';
import {test} from 'node:test';
import {spawnSync} from 'node:child_process';
import {mkdtempSync,mkdirSync,writeFileSync,rmSync} from 'node:fs';
import {join} from 'node:path';
import {tmpdir} from 'node:os';
import {assemble,guest,halt,translate,translator} from './native-oracle.ts';
import {run} from '../../src/sdk/index.ts';
import {openUserspace,startUserspace} from '../../src/sdk/userspace.ts';
const finish='mov $37,%edi; '+halt;
const print=(p: string,n: number)=>`mov $1,%eax;mov $1,%edi;lea ${p}(%rip),%rsi;mov $${n},%edx;syscall`;
const simple=assemble(guest(finish));

test('standalone grant capacity counts canonical UTF-8 path bytes and aggregate content, not metadata size',()=>{
  // Built-ins are the three distinct pathname byte sequences /, /dev, /dev/tty.
  const builtins=['/','/dev','/dev/tty'].reduce((n,p)=>n+Buffer.byteLength(p),0);
  assert.equal(builtins,13);
  const entries=Array.from({length:1024},(_,i)=>({path:'/e'+i}));
  assert.doesNotThrow(()=>translate(simple.elf,{files:entries}));
  assert.throws(()=>translate(simple.elf,{files:[...entries,{path:'/extra'}]}),RangeError);
  // 256 names of 255 bytes and one that fills what is left.
  const names=Array.from({length:256},(_,i)=>({path:'/'+String(i).padStart(4,'0')+'é'.repeat(125)}));
  const left=65536-builtins-256*255;
  for(const path of ['/'+'a'.repeat(left-1),'/'+'é'.repeat((left-1)/2)]) {
    assert.equal(names.reduce((n,f)=>n+Buffer.byteLength(f.path),builtins)+Buffer.byteLength(path),65536);
    assert.doesNotThrow(()=>translate(simple.elf,{files:[...names,{path}]}));
    assert.throws(()=>translate(simple.elf,{files:[...names,{path:path+'a'}]}),RangeError);
  }
  const half=1<<24,exact=[{path:'/a',bytes:new Uint8Array(half)},{path:'/b',bytes:new Uint8Array(half)}];
  assert.doesNotThrow(()=>translate(simple.elf,{files:exact}));
  assert.throws(()=>translate(simple.elf,{files:[exact[0],{...exact[1],bytes:new Uint8Array(half+1)}]}),RangeError);
  assert.doesNotThrow(()=>translate(simple.elf,{files:[{path:'/meta',size:2**40}]}));
});

test('metadata-only file may be statted but cannot publish a readable descriptor',async()=>{
  const f=assemble(guest(`lea name(%rip),%rdi;lea record(%rip),%rsi;mov $4,%eax;syscall
${print('record',144)}
lea name(%rip),%rdi;xor %esi,%esi;mov $2,%eax;syscall
${print('marker',1)}
${finish}`,'.data\nname:.asciz "/declared"\nrecord:.zero 144\nmarker:.byte 255'));
  const image=translate(f.elf,{files:[{path:'/declared',size:0,mode:0o444,uid:123,gid:456}]});
  const out: Buffer[]=[];
  await assert.rejects(run(image,(fd,b)=>{assert.equal(fd,1);out.push(Buffer.from(b));return b.length;}),WebAssembly.RuntimeError);
  const stat=Buffer.concat(out);assert.equal(stat.length,144);
  assert.equal(stat.readUInt32LE(24),0o100444);assert.equal(stat.readUInt32LE(28),123);
  assert.equal(stat.readUInt32LE(32),456);assert.equal(stat.readBigUInt64LE(48),0n);
  const empty=translate(f.elf,{files:[{path:'/declared',bytes:new Uint8Array(),mode:0o444}]});
  const written: Buffer[]=[];assert.equal(await run(empty,(_fd,b)=>{written.push(Buffer.from(b));return b.length;}),37);
  assert.equal(Buffer.concat(written).length,145);
});

test('external userspace services never adopt standalone pathname grants',async()=>{
  const external=await openUserspace(translator);
  for(const files of [[],[{path:'/declared',bytes:Uint8Array.of(1)}]]) {
    assert.throws(()=>Reflect.apply(external,undefined,[simple.elf,{files}]),TypeError);
    assert.throws(()=>translate(simple.elf,{profile:'userspace',files}),TypeError);
  }
  const f=assemble(guest('lea name(%rip),%rdi;xor %esi,%esi;mov $2,%eax;syscall\n'+finish,'.data\nname:.asciz "/owner/only"'));
  const image=external(f.elf),stop=await startUserspace(image,{argv:['guest'],env:[]});
  assert(stop.kind==='syscall');assert.equal(stop.number,2n);
  assert.equal(Buffer.from(stop.memory.copyIn(stop.args[0],12)).toString(),'/owner/only\0');
  const after=stop.resume(-2n);assert(after.kind==='syscall');assert.equal(after.number,60n);
  assert.equal(after.exit(37).status,37);
});

test('path resolution compares UTF-8 byte lengths, missing prefixes and trailing separators to private native Linux',async()=>{
  const directory=mkdtempSync(join(tmpdir(),'sods-path-bytes-'));
  try {
    mkdirSync(join(directory,'sealed'));writeFileSync(join(directory,'sealed/file'),'x');
    const rows=[
      ['sealed/'+'é'.repeat(127)+'a',-2],['sealed/'+'é'.repeat(128),-36],
      ['sealed/'+'€'.repeat(85),-2],['sealed/'+'€'.repeat(85)+'a',-36],
      ['sealed/missing/'+'é'.repeat(128),-2],['sealed/file/'+'é'.repeat(128),-20],
      ['sealed/'+'/'.repeat(4087)+'x',-2],['sealed/'+'/'.repeat(4088)+'x',-36],
      ['sealed//./../sealed/missing',-2],['sealed/file/',-20],
    ] as const;
    const code=rows.map((_,i)=>`lea p${i}(%rip),%rdi;lea stat(%rip),%rsi;mov $4,%eax;syscall;mov %rax,result+${8*i}(%rip)`).join('\n');
    const data=rows.map(([p],i)=>`p${i}:.byte ${[...Buffer.from(p),0].join(',')}`).join('\n');
    const f=assemble(guest(`${code}\n${print('result',8*rows.length)}\n${finish}`,`.data\n${data}\nstat:.zero 144\nresult:.zero ${8*rows.length}`));
    const native=spawnSync(f.file,[],{cwd:directory,env:{},timeout:2000});
    assert.ifError(native.error);assert.equal(native.signal,null);assert.equal(native.status,37);assert.equal(native.stderr.length,0);
    rows.forEach(([,e],i)=>assert.equal(native.stdout.readBigInt64LE(i*8),BigInt(e)));
    const image=translate(f.elf,{files:[{path:'/sealed',complete:true},{path:'/sealed/file',bytes:Uint8Array.of(120)}]});
    for(let owner=0;owner<2;owner++) {
      const out: Buffer[]=[];assert.equal(await run(image,(fd,b)=>{assert.equal(fd,1);out.push(Buffer.from(b));return b.length;},{env:[]}),37);
      assert.deepEqual(Buffer.concat(out),native.stdout);
    }
  } finally {rmSync(directory,{recursive:true,force:true});}
});

test('actual sendfile transfers private native file bytes through virtual descriptor aliases',async()=>{
  const send=(input: number,count: number,at: number)=>`mov $40,%eax;mov $9,%edi;mov $${input},%esi;xor %edx,%edx;mov $${count},%r10d;syscall;mov %rax,results+${at}(%rip)`;
  const f=assemble(guest(`lea name(%rip),%rdi;xor %esi,%esi;mov $2,%eax;syscall;cmp $3,%rax;jne bad
mov $33,%eax;mov $3,%edi;mov $7,%esi;syscall
mov $33,%eax;mov $1,%edi;mov $9,%esi;syscall
${send(3,0,0)}
${send(3,3,8)}
mov $8,%eax;mov $7,%edi;xor %esi,%esi;mov $1,%edx;syscall;mov %rax,results+16(%rip)
${send(7,0x1000000,24)}
${send(3,1,32)}
mov $8,%eax;mov $3,%edi;xor %esi,%esi;mov $1,%edx;syscall;mov %rax,results+40(%rip)
${send(63,1,48)}
mov $40,%eax;mov $3,%edi;mov $7,%esi;xor %edx,%edx;mov $1,%r10d;syscall;mov %rax,results+56(%rip)
${print('results',64)}
${finish}
bad:mov $99,%edi;${halt}`,'.data\nname:.asciz "input"\nresults:.zero 64'));
  const directory=mkdtempSync(join(tmpdir(),'sods-sendfile-'));
  try {
    writeFileSync(join(directory,'input'),'abcdef');
    const native=spawnSync(f.file,[],{cwd:directory,env:{},timeout:2000});
    assert.ifError(native.error);assert.equal(native.signal,null);assert.equal(native.status,37);assert.equal(native.stderr.length,0);
    assert.equal(native.stdout.subarray(0,6).toString(),'abcdef');
    [0,3,3,3,0,6,-9,-9].forEach((v,i)=>assert.equal(native.stdout.readBigInt64LE(6+8*i),BigInt(v)));
    const bytes=Uint8Array.from(Buffer.from('abcdef')),image=translate(f.elf,{files:[{path:'/input',bytes}]});bytes.fill(0);
    for(let owner=0;owner<2;owner++) {
      const out: Buffer[]=[];assert.equal(await run(image,(fd,b)=>{assert.equal(fd,1);out.push(Buffer.from(b));return b.length;}),37);
      assert.deepEqual(Buffer.concat(out),native.stdout);
    }
  } finally {rmSync(directory,{recursive:true,force:true});}
});

test('sendfile commits only an accepted prefix, keeps shared offsets for zero/error, and refuses explicit offsets',async()=>{
  const calls=Array.from({length:4},(_,i)=>`mov $40,%eax;mov $1,%edi;mov $3,%esi;xor %edx,%edx;mov $4,%r10d;syscall;mov %rax,results+${8*i}(%rip)`).join('\n');
  const f=assemble(guest(`lea name(%rip),%rdi;xor %esi,%esi;mov $2,%eax;syscall
${calls}
mov $8,%eax;mov $3,%edi;xor %esi,%esi;mov $1,%edx;syscall;mov %rax,results+32(%rip)
mov $1,%eax;mov $2,%edi;lea results(%rip),%rsi;mov $40,%edx;syscall
${finish}`,'.data\nname:.asciz "/input"\nresults:.zero 40'));
  const files=[{path:'/input',bytes:Uint8Array.from(Buffer.from('abcdef'))}];
  let callsSeen=0;const results: Buffer[]=[],bytes: Buffer[]=[],offers: string[]=[];
  assert.equal(await run(translate(f.elf,{files}),(fd,b)=>{
    if(fd===2){results.push(Buffer.from(b));return b.length;}
    assert.equal(fd,1);offers.push(Buffer.from(b).toString());const accepted=[2,0,-11,4][callsSeen++];
    if(accepted>0)bytes.push(Buffer.from(b.subarray(0,accepted)));return accepted;
  }),37);
  assert.deepEqual(offers,['abcd','cdef','cdef','cdef']);assert.equal(Buffer.concat(bytes).toString(),'abcdef');
  [2,0,-11,4,6].forEach((v,i)=>assert.equal(Buffer.concat(results).readBigInt64LE(8*i),BigInt(v)));
  const explicit=assemble(guest(`lea name(%rip),%rdi;xor %esi,%esi;mov $2,%eax;syscall
mov $40,%eax;mov $1,%edi;mov $3,%esi;lea offset(%rip),%rdx;mov $4,%r10d;syscall
${finish}`,'.data\nname:.asciz "/input"\noffset:.quad 0'));
  let output=0;await assert.rejects(run(translate(explicit.elf,{files}),(_fd,b)=>{output++;return b.length;}),WebAssembly.RuntimeError);assert.equal(output,0);
});


test('sendfile validates the original signed range before clamping and output FD lookup',async()=>{
  const max=(1n<<63n)-1n;
  // All input offsets are tiny and the source has six bytes. Large counts
  // exercise integer admission only; no allocation is proportional to count.
  const cases=[
    [0,3,1,max,6],[1,3,1,max-1n,5],
    [1,3,1,max,-22],[0,3,1,1n<<63n,-22],[0,3,1,(1n<<64n)-1n,-22],
    [0,3,63,1n<<63n,-22],[1,3,63,max,-22],
    [0,3,63,1n,-9],[6,3,63,0n,-9],
    [6,3,1,max-6n,0],[6,3,1,max-5n,-22],
    [0,3,3,max,-9],[0,3,3,1n<<63n,-22],
    [0,63,1,1n<<63n,-9],[0,1,63,1n<<63n,-9],[0,7,1,4n,4],[0,3,2,2n,2],
  ] as const;
  const code=cases.map(([position,input,output,count],i)=>`
mov $8,%eax;mov $3,%edi;mov $${position},%esi;xor %edx,%edx;syscall;cmp $${position},%rax;jne bad
mov $40,%eax;mov $${output},%edi;mov $${input},%esi;xor %edx,%edx;movabs $${count},%r10;syscall;mov %rax,results+${16*i}(%rip)
mov $8,%eax;mov $7,%edi;xor %esi,%esi;mov $1,%edx;syscall;mov %rax,results+${16*i+8}(%rip)`).join('\n');
  const f=assemble(guest(`lea name(%rip),%rdi;xor %esi,%esi;mov $2,%eax;syscall;cmp $3,%rax;jne bad
mov $33,%eax;mov $3,%edi;mov $7,%esi;syscall;cmp $7,%rax;jne bad
${code}
mov $1,%eax;mov $2,%edi;lea results(%rip),%rsi;mov $${16*cases.length},%edx;syscall
${finish}
bad:mov $99,%edi;${halt}`,`.data\nname:.asciz "input"\nresults:.zero ${16*cases.length}`));
  const directory=mkdtempSync(join(tmpdir(),'sods-sendfile-range-'));
  try {
    writeFileSync(join(directory,'input'),'abcdef');
    // Node's stdio sockets are bidirectional. The declared guest streams,
    // like the original descriptor oracle, are three real one-way pipes.
    const native=spawnSync('python3',['-c',`import sys,subprocess,resource
resource.setrlimit(resource.RLIMIT_NOFILE,(64,64))
p=subprocess.run([sys.argv[1]],cwd=sys.argv[2],env={},input=b'',stdout=subprocess.PIPE,stderr=subprocess.PIPE)
sys.stdout.buffer.write(p.stdout);sys.stderr.buffer.write(p.stderr);sys.exit(p.returncode)`,f.file,directory],{env:{},timeout:2000});
    assert.ifError(native.error);assert.equal(native.signal,null);assert.equal(native.status,37);
    assert.equal(native.stdout.toString(),'abcdefbcdefabcd');assert.equal(native.stderr.length,2+16*cases.length);
    assert.equal(native.stderr.subarray(0,2).toString(),'ab');const records=native.stderr.subarray(2);
    cases.forEach(([position,_input,_output,_count,result],i)=>{
      assert.equal(records.readBigInt64LE(16*i),BigInt(result),`case ${i}`);
      assert.equal(records.readBigInt64LE(16*i+8),BigInt(position+Math.max(0,result)));
    });
    const image=translate(f.elf,{files:[{path:'/input',bytes:Uint8Array.from(Buffer.from('abcdef'))}]});
    for(let owner=0;owner<2;owner++) {
      const out: [Buffer[],Buffer[]]=[[],[]];
      assert.equal(await run(image,(fd,b)=>{assert(fd===1||fd===2);out[fd-1].push(Buffer.from(b));return b.length;}),37);
      assert.deepEqual(Buffer.concat(out[0]),native.stdout);assert.deepEqual(Buffer.concat(out[1]),native.stderr);
    }
  } finally {rmSync(directory,{recursive:true,force:true});}
});
