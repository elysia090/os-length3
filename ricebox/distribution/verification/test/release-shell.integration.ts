// The shell of a prepared root, in a box in the machine beside it, as ../programs.ts runs each of its programs.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {resolve} from 'node:path';
import {openDistribution} from '../../deployment/local.ts';
import {runInMachine} from '../programs.ts';

test('a release root is whole and runs its shell in a box', {timeout: 60_000}, async () => {
  const web = process.env.RICEBOX_RELEASE_DIR;
  assert.ok(web, 'Set RICEBOX_RELEASE_DIR to a prepared web root with its machine');
  const release = openDistribution(resolve(web));
  try { release.checkAll(); } finally { release.close(); }
  const {ms, ...said} = await runInMachine({web: resolve(web), path: '/usr/bin/sh', args: ['-c', 'printf root-ok']});
  assert.ok(ms >= 0);
  assert.deepEqual(said, {status: 0, stdout: 'root-ok', stderr: '', error: null});
});
