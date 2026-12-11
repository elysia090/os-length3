import test from 'node:test';import assert from 'node:assert/strict';
import {openMachine} from '../../../src/machine/cpu/index.mjs';import {compiler,fixture} from './fixture.mjs';
import {serialRun} from './device-cases.mjs';
const make=await openMachine(compiler),f=fixture('device-traffic'),base=32*4096;
const construct=(label='_start',range=2,opts={})=>make({ram:f.ram.subarray(0,base),entry:f.syms[label],
  physicalBits:39,frames:256,pageSource:{first:32,count:range},...opts});
const media=(seed=0)=>Uint8Array.from({length:4096},(_,i)=>(i*97+seed)&255);
const memory=(m,addr,n)=>Array.from({length:n},(_,i)=>m.physical8(BigInt(addr+i)));

test('unavailable source frames never alias zero RAM or cause a request through inspection',async()=>{
  const m=construct('outside',2);
  assert.equal(m.physical8(BigInt(base)),-8);assert.equal(m.physical8(0x1000000n),-5);
  const r=await m.run();assert.equal(r.status,'bus');assert.equal(r.ip,f.syms.outside);assert.equal(r.request,undefined);
  for(const pageSource of [{first:32,count:0},{first:31,count:1},{first:255,count:2},{first:2**32+32,count:1}]){
    assert.throws(()=>construct('outside',2,{pageSource}),RangeError);
  }
  const off=construct('_start',2,{pageSource:null});assert.equal(off.devices,null);
  assert.equal((await off.run()).status,'unsupported'); // no port device silently enabled
});
test('actual instruction fetch waits for just its physical frame before decoding anything',async()=>{
  const m=make({frames:64,physicalBits:39,entry:0x20000n,ram:new Uint8Array(0),pageSource:{first:0,count:64}});
  assert.equal(m.physical8(0n),-8);
  const first=await m.run();assert.equal(first.status,'device');const t=first.request;
  assert.equal(t.kind,'physical-page');assert.equal(t.frame,32);assert.equal(m.work().decoded,0n);
  for(let n=0;n<3;n++)assert.deepEqual((await m.run()).request,t);
  const p=new Uint8Array(4096);
  const at=Number(f.syms.archived);p.set(f.ram.subarray(at,at+6));assert.equal(m.devices.reply(t,p),true);
  p.fill(0);assert.equal((await m.run()).status,'halt');assert.equal(m.readGpr(3),0x77c1e235n);
  assert.equal(m.physical8(0n),-8);assert.equal(m.devices.reply(t,media()),false);
});
test('split scalar does not partially store across a missing page; stale completion cannot rewrite live RAM',async()=>{
  const m=construct('split_store'),a=media(7),b=media(19);
  let r=await m.run();assert.equal(r.status,'device');assert.equal(r.ip,f.syms.split_site);const t=r.request;
  assert.equal(t.frame,32);assert.equal(m.devices.reply(t,a),true);
  r=await m.run();const u=r.request;assert.equal(u.frame,33);assert.equal(r.ip,f.syms.split_site);
  assert.deepEqual(memory(m,base+4094,2),[a[4094],a[4095]]);
  for(const bad of [t,{...u,frame:32},{...u,length:4095},{...u,id:0n},{...u,id:u.id+(1n<<64n)},{...u,frame:u.frame+2**32}]){
    assert.equal(m.devices.reply(bad,b),false);
  }
  for(const bad of [new Uint8Array(4095),new Uint8Array(4097),new Uint16Array(2048),new Uint8Array(new SharedArrayBuffer(4096))]){
    assert.equal(m.devices.reply(u,bad),false);
  }
  const gone=new Uint8Array(4096);structuredClone(gone.buffer,{transfer:[gone.buffer]});
  assert.equal(m.devices.reply(u,gone),false);assert.equal(m.devices.reply(structuredClone(u),b),true);
  assert.equal((await m.run()).status,'halt');assert.deepEqual(memory(m,base+4094,4),[0x32,0x64,0x97,0xa8]);
  assert.equal(m.devices.reply(t,a),false);assert.equal(m.devices.reply(u,b),false);
  assert.deepEqual(memory(m,base+4094,4),[0x32,0x64,0x97,0xa8]);
});
test('REP stops after the last complete element, not at the beginning of the admitted physical span',async()=>{
  const m=construct('rep_pages',2,{legacyClock:true}),lo=media(88),hi=media(29);let r=await m.run();
  assert.equal(r.request.frame,32);assert.equal(m.readGpr(1),7n);assert.equal(m.devices.reply(r.request,lo),true);
  r=await m.run();assert.equal(r.request.frame,33);assert.equal(r.ip,f.syms.rep_site);
  assert.equal(m.readGpr(1),4n);assert.equal(m.readGpr(6),0x21000n);assert.equal(m.readGpr(7),0x18013n);
  assert.deepEqual(memory(m,0x18010,7),[...lo.slice(-3),0,0,0,0]);const ticks=m.clock().ticks;
  assert.equal(m.devices.reply(r.request,hi),true);assert.equal((await m.run()).status,'halt');
  assert.equal(m.clock().ticks-ticks,5n);assert.equal(m.readGpr(1),0n);assert.deepEqual(memory(m,0x18010,7),[...lo.slice(-3),...hi.slice(0,4)]);
});
test('two owners cannot satisfy each other, even at equal sequence/PC; late page, RX or TX cannot advance a fresh run',async()=>{
  const a=construct('_start',1,{serial:true}),b=construct('_start',1,{serial:true});
  const [ra,rb]=await Promise.all([a.run(),b.run()]),ta=ra.request,tb=rb.request;
  assert.equal(ta.id,tb.id);assert.notEqual(ta.owner,tb.owner);const page=media(77),expected=page[23];
  assert.equal(a.devices.reply(tb,page),false);assert.equal(b.devices.reply(ta,page),false);
  const oldRx=a.devices.receiveCredit();assert.equal(a.devices.reply(ta,page),true);
  const xa=(await a.run()).request;assert.equal(xa.byte,expected);assert.equal(a.devices.retire(),true);assert.equal(a.devices.retire(),false);
  assert.equal((await a.run()).status,'retired');assert.equal(a.devices.receiveCredit(),null);
  assert.equal(a.devices.reply(oldRx,66),false);assert.equal(a.devices.reply(xa,true),false);
  assert.equal(b.devices.reply(tb,page),true);const xb=(await b.run()).request,rx=b.devices.receiveCredit();
  assert.equal(xb.byte,expected);assert.equal(b.devices.reply(xa,true),false);assert.equal(b.devices.reply(oldRx,77),false);
  for(const bad of [{...xb,kind:'uart-rx'},{...xb,port:0x2f8},{...xb,byte:expected^1},{...xb,id:xb.id+(1n<<64n)}])
    assert.equal(b.devices.reply(bad,true),false);
  assert.equal(b.devices.reply(rx,256),false);assert.equal(b.devices.reply(rx,-1),false);
  assert.equal(b.devices.reply(rx,0),true);assert.equal(b.devices.reply(rx,255),false);assert.equal(b.devices.receiveCredit(),null);
  assert.equal(b.devices.reply(xb,true),true);assert.equal(b.devices.reply(xb,true),false);
  const echo=(await b.run()).request;assert.equal(echo.byte,0);assert.equal(b.devices.reply(echo,true),true);assert.equal((await b.run()).status,'halt');
});
test('a physical-page wait halfway through a guest IRQ stack frame does not consume the PIC vector or push a word twice',async()=>{
  const m=construct('irq_stack',1,{legacyClock:true}),page=media(38);assert.equal((await m.run()).status,'halt');
  m.setIrqLine(1,true);m.setIrqLine(1,false);
  const r=await m.run();assert.equal(r.status,'device');assert.equal(r.ip,f.syms.irq_returned);assert.equal(r.request.frame,32);
  assert.equal(m.clock().delivered,0n);assert.equal(m.readGpr(4),0x21004n);assert.deepEqual(memory(m,0x21000,4),[2,2,0,0]);
  assert.equal(m.devices.reply(r.request,page),true);const h=await m.run();assert.equal(h.status,'halt');assert.equal(h.ip,f.syms.irq_last+1n);
  assert.equal(m.clock().delivered,1n);assert.equal(m.readGpr(4),0x21004n);assert.equal(m.readGpr(3),73n);assert.equal(m.physical8(0x18000n),1);
  assert.deepEqual(memory(m,0x20ff8,4),[Number(f.syms.irq_returned)&255,Number(f.syms.irq_returned>>8n)&255,1,0]);
  assert.deepEqual(memory(m,0x20ffc,4),[8,0,0,0]);
});
test('cold/warm host budget does not change actual binary-wire values, retirement or ticks',async()=>{
  const a=media(64);const ws=[];
  for(const budget of [1,7,4096]){const v=await serialRun(make,f,a,0x80,{budget,clock:true});
    assert.deepEqual(v.wire,[a[23],0x80]);assert.equal(v.m.readGpr(3),0x80n);
    ws.push([v.m.clock().ticks,v.m.work().decoded,v.m.work().emitted]);
  }
  assert.deepEqual(ws[0],ws[1]);assert.deepEqual(ws[1],ws[2]);
});
test('DLAB and scratch never emit wire bytes; queued and physically drained transmit states differ',async()=>{
  const m=construct('serial_registers',1,{serial:true});const a=(await m.run()).request;
  assert.equal(a.kind,'uart-tx');assert.equal(a.byte,0x31); // no divisor or scratch write reached the wire
  assert.deepEqual([0,4,8,12].map(k=>m.physical8(0x18000n+BigInt(k))),[0x18,0xa6,0xe1,1]);
  const d=m.devices.beginTransmit(a);assert.equal(d.kind,'uart-drain');assert.equal(m.devices.beginTransmit(a),null);
  assert.equal(m.devices.reply(a,true),false);
  const blocked=(await m.run()).request;assert.deepEqual(blocked,d);assert.equal(m.physical8(0x18010n),0x20);
  assert.equal(m.devices.reply({...d,kind:'uart-tx'},true),false);assert.equal(m.devices.reply(d,true),true);
  const b=(await m.run()).request;assert.equal(b.kind,'uart-tx');assert.equal(b.byte,0x32);assert.notEqual(b.id,a.id);
  assert.equal(m.devices.reply(d,true),false);assert.equal(m.devices.reply(b,true),true);assert.equal((await m.run()).status,'halt');
  assert.equal(m.physical8(0x18014n),0x60);
});
test('holding-register-empty alone cannot release a real early-console polling loop',async()=>{
  const m=construct('drain_wait',1,{serial:true}),tx=(await m.run()).request;
  const d=m.devices.beginTransmit(tx);assert.equal(d.byte,0x7e);
  for(const maxUnits of [9,17]){const r=await m.run({maxUnits});assert.equal(r.status,'budget');assert.equal(m.readGpr(3),0n);}
  assert.equal(m.devices.reply(d,true),true);assert.equal((await m.run()).status,'halt');assert.equal(m.readGpr(3),73n);
});
test('two virtual aliases consume one physical page receipt; page-table source misses are not guest page faults',async()=>{
  const alias=construct('paged_alias'),p=media(54);const one=await alias.run();
  assert.equal(one.request.frame,32);assert.equal(alias.devices.reply(one.request,p),true);
  assert.equal((await alias.run()).status,'halt');
  const word=new DataView(p.buffer).getUint32(23,true);assert.equal(alias.readGpr(3),BigInt((word*2)>>>0));
  const m=construct('lazy_tables'),pd=new Uint8Array(4096),pt=new Uint8Array(4096);
  new DataView(pd.buffer).setUint32(0,0x21003,true);new DataView(pt.buffer).setUint32(16*4,0x10003,true);
  for(const [frame,data] of [[32,pd],[33,pt]]){
    const r=await m.run();assert.equal(r.status,'device');assert.equal(r.ip,f.syms.lazy_fetch);assert.equal(r.vector,0);assert.equal(m.control(2),0n);
    assert.equal(r.request.frame,frame);assert.equal(m.devices.reply(r.request,data),true);
  }
  assert.equal((await m.run()).status,'halt');assert.equal(m.readGpr(3),37n);
});
test('arrival on the real UART receive register raises PIC IRQ4 and wakes the guest through its own IDT and IRET',async()=>{
  const m=construct('uart_irq',1,{legacyClock:true,serial:true});let r=await m.run();
  assert.equal(r.status,'halt');assert.equal(r.ip,f.syms.uart_returned);assert.equal(m.clock().delivered,0n);
  assert.throws(()=>m.setIrqLine(4,true),RangeError);
  const t=m.devices.receiveCredit();assert.equal(m.devices.reply(t,0xda),true);assert.equal(m.devices.reply(t,0xdf),false);
  r=await m.run();assert.equal(r.status,'halt');assert.equal(r.ip,f.syms.uart_final+1n);
  assert.deepEqual([0,4,8].map(i=>m.physical8(0x18000n+BigInt(i))),[4,0xda,1]);
  assert.equal(m.readGpr(3),73n);assert.equal(m.readGpr(4),0x1f000n);assert.equal(m.clock().delivered,1n);
});
