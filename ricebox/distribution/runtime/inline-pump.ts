// The scheduler deadline and the reason shown to the host are independent.
import type {Pumped} from '../../tslinux/index.ts';

interface PumpHost<Owner extends object> {
  current(owner: Owner): boolean;
  run(owner: Owner): Pumped | null;
  publish(owner: Owner, result: Pumped): void;
  failed(error: unknown): void;
  now(): number;
  timer(wake: () => void, delay: number): () => void;
}

export function inlinePump<Owner extends object>(host: PumpHost<Owner>) {
  type Wake = {owner: Owner; until: number; cancel?: () => void};
  let timer: Wake | undefined;
  let active = false, queued = false, closed = false;
  let pending: Owner | undefined, finished: Owner | undefined;
  const current = (owner: Owner): boolean => !closed && host.current(owner);

  function clear(): void {
    const previous = timer;
    timer = undefined; // A canceled callback may already be queued.
    previous?.cancel?.();
  }

  function wake(owner: Owner): void {
    if (!current(owner) || owner === finished) return;
    if (active) {
      pending = owner;
      if (!queued) {
        queued = true;
        queueMicrotask(() => {
          queued = false;
          const next = pending;
          pending = undefined;
          if (next) wake(next);
        });
      }
      return;
    }
    if (pending === owner) pending = undefined;
    if (timer && timer.owner !== owner) clear();
    active = true;
    try {
      const result = host.run(owner);
      if (!result || !current(owner)) return;
      const until = result.waiting ? result.until : undefined;
      if (!result.waiting) finished = owner;
      host.publish(owner, result);
      if (!current(owner)) {
        if (timer?.owner === owner) clear();
        return;
      }
      if (timer?.owner === owner && timer.until === until) return;
      clear();
      if (until === undefined) return;

      const next: Wake = {owner, until};
      timer = next;
      next.cancel = host.timer(() => {
        if (timer !== next) return;
        timer = undefined;
        wake(owner);
      }, Math.min(0x7fff_ffff, Math.max(0, until - host.now())));
    } catch (error) {
      if (timer?.owner === owner) clear();
      if (pending === owner) pending = undefined;
      if (current(owner)) host.failed(error);
    } finally {
      active = false;
    }
  }

  function reset(): void {
    pending = finished = undefined;
    clear();
  }

  return {
    wake,
    reset,
    close(): void { closed = true; reset(); },
  };
}
