// Drive the released JS loader, never a duplicate loader or an emulated guest on the host.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {pathToFileURL} from 'node:url';
import test from 'node:test';
const {openMachine} = await import(pathToFileURL(process.env.MACHINE_ADAPTER));
const module = await WebAssembly.compile(readFileSync(process.env.MACHINE_WASM));
const create = await openMachine(module);
const ip = 0x100;
function seeded(code, {entry=ip, size=4096, bootArgument=37}={}) {
  const ram = new Uint8Array(size); ram.set(code, entry);
  const machine = create({frames:size/4096, physicalBits:39, entry:BigInt(entry), bootArgument, ram});
  return {machine, ram};
}
const regs = m => Array.from({length:8}, (_, i) => m.readGpr(i));
function result(r, status, units, pc, vector=0) {
  assert.deepEqual(r, {status, units, ip:BigInt(pc), vector, error:0});
}
function raw(bytes, entry=ip) {
  const e = new WebAssembly.Instance(module).exports;
  assert.equal(e.initPhysical(1,39),1);
  const p=e.seedRange(BigInt(entry),bytes.length); assert.ok(p);
  new Uint8Array(e.memory.buffer,p,bytes.length).set(bytes);
  assert.equal(e.boot32(BigInt(entry),37),1);
  assert.equal(e.bindUnitTable(e.__indirect_function_table.grow(e.unitCapacity())),1); return e;
}
test('private flat boot, protected mode, no host imports or borrowed guest RAM', async () => {
  assert.deepEqual(WebAssembly.Module.imports(module),[]);
  const {machine:a,ram}=seeded([0xf4]); const {machine:b}=seeded([0xf4],{bootArgument:73});
  assert.equal(a.mode(),32); assert.equal(a.control(0),0x11n); assert.equal(a.clock(),null);
  assert.equal(a.physical8(4096n),-5); assert.equal(a.physical8(1n<<32n),-5);
  assert.equal(a.devices,null); assert.equal(a.readFlags(),2n); assert.deepEqual(regs(a),[0n,0n,0n,0n,0n,0n,37n,0n]);
  ram[ip]=0xfa; result(await a.run(),'halt',1,ip+1); assert.equal(a.physical8(BigInt(ip)),0xf4);
  assert.equal(b.readGpr(6),73n); result(await b.run(),'halt',1,ip+1);
  const work=a.work(); assert.equal(work.decoded,1n); assert.equal(work.dispatches,1n);
  for (const [key,n] of Object.entries(work)) if (!['decoded','dispatches'].includes(key)) assert.equal(n,0n,key);

});
test('public zero budget is rejected; raw zero never fetches, retires, or touches seeded state', async () => {
  const {machine:m}=seeded([0x90,0xf4]); await assert.rejects(m.run({maxUnits:0}),RangeError);
  result(await m.run({maxUnits:1}),'budget',1,ip+1);
  const e=raw([0x90,0xf4]); assert.equal(e.dispatchUnits(0),0);
  assert.equal(e.dispatchCalls(),0n); assert.equal(e.instructionsDecoded(),0n); assert.equal(e.instructionsRetired(),0n);
  assert.equal(e.readRip(),BigInt(ip)); assert.equal(e.readFlags(),2n);
  assert.equal(e.dispatchUnits(1),1); assert.equal(e.instructionsRetired(),1n);
  assert.equal(e.dispatchUnits(1),1); assert.equal(e.instructionsRetired(),2n); assert.equal(e.cpuStatus(),1);
  assert.equal(e.dispatchUnits(1),0);
});
test('STI arms once; an actual successor retires before window; polling and one-unit edges', async () => {
  const {machine:m}=seeded([0xfa,0xfb,0xbb,37,0,0,0,0xbb,73,0,0,0,0xf4]);
  const one={maxUnits:1,untilInterruptible:true};
  result(await m.run(one),'budget',1,ip+1);
  result(await m.run(one),'budget',1,ip+2); assert.ok(m.readFlags()&512n); assert.equal(m.readGpr(3),0n);
  result(await m.run(one),'interrupt-window',1,ip+7); assert.equal(m.readGpr(3),37n);
  result(await m.run(one),'interrupt-window',0,ip+7); assert.equal(m.readGpr(3),37n);
  result(await m.run({maxUnits:1}),'budget',1,ip+12); assert.equal(m.readGpr(3),73n);
  result(await m.run(),'halt',1,ip+13); result(await m.run(),'halt',0,ip+13);
});
test('non-nesting STI and a masking CLI exercise both one-successor boundaries', async () => {
  const {machine:a}=seeded([0xfb,0xfb,0x90,0xf4]); result(await a.run({untilInterruptible:true}),'interrupt-window',2,ip+2);
  result(await a.run(),'halt',2,ip+4);
  const {machine:b}=seeded([0xfb,0xfa,0x90,0xf4]); result(await b.run({untilInterruptible:true}),'halt',4,ip+4);
  assert.equal(b.readFlags()&512n,0n);
  const {machine:c}=seeded([0xfb,0xf4]); result(await c.run({untilInterruptible:true}),'halt',2,ip+2);
});
test('32-bit INC, DEC, flags, conditional branches, guest RAM stores/loads', async () => {
  // DEC and INC are one-byte instructions in this mode. Skipped bytes are never executed.
  const {machine:m}=seeded([0xb8,255,255,255,255,0x40,0x75,2,0x74,2,0x0f,0x0b,
                           0x48,0xa3,0xf0,3,0,0,0xb8,1,0,0,0,0xa1,0xf0,3,0,0,0xf4]);
  result(await m.run(),'halt',9,ip+29); assert.equal(m.readGpr(0),0xffff_ffffn);
  assert.deepEqual([0,1,2,3].map(i=>m.physical8(BigInt(0x3f0+i))),[255,255,255,255]);
});
test('legal unsupported and invalid UD2 stay distinct; neither retires its instruction', async () => {
  const unsupported=[0x90,0xc1,0xc0,1,0xf4]; // ROL EAX,1 is legal but not enabled
  const {machine:m}=seeded(unsupported); result(await m.run(),'unsupported',1,ip+1);
  result(await m.run(),'unsupported',0,ip+1);
  const e=raw([0x90,0x0f,0x0b]); assert.equal(e.dispatchUnits(4),2);
  assert.equal(e.instructionsRetired(),1n); assert.equal(e.cpuStatus(),2); assert.equal(e.cpuVector(),6);
  assert.equal(e.readRip(),BigInt(ip+1)); assert.equal(e.readGpr(6),37n);
});
test('incomplete fetch and a partially addressable dword store never become a page fault or partial write', async () => {
  const {machine:a}=seeded([0xb8],{entry:4095}); result(await a.run(),'bus',0,4095);
  const code=[0xb8,0x78,0x56,0x34,0x12,0xa3,0xfe,0x0f,0,0,0xf4];
  const {machine:b}=seeded(code); result(await b.run(),'bus',2,ip+5); assert.equal(b.readGpr(0),0x12345678n);
  assert.equal(b.physical8(4094n),0); assert.equal(b.physical8(4095n),0);
  const e=raw(code); e.dispatchUnits(10); assert.equal(e.instructionsRetired(),1n);
});
test('unimplemented hardware profiles are declined, not silently backed by host time', () => {
  const options={entry:0n,physicalBits:39,frames:1,ram:new Uint8Array()};
  assert.throws(()=>create({...options,legacyClock:true}),/clock not initialized/);
  assert.throws(()=>create({...options,serial:true}),/serial not initialized/);
  assert.throws(()=>create({...options,profile:'ram-uart-pc-v1'}),/does not provide/);
});
const flatSegments = [[16n,0n,0xffff_ffffn,0xc093n],[8n,0n,0xffff_ffffn,0xc09bn],
                      ...Array.from({length:4},()=>[16n,0n,0xffff_ffffn,0xc093n])];
function descriptors(seg,table,task) {
  return {
    segments:Array.from({length:6},(_,i)=>Array.from({length:4},(_,f)=>seg(i,f))),
    tables:[0,1].map(i=>[table(i,0),table(i,1)]), task:[0,1,2,3].map(task),
  };
}
test('public flat segment, table and task register inspection is real and stable; an unimplemented LGDT does not modify it', async () => {
  const {machine:m}=seeded([0x90,0x0f,0x01,0x15,0,2,0,0]);
  const initial=descriptors(m.segment,m.table,m.task);
  assert.deepEqual(initial,{segments:flatSegments,tables:[[0n,0n],[0n,0n]],task:[0n,0n,0n,0n]});
  assert.equal(m.segment(6,0),0n);assert.equal(m.segment(1,4),0n);assert.equal(m.task(4),0n);
  result(await m.run(),'unsupported',1,ip+1);
  assert.deepEqual(descriptors(m.segment,m.table,m.task),initial);
});
test('physical setup has one init, seed only before boot, and one boot; refusals never modify RAM, CPU or work', () => {
  const e=new WebAssembly.Instance(module).exports;
  assert.equal(e.getPhysical8(0n),-5); assert.equal(e.dispatchUnits(1),0);
  assert.equal(e.seedRange(0n,1),0); assert.equal(e.boot32(9n,71),0);
  assert.equal(e.initPhysical(0,39),0); assert.equal(e.initPhysical(1,39),1);
  assert.equal(e.dispatchUnits(1),0); assert.equal(e.instructionsRetired(),0n);
  const addr=0x300;
  const p=e.seedRange(BigInt(addr),1); assert.ok(p); new Uint8Array(e.memory.buffer,p,1)[0]=0xac;
  assert.equal(e.getPhysical8(BigInt(addr)),0xac);
  assert.equal(e.initPhysical(1,39),0); assert.equal(e.getPhysical8(BigInt(addr)),0xac);
  assert.equal(e.seedRange(4095n,2),0);
  // Invalid 64-bit entry does not consume the valid pre-boot phase either.
  assert.equal(e.boot32(0x1_0000_0000n,73),0);
  const ops=[0xb8,37,0,0,0,0xf4]; const code=e.seedRange(BigInt(ip),ops.length); assert.ok(code);
  new Uint8Array(e.memory.buffer,code,ops.length).set(ops); assert.equal(e.boot32(BigInt(ip),71),1);
  const snapshot=()=>[e.readRip(),e.readFlags(),Array.from({length:16},(_,i)=>e.readGpr(i)),
     e.cpuStatus(),e.cpuError(),e.cpuVector(),e.instructionsRetired(),e.instructionsDecoded(),e.dispatchCalls(),
     e.getPhysical8(BigInt(addr)),...ops.map((_,i)=>e.getPhysical8(BigInt(ip+i))),
     descriptors(e.segmentValue,e.tableValue,e.taskValue)];
  const declines=()=>{
    const before=snapshot();
    assert.equal(e.initPhysical(1,39),0);assert.deepEqual(snapshot(),before);
    assert.equal(e.seedRange(BigInt(addr),1),0);assert.deepEqual(snapshot(),before);
    assert.equal(e.seedRange(BigInt(addr),0),0);assert.deepEqual(snapshot(),before);
    assert.equal(e.boot32(7n,83),0);assert.deepEqual(snapshot(),before);
  };
  declines(); const unbound=snapshot(); assert.equal(e.dispatchUnits(1),0); assert.deepEqual(snapshot(),unbound);
  const base=e.__indirect_function_table.grow(e.unitCapacity());
  assert.equal(e.bindUnitTable(0),0); assert.equal(e.dispatchUnits(1),0); assert.deepEqual(snapshot(),unbound);
  assert.equal(e.bindUnitTable(base),1); assert.equal(e.bindUnitTable(base),0); assert.deepEqual(snapshot(),unbound);
  assert.equal(e.dispatchUnits(1),1); assert.equal(e.readGpr(0),37n); declines();
  assert.equal(e.dispatchUnits(1),1); assert.equal(e.cpuStatus(),1);assert.equal(e.instructionsRetired(),2n);declines();
});

test('an early real table binding alone cannot issue a unit', () => {
  const e=new WebAssembly.Instance(module).exports, b=e.__indirect_function_table.grow(e.unitCapacity());
  assert.equal(e.bindUnitTable(b),1); assert.equal(e.dispatchUnits(4),0);
  assert.equal(e.initPhysical(1,39),1);
  const p=e.seedRange(BigInt(ip),1);new Uint8Array(e.memory.buffer,p,1)[0]=0xf4;
  assert.equal(e.dispatchUnits(4),0); assert.equal(e.instructionsRetired(),0n);
  assert.equal(e.boot32(BigInt(ip),0),1); assert.equal(e.bindUnitTable(b),0);
  assert.equal(e.dispatchUnits(1),1); assert.equal(e.cpuStatus(),1);assert.equal(e.instructionsRetired(),1n);
});
