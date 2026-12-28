// Typed with the keyboard on nothing to write in, a letter goes where this place's things are written: the next TODO on
// Home, the document in hand on Forge, the reply on Server and in Inbox. Escape gives the keyboard back to where it was,
// what was written kept there.

/** A letter typed with no Ctrl, Alt or ⌘ (a space is a button's, / the search's), or the start of a conversion. */
export const letter = (e: KeyboardEvent) =>
  !e.ctrlKey && !e.metaKey && !e.altKey && (e.key.length === 1 && e.key !== ' ' && e.key !== '/' || e.key === 'Process');

const field = (at: Element | null): at is HTMLElement =>
  at instanceof HTMLElement && (at.isContentEditable || at.matches('input, textarea, select'));
/** Whether the keyboard is in something written in. */
export const writing = () => field(document.activeElement);

/** Something out over the page says so on what brought it out: while it is, the keys are its own. */
const OVER = '[aria-haspopup][aria-expanded="true"], .look, .tree.open, dialog[open], .forge-menu:not([hidden])';

/** Each place's way to its line: the field to write in, or nothing where there is none now. */
const lines = new WeakMap<Element, () => HTMLElement | null>();
/** Where the keyboard was before a letter took it to the line. */
let from: Element | null = null;

/** What is typed on nothing, while `place` is on the page, goes into the field `line` gives. */
export function writesInto(place: HTMLElement, line: () => HTMLElement | null) {
  place.dataset.writes = '';
  lines.set(place, line);
}

const current = () => [...document.querySelectorAll<HTMLElement>('#page:not([inert]) [data-writes]')].find((place) => place.getClientRects().length > 0);

// Heard last (the window's), so a control that has its own use for a key keeps it.
window.addEventListener('keydown', (e) => {
  if (e.defaultPrevented || e.isComposing) return;
  const at = e.target as Element | null;
  if (at?.closest?.('[data-raw]')) return;
  if (e.key === 'Escape') {
    if (!field(at) || !at.closest('[data-writes]')) return;
    const back = from?.isConnected && from !== document.body ? from as HTMLElement
      : document.querySelector<HTMLElement>('#page .forge-places-key');
    from = null;
    e.preventDefault();
    back?.focus({preventScroll: true});
    return;
  }
  if (!letter(e) || writing() || document.querySelector(OVER)) return;
  const place = current(), line = place && lines.get(place)?.();
  if (!line || line.matches(':disabled')) return;
  from = document.activeElement;
  // The field taken as the key goes down, the letter lands in it by itself.
  line.focus();
});
