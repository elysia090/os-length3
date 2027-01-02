import {setWindowTitle} from '../../api/tauri.ts';
import type {Context, Writing} from '../pages/kit/context.ts';
import {home} from '../pages/home/home.ts';
import {onRenamed} from '../../repo/repos.ts';
import {begin} from '../../shipto/lifecycle.ts';
import {writeLeftBack} from '../../prompt/copy/write-back.ts';
import {afterPromptRecovery} from './prompt-recovery.ts';
import {keepFocus} from '../ui/focus.ts';
import {learnHome} from '../../shipto/inbox.ts';
import {begin as lookForNews, look} from '../../shipto/news.ts';
import {about, claim, connection, enterWith, holdAsk, justSignedIn, mayAsk, onConnection, onReach, remoteAway, signInFailed} from '../../shipto/connection.ts';
import {cameBackFromStripe, isPaidTier} from '../../shipto/plan.ts';
import {every} from '../../api/runs.ts';
import {heldInvite, holdInvite, inviteIn} from '../../shipto/servers.ts';
import {getState, loadState, onState} from '../../home/state.ts';
import {inEffect} from '../../home/dotfiles.ts';
import {NAME as LOOK, wear} from '../ui/look.ts';
import {onLang, t, useLang} from '../../text/i18n.ts';
import {placeName, restorePlace, type PurposeId} from '../host/places.ts';
import {touch} from '../ui/touch.ts';
import {closeMenu} from '../pages/kit/menu.ts';
import {settle} from '../pages/kit/undone.ts';
import {waysOut} from '../ui/way-out.ts';
import {prime} from '../ui/keys.ts';
import {drawing} from '../ui/whole.ts';
import {caret} from '../ui/caret.ts';
import {scrollbars} from '../ui/scrollbars.ts';
import {SearchTrail} from './search-trail.ts';

// boot.js says the app could not start unless it hears this.
document.documentElement.classList.add('started');

const PURPOSE_KEY = 'why.os.purpose';
const REPO_KEY = 'why.os.repo';
/** The file last read in Forge, and its repo: where Home says the person left off. */
const FILE_KEY = 'why.os.file';

const $ = (id: string) => document.getElementById(id)!;
let current: PurposeId = 'home';
/** Whether a page has been drawn yet: before the first, the page holds only what says the scripts did not run. */
let opened = false;
/** Who is in (the Remote and the account), as the page was last drawn for them. */
const whoIsIn = () => { const c = connection(); return c ? `${c.url}\n${c.user ?? ''}` : null; };
let wasIn: string | null = null;
function load(key: string): string | null {
  try { return localStorage.getItem(key); } catch { return null; }
}

function save(key: string, value: string) {
  try { localStorage.setItem(key, value); } catch { /* convenience only */ }
}

/** A place's page, drawn for the shell. */
type Drawn = (ctx: Context) => Node[];
/** Forge's module once brought: what the shell asks of Forge besides its page (what it keeps, what it shows next). */
let forgeOf: typeof import('../pages/forge/forge.ts') | null = null;
/**
 * Each place's page but Home's, brought when it is first drawn (all of them once Home stands, in the time the page
 * has to spare): the code of the places not shown is no part of what the page must fetch and run before it draws.
 */
const BRING: Partial<Record<PurposeId, () => Promise<Drawn>>> = {
  'forge': () => import('../pages/forge/forge.ts').then((m) => { forgeOf = m; return m.forge; }),
  'git': () => import('../pages/git/git.ts').then((m) => m.git),
  'runtime': () => import('../pages/runtime/runtime.ts').then((m) => m.runtime),
  'remote': () => import('../pages/remote/remote.ts').then((m) => m.remote),
  'inbox': () => import('../pages/inbox/inbox.ts').then((m) => m.inboxPage),
  'server': () => import('../pages/server/page.ts').then((m) => (c: Context) => m.serverPage(c, () => { if (current === 'server') void render(); })),
};
const pages: Partial<Record<PurposeId, Drawn>> = {home};
const bringing = new Map<PurposeId, Promise<void>>();
/** The place's page being brought, or null once it is here (or the place has none of its own). */
function brought(id: PurposeId): Promise<void> | null {
  const bring = BRING[id];
  if (pages[id] || !bring) return null;
  let p = bringing.get(id);
  if (!p) {
    p = bring().then((drawn) => { pages[id] = drawn; });
    // Not brought (the line went): asked again the next time.
    p.catch(() => bringing.delete(id));
    bringing.set(id, p);
  }
  return p;
}

let openRepo = load(REPO_KEY);
/**
 * `name` opened in Forge (see Context.openRepo), `keyboard` where the keyboard was when it was asked: read then, not
 * once Forge's code has come, so a keyboard put elsewhere meanwhile is not taken back (forge.ts revealNext).
 */
function openRepoFrom(keyboard: Element | null, name: string, path: string, write: Writing, line: number) {
  const bringing = brought('forge');
  if (bringing) { void bringing.then(() => openRepoFrom(keyboard, name, path, write, line)); return; }
  const f = forgeOf!;
  if (current === 'forge' && f.showInForge(name, path, write, line)) return;
  ctx.remember(name);
  f.revealNext(path, write, line, keyboard);
  void select('forge');
}

/** What a place was asked to open at, until its page takes it. */
let wanted: {place: PurposeId; at: string[]} | null = null;
/** How the page on screen brings out another of its things. */
let shows: ((at: string[]) => void) | null = null;
/** Where Back or Forward went while the page on screen was not ready to say so. */
let late: string[] | null = null;
const same = (a: unknown, b: readonly string[]) => Array.isArray(a) && a.length === b.length && a.every((x, i) => x === b[i]);
/** A place, and a thing in it, as the address says it: #/git/field-notes/3.md */
const addressOf = (place: string, at: readonly string[] = []) => `#/${[place, ...at].map(encodeURIComponent).join('/')}`;
function fromAddress(hash: string): {place: PurposeId; at: string[]} | null {
  if (!hash.startsWith('#/')) return null;
  try {
    const [place, ...at] = hash.slice(2).split('/').map(decodeURIComponent);
    return place && restorePlace(place) === place ? {place: place as PurposeId, at: at.filter(Boolean)} : null;
  } catch { return null; }
}

const ctx: Context = {
  go(id, at) {
    if (at) {
      if (current === id && shows) { shows([...at]); return Promise.resolve(); }
      wanted = {place: id, at: [...at]};
    }
    return select(id);
  },
  wanted() { const was = wanted; wanted = null; return was?.place === current ? was.at : null; },
  holds(at, show, instead = false) {
    shows = show;
    if (late) { const to = late; late = null; if (!same(to, at)) { show(to); return; } }
    const state = history.state as {place?: unknown; at?: unknown} | null;
    if (state?.place !== current || same(state.at, at)) return;
    const next = {...state, at: [...at]};
    // Coming to a place and to its thing, or to the thing within it, is one step; going from thing to thing is one each.
    const was = state.at;
    if (instead || !Array.isArray(was) || was.length < at.length && was.every((x, i) => x === at[i])) history.replaceState(next, '', addressOf(current, at)); else history.pushState(next, '', addressOf(current, at));
  },
  openRepo(name, path = '', write = false, line = 0) { openRepoFrom(document.activeElement, name, path, write, line); },
  openPrompt(name) {
    const keyboard = document.activeElement, open = () => { forgeOf!.promptNext(); openRepoFrom(keyboard, name, '', false, 0); }, bringing = brought('forge');
    if (bringing) void bringing.then(open); else open();
  },
  remember(name) { openRepo = name; save(REPO_KEY, name); },
  leftAt(repo, path, at) { save(FILE_KEY, JSON.stringify({repo, path, at, time: Date.now()})); },
  searchRepo(repo, origin, rejoin) {
    ++asked;
    searchTrail.start(repo, current, origin ?? document.activeElement, rejoin);
  },
  get repo() { return openRepo; },
  get leftOff() {
    try {
      const was = JSON.parse(load(FILE_KEY) ?? 'null') as {repo?: unknown; path?: unknown; at?: unknown; time?: unknown} | null;
      return was && typeof was.repo === 'string' && typeof was.path === 'string' ? {
        repo: was.repo, path: was.path, at: typeof was.at === 'number' ? was.at : null,
        time: typeof was.time === 'number' && Number.isFinite(was.time) ? was.time : undefined,
      } : null;
    } catch { return null; }
  },
  rerender: () => { void render(); },
};

const searchTrail = new SearchTrail({
  ctx,
  page: $('page'),
  files: (repo) => forgeOf?.searchPaths(repo) ?? [],
  open(found) {
    searchTrail.leave(false);
    // Found in the place in hand, it is still a step on: Back is the search again.
    if (current === found.place) history.pushState({place: current}, '', addressOf(current));
    found.open(ctx);
  },
  named: () => named(),
});

// A repo renamed: the repo worked on and where one left off follow it (each page's own holds follow it there).
onRenamed((from, to) => {
  if (openRepo === from) ctx.remember(to);
  const was = ctx.leftOff;
  if (was?.repo === from) save(FILE_KEY, JSON.stringify({...was, repo: to}));
});

// A control drawn again or held while its deed runs gives the keyboard back, never to the body (focus.ts).
keepFocus();
touch();
waysOut();
caret();
scrollbars();
// The look as the person at this device has changed it (their .everyday, of the dotfiles taken here: ui/look.ts): worn
// once what Home keeps is read, and again whenever the dotfiles move. With none, the page is as its sheets have it.
const worn = () => { wear(inEffect()[LOOK]); };
onState((key) => { if (key === 'dotfiles' || key === 'trusted') worn(); });
/** Newer navigation supersedes unresolved loading; animation never delays the destination or input. */
let asked = 0;
/** `id` gone to; `stepped`, by Back or Forward (the window's history is already there: no new step). */
function select(id: PurposeId, stepped = false): Promise<void> {
  const bringing = brought(id), mine = ++asked;
  if (bringing) return bringing.then(() => { if (mine === asked) return select(id, stepped); });
  searchTrail.leave(false);
  closeMenu();
  settle();
  draw(id, stepped);
  return Promise.resolve();
}

/**
 * The places gone to are the window's history, as a link's are (a place in the rail is one): Back, however it is
 * asked (the browser's, the mouse's side button, a phone's edge, Alt+← or ⌘[), goes to the place before, and Forward
 * to the one after. So is each thing a place shows (a file, an issue, a thread, a conversation), and the address says
 * which, so a page read again or kept among one's own links opens where it was.
 */
window.addEventListener('popstate', (event) => {
  const state = event.state as {place?: unknown; at?: unknown; search?: unknown} | null;
  if (typeof state?.place !== 'string' || !opened) return;
  const id = restorePlace(state.place), search = searchTrail.step(state.search);
  if (search === null) searchTrail.leave(id === current);
  const at = Array.isArray(state.at) ? state.at.filter((x): x is string => typeof x === 'string') : null;
  if (id === current) {
    if (search !== null) searchTrail.enter(search); else if (at) { if (shows) shows(at); else late = at; }
  } else {
    wanted = at && {place: id, at};
    void select(id, true).then(() => {
      if (search !== null && current === id && history.state?.search === search) searchTrail.enter(search);
    });
  }
});

/** How far down each page was read, as it was left (pages that scroll the window: Home, Runtime, Remote, Inbox). */
const readTo = new Map<PurposeId, number>();
/** A step chosen from the frame leaves its keyboard there on return, not in a closed menu. */
const keyAt = new Set<PurposeId>();
/** What a page is read down: its sheet, where that is what moves, else the document. */
const readDown = (): Element | null => [...$('page').querySelectorAll('.home-page, .home-main, .place-room.file-sheet')].find((el) => getComputedStyle(el).overflowY === 'auto') ?? document.scrollingElement;
const placeKey = (page: HTMLElement) => [...page.querySelectorAll<HTMLButtonElement>('.place-tab[aria-current]')]
  .find(key => !key.closest('[hidden], [inert]'));

/**
 * Come back to, a page is where it was read to. Still coming in (its lists drawn once they are read), it is put there
 * once it is that long, unless the hand scrolls first; one that went to a place asked for keeps that place.
 */
function readAgain(id: PurposeId) {
  const at = readTo.get(id) ?? 0, doc = readDown();
  if (!at || !doc || doc.scrollTop) return;
  doc.scrollTop = at;
  if (doc.scrollTop >= at - 1) return;
  const grows = new ResizeObserver(() => { if (current !== id) stop(); else { doc.scrollTop = at; if (doc.scrollTop >= at - 1) stop(); } });
  const stop = () => { grows.disconnect(); clearTimeout(late); for (const e of ['wheel', 'touchmove', 'keydown', 'pointerdown']) removeEventListener(e, stop, true); };
  const late = window.setTimeout(stop, 1500);
  for (const e of ['wheel', 'touchmove', 'keydown', 'pointerdown']) addEventListener(e, stop, {capture: true, passive: true});
  grows.observe($('page'));
  for (const inner of doc.children) grows.observe(inner);
}

function draw(id: PurposeId, stepped = false) {
  const from = current, page = $('page');
  const fromKey = document.activeElement;
  const followed = from !== id && !!fromKey?.closest('.place-tabs') && page.contains(fromKey);
  if (opened && from !== id) {
    if (followed) keyAt.add(from); else keyAt.delete(from);
  }
  // The page left keeps where it was read to; the one come to starts at its top, never where the last was read to.
  if (opened && from !== id) {
    readTo.set(from, readDown()?.scrollTop ?? 0);
    if (document.scrollingElement) document.scrollingElement.scrollTop = 0;
  }
  // The first page the OS opens on: nothing drawn before it.
  const first = !opened;
  opened = true;
  // Who is in, as the first page is drawn for them (onConnection draws it again only for another).
  if (first) wasIn = whoIsIn();
  current = id;
  // A step in the window's history: the first place the OS opens on is the step it is at (read again after a reload,
  // it is that one still); every other place gone to, a step on from it (unless Back or Forward came to it).
  if (first) {
    const state = {...(history.state as {search?: unknown; at?: unknown} | null), place: id};
    delete state.search; // Searches are private to this live window.
    history.replaceState(state, '', wanted ? undefined : addressOf(id, Array.isArray(state.at) ? state.at : []));
  }
  else if (from !== id && !stepped) history.pushState({place: id}, '', addressOf(id));
  if (from !== id) { shows = null; late = null; }
  page.setAttribute('aria-label', placeName(id));
  named();
  void render();
  if (from !== id) {
    readAgain(id);
    if ((followed || stepped && keyAt.has(id)) && (document.activeElement === document.body || document.activeElement === fromKey))
      placeKey(page)?.focus({preventScroll: true});
  }
  save(PURPOSE_KEY, id);
}

/** The page's name where the host lists it (a tab, history, the window list): the place, then the OS. */
const named = () => {
  document.title = `${searchTrail.open ? t('Search') : placeName(current)} – why*`;
  // The app's window is named the same in the host's window list (a browser's tab already is); not renamed, it keeps the OS's name.
  void setWindowTitle(document.title).catch(() => {});
};

/** Asked to draw while its page is still being brought: drawn once it is here. */
let toDraw = false;
/** When the page asked for while its page was being brought is drawn and seen. */
let drawnLater: Promise<void> = Promise.resolve();
/** The page drawn last (its count), and whether a page has been seen yet: the first is held until it is whole. */
let drawnAs = 0, seen = false;

/** The current place's page drawn; seen (the promise) once it is whole, the first page only then (ui/whole.ts). */
function render(): Promise<void> {
  const bringing = brought(current);
  if (bringing) {
    if (!toDraw) drawnLater = bringing.then(() => { toDraw = false; return render(); });
    toDraw = true;
    return drawnLater;
  }
  const page = $('page');
  // Drawn again in place, it opens at the thing it holds.
  const held = history.state as {place?: unknown; at?: unknown} | null;
  if (!wanted && shows && held?.place === current && Array.isArray(held.at)) wanted = {place: current, at: held.at.filter((x): x is string => typeof x === 'string')};
  page.dataset.place = current;
  const drawn = pages[current];
  const [nodes, read] = drawing(() => drawn!(ctx));
  // Forge, once made, stays in the document, hidden while another page shows: a text box taken out
  // of the document loses its Undo, so what was written there can still be taken back on return.
  const kept = forgeOf?.keptForge() ?? null;
  for (const n of [...page.childNodes]) if (n !== kept) n.remove();
  if (kept && kept.parentNode !== page) page.prepend(kept);
  page.append(...nodes.filter((n) => n !== kept));
  if (kept) kept.hidden = current !== 'forge';
  // The first page the OS opens on is not seen until what it reads is in: the frame alone until then, then the page
  // whole at once, never a piece at a time (a name standing in for another, "Loading…", a box with nothing in it yet).
  const mine = ++drawnAs;
  if (seen) return Promise.resolve();
  page.classList.add('reading');
  return read.then(() => {
    if (mine !== drawnAs) return;
    seen = true;
    page.classList.remove('reading');
    // Reveal only the selected place's frame, not the generic rail while
    // startup is still restoring the desk.
    document.documentElement.classList.remove('opening');
  });
}

let askAgain: {stop(): void} | null = null;
onReach(() => {
  // Signed in, sync's own looking finds the Remote again; signed out, nothing asks, so this does: in view, less often
  // each time it is still away (remote.ts mayAsk), and slower while nobody is at it.
  askAgain?.stop();
  askAgain = remoteAway() && !connection() ? every(15_000, () => (mayAsk() ? about() : undefined), {paced: true}) : null;
});
// Signed in or out, here or from another device: the page is drawn again for who is here now (Remote's draws itself).
// Not before the first page is: back from a provider, the session is taken up before Remote is chosen, and Home
// would show a moment first. A passkey that confirms a deed signs the same account in again: nothing is drawn again
// for it, so the deed's ask (a repo's gear asking for the code) stays where it is.
onConnection(() => {
  void look();
  const now = whoIsIn(), same = now !== null && now === wasIn && !!connection()?.user;
  if (wasIn !== now) searchTrail.forget();
  wasIn = now;
  if (current !== 'remote' && opened && !same) void render();
});
// Changing the language redraws the page in place.
onLang(() => {
  named();
  // The language taken up as the OS starts comes before its first page, which is drawn in it once chosen.
  if (opened) void render();
});
// Home's state is read before the first page, and again when the window
// comes back, so what why changed meanwhile is what the page shows.
// Then what the Remote has is taken in; the page shows as it comes.
// A device's code (?device&user_code=…, from why or the app) opens only the page that approves it.
const asking = new URLSearchParams(location.search);
// A link for research (…/#enter=KEY): the key is taken out of the address before anything else runs,
// so it is not left in the history, a bookmark or a screenshot, and is sent once (remote.ts enterWith).
const entering = /(?:^#|&)enter=([^&]+)/.exec(location.hash)?.[1];
// An invitation to write in a board as a guest (…/#guest=BOARD.INVITE), handed on by one of its people:
// taken out of the address the same way, held for this tab until it is used, and its board shown.
const invitation = inviteIn(location.hash);
if (invitation) holdInvite(invitation.board, invitation.code);
if (entering || invitation) history.replaceState(history.state, '', location.pathname + location.search);
if (asking.has('device')) {
  void loadState().finally(async () => {
    await useLang(getState('lang'));
    const {devicePage} = await import('../pages/remote/device-page.ts');
    document.body.replaceChildren(devicePage(asking.get('user_code') ?? ''));
    document.documentElement.classList.remove('opening');
  });
} else {
  void loadState().finally(async () => {
    await useLang(getState('lang'));
    worn();
    if (entering) await enterWith(decodeURIComponent(entering));
    // Back from a provider: take up the session it made, then go on where the person began (the page they signed
    // in from is the one kept; Remote's page offers a passkey next, and a tier chosen signed out goes on to Checkout).
    if (asking.has('signed-in')) {
      if (await claim()) justSignedIn();
      const u = new URL(location.href);
      u.searchParams.delete('signed-in');
      history.replaceState(history.state, '', u);
    }
    // Back from a provider without a session (cancelled there, refused, or run out): the card they began on says why.
    if (asking.has('sign-in-failed')) {
      signInFailed(asking.get('error'));
      const u = new URL(location.href);
      for (const k of ['sign-in-failed', 'error', 'error_description']) u.searchParams.delete(k);
      history.replaceState(history.state, '', u);
      // Said on a sign-in card: Inbox's or Remote's, whichever it began on; Remote's if neither is kept.
      if (load(PURPOSE_KEY) !== 'inbox') save(PURPOSE_KEY, 'remote');
    }
    // Back from Stripe: Remote's Plan says how it went (paid, and to what; cancelled with nothing charged; what
    // changed in the portal). In a browser not signed in here (the app sent it to pay), a page that says so, and
    // to go back to the app.
    const how = asking.get('plan');
    if (how === 'paid' || how === 'cancelled' || how === 'managed') {
      const tier = asking.get('tier');
      const u = new URL(location.href);
      for (const k of ['plan', 'tier']) u.searchParams.delete(k);
      history.replaceState(history.state, '', u);
      if (!connection()) {
        const {checkoutBackPage} = await import('../pages/remote/stripe.ts');
        await new Promise<void>((goOn) => {
          document.body.replaceChildren(checkoutBackPage(how, isPaidTier(tier) ? tier : null, goOn));
          document.documentElement.classList.remove('opening');
        });
        location.reload();
        return;
      }
      cameBackFromStripe(how, tier);
      save(PURPOSE_KEY, 'remote');
      wanted = {place: 'remote', at: ['plan']};
    }
    // Opened by the app at what only the browser does (a passkey's deeds, a provider's): Remote's page, at the part
    // that does it; a repo's ask opens at its card once the repos are drawn (signed in first, if this browser is not).
    const asked = holdAsk(asking.get('account'), asking.get('repo'));
    if (asked) {
      const u = new URL(location.href);
      for (const k of ['account', 'repo']) u.searchParams.delete(k);
      history.replaceState(history.state, '', u);
      save(PURPOSE_KEY, 'remote');
      wanted = {place: 'remote', at: [asked === 'sign-in' ? 'sign-in' : 'repos']};
    }
    // Which domain is this Remote's, so a name on it is shown alone (`ren`), not as a domain's.
    void learnHome();
    // Resolve the destination before the first draw. An invite is an entry to Server,
    // not a trip through the previous desk while Server's code is still arriving.
    const at = fromAddress(location.hash);
    if (at?.at.length) wanted = at;
    const firstDesk = select(heldInvite() ? 'server' : at?.place ?? restorePlace(load(PURPOSE_KEY)));
    // Busy until what the Remote has is taken in and the page drawn from it (the first look). Signed out, that look
    // reads the repos' names alone, and what shows where a repo stands follows it (onSync): the page drawn as the OS
    // opened is the page, not drawn whole a second time.
    // Discard the derived cache used by older Why builds; userland owns the digest-keyed cache.
    void Promise.resolve().then(() => globalThis.caches?.delete('why-userland')).catch(() => {});
    // What the shell of a page reloaded mid-write left to write back, written before the repos are read (copy/journal.ts).
    // Sync and the first desk load in parallel, but sync cannot draw against the default
    // current page while the requested desk's module is still arriving.
    const firstLook = afterPromptRecovery(writeLeftBack, async () => {
      await begin(); await firstDesk;
      // A retry after the desk is usable still renders the newly synced inventory.
      if (connection() && current !== 'runtime') await render();
    });
    void Promise.all([firstDesk, firstLook]).finally(() => {
      $('page').removeAttribute('aria-busy');
      // The other places' pages, brought while the person reads the first: a place pressed later is drawn at once.
      // (And the key sounds, fetched and decoded before the first of them is asked for: keys.ts.)
      const rest = () => { prime(); for (const id of Object.keys(BRING) as PurposeId[]) void brought(id)?.catch(() => {}); };
      if ('requestIdleCallback' in window) requestIdleCallback(rest, {timeout: 3000}); else setTimeout(rest, 1000);
    });
    // What came in meanwhile, for the rail's marks: now, and every little while.
    lookForNews();
  });
}
window.addEventListener('focus', () => {
  // Not before the first page is drawn (the window comes back focused from a provider before it is chosen).
  void loadState().then(() => { void useLang(getState('lang')); if (!opened) return; if (current === 'home') void render(); });
});
// An invitation's link opened in a tab already showing the app (pasted into its address) changes only
// the fragment: it is taken the same way, and Server's page opens afresh at its board.
window.addEventListener('hashchange', () => {
  const came = inviteIn(location.hash);
  if (!came) {
    // An address of this app written or pasted over the one shown: gone to, as the step the browser has made of it.
    const to = fromAddress(location.hash);
    if (!to || !opened || (history.state as {place?: unknown} | null)?.place !== undefined) return;
    history.replaceState(to, '');
    searchTrail.leave(to.place === current);
    if (to.place === current) shows?.(to.at); else { wanted = to.at.length ? to : null; void select(to.place, true); }
    return;
  }
  holdInvite(came.board, came.code);
  history.replaceState(history.state, '', location.pathname + location.search);
  if (current === 'server') void render(); else void select('server');
});
