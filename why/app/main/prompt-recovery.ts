import {t} from '../../text/i18n.ts';
import {h} from '../ui/dom.ts';

/** A failed restore is not a completed first sync. Keep the desk usable, show what is
 * still local, and start sync once, only after a retry really saved the pending edits. */
export async function afterPromptRecovery(restore: () => Promise<void>, begin: () => Promise<void>): Promise<void> {
  let notice: HTMLElement | undefined;
  const run = async () => {
    try { await restore(); }
    catch (error) {
      const button = h('button', {type: 'button'}, t('Retry saving')) as HTMLButtonElement;
      const message = error instanceof Error ? error.message : String(error);
      const next = h('aside', {class: 'prompt-recovery', role: 'alert'}, h('span', {}, message), button);
      const restoreFocus = notice?.contains(document.activeElement);
      if (notice) notice.replaceWith(next); else document.body.append(next);
      if (restoreFocus) button.focus();
      notice = next;
      button.onclick = () => { button.disabled = true; void run(); };
      return;
    }
    notice?.remove(); await begin();
  };
  await run();
}
