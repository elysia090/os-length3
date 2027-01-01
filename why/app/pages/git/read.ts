import * as history from '../../../repo/history.ts';
import {errorText} from '../../../api/errors.ts';
import {connection} from '../../../shipto/connection.ts';
import {changeFor, type Standing} from '../../../repo/git-state.ts';
import {issuePath, number, readIssues, type Issue} from '../../../repo/issues.ts';
import {issueStore} from '../../../repo/issue-store.ts';
import {onRenamed, rekey} from '../../../repo/repos.ts';
import {markBasis} from '../../../api/review-lines.ts';

/** Where a repo stands: its work as shown, every issue's work and change, and what main has not committed. */
export interface RepoState extends Standing { lines: history.Line[] }
export interface Read { issues: Issue[]; state: RepoState | null }

/** As last read, drawn at once when one comes back. */
const was = new Map<string, Read>();
onRenamed((from, to) => rekey(was, from, to));
export const known = (repo: string) => was.get(repo) ?? null;

const isIssue = (f: {folder: string}) => f.folder === 'issue' || f.folder.startsWith('issue/');

/** The issues of `repo` and where each stands. Signed out there are only the issues: history is the Remote's. */
export async function read(repo: string): Promise<Read> {
  let issues = await readIssues(issueStore, repo), state: RepoState | null = null;
  if (connection()) {
    try { state = await stand(repo); } catch (e) { state = {work: null, lines: [], changes: [], uncommitted: 0, error: errorText(e)}; }
    // One written by hand, or two devices' under one number, takes the next that is free.
    if (!state.error && issues.some((i) => i.n === null)
      && await number(issueStore, repo, issues, new Set([...state.lines, ...state.changes].map((x) => x.issue)))) issues = await readIssues(issueStore, repo);
  }
  const now = {issues, state};
  was.set(repo, now);
  return now;
}

async function stand(repo: string): Promise<RepoState> {
  const [at] = await history.standings([repo]);
  if (!at || at instanceof Error) throw at ?? new Error(repo);
  let {work} = at;
  // Work whose change was merged, here or elsewhere, is done: the repo shows main again.
  if (work.line !== 'main' && at.changes.some((c) => c.line === work.line && c.state === 'merged')) {
    await history.switchWork(repo, 'main');
    work = await history.work(repo);
  }
  let changed = await history.changes(repo);
  // An issue's own file is history by itself as it is written; one still waiting is committed now, never counted as one's own.
  if (work.line === 'main' && changed.folders.some(isIssue) && await issueStore.settle(repo)) changed = await history.changes(repo);
  return {...at, work, uncommitted: changed.folders.filter((f) => !isIssue(f)).reduce((n, f) => n + f.files.length, 0)};
}

/** How far an issue's work has come, and what can be done with it next. */
export interface Progress {
  change: history.Change | null;
  line: history.Line | null;
  /** The repo shows this issue's copy. */
  here: boolean;
  /** Files of it not committed. */
  dirty: number;
  /** What is committed and not in the change yet. */
  unsent: string | null;
  approved: boolean;
  next: 'start' | 'resume' | 'write' | 'commit' | 'submit' | 'approve' | 'merge' | null;
}
export function progress(issue: Issue, s: RepoState | null): Progress {
  const change = changeFor(s ?? undefined, issue), path = issuePath(issue), line = s?.lines.find((l) => l.issue === path) ?? null;
  const here = !!s?.work && s.work.line !== 'main' && s.work.issue === path, open = change?.state === 'open', dirty = here ? s!.uncommitted : 0;
  const unsent = line?.head && line.head !== line.base && !(open && line.head === change!.head) && change?.state !== 'merged' ? line.head : null;
  const approved = !!change && open && hasApproval(change), over = change?.state === 'merged' || issue.closed !== null;
  const next = !s || s.error || over ? null : here ? dirty ? 'commit' : unsent ? 'submit' : open ? approved ? 'merge' : 'approve' : 'write'
    : open ? approved && !unsent ? 'merge' : unsent ? 'resume' : 'approve' : line ? 'resume' : 'start';
  return {change, line, here, dirty, unsent, approved, next};
}

/** Whether the version in hand was approved as it is. */
export const hasApproval = (c: history.Change) => approvalOf(c) !== undefined;
export const approvalOf = (c: history.Change) => c.reviews.findLast((r) => r.verdict === 'approve' && r.version === c.version && (markBasis(r.version, r.marks)?.basis.head ?? c.head) === c.head);
