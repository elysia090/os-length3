import {h} from '../../ui/dom.ts';
import {bytes} from '../../../text/format.ts';
import {t} from '../../../text/i18n.ts';
import {errorText} from '../../../api/errors.ts';
import {bring} from '../../../shipto/lifecycle.ts';
import type {Context} from '../kit/context.ts';
import {ledgerRow} from '../kit/ledger.ts';
import {moreKey} from '../kit/menu.ts';
import {nameIn, writeName} from '../kit/name-in.ts';
import {repoLines} from './repo-lines.ts';

/** A repo in a ledger: its name leads into it (brought here first, if it is not), and what can be done with it is after the name. */
export function repoRow(ctx: Context, name: string, o: {here: boolean; size: number; note: string; share?: number; remote?: boolean; changed(): void}): HTMLElement {
  const go = h('button', {type: 'button', class: 'leads'}, h('b', {}, name)), note = h('p', {class: 'muted'}, o.note);
  const row = ledgerRow(go, bytes(o.size), note, o.share), line = row.firstElementChild as HTMLElement;
  const say = (words: string, failed = false) => { note.className = failed ? 'failed' : 'muted'; note.textContent = words; };
  row.dataset.item = name;
  row.classList.toggle('away', !o.here);
  line.classList.add('has-more');
  go.addEventListener('click', async () => {
    if (o.here) { ctx.openRepo(name); return; }
    if (go.hasAttribute('aria-busy')) return;
    go.setAttribute('aria-busy', 'true');
    say(t('Bringing {name} here…', {name}));
    try { await bring(name); ctx.openRepo(name); } catch (e) { say(errorText(e), true); } finally { go.removeAttribute('aria-busy'); }
  });
  const rename = (keep: (to: string) => Promise<void>) => {
    const back = (stay: boolean) => { field.replaceWith(go); say(o.note); if (stay) go.focus({preventScroll: true}); };
    const field = nameIn(name, {label: t('New name'), keep: async (to) => { await keep(to); back(false); }, back, refused: (why) => say(why ?? o.note, !!why)});
    go.replaceWith(field);
    writeName(field);
  };
  go.after(moreKey(row, name, () => repoLines(ctx, name, {...o, open: true, rename}), line));
  return row;
}
