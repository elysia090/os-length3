// A terminal's screen as programs speak to it (VT100 and xterm's additions): what a program writes, kept as a grid of
// letters, each with its style, a cursor, an alternate screen for whole-screen programs (vi, less, top), and the main
// screen's lines that scroll off its top.
import {Parser} from './parser.ts';
import {PLAIN, sgr, Styles, type Style} from './style.ts';

const unbounded = {columns: Infinity, rows: Infinity, controlUnits: Infinity, cellUnits: Infinity, styles: Infinity};
type ScreenLimits = Readonly<typeof unbounded>;
export const GUEST_SCREEN_LIMITS: ScreenLimits = Object.freeze({
  columns: 240, rows: 100, controlUnits: 128, cellUnits: 32, styles: 1024,
});

/** A fixed-budget guest screen with no scrollback or host-side OSC handling. */
export function guestScreen(columns: number, rows: number, reply?: (text: string) => void): Screen {
  return new Screen(columns, rows, undefined, reply, GUEST_SCREEN_LIMITS);
}

/** How many cells a letter takes: two for the wide ones of East Asian scripts and emoji, none for a mark joined to the
 * letter before it. */
export function width(cp: number): number {
  if (cp < 0x300) return 1;
  if ((cp >= 0x300 && cp <= 0x36f) || (cp >= 0x200b && cp <= 0x200f) || (cp >= 0xfe00 && cp <= 0xfe0f) || cp === 0x20d7 || (cp >= 0x1ab0 && cp <= 0x1aff) || (cp >= 0x1dc0 && cp <= 0x1dff) || (cp >= 0x20d0 && cp <= 0x20ff) || (cp >= 0xe0100 && cp <= 0xe01ef)) return 0;
  if ((cp >= 0x1100 && cp <= 0x115f) || (cp >= 0x2e80 && cp <= 0x303e) || (cp >= 0x3041 && cp <= 0x33ff) || (cp >= 0x3400 && cp <= 0x4dbf)
    || (cp >= 0x4e00 && cp <= 0x9fff) || (cp >= 0xa000 && cp <= 0xa4cf) || (cp >= 0xac00 && cp <= 0xd7a3) || (cp >= 0xf900 && cp <= 0xfaff)
    || (cp >= 0xfe30 && cp <= 0xfe4f) || (cp >= 0xff00 && cp <= 0xff60) || (cp >= 0xffe0 && cp <= 0xffe6) || (cp >= 0x1f300 && cp <= 0x1f64f)
    || (cp >= 0x1f900 && cp <= 0x1f9ff) || (cp >= 0x20000 && cp <= 0x3fffd)) return 2;
  return 1;
}

/** A row of the screen: a letter a cell (a wide letter's second cell is ''), each with its style; `wrapped`: it goes on
 * into the next row (a line longer than the screen is wide). */
export interface Row { chars: string[]; st: number[]; wrapped: boolean }
const blankRow = (cols: number, st = 0): Row => ({chars: Array<string>(cols).fill(' '), st: Array<number>(cols).fill(st), wrapped: false});

/** The DEC special graphics a program asks for with ESC ( 0: line drawing. */
const DRAWING: Record<string, string> = {j: '┘', k: '┐', l: '┌', m: '└', n: '┼', q: '─', t: '├', u: '┤', v: '┴', w: '┬', x: '│',
  a: '▒', '`': '◆', f: '°', g: '±', '~': '·', o: '⎺', p: '⎻', r: '⎼', s: '⎽', y: '≤', z: '≥', '{': 'π', '|': '≠', '}': '£'};

/** One screen's rows and where its cursor is. */
interface Buffer { rows: Row[]; x: number; y: number }

/**
 * A terminal's screen, `cols` by `rows`. What scrolls off the main screen's top is handed to `scrolled`; what the
 * program asks of the terminal (where the cursor is, what it is) is answered through `reply`.
 */
export class Screen {
  readonly styles: Styles;
  readonly #limits: ScreenLimits;
  cols: number;
  rows: number;
  /** The rows changed since the last drawing, to draw again; a scroll draws them all. */
  readonly dirty = new Set<number>();
  /** What the program set: the arrow keys sent as an application's (ESC O A), the cursor seen, the alternate screen,
   * pasting bracketed, a line feed also a carriage return (as the terminal's output is set, ONLCR). */
  appCursor = false;
  cursorShown = true;
  bracketed = false;
  newline = true;
  /** A program asked for the pointer's presses (it is a whole-screen program that reads them). */
  mouse = false;
  #main: Buffer;
  #alt: Buffer | null = null;
  #style: Style = PLAIN;
  #st = 0;
  #wrapNext = false;
  #autowrap = true;
  #insert = false;
  #top = 0;
  #bottom: number;
  #saved: {x: number; y: number; style: Style; g0: string; g1: string} | null = null;
  #g0 = 'B';
  #g1 = 'B';
  #shifted = false;
  #last = ' ';
  readonly #parser: Parser;

  readonly scrolled: (row: Row) => void;
  readonly reply: (text: string) => void;

  constructor(cols: number, rows: number, scrolled: (row: Row) => void = () => {},
    reply: (text: string) => void = () => {}, limits: ScreenLimits = unbounded) {
    this.#limits = limits;
    this.#checkSize(cols, rows);
    this.styles = new Styles(limits.styles);
    this.scrolled = scrolled;
    this.reply = reply;
    this.cols = cols;
    this.rows = rows;
    this.#bottom = rows - 1;
    this.#main = {rows: Array.from({length: rows}, () => blankRow(cols)), x: 0, y: 0};
    this.#parser = new Parser({
      print: (t) => this.#print(t),
      control: (c) => this.#control(c),
      esc: (c, inter) => this.#esc(c, inter),
      csi: (ps, mark, final, inter) => this.#csi(ps, mark, final, inter),
      osc: () => {},
      charset: (slot, set) => { if (slot === '(') this.#g0 = set; else if (slot === ')') this.#g1 = set; },
    }, limits.controlUnits);
    this.#all();
  }

  get #buf(): Buffer { return this.#alt ?? this.#main; }
  /** The rows as they stand now (the alternate screen's while a program has it). */
  get lines(): readonly Row[] { return this.#buf.rows; }
  get x(): number { return this.#buf.x; }
  get y(): number { return this.#buf.y; }
  /** Whether a whole-screen program has the alternate screen. */
  get alternate(): boolean { return this.#alt !== null; }
  /** The main screen's rows and its cursor's row, whichever screen is shown. */
  get main(): {rows: readonly Row[]; y: number} { return {rows: this.#main.rows, y: this.#main.y}; }

  write(text: string) { this.#parser.write(text); }
  discardPartial() { this.#parser.discardPartial(); }

  /** Cooked echo belongs to the page: never interpret local text as guest ANSI. */
  echoLine(text: string) {
    this.#print(text.replace(/[\u0000-\u001f\u007f-\u009f]/g, ''));
    this.#control('\r');
    this.#control('\n');
  }

  #checkSize(cols: number, rows: number) {
    const limits = this.#limits;
    if (limits !== unbounded && (!Number.isInteger(cols) || !Number.isInteger(rows) ||
        cols < 2 || rows < 1 || cols > limits.columns || rows > limits.rows)) {
      throw new RangeError('Guest terminal dimensions exceed the screen budget');
    }
  }

  /** As wide and as tall as `cols` by `rows`, what is there kept (cut, or blank where it grows). */
  resize(cols: number, rows: number) {
    this.#checkSize(cols, rows);
    for (const b of [this.#main, this.#alt]) {
      if (!b) continue;
      for (const r of b.rows) {
        if (r.chars.length > cols) {
          // In the bounded display, do not leave a two-cell glyph whose
          // continuation was clipped by the new right edge.
          if (this.#limits !== unbounded && r.chars[cols] === '' && width(r.chars[cols - 1]!.codePointAt(0) ?? 0) === 2) {
            r.chars[cols - 1] = ' ';
            r.st[cols - 1] = 0;
          }
          r.chars.length = cols;
          r.st.length = cols;
        }
        while (r.chars.length < cols) { r.chars.push(' '); r.st.push(0); }
      }
      while (b.rows.length > rows) {
        // The main screen loses its top rows to what scrolled off (the cursor's row stays), the alternate its bottom.
        if (b === this.#main && b.y > 0) { this.scrolled(b.rows.shift()!); b.y--; } else b.rows.pop();
      }
      while (b.rows.length < rows) b.rows.push(blankRow(cols));
      b.x = Math.min(b.x, cols - 1);
      b.y = Math.min(b.y, rows - 1);
    }
    this.cols = cols;
    this.rows = rows;
    this.#top = 0;
    this.#bottom = rows - 1;
    this.#wrapNext = false;
    this.#all();
  }

  /** The rows as text, their ends trimmed (what a test or a copy reads). */
  text(): string { return this.lines.map((r) => r.chars.join('').replace(/\s+$/, '')).join('\n').replace(/\n+$/, ''); }

  #all() { for (let i = 0; i < this.rows; i++) this.dirty.add(i); }

  #print(text: string) {
    const b = this.#buf;
    for (const ch of text) {
      const cp = ch.codePointAt(0)!;
      const set = this.#shifted ? this.#g1 : this.#g0;
      const shown = set === '0' ? DRAWING[ch] ?? ch : ch;
      const w = width(cp);
      if (w === 0) {
        // A joining mark goes onto the letter before it.
        const x = Math.max(0, this.#wrapNext ? b.x : b.x - 1);
        const chars = b.rows[b.y].chars;
        if (chars[x].length + shown.length <= this.#limits.cellUnits) {
          chars[x] += shown;
          this.dirty.add(b.y);
        }
        continue;
      }
      if (this.#wrapNext && this.#autowrap) {
        b.rows[b.y].wrapped = true;
        b.x = 0;
        this.#lineFeed();
      }
      this.#wrapNext = false;
      if (b.x + w > this.cols) {
        if (this.#autowrap) { b.rows[b.y].wrapped = true; b.x = 0; this.#lineFeed(); } else b.x = this.cols - w;
      }
      const row = b.rows[b.y];
      if (this.#insert) {
        row.chars.splice(b.x, 0, ...Array<string>(w).fill(' '));
        row.st.splice(b.x, 0, ...Array<number>(w).fill(this.#st));
        row.chars.length = this.cols;
        row.st.length = this.cols;
      }
      // A wide letter half overwritten loses its other half.
      if (row.chars[b.x] === '' && b.x > 0) row.chars[b.x - 1] = ' ';
      if (w === 1 && row.chars[b.x + 1] === '') row.chars[b.x + 1] = ' ';
      row.chars[b.x] = shown;
      row.st[b.x] = this.#st;
      if (w === 2) { row.chars[b.x + 1] = ''; row.st[b.x + 1] = this.#st; }
      this.#last = shown;
      this.dirty.add(b.y);
      if (b.x + w >= this.cols) { b.x = this.cols - 1; this.#wrapNext = true; } else b.x += w;
    }
  }

  #control(c: string) {
    const b = this.#buf;
    switch (c) {
      case '\r': b.x = 0; this.#wrapNext = false; break;
      case '\n': case '\v': case '\f': if (this.newline) b.x = 0; this.#lineFeed(); break;
      case '\b': if (b.x > 0) b.x -= this.#wrapNext ? 0 : 1; this.#wrapNext = false; break;
      case '\t': b.x = Math.min(this.cols - 1, (Math.floor(b.x / 8) + 1) * 8); this.#wrapNext = false; break;
      case '\x0e': this.#shifted = true; break;
      case '\x0f': this.#shifted = false; break;
    }
  }

  #esc(c: string, inter: string) {
    const b = this.#buf;
    if (inter === '#' && c === '8') {
      // DECALN: the screen filled with E, as a terminal tests itself.
      for (let y = 0; y < this.rows; y++) b.rows[y] = {chars: Array<string>(this.cols).fill('E'), st: Array<number>(this.cols).fill(0), wrapped: false};
      this.#all();
      return;
    }
    if (inter) return;
    switch (c) {
      case '7': this.#save(); break;
      case '8': this.#restore(); break;
      case 'D': this.#lineFeed(); break;
      case 'E': b.x = 0; this.#lineFeed(); break;
      case 'M': this.#reverseFeed(); break;
      case 'c': this.#reset(); break;
    }
  }

  #csi(ps: number[][], mark: string, final: string, inter: string) {
    const b = this.#buf;
    const n = (i: number, d = 1) => { const v = ps[i]?.[0]; return v === undefined || v === 0 ? d : v; };
    const at = (i: number) => ps[i]?.[0] ?? 0;
    this.#wrapNext = false;
    if (mark === '?' && (final === 'h' || final === 'l')) { for (const p of ps) this.#mode(p[0] ?? 0, final === 'h', true); return; }
    if (mark || inter) {
      // ESC [ > c (what kind of terminal it is): an xterm, as a VT220 answers.
      if (mark === '>' && final === 'c') this.reply('\x1b[>0;10;1c');
      return;
    }
    switch (final) {
      case '@': this.#insertCells(n(0)); break;
      case 'A': b.y = Math.max(b.y >= this.#top ? this.#top : 0, b.y - n(0)); break;
      case 'B': case 'e': b.y = Math.min(b.y <= this.#bottom ? this.#bottom : this.rows - 1, b.y + n(0)); break;
      case 'C': case 'a': b.x = Math.min(this.cols - 1, b.x + n(0)); break;
      case 'D': b.x = Math.max(0, b.x - n(0)); break;
      case 'E': b.x = 0; b.y = Math.min(this.#bottom, b.y + n(0)); break;
      case 'F': b.x = 0; b.y = Math.max(this.#top, b.y - n(0)); break;
      case 'G': case '`': b.x = Math.min(this.cols - 1, n(0) - 1); break;
      case 'H': case 'f': b.y = Math.min(this.rows - 1, n(0) - 1); b.x = Math.min(this.cols - 1, n(1) - 1); break;
      case 'J': this.#eraseScreen(at(0)); break;
      case 'K': this.#eraseLine(at(0)); break;
      case 'L': if (b.y >= this.#top && b.y <= this.#bottom) this.#scrollDown(n(0), b.y); break;
      case 'M': if (b.y >= this.#top && b.y <= this.#bottom) this.#scrollUp(n(0), b.y); break;
      case 'P': this.#deleteCells(n(0)); break;
      case 'S': this.#scrollUp(n(0), this.#top); break;
      case 'T': this.#scrollDown(n(0), this.#top); break;
      case 'X': { const row = b.rows[b.y]; for (let x = b.x; x < Math.min(this.cols, b.x + n(0)); x++) { row.chars[x] = ' '; row.st[x] = this.#blank(); } this.dirty.add(b.y); break; }
      case 'b': this.#print(this.#last.repeat(Math.min(n(0), this.cols * this.rows))); break;
      case 'd': b.y = Math.min(this.rows - 1, n(0) - 1); break;
      case 'm': this.#style = sgr(this.#style, ps.length ? ps : [[0]]); this.#st = this.styles.id(this.#style); break;
      case 'n': if (at(0) === 6) this.reply(`\x1b[${b.y + 1};${b.x + 1}R`); else if (at(0) === 5) this.reply('\x1b[0n'); break;
      case 'c': if (at(0) === 0) this.reply('\x1b[?1;2c'); break;
      case 'r': {
        const top = n(0) - 1, bottom = Math.min(this.rows, n(1, this.rows)) - 1;
        if (top < bottom) { this.#top = top; this.#bottom = bottom; b.x = 0; b.y = 0; }
        break;
      }
      case 's': this.#save(); break;
      case 'u': this.#restore(); break;
      case 'h': case 'l': for (const p of ps) this.#mode(p[0] ?? 0, final === 'h', false); break;
    }
  }

  #mode(m: number, on: boolean, priv: boolean) {
    if (!priv) {
      if (m === 4) this.#insert = on;
      else if (m === 20) this.newline = on;
      return;
    }
    switch (m) {
      case 1: this.appCursor = on; break;
      case 7: this.#autowrap = on; break;
      case 25: this.cursorShown = on; this.dirty.add(this.#buf.y); break;
      case 1000: case 1002: case 1003: case 1006: this.mouse = on; break;
      case 2004: this.bracketed = on; break;
      case 47: case 1047: case 1049: {
        if (on === (this.#alt !== null)) break;
        if (on) {
          if (m === 1049) this.#save();
          this.#alt = {rows: Array.from({length: this.rows}, () => blankRow(this.cols)), x: this.#main.x, y: this.#main.y};
        } else {
          this.#alt = null;
          if (m === 1049) this.#restore();
        }
        this.#top = 0;
        this.#bottom = this.rows - 1;
        this.#all();
        break;
      }
    }
  }

  /** The style an erased cell takes: the background in use, nothing else (as xterm erases). */
  #blank(): number { return this.#style.bg === -1 ? 0 : this.styles.id({fg: -1, bg: this.#style.bg, flags: 0}); }

  #lineFeed() {
    const b = this.#buf;
    if (b.y === this.#bottom) this.#scrollUp(1, this.#top);
    else if (b.y < this.rows - 1) b.y++;
  }

  #reverseFeed() {
    const b = this.#buf;
    if (b.y === this.#top) this.#scrollDown(1, this.#top);
    else if (b.y > 0) b.y--;
  }

  /** `n` rows from `from` to the region's foot go up, blank ones coming in at its foot; off the main screen's top, the
   * rows that leave are kept (scrolled). */
  #scrollUp(n: number, from: number) {
    const b = this.#buf;
    n = Math.min(n, this.#bottom - from + 1);
    for (let i = 0; i < n; i++) {
      const [gone] = b.rows.splice(from, 1);
      if (b === this.#main && from === 0) this.scrolled(gone);
      b.rows.splice(this.#bottom, 0, blankRow(this.cols, this.#blank()));
    }
    for (let y = from; y <= this.#bottom; y++) this.dirty.add(y);
  }

  #scrollDown(n: number, from: number) {
    const b = this.#buf;
    n = Math.min(n, this.#bottom - from + 1);
    for (let i = 0; i < n; i++) {
      b.rows.splice(this.#bottom, 1);
      b.rows.splice(from, 0, blankRow(this.cols, this.#blank()));
    }
    for (let y = from; y <= this.#bottom; y++) this.dirty.add(y);
  }

  #eraseLine(how: number) {
    const b = this.#buf, row = b.rows[b.y], st = this.#blank();
    const [from, to] = how === 0 ? [b.x, this.cols] : how === 1 ? [0, b.x + 1] : [0, this.cols];
    for (let x = from; x < to; x++) { row.chars[x] = ' '; row.st[x] = st; }
    if (how !== 1) row.wrapped = false;
    this.dirty.add(b.y);
  }

  #eraseScreen(how: number) {
    const b = this.#buf, st = this.#blank();
    if (how === 3) return;
    if (how === 0) { this.#eraseLine(0); for (let y = b.y + 1; y < this.rows; y++) b.rows[y] = blankRow(this.cols, st); }
    else if (how === 1) { this.#eraseLine(1); for (let y = 0; y < b.y; y++) b.rows[y] = blankRow(this.cols, st); }
    else for (let y = 0; y < this.rows; y++) b.rows[y] = blankRow(this.cols, st);
    this.#all();
  }

  #insertCells(n: number) {
    const b = this.#buf, row = b.rows[b.y];
    n = Math.min(n, this.cols - b.x);
    row.chars.splice(b.x, 0, ...Array<string>(n).fill(' '));
    row.st.splice(b.x, 0, ...Array<number>(n).fill(this.#blank()));
    row.chars.length = this.cols;
    row.st.length = this.cols;
    this.dirty.add(b.y);
  }

  #deleteCells(n: number) {
    const b = this.#buf, row = b.rows[b.y];
    n = Math.min(n, this.cols - b.x);
    row.chars.splice(b.x, n);
    row.st.splice(b.x, n);
    while (row.chars.length < this.cols) { row.chars.push(' '); row.st.push(this.#blank()); }
    this.dirty.add(b.y);
  }

  #save() { const b = this.#buf; this.#saved = {x: b.x, y: b.y, style: this.#style, g0: this.#g0, g1: this.#g1}; }
  #restore() {
    const b = this.#buf, s = this.#saved;
    if (!s) { b.x = 0; b.y = 0; return; }
    b.x = Math.min(s.x, this.cols - 1);
    b.y = Math.min(s.y, this.rows - 1);
    this.#style = s.style;
    this.#st = this.styles.id(s.style);
    this.#g0 = s.g0;
    this.#g1 = s.g1;
  }

  #reset() {
    this.#alt = null;
    this.#main = {rows: Array.from({length: this.rows}, () => blankRow(this.cols)), x: 0, y: 0};
    this.#style = PLAIN;
    this.#st = 0;
    this.#top = 0;
    this.#bottom = this.rows - 1;
    this.#autowrap = true;
    this.#insert = false;
    this.appCursor = false;
    this.cursorShown = true;
    this.bracketed = false;
    this.mouse = false;
    this.#g0 = this.#g1 = 'B';
    this.#all();
  }
}
