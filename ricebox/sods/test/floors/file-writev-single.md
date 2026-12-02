# Resident regular file: one nonempty writev lane

**Contract.** The implicit-offset static syscall route with two fully
decoded iovecs and exactly one nonempty clipped span. The target is a
plain resident regular File with fixed unshared backing, no loader,
retained view, or mapping, disjoint from the guest's fixed unshared
memory. Other descriptor, payload, lifetime, and explicit-offset cases
retain their own transfer contracts. Eligibility never forces a loader,
and there is no retry via staging after an eligible call.

Both iovec entries are decoded in the same order as before, before the
first file effect. A negative length in either yields EINVAL; a fault
reading the table yields EFAULT. MAX_RW_COUNT still limits the lengths.
The empty vector's address is never dereferenced. For the one nonempty
vector at base b, reach supplies n bytes. An invalid start yields
EFAULT; if the valid prefix ends at the edge of guest memory, the call
writes that prefix and reports n. Metadata and payload can overlap
inside the guest: the table was already read and the file write does not
alter its memory.

For each 0 <= j < n, the former sequence was
`tmp[j] := guest[b+j]`, followed by `file[at+j] := tmp[j]`.
There is no callout or independent mutation of the admitted guest range
before the copy, so substitution gives `file[at+j] := guest[b+j]`.
Both routes share writeFileBytes: it chooses the append/end or
open-description position, calls one File.write, and advances the
shared descriptor cursor only after a returned write. File.write
performs growth and publishes mtime, content version and file change in
the same order. The staged route must materialize before selecting a
position and check guest-memory and descriptor lifetime around that
potentially reentrant operation. The admitted route has no loader or
retained observer before bytes are committed, so that outer lifetime
snapshot is redundant. The usual file commit remains intact. A loader
or alias can invalidate the substitution or its observation order;
a delegated file snapshot may call out and is not an ordinary write.

In the fixed independent backing model, arbitrary n output bytes must
be materialized in the final file. The path writes n final payload bytes
with one File.write and reaches the zero-staging lower bound: no other
payload backing or destination byte writes. Iovec metadata and views,
file growth or old-content copies, VM/engine allocation failure and
host-machine instruction count are different questions.

Tests include bad second descriptors, both empty lane placements, a
valid-prefix short write, payload overlapping the iovec table, append
via a duplicated descriptor, independent positional writes, and
exclusion of loader, retained, mapped, shared and aliased buffers.
See [the runtime regressions](../runtime/writev-resident.test.ts).
On the #221 fixture, verified before/after on actual Chrome with the
same Linux ELF binaries and output digest, the 32,768 regular writes
use [52,0] or [51,0] input lengths. Staging goes from 32,768 payload
allocations and 1,673,216 payload-destination bytes to zero. The
1,673,216 final output bytes and separate backing growth are unchanged.
This is not a claim that eliminating this copy closes the browser wall
time gap.


**Two-entry descriptor representation.** With a nonnegative table address in
fixed, nonshared guest memory, the unpositioned call imports both signed lengths
and both base words in their original order. Its successful resident one-span
route consumes the four scalar locals directly. There are no metadata array
literals or pushes on this route (formerly one list and two two-element arrays
per call). Other shapes use the general write processing, with no second
metadata import after a file hook. No source-level count of arrays proves V8
heap allocations, physical instructions, or wall-time improvement. The two
distinct import witnesses for each vector are its signed length and its raw
base: an empty span does not dereference its pointer, but x86 Linux can still
reject its address. It is not valid to assert that three descriptor words
suffice for a Linux-compatible result.


**Linux address validation on this boundary.** A second, independent change
handles writable ordinary (not delegated) regular files on the implicit-offset
two-entry static-memory route, whether inline or Worker-backed. Import both
signed lengths / unsigned bases; eligibility to borrow a fixed payload does
not decide validity. Shared or resizable payloads are still staged.
A negative length rejects the whole metadata import. For each raw pair
`(b,l)` with nonnegative length, reject `b > TASK_SIZE - l` with EFAULT before
the first payload byte or file effect. This tests the original length, even
when that lane contributes zero after MAX_RW_COUNT clipping. In this x86
address model all in-range values fit exactly in Number. A rounded input
outside Number's exact integers is already larger than TASK_SIZE.

An empty admissible range needs no backing page; an inadmissible empty
address still gives EFAULT. In contrast, a later nonempty admissible but
unmapped range can fault during the copy and return the already written
prefix. The file write and offset/notification commit stay shared. This
matches the two-stage import of [Linux 6.18](https://github.com/torvalds/linux/blob/v6.18/lib/iov_iter.c#L1195-L1217)
and its [raw-range check before clipping](https://github.com/torvalds/linux/blob/v6.18/lib/iov_iter.c#L1282-L1326).
Positional calls, other counts, checked mapped code, devices, delegated files
and negative table addresses are not covered by this compatibility fix.

The [native/translated guest test](../programs/writev_ranges.c) previously
committed one byte on a Linux EFAULT and now agrees with the native ELF on
both backends.
The [syscall tests](../runtime/writev-resident.test.ts) also check unaligned
tables, both range-boundary endpoints, short copies, offset identity and
notifications. In the same-ELF #221 replay, native Linux and Chromium
142.0.7444.59 returned the same 32 files (32,768 lines, 1,673,216 bytes;
ordered concatenation SHA-256
`0ef204ee3d3d970ca1462cd0939da49a892c51b6590b678adf1217e974ba037d`).
The 30,720 [51,0] and 2,048 [52,0] calls consumed 131,072 descriptor words
in all arms. Before/after the representation change, a collector observed
65,536 / 0 tuple pushes in those calls; the outer metadata list per call
also disappears from the new successful route. These are boundary counts,
not statements about a JIT's heap, instructions or timing.
