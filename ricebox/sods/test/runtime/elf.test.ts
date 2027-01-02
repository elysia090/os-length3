import {readFile} from 'node:fs/promises';
import {open} from '../../src/sdk/index.ts';
import assert from 'node:assert/strict';
import {test} from 'node:test';

import {instantiate, module} from './support.ts';
import {mockInstance, wasmWord} from './startup-observation.ts';

type Field = readonly [offset: number, width: 2 | 4 | 8, value: number | bigint];

// ELF64 bytes are built from the public program-header layout. No section
// table, compiler-generated map or previous Sods output defines expectations.
function image() {
  const bytes = new Uint8Array(0x1204);
  const view = new DataView(bytes.buffer);
  bytes.set([127, 69, 76, 70, 2, 1, 1]);
  function set(...[offset, width, value]: Field) {
    if (width === 8)
      view.setBigUint64(offset, BigInt(value), true);
    else if (width === 4)
      view.setUint32(offset, Number(value), true);
    else
      view.setUint16(offset, Number(value), true);
  }
  for (const [offset, width, value] of [
           [16, 2, 2],
           [18, 2, 62],
           [20, 4, 1],
           [24, 8, 0x400200],
           [32, 8, 64],
           [52, 2, 64],
           [54, 2, 56],
           [56, 2, 3],
  ] satisfies Field[])
    set(offset, width, value);
  const segments: readonly (readonly [flags: number, offset: number | bigint, address: number, file: number, size: number, alignment: number])[] = [
    [5, 0, 0x400000, 0x240, 0x240, 4096],
    [6, 0x1200, 0x402200, 4, 8, 4096],
    [6, 0xffffffffffffffffn, 0x404000, 0, 8, 1],
  ];
  for (const [n, [flags, offset, address, file, memory, align]] of segments.entries()) {
    const at = 64 + 56 * n;
    for (const [delta, width, value] of [
             [0, 4, 1],
             [4, 4, flags],
             [8, 8, offset],
             [16, 8, address],
             [32, 8, file],
             [40, 8, memory],
             [48, 8, align],
    ] satisfies Field[])
      set(at + delta, width, value);
  }
  // write(1, data, 8); write(1, bss, 8); exit(37).
  const code: number[] = [];
  const mov = (opcode: number, value: number) => {
    code.push(opcode);
    for (let n = 0; n < 4; n++) code.push((value >>> (8 * n)) & 255);
  };
  mov(0xb8, 1);
  mov(0xbf, 1);
  mov(0xbe, 0x402200);
  mov(0xba, 8);
  code.push(0x0f, 0x05);
  mov(0xb8, 1);
  mov(0xbe, 0x404000);
  code.push(0x0f, 0x05);
  mov(0xb8, 60);
  mov(0xbf, 37);
  code.push(0x0f, 0x05);
  bytes.set(code, 0x200);
  bytes.set([11, 12, 13, 14], 0x1200);
  return {bytes, set};
}

test('public Wasm entry maps partial file data and pure BSS without sections', () => {
  const {bytes} = image();
  for (const budget of [1, 8192]) {
    const chunks: Buffer[] = [];
    const runner = instantiate(module, (fd, data) => {
      assert.equal(fd, 1);
      chunks.push(Buffer.from(data));
      return data.length;
    });
    runner.load(bytes);
    assert.equal(runner.run(0).pc, 0x400200n);
    let stop;
    do {
      stop = runner.run(budget);
    } while (stop.code === 0);
    assert.equal(stop.code, 1);
    assert.equal(stop.exit, 37);
    assert.deepEqual(
        Buffer.concat(chunks), Buffer.from([11, 12, 13, 14, ...new Uint8Array(12)]));
  }
});

test('public Wasm loader refuses excluded or truncated ELF before execution', () => {
  const cases: Field[] = [
    [16, 2, 1],
    [18, 2, 3],
    [24, 8, 0x402200],
    [32, 8, 0xffffffffffffffffn],
    [56, 2, 0],
    [56, 2, 1025],
    [64, 4, 3],
    [72, 8, 0xffffffffffffffffn],
    [80, 8, 0xffffffffffffff00n],
    [96, 8, 0x1205],
    [104, 8, 0x23f],
    [112, 8, 3],
  ];
  const runner = instantiate(module, () => {
    throw new Error('refused input must not write');
  });
  for (const [offset, width, value] of cases) {
    const {bytes, set} = image();
    set(offset, width, value);
    assert.throws(() => runner.load(bytes), /unsupported ELF image/);
  }
  const {bytes} = image();
  for (const length of [1, 63, 119, 231, 0x1203])
    assert.throws(() => runner.load(bytes.slice(0, length)), /unsupported ELF image/);
});


test('translation diagnostics snapshot its actual admission engine and distinguish later execution',async t=>{
  let compilerExports: WebAssembly.Exports | undefined;
  mockInstance(t,(_module, imports, instantiate)=>{
    const result=instantiate();
    if(imports?.io && typeof result.exports.sods_translate === 'function')
      compilerExports=result.exports;
    return result;
  });
  const wasmPath=process.env.SODS_WASM;
  assert(wasmPath, 'set SODS_WASM to the compiled runtime');
  const translate=await open(await readFile(wasmPath));
  const {bytes}=image(),prepared=translate(bytes),admission=prepared.admission;
  assert.equal(Object.isFrozen(admission),true);
  assert.deepEqual(admission,{
    inputBytes:8+20+2*16+0x244,elfBytes:bytes.length,ownedElfCopiedBytes:0,
    filePayloadCopiedBytes:0x244,declaredBssBytes:12,
    composedPageZeroedBytes:0,frameAllocatedZeroedBytes:12288,
    frameClearedBytes:0,frameCopiedBytes:0x244,
    initialStarts:0,initialFetchedBytes:0,initialDecoded:0,initialEmitted:0,
    initialGeneratedUnits:0,rootBytes:prepared.bytes.length,
  });
  assert(compilerExports, "expected the actual translation admission engine");
  for(let i=0;i<15;i++)assert.notEqual(wasmWord(compilerExports, "sods_admission_work", i),-1n);
  const padded=new Uint8Array(bytes.length+128);padded.set(bytes);
  const extended=translate(padded);
  assert.equal(extended.admission.elfBytes,padded.length);
  assert.equal(extended.admission.ownedElfCopiedBytes,0);
  assert.equal(extended.admission.inputBytes,admission.inputBytes);
  assert.deepEqual(extended.bytes,prepared.bytes);
  assert.deepEqual(extended.source,prepared.source);
  assert.equal(prepared.admission,admission);
  assert.throws(()=>translate(new Uint8Array([0])),RangeError);
  assert.equal(wasmWord(compilerExports, "sods_admission_work", 0),-1n,'refusal is not a zero observation');
  const r=instantiate(await prepared.module(),(_,b)=>b.length);
  r.start({argv:['guest'],env:[],randomBytes:new Uint8Array(16)});
  assert.equal(r.work().uniqueStarts,0n);assert.equal(r.work().decoded,0n);
  assert.equal(r.run(1).code,0);
  assert.equal(r.work().uniqueStarts,1n);assert.equal(r.work().decoded,1n);
  assert.equal(r.work().fetched,5n);assert.equal(r.work().retired,1n);
  const checkpoint=r.work();assert.equal(r.run(0).code,0);assert.deepEqual(r.work(),checkpoint);
  assert.equal(r.run(8192).exit,37);
  assert.equal(prepared.admission,admission,'execution does not rewrite the earlier translation snapshot');
});
