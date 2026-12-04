export type SerialSource = (accepted: boolean) => number | null | undefined | void;
export interface SerialLease {
  read: SerialSource;
  write(bytes: Uint8Array): void;
}
export interface PhysicalVolume {
  readonly bytes: number;
  read(offset: number, bytes: number): Uint8Array | Promise<Uint8Array>;
  write(offset: number, bytes: Uint8Array): void | Promise<void>;
  flush(): void | Promise<void>;
  close(): void | Promise<void>;
}
export interface BlockLease {
  identity: [bigint, bigint, bigint, bigint];
  generation: bigint;
  volume: PhysicalVolume;
}
export interface KernelMachineOptions {
  signal?: AbortSignal;
  disk?: () => BlockLease | Promise<BlockLease>;
  controlPort?: SerialLease;
  onConsole?: (bytes: Uint8Array) => void;
  readConsoleByte?: SerialSource;
  beforeConsoleByte?: () => void | Promise<void>;
  onBootAssets?: () => void;
  shouldClose?: () => boolean;
}
export function runLinux(url: string | URL, sha256: string, options?: KernelMachineOptions): Promise<{
  retired: number;
  nextGate: unknown;
}>;
