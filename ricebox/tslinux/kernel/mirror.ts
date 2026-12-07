// One directory of the guest kept in step with the outside: what the guest
// changes under `root` is reported as changes, and what the outside changes
// is put in without being reported back. Product path policies belong to the caller.
//
// A change is {dirs: [rel], files: [{path: rel, bytes, existed}], removed: [rel]}.
// Paths are relative to `root`. A removed directory is reported once. A directory
// replaced by a file also names its former descendants, so an adapter need not delete unseen entries.

import {counted, Dir, File, type Vfs} from './fs.ts';

/** What is under the root, as last seen: a directory, or a file and its version and size then. */
type Seen = {node: Dir; dir: true} | {node: File; dir: false; version: number; size: number};
/** What changed: directories made, files written (their bytes, whether each was there before), and what went. */
export interface Changes { dirs: string[]; files: {path: string; bytes: Uint8Array; existed: boolean}[]; removed: string[] }

/** Every directory and file under `dir`, by relative path. */
function walk(dir: Dir, prefix: string, out: Map<string, Seen>): Map<string, Seen> {
  for (const [name, node] of dir.entries) {
    const rel = prefix ? `${prefix}/${name}` : name;
    if (node instanceof Dir) { out.set(rel, {node, dir: true}); walk(node, rel, out); }
    else if (node instanceof File) { if (node.maps) node.settle(); out.set(rel, {node, dir: false, version: node.version, size: node.size}); }
  }
  return out;
}

type OutsideValue = Uint8Array | null | 'dir';

function putMirror(vfs: Vfs, root: string, rel: string, what: OutsideValue): string[] | null {
  const parts = rel.split('/');
  if (!rel || parts.some((p) => !p || p === '.' || p === '..')) return null;
  const path = `${root}/${rel}`;
  if (what === 'dir') vfs.mkdirp(path);
  else if (what === null) {
    const at = path.lastIndexOf('/');
    try { const dir = vfs.lookup(path.slice(0, at), '/'); if (dir instanceof Dir) dir.entries.delete(path.slice(at + 1)); } catch { /* already gone */ }
  } else vfs.writeFile(path, what);
  return parts;
}

export class Mirror {
  declare readonly vfs: Vfs;
  declare readonly root: string;
  declare seen: Map<string, Seen>;
  /** The changes counted (fs.ts counted) when it last looked: while it is the same, nothing changed to look for. */
  declare at: number;
  /** Before this mirror is published, apply already received changes in
   * order. Capture one baseline after the last change, never one per change. */
  constructor(vfs: Vfs, root: string, initial?: Iterable<{path: string; what: OutsideValue}>) {
    this.vfs = vfs;
    this.root = root;
    if (initial) for (const {path, what} of initial) putMirror(vfs, root, path, what);
    this.at = counted.changes;
    this.seen = this.now();
  }

  now(): Map<string, Seen> {
    let dir;
    try { dir = this.vfs.lookup(this.root, '/'); } catch { return new Map(); }
    return dir instanceof Dir ? walk(dir, '', new Map()) : new Map();
  }

  /**
   * What changed in the guest since the last call; null when nothing did. Asked as often as anything is said (before
   * each piece of output: ricebox/distribution/runtime/worker.ts), so nothing changed anywhere is told without looking.
   */
  changes(): Changes | null {
    if (counted.changes === this.at && !counted.mapped) return null;
    const at = counted.changes;
    const now = this.now();
    const dirs: string[] = [], files: Changes['files'] = [], removed: string[] = [];
    for (const [rel, e] of now) {
      const before = this.seen.get(rel);
      if (e.dir) { if (!before?.dir) dirs.push(rel); continue; }
      if (before && !before.dir && before.node === e.node && before.version === e.version && before.size === e.size) continue;
      files.push({path: rel, bytes: e.node.bytes(), existed: !!before && !before.dir});
    }
    const replacedDirs = new Set<string>();
    for (const [rel, e] of this.seen) {
      const after = now.get(rel);
      if (after?.dir === e.dir) continue;
      const parent = rel.includes('/') ? rel.slice(0, rel.lastIndexOf('/')) : null;
      // walk() inserts parents before children. A replacement carries the full old
      // path inventory; ordinary removals keep their compact, top-only contract.
      const inside = parent !== null && replacedDirs.has(parent);
      if (e.dir && (after !== undefined || inside)) replacedDirs.add(rel);
      if (!inside && parent && this.seen.has(parent) && !now.has(parent)) continue;
      removed.push(rel);
    }
    const changes = dirs.length || files.length || removed.length ? {dirs, files, removed} : null;
    // Commit only after every capture succeeds. Keep the starting counter: a loader or
    // capture can change the tree, and that later change must remain observable.
    this.seen = now;
    this.at = at;
    return changes;
  }

  /** Put an outside change in: bytes for a file, null to remove, 'dir' for a directory. */
  put(rel: string, what: OutsideValue): void {
    const parts = putMirror(this.vfs, this.root, rel, what);
    if (!parts) return;
    // What was put in is now how things are; it is not a guest change.
    const now = this.now();
    // The directories a put made on the way count as put too.
    for (let i = 1; i < parts.length; i++) {
      const up = parts.slice(0, i).join('/');
      const e = now.get(up);
      if (e) this.seen.set(up, e);
    }
    for (const [k, e] of now) if (k === rel || k.startsWith(`${rel}/`)) this.seen.set(k, e);
    for (const k of [...this.seen.keys()]) if ((k === rel || k.startsWith(`${rel}/`)) && !now.has(k)) this.seen.delete(k);
  }
}
