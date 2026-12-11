# Direct loop body prototype – acceptance and timing

Base source tree: 1f33ad1a1ddaadcf6001340ef8580c3d68ae6c28. Use the ordinary Rust engine with the same pinned Rust 1.91.1 toolchain, Node v24.22.3 (V8 13.6.233.17). No changes to the ordinary product interface, thresholds or legacy acceptance. The tests run GNU as and ld and use native Linux output/exit as one oracle and scalar instruction boundaries as a separate one.

- Original: ELF `branchLoad` contains a real 32-bit memory load, then a diamond (6 or 7 guest instructions per lap). It is never replaced.
- `registerSamePc`: 7-byte MOV immediate replaces the 7-byte address calculation during setup; 2-byte register MOV replaces the 2-byte load. Every instruction start remains identical. Its RSI holds 3 instead of the data address. Both guests output identical bytes and exit 37.
- `branchReg` is the historical register-only comparison: same branches and retired hot sequence, but an extra setup instruction and different layout. `registerCarry` is an existing independent negative control; no change in its generated region.
- `prefix.mjs` checks two real normal-path generated modules against an independent instruction-step oracle, including guest PC/flags/GPR/retired/LAST at every chosen cut, a harmless read callback refusing service before a reached instruction, early backedges and zero budget. It additionally runs both ELF inputs normally to native output and exit. This is not a Linux whole-program equivalence proof. The scoped read experiment, if composed separately, only caches on an explicit success status of 2.
- Isolated AB/BA benchmark, with the same two engine builds in one process. `BASE` and `NEXT` are independently built ordinary compiler Wasm files. Both must use a compatible JavaScript binder; this is the direct-branch-only harness, not a substitute for the four-variant package test. `RID` controls order reversal. Warm 5 × one million retirements, then 14 alternating paired windows of one million; the run checks no compile, request or bind during each timed window. Each new process yields a median across paired windows; N independent such medians are summarized. Time is the wall cost of the harness's normal run call, not Rust parser/compilation wall time.
- `prepare.mjs` measures one **promoting guest branch plus** graph construction, Rust region emission and JS return; not pure codegen. `compile.mjs` separately measures V8 `WebAssembly.compile` to completion, not final native tier-up. For equivalent module bytes it compiles once per fresh process, never treats a cached second compile as a measurement.

From the engine crate, after `make build BUILD=/new`:

```sh
SODS_WASM=/new/sods.wasm node tests/branch-dag/matched-pc.mjs
SODS_WASM=/new/sods.wasm node tests/branch-dag/prefix.mjs
SODS_WASM=/new/sods.wasm node --test --test-name-pattern='compiled loop budgets|immutable diamond|diamond regions preserve|same-owner pure' tests/regions.test.mjs
for i in 1 2 3 4 5 6 7 8; do
  SODS_WASM=/old/sods.wasm BASE=/old/sods.wasm NEXT=/new/sods.wasm RID="$i" node tests/branch-dag/paired.mjs
done
```

Use the same quiet core and runtime for both members. Benchmarks print the two compiler digests and actual emitted module digests/bytes. Save outputs rather than treating this run as a portable speed guarantee.
