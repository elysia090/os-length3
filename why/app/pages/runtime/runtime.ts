import {h, arrowKeys} from '../../ui/dom.ts';
import {t} from '../../../text/i18n.ts';
import {deskSearch, placeTabs} from '../kit/places.ts';
import type {Context} from '../kit/context.ts';
import {agentKeyPage} from './agent-part.ts';
import {desktopApp} from './desktop-app.ts';
import {dotfilesPage} from './dotfiles.ts';
import {environment} from './environment.ts';
import {running} from './running.ts';
import {sshSlip} from './ssh.ts';
import {storage} from './storage.ts';
import {systemConsole} from './system-console.ts';

const PARTS = ['storage', 'environments', 'dotfiles', 'agent'] as const;
type Part = typeof PARTS[number];
const WORD: Record<Part, () => string> = {storage: () => t('Storage'), environments: () => t('Environments'), dotfiles: () => t('Dotfiles'), agent: () => t('Agent')};
const LAST = 'why.runtime.part';

/** Runtime: what this device holds and runs. Its parts down the folder, and the one in hand beside them. */
export function runtime(ctx: Context): Node[] {
  const index = h('nav', {class: 'place-index', 'aria-label': 'Runtime'}), room = h('section', {class: 'place-room room file-sheet'});
  const work = h('div', {class: 'runtime-work'}, h('h1', {class: 'sr-only'}, 'Runtime'), h('div', {class: 'place-frame'}, index, room));
  placeTabs(work, 'runtime', (id) => void ctx.go(id), {find: deskSearch(ctx)});
  const draw: Record<Part, () => Node[]> = {
    storage: () => { const held = storage(ctx); return [held.element, h('div', {class: 'ledger-beside'}, running(ctx), held.away)]; },
    environments: () => [environment(), h('div', {class: 'ledger-beside'}, sshSlip(), desktopApp()), ...[systemConsole()].filter((x) => x !== null)],
    dotfiles: () => dotfilesPage(),
    agent: () => [agentKeyPage()],
  };
  const keys = new Map(PARTS.map((part) => {
    const key = h('button', {type: 'button', class: 'index-row'}, h('span', {class: 'index-word'}, WORD[part]()));
    key.addEventListener('click', () => show(part));
    return [part, key];
  }));
  index.append(h('p', {class: 'index-name'}, h('span', {class: 'index-word'}, t('This device'))), ...keys.values());
  arrowKeys(index, '.index-row');
  const show = (part: Part) => {
    for (const [p, key] of keys) key.setAttribute('aria-current', String(p === part));
    room.dataset.holds = part;
    room.replaceChildren(...draw[part]());
    try { localStorage.setItem(LAST, part); } catch { /* a convenience */ }
    ctx.holds([part], ([to]) => show(partOf(to)));
  };
  const partOf = (said: string | null | undefined) => PARTS.find((p) => p === said) ?? 'storage';
  let last: string | null = null;
  try { last = localStorage.getItem(LAST); } catch { /* the first, then */ }
  show(partOf(ctx.wanted()?.[0] ?? last));
  return [work];
}
