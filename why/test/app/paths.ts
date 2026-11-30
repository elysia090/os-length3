import {devices} from '@playwright/test';
import {fileURLToPath} from 'node:url';
import {join} from 'node:path';
import {existsSync, readFileSync} from 'node:fs';
import {readReleaseIndex, type Index} from '../../../ricebox/distribution/format/manifest.ts';

/** The repository's root, where the app, the Remote and their package are. */
export const OS = fileURLToPath(new URL('../../..', import.meta.url));
/** The selftest's own build of the app (for a Remote on its own origin). */
export const OUT = join(OS, 'why', 'test', 'app', '.dist');
/** What the Remote and the preview printed, for a failure to be read by. */
export const LOGS = join(OS, 'why', 'test', 'app', '.logs');

/** The web root staged beside the app's static files, before bundling. */
const WEBROOT = fileURLToPath(new URL('../../app/public/webroot/', import.meta.url));
export const WEBROOT_MANIFEST = join(WEBROOT, 'webroot.json');

/** The real root staged for this build, when present. */
export function stagedRootIndex(): Index | null {
  if (!existsSync(WEBROOT_MANIFEST)) return null;
  const about = JSON.parse(readFileSync(WEBROOT_MANIFEST, 'utf8'));
  return readReleaseIndex(readFileSync(join(WEBROOT, about.index.path)), about);
}

/**
 * The root's own command in the web root this build carries: why, or l3 in a root released before it was named so
 * (0.6.4, which main pins until the next release).
 */
export function rootCommand(): string {
  try {
    const files = stagedRootIndex()?.files;
    return !files || files.some((f) => f.path === '/usr/bin/why') ? 'why' : 'l3';
  } catch { return 'why'; }
}

/**
 * How every person's browser is: a desktop Chrome window, in English, on UTC, asking for less motion, as some people's
 * do: each thing is where it ends at once, so a step waits on what the OS does, not on a move settling (a third of a
 * run went to that). The moves themselves are motion.spec.ts's, which asks for them.
 */
export const BROWSER = {...devices['Desktop Chrome'], viewport: {width: 1400, height: 900}, locale: 'en-US', timezoneId: 'UTC',
  reducedMotion: 'reduce' as const};
