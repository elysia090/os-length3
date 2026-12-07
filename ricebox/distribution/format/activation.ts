// The built page pins the entirety of its small launch envelope. This is not
// another archive index or a pin selected by an HTTP response.
import {absolutePath, namespaceExecutable, readPublishedNamespace, type PublishedNamespace, type PageRef} from './namespace.ts';
import type {ExecutableArtifact} from './manifest.ts';

export interface PublishedActivation {version: 2; sha256: string; body: string}
// Omission keeps the existing sealed AOT wire format. The local profile is
// selected by the owner of the pinned envelope, never a failed translation.
export type IndexedExecutionProfile = 'indexed-sods-v1';
export interface Launch {
  root: PublishedNamespace;
  program: string;
  first: ExecutableArtifact | null;
  execProfile?: IndexedExecutionProfile;
  seed: Record<string, string>;
}
export const ACTIVATION_MAX = 512 << 10;
const hex = (x: unknown): x is string => typeof x === 'string' && /^[a-f0-9]{64}$/.test(x);

export function readPublishedActivation(value: unknown): PublishedActivation {
  const v = value as PublishedActivation | undefined;
  if (!v || v.version !== 2 || !hex(v.sha256) || typeof v.body !== 'string' || !v.body.length ||
      v.body.length > ACTIVATION_MAX || 'release' in v) throw new Error('Invalid published activation');
  return v;
}
export function readLaunch(body: string): Launch {
  const v = JSON.parse(body) as Launch;
  if (!v || !absolutePath(v.program) || v.program === '/' ||
      !v.seed || typeof v.seed !== 'object' || Array.isArray(v.seed)) throw new Error('Invalid published launch');
  const root = readPublishedNamespace(v.root);
  if (v.execProfile !== undefined && (v.execProfile !== 'indexed-sods-v1' || v.first !== null ||
      root.release.name !== 'ricebox' || root.release.root.name !== 'ricebox')) {
    throw new Error('Invalid indexed execution profile');
  }
  const first = v.first === null ? null : namespaceExecutable(v.first);
  if (first && first.path !== v.program) throw new Error('Published launch names a different executable');
  for (const [key, value] of Object.entries(v.seed)) if (!hex(key) || typeof value !== 'string') throw new Error('Invalid published bootstrap pages');
  return {root, program: v.program, first, seed: v.seed, ...(v.execProfile && {execProfile: v.execProfile})};
}
export const seedBody = (seed: Launch['seed'], ref: PageRef): string | undefined => Object.hasOwn(seed, ref.sha256) ? seed[ref.sha256] : undefined;
