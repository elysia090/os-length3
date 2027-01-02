import {h} from '../../ui/dom.ts';
import {mark} from '../../ui/icons.ts';
import {keepNear} from '../../ui/near.ts';
import {wayOut} from '../../ui/way-out.ts';
import {errorText} from '../../../api/errors.ts';
import {t} from '../../../text/i18n.ts';
import {doubled} from './common.ts';

// What can be done with a thing, or what a name chooses among: one slip, the same for every thing. It comes out beside
// what it is about, its first line level with that thing's own line, and takes the keyboard. A line does its one deed
// and the slip is gone; what cannot be put back is asked on the same slip, in the same place.

export interface MenuLine {
  word: string;
  /** Its deed; the slip is gone before it. A deed that shows something else on the slip says so with `stay`. */
  go?: (menu: Menu) => unknown;
  stay?: boolean;
  /** One of a choice: the one in hand is stamped. */
  checked?: boolean;
  /** One of several that can each be on. */
  ticked?: boolean;
  /** Something not seen there. */
  unread?: boolean;
  /** It takes the thing away: red, last, after a line's gap. */
  gone?: boolean;
  /** After a line's gap. */
  apart?: boolean;
  /** Why it cannot be done now. */
  held?: string | null;
  /** What a test or a style calls it by. */
  deed?: string;
}
export interface Asked {
  says: string[];
  verb: string;
  act: () => unknown;
  /** The deed takes something away (the usual ask). */
  gone?: boolean;
  /** Something else that can be done instead. */
  other?: {verb: string; act: () => unknown};
}
export interface Menu {
  readonly element: HTMLElement;
  close(back?: boolean): void;
  show(lines: readonly MenuLine[]): void;
  ask(asked: Asked): void;
  /** Something of the thing's own on the slip, in the lines' place. */
  hold(label: string, nodes: Node[], focus?: HTMLElement | null): void;
  /** Why it did not go through, under what is on the slip. */
  say(why: string): void;
}
type Point = {x: number; y: number};

let out: Menu | null = null;
/** The slip that is out is put away. */
export const closeMenu = () => out?.close();
keepNear(() => out?.element ?? null, 8);

const W = 216, CELL = 24, FIRST = 41;
/** Where a slip stands: under a place's name, beside a line of the index, after the thing's own key, or under the hand. */
function placeOf(at: HTMLElement | Point, menu: HTMLElement): Point {
  const wide = menu.offsetWidth || W, tall = menu.offsetHeight;
  let x: number, y: number;
  if (at instanceof HTMLElement) {
    const line = at.getBoundingClientRect(), index = at.closest('.place-index')?.getBoundingClientRect();
    // The words of a line stand seventeen pixels under its top, and a menu's first line does
    // forty-one under its own: its edges fall between the lines it lies on, and cut none of them in half.
    const words = line.top + (line.height > CELL + 8 ? Math.max(0, line.height / 2 - CELL / 2) : 0) + 17;
    y = words - FIRST;
    const key = at.querySelector('.more-key')?.getBoundingClientRect();
    if (at.closest('.index-name')) { x = innerWidth < 760 ? line.left : line.right - wide; y = line.bottom + 6; }
    else if (index && innerWidth >= 760) x = index.right;
    else if (key?.width && key.right + 8 + wide < (at.closest('.place-frame')?.getBoundingClientRect().right ?? innerWidth) - 12) x = key.right + 8;
    else {
      // Without the room for that, at the right edge of the paper it lies on.
      const paper = at.closest('.slip, .place-paper, .talk-page')?.getBoundingClientRect(), frame = at.closest('.place-frame')?.getBoundingClientRect();
      const right = paper ? paper.right : frame ? Math.min(line.right + CELL, frame.right - 12) : innerWidth - 12;
      x = Math.min(right - wide, Math.max(line.right + 12, right - wide));
      if (x < line.left + 24 && line.bottom + tall < innerHeight) y = line.bottom + 4;
    }
  } else { x = at.x + 5; y = at.y - FIRST + 5; }
  return {x: Math.max(8, Math.min(x, innerWidth - wide - 12)), y: Math.max(8, Math.min(y, innerHeight - tall - 12))};
}

export function openMenu(at: HTMLElement | Point, label: string, lines: readonly MenuLine[],
  {key = at instanceof HTMLElement ? at : null, closed}: {key?: HTMLElement | null; closed?: () => void} = {}): Menu {
  out?.close();
  const before = document.activeElement;
  const listening = new AbortController(), {signal} = listening;
  const element = h('div', {class: 'menu', role: 'menu', 'aria-label': label, tabindex: '-1'});
  const place = () => {
    const {x, y} = placeOf(at, element);
    element.style.left = `${Math.round(x)}px`;
    element.style.top = `${Math.round(y)}px`;
  };
  const rows = () => [...element.querySelectorAll<HTMLButtonElement>('button:not(:disabled)')];
  const menu: Menu = {
    element,
    close(back = false) {
      if (signal.aborted) return;
      listening.abort();
      element.remove();
      if (out === menu) out = null;
      key?.setAttribute('aria-expanded', 'false');
      // To where the keyboard was, if that was on the thing itself; else to its key.
      const to = key?.isConnected && !(before !== document.body && at instanceof HTMLElement && at.contains(before)) ? key : before;
      if (back && to instanceof HTMLElement && to.isConnected && !to.closest('[hidden], [inert]')) to.focus({preventScroll: true});
      closed?.();
    },
    hold(name, nodes, focus) {
      element.setAttribute('role', 'group');
      element.setAttribute('aria-label', name);
      element.replaceChildren(...nodes);
      place();
      (focus ?? element).focus({preventScroll: true});
    },
    say(why) {
      element.querySelector(':scope > .menu-said.error')?.remove();
      if (why) element.append(h('p', {class: 'menu-said error', role: 'alert'}, why));
      place();
    },
    show(next) {
      element.setAttribute('role', 'menu');
      element.setAttribute('aria-label', label);
      element.replaceChildren(...next.map((line) => {
        const choice = line.checked !== undefined;
        const b = h('button', {type: 'button', tabindex: '-1', role: choice ? 'menuitemradio' : line.ticked !== undefined ? 'menuitemcheckbox' : 'menuitem',
          class: `menu-line${line.gone ? ' gone apart' : line.apart ? ' apart' : ''}`, ...(choice || line.ticked !== undefined ? {'aria-checked': String(line.checked ?? line.ticked)} : {}),
          ...(line.deed ? {'data-deed': line.deed} : {})},
        choice ? h('span', {class: 'index-word'}, line.word) : line.word, line.unread ? h('i', {class: 'unread-dot'}) : line.ticked ? mark('check') : null) as HTMLButtonElement;
        if (line.held) { b.disabled = true; b.setAttribute('aria-description', line.held); }
        b.addEventListener('click', () => { if (!line.stay) menu.close(true); void line.go?.(menu); });
        b.addEventListener('pointermove', () => { if (document.activeElement !== b) b.focus({preventScroll: true}); });
        return b;
      }));
      // Why a line cannot be done is said once, under the lines.
      const held = next.find((line) => line.held)?.held;
      if (held) element.append(h('p', {class: 'menu-said apart'}, held));
      place();
      (rows().find((b) => b.getAttribute('aria-checked') === 'true') ?? rows()[0] ?? element).focus({preventScroll: true});
    },
    ask({says, verb, act, gone = true, other}) {
      element.setAttribute('role', 'group');
      element.setAttribute('aria-label', verb);
      const error = h('p', {class: 'menu-said error', role: 'alert'});
      const no = wayOut(h('button', {type: 'button', class: 'key'}, t('Cancel')) as HTMLButtonElement);
      const does = (word: string, then: () => unknown, c = '') => {
        const b = h('button', {type: 'button', class: `key ${c}`}, word) as HTMLButtonElement;
        b.addEventListener('click', async (e) => {
          if (b.disabled || doubled(e)) return;
          for (const x of [yes, less, no]) if (x) x.disabled = true;
          error.textContent = '';
          try { await then(); menu.close(true); } catch (e) {
            for (const x of [yes, less, no]) if (x) x.disabled = false;
            error.textContent = errorText(e);
            place();
            no.focus({preventScroll: true});
          }
        });
        return b;
      };
      const yes = does(verb, act, gone ? 'gone' : ''), less = other ? does(other.verb, other.act) : null;
      no.addEventListener('click', () => menu.close(true));
      element.replaceChildren(...says.map((s) => h('p', {class: 'menu-said'}, s)), error, h('div', {class: 'menu-keys'}, yes, less, no));
      place();
      // What cannot be put back is never one careless Enter away.
      (gone ? no : yes).focus({preventScroll: true});
    },
  };
  out = menu;
  // Its shadow is the cover's it lies on.
  element.dataset.to = document.querySelector<HTMLElement>('[data-place]')?.dataset.place ?? '';
  document.body.append(element);
  key?.setAttribute('aria-expanded', 'true');
  menu.show(lines);

  element.addEventListener('keydown', (e) => {
    if (e.isComposing) return;
    // A key held down chose the line; it does not answer what the line then asks.
    if (e.repeat && (e.key === 'Enter' || e.key === ' ') && (e.target as Element).matches('button')) { e.preventDefault(); return; }
    const all = rows(), i = all.indexOf(document.activeElement as HTMLButtonElement);
    const next = e.key === 'ArrowDown' || e.key === 'ArrowRight' ? (i + 1) % all.length
      : e.key === 'ArrowUp' || e.key === 'ArrowLeft' ? (i <= 0 ? all.length : i) - 1
      : e.key === 'Home' ? 0 : e.key === 'End' ? all.length - 1 : null;
    if (next !== null) { e.preventDefault(); all[next]?.focus(); }
    else if (e.key === 'Escape') { e.preventDefault(); menu.close(true); }
    else if (e.key === 'Tab' && element.getAttribute('role') === 'menu') { e.preventDefault(); menu.close(true); }
    e.stopPropagation();
  }, {signal});
  document.addEventListener('pointerdown', (e) => {
    const on = e.target as Node;
    if (element.contains(on)) return;
    // Its key pressed again puts it away, and that is the press's whole answer.
    if (key?.contains(on)) {
      e.preventDefault();
      key.addEventListener('click', (c) => { c.preventDefault(); c.stopImmediatePropagation(); }, {capture: true, once: true});
    }
    menu.close();
  }, {capture: true, signal});
  for (const [on, what] of [[window, 'resize'], [document, 'scroll']] as const) {
    on.addEventListener(what, (e) => { if (!(e.target instanceof Node && element.contains(e.target))) menu.close(); }, {capture: true, signal});
  }
  // What it is about gone from the page (drawn again, another place), it goes too.
  if (key) {
    const watch = new MutationObserver(() => { if (!key.isConnected || key.closest('[hidden]')) menu.close(); });
    watch.observe(document.body, {childList: true, subtree: true, attributes: true, attributeFilter: ['hidden']});
    signal.addEventListener('abort', () => watch.disconnect());
  }
  return menu;
}

/** How long a finger is held on a thing before what can be done with it comes out (ms). */
const HELD = 500;

/** The key that brings a thing's slip out, after its words; its other button, Shift+F10 and a finger held on the thing do too. */
export function moreKey(thing: HTMLElement, name: string, lines: () => readonly MenuLine[], line: HTMLElement = thing): HTMLButtonElement {
  const label = t('Actions for {name}', {name});
  const key = h('button', {type: 'button', class: 'more-key', 'aria-haspopup': 'menu', 'aria-expanded': 'false', 'aria-label': label}, mark('more')) as HTMLButtonElement;
  const open = (from: HTMLElement) => openMenu(line, label, lines(), {key: from});
  key.addEventListener('click', (e) => { e.stopPropagation(); open(key); });
  // Words being written keep the browser's own slip; only looked at, they are the thing's.
  let writing = false;
  thing.addEventListener('mousedown', (e) => {
    if (e.button !== 2) return;
    const field = (e.target as Element).closest('input, textarea, [contenteditable]');
    writing = !!field && field === document.activeElement;
    if (field && !writing) e.preventDefault();
  });
  thing.addEventListener('contextmenu', (e) => {
    if (writing || getSelection()?.toString()) return;
    e.preventDefault();
    if (key.getAttribute('aria-expanded') !== 'true') open(key);
  });
  // Held by a finger, as well: not every phone says so itself. Let go, it is not a press on what was under it.
  thing.addEventListener('pointerdown', (e) => {
    if (e.pointerType !== 'touch' || (e.target as Element).closest('input, textarea, [contenteditable], .more-key')) return;
    const held = new AbortController(), {signal} = held, {clientX: x, clientY: y} = e;
    const timer = setTimeout(() => {
      held.abort();
      if (key.getAttribute('aria-expanded') !== 'true') open(key);
      const swallow = (c: Event) => { c.preventDefault(); c.stopImmediatePropagation(); };
      thing.addEventListener('click', swallow, {capture: true, once: true});
      addEventListener('pointerdown', () => thing.removeEventListener('click', swallow, true), {capture: true, once: true});
    }, HELD);
    signal.addEventListener('abort', () => clearTimeout(timer));
    for (const end of ['pointerup', 'pointercancel']) addEventListener(end, () => held.abort(), {capture: true, signal});
    addEventListener('pointermove', (m) => { if (Math.hypot(m.clientX - x, m.clientY - y) > 10) held.abort(); }, {capture: true, signal});
  });
  thing.addEventListener('keydown', (e) => {
    if (e.key !== 'ContextMenu' && !(e.shiftKey && e.key === 'F10') || e.defaultPrevented) return;
    e.preventDefault();
    e.stopPropagation();
    open(e.target instanceof HTMLElement ? e.target : key);
  });
  return key;
}
