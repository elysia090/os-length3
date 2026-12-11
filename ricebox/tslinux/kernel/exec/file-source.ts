// Executable authority comes from the caller's filesystem, credentials and
// live scope. A translated image or a cached pathname cannot issue that grant.
import {MAY, may, type Cred} from '../cred.ts';
import {E, File, FsError, MNT, WALK, pathOf, walk, type Found, type Place} from '../fs.ts';

export class ImageSourceChangedError extends Error {
  constructor() { super('Executable source changed during image preparation'); this.name = 'ImageSourceChangedError'; }
}
export function sourceRevision(node: File, revision: number): void {
  if (node.version !== revision) throw new ImageSourceChangedError();
}

export class ExecPreparationChangedError extends Error {
  constructor() { super('Exec preparation lost its calling process or authority'); this.name = 'ExecPreparationChangedError'; }
}

export interface ExecSource {
  readonly at: Found & {node: File};
  readonly describe: () => string;
  check(): void;
}

interface ExecPathOwner {
  readonly root: Place;
  readonly fs: {readonly root: Place; readonly pwd: Place};
  readonly cred: Cred;
}

/** Settle a possibly dirty source mapping before capturing its revision. */
export function execSource(process: ExecPathOwner, path: string, scope: () => void, fromRoot = false): ExecSource {
  let at: Found | number;
  try {
    at = fromRoot
      ? walk(process, path, process.fs.root, WALK.FOLLOW | WALK.IN_ROOT | WALK.NO_MAGICLINKS)
      : walk(process, path, process.fs.pwd);
  }
  finally { scope(); }
  if (typeof at === 'number') throw new FsError(at);
  const {node, mnt} = at;
  if (!node) throw new FsError(E.NOENT);
  if (!(node instanceof File)) throw new FsError(node.isDir ? E.ACCES : E.NOEXEC);
  const authorized = (): void => {
    if (!(node.mode & 0o111) || !may(process.cred, node, MAY.EXEC) || mnt.flags & MNT.NOEXEC) throw new FsError(E.ACCES);
  };
  authorized();
  const {space, parent, point} = mnt;
  try { if (node.maps) node.settle(); }
  finally { scope(); }
  const revision = node.version;
  const check = (): void => {
    scope();
    sourceRevision(node, revision);
    if (mnt.space !== space || mnt.parent !== parent || mnt.point !== point) throw new ExecPreparationChangedError();
    authorized();
  };
  check();
  const resolved = {...at, node};
  return {at: resolved, check, describe: () => pathOf(process.fs.root, mnt, node, resolved.parent, resolved.name)};
}
