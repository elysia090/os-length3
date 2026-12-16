# Sods prototype: Compiler, Verifieder, Execution

This standalone Rust crate is additive. It neither replaces nor calls the
existing Sods runtime. It is not yet a general x86, Linux, or Debian
implementation.

## One cut

Given an authorized entry and a budget, the result is the exact funded quiet
prefix or the first funded observation. A result records the continuation,
published state, attempted work and retired instructions. Exhausting budget
before an observation must not attempt it. The source language distinguishes
quiet transfers, control, and observations. No guest-instruction replay is used
inside an admitted quiet region.

1. `src/compiler/` obtains the effect from the declared semantic source,
   composes its transfers, and emits the Wasm kernel and indexed cut data.
   The x86 frontend binds exact RIP/width/operand facts from authorized bytes.
2. `src/verifieder/` verifies evidence against the source and accepts only
   the exact Wasm module that it independently checks and owns. The bounded
   Newton test returns either its coefficient rows or an explicit input
   witnessing failure of that representation. Rejection does not establish
   that the guest work is necessarily sequential.
3. `src/execution/` accepts only a checked plan. It selects and applies the
   ranked cut, reads or commits a funded mapped effect if required, and
   publishes the architectural result. No code calls the prior runtime.

```text
src/
  model.rs
  compiler/
    elf.rs
    x86/{profile,decode,meaning,affine,views,read_series,write_series,scatter}.rs
    wasm.rs
  verifieder/
    elf.rs, x86.rs, frontier.rs
    closure.rs, newton.rs, observations.rs, read_series.rs, write_series.rs, scatter.rs, wasm.rs
  execution/
    initial_stack.rs, memory.rs, linux_thread.rs
    x86.rs, rank.rs, read_series.rs, write_series.rs, scatter.rs, wasm.rs
```

Each of the three directories has a `mod.rs` entry point. The top-down
sequence for x86 is decode, common meaning, then the exact transfer and
observation it admits. `views.rs` derives when a narrow projected word
can stay in the wide raw carrier until an architectural cut, rather than
claiming every 32-bit expression is affine as a complete 64-bit value.

## What runs, what is checked

- Typed affine/AND-XOR transfers, indexed phase jumps, exact first zero of
  supported affine/Newton guards, and an OR/AND relation with checked
  lifetimes. Application work is tied to the indexed cut, dimensions and
  guards rather than retired loop laps. Preparation is separate:
  dense coefficients use up to `O((C+64P)d³)` work and
  `O((C+64P)d²)` storage for `C` cells, `P` phases and dimension `d`;
  guarded graphs also materialize per-phase orbit metadata.
- The runtime decodes and fuses the literal checked Wasm kernel, not the
  x86 instruction stream. It is a constrained Rust Wasm-body backend,
  not a general Wasm engine. Native V8 tests independently run the same
  checked function body in a test envelope. Strict byte decoding fixes
  the canonical row/column order, so the lowered kernel stores only the
  dimension and algebra, not d² offsets. The last coefficient seeds each
  payload row and the proved homogeneous output is not produced. This
  leaves (d-1)² terms for the host evaluator without changing Wasm bytes.
- The bounded x86 profile, atomic mapped read/write effects and current
  uncovered surfaces are in [X86.md](X86.md). The first 11 actual
  instructions of the pinned static Bash reach `0x4169a0`: real startup,
  stack store/transfer, live `argc` and native-width arithmetic. The
  [checked memory read series](READ_SERIES.md) now reaches `0x4169b1` with
  31 total retirements when supplied three environment entries. In that
  scan one owned zero-index query accounts for four logical reads and no
  scalar owner reads. Index build and update costs are separate. The
  [checked write series](WRITE_SERIES.md) reaches `0x4169f8` after 117
  total retirements: the real 256-byte zeroing loop publishes one span.
  The [weighted auxiliary vector cut](SCATTER.md) then reaches
  `0x416a1d` after 275 total retirements. The same stripe and scatter
  representations, with the permission-run bound, reach `0x416a80`
  after 528 total retirements. The [checked read window](READ_WINDOW.md)
  obtains the three live program-header inputs and applies the resulting
  four-instruction cut once, reaching `0x416ab7` after 535 total retirements.
  The [counted read](COUNTED_READ.md) obtains the real dynamic-table
  address context from the program headers; the following live operand
  reads reach the first RELA loop at `0x416b44` after 582 retires, with
  no relocations applied yet. The [ordered record cut](ORDERED_RECORDS.md)
  executes all 3,518 RELA stores from live owner data and reaches
  `0x416b6f` after 49,836 total retires. [Indirect control, repeated
  stores and the libc cuts](REPEATED_STORE.md) reach `0x4facfd` after
  50,051. The same [weighted scatter](SCATTER.md) also batches the
  libc byte scan, continuing to the TLS program-header loop at
  `0x513d4f` after 50,106. The [rotated multiway read](COUNTED_READ.md)
  then classifies the live records in source path order and follows
  the no-PT_TLS continuation. The [checked word expression cover](WORD_CUT.md)
  composes the mixed arithmetic and bitwise scopes and, with the checked
  memory and control effects, reaches the long-mode RET at `0x513d01`.
  Its [checked loaded successor](LOADED_TARGET.md) allows the example to
  reach the [first funded Linux request](LINUX_THREAD.md) at `0x5192d5`.
  The owner acknowledges the actual FS-base update once. Its
  [checked XMM bank](XMM_BANK.md) then publishes the two real vector
  transfers. The [width-aware owner frontier](WIDTH_STORE.md) completes
  the second thread request and the concrete sixteen-byte TLS store.
  The next [ordered copy and FS load](COPY_FS.md) use that same owner
  and reach the post-initialization continuation at `0x4fae08`.
  The final `totalUsed=50372 totalRetired=50372` comes from exact per-grant
  `GRANT_ACCOUNT` lines. No Bash I/O or exit is claimed.
- [Proof replay](proof/README.md) and [admission gate](ADMISSION.md)
  distinguish machine-checked normalized cuts from native differential
  tests and complete-implementation proofs. The x86 decoder, memory map,
  general host requests, and whole Linux ABI are not proved by the
  normalized cut theorem.

```sh
cargo test --release --locked --offline --all-targets
cargo build --release --locked --offline --lib --target wasm32-unknown-unknown
```

Native tests require Linux x86-64 with GNU `as`, `ld`, and `nm`;
Wasm tests require Node 24. The pinned Bash ELF is not redistributed.
With the exact authorized fixture, add `SODS_BASH_ELF=/path/to/bash` and
`-- --include-ignored` to include the real-file tests, then:

```sh
cargo run --release --locked --offline --example bash_prefix -- "$SODS_BASH_ELF"
```
