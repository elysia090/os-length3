import {h} from '../../ui/dom.ts';
import {ago} from '../../../text/format.ts';
import {t, tn} from '../../../text/i18n.ts';
import {errorText} from '../../../api/errors.ts';
import {every} from '../../../api/runs.ts';
import * as account from '../../../shipto/connection.ts';
import {ledger, ledgerRow} from '../kit/ledger.ts';
import {openMenu} from '../kit/menu.ts';
import {button} from '../kit/remote-parts.ts';
import {joining} from './device-page.ts';

/** How long a device let in takes at most to come for its session: one of its asks (every 5 s, why/shipto/remote/people/auth.ts) and a little more. */
const COMES = 7000;

/** The devices signed in, each with when it was last used; any other than this one is signed out from here, and another let in by its code. */
export function devices(): HTMLElement[] {
  const {element, head, under, rows} = ledger();
  let count = 0;
  const draw = async () => {
    try {
      const list = await account.devices();
      count = list.length;
      head.textContent = tn('{n} device', '{n} devices', count);
      under.textContent = t('Signed in to this account');
      rows.replaceChildren(...list.map((d) => {
        const name = account.deviceWord(d.userAgent), out = d.current ? h('span', {class: 'ledger-end muted'}, t('This device')) : button(t('Sign out'));
        if (!d.current) {
          out.setAttribute('aria-label', t('Sign out {name}', {name}));
          out.addEventListener('click', () => openMenu(out, t('Sign out'), []).ask({says: [t('It is signed out at once. What is on it stays there.')], verb: t('Sign out'), act: async () => { await account.endDevice(d); await draw(); }}));
        }
        return ledgerRow(name, out, t('Last used {when}', {when: ago(Date.parse(d.updatedAt))}));
      }));
    } catch (e) { rows.replaceChildren(h('p', {class: 'failed', role: 'alert'}, errorText(e))); }
  };
  void draw();
  const body = h('div', {class: 'lines'}), slip = h('section', {class: 'slip', 'aria-labelledby': 'join-title'}, h('h3', {id: 'join-title'}, t('Another device')), body);
  const begin = () => joining(body, '', (words) => {
    const more = button(t('Let in another'));
    more.addEventListener('click', begin);
    body.replaceChildren(h('p', {role: 'status'}, words), h('div', {class: 'keys'}, more));
    // Let in, it takes its session at its next ask: the list is read until it is there.
    const had = count, until = performance.now() + COMES;
    const looking = every(1000, async () => { await draw(); if (count > had || performance.now() > until) looking.stop(); }, {alive: () => slip.isConnected});
  });
  begin();
  return [element, h('div', {class: 'ledger-beside'}, slip)];
}
