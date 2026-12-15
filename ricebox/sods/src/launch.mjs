// One owned process across budget stops, compilation requests, and host turns.
import {ownedDrive} from './engine.mjs';
import {recordWork} from './work.mjs';

export function observeOutput(write) {
  let wrote = false;
  return {
    write(fd,bytes) { wrote = true; return write(fd,bytes); },
    pending() { return wrote; },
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
function estimateWorkGrant(workUnits, dispatchMs, headroom) {
  // With no measured work, offer the smallest grant. Grow no faster than what
  // the last real grant demonstrated, with bounded geometric exploration.
  const next = dispatchMs > 0 ? Math.floor(workUnits * headroom / dispatchMs) : maxGrant;
  return Math.max(1, Math.min(maxGrant, workUnits * 2, next));
}

export async function runProcess(process,state,inputs,output,ordinaryOptions) {
  process.start(inputs);
  process.enableEntry();
  if (state) process.linkedEntries();
  const record = state?.work ? recordWork(state.work,process,true) : undefined;
  if (ordinaryOptions?.files !== undefined) throw new TypeError('use the declared input namespace interface');
  // A task turn, not a resolved Promise, admits owner messages. The channel
  // is local to this run and is closed on every ordinary completion or error.
  let channel, resume, remainingGrant = process.startupGrant();
  let hostDeadline = performance.now() + hostTurnMilliseconds;
  let sampledWork = 0, dispatchMs = 0;
  let workBeforeDispatch = process.executionUnits();
  const yieldToHost = () => new Promise(resolve => {
    if (!channel) {
      channel = new MessageChannel();
      channel.port1.onmessage = () => { const next = resume; resume = undefined; next(); };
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
      throw new WebAssembly.RuntimeError(`guest execution stopped (${stop.code}) at 0x${stop.pc.toString(16)}`);
    }
  } finally {
    process.releaseLearning();
    channel?.port1.close();
    channel?.port2.close();
  }
}
