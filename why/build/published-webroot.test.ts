import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, unlinkSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {test} from 'node:test';
import {readLaunch} from '../../ricebox/distribution/format/activation.ts';
import type {Index} from '../../ricebox/distribution/format/manifest.ts';
import {packOf} from '../../ricebox/distribution/format/pack.ts';
import {publishedCpuPath, publishedWorkerPath} from '../../ricebox/distribution/format/worker-route.ts';
import {pinnedRiceboxArtifact} from './ricebox-artifact.ts';
import {pinnedBrowserRoot, publishedWebroot} from './published-webroot.ts';

const hash = (data: Uint8Array) => createHash('sha256').update(data).digest();
const sha = (data: Uint8Array) => hash(data).toString('hex');
const rootId = '1'.repeat(64);
function fixture(directory: string, {version = '0.0.0', name = 'test'} = {}) {
  const raw = Buffer.from('canonical bash');
  const maker = Buffer.from('maker'), support = Buffer.from('support'), wasm = Buffer.from('shell wasm');
  const blob = (bytes: Buffer) => ({path: 'blobs/' + sha(bytes) + '.bin', sha256: sha(bytes), size: bytes.length});
  const pack = packOf([raw], hash);
  const file = {path: '/usr/bin/bash', pack: 0, at: pack.at[0]!, len: raw.length, raw: true, size: raw.length, mode: 0o755};
  const origin = pack.name.slice(0,-5) + '_' + file.at + '_' + file.len;
  const translator = {name, version, ...blob(support), bytes: support.length + 8, wasm: rootId};
  const index: Index = {name, version, sha256: rootId, codec: 'zstd', translator, translations: [],
    packs: [{name: pack.name, bytes: pack.bytes.length, owner: 'test'}], files: [file],
    dirs: [{path: '/dev', mode: 0o755}], links: [{path: '/bin', target: 'usr/bin'}],
    execution: {maker: blob(maker), programs: [{path: file.path, sha256: sha(raw),
      wasm: {...blob(wasm), bytes: wasm.length}, association: {version: 1, origin, mode: 'whole', sourceBytes: raw.length, sourceSha256: sha(raw)}}]}};
  for (const dir of ['blobs','packs']) mkdirSync(join(directory, dir));
  for (const bytes of [maker, support, wasm]) writeFileSync(join(directory, blob(bytes).path), bytes);
  writeFileSync(join(directory, 'packs', pack.name), pack.bytes);
  writeFileSync(join(directory, 'muk.json'), JSON.stringify(blob(maker)));
  const manifest = (candidate = index) => {
    const bytes = Buffer.from(JSON.stringify(candidate)), digest = sha(bytes);
    const path = 'index-' + digest + '.json';
    writeFileSync(join(directory, path), bytes);
    writeFileSync(join(directory, 'webroot.json'), JSON.stringify({name, version, sha256: rootId, file: 'demo.tar', bytes: 16,
      root: {name, profile: ''}, translator: {name, version}, index: {path, sha256: digest, size: bytes.length}}));
    return digest;
  };
  return {index, pack, manifest, maker: blob(maker)};
}

test('the selected WHY build owns one canonical Bash startup inode and publishes no archive manifests', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'why-indexed-proof-'));
  try {
    const {index, pack, manifest, maker} = fixture(dir), expected = manifest();
    const release = await pinnedBrowserRoot(dir, expected), launch = readLaunch(release.activation.body);
    assert.equal(launch.root.generation, expected);
    assert.equal(launch.program, '/usr/bin/bash');
    assert.equal(launch.first?.path, launch.program);
    assert.equal(launch.root.maker.path, maker.path);
    assert.ok(release.pages.size > 1);
    const names = new Set<string>();
    release.visit(name => names.add(name));
    assert.ok(names.has('packs/' + pack.name) && names.has(maker.path));
    assert.ok([...names].every(n => /^(namespace|packs|blobs)\//.test(n)));
    assert.ok(![...names].some(n => /^(?:muk|webroot|index-.*)\.json$/.test(n)));
    await assert.rejects(pinnedBrowserRoot(dir, '2'.repeat(64)), /trusted SHA-256/);
    await assert.rejects(pinnedBrowserRoot(dir, manifest({...index, execution: undefined})), /published execution root/);
    // Same physical bytes, but separate logical slot is not the Bash inode
    // the activation is permitted to bind.
    await assert.rejects(pinnedBrowserRoot(dir, manifest({...index, packs: [...index.packs, index.packs[0]!],
      files: [...index.files, {...index.files[0]!, path: '/bin/bash', pack: 1}], links: []})), /canonical Bash startup inode/);
    await assert.rejects(pinnedBrowserRoot(dir, manifest({...index, links: [{path: '/bin', target: 'bin'}]})), /symlink depth/);
    manifest();
    const old = Uint8Array.from(pack.bytes);
    pack.bytes[pack.bytes.length - 1] ^= 1;
    writeFileSync(join(dir, 'packs', pack.name), pack.bytes);
    assert.throws(() => release.visit(() => {}), /not the file its table names/);
    writeFileSync(join(dir, 'packs', pack.name), old);
    assert.throws(() => publishedWebroot('native', dir, expected), /in a web build/);
    assert.throws(() => publishedWebroot('web', dir, undefined), /requires both/);
  } finally { rmSync(dir, {recursive: true, force: true}); }
});

test('a separately pinned Ricebox package fixes the Worker bytes and prepared guest in WHY', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'why-ricebox-package-'));
  try {
    const payload = join(dir, 'payload'), guest = join(payload, 'guest');
    mkdirSync(guest, {recursive: true});
    const root = fixture(guest, {version: '0.0.1', name: 'ricebox'});
    const indexSha256 = root.manifest();
    // These are synthetic test buffers, not a real browser execution.
    const members = [[publishedWorkerPath, 'published by Ricebox'], [publishedCpuPath, 'published CPU']] as const;
    const files = members.map(([path, code], n) => {
      const file = 'worker-' + n + '.js', body = Buffer.from(code);
      writeFileSync(join(payload, file), body);
      return {path, file, size: body.length, sha256: sha(body)};
    });
    const m = {schema: 1, version: '0.0.1', guest: {directory: 'guest', indexSha256, rootSha256: rootId,
      webrootSha256: sha(readFileSync(join(guest, 'webroot.json'))), mukSha256: sha(readFileSync(join(guest, 'muk.json')))},
      worker: {v: 1, profiles: ['indexed-aot-v1', 'indexed-sods-v1'], files}};
    const pin = (value = m) => {
      const raw = Buffer.from(JSON.stringify(value));
      writeFileSync(join(payload, 'manifest.json'), raw);
      return sha(raw);
    };
    const expected = pin();
    const packageRoot = pinnedRiceboxArtifact(dir, expected);
    assert.equal(packageRoot.indexSha256, indexSha256);
    assert.equal(packageRoot.execProfile, 'indexed-sods-v1');
    assert.deepEqual([...packageRoot.workers].map(([path, b]) => [path, b.toString()]), members);
    const receipt = JSON.parse(packageRoot.receipt);
    assert.equal(receipt.manifestSha256, expected);
    assert.equal(receipt.execProfile, 'indexed-sods-v1');
    assert.deepEqual(receipt.worker.profiles, m.worker.profiles);
    assert.equal(receipt.guest.indexSha256, indexSha256);
    assert.equal(receipt.worker.files[0].sha256, files[0]!.sha256);
    const configured = publishedWebroot('web', packageRoot.guest, packageRoot.indexSha256, packageRoot);
    assert.equal(configured.name, 'why-indexed-browser');
    const ready = await pinnedBrowserRoot(packageRoot.guest, packageRoot.indexSha256, packageRoot);
    const launch = readLaunch(ready.activation.body);
    assert.equal(launch.root.generation, indexSha256);
    assert.equal(launch.execProfile, 'indexed-sods-v1');
    assert.equal(launch.first, null);
    const declared = new Map<string, Buffer>();
    ready.visit((name, bytes) => declared.set(name, bytes));
    assert.deepEqual(declared.get('packs/' + root.pack.name), Buffer.from(root.pack.bytes));
    for (const [path, bytes] of declared) if (path.startsWith('packs/') || path.startsWith('blobs/')) {
      assert.deepEqual(bytes, readFileSync(join(guest, path)));
    }

    assert.throws(() => pinnedRiceboxArtifact(dir, undefined), /requires both/);
    assert.throws(() => pinnedRiceboxArtifact(dir, '2'.repeat(64)), /wrong SHA-256 for manifest.json/);
    assert.throws(() => pinnedRiceboxArtifact(dir, pin({...m, version: '0.6.5'})), /requires Ricebox 0.0.1/);
    assert.throws(() => pinnedRiceboxArtifact(dir, pin({...m, guest: {...m.guest, indexSha256: '2'.repeat(64)}})), /guest identity/);
    for (const profiles of [undefined, ['indexed-aot-v1'], ['indexed-sods-v1', 'indexed-sods-v1']]) {
      assert.throws(() => pinnedRiceboxArtifact(dir, pin({...m, worker: {...m.worker, profiles} as typeof m.worker})), /requires Ricebox Worker profile indexed-sods-v1/);
    }
    assert.throws(() => pinnedRiceboxArtifact(dir, pin({...m, worker: {...m.worker, files: [files[0]!, files[0]!]}})), /duplicate/);
    assert.throws(() => pinnedRiceboxArtifact(dir, pin({...m, worker: {...m.worker, files: [files[0]!]}})), /CPU entry/);
    assert.throws(() => pinnedRiceboxArtifact(dir, pin({...m, worker: {...m.worker,
      files: [{...files[0]!, file: '../worker-0.js'}, files[1]!]}})), /invalid asset path/);
    pin();
    const owner = join(payload, files[0]!.file);
    writeFileSync(owner, Buffer.alloc(files[0]!.size, 1));
    assert.throws(() => pinnedRiceboxArtifact(dir, expected), /wrong SHA-256 for worker-0.js/);
    assert.equal(packageRoot.workers.get(publishedWorkerPath)?.toString(), members[0][1], 'a staged snapshot must not change');
    unlinkSync(owner);
    symlinkSync(join(payload, files[1]!.file), owner);
    assert.throws(() => pinnedRiceboxArtifact(dir, expected), /not a plain file/);

    const maker = join(guest, 'muk.json');
    writeFileSync(maker, Buffer.concat([readFileSync(maker), Buffer.from('\n')]));
    assert.throws(() => ready.visit(() => {}), /guest metadata changed: muk.json/);
  } finally { rmSync(dir, {recursive: true, force: true}); }
});
