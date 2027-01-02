import {h} from '../../ui/dom.ts';
import {fieldMoved} from '../../ui/caret.ts';
import {t} from '../../../text/i18n.ts';
import {complete, pathWord, Recall} from '../../../prompt/recall.ts';
import type {Entry} from '../../../api/repo-view.ts';
import {onChange, onRenamed, shownTree} from '../../../repo/repos.ts';
import {Session, sessionFor, terminalFor} from '../prompt/session.ts';
import {sessionIfAny, type Prompt, type TerminalSide} from '../prompt/sessions.ts';

// A repo's Prompt on Forge: the last line of the paper, where one types at the shell, and what it printed, which has
// the paper while the line is in use. Enter runs what is written, Shift+Enter is a new line; ↑ and ↓ walk the lines run
// before, Tab or → at the end completes a path of the repo; the keys a terminal's line has are the same here. A program
// that reads each key as it comes (vi, less) has them all.

/** Choices said after Tab, at most. */
const CHOICES = 24;
/** What is half written stays with the shell it was for, while the app runs. */
const drafts = {left: new Map<string, string>(), right: new Map<string, string>()};
onRenamed((from, to) => {
  for (const lines of Object.values(drafts)) {
    const text = lines.get(from);
    if (text !== undefined) { lines.delete(from); lines.set(to, text); }
  }
});

const plain = (e: KeyboardEvent) => !e.ctrlKey && !e.altKey && !e.metaKey && !e.shiftKey && !e.isComposing;

interface Ways {
  /** The line is taken up: what the shell printed comes onto the paper. */
  taken(): void;
  /** Let go: the file is on the paper again. */
  letGo(): void;
  /** `agent …` written: asked, with how to show the line run. */
  agent(repo: string, question: string, ran: (output: string, status: number) => void): void;
}

export class ShellLine {
  readonly element: HTMLElement;
  readonly input = h('textarea', {class: 'shell-in', rows: '1', 'aria-label': t('Prompt'), spellcheck: 'false', autocapitalize: 'off', enterkeyhint: 'go'}) as HTMLTextAreaElement;
  readonly foot: HTMLElement;
  readonly #screen = h('div', {class: 'shell-screen'});
  readonly #ps = h('span', {class: 'shell-ps', 'aria-hidden': 'true'}, '$');
  readonly #said = h('p', {class: 'shell-said', role: 'status', hidden: ''});
  readonly #walk = new Recall();
  /** The repo's directories as completing reads them, until something changes in it. */
  readonly #listed = new Map<string, Entry[] | Promise<Entry[]>>();
  readonly #offs: (() => void)[] = [];
  readonly #ways: Ways;
  readonly side: TerminalSide;
  #repo: string | null = null;
  #followed: Prompt | null = null;
  #unwatch: (() => void) | null = null;
  /** An `agent` line on its way to being asked: once, however many Enters. */
  #asking = false;

  constructor(side: TerminalSide, ways: Ways) {
    this.side = side;
    this.#ways = ways;
    const form = h('form', {class: 'shell-form'}, this.#ps, this.input);
    form.addEventListener('submit', (e) => { e.preventDefault(); this.#send(); });
    this.foot = h('div', {class: 'shell-foot'}, this.#said, form);
    this.element = h('section', {class: 'shell', 'data-side': side, 'aria-label': t('Prompt')}, this.#screen, this.foot);
    // Pressed anywhere on what it printed (not on something to press there, nor ending a selection), the keyboard is in
    // its line, as a terminal pressed takes it; pressed beside the line, in it.
    this.element.addEventListener('click', (e) => {
      if ((e.target as Element).closest('button, a, textarea') || getSelection()?.toString()) return;
      this.take();
    });
    this.foot.addEventListener('pointerdown', (e) => { if (e.target !== this.input && document.activeElement === this.input) e.preventDefault(); });
    this.#wire();
    this.#offs.push(onChange((c) => { if (c.repo === this.#repo) this.#listed.clear(); }));
  }

  drop() { for (const off of this.#offs) off(); this.#unwatch?.(); }
  get repo() { return this.#repo; }

  /** The repo whose shell this is; none, nothing can be written. */
  set(repo: string | null) {
    if (repo === this.#repo) { this.attach(); return; }
    this.#keep();
    this.#repo = repo;
    this.input.disabled = !repo;
    this.input.value = repo ? drafts[this.side].get(repo) ?? '' : '';
    this.#walk.reset();
    this.#say('');
    this.attach();
    requestAnimationFrame(() => this.#fit());
  }

  /** The shell's own screen, in this paper. */
  attach() {
    const el = this.#repo ? terminalFor(this.#repo, this.side) : null;
    if (el ? el.parentElement !== this.#screen : this.#screen.childElementCount) this.#screen.replaceChildren(...(el ? [el] : []));
    this.#follow();
  }
  /** The keyboard into its line. */
  take() {
    if (this.input.disabled) return;
    this.input.focus({preventScroll: true});
  }
  get session() { return this.#repo ? sessionIfAny(this.#repo, this.side) : undefined; }

  #follow() {
    const s = this.session ?? null;
    if (s !== this.#followed) {
      this.#unwatch?.();
      this.#followed = s;
      this.#unwatch = s?.watch(() => this.#state()) ?? null;
    }
    this.#state();
  }
  #state() {
    const s = this.session ?? null;
    if (s !== this.#followed) { this.#follow(); return; }
    const at = s instanceof Session ? s : null, {foot} = this;
    // Whether a program in front reads each key as it comes: the page's own keys give way to it.
    foot.toggleAttribute('data-raw', !!at?.raw);
    const hushed = !!at?.hushed;
    if (hushed && !foot.hasAttribute('data-hushed') && this.#repo) drafts[this.side].delete(this.#repo);
    foot.toggleAttribute('data-hushed', hushed);
    foot.toggleAttribute('data-running', !!s?.running && s.commandPending);
    // The repo's own name is said over the files: the line says only where in it the shell has gone.
    const ps = s?.promptLine.trim() ?? '', repo = this.#repo ?? '';
    const home = [`/root/${repo}`, `~/${repo}`, repo].find((p) => ps.startsWith(p) && /^[/: ]/.test(ps.slice(p.length)));
    if (ps) this.#ps.textContent = home === undefined ? ps : ps.slice(home.length).replace(/^[/:]/, '').trim() || '$';
    this.#ps.toggleAttribute('data-away', (this.#ps.textContent ?? '').length > 3);
    const last = s?.runs.at(-1)?.line.split('\n')[0]?.trim();
    this.input.placeholder = last || '\u200b';
  }

  #fit() {
    if (!this.input.getClientRects().length) return;
    this.input.style.height = 'auto';
    this.input.style.height = `${this.input.scrollHeight}px`;
  }
  #keep() {
    if (!this.#repo || this.foot.hasAttribute('data-hushed')) return;
    if (this.input.value) drafts[this.side].set(this.#repo, this.input.value); else drafts[this.side].delete(this.#repo);
  }
  #say(text: string) { this.#said.textContent = text; this.#said.hidden = !text; }
  #put(text: string) {
    this.input.value = text;
    this.input.setSelectionRange(text.length, text.length);
    this.#keep();
    this.#say('');
    this.#fit();
    fieldMoved();
  }
  #emptied() {
    this.#say('');
    this.input.value = '';
    this.#keep();
    this.#walk.reset();
    this.#fit();
  }

  #send() {
    const repo = this.#repo, line = this.input.value;
    if (!repo) return;
    const asked = /^\s*agent\s+(\S[\s\S]*)$/.exec(line);
    if (asked) {
      if (this.#asking) return;
      this.#asking = true;
      this.#ways.agent(repo, asked[1].trim(), (output, status) => {
        this.#asking = false;
        if (this.#repo === repo && this.input.value === line) this.#emptied();
        sessionFor(repo, this.side).shown(line.trim(), output, status);
        this.#follow();
      });
      return;
    }
    // Ended: started again, and what was written waits to be sent once it is up.
    if (this.session?.ended) { this.session.restart(); this.#follow(); this.#say(t('Starting up…')); return; }
    const sent = sessionFor(repo, this.side).send(line);
    this.#follow();
    if (!sent) { this.#say(t('Starting up…')); return; }
    this.#emptied();
  }

  #raw(): Session | null { const s = this.session; return s instanceof Session && s.raw ? s : null; }

  #wire() {
    const {input} = this;
    input.addEventListener('focus', () => { this.#follow(); this.#ways.taken(); });
    // What a conversion or a paste gives a program reading keys goes to it whole, and nothing stays in the line.
    input.addEventListener('compositionend', (e) => {
      const s = this.#raw();
      if (s) { s.typeIn(e.data); input.value = ''; }
    });
    input.addEventListener('paste', (e) => {
      const s = this.#raw();
      if (!s) return;
      e.preventDefault();
      s.typeIn(e.clipboardData?.getData('text/plain') ?? '', true);
    });
    input.addEventListener('input', (e) => {
      // Text come without a key for it (a phone's keyboard, a dictation): the program has it, as it came.
      const raw = this.#raw();
      if (raw) { if (!(e as InputEvent).isComposing && input.value) { raw.typeIn(input.value); input.value = ''; } return; }
      this.#fit();
      this.#keep();
      this.#walk.reset();
      this.#say('');
      const w = this.#repo ? pathWord(input.value, input.selectionStart, this.#repo) : null;
      if (w) void this.#list(w.dir);
      // Written to, its shell comes up while the line is still being written.
      if (this.#repo && input.value) { sessionFor(this.#repo, this.side).begin(); this.#follow(); }
    });
    input.addEventListener('keydown', (e) => this.#key(e));
  }

  #key(e: KeyboardEvent) {
    const {input} = this, repo = this.#repo;
    const raw = this.#raw();
    if (raw) { if (!e.isComposing && raw.key(e)) e.preventDefault(); return; }
    if (e.isComposing || e.keyCode === 229 || !repo) return;
    const caret = input.selectionStart === input.selectionEnd, take = () => e.preventDefault();
    if (e.key === 'Escape') { take(); e.stopPropagation(); this.#ways.letGo(); return; }
    if (e.key === 'Tab' && plain(e)) { take(); this.#tab(); return; }
    if (e.key === 'ArrowRight' && plain(e) && caret && input.selectionStart === input.value.length) { if (this.#tab()) take(); return; }
    if ((e.key === 'ArrowUp' || e.key === 'ArrowDown') && plain(e) && caret) {
      const line = this.#walk.arrow(e.key, input.value, input.selectionStart, this.session?.runs.map((r) => r.line) ?? []);
      if (line !== null) { take(); this.#put(line); }
      return;
    }
    if (e.key === 'Enter' && !e.shiftKey && !e.altKey) { take(); this.#send(); return; }
    if (this.#ctrl(e, repo, caret)) take();
  }

  /** A terminal's own keys for its line, as bash's and zsh's have them; true when it was one. */
  #ctrl(e: KeyboardEvent, repo: string, caret: boolean): boolean {
    if (!e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return false;
    const {input} = this, v = input.value, at = input.selectionStart, s = sessionFor(repo, this.side);
    const start = v.lastIndexOf('\n', at - 1) + 1, stop = (v.indexOf('\n', at) + 1 || v.length + 1) - 1;
    const cut = (a: number, b: number) => {
      if (a === b) return;
      input.setRangeText('', a, b, 'start');
      input.dispatchEvent(new Event('input', {bubbles: true}));
    };
    switch (e.key.toLowerCase()) {
      // With nothing chosen (so not a copy) it interrupts what runs; at the prompt, the line written is let go.
      case 'c': if (!caret) return false; if (s.abandon(v)) this.#emptied(); else s.interrupt(); return true;
      case 'z': return s.suspend();
      case 'a': input.setSelectionRange(start, start); return true;
      case 'e': input.setSelectionRange(stop, stop); return true;
      case 'u': cut(start, at); return true;
      case 'w': {
        let a = at;
        while (a > start && /\s/.test(v[a - 1])) a--;
        while (a > start && !/\s/.test(v[a - 1])) a--;
        cut(a, at);
        return true;
      }
      case 'l': return s.clearScreen();
      case 'd': if (!v) s.endOfInput(); else if (caret && at < v.length) cut(at, at + 1); return true;
      default: return false;
    }
  }

  #list(dir: string): Entry[] | Promise<Entry[]> {
    const key = `${this.#repo}\n${dir}`;
    let got = this.#listed.get(key);
    if (!got) {
      const reading: Promise<Entry[]> = shownTree(this.#repo!, dir).catch(() => [] as Entry[]);
      this.#listed.set(key, got = reading);
      void reading.then((e) => { if (this.#listed.get(key) === reading) this.#listed.set(key, e); });
    }
    return got;
  }
  /** The path before the caret completed; false when there is none to complete. */
  #tab(): boolean {
    const {input} = this, at = input.selectionStart;
    const w = this.#repo && at === input.selectionEnd ? pathWord(input.value, at, this.#repo) : null;
    if (!w) return false;
    const fill = (entries: Entry[]) => {
      const c = complete(w.name, entries);
      if (!c) return false;
      if (c.insert) { input.setRangeText(c.insert, at, at, 'end'); this.#keep(); this.#walk.reset(); this.#fit(); }
      this.#say(c.choices.slice(0, CHOICES).join('  ') + (c.choices.length > CHOICES ? '  …' : ''));
      return true;
    };
    const got = this.#list(w.dir);
    if (!(got instanceof Promise)) return fill(got);
    void got.then((entries) => { if (input.selectionStart === at) fill(entries); });
    return true;
  }
}
