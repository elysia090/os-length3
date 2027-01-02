import assert from 'node:assert/strict';
import {readdirSync, readFileSync} from 'node:fs';
import {test} from 'node:test';
import {splitTop} from '../../build/styles/sheet.ts';

// What the tokens promise of each other (DESIGN): every surface's grain the same step, a hue for a kind, three sizes.

const DIR = new URL('../styles/', import.meta.url);
const css = readFileSync(new URL('tokens.css', DIR), 'utf8');
const token = (name: string): [number, number, number] => {
  const m = new RegExp(`--${name}:\\s*#([0-9a-f]{6})`, 'i').exec(css);
  assert.ok(m, `--${name} is a colour in tokens.css`);
  return [0, 2, 4].map((i) => parseInt(m[1]!.slice(i, i + 2), 16)) as [number, number, number];
};
/** CIE Lab of an sRGB colour. */
function lab([r, g, b]: [number, number, number]): [number, number, number] {
  const f = (v: number) => { v /= 255; return v > .04045 ? ((v + .055) / 1.055) ** 2.4 : v / 12.92; };
  const [R, G, B] = [f(r), f(g), f(b)];
  const k = (t: number) => (t > .008856 ? Math.cbrt(t) : 7.787 * t + 16 / 116);
  const x = k((R * .4124 + G * .3576 + B * .1805) / .95047), y = k(R * .2126 + G * .7152 + B * .0722), z = k((R * .0193 + G * .1192 + B * .9505) / 1.08883);
  return [116 * y - 16, 500 * (x - y), 200 * (y - z)];
}
const chroma = (c: [number, number, number]) => Math.hypot(c[1], c[2]);

// Forge's file is navy itself: what is one's own.
const PLACES = ['home', 'navy', 'git', 'server', 'inbox', 'runtime', 'loose'];

test('every surface has one grain: its own colour, two or three of lightness apart and no more', () => {
  for (const name of [...PLACES, 'paper', 'navy-foot', 'navy-lit', 'band']) {
    const a = lab(token(name)), b = lab(token(`${name}-grain`)), step = Math.abs(a[0] - b[0]);
    assert.ok(step > 1 && step < 3.6, `${name}: ${step.toFixed(2)}`);
    assert.ok(Math.hypot(a[1] - b[1], a[2] - b[2]) < 4, `${name}'s grain is its own colour`);
  }
});

test('each place is told from the others by its colour', () => {
  const all = PLACES.map((n) => ({n, c: lab(token(n))}));
  for (const a of all) for (const b of all) {
    if (a.n < b.n) assert.ok(Math.hypot(...a.c.map((v, i) => v - b.c[i]!)) > 8, `${a.n} and ${b.n}`);
  }
});

test('going on and turning back are two hues, and words are none', () => {
  for (const name of ['green', 'red', 'add', 'del']) assert.ok(chroma(lab(token(name))) > 20, name);
  for (const name of ['ink', 'ink-quiet', 'paper', 'cast', 'on-navy', 'on-desk', 'desk']) assert.ok(chroma(lab(token(name))) < 8, name);
});

test('three sizes, one, two and four times, and every weight is one of three', () => {
  const SIZE = /^(var\(--t-(word|head|voice)\)|inherit|0)$/;
  for (const f of readdirSync(DIR).filter((n) => n.endsWith('.css') && n !== 'tokens.css')) {
    const s = readFileSync(new URL(f, DIR), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
    for (const m of s.matchAll(/font-size:\s*([^;}]+)/g)) assert.match(m[1]!.trim(), SIZE, `${f}: font-size ${m[1]}`);
    for (const m of s.matchAll(/(?<![-\w])font:\s*([^;}]+)/g)) {
      const v = m[1]!.trim();
      if (v === 'inherit' || v === 'var(--code)') continue;
      const lead = /^(?:(\d{3})\s+)?/.exec(v)!, size = splitTop(v.slice(lead[0].length), ' /\t\r\n').find(({text}) => text)?.text;
      assert.match(size ?? '', SIZE, `${f}: font ${v}`);
      if (lead[1]) assert.match(lead[1], /^(400|700|900)$/, `${f}: font ${v}`);
    }
  }
  assert.match(css, /--t-word:\s*17px/);
  assert.match(css, /--t-head:\s*calc\(var\(--u\) \/ \.727\)/);
  assert.match(css, /--t-voice:\s*calc\(2 \* var\(--u\) \/ \.727\)/);
});
