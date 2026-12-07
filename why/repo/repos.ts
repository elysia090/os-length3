// Repos the OS manages: directories under its data directory, kept by the core (why/repo/store.rs), the
// app's own or the same built for the web, over the files this browser keeps (api/client.ts). Either way
// a repo is the same thing, read and written by the same code.

import {core, isNative} from '../api/host.ts';
import {home, onElsewhere} from '../api/client.ts';
import shared from './templates.json' with {type: 'json'};

export interface RepoSummary {
  name: string;
  files: number;
  bytes: number;
  modified: number;
  /** As the core last counted it (why/repo/measure.rs), so possibly older than now: `list(true)` counts it now. */
  kept: boolean;
}

export interface Entry {
  name: string;
  kind: 'dir' | 'file' | 'link';
  size: number;
}

/** An authoritative metadata lookup; a refusal rejects, it is not missing. */
type ObservedKind = 'dir' | 'present' | 'missing';

export interface Contents {
  text: string | null;
  size: number;
  truncated: boolean;
}

export type Template = string;

/**
 * The most of a file Forge reads to edit and saves back (why/api/mod.rs READ_LIMIT): one larger is read only in
 * part, so a text over it written in Forge is not saved as it is (editor.ts says what can be done instead).
 */
export const EDIT_LIMIT = 256 * 1024;

/** Only journaled Web Prompt operations use this marker. Ordinary repo calls remain unchanged. */
export interface PromptWrite {journal: string; replay?: boolean}
const diskHere = () => !isNative && typeof indexedDB !== 'undefined' && typeof Worker !== 'undefined';
export const completedPromptWrites = (journal: string, repo: string): Promise<string[]> =>
  diskHere() ? core('prompt_write_status', {journal, repo}) : Promise.resolve([]);
export const forgetPromptWrites = (journal: string): void => {
  try { if (diskHere()) void core('prompt_write_forget', {journal}).catch(() => {}); } catch { /* housekeeping only */ }
};

export interface Replacement { previous: string[]; dirs: string[]; files: {path: string; bytes: Uint8Array}[] }

export interface RepoStore {
  /** One wholly staged file↔folder replacement; names in shape are relative to path. */
  replaceKind(repo: string, path: string, shape: Replacement, by?: string, write?: PromptWrite): Promise<void>;
  /** Each repo with its size and when it last changed, as last counted; `fresh`: each walked now to say so. */
  list(fresh?: boolean): Promise<RepoSummary[]>;
  /** The repos' names, in order, and nothing walked: what only names them, or looks for one, asks. */
  names(): Promise<string[]>;
  create(name: string, template: Template): Promise<RepoSummary>;
  tree(repo: string, path: string): Promise<Entry[]>;
  kind(repo: string, path: string): Promise<ObservedKind>;
  read(repo: string, path: string): Promise<Contents>;
  /** Replace the text of an existing file; returns its new size in bytes. */
  write(repo: string, path: string, text: string): Promise<number>;
  /** Make a new file `name` in the existing directory `dir`; never replaces one. */
  add(repo: string, dir: string, name: string, text: string): Promise<number>;
  /** Make a directory (and its parents) inside the repo. */
  mkdir(repo: string, path: string, by?: string, write?: PromptWrite): Promise<void>;
  /** Remove a file, or a directory with all it holds, inside the repo (never the repo or its .git). */
  remove(repo: string, path: string, by?: string, write?: PromptWrite): Promise<void>;
  /**
   * Give a file or folder a new name, or a new place in the repo: `to` is its path from the repo's top, each part
   * plain as a new file's name, the folders on its way made; never replaces what is there.
   */
  move(repo: string, path: string, to: string): Promise<void>;
  /** Write `path` whole as these bytes, of any size or kind, its folders made (what a Prompt wrote back). */
  put(repo: string, path: string, bytes: Uint8Array, by?: string, write?: PromptWrite): Promise<number>;
  /**
   * Name the repo itself `to` on this device, with what this device keeps of it by its name; only one no Remote has
   * (core's remote::rename_repo). `open`: repos a Prompt has open in this page, which are never renamed.
   */
  renameRepo(repo: string, to: string, open: string[]): Promise<void>;
  /** Take the repo from this device whole, with every record of it; what a Remote holds is not touched. `open` as above. */
  deleteRepo(repo: string, open: string[]): Promise<void>;
  /** A file's bytes whole, whatever it holds (what a Prompt copies in). */
  bytes(repo: string, path: string): Promise<Uint8Array>;
}

interface SharedTemplate { id: string; label: string; dirs: string[]; files: [string, string][] }


/**
 * Whether a path part names a repo's .git however it is spelt (core's
 * is_git_name): case, trailing dots and spaces, the short name git~1 and
 * invisible code points do not make it something else.
 */
export function isGitName(part: string): boolean {
  const name = part.replace(/[\u200c-\u200f\u202a-\u202e\u206a-\u206f\ufeff]/g, '').toLowerCase().replace(/[. ]+$/, '');
  return name === '.git' || name === 'git~1';
}

/** Whether `name` can name a new file or folder, or a renamed one, as core's add does: one plain part, not hidden, not .git. */
export function plainPart(name: string): boolean {
  return !!name && !name.startsWith('.') && !name.includes('/') && !name.includes('\\') && !isGitName(name);
}
/** `path` with its last part named `name`. */
export const renamed = (path: string, name: string) => (path.includes('/') ? `${path.slice(0, path.lastIndexOf('/'))}/${name}` : name);

/** Whether `path` can be where a file or folder is moved to in a repo, as core's move_to has it: plain parts joined by "/". */
export const plainPath = (path: string): boolean => !!path && path.split('/').every(plainPart);

/** Same rule as the native side: a plain directory name. */
export function validName(name: string): boolean {
  return /^[A-Za-z0-9_-][A-Za-z0-9._-]{0,63}$/.test(name);
}

class CoreStore implements RepoStore {
  replaceKind(repo: string, path: string, shape: Replacement, _by?: string, write?: PromptWrite) {
    return core<void>('repo_replace_kind', {...write, repo, path, shape: {previous: shape.previous, dirs: shape.dirs, files: shape.files.map(f => [f.path, base64(f.bytes)])}});
  }
  list(fresh = false) { return core<RepoSummary[]>('repo_list', {fresh}); }
  names() { return core<string[]>('repo_names'); }
  create(name: string, template: Template) { return core<RepoSummary>('repo_create', {name, template}); }
  tree(repo: string, path: string) { return core<Entry[]>('repo_tree', {repo, path}); }
  kind(repo: string, path: string) { return core<ObservedKind>('repo_kind', {repo, path}); }
  read(repo: string, path: string) { return core<Contents>('repo_read', {repo, path}); }
  write(repo: string, path: string, text: string) { return core<number>('repo_write', {repo, path, text}); }
  add(repo: string, dir: string, name: string, text: string) { return core<number>('repo_add', {repo, dir, name, text}); }
  mkdir(repo: string, path: string, _by?: string, write?: PromptWrite) { return core<void>('repo_mkdir', {...write, repo, path}); }
  remove(repo: string, path: string, _by?: string, write?: PromptWrite) { return core<void>('repo_remove', {...write, repo, path}); }
  move(repo: string, path: string, to: string) { return core<void>('repo_move', {repo, path, to}); }
  put(repo: string, path: string, bytes: Uint8Array, _by?: string, write?: PromptWrite) { return core<number>('repo_put', {...write, repo, path, bytes: base64(bytes)}); }
  renameRepo(repo: string, to: string, open: string[]) { return core<void>('repo_rename', {repo, to, open}); }
  deleteRepo(repo: string, open: string[]) { return core<void>('repo_delete', {repo, open}); }
  async bytes(repo: string, path: string) { return unbase64(await core<string>('repo_bytes', {repo, path})); }
}

/**
 * Base64 as bytes: the engine's own where it has it, else each character's code laid into one array (not a
 * function called for each, which took a Prompt's copy of a large file a second).
 */
export function unbase64(text: string): Uint8Array {
  const native = Uint8Array as unknown as {fromBase64?: (s: string) => Uint8Array};
  if (native.fromBase64) return native.fromBase64(text);
  const s = atob(text), out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i);
  return out;
}

/** Bytes as base64, a piece at a time (a large file would overflow one call's arguments). */
export function base64(bytes: Uint8Array): string {
  let s = '';
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

/** Files of a new repo, from the same why/repo/templates.json as the native
 * side and why. Inbox and TODO belong to the OS, so no template carries them.
 * Directories map to null. */
export function templateFiles(name: string, template: Template): Map<string, string | null> {
  // '' is no template at all: a repo whose files all come from the Remote.
  if (template === '') return new Map();
  const t = (shared as SharedTemplate[]).find((x) => x.id === template);
  if (!t) throw new Error(`unknown template ${template}`);
  const files = new Map<string, string | null>(t.files.map(([p, text]) => [p, text.replaceAll('{name}', name)]));
  for (const d of t.dirs) files.set(d, null);
  return files;
}

/**
 * A change made through the store, said as what is there now. Each kind carries what it knows and no more, so that
 * "its words are not here" is never taken for "it is empty", and a move is one move, not a guess from two changes.
 */
export type Change = {
  repo: string;
  /** Who made it, so a listener can leave its own changes alone. */
  by?: string;
} & (
  /** A file as it is now, its text with it. `from`: it came here by a move from there. */
  | {what: 'file'; path: string; text: string; from?: string}
  /**
   * A file that changed whose words are not here (not text, or longer than is read whole): nothing is said of what
   * is in it. Who keeps its bytes reads them again; who shows its text reads it again, in part. `from` as a file's.
   */
  | {what: 'unread'; path: string; from?: string}
  /** A folder made. `from`: it came here by a move from there (what is in it is told after it, each with its own). */
  | {what: 'dir'; path: string; from?: string}
  /** Gone, with all that was in it. `to`: gone to there, by one move: what holds it by its path follows it there. */
  | {what: 'removed'; path: string; to?: string}
  /** The repo as a whole: made, renamed, gone, or changed outside the store with nothing known of what changed. */
  | {what: 'repo'; path: ''}
);

/**
 * Every write goes through here, and each one that succeeds is announced, so
 * the shell's copy, Forge, Git and File all see one repo. `by` names the
 * writer (a shell writing back its own changes passes its id).
 */
export class Observed implements RepoStore {
  readonly changes = new EventTarget();
  private inner: RepoStore;
  private readonly probing = new Map<string, Map<string, symbol>>();
  constructor(inner: RepoStore) { this.inner = inner; }
  private tell(c: Change) { this.changes.dispatchEvent(new CustomEvent<Change>('change', {detail: c})); }
  list(fresh = false) { return this.inner.list(fresh); }
  names() { return this.inner.names(); }
  tree(repo: string, path: string) { return this.inner.tree(repo, path); }
  kind(repo: string, path: string) { return this.inner.kind(repo, path); }
  read(repo: string, path: string) { return this.inner.read(repo, path); }
  bytes(repo: string, path: string) { return this.inner.bytes(repo, path); }
  async create(name: string, template: Template, by?: string) {
    const r = await this.inner.create(name, template);
    this.tell({repo: name, path: '', what: 'repo', by});
    return r;
  }
  async write(repo: string, path: string, text: string, by?: string) {
    const n = await this.inner.write(repo, path, text);
    this.tell({repo, path, what: 'file', text, by});
    return n;
  }
  async add(repo: string, dir: string, name: string, text: string, by?: string) {
    const n = await this.inner.add(repo, dir, name, text);
    this.tell({repo, path: dir ? `${dir}/${name}` : name, what: 'file', text, by});
    return n;
  }
  async put(repo: string, path: string, bytes: Uint8Array, by?: string, write?: PromptWrite) {
    const n = await this.inner.put(repo, path, bytes, by, write);
    await this.made(repo, path, by);
    return n;
  }
  async replaceKind(repo: string, path: string, shape: Replacement, by?: string, write?: PromptWrite) {
    await this.inner.replaceKind(repo, path, shape, by, write);
    this.tell({repo, path, what: 'removed', by});
    await this.made(repo, path, by);
  }
  async mkdir(repo: string, path: string, by?: string, write?: PromptWrite) {
    await this.inner.mkdir(repo, path, by, write);
    this.tell({repo, path, what: 'dir', by});
  }
  async remove(repo: string, path: string, by?: string, write?: PromptWrite) {
    await this.inner.remove(repo, path, by, write);
    this.tell({repo, path, what: 'removed', by});
  }
  /**
   * A rename or a move is the old path gone to the new one, and what is there now: said as one move (the old path
   * removed `to` the new, then each thing there `from` where it was), so what holds a file by its path follows it,
   * those who keep a copy (the shell's) take it as a removal and new files, and the Remote as any other change.
   */
  async move(repo: string, path: string, to: string, by?: string) {
    await this.inner.move(repo, path, to);
    to = to.replace(/^\/+|\/+$/g, '');
    path = path.replace(/\/+$/, '');
    if (to === path) return;
    this.tell({repo, path, what: 'removed', to, by});
    await this.made(repo, to, by, path);
  }
  /**
   * The repo renamed: what holds it by its name hears it first (onRenamed: the band, where one left off, what was
   * half written for it), then it is told as the old one gone and the new one come, each as a repo that changed.
   */
  async renameRepo(repo: string, to: string, open: string[], by?: string) {
    await this.inner.renameRepo(repo, to, open);
    this.changes.dispatchEvent(new CustomEvent<{from: string; to: string}>('renamed', {detail: {from: repo, to}}));
    this.tell({repo, path: '', what: 'repo', by});
    this.tell({repo: to, path: '', what: 'repo', by});
  }
  async deleteRepo(repo: string, open: string[], by?: string) {
    await this.inner.deleteRepo(repo, open);
    this.tell({repo, path: '', what: 'repo', by});
  }
  /** A file read as a change says it: its text where it is text read whole, else that it changed, unread. */
  private file(repo: string, path: string, c: {text: string | null; truncated?: boolean}, from: string | undefined, by: string | undefined): Change {
    return c.text !== null && !c.truncated ? {repo, path, what: 'file', text: c.text, from, by} : {repo, path, what: 'unread', from, by};
  }
  /** Tell what is at `path` as made (`from`: moved here from there): a file, or a folder and everything in it. */
  private async made(repo: string, path: string, by?: string, from?: string) {
    const inside = await this.inner.tree(repo, path).catch(() => null);
    if (inside) {
      this.tell({repo, path, what: 'dir', from, by});
      for (const e of inside) await this.made(repo, `${path}/${e.name}`, by, from === undefined ? undefined : `${from}/${e.name}`);
      return;
    }
    const c = await this.inner.read(repo, path).catch(() => null);
    // Gone again before it was read: nothing known of it but that the repo changed.
    if (!c) { this.tell({repo, path: '', what: 'repo', by}); return; }
    this.tell(this.file(repo, path, c, from, by));
  }
  /** Something outside the store changed `repo` (a Prompt on the root writes it directly, or another tab's core). */
  changedOutside(repo: string, by?: string) {
    this.probing.delete(repo);
    this.tell({repo, path: '', what: 'repo', by});
  }
  /** These paths of `repo` changed outside the store (the core took them in from the Remote): each said as it is now. */
  async changedPaths(repo: string, paths: string[], by?: string) {
    let pending = this.probing.get(repo);
    if (!pending) { pending = new Map(); this.probing.set(repo, pending); }
    const notices = [...new Set(paths)].map((path) => {
      const check = Symbol();
      pending.set(path, check);
      return {path, check};
    });
    // Readers that can write must hear what changed before this classification reads it, not after.
    this.changes.dispatchEvent(new CustomEvent('paths-changing', {detail: {repo, paths}}));
    let uncertain = false;
    for (const {path, check} of notices) {
      const latest = () => this.probing.get(repo) === pending && pending.get(path) === check;
      if (!latest()) continue;
      try {
        const c = await this.inner.read(repo, path).catch(() => null);
        if (!latest()) continue;
        if (c) { this.tell(this.file(repo, path, c, undefined, by)); continue; }
        // A denied read and a non-directory error say nothing about whether
        // a name still exists. Only the checked metadata result can remove it.
        const kind = await this.inner.kind(repo, path).catch(() => null);
        if (!latest()) continue;
        if (kind === null) uncertain = true;
        else this.tell({repo, path, what: kind === 'missing' ? 'removed' : kind === 'dir' ? 'dir' : 'unread', by});
      } finally { if (latest()) pending.delete(path); }
    }
    if (this.probing.get(repo) !== pending) return;
    if (!pending.size) this.probing.delete(repo);
    // Keep any existing copy on uncertainty; watchers may read again.
    if (uncertain) this.tell({repo, path: '', what: 'repo', by});
  }
}
/** Who wrote, when it was another tab of this browser. */
export const ELSEWHERE = 'elsewhere';

export const store = new Observed(new CoreStore());
// Another tab of this browser changed what is kept: each path it wrote is said as it is now, as the core's own
// sync says what it took in (a repo made or gone is the repo).
onElsewhere((paths) => {
  const at = `${home()}/repos/`;
  const byRepo = new Map<string, Set<string>>();
  for (const p of paths) {
    if (!p.startsWith(at)) continue;
    const [repo, ...rest] = p.slice(at.length).split('/');
    if (!byRepo.has(repo)) byRepo.set(repo, new Set());
    if (rest.length) byRepo.get(repo)!.add(rest.join('/'));
  }
  for (const [repo, inside] of byRepo) {
    if (inside.size) void store.changedPaths(repo, [...inside], ELSEWHERE); else store.changedOutside(repo, ELSEWHERE);
  }
});

/**
 * A repo's issues are kept in its issue/ (issues.ts), the OS's to keep: they are met as issues (Git, the box, the
 * pane, why issue), never as files where a repo's files are shown (File, Forge, its search, the box's Tab, what the
 * Agent is told is there). The Prompt's copy has them still: why there numbers a new issue after those it sees.
 */
export const ISSUES = 'issue';
/** Whether `path` (in a repo) is its issues' or in them. */
export const isIssues = (path: string): boolean => path === ISSUES || path.startsWith(`${ISSUES}/`);
/** `entries` of the folder `path` as a repo's files are shown: its issues' folder left out. */
export const shownEntries = (path: string, entries: Entry[]): Entry[] =>
  path ? (isIssues(path) ? [] : entries) : entries.filter((e) => e.name !== ISSUES);
/** The folder `path` of `repo` as a repo's files are shown (shownEntries). */
export const shownTree = async (repo: string, path: string): Promise<Entry[]> => shownEntries(path, await store.tree(repo, path));

/**
 * Everything in a repo, folders and files, in the order a walk down it meets them (each folder's entries as the
 * store lists them, a folder's own before what comes after it): listed a level at a time, every folder of a level
 * asked at once, so a repo of many folders is as many trips to the core as it is deep. `shown`: as a repo's files
 * are shown (shownTree), its issues left out.
 */
export async function walkRepo(repo: string, o: {shown?: boolean} = {}): Promise<{path: string; entry: Entry}[]> {
  const listed = new Map<string, Entry[]>();
  for (let level = ['']; level.length;) {
    const lists = await Promise.all(level.map((dir) => (o.shown ? shownTree : store.tree.bind(store))(repo, dir)));
    level.forEach((dir, k) => listed.set(dir, lists[k]));
    level = level.flatMap((dir, k) => lists[k].filter((e) => e.kind === 'dir').map((e) => (dir ? `${dir}/${e.name}` : e.name)));
  }
  const out: {path: string; entry: Entry}[] = [];
  const walk = (dir: string) => {
    for (const entry of listed.get(dir) ?? []) {
      const path = dir ? `${dir}/${entry.name}` : entry.name;
      out.push({path, entry});
      if (entry.kind === 'dir') walk(path);
    }
  };
  walk('');
  return out;
}

/**
 * `read` of each of `items`, in their order, in pieces of about `bytes` by `size` (one item at least), each piece
 * read at once: what the core sends in one message stays a few megabytes. Stops between pieces once `enough` of
 * what was read so far.
 */
export async function inPieces<T, R>(items: T[], size: (item: T) => number, read: (item: T) => Promise<R>, bytes = 4 << 20,
  enough: (got: R[]) => boolean = () => false): Promise<R[]> {
  const out: R[] = [];
  for (let at = 0; at < items.length && !enough(out);) {
    let end = at, n = 0;
    while (end < items.length && (end === at || n + size(items[end]) <= bytes)) n += size(items[end++]);
    out.push(...await Promise.all(items.slice(at, end).map(read)));
    at = end;
  }
  return out;
}

/**
 * Hear each repo renamed (`from`, `to`): what is held by a repo's name while the app runs, or kept by it here, follows
 * it to the new name. Returns the way to stop.
 */
export function onRenamed(listen: (from: string, to: string) => void): () => void {
  const f = (e: Event) => { const {from, to} = (e as CustomEvent<{from: string; to: string}>).detail; listen(from, to); };
  store.changes.addEventListener('renamed', f);
  return () => store.changes.removeEventListener('renamed', f);
}

/** `map`'s entry at `from`, if it has one, at `to` instead (a repo renamed). */
export function rekey<V>(map: Map<string, V>, from: string, to: string) {
  if (!map.has(from)) return;
  map.set(to, map.get(from)!);
  map.delete(from);
}

/** Known outside paths that have not yet been read and classified. */
export function onPathsChanging(listen: (repo: string, paths: readonly string[]) => void): () => void {
  const f = (e: Event) => {
    const {repo, paths} = (e as CustomEvent<{repo: string; paths: string[]}>).detail;
    listen(repo, paths);
  };
  store.changes.addEventListener('paths-changing', f);
  return () => store.changes.removeEventListener('paths-changing', f);
}

/** Hear every change made through the store; returns the way to stop. */
export function onChange(listen: (c: Change) => void): () => void {
  const f = (e: Event) => listen((e as CustomEvent<Change>).detail);
  store.changes.addEventListener('change', f);
  return () => store.changes.removeEventListener('change', f);
}
