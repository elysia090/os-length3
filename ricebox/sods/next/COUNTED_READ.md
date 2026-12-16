# Counted read and exact memory arithmetic

The source decoder exposes memory as an operand distinct from its
address. Long-mode read-only comparisons and register-destination
arithmetic use the same typed read and the same checked flag capture.
Memory-destination read-modify-write is not admitted by this change.
A faulting or unfunded read does not change any GPR or flags. A logic
expression that does not have an affine representation still fails
the affine checker; correct decode alone is not permission to execute it.

A counted read loop consists of a quiet interval with a zero-count exit
before one owned read, a second exit testing the read, and a direct
backedge after the quiet miss path. The branches may be at different
positions; the register assignment, live stride, width and predicate
orientation are inferred from the meanings and rows. The verifieder
checks the same submitted Wasm and output matrices as other affine cuts.
Writing `T` for the miss-lap transfer, it independently checks:

- the next state has no contribution from the read response;
- the observed unsigned count obeys `N(Tx)=N(x)−1`;
- the address obeys `A(Tx)=A(x)+D(x)` and `D(Tx)=D(x)`;
- the data test has a nonzero reply coefficient and an invariant
  remaining expression modulo its actual operand width.

These are exact coefficient checks in the declared carrier. A failed
coefficient is a rejection of these equations, not a claim that the
source is invalid or necessarily sequential. For example, a legal
decrement by two fails the unit-count law at the homogeneous lane.

For a head grant with budget `B`, lap length `L` and read instruction
offset `o`, the exact maximum number of read attempts is
`min(N, B/L + [B%L > o])`. Stop the owner probes at the first denial or
data match. A denial uses one more attempt than the retired prefix;
a match exits only if its branch also retires. The verified powers
restore the complete earlier laps, and the checked interval restores
the final cut. An independent interior starts from its actual live
RFLAGS and registers rather than presuming the head's past branch.
At most three checked interval spans reach an exit or head before
using the same head calculation. No guest step is dispatched by the
runtime.

The runtime remains proportional to the actual independent owner probes
in a general unindexed stream, not to the number of quiet guest states.
A zero-stride grant has one physical lookup for the same stable owned
bytes and reports its full logical read counts. The counted state work
uses `O(d² (log(L+1) + log(k+1)))` word operations in dimension `d`
at rank `k`, separate from owner lookups, metadata, and preparation.
The bounds are not wall-clock measurements.

At the pinned Bash 535-retirement cut, the exact live state starts inside
the 19-byte program-header loop at `0x416ab7`. It reads five Dwords
(20 bytes), reaches the actual `PT_DYNAMIC` entry at `0x400120`,
and exits to `0x416ac7` after 31 more retires. The following memory SUB
uses the owner, not a guessed ELF-derived operand. The existing
independent read windows and exact branches then observe REL extent 0,
RELA extent 84432, and reach the real RELA loop head `0x416b44` at
582 total retires. No relocation was applied by the loader or by this
prefix. This is not Bash output, exit, or performance.

Tests compare every instruction entry with varied live flags, counts,
positive/negative/zero strides, budgets, split resumes and first denied
byte. Sixty full executions of the identical 19 bytes on native Linux
are compared to the verified Rust path. The V8 harness independently
checks the real emitted Wasm body for the interval transfers and large
powers. `proof/CountedRead.lean` proves the modular rank observations,
unsigned countdown before underflow, exact paid-read bound,
denial accounting, branch funding and removal/reuse of quiet responses
under the stated equations. It does not prove the entire Rust or x86
decoder, memory adapter, Wasm backend, or process.
