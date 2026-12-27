import {grant, granted} from '../../../home/network.ts';
import {h} from '../../ui/dom.ts';
import {bytes} from '../../../text/format.ts';
import type {Stopped} from '../../../api/host.ts';
import {t, tn} from '../../../text/i18n.ts';
import {allSessions, sessionIfAny, stopPrompt, watchPromptOwners, type Prompt, type PromptOwner} from '../bench/prompt/sessions.ts';
import {errorText} from '../../../api/errors.ts';
import {button} from './parts.ts';
import {wayOut} from '../../ui/way-out.ts';

// Runtime's Prompts are live rows: each has its own process count, memory, and actions.
const stoppedNow = new WeakSet<Prompt>();
const stopErrors = new WeakMap<Prompt, string>();
const asked = new WeakMap<HTMLElement, Prompt>();

/**
 * The network for a Prompt on the root, as a plain switch: a namespace cannot
 * be given a network once made, so turning it on asks, then stops the Prompt
 * (it has the network from its next start); turning it off stops it at once.
 */
function networkSwitch(repo: string, session: Prompt, row: () => HTMLElement): HTMLElement {
  const on = granted().includes(repo);
  const sw = h('button', {type: 'button', class: 'power plain', role: 'switch', 'aria-checked': String(on),
    'aria-label': on ? t('Disable network for {repo} Prompt', {repo}) : t('Enable network for {repo} Prompt', {repo})}, h('span', {class: 'knob'})) as HTMLButtonElement;
  const error = h('p', {class: 'error small', role: 'alert'});
  sw.addEventListener('click', () => {
    const el = row();
    if (el.querySelector('.prompt-network-ask')) return;
    if (on) { void grant(repo, false).then(() => stopPrompt(repo)).catch((e) => { error.textContent = errorText(e); }); return; }
    const no = wayOut(button(t('Cancel'))), yes = button(t('Grant access'), 'primary');
    const ask = h('div', {class: 'prompt-network-ask', role: 'group', 'aria-label': t('Enable network for {repo} Prompt', {repo})},
      h('p', {class: 'muted small'}, t('Network access applies on next launch; stopping instance now.')),
      h('div', {class: 'card-foot'}, no, h('span', {class: 'grow'}), yes));
    const back = () => { ask.remove(); sw.focus(); };
    no.addEventListener('click', back);
    yes.addEventListener('click', () => {
      if (yes.disabled) return;
      no.disabled = yes.disabled = true;
      void grant(repo, true).then(() => stopPrompt(repo)).catch((e) => { back(); error.textContent = errorText(e); });
    });
    asked.set(ask, session);
    el.append(ask);
    no.focus();
  });
  return h('div', {class: 'net-row'}, h('span', {class: 'muted small'}, t('Network')), sw, error);
}

/**
 * The Prompts running. `shown(n, any)` hears how many run and whether there is any to show (running, or stopped
 * here with what it gave back); `changed` hears when which repos have a Prompt running changes (one stopped,
 * started, or prepared), so what holds a repo is read again then, not at the next page.
 */
export function prompts(shown_: (running: number, any: boolean) => void = () => {}, changed: () => void = () => {}): HTMLElement {
  const list = h('div', {class: 'prompt-list', role: 'list', 'aria-label': t('Running Prompts')});
  const section = h('section', {class: 'section runtime-leaf prompts-part', 'aria-label': t('Running Prompts'), hidden: ''},
    h('h2', {class: 'runtime-lead'}, t('Running Prompts')), list);
  let had = '';
  // Each session is watched once, for as long as the page is shown.
  const watched = new Map<Prompt, () => void>();
  const watch = (s: Prompt) => { if (!watched.has(s)) watched.set(s, s.watch(paint)); };
  let first = true;
  const paint = () => {
    if (!first && !section.isConnected) { off(); for (const u of watched.values()) u(); watched.clear(); return; }
    first = false;
    // A starting owner already holds its repo. Give it the same Stop control as a running one.
    const entries = allSessions(), present = new Set(entries.map(([, s]) => s));
    for (const [s, unwatch] of watched) if (!present.has(s)) { unwatch(); watched.delete(s); }
    for (const [, s] of entries) watch(s);
    const shown = entries.filter(([, s]) => s.running || (s.begun && !s.ended) || s.stopped);
    section.hidden = !shown.length;
    const running = shown.filter(([, s]) => s.running).length;
    shown_(running, shown.length > 0);
    // One prepared is read again too: what it holds stays now because it runs, and says so.
    const now = shown.filter(([, s]) => !s.ended).map(([repo, s]) =>
      JSON.stringify([repo, s.running, s.preparing, s.stopping])).sort().join('\n');
    if (now !== had) { const before = had; had = now; if (before || now) changed(); }
    const ask = list.querySelector<HTMLElement>('.prompt-network-ask');
    if (ask && asked.get(ask)?.running) return;
    const active = list.contains(document.activeElement) ? document.activeElement as HTMLElement : null;
    const focus = active?.dataset.promptKey;
    list.replaceChildren(...shown.map(([repo, s]) => {
      const side = sideOf(repo, s);
      const distinct = !!sessionIfAny(repo, 'right') && !!sessionIfAny(repo);
      const name = distinctive(repo, side === 'agent' || distinct ? side : null);
      return !s.running && s.stopped ? stoppedRow(name, s, s.stopped) : runningRow(repo, side, name, s, paint);
    }));
    if (focus) list.querySelector<HTMLElement>(`[data-prompt-key="${CSS.escape(focus)}"]`)?.focus({preventScroll: true});
  };
  const off = watchPromptOwners(() => queueMicrotask(paint));
  paint();
  return section;
}

const sideOf = (repo: string, s: Prompt): PromptOwner => sessionIfAny(repo, 'agent') === s ? 'agent' : sessionIfAny(repo, 'right') === s ? 'right' : 'left';

const distinctive = (repo: string, side: PromptOwner | null) =>
  h('span', {class: 'prompt-row-name'}, repo, side ? h('span', {class: 'muted prompt-side'}, side === 'agent' ? t('Agent') : side === 'left' ? t('Left') : t('Right')) : null);

function stoppedRow(name: HTMLElement, s: Prompt, st: Stopped): HTMLElement {
  const now = !st.left && stoppedNow.delete(s);
  return h('div', {class: now ? 'prompt-row just-stopped' : 'prompt-row', role: 'listitem'},
    name, h('span', {class: 'muted prompt-facts'}, st.left ? tn('{n} remaining', '{n} remaining', st.left)
      : `${t('Stopped · Freed {size}', {size: bytes(st.before.memory)})}${st.ms !== null ? ` · ${st.ms} ms` : ''}`));
}

function runningRow(repo: string, side: PromptOwner, name: HTMLElement, s: Prompt, repaint: () => void): HTMLElement {
  const stop = button(t('Stop'));
  stop.dataset.promptKey = `${repo}:${side}:stop`;
  stop.disabled = s.stopping;
  const error = h('p', {class: 'error small', role: 'alert'}, stopErrors.get(s) ?? '');
  stop.addEventListener('click', () => {
    stop.disabled = true;
    stoppedNow.add(s);
    stopErrors.delete(s);
    void s.stop().catch((e) => {
      // The row that was clicked may have been replaced while the native owner was stopping.
      stoppedNow.delete(s);
      stopErrors.set(s, errorText(e));
      repaint();
    });
  });
  const free = s.spare ? button(t('Free {size}', {size: bytes(s.spare)})) : null;
  if (free) {
    free.dataset.promptKey = `${repo}:${side}:free`;
    free.addEventListener('click', () => s.free());
  }
  const processes = tn('{n} process', '{n} processes', s.processes);
  const on = s.stopping ? t('Stopping…') : !s.running ? t('Starting…')
    : s.preparing ? t('Provisioning (.packages, .setup)') : s.on === 'root' ? 'root' : 'why';
  let row: HTMLElement;
  const network = s.on === 'root' ? networkSwitch(repo, s, () => row) : null;
  const details = h('div', {class: 'prompt-facts muted'}, s.running ? [on, processes].join(' · ') : on,
    s.freed === null ? null : h('p', {}, t('Freed {size}', {size: bytes(s.freed)})), error);
  row = h('div', {class: 'prompt-row', role: 'listitem'}, name, details,
    s.memory ? h('span', {class: 'prompt-measure'}, bytes(s.memory)) : null,
    h('div', {class: 'prompt-row-actions'}, free, stop),
    network);
  return row;
}
