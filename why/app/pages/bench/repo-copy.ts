import {t} from '../../../text/i18n.ts';
import {base64, inPieces, onChange, store, unbase64, walkRepo} from '../../../repo/repos.ts';
import type {Change} from '../../../repo/repos.ts';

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
async function writeBatch(repo: string, by: string, b: Batch, skipped: string[]) {
  const roots = replacements(b), groups = new Map<string, Batch>();
  const group = (p: string) => {
    const r = under(roots, p);
    if (!r) return;
    if (!groups.has(r)) groups.set(r, {dirs: [], files: [], removed: []});
    return groups.get(r)!;
  };
  for (const d of b.dirs.filter(repoPath)) {
    const g = group(d);
    if (g) g.dirs.push(d); else await store.mkdir(repo, d, by).catch(() => skipped.push(`${d}/`));
  }
  for (const f of b.files.filter(f => repoPath(f.path))) {
    const g = group(f.path);
    if (g) g.files.push(f); else await store.put(repo, f.path, f.bytes, by).catch(() => skipped.push(f.path));
  }
  for (const r of b.removed.filter(repoPath)) {
    const g = group(r);
    if (g) g.removed.push(r); else await store.remove(repo, r, by).catch(() => skipped.push(r));
  }
  for (const [root, g] of groups) {
    const rel = (path: string) => path === root ? '' : path.slice(root.length + 1);
    try { await store.replaceKind(repo, root, {previous: g.removed.map(rel), dirs: g.dirs.map(rel), files: g.files.map(f => ({path: rel(f.path), bytes: f.bytes}))}, by); }
    catch {
      // All operands stay together when writeLeftBack narrows a failed batch.
      skipped.push(...g.dirs.map(d => d + '/'), ...g.files.map(f => f.path), ...g.removed);
    }
  }
}

// Each batch is kept in this tab's storage as it comes (a synchronous write) until the store has it: a page reloaded
// while the store still writes (a trip to the core for each file, a batch of many some seconds) loses none of it,
// and the next start writes what is left (writeLeftBack) before anything is shown. sessionStorage, as a reload keeps
// it and another tab never reads it (that tab's batches, older, would be written over newer). A batch past JOURNAL
// bytes is not kept so: the tab's storage holds a few megabytes.
const JOURNAL = 1 << 20, KEPT = 'why.os.writeback.';
interface Kept { repo: string; by: string; dirs: string[]; files: {path: string; b64: string}[]; removed: string[] }
let batches = 0;
// Once a repo has an uncommitted batch, later batches must stay in the journal too.
// Otherwise a reload could replay an older failed value over a newer successful one.
const replayRepos = new Set<string>();
const writeQueues = new Map<string, Promise<void>>();
/** `b` kept under a key that sorts in the order it came; null when it is not kept (too large, or no storage). */
function keep(repo: string, by: string, b: Batch): string | null {
  if (b.files.reduce((n, f) => n + f.bytes.length, 0) > JOURNAL) return null;
  const key = `${KEPT}${Date.now().toString().padStart(15, '0')}.${String(batches++).padStart(6, '0')}`;
  const kept: Kept = {repo, by, dirs: b.dirs, files: b.files.map((f) => ({path: f.path, b64: base64(f.bytes)})), removed: b.removed};
  try { sessionStorage.setItem(key, JSON.stringify(kept)); return key; } catch { return null; }
}
const unkeep = (key: string | null) => { if (key) try { sessionStorage.removeItem(key); } catch { /* gone with the tab */ } };

/**
 * What a page reloaded before the store had all of its shell's changes left kept: written now, in the order it came,
 * once (asked again, it is the same writing, to be waited for: the app's start asks, and so does each copy of a
 * repo taken for a shell). A batch is let go only once the store has all of it: what the store refuses is tried again
 * a few times, a moment apart; still refused, the batch stays kept for the next start, and what came after it waits
 * behind it, so nothing later is written under something earlier.
 */
export function writeLeftBack(): Promise<void> { return leftBack ??= writeLeft(); }
let leftBack: Promise<void> | null = null;
async function writeLeft(): Promise<void> {
  let keys: string[];
  try { keys = Object.keys(sessionStorage).filter((k) => k.startsWith(KEPT)).sort(); } catch { return; }
  for (const key of keys) {
    let kept: Kept | null;
    try { kept = JSON.parse(sessionStorage.getItem(key) ?? 'null') as Kept | null; } catch { kept = null; }
    // (One not kept whole is not written.)
    if (!kept) { unkeep(key); continue; }
    let left: Batch = {dirs: kept.dirs, files: kept.files.map((f) => ({path: f.path, bytes: unbase64(f.b64)})), removed: kept.removed};
    for (let tries = 0; ; tries++) {
      const skipped: string[] = [];
      await writeBatch(kept.repo, kept.by, left, skipped);
      if (!skipped.length) { unkeep(key); break; }
      // Only what was refused is tried again (what was written is the store's already).
      const again = new Set(skipped);
      left = {dirs: left.dirs.filter((d) => again.has(`${d}/`)), files: left.files.filter((f) => again.has(f.path)), removed: left.removed.filter((r) => again.has(r))};
      if (tries >= LEFT_TRIES) return;
      await new Promise((r) => setTimeout(r, LEFT_WAIT_MS * (tries + 1)));
    }
  }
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
    const files = c.files.filter((f) => {
      if (!allowed(f.path)) return false;
      if (this.#budget.files <= 0 || this.#budget.bytes < f.bytes.length) return !skipped.push(f.path);
      this.#budget.files--;
      this.#budget.bytes -= f.bytes.length;
      return true;
    });
    const reservedBytes = files.reduce((n, f) => n + f.bytes.length, 0);
    const release = (): void => {
      this.#budget.files += files.length;
      this.#budget.bytes += reservedBytes;
    };
    let batch: Batch = {dirs: c.dirs.filter(allowed), files, removed: c.removed.filter(allowed)};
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
    let key: string | null;
    try { key = keep(repo, by, batch); }
    catch (error) { release(); throw error; } // Not accepted into the repo queue.
    const queue = (writeQueues.get(repo) ?? Promise.resolve()).then(async () => {
      const failed: string[] = [];
      try { await writeBatch(repo, by, batch, failed); }
      finally { skipped.push(...failed); }
      if (failed.length && key) replayRepos.add(repo);
      if (!failed.length && !replayRepos.has(repo)) unkeep(key);
    });
    writeQueues.set(repo, queue);
    const finish = (failure?: {error: unknown}): WriteReceipt => {
      release();
      if (writeQueues.get(repo) === queue) writeQueues.delete(repo);
      if (failure && key) replayRepos.add(repo); // Unknown partial progress must not erase recovery.
      const result: WriteReceipt = {storeAccepted: !failure && !skipped.length, excluded,
        skipped, journalCreated: key !== null, ...(failure ? {failure: failure.error} : {})};
      try {
        if (failure) this.#skipped(t('Failed to sync back to repo: {list}', {list: String(failure.error)}));
        else if (skipped.length) this.#skipped(t('Failed to sync back to repo: {list}', {list: `${skipped.slice(0, 5).join(', ')}${skipped.length > 5 ? ' …' : ''}`}));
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
