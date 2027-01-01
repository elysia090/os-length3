import {h} from '../../ui/dom.ts';
import {currentLang, LANGS, setLang, t} from '../../../text/i18n.ts';
import {LIMITS, normalize, parse, type Profile} from '../../../home/profile.ts';
import {connection, myName, rename, signOut} from '../../../shipto/connection.ts';
import {getState, onState, setState} from '../../../home/state.ts';
import * as inbox from '../../../shipto/inbox.ts';
import {homeIsHeld, releaseHome} from '../../../shipto/lifecycle.ts';
import {takeOff} from '../../../device/space.ts';
import {errorText} from '../../../api/errors.ts';
import {nudge} from '../../ui/motion.ts';
import {whole} from '../../ui/whole.ts';
import {allSessions, heldPromptRepos, stopPrompt} from '../prompt/sessions.ts';
import {moreKey, type Menu, type MenuLine} from '../kit/menu.ts';
import {nameIn, writeName} from '../kit/name-in.ts';
import {written} from '../kit/written.ts';
import type {Context} from '../kit/context.ts';

/** The profile as it stands (Home's state). */
export const currentProfile = (): Profile => parse(getState('profile'));

/** Where the account's name and username are kept as last heard, for the session they were heard in. */
const ACCOUNT_KEY = 'why.account';
const accountOf = () => { const c = connection(); return c ? c.user || c.session : ''; };
/** Home drawn again, or the OS opened again, says them at once. */
function knownAccount(): {name: string; user: string} {
  const who = accountOf();
  try {
    const k = JSON.parse(localStorage.getItem(ACCOUNT_KEY) ?? 'null') as {who?: string; name?: string; user?: string} | null;
    if (who && k?.who === who) return {name: String(k.name ?? ''), user: String(k.user ?? '')};
  } catch { /* none kept */ }
  return {name: '', user: ''};
}
function keepAccount(a: {name: string; user: string}) {
  const who = accountOf();
  try { if (who) localStorage.setItem(ACCOUNT_KEY, JSON.stringify({who, ...a})); } catch { /* said again next time */ }
}

/**
 * The person's name, the largest of the index, written where it is read. What is the person's own (their username, how this device
 * signs in, the language) is on its slip.
 */
export function person(ctx: Context): HTMLElement {
  const name = h('h1', {id: 'profile-name', class: 'person-name', role: 'textbox', 'aria-label': t('Your name'), 'data-placeholder': t('Your name')});
  const said = h('p', {class: 'person-said', role: 'alert'});
  const element = h('div', {class: 'index-name large has-more person'}, name, said);
  let account = knownAccount();
  /** The username stands in where no name is written; pressed, the line is empty to write one. */
  let standsIn = false;
  const writing = () => document.activeElement === name;
  // The largest word of the index as long as it has the room; else as large as every other place's name.
  const fit = () => { element.classList.add('large'); element.classList.toggle('large', name.scrollWidth <= name.clientWidth + 1); };
  const room = new ResizeObserver(() => { if (element.isConnected) fit(); else room.disconnect(); });
  const user = () => account.user || currentProfile().handle;
  const paint = () => {
    const called = currentProfile().name || account.name;
    standsIn = !called && !!user();
    name.textContent = called || (user() ? `@${user()}` : '');
    said.textContent = '';
    fit();
  };
  const keep = async (next: Partial<Profile>) => {
    const {profile, error} = normalize({...currentProfile(), ...next});
    if (error) throw new Error(t('2 to 31 small letters, digits, . _ or -'));
    // A username is changed on the Remote first: taken, nothing is kept.
    if (next.handle !== undefined && connection()) {
      account.user = profile.handle = await inbox.changeUsername(profile.handle);
      keepAccount(account);
    }
    await setState('profile', JSON.stringify(profile));
    if (next.name !== undefined) {
      account.name = profile.name;
      keepAccount(account);
      if (connection()) await rename(profile.name);
    }
  };
  paint();
  written(name, {most: LIMITS.name, begun: () => { if (standsIn) { name.textContent = ''; standsIn = false; } }, kept: (text) => {
    if (!text) { paint(); return; }
    void keep({name: text}).then(paint, (e: unknown) => { said.textContent = `${t('Not saved.')} ${errorText(e)}`; nudge(name); });
  }});
  name.addEventListener('blur', () => { if (!name.textContent) paint(); });
  name.addEventListener('input', fit);
  room.observe(element);
  // Signed in, one person, one name: none written here yet, it is the one signed in with.
  void whole(Promise.all([myName().catch(() => ''), inbox.myUsername().catch(() => '')])).then(([called, handle]) => {
    account = {name: called || account.name, user: handle || account.user};
    keepAccount(account);
    if (!writing()) paint();
    // Onto the profile as it is now, signed in still, and not while it is being taken off this device.
    const now = currentProfile();
    if (handle && handle !== now.handle && connection() && !homeIsHeld()) void setState('profile', JSON.stringify({...now, handle})).catch(() => {});
  });
  const to = (part: string) => () => void ctx.go('remote', [part]);
  const renameUser = (menu: Menu) => {
    const at = h('p', {class: 'menu-said'}), why = h('p', {class: 'menu-said error', role: 'alert'});
    const field = nameIn(user(), {label: t('Username'), keep: async (handle) => { await keep({handle}); menu.close(true); },
      back: () => menu.close(true), refused: (reason) => { why.textContent = reason ?? ''; }});
    at.append('@', field);
    menu.hold(t('Username'), [at, why, h('p', {class: 'menu-said'}, t('Others find you by it.'))], field.querySelector<HTMLElement>('.name-in'));
    writeName(field);
  };
  const lines = (): MenuLine[] => [
    ...(user() ? [{word: `@${user()}`, deed: 'username', stay: true, go: renameUser}] : []),
    ...(connection() ? [{word: t('Sign-in'), deed: 'sign-in', go: to('sign-in')}, {word: t('Devices'), deed: 'devices', go: to('devices')}, {word: t('Remote'), deed: 'remote', go: to('repos')}]
      : [{word: t('Sign in'), deed: 'sign-in', go: () => void ctx.go('remote')}]),
    {word: LANGS.find((l) => l.id === currentLang())?.name ?? t('Language'), deed: 'language', apart: true, stay: true, go: (menu) => menu.show(LANGS.map((l) => ({
      word: l.name, checked: l.id === currentLang(), go: () => { void setLang(l.id); void setState('lang', JSON.stringify(l.id)); }})))},
    ...(connection() ? [{word: t('Sign out'), deed: 'sign-out', apart: true, stay: true, go: askOut}] : []),
  ];
  name.after(moreKey(element, t('you'), lines, name));
  const stop = onState((key, outside) => {
    if (key !== 'profile' || !outside) return;
    if (!element.isConnected) { stop(); return; }
    if (!writing()) paint();
  });
  return element;
}

/** Signing out, asked first: what is here stays in this browser unless it is taken off too, where the Remote has it. */
function askOut(menu: Menu) {
  menu.ask({
    says: [t('Your repos and to-dos stay in this browser.'), t('On a computer others use, take them off too. The Remote has them.')],
    verb: t('Sign out'), gone: false, act: signOut,
    other: {verb: t('Take off and sign out'), act: async () => {
      // A Prompt holds its repo open: stopped first, as one leaving stops what they started.
      try {
        await Promise.all([...new Set(allSessions().map(([repo]) => repo))].map((repo) => stopPrompt(repo)));
        const kept = await takeOff(heldPromptRepos);
        if (kept.length) throw new Error(kept.map(([what, why]) => t('{what} stays: {why}', {what, why})).join('\n'));
        await signOut();
      } finally { releaseHome(); }
    }},
  });
}
