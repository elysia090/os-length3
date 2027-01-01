// How a terminal's letters are drawn: a style's colours and weight, the sequence that sets one (SGR), and the same
// style as CSS.

/** How a letter is drawn: its colours (-1 the terminal's own; 0 to 255 the palette; 0x1000000 and up a colour given
 * as red, green and blue), and its weight and marks (the F bits). */
export interface Style { fg: number; bg: number; flags: number }
export const F = {bold: 1, dim: 2, italic: 4, under: 8, inverse: 16, strike: 32, hidden: 64} as const;
export const PLAIN: Style = {fg: -1, bg: -1, flags: 0};
const RGB = 0x1000000;

/** Styles as small numbers, the same style the same number (0 is plain), so a line keeps one number a letter. */
export class Styles {
  readonly #all: Style[] = [PLAIN];
  readonly #ids = new Map<string, number>([['-1,-1,0', 0]]);
  readonly #limit: number;
  constructor(limit = Infinity) { this.#limit = limit; }
  id(s: Style): number {
    const key = `${s.fg},${s.bg},${s.flags}`;
    let n = this.#ids.get(key);
    if (n === undefined) {
      if (this.#all.length >= this.#limit) return 0;
      n = this.#all.length;
      this.#all.push({...s});
      this.#ids.set(key, n);
    }
    return n;
  }
  of(id: number): Style { return this.#all[id] ?? PLAIN; }
}

/** `s` changed by an SGR's parameters (`ps`, each a list: 38:2::r:g:b comes as one), as xterm reads them. */
export function sgr(s: Style, ps: number[][]): Style {
  let {fg, bg, flags} = s;
  const colour = (p: number[], i: number, rest: number[][]): [number, number] => {
    // 38;5;n and 38;2;r;g;b, or with colons as one parameter (38:5:n, 38:2::r:g:b, 38:2:r:g:b).
    const sub = p.length > 1 ? p.slice(1) : rest.slice(i + 1).map((q) => q[0] ?? 0);
    if (sub[0] === 5) return [sub[1] ?? 0, p.length > 1 ? 0 : 2];
    if (sub[0] === 2) {
      const c = p.length > 1 && sub.length >= 5 ? sub.slice(2, 5) : sub.slice(1, 4);
      return [RGB | ((c[0] & 255) << 16) | ((c[1] & 255) << 8) | (c[2] & 255), p.length > 1 ? 0 : 4];
    }
    return [-1, p.length > 1 ? 0 : sub.length];
  };
  for (let i = 0; i < ps.length; i++) {
    const p = ps[i], n = p[0] ?? 0;
    if (n === 0) { fg = -1; bg = -1; flags = 0; }
    else if (n === 1) flags |= F.bold;
    else if (n === 2) flags |= F.dim;
    else if (n === 3) flags |= F.italic;
    else if (n === 4) flags = p[1] === 0 ? flags & ~F.under : flags | F.under;
    else if (n === 7) flags |= F.inverse;
    else if (n === 8) flags |= F.hidden;
    else if (n === 9) flags |= F.strike;
    else if (n === 21) flags |= F.under;
    else if (n === 22) flags &= ~(F.bold | F.dim);
    else if (n === 23) flags &= ~F.italic;
    else if (n === 24) flags &= ~F.under;
    else if (n === 27) flags &= ~F.inverse;
    else if (n === 28) flags &= ~F.hidden;
    else if (n === 29) flags &= ~F.strike;
    else if (n >= 30 && n <= 37) fg = n - 30;
    else if (n === 38) { const [c, skip] = colour(p, i, ps); fg = c; i += skip; }
    else if (n === 39) fg = -1;
    else if (n >= 40 && n <= 47) bg = n - 40;
    else if (n === 48) { const [c, skip] = colour(p, i, ps); bg = c; i += skip; }
    else if (n === 49) bg = -1;
    else if (n >= 90 && n <= 97) fg = n - 90 + 8;
    else if (n >= 100 && n <= 107) bg = n - 100 + 8;
  }
  return {fg, bg, flags};
}

/** A run of letters in one style. */
export interface Run { text: string; st: number }

/** Letters and their styles as runs, one style each. */
export function runs(chars: readonly string[], st: readonly number[]): Run[] {
  const out: Run[] = [];
  for (let i = 0; i < chars.length; i++) {
    const last = out.at(-1);
    if (last && last.st === st[i]) last.text += chars[i]; else out.push({text: chars[i], st: st[i] ?? 0});
  }
  return out;
}

/** The SGR that sets `s` from plain: a style said again where letters are written again (a line handed back). */
export function sgrOf(s: Style): string {
  const ps: string[] = [];
  const c = (base: number, v: number) => (v < 0 ? '' : v < 8 ? String(base + v) : v < 16 ? String(base + 60 + v - 8) : v < RGB ? `${base + 8};5;${v}` : `${base + 8};2;${(v >> 16) & 255};${(v >> 8) & 255};${v & 255}`);
  const bits: [number, string][] = [[F.bold, '1'], [F.dim, '2'], [F.italic, '3'], [F.under, '4'], [F.inverse, '7'], [F.hidden, '8'], [F.strike, '9']];
  for (const [bit, code] of bits) if (s.flags & bit) ps.push(code);
  if (c(30, s.fg)) ps.push(c(30, s.fg));
  if (c(40, s.bg)) ps.push(c(40, s.bg));
  return `\x1b[0${ps.length ? `;${ps.join(';')}` : ''}m`;
}

/** The colours of the palette's first sixteen, as the Prompt draws them (names of the page's own colours), and the
 * rest of xterm's 256 as it has them. */
export function colour(c: number): string {
  if (c < 0) return '';
  if (c >= RGB) return `#${(c & 0xffffff).toString(16).padStart(6, '0')}`;
  if (c < 16) return `var(--ansi-${c})`;
  if (c < 232) {
    const i = c - 16, v = (k: number) => (k ? 55 + k * 40 : 0);
    return `rgb(${v(Math.floor(i / 36))}, ${v(Math.floor(i / 6) % 6)}, ${v(i % 6)})`;
  }
  const g = 8 + (c - 232) * 10;
  return `rgb(${g}, ${g}, ${g})`;
}

/** A style as CSS (its colours swapped where it is inverse), empty for plain. */
export function css(s: Style): string {
  if (s === PLAIN || (s.fg === -1 && s.bg === -1 && !s.flags)) return '';
  let fg = s.fg, bg = s.bg;
  // Bold in one of the eight is drawn in its bright one, as terminals have it.
  if (s.flags & F.bold && fg >= 0 && fg < 8) fg += 8;
  const parts: string[] = [];
  if (s.flags & F.inverse) {
    parts.push(`color: ${bg === -1 ? 'var(--vt-bg, var(--paper))' : colour(bg)}`, `background: ${fg === -1 ? 'var(--vt-fg, var(--ink))' : colour(fg)}`);
  } else {
    if (fg !== -1) parts.push(`color: ${colour(fg)}`);
    if (bg !== -1) parts.push(`background: ${colour(bg)}`);
  }
  // The OS's two weights (why/docs/DESIGN.md): bold is the other one.
  if (s.flags & F.bold) parts.push('font-weight: 700');
  // Dim is what programs mean by bright black, the least a word is read at (why/build/styles/light.ts), never see-through (a grey
  // the light has not); a colour given keeps its colour.
  if (s.flags & F.dim && !(s.flags & F.inverse) && fg === -1) parts.push('color: var(--ansi-8)');
  if (s.flags & F.italic) parts.push('font-style: italic');
  const lines = [s.flags & F.under ? 'underline' : '', s.flags & F.strike ? 'line-through' : ''].filter(Boolean);
  if (lines.length) parts.push(`text-decoration: ${lines.join(' ')}`);
  if (s.flags & F.hidden) parts.push('visibility: hidden');
  return parts.join('; ');
}
