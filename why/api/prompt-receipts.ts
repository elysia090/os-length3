// A tab's recovery journal and its IndexedDB disk are different stores. Record each
// successful operation in the disk transaction itself: a lost reply must not replay
// a completed put/remove over a newer edit. Receipts contain no file bytes.
import {finished, whole} from './indexeddb.ts';
import type {Answer} from './abi.ts';

const NS = 'prompt-write';
const commands = new Set(['repo_put', 'repo_mkdir', 'repo_remove', 'repo_replace_kind']);
export const operation = (name: string, path: string) => name + ':' + path;
export const validJournal = (s: unknown): s is string => typeof s === 'string' && /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/.test(s);
export function recordFor(name: string, args: unknown): {key: string[]; replay: boolean} | undefined {
  if (!commands.has(name) || !args || typeof args !== 'object') return;
  const a = args as {journal?: string; path?: string; repo?: string; replay?: boolean};
  if (validJournal(a.journal) && typeof a.path === 'string' && typeof a.repo === 'string') {
    return {key: [NS, a.journal, a.repo, operation(name, a.path)], replay: a.replay === true};
  }
}
export async function recorded(db: IDBDatabase, meta: string, key: string[]): Promise<Answer | undefined> {
  const tx = db.transaction(meta);
  return whole(tx, tx.objectStore(meta).get(key));
}
const range = (prefix: string[]) => IDBKeyRange.bound(prefix, [...prefix, []]);
export async function completed(db: IDBDatabase, meta: string, journal: string, repo: string): Promise<string[]> {
  const tx = db.transaction(meta);
  const keys = await whole(tx, tx.objectStore(meta).getAllKeys(range([NS, journal, repo])));
  return keys.map(key => (key as string[])[3]);
}
export async function forget(db: IDBDatabase, meta: string, journal: string) {
  const tx = db.transaction(meta, 'readwrite');
  const done = finished(tx);
  tx.objectStore(meta).delete(range([NS, journal]));
  await done;
}
