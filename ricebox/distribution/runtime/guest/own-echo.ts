// A page that draws a line as it is sent wants the terminal's echo of it left out. Programs still find ECHO set, as
// they expect of a terminal; what the terminal echoes of a line is known, so it is taken out of what comes back.
const ICRNL = 0x100, OPOST = 1, ONLCR = 4, ICANON = 2, ECHO = 8, ECHOCTL = 0x200;
const TAB = 9, LF = 10, CR = 13, END_OF_FILE = 4, DELETE = 127;
export interface Modes { iflag: number; oflag: number; lflag: number }

export class OwnEcho {
  /** The lines still to come back, the last perhaps without its end yet, and the end of the last output where the
   * first of them seems to begin. */
  #lines: Uint8Array[] = [];
  #next = 0;
  #held = new Uint8Array(0);

  /** `bytes` were typed while the terminal was set so. */
  typed(bytes: Uint8Array, {iflag, oflag, lflag}: Modes): void {
    // A program that reads keys draws them itself.
    if (!(lflag & ECHO) || !(lflag & ICANON)) return;
    const open = this.#waiting ? this.#lines.at(-1)! : new Uint8Array(0);
    let line: number[] = open.at(-1) === LF ? [] : [...open];
    if (line.length) this.#lines.pop();
    const ended = () => { if (line.length) this.#lines.push(Uint8Array.from(line)); line = []; };
    for (let c of bytes) {
      if (c === CR && iflag & ICRNL) c = LF;
      if (c === LF) { if (oflag & OPOST && oflag & ONLCR) line.push(CR); line.push(LF); ended(); }
      else if ((c < 32 && c !== TAB) || c === DELETE) { if (c !== END_OF_FILE) line.push(...(lflag & ECHOCTL ? [94, c ^ 64] : [c])); }
      else line.push(c);
    }
    ended();
  }
  get #waiting(): boolean { return this.#next < this.#lines.length; }

  /** What of `bytes` is to be shown now. An echo comes line by line, perhaps between what programs write. */
  shown(bytes: Uint8Array): Uint8Array {
    if (!this.#waiting) return bytes;
    const all = joined([this.#held, bytes]), out: Uint8Array[] = [];
    let at = 0;
    while (this.#waiting) {
      const line = this.#lines[this.#next]!, found = this.#find(all, line, at);
      out.push(all.subarray(at, found));
      if (found + line.length > all.length) { this.#held = all.slice(found); return joined(out); }
      this.#next++;
      at = found + line.length;
    }
    this.#lines = [];
    this.#next = 0;
    this.#held = new Uint8Array(0);
    out.push(all.subarray(at));
    return joined(out);
  }

  /** The guest rests: what has not come back will not (ECHO was put out before the line was taken in). */
  rested(): Uint8Array {
    const held = this.#held;
    this.#held = new Uint8Array(0);
    this.#lines = [];
    this.#next = 0;
    return held;
  }

  /** Where `line` begins in `all`, or where its beginning ends `all`. */
  #find(all: Uint8Array, line: Uint8Array, from: number): number {
    for (let at = from; at < all.length; at++) {
      let n = 0;
      while (n < line.length && at + n < all.length && all[at + n] === line[n]) n++;
      if (n === line.length || at + n === all.length) return at;
    }
    return all.length;
  }
}

function joined(parts: Uint8Array[]): Uint8Array<ArrayBuffer> {
  const out = new Uint8Array(parts.reduce((n, part) => n + part.length, 0));
  let at = 0;
  for (const part of parts) { out.set(part, at); at += part.length; }
  return out;
}
