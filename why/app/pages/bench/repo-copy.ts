import {t} from '../../../text/i18n.ts';
import {base64, completedPromptWrites, forgetPromptWrites, inPieces, onChange, store, unbase64, walkRepo} from '../../../repo/repos.ts';
import {operation, validJournal} from '../../../api/prompt-receipts.ts';
import type {Change, PromptWrite} from '../../../repo/repos.ts';

// The repo in a browser's Prompt is the repo (terminal.ts): copied in for the shell as it starts, what the shell
// changes under /root/<repo> written back through the store, and what is saved elsewhere (Forge, Git, why on the host…
// through the store) put into the shell's copy. Binary files and files over the read limit stay where they are.

/**
 * A repo's .git however it is spelt (the app's core refuses the same names):
 * case, trailing dots and spaces, the short name git~1 and invisible code
 * points do not make it something else. why never mirrors it either way; sods observes ordinary filesystem changes.
 */
export function isGitName(name: string): boolean {
  const n = name.replace(/[\u200c-\u200f\u202a-\u202e\u206a-\u206f\ufeff]/g, '').toLowerCase().replace(/[. ]+$/, '');
  return n === '.git' || n === 'git~1';
}

const repoPath = (path: string) => !path.split('/').some(isGitName);

const LIMIT_FILES = 2000;
const LIMIT_BYTES = 32 << 20;

/**
 * Copy a repo's files for the guest: [{path, bytes}] under /root/<repo>. The repo is listed a level at a time and
 * its files (in the walk's order, up to the limits) read at once a few megabytes at a time: a repo of hundreds
 * of files is a few trips to the core, not one a file.
 */
export async function snapshot(repo: string) {
  // What a page loaded again left to be written back is the repo's before the repo is copied: a shell started while
  // it was still being written had a copy without the rest of it (a batch of six files written, the page loaded again
  // at once, the Prompt started: the store had all six, the new shell four; about once in sixteen on a busy machine).
  await writeLeftBack();
  const dirs: string[] = [`/root/${repo}`];
  const wanted: {path: string; size: number}[] = [];
  let total = 0, complete = true;
  for (const {path, entry: e} of await walkRepo(repo)) {
    if (!repoPath(path)) continue;
    if (e.kind === 'dir') { dirs.push(`/root/${repo}/${path}`); continue; }
    if (e.kind !== 'file') continue;
    if (wanted.length >= LIMIT_FILES || total + e.size > LIMIT_BYTES) { complete = false; continue; }
    total += e.size;
    wanted.push({path, size: e.size});
  }
  const read = await inPieces(wanted, (f) => f.size, (f) => store.bytes(repo, f.path).catch(() => null));
  const files: {path: string; bytes: Uint8Array}[] = [];
  wanted.forEach((f, k) => { const bytes = read[k]; if (bytes) files.push({path: `/root/${repo}/${f.path}`, bytes}); else complete = false; });
  return {files, dirs, complete};
}

/** What the shell changed in its copy, as its Worker says it. */
interface Changes { dirs: string[]; files: {path: string; bytes: Uint8Array; existed: boolean}[]; removed: string[] }

/** A batch as it is written: the folders made, the files put, the paths removed. */
interface Batch { dirs: string[]; files: {path: string; bytes: Uint8Array}[]; removed: string[] }

/** Mirror describes a change of kind as both created and removed at the same path.
 * Group its whole subtree, including the inventory of old children the Mirror saw. */
function replacements(b: Batch): Set<string> {
  const roots = new Set<string>();
  if (!b.removed.length) return roots;
  const gone = new Set(b.removed);
  for (const p of b.dirs) if (gone.has(p) && repoPath(p)) roots.add(p);
  for (const f of b.files) if (gone.has(f.path) && repoPath(f.path)) roots.add(f.path);
  return roots;
}
function under(roots: Set<string>, path: string): string | undefined {
  if (!roots.size) return;
  let slash = path.indexOf('/');
  while (slash >= 0) {
    const part = path.slice(0, slash);
    if (roots.has(part)) return part;
    slash = path.indexOf('/', slash + 1);
  }
  return roots.has(path) ? path : undefined;
}

/** Unrelated paths keep their normal ordering. A replacement is staged as one store operation;
 * never perform its removal alone, even after a partial failure or a journal replay. */
async function writeBatch(repo: string, by: string, b: Batch, skipped: string[], write?: PromptWrite, done?: Set<string>) {
  const roots = replacements(b), groups = new Map<string, Batch>();
  const group = (p: string) => {
    const r = under(roots, p);
    if (!r) return;
    if (!groups.has(r)) groups.set(r, {dirs: [], files: [], removed: []});
    return groups.get(r)!;
  };
  for (const d of b.dirs.filter(repoPath)) {
    const g = group(d);
    if (g) g.dirs.push(d); else if (!done?.has(operation('repo_mkdir', d))) await store.mkdir(repo, d, by, write).catch(() => skipped.push(`${d}/`));
  }
  for (const f of b.files.filter(f => repoPath(f.path))) {
    const g = group(f.path);
    if (g) g.files.push(f); else if (!done?.has(operation('repo_put', f.path))) await store.put(repo, f.path, f.bytes, by, write).catch(() => skipped.push(f.path));
  }
  for (const r of b.removed.filter(repoPath)) {
    const g = group(r);
    if (g) g.removed.push(r); else if (!done?.has(operation('repo_remove', r))) await store.remove(repo, r, by, write).catch(() => skipped.push(r));
  }
  for (const [root, g] of groups) {
    if (done?.has(operation('repo_replace_kind', root))) continue;
    const rel = (path: string) => path === root ? '' : path.slice(root.length + 1);
    try { await store.replaceKind(repo, root, {previous: g.removed.map(rel), dirs: g.dirs.map(rel), files: g.files.map(f => ({path: rel(f.path), bytes: f.bytes}))}, by, write); }
    catch {
      // All operands stay together when writeLeftBack narrows a failed batch.
      skipped.push(...g.dirs.map(d => d + '/'), ...g.files.map(f => f.path), ...g.removed);
    }
  }
}

// Each batch is kept in this tab's storage as it comes (a synchronous write) until the store has it: a page reloaded
// while the store still writes (a trip to the core for each file, a batch of many some seconds) loses none of it,
// and the next start writes what is left (writeLeftBack) before anything is shown. sessionStorage, as a reload keeps
// it for this tab. The disk receipts prevent committed edits from being replayed. A batch past JOURNAL
// bytes is not kept so: the tab's storage holds a few megabytes.
const JOURNAL = 1 << 20, KEPT = 'why.os.writeback.';
interface Kept { repo: string; by: string; journal?: string; dirs: string[]; files: {path: string; b64: string}[]; removed: string[] }
interface LocalJournal {key: string; journal: string}
let lastOrder = 0;
function journalId(): string {
  if (typeof crypto.randomUUID === 'function') return crypto.randomUUID();
  // getRandomValues also works where a non-secure local origin lacks randomUUID.
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  bytes[6] = (bytes[6] & 15) | 64; bytes[8] = (bytes[8] & 63) | 128;
  const hex = [...bytes].map(b => b.toString(16).padStart(2, '0')).join('');
  return [hex.slice(0,8),hex.slice(8,12),hex.slice(12,16),hex.slice(16,20),hex.slice(20)].join('-');
}
// Once a repo has uncommitted changes, later batches stay behind them, not merely in a log
// of edits already applied out of order. Other repos can keep working independently.
const replayRepos = new Set<string>();
const writeQueues = new Map<string, Promise<void>>();
function encoded(repo: string, by: string, b: Batch, journal: string): Kept {
  return {repo, by, journal, dirs: b.dirs, files: b.files.map(f => ({path: f.path, b64: base64(f.bytes)})), removed: b.removed};
}
function parseKept(raw: string): Kept {
  try {
    const k = JSON.parse(raw) as Kept;
    if (k && typeof k.repo === 'string' && typeof k.by === 'string' && Array.isArray(k.dirs)
      && Array.isArray(k.files) && Array.isArray(k.removed)) return k;
  } catch { /* preserve the only copy below */ }
  throw Error(t('Unrecognized Prompt recovery data. The original is still in this tab.'));
}
function unpack(k: Kept): Batch {
  return {dirs: k.dirs, files: k.files.map(f => ({path: f.path, bytes: unbase64(f.b64)})), removed: k.removed};
}
const copyOut = () => t('Keep this Prompt open. Copy unsaved changes out or save them again.');
function readSpill(key: LocalJournal, repo: string, by: string): Batch {
  try {
    const raw = sessionStorage.getItem(key.key);
    if (raw !== null) {
      const k = parseKept(raw);
      if (k.journal === key.journal && k.repo === repo && k.by === by) return unpack(k);
    }
  } catch (cause) { throw Error(copyOut(), {cause}); }
  throw Error(copyOut());
}
function remainder(b: Batch, skipped: string[]): Batch {
  const refused = new Set(skipped);
  return {dirs: b.dirs.filter(d => refused.has(d + '/')), files: b.files.filter(f => refused.has(f.path)),
    removed: b.removed.filter(r => refused.has(r))};
}
function keep(repo: string, by: string, b: Batch): LocalJournal | null {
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
function checkpoint(key: string, repo: string, by: string, b: Batch, journal: string) {
  sessionStorage.setItem(key, JSON.stringify(encoded(repo, by, b, journal)));
}
function unkeep(key: string, journal: string) {
  sessionStorage.removeItem(key);
  forgetPromptWrites(journal);
}

/** Share a running recovery, not a completed or failed result. A retry is possible in the same tab. */
export function writeLeftBack(): Promise<void> {
  return leftBack ??= writeLeft().finally(() => { leftBack = null; });
}
let leftBack: Promise<void> | null = null;
async function writeLeft(): Promise<void> {
  let keys: string[];
  try { keys = Object.keys(sessionStorage).filter(k => k.startsWith(KEPT)).sort(); }
  catch {
    if (typeof window === 'undefined' && typeof sessionStorage === 'undefined') return;
    throw Error(t('This tab could not check for unsaved Prompt changes.'));
  }
  // Capture both before yielding. New writes wait for this turn rather than racing our replay.
  // A cleared journal cannot replay bytes. Clear only flags that existed at this recovery boundary;
  // a later explicit save must not remain blocked by a key that no longer exists.
  const seen = new Set(replayRepos);
  await Promise.allSettled([...writeQueues.values()]);
  const blocked = new Map<string, string>();
  for (const key of keys) {
    const raw = sessionStorage.getItem(key);
    if (raw === null) continue; // An in-flight owner finished before this recovery.
    const kept = parseKept(raw);
    seen.add(kept.repo);
    if (blocked.has(kept.repo)) continue;
    if (!validJournal(kept.journal)) {
      // Upgrade an older tab journal before issuing its first identified disk write.
      kept.journal = journalId(); sessionStorage.setItem(key, JSON.stringify(kept));
    }
    const journal = kept.journal;
    let left = unpack(kept);
    let last = '';
    for (let tries = 0; ; tries++) {
      try {
        const done = new Set(await completedPromptWrites(journal, kept.repo));
        const skipped: string[] = [];
        await writeBatch(kept.repo, kept.by, left, skipped, {journal, replay: true}, done);
        if (!skipped.length) { unkeep(key, journal); break; }
        left = remainder(left, skipped);
        checkpoint(key, kept.repo, kept.by, left, journal);
        last = skipped.slice(0, 5).join(', ');
      } catch (error) { last = error instanceof Error ? error.message : String(error); }
      if (tries >= LEFT_TRIES) { blocked.set(kept.repo, last); replayRepos.add(kept.repo); break; }
      await new Promise(r => setTimeout(r, LEFT_WAIT_MS * (tries + 1)));
    }
  }
  for (const repo of seen) if (!blocked.has(repo)) replayRepos.delete(repo);
  if (blocked.size) throw Error(t('Unsaved Prompt changes: {list}. Kept in this tab for retry.', {
    list: [...blocked].map(([repo, detail]) => repo + ': ' + detail).join('; ')}));
}
/** How often a batch left kept is tried again at a start, and how long between (longer each time). */
const LEFT_TRIES = 5, LEFT_WAIT_MS = 60;

/** Completion of this accepted batch, not a rendered-output or disk-fsync receipt.
 * storeAccepted covers supported paths only; excluded policy paths and skipped
 * budget/store paths remain explicit. False does not mean no writes occurred:
 * a prefix or subset can succeed, and unexpected failure may leave the exact
 * applied set unknown. A created tab journal is not durable storage. */
export interface WriteReceipt {
  storeAccepted: boolean;
  excluded: number;
  skipped: readonly string[];
  journalCreated: boolean;
  failure?: unknown;
  notificationFailure?: unknown;
}

/** The shell's changes written back to the repo `repo` as `by`, in order; `skipped` hears what could not be. */
export class WriteBack {
  readonly #repo: string;
  readonly #by: string;
  readonly #skipped: (said: string) => void;
  /** Bound outstanding writes, not the total edits made during a session. */
  #budget = {files: LIMIT_FILES, bytes: LIMIT_BYTES};
  // Under pressure the FIFO owns only keys, not another copy of the waiting bytes. Bound both key
  // count and logical payload; the tab can of course refuse a journal well before either limit.
  #spill = {batches: 0, files: 0, bytes: 0};

  constructor(repo: string, by: string, skipped: (said: string) => void) {
    this.#repo = repo;
    this.#by = by;
    this.#skipped = skipped;
  }

  /** Accept a batch in repo order and return its actual store outcome. Ignoring
   * the receipt keeps legacy behavior, without an unhandled rejection chain.
   * Input file objects (including paths) and byte views must stay stable and
   * undetached until this receipt settles; this is not snapshot acceptance and
   * no new payload copy is added here. No cancellation/timeout can undo a successful prefix. */
  write(c: Changes): Promise<WriteReceipt> {
    const repo = this.#repo, by = this.#by, skipped: string[] = [];
    let excluded = 0;
    const allowed = (path: string): boolean => { if (repoPath(path)) return true; excluded++; return false; };
    // Apply hard per-batch limits independently from momentary queue pressure. A single
    // oversized file is still refused even when the resident queue is empty.
    let leftFiles = LIMIT_FILES, leftBytes = LIMIT_BYTES;
    const files = c.files.filter(f => {
      if (!allowed(f.path)) return false;
      if (leftFiles === 0 || leftBytes < f.bytes.length) { skipped.push(f.path); return false; }
      leftFiles--; leftBytes -= f.bytes.length;
      return true;
    });
    let batch: Batch | null = {dirs: c.dirs.filter(allowed), files, removed: c.removed.filter(allowed)};
    if (skipped.length && c.removed.length) {
      const roots = replacements(c), blocked = new Set<string>();
      for (const p of skipped) { const root = under(roots, p); if (root) blocked.add(root); }
      // A missing file payload must not turn a change of kind into an ordinary deletion.
      if (blocked.size) {
        batch = {dirs: batch.dirs.filter(p => !under(blocked, p)), files: files.filter(f => !under(blocked, f.path)),
          removed: batch.removed.filter(p => !under(blocked, p))};
        for (const root of blocked) if (!skipped.includes(root)) skipped.push(root);
      }
    }
    // An earlier failed write can be retried without a reload. Start that recovery
    // before creating this key so it cannot also consume this queued request.
    const recovery = leftBack ?? (replayRepos.has(repo) ? writeLeftBack() : null);
    const hardRefusal = skipped.length > 0;
    const count = batch.files.length, bytes = batch.files.reduce((n, f) => n + f.bytes.length, 0);
    // After the first spill, keep following items on disk until this FIFO drains. Thus the current
    // spill decodes only after all earlier resident reservations were returned, not beside 32 MiB
    // of newly reserved later writes. The key is assigned NOW, before yielding or returning.
    const spill = this.#spill.batches > 0 || count > this.#budget.files || bytes > this.#budget.bytes;
    const room = !spill || (this.#spill.batches < LIMIT_FILES && this.#spill.files + count <= LIMIT_FILES
      && this.#spill.bytes + bytes <= LIMIT_BYTES);
    const kept = room ? keep(repo, by, batch) : null;
    if (spill && !kept) {
      for (const d of batch.dirs) skipped.push(d + '/');
      for (const f of batch.files) skipped.push(f.path);
      for (const p of batch.removed) skipped.push(p);
      const receipt: WriteReceipt = {storeAccepted: false, excluded, skipped, journalCreated: false};
      try { this.#skipped(t('Failed to sync back to repo: {list}', {list: skipped.slice(0, 5).join(', ')}) + ' ' + copyOut()); }
      catch (error) { receipt.notificationFailure = error; }
      return Promise.resolve(receipt);
    }
    if (spill) {
      this.#spill.batches++; this.#spill.files += count; this.#spill.bytes += bytes;
      batch = null; // The queued closure must not retain the guest's byte views.
    } else { this.#budget.files -= count; this.#budget.bytes -= bytes; }
    const queue = (writeQueues.get(repo) ?? Promise.resolve()).then(async () => {
      if (recovery) await recovery.catch(() => {}); // A blocked *other* repo is not this one's failure.
      if (replayRepos.has(repo)) {
        throw Error(t('Earlier Prompt changes in {repo} are waiting to be saved.', {repo}));
      }
      const current = batch ?? readSpill(kept!, repo, by);
      const failed: string[] = [];
      try { await writeBatch(repo, by, current, failed, kept ? {journal: kept.journal} : undefined); }
      finally { skipped.push(...failed); }
      if (!kept) return;
      if (failed.length) {
        replayRepos.add(repo);
        checkpoint(kept.key, repo, by, remainder(current, failed), kept.journal);
      } else unkeep(kept.key, kept.journal);
    });
    writeQueues.set(repo, queue);
    const finish = (failure?: {error: unknown}): WriteReceipt => {
      if (spill) { this.#spill.batches--; this.#spill.files -= count; this.#spill.bytes -= bytes; }
      else { this.#budget.files += count; this.#budget.bytes += bytes; }
      if (writeQueues.get(repo) === queue) writeQueues.delete(repo);
      if (failure && kept) replayRepos.add(repo); // Unknown partial progress must not erase recovery.
      const result: WriteReceipt = {storeAccepted: !failure && !skipped.length, excluded,
        skipped, journalCreated: kept !== null, ...(failure ? {failure: failure.error} : {})};
      try {
        if (failure) this.#skipped(t('Failed to sync back to repo: {list}', {list: String(failure.error)}));
        else if (skipped.length) {
          const list = skipped.slice(0, 5).join(', ') + (skipped.length > 5 ? ' …' : '');
          this.#skipped(t('Failed to sync back to repo: {list}', {list}) + (hardRefusal || !kept ? ' ' + copyOut() : ''));
        }
      } catch (error) { result.notificationFailure = error; }
      return result;
    };
    // Keep queue ordering independent from diagnostics. Also consume a rejected
    // predecessor here: the blocked batch releases its reservation and reports
    // failure rather than silently hanging or producing an unhandled finally().
    return queue.then(() => finish(), error => finish({error}));
  }

}

/** A file or directory saved in the shell's copy (`what`: its bytes, 'dir', or null for gone). */
interface Put { type: 'put'; path: string; what: Uint8Array | 'dir' | null }

/** Where the mirror hears a repo's changes and reads a file's bytes: the store's, or a test's own. */
export interface Source {
  onChange: (listen: (c: Change) => void) => () => void;
  bytes: (repo: string, path: string) => Promise<Uint8Array>;
}

/**
 * What is saved elsewhere in `repo` (not by `by`, the shell) comes into its copy through `put`, in the order it was
 * saved; returns how to stop. A file told with its text is put as that text. One told unread (not text, or longer
 * than is read whole) is read again as bytes and put as it is; where it cannot be read, the copy keeps what it has:
 * a file whose words were not handed on is never put empty.
 */
export function mirror(repo: string, by: string, put: (message: Put) => void, source: Source = {onChange, bytes: (r, p) => store.bytes(r, p)}): () => void {
  let stopped = false, last: Promise<void> = Promise.resolve();
  // One after another: a file being read again does not let what was saved after it reach the copy before it.
  const next = (what: () => Promise<Put['what'] | undefined> | Put['what'], path: string) => {
    last = last.then(async () => {
      const w = await what();
      if (!stopped && w !== undefined) put({type: 'put', path, what: w});
    }).catch(() => {});
  };
  const off = source.onChange((c) => {
    if (c.repo !== repo || c.by === by || c.what === 'repo' || !repoPath(c.path)) return;
    if (c.what === 'file') { const text = c.text; next(() => new TextEncoder().encode(text), c.path); return; }
    if (c.what === 'unread') { next(() => source.bytes(repo, c.path).catch(() => undefined), c.path); return; }
    next(() => (c.what === 'dir' ? 'dir' : null), c.path);
  });
  return () => { stopped = true; off(); };
}
