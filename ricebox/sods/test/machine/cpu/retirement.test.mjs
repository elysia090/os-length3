import test from 'node:test';
import assert from 'node:assert/strict';
import {openMachine} from '../../../src/machine/cpu/index.mjs';
import {compiler,fixture,args,data} from './fixture.mjs';
import {prefix,unchangedCount,faults,halts,shadows,area,expectedRAM} from './retirement-cases.mjs';
const create=await openMachine(compiler),f=fixture('retirement'),w=fixture('windows');
const start=(f,n)=>create(args(f,f.syms[n]));
const run=async(f,name,opts)=>{const m=start(f,name);return [m,await m.run(opts)];};
test('fault has the original RIP, correct access and CR2; preceding bytes retire, no partial scalar or RMW',async()=>{
  for(const [name,vec,err,cr2] of faults){
    const [m,r]=await run(f,name);
    assert.equal(r.status,'fault',name);assert.equal(r.vector,vec,name);assert.equal(r.error,err,name);
    assert.equal(r.ip,name==='fetch_late'?0x2dfffn:f.syms[name+'_op'],name);assert.equal(m.control(2),BigInt(cr2),name);
    assert.deepEqual(area(m),expectedRAM(f,name),name);
    assert.equal(m.readGpr(0),name==='fetch_late'?42n:prefix,name);
    assert.equal(m.readFlags()&0xcd5n,name==='repeat_back'?0x444n:0x44n,name);
    const saved=[m.readGpr(1),m.readGpr(6),m.readGpr(7)];
    const want={
      scalar_store:[unchangedCount,0x24041n,0x21ffdn],scalar_load:[unchangedCount,0x21ffdn,0x21ff1n],
      scalar_rmw:[unchangedCount,0x24041n,0x21ffdn],scalar_ro:[unchangedCount,0x24041n,0x26020n],
      repeat_store:[6n,0x24041n,0x21ffdn],repeat_back:[6n,0x24041n,0x22ffdn],
      repeat_copy:[6n,0x2404dn,0x21ffdn],repeat_src:[6n,0x21ffdn,0x2312en],
      repeat_both:[9n,0x22000n,0x2a000n],repeat_readonly:[9n,0x24041n,0x26020n],
      source_gp:[9n,1n<<60n,0x22000n],huge_count:[0xfffffffen,0x24041n,0x22000n],
      fetch_late:[unchangedCount,0x24041n,0x21ff1n],bad_src_bus_dst:[3n,0x22000n,0x2c000n]
    }[name];
    assert.deepEqual(saved,want,name);
    assert.equal((await m.run()).units,0,name);
  }
});
test('normal scalar / string results change precisely the right bytes; successful permission work follows spans',async()=>{
  for(const name of [...halts,'alias_fwd']){
    const [m,r]=await run(f,name);assert.equal(r.status,'halt',name);assert.deepEqual(area(m),expectedRAM(f,name),name);
    const work=m.work();
    if(['one','overlap_fwd','overlap_back','alias_fwd','alias_back'].includes(name))
      assert.deepEqual([work.stringGrants,work.stringBatches],[2n,1n],name);
    if(name==='bulk')assert.deepEqual([work.stringGrants,work.stringBatches,m.readGpr(1)],[4n,2n,0n]);
    if(name==='empty32')assert.deepEqual([m.readGpr(1),m.readGpr(6),m.readGpr(7),work.stringGrants],[0n,0x22000n,0x2a000n,0n]);
    if(name==='empty')assert.deepEqual([m.readGpr(1),m.readGpr(6),m.readGpr(7),work.stringGrants],[0n,1n<<60n,0x22000n,0n]);
    if(name==='plain32')assert.deepEqual([m.readGpr(1),m.readGpr(6),m.readGpr(7)],[unchangedCount,0x23005n,0x231efn]);
  }
});
test('a source outside this machine is a bus stop before a later destination fault; no fabricated device',async()=>{
  const [m,r]=await run(f,'bus_src_bad_dst');assert.equal(r.status,'bus');
  assert.deepEqual(area(m),expectedRAM(f,'bus_src_bad_dst'));assert.equal(m.readGpr(1),3n);assert.equal(m.control(2),0n);
});
test('protected successor, repeated shadow and IF written by POPF yield the exact next public IP',async()=>{
  for(const [name,after,bx] of shadows){
    const m=start(w,name),r=await m.run({untilInterruptible:true});
    assert.equal(r.status,'interrupt-window',name);assert.equal(r.ip,w.syms[after],name);
    assert.equal(m.readGpr(3),BigInt(bx),name);assert.ok(m.readFlags()&512n,name);
    const again=await m.run({untilInterruptible:true});
    assert.equal(again.ip,r.ip,name);assert.equal(again.units,0,name);assert.equal((await m.run()).status,'halt',name);
    assert.equal(m.readGpr(3),73n,name);
  }
  const [m,r]=await run(w,'sti_cli',{untilInterruptible:true});assert.equal(r.status,'halt');
  assert.equal(m.readGpr(3),37n);assert.equal(m.readFlags()&512n,0n);
});
test('at an interruptible REP prefix the retired bytes, pointers, count and resume describe the same prefix',async()=>{
  const m=start(w,'sti_rep'),r=await m.run({untilInterruptible:true});assert.equal(r.status,'interrupt-window');
  const n=8192-Number(m.readGpr(1));assert.equal(n,1);assert.equal(r.ip,w.syms.window_rep);assert.equal(m.readGpr(7),0x20000n+BigInt(n));
  const expected=Buffer.from(w.ram.subarray(0x20000,0x22000));expected.fill(0x66,0,n);assert.deepEqual(area(m,0x20000,8192),expected);
  const end=await m.run();assert.equal(end.status,'halt');assert.equal(end.ip,w.syms.after_rep+1n);
  assert.equal(m.readGpr(1),0n);assert.equal(m.readGpr(7),0x22000n);assert.deepEqual(area(m,0x20000,8192),Buffer.alloc(8192,0x66));
});
test('scalar string model does not advertise ERMS, FSRM or an Intel-specific fast-string control',async()=>{
  const [m,r]=await run(f,'string_caps');assert.equal(r.status,'halt');
  const p=data(m);assert.equal(p.readUInt32LE(0),1);assert.equal(p.readUInt32LE(4)&(1<<9),0);assert.equal(p.readUInt32LE(8)&(1<<4),0);
  const [,msr]=await run(f,'no_misc_msr');assert.equal(msr.status,'fault');assert.equal(msr.vector,13);assert.equal(msr.ip,f.syms.no_misc_msr_op);
});
test('zero-truncated address-size, FS source, valid split 8B, reverse 2/8B, and a non-REP store',async()=>{
  const [m,r]=await run(f,'string_widths');assert.equal(r.status,'halt');
  const p=data(m);assert.deepEqual([0,8,16,24,32].map(i=>p.readBigUInt64LE(i)),[0x21015n,0x25013n,0n,0x240ffn,0x20febn]);
  assert.equal(m.readGpr(1),0xda00000000000000n);assert.equal(m.readGpr(7),0x25039n);
  assert.deepEqual(area(m),expectedRAM(f,'string_widths'));
});
test('RMW widths and aliases: model the changing bytes and each defined arithmetic flag',async()=>{
  const [m,r]=await run(f,'alu_widths');assert.equal(r.status,'halt');
  const ram=Buffer.from(f.ram),rows=data(m);ram.writeBigUInt64LE(prefix,0x20800);
  const cases=[[0,2,'+',0x1234n],[2,4,'|',0x12000004n],[3,8,'&',-8n],[2,8,'^',0x76543211n],[8,2,'-',0x51n],[2,8,'cmp',-1n]];
  for(const [i,[off,sz,op,input]] of cases.entries()){
    const pos=0x20ffc+off,bits=BigInt(sz*8),mod=1n<<bits,mask=mod-1n,sign=mod>>1n,b=input&mask;
    let a=0n;for(let j=0;j<sz;j++)a+=BigInt(ram[pos+j])<<(8n*BigInt(j));
    const sub=op==='-'||op==='cmp',logic=['|','&','^'].includes(op);
    const wide=sub?a-b:op==='+'?a+b:op==='|'?a|b:op==='&'?a&b:a^b, v=wide&mask;
    let parity=0n;for(let j=0n;j<8n;j++)parity^=v>>j&1n;
    let flags=(parity?0n:4n)|(v===0n?64n:0n)|(v&sign?128n:0n);
    if(!logic){
      if(wide<0n||wide>=mod)flags|=1n;
      flags|=(a^b^v)&16n;
      if((sub?a^b:~(a^b))&(a^v)&sign)flags|=2048n;
    }
    if(op!=='cmp')for(let j=0;j<sz;j++)ram[pos+j]=Number(v>>BigInt(8*j)&255n);
    assert.equal(rows.readBigUInt64LE(i*8)&(logic?0x8c5n:0x8d5n),flags,'flags for '+op);
  }
  assert.deepEqual(area(m),ram.subarray(0x20000,0x2a000));
});
test('a shadowed fault on the very first REP element precedes any interrupt window',async()=>{
  const [m,r]=await run(f,'sti_fault',{untilInterruptible:true});
  assert.equal(r.status,'fault');assert.equal(r.vector,14);assert.equal(r.error,0);assert.equal(r.ip,f.syms.sti_fault_op);
  assert.equal(m.readGpr(1),3n);assert.deepEqual(area(m),expectedRAM(f,'sti_fault'));
});
