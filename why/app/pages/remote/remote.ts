import {h, arrowKeys} from '../../ui/dom.ts';
import {t} from '../../../text/i18n.ts';
import * as account from '../../../shipto/connection.ts';
import type {Context} from '../kit/context.ts';
import {deskSearch, placeTabs} from '../kit/places.ts';
import {signInBox, signInLead, signInPlace} from '../kit/sign-in.ts';
import {devices} from './devices.ts';
import {planPage} from './plan.ts';
import {repos} from './repos.ts';
import {passkeyOffer, signInPage} from './sign-in.ts';

const PARTS = ['repos', 'sign-in', 'devices', 'plan'] as const;
type Part = typeof PARTS[number];
const WORD: Record<Part, () => string> = {repos: () => t('Repos'), 'sign-in': () => t('Sign-in'), devices: () => t('Devices'), plan: () => t('Plan')};

/** Remote: where one's repos are kept as well, and who one is there. Signed out, the ways in stand in their place. */
export function remote(ctx: Context): Node[] {
  const index = h('nav', {class: 'place-index', 'aria-label': t('Remote')}), room = h('section', {class: 'place-room room file-sheet'});
  const work = h('div', {class: 'remote-work'}, h('h1', {class: 'sr-only'}, t('Remote')), h('div', {class: 'place-frame'}, index, room));
  placeTabs(work, 'remote', (id) => void ctx.go(id), {find: deskSearch(ctx)});
  const draw: Record<Part, (at?: string) => Node[]> = {
    repos: (name) => [repos(ctx, name), h('div', {class: 'ledger-beside'}, passkeyOffer())],
    'sign-in': () => [signInPage(ctx)], devices, plan: planPage,
  };
  const keys = new Map(PARTS.map((part) => {
    const key = h('button', {type: 'button', class: 'index-row'}, h('span', {class: 'index-word'}, WORD[part]()));
    key.addEventListener('click', () => show(part));
    return [part, key];
  }));
  arrowKeys(index, '.index-row');
  const partOf = (said: string | null | undefined) => PARTS.find((p) => p === said) ?? 'repos';
  const show = (part: Part, at?: string) => {
    for (const [p, key] of keys) key.setAttribute('aria-current', String(p === part));
    room.dataset.holds = part;
    room.replaceChildren(...draw[part](at));
    ctx.holds([part, ...(at ? [at] : [])], ([p, name]) => show(partOf(p), name ?? undefined));
  };
  let shown: boolean | null = null;
  const paint = () => {
    const signedIn = !!account.connection();
    if (signedIn === shown) return;
    shown = signedIn;
    if (signedIn) { const at = ctx.wanted(); index.replaceChildren(h('p', {class: 'index-name'}, h('span', {class: 'index-word'}, t('Remote'))), ...keys.values()); show(partOf(at?.[0]), at?.[1]); return; }
    index.replaceChildren();
    delete room.dataset.holds;
    room.replaceChildren(signInPlace(t('Sign in'), ...signInLead(t('Your repos are then kept on the Remote too, reach your other devices, and can be shown to others.')), signInBox(paint)));
  };
  paint();
  const stop = account.onConnection(() => { if (room.isConnected) paint(); else stop(); });
  return [work];
}
