import {searchScreen, type SearchState} from '../pages/search/screen.ts';
import type {Found} from '../pages/search/sources.ts';
import type {Context} from '../pages/kit/context.ts';
import {onRenamed} from '../../repo/repos.ts';

/** A search is a step of the window's history, so Back from what it found is the search again, as it was. */
interface Visit extends SearchState { repo: string | null; place: string; carry(): void }
interface Trail {
  ctx: Context;
  page: HTMLElement;
  /** The files open in Forge, the one in front first. */
  files(repo: string): string[];
  /** A thing found is opened: from the place in hand, a step on from it. */
  open(found: Found): void;
  named(): void;
}

/** What had the keyboard, to have it back with the caret where it was. */
function keep(origin: Element | null, rejoin?: () => HTMLElement | null) {
  const from = origin instanceof HTMLElement && origin !== document.body ? origin : null;
  const written = from instanceof HTMLTextAreaElement || from instanceof HTMLInputElement ? {value: from.value, at: [from.selectionStart, from.selectionEnd, from.selectionDirection] as const} : null;
  return () => {
    const back = from?.isConnected && !from.closest('[hidden], [inert]') ? from : rejoin?.();
    back?.focus({preventScroll: true});
    if (written && written.at[0] !== null && (back instanceof HTMLTextAreaElement || back instanceof HTMLInputElement) && back.value === written.value) back.setSelectionRange(written.at[0], written.at[1], written.at[2] ?? undefined);
  };
}

export class SearchTrail {
  private next = 0;
  private readonly here = performance.timeOrigin.toString(36);
  private readonly visits = new Map<string, Visit>();
  private opened: {repo: string; path: string}[] = [];
  private live: {id: string; screen: ReturnType<typeof searchScreen>} | null = null;
  private leaving = false;
  private readonly way: Trail;

  constructor(way: Trail) {
    this.way = way;
    onRenamed((from, to) => {
      for (const v of this.visits.values()) if (v.repo === from) v.repo = to;
      for (const o of this.opened) if (o.repo === from) o.repo = to;
    });
  }
  get open() { return this.live !== null; }

  /** What is looked for is never in the address nor in what the browser keeps: only which search of this window it was. */
  start(repo: string | null, place: string, origin: Element | null, rejoin?: () => HTMLElement | null) {
    if (this.live) return;
    const id = `${this.here}:${++this.next}`;
    this.visits.set(id, {repo, place, query: '', only: null, lit: null, carry: keep(origin, rejoin)});
    if (this.visits.size > 24) this.visits.delete(this.visits.keys().next().value!);
    const at = (history.state as {at?: unknown} | null)?.at;
    history.pushState({place, search: id, ...(at ? {at} : {})}, '');
    this.enter(id);
  }
  step(value: unknown) { return typeof value === 'string' && this.visits.has(value) ? value : null; }

  enter(id: string) {
    const visit = this.visits.get(id);
    if (this.live?.id === id || !visit) return;
    this.leave(false);
    const screen = searchScreen(visit, {ctx: this.way.ctx, repo: visit.repo, place: visit.place, lately: () => this.lately(visit.repo),
      back: () => { if (!this.leaving) { this.leaving = true; history.back(); } },
      open: (found) => {
        const [kind, repo, path] = found.key.split('\0');
        if ((kind === 'forge' || kind === 'lately') && repo && path) this.opened = [{repo, path}, ...this.opened.filter((o) => o.repo !== repo || o.path !== path)].slice(0, 5);
        this.way.open(found);
      }});
    // The desk is cleared: what one was at stays as it was, out of sight, with its undo and its scroll.
    this.way.page.inert = true;
    document.documentElement.classList.add('searching');
    document.body.append(screen.element);
    this.live = {id, screen};
    this.way.named();
    screen.focus();
  }

  leave(restore: boolean) {
    this.leaving = false;
    if (!this.live) return;
    const {screen, id} = this.live;
    this.live = null;
    screen.close();
    document.documentElement.classList.remove('searching');
    this.way.page.inert = false;
    this.way.named();
    if (restore) this.visits.get(id)?.carry();
  }

  private lately(repo: string | null) {
    const left = this.way.ctx.leftOff, all = [...this.opened, ...(repo ? this.way.files(repo).map((path) => ({repo, path})) : []), ...(left ? [{repo: left.repo, path: left.path}] : [])];
    return [...new Map(all.map((o) => [`${o.repo}\0${o.path}`, o])).values()].slice(0, 5);
  }

  /** What was looked for is its person's own: another in, it is gone. */
  forget() { this.leave(false); this.visits.clear(); this.opened = []; }
}
