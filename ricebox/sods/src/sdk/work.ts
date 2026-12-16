export interface WorkTotals {
  requests: number; units: number; decoded: number; emitted: number;
  compiled: number; links: number;
}
export type WorkSnapshot = Record<Exclude<keyof WorkTotals, 'compiled'>, bigint>;
interface WorkSource { imageWork(dynamic: boolean): WorkSnapshot }

/** Per-image totals; each live process keeps its own last observed counters. */
export function workTotals(): WorkTotals {
  return {requests:0,units:0,decoded:0,emitted:0,compiled:0,links:0};
}
// A native completion is an image event, even if the producing CPU was
// retired while the VM compiled it. Waiters never call this function.
export function recordCompilation(work: WorkTotals) {
  const n=work.compiled+1;
  if(!Number.isSafeInteger(n))throw new RangeError('work total exceeds exact integer capacity');
  work.compiled=n;
}
export function recordWork(work: WorkTotals, engine: WorkSource, dynamicPreparation = false) {
  let previous: WorkSnapshot = {requests: 0n, units: 0n, decoded: 0n, emitted: 0n, links: 0n};
  function nextTotal(key: keyof WorkSnapshot, value: bigint) {
    if (value < previous[key]) throw new Error('process work counters moved backwards');
    // A getter on the public totals may itself observe this owner.
    const total = work[key] + Number(value - previous[key]);
    if (!Number.isSafeInteger(total)) throw new RangeError('work total exceeds exact integer capacity');
    return total;
  }
  return () => {
    const current = engine.imageWork(dynamicPreparation);
    // Validate every delta before publishing any of this owner's progress.
    const next = {
      requests: nextTotal('requests', current.requests),
      units: nextTotal('units', current.units),
      decoded: nextTotal('decoded', current.decoded),
      emitted: nextTotal('emitted', current.emitted),
      links: nextTotal('links', current.links),
    };
    Object.assign(work, next);
    previous = current;
  };
}
