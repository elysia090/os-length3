// The explicit Runtime console build intentionally has no Forge root. No
// indexed/archive loader is reachable through this file or shipped fallback.
import type {BrowserRoot} from './browser-root.ts';

const system: BrowserRoot = {kind: 'system-console'};
export const browserRoot = (): BrowserRoot => system;
export const about = async () => null;
