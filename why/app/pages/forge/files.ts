import {arrowKeys, h} from '../../ui/dom.ts';
import {mark} from '../../ui/icons.ts';
import {t} from '../../../text/i18n.ts';
import {errorText} from '../../../api/errors.ts';
import {onChange, shownTree, store, type Entry} from '../../../repo/repos.ts';
import {changes, putBack} from '../../../repo/history.ts';
import {shownName} from '../../../repo/issues.ts';
import {bring, remoteOnly} from '../../../shipto/lifecycle.ts';
import {makeRepo} from '../home/repos.ts';
import {freePath, joined, moveFile, split, takeAway} from '../kit/file-deeds.ts';
import {indexLine, newLine, type IndexLine} from '../kit/index-line.ts';
import {openMenu, type MenuLine} from '../kit/menu.ts';
import {nameIn, writeName} from '../kit/name-in.ts';
import {toUndo, undone} from '../kit/undone.ts';

// The index on Forge's cover: the repo's name, which chooses among them all, and its files as a listing has them. A
// folder opens where it stands, its files a step in; a file is laid on the paper. What is made, named, moved and taken
// away is done on the line itself.

interface Ways {
  open(path: string): void;
  /** Made here: laid on the paper to be written in. */
  made(path: string): void;
  /** Another repo chosen. */
  repo(name: string): void;
  /** What puts `path`'s paper away, while it is open. */
  close(path: string): (() => void) | null;
}
/** How long a shut folder waits under a line being carried before it opens, to be gone into. */
const SPRING = 650;
const HOLD = 'why.forge.folders';

export class FileIndex {
  readonly element: HTMLElement;
  /** The files held open, and which is in front: strokes at the cover's foot. */
  readonly strokes = h('div', {class: 'index-strokes', role: 'group', 'aria-label': t('Open files')});
  private readonly name = h('button', {type: 'button', class: 'index-name', 'aria-haspopup': 'menu', 'aria-expanded': 'false'}) as HTMLButtonElement;
  private readonly list = h('div', {class: 'files', role: 'list'});
  private readonly said = h('p', {class: 'index-said', role: 'alert', hidden: ''});
  private repo: string | null = null;
  private current: string | null = null;
  private drawn = 0;
  /** What stands changed since the last commit: what can be put back. */
  private changed = new Set<string>();
  private open = new Set<string>();
  private carried: string | null = null;
  private later = 0;
  private readonly offChange: () => void;
  private readonly ways: Ways;

  constructor(ways: Ways) {
    this.ways = ways;
    const make = newLine(t('New file…'), t('Name of the new file'), async (name) => {
      const repo = this.repo;
      if (!repo) return;
      const to = await freePath(repo, name);
      await store.add(repo, split(to)[0], split(to)[1], '');
      this.unfold(split(to)[0]);
      ways.made(to);
    });
    this.element = h('nav', {class: 'place-index', 'aria-label': t('Files')}, this.name, this.list, this.said, make);
    arrowKeys(this.element, '.index-row, .index-name');
    this.name.addEventListener('click', () => void this.choose());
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

  /** The repo whose files these are; none, only the way to one. */
  show(repo: string | null) {
    if (this.repo === repo) return;
    this.repo = repo;
    this.changed.clear();
    try { this.open = new Set((JSON.parse(localStorage.getItem(HOLD) ?? '{}') as Record<string, string[]>)[repo ?? ''] ?? []); } catch { this.open = new Set(); }
    this.name.replaceChildren(h('span', {}, repo ?? t('Open a repo')), mark('down'));
    this.list.replaceChildren();
    this.element.toggleAttribute('data-none', !repo);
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
      if (this.element.querySelector('.name-in, [aria-expanded="true"], .carried')) { this.soon(shape); return; }
      if (shape) void this.draw(); else void this.compare();
    }, shape ? 80 : 1200);
  }
  private async compare() {
    const {repo} = this;
    if (!repo) return;
    const c = await changes(repo).catch(() => null);
    if (repo === this.repo) this.changed = new Set(c?.connected ? c.folders.flatMap((f) => f.files).filter((f) => f.status !== 'removed').map((f) => f.path) : []);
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
    this.say('');
    const held = (document.activeElement as HTMLElement | null)?.closest<HTMLElement>('.files .index-line')?.dataset.path;
    // What was just taken away still says so, under the line it stood under.
    const gone = this.list.querySelector<HTMLElement>('.index-line.gone'), before = gone?.previousElementSibling as HTMLElement | null;
    this.list.replaceChildren(...lines);
    if (gone) { const by = before && this.at(before.dataset.path ?? '')?.parentElement; if (by) by.after(gone); else this.list.prepend(gone); }
    this.mark(this.current);
    if (held !== undefined) this.at(held)?.focus({preventScroll: true});
    void this.compare();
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
      {word: t('Delete'), deed: 'delete', gone: true, go: () => void this.remove(repo, path, e.kind === 'dir', it)},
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
      keep: async (name) => { const to = await freePath(repo, joined(folder, name)); await store.add(repo, split(to)[0], split(to)[1], ''); line.remove(); this.ways.made(to); }});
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
      void this.move(repo, carried, joined(folder, split(carried)[1])).catch((err: unknown) => this.say(errorText(err)));
    });
  }

  /** The repo's name chooses among them all; the last line makes another, its name written where this one stands. */
  async choose() {
    const names = await store.names().catch((e: unknown) => { this.say(errorText(e)); return null; });
    if (!names) return;
    const away = remoteOnly().filter((r) => !names.includes(r.name)).map((r) => r.name);
    openMenu(this.name, t('Repos'), [
      ...names.map((name) => ({word: name, checked: name === this.repo, go: () => this.ways.repo(name)})),
      ...away.map((name) => ({word: name, checked: false, go: async () => {
        this.say(t('Bringing {name} here…', {name}));
        try { await bring(name); this.say(''); this.ways.repo(name); } catch (e) { this.say(errorText(e)); }
      }})),
      {word: t('New repo…'), deed: 'new-repo', apart: names.length + away.length > 0, go: () => {
        const why = h('p', {class: 'name-taken', role: 'alert'});
        const back = () => { field.replaceWith(this.name); why.remove(); this.name.focus({preventScroll: true}); };
        const field = nameIn('', {label: t('Name of the new repo'), back, refused: (reason) => { why.textContent = reason ?? ''; if (reason) field.after(why); else why.remove(); },
          keep: async (name) => { await makeRepo(name); back(); this.ways.repo(name); }});
        field.classList.add('index-name');
        this.name.replaceWith(field);
        writeName(field);
      }},
    ]);
  }
}
