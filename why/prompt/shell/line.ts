// Lines as they are sent to a shell that waits at its prompt line.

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
