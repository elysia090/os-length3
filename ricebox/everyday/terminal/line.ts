// A line at a time: what a shell prints, for a view that lays lines out itself.
import {Parser} from './parser.ts';
import {PLAIN, runs, sgr, Styles, type Run, type Style} from './style.ts';

/**
 * A line at a time, as the Prompt shows what a shell prints (output.ts): letters with their colours, the line under way
 * rewritten as a terminal rewrites it (a carriage return goes back to its start, a backspace a letter back, erasing to
 * its end, going sideways), each line ended handed on with its runs. What moves between lines (up, to a place) is
 * not a line's, and is let go of.
 */
export class LineState {
  /** A line grows no longer than this: what comes after goes on the next, as on a terminal of that many columns. The
   * line is read whole each time it grows, and a program may send the cursor any distance. */
  static readonly LONGEST = 1 << 15;
  readonly styles = new Styles();
  #chars: string[] = [];
  #st: number[] = [];
  /** Letters added at the line's end in one style (`#tailSt`), not yet read into #chars: most lines are only that, and
   * are handed on as they came, never a letter at a time. */
  #tail = '';
  #tailSt = 0;
  #x = 0;
  #style: Style = PLAIN;
  #id = 0;
  /** Changed otherwise than by letters added at its end since `rewritten` was last asked. */
  #rewrote = false;
  readonly #parser: Parser;
  readonly ended: (runs: Run[]) => void;
  /** Whole lines in one style, each with its line feed (`text`), handed on at once where they come so (a flood). */
  readonly endedLines: (text: string, st: number) => void;

  constructor(ended: (runs: Run[]) => void, endedLines?: (text: string, st: number) => void) {
    this.ended = ended;
    this.endedLines = endedLines ?? ((text, st) => { for (const line of text.slice(0, -1).split('\n')) ended(line ? [{text: line, st}] : []); });
    this.#parser = new Parser({
      print: (t) => this.#print(t),
      control: (c) => this.#control(c),
      esc: () => {},
      csi: (ps, mark, final) => this.#csi(ps, mark, final),
      osc: () => {},
      charset: () => {},
      lines: (t) => this.endedLines(t, this.#id),
    });
  }

  write(text: string) { this.#parser.write(text); }

  /** The line under way, as runs. */
  get runs(): Run[] {
    const rs = runs(this.#chars, this.#st);
    if (!this.#tail) return rs;
    const last = rs.at(-1);
    if (last && last.st === this.#tailSt) last.text += this.#tail; else rs.push({text: this.#tail, st: this.#tailSt});
    return rs;
  }
  /** The line under way, as plain text. */
  get text(): string { return this.#chars.join('') + this.#tail; }
  /** Whether the line under way was rewritten (not only added to) since last asked. */
  rewritten(): boolean { const r = this.#rewrote; this.#rewrote = false; return r; }
  /** The line under way let go of (taken back, cleared). */
  clear() { this.#chars = []; this.#st = []; this.#tail = ''; this.#x = 0; this.#rewrote = true; }

  /** The letters added at the end read into the line's, before anything else is done to it. */
  #settle() {
    for (const ch of this.#tail) { this.#chars.push(ch); this.#st.push(this.#tailSt); }
    this.#tail = '';
  }

  #print(text: string) {
    // At the line's end (where nearly every letter is written): added as it came.
    if (this.#x === this.#chars.length + this.#tail.length && !/[\ud800-\udfff]/.test(text)) {
      if (this.#tail && this.#tailSt !== this.#id) this.#settle();
      this.#tail += text;
      this.#tailSt = this.#id;
      this.#x += text.length;
      if (this.#x >= LineState.LONGEST) this.#over();
      return;
    }
    this.#settle();
    for (const ch of text) {
      if (this.#x < this.#chars.length) this.#rewrote = true;
      while (this.#chars.length < this.#x) { this.#chars.push(' '); this.#st.push(0); }
      this.#chars[this.#x] = ch;
      this.#st[this.#x] = this.#id;
      if (++this.#x >= LineState.LONGEST) this.#over();
    }
  }
  #over() {
    this.ended(this.runs);
    this.#chars = []; this.#st = []; this.#tail = ''; this.#x = 0;
  }

  #control(c: string) {
    if (c === '\n') {
      this.#over();
      return;
    }
    this.#settle();
    if (c === '\r') this.#x = 0;
    else if (c === '\b') this.#x = Math.max(0, this.#x - 1);
    else if (c === '\t') this.#print(' '.repeat(8 - (this.#x % 8)));
  }

  #csi(ps: number[][], mark: string, final: string) {
    if (mark) return;
    const n = (ps[0]?.[0] ?? 0) || 1;
    if (final !== 'm') this.#settle();
    if (final === 'm') { this.#style = sgr(this.#style, ps.length ? ps : [[0]]); this.#id = this.styles.id(this.#style); }
    else if (final === 'K') {
      const how = ps[0]?.[0] ?? 0;
      if (how === 0) { this.#chars.length = Math.min(this.#chars.length, this.#x); this.#st.length = this.#chars.length; }
      else for (let x = 0; x < (how === 1 ? Math.min(this.#x + 1, this.#chars.length) : this.#chars.length); x++) this.#chars[x] = ' ';
      if (how === 2) { this.#chars = []; this.#st = []; }
      this.#rewrote = true;
    } else if (final === 'C') this.#x = Math.min(this.#x + n, LineState.LONGEST - 1);
    else if (final === 'D') this.#x = Math.max(0, this.#x - n);
    else if (final === 'G') this.#x = Math.min(n, LineState.LONGEST) - 1;
  }
}
