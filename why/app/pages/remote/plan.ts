import {h} from '../../ui/dom.ts';
import {currentLang, t} from '../../../text/i18n.ts';
import {errorText} from '../../../api/errors.ts';
import {isNative} from '../../../api/host.ts';
import {plan as readPlan, planView, priceWords, TERMS, type PaidTier, type Plan, type TierCard} from '../../../shipto/plan.ts';
import {ledger, ledgerRow} from '../kit/ledger.ts';
import {button, pressing} from '../kit/remote-parts.ts';
import {wayOut} from '../../ui/way-out.ts';
import {stripeTrip} from './stripe.ts';

/** The plan this account is on, what it uses of it, and beside that the others to change to. The Remote decides it; this shows it. */
export function planPage(): HTMLElement[] {
  const {element, head, under, rows} = ledger(), tiers = h('div', {class: 'ledger-beside', role: 'list', 'aria-label': t('Plans')});
  const failed = h('p', {class: 'failed', role: 'alert'}), trip = stripeTrip(() => { if (element.isConnected) void paint(); });
  element.append(h('div', {class: 'ledger-foot'}, trip.told, failed));
  /** The one whose payment is being asked about: it stays as it is while it is. */
  let paying: PaidTier | null = null;
  const paint = async () => {
    let p: Plan;
    try { p = await readPlan(); } catch (e) { failed.textContent = errorText(e); return; }
    if (p.plan === 'none') { head.textContent = t('Everything'); under.textContent = t('This Remote has no plans, and no limits.'); return; }
    trip.heard(p);
    if (paying && p.plan === 'free') return;
    paying = null;
    draw(p);
  };
  const draw = (p: Plan) => {
    const v = planView(p, Date.now(), currentLang());
    failed.textContent = '';
    head.textContent = v.title;
    under.textContent = v.line;
    rows.replaceChildren(...v.meters.map((m) => { const r = ledgerRow(m.label, m.of === null ? m.used : t('{used} of {of}', {used: m.used, of: m.of}), m.over ? t('More than the plan keeps. What is there stays.') : '', m.share); r.classList.toggle('over', m.over); return r; }),
      ...(v.note ? [h('p', {}, v.note)] : []));
    const manage = v.action ? button(v.action.label) : null, at = tiers.scrollTop;
    manage?.addEventListener('click', () => void pressing(manage, failed, () => trip.go(p, 'portal')));
    tiers.replaceChildren(...v.tiers.map((c) => tier(p, c, c.current ? manage : null)));
    if (manage && !manage.isConnected) tiers.append(h('div', {class: 'keys'}, manage));
    tiers.scrollTop = at;
  };
  const tier = (p: Plan, c: TierCard, manage: HTMLButtonElement | null): HTMLElement => {
    const why = h('p', {class: 'failed', role: 'alert'}), does = manage ?? (c.deed && c.tier !== 'free' ? button(c.deed.label) : null);
    const slip = h('section', {class: 'slip tier', role: 'listitem', 'data-tier': c.tier, 'aria-label': c.name}, h('div', {class: 'line'}, h('b', {class: 'line-name'}, c.name), h('span', {class: 'line-said'}, c.current ? t('Yours') : c.price ?? '')));
    const plain = [...c.keeps.map((k) => h('p', {class: 'muted'}, k)), ...(c.over ? [h('p', {}, t('You keep more than this. What is there stays.'))] : []), why, ...(does ? [h('div', {class: 'keys'}, does)] : [])];
    slip.append(...plain);
    if (does && !manage && c.tier !== 'free') {
      const to = c.tier;
      does.addEventListener('click', () => {
        // Paying already, Stripe shows what the change costs and asks; free, what is bought is said here first.
        if ((p.tier ?? 'free') !== 'free') { void pressing(does, why, () => trip.go(p, 'portal', to)); return; }
        paying = to;
        const go = button(t('Go on to pay')), no = wayOut(button(t('Cancel'))), price = p.tiers?.find((x) => x.tier === to)?.price;
        const ask = [h('p', {}, price ? priceWords(price, currentLang()) : t('The price is shown before you pay.')), ...TERMS(to).map((x) => h('p', {class: 'muted'}, x)),
          h('p', {class: 'muted'}, isNative ? t('You pay on Stripe’s page, in your browser.') : t('You pay on Stripe’s page, and come back here.')), why, h('div', {class: 'keys'}, go, no)];
        const back = () => { paying = null; for (const n of ask) n.remove(); slip.append(...plain); };
        for (const n of plain) n.remove();
        slip.append(...ask);
        slip.scrollIntoView({block: 'nearest'});
        go.focus({preventScroll: true});
        no.addEventListener('click', () => { back(); does.focus({preventScroll: true}); });
        go.addEventListener('click', () => void pressing(go, why, async () => { await trip.go(p, 'checkout', to); back(); }));
      });
    }
    return slip;
  };
  void paint();
  const back = () => { if (!element.isConnected) { document.removeEventListener('visibilitychange', back); removeEventListener('focus', back); } else if (!document.hidden) void paint(); };
  document.addEventListener('visibilitychange', back);
  addEventListener('focus', back);
  return [element, tiers];
}
