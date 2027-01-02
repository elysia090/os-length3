import assert from 'node:assert/strict';
import {test} from 'node:test';
import {Plain} from './plain.ts';

const SAID = 'one\r\n\x1b[1;31mred\x1b[0m\rtwo\x1b(Bthree\r\n\x1b[?25h語\x1b[K\n';

test('what was printed reads the same wherever it is cut', () => {
  const whole = new Plain(), want = whole.feed(SAID) + whole.end();
  assert.equal(want, 'one\nred\ntwothree\n語\n');
  for (let a = 0; a <= SAID.length; a++) for (let b = a; b <= SAID.length; b++) {
    const plain = new Plain();
    assert.equal(plain.feed(SAID.slice(0, a)) + plain.feed(SAID.slice(a, b)) + plain.feed(SAID.slice(b)) + plain.end(), want, `${a} ${b}`);
  }
});

test('a line end held at the end is one; a sequence that never ends holds nothing back', () => {
  const plain = new Plain();
  assert.equal(plain.feed('x\r'), 'x');
  assert.equal(plain.end(), '\n');
  assert.equal(plain.feed('y\x1b[3'), 'y');
  assert.equal(plain.end(), '');
  assert.ok(plain.feed('\x1b[' + '1'.repeat(1000)).length > 0);
});
