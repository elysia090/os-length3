import {h} from '../../ui/dom.ts';
import {ago} from '../../../text/format.ts';
import {isNative} from '../../../api/host.ts';
import {t, tn} from '../../../text/i18n.ts';
import {errorText} from '../../../api/errors.ts';
import {every} from '../../../api/runs.ts';
import type {Scope} from '../../../api/ssh-scope.ts';
import {connection, deviceWord} from '../../../shipto/connection.ts';
import * as told from '../../../shipto/ssh.ts';
import * as ssh from '../../../ssh/host.ts';
import {copying} from '../kit/common.ts';
import {openMenu} from '../kit/menu.ts';

const whom = (s: Scope) => (s === 'network' ? t('From devices on the same network') : t('From this device only'));

/**
 * SSH into a repo's Prompt: on for this device in the app, and every other device of the account that takes it. Where a
 * device is reached never leaves it. Turned off here, the other device stops taking connections within seconds.
 */
export function sshSlip(): HTMLElement {
  const slip = h('section', {class: 'slip', 'aria-labelledby': 'ssh-title', hidden: ''}), body = h('div', {class: 'lines'});
  slip.append(h('h3', {id: 'ssh-title'}, 'SSH'), body);
  let drawn = '';
  const paint = async () => {
    if (!connection()) { slip.hidden = true; return; }
    const [list, here] = await Promise.all([told.listening().catch(() => null), ssh.here().catch(() => null)]);
    if (!list || slip.querySelector('[aria-expanded="true"]')) return;
    const state = JSON.stringify([list, here]);
    if (state === drawn) return;
    drawn = state;
    const again = () => void paint(), others = list.filter((l) => !(isNative && l.current));
    body.replaceChildren(...(isNative && here ? [mine(here, again)] : []), ...others.map((l) => other(l, again)),
      ...(isNative || others.length ? [] : [h('p', {}, t('In the app, a device can let you in to its Prompts over SSH.'))]));
    slip.hidden = false;
  };
  void paint().then(() => every(15_000, paint, {alive: () => slip.isConnected, restsWhenAway: true}));
  return slip;
}

/** On or off with its name; what it does failing is said under it. */
function line(name: string, on: boolean, act: (sw: HTMLButtonElement) => Promise<unknown> | void, again: () => void, under: (Node | string)[]): HTMLElement {
  const sw = h('button', {type: 'button', class: 'switch', role: 'switch', 'aria-checked': String(on), 'aria-label': t('SSH on {device}', {device: name})}) as HTMLButtonElement, failed = h('p', {class: 'failed', role: 'alert'});
  sw.addEventListener('click', async () => {
    failed.textContent = '';
    const done = act(sw);
    if (!done) return;
    sw.disabled = true;
    sw.setAttribute('aria-checked', String(!on));
    try { await done; again(); } catch (e) { sw.setAttribute('aria-checked', String(on)); failed.textContent = errorText(e); }
    sw.disabled = false;
  });
  return h('div', {class: 'ssh-device'}, h('div', {class: 'line'}, h('b', {class: 'line-name'}, name), h('span', {class: 'line-said'}, sw)), ...under.map((x) => typeof x === 'string' ? h('p', {}, x) : x), failed);
}

const other = (l: told.Listening, again: () => void) => line(deviceWord(l.agent), true, () => told.turnOff(l.device), again,
  [whom(l.scope), h('p', {class: 'muted'}, told.quiet(l) ? t('Not heard from since {when}', {when: ago(l.seen)}) : t('On since {when}', {when: ago(l.since)}))]);

function mine(m: ssh.Here, again: () => void): HTMLElement {
  const copied = (words: string) => { const b = h('button', {type: 'button', class: 'leads mono copied-line'}, words); copying(b, words); return h('p', {}, b); };
  const to = (scope: Scope) => ssh.setHere(true, scope).then(again);
  const choose = h('button', {type: 'button', class: 'leads', 'aria-haspopup': 'menu', 'aria-expanded': 'false'}, whom(m.scope)) as HTMLButtonElement;
  const scopes = (at: HTMLElement) => openMenu(at, t('Who may connect'), (['device', 'network'] as const).map((scope) => ({word: whom(scope), checked: m.on && scope === m.scope, deed: scope, go: () => void to(scope)})));
  choose.addEventListener('click', () => scopes(choose));
  // Going on, who may connect is chosen first; going off needs no choice.
  return line(t('This device'), m.on, (sw) => m.on ? ssh.setHere(false) : void scopes(sw), again, [
    ...(m.on ? [h('p', {}, choose), ...m.destinations.map(copied), ...(m.fingerprint ? [h('p', {class: 'muted'}, t('The host key ssh shows the first time')), copied(m.fingerprint)] : []),
      ...(m.scope === 'network' ? [h('p', {class: 'muted'}, ssh.lan(m).join(', ') || t('This device has no address on a network now.'))] : [])] : []),
    h('p', {class: 'muted'}, tn('{n} key is let in (.authorized_keys)', '{n} keys are let in (.authorized_keys)', m.keys))]);
}
