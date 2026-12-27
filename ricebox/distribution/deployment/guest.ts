// A root run from Node: a directory of this computer or a distribution, in the Linux machine the browser runs.
import {lstatSync, readdirSync, readlinkSync} from 'node:fs';
import {readFile} from 'node:fs/promises';
import {join} from 'node:path';
import type {Device} from '../../sods/src/sdk/index.ts';
import {FileTree, TYPE, type TreeNode} from '../../sods/src/sdk/tree.ts';
import {digest} from '../host/node/hash.ts';
import type {MachineBytes} from '../format/machine.ts';
import {openGuest, type GuestEvents} from '../runtime/guest/machine.ts';
import {packedTree} from '../runtime/guest/tree.ts';
import {packReader} from '../runtime/release/pack-reader.ts';
import type {openDistribution} from './local.ts';

/** The tree at `directory`, all of it root's; a file is read when the guest first reads it. */
export function directoryTree(directory: string): FileTree {
  const tree = new FileTree(), names = new Map<string, TreeNode>();
  const add = (from: string, to: TreeNode) => {
    for (const name of readdirSync(from)) {
      const path = join(from, name), stat = lstatSync(path);
      if (stat.isDirectory()) add(path, tree.add(to, name, tree.node(TYPE.directory | (stat.mode & 0o7777))));
      else if (stat.isSymbolicLink()) {
        const link = tree.node(TYPE.link | 0o777);
        link.target = readlinkSync(path);
        tree.add(to, name, link);
      } else if (stat.isFile()) {
        const key = `${stat.dev}:${stat.ino}`, known = names.get(key);
        if (known) { tree.link(to, name, known); continue; }
        const file = tree.node(TYPE.file | (stat.mode & 0o7777));
        file.lazy(stat.size, async () => new Uint8Array(await readFile(path)));
        names.set(key, tree.add(to, name, file));
      }
    }
  };
  add(directory, tree.root);
  return tree;
}

/** The tree of an opened distribution, read from its packs as the browser reads it. */
export function distributionTree(web: ReturnType<typeof openDistribution>): FileTree {
  return packedTree(web.index, packReader(web.index, 'file:///', {
    range: async (url, at, length) => ({status: 206, bytes: web.readRange(url.slice(url.lastIndexOf('/') + 1), at, length, new Uint8Array(length))}),
    digest: async bytes => new Uint8Array(digest(bytes)), decode: (stored, size) => web.unzstd(stored, size),
  })).tree;
}

/** A guest of `root` in this process. */
export async function startGuest(machine: Pick<MachineBytes, 'compiler' | 'kernel' | 'init'>, root: FileTree, events: GuestEvents,
                                 {kept = new FileTree(), ramBytes = 512 << 20, network}: {kept?: FileTree; ramBytes?: number; network?: Device} = {}) {
  const compiler = await WebAssembly.compile(machine.compiler as BufferSource);
  return openGuest(compiler, {image: machine.kernel as Uint8Array<ArrayBuffer>, init: machine.init, ramBytes}, {root, kept, network}, events);
}
