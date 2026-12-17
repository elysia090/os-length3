export interface OutputEndpoint {
  readonly port: MessagePort;
  readonly realm: readonly [bigint, bigint];
}
export interface OutputInbox {
  connect(): OutputEndpoint;
  read(): Uint8Array;
  records(): readonly { readonly sequence: bigint; readonly count: number }[];
  close(): void;
}
export function createOutputInbox(options?: {
  maxAccepted?: number; maxRecords?: number; maxLedgerBytes?: number;
}): OutputInbox;

// The runtime verifies the Image came from `open`, and uses the feature-built
// resident. A structurally similar object is not a substitute for that Image.
interface OwnedImage {
  module(): Promise<WebAssembly.Module>;
}
/** The handle only has meaning to its original live sender. */
export type OutputHandle = object;
interface Position {
  readonly pc: bigint;
  readonly rax: bigint;
  readonly retired: bigint;
  readonly units: bigint;
}
export interface OutputStatus extends Position {
  readonly phase: 'idle' | 'prepared' | 'unknown' | 'confirmed';
  readonly reservation: bigint;
  readonly sequence: bigint;
  readonly issued: bigint;
  readonly handle?: OutputHandle;
}
export type OutputStop =
  | { readonly kind: 'budget' }
  | { readonly kind: 'exit'; readonly status: number }
  | { readonly kind: 'need-code'; resume(): Promise<void> }
  | ({ readonly kind: 'write'; readonly handle: OutputHandle } & OutputStatus);
export type OutputReply =
  | { readonly kind: 'committed' | 'already-committed'; acknowledge(): boolean }
  | { readonly kind: 'not-recorded' | 'full' | 'refused' };
export interface AcknowledgedSession {
  status(): OutputStatus;
  step(budget?: number): OutputStop;
  abort(handle: OutputHandle): boolean;
  issue(handle: OutputHandle): null | { submit(): Promise<OutputReply>; query(): Promise<OutputReply> };
  publish(handle: OutputHandle): boolean;
  close(): void;
}
export function startAcknowledgedOutput(image: OwnedImage, endpoint: OutputEndpoint, options?: {
  argv?: Array<string | Uint8Array>; env?: Array<string | Uint8Array>;
  randomBytes?: Uint8Array; realtimeMilliseconds?: () => number;
}): Promise<AcknowledgedSession>;
