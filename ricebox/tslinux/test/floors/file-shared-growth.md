# Growing a retained contiguous file with ftruncate

**Scope.** A regular file, a live copy-on-write snapshot from `File.share()`
and `ftruncate(fd, L)` with `L > S`, where `S` is the logical size after any
dirty writable mappings have settled. A captured file privately mapped by the
VM is a production route to that snapshot. An existing read-only shared
mapping observes the new extent; an independently dirtied private page is
not a shared mapping. This is not a new representation of files, an append
optimization or a bound on repeated ftruncate calls.

**Necessary work.** For this representation the new inode must expose one
independently writable, contiguous byte array of length `L`. The old and
new arrays must not alias: a later write to either would change the other.
The first `S` old bytes are arbitrary; two sources differing anywhere in
that prefix must give different results at that byte. A fresh zero-filled
array with no shared backing therefore needs one full-prefix transfer in the
worst case. Sparse storage, virtual memory remapping and an allocator's
physical page optimizations are outside that model.

Previously the two assignments were `tmp[0:S] := old[0:S]` (ownership) and
`new[0:S] := tmp[0:S]` (growth). On successful growth, substitute the first
into the second: allocate the final array once and use a single
`new.set(old.subarray(0,S))`. The tail is zero by construction, even if the
previous backing had capacity beyond EOF containing nonzero bytes. At
`S=4096, L=8205` that removes a 4096-byte intermediate and reduces logical
prefix transfers from 8192 bytes to 4096. The observable publication to any
live mappings remains separate. These are boundary counts, not instruction
counts, physical-memory traffic or a wall-time claim.

**Refusals.** Invalid lengths and seals are checked before allocation or
mapping publication. If the final allocation is refused, ownership must
still be resolved as before: successful detachment leaves the size, bytes,
times, content revision and maps unchanged before ENOSPC; a refusal of the
detachment itself escapes first and leaves the original alias intact. Thus
the successful path no longer pays for an intermediate needed only to
retain the old error boundary. When dirty mappings publish changes before
growth, their separate effects are neither suppressed nor counted here.

**Reproduce.** `test/programs/shared_growth.c` compares the native and
translated Linux ABI, including mapped bytes, zero-filled growth, preserved
descriptor offset, invalid lengths, private isolation and shrink/regrowth.
The named `ftruncate under private and shared mappings` case in
`test/runtime/mapped-vm.test.ts` additionally exercises real source capture
and the VM's extending and retiring guest page rights.
`test/runtime/file-growth.test.ts` counts allocations/transfers with stale
spare capacity and independently injects both allocation refusals. The
failure injection verifies runtime ownership semantics, not a physical
Linux OOM experiment. No startup, warm wall-time or #221 gain is inferred
from these counts.
