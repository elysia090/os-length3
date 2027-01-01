import {h} from '../../ui/dom.ts';

/** A paper of what there is: how much of it, large, a line under that, and a row for each thing. */
export function ledger(...foot: Node[]) {
  const head = h('h2', {class: 'head large ledger-head'}, '…'), under = h('p', {class: 'ledger-under'}), rows = h('div', {class: 'ledger-rows'});
  const element = h('div', {class: 'ledger'}, h('div', {class: 'ledger-paper slip'}, head, under, rows), ...(foot.length ? [h('div', {class: 'ledger-foot'}, ...foot)] : []));
  return {element, head, under, rows};
}

/** One thing: its name, how much or what can be done at the right, a word on it, and under it its share of the whole. */
export function ledgerRow(name: Node | string, end: Node | string | null, note: Node | string, share?: number): HTMLElement {
  const row = h('div', {class: `ledger-row${share === undefined ? '' : ' shared'}`},
    h('div', {class: 'ledger-line'}, h('span', {class: 'ledger-name'}, typeof name === 'string' ? h('b', {}, name) : name), typeof end === 'string' ? h('span', {class: 'ledger-end'}, end) : end),
    typeof note === 'string' ? h('p', {class: 'muted'}, note) : note);
  if (share !== undefined) row.style.setProperty('--share', String(Math.max(0, Math.min(1, share))));
  return row;
}
