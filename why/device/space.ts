// この端末: everything this OS holds here, largest first, and what can be
// done with each (why/device/storage in the app). In a browser what it holds
// is its copy of the repos, and what why keeps of itself for the Prompt (kept:
// the Prompt runs on it, so it is said apart and never freed); each repo the Remote has all of can go now, one
// with changes not sent yet goes once they are sent, and without a Remote
// nothing goes. A repo that goes stays on the Remote and comes back when
// it is opened.

import {core, isNative, readCapacity, type Freed, type Item, type Space} from '../api/host.ts';
import {flush, holdHome, look} from '../shipto/lifecycle.ts';
import {HOME_KEYS, syncHome} from '../shipto/settings.ts';
import {reloadState, settingName} from '../home/state.ts';
import {store} from '../repo/repos.ts';
import {t, tn} from '../text/i18n.ts';

/** `open`: repos a Prompt has open in this page (the app knows its own); `fresh`: every figure measured now, not as
 *  last measured (what a page draws at once, then asks for afresh when `kept` says it may be older than now). */
export async function readSpace(open: string[] = [], fresh = false): Promise<Space> {
  // Desktop's core combines native and page owners. In a browser use the intrinsic storage
  // decision first: signing in (or fixing an unsendable file) is still necessary after a
  // Prompt stops. free() separately checks the current owners at the actual mutation.
  const s = await core<Space>('space', isNative ? {fresh, open} : {fresh});
  if (isNative) return s;
  // The page knows which repos its Prompts use. A hold covers the repo, its tool output,
  // environment and caches, never unrelated rows sharing its display name.
  const held = new Set(open);
  const items: Item[] = s.items.map(i =>
    i.room !== 'Keep' && held.has(i.what) && /^(repo|derived|env|cache):/.test(i.id)
      ? {...i, room: 'Keep', why: t('Locked by an active Prompt')} : i);
  // What why keeps of itself for the Prompt (its index, the translator, the hot programs): the why every Prompt runs on,
  // so it is kept, not freed (issue #46), here and in Free all alike; the app keeps its own the same (why/device/storage/).
  // Read from why's own module only when asked: the Prompt's machine is no part of a page that only lists what is kept.
  const webroot = await (await import('../prompt/userland.ts')).keptWebroot();
  if (webroot.files) items.push({id: 'why', what: 'why', detail: tn('{n} file reserved for Prompt', '{n} files reserved for Prompt', webroot.files), allocated: webroot.bytes,
    room: 'Keep', why: t('Required for Prompt execution; cannot be removed')});
  items.sort((a, b) => b.allocated - a.allocated || a.what.localeCompare(b.what));
  const c = await readCapacity();
  // The browser's figure for this OS holds more than what is listed (its own keeping of them): that more is a row of
  // its own, last, so the rows add up to the total said over them; a figure under them is theirs.
  const listed = items.reduce((n, i) => n + i.allocated, 0);
  const counted = c?.app ?? listed;
  if (counted > listed) items.push({id: 'other', what: t('Other'), detail: t('Additional estimated browser storage usage'), allocated: counted - listed, room: 'Keep', why: ''});
  return {
    host_total: c?.total ?? 0, host_free: c?.free ?? 0, host: 'Estimated',
    allocated: Math.max(counted, listed),
    freeable: items.filter((i) => i.room !== 'Keep').reduce((n, i) => n + i.allocated, 0), items, kept: s.kept,
  };
}

/**
 * 空ける a repo turned off on the Remote: nothing can be sent to it now, so
 * the copy here goes only when it holds nothing the Remote lacks.
 */
export async function freeOff(name: string, held: () => string[] = () => []): Promise<void> {
  const r = await core<Freed>('free', {ids: [`repo:${name}`], open: held()});
  if (r.kept.length) throw new Error(r.kept[0][1]);
  store.changedOutside(name, 'space');
  await look();
}

/**
 * This device's copies taken off as one leaves a computer others use, before signing out: every repo here goes as
 * 空ける takes it (sent first, and gone only once the Remote has all of it), and Home's settings that are the person's
 * (the profile, the TODO, the dotfiles), sent first, go once they are what the Remote has (home/agree.rs leave). Nothing the
 * Remote lacks goes: what stays is returned, each by its name with why. The Prompts that have a repo open are the
 * caller's to stop first (a browser's core does not know them). Home's settings are agreed no more from here on
 * (lifecycle.ts holdHome): the caller lifts that (releaseHome) once it stays signed in, or signing out does.
 */
export async function takeOff(held: () => string[] = () => []): Promise<[string, string][]> {
  const repos = await store.names();
  const freed = repos.length ? await free(repos.map((r) => `repo:${r}`), held) : null;
  const kept = (freed?.kept ?? []).map(([id, why]): [string, string] => [id.replace(/^repo:/, ''), why]);
  await holdHome();
  for (const key of HOME_KEYS) {
    await syncHome(key).catch(() => {});
    if (!await core<boolean>('home_leave', {key})) kept.push([settingName(key), t('Not yet synced to Remote')]);
  }
  await reloadState([...HOME_KEYS, 'sync']);
  return kept;
}

/** 空ける these; each repo is sent first and goes only once the Remote has all of it. */
export async function free(ids: string[], held: () => string[] = () => []): Promise<Freed> {
  await flush();
  // why is never among them (readSpace keeps it); asked for all the same, it stays.
  const result = await core<Freed>('free', {ids: ids.filter((id) => id !== 'why'), open: held()});
  // Whatever went is no longer here for Forge, File and Home either.
  for (const id of result.removed) if (id.startsWith('repo:')) store.changedOutside(id.slice(5), 'space');
  await look();
  return result;
}
