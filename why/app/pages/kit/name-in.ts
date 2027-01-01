import {h} from '../../ui/dom.ts';
import {nudge} from '../../ui/motion.ts';
import {errorText} from '../../../api/errors.ts';
import {t} from '../../../text/i18n.ts';

export interface NameWays {
  /** What it is called by to a reader who cannot see it. */
  label: string;
  /** What will be named, shown till its first letter. */
  ghost?: string;
  /** Its ending, kept out of what is written (a file's .md) unless the whole name is written over. */
  ending?: string;
  /** Written: Enter, or the hand gone elsewhere. What it throws is said by `refused`. */
  keep(name: string): Promise<unknown> | unknown;
  /** Put back as it was, or nothing written. `onward`: the keyboard is still the name's to give on. */
  back(onward: boolean): void;
  /** A name it cannot be: said where the reason stands, the words staying to be put right. */
  refused?(why: string | null, error?: unknown): void;
  /** Heard at every letter. */
  written?(name: string): void;
}

/** The name is another's already; in the same index, that one's line says so. */
export class Taken extends Error {
  readonly name: string;
  constructor(name: string) { super(t('Taken')); this.name = name; }
}

/**
 * A name being written, the one way for every name in a line: a new one, or one put right. It is written where it
 * stands and as large; Enter keeps it, and so does going elsewhere; Escape puts it back. A name it cannot be stays
 * under the hand with the reason beside it, and is put back if one leaves it so.
 */
export function nameIn(was: string, ways: NameWays): HTMLElement {
  const end = ways.ending && was.endsWith(ways.ending) && was.length > ways.ending.length ? ways.ending : '';
  const stem = end ? was.slice(0, -end.length) : was;
  const field = h('span', {class: 'name-in', role: 'textbox', 'aria-label': ways.label, spellcheck: 'false', autocapitalize: 'off', enterkeyhint: 'done'}, stem);
  if (ways.ghost) field.dataset.placeholder = ways.ghost;
  field.contentEditable = 'plaintext-only';
  if (field.contentEditable !== 'plaintext-only') field.contentEditable = 'true';
  const element = h('span', {class: 'name-writing'}, field, end);
  let over = false, going = false;
  const said = () => (field.textContent ?? '').replace(/\s+/g, ' ').trim();
  const go = async (leaving: boolean) => {
    if (over || going) return;
    // A name given its own ending says the whole of it.
    const words = said(), name = words && end && !/\.[^./]+$/.test(words) ? words + end : words;
    if (!words || name === was) { over = true; ways.back(!leaving); return; }
    going = true;
    ways.refused?.(null);
    element.setAttribute('aria-busy', 'true');
    try { await ways.keep(name); over = true; } catch (e) {
      going = false;
      if (leaving || !element.isConnected) { over = true; ways.back(false); return; }
      ways.refused?.(errorText(e), e);
      field.setAttribute('aria-invalid', 'true');
      field.focus();
      nudge(element);
    } finally { element.removeAttribute('aria-busy'); }
  };
  field.addEventListener('beforeinput', (e) => { if (going) e.preventDefault(); });
  field.addEventListener('input', () => { field.removeAttribute('aria-invalid'); ways.refused?.(null); ways.written?.(said()); });
  field.addEventListener('paste', (e) => {
    e.preventDefault();
    const text = (e.clipboardData?.getData('text/plain') ?? '').replace(/\s+/g, ' '), range = getSelection()?.getRangeAt(0);
    range?.deleteContents();
    range?.insertNode(document.createTextNode(text));
    getSelection()?.collapseToEnd();
    field.dispatchEvent(new Event('input', {bubbles: true}));
  });
  field.addEventListener('keydown', (e) => {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === 'Enter') { e.preventDefault(); e.stopPropagation(); void go(false); }
    else if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); if (!going && !over) { over = true; ways.back(true); } }
    else if (e.key === 'Tab') return;
    else e.stopPropagation();
  });
  const whole = () => {
    if (!element.isConnected) { document.removeEventListener('selectionchange', whole); return; }
    const s = getSelection();
    field.classList.toggle('whole', !!s && field.contains(s.anchorNode) && !!field.textContent && s.toString() === field.textContent);
  };
  field.addEventListener('focus', () => document.addEventListener('selectionchange', whole));
  field.addEventListener('blur', () => { if (element.isConnected) void go(true); });
  for (const held of ['pointerdown', 'click', 'contextmenu', 'dragstart'] as const) element.addEventListener(held, (e) => e.stopPropagation());
  return element;
}

/** The keyboard put in the name just laid out, what is there chosen, to be written over. */
export function writeName(element: HTMLElement) {
  const field = element.querySelector<HTMLElement>('.name-in');
  if (!field) return;
  field.focus({preventScroll: true});
  if (field.firstChild) getSelection()?.selectAllChildren(field);
}
/** A file's ending, kept as its name is written over. */
export const endingOf = (name: string) => { const dot = name.lastIndexOf('.'); return dot > 0 ? name.slice(dot) : ''; };
