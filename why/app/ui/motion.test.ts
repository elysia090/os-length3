import assert from 'node:assert/strict';
import {readdirSync, readFileSync} from 'node:fs';
import {test} from 'node:test';
import {readTime, SPRING} from './motion.ts';

test('no sheet moves a thing by another curve, or in a time of its own', () => {
  const dir = new URL('../styles/', import.meta.url);
  for (const name of readdirSync(dir).filter((n) => n.endsWith('.css'))) {
    const css = readFileSync(new URL(name, dir), 'utf8');
    if (name === 'tokens.css') { assert.ok(css.includes(`--spring: ${SPRING};`), 'tokens.css --spring is motion.ts SPRING'); continue; }
    for (const [decl] of css.matchAll(/(?:transition|animation)(?:-duration|-timing-function)?: [^;}]*/g)) {
      // (What goes round for as long as it is there, a caret's blink or the Agent's wait, is not a move.)
      if (/infinite|steps\(/.test(decl)) continue;
      assert.doesNotMatch(decl, /cubic-bezier|ease|linear|\ball\b|(?<![\w.(-])\d*\.?\d+m?s\b/, `${name}: ${decl}`);
    }
  }
});

test('words shown for a moment stay long enough to be read once', () => {
  assert.equal(readTime('OK'), 500);
  assert.equal(readTime('コピーしました'), 1750);
  assert.equal(readTime('Delete this post?'), 1000);
  assert.equal(readTime('Fix: 件名'), Math.ceil(1000 * (2 / 4 + 5 / 17)));
});
