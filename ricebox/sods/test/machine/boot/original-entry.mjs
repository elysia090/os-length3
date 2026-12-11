// Optional receipt on an unmodified upstream-distributed Linux bzImage. It
// does not count a decompressed kernel, an initramfs, an OS boot or a shell.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {createHash} from 'node:crypto';
import {input,make,real,state} from './input.mjs';
const image=readFileSync(process.argv[2]),sha=createHash('sha256').update(image).digest('hex');
assert.equal(sha,'14159c607ad9762133db41e479dafecde1d6a5fe715a8d65d292a3262e4b6bed','the selected original kernel bytes are required');
const p=input(image,Buffer.alloc(0),Buffer.from('console=ttyS0')),frames=20480;
const rows=real(p,frames,'step',[32]).map(x=>x.split(' ').map(w=>BigInt('0x'+w)));
const m=await make(p,frames),start=image.readBigUInt64LE(0x258);
assert.deepEqual([start,...state(m)],rows[0]);
const first=rows.findIndex((r,i)=>i&&r[15]!==rows[0][15]);
assert.ok(first>2&&rows[first][18]!==rows[0][18],'genuine kernel has reloaded its own CS and GDT');
let matches=0,idx=0,shadow=0;
const code=((image[0x1f1]||4)+1)*512;
for(let call=0;call<40&&idx<first;call++){
 const r=await m.run({maxUnits:1});assert.equal(r.status,'budget');
 const n=rows.slice(idx+1,first+1).findIndex(row=>row[0]===r.ip);
 if(n<0){
   // x86 suppresses single-step after MOV SS until the following instruction.
   // This exact intermediate boundary is not observed by KVM single-stepping.
   const prev=rows[idx][0],off=code+Number(prev-start);
   assert.equal(r.ip,prev+2n);assert.deepEqual([...image.subarray(off,off+2)],[0x8e,0xd0]);
   assert.ok(rows[idx+1][0]>r.ip);assert.equal(++shadow,1);continue;
 }
 idx+=n+1;assert.deepEqual([r.ip,...state(m)],rows[idx]);matches++;
}
assert.equal(idx,first);assert.equal(shadow,1);assert.ok(matches>=5);
const ownTables={guestCS:m.segment(1,0).toString(16),guestGDT:m.table(0,0).toString(16),guestIP:rows[first][0].toString(16)};
const limited=real(p,frames,'limited-halt',[0])[1].split(' ').map(w=>BigInt('0x'+w));
const end=await m.run({maxUnits:2048});
assert.equal(end.status,'halt');assert.deepEqual([end.ip,...state(m)],limited);
const off=code+Number(end.ip-start);
assert.deepEqual([...image.subarray(off-1,off+2)],[0xf4,0xeb,0xfd]); // actual HLT; JMP back
assert.equal(m.readGpr(0),1n);assert.equal(m.readGpr(2),0x07008101n);
console.log(JSON.stringify({artifact:sha,entry:start.toString(16),hardwareObservedBoundariesToGuestCS:first,unobservedMovSSShadow:shadow,matchedWholeRegisterBoundaries:matches,
   ...ownTables,limitedGuestCpuHalt:end.ip.toString(16),featureGate:"CPUID.1:EDX required 07008161, provided 00000060: verified guest decline",
   pending:'decompression, Linux boot, initramfs and shell were not tested here'}));
