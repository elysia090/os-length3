import test from 'node:test';
import assert from 'node:assert/strict';
import {openMachine} from '../../../src/machine/cpu/index.mjs';
import {compiler,fixture,args,data} from './fixture.mjs';
import {create,finish,scenario,cases32,cases64} from './legacy-cases.mjs';

const make=await openMachine(compiler),f=fixture('legacy-irq'),long=fixture('legacy-long');
const raw=(label)=>make({...args(f),entry:f.syms[label],legacyClock:true});
const word=(buf,off)=>buf.readUInt32LE(off);
const byteRange=(m,at,n)=>Buffer.from(Array.from({length:n},(_,i)=>m.physical8(BigInt(at+i))));
for(const [rom,entries] of [[f,cases32],[long,cases64]])for(const c of entries){
  const name=c[0];test('timer/IRQ program: '+name+' has the same state, trace and clock at three work budgets',async()=>{
    const states=[];for(const budget of [1,9,4096]){
      const v=await scenario(make,rom,c,budget),b=v.data,r=v.m;
      states.push([b,v.clocks,r.clock(),r.readFlags(),r.readGpr(4)]);
      if(name==='allowed-port'){
        assert.equal(word(b,40),0xfe);assert.equal(r.clock().delivered,0n);continue;
      }
      if(rom===long){
        const user=name==='outer64',ist=name==='ist64';
        const top=user?0x1da00n:ist?0x1dc00n:0x1de00n;
        assert.equal(b.readBigUInt64LE(0),top-40n);
        assert.equal(b.readBigUInt64LE(8),rom.syms[user?'user_site':'kernel_after']);
        assert.equal(b.readBigUInt64LE(16),user?0x3bn:0x18n);
        assert.equal(b.readBigUInt64LE(24)&0x10200n,512n);
        assert.equal(b.readBigUInt64LE(32),user?0x1fb09n:0x1de0bn);
        assert.equal(b.readBigUInt64LE(40),user?0x33n:16n);
        assert.equal(r.readGpr(4),b.readBigUInt64LE(32));
        assert.equal(b.readBigUInt64LE(56),user?0x1fb09n:0n);continue;
      }
      assert.equal(r.readGpr(4),0x1de00n);
      if(name==='pins'){
        assert.deepEqual([0,4,8,12,16,20,24,28].map(i=>word(b,i)),[1,8,Number(f.syms.pins_after),Number(f.syms.pins_after),2,4,0,1]);
        assert.equal(r.clock().delivered,2n);continue;
      }
      const next={'one-shot':'resumed',rep:'rep_site','rep-before':'rep_site','rep-after':'rep_after',periodic:'periodic_after',mask:'mask_after',shadow:'shadow_after'}[name];
      assert.equal(word(b,4),Number(f.syms[next]));assert.equal(word(b,8),8);
      assert.equal(word(b,12)&0x10200,name==='rep'?0x10200:0x200);
      assert.equal(word(b,16)&0x10200,0);assert.equal(word(b,20),0x1ddf0);
      assert.equal(word(b,24),1);assert.equal(word(b,28),0);
      const interrupts=name==='periodic'?3:1;assert.equal(word(b,0),interrupts);assert.equal(r.clock().delivered,BigInt(interrupts));
      if(name.startsWith('rep')){
        const done=name==='rep'?7:name==='rep-after'?257:0;
        assert.deepEqual([32,36,40,52,56].map(i=>word(b,i)),[257-done,0x20000+done,0x79797979,done?0x79:0,0]);
        assert.equal(r.readGpr(1),0n);assert.equal(r.readGpr(7),0x20101n);
        assert.deepEqual(byteRange(r,0x20000,258),Buffer.concat([Buffer.alloc(257,0x79),Buffer.from([0])]));
        assert.equal(r.work().stringBatches,name==='rep'?2n:1n);
      }
      if(name==='mask')assert.equal(word(b,44),1);
    }
    assert.deepEqual(states[1],states[0]);assert.deepEqual(states[2],states[0]);
  });
}
test('retirement counts instructions/elements, not compilations, failed UD or run chunks',async()=>{
  for(const budget of [1,4096]){
    const m=raw('ticks'),r=await finish(m,budget);
    assert.equal(r.status,'fault');assert.equal(r.vector,6);assert.equal(r.ip,f.syms.ticks_fault);
    // 2 nops, 3 mov, 3 nonempty elements, 1 empty REP, 1 add, no charge for UD2.
    assert.equal(m.clock().ticks,10n);assert.equal(m.readGpr(0),0x5bn);
    const n=raw('batch_cpu');assert.equal((await finish(n,budget)).status,'halt');
    assert.equal(n.clock().ticks,101n);assert.equal(n.readGpr(3),100n);assert.ok(n.work().linked<=4n);
  }
});
test('PIT latches its count, mode 0 keeps counting after terminal without a new IRQ',async()=>{
  for(const [name,count] of [['latch_case',0x1234],['wrap_count',0xfffc]]){
    const m=raw(name);assert.equal((await finish(m,4096)).status,'halt');const b=data(m);
    assert.equal(word(b,0)|(word(b,4)<<8),count);
    if(name==='wrap_count')assert.equal(m.clock().nextPitEdge,null);
  }
});
test('PIC-masked periodic reload is phase preserving across a 2^44-tick advance, zero PIT count means 65536',async()=>{
  const m=raw('rate_reload');await finish(m,4096);
  const q=m.clock().nextPitEdge;assert.ok(q>9&&q<=32);
  m.advanceTicks(BigInt(q-1));assert.equal(m.clock().nextPitEdge,1);
  m.advanceTicks(1n);assert.equal(m.clock().nextPitEdge,9);
  m.advanceTicks(9n*(1n<<44n)+4n);assert.equal(m.clock().nextPitEdge,5);assert.equal(m.clock().delivered,0n);
  const r=await m.run();assert.equal(r.status,'halt');assert.equal(r.units,0);
  const z=raw('zero_pit');await finish(z,4096);assert.equal(z.clock().nextPitEdge,65534);
});
test('clock horizons are bounded, private and atomic; links/read-only calls advance no host time',async()=>{
  const a=raw('masked_halt'),b=raw('masked_halt'),end=(1n<<64n)-1n;
  const running=a.run();assert.throws(()=>a.advanceTicks(1n),/running/);await running;
  assert.equal(a.clock().ticks,2n);assert.equal(b.clock().ticks,0n);
  a.advanceTicks(end-2n);assert.equal(a.clock().ticks,end);
  assert.throws(()=>a.advanceTicks(1n),RangeError);assert.equal(a.clock().ticks,end);
  b.advanceTicks(end-1n);const r=await b.run();assert.equal(r.status,'clock-limit');assert.equal(b.clock().ticks,end);
  assert.throws(()=>a.setIrqLine(0,true),RangeError);assert.throws(()=>a.setIrqLine(2,true),RangeError);
});
test('explicit device boundary: unrelated/wide commands refuse without pretending to service the port',async()=>{
  const usual=make({...args(f),entry:f.syms.unsupported_port});
  assert.equal(usual.clock(),null);assert.throws(()=>usual.advanceTicks(0n),/disabled/);
  for(const [label,ip] of [['unsupported_port','unknown_io'],['unsupported_wide','unsupported_wide'],['unsupported_chip',null],['unsupported_pit',null]]){
    const m=raw(label),r=await m.run();assert.equal(r.status,'unsupported');if(ip)assert.equal(r.ip,f.syms[ip]);
    if(label==='unsupported_port'){assert.equal(m.readGpr(0),0x44556677n);assert.equal(m.clock().ticks,1n);}
  }
  const m=create(make,long,4),r=await m.run();assert.equal(r.status,'fault');assert.equal(r.vector,13);assert.equal(r.error,0);assert.equal(r.ip,long.syms.unauthorized_port);
});

test('timer interrupts at the tenth ADD even when a 32-instruction unit for that PC is already warm',async()=>{
  const observations=[];
  for(const name of ['hot_cold','hot_warm'])for(const budget of [1,4096]){
    const m=create(make,f,f.syms[name]);await finish(m,budget);const d=data(m);
    assert.equal(m.clock().delivered,1n);assert.equal(m.readGpr(3),64n);
    // Writing the count consumes its load pulse; five intervening committed
    // instructions leave ten pulses at the shared ADD head.
    assert.equal(word(d,4),Number(f.syms.hot_body)+10*3);assert.equal(word(d,60),42);
    observations.push({data:d,clock:m.clock()});
  }
  assert.deepEqual(observations[0],observations[1]);assert.deepEqual(observations[2],observations[3]);
  assert.deepEqual(observations[0].data,observations[2].data);
});
test('a repeated serviced periodic cycle reuses the linked handler and does not charge compilation as time',async()=>{
  const m=create(make,f,f.syms.periodic_case);await finish(m,4096);
  const pulse=async()=>{m.advanceTicks(BigInt(m.clock().nextPitEdge));assert.equal((await finish(m,4096)).status,'halt');return [m.clock(),m.work()];};
  const [a,wa]=await pulse(),[b,wb]=await pulse();
  assert.equal(b.ticks-a.ticks,65535n);assert.equal(b.delivered,a.delivered+1n);
  for(const key of ['decoded','emitted','linked'])assert.equal(wb[key],wa[key],key);
  assert.ok(wb.hits>wa.hits);
});

test('ordinary register MOVZX and CPUID do not acquire a clock boundary per instruction',async()=>{
  const N=100,entry=0x10000;
  for(const [op,answer] of [[[0x0f,0xb6,0xd3],52],[[0x0f,0xb7,0xd3],4660],[[0x89,0xda],4660],[[0x0f,0xa2],null]]){
    const ram=new Uint8Array(entry+512);
    ram.set([0xbb,0x34,0x12,0,0,...Array(N).fill(op).flat(),0xf4],entry);
    const results=[];
    for(const legacyClock of [false,true]){
      const m=make({ram,entry:BigInt(entry),physicalBits:39,frames:64,legacyClock}),r=await m.run(),w=m.work();
      assert.equal(r.status,'halt');assert.equal(w.decoded,102n);assert.equal(w.emitted,4n);assert.equal(w.linked,4n);assert.equal(w.dispatches,5n);
      if(legacyClock)assert.equal(m.clock().ticks,102n);
      if(answer!==null)assert.equal(m.readGpr(2),BigInt(answer));
      results.push([0,1,2,3].map(i=>m.readGpr(i)));
    }
    assert.deepEqual(results[1],results[0]);
  }
});
test('a linked register-extension block still stops at the tenth instruction when a timer is actually due',async()=>{
  for(const label of ['extend_warm','extend_cold'])for(const budget of [1,4096]){
    const m=create(make,f,f.syms[label]);await finish(m,budget);assert.equal(m.clock().delivered,1n);
    assert.equal(word(data(m),4),Number(f.syms.extend_body)+10*3);
    assert.equal(m.readGpr(6),0x1234n);
  }
});
test('nonretiring privileged reads and memory MOVZX keep precise PC and do not charge following operations',async()=>{
  for(const [bad,status,vector] of [[[0x0f,0x32],'fault',13],[[0x0f,0x20,0xf8],'fault',6],
                                      [[0x0f,0xb6,0x05,0,0,0x20,0],'bus',0]]){
    const ip=0x10000,ram=new Uint8Array(ip+64);
    ram.set([0xb9,0xff,0x32,0x41,0xc2,0x90,...bad,0xbb,0x37,0,0,0,0xf4],ip);
    const m=make({ram,entry:BigInt(ip),physicalBits:39,frames:64,legacyClock:true}),r=await m.run();
    assert.equal(r.status,status);assert.equal(r.vector,vector);assert.equal(r.ip,BigInt(ip+6));assert.equal(m.readGpr(3),0n);assert.equal(m.clock().ticks,2n);
  }
});
test('an unconfigured port instruction refuses before touching the next present page for its immediate',async()=>{
  const ip=long.syms.admission_io,pte=0x4000n+8n*((ip+1n)>>12n);
  assert.equal(ip&4095n,4095n);
  for(const opcode of [0xe4,0xe6])for(const legacyClock of [false,true]){
    const ram=Buffer.from(long.ram);ram[Number(ip)]=opcode;
    const m=make({...args(long),ram,entry:long.syms.admission_start,legacyClock});
    assert.equal(m.physical8(pte)&0x20,0);
    const r=await m.run();assert.equal(r.status,legacyClock?'halt':'unsupported');
    assert.equal(r.ip,legacyClock?ip+3n:ip);assert.equal(m.physical8(pte)&0x20,legacyClock?0x20:0);
    assert.equal(m.work().walks,legacyClock?2n:1n);
  }
});
