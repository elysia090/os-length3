import {h} from '../../ui/dom.ts';
import {mark} from '../../ui/icons.ts';
import {activateOnPress} from '../../ui/press.ts';
import {PLACE_PAGES, placeStep, purpose, type PlacePage, type PurposeId} from '../../host/purposes.ts';
import {t} from '../../../text/i18n.ts';
import {marks, news, onNews, type News} from '../../../shipto/news.ts';

export type ForgePlace = 'Forge' | 'Files' | 'Prompt';
export interface PlaceCommand {
  label: string;
  run(anchor: HTMLElement): void;
  onPress?: boolean;
}

type Find = (origin: Element | null) => void;

export interface SearchDesk {
  /** The repo in the hand, if any; an empty search can still look for an actual local scope. */
  readonly repo: string | null;
  searchRepo?(repo: string | null, origin?: Element | null, rejoin?: () => HTMLElement | null): void;
}
interface PlaceKeys {
  /** The tab in hand pressed from a contextual view (e.g. Files within Forge): back to the page's own, or false. */
  onCurrent?: () => boolean;
  commands?: () => readonly PlaceCommand[];
  find?: Find;
}

let made = 0;

/** One ink dot on the tab where something waits, said in words to a screen reader. */
function paintNews(tabs: HTMLElement, state = news()) {
  const {inbox, server} = marks(state);
  const waits: Partial<Record<PurposeId, string>> = {inbox: inbox ? t('Unread messages in Inbox') : '', server: server ? t('New posts in server') : ''};
  for (const tab of tabs.querySelectorAll<HTMLElement>('[data-to]')) {
    const said = waits[tab.dataset.to as PurposeId] ?? '';
    tab.classList.toggle('places-news', !!said);
    if (said) tab.setAttribute('aria-description', said);
    else tab.removeAttribute('aria-description');
  }
}

// The shell already looks for news. Update the desks in this document; abandoned desks leave no listeners behind.
onNews((state: News) => {
  for (const tabs of document.querySelectorAll<HTMLElement>('#page .place-tabs')) paintNews(tabs, state);
});

/** Route the corner key to the same Search, using the repo of the desk in hand, if any. */
export function deskSearch(ctx: SearchDesk, repo: () => string | null = () => ctx.repo): Find {
  // A redrawn desk can have the retained Forge's hidden key before its own.
  const rejoin = () => [...document.querySelectorAll<HTMLElement>('#page .forge-search-key')]
    .find(key => !key.closest('[hidden], [inert]') && key.getClientRects().length) ?? null;
  return (origin) => ctx.searchRepo?.(repo(), origin, rejoin);
}

/**
 * The folders' tabs: every place in sight and one press away, the one in hand joined to its folder and its page's
 * heading. A page that is not one of the six (New repo, Remote) is a folder laid out beside them, its tab the last.
 * The tab in hand opens the place's own tools. One tab stop: the arrows go along the row.
 */
export function placeTabs(owner: HTMLElement, page: PurposeId, select: (place: PlacePage) => void,
  {onCurrent, find, commands}: PlaceKeys = {}) {
  const label = h('span', {class: 'places-label', 'data-press-face': ''}, t(purpose(page).label));
  const id = `place-tools-${++made}`;
  const key = h('button', {class: 'forge-places-key', type: 'button', 'data-to': page, 'aria-current': 'page',
    ...(commands ? {'aria-haspopup': 'menu', 'aria-controls': id, 'aria-expanded': 'false', 'aria-keyshortcuts': 'Shift+F10'} : {})},
    label) as HTMLButtonElement;
  const caption = owner.querySelector<HTMLElement>(':scope > h1') ?? h('h1', {});
  caption.classList.add('desk-caption');
  const veil = h('span', {class: 'page-veil places-veil', 'aria-hidden': 'true'});
  caption.replaceChildren(key);
  const others = PLACE_PAGES.filter(place => place !== page).map((place) => {
    const tab = h('button', {class: 'place-tab', type: 'button', 'data-to': place, tabindex: '-1'},
      h('span', {'data-press-face': ''}, t(purpose(place).label))) as HTMLButtonElement;
    tab.addEventListener('click', () => { close(); select(place); });
    return tab;
  });
  const at = PLACE_PAGES.findIndex(place => place === page), split = at < 0 ? others.length : at;
  const row = [...others.slice(0, split), key, ...others.slice(split)];
  const menu = h('div', {class: 'forge-places', id, role: 'menu', 'aria-label': t('Tools'), hidden: ''});
  const tabs = h('nav', {class: 'place-tabs', 'aria-label': t('Places')},
    ...others.slice(0, split), caption, ...others.slice(split), veil, menu);
  owner.prepend(tabs);
  paintNews(tabs);

  let listening: AbortController | null = null;
  let watching: MutationObserver | null = null;
  const close = (back = false) => {
    menu.hidden = true;
    if (commands) key.setAttribute('aria-expanded', 'false');
    listening?.abort(); listening = null;
    watching?.disconnect(); watching = null;
    if (back && owner.isConnected && !owner.closest('[hidden]')) key.focus({preventScroll: true});
  };
  // The quiet ground takes an outside press itself; the work underneath does not receive a second deed.
  veil.addEventListener('pointerdown', e => { if (e.isPrimary && e.button === 0) e.preventDefault(); });
  veil.addEventListener('click', () => close(true));
  veil.addEventListener('wheel', e => e.preventDefault(), {passive: false});

  const pageLabels = new Set(PLACE_PAGES.map(place => purpose(place).label));
  const commandRows = () => (commands?.() ?? []).filter(c => !pageLabels.has(c.label)).map(({label, run, onPress}) => {
    const button = h('button', {class: 'forge-menu-item', type: 'button', role: 'menuitem', tabindex: '-1', 'aria-label': t(label)},
      h('span', {'data-press-face': ''}, t(label))) as HTMLButtonElement;
    const go = () => { close(true); run(key); };
    if (onPress) activateOnPress(button, go);
    else button.addEventListener('click', go);
    return button;
  });
  let rows: HTMLButtonElement[] = [];
  const focus = (b: HTMLButtonElement | undefined, edge?: 'Home' | 'End') => {
    if (!b) return;
    b.focus({preventScroll: true});
    // Take endpoints exactly even if a preceding wheel tick brought a fractional row into view.
    if (edge) { menu.scrollTop = edge === 'Home' ? 0 : menu.scrollHeight; return; }
    const line = b.getBoundingClientRect(), bounds = menu.getBoundingClientRect();
    const top = bounds.top + menu.clientTop, bottom = top + menu.clientHeight;
    if (line.top < top) menu.scrollTop += Math.floor(line.top - top);
    else if (line.bottom > bottom) menu.scrollTop += Math.ceil(line.bottom - bottom);
  };
  const open = () => {
    rows = commandRows();
    if (!rows.length) return false;
    if (!menu.hidden) close();
    menu.replaceChildren(...rows);
    menu.hidden = false;
    // Under its own tab, wherever that stands in the row.
    menu.style.setProperty('--tools-start', `${key.getBoundingClientRect().left}px`);
    key.setAttribute('aria-expanded', 'true');
    menu.dataset.keys = '';
    menu.scrollTop = 0;
    focus(rows[0]);
    const {signal} = listening = new AbortController();
    document.addEventListener('pointerdown', (e) => {
      if (e.target instanceof Node && !tabs.contains(e.target)) close();
    }, {capture: true, signal});
    document.addEventListener('keydown', (e) => {
      if (e.key !== 'Escape' || e.isComposing) return;
      e.preventDefault(); e.stopPropagation(); close(true);
    }, {capture: true, signal});
    // A desk redrawn or retained and hidden does not leave an old menu listening.
    watching = new MutationObserver(() => { if (!owner.isConnected || owner.closest('[hidden]')) close(); });
    watching.observe(document.body, {childList: true, subtree: true, attributes: true, attributeFilter: ['hidden']});
    return true;
  };

  tabs.addEventListener('keydown', (e) => {
    const from = row.indexOf(document.activeElement as HTMLButtonElement);
    if (from < 0 || e.isComposing || e.ctrlKey || e.metaKey || e.altKey) return;
    if (e.key === 'ContextMenu' || e.shiftKey && e.key === 'F10') {
      if (!e.defaultPrevented && !e.repeat && row[from] === key && open()) e.preventDefault();
      return;
    }
    const to = e.key === 'ArrowRight' ? (from + 1) % row.length : e.key === 'ArrowLeft' ? (from + row.length - 1) % row.length
      : e.key === 'Home' ? 0 : e.key === 'End' ? row.length - 1 : null;
    if (to === null) return;
    e.preventDefault();
    row[to]!.focus({preventScroll: true});
  });

  // A finger on the tab in hand: a tap opens its tools, a horizontal drag steps to the neighbouring place. Native
  // vertical pan, pinch zoom, and editors stay alone.
  if (at >= 0) key.classList.add('places-step');
  let touch: {id: number; x: number; y: number} | null = null;
  let suppressClick = false;
  key.addEventListener('pointerdown', (e) => {
    if (!e.isPrimary) return;
    suppressClick = false;
    if (e.pointerType === 'touch' && menu.hidden && at >= 0) touch = {id: e.pointerId, x: e.clientX, y: e.clientY};
  });
  key.addEventListener('pointercancel', (e) => { if (touch?.id === e.pointerId) touch = null; });
  key.addEventListener('pointerup', (e) => {
    if (touch?.id !== e.pointerId) return;
    const x = e.clientX - touch.x, y = e.clientY - touch.y;
    touch = null;
    if (!menu.hidden || Math.abs(x) < 38 || Math.abs(x) < Math.abs(y) * 1.5) return;
    suppressClick = true;
    const destination = placeStep(page, x < 0 ? 1 : -1);
    if (destination) { key.focus({preventScroll: true}); select(destination); }
  });
  key.addEventListener('click', (e) => {
    if (e.detail && suppressClick) { suppressClick = false; return; }
    if (!menu.hidden) close(true);
    else if (!onCurrent?.()) open();
  });
  key.addEventListener('contextmenu', e => { if (menu.hidden && open()) e.preventDefault(); });

  const pointerScroll = () => { delete menu.dataset.keys; };
  menu.addEventListener('wheel', pointerScroll, {passive: true});
  menu.addEventListener('pointerdown', pointerScroll, {passive: true});
  menu.addEventListener('keydown', (e) => {
    const i = rows.indexOf(document.activeElement as HTMLButtonElement);
    const next = e.key === 'ArrowDown' ? (i + 1) % rows.length : e.key === 'ArrowUp' ? (i + rows.length - 1) % rows.length
      : e.key === 'Home' ? 0 : e.key === 'End' ? rows.length - 1 : null;
    if (next !== null) {
      e.preventDefault();
      // End a wheel's snap animation before laying out what the keyboard picked.
      menu.dataset.keys = '';
      focus(rows[next], e.key === 'Home' || e.key === 'End' ? e.key : undefined);
    }
    if (e.key === 'Tab') close(true);
  });
  if (find) {
    const lens = mark('search');
    lens.setAttribute('data-press-face', '');
    const search = h('button', {class: 'forge-search-key', type: 'button', 'aria-label': t('Search')}, lens);
    // The mouse usually takes focus from the paper before click. Return to that paper, not to the key by mistake.
    let pressed: Element | null = null;
    search.addEventListener('pointerdown', (event) => { if (event.isPrimary && event.button === 0) pressed = document.activeElement; });
    search.addEventListener('pointercancel', () => { pressed = null; });
    search.addEventListener('click', (event) => {
      const before = event.detail !== 0 ? pressed : document.activeElement;
      pressed = null;
      close();
      find(before && before !== document.body && !before.closest('[hidden], [inert]') ? before : search);
    });
    owner.append(search);
  }
  return {key, set: (name: string) => { label.textContent = t(name); }, close: () => close()};
}
