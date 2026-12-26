import {startMachine, virtioDisk} from '../../sods/src/sdk/index.ts';
import {promptControl, validPromptGeometry} from './prompt-system-control.ts';
import {promptWorkspace} from './prompt-system-workspace.ts';
import {loadSystemRelease} from './system-image.ts';
import {systemManifestPath, type SystemPromptActivation} from '../format/system-prompt-route.ts';

export interface SystemPromptPort {
  onmessage: ((event: {data: unknown}) => void) | null;
  postMessage(value: unknown, transfer?: Transferable[]): void;
}
const limit = 1 << 16, batch = 1024, inputLimit = 4096;
const pin = /^[a-f0-9]{64}$/;

function activation(value: unknown): SystemPromptActivation {
  const a = value as SystemPromptActivation;
  if (!a || a.type !== 'activate' ||
      Object.keys(a).length !== (Object.hasOwn(a, 'workspace') ? 5 : 4) ||
      !Object.hasOwn(a, 'releaseSha256') || !Object.hasOwn(a, 'cols') || !Object.hasOwn(a, 'rows') ||
      (Object.hasOwn(a, 'workspace') && a.workspace !== true) ||
      typeof a.releaseSha256 !== 'string' || !pin.test(a.releaseSha256) || !validPromptGeometry(a))
    throw new Error('Invalid system Prompt admission');
  return a;
}

/** Run one Linux machine in this Worker. Failure ends it; it cannot switch
 * loader, kernel, terminal, or data authority. */
export function serveSystemPrompt(port: SystemPromptPort, site: URL) {
  const release = new URL(systemManifestPath, site);
  const cancelled = new AbortController();
  const input = new Uint8Array(limit), output = new Uint8Array(batch);
  let head = 0, queued = 0, used = 0, sent = 0, pending = 0, status: number | undefined;
  let admission = false, ready = false, closed = false;
  let workspace: ReturnType<typeof promptWorkspace> | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let resume: (() => void) | undefined;
  let work = Promise.resolve();
  let deliver = () => {};
  const post = (message: unknown, transfer?: Transferable[]) => port.postMessage(message, transfer);
  const flush = () => {
    clearTimeout(timer); timer = undefined;
    if (!used || closed) return;
    if (!Number.isSafeInteger(sent + used) || pending + used > limit)
      throw new Error('Prompt output limit exceeded');
    const bytes = output.slice(0, used);
    sent += used; pending += used; used = 0;
    post({type: 'output', bytes, epoch: 0}, [bytes.buffer]);
  };
  const stop = () => {
    if (closed) return;
    closed = true;
    clearTimeout(timer);
    queued = used = 0;
    cancelled.abort();
    resume?.(); resume = undefined;
  };
  const fail = (error: unknown) => {
    if (closed) return;
    const message = error instanceof Error ? error.message : String(error);
    stop();
    post({type: 'error', message});
  };
  const beforeOutput = () => {
    cancelled.signal.throwIfAborted();
    if (pending + used < limit) return;
    flush();
    return new Promise<void>(resolve => { resume = resolve; })
      .then(() => cancelled.signal.throwIfAborted());
  };
  const outputByte = (byte: number) => {
    output[used++] = byte;
    if (used === batch) flush();
    if (used && timer === undefined) timer = setTimeout(() => {
      try { flush(); } catch (error) { fail(error); }
    }, 8);
  };
  const inputByte = (accepted: boolean) => {
    if (!ready || closed || !queued) return;
    if (!accepted) return input[head];
    head = (head + 1) & (limit - 1); --queued;
  };

  async function boot(value: unknown) {
    const a = activation(value);
    const controlPort = promptControl(a, event => {
      if (closed) return;
      if (event.type === 'exit') { status = event.status; ready = false; }
      else {
        flush();
        ready = true;
        post(event);
      }
    });
    if (a.workspace) workspace = promptWorkspace(
      challenge => post({type: 'workspace', challenge}), cancelled.signal);
    const {kernel, initramfs, compiler, command, ramBytes} = await loadSystemRelease(release, a.releaseSha256, cancelled.signal);
    const volume = await workspace?.open();
    try {
      cancelled.signal.throwIfAborted();
      const machine = await startMachine(compiler, {image: kernel, initrd: initramfs, commandLine: command, ramBytes,
        realtime: true, devices: volume ? [virtioDisk(volume)] : []});
      try {
        cancelled.signal.throwIfAborted();
        post({type: 'boot-assets'});
        const finished = new AbortController();
        deliver = () => {
          for (let byte; (byte = inputByte(false)) !== undefined && machine.receive(byte);) inputByte(true);
          for (let byte; (byte = controlPort.read(false)) !== undefined && machine.receive(byte, 1);) controlPort.read(true);
        };
        const how = await machine.live!({signal: AbortSignal.any([cancelled.signal, finished.signal]), async between() {
          for (let byte; (byte = machine.transmit()) !== undefined;) {
            const room = beforeOutput();
            if (room) await room;
            outputByte(byte);
          }
          for (let byte; (byte = machine.transmit(1)) !== undefined;) controlPort.write(Uint8Array.of(byte));
          if (status !== undefined) finished.abort();
          else deliver();
        }});
        if (how === 'halted' && status === undefined) throw new Error('Linux stopped');
      } finally { deliver = () => {}; machine.discard(); }
    } finally { await volume?.close(); }
    if (closed) return;
    controlPort.finish();
    if (status === undefined) throw new Error('Missing observed guest wait status');
    flush();
    post({type: 'output-boundary', sentBytes: sent});
    post({type: 'exit', status});
  }

  port.onmessage = ({data}) => {
    if (!data || typeof data !== 'object') return fail(new Error('Invalid system Prompt message'));
    const m = data as {type?: unknown; bytes?: unknown; n?: unknown};
    if (m.type === 'retire') {
      // Its workspace is written and let go before the page ends this Worker.
      stop();
      void work.then(() => post({type: 'retired'}));
      return;
    }
    if (closed) return;
    try {
      if (m.type === 'activate') {
        if (admission) throw new Error('System Prompt has one admission');
        admission = true;
        work = boot(m).catch(fail);
      } else if (m.type === 'workspace') {
        if (!workspace) throw new Error('This guest did not request a workspace');
        workspace.offer(m);
      } else if (m.type === 'input') {
        const bytes = m.bytes;
        if (!ready || !(bytes instanceof Uint8Array) || !bytes.length ||
            bytes.length > inputLimit || queued > limit - bytes.length)
          throw new Error('Unexpected system Prompt input');
        for (const byte of bytes) input[(head + queued++) & (limit - 1)] = byte;
        deliver();
      } else if (m.type === 'drained') {
        const n = m.n;
        if (typeof n !== 'number' || !Number.isSafeInteger(n) || n < 1 || n > pending)
          throw new Error('Invalid system Prompt output acknowledgement');
        pending -= n;
        const resolve = resume; resume = undefined; resolve?.();
      } else throw new Error('Unsupported system Prompt message');
    } catch (error) { fail(error); }
  };
}
