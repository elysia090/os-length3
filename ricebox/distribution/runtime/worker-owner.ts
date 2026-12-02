import {retireRootWorker} from './retire-worker.ts';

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
    report(event.message || 'The kernel Worker failed to load or run');
  };
  const unreadable = () => report('A kernel Worker message could not be read');
  worker.addEventListener('error', error);
  worker.addEventListener('messageerror', unreadable);
  return stop;
}

/** One rehearsed Worker, with no shell yet to tell of its failure. A take removes its spare listeners;
 * a failed or displaced rehearsal is retired and can never be offered to a later shell. */
export function readyWorkerSlot<T extends {worker: Worker}>(note?: (error: unknown) => void) {
  let current: T | null = null, detach: (() => void) | null = null;
  const take = () => { const value = current; current = null; detach?.(); detach = null; return value; };
  const retire = (worker: Worker) => {
    void retireRootWorker(worker).then(result => { for (const f of result.failures) note?.(f); }, error => note?.(error));
  };
  const put = (next: T, prepare: () => void) => {
    const old = take();
    if (old) retire(old.worker);
    current = next;
    const {worker} = next;
    const failed = (error: unknown) => {
      if (current !== next) return;
      take(); retire(worker); note?.(error);
    };
    const host = watchRootWorkerFailure(worker, failed);
    const message = ({data}: MessageEvent) => { if (data?.type === 'error') failed(new Error(String(data.message))); };
    worker.onmessage = message;
    detach = () => { host(); if (worker.onmessage === message) worker.onmessage = null; };
    try { prepare(); } catch (error) { failed(error); throw error; }
  };
  return {get current() { return current; }, take, put};
}
