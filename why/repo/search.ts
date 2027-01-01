// Finding words in text, the way one remembers them: every word, in any order, whatever its case and width, a line at a
// time. Pure, so it is tested without a page.

export interface Hit {
  /** Counted from one; none for a thing that has no lines. */
  line: number;
  text: string;
  /** Where the words are in `text`. */
  marks: [number, number][];
}

/** How much of a long line is kept round what was found in it. */
const SNIPPET = 160, LEAD = 40;

/** `text` as it is looked through: one case and one width, each letter where it was. */
export function fold(text: string): string {
  const narrow = text.replace(/[\uff01-\uff5e\u3000]/g, (c) => (c === '\u3000' ? ' ' : String.fromCharCode(c.charCodeAt(0) - 0xfee0))), low = narrow.toLowerCase();
  // A letter whose lower case is longer (İ) would move every place after it: it stays as it is.
  return low.length === text.length ? low : Array.from(narrow, (c) => { const l = c.toLowerCase(); return l.length === c.length ? l : c; }).join('');
}
export const wordsOf = (query: string): string[] => [...new Set(fold(query).split(/\s+/).filter(Boolean))].slice(0, 8);

/** Where each of `words` is in `text`, in order, those that touch as one. */
export function marksIn(text: string, words: readonly string[], low = fold(text)): [number, number][] {
  const all: [number, number][] = [];
  for (const w of words) for (let at = low.indexOf(w); at >= 0; at = low.indexOf(w, at + w.length)) all.push([at, at + w.length]);
  all.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  const out: [number, number][] = [];
  for (const m of all) { const last = out.at(-1); if (last && m[0] <= last[1]) last[1] = Math.max(last[1], m[1]); else out.push(m); }
  return out;
}

/** Whether `text` has every one of `words`. */
export const holds = (low: string, words: readonly string[]) => words.length > 0 && words.every((w) => low.includes(w));

/**
 * The lines of `text` with `words`, `most` at most: a word its `name` has may be missing from a line, though never all
 * of them. The text is gone through once for its longest word still to be found, and a line looked at only where it is.
 */
export function linesWith(text: string, words: readonly string[], most: number, name = '', low = fold(text)): Hit[] {
  const named = fold(name), rest = words.filter((w) => !named.includes(w)), by = (rest.length ? rest : words).toSorted((a, b) => b.length - a.length), hits: Hit[] = [];
  let line = 1, counted = 0;
  for (const look of rest.length ? by.slice(0, 1) : by) {
    line = 1; counted = 0;
    for (let at = low.indexOf(look); at >= 0 && hits.length < most;) {
      const from = text.lastIndexOf('\n', at - 1) + 1, end = text.indexOf('\n', at), to = end < 0 ? text.length : end;
      for (let nl = text.indexOf('\n', counted); nl >= 0 && nl < from; nl = text.indexOf('\n', nl + 1)) line++;
      counted = from;
      const there = low.slice(from, to);
      if (rest.every((w) => there.includes(w)) && !hits.some((x) => x.line === line)) hits.push(hit(line, text.slice(from, to), words));
      at = to < text.length ? low.indexOf(look, to + 1) : -1;
    }
  }
  return hits.sort((a, b) => a.line - b.line);
}

/** A line without its indent, and one that is long cut to what was found in it. */
export function hit(line: number, whole: string, words: readonly string[]): Hit {
  const text = whole.trim(), marks = marksIn(text, words), first = marks[0]?.[0] ?? 0;
  const from = text.length > SNIPPET && first > LEAD ? Math.min(first - LEAD, text.length - SNIPPET) : 0, lead = from ? 1 : 0;
  return {line, text: (from ? '…' : '') + text.slice(from, from + SNIPPET),
    marks: marks.map(([a, b]): [number, number] => [a - from + lead, Math.min(b - from, SNIPPET) + lead]).filter(([a, b]) => a < b)};
}

/** How many letters to write, leave out, change or turn round to make `a` of `b`; more than `most`, only that it is more. */
export function apart(a: string, b: string, most: number): number {
  if (Math.abs(a.length - b.length) > most) return most + 1;
  let before: number[] = [], last = Array.from({length: b.length + 1}, (_, i) => i);
  for (let i = 1; i <= a.length; i++) {
    const row = [i];
    for (let j = 1; j <= b.length; j++) {
      const same = a[i - 1] === b[j - 1];
      row[j] = Math.min(row[j - 1]! + 1, last[j]! + 1, last[j - 1]! + (same ? 0 : 1), i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1] ? before[j - 2]! + 1 : Infinity);
    }
    if (Math.min(...row) > most) return most + 1;
    before = last;
    last = row;
  }
  return last[b.length]!;
}

/** The words of `texts` and how often each is written: what a word misspelled may have been meant as. */
export function wordsIn(texts: Iterable<string>): Map<string, number> {
  const all = new Map<string, number>();
  for (const text of texts) for (const [w] of fold(text).matchAll(/[\p{L}\p{N}][\p{L}\p{N}'’_-]{2,39}/gu)) all.set(w, (all.get(w) ?? 0) + 1);
  return all;
}

/**
 * `words` with each that is nowhere put right by the nearest that is written somewhere, one letter off for a short one
 * and two for a long one, the one most written of those as near. None when a word is near nothing.
 */
export function putRight(words: readonly string[], known: ReadonlyMap<string, number>): string[] | null {
  const all = [...known];
  const right = words.map((w) => {
    if (all.some(([k]) => k.includes(w))) return w;
    const most = w.length < 4 ? 0 : w.length < 8 ? 1 : 2;
    let best: string | null = null, near = most + 1, often = 0;
    for (const [k, n] of most ? all : []) {
      // Half written yet, it is the start of a word that is compared.
      for (const at of k.length > w.length ? [k, k.slice(0, w.length)] : [k]) {
        const off = apart(w, at, most), d = off + (at === k ? 0 : .5);
        if (off > most) continue;
        if (d < near || d === near && n > often) { best = at; near = d; often = n; }
      }
    }
    return best;
  });
  return right.every((w) => w !== null) && right.some((w, i) => w !== words[i]) ? right : null;
}

/** Where `words`, once at `line`, are now: that line if it still has them, else the nearest that does; nowhere, null. */
export function stillAt(text: string, words: string, line: number): number | null {
  const look = fold(words);
  if (!look) return null;
  let best: number | null = null;
  fold(text).split('\n').forEach((l, i) => { if (l.includes(look) && (best === null || Math.abs(i + 1 - line) < Math.abs(best - line))) best = i + 1; });
  return best;
}
