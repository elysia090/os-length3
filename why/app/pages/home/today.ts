import {h} from '../../ui/dom.ts';
import {t} from '../../../text/i18n.ts';
import {dateFormat} from '../../../text/format.ts';
import {getState, onState, setState} from '../../../home/state.ts';
import * as todo from '../../../home/todo.ts';
import {store, walkRepo} from '../../../repo/repos.ts';
import {errorText} from '../../../api/errors.ts';
import {writeIssue} from '../../../repo/issues.ts';
import {issueStore} from '../../../repo/issue-store.ts';
import {todoList} from '../kit/todo-list.ts';
import type {Menu, MenuLine} from '../kit/menu.ts';
import type {Context} from '../kit/context.ts';

// What the person means to do today, kept in Home's state (the file why todo reads). When one comes back, and the file
// it is done in, stay in this browser.

interface Place { repo: string; path: string; line: number }
interface Plan { day: string; place?: Place }
const KEY = 'why.home.todo-plans.v1';
const DAY: Intl.DateTimeFormatOptions = {weekday: 'short', month: 'short', day: 'numeric'};

const iso = (d: Date) => [d.getFullYear(), d.getMonth() + 1, d.getDate()].map((v) => String(v).padStart(2, '0')).join('-');
const inDays = (n: number) => { const d = new Date(); d.setDate(d.getDate() + n); return iso(d); };
const goodDay = (day: unknown): day is string => typeof day === 'string' && /^(\d{4}-\d{2}-\d{2})?$/.test(day) && (!day || !Number.isNaN(Date.parse(day)));
function cleanPlan(p: Partial<Plan> | null | undefined): Plan | null {
  if (!p || !goodDay(p.day)) return null;
  const at = p.place, place = at && typeof at.repo === 'string' && typeof at.path === 'string' && Number.isSafeInteger(at.line) && at.line > 0 ? at : undefined;
  return p.day || place ? {day: p.day, ...(place ? {place} : {})} : null;
}
function readPlans() {
  const plans = new Map<string, Plan>();
  try {
    for (const [id, value] of Object.entries(JSON.parse(localStorage.getItem(KEY) ?? '{}'))) {
      const plan = cleanPlan(value as Partial<Plan>);
      if (plan) plans.set(id, plan);
    }
  } catch { /* none kept */ }
  return plans;
}
const load = () => { try { return todo.parse(getState('todo')); } catch { return []; } };

export function today(ctx: Context): {element: HTMLElement; next: HTMLElement | null} {
  const plans = readPlans();
  let items: todo.Todo[] = load(), day = inDays(0), early = false;
  const failed = h('p', {class: 'failed tasks-failed', role: 'alert'});
  const later = h('button', {type: 'button', class: 'leads', hidden: '', 'aria-expanded': 'false'});
  const clear = h('button', {type: 'button', class: 'leads', hidden: ''}, t('Clear done'));
  const put = (id: string, change: Partial<Plan>) => {
    const next = cleanPlan({day: '', ...plans.get(id), ...change});
    if (next) plans.set(id, next); else plans.delete(id);
    try { localStorage.setItem(KEY, JSON.stringify(Object.fromEntries(plans))); } catch { /* kept while the page is open */ }
    again();
  };
  const isLater = (task: todo.Todo) => !task.done && (plans.get(task.id)?.day ?? '') > day;
  const dayName = (d: string) => (d === inDays(1) ? t('Tomorrow') : dateFormat(DAY).format(new Date(`${d}T12:00:00`)));

  /** Which file it is done in: the one last in hand, or one of a repo's. */
  const chooseFile = async (id: string, menu: Menu) => {
    const at = (place: Place) => () => put(id, {place});
    const left = ctx.leftOff;
    try {
      const repos = await store.names();
      const files = (repo: string): MenuLine => ({word: repo, stay: true, go: async (m) => {
        const all = (await walkRepo(repo, {shown: true})).filter((x) => x.entry.kind === 'file');
        m.show(all.map((x) => ({word: x.path, go: at({repo, path: x.path, line: 1})})));
      }});
      const line = left?.at != null ? ((await store.read(left.repo, left.path).catch(() => null))?.text ?? '').slice(0, left.at).split('\n').length : 1;
      menu.show([...(left && repos.includes(left.repo) ? [{word: `${left.path.split('/').at(-1)}:${line}`, go: at({repo: left.repo, path: left.path, line})}] : []),
        ...repos.map((repo, i) => ({...files(repo), apart: !i && !!left}))]);
    } catch (e) { menu.say(errorText(e)); }
  };
  const chooseDay = (id: string, menu: Menu) => {
    const on = h('input', {type: 'date', class: 'slip-in', min: inDays(1), 'aria-label': t('Another day')}) as HTMLInputElement;
    on.addEventListener('change', () => { if (goodDay(on.value) && on.value) { menu.close(true); put(id, {day: on.value}); } });
    menu.show([{word: t('Tomorrow'), go: () => put(id, {day: inDays(1)})}, {word: t('Next week'), go: () => put(id, {day: inDays(7)})}]);
    menu.element.append(on);
  };
  /** The task becomes an issue of a repo, and Git opens at it. */
  const toIssue = async (task: todo.Todo, repo: string, menu: Menu) => {
    try {
      const file = await writeIssue(issueStore, repo, task.kind, task.title, task.detail);
      menu.close();
      const git = await import('../git/git.ts');
      git.showIssue(repo, file);
      void ctx.go('git');
    } catch (e) { menu.say(errorText(e)); }
  };
  const list = todoList(items, (kept) => { items = kept; count(); return setState('todo', JSON.stringify(kept)); }, {
    next: t('What’s next?'),
    failed: (why) => { failed.textContent = why ? `${t('Not saved.')} ${why}` : ''; },
    shown: (task) => early || !isLater(task),
    foot: h('span', {class: 'tasks-foot'}, clear, later),
    beside: (task) => {
      const plan = plans.get(task.id), place = plan?.place;
      const go = place && h('button', {type: 'button', class: 'leads', title: `${place.repo}/${place.path}:${place.line}`}, place.path.split('/').at(-1)!);
      go?.addEventListener('click', () => ctx.openRepo(place!.repo, place!.path, undefined, place!.line));
      return [plan?.day && plan.day > day ? h('span', {}, dayName(plan.day)) : null, go ?? null];
    },
    more: (task) => {
      const plan = plans.get(task.id);
      return [
        isLater(task) ? {word: t('Do it today'), deed: 'today', go: () => put(task.id, {day: ''})}
          : {word: t('Later…'), deed: 'later', stay: true, go: (menu) => chooseDay(task.id, menu)},
        plan?.place ? {word: t('Let the file go'), deed: 'unlink', go: () => put(task.id, {place: undefined})}
          : {word: t('Link a file…'), deed: 'link', stay: true, go: (menu) => void chooseFile(task.id, menu)},
        {word: t('Start an issue'), deed: 'issue', stay: true, go: async (menu) => {
          const repos = await store.names().catch((): string[] => []);
          if (!repos.length) menu.say(t('Make a repo first.'));
          else if (repos.length === 1) await toIssue(task, repos[0]!, menu);
          else menu.show(repos.map((repo) => ({word: repo, stay: true, go: (m) => void toIssue(task, repo, m)})));
        }},
      ];
    },
  });
  function count() {
    const waiting = items.filter(isLater).length;
    later.hidden = !waiting;
    if (!waiting) early = false;
    later.textContent = early ? t('Hide later') : t('{n} later', {n: waiting});
    later.setAttribute('aria-expanded', String(early));
    clear.hidden = !items.some((task) => task.done);
  }
  function again() { count(); list.again(); }
  later.addEventListener('click', () => { early = !early; again(); });
  clear.addEventListener('click', () => {
    items = items.filter((task) => !task.done);
    list.update(items);
    void setState('todo', JSON.stringify(todo.persisted(items))).catch((e: unknown) => { failed.textContent = errorText(e); });
    count();
    list.next?.focus({preventScroll: true});
  });
  again();
  const element = h('section', {class: 'today', 'aria-labelledby': 'today-title'}, list.element, failed);
  // Kept elsewhere meanwhile (the Remote's, why, another tab): the list shows it.
  const stop = onState((key, outside) => {
    if (key !== 'todo' || !outside) return;
    if (!element.isConnected) { stop(); return; }
    items = load();
    list.update(items);
    count();
  });
  // Past midnight, what was for tomorrow is for today.
  const tick = window.setInterval(() => {
    if (!element.isConnected) clearInterval(tick);
    else if (day !== inDays(0)) { day = inDays(0); again(); }
  }, 15_000);
  return {element, next: list.next};
}
