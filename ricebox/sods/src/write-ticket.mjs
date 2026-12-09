// Optional synchronous Worker transport. One physical reply handle per offer;
// never reuse the handle for another offer or process. No per-process registry.
const pending=0n, cancelled=-1n, first=0x80000001n, last=0x100000000n;

// The disjoint values 1..2^32 represent every signed i32; cancellation is not
// an errno returned to the guest. A single CAS publishes the entire outcome.
export function writeTicket(buffer = new SharedArrayBuffer(8)) {
  const size=Object.getOwnPropertyDescriptor(SharedArrayBuffer.prototype,'byteLength').get.call(buffer);
  const growable=Object.getOwnPropertyDescriptor(SharedArrayBuffer.prototype,'growable')?.get;
  if (size!==8 || growable?.call(buffer)) throw new RangeError('write ticket requires one fixed shared 64-bit cell');
  const cell=new BigInt64Array(buffer,0,1);
  function publish(value) {
    if (Atomics.compareExchange(cell,0,pending,value)!==pending) return false;
    Atomics.notify(cell,0); return true;
  }
  return {
    buffer,
    reply(count) {
      if(!Number.isInteger(count) || count < -0x80000000 || count > 0x7fffffff)
        throw new RangeError('write reply is not a signed i32');
      return publish(BigInt(count)+first);
    },
    cancel() { return publish(cancelled); },
    // Worker only. The normal run() boundary separately checks count ≤ offer.
    wait() {
      let state;
      while ((state=Atomics.load(cell,0))===pending) Atomics.wait(cell,0,pending);
      if (state===cancelled) throw new DOMException('output transport stopped','AbortError');
      if (state<1n || state>last) throw new RangeError('corrupt write ticket');
      return Number(state-first);
    }
  };
}
