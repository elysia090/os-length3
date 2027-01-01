import {h} from '../../ui/dom.ts';
import {mark} from '../../ui/icons.ts';

// On a window too narrow for two columns the index is folded into one line over the paper (styles: narrow.css): what it
// is the index of, and the one in hand where the paper does not say it itself. Pressed, the index lies open over the
// paper; one chosen, or Escape, folds it. Wider than that the line is not there, and none of this is seen.

/** The places whose paper has no heading of its own. */
const UNNAMED = new Set(['forge', 'runtime', 'remote']);

export function foldIndex(owner: HTMLElement, place: string, label: string) {
  const frame = owner.querySelector<HTMLElement>(':scope > .place-frame'), index = frame?.querySelector<HTMLElement>(':scope > .place-index');
  if (!frame || !index || place === 'home') return;
  const name = h('b', {class: 'fold-name'}), within = h('span', {class: 'fold-within'});
  const key = h('button', {type: 'button', class: 'index-fold', 'aria-expanded': 'false', 'aria-label': label}, name, within, mark('down'));
  frame.prepend(key);
  let was = '';
  const open = (on: boolean) => { frame.toggleAttribute('data-unfolded', on); key.setAttribute('aria-expanded', String(on)); };
  const read = () => {
    const of = index.querySelector('.index-name')?.textContent?.trim() ?? '';
    const now = index.querySelector(':is(.index-row, .index-line)[aria-current]:not([aria-current="false"]) .index-word, .index-row[aria-current]:not([aria-current="false"])')?.textContent?.trim() ?? '';
    const whole = !!index.querySelector('.index-name[aria-current="true"]');
    const said = UNNAMED.has(place) && now ? now : of || label, beside = UNNAMED.has(place) && now ? of : '';
    if (name.textContent !== said) name.textContent = said;
    if (within.textContent !== beside) within.textContent = beside;
    // With none in hand, nor the whole of it, there is nothing to fold it over.
    frame.toggleAttribute('data-none', !now && !whole);
    if (now !== was && was) open(false);
    was = now;
  };
  new MutationObserver(read).observe(index, {subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: ['aria-current']});
  read();
  key.addEventListener('click', () => open(!frame.hasAttribute('data-unfolded')));
  // The one in hand already, pressed: that is what one came for.
  index.addEventListener('click', (e) => { if ((e.target as Element).closest('.index-row[aria-current]:not([aria-current="false"])')) open(false); });
  frame.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || e.defaultPrevented || !frame.hasAttribute('data-unfolded')) return;
    e.preventDefault();
    open(false);
    key.focus({preventScroll: true});
  });
}
