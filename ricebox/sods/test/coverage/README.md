# Coverage of the execution model

`scaling.ts` runs one loop per coverage item in the Direct path at two
sizes. Each loop must exit and write exactly like native Linux. A loop is
*solved* when the larger size costs no more than the smaller one plus a
fixed compile time; otherwise its laps ran one by one (*linear*).

    SODS_WASM=compiler.wasm node test/coverage/scaling.ts [filter]

Every item below was checked against the Lean model
([`proof/Execution.lean`](../../proof/Execution.lean)), the Rust tests,
and this runner. All runner loops are exact. The open items are listed
under [Gaps](#gaps).

| Area | Items | Lean | Rust tests | Runtime |
|---|---|---|---|---|
| 1 Execution and skipping | 1.1–1.6 | `runBatched_eq`, `target_correct` | `exec` paid accounting, orbit budget windows | budget cuts in `test/runtime`; repeated events exact but linear (G3) |
| 2 Closure of the transition | 2.1, 2.2 | `Formula.execute_eq` | `products_close_at_the_degree_the_lap_requires` | affine, cubic and cross terms solved |
| | 2.3 | | `a_quadratic_order_is_read_directly…` | an order on a quadratic is read lap by lap |
| | 2.5, 2.6 | | | divergent and XOR feedback fall back, no slower than plain compiled code |
| 3 Unobservable disturbance | 3.1, 3.2 | `LinearBridge.observability_finite` | | exact, but a dead nonlinear register blocks the cut (G1) |
| | 3.3–3.6 | `unipotent_admitted` | `nonzero_leaks_first_at_the_last_recurrence_word` (3.5) | |
| 4 Transient, period, degree | 4.1, 4.3 | `horizon_exact` | `transient_hits_inside_at_and_after_the_boundary`, `every_period_and_every_short_horizon_match_the_oracle` | |
| | 4.2, 4.4 | | `a_period_three_rotation_with_drift_skips_the_whole_budget` | LCG, reversal, `x = 3x` and an `xchg` rotation solved |
| | 4.5–4.7 | `loss_le`, `vanishing_prefix` | `nonzero_only_needs_the_recurrence_prefix`, `an_ungated_period_falls_back_to_direct_reads` | |
| 5 2-adic roots | 5.1–5.9 | `first_root`, `height_bound`, `Compact.leaves_bound` | `test/unit/solver/coset.rs`: every family against evaluation; cosets plus splits below 2d | |
| 6 Compound guards | 6.1–6.6 | `CosetDiff.insertCoset_partition`, `collapse_length_le` | no partition in Rust: atoms combine by first exit | |
| | 6.7, 6.8 | `firstMatchCollapsed_eq` | | OR, AND, `jl` (SF ≠ OF), `jbe` (CF ∨ ZF) and an unknown memory predicate solved |
| 7 Memory operators | 7.1–7.6 | none | `test/unit/exec/stream.rs`: folds, compare, search and rotated scan against the interpreter at every budget | fill, byte copy, LZ77 copy, strlen, memcmp, byte sum and Horner hash run as page transfers at 1.8–2.9 ns/byte (were 17–75) |
| 8 Restoration and hybrid | 8.1, 8.4 | | orbit restoration and budget tests | restored state exact at every size |
| | 8.2, 8.3 | | | dead registers (G1); warp, step, warp is linear (G3) |
| 9 Complexity | 9.1 | `total_little_o_linear` | | 2^28 laps in under a millisecond |
| | 9.2 | `liftWork_le_three` | | |
| | 9.3 | | | events every 2^10 laps: linear (G3) |
| | 9.4 | | | pointer chase and hash chains no slower than plain compiled code |

## Gaps

- **G1** A register that is dead after the exit still has to close under
  the transition. Liveness at the exit block would admit 3.1, 3.2 and 8.2①.
- **G2** (closed) The loop solver read instructions on its own and
  lacked `xchg`. Interpreter and solver now share `ir::Op`; the Wasm
  emitter still reads decoded instructions.
- **G3** A lap with a rare arm, such as an output every 2^k laps, is not
  cut between events. The arm's guard is a coset, so the cost should be
  E · polylog(N), not N.
- **G4** (closed) Memory loops run as page transfers: fills, copies
  with any overlap, folds (sum, Horner), scans against an invariant or a
  second stream, with a counter, a middle exit or a JMP-closed rotation.
  The cost stays linear in bytes, as it must, at a memset/memcpy
  constant. Qword copies still go through their own span kernel.
