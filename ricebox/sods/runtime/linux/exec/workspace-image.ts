// Authority for fresh, named executables produced in a guest workspace.
// The release inventory and the guest workspace never share a source grant.
import {Dir, E, File, FsError, type Found, type Vfs} from '../fs.ts';
import type {Translate} from '../../translation/translator.ts';

export interface WorkspaceExec {
  readonly directory: string;
  readonly compiler: Pick<Translate, 'whole' | 'notProgram' | 'sha256'>;
  readonly publishedSources: Iterable<{readonly sha256: string; readonly size: number}>;
}

/** Only named regular files created inside the original workspace directory. */
export class WorkspaceImages {
  readonly #directory: Dir;
  readonly #guestCreated = new WeakSet<File>();
  readonly #published = new Map<number, Set<string>>();
  readonly compiler: WorkspaceExec['compiler'];

  constructor(vfs: Vfs, {directory, compiler, publishedSources}: WorkspaceExec) {
    if (!directory.startsWith('/') || directory.slice(1).split('/').some(p => !p || p === '.' || p === '..')) {
      throw new TypeError('Workspace execution requires a canonical named directory');
    }
    const {node} = vfs.resolve(directory, '/', false);
    if (!(node instanceof Dir)) throw new TypeError('Workspace execution requires an existing directory');
    this.#directory = node;
    this.compiler = compiler;
    for (const {sha256, size} of publishedSources) {
      const matches = this.#published.get(size) ?? new Set<string>();
      matches.add(sha256);
      this.#published.set(size, matches);
    }
  }

  #inWorkspace(dir: Dir): boolean {
    let at: Dir | undefined = dir;
    for (let steps = 0; at && steps < 4096; steps++, at = at.parent) {
      if (at.lies === false) return false;
      if (at === this.#directory) return true;
    }
    return false;
  }

  created(file: File, dir: Dir): void {
    if (file.origin === undefined && this.#inWorkspace(dir)) this.#guestCreated.add(file);
  }

  owns(file: File): boolean { return this.#guestCreated.has(file); }

  checkLocation(file: File, at: Found | undefined): void {
    if (file.origin !== undefined || at?.node !== file || at.parent.entries.get(at.name) !== file || !this.#inWorkspace(at.parent)) {
      throw new FsError(E.NOEXEC);
    }
  }

  checkBytes(bytes: Uint8Array): void {
    if (!staticX64(bytes)) throw new FsError(E.NOEXEC);
    // A content-identical copy of an indexed release ELF is still not a new
    // executable. A size miss needs no hash. This is not a general taint tracker.
    const candidates = this.#published.get(bytes.byteLength);
    if (candidates) {
      const digest = [...this.compiler.sha256(bytes)].map(v => v.toString(16).padStart(2, '0')).join('');
      if (candidates.has(digest)) throw new FsError(E.NOEXEC);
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
