import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import test from 'node:test';
import {assemble,guest,halt,translate} from './native-oracle.mjs';
import {run} from '../src/index.mjs';

test('cold scalar fragments import only the registers their Wasm body references',async t=>{
  const f=assemble(guest('mov $37,%r12; lea first(%rip),%r13; call *%r13; mov %r9,%rdi; '+halt+
    '; ud2\nfirst: mov %r12,%r9; jmp second\nsecond: ret'));
  const native=spawnSync(f.file,[],{timeout:1000});assert.ifError(native.error);assert.equal(native.status,37);
  const image=translate(f.elf), imports=t.mock.method(WebAssembly.Module,'imports');
  const execute=()=>run(image,()=>assert.fail('unexpected output'));
  assert.equal(await execute(),native.status);assert.equal(await execute(),native.status);
  const scalar=imports.mock.calls.map(c=>c.result.filter(i=>i.module==='cpu'&&/^g\d+$/.test(i.name)).map(i=>i.name).sort());
  assert.deepEqual(scalar,[['g12','g9'],['g4']]);
  assert.equal(image.work.compiled,2);assert.equal(image.work.links,4);
});
