import {h} from '../../ui/dom.ts';
import {systemRelease} from '../../../prompt/browser-root.ts';
import {formatSystemPromptExit, openSystemPrompt} from '../../../../ricebox/distribution/runtime/system-prompt-client.ts';
import {rawTty} from '../../../../ricebox/everyday/terminal/raw-tty.ts';

const cols = 80, rows = 24;

export function systemConsole(): HTMLElement | null {
  const pin = systemRelease;
  if (!pin) return null;
  const output = h('div', {class: 'term-out', 'aria-label': 'Linux console output'});
  const line = h('input', {class: 'line-in', 'aria-label': 'Linux console input',
    type: 'text', autocomplete: 'off', autocapitalize: 'off', spellcheck: 'false'}) as HTMLInputElement;
  const status = h('p', {role: 'status', class: 'muted small'});
  const open = h('button', {type: 'button', class: 'runtime-button'}, 'Open Linux console') as HTMLButtonElement;
  const end = h('button', {type: 'button', class: 'runtime-button'}, 'End Linux console') as HTMLButtonElement;
  const card = h('section', {class: 'section', 'aria-label': 'Linux system console'},
    h('h2', {}, 'Linux system console'),
    h('p', {class: 'muted small'}, 'This guest is separate from Why repositories and has no workspace or host files.'),
    h('div', {}, open, end), status, output, line);
  type Attempt = {abort: AbortController; tty?: ReturnType<typeof rawTty>; link?: ReturnType<typeof openSystemPrompt>;
    removal: MutationObserver};
  let active: Attempt | undefined, reload = false;
  const capable = globalThis.isSecureContext && typeof Worker === 'function' && typeof WebAssembly === 'object';
  function phase(at: 'idle' | 'boot' | 'ready' | 'closing' | 'exit' | 'error', message: string) {
    status.dataset.phase = at;
    status.textContent = message;
    line.disabled = at !== 'ready';
    end.disabled = !active;
    open.disabled = !capable || !!active || reload || at === 'closing';
  }
  async function close(current: Attempt, at: 'idle' | 'exit' | 'error', message: string) {
    if (active !== current) return;
    active = undefined;
    phase('closing', 'Closing the Linux guest…');
    current.removal.disconnect();
    current.abort.abort();
    try { current.tty?.close(); }
    catch { at = 'error'; message = 'The guest terminal could not finish drawing.'; }
    const retired = await current.link?.close();
    if (retired && (retired.admission !== 'acknowledged' || retired.failures.length)) {
      reload = true;
      phase('error', message + ' Worker retirement was not confirmed. Reload before trying again.');
    } else phase(at, message);
  }
  open.addEventListener('click', event => {
    if (!event.isTrusted || !capable || reload || active) return;
    const abort = new AbortController();
    const current: Attempt = active = {abort, removal: new MutationObserver(() => {
      if (!card.isConnected) void close(current, 'idle', 'Linux guest closed.');
    })};
    phase('boot', 'Checking the Linux capsule…');
    const failed = (message: string) => { void close(current, 'error', message); };
    try {
      current.removal.observe(document, {subtree: true, childList: true});
      window.addEventListener('pagehide', () => { void close(current, 'idle', 'Linux guest closed.'); },
        {signal: abort.signal, once: true});
      const tty = current.tty = rawTty(output, line, cols, rows, bytes => current.link?.send(bytes),
        abort.signal, () => failed('The guest terminal could not finish drawing.'));
      current.link = openSystemPrompt(new URL(import.meta.env.BASE_URL, location.href), pin, cols, rows, {
        booting: () => phase('boot', 'Booting Linux…'),
        ready: () => phase('ready', 'Connected to the Linux guest.'),
        output: tty.output,
        boundary() { tty.boundary(); phase('closing', 'Linux guest is exiting…'); },
        exit: status => { void close(current, 'exit', formatSystemPromptExit(status)); },
        failed,
      });
    } catch (error) { failed(error instanceof Error ? error.message : String(error)); }
  });
  end.addEventListener('click', event => {
    if (event.isTrusted && active) void close(active, 'idle', 'Linux guest closed.');
  });
  phase(capable ? 'idle' : 'error', capable ? 'Linux guest is not running.' : 'Use a browser with secure module Workers.');
  return card;
}
