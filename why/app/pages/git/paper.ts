import {h} from '../../ui/dom.ts';
import {grows} from '../../ui/grows.ts';
import {day} from '../../../text/format.ts';
import {t, tn} from '../../../text/i18n.ts';
import {kindOf, named} from '../../../repo/text.ts';
import {errorText} from '../../../api/errors.ts';
import * as history from '../../../repo/history.ts';
import {laidOut} from '../../../repo/git-state.ts';
import {closedBy, issueName, numberOf, saveIssue, setClosed, writeIssue, type Issue} from '../../../repo/issues.ts';
import {issueStore} from '../../../repo/issue-store.ts';
import {agentsOn, harnessName, lineOf, onAgents} from '../../../repo/agents.ts';
import type {Context} from '../kit/context.ts';
import {nameIn, writeName} from '../kit/name-in.ts';
import {diff} from '../kit/diff.ts';
import {progress, type Progress, type RepoState} from './read.ts';
import {review, summed} from './review.ts';
import {deed, trail, type Step} from './trail.ts';
import {moreKey, type MenuLine} from '../kit/menu.ts';

/** What lies beside the index: one file, and under it on the desk how it came to be and what can be done with it. */
export interface Sheet {
  nodes: Node[];
  /** The files it shows may have changed under it. */
  fresh?(): void;
  /** Its name written over. */
  rename?(): void;
  focus?(): void;
  /** Something is being written on it that would be lost. */
  writing(): boolean;
}
export interface SheetWays { ctx: Context; repo: string; again(): void; show(issue: string): void; /** Away from the issue, to main. */ main(): void }

/** As many letters as stand in two lines of the narrow measure a title has. */
const SHORT = 40;
/** The paper: a name at its left, its number large at the right, and under them what is written of it and what changed. */
function paper(title: Node | string, number: string) {
  const head = h('h2', {class: 'head git-head', id: 'git-title'}, title), beside = h('div', {class: 'git-beside'}), sums = h('p', {class: 'git-sums'}), work = h('div', {class: 'git-work'});
  if ((typeof title === 'string' ? title : title.textContent!).length > SHORT) head.classList.add('long');
  const said = h('p', {class: 'failed', role: 'alert'});
  const element = h('section', {class: 'git-paper place-paper file-sheet', 'aria-labelledby': 'git-title'}, head, number ? h('span', {class: 'head large git-number', 'aria-hidden': 'true'}, number) : null,
    h('div', {class: 'git-left'}, beside, said, sums), work);
  return {element, head, beside, sums, work, said};
}
const foot = (steps: Step[], deeds: Node[]) => h('div', {class: 'git-foot'}, trail(steps, deeds));
const toMain = (ways: SheetWays) => deed(t('Back to main'), () => ways.main());

/** What is changed here and not committed, read again as it changes. */
function uncommitted(ways: SheetWays, on: string, into: {sums: HTMLElement; work: HTMLElement; said: HTMLElement}, after: Node[] = [], none = '') {
  let was = '';
  const fresh = async () => {
    try {
      const files = (await history.diff(ways.repo, on)).filter((f) => !f.path.startsWith('issue/')), now = JSON.stringify(files);
      if (now === was) return;
      was = now;
      into.said.textContent = '';
      into.sums.replaceChildren(...(files.length ? summed(files) : []));
      const view = diff(files, {key: `${ways.repo}\0${on}`, open: (path, line) => ways.ctx.openRepo(ways.repo, path, undefined, line)});
      if (!files.length) view.element.prepend(h('p', {class: 'muted git-none'}, none));
      view.element.append(...after);
      into.work.replaceChildren(view.element);
    } catch (e) { into.said.textContent = errorText(e); }
  };
  void fresh();
  return fresh;
}

/** `main`: what of it is not committed, with the line that commits it, and what has been merged into it. */
export function mainSheet(ways: SheetWays, issues: readonly Issue[], s: RepoState | null): Sheet {
  const {element, beside, sums, work, said} = paper('main', '');
  const laid = laidOut([ways.repo], issues, new Map(s ? [[ways.repo, s]] : [])), here = s?.work?.line === 'main', dirty = here && s!.uncommitted > 0;
  const row = (file: string, title: string, end: string) => {
    const n = numberOf(file), b = h('button', {type: 'button', class: 'git-row'}, h('span', {class: 'git-row-number'}, n === null ? '' : String(n)), h('span', {class: 'git-row-name'}, title), h('span', {class: 'git-row-end'}, end));
    b.addEventListener('click', () => ways.show(file));
    return h('li', {}, b);
  };
  const list = (word: string, rows: HTMLElement[]) => rows.length ? [h('section', {class: 'git-done'}, h('h3', {}, word), h('ul', {}, ...rows))] : [];
  const done = [
    ...list(t('Merged'), laid.merged.map(({change: c}) => row(c.issue.replace(/^issue\//, ''), c.kind ? named(c.kind, c.title) : c.title, day(c.updatedAt)))),
    ...list(t('Closed'), laid.closed.map(({issue: i}) => { const {at} = closedBy(i.closed ?? ''); return row(i.file, named(i.kind, i.title), at === null ? '' : day(at)); })),
  ];
  if (!s) { if (done.length) work.append(h('div', {class: 'diff'}, ...done)); return {nodes: [element], writing: () => false}; }
  if (s.error) { said.textContent = s.error; return {nodes: [element], writing: () => false}; }
  beside.append(h('p', {}, !here ? t('Forge shows the work on an issue now.') : dirty ? tn('{n} file is not committed.', '{n} files are not committed.', s.uncommitted) : t('Everything is committed.')));
  if (!here) {
    const back = h('button', {type: 'button', class: 'leads'}, t('Show main in Forge'));
    back.addEventListener('click', async () => { said.textContent = ''; try { await history.switchWork(ways.repo, 'main'); ways.again(); } catch (e) { said.textContent = errorText(e); } });
    beside.append(h('p', {}, back));
  }
  if (!dirty) {
    work.append(h('div', {class: 'diff'}, ...(done.length ? done : [h('p', {class: 'muted git-none'}, t('Nothing has been merged yet.'))])));
    return {nodes: [element], writing: () => false};
  }
  const fresh = uncommitted(ways, 'main', {sums, work, said}, done);
  const words = h('input', {class: 'line-in', 'aria-label': t('What changed'), placeholder: t('What changed…'), maxlength: '200', autocomplete: 'off'}) as HTMLInputElement;
  const commit = h('button', {type: 'submit', class: 'key go'}, t('Commit')) as HTMLButtonElement, failed = h('p', {class: 'write-said failed', role: 'alert'});
  const form = h('form', {class: 'write slip mine writes', novalidate: ''}, words, commit, failed);
  words.value = commitWords.get(ways.repo) ?? '';
  words.addEventListener('input', () => { commitWords.set(ways.repo, words.value); words.removeAttribute('aria-invalid'); failed.textContent = ''; });
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    if (commit.disabled) return;
    if (!words.value.trim()) { failed.textContent = t('Say what changed first.'); words.setAttribute('aria-invalid', 'true'); words.focus(); return; }
    commit.disabled = true;
    try { await history.cut(ways.repo, null, words.value, '', 'main'); commitWords.delete(ways.repo); words.value = ''; words.blur(); ways.again(); }
    catch (x) { failed.textContent = errorText(x); commit.disabled = false; words.focus(); }
  });
  return {nodes: [element, form], fresh: () => void fresh(), writing: () => document.activeElement === words};
}
const commitWords = new Map<string, string>();

/** An issue not made yet: its words are written where they will stand. */
export function newSheet(ways: SheetWays, back: () => void, n: () => number): Sheet {
  const field = nameIn('', {label: t('Name of the new issue'), ghost: t('New issue'), back: () => back(), refused: (why) => { it.said.textContent = why ?? ''; }, keep: async (words) => {
    const {kind, title} = kindOf(words);
    if (!title.trim()) throw new Error(t('Say what it is about.'));
    // Gone on to its details, one goes on writing there.
    const file = await writeIssue(issueStore, ways.repo, kind, title, '');
    details = details || document.activeElement === note;
    ways.show(file);
    if (details) document.querySelector<HTMLElement>('.git-note')?.focus({preventScroll: true});
  }});
  let details = false;
  const it = paper(field, `#${n()}`), note = h('button', {type: 'button', class: 'git-note line-next'}, t('Details…'));
  note.addEventListener('pointerdown', () => { details = true; });
  note.addEventListener('click', () => { if (!field.textContent?.trim()) writeName(field); });
  it.beside.append(note);
  return {nodes: [it.element, foot([], [deed(t('Cancel'), back)])], focus: () => writeName(field), writing: () => field.isConnected,
    fresh: () => { it.element.querySelector('.git-number')!.textContent = `#${n()}`; }};
}

/** An issue: its words, how its work stands, what it changes, and, handed in, what is said of it. */
export function issueSheet(ways: SheetWays, issue: Issue, s: RepoState | null, lines: () => MenuLine[]): Sheet {
  const {ctx, repo, again} = ways, p = progress(issue, s), words = h('span', {}, named(issue.kind, issue.title));
  const it = paper(words, issueName(issue)), under: Node[] = [];
  it.head.classList.add('has-more');
  it.head.append(moreKey(it.head, issue.title, lines, it.head));
  const sheet: Sheet = {nodes: [], writing: () => !!it.element.querySelector('.name-in') || document.activeElement === note && note.dataset.kept !== note.value};
  const note = h('textarea', {class: 'git-note', rows: '1', maxlength: '4000', placeholder: t('Details…'), 'aria-label': t('Details of {issue}', {issue: issueName(issue) || issue.title})}) as HTMLTextAreaElement;
  const open = issue.closed === null && p.change?.state !== 'merged';
  note.value = note.dataset.kept = issue.detail;
  if (open) keepNote(note, async (detail) => { await saveIssue(issueStore, issue, issue.kind, issue.title, detail); issue.detail = detail; }, it.said);
  else note.readOnly = true;
  if (open || issue.detail) it.beside.append(note);
  sheet.rename = () => {
    const was = words.textContent!, field = nameIn(was, {label: t('New name'), refused: (why) => { it.said.textContent = why ?? ''; },
      back: () => field.replaceWith(words), keep: async (now) => {
        const {kind, title} = kindOf(now);
        if (!title.trim()) throw new Error(t('Say what it is about.'));
        await saveIssue(issueStore, issue, kind, title, issue.detail);
        words.textContent = named(kind, title);
        field.replaceWith(words);
        again();
      }});
    words.replaceWith(field);
    writeName(field);
  };
  it.beside.append(agentsHere(issue));
  const where = handsOff(ways, issue, p);
  if (s?.error) it.said.textContent = s.error;
  else if (p.here && p.dirty) { sheet.fresh = uncommitted(ways, p.line?.line ?? s!.work!.line, it); under.push(foot([{word: t('Not committed yet')}], [toMain(ways)])); }
  else if (p.change && !p.unsent) {
    const r = review(ctx, repo, p.change, named(issue.kind, issue.title), again, ...(issue.closed === null ? [toMain(ways)] : []));
    it.work.replaceWith(r.work);
    it.sums.replaceWith(r.sums);
    it.beside.append(r.talk);
    under.push(r.foot, ...(r.write ? [r.write] : []));
  } else if (p.unsent) {
    void history.workDiffAt(repo, p.line!.line, p.unsent).then((files) => {
      it.sums.replaceChildren(...summed(files));
      it.work.replaceChildren(diff(files, {key: `${repo}\0${p.unsent}`, open: (path, line) => ctx.openRepo(repo, path, undefined, line)}).element);
    }, (e) => { it.said.textContent = errorText(e); });
    under.push(foot([{word: t('Not submitted yet')}, ...(p.change ? [{word: t('Version {n}', {n: p.change.version}), more: p.change.state === 'rejected' ? t('Rejected') : ''}] : [])], [toMain(ways)]));
  } else {
    if (where) it.work.append(where);
    if (issue.closed === null) under.push(foot([], [toMain(ways)]));
  }
  if (issue.closed !== null) {
    const {at, by} = closedBy(issue.closed), back = deed(t('Reopen'), async () => { try { await setClosed(issueStore, issue, null); again(); } catch (e) { it.said.textContent = errorText(e); } }, true);
    under.push(foot([{word: by ? t('Closed by {who}', {who: by}) : t('Closed'), more: at === null ? '' : day(at)}], [back, toMain(ways)]));
  }
  // What is over says so once, pressed on the paper.
  const over = p.change?.state === 'merged' ? t('Merged') : issue.closed !== null ? t('Closed') : p.change?.state === 'rejected' && !p.unsent ? t('Rejected') : null;
  if (over) it.beside.after(h('p', {class: `git-over${p.change?.state === 'merged' ? '' : ' off'}`}, over));
  sheet.nodes = [it.element, ...under];
  return sheet;
}

/** Nothing changed yet: where one goes on. */
function handsOff({ctx, repo}: SheetWays, issue: Issue, p: Progress): HTMLElement | null {
  if (issue.closed !== null || p.next !== 'write') return null;
  const go = h('button', {type: 'button', class: 'leads'}, t('Write in Forge'));
  go.addEventListener('click', () => ctx.openRepo(repo));
  return h('p', {class: 'git-none'}, t('Nothing has changed yet.'), ' ', go);
}

/** A note kept as it is written: when one pauses, and when one leaves it. */
function keepNote(note: HTMLTextAreaElement, keep: (text: string) => Promise<void>, said: HTMLElement) {
  let later = 0, going: Promise<void> = Promise.resolve();
  const fit = grows(note);
  const save = () => {
    clearTimeout(later);
    const text = note.value;
    if (text === note.dataset.kept) return;
    note.dataset.kept = text;
    going = going.then(() => keep(text)).then(() => { said.textContent = ''; }, (e) => { note.dataset.kept = '\0'; said.textContent = `${t('Not saved.')} ${errorText(e)}`; });
  };
  note.addEventListener('input', () => { fit(); clearTimeout(later); later = window.setTimeout(save, 800); });
  note.addEventListener('blur', save);
  note.addEventListener('keydown', (e) => { if (e.key === 'Escape' && !e.isComposing) { e.preventDefault(); e.stopPropagation(); note.blur(); } });
}

/** The agents at work on it, and what each does now. */
function agentsHere(issue: Issue): HTMLElement {
  const element = h('div', {class: 'git-agents', role: 'status'}), line = lineOf(issue.file), made = Date.now();
  let was = '';
  onAgents(() => {
    const on = agentsOn(issue.repo, line), now = JSON.stringify(on.map((a) => [a.harness, a.session, a.state, a.doing]));
    if (now === was) return;
    was = now;
    element.replaceChildren(...on.map((a) => h('p', {'data-session': `${a.harness}/${a.session}`}, h('b', {}, harnessName(a.harness)), ' ', a.state === 'waits' ? h('span', {class: 'failed'}, t('waits for you')) : a.doing || t('is at work'))));
  }, () => element.isConnected || Date.now() - made < 2000);
  return element;
}
