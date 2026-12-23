# Coverage of the execution model

`scaling.ts` runs one loop per case in the Direct path at two sizes.
Each loop must exit and write exactly like native Linux. A loop is
*solved* when the larger size costs no more than the smaller one plus a
fixed compile time; otherwise its laps ran one by one (*linear*).

    SODS_WASM=compiler.wasm node test/coverage/scaling.ts [filter]

The filter matches a case label, for example `memory` or `guards`. Each
area was checked against the Lean model
([`proof/Execution.lean`](../../proof/Execution.lean)), the Rust tests
and this runner. Every runner loop is exact. What is still open is
listed under [Open](#open).

| Area | Lean | Rust tests | Runtime |
|---|---|---|---|
| Execution and skipping | `runBatched_eq`, `target_correct` | `exec` paid accounting, orbit budget windows | budget cuts in `test/runtime`; a lap with a system call every 2^k laps is exact but linear |
| Closure of the transition | `Formula.execute_eq` | `products_close_at_the_degree_the_lap_requires` | affine, cubic and cross terms solved; an order on a quadratic is read lap by lap; divergent and XOR feedback fall back, no slower than plain compiled code |
| Unobservable disturbance | `LinearBridge.observability_finite`, `unipotent_admitted` | `nonzero_leaks_first_at_the_last_recurrence_word` | exact, but a dead nonlinear register blocks the cut |
| Transient, period, degree | `horizon_exact`, `loss_le`, `vanishing_prefix` | `transient_hits_inside_at_and_after_the_boundary`, `every_period_and_every_short_horizon_match_the_oracle`, `a_period_three_rotation_with_drift_skips_the_whole_budget`, `nonzero_only_needs_the_recurrence_prefix`, `an_ungated_period_falls_back_to_direct_reads` | LCG, reversal, `x = 3x` and an `xchg` rotation solved |
| 2-adic roots | `first_root`, `height_bound`, `Compact.leaves_bound` | `test/unit/solver/coset.rs`: every family against evaluation; cosets plus splits below 2d | |
| Compound guards | `CosetDiff.insertCoset_partition`, `collapse_length_le`, `firstMatchCollapsed_eq` | atoms combine by first exit; no partition is built | OR, AND, `jl` (SF ≠ OF), `jbe` (CF ∨ ZF), `test` against a low mask, and an unknown memory predicate solved |
| Memory operators | none | `test/unit/exec/stream.rs`: folds, compare, search and rotated scan against the interpreter at every budget | fill, byte copy, LZ77 copy, strlen, memcmp, byte sum and Horner hash run as page transfers at 1.8–2.9 ns/byte |
| Restoration and hybrid | | orbit restoration and budget tests | restored state exact at every size; a register-only rare arm is solved |
| Complexity | `total_little_o_linear`, `liftWork_le_three` | | 2^28 laps in under a millisecond; pointer chase and hash chains no slower than plain compiled code |

## Open

- **Dead registers.** A register that is dead after the exit still has
  to close under the transition. Liveness at the exit block would admit
  the unobserved nonlinear and cancelling disturbance cases.
- **Rare events.** A lap whose rare arm makes a system call or breaks
  closure (warp, step, warp) is not cut between events. The arm's guard
  is a coset, so the cost should be E · polylog(N), not N.
- **Emitter.** Interpreter and solver share `ir::Op`; the Wasm emitter
  still reads decoded instructions.
