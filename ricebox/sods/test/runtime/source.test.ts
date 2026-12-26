// The witness reads the ELF independently; it observes actual transport calls,
// not just self-reported counters. All successful ELFs are also run by Linux.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {spawnSync} from 'node:child_process';
import {writeFileSync} from 'node:fs';
import vm from 'node:vm';
import {open,openDirect,run} from '../../src/sdk/index.ts';
import {assemble,guest,halt,translator,type Fixture} from './native-oracle.ts';

type Range = [start: number, end: number];
const rows=(b: Buffer)=>Array.from({length:b.readUInt16LE(56)},(_,i)=>{
  const p=Number(b.readBigUInt64LE(32))+56*i;
  return {p,type:b.readUInt32LE(p),flags:b.readUInt32LE(p+4),off:Number(b.readBigUInt64LE(p+8)),
    size:Number(b.readBigUInt64LE(p+32)),mem:Number(b.readBigUInt64LE(p+40))};
});
function union(ranges: Range[]): Range[] {
  const out: Range[]=[];
  for(const [lo,hi]of ranges.filter(([a,b])=>a<b).sort((a,b)=>a[0]-b[0])) {
    const last=out.at(-1); if(last && lo<=last[1])last[1]=Math.max(last[1],hi);else out.push([lo,hi]);
  }
  return out;
}
// Expected physical .set calls, not just set membership. Splitting one large
// legitimate source range into thousands of calls must not pass this witness.
function missing([lo,hi]: Range,seen: Range[]): Range[] {
  const pieces: Range[]=[];
  for(const [a,b] of seen) {
    if(b<=lo)continue;if(a>=hi)break;
    if(lo<a)pieces.push([lo,a]);lo=Math.max(lo,b);
    if(lo>=hi)break;
  }
  if(lo<hi)pieces.push([lo,hi]);return pieces;
}
const bytes=(xs: Range[])=>xs.reduce((n,[a,b])=>n+b-a,0);
function calls<Value>(elf: Uint8Array,fn: () => Value) {
  const saves: Range[]=[],set=Uint8Array.prototype.set;
  try {
    Uint8Array.prototype.set=function(src: ArrayLike<number>,dst?: number){if(ArrayBuffer.isView(src)&&src.buffer===elf.buffer)saves.push([src.byteOffset-elf.byteOffset,src.byteOffset-elf.byteOffset+src.byteLength]);return set.call(this,src,dst)};
    return {value:fn(),saves};
  } finally {Uint8Array.prototype.set=set;}
}
async function verify(f: Fixture,elf=f.elf) {
  writeFileSync(f.file,elf);
  const native=spawnSync(f.file,[],{timeout:2500,killSignal:'SIGKILL'});
  assert.ifError(native.error);assert.equal(native.signal,null);assert.equal(native.status,37);
  const translate=await open(translator),{value:im,saves}=calls(elf,()=>translate(elf));
  const all=rows(elf),loads=all.filter(h=>h.type===1),pr=Number(elf.readBigUInt64LE(32));
  const data=union(loads.map(h=>[h.off,h.off+h.size]));
  const exp=union([[0,64],[pr,pr+56*all.length],...data]);
  const ph: Range=[pr,pr+56*all.length], header: Range[]=[[0,64]], metadata=union([...header,ph]);
  assert.deepEqual(saves,[...header,...missing(ph,header),...data.flatMap(s=>missing(s,metadata))],
    'one call per newly required contiguous range in admission order');
  assert.deepEqual(union(saves),exp);assert.equal(bytes(saves),bytes(exp),'no file byte read twice');
  assert.equal(im.source.transferred,bytes(exp));assert.equal(im.source.headers,all.length);assert.equal(im.source.ranges,data.length);
  assert.equal(im.source.mapped,loads.reduce((n,h)=>n+h.size,0));
  assert.equal(im.source.zero,loads.reduce((n,h)=>n+h.mem-h.size,0));
  assert.equal(await run(im,()=>assert.fail('unexpected output')),37);
  const direct=await openDirect(translator),input=Buffer.from(elf);
  const launch=calls(input,()=>direct(input,()=>assert.fail('unexpected output')));
  input.fill(0);
  assert.equal(await launch.value,native.status);
  assert.deepEqual(launch.saves,saves);
  return im;
}
test('large offset and ignored trailer are not a transfer or memory reservation',async()=>{
  const f=assemble(guest('movzbl value(%rip),%edi; '+halt,'.data\nvalue: .byte 37'));
  const data=rows(f.elf).find(h=>h.type===1&&h.flags===6);
  assert(data, 'expected the writable file-backed row');
  const off=0x180000+(data.off&4095), elf=Buffer.alloc(off+data.size+(2<<20));
  f.elf.copy(elf);f.elf.copy(elf,off,data.off,data.off+data.size);elf[data.off]=99;
  elf.writeBigUInt64LE(BigInt(off),data.p+8);
  const im=await verify(f,elf);
  assert.ok(im.source.transferred<1024);assert.equal(im.source.reserved,im.source.transferred);
  elf[elf.length-1]=91;
  assert.deepEqual((await open(translator))(elf).bytes,im.bytes);
});
test('a genuinely needed load over one MiB, BSS and headers are accounted separately',async()=>{
  const f=assemble(guest('movzbl tail(%rip),%edi; '+halt,'.data\n.space 1048576,19\ntail: .byte 37\n.bss\n.space 4097'));
  const im=await verify(f);
  assert.ok(im.source.mapped>1048576);assert.ok(im.source.zero>=4097);
  const ph=56*rows(f.elf).length;assert.equal(im.source.staged,64+ph);
  assert.equal(im.source.reserved,im.source.transferred);
});
test('two distinct MAP_PRIVATE virtual ranges share immutable source, not guest writes',async()=>{
  const ld='ENTRY(_start) PHDRS{ t PT_LOAD FLAGS(5); a PT_LOAD FLAGS(6); b PT_LOAD FLAGS(6); } SECTIONS{ . = 0x401000; .text : { *(.text) } :t . = 0x410000; .left : { *(.left) } :a . = 0x420000; .right : { *(.right) } :b }';
  const f=assemble(guest('movb $99,left(%rip); movzbl right(%rip),%edi; '+halt,
    '.section .left,"aw"\nleft:.byte 37\n.fill 19,1,8\n.section .right,"aw"\nright:.byte 20\n.fill 19,1,6'),ld);
  const [l,r]=rows(f.elf).filter(h=>h.flags===6);
  f.elf.writeBigUInt64LE(BigInt(l.off),r.p+8);
  const img=await verify(f);assert.equal(img.source.ranges,2);
  assert.equal(img.source.transferred,64+3*56+img.source.mapped-20);
});
test('no caller-owned byte is consulted after admission, even by a later translation',async()=>{
  const f=assemble(guest('mov $5000,%ebx; again: lea late(%rip),%rax; call *%rax; dec %ebx; jnz again; mov %r8d,%edi; '+halt,
    '.text\nlate: mov $37,%r8d; ret'));
  const n=spawnSync(f.file,[],{timeout:1000});assert.ifError(n.error);assert.equal(n.status,37);
  class WithGetters extends Uint8Array {override get buffer(): ArrayBuffer {throw Error('caller getter')} override subarray(): Uint8Array<ArrayBuffer> {throw Error('caller hook')}}
  const raw=new ArrayBuffer(f.elf.length), elf=new WithGetters(raw);elf.set(f.elf);
  const t=await open(translator),image=t(elf);
  new Uint8Array(raw).fill(0);structuredClone(raw,{transfer:[raw]});
  assert.equal(await run(image,()=>assert.fail()),37);assert.ok(image.work.units);
  assert.equal(await run(image,()=>assert.fail()),37);assert.throws(()=>t(elf),TypeError);
  const foreignConstructor: unknown = vm.runInNewContext('SharedArrayBuffer');
  assert(typeof foreignConstructor === 'function', 'foreign realm provides shared memory');
  const foreign: unknown=Reflect.construct(foreignConstructor, [64]);
  assert.equal(Object.prototype.toString.call(foreign), '[object SharedArrayBuffer]');
  for(const memory of [new SharedArrayBuffer(elf.length),foreign as SharedArrayBuffer])
    assert.throws(()=>t(new Uint8Array(memory)),TypeError);
});
test('reject truncated or wrapped metadata before requesting payload data',async()=>{
  const f=assemble(guest('mov $37,%edi; '+halt)),t=await open(translator);
  for(const mode of ['ph64','ph-tail','extended','load64']){
    const e=Buffer.from(f.elf);
    if(mode==='ph64')e.writeBigUInt64LE(0xfffffffffffffff0n,32);
    if(mode==='ph-tail')e.writeBigUInt64LE(BigInt(e.length-13),32);
    if(mode==='extended')e.writeUInt16LE(65535,56);
    if(mode==='load64'){
      const load=rows(e).find(h=>h.type===1);
      assert(load, 'expected the original file-backed row');
      e.writeBigUInt64LE(0xfffffffffffffff0n,load.p+8);
    }
    const {saves}=calls(e,()=>assert.throws(()=>t(e),RangeError));
    assert.equal(bytes(saves),mode==='load64'?64+56*rows(e).length:64);
  }
});
test('mapped metadata does not occupy an extra source page at an exact boundary',async()=>{
  const f=assemble(guest('mov $37,%edi; '+halt),
    'ENTRY(_start) PHDRS{ flat PT_LOAD FILEHDR PHDRS FLAGS(5); } SECTIONS{ . = 0x400000+SIZEOF_HEADERS; .text : { *(.text) } :flat }');
  const elf=Buffer.alloc(65536);f.elf.copy(elf);
  const [h]=rows(elf);elf.writeBigUInt64LE(65536n,h.p+32);elf.writeBigUInt64LE(65536n,h.p+40);
  const im=await verify(f,elf);assert.equal(im.source.mapped,65536);
  assert.equal(im.source.reserved,65536);assert.equal(im.source.staged,120);
});
test('a provably over-budget initializer is rejected before transferring payload',async()=>{
  const f=assemble(guest('mov $37,%edi; '+halt)), t=await open(translator);
  const elf=Buffer.alloc(2<<20);f.elf.copy(elf,0,0,64);
  elf.writeBigUInt64LE(64n,32);elf.writeUInt16LE(4,56);elf.writeBigUInt64LE(0x400400n,24);
  for(let i=0;i<4;++i){
    const h=64+56*i;elf.writeUInt32LE(1,h);elf.writeUInt32LE(i?4:5,h+4);
    elf.writeBigUInt64LE(BigInt(0x400000+i*(2<<20)),h+16);
    elf.writeBigUInt64LE(2n<<20n,h+32);elf.writeBigUInt64LE(2n<<20n,h+40);elf.writeBigUInt64LE(4096n,h+48);
  }
  const {saves}=calls(elf,()=>assert.throws(()=>t(elf),RangeError));
  assert.deepEqual(saves,[[0,64],[64,288]]);
});
