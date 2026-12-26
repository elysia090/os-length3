// The root as a page runs it is ricebox's, all of it (ricebox/distribution/runtime: its layers fetched, kept and mounted,
// and the Worker whose Linux runs it in a box muk makes). What is said here is the product's: where its
// root is served from, the names its page keeps things by, and its words.
import {createRoot} from '../../ricebox/distribution/runtime/root.ts';
import {errorText} from '../api/errors.ts';
import {isNative} from '../api/host.ts';
import {REMOTE_URL} from '../shipto/connection.ts';
import {t} from '../text/i18n.ts';
export {BOX, type About, type Box, type Index, type Webroot, type Stage} from '../../ricebox/distribution/runtime/root.ts';
import type {BrowserRoot} from './browser-root.ts';

export const root = createRoot({
  base: isNative ? `${REMOTE_URL}/webroot/` : '/webroot/',
  usedKey: 'why.webroot.used',
  oldKeys: ['why.l3.used', 'why.l3.start', 'why.webroot.start'], oldCaches: ['l3', 'root3-userland', 'webroot'],
  message: t, missing: () => t('Ricebox root missing (run: npm run webroot)'), errorText,
});
export const {about, keptWebroot} = root;
const archive: BrowserRoot = {kind: 'archive', root};
export const browserRoot = (): BrowserRoot => archive;
