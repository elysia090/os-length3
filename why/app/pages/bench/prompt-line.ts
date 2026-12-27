// The prompt line the shell waits at, as the Prompt knows it in what the shell wrote; and before the shell has first
// waited at one (a cold start is some seconds), the lines sent to it, held for it.

/**
 * The prompt line the shell waits at, if `line` (the last line of what it wrote) is one: `x $ `, `x/src $ ` (the root's
 * shrc), or a path (`/root/x $ `) outside the repo; a display hint, never evidence of command completion. '' otherwise. Said more than
 * once on the line (lines it read one at a time, waiting at each), the last of them: one prompt line, never
 * `x $ x $ x $ `.
 */
export const waitsAt = (line: string): string => {
  if (!/\S \$ $/.test(line)) return '';
  const again = /^(.+? \$ )\1+$/.exec(line);
  return again ? again[1] : line;
};

/** What the shell's line editor holds of one line (busybox's FEATURE_EDITING_MAX_LEN, ricebox/distribution/packages/busybox/busybox.config). */
const ONE_LINE_MOST = 4096;

/**
 * Lines sent at the prompt line as one line the shell runs whole: eval of them in $'…' (ash's quoting, and bash's).
 * Read a line at a time, the shell waits at its prompt line after each (or says it goes on, `> `), and nothing of
 * what was sent shows between them: `x $ x $ > > iteration=1`. As one, they run as they would one after another, and
 * it waits once, after all of them. One line alone, or more than its line editor holds, as they are.
 */
export function asOne(lines: string): string {
  const body = lines.replace(/\n$/, '');
  if (!body.includes('\n')) return lines;
  const one = `eval $'${body.replace(/\\/g, '\\\\').replace(/'/g, "\\'").replace(/\r/g, '\\r').replace(/\n/g, '\\n')}'\n`;
  return new TextEncoder().encode(one).length < ONE_LINE_MOST ? one : lines;
}

/** A submitted command is one shell evaluation, even when one edited line cannot hold it. In the
 * long case put adjacent single-quoted pieces in one argument to eval. A backslash-newline between
 * pieces adds no byte to the argument and keeps every terminal input line within its byte limit. */
export function asOneRun(lines: string): string {
  const ordinary = asOne(lines), body = lines.replace(/\n$/, '');
  if (ordinary !== lines || (!body.includes('\n') && new TextEncoder().encode(lines).length < ONE_LINE_MOST)) return ordinary;
  let bytes = 6, part = "eval '";
  const parts: string[] = [];
  for (const char of body) {
    const point = char.codePointAt(0)!;
    const n = char === "'" ? 4 : point < 128 ? 1 : point < 2048 ? 2 : point < 65536 ? 3 : 4;
    if (bytes + n + 3 >= ONE_LINE_MOST) { parts.push(part, "'\\\n'"); part = ''; bytes = 1; }
    part += char === "'" ? "'\\''" : char;
    bytes = char === '\n' ? 0 : bytes + n;
  }
  return parts.join('') + part + "'\n";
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
      ready?.();
      // Keep ownership until the frame actually sends it: Stop may arrive between these frames.
      if (this.#held) requestAnimationFrame(() => requestAnimationFrame(() => {
        const held = this.#held;
        this.#held = '';
        if (held) send(held);
      }));
    };
    if (waits) go();
    else this.#late ??= setTimeout(go, 3000);
  }
}
