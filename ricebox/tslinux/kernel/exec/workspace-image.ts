// Authority for fresh, named executables produced in a guest workspace.
// The release inventory and the guest workspace never share a source grant.
import {Dir, down, E, File, FsError, MNT, type Found, type Mount, type Vfs} from '../fs.ts';
import {executableSourceFor, unchangedExecutableSource, type ExecutableSource} from '../executable-source.ts';
import type {Proc} from '../parts.ts';
import type {Translate} from '../../../sods/runtime/translation/translator.ts';

interface WorkspaceOwner {
  /** Workspace originally supplied by the mirror, if any. */
  readonly directory?: string;
  /** Only this verified box maker may establish the original private /tmp. */
  readonly privateTmpMaker?: ExecutableSource;
  readonly compiler: Pick<Translate, 'whole' | 'notProgram' | 'sha256'>;
}
export type WorkspaceExec = WorkspaceOwner & (
  | {publishedSources: Iterable<{readonly sha256: string; readonly size: number}>; findFingerprints?: never}
  | {publishedSources?: never; findFingerprints(size: number): readonly string[] | undefined}
);

/** Two disjoint birthplaces: a mirrored directory, or the private tmpfs the
 * authenticated maker actually mounts. Neither a pathname nor an arbitrary
 * tmpfs implies executable-source authority. */
function below(dir: Dir, root: Dir): boolean {
  for (let at: Dir | undefined = dir, steps = 0; at && steps < 4096; steps++, at = at.parent) {
    if (at.lies === false) return false;
    if (at === root) return true;
  }
  return false;
}

export class WorkspaceImages {
  readonly #directory?: Dir;
  readonly #maker?: ReturnType<typeof executableSourceFor>;
  readonly #tmpPoint?: Dir;
  // Authority must not keep the private guest namespace and its files alive.
  #private?: {mount: WeakRef<Mount>; revision: number};
  readonly #guestCreated = new WeakMap<File, 'mirror' | 'private'>();
  readonly #published = new Map<number, Set<string>>();
  readonly #fingerprints: WorkspaceExec['findFingerprints'];
  readonly compiler: WorkspaceExec['compiler'];

  constructor(vfs: Vfs, {directory, privateTmpMaker, compiler, publishedSources, findFingerprints}: WorkspaceExec) {
    if (directory !== undefined) {
      if (!directory.startsWith('/') || directory.slice(1).split('/').some(p => !p || p === '.' || p === '..')) {
        throw new TypeError('Workspace execution requires a canonical named directory');
      }
      const {node} = vfs.resolve(directory, '/', false);
      if (!(node instanceof Dir)) throw new TypeError('Workspace execution requires an existing directory');
      this.#directory = node;
    }
    if (privateTmpMaker) {
      this.#maker = executableSourceFor(privateTmpMaker, vfs);
      const point = vfs.root.entries.get('tmp');
      if (point instanceof Dir) this.#tmpPoint = point;
    }
    this.compiler = compiler;
    this.#fingerprints = findFingerprints;
    for (const {sha256, size} of publishedSources ?? []) {
      const matches = this.#published.get(size) ?? new Set<string>();
      matches.add(sha256);
      this.#published.set(size, matches);
    }
  }

  /** Called only after a new tmpfs was attached (never for bind, move or
   * remount). Capture once, by original mountpoint and maker inode, in the
   * maker's child namespace. A replacement mount cannot mint a second grant. */
  mounted(p: Proc, mount: Mount): void {
    const maker = this.#maker, point = this.#tmpPoint;
    if (this.#private || !maker || !point || p.exeAt?.node !== maker.node || !unchangedExecutableSource(maker) ||
        mount.point !== point || p.kernel.vfs.root.entries.get('tmp') !== point ||
        mount.space !== p.ns.mnt || p.ns.mnt === p.kernel.spaces.mnt ||
        !mount.parent || mount.group || mount.master || mount.sb.kind !== 'tmpfs' || mount.sb.owner !== p.cred.ns ||
        mount.root !== mount.sb.root || !(mount.root instanceof Dir) ||
        (mount.flags & (MNT.NOEXEC | MNT.RDONLY | MNT.NODEV | MNT.NOSUID)) !== (MNT.NODEV | MNT.NOSUID)) return;
    this.#private = {mount: new WeakRef(mount), revision: mount.execRevision};
  }

  #privateAt(dir: Dir, mnt?: Mount, space?: object): boolean {
    const grant = this.#private;
    return !!grant && !!mnt && !!space && mnt === grant.mount.deref() && mnt.space === space &&
      mnt.execRevision === grant.revision && !!mnt.parent && !!mnt.point &&
      down(mnt.parent, mnt.point).mnt === mnt && mnt.root instanceof Dir && below(dir, mnt.root);
  }

  created(file: File, dir: Dir, mnt?: Mount, space?: object): void {
    if (file.origin !== undefined) return;
    if (this.#directory && below(dir, this.#directory)) this.#guestCreated.set(file, 'mirror');
    else if (this.#privateAt(dir, mnt, space)) this.#guestCreated.set(file, 'private');
  }

  owns(file: File): boolean { return this.#guestCreated.has(file); }

  checkLocation(file: File, at: Found | undefined, space?: object): void {
    const kind = this.#guestCreated.get(file);
    if (file.origin !== undefined || at?.node !== file || at.parent.entries.get(at.name) !== file ||
        !(kind === 'mirror' ? this.#directory && below(at.parent, this.#directory)
                            : kind === 'private' && at.up === at.mnt && this.#privateAt(at.parent, at.mnt, space))) {
      throw new FsError(E.NOEXEC);
    }
  }

  checkBytes(bytes: Uint8Array): void {
    if (!staticX64(bytes)) throw new FsError(E.NOEXEC);
    // A content-identical copy of an indexed release ELF is still not a new
    // executable. A size miss needs no hash. This is not a general taint tracker.
    const candidates = this.#published.get(bytes.byteLength);
    const indexed = this.#fingerprints?.(bytes.byteLength);
    if (candidates || indexed) {
      const digest = [...this.compiler.sha256(bytes)].map(v => v.toString(16).padStart(2, '0')).join('');
      if (candidates?.has(digest) || indexed?.includes(digest)) throw new FsError(E.NOEXEC);
    }
  }
}

/** This lane is bounded, little-endian x86-64 static ELF. The translator still
 * owns complete ELF validation and refuses corrupt executable bytes. */
function staticX64(bytes: Uint8Array): boolean {
  if (bytes.byteLength < 64 || bytes.byteLength > (64 << 20) ||
      bytes[0] !== 0x7f || bytes[1] !== 0x45 || bytes[2] !== 0x4c || bytes[3] !== 0x46 ||
      bytes[4] !== 2 || bytes[5] !== 1 || bytes[6] !== 1) return false;
  const header = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const type = header.getUint16(16, true), machine = header.getUint16(18, true);
  const offset = header.getBigUint64(32, true), size = header.getUint16(54, true), count = header.getUint16(56, true);
  if ((type !== 2 && type !== 3) || machine !== 62 || size !== 56 || count === 0 ||
      offset < 64n || offset + BigInt(size * count) > BigInt(bytes.byteLength)) return false;
  let loads = 0;
  for (let i = 0, p = Number(offset); i < count; i++, p += size) {
    switch (header.getUint32(p, true)) {
      case 1: loads++; break;
      case 3: return false; // PT_INTERP is not a static image.
    }
  }
  return loads > 0;
}
