// What a shell of the page changed in its copy of a repo, written back through the store.
import {t} from '../../text/i18n.ts';
import {LIMIT_BYTES, LIMIT_FILES, repoPath} from '../../api/repo-view.ts';
import {completedPromptWrites, store, type PromptWrite} from '../../repo/repos.ts';
import {operation, validJournal} from '../../api/prompt-receipts.ts';
import {checkpoint, copyOut, journalId, keep, KEPT, parseKept, readSpill, remainder, unkeep, unpack, type Batch} from './journal.ts';

/** What the shell changed in its copy, as its Worker says it. */
interface Changes { dirs: string[]; files: {path: string; bytes: Uint8Array; existed: boolean}[]; removed: string[] }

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

// Once a repo has uncommitted changes, later batches stay behind them, not merely in a log
// of edits already applied out of order. Other repos can keep working independently.
const replayRepos = new Set<string>();
const writeQueues = new Map<string, Promise<void>>();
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
