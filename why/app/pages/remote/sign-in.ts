import {h} from '../../ui/dom.ts';
import {ago} from '../../../text/format.ts';
import {t, tn} from '../../../text/i18n.ts';
import {errorText} from '../../../api/errors.ts';
import {coalesced, every} from '../../../api/runs.ts';
import * as account from '../../../shipto/connection.ts';
import * as inbox from '../../../shipto/inbox.ts';
import {plan as readPlan} from '../../../shipto/plan.ts';
import {copying} from '../kit/common.ts';
import type {Context} from '../kit/context.ts';
import {ledger, ledgerRow} from '../kit/ledger.ts';
import {openMenu} from '../kit/menu.ts';
import {goToPlan, planRefused, planSaid} from '../kit/plan-gate.ts';
import {atSignIn, button, pressing} from '../kit/remote-parts.ts';

const group = (word: string) => h('h3', {class: 'ledger-group'}, word);

/** How this account is entered (its passkeys, and the providers it is known to), and the names it is found by. */
export function signInPage(ctx: Context): HTMLElement {
  const add = button(account.deedsHere() ? t('Add a passkey') : t('Add a passkey in the browser')), said = h('p', {class: 'ledger-said', role: 'status'}), failed = h('p', {class: 'failed', role: 'alert'});
  const {element, head, under, rows} = ledger(add, said, failed);
  const again = coalesced(async () => {
    const ways = await account.about();
    if (ways.enter) { head.textContent = t('By a link'); under.textContent = t('You came in by the link you were given, for 24 hours.'); add.hidden = true; return; }
    const [keys, linked, me] = await Promise.all([account.passkeys(), account.linked(), inbox.me().catch(() => null)]);
    const name = me ? inbox.shown(inbox.username(me)) : '';
    head.textContent = name ? `@${name}` : t('Sign-in');
    under.textContent = keys.length ? tn('{n} passkey opens this account', '{n} passkeys open this account', keys.length) : t('Without a passkey, only a provider opens this account.');
    /** What takes a way in away: asked, as it is made anew rather than put back. */
    const removes = (word: string, name: string, says: string, act: () => Promise<unknown>) => {
      const b = button(word);
      b.setAttribute('aria-label', `${word} ${name}`);
      b.addEventListener('click', () => openMenu(b, word, []).ask({says: [says], verb: word, act: async () => { await act(); await again(); }}));
      return b;
    };
    const have = new Set(linked.map((a) => a.providerId)), known = (id: string) => account.PROVIDER_NAME[id as account.Provider] ?? id;
    rows.replaceChildren(
      ...(keys.length ? [group(t('Passkeys'))] : []), ...keys.map((k) => ledgerRow(k.name || t('Passkey'), removes(t('Remove'), k.name || t('Passkey'), t('This passkey no longer opens your account. You can add one again.'), () => account.removePasskey(k.id)),
        `${t('Made {when}', {when: ago(Date.parse(k.createdAt))})}${k.backedUp ? `, ${t('and on your other devices')}` : ''}`)),
      group(t('Providers')), ...linked.map((a) => ledgerRow(known(a.providerId), linked.length > 1 ? removes(t('Unlink'), known(a.providerId), t('{name} no longer opens your account. You can link it again.', {name: known(a.providerId)}), () => account.unlink(a.providerId)) : null,
        `${t('Since {when}', {when: ago(Date.parse(a.createdAt))})}${linked.length > 1 ? '' : `, ${t('and the only one, so it stays')}`}`)),
      ...ways.providers.filter((p) => !have.has(p)).map((p) => {
        const b = button(t('Link'));
        b.setAttribute('aria-label', t('Link {name}', {name: known(p)}));
        b.addEventListener('click', () => void pressing(b, failed, () => account.deedsHere() ? account.link(p) : atSignIn(said, again)));
        return ledgerRow(known(p), b, t('Not linked'));
      }),
      ...(me ? [group(t('Names')), ...me.addresses.map((a) => ledgerRow(inbox.shown(a.address), null, a.lapsed ? h('p', {class: 'failed'}, t('Its domain no longer points to this Remote.')) : t('People write to you here'))), ownDomain(ctx, again)] : []));
  });
  add.addEventListener('click', () => void pressing(add, failed, async () => { if (account.deedsHere()) await account.addPasskey(); else await atSignIn(said, again); }));
  const read = () => void again().catch((e: unknown) => { failed.textContent = errorText(e); });
  read();
  // Added beside the repos, one may come here before it is.
  const off = account.onPasskey(() => { if (element.isConnected) read(); else off(); });
  return element;
}

/** A name on one's own domain: written whole, the record to put in its DNS is shown, looked for, and the name is one's own once it is there. */
function ownDomain(ctx: Context, claimed: () => unknown): HTMLElement {
  const field = h('input', {class: 'line-in', placeholder: t('name@example.org'), 'aria-label': t('A name on your own domain'), autocapitalize: 'off', spellcheck: 'false', maxlength: '285'}) as HTMLInputElement;
  const under = h('div', {class: 'own-record', role: 'status'});
  const plan = () => goToPlan(ctx);
  void readPlan().then((p) => { if (p.plan === 'free') under.replaceChildren(planSaid({rule: 'domain', buy: !!p.buy}, plan)); }, () => {});
  const look = async () => {
    const typed = field.value.trim(), at = typed.lastIndexOf('@'), name = typed.slice(0, Math.max(0, at)), domain = typed.slice(at + 1);
    if (!domain) { under.replaceChildren(); return; }
    let r: Awaited<ReturnType<typeof inbox.domainRecord>>;
    try { r = await inbox.domainRecord(domain); } catch (e) { under.replaceChildren(h('p', {class: 'failed'}, errorText(e))); return; }
    // Written over meanwhile: this answer is of a domain no longer asked about.
    if (!field.isConnected || field.value.trim() !== typed) return;
    const copied = (word: string, value: string) => { const b = h('button', {type: 'button', class: 'leads mono copied-line'}, value); copying(b, value); return h('p', {}, h('span', {class: 'muted'}, `${word} `), b); };
    under.replaceChildren(h('p', {}, t('Put this record in the domain’s DNS. It is looked for while this is open.')), copied(t('Name'), r.name), copied(t('Type'), r.type), copied(t('Value'), r.value),
      h('p', {class: 'muted'}, !r.found ? t('Not there yet') : name ? t('Found') : t('Found. Write the name before the @.')));
    if (!r.found || !name) return;
    try { await inbox.claim(name, domain); looking?.stop(); await claimed(); } catch (e) { under.append(h('p', {class: 'failed'}, planRefused(e, plan) ?? errorText(e))); }
  };
  let looking: {stop(): void} | null = null;
  const begin = () => { void look(); looking?.stop(); looking = every(8000, look, {alive: () => field.isConnected && !!field.value.trim(), paced: true}); };
  field.addEventListener('change', begin);
  field.addEventListener('keydown', (e) => { if (e.key === 'Enter' && !e.isComposing) begin(); });
  return h('div', {class: 'ledger-row own-domain'}, field, under);
}

/** Just in by a provider, and no passkey yet: one is offered beside the repos, once. */
export function passkeyOffer(): HTMLElement {
  const slip = h('section', {class: 'slip', hidden: '', 'aria-labelledby': 'passkey-title'});
  if (!account.justSignedInHere() || !account.passkeysHere()) return slip;
  const away = () => { account.passkeyOfferDone(); slip.hidden = true; };
  void account.passkeys().then((list) => {
    if (list.length) { account.passkeyOfferDone(); return; }
    const failed = h('p', {class: 'failed', role: 'alert'}), add = button(t('Add a passkey')), later = button(t('Later'));
    later.addEventListener('click', away);
    add.addEventListener('click', () => void pressing(add, failed, async () => {
      await account.addPasskey();
      account.passkeyOfferDone();
      slip.replaceChildren(h('h3', {id: 'passkey-title'}, t('Passkey')), h('p', {role: 'status'}, t('Added. Next time, it is all you need.')));
    }));
    slip.replaceChildren(h('h3', {id: 'passkey-title'}, t('Passkey')), h('p', {}, t('With one, you sign in without the provider, and can take a repo off the Remote.')), failed, h('div', {class: 'keys'}, add, later));
    slip.hidden = false;
  }, () => {});
  return slip;
}
