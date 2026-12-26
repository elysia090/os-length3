import assert from 'node:assert/strict';
import test from 'node:test';
import {fileURLToPath} from 'node:url';
import {buildSystemPromptWorker} from '../system-worker.ts';

test('the system Worker is one file, and the same one each time', async () => {
  const repository = fileURLToPath(new URL('../../../../', import.meta.url));
  const first = await buildSystemPromptWorker(repository);
  assert.deepEqual(await buildSystemPromptWorker(repository), first);
  assert.doesNotMatch(first.toString('utf8'), /^import\s.+from\s/m);
});
