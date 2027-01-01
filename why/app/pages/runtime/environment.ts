import {h} from '../../ui/dom.ts';
import {bytes} from '../../../text/format.ts';
import {t} from '../../../text/i18n.ts';
import {errorText} from '../../../api/errors.ts';
import {rootHere, rootStatus, rootUse, type RootStatus} from '../../../api/host.ts';
import {ledger, ledgerRow} from '../kit/ledger.ts';
import {about} from '../../../prompt/userland.ts';

interface Env { name: string; version: string; notes: string[]; sha?: string }

/** What every Prompt runs on, and, in the app, what it could: used with a press, brought first if it is not here. */
export function environment(): HTMLElement {
  const {element, head, under, rows} = ledger();
  const draw = (now: Env | null, others: (Env & {use?: string})[], note = '') => {
    head.textContent = now?.name ?? t('None yet');
    under.textContent = [now?.version, ...(now?.notes ?? [])].filter(Boolean).join(', ');
    rows.replaceChildren(...(note ? [h('p', {class: 'ledger-note'}, note)] : []), ...others.map((o) => {
      const said = h('p', {class: 'muted', role: 'status'}, o.notes.join(', '));
      const use = o.use ? h('button', {type: 'button', class: 'key'}, t('Use')) as HTMLButtonElement : null;
      use?.addEventListener('click', async () => {
        use.disabled = true;
        said.className = 'muted';
        try {
          await rootUse(o.use!, (got, of, retry) => { said.textContent = retry ?? t('{got} of {of}', {got: bytes(got), of: bytes(of)}); });
          await read();
        } catch (e) { use.disabled = false; said.className = 'failed'; said.textContent = errorText(e); }
      });
      return ledgerRow(`${o.name} ${o.version}`.trim(), use ?? h('span', {class: 'ledger-end muted'}, t('In the app')), said);
    }));
  };
  const read = async () => {
    const here = await rootHere(), root = here.native ? await rootStatus() : null;
    if (root) { draw(...inTheApp(root)); return; }
    const a = await about();
    draw({name: 'Ricebox', version: a?.version ?? '', notes: [a ? a.sha256.slice(0, 12) : t('not built yet (npm run webroot)')]},
      [{name: 'Ubuntu', version: '26.04.1 LTS', notes: [t('With apt')]}, {name: 'Debian', version: '13.7', notes: [t('With apt')]}],
      here.why ? t('On this device it is translated as it runs: {why}', {why: here.why}) : '');
  };
  void read().catch((e: unknown) => { head.textContent = ''; rows.replaceChildren(h('p', {class: 'failed', role: 'alert'}, errorText(e))); });
  return element;
}

function inTheApp(root: RootStatus): [Env | null, (Env & {use?: string})[]] {
  const at = root.current?.distro ?? (root.current ? 'why' : null);
  const held = (id: string) => root.current && at === id ? root.current : null;
  const all = [{id: 'why', name: 'Ricebox', version: held('why')?.version ?? root.release.version, plain: bytes(root.release.bytes)},
    ...root.distros.map((d) => ({id: d.id, name: d.name, version: d.version, plain: t('With apt')}))]
    .map((d) => { const h_ = held(d.id); return {...d, use: d.id, notes: h_ ? [bytes(h_.bytes), h_.sha256.slice(0, 12)] : [d.plain]}; });
  return [all.find((d) => d.id === at) ?? null, all.filter((d) => d.id !== at)];
}
