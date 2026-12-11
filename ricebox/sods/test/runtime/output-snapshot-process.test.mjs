import test from 'node:test';
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {open,openDirect,run} from '../../src/index.mjs';
import {assemble} from './support.mjs';
const wasm=await readFile(process.env.SODS_WASM);
const boot={argv:['sods'],env:[],randomBytes:new Uint8Array(16)};
const elf=await assemble(`mov $1,%eax
mov $1,%edi
lea msg(%rip),%rsi
mov $3,%edx
syscall
mov $1,%eax
syscall
mov $60,%eax
mov $37,%edi
syscall
.data
msg:.ascii "a!x"`);
const oracle=Buffer.from('a!xa!x');
test('ordinary SDK callback owns independent chunks; writing the offer never edits its guest or its sibling',async()=>{
  assert.equal(elf.native.status,37);assert.deepEqual(elf.native.stdout,oracle);
  const image=(await open(wasm))(elf.bytes), direct=await openDirect(wasm);
  for(const invoke of [sink=>run(image,sink,boot),sink=>direct(elf.bytes,sink,boot)]) {
    const chunks=[],heard=[];
    assert.equal(await invoke((fd,chunk)=>{
      assert.equal(fd,1);heard.push(Buffer.from(chunk));chunks.push(chunk);
      chunk.fill(0xe3);return 3;
    }),37);
    assert.deepEqual(Buffer.concat(heard),oracle);assert.equal(chunks.length,2);
    assert.notEqual(chunks[0].buffer,chunks[1].buffer);
    assert.deepEqual(chunks.map(b=>[...b]),[[227,227,227],[227,227,227]]);
  }
});
test('unwrapped raw Wasm io.write may edit its scratch offer, not the underlying guest page',async()=>{
  const image=(await open(wasm))(elf.bytes);
  let e;const heard=[];
  e=(await WebAssembly.instantiate(image.bytes,{io:{write(fd,p,n){
    assert.equal(fd,1);const b=new Uint8Array(e.memory.buffer,p>>>0,n>>>0);
    heard.push(Buffer.from(b));b.fill(0xee);return n;
  }}})).instance.exports;
  const p=e.strings(2)>>>0;
  new DataView(e.memory.buffer).setUint32(e.lengths.value>>>0,1,true);
  new Uint8Array(e.memory.buffer,p,2).set([120,0]);
  assert.equal(e.run(1,0,2,0n,0n),37);assert.deepEqual(Buffer.concat(heard),oracle);
});
