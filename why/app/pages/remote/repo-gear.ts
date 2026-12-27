import {h} from '../../ui/dom.ts';
import {errorText} from '../../../api/errors.ts';
import {t} from '../../../text/i18n.ts';
import {answers, askFoot, menuItem, menuRule, SETTLE} from '../kit/common.ts';
import {nudge} from '../../ui/glide.ts';
import {rowActions} from '../kit/row-actions.ts';
import {store, validName} from '../../../repo/repos.ts';
import {forget, remoteAll, remoteOnly, repoState} from '../../../shipto/lifecycle.ts';
import {connection} from '../../../shipto/connection.ts';
import {heldPromptRepos, repoPromptGuard, type RepoPromptGuard} from '../bench/prompt/sessions.ts';
import {openRepoPlace} from './repos.ts';
import {askFirst} from './repo-off.ts';
import type {Context} from '../kit/context.ts';
import {wayOut} from '../../ui/way-out.ts';
import {pinOnGrid} from '../../ui/on-grid.ts';

// A repo's gear, the same in every list of repos (Home's cards and Runtime): near a repo (the pointer on it, or the keyboard in it) a
// small gear shows at its edge; pressed, it offers what is done to the repo
// itself from a list, each chosen on its own and never one after the other:
//
//   Show on the Remote     signed in: its card there (its switch, who sees
//                          it), lit
//   Rename                 a repo on this device alone (one on the Remote is
//                          known there by its name, and keeps it)
//   Free from this device  the copy here goes; it stays on the Remote and
//                          comes back when opened (space.ts free: what the
//                          Remote lacks is sent first, as ever)
//   Delete                 it goes: from this device, and from the Remote
//                          too, where it is turned off and kept 30 days;
//                          there, asked as turning it off is (repo-off.ts)
//
// A deed that cannot be done now is there, not pressable, with why under it.
// Pressed, each becomes its field or its ask in its row, saying what it does,
// before anything is done; a Prompt with nothing running in it does not hold
// the repo back: it is stopped first, and the ask says so. Showing the gear,
// or its list, does nothing; Escape or a press outside puts the list away,
// and nothing has changed. The repo's body (not the gear) opens it in Forge
// (repo-list.ts, runtime/device.ts).

interface GearWays {
  /** An inline inventory row offers directional choice as Places does. */
  arrowKeys?: boolean;
  /** A card's actions open beside it without scrolling a desk being read. */
  pinned?: boolean;
  /** Why it cannot be freed from this device now, or null when it can (read when the list opens). */
  why(): Promise<string | null>;
  /** A storage row can know an identical Remote copy before the UI's list has refreshed. */
  backedHere?: boolean;
  /** An unsent copy is not yet preserved by Remote. Say what must happen before release. */
  afterSend?: string;
  /** Runtime can explicitly retrieve a remote-only copy without opening its editor. */
  fetch?(): Promise<void>;
  /** Free it from this device (refused: why, said in the ask). */
  free(): Promise<void>;
  /** Freed, renamed or deleted, once the list is put away: the place draws itself again and shows what it came to. */
  freed(): void;
}

const note = (text: string) => h('p', {class: 'muted small pop-note'}, text);
/** What a Prompt with nothing running in it comes to, said in the ask of a deed that lets its repo go. */
const stopsFirst = () => h('p', {class: 'muted small'}, t('Prompt is stopped; ready for maintenance.'));

/**
 * The gear of `repo` and its list. A card holds both at its top right, the list over the card; a row (Runtime's,
 * in a column that scrolls) has the gear in the row and the list under it, in the row's own place. `here`: whether a
 * copy of it is on this device (false: only on the Remote).
 */
export function repoGear(ctx: Context, repo: string, w: GearWays, here = true): {gear: HTMLButtonElement; list: HTMLElement} {
  const {gear, list, show} = rowActions(repo, () => fill(), w.arrowKeys ?? w.pinned, w.pinned);
  if (w.pinned) pinOnGrid(list, gear);
  let fetching = false;
  let fetchError = '';
  /** Done (renamed, freed, deleted): the list is put away and the place drawn again as it is now. */
  const done = () => { show(false); w.freed(); };

  const fill = () => {
    list.style.minHeight = '';
    const signedIn = !!connection();
    // On the Remote: as the Remote last listed it, or agreed with this device since (the list is read again only now and then).
    const listed = remoteAll().find((r) => r.name === repo);
    const state = repoState(repo);
    const there = signedIn && (listed || !here || state?.agreed || w.backedHere) ? {offAt: listed?.offAt ?? (state?.where === 'off' ? 1 : null)} : null;
    // What a Prompt running here holds back: one with something running in it, everything; one waiting, nothing.
    const guard = repoPromptGuard(repo), holds = guard.holds;
    const busy = holds === 'busy' ? t('A process is currently running in Prompt') : null;
    // Only what can be done here is offered (a renamed repo the Remote knows by its name is not, nor freeing one with
    // no Remote to keep it): the list says what can be, not why the rest cannot. What is done for good stands last,
    // in red, separate from the other actions.
    const rows: HTMLElement[] = [];
    if (signedIn && (!w.pinned || there)) {
      const place = menuItem(t('View on Remote'), 'remote');
      place.addEventListener('click', () => { show(false); openRepoPlace(ctx, repo); });
      rows.push(place);
    }
    const retrieve = w.fetch;
    if (!here && retrieve) {
      const fetch = menuItem(t('Fetch'), 'download');
      const problem = h('p', {class: 'error small pop-note storage-error', role: 'alert'}, fetchError);
      fetch.disabled = fetching;
      fetch.addEventListener('click', async () => {
        if (fetching) return;
        fetching = fetch.disabled = true;
        fetchError = problem.textContent = '';
        gear.setAttribute('aria-busy', 'true');
        try { await retrieve(); done(); }
        catch (e) {
          fetchError = problem.textContent = errorText(e);
          fetch.disabled = false;
          if (list.contains(fetch) && !list.hidden) fetch.focus();
        } finally {
          fetching = false;
          gear.removeAttribute('aria-busy');
        }
      });
      rows.push(fetch, problem);
    }
    if (here && !there) {
      const rename = menuItem(w.pinned ? `${t('Rename')}…` : t('Rename'), 'pen');
      rename.disabled = !!busy;
      rename.addEventListener('click', () => renameIn(rename, guard));
      rows.push(rename);
    }
    // Freed only into a Remote that keeps it: offered while that is so, and taken back if what this device holds
    // keeps it here (changes the Remote lacks, a Prompt with something running), as it is read.
    const free = here && signedIn ? menuItem(t('Remove from device (free space)'), 'free') : null;
    if (free) { free.disabled = true; rows.push(free); }
    const del = menuItem(t(w.pinned ? 'Delete repository…' : 'Delete'), 'trash', true);
    del.disabled = !!busy;
    del.addEventListener('click', () => (there ? askRemote(del, there.offAt ? 'discard' : 'delete', guard) : askHere(del, guard)));
    const gap = w.pinned ? h('div', {class: 'home-repo-menu-gap', 'aria-hidden': 'true'}) : menuRule();
    rows.push(gap, del, ...(busy ? [note(busy)] : []));
    if (w.pinned) {
      list.replaceChildren(h('div', {class: 'home-repo-menu-name', role: 'presentation'}, repo), ...rows);
      (list.querySelector<HTMLElement>('[role="menuitem"]:not(:disabled)') ?? gear).focus({preventScroll: true});
    } else {
      list.replaceChildren(...rows);
      rows[0].focus();
    }
    if (!free) return;
    void w.why().then((no) => {
      if (!list.contains(free)) return;
      // Its Prompt waiting is no reason to keep it: it is stopped first, and the ask says so.
      if (no === t('Locked by an active Prompt') && holds === 'idle') no = null;
      if (no) { if (document.activeElement === free) del.focus(); free.remove(); } else free.disabled = false;
    }, () => free.remove());
    free.addEventListener('click', () => askFree(free, guard));
  };

  /**
   * Free, asked in its row in the list, what it does first: the copy here goes, the Remote keeps it. Free under the
   * pointer; Not now puts the row back. Freed, the list is put away and the place hears it.
   */
  const askFree = (free: HTMLButtonElement, guard: RepoPromptGuard) => {
    const foot = askFoot(free, list);
    const no = h('button', {type: 'button', class: 'button small-button'}, t('Cancel')) as HTMLButtonElement;
    const yes = h('button', {type: 'button', class: 'button small-button primary'}, t('Free space')) as HTMLButtonElement;
    const error = h('p', {class: 'error small', role: 'alert'});
    const ask = h('div', {class: 'pop-ask', role: 'group', 'aria-label': t('Remove {repo} from device (free space)', {repo})},
      h('p', {class: 'muted small'}, t('{repo} will be removed from this device.', {repo})),
      h('p', {class: 'muted small'}, w.afterSend || t('Preserved on Remote; re-downloads when opened.')),
      w.afterSend ? h('p', {class: 'muted small'}, t('Copies stay on Remote.')) : null, guard.holds === 'idle' ? stopsFirst() : null, error, foot(no, yes));
    no.addEventListener('click', () => { ask.replaceWith(free); free.focus(); });
    const shown = performance.now();
    yes.addEventListener('click', async () => {
      if (performance.now() - shown < SETTLE) return;
      yes.disabled = no.disabled = true;
      try {
        await guard.release();
        await w.free();
        done();
      } catch (e) { error.textContent = errorText(e); yes.disabled = no.disabled = false; }
    });
    free.replaceWith(ask);
    yes.focus();
  };

  /**
   * Rename, a name written in its row: Rename or Enter gives it, Not now (or Escape) puts the row back. A name it cannot
   * be, or one taken (here or on the Remote), is said under it and keeps the keyboard in it.
   */
  const renameIn = (rename: HTMLButtonElement, guard: RepoPromptGuard) => {
    const input = h('input', {class: 'line-in mono', 'aria-label': t('New name'), placeholder: t('New name'), autocapitalize: 'off', spellcheck: 'false', maxlength: '64'}) as HTMLInputElement;
    input.value = repo;
    const error = h('p', {class: 'error small', role: 'alert'});
    const no = wayOut(h('button', {type: 'button', class: 'button small-button'}, t('Cancel')) as HTMLButtonElement);
    const yes = h('button', {type: 'button', class: 'button small-button primary'}, t('Rename')) as HTMLButtonElement;
    const box = h('div', {class: 'pop-field', role: 'group', 'aria-label': t('Rename {repo}', {repo})}, input, guard.holds === 'idle' ? stopsFirst() : null, error, answers(no, yes));
    const refuse = (why: string) => { error.textContent = why; input.focus(); nudge(input); };
    const give = async () => {
      const to = input.value.trim();
      if (input.disabled) return;
      if (to === repo) { done(); return; }
      if (!validName(to)) { refuse(t('Use letters, digits, and . _ - (cannot start with .)')); return; }
      if ((await store.names()).includes(to) || remoteOnly().some((r) => r.name === to)) { refuse(t('A repo named "{name}" already exists', {name: to})); return; }
      input.disabled = yes.disabled = no.disabled = true;
      try {
        await guard.release(true);
        await store.renameRepo(repo, to, heldPromptRepos());
        forget(repo);
        done();
      } catch (e) { input.disabled = yes.disabled = no.disabled = false; refuse(errorText(e)); }
    };
    input.addEventListener('input', () => { error.textContent = ''; });
    input.addEventListener('keydown', (event) => {
      if (event.key !== 'Enter' || event.isComposing) return;
      event.preventDefault();
      void give();
    });
    yes.addEventListener('click', () => void give());
    no.addEventListener('click', () => { box.replaceWith(rename); rename.focus(); });
    rename.replaceWith(box);
    input.focus({preventScroll: w.pinned});
    input.select();
  };

  /** Delete of a repo no Remote has: asked in its row, as File's Delete is; it goes from here, and nothing has it after. */
  const askHere = (del: HTMLButtonElement, guard: RepoPromptGuard) => {
    const foot = askFoot(del, list);
    const no = h('button', {type: 'button', class: 'button small-button'}, t('Cancel')) as HTMLButtonElement;
    const yes = h('button', {type: 'button', class: 'button small-button primary'}, t('Delete')) as HTMLButtonElement;
    const error = h('p', {class: 'error small', role: 'alert'});
    const ask = h('div', {class: 'pop-ask', role: 'group', 'aria-label': t('Delete {repo}', {repo})},
      h('p', {class: 'muted small'}, t('Permanently removes {repo} and its contents from this device.', {repo})),
      h('p', {class: 'muted small'}, t('No backup exists; cannot be recovered.')), guard.holds === 'idle' ? stopsFirst() : null, error, foot(no, yes));
    no.addEventListener('click', () => { ask.replaceWith(del); del.focus(); });
    const shown = performance.now();
    yes.addEventListener('click', async () => {
      if (performance.now() - shown < SETTLE) return;
      yes.disabled = no.disabled = true;
      try {
        await deleteHere(guard);
        done();
      } catch (e) { error.textContent = errorText(e); yes.disabled = no.disabled = false; }
    });
    del.replaceWith(ask);
    (w.pinned ? no : yes).focus({preventScroll: w.pinned});
  };

  /** The copy here, and everything this device keeps of the repo, gone (its Prompt, waiting, stopped first). */
  const deleteHere = async (guard: RepoPromptGuard) => {
    await guard.release(true);
    await store.deleteRepo(repo, heldPromptRepos());
    forget(repo);
  };

  /**
   * Delete of a repo the Remote has: asked in the list as turning it off is asked on its card (the account's name, the
   * repo's, the code, a passkey), since it guards the repo's history against another hand. On, it is turned off (the
   * Remote keeps it 30 days) and the copy here goes; off already, it is discarded there for good.
   */
  const askRemote = (del: HTMLButtonElement, kind: 'delete' | 'discard', guard: RepoPromptGuard) => {
    const end = () => { done(); return Promise.resolve(); };
    askFirst(list, del, repo, kind, here, {done: end, ended: end, keyed: () => {}}, async () => { if (here) await deleteHere(guard); }, guard.check);
  };

  return {gear, list};
}
