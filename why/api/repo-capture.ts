import type {Answer} from './abi.ts';
import {readRepoImage, unbase64, type Entry, type RepoImage} from '../repo/view.ts';

/** A local version, comparable only within the issuing Core Worker's current volume and environment. Not a launch permit. */
export interface RepoViewRevision {
  authority: string;
  generation: number;
  kind: 'committed' | 'volatile';
}
export type CapturedRepoView = RepoImage & {revision: RepoViewRevision};

/** The caller supplies one serial Core view, and checks its authority again before any result leaves the Worker. */
export async function captureRepoView(repo: string, revision: RepoViewRevision,
  ask: (name: 'repo_tree' | 'repo_bytes', args: {repo: string; path: string}) => Answer,
  unchanged: () => Promise<boolean>): Promise<CapturedRepoView> {
  const image = await readRepoImage(repo, {
    tree(path) {
      const a = ask('repo_tree', {repo, path});
      if ('error' in a) throw new Error(a.error);
      return a.ok as Entry[];
    },
    bytes(path, size) {
      const a = ask('repo_bytes', {repo, path});
      if ('error' in a) return null;
      if (typeof a.ok !== 'string' || a.ok.length !== Math.ceil(size / 3) * 4) {
        throw new Error('A repository file changed size while it was copied');
      }
      const bytes = unbase64(a.ok);
      if (bytes.length !== size) throw new Error('A repository file changed size while it was copied');
      return bytes;
    },
  });
  if (!await unchanged()) throw new Error('The local repository changed while it was copied');
  return {...image, revision};
}
