/** The repo view as the local Core reads it. The reader chooses the actual work line. */
export interface Entry {
  name: string;
  kind: 'dir' | 'file' | 'link';
  size: number;
}

export interface RepoImage {
  files: {path: string; bytes: Uint8Array}[];
  dirs: string[];
  complete: boolean;
}

export interface ViewReader {
  tree(path: string): Promise<Entry[]> | Entry[];
  bytes(path: string, size: number): Promise<Uint8Array | null> | Uint8Array | null;
}

export function isGitName(part: string): boolean {
  const name = part.replace(/[\u200c-\u200f\u202a-\u202e\u206a-\u206f\ufeff]/g, '').toLowerCase().replace(/[. ]+$/, '');
  return name === '.git' || name === 'git~1';
}

export const repoPath = (path: string) => !path.split('/').some(isGitName);

/** Bytes from Core's base64 response, with the same fast path in the page and its Worker. */
export function unbase64(text: string): Uint8Array {
  const native = Uint8Array as unknown as {fromBase64?: (s: string) => Uint8Array};
  if (native.fromBase64) return native.fromBase64(text);
  const s = atob(text), out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i);
  return out;
}

/** One batch per level, returned in the reader's depth-first order. */
export async function walkTree(tree: ViewReader['tree']): Promise<{path: string; entry: Entry}[]> {
  const listed = new Map<string, Entry[]>();
  for (let level = ['']; level.length;) {
    const lists = await Promise.all(level.map(tree));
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

/** Read groups of about `bytes` (at least one item) in input order. */
export async function inPieces<T, R>(items: T[], size: (item: T) => number, read: (item: T) => Promise<R> | R, bytes = 4 << 20,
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

/** Limits for the ordinary files copied between a repo and its Prompt. */
export const LIMIT_FILES = 2000;
export const LIMIT_BYTES = 32 << 20;

/** One Prompt's standard files, with the existing order and file/byte limits. No claim about revision here. */
export async function readRepoImage(repo: string, reader: ViewReader): Promise<RepoImage> {
  const root = `/root/${repo}`, dirs = [root], wanted: {path: string; size: number}[] = [];
  let total = 0, complete = true;
  for (const {path, entry: e} of await walkTree(path => reader.tree(path))) {
    if (!repoPath(path)) continue;
    if (e.kind === 'dir') { dirs.push(`${root}/${path}`); continue; }
    if (e.kind !== 'file') continue;
    if (wanted.length >= LIMIT_FILES || total + e.size > LIMIT_BYTES) { complete = false; continue; }
    total += e.size;
    wanted.push({path, size: e.size});
  }
  const read = await inPieces(wanted, f => f.size, f => reader.bytes(f.path, f.size));
  const files: RepoImage['files'] = [];
  // A file may have been saved again since it was listed: what it holds now counts.
  total = 0;
  wanted.forEach((f, k) => {
    const bytes = read[k];
    if (!bytes || total + bytes.length > LIMIT_BYTES) { complete = false; return; }
    total += bytes.length;
    files.push({path: `${root}/${f.path}`, bytes});
  });
  return {files, dirs, complete};
}
