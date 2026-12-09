import type {UserMemory} from '../userspace.mjs';
/** One identity denotes immutable RX bytes at the same guest addresses.
 * Replace it when those bytes or their mapping change; unrelated mappings may advance the space generation. */
export interface TextGrant {
  window(generation: object, pc: bigint, max: number): Uint8Array;
}
export interface MappedSpace {
  readonly memory: WebAssembly.Memory; readonly generation: object;
  find(pc: bigint, generation: object): TextGrant | null | undefined;
  permits(address: bigint, length: bigint, access: 'read' | 'write'): boolean;
  beginRead(address: bigint, length: bigint): boolean;
  beginWrite(address: bigint, length: bigint): boolean;
}
/** x86-64 register values at an OS boundary. XMM words are low/high pairs.
 * No array aliases the executing CPU or transfers authority to executable bytes. */
export interface MappedContext {
  readonly pc:bigint; readonly gpr:readonly bigint[]; readonly rflags:bigint;
  readonly fsBase:bigint; readonly mxcsr:number; readonly xmm:readonly bigint[];
}
export interface MappedSyscall {
  readonly kind: 'syscall'; readonly number: bigint; readonly args: readonly bigint[];
  readonly stackPointer:bigint; readonly nextPC: bigint; readonly fsBase: bigint; readonly memory: UserMemory;
  /** The resumed architectural state, including the supplied syscall result in RAX. */
  context(result:bigint):MappedContext;
  /** Consume the stop and enter this user context through its current RX grant. */
  enter(state:MappedContext):MappedStop;
  /** Consume a terminated task's stop without manufacturing a normal exit. */
  discard():void;
  resume(result: bigint, change?: {fsBase?: bigint}): MappedStop;
  exit(code: number): {readonly kind:'exit'; readonly status:number};
}
export type MappedStop = MappedSyscall | {readonly kind:'exit'; readonly status:number} |
  {readonly kind:'need-code'; readonly pc:bigint; discard():void; resume(): Promise<MappedStop>} |
  {readonly kind:'timeslice'; readonly pc:bigint; context():MappedContext; enter(state:MappedContext):MappedStop; discard():void; resume(): MappedStop};
export type MappedCpu = (space:MappedSpace, initial:{entry:bigint; stack:bigint; budget?:number}) => MappedStop;
export function openMapped(translator: Uint8Array | WebAssembly.Module, options?: {readTsc?: () => bigint}): Promise<MappedCpu>;
