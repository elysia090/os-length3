// Cut, Copy and Paste of a text under the hand, as plans: reading the clipboard takes as long as the person's answer
// to the browser, and the text may be another by then.

type Direction = 'forward' | 'backward' | 'none';
export type Selection = {value: string; selectionStart: number; selectionEnd: number; selectionDirection: Direction};
export type Edit = 'Cut' | 'Copy' | 'Paste';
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
