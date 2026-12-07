import assert from 'node:assert/strict';
import {test} from 'node:test';
import {RemoteError} from './errors.ts';
import {failure} from './host.ts';

test('the host preserves Remote status and detail; a local error with identical words stays local', () => {
  for (const status of [401, 402, 503]) {
    const detail = {operation: 'this call'};
    const error = failure({error: 'same words', status, detail});
    assert.ok(error instanceof RemoteError);
    assert.equal(error.status, status);
    assert.deepEqual(error.detail, detail);
  }
  assert.equal(failure({error: 'same words'}).constructor, Error);
});
