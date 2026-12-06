# Initialize only locals whose zero value can be observed

A freshly called Wasm function receives the argument values and logically
starts with zeroed non-parameter locals. If every path to a local's first
read writes it first, the hardware need not perform its initial write.

For the validated instruction graph (including every branch arm and
backedge), let `R(p)` be the local slots read at `p`, `W(p)` the slots
written, and `succ(p)` its successors. The entry-live set is the least
solution of

    L(p) = R(p) ∪ ((⋃ q ∈ succ(p), L(q)) ∖ W(p)).

This is an exact **graph** criterion, not an oracle for which branches
are feasible at runtime. Arguments stay in their original prefix.
Permute the remaining local slots so the members of `L(entry)` form the
next contiguous span. Write zeros only in that span. Keep stack slots,
frame stride, ROM field widths and all 1R1W ports fixed. Direct calls,
indirect table descriptors and export entries encode the end of the zero
span, not the number of locals; all local operand bindings use the same
permutation. No runtime bit lookup or clearing bitmap is needed.

[`proof/FrameInit.lean`](proof/FrameInit.lean) proves preservation of local
observations along every finite walk covered by a closed liveness
certificate, independent of stale physical data. It also proves the
injective renaming property and necessity on a concrete trace: if a local's
initial value is read before its first write, choosing a different stale
value can change its observed operand. This is not a proof of the Wasm
parser, branch feasibility, host interface, or Verilog generation.
The [shared implementation](frame_init.py) rejects nonempty join copies
(as do these image backends), accounts for reads before a write in the
same instruction, and does not use an actual trace as input.

From this directory, run the reference graph tests with
`python3 -B -m unittest discover -s test -p test_frame_init.py`. They
compare the dataflow solution with an independent per-slot reachability
oracle on 4,096 seeded graphs, in addition to directed branch, backedge,
trap, read-before-write and unsupported join-move checks.

The [Cozaic](cozaic/README.md) and [Sods](sods/README.md) offline witnesses
check the pinned original Wasm inputs against independent executions.
The table isolates zero initialization, before
[copy forwarding](copy-forwarding.md) was applied. Run the same commands
at the baseline
[`f023f865`](https://github.com/elysia090/os-length3/commit/f023f865b827df80229329344d2532524b02decd)
and with the zero-initialization pass alone, using the same binaries. Use simulated clocks, not
host runtime or a board Fmax estimate:

| Witness | Clocks before → after | Private frame writes before → after |
| --- | ---: | ---: |
| Cozaic `compiler_run` (16,525 original instruction offsets) | 55,285 → 54,529 | 14,901 → 14,145 |
| Sods translator, all ABI calls (3,949,468 decoded records) | 13,643,850 → 13,286,615 | 3,711,841 → 3,354,606 |

Only the zero writes were removed; read and write counts for other
storage pools, output bytes and full linear memory agree. This pass
does not remove any user-visible Wasm operation or lower the simulation's
original-instruction denominator.
