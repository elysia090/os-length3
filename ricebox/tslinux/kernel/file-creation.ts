// Shared TSLinux mount/credential checks before an ordinary inode is created.
import {MAY, may, type Cred} from './cred.ts';
import {Dir, E, FsError, MNT,type Mount,type Entry,type Found} from './fs.ts';
import {Listing} from './made.ts';
const fail=(errno:number):never=>{throw new FsError(errno);};

/** A change to what `mnt` shows is refused where it, or its file system, is read-only (EROFS). */
export const writable = (mnt: Mount | null): void => { if (mnt && (mnt.flags & MNT.RDONLY || mnt.sb.readonly)) fail(E.ROFS); };

/**
 * The directory a new name goes in, where the walk `r` found none there: one that still lies somewhere (in one
 * removed nothing is made: ENOENT), in a mount that is written to, that is not made as it is looked at, and that
 * the caller may write to and search.
 */
export function making(p: {readonly cred:Cred}, r: Found): Dir {
  if (r.node || r.held !== undefined) fail(E.EXIST);
  const dir = r.parent;
  if (dir.lies === false) fail(E.NOENT);
  writable(r.up);
  if (dir instanceof Listing) fail(dir.refuses);
  if (!may(p.cred, dir, MAY.WRITE | MAY.EXEC)) fail(E.ACCES);
  return dir;
}
/** `node`, new in `dir`: its owner the one who makes it; its group the directory's where that is set-group-ID (and a directory made there is too). */
export function owned<T extends Entry>(p: {readonly cred:Cred}, dir: Dir, node: T): T {
  const c = p.cred;
  node.uid = c.fsuid;
  node.gid = dir.mode & 0o2000 ? dir.gid : c.fsgid;
  if (dir.mode & 0o2000 && node.isDir) node.mode |= 0o2000;
  return node;
}
