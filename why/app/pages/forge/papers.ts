import {h} from '../../ui/dom.ts';
import {t} from '../../../text/i18n.ts';

// The papers a repo has open, one in front on Forge's one paper: a file, and beside it, when it is asked for, a second
// one (the same file again, or the Agent's). Those behind stay in the document, hidden: a text taken out of it loses
// what Undo would take back. Each is a stroke at the index's foot, the one in front the full one.

export interface Piece {
  readonly element: HTMLElement;
  readonly name: string;
  focus(): void;
}
interface Ways {
  /** Another came in front, or one came or went. */
  changed(): void;
  /** Asked to put one away. */
  close(key: string): void;
}

export class Papers {
  readonly element: HTMLElement;
  private readonly pieces = new Map<string, Piece>();
  private row: string[] = [];
  private front: string | null = null;
  private side: string | null = null;
  private readonly strokes: HTMLElement;
  private readonly ways: Ways;

  constructor(label: string, strokes: HTMLElement, ways: Ways) {
    this.strokes = strokes;
    this.ways = ways;
    this.element = h('div', {class: 'papers', role: 'group', 'aria-label': label, tabindex: '-1', hidden: ''});
    // Escape leaves the text for the papers: there the arrows go along them, and Enter goes in again.
    this.element.addEventListener('keydown', (e) => {
      if (e.isComposing || e.defaultPrevented) return;
      if (e.key === 'Escape' && e.target !== this.element) { e.preventDefault(); e.stopPropagation(); this.element.focus({preventScroll: true}); return; }
      if (e.target !== this.element || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;
      if (e.key === 'Enter') { e.preventDefault(); this.focus(); }
      else if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') { e.preventDefault(); this.step(e.key === 'ArrowRight' ? 1 : -1); }
    });
  }

  get held() { return this.front; }
  get beside() { return this.side; }
  /** All of them, in the order they were laid. */
  get keys(): readonly string[] { return this.row; }
  has(key: string) { return this.pieces.has(key); }
  piece(key: string) { return this.pieces.get(key) ?? null; }

  /** `key` laid behind the one in front, in the order after it; or `instead` of another, where that lay. */
  lay(key: string, piece: Piece, instead?: string) {
    if (this.pieces.has(key)) return;
    this.pieces.set(key, piece);
    const was = instead === undefined ? -1 : this.row.indexOf(instead);
    if (was >= 0) {
      this.pieces.delete(instead!);
      this.row.splice(was, 1, key);
      if (this.front === instead) this.front = key;
      if (this.side === instead) this.side = key;
    } else this.row.splice(this.front ? this.row.indexOf(this.front) + 1 : this.row.length, 0, key);
    this.element.append(piece.element);
    this.changed();
  }
  /** Put away; the one before it comes in front if it was. */
  lift(key: string) {
    const piece = this.pieces.get(key), at = this.row.indexOf(key);
    if (!piece) return;
    const hand = piece.element.contains(document.activeElement);
    this.pieces.delete(key);
    this.row.splice(at, 1);
    if (this.side === key) this.side = null;
    if (this.front === key) this.front = this.row.filter((k) => k !== this.side)[Math.max(0, at - 1)] ?? null;
    piece.element.remove();
    this.changed();
    if (hand) this.element.focus({preventScroll: true});
  }
  /** `key` in front; `keyboard`: in it too. */
  take(key: string, keyboard = false) {
    if (!this.pieces.has(key)) return;
    if (this.side === key) { if (keyboard) this.pieces.get(key)!.focus(); return; }
    if (this.front !== key) { this.front = key; this.changed(); }
    if (keyboard) this.focus();
  }
  /** `key` at the right of the one in front, or none. */
  put(key: string | null) {
    if (this.side === key) return;
    this.side = key;
    if (key !== null && this.front === key) this.front = this.row.find((k) => k !== key) ?? null;
    this.changed();
  }
  focus() { if (this.front) this.pieces.get(this.front)?.focus(); else this.element.focus({preventScroll: true}); }

  private step(by: number) {
    const row = this.row.filter((k) => k !== this.side), at = row.indexOf(this.front ?? ''), to = row[at + by];
    if (to !== undefined) this.take(to);
  }
  private changed() { this.draw(); this.ways.changed(); }
  /** On the paper, or another repo's are. */
  show(on: boolean) { this.element.hidden = !on; if (on) this.draw(); }
  renamed(label: string) { this.element.setAttribute('aria-label', label); }

  private draw() {
    for (const [key, {element}] of this.pieces) {
      element.hidden = key !== this.front && key !== this.side;
      element.toggleAttribute('data-beside', key === this.side);
    }
    this.element.toggleAttribute('data-two', this.side !== null && this.front !== null);
    if (this.element.hidden) return;
    const row = this.row.filter((k) => k !== this.side);
    this.strokes.replaceChildren(...(row.length < 2 ? [] : row).map((key) => {
      const {name} = this.pieces.get(key)!;
      const b = h('button', {type: 'button', 'aria-label': name, title: name, 'aria-current': String(key === this.front)});
      b.addEventListener('click', () => this.take(key, true));
      b.addEventListener('auxclick', (e) => { if (e.button === 1) { e.preventDefault(); this.ways.close(key); } });
      return b;
    }));
  }
}
export const papersLabel = (repo: string) => t('Files in {name}', {name: repo});
