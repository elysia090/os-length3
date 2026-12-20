import {wasmGlobalNumber, wasmGlobalWord, wasmMemory, wasmNumber} from './startup-observation.ts';
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {open, run} from '../../src/sdk/index.ts';
import {imageState} from '../../src/sdk/image.ts';
import {openUserspace, startUserspace} from '../../src/sdk/userspace.ts';
import {readCompiler,assemble} from './support.ts';

const compiler = await readCompiler();
test('owned image, independent raw Wasm, and compiled root use the same fresh CPU', async () => {
  const fixture = await assemble(`incq cell(%rip)
mov cell(%rip),%r8
mov $1,%eax
mov $1,%edi
lea message(%rip),%rsi
mov $4,%edx
syscall
mov $1,%eax
mov $2,%edi
lea error(%rip),%rsi
mov $3,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall
.data
cell: .quad 41
message: .byte 0,255,65,10
error: .byte 2,0,10`);
  assert.equal(fixture.native.status, 37);
  const translate = await open(compiler);
  const original = new Uint8Array(fixture.bytes);
  const image = translate(original);
  assert.equal(image.work.units,0,'root output is not a dynamic translation unit');
  original.fill(0);
  const promise = image.module();
  assert.equal(image.module(), promise);
  const compiled = await promise;
  assert.equal(await image.module(), compiled);
  assert.deepEqual(WebAssembly.Module.imports(compiled), [{module:'io',name:'write',kind:'function'}]);
  const memories = new Set<WebAssembly.Memory>();
  for (const input of [image, image, image.bytes, compiled]) {
    const streams: [Buffer[], Buffer[]] = [[],[]];
    const code = await run(input, (fd, bytes) => { streams[fd-1].push(Buffer.from(bytes)); return bytes.length; },
      {argv:[new Uint8Array([0x67,0xff])], env:[],randomBytes:new Uint8Array(16)});
    assert.equal(code,37);
    assert.deepEqual(Buffer.concat(streams[0]),fixture.native.stdout);
    assert.deepEqual(Buffer.concat(streams[1]),fixture.native.stderr);
  }
  // Direct consumer-owned Wasm instantiation, not the JS process adapter.
  for (let i=0;i<2;i++) {
    const streams: [Buffer[], Buffer[]]=[[],[]]; let e: WebAssembly.Exports;
    e=(await WebAssembly.instantiate(image.bytes,{io:{write(fd: number,ptr: number,n: number) {
      streams[fd-1].push(Buffer.from(new Uint8Array(wasmMemory(e).buffer,ptr>>>0,n>>>0)));
      return n;
    }}})).instance.exports;
    memories.add(wasmMemory(e));
    const at=wasmNumber(e, 'strings',2)>>>0;
    new DataView(wasmMemory(e).buffer).setUint32(wasmGlobalNumber(e, 'lengths'),1,true);
    new Uint8Array(wasmMemory(e).buffer,at,2).set([120,0]);
    assert.equal(wasmNumber(e, 'run',1,0,2,0n,0n),37);
    assert.equal(wasmGlobalWord(e, 'g8'),42n);
    assert.deepEqual(Buffer.concat(streams[0]),fixture.native.stdout);
    assert.deepEqual(Buffer.concat(streams[1]),fixture.native.stderr);
  }
  assert.equal(memories.size,2);
});

test('explicit PIE placement and compiled compiler input give byte-identical roots', async () => {
  const fixture=await assemble(`lea message(%rip),%rsi
mov $1,%eax
mov $1,%edi
mov $5,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall
.section .rodata
message: .ascii "PIE!\\n"`,true);
  assert.equal(fixture.native.status,37);
  const module=await WebAssembly.compile(compiler);
  const a=(await open(compiler))(fixture.bytes,{loadBias:0x100400000n});
  const b=(await open(module))(fixture.bytes,{loadBias:0x100400000n});
  assert.deepEqual(a.bytes,b.bytes);
  for(const input of [a,a.bytes,await b.module()]) {
    const output: Buffer[]=[];
    assert.equal(await run(input,(fd,data)=>{assert.equal(fd,1);output.push(Buffer.from(data));return data.length;}),37);
    assert.deepEqual(Buffer.concat(output),fixture.native.stdout);
  }
});

test('physical realtime preserves signed milliseconds without a synthetic raw default', async () => {
  const fixture=await assemble(`sub $16,%rsp
mov $228,%eax
xor %edi,%edi
mov %rsp,%rsi
syscall
mov $1,%eax
mov $1,%edi
mov %rsp,%rsi
mov $16,%edx
syscall
mov $60,%eax
mov $37,%edi
syscall`);
  const image=(await open(compiler))(fixture.bytes);
  for(const milliseconds of [-1,0,1234,Number.MAX_SAFE_INTEGER]) {
    let calls=0;const output: Buffer[]=[];
    assert.equal(await run(image,(_fd,bytes)=>{output.push(Buffer.from(bytes));return bytes.length;},
      {realtimeMilliseconds:()=>{calls++;return milliseconds;}}),37);
    assert.equal(calls,1);
    const bytes=Buffer.concat(output),m=BigInt(milliseconds);
    const seconds=m>=0n?m/1000n:(m-999n)/1000n;
    assert.equal(bytes.readBigInt64LE(0),seconds);
    assert.equal(bytes.readBigUInt64LE(8),(m-seconds*1000n)*1000000n);
  }
  const e=(await WebAssembly.instantiate(image.bytes,{io:{write(){throw new Error('no invented clock sample');}}})).instance.exports;
  const at=wasmNumber(e, 'strings',2)>>>0;new Uint8Array(wasmMemory(e).buffer,at,2).set([120,0]);
  new DataView(wasmMemory(e).buffer).setUint32(wasmGlobalNumber(e, 'lengths'),1,true);
  assert.throws(()=>wasmNumber(e, 'run',1,0,2,0n,0n),WebAssembly.RuntimeError);
});

test('a rejected launch releases its reader once and leaves the Image reusable', async () => {
  const fixture = await assemble('mov $60,%eax; mov $37,%edi; syscall');
  const image = (await open(compiler))(fixture.bytes);
  const state = imageState(image);
  assert(state?.learning?.owner);
  const owner = state.learning.owner;
  let releases = 0;
  state.learning = {
    ...state.learning,
    owner(cap) {
      const reader = owner(cap);
      return {...reader, release() { releases++; reader.release(); }};
    },
  };
  const silent = () => assert.fail('unexpected output');
  await assert.rejects(run(image, silent, {files: []}), /input namespace/);
  assert.equal(releases, 1);
  assert.equal(await run(image, silent), 37);
  assert.equal(releases, 2);
});

test('ordinary and userspace launches each require their own Image identity', async () => {
  const fixture = await assemble('mov $60,%eax; mov $37,%edi; syscall');
  const ordinary = (await open(compiler))(fixture.bytes);
  const external = (await openUserspace(compiler))(fixture.bytes);
  assert.equal(imageState(external), undefined);
  await assert.rejects(run(external, () => assert.fail('unexpected output')), TypeError);
  await assert.rejects(startUserspace({...external}), /owned userspace image/);
  await assert.rejects(startUserspace({...ordinary, profile: 'userspace'}), /owned userspace image/);
  assert.equal(await run(ordinary, () => assert.fail('unexpected output')), 37);
});
