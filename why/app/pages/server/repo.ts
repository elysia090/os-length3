import {h, arrowKeys} from '../../ui/dom.ts';
import {ago} from '../../../text/format.ts';
import {t} from '../../../text/i18n.ts';
import {errorText} from '../../../api/errors.ts';
import {shown as named} from '../../../shipto/inbox.ts';
import * as servers from '../../../shipto/servers.ts';
import {leads} from './parts.ts';

/** Past this, a file shown is cut short. */
const SHOW_BYTES = 256 * 1024;

/** A repo shown in a server, as it was last submitted: its files, and the one chosen beside them (its README first). Only read. */
export function seeRepo(r: servers.ShownRepo, ways: {back(): void; forge(): void}): Node[] {
  const as = `${r.owner}:${r.name}`;
  const back = leads(t('Back to the members')), forge = r.mine ? leads(t('Open in Forge')) : null;
  back.addEventListener('click', () => ways.back());
  forge?.addEventListener('click', () => ways.forge());
  const said = h('p', {class: 'seen-said', role: 'status'}), files = h('nav', {class: 'seen-files', 'aria-label': t('Files')}), text = h('pre', {class: 'seen-text mono', tabindex: '0'});
  arrowKeys(files, '.line-pick');
  // The file chosen last is the one shown: an earlier one that answers after it is not drawn over it.
  let chosen = '';
  const open = async (path: string) => {
    chosen = path;
    for (const row of files.children) row.setAttribute('aria-current', String((row as HTMLElement).dataset.path === path));
    text.setAttribute('aria-label', path);
    let words: string;
    try {
      const body = await servers.seeFile(as, path);
      words = body.includes('\0') ? t('This file is not text.') : body.length > SHOW_BYTES ? `${body.slice(0, SHOW_BYTES)}\n…` : body;
    } catch (e) { words = errorText(e); }
    if (chosen === path) { text.textContent = words; text.scrollTop = 0; }
  };
  void servers.seeRepo(as).then((got) => {
    said.textContent = got.at ? t('{title}, {when}', {title: got.title ?? '', when: ago(got.at)}) : t('Nothing submitted yet.');
    const paths = Object.entries(got.tree).filter(([, sha]) => sha !== null).map(([p]) => p).sort((a, b) => a.localeCompare(b));
    files.replaceChildren(...paths.map((path) => {
      const row = h('button', {type: 'button', class: 'line-pick', 'data-path': path, 'aria-current': 'false'}, h('span', {class: 'index-word'}, path));
      row.addEventListener('click', () => void open(path));
      return row;
    }));
    const first = paths.find((p) => /^readme(\.|$)/i.test(p)) ?? paths[0];
    if (first) void open(first);
  }, (e: unknown) => { said.className = 'seen-said failed'; said.textContent = errorText(e); });
  return [h('h2', {class: 'head room-head'}, r.name), h('p', {class: 'room-people'}, back, forge, h('span', {}, named(r.owner))), h('div', {class: 'seen slip'}, said, files, text)];
}
