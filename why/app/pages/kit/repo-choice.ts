import {h} from '../../ui/dom.ts';
import {errorText} from '../../../api/errors.ts';
import {store} from '../../../repo/repos.ts';
import {bring, remoteOnly} from '../../../shipto/lifecycle.ts';
import {t} from '../../../text/i18n.ts';
import {makeRepo} from '../home/repos.ts';
import {openMenu} from './menu.ts';
import {nameIn, writeName} from './name-in.ts';

/** A repo's name over its index chooses among them all; the last line makes another, its name written where this one stands. */
export async function chooseRepo(name: HTMLElement, current: string | null, take: (repo: string) => void, say: (why: string) => void) {
  const names = await store.names().catch((e: unknown) => { say(errorText(e)); return null; });
  if (!names) return;
  const away = remoteOnly().map((r) => r.name).filter((r) => !names.includes(r));
  openMenu(name, t('Repos'), [
    ...names.map((repo) => ({word: repo, checked: repo === current, go: () => take(repo)})),
    ...away.map((repo) => ({word: repo, checked: false, go: async () => {
      say(t('Bringing {name} here…', {name: repo}));
      try { await bring(repo); say(''); take(repo); } catch (e) { say(errorText(e)); }
    }})),
    {word: t('New repo…'), deed: 'new-repo', apart: names.length + away.length > 0, go: () => {
      const why = h('p', {class: 'name-taken', role: 'alert'});
      const back = (stay: boolean) => { field.replaceWith(name); why.remove(); if (stay) name.focus({preventScroll: true}); };
      const field = nameIn('', {label: t('Name of the new repo'), back, refused: (reason) => { why.textContent = reason ?? ''; if (reason) field.after(why); else why.remove(); },
        keep: async (made) => { await makeRepo(made); back(true); take(made); }});
      field.classList.add('index-name');
      name.replaceWith(field);
      writeName(field);
    }},
  ]);
}
