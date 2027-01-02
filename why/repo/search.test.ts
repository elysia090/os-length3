import assert from 'node:assert/strict';
import {test} from 'node:test';
import {apart, fold, hit, holds, linesWith, marksIn, putRight, stillAt, wordsIn, wordsOf} from './search.ts';

const text = (h: {text: string; marks: [number, number][]}) => h.marks.map(([a, b]) => h.text.slice(a, b));

test('words are found whatever their case and width, each letter where it was', () => {
  assert.equal(fold('Ｆｏｏ　BAR'), 'foo bar');
  // A letter longer lowercased than as written would move all that is after it.
  assert.equal(fold('İx').length, 2);
  assert.deepEqual(wordsOf('  Main main  PUTS '), ['main', 'puts']);
  assert.deepEqual(marksIn('ab abab', ['ab']), [[0, 2], [3, 7]]);
  assert.equal(holds('int main(void)', ['void', 'main']), true);
  assert.equal(holds('int main', ['void', 'main']), false);
  assert.equal(holds('int main', []), false);
});

test('a line has every word, in any order, and is counted from one', () => {
  const src = '#include <stdio.h>\n\nint main(void) {\n    PUTS("hello");\n}\n';
  const [found] = linesWith(src, ['hello', 'puts'], 5);
  assert.deepEqual([found!.line, found!.text, text(found!)], [4, 'PUTS("hello");', ['PUTS', 'hello']]);
  assert.deepEqual(linesWith('a\na\na', ['a'], 2).map((h) => h.line), [1, 2]);
  assert.deepEqual(linesWith('aa\nb\naXa\n\nxa', ['a'], 9).map((h) => h.line), [1, 3, 5]);
  // A word the file's own name has may be missing from its lines; not all of them.
  assert.deepEqual(linesWith('puts\nmain\nx', ['main', 'puts'], 9, 'src/main.c').map((h) => h.line), [1]);
  assert.deepEqual(linesWith('x\nmain\ny', ['main'], 9, 'src/main.c').map((h) => h.line), [2]);
});

test('a long line is cut to what was found in it', () => {
  const found = hit(1, 'x'.repeat(500) + 'needle' + 'y'.repeat(500), ['needle']);
  assert.deepEqual(text(found), ['needle']);
  assert.ok(found.text.length <= 161 && found.text.startsWith('…'));
});

test('a word misspelled is put right by the nearest that is written, the one most written of those as near', () => {
  assert.equal(apart('serach', 'search', 2), 1);
  assert.equal(apart('abc', 'xyzabc', 2), 3);
  const known = wordsIn(['search searches', 'search start', 'state']);
  assert.equal(known.get('search'), 2);
  assert.deepEqual(putRight(['serach'], known), ['search']);
  assert.equal(putRight(['search'], known), null, 'nothing to put right');
  assert.equal(putRight(['zzzzzz'], known), null, 'near nothing');
  assert.equal(putRight(['stt'], known), null, 'too short to be told from another word');
});

test('a line found before is looked for again in the text as saved: there, moved, or gone', () => {
  assert.equal(stillAt('a\nWritten\nc', 'written', 2), 2);
  assert.equal(stillAt('a\none\ntwo\nWritten\nc', 'written', 2), 4);
  assert.equal(stillAt('Written\nx\nx\nx\nx\nx\nWritten', 'written', 5), 7);
  assert.equal(stillAt('a\nWrote\nc', 'written', 2), null);
});
