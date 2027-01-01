import {h} from '../../ui/dom.ts';
import {bytes} from '../../../text/format.ts';
import {t, tn} from '../../../text/i18n.ts';
import {errorText} from '../../../api/errors.ts';
import {grant, granted} from '../../../home/network.ts';
import type {Context} from '../kit/context.ts';
import {moreKey, type MenuLine} from '../kit/menu.ts';
import {allSessions, sessionIfAny, stopPrompt, watchPromptOwners, type Prompt} from '../prompt/sessions.ts';

const failures = new WeakMap<Prompt, string>();

/** How long something has run: seconds, then minutes. */
function since(ms: number): string {
  const s = Math.max(0, Math.round(ms / 1000));
  return s < 60 ? t('{n} s', {n: s}) : s < 3600 ? t('{n} min', {n: Math.floor(s / 60)}) : t('{n} h', {n: Math.floor(s / 3600)});
}

/** What runs now, a slip each: whose, what it is doing and since when, and the way to stop it. */
export function running(ctx: Context): HTMLElement {
  const element = h('div', {class: 'ledger-beside', role: 'list', 'aria-label': t('Running')});
  const watched = new Map<Prompt, () => void>();
  let first = true, drawn = '';
  const facts = (s: Prompt) => {
    const run = s.commandPending ? s.runs.findLast((r) => r.ms === null) : undefined;
    return {line: s.stopping ? t('Stopping…') : !s.running ? t('Starting…') : s.preparing ? t('Setting up…') : run?.line.trim() ?? '', since: run ? since(Date.now() - run.started) : '',
      holds: s.running ? [tn('{n} program', '{n} programs', s.processes), ...(s.memory ? [bytes(s.memory)] : [])].join(', ') : ''};
  };
  const paint = () => {
    if (!first && !element.isConnected) { for (const stop of [...watched.values(), off]) stop(); watched.clear(); clearInterval(clock); return; }
    first = false;
    const all = allSessions();
    for (const [, s] of all) if (!watched.has(s)) watched.set(s, s.watch(paint));
    for (const [s, stop] of watched) if (!all.some(([, x]) => x === s)) { stop(); watched.delete(s); }
    const live = all.filter(([, s]) => s.running || s.begun && !s.ended);
    const state = JSON.stringify(live.map(([repo, s]) => [repo, facts(s), s.spare, s.stopping, failures.get(s)]));
    if (state === drawn || element.querySelector('[aria-expanded="true"]')) return;
    drawn = state;
    const held = (document.activeElement as HTMLElement | null)?.closest<HTMLElement>('.ledger-beside [data-run]')?.dataset.run;
    element.replaceChildren(...live.map(([repo, s]) => slip(ctx, repo, s, facts(s), paint)));
    if (held) element.querySelector<HTMLElement>(`[data-run="${CSS.escape(held)}"] .leads`)?.focus({preventScroll: true});
  };
  const off = watchPromptOwners(() => queueMicrotask(paint));
  const clock = setInterval(paint, 1000);
  paint();
  return element;
}

function slip(ctx: Context, repo: string, s: Prompt, {line, since: long, holds}: {line: string; since: string; holds: string}, again: () => void): HTMLElement {
  const agent = sessionIfAny(repo, 'agent') === s, second = sessionIfAny(repo, 'right') === s;
  const name = h('button', {type: 'button', class: 'leads'}, h('b', {}, repo));
  name.addEventListener('click', () => { void import('../forge/forge.ts').then((f) => { f.promptNext(); ctx.openRepo(repo); }); });
  const stop = h('button', {type: 'button', class: 'key'}, t('Stop')) as HTMLButtonElement;
  stop.disabled = s.stopping;
  stop.addEventListener('click', () => {
    stop.disabled = true;
    failures.delete(s);
    void s.stop().catch((e: unknown) => { failures.set(s, errorText(e)); again(); });
  });
  const on = granted().includes(repo);
  const lines = (): MenuLine[] => [
    ...(s.spare ? [{word: t('Free {size}', {size: bytes(s.spare)}), deed: 'free', go: () => s.free()}] : []),
    {word: t('Start again'), deed: 'restart', go: () => s.restart()},
    // A program's world cannot be given a network once it is made, so it is stopped, and has it from its next start.
    ...(s.on === 'root' ? [on ? {word: t('Cut off the network'), deed: 'network', go: () => void grant(repo, false).then(() => stopPrompt(repo))}
      : {word: t('Let it on the network'), deed: 'network', stay: true, go: (m: import('../kit/menu.ts').Menu) => m.ask({says: [t('It stops now, and is on the network from its next start.')], verb: t('Let it on'), gone: false,
        act: async () => { await grant(repo, true); await stopPrompt(repo); }})}] : []),
  ];
  const head = h('div', {class: 'run-head has-more'}, name, agent || second ? h('span', {class: 'muted'}, ` ${agent ? t('Agent') : t('second')}`) : null);
  head.append(moreKey(head, repo, lines, head), stop);
  return h('div', {class: 'slip mine run', role: 'listitem', 'data-run': `${repo}:${agent ? 'agent' : second ? 'right' : 'left'}`}, head,
    h('p', {class: 'run-line'}, h('span', {class: line && s.running && !s.preparing && !s.stopping ? 'mono' : ''}, line || holds), h('span', {class: 'muted'}, long)),
    h('p', {class: 'failed', role: 'alert'}, failures.get(s) ?? ''));
}
