// What a build runs in a browser: the distribution's root, or the whole Linux of the system console.
import type {createRoot} from '../../ricebox/distribution/runtime/root.ts';

export type ArchiveRoot = {kind: 'archive'; root: ReturnType<typeof createRoot>};
export type BrowserRoot = ArchiveRoot | {kind: 'system-console'};

// Fixed by the selected build, never by storage, URL parameters or a failed guest.
declare const __WHY_SYSTEM_RELEASE__: string | null;
export const systemRelease = typeof __WHY_SYSTEM_RELEASE__ === 'undefined' ? null : __WHY_SYSTEM_RELEASE__;
