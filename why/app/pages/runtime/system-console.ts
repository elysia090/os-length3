import {h} from '../../ui/dom.ts';
import {systemRelease} from '../../../prompt/browser-root.ts';
import {formatSystemPromptExit, openSystemPrompt} from '../../../../ricebox/distribution/runtime/console/client.ts';
import {rawTty} from '../../../../ricebox/everyday/terminal/raw-tty.ts';

const cols = 80, rows = 24;

export function systemConsole(): HTMLElement | null {
  const pin = systemRelease;
  if (!pin) return null;
  const output = h('div', {class: 'term-out', 'aria-label': 'Linux console output'});
  const line = h('input', {class: 'line-in', 'aria-label': 'Linux console input',
    type: 'text', autocomplete: 'off', autocapitalize: 'off', spellcheck: 'false'}) as HTMLInputElement;
  const status = h('p', {role: 'status', class: 'muted'});
  const open = h('button', {type: 'button', class: 'key'}, 'Open Linux console') as HTMLButtonElement;
  const end = h('button', {type: 'button', class: 'key'}, 'End Linux console') as HTMLButtonElement;
  const card = h('section', {class: 'slip system-console', 'aria-label': 'Linux system console'},
    h('h3', {}, 'Linux system console'),
    h('p', {class: 'muted'}, 'This guest is separate from Why repositories and has no workspace or host files.'),
    h('div', {class: 'keys'}, open, end), status, output, line);
  type Attempt = {abort: AbortController; tty?: ReturnType<typeof rawTty>; link?: ReturnType<typeof openSystemPrompt>;
    removal: MutationObserver};
  let active: Attempt | undefined;
  const capable = globalThis.isSecureContext && typeof Worker === 'function' && typeof WebAssembly === 'object';
  function phase(at: 'idle' | 'boot' | 'ready' | 'closing' | 'exit' | 'error', message: string) {
    status.dataset.phase = at;
    status.textContent = message;
    line.disabled = at !== 'ready';
    end.disabled = !active;
    open.disabled = !capable || !!active || at === 'closing';
  }
  async function close(current: Attempt, at: 'idle' | 'exit' | 'error', message: string) {
    if (active !== current) return;
    active = undefined;
    phase('closing', 'Closing the Linux guest…');
    current.removal.disconnect();
    current.abort.abort();
    try { current.tty?.close(); }
    catch { at = 'error'; message = 'The guest terminal could not finish drawing.'; }
    await current.link?.close();
    phase(at, message);
  }
  open.addEventListener('click', event => {
    if (!event.isTrusted || !capable || active) return;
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
      current.link = openSystemPrompt(new URL((import.meta as {env?: Record<string, string>}).env?.BASE_URL ?? '/', location.href), pin, cols, rows, {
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
