import assert from 'node:assert/strict';
import {test} from 'node:test';
import {LineState} from './line.ts';
import type {Run} from './style.ts';

test('a line at a time: colours kept, the line under way rewritten by a carriage return and an erase', () => {
  const lines: Run[][] = [];
  const l = new LineState((r) => lines.push(r));
  l.write('\x1b[32mok\x1b[0m done\n');
  assert.deepEqual(lines[0].map((r) => r.text), ['ok', ' done']);
  assert.deepEqual(l.styles.of(lines[0][0].st), {fg: 2, bg: -1, flags: 0});
  l.write('10%');
  assert.equal(l.rewritten(), false);
  l.write('\r50%');
  assert.equal(l.text, '50%');
  assert.equal(l.rewritten(), true);
  l.write('\r\x1b[Kfinished\n');
  assert.equal(lines[1].map((r) => r.text).join(''), 'finished');
  l.write('ab\bX');
  assert.equal(l.text, 'aX');
});

test('a flood of lines is read as a letter at a time reads it, however it comes in pieces', () => {
  const fed = 'one\ntwo\n\x1b[31mred\x1b[0m plain\nthree\r3\n\tx\nhalf' + 'y\n'.repeat(50) + '\x1b[1mbold\nstill\n\x1b[0mé😀\nend';
  const read = (pieces: string[]) => {
    const said: string[] = [];
    const l = new LineState((rs) => said.push(rs.map((r) => `${r.st}:${r.text}`).join('|')), (t, st) => said.push(...t.slice(0, -1).split('\n').map((line) => (line ? `${st}:${line}` : ''))));
    for (const p of pieces) l.write(p);
    return [...said, `under way ${l.runs.map((r) => `${r.st}:${r.text}`).join('|')}`];
  };
  // As written, and as a terminal sends it, a carriage return before each line feed.
  for (const text of [fed, fed.replaceAll('\n', '\r\n')]) {
    const one = read([...text]);
    assert.equal(one.at(-1), 'under way 0:end');
    assert.deepEqual(read([text]), one);
    for (let at = 1; at < text.length; at++) assert.deepEqual(read([text.slice(0, at), text.slice(at)]), one);
  }
});

test('the lines a terminal sends are handed on whole, not a letter at a time', () => {
  const told: string[] = [];
  const l = new LineState(() => {}, (text) => told.push(text));
  l.write('first\r\none\r\ntwo\r\n\r\nthree\r\nhalf');
  assert.deepEqual(told, ['one\ntwo\n\nthree\n']);
  assert.equal(l.text, 'half');
});

test('a line has a longest length, however it grows or wherever the cursor is sent', () => {
  for (const move of ['\x1b[999999999C', '\x1b[999999999G']) {
    let ended = 0;
    const line = new LineState(rs => { ended += rs.reduce((n, r) => n + r.text.length, 0); });
    line.write(`${move}x${move}y`);
    assert.ok(ended + line.text.length <= 2 * LineState.LONGEST);
  }
  // A flood without a line end: read whole after each piece, as the Prompt does to find its prompt line.
  let ended = 0, read = 0;
  const line = new LineState(rs => { ended += rs.reduce((n, r) => n + r.text.length, 0); });
  for (let i = 0; i < 10_000; i++) { line.write('.'.repeat(1000)); read += line.text.length; }
  assert.equal(ended + line.text.length, 10_000_000);
  assert.ok(read < 10_000 * (LineState.LONGEST + 1000));
});
