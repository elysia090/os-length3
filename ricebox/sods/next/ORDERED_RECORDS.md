# Counted ordered records

This uses a bounded interpretation **of normalized effects at compile
time**, not a guest-instruction interpreter. From the same x86 meanings
used by other cuts, the compiler extracts a zero-count exit before the
key, two continuing record paths, and the exact normalized read and
store positions. The first read is a qword. A pure AND with a constant
over just that reply can be carried as a separately verified expression.
The remaining record actions allow up to two additional qword replies
and one qword store per selected arm. Both address and value can be
affine in the current replies plus a proved invariant base.

The verifieder compares the exact source-derived transfer matrices and
the submitted Wasm. The compiler and checker don't use the instruction
mnemonics, relocation tags, registers, addresses or fixed source costs
to decide which quiet state can be removed. They check:

- the count decreases by a fixed positive amount and the read anchor
  advances by a fixed stride; extra read positions have fixed offsets;
- the quiet updates agree between arms and are independent of current
  and older data-specific lanes;
- every other lane is preserved or written by an expression of the
  pre-rank quiet state and the current record, not earlier data history.

The invocation checks the countdown is divisible by its proved step.
It uses at most one checked quiet power for final state and another per
selected latest record, plus the corresponding checked local transfers.
Keeping the latest observation per arm suffices for any lane's latest
update. No earlier CPU state is interpreted or restored. Use `execution::ordered_records::bind` when grants can stop inside a
record. The bound session holds the same mutable owner, exact successor
cursor and already acquired replies. On the next grant it applies only
the funded suffix and never resamples a paid read or republishes a paid
store. A resumed suffix may return `Head` with unused budget; the
same session can continue at its checked head. Fully known terminal
suffixes also resume. Independent fresh binding at an interior RIP is
still not admitted, and abandoning the session discards the certificate.
A denied funded effect remains pending for a separate reattempt, with no
change to the original immutable permission map.

The possible funded qwords are covered by one owner-local no-write
band. This is a conservative certificate preflight, not a guest read
and not a guest fault. Each key and then only the funded, selected
optional reads are checked in actual program order. When the whole
funded band fits in one readable, nonwritable file extent, a single
extent lookup lends the original bytes. Each paid read then uses one
bounds-checked offset: O(log E + q) owner lookup and read work for E
extents and q observed qwords. It neither copies nor reads the entire
band. Any crossing, EOF padding or denied read is handled by the same
ordered selector with each individual owner observation; a file-view
miss is not an architectural fault. A failed funded
access uses one unit and retires nothing. No state or write after
that access is published. Store permissions are checked at the exact
action position. Earlier permitted stores are kept, coalescing
only identical starting addresses without changing the chronological
order of distinct overlapping stores. The same new-path ordered write
publisher used by weighted auxv performs the one owner transaction.
The application still performs the actual input probes and output
writes; only the quiet CPU state evolution is powered. No wall-clock
performance claim is made.

On the pinned static Bash, the actual 47-byte interval from
`0x416b40` reaches its real loop head at `0x416b44` after 582 retires.
The live owner, with no applied relocations, then produces 3,518 real
records, 10,554 qword reads and 3,518 paid stores with 20 calls to the
same checked Wasm kernel and one write publication. The grant adds
49,254 retires and reaches `0x416b6f` after 49,836 total. Every
destination qword is compared with the current authenticated record
bytes. An independent test runs those same 47 bytes and 84,432 record
bytes on native x86, compares all GPRs and defined flags, the exit RIP
offset and every destination qword. The same 3,518 records also match
that native reference with grants of 127 and 4,096, with exactly the same
logical reads and writes as the single grant. This is not a completed Bash launch
and does not run the rest of the ELF natively.

Rust tests also vary both arm costs, every chosen budget, overlap,
precise access denials and the unsupported sticky dependency. V8 runs
the unchanged emitted function body for each selected cut and powers.
The Lean proofs in `OrderedRecords.lean` and `ScatterSeries.lean`
cover the no-write invariant (including denial), lawful file-view reads, latest-arm state
restoration and the weighted publication contract separately. They
do not prove the concrete Rust evaluator, compiler, or ELF adapter.
