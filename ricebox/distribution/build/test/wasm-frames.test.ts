import assert from 'node:assert/strict';
import {mkdirSync, mkdtempSync, readFileSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {test} from 'node:test';
import {fileURLToPath} from 'node:url';
import {writeFramedAot} from '../framed-aot.ts';
import {compileFramedAot} from '../../runtime/framed-aot.ts';
import {prepareImage} from '../../runtime/prepare-image.ts';
import {frameInput} from '../../format/wasm-image.ts';
import {packageBrowserManifest, packageTypeScript} from '../../../toolchain/package-typescript.ts';

const u=(n:number):number[]=>n<128?[n]:[(n%128)|128,...u(Math.floor(n/128))];
const name=(value:string)=>[...u(value.length),...new TextEncoder().encode(value)];
const sec=(id:number,body:number[])=>[id,...u(body.length),...body];
const meta=sec(0,[...name('sods.facts'),...new TextEncoder().encode('{"imageStart":16,"imageEnd":65536}')]);
const signature=sec(1,[1,0x60,0,1,0x7f]);
const imports=sec(2,[2,...name('guest'),...name('marker'),3,0x7f,0,...name('env'),...name('memory'),2,1,1,2]);
const live=(at:number,values:number[],explicit=false)=>[
  ...(explicit?[2,0]:[0]),0x41,...u(at),0xb,...u(values.length),...values,
];
function subject(source:number[],withCount=true) {
  const body=[0,0x41,32,0x2d,0,0,0xb];
  return Uint8Array.from([0,97,115,109,1,0,0,0,...signature,...imports,...sec(3,[1,0]),...sec(7,[1,...name('read'),0,0]),
    ...(withCount?sec(12,[2]):[]),...sec(10,[1,...u(body.length),...body]),...sec(11,source),...meta]);
}

test('framed storage transports a real two-import module without resetting shared or unshared guest RAM',async t=>{
  const dir=mkdtempSync(join(tmpdir(),'ricebox-frame-')); t.after(()=>rmSync(dir,{recursive:true,force:true}));
  for(const count of [false,true]) {
    const wasm=subject([2,...live(32,[169,40],true),...live(48,[11])],count);
    const originalMemory=new WebAssembly.Memory({initial:1,maximum:2});
    const imports=(memory:WebAssembly.Memory)=>({env:{memory},guest:{marker:0}});
    const linked=new WebAssembly.Instance(new WebAssembly.Module(wasm),imports(originalMemory));
    assert.equal((linked.exports.read as ()=>number)(),169);
    const backing=Buffer.from(wasm);
    const asset=writeFramedAot(dir,backing);
    assert.deepEqual(backing,Buffer.from(wasm),'creating the shared import must not alter or alias the original module');
    for(const shared of [false,true]) {
      const output=await compileFramedAot(asset,shared,async()=>new Response(new Uint8Array(readFileSync(join(dir,asset.path)))),
        new AbortController().signal);
      const memory=new WebAssembly.Memory({initial:1,maximum:2,shared});
      const ram=new Uint8Array(memory.buffer);
      assert.deepEqual(output.segments.map(s=>[s.offset,[...s.bytes]]),[[32,[169,40]],[48,[11]]]);
      for(const {offset,bytes} of output.segments) ram.set(bytes,offset);
      const instance=()=>new WebAssembly.Instance(output.module,imports(memory));
      assert.equal((instance().exports.read as ()=>number)(),169);
      ram[32]=73; assert.equal((instance().exports.read as ()=>number)(),73);
      assert.equal(ram[48],11);
    }
  }
});

test('the monolithic path transfers each initializer without sending any neighboring bytes',()=>{
  const input=subject([2,...live(32,[169,40],true),...live(48,[11])]);
  for(const shared of [false,true]) {
    const {wasm,segments}=prepareImage(input,{shared});
    assert.ok(segments); assert.deepEqual(segments.map(s=>s.bytes.buffer.byteLength),[2,1]);
    const transfer=[wasm.buffer,...segments.map(s=>s.bytes.buffer)];
    assert.equal(new Set(transfer).size,3);
    const moved=structuredClone({wasm,segments},{transfer});
    const mem=new WebAssembly.Memory({initial:1,maximum:2,shared});
    const make=()=>new WebAssembly.Instance(new WebAssembly.Module(moved.wasm),{env:{memory:mem},guest:{marker:0}});
    assert.equal((make().exports.read as ()=>number)(),0);
    for(const s of moved.segments) new Uint8Array(mem.buffer).set(s.bytes,s.offset);
    assert.equal((make().exports.read as ()=>number)(),169);
    assert.ok(WebAssembly.validate(input));
  }
});

test('framing refuses valid but unsupported placement rather than changing Wasm initialization',()=>{
  const overlap=subject([2,...live(32,[1,2]),...live(33,[3])]);
  const passive=subject([2,1,1,7,...live(32,[19])]);
  for(const [bytes,reason] of [[overlap,/overlapping/],[passive,/only active/]] as const) {
    assert.equal(WebAssembly.validate(bytes),true);
    assert.throws(()=>frameInput(bytes,65536),reason);
  }
});

test('the emitted asset-check Worker reaches only the declared Wasm image modules',t=>{
  const dir=mkdtempSync(join(tmpdir(),'ricebox-image-package-'));
  t.after(()=>rmSync(dir,{recursive:true,force:true}));
  const root=fileURLToPath(new URL('../../../../',import.meta.url));
  const worker='ricebox/distribution/runtime/check.worker.ts', display='ricebox/distribution/runtime/prepare-image.ts';
  const reached=new Set<string>();
  assert.equal(packageTypeScript(root,dir,[worker,display],path=>{reached.add(path);}),6);
  mkdirSync(join(dir,'ricebox/distribution/deployment'),{recursive:true});
  packageBrowserManifest(dir,worker,display);
  const actual: unknown=JSON.parse(readFileSync(join(dir,'ricebox/distribution/deployment/browser-modules.json'),'utf8'));
  assert.deepEqual(actual,{v:1,core:['distribution/format/wasm-image.js','distribution/runtime/check-assets.js',
    'distribution/runtime/check.worker.js','distribution/runtime/download.js','distribution/runtime/prepare-image.js',
    'host/wasm-image.js'],display:[]});
  assert.ok(reached.has('ricebox/host/wasm-image.ts'));
});
