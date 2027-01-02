import {h} from '../../ui/dom.ts';
import {t} from '../../../text/i18n.ts';
import {moreKey, type MenuLine} from './menu.ts';
import {endingOf, nameIn, Taken, writeName} from './name-in.ts';

export interface IndexLine {
  /** The line, for the index. */
  element: HTMLElement;
  key: HTMLButtonElement;
  /** Its name written over in its own place; `keep` gives it its new one, or throws why it cannot be. */
  rename(label: string, keep: (name: string) => Promise<unknown> | unknown, onward?: () => void): void;
}
interface Line {
  current?: boolean; unread?: boolean; said?: string; go: () => unknown; more?: () => readonly MenuLine[];
  /** A file: its ending stays out of what is written over, and too long a name loses its middle. */
  ending?: boolean;
}

/** Why a name written beside `line` cannot be: another's, that one's own line turns red and says so; else said under. */
function refusals(line: HTMLElement) {
  const why = h('p', {class: 'name-taken', role: 'alert'});
  let clash: HTMLElement | null = null;
  return (reason: string | null, error?: unknown) => {
    clash?.classList.remove('taken');
    clash?.querySelector('.index-taken')?.remove();
    why.remove();
    clash = null;
    if (!reason) return;
    if (error instanceof Taken) clash = line.closest('.place-index')?.querySelector<HTMLElement>(`.index-line[data-name="${CSS.escape(error.name)}"]`) ?? null;
    if (clash) { clash.classList.add('taken'); clash.append(h('b', {class: 'index-taken', role: 'alert'}, t('Taken'))); return; }
    why.textContent = reason;
    line.after(why);
  };
}

/** `name` as a file's is shown: too long for its line, it is its middle that goes, never its ending. */
function filed(name: string): (Node | string)[] {
  if (name.length < 20) return [name];
  const tail = Math.min(10, endingOf(name).length + 5);
  return [h('span', {class: 'index-cut'}, name.slice(0, -tail)), h('span', {}, name.slice(-tail))];
}

/** A name in an index: pressed, it is the one in hand. What more can be done with it stands after its words. */
export function indexLine(name: string, o: Line): IndexLine {
  const word = h('span', {class: 'index-word'}, ...(o.ending ? filed(name) : [name]));
  const key = h('button', {type: 'button', class: `index-row${o.unread ? ' unread' : ''}`, 'aria-current': String(!!o.current), ...(o.said ? {'aria-description': o.said} : {})}, word) as HTMLButtonElement;
  key.addEventListener('click', () => void o.go());
  const element = h('div', {class: 'index-line', 'data-name': name}, key);
  if (o.more) element.append(moreKey(element, name, o.more, key));
  return {element, key, rename(label, keep, onward) {
    if (element.querySelector('.name-in')) return;
    const refused = refusals(element);
    const back = (stay: boolean) => { refused(null); field.replaceWith(key); if (stay) (onward ?? (() => key.focus({preventScroll: true})))(); };
    const field = nameIn(name, {label, ending: o.ending ? endingOf(name) : '', keep: async (to) => {
      await keep(to);
      // Said at once; the index, drawn again once no name is being written, says it too.
      word.replaceChildren(...(o.ending ? filed(to) : [to]));
      element.dataset.name = to;
      if (field.isConnected) back(true);
    }, back, refused});
    key.replaceWith(field);
    writeName(field);
  }};
}

/** The last line of an index: what one makes next. Pressed, its name is written there; made, `make` says where one goes. */
export function newLine(word: string, label: string, make: (name: string) => Promise<unknown>): HTMLElement {
  const key = h('button', {type: 'button', class: 'index-row'}, h('span', {class: 'index-word'}, word)) as HTMLButtonElement;
  const element = h('div', {class: 'index-line index-next'}, key);
  key.addEventListener('click', () => {
    const refused = refusals(element);
    const back = (stay: boolean) => { refused(null); field.replaceWith(key); if (stay) key.focus({preventScroll: true}); };
    const field = nameIn('', {label, keep: async (name) => { await make(name); if (field.isConnected) back(false); }, back, refused});
    key.replaceWith(field);
    writeName(field);
  });
  return element;
}
