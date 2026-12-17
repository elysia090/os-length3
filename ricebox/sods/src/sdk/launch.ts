import type {CapturedInputs, OutputSink, RunOptions} from './contracts.ts';
import type {Engine} from './engine.ts';
import type {WorkTotals} from './work.ts';
import type {PreparationCache} from './learning.ts';

interface OutputObservation { write: OutputSink; take(): boolean }
interface ObservedOwner { work?: WorkTotals; learning?: PreparationCache }
// One owned process across budget stops, compilation requests, and host turns.
import {ownedDrive} from './engine.ts';
import {recordWork} from './work.ts';

export function observeOutput(write: OutputSink): OutputObservation {
  let wrote = false;
  return {
    write(fd,bytes) { wrote = true; return write(fd,bytes); },
    take() { const pending = wrote; wrote = false; return pending; }
  };
}

// The host gets a responsiveness target, not a prescribed guest-instruction
// quantum. An individual dispatch or synchronous host call can overrun it.
const hostTurnMilliseconds = 4;
const maxGrant = 0xffff_ffff;
// Stop codes from the resident engine ABI.
const STOP_BUDGET = 0;
const STOP_EXIT = 1;
const STOP_COMPILE = 6;
function estimateWorkGrant(workUnits: number, dispatchMs: number, headroom: number) {
  // With no measured work, offer the smallest grant. Grow no faster than what
  // the last real grant demonstrated, with bounded geometric exploration.
  const next = dispatchMs > 0 ? Math.floor(workUnits * headroom / dispatchMs) : maxGrant;
  return Math.max(1, Math.min(maxGrant, workUnits * 2, next));
}

export async function runProcess(process: Engine,state: ObservedOwner | undefined,inputs: CapturedInputs,output: OutputObservation,ordinaryOptions?: RunOptions): Promise<number> {
  process.start(inputs);
  process.enableEntry();
  if (state) process.linkedEntries();
  const record = state?.work ? recordWork(state.work,process,true) : undefined;
  if (ordinaryOptions?.files !== undefined) throw new TypeError('use the declared input namespace interface');
  // A task turn, not a resolved Promise, admits owner messages. The channel
  // is local to this run and is closed on every ordinary completion or error.
  let channel: MessageChannel | undefined, resume: (() => void) | undefined, remainingGrant = process.startupGrant();
  let hostDeadline = performance.now() + hostTurnMilliseconds;
  let sampledWork = 0, dispatchMs = 0;
  let workBeforeDispatch = process.executionUnits();
  const yieldToHost = () => new Promise<void>(resolve => {
    if (!channel) {
      channel = new MessageChannel();
      channel.port1.onmessage = () => { const next = resume; resume = undefined; next!(); };
    }
    resume = resolve;
    channel.port2.postMessage(null);
  });
  try {
    for (;;) {
      const dispatchStarted = performance.now();
      const stop = process[ownedDrive](remainingGrant, workBeforeDispatch);
      dispatchMs += performance.now() - dispatchStarted;
      const wrote = output.take();
      const units = process.executionUnits(), consumed = units - workBeforeDispatch;
      if (consumed < 0n || consumed > BigInt(remainingGrant))
        throw new Error("execution exceeded the supplied work budget");
      workBeforeDispatch = units;
      const workCharged = Number(consumed);
      sampledWork += workCharged;
      remainingGrant -= workCharged;
      record?.();
      if (stop.code === STOP_BUDGET || stop.code === STOP_COMPILE) {
        if (stop.code === STOP_COMPILE) {
          await process.compilePending();
          record?.();
        }
        const headroom = hostDeadline - performance.now();
        if (wrote || headroom <= 0 || (stop.code === STOP_BUDGET && remainingGrant !== 0)) {
          // In particular, a write at the exact budget limit is still a
          // real output checkpoint, not an ordinary exhausted grant.
          const grant = estimateWorkGrant(sampledWork,dispatchMs,hostTurnMilliseconds);
          await yieldToHost();
          hostDeadline = performance.now() + hostTurnMilliseconds;
          remainingGrant = grant;
          sampledWork = 0;
          dispatchMs = 0;
        } else if (remainingGrant === 0) {
          remainingGrant = estimateWorkGrant(sampledWork,dispatchMs,headroom);
          sampledWork = 0;
          dispatchMs = 0;
        }
        // A compilation stop with residual grant keeps it until a real host turn.
        continue;
      }
      if (stop.code === STOP_EXIT) return stop.exit;
      const reason = stop.cutRefusal ?? stop.code;
      throw new WebAssembly.RuntimeError(`guest execution stopped (${reason}) at 0x${stop.pc.toString(16)}`);
    }
  } finally {
    process.releaseLearning();
    channel?.port1.close();
    channel?.port2.close();
  }
}
