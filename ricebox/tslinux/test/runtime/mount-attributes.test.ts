import assert from 'node:assert/strict';
import {test, type TestContext} from 'node:test';
import {HOST, ROOT} from '../../kernel/cred.ts';
import {Description, FdTable} from '../../kernel/fd.ts';
import {Dir, E, FsError, MNT, Mount, Super, Vfs} from '../../kernel/fs.ts';
import {SPREAD, copy, firstSpace, put, retireInitialTree, setSpread, tree} from '../../kernel/mount.ts';
import {Fs} from '../../kernel/space.ts';
import {MOUNT_CALLS, mountSetattr} from '../../kernel/sys-mount.ts';

const NAME = 16, ATTR = 64, AT_FDCWD = -100n, EMPTY_PATH = 0x1000n, RECURSIVE = 0x8000n;
const errno = (code: number) => (error: unknown) => error instanceof FsError && error.errno === code;

function owned(t: TestContext) {
  assert.equal(MOUNT_CALLS[442], mountSetattr, 'exercise the static syscall itself');
  const vfs = new Vfs(), ns = firstSpace(vfs.mount, HOST), fs = new Fs(vfs.who.root), fds = new FdTable();
  const bytes = new Uint8Array(8192), view = new DataView(bytes.buffer), reads: number[] = [];
  const owner = {root: fs.root, cred: ROOT, ns: {mnt: ns}, fs, fds, bytes, view, cstring(address: number) {
    reads.push(address);
    const end = bytes.indexOf(0, address);
    if (!Number.isSafeInteger(address) || address < 0 || end < 0) throw new FsError(E.FAULT);
    return new TextDecoder().decode(bytes.subarray(address, end));
  }};
  const outerNode = new Dir(), innerNode = new Dir(), point = new Dir();
  outerNode.entries.set('inner', point);
  vfs.root.entries.set('outer', new Dir());
  const outer = new Mount(new Super('tmpfs', 0x01021994, outerNode)), inner = new Mount(new Super('tmpfs', 0x01021994, innerNode));
  assert.equal(put(outer, {mnt: vfs.mount, node: vfs.root.entries.get('outer')!}, vfs.root, 'outer'), 0);
  assert.equal(put(inner, {mnt: outer, node: point}, outerNode, 'inner'), 0);
  const name = (value: string) => { bytes.fill(0, NAME, ATTR); bytes.set(new TextEncoder().encode(value), NAME); };
  name('/outer');
  const value = (set: number | bigint, clear = 0, spread = 0) => {
    view.setBigUint64(ATTR, BigInt(set), true);
    view.setBigUint64(ATTR + 8, BigInt(clear), true);
    view.setBigUint64(ATTR + 16, BigInt(spread), true);
  };
  const call = (flags = 0n, fd = AT_FDCWD, address = NAME, size = 32) =>
    mountSetattr.call(owner, fd, BigInt(address), flags, BigInt(ATTR), BigInt(size));
  t.after(() => {
    fds.letGo(); fs.drop();
    for (const mount of tree(ns.top)) if (mount.group || mount.master) setSpread(mount, SPREAD.PRIVATE);
    assert.equal(retireInitialTree(ns), true);
  });
  return {owner, ns, fds, bytes, reads, outer, inner, name, value, call};
}

test('recursive mount attributes publish in existing order without replacing registrations', t => {
  const {outer, inner, ns, value, call, reads} = owned(t);
  setSpread(outer, SPREAD.SHARED); setSpread(inner, SPREAD.SHARED);
  const before = tree(ns.top).map(m => [m, m.parent, m.point, m.space, m.refs]);
  const events: number[] = [];
  const revisions = [outer, inner].map(m => { m.watchExecutable(() => events.push(m.id)); return m.execRevision; });
  value(MNT.NOEXEC | MNT.NODEV, 0, SPREAD.PRIVATE);
  assert.equal(call(RECURSIVE), 0);
  assert.deepEqual(reads, [NAME]);
  assert.deepEqual([outer.flags, inner.flags], [MNT.NOEXEC | MNT.NODEV, MNT.NOEXEC | MNT.NODEV]);
  assert.deepEqual([outer.group, inner.group], [0, 0]);
  assert.deepEqual(events, [outer.id, inner.id]);
  assert.deepEqual([outer.execRevision, inner.execRevision], revisions.map(n => n + 1));
  assert.deepEqual(tree(ns.top).map(m => [m, m.parent, m.point, m.space, m.refs]), before);
});

test('a later locked recursive member refuses flags and propagation before the first publication', t => {
  const {outer, inner, ns, value, call} = owned(t);
  for (const m of [outer, inner]) { m.flags = MNT.NOEXEC | MNT.NOATIME; setSpread(m, SPREAD.SHARED); }
  inner.lockedFlags = MNT.NOEXEC | MNT.ATIME;
  const original = tree(ns.top).map(m => [m.flags, m.group, m.master, m.execRevision, m.refs, m.space, m.parent, m.point]);
  const calls: number[] = [];
  for (const m of [outer, inner]) m.watchExecutable(() => calls.push(m.id));
  value(MNT.NODEV, MNT.NOEXEC, SPREAD.PRIVATE);
  assert.throws(() => call(RECURSIVE), errno(E.PERM));
  value(MNT.STRICTATIME, MNT.ATIME, SPREAD.PRIVATE);
  assert.throws(() => call(RECURSIVE), errno(E.PERM));
  assert.deepEqual(calls, []);
  assert.deepEqual(tree(ns.top).map(m => [m.flags, m.group, m.master, m.execRevision, m.refs, m.space, m.parent, m.point]), original);
});

test('an empty path can change the exact detached tree descriptor without adopting it', t => {
  const {outer, fds, reads, name, value, call} = owned(t);
  const detached = copy(outer, outer.root);
  assert.ok(detached instanceof Mount);
  const description = new Description('dir', {mnt: detached, node: detached.root, flags: 0x200000});
  description.tree = true;
  const fd = fds.install(description, {cloexec: true});
  const revision = detached.execRevision;
  name(''); value(MNT.NOEXEC);
  assert.equal(call(EMPTY_PATH, BigInt(fd)), 0);
  assert.deepEqual(reads, [NAME]);
  assert.equal(outer.flags, 0);
  assert.equal(detached.flags, MNT.NOEXEC);
  assert.equal(detached.execRevision, revision + 1);
  assert.equal(detached.space, null);
  assert.equal(detached.parent, null);
  assert.equal(detached.refs, 1);
  assert.equal(fds.get(fd), description);
  assert.equal(fds.slots.get(fd)?.cloexec, true);
  assert.equal(fds.close(fd), true);
  assert.equal(detached.refs, 0);
  assert.equal(detached.space, null);
});

test('a held mount in another namespace cannot be modified with this caller', t => {
  const {fds, name, value, call} = owned(t);
  const other = new Vfs(), ns = firstSpace(other.mount, HOST);
  const fd = fds.install(new Description('dir', {node: other.root, mnt: other.mount}));
  const old = other.mount.execRevision;
  name(''); value(MNT.NOEXEC);
  assert.throws(() => call(EMPTY_PATH, BigInt(fd)), errno(E.INVAL));
  assert.equal(other.mount.flags, 0);
  assert.equal(other.mount.execRevision, old);
  assert.equal(other.mount.space, ns);
  assert.equal(other.mount.refs, 1);
  assert.equal(fds.close(fd), true);
  assert.equal(retireInitialTree(ns), true);
});

test('argument validation, no-op, authority, and lookup retain their syscall priority', t => {
  const {owner: caller, bytes, reads, name, value, call} = owned(t);
  caller.cred = ROOT.with({effective: 0n});
  assert.equal(call(EMPTY_PATH, 9n, NAME), 0);
  assert.deepEqual(reads, []);
  assert.throws(() => call(1n, 9n, NAME, 4097), errno(E.INVAL));
  assert.throws(() => call(EMPTY_PATH, 9n, NAME, 31), errno(E.INVAL));
  bytes[ATTR + 32] = 1;
  assert.throws(() => call(EMPTY_PATH, 9n, NAME, 33), errno(E.TOOBIG));
  bytes[ATTR + 32] = 0;
  value(1n << 32n);
  assert.throws(() => call(EMPTY_PATH, 9n), errno(E.INVAL));
  value(MNT.STRICTATIME);
  assert.throws(() => call(EMPTY_PATH, 9n), errno(E.INVAL));
  value(0, 0, SPREAD.SHARED | SPREAD.PRIVATE);
  assert.throws(() => call(EMPTY_PATH, 9n), errno(E.INVAL));
  value(MNT.NOEXEC);
  assert.throws(() => call(EMPTY_PATH, 9n), errno(E.PERM));
  assert.deepEqual(reads, []);
  caller.cred = ROOT;
  name('');
  assert.throws(() => call(EMPTY_PATH, 9n), errno(E.BADF));
  name('/outer/inner/no-such-name');
  assert.throws(() => call(), errno(E.NOENT));
  assert.deepEqual(reads, [NAME, NAME]);
});
