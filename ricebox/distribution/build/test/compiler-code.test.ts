import assert from 'node:assert/strict';
import {test} from 'node:test';
import {compilerCode} from '../compiler-code.ts';

const header=Buffer.from([0,97,115,109,1,0,0,0]);
const types=Buffer.from([1,4,1,0x60,0,0]);
const module=Buffer.concat([header,types]);
const note=Buffer.from([0,3,1,120,37]); // custom section, name "x", one payload byte

test('already stripped compiler is returned by identity; only custom sections allocate output',()=>{
  assert.strictEqual(compilerCode(module),module);
  const withNotes=Buffer.concat([header,note,note,types,note]), before=Buffer.from(withNotes);
  assert.deepEqual(compilerCode(withNotes),module);
  assert.deepEqual(withNotes,before);
});
test('no-copy path still rejects bad Wasm; a truncated custom section is not discarded',()=>{
  for(const bytes of [Buffer.alloc(0),Buffer.from([0,97,115,109,2,0,0,0]),
    Buffer.concat([header,Buffer.from([0,128])]),Buffer.concat([header,Buffer.from([0,128,128,128,128,16])]),
    Buffer.concat([module,note.subarray(0,-1)]),Buffer.concat([module,Buffer.from([1,0])])])
    assert.throws(()=>compilerCode(bytes),/compiler Wasm/);
});
