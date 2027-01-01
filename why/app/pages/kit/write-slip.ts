import {h} from '../../ui/dom.ts';
import {nudge} from '../../ui/glide.ts';
import {errorText} from '../../../api/errors.ts';
import {t} from '../../../text/i18n.ts';

export interface WriteWays {
  /** What it says before anything is written, and what it is called. */
  says: string;
  label: string;
  most: number;
  /** What was half written here. */
  draft?: {get(): string; set(text: string): void};
  /** Sent, or why it could not be. */
  send(text: string): Promise<unknown>;
  /** Its slip is the page's own to place. */
  kind?: string;
}
export interface WriteSlip {
  element: HTMLElement;
  field: HTMLTextAreaElement;
  /** A word under what is written (it went as a request, say). */
  say(word: string): void;
}

/**
 * A slip of one's own to write on, where words go to others: Enter is a new line, Ctrl+Enter sends, and so does the key
 * that comes once there is something to send. Not sent, the words stay and it says so, with the way to try again.
 */
export function writeSlip(o: WriteWays): WriteSlip {
  const mac = /Mac|iPhone|iPad/.test(navigator.platform);
  const field = h('textarea', {class: 'write-in', rows: '1', maxlength: String(o.most), 'aria-label': o.label, placeholder: o.says}) as HTMLTextAreaElement;
  const send = h('button', {type: 'button', class: 'key', hidden: '', 'aria-keyshortcuts': mac ? 'Meta+Enter' : 'Control+Enter'}, t('Send')) as HTMLButtonElement;
  const said = h('p', {class: 'write-said', role: 'status'});
  const element = h('div', {class: `write slip mine writes ${o.kind ?? ''}`.trim()}, field, send, said);
  let sending = false;
  const fit = () => { field.style.height = 'auto'; field.style.height = `${field.scrollHeight}px`; };
  const drawn = () => { send.hidden = !field.value.trim(); send.disabled = sending; fit(); };
  const go = async () => {
    const text = field.value;
    if (sending) return;
    if (!text.trim()) { field.focus(); nudge(element); return; }
    sending = true;
    said.replaceChildren();
    drawn();
    // On its way, it is no longer half written; not sent, it is again.
    o.draft?.set('');
    // At once for most; a wait one would notice says what it is.
    const slow = window.setTimeout(() => said.replaceChildren(h('span', {class: 'muted'}, t('Sending…'))), 300);
    try {
      await o.send(text.trim());
      // What was written on meanwhile stays.
      if (field.value === text) field.value = ''; else o.draft?.set(field.value);
      clearTimeout(slow);
      if (said.querySelector('.muted')?.textContent === t('Sending…')) said.replaceChildren();
    } catch (e) {
      clearTimeout(slow);
      o.draft?.set(field.value || text);
      const again = h('button', {type: 'button', class: 'leads'}, t('Try again'));
      again.addEventListener('click', () => void go());
      said.replaceChildren(h('span', {class: 'failed', role: 'alert'}, t('Not sent.'), ' ', again), h('span', {class: 'muted'}, ' ', errorText(e)));
    } finally { sending = false; drawn(); }
  };
  field.value = o.draft?.get() ?? '';
  field.addEventListener('input', () => { o.draft?.set(field.value); drawn(); });
  field.addEventListener('keydown', (e) => {
    if (e.key !== 'Enter' || !(e.ctrlKey || e.metaKey) || e.isComposing) return;
    e.preventDefault();
    void go();
  });
  // Pressed, the keyboard stays where one writes, for the next.
  send.addEventListener('click', () => { void go(); field.focus({preventScroll: true}); });
  element.addEventListener('pointerdown', (e) => { if (e.target === element) { e.preventDefault(); field.focus({preventScroll: true}); } });
  // Measured once it stands on the page.
  const sized = new ResizeObserver(() => { if (field.isConnected) { drawn(); sized.disconnect(); } });
  sized.observe(field);
  return {element, field, say: (word) => said.replaceChildren(word)};
}
