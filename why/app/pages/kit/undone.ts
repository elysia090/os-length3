import {h} from '../../ui/dom.ts';
import {errorText} from '../../../api/errors.ts';
import {t} from '../../../text/i18n.ts';
import {writing} from './typing.ts';

// Taken away at once, and put back as easily: where the thing stood it says "Deleted" with the way back, until one
// takes something else away or goes to another place. The last one is Ctrl+Z's too, while nothing is being written.

let last: {element: HTMLElement; back: () => Promise<void>; gone: () => void} | null = null;

/** What stands where the thing was. `back` puts it back; `gone` clears the line once it can no longer be. */
export function undone(back: () => Promise<unknown> | unknown, gone: () => void, word = t('Deleted')): HTMLElement {
  settle();
  const key = h('button', {type: 'button', class: 'leads', 'aria-keyshortcuts': 'Control+Z'}, t('Undo')) as HTMLButtonElement;
  const said = h('span', {}, word);
  const element = h('span', {class: 'undone', role: 'status'}, said, key);
  const put = async () => {
    if (key.disabled) return;
    key.disabled = true;
    try { await back(); if (last?.element === element) last = null; } catch (e) { key.disabled = false; said.textContent = errorText(e); element.classList.add('failed'); }
  };
  key.addEventListener('click', (e) => { e.stopPropagation(); void put(); });
  last = {element, back: put, gone};
  return element;
}
/** The one still standing is left as it is: what it took away stays away. */
export function settle() {
  const was = last;
  last = null;
  was?.gone();
}
/** The keyboard on the way back, where the thing it was on is gone. */
export const toUndo = (element: HTMLElement) => element.querySelector<HTMLElement>('.leads')?.focus({preventScroll: true});

document.addEventListener('keydown', (e) => {
  if (e.key.toLowerCase() !== 'z' || !(e.ctrlKey || e.metaKey) || e.shiftKey || e.altKey || e.defaultPrevented || writing()) return;
  if (!last?.element.isConnected) return;
  e.preventDefault();
  void last.back();
});
