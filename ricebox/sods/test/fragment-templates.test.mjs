import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import test from 'node:test';
import {assemble, guest, halt, translate} from './native-oracle.mjs';
import {run} from '../src/index.mjs';

test('same-shaped branches keep their own targets and process registers', async () => {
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
  const one = a => run(image, () => assert.fail('unexpected output'), {argv:['t',a]});
  assert.deepEqual(await Promise.all(['A','B'].map(one)), expected);
  assert.deepEqual(await Promise.all(['B','A'].map(one)), expected.toReversed());
});
