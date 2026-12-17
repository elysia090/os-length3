# Checked memory read series

A loop that consumes live data is not automatically a sequential guest
interpreter. The first demand, any failure, and every funded interior cut
still have to occur in the right order.

The admitted source has one Qword load at the head, a quiet affine body,
and a final zero-flag condition with a taken backedge. Its ordinary x86
meaning produces symbolic rows for the full state (including the saved
flag operands), the effective address, and the branch observation. Call
the just-read word `r` and the normalized lap

```
T(x,r) = A x + b + B r       h(x) = current load address
```

The checker derives row equalities rather than matching a set of guest
instructions. It checks that the observed zero tests the read word,
`h(T(x,r)) = h(x) + stride` for all state/response words, the stride is a
positive low-user multiple of 8, and `A B = 0`. The address and the last-read
representation are therefore checked independently. An additive address
coefficient involving `r` and a nonzero retained response coefficient are
separate explicit failures. They are not general impossibility claims.

Execution queries the live authorized words in the exact stride order,
up to the first zero/nonzero branch result, denied read, or funded limit.
It does not materialize a guest state per probe. The same generated Wasm
binary applies the powers of `A x + b`, inserts the last response, and
evaluates the precise paid interior suffix. Arbitrary declared interior
entries first use their own real state and flags; they do not invent a
preceding read or replay a lap. The first denied byte consumes a funded
attempt, but that load does not publish a register or retire. Reading the
terminator with an unfunded branch gives an interior budget cut, not a
fallthrough. No destination code is read by this effect.

At the ordinary `UserTask` entry, the existing read window's decoded
one-load backedge can nominate this series. The verifier still checks
its exact ELF window and the same data/transfer premises. A failed
nomination leaves the existing finite read window and control boundary
unchanged. A funded branch publishes the selected RIP; obtaining code
there is a separate funded operation. Interior grants resume using the
owner's actual suffix state and exact flag knowledge, not a fresh
load or guessed result. In task reports, `series` distinguishes paid
logical attempts, index queries, indexed words, and physical owner
read attempts. `reads` counts actual copies and attempts.

## Costs and evidence

For `k` completed laps, body length `L`, and row dimension `d`, indexed
state application uses `O(d² (log(k+1) + log(L+1) + 1))` word operations.
Unindexed data observation can still probe all funded words. Their
addresses are independent of prior values; this lower bound is on
observation work, not on serial dependence depth.

An aligned unit-stride scan that stops on zero can use the owner's exact
zero index over the initialized stack suffix. For a completely covered
prefix, `O(log₆₄ N)` index work replaces repeated predicate reads, with
at most two actual response-word reads to reconstruct a budget-limited
endpoint. At a covered zero exit the exact last word is already known,
so no scalar owner read is necessary. Coverage never grants bytes beyond
the named prefix. Actual successful writes update every affected word;
a denied or unfunded data access publishes no partial word.

The owner currently constructs the index eagerly in
`O(N)` during memory preparation and updates touched words in
`O(log₆₄ N)` each. No wall-time benefit has been measured. For one small
or uncertain scan without reuse, a full eager index cannot be presumed
to save work: it can visit more initial words than the whole demand.
Keep any future default decision separate and charge preparation and
updates; a lazy or producer-supplied index is the safer starting point
when reuse is not known. The unindexed query still uses the same checked
transfer and exact observation contract, not an old guest executor.

With three actual environment entries, the pinned static Bash executes the
real 17-byte scan at `0x4169a0` to `0x4169b1`: 20 retirements,
four logical reads, one exact index query, zero scalar owner reads,
and two checked Wasm transfers. The 257-entry real-fixture check retires
1,290 instructions in the same guest interval: 258 logical reads,
one index query and zero scalar owner reads. In total the executable
example reaches this PC after 31 real guest retirements, not a process
exit. A separate 512-trip witness uses 2,560 retirements and 512 data
probes with the same powered transfer mechanism.

`proof/ReadSeries.lean` proves the unrestricted response-lap algebra,
whole-lap debit conditions, and an observation lower bound in their
stated model. It does not prove the Rust x86 decoder or the memory
backend. All five source instruction boundaries and interior resumes are
checked in differential tests. Actual V8 tests run the checked kernel on
both a raw ADD body and a different raw LEA body: their full transfers
agree, but their earlier flags remain distinct. This is not a whole-Bash
latency claim, and the prior runtime is not called.
