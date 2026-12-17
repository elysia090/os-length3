import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {test} from 'node:test';
import {fileURLToPath} from 'node:url';
import type {About, Index, WebExecution} from '../../format/manifest.ts';
import {standIn} from '../../test/fixtures/distribution.ts';
import {nativeTree} from '../inventory.ts';

const sum = (bytes: Uint8Array) => createHash('sha256').update(bytes).digest('hex');
const build = fileURLToPath(new URL('../../build/distribution.ts', import.meta.url));
const verify = fileURLToPath(new URL('../distribution.ts', import.meta.url));

test('release parity binds published executable declarations to the exact packed source', async t => {
  const work = mkdtempSync(join(tmpdir(), 'ricebox-executable-custody-'));
  t.after(() => rmSync(work, {recursive: true, force: true}));
  const out = join(work, 'web'), path = '/usr/bin/busybox';
  // An unmodified ELF can replace the ordinary metadata-only test payload.
  const input = process.env.RICEBOX_CUSTODY_ELF;
  const supplied = input ? readFileSync(input) : undefined;
  if (supplied) assert.equal(supplied.subarray(0, 4).toString(), '\x7fELF');
  const root = standIn(work, '9.9.9', directory => {
    if (supplied) writeFileSync(join(directory, path), supplied);
  });
  // Exercise the real pack producer without compiling a maker or a program.
  const support = join(work, 'support.wasm');
  writeFileSync(support, Buffer.from([0, 97, 115, 109, 1, 0, 0, 0]));
  const made = spawnSync(process.execPath, [build, root, out, '--source-only', '--translator', support], {encoding: 'utf8'});
  assert.equal(made.error, undefined);
  assert.equal(made.status, 0, made.stderr);

  const aboutPath = join(out, 'webroot.json');
  const about = JSON.parse(readFileSync(aboutPath, 'utf8')) as About;
  const legacy = JSON.parse(readFileSync(join(out, about.index.path), 'utf8')) as Index;
  const parity = () => spawnSync(process.execPath, [verify, root, out], {encoding: 'utf8'});
  const original = parity();
  assert.equal(original.error, undefined);
  assert.equal(original.status, 0, original.stderr);
  assert.match(original.stdout, /same: every path, type, mode, link target and sha256/);

  const packed = legacy.files.find(file => file.path === path)!;
  const native = (await nativeTree(root)).entries.find(entry => entry.path === path)!;
  assert.equal(native.type, 'file');
  assert.equal(native.mode, 0o755);
  assert.equal(native.size, packed.size);
  assert.ok(native.sha256);
  if (supplied) {
    assert.equal(native.sha256, sum(supplied));
    t.diagnostic('unmodified source: ' + supplied.length + ' bytes, sha256 ' + native.sha256);
  }
  const pack = legacy.packs[packed.pack]!.name;
  // These opaque image descriptors are never materialized or executed. The
  // source check owns the packed ELF only, not validation of prepared code.
  const descriptor = (label: string) => {
    const size = Buffer.byteLength(label), sha256 = sum(Buffer.from(label));
    return {size, sha256, path: 'blobs/' + sha256 + '.bin'};
  };
  const maker = descriptor('absent maker artifact'), code = descriptor('absent prepared program artifact');
  assert.equal(existsSync(join(out, maker.path)) || existsSync(join(out, code.path)), false);
  const execution: WebExecution = {maker, programs: [{path, sha256: native.sha256, wasm: {...code, bytes: 8},
    association: {version: 1, origin: [pack.slice(0, -5), packed.at, packed.len].join('_'), sourceSha256: native.sha256,
      sourceBytes: packed.size, mode: 'whole'}}]};
  const stage = (change?: (index: Index, program: WebExecution['programs'][number]) => void) => {
    const next = structuredClone(execution), index: Index = {...structuredClone(legacy), execution: next};
    change?.(index, next.programs[0]!);
    const bytes = Buffer.from(JSON.stringify(index)), sha256 = sum(bytes);
    const asset = {path: 'index-' + sha256 + '.json', sha256, size: bytes.length};
    writeFileSync(join(out, asset.path), bytes);
    writeFileSync(aboutPath, JSON.stringify({...about, index: asset}));
  };
  const fails = (message: RegExp) => {
    const result = parity();
    assert.equal(result.error, undefined);
    assert.equal(result.status, 1, result.stdout + result.stderr);
    assert.match(result.stderr, message);
  };

  await t.test('valid declaration passes without opening either prepared artifact', () => {
    stage();
    const result = parity();
    assert.equal(result.error, undefined);
    assert.equal(result.status, 0, result.stderr);
    assert.equal(result.stdout, original.stdout);
  });
  await t.test('a symlink is not the canonical source path', () => {
    stage((_index, program) => { program.path = '/usr/bin/sh'; });
    fails(/\/usr\/bin\/sh must name exactly one canonical file/);
  });
  await t.test('a non-file cannot share the declared source path', () => {
    stage(index => { index.links.push({path, target: 'elsewhere'}); });
    fails(/published executable source is not an unambiguous regular file/);
  });
  await t.test('the source must have the executable mode used by the producer', () => {
    stage(index => { index.files.find(file => file.path === path)!.mode = 0o644; });
    fails(/published executable source must have a valid executable mode/);
  });
  await t.test('a string cannot stand in for the same native mode', () => {
    stage(index => { Object.assign(index.files.find(file => file.path === path)!, {mode: '755'}); });
    fails(/published executable source must have a valid executable mode/);
  });
  await t.test('the source length must match its packed inventory entry', () => {
    stage((_index, program) => { program.association.sourceBytes++; });
    fails(/source length disagrees with its canonical file/);
  });
  await t.test('a self-consistent declaration cannot replace the decoded source digest', () => {
    stage((_index, program) => {
      program.sha256 = program.association.sourceSha256 = '1'.repeat(64);
    });
    fails(new RegExp('sha256 ' + native.sha256 + ' in the packed root; expected ' + packed.size + ' bytes and sha256 ' + '1'.repeat(64)));
  });
  await t.test('ordinary pack integrity still precedes the source receipt', () => {
    stage();
    const filename = join(out, 'packs', pack), bytes = readFileSync(filename);
    bytes[packed.at] ^= 1;
    writeFileSync(filename, bytes);
    fails(/not the file its table names/);
  });
});
