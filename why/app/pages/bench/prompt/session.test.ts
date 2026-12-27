import assert from 'node:assert/strict';
import {test} from 'node:test';
import {startMessage} from './session.ts';
import type {Box} from '../../../../prompt/userland.ts';

test("a repo's Prompt starts in its box, with the repo's files and their changes given back", () => {
  const file = {path: '/root/repo/readme', bytes: Uint8Array.of(1, 2, 3), mode: 0o644}, box: Box = {config: '{}', words: ['run', 'box']};
  const start = startMessage('repo', {files: [file], dirs: ['/root/repo/empty'], complete: true}, box);
  assert.equal(start.type, 'start');
  assert.equal(start.box, box);
  assert.equal(start.files?.at(-1), file, "the repo's files come after the person's settings");
  assert.deepEqual(start.dirs, ['/root/repo/empty']);
  assert.equal(start.mirror, '/root/repo');
  assert.equal(start.drawsInput, true);
});
