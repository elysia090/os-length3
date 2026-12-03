// A root from packs (ricebox/distribution/build/distribution.ts), put in a tree someone lends (MountTarget: a kernel's, sods' linux.ts
// mountTarget, or any other): its directories and links at once, each file's bytes only when a program first reads
// it. A kernel reads inside a system call, where nothing can wait, so the bytes are fetched synchronously:
// `range(pack, at, len)` returns them from the pack of that name (in a Worker, a synchronous Range request, pack.ts
// syncRange; in node, a read of the pack file), and they are used only once they are checked against the pack's
// table (table.ts; `sha256`: in a Worker the translator's, in node its own). A file
// is stored as zstd frames (`decode(bytes, size)` gives it back: in a Worker the translator's decoder, in node its
// own) or as it is (`raw`), whichever is smaller.

import {checkedRange, type Sha256} from './pack.ts';

/** The root's index, as far as mounting it reads it (what serves it holds all of it). */
export interface Packed {
  codec: string;
  /** Each pack: its name (its table's digest), the package whose files it holds (or local), its length. */
  packs: {name: string; owner?: string; bytes: number}[];
  dirs: {path: string; mode: number}[];
  links: {path: string; target: string}[];
  files: {path: string; mode: number; size: number; pack: number; at: number; len: number; raw?: boolean}[];
}
/** How a pack is read. The decoder gives the mounted file ownership of its output. */
export interface Reading { range: (pack: string, at: number, len: number) => Uint8Array; decode: (bytes: Uint8Array, size: number) => Uint8Array; sha256: Sha256 }
/** A file given with its bytes (and the root's own, `root`). */
export interface Given { path: string; bytes: Uint8Array; mode?: number; root?: boolean }

/**
 * The file operations an image consumer lends. D is a directory identity
 * valid during a synchronous mount; no execution engine or inode layout
 * crosses the port. Installing one name must not replace any parent.
 */
export interface MountTarget<F, D> {
  directory(path: string, mode: number): D;
  parent(path: string): D;
  hasAt(dir: D, name: string): boolean;
  symlinkAt(dir: D, name: string, target: string): void;
  fileAt(dir: D, name: string, mode: number, size: number, read: () => Uint8Array, origin: string, ownership?: 'owned'): F;
  hardlinkAt(dir: D, name: string, file: F): void;
}

/** Put the pack's tree under `at`; existing names stay. Hard links keep one identity and files stay lazy. */
export function mountPack<F, D>(target: MountTarget<F, D>, index: Packed, {range, decode, sha256}: Reading, at = '/'): void {
  if (index.codec !== 'zstd') throw new Error(`root: packs in ${index.codec ?? 'an older form'} are not read here`);
  const base = at === '/' ? '' : at.replace(/\/$/, '');
  const dirs = new Map<string, D>();
  for (const d of index.dirs) {
    const path = base + d.path;
    dirs.set(path, target.directory(path, d.mode));
  }
  const parent = (path: string): D => {
    const known = dirs.get(path);
    if (known !== undefined) return known;
    const dir = target.parent(path);
    dirs.set(path, dir);
    return dir;
  };
  for (const l of index.links) {
    const path = base + l.path, at = path.lastIndexOf('/');
    const dir = parent(path.slice(0, at) || '/'), name = path.slice(at + 1);
    if (!target.hasAt(dir, name)) target.symlinkAt(dir, name, l.target);
  }
  const named = new Map<string, F>();
  const read = checkedRange(index, range, sha256);
  const prefixes = index.packs.map(pack => pack.name.replace(/\.pack$/, ''));
  for (const f of index.files) {
    const path = base + f.path, at = path.lastIndexOf('/');
    const dir = parent(path.slice(0, at) || '/'), name = path.slice(at + 1);
    if (target.hasAt(dir, name)) continue;
    const prefix = prefixes[f.pack];
    if (prefix === undefined) throw new Error('root: file names an absent pack');
    const where = `${f.pack}:${f.at}:${f.len}`;
    const same = f.len ? named.get(where) : undefined;
    if (same !== undefined) { target.hardlinkAt(dir, name, same); continue; }
    const file = target.fileAt(dir, name, f.mode, f.size, () => {
      const stored = read(f.pack, f.at, f.len);
      return f.raw ? new Uint8Array(stored) : decode(stored, f.size);
    }, `${prefix}_${f.at}_${f.len}`, 'owned');
    if (f.len) named.set(where, file);
  }
}
