# Run the existing Cozaic module on Wasm CPU

This is a bounded execution witness, separate from the II=1 [fast region](../).
It runs an **unchanged Cozaic WebAssembly binary** through the execution model
of its own code: function entry and calls, branches, i32/i64 arithmetic, the
mutable stack-pointer global, little-endian memory and bulk memory operations.
The emitted Hardcaml RTL, not the host Wasm engine, decides which instruction
runs, where it goes, and what it reads and writes. The resulting x86-64 ELF is
evidence of the compiler workload. This circuit does not execute x86.

## Reproduce

Use Cozaic at os-length3 commit `82c271bc4f9abb0936c221f2aa75d801c13281dc`, built
without source changes:

```sh
git archive 82c271bc4f9abb0936c221f2aa75d801c13281dc ricebox/cozaic | tar -x -C "$work"
WASM_CLANG=clang WASM_LD=wasm-ld sh "$work/ricebox/cozaic/build.sh" "$work/build"
./verify.sh "$work/build/cozaic.wasm"
```

Set `work` to an existing empty directory. The build was reproduced with Clang
23.1.3 and LLD 23.1.5, source pin and profile from that commit's own build script.
The 476,839-byte module must have SHA256
`866a98fb650e78fceb3292a567ac17ef69b74a7c1b6feaef01ef441c629589b7`.
An existing artifact with that hash is equivalent for this test. No release
artifact, generated Verilog, or golden object binary is checked in.

The offline check also needs Python 3, Node.js with WebAssembly, LLVM objdump
23.1.3, Lean 4.27.0, Dune 3.20.2/OCaml 5.3/Hardcaml v0.17.1, Icarus Verilog,
and an x86-64 C linker. Temporary ROM images and memory receipts are written
under `TMPDIR`. The final x86-64 run is a separate independent check on the
generated object, not an input to the Wasm machine.

## Read the implementation

1. [frontend.py](frontend.py) parses the binary with a bounded integer control
   profile and assigns typed stack positions to fixed frame registers.
   Branches retain exact relative Wasm byte offsets for diagnostics; their
   targets and slot transfers are resolved statically. This is not a second
   user-visible ISA. No values depending on the C input are evaluated here.
2. [image.py](image.py) accepts this one source SHA, instantiates the active
   data segment into a zero-filled 76-page memory, removes structural
   no-ops, and emits fixed-width immutable program and cold metadata ROMs
   with explicit call/branch metadata. The [shared frame pass](../frame-init.md)
   only zeros locals that may be read before their first write. It also
   [forwards bounded copies](../copy-forwarding.md). This image uses zero nonempty branch
   moves; the backend rejects other such moves. Out-of-profile opcodes
   that occur only in dormant code are explicit unsupported exits if reached;
   there is **no fallback**. The host reference also independently validates
   the same original bytes before profiling.
3. [rtl/cpu.ml](rtl/cpu.ml) performs the issued instructions, conditional
   branches, table selection, calls and return, stack-frame allocation,
   bulk memmove/fill, and precise memory bounds control. Its local virtual
   registers are read through one synchronous read and written through one
   synchronous write port; binary operations do not get extra reads for free.
   [rtl/memory.ml](rtl/memory.ml) uses separate 64-bit data RAM with an
   explicit byte-enable mask. Bounded call-return contexts have their own
   small 1R1W store. These are **three separate resource budgets**, not a
   claim that the entire core uses just one storage port pair.
4. [proof/Window.lean](proof/Window.lean) proves the word/byte boundary,
   including full-window bounds before any access, little-endian lane merge,
   preservation of other bytes, and when two aligned beats are necessary.
   This does not prove the compiler, loader, whole CPU, or emitted Verilog.
5. [sim/cozaic.sv](sim/cozaic.sv) models the declared memory ports,
   runs the module's actual entry functions, writes the source at the
   resulting ABI buffer address and extracts the result. No import or
   engine fallback is used. [model.py](model.py) is an independent
   executable instruction model for the checked frontend, and
   [profile-reference.mjs](profile-reference.mjs) executes the original binary
   in a standard engine. The PC trace and both reference answers are separate
   checks; neither is an input or control signal to the RTL.

## What was measured

For the checked-in 87-byte C input, `compiler_run` takes 43,096 simulated
clocks from after launch (55,285 before shortening frame initialization and
forwarding copies), with 16,525 original source instruction offsets
(excluding elided structural instructions and drop), 91 nested calls and
at most 11 live frames including the entry frame. The independent fixed-slot
model reports 268 active-frame slots at peak, not a liveness lower bound.
Including the 6-clock input and output ABI queries, the test records:

| Storage pool | Read requests | Write requests |
| --- | ---: | ---: |
| 64-bit linear-memory beats, with lane enables | 1,692 | 1,384 |
| Private frame registers | 12,988 | 10,334 |
| Call-return contexts | 91 | 91 |

The independent engine saw 1,194 scalar loads, 872 scalar stores, 4 copies
and 1 fill. A scalar misaligned access can require two beats; the simple
bulk mover transfers one byte at a time. Data RAM ports need not work in
parallel during this exact reference run. There is no claim of one
arbitrary Wasm instruction per clock.

* Full 4.75 MiB memory SHA256:
  `59b40ce3dc3b56d3f4ccef4a583ed986457d2e651cefc66d6c6534671e138446`.
* 880-byte ELF SHA256:
  `82c256f5c9a709856a44529af366b2e3d344f30373fe3007db5f95d34cf5fbbe`.
* The RTL PC trace retains exactly 12,714 of the independent model's
  16,525 nonstructural instructions, omitting only 3,811 proved-redundant
  `local.get` copies. Independent x86-64 link and execution returns 37.

This is simulation, not board timing, a full Wasm feature claim, or a Sods/Linux
boot. Read-only ROM comprises 129,198 × 112-bit instruction entries plus
5,110 × 104-bit cold metadata entries; these transparent but uncompressed
images are not area estimates. Linear memory is already 76 pages before
these ROMs or local storage. DDR timing, core replication, dynamic imports,
memory growth, division outside the exercised profile, and a general complete
validation proof are not established here. The next optimization is to identify
real loop hot regions before changing RAM ports or widening execution.
