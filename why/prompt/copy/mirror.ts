// A repo's copy in a shell of the page: laid in as it starts, and kept with what is saved elsewhere. Binary files and
// files over the read limit stay where they are.
import {readRepoImage, repoPath} from '../../api/repo-view.ts';
import {onChange, store, type Change} from '../../repo/repos.ts';
import {writeLeftBack} from './write-back.ts';

/** A repo's files as its Prompt starts with them, after what an earlier page left to be written back. */
export async function snapshot(repo: string) {
  await writeLeftBack();
  return readRepoImage(repo, {
    tree: path => store.tree(repo, path),
    bytes: path => store.bytes(repo, path).catch(() => null),
  });
}

/** A file or directory saved in the shell's copy (`what`: its bytes, 'dir', or null for gone). */
export interface Put { type: 'put'; path: string; what: Uint8Array | 'dir' | null }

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
