import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {BlockDevice} from '../../execution/block-device.mjs';

const [kernel, provider] = process.argv.slice(2);
if (!kernel || !provider) throw new Error('Usage: node contract.mjs KERNEL VM.WASM');
const [image, raw] = await Promise.all([readFile(kernel), readFile(provider)]);
const memory=new WebAssembly.Memory({initial:64});
const {instance:{exports:vm}}=await WebAssembly.instantiate(raw,{machine:{memory}});
const data=new Uint8Array(memory.buffer), h=0x200000, c=h+4096, t=c+4096, r=t+4096;
const coord=0xe0000n, disk=0x38000000n;
const command=new TextEncoder().encode('rdinit=/init');
const boot=()=> {
  data.set(image.subarray(0,4096),h);data.set(command,c);
  assert.equal(vm.vm_boot_prepare(h,4096,BigInt(image.length),4096n,536870912n,c,command.length),0);
};
boot();
assert.equal(vm.vm_boot_project(coord,t,r),4);
assert(data.subarray(t,t+4096).every(b=>b===255));
assert.equal(vm.vm_boot_block(disk,16777216n),-1);
boot();
assert.equal(vm.vm_boot_block(0x2000n,16777216n),-1);
assert.equal(vm.vm_boot_block(disk+1n,16777216n),-1);
assert.equal(vm.vm_boot_block(disk,513n),-1);
assert.equal(vm.vm_boot_block(disk,16777216n),0);
assert.equal(vm.vm_boot_block(disk+4096n,16777216n),-1);
assert.equal(vm.vm_boot_project(0x1000n,t,r),1);
assert.equal(new DataView(memory.buffer,t).getBigUint64(0x70,true),coord);
assert.equal(vm.vm_boot_project(disk,t,r),6);
assert.equal(vm.vm_boot_project(coord,t,r),4);
const rom=data.slice(t,t+4096), view=new DataView(rom.buffer);
const ascii=(at,n)=>new TextDecoder().decode(rom.subarray(at,at+n));
const sum=(at,n)=>rom.subarray(at,at+n).reduce((a,b)=>a+b,0)&255;
assert.equal(ascii(0,8),'RSD PTR ');assert.equal(sum(0,20),0);assert.equal(sum(0,36),0);
const xsdt=Number(view.getBigUint64(24,true)-coord);
assert.equal(ascii(xsdt,4),'XSDT');assert.equal(sum(xsdt,44),0);
const fadt=Number(view.getBigUint64(xsdt+36,true)-coord);
assert.equal(ascii(fadt,4),'FACP');assert.equal(sum(fadt,276),0);
assert.equal(view.getUint32(fadt+112,true),0x70);
assert.equal(view.getUint16(fadt+46,true),9);
assert.equal(view.getUint32(fadt+56,true),0xb000);
assert.equal(view.getUint32(fadt+64,true),0xb004);
assert.equal(vm.vm_boot_project(0x9f000n,t,r),1);
assert.equal(new TextDecoder().decode(data.subarray(t,t+4)),"FACS");
const dsdt=Number(view.getBigUint64(fadt+140,true)-coord);
assert.equal(ascii(dsdt,4),'DSDT');assert.equal(sum(dsdt,96),0);
assert.equal(view.getUint32(dsdt+36+47,true),Number(disk));
assert.equal(view.getUint32(dsdt+36+51,true),4096);
assert.equal(view.getUint16(dsdt+36+56,true),1<<11);
assert.equal(vm.vm_boot_project(coord+4096n,t,r),4);
assert(data.subarray(t,t+4096).every(b=>b===255));
console.log('Actual C/Wasm boot: RSDP/XSDT/FADT/DSDT links + checksums; one exact device; ROM and grant negatives.');

const mem = new WebAssembly.Memory({initial:1,maximum:3});
const observations=[];
let op=5, extent=0, offset=0n, succeed;
const backend={bytes:4096,read:async()=>new Uint8Array(1),write:async()=>{},
  flush:()=>new Promise(ok=>{succeed=ok;}),close:async()=>{observations.push('closed');}};
const A=new BlockDevice({identity:[1n,2n,3n,4n],generation:11n,volume:backend});
const hooks={
 vm_block_grant(at){
   const view=new DataView(mem.buffer,at,96);
   assert.equal(view.getBigUint64(40,true),11n);
   assert.equal(view.getBigUint64(72,true),4096n);
   return 0;
 },
 vm_block_request(at){new Uint8Array(mem.buffer,at,72).fill(123);return op;},
 vm_block_offset:()=>offset,vm_block_extent:()=>extent,vm_block_payload:()=>0x3000,
 vm_block_reply(ticket,payload,count,error){
   assert(new Uint8Array(mem.buffer,ticket,72).every(x=>x===123));
   observations.push([count,error]); return 0;
 },
};
A.attach({vm:hooks,memory:mem,scratch:0x1000,generation:11n});
const flushing=A.handle(50n);
assert.deepEqual(observations,[]);
assert.throws(()=>A.close(),/pending/);
mem.grow(1);
succeed();await flushing;
assert.deepEqual(observations,[[0,0]]);
backend.flush=async()=>{throw new Error('failed durability');};
await A.handle(50n);
op=1;extent=512;await A.handle(50n);
assert.deepEqual(observations,[[0,0],[0,1],[0,1]]);
offset=8192n;await assert.rejects(A.handle(50n),/extent/);
await assert.rejects(A.handle(42n),/one pending C block/);
await Promise.all([A.close(),A.close()]);
assert.deepEqual(observations,[[0,0],[0,1],[0,1],'closed']);
console.log('Host block ticket witness: waits for real flush, survives growing memory; IOERR on failed flush/short read; range and close guards.');
