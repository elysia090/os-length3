// Linux x86-64 robust_list_head has next, signed futex offset, pending.
// The owner supplies its checked memory access and real waiter callback.
export interface RobustAccess {
  load64(address: bigint): bigint; load32(address: bigint): number;
  store32(address: bigint, value: number): void; wake(address: bigint): void;
}
export function retireRobustList(head: bigint, tid: number, memory: RobustAccess): void {
  if (!head) return;
  const offset=BigInt.asIntN(64,memory.load64(head+8n)), pending=memory.load64(head+16n)&~1n;
  function mark(entry: bigint) {
    const at=entry+offset, word=memory.load32(at);
    if ((word&0x3fffffff)!==tid) return;
    memory.store32(at,(word&0x80000000)|0x40000000);
    if (word&0x80000000) memory.wake(at);
  }
  let entry=memory.load64(head)&~1n;
  for (let n=0;entry && entry!==head && n<2048;++n) {
    const next=memory.load64(entry)&~1n;
    if (entry!==pending) mark(entry);
    entry=next;
  }
  if (pending) mark(pending);
}
