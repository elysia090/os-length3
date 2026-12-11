export interface ProtectedSupervisorOptions {
  readonly frames: number;
  readonly physicalBits: number;
  readonly ram: Uint8Array;
  readonly entry: bigint;
  readonly bootArgument?: number;
  readonly timer: {
    readonly now: bigint;
    readonly first: bigint;
    readonly period: bigint;
  };
}

export interface BoundaryState {
  readonly ip: bigint;
  readonly now: bigint;
  readonly phase: 'idle' | 'scheduled' | 'pending' | 'notification';
  readonly next: bigint | null;
}

export interface BoundaryResult extends BoundaryState {
  readonly status: 'budget' | 'notification' | 'precise-fence' | 'clock-limit'
    | 'machine-stop' | 'awaiting-supervisor' | 'notification-limit';
  readonly units: number;
  readonly retired: number;
  readonly vector: number;
  readonly error: number;
}

export interface ProtectedSupervisor {
  run(maxUnits?: number): BoundaryResult;
  poll(): BoundaryResult;
  snapshot(): BoundaryState;
  takeNotification(): bigint | null;
  cancelTimer(): boolean;
  readGpr(index: number): bigint;
  readFlags(): bigint;
  physical8(address: bigint): number;
}

export function openProtectedSupervisor(
  compiler: WebAssembly.Module | ArrayBuffer | ArrayBufferView,
): Promise<(options: ProtectedSupervisorOptions) => ProtectedSupervisor>;
