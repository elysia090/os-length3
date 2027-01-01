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
/** Nor a machine's memory. */
const LARGEST_STATE = 256 << 20;

export function readMachine(value: unknown): MachineAssets {
  if (!value || typeof value !== 'object') throw new Error('ricebox: invalid machine descriptor');
  const parts = value as Record<string, unknown>;
  return Object.fromEntries(PARTS.map(name => [name, readPart(name, parts[name], LARGEST)])) as MachineAssets;
}
function readPart(name: string, part: unknown, most: number): Blob {
  const asset = blobAsset(part), {bytes} = part as Blob;
  if (!Number.isSafeInteger(bytes) || bytes <= 0 || bytes > most) throw new Error(`ricebox: invalid machine ${name}`);
  return {...asset, bytes};
}

/** A machine that has started and run a shell once, as `warm.json` beside a root describes it
 * (../deployment/warm.ts): a page goes on from it and needs neither the kernel nor the first program. */
export interface WarmAssets {
  /** The digests of the parts it was made with. It continues in no other machine. */
  of: string[];
  state: Blob;
  code: Blob;
  /** What it has open of its root. */
  handles: [id: number, path: string][];
}
export const WARM = 'warm.json';
/** The parts a saved machine was made with. */
export const warmOf = (machine: MachineAssets) => (['compiler', 'kernel', 'init'] as const).map(name => machine[name].sha256);

export function readWarm(value: unknown, machine: MachineAssets): WarmAssets {
  if (!value || typeof value !== 'object') throw new Error('ricebox: invalid saved machine');
  const {of, state, code, handles} = value as Record<string, unknown>;
  if (JSON.stringify(of) !== JSON.stringify(warmOf(machine))) throw new Error('ricebox: the saved machine is of another one');
  if (!Array.isArray(handles) || !handles.every(h => Array.isArray(h) && h.length === 2 && Number.isSafeInteger(h[0]) && typeof h[1] === 'string'))
    throw new Error('ricebox: invalid saved machine');
  return {of: of as string[], state: readPart('state', state, LARGEST_STATE), code: readPart('code', code, LARGEST), handles: handles as WarmAssets['handles']};
}
