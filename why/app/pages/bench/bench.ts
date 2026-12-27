import {agentCards} from '../kit/agent-cards.ts';
import {h} from '../../ui/dom.ts';
import {t} from '../../../text/i18n.ts';
import {mark, paneMark} from '../../ui/icons.ts';
import {Box} from './box.ts';
import {Pane, paneWord, pluginArea} from '../kit/pane.ts';
import type {Writing} from '../kit/context.ts';
import {Reference} from './search/reference.ts';
import {Screen, type Rises} from './screen.ts';
import {sessionIfAny, type TerminalSide} from './prompt/sessions.ts';
import {sessionFor} from './prompt/session.ts';
import {Rows} from './prompt/rows.ts';

// The workbench Forge and Git share, put together from its parts. On Git: the page's own content in the large center
// (3/4) and the narrow right pane (1/4, pane.ts) with the plugin area at its top, what the center refers to
// (reference.ts, under the search box that sits over the pane), and what was done in the repo, a big row each
// (rows.ts), at its foot a conversation's word; the box stands at the center's foot (box.ts) and becomes the Prompt's
// screen over the center while it is in use (screen.ts). On Forge (a desk): the whole page is the desk under the
// band's keys (>_, the page's own, the search); the Prompt is a terminal, one piece the page lays on the desk
// (`terminal`), what it printed and under it the line one types at; there is no pane (what was run is read in the
// terminal, and from the search's Output).

export interface Bench {
  element: HTMLElement;
  reference: Reference;
  /** The repo the prompt and the reference work on; null for none (the Prompt's place is then left empty). */
  setRepo(name: string | null): void;
  /** Back on screen after another page: the Prompt is home again unless its box still has the keyboard. */
  settle(): void;
  /** On a desk (Forge's): the Prompt as a terminal, for the page to lay on the desk: what it printed and, under it,
   * the line one types at, its start saying what that line does (the shell's prompt, TODO). Null on any other bench. */
  terminal: HTMLElement | null;
  readonly terminalSide: TerminalSide;
  terminalInput(): HTMLTextAreaElement;
  pickTerminal(side: TerminalSide): void;
  rememberTerminal(): void;
  restoreTerminal(): void;
  drop(): void;
  /** The Prompt's line taken to run, the keyboard in it (an ended Prompt started again): the band's >_, Ctrl+`. */
  toPrompt(): void;
  /** Show the existing shell and focus its line without starting or restarting a session. */
  showPrompt(): void;
  find(): void;
  /** On a desk: the band's tools on the top line (>_, the search), the page's own put among them; null elsewhere. */
  tools: HTMLElement | null;
}

let benches = 0;
/** Whether `el` is laid out on the page (not in a page put away, nor out of the document). */
const onScreen = (el: HTMLElement) => el.isConnected && el.getClientRects().length > 0;

/** Each repo's rows, one for every bench: the pane on screen holds them (only one bench is on screen at a time). */
const repoRows = new Map<string, Rows>();
function rowsOf(repo: string): Rows {
  let r = repoRows.get(repo);
  if (!r) repoRows.set(repo, r = new Rows(t('Prompt'), sessionFor(repo)));
  return r;
}

/** A letter typed with no Ctrl, Alt or ⌘ (a space is a button's), or the start of a conversion. */
const letter = (e: KeyboardEvent) =>
  !e.ctrlKey && !e.metaKey && !e.altKey && (e.key.length === 1 && e.key !== ' ' || e.key === 'Process');

/**
 * Typed with the keyboard on nothing to write in (the rail just pressed to come here, the box let go of with
 * Escape): the letters go into the box, where things here are written, never into nothing. A space or Enter on a
 * button is that button's; a field, a menu, a card or File out keep theirs.
 */
/** Whether the keyboard is in something written in (a field, a box of lines, a text made editable). */
function writing(): boolean {
  const at = document.activeElement as HTMLElement | null;
  return !!at && (at.isContentEditable || at.matches('input, textarea, select'));
}

function intoBox(box: Box) {
  const writes = writing();
  // Something out over the page says so on what brought it out (its ⌄, the person's face, File): open, it is that one's.
  const over = document.querySelector('[aria-expanded="true"]:not(.pane-toggle), .look, .tree.open');
  if (!writes && !over && !box.prompt.disabled) box.prompt.focus();
}

/**
 * The keys an editor's hands already know, wherever this bench is on screen (Ctrl, or ⌘ on a Mac, held with them):
 * K or P (or Shift+F) to the search (`onBand`: it lies on the band, not the pane), ` to the prompt box, G to the box editing the file in front, B to put the right pane away or bring it back.
 */
function editorKey(event: KeyboardEvent, box: Box, pane: Pane | null, find: () => void, take: () => void, searchable: boolean) {
  const k = event.key.toLowerCase();
  if (searchable && ((k === 'k' || k === 'p') && !event.shiftKey || (k === 'f' && event.shiftKey))) {
    event.preventDefault();
    // The search on the band is always there (a desk has no pane); the pane's is brought out with it.
    if (!pane || pane.shown || pane.narrow) find(); else { pane.set(true); requestAnimationFrame(find); }
    return;
  }
  if (event.key === '`' && !box.prompt.disabled) { take(); event.preventDefault(); return; }
  if (k === 'g' && !event.shiftKey && box.edit()) { event.preventDefault(); return; }
  if (pane && k === 'b' && !event.shiftKey) { event.preventDefault(); pane.set(!pane.shown); }
}

/** The Prompt's own box, its head, and where it is kept while it is not up (out of sight: the pane has its rows). */
function promptBox() {
  // Named for what one does there: type at the prompt of the repo's sh. Up as a screen, a lamp at its head is lit
  // while its shell runs (styles.css).
  // Up, its × puts it back as Escape does (box.ts), the way down it came up.
  const termHead = h('div', {class: 'term-head'}, h('h2', {}, 'Prompt'), h('span', {class: 'lamp', 'aria-hidden': 'true'}),
    h('button', {type: 'button', class: 'term-shut', tabindex: '-1', 'aria-label': t('Close Prompt'), 'aria-keyshortcuts': 'Escape'}, mark('close')));
  const term = h('section', {class: 'term-box', 'aria-label': 'Prompt'}, termHead);
  const termHome = h('div', {class: 'term-home'}, term);
  return {termHead, term, termHome};
}

/**
 * The Prompt as a terminal on a desk (`terminal`: what it printed, the box's line under it): always up, a piece of the
 * desk as a file's sheet is, never a line that rises (before: a line at the center's foot, what it printed standing on
 * it while it was in use and put away after).
 */
function standOf(terminal: HTMLElement, box: Box): Rises {
  const stand: Rises = {up: true, raise() {}, lower() {}};
  box.screen = stand;
  // Pressed anywhere on what it printed (not on something to press there, nor ending a selection): the keyboard in
  // its line, as a terminal pressed takes it. (What had the keyboard as the press began is where it goes back to: the
  // press itself takes it from there before the line has it.)
  let from: HTMLElement | null = null;
  terminal.addEventListener('pointerdown', () => {
    const had = document.activeElement as HTMLElement | null;
    from = had && had !== document.body && !terminal.contains(had) ? had : null;
  }, true);
  terminal.addEventListener('click', (event) => {
    const on = event.target as Element;
    if (box.dock.contains(on) || on.closest('button, a') || getSelection()?.toString() || box.prompt.disabled) return;
    box.take(from);
  });
  return stand;
}

/** The screen the box becomes while the Prompt is up (screen.ts), at the top of its dock: `term` comes up into it
 * from `home`. */
function screenOf(work: HTMLElement, box: Box, term: HTMLElement, home: HTMLElement): {screen: Screen; element: HTMLElement} {
  // The screen's glass, a layer of its own under its words (styles.css): what runs out of the pill and rises.
  const glass = h('span', {class: 'glass', 'aria-hidden': 'true'});
  const slot = h('div', {class: 'term-slot'});
  const element = h('div', {class: 'screen'}, glass, slot, box.form);
  box.dock.prepend(element);
  const screen = new Screen({work, screen: element, glass, slot, term, home, form: box.form, chip: box.chip, line: box.line,
    changed: (state) => box.screenChanged(state)});
  box.screen = screen;
  return {screen, element};
}

/**
 * On a desk, what the band's search finds is a sheet dropped under the band across the center (styles: forge-band.css):
 * measured, it knows the center's width and where the search box stands in it (the words searched for at its head are
 * the search's own: reference.ts).
 */
function dropSheet(work: HTMLElement, center: HTMLElement, search: HTMLElement) {
  new ResizeObserver(() => {
    work.style.setProperty('--center-w', `${center.clientWidth}px`);
    work.style.setProperty('--center-h', `${center.clientHeight}px`);
    work.style.setProperty('--search-x', `${search.getBoundingClientRect().left - center.getBoundingClientRect().left}px`);
  }).observe(center);
}

/**
 * Measured, not queried (a box queried for its width would make a layer the search could not rise out of): the
 * bench's width, for what is laid out from it (the pane's W, which the search box and what opens under it take);
 * the search's room above the box, so the Prompt brought up over the center is never under it (issue #20); the
 * pane's Prompt level with the foot of the rail's Inbox, one line across the page; Run's width, for the line.
 */
function measured(work: HTMLElement, side: HTMLElement, screen: HTMLElement, box: Box, reference: Reference) {
  const roomy = new ResizeObserver(() => {
    work.style.setProperty('--bench-w', `${work.clientWidth}px`);
    work.style.setProperty('--search-room', `${Math.max(0, box.dock.getBoundingClientRect().top - reference.search.getBoundingClientRect().bottom - 8)}px`);
    const inbox = document.getElementById('purpose-inbox');
    const at = inbox && side.isConnected ? inbox.getBoundingClientRect().bottom - side.getBoundingClientRect().top : 0;
    if (at > 0) side.style.setProperty('--prompt-at', `${at}px`);
    screen.style.setProperty('--run-w', `${box.runIt.offsetWidth}px`);
  });
  roomy.observe(box.dock);
  roomy.observe(work);
}

/** A bench put together round `main`, a page's content (Forge's, Git's): its box, the Prompt, the right pane, the keys. */
export function bench(parts: {strip?: HTMLElement; main: HTMLElement; reveal(path: string, line?: number, write?: Writing): void;
  /** A conversation's word in the pane pressed: open it in Inbox. */
  word?(address: string): void;
  /** A line of the box's own in the Prompt pressed: the issue it wrote (its file, in `repo`), or Home's TODO. */
  went(repo: string, to: {issue: string} | {file: string} | 'todo'): void;
  /** A page read and pressed rather than written in (Git): its box at the foot stands back until it is asked for
   * (Ctrl+`, the pointer resting at the foot), and back again once the Prompt is done with, never over a button. */
  back?: boolean;
  /** Issues keeps its repo band plain; its reference readers still open from the pane. */
  plainBand?: boolean;
  /** No pane beside the page (Git: all desk, as Forge is): the band has the tools a desk's has (>_ and the search,
   * what it finds dropping as sheets under the band), and the Prompt stays at the foot, come up when asked for. */
  paneless?: boolean;
  /** A desk (Forge's): the box at the center's foot is the Prompt's own last line, and what the Prompt printed
   * stands on it while it is up (`terminal`: one box, a line tall at rest), over the desk's foot. */
  desk?: boolean;
  /** On a desk: the terminal put away, back to the piece in the hand before it; false if it is not in the hand. */
  termAway?(): boolean;
  /** The desk reveals its terminal overlay before the existing box takes focus. */
  promptVisible?(): boolean;
  revealPrompt?(): void;
  /** On a desk: a file's box laid without taking the person's hand; the camera over these boxes (none: the one in hand). */
  place?(path: string): boolean;
  frame?(keys: string[]): void;
  /** On a desk: the Agent's own terminal laid as a box of `repo`'s desk. */
  besideTerm?(repo: string, element: HTMLElement): void}): Bench {
  const center = h('div', {class: 'center'}, parts.main);
  const sideId = `side-${++benches}`;
  const none = h('div', {class: 'pane-rows'});
  // The pane's room: the rows.
  const room = h('div', {class: 'pane-room'}, none);
  /** The repo whose rows this pane holds. */
  let rowsOfRepo: string | null = null;
  /** The rows of `name` (none: nothing) in this pane, taken from another page's if they were there. */
  const showRows = (name: string | null) => {
    rowsOfRepo = name;
    const r = name ? rowsOf(name) : null;
    const next = r?.element ?? none;
    // (A desk has no pane: its rows are left to the page that shows them.)
    if (parts.desk || parts.paneless || next.parentElement === room) return;
    // Never taken from the pane on screen by a page out of sight (one drawing itself late, after it was left).
    if (r && onScreen(r.element) && !onScreen(work)) return;
    room.querySelector(':scope > .pane-rows')?.remove();
    room.append(next);
    r?.shown();
  };
  const side = h('aside', {class: 'side', id: sideId, 'aria-label': t('Plugins and Prompt')}, pluginArea(), room, agentCards((repo, issue) => parts.went(repo, {issue: issue.replace(/^issue\//, '')})), ...(parts.word && !parts.paneless ? [paneWord(parts.word)] : []));
  const toggle = h('button', {type: 'button', class: 'pane-toggle', 'aria-label': t('Right pane'), 'aria-controls': sideId}, paneMark()) as HTMLButtonElement;
  const work = h('div', {class: `${parts.strip ? 'work bench' : 'work bench no-strip'}${parts.desk ? ' desk-bench' : ''}${parts.paneless ? ' band-bench' : ''}${parts.plainBand ? ' plain-band' : ''}`});

  function make(side: TerminalSide) {
    const {termHead, term, termHome} = promptBox();
    const box = new Box({work, main: parts.main, center, term, termHead, side, back: !!parts.back, went: parts.went,
      reveal: (path, line) => parts.reveal(path, line), desk: !!parts.desk,
      flow: (repo: string) => {
        const rows = rowsOf(repo);
        if (!parts.desk) return rows;
        return {note: (head, words, go) => {
          rows.note(head, words, go);
          const session = sessionFor(repo, side);
          session.noted(head, words);
          return session.element.querySelector<HTMLElement>('.term-out') ?? rows.element;
        }, answer: (row) => rows.answer(row)};
      },
      ...(parts.place ? {place: parts.place} : {}), ...(parts.frame ? {frame: parts.frame} : {}),
      ...(parts.besideTerm ? {besideTerm: parts.besideTerm} : {})});
    const sheet = parts.desk ? h('section', {class:'desk-term stand up', 'data-terminal-side':side}, term, box.dock) : null;
    if (sheet) {
      standOf(sheet,box);
      box.dock.prepend(box.form);
      // Fixed mode choices belong to the bench, not its paper/scrollport.
      for(const pop of box.dock.querySelectorAll<HTMLElement>(':scope > .box-modes')) work.append(pop);
    }
    return {box,term,termHome,sheet};
  }

  const left = make('left');
  const {box,term,termHome} = left;
  let right: ReturnType<typeof make> | null = null;
  let sideInHand: TerminalSide = 'left';
  const sideFor = new Map<string,TerminalSide>();
  // Keep each edit field in this tree. Moving it out would lose its undo and selection.
  const terminal = left.sheet ? h('div', {class:'forge-terminal-deck'}, left.sheet) : null;
  const here = () => sideInHand === 'right' && right ? right : left;
  const offsets = new WeakMap<HTMLElement,{top:number; tail:boolean}>();
  const output = () => here().sheet?.querySelector<HTMLElement>('.term-out');
  const rememberTerminal = () => {
    const view=output();
    if(view?.getClientRects().length)offsets.set(view,{top:view.scrollTop,tail:view.scrollHeight-view.clientHeight-view.scrollTop<=1});
  };
  const restoreTerminal = () => {
    const view=output(), where=view&&offsets.get(view);
    if(view?.getClientRects().length&&where) view.scrollTop=where.tail?view.scrollHeight:where.top;
  };
  const pickTerminal = (side: TerminalSide) => {
    if(!terminal || side===sideInHand || !box.repo)return;
    rememberTerminal();
    if(side==='right'&&!right){right=make('right');right.sheet!.hidden=true;terminal.append(right.sheet!);}
    here().sheet!.hidden=true;
    sideInHand=side;sideFor.set(box.repo,side);
    const next=here();
    if(next.box.repo!==box.repo)next.box.setRepo(box.repo);
    next.sheet!.hidden=false;
    restoreTerminal();
  };
  const shown = parts.desk ? null : screenOf(work,box,term,termHome);
  if (shown) center.append(box.dock);
  const screen = shown?.screen ?? null;
  const toPrompt = () => {
    const current=here().box;
    if(!current.repo)return;
    const session=sessionIfAny(current.repo,current.side);
    if(!session?.ended&&current.prompt===document.activeElement&&parts.termAway?.())return;
    if(session?.ended)session.restart();
    showPrompt();
  };
  const showPrompt = () => {
    if (!box.repo) return;
    parts.revealPrompt?.();
    here().box.summon();
  };
  // (A run is read where it ran: the terminal's own output. Before, a line run pressed there was read again under the
  // search box, and the pane said Issue, diff, Output and Agent over its rows: each is in its own place now.)
  const reference = new Reference({reveal: parts.reveal}, {band: !!parts.desk || !!parts.paneless, searchable: !parts.plainBand});
  // A desk's reference is summoned by its place. Other workbenches keep their own reference in the bar.
  const tools = parts.desk || parts.paneless ? h('div', {class: 'band-tools', role: 'group', 'aria-label': t('Tools')}, reference.search) : null;
  // The band's search box says what it is by a lens at its left, as a short box must; what it finds drops as a sheet
  // under the band, over the desk, the words searched for heading it (dropSheet).
  if (tools) { reference.search.querySelector('form')?.prepend(mark('search')); dropSheet(work, center, reference.search); }
  const bar = tools ? h('div', {class: 'bar'}, tools, parts.strip ?? h('span', {class: 'bar-room'}))
    : h('div', {class: 'bar'}, parts.strip ?? h('span', {class: 'bar-room'}), reference.search, ...(parts.plainBand ? [] : [toggle]));
  // (With no pane, word from someone comes up at the page's foot, a sheet of its own.)
  work.append(bar, center, ...(tools ? [] : [side]), ...(parts.paneless && parts.word ? [paneWord(parts.word)] : []));
  const find = () => {
    if (parts.desk) work.classList.add('forge-searching');
    reference.findNow();
  };
  if (parts.desk) bar.addEventListener('focusout', (event) => {
    // Chromium can run the microtask between blur and focus. Keep the bar when going from its field to a result.
    if (event.relatedTarget instanceof Node && bar.contains(event.relatedTarget)) return;
    queueMicrotask(() => { if (!bar.contains(document.activeElement)) work.classList.remove('forge-searching'); });
  });
  const pane = tools ? null : new Pane(work, side, toggle, {fixed: !!parts.plainBand});
  if (shown) measured(work, side, shown.element, box, reference);
  requestAnimationFrame(() => { work.dataset.shown = '1'; });

  const keys = new AbortController();
  document.addEventListener('keydown', (event) => {
    // Only while this bench is on screen, and the page is not held under something over it; never a key a terminal's
    // program reads as it comes (data-raw: every key is its, as at a terminal).
    if (!work.isConnected || work.closest('[hidden]') || document.getElementById('page')?.hasAttribute('inert')) return;
    const at = event.target as Element | null;
    if (event.defaultPrevented || at?.closest?.('[data-raw], .forge-menu')) return;
    // Raw applications keep Escape; outside raw input, it puts the separate Prompt away.
    if (event.key === 'Escape' && !event.isComposing && terminal?.contains(at) && !terminal.querySelector('[data-raw]') &&
      parts.termAway?.()) { event.preventDefault(); return; }
    // On a desk, / on nothing to write in goes to the search on the band, as a page's / does.
    if (tools && event.key === '/' && letter(event) && !writing()) { event.preventDefault(); find(); }
    else if (letter(event) && (!parts.desk || parts.promptVisible?.())) intoBox(here().box);
    else if ((event.ctrlKey || event.metaKey) && !event.altKey && !event.isComposing) editorKey(event, here().box, pane, find, parts.desk ? toPrompt : () => { box.summon(); }, !parts.plainBand);
  }, {signal:keys.signal});

  // Come on screen (its page come to, the pan to it begun), the pane takes its rows back from the page left.
  new ResizeObserver(() => { if (onScreen(room)) showRows(rowsOfRepo); }).observe(room);
  const setRepo = (name: string | null) => {
    showRows(name);
    if (name === box.repo && name) { here().box.attach(); return; }
    rememberTerminal();
    reference.setRepo(name);
    box.setRepo(name);
    right?.box.setRepo(null);
    if(terminal) {
      if(right)right.sheet!.hidden=true;
      sideInHand='left';left.sheet!.hidden=false;
      if(name)pickTerminal(sideFor.get(name)??'left');
    }
  };
  setRepo(null);
  // A page taken off the screen loses its focus without a focusout, so the Prompt may still be up.
  const settle = () => {
    showRows(rowsOfRepo ?? box.repo);
    here().box.attach();
    here().box.room();
    restoreTerminal();
    reference.resume();
    if (screen && screen.state !== 'rest' && !box.dock.contains(document.activeElement)) screen.drop();
  };
  return {element: work, reference, setRepo, settle, terminal, tools, toPrompt, showPrompt,find,
    get terminalSide(){return sideInHand;}, terminalInput:()=>here().box.prompt,pickTerminal,rememberTerminal,restoreTerminal,
    drop:()=>{keys.abort();box.drop();right?.box.drop();}};
}
