// What a key sends a terminal's program, and the terminal settings (termios) the page reads and shows them by.

/** Signals from keys, a line at a time, what is typed shown, unread output kept at a signal. */
export const ISIG = 1, ICANON = 2, ECHO = 8, NOFLSH = 0x80;
const IEXTEN = 0x8000;
/** Enter read as a line feed; lines put out with a carriage return. */
export const ICRNL = 0x100, OPOST = 1, ONLCR = 4;
export interface Modes { iflag: number; lflag: number; oflag: number }
/** How a terminal is set before a program sets it otherwise. */
export const USUAL: Modes = {iflag: ICRNL, lflag: ISIG | ICANON | ECHO | IEXTEN, oflag: OPOST | ONLCR};

/** What a key sends a terminal's program (`app`: the arrows as an application's, as it asked), or null for none. */
export function keyBytes(e: KeyboardEvent, app: boolean): string | null {
  const mod = 1 + (e.shiftKey ? 1 : 0) + (e.altKey ? 2 : 0) + (e.ctrlKey ? 4 : 0) + (e.metaKey ? 8 : 0);
  const csi = (final: string, n = '1') => (mod > 1 ? `\x1b[${n};${mod}${final}` : n === '1' && app && 'ABCDHF'.includes(final) ? `\x1bO${final}` : n === '1' ? `\x1b[${final}` : `\x1b[${n}${final}`);
  const tilde = (n: number) => (mod > 1 ? `\x1b[${n};${mod}~` : `\x1b[${n}~`);
  const named: Record<string, () => string> = {
    ArrowUp: () => csi('A'), ArrowDown: () => csi('B'), ArrowRight: () => csi('C'), ArrowLeft: () => csi('D'),
    Home: () => csi('H'), End: () => csi('F'), PageUp: () => tilde(5), PageDown: () => tilde(6), Insert: () => tilde(2), Delete: () => tilde(3),
    Enter: () => (e.altKey ? '\x1b\r' : '\r'), Tab: () => (e.shiftKey ? '\x1b[Z' : '\t'), Escape: () => '\x1b',
    Backspace: () => (e.ctrlKey ? '\x08' : e.altKey ? '\x1b\x7f' : '\x7f'),
    F1: () => '\x1bOP', F2: () => '\x1bOQ', F3: () => '\x1bOR', F4: () => '\x1bOS',
    F5: () => tilde(15), F6: () => tilde(17), F7: () => tilde(18), F8: () => tilde(19), F9: () => tilde(20), F10: () => tilde(21), F11: () => tilde(23), F12: () => tilde(24),
  };
  if (named[e.key]) return named[e.key]();
  if (e.key.length !== 1 || e.metaKey) return null;
  // Ctrl and a letter (or @ [ \ ] ^ _ and space): the control letter it stands for.
  if (e.ctrlKey && !e.altKey) {
    const c = e.key === ' ' ? 0 : e.key.toUpperCase().charCodeAt(0);
    if (c === 0 || (c >= 0x40 && c <= 0x5f)) return String.fromCharCode(c & 0x1f);
    if (e.key === '?') return '\x7f';
    return null;
  }
  return e.altKey ? `\x1b${e.key}` : e.key;
}

/** The signal a key makes at a terminal set so, or null. */
export function keySignal(e: KeyboardEvent, {lflag}: Modes): number | null {
  if (!(lflag & ISIG) || !e.ctrlKey || e.altKey || e.metaKey) return null;
  return {c: 2, z: 20, '\\': 3}[e.key.toLowerCase()] ?? null;
}
