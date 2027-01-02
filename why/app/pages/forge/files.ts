import {arrowKeys, h} from '../../ui/dom.ts';
import {mark} from '../../ui/icons.ts';
import {t} from '../../../text/i18n.ts';
import {errorText} from '../../../api/errors.ts';
import {onChange, shownTree, store, type Entry} from '../../../repo/repos.ts';
import {changes, putBack} from '../../../repo/history.ts';
import {shownName} from '../../../repo/issues.ts';
import {freePath, joined, moveFile, newFile, split, takeAway} from '../kit/file-deeds.ts';
import {indexLine, newLine, type IndexLine} from '../kit/index-line.ts';
import type {MenuLine} from '../kit/menu.ts';
import {chooseRepo} from '../kit/repo-choice.ts';
import {nameIn, writeName} from '../kit/name-in.ts';
import {strokes, type Strokes} from '../kit/strokes.ts';
import {toUndo, undone} from '../kit/undone.ts';
import {makeRepo} from '../kit/make-repo.ts';

// The index on Forge's cover: the repo's name, which chooses among them all, and its files as a listing has them. A
// folder opens where it stands, its files a step in; a file is laid on the paper. What is made, named, moved and taken
// away is done on the line itself.

interface Ways {
  open(path: string): void;
  /** Made here: laid on the paper to be written in. */
  made(path: string): void;
  /** Another repo chosen. */
  repo(name: string): void;
  /** `path`'s paper, open already, in front. */
  take(path: string): void;
  /** What puts `path`'s paper away, while it is open. */
  close(path: string): (() => void) | null;
}
/** How long a shut folder waits under a line being carried before it opens, to be gone into. */
const SPRING = 650;
const HOLD = 'why.forge.folders';

export class FileIndex {
  readonly element: HTMLElement;
  /** The files held open, and which is in front: strokes at the cover's foot. */
  readonly strokes: Strokes;
  private readonly name = h('button', {type: 'button', class: 'index-name', 'aria-haspopup': 'menu', 'aria-expanded': 'false'}) as HTMLButtonElement;
  private readonly list = h('div', {class: 'files', role: 'list'});
  private readonly said = h('p', {class: 'index-said', role: 'alert', hidden: ''});
  private repo: string | null = null;
  private current: string | null = null;
  private drawn = 0;
  /** What stands changed since the last commit: what can be put back. */
  private changed = new Map<string, 'added' | 'modified'>();
  private open = new Set<string>();
  private carried: string | null = null;
  private later = 0;
  /** A line is under the pointer, pressed: it is not drawn anew before it is let go (or taken up, which ends the press). */
  private pressed = false;
  private readonly offChange: () => void;
  private readonly ways: Ways;
  private readonly make: HTMLElement;

  constructor(ways: Ways) {
    this.ways = ways;
    this.strokes = strokes(t('Open files'), {take: ways.take, line: (path) => this.at(path)?.parentElement, close: (path) => ways.close(path)?.()});
    this.make = newLine(t('New file…'), t('Name of the new file'), async (name) => {
      const repo = this.repo;
      if (!repo) return;
      const to = await newFile(repo, '', name);
      this.unfold(split(to)[0]);
      ways.made(to);
    });
    this.element = h('nav', {class: 'place-index', 'aria-label': t('Files')}, this.name, this.list, this.said, this.make);
    arrowKeys(this.element, '.index-row, .index-name');
    this.list.addEventListener('pointerdown', () => {
      this.pressed = true;
      for (const end of ['pointerup', 'pointercancel']) window.addEventListener(end, () => { this.pressed = false; }, {once: true, capture: true});
    });
    this.name.addEventListener('click', () => void chooseRepo(this.name, this.repo, ways.repo, (why) => this.say(why)));
    this.takes(this.name, '', () => {});
    this.element.addEventListener('keydown', (e) => {
      if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft' || e.target instanceof HTMLElement && e.target.isContentEditable) return;
      const line = (e.target as Element).closest<HTMLElement>('.index-line[data-path]');
      if (!line) return;
      const path = line.dataset.path!, dir = line.hasAttribute('data-folder'), open = this.open.has(path);
      if (dir && open === (e.key === 'ArrowLeft')) { e.preventDefault(); e.stopImmediatePropagation(); void this.turn(path); return; }
      if (e.key === 'ArrowLeft' && split(path)[0]) { e.preventDefault(); e.stopImmediatePropagation(); this.at(split(path)[0])?.focus(); }
    }, true);
    this.offChange = onChange((c) => { if (c.repo === this.repo) this.soon(c.what === 'repo' || c.what === 'removed' || !this.knows(c.path)); });
  }

  drop() { this.offChange(); clearTimeout(this.later); }

  /** The repo whose files these are; with none at all, the first is made here. */
  show(repo: string | null) {
    if (this.repo === repo && repo) return;
    this.repo = repo;
    this.changed.clear();
    try { this.open = new Set((JSON.parse(localStorage.getItem(HOLD) ?? '{}') as Record<string, string[]>)[repo ?? ''] ?? []); } catch { this.open = new Set(); }
    this.name.replaceChildren(h('span', {class: 'index-word'}, repo ?? ''), mark('down'));
    this.name.hidden = this.make.hidden = !repo;
    this.list.replaceChildren(...(repo ? [] : [newLine(t('New repo…'), t('Name of the new repo'), async (name) => { await makeRepo(name); this.ways.repo(name); })]));
    if (repo) void this.draw();
  }
  renamed(from: string, to: string) {
    if (this.repo !== from) return;
    const {current} = this;
    this.repo = null;
    this.show(to);
    this.mark(current);
  }

  /** The file on the paper. */
  mark(path: string | null) {
    this.current = path;
    if (path && split(path)[0].split('/').some((_, i, all) => !this.open.has(all.slice(0, i + 1).join('/'))) && split(path)[0]) { this.unfold(split(path)[0]); void this.draw(); }
    for (const line of this.list.querySelectorAll<HTMLElement>('.index-line[data-path]'))
      line.querySelector('.index-row')?.setAttribute('aria-current', String(line.dataset.path === path));
  }

  private at = (path: string) => this.list.querySelector<HTMLElement>(`.index-line[data-path="${CSS.escape(path)}"] > .index-row`);
  private knows = (path: string) => !!this.at(path);
  private unfold(folder: string) {
    for (let at = folder; at; at = split(at)[0]) this.open.add(at);
    this.keep();
  }
  private keep() {
    try {
      const all = JSON.parse(localStorage.getItem(HOLD) ?? '{}') as Record<string, string[]>;
      if (this.open.size) all[this.repo ?? ''] = [...this.open]; else delete all[this.repo ?? ''];
      localStorage.setItem(HOLD, JSON.stringify(all));
    } catch { /* open while the app is */ }
  }
  private say(why: string) { this.said.textContent = why; this.said.hidden = !why; }
  /** Something of the repo changed: read again once the hand is off what it would draw over. */
  private soon(shape: boolean) {
    clearTimeout(this.later);
    this.later = window.setTimeout(() => {
      if (this.pressed || this.element.querySelector('.name-in, [aria-haspopup][aria-expanded="true"], .carried')) { this.soon(shape); return; }
      if (shape) void this.draw(); else void this.compare();
    }, shape ? 80 : 1200);
  }
  private async compare() {
    const {repo} = this;
    if (!repo) return;
    const c = await changes(repo).catch(() => null);
    if (repo !== this.repo) return;
    this.changed = new Map(c?.connected ? c.folders.flatMap((f) => f.files).flatMap((f) => (f.status === 'removed' ? [] : [[f.path, f.status === 'added' ? 'added' : 'modified'] as const])) : []);
    this.sign();
  }
  /** What is not committed yet, signed at the lines' end: a file one made, one written in, a shut folder with either. */
  private sign() {
    for (const line of this.list.querySelectorAll<HTMLElement>('.index-line[data-path]')) {
      const path = line.dataset.path!, shut = line.hasAttribute('data-folder') && !this.open.has(path);
      const is = this.changed.get(path) ?? (shut && [...this.changed.keys()].some((p) => p.startsWith(`${path}/`)) ? 'modified' : null);
      line.querySelector('.index-sign')?.remove();
      const key = line.querySelector('.index-row');
      if (!is) { key?.removeAttribute('aria-description'); continue; }
      line.append(h('span', {class: 'index-sign', 'aria-hidden': 'true'}, is === 'added' ? '+' : '±'));
      key?.setAttribute('aria-description', is === 'added' ? t('New, not committed yet') : t('Changed, not committed yet'));
    }
  }

  private async draw() {
    const {repo} = this, mine = ++this.drawn;
    if (!repo) return;
    const read = async (folder: string): Promise<HTMLElement[]> => (await Promise.all((await shownTree(repo, folder)).map(async (e) => {
      const path = joined(folder, e.name), line = this.line(repo, path, e);
      return e.kind === 'dir' && this.open.has(path) ? [line, ...await read(path).catch(() => [])] : [line];
    }))).flat();
    let lines: HTMLElement[];
    try { lines = await read(''); } catch (e) { if (mine === this.drawn) this.say(errorText(e)); return; }
    if (mine !== this.drawn || repo !== this.repo) return;
    // Pressed or carried meanwhile, a line stays under the hand.
    if (this.pressed || this.list.querySelector('.carried')) { this.soon(true); return; }
    this.say('');
    const held = (document.activeElement as HTMLElement | null)?.closest<HTMLElement>('.files .index-line')?.dataset.path;
    this.place(lines);
    this.mark(this.current);
    this.sign();
    if (held !== undefined) this.at(held)?.focus({preventScroll: true});
    void this.compare();
  }

  /** The lines now, in order. One that says the same stays in the page, under the hand and with the keyboard on it. */
  private place(lines: HTMLElement[]) {
    const is = (line: HTMLElement) => [line.dataset.path, line.dataset.folder, line.querySelector('.index-row')?.getAttribute('aria-expanded')].join('\n');
    const old = new Map([...this.list.querySelectorAll<HTMLElement>('.index-line[data-path]')].filter((l) => l.querySelector('.index-row')).map((l) => [is(l), l]));
    const now = lines.map((line) => old.get(is(line)) ?? line), kept = new Set<Element>(now);
    // What was just taken away still says so, where its line stood.
    const gone = this.list.querySelector('.index-line.gone');
    for (const line of [...this.list.children]) if (line !== gone && !kept.has(line)) line.remove();
    let at = this.list.firstElementChild;
    for (const line of now) {
      if (at === gone) at = at?.nextElementSibling ?? null;
      if (at === line) at = at.nextElementSibling; else this.list.insertBefore(line, at);
    }
  }

  private line(repo: string, path: string, e: Entry): HTMLElement {
    const it: IndexLine = indexLine(e.kind === 'dir' ? `${e.name}/` : shownName(path).split('/').at(-1)!, {ending: e.kind !== 'dir', current: path === this.current,
      go: () => (e.kind === 'dir' ? this.turn(path) : this.ways.open(path)), more: () => this.more(repo, path, e, it)});
    const {element, key} = it;
    element.setAttribute('role', 'listitem');
    element.dataset.path = path;
    element.dataset.name = path;
    element.style.setProperty('--deep', String(path.split('/').length - 1));
    if (e.kind === 'dir') {
      element.dataset.folder = '';
      key.removeAttribute('aria-current');
      key.setAttribute('aria-expanded', String(this.open.has(path)));
      this.takes(element, path, () => { if (!this.open.has(path)) void this.turn(path); });
    }
    this.carries(element, path);
    return element;
  }

  /** A folder opened or shut. */
  private async turn(path: string) {
    if (this.open.has(path)) for (const at of [...this.open]) { if (at === path || at.startsWith(`${path}/`)) this.open.delete(at); }
    else this.open.add(path);
    this.keep();
    await this.draw();
    this.at(path)?.focus({preventScroll: true});
  }

  private more(repo: string, path: string, e: Entry, it: IndexLine): MenuLine[] {
    const close = this.ways.close(path);
    return [
      ...(close ? [{word: t('Close'), deed: 'close', go: close}] : []),
      ...(e.kind === 'dir' ? [{word: t('New file…'), deed: 'new-file', go: () => void this.makeIn(repo, path)}] : []),
      {word: t('Rename'), deed: 'rename', go: () => it.rename(t('New name'), (written) => this.move(repo, path, written.replace(/\/+$/, '').includes('/') ? written : joined(split(path)[0], written.replace(/\/+$/, ''))))},
      ...(this.changed.has(path) ? [{word: t('Put back'), deed: 'put-back', go: () => void this.revert(repo, path, it)}] : []),
      {word: t('Delete'), deed: 'delete', apart: true, go: () => void this.remove(repo, path, e.kind === 'dir', it)},
    ];
  }
  private async makeIn(repo: string, folder: string) {
    if (!this.open.has(folder)) await this.turn(folder);
    const after = this.at(folder)?.parentElement;
    if (!after) return;
    const line = h('div', {class: 'index-line', style: `--deep:${folder.split('/').length}`});
    const why = h('p', {class: 'name-taken', role: 'alert'});
    const back = () => { line.remove(); why.remove(); this.at(folder)?.focus({preventScroll: true}); };
    const field = nameIn('', {label: t('Name of the new file'), back, refused: (reason) => { why.textContent = reason ?? ''; if (reason) line.after(why); else why.remove(); },
      keep: async (name) => { const to = await newFile(repo, folder, name); line.remove(); this.ways.made(to); }});
    line.append(field);
    after.after(line);
    writeName(field);
  }
  private async move(repo: string, from: string, written: string) {
    const to = await freePath(repo, written, from);
    if (to === from) return;
    await moveFile(repo, from, to);
    for (const at of [...this.open]) if (at === from || at.startsWith(`${from}/`)) { this.open.delete(at); this.open.add(to + at.slice(from.length)); }
    this.unfold(split(to)[0]);
    if (this.current === from) this.current = to;
    else if (this.current?.startsWith(`${from}/`)) this.current = to + this.current.slice(from.length);
    await this.draw();
    this.at(to)?.focus({preventScroll: true});
  }

  /** Gone at once; where its line stood, the way back. */
  private async remove(repo: string, path: string, dir: boolean, it: IndexLine) {
    try {
      const {current} = this, back = await takeAway(repo, path, dir);
      for (const line of this.list.querySelectorAll<HTMLElement>('.index-line[data-path]')) if (line.dataset.path!.startsWith(`${path}/`)) line.remove();
      const line = h('div', {class: 'index-line gone', style: it.element.style.cssText});
      const said = undone(async () => { await back(); line.remove(); await this.draw(); if (current === path) this.ways.open(path); else this.at(path)?.focus({preventScroll: true}); }, () => line.remove());
      line.append(said);
      it.element.replaceWith(line);
      toUndo(said);
    } catch (e) { this.say(errorText(e)); }
  }
  /** As it was at the last commit; what was written since comes back as easily. */
  private async revert(repo: string, path: string, it: IndexLine) {
    try {
      const was = await store.bytes(repo, path);
      await putBack(repo, path);
      this.changed.delete(path);
      this.sign();
      const said = undone(async () => { await store.put(repo, path, was); said.replaceWith(it.key); this.soon(true); }, () => { if (said.isConnected) said.replaceWith(it.key); }, t('Put back'));
      if (it.key.isConnected) { it.key.replaceWith(said); toUndo(said); }
    } catch (e) { this.say(errorText(e)); }
  }

  /** A line taken by the pointer and carried to a folder, or to the repo's own name. */
  private carries(line: HTMLElement, path: string) {
    line.draggable = true;
    line.addEventListener('dragstart', (e) => {
      if ((e.target as HTMLElement).closest('.name-in')) return;
      this.carried = path;
      e.dataTransfer?.setData('text/plain', path);
      if (e.dataTransfer) e.dataTransfer.effectAllowed = 'move';
      line.classList.add('carried');
    });
    line.addEventListener('dragend', () => { line.classList.remove('carried'); this.carried = null; });
  }
  private takes(line: HTMLElement, folder: string, open: () => void) {
    let spring = 0;
    // Not into itself or what is in it, nor where it is already.
    const fits = () => this.carried !== null && folder !== this.carried && !folder.startsWith(`${this.carried}/`) && split(this.carried)[0] !== folder;
    const off = () => { clearTimeout(spring); spring = 0; line.classList.remove('taking'); };
    line.addEventListener('dragover', (e) => {
      if (!fits()) return;
      e.preventDefault();
      line.classList.add('taking');
      spring ||= window.setTimeout(open, SPRING);
    });
    line.addEventListener('dragleave', (e) => { if (!line.contains(e.relatedTarget as Node | null)) off(); });
    line.addEventListener('drop', (e) => {
      const {repo, carried} = this, ok = fits();
      off();
      if (!ok || !repo || carried === null) return;
      e.preventDefault();
      this.say('');
      this.carried = null;
      this.list.querySelector('.carried')?.classList.remove('carried');
      void this.move(repo, carried, joined(folder, split(carried)[1])).catch((err: unknown) => this.say(errorText(err)));
    });
  }
}
