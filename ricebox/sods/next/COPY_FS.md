# Ordered copy and owner-qualified load

The finite read window may end with one ordinary store. The store
supplies no architectural register or flag update; its address and value
are extra physical output coordinates of the existing checked transfer.
All earlier funded reads must have verified prestate addresses independent
of earlier replies, and execute in source order. The trailing store's
operands may depend on the acquired replies. There is no guessed data,
instruction loop, second evaluator, or library-name dispatch.

A read denial clips the exact cut before that read, consumes its attempt
and does not make a later write. An unfunded store asks for no write
permission. If the store is funded and allowed, one owner update commits
the exact bytes. If denied, the store attempt is charged, the prior
retired state is visible at the store RIP, and no memory is changed.
The checked last cell itself changes only the hidden address/value, so
the same evaluated interval yields the right architectural prefix even
on store denial. Source/destination alias is admitted because acquisition
precedes the trailing publication. This is not a claim about arbitrary
interleaved copy or overlap. Preparation and code/authority checks are
separate from the selected transfer and physical accesses.

In the bounded long-mode load profile a recognized FS prefix makes the
address `FS.base + effective` modulo the 64-bit word, with address and
permissions checked after the addition. Only the same authenticated
user owner supplies its saved FS base. A bare effect has no implicit
host/zero base; zero fuel demands no base or memory. This path uses the
existing address projection and authorized response, not a host
segment access.

The pinned Bash takes its actual aligned small-copy path. At
`0x50fde8` its one selected closed interval retires four instructions,
reads 8 bytes once and writes 8 bytes once with one checked body. The
same owner executes FS:0 at `0x4faf27` from the earlier acknowledged
FS base `0x5a4b18`, reads its owned word and writes the resulting
TLS value through the ordinary frontier. The caller's live comparison
then selects `0x4fae08` with 50,372 used and retired. This is an
explicit post-initialization continuation, not a process exit, a
shell output, or an unsupported-opcode claim.

Focused native and owner tests cover 96 funded cuts/splits, four
native raw-copy alias/disjoint cases, exact guard-address failures,
and a separate actual native FS child whose TLS does not affect the
test runner. Actual generated Wasm is independently checked across
320 copy interval cases (416 calls, 7,040 observed output words),
and 192 FS cases (384 calls, 7,296 words). Lean proves ordered
publication, its alias counterexample, and the owner-base identity in
the typed model. Raw x86, Rust, general page faults and Wasm refinement
are not all proved by this module.
