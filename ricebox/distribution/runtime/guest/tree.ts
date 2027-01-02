// The files a machine is lent: a packed root whose files are fetched and checked when they are first read, and the
// one directory a page keeps in step with the guest.
import {FileTree, TreeNode, TYPE} from '../../../sods/src/sdk/tree.ts';
import {mountPackFiles, type MountTarget, type Packed} from '../../format/mount.ts';
import type {ReadMember} from '../release/pack-reader.ts';

/** Mount an authenticated index as a tree. Nothing is read. What was fetched stays while it fits in `room` bytes:
 * the guest has a copy of what it uses, and a file let go is read again from the browser's own cache. */
export function packedTree(index: Packed, read: ReadMember, {room = 64 << 20, now}: {room?: number; now?: () => number} = {}) {
  const tree = new FileTree(now), here = new Set<TreeNode>();
  let held = 0;
  const forget = (node: TreeNode) => { here.delete(node); held -= node.held; return node.forget(); };
  const target: MountTarget<TreeNode, TreeNode, Promise<Uint8Array>> = {
    directory: (path, mode) => tree.directory(path, mode),
    parent: path => tree.directory(path),
    hasAt: (dir, name) => dir.children!.has(name),
    symlinkAt(dir, name, to) { const node = tree.node(TYPE.link | 0o777); node.target = to; tree.add(dir, name, node); },
    fileAt(dir, name, mode, size, load) {
      const node = tree.node(TYPE.file | (mode & 0o7777));
      node.lazy(size, async () => {
        const bytes = await load();
        for (const old of here) if (held + size > room) forget(old); else break;
        here.add(node);
        held += size;
        return bytes;
      });
      return tree.add(dir, name, node);
    },
    hardlinkAt: (dir, name, node) => tree.link(dir, name, node),
  };
  mountPackFiles(target, index, read);
  return {tree, held: () => held, free() { let bytes = 0; for (const node of [...here]) bytes += forget(node); return bytes; }};
}

/** What changed: directories made, files written (their bytes, whether each was there before), and what went. */
export interface Changes { dirs: string[]; files: {path: string; bytes: Uint8Array; existed: boolean}[]; removed: string[] }
/** A name as it was last told of: a file at a version, or a directory with its names. */
interface Told { node: TreeNode; version: number; names: Map<string, Told> | null }

const kept = (node: TreeNode) => node.type === TYPE.directory || node.type === TYPE.file;
function told(node: TreeNode): Told {
  if (!node.children) return {node, version: node.version, names: null};
  const names = new Map<string, Told>();
  for (const [name, child] of node.children) if (kept(child)) names.set(name, told(child));
  return {node, version: node.version, names};
}

/** One tree kept in step with the outside: what the guest changes is reported, and what the outside puts in is not
 * reported back. Paths are relative. A removed directory is reported once; one replaced by a file also names what was
 * in it, so an adapter need not delete unseen entries. Only the names something changed at are looked at. */
export class TreeMirror {
  readonly tree: FileTree;
  #told: Told;
  /** The names to look at in each directory, and in each directory on the way to it; null to look at all of them. */
  #look: Map<TreeNode, Set<string>> | null = new Map();
  constructor(tree: FileTree) {
    this.tree = tree;
    this.#told = told(tree.root);
    tree.changed = this.#changed;
  }
  readonly #changed = (dir: TreeNode | null, name: string) => {
    if (!dir) this.#look = null;
    for (let at = dir, below = name; at && this.#look; below = at.name, at = at.parent) {
      const names = this.#look.get(at);
      if (!names) this.#look.set(at, new Set([below]));
      else if (names.has(below)) return;
      else names.add(below);
    }
  };

  /** What changed in the guest since the last call; null when nothing did. */
  changes(): Changes | null {
    const look = this.#look;
    if (look && !look.size) return null;
    this.#look = new Map();
    const out: Changes = {dirs: [], files: [], removed: []};
    this.#compare(this.#told, '', look, out);
    return out.dirs.length || out.files.length || out.removed.length ? out : null;
  }

  #compare(was: Told, prefix: string, look: Map<TreeNode, Set<string>> | null, out: Changes): void {
    const {node: dir} = was, names = was.names!;
    const one = (name: string, node: TreeNode | undefined) => {
      const path = prefix + name, before = names.get(name);
      if (node && !kept(node)) node = undefined;
      if (before && (!node || !before.names !== !node.children)) {
        out.removed.push(path);
        if (node && before.names) this.#all(before.names, path + '/', out.removed);
        names.delete(name);
      }
      if (!node) return;
      if (node.children) {
        let at = names.get(name);
        if (!at) { out.dirs.push(path); names.set(name, at = {node, version: node.version, names: new Map()}); }
        // Another directory in its place is looked at whole: nothing of it was told.
        const whole = !before?.names || at.node !== node;
        at.node = node;
        this.#compare(at, path + '/', whole ? null : look, out);
        return;
      }
      if (before?.node === node && before.version === node.version) return;
      const bytes = node.contents();
      if (bytes instanceof Promise) throw new Error('a kept directory holds only files that are here');
      out.files.push({path, bytes: bytes.slice(), existed: !!before && !before.names});
      names.set(name, {node, version: node.version, names: null});
    };
    if (look) { for (const name of look.get(dir) ?? []) one(name, dir.children!.get(name)); return; }
    for (const name of [...names.keys()]) if (!dir.children!.has(name)) one(name, undefined);
    for (const [name, node] of dir.children!) one(name, node);
  }
  #all(names: Map<string, Told>, prefix: string, to: string[]): void {
    for (const [name, {names: below}] of names) { to.push(prefix + name); if (below) this.#all(below, prefix + name + '/', to); }
  }

  /** Put an outside change in: bytes for a file, null to remove, 'dir' for a directory. */
  put(path: string, what: Uint8Array | null | 'dir'): void {
    const parts = path.split('/');
    if (parts.some(part => !part || part === '.' || part === '..')) return;
    const {tree} = this;
    if (what === 'dir') tree.directory(path);
    else if (what === null) tree.discard(path);
    else {
      const old = tree.find(path);
      if (old?.children) tree.discard(path);
      tree.put(path, what, old?.type === TYPE.file ? old.mode : 0o644);
    }
    // What was put in is how things are now. The directories made on the way count too.
    let at = this.#told, dir: TreeNode | undefined = tree.root;
    for (const [n, name] of parts.entries()) {
      const node: TreeNode | undefined = dir!.children!.get(name);
      if (n === parts.length - 1 || !node?.children) {
        if (node && kept(node)) at.names!.set(name, told(node)); else at.names!.delete(name);
        return;
      }
      let next = at.names!.get(name);
      if (!next) at.names!.set(name, next = {node, version: node.version, names: new Map()});
      if (!next.names) return; // the guest put a directory where a file was, and that is still to be told
      at = next;
      dir = node;
    }
  }
}
