// Checked copies through ordinary open files. The kernel owns the table,
// open-description offsets and VFS; the caller supplies checked user memory.
import type {Description, FdTable} from './fd.ts';
import {E, File, FILE_MOST, FsError, Memfd} from './fs.ts';
import {madeOf} from './made.ts';
import {ReadLifetimeError} from './read-lifetime.ts';

const fail = (errno: number): never => { throw new FsError(errno); };
export const MAPPED_COPY_LIMIT = 1 << 20;

export function copyCount(count: bigint): number {
  const n = BigInt.asIntN(64, count);
  if (n < 0n) fail(E.FAULT);
  return Number(n > BigInt(MAPPED_COPY_LIMIT) ? BigInt(MAPPED_COPY_LIMIT) : n);
}

export function regularFile(d: Description): File {
  const file = d.kind === 'file' && d.node instanceof File && d.node.isFile ? d.node : fail(E.OPNOTSUPP);
  if ((file.maps?.size && !(file instanceof Memfd)) || madeOf(file)) fail(E.OPNOTSUPP);
  return file;
}

function fileOffset(offset: bigint | null, fallback: number): number {
  const at = offset === null ? fallback : Number(BigInt.asIntN(64, offset));
  return Number.isSafeInteger(at) && at >= 0 ? at : fail(E.INVAL);
}

// An embedding may reenter during a lazy load. Even an ABA change to the
// offset invalidates the copy. Do not advance shared offsets or publish stale bytes.
export function regularTransfer(owner: {readonly fds: FdTable}, fd: number, d: Description, file: File, checkMemory: () => void) {
  const revision = d.offsetRevision, {flags, mnt} = d, table = owner.fds;
  function check(): void {
    checkMemory();
    if (owner.fds !== table || table.get(fd) !== d || d.closed || d.node !== file || d.offsetRevision !== revision ||
        d.flags !== flags || d.mnt !== mnt || (file.maps?.size && !(file instanceof Memfd))) throw new ReadLifetimeError();
  }
  return {
    check,
    read(length: number, offset: bigint | null, publish: (bytes: Uint8Array) => void): number {
      const source = fileOffset(offset, d.offset), bytes = new Uint8Array(length);
      const got = file.readInto(source, bytes, 0, length, check);
      check();
      publish(bytes.subarray(0, got));
      if (offset === null) d.offset = source + got;
      return got;
    },
    write(bytes: Uint8Array, offset: bigint | null, peer?: () => void): number {
      try { file.materialize(); } finally { check(); peer?.(); }
      const requested = fileOffset(offset, d.offset);
      // Linux honors O_APPEND for pwrite too but does not move the OFD
      // offset for a positional write. A negative position still fails.
      const dest = flags & 0x400 /* O_APPEND */ ? file.size : requested;
      if (dest + bytes.length > FILE_MOST) fail(E.FBIG);
      const n = file.write(dest, bytes);
      check(); peer?.();
      if (offset === null) d.offset = dest + n;
      return n;
    },
  };
}


// Regular-file sendfile transfer: no guest staging buffer, no offset movement
// until the sink has accepted bytes. Own the source bytes across a lazy sink.
export function sendFileBytes(file: File, at: number, count: number, ready: () => void,
    write: (bytes: Uint8Array) => number, advance: (next: number) => void): number {
  if (!Number.isSafeInteger(at) || at < 0) fail(E.INVAL);
  let bytes: Uint8Array;
  try { bytes = file.snapshotRange(at, at + Math.min(count, MAPPED_COPY_LIMIT)); }
  finally { ready(); }
  if (!bytes.length) return 0;
  const n = write(bytes);
  advance(at + n);
  return n;
}

// The ordinary descriptor commands operate on one actual open description;
// shared flags stay on it while FD_CLOEXEC belongs to this table slot.
export function fileControl(table: FdTable, fd: number, description: Description, c: number, arg: number): number | undefined {
  const APPEND=0x400, NONBLOCK=0x800;
    if (c === 0 || c === 1030) { // F_DUPFD, F_DUPFD_CLOEXEC
      // From past the descriptor limit: EINVAL; none free below it: EMFILE.
      if (arg < 0 || arg >= table.limit) fail(E.INVAL);
      const target = table.lowest(arg);
      if (target < 0) fail(E.MFILE);
      return table.install(description, {fd: target, cloexec: c === 1030});
    }
    if (c === 1) return table.cloexec(fd) ? 1 : 0;
    if (c === 2) { table.setCloexec(fd, (arg & 1) === 1); return 0; }
    if (c === 3) return description.flags;
    if (c === 4) { description.flags = (description.flags & ~(APPEND | NONBLOCK)) | (arg & (APPEND | NONBLOCK)); return 0; }
  return undefined;
}
