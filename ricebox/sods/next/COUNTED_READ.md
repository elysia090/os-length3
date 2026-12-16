# Counted read and exact memory arithmetic

The source decoder exposes memory as an operand distinct from its
address. Long-mode read-only comparisons and register-destination
arithmetic use the same typed read and the same checked flag capture.
Memory-destination read-modify-write is not admitted by this change.
A faulting or unfunded read does not change any GPR or flags. A logic
expression that does not have an affine representation still fails
the affine checker; correct decode alone is not permission to execute it.

## Admitted representation

The normalized control graph has a recurring continuation and an unsigned
zero-count exit before one owned read. Each subsequent observed branch
either exits or continues; the continuing path returns to the head.
The logical path can rotate around the code address order. Both the
compiler and verifier derive that path from source meanings inside the
authorized span. Independent interior entry binds its live registers and
flags, not the outcomes assumed at the head. No instruction name or
fixture address participates in the coefficient laws.

Write the continuing lap as `A x + B r` on live lanes, where `r` is its
owned reply and the constant lane is included in `x`. The verifieder
checks the candidate's actual Wasm and rederives the following from the
checked leaves and their composition:

- `A B=0`. Only the latest completed reply affects the full-lap state.
  If this fails, changing the first of two replies changes the final
  state for the same last reply in the declared response model.
- The full continuing lap reduces the unsigned count by one and does not
  let a reply change that law.
- The next read address advances by an invariant stride; no intervening
  reply changes the stride or address law.
- Each zero test after the read has a masked reply coefficient and an
  invariant remaining expression, in its actual width. The verifier
  checks that invariance through the full lap, including its reply term.

The representation separates the quiet advance `A`, one possible
latest-reply insertion, and the funded final interval. A rejected
coefficient names the failed equation, not an invalid guest instruction
or a lower bound against other representations. For example, a legal
decrement by two is outside the unit-count law.

## First funded observation and work

For a head grant with budget `B`, lap length `L`, read offset `o` and
initial unsigned count `N`, the exact maximum number of read attempts is
`min(N, B/L + [B%L > o])`. The selector never reads beyond the first
denied byte or earlier funded side exit. A denied read uses one attempt
but does not retire. A data match exits only if its branch is funded;
if two predicates on the same reply match, the first in source path
order wins. A funded zero-count branch precedes the next read. Partial
grants restore the state at the exact retired cut, including a last
completed or tail reply when it is observable.

Independent interior execution uses checked interval transfers up to
the relevant observations, or until it reaches the same head.
For a head grant, state transfer work is
`O(d² (log(L+1) + log(k+1)))` for dimension `d` and `k` complete laps.
Initializing `g` comparison projections takes `O(gd)` word operations;
with unindexed data, selection may additionally take `O(gq)` tests and
`q` owner reads for `q` attempted ranks. A stable zero-stride request
makes one physical read while still accounting for each logical attempt.
Preparation, authority lookup, and memory reads are charged separately.
There is no guest instruction dispatch per completed lap. This is a work
bound, not a wall-clock measurement.

## Evidence

The original 19-byte scan of the pinned Bash program headers first
identifies `PT_DYNAMIC` at `0x400120` and reaches `0x416ac7` after
31 more retires from the 535-retirement cut. The scoped operand reads
then observe REL extent 0 and RELA extent 84,432 and reach the real
RELA loop head `0x416b44` after 582 total retires, without applying
relocations at this point.

Following the verified guest relocation and libc spans, the *actual*
32-byte rotated program-header classifier is bound at `0x513d4f`
within the span beginning `0x513d48`. From 50,106 prior retirements,
its three funded slices use 49, 53 and 13 retirements, with 5, 5 and 1
Dword reads. The exits are for `PT_DYNAMIC`, `PT_GNU_STACK`, and then
count exhaustion. There is no `PT_TLS` in this image; a real empty-TLS
continuation leaves the next instruction at `0x513ddb`. The example
counts each actual grant once; its final line records exactly 50,243
used and retired, not a Bash exit, output, or speed result. Its
explicit authenticated example scopes are not a general process driver.

Tests for the multiway region cover 11,880 Rust cuts and their split
continuations, 90 Linux executions of the same raw classifier, and 80
V8 interval, lap-power and latest-reply checks on the checked Wasm
function body. They include independent interior entry, live flags,
the first funded predicate, denied and unpaid reads, and a nonzero
carry witness. The older single-data-exit tests remain.

`proof/CountedRead.lean` proves modular rank observations, unsigned
countdown, paid-read and branch funding, source-ordered earliest
selection, and accounting for denial. `proof/ReadSeries.lean` supplies
the abstract latest-reply criterion. The x86 adapter, actual permission
map and Wasm-backed Rust runner have independent tests, not a complete
machine-checked refinement.
