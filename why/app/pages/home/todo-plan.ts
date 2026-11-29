// Home-only prototype. The reminder and bookmark stay on this browser;
// the TODO itself still uses the existing state and sync format.
import {h} from '../../ui/dom.ts';
import {mark} from '../../ui/icons.ts';
import {todoPlacePicker, type TodoPlace as Place} from './todo-place-picker.ts';
import {dateFormat} from '../../../text/format.ts';
import {t} from '../../../text/i18n.ts';
import type {Context} from '../kit/context.ts';
import type {Todo} from '../../../home/todo.ts';

type Plan = {day: string; place?: Place};
const KEY = 'why.home.todo-plans.v1';
const DISPLAY_DAY: Intl.DateTimeFormatOptions = {weekday: 'short', month: 'short', day: 'numeric'};
const button = (className: string, text: string) => h('button', {class: className, type: 'button'}, text);
const localDay = () => {
  const d = new Date();
  return [d.getFullYear(), d.getMonth() + 1, d.getDate()].map(v => String(v).padStart(2, '0')).join('-');
};
const goodDay = (day: unknown): day is string => typeof day === 'string' && (day === '' || /^\d{4}-\d{2}-\d{2}$/.test(day) && !Number.isNaN(new Date(day + 'T12:00:00').getTime()));
function cleanPlan(p?: Plan): Plan | null {
  if (!p || !goodDay(p.day)) return null;
  const where = p.place;
  const place = where && typeof where.repo === 'string' && typeof where.path === 'string' && Number.isSafeInteger(where.line) && where.line > 0 ? where : undefined;
  return p.day || place ? {day: p.day, place} : null;
}
const dayName = (day: string) => dateFormat(DISPLAY_DAY).format(new Date(day + 'T12:00:00'));

export function todoPlans(ctx: Context) {
  const plans = new Map<string, Plan>();
  try {
    const raw = localStorage.getItem(KEY);
    for (const [id, value] of Object.entries(JSON.parse(raw ?? '{}'))) {
      const plan = cleanPlan(value as Plan);
      if (plan) plans.set(id, plan);
    }
  } catch { /* an unavailable browser store leaves the prototype in memory */ }
  let opened = false;
  type View = {refresh: (td: Todo) => void};
  const views = new Map<string, View>();
  const later = button('home-todo-later', '');
  later.hidden = true;
  later.setAttribute('aria-expanded', 'false');
  let items: readonly Todo[] = [];
  let today = localDay();
  const deferred = (td: Todo) => {
    const day = plans.get(td.id)?.day;
    return !td.done && !!day && day > today;
  };
  const refresh = (tasks: readonly Todo[] = items) => {
    items = tasks;
    today = localDay();
    const waiting = tasks.filter(deferred).length;
    later.hidden = !waiting;
    if (!waiting) opened = false;
    later.textContent = opened ? t('Hide later') : t('Later {count}', {count: waiting});
    later.setAttribute('aria-expanded', String(opened));
    for (const task of tasks) views.get(task.id)?.refresh(task);
  };
  later.addEventListener('click', () => { opened = !opened; refresh(); });
  const write = (id: string, value: Plan) => {
    const next = cleanPlan(value);
    if (next) plans.set(id, next); else plans.delete(id);
    try { localStorage.setItem(KEY, JSON.stringify(Object.fromEntries(plans))); }
    catch { /* in-memory preview still works */ }
    refresh();
  };

  const mount = (td: Todo, item: HTMLElement, title: HTMLInputElement, memo: HTMLTextAreaElement,
    detail: {read(): string; write(text: string): void; fit(): void; opened(): void}) => {
    const tools = h('div', {class: 'home-todo-tools', hidden: ''});
    const edit = button('home-todo-plan-edit', t('Details'));
    const go = button('home-todo-place', '');
    const caption = h('span', {class: 'home-todo-return'});
    const separator = h('span', {'aria-hidden': 'true', hidden: ''}, '·');
    tools.append(caption, separator, go, edit);
    const when = h('input', {type: 'date', 'aria-label': t('Bring back on')}) as HTMLInputElement;
    const choose = button('home-todo-attach', t('Choose file'));
    const detach = button('home-todo-detach', '×');
    detach.setAttribute('aria-label', t('Remove file'));
    const save = button('home-todo-plan-save', t('Save'));
    save.setAttribute('aria-keyshortcuts', 'Control+Enter Meta+Enter');
    const back = button('home-todo-plan-back', t('Back'));
    back.setAttribute('aria-keyshortcuts', 'Escape');
    const cancel = button('home-todo-plan-cancel', t('Cancel'));
    const attached = button('home-todo-attached', '');
    const link = h('div', {class: 'home-todo-link-edit'}, choose, attached, detach);
    const pick = todoPlacePicker(ctx, 'home-todo-file-picker-' + td.id, place => {
      draft = place; shutPicker(); showDraft(); returnFromPicker(attached);
    }, () => { shutPicker(); returnFromPicker(draft ? attached : choose); });
    for (const key of [choose, attached]) {
      key.setAttribute('aria-controls', pick.element.id);
      key.setAttribute('aria-expanded', 'false');
    }
    memo.placeholder = t('Add a note…');
    memo.addEventListener('input', detail.fit);
    const panel = h('div', {class: 'home-todo-plan-panel', hidden: ''}, memo,
      h('div', {class: 'home-todo-plan-line'}, h('label', {for: 'home-todo-plan-day-' + td.id}, t('When')), when),
      h('div', {class: 'home-todo-plan-line'}, h('span', {}, t('Where')),
        h('div', {class: 'home-todo-place-value'}, link, pick.element)),
      h('div', {class: 'home-todo-plan-actions'}, back, cancel, save));
    when.id = 'home-todo-plan-day-' + td.id;
    panel.id = 'home-todo-plan-' + td.id;
    edit.setAttribute('aria-controls', panel.id);
    edit.setAttribute('aria-expanded', 'false');
    item.append(tools, panel);
    let draft: Place | undefined;
    type Edit = Plan & {note: string; caret: [number, number, HTMLTextAreaElement['selectionDirection']]};
    let held: Edit | undefined;
    let pickerOrigin: {view: HTMLElement; top: number} | undefined;
    const returnFromPicker = (key: HTMLElement) => {
      if (pickerOrigin) pickerOrigin.view.scrollTop = pickerOrigin.top;
      pickerOrigin = undefined;
      key.focus({preventScroll: true});
    };
    const ink = (place: Place) => place.path.split('/').at(-1) + ':' + place.line;
    const showDraft = () => {
      attached.textContent = draft ? ink(draft) : '';
      attached.hidden = !draft;
      if (draft) attached.setAttribute('aria-description', draft.repo + '/' + draft.path + ':' + draft.line);
      else attached.removeAttribute('aria-description');
      detach.hidden = !draft;
      choose.hidden = !!draft;
      for (const key of [choose, attached]) key.setAttribute('aria-expanded', 'false');
    };
    const shutPicker = () => {
      pick.shut(); link.hidden = false;
      for (const key of [choose, attached]) key.setAttribute('aria-expanded', 'false');
    };
    const close = () => {
      shutPicker(); pickerOrigin = undefined;
      panel.hidden = true;
      edit.setAttribute('aria-expanded', 'false');
    };
    let openedFrom: HTMLElement = title;
    const open = (from: HTMLElement = title) => {
      if (!panel.hidden) { memo.focus(); return; }
      openedFrom = from;
      detail.opened();
      const chosen = held ?? plans.get(td.id);
      memo.value = held?.note ?? detail.read();
      when.value = chosen?.day ?? '';
      draft = chosen?.place;
      showDraft();
      panel.hidden = false;
      edit.setAttribute('aria-expanded', 'true');
      detail.fit();
      memo.focus();
      if (held) memo.setSelectionRange(...held.caret);
    };
    const picking = (key: HTMLElement) => {
      const view = item.closest<HTMLElement>('.home-todo-scroll-paper > .home-todo-scroll-view');
      pickerOrigin = view ? {view, top: view.scrollTop} : undefined;
      key.setAttribute('aria-expanded', 'true');
      link.hidden = true;
      void pick.open(draft?.repo);
    };
    choose.addEventListener('click', () => picking(choose));
    attached.addEventListener('click', () => picking(attached));
    detach.addEventListener('click', () => { shutPicker(); draft = undefined; showDraft(); choose.focus(); });
    const returnFromDetails = (to = openedFrom) => {
      close();
      // A title can be emptied while details are open; its Details button then hides.
      (edit.hidden && to === edit ? title : to).focus();
    };
    const putAway = (to = openedFrom) => {
      // Back leaves the sheet as it stands; only the explicit Cancel discards it.
      held = {note: memo.value, day: when.value, place: draft,
        caret: [memo.selectionStart, memo.selectionEnd, memo.selectionDirection]};
      returnFromDetails(to);
    };
    edit.addEventListener('click', () => open(edit));
    back.addEventListener('click', () => putAway(edit));
    cancel.addEventListener('click', () => { held = undefined; returnFromDetails(); });
    save.addEventListener('click', () => {
      held = undefined;
      close();
      detail.write(memo.value);
      write(td.id, {day: when.value, place: draft});
      if (item.hidden) later.focus(); else title.focus();
    });
    memo.addEventListener('keydown', (e) => {
      if (e.defaultPrevented || e.isComposing || e.keyCode === 229 || e.key !== 'Enter' ||
        (!e.ctrlKey && !e.metaKey) || e.shiftKey || e.altKey) return;
      e.preventDefault(); e.stopPropagation();
      if (!e.repeat) save.click();
    });
    panel.addEventListener('keydown', (e) => {
      if (e.defaultPrevented || e.isComposing || e.keyCode === 229 || e.key !== 'Escape' ||
        e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;
      e.preventDefault(); e.stopPropagation();
      if (e.repeat) return;
      if (!pick.element.hidden) { pick.stepBack(); return; }
      putAway();
    });
    go.addEventListener('click', () => {
      const where = plans.get(td.id)?.place;
      if (where) ctx.openRepo(where.repo, where.path, undefined, undefined, where.line);
    });
    views.set(td.id, {refresh: task => {
      const saved = plans.get(td.id);
      const parked = deferred(task);
      item.hidden = parked && !opened;
      item.classList.toggle('home-todo-parked', parked);
      item.classList.toggle('home-todo-has-plan', !!saved);
      tools.hidden = !task.title.trim();
      edit.hidden = tools.hidden;
      const backToday = saved?.day === today;
      caption.textContent = !saved?.day ? '' : parked ? t('Back {day}', {day: dayName(saved.day)})
        : backToday ? t('Shown again today') : '';
      tools.classList.toggle('home-todo-back-today', backToday);
      caption.hidden = !caption.textContent;
      go.hidden = !saved?.place;
      separator.hidden = caption.hidden || go.hidden;
      go.replaceChildren(...(saved?.place ? [h('span', {class: 'home-todo-place-label'}, ink(saved.place)), mark('right')] : []));
      tools.classList.toggle('home-todo-plan-ink', !caption.hidden || !go.hidden);
      if (saved?.place) go.setAttribute('aria-description', saved.place.repo + '/' + saved.place.path + ':' + saved.place.line);
      else go.removeAttribute('aria-description');
    }});
    return {open: () => open()};
  };
  const reset = () => views.clear();
  const start = (section: HTMLElement) => {
    const tick = window.setInterval(() => {
      if (!section.isConnected) { clearInterval(tick); return; }
      if (today !== localDay()) refresh();
    }, 15_000);
  };
  return {later, mount, refresh, reset, start};
}

export type TodoPlans = ReturnType<typeof todoPlans>;
