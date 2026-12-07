// 7-bit OSC framing for the terminal session, before run capture and VT rendering.
// Browser and native sessions share this reader. Printable text and other VT
// sequences pass through; a clipboard query is never answered.
const ESC = '\x1b', BEL = 7, MAX_FRAME = 8 << 20;

// Stop at the next possible terminator. The caller advances over it and never
// supplies an earlier offset, even when a frame crosses a transport boundary.
function oscEnd(piece: string, at: number): number {
  while (at < piece.length) {
    const c = piece.charCodeAt(at);
    if (c === BEL || c === 27) break;
    at++;
  }
  return at;
}
export interface ControlSink {
  status(code: number | null): void;
  /** Prompt text is bracketed independently of its content by the integrated shell. */
  prompt?: (edge: 'start' | 'end') => void;
  /** Receive visible bytes in wire order with the controls, rather than as the joined return value. */
  text?: (piece: string) => void;
  clipboard?: (text: string) => void;
}
export class TerminalControls {
  #frame = false;
  #esc = false; // one undecided ESC; in a frame it may introduce ST
  #skip = false;
  #kind: 'undecided' | 'status' | 'start' | 'end' | 'clip' = 'undecided';
  #head = '';
  #length = 0;
  // Bound metadata even if a transport supplies a multi-megabyte payload in
  // one-character chunks. No concatenation of a previous frame prefix per feed.
  #fragments: string[] = [];
  #blocks: string[] = [];

  #clear() {
    this.#head = ''; this.#length = 0; this.#skip = false; this.#kind = 'undecided';
    this.#fragments.length = this.#blocks.length = 0;
  }
  #forget() { this.#skip = true; this.#fragments.length = this.#blocks.length = 0; }
  #append(s: string, from: number, end: number, clip: boolean) {
    if (from === end || this.#skip) return;
    if ((this.#length += end - from) > MAX_FRAME) { this.#forget(); return; }
    if (this.#kind === 'undecided') {
      // Store only as much command prefix as is needed to decide its owner.
      while (from < end) {
        this.#head += s[from++];
        if (this.#head === '133;D') { this.#kind = 'status'; break; }
        if (this.#head === '133;A') { this.#kind = 'start'; break; }
        if (this.#head === '133;B') { this.#kind = 'end'; break; }
        if (clip && this.#head === '52;') { this.#kind = 'clip'; break; }
        if (!'133;D'.startsWith(this.#head) && !'133;A'.startsWith(this.#head) && !'133;B'.startsWith(this.#head) && !(clip && '52;'.startsWith(this.#head))) {
          this.#forget(); return;
        }
      }
    }
    if (from === end) return;
    if (this.#kind === 'start' || this.#kind === 'end') { this.#forget(); return; }
    this.#fragments.push(s.slice(from, end));
    if (this.#fragments.length === 256) {
      this.#blocks.push(this.#fragments.join('')); this.#fragments.length = 0;
    }
  }
  #finish(sink: ControlSink) {
    const kind = this.#skip ? 'undecided' : this.#kind;
    if (this.#fragments.length) this.#blocks.push(this.#fragments.join(''));
    const rest = this.#blocks.join('');
    this.#frame = false; this.#clear();
    if (kind === 'status') {
      if (!rest) sink.status(null);
      else if (rest.startsWith(';') && rest.length > 1 && !/[^0-9]/.test(rest.slice(1))) sink.status(Number(rest.slice(1)));
    } else if ((kind === 'start' || kind === 'end') && !rest) sink.prompt?.(kind);
    else if (kind === 'clip' && sink.clipboard) {
      const m = /^[a-z0-9]*;([A-Za-z0-9+/=]*)(?![\s\S])/.exec(rest);
      if (!m) return;
      let text: string;
      try {
        text = new TextDecoder('utf-8', {fatal: true}).decode(Uint8Array.from(atob(m[1]), c => c.charCodeAt(0)));
      } catch { return; }
      sink.clipboard(text);
    }
  }
  feed(piece: string, sink: ControlSink): string {
    if (!piece.length) return '';
    let at = 0, visible = 0;
    let pieces: string[] | undefined;
    const show = (text: string) => { if (sink.text) sink.text(text); else (pieces ??= []).push(text); };
    if (this.#esc) {
      this.#esc = false;
      if (this.#frame) {
        if (piece[0] === '\\') { this.#finish(sink); visible = at = 1; }
        else { this.#frame = false; this.#clear(); } // ESC cancels an unterminated string
      }
      if (!at) {
        if (piece[0] === ']') { this.#frame = true; visible = at = 1; }
        else show(ESC);
      }
    }
    while (at < piece.length) {
      if (this.#frame) {
        const end = oscEnd(piece, at);
        this.#append(piece, at, end, !!sink.clipboard);
        if (end === piece.length) { at = visible = end; break; }
        if (piece.charCodeAt(end) === BEL) { this.#finish(sink); visible = at = end + 1; continue; }
        if (end + 1 === piece.length) { this.#esc = true; visible = at = end + 1; break; }
        if (piece[end + 1] === '\\') { this.#finish(sink); visible = at = end + 2; continue; }
        // Let the ESC begin the next OSC, CSI or other VT command.
        this.#frame = false; this.#clear(); visible = at = end;
      } else {
        const esc = piece.indexOf(ESC, at);
        if (esc === -1) break;
        if (esc + 1 === piece.length || piece[esc + 1] === ']') {
          if (visible < esc) show(piece.slice(visible, esc));
          if (esc + 1 === piece.length) { this.#esc = true; visible = at = esc + 1; }
          else { this.#frame = true; visible = at = esc + 2; }
        } else at = esc + 1;
      }
    }
    if (!this.#frame && visible < piece.length) {
      if (!sink.text && !pieces) return visible ? piece.slice(visible) : piece;
      show(visible ? piece.slice(visible) : piece);
    }
    return pieces?.join('') ?? '';
  }
}
