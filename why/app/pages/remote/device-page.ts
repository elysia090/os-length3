import {h} from '../../ui/dom.ts';
import {t} from '../../../text/i18n.ts';
import * as remote from '../../../shipto/connection.ts';
import {signInBox} from '../kit/sign-in.ts';
import {button} from '../kit/remote-parts.ts';
import {errorText} from '../../../api/errors.ts';

// The page a device's code opens (?device&user_code=…): why or the app asks
// to join this account. The person signs in here if not already (and comes
// back here from the provider), sees which device asks and its code, and
// lets it in or not. Remote's Devices takes a code the same way (joining).

const client = (id: string) => (id === 'why' ? t('why, in a terminal') : id === 'length3-app' ? t('The app') : id);

/** The page for the code `given` (none: it is typed here first). */
export function devicePage(given: string): HTMLElement {
  const body = h('div', {class: 'lines'});
  const page = h('main', {class: 'alone'}, h('section', {class: 'slip sign-in', 'aria-labelledby': 'device-title'}, h('h1', {id: 'device-title'}, t('Let a device in')), body));
  joining(body, given, (text) => body.replaceChildren(h('p', {}, text), h('p', {class: 'muted'}, t('You can close this tab.'))));
  return page;
}

/** Where the steps are: the code to type, which device asks (to let in or not), or what came of it. */
type JoinStep = 'code' | 'asking' | 'done';

/**
 * A device's code taken in `body`, step by step, as the page its link opens does it and Remote's Devices: the code
 * (typed, none `given`), signing in when no one is, which device asks and its code, then Connect or Refuse; `finish`
 * says what came of it in `body`, and `stepped` hears each step as it is shown.
 */
export function joining(body: HTMLElement, given: string, finish: (text: string) => void, stepped: (s: JoinStep) => void = () => {}) {
  let code = given.trim().toUpperCase();
  const error = h('p', {class: 'failed', role: 'alert'});
  const done = (text: string) => { finish(text); stepped('done'); };
  const ask = async () => {
    if (!code) { body.replaceChildren(...typing((typed) => { code = typed; void ask(); })); stepped('code'); return; }
    if (!remote.connection() && !(await remote.claim())) {
      body.replaceChildren(signInBox(() => void ask(), remote.signedInURL()));
      return;
    }
    let who: {clientId: string; status: string};
    try { who = await remote.deviceAsking(code); } catch (e) {
      // The device flow's own words (invalid_request, expired_token) are not for reading: said as what they mean, and
      // the way on, another code.
      const why = errorText(e);
      const typed = code;
      code = '';
      body.replaceChildren(...typing((next) => { code = next; void ask(); }, typed, /^[a-z_]+$/.test(why) ? t('No device waits with this code. It may have run out: the device can show a new one.') : why));
      stepped('code');
      return;
    }
    body.replaceChildren(...letIn(code, who.clientId, error, done));
    stepped('asking');
  };
  void ask();
}

/** The code the device shows, typed here; `was`, the one that did not do, and why. */
function typing(next: (code: string) => void, was = '', why = ''): Node[] {
  const failed = h('p', {class: 'failed', role: 'alert', id: 'code-failed'}, why);
  const field = h('input', {class: 'line-in mono', value: was, 'aria-label': t('The device’s code'), 'aria-describedby': 'code-failed', autocomplete: 'off', autocapitalize: 'characters', spellcheck: 'false'}) as HTMLInputElement;
  const go = () => { const code = field.value.trim().toUpperCase(); if (code) next(code); else field.focus(); };
  const on = button(t('Next'));
  if (why) { field.setAttribute('aria-invalid', 'true'); queueMicrotask(() => field.select()); }
  on.addEventListener('click', go);
  field.addEventListener('input', () => { failed.textContent = ''; field.removeAttribute('aria-invalid'); });
  field.addEventListener('keydown', (e) => { if (e.key === 'Enter' && !e.isComposing) go(); });
  return [h('p', {}, t('Write the code it shows.')), field, failed, h('div', {class: 'keys'}, on)];
}

/** Which device asks (`clientId`) and its code, to check against the device's; let in or refused, then `finish`. */
function letIn(code: string, clientId: string, error: HTMLElement, finish: (text: string) => void): Node[] {
  const yes = button(t('Let it in'), 'go'), no = button(t('Refuse'));
  const answer = (b: HTMLButtonElement, act: () => Promise<unknown>, said: string) => b.addEventListener('click', async () => {
    yes.disabled = no.disabled = true;
    error.textContent = '';
    // Refused only once the Remote says so; until then the device could still be let in.
    try { await act(); finish(said); } catch (e) { error.textContent = errorText(e); yes.disabled = no.disabled = false; }
  });
  answer(yes, () => remote.approveDevice(code), t('It is in. Go on there.'));
  answer(no, () => remote.denyDevice(code), t('Refused.'));
  return [h('p', {}, t('{client} asks to come in. Does it show the same code?', {client: client(clientId)})), h('p', {class: 'head device-code'}, code), error, h('div', {class: 'keys'}, yes, no)];
}
