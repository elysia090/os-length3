# Checked write series

A source that has no live data reads can admit one contiguous periodic
publication without executing its loop lap by lap. This is a property of
the normalized effects, not of particular x86 opcodes.

The verifier pulls each store address and byte value through the prefix
that feeds it. It checks that each value is constant at the head, that
all source-ordered store addresses advance by the preceding store widths,
and that a whole lap advances the head address by exactly the stripe width.
The final branch observes the latest 64-bit subtraction in the admitted
scope. The verifier checks a constant finite difference for that observation
under the checked full-lap transfer. These identities are checked on whole
coefficient rows, not sampled inputs.

The rank solver computes the first funded branch that exits this series.
The single contiguous permission query considers only the store bytes within
that cutoff. A denied byte maps to the first **whole** failed store, even if
some of that store's bytes were permitted. Only earlier stores materialize.
The attempt is charged but not retired, and the whole failed store and later
bytes are preserved. State, actual RIP, and flags come from the ordinary
checked interval transfer up to that exact cut. A later callee or branch
target is not fetched here.

An arbitrary declared interior entry has its own live state. Its bounded
suffix uses checked address/value pullbacks, not assumed prior stores.
Those at most one-lap data actions and the periodic suffix share the
single owner transaction with common permission, capacity, backing and
index updates. Host allocation failure leaves memory and CPU state
unpublished; it is not a guest exception. No revocable mapping nor
external observation is hidden inside this owner transaction.

The indexed register work is logarithmic in complete laps, with exact
intra-lap cuts. A prepared stripe is bounded by static source stores;
source verification also builds the finite interior operand table.
Publishing `B` bytes still has output work, page materialization work,
and index maintenance for affected words. It is not O(1) as `B` grows.
No wall-time speed claim follows from guest retirings per register kernel.

The real pinned Bash 24-byte zeroing loop at `0x4169e0` reaches
`0x4169f8` with 80 retirements and 256 bytes in one owner publication,
one permission-span query, and one checked Wasm register transfer.
The startup example reaches this point after 117 total guest retirements
when supplied three environment entries, without shell output or exit.

`proof/WriteSeries.lean` proves generic no-wrap funded permissions,
first-whole-store denial and periodic rank slicing in its declared model.
Disjoint source-order geometry is sufficient, not universally necessary:
overlapping writes with equal bytes can also admit a different
representation. Native and actual Wasm checks are separate from the
formal theorem. It does not certify every x86 opcode, the Rust decoder
or arbitrary memory-map changes.
