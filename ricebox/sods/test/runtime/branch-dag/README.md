# Branch loops: exact cuts and warm execution

Run these checks from the Sods directory on Linux x86-64 with Node, GNU
`as`, `ld`, `nm` and `objdump`:

```sh
make compiler
export SODS_WASM="$PWD/compiler.wasm"
node test/runtime/branch-dag/matched-pc.mjs
node test/runtime/branch-dag/prefix.mjs
node --test test/runtime/regions.test.mjs
```

- `branchLoad` reads a 32-bit word and takes one of two paths per lap.
  `registerSamePc` uses the same value in a register and keeps every
  instruction address. Both must produce the same bytes and exit 37.
- `branchReg` changes the layout. `short7of8` changes the branch bias.
  `registerCarry` checks a loop with a live carry dependency. Report these
  workloads separately.
- `prefix.mjs` checks the generated functions against an instruction-step
  oracle. Every cut checks PC, flags, registers, last completed PC, retired
  instructions and read count. Cases include a rejected read and zero budget.

## Compare two compilers

Use two ordinary compiler builds with the same compatible JavaScript binder.
Set `BASE` and `NEXT` to their absolute Wasm paths. Keep the CPU and runtime
the same. Run the following from the source tree that supplies the binder:

```sh
export BASE NEXT
export SODS_WASM="$NEXT"
for i in 1 2 3 4 5 6 7 8; do
  RID="$i" node test/runtime/branch-dag/paired.mjs
done
```

Each process warms both engines for five one-million-instruction windows,
then measures 14 alternating pairs of `run(1000000)` calls. Each must retire
exactly one million instructions with no build, binding or new request.
Keep the raw timings and module digests. Summarize paired differences per
workload within a process, then across independent processes.

`prepare.mjs` separately measures the promoting guest branch, graph
construction, Wasm emission and return to JavaScript. Set `RECEIPTS` to
an empty directory to save both generated modules. In a fresh process,
`node test/runtime/branch-dag/compile.mjs "$RECEIPTS" branchLoad 1`
times `WebAssembly.compile`, not native tier-up. It compiles identical
bytes only once. Neither measure includes [SDK startup](../../README.md#direct-sdk-wall-time).
