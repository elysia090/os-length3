import assert from 'node:assert/strict';
import {test} from 'node:test';
import {canRunApart} from '../../runtime/host.ts';
import {captureExecutableSource, Kernel, preparedLinux, PreparedLinuxError, RemoteKernel, Vfs, mountTarget, provide, type ExecutableSource} from '../../runtime/linux.ts';
import {E, File, FsError} from '../../runtime/linux/fs.ts';
import {executableSourceFor} from '../../runtime/linux/executable-source.ts';

const enc = new TextEncoder(), name = enc.encode('sods.facts'), facts = enc.encode('{}');
// Image parser fixture only, deliberately not an executable translation.
const wasm = Uint8Array.of(0,97,115,109,1,0,0,0,0,1+name.length+facts.length,name.length,...name,...facts);
const module = new WebAssembly.Module(wasm);
const quiet = {write() {}, read: () => new Uint8Array(0)};
const wasmWithStarts = (starts: Uint8Array) => {
  const name = enc.encode('sods.starts');
  return new WebAssembly.Module(Uint8Array.of(...wasm, 0, 1 + name.length + starts.length, name.length, ...name, ...starts));
};
function root(lazy = true) {
  const vfs = new Vfs(), bytes = Uint8Array.of(127, 69, 76, 70, 1);
  let reads = 0;
  const file = lazy ? mountTarget(vfs).file('/bin/p', 0o755, bytes.length, () => { reads++; return bytes.slice(); }, 'release/index/source')
    : vfs.writeFile('/bin/p', bytes, 0o755);
  file.origin = 'release/index/source';
  const capture = () => captureExecutableSource(vfs, '/bin/p', {origin: file.origin!, size: bytes.length});
  return {vfs, file, bytes, capture, reads: () => reads};
}

test('source capture and association retain an opaque exact source without reading it', () => {
  const r = root(), source = r.capture(), k = new Kernel({vfs: r.vfs, console: quiet});
  assert.equal(Object.getPrototypeOf(source), null); assert.equal(Object.isFrozen(source), true);
  assert.deepEqual(Object.keys(source), []);
  const image = k.prebuiltSource(source, module);
  assert.ok(image); assert.equal(k.translated(r.file), true); assert.equal(r.reads(), 0);
  assert.deepEqual(image.source!(), r.bytes); assert.equal(r.reads(), 1);
  assert.deepEqual(r.vfs.readFile('/bin/p'), r.bytes); assert.equal(r.reads(), 1);
});

test('capture rejects wrong metadata, missing/nonregular sources and noncanonical/symlink paths without payload reads', () => {
  const r = root();
  for (const expected of [{origin: 'wrong', size: 5}, {origin: r.file.origin!, size: 4}, {origin: '', size: 5},
    {origin: r.file.origin!, size: -1}, {origin: r.file.origin!, size: 1.5}])
    assert.throws(() => captureExecutableSource(r.vfs, '/bin/p', expected), TypeError);
  for (const path of ['/missing', '/bin', '/dev/null', '/bin//p', 'bin/p', '/bin/./p', '/bin/../bin/p', '/bin/p/', '/bin/p\0'])
    assert.throws(() => captureExecutableSource(r.vfs, path, {origin: r.file.origin!, size: 5}));
  r.vfs.symlink('p', '/bin/alias'); r.vfs.symlink('/bin', '/alias');
  for (const path of ['/bin/alias', '/alias/p']) assert.throws(() => captureExecutableSource(r.vfs, path, {origin: r.file.origin!, size: 5}), TypeError);
  r.file.version++;
  assert.throws(() => r.capture(), /canonical inode/);
  assert.equal(r.reads(), 0);
});

test('forged, cloned, foreign-registry and wrong-Vfs capabilities cannot authorize an association', async () => {
  const r = root(), source = r.capture(), k = new Kernel({vfs: r.vfs, console: quiet});
  const foreign = await import(new URL('../../runtime/linux/executable-source.ts?separate-realm', import.meta.url).href);
  const foreignSource = foreign.captureExecutableSource(r.vfs, '/bin/p', {origin: r.file.origin!, size: 5});
  for (const bad of [{}, Object.create(source), structuredClone(source), foreignSource, null, 1])
    assert.throws(() => k.prebuiltSource(bad as ExecutableSource, module), TypeError);
  assert.throws(() => new Kernel({console: quiet}).prebuiltSource(source, module), /another Vfs/);
  assert.equal(r.reads(), 0); assert.equal(k.translated(r.file), false);
});

test('same-sized replacement or overlay never inherits an image; surviving hardlink is the captured inode', () => {
  for (const overlay of [false, true]) {
    const r = root(), source = r.capture(); mountTarget(r.vfs).hardlink(r.file, '/bin/hard');
    const replacement = overlay ? provide(r.vfs, {path: '/bin/p', bytes: r.bytes.slice(), mode: 0o755})
      : r.vfs.writeFile('/bin/p', r.bytes.slice(), 0o755);
    replacement.origin = r.file.origin; // Equal labels and size still do not grant inode identity.
    const k = new Kernel({vfs: r.vfs, console: quiet});
    const image = k.prebuiltSource(source, module);
    assert.ok(image); assert.equal(k.image(r.vfs.file('/bin/hard')), image);
    assert.equal(k.translated(replacement), false); assert.equal(r.reads(), 0);
  }
});

test('changed captured revision/origin/size declines before payload access or relabeling', () => {
  for (const change of [(f: File) => { f.version++; }, (f: File) => { f.origin = 'replacement'; }, (f: File) => { f.size++; }]) {
    const r = root(), source = r.capture(); change(r.file);
    const k = new Kernel({vfs: r.vfs, console: quiet});
    assert.equal(k.prebuiltSource(source, module), null); assert.equal(k.translated(r.file), false); assert.equal(r.reads(), 0);
  }
});

test('captured metadata is immutable even through an internal registry import', () => {
  const r = root(), source = r.capture(), captured = executableSourceFor(source, r.vfs);
  assert.equal(Object.isFrozen(captured), true);
  r.file.version++;
  assert.throws(() => Object.assign(captured, {revision: r.file.version}), TypeError);
  assert.equal(captured.revision, 0);
  assert.equal(new Kernel({vfs: r.vfs, console: quiet}).prebuiltSource(source, module), null);
});

test('resident mapping settlement admits clean source and declines a dirty captured revision', () => {
  for (const dirty of [false, true]) {
    const r = root(false), source = r.capture(), m = {proc: {bytes: r.bytes.slice()}, start: 0, length: 5, off: 0};
    r.file.map(m); if (dirty) m.proc.bytes[4] = 2;
    const k = new Kernel({vfs: r.vfs, console: quiet}), image = k.prebuiltSource(source, module);
    assert.equal(!!image, !dirty); assert.equal(r.file.version, dirty ? 1 : 0);
    assert.equal(r.file.read(4, 5)[0], dirty ? 2 : 1); r.file.unmap(m);
  }
});

test('unusual lazy mapping declines conservatively, without materialization or automatic writeback', () => {
  const r = root(), source = r.capture(), m = {proc: {bytes: r.bytes.slice()}, start: 0, length: 5, off: 0};
  r.file.map(m); m.proc.bytes[4] = 2;
  const k = new Kernel({vfs: r.vfs, console: quiet});
  assert.equal(k.prebuiltSource(source, module), null); assert.equal(r.reads(), 0); assert.equal(r.file.version, 0);
  r.file.abandon(m);
});

test('partial mapped publication cannot reauthorize an old source, cached image or keeper after abandonment', () => {
  const r = root(false), source = r.capture(), failure = new Error('mapping publication failed');
  let observations = 0, translations = 0, keeperHas = 0, keeperTake = 0, translatedBytes: Uint8Array | undefined;
  const k = new Kernel({vfs: r.vfs, console: quiet,
    keeper: {has() { keeperHas++; return true; }, take() { keeperTake++; return {module, segments: null, size: wasm.length, more: []}; }},
    translate(bytes) { translations++; translatedBytes = bytes.slice(); return wasm; }});
  const old = k.prebuiltSource(source, module)!; old.origin = r.file.origin;
  const memory = r.bytes.slice(), mapping = {proc: {get bytes() {
    if (++observations === 3) throw failure;
    return memory;
  }}, start: 0, length: 5, off: 0};
  r.file.map(mapping); memory[4] = 2;
  assert.throws(() => k.prebuiltSource(source, module), (error: unknown) => error === failure);
  assert.equal(r.file.version, 1); assert.equal(r.file.data[4], 2);
  r.file.abandon(mapping);
  assert.equal(k.prebuiltSource(source, module), null);
  assert.throws(() => r.capture(), /canonical inode/);
  assert.equal(k.translated(r.file), false); assert.equal(k.keptFor(r.file), false);
  const replacement = k.image(r.file, true);
  assert.notEqual(replacement, old); assert.equal(translations, 1); assert.equal(translatedBytes![4], 2);
  assert.equal(keeperHas, 0); assert.equal(keeperTake, 0);
  assert.equal(old.source!()[4], 2); assert.equal(old.changed, true); assert.equal(old.origin, undefined);
});

test('mutation after attachment follows existing invalidation and readLater provenance/COW behavior', () => {
  const r = root(), source = r.capture(), k = new Kernel({vfs: r.vfs, console: quiet});
  const image = k.prebuiltSource(source, module)!; image.origin = r.file.origin;
  r.file.write(4, Uint8Array.of(2)); assert.equal(k.translated(r.file), false);
  const view = image.source!(); assert.equal(view[4], 2); assert.equal(image.changed, true); assert.equal(image.origin, undefined);
  r.file.write(4, Uint8Array.of(3)); assert.equal(image.source!(), view); assert.equal(view[4], 2);
});

test('source revision changed during Image preparation is not attached or relabeled', () => {
  const r = root(), source = r.capture(), k = new Kernel({vfs: r.vfs, console: quiet});
  const sections = WebAssembly.Module.customSections;
  WebAssembly.Module.customSections = (m, name) => { r.file.version++; return sections(m, name); };
  try { assert.equal(k.prebuiltSource(source, module), null); }
  finally { WebAssembly.Module.customSections = sections; }
  assert.equal(k.translated(r.file), false); assert.equal(r.reads(), 0);
});


test('unavailable lazy source is not demanded by association; deliberate demand fails honestly and can retry', () => {
  const vfs = new Vfs(); let available = false, reads = 0;
  const file = mountTarget(vfs).file('/p', 0o755, 5, () => { reads++; if (!available) throw new Error('unavailable'); return Uint8Array.of(127,69,76,70,1); }, 'source');
  const k = new Kernel({vfs, console: quiet}), source = captureExecutableSource(vfs, '/p', {origin: 'source', size: 5});
  const image = k.prebuiltSource(source, module)!; assert.equal(reads, 0);
  assert.throws(() => image.source!(), (e: unknown) => e instanceof FsError && e.errno === E.IO);
  available = true; assert.equal(image.source!()[4], 1); assert.equal(reads, 2); assert.equal(file.version, 0);
});

test('factory validates duplicate keys/inodes, foreign sources, memory modes and malformed artifacts before constructing a kernel', () => {
  const r = root(), source = r.capture(), second = mountTarget(r.vfs).file('/other', 0o755, 5, () => r.bytes, 'second');
  const other = captureExecutableSource(r.vfs, '/other', {origin: second.origin!, size: 5});
  const record = {key: 'p', source, module};
  for (const executables of [[record, record], [record, {...record, key: 'alias'}], [record, {key: 'second', source: other, module, shared: true}],
    [{...record, source: {} as ExecutableSource}], [{...record, module: new WebAssembly.Module(Uint8Array.of(0,97,115,109,1,0,0,0))}],
    [{...record, segments: [{offset: -1, bytes: r.bytes}]}]]) {
    const before = r.vfs.who.root;
    assert.throws(() => preparedLinux({vfs: r.vfs, console: quiet, executables}));
    assert.equal(r.vfs.who.root, before, 'no Kernel constructor mutated the tree'); assert.equal(r.reads(), 0);
  }
});

for (const shared of [false, true]) test(`factory parses every Image once before backend construction and moves only private segments, shared=${shared}`,
  {skip: shared && !canRunApart()}, async t => {
    for (const takeSegmentBuffers of [false, true]) await t.test(takeSegmentBuffers ? 'own' : 'borrow', async () => {
      const r = root(false), first = r.capture();
      const second = mountTarget(r.vfs).file('/second', 0o755, 5, () => { throw new Error('read source'); }, 'second');
      const source = captureExecutableSource(r.vfs, '/second', {origin: 'second', size: 5});
      const mapped = {proc: {bytes: r.bytes.slice()}, start: 0, length: 5, off: 0};
      r.file.map(mapped);
      const bytes1 = Uint8Array.of(17, 34), bytes2 = Uint8Array.of(51, 68);
      const p = [{offset: 16, bytes: bytes1}], q = [{offset: 32, bytes: bytes2}];
      const m1 = wasmWithStarts(Uint8Array.of(1,0,0,0,0,0,0,0,2,0,0,0,0,0,0,0)), m2 = wasmWithStarts(new Uint8Array(8));
      const calls = new Map<WebAssembly.Module, string[]>(), sections = WebAssembly.Module.customSections;
      let sawSettlement = false;
      const readyToAttach = () => {
        assert.deepEqual(calls.get(m1), ['sods.facts', 'sods.starts']);
        assert.deepEqual(calls.get(m2), ['sods.facts', 'sods.starts']);
      };
      WebAssembly.Module.customSections = (mod, name) => {
        (calls.get(mod) ?? calls.set(mod, []).get(mod)!).push(name);
        return sections(mod, name);
      };
      const spawn = RemoteKernel.prototype.spawnWorker, settle = r.file.settle;
      if (shared) RemoteKernel.prototype.spawnWorker = function () { readyToAttach(); return spawn.call(this); };
      r.file.settle = function () {
        sawSettlement = true;
        readyToAttach();
        assert.equal(bytes1.buffer.byteLength, takeSegmentBuffers ? 0 : 2);
        assert.equal(bytes2.buffer.byteLength, takeSegmentBuffers ? 0 : 2);
        if (!takeSegmentBuffers) { bytes1[0] = 99; bytes2[0] = 99; }
        p[0]!.offset = 88; q[0]!.bytes = Uint8Array.of(99); p.pop();
        settle.call(this);
      };
      let kernel: Kernel | undefined;
      try {
        const prepared = preparedLinux({vfs: r.vfs, console: quiet, spares: 1, takeSegmentBuffers,
          executables: [{key: 'one', source: first, module: m1, segments: p, shared}, {key: 'two', source, module: m2, segments: q, shared}]});
        kernel = prepared.kernel;
        assert.equal(kernel instanceof RemoteKernel, shared);
        assert.equal(sawSettlement, true);
        readyToAttach();
        const one = prepared.attached.get('one')!, two = prepared.attached.get('two')!;
        assert.deepEqual([...one.known], [1n,2n]); assert.deepEqual([...two.known], [0n]);
        assert.deepEqual(one.segments, [{offset: 16, bytes: Uint8Array.of(17,34)}]);
        assert.deepEqual(two.segments, [{offset: 32, bytes: Uint8Array.of(51,68)}]);
        r.file.settle = settle;
        assert.equal(kernel.image(r.file), one);
        assert.equal(kernel.image(second), two);
      } finally {
        WebAssembly.Module.customSections = sections; RemoteKernel.prototype.spawnWorker = spawn;
        r.file.settle = settle; r.file.abandon(mapped);
        kernel?.halt();
        if (kernel instanceof RemoteKernel) { kernel.close(); assert.equal((await kernel.snapshotWorkerStops()).unconfirmed, 0); }
      }
    });
});

test('failed whole-batch preflight does not detach any initializer or start a backend', () => {
  const r = root(), source = r.capture();
  mountTarget(r.vfs).file('/other', 0o755, 5, () => r.bytes, 'other');
  const second = captureExecutableSource(r.vfs, '/other', {origin: 'other', size: 5});
  const initial = Uint8Array.of(1, 2, 3), bytes = Uint8Array.of(4, 5, 6);
  const first = {key: 'first', source, module, segments: [{offset: 8, bytes: initial}], shared: true};
  const record = {key: 'second', source: second, module, segments: [{offset: 0, bytes}], shared: true};
  const bad = [
    {...record, key: 'first'}, {...record, source}, {...record, source: {} as ExecutableSource},
    {...record, shared: false}, {...record, segments: [{offset: 0, bytes: bytes.subarray(1)}]},
    {...record, segments: [{offset: 0, bytes: initial}]}, {...record, segments: [{offset: 0, bytes: new Uint8Array(new SharedArrayBuffer(1))}]},
    {...record, segments: [{offset: 0, bytes: new Uint8Array(new ArrayBuffer(1, {maxByteLength: 2}))}]},
    {...record, segments: [{offset: 0, bytes: new Uint8Array(new WebAssembly.Memory({initial: 1}).buffer)}]},
    {...record, module: wasmWithStarts(new Uint8Array(1))},
    {...record, module: new WebAssembly.Module(Uint8Array.of(0,97,115,109,1,0,0,0))},
  ];
  const start = RemoteKernel.prototype.spawnWorker, before = r.vfs.who.root;
  let spawned = 0;
  RemoteKernel.prototype.spawnWorker = function () { spawned++; return start.call(this); };
  try {
    for (const candidate of bad) {
      assert.throws(() => preparedLinux({vfs: r.vfs, console: quiet, takeSegmentBuffers: true, executables: [first, candidate]}));
      assert.equal(r.vfs.who.root, before); assert.equal(spawned, 0);
      assert.deepEqual(initial, Uint8Array.of(1,2,3)); assert.deepEqual(bytes, Uint8Array.of(4,5,6));
    }
  } finally { RemoteKernel.prototype.spawnWorker = start; }
});

test('zero-length private buffers move; already detached buffers fail before any other move', () => {
  const r = root(), source = r.capture(), empty = new Uint8Array(0), other = Uint8Array.of(5);
  const record = {key: 'one', source, module, segments: [{offset: 8, bytes: other}, {offset: 12, bytes: empty}]};
  const {kernel, attached} = preparedLinux({vfs: r.vfs, inline: true, console: quiet,
    takeSegmentBuffers: true, executables: [record]});
  try {
    assert.equal(empty.buffer.detached, true);
    assert.equal(other.buffer.detached, true);
    const segments = attached.get('one')!.segments!;
    assert.deepEqual(segments, [{offset: 8, bytes: Uint8Array.of(5)}, {offset: 12, bytes: new Uint8Array(0)}]);
    assert.equal((segments[1]!.bytes.buffer as ArrayBuffer).detached, false);
  } finally { kernel.halt(); }
  const p = root(), stillOwned = Uint8Array.of(8), before = p.vfs.who.root;
  assert.throws(() => preparedLinux({vfs: p.vfs, inline: true, console: quiet, takeSegmentBuffers: true,
    executables: [{...record, source: p.capture(), segments: [{offset: 0, bytes: stillOwned}, {offset: 12, bytes: empty}]}]}), TypeError);
  assert.equal(p.vfs.who.root, before);
  assert.deepEqual(stillOwned, Uint8Array.of(8));
});

test('a kernel constructor refusal does not return transferred bytes or publish a kernel', () => {
  const r = root(), bytes = Uint8Array.of(7), before = r.vfs.who.root;
  assert.throws(() => preparedLinux({vfs: r.vfs, inline: true, console: quiet, takeSegmentBuffers: true,
    published: {has: () => false, take: () => null}, keeper: {has: () => false, take: () => null},
    executables: [{key: 'one', source: r.capture(), module, segments: [{offset: 8, bytes}]}]}),
    /Published execution cannot share/);
  assert.equal(bytes.buffer.detached, true);
  assert.equal(r.vfs.who.root, before, 'constructor failed before taking the VFS namespace');
  assert.equal(r.reads(), 0);
});

test('a source revision changed while staging its Image still declines without rereading metadata or payload', () => {
  const r = root(), source = r.capture(), sections = WebAssembly.Module.customSections, seen: string[] = [];
  WebAssembly.Module.customSections = (mod, name) => {
    if (mod === module) { seen.push(name); if (name === 'sods.facts') r.file.version++; }
    return sections(mod, name);
  };
  try {
    const {kernel, attached} = preparedLinux({vfs: r.vfs, console: quiet, executables: [{key: 'p', source, module}]});
    assert.equal(attached.size, 0); assert.equal(kernel.translated(r.file), false); assert.equal(r.reads(), 0);
    assert.deepEqual(seen, ['sods.facts', 'sods.starts']);
    kernel.halt();
  } finally { WebAssembly.Module.customSections = sections; }
});

test('factory reports only accepted images and keeps ordinary fallback for stale sources', () => {
  const r = root(), source = r.capture(); r.file.version++;
  const {kernel, attached} = preparedLinux({vfs: r.vfs, console: quiet, executables: [{key: 'p', source, module}]});
  assert.equal(kernel.constructor, Kernel); assert.equal(attached.size, 0); assert.equal(r.reads(), 0);
});

test('post-construction association failure retains kernel and earlier attachments, without claiming rollback', () => {
  const r = root(), first = r.capture(), file = mountTarget(r.vfs).file('/q', 0o755, 5, () => r.bytes, 'q');
  const second = captureExecutableSource(r.vfs, '/q', {origin: 'q', size: 5});
  file.given(r.bytes); const mapping = {proc: {bytes: r.bytes.slice()}, start: 0, length: 5, off: 0}; file.map(mapping);
  const witness = new Kernel({vfs: r.vfs, console: quiet});
  const failure = new Error('mapping observation failed');
  file.settle = () => {
    file.version++;
    // Reentry with the exact old token cannot attach the stale source, even
    // though the parent admission has already installed an earlier image.
    assert.equal(witness.prebuiltSource(second, module), null);
    throw failure;
  };
  let error: unknown;
  try { preparedLinux({vfs: r.vfs, console: quiet, executables: [{key: 'p', source: first, module}, {key: 'q', source: second, module}]}); }
  catch (caught) { error = caught; }
  assert.ok(error instanceof PreparedLinuxError); assert.equal(error.cause, failure);
  assert.equal(error.kernel.vfs, r.vfs); assert.equal(error.attached.size, 1); assert.ok(error.attached.get('p'));
  assert.equal(error.kernel.translated(file), false); assert.equal(r.reads(), 0); file.abandon(mapping);
});

test('typed partial failure preserves the actual Worker kernel for explicit observed retirement', {skip: !canRunApart()}, async () => {
  const r = root(false), source = r.capture(), mapping = {proc: {bytes: r.bytes.slice()}, start: 0, length: 5, off: 0};
  r.file.map(mapping); const failure = new Error('observation failed'); r.file.settle = () => { throw failure; };
  let error: unknown;
  try { preparedLinux({vfs: r.vfs, console: quiet, spares: 1, executables: [{key: 'p', source, module, shared: true}]}); }
  catch (caught) { error = caught; }
  assert.ok(error instanceof PreparedLinuxError); assert.equal(error.cause, failure); assert.equal(error.attached.size, 0);
  assert.ok(error.kernel instanceof RemoteKernel);
  error.kernel.close(); const evidence = await error.kernel.snapshotWorkerStops();
  assert.equal(evidence.captured, 1); assert.equal(evidence.unconfirmed, 0); assert.deepEqual(evidence.failures, []);
  r.file.abandon(mapping);
});
