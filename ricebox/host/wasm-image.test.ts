import assert from 'node:assert/strict';
import {test} from 'node:test';
import {prepareKernelImage} from './wasm-image.ts';
import {frameInput} from '../distribution/format/wasm-image.ts';
import {compilePublished} from '../distribution/runtime/deployed-code.ts';

const u=(n:number):number[]=>n<128?[n]:[(n%128)|128,...u(Math.floor(n/128))];
const name=(s:string)=>[...u(s.length),...new TextEncoder().encode(s)];
const sec=(id:number,body:number[])=>[id,...u(body.length),...body];
const magic=[0,97,115,109,1,0,0,0];
const data=(at:number,...xs:number[])=>[0,0x41,...u(at),0xb,...u(xs.length),...xs];
const meta=sec(0,[...name('sods.facts'),...new TextEncoder().encode('{"entry":42}')]);

function image(rows: readonly number[][], {max=true, namespace='env', count=false, start=false}: {
  max?:boolean; namespace?:string; count?:boolean; start?:boolean;
} = {}) {
  const signature=sec(1,[1,0x60,0,0]);
  const imports=sec(2,[1,...name(namespace),...name('memory'),2,...(max?[1,1,2]:[0,1])]);
  // A normal no-op start and a callable explicit zero-length transfer
  // exercise the placement and data-index promises independently.
  const code=count ? [0,0x41,32,0x41,0,0x41,0,0xfc,8,0,0,0xfc,9,0,0xb] : [0,0xb];
  const prefix=[
    ...magic,...signature,...imports,...sec(3,[1,0]),...sec(7,[1,...name('consume'),0,0]),...(start?sec(8,[0]):[]),
    ...(count?sec(12,u(rows.length)):[]),...sec(10,[1,...u(code.length),...code]),
  ];
  const withoutData=Uint8Array.from([...prefix,...meta]);
  return {source:Uint8Array.from([...prefix,...sec(11,[...u(rows.length),...rows.flat()]),...meta]),withoutData};
}

const instantiate=(wasm:Uint8Array<ArrayBuffer>, memory:WebAssembly.Memory, namespace='env')=>
  new WebAssembly.Instance(new WebAssembly.Module(wasm),{[namespace]:{memory}});

test('kernel installs ordered overlapping active writes before a plain or shared attachment',()=>{
  const {source,withoutData}=image([data(32,1,2),data(33,7)]);
  const snapshot=source.slice(), native=new WebAssembly.Memory({initial:1,maximum:2});
  instantiate(source,native);
  for (const shared of [false,true]) {
    const {wasm,segments}=prepareKernelImage(source,{shared});
    assert.ok(segments); assert.deepEqual(segments.map(s=>[s.offset,[...s.bytes]]),[[32,[1,2]],[33,[7]]]);
    for (const {bytes} of segments) assert.equal(bytes.byteLength,bytes.buffer.byteLength);
    assert.equal(new Set([wasm.buffer,...segments.map(s=>s.bytes.buffer)]).size,3);
    if (!shared) assert.deepEqual(wasm,withoutData,'ordered writes do not alter any other module section');
    const memory=new WebAssembly.Memory({initial:1,maximum:2,shared});
    const actual=new Uint8Array(memory.buffer);
    for (const {offset,bytes} of segments) actual.set(bytes,offset);
    instantiate(wasm,memory);
    assert.deepEqual(actual.slice(32,34),new Uint8Array(native.buffer).slice(32,34));
    actual[32]=9; instantiate(wasm,memory);
    assert.deepEqual(actual.slice(32,34),Uint8Array.of(9,7),'attachment cannot lay the image again');
    const facts=WebAssembly.Module.customSections(new WebAssembly.Module(wasm),'sods.facts');
    assert.equal(new TextDecoder().decode(facts[0]),'{"entry":42}');
  }
  assert.deepEqual(source,snapshot);
  assert.throws(()=>frameInput(source,65536),/overlapping/);
});

test('an inline external memory needs no maximum, while shared and published policies do',()=>{
  const {source,withoutData}=image([data(32,19)],{max:false,namespace:'owner'});
  const {wasm,segments}=prepareKernelImage(source);
  assert.deepEqual(wasm,withoutData);
  const memory=new WebAssembly.Memory({initial:1});
  instantiate(wasm,memory,'owner'); assert.equal(new Uint8Array(memory.buffer)[32],0);
  assert.deepEqual(segments,[{offset:32,bytes:Uint8Array.of(19)}]);
  assert.throws(()=>prepareKernelImage(source,{shared:true}),/shared memory needs a maximum/);
  assert.throws(()=>frameInput(source,65536),/env\.memory/);
  assert.throws(()=>frameInput(image([data(32,19)],{max:false}).source,65536),/with a maximum/);
  const alternate=image([data(32,19)],{namespace:'owner'}).source;
  instantiate(prepareKernelImage(alternate,{shared:true}).wasm,new WebAssembly.Memory({initial:1,maximum:2,shared:true}),'owner');
});

test('opaque initialization is retained byte for byte and only the memory flag changes if shared',()=>{
  const {source}=image([[1,1,5],data(32,19)],{count:true}); // first segment is passive
  const plain=prepareKernelImage(source), shared=prepareKernelImage(source,{shared:true});
  assert.equal(plain.segments,null); assert.deepEqual(plain.wasm,source);
  assert.notEqual(plain.wasm.buffer,source.buffer);
  assert.equal(shared.segments,null); assert.equal(shared.wasm.length,source.length);
  assert.deepEqual(Array.from(source).flatMap((v,i)=>v===shared.wasm[i]?[]:[[v,shared.wasm[i]]]),[[1,3]]);
  for (const [mode,wasm] of [[false,plain.wasm],[true,shared.wasm]] as const) {
    const memory=new WebAssembly.Memory({initial:1,maximum:2,shared:mode}), made=instantiate(wasm,memory);
    (made.exports.consume as ()=>void)();
    assert.equal(new Uint8Array(memory.buffer)[32],19);
  }
  assert.throws(()=>frameInput(source,65536),/only active/);
});

test('detached active initialization keeps data-count indices for real memory.init and data.drop',async()=>{
  const {source}=image([data(32,11)],{count:true});
  for (const shared of [false,true]) {
    const local=prepareKernelImage(source,{shared}), published=await compilePublished(source,shared);
    assert.ok(local.segments); assert.deepEqual(local.segments,published.segments);
    for (const prepared of [new WebAssembly.Module(local.wasm),published.module]) {
      const memory=new WebAssembly.Memory({initial:1,maximum:2,shared}), ram=new Uint8Array(memory.buffer);
      const first=new WebAssembly.Instance(prepared,{env:{memory}});
      assert.equal(ram[32],0);
      for (const {offset,bytes} of local.segments) ram.set(bytes,offset);
      (first.exports.consume as ()=>void)();
      assert.equal(ram[32],11);
    }
  }
  const {source:started}=image([data(32,1)],{start:true});
  assert.ok(WebAssembly.validate(started));
  assert.throws(()=>frameInput(started,65536),/start function/);
});
