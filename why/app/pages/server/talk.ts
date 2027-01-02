import {h} from '../../ui/dom.ts';
import {dateFormat} from '../../../text/format.ts';
import {t} from '../../../text/i18n.ts';
import {shown} from '../../../shipto/inbox.ts';
import * as servers from '../../../shipto/servers.ts';
import {coalesced, every} from '../../../api/runs.ts';
import {errorText} from '../../../api/errors.ts';
import {mark} from '../../ui/icons.ts';
import {moreKey} from '../kit/menu.ts';
import {said} from '../kit/said.ts';
import {toUndo, undone} from '../kit/undone.ts';
import {news} from '../../../shipto/news.ts';
import type {Context} from '../kit/context.ts';
import {connection} from '../../../shipto/connection.ts';

// A board's talk: read as a conversation is, oldest above and newest at the
// foot, by the box one writes in. Its people write in it; so may a guest,
// where the board takes them; anyone reads it where the board is open.
//
// It goes on by itself: scrolled near its top, the next older page is read
// in above without moving what is on screen; what came meanwhile is put at
// the foot (followed if the reader is there, else a mark to go down to it).
// And it lets go by itself: a page far out of view is folded to an empty
// box of the height it had, so nothing on screen moves, and one further
// still lets go of its posts too, read again by its range if the reader
// comes back. So scrolling for an hour holds about what a few screens do.

/** How far out of view a page stays drawn, in screens above and below. */
const NEAR = '300% 0px';
/** Pages either side of those drawn that keep their posts while folded. */
const KEEP = 8;
/** How often what came is looked for, while the page is in view. */
const EVERY = 15_000;
/** Reading a page longer than this, the talk says it is reading. */
const SAY_READING = 250;


// Only the place in a transcript is held across topics, never a post or an
// old view. A different Remote session or guest/member scope cannot reuse it.
type Spot = {id: string; at: number; top: number};
const places = new Map<string, Spot>();
let readingAs: string | undefined;

const CLOCK: Intl.DateTimeFormatOptions = {hour: '2-digit', minute: '2-digit', hour12: false};
const DAY_NAME: Intl.DateTimeFormatOptions = {weekday: 'short', month: 'short', day: 'numeric'};
const clock = (ms: number) => dateFormat(CLOCK).format(ms);
function dayName(ms: number): string {
  const now = Date.now();
  if (servers.dayOf(ms) === servers.dayOf(now)) return t('Today');
  if (servers.dayOf(ms) === servers.dayOf(now - 86_400_000)) return t('Yesterday');
  return dateFormat(DAY_NAME).format(ms);
}

/** The talks on screen, by board, each with how to read what came now (`mine`: the reader just wrote, so go to it). */
const onScreen = new Set<{board: string; read(mine: boolean): Promise<void>; seen(): void}>();

/** Write in a board (as one of its people, or as a guest with their token); every talk of it on screen reads it in at once. */
export async function postNow(board: string, body: string, guest?: string): Promise<void> {
  await (guest ? servers.guestPost(board, guest, body) : servers.post(board, body));
  await Promise.all([...onScreen].filter((x) => x.board === board).map((x) => x.read(true)));
}

/** Something came to a board, as the rail heard it: every talk of it on screen reads it in now, not at its next look. */
export function cameTo(board: string) {
  for (const x of onScreen) if (x.board === board) void x.read(false);
}

/** Server came out, or a board read ahead was slid to: what the talks on screen show is seen now (their foot in view). */
export function seenNow() {
  for (const x of onScreen) x.seen();
}

/** A page of the talk as it is held: its posts (null: let go), its box, and whether it is drawn, near the view, being read. */
interface Shown { page: servers.Page; el: HTMLElement; drawn: boolean; near: boolean; reading: boolean }

/**
 * A board's talk, in `scroller` (the box that scrolls it); `member`: read as one of its people.
 * `saw` hears the newest post read: its foot in view (with the window), so what came is seen.
 */
export function timeline(scroller: HTMLElement, board: string, member: boolean, ways: PostWays, saw?: (post: string) => void) {
  return new Talk(scroller, board, member, ways, saw);
}

/** Every post of `board` after post `after`, read a hundred at a time. */
async function allAfter(board: string, member: boolean, after: string): Promise<servers.Post[]> {
  const got: servers.Post[] = [];
  for (;;) {
    const r = await servers.newer(board, member, after, 100);
    got.push(...r.posts);
    if (!r.more || !r.posts.length) return got;
    after = r.posts[r.posts.length - 1].id;
  }
}

/** What a post's reader can do with it, and who it is for. */
export interface PostWays {
  ctx: Context;
  /** Its words put among the things to do here; none where one does not write them. */
  toDo?: (text: string) => void;
}

/** One post: who, what, when. Pointed at or held by the keyboard, the time gives its place to what can be done with it. */
function post(p: servers.Post, runs: boolean, ways: PostWays, drop: (art: HTMLElement) => void): HTMLElement {
  const when = new Date(p.at);
  const [name, domain] = shown(p.by).split('@');
  const where = p.guest ? t('guest') : domain ? `@${domain}` : '';
  const art = h('article', {class: `talk-post has-more${runs ? ' runs' : ''}`, 'data-post': p.id, 'data-time': String(p.at), tabindex: '0'},
    h('b', {class: runs ? 'talk-by sr-only' : 'talk-by'}, name, where ? h('span', {class: 'talk-where'}, ` ${where}`) : null),
    h('p', {class: 'talk-body'}, ...said(ways.ctx, p.body)),
    h('time', {class: 'talk-when', datetime: when.toISOString()}, clock(p.at)));
  const acts = h('span', {class: 'talk-acts'});
  /** Put among what is to be done, once: from its key or from the menu. */
  let toDo: HTMLButtonElement | null = null;
  if (ways.toDo) {
    const box = h('span', {class: 'task-box'}), word = h('span', {}, t('To do')), key = toDo = h('button', {type: 'button', class: 'talk-todo'}, box, word) as HTMLButtonElement;
    key.addEventListener('click', (e) => {
      e.stopPropagation();
      ways.toDo!(p.body);
      box.replaceChildren(mark('check'));
      word.textContent = t('Added');
      key.disabled = true;
    });
    acts.append(key);
  }
  acts.append(moreKey(art, t('the post by {who}', {who: name}), () => [
    ...(toDo && !toDo.disabled ? [{word: t('To do'), deed: 'todo', go: () => toDo!.click()}] : []),
    {word: t('Copy'), deed: 'copy', go: () => navigator.clipboard?.writeText(p.body)},
    ...(p.mayTakeDown ? [{word: t('Delete'), deed: 'delete', apart: true, go: () => drop(art)}] : []),
  ], art));
  art.append(acts);
  return art;
}

/** The posts of one day, on one paper: the day, and how many of them are new. */
function dayPaper(posts: servers.Post[], ways: PostWays & {since: string | null}, before: servers.Post | undefined, drop: (p: servers.Post, art: HTMLElement) => void): HTMLElement {
  const first = posts[0]!, goesOn = !!before && servers.dayOf(before.at) === servers.dayOf(first.at);
  const fresh = ways.since === null ? 0 : posts.filter((p) => p.id > ways.since! && !p.mine).length;
  let prev = goesOn ? before : undefined;
  const rows = posts.map((p) => { const row = post(p, servers.sameRun(prev, p), ways, (art) => drop(p, art)); prev = p; return row; });
  return h('section', {class: `talk-day slip${goesOn ? ' goes-on' : ''}${servers.dayOf(first.at) === servers.dayOf(Date.now()) ? '' : ' past'}`, 'data-day': servers.dayOf(first.at)},
    goesOn ? null : h('h3', {class: 'talk-label'}, h('span', {}, dayName(first.at)), fresh ? h('b', {class: 'talk-new'}, t('{n} new', {n: fresh})) : null), ...rows);
}

/** The talk while it is on screen: the pages it holds, where the reader is, and reading on. */
class Talk {
  readonly root = h('div', {class: 'talk'});
  readonly stop: () => void;
  /** Newest page first; on screen the other way round, newest at the foot. */
  private readonly pages: Shown[] = [];
  private readonly list = h('div', {class: 'talk-pages', role: 'region', 'aria-label': t('Posts')});
  private readonly start = h('div', {class: 'talk-start', 'aria-live': 'polite'});
  private readonly foot = h('div', {class: 'talk-foot'});
  private readonly fresh = h('button', {type: 'button', class: 'key', hidden: ''}) as HTMLButtonElement;
  private done = false;
  private reading = false;
  private unseen = 0;
  private footIn = false;
  /** Something came (or was sent) while the first page was being read: it is read again once that is done. */
  private cameMeanwhile = false;
  private readonly scroller: HTMLElement;
  private readonly board: string;
  private readonly member: boolean;
  private readonly scope: string;
  private readonly placeKey: string;
  private restore: Spot | null;
  private height = 0;
  private readonly ways: PostWays;
  /** How far one had read it on coming to it: what is past that is new, for as long as one stays. */
  private readonly since: string | null;
  private readonly saw: ((post: string) => void) | undefined;
  /** Pages near the view are drawn; far from it, folded. */
  private readonly watch: IntersectionObserver;
  /** The start near the view: the page above it is read. */
  private readonly more: IntersectionObserver;
  // One look at a time; asked again while one is out (one's own post just sent, the rail's news), one more
  // after it, which goes to the foot if any asker had just written.
  private readonly came = coalesced<boolean>((mine) => this.look(mine), (a, b) => a || b);

  constructor(scroller: HTMLElement, board: string, member: boolean, ways: PostWays, saw?: (post: string) => void) {
    this.ways = ways;
    this.since = member ? news().boards.find((b) => b.id === board)?.seen ?? null : null;
    this.scroller = scroller;
    this.board = board;
    this.member = member;
    this.scope = connection()?.session ?? '';
    this.placeKey = `${member ? 'member' : 'public'}:${board}`;
    if (readingAs !== this.scope) { places.clear(); readingAs = this.scope; }
    this.restore = places.get(this.placeKey) ?? null;
    this.saw = saw;
    this.watch = new IntersectionObserver((entries) => this.nearOrFar(entries), {root: scroller, rootMargin: NEAR});
    this.more = new IntersectionObserver((e) => { if (e.some((x) => x.isIntersecting)) void this.older(); }, {root: scroller, rootMargin: '200% 0px 0px 0px'});
    this.fresh.addEventListener('click', () => { this.unseen = 0; this.tell(); this.toFoot(); });
    scroller.addEventListener('scroll', () => this.keepPlace(), {passive: true});
    // If the composition is being written to, the previous viewport tells
    // whether the reader followed the foot or was reading elsewhere.
    const sized = new ResizeObserver(() => {
      const next = scroller.clientHeight;
      if (!next) return;
      const wasAtFoot = this.height && scroller.scrollHeight - scroller.scrollTop - this.height < 3;
      this.height = next;
      if (wasAtFoot && !this.restore) this.toFoot();
    });
    sized.observe(scroller);
    sized.observe(this.root);
    const takeReading = () => { if (this.pages.length) this.restore = null; };
    scroller.addEventListener('wheel', takeReading, {passive: true});
    scroller.addEventListener('pointerdown', takeReading, {passive: true});
    scroller.addEventListener('keydown', (e) => {
      if (['Home', 'End', 'PageUp', 'PageDown', 'ArrowUp', 'ArrowDown'].includes(e.key)) takeReading();
    });
    const here = {board, read: this.came, seen: () => this.read()};
    onScreen.add(here);
    // Back at the foot: what came is seen.
    const seen = new IntersectionObserver((e) => {
      this.footIn = e.some((x) => x.isIntersecting);
      if (this.footIn && this.unseen) { this.unseen = 0; this.tell(); }
      this.read();
    }, {root: scroller});
    // While it is on screen, what came is looked for now and then (not while the page is hidden, slower while nobody is at
    // it, at once when someone comes back: runs.ts paced); once it is gone, all of this stops.
    const polling = every(EVERY, () => { const c = this.came(false); this.read(); return c; }, {
      alive: () => this.root.isConnected, paced: true,
      ended: () => { this.watch.disconnect(); this.more.disconnect(); seen.disconnect(); sized.disconnect(); onScreen.delete(here); },
    });
    this.stop = () => { this.keepPlace(); polling.stop(); };
    // The mark floats over the posts at the foot (its holder has no height), so showing it moves nothing.
    this.root.append(this.start, this.list, this.foot, h('div', {class: 'talk-fresh'}, this.fresh));
    this.more.observe(this.start);
    seen.observe(this.foot);
  }

  /** The foot in view: the newest post held is read. */
  private read() {
    if (!this.active() || this.restore) return;
    if (this.footIn && this.pages.length && this.atFoot() && document.visibilityState === 'visible') this.saw?.(this.pages[0].page.newest);
  }

  private active() {
    return this.root.isConnected && (connection()?.session ?? '') === this.scope && !this.root.closest('[hidden], [inert]');
  }

  private keepPlace() {
    if (!this.active() || this.restore || !this.pages.length) return;
    if (this.atFoot()) { places.delete(this.placeKey); return; }
    const top = this.view().top;
    const row = [...this.list.querySelectorAll<HTMLElement>('[data-post]')]
      .find((el) => el.getBoundingClientRect().bottom > top);
    if (row?.dataset.post && row.dataset.time) {
      places.delete(this.placeKey);
      places.set(this.placeKey, {id: row.dataset.post, at: Number(row.dataset.time), top: row.getBoundingClientRect().top - top});
      // Bound memory independently of how many threads were once visited.
      if (places.size > 64) places.delete(places.keys().next().value!);
    }
  }

  /** Restore an actual author line, even when new posts arrived in the meantime. */
  private locatePlace(more: boolean): boolean {
    if (!this.restore) return false;
    const here = this.restore;
    const rows = [...this.list.querySelectorAll<HTMLElement>('[data-post]')];
    const exact = rows.find((el) => el.dataset.post === here.id);
    const oldest = Number(rows[0]?.dataset.time ?? Infinity);
    if (!exact && more && oldest >= here.at) return true;
    // A removed post restores to its nearest surviving successor, not to a different thread.
    const target = exact ?? rows.find((el) => Number(el.dataset.time) >= here.at) ?? rows.at(-1);
    this.restore = null;
    if (target) this.scroller.scrollTop += target.getBoundingClientRect().top - this.view().top - here.top;
    return false;
  }

  // ---- where the reader is ----

  private view() { return this.scroller.getBoundingClientRect(); }
  private atFoot() { return this.scroller.scrollHeight - this.scroller.scrollTop - this.scroller.clientHeight < 32; }
  private toFoot() { this.scroller.scrollTop = this.scroller.scrollHeight; }

  /** Change what is above the reader without moving what they read. */
  private steady(change: () => void) {
    const anchor = ([...this.list.children] as HTMLElement[]).find((el) => el.getBoundingClientRect().bottom > this.view().top) ?? this.foot;
    const before = anchor.getBoundingClientRect().top;
    change();
    const dy = anchor.getBoundingClientRect().top - before;
    if (dy) this.scroller.scrollTop += dy;
  }

  // ---- drawing and letting go ----

  /** A page's posts, oldest first, a paper a day; a day a page breaks in two is drawn as one. */
  private draw(s: Shown) {
    if (s.drawn || !s.page.posts) return;
    const at = this.pages.indexOf(s), before = this.pages[at + 1]?.page.posts?.[0];
    const days: servers.Post[][] = [];
    for (const p of [...s.page.posts].reverse()) {
      const day = days.at(-1);
      if (day && servers.dayOf(day[0]!.at) === servers.dayOf(p.at)) day.push(p); else days.push([p]);
    }
    s.el.replaceChildren(...days.map((day, i) => dayPaper(day, {...this.ways, since: this.since}, i ? undefined : before, (p, art) => this.drop(p, s, art))));
    s.el.style.height = '';
    s.drawn = true;
  }

  /** The page after one just put before it: its first day may be the one that page ends with. */
  private join(s: Shown | undefined) {
    if (!s?.drawn) return;
    s.drawn = false;
    this.draw(s);
  }

  /** Taken down at once; where it stood is the way back. */
  private drop(p: servers.Post, s: Shown, art: HTMLElement) {
    const held = s.page.posts;
    s.page.posts = held?.filter((q) => q.id !== p.id) ?? null;
    const line = h('div', {class: 'talk-post talk-gone'});
    let refused = false;
    // One presses Undo before the Remote has answered, too: put back only once it is down.
    const going = servers.takeDown(this.board, p.id);
    const back = async () => {
      if (!refused) { await going; await servers.putPostBack(this.board, p.id); }
      s.page.posts = held;
      line.replaceWith(art);
      art.focus({preventScroll: true});
    };
    const element = undone(back, () => this.steady(() => { const day = line.parentElement; line.remove(); if (day && !day.querySelector('.talk-post')) day.remove(); }));
    line.append(element);
    art.replaceWith(line);
    toUndo(line);
    going.catch((e: unknown) => {
      // Not taken down: it stands where it did, and says so.
      refused = true;
      if (!line.isConnected) return;
      void back().then(() => art.append(h('p', {class: 'talk-body failed', role: 'alert'}, `${t('Not deleted.')} ${errorText(e)}`)));
    });
  }

  /** An empty box of the height it had: nothing on screen moves. */
  private fold(s: Shown) {
    if (!s.drawn) return;
    s.el.style.height = `${s.el.offsetHeight}px`;
    s.el.replaceChildren();
    s.drawn = false;
  }

  private above(s: Shown) { return s.el.getBoundingClientRect().bottom <= this.view().top; }

  /** A page come near: drawn, its posts read again first if they were let go. */
  private async bring(s: Shown) {
    if (!s.page.posts) {
      if (s.reading) return;
      s.reading = true;
      try { s.page.posts = (await servers.range(this.board, this.member, s.page.oldest, s.page.newest)).posts; } catch { return; } finally { s.reading = false; }
      if (!s.near) return;
    }
    if (this.above(s)) this.steady(() => this.draw(s)); else this.draw(s);
  }

  /** Folded pages far from every drawn one let go of their posts. */
  private letGo() {
    const near = this.pages.flatMap((s, i) => (s.near ? [i] : []));
    for (const i of servers.farFrom(this.pages.length, near, KEEP)) if (!this.pages[i].drawn) this.pages[i].page.posts = null;
  }

  private nearOrFar(entries: IntersectionObserverEntry[]) {
    if (!this.active()) return;
    for (const e of entries) {
      const s = this.pages.find((x) => x.el === e.target);
      if (!s) continue;
      s.near = e.isIntersecting;
      if (s.near) void this.bring(s); else this.fold(s);
    }
    this.letGo();
  }

  /** A page older than all (above them) or newer than all (at the foot). */
  private add(page: servers.Page, where: 'older' | 'newer') {
    const s: Shown = {page, el: h('div', {class: 'talk-page'}), drawn: false, near: true, reading: false};
    if (where === 'older') { this.pages.push(s); this.list.prepend(s.el); } else { this.pages.unshift(s); this.list.append(s.el); }
    this.draw(s);
    this.watch.observe(s.el);
    return s;
  }

  // ---- reading on: older above, what came at the foot ----

  private nearStart() { return this.start.getBoundingClientRect().bottom > this.view().top - 2 * this.view().height; }

  /** Read the page above; `fresh`: a post just came to a talk that had none (its first), which comes in as one does. */
  private async older(mine = false) {
    if (this.reading || this.done) return;
    this.reading = true;
    let seek = false;
    this.list.setAttribute('aria-busy', 'true');
    // Said only when reading takes a while: a page read at once comes without a word flashing before it (a board just
    // made said No posts yet as it was named, and says it again, not Reading… between).
    const saying = window.setTimeout(() => { this.start.textContent = t('Loading…'); }, SAY_READING);
    try {
      const r = await servers.older(this.board, this.member, this.pages.at(-1)?.page.oldest ?? null);
      if (!this.root.isConnected) return;
      this.addOlder(r.posts, mine);
      this.done = !r.more;
      seek = this.active() && this.locatePlace(r.more);
        this.start.textContent = this.done && !this.pages.length && !this.member ? t('Nothing said here yet.') : '';
    } catch (e) { this.start.textContent = errorText(e); this.reading = false; return; } finally { clearTimeout(saying); this.list.setAttribute('aria-busy', 'false'); this.root.dataset.read = ''; }
    this.reading = false;
    // Something came while the first page was being read (one's own post, just sent): read again, so it shows.
    if (this.cameMeanwhile) { this.cameMeanwhile = false; if (!this.pages.length) { this.done = false; void this.older(); } else void this.came(true); return; }
    // A short page leaves the start in view: read on.
    if (!this.done && this.active() && (seek || this.nearStart())) void this.older();
  }

  /** Older pages are inserted above the reading position; a first visit starts at the latest overflow. */
  private addOlder(posts: servers.Post[], mine: boolean) {
    const page = servers.pageOf(posts);
    if (!page) return;
    if (this.pages.length) { const after = this.pages.at(-1); this.steady(() => { this.add(page, 'older'); this.join(after); }); return; }
    this.add(page, 'older');
    if (this.active() && (mine || !this.restore)) this.toFoot();
    this.read();
  }

  private tell() {
    this.fresh.hidden = this.unseen === 0;
    this.fresh.textContent = t('{n} new', {n: this.unseen});
  }

  /** What came since the newest post held, put at the foot; `mine`: the reader just wrote, so go to it. */
  private async look(mine: boolean): Promise<void> {
    if (!this.root.isConnected || (connection()?.session ?? '') !== this.scope) return;
    if (!this.pages.length) {
      this.done = false;
      if (this.reading) { this.cameMeanwhile = true; return; }
      return this.older(mine);
    }
    try {
      const got = await allAfter(this.board, this.member, this.pages[0].page.newest);
      if (this.root.isConnected && (connection()?.session ?? '') === this.scope && got.length) this.addNewer(got, mine);
    } catch { /* tried again on the next look */ }
  }

  /** New arrivals do not move a place held higher up. One's own post does go to the foot. */
  private addNewer(got: servers.Post[], mine: boolean) {
    const open = this.active();
    const following = open && (mine || (!this.restore && this.atFoot()));
    for (const page of servers.onTop(got).reverse()) this.add(page, 'newer');
    if (following) { this.restore = null; this.toFoot(); this.read(); }
    else { this.unseen += got.length; this.tell(); }
  }
}
