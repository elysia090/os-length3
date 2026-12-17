// Explicit single-task static ELF operation with already-open regular files.
// Not a fallback for the ordinary kernel scheduler or a Linux-machine boot.
import type {Syscall, UserStop} from '../sods/userspace.d.mts';
import type {FdTable} from './kernel/fd.ts';
import {HOST} from './kernel/cred.ts';
import {PidNs, number} from './kernel/space.ts';
import {threadFs} from './kernel/thread-fs.ts';
import {E, FsError} from './kernel/fs.ts';
import {copyCount, regularFile, regularTransfer, sendFileBytes} from './kernel/regular-io.ts';

const USER_END = (1n << 47n) - 4096n;
export interface FileOwner { readonly fds: FdTable; readonly tid: number; clearTid: bigint }
type FileCall = Pick<Syscall, "number" | "args" | "memory">;
function copyOut(call: FileCall, va: bigint, bytes: Uint8Array): void {
  if (call.memory.prefix(va, bytes.length, 'write') !== bytes.length) throw new FsError(E.FAULT);
  call.memory.copyOut(va, bytes);
}
function sendfile(owner: FileOwner, call: FileCall): bigint {
  const [output, input, pointer, count] = call.args;
  const out = Number(BigInt.asIntN(32, output)), from = Number(BigInt.asIntN(32, input));
  const src = owner.fds.get(from), dst = owner.fds.get(out);
  if (!src || !dst || ((src.flags | dst.flags) & 0x200000) || (src.flags & 3) !== 0 && (src.flags & 3) !== 2 ||
      (dst.flags & 3) === 0 || (dst.flags & 3) === 3) throw new FsError(E.BADF);
  if (dst.flags & 0x400) throw new FsError(E.INVAL); // sendfile does not append
  const srcFile = regularFile(src), dstFile = regularFile(dst);
  let at = src.offset;
  if (pointer) {
    if (call.memory.prefix(pointer, 8, 'read') !== 8 || call.memory.prefix(pointer, 8, 'write') !== 8) throw new FsError(E.FAULT);
    const b = call.memory.copyIn(pointer, 8);
    at = Number(new DataView(b.buffer, b.byteOffset, 8).getBigInt64(0, true));
  }
  const read = regularTransfer(owner, from, src, srcFile, call.memory.check);
  const write = regularTransfer(owner, out, dst, dstFile, call.memory.check);
  return BigInt(sendFileBytes(srcFile, at, copyCount(count),
    () => { read.check(); write.check(); },
    bytes => write.write(bytes, null, read.check),
    next => {
      if (!pointer) { src.offset = next; return; }
      const bytes = new Uint8Array(8); new DataView(bytes.buffer).setBigInt64(0, BigInt(next), true);
      copyOut(call, pointer, bytes);
    }));
}
export function fileSyscall(owner: FileOwner, call: FileCall): bigint {
  // The x86 Linux ABI takes the low 32 bits for syscall numbers and file descriptors.
  const nr = Number(BigInt.asIntN(32, call.number)), [fdWord, address, count, offset] = call.args;
  const fd = Number(BigInt.asIntN(32, fdWord));
  if (nr === 40) return sendfile(owner, call);
  if (nr === 39 || nr === 186) return BigInt(owner.tid); // sole initial thread is the process leader
  if (nr === 218) { owner.clearTid = fdWord; return BigInt(owner.tid); }
  if (nr === 157 && fdWord === 40n) { // PR_GET_TID_ADDRESS: copy the actual registered guest word
    const bytes = new Uint8Array(8);
    new DataView(bytes.buffer).setBigUint64(0, owner.clearTid, true);
    copyOut(call, address, bytes); return 0n;
  }
  if (nr === 33) {
    const to=owner.fds.duplicateTo(fd,Number(BigInt.asIntN(32,address)));
    return to<0?-BigInt(E.BADF):BigInt(to);
  }
  if (nr === 3) return owner.fds.close(fd) ? 0n : -BigInt(E.BADF);
  if (nr !== 0 && nr !== 1 && nr !== 17 && nr !== 18)
    throw new RangeError('unsupported regular-file process syscall: ' + nr);
  const writing = nr === 1 || nr === 18, d = owner.fds.get(fd);
  if (!d || (d.flags & 0x200000 /* O_PATH */) || (d.flags & 3) === 3 ||
      (writing ? (d.flags & 3) === 0 : (d.flags & 3) === 1)) return -BigInt(E.BADF);
  const file = regularFile(d), asked = copyCount(count);
  if (!asked) return 0n;
  const user = call.memory, length = user.prefix(address, asked, writing ? 'read' : 'write');
  if (!length) return -BigInt(E.FAULT);
  const transfer = regularTransfer(owner, fd, d, file, user.check), position = nr >= 17 ? offset : null;
  return BigInt(writing ? transfer.write(user.copyIn(address, length), position)
    : transfer.read(length, position, bytes => user.copyOut(address, bytes)));
}

/** The caller owns the image and its launcher as a pair. The file owner
 * supplies the OS services after its child descriptor table is ready. */
export async function runFileProcess(start: () => Promise<UserStop>, inherited: FdTable): Promise<number> {
  const space = new PidNs(null, HOST);
  const owner: FileOwner = {tid: number(space)[0], clearTid: 0n, fds: inherited.fork()}; // child slots, shared open file descriptions/offsets, as on Linux
  try {
    owner.fds.exec(); // close-on-exec belongs to the child only
    let state = await start();
    while (state.kind !== 'exit') {
      if (state.kind === 'need-code') { state = await state.resume(); continue; }
      const nr = Number(BigInt.asIntN(32, state.number));
      if (nr === 60 || nr === 231) { state = state.exit(Number(state.args[0] & 255n)); continue; }
      let result: bigint, fsBase: bigint | undefined;
      const call = state;
      try {
        if (nr === 158) {
          fsBase = threadFs(call.args[0], call.args[1], USER_END, () => call.fsBase, (at, bytes) => copyOut(call, at, bytes));
          result = 0n;
        } else result = fileSyscall(owner, call);
      }
      catch (e) { if (!(e instanceof FsError)) throw e; result = -BigInt(e.errno); }
      state = call.resume(result, {fsBase}); // an instruction/link failure is never converted into a guest errno
    }
    return state.status;
  } finally { owner.fds.letGo(); }
}
