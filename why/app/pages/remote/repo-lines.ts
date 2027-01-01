import {bytes} from '../../../text/format.ts';
import {t} from '../../../text/i18n.ts';
import {store, validName} from '../../../repo/repos.ts';
import {bring, forget, remoteAll, remoteOnly, repoState} from '../../../shipto/lifecycle.ts';
import {connection} from '../../../shipto/connection.ts';
import {free} from '../../../device/space.ts';
import type {Freed} from '../../../api/host.ts';
import {errorText} from '../../../api/errors.ts';
import {heldPromptRepos, promptHolds, repoPromptGuard} from '../prompt/sessions.ts';
import {Taken} from '../kit/name-in.ts';
import type {Menu, MenuLine} from '../kit/menu.ts';
import {openRepoPlace} from './repos.ts';
import {askOff} from './repo-off.ts';
import type {Context} from '../kit/context.ts';

export interface RepoLinesWays {
  /** Whether a copy of it is on this device. */
  here: boolean;
  /** Its name begins to be written over where it stands; absent, the place offers no renaming. */
  rename?(keep: (name: string) => Promise<void>): void;
  /** Something of it changed: the place draws itself again. */
  changed(receipt?: Freed): void;
  size?: number;
  open?: boolean;
}

/** Why a repo cannot be called `name`: thrown, to be said where it is written. */
export async function freeName(name: string) {
  if (!validName(name)) throw new Error(t('Letters, digits, . _ and - only'));
  if ((await store.names()).includes(name) || remoteOnly().some((r) => r.name === name)) throw new Taken(name);
}

/** The copy here let go, the Remote keeping it: what it lacks is sent first. */
export async function freeRepo(repo: string): Promise<Freed> {
  const guard = repoPromptGuard(repo);
  await guard.release();
  const receipt = await free([`repo:${repo}`], heldPromptRepos);
  if (receipt.kept.length && !receipt.removed.length) throw new Error(receipt.kept[0][1]);
  return receipt;
}

/** What can be done with a repo, the same wherever it is listed. */
export function repoLines(ctx: Context, repo: string, w: RepoLinesWays): MenuLine[] {
  const {here} = w, signedIn = !!connection(), state = repoState(repo);
  const listed = remoteAll().find((r) => r.name === repo);
  const there = signedIn && (listed || !here || state?.agreed) ? {off: !!listed?.offAt || state?.where === 'off'} : null;
  const busy = promptHolds(repo) === 'busy' ? t('Its Prompt is running something.') : null;
  /** Done on the slip, which stays until it is, and says why if it is not. */
  const slowly = (act: () => Promise<Freed | void>) => async (menu: Menu) => {
    menu.element.setAttribute('aria-busy', 'true');
    try { const receipt = await act(); menu.close(true); w.changed(receipt ?? undefined); }
    catch (e) { menu.say(errorText(e)); }
    finally { menu.element.removeAttribute('aria-busy'); }
  };
  const deleteHere = async () => {
    await repoPromptGuard(repo).release(true);
    await store.deleteRepo(repo, heldPromptRepos());
    forget(repo);
  };
  const {rename} = w;
  return [
    ...(w.open === false ? [] : [{word: t('Open'), deed: 'open', stay: !here, go: here ? () => ctx.openRepo(repo) : slowly(async () => { await bring(repo); ctx.openRepo(repo); })}]),
    ...(!here ? [{word: t('Bring here'), deed: 'fetch', stay: true, go: slowly(() => bring(repo))}] : []),
    ...(there ? [{word: t('See on the Remote'), deed: 'remote', go: () => openRepoPlace(ctx, repo)}] : []),
    ...(here && there && !there.off ? [{word: t('Free {size}', {size: bytes(w.size ?? listed?.bytes ?? 0)}), deed: 'free', stay: true, held: busy, go: slowly(() => freeRepo(repo))}] : []),
    // The Remote knows a repo by its name: only one that is on this device alone takes another.
    ...(here && !there && rename ? [{word: t('Rename'), deed: 'rename', held: busy, go: () => rename(async (name) => {
      await freeName(name);
      await repoPromptGuard(repo).release(true);
      await store.renameRepo(repo, name, heldPromptRepos());
      forget(repo);
      w.changed();
    })}] : []),
    {word: t('Delete'), deed: 'delete', gone: true, stay: true, held: busy, go: (menu: Menu) => {
      const done = () => { menu.close(true); w.changed(); };
      if (there) askOff({repo, kind: there.off ? 'discard' : 'delete', here, put: menu.hold, back: () => menu.close(true), done, after: async () => { if (here) await deleteHere(); }});
      else menu.ask({says: [t('Deletes {repo} and everything in it. There is no other copy.', {repo})], verb: t('Delete'), act: async () => { await deleteHere(); w.changed(); }});
    }},
  ];
}
