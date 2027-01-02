// What moves, and for how long words stand. What comes is there at once and what goes is gone: only what answers the
// hand moves (a "no", below), and the Agent's own eye and hand (pages/agent/play.ts).

/** The one curve (styles: --spring): off at once, then settling, with no bounce. */
export const SPRING = 'cubic-bezier(.2, 0, 0, 1)';

/** Less motion asked for, by the system's own setting. */
export const still = () => matchMedia('(prefers-reduced-motion: reduce)').matches;

/** A name that cannot be (taken, or not a name): its field shakes once, as a head does saying no. */
export function nudge(el: Element | null) {
  if (still() || !el) return;
  el.animate([{translate: '0 0'}, {translate: '-5px 0'}, {translate: '4px 0'}, {translate: '-2px 0'}, {translate: '1px 0'}, {translate: '0 0'}], {duration: 300, easing: SPRING});
}

/**
 * How long words shown for a moment stay, to be read whole once: half a second at the least (the shortest a subtitle
 * stands), a letter of a full-width writing a quarter of a second (Japanese subtitling's four a second), a letter of
 * the Latin a seventeenth (the slower of Netflix's English rates).
 */
export function readTime(words: string): number {
  let wide = 0, narrow = 0;
  for (const ch of words.replace(/\s+/g, ' ').trim()) {
    if (/[ᄀ-ᅟ⺀-꓏가-힣豈-﫿︰-﹏＀-｠￠-￦]/.test(ch)) wide++;
    else narrow++;
  }
  return Math.max(500, Math.ceil(1000 * (wide / 4 + narrow / 17)));
}
