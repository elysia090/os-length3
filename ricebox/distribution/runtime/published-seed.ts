// Only this loader may hand an authenticated bootstrap page to the sync tree.
import type {Launch} from '../format/activation.ts';
import {pagePath, type PageRef} from '../format/namespace.ts';
import {digest} from './download.ts';

declare const checkedSeed: unique symbol;
export interface PublishedSeed { readonly [checkedSeed]: true }
const seeds = new WeakMap<PublishedSeed, {
  owner: AbortSignal;
  pages: ReadonlyMap<string, Uint8Array<ArrayBuffer> | null>;
}>();

export async function authenticatePublishedSeed(input: Launch['seed'], owner: AbortSignal, signal = owner): Promise<PublishedSeed> {
  owner.throwIfAborted();
  signal.throwIfAborted();
  const encoder = new TextEncoder(), entries = Object.entries(input);
  const pages = new Map<string, Uint8Array<ArrayBuffer> | null>();
  let next = 0;
  async function checkPages(): Promise<void> {
    while (!owner.aborted && !signal.aborted && next < entries.length) {
      const [key, value] = entries[next++]!;
      const bytes = encoder.encode(value);
      const sum = await digest(bytes).catch(() => null);
      // A rejected present page is not a miss. Its error stays lazy.
      pages.set(key, sum === key ? bytes : null);
    }
  }
  // The envelope caps bytes, not the number of small pages. Limit the number
  // of simultaneous WebCrypto jobs, and drain admitted work after an abort.
  const workers = Array.from({length: Math.min(4, entries.length)}, checkPages);
  const failed = (await Promise.allSettled(workers)).find(result => result.status === 'rejected');
  owner.throwIfAborted();
  signal.throwIfAborted();
  if (failed?.status === 'rejected') throw failed.reason;
  const seed = Object.freeze(Object.create(null)) as PublishedSeed;
  seeds.set(seed, {owner, pages});
  return seed;
}

export function publishedSeedBytes(seed: PublishedSeed, owner: AbortSignal, ref: PageRef): Uint8Array<ArrayBuffer> | undefined {
  owner.throwIfAborted();
  const checked = seeds.get(seed);
  if (!checked || checked.owner !== owner) throw new Error('Published bootstrap pages belong to another activation');
  const bytes = checked.pages.get(ref.sha256);
  if (bytes === undefined) return;
  if (bytes === null || bytes.byteLength !== ref.size) throw new Error('Wrong published namespace digest: ' + pagePath(ref));
  return bytes.slice(); // Never lend the owned verified bytes to a consumer.
}
