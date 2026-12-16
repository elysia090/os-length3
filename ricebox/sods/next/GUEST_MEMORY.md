# Pre-entry guest memory

`execution::memory::Memory::prepare` pairs one admitted ELF image with its
own static Linux startup stack and uses that same borrowed image as origin.
There is no executor or old fallback in this module. The initial file is
not duplicated; the stack materializes only its initialized suffix, and
no guest page is copied until its first write.

The admitted Linux page profile has disjoint mapped pages and uses R, RX,
RW, or no access. W without R, X without R, and nonwritable BSS are explicit
profile rejections, not fabricated page semantics. The aligned file prefix
and whole visible file page are backed by the file for file-only loads.
Writable BSS zeroes from the exact file boundary through its mapped tail;
a pure BSS page never reads bytes at its nominal file offset. The initial
stack is RW/NX. Execute permissions for page padding do not widen the
separate compiler's file-backed instruction authority.

Reads and writes first authorize the entire byte interval. Failure reports
the first inaccessible byte in address order (unmapped, permission or out
of the owner range); this is not CPU exception-priority logic. A write
batch preflights all byte ranges and sparse page capacity, then publishes
ordered writes without any partial state on a fault or capacity failure.
Distinct virtual pages and owners do not acquire mutable aliases merely
because they refer to the same file bytes. Capacity takes an explicit
private-page bound, not a hidden address-space-size threshold.

```sh
SODS_BASH_ELF=/path/to/pinned/bash RUSTFLAGS=-Dwarnings \
  cargo test --offline --locked --test memory -- --include-ignored
```

The native ELF oracle checks 28 exact bytes from the file/BSS boundary and
a cross-page BSS read. The pinned Bash test checks genuine entry bytes,
initial header, BSS, stack, and the untouched first RELATIVE destination.
It also checks an ordinary exact stack store; that store test is not a
CALL execution. The ELF self-relocator, guest remaps and host mappings, syscalls and
whole Bash are not run by this module. There is no wall-time result.

## Indexed qword zeros

`first_indexed_zero(address, limit)` returns `None` when the starting
address is not a naturally aligned qword in the owned initialized stack
suffix. Otherwise it returns how many word positions the index covers
(clipped to both the suffix and the requested limit), and the zero-based
rank of the first zero in that prefix, if present. Zero limit at an indexed
start covers zero words. The result neither reads nor reports an architectural
access beyond the covered range. An index miss is not a denied guest access.

The bottom masks mark exactly the all-zero 8-byte words as read by the
current owner. Each higher bit is true exactly when the child mask is
nonempty. The search masks off its initial left prefix. If the resulting
block is empty, ascending searches only following blocks. Descending by
the least set bit at every step therefore selects the least eligible
bottom bit. A candidate at or beyond the funded limit is not reported.

Before a successful write transaction, the permission and capacity passes
do not modify any mask. While publishing each written page chunk, recompute
every qword intersecting the changed bytes from the same private page used
by `read`. Alignment makes a qword fit in one 4 KiB page. An unaligned
write across a page or word boundary refreshes both affected sides. Words
outside the written range cannot change, and recomputing the nonempty
ancestor bits preserves the invariant. Unsuccessful and empty writes leave
the index unchanged. The mapping is fixed here; a future operation that
changes its permissions or owner data must maintain or invalidate this
index before publication.

For N initialized qwords, preparation reads each qword once, O(N). The
storage is one u64 for each 64 qwords rounded up, then one per 64 child masks
rounded up per level until one top mask remains. At h materialized levels a
query reads at most 2h−1 masks, with no per-qword scan. Publication refreshes
only intersected qword occurrences and at most h masks per occurrence, on
top of the existing page-and-byte write work. There is no measured elapsed
speed claim here. The regression suite compares all starts/funding pairs of
a 56-word real stack before and after writes with scalar `Memory::read`,
plus hierarchy seams beyond 8,192 qwords and transactional failures.

## Periodic write chunks

A `Pattern` borrows a nonempty byte period and normalizes the supplied
phase. It introduces no per-lap state. The caller determines the actual
funded byte prefix. `write_pattern` atomically writes the specified prefix;
`write_chunks` can mix periodic and literal chunks under one permission
and capacity preflight, retaining caller order on overlap.

The permission pass works with a u64 guest length before any host-sized
offset conversion, including an exact first denied address on an enormous
range. A failed batch changes neither data, dirty page count nor index.
The single publication path refreshes intersected indexed qwords in both
cases. These primitives do not choose an x86 PC, how many instructions to
retire, whether a partially funded lap stores anything, or how to classify
a hardware fault.

For a periodic page chunk, copy the rotated period prefix then duplicate
the bytes already copied. Source storage is borrowed. The extra storage
is the ordinary set of newly materialized private pages and page metadata,
not a vector of guest iterations or an expanded pattern. Bytes physically
written still cost O(bytes); no elapsed-time or sublinear byte-write claim.
