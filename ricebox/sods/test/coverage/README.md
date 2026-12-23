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
| Execution and skipping | `runBatched_eq`, `target_correct` | `exec` paid accounting, orbit budget windows; `test/unit/exec/stream.rs`: an arm entry as the short lap's exit | a fixed number of outputs or system calls over 2^20–2^26 laps costs the same: about 2 µs per event |
| Closure of the transition | `Formula.execute_eq` | `products_close_at_the_degree_the_lap_requires`, `a_quadratic_order_is_solved_by_monotone_pieces_in_every_window`, `polynomial_words_match_a_direct_walk` | affine, cubic and cross terms, an order on a quadratic, xorshift feedback (a GF(2) matrix) and x = x·x + c (a 2-adic contraction, found as a cycle) solved |
| Unobservable disturbance | `LinearBridge.observability_finite`, `unipotent_admitted` | `nonzero_leaks_first_at_the_last_recurrence_word`, `a_register_dead_after_the_exit_need_not_close`, `a_difference_closes_while_its_terms_do_not` | a register dead at the exit and a disturbance that cancels in the guard are solved: the orbit closes the span of what is observed |
| Transient, period, degree | `horizon_exact`, `loss_le`, `vanishing_prefix` | `transient_hits_inside_at_and_after_the_boundary`, `every_period_and_every_short_horizon_match_the_oracle`, `a_period_three_rotation_with_drift_skips_the_whole_budget`, `nonzero_only_needs_the_recurrence_prefix`, `an_ungated_period_falls_back_to_direct_reads` | LCG, reversal, `x = 3x` and an `xchg` rotation solved |
| 2-adic roots | `first_root`, `height_bound`, `Compact.leaves_bound` | `test/unit/solver/coset.rs`: every family against evaluation; cosets plus splits below 2d | |
| Compound guards | `CosetDiff.insertCoset_partition`, `collapse_length_le`, `firstMatchCollapsed_eq` | atoms combine by first exit; no partition is built | OR, AND, `jl` (SF ≠ OF), `jbe` (CF ∨ ZF), `test` against a low mask, and an unknown memory predicate solved |
| Memory operators | none | `test/unit/exec/stream.rs`: folds, compare, search and rotated scan against the interpreter at every budget | fill, byte copy, LZ77 copy, strlen, memcmp, byte sum and Horner hash run as page transfers at 1.8–2.9 ns/byte |
| Restoration and hybrid | | orbit restoration and budget tests | restored state exact at every size; warp, step, warp is solved between its arms |
| Complexity | `total_little_o_linear`, `liftWork_le_three` | `test/unit/exec/stream.rs`: a chase into a cycle and a null-terminated list walk | 2^28 laps in under a millisecond; a pointer chase over a ring costs its ring, not its laps |

## Open

Nothing in this runner is open. Every register loop is solved, and
every memory loop runs as a page transfer, linear in its bytes at
1.6–2.5 ns per byte. What remains is a fixed cost: about 2 µs for
each output or system call, and about half a millisecond to set up a
guard on
memory that the solver cannot read (measured at 2^12 laps only).
