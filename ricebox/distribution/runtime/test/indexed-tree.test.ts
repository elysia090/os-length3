import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {test} from 'node:test';
import {buildPublishedNamespace, launchPublished} from '../../deployment/indexed.ts';
import {type About, type Index} from '../../format/manifest.ts';
import {pagePath, readNamespacePage, readPublishedNamespace} from '../../format/namespace.ts';
import {mountPack} from '../../format/mount.ts';
import {packOf} from '../../format/pack.ts';
import {mountTarget, Vfs, indexedMount, captureExecutableSource} from '../../../tslinux/files.ts';
import {indexedTree} from '../indexed-tree.ts';
import {authenticatePublishedSeed, publishedSeedBytes} from '../published-seed.ts';

const enc = new TextEncoder(), dec = new TextDecoder();
const hash = (b: Uint8Array) => new Uint8Array(createHash('sha256').update(b).digest());
const sha = (b: Uint8Array) => Buffer.from(hash(b)).toString('hex');
const mode = 0o755, generation = '0'.repeat(64), base = 'https://test.invalid/ricebox/';

function fixture(rawText = 'begin') {
  const raw = enc.encode(rawText), packed = enc.encode('zip');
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
  assert.equal(namespace.v, 1);
  const pinned = await launchPublished(namespace, '/bin/program', '/bin/sh',
    index.execution!.programs[0]!, path => pages.get(path)!);
  const body: {seed: Record<string, string>} = JSON.parse(pinned.body);
  const reads: [string, number, number][] = [];
  let inflate = 0, syncHashes = 0;
  const owner = new AbortController().signal;
  const malformed = 'unused: the correct digest, but not a namespace page';
  const seed = await authenticatePublishedSeed({...body.seed,
    ['f'.repeat(64)]: 'unused and not its named digest', [sha(enc.encode(malformed))]: malformed}, owner);
  const root = indexedTree(namespace, new Uint8Array([7]), base, {sha256(bytes) {
    const sum = hash(bytes);
    assert.equal(Object.hasOwn(body.seed, Buffer.from(sum).toString('hex')), false, 'a checked seed is never synchronously rehashed');
    syncHashes++;
    return sum;
  }, unzstd(b, size) {
    inflate++; assert.deepEqual(b, packed); assert.equal(size, raw.length); return raw.slice();
  }}, owner, (url, at, len) => {
    const p = url.slice(base.length);
    reads.push([p, at, len]);
    return {status: 206, bytes: new Uint8Array((p.startsWith('packs/') ? pack.bytes : pages.get(p))!.subarray(at, at + len))};
  }, seed);
  const {vfs} = root, refs = root.materialized();
  assert.equal(reads.length, 0);
  assert.equal(syncHashes, 0);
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
  assert.ok(syncHashes >= 2, 'the subsequent members still require synchronous authentication');
  assert.deepEqual(root.fingerprints(raw.length), [sha(raw)]);
  assert.equal(root.fingerprints(6564), undefined);
});

test('a packed file with the same digest as an embedded page still reads its authenticated extent', async () => {
  const page = JSON.stringify({v: 1, rows: [{kind: 'd', name: 'ordinary', mode, count: 0, nlink: 2, page: null}]});
  const {raw, pack, pages, index, namespace} = fixture(page);
  const pinned = await launchPublished(namespace, '/bin/program', '/bin/sh',
    index.execution!.programs[0]!, path => pages.get(path)!);
  const {seed}: {seed: Record<string, string>} = JSON.parse(pinned.body);
  assert.ok(pack.at[0]! >= 32);
  for (const content of [page, 'rejected content for the same key']) {
    const owner = new AbortController().signal;
    const checked = await authenticatePublishedSeed({...seed, [sha(raw)]: content}, owner);
    const ranges: [string, number, number][] = [], digests: string[] = [];
    const tree = indexedTree(namespace, Uint8Array.of(7), base, {sha256(bytes) {
      const sum = hash(bytes);
      digests.push(Buffer.from(sum).toString('hex'));
      return sum;
    }, unzstd() { throw new Error('unexpected decompression'); }}, owner, (url, at, len) => {
      const path = url.slice(base.length);
      ranges.push([path, at, len]);
      assert.equal(path, 'packs/' + pack.name);
      return {status: 206, bytes: pack.bytes.slice(at, at + len)};
    }, checked);
    assert.deepEqual(ranges, []);
    assert.deepEqual(digests, []);
    assert.deepEqual(tree.vfs.readFile('/bin/program'), raw);
    assert.deepEqual(ranges, [['packs/' + pack.name, pack.at[0]!, raw.length]]);
    assert.deepEqual(digests, [sha(raw)]);
  }
});

test('only exact built-in range responses give their backing to a raw inode', async t => {
  const {raw, packed, pack, pages, index, namespace} = fixture();
  const pinned = await launchPublished(namespace, '/bin/program', '/bin/sh',
    index.execution!.programs[0]!, path => pages.get(path)!);
  const {seed: body}: {seed: Record<string, string>} = JSON.parse(pinned.body);
  const responses: ArrayBuffer[] = [];
  let whole = false;
  class OneResponse {
    status = 206;
    response: ArrayBuffer | null = null;
    #path = '';
    #at = 0;
    #len = 0;
    open(method: string, url: string, asynchronous: boolean): void {
      assert.equal(method, 'GET');
      assert.equal(asynchronous, false);
      this.#path = url.slice(base.length);
    }
    setRequestHeader(name: string, value: string): void {
      assert.equal(name, 'Range');
      const match = /^bytes=([0-9]+)-([0-9]+)$/.exec(value);
      assert.ok(match);
      this.#at = Number(match[1]);
      this.#len = Number(match[2]) + 1 - this.#at;
    }
    send(): void {
      const isPack = this.#path === 'packs/' + pack.name;
      const source = isPack ? pack.bytes : pages.get(this.#path)!;
      this.status = isPack && whole ? 200 : 206;
      this.response = Uint8Array.from(this.status === 200 ? source
        : source.subarray(this.#at, this.#at + this.#len)).buffer;
      if (isPack) responses.push(this.response);
    }
  }
  const descriptor = Object.getOwnPropertyDescriptor(globalThis, 'XMLHttpRequest');
  Object.defineProperty(globalThis, 'XMLHttpRequest', {configurable: true, value: OneResponse});
  t.after(() => {
    if (descriptor) Object.defineProperty(globalThis, 'XMLHttpRequest', descriptor);
    else Reflect.deleteProperty(globalThis, 'XMLHttpRequest');
  });
  let checks = 0, inflates = 0, afterHash: (() => void) | undefined;
  const tools = {sha256(bytes: Uint8Array) {
    checks++; const sum = hash(bytes); afterHash?.(); return sum;
  },
    unzstd(bytes: Uint8Array, size: number) {
      inflates++; assert.deepEqual(bytes, packed); assert.equal(size, raw.length); return raw.slice();
    }};
  const owner = new AbortController();
  const seed = await authenticatePublishedSeed(body, owner.signal);
  const vfs = indexedTree(namespace, Uint8Array.of(7), base, tools, owner.signal, undefined, seed).vfs;
  const file = vfs.file('/bin/program');
  assert.deepEqual([responses.length, checks], [0, 0]);
  assert.deepEqual(file.data, raw);
  const accepted = responses[0]!;
  assert.equal(file.data.buffer, accepted);
  assert.equal(file.release(), raw.length);
  assert.equal(file.heldBytes(), 0);
  assert.deepEqual(file.data, raw);
  assert.equal(file.data.buffer, responses[1]);
  assert.notEqual(responses[1], accepted);
  assert.deepEqual([responses.length, checks], [2, 2]);
  assert.equal(file.release(), raw.length);

  whole = true;
  assert.deepEqual(file.data, raw);
  assert.equal(responses[2]!.byteLength, pack.bytes.length);
  assert.equal(file.data.buffer.byteLength, raw.length);
  assert.notEqual(file.data.buffer, responses[2]);
  new Uint8Array(responses[2]!).fill(0);
  assert.deepEqual(file.data, raw, 'a full-pack view cannot keep or borrow its transport buffer');

  whole = false;
  const compressed = vfs.file('/etc/file');
  assert.deepEqual(compressed.data, raw);
  assert.equal(inflates, 1);
  assert.notEqual(compressed.data.buffer, responses[3]);

  const borrowed = raw.slice();
  const other = new AbortController();
  const otherSeed = await authenticatePublishedSeed(body, other.signal);
  const second = indexedTree(namespace, Uint8Array.of(7), base, tools, other.signal, (url, at, len) => {
    assert.equal(url, base + 'packs/' + pack.name);
    assert.deepEqual([at, len], [pack.at[0], raw.length]);
    return {status: 206, bytes: borrowed};
  }, otherSeed).vfs.file('/bin/program');
  assert.deepEqual(second.data, raw);
  assert.notEqual(second.data.buffer, borrowed.buffer);
  borrowed.fill(0);
  assert.deepEqual(second.data, raw, 'an exact injected response is still borrowed');

  assert.equal(file.release(), raw.length);
  afterHash = () => owner.abort(new Error('retired native range owner'));
  assert.throws(() => file.data, {errno: 5});
  assert.equal(responses.length, 5, 'retired during an admitted exact read');
  assert.equal(file.heldBytes(), 0, 'a verified range is still rejected after its owner retires');
  assert.throws(() => file.data, {errno: 5});
  assert.equal(responses.length, 5, 'the retired owner cannot request another range');
  assert.deepEqual(second.data, raw);
});

test('a present bootstrap page can neither fall back nor change extent or activation owner', async () => {
  const {namespace, pages} = fixture();
  const ref = namespace.tree.page!;
  const bytes = pages.get(pagePath(ref))!;
  const body = bytes.toString('utf8'), owner = new AbortController();
  const raw = {[ref.sha256]: body};
  const checking = authenticatePublishedSeed(raw, owner.signal);
  raw[ref.sha256] = 'changed while hashing';
  const good = await checking;
  const owned = publishedSeedBytes(good, owner.signal, ref)!;
  assert.deepEqual(owned, new Uint8Array(bytes));
  owned[0] ^= 1;
  assert.deepEqual(publishedSeedBytes(good, owner.signal, ref), new Uint8Array(bytes));

  const refused = await authenticatePublishedSeed(raw, owner.signal);
  let hashes = 0, reads = 0;
  const tools = {sha256(value: Uint8Array) { hashes++; return hash(value); }, unzstd() { throw new Error('unexpected inflate'); }};
  const noRead = () => { reads++; throw new Error('unexpected fallback'); };
  const maker = Uint8Array.of(7);
  assert.throws(() => indexedTree(namespace, maker, base, tools, owner.signal, noRead, refused), /Wrong published namespace digest/);
  const differentExtent = {...namespace, tree: {...namespace.tree, page: {...ref, size: ref.size + 1}}};
  assert.throws(() => indexedTree(differentExtent, maker, base, tools, owner.signal, noRead, good), /Wrong published namespace digest/);
  const replacement = new AbortController();
  assert.throws(() => indexedTree(namespace, maker, base, tools, replacement.signal, noRead, good), /another activation/);
  owner.abort(new Error('retired seed owner'));
  assert.throws(() => indexedTree(namespace, maker, base, tools, owner.signal, noRead, good), /retired seed owner/);
  assert.deepEqual([reads, hashes], [0, 0]);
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

// One immutable blob, three logical package slots: two separately linked
// inodes plus one singleton. The canonical executable is not in the first slot.
function repeatedPacks() {
  const fx = fixture(), i = fx.index;
  const program = i.files.find(f => f.path === '/bin/program')!, other = i.files.find(f => f.path === '/etc/file')!;
  const original = i.files.map(f => ({...f, pack: 1}));
  const copies = [
    {...program, pack: 0, path: '/usr/bin/other'}, {...program, pack: 0, path: '/etc/other-link'},
    {...other, pack: 0, path: '/etc/payload0'},
    {...program, pack: 2, path: '/usr/bin/single'}, {...other, pack: 2, path: '/etc/payload2'},
  ];
  const index = {...i, packs: [i.packs[0]!, i.packs[0]!, i.packs[0]!], files: [...copies, ...original]};
  return {...fx, index};
}

test('equal stored extents preserve each package inode, its hardlinks and canonical source ownership', () => {
  const {index, build, pack, pages, raw, origin} = repeatedPacks(), {namespace} = build(index);
  assert.equal(readPublishedNamespace(namespace).v, 2);
  assert.throws(() => readPublishedNamespace({...namespace, v: 3}), /boot root/);
  const seen: string[] = [];
  const tree = indexedTree(namespace, Uint8Array.of(7), base, {sha256: hash, unzstd: () => raw.slice()},
    new AbortController().signal, (url, at, len) => {
      const path = url.slice(base.length); seen.push(path);
      return {status: 206, bytes: new Uint8Array((path.startsWith('packs/') ? pack.bytes : pages.get(path))!.subarray(at, at + len))};
    });
  const native = new Vfs();
  mountPack(mountTarget(native), index, {range: (_name, at, len) => pack.bytes.subarray(at, at + len), decode: () => raw.slice(), sha256: hash});
  const paths = ['/usr/bin/single', '/usr/bin/other', '/etc/other-link', '/bin/program', '/usr/bin/alias', '/bin/sh'];
  assert.equal(tree.retainedLinkGroups(), 0);
  for (const p of ['/etc/empty','/etc/other-empty','/etc/file','/etc/payload0','/etc/payload2','/usr/bin/single']) tree.vfs.file(p);
  assert.equal(tree.retainedLinkGroups(), 0, 'singletons need no global intern table');
  assert.equal(tree.known.size, 0, 'a distinct inode did not publish the canonical executable');
  const eager = paths.map(p => native.file(p)), actual = paths.map(p => tree.vfs.file(p));
  assert.equal(tree.retainedLinkGroups(), 2);
  assert.equal(tree.known.size, 1);
  for (let i = 0; i < paths.length; i++) {
    assert.equal(actual[i]!.nlink, eager[i]!.nlink, paths[i]);
    for (let j = 0; j < paths.length; j++) assert.equal(actual[i]!.ino === actual[j]!.ino, eager[i]!.ino === eager[j]!.ino, paths[i] + ':' + paths[j]);
  }
  const [single, second, sibling, canonical, alias] = actual;
  assert.deepEqual(seen.filter(n => n.startsWith('packs/')), [], 'stat and source capture need no file bodies');
  assert.equal(canonical!.origin, origin);
  assert.notEqual(second!.origin, origin);
  assert.notEqual(single!.origin, second!.origin);
  assert.ok(captureExecutableSource(tree.vfs, '/bin/program', {origin, size: raw.length}));
  assert.throws(() => captureExecutableSource(tree.vfs, '/usr/bin/single', {origin, size: raw.length}), /metadata/);
  assert.throws(() => captureExecutableSource(tree.vfs, '/bin/sh', {origin, size: raw.length}), /regular file/);
  assert.deepEqual(seen.filter(n => n.startsWith('packs/')), []);
  const originalMode = canonical!.mode, originalTime = canonical!.mtime, originalCtime = canonical!.ctime;
  second!.write(0, enc.encode('X'));
  second!.mode = (second!.mode & ~0o777) | 0o640;
  second!.mtime = 101; second!.ctime = 102;
  assert.deepEqual([dec.decode(sibling!.bytes()), sibling!.mode & 0o777, sibling!.mtime, sibling!.ctime], ['Xegin', 0o640, 101, 102]);
  for (const f of [single!, canonical!, alias!]) {
    assert.equal(dec.decode(f.bytes()), 'begin');
    assert.equal(f.mode, originalMode); assert.equal(f.mtime, originalTime); assert.equal(f.ctime, originalCtime);
    assert.equal(f.version, 0);
  }
});

test('logical slots may differ in mode; contradictory hardlink metadata and invalid slot rows are refused', () => {
  const {index, build, pages} = repeatedPacks();
  const modes = (files: typeof index.files) => build({...index, files});
  modes(index.files.map(f => f.pack === 0 ? {...f, mode: 0o640} : f));
  assert.throws(() => modes(index.files.map(f => f.path === '/etc/other-link' ? {...f, mode: 0o640} : f)), /hardlink metadata/);
  const rows = [...pages.values()].flatMap(b => JSON.parse(b.toString()).rows ?? []);
  const original = rows.find(f => f.kind === 'f' && f.executable), empty = rows.find(f => f.kind === 'f' && !f.member);
  assert.ok(original); assert.ok(empty);
  const decode = (row: object) => readNamespacePage(enc.encode(JSON.stringify({v: 1, rows: [row]})));
  for (const slot of [-1, 1.25, '1', null]) assert.throws(() => decode({...original, slot}), /slot/);
  assert.throws(() => decode({...empty, slot: 0}), /slot/);
  assert.throws(() => decode({...original, slot: 0}), /association/);
});
