import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {test} from 'node:test';
import {buildPublishedNamespace, launchPublished} from '../../deployment/indexed.ts';
import {type About, type Index} from '../../format/manifest.ts';
import {pagePath} from '../../format/namespace.ts';
import {packOf} from '../../format/pack.ts';
import {indexedMount} from '../../../sods/runtime/linux.ts';
import {indexedTree} from '../indexed-tree.ts';

const enc = new TextEncoder(), dec = new TextDecoder();
const hash = (b: Uint8Array) => new Uint8Array(createHash('sha256').update(b).digest());
const sha = (b: Uint8Array) => Buffer.from(hash(b)).toString('hex');
const mode = 0o755, generation = '0'.repeat(64), base = 'https://test.invalid/ricebox/';

function fixture() {
  const raw = enc.encode('begin'), packed = enc.encode('zip');
  const pack = packOf([raw, packed], hash);
  const f = (path: string, i: number | null) => ({
    path, mode, size: i === null ? 0 : raw.length, pack: 0, at: i === null ? 0 : pack.at[i]!,
    len: i === null ? 0 : i === 0 ? raw.length : packed.length, raw: i !== 1,
  });
  const files = Array.from({length: 172}, (_, i) => f('/etc/deep/name-' + String(i).padStart(3, '0'), null));
  files.push(f('/bin/program', 0), f('/usr/bin/alias', 0), f('/etc/file', 1), f('/etc/empty', null), f('/etc/other-empty', null));
  const blob = {path: 'blobs/' + generation + '.bin', sha256: generation, size: 8};
  const name = 'demo', version = '0', about: About = {name, version, file: 'demo.tar', bytes: 42,
    root: {name, profile: ''}, sha256: generation, translator: {name, version},
    index: {sha256: generation, path: 'index-' + generation + '.json', size: 42}};
  const origin = pack.name.slice(0, -5) + '_' + pack.at[0] + '_' + raw.length;
  const index: Index = {name, version, sha256: generation, codec: 'zstd', files, translations: [],
    packs: [{name: pack.name, bytes: pack.bytes.length, owner: 'test'}],
    dirs: ['/dev','/proc','/etc','/etc/deep','/bin','/usr/bin'].map(path => ({path, mode})),
    links: [{path: '/bin/sh', target: 'program'}, {path: '/etc/up', target: '../bin/sh'}],
    translator: {...blob, name, version, bytes: 8, wasm: generation}, execution: {maker: blob,
      programs: [{path: '/bin/program', sha256: sha(raw), wasm: {...blob, bytes: 8},
        association: {version: 1, mode: 'whole', origin, sourceBytes: raw.length, sourceSha256: sha(raw)}}]}};
  const pages = new Map<string, Buffer>();
  const build = (i = index) => buildPublishedNamespace(about, i, (n, at, len) => {
    assert.equal(n, pack.name);
    return pack.bytes.subarray(at, at + len);
  }, (n, bytes) => pages.set(n, bytes));
  const {namespace} = build();
  return {raw, packed, pack, pages, index, namespace, origin, build};
}

test('boot spines touch no unrelated directory; an authenticated extent alone loads raw and compressed payloads', async () => {
  const {raw, packed, pack, pages, index, origin, namespace} = fixture();
  const pinned = await launchPublished(namespace, '/bin/program', '/bin/sh',
    index.execution!.programs[0]!, path => pages.get(path)!);
  const body: {seed: Record<string, string>} = JSON.parse(pinned.body);
  const reads: [string, number, number][] = [];
  let inflate = 0;
  const root = indexedTree(namespace, new Uint8Array([7]), base, {sha256: hash, unzstd(b, size) {
    inflate++; assert.deepEqual(b, packed); assert.equal(size, raw.length); return raw.slice();
  }}, new AbortController().signal, (url, at, len) => {
    const p = url.slice(base.length);
    reads.push([p, at, len]);
    return {status: 206, bytes: new Uint8Array((p.startsWith('packs/') ? pack.bytes : pages.get(p))!.subarray(at, at + len))};
  }, new Map(Object.entries(body.seed).map(([key, value]) => [key, enc.encode(value)])));
  const {vfs} = root, refs = root.materialized();
  assert.equal(reads.length, 0);
  assert.ok(refs < 9, 'boot must not allocate dormant entries');
  assert.equal(vfs.dir('/dev'), vfs.devices.root);
  const a = vfs.file('/bin/sh'), b = vfs.file('/etc/up'), c = vfs.file('/usr/bin/alias');
  assert.equal(a, b); assert.equal(b, c); assert.equal(a.nlink, 2); assert.equal(a.version, 0);
  assert.equal(a.origin, origin); assert.equal(root.known.get(origin)?.program.path, '/bin/program');
  assert.ok(!reads.some(([path]) => path.startsWith('packs/')));
  assert.equal(vfs.file('/etc/empty').size, 0);
  assert.notEqual(vfs.file('/etc/empty'), vfs.file('/etc/other-empty'));
  assert.equal(dec.decode(a.bytes()), 'begin');
  assert.equal(dec.decode(c.bytes()), 'begin');
  assert.equal(dec.decode(vfs.readFile('/etc/file')), 'begin');
  assert.equal(inflate, 1);
  assert.deepEqual(reads.filter(([path]) => path.startsWith('packs/')).map(([,at,len]) => [at,len]), [[pack.at[0]!, raw.length],[pack.at[1]!, packed.length]]);
  assert.deepEqual(root.fingerprints(raw.length), [sha(raw)]);
  assert.equal(root.fingerprints(6564), undefined);
});

test('page corruption, a broken pack member and abort are distinct from a proven missing path', () => {
  const {pack, pages, namespace, raw} = fixture();
  const end = new AbortController(), reads: string[] = [];
  let corruptPage = true, corruptBody = true, reenter = false, reentry = 0;
  let load: (() => unknown) | undefined;
  const root = indexedTree(namespace, new Uint8Array([7]), base, {sha256: hash, unzstd: () => raw.slice()}, end.signal, (url, at, len) => {
    const path = url.slice(base.length);
    reads.push(path);
    if (reenter) {
      reenter = false;
      assert.throws(() => load?.(), /Reentrant published namespace acquisition/);
      reentry++;
    }
    const from = path.startsWith('packs/') ? pack.bytes : pages.get(path)!;
    const bytes = new Uint8Array(from.subarray(at, at + len));
    if ((corruptBody && path.startsWith('packs/')) || (corruptPage && path.startsWith('namespace/') && path !== pagePath(namespace.tree.page!))) {
      bytes[bytes.length - 1] ^= 1;
    }
    return {status: 206, bytes};
  });
  load = () => root.vfs.find('/bin/program');
  reenter = true;
  assert.throws(load, /Wrong published namespace digest/);
  assert.equal(reentry, 1);
  corruptPage = false;
  assert.equal(typeof root.vfs.find('/bin/nonexistent'), 'number');
  assert.throws(() => root.vfs.readFile('/bin/program'), {errno: 5});
  corruptBody = false;
  assert.deepEqual(root.vfs.readFile('/bin/program'), raw);
  end.abort(new Error('retired'));
  const have = reads.length;
  assert.throws(() => root.vfs.find('/etc/deep/name-001'), /retired/);
  assert.equal(reads.length, have);
});

test('the overlay keeps whiteouts and order without reading dormant siblings; old inode identity is not rebound', () => {
  const {pack, pages, namespace, raw} = fixture();
  const reads: string[] = [], end = new AbortController();
  const root = indexedTree(namespace, Uint8Array.of(7), base, {sha256: hash, unzstd: () => raw.slice()}, end.signal,
    (url, at, len) => {
      const p = url.slice(base.length); reads.push(p);
      return {status: 206, bytes: new Uint8Array((p.startsWith('packs/') ? pack.bytes : pages.get(p))!.subarray(at, at + len))};
    });
  const names = root.vfs.dir('/etc/deep').entries;
  assert.equal(names.size, 172);
  const before = reads.length, count = root.materialized();
  assert.equal(indexedMount.namesAfter(names, 'name-110')!.next().value, 'name-111');
  assert.ok(reads.length - before <= 2);
  assert.equal(root.materialized(), count);
  assert.equal(names.delete('name-111'), true);
  assert.equal(names.delete('name-111'), false);
  assert.equal(names.has('name-111'), false);
  const overlay = root.vfs.writeFile('/etc/deep/name-111+', 'overlay');
  assert.equal(names.get('name-111+'), overlay);
  assert.equal(names.size, 172);
  const next = indexedMount.namesAfter(names, 'name-110')!;
  assert.equal(next.next().value, 'name-111+'); assert.equal(next.next().value, 'name-112');
  const replace = root.vfs.writeFile('/etc/deep/name-111', 'return');
  assert.equal(names.get('name-111'), replace); assert.equal(names.size, 173);
  const a = root.vfs.file('/bin/program'), b = root.vfs.file('/usr/bin/alias');
  assert.notEqual(root.vfs.writeFile('/bin/program', 'replace'), b);
  assert.notEqual(root.vfs.file('/bin/sh'), a);
  assert.equal(b, a); assert.deepEqual(b.bytes(), raw);
  const prior = reads.length;
  names.clear();
  assert.equal(names.size, 0); assert.equal(names.has('name-130'), false);
  assert.equal(reads.length, prior, 'clearing one directory must not load its remaining base pages');
});

test('the release producer rejects changed row bounds and nonempty device mounts before emission', () => {
  const {build, index} = fixture();
  assert.throws(() => build({...index, files: index.files.map(f => f.path === '/bin/program' ? {...f, at: f.at + 1} : f)}), /pack (?:extent|table)/);
  assert.throws(() => build({...index, links: [...index.links, {path: '/dev/duplicate', target: '/bin/program'}]}), /empty mountpoint/);
});
