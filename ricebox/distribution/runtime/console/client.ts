// The browser side of one authenticated Linux terminal. Only READY opens
// input; boot text and VT escapes never carry lifecycle or host authority.
import {systemWorkerPath, waitStatus, type SystemPromptActivation} from '../../format/system-prompt-route.ts';

export interface SystemTerminalView {
  booting(): void;
  ready(): void;
  output(bytes: Uint8Array): void;
  boundary(): void;
  exit(status: number): void;
  failed(message: string): void;
}

// Presentation only: the Worker receipt still carries the raw wait status.
export function formatSystemPromptExit(status: number): string {
  if (!Number.isInteger(status) || status < 0 || status > 0xffff || !waitStatus(status))
    throw new Error('Invalid final Linux guest wait status.');
  const signal = status & 0x7f;
  return signal ? `Linux guest terminated by signal ${signal}.` : `Linux guest exited with code ${status >>> 8}.`;
}

/** The one Worker of a staged site, by its place there and not by this module's. */
function systemWorker(site: URL): Worker {
  if (site.origin !== location.origin || !/^https?:$/.test(site.protocol) ||
      site.username || site.password || site.search || site.hash || !site.pathname.endsWith('/')) {
    throw new Error('Invalid system Prompt site');
  }
  return new Worker(new URL(systemWorkerPath, site), {type: 'module'});
}

export function openSystemPrompt(site: URL, releaseSha256: string, cols: number, rows: number,
    view: SystemTerminalView, file?: FileSystemFileHandle, authenticationMs = 30_000) {
  if (!/^[a-f0-9]{64}$/.test(releaseSha256)) throw new Error('Invalid system Prompt release pin');
  const worker = systemWorker(site);
  const listeners = new AbortController(), options = {signal: listeners.signal};
  let stage: 'auth' | 'workspace' | 'boot' | 'ready' | 'boundary' | 'exit' | 'failed' | 'closed' = 'auth';
  let received = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const fail = (message: string) => {
    if (stage === 'closed' || stage === 'failed') return;
    stage = 'failed';
    clearTimeout(timer);
    view.failed(message);
  };
  /** Let the Worker finish with its workspace, for a second at most, and end it. */
  const close = async () => {
    if (stage === 'closed') return;
    stage = 'closed';
    clearTimeout(timer);
    listeners.abort();
    try {
      await new Promise<void>(done => {
        const late = setTimeout(done, 1_000);
        const over = () => { clearTimeout(late); done(); };
        worker.addEventListener('message', ({data}) => { if (data?.type === 'retired') over(); });
        worker.addEventListener('error', over);
        worker.postMessage({type: 'retire'});
      });
    } finally { worker.terminate(); }
  };
  function send(bytes: Uint8Array) {
    if (stage !== 'ready' || !bytes.length || bytes.length > 4096) return false;
    try { worker.postMessage({type: 'input', bytes}); return true; }
    catch { fail('The guest Worker failed.'); return false; }
  }
  const detail = (error: unknown) => error instanceof Error ? error.message : String(error);
  const unexpected = () => { throw new Error('Unexpected system Prompt receipt'); };
  worker.addEventListener('message', ({data}) => {
    if (stage === 'closed' || stage === 'failed') return;
    try {
      switch (data?.type) {
        case 'workspace':
          if (stage !== 'auth' || !file || !/^[a-f0-9]{32}$/.test(data.challenge)) return unexpected();
          stage = 'workspace';
          worker.postMessage({type: 'workspace', challenge: data.challenge, file});
          break;
        case 'boot-assets':
          if (stage !== (file ? 'workspace' : 'auth')) return unexpected();
          stage = 'boot';
          clearTimeout(timer);
          timer = setTimeout(() => fail('Linux did not make the guest terminal ready.'), 900_000);
          view.booting();
          break;
        case 'ready':
          if (stage !== 'boot') return unexpected();
          stage = 'ready';
          clearTimeout(timer);
          view.ready();
          break;
        case 'output':
          if ((stage !== 'boot' && stage !== 'ready') || data.epoch !== 0 ||
              !(data.bytes instanceof Uint8Array) || !data.bytes.length) return unexpected();
          received += data.bytes.length;
          if (!Number.isSafeInteger(received)) return unexpected();
          view.output(data.bytes);
          worker.postMessage({type: 'drained', n: data.bytes.length});
          break;
        case 'output-boundary':
          if (stage !== 'ready' || data.sentBytes !== received) throw new Error('Guest terminal output was incomplete');
          stage = 'boundary';
          view.boundary();
          break;
        case 'exit':
          if (stage !== 'boundary' || !Number.isInteger(data.status) || data.status < 0 || data.status > 0xffff)
            return unexpected();
          stage = 'exit';
          view.exit(data.status);
          break;
        case 'error':
          fail('The Linux guest failed: ' + String(data.message));
          break;
        default:
          unexpected();
      }
    } catch (error) { fail(detail(error)); }
  }, options);
  const failed = () => fail('The guest Worker failed.');
  worker.addEventListener('error', failed, options);
  worker.addEventListener('messageerror', failed, options);
  timer = setTimeout(() => fail('Terminal startup timed out at system authentication.'), authenticationMs);
  try {
    worker.postMessage({type: 'activate', releaseSha256, cols, rows,
      ...(file && {workspace: true as const})} satisfies SystemPromptActivation);
  } catch (error) { void close(); throw error; }
  return {send, close};
}
