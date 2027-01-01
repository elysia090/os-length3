import assert from 'node:assert/strict';
import {test} from 'node:test';
import {turns} from '../src/sdk/turn.ts';

test('a timer comes due between turns, however fast they follow each other', async () => {
  const owner = turns();
  const start = performance.now();
  let fired = Infinity, taken = 0;
  setTimeout(() => { fired = taken; }, 1);
  while (fired === Infinity && performance.now() - start < 5000) {
    const until = performance.now() + 1;
    while (performance.now() < until);
    await owner.next();
    taken++;
  }
  owner.close();
  assert.ok(fired < 20, `the timer waited for ${fired} turns`);
});
