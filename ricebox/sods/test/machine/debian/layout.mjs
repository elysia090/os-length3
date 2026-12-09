// Optional: inspect the real Sods boot handoff before executing any guest
// instruction. The independent hardware shell receipt is a different test.
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {join} from 'node:path';
import {openMachine} from '../../../src/machine/cpu/index.mjs';

const pin=JSON.parse(readFileSync(new URL('./pin.json',import.meta.url)));
const folder=process.argv[2], b=pin.board;
function original(name){
  const data=readFileSync(join(folder,name)),[size,digest]=pin.sources[name];
  assert.equal(data.byteLength,size,name);
  assert.equal(createHash('sha256').update(data).digest('hex'),digest,name);
  return data;
}
const image=original('linux'),initrd=original('initrd.gz'),commandLine=Buffer.from(pin.commandLine,'ascii');
const wasm=readFileSync(process.env.MACHINE_CPU), create=await openMachine(wasm);
const m=create({profile:b.profile,frames:b.frames,physicalBits:b.physicalBits,linux:{image,initrd,commandLine}});
const physical=(address,n)=>Buffer.from(Array.from({length:n},(_,i)=>m.physical8(BigInt(address+i))));
assert.equal(m.readGpr(6),BigInt(b.zeroPage)); // Linux boot protocol: ESI
assert.equal(m.table(0,0),BigInt(b.gdt));
const bp=physical(b.zeroPage,0x310);
assert.deepEqual([bp.readUInt32LE(0x214),bp.readUInt32LE(0x218),bp.readUInt32LE(0x21c),bp.readUInt32LE(0x228)],
                 [b.entry,b.initrdAt,initrd.length,b.commandLineAt]);
assert.equal(bp[0x1e8],b.memoryMap.length);
for(let i=0;i<b.memoryMap.length;i++){
  const p=0x2d0+i*20;
  assert.deepEqual([Number(bp.readBigUInt64LE(p)),Number(bp.readBigUInt64LE(p+8)),bp.readUInt32LE(p+16)],b.memoryMap[i]);
}
assert.deepEqual(physical(b.commandLineAt,commandLine.length+1),Buffer.concat([commandLine,Buffer.from([0])]));
for(const [addr,data] of [[b.entry,image.subarray(b.protectedFileOffset,b.protectedFileOffset+b.protectedBytes)],[b.initrdAt,initrd]]){
  for(const off of [0,Math.floor(data.length/2),data.length-32])
    assert.deepEqual(physical(addr+off,32),data.subarray(off,off+32));
}
assert.equal(m.work().decoded,0n);
assert.equal(m.work().emitted,0n);
console.log(JSON.stringify({stage:'Sods pre-execution handoff; no kernel instruction executed',
  compiler:createHash('sha256').update(wasm).digest('hex'),kernel:pin.sources.linux[1],initrd:pin.sources['initrd.gz'][1],
  bootParams:b.zeroPage,entry:b.entry,initrdAt:b.initrdAt,ramBytes:b.frames*b.page,observedSourceWindows:6}));
