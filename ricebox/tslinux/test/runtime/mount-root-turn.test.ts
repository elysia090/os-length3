import assert from 'node:assert/strict';
import {test, type TestContext} from 'node:test';
import {HOST, ROOT} from '../../kernel/cred.ts';
import {Description, FdTable} from '../../kernel/fd.ts';
import {Dir, E, FsError, Mount, Super, Vfs, walk, type Place} from '../../kernel/fs.ts';
import {SPREAD, copySpace, firstSpace, put, retireInitialTree, setSpread, tree} from '../../kernel/mount.ts';
import type {Proc} from '../../kernel/parts.ts';
import {Fs} from '../../kernel/space.ts';
import {FILE_CALLS} from '../../kernel/sys-file.ts';
import {MOUNT_CALLS} from '../../kernel/sys-mount.ts';

const CWD = -100, FCHDIR = 81, PIVOT_ROOT = 155, MOUNT = 165, UMOUNT2 = 166, OPEN_TREE = 428, MOVE_MOUNT = 429;
const CLONE_TREE = 1, RECURSIVE = 0x8000, CLOEXEC = 0x80000, FROM_EMPTY = 4, TO_EMPTY = 0x40, MS_MOVE = 8192;

function owned(t: TestContext) {
  const vfs = new Vfs(), space = firstSpace(vfs.mount, HOST), fds = new FdTable();
  const contexts: Fs[] = [], spaces = [space], tasks = new Map<number, {fs: Fs}>();
  const events: string[] = [], reads: number[] = [], strings: string[] = [''];
  function context(label: string, root = vfs.who.root, pwd = root, live = true) {
    const fs = new class extends Fs {
      override go(to: Place) { events.push(label + ' cwd'); super.go(to); }
      override turn(to: Place) { events.push(label + ' root'); super.turn(to); }
    }(root, pwd);
    contexts.push(fs);
    if (live) tasks.set(tasks.size, {fs});
    return fs;
  }
  const fs = context('caller'), owner = {
    get root() { return fs.root; }, fs, cred: ROOT, ns: {mnt: space}, fds,
    kernel: {get tasks() { events.push('read live filesystem contexts'); return tasks; }},
    cstring(address: number) {
      reads.push(address);
      const path = strings[address];
      if (path === undefined) throw new FsError(E.FAULT);
      return path;
    },
  };
  function call(number: number, ...args: number[]): number {
    // Only the owned fields selected by these production handlers exist.
    try { return Number((MOUNT_CALLS[number] ?? FILE_CALLS[number]).call(owner as unknown as Proc, ...args.map(BigInt))); }
    catch (error) { if (error instanceof FsError) return -error.errno; throw error; }
  }
  function path(text: string): number { return strings.push(text) - 1; }
  function mkdir(text: string): number { vfs.mkdirp(text); return path(text); }
  function pin(name: number, flags = 0): [number, Mount] {
    const fd = call(OPEN_TREE, CWD, name, flags), desc = fds.get(fd);
    assert.ok(desc?.mnt, 'the real open_tree handler supplies the held mount');
    return [fd, desc.mnt];
  }
  function alias() {
    const copy = copySpace(space, HOST);
    spaces.push(copy.space);
    return copy.made.get(vfs.mount)!;
  }
  function watch(m: Mount, label: string) { m.watchExecutable(() => events.push(label + ' withdrawn')); }
  t.after(() => {
    fds.letGo();
    for (const context of contexts) context.drop();
    for (const ns of spaces) {
      for (const m of tree(ns.top)) { if (m.group || m.master) setSpread(m, SPREAD.PRIVATE); m.locked = false; }
      assert.equal(retireInitialTree(ns), true);
    }
  });
  return {vfs, space, fds, fs, tasks, context, owner, events, reads, call, path, mkdir, pin, alias, watch};
}

function topology(mounts: readonly Mount[]) {
  return mounts.map(m => [m, m.parent, m.point, m.point?.covered?.slice() ?? null, m.pointDir, m.pointName,
    [...m.children], m.space, m.refs, m.locked, m.group, m.master, m.execRevision]);
}

test('the root mount turns through the shipped FD and path handlers, retaining exact filesystem owners', t => {
  const {vfs, space, fds, fs, tasks, context, owner, events, call, path, mkdir, pin, alias, watch} = owned(t);
  const box = mkdir('/box'), visible = vfs.mkdirp('/box/inside'), old = vfs.mount;
  mkdir('/outside');
  const [at] = pin(box), [treeFd, fresh] = pin(box, CLONE_TREE | RECURSIVE | CLOEXEC);
  const foreign = alias(), distant = context('different mount', {mnt: foreign, node: vfs.root});
  const shared = context('shared');
  tasks.set(tasks.size, {fs: shared});
  const anchored = context('different node', {mnt: old, node: visible});
  assert.equal(fresh.space, null);
  assert.equal(fresh.refs, 1);
  assert.equal(fds.slots.get(treeFd)?.cloexec, true);
  // The same move and pivot forms used by the container root setup.
  assert.equal(call(MOVE_MOUNT, treeFd, 0, at, 0, FROM_EMPTY | TO_EMPTY), 0);
  assert.equal(fresh.parent, old);
  assert.equal(fresh.space, space);
  assert.equal(fresh.refs, 1);
  assert.equal(call(FCHDIR, treeFd), 0);
  assert.equal(fs.pwd.mnt, fresh);
  old.locked = true;
  watch(fresh, 'new'); watch(old, 'old');
  events.length = 0;
  const [oldRefs, freshRefs] = [old.refs, fresh.refs], revisions = [old.execRevision, fresh.execRevision];
  const dot = path('.');
  assert.equal(call(PIVOT_ROOT, dot, dot), 0);
  assert.deepEqual(events, ['new withdrawn', 'old withdrawn', 'read live filesystem contexts', 'caller root', 'shared cwd', 'shared root']);
  assert.equal(fresh.parent, space.top);
  assert.equal(old.parent, fresh);
  assert.equal(old.point, fresh.root);
  assert.equal(old.locked, false);
  assert.equal(fresh.locked, true);
  assert.deepEqual([old.refs, fresh.refs], [oldRefs - 3, freshRefs + 3]);
  assert.deepEqual([old.execRevision, fresh.execRevision], revisions.map(r => r + 4));
  assert.equal(fs.root.mnt, fresh);
  assert.equal(shared.root, fs.root);
  assert.equal(shared.pwd, fs.root);
  assert.equal(anchored.root.mnt, old);
  assert.equal(anchored.root.node, visible);
  assert.equal(distant.root.mnt, foreign);
  assert.equal(distant.root.node, vfs.root);
  assert.equal(call(UMOUNT2, dot, 0), -E.BUSY, 'the old mount still has holds');
  assert.equal(call(UMOUNT2, dot, 2), 0);
  assert.equal(old.space, null);
  assert.equal(old.parent, null);
  assert.equal(fds.get(at)?.mnt, old, 'the earlier FD was not silently retargeted');
  assert.equal(fds.get(treeFd)?.mnt, fresh);
  assert.equal(fds.close(at), true);
  assert.equal(fds.close(treeFd), true);
  assert.equal(old.refs, oldRefs - 4);
  assert.equal(fresh.refs, freshRefs + 2);
  const inBox = walk(owner, '/inside', fs.pwd);
  assert.equal(typeof inBox === 'number' ? inBox : inBox.node, visible);
  const outside = walk(owner, '/outside', fs.pwd);
  assert.equal(typeof outside === 'number' ? outside : outside.node, null);
});

test('a put-old outside the new mount refuses before topology, executable watches or live contexts change', t => {
  const {vfs, fs, events, reads, call, path, mkdir, pin, watch, owner} = owned(t);
  const box = mkdir('/box'), sibling = mkdir('/sibling'), old = vfs.mount;
  const attached = (name: number) => {
    const [fd, m] = pin(name, CLONE_TREE);
    assert.equal(call(MOVE_MOUNT, fd, 0, CWD, name, FROM_EMPTY), 0);
    return m;
  };
  const fresh = attached(box), other = attached(sibling);
  old.locked = true;
  watch(fresh, 'new'); watch(old, 'old'); watch(other, 'sibling');
  const before = topology([old, fresh, other]), [root, pwd] = [fs.root, fs.pwd];
  reads.length = 0;
  assert.equal(call(PIVOT_ROOT, box, sibling), -E.INVAL);
  assert.deepEqual(reads, [box, sibling]);
  assert.deepEqual(topology([old, fresh, other]), before);
  assert.deepEqual(events, []);
  assert.equal(fs.root, root);
  assert.equal(fs.pwd, pwd);
  owner.cred = ROOT.with({effective: 0n});
  reads.length = 0;
  assert.equal(call(PIVOT_ROOT, 10000, 10001), -E.PERM);
  assert.deepEqual(reads, []);
  owner.cred = ROOT;
  const missing = path('/no-entry/intermediate');
  assert.equal(call(PIVOT_ROOT, missing, 10001), -E.NOENT);
  assert.deepEqual(reads, [missing]);
});

test('both move forms refuse loops and propagation restrictions without detaching', t => {
  const {vfs, events, call, mkdir, pin, watch} = owned(t);
  const box = mkdir('/box'), beneath = mkdir('/box/inside'), elsewhere = mkdir('/elsewhere');
  const [fd, m] = pin(box, CLONE_TREE);
  assert.equal(call(MOVE_MOUNT, fd, 0, CWD, box, FROM_EMPTY), 0);
  watch(m, 'tree');
  const old = vfs.mount, state = topology([old, m]);
  assert.equal(call(MOVE_MOUNT, fd, 0, CWD, beneath, FROM_EMPTY), -E.LOOP);
  assert.equal(call(MOUNT, box, beneath, 0, MS_MOVE, 0), -E.LOOP);
  assert.deepEqual(topology([old, m]), state);
  assert.deepEqual(events, []);
  setSpread(old, SPREAD.SHARED);
  const shared = topology([old, m]);
  assert.equal(call(MOVE_MOUNT, fd, 0, CWD, elsewhere, FROM_EMPTY), -E.INVAL);
  assert.equal(call(MOUNT, box, elsewhere, 0, MS_MOVE, 0), -E.INVAL);
  assert.deepEqual(topology([old, m]), shared);
  assert.deepEqual(events, []);
  setSpread(old, SPREAD.PRIVATE);
  const source = m.point!;
  assert.equal(call(MOUNT, box, elsewhere, 0, MS_MOVE, 0), 0);
  assert.equal(source.covered, null);
  assert.equal(m.point?.covered?.at(-1), m);
  assert.equal(events.length, 1);
  assert.equal(m.refs, 1);
});

test('a detached tree joins its destination and the existing shared peer without sharing its FD', t => {
  const {vfs, space, fds, call, mkdir, pin, alias} = owned(t);
  const src = mkdir('/source'), destination = mkdir('/destination'), point = vfs.lookup('/destination');
  const [fd, m] = pin(src, CLONE_TREE);
  setSpread(vfs.mount, SPREAD.SHARED);
  const peer = alias(), otherSpace = peer.space;
  assert.equal(call(MOVE_MOUNT, fd, 0, CWD, destination, FROM_EMPTY), 0);
  const [first, copied] = point.covered!;
  assert.equal(first, m);
  assert.notEqual(copied, m);
  assert.equal(m.parent, vfs.mount);
  assert.equal(copied.parent, peer);
  assert.equal(m.space, space);
  assert.equal(copied.space, otherSpace);
  assert.equal(m.root, copied.root);
  assert.equal(m.group, copied.group);
  assert.notEqual(m.group, 0);
  assert.deepEqual([m.refs, copied.refs], [1, 0]);
  assert.equal(fds.get(fd)?.mnt, m);
});

test('both move forms refuse an unbindable descendant before publishing under a shared destination', t => {
  const {vfs, space, call, mkdir, pin, watch, events} = owned(t);
  const box = mkdir('/box'), nested = vfs.mkdirp('/box/nested'), dst = mkdir('/dst');
  const [sfd, src] = pin(box, CLONE_TREE);
  const [dfd, parent] = pin(dst, CLONE_TREE);
  assert.equal(call(MOVE_MOUNT, sfd, 0, CWD, box, FROM_EMPTY), 0);
  assert.equal(call(MOVE_MOUNT, dfd, 0, CWD, dst, FROM_EMPTY), 0);
  const child = new Mount(new Super('tmpfs', 0x01021994, new Dir()));
  assert.equal(put(child, {mnt: src, node: nested}, src.root as Dir, 'nested'), 0);
  setSpread(child, SPREAD.UNBINDABLE);
  setSpread(parent, SPREAD.SHARED);
  watch(src, 'source'); watch(child, 'child');
  const state = topology(tree(space.top));
  assert.equal(call(MOVE_MOUNT, sfd, 0, dfd, 0, FROM_EMPTY | TO_EMPTY), -E.INVAL);
  assert.equal(call(MOUNT, box, dst, 0, MS_MOVE, 0), -E.INVAL);
  assert.deepEqual(topology(tree(space.top)), state);
  assert.deepEqual(events, []);
});

test('move_mount respects exact namespace ownership and argument priority even for aliased directory nodes', t => {
  const {vfs, space, fds, owner, call, path, mkdir, pin, alias, watch, reads, events} = owned(t);
  const dest = mkdir('/destination'), [ownFd, detached] = pin(mkdir('/source'), CLONE_TREE);
  const foreign = alias(), otherSpace = foreign.space;
  const foreignFd = fds.install(new Description('dir', {mnt: foreign, node: foreign.root, flags: 0x200000}));
  assert.equal(foreign.root, vfs.mount.root);
  watch(detached, 'detached'); watch(foreign, 'foreign');
  const before = topology([detached, foreign, ...tree(space.top)]), empty = path('');
  const missing = 10000;
  reads.length = 0;
  owner.cred = ROOT.with({effective: 0n});
  assert.equal(call(MOVE_MOUNT, ownFd, missing, foreignFd, missing, 8), -E.INVAL);
  assert.equal(call(MOVE_MOUNT, ownFd, missing, foreignFd, missing, FROM_EMPTY | TO_EMPTY), -E.PERM);
  assert.deepEqual(reads, []);
  owner.cred = ROOT;
  assert.equal(call(MOVE_MOUNT, 100, empty, foreignFd, missing, FROM_EMPTY | TO_EMPTY), -E.BADF);
  assert.deepEqual(reads, [empty]);
  assert.equal(call(MOVE_MOUNT, ownFd, empty, foreignFd, empty, FROM_EMPTY | TO_EMPTY), -E.INVAL);
  assert.equal(call(MOVE_MOUNT, foreignFd, empty, CWD, dest, FROM_EMPTY), -E.INVAL);
  assert.deepEqual(topology([detached, foreign, ...tree(space.top)]), before);
  assert.deepEqual(events, []);
  assert.equal(detached.space, null);
  assert.equal(foreign.space, otherSpace);
  assert.deepEqual([detached.refs, foreign.refs], [1, 1]);
});
