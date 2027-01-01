import {currentLang, t} from '../../../text/i18n.ts';
import {shortDay} from '../../../text/format.ts';
import {arrowKeys, h} from '../../ui/dom.ts';

/** A real place to return to: what it is, when, and what was said or left there. */
export interface RecentLine { key: string; name: string; at?: number; words: (Node | string)[]; go(): void }

/** How many stand on the slip before the earlier ones are asked for. */
const PEEK = 3;
const dated = (at: number | undefined): at is number => at !== undefined && Number.isFinite(at) && at >= 0 && at < 8.64e15;

/** The Remote's board post IDs carry their real time: nine base-36 digits followed by eight random digits. */
export const boardPostTime = (id: string): number | undefined => /^[0-9a-z]{17}$/.test(id) ? Number.parseInt(id.slice(0, 9), 36) : undefined;

/** Today a clock's time; before, the day. */
export function whenShort(at: number, now = new Date()): string {
  const date = new Date(at), midnight = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  if (at >= midnight) return new Intl.DateTimeFormat(currentLang(), {hour: '2-digit', minute: '2-digit', hourCycle: 'h23'}).format(date);
  return at >= midnight - 86_400_000 ? t('Yesterday') : shortDay(at);
}

/** What waits or was last in hand, newest first; the earlier ones come out under them. */
export function recentList() {
  const list = h('div', {class: 'recent-lines'});
  const more = h('button', {class: 'leads recent-more', type: 'button', hidden: '', 'aria-expanded': 'false'}) as HTMLButtonElement;
  const element = h('div', {class: 'recent'}, list, more);
  arrowKeys(list, '.recent-line');
  let expanded = false, rows: HTMLElement[] = [];
  const reveal = () => {
    if (rows.length <= PEEK) expanded = false;
    rows.forEach((row, i) => { row.hidden = !expanded && i >= PEEK; });
    more.hidden = rows.length <= PEEK;
    more.textContent = expanded ? t('Less') : t('{n} earlier', {n: rows.length - PEEK});
    more.setAttribute('aria-expanded', String(expanded));
  };
  more.addEventListener('click', () => { expanded = !expanded; reveal(); if (expanded) rows[PEEK]?.focus(); });
  function show(lines: readonly RecentLine[], reset = false) {
    const held = !reset && list.contains(document.activeElement) ? (document.activeElement as HTMLElement).dataset.recentKey : undefined;
    if (reset) expanded = false;
    rows = [...lines].sort((a, b) => (dated(b.at) ? b.at : -1) - (dated(a.at) ? a.at : -1)).map((line) => {
      const b = h('button', {type: 'button', class: 'recent-line', 'data-recent-key': line.key},
        h('span', {class: 'recent-name'}, line.name), dated(line.at) ? h('time', {class: 'recent-when', datetime: new Date(line.at).toISOString()}, whenShort(line.at)) : null,
        h('span', {class: 'recent-words'}, ...line.words));
      b.addEventListener('click', line.go);
      return b;
    });
    list.replaceChildren(...rows);
    reveal();
    if (held) (rows.find((row) => row.dataset.recentKey === held && !row.hidden) ?? rows[0] ?? more).focus({preventScroll: true});
  }
  return {element, list, show};
}
