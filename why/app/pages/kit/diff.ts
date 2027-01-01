import {h} from '../../ui/dom.ts';
import type {DiffLine, FileDiff} from '../../../repo/history.ts';
import {lineKey, type ReviewLine} from '../../../api/review-lines.ts';
import {shownPath} from '../../../repo/issues.ts';
import {t, tn} from '../../../text/i18n.ts';

interface DiffWays {
  /** What is compared with what, whole: where one had read to in it is come back to. */
  key: string;
  /** A file's name leads to it, at the first line changed. */
  open?(path: string, line: number): void;
  /** Lines picked out to write about, and what hears of them; absent, none can be. */
  marks?: readonly ReviewLine[];
  onMarks?(lines: ReviewLine[]): void;
  /** Lines something written is about. */
  linked?: readonly ReviewLine[];
}
interface Row { ref: ReviewLine; key: string; element: HTMLElement; number: HTMLElement; file: number; at: number }

/** The files drawn whole at first; past them, and past this many lines, a file waits behind how much there is of it. */
const OPEN = 3, LONG = 400;
const readTo = new Map<string, {top: number; left: number}>(), opened = new Map<string, Set<string>>();
function kept<V>(map: Map<string, V>, key: string, fresh: V): V {
  const value = map.get(key) ?? fresh;
  map.delete(key);
  map.set(key, value);
  if (map.size > 48) map.delete(map.keys().next().value!);
  return value;
}

/** What a line taken away and the one in its place do not share: where it starts and ends in each. None, when they share too little to be one line changed. */
function changedPart(was: string, now: string): [[number, number], [number, number]] | null {
  const least = Math.min(was.length, now.length);
  let head = 0, tail = 0;
  while (head < least && was[head] === now[head]) head++;
  while (tail < least - head && was[was.length - 1 - tail] === now[now.length - 1 - tail]) tail++;
  return (head + tail) * 3 < Math.max(was.length, now.length) ? null : [[head, was.length - tail], [head, now.length - tail]];
}
/** Of a file's lines, the part of each that changed within it. */
function within(lines: readonly DiffLine[]): Map<DiffLine, [number, number]> {
  const out = new Map<DiffLine, [number, number]>();
  for (let i = 0; i < lines.length;) {
    let d = i;
    while (lines[d]?.kind === 'del') d++;
    let a = d;
    while (lines[a]?.kind === 'add') a++;
    for (let k = 0; k < Math.min(d - i, a - d); k++) {
      const was = lines[i + k]!, now = lines[d + k]!, part = changedPart(was.text, now.text);
      if (!part) continue;
      if (part[0][1] > part[0][0]) out.set(was, part[0]);
      if (part[1][1] > part[1][0]) out.set(now, part[1]);
    }
    i = Math.max(a, i + 1);
  }
  return out;
}

/** How many lines files gained and lost. */
export const totals = (files: readonly FileDiff[]) => files.reduce((n, f) => ({
  add: n.add + (f.added ?? f.lines.filter((l) => l.kind === 'add').length), del: n.del + (f.removed ?? f.lines.filter((l) => l.kind === 'del').length)}), {add: 0, del: 0});

/**
 * What changed, file under file on one paper. A line is picked out by its number: pressed, drawn along, or with Shift
 * and the arrows; what is picked goes to `onMarks`.
 */
export function diff(files: readonly FileDiff[], ways: DiffWays): {element: HTMLElement; reveal(line: ReviewLine): boolean; clear(): void} {
  const element = h('div', {class: 'diff', role: 'region', 'aria-label': t('What changed'), tabindex: '0'}), sheet = h('div', {class: 'diff-sheet'});
  const open = kept(opened, ways.key, new Set<string>()), rows: Row[] = [], of = new WeakMap<Element, Row>();
  const marked = new Map(ways.marks?.map((l) => [lineKey(l), l])), linked = new Set(ways.linked?.map(lineKey));
  /** Begun at, and what was picked before it. */
  let stroke: {first: Row; before: Map<string, ReviewLine>; add: boolean; id?: number} | null = null;
  const paint = () => {
    for (const r of rows) {
      r.number.setAttribute(ways.onMarks ? 'aria-pressed' : 'data-held', String(marked.has(r.key)));
      r.element.classList.toggle('picked', marked.has(r.key) || linked.has(r.key));
    }
  };
  /** From where the stroke began to `to`, within one file. */
  const along = (to: Row) => {
    if (!stroke || to.file !== stroke.first.file) return;
    marked.clear();
    for (const [k, l] of stroke.before) marked.set(k, l);
    const [from, end] = [stroke.first.at, to.at].sort((a, b) => a - b);
    for (const r of rows.slice(from, end! + 1)) if (stroke.add) marked.set(r.key, r.ref); else marked.delete(r.key);
    paint();
  };
  const tell = () => ways.onMarks?.([...marked.values()]);
  const begin = (first: Row, id?: number) => { stroke = {first, before: new Map(marked), add: !marked.has(first.key), id}; };
  const into = (row: Row) => {
    const box = row.element.getBoundingClientRect(), view = element.getBoundingClientRect();
    if (box.top < view.top + 24) element.scrollTop += box.top - view.top - 24; else if (box.bottom > view.top + element.clientHeight - 24) element.scrollTop += box.bottom - view.top - element.clientHeight + 24;
  };
  const focus = (row: Row) => {
    for (const r of rows) r.number.tabIndex = r === row ? 0 : -1;
    row.number.focus({preventScroll: true});
    into(row);
  };

  const lineOf = (f: FileDiff, file: number, l: DiffLine, part?: [number, number]): HTMLElement => {
    if (l.kind === 'hunk') return h('div', {class: 'diff-line between'}, h('span', {class: 'diff-number'}, '…'));
    const side = l.kind === 'del' ? 'old' as const : 'new' as const, n = (side === 'old' ? l.old : l.new) ?? l.at;
    const ref = n ? {path: f.path, side, line: n} : null;
    const number = h(ref && ways.onMarks ? 'button' : 'span', {class: 'diff-number', ...(ref && ways.onMarks ? {type: 'button', tabindex: rows.length ? '-1' : '0',
      'aria-label': side === 'old' ? t('Line {n} of {file}, as it was', {n: ref.line, file: f.path}) : t('Line {n} of {file}', {n: ref.line, file: f.path})} : {})}, n ? String(n) : '');
    const words = h('span', {class: 'diff-words'}, ...(part ? [l.text.slice(0, part[0]), h('mark', {}, l.text.slice(...part)), l.text.slice(part[1])] : [l.text]));
    const line = h('div', {class: `diff-line ${l.kind}`}, number, h('span', {class: 'diff-sign', 'aria-hidden': 'true'}, l.kind === 'add' ? '+' : l.kind === 'del' ? '−' : ''), words);
    if (ref) { const row: Row = {ref, key: lineKey(ref), element: line, number, file, at: rows.length}; rows.push(row); of.set(line, row); }
    return line;
  };
  const fileOf = (f: FileDiff, file: number) => {
    const first = f.lines.find((l) => l.kind === 'add' || l.kind === 'del'), at = first?.new ?? first?.at ?? 1;
    const name = ways.open && f.status !== 'removed' ? h('button', {type: 'button', class: 'leads'}, shownPath(f.path)) : h('span', {}, shownPath(f.path));
    if (name instanceof HTMLButtonElement) name.addEventListener('click', () => ways.open!(f.path, at));
    const head = h('h3', {class: 'diff-name'}, name, f.status === 'removed' ? h('span', {class: 'muted'}, ` ${t('deleted')}`) : null);
    const section = h('section', {class: 'diff-file'}, head);
    if (f.binary) { section.append(h('p', {class: 'diff-note'}, t('Not text'))); return section; }
    const draw = () => {
      const part = within(f.lines);
      section.append(...f.lines.map((l, i) => (l.kind === 'hunk' && !i ? null : lineOf(f, file, l, part.get(l)))).filter((x) => x !== null),
        ...(f.more ? [h('p', {class: 'diff-note'}, tn('{n} more line', '{n} more lines', f.more))] : []));
    };
    if (open.has(f.path) || file < OPEN && f.lines.length <= LONG) draw();
    else {
      const all = h('button', {type: 'button', class: 'leads'}, tn('Show {n} line', 'Show {n} lines', f.lines.length + f.more)), note = h('p', {class: 'diff-note'}, all);
      // Drawn later, its lines take their place among the others.
      all.addEventListener('click', () => { open.add(f.path); again(); head.querySelector<HTMLElement>('.leads')?.focus({preventScroll: true}); });
      section.append(note);
    }
    return section;
  };
  const again = () => { rows.length = 0; sheet.replaceChildren(...files.map(fileOf)); paint(); };

  if (ways.onMarks) {
    sheet.addEventListener('pointerdown', (e) => {
      const row = of.get((e.target as Element).closest('.diff-line')!);
      if (!row || e.button || !(e.target as Element).closest('.diff-number')) return;
      e.preventDefault();
      if (e.shiftKey && stroke) along(row); else { begin(row, e.pointerId); along(row); }
      stroke!.id = e.pointerId;
      row.number.setPointerCapture(e.pointerId);
      for (const r of rows) r.number.tabIndex = r === row ? 0 : -1;
      row.number.focus({preventScroll: true});
    });
    sheet.addEventListener('pointermove', (e) => {
      if (stroke?.id !== e.pointerId) return;
      const row = of.get(document.elementFromPoint(e.clientX, e.clientY)?.closest('.diff-line') as Element);
      if (row) along(row);
    });
    sheet.addEventListener('pointerup', (e) => { if (stroke?.id === e.pointerId) { delete stroke.id; tell(); } });
    sheet.addEventListener('pointercancel', (e) => {
      if (stroke?.id !== e.pointerId) return;
      marked.clear();
      for (const [k, l] of stroke.before) marked.set(k, l);
      stroke = null;
      paint();
    });
    sheet.addEventListener('keydown', (e) => {
      const row = of.get((e.target as Element).closest('.diff-line')!);
      if (!row || e.target !== row.number || e.ctrlKey || e.metaKey || e.altKey) return;
      if (e.key === ' ' || e.key === 'Enter') { e.preventDefault(); begin(row); along(row); tell(); return; }
      const to = e.key === 'ArrowDown' ? rows[row.at + 1] : e.key === 'ArrowUp' ? rows[row.at - 1] : e.key === 'Home' ? rows[0] : e.key === 'End' ? rows.at(-1) : undefined;
      if (!to) return;
      e.preventDefault();
      if (e.shiftKey && to.file === row.file) { if (!stroke) { begin(row); stroke!.add = true; } along(to); tell(); } else stroke = null;
      focus(to);
    });
  }
  // Copied across lines, it is the lines' own words, without numbers or signs.
  element.addEventListener('copy', (e) => {
    const sel = getSelection();
    if (!sel?.rangeCount || sel.isCollapsed || !e.clipboardData) return;
    const range = sel.getRangeAt(0), words = [...sheet.querySelectorAll('.diff-words')].filter((w) => range.intersectsNode(w));
    if (words.length < 2) return;
    e.preventDefault();
    e.clipboardData.setData('text/plain', words.map((w) => {
      const r = document.createRange();
      r.selectNodeContents(w);
      if (w.contains(range.startContainer)) r.setStart(range.startContainer, range.startOffset);
      if (w.contains(range.endContainer)) r.setEnd(range.endContainer, range.endOffset);
      return r.toString();
    }).join('\n'));
  });
  element.append(sheet);
  again();
  const at = kept(readTo, ways.key, {top: 0, left: 0});
  let led = false;
  requestAnimationFrame(() => {
    if (!led) { element.scrollTop = at.top; element.scrollLeft = at.left; }
    element.addEventListener('scroll', () => { if (element.isConnected) { at.top = element.scrollTop; at.left = element.scrollLeft; } }, {passive: true});
  });
  return {element, clear: () => { marked.clear(); stroke = null; paint(); }, reveal(line) {
    if (!open.has(line.path) && !rows.some((r) => r.ref.path === line.path)) { open.add(line.path); again(); }
    const row = rows.find((r) => r.key === lineKey(line));
    if (!row) return false;
    led = true;
    requestAnimationFrame(() => { element.scrollLeft = 0; into(row); if (ways.onMarks) focus(row); });
    return true;
  }};
}
