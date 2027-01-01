import {h} from '../../ui/dom.ts';
import {mark} from '../../ui/icons.ts';
import {PLACE_PAGES, placeName, placeStep, type PlacePage, type PurposeId} from '../../host/places.ts';
import {onReach, remoteAway} from '../../../shipto/connection.ts';
import {writing} from './typing.ts';
import {t} from '../../../text/i18n.ts';
import {marks, news, onNews, type News} from '../../../shipto/news.ts';
import {foldIndex} from './index-fold.ts';
import {ranUnseen, onRanUnseen} from '../prompt/unseen-runs.ts';

type Find = (origin: Element | null) => void;

export interface SearchDesk {
  /** The repo in the hand, if any; an empty search can still look for an actual local scope. */
  readonly repo: string | null;
  searchRepo?(repo: string | null, origin?: Element | null, rejoin?: () => HTMLElement | null): void;
}
interface PlaceKeys {
  /** The tab in hand pressed: what it brings back, if the place has more than one view. */
  onCurrent?: () => unknown;
  find?: Find;
}

/** A dot on the tab where something waits, said in words to a screen reader. */
function paintNews(tabs: HTMLElement, state = news()) {
  const {inbox, server} = marks(state);
  const waits: Partial<Record<PurposeId, string>> = {inbox: inbox ? t('Unread messages in Inbox') : '', server: server ? t('New posts in server') : '',
    forge: ranUnseen() ? t('A run has ended') : '', home: remoteAway() ? t('Cannot connect to Remote') : ''};
  for (const tab of tabs.querySelectorAll<HTMLElement>('[data-to]')) {
    const said = waits[tab.dataset.to as PurposeId] ?? '';
    tab.classList.toggle('places-news', !!said);
    if (said) tab.setAttribute('aria-description', said); else tab.removeAttribute('aria-description');
  }
}
const paintAll = (state?: News) => { for (const tabs of document.querySelectorAll<HTMLElement>('#page .place-tabs')) paintNews(tabs, state); };
onNews(paintAll);
onRanUnseen(() => paintAll());
onReach(() => paintAll());

// Search is one key away from every place: Ctrl+K, and / while nothing is being written.
document.addEventListener('keydown', (e) => {
  if (e.defaultPrevented || e.isComposing || e.altKey || (e.target as Element | null)?.closest?.('[data-raw]')) return;
  const key = e.key.toLowerCase(), held = e.ctrlKey || e.metaKey;
  if (!(held ? !e.shiftKey && (key === 'k' || key === 'p') || e.shiftKey && key === 'f' : key === '/' && !writing())) return;
  const lens = [...document.querySelectorAll<HTMLElement>('#page:not([inert]) .place-lens')].find((el) => el.getClientRects().length);
  if (!lens) return;
  e.preventDefault();
  lens.click();
});

/** Search, from any place's lens, on the repo of the desk in hand, if any. */
export function deskSearch(ctx: SearchDesk, repo: () => string | null = () => ctx.repo): Find {
  // A redrawn desk can have the retained Forge's hidden key before its own.
  const rejoin = () => [...document.querySelectorAll<HTMLElement>('#page .place-lens')]
    .find((key) => !key.closest('[hidden], [inert]') && key.getClientRects().length) ?? null;
  return (origin) => ctx.searchRepo?.(repo(), origin, rejoin);
}

/**
 * The folders' tabs: every place in sight and one press away, the one in hand grown out of its folder; and at the desk's
 * other end the lens. A page that is not one of the six (Remote) is a folder beside them, its tab the last. One tab stop:
 * the arrows go along the row. A press goes there as it is let go.
 */
export function placeTabs(owner: HTMLElement, page: PurposeId, select: (place: PlacePage) => void, {onCurrent, find}: PlaceKeys = {}) {
  const label = h('span', {class: 'places-label'}, placeName(page));
  const key = h('button', {class: 'place-tab', type: 'button', 'data-to': page, 'aria-current': 'page'}, label) as HTMLButtonElement;
  key.addEventListener('click', () => onCurrent?.());
  const at = PLACE_PAGES.findIndex((place) => place === page);
  const row = PLACE_PAGES.filter((place) => place !== page).map((place) => {
    const tab = h('button', {class: 'place-tab', type: 'button', 'data-to': place, tabindex: '-1'}, h('span', {class: 'places-label'}, placeName(place))) as HTMLButtonElement;
    tab.addEventListener('click', () => select(place));
    return tab;
  });
  row.splice(at < 0 ? row.length : at, 0, key);
  const tabs = h('nav', {class: 'place-tabs', 'aria-label': t('Places')}, ...row);
  owner.prepend(tabs);
  foldIndex(owner, page, placeName(page));
  // Where there are more than fit, the row is drawn along to the one open.
  requestAnimationFrame(() => { if (tabs.scrollWidth > tabs.clientWidth) tabs.querySelector('[aria-current]')?.scrollIntoView({block: 'nearest', inline: 'nearest'}); });
  paintNews(tabs);
  tabs.addEventListener('keydown', (e) => {
    const from = row.indexOf(document.activeElement as HTMLButtonElement);
    if (from < 0 || e.isComposing || e.ctrlKey || e.metaKey || e.altKey) return;
    const to = e.key === 'ArrowRight' ? (from + 1) % row.length : e.key === 'ArrowLeft' ? (from + row.length - 1) % row.length
      : e.key === 'Home' ? 0 : e.key === 'End' ? row.length - 1 : null;
    if (to === null) return;
    e.preventDefault();
    row[to]!.focus({preventScroll: true});
  });

  // A finger drawn along the tabs steps to the neighbouring place; an upright pan and a pinch stay the browser's.
  let touch: {id: number; x: number; y: number} | null = null, stepped = false;
  tabs.addEventListener('pointerdown', (e) => {
    if (!e.isPrimary) return;
    stepped = false;
    if (e.pointerType === 'touch' && at >= 0) touch = {id: e.pointerId, x: e.clientX, y: e.clientY};
  });
  tabs.addEventListener('pointercancel', (e) => { if (touch?.id === e.pointerId) touch = null; });
  tabs.addEventListener('pointerup', (e) => {
    if (touch?.id !== e.pointerId) return;
    const x = e.clientX - touch.x, y = e.clientY - touch.y;
    touch = null;
    if (Math.abs(x) < 38 || Math.abs(x) < Math.abs(y) * 1.5) return;
    stepped = true;
    const to = placeStep(page, x < 0 ? 1 : -1);
    if (to) select(to);
  });
  tabs.addEventListener('click', (e) => { if (e.detail && stepped) { stepped = false; e.preventDefault(); e.stopPropagation(); } }, true);

  if (find) {
    const lens = mark('search');
    const search = h('button', {class: 'place-lens', type: 'button', 'aria-label': t('Search'), 'aria-keyshortcuts': 'Control+K Meta+K /'}, lens);
    // The mouse usually takes the keyboard from the paper before the click. Closing, it goes back to the paper.
    let pressed: Element | null = null;
    search.addEventListener('pointerdown', (e) => { if (e.isPrimary && e.button === 0) pressed = document.activeElement; });
    search.addEventListener('pointercancel', () => { pressed = null; });
    search.addEventListener('click', (e) => {
      const before = e.detail !== 0 ? pressed : document.activeElement;
      pressed = null;
      find(before && before !== document.body && !before.closest('[hidden], [inert]') ? before : search);
    });
    owner.append(search);
  }
  return {key, tabs};
}
