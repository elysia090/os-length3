// Archive preparation and published admission are different build profiles.
// Only the selected profile supplies a root or a worker constructor.
import type {PublishedActivation} from '../../ricebox/distribution/format/activation.ts';
import type {TreeEntry} from '../../ricebox/distribution/runtime/directory-tree.ts';
import type {createRoot} from '../../ricebox/distribution/runtime/root.ts';
import type {aheadFor} from '../../ricebox/distribution/runtime/pretranslate.ts';

export interface ArchiveRoot {
  kind: 'archive';
  root: ReturnType<typeof createRoot>;
  aheadFor: typeof aheadFor;
}
export interface IndexedRoot {
  kind: 'indexed';
  activation: PublishedActivation;
  worker(): Worker;
  base: string;
  list(path: string): Promise<TreeEntry[]>;
}
export type BrowserRoot = ArchiveRoot | IndexedRoot | {kind: 'system-console'};

// Fixed by the selected build, never by storage, URL parameters or a failed guest.
declare const __WHY_SYSTEM_RELEASE__: string | null;
export const systemRelease = typeof __WHY_SYSTEM_RELEASE__ === 'undefined' ? null : __WHY_SYSTEM_RELEASE__;
