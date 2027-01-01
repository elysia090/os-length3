import {t} from '../../../text/i18n.ts';
import {openMenu, type Menu, type MenuLine} from '../kit/menu.ts';

// What a text under the hand can have done to it: the same slip as anywhere, at the pointer or the caret's line.

type Direction = 'forward' | 'backward' | 'none';
type Selection = {value: string; selectionStart: number; selectionEnd: number; selectionDirection: Direction};
type Edit = 'Cut' | 'Copy' | 'Paste';
export const selectionOf = (area: Selection): Selection => ({
  value: area.value, selectionStart: area.selectionStart, selectionEnd: area.selectionEnd, selectionDirection: area.selectionDirection,
});
export const sameSelection = (a: Selection, b: Selection) =>
  a.value === b.value && a.selectionStart === b.selectionStart && a.selectionEnd === b.selectionEnd && a.selectionDirection === b.selectionDirection;

type Clipboard = Pick<globalThis.Clipboard, 'readText' | 'writeText'>;
type Plan = {kind: 'done' | 'stale' | 'denied'} | {kind: 'replace'; text: string};

/** Clipboard access can outlast the menu, file ownership or range. Only the caller can apply a still-owned plan. */
export async function clipboardEdit(edit: Edit, selection: Selection, clipboard: Clipboard | undefined, owned: () => boolean): Promise<Plan> {
  if (!owned()) return {kind: 'stale'};
  try {
    if (!clipboard) return {kind: 'denied'};
    if (edit === 'Paste') {
      const text = await clipboard.readText();
      return !owned() ? {kind: 'stale'} : text ? {kind: 'replace', text} : {kind: 'done'};
    }
    const {value, selectionStart, selectionEnd} = selection;
    if (selectionStart === selectionEnd) return {kind: 'done'};
    await clipboard.writeText(value.slice(selectionStart, selectionEnd));
    return !owned() ? {kind: 'stale'} : edit === 'Cut' ? {kind: 'replace', text: ''} : {kind: 'done'};
  } catch { return {kind: owned() ? 'denied' : 'stale'}; }
}

function linesFor(area: HTMLTextAreaElement, selected: Selection, owns: () => boolean): MenuLine[] {
  const run = (edit: Edit) => async (menu: Menu) => {
    const result = await clipboardEdit(edit, selected, navigator.clipboard, owns);
    if (result.kind === 'denied') { menu.say(t('Clipboard access unavailable. No text was changed.')); return; }
    menu.close(true);
    if (result.kind !== 'replace' || area.readOnly || !owns()) return;
    area.focus({preventScroll: true});
    area.setSelectionRange(selected.selectionStart, selected.selectionEnd, selected.selectionDirection);
    // Prefer the native edit and its undo stack; otherwise the real editor must hear a normal input event.
    const native = result.text ? document.execCommand('insertText', false, result.text) : document.execCommand('delete');
    if (!native) {
      area.setRangeText(result.text, selected.selectionStart, selected.selectionEnd, 'end');
      area.dispatchEvent(new Event('input', {bubbles: true}));
    }
  };
  const some = selected.selectionStart !== selected.selectionEnd;
  return [
    ...(some && !area.readOnly ? [{word: t('Cut'), stay: true, go: run('Cut')}] : []),
    ...(some ? [{word: t('Copy'), stay: true, go: run('Copy')}] : []),
    ...(area.readOnly ? [] : [{word: t('Paste'), stay: true, go: run('Paste')}]),
    ...(selected.value ? [{word: t('Select All'), go: () => { area.focus({preventScroll: true}); area.select(); }}] : []),
  ];
}

const showable = (el: HTMLElement) => el.isConnected && !el.closest('[hidden], [inert]');

/**
 * `owner`'s other button, Shift+F10 and the menu key bring the slip out for the text it has now (`current`; none, only
 * `more`, its paper's own deeds). A field hushed or read key by key is left to what reads it.
 */
export function editMenu(owner: HTMLElement, current: () => HTMLTextAreaElement | null, more: () => MenuLine[] = () => []): () => void {
  const listening = new AbortController(), {signal} = listening;
  let out: Menu | null = null;
  const open = (at: {x: number; y: number}) => {
    const area = current(), held = !!area?.closest('[data-raw], [data-hushed]');
    const selected = area && selectionOf(area);
    const owns = () => !!area && current() === area && showable(area) && !area.disabled && sameSelection(area, selected!);
    const own = area && selected && !held && !area.disabled ? linesFor(area, selected, owns) : [];
    const [first, ...rest] = more();
    const lines = [...own, ...(first ? [{...first, apart: own.length > 0}, ...rest] : [])];
    if (lines.length) out = openMenu(at, t('Edit text'), lines);
  };
  const mine = (at: EventTarget | null) => at instanceof HTMLElement && !at.closest('button, a, input, select, [contenteditable]');
  // Right-pressing outside the current selection may otherwise collapse it before the menu.
  owner.addEventListener('pointerdown', (e) => { if (e.button === 2 && mine(e.target) && current()) e.preventDefault(); }, {signal, capture: true});
  owner.addEventListener('contextmenu', (e) => {
    if (!mine(e.target)) return;
    e.preventDefault();
    e.stopPropagation();
    open({x: e.clientX, y: e.clientY});
  }, {signal});
  owner.addEventListener('keydown', (e) => {
    if (e.isComposing || e.key !== 'ContextMenu' && !(e.shiftKey && e.key === 'F10') || !mine(e.target)) return;
    e.preventDefault();
    e.stopPropagation();
    const r = (e.target as HTMLElement).getBoundingClientRect();
    open({x: r.left, y: r.top + 24});
  }, {signal});
  return () => { out?.close(); listening.abort(); };
}
