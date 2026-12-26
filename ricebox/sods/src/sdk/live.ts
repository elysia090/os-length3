/** A machine that runs in real time beside its host: it works in short
 * slices, waits when the guest does, and serves the guest's devices. */
import type {Engine} from './engine.ts';
import {STOP} from './engine.ts';
import type {EngineExports} from './abi.ts';

export interface LiveOptions {
  signal?: AbortSignal;
  /** Called each time the guest has nothing to do until something arrives
   * or the given time passes, in milliseconds. */
  idle?(milliseconds: number): void;
  /** Called after each stretch of work. A promise holds the guest back until it resolves. */
  between?(): void | Promise<void>;
  /** Longest stretch of work before the host's other tasks get a turn, in milliseconds. */
  slice?: number;
}
export interface Live {
  /** Runs until the machine halts for good or the signal ends it. */
  run(options?: LiveOptions): Promise<'halted' | 'aborted'>;
  /** Something for the guest arrived from outside a device request. */
  wake(): void;
}

/** Seconds from 1970 to the epoch of the machine's clock. */
const MILLENNIUM = 946_684_800;

export function live(e: EngineExports, cpu: Pick<Engine, 'run' | 'compilePending'>, serve: () => boolean): Live {
  if (!e.sods_live || !e.sods_idle || !e.sods_elapse) throw new TypeError('clock ABI unavailable');
  // A machine that already follows a clock keeps the one it has.
  const rate = Number(e.sods_live(BigInt(Math.floor(Date.now() / 1000) - MILLENNIUM))) / 1000;
  if (!rate) throw new TypeError('the machine has no clock');
  const units = () => e.sods_work(10);
  let woken = false, arrived = () => {}, running = false;
  const wake = () => { woken = true; arrived(); };
  async function run({signal, idle, between, slice = 8}: LiveOptions = {}) {
    if (running) throw new Error('the machine is running');
    running = true;
    const channel = new MessageChannel();
    // Other tasks of this thread, such as its messages, run in between.
    const others = () => new Promise<void>(resolve => {
      channel.port1.onmessage = () => resolve();
      channel.port2.postMessage(0);
    });
    let origin = performance.now(), base = units(), budget = 250_000, turn = origin;
    const catchUp = () => {
      const now = performance.now(), due = base + BigInt(Math.floor((now - origin) * rate)), at = units();
      if (due > at) e.sods_elapse!(due - at);
      else { origin = now; base = at; } // it outran its clock, which cannot go back
    };
    signal?.addEventListener('abort', wake);
    try {
      for (;;) {
        if (signal?.aborted) return 'aborted';
        const start = performance.now();
        catchUp();
        const {code, pc} = cpu.run(budget);
        const held = between?.();
        if (held) await held;
        if (code === STOP.compile) await cpu.compilePending();
        else if (code === STOP.device) serve();
        else if (code === STOP.halt) {
          const left = e.sods_idle!();
          if (left === -2n) return 'halted';
          // Nothing to wait for when `between` has just delivered something.
          if (left !== 0n) {
            woken = false;
            const wait = left < 0n ? Infinity : Number(left) / rate;
            idle?.(wait);
            if (!woken) await new Promise<void>(resolve => {
              const timer = wait === Infinity ? undefined : setTimeout(resolve, wait);
              arrived = () => { clearTimeout(timer); resolve(); };
            });
            arrived = () => {};
            turn = performance.now();
            continue;
          }
        } else if (code !== STOP.budget) throw new Error(`Linux stopped (${code}) at 0x${pc?.toString(16)}`);
        else {
          const spent = performance.now() - start;
          budget = Math.max(50_000, Math.min(1 << 28, Math.floor(budget * Math.min(2, slice / Math.max(spent, 0.1)))));
        }
        if (performance.now() - turn >= slice / 2) { await others(); turn = performance.now(); }
      }
    } finally {
      running = false;
      signal?.removeEventListener('abort', wake);
      channel.port1.close();
    }
  }
  return {run, wake};
}
