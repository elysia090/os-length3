// Run the shell from a prepared release using the Muk shipped alongside it.
import assert from 'node:assert/strict';
import {test} from 'node:test';
import {mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {createHash} from 'node:crypto';
import {execFileSync} from 'node:child_process';
import {openDistribution} from '../../deployment/local.ts';
import {blobAsset} from '../../format/manifest.ts';
import type {Asked} from '../programs.ts';

const requestedRoot = () => {
  const source = process.env.RICEBOX_RELEASE_DIR;
  assert.ok(source, 'Set RICEBOX_RELEASE_DIR to a prepared web root');
  return resolve(source);
};
const command = (web: string, muk?: string): Asked => ({
  web, path: '/usr/bin/sh', args: ['-c', 'printf root-ok'], translator: '', fresh: false, kept: null, muk,
});
const run = (request: Asked) => {
  const script = fileURLToPath(new URL('../programs.ts', import.meta.url));
  return JSON.parse(execFileSync(process.execPath, [script, '--child', JSON.stringify(request)], {
    env: {...process.env, SODS_INLINE: '1'}, encoding: 'utf8', timeout: 60_000, maxBuffer: 1 << 20,
  }));
};

test('a release root runs its shell through Muk', {timeout: 60_000}, () => {
  const web = requestedRoot();
  const descriptor = blobAsset(JSON.parse(readFileSync(join(web, 'muk.json'), 'utf8')));
  const muk = join(web, descriptor.path);
  const bytes = readFileSync(muk);
  assert.equal(bytes.length, descriptor.size);
  assert.equal(createHash('sha256').update(bytes).digest('hex'), descriptor.sha256);
  const release = openDistribution(web);
  const published = !!release.index.execution;
  try { release.checkAll(); }
  finally { release.close(); }
  const result = run(command(web, published ? undefined : muk));
  assert.deepEqual({status: result.status, stdout: result.stdout, stderr: result.stderr, error: result.error},
    {status: 0, stdout: 'root-ok', stderr: '', error: null});
});

test('published release shell refuses missing or corrupt BusyBox rather than translating its ELF', {timeout: 60_000}, t => {
  const web = requestedRoot(), release = openDistribution(web);
  const {execution, translator} = release.index;
  release.close();
  if (!execution) { t.skip('An earlier root has no published executable inventory'); return; }
  const busybox = execution.programs.find(p => p.path === '/usr/bin/busybox')?.wasm;
  assert.ok(busybox && !busybox.framing, 'BusyBox is a published bootstrap monolith');
  const fixture = mkdtempSync(join(tmpdir(), 'published-shell-'));
  t.after(() => rmSync(fixture, {recursive: true, force: true}));
  mkdirSync(join(fixture, 'blobs'));
  for (const file of ['webroot.json', 'muk.json', 'packs', release.about.index.path, execution.maker.path, translator.path]) {
    symlinkSync(join(web, file), join(fixture, file));
  }
  const missing = run(command(fixture));
  assert.match(missing.error ?? '', /could not load deployed Wasm for \/usr\/bin\/busybox/);
  assert.equal(missing.stdout, '');
  const corrupt = readFileSync(join(web, busybox.path));
  corrupt[corrupt.length - 1] ^= 1;
  writeFileSync(join(fixture, busybox.path), corrupt);
  const rejected = run(command(fixture));
  assert.match(rejected.error ?? '', /could not load deployed Wasm for \/usr\/bin\/busybox/);
  assert.equal(rejected.stdout, '');
});
