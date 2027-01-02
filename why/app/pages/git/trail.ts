import {h} from '../../ui/dom.ts';

/** A step of how it came to be: its words, what more is known of it, and, pressed, where it leads. */
export interface Step { word: string; more?: string; go?: () => void }

/** What stands on the desk under a file: how it came to be, the latest first, and what can be done with it now. */
export function trail(steps: readonly Step[], deeds: readonly Node[], ...under: Node[]): HTMLElement {
  const row = ({word, more, go}: Step) => {
    const key = go ? h('button', {type: 'button', class: 'desk-deed'}, word) : h('span', {}, word);
    if (go) key.addEventListener('click', go);
    return h('li', {}, key, more ? h('span', {class: 'trail-more'}, more) : null);
  };
  return h('div', {class: 'desk-foot on-desk'}, h('div', {class: 'trail'}, steps.length ? h('ol', {}, ...steps.map(row)) : null, ...under), h('div', {class: 'desk-deeds'}, ...deeds));
}

/** Words that do something, straight on the desk. `go`: what moves it on. */
export function deed(word: string, act: () => unknown, go = false): HTMLButtonElement {
  const key = h('button', {type: 'button', class: `desk-deed${go ? ' go' : ''}`}, word) as HTMLButtonElement;
  key.addEventListener('click', () => void act());
  return key;
}
