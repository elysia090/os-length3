export type ObjectName = 'kernel' | 'initramfs' | 'vm' | 'compiler' | 'system';
export interface LinuxObject {
  file: string;
  bytes: number;
  sha256: string;
  chunkBytes: 65536;
  chunks: string[];
}
export interface LinuxRelease {
  format: 'linux-release-v1';
  cpu: 'x86-64-v2';
  ramBytes: number;
  command: string;
  objects: Record<Exclude<ObjectName, 'system'>, LinuxObject> & {system: LinuxObject | null};
}
export function decodeManifest(bytes: Uint8Array): LinuxRelease;
export const releaseChunkBytes: 65536;
export const releaseObjects: readonly ObjectName[];
export function isReleasePin(value: unknown): value is string;
