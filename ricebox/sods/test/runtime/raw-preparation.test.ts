import {compilerBytes} from './image-observations.ts';
import assert from 'node:assert/strict';
import test from 'node:test';
import {raw,translate,guest} from './raw-preparation.fixture.ts';

test('native result is counted even after its only raw owner has already retired',async t=>{
  const image=translate(guest.bytes),module=await image.module(),a=raw(image,module,1);
  const native=WebAssembly.compile,ready=Promise.withResolvers<void>(),release=Promise.withResolvers<void>();
  let calls=0;const hook=t.mock.method(WebAssembly,'compile',(bytes: BufferSource)=>{
    calls++;return native.call(WebAssembly,bytes).then(async m=>{ready.resolve();await release.promise;return m;});
  });
  const pending=a.resume();await ready.promise;a.root.sods_discard();
  assert.equal(a.root.sods_loop_request(),0n);
  for(const i of a.hooks)assert.equal(a.root.__indirect_function_table.get(i),null);
  release.resolve();await assert.rejects(pending,{message:'prepared region is no longer current'});
  assert.equal(calls,1);assert.equal(image.work.compiled,1);assert.equal(image.work.links,0);
  await assert.rejects(a.resume(),{message:'process cannot resume'});
  hook.mock.restore();const b=raw(image,module,1);assert.equal(await b.resume(),37);
  assert.equal(image.work.compiled,1);assert.equal(image.work.links,1);
});

test('rejected generation keeps its CompileError, releases the raw request and unhooks both slots',async t=>{
  const image=translate(guest.bytes),module=await image.module(),a=raw(image,module,1);
  const native=WebAssembly.compile;
  const hook=t.mock.method(WebAssembly,'compile',(bytes: BufferSource)=>native.call(WebAssembly,compilerBytes(bytes).subarray(0,4)));
  await assert.rejects(a.resume(),WebAssembly.CompileError);
  assert.equal(a.root.sods_loop_request(),0n);
  for(const i of a.hooks)assert.equal(a.root.__indirect_function_table.get(i),null);
  assert.equal(image.work.compiled,0);assert.equal(image.work.links,0);
  await assert.rejects(a.resume(),{message:'process cannot resume'});
  hook.mock.restore();const b=raw(image,module,1);assert.equal(await b.resume(),37);
  assert.equal(image.work.compiled,1);assert.equal(image.work.links,1);
});

test('a raw owner accepts one resume and stays closed after its terminal callback', async () => {
  const image = translate(guest.bytes);
  const owner = raw(image, await image.module(), 1);
  const first = owner.resume();
  await assert.rejects(owner.resume(), {message: 'process cannot resume'});
  assert.equal(await first, 37);
  await assert.rejects(owner.resume(), {message: 'process cannot resume'});
  assert.equal(image.work.links, 1);
  for (const slot of owner.hooks) assert.equal(owner.root.__indirect_function_table.get(slot), null);
});
