import assert from 'node:assert/strict';
import {test} from 'node:test';
import {FileTree, TYPE} from '../../../sods/src/sdk/tree.ts';
import type {Packed} from '../../format/mount.ts';
import {packedTree, TreeMirror} from '../guest-tree.ts';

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
