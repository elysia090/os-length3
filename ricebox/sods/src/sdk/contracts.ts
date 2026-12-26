/** Values admitted by the actual SDK boundaries. Rust owns guest state. */
export type Bytes = Uint8Array<ArrayBuffer>;
export type CompilerInput = Uint8Array | WebAssembly.Module;
export type OutputSink = (fd: number, bytes: Bytes) => number;
export interface ProcessInput {
  argv?: (string | Uint8Array)[];
  env?: (string | Uint8Array)[];
  randomBytes?: Uint8Array;
}
export interface CapturedInputs {
  argv: NonNullable<ProcessInput['argv']>;
  env: NonNullable<ProcessInput['env']>;
  randomBytes: Uint8Array;
}
export interface InputFile {
  path: string;
  bytes?: Uint8Array;
  size?: number;
  mode?: number;
  uid?: number;
  gid?: number;
  /** Every child of this directory is declared. */
  complete?: boolean;
  /** Another name of the program itself, which `exec` can start again. */
  program?: boolean;
}
export interface SourceOptions {
  profile?: string;
  files?: InputFile[];
  loadBias?: bigint;
}
export interface RunOptions extends ProcessInput, SourceOptions {
  realtimeMilliseconds?: () => number;
}
