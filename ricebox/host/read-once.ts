// The producer decides which compiled image a key names. This leaf owns only
// the in-flight host read and its one-use delivery, not a VFS, CPU or grant.
export interface ReadOnce<T> {
  has(origin:string):boolean;
  take(origin:string):T|null|undefined;
  reading():number;
  close():void;
  readonly failures:readonly unknown[];
}

/** Coalesce concurrent execs of one source while the host loads its image.
 * A reader can report a missing optional cache entry or a failed required asset. */
export function readOnce<T extends {module:WebAssembly.Module}>(has: (origin: string) => boolean, read: (origin: string) => Promise<T | null>,
                           ready: () => void, used = (_origin: string) => {}): ReadOnce<T> {
  type Result = T | {error: unknown} | null;
  const state = new Map<string, 'reading' | Result>();
  const failures: unknown[] = [];
  let callbacks: {ready: () => void; used: (origin: string) => void} | null = {ready, used};
  let closed = false, pending = 0;
  return {
    failures,
    close() { closed = true; callbacks = null; state.clear(); },
    has: (origin) => !closed && has(origin) && state.get(origin) !== null,
    reading: () => pending,
    take(origin) {
      if (closed || !has(origin)) return null;
      const s = state.get(origin);
      if (s === 'reading') return undefined;
      if (s === null) return null;
      if (s !== undefined) {
        if ('error' in s) throw s.error;
        state.delete(origin);
        return s;
      }
      state.set(origin, 'reading'); pending++;
      const finish = (value: Result): void => {
        pending--;
        if (closed) return;
        state.set(origin, value);
        if (value && 'module' in value) {
          try { callbacks?.used(origin); }
          catch (failure) { failures.push(failure); }
        }
        // read may close reentrantly. A failing diagnostic must not skip wake,
        // whereas explicit close must suppress it. Never leave a finally chain
        // rejected solely because a notification callback threw.
        try { callbacks?.ready(); } catch (failure) { failures.push(failure); }
      };
      void Promise.resolve().then(() => read(origin)).then(finish, error => finish({error}));
      return undefined;
    },
  };
}
