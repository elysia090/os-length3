import test from 'node:test';import assert from 'node:assert/strict';
import {compiler,fixture} from './fixture.mjs';
import {openMachine} from '../../../src/machine/cpu/index.mjs';
import {profile,board,traffic,unowned} from './board-cases.mjs';
const make=await openMachine(compiler),f=fixture('board');
test('select one real RAM/serial board; reject extra controllers and invalid configurations before consuming RAM',()=>{
  for(const extra of [{disk:new Uint8Array(512)},{pci:true},{blockDevice:{}},{serial:false},{legacyClock:true},
    {pageSource:{first:32,count:1,sectors:8}},{profile:'disk-pc-v1'}]){
    let seeds=0;
    assert.throws(()=>make({profile,get ram(){seeds++;throw Error('read before board admission');},...extra}),/option|profile|page source/);
    assert.equal(seeds,0);
  }
  const anonymous=make({frames:256,physicalBits:39,entry:f.syms.ram_payload,ram:f.ram});
  assert.equal(anonymous.profile,undefined);assert.equal(anonymous.clock(),null);assert.equal(anonymous.devices,null);
});
test('named admission cannot silently obtain a partial board configuration from class prototypes',async()=>{
  let seeds=0,extras=0;
  class Base {get profile(){return profile;}get frames(){return 256;}get physicalBits(){return 39;}
    get entry(){return f.syms.boot_read;}get ram(){seeds++;return f.ram;}}
  class WithDisk extends Base {get disk(){extras++;return {};}}
  class WithoutSerial extends Base {get serial(){extras++;return false;}}
  for(const cfg of [new Base(),new WithDisk(),new WithoutSerial()])assert.throws(()=>make(cfg),/option record/);
  class Source{get first(){return 32;}get count(){return 1;}get blockSize(){extras++;return 512;}}
  assert.throws(()=>make({profile,frames:256,physicalBits:39,entry:f.syms.boot_read,
    get ram(){seeds++;return f.ram;},pageSource:new Source()}),/option record/);
  assert.equal(seeds,0);assert.equal(extras,0);
  const own=x=>Object.assign(Object.create(null),x);
  const m=make(own({profile,frames:256,physicalBits:39,entry:f.syms.data_read,bootArgument:0x20000,
      ram:f.ram.subarray(0,0x20000),pageSource:own({first:32,count:1})}));
  const r=await m.run();assert.equal(r.request.kind,'physical-page');assert.equal(r.request.frame,32);
  class Anonymous extends Base {get profile(){return undefined;}get entry(){return f.syms.ram_payload;}}
  assert.equal((await make(new Anonymous()).run()).status,'halt');assert.equal(seeds,1);
});
test('complete 16-bit installed I/O decode, not a table detached from guest execution',()=>{
  const m=board(make,f,'ram_payload');assert.ok(Object.isFrozen(m.profile));assert.equal(m.profile.name,profile);
  assert.equal(m.profile.ramBytes,256*4096);const before=[m.clock(),m.work()];
  const ports=new Map([[0x20,'pic'],[0x21,'pic'],[0xa0,'pic'],[0xa1,'pic'],[0x40,'pit'],[0x43,'pit']]);
  for(let p=0x3f8;p<=0x3ff;p++)ports.set(p,'com1');
  for(let p=0;p<65536;p++)assert.equal(m.profile.portOwner(p),ports.get(p)??null,'I/O port '+p);
  for(const p of [-1,65536,1.25,1n,NaN])assert.throws(()=>m.profile.portOwner(p),RangeError);
  assert.deepEqual([m.clock(),m.work()],before);
});
test('guest RAM, two real peripherals and raw COM1 work without a block receipt',async()=>{
  const media=new Uint8Array(4096);media[23]=0xb4;
  const {m,replies,wire,last}=await traffic(make,f,media,0x0d);
  assert.deepEqual(replies,['physical-page','uart-tx','uart-tx']);assert.deepEqual(wire,[0xb4,0x0d]);
  assert.equal(last.status,'halt');assert.equal(last.ip,f.syms.board_halt+1n);assert.equal(m.readGpr(3),13n);
  assert.equal(m.physical8(0x18004n),0x5e);assert.ok(m.clock().nextPitEdge>0&&m.clock().nextPitEdge<=0x1235);
});
test('same normal guest MOV accesses RAM, not an uninstalled disk or MMIO handler',async()=>{
  const source=Buffer.from(f.ram);source.set([0x76,9,20,7,10,89,80,1,29,11,3,71],0xa00f0);
  const a=0xa00f0,expect=((source.readUInt32LE(a)^source.readUInt32LE(a+4))+source.readUInt32LE(a+8))>>>0;
  const m=board(make,f,'ram_payload',a,{ram:source});source.fill(0,a,a+16);
  assert.equal((await m.run()).status,'halt');assert.equal(m.readGpr(0),BigInt(expect));
  assert.equal(Buffer.from(Array.from({length:4},(_,i)=>m.physical8(BigInt(a+12+i)))).readUInt32LE(),expect);
  for(const [label,arg] of [['data_read',0x20000],['data_write',0x20000],['boot_read',0x3ff],['boot_write',0x3ff]]){
    const good=board(make,f,label,arg);assert.equal((await good.run()).status,'halt');
  }
});
test('missing ATA/PCI and MMIO never retire a guest sentinel or issue a storage receipt',async()=>{
  for(const [label,site,a,status] of unowned){
    const m=board(make,f,label,a),r=await m.run();
    assert.equal(r.status,status);assert.equal(r.ip,f.syms[site]);assert.equal(r.request,undefined);assert.equal(r.vector,0);
    assert.equal(m.physical8(0x18000n),0);assert.equal((await m.run()).status,status);
    assert.equal(m.devices.reply({kind:'block-read',sector:0},new Uint8Array(512)),false);
    if(label==='boot_read')assert.equal(m.readGpr(0),0x356c9a42n);
    if(label==='data_read')assert.equal(m.readGpr(3),0x1938c75bn);
  }
});
