import {h} from '../../ui/dom.ts';
import {t} from '../../../text/i18n.ts';
import {readTime} from '../../ui/motion.ts';
import {wayOut} from '../../ui/way-out.ts';

/** The keys under something written or asked: what goes on first, the way out after it (Escape presses it, ui/way-out.ts). */
export function answers(no: Node | null, ...yes: (Node | null)[]): HTMLElement {
  return h('div', {class: 'keys'}, ...yes, no instanceof HTMLElement && no.tagName === 'BUTTON' ? wayOut(no) : no);
}

/** Copy `text` when `el` is pressed, and say so after it for a moment (or that the browser did not let it). */
export function copying(el: HTMLElement, text: string) {
  let timer = 0;
  const say = (word: string) => {
    el.dataset.copied = word;
    window.clearTimeout(timer);
    timer = window.setTimeout(() => delete el.dataset.copied, Math.max(1200, readTime(word)));
  };
  el.addEventListener('click', () => { void (navigator.clipboard?.writeText(text) ?? Promise.reject(new Error('none'))).then(() => say(t('Copied')), () => say(t('Not copied'))); });
}

/** What was written in `field` cannot be taken: it stays, the keyboard with it, and the field itself says why until it is written in again. */
export function wrong(field: HTMLElement, why: string) {
  field.setAttribute('aria-invalid', 'true');
  field.setAttribute('aria-description', why);
  field.addEventListener('input', () => { field.removeAttribute('aria-invalid'); field.removeAttribute('aria-description'); }, {once: true});
  field.focus();
}

/** The press before this one, and this one. */
let before = {at: -Infinity, x: 0, y: 0}, press = before;
document.addEventListener('click', (e) => { if (e.detail) { before = press; press = {at: e.timeStamp, x: e.clientX, y: e.clientY}; } }, {capture: true});
/** Whether `e` is the second press of a double one. What is asked before a deed comes up under the hand that asked for
 * it: that press is not the answer. Anywhere else, and from the keyboard, an answer is taken as soon as it is given. */
export const doubled = (e: MouseEvent): boolean => e.detail > 0 && press.at - before.at < 500 && Math.hypot(press.x - before.x, press.y - before.y) < 24;
