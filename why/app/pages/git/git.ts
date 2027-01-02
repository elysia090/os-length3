import {h, arrowKeys} from '../../ui/dom.ts';
import {mark} from '../../ui/icons.ts';
import {t} from '../../../text/i18n.ts';
import {errorText} from '../../../api/errors.ts';
import * as history from '../../../repo/history.ts';
import {isOpen} from '../../../repo/git-state.ts';
import {closeMark, numberOf, setClosed, type Issue} from '../../../repo/issues.ts';
import {issueStore} from '../../../repo/issue-store.ts';
import {onChange, onRenamed, rekey, store} from '../../../repo/repos.ts';
import {connection, myName} from '../../../shipto/connection.ts';
import {named} from '../../../repo/text.ts';
import type {Context} from '../kit/context.ts';
import {newLine} from '../kit/index-line.ts';
import {moreKey, type MenuLine} from '../kit/menu.ts';
import {deskSearch, placeTabs} from '../kit/places.ts';
import {chooseRepo} from '../kit/repo-choice.ts';
import {signInBox} from '../kit/sign-in.ts';
import {toUndo, undone} from '../kit/undone.ts';
import {makeRepo} from '../kit/make-repo.ts';
import {issueSheet, mainSheet, newSheet, type Sheet} from './paper.ts';
import {known, progress, read, type Progress, type Read} from './read.ts';
import {readLatest} from './review.ts';

// Git: the steps of the issue in hand and the repo's other issues at the file's left, and the issue itself in the file. Under `main` is what is not an issue's: what one changed there, and what has been merged.

const MAIN = 'main', NEW = 'new';
/** The issue last in hand in each repo. */
const last = new Map<string, string>();
onRenamed((from, to) => rekey(last, from, to));

export function git(ctx: Context): Node[] { return [new Git(ctx).element]; }

class Git {
  readonly element: HTMLElement;
  private readonly ctx: Context;
  private readonly name = h('button', {type: 'button', class: 'index-name', 'aria-haspopup': 'menu', 'aria-expanded': 'false'}) as HTMLButtonElement;
  private readonly list = h('div', {class: 'git-list'});
  private readonly said = h('p', {class: 'index-said failed', role: 'alert'});
  private readonly room = h('div', {class: 'place-room git-room'});
  private readonly make = h('button', {type: 'button', class: 'index-row index-next'}, h('span', {class: 'index-word'}, t('New issue…'))) as HTMLButtonElement;
  private repo: string | null = null;
  private held = MAIN;
  private now: Read | null = null;
  private sheet: Sheet | null = null;
  /** What the paper was drawn from: as long as it is that, it is left as it is. */
  private drawn = '';
  private busy = false;
  private turn = 0;
  private later = 0;
  /** One closed here, its line saying so until something else is done. */
  private gone = new Map<string, HTMLElement>();
  /** Those being closed just now: still open as last read. */
  private readonly closing = new Set<string>();

  constructor(ctx: Context) {
    this.ctx = ctx;
    const index = h('nav', {class: 'place-index git-index', 'aria-label': t('Issues')}, this.name, this.list, this.said, this.make);
    this.element = h('div', {class: 'git-place'}, h('h1', {class: 'sr-only'}, 'Git'), h('div', {class: 'place-frame'}, index, this.room));
    arrowKeys(index, '.index-name, .index-row, .git-now');
    this.name.addEventListener('click', () => void chooseRepo(this.name, this.repo, (repo) => this.open(repo), (why) => this.say(why)));
    this.make.addEventListener('click', () => this.hold(NEW));
    placeTabs(this.element, 'git', (id) => void ctx.go(id), {find: deskSearch(ctx, () => this.repo)});
    const change = onChange((c) => { if (this.over(change)) return; if (c.repo === this.repo) this.soon(); });
    const seen = () => { if (!this.over(() => removeEventListener('focus', seen))) void this.read(); };
    addEventListener('focus', seen);
    const [repo, issue] = ctx.wanted() ?? [];
    void this.begin(repo ?? ctx.repo, issue);
  }

  /** Put away, it hears no more. */
  private made = Date.now();
  private over(stop: () => void): boolean {
    if (this.element.isConnected || Date.now() - this.made < 2000) return false;
    stop();
    return true;
  }

  private async begin(repo: string | null, issue?: string) {
    if (repo && known(repo)) { this.open(repo, issue); return; }
    let names: string[] = [];
    try { names = await store.names(); } catch (e) { this.say(errorText(e)); }
    const first = repo && names.includes(repo) ? repo : names[0];
    if (first) { this.open(first, issue); return; }
    // No repo yet: the first is made here.
    this.name.hidden = this.make.hidden = true;
    const make = newLine(t('New repo…'), t('Name of the new repo'), async (name) => { await makeRepo(name); this.name.hidden = this.make.hidden = false; make.remove(); this.open(name); });
    this.list.replaceChildren(make);
  }

  private open(repo: string, issue?: string) {
    this.repo = repo;
    this.ctx.remember(repo);
    this.name.replaceChildren(h('span', {class: 'index-word'}, repo), mark('down'));
    this.now = known(repo);
    this.gone.clear();
    this.say('');
    const asked = issue === undefined ? last.get(repo) : issue;
    this.drawn = '';
    if (this.now) this.hold(this.fileOf(asked) ?? this.first());
    else { this.held = asked ?? MAIN; this.list.replaceChildren(); this.room.replaceChildren(); }
    void this.read(this.now ? undefined : asked);
  }

  /** The issue something calls `asked`: its file, its path or its number alone. */
  private fileOf(asked?: string): string | null {
    if (!asked) return null;
    if (asked === MAIN || asked === NEW) return asked;
    const file = asked.replace(/^issue\//, ''), n = /^\d+$/.test(asked) ? Number(asked) : numberOf(file);
    return this.now?.issues.find((i) => i.file === file || n !== null && i.n === n)?.file ?? null;
  }
  /** Where one starts: the issue being worked on, else the first still open, else main. */
  private first(): string {
    const s = this.now?.state ?? undefined, at = s?.work?.issue;
    return (at && this.fileOf(at)) ?? this.openOnes()[0]?.file ?? MAIN;
  }
  private openOnes(): Issue[] {
    const s = this.now?.state ?? undefined;
    return (this.now?.issues ?? []).filter((i) => isOpen(s, i) || i.file === this.held || this.gone.has(i.file)).sort((a, b) => (a.n ?? Infinity) - (b.n ?? Infinity) || (a.file < b.file ? -1 : 1));
  }

  private soon() { clearTimeout(this.later); this.later = window.setTimeout(() => void this.read(), 150); }
  /** Read again. Overtaken by a later reading, it is done when that one is. */
  private async read(asked?: string) {
    let going = this.going = this.readOnce(asked);
    for (await going; going !== this.going; await going) going = this.going;
  }
  private going: Promise<void> = Promise.resolve();
  private async readOnce(asked?: string) {
    const repo = this.repo, turn = ++this.turn;
    if (!repo) return;
    let now: Read;
    try { now = await read(repo); } catch (e) { if (turn === this.turn) this.say(errorText(e), () => void this.read(asked)); return; }
    if (turn !== this.turn || repo !== this.repo) return;
    const first = !this.now;
    this.now = now;
    if (first) this.say('');
    for (const i of now.issues) if (i.closed === null && !this.closing.has(i.file)) this.gone.delete(i.file);
    // A new one begun while the list was being read: that stays in hand.
    if (first && this.held !== NEW) this.hold(this.fileOf(asked) ?? this.first());
    else {
      if (this.held !== MAIN && this.held !== NEW && !this.fileOf(this.held)) this.held = this.first();
      this.draw();
    }
  }

  private say(why: string, again?: () => void) {
    this.said.replaceChildren(why);
    if (!again) return;
    const key = h('button', {type: 'button', class: 'leads'}, t('Try again'));
    key.addEventListener('click', again);
    this.said.append(' ', key);
  }

  /** `file` in hand: its line stamped, its steps under it, and it on the paper. */
  private hold(file: string) {
    if (!this.repo) return;
    if (this.held !== file) { this.say(''); this.drawn = ''; }
    const before = this.held;
    this.held = file;
    if (file !== NEW) {
      last.set(this.repo, file);
      const repo = this.repo, n = numberOf(file);
      this.ctx.holds([repo, file === MAIN || n === null ? file : String(n)], ([to, issue]) => { if (to && to !== this.repo) this.open(to, issue); else this.hold(this.fileOf(issue) ?? MAIN); });
    }
    this.draw(before);
  }

  // ---- the index ----

  private draw(before = MAIN) {
    const {issues, state} = this.now ?? {issues: [], state: null};
    const at = (document.activeElement as HTMLElement | null)?.closest<HTMLElement>('.git-list [data-at]')?.dataset.at;
    const row = (file: string, n: string, title: string, lines?: () => MenuLine[]) => {
      const key = h('button', {type: 'button', class: 'index-row', 'data-at': file, 'aria-current': String(this.held === file)},
        h('span', {class: 'index-word'}, ...(n ? [h('span', {class: 'git-n'}, n)] : []), h('span', {class: 'index-cut'}, title)));
      key.addEventListener('click', () => this.hold(file));
      const line = h('div', {class: 'index-line'}, key);
      if (lines) line.append(moreKey(line, title, lines, key));
      return line;
    };
    const main = row(MAIN, '', MAIN);
    if (state && !state.error && state.work?.line === 'main' && state.uncommitted) main.querySelector('.index-row')!.setAttribute('aria-description', t('Not committed'));
    // One in hand is its steps: its name is the file's own, and its line is there only where the index covers the file (narrow.css).
    const held: Node[] = [], rows: Node[] = this.held === MAIN || this.held === NEW ? [main] : [];
    for (const i of this.openOnes()) {
      const gone = this.gone.get(i.file);
      if (gone) { rows.push(h('div', {class: 'index-line gone'}, gone)); continue; }
      const line = row(i.file, i.n === null ? '' : String(i.n), named(i.kind, i.title), () => this.lines(i));
      if (i.file !== this.held) { rows.push(line); continue; }
      line.classList.add('held');
      held.push(line, ...(state && !state.error && i.closed === null ? [this.steps(i, progress(i, state))] : []));
    }
    this.list.replaceChildren(...held, ...rows);
    this.make.setAttribute('aria-current', String(this.held === NEW));
    if (at) {
      const to = this.list.querySelector<HTMLElement>(`[data-at="${CSS.escape(at)}"]`);
      (to?.getClientRects().length ? to : this.list.querySelector<HTMLElement>('.git-now') ?? this.make).focus({preventScroll: true});
    }
    this.paint(issues, before);
  }

  /** The steps of an issue's work, each in its own place: done, the one to do next, and those still ahead. */
  private steps(issue: Issue, p: Progress): HTMLElement {
    const merged = p.change?.state === 'merged', handed = p.change?.state === 'open' || merged, {next} = p;
    const done = {start: !!p.line || handed, commit: (!!p.line && p.line.head !== p.line.base || handed) && !p.dirty, submit: handed && !p.unsent && !p.dirty, merge: merged};
    // What waits for something else first (a change to commit, an approval) is where it stands all the same.
    const ahead = next === 'write' ? 'commit' : next === 'approve' ? 'merge' : null;
    const step = (id: 'start' | 'commit' | 'submit' | 'merge', word: string, deed: () => Promise<unknown>) => {
      const mine = next === id || id === 'start' && next === 'resume';
      if (!mine) return h('li', {class: `git-step${done[id] ? ' done' : id === ahead ? ' ahead' : ''}`, 'data-step': id}, done[id] ? mark('check') : null, h('span', {class: 'index-word'}, word, done[id] ? h('span', {class: 'sr-only'}, ` ${t('(done)')}`) : null));
      const key = h('button', {type: 'button', class: 'git-now', 'data-at': `step ${id}`}, next === 'resume' ? t('Resume') : word) as HTMLButtonElement;
      key.disabled = this.busy;
      key.addEventListener('click', () => void this.does(deed, key));
      return h('li', {class: 'git-step', 'data-step': id}, key);
    };
    const {repo} = issue, line = p.line;
    return h('ol', {class: 'git-steps', 'aria-label': t('The work on it')},
      step('start', t('Start'), () => (line ? history.switchWork(repo, line.line) : history.startWork(repo, issue.file))),
      step('commit', t('Commit'), () => history.cut(repo, null, '', '', line!.line)),
      step('submit', t('Submit'), () => history.submitAt(repo, line!.line, p.unsent!)),
      step('merge', t('Merge'), async () => {
        if (!readLatest(repo, p.change!)) throw new Error(t('Version {n} came since you read it. Read that first.', {n: p.change!.version}));
        await history.mergeAt(repo, p.change!);
      }));
  }

  /** A step done; what comes after it takes the keyboard. */
  private async does(deed: () => Promise<unknown>, key: HTMLButtonElement) {
    if (this.busy) return;
    this.busy = key.disabled = true;
    this.say('');
    const slow = window.setTimeout(() => key.setAttribute('aria-busy', 'true'), 300);
    try { await deed(); this.drawn = ''; } catch (e) { this.say(errorText(e)); }
    clearTimeout(slow);
    this.busy = false;
    await this.read();
    if (document.activeElement === document.body) (this.list.querySelector<HTMLElement>('.git-now') ?? this.list.querySelector<HTMLElement>('[aria-current="true"]'))?.focus({preventScroll: true});
  }

  private lines(i: Issue): MenuLine[] {
    const s = this.now?.state ?? null, p = progress(i, s), repo = i.repo;
    if (i.closed !== null) return [{word: t('Reopen'), deed: 'reopen', go: () => this.does(() => setClosed(issueStore, i, null), this.make)}];
    if (p.change?.state === 'merged') return [{word: t('Open Forge'), go: () => this.ctx.openRepo(repo)}];
    return [
      ...(p.here ? [{word: t('Open Forge'), deed: 'forge', go: () => this.ctx.openRepo(repo)}] : p.line && p.next !== 'resume' ? [{word: t('Resume'), deed: 'resume', go: () => this.does(() => history.switchWork(repo, p.line!.line), this.make)}] : []),
      {word: t('Rename'), deed: 'rename', go: () => { this.hold(i.file); this.sheet?.rename?.(); }},
      {word: t('Close'), deed: 'close', apart: true, go: () => void this.close(i)},
    ];
  }

  /** Closed without being done: at once, with the way back where it stood. */
  private async close(i: Issue) {
    const going = myName().catch(() => '').then((name) => setClosed(issueStore, i, closeMark(name)));
    const element = undone(async () => { await going; await setClosed(issueStore, {...i, closed: 'x'}, null); this.gone.delete(i.file); await this.read(); this.hold(i.file); },
      () => { this.gone.delete(i.file); this.draw(); }, t('Closed'));
    this.gone.set(i.file, element);
    this.closing.add(i.file);
    if (this.held === i.file) this.hold(this.openOnes().find((x) => !this.gone.has(x.file))?.file ?? MAIN); else this.draw();
    toUndo(element);
    try { await going; } catch (e) { this.gone.delete(i.file); this.draw(); this.say(errorText(e)); }
    this.closing.delete(i.file);
  }

  // ---- the paper ----

  private paint(issues: readonly Issue[], before: string) {
    const repo = this.repo!, s = this.now?.state ?? null, issue = issues.find((i) => i.file === this.held), signed = connection() !== null;
    const c = issue && s ? progress(issue, s).change : null, p = issue ? progress(issue, s) : null;
    const from = JSON.stringify([repo, this.held, signed, s?.error, ...(this.held === MAIN ? [s?.work?.line, s?.uncommitted, s?.changes.map((x) => [x.id, x.state]), issues.map((i) => i.closed)]
      : [issue?.kind, issue?.title, issue?.closed, p?.next, p?.here, p?.dirty, p?.unsent, c && [c.version, c.head, c.state, c.reviews.length]])]);
    if (from === this.drawn) { this.sheet?.fresh?.(); return; }
    // What is being written is not taken from under the hand: it is drawn once the hand is off it.
    if (this.drawn && this.sheet?.writing()) { this.room.addEventListener('focusout', () => this.soon(), {once: true}); return; }
    this.drawn = from;
    const ways = {ctx: this.ctx, repo, again: () => void this.read(), show: (file: string) => void this.read().then(() => this.hold(this.fileOf(file) ?? MAIN)),
      main: () => { this.hold(MAIN); this.list.querySelector<HTMLElement>('.index-row')?.focus({preventScroll: true}); }};
    const sheet = this.sheet = this.held === NEW ? newSheet(ways, () => { this.hold(before === NEW ? MAIN : before); this.make.focus({preventScroll: true}); }, () => Math.max(0, ...(this.now?.issues ?? []).map((i) => i.n ?? 0)) + 1)
      : issue ? issueSheet(ways, issue, s, () => this.lines(issue)) : mainSheet(ways, issues, s);
    this.room.replaceChildren(...sheet.nodes);
    // Signed out, an issue is written and waits; the work on it is kept on the Remote.
    if (!signed && this.held !== NEW) this.room.append(h('section', {class: 'slip sign-in'}, h('h2', {}, t('Sign in to work on issues')), h('p', {}, t('Each issue’s work and its versions are kept on the Remote. What you write here stays either way.')), signInBox(() => void this.read(), '/#/git')));
    sheet.focus?.();
  }
}
