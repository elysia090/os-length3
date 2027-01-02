import {h} from '../../ui/dom.ts';

export interface Strokes {
  element: HTMLElement;
  /** One stroke each, the one in hand in the full ink; fewer than two, none. */
  paint(held: readonly {id: string; name: string}[], current: string | null): void;
}

/** What is held open, a stroke each at the folder's foot: pressed, that one is in the hand. The arrows go along them. Pointed
 * at, its line in the index is: that is its name. */
export function strokes(label: string, o: {take(id: string): void; line(id: string): Element | null | undefined; close?(id: string): void}): Strokes {
  const element = h('div', {class: 'index-strokes', role: 'group', 'aria-label': label, hidden: ''});
  const keys = new Map<string, HTMLButtonElement>();
  element.addEventListener('keydown', (e) => {
    const step = e.key === 'ArrowLeft' ? -1 : e.key === 'ArrowRight' ? 1 : 0, all = [...keys.values()], at = all.indexOf(e.target as HTMLButtonElement);
    if (!step || at < 0 || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
    e.preventDefault();
    all[(at + step + all.length) % all.length]!.focus({preventScroll: true});
  });
  return {element, paint(held, current) {
    for (const [id, key] of keys) if (!held.some((x) => x.id === id)) { key.remove(); keys.delete(id); }
    const now = [...keys.keys()].sort((a, b) => held.findIndex((x) => x.id === a) - held.findIndex((x) => x.id === b));
    for (const {id, name} of held) {
      let key = keys.get(id);
      if (!key) {
        key = h('button', {type: 'button'}) as HTMLButtonElement;
        key.addEventListener('click', () => o.take(id));
        for (const [on, off] of [['pointerenter', 'pointerleave'], ['focus', 'blur']] as const) {
          key.addEventListener(on, () => o.line(id)?.classList.add('meant'));
          key.addEventListener(off, () => o.line(id)?.classList.remove('meant'));
        }
        if (o.close) key.addEventListener('auxclick', (e) => { if (e.button === 1) { e.preventDefault(); o.close!(id); } });
        keys.set(id, key);
        now.push(id);
        element.append(key);
      }
      key.setAttribute('aria-label', name);
      key.setAttribute('aria-current', String(id === current));
      key.tabIndex = id === current || !held.some((x) => x.id === current) && id === held[0]?.id ? 0 : -1;
    }
    element.hidden = held.length < 2;
  }};
}
