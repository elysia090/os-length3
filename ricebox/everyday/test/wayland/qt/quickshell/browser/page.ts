import {createRoot} from '../../../../../../distribution/runtime/root.ts';
import {quickshellStart} from './start.ts';
import {mountGuestSurface, surfaceFromMirror} from '../../../../../src/surface.ts';
import {lendRaster, rasterFile} from '../../../support/mirror-raster.ts';

const canvas = document.querySelector('canvas')!;
const pointer = new URLSearchParams(location.search).get('pointer') === '1';
const status = document.querySelector<HTMLElement>('#status')!;
const receipt = document.querySelector<HTMLElement>('#receipt')!;
const resize = document.querySelector<HTMLButtonElement>('#resize')!;
const close = document.querySelector<HTMLButtonElement>('#close')!;
/** A file beside the root, as the runner pinned it. */
async function pinned(path: string, pins: Record<string, string>): Promise<Uint8Array> {
  const response = await fetch('/' + path);
  if (!response.ok) throw new Error(`Cannot read Quickshell fixture ${path}`);
  const bytes = new Uint8Array(await response.arrayBuffer());
  const digest = Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', bytes)), byte => byte.toString(16).padStart(2, '0')).join('');
  if (digest !== pins[path]) throw new Error(`Changed Quickshell fixture ${path}`);
  return bytes;
}
const answer = await fetch('/pins.json');
if (!answer.ok) throw new Error('Missing Quickshell fixture pins');
const pins = await answer.json() as Record<string, string>;
if (pointer !== Object.hasOwn(pins, 'pointer.qml')) throw new Error('Quickshell fixture lane does not match its pins');
const [listener, utc, qml] = await Promise.all([pinned('listener', pins), pinned('utc', pins), pointer ? pinned('pointer.qml', pins) : undefined,
  pinned('web/webroot.json', pins)]);
const root = createRoot({base: '/web/', usedKey: 'quickshell-proof-used', message: key => key, missing: () => 'No Quickshell root', errorText: String});
const worker = root.worker(await root.load());
const source = surfaceFromMirror({worker, file: rasterFile, maxEncodedBytes: 16 + 64 * 48 * 4,
  decode(bytes) {
    const frame = lendRaster(bytes);
    return frame && {serial: frame.sequence, width: frame.width, height: frame.height, rgba: frame.pixels};
  },
  ...(pointer && {encodePointer: ({x, y}: {x: number; y: number}) => {
    status.dataset.pointerContacts = String(Number(status.dataset.pointerContacts ?? 0) + 1);
    return Uint8Array.of(1, x, y);
  }}),
  encodeResize: ({width, height}) => Uint8Array.of(2, width, height),
});
const surface = mountGuestSurface({canvas, source, viewport: document.querySelector<HTMLElement>('#viewport')!,
  limits: {width: 64, height: 48, bytes: 64 * 48 * 4}});

function finish(phase: 'closed' | 'error', message: string) {
  surface.close();
  worker.terminate();
  resize.disabled = close.disabled = true;
  status.dataset.phase = phase;
  status.textContent = message;
}
let said = '';
const decoder = new TextDecoder();
worker.addEventListener('message', ({data}) => {
  if (data.type === 'output') {
    said = (said + decoder.decode(data.bytes, {stream: true})).slice(-16_384);
    worker.postMessage({type: 'drained', n: data.bytes.length});
  }
  const frame = source.current;
  if (data.type === 'changes' && frame) {
    canvas.style.width = `${frame.width * 8}px`;
    canvas.style.height = `${frame.height * 8}px`;
    canvas.dataset.sequence = String(frame.serial);
    resize.disabled = pointer || frame.serial !== 1;
    close.disabled = false;
    status.dataset.phase = 'frame';
    status.textContent = `Guest frame ${frame.serial}`;
  }
  if (data.type === 'exit' || data.type === 'error') {
    receipt.textContent = said;
    if (data.type === 'exit' && data.status === 0) finish('closed', 'Quickshell and its display ended');
    else finish('error', data.message ?? `The guest ended with status ${data.status}`);
  }
});
worker.addEventListener('error', event => finish('error', event.message));
worker.addEventListener('messageerror', () => finish('error', 'Could not decode guest Worker message'));
resize.onclick = () => surface.resize(47, 19);
close.onclick = () => {
  resize.disabled = close.disabled = true;
  worker.postMessage({type: 'input', bytes: Uint8Array.of(3, 0, 0)});
};
window.addEventListener('pagehide', () => { surface.close(); worker.terminate(); }, {once: true});

worker.postMessage(quickshellStart({listener, utc, qml}));
