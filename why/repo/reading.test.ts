import assert from 'node:assert/strict';
import {test} from 'node:test';
import {lineCount} from './reading.ts';

test('lines are counted like an editor', () => {
  assert.equal(lineCount(''), 0);
  assert.equal(lineCount('a'), 1);
  assert.equal(lineCount('a\n'), 1);
  assert.equal(lineCount('a\nb'), 2);
  assert.equal(lineCount('\n\n'), 2);
});
