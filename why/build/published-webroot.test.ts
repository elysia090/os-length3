import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {mkdirSync, mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {fileURLToPath} from 'node:url';
import {test} from 'node:test';
import {readLaunch} from '../../ricebox/distribution/format/activation.ts';
import type {Index} from '../../ricebox/distribution/format/manifest.ts';
import {packOf} from '../../ricebox/distribution/format/pack.ts';
import {pinnedBrowserRoot, publishedWebroot} from './published-webroot.ts';
import {browserProfile, previewEnvironment} from '../test/app/browser-profile.ts';

const hash = (data: Uint8Array) => createHash('sha256').update(data).digest();
const sha = (data: Uint8Array) => hash(data).toString('hex');
const rootId = '1'.repeat(64), version = '0.0.0', name = 'test';
function fixture(directory: string) {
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

test('the indexed selftest cannot select its ordinary web artifact or inspect an unrelated root', () => {
  const repository = fileURLToPath(new URL('../..', import.meta.url));
  const archive = browserProfile(repository, {});
  const env = {WHY_INDEXED_WEBROOT: 'verified/source', WHY_INDEXED_WEBROOT_SHA256: '1'.repeat(64)};
  const indexed = browserProfile(repository, env);
  assert.deepEqual(archive, {kind: 'archive', root: join(repository, 'why/app/public/webroot'), out: join(repository, 'why/test/app/.dist')});
  assert.deepEqual(indexed, {kind: 'indexed', root: join(repository, 'verified/source'), out: join(repository, 'why/test/app/.dist-indexed')});
  for (const incomplete of [{WHY_INDEXED_WEBROOT: env.WHY_INDEXED_WEBROOT}, {WHY_INDEXED_WEBROOT_SHA256: env.WHY_INDEXED_WEBROOT_SHA256},
    {...env, WHY_INDEXED_WEBROOT_SHA256: 'bad'}, {...env, WHY_INDEXED_WEBROOT: ''}]) {
    assert.throws(() => browserProfile(repository, incomplete), /needs both/);
  }
});

test('real Vite preview serves a prebuilt indexed artifact only after the build-only inputs are removed', () => {
  const root = mkdtempSync(join(tmpdir(), 'why-indexed-preview-'));
  try {
    const out = join(root, 'out'), source = join(root, 'source');
    mkdirSync(out);
    mkdirSync(source);
    writeFileSync(join(out, 'index.html'), '<h1>Already built</h1>');
    const repository = fileURLToPath(new URL('../..', import.meta.url));
    const flags = {WHY_INDEXED_WEBROOT: source, WHY_INDEXED_WEBROOT_SHA256: '1'.repeat(64)};
    const env = {...process.env, TAURI_ENV_PLATFORM: undefined, ...flags, VITE_LENGTH3_REMOTE: ''};
    const probe = `
      import {preview} from 'vite';
      const server = await preview({configFile: 'why/app/vite.config.ts', build: {outDir: process.argv[1]},
        preview: {host: '127.0.0.1', port: 0, strictPort: true}});
      try {
        const response = await fetch('http://127.0.0.1:' + server.httpServer.address().port + '/');
        if (!response.ok) throw new Error('preview did not serve the artifact');
        console.log(JSON.stringify([await response.text(), response.headers.get('cross-origin-opener-policy')]));
      } finally { await server.close(); }
    `;
    const run = (childEnv: NodeJS.ProcessEnv) => spawnSync(process.execPath, ['--input-type=module', '--eval', probe, out],
      {cwd: repository, env: childEnv, encoding: 'utf8', timeout: 20_000});
    const incorrect = run(env);
    assert.notEqual(incorrect.status, 0);
    assert.match(incorrect.stderr, /production build profile; serve the built artifact/);
    const correct = run(previewEnvironment(env));
    assert.equal(correct.status, 0, correct.stderr || String(correct.error));
    assert.deepEqual(JSON.parse(correct.stdout.trim()), ['<h1>Already built</h1>', 'same-origin']);
    assert.equal(env.WHY_INDEXED_WEBROOT, source);
    assert.equal(env.WHY_INDEXED_WEBROOT_SHA256, flags.WHY_INDEXED_WEBROOT_SHA256);
  } finally { rmSync(root, {recursive: true, force: true}); }
});
