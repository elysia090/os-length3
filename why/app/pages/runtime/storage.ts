import {h} from '../../ui/dom.ts';
import {mark} from '../../ui/icons.ts';
import {bytes} from '../../../text/format.ts';
import {t, tn} from '../../../text/i18n.ts';
import {errorText} from '../../../api/errors.ts';
import type {Freed, Item, Space} from '../../../api/host.ts';
import {free, readSpace} from '../../../device/space.ts';
import {connection} from '../../../shipto/connection.ts';
import {onSync, remoteOnly, repoState} from '../../../shipto/lifecycle.ts';
import {whole} from '../../ui/whole.ts';
import type {Context} from '../kit/context.ts';
import {ledger, ledgerRow} from '../kit/ledger.ts';
import {heldPromptRepos, watchPromptOwners} from '../prompt/sessions.ts';
import {syncWord} from '../remote/repo-lines.ts';
import {repoRow} from '../remote/repo-row.ts';

/** What this device holds, the largest first, each with its share as the rule under it; what can go has a box, and what is ticked goes together. What only the Remote has is listed apart. */
export function storage(ctx: Context): {element: HTMLElement; away: HTMLElement} {
  const key = h('button', {type: 'button', class: 'key', hidden: ''}) as HTMLButtonElement, said = h('div', {class: 'ledger-said', role: 'status'}), hint = h('p', {class: 'muted', hidden: ''}, t('Check what can go'));
  const {element, head, under, rows} = ledger(hint, key, said), away = h('section', {class: 'slip', 'aria-labelledby': 'away-title', hidden: ''});
  const picked = new Set<string>();
  let now: Space | null = null, drawn = '', turn = 0, busy = false;

  const may = () => (now?.items ?? []).filter((i) => i.room !== 'Keep'), going = () => may().filter((i) => picked.has(i.id));
  const paintKey = () => {
    const size = going().reduce((n, i) => n + i.allocated, 0);
    key.hidden = !going().length;
    hint.hidden = !key.hidden || !may().length || !!said.textContent;
    key.textContent = t('Free {size}', {size: bytes(size)});
    key.disabled = busy;
  };

  const changed = () => void read(true);
  const row = (i: Item, all: number): HTMLElement => {
    const repo = i.id.startsWith('repo:'), share = all ? i.allocated / all : 0;
    const el = repo ? repoRow(ctx, i.what, {here: true, size: i.allocated, share, changed,
      note: i.room === 'Free' ? t('Also on the Remote, so it can come back') : i.room === 'SyncFree' ? t('Sent to the Remote before it goes') : i.why || syncWord(repoState(i.what))})
      : ledgerRow(i.id === 'home' ? t('Home') : i.id === 'other' ? t('Everything else') : i.what, bytes(i.allocated),
        i.id === 'home' ? t('Settings and to-dos') : i.id === 'other' ? t('Estimated') : i.why || i.detail, share);
    el.dataset.item = i.id;
    if (i.room !== 'Keep') {
      const box = h('button', {type: 'button', class: 'task-box', role: 'checkbox', 'aria-label': t('Free {name}', {name: i.what})});
      const draw = () => { const on = picked.has(i.id); box.setAttribute('aria-checked', String(on)); box.replaceChildren(...(on ? [mark('check')] : [])); };
      draw();
      box.addEventListener('click', () => { if (!picked.delete(i.id)) picked.add(i.id); said.replaceChildren(); draw(); paintKey(); });
      el.prepend(box);
    }
    return el;
  };

  const draw = (u: Space) => {
    now = u;
    const items = [...u.items].sort((a, b) => b.allocated - a.allocated);
    const state = JSON.stringify([{...u, kept: false}, items.map((i) => i.id.startsWith('repo:') ? repoState(i.what) : null), remoteOnly(), !!connection()]);
    if (state === drawn) return;
    drawn = state;
    const held = (document.activeElement as HTMLElement | null)?.closest<HTMLElement>('.ledger [data-item]')?.dataset.item;
    head.textContent = bytes(u.allocated);
    const [before, after] = t('{size} free', {size: '\0'}).split('\0');
    under.replaceChildren(...(u.host !== 'Unknown' && u.host_total > 0 ? [before!, h('b', {}, bytes(u.host_free)), after!] : []));
    rows.replaceChildren(...items.map((i) => row(i, u.allocated)));
    const only = remoteOnly();
    away.hidden = !only.length;
    away.replaceChildren(h('h3', {id: 'away-title'}, t('Only on the Remote')), ...only.map((r) => repoRow(ctx, r.name, {here: false, size: r.bytes, note: '', changed})));
    if (held) rows.querySelector<HTMLElement>(`[data-item="${CSS.escape(held)}"] .leads`)?.focus({preventScroll: true});
    paintKey();
  };
  const read = (fresh = false): Promise<void> => {
    const mine = ++turn;
    return readSpace(heldPromptRepos(), fresh).then((u) => {
      if (mine !== turn) return;
      // Under a slip that is out, or a name being written, nothing is drawn again.
      if (element.isConnected && (element.querySelector('[aria-expanded="true"], .name-in') || busy)) { setTimeout(() => { if (element.isConnected) void read(fresh); }, 400); return; }
      draw(u);
      if (u.kept && element.isConnected) void read(true);
    }, (e: unknown) => {
      if (mine !== turn) return;
      const again = h('button', {type: 'button', class: 'leads'}, t('Try again'));
      again.addEventListener('click', () => void read(true));
      rows.replaceChildren(h('p', {class: 'failed', role: 'alert'}, t('What is stored here could not be read.'), ' ', again, h('span', {class: 'muted'}, ` ${errorText(e)}`)));
    });
  };

  key.addEventListener('click', async () => {
    busy = true;
    paintKey();
    said.classList.remove('failed');
    const slow = setTimeout(() => { said.textContent = t('Freeing…'); }, 300);
    try { const r = await free(going().map((i) => i.id), heldPromptRepos); clearTimeout(slow); said.replaceChildren(...receipt(r)); } catch (e) { clearTimeout(slow); said.classList.add('failed'); said.textContent = errorText(e); }
    busy = false;
    await read(true);
  });
  void whole(read());
  const again = () => { if (element.isConnected) void read(); else for (const stop of stops) stop(); };
  const stops = [onSync(again), watchPromptOwners(again)];
  return {element, away};
}

function receipt(r: Freed): Node[] {
  return [
    ...(r.removed.length ? [h('p', {}, t('{size} freed.', {size: bytes(r.freed)}))] : []),
    ...(r.kept.length ? [h('p', {}, tn('{n} stays:', '{n} stay:', r.kept.length)), ...r.kept.map(([id, why]) => h('p', {}, `${id.replace(/^(repo|root|path):/, '').split('/').at(-1) ?? id}: ${why}`))] : []),
  ];
}
