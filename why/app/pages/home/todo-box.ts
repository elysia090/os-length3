import {h} from '../../ui/dom.ts';
import {pop} from '../../ui/glide.ts';
import {t} from '../../../text/i18n.ts';
import {getState, onState, setState} from '../../../home/state.ts';
import * as todo from '../../../home/todo.ts';
import {todoList} from '../kit/todo-list.ts';
import {todoScroll} from './todo-scroll.ts';
import type {TodoPlans} from './todo-plan.ts';

function load(): todo.Todo[] {
  try { return todo.parse(getState('todo')); } catch { return []; }
}

/** What is left said at the box's head ('2 of 3 left'): a change seen there gives a beat, as Git's count of issues does. */
function sayLeft(el: HTMLElement, open: number, all: number) {
  const text = all ? t('{open} of {all} remaining', {open, all}) : '';
  if (el.textContent === text) return;
  const seen = el.isConnected && el.textContent !== '';
  el.textContent = text;
  if (seen && text) pop(el, .12, 300);
}

/** Home's TODO: one list for the person, kept in Home's state (the same file why todo reads). */
export function todoBox(plan: TodoPlans): HTMLElement {
  const status = h('p', {class: 'error', role: 'alert'});
  const remaining = h('small', {class: 'sr-only'});
  const box = todoList(load(), (kept) => setState('todo', JSON.stringify(kept)),
    {datePlacement: 'detail', quickEntry: true, plan, first: t('What would you like to do next?'), counted: (open, all) => sayLeft(remaining, open, all), failed: (why) => { status.textContent = why; }});
  // Its name is heard; what is on the paper is what was written. Clear completed belongs to its foot.
  const hint = box.element.querySelector<HTMLElement>('.todo-key-hint');
  const scroller = h('div', {}, box.element);
  const paper = todoScroll(scroller, box.element, t('Task list'), 'paper');
  const section = h('section', {class: 'section', 'aria-labelledby': 'todo-title'},
    h('h2', {class: 'sr-only', id: 'todo-title'}, 'TODO'), remaining, paper, hint, status,
    h('div', {class: 'todo-left'}, plan.later, box.clear));
  plan.start(section);
  // Kept elsewhere meanwhile (the Remote's, taken in as one signs in; why; another tab): the list shows it (bug: Home
  // drawn before the Remote's TODO came in showed none until it was drawn again).
  const stop = onState((key, outside) => {
    if (key !== 'todo' || !outside) return;
    if (!section.isConnected) { stop(); return; }
    box.update(load());
  });
  return section;
}
