// Home's state: the profile, the TODO list and Forge's band. They are files in the OS's data directory
// (<data>/home/<key>.json), kept by the core: the same files `why todo` reads and writes, in the app or in
// a browser's own. Reads are served from memory, filled at start and again whenever the window comes back
// (or another tab of this browser wrote), so a change made with why shows up.

import {core} from '../api/host.ts';
import {home, onElsewhere} from '../api/client.ts';
import {t} from '../text/i18n.ts';
import {errorText} from '../api/errors.ts';

// `remote` is which Remote this device talks to and as whom; `sync` is,
// for each repo and setting, the version on the Remote this copy came from;
// `lang` is the language the OS speaks here (text/i18n.ts), why included.
// `network` is which repos' Prompts may reach the network here (the app only; never sent).
// `trusted` is the dotfiles this device runs, as taken here (never sent, never set: home/dotfiles.ts).
export type Key = 'profile' | 'todo' | 'band' | 'remote' | 'sync' | 'lang' | 'dotfiles' | 'network' | 'trusted';
const KEYS: readonly Key[] = ['profile', 'todo', 'band', 'remote', 'sync', 'lang', 'dotfiles', 'network', 'trusted'];
/** Where a browser (and the app's webview) kept each before they were the core's files. */
const STORAGE: Record<Key, string> = {profile: 'why.os.profile', todo: 'why.os.todo', band: 'why.os.band',
  remote: 'why.os.remote', sync: 'why.os.sync', lang: 'why.os.lang.setting', dotfiles: 'why.os.dotfiles', network: 'why.os.network',
  trusted: 'why.os.trusted'};

// The editor can show a draft, but only the core's acknowledged value is a
// setting other work may act on. A late answer cannot replace a newer one.
interface Kept { json: string | null; write: number }
interface Draft { json: string; shown: boolean; legacy?: true; saving?: boolean }
const cache = new Map<Key, Kept>();
const drafts = new Map<Key, Draft>();
let writes = 0;

// What a person writes on Home (the profile, the TODO, the band) is said kept the moment it is written, and the core
// keeps it a moment later: a page closed or loaded again between the two lost it (written, Enter, reload: gone). So
// each is also written at once where a page can write at once, its own storage, until the core has it, and given
// to the core at the next start before anything is read. Only these three: nothing of a sign-in, of what a device
// runs or of what it may reach is ever kept by a page.
const HELD: readonly Key[] = ['profile', 'todo', 'band'];
const UNKEPT = 'why.os.unkept.';
function held(key: Key): string | null {
  if (!HELD.includes(key)) return null;
  try { return localStorage.getItem(UNKEPT + key); } catch { return null; }
}
function hold(key: Key, json: string) {
  if (!HELD.includes(key)) return;
  try { localStorage.setItem(UNKEPT + key, json); } catch { /* a page with no storage keeps what the core keeps */ }
}
/** `json` is the core's now: let go, unless it was set again meanwhile (that one is still on its way). */
function release(key: Key, json: string) {
  try { if (localStorage.getItem(UNKEPT + key) === json) localStorage.removeItem(UNKEPT + key); } catch { /* nothing was held */ }
}

/** What the browser kept for `key`; storage it refuses (a private window) kept nothing. */
function local(key: Key): string | null {
  try { return localStorage.getItem(STORAGE[key]); } catch { return null; }
}

// A file that could not be read is not one that is absent: it is not
// written over (by a person, the Remote or the move below) until a later
// read succeeds, so nothing in it is lost to a passing failure.
const unread = new Map<Key, string>();
/** Each setting that could not be read here, and why. */
export const unreadable = (): ReadonlyMap<Key, string> => unread;
/** A setting as a person knows it. */
export const settingName = (key: Key): string => ({profile: t('Profile'), todo: 'TODO', band: t('The band'), remote: t('Sign-in'),
  sync: t('Repo status'), lang: t('Language'), dotfiles: t('Dotfiles'), network: t('Network'), trusted: t('Dotfiles active in this environment')})[key];

/** Keep a failed migration readable only for Home's editable drafts. Never
 * activate settings, trust, or credentials from an unconfirmed page copy. */
function unconfirmed(key: Key, draft: Draft, error: unknown) {
  if (!cache.has(key)) unread.set(key, errorText(error));
  if (!HELD.includes(key)) return;
  try { JSON.parse(draft.json); draft.shown = true; drafts.set(key, draft); }
  catch { /* preserve invalid bytes, not a broken view */ }
}

/** A saved edit, including one recovered from a page's journal, has the same
 * acknowledgement rule. A newer draft may still be waiting behind it. */
async function keep(key: Key, json: string, draft?: Draft): Promise<void> {
  const write = ++writes;
  if (draft) draft.saving = true;
  try { await core('state_set', {key, json}); }
  finally { if (draft) draft.saving = false; }
  if (draft && drafts.get(key) === draft) {
    drafts.delete(key);
    release(key, json);
  }
  if (write < (cache.get(key)?.write ?? 0)) return;
  cache.set(key, {json, write});
  unread.delete(key);
  for (const fn of [...listeners]) fn(key, false);
}

/** Read every key (or these) into memory; a value only the page's storage had is moved to its file once. */
export async function loadState(keys: readonly Key[] = KEYS): Promise<void> {
  for (const key of keys) {
    let value: string | null;
    // Only replay the saved journal, never a live write or a conflicting
    // in-memory draft. A volatile draft stays visible for an explicit retry.
    let draft = drafts.get(key);
    if (draft?.saving) continue;
    const waiting = held(key);
    if (waiting !== null && (!draft || draft.legacy || draft.json === waiting)) {
      if (!draft || draft.legacy) { draft = {json:waiting, shown:false}; drafts.set(key, draft); }
      try { await keep(key, waiting, draft); }
      catch (e) { if (drafts.get(key) === draft) unconfirmed(key, draft, e); }
      // An acknowledged draft is already known. Nothing older can replace a refused one.
      continue;
    }
    const before = cache.get(key)?.write ?? 0;
    const afterWrite = () => (cache.get(key)?.write ?? 0) !== before;
    try { value = await core<string | null>('state_get', {key}); } catch (e) {
      if (!afterWrite()) unread.set(key, errorText(e));
      continue;
    }
    if (afterWrite()) continue;
    unread.delete(key);
    // A page never imports permissions to run dotfiles or to select a Remote.
    const old = key === 'trusted' || key === 'remote' ? null : local(key);
    const arrived = drafts.get(key);
    if (value === null && old !== null && (!arrived || arrived.legacy)) {
      try {
        value = await core<string>('state_set', {key, json: old, ifAbsent: true});
      } catch (e) {
        if (!drafts.has(key) || drafts.get(key)?.legacy)
          unconfirmed(key, {json:local(key) ?? old, shown:false, legacy:true}, e);
        continue; // Still readable here, but not acknowledged as durably moved.
      }
      // Another tab may have updated either side during the migration. A failed
      // cleanup can leave an extra copy, but cannot invalidate a durable write.
      if (value === old && local(key) === old) {
        try { localStorage.removeItem(STORAGE[key]); } catch { /* both copies remain */ }
      }
    }
    // None yet (a device from before it was kept): what this device ran until now is what it trusts, so the core
    // is asked to keep that first (why/home/dotfiles.rs keep_trust), and it is read as it kept it.
    if (key === 'trusted' && value === null) {
      try { await core('dotfiles_in_effect', {}); value = await core<string | null>('state_get', {key}); } catch { /* none run, then */ }
    }
    if (afterWrite()) continue;
    cache.set(key, {json:value, write:before});
    if (drafts.get(key)?.legacy) drafts.delete(key);
  }
}

/** What is known to have been kept; undefined if it has not been read or acknowledged. */
export const getKeptState = (key: Key): string | null | undefined => cache.get(key)?.json;
/** What this page displays, including its latest unsaved editable draft. */
export const getState = (key: Key): string | null => {
  const draft = drafts.get(key);
  return draft?.shown ? draft.json : getKeptState(key) ?? null;
};
/** This page still owns a draft that has not been acknowledged. */
export const stateUnkept = (key: Key): boolean => drafts.has(key);

/** Each listener hears a confirmed local save or a value read from elsewhere. */
const listeners = new Set<(key: Key, outside: boolean) => void>();
/** Hear each key set here (or by another tab of this browser); returns how to stop. */
export function onState(fn: (key: Key, outside: boolean) => void): () => void { listeners.add(fn); return () => listeners.delete(fn); }

/**
 * Read these keys again, as another writer left them, and tell each listener of a key that moved: nothing
 * here is decided from (or written back over) a value that has moved.
 */
export async function reloadState(keys: readonly Key[] = KEYS): Promise<void> {
  const was = new Map(keys.map((k) => [k, getState(k)]));
  await loadState(keys);
  for (const key of keys) if (getState(key) !== was.get(key)) for (const fn of [...listeners]) fn(key, true);
}
// Another tab of this browser wrote Home's state through its core.
onElsewhere((paths) => { if (paths.some((p) => p.startsWith(`${home()}/home/`))) void reloadState(); });

/** Store `json` for `key`; rejects with the reason when it could not be kept. */
export async function setState(key: Key, json: string): Promise<void> {
  const why = unread.get(key);
  if (why !== undefined) throw new Error(t('Could not read {what}; not overwritten ({why})', {what: settingName(key), why}));
  const draft = HELD.includes(key) ? {json, shown:true} : undefined;
  if (draft) {
    drafts.set(key, draft);
    hold(key, json);
  }
  await keep(key, json, draft);
}
