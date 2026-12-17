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
