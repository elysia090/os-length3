import {keepNear} from '../../ui/near.ts';
import {pageVeil} from '../../ui/page-veil.ts';
import {h} from '../../ui/dom.ts';
import {currentLang, LANGS, setLang, t} from '../../../text/i18n.ts';
import {mark} from '../../ui/icons.ts';
import {connection, myName, signOut} from '../../../shipto/connection.ts';
import {onState, setState} from '../../../home/state.ts';
import {initials, type Profile} from '../../../home/profile.ts';
import {answers, choosePart, SETTLE} from '../kit/common.ts';
import {errorText} from '../../../api/errors.ts';
import {takeOff} from '../../../device/space.ts';
import {releaseHome} from '../../../shipto/lifecycle.ts';
import {allSessions, heldPromptRepos, stopPrompt} from '../bench/prompt/sessions.ts';
import type {Context} from '../kit/context.ts';

/** The person's name as written on Home; none written there, the one signed in with (the Remote's), as Home says it. */
function shownName(written: string): HTMLElement {
  const b = h('b', {}, written || t('No name'));
  if (!written) void myName().then((n) => { if (n) b.textContent = n; }, () => {});
  return b;
}

/** The pages a setting opens. */
type Page = 'home' | 'remote';

// The person's own icon at the foot of the rail: their initials, or a head
// and shoulders before there is a name. Touching it brings out what is the
// person's own, in groups (the profile, the account, the language), and
// nothing else: the places of the OS are the rail's, so the menu does not
// name them again. Signing out is here too, at the foot of the rail. The
// language shows the one in use;
// pressed, it opens into the list. It goes away
// on a press on the face again, a press outside, or Escape.

// It comes out by a press and by nothing else, as everything called up does: a pointer over the face brings nothing
// out and puts nothing away.

export class Me {
  readonly element: HTMLElement;
  private button: HTMLButtonElement;
  private pop: HTMLElement;
  private ctx: Context;
  private profile: () => Profile;
  private readonly fill: () => void;
  private borrowed: {anchor: HTMLElement; rail: HTMLElement} | null = null;
  /** The language list is open, in place of the language in use. */
  private choosing = false;

  constructor(ctx: Context, profile: () => Profile, actions: {editProfile(): void}) {
    this.ctx = ctx;
    this.profile = profile;
    this.button = h('button', {type: 'button', class: 'me', 'aria-haspopup': 'menu', 'aria-expanded': 'false', 'aria-controls': 'me-pop'}) as HTMLButtonElement;
    // `checked`: one of a choice (the language), on or off.
    const item = (label: string, run: (() => void) | null, checked?: boolean) => {
      const b = h('button', {type: 'button', class: 'pop-item', role: checked === undefined ? 'menuitem' : 'menuitemradio'}, label);
      if (checked !== undefined) b.setAttribute('aria-checked', String(checked));
      // The menu goes, and the keyboard back to the face it came from, unless what was chosen takes it on (a field to write in).
      if (run) b.addEventListener('click', () => { this.back(); run(); }); else b.setAttribute('disabled', '');
      return b;
    };
    const group = (title: string, ...items: HTMLElement[]) =>
      h('div', {class: 'pop-group', role: 'group', 'aria-label': title}, h('div', {class: 'pop-head muted small'}, title), ...items);
    // A part of a page brought into view.
    const to = (page: Page, part?: string) => () => {
      if (part) choosePart(page, part);
      this.ctx.go(page);
    };
    this.pop = h('div', {class: 'me-pop pop', id: 'me-pop', role: 'menu', 'aria-label': t('Me')});
    const fill = () => {
      const p = this.profile();
      const signedIn = connection() !== null;
      this.pop.replaceChildren(
        h('div', {class: 'me-who'}, this.face(), h('div', {class: 'me-name'},
          shownName(p.name || (p.handle ? `@${p.handle}` : '')),
          p.name && p.handle ? h('span', {class: 'muted small'}, `@${p.handle}`) : null)),
        // Each a word or two: the group says what it is about. The profile is read on Home, from the rail.
        group(t('Profile'),
          item(t('Edit profile'), () => actions.editProfile())),
        group(t('Account'), ...(signedIn
          ? [item(t('Sign-in'), to('remote', 'sign-in')), item(t('Devices'), to('remote', 'devices')), this.signingOut()]
          : [item(t('Sign in'), to('remote'))])),
        // The language is Home's setting, so why speaks the same one.
        group(t('Language'), ...(this.choosing
          ? LANGS.map((l) => item(l.name, () => { this.choosing = false; void setLang(l.id); void setState('lang', JSON.stringify(l.id)); }, l.id === currentLang()))
          : [now()])));
    };
    /** The language in use; pressed, the list in its place, the menu staying out. */
    const now = () => {
      const b = h('button', {type: 'button', class: 'pop-item', role: 'menuitem', 'aria-haspopup': 'true', 'aria-expanded': 'false'},
        LANGS.find((l) => l.id === currentLang())?.name ?? '', mark('down'));
      b.querySelector('svg')?.classList.add('pop-mark');
      b.addEventListener('click', () => {
        this.choosing = true;
        fill();
        this.pop.querySelector<HTMLElement>('.pop-item[aria-checked="true"]')?.focus();
      });
      return b;
    };
    this.fill = fill;
    this.element = h('div', {class: 'me-wrap'}, this.button, this.pop);
    this.paint();
    // The profile saved (on Home, or from another device): the face on the rail is the new one at once.
    onState((key) => { if (key === 'profile') this.paint(); });
    this.button.addEventListener('click', (event) => {
      if (this.isOpen) { this.close(); return; }
      fill();
      this.open(event.detail === 0);
    });
    this.element.addEventListener('keydown', (event) => {
      if (event.key === 'Escape') { this.back(); return; }
      if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
      const items = [...this.pop.querySelectorAll<HTMLElement>('.pop-item:not([disabled])')];
      if (!items.length) return;
      event.preventDefault();
      const at = items.indexOf(document.activeElement as HTMLElement);
      items[(at + (event.key === 'ArrowDown' ? 1 : items.length - 1)) % items.length].focus();
    });
    // (A press that just misses the menu is still the menu's: ui/near.ts.)
    keepNear(() => (this.isOpen ? this.pop : null));
    document.addEventListener('pointerdown', (event) => {
      if (!this.element.contains(event.target as Node) && !this.busy) this.close();
    });
    // Tab out of it puts it away, as a press outside does (a row redrawn in place has no next focus, and keeps it out).
    this.element.addEventListener('focusout', (event) => {
      const to = event.relatedTarget as Node | null;
      if (to && !this.element.contains(to) && !this.busy) this.close();
    });
  }


  /** Signing out is under way (what is here being taken off): the menu stays out until it has said how it went. */
  private busy = false;

  /**
   * Sign out, asked in its row first, since what stays is not seen from here: the repos, the TODO and the profile stay
   * in this browser, to go on with signed out; on a computer others use, Take them off goes first (space.ts takeOff:
   * only what the Remote has goes). What stays all the same is said, each with why, and Sign out still signs out.
   */
  private signingOut(): HTMLElement {
    const out = h('button', {type: 'button', class: 'pop-item', role: 'menuitem'}, t('Sign out')) as HTMLButtonElement;
    out.addEventListener('click', () => {
      const error = h('p', {class: 'error small', role: 'alert'});
      const off = h('button', {type: 'button', class: 'button small-button'}, t('Remove from device')) as HTMLButtonElement;
      const yes = h('button', {type: 'button', class: 'button small-button primary'}, t('Sign out')) as HTMLButtonElement;
      const no = h('button', {type: 'button', class: 'button small-button'}, t('Cancel')) as HTMLButtonElement;
      no.addEventListener('click', () => this.back());
      const said = h('div', {class: 'pop-said'}, h('p', {class: 'muted small'}, t('Repos, TODOs, and profile remain in this browser.')),
        h('p', {class: 'muted small'}, t('On shared computers, clear local data on exit. Data is saved on Remote and restores upon sign-in.')));
      const ask = h('div', {class: 'pop-ask', role: 'group', 'aria-label': t('Sign out')}, said, error, answers(off, yes));
      const shown = performance.now();
      // A deed under the pointer holds still a moment (a double press is one), and one at a time.
      const run = async (f: () => Promise<boolean>) => {
        if (performance.now() - shown < SETTLE || this.busy) return;
        this.busy = true;
        off.disabled = yes.disabled = true;
        error.textContent = '';
        let gone = false;
        try { gone = await f(); } catch (e) { error.textContent = errorText(e); } finally { this.busy = false; off.disabled = yes.disabled = false; }
        if (gone) this.back(); else if (!ask.contains(document.activeElement)) yes.focus();
      };
      yes.addEventListener('click', () => void run(async () => { await signOut(); return true; }));
      off.addEventListener('click', () => void run(async () => {
        off.textContent = t('Removing from device…');
        // A Prompt holds its repo open: stopped first, as one leaving stops what they started.
        try {
          await Promise.all([...new Set(allSessions().map(([repo]) => repo))].map((repo) => stopPrompt(repo)));
          const kept = await takeOff(heldPromptRepos);
          if (!kept.length) { await signOut(); return true; }
          // What could not go stays, said with why: signed out, it would be there to whoever uses this browser next.
          said.replaceChildren(...kept.map(([what, why]) => h('p', {class: 'small'}, t('{what} retained: {why}', {what, why}))),
            h('p', {class: 'muted small'}, t('If you sign out, local data remains accessible to subsequent browser users.')));
          off.replaceWith(no);
          return false;
        } finally {
          // Signed out, or staying signed in with what was kept: Home's settings are agreed again as they change.
          off.textContent = t('Remove from device');
          releaseHome();
        }
      }));
      out.replaceWith(ask);
      yes.focus();
    });
    return out;
  }

  get isOpen() { return this.element.classList.contains('open'); }

  /** The person's initials, or a head and shoulders before there is a name. */
  private face(): Node {
    const text = initials(this.profile());
    return text ? h('span', {class: 'me-initials'}, text) : mark('person');
  }

  /** Redraw the icon from the profile. */
  paint() {
    this.button.replaceChildren(this.face());
    this.button.setAttribute('aria-label', t('Me'));
    this.pop.setAttribute('aria-label', t('Me'));
  }

  /** The page under the menu, out of focus while it is out, as under File's tree (ui/page-veil.ts): it is called up from the rail, in front of the world. */
  private readonly veil = pageVeil('thin');

  private open(focus: boolean) {
    this.veil.out(true);
    this.element.classList.add('open');
    this.button.setAttribute('aria-expanded', 'true');
    if (focus) this.pop.querySelector<HTMLElement>('.pop-item')?.focus();
  }

  openFrom(anchor: HTMLElement) {
    if (this.isOpen) this.close();
    const rail = this.element.parentElement;
    if (!rail) return;
    this.borrowed = {anchor, rail};
    this.element.setAttribute('data-called-from-places', '');
    document.body.append(this.element);
    this.fill();
    this.open(true);
  }

  private back() {
    const to = this.borrowed?.anchor ?? this.button;
    this.close();
    if (to.isConnected && !to.closest('[hidden], [inert]')) to.focus({preventScroll: true});
  }

  /** A page transition only dismisses the account panel that was called from its Places key. */
  leavePlaces() {
    if (this.borrowed && !this.busy) this.close();
  }

  close() {
    this.veil.out(false);
    this.choosing = false;
    this.element.classList.remove('open');
    this.button.setAttribute('aria-expanded', 'false');
    if (this.borrowed) {
      const {rail} = this.borrowed; this.borrowed = null;
      this.element.removeAttribute('data-called-from-places');
      rail.append(this.element);
    }
  }
}
