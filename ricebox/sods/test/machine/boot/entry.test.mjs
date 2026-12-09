import test from 'node:test';import assert from 'node:assert/strict';
import {openMachine} from '../../../src/machine/cpu/index.mjs';
import {sample,input,make,read,runImage,compiler} from './input.mjs';
test('real protected handoff, exact setup-header extent, input ownership and backed memory map',async()=>{
 const k=sample(),rd=Buffer.from([17,0,251,7,9]),cmd=Buffer.from('boot'),p=input(k.image,rd,cmd),m=await make(p);
 assert.equal(m.mode(),32);assert.equal(m.control(0),0x11n);assert.equal(m.readFlags(),2n);
 assert.equal(m.segment(1,0),16n);for(const i of [0,2,3])assert.equal(m.segment(i,0),24n);
 assert.deepEqual([m.table(0,0),m.table(0,1),m.readGpr(6)],[0x7000n,31n,0x9000n]);
 for(const i of [3,5,7])assert.equal(m.readGpr(i),0n);
 assert.deepEqual(read(m,0x7010,16).toString('hex'),'ffff0000009bcf00ffff00000093cf00');
 const bp=read(m,0x9000,4096);assert.equal(bp[0],0);assert.equal(bp[0x1f0],0);assert.equal(bp[0x210],255);
 assert.equal(bp[0x26c],0);assert.equal(bp.readUInt32LE(0x214),0x100000);assert.equal(bp[0x1e8],3);
 for(const [i,[a,n,t]] of [[0,0xa0000,1],[0xa0000,0x60000,2],[0x100000,0x300000,1]].entries()){
  const o=0x2d0+20*i;assert.deepEqual([bp.readBigUInt64LE(o),bp.readBigUInt64LE(o+8),bp.readUInt32LE(o+16)],[BigInt(a),BigInt(n),t]);}
 const rp=bp.readUInt32LE(0x218),cp=bp.readUInt32LE(0x228);assert.equal(rp,0x3ff000);assert.equal(bp.readUInt32LE(0x21c),5);
 assert.deepEqual(read(m,0x100000+k.n,17),Buffer.alloc(17));assert.deepEqual(read(m,0x100000,k.n),k.image.subarray(k.at,k.at+k.n));
 rd.fill(42);cmd.fill(42);k.image.fill(42);
 assert.deepEqual(read(m,rp,5),Buffer.from([17,0,251,7,9]));assert.deepEqual(read(m,cp,5),Buffer.from('boot\0'));
});
test('protected kernel hands itself into 64-bit paging, owns real #UD/#PF and IRET, then actual PIC IRQ',async()=>{
 const k=sample(),{m,window,r,observed:b}=await runImage(k);
 assert.equal(window.status,'interrupt-window');assert.equal(window.ip,k.syms.irq_window);assert.equal(r.status,'halt');assert.equal(r.ip,k.syms.final_hlt+1n);
 assert.equal(m.mode(),64);assert.equal(m.segment(1,0),24n);assert.equal(m.readGpr(3),37n);assert.equal(m.clock().delivered,1n);
 assert.equal(b.readUInt32LE(0),0x9000);assert.deepEqual([...b.subarray(4,16)],Array(12).fill(0));assert.equal(b.readUInt32LE(16),16);assert.equal(b.readUInt32LE(20),24);
 assert.equal(b.readUInt32LE(24),0x11);assert.equal(b.readUInt32LE(28),2);
 assert.deepEqual(b.subarray(32,40),Buffer.from([78,111,112,33,84,15,222,253]));
 assert.deepEqual([40,44,48,52].map(o=>b.readUInt32LE(o)),[5,3,0x100000,0x9007]);
 assert.equal(b.readBigUInt64LE(56),k.syms.bad_op);assert.equal(b.readBigUInt64LE(72),0n);
 for(const off of [64,88])assert.ok(b.readBigUInt64LE(off)&0x10000n);
 assert.equal(b.readBigUInt64LE(80),k.syms.failed_read);assert.equal(b.readBigUInt64LE(96),0x450000n);
 assert.equal(b.readUInt32LE(104),0xd6794b1c);assert.equal(b.readBigUInt64LE(112),k.syms.irq_window);
 assert.equal(b.readBigUInt64LE(120)&0x10200n,0x200n);
 assert.deepEqual([136,144].map(o=>b.readBigUInt64LE(o)),[0xff00000000000001n,0x8ffffffffffffff0n]);
 assert.equal(b.readBigUInt64LE(128)&0x8c5n,0x84n); // negative AND, even low-byte parity
 assert.equal(b.readBigUInt64LE(88)&0x8c5n,0x44n); // pre-TEST flags in real fault frame
 assert.equal(b.readBigUInt64LE(152)&0x8c5n,0x44n); // successful read AND gives zero

});
test('32-bit trap gates deliver #UD without error and #GP with actual selector, then IRET resumes',async()=>{
 const k=sample('entry32.S'),m=await make(input(k.image));const r=await m.run(),b=read(m,0x60000,44);
 assert.equal(r.status,'halt');assert.equal(r.ip,k.syms.final_hlt+1n);assert.equal(m.readGpr(3),73n);assert.equal(m.readGpr(4),0x36000n);
 assert.equal(b.readUInt32LE(0),Number(k.syms.probe_ud));assert.equal(b.readUInt32LE(8),0x28);
 assert.equal(b.readUInt32LE(12),Number(k.syms.probe_gp));assert.ok(b.readUInt32LE(4)&0x10000);assert.ok(b.readUInt32LE(16)&0x10000);
 assert.equal(b.readUInt32LE(28)&0x8c5,0x80);assert.equal(b.readUInt32LE(32)&0x8c5,0);
 assert.deepEqual([36,40].map(o=>b.readUInt32LE(o)),[0x3aa0ffff,0xa5508001]);
});
test('physical layout admits exact workspace/initrd ends only; image certification is separate from bounds',async()=>{
 const s=sample(),makeWith=(edit,rd,cmd)=>{const im=Buffer.from(s.image);edit(im);return make(input(im,rd,cmd));};
 for(const f of [x=>x.writeUInt16LE(0,0x1fe),x=>x[0x200]=0x90,x=>x[0x201]=0x20,x=>x[0x201]=0xff,x=>x[0x202]=0,
  x=>x.writeUInt16LE(0x20b,0x206),x=>x[0x211]=0,x=>x[0x236]=0,x=>x[0x23c]=1,x=>x[0x1f1]=128,
  x=>x.writeUInt32LE(0,0x1f4),x=>x.writeUInt32LE(0xffffffff,0x1f4),x=>x.writeUInt32LE(0,0x260),
  x=>x.writeUInt32LE(0x300001,0x260),x=>x.writeUInt32LE(3,0x230),x=>x.writeBigUInt64LE(0x100001n,0x258),
  x=>x.writeBigUInt64LE(1n<<32n,0x258),x=>x.writeUInt32LE(0x11fffe,0x22c)])
    await assert.rejects(makeWith(f),RangeError);
 await makeWith(x=>x.writeUInt32LE(0x300000,0x260),Buffer.alloc(0));
 await assert.rejects(makeWith(x=>x.writeUInt32LE(0x300000,0x260),Buffer.of(1)),RangeError);
 const fit=await makeWith(x=>x.writeUInt32LE(0x120fff,0x22c),Buffer.alloc(4096,9),Buffer.alloc(2047,1));
 assert.equal(read(fit,0x9000+0x218,4).readUInt32LE(),0x120000);assert.equal(fit.physical8(0x120fffn),9);assert.equal(fit.physical8(0x207ffn),0);
 await assert.rejects(makeWith(()=>{},Buffer.alloc(0),Buffer.alloc(2048,65)),RangeError);
 await assert.rejects(makeWith(()=>{},Buffer.alloc(0),Buffer.from([65,0,66])),RangeError);
 const fixed=await makeWith(x=>x[0x234]=0,Buffer.alloc(0),Buffer.alloc(0));assert.equal(read(fixed,0x9218,8).readBigUInt64LE(),0n);
 await assert.rejects(makeWith(x=>{x[0x234]=0;x.writeBigUInt64LE(0x200000n,0x258);}),RangeError);
});
test('arbitrary raw RAM stays distinct; malformed gates and unsupported operations are not guest Linux services',async()=>{
 const k=sample(),mk=await openMachine(compiler),o={profile:'ram-uart-pc-v1',physicalBits:39,frames:1024};
 for(const extra of [{ram:Buffer.alloc(1)},{entry:0n},{bootArgument:0},{pageSource:null}])
  assert.throws(()=>mk({...o,linux:input(k.image),...extra}),TypeError);
 assert.throws(()=>mk({...o,linux:{image:k.image,disk:{} }}),TypeError);
 assert.throws(()=>mk({...o,linux:{image:new Uint8Array(new SharedArrayBuffer(4096))}}),TypeError);
 const small=Buffer.from(k.image);small.set([0x0f,0x0b],k.at);
 const lost=await (await make(input(small))).run();assert.equal(lost.status,'exception-entry');assert.equal(lost.vector,13);assert.equal(lost.ip,0x100000n);
 small.set([0x0f,0x31],k.at);const u=await (await make(input(small))).run();assert.equal(u.status,'unsupported');assert.equal(u.ip,0x100000n);
 const raw=mk({ram:Buffer.from([15,11]),entry:0n,physicalBits:39,frames:1}),x=await raw.run();assert.equal(x.status,'fault');assert.equal(x.vector,6);
});
test('receive just the header window and needed byte spans, even when setup has another legal extent',async()=>{
 const k=sample(),at=8*512,im=new Uint8Array(at+k.n+37);
 im.fill(93);im.set(k.image.subarray(0,k.at));im[0x1f1]=7;im.set(k.image.subarray(k.at,k.at+k.n),at);
 const rd=Uint8Array.from([7,99,5,1]),cmd=Uint8Array.from([65,66,67]),make=await openMachine(compiler);
 const seen=[],sources=new Map([[im.buffer,'kernel'],[rd.buffer,'initrd'],[cmd.buffer,'command']]);
 const orig=Uint8Array.prototype.set;
 function create(){
  seen.length=0;
  Uint8Array.prototype.set=function(source,...rest){
   const name=sources.get(source.buffer);
   if(name)seen.push([name,source.byteOffset,source.byteLength]);
   return orig.call(this,source,...rest);
  };
  try{return make({profile:'ram-uart-pc-v1',frames:1024,physicalBits:39,linux:{image:im,initrd:rd,commandLine:cmd}});}
  finally{Uint8Array.prototype.set=orig;}
 }
 const m=create();
 assert.deepEqual(seen,[['kernel',0x1f1,145],['command',0,3],['kernel',at,k.n],['initrd',0,4]]);
 assert.deepEqual(read(m,0x100000,k.n),k.image.subarray(k.at,k.at+k.n));
 cmd[2]=0;assert.throws(create,RangeError);
 assert.deepEqual(seen,[['kernel',0x1f1,145],['command',0,3]]);
});
test('after enabling LMA a compatibility-mode fault uses a 64-bit gate and returns to compatibility code',async()=>{
 const k=sample('entry-compat.S'),m=await make(input(k.image)),r=await m.run(),b=read(m,0x60000,80);
 assert.equal(r.status,'halt');assert.equal(r.ip,k.syms.final_halt+1n);assert.equal(m.readGpr(3),79n);
 assert.equal(m.mode(),32);assert.equal(m.control(8),0x500n);assert.equal(m.segment(1,0),8n);
 const words=Array.from({length:7},(_,i)=>b.readBigUInt64LE(i*8));
 assert.deepEqual(words,[0x38548n,k.syms.fault_in_compat,8n,0x10086n,0x38579n,32n,24n]);
 assert.deepEqual([b.readUInt32LE(56),b.readUInt32LE(60)],[0x38579,32]);
});
test('IA-32e gate rejects a compatibility handler; truncated image rejects before physical instantiation',async()=>{
 const k=sample('entry-compat.S',['BAD_CODE=1']),r=await (await make(input(k.image))).run();
 assert.deepEqual([r.status,r.ip,r.vector,r.error],['exception-entry',k.syms.fault_in_compat,13,9]);
 const create=await openMachine(compiler),original=WebAssembly.Instance;let count=0;
 WebAssembly.Instance=new Proxy(original,{construct(target,args){count++;return Reflect.construct(target,args);}});
 try{assert.throws(()=>create({profile:'ram-uart-pc-v1',frames:1024,physicalBits:39,linux:{image:new Uint8Array(1)}}),RangeError);}
 finally{WebAssembly.Instance=original;}
 assert.equal(count,0);
});
