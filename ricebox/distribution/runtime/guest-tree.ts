// The files a machine is lent: a packed root whose files are fetched and checked when they are first read, and the
// one directory a page keeps in step with the guest.
import {FileTree, TreeNode, TYPE} from '../../sods/src/sdk/tree.ts';
import {mountPackFiles, type MountTarget, type Packed} from '../format/mount.ts';
import {entriesOf} from '../format/pack.ts';
import {fetchStored, type ReadRange} from './pack-range.ts';
import type {Sha256} from '../format/pack.ts';

/** Reads one file of the packs whole, checked and expanded. */
export type ReadMember = (file: Packed['files'][number]) => Promise<Uint8Array>;

export function packReader(index: Packed, url: string, tools: {
  range: ReadRange; sha256: Sha256; decode(stored: Uint8Array, size: number): Uint8Array;
}): ReadMember {
  const entries = entriesOf(index);
  return async file => {
    if (!file.len) return new Uint8Array(0);
    const pack = index.packs[file.pack], lines = entries[file.pack], entry = lines?.get(file.at);
    if (!pack || !lines || !entry || entry.len !== file.len) throw new Error('root: a file outside its pack');
    const stored = await fetchStored({url, pack: pack.name, at: file.at, len: file.len, lines: lines.size, line: entry.line},
      tools.sha256, tools.range);
    return file.raw ? Uint8Array.from(stored) : tools.decode(stored, file.size);
  };
}

/** Mount an authenticated index as a tree. Nothing is read. */
export function packedTree(index: Packed, read: ReadMember, now?: () => number): FileTree {
  const tree = new FileTree(now);
  const target: MountTarget<TreeNode, TreeNode, Promise<Uint8Array>> = {
    directory: (path, mode) => tree.directory(path, mode),
    parent: path => tree.directory(path),
    hasAt: (dir, name) => dir.children!.has(name),
    symlinkAt(dir, name, to) { const node = tree.node(TYPE.link | 0o777); node.target = to; tree.add(dir, name, node); },
    fileAt(dir, name, mode, size, load) {
      const node = tree.node(TYPE.file | (mode & 0o7777));
      node.lazy(size, load);
      return tree.add(dir, name, node);
    },
    hardlinkAt: (dir, name, node) => tree.link(dir, name, node),
  };
  mountPackFiles(target, index, read);
  return tree;
}

/** What changed: directories made, files written (their bytes, whether each was there before), and what went. */
export interface Changes { dirs: string[]; files: {path: string; bytes: Uint8Array; existed: boolean}[]; removed: string[] }
type Seen = {node: TreeNode; version: number};

/** One tree kept in step with the outside: what the guest changes is
 * reported, and what the outside puts in is not reported back. Paths are
 * relative. A removed directory is reported once; one replaced by a file
 * also names what was in it, so an adapter need not delete unseen entries. */
export class TreeMirror {
  readonly tree: FileTree;
  #seen: Map<string, Seen>;
  #at: number;
  constructor(tree: FileTree) {
    this.tree = tree;
    this.#seen = this.#now();
    this.#at = tree.changes;
  }
  #now(): Map<string, Seen> {
    const out = new Map<string, Seen>();
    const walk = (dir: TreeNode, prefix: string) => {
      for (const [name, node] of dir.children!) {
        const type = node.type;
        if (type !== TYPE.directory && type !== TYPE.file) continue;
        const path = prefix + name;
        out.set(path, {node, version: node.version});
        if (node.children) walk(node, path + '/');
      }
    };
    walk(this.tree.root, '');
    return out;
  }
  /** What changed in the guest since the last call; null when nothing did. */
  changes(): Changes | null {
    if (this.tree.changes === this.#at) return null;
    const now = this.#now(), dirs: string[] = [], files: Changes['files'] = [], removed: string[] = [];
    for (const [path, {node, version}] of now) {
      const before = this.#seen.get(path);
      if (node.children) { if (!before?.node.children) dirs.push(path); continue; }
      if (before?.node === node && before.version === version) continue;
      const bytes = node.contents();
      if (bytes instanceof Promise) throw new Error('a kept directory holds only files that are here');
      files.push({path, bytes: bytes.slice(), existed: !!before && !before.node.children});
    }
    const replaced = new Set<string>();
    for (const [path, {node}] of this.#seen) {
      const after = now.get(path)?.node;
      if (after && !!after.children === !!node.children) continue;
      const parent = path.includes('/') ? path.slice(0, path.lastIndexOf('/')) : null;
      const inside = parent !== null && replaced.has(parent);
      if (node.children && (after || inside)) replaced.add(path);
      if (!inside && parent && this.#seen.has(parent) && !now.has(parent)) continue;
      removed.push(path);
    }
    this.#seen = now;
    this.#at = this.tree.changes;
    return dirs.length || files.length || removed.length ? {dirs, files, removed} : null;
  }
  /** Put an outside change in: bytes for a file, null to remove, 'dir' for a directory. */
  put(path: string, what: Uint8Array | null | 'dir'): void {
    const parts = path.split('/');
    if (parts.some(part => !part || part === '.' || part === '..')) return;
    if (what === 'dir') this.tree.directory(path);
    else if (what === null) this.tree.discard(path);
    else {
      const old = this.tree.find(path);
      if (old?.children) this.tree.discard(path);
      this.tree.put(path, what, old?.type === TYPE.file ? old.mode : 0o644);
    }
    // What was put in is how things are now. The directories made on the way count too.
    const now = this.#now(), under = (name: string) => name === path || name.startsWith(path + '/') || path.startsWith(name + '/');
    for (const [name, seen] of now) if (under(name) && (name.length >= path.length || !this.#seen.has(name))) this.#seen.set(name, seen);
    for (const name of [...this.#seen.keys()]) if (under(name) && !now.has(name)) this.#seen.delete(name);
  }
}
