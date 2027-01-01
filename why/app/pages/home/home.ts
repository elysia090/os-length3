import {openNext} from '../kit/next.ts';
import {agentCards} from '../kit/agent-cards.ts';
import {h} from '../../ui/dom.ts';
import {t} from '../../../text/i18n.ts';
import {connection, onConnection} from '../../../shipto/connection.ts';
import {onState, settingName, unreadable} from '../../../home/state.ts';
import * as servers from '../../../shipto/servers.ts';
import * as inbox from '../../../shipto/inbox.ts';
import {news, onNews} from '../../../shipto/news.ts';
import {onRenamed, store} from '../../../repo/repos.ts';
import {allSessions, watchPromptOwners} from '../prompt/sessions.ts';
import {person} from './person.ts';
import {repoNames} from './repos.ts';
import {RecentSnapshot, recentScope} from './recent.ts';
import {boardPostTime, recentList, type RecentLine} from './recent-list.ts';
import {today} from './today.ts';
import {remember} from '../server/parts.ts';
import type {Context} from '../kit/context.ts';
import {waiting, wordLine} from '../kit/waiting.ts';
import {whole} from '../../ui/whole.ts';
import {deskSearch, placeTabs} from '../kit/places.ts';
import {writesInto} from '../kit/typing.ts';

/**
 * Home: across its top, on black, whose it is and the day; under it the repos by name, what there is to do on squared
 * paper, and pinned beside it a slip of what waits or was last in hand.
 */
export function home(ctx: Context): Node[] {
  const repos = repoNames(ctx), todos = today(ctx);
  // (Home is not seen before its repos are read: ui/whole.ts.)
  const listed = whole(repos.read());
  // A setting that could not be read is said here; it is not written over meanwhile.
  const unread = [...unreadable()].map(([k, why]) => h('p', {class: 'failed', role: 'alert'}, t('Could not read {what} ({why})', {what: settingName(k), why})));
  const main = h('div', {class: 'home-main place-frame'},
    h('header', {class: 'home-band'}, person(ctx), h('h2', {id: 'today-title', class: 'band-title'}, t('Today'))),
    h('nav', {class: 'place-index', 'aria-label': t('Repos')}, repos.element, ...unread),
    h('div', {class: 'home-sheet'}, todos.element),
    h('div', {class: 'home-beside'}, lately(ctx), agentCards((repo, issue) => {
      void import('../git/git.ts').then((g) => { g.showIssue(repo, issue.replace(/^issue\//, '')); void ctx.go('git'); });
    })));
  writesInto(main, () => todos.next);
  const layout = h('div', {class: 'home-layout'}, main);
  let repo = ctx.repo;
  void listed.then((all) => { if (all && !all.some((r) => r.name === repo)) repo = all[0]?.name ?? null; });
  placeTabs(layout, 'home', (id) => void ctx.go(id), {find: deskSearch(ctx, () => repo)});
  return [layout];
}

/**
 * What waits or was last in hand, each leading there: what a Prompt finished, the file last read in Forge, the
 * conversations with something not read, the threads with posts not seen, and those written in as a guest.
 */
type Recent =
  | {kind: 'file'; left: NonNullable<Context['leftOff']>; quote?: string}
  | {kind: 'letter'; thread: inbox.Thread}
  | {kind: 'board'; board: string; name: string; room: string; server?: string; time?: number};

// Keep data, not the previous desk's buttons, and invalidate it even while Home is not on screen.
const recent = new RecentSnapshot<Recent[]>();
let rejoinRecent: ((scope: string | null) => void) | undefined;
function recentIdentityChanged() {
  const scope = recentScope(connection());
  recent.read(scope);
  rejoinRecent?.(scope);
}
onConnection(recentIdentityChanged);
onState((key) => { if (key === 'remote') recentIdentityChanged(); });

/** What this window's Prompts ran last, each repo's own. */
function ran(ctx: Context): RecentLine[] {
  return allSessions().flatMap(([repo, prompt]) => {
    const run = prompt.runs.findLast((r) => r.ms !== null && r.line.trim());
    if (!run) return [];
    const bad = !!run.status;
    return [{key: JSON.stringify(['run', repo]), name: run.line.trim(), at: run.started + (run.ms ?? 0),
      words: [bad ? h('span', {class: 'recent-bad'}, t('Failed')) : t('Finished'), ` ${t('in {repo}', {repo})}`],
      go: () => { void import('../forge/forge.ts').then((f) => { f.promptNext(); ctx.openRepo(repo); }); }}];
  });
}

function recentRow(row: Recent, ctx: Context): RecentLine {
  switch (row.kind) {
    case 'file': {
      const {left, quote} = row;
      return {key: JSON.stringify(['file', left.repo, left.path]), name: left.path.split('/').at(-1) ?? left.path, at: left.time, words: [quote || left.repo],
        go: () => ctx.openRepo(left.repo, left.path, left.at === null ? 'end' : {at: left.at})};
    }
    case 'letter': {
      const {thread} = row, name = thread.name || inbox.shown(thread.address);
      return {key: JSON.stringify(['letter', thread.address]), name, at: thread.last.time, words: wordLine(thread),
        go: () => { openNext(thread.address); void ctx.go('inbox'); }};
    }
    case 'board':
      return {key: JSON.stringify(['board', row.server, row.board]), name: row.room, at: row.time,
        words: [row.server ? t('New in {thread}', {thread: row.name}) : row.name],
        go: () => { remember({server: row.server, board: row.board}); void ctx.go('server'); }};
  }
}

function lately(ctx: Context): HTMLElement {
  const view = recentList();
  const box = h('section', {class: 'lately slip', 'aria-labelledby': 'lately-title', hidden: ''}, pin(),
    h('h2', {id: 'lately-title'}, t('Recent')), view.element);
  let last: Recent[] | undefined;
  const show = (rows: Recent[] | undefined, reset = false) => {
    last = rows;
    const lines = [...ran(ctx), ...(rows ?? []).map((row) => recentRow(row, ctx))];
    box.hidden = !lines.length;
    view.show(lines, reset);
  };
  let shown = recentScope(connection());
  show(recent.read(shown));
  const take = (scope: string | null) => {
    if (scope === shown) return false;
    shown = scope;
    show(recent.read(scope), true);
    return true;
  };
  const paint = async () => {
    const now = () => { const scope = recentScope(connection()); take(scope); return scope; };
    const scope = now(), mine = recent.begin(scope);
    const rows: Recent[] = [];
    const left = ctx.leftOff;
    if (left && (await store.names().catch((): string[] => [])).includes(left.repo)) {
      // The line it was left at, as it is now: what was being written, to be taken up again; or the nearest above it
      // with a word in it (a closing brace alone says nothing of where one was).
      const text = left.at === null ? null : (await store.read(left.repo, left.path).catch(() => null))?.text ?? null;
      const end = text === null || left.at === null ? -1 : text.indexOf('\n', left.at);
      const quote = text === null ? '' : text.slice(0, end < 0 ? text.length : end).split('\n').reverse().find((l) => /[\p{L}\p{N}]/u.test(l))?.trim() ?? '';
      // A line that only says the names (a README's title is often its repo's) says nothing of where one was.
      const names = [left.repo, left.path.split('/').pop() ?? ''].map((n) => n.toLowerCase());
      const telling = !!quote && !names.includes(quote.replace(/^[\s#/*>;-]+|[\s*/;]+$/g, '').toLowerCase());
      rows.push({kind: 'file', left, quote: telling ? quote : undefined});
    }
    if (!recent.current(now(), mine)) return;
    // Reply and board reads share one generation and never wait on one another.
    const [all, threads] = scope !== null
      ? await Promise.all([servers.servers().catch(() => []), inbox.threads().catch(() => [])])
      : [[], []];
    // Even a synchronous signed-out read belongs to a mounted desk, not one removed during the read.
    await Promise.resolve();
    if (!box.isConnected || !recent.current(now(), mine)) return;
    for (const thread of waiting(threads, threads.length)) {
      // Only the first line is drawn. The rest of the message does not belong in this cache.
      rows.push({kind: 'letter', thread: {...thread, last: {...thread.last, body: thread.last.body.split('\n', 1)[0]}}});
    }
    if (scope !== null) for (const b of news().boards) {
      const s = all.find((x) => x.id === b.server);
      const board = s?.boards.find((x) => x.id === b.id);
      if (s && board) rows.push({kind: 'board', server: s.id, board: board.id, name: board.name, room: s.name, time: boardPostTime(b.post)});
    }
    // A board this device writes in as a guest is available whether or not the device is signed in.
    const ours = new Set(all.flatMap((s) => s.boards.map((x) => x.id)));
    for (const {id, here} of servers.guestBoards().filter((g) => !ours.has(g.id))) {
      rows.push({kind: 'board', board: id, name: here.name, room: here.server});
    }
    if (recent.keep(now(), mine, rows)) show(rows);
  };
  rejoinRecent = (scope) => {
    if (!box.isConnected) { rejoinRecent = undefined; return; }
    if (take(scope)) queueMicrotask(() => { if (box.isConnected) void paint(); });
  };
  // (Home is not seen before what waits is read: ui/whole.ts.)
  void whole(paint());
  const off = onNews(() => { if (!box.isConnected) { off(); return; } void paint(); });
  // A run finished in a Prompt meanwhile.
  const runs = () => { if (box.isConnected) show(last); else for (const stop of stops) stop(); };
  const stops = [watchPromptOwners(runs), ...allSessions().map(([, p]) => p.watch(runs))];
  // A repo renamed: where one left off says it under its new name.
  const offRenamed = onRenamed(() => { if (!box.isConnected) { offRenamed(); return; } void paint(); });
  return box;
}

const PIN = [
  'M23.651 23.297L12.702 12.348l9.386-7.821l9.385 9.385z',
  'M34.6 13.912c-1.727 1.729-4.528 1.729-6.255 0l-6.257-6.256c-1.729-1.727-1.729-4.53 0-6.258c1.726-1.727 4.528-1.727 6.257 0L34.6 7.656c1.728 1.727 1.728 4.529 0 6.256z',
  'M14 17.823S-.593 35.029.188 35.813C.97 36.596 18.177 22 18.177 22L14 17.823z',
  'M25.215 27.991c-1.726 1.729-4.528 1.729-6.258 0L8.009 17.041c-1.727-1.728-1.727-4.528 0-6.256c1.728-1.729 4.53-1.729 6.258 0l10.948 10.949c1.728 1.729 1.728 4.529 0 6.257z',
];
/** A black pin, stuck in aslant (Twemoji's pushpin, CC BY 4.0). */
function pin(): SVGSVGElement {
  const ns = 'http://www.w3.org/2000/svg', svg = document.createElementNS(ns, 'svg');
  svg.setAttribute('viewBox', '0 0 36 36');
  svg.setAttribute('aria-hidden', 'true');
  svg.classList.add('pin');
  for (const d of PIN) { const path = document.createElementNS(ns, 'path'); path.setAttribute('d', d); svg.append(path); }
  return svg;
}
