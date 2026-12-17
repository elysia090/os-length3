# Checked write series

A source that has no live data reads can admit one contiguous periodic
publication without executing its loop lap by lap. This is a property of
the normalized effects, not of particular x86 opcodes.

The verifier pulls each store address and byte value through the prefix
that feeds it. For each value row h and whole-lap transfer T, it checks
hT = h modulo 2 raised to the store's width in bits, including the bias
coefficient. A fixed pattern needs no payload binding. An invariant row
may read each owner's header registers, even when only its unwritten
high bits vary across laps. The verifier also checks that source-ordered
addresses advance by the preceding store widths and that a whole lap
advances the head address by exactly the stripe width.
The final branch observes the latest 64-bit subtraction in the admitted
scope. The verifier checks a constant finite difference for that observation
under the checked full-lap transfer. These identities are checked on whole
coefficient rows, not sampled inputs.

The rank solver computes the first funded branch that exits this series.
The single contiguous permission query considers only the store bytes within
that cutoff. A denied byte maps to the first **whole** failed store, even if
some of that store's bytes were permitted. Only earlier stores materialize.
The attempt is charged but not retired, and the whole failed store and later
bytes are preserved. Once that fully authorized prefix has been selected,
only its dynamic rows in one stripe are bound from the actual loop header.
Fixed bytes and these owner bytes use the same publication transaction.
State, actual RIP, and flags come from the ordinary
checked interval transfer up to that exact cut. A later callee or branch
target is not fetched here.

An arbitrary declared interior entry has its own live state. Its bounded
suffix uses checked address/value pullbacks, not assumed prior stores.
Those at most one-lap data actions and the periodic suffix share the
single owner transaction with common permission, capacity, backing and
index updates. Host allocation failure leaves memory and CPU state
unpublished; it is not a guest exception. No revocable mapping nor
external observation is hidden inside this owner transaction.

At an ordinary task's current store head, bounded discovery can offer this
series to the same verifier. On success the same owner Cover uses the
existing write-series publication and projects the real exit RIP before
any next fetch. Initial discovery looks only at code; it grants no data
authority or preallocation. A rejected shape does not execute stores as a
fallback. The owned adapter carries the actual flag facts across funded
splits and uses the same live page and stack-index maintenance.

The automatic route is covered-only. Within the funded bytes, permission
ranks to the first denied *whole store*. Only the preceding fully authorized
stores are searched for unbacked pages. The first one identifies an
otherwise valid store that would require backing; it is an explicit resource
refusal with no debit for that store. The earlier covered stores commit.
Thus the earlier store wins, and a permission failure wins at the same
store. No data step or page reservation happens for an unfunded store.
The live owner's permissions and dirty-page set are stable across these
cuts; the metadata search is proportional to touched authorized pages up
to the resource boundary, independently of the permission extent search.
Neither search is a guest instruction or an output byte.

The separate raw write-series entry and ordinary verified single stores
retain their existing allocation contract. A host `Capacity` refusal is
not a guest write fault: with no dirty pages and quota one, a transaction
touching two fresh pages can fail before publishing either page, while a
grant split before the second write can commit the first page and then
fail. The covered-only route's resource rank is not a claim that every
caller would run out of capacity there. An exact first capacity-refusal
rank with new page allocation would require a separate contract.

The indexed register work is logarithmic in complete laps, with exact
intra-lap cuts. A prepared stripe is bounded by static source stores;
source verification also builds the finite interior operand table.
With row dimension `d`, binding `s` funded dynamic stores of one stripe does
`O(s d + stripe width)` work, independent of the number of completed laps;
the verifier adds one row-through-transfer comparison per dynamic store.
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
