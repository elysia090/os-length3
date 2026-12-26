export interface ProcessInput {
  argv?: (string | Uint8Array)[];
  env?: (string | Uint8Array)[];
  randomBytes?: Uint8Array;
}
export interface UserImage {
  readonly profile: 'userspace';
  readonly bytes: Uint8Array;
  readonly work: Readonly<{requests:number; units:number; decoded:number; emitted:number; compiled:number; links:number}>;
  module(): Promise<WebAssembly.Module>;
}
export type UserTranslator = (elf: Uint8Array, options?: {loadBias?:bigint}) => UserImage;
export function openUserspace(compiler: Uint8Array | WebAssembly.Module): Promise<UserTranslator>;
export interface UserMemory {
  check(): void;
  prefix(address: bigint, size: number, access: 'read' | 'write'): number;
  copyIn(address: bigint, size: number): Uint8Array;
  copyOut(address: bigint, bytes: Uint8Array): void;
}
export interface Syscall {
  readonly kind: 'syscall';
  readonly number: bigint;
  readonly args: readonly bigint[];
  readonly nextPC: bigint;
  readonly fsBase: bigint;
  readonly memory: UserMemory;
  resume(result: bigint, change?: {fsBase?:bigint}): UserStop;
  exit(code: number): Exit;
}
interface Exit {readonly kind: 'exit';readonly status: number}
export type UserStop = Exit | {readonly kind:'need-code';readonly pc:bigint;resume():Promise<UserStop>} | Syscall;
export function startUserspace(image:UserImage, options?:ProcessInput):Promise<UserStop>;

export {openMapped, type MappedCpu, type MappedEngine, type MappedCacheStats, type MappedContext, type MappedSpace, type MappedStop, type MappedSyscall, type MappedCodeRequest, type MappedCodeReady} from "./src/mapped.mjs";
