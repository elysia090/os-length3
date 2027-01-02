import {h} from '../../ui/dom.ts';
import {mark} from '../../ui/icons.ts';
import {t, tn} from '../../../text/i18n.ts';
import {errorText} from '../../../api/errors.ts';
import {shownName} from '../../../repo/issues.ts';
import {putRight, wordsIn, wordsOf} from '../../../repo/search.ts';
import {PLACE_PAGES, placeName, type PlacePage} from '../../host/places.ts';
import type {Context} from '../kit/context.ts';
import {Here, saidWith, type Found} from './sources.ts';

/** What a search is come back to with. */
export interface SearchState { query: string; only: PlacePage | null; lit: string | null }
interface Ways {
  ctx: Context;
  /** The repo in hand, looked through first, and the place Search was called from. */
  repo: string | null;
  place: string;
  /** The files lately in hand: offered before anything is written. */
  lately(): {repo: string; path: string}[];
  back(): void;
  open(found: Found): void;
}

/** Rows of a place while all are shown; the rest come with its dot. */
const SOME = 6, MANY = 200;
/** What is written goes to the Remote once the hand rests. */
const REST = 120;

/**
 * Search: nothing but the desk, a line to write on, and under it what was found, wherever it is. The line keeps the
 * keyboard throughout; one thing found is lit, the arrows move it and Enter opens it. At the desk's corner a dot for
 * each place says where there is something, and pressed, shows that place's alone.
 */
export function searchScreen(state: SearchState, ways: Ways) {
  const field = h('input', {class: 'search-in', type: 'text', role: 'combobox', 'aria-label': t('Search everything'), 'aria-controls': 'search-found', 'aria-expanded': 'false', 'aria-autocomplete': 'list',
    placeholder: t('Search everything'), autocomplete: 'off', autocapitalize: 'off', spellcheck: 'false', enterkeyhint: 'search', maxlength: '200'}) as HTMLInputElement;
  const close = h('button', {type: 'button', class: 'search-close', 'aria-label': t('Close')}, mark('close'));
  const list = h('div', {class: 'search-list', id: 'search-found', role: 'listbox', 'aria-label': t('Found')}), head = h('p', {class: 'search-head', role: 'status'});
  const paper = h('div', {class: 'search-paper slip', hidden: ''}, head, list);
  const dots = h('div', {class: 'search-dots', role: 'group', 'aria-label': t('Places')}), dotSaid = h('span', {class: 'search-dot-name', 'aria-hidden': 'true'});
  const element = h('div', {class: 'search', role: 'dialog', 'aria-modal': 'true', 'aria-labelledby': 'search-title'},
    h('h1', {class: 'head search-title', id: 'search-title'}, t('Search')), close, h('div', {class: 'search-field slip mine'}, mark('search'), field), paper, h('div', {class: 'search-corner'}, dotSaid, dots));
  const here = new Here(ways.repo, () => { if (field.value.trim()) draw(); });
  let rows: {found: Found | null; go: () => void; element: HTMLElement; key: string}[] = [], lit = state.lit, gone = false, lately = false;
  /** What the Remote answered, and for what. */
  let said: {for: string; found: Found[]} = {for: '', found: []}, asking: AbortController | null = null, later = 0, trouble = '', known: Map<string, number> | null = null, knownOf = 0;
  field.value = state.query;

  const keys = new Map(PLACE_PAGES.map((id) => {
    const dot = h('button', {type: 'button', class: 'search-dot', 'data-to': id, 'aria-pressed': 'false', 'aria-label': placeName(id)});
    // The keyboard stays where one writes.
    dot.addEventListener('pointerdown', (e) => e.preventDefault());
    dot.addEventListener('click', () => { state.only = state.only === id ? null : id; lit = null; draw(); });
    const name = (on: boolean) => () => { const at = on ? id : state.only; dotSaid.textContent = at ? placeName(at) : ''; dotSaid.classList.toggle('chosen', !!at && at === state.only); };
    for (const e of ['pointerenter', 'focus']) dot.addEventListener(e, name(true));
    for (const e of ['pointerleave', 'blur']) dot.addEventListener(e, name(false));
    dots.append(dot);
    return [id, dot];
  }));

  const light = (key: string | null, show = true) => {
    lit = key;
    for (const r of rows) {
      const on = r.key === key;
      r.element.setAttribute('aria-selected', String(on));
      if (!on) continue;
      field.setAttribute('aria-activedescendant', r.element.id);
      if (show) r.element.scrollIntoView({block: 'nearest'});
    }
    if (!rows.some((r) => r.key === key)) field.removeAttribute('aria-activedescendant');
  };
  const marked = (text: string, marks: readonly [number, number][]) => {
    const out: (Node | string)[] = [];
    let from = 0;
    for (const [a, b] of marks) { out.push(text.slice(from, a), h('mark', {}, text.slice(a, b))); from = b; }
    return [...out, text.slice(from)].filter((x) => x !== '');
  };
  const row = (key: string, go: () => void, found: Found | null, ...cells: HTMLElement[]) => {
    const el = h('div', {class: 'search-row', role: 'option', id: `found-${rows.length}`, 'aria-selected': 'false'}, ...cells, h('span', {class: 'search-enter', 'aria-hidden': 'true'}, '↵'));
    el.addEventListener('pointermove', () => { if (lit !== key) light(key, false); });
    el.addEventListener('pointerdown', (e) => e.preventDefault());
    el.addEventListener('click', go);
    rows.push({found, go, element: el, key});
    return el;
  };
  const foundRow = (x: Found, where: string) => row(x.key, () => open(x), x, h('span', {class: 'search-where'}, where), h('b', {class: 'search-name'}, ...(x.again && !where ? [] : marked(x.name, x.nameMarks))),
    h('span', {class: 'search-at'}, x.at), h('span', {class: 'search-words'}, ...marked(x.words, x.marks)));
  const open = (x: Found) => { Object.assign(state, {query: field.value, lit: x.key}); ways.open(x); };

  /** Where one is comes first, then the places in their own order. */
  const order = [...PLACE_PAGES].sort((a, b) => Number(b === ways.place) - Number(a === ways.place));
  function draw() {
    if (gone) return;
    const query = field.value.trim();
    let words = wordsOf(query), all = query ? [...here.find(words), ...(said.for === words.join(' ') ? said.found : [])] : [], instead = '';
    const asked = said.for === words.join(' ') || !words.length;
    if (query && !all.length && here.whole && asked) {
      if (!known || knownOf !== here.things.length) { known = wordsIn(here.texts()); knownOf = here.things.length; }
      const right = putRight(words, known);
      if (right) { words = right; all = here.find(words); instead = right.join(' '); }
    }
    rows = [];
    const groups: HTMLElement[] = [];
    for (const place of order) {
      const mine = dedupe(all.filter((x) => x.place === place)), dot = keys.get(place)!;
      dot.classList.toggle('none', !!query && !mine.length);
      dot.setAttribute('aria-pressed', String(state.only === place));
      dot.setAttribute('aria-label', query ? tn('{place}, {n} found', '{place}, {n} found', mine.length, {place: placeName(place)}) : placeName(place));
      if (!mine.length || state.only && state.only !== place) continue;
      const shown = mine.slice(0, state.only ? MANY : SOME), left = mine.length - shown.length;
      groups.push(h('div', {class: 'search-group', role: 'group', 'aria-label': placeName(place)}, ...shown.map((x, i) => foundRow(x, i ? '' : placeName(place))),
        ...(left && !state.only ? [row(`more\0${place}`, () => { state.only = place; lit = null; draw(); field.focus({preventScroll: true}); }, null, h('span', {class: 'search-where'}), h('span', {class: 'search-more'}, tn('{n} more', '{n} more', left)))] : [])));
    }
    if (!query && lately) {
      const files = ways.lately();
      if (files.length) groups.push(h('div', {class: 'search-group', role: 'group', 'aria-label': t('Lately in hand')}, ...files.map(({repo, path}, i) => foundRow({key: `lately\0${repo}\0${path}`, place: 'forge',
        name: shownName(path), nameMarks: [], at: '', words: repo, marks: [], open: (ctx) => ctx.openRepo(repo, path, 'resume')}, i ? '' : placeName('forge')))));
    }
    const nothing = !!query && !groups.length && here.whole && asked;
    head.replaceChildren(...(trouble && query ? [h('span', {class: 'failed'}, `${t('What was said could not be looked through.')} ${trouble}`)]
      : instead ? [t('No “{word}”. Showing “{other}”.', {word: query, other: instead})] : nothing ? [state.only && all.length ? t('Nothing with “{word}” in {place}.', {word: query, place: placeName(state.only)}) : t('Nothing with “{word}”.', {word: query})] : []));
    list.replaceChildren(...groups);
    paper.hidden = !groups.length && !head.childNodes.length;
    field.setAttribute('aria-expanded', String(groups.length > 0));
    dotSaid.textContent = state.only ? placeName(state.only) : '';
    dotSaid.classList.toggle('chosen', !!state.only);
    light(rows.some((r) => r.key === lit) ? lit : query ? rows[0]?.key ?? null : null, lit !== null);
  }
  /** A thread named so and a post in it lead to one place: the name says it once. */
  const dedupe = (all: Found[]) => { const seen = new Set<string>(); return all.filter((x) => !seen.has(x.key) && seen.add(x.key)); };
  const ask = () => {
    clearTimeout(later);
    asking?.abort();
    const words = wordsOf(field.value), what = words.join(' ');
    if (!what || said.for === what) return;
    later = window.setTimeout(async () => {
      const mine = asking = new AbortController();
      let found: Found[] = [], why = '';
      try { found = await saidWith(words, mine.signal); } catch (e) { if (mine.signal.aborted) return; why = errorText(e); }
      if (gone || mine !== asking) return;
      said = {for: what, found};
      trouble = why;
      draw();
    }, REST);
  };
  field.addEventListener('input', () => { state.query = field.value; state.lit = lit = null; list.scrollTop = 0; lately = false; draw(); ask(); });
  field.addEventListener('click', () => { if (!field.value && !lately) { lately = true; draw(); } });
  close.addEventListener('click', ways.back);
  // Pressed on the bare desk, one is back at work.
  element.addEventListener('pointerdown', (e) => { if (e.target === element && !e.button) { e.preventDefault(); ways.back(); } });
  element.addEventListener('keydown', (e) => {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); ways.back(); return; }
    if ((e.ctrlKey || e.metaKey) && !e.altKey && (e.key === 'k' || e.key === 'p')) { e.preventDefault(); field.focus({preventScroll: true}); field.select(); return; }
    if (e.key === 'Tab') {
      const stops = [field, close, ...keys.values()], at = stops.indexOf(document.activeElement as HTMLInputElement);
      e.preventDefault();
      stops[(at + (e.shiftKey ? -1 : 1) + stops.length) % stops.length]!.focus({preventScroll: true});
      return;
    }
    const dot = [...keys.values()].indexOf(document.activeElement as HTMLElement);
    if (dot >= 0) {
      const step = e.key === 'ArrowRight' ? 1 : e.key === 'ArrowLeft' ? -1 : 0;
      if (step) { e.preventDefault(); [...keys.values()][(dot + step + keys.size) % keys.size]!.focus({preventScroll: true}); }
      return;
    }
    if (e.target !== field) return;
    const at = rows.findIndex((r) => r.key === lit), step = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : e.key === 'PageDown' ? 8 : e.key === 'PageUp' ? -8 : 0;
    if (step) {
      e.preventDefault();
      if (!field.value && !lately) { lately = true; draw(); light(rows[0]?.key ?? null); return; }
      if (rows.length) light(rows[Math.max(0, Math.min(rows.length - 1, at + step))]!.key);
    } else if (e.key === 'Enter') { e.preventDefault(); rows[at]?.go(); }
  });
  return {
    element,
    focus() { field.focus({preventScroll: true}); if (state.query) field.select(); draw(); ask(); },
    close() { gone = true; clearTimeout(later); asking?.abort(); here.close(); element.remove(); },
  };
}
