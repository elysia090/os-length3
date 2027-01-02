import assert from 'node:assert/strict';
import {test} from 'node:test';
import {FileTree, TYPE} from '../../../../sods/src/sdk/tree.ts';
import type {Packed} from '../../../format/mount.ts';
import {packedTree, TreeMirror} from '../tree.ts';

const text = (value: string) => new TextEncoder().encode(value);

function packed() {
  const file = (path: string, at: number, size: number) => ({path, mode: 0o755, size, pack: 0, at, len: size, raw: true});
  const index: Packed = {codec: 'zstd', packs: [{name: 'p.pack', bytes: 100}],
    dirs: [{path: '/usr/bin', mode: 0o755}], links: [{path: '/bin', target: 'usr/bin'}],
    files: [file('/usr/bin/one', 0, 4), file('/usr/bin/same', 0, 4), file('/usr/share/deep/two', 4, 6)]};
  const reads: string[] = [];
  const read = async ({path, size}: Packed['files'][number]) => { reads.push(path); return new Uint8Array(size).fill(size); };
  return {index, read, reads};
}

test('mounting reads nothing; names of one file are one file, read once', async () => {
  const {index, read, reads} = packed(), {tree} = packedTree(index, read);
  assert.deepEqual(reads, []);
  const one = tree.find('/usr/bin/one')!;
  assert.equal(tree.find('/usr/bin/same'), one);
  assert.equal(tree.find('/bin')!.target, 'usr/bin');
  assert.equal(tree.find('/usr/share/deep')!.type, TYPE.directory);
  assert.deepEqual(await one.contents(), new Uint8Array(4).fill(4));
  assert.deepEqual(await one.contents(), new Uint8Array(4).fill(4));
  assert.deepEqual(reads, ['/usr/bin/one']);
});

test('what was fetched is let go for room, oldest first, and read again when wanted', async () => {
  const {index, read, reads} = packed(), root = packedTree(index, read, {room: 8});
  const one = root.tree.find('/usr/bin/one')!, two = root.tree.find('/usr/share/deep/two')!;
  await one.contents();
  assert.equal(root.held(), 4);
  await two.contents();
  assert.equal(root.held(), 6);
  await one.contents();
  assert.deepEqual(reads, ['/usr/bin/one', '/usr/share/deep/two', '/usr/bin/one']);
  assert.equal(root.free(), 4);
  assert.equal(root.held(), 0);
});

test('a mirror reports what the guest changes, once, and not what was put in', () => {
  const tree = new FileTree();
  tree.put('kept', text('old'), 0o644);
  const mirror = new TreeMirror(tree);
  assert.equal(mirror.changes(), null);
  tree.put('kept', text('new'), 0o644);
  tree.put('dir/made', text('made'), 0o644);
  assert.deepEqual(mirror.changes(), {dirs: ['dir'], removed: [], files: [
    {path: 'kept', bytes: text('new'), existed: true}, {path: 'dir/made', bytes: text('made'), existed: false}]});
  assert.equal(mirror.changes(), null);
  mirror.put('from/outside', text('x'));
  mirror.put('kept', null);
  assert.equal(mirror.changes(), null);
  assert.equal(tree.find('kept'), undefined);
  mirror.put('../escape', text('x'));
  assert.equal(tree.find('../escape'), undefined);
  tree.discard('dir');
  assert.deepEqual(mirror.changes(), {dirs: [], files: [], removed: ['dir']});
});

test('a directory replaced by a file names what was in it', () => {
  const tree = new FileTree();
  tree.put('a/b/c', text('c'), 0o644);
  const mirror = new TreeMirror(tree);
  tree.discard('a');
  tree.put('a', text('now a file'), 0o644);
  const {files, removed} = mirror.changes()!;
  assert.deepEqual(files.map(({path, existed}) => [path, existed]), [['a', false]]);
  assert.deepEqual(removed.sort(), ['a', 'a/b', 'a/b/c']);
});

test('what is reported is the same however the changes are spread: every name of a file, moves, and changes of kind', () => {
  const tree = new FileTree();
  tree.put('a/one', text('1')); tree.put('a/two', text('2')); tree.put('b/three', text('3')); tree.directory('empty');
  const mirror = new TreeMirror(tree), dir = (path: string) => tree.find(path)!;
  const said = () => {
    const c = mirror.changes();
    return c && {dirs: c.dirs, files: c.files.sort((a, b) => a.path < b.path ? -1 : 1).map(f => `${f.path}=${new TextDecoder().decode(f.bytes)}${f.existed ? '*' : ''}`), removed: c.removed};
  };
  tree.link(dir('b'), 'also', dir('a/one'));
  assert.deepEqual(said(), {dirs: [], files: ['a/one=1*', 'b/also=1'], removed: []});
  tree.put('a/one', text('changed'));
  assert.deepEqual(said(), {dirs: [], files: ['a/one=changed*', 'b/also=changed*'], removed: []});
  // One name goes, wherever it was made first: the other is still followed.
  tree.remove(dir('b'), 'also', false);
  assert.deepEqual(said(), {dirs: [], files: ['a/one=changed*'], removed: ['b/also']});
  tree.put('a/one', text('again'));
  assert.deepEqual(said(), {dirs: [], files: ['a/one=again*'], removed: []});
  tree.move(tree.root, 'a', dir('b'), 'moved');
  assert.deepEqual(said(), {dirs: ['b/moved'], files: ['b/moved/one=again', 'b/moved/two=2'], removed: ['a']});
  tree.put('b/moved/two', text('deep'));
  assert.deepEqual(said(), {dirs: [], files: ['b/moved/two=deep*'], removed: []});
  tree.discard('b/three'); tree.put('b/three/inside', text('x'));
  assert.deepEqual(said(), {dirs: ['b/three'], files: ['b/three/inside=x'], removed: ['b/three']});
  // Made and gone between two looks: nothing to say.
  tree.put('empty/passing', text('x')); tree.discard('empty/passing');
  assert.equal(said(), null);
  // A change put in from outside leaves what the guest did beside it to be told.
  tree.put('b/guest', text('guest'));
  mirror.put('b/outside', text('outside'));
  assert.deepEqual(said(), {dirs: [], files: ['b/guest=guest'], removed: []});
});

test('a change costs what changed, not the whole directory kept', () => {
  const tree = new FileTree();
  for (let i = 0; i < 20_000; i++) tree.put(`d${i % 200}/f${i}`, text('x'));
  const mirror = new TreeMirror(tree);
  let looked = 0;
  for (const dir of tree.root.children!.values()) {
    const entries = dir.children!, each = entries[Symbol.iterator].bind(entries);
    entries[Symbol.iterator] = () => { looked++; return each(); };
  }
  for (let i = 0; i < 200; i++) mirror.put(`d${i}/f${i}`, text('outside'));
  assert.equal(looked, 0);
  tree.put('d7/f7', text('guest'));
  assert.deepEqual(mirror.changes()!.files.map(f => f.path), ['d7/f7']);
  assert.equal(looked, 0);
  tree.put('d7/new', text('guest'));
  assert.deepEqual(mirror.changes()!.files.map(f => f.path), ['d7/new']);
  assert.ok(looked <= 2);
});
