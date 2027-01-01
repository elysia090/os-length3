import {h} from '../../ui/dom.ts';
import {t} from '../../../text/i18n.ts';
import {errorText} from '../../../api/errors.ts';
import {agentKey, forgetAgentKey, giveAgentKey, onAgentKey, type Shown} from '../../../device/agent-key.ts';
import {isNative} from '../../../api/host.ts';
import {wrong} from '../kit/common.ts';
import {openMenu} from '../kit/menu.ts';

/** The one key the Agent answers with, whoever made the model it opens: given in a line, shown by its two ends once it is kept. */
export function agentKeyPage(): HTMLElement {
  const slip = h('section', {class: 'slip agent-key', 'aria-labelledby': 'agent-title'});
  const paint = (k: Shown | null) => slip.replaceChildren(h('h3', {id: 'agent-title'}, t('The Agent’s key')), ...(k ? kept(k) : given()), h('p', {class: 'muted agent-where'}, where(k)));
  void agentKey().then(paint);
  const stop = onAgentKey((k) => { if (!slip.isConnected && slip.childElementCount) stop(); else paint(k); });
  return slip;
}

/** Where it is kept, as it is: the device's keyring, or in a browser sealed by one's passkey, or as given. */
const where = (k: Shown | null) => isNative || !k ? t('It stays on this device: not in your dotfiles, and never sent to the Remote.')
  : k.sealed ? t('Sealed by your passkey in this browser and opened once a visit. Never sent to the Remote.')
    : t('Kept in this browser as you gave it. With a passkey on your Remote it is sealed.');

function kept(k: Shown): Node[] {
  const remove = h('button', {type: 'button', class: 'key'}, t('Remove')) as HTMLButtonElement;
  remove.addEventListener('click', () => openMenu(remove, t('Remove'), []).ask({says: [t('The Agent stops answering, and the key is not shown again. You give it anew from where you got it.')], verb: t('Remove'), act: forgetAgentKey}));
  return [h('p', {class: 'agent-kept'}, h('span', {class: 'mono'}, k.shown), h('span', {class: 'muted'}, k.model)), h('div', {class: 'keys'}, remove)];
}

function given(): Node[] {
  const field = h('input', {class: 'line-in mono', type: 'password', autocomplete: 'off', spellcheck: 'false', 'aria-label': t('The Agent’s key'), placeholder: t('Paste the key')}) as HTMLInputElement;
  const use = h('button', {type: 'button', class: 'key'}, t('Use')) as HTMLButtonElement, said = h('p', {role: 'status'});
  const go = async () => {
    if (use.disabled) return;
    if (!field.value.trim()) { field.focus(); return; }
    use.disabled = field.disabled = true;
    said.className = 'muted';
    const slow = setTimeout(() => { said.textContent = t('Trying it…'); }, 300);
    try { await giveAgentKey(field.value); } catch (e) {
      use.disabled = field.disabled = false;
      said.className = 'failed';
      wrong(field, said.textContent = e instanceof TypeError ? t('The Agent does not answer.') : errorText(e));
    } finally { clearTimeout(slow); }
  };
  use.addEventListener('click', () => void go());
  field.addEventListener('input', () => { said.textContent = ''; });
  field.addEventListener('keydown', (e) => { if (e.key === 'Enter' && !e.isComposing) { e.preventDefault(); void go(); } });
  return [field, said, h('div', {class: 'keys'}, use)];
}
