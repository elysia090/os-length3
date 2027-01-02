/** A selected workspace is the bytes of one disk, and nothing else of the page. */
import type {DiskStore} from '../../../sods/src/sdk/index.ts';

interface WorkspaceLease extends DiskStore { close(): void }

interface Access {
  getSize(): number;
  read(bytes: Uint8Array, options: {at: number}): number;
  write(bytes: Uint8Array, options: {at: number}): number;
  flush(): void;
  close(): void;
}
interface Selection {
  kind: 'file';
  createSyncAccessHandle(): Promise<Access>;
}
function selection(value: unknown): Selection {
  const file = value as Selection;
  // Worker messages are structured clones. A path or a plain object cannot
  // authorize filesystem access; only the supplied file capability can open.
  if (!file || file.kind !== 'file' || typeof file.createSyncAccessHandle !== 'function')
    throw new Error('System Prompt requires a selected writable workspace file');
  return file;
}
const freshChallenge = () => Array.from(crypto.getRandomValues(new Uint8Array(16)),
  byte => byte.toString(16).padStart(2, '0')).join('');

/** One reply on this admission. Only the machine's start calls
 * open(); unsolicited, revoked and unrelated-session offers do no I/O. */
export function promptWorkspace(request: (challenge: string) => void, signal: AbortSignal) {
  let started = false;
  let pending: {challenge: string; accept(file: Selection): void} | undefined;
  return {
    offer(value: unknown) {
      const offer = value as {type?: unknown; challenge?: unknown; file?: unknown};
      if (!pending || !offer || offer.type !== 'workspace' || offer.challenge !== pending.challenge ||
          Object.keys(offer).length !== 3 || !Object.hasOwn(offer, 'file') || signal.aborted)
        throw new Error('Invalid or stale system workspace authorization');
      const file = selection(offer.file);
      const {accept} = pending;
      pending = undefined;
      accept(file);
    },
    async open(): Promise<WorkspaceLease> {
      signal.throwIfAborted();
      if (started) throw new Error('System Prompt receives one workspace lease');
      started = true;
      const challenge = freshChallenge();
      let abort: (() => void) | undefined;
      let file: Selection;
      try {
        file = await new Promise((accept, reject) => {
          abort = () => reject(signal.reason);
          signal.addEventListener('abort', abort, {once: true});
          pending = {challenge, accept};
          request(challenge);
        });
      } finally {
        pending = undefined;
        if (abort) signal.removeEventListener('abort', abort);
      }
      signal.throwIfAborted();
      const access = await file.createSyncAccessHandle();
      try {
        signal.throwIfAborted();
        const bytes = access.getSize();
        if (!Number.isSafeInteger(bytes) || bytes < 512 || bytes % 512)
          throw new Error('System workspace must contain whole 512-byte sectors');
        return {
          bytes,
          read(at, into) { if (access.read(into, {at}) !== into.length) throw new Error('Short system workspace read'); },
          write(at, from) { if (access.write(from, {at}) !== from.length) throw new Error('Short system workspace write'); },
          flush: () => access.flush(),
          close: () => access.close(),
        };
      } catch (error) {
        access.close();
        throw error;
      }
    },
  };
}
