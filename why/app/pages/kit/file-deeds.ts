import {t} from '../../../text/i18n.ts';
import {isIssues, ISSUES, plainPath, store} from '../../../repo/repos.ts';
import {DraftMoveError, openDrafts} from './open-drafts.ts';
import {Taken} from './name-in.ts';

/** A path in a repo joined under a folder of it ('' for its top). */
export const joined = (dir: string, name: string) => (dir ? `${dir}/${name}` : name);
/** A path in a repo as its folder and its name. */
export const split = (path: string) => (path.includes('/') ? [path.slice(0, path.lastIndexOf('/')), path.slice(path.lastIndexOf('/') + 1)] : ['', path]);

/**
 * `written` as a path of `repo` a file can go to (its folders are made for it), put plainly; thrown if it is no path or
 * something is there already. `from` is where it is now, if it is somewhere.
 */
export async function freePath(repo: string, written: string, from?: string): Promise<string> {
  const to = written.replace(/^\/+|\/+$/g, '');
  if (!plainPath(to)) throw new Error(t('Paths joined by "/", segments cannot start with "."'));
  // Its issues' place at a repo's top is the OS's (repos.ts ISSUES): nothing of a person's is made or moved there.
  if (isIssues(to)) throw new Error(t('"{name}" is where the repo\'s issues are kept', {name: ISSUES}));
  const [folder, name] = split(to);
  if (to !== from && (await store.tree(repo, folder).catch(() => [])).some((x) => x.name === name)) throw new Taken(to);
  return to;
}

/** The one safe path move for tools that act on the user's editable files. */
export async function moveFile(repo: string, from: string, to: string) {
  try { await openDrafts.move(repo, from, to, () => store.move(repo, from, to)); }
  catch (err) {
    if (err instanceof DraftMoveError) throw new Error(t('Could not save {path}. Nothing was moved.', {path: err.path}));
    throw err;
  }
}

/**
 * A new file made at once in `into` of `repo`, named as nothing yet is there: untitled, with the ending of `like` (the
 * file it is made beside: none if it has none, or it is the terminal, ''; a note's, beside nothing). Its path in the repo.
 */
export async function untitled(repo: string, into: string, like?: string): Promise<string> {
  const names = new Set((await store.tree(repo, into).catch(() => [])).map((x) => x.name));
  const end = like === undefined ? '.md' : /\.[^.]+$/.exec(like)?.[0] ?? '';
  let n = `untitled${end}`;
  for (let i = 2; names.has(n); i++) n = `untitled-${i}${end}`;
  await store.add(repo, into, n, '');
  return joined(into, n);
}

/** `path` of `repo` taken away, a folder with all in it. What comes back puts every file where it was. */
export async function takeAway(repo: string, path: string, dir: boolean): Promise<() => Promise<void>> {
  const files: [string, Uint8Array][] = [], dirs: string[] = [];
  const hold = async (at: string, folder: boolean): Promise<void> => {
    if (!folder) { files.push([at, await store.bytes(repo, at)]); return; }
    dirs.push(at);
    for (const e of await store.tree(repo, at)) await hold(joined(at, e.name), e.kind === 'dir');
  };
  await hold(path, dir);
  await store.remove(repo, path);
  return async () => {
    for (const at of dirs) await store.mkdir(repo, at);
    for (const [at, bytes] of files) await store.put(repo, at, bytes);
  };
}
