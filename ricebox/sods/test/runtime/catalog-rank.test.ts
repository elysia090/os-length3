import {imageLearning} from './image-observations.ts';
import {mockInstance,wasmMemory,wasmNumber,wasmWord} from './startup-observation.ts';
// Actual embedded Rust metadata Wasm. The CPU keeps its separate hot maps.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {open, run} from '../../src/sdk/index.ts';
import {instantiate} from '../../src/sdk/engine.ts';
import {readCompiler,assemble} from './support.ts';

const compiler=await readCompiler();
const [directory]=WebAssembly.Module.customSections(new WebAssembly.Module(compiler),'sods.directory');
function envelope(index: WebAssembly.Exports,key: number,base?: bigint) {
  const n=wasmNumber(index,'envelope',key,base===undefined?0:1,base??0n);
  assert(n>=31 && n<=4096);
  const bytes=new Uint8Array(wasmMemory(index).buffer,wasmNumber(index,'reply_pointer'),n).slice();
  assert.equal(new TextDecoder().decode(bytes.subarray(0,8)),'SDDIR002');
  const d=new DataView(bytes.buffer);
  assert.equal(d.getUint32(8,true),key);
  assert.equal(d.getBigUint64(12,true),base??0n);
  assert.equal(n,31+d.getUint16(29,true)*13);
  return {bytes,version:d.getBigUint64(20,true),snapshot:d.getUint8(28)===1};
}
function apply(seed: Iterable<[number, number[]]>,cut: ReturnType<typeof envelope>) {
  const table=cut.snapshot?new Map():new Map(seed);
  const view=new DataView(cut.bytes.buffer), seen=new Set();
  for(let at=31;at<cut.bytes.length;at+=13) {
    const i=cut.bytes[at],row=[1,5,9].map(d=>view.getUint32(at+d,true));
    assert(!seen.has(i));seen.add(i);
    if(row.every(n=>n===0))table.delete(i); else table.set(i,row);
  }
  return table;
}
test('retained cuts use slot identities across new lower ranks, tombstone pressure and distant sections',()=>{
  const module=new WebAssembly.Module(directory);
  assert.equal(WebAssembly.Module.imports(module).length,0);
  const e=new WebAssembly.Instance(module).exports;
  for(const section of [0,0x87654,0xffffff]) {
    const truth=new Map<number, number[]>(), pc=(i: number)=>section*256+i;
    function set(i: number,n: number){assert.equal(wasmNumber(e,'observe',pc(i),n,41),1);truth.set(i,[n,41,0]);}
    for(const i of [255,127,0,64,128,63,192,191])set(i,i+1);
    const first=envelope(e,section), firstTruth=new Map(truth);
    assert(first.snapshot);assert.deepEqual(apply([],first),firstTruth);
    const staleStamp=wasmWord(e,'stamp',pc(255));
    for(let n=0;n<256;n++){const i=(255-n)*73&255;set(i,i+501);}
    assert.equal(wasmNumber(e,'associate',pc(255),staleStamp,88),0);
    assert.equal(wasmNumber(e,'associate',pc(255),wasmWord(e,'stamp',pc(255)),88),1);const last=truth.get(255);assert(last);last[2]=88;
    const beforeDeletes=envelope(e,section,first.version);
    assert(!beforeDeletes.snapshot);assert.deepEqual(apply(firstTruth,beforeDeletes),truth);
    for(const i of [255,128,193,0,65,192,64,127,63,1,191,254]) {
      assert.equal(wasmNumber(e,'forget',pc(i)),1);truth.delete(i);
    }
    const after=envelope(e,section,beforeDeletes.version);
    assert(after.snapshot);assert.deepEqual(apply([],after),truth);
    assert.deepEqual(apply([],first),firstTruth);
    const sectionAfter=after.version;
    set(255,50101);
    const delta=envelope(e,section,sectionAfter);
    assert(!delta.snapshot);assert.deepEqual(apply(apply([],after),delta),truth);
  }
});
test('public image reaches the cold store, then 257 warm one-instruction runs do zero shared row operations',async t=>{
  const fixture=await assemble('mov $30000,%ecx\n1:nop\ndec %ecx\njnz 1b\nmov $60,%eax\nmov $37,%edi\nsyscall');
  assert.equal(fixture.native.status,37);
  const opts={argv:['guest'],env:[],randomBytes:new Uint8Array(16)};
  const tally={observe:0,associate:0,stamp:0,envelope:0,forget:0};
  const hook=mockInstance(t,(_module,_imports,instantiate)=>{
    const i=instantiate();
    if(!('envelope' in i.exports))return i;
    const actual=i.exports, watched: Record<string, WebAssembly.ExportValue>={...actual};
    for(const key of ['observe','associate','stamp','envelope','forget'] as const){
      const fn=actual[key];
      assert(typeof fn==='function');
      watched[key]=(...args: (number|bigint)[])=>{tally[key]++;return Reflect.apply(fn,actual,args);};
    }
    return {exports:watched};
  });
  try {
    const image=(await open(compiler))(fixture.bytes);
    assert.equal(await run(image,(_,bytes)=>bytes.length,opts),37);
    assert(tally.observe>0 && tally.envelope>0);
    const owner=instantiate(await image.module(),(_,bytes)=>bytes.length,{},imageLearning(image));
    try{
      owner.start(opts);owner.compileEntries();
      for(let i=0;i<4;i++){
        const r=owner.run(1024);
        if(r.code===6)await owner.compilePending();
        else assert.equal(r.code,0);
      }
      const before={...tally}, work=owner.work();
      for(let i=0;i<257;i++)assert.equal(owner.run(1).code,0);
      assert.deepEqual(tally,before);
      assert.equal(owner.work().retired-work.retired,257n);
      console.log(JSON.stringify({cold:before,warmSharedRows:0,warmRetired:257}));
    }finally{owner.discard();}
  }finally{hook.mock.restore();}
});
