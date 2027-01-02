/** What a program printed, as plain text: escape sequences dropped, line ends a line feed. */
const SEQUENCES = /\x1b\[[0-9;:?<=>]*[ -/]*[@-~]|\x1b[()][0-9A-B]/g;
/** The beginning of one at the end of a piece, and the longest that is waited for. */
const BEGUN = /\x1b(?:\[[0-9;:?<=>]*[ -/]*|[()])?$/, LONGEST = 256;

/** Said a piece at a time: a sequence or a line end cut between two pieces is read whole. */
export class Plain {
  #held = '';

  feed(piece: string): string {
    const all = this.#held + piece;
    let end = all.length;
    if (all.endsWith('\r')) end--;
    else {
      const last = all.lastIndexOf('\x1b');
      if (last >= 0 && end - last <= LONGEST && BEGUN.test(all.slice(last))) end = last;
    }
    this.#held = all.slice(end);
    return plain(all.slice(0, end));
  }
  /** Nothing more follows what was held: a line end is one, the beginning of a sequence says nothing. */
  end(): string {
    const held = this.#held;
    this.#held = '';
    return held === '\r' ? '\n' : '';
  }
}
const plain = (text: string) => text.replace(SEQUENCES, '').replace(/\r\n?/g, '\n');
