import {change, type Changed, type Pair} from '../../../ricebox/everyday/look/look.ts';
import {THINGS} from './look-things.ts';

// The OS's look as the person at it has changed it: the lines of their `.everyday` (a dotfile, kept with the
// others: Runtime shows and edits it, the Remote keeps it in step, and one changed elsewhere is not worn here
// until it is taken here), held by everyday to what the sheets let be changed and to the words that must stay
// read, and put over the sheets as validated root properties. With no such file, or none of its lines taken,
// those overrides are removed: the way back to the look as it came is the file with a line less,
// or no file.

/** The dotfile a person's changes are written in. */
export const NAME = '.everyday';

/** The words that must stay read on their grounds, whatever is changed (each holds as the sheets have them: look.test.ts). */
export const PAIRS: readonly Pair[] = ([
  // What is read, and what says less, on every surface it is on.
  ['paper', 'ink', 'ink-quiet', 'same', 'read', 'red', 'green', 'add', 'del'],
  ['navy', 'on-navy', 'on-navy-quiet', 'navy-number', 'navy-sign', 'red-on-navy', ...Array.from({length: 16}, (_, i) => `ansi-${i}`)],
  ['navy-foot', 'on-navy', 'on-navy-quiet', 'navy-sign'], ['navy-lit', 'on-navy', 'navy-number'],
  ['desk', 'on-desk', 'on-desk-quiet'], ['band', 'home'],
  ['home', 'ink', 'home-quiet'], ['forge', 'on-navy', 'forge-quiet', 'red-on-navy'], ['git', 'ink', 'git-quiet'], ['server', 'ink', 'server-quiet'],
  ['inbox', 'ink', 'inbox-quiet'], ['runtime', 'ink', 'runtime-quiet'], ['loose', 'ink', 'loose-quiet'],
  ['green', 'paper'], ['add-tint', 'add'], ['add-deep', 'add'], ['del-tint', 'del'], ['del-deep', 'del'], ['found', 'ink'],
] as const).flatMap(([under, ...on]) => on.map((word) => ({on: word, under, least: 4.5})));

/** A person's changes held to the look: the rule that makes them so, and each line left out with why. */
export const worn = (text: string): Changed => change(THINGS, text, PAIRS);

// Only properties written by this owner are removed when its next file changes.
// Other root CSSOM state stays untouched.
let managed = new Set<string>();

/** Put validated changes over the sheets without an inline stylesheet (desktop CSP forbids those). */
export function wear(text: string | undefined): Changed['left'] {
  const made = worn(text ?? ''), style = document.documentElement.style;
  const next = new Set(Object.keys(made.values).map(name => `--${name}`));
  for (const property of managed) if (!next.has(property)) style.removeProperty(property);
  for (const [name, value] of Object.entries(made.values)) {
    const property = `--${name}`;
    if (style.getPropertyValue(property) !== value) style.setProperty(property, value);
  }
  managed = next;
  return made.left;
}
