import {h} from '../../ui/dom.ts';
import {ago} from '../../../text/format.ts';
import {t, tn} from '../../../text/i18n.ts';
import {errorText} from '../../../api/errors.ts';
import {Drafts} from '../../../home/drafts.ts';
import * as history from '../../../repo/history.ts';
import {lineKey, markBasis, type ReviewLine, type Revision} from '../../../api/review-lines.ts';
import {myName} from '../../../shipto/connection.ts';
import {said} from '../kit/said.ts';
import type {Context} from '../kit/context.ts';
import {writeSlip} from '../kit/write-slip.ts';
import {diff, totals} from '../kit/diff.ts';
import {approvalOf} from './read.ts';
import {deed, trail, type Step} from './trail.ts';

const drafts = new Drafts('reviews');
/** The version last read of each change: a newer one is not taken for read. */
const reading = new Map<string, Revision>();
/** The lines picked out of a version to write about, and how each thing said is known by, so that one sent twice is said once. */
const picked = new Map<string, ReviewLine[]>();
const files = new Map<string, history.FileDiff[]>(), logs = new Map<string, history.Cut[]>();
const keep = <V>(map: Map<string, V>, key: string, value: V) => { map.delete(key); map.set(key, value); if (map.size > 32) map.delete(map.keys().next().value!); return value; };
const same = (a: Revision, b: Revision) => a.version === b.version && a.head === b.head;
const keyOf = (repo: string, id: string, at?: Revision) => JSON.stringify([repo, id, ...(at ? [at.version, at.head] : [])]);

/** Lines one after another are one place. */
export function places(lines: readonly ReviewLine[]): {word: string; lines: ReviewLine[]}[] {
  const sorted = [...new Map(lines.map((l) => [lineKey(l), l])).values()].sort((a, b) => a.path.localeCompare(b.path) || a.side.localeCompare(b.side) || a.line - b.line);
  const out: ReviewLine[][] = [];
  for (const l of sorted) {
    const last = out.at(-1)?.at(-1);
    if (last && last.path === l.path && last.side === l.side && last.line + 1 === l.line) out.at(-1)!.push(l); else out.push([l]);
  }
  return out.map((run) => ({lines: run, word: `${run[0]!.path}:${run[0]!.line}${run.length > 1 ? `–${run.at(-1)!.line}` : ''}`}));
}

export interface ReviewParts { work: HTMLElement; sums: HTMLElement; talk: HTMLElement; foot: HTMLElement; write: HTMLElement | null }

/** A change as it is read: what it changes, each version with what was said of it, and, while it is open, what one says. */
export function review(ctx: Context, repo: string, change: history.Change, title: string, again: () => void, ...others: Node[]): ReviewParts {
  const id = keyOf(repo, change.id), open = change.state === 'open';
  let who = '';
  let at = reading.get(id) ?? change, linked: ReviewLine[] = [], view: ReturnType<typeof diff> | null = null, turn = 0;
  const work = h('div', {class: 'git-work'}), sums = h('p', {class: 'git-sums'}), talk = h('div', {class: 'git-talk'}), foot = h('div', {class: 'git-foot'});
  const known = new Map<number, Revision | null>([[change.version, change]]);
  const failed = h('p', {class: 'failed', role: 'alert'}), about = h('p', {class: 'write-about'});
  const latest = () => same(at, change);
  const paintAbout = () => { const lines = latest() ? picked.get(keyOf(repo, change.id, at)) ?? [] : []; about.textContent = places(lines).map((p) => p.word).join(', '); about.hidden = !lines.length; };
  const show = (got: history.FileDiff[]) => {
    const key = keyOf(repo, change.id, at);
    view = diff(got, {key, linked, open: (path, line) => ctx.openRepo(repo, path, undefined, line), marks: picked.get(key),
      ...(open && latest() ? {onMarks: (lines: ReviewLine[]) => { keep(picked, key, lines); paintAbout(); saying(lines.length > 0 || !!slip?.field.value); }} : {})});
    work.replaceChildren(got.length ? view.element : h('p', {class: 'muted git-none'}, t('It changes nothing.')));
    sums.replaceChildren(...summed(got));
    if (linked.length && !view.reveal(linked[0]!)) failed.textContent = t('That line is not in what changed.');
    paintAbout();
  };
  const read = async (next: Revision, refs: ReviewLine[] = []) => {
    const mine = ++turn, key = keyOf(repo, change.id, next);
    failed.textContent = '';
    try {
      const got = files.get(key) ?? keep(files, key, await history.changeDiffAt(repo, change.id, next));
      if (mine !== turn) return;
      at = next;
      linked = refs;
      keep(reading, id, {version: at.version, head: at.head});
      show(got);
      paintTalk();
      paintFoot();
    } catch (e) { if (mine === turn) failed.textContent = errorText(e); }
  };
  /** What was said of it, the latest version's first. */
  function paintTalk() {
    const versions = new Map<number, history.Review[]>();
    for (const r of change.reviews) {
      if (!known.get(r.version)) known.set(r.version, markBasis(r.version, r.marks)?.basis ?? null);
      if (r.note || r.verdict !== 'approve') versions.set(r.version, [...versions.get(r.version) ?? [], r]);
    }
    talk.replaceChildren(...[...versions].sort(([a], [b]) => b - a).map(([n, all]) => h('section', {class: 'git-version'}, n === change.version ? null : h('h3', {class: 'muted'}, t('Version {n}', {n})),
      ...all.map((r) => {
        const pin = markBasis(n, r.marks);
        return h('div', {class: 'git-said'}, h('p', {}, h('b', {}, r.by || t('Someone')), h('span', {class: 'muted'}, ` ${ago(r.time)}`)), r.verdict === 'changes' ? h('p', {}, t('Asks for changes')) : null,
          r.note ? h('p', {class: 'git-words'}, ...said(ctx, r.note)) : null,
          ...(pin ? places(pin.lines).map((p) => { const b = h('button', {type: 'button', class: 'leads'}, p.word); b.addEventListener('click', () => void read(pin.basis, p.lines)); return h('p', {}, b); }) : []));
      }))));
  }
  /** How it stands, its versions under that, and what can be done with it. */
  function paintFoot() {
    const given = open ? approvalOf(change) : undefined, act = (word: string, go: boolean, does: () => Promise<unknown>) => {
      const b = deed(word, async () => {
        b.disabled = true;
        failed.textContent = '';
        try { await does(); again(); } catch (e) { b.disabled = false; failed.textContent = errorText(e); b.focus({preventScroll: true}); }
      }, go);
      return b;
    };
    const commits = logs.get(keyOf(repo, change.line)) ?? [], from = commits.findIndex((c) => c.id === change.head), end = commits.findIndex((c) => c.id === change.base);
    const made = (from < 0 ? [] : commits.slice(from, end < 0 ? undefined : end)).map((c) => c.title).filter((x) => x !== title);
    const steps: Step[] = [
      ...(given ? [{word: !given.by || given.by === who ? t('You approved it') : t('Approved by {who}', {who: given.by})}] : []),
      ...[...known].sort(([a], [b]) => b - a).map(([n, to]) => ({word: t('Version {n}', {n}), more: n === at.version && !latest() ? t('You are reading this one') : n === change.version ? made.join(', ') : '',
        ...(to && n !== at.version ? {go: () => void read(to)} : {})})),
    ];
    const request = crypto.randomUUID();
    foot.replaceChildren(trail(steps, [
      ...(!open ? [] : !latest() ? [deed(t('Read version {n}', {n: change.version}), () => read(change), true)]
        : [...(given ? [] : [act(t('Approve'), true, () => history.reviewAt(repo, change, 'approve', request))]), say, act(t('Reject'), false, () => history.rejectAt(repo, change))]),
      ...others], failed));
  }
  /** The slip one writes on comes once one has something to say. */
  const say = deed(t('Comment'), () => { saying(true); slip?.field.focus({preventScroll: true}); });
  say.setAttribute('aria-expanded', 'false');
  const saying = (on: boolean) => { if (slip) slip.element.hidden = !on; say.setAttribute('aria-expanded', String(on)); };
  let sent: {words: string; request: string} | null = null;
  const slip = open ? writeSlip({says: t('Say something about version {n}…', {n: change.version}), label: t('What you say about version {n}', {n: change.version}), most: 2000,
    draft: {get: () => drafts.get(id), set: (words) => drafts.set(id, words)}, send: async (words) => {
      if (!latest()) await read(change);
      const key = keyOf(repo, change.id, at), lines = picked.get(key) ?? [], what = JSON.stringify([words, lines]);
      // Tried again after it did not go through, it is the same thing said, not said twice.
      if (sent?.words !== what) sent = {words: what, request: crypto.randomUUID()};
      await history.reviewAt(repo, change, 'comment', sent.request, words, lines);
      sent = null;
      picked.delete(key);
      view?.clear();
      paintAbout();
      again();
    }}) : null;
  slip?.element.prepend(about);
  slip?.element.addEventListener('keydown', (e) => { if (e.key !== 'Escape' || e.isComposing || slip.field.value.trim()) return; e.preventDefault(); e.stopPropagation(); saying(false); say.focus({preventScroll: true}); });
  saying(!!drafts.get(id) || !!picked.get(keyOf(repo, change.id, at))?.length);
  const had = files.get(keyOf(repo, change.id, at));
  if (had) show(had);
  paintTalk();
  paintFoot();
  if (!had) void read(at);
  void history.logOf(repo, change.line).then((got) => { keep(logs, keyOf(repo, change.line), got); paintFoot(); }, () => {});
  void myName().then((name) => { who = name; paintFoot(); }, () => {});
  return {work, sums, talk, foot, write: slip?.element ?? null};
}

/** Whether the version that would be merged is the one that was read. */
export function readLatest(repo: string, change: history.Change) { const r = reading.get(keyOf(repo, change.id)); return !r || same(r, change); }

/** "+2 −5", large, at the paper's foot. */
export function summed(got: readonly history.FileDiff[]): Node[] {
  const {add, del} = totals(got);
  return [h('span', {class: 'sr-only'}, tn('{n} file changed', '{n} files changed', got.length)), ...(add ? [h('span', {class: 'added'}, `+${add}`)] : []), ...(del ? [h('span', {class: 'removed'}, `−${del}`)] : [])];
}
