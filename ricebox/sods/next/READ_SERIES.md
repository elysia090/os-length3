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

## Costs and evidence

For `k` completed laps, body length `L`, and row dimension `d`, indexed
state application uses `O(d² (log(k+1) + log(L+1) + 1))` word operations.
Unindexed data observation can still probe all funded words. Their
addresses are independent of prior values; this lower bound is on
observation work, not on serial dependence depth. Preparation and
checking are separate. This checkpoint does not build an index for
arbitrary initial data.

With three actual environment entries, the pinned static Bash executes the
real 17-byte scan at `0x4169a0` to `0x4169b1`: 20 retirements, four
current-owner probes and two checked Wasm transfers. In total the executable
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
