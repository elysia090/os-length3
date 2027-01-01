import {currentLang, t} from '../../../text/i18n.ts';
import {h} from '../../ui/dom.ts';
import {onChange, onRenamed, store} from '../../../repo/repos.ts';
import type {Context, Writing} from '../kit/context.ts';
import type {MenuLine} from '../kit/menu.ts';
import {split} from '../kit/file-deeds.ts';
import {deskSearch, placeTabs} from '../kit/places.ts';
import {writesInto} from '../kit/typing.ts';
import {lookedAtRuns} from '../prompt/unseen-runs.ts';
import {TERMINAL_SIDES, type TerminalSide} from '../prompt/sessions.ts';
import {askAgent} from './ask-agent.ts';
import {editMenu} from './edit-menu.ts';
import {filePaper, type FilePaper} from './file-paper.ts';
import {FileIndex} from './files.ts';
import {takeFiles} from './files-in.ts';
import {Papers, papersLabel} from './papers.ts';
import {ShellLine} from './shell-line.ts';
import {termLinks} from './term-links.ts';

// Forge: a repo's files down the cover, one of them on the navy paper, written in as it is read, and at the paper's
// foot the repo's Prompt. Its line taken up, what the shell printed has the paper, the line staying where it is; let
// go, the file is there again as it was. Each repo keeps its papers while the app runs, and which they were after.

/** Asked for before Forge is drawn: where to go, and what had the keyboard then. */
let pending: {path: string; write: Writing; line: number; from: Element | null} | null = null;
/** The repo's Prompt asked for with it. */
let promptAsked = false;
let made: Forge | null = null;
/** The language Forge was made in: another chosen since, it is made again. */
let madeIn: string | null = null;

/** Show `repo` at `path` in the Forge on screen; false when Forge is not showing. */
export function showInForge(repo: string, path: string, write: Writing = false, line = 0): boolean {
  if (!made?.element.isConnected) return false;
  made.show(repo, path, write, line);
  return true;
}
/**
 * Forge is next drawn for the repo just asked for, at `path` ('' for as it was), at `line` of it; the keyboard goes in
 * unless it was put somewhere else (`from` is where it was when it was asked) before Forge was drawn.
 */
export function revealNext(path: string, write: Writing = false, line = 0, from: Element | null = document.activeElement) { pending = {path, write, line, from}; }
/** The repo's Prompt is taken up with it: now, or as Forge is next drawn. */
export function promptNext() { promptAsked = true; }

/**
 * Forge's element once made, which the page keeps in the document (hidden) while another page is shown: a text box
 * taken out of the document loses what Undo would take back.
 */
export const keptForge = (): HTMLElement | null => (madeIn === currentLang() ? made?.element ?? null : null);
/** The files open in `repo`, the one in front first. */
export const searchPaths = (repo: string): string[] => made?.searchPaths(repo) ?? [];

const KEPT = 'forge.desk.';
onRenamed((from, to) => {
  made?.renamed(from, to);
  try {
    const was = localStorage.getItem(KEPT + from);
    if (was !== null) { localStorage.setItem(KEPT + to, was); localStorage.removeItem(KEPT + from); }
  } catch { /* kept for this run only */ }
});

export function forge(ctx: Context): Node[] {
  if (madeIn !== currentLang()) { made?.drop(); made = null; madeIn = currentLang(); }
  made ??= new Forge(ctx);
  made.enter();
  return [made.element];
}

/** What a repo's papers are kept as while the app is away. */
interface Kept { files: string[]; held: string | null }
function keptPapers(repo: string): Kept | null {
  try { const k = JSON.parse(localStorage.getItem(KEPT + repo) ?? 'null') as Kept | null; return k && Array.isArray(k.files) ? k : null; } catch { return null; }
}

/** The Agent's paper, and a second view of a file. */
const AGENT = '\0agent', TWIN = '\0twin';
interface Open { repo: string; papers: Papers; files: Map<string, FilePaper>; twin: {path: string; file: FilePaper} | null; gone: Map<string, number> }

class Forge {
  readonly element = h('div', {class: 'forge-place'});
  private readonly ctx: Context;
  private readonly index: FileIndex;
  private readonly paper = h('div', {class: 'forge-paper place-paper mine'});
  private readonly shells = new Map<TerminalSide, ShellLine>();
  private readonly open = new Map<string, Open>();
  private repo: string | null = null;
  /** The repo worked on as Forge last knew it: chosen anew elsewhere, Forge follows. */
  private known: string | null;
  /** The file last told as the one worked on. */
  private told: string | null = null;
  private found: FilePaper | null = null;
  private visits = 0;
  /** What is in front is the same thing under another name, or what is left of it: no step on from it. */
  private instead = false;
  private readonly offs: (() => void)[] = [];

  constructor(ctx: Context) {
    this.ctx = ctx;
    this.known = ctx.repo;
    this.index = new FileIndex({
      open: (path) => this.openFile(path, 0, 'resume'),
      made: (path) => this.openFile(path, 0, 'end'),
      repo: (name) => ctx.openRepo(name),
      take: (path) => this.now?.papers.take(path, true),
      close: (path) => (this.now?.files.has(path) ? () => void this.close(path) : null),
    });
    this.shell('left');
    const frame = h('div', {class: 'place-frame'}, this.index.element, this.index.strokes.element, this.paper);
    this.element.append(h('h1', {class: 'sr-only'}, 'Forge'), frame);
    placeTabs(this.element, 'forge', (page) => { void ctx.go(page); }, {
      find: deskSearch(ctx, () => this.repo),
      onCurrent: () => { if (this.prompting) this.prompt(false, true); },
    });
    termLinks(this.paper, () => this.repo, (repo, path, line) => ctx.openRepo(repo, path, false, line));
    takeFiles(frame, this.paper, {repo: () => this.repo, folder: () => split(this.held())[0], open: (path) => this.openFile(path)});
    writesInto(this.element, () => (this.prompting ? this.shells.get('left')!.input : this.now?.files.get(this.held())?.field ?? null));
    this.offs.push(onChange((c) => {
      const d = this.open.get(c.repo);
      if (!d) return;
      // Written again where it was: it never went.
      if (c.what === 'file' || c.what === 'unread') { this.stays(d, c.path); return; }
      if (c.what !== 'removed') return;
      const under = [...d.files.keys()].filter((path) => path === c.path || path.startsWith(`${c.path}/`));
      for (const path of under) {
        if (c.to !== undefined) this.quietly(() => this.moved(d, path, c.to! + path.slice(c.path.length)));
        // Its own path alone gone: its paper waits a moment for the same path written again (a program may save a file by
        // removing it and making it anew), then goes.
        else if (path === c.path) this.goes(d, path);
        else this.quietly(() => this.shut(d, path));
      }
    }));
    const keys = (e: KeyboardEvent) => {
      if (e.key !== '`' || !(e.ctrlKey || e.metaKey) || e.altKey || e.isComposing || e.defaultPrevented || !this.repo || !this.visible()) return;
      e.preventDefault();
      if (this.prompting && this.paper.contains(document.activeElement)) this.prompt(false, true); else this.prompt(true, true);
    };
    document.addEventListener('keydown', keys);
    this.offs.push(() => document.removeEventListener('keydown', keys));
  }

  drop() {
    for (const off of this.offs) off();
    this.index.drop();
    for (const shell of this.shells.values()) shell.drop();
    for (const d of this.open.values()) this.forget(d);
  }
  private forget(d: Open) {
    for (const timer of d.gone.values()) clearTimeout(timer);
    d.twin?.file.drop();
    for (const f of d.files.values()) f.drop();
    d.papers.element.remove();
  }

  private get now() { return this.repo ? this.open.get(this.repo) ?? null : null; }
  private visible() { return this.element.isConnected && !this.element.hidden && !document.getElementById('page')?.inert; }
  /** The file in front; '' while there is none. */
  private held() { return this.now?.papers.held ?? ''; }
  searchPaths(repo: string) {
    const d = this.open.get(repo);
    return d ? [...new Set([d.papers.held ?? '', ...d.papers.keys])].filter((path) => d.files.has(path)) : [];
  }

  // ---- The Prompt, at the paper's foot.

  private shell(side: TerminalSide): ShellLine {
    let shell = this.shells.get(side);
    if (!shell) {
      shell = new ShellLine(side, {
        taken: () => this.prompt(true, false),
        letGo: () => this.prompt(false, true),
        agent: (repo, question, ran) => void askAgent(repo, question, {
          front: () => {
            const path = this.held(), area = this.now?.files.get(path)?.field;
            return area ? {path, text: area.value, line: area.value.slice(0, area.selectionStart).split('\n').length} : null;
          },
          lay: (at, element) => {
            const d = this.open.get(at);
            if (!d) return;
            if (!d.papers.has(AGENT)) d.papers.lay(AGENT, {element, name: t('Agent'), focus: () => element.focus({preventScroll: true})});
            this.untwin(d);
            d.papers.put(AGENT);
            // Its work is on the papers: they are in sight again, unless one has gone on to another repo.
            if (this.repo === at && this.visible()) this.prompt(false, true);
          },
          place: (at, path) => { const d = this.open.get(at); if (d && !d.files.has(path)) this.lay(d, path); return !!d; },
          // The file it works on comes in front, never over one the person is writing in.
          frame: (at, keys) => {
            const d = this.open.get(at), path = keys.findLast((key) => key !== 'agent');
            if (d && path && !d.papers.element.contains(document.activeElement)) d.papers.take(path);
          },
          open: (at, path) => this.ctx.openRepo(at, path),
        }, ran),
      });
      this.shells.set(side, shell);
      const own = shell;
      this.offs.push(editMenu(shell.element, () => own.input, () => this.shellDeeds(side)));
      this.paper.append(shell.element);
    }
    return shell;
  }
  /** What more can be done with a shell: a second one beside it, or that one put away (it goes on running). */
  private shellDeeds(side: TerminalSide): MenuLine[] {
    const two = this.paper.hasAttribute('data-two-shells');
    return [
      two ? {word: t('Close'), go: () => this.second(false)} : {word: t('A second Prompt'), go: () => this.second(true)},
      ...(two || side !== 'left' ? [] : [{word: t('Close Prompt'), go: () => this.prompt(false, true)}]),
    ];
  }
  private second(on: boolean) {
    if (on) { this.prompt(true, false); this.shell('right').set(this.repo); }
    this.paper.toggleAttribute('data-two-shells', on);
    this.shell(on ? 'right' : 'left').take();
  }
  private get prompting() { return this.paper.hasAttribute('data-prompt'); }
  /** The Prompt on the paper, or the file in front again. */
  private prompt(on: boolean, keyboard: boolean) {
    if (on && !this.repo) return;
    if (on !== this.prompting) {
      this.paper.toggleAttribute('data-prompt', on);
      if (on) lookedAtRuns();
    }
    if (!keyboard) return;
    if (on) this.shells.get('left')!.take(); else this.now?.papers.focus();
  }

  // ---- The papers.

  /** `repo`'s papers, laid the first time as they were left. */
  private papersOf(repo: string): Open {
    const was = this.open.get(repo);
    if (was) return was;
    let laying = true;
    const papers: Papers = new Papers(papersLabel(repo), this.index.strokes, {
      close: (key) => void this.close(key),
      changed: () => {
        if (laying) return;
        if (d.twin && papers.held !== d.twin.path && papers.beside === TWIN) queueMicrotask(() => this.untwin(d));
        try { localStorage.setItem(KEPT + d.repo, JSON.stringify({files: papers.keys.filter((key) => d.files.has(key)), held: d.files.has(papers.held ?? '') ? papers.held : null} satisfies Kept)); } catch { /* kept for this run only */ }
        if (this.repo === d.repo) this.tell();
      },
    });
    const d: Open = {repo, papers, files: new Map(), twin: null, gone: new Map()};
    this.open.set(repo, d);
    papers.element.addEventListener('input', (e) => {
      const area = e.target as HTMLTextAreaElement, path = area.closest<HTMLElement>('.file-paper')?.dataset.path;
      if (path && area.selectionStart !== undefined) this.ctx.leftAt(d.repo, path, area.selectionStart);
    });
    const kept = keptPapers(repo);
    for (const path of kept?.files ?? []) this.lay(d, path);
    const first = kept?.held && d.files.has(kept.held) ? kept.held : kept?.files[0];
    if (first) papers.take(first);
    // Never worked at: its README, to be read first.
    if (!kept) void store.read(repo, 'README.md').then((c) => { if (c.text !== null && !d.files.has('README.md')) { this.lay(d, 'README.md'); if (!papers.held) papers.take('README.md'); } }).catch(() => {});
    laying = false;
    return d;
  }
  private lay(d: Open, path: string, instead?: string): FilePaper {
    const file: FilePaper = filePaper(d.repo, path, {
      more: () => [
        d.twin ? {word: t('Close beside'), go: () => this.untwin(d)} : {word: t('Beside'), go: () => this.twin(d, path)},
        {word: t('Close'), go: () => void this.close(path)},
      ],
      readOnly: () => { if (d.twin?.path === path) this.untwin(d); },
      gone: () => this.goes(d, path),
    });
    d.files.set(path, file);
    d.papers.lay(path, file, instead);
    return file;
  }
  /** The same file a second time, at the right. */
  private twin(d: Open, path: string) {
    const file = d.files.get(path)?.beside();
    if (!file) return;
    d.twin = {path, file};
    d.papers.lay(TWIN, file);
    d.papers.put(TWIN);
    file.focus();
  }
  private untwin(d: Open) {
    const {twin} = d;
    if (!twin) return;
    d.twin = null;
    d.papers.lift(TWIN);
    twin.file.drop();
  }
  /** The one in front said to the index and to Home. */
  private tell() {
    const {now} = this, path = this.held(), file = now?.files.get(path);
    this.index.mark(file ? path : null);
    if (now && this.element.isConnected && !this.element.hidden) this.ctx.holds([now.repo, ...(file ? path.split('/') : [])], ([repo, ...to]) => void this.back(repo, to.join('/')), this.instead);
    if (!file || !now || this.told === `${now.repo}\n${path}`) return;
    this.told = `${now.repo}\n${path}`;
    this.ctx.leftAt(now.repo, path, file.field?.selectionStart ?? 0);
  }

  private quietly(act: () => void) {
    this.instead = true;
    try { act(); this.tell(); } finally { this.instead = false; }
  }
  /** One went back, or on, to `path` of `repo`: as it was left there, if it is still there. */
  private async back(repo: string | undefined, path: string) {
    const visit = ++this.visits;
    if (!repo || !(await store.names()).includes(repo) || visit !== this.visits) return;
    if (repo !== this.repo || path && path !== this.held()) this.show(repo, path, 'resume', 0, false);
  }

  /** A file moved: its paper is the file where it went. */
  private moved(d: Open, from: string, to: string) {
    const old = d.files.get(from);
    if (!old || d.files.has(to)) return;
    this.stays(d, from);
    if (d.twin?.path === from) this.untwin(d);
    if (this.found === old) this.found = null;
    this.lay(d, to, from);
    d.files.delete(from);
    old.element.remove();
    old.drop();
  }
  private goes(d: Open, path: string) {
    if (d.gone.has(path)) return;
    d.gone.set(path, window.setTimeout(() => { d.gone.delete(path); this.quietly(() => this.shut(d, path)); }, 600));
  }
  private stays(d: Open, path: string) { clearTimeout(d.gone.get(path)); d.gone.delete(path); }
  /** Put away by the person, once what is written in it is safe. */
  private async close(path: string) {
    const d = this.now, file = d?.files.get(path);
    if (d && file && await file.flush() && d.files.get(path) === file) this.shut(d, path);
  }
  private shut(d: Open, path: string) {
    const file = d.files.get(path);
    if (!file) return;
    this.stays(d, path);
    if (d.twin?.path === path) this.untwin(d);
    if (this.found === file) this.found = null;
    d.files.delete(path);
    d.papers.lift(path);
    file.drop();
  }

  /** `path` on the paper, at `line`, the keyboard in it. */
  private openFile(path: string, line = 0, write: Writing = false, keyboard = true) {
    const d = this.now;
    if (!d) return;
    this.prompt(false, false);
    const was = d.files.get(path), file = was ?? this.lay(d, path);
    d.papers.take(path);
    if (typeof write === 'object' && 'match' in write) {
      if (this.found !== file) this.found?.unfind();
      this.found = file;
      if (keyboard) d.papers.element.focus({preventScroll: true});
      file.found(line, write.match, keyboard);
      return;
    }
    if (!keyboard) return;
    if (typeof write === 'object') file.toOffset(write.at);
    else if (write === 'end') file.toEnd();
    else if (write === 'resume' && !line && was?.hasEditor) file.focus();
    else file.at(line);
  }

  // ---- The repo in hand.

  renamed(from: string, to: string) {
    const d = this.open.get(from);
    if (d) {
      this.open.delete(from);
      this.open.set(to, d);
      d.repo = to;
      d.papers.renamed(papersLabel(to));
      for (const f of d.files.values()) f.renameRepo(to);
      d.twin?.file.renameRepo(to);
    }
    if (this.known === from) this.known = to;
    if (this.repo !== from) return;
    this.repo = to;
    this.quietly(() => this.index.renamed(from, to));
    for (const shell of this.shells.values()) if (shell.repo === from) shell.set(to);
  }

  show(name: string, path = '', write: Writing = false, line = 0, keyboard = true) {
    if (this.repo !== name) this.turn(name, !path);
    if (path) { this.openFile(path, line, write, keyboard); this.tell(); }
    if (promptAsked) { promptAsked = false; this.prompt(true, keyboard); }
  }
  /** Another repo's work on the paper, or none. */
  private turn(name: string | null, tells = true) {
    ++this.visits;
    this.prompt(false, false);
    this.paper.removeAttribute('data-two-shells');
    const d = name ? this.papersOf(name) : null;
    this.repo = name;
    this.known = name;
    if (name) this.ctx.remember(name);
    this.paper.toggleAttribute('data-none', !name);
    if (d && !d.papers.element.isConnected) this.paper.prepend(d.papers.element);
    for (const o of this.open.values()) if (o !== d) o.papers.show(false);
    this.index.strokes.paint([], null);
    this.index.show(name);
    d?.papers.show(true);
    if (tells) this.tell();
    for (const side of TERMINAL_SIDES) this.shells.get(side)?.set(side === 'left' ? name : null);
  }

  /** Come back to: the same repo, unless another was chosen elsewhere meanwhile. */
  enter() {
    const visit = ++this.visits, at = this.ctx.wanted();
    for (const shell of this.shells.values()) shell.attach();
    void store.names().then((repos) => { if (visit === this.visits) this.choose(repos, at); }, () => { if (visit === this.visits && !this.repo) this.turn(null); });
  }
  private choose(all: string[], at: string[] | null) {
    const {ctx} = this;
    for (const [name, d] of [...this.open]) if (!all.includes(name)) {
      this.forget(d);
      this.open.delete(name);
      if (this.repo === name) this.repo = null;
    }
    const asked = pending, chosen = ctx.repo !== this.known;
    pending = null;
    this.known = ctx.repo;
    if (ctx.repo && all.includes(ctx.repo) && (asked || chosen)) {
      // Put on a tab or in a field while Forge was being drawn, the keyboard is left there.
      const now = document.activeElement;
      const elsewhere = !!asked && !!now && now !== asked.from && now !== document.body && !this.element.contains(now) && !now.contains(this.element);
      this.show(ctx.repo, asked?.path, asked?.write, asked?.line, !elsewhere);
      return;
    }
    // Come to by its address, or by Back.
    const [repo, ...path] = at ?? [];
    if (repo && all.includes(repo)) {
      const file = path.join('/');
      if (repo !== this.repo || file && file !== this.held()) { this.show(repo, file, 'resume', 0, false); return; }
    }
    const to = [this.repo, ctx.repo].find((name) => name && all.includes(name)) ?? all[0];
    if (to) this.show(to); else this.turn(null);
    this.tell();
    if (this.prompting) lookedAtRuns();
  }
}
