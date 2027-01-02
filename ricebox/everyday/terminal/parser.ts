// What a program writes to a terminal, told apart: letters, control letters and escape sequences.

/** What a parser hands what it reads to. */
export interface Reader {
  print(text: string): void; control(c: string): void; esc(c: string, inter: string): void;
  csi(ps: number[][], mark: string, final: string, inter: string): void; osc(text: string): void; charset(slot: string, set: string): void;
  /** Whole lines of letters, each ended by a line feed and nothing else in them, told at once in place of what each
   * would be (a print, a carriage return where it had one, a line feed), right after a line feed. For a reader that
   * begins every line at its start (line.ts). */
  lines?(text: string): void;
}

/** Whether the letter (UTF-16 unit) `c` is read otherwise than as a letter: C0, DEL, C1. */
const special = (c: number) => c < 0x20 || (c >= 0x7f && c < 0xa0);

/**
 * Escape sequences read a letter at a time, as a terminal reads them: what is printed goes to `print`, a control letter
 * to `control`, ESC and a letter to `esc`, a CSI to `csi` (its parameters, each with its colon-joined parts; a private
 * mark such as ? or >; the final letter), an OSC's text to `osc`. Pieces may cut a sequence anywhere.
 */
export class Parser {
  #state: 'ground' | 'esc' | 'csi' | 'osc' | 'charset' | 'string' = 'ground';
  #params = '';
  #inter = '';
  #osc = '';
  #charsetFor = '';
  #discardControl = false;
  readonly #controlUnits: number;
  readonly to: Reader;
  constructor(to: Reader, controlUnits = Infinity) { this.to = to; this.#controlUnits = controlUnits; }

  #startControl(state: 'esc' | 'csi') {
    this.#state = state;
    this.#discardControl = false;
    this.#params = this.#inter = '';
  }

  #collectControl(ch: string, parameter: boolean) {
    if (this.#discardControl) return;
    if (this.#params.length + this.#inter.length >= this.#controlUnits) {
      this.#params = this.#inter = '';
      this.#discardControl = true;
    } else if (parameter) this.#params += ch;
    else this.#inter += ch;
  }

  /** A transport flush can drop the tail of a control sequence, not what's drawn. */
  discardPartial() {
    this.#state = 'ground';
    this.#discardControl = false;
    this.#params = this.#inter = this.#osc = this.#charsetFor = '';
  }

  write(text: string) {
    const n = text.length;
    for (let i = 0; i < n;) {
      if (this.#state === 'ground') {
        // Letters up to the next control or escape, as one run (a letter at a time, a flood spent most of its time here).
        let j = i;
        while (j < n && !special(text.charCodeAt(j))) j++;
        if (j > i) this.to.print(text.slice(i, j));
        if (j >= n) return;
        const c = text.charCodeAt(j);
        i = j + 1;
        if (c === 0x1b) this.#startControl('esc');
        else if (c === 0x0a) {
          this.to.control('\n');
          if (!this.to.lines) continue;
          // The whole lines of letters after it, at once. A terminal's output has a carriage return before each feed.
          let k = i, last = -1, returns = false;
          for (; k < n; k++) {
            const d = text.charCodeAt(k);
            if (d === 0x0a) last = k;
            else if (d === 0x0d && text.charCodeAt(k + 1) === 0x0a) returns = true;
            else if (special(d)) break;
          }
          if (last >= i) {
            const lines = text.slice(i, last + 1);
            this.to.lines(returns ? lines.replaceAll('\r\n', '\n') : lines);
            i = last + 1;
          }
        } else if (c < 0x20) this.to.control(text[j]);
        else if (c === 0x9b) this.#startControl('csi');
        else if (c === 0x9d) { this.#state = 'osc'; this.#osc = ''; }
        continue;
      }
      const c = text.codePointAt(i)!, ch = String.fromCodePoint(c);
      i += ch.length;
      switch (this.#state) {
        case 'esc':
          if (this.#discardControl) {
            if (c === 0x1b) this.#startControl('esc');
            else if (c >= 0x30 && c <= 0x7e) this.#state = 'ground';
            break;
          }
          if (c === 0x5b) this.#startControl('csi');
          else if (c === 0x5d) { this.#state = 'osc'; this.#osc = ''; }
          else if (c === 0x28 || c === 0x29 || c === 0x2a || c === 0x2b) { this.#state = 'charset'; this.#charsetFor = ch; }
          else if (c === 0x50 || c === 0x58 || c === 0x5e || c === 0x5f) { this.#state = 'string'; }
          else if (c >= 0x20 && c <= 0x2f) this.#collectControl(ch, false);
          else if (c === 0x1b) this.#startControl('esc');
          else { this.#state = 'ground'; if (c >= 0x30 && c <= 0x7e) this.to.esc(ch, this.#inter); }
          break;
        case 'charset':
          this.#state = 'ground';
          this.to.charset(this.#charsetFor, ch);
          break;
        case 'csi':
          if (c >= 0x30 && c <= 0x3f) this.#collectControl(ch, true);
          else if (c >= 0x20 && c <= 0x2f) this.#collectControl(ch, false);
          else if (c >= 0x40 && c <= 0x7e) {
            this.#state = 'ground';
            if (this.#discardControl) break;
            const raw = this.#params, mark = /^[<=>?]/.test(raw) ? raw[0] : '';
            const ps = (mark ? raw.slice(1) : raw).split(';').map((p) => (p === '' ? [] : p.split(':').map((q) => (q === '' ? 0 : Number(q) || 0))));
            this.to.csi(raw === '' ? [] : ps, mark, ch, this.#inter);
          } else if (c === 0x1b) this.#startControl('esc');
          else if (c < 0x20) this.to.control(ch);
          else this.#state = 'ground';
          break;
        case 'osc':
          if (c === 0x07 || c === 0x9c) { this.#state = 'ground'; this.to.osc(this.#osc); }
          else if (c === 0x1b) { this.#state = 'esc'; this.to.osc(this.#osc); }
          else if (this.#osc.length < 4096) this.#osc += ch;
          break;
        case 'string':
          if (c === 0x07 || c === 0x9c) this.#state = 'ground';
          else if (c === 0x1b) this.#state = 'esc';
          break;
      }
    }
  }
}
