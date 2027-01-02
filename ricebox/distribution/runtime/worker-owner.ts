/** A host failure is not a guest's ordinary error message: if the module never loaded,
 * no message can come from it. Only the current owner may act, once, on either host event. */
export function watchRootWorkerFailure(worker: Worker, failed: (error: Error) => void): () => void {
  let active = true;
  const stop = () => {
    if (!active) return;
    active = false;
    worker.removeEventListener('error', error);
    worker.removeEventListener('messageerror', unreadable);
  };
  const report = (message: string) => { if (active) { stop(); failed(new Error(message)); } };
  const error = (event: ErrorEvent) => {
    if (!active) return;
    event.preventDefault();
    report(event.message || 'The kernel failed to load or run');
  };
  const unreadable = () => report('A message from the kernel could not be read');
  worker.addEventListener('error', error);
  worker.addEventListener('messageerror', unreadable);
  return stop;
}

/** One Worker made ahead, with no shell yet to tell of its failure. Taken, it is its taker's to watch; one that
 * failed, or that another took the place of, ends and is never given. */
export function readyWorkerSlot(note?: (error: unknown) => void) {
  let current: Worker | null = null, detach: (() => void) | null = null;
  const take = () => { const worker = current; current = null; detach?.(); detach = null; return worker; };
  function put(worker: Worker) {
    take()?.terminate();
    current = worker;
    const failed = (error: unknown) => {
      if (current !== worker) return;
      take();
      worker.terminate();
      note?.(error);
    };
    const host = watchRootWorkerFailure(worker, failed);
    const message = ({data}: MessageEvent) => { if (data?.type === 'error') failed(new Error(String(data.message))); };
    worker.onmessage = message;
    detach = () => { host(); if (worker.onmessage === message) worker.onmessage = null; };
  }
  return {get current() { return current; }, take, put};
}
