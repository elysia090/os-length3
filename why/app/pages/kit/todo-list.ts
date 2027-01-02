import {h} from '../../ui/dom.ts';
import {t} from '../../../text/i18n.ts';
import * as todo from '../../../home/todo.ts';
import {errorText} from '../../../api/errors.ts';
import {KIND_WORD, named} from '../../../repo/text.ts';
import {mark} from '../../ui/icons.ts';
import {kindWords} from './kinds.ts';
import {moreKey, type MenuLine} from './menu.ts';
import {toUndo, undone} from './undone.ts';
import {caretAtEnd, written} from './written.ts';

// Things to do, on Home and beside a server's talk: a box and what is to be done, one under another, and under them the
// next, not yet written. Each is written where it stands: Enter or going elsewhere keeps it, Escape puts it back. "Fix:"
// before the first word is its kind. A press on the box does it, and another takes that back. What more can be done with
// one is on its slip; taken away, it says so where it stood, and can be put back.

const KIND_AT_START = new RegExp(`^\\s*(${KIND_WORD})\\s*[：:]\\s+`);

export interface TodoOptions {
  /** Read, not written. */
  readOnly?: boolean;
  /** What the line not yet written says. */
  next?: string;
  /** Why it could not be kept, or '' once it is. */
  failed?: (why: string) => void;
  /** Whether it is among those shown now. */
  shown?: (task: todo.Todo) => boolean;
  /** What stands at the line's end (where it is done, when it comes back). */
  beside?: (task: todo.Todo) => (Node | null)[];
  /** What more its slip offers. */
  more?: (task: todo.Todo) => MenuLine[];
  /** At the end of the line not yet written. */
  foot?: Node;
}
export interface TodoList {
  element: HTMLElement;
  /** Take in `list` as kept elsewhere: at once, or as soon as nothing in it is being written. */
  update(list: readonly todo.Todo[]): void;
  /** Drawn as it is now (what `shown` or `beside` says has changed). */
  again(): void;
  /** The line not yet written. */
  next: HTMLElement | null;
}

/** The box of a thing to do: ticked, or not yet anything to tick. */
export const todoBox = (done: boolean): Node[] => (done ? [mark('check')] : []);

export function todoList(start: readonly todo.Todo[], keep: (kept: todo.Todo[]) => Promise<unknown>, o: TodoOptions = {}): TodoList {
  let items = [...start], waiting: readonly todo.Todo[] | null = null;
  const element = h('div', {class: 'tasks', role: 'list'});
  const noteOpen = new Set<string>();
  /** What was taken away, and what it stood before: its line says so until it can no longer be put back. */
  let gone: {at: number; line: HTMLElement} | null = null;
  const save = () => {
    const kept = todo.persisted(items);
    keep(kept).then(() => o.failed?.(''), (e: unknown) => o.failed?.(errorText(e)));
  };
  const of = (id: string) => items.find((x) => x.id === id);
  const titles = () => [...element.querySelectorAll<HTMLElement>('.task-title')];
  const along = (from: HTMLElement, by: number) => { const all = titles(), to = all[all.indexOf(from) + by]; if (to) caretAtEnd(to); return !!to; };
  const change = (id: string, to: {kind?: string | null; title?: string; detail?: string}) => { items = todo.edit(items, id, to); save(); };
  const tick = (id: string) => { items = todo.toggle(items, id); save(); draw(id); };

  const drop = (id: string) => {
    const at = items.findIndex((x) => x.id === id), was = items[at];
    if (!was) return;
    const said = undone(() => {
      items = [...items.slice(0, at), was, ...items.slice(at)];
      gone = null;
      save();
      draw();
      caretTo(id);
    }, () => { if (gone?.line === line) { gone = null; line.remove(); } });
    const line = h('div', {class: 'task task-gone', role: 'listitem'}, said);
    items = todo.remove(items, id);
    gone = {at, line};
    save();
    draw();
    toUndo(line);
  };
  const caretTo = (id: string) => { const el = element.querySelector<HTMLElement>(`[data-task="${CSS.escape(id)}"] .task-title`); if (el) caretAtEnd(el); };

  function row(task: todo.Todo): HTMLElement {
    const {id} = task, name = named(task.kind, task.title);
    const box = h(o.readOnly ? 'span' : 'button', {class: 'task-box', ...(o.readOnly ? {role: 'img'} : {type: 'button', 'aria-pressed': String(task.done)}),
      'aria-label': o.readOnly ? (task.done ? t('Done') : t('Not done')) : task.done ? t('Mark as not done') : t('Mark as done')}, ...todoBox(task.done));
    const title = h('span', {class: 'task-title', ...(o.readOnly ? {} : {role: 'textbox', 'aria-label': t('Task description')})}, task.title);
    const words = h('div', {class: 'task-words'}, task.kind ? h('span', {class: 'task-kind'}, ...kindWords(task.kind)) : null, title);
    const el = h('div', {class: `task has-more${task.done ? ' done' : ''}`, role: 'listitem', 'data-task': id}, box, words, h('span', {class: 'task-beside'}, ...(o.beside?.(task) ?? [])));
    const note = task.detail || noteOpen.has(id) ? h('div', {class: 'task-note', 'data-placeholder': t('Add a note…'), ...(o.readOnly ? {} : {role: 'textbox', 'aria-multiline': 'true', 'aria-label': t('Note')})}, task.detail) : null;
    if (note) el.append(note);
    if (o.readOnly) return el;
    box.addEventListener('click', () => { tick(id); element.querySelector<HTMLElement>(`[data-task="${CSS.escape(id)}"] .task-box`)?.focus({preventScroll: true}); });
    words.append(moreKey(el, name, () => [
      ...(task.detail || note ? [] : [{word: t('Add a note'), deed: 'note', go: () => writeNote(id)}]),
      ...(o.more?.(of(id) ?? task) ?? []),
      {word: t('Delete'), deed: 'delete', apart: true, go: () => drop(id)},
    ], words));
    // Heard before what every written line does with its keys.
    title.addEventListener('keydown', (e) => {
      if (e.isComposing || e.defaultPrevented) return;
      const empty = !title.textContent;
      if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) { e.preventDefault(); title.blur(); tick(id); }
      else if (e.key === 'Enter' && e.shiftKey) { e.preventDefault(); title.blur(); writeNote(id); }
      else if (e.altKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) { e.preventDefault(); title.blur(); shift(id, e.key === 'ArrowUp' ? -1 : 1); }
      else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { if (along(title, e.key === 'ArrowDown' ? 1 : -1)) e.preventDefault(); }
      else if ((e.key === 'Backspace' || e.key === 'Delete') && empty) { e.preventDefault(); title.blur(); if (of(id)) drop(id); }
    });
    written(title, {most: todo.TEXT_LIMIT, enter: () => { if (!along(title, 1)) title.blur(); }, kept: (text) => {
      const now = of(id);
      if (!now) return;
      if (!text && !now.detail) { drop(id); return; }
      const m = !now.kind && KIND_AT_START.exec(`${text} `);
      change(id, m ? {kind: m[1], title: text.slice(m[0].length)} : {title: text});
      if (m) draw(id);
    }});
    if (note) written(note, {most: todo.DETAIL_LIMIT, lines: true, kept: (text) => { change(id, {detail: text}); }});
    note?.addEventListener('blur', () => { noteOpen.delete(id); if (!note.textContent) note.remove(); });
    return el;
  }
  const writeNote = (id: string) => {
    noteOpen.add(id);
    draw();
    const note = element.querySelector<HTMLElement>(`[data-task="${CSS.escape(id)}"] .task-note`);
    if (note) caretAtEnd(note);
  };
  /** Before or after its neighbour in sight. */
  const shift = (id: string, by: number) => {
    const seen = items.filter((x) => o.shown?.(x) ?? true), to = seen[seen.findIndex((x) => x.id === id) + by], it = of(id);
    if (!to || !it) { caretTo(id); return; }
    const rest = items.filter((x) => x.id !== id);
    rest.splice(rest.findIndex((x) => x.id === to.id) + (by > 0 ? 1 : 0), 0, it);
    items = rest;
    save();
    draw();
    caretTo(id);
  };

  /** The next, not yet written: Enter puts it above and leaves the line to write another; so does going elsewhere. */
  const next = o.readOnly ? null : h('span', {class: 'task-title', role: 'textbox', 'aria-label': t('New task'), 'data-placeholder': o.next ?? t('Add a task…')});
  const nextLine = next && h('div', {class: 'task task-next', role: 'listitem'}, h('span', {class: 'task-box', 'aria-hidden': 'true'}), h('div', {class: 'task-words'}, next), h('span', {class: 'task-beside'}, o.foot ?? null));
  if (next) {
    const add = () => {
      const text = (next.textContent ?? '').trim();
      if (!text) return;
      next.textContent = '';
      items = todo.add(items, text);
      save();
      draw();
    };
    written(next, {most: todo.TEXT_LIMIT, enter: () => { add(); next.focus({preventScroll: true}); next.scrollIntoView({block: 'nearest'}); }, kept: add});
    next.addEventListener('keydown', (e) => {
      if (e.isComposing || e.defaultPrevented) return;
      if (e.key === 'ArrowUp' && along(next, -1)) e.preventDefault();
      else if (e.key === 'Backspace' && !next.textContent && along(next, -1)) e.preventDefault();
    });
    nextLine!.addEventListener('pointerdown', (e) => { if (e.button === 0 && !(e.target as Element).closest('.task-title, button')) { e.preventDefault(); next.focus({preventScroll: true}); } });
  }

  /** What is being written is not drawn again, only what stands at its line's end. */
  function draw(changed?: string) {
    const held = changed ? null : (document.activeElement as HTMLElement | null)?.closest<HTMLElement>('[data-task]');
    const rows = items.filter((x) => o.shown?.(x) ?? true).map((x) => (held && held.dataset.task === x.id && element.contains(held) && !noteOpen.has(x.id) ? stays(held, x) : row(x)));
    if (gone) rows.splice(Math.min(items.slice(0, gone.at).filter((x) => o.shown?.(x) ?? true).length, rows.length), 0, gone.line);
    const kept = new Set<Element>([...rows, ...(nextLine ? [nextLine] : [])]);
    for (const el of [...element.children]) if (!kept.has(el)) el.remove();
    let at: ChildNode | null = element.firstChild;
    for (const el of kept) { if (el === at) at = at.nextSibling; else element.insertBefore(el, at); }
  }
  const stays = (held: HTMLElement, task: todo.Todo) => {
    const end = held.querySelector('.task-beside');
    if (end && !end.contains(document.activeElement)) end.replaceChildren(...(o.beside?.(task) ?? []).filter((x) => x !== null));
    return held;
  };
  const take = () => {
    if (!waiting || element.contains(document.activeElement)) return;
    items = [...waiting];
    waiting = null;
    draw();
  };
  element.addEventListener('focusout', () => setTimeout(take));
  draw();
  return {element, next, again: () => draw(), update(list) { waiting = list; take(); }};
}
