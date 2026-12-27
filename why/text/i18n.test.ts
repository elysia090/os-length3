import assert from 'node:assert/strict';
import {readdirSync, readFileSync, statSync} from 'node:fs';
import {join} from 'node:path';
import {test} from 'node:test';
import {DOWNLOAD_MESSAGES} from '../../ricebox/distribution/runtime/release/download.ts';
import {missing, setLang, t, tn} from './i18n.ts';

/** why's own folder: its parts, each with what a page runs of it and what the core does, and its window. */
const WHY = new URL('..', import.meta.url).pathname;
/** The catalog itself (the Japanese, and what reads it), which is where a text is kept and not where one is said. */
const isCatalog = (p: string) => /\/text\/(ja(-[a-z]+)?|i18n)\.ts$/.test(p);
/** The Remote, which says its own (below), and the faces Rust writes; what drives why whole, and what is made. */
const REMOTE = join(WHY, 'shipto', 'remote');
const NOT_SOURCE = new Set(['test', 'cli', 'desktop', 'web', 'target', 'node_modules']);

/** Every file of why's source ending in `ext` (not a test, not the catalog), the Remote's too when `remote`. */
function sources(ext: string, remote = false, dir = WHY, out: string[] = []): string[] {
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) { if (!NOT_SOURCE.has(name) && !name.startsWith('.') && (remote || p !== REMOTE)) sources(ext, remote, p, out); continue; }
    if (p.endsWith(ext) && !p.endsWith(`.test${ext}`) && !isCatalog(p)) out.push(p);
  }
  return out;
}

/** Every literal handed to t() / tn() in the app's source. */
function texts(out: string[] = []): string[] {
  for (const p of sources('.ts')) {
    const src = readFileSync(p, 'utf8');
    for (const m of src.matchAll(/\bt\(\s*'((?:[^'\\]|\\.)*)'/g)) out.push(m[1].replace(/\\'/g, "'"));
    for (const m of src.matchAll(/\btn\(\s*'((?:[^'\\]|\\.)*)',\s*'((?:[^'\\]|\\.)*)'/g)) out.push(m[1], m[2]);
  }
  return out;
}

test('every English text has its Japanese', async () => {
  const all = [...new Set([...texts(), ...DOWNLOAD_MESSAGES])];
  assert.deepEqual(await missing(all), []);
});

test('English by default; Japanese when chosen; placeholders filled in either', async () => {
  assert.equal(t('{n} min ago', {n: 3}), '3 min ago');
  await setLang('ja');
  assert.equal(t('{n} min ago', {n: 3}), '3分前');
  assert.equal(t('a text nobody translated'), 'a text nobody translated');
  await setLang('en');
  assert.equal(tn('{n} file', '{n} files', 1), '1 file');
});

test('no Japanese is written outside the catalog', () => {
  const offenders: string[] = [];
  for (const p of sources('.ts')) {
    // boot.ts says why the app cannot start before the app (and its catalog) can: in both languages, as it must.
    if (p.endsWith('/main/boot.ts')) continue;
    readFileSync(p, 'utf8').split('\n').forEach((line, i) => {
      const code = line.replace(/\/\/.*$/, '').replace(/^\s*\*.*$/, '');
      if (/['"`][^'"`]*[\u3040-\u30ff\u4e00-\u9fff]/.test(code)) offenders.push(`${p.slice(WHY.length)}:${i + 1}`);
    });
  }
  assert.deepEqual(offenders, []);
});

// What the Remote says when it refuses reaches a person as it comes (remote.ts passes it through t()):
// every error and every reason it answers with is a literal English sentence with its Japanese, but the
// few only a client ever reads (a malformed request, a session it does not know, a page not the app's).
const MACHINE = new Set(['not signed in', 'not from the app', 'a list of digests', 'at most 64 digests', 'a diff', 'a cut', 'verdict', 'a value and its version',
  'a signal', 'too many', 'an item', 'done', 'a place', 'a post', 'private, servers or everyone']);

test('every error the Remote can answer with has its Japanese', async () => {
  const dir = new URL('../shipto/remote/', import.meta.url).pathname;
  const said: string[] = [], unread: string[] = [];
  // Each part's folder (not its tests, nor the migrations).
  for (const name of readdirSync(dir, {recursive: true}) as string[]) {
    if (!name.endsWith('.ts') || name.endsWith('.test.ts') || name.startsWith('tests/')) continue;
    const src = readFileSync(join(dir, name), 'utf8');
    for (const m of src.matchAll(/\b(?:error|why): (?:'((?:[^'\\]|\\.)*)'|"((?:[^"\\]|\\.)*)"|([^,}\s]+))/g)) {
      // Not a literal: a reason handed on (`to.why`) or the type of one; anything else could say anything.
      if (m[3] !== undefined) { if (!/^(\w+\.why|string)$/.test(m[3])) unread.push(`${name}: ${m[3]}`); continue; }
      said.push((m[1] ?? m[2]).replace(/\\'/g, "'"));
    }
  }
  assert.ok(said.length > 50, String(said.length));
  assert.deepEqual(unread, []);
  assert.deepEqual(await missing([...new Set(said)].filter((s) => !MACHINE.has(s))), []);
});

// How Japanese is written beside Latin words and numbers (a Latin word a space apart from kana and kanji).
const catalog = () => readdirSync(new URL('.', import.meta.url).pathname).filter((f) => /^ja-[a-z]+\.ts$/.test(f))
  .flatMap((f) => [...readFileSync(new URL(`./${f}`, import.meta.url), 'utf8')
    .matchAll(/^\s*(?:'((?:[^'\\]|\\.)*)'|"((?:[^"\\]|\\.)*)"): '((?:[^'\\]|\\.)*)'/gm)]
    .map((m) => ({file: f, en: m[1] ?? m[2], ja: m[3]})));
const KANA_KANJI = '\\u3040-\\u30fa\\u30fc-\\u30ff\\u3400-\\u9fff';
const NAMES = 'name|server|board|repo|who|address|path|client|issue|date|list|query';

test('Japanese is written one way beside Latin words, numbers and names', () => {
  const rules: [string, RegExp][] = [
    ['a Latin word is a space apart', new RegExp(`[A-Za-z][${KANA_KANJI}]|[${KANA_KANJI}][A-Za-z]`)],
    ['a number and its counter are one', /(?<![A-Za-z\d])(\d+|\{(n|m|open|all)\}) (日|年|月|週|時間|分|秒|件|個|行|文字|回|人|台|版|ファイル|プロセス)/],
    ['a name is set apart by t(), not by hand', new RegExp(`\\{(${NAMES})\\} [${KANA_KANJI}]|[${KANA_KANJI}] \\{(${NAMES})\\}`)],
    ['a colon after Japanese is full width', new RegExp(`[${KANA_KANJI}]:`)],
  ];
  const broken = catalog().flatMap((e) => rules.filter(([, r]) => r.test(e.ja.replace(/\{\w+\}/g, (p) => p))).map(([why]) => `${why}: ${e.ja}`));
  assert.deepEqual(broken, []);
});

test('each English text has one Japanese', () => {
  const seen = new Map<string, string>();
  const twice = catalog().filter((e) => { const had = seen.get(e.en); seen.set(e.en, e.ja); return had !== undefined; }).map((e) => `${e.file}: ${e.en}`);
  assert.deepEqual(twice, []);
});

test('a name is a space apart from Japanese only when it is Latin', async () => {
  await setLang('ja');
  assert.equal(t('To members of {server}', {server: '旅行'}), '旅行のメンバーへ');
  assert.equal(t('To members of {server}', {server: 'trip'}), 'trip のメンバーへ');
  assert.equal(t('To members of {server}', {server: 'trip42'}), 'trip42 のメンバーへ');
  assert.equal(t('To members of {server}', {server: '42'}), '42のメンバーへ');
  assert.equal(t('{n} new posts', {n: 3}), '新しい投稿：3件');
  await setLang('en');
  assert.equal(t('To members of {server}', {server: 'trip'}), 'To members of trip');
});

test('no Japanese is kept for a text nothing says', () => {
  // Every source that may say a text: the app's (t() and the words it hands to t()), the Remote's (its refusals) and
  // the core's (what it says as the app's own words). Ricebox supplies its keys explicitly.
  const said = [...sources('.ts', true), ...sources('.rs')].map((p) => readFileSync(p, 'utf8')).join('\n');
  // As written in a source: an apostrophe escaped in a single-quoted literal, or not.
  const ways = (en: string) => [en, en.replace(/\\'/g, "'"), en.replace(/'/g, "\\'")];
  const external = new Set<string>(DOWNLOAD_MESSAGES);
  const unsaid = catalog().filter((e) => !external.has(e.en) && !ways(e.en).some((w) => said.includes(w))).map((e) => `${e.file}: ${e.en}`);
  assert.deepEqual(unsaid, []);
});
