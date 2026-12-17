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

const section = (name: string, data: Buffer) => {
  const utf8 = Buffer.from(name);
  assert.ok(utf8.length + data.length + 1 < 128);
  return Buffer.concat([Buffer.from([0, 1 + utf8.length + data.length, utf8.length]), utf8, data]);
};
const engine = section('sods.engine', module), directory = section('sods.directory', module);

test('the staged role keeps its complete owned capsule while support strips the same sections', () => {
  const supplied = Buffer.concat([header, engine, types, note, directory]), before = Buffer.from(supplied);
  assert.strictEqual(compilerCode(supplied, 'original-file'), supplied);
  assert.deepEqual(compilerCode(supplied), module);
  assert.deepEqual(supplied, before);
});
test('the staged role rejects missing and repeated required sections', () => {
  for (const [section, parts] of [['engine', [directory]], ['directory', [engine]],
    ['engine', [engine, directory, engine]], ['directory', [directory, engine, directory]]] as const) {
    const supplied = Buffer.concat([module, ...parts]);
    assert.throws(() => compilerCode(supplied, 'original-file'),
      new RegExp('requires exactly one sods\\.' + section + ' section'));
  }
});
test('the staged role rejects malformed capsules and a directory with imports', () => {
  const imported = Buffer.concat([module, Buffer.from([2, 7, 1, 1, 109, 1, 102, 0, 0])]);
  assert.throws(() => compilerCode(Buffer.concat([module, Buffer.from([0, 1, 127])]), 'original-file'),
    /custom section name extends past its section/);
  assert.throws(() => compilerCode(Buffer.concat([module, section('sods.engine', Buffer.alloc(0)), directory]), 'original-file'),
    /invalid compiler Wasm sods\.engine module/);
  assert.throws(() => compilerCode(Buffer.concat([module, engine, section('sods.directory', Buffer.alloc(0))]), 'original-file'),
    /invalid compiler Wasm sods\.directory module/);
  assert.throws(() => compilerCode(Buffer.concat([module, engine, section('sods.directory', imported)]), 'original-file'),
    /sods\.directory must not import/);
});
