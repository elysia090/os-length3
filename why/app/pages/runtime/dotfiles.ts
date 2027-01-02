import {h, arrowKeys} from '../../ui/dom.ts';
import {t, tn} from '../../../text/i18n.ts';
import {errorText} from '../../../api/errors.ts';
import * as dotfiles from '../../../home/dotfiles.ts';
import {onState} from '../../../home/state.ts';
import {NAME as LOOK, worn} from '../../ui/look.ts';
import {indexLine, newLine, type IndexLine} from '../kit/index-line.ts';
import {Taken} from '../kit/name-in.ts';
import {toUndo, undone} from '../kit/undone.ts';
import {allSessions, type Prompt} from '../prompt/sessions.ts';

/** How long after the last letter a dotfile is kept (every device of one's has it then). */
const REST = 800;

/** The Prompts running since before a dotfile was last changed here: they have it from their next start. */
const behind = new WeakSet<Prompt>();
const outdate = () => { for (const [, s] of allSessions()) if (s.running) behind.add(s); };

/** What every Prompt starts with: one's dotfiles by name, and the one in hand on one's own paper. Written, they are kept. */
export function dotfilesPage(): Node[] {
  const names = h('div', {class: 'dot-names', 'aria-label': t('Dotfiles')}), list = h('div', {});
  const said = h('div', {class: 'dot-said', role: 'status'});
  const text = h('textarea', {class: 'dot-text mono', spellcheck: 'false', autocapitalize: 'off', autocomplete: 'off'}) as HTMLTextAreaElement;
  const make = newLine(t('New dotfile…'), t('Name of the new dotfile'), async (typed) => {
    const name = typed.startsWith('.') ? typed : `.${typed}`;
    await fresh(name);
    await dotfiles.save(name, '');
    current = name;
    paint();
    text.focus({preventScroll: true});
  });
  let current = '', timer: ReturnType<typeof setTimeout> | undefined, unsaved = false;
  const lines = new Map<string, IndexLine>();
  const fresh = async (name: string) => { if (name in dotfiles.read()) throw new Taken(name); if (!dotfiles.validName(name)) throw new Error(t('A dotfile’s name is a dot and then letters, digits, dots and dashes.')); };

  const keep = async () => {
    clearTimeout(timer);
    if (!unsaved || !current) return;
    unsaved = false;
    const name = current, words = text.value;
    try { await dotfiles.save(name, words); outdate(); say(); } catch (e) {
      unsaved = true;
      const again = h('button', {type: 'button', class: 'leads'}, t('Try again'));
      again.addEventListener('click', () => void keep());
      said.replaceChildren(h('p', {class: 'failed', role: 'alert'}, t('Not saved.'), ' ', again, h('span', {class: 'muted'}, ` ${errorText(e)}`)));
    }
  };
  /** What there is to know of the one in hand: changed elsewhere and not run here yet, what runs without it, what of a look is left out. */
  const say = () => {
    const held = dotfiles.waiting(), live = allSessions().filter(([, s]) => s.running && behind.has(s)), out: Node[] = [];
    if (held.length) {
      const take = h('button', {type: 'button', class: 'leads'}, t('Use them here')) as HTMLButtonElement;
      take.addEventListener('click', async () => { take.disabled = true; try { await dotfiles.take(held); outdate(); paint(); } catch (e) { take.disabled = false; out[0]!.appendChild(h('span', {class: 'failed'}, ` ${errorText(e)}`)); } });
      out.push(h('p', {}, tn('{list} was changed on another device and is not used here yet.', '{list} were changed on another device and are not used here yet.', held.length, {list: held.join(', ')}), ' ', take));
    }
    if (live.length) {
      const again = h('button', {type: 'button', class: 'leads'}, t('Start again'));
      again.addEventListener('click', () => { for (const [, s] of live) { behind.delete(s); s.restart(); } say(); });
      out.push(h('p', {}, tn('{list} runs with what it started with.', '{list} run with what they started with.', live.length, {list: live.map(([repo]) => repo).join(', ')}), ' ', again));
    }
    if (current === LOOK) for (const {line, why} of worn(text.value).left.slice(0, 8)) out.push(h('p', {class: 'muted'}, line ? t('Line {n} is left out: {reason}', {n: line, reason: why}) : why));
    said.replaceChildren(...out);
  };
  const open = async (name: string) => { await keep(); current = name; paint(); };
  const drop = (name: string, line: IndexLine) => {
    const words = dotfiles.read()[name]!, holder = h('div', {class: 'index-line gone'});
    const going = dotfiles.remove(name);
    holder.append(undone(async () => { await going; await dotfiles.save(name, words); current = name; holder.remove(); paint(); }, () => { holder.remove(); paint(); }));
    line.element.replaceWith(holder);
    toUndo(holder);
    if (current === name) { current = ''; text.value = ''; text.hidden = true; say(); }
    going.catch((e: unknown) => { holder.remove(); paint(); said.replaceChildren(h('p', {class: 'failed', role: 'alert'}, errorText(e))); });
  };
  const paint = () => {
    const all = dotfiles.read(), sorted = Object.keys(all).sort();
    if (!(current in all)) current = sorted[0] ?? '';
    if (!list.querySelector('.undone, .name-in, [aria-haspopup][aria-expanded="true"]')) {
      const held = list.contains(document.activeElement);
      lines.clear();
      for (const name of sorted) {
        const line: IndexLine = indexLine(name, {current: name === current, unread: dotfiles.waiting().includes(name), go: () => void open(name), more: () => [
          {word: t('Rename'), deed: 'rename', go: () => line.rename(t('New name'), async (to) => { await keep(); await fresh(to); await dotfiles.save(to, dotfiles.read()[name]!); await dotfiles.remove(name); current = to; }, () => { paint(); lines.get(current)?.key.focus({preventScroll: true}); })},
          {word: t('Delete'), deed: 'delete', apart: true, go: () => drop(name, line)},
        ]});
        lines.set(name, line);
      }
      list.replaceChildren(...[...lines.values()].map((l) => l.element));
      if (held) lines.get(current)?.key.focus({preventScroll: true});
    } else for (const [name, {key}] of lines) key.setAttribute('aria-current', String(name === current));
    make.classList.toggle('index-next', !!sorted.length);
    text.hidden = !current;
    if (current && !unsaved && text.value !== all[current]) text.value = all[current]!;
    text.setAttribute('aria-label', current);
    say();
  };
  text.addEventListener('input', () => { unsaved = true; clearTimeout(timer); timer = setTimeout(() => void keep(), REST); });
  text.addEventListener('blur', () => void keep());
  text.addEventListener('keydown', (e) => { if (e.key.toLowerCase() === 's' && (e.ctrlKey || e.metaKey)) { e.preventDefault(); void keep(); } });
  arrowKeys(names, '.index-row');
  names.append(list, make);
  paint();
  const off = onState((key) => { if (!text.isConnected) { off(); return; } if (key === 'dotfiles' || key === 'trusted') paint(); });
  return [h('div', {class: 'dot-list'}, names), h('div', {class: 'dot-paper slip mine writes'}, text), said];
}
