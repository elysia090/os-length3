# Proof boundary and replay

From the parent directory run `./check.sh` for the combined check. To check
just the schedule, run `lean -DwarningAsError=true -q Schedule.lean` here.
`lean-toolchain` pins Lean 4.27.0; the proofs use its bundled libraries only.

**What II=1 means.** For a given graph node `u`, iteration `i` issues at
`i * II + phase(u)`. `Fixed.edges_iff` proves that this schedule meets every
supplied dependency in every iteration exactly when each edge satisfies
`phase(src) + latency ≤ distance * II + phase(dst)`. `Fixed.ports_iff` checks
the independent 1R1W port limit by phase residues. At II=1 two reads per
iteration conflict even if their values are independent. A one-load pointer
chase has no port conflict but needs `II ≥ readLatency`: strict dependence
alone does **not** rule out II=1 when the result is usable the next clock.

**The concrete positive case.** The map reads aligned source word `i` at tick
`i`, computes a pure 32-bit function and writes destination word `i` at
`i+D`, where `D = readLatency + aluLatency > 0`. `Map.map_correct` proves
exact tags, addresses and values of all reads/writes at every tick (including
fill, drain, and empty jobs) and equality of **all** memory after drain with
sequential execution. It quantifies over every finite count, initial memory
and arbitrary unused register values. The clock model samples actual memory;
its write uses the previously sampled value, not the initial word. Its tag
history models the fixed-delay response, not a prescribed storage layout.

**Which overlaps work?** An older store to a later read's word must commit
*strictly before* that read. No same-word simultaneous-port convention is
assumed. For contiguous, in-range streams put δ = dstBase − srcBase in
**words**. `Map.contiguous_safe_iff` proves the hazard exists exactly when
`0 < δ ≤ D` and `δ < count`. In-place, reverse overlap and sufficiently far
forward overlap are safe. The last case may read a previously **written**
word; the theorem compares against the serial read at that iteration.
No other agent may access or mutate the memory during the job.

**From Wasm.** `Region.lean` proves `WasmRegion.scheduled_wasm`, connecting
the supported scalar Wasm instruction constructor and an aligned word view
of 65,536 arbitrary bytes to this schedule. For the steady-state claim the
request ports accept every cycle and the latencies are fixed. These are not
proofs of arbitrary Wasm control flow, a general optimal scheduler, binary
decoder correctness, hardware RTL equivalence, wall-clock frequency, or
behavior with an unscheduled competing memory master.
