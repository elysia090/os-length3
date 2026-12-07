# Execute the Sods translator on Wasm RTL

This is the translator witness, not a virtual Linux boot. On the CPU model
that runs validated WebAssembly, run the existing Sods Wasm translator to
translate an ordinary **x86-64 Linux ELF**. Check the emitted Wasm bytes and
the entire final state against a standard WebAssembly engine and an
independent reference model.

## Build the exact input

The 8,510,363-byte, import-free Sods module is reproducible from
[`40a1c73f`](https://github.com/elysia090/os-length3/commit/40a1c73fc14f848209c341ccf05f3161507fb9ca)
and its `ricebox/sods/Cargo.lock` (SHA256
`8fd3bdd166f2308a285623ed4b0967fea887f36e1ada0d5579dd6a5414e89464`).
From this directory in a checkout containing that commit, using GNU
`sha256sum` and the x86-64 Linux Rust toolchain:

```sh
rustup toolchain install --profile minimal --target wasm32-unknown-unknown 1.100.0
artifact=$(mktemp)
SODS_FETCH=1 rustup run 1.100.0 ./reproduce-sods-wasm.sh ../../.. "$artifact"
./verify.sh "$artifact"
```

Omit `SODS_FETCH=1` for an offline build with a populated Cargo cache.
The builder checks Rust 1.100.0's exact compiler commit
`0ef1bc386059596dada8fb65b50425aab2ea637a` (LLVM 23.1.5) and compiles
with the source's release profile (fat LTO, one codegen unit, debug level
1 and no extra features). Two fresh builds from different source and
Cargo-cache paths reproduced the original **complete** SHA256
`fb0209df4ab379d143fe25c29ef1c46700d7aaa6e4603ad9345ea989cc7b01f4`.
The two prefix maps restore the literal paths in panic locations and
DWARF. The paths need not exist; no original binary is a build input.

## Verify on Wasm RTL

`./verify.sh /path/to/sods.wasm` is offline and requires the exact input
hash above.

Required: Python 3, Node.js with a standard WebAssembly implementation,
Lean 4.27.0, OCaml 5.3.0 / Hardcaml v0.17.1 / Dune 3.20.2, C++20 and
Verilator 5.055 devel (v5.054-474-geb5a00532). Use a writable `TMPDIR`
with space for the RTL build. The 592-byte ET_EXEC test input has a single
observable purpose (exit 37). `exit-37.hex` gives the exact bytes generated
from `exit.S` using GNU as/ld 2.47, independent of assembler defaults in
a reader's local installation:
```sh
as --64 exit.S -o exit.o
ld -m elf_x86_64 -static -s --build-id=none -z noseparate-code -entry=_start exit.o -o exit.elf
```
No generated HDL, translated answers, or test traces are inputs to RTL.

## From bytes to execution

* `frontend_sods.py` reads the original sections, checks typed controls,
  lowers stack positions into frame slots and records original PCs. It
  admits this integer/structured control profile, including a fixed
  funcref table. It does not encode runtime branches or workloads.
* `image_sods.py` creates independent ROM images for instruction operands,
  direct/indirect call metadata and the initial table, plus the active
  data segments and otherwise-zero backing bytes. The runtime resolves
  the actual unsigned index, null descriptor and canonical matching
  signature. Its registers and branch outcomes are not provided by the
  host. On this pin all 26,491 branch arms have no nontrivial slot moves.
  The [shared frame pass](../frame-init.md) prunes unobservable zero stores.
  [Copy forwarding](../copy-forwarding.md) also removes redundant frame transfers.
  Unsupported instructions on an actual path fail explicitly, including
  floating-point arithmetic; the chosen input has no executed FP.
* `rtl/` implements actual direct and typed indirect calls, the integer
  ALU with a restoring unsigned divider, bounds-checked linear reads and
  writes and `memory.grow`. The 32-page reserved backing is initially
  zero outside logical memory and not visible until an accepted grow.
  An allocation that exceeds the reservation returns the Wasm failure
  value. The sample grows from 22 to 29 pages.
* `sim/sods.cc` supplies the immutable ROMs and three separately counted
  synchronous 1R1W storage pools: 64-bit byte-enabled linear memory,
  private frame registers, and call-return contexts. It calls the real
  `sods_alloc` / `sods_translate` / `sods_output_ptr` /
  `sods_output_len` ABI. The two checkers run afterwards and do not
  participate in simulator execution. `profile-sods.mjs` is an optional
  instrumented *reference* (requires LLVM objdump); it checks that the
  additional counters did not alter the full result.
* `proof/Boundaries.lean` proves exact page-counter grow refinement under
  the hidden-zero invariant, success bounds for the small page counter,
  and that using low ten address bits for the table cannot introduce a
  truncated index alias past the unsigned index guard. The import-free
  binary, parser, whole control path and RTL are qualified by the
  differential under this test, not a theorem for arbitrary Wasm.
  [The Cozaic word-window proof](../cozaic/proof/Window.lean) explains
  the common little-endian byte-lane protocol. That proof is not an
  equivalence proof of the new physical backend.

## Receipt

`sods_translate` takes 9,811,864 simulated cycles (13,640,316 before
shortening frame initialization and forwarding copies). The ABI calls
together take 9,814,814 cycles including reset/entry, with at most 23
live frames. The RTL trace retains 2,792,201 of the reference's 3,949,468
decoded records, omitting only 1,157,267 bound-preserving `local.get` copies.
The count includes synthetic returns and excludes zero-effect structure.
The 11,964 dynamic indirect calls and two grows are unchanged. Data bus
R/W 434,663/345,419, separate frame RAM 3,105,093/2,197,339,
return-context RAM 73,485/73,485.

* Translated Wasm: 3,280 bytes, SHA256
  `bc927b42e203c565f489e129e1058998634a24980b9003bcd84c4359b6e297ed`.
* Entire 29-page memory SHA256
  `a9a97de5c4c2f8bed7782c9620e8406a16af8c0c01948c61aba254b2c4eea242`.

The *output* guest Wasm is a different module. It imports shared machine
memory and host services; producing it does not run the ELF or boot any
kernel in this circuit. Runtime-installed cross-module code/table joining,
interruption, host adapters, full Wasm semantics, DDR timing, board MHz,
and the boundaries of the public Sods product are separate. No general
speedup for Linux, or for Sods's native host, follows from these numbers.
