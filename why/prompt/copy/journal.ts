import {unbase64} from '../../api/repo-view.ts';
import {base64, forgetPromptWrites} from '../../repo/repos.ts';
import {t} from '../../text/i18n.ts';

/** A batch as it is written: the folders made, the files put, the paths removed. */
export interface Batch { dirs: string[]; files: {path: string; bytes: Uint8Array}[]; removed: string[] }

// Each batch is kept in this tab's storage as it comes (a synchronous write) until the store has it: a page reloaded
// while the store still writes (a trip to the core for each file, a batch of many some seconds) loses none of it,
// and the next start writes what is left (writeLeftBack) before anything is shown. sessionStorage, as a reload keeps
// it for this tab. The disk receipts prevent committed edits from being replayed. A batch past JOURNAL
// bytes is not kept so: the tab's storage holds a few megabytes.
const JOURNAL = 1 << 20;
export const KEPT = 'why.os.writeback.';
export interface Kept { repo: string; by: string; journal?: string; dirs: string[]; files: {path: string; b64: string}[]; removed: string[] }
export interface LocalJournal {key: string; journal: string}
let lastOrder = 0;
export function journalId(): string {
  if (typeof crypto.randomUUID === 'function') return crypto.randomUUID();
  // getRandomValues also works where a non-secure local origin lacks randomUUID.
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  bytes[6] = (bytes[6] & 15) | 64; bytes[8] = (bytes[8] & 63) | 128;
  const hex = [...bytes].map(b => b.toString(16).padStart(2, '0')).join('');
  return [hex.slice(0,8),hex.slice(8,12),hex.slice(12,16),hex.slice(16,20),hex.slice(20)].join('-');
}
function encoded(repo: string, by: string, b: Batch, journal: string): Kept {
  return {repo, by, journal, dirs: b.dirs, files: b.files.map(f => ({path: f.path, b64: base64(f.bytes)})), removed: b.removed};
}
export function parseKept(raw: string): Kept {
  try {
    const k = JSON.parse(raw) as Kept;
    if (k && typeof k.repo === 'string' && typeof k.by === 'string' && Array.isArray(k.dirs)
      && Array.isArray(k.files) && Array.isArray(k.removed)) return k;
  } catch { /* preserve the only copy below */ }
  throw Error(t('Unrecognized Prompt recovery data. The original is still in this tab.'));
}
export function unpack(k: Kept): Batch {
  return {dirs: k.dirs, files: k.files.map(f => ({path: f.path, bytes: unbase64(f.b64)})), removed: k.removed};
}
export const copyOut = () => t('Keep this Prompt open. Copy unsaved changes out or save them again.');
export function readSpill(key: LocalJournal, repo: string, by: string): Batch {
  try {
    const raw = sessionStorage.getItem(key.key);
    if (raw !== null) {
      const k = parseKept(raw);
      if (k.journal === key.journal && k.repo === repo && k.by === by) return unpack(k);
    }
  } catch (cause) { throw Error(copyOut(), {cause}); }
  throw Error(copyOut());
}
export function remainder(b: Batch, skipped: string[]): Batch {
  const refused = new Set(skipped);
  return {dirs: b.dirs.filter(d => refused.has(d + '/')), files: b.files.filter(f => refused.has(f.path)),
    removed: b.removed.filter(r => refused.has(r))};
}
export function keep(repo: string, by: string, b: Batch): LocalJournal | null {
  if (b.files.reduce((n, f) => n + f.bytes.length, 0) > JOURNAL) return null;
  try {
    if (lastOrder === 0) for (const prior of Object.keys(sessionStorage)) {
      if (!prior.startsWith(KEPT)) continue;
      const stamp = prior.slice(KEPT.length).split('.')[0];
      if (/^\d{15}$/.test(stamp)) lastOrder = Math.max(lastOrder, Number(stamp));
    }
    // A restored tab or a backwards wall clock cannot put a newer edit before its predecessor.
    lastOrder = Math.max(Date.now(), lastOrder + 1);
    const journal = journalId(), key = `${KEPT}${String(lastOrder).padStart(15, '0')}.${journal}`;
    sessionStorage.setItem(key, JSON.stringify(encoded(repo, by, b, journal)));
    return {key, journal};
  } catch { return null; }
}
/** The same key preserves order. A failed smaller checkpoint cannot erase the old bytes;
 * durable receipts still distinguish its committed operations on the next attempt. */
export function checkpoint(key: string, repo: string, by: string, b: Batch, journal: string) {
  sessionStorage.setItem(key, JSON.stringify(encoded(repo, by, b, journal)));
}
export function unkeep(key: string, journal: string) {
  sessionStorage.removeItem(key);
  forgetPromptWrites(journal);
}
