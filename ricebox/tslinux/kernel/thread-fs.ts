// ARCH_SET_FS returns the candidate to the syscall owner. Only that owner's
// successful return publishes it to the stopped CPU. SET is not a dereference.
import {E, FsError} from './fs.ts';

export function threadFs(op: bigint, address: bigint, limit: bigint, current: () => bigint,
    write: (address: bigint, bytes: Uint8Array) => void): bigint | undefined {
  if (op === 0x1002n) {
    if (address < 0n || address >= limit) throw new FsError(E.PERM);
    return address;
  }
  if (op === 0x1003n) {
    if (address < 0n || address + 8n > limit) throw new FsError(E.FAULT);
    const word = new Uint8Array(8);
    new DataView(word.buffer).setBigUint64(0, current(), true);
    write(address, word);
    return undefined;
  }
  throw new FsError(E.INVAL);
}
