// Real namespace path resolution and Linux x86-64 stat encoding. Neither the
// instruction translator nor an outer host path namespace decides these.
import {Dir, E, FsError, WALK, pathOf, walk, type Entry, type Found, type Mount, type Place} from './fs.ts';
import {shownIn, type Cred} from './cred.ts';
import type {FdTable} from './fd.ts';
export interface PathOwner {
  readonly root: Place; readonly cred: Cred; readonly fs: {readonly root: Place; readonly pwd: Place};
  readonly fds: FdTable;
}
const AT_FDCWD = -100, fail=(errno: number):never=>{throw new FsError(errno);};
/** Where a path that is not from the root starts: where the process works, or what `dirfd` holds open. */
export function base(p: PathOwner, dirfd: bigint): Place {
  // (An int, as Linux takes it: its low 32 bits. AT_FDCWD written into a 32-bit register comes with nothing above it.)
  const fd = Number(BigInt.asIntN(32, dirfd));
  if (fd === AT_FDCWD) return p.fs.pwd;
  const d = p.fds.get(fd) ?? fail(E.BADF);
  return d.mnt && d.node ? {mnt: d.mnt, node: d.node} : fail(E.NOTDIR);
}

/** `name` walked from `dirfd` by `p` (fs.ts walk): where it came to, or the errno. One from the root asks nothing of `dirfd`. */
export const look = (p: PathOwner, dirfd: bigint, name: string, how = WALK.FOLLOW): Found | number =>
  walk(p, name, name.charCodeAt(0) === 47 && !(how & (WALK.BENEATH | WALK.IN_ROOT)) ? p.fs.root : base(p, dirfd), how);

/** What is at `name`, and the mount it is in. Thrown: the walk's errno, or ENOENT where nothing is there. */
export function at(p: PathOwner, dirfd: bigint, name: string, follow = true): Found & {node: Entry} {
  const r = look(p, dirfd, name, follow ? WALK.FOLLOW : 0);
  if (typeof r === 'number') return fail(r);
  return r.node ? r as Found & {node: Entry} : fail(E.NOENT);
}

const encoder = new TextEncoder();
export function cwdBytes(p: Pick<PathOwner, 'fs'>): Uint8Array<ArrayBuffer> {
  const here = p.fs.pwd;
  if (here.node instanceof Dir && here.node.lies === false) return fail(E.NOENT);
  return encoder.encode(pathOf(p.fs.root, here.mnt, here.node, null, '', '(unreachable)') + '\0');
}

/** What a stat says of: a node, or what a descriptor without one stands for (a pipe, the console, a socket). */
export interface Statted {
  mode: number; ino: number; nlink: number; uid: number; gid: number; mtime: number; rdev?: number; size?: number;
  /** The device it is on: the root's file system (1) unless said (a pipe's is pipefs). */
  dev?: number;
  atime?: number; atimeNs?: number; mtimeNs?: number; ctime?: number;
  readonly isFile: boolean; readonly isDir: boolean; readonly isLink: boolean;
}
/** `n` (a safe integer, negative too) at `at` as a 64-bit little-endian word, in two halves: no BigInt made for it. */
export function put64(v: DataView, at: number, n: number): void {
  v.setUint32(at, n >>> 0, true);
  v.setInt32(at + 4, Math.floor(n / 4294967296), true);
}

/** A struct stat as it is made: put together here, then put in the guest's memory at once (in it whole, or EFAULT). */
export function statBytes(cred: Cred, node: Statted, mnt: Mount | null = null): Uint8Array<ArrayBuffer> {
  const bytes=new Uint8Array(144), v=new DataView(bytes.buffer), at=0, ns=cred.ns;
  const size = node.isFile || node.isLink ? node.size ?? 0 : node.isDir ? 4096 : 0;
  put64(v, at, node.dev ?? mnt?.sb.dev ?? 1);
  put64(v, at + 8, node.ino);
  put64(v, at + 16, node.nlink);
  v.setUint32(at + 24, node.mode, true);
  // (its owner and group as the caller's user namespace numbers them; no one's, where it has no number for them)
  v.setUint32(at + 28, ns.parent ? shownIn(ns, node.uid) : node.uid, true);
  v.setUint32(at + 32, ns.parent ? shownIn(ns, node.gid, true) : node.gid, true);
  put64(v, at + 40, node.rdev ?? 0);
  put64(v, at + 48, size);
  put64(v, at + 56, 4096);
  // What it takes on a disk, in 512-byte units, as Linux's filesystems count it: whole 4 KiB blocks (a symlink's
  // target is kept in its inode, and takes none).
  put64(v, at + 64, node.isLink ? 0 : Math.ceil(size / 4096) * 8);
  // atime, mtime, ctime: as set (utimensat keeps nanoseconds), else the time of the last change.
  const times = (off: number, ms: number, ns: number | undefined) => {
    put64(v, at + off, Math.floor(ms / 1000));
    put64(v, at + off + 8, ns ?? Math.floor(ms % 1000) * 1e6);
  };
  times(72, node.atime ?? node.mtime, node.atimeNs);
  times(88, node.mtime, node.mtimeNs);
  times(104, node.ctime ?? node.mtime, undefined);
  return bytes;
}
