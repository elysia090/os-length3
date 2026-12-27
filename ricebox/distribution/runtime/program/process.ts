// One static program run by Sods alone, with no kernel under it: its system calls answered from the files its caller
// lends it. It has one thread and no paths, processes, sockets or terminal; a call it may not make ends the run.
import type {Syscall, UserStop} from '../../../sods/userspace.d.mts';
import {Description, E, FdTable, O, Refused} from './files.ts';

/** The end of a program's half of memory. */
const USER_END = (1n << 47n) - 4096n;
/** The most one call moves: a longer one is answered short, as a file's may be. */
const MOST = 1 << 20;
/** The program is alone in its process namespace. */
const PID = 1;

const CALL = {read: 0, write: 1, close: 3, pread: 17, pwrite: 18, dup2: 33, getpid: 39, sendfile: 40, exit: 60, prctl: 157,
  archPrctl: 158, gettid: 186, setTidAddress: 218, exitGroup: 231} as const;
const PR_GET_TID_ADDRESS = 40n, ARCH_SET_FS = 0x1002n, ARCH_GET_FS = 0x1003n;

type Call = Pick<Syscall, 'number' | 'args' | 'memory'>;
interface Process { readonly fds: FdTable; clearTid: bigint }

/** An argument Linux takes as an int. */
const int = (word: bigint) => Number(BigInt.asIntN(32, word));

function put(call: Call, at: bigint, word: bigint): void {
  const bytes = new Uint8Array(8);
  new DataView(bytes.buffer).setBigUint64(0, word, true);
  if (call.memory.prefix(at, 8, 'write') !== 8) throw new Refused(E.FAULT);
  call.memory.copyOut(at, bytes);
}

/** How much `count` asks to be moved in this call. */
function amount(count: bigint): number {
  const n = BigInt.asIntN(64, count);
  if (n < 0n) throw new Refused(E.FAULT);
  return Number(n > BigInt(MOST) ? BigInt(MOST) : n);
}
function position(word: bigint): number {
  const at = Number(BigInt.asIntN(64, word));
  if (!Number.isSafeInteger(at) || at < 0) throw new Refused(E.INVAL);
  return at;
}

/** Written at `at`, or where `d` is, which then moves on. What appends goes to the end wherever it is asked to. */
function write(d: Description, bytes: Uint8Array, at?: number): number {
  const to = d.flags & O.APPEND ? d.file.size : at ?? d.offset;
  d.file.write(to, bytes);
  if (at === undefined) d.offset = to + bytes.length;
  return bytes.length;
}

function transfer({fds}: Process, {memory, args: [fd, address, count, offset]}: Call, writing: boolean, positioned: boolean): number {
  const d = fds.get(int(fd));
  if (!d || !(writing ? d.writable : d.readable)) throw new Refused(E.BADF);
  const asked = amount(count);
  if (!asked) return 0;
  const length = memory.prefix(address, asked, writing ? 'read' : 'write');
  if (!length) throw new Refused(E.FAULT);
  const at = positioned ? position(offset) : undefined;
  if (writing) return write(d, memory.copyIn(address, length), at);
  const bytes = d.file.read(at ?? d.offset, length);
  memory.copyOut(address, bytes);
  if (at === undefined) d.offset += bytes.length;
  return bytes.length;
}

function sendfile({fds}: Process, call: Call): number {
  const [output, input, pointer, count] = call.args, {memory} = call;
  const from = fds.get(int(input)), to = fds.get(int(output));
  if (!from?.readable || !to?.writable) throw new Refused(E.BADF);
  if (to.flags & O.APPEND) throw new Refused(E.INVAL);
  let at = from.offset;
  if (pointer) {
    if (memory.prefix(pointer, 8, 'read') !== 8 || memory.prefix(pointer, 8, 'write') !== 8) throw new Refused(E.FAULT);
    const word = memory.copyIn(pointer, 8);
    at = position(new DataView(word.buffer, word.byteOffset, 8).getBigInt64(0, true));
  }
  // A copy: both may be the same file.
  const bytes = from.file.read(at, amount(count)).slice();
  if (bytes.length) write(to, bytes);
  if (pointer) put(call, pointer, BigInt(at + bytes.length)); else from.offset = at + bytes.length;
  return bytes.length;
}

function answer(process: Process, call: Call): number {
  const [first, second] = call.args, number = int(call.number);
  switch (number) {
    case CALL.read: case CALL.pread: return transfer(process, call, false, number === CALL.pread);
    case CALL.write: case CALL.pwrite: return transfer(process, call, true, number === CALL.pwrite);
    case CALL.sendfile: return sendfile(process, call);
    case CALL.close:
      if (!process.fds.close(int(first))) throw new Refused(E.BADF);
      return 0;
    case CALL.dup2: process.fds.duplicate(int(first), int(second)); return int(second);
    case CALL.setTidAddress: process.clearTid = first; return PID;
    case CALL.getpid: case CALL.gettid: return PID;
    case CALL.prctl:
      if (first === PR_GET_TID_ADDRESS) { put(call, second, process.clearTid); return 0; }
  }
  throw new RangeError(`a program run without a kernel made system call ${number}`);
}

/** The program `start` begins, run to its end on descriptors of its own of what `lent` has open. Its exit status. */
export async function runProgram(start: () => Promise<UserStop>, lent: FdTable): Promise<number> {
  const process: Process = {fds: lent.inherited(), clearTid: 0n};
  let stop = await start();
  while (stop.kind !== 'exit') {
    if (stop.kind === 'need-code') { stop = await stop.resume(); continue; }
    const call = stop, number = int(call.number);
    if (number === CALL.exit || number === CALL.exitGroup) { stop = call.exit(Number(call.args[0] & 255n)); continue; }
    let result = 0, fsBase: bigint | undefined;
    try {
      if (number !== CALL.archPrctl) result = answer(process, call);
      else if (call.args[0] === ARCH_GET_FS) put(call, call.args[1], call.fsBase);
      else if (call.args[0] !== ARCH_SET_FS) throw new Refused(E.INVAL);
      else if (call.args[1] < 0n || call.args[1] >= USER_END) throw new Refused(1 /* EPERM */);
      else fsBase = call.args[1];
    } catch (error) {
      // Only what Linux would refuse is the program's to see; a fault of this host's ends the run.
      if (!(error instanceof Refused)) throw error;
      result = -error.errno;
    }
    stop = call.resume(BigInt(result), {fsBase});
  }
  return stop.status;
}
