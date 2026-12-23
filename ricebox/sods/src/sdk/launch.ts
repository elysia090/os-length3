import type {CapturedInputs, OutputSink, RunOptions} from './contracts.ts';
import {defaultWorkGrant, ownedDrive, STOP, type Engine} from './engine.ts';
import {recordWork, type WorkTotals} from './work.ts';

// The source determines whether we can link learned entries and who counts them.
type Source =
  | {kind: 'elf'}
  | {kind: 'image'; work: WorkTotals; options: RunOptions}
  | {kind: 'wasm'; options: RunOptions};

interface OutputObservation { write: OutputSink; take(): boolean }

const hostTurnMilliseconds = 4;
const host = globalThis as {setImmediate?: (task: () => void) => unknown};

/** Run a fresh process, preserving its grant across compilation stops. */
export async function runProcess(
  process: Engine, inputs: CapturedInputs, output: OutputObservation, source: Source,
): Promise<number> {
  let channel: MessageChannel | undefined;
  try {
    process.start(inputs);
    process.enableEntry();
    if (source.kind !== 'wasm') process.linkedEntries();
    const record = source.kind === 'image' ? recordWork(source.work, process, true) : undefined;
    if (source.kind !== 'elf' && source.options.files !== undefined)
      throw new TypeError('use the declared input namespace interface');

    let grant = process.startupGrant();
    let left = grant;
    let deadline = performance.now() + hostTurnMilliseconds;
    let dispatchMs = 0;
    let measured = grant;
    let batched = false;
    let units = process.executionUnits();

    for (;;) {
      const started = performance.now();
      const stop = process[ownedDrive](left, units);
      dispatchMs += performance.now() - started;
      const wrote = output.take();
      const current = process.executionUnits();
      const charged = current - units;
      if (charged < 0n || charged > BigInt(left))
        throw new Error('execution exceeded the supplied work budget');
      units = current;
      left -= Number(charged);
      record?.();

      if (stop.code === STOP.exit) return stop.exit;
      if (stop.code === STOP.compile) {
        await process.compilePending();
        record?.();
      } else if (stop.code !== STOP.budget) {
        const reason = stop.cutRefusal ?? stop.code;
        throw new WebAssembly.RuntimeError(`guest execution stopped (${reason}) at 0x${stop.pc.toString(16)}`);
      }

      // A host turn and a work grant are independent. Waiting for code
      // can cross the deadline. Resume the remaining grant so compiler
      // latency cannot split the same guest prefix at a different PC.
      const timeLeft = deadline - performance.now();
      const turn = wrote || timeLeft <= 0 || (stop.code === STOP.budget && left > 0);
      if (turn) {
        await yieldToHost();
        deadline = performance.now() + hostTurnMilliseconds;
      }
      if (stop.code === STOP.compile && !wrote && left > 0) continue;
      if (!batched) measured = estimateWorkGrant(grant - left, dispatchMs, turn ? hostTurnMilliseconds : timeLeft);
      // A proved, silent interval can run in one grant. A long jump
      // provides no evidence that ordinary instructions run that fast.
      const batch = process.nextGrant();
      batched = batch !== 0;
      grant = batch || measured;
      left = grant;
      dispatchMs = 0;
    }
  } finally {
    process.releaseLearning();
    channel?.port1.close();
    channel?.port2.close();
  }

  // A real task turn lets the owner deliver messages between guest writes.
  // Node's check phase follows its poll phase, so port messages arrive
  // first; a MessageEvent there would load a fetch stack on first use.
  function yieldToHost() {
    return new Promise<void>(resolve => {
      if (host.setImmediate) { host.setImmediate(resolve); return; }
      channel ??= new MessageChannel();
      channel.port1.onmessage = () => resolve();
      channel.port2.postMessage(null);
    });
  }
}

function estimateWorkGrant(used: number, ms: number, headroom: number) {
  // A short cold dispatch includes host scheduling and lazy compilation.
  // Grow by at most twice the paid work until we have a normal sample.
  // The clock can then size larger grants. Explicit budgets stay untouched.
  const max = 0xffff_ffff;
  const estimate = ms > 0 ? Math.floor(used * headroom / ms) : max;
  return Math.max(1, Math.min(max, used * 2, Math.max(defaultWorkGrant, estimate)));
}

export function observeOutput(write: OutputSink): OutputObservation {
  let wrote = false;
  return {
    write(fd, bytes) { wrote = true; return write(fd, bytes); },
    take() { const pending = wrote; wrote = false; return pending; },
  };
}
