// The Linux machine a root runs in, as stored assets: the compiler of its processor, the decoder of the root's
// packs, the kernel, its first program and the maker of boxes. A release may carry it in its index; a root
// released without one is served with `machine.json` beside it.
import {blobAsset, type Blob} from './manifest.ts';

export const PARTS = ['compiler', 'decoder', 'kernel', 'init', 'muk'] as const;
export type MachineAssets = Record<(typeof PARTS)[number], Blob>;
/** The same parts as bytes. */
export type MachineBytes = Record<keyof MachineAssets, Uint8Array>;

/** No part expands past this. */
const LARGEST = 64 << 20;

export function readMachine(value: unknown): MachineAssets {
  if (!value || typeof value !== 'object') throw new Error('ricebox: invalid machine descriptor');
  const parts = value as Record<string, unknown>;
  return Object.fromEntries(PARTS.map(name => {
    const part = parts[name], asset = blobAsset(part), {bytes} = part as Blob;
    if (!Number.isSafeInteger(bytes) || bytes <= 0 || bytes > LARGEST) throw new Error(`ricebox: invalid machine ${name}`);
    return [name, {...asset, bytes}];
  })) as MachineAssets;
}
