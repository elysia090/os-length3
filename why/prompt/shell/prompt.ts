// The prompt line a shell waits at, known from what it writes; and before it has first waited at one (a cold start is
// some seconds), the lines sent to it, held for it.

/**
 * The prompt line the shell waits at, if `line` (the last line of what it wrote) is one: `x $ `, `x/src $ ` (the root's
 * shrc), or a path (`/root/x $ `) outside the repo; a display hint, never evidence of command completion. '' otherwise.
 * Said more than once on the line (lines it read one at a time, waiting at each), the last of them: one prompt line,
 * never `x $ x $ x $ `.
 */
export const waitsAt = (line: string): string => {
  if (!/\S \$ $/.test(line)) return '';
  const again = /^(.+? \$ )\1+$/.exec(line);
  return again ? again[1] : line;
};

/** The last line kept of `text` said on from `before`: a prompt is no longer than this. */
const lastLine = (before: string, text: string) => (before + text).slice(-4096).split('\n').at(-1)!;

/**
 * Where a shell is, by what it says of itself (OSC 133): D, its line ended; A and B, around its prompt line. Older
 * roots say D alone, at the start of their prompt: the text after it is then the prompt line. A shell that says
 * nothing of itself is known by its last line only (waitsAt).
 */
export class PromptState {
  /** Whether it says when a line ends. */
  reports = false;
  /** The prompt line it waits at, where it says so. */
  ready: string | null = null;
  /** Whether it says where its prompt line begins and ends. */
  #framed = false;
  /** What it said since A, or, of an older root, since D. */
  #inside: string | null = null;
  #since: string | null = null;

  /** Whether what it writes now is its prompt line, not what a program printed. */
  get writing() { return this.#inside !== null; }

  ended() {
    this.reports = true;
    this.#since = this.#framed ? null : '';
    this.ready = null;
  }
  /** True when it waits now. */
  edge(edge: 'start' | 'end'): boolean {
    this.reports = this.#framed = true;
    this.#since = null;
    if (edge === 'start') { this.ready = null; this.#inside = ''; return false; }
    if (this.#inside === null) return false;
    this.ready = this.#inside;
    this.#inside = null;
    return true;
  }
  /** Plain text it wrote. */
  wrote(text: string) {
    if (this.#inside !== null) this.#inside = lastLine(this.#inside, text);
    if (this.#since !== null) {
      this.#since = lastLine(this.#since, text);
      if (this.#since.trim()) this.ready = this.#since;
    }
  }
  /** A line is sent from here; returns how to be here again, if not a byte of it was taken and nothing was said since. */
  sent(): () => void {
    const ready = this.ready, since = this.#since;
    this.ready = this.#since = null;
    return () => { if (this.#inside === null && this.ready === null) { this.ready = ready; this.#since = since; } };
  }
}

/** The shell's first prompt line, and what was sent before it came: held, and sent once it comes. */
export class FirstPrompt {
  /** Whether the shell has waited at a prompt line yet. */
  waited = false;
  #held = '';
  #late: ReturnType<typeof setTimeout> | undefined;

  /** `lines` sent before the shell waits: they wait for it. */
  hold(lines: string) { this.#held += lines; }
  /** Stop also revokes a line waiting for a paint before its first delivery. */
  discardInput() { this.#held = ''; }

  /**
   * The shell wrote, its last line a prompt line (`waits`) or not: once it waits, what was held is given to `send`.
   * A prompt line of the person's own (their dotfiles' PS1) is not known for one: a moment after the shell first
   * speaks, it is taken to wait, and what was held goes.
   */
  heard(waits: boolean, send: (lines: string) => void, ready?: () => void) {
    if (this.waited) return;
    const go = () => {
      if (this.waited) return;
      this.waited = true;
      clearTimeout(this.#late);
      ready?.();
      // The prompt line is drawn first. Kept here until it goes: Stop may come between.
      if (this.#held) painted(() => {
        const held = this.#held;
        this.#held = '';
        if (held) send(held);
      });
    };
    if (waits) go();
    else this.#late ??= setTimeout(go, 3000);
  }
}
/** `then`, once what is on the page now was drawn, or a moment later: a page out of sight draws nothing. */
function painted(then: () => void) {
  let done = false;
  const once = () => { if (!done) { done = true; clearTimeout(late); then(); } };
  const late = setTimeout(once, 100);
  requestAnimationFrame(() => requestAnimationFrame(once));
}
