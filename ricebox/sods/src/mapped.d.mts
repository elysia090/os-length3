import type {UserMemory} from '../userspace.mjs';
/** One identity denotes immutable RX bytes at the same guest addresses.
 * Replace it when those bytes or their mapping change; unrelated mappings may advance the space generation. */
export interface TextGrant {
  /** Optional realm-local reuse hint, not a source capability or an executable
   * identity. A different binding is revalidated against the compiler input. */
  readonly reuseHint?:object;
  /** Return a nonempty contiguous prefix starting at pc, of at most max
   * bytes. A short successful read does not by itself certify end of text. */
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
  /** Consume a terminated task's stop without manufacturing a normal exit.
   * Cleanup is a no-op after confirmed CPU retirement; a stale stop cannot
   * discard a live successor. */
  discard():void;
  resume(result: bigint, change?: {fsBase?: bigint}): MappedStop;
  exit(code: number): {readonly kind:'exit'; readonly status:number};
}
/** Native compilation completed without linking or executing guest code. */
export interface MappedCodeReady {
  readonly kind: 'code-ready';
  readonly pc: bigint;
  readonly units: bigint;
  discard(): void;
  /** Link this exact reply and give the CPU a new positive u32 grant.
   * An embedding check is repeated at binding and before guest execution. */
  run(grant: number, checkOwner?: () => void): MappedStop;
}
export interface MappedCodeRequest {
  readonly kind: 'need-code';
  readonly pc: bigint;
  /** Paid CPU units at the parked request, including partial REP work. */
  readonly units: bigint;
  discard(): void;
  prepare(): Promise<MappedCodeReady>;
  /** Direct callers can compile and grant the configured budget in one call. */
  resume(): Promise<MappedStop>;
}
export type MappedStop = MappedSyscall | {readonly kind:'exit'; readonly status:number} | MappedCodeRequest |
  {readonly kind:'timeslice'; readonly pc:bigint; context():MappedContext; enter(state:MappedContext):MappedStop; discard():void; resume(): MappedStop};
export type MappedCpu = (space:MappedSpace, initial:{entry:bigint; stack:bigint; budget?:number}) => MappedStop;
export interface MappedCacheStats {readonly compilations:number;readonly reflections:number;readonly instances:number;readonly links:number;readonly generations:number;readonly retained:number;readonly retired:number;readonly reuses:number;readonly rechecks:number;readonly conflicts:number;readonly evictions:number;readonly entries:number;readonly bytes:number;readonly proofBytes:number;readonly peakBytes:number;readonly limit:number}
export type MappedEngine = MappedCpu & {readonly cacheStats:()=>MappedCacheStats};
export function openMapped(translator: Uint8Array | WebAssembly.Module, options?: {readTsc?: () => bigint; cacheBytes?:number}): Promise<MappedEngine>;
