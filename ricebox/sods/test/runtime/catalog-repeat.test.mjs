import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import test from 'node:test';
import {attach} from '../../src/engine.mjs';
import {open, run} from '../../src/index.mjs';
import {imageState} from '../../src/image.mjs';
import {assemble} from './support.mjs';

// A real page-directory miss occurs at the REP PC, after six already-charged
// instructions. The second entry into Rust must receive only the remaining fuel.
const seed = Uint8Array.from({length:80}, (_, i) => (13 + i * 29) & 255);
const marker = [0x5c,0x07,0xd4,0x6e,0xb3,0x91,0xf8,0x27,0xcc,0x3d,0xe9,0x2a];
const input = await assemble([
  'movb $92,mark(%rip)', 'lea data(%rip),%rsi', 'lea data+5(%rip),%rdi',
  'mov $40,%ecx', 'cld', 'jmp repeat_here', '.balign 256', 'repeat_here: rep movsb',
  'after_repeat: mov $1,%eax','mov $1,%edi','lea data(%rip),%rsi','mov $80,%edx',
  'syscall','mov $60,%eax','mov $37,%edi','syscall','.data',
  'mark: .byte 0,'+marker.slice(1).join(','), 'data: .byte '+[...seed].join(','),
].join('\n'));
const options={argv:['guest'],env:[],randomBytes:new Uint8Array(16)};
const translate=await open(await readFile(process.env.SODS_WASM));
const image=translate(input.bytes);
const mod=await image.module();
const repeatPC=input.symbols.get('repeat_here'), afterPC=input.symbols.get('after_repeat');

function processWith(learning) {
  const chunks=[],requests=[];
  let e;
  e=new WebAssembly.Instance(mod,{io:{write(fd,p,n) {
    assert.equal(fd,1);chunks.push(Buffer.from(new Uint8Array(e.memory.buffer,p>>>0,n>>>0)));return n;
  }}}).exports;
  const r=attach({...e,sods_run(fuel) {
    const code=e.sods_run(fuel);
    if(code===11)requests.push({pc:e.sods_context_word(16),work:e.sods_work(10),fuel});
    return code;
  }},{},learning);
  r.start(options);
  function data() {
    const bytes=Buffer.from(e.memory.buffer),i=bytes.indexOf(Buffer.from(marker));
    assert.ok(i>=0);assert.equal(bytes.indexOf(Buffer.from(marker),i+1),-1);
    return bytes.subarray(i+marker.length,i+marker.length+seed.length);
  }
  return {r,chunks,requests,data};
}

test('same fuel, complete state and live bytes through catalog intake during overlapping REP',async()=>{
  assert.equal(input.native.status,37);
  const trained=[];
  assert.equal(await run(image,(_,b)=>{trained.push(Buffer.from(b));return b.length;},options),37);
  assert.deepEqual(Buffer.concat(trained),input.native.stdout);
  let observedAtBoundary=0;
  for(let cut=0;cut<=40;cut++){
    const a=processWith(imageState(image).learning), b=processWith();
    try{
      for(const p of [a,b]){
        const s=p.r.context(),w=p.r.work();
        assert.equal(p.r.run(0).code,0);
        assert.deepEqual(p.r.context(),s);assert.deepEqual(p.r.work(),w);
        assert.equal(p.requests.length,0);
      }
      const expected=Buffer.from(seed);
      const copyThrough=(from,to)=>{for(let i=from;i<to;i++)expected[i+5]=expected[i];};
      for(const [fuel,done] of [[6+cut,cut],[0,cut],[40-cut,40]]){
        const prior=a.r.work().units;
        for(const p of [a,b])assert.equal(p.r.run(fuel).code,0);
        assert.deepEqual(a.r.context(),b.r.context());
        assert.equal(a.r.work().units-prior,BigInt(fuel));
        assert.equal(a.r.work().units,6n+BigInt(done));
        assert.equal(a.r.work().retired,done===40?7n:6n);
        assert.equal(a.r.work().units,b.r.work().units);
        assert.equal(a.r.work().retired,b.r.work().retired);
        assert.equal(a.r.context().pc,done===40?afterPC:repeatPC);
        assert.equal(a.r.context().gpr[1],BigInt(40-done));
        if(fuel>0)copyThrough(done===cut?0:cut,done);
        assert.deepEqual(a.data(),expected);assert.deepEqual(b.data(),expected);
      }
      assert.ok(a.requests.some(x=>x.pc===repeatPC && x.work===6n));
      observedAtBoundary++;
      for(const p of [a,b]){
        const z=p.r.run(32);assert.equal(z.code,1);assert.equal(z.exit,37);
        assert.deepEqual(Buffer.concat(p.chunks),input.native.stdout);
      }
    }finally{a.r.discard();b.r.discard();}
  }
  console.log(JSON.stringify({repPrefixCases:41,actualCatalogAtRep:observedAtBoundary,guestBytes:80,nativeExit:37}));
});
