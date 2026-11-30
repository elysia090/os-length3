# Static Sods internal pipe readv: payload transfer floor

**Contract.** One static-kernel readv from the byte-stream pipe behind a
reading end or read/write FIFO, into existing guest memory. No promise is
made about mapped-memory syscalls, sockets, other descriptors, pipe queue
representation, or overall host instruction count. Before taking anything,
use the iovec snapshot and validate the entire reached prefix as before.
Zero-length elements do not touch their addresses. The static kernel
handles pipe mutations on a single synchronous turn.

Let `N = min(queued, sum(clipped lengths), 1 MiB)`. Number the queue's
first N bytes by logical offset and cut that interval at both pipe-page
and reached iovec boundaries, omitting empty intervals. On an interval
`[l, l+k)`, `i` is its destination iovec with logical start `v`; `q`
is its source page with logical start `u` and head `s` at call entry.

The former route loaded `tmp[l+j] = q.buf[s + l-u + j]` and later stored
`guest[i.base + l-v + j] = tmp[l+j]`. Substitution gives the single
range transfer `guest.set(q.buf.subarray(s+l-u, s+l-u+k), i.base+l-v)`.
Process these intervals in increasing logical offset. This is identical
even when output intervals overlap: the last logical write to each byte
wins. Snapshotting iovecs before any transfer also preserves later
addresses if a prior output interval overwrites the guest iovec array.

The consumed bytes and exhausted pages are the same prefix regardless of
where iovec boundaries occur. A synchronous, prevalidated scatter has no
observable intermediate queue state; after a nonempty consume, subtract N
from size and increment the readiness generation once. Empty, would-block
and failing calls consume nothing and publish no read. The existing page
retirement and recycle rules are unchanged.

In a copy-volume model with disjoint source/destination backing, arbitrary
byte contents and arbitrary valid disjoint destinations, the worst case
requires materializing all N bytes in guest memory. This path writes N
guest bytes and never allocates or writes a second payload backing store,
attaining that bound. It does not claim N distinct stores are necessary
for overlapping destinations or N scalar machine instructions are
necessary. Iovec metadata, per-intersection views and queue work remain.
The separate non-pipe readv route is not a fallback for an internal pipe.

A 5,000-byte two-page witness with nonempty spans of 4,100 and 900 bytes
crosses three page/destination intersections. The former route wrote
5,000 staging bytes plus 5,000 guest bytes; the replacement writes only
the 5,000 guest bytes. See the [readv regressions](../runtime/fault.test.ts).
