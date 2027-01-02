import {h} from '../../ui/dom.ts';
import {bytes, day} from '../../../text/format.ts';
import {t} from '../../../text/i18n.ts';
import {errorText} from '../../../api/errors.ts';
import {look, onSync, remoteAll, repoState} from '../../../shipto/lifecycle.ts';
import * as account from '../../../shipto/connection.ts';
import {store} from '../../../repo/repos.ts';
import type {Context} from '../kit/context.ts';
import {ledger} from '../kit/ledger.ts';
import {openMenu} from '../kit/menu.ts';
import {askOff, doneTo} from './repo-off.ts';
import {syncWord} from './repo-lines.ts';
import {repoRow} from './repo-row.ts';

/** Every repo, here and on the Remote, with where it stands; `lit`, come to by name, is the one the keyboard is on. */
export function repos(ctx: Context, lit?: string): HTMLElement {
  const said = h('div', {class: 'ledger-said', role: 'status'}), {element, head, under, rows} = ledger(said);
  let who = '', drawn = '', to = lit;
  const host = (() => { try { return new URL(account.connection()?.url || location.origin).host; } catch { return location.host; } })();
  void account.me().then((u) => { who = u?.name ?? ''; reach(); }, () => {});
  const reach = () => { under.textContent = account.remoteAway() ? t('{host} does not answer. What you change is sent once it does.', {host}) : who ? t('Kept on {host} for {name}', {host, name: who}) : t('Kept on {host}', {host}); };
  const changed = () => void look().then(draw, draw);
  const draw = async () => {
    let here: Awaited<ReturnType<typeof store.list>>;
    try { here = await store.list(); } catch (e) { rows.replaceChildren(h('p', {class: 'failed', role: 'alert'}, errorText(e))); return; }
    const there = remoteAll(), names = [...new Set([...here, ...there].map((r) => r.name))].sort();
    reach();
    const state = JSON.stringify([here, there, names.map(repoState)]);
    if (state === drawn || element.querySelector('[aria-expanded="true"], .name-in')) return;
    drawn = state;
    const all = there.reduce((n, r) => n + r.bytes, 0), at = rows.scrollTop;
    const held = (document.activeElement as HTMLElement | null)?.closest<HTMLElement>('.ledger [data-item]')?.dataset.item;
    head.textContent = bytes(all);
    rows.replaceChildren(...names.map((name) => {
      const mine = here.find((r) => r.name === name), kept = there.find((r) => r.name === name);
      return repoRow(ctx, name, {here: !!mine, size: kept?.bytes ?? mine?.bytes ?? 0, share: kept && all ? kept.bytes / all : 0, remote: true, changed,
        note: kept?.offAt ? t('Off the Remote, which holds it until {date}', {date: day(kept.until!)}) : mine ? syncWord(repoState(name)) : t('Only on the Remote')});
    }), ...(names.length ? [] : [h('p', {class: 'muted'}, t('The repos you make are kept here too.'))]));
    rows.scrollTop = at;
    const focus = held ?? to, row = focus ? rows.querySelector<HTMLElement>(`[data-item="${CSS.escape(focus)}"] .leads`) : null;
    if (to && row) { row.scrollIntoView({block: 'nearest'}); to = undefined; }
    row?.focus({preventScroll: true});
  };
  /** What the app asked this page to do with a repo (a passkey's deed is the browser's): asked for at its row, at once. */
  const asked = () => {
    const a = element.isConnected ? account.takeAsk() : null;
    if (!a?.repo || a.ask === 'sign-in') return;
    const kind = a.ask, repo = a.repo, line = rows.querySelector<HTMLElement>(`[data-item="${CSS.escape(repo)}"] .ledger-line`), kept = remoteAll().find((r) => r.name === repo);
    if (!line || !kept || (kind === 'off') === !!kept.offAt) { said.textContent = t('{repo} is not there any more, or is another account’s.', {repo}); return; }
    line.scrollIntoView({block: 'nearest'});
    const menu = openMenu(line, repo, [], {key: line.querySelector<HTMLElement>('.more-key')});
    void store.names().then((names) => askOff({repo, kind, here: names.includes(repo), put: menu.hold, back: () => menu.close(true), done: async () => {
      menu.close(true);
      await draw();
      if (doneTo(repo, kind)) said.textContent = t('Done. Back in the app, it shows.');
    }}));
  };
  void look().then(draw, draw).then(asked);
  const again = () => { if (element.isConnected) void draw(); else for (const stop of stops) stop(); };
  const stops = [onSync(again), account.onReach(again)];
  return element;
}
