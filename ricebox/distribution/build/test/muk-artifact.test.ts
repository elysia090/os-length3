import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {test, type TestContext} from 'node:test';
import {stagePromptMuk, writeMuk} from '../muk-artifact.ts';

const wasm = Uint8Array.of(0, 97, 115, 109, 1, 0, 0, 0);
const hash = (bytes: Uint8Array) => createHash('sha256').update(bytes).digest('hex');

function published(t: TestContext) {
  const directory = mkdtempSync(join(tmpdir(), 'muk-publication-'));
  t.after(() => rmSync(directory, {recursive: true, force: true}));
  mkdirSync(join(directory, 'blobs'));
  const maker = writeMuk(directory, wasm);
  const root = 'b'.repeat(64);
  const encoded = new TextEncoder().encode(JSON.stringify({sha256: root, version: '1', translations: [], execution: {maker, programs: []}}));
  const sha256 = hash(encoded), path = 'index-' + sha256 + '.json';
  writeFileSync(join(directory, path), encoded);
  writeFileSync(join(directory, 'webroot.json'), JSON.stringify({sha256: root, version: '1', index: {path, sha256, size: encoded.byteLength}}));
  return {directory, path, maker, descriptor: readFileSync(join(directory, 'muk.json'))};
}

test('published Prompt build preserves the indexed maker and does not stage a native one', t => {
  const {directory, maker, descriptor} = published(t);
  const blobs = readdirSync(join(directory, 'blobs'));
  assert.deepEqual(stagePromptMuk(directory), maker);
  assert.deepEqual(readFileSync(join(directory, 'muk.json')), descriptor);
  assert.deepEqual(readdirSync(join(directory, 'blobs')), blobs);
});

test('published Prompt build rejects invalid maker and index without rewriting the maker', t => {
  const {directory, path, maker, descriptor} = published(t);
  writeFileSync(join(directory, maker.path), wasm.map(byte => byte ^ 1));
  assert.throws(() => stagePromptMuk(directory), /staged maker integrity mismatch/);
  assert.deepEqual(readFileSync(join(directory, 'muk.json')), descriptor);
  writeFileSync(join(directory, path), '{}');
  assert.throws(() => stagePromptMuk(directory), /staged webroot index integrity mismatch/);
  assert.deepEqual(readFileSync(join(directory, 'muk.json')), descriptor);
});
