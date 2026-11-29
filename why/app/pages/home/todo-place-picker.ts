import {todoScroll} from './todo-scroll.ts';
import {h} from '../../ui/dom.ts';
import {store, walkRepo} from '../../../repo/repos.ts';
import {t} from '../../../text/i18n.ts';
import type {Context} from '../kit/context.ts';

export type TodoPlace = {repo: string; path: string; line: number};

export function todoPlacePicker(ctx: Context, id: string, chosen: (place: TodoPlace) => void, back: () => void, start: () => void) {
  const query = h('input', {type: 'search', placeholder: t('Find a file…'), autocomplete: 'off',
    'aria-label': t('Find task file')}) as HTMLInputElement;
  const control = (className: string, label: string) => h('button', {type: 'button', class: className}, label);
  const dismiss = control('home-todo-picker-dismiss', '×');
  dismiss.setAttribute('aria-label', t('Close file search'));
  dismiss.addEventListener('click', back);
  const hits = h('div', {class: 'home-todo-picker-hits'});
  const hitView = h('div', {}, hits);
  const hitRail = todoScroll(hitView, hits, t('File suggestions'), 'files');
  const status = h('span', {role: 'status', class: 'home-todo-picker-status'});
  const scopes = h('div', {class: 'home-todo-picker-scopes', id: id + '-repos', hidden: ''});
  const filter = control('home-todo-picker-filter', t('Filter by repo'));
  filter.setAttribute('aria-controls', scopes.id);
  filter.setAttribute('aria-expanded', 'false');
  const clear = control('home-todo-picker-clear-scope', '');
  const footer = h('div', {class: 'home-todo-picker-footer'}, status, filter, clear);
  const element = h('div', {class: 'home-todo-file-picker', id, hidden: ''},
    h('div', {class: 'home-todo-picker-head'}, query, dismiss), hitRail, footer, scopes);
  let revision = 0;
  let active = false;
  let repo: string | undefined;
  let preferredRepo: string | undefined;
  let names: string[] | null = null;
  let namesFailed = false;
  type Listing = {repo: string; paths: string[]} | null;
  let listings = new Map<string, Promise<Listing>>();
  let currentScope: string[] | null = null;
  let loaded: Listing[] | null = null;
  const leaf = (path: string) => path.split('/').at(-1) ?? path;
  const closeFilter = () => { scopes.hidden = true; filter.setAttribute('aria-expanded', 'false'); };
  const showScope = () => {
    filter.hidden = !names || names.length < 2;
    clear.hidden = !repo;
    clear.textContent = repo ? t('{repo} only', {repo}) + ' ×' : '';
    if (repo) clear.setAttribute('aria-label', t('Search all repos') + ' · ' + clear.textContent);
  };
  const choice = (name: string, source: string, take: () => void, recent = false) => {
    const row = h('button', {type: 'button', class: 'home-todo-picker-choice'},
      h('strong', {}, name), h('span', {}, source), ...(recent ? [h('span', {class: 'home-todo-picker-recent'}, t('Last worked on'))] : []));
    row.addEventListener('click', take);
    return row;
  };
  const shut = () => {
    revision++;
    active = false;
    query.value = '';
    hits.replaceChildren();
    hitRail.hidden = dismiss.hidden = footer.hidden = true;
    status.textContent = '';
    closeFilter();
  };
  shut();
  const draw = () => {
    if (!active) return;
    const q = query.value.trim();
    const m = /^(.*?):([1-9]\d*)$/.exec(q);
    const term = (m?.[1] ?? q).trim().toLowerCase();
    const line = m && Number.isSafeInteger(Number(m[2])) ? Number(m[2]) : 1;
    const rows: HTMLElement[] = [];
    const oldFocus = hits.contains(document.activeElement);
    const last = ctx.leftOff;
    if (!q && last && (!repo || repo === last.repo)) {
      rows.push(choice(leaf(last.path), last.repo + '/' + last.path, async () => {
        const run = revision;
        status.textContent = t('Finding file…');
        try {
          const text = (await store.read(last.repo, last.path)).text;
          if (run !== revision || element.hidden || query.value.trim() || (repo && repo !== last.repo)) return;
          if (text === null) throw new Error('No text');
          chosen({repo: last.repo, path: last.path, line: text.slice(0, last.at ?? text.length).split('\n').length});
        } catch { if (run === revision) status.textContent = t('Could not attach the last file'); }
      }, true));
    }
    if (q && loaded) {
      const found = loaded.flatMap(entry => entry ? entry.paths.filter(path =>
        (entry.repo + '/' + path).toLowerCase().includes(term))
        .map(path => ({repo: entry.repo, path})) : []);
      const rank = (path: string) => leaf(path).toLowerCase() === term ? 2 : Number(leaf(path).toLowerCase().startsWith(term));
      found.sort((a, b) => rank(b.path) - rank(a.path)
        || Number(b.repo === preferredRepo) - Number(a.repo === preferredRepo)
        || a.path.length - b.path.length || a.path.localeCompare(b.path) || a.repo.localeCompare(b.repo));
      for (const {repo: here, path} of found.slice(0, 5))
        rows.push(choice(leaf(path) + (m ? ':' + line : ''), here + '/' + path, () => chosen({repo: here, path, line})));
    }
    hits.replaceChildren(...rows);
    hitRail.hidden = !rows.length;
    hitView.scrollTop = 0;
    if (oldFocus) query.focus();
    if (repo) clear.textContent = q && loaded && !rows.length && loaded.every(Boolean)
      ? t('Search all repos') + ' →' : t('{repo} only', {repo}) + ' ×';
    status.textContent = namesFailed || (loaded?.length && loaded.every(entry => !entry)) ? t('Could not list files')
      : !q ? '' : !loaded ? t('Finding file…') : loaded.some(entry => !entry) ? t('Some repos could not be searched')
      : rows.length ? '' : repo ? t('No matching files in {repo}', {repo}) : t('No matching files');
    // After an async search, reveal the candidate window inside the sheet without
    // scrolling the page or pushing the focused search line out of view.
    if (rows.length && document.activeElement === query) {
      const sheet = element.closest<HTMLElement>('.home-todo-scroll-paper > .home-todo-scroll-view');
      if (sheet) {
        const frame = sheet.getBoundingClientRect();
        const delta = Math.min(element.getBoundingClientRect().bottom - frame.bottom,
          query.getBoundingClientRect().top - frame.top);
        if (delta > 0) sheet.scrollTop += Math.ceil(delta);
      }
    }
  };
  const search = async () => {
    const files = query.value.trim() && names ? (repo ? [repo] : names) : null;
    if (files === null) { draw(); return; }
    if (currentScope === files || (files.length === 1 && currentScope?.length === 1 && files[0] === currentScope[0])) {
      draw(); return;
    }
    const run = revision;
    currentScope = files;
    loaded = null;
    draw();
    const cache = listings;
    const resolve = (name: string) => {
      let result = cache.get(name);
      if (!result) {
        result = walkRepo(name, {shown: true}).then(list => ({repo: name,
          paths: list.filter(e => e.entry.kind === 'file').map(e => e.path)}), () => null);
        cache.set(name, result);
      }
      return result;
    };
    const results: Listing[] = [];
    for (let i = 0; i < files.length; i += 4) {
      if (run !== revision || currentScope !== files) return;
      results.push(...await Promise.all(files.slice(i, i + 4).map(resolve)));
    }
    if (run === revision && currentScope === files) { loaded = results; draw(); }
  };
  const setRepo = (name?: string) => {
    revision++;
    repo = name;
    currentScope = null; loaded = null;
    closeFilter(); showScope();
    query.focus();
    void search();
  };
  clear.addEventListener('click', () => setRepo());
  filter.addEventListener('click', () => {
    if (!scopes.hidden) { closeFilter(); return; }
    const entries = (names ?? []).map(name => {
      const button = control('home-todo-picker-scope', name);
      button.setAttribute('aria-pressed', String(name === repo));
      button.addEventListener('click', () => setRepo(name));
      return button;
    });
    scopes.replaceChildren(...entries);
    scopes.hidden = false;
    filter.setAttribute('aria-expanded', 'true');
    (entries.find(e => e.getAttribute('aria-pressed') === 'true') ?? entries[0])?.focus();
  });
  const open = async (lastRepo?: string) => {
    if (active) return;
    active = true;
    start();
    const run = ++revision;
    names = null; namesFailed = false; loaded = null; repo = undefined; currentScope = null;
    preferredRepo = lastRepo ?? ctx.leftOff?.repo ?? ctx.repo ?? undefined;
    listings = new Map();
    closeFilter(); showScope();
    dismiss.hidden = footer.hidden = false;
    draw();
    try {
      const found = await store.names();
      if (run !== revision) return;
      names = found;
    } catch { if (run === revision) { namesFailed = true; draw(); } return; }
    showScope();
    void search();
  };
  query.addEventListener('focus', () => void open());
  const focus = (lastRepo?: string) => {
    element.hidden = false;
    void open(lastRepo);
    query.focus();
  };
  query.addEventListener('input', (event) => { if (!(event as InputEvent).isComposing) void search(); });
  query.addEventListener('compositionend', () => void search());
  const stepBack = () => {
    if (!scopes.hidden) { closeFilter(); filter.focus(); }
    else back();
  };
  element.addEventListener('keydown', e => {
    if (e.isComposing || e.keyCode === 229 || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;
    if (e.key === 'Escape' && active) {
      e.preventDefault(); e.stopPropagation();
      if (!e.repeat) stepBack();
      return;
    }
    const inScopes = !scopes.hidden && (e.target === filter || scopes.contains(document.activeElement));
    const list = [...(inScopes ? scopes : hits).querySelectorAll('button')];
    const i = list.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === 'ArrowDown' && (e.target === query || (e.target === filter && inScopes) || i >= 0) && list.length) {
      e.preventDefault(); (list[i + 1] ?? list[i])?.focus();
    } else if (e.key === 'ArrowUp' && i >= 0) {
      e.preventDefault(); (list[i - 1] ?? (inScopes ? filter : query)).focus();
    }
  });
  return {element, shut, focus, stepBack, active: () => active};
}
