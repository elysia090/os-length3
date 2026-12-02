import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {test} from 'node:test';
import {Dir, E, File, FsError, MNT, Mount, Super, Vfs} from '../../runtime/linux/fs.ts';
import {captureExecutableSource} from '../../runtime/linux/executable-source.ts';
import {copySpace, put, take} from '../../runtime/linux/mount.ts';
import {Kernel, Process, ImageSourceChangedError, type Keeper} from '../../runtime/linux/process.ts';
import type {WholeImage} from '../../runtime/translation/share.ts';

const quiet = {write() {}, read: () => new Uint8Array(0)};
const enc = new TextEncoder(), name = enc.encode('sods.facts'), facts = enc.encode('{}');
// Engine-valid image for observing admissions and cache identity, not a guest.
const wasm = new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0, 0, 1+name.length+facts.length, name.length, ...name, ...facts]);
const noexec = (error: unknown) => error instanceof FsError && error.errno === E.NOEXEC;
const digest = (bytes: Uint8Array) => createHash('sha256').update(bytes).digest();

function elf(marker = 0, interpreter = false): Uint8Array {
  const bytes = new Uint8Array(177), header = new DataView(bytes.buffer);
  bytes.set([127, 69, 76, 70, 2, 1, 1]);
  header.setUint16(16, 2, true); header.setUint16(18, 62, true);
  header.setBigUint64(32, 64n, true);
  header.setUint16(54, 56, true); header.setUint16(56, interpreter ? 2 : 1, true);
  header.setUint32(64, 1, true);
  if (interpreter) header.setUint32(120, 3, true);
  bytes[176] = marker;
  return bytes;
}

function owner(publishedBytes?: Uint8Array, installed?: Keeper<WholeImage>, changed = (_bytes: Uint8Array) => {}) {
  const vfs = new Vfs(), dir = vfs.mkdirp('/work');
  const calls = {whole: 0, hash: 0};
  const workspaceExec = {directory: '/work', publishedSources: publishedBytes ? [{sha256: digest(publishedBytes).toString('hex'), size: publishedBytes.length}] : [],
    compiler: {
      whole(bytes: Uint8Array) { calls.whole++; changed(bytes); return wasm; },
      sha256(bytes: Uint8Array) { calls.hash++; return Uint8Array.from(digest(bytes)); },
      notProgram: () => false,
    }};
  const published = installed ?? {has: () => false, take: () => null};
  const kernel = new Kernel({vfs, console: quiet, workspaceExec, published});
  function born(path: string, bytes: Uint8Array): File {
    const file = vfs.writeFile(path, bytes, 0o755);
    kernel.noteWorkspaceFile!(file, vfs.resolve(path).parent);
    return file;
  }
  return {kernel, vfs, dir, calls, workspaceExec, published, born,
    image: (path: string) => kernel.image(vfs.file(path), true, vfs.resolve(path))};
}

test('guest workspace images are resident per inode revision, not per name or cwd', () => {
  const {kernel, vfs, dir, born, calls, image} = owner();
  try {
    const generated = born('/work/output', elf()), first = image('/work/output');
    assert.equal(first.source, null);
    assert.equal(first.origin, undefined);
    assert.equal(image('/work/output'), first);
    const sub = vfs.mkdirp('/work/sub');
    sub.entries.set('renamed', generated);
    dir.entries.delete('output');
    const at = vfs.resolve('./renamed', sub);
    assert.equal(kernel.image(generated, true, at), first);
    vfs.symlink('sub/renamed', '/work/link');
    assert.equal(image('/work/link'), first);
    assert.deepEqual(calls, {whole: 1, hash: 0});
    generated.write(176, Uint8Array.of(7));
    const replaced = image('/work/sub/renamed');
    assert.notEqual(replaced, first);
    assert.equal(image('/work/sub/renamed'), replaced);
    assert.deepEqual(calls, {whole: 2, hash: 0});
    const tmp = vfs.dir('/tmp');
    tmp.entries.set('outside-name', generated);
    sub.entries.delete('renamed');
    assert.throws(() => image('/tmp/outside-name'), noexec);
    assert.throws(() => kernel.image(generated, true, at), noexec, 'stale dentry does not retain admission');
    assert.deepEqual(calls, {whole: 2, hash: 0});
  } finally { kernel.halt(); }
});

test('release origins fail closed through aliases and rename, regardless of payload residency', () => {
  const missing = new Error('published module missing or corrupt');
  const bytes = elf(), requested: string[] = [];
  const {kernel, vfs, dir, born, calls, image} = owner(bytes, {
    has: origin => origin === 'indexed-release', take(origin) { requested.push(origin); throw missing; },
  });
  try {
    const canonical = vfs.writeFile('/usr/bin/tool', bytes, 0o755);
    canonical.origin = 'indexed-release';
    vfs.symlink('/usr/bin/tool', '/work/tool-link');
    assert.throws(() => image('/work/tool-link'), error => error === missing);
    dir.entries.set('origin-renamed', canonical);
    vfs.dir('/usr/bin').entries.delete('tool');
    assert.throws(() => image('/work/origin-renamed'), error => error === missing);

    // Neither a host overlay/shadow nor an unindexed origin gets a grant.
    vfs.writeFile('/usr/bin/tool', elf(7), 0o755);
    assert.throws(() => image('/usr/bin/tool'), noexec);
    const overlay = vfs.writeFile('/work/overlay', elf(7), 0o755);
    assert.throws(() => image('/work/overlay'), noexec);
    overlay.origin = 'other-release';
    kernel.noteWorkspaceFile!(overlay, dir);
    assert.throws(() => image('/work/overlay'), noexec);
    assert.deepEqual(requested, ['indexed-release', 'indexed-release']);
    assert.deepEqual(calls, {whole: 0, hash: 0});

    born('/work/copied-release', bytes.slice());
    assert.throws(() => image('/work/copied-release'), noexec);
    born('/work/fresh', elf(7));
    assert.ok(image('/work/fresh'));
    vfs.writeFile('/work/fresh', elf(7), 0o755);
    assert.throws(() => image('/work/fresh'), noexec, 'host replacement cannot reuse the generated image');
    born('/tmp/outside', elf(7));
    dir.entries.set('foreign-birth', vfs.file('/tmp/outside'));
    assert.throws(() => image('/work/foreign-birth'), noexec);
    assert.deepEqual(calls, {whole: 1, hash: 2});
  } finally { kernel.halt(); }
});

test('PT_INTERP and invalid ELF claims reject before compiler; no translator fallback can be configured', () => {
  const {kernel, vfs, born, calls, image, workspaceExec, published} = owner();
  try {
    born('/work/dynamic', elf(7, true));
    born('/work/invalid', Uint8Array.of(127, 69, 76, 70, 2, 1, 1));
    assert.throws(() => image('/work/dynamic'), noexec);
    assert.throws(() => image('/work/invalid'), noexec);
    assert.deepEqual(calls, {whole: 0, hash: 0});
    assert.throws(() => new Kernel({vfs, console: quiet, workspaceExec, published, translate: () => wasm}), /cannot share/);
  } finally { kernel.halt(); }
});

test('a lazy or reentrant preparation cannot attach an image to a newly mutated revision', () => {
  let file: File;
  const {kernel, born, calls, image} = owner(undefined, undefined, () => file.write(176, Uint8Array.of(9)));
  try {
    file = born('/work/output', elf());
    assert.throws(() => image('/work/output'), ImageSourceChangedError);
    assert.equal(kernel.images.has(file), false);
    assert.deepEqual(calls, {whole: 1, hash: 0});
  } finally { kernel.halt(); }
});

test('one published attach leaves no source, reached fragments or second read on the resident path', () => {
  const calls = {take: 0, read: 0};
  const {kernel, vfs, image} = owner(undefined, {
    has: origin => origin === 'published',
    take() { calls.take++; return {module: new WebAssembly.Module(wasm), segments: null, size: wasm.length}; },
  });
  try {
    const file = vfs.writeFile('/published', elf(), 0o755);
    file.origin = 'published';
    file.load = () => { calls.read++; throw new Error('published exec must not read the source'); };
    const first = image('/published');
    assert.equal(first.source, null);
    assert.deepEqual(first.extras, []);
    assert.equal(image('/published'), first);
    assert.deepEqual(calls, {take: 1, read: 0});
    file.version++;
    assert.throws(() => image('/published'), noexec);
    assert.deepEqual(calls, {take: 1, read: 0});
  } finally { kernel.halt(); }
});

test('private output belongs to the original maker-mounted tmpfs and its namespace, not to the name /tmp', () => {
  const vfs = new Vfs(), maker = vfs.writeFile('/maker', wasm, 0o755);
  maker.origin = 'test-maker';
  const token = captureExecutableSource(vfs, '/maker', {origin: maker.origin, size: maker.size});
  const canonical = elf(80);
  let translations = 0;
  const kernel = new Kernel({vfs, console: quiet, published: {has: () => false, take: () => null},
    workspaceExec: {privateTmpMaker: token, publishedSources: [{size: canonical.length, sha256: digest(canonical).toString('hex')}],
      compiler: {whole() { translations++; return wasm; }, sha256: b => Uint8Array.from(digest(b)), notProgram: () => false}}});
  const namespace = copySpace(kernel.spaces.mnt, kernel.spaces.mnt.owner);
  const space = namespace.space, base = namespace.made.get(kernel.root.mnt)!;
  const proc = new Process(kernel, null, false, false, {...kernel.spaces, mnt: space}, null, false);
  const point = vfs.dir('/tmp'), outside = vfs.mkdirp('/other');
  let sequence = 0;
  const temp = (where: Dir) => {
    const dir = new Dir(0o1777), sb = new Super('tmpfs', 0x01021994, dir);
    sb.owner = proc.cred.ns;
    const mount = new Mount(sb, dir, MNT.NODEV | MNT.NOSUID);
    assert.equal(put(mount, {mnt: base, node: where}, vfs.root, where.name ?? ''), 0);
    kernel.notePrivateTmp!(proc, mount);
    return {dir, mount};
  };
  const create = (where: ReturnType<typeof temp>, bytes = elf(1), notify = true) => {
    const name = 'file' + ++sequence, file = new File(bytes, 0o755);
    where.dir.entries.set(name, file);
    if (notify) kernel.noteWorkspaceFile!(file, where.dir, where.mount, space);
    return {mnt: where.mount, up: where.mount, parent: where.dir, name, node: file};
  };
  const lookup = (at: ReturnType<typeof create>, ns: object = space) => kernel.image(at.node, true, at, ns);
  try {
    // A guest-created mount without the configured maker and a mount made by
    // that maker at a different directory both establish no source grant.
    const before = temp(point), beforeFile = create(before);
    assert.throws(() => lookup(beforeFile), noexec);
    assert.equal(take(before.mount, true), 0);
    proc.exeAt = {mnt: base, node: maker, dir: vfs.root, name: 'maker'};
    const other = temp(outside);
    assert.throws(() => lookup(create(other)), noexec);

    const original = temp(point), at = create(original);
    const im = lookup(at);
    assert.equal(im.source, null);
    assert.equal(lookup(at), im);
    assert.throws(() => lookup(at, kernel.spaces.mnt), noexec);
    // An overlay did not come from guest open(O_CREAT); a copy of a release
    // image cannot become a workspace program either.
    assert.throws(() => lookup(create(original, elf(2), false)), noexec);
    assert.throws(() => lookup(create(original, canonical.slice())), noexec);
    at.node.write(176, Uint8Array.of(2));
    assert.notEqual(lookup(at), im);
    const alias = create(other);
    other.dir.entries.set(alias.name, at.node);
    assert.throws(() => lookup({...alias, node: at.node}), noexec);

    // Namespace cloning doesn't promote a bind/copy to the issuing mount.
    const clone = copySpace(space, space.owner), cloned = clone.made.get(original.mount)!;
    assert.throws(() => lookup({...at, mnt: cloned, up: cloned}, clone.space), noexec);
    // A replacement at the same spelling is not the granted mount. A held
    // dentry and its cached image cease to authorize execution upon removal.
    assert.equal(take(original.mount, true), 0);
    assert.throws(() => lookup(at), noexec);
    const replacement = temp(point);
    assert.throws(() => lookup(create(replacement)), noexec);
    assert.equal(translations, 2);
  } finally { kernel.halt(); }
});
