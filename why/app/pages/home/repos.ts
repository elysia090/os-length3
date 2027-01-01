import {h} from '../../ui/dom.ts';
import {t} from '../../../text/i18n.ts';
import {store, type RepoSummary} from '../../../repo/repos.ts';
import {cut as record} from '../../../repo/history.ts';
import {bring, onSync, remoteOnly, repoState} from '../../../shipto/lifecycle.ts';
import {errorText} from '../../../api/errors.ts';
import {arrowKeys} from '../../ui/dom.ts';
import {syncWord} from '../remote/repo-card.ts';
import {freeName, repoLines} from '../remote/repo-lines.ts';
import {indexLine, newLine} from '../kit/index-line.ts';
import type {Context} from '../kit/context.ts';

/** A repo made from the one scaffold every repo starts from, and recorded as its first commit. */
export async function makeRepo(name: string) {
  await freeName(name);
  await store.create(name, 'standard');
  // Not recorded, it is still made: its first commit is then the first one made in it.
  await record(name, null, `Feat: ${name}`, '').catch(() => {});
}

/** The repos as last read, drawn at once when Home is come back to. */
let were: RepoSummary[] | null = null;

/** The repos by name, those only on the Remote among them, and the next one to make. */
export function repoNames(ctx: Context): {element: HTMLElement; read(): Promise<RepoSummary[] | null>} {
  const names = h('div', {class: 'repo-names', role: 'list'}), said = h('p', {class: 'index-said', role: 'alert', hidden: ''});
  const make = newLine(t('New repo…'), t('Name of the new repo'), async (name) => { await makeRepo(name); ctx.openRepo(name, 'README.md', 'end'); });
  const element = h('div', {class: 'home-repos'}, names, said, make);
  arrowKeys(element, '.index-row');
  let drawn = '';
  const say = (why: string, again?: () => void) => {
    said.replaceChildren(why);
    said.hidden = !why;
    said.classList.toggle('failed', !!again);
    if (!again) return;
    const key = h('button', {type: 'button', class: 'leads'}, t('Try again'));
    key.addEventListener('click', again);
    said.append(' ', key);
  };
  const open = async (name: string, here: boolean, key: HTMLElement) => {
    if (here) { ctx.openRepo(name); return; }
    if (key.hasAttribute('aria-busy')) return;
    key.setAttribute('aria-busy', 'true');
    say(t('Bringing {name} here…', {name}));
    try { await bring(name); say(''); ctx.openRepo(name); } catch (e) { say(errorText(e), () => void open(name, here, key)); }
    finally { key.removeAttribute('aria-busy'); }
  };
  const draw = (repos: readonly RepoSummary[]) => {
    const away = remoteOnly();
    drawn = away.map((r) => r.name).join('\n');
    const line = (name: string, here: boolean, size: number) => {
      const it = indexLine(name, {go: () => open(name, here, it.key), more: () => repoLines(ctx, name, {here, size, open: false, changed: () => void read(),
        rename: (keep) => it.rename(t('New name'), keep)})});
      it.element.setAttribute('role', 'listitem');
      it.element.dataset.repo = name;
      it.element.classList.toggle('away', !here);
      if (!here) it.key.setAttribute('aria-description', t('On the Remote only'));
      return it.element;
    };
    names.replaceChildren(...repos.map((r) => line(r.name, true, r.bytes)), ...away.map((r) => line(r.name, false, r.bytes)));
    make.classList.toggle('index-next', !!names.childElementCount);
    marks();
  };
  /** What holds a repo back from the Remote is on its line. */
  const marks = () => {
    for (const el of names.querySelectorAll<HTMLElement>('[data-repo]:not(.away)')) {
      const s = repoState(el.dataset.repo!), stuck = s?.where === 'waits' || (s?.where === 'offline' && !!s.error);
      const key = el.querySelector<HTMLElement>('.index-row');
      el.classList.toggle('stuck', stuck);
      if (stuck) key?.setAttribute('aria-description', syncWord(s)); else key?.removeAttribute('aria-description');
    }
  };
  const read = async () => {
    let repos: RepoSummary[];
    try { repos = await store.list(); } catch (e) { say(errorText(e), () => void read()); return null; }
    say('');
    were = repos;
    // A name being written, or a slip out, is not drawn away from under the hand.
    if (element.querySelector('.name-in, [aria-expanded="true"]')) { setTimeout(() => { if (element.isConnected) void read(); }, 1000); return repos; }
    const held = (document.activeElement as HTMLElement | null)?.closest<HTMLElement>('.home-repos [data-repo]')?.dataset.repo;
    draw(repos);
    if (held) (names.querySelector<HTMLElement>(`[data-repo="${CSS.escape(held)}"] .index-row`) ?? make.querySelector<HTMLElement>('.index-row'))?.focus({preventScroll: true});
    return repos;
  };
  if (were) draw(were);
  const stop = onSync(() => {
    if (!element.isConnected) { stop(); return; }
    if (remoteOnly().map((r) => r.name).join('\n') === drawn) marks(); else void read();
  });
  return {element, read};
}
