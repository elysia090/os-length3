import assert from 'node:assert/strict';
import {wasmNumber} from './startup-observation.ts';
import {spawnSync} from 'node:child_process';
import test,{type TestContext} from 'node:test';
import {assemble,guest,halt,translate} from './native-oracle.ts';
import {meterFunction,observeGlobals} from './observe-globals.ts';
import {run} from '../../src/sdk/index.ts';

const id=65534, end='mov $37,%edi; '+halt;
const output=(label: string,length: number)=>'lea '+label+'(%rip),%rsi; mov $'+length+',%edx; mov $1,%edi; mov $1,%eax; syscall;';
const idQueries=[102,107,104,108]; // UID,EUID,GID,EGID, as for the four auxv tags.
const dirs=(base: string)=>'lea '+base+'(%rip),%rdi; lea '+base+'+4(%rip),%rsi; lea '+base+'+8(%rip),%rdx;';
const profileSource=guest('mov (%rsp),%r8; lea 16(%rsp,%r8,8),%r8\nenv: mov (%r8),%rax; add $8,%r8; test %rax,%rax; jne env; xor %r10d,%r10d; lea record(%rip),%r12\n'+
  'aux: mov (%r8),%rcx; mov 8(%r8),%rsi; add $16,%r8; test %rcx,%rcx; je queries; sub $11,%rcx; cmp $3,%rcx; ja aux; inc %r10d; mov %rsi,(%r12,%rcx,8); jmp aux\nqueries: cmp $4,%r10d; jne bad; '+
  idQueries.map((nr,i)=>'movabs $0x1000000'+nr.toString(16)+',%rax; syscall; mov %rax,'+(32+8*i)+'(%r12);').join(' ')+
  dirs('record+64')+'mov $118,%eax; syscall; test %rax,%rax; jne bad; '+dirs('record+76')+'mov $120,%eax; syscall; test %rax,%rax; jne bad; '+
  output('record',88)+end+'\nbad: mov $99,%edi; '+halt,'.data\nrecord:.fill 88,1,0xa5');
const withoutHeaders='ENTRY(_start) PHDRS { x PT_LOAD FLAGS(5); d PT_LOAD FLAGS(6); } SECTIONS { . = 0x402000; .text : { *(.text) } :x . = 0x407000; .data : { *(.data) } :d /DISCARD/ : { *(.note*) } }';
const profiles=[assemble(profileSource),assemble(profileSource,withoutHeaders)];
function mapsProgramHeaders(elf: Buffer) {
  const ph=Number(elf.readBigUInt64LE(32)),size=elf.readUInt16LE(54),count=elf.readUInt16LE(56),end=ph+size*count;
  for(let i=ph;i<end;i+=size){const start=Number(elf.readBigUInt64LE(i+8)),n=Number(elf.readBigUInt64LE(i+32));
    if(elf.readUInt32LE(i)===1&&start<=ph&&end<=start+n)return true;}
  return false;
}
const identity=Buffer.alloc(88);for(let i=0;i<64;i+=8)identity.writeBigUInt64LE(BigInt(id),i);for(let i=64;i<88;i+=4)identity.writeUInt32LE(id,i);
async function capture(f: ReturnType<typeof assemble>){
  const buffers: Buffer[]=[];assert.equal(await run(translate(f.elf),(fd,b)=>{assert.equal(fd,1);buffers.push(Buffer.from(b));return b.length;}),37);
  return Buffer.concat(buffers);
}
function withMappedIDs(t: TestContext,f: ReturnType<typeof assemble>) {
  const r=spawnSync('unshare',['--map-user='+id,'--map-group='+id,'--',f.file],{env:{},timeout:2000});
  const missing=r.error!==undefined && 'code' in r.error && r.error.code==='ENOENT';
  if(missing||(r.status===1&&/Operation not permitted|Permission denied/i.test(r.stderr.toString()))){
    t.skip('this Linux host cannot create the requested private UID/GID mapping');return;
  }
  assert.ifError(r.error);assert.equal(r.signal,null);assert.equal(r.status,37,r.stderr.toString());return r.stdout;
}

const ranges=(perm: number)=>'ENTRY(_start) PHDRS { x PT_LOAD FLAGS(5); a PT_LOAD FLAGS(6); b PT_LOAD FLAGS('+perm+'); } SECTIONS { . = 0x402000; .text : { *(.text) } :x . = 0x407000; .a : { *(.a) } :a .b : { *(.b) } :b }';
const region='.section .a,"aw"\na:.fill 4096,1,0xa5\n.section .b,"aw"\nb:.fill 4096,1,0xa5';
const badHi=0x100407004;
function scenario(perm: number,rows: readonly (readonly number[])[]){
  const program: string[]=[],expected: Buffer[]=[];
  for(const nr of [118,120])for(const coords of rows){
    // The first 16 and the last four bytes in A, plus the first four in B
    // if readable, are witnesses. No observation reads the protected page.
    program.push('movabs $0xa5a5a5a5a5a5a5a5,%rax; mov %rax,a(%rip); mov %rax,a+8(%rip); mov %eax,a+4092(%rip);');
    if(perm===6)program.push('mov %eax,b(%rip);');
    const before=Buffer.alloc(4100,0xa5);
    for(const [i,d] of coords.entries()) { const reg=['rdi','rsi','rdx'][i];
      program.push('movabs $0x'+(d===badHi?d:(0x407000+d)).toString(16)+',%'+reg+';');}
    program.push('movabs $0x1000000'+nr.toString(16)+',%rax; syscall; mov %rax,a+64(%rip);',output('a+64',8),output('a',16),output('a+4092',4));
    if(perm===6)program.push(output('b',4));
    let ret=0;for(const d of coords){if(d===badHi||d+4>(perm===6?4100:4096)){ret=-14;break;}before.writeUInt32LE(id,d);}
    const status=Buffer.alloc(8);status.writeBigInt64LE(BigInt(ret));expected.push(status,before.subarray(0,16),before.subarray(4092,perm===6?4100:4096));
  }
  const f=assemble(guest(program.join(' ')+end,region),ranges(perm));
  return {f,expected:Buffer.concat(expected)};
}
const examples=[scenario(0,[[4,8,12],[4,4,4],[4,5,6],[6,5,4],[4092,4,8],[4093,4,8],[4,4094,12],[4,8,4095],[4,badHi,12]]),
                scenario(6,[[4094,4,8],[8,4095,4],[4,8,4093]])];

test('the entry auxiliary IDs, scalar queries and three full-width saved-ID slots name one guest-owned principal',async()=>{
  assert.deepEqual(profiles.map(f=>mapsProgramHeaders(f.elf)),[true,false]);
  for(const f of profiles)assert.deepEqual(await capture(f),identity);
});
test('ordered UID/GID outputs commit complete words only, including aliases and a writable mapping seam',async()=>{
  for(const {f,expected} of examples)assert.deepEqual(await capture(f),expected);
});
test('the same ELF bytes agree with Linux in a namespace mapped to the same UID and GID',t=>{
  for(const f of profiles){const ids=withMappedIDs(t,f);if(!ids)return;assert.deepEqual(ids,identity);}
  for(const {f,expected} of examples)assert.deepEqual(withMappedIDs(t,f),expected);
});
test('three ordinary result slots use exactly three writable checks; scalar reads need none',async()=>{
  const f=assemble(guest('mov $102,%eax; syscall; '+dirs('values')+'mov $118,%eax; syscall; '+end,'.data\nvalues:.zero 12'));
  const bin=meterFunction(translate(f.elf).bytes,[0x7e,0x7e,0x7f],[0x7f]);
  const e=(await WebAssembly.instantiate(observeGlobals(bin,[['count',13]]),{io:{write:()=>assert.fail()}})).instance.exports;
  assert.equal(wasmNumber(e,'run',1,0,1,0n,0n),37);
  assert(e.count instanceof WebAssembly.Global);
  assert.equal(e.count.value,3n);
});
