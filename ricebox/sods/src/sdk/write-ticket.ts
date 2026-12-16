import type {WriteTicket} from '../write-ticket.d.mts';

// One fixed shared word belongs to one write. Settlement publishes the result
// in the same atomic operation that chooses its owner; the cell is never reset.
const pending = 0n;
const cancelled = -1n;
const minCount = -(2 ** 31);
const maxCount = 2 ** 31 - 1;
const lastReply = 1n << 32n;

// Intrinsic getters accept shared buffers from another realm as well.
const shared = globalThis.SharedArrayBuffer?.prototype;
const byteLength = shared && Object.getOwnPropertyDescriptor(shared, 'byteLength')!.get;
const growable = shared && Object.getOwnPropertyDescriptor(shared, 'growable')?.get;

export function writeTicket(buffer?: SharedArrayBuffer): WriteTicket {
  if (!byteLength) throw new TypeError('Write tickets require shared memory');
  if (buffer === undefined) buffer = new SharedArrayBuffer(8);
  else if (byteLength.call(buffer) !== 8 || growable?.call(buffer)) {
    throw new RangeError('Expected a fixed eight-byte shared buffer');
  }
  const cell = new BigInt64Array(buffer, 0, 1);

  function settle(result: bigint) {
    if (Atomics.compareExchange(cell, 0, pending, result) !== pending) return false;
    Atomics.notify(cell, 0);
    return true;
  }

  return Object.freeze({
    buffer,
    reply(count: number) {
      if (!Number.isInteger(count) || count < minCount || count > maxCount) {
        throw new RangeError('A write result must be a signed 32-bit integer');
      }
      // The 2^32 possible counts map exactly to words 1 through 2^32.
      return settle(BigInt(count - minCount + 1));
    },
    cancel() {
      return settle(cancelled);
    },
    wait() {
      for (;;) {
        const word = Atomics.load(cell, 0);
        if (word === cancelled) throw new DOMException('Write cancelled', 'AbortError');
        if (word > 0n && word <= lastReply) return Number(word) - 1 + minCount;
        if (word !== pending) throw new RangeError('Invalid write ticket state');
        Atomics.wait(cell, 0, pending); // Recheck after a notification without a settlement.
      }
    },
  });
}
