import {heldPromptRepos, repoPromptGuard} from '../prompt/sessions.ts';
import {h} from '../../ui/dom.ts';
import {wayOut} from '../../ui/way-out.ts';
import {t} from '../../../text/i18n.ts';
import {flush, look, remoteAll} from '../../../shipto/lifecycle.ts';
import * as account from '../../../shipto/connection.ts';
import {freeOff} from '../../../device/space.ts';
import {SETTLE} from '../kit/common.ts';
import {pressing} from '../kit/remote-parts.ts';
import {errorText} from '../../../api/errors.ts';

// A repo turned off on the Remote (kept there 30 days), or deleted there for good: what will be lost is said first, its
// name is written out, then a passkey confirms it. One way of asking, on the repo's slip wherever the repo is listed.

export type Deed = 'off' | 'discard' | 'delete';

export interface OffAsk {
  repo: string;
  kind: Deed;
  /** With a copy on this device. */
  here: boolean;
  /** Lays what is asked where the repo's slip is. */
  put(label: string, nodes: Node[], focus: HTMLElement): void;
  /** Not now. */
  back(): void;
  done(): unknown;
  /** A passkey was made on the way. */
  keyed?(): void;
  /** What is here of a deleted repo goes, once the Remote has it off. */
  after?(): Promise<void>;
  check?(): void;
}

/** What will happen, and the deed (`typed`: its name as written). */
interface What { verb: string; says: string[]; act(typed: string): Promise<unknown> }
function what({repo, kind, here, after}: OffAsk, check: () => void): What {
  if (kind === 'off') return {verb: t('Turn off'), says: [t('Kept on the Remote for 30 days. Turning it on brings it back at once.')], act: (typed) => account.turnOff(repo, typed)};
  if (kind === 'discard') return {verb: t('Delete'), says: [t('Deletes {repo} and its history from the Remote. It cannot be undone.', {repo}), ...(here ? [t('The copy here goes too.')] : [])],
    // The copy here first: one holding what the Remote lacks is kept, and nothing is deleted.
    act: async (typed) => { if (here) await freeOff(repo, heldPromptRepos); check(); await account.discard(repo, typed); }};
  // What is not on the Remote yet is sent, then it is turned off there, then what is here goes.
  return {verb: t('Delete'), says: [t('Deletes {repo} here and on the Remote, which keeps it for 30 days.', {repo})],
    act: async (typed) => { await flush(); check(); await account.turnOff(repo, typed); await after?.(); }};
}

/** Whether `kind` is done to `repo` as the Remote was last read. */
export const doneTo = (repo: string, kind: Deed): boolean => {
  const now = remoteAll().find((r) => r.name === repo);
  return !!(kind === 'discard' ? !now : now?.offAt);
};

const line = (words: string) => h('p', {class: 'menu-said'}, words);

export function askOff(o: OffAsk) {
  const check = o.check ?? (o.here && o.kind !== 'off' ? repoPromptGuard(o.repo).check : () => {});
  const asked = what(o, check);
  if (account.deedsHere()) void confirm(o, asked, check); else inTheBrowser(o, asked, check);
}

const keys = (verb: string) => {
  const go = h('button', {type: 'button', class: 'key gone'}, verb) as HTMLButtonElement;
  const no = wayOut(h('button', {type: 'button', class: 'key'}, t('Cancel')) as HTMLButtonElement);
  return {go, no, row: h('div', {class: 'menu-keys'}, go, no)};
};

/** Its name written out, then a passkey; an account with none makes one there and then. */
async function confirm(o: OffAsk, {verb, says, act}: What, check: () => void) {
  const {go, no, row} = keys(verb), error = h('p', {class: 'menu-said error', role: 'alert'});
  const name = h('input', {class: 'slip-in', 'aria-label': t('Repo name'), placeholder: o.repo, autocomplete: 'off', autocapitalize: 'off', spellcheck: 'false'}) as HTMLInputElement;
  let none: boolean | null = null;
  const shown = performance.now();
  no.addEventListener('click', o.back);
  go.addEventListener('click', () => {
    if (performance.now() - shown < SETTLE) return;
    void pressing(go, error, async () => {
      if (name.value !== o.repo) { name.focus(); throw new Error(t('Write “{repo}” to go on.', {repo: o.repo})); }
      check();
      none ??= (await account.passkeys())?.length === 0;
      // Made once: pressed again after the passkey step was stopped, the passkey made is the one used.
      if (none) { await account.addPasskey(); none = false; o.keyed?.(); }
      check();
      await act(name.value);
      await look();
      await o.done();
    });
  });
  name.addEventListener('keydown', (e) => { if (e.key === 'Enter' && !e.isComposing) { e.preventDefault(); go.click(); } });
  o.put(`${verb} ${o.repo}`, [...says.map(line), line(t('Write “{repo}” to go on.', {repo: o.repo})), name, error, row], name);
}

/**
 * In the app a passkey is the browser's: what will happen is said here and asked there. The window come back to, what
 * the Remote holds is read again; the deed done there, what is here follows it.
 */
function inTheBrowser(o: OffAsk, {verb, says}: What, check: () => void) {
  const {go, no, row} = keys(t('Continue in the browser')), error = h('p', {class: 'menu-said error', role: 'alert'}), lead = line(t('Your browser asks for the passkey.'));
  go.classList.remove('gone');
  const came = async () => {
    if (!row.isConnected) { removeEventListener('focus', came); return; }
    await look().catch(() => {});
    if (!row.isConnected || !doneTo(o.repo, o.kind)) return;
    removeEventListener('focus', came);
    try { if (o.kind === 'delete') await o.after?.(); await o.done(); } catch (e) { error.textContent = errorText(e); }
  };
  no.addEventListener('click', () => { removeEventListener('focus', came); o.back(); });
  go.addEventListener('click', () => void pressing(go, error, async () => {
    check();
    await account.askBrowser(o.kind === 'delete' ? 'off' : o.kind, o.repo);
    addEventListener('focus', came);
    lead.textContent = t('Finish in the browser, then come back.');
    go.textContent = t('Open it again');
  }));
  o.put(`${verb} ${o.repo}`, [...says.map(line), lead, error, row], go);
}
