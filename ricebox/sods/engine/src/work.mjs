/** Per-image totals; each live process keeps its own last observed counters. */
const fields = {requests:'regionRequests',units:'regionBuilds',decoded:'decoded',
  emitted:'emittedInstructions',links:'regionBindings'};
export function workTotals() {
  return {requests:0,units:0,decoded:0,emitted:0,compiled:0,links:0};
}
// A native completion is an image event, even if the producing CPU was
// retired while the VM compiled it. Waiters never call this function.
export function recordCompilation(work) {
  const n=work.compiled+1;
  if(!Number.isSafeInteger(n))throw new RangeError('work total exceeds exact integer capacity');
  work.compiled=n;
}
export function recordWork(work, engine, dynamicPreparation = false) {
  let previous = Object.fromEntries(Object.keys(fields).map(key => [key,0n]));
  return () => {
    const actual = engine.work(), next = {};
    // Published dynamic work counts actual additional decoder invocations;
    // initial resident execution still has its own unchanged engine counter.
    // An older compatible attached root keeps its pre-existing observation.
    const prepared = dynamicPreparation ? engine.preparationDecoded() : undefined;
    for (const [key,source] of Object.entries(fields)) {
      const value = key==='decoded' && prepared!==undefined ? prepared : actual[source];
      if (value < previous[key]) throw new Error('process work counters moved backwards');
      const total = work[key] + Number(value - previous[key]);
      if (!Number.isSafeInteger(total)) throw new RangeError('work total exceeds exact integer capacity');
      next[key] = total;
    }
    Object.assign(work,next);
    previous = Object.fromEntries(Object.entries(fields).map(([key,source]) => [key,key==='decoded'&&prepared!==undefined?prepared:actual[source]]));
  };
}
