// A DOM/VT attachment for an external TTY. No session, storage, line
// discipline, OSC host actions or interpretation of application output.
import {guestScreen} from './screen.ts';
import {ScreenView} from './view.ts';

const cursor: Readonly<Record<string, string>> = {
  ArrowUp: 'A', ArrowDown: 'B', ArrowRight: 'C', ArrowLeft: 'D', Home: 'H', End: 'F',
};
const keys = new Map([
  ['Backspace', '\x7f'], ['Escape', '\x1b'], ['Delete', '\x1b[3~'], ['Enter', '\r'],
  ['PageUp', '\x1b[5~'], ['PageDown', '\x1b[6~'], ['Tab', '\t'],
]);

export function rawTty(output: HTMLElement, line: HTMLInputElement, cols: number, rows: number,
    send: (bytes: Uint8Array) => void, signal: AbortSignal, failed: () => void) {
  let frame = 0, sealed = false, composing = false;
  const write = (text: string) => {
    if (line.disabled || signal.aborted || sealed || !text) return;
    const bytes = encode.encode(text);
    if (bytes.length <= 4096) send(bytes);
  };
  const encode = new TextEncoder(), decode = new TextDecoder();
  const model = guestScreen(cols, rows, write), view = new ScreenView(model);
  model.newline = false; // The guest's tty owns CR/LF processing.
  view.element.setAttribute('aria-live', 'off');
  output.dataset.grid = cols + 'x' + rows;
  output.replaceChildren(view.element);
  view.draw();
  const listen = {signal};
  const draw = () => { frame = 0; view.draw(); };
  const schedule = () => {
    if (!frame) frame = requestAnimationFrame(() => { try { draw(); } catch { failed(); } });
  };
  function commitText() {
    const text = line.value;
    line.value = '';
    if (!/[\r\n]/.test(text)) write(text);
  }
  line.addEventListener('input', event => {
    if (event.isTrusted && !composing && !(event as InputEvent).isComposing) commitText();
  }, listen);
  line.addEventListener('compositionstart', event => { if (event.isTrusted) composing = true; }, listen);
  line.addEventListener('compositionend', event => {
    if (!event.isTrusted) return;
    composing = false;
    queueMicrotask(() => { if (!composing && document.activeElement === line) commitText(); });
  }, listen);
  line.addEventListener('blur', () => { composing = false; line.value = ''; }, listen);
  line.addEventListener('paste', event => {
    if (!event.isTrusted || line.disabled || sealed) return;
    event.preventDefault();
    const text = event.clipboardData?.getData('text/plain') ?? '';
    if (/[\r\n]/.test(text) && !model.bracketed) return;
    write(model.bracketed && text ? '\x1b[200~' + text + '\x1b[201~' : text);
  }, listen);
  line.addEventListener('keydown', event => {
    if (!event.isTrusted || line.disabled || sealed || composing || event.isComposing || event.altKey || event.metaKey) return;
    if (event.ctrlKey) {
      const key = event.key.toLowerCase();
      if (event.shiftKey || !/^[a-z]$/.test(key) || key === 'v') return;
      event.preventDefault();
      write(String.fromCharCode(key.charCodeAt(0) - 0x60));
      return;
    }
    if (event.key === 'Tab' && event.shiftKey) return;
    const direction = Object.hasOwn(cursor, event.key) ? cursor[event.key] : undefined;
    const bytes = direction ? '\x1b' + (model.appCursor ? 'O' : '[') + direction : keys.get(event.key);
    if (bytes !== undefined) { event.preventDefault(); write(bytes); }
  }, listen);
  return {
    output(bytes: Uint8Array) { model.write(decode.decode(bytes, {stream: true})); schedule(); },
    boundary() {
      sealed = true;
      model.write(decode.decode());
      model.discardPartial();
      schedule();
    },
    close() {
      if (frame) cancelAnimationFrame(frame);
      line.value = '';
      draw();
    },
  };
}
