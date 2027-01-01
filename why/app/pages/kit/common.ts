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

/** What asks first comes up under the pointer: the second press of a double one is let fall this long. */
export const SETTLE = 500;
