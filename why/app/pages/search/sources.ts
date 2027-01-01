import {getState} from '../../../home/state.ts';
import * as dotfiles from '../../../home/dotfiles.ts';
import * as todo from '../../../home/todo.ts';
import {inPieces} from '../../../api/repo-view.ts';
import {issueName, readIssues} from '../../../repo/issues.ts';
import {issueStore} from '../../../repo/issue-store.ts';
import {onChange, store, walkRepo, type Change} from '../../../repo/repos.ts';
import {fold, hit, holds, linesWith, marksIn, type Hit} from '../../../repo/search.ts';
import {named} from '../../../repo/text.ts';
import {connection, json} from '../../../shipto/connection.ts';
import {shown} from '../../../shipto/inbox.ts';
import {lastServers} from '../../../shipto/servers.ts';
import {t} from '../../../text/i18n.ts';
import type {PlacePage} from '../../host/places.ts';
import {whenShort} from '../../../text/format.ts';
import type {Context} from '../kit/context.ts';
import {caretAtEnd} from '../kit/written.ts';

/** Something found: where it is, what it is called, when or at which line, and its words. */
export interface Found {
  /** The same thing, found again. */
  key: string;
  place: PlacePage;
  name: string;
  nameMarks: [number, number][];
  /** The name is the one above's. */
  again?: boolean;
  at: string;
  words: string;
  marks: [number, number][];
  open(ctx: Context): void;
}

/** Something with a name and lines that is looked through here. */
interface Thing { key: string; place: PlacePage; name: string; /** What its lines are looked through without, when its name has it. */ text: string; low: string; lines: boolean; open(ctx: Context, hit: Hit | null): void }
const thing = (x: Omit<Thing, 'low'>): Thing => ({...x, low: fold(x.text)});

/** More files than this in a repo are not read for a search. */
const FILES = 2000;
/** Lines shown of one thing. */
const LINES = 20;

async function filesOf(repo: string, mine: boolean): Promise<Thing[]> {
  const files = (await walkRepo(repo, {shown: true})).filter((f) => f.entry.kind === 'file').slice(0, FILES);
  // Gone since it was listed: nothing of it to look through. Not text: its name alone.
  const read = await inPieces(files, (f) => f.entry.size, (f) => store.read(repo, f.path).then((c) => file(repo, f.path, c.text ?? '', mine), () => null));
  return read.filter((x) => x !== null);
}
const file = (repo: string, path: string, text: string, mine: boolean): Thing => thing({key: `forge\0${repo}\0${path}`, place: 'forge', name: mine ? path : `${repo}/${path}`, text, lines: true,
  open: (ctx, h) => ctx.openRepo(repo, path, h ? {match: h.text.slice(...(h.marks[0] ?? [0, 0]))} : 'resume', h?.line)});
const issuesOf = async (repo: string, mine: boolean): Promise<Thing[]> => (await readIssues(issueStore, repo)).map((i) => thing({key: `git\0${repo}\0${i.file}`, place: 'git',
  name: `${mine ? '' : `${repo} `}${issueName(i)}`, text: [named(i.kind, i.title), i.detail].filter(Boolean).join('\n'), lines: false, open: (ctx) => void ctx.go('git', [repo, i.file])}));

function tasks(): Thing[] {
  return todo.parse(getState('todo')).filter(todo.filled).map((x) => thing({key: `home\0${x.id}`, place: 'home', name: x.done ? t('Done') : t('Today'), lines: false,
    text: [named(x.kind, x.title), x.detail].filter(Boolean).join('\n'), open: (ctx) => void ctx.go('home').then(() => {
      const title = document.querySelector<HTMLElement>(`.home-sheet [data-task="${CSS.escape(x.id)}"] .task-title`);
      if (title) { title.scrollIntoView({block: 'nearest'}); caretAtEnd(title); }
    })}));
}
function device(): Thing[] {
  const part = (key: string, name: string): Thing => thing({key: `runtime\0${key}`, place: 'runtime', name, text: '', lines: false, open: (ctx) => void ctx.go('runtime', [key])});
  return [part('storage', t('Storage')), part('environments', t('Environments')), part('dotfiles', t('Dotfiles')), part('agent', t('Agent')),
    ...Object.entries(dotfiles.read()).map(([name, text]) => thing({key: `runtime\0${name}`, place: 'runtime', name, text, lines: true, open: (ctx) => void ctx.go('runtime', ['dotfiles'])}))];
}
const rooms = (): Thing[] => (lastServers() ?? []).flatMap((s) => [
  thing({key: `server\0${s.id}`, place: 'server', name: s.name, text: '', lines: false, open: (ctx) => void ctx.go('server', [s.id])}),
  ...s.boards.filter((b) => !b.gone).map((b) => thing({key: `server\0${b.id}`, place: 'server', name: b.name, text: '', lines: false, open: (ctx) => void ctx.go('server', [s.id, b.id])}))]);

/** What is here to look through: the repo in hand's first, then every other's. Read once, and kept as it changes. */
export class Here {
  things: Thing[] = [];
  /** Everything has been read. */
  whole = false;
  private readonly told: () => void;
  private readonly stop: () => void;
  private gone = false;
  private readonly repo: string | null;
  constructor(repo: string | null, told: () => void) {
    this.repo = repo;
    this.told = told;
    this.things = [...tasks(), ...device(), ...rooms()];
    this.stop = onChange((c) => this.changed(c));
    void this.read();
  }
  private async read() {
    const names = await store.names().catch(() => [] as string[]);
    for (const name of this.repo && names.includes(this.repo) ? [this.repo, ...names.filter((x) => x !== this.repo)] : names) {
      const mine = name === this.repo, got = await Promise.all([filesOf(name, mine).catch(() => []), issuesOf(name, mine).catch(() => [])]);
      if (this.gone) return;
      this.things = [...this.things, ...got.flat()];
      this.told();
    }
    this.whole = true;
    this.told();
  }
  private changed(c: Change) {
    if (c.what !== 'file' || c.path.startsWith('issue/')) return;
    const mine = c.repo === this.repo, next = file(c.repo, c.path, c.text, mine), at = this.things.findIndex((x) => x.key === next.key);
    this.things = at < 0 ? [...this.things, next] : this.things.with(at, next);
    this.told();
  }
  close() { this.gone = true; this.stop(); }

  /** What has every one of `words`, in the order things are kept; those named so before those that only say so. */
  find(words: readonly string[]): Found[] {
    const named: Found[] = [], said: Found[] = [];
    for (const x of this.things) {
      const nameMarks = marksIn(x.name, words), byName = holds(fold(x.name), words);
      if (!x.lines) {
        if (!holds(`${fold(x.name)}\n${x.low}`, words)) continue;
        // A task and an issue are said by their first line, or by the one that has the words.
        const lines = x.text.split('\n'), at = Math.max(0, lines.findIndex((l) => marksIn(l, words).length)), h = hit(at + 1, lines[at] ?? '', words);
        (byName ? named : said).push({key: x.key, place: x.place, name: x.name, nameMarks, at: '', words: h.text, marks: h.marks, open: (ctx) => x.open(ctx, null)});
        continue;
      }
      const hits = linesWith(x.text, words, LINES, x.name, x.low), into = byName ? named : said;
      if (byName) into.push({key: `${x.key}\0`, place: x.place, name: x.name, nameMarks, at: '', words: '', marks: [], open: (ctx) => x.open(ctx, null)});
      // A name that has every word has them: its lines are only those that say them too.
      for (const h of byName ? hits.filter((h) => words.every((w) => fold(h.text).includes(w))) : hits)
        into.push({key: `${x.key}\0${h.line}`, place: x.place, name: x.name, nameMarks, again: into.at(-1)?.name === x.name && into.at(-1)?.place === x.place,
          at: String(h.line), words: h.text, marks: h.marks, open: (ctx) => x.open(ctx, h)});
    }
    return [...named, ...said];
  }
  /** Every text there is, for the words in them. */
  *texts(): Iterable<string> { for (const x of this.things) { yield x.name; yield x.text; } }
}

interface Said {
  posts: {id: string; board: string; name: string; server: string; room: string; by: string; body: string; at: number}[];
  messages: {id: string; address: string; mine: boolean; body: string; time: number}[];
}
/** What was said, which the Remote keeps: the posts of one's servers and one's messages. Signed out, none. */
export async function saidWith(words: readonly string[], signal: AbortSignal): Promise<Found[]> {
  if (!connection() || words.join('').length < 2) return [];
  const {posts, messages} = await json<Said>(`/v1/search?q=${encodeURIComponent(words.join(' '))}`, {signal});
  const line = (body: string) => { const lines = body.split('\n'); return hit(0, lines.find((l) => holds(fold(l), words)) ?? lines.find((l) => marksIn(l, words).length) ?? lines[0]!, words); };
  return [
    ...posts.map((p): Found => { const h = line(p.body); return {key: `server\0${p.id}`, place: 'server', name: p.name, nameMarks: marksIn(p.name, words), at: whenShort(p.at), words: h.text, marks: h.marks,
      open: (ctx) => void ctx.go('server', [p.server, p.board])}; }),
    ...messages.map((m): Found => { const h = line(m.body), name = shown(m.address).split('@')[0]!; return {key: `inbox\0${m.id}`, place: 'inbox', name, nameMarks: marksIn(name, words), at: whenShort(m.time),
      words: h.text, marks: h.marks, open: (ctx) => void ctx.go('inbox', [m.address])}; }),
  ].map((x, i, all) => ({...x, again: all[i - 1]?.place === x.place && all[i - 1]?.name === x.name}));
}
