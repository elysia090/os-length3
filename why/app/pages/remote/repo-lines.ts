import {bytes} from '../../../text/format.ts';
import {t, tn} from '../../../text/i18n.ts';
import {store, validName} from '../../../repo/repos.ts';
import {bring, forget, look, remoteAll, remoteOnly, repoState, type RepoSync} from '../../../shipto/lifecycle.ts';
import {connection, turnOn} from '../../../shipto/connection.ts';
import * as servers from '../../../shipto/servers.ts';
import {free} from '../../../device/space.ts';
import type {Freed} from '../../../api/host.ts';
import {errorText} from '../../../api/errors.ts';
import {heldPromptRepos, promptHolds, repoPromptGuard} from '../prompt/sessions.ts';
import {Taken} from '../kit/name-in.ts';
import type {Menu, MenuLine} from '../kit/menu.ts';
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
  /** Listed on the Remote's own page: what the Remote does with it is offered too. */
  remote?: boolean;
}

/** Where a repo stands, in words. */
export function syncWord(s: RepoSync | undefined): string {
  if (!s) return '';
  if (s.where === 'local') return t('Only on this device');
  if (s.where === 'off') return t('Not kept on the Remote');
  if (s.where === 'waits') return t('Waiting for room on the Remote');
  if (s.where === 'sending') return t('Sending…');
  if (s.where === 'offline') {
    const not = s.changed ? tn('{n} change not sent yet', '{n} changes not sent yet', s.changed) : t('Not sent yet');
    return s.error ? `${not}: ${s.error}` : not;
  }
  return s.unsynced.length ? tn('{n} file is not sent', '{n} files are not sent', s.unsynced.length) : t('Also on the Remote');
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
    ...(there && !w.remote ? [{word: t('See on the Remote'), deed: 'remote', go: () => void ctx.go('remote', ['repos', repo])}] : []),
    ...(there && w.remote && !there.off ? [{word: t('Show in…'), deed: 'show', stay: true, go: (menu: Menu) => void showIn(ctx, repo, menu)}] : []),
    ...(there?.off ? [{word: t('Keep on the Remote again'), deed: 'on', stay: true, go: slowly(async () => { await turnOn(repo); await look(); })}] : []),
    ...(there && w.remote && here && !there.off ? [{word: t('Take off the Remote'), deed: 'off', stay: true, go: (menu: Menu) =>
      askOff({repo, kind: 'off', here, put: menu.hold, back: () => menu.close(true), done: () => { menu.close(true); w.changed(); }})}] : []),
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

/** The servers one is in, those the repo is shown in ticked: pressed, it is shown there, or no longer. */
async function showIn(ctx: Context, repo: string, menu: Menu) {
  let now: servers.RepoSeen | undefined, mine: servers.Server[];
  try { [mine, now] = await Promise.all([servers.servers(), servers.seenAll().then((all) => all.find((x) => x.name === repo))]); } catch (e) { menu.say(errorText(e)); return; }
  if (!menu.element.isConnected || !now) return;
  let seen: servers.RepoSeen = now;
  const draw = (at?: string) => {
    menu.show([...mine.map((s) => ({word: s.name, ticked: seen.servers.some((x) => x.id === s.id), deed: s.id, stay: true, go: async () => {
      const ids = new Set(seen.servers.map((x) => x.id));
      if (!ids.delete(s.id)) ids.add(s.id);
      try { seen = await seenIn(seen, [...ids]); draw(s.id); } catch (e) { menu.say(errorText(e)); }
    }})), {word: t('New server…'), deed: 'new-server', apart: !!mine.length, go: () => void ctx.go('server', ['new'])}]);
    if (at) menu.element.querySelector<HTMLElement>(`[data-deed="${CSS.escape(at)}"]`)?.focus({preventScroll: true});
  };
  draw();
}

/** The repo `now` is, shown in the servers `ids` from now on. */
function seenIn(now: servers.RepoSeen, ids: string[]): Promise<servers.RepoSeen> {
  // Public as a server it leaves: no longer public. Public otherwise: kept so, with the new list.
  return now.seen === 'everyone' && !(now.asServer && !ids.includes(now.asServer))
    ? servers.setSeen(now.name, 'everyone', {servers: ids, as: now.asServer ?? 'me'})
    : servers.setSeen(now.name, ids.length ? 'servers' : 'private', ids.length ? {servers: ids} : {});
}
