import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import test from 'node:test';
import {assemble, guest, halt, translate} from './native-oracle.mjs';
import {run} from '../src/index.mjs';

test('same-shaped branches share code, not edge targets or process registers', async t => {
  // The shapes are equal at the 32 sites; the taken/fallthrough PCs are not.
  const blocks = Array.from({length:32}, (_, i) => `
b${i}: test %r10d,%r10d; jnz t${i}
  add $1,%r9d; jmp b${i+1}
t${i}: add $2,%r9d; jmp b${i+1}`).join('\n');
  const f = assemble(guest(`mov 16(%rsp),%rdi; movzbl (%rdi),%r10d; and $1,%r10d
    xor %r9d,%r9d; lea b0(%rip),%r13; call *%r13
    mov %r9d,%edi; ${halt}; ud2\n${blocks}\nb32: ret`));
  const expected = ['A','B'].map(arg => {
    const r = spawnSync(f.file, [arg], {timeout:1000});
    assert.ifError(r.error); assert.equal(r.stderr.length,0);
    return r.status;
  });
  assert.deepEqual(expected,[64,32]);
  const image = translate(f.elf);
  await image.module();
  const instances = t.mock.method(WebAssembly,'instantiate');
  const one = a => run(image, () => assert.fail('unexpected output'), {argv:['t',a]});
  assert.deepEqual(await Promise.all(['A','B'].map(one)), expected);
  const compiled = image.work.compiled;
  assert.deepEqual(await Promise.all(['B','A'].map(one)), expected.toReversed());
  assert.equal(image.work.compiled,compiled);
  const shapes = instances.mock.calls.filter(c => c.arguments[1]?.site);
  assert.equal(new Set(shapes.map(c => c.arguments[1].cpu)).size,4);
  assert.equal(new Set(shapes.map(c => c.arguments[1].site.slot)).size,4);
  assert.equal(new Set(shapes.map(c => c.arguments[1].site.memory)).size,1);
  const perModule = new Map();
  for (const c of shapes) {
    const [module, imports] = c.arguments;
    const owners = perModule.get(module) ?? new Set();
    assert.ok(!owners.has(imports.cpu),'a process instantiated one shape twice');
    owners.add(imports.cpu); perModule.set(module,owners);
  }
  assert.ok([...perModule.values()].some(owners => owners.size===4));
});
