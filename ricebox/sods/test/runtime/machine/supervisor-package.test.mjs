import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdtemp, readFile, rm, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import test, {after} from 'node:test';

const stage=await mkdtemp(join(tmpdir(),'sods-supervisor-installed.'));
after(()=>rm(stage,{recursive:true,force:true}));
await writeFile(join(stage,'package.json'),'{"type":"module","private":true}\n');
const name='sods-protected-supervisor';
const manifest=JSON.parse(await readFile(new URL('../../../src/machine/supervisor/package.json',import.meta.url),'utf8'));
const packed=resolve(process.env.SODS_PACKAGE_DIR,name+'-'+manifest.version+'.tgz');
execFileSync('npm',['install','--offline','--ignore-scripts','--no-audit','--no-fund','--package-lock=false',packed],{
  cwd:stage,encoding:'utf8',env:{...process.env,npm_config_cache:join(stage,'.npm-cache')},
});
const probe=join(stage,'probe.mjs');
await writeFile(probe,[
  "import * as entry from 'sods-protected-supervisor';",
  "export {entry};",
  "export const cpu = new URL(import.meta.resolve('sods-protected-supervisor/cpu.wasm'));",
  "export const unexported = () => import.meta.resolve('sods-protected-supervisor/machine.mjs');",
].join('\n'));
const {entry,cpu,unexported}=await import(pathToFileURL(probe));
const bytes=await readFile(cpu);
const cpuModule=await WebAssembly.compile(bytes);
const ordinary=await readFile(process.env.MACHINE_WASM);
const create=await entry.openProtectedSupervisor(cpuModule);

const ip=0x100;
const code=[0xfa,0x90,0xb8,37,0,0,0,0xfb,0x40,0x40,0x90,0x90,0xf4];
function options(code,timer,bootArgument=73) {
  const ram=new Uint8Array(512); ram.set(code,ip); ram[400]=0x79;
  return {ram,entry:BigInt(ip),frames:1,physicalBits:39,bootArgument,timer};
}
const point=(offset,now,phase,next)=>({ip:BigInt(ip+offset),now,phase,next});
function expect(got,status,units,retired,state) {
  assert.deepEqual(got,{status,units,retired,...state,vector:0,error:0});
  assert.ok(Object.isFrozen(got));
}

test('local package resolves its own zero-import opt-in CPU and refuses the default capability',async()=>{
  assert.deepEqual(Object.keys(entry),['openProtectedSupervisor']);
  assert.throws(unexported,{code:'ERR_PACKAGE_PATH_NOT_EXPORTED'});
  assert.deepEqual(bytes,await readFile(process.env.MACHINE_SUPERVISOR_WASM));
  assert.deepEqual(WebAssembly.Module.imports(cpuModule),[]);
  await assert.rejects(entry.openProtectedSupervisor(ordinary),/periodic protected supervisor unavailable/);
  const {openMachine}=await import(pathToFileURL(process.env.MACHINE_ADAPTER));
  for(const compiler of [ordinary,bytes]){
    const normal=await openMachine(compiler);
    const {timer,...input}=options([0x40,0xf4],null);
    const old=normal(input);
    assert.equal(old.clock(),null);
    assert.equal(old.devices,null);
    assert.equal(old.snapshot,undefined);
    assert.equal(old.takeNotification,undefined);
    assert.deepEqual(await old.run(),{status:'halt',units:2,ip:BigInt(ip+2),vector:0,error:0});
    assert.equal(old.readGpr(0),1n);
  }
});

test('installed API folds masked deadlines, offers at retired boundaries and resumes once',()=>{
  const base=(1n<<63n)+700n,timer={now:base,first:base+2n,period:3n};
  const o=options(code,timer),g=create(o),other=create(options(code,timer,37));
  o.ram.fill(0); // The public loader owns an independent seed copy.
  assert.ok(Object.isFrozen(g));
  assert.equal(g.physical8(400n),0x79);
  assert.equal(g.physical8(BigInt(ip)),0xfa);
  assert.deepEqual(g.snapshot(),point(0,base,'scheduled',base+2n));
  assert.equal(g.readGpr(6),73n);
  expect(g.run(3),'budget',3,3,point(7,base+3n,'pending',base+5n));
  assert.equal(g.readGpr(0),37n);
  assert.equal(g.cancelTimer(),false);
  assert.equal(g.takeNotification(),null);
  expect(g.run(1),'budget',1,1,point(8,base+4n,'pending',base+5n));
  assert.ok(g.readFlags()&512n);
  expect(g.poll(),'budget',0,0,point(8,base+4n,'pending',base+5n));
  expect(g.run(20),'notification',1,1,point(9,base+5n,'notification',base+8n));
  assert.equal(g.readGpr(0),38n);
  expect(g.run(1),'awaiting-supervisor',0,0,point(9,base+5n,'notification',base+8n));
  expect(g.poll(),'awaiting-supervisor',0,0,point(9,base+5n,'notification',base+8n));
  assert.equal(g.cancelTimer(),false);
  assert.equal(g.takeNotification(),1n);
  assert.equal(g.takeNotification(),null);
  expect(g.run(20),'notification',3,3,point(12,base+8n,'notification',base+11n));
  assert.equal(g.readGpr(0),39n);
  assert.equal(g.takeNotification(),2n);
  expect(g.run(20),'precise-fence',0,0,point(12,base+8n,'scheduled',base+11n));
  assert.equal(g.physical8(BigInt(ip+12)),0xf4); // The not-yet-run HLT stays a fence.
  assert.equal(g.cancelTimer(),true);
  assert.equal(g.cancelTimer(),false);
  expect(g.run(20),'precise-fence',0,0,point(12,base+8n,'idle',null));
  assert.deepEqual(other.snapshot(),point(0,base,'scheduled',base+2n));
  assert.equal(other.readGpr(0),0n);
  assert.equal(other.readGpr(6),37n);
  assert.equal(other.takeNotification(),null);
});

test('timer configuration rejects incompatible options; no wrap or work at clock exhaustion',()=>{
  const m=0xffff_ffff_ffff_ffffn;
  const timer={now:m-2n,first:m-1n,period:2n};
  const o=options([0xfb,0x40,0x40],timer);
  assert.throws(()=>create({...o,profile:'ram-uart-pc-v1'}),/option not available/);
  assert.throws(()=>create({...o,timer:{...timer,period:0n}}),/positive period/);
  assert.throws(()=>create({...o,timer:{...timer,first:timer.now-1n}}),/timer horizon/);
  assert.throws(()=>create({...o,timer:{...timer,first:m+1n}}),/timer horizon/);
  assert.throws(()=>create({...o,timer:{...timer,period:2}}),/positive period/);
  assert.throws(()=>create({...o,timer:{...timer,clock:'host'}}),/option not available/);
  let getter=false;
  assert.throws(()=>create({...o,get timer(){getter=true;return timer;}}),/data options/);
  assert.equal(getter,false);
  const g=create(o);
  assert.throws(()=>g.run(0),/positive unit budget/);
  assert.throws(()=>g.run(1_000_001),/positive unit budget/);
  assert.deepEqual(g.snapshot(),point(0,m-2n,'scheduled',m-1n));
  expect(g.run(3),'notification',2,2,point(2,m,'notification',null));
  assert.equal(g.takeNotification(),1n);
  expect(g.poll(),'budget',0,0,point(2,m,'idle',null));
  expect(g.run(1),'clock-limit',0,0,point(2,m,'idle',null));
  assert.equal(g.readGpr(0),1n);
});

test('the distributed CPU lacks the meter even after real periodic work',()=>{
  const e=new WebAssembly.Instance(cpuModule).exports;
  assert.equal(e.protectedSupervisorAbi(),1);
  assert.ok(e.initPhysical(1,39));
  const ops=[0xfb,0x40,0x40];
  const p=e.seedRange(BigInt(ip),ops.length);
  assert.ok(p); new Uint8Array(e.memory.buffer,p,ops.length).set(ops);
  assert.ok(e.boot32(BigInt(ip),0));
  assert.ok(e.bindUnitTable(e.__indirect_function_table.grow(e.unitCapacity())));
  assert.ok(e.irqBoundaryEnable(0n));
  assert.ok(e.irqBoundaryPeriodic(1n,3n));
  assert.equal(e.irqBoundaryDrive(3),2);
  assert.equal(e.irqBoundaryTake(),1n);
  const field=i=>e.irqBoundaryField(i);
  assert.deepEqual([0,1,2,9,10].map(field),[2n,2n,2n,1n,4n]); // Public execution state, not a meter.
  assert.deepEqual([3,6,7,8,11].map(field),[0n,0n,0n,0n,0n]);
});
